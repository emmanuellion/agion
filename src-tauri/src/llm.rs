use futures_util::StreamExt;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::sessions::{ToolCall, Usage};

const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(300);
/// A server on this computer may stay silent while it works: some send a tool
/// call only once it is complete, and a whole file takes minutes to write. If it
/// dies the connection closes, so nothing is lost by waiting.
const LOCAL_IDLE_TIMEOUT: Duration = Duration::from_secs(1800);
/// Durée maximale d'une réponse en flux. Le délai de 900 s du client partagé
/// couperait une longue génération locale ; STREAM_IDLE_TIMEOUT attrape un flux bloqué.
const STREAM_MAX_DURATION: Duration = Duration::from_secs(86_400);

/// Se termine quand l'utilisateur appuie sur Stop : à mettre en course avec une
/// attente pour qu'elle ne retienne pas l'arrêt.
pub async fn cancelled(flag: &AtomicBool) {
    while !flag.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("génération annulée")]
    Cancelled,
    #[error("modèle injoignable : {0}")]
    Http(String),
    #[error("le serveur a répondu {status} : {body}")]
    Api {
        status: u16,
        body: String,
        /// Seconds the server asked to wait (`Retry-After`).
        retry_after: Option<u64>,
    },
    #[error("réponse du serveur invalide : {0}")]
    Parse(String),
    #[error("flux interrompu : {0}")]
    Stream(String),
    #[error("flux interrompu : délai dépassé sans nouveau token")]
    Idle,
}

/// What servers say when the prompt is longer than their window.
const OVERFLOW: [&str; 8] = [
    "context_length_exceeded",
    "exceed_context",
    "context length",
    "context size",
    "context window",
    "maximum context",
    "prompt is too long",
    "too many tokens",
];

impl LlmError {
    /// How many times the same request is worth sending again: after a network
    /// failure, a rate limit, an overloaded server or a broken stream.
    pub fn retries(&self) -> u32 {
        match self {
            _ if self.is_overflow() => 0,
            LlmError::Http(_) => 5,
            LlmError::Api { status: 429, body, .. }
                if body.contains("insufficient_quota") || body.contains("billing") => 0,
            LlmError::Api { status: 408 | 429 | 500 | 502 | 503 | 529, .. } => 5,
            // Each try may write for minutes before it breaks again.
            LlmError::Stream(_) => 2,
            // Already five minutes of silence.
            LlmError::Idle => 1,
            _ => 0,
        }
    }

    pub fn is_transient(&self) -> bool {
        self.retries() > 0
    }

    /// The prompt is longer than the server's window: it must be shortened.
    pub fn is_overflow(&self) -> bool {
        let text = match self {
            LlmError::Api { body, .. } => body,
            LlmError::Stream(message) => message,
            _ => return false,
        };
        let text = text.to_lowercase();
        OVERFLOW.iter().any(|sign| text.contains(sign))
    }

    /// Seconds the server asked to wait before the next try.
    pub fn retry_after(&self) -> Option<u64> {
        match self {
            LlmError::Api { retry_after, .. } => *retry_after,
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaKind {
    Content,
    Reasoning,
    /// Name of a tool whose arguments the model started writing.
    ToolCall,
}

/// Sampling parameters some OpenAI-compatible servers refuse.
const OPTIONAL_PARAMS: [&str; 5] = [
    "max_tokens",
    "reasoning_effort",
    "temperature",
    "top_p",
    "stream_options",
];

fn rejected_param(error_body: &str) -> Option<&'static str> {
    OPTIONAL_PARAMS
        .into_iter()
        .find(|param| error_body.contains(param))
}

#[derive(Debug, Clone, Default)]
pub struct AssistantTurn {
    pub content: Option<String>,
    pub reasoning: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
    pub finish_reason: Option<String>,
    /// Server-side timings, sent by llama.cpp only.
    pub timings: Option<Timings>,
}

/// llama.cpp `timings`: prompt tokens processed (cache excluded) and tokens
/// generated, with the time each took.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Timings {
    pub cache_n: u64,
    pub prompt_n: u64,
    pub prompt_ms: f64,
    pub predicted_n: u64,
    pub predicted_ms: f64,
}

#[derive(Debug, Clone)]
pub struct ChatParams {
    pub temperature: f32,
    pub top_p: f32,
    pub max_tokens: u32,
    pub reasoning_effort: String,
    pub grammar: Option<String>,
}

#[derive(Clone)]
pub struct ChatClient {
    http: reqwest::Client,
    pub base_url: String,
    /// Full URL of the chat completions endpoint.
    chat_url: String,
    api_key: Option<String>,
    model: Option<String>,
    local: bool,
    /// Parameters this endpoint rejected, left out of the following requests.
    rejected: Arc<Mutex<HashSet<&'static str>>>,
    /// Where the tokens of each call are counted, for an API connection.
    meter: Option<Arc<Meter>>,
}

/// The API connection a client answers for, and the folder of its usage file.
#[derive(Debug)]
pub struct Meter {
    pub data_dir: std::path::PathBuf,
    pub profile: String,
    /// Conversation the calls belong to, for its own count.
    pub session: Option<String>,
}

impl ChatClient {
    pub fn new(port: u16, http: reqwest::Client) -> Self {
        Self {
            http,
            base_url: format!("http://127.0.0.1:{port}"),
            chat_url: format!("http://127.0.0.1:{port}/v1/chat/completions"),
            api_key: None,
            model: None,
            local: true,
            rejected: Arc::default(),
            meter: None,
        }
    }

