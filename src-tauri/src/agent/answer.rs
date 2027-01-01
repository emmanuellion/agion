//! Asks the model for one answer: context, parameters, stream, retries.

use super::*;

impl Run<'_> {
    /// One model request, with context preparation and retries.
    pub(super) async fn ask_model(
        &mut self,
        session: &mut Session,
        step: u32,
        nudge: Option<String>,
    ) -> Result<(AssistantTurn, Duration, Duration), AgentError> {
        let structured = self.cfg.agent.structured_tools && self.client.is_local();
        let mut system = self.system.clone();
        if structured {
            system.push_str(&prompt::structured_protocol(&self.sent));
        }
        // What the conversation aims at, set with `/goal`: given at every step.
        if let Some(goal) = goal::current(session) {
            system.push_str(&format!("\n\n{}\n", goal::rule(goal)));
        }
        let note = match (self.answer_only, nudge) {
            (true, _) => Some(ANSWER_NOW.to_string()),
            (false, nudge) => nudge,
        };
        // With the envelope protocol the tools live in the prompt.
        let wire_tools = if structured {
            Vec::new()
        } else {
            self.sent.clone()
        };
        let mut params = self.chat_params(structured);
        // It went round in circles: less thinking for this answer.
        if self.loops > 0 {
            params.reasoning_effort = calmer(&params.reasoning_effort).to_string();
        }

        // With the files of the conversation, deleted with it. A sub-agent uses
        // those of the one that started it.
        let results = crate::attachments::dir(self.data_dir, &self.tools.session)
            .ok()
            .filter(|_| {
                !self
                    .cfg
                    .tools
                    .disabled
                    .iter()
                    .any(|name| name == "read_file")
            });
        let mut shortened = 0;
        let (mut turn, waiting, writing) = loop {
            let prepared = crate::context::prepare(
                self.client,
                self.cfg,
                session,
                &system,
                &self.sent,
                self.budget,
                structured,
                self.tools.vision.then_some(self.data_dir),
                self.data_dir,
                results.as_deref(),
                self.host.cancel_token(),
            )
            .await;
            self.report_context(session, &prepared).await;
            // Results left the context: reading them again is not a loop.
            if prepared.summarized_messages > 0
                || prepared.shortened
                || prepared.dropped > self.dropped
            {
                self.seen.clear();
                self.folders.clear();
            }
            self.dropped = prepared.dropped;
            let mut messages = prepared.messages;
            // Before the note, which the next request will not carry.
            if self.cfg.server.disk_cache
                && self.cfg.model.provider == ModelProvider::Local
                && matches!(self.mode, Mode::Normal | Mode::Plan)
            {
                self.client.keep_request(&messages, &wire_tools, &params);
            }
            if matches!(self.mode, Mode::Normal | Mode::Plan) {
                self.client.keep_asked(&messages, &wire_tools, &params);
            }
            if let Some(note) = &note {
                crate::context::add_note(&mut messages, note);
            }
            match self
                .stream_with_retries(session, step, &messages, &wire_tools, &params)
                .await
            {
                Ok(answered) => {
                    learn_ratio(session, prepared.estimate, answered.0.usage.prompt_tokens);
                    break answered;
                }
                // The window is smaller than believed: remember it and compact.
                Err(AgentError::Llm(error)) if error.is_overflow() && shortened < MAX_SHORTENED => {
                    shortened += 1;
                    self.budget = (self.budget.min(prepared.tokens) * 6 / 10).max(1024);
                    self.host.emit(AgentEvent::Activity {
                        session_id: session.id.clone(),
                        text: "Conversation trop longue pour le model, je la raccourcis".into(),
                    });
                }
                Err(error) => return Err(error),
            }
        };
        if structured && turn.tool_calls.is_empty() {
            apply_envelope(&mut turn, step)?;
        }
        Ok((turn, waiting, writing))
    }

    /// Tells the host how full the context is, and saves a fresh summary.
    pub(super) async fn report_context(
        &self,
        session: &Session,
        prepared: &crate::context::PreparedContext,
    ) {
        let session_id = session.id.clone();
        if prepared.summarized_messages > 0 || prepared.shortened {
            self.host.persist(session).await;
        }
        if prepared.shortened {
            self.host.emit(AgentEvent::Activity {
                session_id: session_id.clone(),
                text: "Vieux résultats de tools raccourcis".into(),
            });
        }
        if prepared.summarized_messages > 0 {
            self.host.emit(AgentEvent::ContextCompacted {
                session_id: session_id.clone(),
                summarized_messages: prepared.summarized_messages,
                tokens: prepared.tokens,
                budget: prepared.budget,
            });
        }
        if prepared.dropped > 0 {
            self.host.emit(AgentEvent::ContextTrimmed {
                session_id: session_id.clone(),
                dropped: prepared.dropped,
            });
        }
        self.host.emit(AgentEvent::Context {
            session_id,
            tokens: prepared.tokens,
            budget: prepared.budget,
        });
    }

    pub(super) fn chat_params(&self, structured: bool) -> ChatParams {
        ChatParams {
            temperature: self.cfg.agent.temperature,
            top_p: self.cfg.agent.top_p,
            max_tokens: self.max_tokens,
            reasoning_effort: self.cfg.agent.reasoning_effort.clone(),
            grammar: structured.then(|| {
                let names: Vec<String> = self
                    .sent
                    .iter()
                    .filter(|_| !self.answer_only)
                    .filter_map(|tool| tool["function"]["name"].as_str().map(str::to_string))
                    .collect();
                crate::grammar::tool_envelope(&names)
            }),
        }
    }

    /// Streams the answer, asking again when it fails for a passing reason.
    /// Returns the turn, the wait for the first token and the time spent writing.
    pub(super) async fn stream_with_retries(
        &self,
        session: &Session,
        step: u32,
        messages: &[Value],
        wire_tools: &[Value],
        params: &ChatParams,
    ) -> Result<(AssistantTurn, Duration, Duration), AgentError> {
        let session_id = session.id.as_str();
        let mut attempt = 0;
        loop {
            self.partial
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            let mut first_token = None;
            let sent = Instant::now();
            let outcome = {
                let mut on_delta = |kind: DeltaKind, text: &str| {
                    first_token.get_or_insert_with(Instant::now);
                    if matches!(kind, DeltaKind::Content) {
                        self.partial
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .push_str(text);
                    }
                    self.host.emit(AgentEvent::Delta {
                        session_id: session_id.to_string(),
                        kind: delta_kind(kind).into(),
                        text: text.to_string(),
                    });
                };
                let stream = self.client.stream_chat(
                    messages,
                    wire_tools,
                    params,
                    self.host.cancel_token(),
                    &mut on_delta,
                );
                tokio::pin!(stream);
                let mut saved = 0;
                loop {
                    tokio::select! {
                        outcome = &mut stream => break outcome,
                        _ = tokio::time::sleep(DRAFT_EVERY) => {
                            let text = self.partial.lock().unwrap_or_else(|e| e.into_inner()).clone();
                            if text.len() > saved {
                                saved = text.len();
                                let mut copy = session.clone();
                                copy.draft = Some(text);
                                self.host.persist(&copy).await;
                            }
                        }
                    }
                }
            };
            let error = match outcome {
                Ok(turn) => {
                    self.partial
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .clear();
                    let waiting = first_token.map(|first| first - sent).unwrap_or_default();
                    let writing = first_token.map(|start| start.elapsed()).unwrap_or_default();
                    return Ok((turn, waiting, writing));
                }
                Err(LlmError::Cancelled) => return Err(AgentError::Cancelled),
                Err(error) => error,
            };
            let offline = self.host.unattended() && matches!(error, LlmError::Http(_));
            let retries = match &error {
                _ if offline => OFFLINE_RETRIES,
                LlmError::Http(_) if step == 1 => FIRST_RETRIES,
                error => error.retries(),
            };
            let wait = match error.retry_after() {
                Some(seconds) => Duration::from_secs(seconds),
                None if offline => Duration::from_millis(1500 << attempt).min(OFFLINE_WAIT),
                None => Duration::from_millis(1500 << attempt),
            };
            // A used up quota that says when it comes back: worth waiting for, unless
            // another model can go on at once (the caller switches to it).
            let takes_over = self.spare
                || self.mode == Mode::Normal
                    && !self.host.unattended()
                    && self.cfg.takes_over().is_some();
            if !takes_over
                && matches!(error, LlmError::Api { status: 429, .. })
                && wait > MAX_WAIT
                && wait <= MAX_LIMIT
            {
                self.host.emit(AgentEvent::Activity {
                    session_id: session_id.to_string(),
                    text: resumes_at(crate::sessions::now_ms() / 1000 + wait.as_secs() as i64),
                });
                tokio::select! {
                    _ = tokio::time::sleep(wait) => continue,
                    _ = crate::llm::cancelled(self.host.cancel_token()) => return Err(AgentError::Cancelled),
                }
            }
            if attempt >= retries || wait > MAX_WAIT {
                return Err(error.into());
            }
            attempt += 1;
            if first_token.is_some() {
                self.host.emit(AgentEvent::Restarted {
                    session_id: session_id.to_string(),
                });
            }
            self.host.emit(AgentEvent::Activity {
                session_id: session_id.to_string(),
                text: format!("Le model ne répond pas, nouvel essai ({attempt}/{retries})"),
            });
            tokio::select! {
                _ = tokio::time::sleep(wait) => {}
                _ = crate::llm::cancelled(self.host.cancel_token()) => return Err(AgentError::Cancelled),
            }
        }
    }
}

