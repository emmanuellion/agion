//! The agent loop: ask the model, run the tools it calls, feed the results
//! back, until it answers.

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use crate::config::{ApprovalMode, Config};
use crate::events::AgentEvent;
use crate::llm::{AssistantTurn, ChatClient, ChatParams, DeltaKind, LlmError};
use crate::sessions::{Message, Session, ToolCall, Usage};
use crate::tools::{ApprovalRequest, Handler, Risk, ToolContext, ToolRegistry, ToolResult};

mod prompt;

pub use prompt::Mode;

const TOOL_TIMEOUT: Duration = Duration::from_secs(310);
const LLM_RETRIES: u32 = 2;
const SUBAGENT_STEPS: u32 = 12;
/// Below this window a second context costs more than it saves.
const SUBAGENT_MIN_WINDOW: usize = 32_000;
/// Identical calls tolerated before the model is made to answer.
const MAX_REPEATS: u32 = 2;

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("génération annulée")]
    Cancelled,
    #[error("{0}")]
    Llm(#[from] LlmError),
}

/// What the loop needs from its surroundings: the desktop app, the eval
/// runner and the tests each provide one.
#[async_trait]
pub trait AgentHost: Send + Sync {
    fn emit(&self, event: AgentEvent);
    async fn approve(&self, request: ApprovalRequest) -> bool;
    fn is_cancelled(&self) -> bool;
    fn cancel_token(&self) -> &AtomicBool;
    async fn persist(&self, session: &Session);
}

pub async fn run_agent(
    host: &dyn AgentHost,
    client: &ChatClient,
    cfg: &Config,
    session: &mut Session,
    data_dir: &Path,
    resource_dir: &Path,
) -> Result<(), AgentError> {
    let mode = if cfg.agent.plan_mode {
        Mode::Plan
    } else {
        Mode::Normal
    };
    Run::new(host, client, cfg, data_dir, resource_dir, mode)
        .drive(session)
        .await
        .map(|_| ())
}

struct Run<'a> {
    host: &'a dyn AgentHost,
    client: &'a ChatClient,
    cfg: &'a Config,
    data_dir: &'a Path,
    resource_dir: &'a Path,
    mode: Mode,
    tools: ToolContext,
    definitions: Vec<Value>,
    system: String,
    /// Tokens available for the prompt once the answer is reserved.
    budget: usize,
    max_tokens: u32,
    output_cap: usize,
    /// Results of read-only calls since the last change on disk.
    seen: HashMap<String, ToolResult>,
    /// How many times each mutating call ran.
    mutations: HashMap<String, u32>,
    repeats: u32,
    answer_only: bool,
    usage: Usage,
}

impl<'a> Run<'a> {
    fn new(
        host: &'a dyn AgentHost,
        client: &'a ChatClient,
        cfg: &'a Config,
        data_dir: &'a Path,
        resource_dir: &'a Path,
        mode: Mode,
    ) -> Self {
        let window = cfg.context_window();
        // A small window cannot give a quarter of itself to every answer.
        let max_tokens = cfg.agent.max_tokens.min((window / 4) as u32).max(256);
        let budget = window.saturating_sub(max_tokens as usize + 512).max(1024);
        let mut tools = ToolContext::from_config(cfg, data_dir, resource_dir);
        tools.subagents &= mode == Mode::Normal && window >= SUBAGENT_MIN_WINDOW;
        let definitions = ToolRegistry::definitions(&tools);
        let system = prompt::system_prompt(cfg, &definitions, data_dir, mode);
        Self {
            host,
            client,
            cfg,
            data_dir,
            resource_dir,
            mode,
            tools,
            definitions,
            system,
            budget,
            max_tokens,
            // One result may not eat more than about a third of the prompt.
            output_cap: cfg.agent.max_tool_output_chars.min(budget).max(2_000),
            seen: HashMap::new(),
            mutations: HashMap::new(),
            repeats: 0,
            answer_only: false,
            usage: Usage::default(),
        }
    }

    fn read_only(&self) -> bool {
        matches!(self.mode, Mode::Plan | Mode::SubAgent)
    }

    fn check_cancelled(&self) -> Result<(), AgentError> {
        if self.host.is_cancelled() {
            Err(AgentError::Cancelled)
        } else {
            Ok(())
        }
    }

