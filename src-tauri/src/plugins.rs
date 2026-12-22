//! Plugins: a folder that brings skills and MCP servers together. Reads the open
//! format (https://agent-plugins.org: plugin.json, skills/, mcp.json) and the
//! folders made for Claude Code or Codex.
//!
//! A plugin is installed switched off, under `plugins/` in the data folder. The
//! agent can read it, never write in it. What it brings joins the settings of a
//! run (`apply`) and is never saved with them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{Config, McpServer};
use crate::skills::Skill;

/// Where a manifest may be: the open format first.
const MANIFESTS: [&str; 3] = ["plugin.json", ".claude-plugin/plugin.json", ".codex-plugin/plugin.json"];
/// Where a catalogue of plugins may be.
const CATALOGUES: [&str; 2] = [".claude-plugin/marketplace.json", ".agents/plugins/marketplace.json"];
/// Parts of other agents that Agion does not run, named to the user.
const IGNORED: [(&str, &str); 7] = [
    ("hooks", "hooks"),
    ("hooks.json", "hooks"),
    ("agents", "agents"),
    (".lsp.json", "serveurs de langage"),
    ("output-styles", "styles de réponse"),
    ("monitors", "moniteurs"),
    (".app.json", "applications ChatGPT"),
];
const MAX_FILES: usize = 20_000;
const MAX_BYTES: u64 = 200 * 1024 * 1024;
/// Longest text file read whole: a manifest, a skill.
const MAX_TEXT: u64 = 512 * 1024;
const CLONE_TIMEOUT: Duration = Duration::from_secs(180);

/// What the user decided about an installed plugin.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginSettings {
    pub name: String,
    pub enabled: bool,
    /// Values its MCP servers ask for: an API key, an address.
    pub variables: BTreeMap<String, String>,
}

/// An installed plugin, as the settings show it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Plugin {
    pub name: String,
    pub version: String,
    pub description: String,
    /// Where it came from, to install it again.
    pub source: String,
    pub skills: Vec<PluginSkill>,
    pub servers: Vec<PluginServer>,
    /// Names of the values its servers need.
    pub variables: Vec<String>,
    /// What it holds and Agion leaves aside.
    pub ignored: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginSkill {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginServer {
    pub name: String,
    /// The command it runs on the computer, or the address it talks to.
    pub runs: String,
}

/// A plugin found in a repository that holds several.
#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub name: String,
    pub description: String,
    pub source: String,
}

/// The outcome of an installation.
#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Installed {
    Plugin(Box<Plugin>),
    /// Several in there: the user picks one.
    Choose(Vec<Found>),
}

fn root(data_dir: &Path) -> PathBuf {
    data_dir.join("plugins")
}

/// Lower-case letters, digits, dots and dashes, as in the open format.
fn valid_name(name: &str) -> bool {
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    name.len() <= 64
        && edge(name.chars().next())
        && edge(name.chars().last())
        && !name.contains("..")
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '.'))
}

