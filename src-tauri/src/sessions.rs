use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

use crate::config::{Config, ModelProvider, LOCAL_CONNECTION};

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
    /// Prompt tokens the service read from its cache instead of processing.
    pub cached_tokens: u64,
    /// Prompt tokens it wrote to its cache, when it bills them apart.
    pub cache_write_tokens: u64,
}

impl Usage {
    pub fn add(&mut self, other: Usage) {
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.total_tokens += other.total_tokens;
        self.cached_tokens += other.cached_tokens;
        self.cache_write_tokens += other.cache_write_tokens;
    }
}

fn tool_call_type() -> String {
    "function".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunctionCall {
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    #[serde(rename = "type", default = "tool_call_type")]
    pub kind: String,
    pub function: FunctionCall,
}

impl ToolCall {
    pub fn new(id: String, name: String, arguments: String) -> Self {
        Self {
            id,
            kind: "function".into(),
            function: FunctionCall { name, arguments },
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    /// system | user | assistant | tool
    pub role: String,
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_calls: Option<Vec<ToolCall>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default)]
    pub created_at: i64,
    /// UI metadata (tool risk, duration, error flag...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meta: Option<Value>,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            role: "user".into(),
            content: Some(content.into()),
            reasoning_content: None,
            tool_calls: None,
            tool_call_id: None,
            name: None,
            created_at: now_ms(),
            meta: None,
        }
    }

    pub fn assistant(
        content: Option<String>,
        reasoning_content: Option<String>,
        tool_calls: Vec<ToolCall>,
    ) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            role: "assistant".into(),
            content,
            reasoning_content,
            tool_calls: if tool_calls.is_empty() {
                None
            } else {
                Some(tool_calls)
            },
            tool_call_id: None,
            name: None,
            created_at: now_ms(),
            meta: None,
        }
    }

    pub fn tool(call_id: String, name: String, content: String) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            role: "tool".into(),
            content: Some(content),
            reasoning_content: None,
            tool_calls: None,
            tool_call_id: Some(call_id),
            name: Some(name),
            created_at: now_ms(),
            meta: None,
        }
    }

    pub fn with_meta(mut self, meta: Value) -> Self {
        self.meta = Some(meta);
        self
    }

    /// The meta of a message being sent: its joined files, and those it names with `@`.
    pub fn join(&mut self, attachments: &[crate::attachments::Attachment], guard: &crate::security::PathGuard) {
        let mut meta = json!({});
        if !attachments.is_empty() {
            meta["attachments"] = json!(attachments);
        }
        if let Some(files) = crate::mentions::expand(self.content.as_deref().unwrap_or_default(), guard) {
            meta["mentions"] = json!(files);
        }
        self.meta = Some(meta).filter(|meta| meta != &json!({}));
    }

    /// Files the user joined to this message, kept in its meta.
    pub fn attachments(&self) -> Vec<crate::attachments::Attachment> {
        if self.role != "user" {
            return Vec::new();
        }
        self.meta
            .as_ref()
            .and_then(|meta| meta.get("attachments"))
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default()
    }

    /// What changes between messages (date, folder, memory), as it was when this
    /// one was sent. Kept out of the system prompt, so the server's cache holds.
    pub fn context(&self) -> Option<&str> {
        self.meta.as_ref()?.get("context")?.as_str()
    }

    pub fn set_context(&mut self, context: Option<&str>) {
        let meta = self.meta.get_or_insert_with(|| json!({}));
        if let Some(fields) = meta.as_object_mut() {
            match context {
                Some(text) => fields.insert("context".into(), json!(text)),
                None => fields.remove("context"),
            };
            if fields.is_empty() {
                self.meta = None;
            }
        }
    }

    /// Converts to the OpenAI-compatible wire format used by llama-server.
    pub fn to_api(&self, preserve_reasoning: bool) -> Value {
        let mut content = self.content.clone().unwrap_or_default();
        if let (true, Some(name)) = (self.role == "tool", &self.name) {
            content = crate::tools::lean::for_model(name, &content);
        }
        // The files stay out of the stored text, shown as chips; the model gets their paths.
        let attachments = self.attachments();
        if !attachments.is_empty() {
            content.push_str(&crate::attachments::prompt_lines(&attachments));
        }
        if let Some(files) = self.meta.as_ref().and_then(|meta| meta["mentions"].as_str()) {
            content.push_str(files);
        }
        if let Some(context) = self.context() {
            content = format!("{context}\n\n# Message de l'utilisateur\n{content}");
        }
        let mut value = json!({
            "role": self.role,
            "content": content,
        });
        if preserve_reasoning {
            let reasoning = self.reasoning_content.clone().unwrap_or_default();
            // Some services refuse the whole request when a past answer carries
            // no reasoning, even when there was none: an interrupted answer.
            if !reasoning.is_empty() || self.role == "assistant" {
                value["reasoning_content"] = Value::String(reasoning);
            }
        }
        if let Some(calls) = &self.tool_calls {
            if !calls.is_empty() {
                let calls: Vec<ToolCall> = calls.iter().map(sendable_call).collect();
                value["tool_calls"] = serde_json::to_value(calls).unwrap_or(Value::Null);
            }
        }
        if let Some(call_id) = &self.tool_call_id {
            value["tool_call_id"] = Value::String(call_id.clone());
        }
        if let Some(name) = &self.name {
            value["name"] = Value::String(name.clone());
        }
        value
    }
}

