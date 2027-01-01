//! Runs the tool calls of a turn: checks, approval, execution, results.

use super::*;

impl<'a> Run<'a> {
    /// Runs the turn's calls in order. On cancel or error, every call left
    /// still gets a result before the error goes up.
    pub(super) async fn run_calls(
        &mut self,
        session: &mut Session,
        tool_calls: Vec<ToolCall>,
        truncated: bool,
    ) -> Result<(), AgentError> {
        let (mut repeated, mut fresh) = (false, false);
        let first = session.messages.len();
        let mut ready = HashMap::new();
        // From here on, a call made through use_tool is the call of that tool.
        let tool_calls: Vec<ToolCall> = tool_calls
            .into_iter()
            .map(|call| self.unwrapped(call))
            .collect();
        let mut pending = tool_calls.into_iter();
        while let Some(call) = pending.next() {
            let mut outcome = self.check_cancelled();
            if outcome.is_ok() && !ready.contains_key(&call.id) {
                let next: Vec<&ToolCall> =
                    std::iter::once(&call).chain(pending.as_slice()).collect();
                outcome = self.run_together(&session.id, &next, &mut ready).await;
            }
            let outcome = match outcome {
                Ok(()) => {
                    let ready = ready.remove(&call.id);
                    self.call_tool(session, call.clone(), truncated, ready)
                        .await
                }
                Err(error) => Err(error),
            };
            match outcome {
                Ok(true) => repeated = true,
                Ok(false) => fresh = true,
                Err(error) => {
                    self.reject_all(session, std::iter::once(call).chain(pending), &error)
                        .await;
                    return Err(error);
                }
            }
        }
        // Once a step: five images looked at again together are one repeat.
        if repeated && !fresh {
            self.repeats += 1;
            self.answer_only |= self.repeats >= MAX_REPEATED_STEPS;
        } else {
            self.repeats = 0;
        }
        self.count_errors(&session.messages[first..]);
        Ok(())
    }

    /// The tool behind a call to `use_tool`; the call itself when it only asks
    /// for a manual, or makes no sense: `call_tool` answers it.
    pub(super) fn unwrapped(&self, call: ToolCall) -> ToolCall {
        let mut call = match parse_tool_args(&call.function.arguments)
            .and_then(|args| on_demand::read(&call, &args))
        {
            Ok(on_demand::Asked::Run(run)) if call.function.name == on_demand::USE_TOOL => run,
            _ => call,
        };
        if let Ok(mut args) = parse_tool_args(&call.function.arguments) {
            let repaired = crate::tools::schema::repair_names(
                &self.definitions,
                &call.function.name,
                &mut args,
            );
            let named = call.function.name == DELEGATE && self.take_role(&mut args);
            if repaired || named {
                call.function.arguments = args.to_string();
            }
        }
        call
    }

    /// Gives a mission the model, the effort and the rights of the sub-agent of
    /// the user it names, whatever the call says. True when it names one.
    pub(super) fn take_role(&self, args: &mut Value) -> bool {
        let agents = &self.cfg.agent.custom_agents;
        let Some(agent) = agents
            .iter()
            .find(|agent| args["agent"].as_str() == Some(agent.name.trim()))
        else {
            return false;
        };
        args["write"] = json!(agent.write);
        if !agent.effort.is_empty() {
            args["effort"] = json!(agent.effort);
        }
        if !agent.model.is_empty() {
            let known = self
                .models
                .iter()
                .find(|choice| choice.is(&agent.profile, &agent.model));
            // An unknown name is refused, with the list of those allowed.
            args["model"] = json!(known.map_or(&agent.model, |choice| &choice.key));
        }
        true
    }

    /// Answers a call to `use_tool` that runs nothing.
    pub(super) fn manual(&self, call: &ToolCall) -> Done {
        let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
        let asked = on_demand::read(call, &args);
        let result = match &asked {
            Ok(on_demand::Asked::Manual(name)) => on_demand::manual(&self.definitions, name)
                .ok_or_else(|| {
                    format!(
                        "« {name} » n'est pas dans la liste de {}",
                        on_demand::USE_TOOL
                    )
                }),
            Ok(on_demand::Asked::Run(_)) => Err("appel illisible".into()),
            Err(error) => Err(error.clone()),
        };
        let summary = match asked {
            Ok(on_demand::Asked::Manual(name)) => format!("Mode d'emploi : {name}"),
            _ => "Arguments invalides".into(),
        };
        let mut done = Done::rejected(call, args, &summary, String::new());
        done.result = ToolRegistry::wrap(result, self.tools.output_cap);
        done
    }