fn read_text(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_TEXT {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    Some(text.trim_start_matches('\u{feff}').to_string())
}

/// `relative` inside `dir`, links followed; None when it leads outside.
fn inside(dir: &Path, relative: &str) -> Option<PathBuf> {
    // Written by the plugin or the model: looking at a share sends the user's credentials.
    if crate::security::is_network_path(relative, &[]) {
        return None;
    }
    let dir = crate::security::canonicalize(dir).ok()?;
    let path = crate::security::canonicalize(dir.join(relative)).ok()?;
    path.starts_with(&dir).then_some(path)
}

fn manifest(dir: &Path) -> Option<Value> {
    MANIFESTS.iter().find_map(|name| serde_json::from_str(&read_text(&inside(dir, name)?)?).ok())
}

/// Something to load right here, manifest or not.
fn is_plugin(dir: &Path) -> bool {
    manifest(dir).is_some() || [".mcp.json", "mcp.json", "SKILL.md"].iter().any(|name| dir.join(name).is_file())
}

/// `name` and `description` of a SKILL.md, and its text. The front matter is
/// YAML; this reads what the two fields use: quotes, `>` and `|`, continuation.
fn front_matter(text: &str) -> (BTreeMap<String, String>, String) {
    let text = text.replace("\r\n", "\n");
    let mut fields: BTreeMap<String, String> = BTreeMap::new();
    let Some((head, body)) = text.strip_prefix("---\n").and_then(|rest| rest.split_once("\n---")) else {
        return (fields, text);
    };
    let mut current: Option<String> = None;
    for line in head.lines() {
        let nested = line.starts_with([' ', '\t']);
        if let (true, Some(key)) = (nested || line.trim().is_empty(), &current) {
            let value = fields.entry(key.clone()).or_default();
            if !value.is_empty() && !line.trim().is_empty() {
                value.push(' ');
            }
            value.push_str(line.trim());
            continue;
        }
        let Some((key, value)) = line.split_once(':') else { continue };
        let value = value.trim();
        let value = if matches!(value, ">" | "|" | ">-" | "|-" | ">+" | "|+") { "" } else { value };
        current = Some(key.trim().to_string());
        fields.insert(key.trim().to_string(), value.to_string());
    }
    for value in fields.values_mut() {
        for quote in ['"', '\''] {
            if value.len() > 1 && value.starts_with(quote) && value.ends_with(quote) {
                *value = value[1..value.len() - 1].replace("\\\"", "\"").replace("''", "'");
                break;
            }
        }
    }
    let body = body.split_once('\n').map_or("", |(_, body)| body);
    (fields, body.trim().to_string())
}

/// The skill files of a plugin: `skills/*/SKILL.md`, the folders its manifest
/// adds, its commands, or a SKILL.md at its root.
fn skill_files(dir: &Path, manifest: &Value) -> Vec<PathBuf> {
    let listed = |field: &str| -> Vec<String> {
        match &manifest[field] {
            Value::String(path) => vec![path.clone()],
            Value::Array(paths) => paths.iter().filter_map(|path| path.as_str().map(str::to_string)).collect(),
            _ => Vec::new(),
        }
    };
    let children = |folder: &Path| -> Vec<PathBuf> {
        let mut found: Vec<PathBuf> = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        found.sort();
        found
    };
    let mut files = Vec::new();
    for folder in std::iter::once("skills".to_string()).chain(listed("skills")) {
        let Some(folder) = inside(dir, &folder) else { continue };
        files.push(folder.join("SKILL.md"));
        files.extend(children(&folder).into_iter().map(|child| child.join("SKILL.md")));
    }
    for path in std::iter::once("commands".to_string()).chain(listed("commands")) {
        let Some(path) = inside(dir, &path) else { continue };
        let found = if path.is_dir() { children(&path) } else { vec![path] };
        files.extend(found.into_iter().filter(|file| file.extension().is_some_and(|ext| ext == "md")));
    }
    files.push(dir.join("SKILL.md"));
    // Links out of the plugin are dropped, repeats too.
    let home = crate::security::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    let mut seen = std::collections::HashSet::new();
    files
        .into_iter()
        .filter_map(|file| crate::security::canonicalize(file).ok())
        .filter(|file| file.is_file() && file.starts_with(&home) && seen.insert(file.clone()))
        .collect()
}

/// A skill file, with the folder its own files are in.
struct SkillFile {
    skill: Skill,
    folder: PathBuf,
}

fn read_skills(dir: &Path, name: &str, manifest: &Value) -> Vec<SkillFile> {
    let mut found: Vec<SkillFile> = Vec::new();
    for file in skill_files(dir, manifest) {
        let (Some(text), Some(folder)) = (read_text(&file), file.parent()) else { continue };
        let (fields, body) = front_matter(&text);
        let fallback = if file.ends_with("SKILL.md") { folder } else { file.as_path() };
        let fallback = fallback.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let short = fields.get("name").filter(|name| !name.is_empty()).cloned().unwrap_or(fallback);
        let id = format!("{name}:{short}");
        if body.is_empty() || found.iter().any(|other| other.skill.id == id) {
            continue;
        }
        let description = fields.get("description").cloned().unwrap_or_default();
        found.push(SkillFile {
            skill: Skill { id, name: short, description, instructions: body, builtin: false },
            folder: folder.to_path_buf(),
        });
    }
    found
}

/// Replaces `${NAME}` and `${NAME:-default}`. A name `value` does not know keeps
/// its default, or stays as written and is added to `missing`.
fn expand(text: &str, value: &dyn Fn(&str) -> Option<String>, missing: &mut Vec<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let Some(length) = rest[start..].find('}') else {
            rest = &rest[start..];
            break;
        };
        let written = &rest[start..=start + length];
        let inner = &written[2..written.len() - 1];
        let (name, default) = inner.split_once(":-").map_or((inner, None), |(name, default)| (name, Some(default)));
        match value(name).or(default.map(str::to_string)) {
            Some(value) => out.push_str(&value),
            None => {
                out.push_str(written);
                if !missing.iter().any(|known| known == name) {
                    missing.push(name.to_string());
                }
            }
        }
        rest = &rest[start + length + 1..];
    }
    out.push_str(rest);
    out
}

/// An MCP server of a plugin, and the values it still lacks.
struct ServerEntry {
    server: McpServer,
    missing: Vec<String>,
}

/// Definitions of the MCP servers: name, definition, and whether the file is of
/// the open format, where only PLUGIN_ROOT and PLUGIN_DATA are replaced.
fn server_definitions(dir: &Path, manifest: &Value) -> Vec<(String, Value, bool)> {
    let file = |name: &str| -> Option<Value> { serde_json::from_str(&read_text(&inside(dir, name)?)?).ok() };
    let mut sources: Vec<(Value, bool)> = Vec::new();
    sources.extend(file("mcp.json").map(|value| (value, true)));
    sources.extend(file(".mcp.json").map(|value| (value, false)));
    let declared = match &manifest["mcpServers"] {
        Value::Array(items) => items.clone(),
        Value::Null => Vec::new(),
        one => vec![one.clone()],
    };
    for item in declared {
        match item.as_str() {
            Some(path) => sources.extend(file(path).map(|value| (value, false))),
            None => sources.push((item, false)),
        }
    }
    let mut found: Vec<(String, Value, bool)> = Vec::new();
    for (value, open) in sources {
        // Either {"mcpServers": {...}} or the servers directly.
        let servers = if value["mcpServers"].is_object() { &value["mcpServers"] } else { &value };
        for (name, server) in servers.as_object().into_iter().flatten().filter(|(_, server)| server.is_object()) {
            found.retain(|(known, _, _)| known != name);
            found.push((name.clone(), server.clone(), open));
        }
    }
    found
}

/// Where a plugin keeps its own files, and what its placeholders stand for.
struct Places<'a> {
    dir: &'a Path,
    data: PathBuf,
    workspace: String,
    variables: &'a BTreeMap<String, String>,
}

impl Places<'_> {
    fn value(&self, name: &str, open: bool) -> Option<String> {
        match name {
            "PLUGIN_ROOT" => Some(self.dir.display().to_string()),
            "PLUGIN_DATA" => Some(self.data.display().to_string()),
            _ if open => Some(format!("${{{name}}}")),
            "CLAUDE_PLUGIN_ROOT" => Some(self.dir.display().to_string()),
            "CLAUDE_PLUGIN_DATA" => Some(self.data.display().to_string()),
            "CLAUDE_PROJECT_DIR" => Some(self.workspace.clone()),
            // Only what the user typed for this plugin. The environment of the
            // computer may hold keys that are none of its business.
            _ => self.variables.get(name.trim_start_matches("user_config.")).filter(|value| !value.is_empty()).cloned(),
        }
    }
}

