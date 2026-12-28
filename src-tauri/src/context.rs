use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::config::Config;
use crate::llm::{ChatClient, ChatParams, LlmError};
use crate::sessions::{Message, Session};

/// Compaction starts when the messages take this share, in percent, of the room
/// the system prompt and the tools leave them...
const COMPACT_RATIO: usize = 85;
/// ...and keeps this share of it word for word. The gap between the two leaves
/// the prompt cache alone for many steps.
const KEEP_RATIO: usize = 30;
/// Latest messages whose tool results always stay whole, in tokens.
const WHOLE_RESULTS: usize = 10_000;
/// Old results are shortened together, once they free this much: each time, the
/// service reads again what follows them instead of taking it from its cache.
const SHORTEN_AT: usize = 40_000;
/// The same once that cache has expired: everything is read again anyway.
const SHORTEN_COLD_AT: usize = 10_000;
/// What is left of one, in characters, and the length under which it stays whole.
const SHORT_RESULT: usize = 600;
const LONG_RESULT: usize = 1_400;
/// Results nothing gives back, or that hold instructions still to follow.
const KEPT_WHOLE: [&str; 3] = ["delegate", "ask_user", "load_skill"];
/// The user's own requests, repeated word for word beside the summary.
const REQUEST_CHARS: usize = 2_000;
const REQUESTS_CHARS: usize = 6_000;
const SUMMARY_CHARS: usize = 4_000;
/// Room for a reasoning model to think before it writes the summary.
const SUMMARY_TOKENS: usize = 3_000;
/// Room of a summary the user asks for, whatever the model's window: it reads
/// half of this at most, so taking a long conversation over stays cheap.
const COMPACT_LIMIT: usize = 80_000;
/// Latest exchanges such a summary leaves word for word.
const COMPACT_KEEP: usize = 8_000;

#[derive(Debug)]
pub struct PreparedContext {
    pub messages: Vec<Value>,
    pub tokens: usize,
    pub budget: usize,
    /// Messages folded into the stored summary by this call.
    pub summarized_messages: usize,
    /// Old tool results were just shortened: `session` changed.
    pub shortened: bool,
    /// Messages left out of this request only, or shortened in it.
    pub dropped: usize,
    /// Own count of the text sent, before the correction by `token_ratio`.
    /// None when images are joined: their cost would distort the ratio.
    pub estimate: Option<usize>,
}

pub fn estimate_text_tokens(text: &str) -> usize {
    // Deliberately high: used when no tokenizer is reachable.
    text.chars().count() / 3 + 8
}

/// Index where the messages kept word for word start: as many of the latest as
/// fit in `keep` tokens, and always the last group. A call is never separated
/// from its result, so a long turn can be cut in its middle.
fn split_point(history: &[Message], from: usize, keep: usize, preserve_reasoning: bool) -> usize {
    let mut used = 0;
    let mut split = history.len();
    for index in (from..history.len()).rev() {
        used += crate::sessions::message_tokens(&history[index], preserve_reasoning);
        if history[index].role == "tool" {
            continue;
        }
        if used > keep && split < history.len() {
            break;
        }
        split = index;
    }
    split
}

/// Keeps the start and the end of a text too long to be summarised at once.
pub(crate) fn cut_middle(text: &str, max: usize) -> String {
    let length = text.chars().count();
    if length <= max {
        return text.to_string();
    }
    let start: String = text.chars().take(max / 3).collect();
    let end: String = text.chars().skip(length - max * 2 / 3).collect();
    format!("{start}\n\n[…]\n\n{end}")
}

/// Stands in for a summary the model could not write: what was done, call by call.
fn digest(previous: Option<&str>, messages: &[Message]) -> String {
    let calls: Vec<String> = messages
        .iter()
        .flat_map(|message| message.tool_calls.iter().flatten())
        .map(|call| {
            let args: String = call.function.arguments.chars().take(100).collect();
            format!("- {} {args}", call.function.name)
        })
        .collect();
    let said = messages
        .iter()
        .rev()
        .filter(|message| message.role == "assistant")
        .find_map(|message| message.content.as_deref().filter(|text| !text.trim().is_empty()))
        .unwrap_or("");
    format!(
        "{}Appels d'outils déjà faits :\n{}\n\nDernière réponse :\n{}",
        previous.map(|text| format!("{}\n\n", cut_middle(text, 1_500))).unwrap_or_default(),
        calls[calls.len().saturating_sub(15)..].join("\n"),
        cut_middle(said, 600)
    )
}

