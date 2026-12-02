use serde_json::{json, Value};

use crate::config::Config;
use crate::llm::LlamaClient;
use crate::sessions::{Message, Session};

const KEEP_USER_TURNS: usize = 4;
const COMPACT_RATIO: usize = 72;

#[derive(Debug)]
pub struct PreparedContext {
    pub messages: Vec<Value>,
    pub tokens: usize,
    pub budget: usize,
    pub compacted: bool,
    pub summarized_messages: usize,
}

pub fn estimate_text_tokens(text: &str) -> usize {
    // Conservative fallback for API providers and tokenizer failures.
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

pub async fn prepare(
    client: &LlamaClient,
    cfg: &Config,
    session: &mut Session,
    system: &str,
    tools: &[Value],
    budget: usize,
    structured: bool,
) -> PreparedContext {
    let threshold = budget * COMPACT_RATIO / 100;
    let mut source = "estimate";
    let mut tokens = count_tokens(client, system, tools, session).await;
    let _ = &mut source;
    let mut compacted = false;
    let mut summarized_messages = 0;

    if tokens > threshold {
        let split = split_for_summary(&session.messages, session.summary_through, KEEP_USER_TURNS);
        if split > session.summary_through && split < session.messages.len() {
            let input = transcript(
                session.compacted_summary.as_deref(),
                &session.messages[session.summary_through..split],
            );
            match client.complete(SUMMARY_SYSTEM, &input, 700).await {
                Ok(summary) => {
                    let (summary, _) = crate::tools::truncate_chars(&summary, 4000);
                    summarized_messages = split.saturating_sub(session.summary_through);
                    session.compacted_summary = Some(summary);
                    session.summary_through = split;
                    session.touch();
                    compacted = true;
                    tokens = count_tokens(client, system, tools, session).await;
                }
                Err(error) => {
                    eprintln!("agion: compaction impossible : {error}");
                }
            }
        }
    }

    // Fallback: if the compacted context still does not fit, drop the oldest
    // recent turns for this request. The persisted full history is untouched.
    let recent = &session.messages[session.summary_through..];
    let mut trimmed = recent.to_vec();
    if tokens > budget {
        let allowance = budget.saturating_sub(
            estimate_text_tokens(system)
                + estimate_text_tokens(&serde_json::to_string(tools).unwrap_or_default())
                + session
                    .compacted_summary
                    .as_deref()
                    .map(estimate_text_tokens)
                    .unwrap_or(0),
        );
        let trimmed_history = crate::sessions::trim_history(recent, allowance.max(512));
        trimmed = trimmed_history.messages;
    }

    let system_with_summary = match &session.compacted_summary {
        Some(summary) => {
            format!("{system}\n\n# RÉSUMÉ COMPACT DES ÉCHANGES PRÉCÉDENTS\n{summary}")
        }
        None => system.to_string(),
    };
    let messages = if structured {
        crate::sessions::build_structured_messages(
            &system_with_summary,
            &trimmed,
            cfg.agent.preserve_reasoning,
        )
    } else {
        crate::sessions::build_request_messages(
            &system_with_summary,
            &trimmed,
            cfg.agent.preserve_reasoning,
        )
    };
    tokens = count_tokens(client, system, tools, session).await;

    PreparedContext {
        messages,
        tokens,
        budget,
        compacted,
        summarized_messages,
    }
}

async fn count_tokens(
    client: &LlamaClient,
    system: &str,
    tools: &[Value],
    session: &Session,
) -> usize {
    let recent = &session.messages[session.summary_through..];
    let payload = json!({
        "system": system,
        "tools": tools,
        "summary": session.compacted_summary,
        "messages": recent.iter().map(|m| m.to_api(false)).collect::<Vec<_>>()
    });
    let text = serde_json::to_string(&payload).unwrap_or_default();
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
}