    pub fn from_url(base_url: String, http: reqwest::Client) -> Self {
        // An API base URL already carries its version prefix ("…/v1").
        let base_url = base_url.trim_end_matches('/').to_string();
        Self {
            http,
            chat_url: format!("{base_url}/chat/completions"),
            base_url,
            api_key: None,
            model: None,
            local: false,
            rejected: Arc::default(),
            meter: None,
        }
    }

    pub fn with_api_key(mut self, key: Option<String>) -> Self {
        self.api_key = key;
        self
    }

    pub fn with_model(mut self, model: Option<String>) -> Self {
        self.model = model.filter(|value| !value.trim().is_empty());
        self
    }

    /// Counts every call of this client on the usage of an API connection.
    pub fn with_meter(mut self, meter: Meter) -> Self {
        self.meter = Some(Arc::new(meter));
        self
    }

    fn count(&self, usage: Usage) {
        if let Some(meter) = &self.meter {
            let model = self.model.as_deref().unwrap_or_default();
            crate::usage::record(
                &meter.data_dir,
                &meter.profile,
                model,
                meter.session.as_deref(),
                usage,
            );
        }
    }

    pub fn with_local(mut self, local: bool) -> Self {
        self.local = local;
        self
    }

    pub fn is_local(&self) -> bool {
        self.local
    }

    fn idle_timeout(&self) -> Duration {
        if crate::config::is_loopback(&self.base_url) {
            LOCAL_IDLE_TIMEOUT
        } else {
            STREAM_IDLE_TIMEOUT
        }
    }

    fn auth(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.api_key {
            Some(key) if !key.is_empty() => request.bearer_auth(key),
            _ => request,
        }
    }

    pub async fn health(&self) -> bool {
        let url = format!("{}/health", self.base_url);
        match tokio::time::timeout(Duration::from_secs(3), self.auth(self.http.get(url)).send())
            .await
        {
            Ok(Ok(resp)) if resp.status().is_success() => match resp.json::<Value>().await {
                Ok(value) => value["status"].as_str() != Some("loading"),
                Err(_) => true,
            },
            _ => false,
        }
    }

    /// Exact tokenizer endpoint of llama.cpp. Remote APIs do not expose one:
    /// callers fall back to an estimate when this fails.
    pub async fn tokenize(&self, text: &str) -> Result<usize, LlmError> {
        if !self.local {
            return Err(LlmError::Parse(
                "tokenizer indisponible pour une API".into(),
            ));
        }
        let resp = self
            .auth(
                self.http
                    .post(format!("{}/tokenize", self.base_url))
                    .json(&json!({"content": text, "add_bos": false})),
            )
            .send()
            .await
            .map_err(|e| LlmError::Http(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(LlmError::Api {
                status: resp.status().as_u16(),
                body: String::new(),
                retry_after: None,
            });
        }
        let value: Value = resp
            .json()
            .await
            .map_err(|e| LlmError::Parse(e.to_string()))?;
        value["tokens"]
            .as_array()
            .map(|tokens| tokens.len())
            .ok_or_else(|| LlmError::Parse("réponse /tokenize sans tokens".into()))
    }

    /// Whole answer at once, for the summaries. Same body as `stream_chat`: a
    /// request that continues a conversation must look like it, down to the
    /// reasoning effort, for the server to find it in its prompt cache.
    /// Gives the text, and whether the token limit cut it.
    pub async fn complete(
        &self,
        messages: &[Value],
        tools: &[Value],
        params: &ChatParams,
    ) -> Result<(String, bool), LlmError> {
        let resp = loop {
            let mut body = self.chat_body(messages, tools, params);
            body["stream"] = json!(false);
            if let Some(fields) = body.as_object_mut() {
                fields.remove("stream_options");
            }
            let resp = self
                .auth(self.http.post(&self.chat_url).json(&body))
                .send()
                .await
                .map_err(|e| LlmError::Http(e.to_string()))?;
            if resp.status().is_success() {
                break resp;
            }
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            if self.drop_rejected(status, &body) {
                continue;
            }
            let (body, _) = crate::tools::truncate_chars(body.trim(), 1200);
            return Err(LlmError::Api { status, body, retry_after: None });
        };
        let value: Value = resp
            .json()
            .await
            .map_err(|e| LlmError::Parse(e.to_string()))?;
        self.count(parse_usage(&value["usage"]));
        let choice = &value["choices"][0];
        choice["message"]["content"]
            .as_str()
            .map(|content| content.trim().to_string())
            .filter(|content| !content.is_empty())
            .map(|content| (content, choice["finish_reason"] == "length"))
            .ok_or_else(|| LlmError::Parse("réponse de résumé vide".into()))
    }

    /// A 400 naming an optional parameter: drop it and ask again. True when
    /// the parameter was newly left out, so the request is worth sending again.
    fn drop_rejected(&self, status: u16, body: &str) -> bool {
        status == 400
            && !self.local
            && rejected_param(body).is_some_and(|param| {
                self.rejected
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(param)
            })
    }

    fn chat_body(&self, messages: &[Value], tools: &[Value], params: &ChatParams) -> Value {
        let rejected = self.rejected.lock().unwrap_or_else(|e| e.into_inner());
        let mut body = json!({"messages": messages, "stream": true});
        if !rejected.contains("stream_options") {
            body["stream_options"] = json!({"include_usage": true});
        }
        if !rejected.contains("temperature") {
            body["temperature"] = json!(params.temperature);
        }
        if !rejected.contains("top_p") {
            body["top_p"] = json!(params.top_p);
        }
        // Reasoning models of the OpenAI API only take the newer name.
        let limit = if rejected.contains("max_tokens") {
            "max_completion_tokens"
        } else {
            "max_tokens"
        };
        body[limit] = json!(params.max_tokens);
        if let Some(model) = &self.model {
            body["model"] = json!(model);
        }
        // llama.cpp reads every effort level, "none" included. Remote APIs
        // only know low/medium/high, and only on reasoning models.
        let effort = params.reasoning_effort.as_str();
        if self.local || (effort != "none" && !rejected.contains("reasoning_effort")) {
            body["reasoning_effort"] = json!(effort);
        }
        if self.local {
            if let Some(grammar) = &params.grammar {
                body["grammar"] = json!(grammar);
            }
        }
        if !tools.is_empty() {
            body["tools"] = json!(tools);
            body["tool_choice"] = json!("auto");
        }
        body
    }

    pub async fn stream_chat(
        &self,
        messages: &[Value],
        tools: &[Value],
        params: &ChatParams,
        cancel: &AtomicBool,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) -> Result<AssistantTurn, LlmError> {
        let resp = self.open_stream(messages, tools, params, cancel).await?;
        let mut stream = resp.bytes_stream();
        let mut parser = SseParser::default();

        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(LlmError::Cancelled);
            }
            let next = tokio::select! {
                next = tokio::time::timeout(self.idle_timeout(), stream.next()) => next,
                _ = cancelled(cancel) => return Err(LlmError::Cancelled),
            };
            match next {
                Err(_) => return Err(LlmError::Idle),
                Ok(None) => {
                    // The last line may come without its newline.
                    parser.push_bytes(b"\n", on_delta)?;
                    break;
                }
                Ok(Some(Err(e))) => return Err(LlmError::Stream(e.to_string())),
                Ok(Some(Ok(chunk))) => {
                    if parser.push_bytes(&chunk, on_delta)? {
                        break;
                    }
                }
            }
        }