    /// Runs the calls at the head of `calls` at the same time, as long as they
    /// only read and need nobody's approval, and puts their results in `ready`.
    /// A call that writes stops the list: what follows may depend on it. Sub-agents
    /// may write: missions asked together are independent, and each write asks.
    pub(super) async fn run_together(
        &self,
        session_id: &str,
        calls: &[&ToolCall],
        ready: &mut HashMap<String, (ToolResult, u64)>,
    ) -> Result<(), AgentError> {
        let mut batch: Vec<(&ToolCall, Value, crate::tools::Assessment)> = Vec::new();
        for call in calls {
            let name = call.function.name.as_str();
            let Some(args) = parse_tool_args(&call.function.arguments)
                .ok()
                .filter(|args| {
                    crate::tools::schema::validate_tool_arguments(&self.definitions, name, args)
                        .is_ok()
                })
            else {
                break;
            };
            // An MCP server may ask a question. Sub-agents work side by side,
            // but not with quick reads: those would show only once they end.
            let agent = name == DELEGATE;
            let plain = if agent {
                self.delegates_online(&args)
            } else {
                matches!(
                    ToolRegistry::find(name).map(|spec| &spec.handler),
                    Some(Handler::Blocking(_) | Handler::Async(_))
                )
            };
            let assessment = ToolRegistry::assess(&self.tools, name, &args);
            let alone = !plain
                || batch.first().is_some_and(|(first, ..)| (first.function.name == DELEGATE) != agent)
                || LIVE.contains(&name)
                || assessment.invalid.is_some()
                || (ToolRegistry::mutates(&self.tools, name, &args) && (!agent || self.read_only()))
                || should_ask(self.cfg.agent.approval_mode, &assessment)
                || self.hooked(name)
                || self.seen.contains_key(&format!("{name}|{args}"))
                // The second of two identical calls is answered by the first.
                || batch.iter().any(|(other, known, _)| other.id == call.id || (other.function.name == name && *known == args));
            if alone {
                break;
            }
            batch.push((call, args, assessment));
        }
        if batch.len() < 2 {
            return Ok(());
        }
        for (call, args, assessment) in &batch {
            self.host.emit(AgentEvent::ToolStarted {
                session_id: session_id.to_string(),
                call_id: call.id.clone(),
                name: call.function.name.clone(),
                args: args.clone(),
                risk: assessment.risk,
                summary: assessment.summary.clone(),
                needs_approval: false,
            });
        }
        let most = if batch[0].0.function.name == DELEGATE {
            AGENTS
        } else {
            PARALLEL
        };
        let runs: Vec<_> = batch
            .iter()
            .map(|(call, args, _)| {
                async move {
                    let started = Instant::now();
                    let name = call.function.name.as_str();
                    let result = if name == DELEGATE {
                        ToolRegistry::wrap(
                            self.delegate(session_id, &call.id, args).await,
                            self.tools.output_cap,
                        )
                    } else {
                        self.execute(name, args).await
                    };
                    (
                        call.id.clone(),
                        (result, started.elapsed().as_millis() as u64),
                    )
                }
                .boxed()
            })
            .collect();
        let all = futures_util::stream::iter(runs)
            .buffer_unordered(most)
            .collect::<Vec<_>>();
        tokio::select! {
            done = all => ready.extend(done),
            _ = crate::llm::cancelled(self.host.cancel_token()) => return Err(AgentError::Cancelled),
        }
        Ok(())
    }

    pub(super) async fn execute(&self, name: &str, args: &Value) -> ToolResult {
        // A skill is meant to be read in full: its text may be long, as far as
        // the context of the model leaves room for it.
        let cap = if name == "load_skill" {
            self.tools
                .output_cap
                .max(60_000)
                .min(self.budget.saturating_mul(2).max(4_000))
        } else {
            self.tools.output_cap
        };
        let run = ToolRegistry::execute(&self.tools, name, args, cap);
        match tokio::time::timeout(TOOL_TIMEOUT, run).await {
            Ok(result) => result,
            Err(_) => ToolResult::error("outil interrompu : délai dépassé"),
        }
    }