/// A call the model wrote in its answer instead of making it. A mark alone is
/// not enough, since an answer may talk about these formats: a known tool must
/// follow it.
pub(super) fn is_text_call(
    content: Option<&str>,
    finish_reason: Option<&str>,
    definitions: &[Value],
) -> bool {
    let content = content.unwrap_or("").trim();
    if content.is_empty() {
        return finish_reason == Some("tool_calls");
    }
    CALL_MARKS.iter().any(|mark| {
        content.match_indices(mark).any(|(start, _)| {
            let after: String = content[start + mark.len()..].chars().take(80).collect();
            definitions
                .iter()
                .filter_map(|tool| tool["function"]["name"].as_str())
                .any(|name| after.contains(name))
        })
    })
}

pub(super) fn text_call_nudge() -> String {
    "(Agion) Ton dernier appel d'outil était écrit dans ta réponse : il n'a pas été exécuté. \
     Refais-le maintenant avec le vrai mécanisme d'appel d'outil."
        .into()
}

/// Learns how far our token estimate is from the server's count.
pub(super) fn learn_ratio(session: &mut Session, estimate: Option<usize>, counted: u64) {
    if let Some(estimate) = estimate.filter(|&estimate| estimate > 0 && counted > 0) {
        session.token_ratio = Some((counted as f64 / estimate as f64).clamp(0.5, 1.5));
    }
}

