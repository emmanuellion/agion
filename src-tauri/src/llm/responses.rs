//! The Responses format of OpenAI: the only one some services give their latest
//! models in. Like `messages.rs`, a request is translated from the chat
//! completions format, and the answer goes back into the same `SseParser`.

use serde_json::{json, Value};
use std::collections::HashSet;

use super::messages::{call_id, Kept};
use super::{push_text, stream_error, ChatParams, DeltaKind, LlmError, PartialCall, SseParser};
use crate::sessions::Usage;

pub(super) fn request(
    model: Option<&str>,
    messages: &[Value],
    tools: &[Value],
    params: &ChatParams,
    cache_key: Option<&str>,
    rejected: &HashSet<&'static str>,
    kept: &Kept,
) -> Value {
    let mut input: Vec<Value> = Vec::new();
    for message in messages {
        let content = &message["content"];
        match message["role"].as_str() {
            Some("tool") => input.push(json!({
                "type": "function_call_output",
                "call_id": call_id(&message["tool_call_id"]),
                "output": parts(content),
            })),
            Some("assistant") => {
                let calls: Vec<Value> = message["tool_calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|call| {
                        json!({
                            "type": "function_call",
                            "call_id": call_id(&call["id"]),
                            "name": call["function"]["name"],
                            "arguments": call["function"]["arguments"],
                        })
                    })
                    .collect();
                // The agent puts the step before the id it received.
                let first = calls.first().and_then(|call| call["call_id"].as_str());
                let thoughts = first
                    .and_then(|first| kept.iter().find(|(id, _)| first.ends_with(id.as_str())));
                input.extend(thoughts.into_iter().flat_map(|(_, items)| items.clone()));
                let text = text_of(content);
                if !text.trim().is_empty() {
                    input.push(json!({"role": "assistant", "content": text}));
                }
                input.extend(calls);
            }
            role => input.push(json!({"role": role.unwrap_or("user"), "content": parts(content)})),
        }
    }

    // No temperature nor top_p: the models that think refuse them.
    // Nothing stays at the service: the conversation is sent whole each time.
    let mut body = json!({"input": input, "stream": true, "store": false});
    if let Some(model) = model {
        body["model"] = json!(model);
    }
    if !rejected.contains("max_output_tokens") {
        body["max_output_tokens"] = json!(params.max_tokens);
    }
    if !rejected.contains("include") {
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    if let Some(key) = cache_key.filter(|_| !rejected.contains("prompt_cache_key")) {
        body["prompt_cache_key"] = json!(key);
    }
    if !rejected.contains("reasoning_effort") {
        // Some cannot stop thinking: they are asked for the least.
        let effort = match params.reasoning_effort.as_str() {
            "none" if rejected.contains("none") => "low",
            effort => effort,
        };
        body["reasoning"] = json!({"effort": effort});
        if effort != "none" && !rejected.contains("summary") {
            body["reasoning"]["summary"] = json!("auto");
        }
    }
    if !tools.is_empty() {
        let tools = tools.iter().map(|tool| &tool["function"]).map(|tool| {
            json!({
                "type": "function",
                "name": tool["name"],
                "description": tool["description"],
                "parameters": tool["parameters"],
                // On by default here, and it refuses optional parameters.
                "strict": false,
            })
        });
        body["tools"] = tools.collect();
    }
    body
}

/// A text as it is; texts and images under the names they have here.
fn parts(content: &Value) -> Value {
    let Some(parts) = content.as_array() else {
        return json!(content.as_str().unwrap_or_default());
    };
    let translated = parts
        .iter()
        .map(|part| match part["image_url"]["url"].as_str() {
            Some(url) => json!({"type": "input_image", "image_url": url}),
            None => json!({"type": "input_text", "text": part["text"]}),
        });
    translated.collect()
}

fn text_of(content: &Value) -> String {
    match content.as_array() {
        Some(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect(),
        None => content.as_str().unwrap_or_default().to_string(),
    }
}

/// What to leave out after this refusal, from the likeliest.
pub(super) fn refused(body: &str, effort: &str) -> Vec<&'static str> {
    let named = |words: &[&str]| words.iter().any(|word| body.contains(word));
    let thinking = named(&["reasoning", "effort"]) || effort == "none";
    [
        (named(&["encrypted_content", "include"]), "include"),
        (named(&["prompt_cache_key"]), "prompt_cache_key"),
        (named(&["max_output_tokens"]), "max_output_tokens"),
        (named(&["summary"]), "summary"),
        (thinking && effort == "none", "none"),
        (thinking, "reasoning_effort"),
    ]
    .into_iter()
    .filter_map(|(applies, param)| applies.then_some(param))
    .collect()
}

/// Text of an answer received whole, and whether the token limit cut it.
pub(super) fn whole_answer(value: &Value) -> (String, bool) {
    let items = value["output"].as_array().into_iter().flatten();
    let texts = items
        .filter(|item| item["type"] == "message")
        .map(|item| text_of(&item["content"]));
    (texts.collect(), is_cut(value))
}