    async fn drive(mut self, session: &mut Session) -> Result<Usage, AgentError> {
        let max_steps = self.cfg.agent.max_steps.max(1);
        let mut last_answer: Option<String> = None;
        let mut steps = 0;

        for step in 1..=max_steps {
            self.check_cancelled()?;
            steps = step;
            // The last step is kept for the answer.
            if step == max_steps {
                self.answer_only = true;
            }
            self.host.emit(AgentEvent::Step {
                session_id: session.id.clone(),
                step,
                max_steps,
            });

            let turn = self.ask_model(session, step).await?;
            self.usage.add(turn.usage);
            session.usage.add(turn.usage);
            let truncated = turn.finish_reason.as_deref() == Some("length");
            let AssistantTurn {
                content,
                reasoning,
                mut tool_calls,
                ..
            } = turn;

            // Local models reuse ids like call_0 on every turn.
            for (index, call) in tool_calls.iter_mut().enumerate() {
                call.id = format!("s{step}_{index}_{}", call.id);
            }

            // The same answer twice means the model has nothing to add.
            let answer = content
                .as_deref()
                .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|text| !text.is_empty());
            if answer.is_some() && answer == last_answer {
                self.answer_only = true;
            }
            let has_answer = answer.is_some();
            last_answer = answer.or(last_answer);

            // Calls made while tools are off are dropped, not stored: a call
            // without its result would corrupt the history.
            let ignored_calls = self.answer_only && !tool_calls.is_empty();
            if ignored_calls {
                tool_calls.clear();
            }
            let message = Message::assistant(content, reasoning, tool_calls.clone());
            session.messages.push(message.clone());
            session.touch();
            self.host.emit(AgentEvent::Message {
                session_id: session.id.clone(),
                message,
            });
            // With tool calls, the first result saves the session anyway.
            if tool_calls.is_empty() {
                self.host.persist(session).await;
            }

            if tool_calls.is_empty() {
                if ignored_calls && !has_answer {
                    self.host.emit(AgentEvent::Error {
                        session_id: session.id.clone(),
                        message: "Le modèle s'est arrêté sans réponse finale (limite d'étapes atteinte ou appels répétés). Envoie un message pour continuer.".into(),
                    });
                }
                break;
            }

            let mut repeated = false;
            for call in tool_calls {
                self.check_cancelled()?;
                repeated |= self.call_tool(session, call, truncated).await?;
            }
            if !repeated {
                self.repeats = 0;
            }
        }

