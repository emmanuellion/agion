//! The agent loop: ask the model, run the tools it calls, feed the results
//! back, until it answers.

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use futures_util::FutureExt;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::config::{ApprovalMode, Config};
use crate::events::AgentEvent;
use crate::llm::{AssistantTurn, ChatClient, ChatParams, DeltaKind, LlmError};
use crate::mcp::Choice;
use crate::sessions::{Message, Session, ToolCall, Usage};
use crate::tools::{ApprovalRequest, Handler, Risk, ToolContext, ToolRegistry, ToolResult};

mod prompt;

pub use prompt::Mode;

const TOOL_TIMEOUT: Duration = Duration::from_secs(310);
/// Retries of the very first request when the server cannot be reached: it is
/// more likely off than busy, and the user is waiting.
const FIRST_RETRIES: u32 = 2;
/// Longest wait a server may ask for before the run gives up.
const MAX_WAIT: Duration = Duration::from_secs(120);
/// How often the answer being written is saved.
const DRAFT_EVERY: Duration = Duration::from_secs(3);
/// Times a request is shortened and sent again after a window overflow.
const MAX_SHORTENED: u32 = 2;
const SUBAGENT_STEPS: u32 = 12;
/// Below this window a second context costs more than it saves.
const SUBAGENT_MIN_WINDOW: usize = 32_000;
/// Identical calls tolerated before the model is made to answer.
const MAX_REPEATS: u32 = 2;
/// Steps that may end on the same error, whatever the arguments.
const MAX_SAME_ERRORS: u32 = 4;
/// Times the same change to a file may succeed in a run: past that, the model
/// goes back and forth. Commands are left out: tests run again and again.
const MAX_SAME_WRITES: u32 = 4;
const FILE_WRITES: [&str; 4] = ["edit_file", "write_file", "apply_patch", "move_path"];
/// Sent with the request once the tools are over. They stay in the request:
/// taking them out makes the server read the whole prompt again, and some
/// models then write their call as text.
const ANSWER_NOW: &str = "(Agion) Dernière étape : n'appelle plus d'outil, aucun appel ne sera exécuté. \
     Réponds maintenant en texte avec ce que tu as déjà obtenu. Dis ce qui reste à faire, \
     et ne présente pas comme fait ce qui n'a pas été exécuté.";
/// Kept in the history in place of a call written as text: left as is, the
/// model would later take it for work done.
const CALL_NOT_RUN: &str = "(Appel d'outil écrit en texte : il n'a pas été exécuté.)";
const CUT_ARGUMENTS: &str = "ta réponse a sans doute été coupée par la limite de tokens. \
     Refais l'appel avec un contenu plus court : pour un long fichier, écris le début avec \
     write_file puis ajoute la suite par morceaux avec append.";
/// How models announce a call when they write it as text.
const CALL_MARKS: [&str; 4] = ["[TOOL_CALLS]", "<tool_call>", "<|tool_call", "<function="];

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
    /// `approve` for a question of an MCP server: the value of the choice
    /// picked, None for a refusal. A host without a list to pick from
    /// answers "allow once" when it approves.
    async fn choose(&self, request: ApprovalRequest, choices: &[Choice]) -> Option<String> {
        if self.approve(request).await {
            crate::mcp::allow_once(choices)
        } else {
            None
        }
    }
    fn is_cancelled(&self) -> bool;
    fn cancel_token(&self) -> &AtomicBool;
    async fn persist(&self, session: &Session);
    /// Messages the user wrote since the last call, while the run goes on.
    /// They are handed over once: a host that has none answers nothing.
    fn take_messages(&self) -> Vec<Message> {
        Vec::new()
    }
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
    // MCP servers start on the first run, then stay up.
    let discover = crate::mcp::discover(&cfg.tools.mcp_servers);
    tokio::pin!(discover);
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    let (mcp, errors) = loop {
        tokio::select! {
            found = &mut discover => break found,
            _ = tick.tick() => {
                if host.is_cancelled() {
                    return Err(AgentError::Cancelled);
                }
            }
        }
    };
    for error in errors {
        host.emit(AgentEvent::Warning {
            session_id: session.id.clone(),
            message: error,
        });
    }
    Run::new(host, client, cfg, data_dir, resource_dir, mode, mcp)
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
    /// Steps that ended on each error since the last change on disk.
    errors: HashMap<String, u32>,
    /// Times each change to a file succeeded.
    writes: HashMap<String, u32>,
    answer_only: bool,
    /// A call was already refused since the tools are over.
    warned: bool,
    /// Text of the answer being written, for a run that breaks off.
    partial: Mutex<String>,
    /// Sent once after the last message, never stored: keeps the history and
    /// the server's prompt cache as they are.
    nudge: Option<String>,
    usage: Usage,
    /// Tokens written and the time spent writing them, summed over steps.
    decode: (u64, Duration),
    /// Prompt tokens read (cache excluded) and the time spent.
    prefill: (u64, Duration),
    prefill_estimated: bool,
}

impl<'a> Run<'a> {
    fn new(
        host: &'a dyn AgentHost,
        client: &'a ChatClient,
        cfg: &'a Config,
        data_dir: &'a Path,
        resource_dir: &'a Path,
        mode: Mode,
        mcp: crate::mcp::Tools,
    ) -> Self {
        let window = cfg.context_window();
        let local = cfg.local_model();
        let max_tokens = output_limit(cfg.max_tokens(), window, local);
        let budget = window.saturating_sub(max_tokens as usize + 512).max(1024);
        let mut tools = ToolContext::from_config(cfg, data_dir, resource_dir);
        tools.subagents &= mode == Mode::Normal && window >= SUBAGENT_MIN_WINDOW;
        tools.mcp = mcp;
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
            errors: HashMap::new(),
            writes: HashMap::new(),
            answer_only: false,
            warned: false,
            partial: Mutex::default(),
            nudge: None,
            usage: Usage::default(),
            decode: (0, Duration::ZERO),
            prefill: (0, Duration::ZERO),
            prefill_estimated: false,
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
        let max_steps = self.cfg.max_steps();
        let mut last_answer: Option<String> = None;
        let mut steps = 0;
        let mut relaunched = false;
        let mut stop = "answer";
        self.attach_context(session);

        for step in 1..=max_steps {
            self.check_cancelled()?;
            steps = step;
            if self.take_user_messages(session).await {
                // A new request: the model may use its tools again.
                self.allow_tools();
                last_answer = None;
                relaunched = false;
            }
            // The last step is kept for the answer.
            if step == max_steps {
                self.answer_only = true;
            }
            self.host.emit(AgentEvent::Step {
                session_id: session.id.clone(),
                step,
                max_steps,
            });

            let nudge = self.nudge.take();
            let (turn, waiting, writing) = match self.ask_model(session, step, nudge).await {
                Ok(answered) => answered,
                Err(error) => {
                    self.keep_partial(session).await;
                    return Err(error);
                }
            };
            self.record_turn(session, &turn, waiting, writing);
            let truncated = turn.finish_reason.as_deref() == Some("length");
            let AssistantTurn {
                mut content,
                reasoning,
                mut tool_calls,
                finish_reason,
                ..
            } = turn;
            let text_call = tool_calls.is_empty()
                && is_text_call(content.as_deref(), finish_reason.as_deref(), &self.definitions);
            if text_call {
                content = None;
            }

            // Local models reuse ids like call_0 on every turn.
            for (index, call) in tool_calls.iter_mut().enumerate() {
                call.id = format!("s{step}_{index}_{}", call.id);
            }

            // The same answer twice means the model has nothing to add.
            let answer = normalized_answer(content.as_deref());
            if answer.is_some() && answer == last_answer {
                self.answer_only = true;
            }
            let has_answer = answer.is_some();
            last_answer = answer.or(last_answer);

            // Calls made while tools are off are dropped, not stored: a call
            // without its result would corrupt the history.
            let ignored_calls = self.answer_only && !tool_calls.is_empty();
            if ignored_calls && !has_answer && !self.warned && step < max_steps {
                // Refused in so many words, once: the model can still answer.
                self.warned = true;
                self.store_turn(session, content, reasoning, tool_calls.clone()).await;
                for call in tool_calls {
                    let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
                    let done = Done::rejected(&call, args, "Appel refusé", "les outils sont terminés pour ce message : réponds en texte".into());
                    self.finish(session, done).await;
                }
                continue;
            }
            if ignored_calls {
                tool_calls.clear();
            }
            if text_call {
                content = Some(CALL_NOT_RUN.into());
            }
            self.store_turn(session, content, reasoning, tool_calls.clone())
                .await;

            if tool_calls.is_empty() {
                // Written while the answer was coming: answered in the same run.
                if step < max_steps && self.take_user_messages(session).await {
                    self.allow_tools();
                    last_answer = None;
                    continue;
                }
                if text_call && !relaunched && step < max_steps {
                    relaunched = true;
                    self.nudge = Some(if self.answer_only { ANSWER_NOW.into() } else { text_call_nudge() });
                    continue;
                }
                // Cut while thinking: a long plan in the reasoning ate the answer.
                // Ask once more, to act a step at a time.
                if truncated && !has_answer && !relaunched && step < max_steps {
                    relaunched = true;
                    self.nudge = Some(cut_in_reasoning_nudge(self.max_tokens));
                    continue;
                }
                let no_answer = !has_answer && (ignored_calls || text_call);
                stop = match () {
                    _ if truncated => "length",
                    _ if step == max_steps => "step_limit",
                    _ if text_call => "text_call",
                    _ if self.answer_only => "loop",
                    _ => "answer",
                };
                self.report_silent_end(session, stop, has_answer, no_answer, max_steps);
                break;
            }
            self.run_calls(session, tool_calls, truncated).await?;
            // Progress made: a later cut may be relaunched again.
            relaunched = false;
        }

        self.host.emit(AgentEvent::RunFinished {
            session_id: session.id.clone(),
            usage: self.usage,
            steps,
            tokens_per_second: tokens_per_second(self.decode.0, self.decode.1),
            prefill_tokens_per_second: tokens_per_second(self.prefill.0, self.prefill.1),
            prefill_estimated: self.prefill_estimated,
            stop,
        });
        Ok(self.usage)
    }