/// The copy Claude Code keeps of a conversation it holds.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaudeSession {
    pub id: String,
    /// Messages it knows: those after come from another model.
    pub seen: usize,
    /// Folder it was started in.
    pub folder: String,
    /// How much its last request held.
    #[serde(default)]
    pub tokens: usize,
}

/// The model a conversation runs on, and its effort. Kept with it: what is
/// picked in another conversation, or in the settings, does not reach it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionModel {
    /// Id of its connection, or LOCAL_CONNECTION.
    pub profile: String,
    /// Its name there; the path of the file for a local one.
    pub model: String,
    pub context_window: u32,
    pub text_only: bool,
    pub messages_api: bool,
    pub effort: String,
}

impl SessionModel {
    /// The model and the effort of the settings.
    pub fn of(cfg: &Config) -> Self {
        let effort = cfg.agent.reasoning_effort.clone();
        match cfg.model.active().filter(|_| cfg.model.provider == ModelProvider::Api) {
            Some(profile) => Self {
                profile: profile.id.clone(),
                model: profile.model.clone(),
                context_window: profile.context_window,
                text_only: profile.text_only,
                messages_api: profile.messages_api,
                effort,
            },
            None => Self {
                profile: LOCAL_CONNECTION.into(),
                model: cfg.model_path.clone().unwrap_or_default(),
                effort,
                ..Self::default()
            },
        }
    }

    pub fn is_local(&self) -> bool {
        self.profile == LOCAL_CONNECTION
    }

