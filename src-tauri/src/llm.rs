use futures_util::StreamExt;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::calls::{Call, CallLog};
use crate::config::Program;
use crate::sessions::{ToolCall, Usage};

mod looping;
mod messages;
mod responses;
mod stream;
pub use looping::LOOPED;
use stream::*;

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
    /// The connection `name` has no API key. `page`: where the settings keep it.
    #[error(
        "Il manque l'API key de « {name} » : colle-la dans Réglages, « {page} », puis relance."
    )]
    NoKey { name: String, page: &'static str },
    #[error("L'API key de « {name} » est refusée : elle est fausse, expirée ou supprimée. Remplace-la dans Réglages, « {page} », puis relance. Réponse du service : {body}")]
    BadKey {
        name: String,
        page: &'static str,
        body: String,
    },
    #[error("réponse du serveur invalide : {0}")]
    Parse(String),
    #[error("flux interrompu : {0}")]
    Stream(String),
    #[error("flux interrompu : délai dépassé sans nouveau token")]
    Idle,
    #[error("le model a refusé de répondre{0}")]
    Refused(String),
    /// An agent of this computer failed.
    #[error("{name} : {1}", name = .0.name())]
    Program(Program, String),
    /// The plan of its account is used up, until `until` (epoch seconds) when known.
    #[error("{} : {message}", .program.name())]
    Limit {
        program: Program,
        message: String,
        until: Option<i64>,
    },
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

/// What services say when the plan is used up, not when requests come too fast.
const PLAN_OVER: [&str; 5] = [
    "usage limit",
    "weekly limit",
    "monthly limit",
    "daily limit",
    "per-day",
];
/// Seconds: a service that asks to wait longer is not just busy.
const LONG_WAIT: u64 = 120;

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
            _ if self.is_used_up() => 0,
            LlmError::Api {
                status: 408 | 429 | 500 | 502 | 503 | 529,
                ..
            } => 5,
            // Each try may write for minutes before it breaks again.
            LlmError::Stream(_) => 2,
            // Already five minutes of silence.
            LlmError::Idle => 1,
            _ => 0,
        }
    }

    /// The plan or the credit behind the key is used up: asking again in a few
    /// seconds gives the same answer, another service may still do the work.
    pub fn is_used_up(&self) -> bool {
        match self {
            LlmError::Limit { .. } | LlmError::Api { status: 402, .. } => true,
            LlmError::Api {
                status: 429,
                body,
                retry_after,
            } => {
                let body = body.to_lowercase();
                let says = |signs: &[&str]| signs.iter().any(|sign| body.contains(sign));
                says(&["insufficient_quota", "billing"])
                    || match retry_after {
                        Some(seconds) => *seconds > LONG_WAIT,
                        None => says(&PLAN_OVER),
                    }
            }
            _ => false,
        }
    }

    /// When a used up plan comes back, in epoch seconds, if the service said so.
    pub fn back_at(&self) -> Option<i64> {
        let now = jiff::Timestamp::now().as_second();
        match self {
            LlmError::Limit { until, .. } => *until,
            LlmError::Api {
                retry_after: Some(seconds),
                ..
            } => Some(now.saturating_add(i64::try_from(*seconds).ok()?)),
            // Written in the message: « Your limit resets at 2027-01-05T22:07:13.075Z. »
            LlmError::Api { body, .. } => body
                .split(|c: char| !c.is_ascii_alphanumeric() && !"-:.+".contains(c))
                .filter_map(|word| word.trim_matches('.').parse::<jiff::Timestamp>().ok())
                .map(|date| date.as_second())
                .find(|&date| date > now),
            _ => None,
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
            LlmError::NoKey { .. } => "missing_key".into(),
            LlmError::BadKey { .. } => "http_401".into(),
            LlmError::Parse(_) => "invalid_response".into(),
            LlmError::Stream(_) => "stream_interrupted".into(),
            LlmError::Idle => "timeout".into(),
            LlmError::Refused(_) => "refusal".into(),
            LlmError::Program(program, _) => program.id().replace('-', "_"),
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

/// Parameters some OpenAI-compatible servers refuse.
const OPTIONAL_PARAMS: [&str; 7] = [
    "max_tokens",
    "reasoning_effort",
    "temperature",
    "top_p",
    "stream_options",
    "prompt_cache_key",
    "cache_control",
];

/// Header that keeps a conversation on the server which holds it in its cache,
/// where the service spreads the requests over many. The other services that
/// have one get it from the headers of their connection.
const STICKY_HEADERS: [(&str, &str); 3] = [
    ("openrouter.ai", "x-session-id"),
    ("ai-gateway.vercel.sh", "x-session-affinity"),
    // Its subscription refuses a request without it.
    ("//opencode.ai/", "x-opencode-session"),
];

fn rejected_param(error_body: &str) -> Option<&'static str> {
    OPTIONAL_PARAMS
        .into_iter()
        .find(|param| error_body.contains(param))
}

fn has_image(message: &Value) -> bool {
    message["content"]
        .as_array()
        .is_some_and(|parts| parts.iter().any(|part| part["type"] == "image_url"))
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

fn without_reasoning(message: &Value) -> Value {
    let mut message = message.clone();
    message
        .as_object_mut()
        .map(|fields| fields.remove("reasoning_content"));
    message
}

/// Marks what the service must keep in its cache: the instructions, the end of
/// the previous request, where it finds what it already read, and that of this one.
fn mark_cache(messages: &[Value]) -> Vec<Value> {
    let mut messages = messages.to_vec();
    let is = |role: &'static str| move |message: &Value| message["role"] == role;
    let rules = messages.iter().position(is("system"));
    let previous = messages
        .iter()
        .rposition(is("assistant"))
        .and_then(|answer| answer.checked_sub(1));
    for at in [rules, previous, messages.len().checked_sub(1)]
        .into_iter()
        .flatten()
    {
        let content = &mut messages[at]["content"];
        if let Some(text) = content.as_str() {
            *content = json!([{"type": "text", "text": text}]);
        }
        let texts = content.as_array_mut().into_iter().flatten();
        // A mark on an empty text is refused.
        let mut written = texts.filter(|part| {
            part["text"]
                .as_str()
                .is_some_and(|text| !text.trim().is_empty())
        });
        if let Some(part) = written.next_back() {
            part["cache_control"] = json!({"type": "ephemeral"});
        }
    }
    messages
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

/// How a service wants its requests, and words its answers.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Format {
    #[default]
    Chat,
    Messages,
    Responses,
}

#[derive(Clone)]
pub struct ChatClient {
    http: reqwest::Client,
    pub base_url: String,
    /// Full URL requests go to.
    chat_url: String,
    format: Format,
    kept: Arc<Mutex<messages::Kept>>,
    api_key: Option<String>,
    /// Sent with every request, on top of the key.
    headers: HeaderMap,
    model: Option<String>,
    local: bool,
    /// Name of the conversation for the service, which sends its requests to the
    /// server that already read it. None on this computer.
    cache_key: Option<String>,
    /// Its cache only holds what the requests mark.
    marks: bool,
    /// Parameters this endpoint rejected, left out of the following requests.
    rejected: Arc<Mutex<HashSet<&'static str>>>,
    /// Its name, and the page of the settings that keeps its key.
    connection: Option<(String, &'static str)>,
    /// Where the tokens of each call are counted, for an API connection.
    meter: Option<Arc<Meter>>,
    /// Where each call is written down, for the tools that follow them.
    log: Option<Arc<CallLog>>,
    /// The last request of the conversation itself, for `kv.rs`.
    last: Arc<Mutex<Option<Value>>>,
    /// The same one, where the cache must be asked for, for `warm.rs`.
    asked: Arc<Mutex<Option<Asked>>>,
}

/// A request that can be sent again, and when it was.
#[derive(Clone)]
struct Asked {
    at: i64,
    messages: Vec<Value>,
    tools: Vec<Value>,
    params: ChatParams,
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
    if own
        .values()
        .map(String::as_str)
        .chain([key])
        .any(crate::vault::is_closed)
    {
        return Err(format!("Connexion impossible : {}", crate::vault::LOCKED));
    }
    let mut headers = HeaderMap::new();
    let mut add = |name: &str, value: String| {
        let invalid = || {
            format!("En-tête « {name} » invalide : vérifie son nom et sa valeur dans la connexion.")
        };
        let mut value = HeaderValue::from_str(&value).map_err(|_| invalid())?;
        // Kept out of the debug output: any of them may be a secret.
        value.set_sensitive(true);
        headers.insert(
            HeaderName::from_bytes(name.as_bytes()).map_err(|_| invalid())?,
            value,
        );
        Ok::<_, String>(())
    };
    let mut own_key = false;
    for (name, value) in own.iter().map(|(name, value)| (name.trim(), value.trim())) {
        if name.is_empty() || value.is_empty() {
            continue;
        }
        own_key |= value.contains("{key}") || name.eq_ignore_ascii_case("authorization");
        add(
            name,
            value
                .replace("{key}", key)
                .replace("{conversation}", conversation),
        )?;
    }
    if !own_key && !key.is_empty() {
        add("authorization", format!("Bearer {key}"))?;
    }
    Ok(headers)
}

/// The service answered that way for want of a key: none was sent with `headers`.
/// Asked after its answer only, as some services need no key.
pub fn lacks_key(status: u16, body: &str, headers: &HeaderMap) -> bool {
    let about_key = match status {
        401 | 403 => true,
        400 => ["api key", "api_key", "apikey", "api-key"]
            .iter()
            .any(|word| body.to_lowercase().contains(word)),
        _ => false,
    };
    let carries = |(name, value): (&HeaderName, &HeaderValue)| {
        !value.is_empty()
            && ["auth", "key", "token"]
                .iter()
                .any(|word| name.as_str().contains(word))
    };
    about_key && !headers.iter().any(carries)
}

impl ChatClient {
    pub fn new(port: u16, http: reqwest::Client) -> Self {
        Self {
            http,
            base_url: format!("http://127.0.0.1:{port}"),
            chat_url: format!("http://127.0.0.1:{port}/v1/chat/completions"),
            format: Format::Chat,
            kept: Arc::default(),
            api_key: None,
            headers: HeaderMap::new(),
            model: None,
            local: true,
            cache_key: None,
            marks: false,
            rejected: Arc::default(),
            connection: None,
            meter: None,
            log: None,
            last: Arc::default(),
            asked: Arc::default(),
        }
    }

    pub fn from_url(base_url: String, http: reqwest::Client) -> Self {
        // An API base URL already carries its version prefix ("…/v1").
        let base_url = base_url.trim_end_matches('/').to_string();
        Self {
            http,
            chat_url: format!("{base_url}/chat/completions"),
            format: Format::Chat,
            kept: Arc::default(),
            base_url,
            api_key: None,
            headers: HeaderMap::new(),
            model: None,
            local: false,
            cache_key: None,
            marks: false,
            rejected: Arc::default(),
            connection: None,
            meter: None,
            log: None,
            last: Arc::default(),
            asked: Arc::default(),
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
            return Err(
                "Le profil API est incomplet : renseigne l'URL et le model dans les réglages."
                    .into(),
            );
        }
        let key = if profile.api_key.is_empty() {
            std::env::var("AGION_API_KEY").unwrap_or_default()
        } else {
            profile.api_key.clone()
        };
        let mut own = profile.headers.clone();
        // The Messages address of Anthropic takes no bearer token.
        if profile.base_url.contains("//api.anthropic.com")
            && !own.values().any(|value| value.contains("{key}"))
        {
            own.insert("x-api-key".into(), "{key}".into());
        }
        let mut headers = connection_headers(&own, &key, session)?;
        let sticky = STICKY_HEADERS
            .iter()
            .find(|(host, _)| profile.base_url.contains(host));
        if let (Some((_, name)), Ok(value)) = (sticky, HeaderValue::from_str(session)) {
            headers.entry(*name).or_insert(value);
        }
        let mut client = Self::from_url(profile.base_url.clone(), http);
        if !profile.is_local() {
            client.cache_key = Some(session.to_string()).filter(|session| !session.is_empty());
            client.marks = profile.marks_cache();
        }
        if profile.speaks_messages() {
            headers
                .entry("anthropic-version")
                .or_insert(HeaderValue::from_static(messages::VERSION));
            client.chat_url = format!("{}/messages", client.base_url);
            client.format = Format::Messages;
        } else if profile.responses_api {
            client.chat_url = format!("{}/responses", client.base_url);
            client.format = Format::Responses;
        }
        // A provider and an API are not on the same page of the settings.
        let page = if profile.models.is_some() {
            "Providers"
        } else {
            "Models"
        };
        client.connection = Some((profile.name.clone(), page));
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
    fn log(
        &self,
        params: &ChatParams,
        auxiliary: bool,
        started: Instant,
        first_token: Option<Duration>,
        outcome: Result<Usage, &LlmError>,
    ) {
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
        let field = if self.format == Format::Messages {
            "effort"
        } else {
            "reasoning_effort"
        };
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

    /// Remembers what the next request of the conversation will start with.
    pub fn keep_request(&self, messages: &[Value], tools: &[Value], params: &ChatParams) {
        let mut body = self.chat_body(messages, tools, params);
        if let Some(fields) = body.as_object_mut() {
            fields.remove("stream");
            fields.remove("stream_options");
            // Only the reading matters, and it refuses a grammar with tools.
            fields.remove("grammar");
        }
        *self.last.lock().unwrap_or_else(|e| e.into_inner()) = Some(body);
    }

    pub fn last_request(&self) -> Option<Value> {
        self.last.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Remembers a request of the conversation, when its service only caches what
    /// is marked. The automatic caches are not kept alive.
    pub fn keep_asked(&self, messages: &[Value], tools: &[Value], params: &ChatParams) {
        if self.format != Format::Messages && !self.marks {
            return;
        }
        *self.asked.lock().unwrap_or_else(|e| e.into_inner()) = Some(Asked {
            at: crate::sessions::now_ms(),
            messages: messages.to_vec(),
            tools: tools.to_vec(),
            params: params.clone(),
        });
    }

    /// When the request `read_again` sends was first sent.
    pub fn asked_at(&self) -> Option<i64> {
        let asked = self.asked.lock().unwrap_or_else(|e| e.into_inner());
        asked.as_ref().map(|asked| asked.at)
    }

    /// Sends the last request again for a single token: the service reads it from
    /// its cache, which starts a new life.
    pub async fn read_again(&self) -> Result<Usage, LlmError> {
        let asked = self.asked.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut asked = asked.ok_or_else(|| LlmError::Parse("aucune requête à relire".into()))?;
        asked.params.max_tokens = 1;
        let started = Instant::now();
        let answer = self
            .whole_answer(&asked.messages, &asked.tools, &asked.params)
            .await;
        let usage = answer.as_ref().map(|(usage, ..)| *usage);
        self.log(&asked.params, true, started, None, usage);
        let (usage, ..) = answer?;
        self.count(usage);
        Ok(usage)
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

    /// What a refusal of the service means for the user.
    fn refusal(&self, status: u16, body: String, retry_after: Option<u64>) -> LlmError {
        match self.connection.clone() {
            Some((name, page)) if lacks_key(status, &body, &self.headers) => {
                LlmError::NoKey { name, page }
            }
            Some((name, page)) if status == 401 => LlmError::BadKey { name, page, body },
            _ => LlmError::Api {
                status,
                body,
                retry_after,
            },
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
        self.log(
            params,
            true,
            started,
            None,
            answer.as_ref().map(|(usage, ..)| *usage),
        );
        let (usage, content, cut) = answer?;
        self.count(usage);
        match content.trim() {
            "" => Err(LlmError::Parse("réponse de résumé vide".into())),
            content => Ok((content.to_string(), cut)),
        }
    }

    /// Asks for one word, to know whether the service takes the key and the model.
    /// The answer may be empty: a model that thinks first has no room left for it.
    pub async fn ping(&self) -> Result<(), LlmError> {
        let params = ChatParams {
            temperature: 0.0,
            top_p: 1.0,
            max_tokens: 16,
            reasoning_effort: "none".into(),
            grammar: None,
        };
        let messages = [json!({"role": "user", "content": "Réponds seulement : ok"})];
        let (usage, content, _) = self.whole_answer(&messages, &[], &params).await?;
        self.count(usage);
        // Some services put their error in an answer said to be fine.
        if content.trim().is_empty() && usage.completion_tokens == 0 {
            return Err(LlmError::Parse("aucune réponse du model".into()));
        }
        Ok(())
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
            return Err(self.refusal(status, body, None));
        };
        let value: Value = resp
            .json()
            .await
            .map_err(|e| LlmError::Parse(e.to_string()))?;
        let (usage, (content, cut)) = if self.format == Format::Messages {
            (
                messages::usage(&value["usage"], Usage::default()),
                messages::whole_answer(&value),
            )
        } else if self.format == Format::Responses {
            (
                responses::usage(&value["usage"]),
                responses::whole_answer(&value),
            )
        } else {
            let choice = &value["choices"][0];
            let content = choice["message"]["content"]
                .as_str()
                .unwrap_or_default()
                .to_string();
            (
                parse_usage(&value["usage"]),
                (content, choice["finish_reason"] == "length"),
            )
        };
        Ok((usage, content, cut))
    }

    /// A refusal naming an optional parameter: drop it and ask again. True when
    /// the parameter was newly left out, so the request is worth sending again.
    fn drop_rejected(&self, status: u16, body: &str, effort: &str) -> bool {
        if self.format == Format::Messages {
            return status == 400 && self.drop_rejected_message(body);
        }
        if self.format == Format::Responses {
            return matches!(status, 400 | 422)
                && !overflows(body)
                && self.drop_rejected_response(body, effort);
        }
        // Services without a "none" level do not always name the field.
        let unnamed = (effort == "none" && !overflows(body)).then_some("reasoning_effort");
        matches!(status, 400 | 422)
            && !self.local
            && rejected_param(body).or(unnamed).is_some_and(|param| {
                // Only that level is refused: a sub-agent shares this list, and
                // must not take the effort of the conversation away.
                let param = if effort == "none" && param == "reasoning_effort" {
                    "none"
                } else {
                    param
                };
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
        let images = !overflows(body)
            && !matches!(status, 401 | 402 | 403 | 408 | 429)
            && messages.iter().any(has_image);
        let leave_out = || {
            self.rejected
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert("images")
        };
        images && body.to_lowercase().contains("image") && leave_out()
            || self.drop_reasoning(status, body, messages)
            || self.drop_rejected(status, body, effort)
            || self.drop_cache_hints(status, body)
            // Refused without a reason: the images are the likeliest one left.
            || images && matches!(status, 400 | 404 | 415 | 422) && leave_out()
    }

    /// Refused without a reason: what was only there for the cache goes first.
    fn drop_cache_hints(&self, status: u16, body: &str) -> bool {
        if !matches!(status, 400 | 422) || self.format == Format::Messages || overflows(body) {
            return false;
        }
        let mut rejected = self.rejected.lock().unwrap_or_else(|e| e.into_inner());
        let key = self.cache_key.is_some() && rejected.insert("prompt_cache_key");
        let marks = self.marks && rejected.insert("cache_control");
        key || marks
    }

    /// The service does not know the field. DeepSeek also names it, to ask for it.
    fn drop_reasoning(&self, status: u16, body: &str, messages: &[Value]) -> bool {
        matches!(status, 400 | 422)
            && !self.local
            && self.format == Format::Chat
            && body.contains("reasoning_content")
            && !body.contains("passed back")
            && messages
                .iter()
                .any(|message| message.get("reasoning_content").is_some())
            && self
                .rejected
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert("reasoning_content")
    }

    fn drop_rejected_response(&self, body: &str, effort: &str) -> bool {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        if body.contains("encrypted") && !kept.is_empty() {
            kept.clear();
            return true;
        }
        let mut rejected = self.rejected.lock().unwrap_or_else(|e| e.into_inner());
        responses::refused(body, effort)
            .into_iter()
            .any(|param| rejected.insert(param))
    }

    fn drop_rejected_message(&self, body: &str) -> bool {
        let mut kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
        // Its thoughts only hold in the very conversation they came from: a
        // reminder since removed, a compaction. All of them go, or none.
        if (body.contains("thinking") || body.contains("signature")) && !kept.is_empty() {
            kept.clear();
            return true;
        }
        let named = ["thinking", "effort"]
            .into_iter()
            .find(|param| body.contains(param));
        let param = named.or(body.contains("output_config").then_some("effort"));
        param.is_some_and(|param| {
            self.rejected
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(param)
        })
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
        if self.format == Format::Responses {
            let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            return responses::request(
                self.model.as_deref(),
                messages,
                tools,
                params,
                self.cache_key.as_deref(),
                &rejected,
                &kept,
            );
        }
        if self.format == Format::Messages {
            let kept = self.kept.lock().unwrap_or_else(|e| e.into_inner());
            return messages::request(
                self.model.as_deref(),
                messages,
                tools,
                params,
                &rejected,
                &kept,
            );
        }
        let mut body = json!({"messages": messages, "stream": true});
        if rejected.contains("reasoning_content") {
            body["messages"] = messages.iter().map(without_reasoning).collect();
        }
        if let Some(sent) = body["messages"]
            .as_array()
            .filter(|_| self.marks && !rejected.contains("cache_control"))
        {
            body["messages"] = json!(mark_cache(sent));
        }
        if let Some(key) = self
            .cache_key
            .as_ref()
            .filter(|_| !rejected.contains("prompt_cache_key"))
        {
            body["prompt_cache_key"] = json!(key);
        }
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
        self.log(
            params,
            false,
            started,
            first_token,
            turn.as_ref().map(|turn| turn.usage),
        );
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
        let mut parser = SseParser {
            format: self.format,
            ..Default::default()
        };

        let mut watch = looping::LoopWatch::default();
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
                    let (part, text) = parser.writing();
                    if !parser.ended && watch.is_looping(part, text) {
                        parser.cut_looping();
                        break;
                    }
                }
            }
        }

        // A server that dies closes the connection like one that has finished.
        if !parser.ended {
            return Err(LlmError::Stream(
                "connexion fermée avant la fin de la réponse".into(),
            ));
        }
        let to_keep = match self.format {
            Format::Responses => parser.thoughts_to_keep(),
            _ => parser.to_keep(),
        };
        if let Some((id, answer)) = to_keep {
            self.kept
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, answer);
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
            if let Some(meter) = &self.meter {
                let told = |at| crate::usage::quota::of_headers(resp.headers(), at);
                crate::usage::quota::note(&meter.data_dir, &meter.profile, told);
            }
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
            return Err(self.refusal(status, body, retry_after));
        }
    }
}

#[cfg(test)]
mod tests;
