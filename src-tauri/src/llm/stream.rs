//! Reads a streamed answer piece by piece.

use super::*;

#[derive(Default)]
pub(super) struct PartialCall {
    pub(super) id: Option<String>,
    pub(super) name: String,
    pub(super) args: String,
}

#[derive(Default)]
pub(super) struct SseParser {
    /// The server said it was done: a finish reason or `[DONE]`.
    pub(super) ended: bool,
    /// Bytes received after the last complete line.
    pub(super) buffer: Vec<u8>,
    pub(super) content: String,
    pub(super) reasoning: String,
    pub(super) calls: BTreeMap<usize, PartialCall>,
    pub(super) usage: Usage,
    pub(super) finish_reason: Option<String>,
    pub(super) timings: Option<Timings>,
    pub(super) format: Format,
    /// What must be sent back as received: the blocks of the Messages format, the
    /// thoughts of the Responses one.
    pub(super) blocks: BTreeMap<usize, Value>,
}

impl SseParser {
    /// Feeds a chunk of the response body, line by line. Returns true when
    /// the `[DONE]` sentinel was received.
    pub(super) fn push_bytes(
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
    pub(super) fn push_line(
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
        match self.format {
            Format::Messages => return self.push_event(&value, on_delta),
            Format::Responses => return self.push_response_event(&value, on_delta),
            Format::Chat => {}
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

    pub(super) fn push_choice(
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
        push_text(
            &mut self.content,
            DeltaKind::Content,
            &delta["content"],
            on_delta,
        );
        // Two names for the same field, depending on the service; one of them
        // when both come.
        let named = ["reasoning_content", "reasoning"].map(|name| &delta[name]);
        if let Some(text) = named
            .into_iter()
            .find(|text| text.as_str().is_some_and(|text| !text.is_empty()))
        {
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
    pub(super) fn push_tool_call(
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
    pub(super) fn unindexed_slot(&self, position: usize, id: &str) -> usize {
        if id.is_empty() {
            return position;
        }
        let known = self
            .calls
            .iter()
            .find(|(_, call)| call.id.as_deref() == Some(id));
        known.map_or_else(
            || self.calls.keys().next_back().map_or(0, |last| last + 1),
            |(slot, _)| *slot,
        )
    }

    /// The part being written, and what there is of it.
    pub(super) fn writing(&self) -> (looping::Part, &str) {
        if let Some((index, call)) = self.calls.last_key_value() {
            (looping::Part::Call(*index), &call.args)
        } else if !self.content.trim().is_empty() {
            (looping::Part::Answer, &self.content)
        } else {
            (looping::Part::Thinking, &self.reasoning)
        }
    }

    /// Ends an answer that goes round in circles. Sent back whole, it would start
    /// the loop again: its start is kept, and none of its calls.
    pub(super) fn cut_looping(&mut self) {
        self.ended = true;
        self.finish_reason = Some(LOOPED.into());
        let args = self.calls.values().map(|call| call.args.len());
        let written = args.sum::<usize>() + self.content.len() + self.reasoning.len();
        // The count comes with the end of the stream, never read: about four
        // characters a token, rather than an answer that seems free.
        if self.usage.completion_tokens == 0 {
            self.usage.completion_tokens = written as u64 / 4;
            self.usage.total_tokens = self.usage.prompt_tokens + self.usage.completion_tokens;
        }
        self.calls.clear();
        looping::keep_start(&mut self.content);
        looping::keep_start(&mut self.reasoning);
        if self.content.is_empty() && self.reasoning.is_empty() {
            self.reasoning.push('…');
        }
    }

    pub(super) fn finish(self) -> Result<AssistantTurn, LlmError> {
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
pub(super) fn push_text(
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

pub(super) fn stream_error(error: &Value) -> LlmError {
    let msg = error["message"]
        .as_str()
        .or_else(|| error.as_str())
        .unwrap_or("erreur inconnue")
        .to_string();
    LlmError::Stream(msg)
}

pub(super) fn parse_usage(usage: &Value) -> Usage {
    let details = &usage["prompt_tokens_details"];
    // Each service has its own name for them: the first one given counts.
    let first = |counts: &[&Value]| counts.iter().find_map(|count| count.as_u64()).unwrap_or(0);
    Usage {
        prompt_tokens: usage["prompt_tokens"].as_u64().unwrap_or(0),
        completion_tokens: usage["completion_tokens"].as_u64().unwrap_or(0),
        total_tokens: usage["total_tokens"].as_u64().unwrap_or(0),
        // DeepSeek names it apart; OpenAI and llama.cpp nest it.
        cached_tokens: first(&[
            &usage["prompt_cache_hit_tokens"],
            &details["cached_tokens"],
            &usage["cached_tokens"],
        ]),
        // OpenAI and OpenRouter, then Alibaba.
        cache_write_tokens: first(&[
            &details["cache_write_tokens"],
            &details["cache_creation_input_tokens"],
            &usage["cache_creation_input_tokens"],
        ]),
    }
}

pub(super) fn parse_timings(timings: &Value) -> Timings {
    Timings {
        cache_n: timings["cache_n"].as_u64().unwrap_or(0),
        prompt_n: timings["prompt_n"].as_u64().unwrap_or(0),
        prompt_ms: timings["prompt_ms"].as_f64().unwrap_or(0.0),
        predicted_n: timings["predicted_n"].as_u64().unwrap_or(0),
        predicted_ms: timings["predicted_ms"].as_f64().unwrap_or(0.0),
    }
}