    /// Puts this model in the settings of a run. Never another one instead: a
    /// connection since removed, or a local file no longer loaded, is an error.
    pub fn apply(&self, cfg: &mut Config) -> Result<(), String> {
        cfg.agent.reasoning_effort = self.effort.clone();
        if self.is_local() {
            if cfg.model_path.as_deref() != Some(self.model.as_str()) {
                let name = Path::new(&self.model).file_stem().unwrap_or_default().to_string_lossy();
                return Err(format!(
                    "Cette conversation utilise le model local « {name} », qui n'est plus chargé. Choisis-le de nouveau, ou un autre, sous la zone de saisie."
                ));
            }
            cfg.model.provider = ModelProvider::Local;
            return Ok(());
        }
        let Some(profile) = cfg.model.profiles.iter_mut().find(|profile| profile.id == self.profile) else {
            return Err("La connexion de cette conversation n'existe plus. Choisis un autre model sous la zone de saisie.".into());
        };
        // Still the one set there: the settings of the connection hold.
        if profile.model != self.model {
            let set = profile.models.iter().flatten().find(|set| set.name == self.model);
            let window = set.map_or(self.context_window, |set| set.context_window);
            if window > 0 {
                profile.context_window = window;
            }
            profile.model = self.model.clone();
            profile.text_only = self.text_only;
            profile.messages_api = self.messages_api;
        }
        cfg.model.provider = ModelProvider::Api;
        cfg.model.active_profile = self.profile.clone();
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub usage: Usage,
    /// Compact summary of messages before `summary_through`.
    #[serde(default)]
    pub compacted_summary: Option<String>,
    /// Number of messages represented by `compacted_summary`.
    #[serde(default)]
    pub summary_through: usize,
    /// The long tool results before this message go shortened to the model: see
    /// `context::shorten`.
    #[serde(default)]
    pub shortened_through: usize,
    /// Real prompt tokens for one estimated, learned from the last answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token_ratio: Option<f64>,
    /// Answer being written, saved now and then. Left over only when the app
    /// closed before the end: it becomes a message at the next start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<String>,
    /// Folder the agent works in for this conversation. None uses the
    /// workspace of the settings.
    #[serde(default)]
    pub workspace: Option<String>,
    /// Its own git copy of the project, where `workspace` then points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<Worktree>,
    /// A free talk: no project, the agent starts from the user's own folder.
    #[serde(default)]
    pub chat: bool,
    /// Name of the collection the conversation is filed under.
    #[serde(default)]
    pub collection: Option<String>,
    /// Kept at the top of the list, whatever its date.
    #[serde(default)]
    pub pinned: bool,
    /// Colour of its row in the list, "#rrggbb".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude: Option<ClaudeSession>,
    /// Its own model. None, until the first message, follows the settings.
    #[serde(default)]
    pub choice: Option<SessionModel>,
    /// What the conversation aims at, set with `/goal`. Given to the model at
    /// every step, and shown above the box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
}

/// A git copy of a project made for one conversation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Worktree {
    pub repo: String,
    pub path: String,
    pub branch: String,
    /// `workspace` of the conversation before.
    pub origin: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub message_count: usize,
    pub preview: String,
    /// Start of the last answer, and the last picture of its work (a page, a
    /// document, a chart), for the home screen.
    pub result: String,
    pub image: Option<String>,
    pub workspace: Option<String>,
    pub chat: bool,
    pub collection: Option<String>,
    pub pinned: bool,
    pub color: Option<String>,
    pub choice: Option<SessionModel>,
}

impl Session {
    pub fn new(model: Option<String>) -> Self {
        let now = now_ms();
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Nouvelle conversation".into(),
            created_at: now,
            updated_at: now,
            model,
            messages: Vec::new(),
            usage: Usage::default(),
            compacted_summary: None,
            summary_through: 0,
            shortened_through: 0,
            token_ratio: None,
            draft: None,
            workspace: None,
            worktree: None,
            chat: false,
            collection: None,
            pinned: false,
            color: None,
            claude: None,
            choice: None,
            goal: None,
        }
    }

    /// Keeps the model of the settings from now on, unless it has its own.
    pub fn settle_model(&mut self, cfg: &Config) {
        self.choice.get_or_insert_with(|| SessionModel::of(cfg));
    }

    /// Opened but never used: neither listed nor written to disk.
    pub fn is_blank(&self) -> bool {
        self.messages.is_empty()
            && self.title == "Nouvelle conversation"
            && !self.pinned
            && self.color.is_none()
            && self.goal.is_none()
    }

    pub fn summary(&self) -> SessionSummary {
        let preview = self
            .messages
            .iter()
            .find(|m| m.role == "user")
            .and_then(|m| m.content.clone())
            .map(|c| c.replace('\n', " "))
            .unwrap_or_default();
        let (preview, _) = crate::tools::truncate_chars(preview.trim(), 90);
        SessionSummary {
            id: self.id.clone(),
            title: self.title.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            message_count: self.messages.len(),
            preview,
            result: self.last_answer(),
            image: self.last_picture(),
            // Its project, whatever copy of it the conversation works in.
            workspace: self.worktree.as_ref().map_or_else(|| self.workspace.clone(), |tree| tree.origin.clone()),
            chat: self.chat,
            collection: self.collection.clone(),
            pinned: self.pinned,
            color: self.color.clone(),
            choice: self.choice.clone(),
        }
    }

    /// Start of the last answer, without the marks of its Markdown.
    fn last_answer(&self) -> String {
        let answer = self
            .messages
            .iter()
            .rev()
            .filter(|message| message.role == "assistant")
            .find_map(|message| message.content.as_deref().filter(|text| !text.trim().is_empty()))
            .unwrap_or_default();
        // Enough to fill what is shown once the marks are gone.
        let start: String = answer.chars().take(600).filter(|c| !matches!(c, '*' | '#' | '`' | '|')).collect();
        let words = start.split_whitespace().collect::<Vec<_>>().join(" ");
        crate::tools::truncate_chars(&words, 180).0
    }

    /// Last picture the work gave. The images the model only looked at are not results.
    fn last_picture(&self) -> Option<String> {
        self.messages
            .iter()
            .rev()
            .filter(|message| message.role == "tool" && !message.name.as_deref().is_some_and(crate::tools::image::shows))
            .filter_map(|message| message.content.as_deref())
            .filter(|content| content.contains("\"previews\""))
            .find_map(|content| {
                let output: Value = serde_json::from_str(content).ok()?;
                output["result"]["previews"][0]["path"].as_str().map(str::to_string)
            })
    }

    pub fn touch(&mut self) {
        self.updated_at = now_ms();
    }

    /// First passage of the user's or the assistant's words that contains
    /// `needle` (already lower case), with some text around it.
    pub fn find_text(&self, needle: &str) -> Option<String> {
        const AROUND: usize = 40;
        self.messages
            .iter()
            .filter(|message| message.role == "user" || message.role == "assistant")
            .filter_map(|message| message.content.as_deref())
            .find_map(|text| {
                let offset = text.to_lowercase().find(needle)?;
                let start = crate::memory::char_index_of_lower(text, offset);
                let length = needle.chars().count();
                let snippet: String = text
                    .chars()
                    .skip(start.saturating_sub(AROUND))
                    .take(length + 2 * AROUND)
                    .collect();
                let snippet = snippet.split_whitespace().collect::<Vec<_>>().join(" ");
                let more = start + length + AROUND < text.chars().count();
                Some(format!(
                    "{}{snippet}{}",
                    if start > AROUND { "…" } else { "" },
                    if more { "…" } else { "" }
                ))
            })
    }

    /// Sets a title from the first user message, if still untouched.
    pub fn maybe_set_title(&mut self, text: &str) {
        if self.title != "Nouvelle conversation" {
            return;
        }
        let cleaned = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if cleaned.is_empty() {
            return;
        }
        self.title = if cleaned.chars().count() > 70 {
            let mut title: String = cleaned.chars().take(69).collect();
            title.push('…');
            title
        } else {
            cleaned
        };
    }
}

