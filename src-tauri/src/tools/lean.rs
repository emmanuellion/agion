//! What the model reads of a tool result. The session keeps the whole JSON, for
//! the interface; every later request carries this text again, so what repeats
//! the call or describes the machine stays out, and long texts go unescaped.

use serde_json::{Map, Value};

/// Fields that tell the model nothing it can use, per tool.
fn useless(tool: &str) -> Option<&'static [&'static str]> {
    Some(match tool {
        "run_command" => &["command", "cwd", "duration_ms", "sandbox"],
        "run_python" => &[
            "purpose",
            "cwd",
            "duration_ms",
            "sandbox",
            "environment",
            "python",
        ],
        "read_file" => &["size"],
        "list_dir" | "find_files" => &["count", "pattern", "errors"],
        "search_text" => &["count", "query", "scanned_files", "skipped_binary"],
        _ => return None,
    })
}

/// A folder entry as `path/`, or `path | size | date`.
fn entry(value: &Value) -> Option<String> {
    let path = value["path"].as_str()?;
    match value["kind"].as_str()? {
        "dir" => Some(format!("{path}/")),
        "file" => {
            let changed = jiff::Timestamp::from_millisecond(value["modified_ms"].as_i64()?).ok()?;
            let changed = changed
                .to_zoned(jiff::tz::TimeZone::system())
                .strftime("%Y-%m-%d %H:%M");
            Some(format!(
                "{path} | {} o | {changed}",
                value["size"].as_u64()?
            ))
        }
        _ => None,
    }
}

/// A found line as `path:line: text`.
fn found(value: &Value) -> Option<String> {
    let fields = value.as_object()?;
    let text = value["text"].as_str().filter(|text| !text.contains('\n'))?;
    (fields.len() == 3).then(|| {
        Some(format!(
            "{}:{}: {text}",
            value["path"].as_str()?,
            value["line"].as_u64()?
        ))
    })?
}

/// The whole list as lines, or None when one of them says more than a line can.
fn lines(
    fields: &mut Map<String, Value>,
    key: &str,
    line: fn(&Value) -> Option<String>,
) -> Option<String> {
    let lines: Vec<String> = fields
        .get(key)?
        .as_array()?
        .iter()
        .map(line)
        .collect::<Option<_>>()?;
    fields.remove(key);
    Some(if lines.is_empty() {
        "(rien)".into()
    } else {
        lines.join("\n")
    })
}

