//! Missions handed to subagents.

use super::*;

impl<'a> Run<'a> {
    /// Whether a mission runs on a service. The model of this computer answers
    /// one request at a time: its sub-agents take turns.
    pub(super) fn delegates_online(&self, args: &Value) -> bool {
        let mut cfg = self.cfg.clone();
        if let Some(key) = crate::tools::opt_str(args, "model") {
            let Some(choice) = self.models.iter().find(|choice| choice.key == key) else {
                return false;
            };
            choice.apply(&mut cfg);
        }
        !cfg.local_model()
    }

    /// Counts what the sub-agent of a call used, and gives what it did.
    pub(super) fn settle(&mut self, session: &mut Session, call_id: &str) -> Option<Value> {
        let mission = self
            .missions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(call_id)?;
        self.usage.add(mission.usage);
        session.usage.add(mission.usage);
        Some(mission.told)
    }

    /// Runs an agent on its own conversation and returns its answer. It only
    /// reads, unless `write` is set: the user then approves its actions as usual.
    /// Returns a boxed future because the loop reaches itself through here.
    pub(super) fn delegate<'s>(
        &'s self,
        session_id: &'s str,
        call_id: &'s str,
        args: &'s Value,
    ) -> BoxFuture<'s, Result<Value, String>> {
        Box::pin(async move {
            if let Some(told) = self.start_apart(session_id, call_id, args) {
                return Ok(told);
            }
            let outcome = self.mission(session_id, call_id, args).await;
            // What it was told, even when it failed: the model, the effort, the tokens.
            let told = self
                .missions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(call_id)
                .map(|mission| mission.told.clone());
            let field = |key: &str| {
                told.as_ref()
                    .and_then(|told| told[key].as_str())
                    .map(str::to_string)
            };
            self.host.emit(AgentEvent::SubAgentEnded {
                session_id: session_id.to_string(),
                call_id: call_id.to_string(),
                ok: outcome.is_ok(),
                answer: match &outcome {
                    Ok(value) => value["answer"].as_str().unwrap_or_default().to_string(),
                    Err(error) => error.clone(),
                },
                model: field("model"),
                effort: field("effort"),
                usage: told.as_ref().and_then(|told| told.get("usage")).cloned(),
            });
            outcome
        })
    }

    pub(super) async fn mission(
        &self,
        session_id: &str,
        call_id: &str,
        args: &Value,
    ) -> Result<Value, String> {
        let mut task = crate::tools::str_arg(args, "task")?;
        let role = self
            .cfg
            .agent
            .custom_agents
            .iter()
            .find(|agent| args["agent"].as_str() == Some(agent.name.trim()));
        if let Some(role) = role.filter(|role| !role.prompt.trim().is_empty()) {
            task = format!("# Ton rôle\n{}\n\n# Ta mission\n{task}", role.prompt.trim());
        }
        let mode = if crate::tools::bool_or(args, "write", false) {
            Mode::Worker
        } else {
            Mode::SubAgent
        };
        let mut choice = match crate::tools::opt_str(args, "model") {
            Some(key) => Some(
                self.models
                    .iter()
                    .find(|choice| choice.key == key)
                    .ok_or_else(|| format!("modèle inconnu : {key}"))?,
            ),
            None => None,
        };
        let mut sub_session = Session::new(None);
        sub_session.messages.push(Message::user(task));
        let host = SubHost {
            parent: self.host,
            session_id: session_id.to_string(),
            call_id: call_id.to_string(),
            asks: mode == Mode::Worker,
        };
        // Services found used up on the way: the same model goes on elsewhere,
        // from the last step, so that nothing is done twice.
        let mut left: Vec<String> = Vec::new();
        let cfg = loop {
            let spent = choice.and_then(|choice| models::spent(self.cfg, choice));
            let (used, said) = match (choice, spent) {
                (Some(used), Some(said)) => (used, said),
                _ => {
                    let (cfg, outcome) = self
                        .attempt(session_id, args, choice, mode, &host, &mut sub_session)
                        .await?;
                    match (outcome, choice) {
                        (Ok(_), _) => break cfg,
                        (Err(AgentError::Llm(error)), Some(choice)) if error.is_used_up() => {
                            (choice, models::note_spent(self.cfg, choice, &error))
                        }
                        (Err(error), _) => return Err(error.to_string()),
                    }
                }
            };
            left.push(said);
            choice = models::elsewhere(self.cfg, &self.models, used);
            let Some(next) = choice else {
                let free: Vec<&str> = models::free(self.cfg, &self.models, used)
                    .iter()
                    .map(|choice| choice.key.as_str())
                    .collect();
                let advice = if free.is_empty() {
                    "Aucun autre modèle autorisé n'est disponible.".to_string()
                } else {
                    format!("Modèles encore disponibles : {}.", free.join(", "))
                };
                return Err(format!("{}. {advice}", left.join(" ; ")));
            };
            host.emit(AgentEvent::Activity {
                session_id: session_id.to_string(),
                text: format!("Service épuisé, suite avec {}", next.key),
            });
        };
        let usage = sub_session.usage;
        // The model and the effort it really ran with: those of the conversation
        // when the call names none.
        let model = cfg
            .model
            .active()
            .filter(|_| cfg.model.provider == ModelProvider::Api)
            .map(|profile| profile.model.clone())
            .or_else(|| {
                cfg.model_path.as_deref().map(|path| {
                    std::path::Path::new(path)
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_string()
                })
            })
            .unwrap_or_default();
        let told = json!({
            "started_at": sub_session.created_at,
            "tokens": usage.total_tokens,
            "model": model,
            "effort": cfg.agent.reasoning_effort,
            "usage": {
                "prompt_tokens": usage.prompt_tokens,
                "completion_tokens": usage.completion_tokens,
                "cached_tokens": usage.cached_tokens,
                "cache_write_tokens": usage.cache_write_tokens,
            },
            "steps": sub_session.messages.iter().filter(|message| message.role == "tool").filter_map(told_step).collect::<Vec<_>>(),
        });
        self.missions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(call_id.to_string(), Mission { usage, told });

        let answer = sub_session
            .messages
            .iter()
            .rev()
            .find(|message| message.role == "assistant")
            .and_then(|message| message.content.clone())
            .filter(|answer| !answer.trim().is_empty())
            .ok_or_else(|| "le sous-agent n'a rien conclu".to_string())?;
        let tool_calls = sub_session
            .messages
            .iter()
            .filter(|message| message.role == "tool")
            .count();
        let mut files: Vec<&str> = sub_session
            .messages
            .iter()
            .filter_map(|message| message.meta.as_ref())
            .filter(|meta| {
                meta["is_error"] == false
                    && FILE_WRITES.contains(&meta["tool"].as_str().unwrap_or_default())
            })
            .filter_map(|meta| meta["summary"].as_str())
            .collect();
        files.dedup();
        let mut value = json!({"answer": answer, "tool_calls": tool_calls});
        if !files.is_empty() {
            value["changes"] = json!(files);
        }
        if let Some(choice) = choice.filter(|_| !left.is_empty()) {
            value["note"] = json!(format!("{}. Fait par {}.", left.join(" ; "), choice.key));
        }
        Ok(value)
    }

    /// Runs the conversation of a sub-agent on a model, from where it stands.
    /// Gives the settings it ran with, and how it ended.
    async fn attempt(
        &self,
        session_id: &str,
        args: &Value,
        choice: Option<&models::Choice>,
        mode: Mode,
        host: &SubHost<'_>,
        sub_session: &mut Session,
    ) -> Result<(Config, Result<Usage, AgentError>), String> {
        let mut cfg = self.cfg.clone();
        if let Some(effort) = crate::tools::opt_str(args, "effort") {
            cfg.agent.reasoning_effort = effort;
        }
        let mut client = self.client.clone();
        if let Some(choice) = choice {
            choice.apply(&mut cfg);
            client = match cfg
                .model
                .active()
                .filter(|_| cfg.model.provider == ModelProvider::Api)
            {
                Some(profile) => ChatClient::for_profile(
                    profile,
                    client.http().clone(),
                    self.data_dir,
                    session_id,
                )?,
                None => self.host.local_client().await?,
            };
        }
        // Under the conversation that started it, with its own model and effort.
        let client = client.with_log(CallLog::new(&cfg, self.data_dir, session_id, "subagent"));
        cfg.agent.max_steps = SUBAGENT_STEPS.min(cfg.max_steps());
        // The local model's own count would win over the sub-agent cap too.
        cfg.server.max_steps = cfg.agent.max_steps;
        // The profile's own count would win over the sub-agent cap.
        for profile in &mut cfg.model.profiles {
            profile.max_steps = cfg.agent.max_steps;
        }
        let mut run = Run::new(
            host,
            &client,
            &cfg,
            self.data_dir,
            self.resource_dir,
            mode,
            self.tools.mcp.clone(),
        );
        // Its changes are undone with the conversation's.
        run.tools.session = session_id.to_string();
        // What one read, another could send.
        run.tools.ledger = self.tools.ledger.clone();
        run.spare =
            choice.is_some_and(|choice| !models::free(self.cfg, &self.models, choice).is_empty());
        let outcome = run.drive(sub_session).await;
        Ok((cfg, outcome))
    }
}

