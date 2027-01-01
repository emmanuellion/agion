//! The Messages format of Anthropic: the only one some providers serve Claude in.
//! A request is translated from the chat completions format used everywhere else,
//! and the answer goes back into the same `SseParser`.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

use super::{push_text, ChatParams, DeltaKind, LlmError, PartialCall, SseParser};
use crate::sessions::Usage;

pub(super) const VERSION: &str = "2023-06-01";

/// Answers that called tools after some thinking, as received, by the id of
/// their first call. Claude must read its signed thoughts again, unchanged, to
/// go on with its reasoning once it has the results.
/// shortcut: they last as long as the client, one run: Claude does not find its
/// thoughts of an earlier message. Store them in the session if that matters.
pub(super) type Kept = HashMap<String, Vec<Value>>;

pub(super) fn request(
    model: Option<&str>,
    messages: &[Value],
    tools: &[Value],
    params: &ChatParams,
    rejected: &HashSet<&'static str>,
    kept: &Kept,
) -> Value {
    let mut system: Vec<Value> = Vec::new();
    let mut turns: Vec<Value> = Vec::new();
    for message in messages {
        let (role, content) = match message["role"].as_str() {
            Some("system") => {
                system.extend(blocks(&message["content"]));
                continue;
            }
            Some("assistant") => ("assistant", answer(message, kept)),
            Some("tool") => {
                let result = json!({
                    "type": "tool_result",
                    "tool_use_id": call_id(&message["tool_call_id"]),
                    "content": message["content"],
                });
                ("user", vec![result])
            }
            _ => ("user", blocks(&message["content"])),
        };
        if content.is_empty() {
            continue;
        }
        // The results of one answer must come together, in one message.
        match turns
            .last_mut()
            .filter(|last| last["role"] == role)
            .and_then(|last| last["content"].as_array_mut())
        {
            Some(last) => last.extend(content),
            None => turns.push(json!({"role": role, "content": content})),
        }
    }
    if turns
        .first()
        .is_some_and(|first| first["role"] == "assistant")
    {
        turns.insert(
            0,
            json!({"role": "user", "content": "(suite de la conversation)"}),
        );
    }
    // Read from the cache up to there at the next step, for a tenth of the price.
    // Where the previous request ended is marked again: Anthropic only looks for
    // it twenty blocks back, and one step may add more.
    let mark = |block: &mut Value| block["cache_control"] = json!({"type": "ephemeral"});
    system.last_mut().map(mark);
    let previous = turns
        .iter()
        .rposition(|turn| turn["role"] == "assistant")
        .and_then(|answer| answer.checked_sub(1));
    for at in [previous, turns.len().checked_sub(1)].into_iter().flatten() {
        let mut blocks = turns[at]["content"].as_array_mut().into_iter().flatten();
        // Thoughts take no mark.
        blocks.rfind(|block| !is_thought(block)).map(mark);
    }

    // No temperature nor top_p: the recent Claude models refuse them.
    let mut body = json!({"messages": turns, "max_tokens": params.max_tokens, "stream": true});
    if let Some(model) = model {
        body["model"] = json!(model);
    }
    if !system.is_empty() {
        body["system"] = json!(system);
    }
    let effort = params.reasoning_effort.as_str();
    if effort != "none" && !rejected.contains("thinking") {
        body["thinking"] = json!({"type": "adaptive", "display": "summarized"});
    }
    if !rejected.contains("effort") {
        // Thinking cannot be turned off everywhere: "none" asks for the least.
        body["output_config"] =
            json!({"effort": if matches!(effort, "none" | "minimal") { "low" } else { effort }});
    }
    if !tools.is_empty() {
        let tools = tools.iter().map(|tool| &tool["function"]).map(|tool| {
            json!({"name": tool["name"], "description": tool["description"], "input_schema": tool["parameters"]})
        });
        body["tools"] = tools.collect();
    }
    body
}