pub fn build_request_messages(
    system_prompt: &str,
    history: &[Message],
    preserve_reasoning: bool,
) -> Vec<Value> {
    let mut out = Vec::with_capacity(history.len() + 1);
    out.push(json!({"role": "system", "content": system_prompt}));
    // Calls still waiting for their result. A session saved mid-turn (an
    // older version stopped there) would otherwise be refused by the API.
    let mut unanswered: Vec<&ToolCall> = Vec::new();
    for message in history {
        let mut sent = message.to_api(preserve_reasoning);
        if message.role == "tool" {
            // The name its call had: a rare tool is called through use_tool.
            if let Some(call) = unanswered.iter().find(|call| Some(&call.id) == message.tool_call_id.as_ref()) {
                sent["name"] = json!(call.function.name);
            }
            unanswered.retain(|call| Some(&call.id) != message.tool_call_id.as_ref());
        } else {
            answer_interrupted(&mut out, &mut unanswered);
        }
        out.push(sent);
        if message.role == "assistant" {
            unanswered = message.tool_calls.iter().flatten().collect();
        }
    }
    answer_interrupted(&mut out, &mut unanswered);
    out
}

/// A stand-in result for each call left without one, in the request only.
fn answer_interrupted(out: &mut Vec<Value>, unanswered: &mut Vec<&ToolCall>) {
    for call in unanswered.drain(..) {
        out.push(json!({
            "role": "tool",
            "tool_call_id": call.id,
            "name": call.function.name,
            "content": r#"{"ok":false,"error":"appel interrompu : il a pu avoir un effet, vérifie avant de le refaire"}"#
        }));
    }
}