        self.host.emit(AgentEvent::RunFinished {
            session_id: session.id.clone(),
            usage: self.usage,
            steps,
        });
        Ok(self.usage)
    }

    /// One model request, with context preparation and retries.
    async fn ask_model(
        &self,
        session: &mut Session,
        step: u32,
    ) -> Result<AssistantTurn, AgentError> {
        let definitions: &[Value] = if self.answer_only {
            &[]
        } else {
            &self.definitions
        };
        let structured =
            self.cfg.agent.structured_tools && self.client.is_local() && !self.answer_only;
        let mut system = if self.answer_only {
            prompt::system_prompt(self.cfg, &[], self.data_dir, Mode::AnswerOnly)
        } else {
            self.system.clone()
        };
        if structured {
            system.push_str(&prompt::structured_protocol(definitions));
        }

        let prepared = crate::context::prepare(
            self.client,
            self.cfg,
            session,
            &system,
            definitions,
            self.budget,
            structured,
        )
        .await;
        let session_id = session.id.clone();
        if prepared.summarized_messages > 0 {
            self.host.persist(session).await;
            self.host.emit(AgentEvent::ContextCompacted {
                session_id: session_id.clone(),
                summarized_messages: prepared.summarized_messages,
                tokens: prepared.tokens,
                budget: prepared.budget,
            });
        }
        if prepared.dropped > 0 {
            self.host.emit(AgentEvent::ContextTrimmed {
                session_id: session_id.clone(),
                dropped: prepared.dropped,
            });
        }
        self.host.emit(AgentEvent::Context {
            session_id: session_id.clone(),
            tokens: prepared.tokens,
            budget: prepared.budget,
        });

        let params = ChatParams {
            temperature: self.cfg.agent.temperature,
            top_p: self.cfg.agent.top_p,
            max_tokens: self.max_tokens,
            reasoning_effort: self.cfg.agent.reasoning_effort.clone(),
            grammar: structured.then(|| {
                let names: Vec<String> = definitions
                    .iter()
                    .filter_map(|tool| tool["function"]["name"].as_str().map(str::to_string))
                    .collect();
                crate::grammar::tool_envelope(&names)
            }),
        };
        // With the envelope protocol the tools live in the prompt.
        let wire_tools: &[Value] = if structured { &[] } else { definitions };

        let mut attempt = 0;
        let mut turn = loop {
            let mut streamed = false;
            let outcome = {
                let mut on_delta = |kind: DeltaKind, text: &str| {
                    streamed = true;
                    self.host.emit(AgentEvent::Delta {
                        session_id: session_id.clone(),
                        kind: match kind {
                            DeltaKind::Content => "content",
                            DeltaKind::Reasoning => "reasoning",
                            DeltaKind::ToolCall => "tool_call",
                        }
                        .into(),
                        text: text.to_string(),
                    });
                };
                self.client
                    .stream_chat(
                        &prepared.messages,
                        wire_tools,
                        &params,
                        self.host.cancel_token(),
                        &mut on_delta,
                    )
                    .await
            };
            match outcome {
                Ok(turn) => break turn,
                Err(LlmError::Cancelled) => return Err(AgentError::Cancelled),
                // Nothing was shown yet, so asking again is invisible.
                Err(error) if error.is_transient() && !streamed && attempt < LLM_RETRIES => {
                    attempt += 1;
                    self.host.emit(AgentEvent::Activity {
                        session_id: session_id.clone(),
                        text: format!(
                            "Le modèle ne répond pas, nouvel essai ({attempt}/{LLM_RETRIES})"
                        ),
                    });
                    tokio::time::sleep(Duration::from_millis(1500 * u64::from(attempt))).await;
                    self.check_cancelled()?;
                }
                Err(error) => return Err(error.into()),
            }
        };

        if structured && turn.tool_calls.is_empty() {
            match turn
                .content
                .as_deref()
                .and_then(crate::grammar::parse_envelope)
            {
                Some(crate::grammar::Envelope::Tool { name, arguments }) => {
                    turn.tool_calls = vec![ToolCall::new(
                        format!("s{step}_json_0"),
                        name,
                        arguments.to_string(),
                    )];
                    turn.content = None;
                }
                Some(crate::grammar::Envelope::Answer(answer)) => turn.content = Some(answer),
                None => return Err(LlmError::Parse("réponse hors du protocole JSON".into()).into()),
            }
        }
        Ok(turn)
    }

    /// Runs one tool call and stores its result. Returns true when the call
    /// repeated an earlier one.
    async fn call_tool(
        &mut self,
        session: &mut Session,
        call: ToolCall,
        truncated: bool,
    ) -> Result<bool, AgentError> {
        let name = call.function.name.clone();
        let args = match parse_tool_args(&call.function.arguments) {
            Ok(args) => args,
            Err(error) => {
                let error = if truncated {
                    "ta réponse a été coupée par la limite de tokens, les arguments sont incomplets. Refais l'appel avec un contenu plus court, en plusieurs fois si besoin.".to_string()
                } else {
                    error
                };
                let done = Done::rejected(&call, json!({}), "Arguments invalides", error);
                self.finish(session, done).await;
                return Ok(false);
            }
        };
        if let Err(error) =
            crate::tools::schema::validate_tool_arguments(&self.definitions, &name, &args)
        {
            self.finish(
                session,
                Done::rejected(&call, args, "Arguments invalides", error),
            )
            .await;
            return Ok(false);
        }

        let assessment = ToolRegistry::assess(&self.tools, &name, &args);
        let mutates = ToolRegistry::find(&name).is_some_and(|spec| spec.risk.mutates());
        if self.read_only() && mutates {
            let reason = if self.mode == Mode::Plan {
                "mode plan actif : cette action modifierait l'ordinateur. Décris-la dans le plan au lieu de l'exécuter."
            } else {
                "un sous-agent travaille en lecture seule"
            };
            let done = Done::rejected(&call, args, &assessment.summary, reason.to_string());
            self.finish(session, done).await;
            return Ok(false);
        }

        let signature = format!("{name}|{args}");
        if let Some(cached) = self.seen.get(&signature).cloned() {
            self.repeats += 1;
            self.answer_only |= self.repeats >= MAX_REPEATS;
            let mut value: Value = serde_json::from_str(&cached.content).unwrap_or_default();
            if let Value::Object(map) = &mut value {
                map.insert(
                    "note".into(),
                    json!(
                        "Appel identique déjà fait : voici le même résultat. Utilise-le et avance."
                    ),
                );
            }
            let done = Done {
                call_id: call.id,
                name,
                args,
                result: ToolResult {
                    content: value.to_string(),
                    is_error: cached.is_error,
                },
                risk: assessment.risk,
                summary: assessment.summary,
                duration_ms: 0,
            };
            self.finish(session, done).await;
            return Ok(true);
        }
        let runs = self.mutations.get(&signature).copied().unwrap_or(0);
        if mutates && runs >= MAX_REPEATS {
            self.answer_only = true;
            let error = format!("cet appel a déjà été exécuté {runs} fois à l'identique");
            let done = Done::rejected(&call, args, &assessment.summary, error);
            self.finish(session, done).await;
            return Ok(true);
        }

        let needs_approval = assessment.invalid.is_none()
            && should_ask(
                self.cfg.agent.approval_mode,
                assessment.risk,
                assessment.outside,
            );
        self.host.emit(AgentEvent::ToolStarted {
            session_id: session.id.clone(),
            call_id: call.id.clone(),
            name: name.clone(),
            args: args.clone(),
            risk: assessment.risk,
            summary: assessment.summary.clone(),
            needs_approval,
        });

        let mut denied = false;
        if needs_approval {
            // A sub-agent has nobody to ask.
            denied = self.mode == Mode::SubAgent
                || !self.ask_user(session, &call, &args, &assessment).await;
            self.check_cancelled()?;
        }

        let started = Instant::now();
        let result = if denied {
            ToolResult::error(
                "l'utilisateur a refusé cet appel. N'insiste pas : explique ce que tu voulais faire ou propose autre chose.",
            )
        } else if let Some(reason) = &assessment.invalid {
            ToolResult::error(reason.clone())
        } else if matches!(
            ToolRegistry::find(&name).map(|spec| &spec.handler),
            Some(Handler::Agent)
        ) {
            let outcome = self.delegate(session, &args).await;
            ToolRegistry::wrap(outcome, self.output_cap)
        } else {
            let run = ToolRegistry::execute(&self.tools, &name, &args, self.output_cap);
            match tokio::time::timeout(TOOL_TIMEOUT, run).await {
                Ok(result) => result,
                Err(_) => ToolResult::error("outil interrompu : délai dépassé"),
            }
        };
        let ran = !denied && assessment.invalid.is_none();
        if ran && mutates {
            // The disk changed: earlier reads may be stale.
            self.seen.clear();
            *self.mutations.entry(signature).or_default() += 1;
        } else if ran {
            self.seen.insert(signature, result.clone());
        }

        let done = Done {
            call_id: call.id,
            name,
            args,
            result,
            risk: assessment.risk,
            summary: assessment.summary,
            duration_ms: started.elapsed().as_millis() as u64,
        };
        self.finish(session, done).await;
        Ok(false)
    }

    async fn ask_user(
        &self,
        session: &Session,
        call: &ToolCall,
        args: &Value,
        assessment: &crate::tools::Assessment,
    ) -> bool {
        let request = ApprovalRequest {
            session_id: session.id.clone(),
            // Unique across sessions: the host keys pending approvals on it.
            call_id: uuid::Uuid::new_v4().to_string(),
            name: call.function.name.clone(),
            args: args.clone(),
            risk: assessment.risk,
            summary: assessment.summary.clone(),
            reason: format!(
                "L'outil {} ({}) attend ton accord.",
                call.function.name,
                assessment.risk.label()
            ),
        };
        self.host.emit(AgentEvent::ApprovalRequest {
            session_id: request.session_id.clone(),
            call_id: request.call_id.clone(),
            name: request.name.clone(),
            args: request.args.clone(),
            risk: request.risk,
            summary: request.summary.clone(),
            reason: request.reason.clone(),
        });
        let call_id = request.call_id.clone();
        let allowed = self.host.approve(request).await;
        self.host.emit(AgentEvent::ApprovalResolved {
            session_id: session.id.clone(),
            call_id,
            allowed,
        });
        allowed
    }

    /// Runs a read-only agent on its own conversation and returns its answer.
    /// Returns a boxed future because the loop reaches itself through here.
    fn delegate<'s>(
        &'s mut self,
        session: &'s mut Session,
        args: &'s Value,
    ) -> BoxFuture<'s, Result<Value, String>> {
        Box::pin(async move {
            let task = crate::tools::str_arg(args, "task")?;
            let mut cfg = self.cfg.clone();
            cfg.agent.max_steps = SUBAGENT_STEPS.min(cfg.agent.max_steps);
            let host = SubHost {
                parent: self.host,
                session_id: session.id.clone(),
            };
            let mut sub_session = Session::new(None);
            sub_session.messages.push(Message::user(task));
            let usage = Run::new(
                &host,
                self.client,
                &cfg,
                self.data_dir,
                self.resource_dir,
                Mode::SubAgent,
            )
            .drive(&mut sub_session)
            .await
            .map_err(|error| error.to_string())?;
            self.usage.add(usage);
            session.usage.add(usage);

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
            Ok(json!({"answer": answer, "tool_calls": tool_calls}))
        })
    }

    async fn finish(&self, session: &mut Session, done: Done) {
        let message = Message::tool(
            done.call_id.clone(),
            done.name.clone(),
            done.result.content.clone(),
        )
        .with_meta(json!({
            "tool": done.name,
            "risk": done.risk,
            "summary": done.summary,
            "args": done.args,
            "duration_ms": done.duration_ms,
            "is_error": done.result.is_error
        }));
        session.messages.push(message.clone());
        session.touch();

        self.host.emit(AgentEvent::ToolFinished {
            session_id: session.id.clone(),
            call_id: done.call_id,
            name: done.name,
            ok: !done.result.is_error,
            duration_ms: done.duration_ms,
            output: crate::tools::truncate_chars(&done.result.content, 4000).0,
            summary: done.summary,
        });
        self.host.emit(AgentEvent::Message {
            session_id: session.id.clone(),
            message,
        });
        self.host.persist(session).await;
    }
}