/// Tokens one answer may write. 0 means automatic: a quarter of the window
/// for a local model, whose small window must still fit whole files; for an
/// API, Claude's ratio (128k out of a 1M window), 4096 at least. No answer
/// gets more than a quarter of the window.
/// Asked once when the answer was cut in the reasoning: the model planned
/// whole files in its head instead of writing them with the tools.
pub(super) fn cut_in_reasoning_nudge(max_tokens: u32) -> String {
    format!(
        "(Agion) Ta réponse précédente a été coupée pendant ta réflexion, à la limite de {max_tokens} tokens. \
         Réfléchis brièvement, puis agis tout de suite : un appel d'outil à la fois. \
         N'écris pas le contenu des fichiers dans ta réflexion, écris-le directement avec l'outil."
    )
}

/// Asked when the answer was stopped because it went round in circles.
pub(super) const LOOPING: &str = "(Agion) Ta réponse précédente tournait en rond : elle répétait sans fin les mêmes passages, je l'ai arrêtée, et rien n'a été exécuté. \
     Ne la reprends pas. Prends tout de suite l'hypothèse la plus simple et essaie-la avec un outil : \
     un résultat, même faux, t'en dira plus. Des données longues ou répétitives se fabriquent par un petit programme, elles ne s'écrivent pas à la main. \
     Si le travail demande un fichier, écris-en une première version maintenant, tu l'amélioreras ensuite. Si tu as déjà ce qu'il faut, réponds.";

/// A lower effort, when the one set is above it.
fn calmer(effort: &str) -> &str {
    let rank = |level| crate::config::EFFORTS.iter().position(|e| *e == level);
    if rank(effort) > rank("low") {
        "low"
    } else {
        effort
    }
}

pub(super) fn output_limit(setting: u32, window: usize, local: bool) -> u32 {
    let wanted = match setting {
        0 if local => window / 4,
        0 => (window * 128 / 1000).max(4096),
        _ => setting as usize,
    };
    wanted.min(window / 4).max(256) as u32
}

/// Below a few milliseconds of writing, the rate says nothing.
pub(super) fn tokens_per_second(tokens: u64, writing: Duration) -> Option<f64> {
    let seconds = writing.as_secs_f64();
    (tokens > 0 && seconds >= 0.05).then_some(tokens as f64 / seconds)
}

/// The answer's text with its spacing normalised, None when empty.
pub(super) fn normalized_answer(content: Option<&str>) -> Option<String> {
    content
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|text| !text.is_empty())
}

pub(super) fn delta_kind(kind: DeltaKind) -> &'static str {
    match kind {
        DeltaKind::Content => "content",
        DeltaKind::Reasoning => "reasoning",
        DeltaKind::ToolCall => "tool_call",
    }
}

/// Under the JSON envelope protocol, the call or the answer arrives as text.
pub(super) fn apply_envelope(turn: &mut AssistantTurn, step: u32) -> Result<(), AgentError> {
    match turn
        .content
        .as_deref()
        .and_then(crate::grammar::parse_envelope)
    {
        Some(crate::grammar::Envelope::Tool { name, arguments }) => {
            turn.tool_calls = vec![ToolCall::new(
                format!("s{step}_json_0"),
                name,
                arguments.to_string(),
            )];
            turn.content = None;
        }
        Some(crate::grammar::Envelope::Answer(answer)) => turn.content = Some(answer),
        None => return Err(LlmError::Parse("réponse hors du protocole JSON".into()).into()),
    }
    Ok(())
}