        // A server that dies closes the connection like one that has finished.
        if !parser.ended {
            return Err(LlmError::Stream("connexion fermée avant la fin de la réponse".into()));
        }
        // An answer cut short carries no count: only finished calls are metered.
        let turn = parser.finish()?;
        self.count(turn.usage);
        Ok(turn)
    }

    /// Sends the chat request until the endpoint accepts it, leaving out the
    /// optional parameters it refuses.
    async fn open_stream(
        &self,
        messages: &[Value],
        tools: &[Value],
        params: &ChatParams,
        cancel: &AtomicBool,
    ) -> Result<reqwest::Response, LlmError> {
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(LlmError::Cancelled);
            }
            let send = self
                .auth(
                    self.http
                        .post(&self.chat_url)
                        .timeout(STREAM_MAX_DURATION)
                        .json(&self.chat_body(messages, tools, params)),
                )
                .send();
            // Abandonner l'envoi coupe la requête : Stop n'attend pas le premier octet.
            let resp = tokio::select! {
                resp = send => resp.map_err(|e| LlmError::Http(e.to_string()))?,
                _ = cancelled(cancel) => return Err(LlmError::Cancelled),
            };
            if resp.status().is_success() {
                return Ok(resp);
            }
            let retry_after = resp
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok()?.trim().parse().ok());
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            if self.drop_rejected(status, &body) {
                continue;
            }
            let (mut body, _) = crate::tools::truncate_chars(body.trim(), 1200);
            if status == 400 && body.contains("reasoning_content") {
                body.push_str(
                    "\nCe modèle veut relire sa réflexion : active « Renvoyer la réflexion au modèle » dans le profil API.",
                );
            }
            return Err(LlmError::Api { status, body, retry_after });
        }
    }
}

#[derive(Default)]
struct PartialCall {
    id: Option<String>,
    name: String,
    args: String,
}

#[derive(Default)]
struct SseParser {
    /// The server said it was done: a finish reason or `[DONE]`.
    ended: bool,
    /// Bytes received after the last complete line.
    buffer: Vec<u8>,
    content: String,
    reasoning: String,
    calls: BTreeMap<usize, PartialCall>,
    usage: Usage,
    finish_reason: Option<String>,
    timings: Option<Timings>,
}

impl SseParser {
    /// Feeds a chunk of the response body, line by line. Returns true when
    /// the `[DONE]` sentinel was received.
    fn push_bytes(
        &mut self,
        chunk: &[u8],
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) -> Result<bool, LlmError> {
        self.buffer.extend_from_slice(chunk);
        while let Some(pos) = self.buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line[..line.len().saturating_sub(1)]);
            let line = line.trim_end_matches('\r');
            if self.push_line(line, on_delta)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Returns true when the `[DONE]` sentinel was received.
    fn push_line(
        &mut self,
        line: &str,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) -> Result<bool, LlmError> {
        let Some(data) = line
            .strip_prefix("data:")
            .map(str::trim)
            .filter(|data| !data.is_empty())
        else {
            return Ok(false);
        };
        if data == "[DONE]" {
            self.ended = true;
            return Ok(true);
        }
        let value: Value =
            serde_json::from_str(data).map_err(|e| LlmError::Parse(format!("{e} — {data}")))?;

        if let Some(error) = value.get("error") {
            return Err(stream_error(error));
        }
        if let Some(usage) = value.get("usage").filter(|u| !u.is_null()) {
            self.usage = parse_usage(usage);
        }
        if let Some(timings) = value.get("timings").filter(|t| t.is_object()) {
            self.timings = Some(parse_timings(timings));
        }
        if let Some(choice) = value["choices"].get(0) {
            self.push_choice(choice, on_delta);
        }
        Ok(false)
    }