    /// Ties the date, the folder and the memory to the message they were true
    /// for. Only when they changed: the conversation already holds the rest.
    fn attach_context(&self, session: &mut Session) {
        let Some(last) = session.messages.iter().rposition(|message| message.role == "user") else {
            return;
        };
        let now = prompt::run_context(self.cfg, &self.definitions, self.data_dir);
        let known = session.messages[..last].iter().rev().find_map(Message::context);
        let changed = known != Some(now.as_str());
        session.messages[last].set_context(changed.then_some(now.as_str()));
    }

    /// The user wrote again: the tools are back, and the counts start over.
    fn allow_tools(&mut self) {
        self.answer_only = false;
        self.warned = false;
        self.errors.clear();
        self.writes.clear();
    }

    /// The run breaks off: what was already written stays in the conversation.
    async fn keep_partial(&self, session: &mut Session) {
        let text = std::mem::take(&mut *self.partial.lock().unwrap_or_else(|e| e.into_inner()));
        if text.trim().is_empty() {
            return;
        }
        if is_text_call(Some(&text), None, &self.definitions) {
            // Drops the saved draft.
            return self.host.persist(session).await;
        }
        let text = format!("{text}\n\n{}", crate::sessions::INTERRUPTED);
        self.store_turn(session, Some(text), None, Vec::new()).await;
    }

    /// What the user wrote while the run was going joins the conversation
    /// here, between two steps. True when there was something. A sub-agent
    /// leaves them to the run that started it.
    async fn take_user_messages(&mut self, session: &mut Session) -> bool {
        if self.mode == Mode::SubAgent {
            return false;
        }
        let messages = self.host.take_messages();
        if messages.is_empty() {
            return false;
        }
        for message in messages {
            session.messages.push(message.clone());
            self.host.emit(AgentEvent::Message {
                session_id: session.id.clone(),
                message,
            });
        }
        session.touch();
        self.host.persist(session).await;
        true
    }

    /// Adds one turn's usage and speeds to the run's totals.
    fn record_turn(
        &mut self,
        session: &mut Session,
        turn: &AssistantTurn,
        waiting: Duration,
        writing: Duration,
    ) {
        // The server's own timings beat a clock that includes the network.
        let decode = match turn.timings {
            Some(t) => (t.predicted_n, Duration::from_secs_f64(t.predicted_ms / 1000.0)),
            None => (turn.usage.completion_tokens, writing),
        };
        self.decode.0 += decode.0;
        self.decode.1 += decode.1;
        let prefill = match turn.timings {
            Some(t) => (t.prompt_n, Duration::from_secs_f64(t.prompt_ms / 1000.0)),
            // Without timings, the uncached prompt over the wait for the
            // first token: an estimate that includes the network.
            None => {
                self.prefill_estimated = true;
                let usage = turn.usage;
                (usage.prompt_tokens.saturating_sub(usage.cached_tokens), waiting)
            }
        };
        self.prefill.0 += prefill.0;
        self.prefill.1 += prefill.1;
        self.usage.add(turn.usage);
        session.usage.add(turn.usage);
    }

    /// Stores the model's turn and shows it.
    async fn store_turn(
        &self,
        session: &mut Session,
        content: Option<String>,
        reasoning: Option<String>,
        tool_calls: Vec<ToolCall>,
    ) {
        let message = Message::assistant(content, reasoning, tool_calls);
        session.messages.push(message.clone());
        session.touch();
        self.host.emit(AgentEvent::Message {
            session_id: session.id.clone(),
            message,
        });
        // Enregistré même avec des appels : pendant qu'une validation attend,
        // la session rouverte doit déjà montrer ce tour.
        self.host.persist(session).await;
    }

    /// The run ends on a turn with nothing to run: says so when that turn is
    /// not a real answer.
    fn report_silent_end(
        &self,
        session: &Session,
        stop: &str,
        has_answer: bool,
        no_answer: bool,
        max_steps: u32,
    ) {
        // A local profile carries its own limits, in its own settings.
        let settings = if self.cfg.local_model() {
            "dans Réglages > Modèles, section « Limites du modèle local »"
        } else {
            "dans Réglages > Agent"
        };
        // Cut at the token limit with nothing to run: the run would
        // end in silence, mid-sentence or mid-thought.
        let message = if stop == "length" {
            let place = if has_answer { "" } else { " pendant la réflexion, même après une relance" };
            format!(
                "La réponse a été coupée à la limite de {} tokens{place}. Augmente « Longueur d'une réponse » {settings}, ou baisse l'effort de réflexion, puis envoie « continue ».",
                self.max_tokens
            )
        } else if no_answer {
            if stop == "step_limit" {
                format!(
                    "Limite de {max_steps} étapes atteinte. Le travail fait est conservé : envoie « continue » pour reprendre, ou augmente « Étapes par message » {settings}."
                )
            } else if stop == "text_call" {
                "Le modèle a écrit un appel d'outil en texte : il n'a pas été exécuté. Envoie « continue » pour reprendre.".into()
            } else {
                "Le modèle s'est arrêté sans réponse finale (appels répétés). Envoie un message pour continuer.".into()
            }
        } else {
            return;
        };
        self.host.emit(AgentEvent::Error {
            session_id: session.id.clone(),
            message,
            cancelled: false,
        });
    }

    /// Runs the turn's calls in order. On cancel or error, every call left
    /// still gets a result before the error goes up.
    async fn run_calls(
        &mut self,
        session: &mut Session,
        tool_calls: Vec<ToolCall>,
        truncated: bool,
    ) -> Result<(), AgentError> {
        let mut repeated = false;
        let first = session.messages.len();
        let mut pending = tool_calls.into_iter();
        while let Some(call) = pending.next() {
            let outcome = match self.check_cancelled() {
                Ok(()) => self.call_tool(session, call.clone(), truncated).await,
                Err(error) => Err(error),
            };
            match outcome {
                Ok(again) => repeated |= again,
                Err(error) => {
                    self.reject_all(session, std::iter::once(call).chain(pending), &error)
                        .await;
                    return Err(error);
                }
            }
        }
        if !repeated {
            self.repeats = 0;
        }
        self.count_errors(&session.messages[first..]);
        Ok(())
    }

