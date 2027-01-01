//! Keeps the conversations the user picked in the cache of their service during a
//! pause: just before it forgets one, it is asked to read it again for one word.
//!
//! What to read again is only known in memory, from the last run: after Agion
//! starts again, a conversation waits for its next message.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use tauri::Emitter;

use crate::config::{Config, Program};
use crate::events::AgentEvent;
use crate::llm::ChatClient;
use crate::sessions::{now_ms, Session, SessionModel, Usage};
use crate::state::AppState;

const MINUTE: i64 = 60_000;
/// Claude Code asks for this life itself, with a subscription.
const CLAUDE_CODE_LIFE: i64 = 60 * MINUTE;
/// Without a message of the user for that long, they are gone.
const AWAY: i64 = 4 * 60 * MINUTE;
const TICK: Duration = Duration::from_secs(10);
/// Failures in a row before it waits for the next message.
const TRIES: u8 = 2;

/// What the last run of a conversation left in the cache.
#[derive(Clone)]
struct Left {
    /// None: Claude Code holds the conversation.
    client: Option<ChatClient>,
    /// The settings of that run.
    cfg: Config,
    choice: Option<SessionModel>,
    /// What the conversation was: rewound or summarised since, it is another one.
    messages: usize,
    summary: usize,
    /// By a run, then by the last ping too.
    asked_at: i64,
    read_at: i64,
    life: i64,
    /// Tokens the last ping found in the cache.
    held: u64,
    failures: u8,
}

static LEFT: LazyLock<Mutex<HashMap<String, Left>>> = LazyLock::new(Default::default);

fn left() -> std::sync::MutexGuard<'static, HashMap<String, Left>> {
    LEFT.lock().unwrap_or_else(|e| e.into_inner())
}

/// A run is over: notes what it left in the cache, when Agion can keep it there.
pub async fn remember(state: &AppState, id: &str, client: Option<&ChatClient>, cfg: &Config) {
    let found = state
        .sessions
        .read()
        .await
        .get(id)
        .and_then(|session| left_by(session, client, cfg));
    let mut left = left();
    match found {
        Some(found) => left.insert(id.into(), found),
        None => left.remove(id),
    };
}

fn left_by(session: &Session, client: Option<&ChatClient>, cfg: &Config) -> Option<Left> {
    let (read_at, life) = match client {
        Some(client) => (client.asked_at()?, cfg.cache_life()?),
        None => {
            let program = cfg.model.active()?.program()?;
            let last = session.messages.iter().rfind(|said| said.role != "user")?;
            (program == Program::ClaudeCode).then_some((last.created_at, CLAUDE_CODE_LIFE))?
        }
    };
    Some(Left {
        client: client.cloned(),
        cfg: cfg.clone(),
        choice: session.choice.clone(),
        messages: session.messages.len(),
        summary: session.summary_through,
        asked_at: read_at,
        read_at,
        life,
        held: 0,
        failures: 0,
    })
}

/// A run starts: notes the tokens it finds in the cache thanks to the pings.
pub fn resumed(data_dir: &std::path::Path, session: &Session) {
    let found = {
        let mut left = left();
        let saved = left
            .get(&session.id)
            .and_then(|left| saved_by(left, session, now_ms()));
        // Counted once, even when this run fails and another follows.
        saved.inspect(|_| drop(left.remove(&session.id)))
    };
    if let Some(saved) = found {
        crate::usage::note_resumed(data_dir, saved);
    }
}

/// Lost without the pings, still there with them.
fn saved_by(left: &Left, session: &Session, now: i64) -> Option<u64> {
    let same = session.choice == left.choice && session.summary_through == left.summary;
    let kept = now - left.asked_at >= left.life && now - left.read_at < left.life;
    (same && kept && left.held > 0).then_some(left.held)
}

/// Whether it is time: close to the end of its life in the cache, and not past it,
/// when reading it again would cost the full price.
fn is_due(left: &Left, session: &Session, now: i64) -> bool {
    let same = session.choice == left.choice
        && session.messages.len() == left.messages
        && session.summary_through == left.summary;
    let last = session.messages.iter().rfind(|said| said.role == "user");
    let here = last.is_some_and(|said| now - said.created_at < AWAY);
    let margin = (left.life / 12).max(45_000);
    let age = now - left.read_at;
    session.keep_warm && same && here && (left.life - margin..left.life).contains(&age)
}

