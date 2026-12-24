use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::calls::{Call, CallLog};
use crate::sessions::{ToolCall, Usage};

mod messages;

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
    #[error("model injoignable : {0}")]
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
    #[error("le model a refusé de répondre{0}")]
    Refused(String),
    #[error("Claude Code : {0}")]
    ClaudeCode(String),
    /// The plan of its account is used up, until `until` (epoch seconds) when known.
    #[error("Claude Code : {message}")]
    Limit { message: String, until: Option<i64> },
}

/// What servers say when the prompt is longer than their window.
const OVERFLOW: [&str; 9] = [
    "context limit",
    "context_length_exceeded",
    "exceed_context",
    "context length",
    "context size",
    "context window",
    "maximum context",
    "prompt is too long",
    "too many tokens",
];

fn overflows(text: &str) -> bool {
    let text = text.to_lowercase();
    OVERFLOW.iter().any(|sign| text.contains(sign))
}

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
        overflows(text)
    }

    /// Name of the failure, without what the server said. None: the user stopped.
    fn kind(&self) -> Option<String> {
        Some(match self {
            LlmError::Cancelled => return None,
            LlmError::Http(_) => "connection".into(),
            LlmError::Api { status, .. } => format!("http_{status}"),
            LlmError::Parse(_) => "invalid_response".into(),
            LlmError::Stream(_) => "stream_interrupted".into(),
            LlmError::Idle => "timeout".into(),
            LlmError::Refused(_) => "refusal".into(),
            LlmError::ClaudeCode(_) => "claude_code".into(),
            LlmError::Limit { .. } => "usage_limit".into(),
        })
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

fn has_image(message: &Value) -> bool {
    message["content"].as_array().is_some_and(|parts| parts.iter().any(|part| part["type"] == "image_url"))
}

/// The message with a word in place of each image.
fn without_images(message: &Value) -> Value {
    let mut message = message.clone();
    for part in message["content"].as_array_mut().into_iter().flatten() {
        if part["type"] == "image_url" {
            *part = json!({"type": "text", "text": "(image non transmise : ce modèle ne lit pas les images. read_image_text en donne le texte.)"});
        }
    }
    message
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
    /// Full URL requests go to.
    chat_url: String,
    /// It speaks the Messages format, not chat completions.
    messages: bool,
    kept: Arc<Mutex<messages::Kept>>,
    api_key: Option<String>,
    /// Sent with every request, on top of the key.
    headers: HeaderMap,
    model: Option<String>,
    local: bool,
    /// Parameters this endpoint rejected, left out of the following requests.
    rejected: Arc<Mutex<HashSet<&'static str>>>,
    /// Where the tokens of each call are counted, for an API connection.
    meter: Option<Arc<Meter>>,
    /// Where each call is written down, for the tools that follow them.
    log: Option<Arc<CallLog>>,
}

/// The API connection a client answers for, and the folder of its usage file.
#[derive(Debug)]
pub struct Meter {
    pub data_dir: std::path::PathBuf,
    pub profile: String,
    /// Conversation the calls belong to, for its own count.
    pub session: Option<String>,
}

/// The headers of an API connection: its own, and its key as a bearer token
/// unless one of them carries it (Azure wants it in `api-key`).
pub fn connection_headers(
    own: &std::collections::BTreeMap<String, String>,
    key: &str,
    conversation: &str,
) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    let mut add = |name: &str, value: String| {
        let invalid = || format!("En-tête « {name} » invalide : vérifie son nom et sa valeur dans la connexion.");
        let mut value = HeaderValue::from_str(&value).map_err(|_| invalid())?;
        // Kept out of the debug output: any of them may be a secret.
        value.set_sensitive(true);
        headers.insert(HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid())?, value);
        Ok::<_, String>(())
    };
    let mut own_key = false;
    for (name, value) in own.iter().map(|(name, value)| (name.trim(), value.trim())) {
        if name.is_empty() || value.is_empty() {
            continue;
        }
        own_key |= value.contains("{key}") || name.eq_ignore_ascii_case("authorization");
        add(name, value.replace("{key}", key).replace("{conversation}", conversation))?;
    }
    if !own_key && !key.is_empty() {
        add("authorization", format!("Bearer {key}"))?;
    }
    Ok(headers)
}

impl ChatClient {
    pub fn new(port: u16, http: reqwest::Client) -> Self {
        Self {
            http,
            base_url: format!("http://127.0.0.1:{port}"),
            chat_url: format!("http://127.0.0.1:{port}/v1/chat/completions"),
            messages: false,
            kept: Arc::default(),
            api_key: None,
            headers: HeaderMap::new(),
            model: None,
            local: true,
            rejected: Arc::default(),
            meter: None,
            log: None,
        }
    }

