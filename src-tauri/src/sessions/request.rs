//! Builds the messages sent to the model from a saved conversation.

use super::*;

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
            if let Some(call) = unanswered
                .iter()
                .find(|call| Some(&call.id) == message.tool_call_id.as_ref())
            {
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
pub(super) fn answer_interrupted(out: &mut Vec<Value>, unanswered: &mut Vec<&ToolCall>) {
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
fn short_call(call: &ToolCall, rest: &str) -> Option<ToolCall> {
    let mut args: Value = serde_json::from_str(&call.function.arguments).ok()?;
    let cut = args.is_object() && cut_long_texts(&mut args, rest);
    cut.then(|| {
        ToolCall::new(
            call.id.clone(),
            call.function.name.clone(),
            args.to_string(),
        )
    })
}

/// Between the length of a text cut in a call and where its rest is.
const CUT_TEXT: &str = " caractères en tout, coupé par Agion : ";

/// At any depth: the edits of a file are in a list, and use_tool wraps the
/// arguments of another tool.
fn cut_long_texts(value: &mut Value, rest: &str) -> bool {
    match value {
        Value::Object(fields) => fields
            .values_mut()
            .fold(false, |cut, value| cut_long_texts(value, rest) | cut),
        Value::Array(items) => items
            .iter_mut()
            .fold(false, |cut, value| cut_long_texts(value, rest) | cut),
        // Cut once already: where its rest is must stay.
        Value::String(text) if is_cut(text) => false,
        Value::String(text) => {
            let length = text.chars().count();
            let start: String = text.chars().take(KEEP_ARGUMENT_CHARS).collect();
            let short = format!("{start}… [{length}{CUT_TEXT}{rest}]");
            let shorter = short.chars().count() < length;
            if shorter {
                *text = short;
            }
            shorter
        }
        _ => false,
    }
}

/// A model that imitates its own old calls, cut by `shorten_calls`, would write
/// that mark in the user's files.
pub(crate) fn holds_cut_text(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.values().any(holds_cut_text),
        Value::Array(items) => items.iter().any(holds_cut_text),
        Value::String(text) => is_cut(text),
        _ => false,
    }
}

fn is_cut(text: &str) -> bool {
    text.match_indices(CUT_TEXT).any(|(at, _)| {
        let before = text[..at].trim_end_matches(|c: char| c.is_ascii_digit());
        before.len() < at && before.ends_with("… [")
    })
}

/// Cuts the long arguments of a message; `rest` says where they are whole. True
/// when something was cut.
pub(crate) fn shorten_calls(message: &mut Message, rest: &str) -> bool {
    let mut cut = false;
    for call in message.tool_calls.iter_mut().flatten() {
        if let Some(short) = short_call(call, rest) {
            *call = short;
            cut = true;
        }
    }
    cut
}

pub(super) fn restore_draft(session: &mut Session) {
    if let Some(text) = session.draft.take().filter(|text| !text.trim().is_empty()) {
        let text = format!("{text}\n\n{INTERRUPTED}");
        session
            .messages
            .push(Message::assistant(Some(text), None, Vec::new()));
    }
}

pub(super) fn total_tokens(history: &[Message], preserve_reasoning: bool) -> usize {
    history
        .iter()
        .map(|message| message_tokens(message, preserve_reasoning))
        .sum()
}
