//! What a run sees of the app: events, approvals, saves.

use super::*;

/// How long a scheduled task waits for an answer before it stops there.
const TASK_PATIENCE: Duration = Duration::from_secs(3600);

pub(super) struct TauriHost {
    pub(super) app: AppHandle,
    pub(super) state: AppState,
    pub(super) cancel: Arc<AtomicBool>,
    /// Conversation of the run, to hand it what the user writes meanwhile.
    pub(super) session_id: String,
    /// Started by a scheduled task.
    pub(super) unattended: bool,
    /// The last request for approval got no answer.
    pub(super) unanswered: AtomicBool,
    /// Why the run ended without a real answer, when it did.
    pub(super) failure: std::sync::Mutex<Option<String>>,
}

impl TauriHost {
    pub(super) fn new(
        app: AppHandle,
        state: AppState,
        cancel: Arc<AtomicBool>,
        session_id: String,
        unattended: bool,
    ) -> Self {
        Self {
            app,
            state,
            cancel,
            session_id,
            unattended,
            unanswered: AtomicBool::new(false),
            failure: Default::default(),
        }
    }

    /// Files how the run ended, if a scheduled task started it.
    pub(super) fn file_end(&self, outcome: &Result<(), AgentError>) {
        let failure = self
            .failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let (state, error) = run_end(outcome, failure);
        if let Err(error) =
            schedule::finish(&self.state.paths.data_dir, &self.session_id, state, error)
        {
            crate::note!("{error}");
        }
    }

    /// Keeps in the log why a run ended: without it, a stop cannot be explained later.
    pub(super) fn log_end(
        &self,
        stop: &str,
        steps: Option<u32>,
        usage: Option<sessions::Usage>,
        error: Option<&str>,
    ) {
        let entry = run_entry(&self.session_id, stop, steps, usage, error);
        let path = self.state.paths.audit_log.clone();
        tauri::async_runtime::spawn(async move { audit::append(&path, entry).await });
    }

    /// Waits for the dialog's answer: the value of the choice picked (empty
    /// for a plain approval), None for a refusal or a cancel. The request stays
    /// open as long as it takes, except in the run of a scheduled task: it would
    /// hold the place of the next ones.
    pub(super) async fn wait(&self, request: ApprovalRequest) -> Option<String> {
        let (tx, mut rx) = oneshot::channel::<Option<String>>();
        self.state
            .approvals
            .lock()
            .await
            .insert(request.call_id.clone(), tx);
        let started = Instant::now();
        let answer = loop {
            if self.cancel.load(Ordering::Relaxed) {
                break None;
            }
            if self
                .patience()
                .is_some_and(|patience| started.elapsed() > patience)
            {
                // A question has its own way on without an answer.
                self.unanswered
                    .store(request.name != ASK_USER, Ordering::Relaxed);
                break None;
            }
            tokio::select! {
                result = &mut rx => break result.unwrap_or(None),
                _ = tokio::time::sleep(Duration::from_millis(300)) => {}
            }
        };
        self.state.approvals.lock().await.remove(&request.call_id);
        answer
    }
}

#[async_trait]
impl AgentHost for TauriHost {
    fn emit(&self, event: AgentEvent) {
        if let AgentEvent::ToolFinished {
            name,
            ok,
            duration_ms,
            output,
            summary,
            session_id,
            ..
        } = &event
        {
            let entry = json!({
                "ts": sessions::now_ms(),
                "kind": "tool",
                "session_id": session_id,
                "tool": name,
                "ok": ok,
                "duration_ms": duration_ms,
                "summary": crate::redact::secrets(summary),
                "output": crate::redact::excerpt(output, 1500)
            });
            let path = self.state.paths.audit_log.clone();
            tauri::async_runtime::spawn(async move { audit::append(&path, entry).await });
        }
        if let AgentEvent::ApprovalResolved {
            session_id,
            allowed,
            choice,
            ..
        } = &event
        {
            let entry = json!({
                "ts": sessions::now_ms(),
                "kind": "approval",
                "session_id": session_id,
                "allowed": allowed,
                "choice": choice
            });
            let path = self.state.paths.audit_log.clone();
            tauri::async_runtime::spawn(async move { audit::append(&path, entry).await });
        }
        if let AgentEvent::RunFinished {
            stop, steps, usage, ..
        } = &event
        {
            self.log_end(stop, Some(*steps), Some(*usage), None);
        }
        if let AgentEvent::Error { message, .. } = &event {
            *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(message.clone());
        }
        let _ = self.app.emit("agion://agent", &event);
    }