/// Turns the definitions into servers. What cannot run here comes back by name.
fn read_servers(plugin: &str, manifest: &Value, places: &Places) -> (Vec<ServerEntry>, Vec<String>) {
    let (mut servers, mut refused) = (Vec::new(), Vec::new());
    for (name, definition, open) in server_definitions(places.dir, manifest) {
        let mut missing = Vec::new();
        let value = |name: &str| places.value(name, open);
        let mut text = |field: &Value| expand(field.as_str().unwrap_or_default(), &value, &mut missing);
        let mut map = |field: &Value| -> BTreeMap<String, String> {
            field.as_object().into_iter().flatten().map(|(key, value)| (key.clone(), text(value))).collect()
        };
        let (env, headers) = (map(&definition["env"]), map(&definition["headers"]));
        let kind = definition["type"].as_str().unwrap_or(if definition["url"].is_string() { "http" } else { "stdio" });
        let mut server = McpServer {
            name: if name == plugin { name.clone() } else { format!("{plugin}-{name}") },
            enabled: true,
            ..Default::default()
        };
        let ready = match kind {
            "stdio" => {
                server.command = text(&definition["command"]);
                if let Some(relative) = server.command.strip_prefix("./") {
                    server.command = inside(places.dir, relative).map(|path| path.display().to_string()).unwrap_or_default();
                }
                server.args = definition["args"].as_array().into_iter().flatten().map(&mut text).collect();
                let cwd = text(&definition["cwd"]);
                let cwd = if cwd.is_empty() { places.dir.to_path_buf() } else { places.dir.join(cwd) };
                server.cwd = cwd.display().to_string();
                server.env = env;
                for (key, path) in [("PLUGIN_ROOT", places.dir), ("PLUGIN_DATA", places.data.as_path())] {
                    server.env.insert(key.into(), path.display().to_string());
                    server.env.insert(format!("CLAUDE_{key}"), path.display().to_string());
                }
                !server.command.is_empty()
            }
            "http" | "streamable-http" => {
                server.transport = "http".into();
                server.url = text(&definition["url"]);
                server.headers = headers;
                // The address may still hold a value to fill in.
                !missing.is_empty() || safe_url(&server.url)
            }
            _ => false,
        };
        if ready {
            servers.push(ServerEntry { server, missing });
        } else {
            refused.push(format!("serveur MCP « {name} »"));
        }
    }
    (servers, refused)
}

/// https, or this computer.
fn safe_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| match url.scheme() {
        "https" => true,
        "http" => match url.host() {
            Some(url::Host::Domain(name)) => name == "localhost",
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        },
        _ => false,
    })
}

/// Reads the plugin in `dir`.
fn describe(dir: &Path, name: &str, source: &str) -> Plugin {
    let manifest = manifest(dir).unwrap_or_default();
    let text = |field: &str| manifest[field].as_str().unwrap_or_default().trim().to_string();
    let nothing = BTreeMap::new();
    let places = Places { dir, data: PathBuf::from("${PLUGIN_DATA}"), workspace: String::new(), variables: &nothing };
    let (servers, mut ignored) = read_servers(name, &manifest, &places);
    for (path, label) in IGNORED {
        if (dir.join(path).exists() || manifest.get(path).is_some()) && !ignored.iter().any(|known| known == label) {
            ignored.push(label.to_string());
        }
    }
    let mut variables: Vec<String> = Vec::new();
    for name in servers.iter().flat_map(|entry| &entry.missing) {
        let name = name.trim_start_matches("user_config.").to_string();
        if !variables.contains(&name) {
            variables.push(name);
        }
    }
    let skills = read_skills(dir, name, &manifest);
    let mut description = text("description");
    if description.is_empty() && skills.len() == 1 {
        description = skills[0].skill.description.clone();
    }
    Plugin {
        name: name.to_string(),
        version: text("version"),
        description,
        source: source.to_string(),
        skills: skills.into_iter().map(|file| PluginSkill { name: file.skill.name, description: file.skill.description }).collect(),
        servers: servers
            .into_iter()
            .map(|entry| PluginServer {
                runs: if entry.server.is_http() {
                    entry.server.url
                } else {
                    let folder = dir.display().to_string();
                    [vec![entry.server.command], entry.server.args].concat().join(" ").replace(&folder, "<plugin>")
                },
                name: entry.server.name,
            })
            .collect(),
        variables,
        ignored,
    }
}

/// Every installed plugin.
pub fn list(data_dir: &Path) -> Vec<Plugin> {
    let mut plugins: Vec<Plugin> = std::fs::read_dir(root(data_dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().to_string();
            (valid_name(&name) && entry.path().is_dir()).then(|| {
                let source = read_text(&source_file(data_dir, &name)).unwrap_or_default();
                describe(&entry.path(), &name, source.trim())
            })
        })
        .collect();
    plugins.sort_by(|a, b| a.name.cmp(&b.name));
    plugins
}

/// Beside the plugin, not in it. The `_` keeps it out of the plugin names.
fn source_file(data_dir: &Path, name: &str) -> PathBuf {
    root(data_dir).join(format!("_{name}.source"))
}

fn enabled<'a>(cfg: &'a Config, data_dir: &'a Path) -> impl Iterator<Item = (&'a PluginSettings, PathBuf)> {
    cfg.plugins
        .iter()
        .filter(|plugin| plugin.enabled && valid_name(&plugin.name))
        .map(move |plugin| (plugin, root(data_dir).join(&plugin.name)))
        .filter(|(_, dir)| dir.is_dir())
}

