use serde_json::{json, Value};

use crate::config::Config;
use crate::llm::ChatClient;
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
        if split > session.summary_through && split < session.messages.len() {
            let input = transcript(
                session.compacted_summary.as_deref(),
                &session.messages[session.summary_through..split],
            );
            match client.complete(SUMMARY_SYSTEM, &input, 700).await {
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