/// A finished tool call, ready to be stored and announced.
struct Done {
    call_id: String,
    name: String,
    args: Value,
    result: ToolResult,
    risk: Risk,
    summary: String,
    duration_ms: u64,
}

impl Done {
    /// A call refused before it ran.
    fn rejected(call: &ToolCall, args: Value, summary: &str, error: String) -> Self {
        Self {
            call_id: call.id.clone(),
            name: call.function.name.clone(),
            args,
            result: ToolResult::error(error),
            risk: Risk::Read,
            summary: summary.to_string(),
            duration_ms: 0,
        }
    }
}

/// Host of a sub-agent: shares cancellation with its parent, shows its tool
/// calls as progress notes, stores nothing and approves nothing.
struct SubHost<'a> {
    parent: &'a dyn AgentHost,
    session_id: String,
}

#[async_trait]
impl AgentHost for SubHost<'_> {
    fn emit(&self, event: AgentEvent) {
        if let AgentEvent::ToolStarted { summary, .. } = event {
            self.parent.emit(AgentEvent::Activity {
                session_id: self.session_id.clone(),
                text: format!("Sous-agent : {summary}"),
            });
        }
    }

    async fn approve(&self, _request: ApprovalRequest) -> bool {
        false
    }

    fn is_cancelled(&self) -> bool {
        self.parent.is_cancelled()
    }

    fn cancel_token(&self) -> &AtomicBool {
        self.parent.cancel_token()
    }

    async fn persist(&self, _session: &Session) {}
}

