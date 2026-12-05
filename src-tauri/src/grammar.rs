/// GBNF grammar for the optional structured tool protocol.
///
/// The model must answer either:
///   {"tool":"list_dir","arguments":{"path":"."}}
/// or:
///   {"answer":"..."}
///
/// Arguments are validated against the tool JSON Schema after decoding.
pub fn tool_envelope(tool_names: &[String]) -> String {
    let names = if tool_names.is_empty() {
        // GBNF literals: the quotes inside are the JSON string's own.
        r#""\"none\"""#.to_string()
    } else {
        tool_names
            .iter()
            .map(|name| format!(r#""\"{}\"""#, escape(name)))
            .collect::<Vec<_>>()
            .join(" | ")
    };
    let template = r#"root ::= toolcall | answer
toolcall ::= "{\"tool\":" toolname ",\"arguments\":" value "}"
answer ::= "{\"answer\":" string "}"
toolname ::= __TOOLNAMES__
value ::= object | array | string | number | "true" | "false" | "null"
object ::= "{" ( pair ("," pair)* )? "}"
pair ::= string ":" value
array ::= "[" ( value ("," value)* )? "]"
string ::= "\"" ( [^"\\] | "\\" ["\\/bfnrt] | "\\u" [0-9a-fA-F] [0-9a-fA-F] [0-9a-fA-F] [0-9a-fA-F] )* "\""
number ::= "-"? ( "0" | [1-9] [0-9]* ) ( "." [0-9]+ )? ( [eE] [+-]? [0-9]+ )?
"#;
    template.replace("__TOOLNAMES__", &names)
}

fn escape(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

pub enum Envelope {
    Tool {
        name: String,
        arguments: serde_json::Value,
    },
    Answer(String),
}

pub fn parse_envelope(content: &str) -> Option<Envelope> {
    let value: serde_json::Value = serde_json::from_str(content.trim()).ok()?;
    if let Some(answer) = value.get("answer").and_then(|value| value.as_str()) {
        return Some(Envelope::Answer(answer.to_string()));
    }
    let name = value.get("tool")?.as_str()?.to_string();
    let arguments = value
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    if !arguments.is_object() {
        return None;
    }
    Some(Envelope::Tool { name, arguments })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_contains_tool_names() {
        let grammar = tool_envelope(&["list_dir".into(), "read_file".into()]);
        // The literal includes the JSON quotes: {"tool":"list_dir",...}.
        assert!(grammar.contains(r#""\"list_dir\"""#), "{grammar}");
        assert!(grammar.contains(r#""\"read_file\"""#));
        assert!(grammar.contains("root ::="));
        assert!(tool_envelope(&[]).contains(r#"toolname ::= "\"none\"""#));
        assert!(matches!(
            parse_envelope(r#"{"tool":"list_dir","arguments":{}}"#),
            Some(Envelope::Tool { name, .. }) if name == "list_dir"
        ));
    }

    #[test]
    fn parses_tool_and_answer_envelopes() {
        assert!(matches!(
            parse_envelope(r#"{"tool":"read_file","arguments":{"path":"a.txt"}}"#),
            Some(Envelope::Tool { name, .. }) if name == "read_file"
        ));
        assert!(matches!(
            parse_envelope(r#"{"answer":"bonjour"}"#),
            Some(Envelope::Answer(answer)) if answer == "bonjour"
        ));
        assert!(parse_envelope(r#"{"tool":"x","arguments":[]}"#).is_none());
        assert!(parse_envelope("pas du json").is_none());
    }
}
