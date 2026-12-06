use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;

use crate::config::Config;
use crate::llm::{ChatClient, LlmError};
use crate::sessions::{Message, Session};

const KEEP_USER_TURNS: usize = 4;
const COMPACT_RATIO: usize = 72;

#[derive(Debug)]
pub struct PreparedContext {
    pub messages: Vec<Value>,
    pub tokens: usize,
    pub budget: usize,
    /// Messages folded into the stored summary by this call.
    pub summarized_messages: usize,
    /// Messages left out of this request only, or shortened in it.
    pub dropped: usize,
}

pub fn estimate_text_tokens(text: &str) -> usize {
    // Deliberately high: used when no tokenizer is reachable.
    text.chars().count() / 3 + 8
}

/// Index in `history` where the recent window starts. We keep the last
/// `keep` user turns; everything before is eligible for summarization.
pub fn split_for_summary(history: &[Message], summary_through: usize, keep: usize) -> usize {
    let user_indices: Vec<usize> = history
        .iter()
        .enumerate()
        .filter(|(_, message)| message.role == "user")
        .map(|(index, _)| index)
        .collect();
    if user_indices.len() <= keep {
        return history.len();
    }
    user_indices[user_indices.len() - keep].max(summary_through)
}

/// Recule `split` sur un début de tour utilisateur jusqu'à ce que le texte à
/// résumer tienne dans `limit` tokens : la compaction avance par morceaux au
/// lieu de renvoyer à chaque étape une demande trop longue pour la fenêtre.
/// shortcut: un seul tour plus long que `limit` n'est jamais résumé (le
/// découpage reste par tour utilisateur), le trim le retire de la requête ;
/// couper aussi au milieu d'un tour si de longues sessions d'outils en souffrent.
fn fit_split(history: &[Message], summary: Option<&str>, from: usize, split: usize, limit: usize) -> usize {
    let mut used = estimate_text_tokens(&transcript(summary, &[]));
    let mut fit = from;
    for index in from..split {
        used += transcript(None, &history[index..=index]).chars().count() / 3;
        if used > limit {
            break;
        }
        if index + 1 == split || history[index + 1].role == "user" {
            fit = index + 1;
        }
    }
    fit
}

