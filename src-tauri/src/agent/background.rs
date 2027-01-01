//! Sub-agents that work while the agent goes on, started with `background: true`.
//! They live in the future of the run: whatever ends it stops them too.

use futures_util::future::BoxFuture;
use futures_util::stream::FuturesUnordered;
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::future::Future;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::sessions::Session;

use super::{Mission, Run, AGENTS};

type Job<'a> = BoxFuture<'a, ()>;

pub(super) struct Background<'a> {
    start: UnboundedSender<Job<'a>>,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    pending: usize,
    ended: Vec<Ended>,
}

pub(super) struct Ended {
    call_id: String,
    task: String,
    outcome: Result<Value, String>,
    at: i64,
    pub mission: Option<Mission>,
}

impl Ended {
    /// What the agent is told.
    pub fn text(&self, cap: usize) -> String {
        let task = crate::tools::truncate_chars(&self.task, 200).0;
        let (how, text) = match &self.outcome {
            Ok(value) => (
                "a terminé",
                value["answer"].as_str().unwrap_or_default().to_string(),
            ),
            Err(error) => ("a échoué", error.clone()),
        };
        let mut text = crate::context::cut_middle(&text, cap);
        if let Some(files) = self
            .outcome
            .as_ref()
            .ok()
            .and_then(|value| value["changes"].as_array())
        {
            let files: Vec<&str> = files.iter().filter_map(Value::as_str).collect();
            text += &format!("\n\nChangements : {}", files.join(" ; "));
        }
        format!("(Agion) Un sous-agent en arrière-plan {how}. Sa mission : « {task} »\n\n{text}")
    }

    /// Writes what it did on the call that started it, where the interface reads it.
    pub fn file(&self, session: &mut Session) {
        let message = session
            .messages
            .iter_mut()
            .rev()
            .find(|message| message.tool_call_id.as_deref() == Some(&self.call_id));
        if let Some(meta) = message.and_then(|message| message.meta.as_mut()) {
            let mut told = self
                .mission
                .as_ref()
                .map_or_else(|| json!({"steps": []}), |mission| mission.told.clone());
            told["ended_at"] = json!(self.at);
            match &self.outcome {
                Ok(value) => told["answer"] = value["answer"].clone(),
                Err(error) => told["error"] = json!(error),
            }
            meta["agent"] = told;
        }
    }
}

impl<'a> Background<'a> {
    pub fn new() -> (Self, UnboundedReceiver<Job<'a>>) {
        let (start, started) = unbounded_channel();
        (
            Self {
                start,
                state: Default::default(),
            },
            started,
        )
    }

    pub fn pending(&self) -> usize {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).pending
    }

    pub fn take_ended(&self) -> Vec<Ended> {
        std::mem::take(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()).ended)
    }
}

/// Runs the agent and the sub-agents it leaves working, until the agent ends.
pub(super) async fn alongside<T>(
    main: impl Future<Output = T>,
    mut started: UnboundedReceiver<Job<'_>>,
) -> T {
    let mut jobs = FuturesUnordered::new();
    tokio::pin!(main);
    loop {
        tokio::select! {
            done = &mut main => return done,
            Some(job) = started.recv() => jobs.push(job),
            Some(()) = jobs.next(), if !jobs.is_empty() => {}
        }
    }
}

impl<'a> Run<'a> {
    /// Starts a mission the agent does not wait for, when the call asks for it.
    /// None: it runs as any other call, the model of this computer included,
    /// which answers one request at a time.
    pub(super) fn start_apart(
        &self,
        session_id: &str,
        call_id: &str,
        args: &Value,
    ) -> Option<Value> {
        let background = self.background.as_ref()?;
        if !crate::tools::bool_or(args, "background", false)
            || !self.delegates_online(args)
            || background.pending() >= AGENTS
        {
            return None;
        }
        let mut twin = Run::new(
            self.host,
            self.client,
            self.cfg,
            self.data_dir,
            self.resource_dir,
            self.mode,
            self.tools.mcp.clone(),
        );
        twin.tools.session = session_id.to_string();
        twin.models = self.models.clone();
        let (session_id, call_id, args) =
            (session_id.to_string(), call_id.to_string(), args.clone());
        let state = background.state.clone();
        state.lock().unwrap_or_else(|e| e.into_inner()).pending += 1;
        let job: Job<'a> = Box::pin(async move {
            let outcome = twin.delegate(&session_id, &call_id, &args).await;
            let mission = twin
                .missions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&call_id);
            let task = args["task"].as_str().unwrap_or_default().to_string();
            let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
            state.pending -= 1;
            state.ended.push(Ended {
                call_id,
                task,
                outcome,
                at: crate::sessions::now_ms(),
                mission,
            });
        });
        background.start.send(job).ok()?;
        Some(json!({
            "background": true,
            "note": "Lancé en arrière-plan. Continue ton travail : son résultat t'arrivera tout seul dans un message, inutile de le demander. Si tu n'as rien d'autre à faire, termine ta réponse : tu seras réveillé quand il aura fini."
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::Message;

    #[test]
    fn the_result_is_written_on_the_call_that_started_it() {
        let mut session = Session::new(None);
        let mut call = Message::user("");
        call.tool_call_id = Some("a".into());
        call.meta = Some(json!({"tool": "delegate"}));
        session.messages.push(call);
        let ended = |outcome| Ended {
            call_id: "a".into(),
            task: "Compte".into(),
            outcome,
            at: 5,
            mission: None,
        };
        let done = ended(Ok(json!({"answer": "42", "changes": ["a.txt"]})));
        done.file(&mut session);
        let agent = |session: &Session| session.messages[0].meta.as_ref().unwrap()["agent"].clone();
        assert_eq!(
            agent(&session),
            json!({"steps": [], "ended_at": 5, "answer": "42"})
        );
        assert!(
            done.text(1000).contains("a terminé")
                && done.text(1000).contains("Changements : a.txt")
        );
        ended(Err("refusé".into())).file(&mut session);
        assert_eq!(agent(&session)["error"], "refusé");
    }
}
