//! Conversations on disk. `<id>.json` holds a whole one. While its agent
//! works, what each step adds goes to `<id>.steps.jsonl` instead: written whole
//! every time, a long conversation would cost gigabytes of writes. The steps
//! are put back into the whole file at the end of the run, and read at startup
//! when Agion closed before.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use super::{restore_draft, Message, Session};
use crate::panics::Held;

/// Steps past this size, and past that of the whole file, are put back into it.
const MAX_STEPS: u64 = 1024 * 1024;

/// The whole file: the conversation, and the name of this writing of it. The
/// steps bear it too, so that those of an older writing are never added.
#[derive(Serialize)]
struct Whole<'a> {
    revision: &'a str,
    #[serde(flatten)]
    session: &'a Session,
}

#[derive(Deserialize)]
struct Revision {
    #[serde(default)]
    revision: String,
}

/// One step: keep the first `from` messages, then add these. `head` is all the
/// rest of the conversation.
#[derive(Serialize)]
struct Step<'a> {
    base: &'a str,
    from: usize,
    head: &'a Session,
    messages: &'a [Message],
}

#[derive(Deserialize)]
struct ReadStep {
    base: String,
    from: usize,
    head: Session,
    messages: Vec<Message>,
}

/// What this launch wrote of a conversation.
struct Written {
    revision: String,
    whole: u64,
    steps: u64,
}

/// By whole file. A conversation that is not here is written whole first.
static WRITTEN: Mutex<Option<HashMap<PathBuf, Written>>> = Mutex::new(None);

fn written<T>(work: impl FnOnce(&mut HashMap<PathBuf, Written>) -> T) -> T {
    work(WRITTEN.held().get_or_insert_with(HashMap::new))
}

fn files(dir: &Path, id: &str) -> (PathBuf, PathBuf) {
    (
        dir.join(format!("{id}.json")),
        dir.join(format!("{id}.steps.jsonl")),
    )
}

/// Writes a whole conversation.
pub async fn save(dir: &Path, session: &Session) -> std::io::Result<()> {
    if session.is_blank() {
        return Ok(());
    }
    tokio::fs::create_dir_all(dir).await?;
    let (path, steps) = files(dir, &session.id);
    // Unique per write: two saves of one session must not share a file.
    let revision = uuid::Uuid::new_v4().to_string();
    let tmp = dir.join(format!(".{}.{revision}.tmp", session.id));
    let data = serde_json::to_vec_pretty(&Whole {
        revision: &revision,
        session,
    })?;
    let whole = data.len() as u64;
    // Until it is written, the steps on disk still belong to the last one.
    written(|all| all.remove(&path));
    tokio::fs::write(&tmp, data).await?;
    // rename replaces the target on Windows too: the old file stays until then.
    if let Err(error) = tokio::fs::rename(&tmp, &path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(error);
    }
    // One that stays is not read: its steps bear the name of the last writing.
    let _ = tokio::fs::remove_file(&steps).await;
    written(|all| {
        all.insert(
            path,
            Written {
                revision,
                whole,
                steps: 0,
            },
        )
    });
    Ok(())
}

/// Writes what changed since `before`, the conversation as it was last written.
/// `now` is left as it was: its messages are only set apart meanwhile.
pub async fn save_step(
    dir: &Path,
    before: Option<&Session>,
    now: &mut Session,
) -> std::io::Result<()> {
    let (path, steps) = files(dir, &now.id);
    let known = written(|all| {
        all.get(&path)
            .map(|last| (last.revision.clone(), last.whole, last.steps))
    });
    let (Some(before), Some((revision, whole, size))) = (before, known) else {
        return save(dir, now).await;
    };
    let from = before
        .messages
        .iter()
        .zip(&now.messages)
        .take_while(|(old, new)| old == new)
        .count();
    let messages = std::mem::take(&mut now.messages);
    let line = serde_json::to_vec(&Step {
        base: &revision,
        from,
        head: now,
        messages: &messages[from..],
    });
    now.messages = messages;
    let mut line = line?;
    line.push(b'\n');
    let size_after = size + line.len() as u64;
    if size_after > MAX_STEPS.max(whole) {
        return save(dir, now).await;
    }
    // Forgotten until it is written: after a failure, the next save is whole.
    written(|all| all.remove(&path));
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(size > 0)
        // Steps of an older writing may be left there.
        .truncate(size == 0)
        .open(&steps)
        .await?;
    file.write_all(&line).await?;
    file.flush().await?;
    written(|all| {
        all.insert(
            path,
            Written {
                revision,
                whole,
                steps: size_after,
            },
        )
    });
    Ok(())
}

/// Puts the steps of a conversation back into its whole file.
pub async fn settle(dir: &Path, session: &Session) -> std::io::Result<()> {
    let (path, _) = files(dir, &session.id);
    if written(|all| all.get(&path).is_some_and(|last| last.steps > 0)) {
        save(dir, session).await?;
    }
    Ok(())
}

