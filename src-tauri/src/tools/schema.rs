use serde_json::Value;

/// Validate tool arguments against the JSON Schema shipped in the tool
/// definition. This covers the subset used by Agion's tools: type, properties,
/// required, enum, minimum, maximum, items and additionalProperties.
pub fn validate_tool_arguments(
    definitions: &[Value],
    name: &str,
    arguments: &Value,
) -> Result<(), String> {
    let definition = definitions
        .iter()
        .find(|item| item["function"]["name"].as_str() == Some(name))
        .ok_or_else(|| format!("outil inconnu : {name}"))?;
    let schema = &definition["function"]["parameters"];
    validate(schema, arguments, "arguments")
}

fn validate(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    if let Some(expected) = schema.get("type").and_then(|v| v.as_str()) {
        let matches = match expected {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
            "number" => value.is_number(),
            "null" => value.is_null(),
            _ => true,
        };
        if !matches {
            return Err(format!("{path} doit être de type {expected}"));
        }
    }

    if let Some(values) = schema.get("enum").and_then(|v| v.as_array()) {
        if !values.iter().any(|candidate| candidate == value) {
            let expected: Vec<String> = values.iter().map(|item| item.to_string()).collect();
            return Err(format!(
                "{path} doit valoir l'une des valeurs suivantes : {}",
                expected.join(", ")
            ));
        }
    }

    if let Some(object) = value.as_object() {
        if let Some(required) = schema.get("required").and_then(|v| v.as_array()) {
            for key in required.iter().filter_map(|v| v.as_str()) {
                if !object.contains_key(key) {
                    // The names received: the model sees which one it got wrong.
                    let received: Vec<&str> = object.keys().map(String::as_str).collect();
                    let received = if received.is_empty() {
                        "rien".into()
                    } else {
                        received.join(", ")
                    };
                    return Err(format!("{path}.{key} est requis (reçu : {received})"));
                }
            }
        }
        if let Some(properties) = schema.get("properties").and_then(|v| v.as_object()) {
            for (key, property_schema) in properties {
                if let Some(property) = object.get(key) {
                    validate(property_schema, property, &format!("{path}.{key}"))?;
                }
            }
            if schema.get("additionalProperties").and_then(|v| v.as_bool()) == Some(false) {
                for key in object.keys() {
                    if !properties.contains_key(key) {
                        return Err(format!("{path}.{key} n'est pas autorisé"));
                    }
                }
            }
        }
    }

    if let Some(array) = value.as_array() {
        if let Some(item_schema) = schema.get("items") {
            for (index, item) in array.iter().enumerate() {
                validate(item_schema, item, &format!("{path}[{index}]"))?;
            }
        }
    }

    if let Some(number) = value.as_f64() {
        if let Some(minimum) = schema.get("minimum").and_then(|v| v.as_f64()) {
            if number < minimum {
                return Err(format!("{path} doit être supérieur ou égal à {minimum}"));
            }
        }
        if let Some(maximum) = schema.get("maximum").and_then(|v| v.as_f64()) {
            if number > maximum {
                return Err(format!("{path} doit être inférieur ou égal à {maximum}"));
            }
        }
    }

    Ok(())
}

/// Names other agents give to the arguments of the same tools, already
/// normalised. A model trained on them writes these ones.
const ALIASES: [(&str, &[&str]); 6] = [
    ("command", &["cmd", "commandline", "script"]),
    (
        "path",
        &["filepath", "file", "filename", "absolutepath", "targetfile"],
    ),
    ("cwd", &["workingdirectory", "workdir", "directory"]),
    ("content", &["contents", "text", "codecontent"]),
    ("timeout_secs", &["timeout", "timeoutms", "timeoutseconds"]),
    ("background", &["runinbackground", "isbackground"]),
];