    /// The same error step after step, refused arguments included: the model is
    /// made to answer, even when it changes its arguments each time.
    pub(super) fn count_errors(&mut self, results: &[Message]) {
        let failed = |message: &Message| {
            message
                .meta
                .as_ref()
                .is_some_and(|meta| meta["is_error"] == true)
        };
        let changed = results.iter().any(|message| {
            !failed(message)
                && message.name.as_deref().is_some_and(|name| {
                    let args = message
                        .meta
                        .as_ref()
                        .map(|meta| &meta["args"])
                        .unwrap_or(&Value::Null);
                    ToolRegistry::mutates(&self.tools, name, args)
                })
        });
        if changed {
            self.errors.clear();
        }
        // Once a step: five parallel calls refused together are one failure.
        let seen: HashSet<String> = results
            .iter()
            .filter(|message| failed(message))
            // Repeated calls have their own count, which forgives a fresh one.
            .filter(|message| {
                let content = message.content.as_deref().unwrap_or("");
                !content.contains(ALREADY_RUN)
            })
            .map(|message| {
                format!(
                    "{}|{}",
                    message.name.as_deref().unwrap_or(""),
                    message.content.as_deref().unwrap_or("")
                )
            })
            .collect();
        for error in seen {
            let count = self.errors.entry(error).or_default();
            *count += 1;
            self.answer_only |= *count >= MAX_SAME_ERRORS;
        }
    }

    /// Every call needs its result, or the API rejects all later requests
    /// of the conversation.
    pub(super) async fn reject_all(
        &self,
        session: &mut Session,
        calls: impl Iterator<Item = ToolCall>,
        error: &AgentError,
    ) {
        let reason = match error {
            AgentError::Cancelled => "appel annulé par l'utilisateur",
            AgentError::Unanswered(_) => "personne n'a répondu à la demande d'accord : l'appel n'a pas abouti. Vérifie ce qui est déjà fait, puis refais-le s'il est toujours utile.",
            _ => "appel interrompu",
        };
        for call in calls {
            let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
            let done = Done::rejected(&call, args, "Appel annulé", reason.to_string());
            self.finish(session, done).await;
        }
    }

