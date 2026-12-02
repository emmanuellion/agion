use futures_util::StreamExt;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::sessions::{ToolCall, Usage};

const STREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, thiserror::Error)]
pub enum LlmError {
    #[error("génération annulée")]
    Cancelled,
    #[error("serveur llama injoignable : {0}")]
    Http(String),
    #[error("le serveur a répondu {status} : {body}")]
    Api { status: u16, body: String },
    #[error("réponse du serveur invalide : {0}")]
    Parse(String),
    #[error("flux interrompu : {0}")]
    Stream(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaKind {
    Content,
    Reasoning,
}

#[derive(Debug, Clone, Default)]
pub struct AssistantTurn {
    pub content: Option<String>,
    pub reasoning: Option<String>,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
    pub finish_reason: Option<String>,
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
pub struct LlamaClient {
    http: reqwest::Client,
    pub base_url: String,
    api_key: Option<String>,
    model: Option<String>,
    local: bool,
}

impl LlamaClient {
    pub fn new(port: u16, http: reqwest::Client) -> Self {
        Self {
            http,
            base_url: format!("http://127.0.0.1:{port}"),
            api_key: None,
            model: None,
            local: true,
        }
    }

    pub fn from_url(base_url: String, http: reqwest::Client) -> Self {
        Self {
            http,
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: None,
            model: None,
            local: false,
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

    pub fn with_local(mut self, local: bool) -> Self {
        self.local = local;
        self
    }

    pub fn is_local(&self) -> bool {
        self.local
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

    pub async fn props(&self) -> Result<Value, LlmError> {
        let resp = self
            .auth(self.http.get(format!("{}/props", self.base_url)))
            .send()
            .await
            .map_err(|e| LlmError::Http(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(LlmError::Api {
                status: resp.status().as_u16(),
                body: String::new(),
            });
        }
        resp.json()
            .await
            .map_err(|e| LlmError::Parse(e.to_string()))
    }

    /// Exact tokenizer endpoint of llama.cpp. API providers do not expose it;
    /// callers should fall back to a calibrated estimate when this fails.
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

    /// Non-streaming completion used for context compaction and summaries.
    pub async fn complete(
        &self,
        system: &str,
        user: &str,
        max_tokens: u32,
    ) -> Result<String, LlmError> {
        let mut body = json!({
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user}
            ],
            "stream": false,
            "temperature": 0.2,
            "max_tokens": max_tokens
        });
        if let Some(model) = &self.model {
            body["model"] = Value::String(model.clone());
        }
        let resp = self
            .auth(
                self.http
                    .post(format!("{}/v1/chat/completions", self.base_url))
                    .json(&body),
            )
            .send()
            .await
            .map_err(|e| LlmError::Http(e.to_string()))?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            let (body, _) = crate::tools::truncate_chars(body.trim(), 1200);
            return Err(LlmError::Api { status, body });
        }
        let value: Value = resp
            .json()
            .await
            .map_err(|e| LlmError::Parse(e.to_string()))?;
        value["choices"][0]["message"]["content"]
            .as_str()
            .map(|content| content.trim().to_string())
            .filter(|content| !content.is_empty())
            .ok_or_else(|| LlmError::Parse("réponse de résumé vide".into()))
    }

    pub async fn stream_chat(
        &self,
        messages: &[Value],
        tools: &[Value],
        params: &ChatParams,
        cancel: &AtomicBool,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) -> Result<AssistantTurn, LlmError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(LlmError::Cancelled);
        }

        let mut body = json!({
            "messages": messages,
            "stream": true,
            "stream_options": {"include_usage": true},
            "temperature": params.temperature,
            "top_p": params.top_p,
            "max_tokens": params.max_tokens
        });
        if let Some(model) = &self.model {
            body["model"] = Value::String(model.clone());
        }
        // Local llama.cpp understands Olala's reasoning_effort extension;
        // generic OpenAI-compatible providers may reject it.
        if self.local {
            body["reasoning_effort"] = Value::String(params.reasoning_effort.clone());
            if let Some(grammar) = &params.grammar {
                body["grammar"] = Value::String(grammar.clone());
            }
        }
        if !tools.is_empty() {
            body["tools"] = Value::Array(tools.to_vec());
            body["tool_choice"] = Value::String("auto".into());
        }

        let resp = self
            .auth(
                self.http
                    .post(format!("{}/v1/chat/completions", self.base_url))
                    .json(&body),
            )
            .send()
            .await
            .map_err(|e| {
                if cancel.load(Ordering::Relaxed) {
                    LlmError::Cancelled
                } else {
                    LlmError::Http(e.to_string())
                }
            })?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            let (body, _) = crate::tools::truncate_chars(body.trim(), 1200);
            return Err(LlmError::Api { status, body });
        }

        let mut stream = resp.bytes_stream();
        let mut buffer: Vec<u8> = Vec::new();
        let mut parser = SseParser::default();

        'outer: loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(LlmError::Cancelled);
            }
            let next = tokio::time::timeout(STREAM_IDLE_TIMEOUT, stream.next()).await;
            match next {
                Err(_) => return Err(LlmError::Stream("délai dépassé sans nouveau token".into())),
                Ok(None) => break,
                Ok(Some(Err(e))) => return Err(LlmError::Stream(e.to_string())),
                Ok(Some(Ok(chunk))) => {
                    buffer.extend_from_slice(&chunk);
                    while let Some(pos) = buffer.iter().position(|b| *b == b'\n') {
                        let line: Vec<u8> = buffer.drain(..=pos).collect();
                        let line = String::from_utf8_lossy(&line[..line.len().saturating_sub(1)]);
                        let line = line.trim_end_matches('\r');
                        if parser.push_line(line, on_delta)? {
                            break 'outer;
                        }
                    }
                }
            }
        }