/// Gives their real name to arguments written under a neighbouring one
/// (`CommandLine` for `command`). Only an unknown name moves, and only to a
/// property left empty. True when something changed.
pub fn repair_names(definitions: &[Value], name: &str, arguments: &mut Value) -> bool {
    let plain = |key: &str| -> String {
        key.chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_lowercase()
    };
    let Some(definition) = definitions
        .iter()
        .find(|item| item["function"]["name"] == name)
    else {
        return false;
    };
    let Some(properties) = definition["function"]["parameters"]["properties"].as_object() else {
        return false;
    };
    let Some(object) = arguments.as_object_mut() else {
        return false;
    };
    let unknown: Vec<String> = object
        .keys()
        .filter(|key| !properties.contains_key(*key))
        .cloned()
        .collect();
    let mut changed = false;
    for key in unknown {
        let written = plain(&key);
        let known = |property: &&String| {
            plain(property) == written
                || ALIASES.iter().any(|(real, others)| {
                    *real == property.as_str() && others.contains(&written.as_str())
                })
        };
        let Some(real) = properties
            .keys()
            .filter(|property| !object.contains_key(*property))
            .find(known)
        else {
            continue;
        };
        let Some(mut value) = object.remove(&key) else {
            continue;
        };
        if real == "timeout_secs" {
            // The others count in milliseconds.
            if let Some(number) = value.as_f64() {
                let seconds = if number > 1000.0 || written.ends_with("ms") {
                    number / 1000.0
                } else {
                    number
                };
                let most = properties[real]["maximum"].as_f64().unwrap_or(f64::MAX);
                value = Value::from(seconds.ceil().clamp(1.0, most) as u64);
            }
        }
        object.insert(real.clone(), value);
        changed = true;
    }
    changed
}

/// Best-effort repair for small-model tool arguments. Keeps the original value
/// if it is already valid JSON.
pub fn repair_json(raw: &str) -> String {
    let mut text = raw.trim().to_string();
    if text.starts_with("```") {
        text = text
            .trim_start_matches("```json")
            .trim_start_matches("```JSON")
            .trim_start_matches("```")
            .trim_end_matches("```")
            .trim()
            .to_string();
    }
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) {
        if end > start {
            text = text[start..=end].to_string();
        }
    }
    text = text.replace(['“', '”'], "\"").replace(['‘', '’'], "'");
    // Remove trailing commas before } or ].
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    for (index, ch) in chars.iter().enumerate() {
        if *ch == ',' {
            let next = chars[index + 1..]
                .iter()
                .find(|candidate| !candidate.is_whitespace());
            if matches!(next, Some('}') | Some(']')) {
                continue;
            }
        }
        out.push(*ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn definitions() -> Vec<Value> {
        vec![json!({
            "type": "function",
            "function": {
                "name": "edit_file",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string"},
                        "old_string": {"type": "string"},
                        "replace_all": {"type": "boolean"}
                    },
                    "required": ["path", "old_string"],
                    "additionalProperties": false
                }
            }
        })]
    }

    #[test]
    fn accepts_valid_arguments() {
        validate_tool_arguments(
            &definitions(),
            "edit_file",
            &json!({"path": "a.txt", "old_string": "x"}),
        )
        .unwrap();
    }

    #[test]
    fn rejects_missing_and_wrong_types() {
        let error =
            validate_tool_arguments(&definitions(), "edit_file", &json!({"path": 42})).unwrap_err();
        assert!(error.contains("old_string"));
    }

    #[test]
    fn rejects_unknown_tool_and_extra_fields() {
        assert!(validate_tool_arguments(&definitions(), "nope", &json!({})).is_err());
        let error = validate_tool_arguments(
            &definitions(),
            "edit_file",
            &json!({"path": "a", "old_string": "b", "extra": true}),
        )
        .unwrap_err();
        assert!(error.contains("extra"));
    }

    #[test]
    fn gives_back_their_name_to_neighbouring_arguments() {
        let tools = [
            json!({"function": {"name": "run_command", "parameters": {"type": "object", "properties": {
            "command": {"type": "string"}, "timeout_secs": {"type": "integer", "maximum": 300}, "cwd": {"type": "string"}
        }, "required": ["command"]}}}),
        ];
        let mut args =
            json!({"CommandLine": "npm test", "description": "tests", "timeout": 600_000});
        assert!(repair_names(&tools, "run_command", &mut args));
        assert_eq!(
            args,
            json!({"command": "npm test", "description": "tests", "timeout_secs": 300})
        );
        // A name already there is never replaced.
        let mut both = json!({"command": "a", "cmd": "b"});
        assert!(!repair_names(&tools, "run_command", &mut both));
        let error = validate_tool_arguments(&tools, "run_command", &json!({"foo": 1})).unwrap_err();
        assert!(error.contains("command est requis (reçu : foo)"), "{error}");
    }

    #[test]
    fn repairs_fenced_and_trailing_comma_json() {
        let repaired = repair_json("```json\n{\"path\": \"a\", \"old_string\": \"x\",}\n```");
        let parsed: Value = serde_json::from_str(&repaired).unwrap();
        assert_eq!(parsed["path"], "a");
    }
}