    /// Runs one tool call and stores its result, already known when the call
    /// ran with others. Returns true when the call repeated an earlier one.
    pub(super) async fn call_tool(
        &mut self,
        session: &mut Session,
        call: ToolCall,
        truncated: bool,
        ready: Option<(ToolResult, u64)>,
    ) -> Result<bool, AgentError> {
        let name = call.function.name.clone();
        if name == on_demand::USE_TOOL {
            let done = self.manual(&call);
            // A manual asked for again is a loop like any other.
            let signature = format!("{name}|{}", call.function.arguments);
            let again =
                !done.result.is_error && self.seen.insert(signature, done.result.clone()).is_some();
            self.finish(session, done).await;
            return Ok(again);
        }
        let Some(args) = self.checked_args(session, &call, truncated).await else {
            return Ok(false);
        };

        let assessment = ToolRegistry::assess(&self.tools, &name, &args);
        let mutates = ToolRegistry::mutates(&self.tools, &name, &args);
        if self.read_only() && mutates {
            let reason = self.read_only_refusal().to_string();
            let done = Done::rejected(&call, args, &assessment.summary, reason);
            self.finish(session, done).await;
            return Ok(false);
        }

        let signature = format!("{name}|{args}");
        // The user may change a file between two `git status`.
        let cacheable = !LIVE.contains(&name.as_str())
            && name != "run_command"
            && (name != "view_image" || still_shown(&session.messages, &args));
        let policy = match self.writes.get(&signature) {
            Some(&runs) if runs >= MAX_SAME_WRITES => Repeat::Refused(runs),
            _ => repeat_policy(&self.seen, &self.mutations, &signature, cacheable, mutates),
        };
        match policy {
            Repeat::Cached(cached) => {
                let done = Done {
                    call_id: call.id,
                    name,
                    args,
                    result: with_repeat_note(&cached),
                    risk: assessment.risk,
                    summary: assessment.summary,
                    duration_ms: 0,
                    agent: None,
                };
                self.finish(session, done).await;
                return Ok(true);
            }
            Repeat::Refused(runs) => {
                let error = format!("cet appel a déjà été exécuté {runs} fois à l'identique : il n'a pas été relancé. Sers-toi du résultat déjà obtenu ou fais autrement. Pour attendre une commande, utilise command_status avec wait_secs.");
                let done = Done::rejected(&call, args, &assessment.summary, error);
                self.finish(session, done).await;
                return Ok(true);
            }
            Repeat::Fresh => {}
        }

        if let Some((result, duration_ms)) = ready {
            self.remember(signature, mutates, cacheable, &result);
            let result = self.with_folder_rules(&name, &args, result);
            let (risk, summary) = (assessment.risk, assessment.summary);
            let agent = self.settle(session, &call.id);
            self.finish(
                session,
                Done {
                    call_id: call.id,
                    name,
                    args,
                    result,
                    risk,
                    summary,
                    duration_ms,
                    agent,
                },
            )
            .await;
            return Ok(false);
        }

        // The missions act through calls of their own.
        if (mutates || self.hooked(&name)) && name != DELEGATE && assessment.invalid.is_none() {
            let host = self.host;
            let blocked = tokio::select! {
                blocked = crate::tools::hooks::before_action(&self.tools, &name, &args) => blocked,
                _ = crate::llm::cancelled(host.cancel_token()) => return Err(AgentError::Cancelled),
            };
            if let Some(reason) = blocked {
                self.finish(
                    session,
                    Done::rejected(&call, args, &assessment.summary, reason),
                )
                .await;
                return Ok(false);
            }
        }

        // ask_user is itself the question.
        let mut needs_approval = assessment.invalid.is_none()
            && name != "ask_user"
            && should_ask(self.cfg.agent.approval_mode, &assessment);
        // « Tout valider » keeps its word: the rules only lighten auto_safe.
        let rules = if needs_approval && self.cfg.agent.approval_mode == ApprovalMode::AutoSafe {
            ToolRegistry::rules(&self.tools, &name, &args, &assessment)
        } else {
            None
        };
        if let Some(rules) = &rules {
            needs_approval = !covered(self.host, rules).await;
        }
        self.host.emit(AgentEvent::ToolStarted {
            session_id: session.id.clone(),
            call_id: call.id.clone(),
            name: name.clone(),
            args: args.clone(),
            risk: assessment.risk,
            summary: assessment.summary.clone(),
            needs_approval,
        });

        let denied = if needs_approval {
            self.deny(
                session,
                &call,
                &args,
                &assessment,
                rules.map(|rules| rules.offered().clone()),
            )
            .await?
        } else {
            false
        };

        let started = Instant::now();
        // Stop n'attend pas la fin de l'outil : l'abandonner l'arrête, et
        // run_calls lui donne le résultat « appel annulé ».
        let host = self.host;
        let result = tokio::select! {
            result = async {
                let result = self.run_tool(session, &call.id, &name, &args, &assessment, denied).await;
                self.check_edit(&name, &args, result).await
            } => result,
            _ = crate::llm::cancelled(host.cancel_token()) => return Err(AgentError::Cancelled),
        };
        // Asked by this call, or by the sub-agent it started. run_calls gives
        // the call its result.
        if host.unanswered() {
            return Err(AgentError::Unanswered(assessment.summary));
        }
        if name == "compact" && !result.is_error {
            // What it read is no longer in its context: reading it again is not a loop.
            self.seen.clear();
            self.folders.clear();
            self.repeats = 0;
        }
        if !denied && assessment.invalid.is_none() {
            if !result.is_error && FILE_WRITES.contains(&name.as_str()) {
                *self.writes.entry(signature.clone()).or_default() += 1;
            }
            self.remember(signature, mutates, cacheable, &result);
        }
        let result = self.with_folder_rules(&name, &args, result);

        let agent = self.settle(session, &call.id);
        let done = Done {
            call_id: call.id,
            name,
            args,
            result,
            risk: assessment.risk,
            summary: assessment.summary,
            duration_ms: started.elapsed().as_millis() as u64,
            agent,
        };
        self.finish(session, done).await;
        Ok(false)
    }