pub async fn delete(dir: &Path, id: &str) -> std::io::Result<()> {
    let (path, steps) = files(dir, id);
    written(|all| all.remove(&path));
    for file in [path, steps, pending_file(dir, id)] {
        match tokio::fs::remove_file(file).await {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// What the user wrote while the agent worked, until its run has saved it.
fn pending_file(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.pending.jsonl"))
}

fn read_pending(path: &Path) -> Vec<Message> {
    std::fs::read(path)
        .unwrap_or_default()
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect()
}

/// Keeps a message that waits for the next step of a run.
pub fn add_pending(dir: &Path, id: &str, message: &Message) -> std::io::Result<()> {
    use std::io::Write;
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(pending_file(dir, id))?
        .write_all(&line)
}

/// Forgets the waiting messages that `gone` tells.
pub fn drop_pending(dir: &Path, id: &str, gone: impl Fn(&Message) -> bool) {
    let path = pending_file(dir, id);
    let mut waiting = read_pending(&path);
    let before = waiting.len();
    if before == 0 {
        return;
    }
    waiting.retain(|message| !gone(message));
    if waiting.is_empty() {
        let _ = std::fs::remove_file(path);
    } else if waiting.len() < before {
        let lines: Vec<String> = waiting
            .iter()
            .filter_map(|message| serde_json::to_string(message).ok())
            .collect();
        let tmp = path.with_extension("tmp");
        if std::fs::write(&tmp, lines.join("\n") + "\n").is_ok() {
            let _ = std::fs::rename(tmp, path);
        }
    }
}

/// Agion closed before the run read them: they go at the end of the
/// conversation. True when there were some, to save before `drop_pending`.
pub fn take_pending(dir: &Path, session: &mut Session) -> bool {
    let waiting = read_pending(&pending_file(dir, &session.id));
    let found = !waiting.is_empty();
    for message in waiting {
        if !session.messages.iter().any(|known| known.id == message.id) {
            session.messages.push(message);
        }
    }
    found
}

/// Every conversation, the last used first. Synchronous: used during startup.
pub fn load_all_sync(dir: &Path) -> Vec<Session> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut sessions: Vec<Session> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .filter_map(|path| read(&path))
        .collect();
    sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    sessions
}

fn read(path: &Path) -> Option<Session> {
    let data = std::fs::read(path).ok()?;
    let mut session = serde_json::from_slice::<Session>(&data)
        .inspect_err(|error| {
            crate::note!(
                "conversation illisible, laissée de côté : {} ({error})",
                path.display()
            )
        })
        .ok()?;
    if let Ok(steps) = std::fs::read(path.with_extension("steps.jsonl")) {
        let revision = serde_json::from_slice::<Revision>(&data)
            .map(|whole| whole.revision)
            .unwrap_or_default();
        replay(&mut session, &revision, &steps);
    }
    restore_draft(&mut session);
    Some(session)
}

/// Adds the steps written since the whole file. A line cut by the end of Agion
/// holds nothing that was said to be saved: it is left out.
fn replay(session: &mut Session, revision: &str, steps: &[u8]) {
    for line in steps.split(|byte| *byte == b'\n') {
        let Ok(step) = serde_json::from_slice::<ReadStep>(line) else {
            return;
        };
        if step.base != revision {
            continue;
        }
        if step.from > session.messages.len() {
            return;
        }
        let mut messages = std::mem::take(&mut session.messages);
        messages.truncate(step.from);
        messages.extend(step.messages);
        *session = Session {
            messages,
            ..step.head
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn said(text: &str) -> Message {
        Message::user(text)
    }

    fn texts(session: &Session) -> Vec<&str> {
        session
            .messages
            .iter()
            .filter_map(|message| message.content.as_deref())
            .collect()
    }

    /// Saves as a run does: against what was saved last.
    async fn step(dir: &Path, last: &mut Session, now: &Session) {
        let mut now = now.clone();
        save_step(dir, Some(last), &mut now).await.unwrap();
        *last = now;
    }

    #[tokio::test]
    async fn steps_are_added_to_the_whole_file_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        session.messages.push(said("un"));
        let mut last = session.clone();
        // Nothing written yet: whole first.
        step(dir.path(), &mut last, &session).await;
        let (path, steps) = files(dir.path(), &session.id);
        let whole = fs::read(&path).unwrap();
        assert!(!steps.exists());

        session.messages.push(said("deux"));
        session.title = "Renommée".into();
        step(dir.path(), &mut last, &session).await;
        session.messages.push(said("trois"));
        session.draft = Some("Je com".into());
        step(dir.path(), &mut last, &session).await;
        assert_eq!(
            fs::read(&path).unwrap(),
            whole,
            "the whole file was written again"
        );
        assert_eq!(fs::read_to_string(&steps).unwrap().lines().count(), 2);

        // Agion closed there: everything comes back, the cut answer included.
        let read = &load_all_sync(dir.path())[0];
        assert_eq!(
            (read.title.as_str(), texts(read)),
            (
                "Renommée",
                vec![
                    "un",
                    "deux",
                    "trois",
                    "Je com\n\n[Réponse interrompue ici.]"
                ]
            )
        );

        // The run ends: one file, that an older Agion reads too.
        session.draft = None;
        step(dir.path(), &mut last, &session).await;
        settle(dir.path(), &last).await.unwrap();
        assert!(!steps.exists());
        let read: Session = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(texts(&read), ["un", "deux", "trois"]);
    }

    #[tokio::test]
    async fn a_message_changed_or_removed_is_changed_or_removed_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        session.messages = vec![said("un"), said("deux"), said("trois")];
        save(dir.path(), &session).await.unwrap();
        let mut last = session.clone();

        session.messages[1].meta = Some(serde_json::json!({"ok": true}));
        step(dir.path(), &mut last, &session).await;
        let read = &load_all_sync(dir.path())[0];
        assert_eq!(texts(read), ["un", "deux", "trois"]);
        assert_eq!(read.messages[1].meta, session.messages[1].meta);

        session.messages.pop();
        step(dir.path(), &mut last, &session).await;
        assert_eq!(texts(&load_all_sync(dir.path())[0]), ["un", "deux"]);
    }

    #[tokio::test]
    async fn a_cut_line_and_steps_of_an_older_writing_are_left_out() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        session.messages.push(said("un"));
        save(dir.path(), &session).await.unwrap();
        let mut last = session.clone();
        session.messages.push(said("deux"));
        step(dir.path(), &mut last, &session).await;
        let (_, steps) = files(dir.path(), &session.id);
        let line = fs::read(&steps).unwrap();
        fs::write(&steps, [&line[..], &line[..line.len() / 2]].concat()).unwrap();
        assert_eq!(texts(&load_all_sync(dir.path())[0]), ["un", "deux"]);

        // Closed between the new whole file and the removal of the steps.
        session.messages = vec![said("autre")];
        save(dir.path(), &session).await.unwrap();
        fs::write(&steps, &line).unwrap();
        assert_eq!(texts(&load_all_sync(dir.path())[0]), ["autre"]);
        // The next steps do not go after them.
        let mut last = session.clone();
        session.messages.push(said("la suite"));
        step(dir.path(), &mut last, &session).await;
        assert_eq!(fs::read_to_string(&steps).unwrap().lines().count(), 1);
        assert_eq!(texts(&load_all_sync(dir.path())[0]), ["autre", "la suite"]);
    }

    #[test]
    fn a_waiting_message_is_kept_once_until_it_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        session.messages.push(said("un"));
        let (two, three) = (said("deux"), said("trois"));
        add_pending(dir.path(), &session.id, &two).unwrap();
        add_pending(dir.path(), &session.id, &three).unwrap();
        // The run has saved the first one only.
        session.messages.push(two.clone());
        drop_pending(dir.path(), &session.id, |message| message.id == two.id);
        assert!(take_pending(dir.path(), &mut session));
        assert!(take_pending(dir.path(), &mut session));
        assert_eq!(texts(&session), ["un", "deux", "trois"]);
        drop_pending(dir.path(), &session.id, |_| true);
        assert!(!take_pending(dir.path(), &mut session));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn deleting_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        session.messages.push(said("un"));
        save(dir.path(), &session).await.unwrap();
        let mut last = session.clone();
        session.messages.push(said("deux"));
        step(dir.path(), &mut last, &session).await;
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
        delete(dir.path(), &session.id).await.unwrap();
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        delete(dir.path(), &session.id).await.unwrap();
    }

    #[tokio::test]
    async fn a_long_conversation_writes_a_few_times_its_size_and_no_more() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        session.messages.push(said("un"));
        save(dir.path(), &session).await.unwrap();
        let (path, steps) = files(dir.path(), &session.id);
        let size = |path: &Path| fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        let mut last = session.clone();
        let (mut total, mut whole_every_time) = (0, 0);
        for _ in 0..400 {
            session.messages.push(said(&"x".repeat(20_000)));
            let before = size(&steps);
            step(dir.path(), &mut last, &session).await;
            let after = size(&steps);
            total += if after > before {
                after - before
            } else {
                size(&path)
            };
            whole_every_time += session.messages.len() as u64 * 20_000;
        }
        let end = session.messages.len() as u64 * 20_000;
        println!(
            "{} Mo de conversation, {} Mo écrits au lieu de {}",
            end >> 20,
            total >> 20,
            whole_every_time >> 20
        );
        assert!(total < 5 * end, "{total} octets écrits pour {end}");
        assert_eq!(load_all_sync(dir.path())[0].messages.len(), 401);
    }
}