    /// The same error step after step, refused arguments included: the model is
    /// made to answer, even when it changes its arguments each time.
    fn count_errors(&mut self, results: &[Message]) {
        let failed = |message: &Message| message.meta.as_ref().is_some_and(|meta| meta["is_error"] == true);
        let changed = results.iter().any(|message| {
            !failed(message)
                && message.name.as_deref().is_some_and(|name| ToolRegistry::mutates(&self.tools, name))
        });
        if changed {
            self.errors.clear();
        }
        // Once a step: five parallel calls refused together are one failure.
        let seen: HashSet<String> = results
            .iter()
            .filter(|message| failed(message))
            .map(|message| {
                format!("{}|{}", message.name.as_deref().unwrap_or(""), message.content.as_deref().unwrap_or(""))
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
    async fn reject_all(
        &self,
        session: &mut Session,
        calls: impl Iterator<Item = ToolCall>,
        error: &AgentError,
    ) {
        let reason = match error {
            AgentError::Cancelled => "appel annulé par l'utilisateur",
            _ => "appel interrompu",
        };
        for call in calls {
            let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
            let done = Done::rejected(&call, args, "Appel annulé", reason.to_string());
            self.finish(session, done).await;
        }
    }

    /// One model request, with context preparation and retries.
    async fn ask_model(
        &mut self,
        session: &mut Session,
        step: u32,
        nudge: Option<String>,
    ) -> Result<(AssistantTurn, Duration, Duration), AgentError> {
        let structured = self.cfg.agent.structured_tools && self.client.is_local();
        let mut system = self.system.clone();
        if structured {
            system.push_str(&prompt::structured_protocol(&self.definitions));
        }
        let note = match (self.answer_only, nudge) {
            (true, _) => Some(ANSWER_NOW.to_string()),
            (false, nudge) => nudge,
        };
        // With the envelope protocol the tools live in the prompt.
        let wire_tools = if structured { Vec::new() } else { self.definitions.clone() };
        let params = self.chat_params(structured);

        let mut shortened = 0;
        let (mut turn, waiting, writing) = loop {
            let prepared = crate::context::prepare(
                self.client,
                self.cfg,
                session,
                &system,
                &self.definitions,
                self.budget,
                structured,
                self.tools.vision.then_some(self.data_dir),
                self.host.cancel_token(),
            )
            .await;
            self.report_context(session, &prepared).await;
            let mut messages = prepared.messages;
            if let Some(note) = &note {
                crate::context::add_note(&mut messages, note);
            }
            match self.stream_with_retries(session, step, &messages, &wire_tools, &params).await {
                Ok(answered) => {
                    learn_ratio(session, prepared.estimate, answered.0.usage.prompt_tokens);
                    break answered;
                }
                // The window is smaller than believed: remember it and compact.
                Err(AgentError::Llm(error)) if error.is_overflow() && shortened < MAX_SHORTENED => {
                    shortened += 1;
                    self.budget = (self.budget.min(prepared.tokens) * 6 / 10).max(1024);
                    self.host.emit(AgentEvent::Activity {
                        session_id: session.id.clone(),
                        text: "Conversation trop longue pour le modèle, je la résume".into(),
                    });
                }
                Err(error) => return Err(error),
            }
        };
        if structured && turn.tool_calls.is_empty() {
            apply_envelope(&mut turn, step)?;
        }
        Ok((turn, waiting, writing))
    }

    /// Tells the host how full the context is, and saves a fresh summary.
    async fn report_context(&self, session: &Session, prepared: &crate::context::PreparedContext) {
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
            session_id,
            tokens: prepared.tokens,
            budget: prepared.budget,
        });
    }

    fn chat_params(&self, structured: bool) -> ChatParams {
        ChatParams {
            temperature: self.cfg.agent.temperature,
            top_p: self.cfg.agent.top_p,
            max_tokens: self.max_tokens,
            reasoning_effort: self.cfg.agent.reasoning_effort.clone(),
            grammar: structured.then(|| {
                let names: Vec<String> = self
                    .definitions
                    .iter()
                    .filter(|_| !self.answer_only)
                    .filter_map(|tool| tool["function"]["name"].as_str().map(str::to_string))
                    .collect();
                crate::grammar::tool_envelope(&names)
            }),
        }
    }

    /// Streams the answer, asking again when it fails for a passing reason.
    /// Returns the turn, the wait for the first token and the time spent writing.
    async fn stream_with_retries(
        &self,
        session: &Session,
        step: u32,
        messages: &[Value],
        wire_tools: &[Value],
        params: &ChatParams,
    ) -> Result<(AssistantTurn, Duration, Duration), AgentError> {
        let session_id = session.id.as_str();
        let mut attempt = 0;
        loop {
            self.partial.lock().unwrap_or_else(|e| e.into_inner()).clear();
            let mut first_token = None;
            let sent = Instant::now();
            let outcome = {
                let mut on_delta = |kind: DeltaKind, text: &str| {
                    first_token.get_or_insert_with(Instant::now);
                    if matches!(kind, DeltaKind::Content) {
                        self.partial.lock().unwrap_or_else(|e| e.into_inner()).push_str(text);
                    }
                    self.host.emit(AgentEvent::Delta {
                        session_id: session_id.to_string(),
                        kind: delta_kind(kind).into(),
                        text: text.to_string(),
                    });
                };
                let stream = self.client.stream_chat(
                    messages,
                    wire_tools,
                    params,
                    self.host.cancel_token(),
                    &mut on_delta,
                );
                tokio::pin!(stream);
                let mut saved = 0;
                loop {
                    tokio::select! {
                        outcome = &mut stream => break outcome,
                        _ = tokio::time::sleep(DRAFT_EVERY) => {
                            let text = self.partial.lock().unwrap_or_else(|e| e.into_inner()).clone();
                            if text.len() > saved {
                                saved = text.len();
                                let mut copy = session.clone();
                                copy.draft = Some(text);
                                self.host.persist(&copy).await;
                            }
                        }
                    }
                }
            };
            let error = match outcome {
                Ok(turn) => {
                    self.partial.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    let waiting = first_token.map(|first| first - sent).unwrap_or_default();
                    let writing = first_token.map(|start| start.elapsed()).unwrap_or_default();
                    return Ok((turn, waiting, writing));
                }
                Err(LlmError::Cancelled) => return Err(AgentError::Cancelled),
                Err(error) => error,
            };
            let retries = match &error {
                LlmError::Http(_) if step == 1 => FIRST_RETRIES,
                error => error.retries(),
            };
            let wait = match error.retry_after() {
                Some(seconds) => Duration::from_secs(seconds),
                None => Duration::from_millis(1500 << attempt),
            };
            if attempt >= retries || wait > MAX_WAIT {
                return Err(error.into());
            }
            attempt += 1;
            if first_token.is_some() {
                self.host.emit(AgentEvent::Restarted { session_id: session_id.to_string() });
            }
            self.host.emit(AgentEvent::Activity {
                session_id: session_id.to_string(),
                text: format!("Le modèle ne répond pas, nouvel essai ({attempt}/{retries})"),
            });
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = crate::llm::cancelled(self.host.cancel_token()) => return Err(AgentError::Cancelled),
            }
        }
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
        let Some(args) = self.checked_args(session, &call, truncated).await else {
            return Ok(false);
        };

        let assessment = ToolRegistry::assess(&self.tools, &name, &args);
        let mutates = ToolRegistry::mutates(&self.tools, &name);
        if self.read_only() && mutates {
            let reason = self.read_only_refusal().to_string();
            let done = Done::rejected(&call, args, &assessment.summary, reason);
            self.finish(session, done).await;
            return Ok(false);
        }

        let signature = format!("{name}|{args}");
        // Polling a command must see fresh output each time.
        let cacheable = name != "command_status";
        let policy = match self.writes.get(&signature) {
            Some(&runs) if runs >= MAX_SAME_WRITES => Repeat::Refused(runs),
            _ => repeat_policy(&self.seen, &self.mutations, &signature, cacheable, mutates),
        };
        match policy {
            Repeat::Cached(cached) => {
                self.repeats += 1;
                self.answer_only |= self.repeats >= MAX_REPEATS;
                let done = Done {
                    call_id: call.id,
                    name,
                    args,
                    result: with_repeat_note(&cached),
                    risk: assessment.risk,
                    summary: assessment.summary,
                    duration_ms: 0,
                };
                self.finish(session, done).await;
                return Ok(true);
            }
            Repeat::Refused(runs) => {
                self.answer_only = true;
                let error = format!("cet appel a déjà été exécuté {runs} fois à l'identique");
                let done = Done::rejected(&call, args, &assessment.summary, error);
                self.finish(session, done).await;
                return Ok(true);
            }
            Repeat::Fresh => {}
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

        let denied = if needs_approval {
            self.deny(session, &call, &args, &assessment).await?
        } else {
            false
        };

        let started = Instant::now();
        // Stop n'attend pas la fin de l'outil : l'abandonner l'arrête, et
        // run_calls lui donne le résultat « appel annulé ».
        let host = self.host;
        let result = tokio::select! {
            result = self.run_tool(session, &name, &args, &assessment, denied) => result,
            _ = crate::llm::cancelled(host.cancel_token()) => return Err(AgentError::Cancelled),
        };
        if !denied && assessment.invalid.is_none() {
            if !result.is_error && FILE_WRITES.contains(&name.as_str()) {
                *self.writes.entry(signature.clone()).or_default() += 1;
            }
            self.remember(signature, mutates, cacheable, &result);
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

    /// Parses and checks the call's arguments. A bad call gets its error as
    /// its result, and None comes back.
    async fn checked_args(
        &self,
        session: &mut Session,
        call: &ToolCall,
        truncated: bool,
    ) -> Option<Value> {
        let done = match parse_tool_args(&call.function.arguments) {
            Ok(args) => {
                let name = &call.function.name;
                match crate::tools::schema::validate_tool_arguments(&self.definitions, name, &args)
                {
                    Ok(()) => return Some(args),
                    // Some servers send `{}` in place of arguments they could
                    // not read, most often because the answer was cut.
                    Err(error) if args.as_object().is_some_and(|args| args.is_empty()) => {
                        let error = format!("{error}. Les arguments sont arrivés vides : {CUT_ARGUMENTS}");
                        Done::rejected(call, args, "Arguments invalides", error)
                    }
                    Err(error) => Done::rejected(call, args, "Arguments invalides", error),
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

    fn read_only_refusal(&self) -> &'static str {
        if self.mode == Mode::Plan {
            "mode plan actif : cette action modifierait l'ordinateur. Décris-la dans le plan au lieu de l'exécuter."
        } else {
            "un sous-agent travaille en lecture seule"
        }
    }

    /// Asks for approval. Returns true when the call is refused.
    async fn deny(
        &self,
        session: &Session,
        call: &ToolCall,
        args: &Value,
        assessment: &crate::tools::Assessment,
    ) -> Result<bool, AgentError> {
        // A sub-agent has nobody to ask.
        let denied =
            self.mode == Mode::SubAgent || !self.ask_user(session, call, args, assessment).await;
        self.check_cancelled()?;
        Ok(denied)
    }

    async fn run_tool(
        &mut self,
        session: &mut Session,
        name: &str,
        args: &Value,
        assessment: &crate::tools::Assessment,
        denied: bool,
    ) -> ToolResult {
        if denied {
            ToolResult::error(
                "l'utilisateur a refusé cet appel. N'insiste pas : explique ce que tu voulais faire ou propose autre chose.",
            )
        } else if let Some(reason) = &assessment.invalid {
            ToolResult::error(reason.clone())
        } else if matches!(
            ToolRegistry::find(name).map(|spec| &spec.handler),
            Some(Handler::Agent)
        ) {
            let outcome = self.delegate(session, args).await;
            ToolRegistry::wrap(outcome, self.output_cap)
        } else if let Some(tool) = self.tools.mcp_tool(name) {
            // No TOOL_TIMEOUT here: the user may take a while to answer the server.
            let session_id = session.id.as_str();
            let ask = |question, choices| self.ask_mcp(session_id, name, assessment, question, choices).boxed();
            let outcome = crate::mcp::call_asking(&self.tools.tools.mcp_servers, tool, args, &ask).await;
            ToolRegistry::wrap(outcome, self.output_cap)
        } else {
            let run = ToolRegistry::execute(&self.tools, name, args, self.output_cap);
            match tokio::time::timeout(TOOL_TIMEOUT, run).await {
                Ok(result) => result,
                Err(_) => ToolResult::error("outil interrompu : délai dépassé"),
            }
        }
    }

    /// Bookkeeping after a call that ran: a read is kept for identical
    /// calls, a change on disk drops them.
    fn remember(&mut self, signature: String, mutates: bool, cacheable: bool, result: &ToolResult) {
        if mutates {
            // The disk changed: earlier reads may be stale.
            self.seen.clear();
            // Only back-to-back repeats count: edit, check, edit, check is work.
            self.mutations.retain(|key, _| *key == signature);
            *self.mutations.entry(signature).or_default() += 1;
        } else if cacheable {
            self.seen.insert(signature, result.clone());
        }
    }

    async fn ask_user(
        &self,
        session: &Session,
        call: &ToolCall,
        args: &Value,
        assessment: &crate::tools::Assessment,
    ) -> bool {
        self.ask(ApprovalRequest {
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
        }, Vec::new())
        .await
        .is_some()
    }

    /// Asks the user a question an MCP server sends during a call, in the
    /// approval dialog. A sub-agent has nobody to ask.
    async fn ask_mcp(
        &self,
        session_id: &str,
        name: &str,
        assessment: &crate::tools::Assessment,
        question: String,
        choices: Vec<Choice>,
    ) -> Option<String> {
        if self.mode == Mode::SubAgent {
            return None;
        }
        self.ask(ApprovalRequest {
            session_id: session_id.to_string(),
            call_id: uuid::Uuid::new_v4().to_string(),
            name: name.to_string(),
            // The dialog shows a "content" argument as text.
            args: json!({ "content": question }),
            risk: assessment.risk,
            summary: assessment.summary.clone(),
            reason: format!("Le serveur de l'outil {name} demande ton accord."),
        }, choices)
        .await
    }

    /// Shows `request` to the user and waits for the answer: the value picked
    /// among `choices`, empty for a plain approval, None for a refusal.
    async fn ask(&self, request: ApprovalRequest, choices: Vec<Choice>) -> Option<String> {
        self.host.emit(AgentEvent::ApprovalRequest {
            session_id: request.session_id.clone(),
            call_id: request.call_id.clone(),
            name: request.name.clone(),
            args: request.args.clone(),
            risk: request.risk,
            summary: request.summary.clone(),
            reason: request.reason.clone(),
            choices: choices.clone(),
        });
        let (session_id, call_id) = (request.session_id.clone(), request.call_id.clone());
        let answer = if choices.is_empty() {
            self.host.approve(request).await.then(String::new)
        } else {
            // Seule une valeur proposée par le serveur compte, pour lui comme pour le journal.
            self.host
                .choose(request, &choices)
                .await
                .filter(|value| choices.iter().any(|choice| choice.value == *value))
        };
        self.host.emit(AgentEvent::ApprovalResolved {
            session_id,
            call_id,
            allowed: answer.is_some(),
            choice: answer.clone().filter(|value| !value.is_empty()),
        });
        answer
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
            cfg.agent.max_steps = SUBAGENT_STEPS.min(cfg.max_steps());
            // The local model's own count would win over the sub-agent cap too.
            cfg.server.max_steps = cfg.agent.max_steps;
            // The profile's own count would win over the sub-agent cap.
            for profile in &mut cfg.model.profiles {
                profile.max_steps = 0;
            }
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
                Default::default(),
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

/// A call the model wrote in its answer instead of making it. A mark alone is
/// not enough, since an answer may talk about these formats: a known tool must
/// follow it.
fn is_text_call(content: Option<&str>, finish_reason: Option<&str>, definitions: &[Value]) -> bool {
    let content = content.unwrap_or("").trim();
    if content.is_empty() {
        return finish_reason == Some("tool_calls");
    }
    CALL_MARKS.iter().any(|mark| {
        content.match_indices(mark).any(|(start, _)| {
            let after: String = content[start + mark.len()..].chars().take(80).collect();
            definitions
                .iter()
                .filter_map(|tool| tool["function"]["name"].as_str())
                .any(|name| after.contains(name))
        })
    })
}

fn text_call_nudge() -> String {
    "(Agion) Ton dernier appel d'outil était écrit dans ta réponse : il n'a pas été exécuté. \
     Refais-le maintenant avec le vrai mécanisme d'appel d'outil."
        .into()
}

/// Learns how far our token estimate is from the server's count.
fn learn_ratio(session: &mut Session, estimate: Option<usize>, counted: u64) {
    if let Some(estimate) = estimate.filter(|&estimate| estimate > 0 && counted > 0) {
        session.token_ratio = Some((counted as f64 / estimate as f64).clamp(0.5, 1.5));
    }
}

/// Tokens one answer may write. 0 means automatic: a quarter of the window
/// for a local model, whose small window must still fit whole files; for an
/// API, Claude's ratio (128k out of a 1M window), 4096 at least. No answer
/// gets more than a quarter of the window.
/// Asked once when the answer was cut in the reasoning: the model planned
/// whole files in its head instead of writing them with the tools.
fn cut_in_reasoning_nudge(max_tokens: u32) -> String {
    format!(
        "(Agion) Ta réponse précédente a été coupée pendant ta réflexion, à la limite de {max_tokens} tokens. \
         Réfléchis brièvement, puis agis tout de suite : un appel d'outil à la fois. \
         N'écris pas le contenu des fichiers dans ta réflexion, écris-le directement avec l'outil."
    )
}

fn output_limit(setting: u32, window: usize, local: bool) -> u32 {
    let wanted = match setting {
        0 if local => window / 4,
        0 => (window * 128 / 1000).max(4096),
        _ => setting as usize,
    };
    wanted.min(window / 4).max(256) as u32
}

/// Below a few milliseconds of writing, the rate says nothing.
fn tokens_per_second(tokens: u64, writing: Duration) -> Option<f64> {
    let seconds = writing.as_secs_f64();
    (tokens > 0 && seconds >= 0.05).then(|| tokens as f64 / seconds)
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

/// The answer's text with its spacing normalised, None when empty.
fn normalized_answer(content: Option<&str>) -> Option<String> {
    content
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty())
}

fn delta_kind(kind: DeltaKind) -> &'static str {
    match kind {
        DeltaKind::Content => "content",
        DeltaKind::Reasoning => "reasoning",
        DeltaKind::ToolCall => "tool_call",
    }
}

/// Under the JSON envelope protocol, the call or the answer arrives as text.
fn apply_envelope(turn: &mut AssistantTurn, step: u32) -> Result<(), AgentError> {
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
    Ok(())
}

/// What to do with a call: answer it from the cache, refuse it, or run it.
enum Repeat {
    Cached(ToolResult),
    /// A mutating call already run this many times back to back.
    Refused(u32),
    Fresh,
}

fn repeat_policy(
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
    if mutates && runs >= MAX_REPEATS {
        Repeat::Refused(runs)
    } else {
        Repeat::Fresh
    }
}

/// The cached result, with a note telling the model it already has it.
fn with_repeat_note(cached: &ToolResult) -> ToolResult {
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

#[cfg(test)]
mod tests {
    #[test]
    fn automatic_output_limit_follows_the_window() {
        use super::output_limit;
        assert_eq!(output_limit(0, 1_000_000, false), 128_000);
        assert_eq!(output_limit(0, 80_000, false), 10_240);
        assert_eq!(output_limit(0, 16_384, false), 4_096);
        assert_eq!(output_limit(0, 80_000, true), 20_000);
        assert_eq!(output_limit(0, 8_192, true), 2_048);
        assert_eq!(output_limit(30_000, 80_000, false), 20_000);
        assert_eq!(output_limit(4_096, 1_000_000, true), 4_096);
    }

    #[test]
    fn tokens_per_second_needs_usage_and_time() {
        use super::tokens_per_second;
        use std::time::Duration;
        assert_eq!(tokens_per_second(100, Duration::from_secs(4)), Some(25.0));
        assert_eq!(tokens_per_second(0, Duration::from_secs(4)), None);
        assert_eq!(tokens_per_second(100, Duration::ZERO), None);
    }

    use super::*;
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    struct TestHost {
        events: Mutex<Vec<AgentEvent>>,
        allow: bool,
        cancel: AtomicBool,
        /// Presses Stop while an approval is pending.
        cancel_on_ask: bool,
        /// Valeur choisie parmi celles d'un serveur, proposée ou non.
        pick: Option<&'static str>,
        /// What the user writes during the run: one batch per call of take_messages.
        inbox: Mutex<std::collections::VecDeque<Vec<Message>>>,
    }

    impl TestHost {
        fn new(allow: bool) -> Self {
            Self {
                events: Mutex::new(Vec::new()),
                allow,
                cancel: AtomicBool::new(false),
                cancel_on_ask: false,
                pick: None,
                inbox: Mutex::new(Default::default()),
            }
        }
    }

    #[async_trait]
    impl AgentHost for TestHost {
        fn emit(&self, event: AgentEvent) {
            self.events.lock().unwrap().push(event);
        }

        async fn approve(&self, _request: ApprovalRequest) -> bool {
            if self.cancel_on_ask {
                self.cancel.store(true, Ordering::Relaxed);
            }
            self.allow
        }

        async fn choose(&self, request: ApprovalRequest, choices: &[Choice]) -> Option<String> {
            match self.pick {
                Some(pick) => Some(pick.to_string()),
                None if self.approve(request).await => crate::mcp::allow_once(choices),
                None => None,
            }
        }

        fn is_cancelled(&self) -> bool {
            self.cancel.load(Ordering::Relaxed)
        }

        fn cancel_token(&self) -> &AtomicBool {
            &self.cancel
        }

        async fn persist(&self, _session: &Session) {}

        fn take_messages(&self) -> Vec<Message> {
            self.inbox.lock().unwrap().pop_front().unwrap_or_default()
        }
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

    /// Streams several tool calls in one turn.
    fn tool_calls(calls: &[(&str, Value)]) -> String {
        let calls: Vec<Value> = calls
            .iter()
            .enumerate()
            .map(|(index, (name, args))| json!({
                "index": index,
                "id": format!("call_{index}"),
                "type": "function",
                "function": {"name": name, "arguments": args.to_string()}
            }))
            .collect();
        let delta = json!({"choices": [{"delta": {"tool_calls": calls}}]});
        format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"tool_calls\"}}]}}\n\ndata: [DONE]")
    }

    fn answer(text: &str) -> String {
        let delta = json!({"choices": [{"delta": {"content": text}}]});
        format!("data: {delta}\n\ndata: [DONE]")
    }

    /// Serves the given SSE bodies, one per request, on a local port.
    async fn mock_model(bodies: Vec<String>) -> (ChatClient, tokio::task::JoinHandle<()>) {
        let (client, server, _) = recording_model(bodies).await;
        (client, server)
    }

    /// Same, and keeps the body of every request the agent sent.
    async fn recording_model(
        bodies: Vec<String>,
    ) -> (ChatClient, tokio::task::JoinHandle<()>, std::sync::Arc<std::sync::Mutex<Vec<Value>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = requests.clone();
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
                        let body = &request[end + 4..end + 4 + length];
                        seen.lock().unwrap().push(serde_json::from_slice(body).unwrap_or(Value::Null));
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
        (client, server, requests)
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

    #[tokio::test]
    async fn a_message_written_during_the_run_reaches_the_model_at_the_next_step() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server, requests) = recording_model(vec![
            tool_call("list_dir", json!({"path": "."})),
            answer("fini"),
        ])
        .await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Liste"));
        let host = TestHost::new(true);
        // Nothing at the first step; the message is there once the tool has run.
        *host.inbox.lock().unwrap() = [vec![], vec![Message::user("Et trie par date")]].into();
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.abort();

        let roles: Vec<&str> = session.messages.iter().map(|m| m.role.as_str()).collect();
        assert_eq!(roles, ["user", "assistant", "tool", "user", "assistant"]);
        // The second request ends with the new message, after the result of the tool.
        let requests = requests.lock().unwrap();
        let sent = requests[1]["messages"].as_array().unwrap();
        assert_eq!(sent.last().unwrap()["content"], "Et trie par date");
        assert_eq!(sent[sent.len() - 2]["role"], "tool");
        // The interface learns about it like any other message.
        let shown = host.events.lock().unwrap().iter().any(|event| {
            matches!(event, AgentEvent::Message { message, .. } if message.content.as_deref() == Some("Et trie par date"))
        });
        assert!(shown);
    }

    #[tokio::test]
    async fn a_message_written_during_the_answer_is_answered_in_the_same_run() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server, requests) = recording_model(vec![answer("un"), answer("deux")]).await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Premier"));
        let host = TestHost::new(true);
        *host.inbox.lock().unwrap() = [vec![], vec![Message::user("Second")]].into();
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.abort();

        let said: Vec<_> = session.messages.iter().filter_map(|m| m.content.as_deref()).collect();
        assert_eq!(said, ["Premier", "un", "Second", "deux"]);
        assert_eq!(requests.lock().unwrap().len(), 2);
        let finished = host
            .events
            .lock()
            .unwrap()
            .iter()
            .filter(|event| matches!(event, AgentEvent::RunFinished { .. }))
            .count();
        assert_eq!(finished, 1);
    }

    #[tokio::test]
    async fn a_sub_agent_leaves_the_user_messages_to_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = config(dir.path());
        let client = ChatClient::from_url("http://127.0.0.1:9".into(), reqwest::Client::new());
        let host = TestHost::new(true);
        *host.inbox.lock().unwrap() = [vec![Message::user("Pour le parent")]].into();
        let mut session = Session::new(None);
        let mut sub = Run::new(&host, &client, &cfg, dir.path(), dir.path(), Mode::SubAgent, Default::default());
        assert!(!sub.take_user_messages(&mut session).await);
        let mut parent = Run::new(&host, &client, &cfg, dir.path(), dir.path(), Mode::Normal, Default::default());
        assert!(parent.take_user_messages(&mut session).await);
        assert_eq!(session.messages[0].content.as_deref(), Some("Pour le parent"));
    }

    #[tokio::test]
    async fn calls_of_a_metered_client_are_counted_for_its_connection() {
        let dir = tempfile::tempdir().unwrap();
        let counted = r#"data: {"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":8,"total_tokens":128,"prompt_cache_hit_tokens":100}}"#;
        let (client, server) = mock_model(vec![
            tool_call("list_dir", json!({"path": "."})),
            format!("data: {}\n\n{counted}\n\ndata: [DONE]", json!({"choices": [{"delta": {"content": "fini"}}]})),
        ])
        .await;
        let client = client.with_model(Some("flash".into())).with_meter(crate::llm::Meter {
            data_dir: dir.path().to_path_buf(),
            profile: "p1".into(),
            session: Some("s1".into()),
        });
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Liste"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.abort();

        // Two calls to the model: the tool call, sent without a count, then the answer.
        let usage = crate::usage::summary(dir.path(), "p1");
        assert_eq!(usage.models[0].model, "flash");
        assert_eq!(
            usage.models[0].total,
            crate::usage::Counters { requests: 2, input: 20, cached: 100, output: 8 }
        );
        assert!(crate::usage::session_cost(dir.path(), "s1").counted);
    }

    /// Le journal reçoit le choix fait, et seulement s'il a été proposé.
    #[tokio::test]
    async fn an_approval_logs_only_an_offered_choice() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = config(dir.path());
        let client = ChatClient::from_url("http://127.0.0.1:9".into(), reqwest::Client::new());
        let choices = vec![
            Choice { value: "DENY_ONCE".into(), label: "Refuser".into() },
            Choice { value: "ALLOW_ONCE".into(), label: "Autoriser une fois".into() },
        ];
        for (pick, expected) in [("DENY_ONCE", Some("DENY_ONCE")), ("PAS_PROPOSE", None)] {
            let mut host = TestHost::new(true);
            host.pick = Some(pick);
            let run = Run::new(&host, &client, &cfg, dir.path(), dir.path(), Mode::Normal, Default::default());
            let request = ApprovalRequest {
                session_id: "s".into(),
                call_id: "c".into(),
                name: "mcp__agenda__envoyer".into(),
                args: json!({}),
                risk: Risk::Write,
                summary: "Envoyer".into(),
                reason: "Le serveur demande ton accord.".into(),
            };
            let answer = run.ask(request, choices.clone()).await;
            assert_eq!(answer.as_deref(), expected);
            let events = host.events.lock().unwrap();
            let resolved = events.iter().find_map(|event| match event {
                AgentEvent::ApprovalResolved { allowed, choice, .. } => Some((*allowed, choice.clone())),
                _ => None,
            });
            assert_eq!(resolved, Some((expected.is_some(), expected.map(str::to_string))));
        }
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

    #[test]
    fn envelope_becomes_a_call_or_an_answer() {
        let mut turn = AssistantTurn {
            content: Some(r#"{"tool": "read_file", "arguments": {"path": "a.txt"}}"#.into()),
            ..Default::default()
        };
        apply_envelope(&mut turn, 3).unwrap();
        assert_eq!(turn.content, None);
        assert_eq!(turn.tool_calls[0].id, "s3_json_0");
        assert_eq!(turn.tool_calls[0].function.name, "read_file");
        assert_eq!(parse_tool_args(&turn.tool_calls[0].function.arguments).unwrap()["path"], "a.txt");

        let mut turn = AssistantTurn {
            content: Some(r#"{"answer": "fini"}"#.into()),
            ..Default::default()
        };
        apply_envelope(&mut turn, 1).unwrap();
        assert_eq!(turn.content.as_deref(), Some("fini"));
        assert!(turn.tool_calls.is_empty());

        let mut turn = AssistantTurn {
            content: Some("du texte libre".into()),
            ..Default::default()
        };
        assert!(matches!(apply_envelope(&mut turn, 1), Err(AgentError::Llm(LlmError::Parse(_)))));
    }

    #[test]
    fn repeat_policy_caches_reads_and_counts_writes() {
        let mut seen = HashMap::new();
        seen.insert("read|{}".to_string(), ToolResult::error("x"));
        let mut mutations = HashMap::new();
        mutations.insert("write|{}".to_string(), MAX_REPEATS);
        let policy = |signature, cacheable, mutates| {
            repeat_policy(&seen, &mutations, signature, cacheable, mutates)
        };
        assert!(matches!(policy("read|{}", true, false), Repeat::Cached(_)));
        assert!(matches!(policy("read|{}", false, false), Repeat::Fresh));
        assert!(matches!(policy("write|{}", true, true), Repeat::Refused(MAX_REPEATS)));
        assert!(matches!(policy("write|{}", true, false), Repeat::Fresh));
        assert!(matches!(policy("other|{}", true, true), Repeat::Fresh));
        let noted = with_repeat_note(&seen["read|{}"]);
        assert!(noted.is_error);
        assert!(noted.content.contains("Appel identique"));
    }

    /// The fake MCP server needs Python: skipped locally without it, an error in CI.
    fn mcp_server(dir: &Path, name: &str) -> Option<crate::config::McpServer> {
        let server = crate::mcp::tests::fake_server(dir, name);
        assert!(server.is_some() || std::env::var_os("CI").is_none(), "Python requis en CI pour les tests MCP");
        server
    }

    /// outline, edit_file with edits and an MCP tool, driven by the loop as a
    /// model would call them.
    #[tokio::test]
    async fn new_tools_run_through_the_agent_loop() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mcp) = mcp_server(dir.path(), "calc-agent") else {
            return;
        };
        std::fs::write(dir.path().join("a.rs"), "fn main() {\n    let x = 1;\n    let y = 2;\n}\n").unwrap();
        let (client, server, requests) = recording_model(vec![
            tool_call("outline", json!({"path": "a.rs"})),
            tool_call("edit_file", json!({"path": "a.rs", "edits": [
                {"old_string": "x = 1", "new_string": "x = 10"},
                {"old_string": "y = 2", "new_string": "y = 20"}
            ]})),
            tool_call("mcp__calc-agent__add", json!({"a": 2, "b": 3})),
            answer("fini"),
        ])
        .await;
        let mut cfg = config(dir.path());
        cfg.tools.mcp_servers = vec![mcp];
        let mut session = Session::new(None);
        session.messages.push(Message::user("Travaille"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        crate::mcp::stop("calc-agent");

        let outputs = tool_outputs(&session);
        assert!(outputs[0].contains("1: fn main()"), "{}", outputs[0]);
        assert!(outputs[1].contains("\"replacements\":2"), "{}", outputs[1]);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.rs")).unwrap(),
            "fn main() {\n    let x = 10;\n    let y = 20;\n}\n"
        );
        assert!(outputs[2].contains("\"content\":\"5\""), "{}", outputs[2]);

        let requests = requests.lock().unwrap();
        let offered: Vec<&str> = requests[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        for name in ["outline", "mcp__calc-agent__add", "mcp__calc-agent__fail"] {
            assert!(offered.contains(&name), "{name} absent de {offered:?}");
        }
    }

    /// view_image with a vision model, no MCP or Python needed.
    #[tokio::test]
    async fn viewed_image_travels_with_the_next_request() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("logo.png"), b"\x89PNG fake").unwrap();
        let (client, server, requests) = recording_model(vec![
            tool_call("view_image", json!({"path": "logo.png"})),
            answer("fini"),
        ])
        .await;
        let mut cfg = config(dir.path());
        cfg.server.mmproj = "mmproj.gguf".into();
        let mut session = Session::new(None);
        session.messages.push(Message::user("Regarde"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let outputs = tool_outputs(&session);
        assert!(outputs[0].contains("image_id"), "{}", outputs[0]);

        let requests = requests.lock().unwrap();
        assert!(requests[0]["tools"].to_string().contains("\"view_image\""));
        // The image travels with the request that follows view_image.
        let last = requests.last().unwrap()["messages"].as_array().unwrap();
        let image = last.last().unwrap();
        assert_eq!(image["role"], "user");
        assert!(image["content"][1]["image_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert!(!requests[0].to_string().contains("image_url"));
    }

    #[tokio::test]
    async fn plan_mode_allows_only_read_only_mcp_tools() {
        let dir = tempfile::tempdir().unwrap();
        let Some(mcp) = mcp_server(dir.path(), "calc-plan") else {
            return;
        };
        let (client, server) = mock_model(vec![
            tool_call("mcp__calc-plan__fail", json!({})),
            tool_call("mcp__calc-plan__add", json!({"a": 1, "b": 1})),
            answer("fini"),
        ])
        .await;
        let mut cfg = config(dir.path());
        cfg.tools.mcp_servers = vec![mcp];
        cfg.agent.plan_mode = true;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Prévois"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        crate::mcp::stop("calc-plan");
        let outputs = tool_outputs(&session);
        assert!(outputs[0].contains("mode plan"), "{}", outputs[0]);
        assert!(outputs[1].contains("\"content\":\"2\""), "{}", outputs[1]);
        // Without a vision model, view_image is not offered.
        assert!(!ToolRegistry::definitions(&ToolContext::from_config(&cfg, dir.path(), dir.path()))
            .iter()
            .any(|tool| tool["function"]["name"] == "view_image"));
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

    /// Stop while the first of two calls waits for approval: both calls
    /// still get a result, so the next request stays valid.
    #[tokio::test]
    async fn cancelling_mid_turn_answers_every_call() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server) = mock_model(vec![tool_calls(&[
            ("write_file", json!({"path": "a.txt", "content": "x"})),
            ("write_file", json!({"path": "b.txt", "content": "y"})),
        ])])
        .await;
        let mut cfg = config(dir.path());
        cfg.agent.approval_mode = ApprovalMode::AlwaysAsk;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Écris deux fichiers"));
        let mut host = TestHost::new(true);
        host.cancel_on_ask = true;
        let outcome = run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path()).await;
        server.await.unwrap();
        assert!(matches!(outcome, Err(AgentError::Cancelled)));
        let calls = session.messages[1].tool_calls.clone().unwrap();
        assert_eq!(calls.len(), 2);
        let results: Vec<&Message> = session.messages[2..].iter().collect();
        assert_eq!(results.len(), 2);
        for (call, result) in calls.iter().zip(results) {
            assert_eq!(result.tool_call_id.as_deref(), Some(call.id.as_str()));
            assert!(result.content.as_deref().unwrap().contains("annulé"));
        }
        assert!(!dir.path().join("a.txt").exists());
    }

    /// write a, write b, write a... is progress, not a loop.
    #[tokio::test]
    async fn alternating_writes_are_not_repeats() {
        let dir = tempfile::tempdir().unwrap();
        let a = || tool_call("write_file", json!({"path": "a.txt", "content": "x"}));
        let b = || tool_call("write_file", json!({"path": "b.txt", "content": "y"}));
        let (client, server) = mock_model(vec![a(), b(), a(), b(), a(), answer("fait")]).await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Écris"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let outputs = tool_outputs(&session);
        assert_eq!(outputs.len(), 5);
        assert!(outputs.iter().all(|o| !o.contains("déjà été exécuté")), "{outputs:?}");
        assert_eq!(session.messages.last().unwrap().content.as_deref(), Some("fait"));
    }

    /// The same write three times in a row is still refused.
    #[tokio::test]
    async fn back_to_back_identical_writes_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let a = || tool_call("write_file", json!({"path": "a.txt", "content": "x"}));
        let (client, server) = mock_model(vec![a(), a(), a(), answer("fait")]).await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Écris"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert!(tool_outputs(&session)[2].contains("déjà été exécuté"));
    }

    /// Polling a background command is never answered from the cache.
    #[tokio::test]
    async fn command_status_is_never_cached() {
        let dir = tempfile::tempdir().unwrap();
        let poll = || tool_call("command_status", json!({}));
        let (client, server) = mock_model(vec![poll(), poll(), poll(), answer("fini")]).await;
        let mut cfg = config(dir.path());
        cfg.agent.shell_enabled = true;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Suis la commande"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let outputs = tool_outputs(&session);
        assert_eq!(outputs.len(), 3);
        assert!(outputs.iter().all(|o| !o.contains("déjà fait")), "{outputs:?}");
        assert_eq!(session.messages.last().unwrap().content.as_deref(), Some("fini"));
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

    /// With the bundled model, whose own count is 100, a sub-agent still
    /// stops after SUBAGENT_STEPS.
    #[tokio::test]
    async fn a_sub_agent_keeps_its_step_cap_with_the_bundled_model() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "x\n").unwrap();
        let mut bodies = vec![tool_call("delegate", json!({"task": "Lis a.txt"}))];
        bodies.extend((0..SUBAGENT_STEPS).map(|i| tool_call("read_file", json!({"path": "a.txt", "limit": i + 1}))));
        bodies.push(answer("Le sous-agent a lu."));
        let (client, server, requests) = recording_model(bodies).await;
        let cfg = config(dir.path());
        assert_eq!(cfg.max_steps(), crate::config::LOCAL_STEPS);
        let mut session = Session::new(None);
        session.messages.push(Message::user("Délègue"));
        run_agent(&TestHost::new(true), &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(requests.lock().unwrap().len(), SUBAGENT_STEPS as usize + 2);
        assert_eq!(session.messages.last().unwrap().content.as_deref(), Some("Le sous-agent a lu."));
    }

    /// Streams some text and one tool call in the same turn.
    fn say_and_call(text: &str, name: &str, args: Value) -> String {
        let say = json!({"choices": [{"delta": {"content": text}}]});
        format!("data: {say}\n\n{}", tool_call(name, args))
    }

    /// Streams an answer cut at the token limit.
    fn cut_answer(text: &str) -> String {
        let delta = json!({"choices": [{"delta": {"content": text}}]});
        format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"length\"}}]}}\n\ndata: [DONE]")
    }

    fn errors(host: &TestHost) -> Vec<String> {
        host.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                AgentEvent::Error { message, .. } => Some(message.clone()),
                _ => None,
            })
            .collect()
    }

    fn told_to_answer(request: &Value) -> bool {
        let last = request["messages"].as_array().unwrap().last().unwrap();
        last["content"].as_str().unwrap().contains(ANSWER_NOW)
    }

    fn offers_tools(request: &Value) -> bool {
        request["tools"].as_array().is_some_and(|tools| !tools.is_empty())
    }

    /// The same text twice: the calls of the second turn are dropped and the
    /// run ends on that text, without an error.
    #[tokio::test]
    async fn the_same_answer_twice_ends_the_run() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "a").unwrap();
        std::fs::write(dir.path().join("b.txt"), "b").unwrap();
        let (client, server, requests) = recording_model(vec![
            say_and_call("Je  lis.", "read_file", json!({"path": "a.txt"})),
            say_and_call("Je lis.", "read_file", json!({"path": "b.txt"})),
        ])
        .await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Lis"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(tool_outputs(&session).len(), 1);
        let last = session.messages.last().unwrap();
        assert_eq!(last.role, "assistant");
        assert_eq!(last.content.as_deref(), Some("Je lis."));
        assert!(last.tool_calls.as_ref().is_none_or(|calls| calls.is_empty()));
        assert!(errors(&host).is_empty(), "{:?}", errors(&host));
        assert_eq!(requests.lock().unwrap().len(), 2);
    }