    /// Adds to the result of a call on a file the instructions of the folders
    /// it is in, below the workspace: the prompt only holds those of the root.
    pub(super) fn with_folder_rules(
        &mut self,
        name: &str,
        args: &Value,
        result: ToolResult,
    ) -> ToolResult {
        let reads = ["read_file", "code_outline", "list_dir", "search_text"].contains(&name)
            || FILE_WRITES.contains(&name);
        if !reads || result.is_error || self.cfg.run_chat {
            return result;
        }
        let paths = crate::tools::action_paths(&self.tools, name, args);
        let Ok(mut value) = serde_json::from_str::<Value>(&result.content) else {
            return result;
        };
        let found = prompt::folder_rules(&self.tools.workspace, &paths, &mut self.folders);
        if found.is_empty() || !value["result"].is_object() {
            return result;
        }
        value["result"]["folder_instructions"] = json!(found);
        ToolResult {
            content: value.to_string(),
            is_error: false,
        }
    }

    /// Adds to the result of a change the errors it leaves in the file, so that
    /// the model corrects them at once.
    /// Runs the user's hooks first: they may rewrite the file.
    pub(super) async fn check_edit(
        &self,
        name: &str,
        args: &Value,
        result: ToolResult,
    ) -> ToolResult {
        if result.is_error
            || !(FILE_WRITES.contains(&name)
                || name == "code_navigation" && args["action"] == "rename")
        {
            return result;
        }
        let Ok(mut value) = serde_json::from_str::<Value>(&result.content) else {
            return result;
        };
        if !value["result"].is_object() {
            return result;
        }
        let files =
            crate::tools::navigation::changed_files(&self.tools, name, args, &value["result"]);
        let hooks = crate::tools::hooks::after_change(&self.tools, &files).await;
        // Starting a language server runs code of the project: only where the
        // user lets commands run without asking.
        let start =
            self.cfg.agent.shell_enabled && self.cfg.agent.approval_mode == ApprovalMode::AutoAll;
        let problems = crate::tools::navigation::after_edit(&self.tools, &files, start).await;
        if problems.is_empty() && hooks.is_empty() {
            return result;
        }
        if !hooks.is_empty() {
            value["result"]["hooks"] = json!(hooks);
        }
        if !problems.is_empty() {
            value["result"]["problems"] = json!(problems);
            value["result"]["problems_note"] =
                json!("Le fichier est enregistré, mais il contient ces erreurs. Corrige celles que tu viens de créer ; si le fichier n'est pas fini, continue.");
        }
        ToolResult {
            content: value.to_string(),
            is_error: false,
        }
    }

    /// Parses and checks the call's arguments. A bad call gets its error as
    /// its result, and None comes back.
    pub(super) async fn checked_args(
        &self,
        session: &mut Session,
        call: &ToolCall,
        truncated: bool,
    ) -> Option<Value> {
        let done = match parse_tool_args(&call.function.arguments) {
            // It copies one of its old calls, which it no longer sees whole.
            Ok(args) if crate::sessions::holds_cut_text(&args) => {
                let error = "un argument contient « caractères en tout, coupé par Agion » : ce texte vient d'un ancien appel raccourci dans ton contexte. Rien n'a été fait. Écris l'argument en entier ; son texte complet est dans le fichier que l'ancien appel indique, s'il en indique un".to_string();
                Done::rejected(call, args, "Arguments invalides", error)
            }
            Ok(args) => {
                let name = &call.function.name;
                match crate::tools::schema::validate_tool_arguments(&self.definitions, name, &args)
                {
                    Ok(()) => return Some(args),
                    // Some servers send `{}` in place of arguments they could
                    // not read, most often because the answer was cut.
                    Err(error) if args.as_object().is_some_and(|args| args.is_empty()) => {
                        let error =
                            format!("{error}. Les arguments sont arrivés vides : {CUT_ARGUMENTS}");
                        Done::rejected(call, args, "Arguments invalides", error)
                    }
                    Err(error) => {
                        // Called without its manual: here it is.
                        let manual = on_demand::manual(&self.definitions, name)
                            .filter(|_| on_demand::active(&self.sent));
                        let error = manual.map_or(error.clone(), |manual| {
                            format!("{error}. Mode d'emploi : {manual}")
                        });
                        Done::rejected(call, args, "Arguments invalides", error)
                    }
                }
            }
            Err(error) => {
                let error = if truncated {
                    format!("les arguments sont incomplets : {CUT_ARGUMENTS}")
                } else {
                    error
                };
                Done::rejected(call, json!({}), "Arguments invalides", error)
            }
        };
        self.finish(session, done).await;
        None
    }