/// The service had forgotten it all the same: each new try would cost the full price.
fn was_lost(usage: &Usage) -> bool {
    usage.cached_tokens * 2 < usage.prompt_tokens
}

pub async fn watch(app: crate::AppHandle, state: AppState) {
    loop {
        tokio::time::sleep(TICK).await;
        let now = now_ms();
        let known = {
            let mut left = left();
            left.retain(|_, left| now - left.read_at < left.life);
            left.clone()
        };
        if known.is_empty() {
            continue;
        }
        let running = state.running.lock().await.clone();
        let due: Vec<(Left, Session)> = {
            let sessions = state.sessions.read().await;
            known
                .into_iter()
                .filter(|(id, _)| !running.contains(id))
                .filter_map(|(id, left)| {
                    let session = sessions.get(&id)?;
                    is_due(&left, session, now).then(|| (left, session.clone()))
                })
                .collect()
        };
        let pings = due
            .into_iter()
            .map(|(left, session)| ping(&app, &state, left, session));
        futures_util::future::join_all(pings).await;
    }
}

async fn ping(app: &crate::AppHandle, state: &AppState, left: Left, session: Session) {
    let data_dir = &state.paths.data_dir;
    let settings = state.config.read().await.clone();
    if crate::agent::is_passed(&settings, data_dir, &session) {
        return;
    }
    let (id, at) = (session.id.clone(), now_ms());
    let outcome = match (&left.client, &session.claude) {
        (Some(client), _) => client.read_again().await.map_err(|error| error.to_string()),
        (None, Some(claude)) => {
            crate::agent::claude_code::read_again(
                &left.cfg,
                claude,
                &id,
                &state.http,
                data_dir,
                &state.paths.resource_dir,
            )
            .await
        }
        (None, None) => Err("Claude Code n'a plus cette conversation".into()),
    };
    settle(&id, left.read_at, at, &outcome);
    let usage = match outcome {
        Ok(usage) => usage,
        Err(error) => {
            crate::note!("conversation {id} non gardée en cache : {error}");
            return;
        }
    };
    crate::usage::note_ping(data_dir, usage.prompt_tokens);
    if was_lost(&usage) {
        crate::note!(
            "conversation {id} : le cache était déjà perdu, Agion attend le prochain message"
        );
    }
    let kept = crate::commands::edit_session(state, &id, |session| {
        session.usage.add(usage);
        session.warmed_at = Some(at);
        Ok(())
    })
    .await;
    if let Err(error) = kept {
        crate::note!("{error}");
    }
    let _ = app.emit(
        "agion://agent",
        AgentEvent::Warmed {
            session_id: id,
            warmed_at: at,
        },
    );
}