    pub fn from_url(base_url: String, http: reqwest::Client) -> Self {
        // An API base URL already carries its version prefix ("…/v1").
        let base_url = base_url.trim_end_matches('/').to_string();
        Self {
            http,
            chat_url: format!("{base_url}/chat/completions"),
            messages: false,
            kept: Arc::default(),
            base_url,
            api_key: None,
            headers: HeaderMap::new(),
            model: None,
            local: false,
            rejected: Arc::default(),
            meter: None,
            log: None,
        }
    }

    /// Client of an API connection, whose tokens are counted on it and on the
    /// conversation.
    pub fn for_profile(
        profile: &crate::config::ApiProfile,
        http: reqwest::Client,
        data_dir: &std::path::Path,
        session: &str,
    ) -> Result<Self, String> {
        if profile.base_url.is_empty() || profile.model.is_empty() {
            return Err("Le profil API est incomplet : renseigne l'URL et le model dans les réglages.".into());
        }
        let key = if profile.api_key.is_empty() {
            std::env::var("AGION_API_KEY").unwrap_or_default()
        } else {
            profile.api_key.clone()
        };
        let mut headers = connection_headers(&profile.headers, &key, session)?;
        let mut client = Self::from_url(profile.base_url.clone(), http);
        if profile.messages_api {
            headers.entry("anthropic-version").or_insert(HeaderValue::from_static(messages::VERSION));
            client.chat_url = format!("{}/messages", client.base_url);
            client.messages = true;
        }
        Ok(client
            .with_headers(headers)
            .with_model(Some(profile.model.clone()))
            .with_meter(Meter {
                data_dir: data_dir.to_path_buf(),
                profile: profile.id.clone(),
                session: Some(session.to_string()),
            }))
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn with_api_key(mut self, key: Option<String>) -> Self {
        self.api_key = key;
        self
    }

    pub fn with_headers(mut self, headers: HeaderMap) -> Self {
        self.headers = headers;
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

    /// Writes down every call of this client, whatever the model.
    pub fn with_log(mut self, log: CallLog) -> Self {
        self.log = Some(Arc::new(log));
        self
    }

    /// Writes down a call that ended, unless the user stopped it.
    fn log(&self, params: &ChatParams, auxiliary: bool, started: Instant, first_token: Option<Duration>, outcome: Result<Usage, &LlmError>) {
        let Some(log) = &self.log else { return };
        let outcome = match outcome {
            Ok(usage) => Ok(usage),
            Err(error) => match error.kind() {
                Some(kind) => Err(kind),
                None => return,
            },
        };
        log.record(Call {
            effort: self.sent_effort(params),
            auxiliary,
            duration: started.elapsed(),
            first_token,
            outcome,
        });
    }

    /// The effort the requests carry: none once the service refused it.
    fn sent_effort<'a>(&self, params: &'a ChatParams) -> Option<&'a str> {
        let rejected = self.rejected.lock().unwrap_or_else(|e| e.into_inner());
        let effort = params.reasoning_effort.as_str();
        let field = if self.messages { "effort" } else { "reasoning_effort" };
        let refused = rejected.contains(field) || effort == "none" && rejected.contains("none");
        (!refused).then_some(effort)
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
        let request = request.headers(self.headers.clone());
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
        let started = Instant::now();
        let answer = self.whole_answer(messages, tools, params).await;
        self.log(params, true, started, None, answer.as_ref().map(|(usage, ..)| *usage));
        let (usage, content, cut) = answer?;
        self.count(usage);
        match content.trim() {
            "" => Err(LlmError::Parse("réponse de résumé vide".into())),
            content => Ok((content.to_string(), cut)),
        }
    }