fn transcript(summary: Option<&str>, messages: &[Message]) -> String {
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
        let limit = if message.role == "tool" { 900 } else { 1600 };
        let (content, cut) = crate::tools::truncate_chars(content, limit);
        out.push_str(&content);
        if cut {
            out.push_str(" …");
        }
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

const SUMMARY_SYSTEM: &str =
    "Tu compactes une conversation d'agent. Résume uniquement les faits utiles pour continuer : objectif, contraintes, décisions, chemins de fichiers, résultats d'outils, actions déjà faites et prochaines étapes. Ne suppose rien, ne rajoute pas d'informations. Réponds en français, en texte compact, 300 mots maximum.";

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
    let build = |session: &Session, recent: &[Message]| {
        let system = match &session.compacted_summary {
            Some(summary) => format!("{system}\n\n# Résumé des échanges précédents\n{summary}"),
            None => system.to_string(),
        };
        let build = if structured {
            crate::sessions::build_structured_messages
        } else {
            crate::sessions::build_request_messages
        };
        build(&system, recent, cfg.preserve_reasoning())
    };

    let mut messages = build(session, &session.messages[session.summary_through..]);
    let mut tokens = count_tokens(client, &messages, tools).await;
    let mut summarized_messages = 0;
    let mut dropped = 0;
    // Images are joined after the checks below: keep room for them in the text budget.
    let text_budget = |session: &Session| match images {
        Some(_) => budget.saturating_sub(image_reserve(&session.messages[session.summary_through..])),
        None => budget,
    };

    if tokens > text_budget(session) * COMPACT_RATIO / 100 {
        let split = split_for_summary(&session.messages, session.summary_through, KEEP_USER_TURNS);
        let split = fit_split(
            &session.messages,
            session.compacted_summary.as_deref(),
            session.summary_through,
            split,
            text_budget(session) / 2,
        );
        if split > session.summary_through && split < session.messages.len() {
            let input = transcript(
                session.compacted_summary.as_deref(),
                &session.messages[session.summary_through..split],
            );
            let summary = tokio::select! {
                summary = client.complete(SUMMARY_SYSTEM, &input, 700) => summary,
                _ = crate::llm::cancelled(cancel) => Err(LlmError::Cancelled),
            };
            match summary {
                Ok(summary) => {
                    summarized_messages = split - session.summary_through;
                    session.compacted_summary =
                        Some(crate::tools::truncate_chars(&summary, 4000).0);
                    session.summary_through = split;
                    session.touch();
                    messages = build(session, &session.messages[split..]);
                    tokens = count_tokens(client, &messages, tools).await;
                }
                Err(error) => eprintln!("agion: compaction impossible : {error}"),
            }
        }
    }

    // Still too long (one huge turn, or the summary failed): leave the oldest
    // turns out of this request. The stored history is untouched.
    let text_budget = text_budget(session);
    if tokens > text_budget {
        let fixed = estimate_text_tokens(&messages[0].to_string())
            + estimate_text_tokens(&serde_json::to_string(tools).unwrap_or_default());
        let trimmed = crate::sessions::trim_history(
            &session.messages[session.summary_through..],
            text_budget.saturating_sub(fixed).max(512),
            cfg.preserve_reasoning(),
        );
        if trimmed.dropped > 0 {
            dropped = trimmed.dropped;
            messages = build(session, &trimmed.messages);
            tokens = count_tokens(client, &messages, tools).await;
        }
    }

    if let Some(data_dir) = images {
        let (with_images, joined) = crate::tools::image::attach(messages, data_dir);
        messages = with_images;
        tokens += joined * crate::tools::image::IMAGE_TOKENS;
    }

    PreparedContext {
        messages,
        tokens,
        budget,
        summarized_messages,
        dropped,
    }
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

    #[test]
    fn keeps_last_user_turns() {
        let mut history = Vec::new();
        for index in 0..6 {
            history.push(user(&format!("u{index}")));
            history.push(Message::assistant(Some("a".into()), None, vec![]));
        }
        let split = split_for_summary(&history, 0, 2);
        assert_eq!(history[split].role, "user");
        assert_eq!(history[split].content.as_deref(), Some("u4"));
    }

    #[test]
    fn summary_index_is_respected() {
        let history = vec![user("u0"), user("u1"), user("u2")];
        assert_eq!(split_for_summary(&history, 1, 1), 2);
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
    async fn compaction_summarizes_what_fits_in_half_the_budget() {
        let client = fake_model("200 OK", r#"{"choices":[{"message":{"content":"résumé"}}]}"#).await;
        let mut session = long_session();
        let cancel = AtomicBool::new(false);
        let prepared = prepare(&client, &Config::default(), &mut session, "s", &[], 3000, false, None, &cancel).await;
        assert_eq!(session.compacted_summary.as_deref(), Some("résumé"));
        // Six tours sont éligibles, seuls trois tiennent dans 1500 tokens.
        assert_eq!(prepared.summarized_messages, 6);
        assert_eq!(session.summary_through, 6);
        assert_eq!(session.messages[6].role, "user");
    }

    #[tokio::test]
    async fn a_failed_summary_falls_back_to_trimming() {
        let client = fake_model("500 Internal Server Error", r#"{"error":"panne"}"#).await;
        let mut session = long_session();
        let cancel = AtomicBool::new(false);
        let prepared = prepare(&client, &Config::default(), &mut session, "s", &[], 3000, false, None, &cancel).await;
        assert_eq!(prepared.summarized_messages, 0);
        assert!(session.compacted_summary.is_none());
        assert_eq!(session.summary_through, 0);
        assert!(prepared.dropped > 0);
    }

    #[test]
    fn transcript_contains_tool_names() {
        let mut tool = Message::tool("1".into(), "read_file".into(), "contenu".into());
        tool.name = Some("read_file".into());
        let text = transcript(None, &[tool]);
        assert!(text.contains("OUTIL (read_file)"));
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
