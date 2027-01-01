//! A heavy conversation that comes from another computer: what going on with it costs.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde::Serialize;
use tauri::State;

use super::runs::{held_apart, run_config};
use crate::agent::claude_code::handed_over;
use crate::config::{Config, ModelProvider};
use crate::context::{compact_with, estimate_text_tokens, summary_size};
use crate::sessions::Session;
use crate::state::AppState;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Advice {
    /// Name of the computer it comes from.
    pub device: String,
    /// Tokens of the first request with the whole conversation.
    pub tokens: usize,
    /// The same once Agion has shortened it alone.
    pub shortened: usize,
    /// What the summary by the model costs, in the currency of its connection.
    /// None when its price is not known.
    pub cost: Option<f64>,
    pub currency: String,
    /// Tokens the model reads and writes for this summary.
    pub summary_tokens: usize,
}

/// From here Agion asks. In the real conversations this was set on, a service is
/// sent either less than 50,000 tokens or more than 90,000.
const HEAVY: usize = 60_000;

/// The same for Claude Code and Codex: Agion hands them 100,000 characters of the
/// conversation at most, and the beginning is lost beyond that.
const HEAVY_HANDOVER: usize = 20_000;

/// None: nothing to ask, the message can go.
#[tauri::command]
pub async fn resume_advice(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Option<Advice>, String> {
    let Some(device) = state.sync.from_device(&session_id) else {
        return Ok(None);
    };
    let Some(session) = state.sessions.read().await.get(&session_id).cloned() else {
        return Ok(None);
    };
    // Its connection is not on this computer: the message itself says so.
    let Ok(cfg) = run_config(&*state.config.read().await, &session, None) else {
        return Ok(None);
    };
    let data_dir = state.paths.data_dir.clone();
    let here = tokio::runtime::Handle::current();
    tokio::task::spawn_blocking(move || here.block_on(advise(device, &cfg, session, &data_dir)))
        .await
        .map_err(|error| error.to_string())
}

/// What the first request holds of the conversation, estimated.
fn weight(cfg: &Config, session: &Session, data_dir: &Path, counted: usize) -> usize {
    if held_apart(cfg) {
        estimate_text_tokens(&handed_over(session, data_dir))
    } else {
        // Beyond this, Agion shortens the request by itself.
        counted.min(cfg.context_room())
    }
}

async fn advise(device: String, cfg: &Config, session: Session, data_dir: &Path) -> Option<Advice> {
    let apart = held_apart(cfg);
    let mut short = session.clone();
    let never = AtomicBool::new(false);
    let counted = compact_with(None, cfg, &mut short, &never, None)
        .await
        .ok()?;
    let tokens = weight(cfg, &session, data_dir, counted.before);
    let shortened = weight(cfg, &short, data_dir, counted.after);
    let heavy = if apart { HEAVY_HANDOVER } else { HEAVY };
    if tokens < heavy || shortened * 10 > tokens * 7 {
        return None;
    }
    let (read, written) = summary_size(cfg, &session);
    let price = cfg
        .model
        .active()
        .filter(|_| cfg.model.provider == ModelProvider::Api && !apart)
        .and_then(|profile| crate::usage::price(data_dir, &profile.id, &profile.model));
    let (cost, currency) = match price {
        Some((price, currency)) => {
            let cost = (read as f64 * price.input + written as f64 * price.output) / 1e6;
            (Some(cost), currency)
        }
        None => (None, String::new()),
    };
    Some(Advice {
        device,
        tokens,
        shortened,
        cost,
        currency,
        summary_tokens: read + written,
    })
}

/// The user has chosen: this conversation is not asked about again until it
/// comes back from another computer.
#[tauri::command]
pub async fn resume_decided(state: State<'_, AppState>, session_id: String) -> Result<(), String> {
    state
        .sync
        .continued_here(&state.paths.data_dir, &session_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ApiProfile;
    use crate::sessions::Message;

    fn service(url: &str) -> Config {
        let mut cfg = Config::default();
        cfg.model.provider = ModelProvider::Api;
        cfg.model.active_profile = "p".into();
        cfg.model.profiles = vec![ApiProfile {
            id: "p".into(),
            model: "m".into(),
            base_url: url.into(),
            context_window: 200_000,
            ..ApiProfile::default()
        }];
        cfg
    }

    fn talk(turns: usize) -> Session {
        let mut session = Session::new(None);
        for turn in 0..turns {
            session
                .messages
                .push(Message::user(format!("Demande {turn}")));
            let text = format!("Réponse {turn} ").repeat(300);
            session
                .messages
                .push(Message::assistant(Some(text), None, vec![]));
        }
        session
    }

    async fn asked(cfg: &Config, session: &Session, dir: &Path) -> Option<Advice> {
        advise("Bureau".into(), cfg, session.clone(), dir).await
    }

    #[tokio::test]
    async fn only_a_heavy_conversation_is_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = service("https://api.example.com/v1");
        assert_eq!(asked(&cfg, &talk(0), dir.path()).await, None);
        assert_eq!(asked(&cfg, &talk(10), dir.path()).await, None);
        let heavy = talk(100);
        let advice = asked(&cfg, &heavy, dir.path()).await.unwrap();
        assert!(advice.tokens > HEAVY);
        assert!(advice.shortened * 10 <= advice.tokens * 3, "{advice:?}");
        assert_eq!(advice.cost, None);
    }

    #[tokio::test]
    async fn the_cost_is_the_one_of_the_prices_known() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = service("https://api.example.com/v1");
        let price = crate::usage::Price {
            input: 1.0,
            cached: None,
            output: 1.0,
        };
        crate::usage::set_price(dir.path(), "p", "m", Some(price), Some("EUR")).unwrap();
        let advice = asked(&cfg, &talk(100), dir.path()).await.unwrap();
        let expected = advice.summary_tokens as f64 / 1e6;
        assert!((advice.cost.unwrap() - expected).abs() < 1e-9);
        assert_eq!(advice.currency, "EUR");
    }

    /// Estimates for a copy of real conversations: AGION_SESSIONS_TEST=<folder>.
    /// Only numbers are printed.
    #[tokio::test]
    #[ignore]
    async fn real_conversations() {
        let folder = std::env::var("AGION_SESSIONS_TEST").unwrap();
        let sessions = crate::sessions::load_all_sync(Path::new(&folder));
        let dir = tempfile::tempdir().unwrap();
        for url in ["https://api.example.com/v1", "claude-code:"] {
            let cfg = service(url);
            println!("{url} apart={}", held_apart(&cfg));
            for session in &sessions {
                let mut short = session.clone();
                let none = AtomicBool::new(false);
                let counted = compact_with(None, &cfg, &mut short, &none, None)
                    .await
                    .unwrap();
                let whole = weight(&cfg, session, dir.path(), counted.before);
                let less = weight(&cfg, &short, dir.path(), counted.after);
                let gain = 100 - less as i64 * 100 / whole.max(1) as i64;
                println!(
                    "{} msgs: {whole} -> {less} (-{gain}%)",
                    session.messages.len()
                );
            }
        }
    }
}