fn is_cut(response: &Value) -> bool {
    response["incomplete_details"]["reason"] == "max_output_tokens"
}

pub(super) fn usage(usage: &Value) -> Usage {
    let count = |path: &str| usage.pointer(path).and_then(Value::as_u64).unwrap_or(0);
    let (prompt, completion) = (count("/input_tokens"), count("/output_tokens"));
    Usage {
        prompt_tokens: prompt,
        completion_tokens: completion,
        total_tokens: prompt + completion,
        cached_tokens: count("/input_tokens_details/cached_tokens"),
        cache_write_tokens: count("/input_tokens_details/cache_write_tokens"),
    }
}

impl SseParser {
    /// Returns true once the answer is complete.
    pub(super) fn push_response_event(
        &mut self,
        event: &Value,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) -> Result<bool, LlmError> {
        let index = event["output_index"].as_u64().unwrap_or(0) as usize;
        let item = &event["item"];
        let delta = &event["delta"];
        match event["type"].as_str().unwrap_or_default() {
            "response.output_item.added" if item["type"] == "function_call" => {
                self.start_call(index, item, on_delta);
            }
            "response.output_item.done" if item["type"] == "function_call" => {
                if !self.calls.contains_key(&index) {
                    self.start_call(index, item, on_delta);
                }
                // Whole here, whatever the pieces were.
                let whole = item["arguments"].as_str().filter(|args| !args.is_empty());
                if let (Some(call), Some(args)) = (self.calls.get_mut(&index), whole) {
                    call.args = args.to_string();
                }
            }
            // Without it, the service could not read its thought again.
            "response.output_item.done"
                if item["type"] == "reasoning" && item["encrypted_content"].is_string() =>
            {
                self.blocks.insert(index, item.clone());
            }
            "response.function_call_arguments.delta" => {
                if let (Some(call), Some(part)) = (self.calls.get_mut(&index), delta.as_str()) {
                    call.args.push_str(part);
                }
            }
            "response.output_text.delta" | "response.refusal.delta" => {
                push_text(&mut self.content, DeltaKind::Content, delta, on_delta);
            }
            "response.reasoning_summary_part.added" if !self.reasoning.is_empty() => {
                let space = json!("\n\n");
                push_text(&mut self.reasoning, DeltaKind::Reasoning, &space, on_delta);
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                push_text(&mut self.reasoning, DeltaKind::Reasoning, delta, on_delta);
            }
            "response.completed" | "response.incomplete" => {
                let response = &event["response"];
                self.usage = usage(&response["usage"]);
                if response["incomplete_details"]["reason"] == "content_filter" {
                    return Err(LlmError::Refused(String::new()));
                }
                let reason = match (is_cut(response), self.calls.is_empty()) {
                    (true, _) => "length",
                    (_, false) => "tool_calls",
                    _ => "stop",
                };
                self.finish_reason = Some(reason.into());
                self.ended = true;
                return Ok(true);
            }
            "response.failed" => return Err(stream_error(&event["response"]["error"])),
            "error" => return Err(stream_error(event)),
            _ => {}
        }
        Ok(false)
    }

    fn start_call(
        &mut self,
        index: usize,
        item: &Value,
        on_delta: &mut (dyn FnMut(DeltaKind, &str) + Send),
    ) {
        let name = item["name"].as_str().unwrap_or_default().to_string();
        on_delta(DeltaKind::ToolCall, &name);
        let id = item["call_id"].as_str().map(str::to_string);
        let args = String::new();
        self.calls.insert(index, PartialCall { id, name, args });
    }