    fn push_choice(
        &mut self,
        choice: &Value,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) {
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish_reason = Some(reason.to_string());
            self.ended = true;
        }
        let Some(delta) = choice.get("delta") else {
            return;
        };
        push_text(&mut self.content, DeltaKind::Content, &delta["content"], on_delta);
        push_text(
            &mut self.reasoning,
            DeltaKind::Reasoning,
            &delta["reasoning_content"],
            on_delta,
        );
        if let Some(calls) = delta["tool_calls"].as_array() {
            for (position, call) in calls.iter().enumerate() {
                self.push_tool_call(position, call, on_delta);
            }
        }
    }

    /// Merges one tool call fragment; its position in the array stands in for
    /// a missing index.
    fn push_tool_call(
        &mut self,
        position: usize,
        call: &Value,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) {
        let index = match call["index"].as_u64() {
            Some(index) => index as usize,
            None => self.unindexed_slot(position, call["id"].as_str().unwrap_or_default()),
        };
        let entry = self.calls.entry(index).or_default();
        if let Some(id) = call["id"].as_str() {
            if !id.is_empty() && entry.id.is_none() {
                entry.id = Some(id.to_string());
            }
        }
        if let Some(name) = call["function"]["name"].as_str() {
            if !name.is_empty() {
                if entry.name.is_empty() {
                    on_delta(DeltaKind::ToolCall, name);
                }
                entry.name = name.to_string();
            }
        }
        if let Some(args) = call["function"]["arguments"].as_str() {
            entry.args.push_str(args);
        }
    }

    /// Slot of a fragment without index: the call with its id, a new call for
    /// a new id (one complete call per chunk), else its position in the array.
    fn unindexed_slot(&self, position: usize, id: &str) -> usize {
        if id.is_empty() {
            return position;
        }
        let known = self.calls.iter().find(|(_, call)| call.id.as_deref() == Some(id));
        known.map_or_else(|| self.calls.keys().next_back().map_or(0, |last| last + 1), |(slot, _)| *slot)
    }

    fn finish(self) -> Result<AssistantTurn, LlmError> {
        let mut tool_calls = Vec::new();
        for (index, call) in self.calls {
            if call.name.is_empty() {
                return Err(LlmError::Parse(format!(
                    "appel d'outil {index} sans nom (réponse tronquée ?)"
                )));
            }
            tool_calls.push(ToolCall::new(
                call.id.unwrap_or_else(|| format!("call_{index}")),
                call.name,
                if call.args.trim().is_empty() {
                    "{}".to_string()
                } else {
                    call.args
                },
            ));
        }

        let content = if self.content.is_empty() {
            None
        } else {
            Some(self.content)
        };
        let reasoning = if self.reasoning.is_empty() {
            None
        } else {
            Some(self.reasoning)
        };
        if content.is_none() && reasoning.is_none() && tool_calls.is_empty() {
            return Err(LlmError::Parse(
                "réponse vide du modèle (contexte dépassé ou template invalide ?)".into(),
            ));
        }

        let mut usage = self.usage;
        if usage.cached_tokens == 0 {
            usage.cached_tokens = self.timings.map_or(0, |t| t.cache_n);
        }
        Ok(AssistantTurn {
            content,
            reasoning,
            tool_calls,
            usage,
            finish_reason: self.finish_reason,
            timings: self.timings,
        })
    }
}

/// Appends a non-empty text delta and reports it.
fn push_text(
    buffer: &mut String,
    kind: DeltaKind,
    text: &Value,
    on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
) {
    if let Some(text) = text.as_str().filter(|text| !text.is_empty()) {
        buffer.push_str(text);
        on_delta(kind, text);
    }
}

fn stream_error(error: &Value) -> LlmError {
    let msg = error["message"]
        .as_str()
        .or_else(|| error.as_str())
        .unwrap_or("erreur inconnue")
        .to_string();
    LlmError::Stream(msg)
}

fn parse_usage(usage: &Value) -> Usage {
    Usage {
        prompt_tokens: usage["prompt_tokens"].as_u64().unwrap_or(0),
        completion_tokens: usage["completion_tokens"].as_u64().unwrap_or(0),
        total_tokens: usage["total_tokens"].as_u64().unwrap_or(0),
        // DeepSeek names it apart; OpenAI and llama.cpp nest it.
        cached_tokens: usage["prompt_cache_hit_tokens"]
            .as_u64()
            .or_else(|| usage["prompt_tokens_details"]["cached_tokens"].as_u64())
            .unwrap_or(0),
    }
}