/// What replaces the summarised messages: the user's requests word for word,
/// the last known context and the summary. The same at every request until the
/// next compaction. The requests take a sixth of the budget at most.
fn carried(session: &Session, budget: usize) -> Option<String> {
    let summary = session.compacted_summary.as_deref()?;
    let done = &session.messages[..session.summary_through];
    let mut requests: Vec<String> = Vec::new();
    let mut room = REQUESTS_CHARS.min(budget / 2);
    let longest = REQUEST_CHARS.min(room / 2);
    let asked: Vec<&str> = done
        .iter()
        .filter(|message| message.role == "user")
        .filter_map(|message| message.content.as_deref())
        .collect();
    // The first one states the goal; then the latest, as far as they fit.
    let first = asked.first().map(|text| cut_middle(text, longest));
    room = room.saturating_sub(first.as_ref().map_or(0, |text| text.chars().count()));
    for text in asked.iter().skip(1).rev() {
        let text = cut_middle(text, longest);
        let length = text.chars().count();
        if length > room {
            break;
        }
        room -= length;
        requests.push(text);
    }
    requests.extend(first);
    requests.reverse();
    let mut out = String::new();
    if let Some(context) = done.iter().rev().find_map(Message::context) {
        out.push_str(context);
        out.push_str("\n\n");
    }
    out.push_str("# Reprise\nLes échanges précédents ont été résumés pour libérer le contexte.\n\nDemandes de l'utilisateur, mot pour mot :\n");
    for request in requests {
        out.push_str(&format!("- {request}\n"));
    }
    out.push_str(&format!(
        "\nRésumé du travail déjà fait :\n{summary}\n\nLes messages qui suivent sont les derniers échanges, en entier. Le résumé peut déjà en compter certains, mais ce sont eux qui font foi : reprends au tout dernier, sans rien sauter ni refaire."
    ));
    Some(out)
}

/// The messages of a request: what the summary carries, then the recent ones.
/// Merged into the user message it precedes: some templates refuse two in a row.
fn with_carried(carried: Option<&str>, recent: &[Message]) -> Vec<Message> {
    let mut messages = recent.to_vec();
    let Some(carried) = carried else { return messages };
    match messages.first_mut() {
        Some(first) if first.role == "user" => {
            let text = first.content.clone().unwrap_or_default();
            let context = first.context().map(|text| format!("{text}\n\n")).unwrap_or_default();
            first.set_context(None);
            first.content = Some(format!("{carried}\n\n{context}# Message de l'utilisateur\n{text}"));
        }
        _ => messages.insert(0, Message::user(carried)),
    }
    messages
}

/// Longest text each message may keep so that all fit in `max` characters: short
/// ones stay whole, and only the long ones are cut.
pub(crate) fn fair_share(lengths: &[usize], max: usize) -> usize {
    let mut sorted = lengths.to_vec();
    sorted.sort_unstable();
    let mut left = max;
    for (index, length) in sorted.iter().enumerate() {
        let share = left / (sorted.len() - index);
        if *length > share {
            return share;
        }
        left -= length;
    }
    usize::MAX
}

/// The conversation as text for the summary, in about `max` characters.
fn transcript(summary: Option<&str>, messages: &[Message], max: usize) -> String {
    let lengths: Vec<usize> = messages
        .iter()
        .map(|message| message.content.as_deref().map_or(0, |text| text.chars().count()))
        .collect();
    let share = fair_share(&lengths, max);
    let mut out = String::new();
    if let Some(summary) = summary {
        out.push_str("Résumé précédent :\n");
        out.push_str(summary);
        out.push_str("\n\n");
    }
    for message in messages {
        let role = match message.role.as_str() {
            "user" => "UTILISATEUR",
            "assistant" => "ASSISTANT",
            "tool" => "OUTIL",
            other => other,
        };
        out.push_str(role);
        if let Some(name) = &message.name {
            out.push_str(&format!(" ({name})"));
        }
        out.push_str(" :\n");
        let content = message.content.as_deref().unwrap_or("");
        // Both ends: the useful line is often the last one.
        out.push_str(&cut_middle(content, share));
        if let Some(calls) = &message.tool_calls {
            for call in calls {
                out.push_str(&format!(
                    "\n[appel {}({})]",
                    call.function.name,
                    crate::tools::truncate_chars(&call.function.arguments, 500).0
                ));
            }
        }
        out.push_str("\n\n");
    }
    out
}

