//! The agent loop: ask the model, run the tools it calls, feed the results
//! back, until it answers.

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use futures_util::{FutureExt, StreamExt};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::calls::CallLog;
use crate::config::{AllowRule, ApprovalMode, Config, ModelProvider};
use crate::events::AgentEvent;
use crate::llm::{AssistantTurn, ChatClient, ChatParams, DeltaKind, LlmError};
use crate::mcp::Choice;
use crate::sessions::{Message, Session, ToolCall, Usage};
use crate::tools::{ApprovalRequest, Handler, Risk, ToolContext, ToolRegistry, ToolResult};

mod background;
pub mod claude_code;
mod goal;
mod models;
mod on_demand;
mod plan;
mod prompt;
pub mod reviewer;

pub use prompt::Mode;

/// The tool that asks the user something.
pub(crate) const ASK_USER: &str = "ask_user";
/// The tool that starts a sub-agent.
const DELEGATE: &str = "delegate";
const TOOL_TIMEOUT: Duration = Duration::from_secs(310);
/// Retries of the very first request when the server cannot be reached: it is
/// more likely off than busy, and the user is waiting.
const FIRST_RETRIES: u32 = 2;
/// A run nobody watches waits for the network instead, about fifteen minutes:
/// a computer that wakes up is offline for a while. Counted in tries, since the
/// clock goes on while the computer sleeps.
const OFFLINE_RETRIES: u32 = 34;
const OFFLINE_WAIT: Duration = Duration::from_secs(30);
/// Longest wait a server may ask for before the run gives up.
/// Longest wait for a quota of a service to come back.
const MAX_LIMIT: Duration = Duration::from_secs(6 * 3600);
const MAX_WAIT: Duration = Duration::from_secs(120);
/// How often the answer being written is saved.
const DRAFT_EVERY: Duration = Duration::from_secs(3);
/// Times a request is shortened and sent again after a window overflow.
const MAX_SHORTENED: u32 = 2;
const SUBAGENT_STEPS: u32 = 60;
/// Below this window a second context costs more than it saves.
const SUBAGENT_MIN_WINDOW: usize = 32_000;
/// Identical calls tolerated before the model is made to answer.
const MAX_REPEATS: u32 = 2;
/// Steps that may end on the same error, whatever the arguments.
const MAX_SAME_ERRORS: u32 = 4;
/// Times the same change to a file may succeed in a run: past that, the model
/// goes back and forth. Commands are left out: tests run again and again.
const MAX_SAME_WRITES: u32 = 4;
/// Tools whose answer changes on its own: never served from the cache.
const LIVE: [&str; 9] = ["command_status", "computer", "browser_session", "http_request", "screenshot", "clipboard", "ask_user", "compact", "mcp_manage"];
/// Read-only calls of one answer run at the same time, at most.
const PARALLEL: usize = 6;
/// Sub-agents that work at the same time, at most: each mostly waits for its model.
const AGENTS: usize = 20;
const FILE_WRITES: [&str; 4] = ["edit_file", "write_file", "apply_patch", "move_path"];
/// Sent with the request once the tools are over. They stay in the request:
/// taking them out makes the server read the whole prompt again, and some
/// models then write their call as text.
const ANSWER_NOW: &str = "(Agion) Dernière étape : n'appelle plus d'outil, aucun appel ne sera exécuté. \
     Réponds maintenant en texte avec ce que tu as déjà obtenu. Sois bref sur ce qui reste : \
     une ligne, seulement si tu n'as pas pu finir, et ne présente pas comme fait ce qui n'a pas été exécuté.";
/// Kept in the history in place of a call written as text: left as is, the
/// model would later take it for work done.
const CALL_NOT_RUN: &str = "(Appel d'outil écrit en texte : il n'a pas été exécuté.)";
const EMPTY_ANSWER: &str = "(Agion) Ta dernière réponse est arrivée vide. Réponds maintenant à l'utilisateur, en texte.";
const CUT_ARGUMENTS: &str = "ta réponse a sans doute été coupée par la limite de tokens. \
     Refais l'appel avec un contenu plus court : pour un long fichier, écris le début avec \
     write_file puis ajoute la suite par morceaux avec append.";
