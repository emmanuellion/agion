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
pub(super) fn short_call(call: &ToolCall) -> Option<ToolCall> {
    let mut args: Value = serde_json::from_str(&call.function.arguments).ok()?;
    let cut = cut_long_texts(args.as_object_mut()?);
    cut.then(|| ToolCall::new(call.id.clone(), call.function.name.clone(), args.to_string()))
}

pub(super) fn cut_long_texts(args: &mut serde_json::Map<String, Value>) -> bool {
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
pub(super) fn shorten_calls(message: &mut Message) -> bool {
    let mut cut = false;
    for call in message.tool_calls.iter_mut().flatten() {
        if let Some(short) = short_call(call) {
            *call = short;
            cut = true;
        }
    }
    cut
}

pub(super) fn restore_draft(session: &mut Session) {
    if let Some(text) = session.draft.take().filter(|text| !text.trim().is_empty()) {
        let text = format!("{text}\n\n{INTERRUPTED}");
        session.messages.push(Message::assistant(Some(text), None, Vec::new()));
    }
}

pub(super) fn total_tokens(history: &[Message], preserve_reasoning: bool) -> usize {
    history
        .iter()
        .map(|message| message_tokens(message, preserve_reasoning))
        .sum()
}