    pub(super) fn read_only_refusal(&self) -> &'static str {
        if self.mode == Mode::Plan {
            "mode plan actif : cette action modifierait l'ordinateur. Décris-la dans le plan au lieu de l'exécuter."
        } else {
            "un sous-agent travaille en lecture seule"
        }
    }

    /// Asks for approval. Returns true when the call is refused.
    pub(super) async fn deny(
        &self,
        session: &Session,
        call: &ToolCall,
        args: &Value,
        assessment: &crate::tools::Assessment,
        always: Option<AllowRule>,
    ) -> Result<bool, AgentError> {
        // A sub-agent has nobody to ask.
        let denied = self.mode == Mode::SubAgent
            || !self.ask_user(session, call, args, assessment, always).await;
        self.check_cancelled()?;
        Ok(denied)
    }

    pub(super) async fn run_tool(
        &mut self,
        session: &mut Session,
        call_id: &str,
        name: &str,
        args: &Value,
        assessment: &crate::tools::Assessment,
        denied: bool,
    ) -> ToolResult {
        if denied && self.mode == Mode::SubAgent {
            // Nobody was asked: it only reads.
            let why = assessment
                .why
                .as_deref()
                .unwrap_or("Cet appel demande l'accord de l'utilisateur.");
            ToolResult::error(format!("un sous-agent en lecture seule ne peut pas faire cet appel. {why} Fais autrement, ou dis-le dans ta réponse."))
        } else if denied {
            ToolResult::error(
                "l'utilisateur a refusé cet appel. N'insiste pas : explique ce que tu voulais faire ou propose autre chose.",
            )
        } else if let Some(reason) = &assessment.invalid {
            ToolResult::error(reason.clone())
        } else if matches!(
            ToolRegistry::find(name).map(|spec| &spec.handler),
            Some(Handler::Agent)
        ) {
            let outcome = match name {
                "ask_user" => self.question(&session.id, args).await,
                "compact" => self.compact(session, args).await,
                "mcp_manage" => self.mcp_manage(args).await,
                crate::peers::SEE | crate::peers::TELL => self.host.peers(name, args).await,
                _ => self.delegate(&session.id, call_id, args).await,
            };
            ToolRegistry::wrap(outcome, self.tools.output_cap)
        } else if let Some(tool) = self.tools.mcp_tool(name) {
            // No TOOL_TIMEOUT here: the user may take a while to answer the server.
            let session_id = session.id.as_str();
            let ask = |question, choices| {
                self.ask_mcp(session_id, name, assessment, question, choices)
                    .boxed()
            };
            let outcome =
                crate::mcp::call_asking(&self.tools.tools.mcp_servers, tool, args, &ask).await;
            ToolRegistry::wrap(outcome, self.tools.output_cap)
        } else {
            self.execute(name, args).await
        }
    }

    /// `mcp_manage`: the agent reads and changes the MCP servers of the settings.
    pub(super) async fn mcp_manage(&self, args: &Value) -> Result<Value, String> {
        let action = crate::tools::str_or(args, "action", "list").to_ascii_lowercase();
        let mut servers = self.host.mcp_servers().await?;
        if action == "list" {
            return Ok(json!({"servers": crate::tools::mcp_manage::describe(&servers)}));
        }
        if action == "test" {
            let name = crate::tools::str_arg(args, "name")?;
            let server = servers
                .iter()
                .find(|server| server.name == name)
                .ok_or_else(|| format!("aucun serveur MCP nommé « {name} »"))?;
            let tools = crate::mcp::list_tools(server).await?;
            let listed: Vec<Value> = tools
                .iter()
                .map(|tool| json!({"name": tool.tool, "description": crate::tools::truncate_chars(&tool.description, 160).0}))
                .collect();
            return Ok(json!({"server": name, "tools": listed}));
        }
        let (done, stopped) = crate::tools::mcp_manage::change(&mut servers, &action, args)?;
        // Those of the plugins are not saved: they come back from their plugin.
        let saved: Vec<crate::config::McpServer> = servers
            .into_iter()
            .filter(|server| server.cwd.is_empty())
            .collect();
        self.host.save_mcp_servers(saved).await?;
        for name in &stopped {
            crate::mcp::stop(name);
        }
        let mut done = done;
        done["note"] =
            json!("Enregistré. Le changement sert à partir du prochain message de l'utilisateur.");
        Ok(done)
    }

    /// `compact`: the agent itself shortens the conversation it works in.
    pub(super) async fn compact(
        &self,
        session: &mut Session,
        args: &Value,
    ) -> Result<Value, String> {
        let focus = crate::tools::opt_str(args, "focus");
        let done = crate::context::compact_with(
            Some(crate::context::Writer::Client(self.client)),
            self.cfg,
            session,
            self.host.cancel_token(),
            focus.as_deref(),
        )
        .await
        .map_err(|error| error.to_string())?;
        if done.summarized_messages == 0 {
            return Ok(json!({
                "compacted": false,
                "note": "La conversation est déjà courte : rien à résumer. Continue la tâche."
            }));
        }
        self.host.persist(session).await;
        self.host.emit(AgentEvent::ContextCompacted {
            session_id: session.id.clone(),
            summarized_messages: done.summarized_messages,
            tokens: done.after,
            budget: self.budget,
        });
        Ok(json!({
            "compacted": true,
            "summarized_messages": done.summarized_messages,
            "tokens_before": done.before,
            "tokens_after": done.after,
            "note": "Les échanges anciens sont remplacés par un résumé ; les derniers restent tels quels. Continue la tâche sans refaire ce qui est déjà fait."
        }))
    }

    /// Bookkeeping after a call that ran: a read is kept for identical
    /// calls, a change on disk drops them.
    pub(super) fn remember(
        &mut self,
        signature: String,
        mutates: bool,
        cacheable: bool,
        result: &ToolResult,
    ) {
        if mutates {
            // The disk changed: earlier reads may be stale.
            self.seen.clear();
        }
        if mutates || signature.starts_with(COMMAND) {
            // A change or an answer never seen is work, and starts the count again:
            // edit, check, edit, check. Two commands taking turns and always
            // giving the same are not.
            let known = if signature.starts_with(COMMAND) {
                // A log that moves on, or a command that waits, is not a loop.
                let (output, waited) = steady_output(&result.content);
                let output = Sha256::digest(output).into();
                self.outputs.insert(signature.clone(), output) == Some(output) && !waited
            } else {
                self.mutations.contains_key(&signature)
            };
            if !known {
                self.mutations.clear();
            }
            *self.mutations.entry(signature).or_default() += 1;
        } else if cacheable && !result.is_error {
            // An error may pass: a page that timed out, a file not written yet.
            self.seen.insert(signature, result.clone());
        }
    }

    /// A command goes through the user's hooks even when it only reads.
    fn hooked(&self, name: &str) -> bool {
        name == "run_command"
            && self
                .tools
                .hooks
                .iter()
                .any(|hook| hook.when == crate::config::HookWhen::Before)
    }

    pub(super) async fn finish(&self, session: &mut Session, done: Done) {
        self.tools
            .ledger()
            .note(&self.tools, &done.name, &done.args, &done.result.content);
        finish(self.host, session, done).await;
    }
}