/// Adds to the settings of a run what the enabled plugins bring. Returns the
/// servers left out because a value is missing.
pub fn apply(cfg: &mut Config, data_dir: &Path) -> Vec<String> {
    let (mut servers, mut skills, mut warnings) = (Vec::new(), Vec::new(), Vec::new());
    for (plugin, dir) in enabled(cfg, data_dir) {
        let dir = crate::security::canonicalize(&dir).unwrap_or(dir);
        let manifest = manifest(&dir).unwrap_or_default();
        let data = data_dir.join("plugins-data").join(&plugin.name);
        let workspace = crate::config::expand_tilde(&cfg.agent.workspace).display().to_string();
        let places = Places { dir: &dir, data, workspace, variables: &plugin.variables };
        for entry in read_servers(&plugin.name, &manifest, &places).0 {
            if entry.missing.is_empty() {
                let _ = std::fs::create_dir_all(&places.data);
                servers.push(entry.server);
            } else {
                let names: Vec<&str> = entry.missing.iter().map(|name| name.trim_start_matches("user_config.")).collect();
                warnings.push(format!(
                    "plugin « {} » : il manque {} (Réglages, Plugins)",
                    plugin.name,
                    names.join(", ")
                ));
            }
        }
        skills.extend(read_skills(&dir, &plugin.name, &manifest).into_iter().map(|file| file.skill.id));
    }
    // A server of the user keeps its name.
    servers.retain(|server: &McpServer| !cfg.tools.mcp_servers.iter().any(|mine| mine.name == server.name));
    cfg.tools.mcp_servers.extend(servers);
    cfg.agent.enabled_skills.extend(skills);
    warnings.dedup();
    warnings
}

/// Whether a skill id names a skill of a plugin.
pub fn is_plugin_skill(id: &str) -> bool {
    id.contains(':')
}

/// The skill files of one plugin, by the ids `apply` gave.
fn skills_of(data_dir: &Path, name: &str) -> Vec<SkillFile> {
    let dir = root(data_dir).join(name);
    if !valid_name(name) || !dir.is_dir() {
        return Vec::new();
    }
    let dir = crate::security::canonicalize(&dir).unwrap_or(dir);
    read_skills(&dir, name, &manifest(&dir).unwrap_or_default())
}

/// The skills behind those ids.
pub fn skills(data_dir: &Path, ids: &[String]) -> Vec<Skill> {
    let mut names: Vec<&str> = ids.iter().filter_map(|id| id.split_once(':')).map(|(name, _)| name).collect();
    names.dedup();
    names.iter().flat_map(|name| skills_of(data_dir, name)).map(|file| file.skill).filter(|skill| ids.contains(&skill.id)).collect()
}

/// What load_skill gives for a plugin's skill: its text and the names of its
/// files, or one of these files.
pub fn load(data_dir: &Path, id: &str, file: Option<&str>) -> Result<Value, String> {
    let name = id.split_once(':').map_or("", |(name, _)| name);
    let found = skills_of(data_dir, name).into_iter().find(|found| found.skill.id == id).ok_or("compétence introuvable")?;
    if let Some(file) = file {
        let path = inside(&found.folder, file).ok_or_else(|| format!("fichier absent de la compétence : {file}"))?;
        let text = read_text(&path).ok_or_else(|| format!("{file} n'est pas un texte lisible"))?;
        return Ok(serde_json::json!({"name": id, "file": file, "content": text}));
    }
    let root = crate::security::canonicalize(root(data_dir).join(name)).map_err(|e| e.to_string())?;
    let mut instructions = found.skill.instructions;
    for (variable, path) in [("PLUGIN_ROOT", &root), ("CLAUDE_PLUGIN_ROOT", &root), ("CLAUDE_SKILL_DIR", &found.folder)] {
        instructions = instructions.replace(&format!("${{{variable}}}"), &path.display().to_string());
    }
    let mut value = serde_json::json!({"name": id, "instructions": instructions});
    // The files of a folder of its own; beside a command there are only others.
    let files: Vec<String> = if found.folder.join("SKILL.md").is_file() {
        walkdir::WalkDir::new(&found.folder)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|entry| !entry.file_name().to_string_lossy().starts_with('.') && entry.file_name() != "node_modules")
            .flatten()
            .filter(|entry| entry.file_type().is_file() && entry.file_name() != "SKILL.md")
            .filter_map(|entry| Some(entry.path().strip_prefix(&found.folder).ok()?.to_string_lossy().replace('\\', "/")))
            .take(60)
            .collect()
    } else {
        Vec::new()
    };
    if !files.is_empty() {
        value["files"] = serde_json::json!(files);
        value["folder"] = serde_json::json!(found.folder.display().to_string());
        value["note"] = serde_json::json!("Lis un de ces fichiers avec load_skill et file. Un script se lance depuis folder, en lecture seule : écris tes résultats dans l'espace de travail.");
    }
    Ok(value)
}

/// Where to take a plugin from.
#[derive(Debug, PartialEq)]
enum Source {
    Folder(PathBuf),
    Git { url: String, branch: Option<String>, folder: String },
}