    /// An answer cut at the token limit with nothing to run is reported.
    #[tokio::test]
    async fn a_cut_answer_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server) = mock_model(vec![cut_answer("Voici le déb")]).await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Écris"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let errors = errors(&host);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("coupée à la limite"), "{}", errors[0]);
        assert!(!errors[0].contains("pendant la réflexion"), "{}", errors[0]);
        let finished = host.events.lock().unwrap().iter().any(|event| {
            matches!(event, AgentEvent::RunFinished { steps: 1, prefill_estimated: true, .. })
        });
        assert!(finished);
    }

    /// Streams reasoning only, cut at the token limit.
    fn cut_reasoning(text: &str) -> String {
        let delta = json!({"choices": [{"delta": {"reasoning_content": text}}]});
        format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"length\"}}]}}\n\ndata: [DONE]")
    }

    /// Cut while thinking: asked once more with a note that is sent, not stored.
    #[tokio::test]
    async fn a_cut_in_the_reasoning_is_relaunched_once() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server, requests) =
            recording_model(vec![cut_reasoning("Je planifie tout le site…"), answer("fini")]).await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Fais un site"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        let last = requests[1]["messages"].as_array().unwrap().last().unwrap().clone();
        assert_eq!(last["role"], "user");
        assert!(last["content"].as_str().unwrap().contains("coupée pendant ta réflexion"));
        assert!(session.messages.iter().all(|m| !m.content.as_deref().unwrap_or("").contains("(Agion)")));
        assert_eq!(session.messages.last().unwrap().content.as_deref(), Some("fini"));
        assert!(errors(&host).is_empty(), "{:?}", errors(&host));
    }

    /// Two cuts in a row: reported, not relaunched forever.
    #[tokio::test]
    async fn a_second_cut_in_the_reasoning_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server, requests) =
            recording_model(vec![cut_reasoning("plan"), cut_reasoning("plan encore")]).await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Fais un site"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert_eq!(requests.lock().unwrap().len(), 2);
        let errors = errors(&host);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("même après une relance"), "{}", errors[0]);
    }

    /// Arguments cut by the token limit get a hint, not the JSON error.
    #[tokio::test]
    async fn cut_arguments_explain_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let delta = json!({"choices": [{"delta": {"tool_calls": [{
            "index": 0, "id": "call_0", "type": "function",
            "function": {"name": "write_file", "arguments": "{\"path\": \"a.txt\", \"content\": \"x"}
        }]}}]});
        let cut = format!("data: {delta}\n\ndata: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"length\"}}]}}\n\ndata: [DONE]");
        let (client, server) = mock_model(vec![cut, answer("fini")]).await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Écris"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let outputs = tool_outputs(&session);
        assert!(outputs[0].contains("limite de tokens"), "{}", outputs[0]);
        assert!(!dir.path().join("a.txt").exists());
    }

    /// Calls made on the last step are dropped and the silent end reported.
    #[tokio::test]
    async fn calls_on_the_last_step_are_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let (client, server, requests) =
            recording_model(vec![tool_call("read_file", json!({"path": "a.txt"}))]).await;
        let mut cfg = config(dir.path());
        cfg.agent.max_steps = 1;
        cfg.server.max_steps = 1;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Lis"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        assert!(tool_outputs(&session).is_empty());
        let request = requests.lock().unwrap()[0].clone();
        assert!(offers_tools(&request) && told_to_answer(&request));
        let errors = errors(&host);
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(errors[0].contains("Limite de 1 étapes atteinte"), "{}", errors[0]);
    }

    /// An identical read is served from the cache with a note; after
    /// MAX_REPEATS of them the model must answer without tools.
    #[tokio::test]
    async fn repeated_reads_come_from_the_cache_then_stop_the_tools() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "contenu").unwrap();
        let read = || tool_call("read_file", json!({"path": "a.txt"}));
        let (client, server, requests) =
            recording_model(vec![read(), read(), read(), answer("fini")]).await;
        let cfg = config(dir.path());
        let mut session = Session::new(None);
        session.messages.push(Message::user("Lis"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let outputs = tool_outputs(&session);
        assert_eq!(outputs.len(), 3);
        assert!(!outputs[0].contains("Appel identique"));
        for output in &outputs[1..] {
            assert!(output.contains("Appel identique"), "{output}");
            assert!(output.contains("contenu"), "{output}");
        }
        let requests = requests.lock().unwrap();
        assert!(!told_to_answer(&requests[2]));
        assert!(offers_tools(&requests[3]) && told_to_answer(&requests[3]));
        assert_eq!(session.messages.last().unwrap().content.as_deref(), Some("fini"));
    }

    /// A sub-agent cannot ask for approval: its calls that need one are denied.
    #[tokio::test]
    async fn a_sub_agent_is_denied_what_needs_approval() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "xyzzy").unwrap();
        let (client, server, requests) = recording_model(vec![
            tool_call("delegate", json!({"task": "Lis a.txt"})),
            tool_call("read_file", json!({"path": "a.txt"})),
            answer("Refusé."),
            answer("Le sous-agent n'a pas pu lire."),
        ])
        .await;
        let mut cfg = config(dir.path());
        cfg.agent.approval_mode = ApprovalMode::AlwaysAsk;
        let mut session = Session::new(None);
        session.messages.push(Message::user("Délègue"));
        let host = TestHost::new(true);
        run_agent(&host, &client, &cfg, &mut session, dir.path(), dir.path())
            .await
            .unwrap();
        server.await.unwrap();
        let requests = requests.lock().unwrap();
        let sub = requests[2]["messages"].to_string();
        assert!(sub.contains("a refusé cet appel"), "{sub}");
        assert!(!sub.contains("xyzzy"), "{sub}");
        assert!(tool_outputs(&session)[0].contains("Refusé."));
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
        cfg.server.max_steps = 4;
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