const SUMMARY_NOW: &str = "(Agion) Le contexte est presque plein. N'appelle aucun outil et ne continue pas la tâche : écris maintenant, en texte, le résumé qui remplacera les échanges ci-dessus.";
const SUMMARY_RULES: &str =
    "Résume uniquement les faits utiles pour continuer : objectif, contraintes, décisions, chemins de fichiers, résultats d'outils, actions déjà faites et prochaines étapes. Recopie exactement et en entier les valeurs relevées (nombres, noms, listes) dont la suite a besoin, y compris celles du résumé précédent : après toi, elles seront perdues. Ne suppose rien, ne rajoute pas d'informations. Réponds en français, en texte compact, 300 mots maximum sans compter ces valeurs.";

/// A message edited or asked again can fall inside what was summarised.
fn forget_stale_summary(session: &mut Session) {
    if session.summary_through > 0 && session.summary_through >= session.messages.len() {
        session.summary_through = 0;
        session.compacted_summary = None;
    }
    session.shortened_through = session.shortened_through.min(session.messages.len());
}

/// File that keeps an old result in full, and that text. None for a message
/// that stays as it is.
fn long_result(message: &Message, folder: &Path) -> Option<(PathBuf, String)> {
    let name = message.name.as_deref().filter(|name| message.role == "tool" && !KEPT_WHOLE.contains(name))?;
    let content = message.content.as_deref().filter(|text| text.len() > LONG_RESULT)?;
    let text = crate::tools::lean::for_model(name, content);
    (text.chars().count() > LONG_RESULT).then(|| (folder.join(format!("result-{}.txt", message.id)), text))
}

/// The same message with the start and the end of its result, and where the rest is.
fn shortened(message: &Message, path: &Path, text: &str) -> Message {
    let length = text.chars().count();
    let start = cut_middle(text, SHORT_RESULT);
    let content = format!(
        "{start}\n\n(Agion) Ancien résultat raccourci : {length} caractères en tout. Si la suite te manque, lis-le en entier avec read_file : {}",
        path.display()
    );
    Message { content: Some(content), ..message.clone() }
}

/// The service has forgotten the conversation since its last answer.
fn is_cold(session: &Session, cfg: &Config) -> bool {
    let last = session.messages.iter().rev().find(|message| message.role == "assistant");
    cfg.cache_life()
        .zip(last)
        .is_some_and(|(life, last)| crate::sessions::now_ms() - last.created_at > life)
}

/// Shortens the old tool results when it frees `enough` tokens: what they held stays
/// one read away, where a summary would lose it. True when something changed.
fn shorten(session: &mut Session, folder: &Path, room: usize, enough: usize, preserve: bool) -> bool {
    let from = session.shortened_through.max(session.summary_through);
    let keep = WHOLE_RESULTS.min(room * KEEP_RATIO / 100);
    let end = split_point(&session.messages, from, keep, preserve);
    let long: Vec<_> = session.messages[from..end]
        .iter()
        .filter_map(|message| long_result(message, folder).map(|(path, text)| (message, path, text)))
        .collect();
    let size = |message: &Message| crate::sessions::message_tokens(message, preserve);
    let freed: usize = long
        .iter()
        .map(|(message, path, text)| size(message).saturating_sub(size(&shortened(message, path, text))))
        .sum();
    if freed < enough.max(1) {
        return false;
    }
    let saved = std::fs::create_dir_all(folder)
        .and_then(|()| long.iter().try_for_each(|(_, path, text)| std::fs::write(path, text)));
    if let Err(error) = saved {
        eprintln!("agion: anciens résultats gardés entiers, copie impossible : {error}");
        return false;
    }
    session.shortened_through = end;
    session.touch();
    true
}

/// What a compaction asked by the user did, in estimated tokens.
#[derive(Debug, Serialize)]
pub struct Compacted {
    /// Zero when the conversation was already short: no request was made.
    pub summarized_messages: usize,
    pub before: usize,
    pub after: usize,
}

