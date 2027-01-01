//! The agent loop: ask the model, run the tools it calls, feed the results
//! back, until it answers.

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use futures_util::{FutureExt, StreamExt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::calls::CallLog;
use crate::config::{AllowRule, ApprovalMode, Config, ModelProvider};
use crate::events::AgentEvent;
use crate::llm::{AssistantTurn, ChatClient, ChatParams, DeltaKind, LlmError, LOOPED};
use crate::mcp::Choice;
use crate::sessions::{Message, Session, ToolCall, Usage};
use crate::tools::{ApprovalRequest, Handler, Risk, ToolContext, ToolRegistry, ToolResult};

mod answer;
mod background;
mod calls;
pub mod claude_code;
mod coverage;
mod delegate;
mod goal;
mod limits;
pub(crate) use limits::is_passed;
mod models;
pub(crate) use models::forget as forget_models;
mod on_demand;
pub(crate) mod plan;
mod prompt;
pub mod proofs;
mod questions;
pub mod reviewer;
use answer::*;
use calls::*;
use delegate::*;
use questions::*;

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
/// Times in a row the model is asked again after it went round in circles.
const MAX_LOOPS: u32 = 2;
const SUBAGENT_STEPS: u32 = 60;
/// Below this window a second context costs more than it saves.
const SUBAGENT_MIN_WINDOW: usize = 32_000;
/// Times a command or a change runs with the same result, nothing new in between,
/// before it is refused.
const MAX_REPEATS: u32 = 2;
/// Steps in a row made only of repeated calls before the model is made to
/// answer: it is warned at each one, and may still do something else.
const MAX_REPEATED_STEPS: u32 = 4;
/// Steps that may end on the same error, whatever the arguments.
const MAX_SAME_ERRORS: u32 = 4;
/// Times the same change to a file may succeed in a run: past that, the model
/// goes back and forth. Commands are left out: tests run again and again.
const MAX_SAME_WRITES: u32 = 4;
/// Tools whose answer changes on its own: never served from the cache.
const LIVE: [&str; 11] = [
    crate::peers::SEE,
    crate::peers::TELL,
    "command_status",
    "computer",
    "browser_session",
    "http_request",
    "screenshot",
    "clipboard",
    "ask_user",
    "compact",
    "mcp_manage",
];
/// Read-only calls of one answer run at the same time, at most.
const PARALLEL: usize = 6;
/// Sub-agents that work at the same time, at most: each mostly waits for its model.
const AGENTS: usize = 20;
const FILE_WRITES: [&str; 4] = ["edit_file", "write_file", "apply_patch", "move_path"];
/// Sent with the request once the tools are over. They stay in the request:
/// taking them out makes the server read the whole prompt again, and some
/// models then write their call as text.
const ANSWER_NOW: &str = "(Agion) Dernière étape : n'appelle plus d'outil, aucun appel ne sera exécuté. \
     Réponds maintenant en texte avec ce que tu as déjà obtenu : reprends chaque point de la demande, \
     avec ce que tu as établi et sa preuve (fichier, valeur, extrait de sortie). Sois bref sur ce qui reste : \
     une ligne, seulement si tu n'as pas pu finir, et ne présente pas comme fait ce qui n'a pas été exécuté.";
/// Said from the first step made only of repeated calls. The tools stay until
/// MAX_REPEATED_STEPS: a model that finds another way must be able to take it.
const GOING_ROUND: &str = "(Agion) Tu tournes en rond : ta dernière étape n'a rien appris de nouveau. \
     Ne relance pas cet appel. S'il reste un travail demandé (écrire, déplacer, lancer), fais-le maintenant \
     avec ce que tu sais. Sinon prends une autre piste (autre fichier, autre commande, autre outil), \
     ou réponds à chaque point de la demande avec ce que tu as déjà établi.";
/// Kept in the history in place of a call written as text: left as is, the
/// model would later take it for work done.
const CALL_NOT_RUN: &str = "(Appel d'outil écrit en texte : il n'a pas été exécuté.)";
const EMPTY_ANSWER: &str =
    "(Agion) Ta dernière réponse est arrivée vide. Réponds maintenant à l'utilisateur, en texte.";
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
    /// A limit of the settings was already reached: nothing more is asked.
    #[error("{0}")]
    Limit(String),
    /// The code of Agion failed during the run. What was done before is saved.
    #[error("Erreur interne d'Agion. Clique sur Relancer pour reprendre où le travail s'est arrêté. Le détail est dans le journal des erreurs : Réglages, « Stockage ».")]
    Broken,
    #[error("{0}")]
    Llm(#[from] LlmError),
}

/// What the loop needs from its surroundings: the desktop app, the eval
/// runner and the tests each provide one.
#[async_trait]
pub trait AgentHost: Send + Sync {
    fn emit(&self, event: AgentEvent);
    /// Something to tell the user even when they look elsewhere.
    fn alert(&self, session_id: &str, message: String) {
        self.emit(AgentEvent::Warning {
            session_id: session_id.into(),
            message,
        });
    }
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
    /// The skills switched on now: the user may add one during the run.
    async fn skills(&self) -> Vec<String> {
        Vec::new()
    }
    /// Whether the last request for approval was left without an answer, which
    /// is not a refusal.
    fn unanswered(&self) -> bool {
        false
    }
    /// How long a request waits for its answer. None: until it comes.
    fn patience(&self) -> Option<std::time::Duration> {
        None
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
    /// Runs a tool of `crate::peers`, for the other conversations of the project.
    async fn peers(&self, _name: &str, _args: &Value) -> Result<Value, String> {
        Err("les autres conversations ne sont pas accessibles ici".into())
    }
    /// The MCP servers of the settings, those of the plugins included.
    async fn mcp_servers(&self) -> Result<Vec<crate::config::McpServer>, String> {
        Err("les réglages MCP ne sont pas accessibles ici".into())
    }
    /// Saves the MCP servers of the settings. Those of the plugins are not
    /// among them: they come back from their plugin.
    async fn save_mcp_servers(
        &self,
        _servers: Vec<crate::config::McpServer>,
    ) -> Result<(), String> {
        Err("les réglages MCP ne sont pas accessibles ici".into())
    }
}

/// The host of a work the user does not see: it says nothing and allows nothing.
pub(crate) struct Nobody;

#[async_trait]
impl AgentHost for Nobody {
    fn emit(&self, _event: AgentEvent) {}

    async fn approve(&self, _request: ApprovalRequest) -> bool {
        false
    }

    fn is_cancelled(&self) -> bool {
        false
    }

    fn cancel_token(&self) -> &AtomicBool {
        static NEVER: AtomicBool = AtomicBool::new(false);
        &NEVER
    }

    async fn persist(&self, _session: &Session) {}
}

/// What the user wrote during the run, with the text of a skill they switched
/// on since it started.
async fn heard(host: &dyn AgentHost, cfg: &Config, data_dir: &Path) -> Vec<Message> {
    let mut messages = host.take_messages();
    if messages
        .iter()
        .any(|message| message.content.as_deref().unwrap_or("").contains('/'))
    {
        let now = host.skills().await;
        for message in &mut messages {
            crate::skills::keep_called(message, data_dir, &cfg.agent.enabled_skills, &now);
            // Those of the run win, as when it reads the message.
            crate::skills::note_call(message, data_dir, &now);
            crate::skills::note_call(message, data_dir, &cfg.agent.enabled_skills);
        }
    }
    messages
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
    run.tools.recall(session);
    let current = cfg
        .model
        .active()
        .filter(|_| cfg.model.provider == ModelProvider::Api);
    let current = current.map_or("le modèle local", |profile| &profile.model);
    // In what is checked, then in what is sent.
    models::describe(
        &mut run.definitions,
        &models,
        current_allowed.then_some(current),
    );
    models::describe_agents(&mut run.definitions, &alone.agent.custom_agents);
    run.sent = on_demand::sent(&run.definitions);
    run.models = models;
    run.background = Some(background);
    background::alongside(run.drive(session), started)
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
    /// Every tool the model may use.
    definitions: Vec<Value>,
    /// What each request carries: the rare ones are a line in `use_tool`.
    sent: Vec<Value>,
    /// Models a sub-agent may run on; empty when there is no choice.
    models: Vec<models::Choice>,
    /// Another model can take over at once: a used up quota is not waited for.
    spare: bool,
    system: String,
    /// Tokens available for the prompt once the answer is reserved.
    budget: usize,
    max_tokens: u32,
    /// Results of read-only calls since the last change on disk, as long as
    /// the model still has them in its context.
    seen: HashMap<String, ToolResult>,
    /// Messages left out of the last request.
    dropped: usize,
    /// How many times each command or change ran since something new came out.
    mutations: HashMap<String, u32>,
    /// Digest of what each command last gave, without its duration.
    outputs: HashMap<String, [u8; 32]>,
    /// Steps in a row made only of repeated calls.
    repeats: u32,
    /// Answers in a row cut because they went round in circles.
    loops: u32,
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
        let budget = window
            .saturating_sub(max_tokens as usize + 512)
            .min(cfg.context_room())
            .max(1024);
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
            spare: false,
            system,
            budget,
            max_tokens,
            seen: HashMap::new(),
            dropped: 0,
            mutations: HashMap::new(),
            outputs: HashMap::new(),
            repeats: 0,
            loops: 0,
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
        let missions = self
            .background
            .as_ref()
            .map(|background| background.take_ended())
            .unwrap_or_default();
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
        self.background
            .as_ref()
            .map_or(0, |background| background.pending())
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
                self.host.emit(AgentEvent::Activity {
                    session_id: session.id.clone(),
                    text: if missions > 0 {
                        "Attend ses subagents"
                    } else {
                        "Attend la fin d'une commande"
                    }
                    .into(),
                });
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
        let limits = limits::Watch::new(
            self.host,
            self.cfg,
            self.data_dir,
            session,
            &self.tools.session,
            !matches!(self.mode, Mode::Normal | Mode::Plan),
        );
        let mut limited = false;
        let mut last_answer: Option<String> = None;
        let mut steps = 0;
        let mut relaunched = false;
        let mut stop = "answer";
        let mut end_hooks = crate::tools::hooks::AtEnd::new(
            reviewer::Reviewer::new(self.cfg, session).filter(|_| self.mode == Mode::Normal),
        );
        // Sent back once for a check its answer claims and the journal does not show.
        let mut doubted = false;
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
            let over = limits.check(session, self.usage);
            if let Some(over) = &over {
                if step == 1 {
                    return Err(AgentError::Limit(over.refusal()));
                }
                if !std::mem::replace(&mut limited, true) {
                    self.host.alert(&self.tools.session, over.ending());
                }
            }
            // The last step is kept for the answer.
            if step == max_steps || over.is_some() {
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
            let looped = turn.finish_reason.as_deref() == Some(LOOPED);
            let truncated = looped || turn.finish_reason.as_deref() == Some("length");
            let AssistantTurn {
                mut content,
                reasoning,
                mut tool_calls,
                finish_reason,
                ..
            } = turn;
            let text_call = tool_calls.is_empty()
                && is_text_call(
                    content.as_deref(),
                    finish_reason.as_deref(),
                    &self.definitions,
                );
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
                self.store_turn(session, content, reasoning, tool_calls.clone())
                    .await;
                for call in tool_calls {
                    let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
                    let done = Done::rejected(
                        &call,
                        args,
                        "Appel refusé",
                        "les outils sont terminés pour ce message : réponds en texte".into(),
                    );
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
                    self.nudge = Some(if self.answer_only {
                        ANSWER_NOW.into()
                    } else {
                        text_call_nudge()
                    });
                    continue;
                }
                // Cut sooner than the limit, so tried once more than below.
                if looped && self.loops < MAX_LOOPS && step < max_steps {
                    self.loops += 1;
                    self.nudge = Some(LOOPING.into());
                    continue;
                }
                // Cut while thinking: a long plan in the reasoning ate the answer.
                // Ask once more, to act a step at a time.
                if truncated && !looped && !has_answer && !relaunched && step < max_steps {
                    relaunched = true;
                    self.nudge = Some(cut_in_reasoning_nudge(self.max_tokens));
                    continue;
                }
                // Nothing at all: the user would only see silence.
                if !has_answer && !looped && !relaunched && !ignored_calls && step < max_steps {
                    relaunched = true;
                    self.nudge = Some(EMPTY_ANSWER.into());
                    continue;
                }
                // Sub-agents still at work are always waited for: they stop with the run.
                if step < max_steps
                    && (!self.answer_only || self.missions_left() > 0)
                    && self.wait_for_commands(session).await?
                {
                    last_answer = None;
                    continue;
                }
                // The sub-agents leave it to the run that started them.
                if self.mode == Mode::Normal {
                    let can_go_on = step < max_steps && !self.answer_only;
                    let next = if can_go_on {
                        pursuit.next(self.host, session).await
                    } else {
                        goal::Next::End { reached: false }
                    };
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
                    let gap = if self.cfg.agent.check_claims {
                        proofs::attach(self.host, session, self.data_dir, &self.tools.workspace)
                            .await
                    } else {
                        None
                    };
                    // One return at most, with both remarks in it.
                    let gap = if can_go_on && !doubted {
                        let missing = self.missing(session, step).await?;
                        let both: Vec<String> = [gap, missing].into_iter().flatten().collect();
                        (!both.is_empty()).then(|| both.join("\n\n"))
                    } else {
                        None
                    };
                    if let Some(gap) = gap {
                        doubted = true;
                        tell_agent(self.host, session, &gap).await;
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
                    _ if looped => LOOPED,
                    _ if truncated => "length",
                    _ if step == max_steps => "step_limit",
                    _ if limited => "limit",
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
            self.loops = 0;
            if self.repeats > 0 {
                self.nudge = Some(GOING_ROUND.into());
            }
            // The plan the user sees: a plan left untouched for several steps
            // would stay on its first line until the end of the run.
            if self.mode == Mode::Normal && self.nudge.is_none() {
                self.nudge = plan::nudge(&session.messages);
            }
        }

        if self.missions_left() > 0 {
            self.host.emit(AgentEvent::Warning {
                session_id: session.id.clone(),
                message:
                    "Des subagents travaillaient encore à la dernière étape : ils sont arrêtés."
                        .into(),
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

    /// What the answer leaves out of a long piece of work, asked apart from the
    /// conversation. Not of a local model: it would lose its prompt cache for it.
    async fn missing(&self, session: &Session, step: u32) -> Result<Option<String>, AgentError> {
        if !self.cfg.agent.check_claims || step <= coverage::MIN_STEPS || self.client.is_local() {
            return Ok(None);
        }
        tokio::select! {
            missing = coverage::gap(self.client, session, self.chat_params(false)) => Ok(missing),
            _ = crate::llm::cancelled(self.host.cancel_token()) => Err(AgentError::Cancelled),
        }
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
        let Some(failure) = failure else {
            return Ok(false);
        };
        Ok(tell_hook(self.host, session, &failure, failure.again && can_go_on).await)
    }

    /// Ties the date, the folder and the memory to the message they were true
    /// for. Only when they changed: the conversation already holds the rest. The
    /// files of the folder come once, with the first message sent from it.
    fn attach_context(&self, session: &mut Session) {
        let Some(last) = session
            .messages
            .iter()
            .rposition(|message| message.role == "user")
        else {
            return;
        };
        let now = prompt::run_context(
            self.cfg,
            &self.definitions,
            self.data_dir,
            plan::pending(session).as_deref(),
        );
        let known = session.messages[..last]
            .iter()
            .rev()
            .find_map(Message::context);
        if known.map(prompt::without_files) == Some(now.as_str()) {
            session.messages[last].set_context(None);
            return;
        }
        // The same message sent again: what the server has in cache still holds.
        if session.messages[last].context().map(prompt::without_files) == Some(now.as_str()) {
            return;
        }
        let folder = |context: &str| {
            context
                .lines()
                .find(|line| line.starts_with("- Espace de travail"))
                .map(str::to_string)
        };
        let listed = known.is_some_and(|known| folder(known) == folder(&now));
        let files = if listed {
            String::new()
        } else {
            prompt::workspace_files(self.cfg, &self.definitions)
        };
        session.messages[last].set_context(Some(&(now + &files)));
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
        let messages = heard(self.host, self.cfg, self.data_dir).await;
        if messages.is_empty() {
            return false;
        }
        for message in messages {
            self.tools
                .ledger()
                .hear(message.content.as_deref().unwrap_or_default());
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
            Some(t) => (
                t.predicted_n,
                Duration::from_secs_f64(t.predicted_ms / 1000.0),
            ),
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
                (
                    usage.prompt_tokens.saturating_sub(usage.cached_tokens),
                    waiting,
                )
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
            let place = if has_answer {
                ""
            } else {
                " pendant le thinking, même après une relance"
            };
            format!(
                "La réponse a été coupée à la limite de {} tokens{place}. Augmente « Longueur d'une réponse » {settings}, ou baisse l'effort, puis envoie « continue ».",
                self.max_tokens
            )
        } else if stop == LOOPED {
            "Le model tournait en rond dans sa réponse, même après deux relances : je l'ai arrêté. Baisse l'effort ou change de model, puis envoie « continue ».".into()
        } else if no_answer {
            if stop == "step_limit" {
                format!(
                    "Limite de {max_steps} étapes atteinte. Le travail fait est conservé : envoie « continue » pour reprendre, ou augmente « Étapes par message » {settings}."
                )
            } else if stop == "empty" {
                "Le model n'a rien répondu, même après une relance. Envoie ton message de nouveau."
                    .into()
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
}

/// A hook of the end failed. The agent reads it as a message when it goes back
/// to work, which is what comes back; else the user is told.
async fn tell_hook(
    host: &dyn AgentHost,
    session: &mut Session,
    failure: &crate::tools::hooks::Failure,
    again: bool,
) -> bool {
    if again {
        tell_agent(host, session, &failure.message).await;
    } else {
        let session_id = session.id.clone();
        let message = format!(
            "{} {}",
            failure.told,
            crate::tools::truncate_chars(&failure.message, 400).0
        );
        host.emit(AgentEvent::Warning {
            session_id,
            message,
        });
    }
    again
}

/// Stores what Agion itself tells the agent, as a message it reads next.
async fn tell_agent(host: &dyn AgentHost, session: &mut Session, text: &str) {
    let message = Message::user(text);
    session.messages.push(message.clone());
    session.touch();
    host.emit(AgentEvent::Message {
        session_id: session.id.clone(),
        message,
    });
    host.persist(session).await;
}

/// What is shown while a used up quota comes back. `end` in epoch seconds.
pub(crate) fn resumes_at(end: i64) -> String {
    format!(
        "Limite d'utilisation atteinte, reprise automatique {}",
        moment(end)
    )
}

/// « à 14:05 », with the day when it is not today. `end` in epoch seconds.
fn moment(end: i64) -> String {
    let end = jiff::Timestamp::from_second(end)
        .unwrap_or_default()
        .to_zoned(jiff::tz::TimeZone::system());
    let day = if end.date() == jiff::Zoned::now().date() {
        ""
    } else {
        "le %d/%m "
    };
    end.strftime(&format!("{day}à %H:%M")).to_string()
}

#[cfg(test)]
mod tests;