    async fn whole_answer(
        &self,
        messages: &[Value],
        tools: &[Value],
        params: &ChatParams,
    ) -> Result<(Usage, String, bool), LlmError> {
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
            if self.drop_refused(status, &body, messages, &params.reasoning_effort) {
                continue;
            }
            let (body, _) = crate::tools::truncate_chars(body.trim(), 1200);
            return Err(LlmError::Api { status, body, retry_after: None });
        };
        let value: Value = resp
            .json()
            .await
            .map_err(|e| LlmError::Parse(e.to_string()))?;
        let (usage, (content, cut)) = if self.messages {
            (messages::usage(&value["usage"], Usage::default()), messages::whole_answer(&value))
        } else {
            let choice = &value["choices"][0];
            let content = choice["message"]["content"].as_str().unwrap_or_default().to_string();
            (parse_usage(&value["usage"]), (content, choice["finish_reason"] == "length"))
        };
        Ok((usage, content, cut))
    }

    /// A refusal naming an optional parameter: drop it and ask again. True when
    /// the parameter was newly left out, so the request is worth sending again.
    fn drop_rejected(&self, status: u16, body: &str, effort: &str) -> bool {
        if self.messages {
            return status == 400 && self.drop_rejected_message(body);
        }
        // Services without a "none" level do not always name the field.
        let unnamed = (effort == "none" && !overflows(body)).then_some("reasoning_effort");
        matches!(status, 400 | 422)
            && !self.local
            && rejected_param(body).or(unnamed).is_some_and(|param| {
                // Only that level is refused: a sub-agent shares this list, and
                // must not take the effort of the conversation away.
                let param = if effort == "none" && param == "reasoning_effort" { "none" } else { param };
                self.rejected
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .insert(param)
            })
    }

    /// Like `drop_rejected`, and leaves out the images too: many models read
    /// none, and few services say which.
    /// shortcut: forgotten at the next message, which is refused once again for
    /// free; keep it by model if that wait shows.
    fn drop_refused(&self, status: u16, body: &str, messages: &[Value], effort: &str) -> bool {
        let images = !overflows(body) && !matches!(status, 401 | 402 | 403 | 408 | 429) && messages.iter().any(has_image);
        let leave_out = || self.rejected.lock().unwrap_or_else(|e| e.into_inner()).insert("images");
        images && body.to_lowercase().contains("image") && leave_out()
            || self.drop_rejected(status, body, effort)
            // Refused without a reason: the images are the likeliest one left.
            || images && matches!(status, 400 | 404 | 415 | 422) && leave_out()
    }

    fn drop_rejected_message(&self, body: &str) -> bool {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        // Its thoughts only hold in the very conversation they came from: a
        // reminder since removed, a compaction. All of them go, or none.
        if (body.contains("thinking") || body.contains("signature")) && !kept.is_empty() {
            kept.clear();
            return true;
        }
        let named = ["thinking", "effort"].into_iter().find(|param| body.contains(param));
        let param = named.or(body.contains("output_config").then_some("effort"));
        param.is_some_and(|param| self.rejected.lock().unwrap_or_else(|e| e.into_inner()).insert(param))
    }

    fn chat_body(&self, messages: &[Value], tools: &[Value], params: &ChatParams) -> Value {
        let rejected = self.rejected.lock().unwrap_or_else(|e| e.into_inner());
        let bare: Vec<Value>;
        let messages = if rejected.contains("images") {
            bare = messages.iter().map(without_images).collect();
            &bare
        } else {
            messages
        };
        if self.messages {
            let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            return messages::request(self.model.as_deref(), messages, tools, params, &rejected, &kept);
        }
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
        // "none" is sent too: left out, many services think by default.
        let refused = rejected.contains("reasoning_effort")
            || params.reasoning_effort == "none" && rejected.contains("none");
        if self.local || !refused {
            body["reasoning_effort"] = json!(params.reasoning_effort);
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
        let started = Instant::now();
        let mut first_token = None;
        let turn = self
            .read_stream(messages, tools, params, cancel, &mut |kind, text| {
                first_token.get_or_insert_with(|| started.elapsed());
                on_delta(kind, text);
            })
            .await;
        self.log(params, false, started, first_token, turn.as_ref().map(|turn| turn.usage));
        // An answer cut short carries no count: only finished calls are metered.
        if let Ok(turn) = &turn {
            self.count(turn.usage);
        }
        turn
    }

    async fn read_stream(
        &self,
        messages: &[Value],
        tools: &[Value],
        params: &ChatParams,
        cancel: &AtomicBool,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) -> Result<AssistantTurn, LlmError> {
        let resp = self.open_stream(messages, tools, params, cancel).await?;
        let mut stream = resp.bytes_stream();
        let mut parser = SseParser { messages: self.messages, ..Default::default() };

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
        if let Some((id, answer)) = parser.to_keep() {
            self.kept.lock().unwrap_or_else(|e| e.into_inner()).insert(id, answer);
        }
        parser.finish()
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
            if self.drop_refused(status, &body, messages, &params.reasoning_effort) {
                continue;
            }
            let (mut body, _) = crate::tools::truncate_chars(body.trim(), 1200);
            if status == 400 && body.contains("reasoning_content") {
                body.push_str(
                    "\nCe model veut relire son thinking : active « Renvoyer le thinking au model » dans le profil API.",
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
    /// The events are those of the Messages format.
    messages: bool,
    /// Its blocks as received, empty in the other format.
    blocks: BTreeMap<usize, Value>,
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
        if self.messages {
            return self.push_event(&value, on_delta);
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
        // Two names for the same field, depending on the service; one of them
        // when both come.
        let named = ["reasoning_content", "reasoning"].map(|name| &delta[name]);
        if let Some(text) = named.into_iter().find(|text| text.as_str().is_some_and(|text| !text.is_empty())) {
            push_text(&mut self.reasoning, DeltaKind::Reasoning, text, on_delta);
        }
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
                "réponse vide du model (context dépassé ou template invalide ?)".into(),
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
        cache_write_tokens: 0,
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
mod tests;