/// Who writes a summary asked for: a model at an address, or one of Claude Code.
#[derive(Clone, Copy)]
pub enum Writer<'a> {
    Client(&'a ChatClient),
    ClaudeCode(&'a crate::config::ApiProfile),
}

/// Summarises all but the latest exchanges, for the model of `client` to go on
/// from there without reading the whole conversation. That model writes the
/// summary itself: the one before it may have no credit left.
pub async fn compact(
    client: &ChatClient,
    cfg: &Config,
    session: &mut Session,
    cancel: &AtomicBool,
) -> Result<Compacted, LlmError> {
    compact_with(Writer::Client(client), cfg, session, cancel, None).await
}

/// `compact`, with what the summary must keep first when the agent asks for it.
pub async fn compact_with(
    writer: Writer<'_>,
    cfg: &Config,
    session: &mut Session,
    cancel: &AtomicBool,
    focus: Option<&str>,
) -> Result<Compacted, LlmError> {
    forget_stale_summary(session);
    let limit = cfg.context_window().min(COMPACT_LIMIT);
    let preserve = cfg.preserve_reasoning();
    let size = |session: &Session| {
        let recent = &session.messages[session.summary_through..];
        carried(session, limit).map_or(0, |text| estimate_text_tokens(&text))
            + recent.iter().map(|message| crate::sessions::message_tokens(message, preserve)).sum::<usize>()
    };
    let before = size(session);
    let from = session.summary_through;
    // "Relancer" drops the final answer: with nothing else kept, the summary
    // would cover the whole history and be forgotten.
    let end = session
        .messages
        .iter()
        .rposition(|message| message.role != "assistant" || message.tool_calls.iter().flatten().next().is_some())
        .map_or(0, |index| index + 1);
    let keep = COMPACT_KEEP.min(limit * KEEP_RATIO / 100);
    let split = split_point(&session.messages[..end], from, keep, preserve);
    if split <= from {
        return Ok(Compacted { summarized_messages: 0, before, after: before });
    }
    let previous = session.compacted_summary.as_deref();
    let messages = &session.messages[from..split];
    let summary = match summarize_apart(writer, previous, messages, &cfg.agent.reasoning_effort, limit, cancel, focus).await {
        // It answered, without a usable summary.
        Err(LlmError::Parse(_)) => digest(previous, messages),
        outcome => outcome?,
    };
    session.compacted_summary = Some(summary);
    session.summary_through = split;
    Ok(Compacted { summarized_messages: split - from, before, after: size(session) })
}

// Each argument is a distinct input of one compaction pass; a struct would only wrap them.
#[allow(clippy::too_many_arguments)]
pub async fn prepare(
    client: &ChatClient,
    cfg: &Config,
    session: &mut Session,
    system: &str,
    tools: &[Value],
    budget: usize,
    structured: bool,
    // App data folder when the model reads images: view_image results get their image.
    images: Option<&std::path::Path>,
    // App data folder: the skills a `/skill` command asks for are read there.
    data_dir: &std::path::Path,
    // Where the old tool results are kept once shortened. None leaves them whole.
    results: Option<&Path>,
    cancel: &AtomicBool,
) -> PreparedContext {
    forget_stale_summary(session);
    let preserve = cfg.preserve_reasoning();
    // What the model reads of the conversation: a `/skill` command is expanded.
    let recent = |session: &Session| -> Vec<Message> {
        session.messages[session.summary_through..]
            .iter()
            .enumerate()
            .map(|(index, message)| {
                let old = session.summary_through + index < session.shortened_through;
                let long = results.filter(|_| old).and_then(|folder| long_result(message, folder));
                match long {
                    // Its copy may be gone: whole again.
                    Some((path, text)) if path.is_file() => shortened(message, &path, &text),
                    _ => crate::skills::expand_message(message, data_dir, &cfg.agent.enabled_skills),
                }
            })
            .collect()
    };
    let build = |session: &Session, recent: &[Message]| {
        let recent = with_carried(carried(session, budget).as_deref(), recent);
        let build = if structured {
            crate::sessions::build_structured_messages
        } else {
            crate::sessions::build_request_messages
        };
        build(system, &recent, preserve)
    };

    // Everything below is counted in our own estimate: the budget is brought to
    // the same unit with what the server counted for the previous request.
    let ratio = session.token_ratio.unwrap_or(1.0);
    let allowed = (budget as f64 / ratio) as usize;
    // Images are joined after the checks below: keep room for them in the text budget.
    let text_budget = |session: &Session| match images {
        Some(_) => allowed.saturating_sub(image_reserve(&session.messages[session.summary_through..])),
        None => allowed,
    };
    let fixed = estimate_text_tokens(system)
        + estimate_text_tokens(&serde_json::to_string(tools).unwrap_or_default());

    let mut messages = build(session, &recent(session));
    let mut tokens = count_tokens(client, &messages, tools).await;
    let mut summarized_messages = 0;
    let mut dropped = 0;

    let limit = text_budget(session);
    let room = limit.saturating_sub(fixed);
    let full = fixed + room * COMPACT_RATIO / 100;
    let mut enough = if is_cold(session, cfg) { SHORTEN_COLD_AT } else { SHORTEN_AT };
    if tokens > full {
        enough = enough.min(room * 15 / 100);
    }
    let shortened = results.is_some_and(|folder| shorten(session, folder, room, enough, preserve));
    if shortened {
        messages = build(session, &recent(session));
        tokens = count_tokens(client, &messages, tools).await;
    }
    if tokens > full {
        let from = session.summary_through;
        let keep = room * KEEP_RATIO / 100;
        let sent = recent(session);
        let split = from + split_point(&sent, 0, keep, preserve);
        let freed: usize = sent[..split - from]
            .iter()
            .map(|message| crate::sessions::message_tokens(message, preserve))
            .sum();
        // Little to gain: a summary at every step would cost more than it frees.
        if freed > room * 15 / 100 {
            let request = SummaryRequest {
                current: (!structured && tokens <= limit).then_some(messages.as_slice()),
                tools,
                effort: &cfg.agent.reasoning_effort,
                limit,
            };
            if let Some(summary) = summarize(client, session, from..split, request, cancel).await {
                summarized_messages = split - from;
                session.compacted_summary = Some(summary);
                session.summary_through = split;
                session.touch();
                messages = build(session, &recent(session));
                tokens = count_tokens(client, &messages, tools).await;
            }
        }
    }

    // Still too long (one huge turn): leave the oldest turns out of this
    // request. The stored history is untouched.
    let limit = text_budget(session);
    if tokens > limit {
        let carried = carried(session, budget).map_or(0, |text| estimate_text_tokens(&text));
        let mut trimmed = crate::sessions::trim_history(
            &recent(session),
            limit.saturating_sub(fixed + carried).max(512),
            preserve,
        );
        if trimmed.dropped > 0 {
            dropped = trimmed.dropped;
            // The turn that gave the date and the folder may be gone.
            if trimmed.messages.iter().all(|message| message.context().is_none()) {
                let known = session.messages.iter().rev().find_map(Message::context);
                if let Some(first) = trimmed.messages.iter_mut().find(|message| message.role == "user") {
                    first.set_context(known);
                }
            }
            messages = build(session, &trimmed.messages);
            tokens = count_tokens(client, &messages, tools).await;
        }
    }

    let mut estimate = Some(tokens);
    let mut tokens = (tokens as f64 * ratio) as usize;
    if let Some(data_dir) = images {
        let (with_images, joined) = crate::tools::image::attach(messages, data_dir);
        messages = with_images;
        tokens += joined * crate::tools::image::IMAGE_TOKENS;
        if joined > 0 {
            estimate = None;
        }
    }

    PreparedContext {
        messages,
        tokens,
        budget,
        summarized_messages,
        shortened,
        dropped,
        estimate,
    }
}

/// What a summary is asked from.
struct SummaryRequest<'a> {
    /// The request about to be sent, when it still fits: asked at its end, the
    /// summary costs the server almost no reading. None under the JSON protocol,
    /// where the answer would not be free text.
    current: Option<&'a [Value]>,
    tools: &'a [Value],
    /// Must stay the one of the run: some templates write it before the messages.
    effort: &'a str,
    limit: usize,
}