    /// The thoughts to send back with the calls they led to, by the first of these.
    pub(super) fn thoughts_to_keep(&self) -> Option<(String, Vec<Value>)> {
        if self.finish_reason.as_deref() != Some("tool_calls") || self.blocks.is_empty() {
            return None;
        }
        let first = self.calls.values().next()?.id.as_ref()?;
        Some((
            call_id(&json!(first)),
            self.blocks.values().cloned().collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::serve, ChatClient, Format};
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
            json!({"role": "user", "content": [
                {"type": "text", "text": "lis"},
                {"type": "image_url", "image_url": {"url": "data:image/png;base64,QUJD"}}]}),
            json!({"role": "assistant", "content": "", "tool_calls": [
                {"id": "functions.read:0", "function": {"name": "read", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": "functions.read:0", "content": "A"}),
            json!({"role": "assistant", "content": "fini"}),
        ];
        let tools = [
            json!({"type": "function", "function": {"name": "read", "description": "d", "parameters": {"type": "object"}}}),
        ];
        let (rejected, kept) = (HashSet::new(), Kept::new());
        let body = request(
            Some("muse"),
            &messages,
            &tools,
            &params("high"),
            Some("conv"),
            &rejected,
            &kept,
        );
        assert_eq!(
            body,
            json!({
                "model": "muse", "max_output_tokens": 100, "stream": true, "store": false,
                "include": ["reasoning.encrypted_content"], "prompt_cache_key": "conv",
                "reasoning": {"effort": "high", "summary": "auto"},
                "tools": [{"type": "function", "name": "read", "description": "d",
                    "parameters": {"type": "object"}, "strict": false}],
                "input": [
                    {"role": "system", "content": "règles"},
                    {"role": "user", "content": [
                        {"type": "input_text", "text": "lis"},
                        {"type": "input_image", "image_url": "data:image/png;base64,QUJD"}]},
                    {"type": "function_call", "call_id": "functions_read_0", "name": "read", "arguments": "{}"},
                    {"type": "function_call_output", "call_id": "functions_read_0", "output": "A"},
                    {"role": "assistant", "content": "fini"},
                ],
            })
        );
    }

    const STREAM: &str = r#"event: response.created
data: {"type":"response.created","response":{"error":null}}

data: {"type":"response.output_item.added","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[]}}

data: {"type":"response.reasoning_summary_part.added","output_index":0}

data: {"type":"response.reasoning_summary_text.delta","output_index":0,"delta":"je cherche"}

data: {"type":"response.output_item.done","output_index":0,"item":{"type":"reasoning","id":"rs_1","summary":[],"encrypted_content":"SECRET"}}

data: {"type":"response.output_text.delta","output_index":1,"delta":"Je lis."}

data: {"type":"response.output_item.added","output_index":2,"item":{"type":"function_call","id":"fc_1","call_id":"call_1","name":"read","arguments":""}}

data: {"type":"response.function_call_arguments.delta","output_index":2,"delta":"{\"path\":"}

data: {"type":"response.output_item.done","output_index":2,"item":{"type":"function_call","id":"fc_1","call_id":"call_1","name":"read","arguments":"{\"path\":\"a\"}"}}

data: {"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":100,"input_tokens_details":{"cached_tokens":70},"output_tokens":9}}}

"#;

    #[tokio::test]
    async fn a_model_calls_a_tool_and_reads_its_thoughts_again() {
        let (base_url, server) = serve(vec![
            ("200 OK", STREAM),
            (
                "400 Bad Request",
                r#"{"error":{"message":"Unsupported value: 'reasoning.effort' does not support 'none'"}}"#,
            ),
            (
                "200 OK",
                r#"{"output":[{"type":"reasoning"},{"type":"message","content":[{"type":"output_text","text":"fini"}]}],"incomplete_details":{"reason":"max_output_tokens"},"usage":{"input_tokens":5,"output_tokens":2}}"#,
            ),
        ])
        .await;
        let profile = crate::config::ApiProfile {
            base_url,
            model: "muse".into(),
            responses_api: true,
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let client =
            ChatClient::for_profile(&profile, reqwest::Client::new(), dir.path(), "conv").unwrap();
        assert!(client.chat_url.ends_with("/responses"));
        let question = json!({"role": "user", "content": "lis"});
        let turn = client
            .stream_chat(
                std::slice::from_ref(&question),
                &[],
                &params("low"),
                &AtomicBool::new(false),
                &mut |_, _| {},
            )
            .await
            .unwrap();
        assert_eq!(turn.content.as_deref(), Some("Je lis."));
        assert_eq!(turn.reasoning.as_deref(), Some("je cherche"));
        assert_eq!(turn.finish_reason.as_deref(), Some("tool_calls"));
        assert_eq!(turn.tool_calls[0].id, "call_1");
        assert_eq!(turn.tool_calls[0].function.arguments, r#"{"path":"a"}"#);
        assert_eq!(
            (turn.usage.prompt_tokens, turn.usage.cached_tokens),
            (100, 70)
        );

        let answered = json!({"role": "assistant", "content": "Je lis.", "tool_calls": [
            {"id": "s1_0_call_1", "function": {"name": "read", "arguments": "{\"path\":\"a\"}"}}]});
        let result = json!({"role": "tool", "tool_call_id": "s1_0_call_1", "content": "A"});
        let end = client
            .complete(&[question, answered, result], &[], &params("none"))
            .await
            .unwrap();
        assert_eq!(end, ("fini".to_string(), true));

        let requests = server.await.unwrap();
        assert_eq!(requests[1]["input"][1]["encrypted_content"], "SECRET");
        assert_eq!(requests[1]["input"][3]["call_id"], "s1_0_call_1");
        assert_eq!(requests[1]["reasoning"]["effort"], "none");
        assert_eq!(requests[2]["reasoning"]["effort"], "low");
        assert_eq!(requests[2]["stream"], false);
    }

    #[test]
    fn a_failure_in_the_stream_is_an_error() {
        for line in [
            r#"data: {"type":"response.failed","response":{"error":{"message":"panne"}}}"#,
            r#"data: {"type":"error","code":"x","message":"panne"}"#,
        ] {
            let mut parser = SseParser {
                format: Format::Responses,
                ..Default::default()
            };
            let error = parser.push_line(line, &mut |_, _| {}).unwrap_err();
            assert!(error.to_string().contains("panne"), "{error}");
        }
    }
}
