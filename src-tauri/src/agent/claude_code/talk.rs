//! Follows one running conversation with an agent, in the lines of Claude Code.

use super::*;

pub(super) struct Talk<'a, 'c> {
    pub(super) host: &'a dyn AgentHost,
    pub(super) crew: Option<&'a Crew<'c>>,
    /// What was sent and not read yet. The request is in the conversation
    /// already; what the user wrote since joins it once read.
    pub(super) unread: Vec<(String, Option<Message>)>,
    /// Where the request starts, for one that is never read.
    pub(super) from: usize,
    /// The last thing it did was to answer.
    pub(super) answered: bool,
    /// When the limit of the account ends, once reached.
    pub(super) limited: Option<i64>,
    pub(super) cfg: &'a Config,
    /// The agent it follows.
    pub(super) who: Program,
    pub(super) tools: ToolContext,
    pub(super) turn: Turn,
    /// When each call started.
    pub(super) started: std::collections::HashMap<String, Instant>,
    /// Its commands at work, by call: what each changed is noted when it leaves.
    pub(super) commands: std::collections::HashMap<String, crate::backup::Watched>,
    /// What its sub-agents do, by the call that started each.
    pub(super) agents: std::collections::HashMap<String, Vec<Value>>,
    pub(super) steps: u32,
    /// Tokens in the context at the last answer.
    pub(super) context: usize,
    pub(super) limits: Option<&'a crate::agent::limits::Watch<'a>>,
    /// What each answer used so far, by its id: the total only comes at the end.
    pub(super) live: std::collections::HashMap<String, Usage>,
}

/// Between two looks at the limits: each one reads the counts on disk.
const LIMITS_EVERY: Duration = Duration::from_secs(3);

pub(super) fn usage_of(told: &Value) -> Usage {
    let used = |field: &str| told[field].as_u64().unwrap_or(0);
    let (cached, written) = (
        used("cache_read_input_tokens"),
        used("cache_creation_input_tokens"),
    );
    let prompt = used("input_tokens") + cached + written;
    Usage {
        prompt_tokens: prompt,
        completion_tokens: used("output_tokens"),
        total_tokens: prompt + used("output_tokens"),
        cached_tokens: cached,
        cache_write_tokens: written,
    }
}

impl Talk<'_, '_> {
    fn failed(&self, message: impl Into<String>) -> AgentError {
        failed(self.who, message)
    }