/// Request format for the optional JSON envelope protocol. Native tool calls
/// are not sent; tool results become user messages containing data.
pub fn build_structured_messages(
    system_prompt: &str,
    history: &[Message],
    preserve_reasoning: bool,
) -> Vec<Value> {
    let mut out = Vec::with_capacity(history.len() + 1);
    out.push(json!({"role": "system", "content": system_prompt}));
    for message in history {
        match message.role.as_str() {
            "assistant"
                if message
                    .tool_calls
                    .as_ref()
                    .is_some_and(|calls| !calls.is_empty()) =>
            {
                let calls = message
                    .tool_calls
                    .as_ref()
                    .map(|calls| {
                        calls
                            .iter()
                            .map(|call| {
                                json!({
                                    "tool": call.function.name,
                                    "arguments": serde_json::from_str::<Value>(&call.function.arguments)
                                        .unwrap_or_else(|_| json!({}))
                                })
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                if let Some(first) = calls.first() {
                    out.push(json!({"role": "assistant", "content": first.to_string()}));
                }
            }
            "tool" => {
                out.push(json!({
                    "role": "user",
                    "content": json!({
                        "tool_result": {
                            "tool": message.name.clone().unwrap_or_default(),
                            "content": crate::tools::lean::for_model(
                                message.name.as_deref().unwrap_or_default(),
                                message.content.as_deref().unwrap_or_default(),
                            )
                        }
                    }).to_string()
                }));
            }
            _ => out.push(message.to_api(preserve_reasoning)),
        }
    }
    out
}

/// Tokens a message costs once sent, estimated on its wire form.
pub fn message_tokens(message: &Message, preserve_reasoning: bool) -> usize {
    crate::context::estimate_text_tokens(&message.to_api(preserve_reasoning).to_string())
}

/// The call with the long texts of its arguments cut. None when nothing is long.
fn short_call(call: &ToolCall) -> Option<ToolCall> {
    let mut args: Value = serde_json::from_str(&call.function.arguments).ok()?;
    let cut = cut_long_texts(args.as_object_mut()?);
    cut.then(|| ToolCall::new(call.id.clone(), call.function.name.clone(), args.to_string()))
}

fn cut_long_texts(args: &mut serde_json::Map<String, Value>) -> bool {
    let mut cut = false;
    for value in args.values_mut() {
        // The arguments of a tool called through use_tool.
        if let Some(inner) = value.as_object_mut() {
            cut |= cut_long_texts(inner);
            continue;
        }
        let Some(text) = value.as_str() else { continue };
        let length = text.chars().count();
        if length > KEEP_ARGUMENT_CHARS {
            let start: String = text.chars().take(KEEP_ARGUMENT_CHARS).collect();
            *value = json!(format!("{start}… [{length} caractères en tout, la suite est retirée du contexte]"));
            cut = true;
        }
    }
    cut
}

/// Cuts the long arguments of a message. True when something was cut.
fn shorten_calls(message: &mut Message) -> bool {
    let mut cut = false;
    for call in message.tool_calls.iter_mut().flatten() {
        if let Some(short) = short_call(call) {
            *call = short;
            cut = true;
        }
    }
    cut
}

/// The partial answer a closed app left behind, as a message.
pub const INTERRUPTED: &str = "[Réponse interrompue ici.]";

fn restore_draft(session: &mut Session) {
    if let Some(text) = session.draft.take().filter(|text| !text.trim().is_empty()) {
        let text = format!("{text}\n\n{INTERRUPTED}");
        session.messages.push(Message::assistant(Some(text), None, Vec::new()));
    }
}

fn total_tokens(history: &[Message], preserve_reasoning: bool) -> usize {
    history
        .iter()
        .map(|message| message_tokens(message, preserve_reasoning))
        .sum()
}

/// Tool results always kept whole in the turn being worked on.
const KEEP_RECENT_RESULTS: usize = 2;
/// Longer texts are cut in the arguments of old calls (written files).
const KEEP_ARGUMENT_CHARS: usize = 300;

pub struct Trimmed {
    pub messages: Vec<Message>,
    /// Messages left out, or tool results shortened, for this request.
    pub dropped: usize,
}

/// Fits the history in `budget` tokens for one request. The oldest complete
/// turns go first. If the turn in progress is still too big, its older tool
/// results are replaced by a short note and its long arguments are cut; the
/// latest results are kept.
///
/// What is freed is rounded up to a quarter of the budget: the cut then stays
/// in place for several steps, and the server's prompt cache with it.
pub fn trim_history(history: &[Message], budget: usize, preserve_reasoning: bool) -> Trimmed {
    let turns = history
        .iter()
        .rposition(|message| message.role == "user")
        .unwrap_or(0);
    let mut start = 0;
    let mut dropped = 0;
    while start < turns && total_tokens(&history[start..], preserve_reasoning) > budget {
        let next = history[start + 1..]
            .iter()
            .position(|message| message.role == "user")
            .map_or(turns, |offset| start + 1 + offset);
        dropped += next - start;
        start = next;
    }

    let mut messages = history[start..].to_vec();
    let mut tokens = total_tokens(&messages, preserve_reasoning);
    let results: Vec<usize> = (0..messages.len())
        .filter(|&index| messages[index].role == "tool")
        .collect();
    let step = (budget / 4).max(1);
    let goal = tokens.saturating_sub(tokens.saturating_sub(budget).div_ceil(step) * step);
    let recent = results.len().checked_sub(KEEP_RECENT_RESULTS).map_or(0, |first| results[first]);
    // Old messages first, then the arguments of the recent calls.
    for index in (0..recent).chain(recent..messages.len()) {
        if tokens <= goal || (index >= recent && tokens <= budget) {
            break;
        }
        let before = message_tokens(&messages[index], preserve_reasoning);
        if index < recent && messages[index].role == "tool" {
            messages[index].content = Some(
                r#"{"ok":true,"note":"Résultat retiré pour libérer le contexte. Relance l'outil si tu en as encore besoin."}"#
                    .to_string(),
            );
        } else if !shorten_calls(&mut messages[index]) {
            continue;
        }
        tokens = (tokens + message_tokens(&messages[index], preserve_reasoning)).saturating_sub(before);
        dropped += 1;
    }

    Trimmed { messages, dropped }
}

pub async fn save(dir: &Path, session: &Session) -> std::io::Result<()> {
    if session.is_blank() {
        return Ok(());
    }
    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join(format!("{}.json", session.id));
    // Unique per write: two saves of one session must not share a file.
    let tmp = dir.join(format!(".{}.{}.tmp", session.id, uuid::Uuid::new_v4()));
    let data = serde_json::to_vec_pretty(session)?;
    tokio::fs::write(&tmp, data).await?;
    // rename replaces the target on Windows too: the old file stays until then.
    if let Err(error) = tokio::fs::rename(&tmp, &path).await {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(error);
    }
    Ok(())
}

pub async fn delete(dir: &Path, id: &str) -> std::io::Result<()> {
    let path = dir.join(format!("{id}.json"));
    if path.exists() {
        tokio::fs::remove_file(path).await?;
    }
    Ok(())
}

/// Synchronous variant used during app startup.
pub fn load_all_sync(dir: &Path) -> Vec<Session> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(data) = std::fs::read(&path) {
            if let Ok(mut session) = serde_json::from_slice::<Session>(&data) {
                restore_draft(&mut session);
                sessions.push(session);
            }
        }
    }
    sessions.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    sessions
}

/// llama-server rejects the whole request (HTTP 500) when a past call holds
/// invalid JSON, as left by a reply cut at the token limit. Its result
/// already tells the model the call failed.
fn sendable_call(call: &ToolCall) -> ToolCall {
    let raw = call.function.arguments.trim();
    let arguments = if serde_json::from_str::<Value>(raw).is_ok() {
        raw.to_string()
    } else {
        let repaired = crate::tools::schema::repair_json(raw);
        if serde_json::from_str::<Value>(&repaired).is_ok() {
            repaired
        } else {
            "{}".to_string()
        }
    };
    let mut call = call.clone();
    call.function.arguments = arguments;
    call
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_reads_a_lean_result_and_the_session_keeps_it_whole() {
        let whole = r#"{"ok":true,"result":{"command":"x","exit_code":0,"stdout":"a\nb","success":true}}"#;
        let message = Message::tool("1".into(), "run_command".into(), whole.into());
        assert_eq!(message.to_api(false)["content"], "{\"exit_code\":0}\nstdout:\na\nb");
        assert_eq!(message.content.as_deref(), Some(whole));
    }

    #[test]
    fn finds_words_inside_messages_but_not_inside_tool_results() {
        let mut session = Session::new(None);
        session.messages.push(Message::user("Compare les rapports trimestriels"));
        session
            .messages
            .push(Message::tool("c".into(), "read_file".into(), "facture Dupont".into()));
        session.messages.push(Message::assistant(
            Some("L'écart sur l'Infrastructure vient de la migration.".into()),
            None,
            Vec::new(),
        ));
        assert_eq!(session.find_text("dupont"), None);
        let hit = session.find_text("infrastructure").unwrap();
        assert!(hit.contains("Infrastructure"), "{hit}");
        assert_eq!(session.find_text("trimestriels").unwrap(), "Compare les rapports trimestriels");
    }

    #[test]
    fn attachments_reach_the_model_but_not_the_stored_text() {
        let attachment = crate::attachments::Attachment {
            name: "a.pdf".into(),
            path: "/data/attachments/s/a.pdf".into(),
            size: 1,
            image: false,
        };
        let message = Message::user("Résume").with_meta(json!({ "attachments": [attachment] }));
        assert_eq!(message.content.as_deref(), Some("Résume"));
        let sent = message.to_api(false)["content"].as_str().unwrap().to_string();
        assert!(sent.starts_with("Résume") && sent.ends_with("/data/attachments/s/a.pdf"), "{sent}");
    }

    #[test]
    fn strips_reasoning_by_default() {
        let msg = Message::assistant(Some("salut".into()), Some("réflexion".into()), vec![]);
        let api = msg.to_api(false);
        assert!(api.get("reasoning_content").is_none());
        let api = msg.to_api(true);
        assert_eq!(api["reasoning_content"], "réflexion");
    }

    #[test]
    fn structured_messages_use_json_envelopes() {
        let call = ToolCall::new(
            "call_1".into(),
            "read_file".into(),
            r#"{"path":"notes.txt"}"#.into(),
        );
        let history = vec![
            Message::user("lis notes.txt"),
            Message::assistant(None, None, vec![call]),
            Message::tool("call_1".into(), "read_file".into(), "bonjour".into()),
        ];
        let messages = build_structured_messages("system", &history, false);
        assert_eq!(messages[0]["role"], "system");
        assert!(messages[2]["content"]
            .as_str()
            .unwrap()
            .contains("\"tool\""));
        assert_eq!(messages[3]["role"], "user");
        assert!(messages[3]["content"]
            .as_str()
            .unwrap()
            .contains("tool_result"));
        assert!(messages[3].get("tool_calls").is_none());
    }

    #[test]
    fn cut_tool_arguments_are_sent_as_valid_json() {
        let msg = Message::assistant(
            None,
            None,
            vec![ToolCall::new(
                "call_0".into(),
                "write_file".into(),
                "{\"path\":\"index.html\",\"content\":\"<!DOCTYPE html>\n<html lang=\\\"fr".into(),
            )],
        );
        let api = msg.to_api(false);
        let arguments = api["tool_calls"][0]["function"]["arguments"].as_str().unwrap();
        assert!(serde_json::from_str::<Value>(arguments).is_ok(), "{arguments}");
    }

    #[test]
    fn answers_without_reasoning_send_an_empty_one() {
        let call = ToolCall::new("c".into(), "list_dir".into(), "{}".into());
        let msg = Message::assistant(None, None, vec![call]);
        assert_eq!(msg.to_api(true)["reasoning_content"], "");
        assert!(msg.to_api(false).get("reasoning_content").is_none());
        let plain = Message::assistant(Some("ok".into()), None, vec![]);
        assert_eq!(plain.to_api(true)["reasoning_content"], "");
        assert!(Message::user("ok").to_api(true).get("reasoning_content").is_none());
    }

    #[test]
    fn serializes_tool_calls() {
        let msg = Message::assistant(
            Some(String::new()),
            None,
            vec![ToolCall::new(
                "call_0".into(),
                "read_file".into(),
                "{\"path\":\"a.txt\"}".into(),
            )],
        );
        let api = msg.to_api(false);
        assert_eq!(api["tool_calls"][0]["type"], "function");
        assert_eq!(api["tool_calls"][0]["function"]["name"], "read_file");
    }

    #[test]
    fn trims_oldest_turns() {
        let mut history = vec![Message::user("un".repeat(3000))];
        history.push(Message::assistant(Some("ok".into()), None, vec![]));
        history.push(Message::user("deux"));
        history.push(Message::assistant(Some("ok2".into()), None, vec![]));
        let trimmed = trim_history(&history, 800, false);
        assert_eq!(trimmed.messages.len(), 2);
        assert_eq!(trimmed.messages[0].content.as_deref(), Some("deux"));
        assert_eq!(trimmed.dropped, 2);
    }

    #[test]
    fn keeps_single_turn() {
        let history = vec![Message::user("x".repeat(10_000))];
        let trimmed = trim_history(&history, 100, false);
        assert_eq!(trimmed.messages.len(), 1);
    }

    #[test]
    fn shortens_old_results_of_the_turn_in_progress() {
        let call = |id: &str| {
            Message::assistant(
                None,
                None,
                vec![ToolCall::new(id.into(), "read_file".into(), "{}".into())],
            )
        };
        let mut history = vec![Message::user("compare les trois fichiers")];
        for id in ["a", "b", "c"] {
            history.push(call(id));
            history.push(Message::tool(
                id.into(),
                "read_file".into(),
                id.repeat(9000),
            ));
        }
        let trimmed = trim_history(&history, 7000, false);
        assert_eq!(trimmed.messages.len(), history.len());
        assert_eq!(trimmed.dropped, 1);
        assert!(trimmed.messages[2]
            .content
            .as_deref()
            .unwrap()
            .contains("retiré"));
        assert_eq!(trimmed.messages[4].content, history[4].content);
        assert_eq!(trimmed.messages[6].content, history[6].content);
    }

    #[test]
    fn the_summary_tells_the_last_answer_and_picture() {
        let picture = |tool: &str, path: &str| {
            let content = serde_json::json!({"ok": true, "result": {"previews": [{"path": path}]}});
            Message::tool("c".into(), tool.into(), content.to_string())
        };
        let mut session = Session::new(None);
        assert_eq!((session.summary().result.as_str(), session.summary().image), ("", None));
        session.messages = vec![
            Message::user("fais un site"),
            picture("browse", "a.png"),
            picture("view_image", "b.png"),
            Message::assistant(Some("## Fini\n\nLe **site** est prêt.".into()), None, vec![]),
            Message::assistant(None, None, vec![]),
        ];
        let summary = session.summary();
        assert_eq!(summary.result, "Fini Le site est prêt.");
        assert_eq!(summary.image.as_deref(), Some("a.png"));
    }

    #[test]
    fn calls_left_without_a_result_get_one_in_the_request() {
        let call = |id: &str| ToolCall::new(id.into(), "read_file".into(), "{}".into());
        let history = vec![
            Message::user("lis"),
            Message::assistant(None, None, vec![call("a"), call("b"), call("c")]),
            Message::tool("a".into(), "read_file".into(), "ok".into()),
            Message::user("encore"),
            Message::assistant(None, None, vec![call("d")]),
        ];
        let messages = build_request_messages("system", &history, false);
        let roles: Vec<&str> = messages.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(
            roles,
            ["system", "user", "assistant", "tool", "tool", "tool", "user", "assistant", "tool"]
        );
        assert_eq!(messages[4]["tool_call_id"], "b");
        assert_eq!(messages[5]["tool_call_id"], "c");
        assert_eq!(messages[8]["tool_call_id"], "d");
        assert!(messages[4]["content"].as_str().unwrap().contains("appel interrompu"));
        // The history itself is untouched.
        assert_eq!(history.len(), 5);
    }

    #[tokio::test]
    async fn save_replaces_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        save(dir.path(), &session).await.unwrap();
        session.title = "deuxième".into();
        save(dir.path(), &session).await.unwrap();
        let loaded = load_all_sync(dir.path());
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].title, "deuxième");
        // No temporary file left behind.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[tokio::test]
    async fn a_conversation_is_stored_from_its_first_message() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = Session::new(None);
        save(dir.path(), &session).await.unwrap();
        assert!(session.is_blank() && load_all_sync(dir.path()).is_empty());
        session.messages.push(Message::user("bonjour".to_string()));
        save(dir.path(), &session).await.unwrap();
        assert!(!session.is_blank());
        assert_eq!(load_all_sync(dir.path()).len(), 1);
    }

    #[test]
    fn a_conversation_saved_before_pins_existed_is_not_pinned() {
        let old = r#"{"id":"s","title":"t","created_at":1,"updated_at":1}"#;
        let mut session: Session = serde_json::from_str(old).unwrap();
        assert!(!session.pinned && !session.summary().pinned);
        session.pinned = true;
        assert!(session.summary().pinned);
    }

    #[test]
    fn title_is_shortened() {
        let mut session = Session::new(None);
        session.maybe_set_title(&"mot ".repeat(100));
        assert!(session.title.chars().count() <= 80);
        assert_ne!(session.title, "Nouvelle conversation");
    }
}
