use serde_json::{json, Value};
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
/// The user's own requests, repeated word for word beside the summary.
const REQUEST_CHARS: usize = 2_000;
const REQUESTS_CHARS: usize = 6_000;
const SUMMARY_CHARS: usize = 4_000;
/// Room for a reasoning model to think before it writes the summary.
const SUMMARY_TOKENS: usize = 3_000;

#[derive(Debug)]
pub struct PreparedContext {
    pub messages: Vec<Value>,
    pub tokens: usize,
    pub budget: usize,
    /// Messages folded into the stored summary by this call.
    pub summarized_messages: usize,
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
    cancel: &AtomicBool,
) -> PreparedContext {
    // A message edited or asked again can fall inside what was summarised.
    if session.summary_through > 0 && session.summary_through >= session.messages.len() {
        session.summary_through = 0;
        session.compacted_summary = None;
    }
    let preserve = cfg.preserve_reasoning();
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

    let mut messages = build(session, &session.messages[session.summary_through..]);
    let mut tokens = count_tokens(client, &messages, tools).await;
    let mut summarized_messages = 0;
    let mut dropped = 0;

    let limit = text_budget(session);
    let room = limit.saturating_sub(fixed);
    if tokens > fixed + room * COMPACT_RATIO / 100 {
        let from = session.summary_through;
        let keep = room * KEEP_RATIO / 100;
        let split = split_point(&session.messages, from, keep, preserve);
        let freed: usize = session.messages[from..split]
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
                messages = build(session, &session.messages[split..]);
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
            &session.messages[session.summary_through..],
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
            Ok(answer) => return Some(checked(answer, messages)),
            Err(LlmError::Cancelled) => return None,
            // It called a tool, or only thought: asked apart, without tools.
            Err(error) => eprintln!("agion: résumé à la suite impossible : {error}"),
        }
    }
    // Half the budget, at three characters a token.
    let room = request.limit * 3 / 2;
    let input = cut_middle(&transcript(previous, messages, room * 3 / 4), room);
    let apart = [
        json!({"role": "system", "content": format!("Tu compactes une conversation d'agent. {SUMMARY_RULES}")}),
        json!({"role": "user", "content": input}),
    ];
    let effort = if request.effort == "none" { "none" } else { "low" };
    match ask_summary(client, &apart, &[], effort, request.limit, cancel).await {
        Ok(answer) => Some(checked(answer, messages)),
        Err(LlmError::Cancelled) => None,
        Err(error) => {
            eprintln!("agion: résumé impossible : {error}");
            Some(digest(previous, messages))
        }
    }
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
fn checked((summary, cut): (String, bool), messages: &[Message]) -> String {
    if !cut && summary.chars().count() <= SUMMARY_CHARS {
        return summary;
    }
    let mut kept: String = summary.chars().take(SUMMARY_CHARS).collect();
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
        .filter(|message| message.role == "tool" && message.name.as_deref() == Some("view_image"))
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
mod tests {
    use super::*;

    fn user(text: &str) -> Message {
        Message::user(text)
    }

    fn called(id: &str, content: &str) -> [Message; 2] {
        let call = crate::sessions::ToolCall::new(id.into(), "read_file".into(), "{}".into());
        [
            Message::assistant(None, None, vec![call]),
            Message::tool(id.into(), "read_file".into(), content.into()),
        ]
    }

    #[test]
    fn a_long_turn_is_split_between_two_calls() {
        let mut history = vec![user("lis tout")];
        for id in ["a", "b", "c", "d"] {
            history.extend(called(id, &"x".repeat(900)));
        }
        // Two groups of about 400 tokens fit.
        let split = split_point(&history, 0, 900, false);
        assert_eq!((split, history[split].role.as_str()), (5, "assistant"));
        // The last group stays, whatever its size.
        assert_eq!(split_point(&history, 0, 10, false), 7);
        // What is already summarised is left alone.
        assert_eq!(split_point(&history, 5, 100_000, false), 5);
    }

    #[test]
    fn the_first_request_and_the_context_survive_the_summary() {
        let mut session = Session::new(None);
        let mut first = user("OBJECTIF");
        first.set_context(Some("# Contexte actuel\n- Date : 2026-12-18"));
        session.messages = vec![first, Message::assistant(Some("ok".into()), None, vec![]), user("suite")];
        session.compacted_summary = Some("fait".into());
        session.summary_through = 2;
        let sent = with_carried(carried(&session, 30_000).as_deref(), &session.messages[2..]);
        assert_eq!(sent.len(), 1);
        let text = sent[0].content.as_deref().unwrap();
        for part in ["2026-12-18", "- OBJECTIF", "fait", "suite"] {
            assert!(text.contains(part), "{text}");
        }
    }

    /// Répond toujours la même chose à chaque requête, comme un modèle factice.
    async fn fake_model(status: &'static str, reply: &'static str) -> ChatClient {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = Vec::new();
                let mut buffer = vec![0u8; 65536];
                loop {
                    let read = socket.read(&mut buffer).await.unwrap_or(0);
                    request.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&request).to_string();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        if read == 0 { break; }
                        continue;
                    };
                    let length = head
                        .to_lowercase()
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                        .unwrap_or(0);
                    if body.len() >= length || read == 0 {
                        break;
                    }
                }
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });
        ChatClient::from_url(format!("http://{address}"), reqwest::Client::new())
    }

    /// Dix tours d'environ 400 tokens chacun.
    fn long_session() -> Session {
        let mut session = Session::new(None);
        for index in 0..10 {
            session.messages.push(user(&format!("u{index} {}", "x".repeat(600))));
            session.messages.push(Message::assistant(Some("a".repeat(600)), None, vec![]));
        }
        session
    }

    #[tokio::test]
    async fn compaction_frees_enough_for_many_steps() {
        let client = fake_model("200 OK", r#"{"choices":[{"message":{"content":"résumé"}}]}"#).await;
        let mut session = long_session();
        let cancel = AtomicBool::new(false);
        let prepared = prepare(&client, &Config::default(), &mut session, "s", &[], 3000, false, None, &cancel).await;
        assert_eq!(session.compacted_summary.as_deref(), Some("résumé"));
        assert_eq!(prepared.summarized_messages, session.summary_through);
        // Well under the threshold: the next steps do not compact again.
        assert!(prepared.tokens < 3000 * COMPACT_RATIO / 100 * 3 / 4, "{}", prepared.tokens);
        let system = prepared.messages[0]["content"].as_str().unwrap();
        assert_eq!(system, "s", "the system prompt must not change");
        assert!(prepared.messages[1]["content"].as_str().unwrap().contains("u0"));
    }

    #[tokio::test]
    async fn a_failed_summary_is_replaced_by_the_list_of_calls() {
        let client = fake_model("200 OK", r#"{"choices":[{"message":{"content":""}}]}"#).await;
        let mut session = long_session();
        session.messages.splice(1..1, called("a", "contenu"));
        let cancel = AtomicBool::new(false);
        let prepared = prepare(&client, &Config::default(), &mut session, "s", &[], 3000, false, None, &cancel).await;
        assert!(prepared.summarized_messages > 0);
        assert!(session.compacted_summary.as_deref().unwrap().contains("- read_file"));
    }

    /// Cut by the token limit: the unfinished line goes, the calls complete it.
    #[tokio::test]
    async fn a_summary_cut_by_the_limit_is_completed() {
        let client = fake_model("200 OK", r#"{"choices":[{"finish_reason":"length","message":{"content":"Objectif : tout lire.\nProchaine étape : écr"}}]}"#).await;
        let mut session = long_session();
        session.messages.splice(1..1, called("a", "contenu"));
        let cancel = AtomicBool::new(false);
        prepare(&client, &Config::default(), &mut session, "s", &[], 3000, false, None, &cancel).await;
        let summary = session.compacted_summary.unwrap();
        assert!(summary.starts_with("Objectif : tout lire.\n"), "{summary}");
        assert!(summary.contains("- read_file") && !summary.contains("écr\n"), "{summary}");
        // A whole one is kept as it is.
        assert_eq!(checked(("court".into(), false), &[]), "court");
    }

    /// Asking again an early message leaves a summary that covers more than the history.
    #[tokio::test]
    async fn a_summary_longer_than_the_history_is_forgotten() {
        let client = fake_model("200 OK", "{}").await;
        let mut session = long_session();
        session.compacted_summary = Some("vieux".into());
        session.summary_through = 6;
        session.messages.truncate(3);
        let cancel = AtomicBool::new(false);
        let prepared = prepare(&client, &Config::default(), &mut session, "s", &[], 30_000, false, None, &cancel).await;
        assert_eq!((session.summary_through, prepared.messages.len()), (0, 4));
    }

    #[test]
    fn transcript_contains_tool_names() {
        let mut tool = Message::tool("1".into(), "read_file".into(), "contenu".into());
        tool.name = Some("read_file".into());
        let text = transcript(None, &[tool], 1000);
        assert!(text.contains("OUTIL (read_file)"));
    }

    /// A value at the end of a result must reach the summary.
    #[test]
    fn the_transcript_cuts_only_the_longest_messages_and_keeps_their_end() {
        assert_eq!(fair_share(&[10, 20, 30], 100), usize::MAX);
        assert_eq!(fair_share(&[10, 500, 600], 210), 100);
        let result = |text: String| Message::tool("1".into(), "read_file".into(), text);
        let messages = [result(format!("{} montant : 40", "x".repeat(1_300))), result("montant : 77".into())];
        let whole = transcript(None, &messages, 5_000);
        assert!(whole.contains("montant : 40") && !whole.contains("[…]"), "{whole}");
        let cut = transcript(None, &messages, 600);
        assert!(cut.contains("montant : 40") && cut.contains("montant : 77") && cut.contains("[…]"), "{cut}");
    }

    #[test]
    fn viewed_images_are_reserved_up_to_six() {
        let image = |id: &str| Message::tool(id.into(), "view_image".into(), r#"{"ok":true,"result":{"image_id":"x.png"}}"#.into());
        let failed = Message::tool("f".into(), "view_image".into(), r#"{"ok":false,"error":"introuvable"}"#.into());
        let mut history = vec![user("u"), image("1"), failed];
        assert_eq!(image_reserve(&history), crate::tools::image::IMAGE_TOKENS);
        history.extend((0..8).map(|index| image(&index.to_string())));
        assert_eq!(image_reserve(&history), 6 * crate::tools::image::IMAGE_TOKENS);
    }
}