/// Stores a finished call as a message, and announces it.
pub(super) async fn finish(host: &dyn AgentHost, session: &mut Session, done: Done) {
    let mut meta = json!({
        "tool": done.name,
        "risk": done.risk,
        "summary": done.summary,
        "args": done.args,
        "duration_ms": done.duration_ms,
        "is_error": done.result.is_error
    });
    if let Some(agent) = done.agent {
        meta["agent"] = agent;
    }
    let message = Message::tool(
        done.call_id.clone(),
        done.name.clone(),
        done.result.content.clone(),
    )
    .with_meta(meta);
    session.messages.push(message.clone());
    session.touch();

    host.emit(AgentEvent::ToolFinished {
        session_id: session.id.clone(),
        call_id: done.call_id,
        name: done.name,
        ok: !done.result.is_error,
        duration_ms: done.duration_ms,
        output: crate::tools::truncate_chars(&done.result.content, 4000).0,
        summary: done.summary,
    });
    host.emit(AgentEvent::Message {
        session_id: session.id.clone(),
        message,
    });
    host.persist(session).await;
}

/// A finished tool call, ready to be stored and announced.
pub(super) struct Done {
    pub(super) call_id: String,
    pub(super) name: String,
    pub(super) args: Value,
    pub(super) result: ToolResult,
    pub(super) risk: Risk,
    pub(super) summary: String,
    pub(super) duration_ms: u64,
    /// What a sub-agent did, for the interface: the model only gets its answer.
    pub(super) agent: Option<Value>,
}