/// Notes how a ping ended, unless a run left something newer meanwhile.
fn settle(id: &str, read_at: i64, at: i64, outcome: &Result<Usage, String>) {
    let mut all = left();
    let Some(left) = all.get_mut(id).filter(|left| left.read_at == read_at) else {
        return;
    };
    match outcome {
        Ok(usage) if !was_lost(usage) => {
            (left.read_at, left.failures, left.held) = (at, 0, usage.cached_tokens)
        }
        Err(_) if left.failures + 1 < TRIES => left.failures += 1,
        _ => {
            all.remove(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::Message;

    fn said(role: &str, at: i64) -> Message {
        Message {
            role: role.into(),
            created_at: at,
            ..Message::user("x")
        }
    }

    fn session() -> Session {
        Session {
            keep_warm: true,
            messages: vec![said("user", 0), said("assistant", 0)],
            ..Session::new(None)
        }
    }

    fn held(life: i64) -> Left {
        Left {
            client: None,
            cfg: Config::default(),
            choice: None,
            messages: 2,
            summary: 0,
            asked_at: 0,
            read_at: 0,
            life,
            held: 0,
            failures: 0,
        }
    }

    #[test]
    fn it_is_read_again_just_before_the_end_and_never_after() {
        let due = |life, at| is_due(&held(life), &session(), at);
        assert!(!due(60 * MINUTE, 54 * MINUTE));
        assert!(due(60 * MINUTE, 55 * MINUTE));
        assert!(due(60 * MINUTE, 59 * MINUTE));
        assert!(!due(60 * MINUTE, 60 * MINUTE));
        assert!(!due(5 * MINUTE, 4 * MINUTE));
        assert!(due(5 * MINUTE, 4 * MINUTE + 15_000));
        assert!(!due(5 * MINUTE, 5 * MINUTE));
    }

    #[test]
    fn a_message_is_saved_only_past_the_life_it_would_have_had() {
        let left = Left {
            read_at: 55 * MINUTE,
            held: 900,
            ..held(60 * MINUTE)
        };
        let saved = |at| saved_by(&left, &session(), at);
        assert_eq!(saved(59 * MINUTE), None, "still there without a ping");
        assert_eq!(saved(60 * MINUTE), Some(900));
        assert_eq!(saved(114 * MINUTE), Some(900));
        assert_eq!(saved(115 * MINUTE), None, "lost since the last ping");
        let compacted = Session {
            summary_through: 1,
            ..session()
        };
        assert_eq!(saved_by(&left, &compacted, 60 * MINUTE), None);
    }

    #[test]
    fn it_stops_four_hours_after_the_last_message() {
        let warmed = |read_at| Left {
            read_at,
            ..held(60 * MINUTE)
        };
        // Pings at 55 min, 1 h 50, 2 h 45 and 3 h 40, and none at 4 h 35.
        assert!(is_due(&warmed(165 * MINUTE), &session(), 220 * MINUTE));
        assert!(!is_due(&warmed(220 * MINUTE), &session(), 275 * MINUTE));
    }

    #[test]
    fn only_a_conversation_picked_and_left_as_it_was() {
        let at = 56 * MINUTE;
        let due = |change: fn(&mut Session)| {
            let mut session = session();
            change(&mut session);
            is_due(&held(60 * MINUTE), &session, at)
        };
        assert!(due(|_| {}));
        assert!(!due(|session| session.keep_warm = false));
        assert!(!due(|session| session.messages.truncate(1)));
        assert!(!due(|session| session.summary_through = 1));
        assert!(!due(
            |session| session.choice = Some(SessionModel::default())
        ));
    }

    #[test]
    fn a_lost_cache_or_two_failures_wait_for_the_next_message() {
        let read = |cached| {
            Ok(Usage {
                prompt_tokens: 100,
                cached_tokens: cached,
                ..Default::default()
            })
        };
        let id = uuid::Uuid::new_v4().to_string();
        let state = || {
            super::left()
                .get(&id)
                .map(|left| (left.read_at, left.failures))
        };
        super::left().insert(id.clone(), held(60 * MINUTE));
        settle(&id, 0, 5, &Err("panne".into()));
        assert_eq!(state(), Some((0, 1)));
        settle(&id, 0, 6, &read(99));
        assert_eq!(state(), Some((6, 0)));
        // A run ended during the ping: what it left stays.
        settle(&id, 0, 7, &read(0));
        assert_eq!(state(), Some((6, 0)));
        settle(&id, 6, 8, &Err("panne".into()));
        settle(&id, 6, 9, &Err("panne".into()));
        assert_eq!(state(), None);
        super::left().insert(id.clone(), held(60 * MINUTE));
        settle(&id, 0, 5, &read(0));
        assert_eq!(state(), None);
    }

    #[test]
    fn only_what_agion_can_keep_is_remembered() {
        let mut cfg = Config::default();
        cfg.model.provider = crate::config::ModelProvider::Api;
        cfg.model.active_profile = "p".into();
        let mut with = |url: &str| {
            cfg.model.profiles = vec![crate::config::ApiProfile {
                id: "p".into(),
                base_url: url.into(),
                ..Default::default()
            }];
            left_by(&session(), None, &cfg).map(|left| left.life)
        };
        assert_eq!(with("claude-code:"), Some(CLAUDE_CODE_LIFE));
        assert_eq!(with("codex:"), None);
        // An automatic cache: nothing was kept to send again.
        let client = ChatClient::from_url("http://127.0.0.1:1".into(), reqwest::Client::new());
        client.keep_asked(
            &[],
            &[],
            &crate::llm::ChatParams {
                temperature: 0.0,
                top_p: 1.0,
                max_tokens: 1,
                reasoning_effort: "none".into(),
                grammar: None,
            },
        );
        assert!(left_by(&session(), Some(&client), &cfg).is_none());
    }
}