/// A folder of the computer, `owner/repo`, or an https address. A folder of the
/// repository follows `#`, or is in the address copied from GitHub.
fn parse_source(text: &str) -> Result<Source, String> {
    let text = text.trim().trim_matches('"');
    let path = crate::config::expand_tilde(text);
    if path.is_absolute() {
        // Before any access: a network path would send the user's credentials.
        if crate::security::is_network_path(text, &[]) || crate::security::is_network_path(&path.to_string_lossy(), &[]) {
            return Err("un dossier réseau n'est pas accepté".into());
        }
        return if path.is_dir() { Ok(Source::Folder(path)) } else { Err(format!("dossier introuvable : {text}")) };
    }
    let (address, folder) = text.split_once('#').map_or((text, ""), |(address, folder)| (address, folder));
    let mut folder = folder.trim_matches('/').to_string();
    let mut branch = None;
    let url = if let Some(rest) = address.strip_prefix("https://") {
        let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
        match parts.as_slice() {
            [host, owner, repo, "tree", name, inner @ ..] => {
                branch = Some(name.to_string());
                if folder.is_empty() {
                    folder = inner.join("/");
                }
                format!("https://{host}/{owner}/{repo}")
            }
            [_, _, ..] => address.to_string(),
            _ => return Err("adresse de dépôt incomplète".into()),
        }
    } else {
        let word = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        match address.trim_matches('/').split('/').collect::<Vec<_>>().as_slice() {
            [owner, repo] if word(owner) && word(repo) => format!("https://github.com/{owner}/{repo}"),
            _ => return Err("donne un dossier, une adresse https de dépôt Git, ou « auteur/dépôt » pour GitHub".into()),
        }
    };
    if url::Url::parse(&url).map_or(true, |url| !url.username().is_empty() || url.password().is_some()) {
        return Err("adresse de dépôt refusée : pas d'identifiant ni de mot de passe dedans".into());
    }
    if branch.as_deref().is_some_and(|branch| branch.starts_with('-')) {
        return Err("branche invalide".into());
    }
    Ok(Source::Git { url, branch, folder })
}

async fn clone(url: &str, branch: Option<&str>, target: &Path) -> Result<(), String> {
    let mut command = tokio::process::Command::new("git");
    // https only, no link, no hook, and never a password prompt.
    command.args(["-c", "protocol.allow=never", "-c", "protocol.https.allow=always", "-c", "core.symlinks=false", "-c", "core.longpaths=true", "-c", "core.hooksPath=/dev/null"]);
    command.args(["clone", "--quiet", "--depth", "1", "--no-tags"]);
    if let Some(branch) = branch {
        command.args(["--branch", branch]);
    }
    command
        .arg("--")
        .arg(url)
        .arg(target)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    let output = tokio::time::timeout(CLONE_TIMEOUT, command.output())
        .await
        .map_err(|_| "le téléchargement a pris trop de temps".to_string())?
        .map_err(|e| format!("git est nécessaire pour installer depuis une adresse ({e})"))?;
    if output.status.success() {
        return Ok(());
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(format!("dépôt impossible à télécharger : {}", crate::tools::truncate_chars(error.trim(), 300).0))
}

/// Copies files and folders, leaving links and `.git` out.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let (mut files, mut bytes) = (0, 0);
    for entry in walkdir::WalkDir::new(from).into_iter().filter_entry(|entry| entry.file_name() != ".git") {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = to.join(entry.path().strip_prefix(from).map_err(|e| e.to_string())?);
        if entry.file_type().is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else if entry.file_type().is_file() {
            files += 1;
            bytes += entry.metadata().map_or(0, |meta| meta.len());
            if files > MAX_FILES || bytes > MAX_BYTES {
                return Err(format!("plugin trop gros : {MAX_FILES} fichiers et {} Mo au plus", MAX_BYTES / 1024 / 1024));
            }
            std::fs::copy(entry.path(), &target).map_err(|e| format!("{} : {e}", entry.path().display()))?;
        }
    }
    Ok(())
}

/// The plugins of a repository that is not one itself.
fn search(dir: &Path, base: &str) -> Vec<Found> {
    let mut found = Vec::new();
    let mut walk = walkdir::WalkDir::new(dir)
        .min_depth(1)
        .max_depth(4)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| !matches!(entry.file_name().to_str(), Some(".git" | "node_modules")));
    while let Some(entry) = walk.next() {
        let Ok(entry) = entry else { continue };
        if !entry.file_type().is_dir() || !is_plugin(entry.path()) {
            continue;
        }
        walk.skip_current_dir();
        let relative = entry.path().strip_prefix(dir).unwrap_or(entry.path()).to_string_lossy().replace('\\', "/");
        let fallback = entry.file_name().to_string_lossy().to_string();
        let plugin = describe(entry.path(), &name_of(entry.path(), &fallback), "");
        if plugin.skills.is_empty() && plugin.servers.is_empty() {
            continue;
        }
        let source = if Path::new(base).is_absolute() { format!("{base}/{relative}") } else { format!("{base}#{relative}") };
        found.push(Found { name: plugin.name, description: plugin.description, source });
    }
    found
}

/// The plugins a catalogue lists that live in other repositories.
fn elsewhere(dir: &Path) -> Vec<Found> {
    let Some(catalogue) = CATALOGUES.iter().find_map(|name| serde_json::from_str::<Value>(&read_text(&inside(dir, name)?)?).ok()) else {
        return Vec::new();
    };
    let text = |value: &Value| value.as_str().unwrap_or_default().trim_matches('/').to_string();
    catalogue["plugins"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|plugin| {
            let source = &plugin["source"];
            let repo = text(&source["repo"]);
            let url = if repo.is_empty() { text(&source["url"]) } else { format!("https://github.com/{repo}") };
            let (url, path, branch) = (url.trim_end_matches(".git"), text(&source["path"]), text(&source["ref"]));
            // shortcut: a branch with a slash in its name is not found, until parse_source gets a form for it
            let source = match (path.is_empty(), branch.is_empty()) {
                (true, true) => url.to_string(),
                (false, true) => format!("{url}#{path}"),
                (_, false) => format!("{url}/tree/{branch}/{path}"),
            };
            matches!(parse_source(&source), Ok(Source::Git { .. }))
                .then(|| Found { name: text(&plugin["name"]), description: text(&plugin["description"]), source })
        })
        .collect()
}