/// A sub-agent that ended, until its result is stored.
pub(super) struct Mission {
    pub(super) usage: Usage,
    pub(super) told: Value,
}

/// One action of a sub-agent, as the interface draws it.
pub(super) fn told_step(message: &Message) -> Option<Value> {
    let meta = message.meta.as_ref()?;
    let duration = meta["duration_ms"].as_i64().unwrap_or(0);
    Some(json!({
        "summary": meta["summary"],
        "risk": meta["risk"],
        "at": message.created_at - duration,
        "duration_ms": duration,
        "is_error": meta["is_error"],
    }))
}

/// Host of a sub-agent: shares cancellation with its parent, tells what it
/// does under the call that started it and stores nothing. One that may write has its
/// questions shown in the parent's conversation; the other approves nothing.
pub(super) struct SubHost<'a> {
    pub(super) parent: &'a dyn AgentHost,
    pub(super) session_id: String,
    pub(super) call_id: String,
    pub(super) asks: bool,
}

impl SubHost<'_> {
    pub(super) fn for_parent(&self, mut request: ApprovalRequest) -> ApprovalRequest {
        request.session_id = self.session_id.clone();
        request
    }
}

#[async_trait]
impl AgentHost for SubHost<'_> {
    fn emit(&self, event: AgentEvent) {
        match event {
            AgentEvent::Step { .. }
            | AgentEvent::Delta { .. }
            | AgentEvent::Restarted { .. }
            | AgentEvent::Activity { .. }
            | AgentEvent::ToolStarted { .. }
            | AgentEvent::ToolFinished { .. } => self.parent.emit(AgentEvent::SubAgent {
                session_id: self.session_id.clone(),
                call_id: self.call_id.clone(),
                event: Box::new(event),
            }),
            AgentEvent::ApprovalRequest {
                call_id,
                name,
                args,
                risk,
                summary,
                reason,
                choices,
                always,
                patience_ms,
                ..
            } => self.parent.emit(AgentEvent::ApprovalRequest {
                session_id: self.session_id.clone(),
                call_id,
                name,
                args,
                risk,
                summary: format!("Sous-agent : {summary}"),
                reason,
                choices,
                always,
                patience_ms,
            }),
            AgentEvent::ApprovalResolved {
                call_id,
                allowed,
                choice,
                ..
            } => self.parent.emit(AgentEvent::ApprovalResolved {
                session_id: self.session_id.clone(),
                call_id,
                allowed,
                choice,
            }),
            _ => {}
        }
    }

    fn alert(&self, _session_id: &str, message: String) {
        self.parent.alert(&self.session_id, message);
    }

    async fn approve(&self, request: ApprovalRequest) -> bool {
        self.asks && self.parent.approve(self.for_parent(request)).await
    }

    async fn choose(&self, request: ApprovalRequest, choices: &[Choice]) -> Option<String> {
        if !self.asks {
            return None;
        }
        self.parent.choose(self.for_parent(request), choices).await
    }

    async fn always_allowed(&self, rule: &AllowRule) -> bool {
        self.parent.always_allowed(rule).await
    }

    fn is_cancelled(&self) -> bool {
        self.parent.is_cancelled()
    }

    fn cancel_token(&self) -> &AtomicBool {
        self.parent.cancel_token()
    }

    async fn persist(&self, _session: &Session) {}

    async fn mcp_servers(&self) -> Result<Vec<crate::config::McpServer>, String> {
        self.parent.mcp_servers().await
    }

    async fn save_mcp_servers(&self, servers: Vec<crate::config::McpServer>) -> Result<(), String> {
        self.parent.save_mcp_servers(servers).await
    }

    fn unanswered(&self) -> bool {
        self.parent.unanswered()
    }

    fn patience(&self) -> Option<std::time::Duration> {
        self.parent.patience()
    }

    fn unattended(&self) -> bool {
        self.parent.unattended()
    }
}