pub fn for_model(tool: &str, content: &str) -> String {
    // A failure, a shortened result, a tool with its own shape: as they are.
    let Some(useless) = useless(tool) else {
        return content.to_string();
    };
    let Ok(Value::Object(mut whole)) = serde_json::from_str::<Value>(content) else {
        return content.to_string();
    };
    let (Some(Value::Bool(true)), Some(Value::Object(mut fields))) =
        (whole.remove("ok"), whole.remove("result"))
    else {
        return content.to_string();
    };
    if !whole.is_empty() {
        return content.to_string();
    }
    let errors = fields.get("errors").and_then(Value::as_u64).unwrap_or(0) > 0;
    let cut = fields.get("truncated") == Some(&Value::Bool(true));
    fields.retain(|key, value| match key.as_str() {
        "errors" if errors => true,
        // How many there were, when some are missing.
        "count" if cut => true,
        key => !useless.contains(&key) && *value != Value::Bool(false),
    });
    // Said by the exit code, unless there is none.
    if fields.get("exit_code").is_some_and(Value::is_number) {
        fields.remove("success");
    }
    let mut texts: Vec<(&str, String)> = Vec::new();
    match tool {
        "list_dir" => {
            texts.extend(lines(&mut fields, "entries", entry).map(|text| ("entries", text)))
        }
        "find_files" => {
            texts.extend(lines(&mut fields, "matches", entry).map(|text| ("matches", text)))
        }
        "search_text" => {
            texts.extend(lines(&mut fields, "matches", found).map(|text| ("matches", text)))
        }
        _ => {}
    }
    for key in ["content", "stdout", "stderr"] {
        match fields.get(key).and_then(Value::as_str) {
            // An empty file must be seen as empty.
            Some("") if key != "content" => {}
            Some(text) => texts.push((key, text.replace("\r\n", "\n"))),
            None => continue,
        }
        fields.remove(key);
    }
    let mut out = Value::Object(fields).to_string();
    for (key, text) in texts {
        out.push_str(&format!("\n{key}:\n{text}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sent(tool: &str, result: Value) -> String {
        for_model(tool, &json!({"ok": true, "result": result}).to_string())
    }

    #[test]
    fn a_command_keeps_its_code_and_its_output() {
        let run = |code: Value, success: bool, stderr: &str| {
            json!({"command": "x", "cwd": ".", "duration_ms": 9, "sandbox": "AppContainer", "exit_code": code, "success": success,
                   "stdout": "a \"b\"\r\nc\r\n", "stderr": stderr, "truncated": false})
        };
        assert_eq!(
            sent("run_command", run(json!(0), true, "")),
            "{\"exit_code\":0}\nstdout:\na \"b\"\nc\n"
        );
        assert_eq!(
            sent("run_command", run(json!(2), false, "non")),
            "{\"exit_code\":2}\nstdout:\na \"b\"\nc\n\nstderr:\nnon"
        );
        // Killed: no code, and shortened: both are said.
        let mut cut = run(Value::Null, true, "");
        cut["truncated"] = json!(true);
        let text = sent("run_command", cut);
        assert!(
            text.contains("\"exit_code\":null") && text.contains("\"truncated\":true"),
            "{text}"
        );
    }

    #[test]
    fn files_and_matches_are_lines() {
        let list = json!({"path": ".", "count": 2, "truncated": false, "entries": [
            {"kind": "dir", "name": "b", "path": "a\\b", "size": 0, "modified_ms": 1}, {"kind": "file", "name": "c", "path": "a\\c", "size": 12, "modified_ms": 1797934075130_i64}]});
        // The hour depends on the time zone of the machine.
        let text = sent("list_dir", list);
        assert!(
            text.starts_with("{\"path\":\".\"}\nentries:\na\\b/\na\\c | 12 o | 20")
                && text.len() == 56,
            "{} {text}",
            text.len()
        );
        assert_eq!(
            sent("list_dir", json!({"path": ".", "count": 0, "entries": []})),
            "{\"path\":\".\"}\nentries:\n(rien)"
        );
        let hits = json!({"query": "q", "count": 1, "scanned_files": 3, "skipped_binary": 0, "literal_fallback": true, "matches": [{"path": "a.rs", "line": 4, "text": "  q"}]});
        assert_eq!(
            sent("search_text", hits),
            "{\"literal_fallback\":true}\nmatches:\na.rs:4:   q"
        );
        // A match that says more stays whole, and so do unread folders.
        let scored = json!({"matches": [{"path": "a.rs", "line": 4, "text": "q", "score": 2}]});
        assert_eq!(sent("search_text", scored.clone()), scored.to_string());
        assert!(sent("find_files", json!({"matches": [], "errors": 2})).contains("\"errors\":2"));
        assert!(sent(
            "find_files",
            json!({"matches": [], "count": 900, "truncated": true})
        )
        .contains("\"count\":900"));
    }

    #[test]
    fn an_empty_file_is_empty_and_the_rest_is_untouched() {
        assert_eq!(
            sent("read_file", json!({"path": "a", "content": "", "size": 0})),
            "{\"path\":\"a\"}\ncontent:\n"
        );
        for (tool, content) in [
            ("read_file", r#"{"ok":false,"error":"absent"}"#),
            ("run_command", r#"{"ok":true,"result":{"stdout":"cou"#),
            ("mcp__x__y", r#"{"ok":true,"result":{"command":"utile"}}"#),
            ("fetch_url", r#"{"ok":true,"result":{"content":"a\nb"}}"#),
        ] {
            assert_eq!(for_model(tool, content), content);
        }
    }
}