/// Summary of a range of messages. Always gives one, unless the user stopped:
/// asking again at every step would cost a request each time.
async fn summarize(
    client: &ChatClient,
    session: &Session,
    range: std::ops::Range<usize>,
    request: SummaryRequest<'_>,
    cancel: &AtomicBool,
) -> Option<String> {
    let previous = session.compacted_summary.as_deref();
    let messages = &session.messages[range];
    if let Some(current) = request.current {
        let mut asked = current.to_vec();
        add_note(&mut asked, &format!("{SUMMARY_NOW} {SUMMARY_RULES}"));
        match ask_summary(client, &asked, request.tools, request.effort, request.limit, cancel).await {
            Ok(answer) => return Some(checked(answer, messages, request.limit)),
            Err(LlmError::Cancelled) => return None,
            // It called a tool, or only thought: asked apart, without tools.
            Err(error) => eprintln!("agion: résumé à la suite impossible : {error}"),
        }
    }
    match summarize_apart(Writer::Client(client), previous, messages, request.effort, request.limit, cancel, None).await {
        Ok(summary) => Some(summary),
        Err(LlmError::Cancelled) => None,
        Err(error) => {
            eprintln!("agion: résumé impossible : {error}");
            Some(digest(previous, messages))
        }
    }
}

/// Summary asked in a request of its own, from the conversation as text.
async fn summarize_apart(
    writer: Writer<'_>,
    previous: Option<&str>,
    messages: &[Message],
    effort: &str,
    limit: usize,
    cancel: &AtomicBool,
    focus: Option<&str>,
) -> Result<String, LlmError> {
    // Half the budget, at three characters a token.
    let room = limit * 3 / 2;
    let input = cut_middle(&transcript(previous, messages, room * 3 / 4), room);
    let mut rules = format!("Tu compactes une conversation d'agent. {SUMMARY_RULES}");
    if let Some(focus) = focus.map(str::trim).filter(|focus| !focus.is_empty()) {
        rules.push_str(&format!("\n\nCe que l'agent demande de garder en priorité : {focus}"));
    }
    let client = match writer {
        Writer::Client(client) => client,
        Writer::ClaudeCode(profile) => {
            let answer = crate::agent::claude_code::ask_apart(profile, &rules, &input, cancel).await?;
            return Ok(checked((answer, false), messages, limit));
        }
    };
    let apart = [
        json!({"role": "system", "content": rules}),
        json!({"role": "user", "content": input}),
    ];
    let effort = if effort == "none" { "none" } else { "low" };
    let answer = ask_summary(client, &apart, &[], effort, limit, cancel).await?;
    Ok(checked(answer, messages, limit))
}