/// Ids given by another model may hold characters refused here.
pub(super) fn call_id(id: &Value) -> String {
    let id = id.as_str().unwrap_or_default();
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn is_thought(block: &Value) -> bool {
    block["type"] == "thinking" || block["type"] == "redacted_thinking"
}

fn is_blank(block: &Value) -> bool {
    block["type"] == "text" && block["text"].as_str().unwrap_or_default().trim().is_empty()
}

/// Text and images of a message. A blank text is refused: left out.
fn blocks(content: &Value) -> Vec<Value> {
    let parts = match content {
        Value::Array(parts) => parts.clone(),
        text => vec![json!({"type": "text", "text": text.as_str().unwrap_or_default()})],
    };
    let translated = parts.into_iter().map(|part| {
        let Some(url) = part["image_url"]["url"].as_str() else {
            return part;
        };
        let source = match url
            .strip_prefix("data:")
            .and_then(|data| data.split_once(";base64,"))
        {
            Some((kind, data)) => json!({"type": "base64", "media_type": kind, "data": data}),
            None => json!({"type": "url", "url": url}),
        };
        json!({"type": "image", "source": source})
    });
    translated.filter(|block| !is_blank(block)).collect()
}

/// An answer of the model: as it came when its thoughts were kept, else rebuilt.
fn answer(message: &Value, kept: &Kept) -> Vec<Value> {
    let mut content = blocks(&message["content"]);
    for call in message["tool_calls"].as_array().into_iter().flatten() {
        let arguments = call["function"]["arguments"].as_str().unwrap_or_default();
        let input = serde_json::from_str(arguments)
            .ok()
            .filter(Value::is_object);
        content.push(json!({
            "type": "tool_use",
            "id": call_id(&call["id"]),
            "name": call["function"]["name"],
            "input": input.unwrap_or_else(|| json!({})),
        }));
    }
    let calls = || content.iter().filter(|block| block["type"] == "tool_use");
    let Some(first) = calls().next().and_then(|call| call["id"].as_str()) else {
        return content;
    };
    // The agent puts the step before the id it received.
    let Some((_, received)) = kept.iter().find(|(id, _)| first.ends_with(id.as_str())) else {
        return content;
    };
    let mut received = received.clone();
    let mut known = calls();
    for block in received
        .iter_mut()
        .filter(|block| block["type"] == "tool_use")
    {
        // Changed since: what the conversation holds wins.
        let Some(call) = known.next().filter(|call| call["input"] == block["input"]) else {
            return content;
        };
        block["id"] = call["id"].clone();
    }
    if known.next().is_some() {
        return content;
    }
    received
}

/// Text of an answer received whole, and whether the token limit cut it.
pub(super) fn whole_answer(value: &Value) -> (String, bool) {
    let texts = value["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|block| block["text"].as_str());
    (texts.collect(), is_cut(&value["stop_reason"]))
}

fn is_cut(reason: &Value) -> bool {
    matches!(
        reason.as_str(),
        Some("max_tokens" | "model_context_window_exceeded")
    )
}

/// The counts of `usage`, over those already known: they come in two events.
pub(super) fn usage(usage: &Value, known: Usage) -> Usage {
    let count = |name: &str| usage[name].as_u64();
    let cached = count("cache_read_input_tokens").unwrap_or(known.cached_tokens);
    let written = count("cache_creation_input_tokens").unwrap_or(known.cache_write_tokens);
    // Tokens read from the cache or written to it are counted apart here.
    let prompt =
        count("input_tokens").map_or(known.prompt_tokens, |fresh| fresh + cached + written);
    let completion = count("output_tokens").unwrap_or(known.completion_tokens);
    Usage {
        prompt_tokens: prompt,
        completion_tokens: completion,
        total_tokens: prompt + completion,
        cached_tokens: cached,
        cache_write_tokens: written,
    }
}

impl SseParser {
    /// Returns true once the answer is complete.
    pub(super) fn push_event(
        &mut self,
        event: &Value,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) -> Result<bool, LlmError> {
        let index = event["index"].as_u64().unwrap_or(0) as usize;
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => self.usage = usage(&event["message"]["usage"], self.usage),
            "content_block_start" => {
                let block = event["content_block"].clone();
                if block["type"] == "tool_use" {
                    let name = block["name"].as_str().unwrap_or_default().to_string();
                    on_delta(DeltaKind::ToolCall, &name);
                    let id = block["id"].as_str().map(str::to_string);
                    self.calls.insert(
                        index,
                        PartialCall {
                            id,
                            name,
                            args: String::new(),
                        },
                    );
                }
                push_text(
                    &mut self.content,
                    DeltaKind::Content,
                    &block["text"],
                    on_delta,
                );
                self.blocks.insert(index, block);
            }
            "content_block_delta" => self.push_block_delta(index, &event["delta"], on_delta),
            "message_delta" => {
                self.usage = usage(&event["usage"], self.usage);
                let reason = &event["delta"]["stop_reason"];
                if reason == "refusal" {
                    let why = event["delta"]["stop_details"]["explanation"].as_str();
                    return Err(LlmError::Refused(
                        why.map(|why| format!(" : {why}")).unwrap_or_default(),
                    ));
                }
                if let Some(name) = reason.as_str() {
                    let name = match name {
                        _ if is_cut(reason) => "length",
                        "tool_use" => "tool_calls",
                        "end_turn" | "stop_sequence" => "stop",
                        other => other,
                    };
                    self.finish_reason = Some(name.to_string());
                    self.ended = true;
                }
            }
            "message_stop" => {
                self.ended = true;
                return Ok(true);
            }
            _ => {}
        }
        Ok(false)
    }

    fn push_block_delta(
        &mut self,
        index: usize,
        delta: &Value,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) {
        let field = match delta["type"].as_str().unwrap_or_default() {
            "text_delta" => "text",
            "thinking_delta" => "thinking",
            "signature_delta" => "signature",
            "input_json_delta" => {
                if let (Some(call), Some(part)) =
                    (self.calls.get_mut(&index), delta["partial_json"].as_str())
                {
                    call.args.push_str(part);
                }
                return;
            }
            _ => return,
        };
        let text = &delta[field];
        let Some(block) = self.blocks.get_mut(&index) else {
            return;
        };
        let before = block[field].as_str().unwrap_or_default().to_string();
        if field == "text" {
            push_text(&mut self.content, DeltaKind::Content, text, on_delta);
        } else if field == "thinking" {
            if before.is_empty() && !self.reasoning.is_empty() && text != "" {
                push_text(
                    &mut self.reasoning,
                    DeltaKind::Reasoning,
                    &json!("\n\n"),
                    on_delta,
                );
            }
            push_text(&mut self.reasoning, DeltaKind::Reasoning, text, on_delta);
        }
        block[field] = json!(before + text.as_str().unwrap_or_default());
    }

    /// The answer to send back as it came: it thought, then called tools.
    pub(super) fn to_keep(&self) -> Option<(String, Vec<Value>)> {
        if self.finish_reason.as_deref() != Some("tool_calls")
            || !self.blocks.values().any(is_thought)
        {
            return None;
        }
        let mut blocks = Vec::new();
        for (index, block) in &self.blocks {
            let mut block = block.clone();
            if let Some(call) = self.calls.get(index) {
                let args = if call.args.trim().is_empty() {
                    "{}"
                } else {
                    &call.args
                };
                block["input"] = serde_json::from_str(args).ok()?;
            }
            if !is_blank(&block) {
                blocks.push(block);
            }
        }
        let first = self.calls.values().next()?.id.as_ref()?;
        Some((call_id(&json!(first)), blocks))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::serve, ChatClient};
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn params(effort: &str) -> ChatParams {
        ChatParams {
            temperature: 0.3,
            top_p: 0.9,
            max_tokens: 100,
            reasoning_effort: effort.into(),
            grammar: None,
        }
    }

    #[test]
    fn a_conversation_is_translated() {
        let messages = [
            json!({"role": "system", "content": "règles"}),
            json!({"role": "user", "content": "lis"}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "functions.read:0", "function": {"name": "read", "arguments": "{\"path\":\"a\"}"}},
                {"id": "c2", "function": {"name": "read", "arguments": "coupé"}}]}),
            json!({"role": "tool", "tool_call_id": "functions.read:0", "name": "read", "content": "A"}),
            json!({"role": "tool", "tool_call_id": "c2", "name": "read", "content": "B"}),
            json!({"role": "user", "content": [
                {"type": "text", "text": " "},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}}]}),
        ];
        let tools = [
            json!({"type": "function", "function": {"name": "read", "description": "d", "parameters": {"type": "object"}}}),
        ];
        let body = request(
            Some("claude"),
            &messages,
            &tools,
            &params("high"),
            &HashSet::new(),
            &Kept::new(),
        );
        let cache = json!({"type": "ephemeral"});
        assert_eq!(
            body,
            json!({
                "model": "claude", "max_tokens": 100, "stream": true,
                "system": [{"type": "text", "text": "règles", "cache_control": cache}],
                "thinking": {"type": "adaptive", "display": "summarized"},
                "output_config": {"effort": "high"},
                "tools": [{"name": "read", "description": "d", "input_schema": {"type": "object"}}],
                "messages": [
                    {"role": "user", "content": [{"type": "text", "text": "lis", "cache_control": cache}]},
                    {"role": "assistant", "content": [
                        {"type": "tool_use", "id": "functions_read_0", "name": "read", "input": {"path": "a"}},
                        {"type": "tool_use", "id": "c2", "name": "read", "input": {}}]},
                    {"role": "user", "content": [
                        {"type": "tool_result", "tool_use_id": "functions_read_0", "content": "A"},
                        {"type": "tool_result", "tool_use_id": "c2", "content": "B"},
                        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "QUJD"}, "cache_control": cache}]},
                ],
            })
        );

        let refused = HashSet::from(["thinking", "effort"]);
        let body = request(
            None,
            &messages[2..3],
            &[],
            &params("none"),
            &refused,
            &Kept::new(),
        );
        assert_eq!(body["messages"][0]["role"], "user");
        assert!(
            body.get("thinking").is_none()
                && body.get("output_config").is_none()
                && body.get("system").is_none()
        );
    }

    const STREAM: &str = r#"event: message_start
