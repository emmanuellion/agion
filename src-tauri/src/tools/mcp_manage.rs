//! `mcp_manage`: the agent reads and changes the MCP servers of the settings.

use serde_json::{json, Value};

use crate::config::McpServer;

/// What the agent sees of each server: never a token, a header value nor an
/// environment value, which may hold keys.
pub fn describe(servers: &[McpServer]) -> Vec<Value> {
    servers
        .iter()
        .map(|server| {
            let mut seen = json!({
                "name": server.name,
                "enabled": server.enabled,
                "transport": if server.is_http() { "http" } else { "stdio" },
                "from_plugin": !server.cwd.is_empty(),
            });
            if server.is_http() {
                seen["url"] = json!(server.url);
                seen["auth"] = json!(if server.auth.kind.is_empty() {
                    "none"
                } else {
                    server.auth.kind.as_str()
                });
                if !server.headers.is_empty() {
                    seen["headers"] = json!(server.headers.keys().collect::<Vec<_>>());
                }
            } else {
                seen["command"] = json!(server.command);
                seen["args"] = json!(server.args);
                if !server.env.is_empty() {
                    seen["env"] = json!(server.env.keys().collect::<Vec<_>>());
                }
            }
            seen
        })
        .collect()
}

/// A name that fits in a tool name and a file: letters, digits, `-`, `_`, `.`.
fn clean_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("nom de serveur vide".into());
    }
    if name.chars().count() > 40 {
        return Err("nom de serveur trop long (40 caractères au plus)".into());
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(format!(
            "nom de serveur invalide : « {name} ». Lettres, chiffres, - _ . seulement"
        ));
    }
    Ok(name.to_string())
}

fn strings(args: &Value, key: &str) -> Option<Vec<String>> {
    args.get(key).and_then(Value::as_array).map(|list| {
        list.iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string)
            .collect()
    })
}

fn pairs(args: &Value, key: &str) -> Option<std::collections::BTreeMap<String, String>> {
    args.get(key).and_then(Value::as_object).map(|map| {
        map.iter()
            .filter_map(|(name, value)| {
                Some((name.trim().to_string(), value.as_str()?.to_string()))
            })
            .filter(|(name, _)| !name.is_empty())
            .collect()
    })
}

/// Applies one change to the servers of the settings. Gives what was done and
/// the servers whose connection must be stopped to take the change.
pub fn change(
    servers: &mut Vec<McpServer>,
    action: &str,
    args: &Value,
) -> Result<(Value, Vec<String>), String> {
    let wanted = args
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    match action {
        "add" => {
            let name = clean_name(wanted)?;
            if servers.iter().any(|server| server.name == name) {
                return Err(format!("un serveur MCP s'appelle déjà « {name} »"));
            }
            let mut server = McpServer {
                name: name.clone(),
                enabled: true,
                ..Default::default()
            };
            fill(&mut server, args)?;
            servers.push(server.clone());
            Ok((
                json!({"added": name, "server": describe(&[server])[0]}),
                vec![name],
            ))
        }
        "update" => {
            let index = servers
                .iter()
                .position(|server| server.name == wanted)
                .ok_or_else(|| format!("aucun serveur MCP nommé « {wanted} »"))?;
            if !servers[index].cwd.is_empty() {
                return Err(format!(
                    "« {wanted} » vient d'un plugin : modifie ou désactive le plugin"
                ));
            }
            let mut server = servers[index].clone();
            let old = server.name.clone();
            if let Some(renamed) = args
                .get("new_name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                let renamed = clean_name(renamed)?;
                if renamed != old && servers.iter().any(|other| other.name == renamed) {
                    return Err(format!("un serveur MCP s'appelle déjà « {renamed} »"));
                }
                server.name = renamed;
            }
            fill(&mut server, args)?;
            let name = server.name.clone();
            servers[index] = server.clone();
            let mut stopped = vec![name.clone()];
            if old != name {
                stopped.push(old);
            }
            Ok((
                json!({"updated": name, "server": describe(&[server])[0]}),
                stopped,
            ))
        }
        "remove" => {
            let index = servers
                .iter()
                .position(|server| server.name == wanted)
                .ok_or_else(|| format!("aucun serveur MCP nommé « {wanted} »"))?;
            if !servers[index].cwd.is_empty() {
                return Err(format!(
                    "« {wanted} » vient d'un plugin : désactive le plugin"
                ));
            }
            servers.remove(index);
            Ok((json!({"removed": wanted}), vec![wanted.to_string()]))
        }
        "enable" | "disable" => {
            let server = servers
                .iter_mut()
                .find(|server| server.name == wanted)
                .ok_or_else(|| format!("aucun serveur MCP nommé « {wanted} »"))?;
            server.enabled = action == "enable";
            Ok((
                json!({"name": wanted, "enabled": server.enabled}),
                vec![wanted.to_string()],
            ))
        }
        other => Err(format!("action inconnue : {other}")),
    }
}