impl Done {
    /// A call refused before it ran.
    pub(super) fn rejected(call: &ToolCall, args: Value, summary: &str, error: String) -> Self {
        Self {
            call_id: call.id.clone(),
            name: call.function.name.clone(),
            args,
            result: ToolResult::error(error),
            risk: Risk::Read,
            summary: summary.to_string(),
            duration_ms: 0,
            agent: None,
        }
    }
}

pub(super) fn parse_tool_args(raw: &str) -> Result<Value, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(json!({}));
    }
    serde_json::from_str(trimmed).or_else(|first_error| {
        serde_json::from_str(&crate::tools::schema::repair_json(trimmed)).map_err(|_| {
            format!("arguments JSON invalides ({first_error}). Refais l'appel avec un JSON valide.")
        })
    })
}

pub(super) fn should_ask(mode: ApprovalMode, assessment: &crate::tools::Assessment) -> bool {
    match mode {
        ApprovalMode::AlwaysAsk => true,
        ApprovalMode::AutoAll => false,
        ApprovalMode::AutoSafe => assessment.why.is_some(),
    }
}

/// Whether the user said yes once and for all: to this call, or to each kind
/// of command it is made of.
pub(super) async fn covered(host: &dyn AgentHost, rules: &crate::tools::Rules) -> bool {
    if host.always_allowed(&rules.exact).await {
        return true;
    }
    for kind in &rules.kinds {
        if !host.always_allowed(kind).await {
            return false;
        }
    }
    !rules.kinds.is_empty()
}

/// Signature of a command, whose answer may change: never served again, but
/// the same one over and over is a loop, even when it only reads.
const COMMAND: &str = "run_command|";
/// In every refusal of a repeated call.
const ALREADY_RUN: &str = "cet appel a déjà été exécuté";

/// From this long on, a command run again is waiting for something.
const WAITED_MS: u64 = 5_000;

/// The result of a command without its duration, which changes every time, and
/// whether the command took long enough to be waiting.
pub(super) fn steady_output(content: &str) -> (String, bool) {
    let Ok(mut value) = serde_json::from_str::<Value>(content) else {
        return (content.to_string(), false);
    };
    let took = value["result"]
        .as_object_mut()
        .and_then(|result| result.remove("duration_ms"))
        .and_then(|took| took.as_u64())
        .unwrap_or(0);
    (value.to_string(), took >= WAITED_MS)
}

/// Whether the model still sees this image: only the latest ones are sent, and
/// it is told to look again at the others.
pub(super) fn still_shown(messages: &[Message], args: &Value) -> bool {
    messages
        .iter()
        .rev()
        .filter(|message| message.role == "tool" && message.name.as_deref() == Some("view_image"))
        .filter_map(|message| message.meta.as_ref())
        .filter(|meta| meta["is_error"] != true)
        .take(crate::tools::image::KEEP_IMAGES)
        .any(|meta| meta["args"] == *args)
}

/// What to do with a call: answer it from the cache, refuse it, or run it.
pub(super) enum Repeat {
    Cached(ToolResult),
    /// A mutating call already run this many times back to back.
    Refused(u32),
    Fresh,
}

pub(super) fn repeat_policy(
    seen: &HashMap<String, ToolResult>,
    mutations: &HashMap<String, u32>,
    signature: &str,
    cacheable: bool,
    mutates: bool,
) -> Repeat {
    if let Some(cached) = seen.get(signature).filter(|_| cacheable) {
        return Repeat::Cached(cached.clone());
    }
    let runs = mutations.get(signature).copied().unwrap_or(0);
    if (mutates || signature.starts_with(COMMAND)) && runs >= MAX_REPEATS {
        Repeat::Refused(runs)
    } else {
        Repeat::Fresh
    }
}

/// The cached result, with a note telling the model it already has it.
pub(super) fn with_repeat_note(cached: &ToolResult) -> ToolResult {
    let mut value: Value = serde_json::from_str(&cached.content).unwrap_or_default();
    if let Value::Object(map) = &mut value {
        map.insert(
            "note".into(),
            json!("Appel identique déjà fait : voici le même résultat. Utilise-le et avance."),
        );
    }
    ToolResult {
        content: value.to_string(),
        is_error: cached.is_error,
    }
}