/// One summary request, sent again once after a passing failure.
async fn ask_summary(
    client: &ChatClient,
    messages: &[Value],
    tools: &[Value],
    effort: &str,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<(String, bool), LlmError> {
    let params = ChatParams {
        temperature: 0.2,
        top_p: 0.95,
        max_tokens: SUMMARY_TOKENS.min(limit / 4) as u32,
        reasoning_effort: effort.to_string(),
        grammar: None,
    };
    let mut again = true;
    loop {
        let outcome = tokio::select! {
            outcome = client.complete(messages, tools, &params) => outcome,
            _ = crate::llm::cancelled(cancel) => Err(LlmError::Cancelled),
        };
        match outcome {
            Err(error) if again && error.is_transient() => {
                again = false;
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_secs(2)) => {}
                    _ = crate::llm::cancelled(cancel) => return Err(LlmError::Cancelled),
                }
            }
            outcome => return outcome,
        }
    }
}

/// A summary that stops short has lost its last facts, often the next steps:
/// the list of calls made completes it.
fn checked((summary, cut): (String, bool), messages: &[Message], limit: usize) -> String {
    // Room for the values it copies, where the context has some.
    let most = SUMMARY_CHARS.max(limit / 8);
    if !cut && summary.chars().count() <= most {
        return summary;
    }
    let mut kept: String = summary.chars().take(most).collect();
    // The last line is unfinished.
    if let Some(end) = kept.rfind('\n') {
        kept.truncate(end);
    }
    format!("{kept}\n\n(Résumé coupé ici.) {}", digest(None, messages))
}

/// Adds a passing instruction at the end of a request, never stored: what comes
/// before it stays the same, and so does the server's prompt cache.
pub fn add_note(messages: &mut Vec<Value>, note: &str) {
    if let Some(last) = messages.last_mut().filter(|last| last["role"] == "user") {
        if let Some(text) = last["content"].as_str() {
            // Two user messages in a row are refused by some templates.
            last["content"] = json!(format!("{text}\n\n{note}"));
            return;
        }
    }
    messages.push(json!({"role": "user", "content": note}));
}

/// Prompt cost of the images `attach` will join: successful view_image
/// results, at most KEEP_IMAGES.
fn image_reserve(messages: &[Message]) -> usize {
    let viewed = messages
        .iter()
        .filter(|message| message.role == "tool" && message.name.as_deref().is_some_and(crate::tools::image::shows))
        .filter(|message| message.content.as_deref().is_some_and(|content| content.contains("\"image_id\"")))
        .count();
    viewed.min(crate::tools::image::KEEP_IMAGES) * crate::tools::image::IMAGE_TOKENS
}

async fn count_tokens(client: &ChatClient, messages: &[Value], tools: &[Value]) -> usize {
    let text = json!({"messages": messages, "tools": tools}).to_string();
    client
        .tokenize(&text)
        .await
        .unwrap_or_else(|_| estimate_text_tokens(&text))
}

#[cfg(test)]
mod tests;