/// How models announce a call when they write it as text.
const CALL_MARKS: [&str; 4] = ["[TOOL_CALLS]", "<tool_call>", "<|tool_call", "<function="];

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("génération annulée")]
    Cancelled,
    /// Nobody answered a request for approval: the run stops there, to go on
    /// once the user is back.
    #[error("personne n'a répondu à la demande d'accord : {0}")]
    Unanswered(String),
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
    /// Whether the user answered « Toujours autoriser » to such a call. Asked at
    /// each call: a rule given or taken back during the run counts at once.
    async fn always_allowed(&self, _rule: &AllowRule) -> bool {
        false
    }
    /// Client of the local model, for a sub-agent sent to it.
    async fn local_client(&self) -> Result<ChatClient, String> {
        Err("le modèle local n'est pas disponible ici".into())
    }
    fn is_cancelled(&self) -> bool;
    fn cancel_token(&self) -> &AtomicBool;
    async fn persist(&self, session: &Session);
    /// Messages the user wrote since the last call, while the run goes on.
    /// They are handed over once: a host that has none answers nothing.
    fn take_messages(&self) -> Vec<Message> {
        Vec::new()
    }
    /// Whether the last request for approval was left without an answer, which
    /// is not a refusal.
    fn unanswered(&self) -> bool {
        false
    }
    /// Whether the run was started by a scheduled task: nobody waits for it.
    fn unattended(&self) -> bool {
        false
    }
    /// The goal of the conversation: the user may change it during the run.
    async fn goal(&self, session: &Session) -> Option<String> {
        session.goal.clone()
    }
    /// The goal was reached: the conversation has none any more.
    async fn goal_reached(&self, _session_id: &str) {}
    /// The MCP servers of the settings, those of the plugins included.
    async fn mcp_servers(&self) -> Result<Vec<crate::config::McpServer>, String> {
        Err("les réglages MCP ne sont pas accessibles ici".into())
    }
    /// Saves the MCP servers of the settings. Those of the plugins are not
    /// among them: they come back from their plugin.
    async fn save_mcp_servers(&self, _servers: Vec<crate::config::McpServer>) -> Result<(), String> {
        Err("les réglages MCP ne sont pas accessibles ici".into())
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
    // MCP servers start on the first run, then stay up. The services tell
    // their models once.
    let discover = async {
        tokio::join!(
            crate::mcp::discover(&cfg.tools.mcp_servers),
            models::choices(cfg, client.http(), data_dir)
        )
    };
    tokio::pin!(discover);
    let mut tick = tokio::time::interval(Duration::from_millis(200));
    let ((mcp, errors), models) = loop {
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
    let current_allowed = models::current_allowed(cfg);
    let mut alone = cfg.clone();
    // The user allows no model to the sub-agents: there are none.
    alone.agent.subagents_enabled &= current_allowed || !models.is_empty();
    let (background, started) = background::Background::new();
    let mut run = Run::new(host, client, &alone, data_dir, resource_dir, mode, mcp);
    run.tools.session = session.id.clone();
    let current = cfg.model.active().filter(|_| cfg.model.provider == ModelProvider::Api);
    let current = current.map_or("le modèle local", |profile| &profile.model);
    // In what is checked, then in what is sent.
    models::describe(&mut run.definitions, &models, current_allowed.then_some(current));
    models::describe_agents(&mut run.definitions, &alone.agent.custom_agents);
    run.sent = on_demand::sent(&run.definitions);
    run.models = models;
    run.background = Some(background);
    background::alongside(run.drive(session), started).await.map(|_| ())
}

struct Run<'a> {
    host: &'a dyn AgentHost,
    client: &'a ChatClient,
    cfg: &'a Config,
    data_dir: &'a Path,
    resource_dir: &'a Path,
    mode: Mode,
    tools: ToolContext,
    /// Every tool the model may use.
    definitions: Vec<Value>,
    /// What each request carries: the rare ones are a line in `use_tool`.
    sent: Vec<Value>,
    /// Models a sub-agent may run on; empty when there is no choice.
    models: Vec<models::Choice>,
    system: String,
    /// Tokens available for the prompt once the answer is reserved.
    budget: usize,
    max_tokens: u32,
    /// Results of read-only calls since the last change on disk, as long as
    /// the model still has them in its context.
    seen: HashMap<String, ToolResult>,
    /// Messages left out of the last request.
    dropped: usize,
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
    /// What each sub-agent did, by call, until its result is stored.
    missions: Mutex<HashMap<String, Mission>>,
    /// Sub-agents that work while the agent goes on; None where it has to wait for them.
    background: Option<background::Background<'a>>,
    /// Folders whose instructions the model has in its context.
    folders: HashSet<std::path::PathBuf>,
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
        let budget = window.saturating_sub(max_tokens as usize + 512).min(cfg.context_room()).max(1024);
        let mut tools = ToolContext::from_config(cfg, data_dir, resource_dir);
        tools.subagents &= mode == Mode::Normal && window >= SUBAGENT_MIN_WINDOW;
        tools.user = matches!(mode, Mode::Normal | Mode::Plan);
        tools.mcp = mcp;
        // One result may not eat more than about a third of the prompt.
        tools.output_cap = cfg.agent.max_tool_output_chars.min(budget).max(2_000);
        let definitions = ToolRegistry::definitions(&tools);
        let sent = on_demand::sent(&definitions);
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
            sent,
            models: Vec::new(),
            system,
            budget,
            max_tokens,
            seen: HashMap::new(),
            dropped: 0,
            mutations: HashMap::new(),
            repeats: 0,
            errors: HashMap::new(),
            writes: HashMap::new(),
            answer_only: false,
            warned: false,
            partial: Mutex::default(),
            missions: Mutex::default(),
            background: None,
            folders: HashSet::new(),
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

    /// Hands over the output of the background commands and sub-agents that ended meanwhile.
    async fn tell_ended_commands(&mut self, session: &mut Session) -> bool {
        if !matches!(self.mode, Mode::Normal | Mode::Plan) {
            return false;
        }
        let missions = self.background.as_ref().map(|background| background.take_ended()).unwrap_or_default();
        for ended in &missions {
            if let Some(mission) = &ended.mission {
                self.usage.add(mission.usage);
                session.usage.add(mission.usage);
            }
            ended.file(session);
            tell_agent(self.host, session, &ended.text(self.tools.output_cap)).await;
        }
        let ended = crate::tools::shell::jobs::take_ended(&session.id);
        for text in &ended {
            tell_agent(self.host, session, text).await;
        }
        !ended.is_empty() || !missions.is_empty()
    }

    fn missions_left(&self) -> usize {
        self.background.as_ref().map_or(0, |background| background.pending())
    }

    /// The model has answered, but it asked to be woken by a command: waits for
    /// it, or for a message of the user. False when there is nothing to wait for.
    async fn wait_for_commands(&mut self, session: &mut Session) -> Result<bool, AgentError> {
        if self.mode != Mode::Normal {
            return Ok(false);
        }
        let mut announced = false;
        loop {
            self.check_cancelled()?;
            if self.tell_ended_commands(session).await || self.take_user_messages(session).await {
                // Something new: the model may use its tools again.
                self.allow_tools();
                return Ok(true);
            }
            let missions = self.missions_left();
            if missions == 0 && !crate::tools::shell::jobs::awaited(&session.id) {
                return Ok(false);
            }
            if !announced {
                announced = true;
                self.host.emit(AgentEvent::Activity { session_id: session.id.clone(), text: if missions > 0 { "Attend ses subagents" } else { "Attend la fin d'une commande" }.into() });
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    async fn drive(mut self, session: &mut Session) -> Result<Usage, AgentError> {
        let mut max_steps = self.cfg.max_steps();
        if self.mode == Mode::Normal && goal::current(session).is_some() {
            max_steps = max_steps.saturating_mul(goal::STEPS);
        }
        let mut pursuit = goal::Pursuit::new(session);
        let mut last_answer: Option<String> = None;
        let mut steps = 0;
        let mut relaunched = false;
        let mut stop = "answer";
        let mut end_hooks = crate::tools::hooks::AtEnd::new(reviewer::Reviewer::new(self.cfg, session).filter(|_| self.mode == Mode::Normal));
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
            self.tell_ended_commands(session).await;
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
                // Nothing at all: the user would only see silence.
                if !has_answer && !relaunched && !ignored_calls && step < max_steps {
                    relaunched = true;
                    self.nudge = Some(EMPTY_ANSWER.into());
                    continue;
                }
                // Sub-agents still at work are always waited for: they stop with the run.
                if step < max_steps && (!self.answer_only || self.missions_left() > 0) && self.wait_for_commands(session).await? {
                    last_answer = None;
                    continue;
                }
                // The sub-agents leave it to the run that started them.
                if self.mode == Mode::Normal {
                    let can_go_on = step < max_steps && !self.answer_only;
                    let next = if can_go_on { pursuit.next(self.host, session).await } else { goal::Next::End { reached: false } };
                    if let goal::Next::Again(text) = &next {
                        tell_agent(self.host, session, text).await;
                        last_answer = None;
                        relaunched = false;
                        continue;
                    }
                    if self.end_hooks(session, &mut end_hooks, can_go_on).await? {
                        last_answer = None;
                        continue;
                    }
                    if matches!(next, goal::Next::End { reached: true }) {
                        session.goal = None;
                        self.host.goal_reached(&session.id).await;
                    }
                }
                let no_answer = !has_answer;
                stop = match () {
                    _ if truncated => "length",
                    _ if step == max_steps => "step_limit",
                    _ if text_call => "text_call",
                    _ if self.answer_only => "loop",
                    _ if no_answer => "empty",
                    _ => "answer",
                };
                self.report_silent_end(session, stop, has_answer, no_answer, max_steps);
                break;
            }
            self.run_calls(session, tool_calls, truncated).await?;
            // Progress made: a later cut may be relaunched again.
            relaunched = false;
            // The plan the user sees: a plan left untouched for several steps
            // would stay on its first line until the end of the run.
            if self.mode == Mode::Normal && self.nudge.is_none() {
                self.nudge = plan::nudge(&session.messages);
            }
        }

        if self.missions_left() > 0 {
            self.host.emit(AgentEvent::Warning {
                session_id: session.id.clone(),
                message: "Des subagents travaillaient encore à la dernière étape : ils sont arrêtés.".into(),
            });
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

    /// Runs the hooks of the end. True when one failed and the agent goes back to work.
    async fn end_hooks(
        &self,
        session: &mut Session,
        hooks: &mut crate::tools::hooks::AtEnd,
        can_go_on: bool,
    ) -> Result<bool, AgentError> {
        let failure = tokio::select! {
            failure = hooks.run(&self.tools) => failure,
            _ = crate::llm::cancelled(self.host.cancel_token()) => return Err(AgentError::Cancelled),
        };
        let Some(failure) = failure else { return Ok(false) };
        Ok(tell_hook(self.host, session, &failure, failure.again && can_go_on).await)
    }

    /// Ties the date, the folder and the memory to the message they were true
    /// for. Only when they changed: the conversation already holds the rest.
    fn attach_context(&self, session: &mut Session) {
        let Some(last) = session.messages.iter().rposition(|message| message.role == "user") else {
            return;
        };
        let now = prompt::run_context(self.cfg, &self.definitions, self.data_dir, plan::pending(session).as_deref());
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
            "dans Réglages > Models, section « Limites du model local »"
        } else {
            "dans Réglages > Réponses et limites"
        };
        // Cut at the token limit with nothing to run: the run would
        // end in silence, mid-sentence or mid-thought.
        let message = if stop == "length" {
            let place = if has_answer { "" } else { " pendant le thinking, même après une relance" };
            format!(
                "La réponse a été coupée à la limite de {} tokens{place}. Augmente « Longueur d'une réponse » {settings}, ou baisse l'effort, puis envoie « continue ».",
                self.max_tokens
            )
        } else if no_answer {
            if stop == "step_limit" {
                format!(
                    "Limite de {max_steps} étapes atteinte. Le travail fait est conservé : envoie « continue » pour reprendre, ou augmente « Étapes par message » {settings}."
                )
            } else if stop == "empty" {
                "Le model n'a rien répondu, même après une relance. Envoie ton message de nouveau.".into()
            } else if stop == "text_call" {
                "Le model a écrit un tool call en texte : il n'a pas été exécuté. Envoie « continue » pour reprendre.".into()
            } else {
                "Le model s'est arrêté sans réponse finale (appels répétés). Envoie un message pour continuer.".into()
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
        let mut ready = HashMap::new();
        // From here on, a call made through use_tool is the call of that tool.
        let tool_calls: Vec<ToolCall> = tool_calls.into_iter().map(|call| self.unwrapped(call)).collect();
        let mut pending = tool_calls.into_iter();
        while let Some(call) = pending.next() {
            let mut outcome = self.check_cancelled();
            if outcome.is_ok() && !ready.contains_key(&call.id) {
                let next: Vec<&ToolCall> = std::iter::once(&call).chain(pending.as_slice()).collect();
                outcome = self.run_together(&session.id, &next, &mut ready).await;
            }
            let outcome = match outcome {
                Ok(()) => {
                    let ready = ready.remove(&call.id);
                    self.call_tool(session, call.clone(), truncated, ready).await
                }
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

    /// The tool behind a call to `use_tool`; the call itself when it only asks
    /// for a manual, or makes no sense: `call_tool` answers it.
    fn unwrapped(&self, call: ToolCall) -> ToolCall {
        let mut call = match parse_tool_args(&call.function.arguments).and_then(|args| on_demand::read(&call, &args)) {
            Ok(on_demand::Asked::Run(run)) if call.function.name == on_demand::USE_TOOL => run,
            _ => call,
        };
        if let Ok(mut args) = parse_tool_args(&call.function.arguments) {
            let repaired = crate::tools::schema::repair_names(&self.definitions, &call.function.name, &mut args);
            let named = call.function.name == DELEGATE && self.take_role(&mut args);
            if repaired || named {
                call.function.arguments = args.to_string();
            }
        }
        call
    }

    /// Gives a mission the model, the effort and the rights of the sub-agent of
    /// the user it names, whatever the call says. True when it names one.
    fn take_role(&self, args: &mut Value) -> bool {
        let agents = &self.cfg.agent.custom_agents;
        let Some(agent) = agents.iter().find(|agent| args["agent"].as_str() == Some(agent.name.trim())) else { return false };
        args["write"] = json!(agent.write);
        if !agent.effort.is_empty() {
            args["effort"] = json!(agent.effort);
        }
        if !agent.model.is_empty() {
            let known = self.models.iter().find(|choice| choice.is(&agent.profile, &agent.model));
            // An unknown name is refused, with the list of those allowed.
            args["model"] = json!(known.map_or(&agent.model, |choice| &choice.key));
        }
        true
    }

    /// Answers a call to `use_tool` that runs nothing.
    fn manual(&self, call: &ToolCall) -> Done {
        let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
        let asked = on_demand::read(call, &args);
        let result = match &asked {
            Ok(on_demand::Asked::Manual(name)) => on_demand::manual(&self.definitions, name)
                .ok_or_else(|| format!("« {name} » n'est pas dans la liste de {}", on_demand::USE_TOOL)),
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
    async fn run_together(
        &self,
        session_id: &str,
        calls: &[&ToolCall],
        ready: &mut HashMap<String, (ToolResult, u64)>,
    ) -> Result<(), AgentError> {
        let mut batch: Vec<(&ToolCall, Value, crate::tools::Assessment)> = Vec::new();
        for call in calls {
            let name = call.function.name.as_str();
            let Some(args) = parse_tool_args(&call.function.arguments).ok().filter(|args| {
                crate::tools::schema::validate_tool_arguments(&self.definitions, name, args).is_ok()
            }) else {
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
                || should_ask(self.cfg.agent.approval_mode, assessment.risk)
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
        let most = if batch[0].0.function.name == DELEGATE { AGENTS } else { PARALLEL };
        let runs: Vec<_> = batch
            .iter()
            .map(|(call, args, _)| {
                async move {
                    let started = Instant::now();
                    let name = call.function.name.as_str();
                    let result = if name == DELEGATE {
                        ToolRegistry::wrap(self.delegate(session_id, &call.id, args).await, self.tools.output_cap)
                    } else {
                        self.execute(name, args).await
                    };
                    (call.id.clone(), (result, started.elapsed().as_millis() as u64))
                }
                .boxed()
            })
            .collect();
        let all = futures_util::stream::iter(runs).buffer_unordered(most).collect::<Vec<_>>();
        tokio::select! {
            done = all => ready.extend(done),
            _ = crate::llm::cancelled(self.host.cancel_token()) => return Err(AgentError::Cancelled),
        }
        Ok(())
    }

    async fn execute(&self, name: &str, args: &Value) -> ToolResult {
        // A skill is meant to be read in full: its text may be long, as far as
        // the context of the model leaves room for it.
        let cap = if name == "load_skill" {
            self.tools.output_cap.max(60_000).min(self.budget.saturating_mul(2).max(4_000))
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
    fn count_errors(&mut self, results: &[Message]) {
        let failed = |message: &Message| message.meta.as_ref().is_some_and(|meta| meta["is_error"] == true);
        let changed = results.iter().any(|message| {
            !failed(message)
                && message.name.as_deref().is_some_and(|name| {
                    let args = message.meta.as_ref().map(|meta| &meta["args"]).unwrap_or(&Value::Null);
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
            AgentError::Unanswered(_) => "personne n'a répondu à la demande d'accord : l'appel n'a pas abouti. Vérifie ce qui est déjà fait, puis refais-le s'il est toujours utile.",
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
            system.push_str(&prompt::structured_protocol(&self.sent));
        }
        // What the conversation aims at, set with `/goal`: given at every step.
        if let Some(goal) = goal::current(session) {
            system.push_str(&format!("\n\n{}\n", goal::rule(goal)));
        }
        let note = match (self.answer_only, nudge) {
            (true, _) => Some(ANSWER_NOW.to_string()),
            (false, nudge) => nudge,
        };
        // With the envelope protocol the tools live in the prompt.
        let wire_tools = if structured { Vec::new() } else { self.sent.clone() };
        let params = self.chat_params(structured);

        // With the files of the conversation, deleted with it. A sub-agent uses
        // those of the one that started it.
        let results = crate::attachments::dir(self.data_dir, &self.tools.session)
            .ok()
            .filter(|_| !self.cfg.tools.disabled.iter().any(|name| name == "read_file"));
        let mut shortened = 0;
        let (mut turn, waiting, writing) = loop {
            let prepared = crate::context::prepare(
                self.client,
                self.cfg,
                session,
                &system,
                &self.sent,
                self.budget,
                structured,
                self.tools.vision.then_some(self.data_dir),
                self.data_dir,
                results.as_deref(),
                self.host.cancel_token(),
            )
            .await;
            self.report_context(session, &prepared).await;
            // Results left the context: reading them again is not a loop.
            if prepared.summarized_messages > 0 || prepared.shortened || prepared.dropped > self.dropped {
                self.seen.clear();
                self.folders.clear();
                self.repeats = 0;
            }
            self.dropped = prepared.dropped;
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
                        text: "Conversation trop longue pour le model, je la résume".into(),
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
        if prepared.summarized_messages > 0 || prepared.shortened {
            self.host.persist(session).await;
        }
        if prepared.shortened {
            self.host.emit(AgentEvent::Activity {
                session_id: session_id.clone(),
                text: "Vieux résultats de tools raccourcis".into(),
            });
        }
        if prepared.summarized_messages > 0 {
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
                    .sent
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
            let offline = self.host.unattended() && matches!(error, LlmError::Http(_));
            let retries = match &error {
                _ if offline => OFFLINE_RETRIES,
                LlmError::Http(_) if step == 1 => FIRST_RETRIES,
                error => error.retries(),
            };
            let wait = match error.retry_after() {
                Some(seconds) => Duration::from_secs(seconds),
                None if offline => Duration::from_millis(1500 << attempt).min(OFFLINE_WAIT),
                None => Duration::from_millis(1500 << attempt),
            };
            // A used up quota that says when it comes back: worth waiting for, unless
            // another model can go on at once (the caller switches to it).
            let takes_over = self.mode == Mode::Normal && !self.host.unattended() && self.cfg.takes_over().is_some();
            if !takes_over && matches!(error, LlmError::Api { status: 429, .. }) && retries > 0 && wait > MAX_WAIT && wait <= MAX_LIMIT {
                self.host.emit(AgentEvent::Activity {
                    session_id: session_id.to_string(),
                    text: resumes_at(crate::sessions::now_ms() / 1000 + wait.as_secs() as i64),
                });
                tokio::select! {
                    _ = tokio::time::sleep(wait) => continue,
                    _ = crate::llm::cancelled(self.host.cancel_token()) => return Err(AgentError::Cancelled),
                }
            }
            if attempt >= retries || wait > MAX_WAIT {
                return Err(error.into());
            }
            attempt += 1;
            if first_token.is_some() {
                self.host.emit(AgentEvent::Restarted { session_id: session_id.to_string() });
            }
            self.host.emit(AgentEvent::Activity {
                session_id: session_id.to_string(),
                text: format!("Le model ne répond pas, nouvel essai ({attempt}/{retries})"),
            });
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = crate::llm::cancelled(self.host.cancel_token()) => return Err(AgentError::Cancelled),
            }
        }
    }

    /// Runs one tool call and stores its result, already known when the call
    /// ran with others. Returns true when the call repeated an earlier one.
    async fn call_tool(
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
            let again = !done.result.is_error && self.seen.insert(signature, done.result.clone()).is_some();
            if again {
                self.repeats += 1;
                self.answer_only |= self.repeats >= MAX_REPEATS;
            }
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
        let cacheable = !LIVE.contains(&name.as_str());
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
                    agent: None,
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

        if let Some((result, duration_ms)) = ready {
            self.remember(signature, mutates, cacheable, &result);
            let result = self.with_folder_rules(&name, &args, result);
            let (risk, summary) = (assessment.risk, assessment.summary);
            let agent = self.settle(session, &call.id);
            self.finish(session, Done { call_id: call.id, name, args, result, risk, summary, duration_ms, agent }).await;
            return Ok(false);
        }

        // The missions act through calls of their own.
        if mutates && name != DELEGATE && assessment.invalid.is_none() {
            let host = self.host;
            let blocked = tokio::select! {
                blocked = crate::tools::hooks::before_action(&self.tools, &name, &args) => blocked,
                _ = crate::llm::cancelled(host.cancel_token()) => return Err(AgentError::Cancelled),
            };
            if let Some(reason) = blocked {
                self.finish(session, Done::rejected(&call, args, &assessment.summary, reason)).await;
                return Ok(false);
            }
        }

        // ask_user is itself the question.
        let mut needs_approval = assessment.invalid.is_none()
            && name != "ask_user"
            && should_ask(self.cfg.agent.approval_mode, assessment.risk);
        // « Tout valider » keeps its word: the rules only lighten auto_safe.
        let rule = if needs_approval && self.cfg.agent.approval_mode == ApprovalMode::AutoSafe {
            ToolRegistry::allow_rule(&self.tools, &name, &args, &assessment)
        } else {
            None
        };
        if let Some(rule) = &rule {
            needs_approval = !self.host.always_allowed(rule).await;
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
            self.deny(session, &call, &args, &assessment, rule).await?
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
    fn with_folder_rules(&mut self, name: &str, args: &Value, result: ToolResult) -> ToolResult {
        let reads = ["read_file", "code_outline", "list_dir", "search_text"].contains(&name) || FILE_WRITES.contains(&name);
        if !reads || result.is_error || self.cfg.run_chat {
            return result;
        }
        let paths = crate::tools::action_paths(&self.tools, name, args);
        let Ok(mut value) = serde_json::from_str::<Value>(&result.content) else { return result };
        let found = prompt::folder_rules(&self.tools.workspace, &paths, &mut self.folders);
        if found.is_empty() || !value["result"].is_object() {
            return result;
        }
        value["result"]["folder_instructions"] = json!(found);
        ToolResult { content: value.to_string(), is_error: false }
    }

    /// Adds to the result of a change the errors it leaves in the file, so that
    /// the model corrects them at once.
    /// Runs the user's hooks first: they may rewrite the file.
    async fn check_edit(&self, name: &str, args: &Value, result: ToolResult) -> ToolResult {
        if result.is_error || !(FILE_WRITES.contains(&name) || name == "code_navigation" && args["action"] == "rename") {
            return result;
        }
        let Ok(mut value) = serde_json::from_str::<Value>(&result.content) else {
            return result;
        };
        if !value["result"].is_object() {
            return result;
        }
        let files = crate::tools::navigation::changed_files(&self.tools, name, args, &value["result"]);
        let hooks = crate::tools::hooks::after_change(&self.tools, &files).await;
        // Starting a language server runs code of the project: only where the
        // user lets commands run without asking.
        let start = self.cfg.agent.shell_enabled && self.cfg.agent.approval_mode == ApprovalMode::AutoAll;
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
        ToolResult { content: value.to_string(), is_error: false }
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
                    Err(error) => {
                        // Called without its manual: here it is.
                        let manual = on_demand::manual(&self.definitions, name).filter(|_| on_demand::active(&self.sent));
                        let error = manual.map_or(error.clone(), |manual| format!("{error}. Mode d'emploi : {manual}"));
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
        always: Option<AllowRule>,
    ) -> Result<bool, AgentError> {
        // A sub-agent has nobody to ask.
        let denied =
            self.mode == Mode::SubAgent || !self.ask_user(session, call, args, assessment, always).await;
        self.check_cancelled()?;
        Ok(denied)
    }

    async fn run_tool(
        &mut self,
        session: &mut Session,
        call_id: &str,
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
            let outcome = match name {
                "ask_user" => self.question(&session.id, args).await,
                "compact" => self.compact(session, args).await,
                "mcp_manage" => self.mcp_manage(args).await,
                _ => self.delegate(&session.id, call_id, args).await,
            };
            ToolRegistry::wrap(outcome, self.tools.output_cap)
        } else if let Some(tool) = self.tools.mcp_tool(name) {
            // No TOOL_TIMEOUT here: the user may take a while to answer the server.
            let session_id = session.id.as_str();
            let ask = |question, choices| self.ask_mcp(session_id, name, assessment, question, choices).boxed();
            let outcome = crate::mcp::call_asking(&self.tools.tools.mcp_servers, tool, args, &ask).await;
            ToolRegistry::wrap(outcome, self.tools.output_cap)
        } else {
            self.execute(name, args).await
        }
    }

    /// `mcp_manage`: the agent reads and changes the MCP servers of the settings.
    async fn mcp_manage(&self, args: &Value) -> Result<Value, String> {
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
        let saved: Vec<crate::config::McpServer> = servers.into_iter().filter(|server| server.cwd.is_empty()).collect();
        self.host.save_mcp_servers(saved).await?;
        for name in &stopped {
            crate::mcp::stop(name);
        }
        let mut done = done;
        done["note"] = json!("Enregistré. Le changement sert à partir du prochain message de l'utilisateur.");
        Ok(done)
    }

    /// `compact`: the agent itself shortens the conversation it works in.
    async fn compact(&self, session: &mut Session, args: &Value) -> Result<Value, String> {
        let focus = crate::tools::opt_str(args, "focus");
        let done = crate::context::compact_with(
            crate::context::Writer::Client(self.client),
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

    /// `ask_user`: shows a question with its answers to click, or a free one.
    async fn question(&self, session_id: &str, args: &Value) -> Result<Value, String> {
        let question = crate::tools::str_arg(args, "question")?;
        let choices: Vec<Choice> = args["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| option.as_str().map(str::trim).filter(|option| !option.is_empty()))
            .map(|option| Choice { value: option.to_string(), label: option.to_string() })
            .collect();
        if question.trim().is_empty() || !(2..=6).contains(&choices.len()) {
            return Err("ask_user demande une question et 2 à 6 options".into());
        }
        let answer = self
            .ask(
                ApprovalRequest {
                    session_id: session_id.to_string(),
                    call_id: uuid::Uuid::new_v4().to_string(),
                    name: ASK_USER.to_string(),
                    args: json!({"content": question}),
                    risk: Risk::Read,
                    summary: "Question d'Agion".to_string(),
                    reason: "Agion a besoin de ta réponse pour continuer.".to_string(),
                    always: None,
                },
                choices,
            )
            .await
            .filter(|answer| !answer.trim().is_empty());
        Ok(match answer {
            Some(answer) => json!({"answer": answer}),
            None => json!({
                "answer": null,
                "note": "L'utilisateur n'a pas répondu. Ne repose pas la question : fais le travail avec l'option la plus prudente et dis laquelle. Si toutes sont irréversibles, arrête-toi là."
            }),
        })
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
        } else if cacheable && !result.is_error {
            // An error may pass: a page that timed out, a file not written yet.
            self.seen.insert(signature, result.clone());
        }
    }

    async fn ask_user(
        &self,
        session: &Session,
        call: &ToolCall,
        args: &Value,
        assessment: &crate::tools::Assessment,
        always: Option<AllowRule>,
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
            always,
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
            reason: format!("Le serveur de le tool {name} demande ton accord."),
            always: None,
        }, choices)
        .await
    }

    async fn ask(&self, request: ApprovalRequest, choices: Vec<Choice>) -> Option<String> {
        ask(self.host, request, choices).await
    }

    /// Whether a mission runs on a service. The model of this computer answers
    /// one request at a time: its sub-agents take turns.
    fn delegates_online(&self, args: &Value) -> bool {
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
    fn settle(&mut self, session: &mut Session, call_id: &str) -> Option<Value> {
        let mission = self.missions.lock().unwrap_or_else(|e| e.into_inner()).remove(call_id)?;
        self.usage.add(mission.usage);
        session.usage.add(mission.usage);
        Some(mission.told)
    }

    /// Runs an agent on its own conversation and returns its answer. It only
    /// reads, unless `write` is set: the user then approves its actions as usual.
    /// Returns a boxed future because the loop reaches itself through here.
    fn delegate<'s>(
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
            let field = |key: &str| told.as_ref().and_then(|told| told[key].as_str()).map(str::to_string);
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

    async fn mission(&self, session_id: &str, call_id: &str, args: &Value) -> Result<Value, String> {
        let mut task = crate::tools::str_arg(args, "task")?;
        let role = self.cfg.agent.custom_agents.iter().find(|agent| args["agent"].as_str() == Some(agent.name.trim()));
        if let Some(role) = role.filter(|role| !role.prompt.trim().is_empty()) {
            task = format!("# Ton rôle\n{}\n\n# Ta mission\n{task}", role.prompt.trim());
        }
        let mode = if crate::tools::bool_or(args, "write", false) { Mode::Worker } else { Mode::SubAgent };
        let mut cfg = self.cfg.clone();
        if let Some(effort) = crate::tools::opt_str(args, "effort") {
            cfg.agent.reasoning_effort = effort;
        }
        let mut client = self.client.clone();
        if let Some(key) = crate::tools::opt_str(args, "model") {
            let choice = self.models.iter().find(|choice| choice.key == key);
            choice.ok_or_else(|| format!("modèle inconnu : {key}"))?.apply(&mut cfg);
            client = match cfg.model.active().filter(|_| cfg.model.provider == ModelProvider::Api) {
                Some(profile) => {
                    ChatClient::for_profile(profile, client.http().clone(), self.data_dir, session_id)?
                }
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
        let host = SubHost {
            parent: self.host,
            session_id: session_id.to_string(),
            call_id: call_id.to_string(),
            asks: mode == Mode::Worker,
        };
        let mut sub_session = Session::new(None);
        sub_session.messages.push(Message::user(task));
        let mut run = Run::new(
            &host,
            &client,
            &cfg,
            self.data_dir,
            self.resource_dir,
            mode,
            self.tools.mcp.clone(),
        );
        // Its changes are undone with the conversation's.
        run.tools.session = session_id.to_string();
        let usage = run.drive(&mut sub_session).await.map_err(|error| error.to_string())?;
        // The model and the effort it really ran with: those of the conversation
        // when the call names none.
        let model = cfg
            .model
            .active()
            .filter(|_| cfg.model.provider == ModelProvider::Api)
            .map(|profile| profile.model.clone())
            .or_else(|| {
                cfg.model_path
                    .as_deref()
                    .map(|path| std::path::Path::new(path).file_stem().unwrap_or_default().to_string_lossy().to_string())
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
            .filter(|meta| meta["is_error"] == false && FILE_WRITES.contains(&meta["tool"].as_str().unwrap_or_default()))
            .filter_map(|meta| meta["summary"].as_str())
            .collect();
        files.dedup();
        let mut value = json!({"answer": answer, "tool_calls": tool_calls});
        if !files.is_empty() {
            value["changes"] = json!(files);
        }
        Ok(value)
    }

    async fn finish(&self, session: &mut Session, done: Done) {
        finish(self.host, session, done).await;
    }
}

/// A hook of the end failed. The agent reads it as a message when it goes back
/// to work, which is what comes back; else the user is told.
async fn tell_hook(host: &dyn AgentHost, session: &mut Session, failure: &crate::tools::hooks::Failure, again: bool) -> bool {
    if again {
        tell_agent(host, session, &failure.message).await;
    } else {
        let session_id = session.id.clone();
        let message = format!("{} {}", failure.told, crate::tools::truncate_chars(&failure.message, 400).0);
        host.emit(AgentEvent::Warning { session_id, message });
    }
    again
}

/// Stores what Agion itself tells the agent, as a message it reads next.
async fn tell_agent(host: &dyn AgentHost, session: &mut Session, text: &str) {
    let message = Message::user(text);
    session.messages.push(message.clone());
    session.touch();
    host.emit(AgentEvent::Message { session_id: session.id.clone(), message });
    host.persist(session).await;
}

/// Stores a finished call as a message, and announces it.
async fn finish(host: &dyn AgentHost, session: &mut Session, done: Done) {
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

/// What is shown while a used up quota comes back. `end` in epoch seconds.
pub(crate) fn resumes_at(end: i64) -> String {
    let end = jiff::Timestamp::from_second(end).unwrap_or_default().to_zoned(jiff::tz::TimeZone::system());
    let day = if end.date() == jiff::Zoned::now().date() { "" } else { "le %d/%m " };
    format!("Limite d'utilisation atteinte, reprise automatique {}", end.strftime(&format!("{day}à %H:%M")))
}

/// Shows `request` to the user and waits for the answer: the value picked
/// among `choices`, empty for a plain approval, None for a refusal.
async fn ask(host: &dyn AgentHost, request: ApprovalRequest, choices: Vec<Choice>) -> Option<String> {
    host.emit(AgentEvent::ApprovalRequest {
        session_id: request.session_id.clone(),
        call_id: request.call_id.clone(),
        name: request.name.clone(),
        args: request.args.clone(),
        risk: request.risk,
        summary: request.summary.clone(),
        reason: request.reason.clone(),
        choices: choices.clone(),
        always: request.always.clone(),
    });
    let (session_id, call_id) = (request.session_id.clone(), request.call_id.clone());
    // Only here may the user write an answer of their own.
    let free = request.name == ASK_USER;
    let answer = if choices.is_empty() {
        host.approve(request).await.then(String::new)
    } else {
        // Seule une valeur proposée par le serveur compte, pour lui comme pour le journal.
        host
            .choose(request, &choices)
            .await
            .filter(|value| free || choices.iter().any(|choice| choice.value == *value))
    };
    host.emit(AgentEvent::ApprovalResolved {
        session_id,
        call_id,
        allowed: answer.is_some(),
        choice: answer.clone().filter(|value| !value.is_empty()),
    });
    answer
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
    /// What a sub-agent did, for the interface: the model only gets its answer.
    agent: Option<Value>,
}

/// A sub-agent that ended, until its result is stored.
struct Mission {
    usage: Usage,
    told: Value,
}

/// One action of a sub-agent, as the interface draws it.
fn told_step(message: &Message) -> Option<Value> {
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
            agent: None,
        }
    }
}

/// Host of a sub-agent: shares cancellation with its parent, tells what it
/// does under the call that started it and stores nothing. One that may write has its
/// questions shown in the parent's conversation; the other approves nothing.
struct SubHost<'a> {
    parent: &'a dyn AgentHost,
    session_id: String,
    call_id: String,
    asks: bool,
}

impl SubHost<'_> {
    fn for_parent(&self, mut request: ApprovalRequest) -> ApprovalRequest {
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
            AgentEvent::ApprovalRequest { call_id, name, args, risk, summary, reason, choices, always, .. } => {
                self.parent.emit(AgentEvent::ApprovalRequest {
                    session_id: self.session_id.clone(),
                    call_id,
                    name,
                    args,
                    risk,
                    summary: format!("Sous-agent : {summary}"),
                    reason,
                    choices,
                    always,
                })
            }
            AgentEvent::ApprovalResolved { call_id, allowed, choice, .. } => {
                self.parent.emit(AgentEvent::ApprovalResolved {
                    session_id: self.session_id.clone(),
                    call_id,
                    allowed,
                    choice,
                })
            }
            _ => {}
        }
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

    fn unattended(&self) -> bool {
        self.parent.unattended()
    }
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

fn should_ask(mode: ApprovalMode, risk: Risk) -> bool {
    match mode {
        ApprovalMode::AlwaysAsk => true,
        ApprovalMode::AutoAll => false,
        ApprovalMode::AutoSafe => risk.mutates(),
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
mod tests;
