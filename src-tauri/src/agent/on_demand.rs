//! Tools loaded on demand. Every definition travels with every request, so only
//! the common ones do; the others are a line each in the description of
//! `use_tool`, which gives the manual of one when asked, then runs it.
//!
//! The list sent never changes during a conversation: it comes first in the
//! prompt, and a change would make the server read everything again. A manual
//! arrives as a result, at the end.

use serde_json::{json, Value};

use crate::sessions::ToolCall;

pub(super) const USE_TOOL: &str = "use_tool";

/// Sent whole: what most tasks use.
const CORE: [&str; 17] = [
    "list_dir",
    "read_file",
    "write_file",
    "edit_file",
    "find_files",
    "search_text",
    "run_command",
    "run_python",
    "web_search",
    "fetch_url",
    "read_document",
    "view_image",
    "update_plan",
    "ask_user",
    "delegate",
    "remember",
    "load_skill",
];
/// Under this many characters of definitions, a list would save too little.
const WORTH_IT: usize = 4_000;
const LINE_CHARS: usize = 160;

fn name(tool: &Value) -> &str {
    tool["function"]["name"].as_str().unwrap_or_default()
}

fn is_core(tool: &Value) -> bool {
    CORE.contains(&name(tool))
}

/// What a tool is for, in a line: its first sentence.
fn line(tool: &Value) -> String {
    let text = tool["function"]["description"].as_str().unwrap_or_default();
    let first = text
        .lines()
        .next()
        .unwrap_or_default()
        .split(". ")
        .next()
        .unwrap_or_default();
    let mut short = first.trim_end_matches(['.', ' ']).to_string();
    if short.chars().count() > LINE_CHARS {
        short = short.chars().take(LINE_CHARS).collect();
        short.truncate(short.rfind(' ').unwrap_or(short.len()));
        short.push('…');
    }
    format!("- {} : {short}", name(tool))
}

/// The definitions sent to the model, out of all those it may use.
pub(super) fn sent(all: &[Value]) -> Vec<Value> {
    let (core, rare): (Vec<&Value>, Vec<&Value>) = all.iter().partition(|tool| is_core(tool));
    if rare
        .iter()
        .map(|tool| tool.to_string().chars().count())
        .sum::<usize>()
        < WORTH_IT
    {
        return all.to_vec();
    }
    let lines: Vec<String> = rare.iter().map(|tool| line(tool)).collect();
    let mut sent: Vec<Value> = core.into_iter().cloned().collect();
    sent.push(json!({
        "type": "function",
        "function": {
            "name": USE_TOOL,
            "description": format!(
                "Donne accès aux autres outils, listés ici. Appelle-le d'abord avec le seul nom d'un outil : tu reçois son mode d'emploi. Rappelle-le ensuite avec ce nom et ses arguments pour le lancer ({{}} s'il n'en prend aucun). Préfère un outil de cette liste à un script quand il fait déjà le travail.\n{}",
                lines.join("\n")
            ),
            "parameters": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Nom exact de l'outil, pris dans la liste"},
                    "arguments": {"type": "object", "description": "Arguments de l'outil, selon son mode d'emploi. Absent : renvoie le mode d'emploi."}
                },
                "required": ["name"]
            }
        }
    }));
    sent
}

/// Whether some tools were left out of what is sent.
pub(super) fn active(sent: &[Value]) -> bool {
    sent.iter().any(|tool| name(tool) == USE_TOOL)
}

/// The manual of a tool that was not sent whole.
pub(super) fn manual(all: &[Value], wanted: &str) -> Option<Value> {
    let tool = all
        .iter()
        .find(|tool| name(tool) == wanted && !is_core(tool))?;
    Some(
        json!({"name": wanted, "description": tool["function"]["description"], "arguments": tool["function"]["parameters"]}),
    )
}

/// What a call to `use_tool` asks for.
pub(super) enum Asked {
    /// The call of the tool itself: checked and approved like any other.
    Run(ToolCall),
    Manual(String),
}

pub(super) fn read(call: &ToolCall, args: &Value) -> Result<Asked, String> {
    let wanted = crate::tools::str_arg(args, "name")?.trim().to_string();
    let inner = match &args["arguments"] {
        Value::Null => return Ok(Asked::Manual(wanted)),
        // Some models write the object as text.
        Value::String(text) => text.clone(),
        value => value.to_string(),
    };
    Ok(Asked::Run(ToolCall::new(call.id.clone(), wanted, inner)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(name: &str, description: &str) -> Value {
        json!({"type": "function", "function": {"name": name, "description": description, "parameters": {"type": "object"}}})
    }

    #[test]
    fn rare_tools_are_a_line_and_the_common_ones_stay_whole() {
        let long = format!("Gère le dépôt. {}", "Détail. ".repeat(600));
        let all = [
            tool("read_file", "Lit un fichier."),
            tool("git", &long),
            tool("mcp__crm__find", "[MCP crm] Cherche un client"),
        ];
        let sent = sent(&all);
        assert_eq!(
            sent.iter().map(name).collect::<Vec<_>>(),
            ["read_file", USE_TOOL]
        );
        let text = sent[1]["function"]["description"].as_str().unwrap();
        assert!(
            text.ends_with("- git : Gère le dépôt\n- mcp__crm__find : [MCP crm] Cherche un client"),
            "{text}"
        );
        assert_eq!(manual(&all, "git").unwrap()["description"], long);
        assert!(manual(&all, "read_file").is_none() && manual(&all, "nope").is_none());
    }

    #[test]
    fn a_short_list_is_sent_whole() {
        let all = [tool("read_file", "Lit."), tool("git", "Gère le dépôt.")];
        assert_eq!(sent(&all), all);
    }

    #[test]
    fn a_line_is_cut_between_words() {
        let text = line(&tool("x", &"mot ".repeat(100)));
        assert!(
            text.chars().count() < LINE_CHARS + 10 && text.ends_with("mot…"),
            "{text}"
        );
    }

    #[test]
    fn arguments_are_read_as_an_object_or_as_text() {
        let call = ToolCall::new("c".into(), USE_TOOL.into(), String::new());
        for args in [
            json!({"name": "git", "arguments": {"action": "status"}}),
            json!({"name": "git", "arguments": "{\"action\":\"status\"}"}),
        ] {
            let Ok(Asked::Run(run)) = read(&call, &args) else {
                panic!("{args}")
            };
            assert_eq!((run.id.as_str(), run.function.name.as_str()), ("c", "git"));
            assert_eq!(
                serde_json::from_str::<Value>(&run.function.arguments).unwrap()["action"],
                "status"
            );
        }
        assert!(
            matches!(read(&call, &json!({"name": "git"})), Ok(Asked::Manual(name)) if name == "git")
        );
        assert!(read(&call, &json!({})).is_err());
    }
}