fn parse_tool_args(raw: &str) -> Result<Value, String> {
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

fn should_ask(mode: ApprovalMode, risk: Risk, outside: bool) -> bool {
    match mode {
        ApprovalMode::AlwaysAsk => true,
        ApprovalMode::AutoAll => false,
        ApprovalMode::AutoSafe => outside || risk.mutates(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct TestHost {
        events: Mutex<Vec<AgentEvent>>,
        allow: bool,
        cancel: AtomicBool,
    }

    impl TestHost {
        fn new(allow: bool) -> Self {
            Self {
                events: Mutex::new(Vec::new()),
                allow,
                cancel: AtomicBool::new(false),
            }
        }
    }

    #[async_trait]
    impl AgentHost for TestHost {
        fn emit(&self, event: AgentEvent) {
            self.events.lock().unwrap().push(event);
        }

        async fn approve(&self, _request: ApprovalRequest) -> bool {
            self.allow
        }

        fn is_cancelled(&self) -> bool {
            self.cancel.load(Ordering::Relaxed)
        }

        fn cancel_token(&self) -> &AtomicBool {
            &self.cancel
        }

        async fn persist(&self, _session: &Session) {}
    }

    /// Streams one tool call, as an OpenAI-compatible server would.
    fn tool_call(name: &str, args: Value) -> String {
        let delta = json!({"choices": [{"delta": {"tool_calls": [{
            "index": 0,
            "id": "call_0",
            "type": "function",
            "function": {"name": name, "arguments": args.to_string()}
        }]}}]});
        format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]")
    }

    fn answer(text: &str) -> String {
        let delta = json!({"choices": [{"delta": {"content": text}}]});
        format!("data: {delta}\n\ndata: [DONE]")
    }

    /// Serves the given SSE bodies, one per request, on a local port.
    async fn mock_model(bodies: Vec<String>) -> (ChatClient, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for body in bodies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = vec![0u8; 8192];
                loop {
                    let read = socket.read(&mut buffer).await.unwrap();
                    if read == 0 {
                        break;
                    }
                    request.extend_from_slice(&buffer[..read]);
                    let Some(end) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
                        continue;
                    };
                    let headers = String::from_utf8_lossy(&request[..end]).to_lowercase();
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if request.len() >= end + 4 + length {
                        break;
                    }
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let client = ChatClient::from_url(format!("http://{address}"), reqwest::Client::new());
        (client, server)
    }

    fn config(workspace: &Path) -> Config {
        let mut cfg = Config::default();
        cfg.agent.workspace = workspace.to_string_lossy().to_string();
        cfg.agent.approval_mode = ApprovalMode::AutoAll;
        cfg.agent.python_enabled = false;
        cfg.server.ctx = 64_000;
        cfg
    }

    fn tool_outputs(session: &Session) -> Vec<String> {
        session
            .messages
            .iter()
            .filter(|message| message.role == "tool")
            .filter_map(|message| message.content.clone())
            .collect()
    }

    #[test]
    fn approval_policy_respects_risk() {
        assert!(should_ask(ApprovalMode::AutoSafe, Risk::Write, false));
        assert!(should_ask(ApprovalMode::AutoSafe, Risk::Destructive, false));
        assert!(!should_ask(ApprovalMode::AutoSafe, Risk::Read, false));
        assert!(should_ask(ApprovalMode::AutoSafe, Risk::Read, true));
        assert!(!should_ask(ApprovalMode::AutoAll, Risk::Destructive, false));
        assert!(should_ask(ApprovalMode::AlwaysAsk, Risk::Read, false));
    }

    #[test]
    fn parses_tool_arguments() {
        assert_eq!(parse_tool_args("").unwrap(), json!({}));
        assert_eq!(parse_tool_args("{\"a\":1}").unwrap()["a"], 1);
        assert!(parse_tool_args("{oops").is_err());
    }

    #[tokio::test]
    async fn runs_a_tool_then_answers() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.txt"), "bonjour").unwrap();
        let (client, server) = mock_model(vec![
            tool_call("read_file", json!({"path": "notes.txt"})),
            answer("Le contenu est bon."),
        ])
        .await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Lis notes.txt"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert!(tool_outputs(&session)[0].contains("bonjour"));
        assert_eq!(
            session.messages.last().unwrap().content.as_deref(),
            Some("Le contenu est bon.")
        );
    }

    #[tokio::test]
    async fn a_write_invalidates_cached_reads() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "avant").unwrap();
        let read = || tool_call("read_file", json!({"path": "a.txt"}));
        let (client, server) = mock_model(vec![
            read(),
            tool_call("write_file", json!({"path": "a.txt", "content": "après"})),
            read(),
            answer("fait"),
        ])
        .await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Remplace le contenu"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let outputs = tool_outputs(&session);
        assert!(outputs[0].contains("avant"));
        assert!(outputs[2].contains("après"), "{}", outputs[2]);
        assert!(!outputs[2].contains("déjà fait"));
    }

    #[tokio::test]
    async fn plan_mode_refuses_writes() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server) = mock_model(vec![
            tool_call("write_file", json!({"path": "a.txt", "content": "x"})),
            answer("Voici le plan."),
        ])
        .await;
        let mut cfg = config(dir.path());
        cfg.agent.plan_mode = true;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Crée a.txt"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert!(tool_outputs(&session)[0].contains("mode plan"));
        assert!(!dir.path().join("a.txt").exists());
    }

    #[tokio::test]
    async fn delegate_returns_the_sub_agent_answer() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server) = mock_model(vec![
            tool_call("delegate", json!({"task": "Compte les fichiers"})),
            answer("Il y a 42 fichiers."),
            answer("Le sous-agent en compte 42."),
        ])
        .await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session
            .messages
            .push(Message::user("Combien de fichiers ?"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert!(tool_outputs(&session)[0].contains("Il y a 42 fichiers."));
        // The sub-agent conversation stays out of the parent session.
        assert_eq!(session.messages.len(), 4);
    }

    /// End-to-end test against a live llama-server (le modèle local).
    /// Run with: AGION_TEST_SERVER=http://127.0.0.1:18080 cargo test -- --ignored
    #[tokio::test]
    #[ignore]
    async fn live_agent_reads_a_file() {
        let base = std::env::var("AGION_TEST_SERVER")
            .unwrap_or_else(|_| "http://127.0.0.1:18080".to_string());
        let dir = std::env::temp_dir().join(format!("agion-live-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), "Le code secret est 4242.\n").unwrap();

        let mut cfg = Config::default();
        cfg.agent.workspace = dir.to_string_lossy().to_string();
        cfg.agent.approval_mode = ApprovalMode::AutoAll;
        cfg.agent.max_steps = 4;
        cfg.agent.max_tokens = 512;
        cfg.agent.temperature = 0.0;
        cfg.agent.reasoning_effort = "none".into();
        cfg.server.ctx = 8192;

        let mut session = Session::new(Some("test".into()));
        session.messages.push(Message::user(
            "Lis le fichier notes.txt avec read_file et dis-moi quel code secret il contient. Réponds en une phrase.",
        ));
        let host = TestHost::new(true);
        let api_key = std::env::var("AGION_TEST_API_KEY").ok();
        let client = ChatClient::from_url(base, reqwest::Client::new()).with_api_key(api_key);
        run_agent(&host, &client, &cfg, &mut session, &dir, &dir)
            .await
            .expect("agent run");

        for message in &session.messages {
            eprintln!(
                "MSG {} tc={:?} content={:?}",
                message.role,
                message.tool_calls.as_ref().map(|c| c
                    .iter()
                    .map(|x| x.function.name.clone())
                    .collect::<Vec<_>>()),
                message
                    .content
                    .as_deref()
                    .unwrap_or("")
                    .chars()
                    .take(300)
                    .collect::<String>()
            );
        }
        let events = host.events.lock().unwrap();
        let used_tool = events.iter().any(|e| {
            matches!(
                e,
                AgentEvent::Message { message, .. } if message.role == "tool"
                    && message.content.as_deref().unwrap_or("").contains("4242")
            )
        });
        assert!(used_tool, "l'agent n'a pas lu le fichier via un outil");
        let steps = events
            .iter()
            .find_map(|event| match event {
                AgentEvent::RunFinished { steps, .. } => Some(*steps),
                _ => None,
            })
            .unwrap_or(0);
        assert!(steps <= 4, "boucle d'outils détectée : {steps} étapes");
        let answered = events.iter().any(|e| {
            matches!(
                e,
                AgentEvent::Message { message, .. } if message.role == "assistant"
                    && message.content.as_deref().unwrap_or("").contains("4242")
            )
        });
        assert!(answered, "l'agent n'a pas répondu avec le code");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
