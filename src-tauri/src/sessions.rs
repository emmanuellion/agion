use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

impl Usage {
    pub fn add(&mut self, other: Usage) {
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.total_tokens += other.total_tokens;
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

    /// Converts to the OpenAI-compatible wire format used by llama-server.
    pub fn to_api(&self, preserve_reasoning: bool) -> Value {
        let mut value = json!({
            "role": self.role,
            "content": self.content.clone().unwrap_or_default(),
        });
        if preserve_reasoning {
            if let Some(reasoning) = &self.reasoning_content {
                if !reasoning.is_empty() {
                    value["reasoning_content"] = Value::String(reasoning.clone());
                }
            }
        }
        if let Some(calls) = &self.tool_calls {
            if !calls.is_empty() {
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

    fn approx_tokens(&self) -> usize {
        let mut chars = self
            .content
            .as_ref()
            .map(|c| c.chars().count())
            .unwrap_or(0);
        if let Some(reasoning) = &self.reasoning_content {
            chars += reasoning.chars().count();
        }
        if let Some(calls) = &self.tool_calls {
            for call in calls {
                chars +=
                    call.function.name.chars().count() + call.function.arguments.chars().count();
            }
        }
        chars / 3 + 8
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
}

#[derive(Debug, Clone, Serialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub created_at: i64,
    pub updated_at: i64,
    pub message_count: usize,
    pub preview: String,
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
        }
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
        }
    }

    pub fn touch(&mut self) {
        self.updated_at = now_ms();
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
    out.extend(history.iter().map(|m| m.to_api(preserve_reasoning)));
    out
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
                            "content": message.content.clone().unwrap_or_default()
                        }
                    }).to_string()
                }));
            }
            _ => out.push(message.to_api(preserve_reasoning)),
        }
    }
    out
}

pub fn estimate_tokens(history: &[Message]) -> usize {
    history.iter().map(|m| m.approx_tokens()).sum()
}

pub struct Trimmed {
    pub messages: Vec<Message>,
    pub dropped: usize,
    pub estimated_tokens: usize,
}

/// Drops the oldest complete turns until the history fits in `budget` tokens.
/// The latest user turn is always preserved.
pub fn trim_history(history: &[Message], budget: usize) -> Trimmed {
    let mut groups: Vec<Vec<Message>> = Vec::new();
    for message in history {
        if message.role == "user" || groups.is_empty() {
            groups.push(Vec::new());
        }
        if let Some(last) = groups.last_mut() {
            last.push(message.clone());
        }
    }

    let mut flat: Vec<Message> = groups.iter().flatten().cloned().collect();
    let mut dropped = 0usize;
    while groups.len() > 1 && estimate_tokens(&flat) > budget {
        if let Some(group) = groups.first() {
            dropped += group.len();
        }
        groups.remove(0);
        flat = groups.iter().flatten().cloned().collect();
    }

    Trimmed {
        estimated_tokens: estimate_tokens(&flat),
        messages: flat,
        dropped,
    }
}

pub async fn save(dir: &Path, session: &Session) -> std::io::Result<()> {
    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join(format!("{}.json", session.id));
    let tmp = dir.join(format!(".{}.tmp", session.id));
    let data = serde_json::to_vec_pretty(session)?;
    tokio::fs::write(&tmp, data).await?;
    #[cfg(windows)]
    if path.exists() {
        let _ = tokio::fs::remove_file(&path).await;
    }
    tokio::fs::rename(&tmp, &path).await?;
    Ok(())
}

pub async fn load_all(dir: &Path) -> Vec<Session> {
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(data) = tokio::fs::read(&path).await {
            if let Ok(session) = serde_json::from_slice::<Session>(&data) {
                sessions.push(session);
            }
        }
    }
    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    sessions
}

pub async fn delete(dir: &Path, id: &str) -> std::io::Result<()> {
    let path = dir.join(format!("{id}.json"));
    if path.exists() {
        tokio::fs::remove_file(path).await?;
    }
    Ok(())
}

pub fn export_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let trimmed = trim_history(&history, 800);
        assert_eq!(trimmed.messages.len(), 2);
        assert_eq!(trimmed.messages[0].content.as_deref(), Some("deux"));
        assert_eq!(trimmed.dropped, 2);
    }

    #[test]
    fn keeps_single_turn() {
        let history = vec![Message::user("x".repeat(10_000))];
        let trimmed = trim_history(&history, 100);
        assert_eq!(trimmed.messages.len(), 1);
    }

    #[test]
    fn title_is_shortened() {
        let mut session = Session::new(None);
        session.maybe_set_title(&"mot ".repeat(100));
        assert!(session.title.chars().count() <= 80);
        assert_ne!(session.title, "Nouvelle conversation");
    }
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
            if let Ok(session) = serde_json::from_slice::<Session>(&data) {
                sessions.push(session);
            }
        }
    }
    sessions.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    sessions
}