/// Sets on `server` what the arguments give, leaving the rest as it is.
fn fill(server: &mut McpServer, args: &Value) -> Result<(), String> {
    if let Some(transport) = args
        .get("transport")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        match transport {
            "stdio" | "http" => server.transport = transport.to_string(),
            other => return Err(format!("transport inconnu : {other} (stdio ou http)")),
        }
    }
    if let Some(command) = args
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        server.command = command.to_string();
    }
    if let Some(list) = strings(args, "args") {
        server.args = list;
    }
    if let Some(map) = pairs(args, "env") {
        server.env = map;
    }
    if let Some(url) = args
        .get("url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        server.url = url.to_string();
    }
    if let Some(map) = pairs(args, "headers") {
        server.headers = map;
    }
    if let Some(token) = args
        .get("token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        server.auth.kind = "bearer".into();
        server.auth.token = token.to_string();
    }
    if let Some(enabled) = args.get("enabled").and_then(Value::as_bool) {
        server.enabled = enabled;
    }
    if server.is_http() {
        if !(server.url.starts_with("http://") || server.url.starts_with("https://")) {
            return Err("un serveur http demande une adresse http:// ou https://".into());
        }
    } else if server.command.trim().is_empty() {
        return Err("un serveur stdio demande une commande".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_is_added_changed_and_removed_without_showing_its_keys() {
        let mut servers = Vec::new();
        let (done, stopped) = change(
            &mut servers,
            "add",
            &json!({"name": "blender", "command": "uvx", "args": ["blender-mcp"], "env": {"BLENDER_MCP_PORT": "9876"}}),
        )
        .unwrap();
        assert_eq!(done["added"], "blender");
        assert_eq!(stopped, ["blender"]);
        assert_eq!(servers[0].transport, "");
        assert_eq!(servers[0].args, ["blender-mcp"]);
        assert!(servers[0].enabled);
        // The value of an environment variable may be a key: only its name shows.
        let seen = describe(&servers);
        assert_eq!(seen[0]["env"], json!(["BLENDER_MCP_PORT"]));
        assert!(seen[0].get("args").is_some());

        // A second server of the same name is refused.
        assert!(change(
            &mut servers,
            "add",
            &json!({"name": "blender", "command": "x"})
        )
        .is_err());
        // A stdio server needs a command, an http one an address.
        assert!(change(&mut servers, "add", &json!({"name": "vide"})).is_err());
        assert!(change(
            &mut servers,
            "add",
            &json!({"name": "loin", "transport": "http", "url": "ftp://x"})
        )
        .is_err());

        let (done, stopped) = change(
            &mut servers,
            "update",
            &json!({"name": "blender", "new_name": "blender2", "enabled": false}),
        )
        .unwrap();
        assert_eq!(done["updated"], "blender2");
        assert_eq!(stopped, ["blender2", "blender"]);
        assert!(!servers[0].enabled);
        assert_eq!(servers[0].command, "uvx");

        let (done, _) = change(&mut servers, "enable", &json!({"name": "blender2"})).unwrap();
        assert_eq!(done["enabled"], true);
        assert!(change(&mut servers, "remove", &json!({"name": "absent"})).is_err());
        change(&mut servers, "remove", &json!({"name": "blender2"})).unwrap();
        assert!(servers.is_empty());

        // A server of a plugin is not the user's to change.
        let mut plugin = McpServer {
            name: "crm".into(),
            command: "x".into(),
            cwd: "/p".into(),
            ..Default::default()
        };
        plugin.enabled = true;
        let mut list = vec![plugin];
        assert!(change(&mut list, "remove", &json!({"name": "crm"})).is_err());
        assert!(change(
            &mut list,
            "update",
            &json!({"name": "crm", "enabled": false})
        )
        .is_err());
        assert_eq!(describe(&list)[0]["from_plugin"], true);
    }
}