/// The name in the manifest, or that of the folder, made valid.
fn name_of(dir: &Path, fallback: &str) -> String {
    let name = manifest(dir).and_then(|manifest| manifest["name"].as_str().map(str::to_string)).unwrap_or_else(|| fallback.into());
    let mut clean = String::new();
    for c in name.trim().to_ascii_lowercase().chars() {
        let c = if c.is_ascii_alphanumeric() || c == '.' { c } else { '-' };
        if !(matches!(c, '-' | '.') && clean.ends_with(['-', '.'])) {
            clean.push(c);
        }
    }
    clean.truncate(64);
    clean.trim_matches(['-', '.']).to_string()
}

/// Installs a plugin, switched off, or updates it when it comes from the same place.
pub async fn install(data_dir: &Path, text: &str) -> Result<Installed, String> {
    let source = parse_source(text)?;
    let plugins = root(data_dir);
    std::fs::create_dir_all(&plugins).map_err(|e| e.to_string())?;
    // Made here, so that the files get the rights of this folder.
    let staging = tempdir_in(&plugins)?;
    let result = install_from(data_dir, &source, text.trim().trim_matches('"'), &staging).await;
    remove_dir(&staging).ok();
    result
}

fn tempdir_in(folder: &Path) -> Result<PathBuf, String> {
    let path = folder.join(format!("_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Git marks its files read-only, which Windows then refuses to delete.
fn remove_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    for entry in walkdir::WalkDir::new(path).into_iter().flatten().filter(|entry| entry.file_type().is_file()) {
        if let Ok(meta) = entry.metadata() {
            let mut rights = meta.permissions();
            if rights.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                rights.set_readonly(false);
                let _ = std::fs::set_permissions(entry.path(), rights);
            }
        }
    }
    std::fs::remove_dir_all(path)
}

async fn install_from(data_dir: &Path, source: &Source, text: &str, staging: &Path) -> Result<Installed, String> {
    let (folder, fallback, base) = match source {
        Source::Folder(path) => (path.clone(), path.file_name().unwrap_or_default().to_string_lossy().to_string(), text),
        Source::Git { url, branch, folder } => {
            let checkout = staging.join("depot");
            clone(url, branch.as_deref(), &checkout).await?;
            let found = inside(&checkout, folder).filter(|path| path.is_dir()).ok_or_else(|| format!("dossier absent du dépôt : {folder}"))?;
            let last = folder.rsplit('/').next().filter(|name| !name.is_empty());
            let last = last.unwrap_or_else(|| url.trim_end_matches(".git").rsplit('/').next().unwrap_or("plugin"));
            (found, last.to_string(), text)
        }
    };
    // A catalogue may keep shared skills at its root: its plugins come first.
    let catalogue = CATALOGUES.iter().any(|name| folder.join(name).is_file());
    let here = manifest(&folder).is_some() || !catalogue && (is_plugin(&folder) || folder.join("skills").is_dir());
    if !here {
        let base = match source {
            // The branch and the folder already asked for stay in the address.
            Source::Git { folder, .. } if !folder.is_empty() => {
                let inner = search(&folder_in(staging, folder), "");
                return choose(inner.into_iter().map(|found| Found { source: joined(text, folder, &found.source), ..found }).collect());
            }
            _ => base,
        };
        let mut found = search(&folder, base);
        found.extend(elsewhere(&folder));
        return choose(found);
    }
    let name = name_of(&folder, &fallback);
    if !valid_name(&name) {
        return Err("ce plugin n'a pas de nom utilisable".into());
    }
    // Else an enabled plugin could be replaced by a stranger of the same name.
    let known = read_text(&source_file(data_dir, &name)).unwrap_or_default();
    if root(data_dir).join(&name).is_dir() && known.trim() != text {
        return Err(format!("un plugin « {name} » est déjà installé depuis {} : supprime-le d'abord", known.trim()));
    }
    let ready = staging.join("pret");
    copy(&folder, &ready)?;
    let plugin = describe(&ready, &name, text);
    if plugin.skills.is_empty() && plugin.servers.is_empty() {
        return Err("rien d'utilisable ici : ni compétence, ni serveur MCP".into());
    }
    // The servers of the version being replaced hold its files open.
    stop_servers(data_dir, &name);
    let target = root(data_dir).join(&name);
    let old = staging.join("ancien");
    if target.exists() {
        std::fs::rename(&target, &old).map_err(|e| format!("l'ancienne version est encore utilisée : {e}"))?;
    }
    if let Err(error) = std::fs::rename(&ready, &target) {
        let _ = std::fs::rename(&old, &target);
        return Err(error.to_string());
    }
    std::fs::write(source_file(data_dir, &name), text).map_err(|e| e.to_string())?;
    Ok(Installed::Plugin(Box::new(describe(&target, &name, text))))
}

fn folder_in(staging: &Path, folder: &str) -> PathBuf {
    staging.join("depot").join(folder)
}

/// The address of a plugin found under `folder`, itself asked for in `text`.
fn joined(text: &str, folder: &str, found: &str) -> String {
    let found = found.trim_start_matches('#');
    match text.split_once('#') {
        Some((address, _)) => format!("{address}#{folder}/{found}"),
        None => format!("{text}/{found}"),
    }
}

fn choose(found: Vec<Found>) -> Result<Installed, String> {
    if found.is_empty() {
        return Err("aucun plugin trouvé ici : ni plugin.json, ni compétence, ni serveur MCP".into());
    }
    Ok(Installed::Choose(found))
}

fn stop_servers(data_dir: &Path, name: &str) {
    let dir = root(data_dir).join(name);
    for server in describe(&dir, name, "").servers {
        crate::mcp::stop(&server.name);
    }
}

/// Deletes a plugin and what it stored.
pub fn remove(data_dir: &Path, name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("nom de plugin invalide".into());
    }
    stop_servers(data_dir, name);
    let dir = root(data_dir).join(name);
    if dir.is_dir() {
        remove_dir(&dir).map_err(|e| format!("suppression impossible : {e}"))?;
    }
    let _ = remove_dir(&data_dir.join("plugins-data").join(name));
    let _ = std::fs::remove_file(source_file(data_dir, name));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, files: &[(&str, &str)]) {
        for (name, text) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
    }

    const SKILL: &str = "---\nname: devis\ndescription: >\n  Prépare un devis.\n  À utiliser pour un prix.\n---\nLis ${CLAUDE_PLUGIN_ROOT}/tarifs.csv.\n";

    fn sample(dir: &Path) {
        write(
            dir,
            &[
                (".claude-plugin/plugin.json", r#"{"name": "Ventes", "version": "1.2.0", "description": "Outils de vente"}"#),
                ("skills/devis/SKILL.md", SKILL),
                ("skills/devis/references/tva.md", "20 %"),
                ("commands/relance.md", "---\ndescription: \"Relance: un client\"\n---\nRelance $ARGUMENTS."),
                ("hooks/hooks.json", "{}"),
                (
                    ".mcp.json",
                    r#"{"mcpServers": {
                        "crm": {"command": "node", "args": ["${CLAUDE_PLUGIN_ROOT}/s.js", "--mode", "${MODE:-lecture}"], "env": {"KEY": "${CRM_KEY}"}},
                        "web": {"type": "http", "url": "https://mcp.example.com/v1"},
                        "clair": {"type": "http", "url": "http://mcp.example.com/v1"},
                        "vieux": {"type": "sse", "url": "https://mcp.example.com/sse"}
                    }}"#,
                ),
            ],
        );
    }

    async fn installed(data: &Path, source: &Path) -> Plugin {
        match install(data, &source.display().to_string()).await.unwrap() {
            Installed::Plugin(plugin) => *plugin,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_plugin_brings_its_skills_and_servers_once_enabled() {
        let (data, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        sample(source.path());
        let plugin = installed(data.path(), source.path()).await;
        assert_eq!((plugin.name.as_str(), plugin.version.as_str()), ("ventes", "1.2.0"));
        assert_eq!(plugin.skills.iter().map(|skill| skill.name.as_str()).collect::<Vec<_>>(), ["devis", "relance"]);
        assert_eq!(plugin.skills[0].description, "Prépare un devis. À utiliser pour un prix.");
        assert_eq!(plugin.skills[1].description, "Relance: un client");
        assert_eq!(plugin.variables, ["CRM_KEY"]);
        assert_eq!(plugin.servers[0].runs.replace('\\', "/"), "node <plugin>/s.js --mode lecture");
        assert!(plugin.ignored.contains(&"hooks".to_string()), "{:?}", plugin.ignored);
        assert!(plugin.ignored.iter().any(|name| name.contains("clair")) && plugin.ignored.iter().any(|name| name.contains("vieux")));

        // Installed is not enabled.
        let mut cfg = Config::default();
        apply(&mut cfg, data.path());
        assert!(cfg.tools.mcp_servers.is_empty() && cfg.agent.enabled_skills.is_empty());

        cfg.plugins = vec![PluginSettings { name: "ventes".into(), enabled: true, ..Default::default() }];
        let mut run = cfg.clone();
        let warnings = apply(&mut run, data.path());
        assert!(warnings[0].contains("CRM_KEY"), "{warnings:?}");
        assert_eq!(run.tools.mcp_servers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["ventes-web"]);

        cfg.plugins[0].variables.insert("CRM_KEY".into(), "k".into());
        assert!(apply(&mut cfg, data.path()).is_empty());
        let crm = &cfg.tools.mcp_servers[0];
        assert_eq!((crm.name.as_str(), crm.env["KEY"].as_str()), ("ventes-crm", "k"));
        assert!(Path::new(&crm.args[0]).is_absolute() && Path::new(&crm.cwd).is_dir(), "{crm:?}");
        assert_eq!(cfg.agent.enabled_skills, ["ventes:devis", "ventes:relance"]);
    }

    #[tokio::test]
    async fn a_skill_gives_its_text_then_its_files_and_nothing_outside() {
        let (data, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        sample(source.path());
        installed(data.path(), source.path()).await;
        std::fs::write(data.path().join("config.json"), "secret").unwrap();
        let skill = load(data.path(), "ventes:devis", None).unwrap();
        assert!(!skill["instructions"].as_str().unwrap().contains("${"), "{skill}");
        assert_eq!(skill["files"], serde_json::json!(["references/tva.md"]));
        assert_eq!(load(data.path(), "ventes:devis", Some("references/tva.md")).unwrap()["content"], "20 %");
        for bad in ["../../../../config.json", "../../.mcp.json", "absent.md"] {
            assert!(load(data.path(), "ventes:devis", Some(bad)).is_err(), "{bad}");
        }
        assert!(load(data.path(), "ventes:devis", Some(&data.path().join("config.json").display().to_string())).is_err());
        assert!(load(data.path(), "..:devis", None).is_err());

        // Updated from the same place, never replaced by another of that name.
        installed(data.path(), source.path()).await;
        let other = tempfile::tempdir().unwrap();
        sample(other.path());
        let refused = install(data.path(), &other.path().display().to_string()).await.unwrap_err();
        assert!(refused.contains("déjà installé"), "{refused}");

        remove(data.path(), "ventes").unwrap();
        assert!(list(data.path()).is_empty() && remove(data.path(), "../x").is_err());
    }

    #[tokio::test]
    async fn the_open_format_replaces_only_its_own_names() {
        let (data, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        write(
            source.path(),
            &[
                ("plugin.json", r#"{"$schema": "https://agent-plugins.org/schemas/1.1.0/plugin.schema.json", "name": "base"}"#),
                ("bin/run.py", ""),
                ("mcp.json", r#"{"mcpServers": {"base": {"type": "stdio", "command": "./bin/run.py", "args": ["${PLUGIN_DATA}/x", "${HOME}"], "cwd": "./bin"},
                                 "dehors": {"type": "stdio", "command": "./../../run.py"}}}"#),
            ],
        );
        let plugin = installed(data.path(), source.path()).await;
        assert_eq!(plugin.servers.len(), 1, "{plugin:?}");
        let mut cfg = Config { plugins: vec![PluginSettings { name: "base".into(), enabled: true, ..Default::default() }], ..Default::default() };
        assert!(apply(&mut cfg, data.path()).is_empty());
        let server = &cfg.tools.mcp_servers[0];
        assert_eq!((server.name.as_str(), server.args[1].as_str()), ("base", "${HOME}"));
        assert!(Path::new(&server.command).is_file() && server.cwd.replace('\\', "/").ends_with("base/./bin"), "{server:?}");
    }

    #[tokio::test]
    async fn a_catalogue_offers_its_plugins_and_an_empty_folder_is_refused() {
        let (data, source) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        assert!(install(data.path(), &source.path().display().to_string()).await.is_err());
        let listed = r#"{"plugins": [
            {"name": "ici", "source": "./plugins/ventes"},
            {"name": "ailleurs", "source": {"source": "git-subdir", "url": "https://github.com/a/b.git", "path": "plugins/x", "ref": "main"}},
            {"name": "piege", "source": {"source": "url", "url": "ext::sh -c x"}}]}"#;
        write(source.path(), &[(".claude-plugin/marketplace.json", listed), ("skills/pdf/SKILL.md", SKILL)]);
        sample(&source.path().join("plugins/ventes"));
        let Installed::Choose(found) = install(data.path(), &source.path().display().to_string()).await.unwrap() else { panic!() };
        assert_eq!(found.iter().map(|found| found.name.as_str()).collect::<Vec<_>>(), ["ventes", "pdf", "ailleurs"]);
        assert_eq!(found[2].source, "https://github.com/a/b/tree/main/plugins/x");
        let Installed::Plugin(plugin) = install(data.path(), &found[1].source).await.unwrap() else { panic!() };
        assert_eq!((plugin.name.as_str(), plugin.skills.len()), ("pdf", 1));
        // Nothing left behind.
        let left: Vec<_> = std::fs::read_dir(root(data.path())).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left.len(), 2, "{left:?}");
    }

    /// Real repositories: the open format, Claude Code's, and a list of skills.
    #[tokio::test]
    #[ignore = "requires network access"]
    async fn live_public_repositories_install() {
        let data = tempfile::tempdir().unwrap();
        for source in ["anthropics/skills", "anthropics/claude-code", "openai/plugins"] {
            let started = std::time::Instant::now();
            let Installed::Choose(found) = install(data.path(), source).await.unwrap() else { panic!("{source}") };
            println!("{source} : {}", found.iter().map(|found| found.name.as_str()).collect::<Vec<_>>().join(", "));
            let Installed::Plugin(plugin) = install(data.path(), &found[0].source).await.unwrap() else { panic!("{}", found[0].source) };
            println!("{} ({:?}) : {:?} {:?} {:?} {:?}", plugin.name, started.elapsed(), plugin.skills.len(), plugin.servers, plugin.variables, plugin.ignored);
        }
    }

    #[test]
    fn sources_are_folders_or_https_repositories() {
        let git = |url: &str, branch: Option<&str>, folder: &str| {
            Ok(Source::Git { url: url.into(), branch: branch.map(str::to_string), folder: folder.into() })
        };
        assert_eq!(parse_source("a/b"), git("https://github.com/a/b", None, ""));
        assert_eq!(parse_source("a/b#plugins/x"), git("https://github.com/a/b", None, "plugins/x"));
        assert_eq!(parse_source("https://github.com/a/b/tree/main/plugins/x/"), git("https://github.com/a/b", Some("main"), "plugins/x"));
        assert_eq!(parse_source("https://git.example.com/g/a/b.git"), git("https://git.example.com/g/a/b.git", None, ""));
        for bad in ["", "a", "--upload-pack=x/y z", "http://github.com/a/b", "ssh://git@h/a", "ext::sh -c x", "https://u:p@h.fr/a/b", "https://h.fr/a/b/tree/-x", "file:///etc", "https://h.fr"] {
            assert!(parse_source(bad).is_err(), "{bad}");
        }
        // Refused as a network path, before any access.
        assert!(parse_source("~///hote.invalid/partage").is_err_and(|error| cfg!(not(windows)) || error.contains("réseau")));
        assert_eq!(inside(&std::env::temp_dir(), r"\\hote.invalid\partage"), None);
        assert_eq!(joined("a/b#x", "x", "#y"), "a/b#x/y");
        assert_eq!(joined("https://github.com/a/b/tree/main/x", "x", "#y"), "https://github.com/a/b/tree/main/x/y");
    }

    #[test]
    fn placeholders_keep_what_is_unknown() {
        let mut missing = Vec::new();
        let value = |name: &str| (name == "A").then(|| "${B}".to_string());
        assert_eq!(expand("x${A}-${B}-${C:-d}-${", &value, &mut missing), "x${B}-${B}-d-${");
        assert_eq!(missing, ["B"]);
    }
}