        parser.finish()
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
    content: String,
    reasoning: String,
    calls: BTreeMap<usize, PartialCall>,
    usage: Usage,
    finish_reason: Option<String>,
}

impl SseParser {
    /// Returns true when the `[DONE]` sentinel was received.
    fn push_line(
        &mut self,
        line: &str,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) -> Result<bool, LlmError> {
        let Some(data) = line.strip_prefix("data:") else {
            return Ok(false);
        };
        let data = data.trim();
        if data.is_empty() {
            return Ok(false);
        }
        if data == "[DONE]" {
            return Ok(true);
        }
        let value: Value =
            serde_json::from_str(data).map_err(|e| LlmError::Parse(format!("{e} — {data}")))?;

        if let Some(error) = value.get("error") {
            let msg = error["message"]
                .as_str()
                .or_else(|| error.as_str())
                .unwrap_or("erreur inconnue")
                .to_string();
            return Err(LlmError::Stream(msg));
        }

        if let Some(usage) = value.get("usage").filter(|u| !u.is_null()) {
            self.usage = Usage {
                prompt_tokens: usage["prompt_tokens"].as_u64().unwrap_or(0),
                completion_tokens: usage["completion_tokens"].as_u64().unwrap_or(0),
                total_tokens: usage["total_tokens"].as_u64().unwrap_or(0),
            };
        }

        let Some(choice) = value["choices"].get(0) else {
            return Ok(false);
        };
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish_reason = Some(reason.to_string());
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(false);
        };

        if let Some(text) = delta["content"].as_str() {
            if !text.is_empty() {
                self.content.push_str(text);
                on_delta(DeltaKind::Content, text);
            }
        }
        if let Some(text) = delta["reasoning_content"].as_str() {
            if !text.is_empty() {
                self.reasoning.push_str(text);
                on_delta(DeltaKind::Reasoning, text);
            }
        }
        if let Some(calls) = delta["tool_calls"].as_array() {
            for (position, call) in calls.iter().enumerate() {
                let index = call["index"]
                    .as_u64()
                    .map(|i| i as usize)
                    .unwrap_or(position);
                let entry = self.calls.entry(index).or_default();
                if let Some(id) = call["id"].as_str() {
                    if !id.is_empty() && entry.id.is_none() {
                        entry.id = Some(id.to_string());
                    }
                }
                if let Some(name) = call["function"]["name"].as_str() {
                    if !name.is_empty() {
                        entry.name = name.to_string();
                    }
                }
                if let Some(args) = call["function"]["arguments"].as_str() {
                    entry.args.push_str(args);
                }
            }
        }
        Ok(false)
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

        Ok(AssistantTurn {
            content,
            reasoning,
            tool_calls,
            usage: self.usage,
            finish_reason: self.finish_reason,
        })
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
            r#"data: {"choices":[],"usage":{"prompt_tokens":10,"completion_tokens":5,"total_tokens":15}}"#,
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
        assert_eq!(turn.finish_reason.as_deref(), Some("tool_calls"));
        assert!(deltas.is_empty());
    }

    #[test]
    fn parses_reasoning_and_content() {
        let mut parser = SseParser::default();
        let mut content = String::new();
        let mut reasoning = String::new();
        let mut cb = |kind: DeltaKind, text: &str| match kind {
            DeltaKind::Content => content.push_str(text),
            DeltaKind::Reasoning => reasoning.push_str(text),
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
}