    /// Sends the request and follows the work until its result.
    pub(super) async fn hold(
        &mut self,
        session: &mut Session,
        request: &str,
        text: &str,
        mut input: impl AsyncWrite + Unpin,
        output: impl AsyncBufRead + Unpin,
    ) -> Result<Usage, AgentError> {
        let gone = |error: std::io::Error| AgentError::Llm(LlmError::Stream(error.to_string()));
        let reviewer = super::super::reviewer::Reviewer::new(self.cfg, session);
        // A closed input is told better by the output, or by its absence.
        let _ = send(
            &mut input,
            hello(
                true,
                &self.tools.hooks,
                reviewer.is_some() || self.cfg.agent.check_claims,
            ),
        )
        .await;
        let _ = send(&mut input, user_line(request, text)).await;
        self.unread.push((request.into(), None));
        let (host, crew, launches, disabled) = (
            self.host,
            self.crew,
            launches(self.cfg),
            &self.cfg.tools.disabled,
        );
        let session_id = session.id.clone();
        let ctx = Arc::new(self.tools.clone());
        let end_hooks = Arc::new(tokio::sync::Mutex::new(AtEnd::new(reviewer)));
        // Sent back once for a check its answer claims and the journal does not show.
        let mut doubted = false;
        // What takes time, each with the answer it ends on, and a failed hook.
        let mut missions: FuturesUnordered<BoxFuture<'_, (Value, Value, Option<Failure>)>> =
            FuturesUnordered::new();
        let mut usage = Usage::default();
        let mut lost: Option<Instant> = None;
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        let mut looked = Instant::now();
        let mut lines = output.lines();
        loop {
            let line = tokio::select! {
                line = lines.next_line() => line.map_err(gone)?,
                Some((id, answer, failure)) = missions.next(), if !missions.is_empty() => {
                    if let Some(failure) = failure {
                        self.flush(session).await;
                        tell_hook(self.host, session, &failure, failure.again).await;
                    }
                    let _ = send(&mut input, answer_line(&id, answer)).await;
                    continue;
                }
                _ = tick.tick() => {
                    // Written while it works: it reads them at its next step.
                    for message in super::super::heard(self.host, self.cfg, &self.tools.data_dir).await {
                        let id = uuid::Uuid::new_v4().to_string();
                        let said = said(&message, &self.tools.data_dir, &self.cfg.agent.enabled_skills);
                        let _ = send(&mut input, user_line(&id, &said)).await;
                        self.unread.push((id, Some(message)));
                    }
                    if lost.is_some_and(|since| since.elapsed() > LOST) {
                        return Err(self.failed("il n'a pas lu ton message. Relance-le."));
                    }
                    if looked.elapsed() > LIMITS_EVERY {
                        looked = Instant::now();
                        self.check_limits(session)?;
                    }
                    continue;
                }
            };
            let Some(line) = line else { break };
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            lost = None;
            let main = event["parent_tool_use_id"].is_null();
            if event["type"] == "user" {
                for block in event["message"]["content"].as_array().into_iter().flatten() {
                    self.commands
                        .remove(block["tool_use_id"].as_str().unwrap_or_default());
                }
            }
            match event["type"].as_str().unwrap_or_default() {
                "system" => self.system(session, &event),
                "stream_event" if main => self.stream(session, &event["event"]).await,
                "assistant" if main => self.blocks(&event["message"]),
                "user" if event["isReplay"] == true => self.read(session, &event["uuid"]).await,
                "user" if main => {
                    self.flush(session).await;
                    self.results(session, &event).await;
                }
                "control_request" if event["request"]["subtype"] == "can_use_tool" => {
                    self.flush(session).await;
                    let answer = self.permission(session, &event["request"]).await?;
                    let _ = send(&mut input, answer_line(&event["request_id"], answer)).await;
                }
                "control_request" if event["request"]["subtype"] == "mcp_message" => {
                    let (id, message) = (
                        event["request_id"].clone(),
                        event["request"]["message"].clone(),
                    );
                    if message["method"] == "tools/call" {
                        self.flush(session).await;
                        let (session_id, ctx) = (session_id.clone(), ctx.clone());
                        missions.push(Box::pin(async move {
                            let params = &message["params"];
                            let answer = match (params["name"].as_str().unwrap_or_default(), crew) {
                                (DELEGATE, Some(crew)) => crew.mission(&session_id, &message).await,
                                (name @ (peers::SEE | peers::TELL), _) => call_answer(
                                    &message,
                                    host.peers(name, &params["arguments"]).await,
                                ),
                                _ => site(&ctx, &message).await,
                            };
                            (id, json!({"mcp_response": answer}), None)
                        }));
                    } else {
                        let _ = send(&mut input, answer_line(&id, json!({"mcp_response": tool_server(crew, launches, disabled, &message)}))).await;
                    }
                }
                "control_request" if event["request"]["subtype"] == "hook_callback" => {
                    let (id, request) = (event["request_id"].clone(), &event["request"]);
                    let ctx = ctx.clone();
                    if request["callback_id"] == ON_END {
                        let end_hooks = end_hooks.clone();
                        self.flush(session).await;
                        let gap = self.prove(session).await.filter(|_| !doubted);
                        doubted |= gap.is_some();
                        let gap = gap.map(|message| Failure {
                            message,
                            told: "",
                            again: true,
                        });
                        missions.push(Box::pin(async move {
                            let failure = end_hooks.lock().await.run(&ctx).await.or(gap);
                            let answer = match &failure {
                                Some(failure) if failure.again => {
                                    json!({"decision": "block", "reason": failure.message})
                                }
                                _ => json!({}),
                            };
                            (id, answer, failure)
                        }));
                    } else if request["callback_id"] == ON_ACT {
                        let (name, args) = translated(
                            request["input"]["tool_name"].as_str().unwrap_or_default(),
                            &request["input"]["tool_input"],
                        );
                        missions.push(Box::pin(async move {
                            // One Agion does not know may change something, those of a server first.
                            let known = ToolRegistry::find(&name).is_some();
                            let acts = name != DELEGATE && if known { ToolRegistry::mutates(&ctx, &name, &args) } else { name.starts_with("mcp__") };
                            let blocked = if acts { hooks::before_action(&ctx, &name, &args).await } else { None };
                            let answer = blocked.map_or(json!({}), |reason| {
                                json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason}})
                            });
                            (id, answer, None)
                        }));
                    } else {
                        let input = &request["input"]["tool_input"];
                        let path = input["file_path"]
                            .as_str()
                            .or(input["notebook_path"].as_str());
                        let files: Vec<PathBuf> = path.map(PathBuf::from).into_iter().collect();
                        missions.push(Box::pin(async move {
                            let told = hooks::after_change(&ctx, &files).await;
                            let answer = match told.is_empty() {
                                true => json!({}),
                                false => json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": told.join("\n\n")}}),
                            };
                            (id, answer, None)
                        }));
                    }
                }
                "assistant" | "user" if !main => self.sub_agent(session, &event),
                "rate_limit_event" => {
                    let info = &event["rate_limit_info"];
                    if info["status"] == "rejected" {
                        self.limited = info["resetsAt"].as_i64();
                    }
                    let told = |at| crate::usage::quota::of_claude(info, at);
                    crate::usage::quota::note(
                        &self.tools.data_dir,
                        &self.cfg.model.active_profile,
                        told,
                    );
                }
                "result" => {
                    self.flush(session).await;
                    usage.add(self.ended(session, &event)?);
                    self.live.clear();
                    // It first ends what a cut background task left, or a message
                    // came too late for this answer: the user's own is next.
                    if !self.unread.is_empty() {
                        lost = Some(Instant::now());
                        continue;
                    }
                    if !self.answered {
                        let text = event["result"].as_str().unwrap_or_default().trim();
                        if text.is_empty() {
                            return Err(
                                self.failed("il a fini sans rien répondre. Relance ta demande.")
                            );
                        }
                        self.turn.text = text.into();
                        self.flush(session).await;
                    }
                    self.prove(session).await;
                    return Ok(usage);
                }
                _ => {}
            }
        }
        Err(AgentError::Llm(LlmError::Stream("fin inattendue".into())))
    }

    /// It read a message: one the user wrote meanwhile takes its place here.
    pub(super) async fn read(&mut self, session: &mut Session, id: &Value) {
        let Some(at) = self.unread.iter().position(|(sent, _)| id == sent.as_str()) else {
            return;
        };
        let (_, message) = self.unread.remove(at);
        self.flush(session).await;
        self.answered = false;
        if let Some(message) = message {
            self.tools
                .ledger()
                .hear(message.content.as_deref().unwrap_or_default());
            session.messages.push(message.clone());
            self.host.emit(AgentEvent::Message {
                session_id: session.id.clone(),
                message,
            });
        }
        self.save(session).await;
    }

    /// How much of the conversation it knows.
    pub(super) fn seen(&self, session: &Session) -> usize {
        let unread = self.unread.iter().any(|(_, message)| message.is_none());
        if unread {
            self.from
        } else {
            session.messages.len()
        }
    }

    pub(super) fn system(&self, session: &mut Session, event: &Value) {
        let activity = match event["subtype"].as_str().unwrap_or_default() {
            "init" => {
                if let Some(id) = event["session_id"].as_str() {
                    let seen = self.seen(session);
                    let tokens = session.claude.as_ref().map_or(0, |claude| claude.tokens);
                    session.claude = Some(ClaudeSession {
                        id: id.into(),
                        agent: kept_as(self.who).into(),
                        seen,
                        folder: self.cfg.agent.workspace.clone(),
                        tokens,
                        fork: false,
                    });
                }
                return;
            }
            "status" if event["status"] == "compacting" => {
                format!("{} résume la conversation", self.who.name())
            }
            "api_retry" => format!("Le service ne répond pas, {} réessaie", self.who.name()),
            _ => return,
        };
        self.host.emit(AgentEvent::Activity {
            session_id: session.id.clone(),
            text: activity,
        });
    }

    pub(super) async fn stream(&mut self, session: &mut Session, event: &Value) {
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => self.steps += 1,
            "message_stop" => self.flush(session).await,
            // Its arguments may take minutes to write, a whole file for instance.
            "content_block_start" if event["content_block"]["type"] == "tool_use" => {
                let Some(name) = event["content_block"]["name"].as_str() else {
                    return;
                };
                let (tool, _) = translated(name, &Value::Null);
                self.host.emit(AgentEvent::Delta {
                    session_id: session.id.clone(),
                    kind: "tool_call".into(),
                    text: tool,
                });
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                let (kind, text) = match delta["type"].as_str() {
                    Some("text_delta") => ("content", &delta["text"]),
                    Some("thinking_delta") => ("reasoning", &delta["thinking"]),
                    _ => return,
                };
                let Some(text) = text.as_str().filter(|text| !text.is_empty()) else {
                    return;
                };
                if kind == "content" {
                    self.turn.partial.push_str(text);
                }
                self.host.emit(AgentEvent::Delta {
                    session_id: session.id.clone(),
                    kind: kind.into(),
                    text: text.into(),
                });
            }
            _ => {}
        }
    }

    /// Stops the program on a limit of the settings. It gives no count when it
    /// is cut: what its answers told is counted in its place.
    pub(super) fn check_limits(&mut self, session: &mut Session) -> Result<(), AgentError> {
        let Some(limits) = self.limits else {
            return Ok(());
        };
        let mut used = Usage::default();
        self.live.values().for_each(|usage| used.add(*usage));
        let Some(over) = limits.check_with(session, Usage::default(), used.total_tokens) else {
            return Ok(());
        };
        self.count(session, used);
        Err(AgentError::Limit(over.stopped()))
    }

    /// For the account and its day: the conversation has its own count.
    fn count(&self, session: &mut Session, usage: Usage) {
        session.usage.add(usage);
        if let Some(profile) = self.cfg.model.active().filter(|_| usage.total_tokens > 0) {
            crate::usage::record_agent(
                &self.tools.data_dir,
                &profile.id,
                &profile.model,
                &session.id,
                usage,
            );
        }
    }

    /// Takes the finished blocks of an answer: they come one by one.
    pub(super) fn blocks(&mut self, message: &Value) {
        // What it says of an error in place of the model: the result has it too.
        if message["model"] == "<synthetic>" {
            return;
        }
        let used = &message["usage"];
        if let Some(id) = message["id"].as_str() {
            self.live.insert(id.into(), usage_of(used));
        }
        let fields = [
            "input_tokens",
            "cache_read_input_tokens",
            "cache_creation_input_tokens",
        ];
        let context = fields
            .iter()
            .filter_map(|field| used[*field].as_u64())
            .sum::<u64>() as usize;
        // An agent that tells it apart sends its blocks without any count.
        if context > 0 {
            self.context = context;
        }
        for block in message["content"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") => self
                    .turn
                    .text
                    .push_str(block["text"].as_str().unwrap_or_default()),
                Some("tool_use") => {
                    let (name, args) =
                        translated(block["name"].as_str().unwrap_or_default(), &block["input"]);
                    let id = block["id"].as_str().unwrap_or_default();
                    self.turn
                        .calls
                        .push(ToolCall::new(id.into(), name, args.to_string()));
                }
                _ => {}
            }
        }
    }

    /// Tells what a sub-agent of Claude Code does, as for one of Agion's.
    pub(super) fn sub_agent(&mut self, session: &Session, event: &Value) {
        let Some(parent) = event["parent_tool_use_id"].as_str() else {
            return;
        };
        let session_id = session.id.clone();
        for block in event["message"]["content"].as_array().into_iter().flatten() {
            let steps = self.agents.entry(parent.into()).or_default();
            let told = match block["type"].as_str() {
                Some("text") if event["type"] == "assistant" => AgentEvent::Delta {
                    session_id: session_id.clone(),
                    kind: "content".into(),
                    text: block["text"].as_str().unwrap_or_default().into(),
                },
                Some("tool_use") => {
                    let (name, args) =
                        translated(block["name"].as_str().unwrap_or_default(), &block["input"]);
                    let assessment = assess(&self.tools, &name, &args);
                    steps.push(json!({
                        "id": block["id"], "summary": assessment.summary, "risk": assessment.risk,
                        "at": crate::sessions::now_ms(), "duration_ms": 0, "is_error": false,
                    }));
                    AgentEvent::ToolStarted {
                        session_id: session_id.clone(),
                        call_id: block["id"].as_str().unwrap_or_default().into(),
                        name,
                        args,
                        risk: assessment.risk,
                        summary: assessment.summary,
                        needs_approval: false,
                    }
                }
                Some("tool_result") => {
                    let Some(step) = steps
                        .iter_mut()
                        .find(|step| step["id"] == block["tool_use_id"])
                    else {
                        continue;
                    };
                    let failed = block["is_error"] == true;
                    let duration =
                        (crate::sessions::now_ms() - step["at"].as_i64().unwrap_or(0)).max(0);
                    step["duration_ms"] = json!(duration);
                    step["is_error"] = json!(failed);
                    AgentEvent::ToolFinished {
                        session_id: session_id.clone(),
                        call_id: block["tool_use_id"].as_str().unwrap_or_default().into(),
                        name: String::new(),
                        ok: !failed,
                        duration_ms: duration as u64,
                        output: String::new(),
                        summary: step["summary"].as_str().unwrap_or_default().into(),
                    }
                }
                _ => continue,
            };
            self.host.emit(AgentEvent::SubAgent {
                session_id: session_id.clone(),
                call_id: parent.into(),
                event: Box::new(told),
            });
        }
    }

    /// Files what was written as a message, and shows the calls it makes.
    pub(super) async fn flush(&mut self, session: &mut Session) {
        let turn = std::mem::take(&mut self.turn);
        if turn.text.is_empty() && turn.calls.is_empty() {
            self.turn.partial = turn.partial;
            return;
        }
        let text = Some(turn.text).filter(|text| !text.is_empty());
        self.answered = text.is_some() && turn.calls.is_empty();
        let message = Message::assistant(text, None, turn.calls.clone());
        session.messages.push(message.clone());
        self.host.emit(AgentEvent::Message {
            session_id: session.id.clone(),
            message,
        });
        for call in turn.calls {
            let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
            let assessment = assess(&self.tools, &call.function.name, &args);
            self.started.insert(call.id.clone(), Instant::now());
            self.host.emit(AgentEvent::ToolStarted {
                session_id: session.id.clone(),
                call_id: call.id,
                name: call.function.name,
                args,
                risk: assessment.risk,
                summary: assessment.summary,
                needs_approval: false,
            });
        }
        self.save(session).await;
    }

    /// What its answer rests on. Gives what to tell it when the journal does not follow.
    async fn prove(&self, session: &mut Session) -> Option<String> {
        if !self.cfg.agent.check_claims {
            return None;
        }
        super::super::proofs::attach(
            self.host,
            session,
            &self.tools.data_dir,
            &self.tools.workspace,
        )
        .await
    }

    pub(super) async fn save(&self, session: &mut Session) {
        let seen = self.seen(session);
        if let Some(claude) = &mut session.claude {
            claude.seen = seen;
            if self.context > 0 {
                claude.tokens = self.context;
            }
        }
        self.host.persist(session).await;
    }

    pub(super) async fn results(&mut self, session: &mut Session, event: &Value) {
        for block in event["message"]["content"].as_array().into_iter().flatten() {
            let Some(call) = block["tool_use_id"]
                .as_str()
                .and_then(|id| open_call(session, id))
            else {
                continue;
            };
            let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
            let mut result = result_of(
                &self.tools,
                &call.function.name,
                &args,
                block,
                &event["tool_use_result"],
            );
            let pictures = crate::tools::image::keep_read(&self.tools.data_dir, block);
            if !pictures.is_empty() {
                if let Ok(mut content) = serde_json::from_str::<Value>(&result.content) {
                    content["result"]["previews"] = json!(pictures);
                    result.content = content.to_string();
                }
            }
            self.done(session, call, args, result).await;
        }
    }

    pub(super) async fn done(
        &mut self,
        session: &mut Session,
        call: ToolCall,
        args: Value,
        result: ToolResult,
    ) {
        let assessment = assess(&self.tools, &call.function.name, &args);
        self.tools
            .ledger()
            .note(&self.tools, &call.function.name, &args, &result.content);
        let started = self.started.remove(&call.id);
        let id = call.id.clone();
        let mission = self.crew.and_then(|crew| {
            crew.run
                .missions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id)
        });
        if let Some(mission) = &mission {
            session.usage.add(mission.usage);
        }
        let done = Done {
            call_id: call.id,
            name: call.function.name,
            args,
            result,
            risk: assessment.risk,
            summary: assessment.summary,
            duration_ms: started.map_or(0, |started| started.elapsed().as_millis() as u64),
            agent: mission.map(|mission| mission.told).or_else(|| {
                let steps = self.agents.remove(&id)?;
                Some(json!({"started_at": steps.first().map(|step| step["at"].clone()), "steps": steps}))
            }),
        };
        finish(self.host, session, done).await;
        // Next to its call, which another model wants there: this one may have
        // written more in the meantime.
        let holds = |message: &Message| {
            message
                .tool_calls
                .iter()
                .flatten()
                .any(|call| call.id == id)
        };
        if let (Some(at), Some(last)) = (
            session.messages.iter().rposition(holds),
            session.messages.pop(),
        ) {
            let results = session.messages[at + 1..]
                .iter()
                .take_while(|message| message.role == "tool")
                .count();
            session.messages.insert(at + 1 + results, last);
        }
    }

    /// Whether it may make a call, by Agion's rules, then by the user.
    pub(super) async fn permission(
        &mut self,
        session: &Session,
        request: &Value,
    ) -> Result<Value, AgentError> {
        let refused = |message: &str| json!({"behavior": "deny", "message": message});
        let (name, args) = translated(
            request["tool_name"].as_str().unwrap_or_default(),
            &request["input"],
        );
        let known = ToolRegistry::find(&name).is_some();
        let agent = &self.cfg.agent;
        let leaves = self.cfg.holds_agents() && args[LEAVES] == true;
        let mut tools = unheld(&self.tools);
        // The sandbox of Claude Code holds what its own shell runs.
        tools.sandbox_enabled = self.cfg.holds_agents()
            && !leaves
            && self.who == Program::ClaudeCode
            && request["tool_name"] == "Bash";
        let mut assessment = assess(&tools, &name, &args);
        if let Some(reason) = &assessment.invalid {
            return Ok(refused(reason));
        }
        // It asks for what it does not know to be harmless.
        let mutates = if known {
            ToolRegistry::mutates(&tools, &name, &args)
        } else {
            true
        };
        if self.cfg.agent.plan_mode && mutates {
            return Ok(refused(
                "Mode plan actif : décris cette action dans le plan au lieu de l'exécuter.",
            ));
        }
        if leaves {
            // Claude Code already keeps it inside in that mode.
            if agent.approval_mode == ApprovalMode::AutoAll && self.who != Program::ClaudeCode {
                return Ok(refused("Cette commande reste dans le sandbox : personne ne valide ici une sortie. Fais autrement, ou dis à l'utilisateur de la lancer."));
            }
            let why = assessment
                .why
                .take()
                .map(|why| format!(" {why}"))
                .unwrap_or_default();
            assessment.why = Some(format!(
                "Cette commande sort du sandbox de {}.{why}",
                self.who.name()
            ));
        }
        let risk = if known { assessment.risk } else { Risk::Write };
        let mut asks = should_ask(agent.approval_mode, &assessment);
        let rules = (asks && !leaves && agent.approval_mode != ApprovalMode::AlwaysAsk)
            .then(|| ToolRegistry::rules(&tools, &name, &args, &assessment))
            .flatten();
        if let Some(rules) = &rules {
            asks = !covered(self.host, rules).await;
        }
        if asks {
            let approval = ApprovalRequest {
                session_id: session.id.clone(),
                call_id: uuid::Uuid::new_v4().to_string(),
                name: name.clone(),
                args: args.clone(),
                risk,
                summary: assessment.summary.clone(),
                reason: assessment.why.clone().unwrap_or_else(|| {
                    format!(
                        "{} attend ton accord : chaque action le demande dans ce mode.",
                        self.who.name()
                    )
                }),
                always: rules.map(|rules| rules.offered().clone()),
            };
            let allowed = ask(self.host, approval, Vec::new()).await.is_some();
            if self.host.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if self.host.unanswered() {
                return Err(AgentError::Unanswered(assessment.summary));
            }
            if !allowed {
                return Ok(refused("L'utilisateur a refusé cette action. N'insiste pas : explique ce que tu voulais faire ou propose autre chose."));
            }
        }
        self.keep_copy(
            request["tool_use_id"].as_str().unwrap_or_default(),
            &name,
            &args,
        );
        Ok(json!({"behavior": "allow", "updatedInput": request["input"]}))
    }

    /// Saves what the call is about to change, as Agion's own tools do.
    pub(super) fn keep_copy(&mut self, call: &str, name: &str, args: &Value) {
        match name {
            "write_file" | "edit_file" => {
                if let Some(path) = args["path"].as_str() {
                    self.tools.backup(
                        &[Path::new(path)],
                        &format!("modification par {}", self.who.name()),
                    );
                }
            }
            "delete_path" | "move_path" => {
                let paths: Vec<&Path> = ["path", "source", "destination"]
                    .iter()
                    .filter_map(|field| args[*field].as_str())
                    .map(Path::new)
                    .collect();
                self.tools
                    .backup(&paths, &format!("modification par {}", self.who.name()));
            }
            "run_command" => {
                if let Some(watched) = self.tools.watch(crate::backup::SHELL) {
                    self.commands.insert(call.into(), watched);
                }
            }
            _ => {}
        }
    }

    pub(super) fn ended(&self, session: &mut Session, event: &Value) -> Result<Usage, AgentError> {
        let usage = usage_of(&event["usage"]);
        self.count(session, usage);
        if event["is_error"] == true || event["subtype"] != "success" {
            let errors = event["errors"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join("\n");
            let why = event["result"]
                .as_str()
                .filter(|text| !text.is_empty())
                .unwrap_or(&errors);
            if event["limit"] == true || is_limit(why) {
                return Err(AgentError::Llm(LlmError::Limit {
                    program: self.who,
                    message: why.into(),
                    until: self.limited,
                }));
            }
            return Err(self.failed(if why.is_empty() {
                "le travail s'est arrêté sur une erreur."
            } else {
                why
            }));
        }
        let window = event["modelUsage"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(_, model)| model["contextWindow"].as_u64())
            .max();
        if let Some(window) = window.filter(|_| self.context > 0) {
            let limit = Some(self.cfg.agent.context_limit as usize)
                .filter(|limit| *limit > 0)
                .unwrap_or(usize::MAX);
            self.host.emit(AgentEvent::Context {
                session_id: session.id.clone(),
                tokens: self.context,
                budget: limit.min(window as usize),
            });
        }
        Ok(usage)
    }

    /// Leaves a conversation any model can take over: what was shown is kept,
    /// and each call has its result.
    pub(super) async fn close(&mut self, session: &mut Session, broken: bool) {
        self.flush(session).await;
        let partial = std::mem::take(&mut self.turn.partial);
        if broken && !partial.trim().is_empty() {
            session
                .messages
                .push(Message::assistant(Some(partial), None, Vec::new()));
        }
        let open: Vec<ToolCall> = session
            .messages
            .iter()
            .flat_map(|message| message.tool_calls.iter().flatten())
            .cloned()
            .collect();
        for call in open {
            if open_call(session, &call.id).is_some() {
                let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
                self.done(session, call, args, ToolResult::error("appel interrompu"))
                    .await;
            }
        }
        session.touch();
        self.save(session).await;
    }
}

pub(super) fn answer_line(id: &Value, response: Value) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": response}})
}

/// The call `id`, as long as it has no result.
pub(super) fn open_call(session: &Session, id: &str) -> Option<ToolCall> {
    if session
        .messages
        .iter()
        .any(|message| message.tool_call_id.as_deref() == Some(id))
    {
        return None;
    }
    session
        .messages
        .iter()
        .rev()
        .flat_map(|message| message.tool_calls.iter().flatten())
        .find(|call| call.id == id)
        .cloned()
}
