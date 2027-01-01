use serde::Serialize;
use serde_json::Value;

use crate::sessions::{Message, SessionModel, Usage};
use crate::tools::Risk;

/// Events sent to the webview over `agion://agent`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentEvent {
    /// A run begins on this history (shorter than before after a retry).
    RunStarted {
        session_id: String,
        messages: Vec<Message>,
        /// The model it runs on, kept by the conversation from its first message.
        choice: Option<SessionModel>,
    },
    Step {
        session_id: String,
        step: u32,
        max_steps: u32,
    },
    Delta {
        session_id: String,
        kind: String,
        text: String,
    },
    Message {
        session_id: String,
        message: Message,
    },
    ToolStarted {
        session_id: String,
        call_id: String,
        name: String,
        args: Value,
        risk: Risk,
        summary: String,
        needs_approval: bool,
    },
    ApprovalRequest {
        session_id: String,
        call_id: String,
        name: String,
        args: Value,
        risk: Risk,
        summary: String,
        reason: String,
        /// Answers an MCP server offers, shown as buttons; empty: allow or refuse.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        choices: Vec<crate::mcp::Choice>,
        /// What « Toujours autoriser » would cover; None when it is not offered.
        #[serde(skip_serializing_if = "Option::is_none")]
        always: Option<crate::config::AllowRule>,
        /// How long the run waits for the answer; None: until it comes.
        #[serde(skip_serializing_if = "Option::is_none")]
        patience_ms: Option<u64>,
    },
    ApprovalResolved {
        session_id: String,
        call_id: String,
        allowed: bool,
        /// Valeur choisie parmi celles d'un serveur (DENY_ONCE refuse, même avec allowed à true).
        #[serde(skip_serializing_if = "Option::is_none")]
        choice: Option<String>,
    },
    ToolFinished {
        session_id: String,
        call_id: String,
        name: String,
        ok: bool,
        duration_ms: u64,
        output: String,
        summary: String,
    },
    Context {
        session_id: String,
        tokens: usize,
        budget: usize,
    },
    ContextCompacted {
        session_id: String,
        summarized_messages: usize,
        tokens: usize,
        budget: usize,
    },
    ContextTrimmed {
        session_id: String,
        dropped: usize,
    },
    /// The answer being written broke off and starts again: forget what was shown.
    Restarted {
        session_id: String,
    },
    /// One-line progress note shown while the run is busy.
    Activity {
        session_id: String,
        text: String,
    },
    /// Something a sub-agent does. `call_id` is the call that started it.
    SubAgent {
        session_id: String,
        call_id: String,
        event: Box<AgentEvent>,
    },
    /// A sub-agent is over, told before its result joins the conversation: the
    /// ones started with it may still be working.
    SubAgentEnded {
        session_id: String,
        call_id: String,
        ok: bool,
        /// Its conclusion, or why it failed.
        answer: String,
        /// The model it ran on, and its effort.
        model: Option<String>,
        effort: Option<String>,
        /// What it added to the conversation: prompt, completion, cache.
        usage: Option<Value>,
    },
    RunFinished {
        session_id: String,
        usage: Usage,
        steps: u32,
        /// Output tokens per second while the model was writing. None when
        /// the service sends no usage.
        tokens_per_second: Option<f64>,
        /// Prompt tokens read per second, cache excluded.
        prefill_tokens_per_second: Option<f64>,
        /// Why the run ended: answer | length | step_limit | limit | loop | text_call | empty.
        stop: &'static str,
        /// The prefill rate was measured from the first token's wait, network
        /// included, because the service sends no timings.
        prefill_estimated: bool,
    },
    Error {
        session_id: String,
        message: String,
        /// The user stopped the run: not a failure to report.
        cancelled: bool,
    },
    /// The goal of the conversation changed during the run; None once reached.
    Goal {
        session_id: String,
        goal: Option<String>,
    },
    /// The conversation was read again during a pause, to stay in the cache.
    Warmed {
        session_id: String,
        warmed_at: i64,
    },
    /// A problem worth showing that does not end the run (a failed save).
    Warning {
        session_id: String,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct ServerStatus {
    /// stopped | starting | running | error
    pub state: String,
    pub port: u16,
    pub model: Option<String>,
    pub pid: Option<u32>,
    pub error: Option<String>,
    pub started_at: Option<i64>,
    pub ctx: u32,
    pub binary: Option<String>,
    pub log_path: Option<String>,
    /// Stopped after a while without use: the next message starts it again.
    pub unloaded: bool,
}

impl Default for ServerStatus {
    fn default() -> Self {
        Self {
            state: "stopped".into(),
            port: 0,
            model: None,
            pid: None,
            error: None,
            started_at: None,
            ctx: 0,
            binary: None,
            log_path: None,
            unloaded: false,
        }
    }
}