data: {"type":"message_start","message":{"usage":{"input_tokens":10,"cache_read_input_tokens":70,"cache_creation_input_tokens":20,"output_tokens":1}}}

data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":"","signature":""}}

data: {"type":"ping"}

data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"je cherche"}}

data: {"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"SIG"}}

data: {"type":"content_block_stop","index":0}

data: {"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}

data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Je lis."}}

data: {"type":"content_block_start","index":2,"content_block":{"type":"tool_use","id":"toolu_1","name":"read","input":{}}}

data: {"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}

data: {"type":"content_block_delta","index":2,"delta":{"type":"input_json_delta","partial_json":"\"a\"}"}}

data: {"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":9}}

data: {"type":"message_stop"}

"#;

    #[tokio::test]
    async fn claude_reads_its_thoughts_again_until_they_are_refused() {
        let refusal =
            r#"{"type":"error","error":{"message":"Invalid `signature` in `thinking` block"}}"#;
        let (base_url, server) = serve(vec![
            ("200 OK", STREAM),
            ("400 Bad Request", refusal),
            ("400 Bad Request", r#"{"error":{"message":"This model does not support the effort parameter."}}"#),
            ("200 OK", r#"{"content":[{"type":"thinking","thinking":"x"},{"type":"text","text":"fini"}],"stop_reason":"max_tokens"}"#),
        ])
        .await;
        let profile = crate::config::ApiProfile {
            base_url,
            model: "claude".into(),
            messages_api: true,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let client =
            ChatClient::for_profile(&profile, reqwest::Client::new(), dir.path(), "conv").unwrap();
        let question = json!({"role": "user", "content": "lis"});
        let mut seen = Vec::new();
        let turn = client
            .stream_chat(
                std::slice::from_ref(&question),
                &[],
                &params("low"),
                &AtomicBool::new(false),
                &mut |kind, text| seen.push((kind, text.to_string())),
            )
            .await
            .unwrap();
        assert_eq!(turn.content.as_deref(), Some("Je lis."));
        assert_eq!(turn.reasoning.as_deref(), Some("je cherche"));
        assert_eq!(turn.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(turn.tool_calls[0].function.arguments, r#"{"path":"a"}"#);
        assert_eq!(
            (
                turn.usage.prompt_tokens,
                turn.usage.cached_tokens,
                turn.usage.total_tokens
            ),
            (100, 70, 109)
        );
        assert_eq!(turn.usage.cache_write_tokens, 20);
        assert_eq!(
            seen.last().unwrap(),
            &(DeltaKind::ToolCall, "read".to_string())
        );

        let answered = json!({"role": "assistant", "content": "Je lis.", "tool_calls": [
            {"id": "s1_0_toolu_1", "function": {"name": "read", "arguments": "{\"path\":\"a\"}"}}]});
        let result = json!({"role": "tool", "tool_call_id": "s1_0_toolu_1", "content": "A"});
        let end = client
            .complete(&[question, answered, result], &[], &params("low"))
            .await
            .unwrap();
        assert_eq!(end, ("fini".to_string(), true));

        let requests = server.await.unwrap();
        let thoughts = |request: &Value| request["messages"][1]["content"][0].clone();
        assert_eq!(
            thoughts(&requests[1]),
            json!({"type": "thinking", "thinking": "je cherche", "signature": "SIG"})
        );
        assert_eq!(
            requests[1]["messages"][1]["content"][2]["id"],
            "s1_0_toolu_1"
        );
        assert_eq!(thoughts(&requests[2])["type"], "text");
        assert!(
            requests[2].get("output_config").is_some()
                && requests[3].get("output_config").is_none()
        );
        assert_eq!(requests[3]["stream"], false);
    }

    #[test]
    fn a_refusal_is_an_error_that_is_not_tried_again() {
        let mut parser = SseParser {
            format: super::super::Format::Messages,
            ..Default::default()
        };
        let line = r#"data: {"type":"message_delta","delta":{"stop_reason":"refusal","stop_details":{"explanation":"interdit"}}}"#;
        let error = parser.push_line(line, &mut |_, _| {}).unwrap_err();
        assert!(
            !error.is_transient() && error.to_string().contains("interdit"),
            "{error}"
        );
    }
}