    fn alert(&self, session_id: &str, message: String) {
        crate::schedule::notify_unseen(&self.app, "Agion", &message);
        self.emit(AgentEvent::Warning {
            session_id: session_id.into(),
            message,
        });
    }

    async fn approve(&self, request: ApprovalRequest) -> bool {
        self.wait(request).await.is_some()
    }

    async fn choose(
        &self,
        request: ApprovalRequest,
        _choices: &[crate::mcp::Choice],
    ) -> Option<String> {
        self.wait(request).await
    }

    async fn always_allowed(&self, rule: &config::AllowRule) -> bool {
        self.state
            .config
            .read()
            .await
            .agent
            .always_allow
            .iter()
            .any(|known| known.covers(rule))
    }

    async fn local_client(&self) -> Result<ChatClient, String> {
        local_client(&self.app, &self.state, &self.session_id).await
    }

    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    fn cancel_token(&self) -> &AtomicBool {
        self.cancel.as_ref()
    }

    fn take_messages(&self) -> Vec<Message> {
        let mut messages = self
            .state
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.session_id)
            .unwrap_or_default();
        messages.extend(crate::peers::notice(&self.state, &self.session_id));
        messages
    }

    async fn skills(&self) -> Vec<String> {
        self.state.config.read().await.agent.enabled_skills.clone()
    }

    async fn peers(
        &self,
        name: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, String> {
        crate::peers::call(&self.state, &self.session_id, name, args, &self.cancel).await
    }

    fn unanswered(&self) -> bool {
        self.unanswered.load(Ordering::Relaxed)
    }

    fn patience(&self) -> Option<Duration> {
        self.unattended.then_some(TASK_PATIENCE)
    }

    fn unattended(&self) -> bool {
        self.unattended
    }

    async fn goal(&self, session: &Session) -> Option<String> {
        let stored = self.state.sessions.read().await;
        stored
            .get(&session.id)
            .map_or_else(|| session.goal.clone(), |stored| stored.goal.clone())
    }

    async fn goal_reached(&self, session_id: &str) {
        let cleared = edit_session(&self.state, session_id, |session| {
            session.goal = None;
            Ok(())
        })
        .await;
        if let Err(error) = cleared {
            crate::note!("{error}");
        }
        self.emit(AgentEvent::Goal {
            session_id: session_id.into(),
            goal: None,
        });
    }

    async fn mcp_servers(&self) -> Result<Vec<config::McpServer>, String> {
        let mut cfg = self.state.config.read().await.clone();
        crate::plugins::apply(&mut cfg, &self.state.paths.data_dir);
        Ok(cfg.tools.mcp_servers)
    }

    async fn save_mcp_servers(&self, servers: Vec<config::McpServer>) -> Result<(), String> {
        let mut cfg = self.state.config.read().await.clone();
        cfg.tools.mcp_servers = servers;
        self.state.update_config(cfg).await?;
        // The interface holds its own copy of the settings: it reads them again.
        let _ = self.app.emit("agion://config", ());
        Ok(())
    }

    async fn persist(&self, session: &Session) {
        if let Err(error) = save_run_copy(&self.state, session).await {
            crate::note!("sauvegarde de session impossible : {error}");
            self.emit(AgentEvent::Warning {
                session_id: session.id.clone(),
                message: format!("Impossible d'enregistrer la conversation : {error}"),
            });
        }
    }
}

/// Stores the copy a run holds of its conversation.
pub(super) async fn save_run_copy(state: &AppState, session: &Session) -> std::io::Result<()> {
    let mut session = session.clone();
    let mut stored = state.sessions.write().await;
    // What the user changed during the run wins over the run's own copy:
    // the name, the collection, the pin.
    if let Some(current) = stored.get(&session.id) {
        session.title = current.title.clone();
        session.collection = current.collection.clone();
        session.pinned = current.pinned;
        session.color = current.color.clone();
        session.goal = current.goal.clone();
        session.keep_warm = current.keep_warm;
        session.warmed_at = current.warmed_at;
    }
    // Saved under the lock: disk writes keep the order of the edits, and what
    // is stored is what was saved last.
    let saved = sessions::save_step(
        &state.paths.sessions_dir,
        stored.get(&session.id),
        &mut session,
    )
    .await;
    if saved.is_ok() {
        sessions::drop_pending(&state.paths.sessions_dir, &session.id, |waiting| {
            session
                .messages
                .iter()
                .any(|message| message.id == waiting.id)
        });
    }
    stored.insert(session.id.clone(), session);
    saved
}