fn parse_timings(timings: &Value) -> Timings {
    Timings {
        cache_n: timings["cache_n"].as_u64().unwrap_or(0),
        prompt_n: timings["prompt_n"].as_u64().unwrap_or(0),
        prompt_ms: timings["prompt_ms"].as_f64().unwrap_or(0.0),
        predicted_n: timings["predicted_n"].as_u64().unwrap_or(0),
        predicted_ms: timings["predicted_ms"].as_f64().unwrap_or(0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_streamed_tool_calls() {
        let lines = [
            r#"data: {"choices":[{"delta":{"role":"assistant","content":null}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_0","type":"function","function":{"name":"list_dir","arguments":"{"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"path\":"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":" \".\""}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"}"}}]}}]}"#,
            r#"data: {"choices":[{"finish_reason":"tool_calls","delta":{}}]}"#,
            r#"data: {"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15},"timings":{"cache_n":4,"prompt_n":6,"prompt_ms":12.5,"predicted_n":5,"predicted_ms":100.0}}"#,
            "data: [DONE]",
        ];
        let mut parser = SseParser::default();
        let mut deltas = String::new();
        let mut cb = |_kind: DeltaKind, text: &str| deltas.push_str(text);
        let mut done = false;
        for line in lines {
            if parser.push_line(line, &mut cb).unwrap() {
                done = true;
                break;
            }
        }
        assert!(done);
        let turn = parser.finish().unwrap();
        assert_eq!(turn.tool_calls.len(), 1);
        assert_eq!(turn.tool_calls[0].function.name, "list_dir");
        assert_eq!(turn.tool_calls[0].function.arguments, "{\"path\": \".\"}");
        assert_eq!(turn.usage.total_tokens, 15);
        assert_eq!(
            turn.timings,
            Some(Timings {
                cache_n: 4,
                prompt_n: 6,
                prompt_ms: 12.5,
                predicted_n: 5,
                predicted_ms: 100.0
            })
        );
        assert_eq!(turn.usage.cached_tokens, 4);
        assert_eq!(turn.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(deltas, "list_dir");
    }

    #[test]
    fn drops_parameters_the_endpoint_rejected() {
        let params = ChatParams {
            temperature: 0.3,
            top_p: 0.9,
            max_tokens: 100,
            reasoning_effort: "high".into(),
            grammar: Some("root ::= \"x\"".into()),
        };
        let client = ChatClient::from_url("http://x".into(), reqwest::Client::new());
        let body = client.chat_body(&[], &[], &params);
        assert_eq!(body["max_tokens"], 100);
        assert_eq!(body["reasoning_effort"], "high");
        assert!(body.get("grammar").is_none());

        let error = r#"{"error":{"message":"Unsupported parameter: 'max_tokens'. Use 'max_completion_tokens'."}}"#;
        let param = rejected_param(error).unwrap();
        client.rejected.lock().unwrap().insert(param);
        client.rejected.lock().unwrap().insert("temperature");
        let body = client.chat_body(&[], &[], &params);
        assert!(body.get("max_tokens").is_none());
        assert_eq!(body["max_completion_tokens"], 100);
        assert!(body.get("temperature").is_none());
        assert!(rejected_param("context length exceeded").is_none());
    }

    /// A reasoning model refuses max_tokens, then temperature: complete asks
    /// again without them.
    #[tokio::test]
    async fn complete_drops_parameters_the_endpoint_rejected() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let replies = [
                ("400 Bad Request", r#"{"error":{"message":"Unsupported parameter: 'max_tokens'"}}"#),
                ("400 Bad Request", r#"{"error":{"message":"Unsupported value: 'temperature'"}}"#),
                (
                    "200 OK",
                    r#"{"choices":[{"message":{"content":"résumé"}}],"usage":{"prompt_tokens":40,"completion_tokens":6,"prompt_tokens_details":{"cached_tokens":10}}}"#,
                ),
            ];
            let mut bodies = Vec::new();
            for (status, reply) in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buffer = vec![0u8; 8192];
                loop {
                    let read = socket.read(&mut buffer).await.unwrap();
                    request.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&request).to_string();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length = head
                            .to_lowercase()
                            .lines()
                            .find_map(|line| line.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                            .unwrap_or(0);
                        if body.len() >= length || read == 0 {
                            bodies.push(serde_json::from_str::<Value>(body).unwrap());
                            break;
                        }
                    }
                }
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
            bodies
        });
        let dir = tempfile::tempdir().unwrap();
        let client = ChatClient::from_url(format!("http://{address}"), reqwest::Client::new())
            .with_model(Some("flash".into()))
            .with_meter(Meter {
                data_dir: dir.path().to_path_buf(),
                profile: "p1".into(),
                session: None,
            });
        let messages = [json!({"role": "user", "content": "u"})];
        let params = ChatParams {
            temperature: 0.2,
            top_p: 1.0,
            max_tokens: 50,
            reasoning_effort: "low".into(),
            grammar: None,
        };
        assert_eq!(client.complete(&messages, &[], &params).await.unwrap(), ("résumé".to_string(), false));
        // Refused requests cost nothing: only the answered one is counted.
        let counted = crate::usage::summary(dir.path(), "p1");
        assert_eq!(
            counted.models[0].total,
            crate::usage::Counters { requests: 1, input: 30, cached: 10, output: 6 }
        );
        let bodies = server.await.unwrap();
        assert_eq!(bodies[0]["max_tokens"], 50);
        assert_eq!(bodies[2]["max_completion_tokens"], 50);
        assert!(bodies[2].get("max_tokens").is_none());
        assert!(bodies[2].get("temperature").is_none());
    }

    /// Stop doit couper une requête sans réponse, puis un flux sans premier token.
    #[tokio::test]
    async fn stop_interrupts_a_silent_server() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        for headers in [None, Some("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n")] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buffer = vec![0u8; 8192];
                let _ = socket.read(&mut buffer).await;
                if let Some(headers) = headers {
                    socket.write_all(headers.as_bytes()).await.unwrap();
                }
                std::future::pending::<()>().await;
            });
            let client = ChatClient::from_url(format!("http://{address}"), reqwest::Client::new());
            let cancel = Arc::new(AtomicBool::new(false));
            let flag = cancel.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                flag.store(true, Ordering::Relaxed);
            });
            let params = ChatParams {
                temperature: 0.3,
                top_p: 0.9,
                max_tokens: 100,
                reasoning_effort: "none".into(),
                grammar: None,
            };
            let outcome = tokio::time::timeout(
                Duration::from_secs(5),
                client.stream_chat(&[], &[], &params, &cancel, &mut |_, _| {}),
            )
            .await;
            assert!(matches!(outcome, Ok(Err(LlmError::Cancelled))), "{outcome:?}");
            server.abort();
        }
    }

    #[test]
    fn api_urls_keep_their_own_version_prefix() {
        let http = reqwest::Client::new();
        let api = ChatClient::from_url("https://api.deepseek.com/".into(), http.clone());
        assert_eq!(api.chat_url, "https://api.deepseek.com/chat/completions");
        assert_eq!(api.idle_timeout(), STREAM_IDLE_TIMEOUT);
        let openai = ChatClient::from_url("https://api.openai.com/v1".into(), http.clone());
        assert_eq!(
            openai.chat_url,
            "https://api.openai.com/v1/chat/completions"
        );
        let local = ChatClient::new(18080, http);
        assert_eq!(local.chat_url, "http://127.0.0.1:18080/v1/chat/completions");
        assert_eq!(local.idle_timeout(), LOCAL_IDLE_TIMEOUT);
        let served = ChatClient::from_url("http://localhost:8000/v1".into(), reqwest::Client::new());
        assert_eq!(served.idle_timeout(), LOCAL_IDLE_TIMEOUT);
    }

    #[test]
    fn parses_reasoning_and_content() {
        let mut parser = SseParser::default();
        let mut content = String::new();
        let mut reasoning = String::new();
        let mut cb = |kind: DeltaKind, text: &str| match kind {
            DeltaKind::Content => content.push_str(text),
            DeltaKind::Reasoning => reasoning.push_str(text),
            DeltaKind::ToolCall => {}
        };
        parser
            .push_line(
                r#"data: {"choices":[{"delta":{"reasoning_content":"je réfléchis"}}]}"#,
                &mut cb,
            )
            .unwrap();
        parser
            .push_line(
                r#"data: {"choices":[{"delta":{"content":"Bonjour"}}]}"#,
                &mut cb,
            )
            .unwrap();
        let turn = parser.finish().unwrap();
        assert_eq!(reasoning, "je réfléchis");
        assert_eq!(content, "Bonjour");
        assert_eq!(turn.content.as_deref(), Some("Bonjour"));
        assert_eq!(turn.reasoning.as_deref(), Some("je réfléchis"));
    }

    #[test]
    fn rejects_empty_turn() {
        let parser = SseParser::default();
        assert!(parser.finish().is_err());
    }

    type Fed = (SseParser, Vec<(DeltaKind, String)>, Vec<Result<bool, LlmError>>);

    /// Feeds lines to a fresh parser; returns it with every (kind, text)
    /// passed to the callback and the result of each line.
    fn feed(lines: &[&str]) -> Fed {
        let mut parser = SseParser::default();
        let mut deltas = Vec::new();
        let mut results = Vec::new();
        {
            let mut cb = |kind: DeltaKind, text: &str| deltas.push((kind, text.to_string()));
            for line in lines {
                results.push(parser.push_line(line, &mut cb));
            }
        }
        (parser, deltas, results)
    }

    #[test]
    fn ignores_lines_without_data() {
        let (parser, deltas, results) = feed(&[
            "",
            ": keep-alive",
            "event: message",
            "id: 3",
            "data:",
            "data:    ",
            r#"{"choices":[{"delta":{"content":"x"}}]}"#,
        ]);
        assert!(results.iter().all(|r| matches!(r, Ok(false))));
        assert!(deltas.is_empty());
        assert!(parser.finish().is_err());
    }

    #[test]
    fn done_sentinel_ends_the_stream() {
        let (_, _, results) = feed(&["data: [DONE]", "data:[DONE]", "data:  [DONE]  "]);
        assert!(results.iter().all(|r| matches!(r, Ok(true))));
        // Only the exact sentinel counts.
        let (_, _, results) = feed(&["data: [done]"]);
        assert!(matches!(results[0], Err(LlmError::Parse(_))));
    }

    #[test]
    fn malformed_json_is_a_parse_error_naming_the_data() {
        let (_, deltas, results) = feed(&["data: {\"choices\": [", "data: not json"]);
        match &results[0] {
            Err(LlmError::Parse(msg)) => assert!(msg.ends_with(" — {\"choices\": ["), "{msg}"),
            other => panic!("{other:?}"),
        }
        assert!(matches!(&results[1], Err(LlmError::Parse(msg)) if msg.ends_with(" — not json")));
        assert!(deltas.is_empty());
    }

    #[test]
    fn error_payloads_become_stream_errors() {
        let (_, deltas, results) = feed(&[
            r#"data: {"error":{"message":"quota dépassé","code":429}}"#,
            r#"data: {"error":"surchargé"}"#,
            r#"data: {"error":{"code":500}}"#,
            r#"data: {"error":null,"choices":[{"delta":{"content":"x"}}]}"#,
            r#"data: {"error":{"message":"m"},"choices":[{"delta":{"content":"y"}}]}"#,
        ]);
        let messages: Vec<String> = results
            .iter()
            .map(|r| match r {
                Err(LlmError::Stream(msg)) => msg.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            messages,
            ["quota dépassé", "surchargé", "erreur inconnue", "erreur inconnue", "m"]
        );
        // An error line stops before any delta is read.
        assert!(deltas.is_empty());
    }

    #[test]
    fn reads_usage_from_every_provider_shape() {
        // OpenAI and llama.cpp nest the cached count.
        let (parser, _, _) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a"}}]}"#,
            r#"data: {"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":20,"total_tokens":120,"prompt_tokens_details":{"cached_tokens":64}}}"#,
        ]);
        let turn = parser.finish().unwrap();
        assert_eq!(turn.usage.prompt_tokens, 100);
        assert_eq!(turn.usage.completion_tokens, 20);
        assert_eq!(turn.usage.total_tokens, 120);
        assert_eq!(turn.usage.cached_tokens, 64);
        assert_eq!(turn.timings, None);
        assert_eq!(turn.finish_reason, None);

        // DeepSeek names it apart, and wins over the nested count.
        let (parser, _, _) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a"}}]}"#,
            r#"data: {"usage":{"prompt_tokens":7,"prompt_cache_hit_tokens":5,"prompt_tokens_details":{"cached_tokens":1}}}"#,
        ]);
        let turn = parser.finish().unwrap();
        assert_eq!(turn.usage.prompt_tokens, 7);
        assert_eq!(turn.usage.completion_tokens, 0);
        assert_eq!(turn.usage.total_tokens, 0);
        assert_eq!(turn.usage.cached_tokens, 5);

        // A null usage keeps the last one; a later usage replaces it whole.
        let (parser, _, _) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a"}}],"usage":{"total_tokens":9,"prompt_cache_hit_tokens":2}}"#,
            r#"data: {"choices":[{"delta":{"content":"b"}}],"usage":null}"#,
        ]);
        let turn = parser.finish().unwrap();
        assert_eq!(turn.usage.total_tokens, 9);
        assert_eq!(turn.usage.cached_tokens, 2);
        let (parser, _, _) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a"}}],"usage":{"total_tokens":9,"prompt_cache_hit_tokens":2}}"#,
            r#"data: {"usage":{"prompt_tokens":3}}"#,
        ]);
        let turn = parser.finish().unwrap();
        assert_eq!(turn.usage.prompt_tokens, 3);
        assert_eq!(turn.usage.total_tokens, 0);
        assert_eq!(turn.usage.cached_tokens, 0);
    }

    #[test]
    fn reads_llama_cpp_timings() {
        let (parser, _, results) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a"}}],"timings":{"prompt_n":3,"predicted_ms":7}}"#,
            r#"data: {"choices":[],"timings":"oops"}"#,
            r#"data: {"timings":null}"#,
        ]);
        assert!(results.iter().all(|r| matches!(r, Ok(false))));
        let turn = parser.finish().unwrap();
        assert_eq!(
            turn.timings,
            Some(Timings {
                cache_n: 0,
                prompt_n: 3,
                prompt_ms: 0.0,
                predicted_n: 0,
                predicted_ms: 7.0
            })
        );
        // No usage cached count: the timings' cache_n (0 here) fills it.
        assert_eq!(turn.usage.cached_tokens, 0);

        // usage.cached_tokens wins over timings.cache_n when non-zero.
        let (parser, _, _) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a"}}],"usage":{"prompt_cache_hit_tokens":2},"timings":{"cache_n":8}}"#,
        ]);
        assert_eq!(parser.finish().unwrap().usage.cached_tokens, 2);
    }

    #[test]
    fn records_the_last_finish_reason() {
        let (parser, deltas, results) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a"},"finish_reason":null}]}"#,
            r#"data: {"choices":[{"finish_reason":"length"}]}"#,
            r#"data: {"choices":[{"delta":{},"finish_reason":"stop"}]}"#,
            r#"data: {"choices":[{"delta":{"content":"b"}}]}"#,
            r#"data: {"choices":[{"finish_reason":42}]}"#,
            r#"data: {"choices":{"0":{"finish_reason":"x"}}}"#,
            r#"data: {"object":"chat.completion.chunk"}"#,
        ]);
        assert!(results.iter().all(|r| matches!(r, Ok(false))));
        assert_eq!(
            deltas,
            [
                (DeltaKind::Content, "a".to_string()),
                (DeltaKind::Content, "b".to_string())
            ]
        );
        let turn = parser.finish().unwrap();
        assert_eq!(turn.finish_reason.as_deref(), Some("stop"));
        assert_eq!(turn.content.as_deref(), Some("ab"));
    }

    #[test]
    fn streams_content_and_reasoning_in_order() {
        let (parser, deltas, _) = feed(&[
            r#"data: {"choices":[{"delta":{"role":"assistant","content":""}}]}"#,
            r#"data: {"choices":[{"delta":{"reasoning_content":"pen"}}]}"#,
            r#"data: {"choices":[{"delta":{"reasoning_content":"sons","content":null}}]}"#,
            r#"data: {"choices":[{"delta":{"reasoning_content":"","content":"Ré"}}]}"#,
            // Content then reasoning within one delta.
            r#"data: {"choices":[{"delta":{"content":"ponse","reasoning_content":"!"}}]}"#,
            // Only the first choice is read.
            r#"data: {"choices":[{"delta":{"content":"."}},{"delta":{"content":"ignoré"}}]}"#,
            // `reasoning` (OpenRouter's name) is not read.
            r#"data: {"choices":[{"delta":{"reasoning":"caché"}}]}"#,
            r#"data:{"choices":[{"delta":{"content":7}}]}"#,
        ]);
        assert_eq!(
            deltas,
            [
                (DeltaKind::Reasoning, "pen".to_string()),
                (DeltaKind::Reasoning, "sons".to_string()),
                (DeltaKind::Content, "Ré".to_string()),
                (DeltaKind::Content, "ponse".to_string()),
                (DeltaKind::Reasoning, "!".to_string()),
                (DeltaKind::Content, ".".to_string()),
            ]
        );
        let turn = parser.finish().unwrap();
        assert_eq!(turn.content.as_deref(), Some("Réponse."));
        assert_eq!(turn.reasoning.as_deref(), Some("pensons!"));
        assert!(turn.tool_calls.is_empty());
    }

    #[test]
    fn reasoning_alone_is_a_turn() {
        let (parser, _, _) = feed(&[r#"data: {"choices":[{"delta":{"reasoning_content":"r"}}]}"#]);
        let turn = parser.finish().unwrap();
        assert_eq!(turn.content, None);
        assert_eq!(turn.reasoning.as_deref(), Some("r"));
    }

    #[test]
    fn assembles_interleaved_tool_calls() {
        let (parser, deltas, results) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"Je regarde."}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"call_b","function":{"name":"read_file","arguments":""}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","function":{"name":"list_dir"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"autre","function":{"arguments":"{\"path\":"}},{"index":0,"function":{"arguments":"{}"}}]}}]}"#,
            // A repeated name is not reported again but still replaces the stored one.
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"function":{"name":"read_file2","arguments":"\"a.rs\"}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":1,"id":"","function":{"name":""}}]}}]}"#,
            r#"data: {"choices":[{"finish_reason":"tool_calls","delta":{}}]}"#,
            "data: [DONE]",
        ]);
        assert!(matches!(results.last(), Some(Ok(true))));
        assert_eq!(
            deltas,
            [
                (DeltaKind::Content, "Je regarde.".to_string()),
                (DeltaKind::ToolCall, "read_file".to_string()),
                (DeltaKind::ToolCall, "list_dir".to_string()),
            ]
        );
        let turn = parser.finish().unwrap();
        assert_eq!(turn.content.as_deref(), Some("Je regarde."));
        // Ordered by index, not by arrival.
        let calls: Vec<(&str, &str, &str)> = turn
            .tool_calls
            .iter()
            .map(|c| (c.id.as_str(), c.function.name.as_str(), c.function.arguments.as_str()))
            .collect();
        assert_eq!(
            calls,
            [
                ("call_a", "list_dir", "{}"),
                ("call_b", "read_file2", "{\"path\":\"a.rs\"}"),
            ]
        );
    }

    #[test]
    fn tool_calls_without_index_or_id_or_arguments() {
        let (parser, deltas, _) = feed(&[
            // No index: the position in the array stands in for it.
            r#"data: {"choices":[{"delta":{"tool_calls":[{"function":{"name":"a"}},{"function":{"name":"b","arguments":"  "}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"index":"x","function":{"arguments":"{\"k\":1}"}}]}}]}"#,
        ]);
        assert_eq!(
            deltas,
            [
                (DeltaKind::ToolCall, "a".to_string()),
                (DeltaKind::ToolCall, "b".to_string()),
            ]
        );
        let turn = parser.finish().unwrap();
        let calls: Vec<(&str, &str, &str)> = turn
            .tool_calls
            .iter()
            .map(|c| (c.id.as_str(), c.function.name.as_str(), c.function.arguments.as_str()))
            .collect();
        // Missing id: call_<index>. Blank arguments: an empty object.
        assert_eq!(calls, [("call_0", "a", "{\"k\":1}"), ("call_1", "b", "{}")]);
        assert_eq!(turn.content, None);
    }

    #[test]
    fn tool_calls_without_index_are_told_apart_by_id() {
        let (parser, _, _) = feed(&[
            r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"name":"x","arguments":"{\"n\":"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"a","function":{"arguments":"1}"}}]}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":[{"id":"b","function":{"name":"y","arguments":"{}"}}]}}]}"#,
        ]);
        let turn = parser.finish().unwrap();
        let calls: Vec<(&str, &str, &str)> = turn
            .tool_calls
            .iter()
            .map(|c| (c.id.as_str(), c.function.name.as_str(), c.function.arguments.as_str()))
            .collect();
        assert_eq!(calls, [("a", "x", "{\"n\":1}"), ("b", "y", "{}")]);
    }

    #[test]
    fn tool_call_without_name_fails_the_turn() {
        let (parser, deltas, results) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a","tool_calls":[{"index":2,"id":"c","function":{"arguments":"{}"}}]}}]}"#,
        ]);
        assert!(matches!(results[0], Ok(false)));
        assert_eq!(deltas, [(DeltaKind::Content, "a".to_string())]);
        match parser.finish() {
            Err(LlmError::Parse(msg)) => {
                assert_eq!(msg, "appel d'outil 2 sans nom (réponse tronquée ?)")
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn non_array_tool_calls_are_ignored() {
        let (parser, deltas, _) = feed(&[
            r#"data: {"choices":[{"delta":{"content":"a","tool_calls":null}}]}"#,
            r#"data: {"choices":[{"delta":{"tool_calls":{"index":0,"function":{"name":"x"}}}}]}"#,
        ]);
        assert_eq!(deltas, [(DeltaKind::Content, "a".to_string())]);
        assert!(parser.finish().unwrap().tool_calls.is_empty());
    }
}
