use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;

use crate::config::AllowRule;
use crate::security::PathGuard;

pub mod artifact;
pub mod browser;
pub mod browser_session;
pub mod computer;
mod catalog;
pub mod data;
pub mod diagnostics;
pub mod document;
pub mod files;
pub mod hooks;
pub mod image;
pub mod lean;
pub mod mcp_manage;
pub mod navigation;
pub mod office;
pub mod outline;
pub mod patch;
pub mod project;
pub mod python;
pub mod schema;
pub mod screen;
pub mod shell;
pub mod web;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Risk {
    Read,
    Network,
    Write,
    Destructive,
    Shell,
}

impl Risk {
    pub fn label(self) -> &'static str {
        match self {
            Risk::Read => "lecture",
            Risk::Network => "réseau",
            Risk::Write => "écriture",
            Risk::Destructive => "suppression",
            Risk::Shell => "commande",
        }
    }

    /// Changes something on the machine. Refused in plan mode and by sub-agents.
    pub fn mutates(self) -> bool {
        matches!(self, Risk::Write | Risk::Destructive | Risk::Shell)
    }
}

/// Section a tool is listed under in the settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Files,
    Search,
    Web,
    Code,
    Documents,
    Memory,
    Agent,
}

/// Capability switch a tool depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Requires {
    Nothing,
    WebSearch,
    WebFetch,
    Python,
    Shell,
    Subagents,
    /// A model that reads images.
    Vision,
    /// Chrome, Edge or Chromium on this computer.
    Browser,
    /// The user lets the agent use the mouse and the keyboard.
    Computer,
    /// An enabled skill too long to be in the prompt.
    Skills,
    /// Someone to answer: not in a sub-agent.
    User,
}

type BlockingFn = fn(&ToolContext, &Value) -> Result<Value, String>;
type AsyncFn = for<'a> fn(&'a ToolContext, &'a Value) -> BoxFuture<'a, Result<Value, String>>;

pub enum Handler {
    /// Synchronous filesystem work, run on the blocking pool.
    Blocking(BlockingFn),
    Async(AsyncFn),
    /// Needs the model client: executed by the agent loop itself.
    Agent,
}

/// Everything the app knows about one tool. Adding a tool means adding one
/// entry to `catalog::TOOLS`.
pub struct ToolSpec {
    pub name: &'static str,
    pub group: Group,
    pub risk: Risk,
    pub requires: Requires,
    /// Verb phrase shown in approvals and in the chat ("Lire", "Supprimer").
    pub title: &'static str,
    /// Argument quoted after the title.
    pub subject: Option<&'static str>,
    /// Second argument appended to the summary, with its preposition.
    pub also: Option<(&'static str, &'static str)>,
    /// Arguments holding paths. The guard resolves them before any approval.
    pub paths: &'static [&'static str],
    pub description: &'static str,
    pub parameters: fn() -> Value,
    pub handler: Handler,
}

#[derive(Debug, Clone)]
pub struct ToolContext {
    pub guard: PathGuard,
    pub workspace: PathBuf,
    pub data_dir: PathBuf,
    pub resource_dir: PathBuf,
    pub tools: crate::config::ToolsConfig,
    pub shell_enabled: bool,
    pub python_enabled: bool,
    pub computer_enabled: bool,
    pub sandbox_enabled: bool,
    pub subagents: bool,
    /// The model reads images (view_image).
    pub vision: bool,
    /// Longest result the model gets, in characters: read_file stops there.
    pub output_cap: usize,
    /// Enabled skills, by id (load_skill).
    pub skills: Vec<String>,
    /// Someone can answer a question (ask_user).
    pub user: bool,
    /// Conversation the changes are made for. Empty outside of one.
    pub session: String,
    /// The user's commands to run after a change.
    pub hooks: Vec<crate::config::Hook>,
    /// Tools of the MCP servers, discovered at the start of a run.
    pub mcp: crate::mcp::Tools,
}

impl ToolContext {
    pub fn from_config(
        cfg: &crate::config::Config,
        data_dir: &std::path::Path,
        resource_dir: &std::path::Path,
    ) -> Self {
        let workspace = crate::config::expand_tilde(&cfg.agent.workspace);
        let guard = PathGuard::new(&workspace, !cfg.agent.restrict_to_workspace).allow_paths(
            cfg.agent
                .extra_allowed_paths
                .iter()
                .map(|path| crate::config::expand_tilde(path)),
        );
        Self {
            guard,
            workspace,
            data_dir: data_dir.to_path_buf(),
            resource_dir: resource_dir.to_path_buf(),
            tools: cfg.tools.clone(),
            shell_enabled: cfg.agent.shell_enabled,
            python_enabled: cfg.agent.python_enabled,
            computer_enabled: cfg.agent.computer_enabled,
            sandbox_enabled: cfg.agent.sandbox_enabled,
            hooks: cfg.agent.hooks.clone(),
            subagents: cfg.agent.subagents_enabled,
            vision: cfg.vision(),
            output_cap: cfg.agent.max_tool_output_chars,
            skills: cfg.agent.enabled_skills.clone(),
            user: true,
            session: String::new(),
            mcp: Default::default(),
        }
    }

    /// Best-effort snapshot used by the undo feature. A failed snapshot never
    /// blocks the actual tool operation.
    pub fn backup(&self, paths: &[&std::path::Path], label: &str) {
        if let Err(error) = crate::backup::snapshot(&self.data_dir, &self.session, paths, label) {
            eprintln!("agion: sauvegarde impossible ({label}) : {error}");
        }
    }

    fn provides(&self, requirement: Requires) -> bool {
        match requirement {
            Requires::Nothing => true,
            Requires::WebSearch => self.tools.search_enabled,
            Requires::WebFetch => self.tools.fetch_enabled,
            Requires::Python => self.python_enabled,
            Requires::Shell => self.shell_enabled,
            Requires::Subagents => self.subagents,
            Requires::Vision => self.vision,
            Requires::Browser => browser::available(),
            // One mouse: only the main agent holds it.
            Requires::Computer => cfg!(windows) && self.computer_enabled && self.vision && self.user,
            Requires::Skills => crate::skills::has_long(&self.data_dir, &self.skills),
            Requires::User => self.user,
        }
    }

    fn offers(&self, spec: &ToolSpec) -> bool {
        self.provides(spec.requires) && !self.disabled(spec.name)
    }

    fn disabled(&self, name: &str) -> bool {
        self.tools.disabled.iter().any(|disabled| disabled == name)
    }

    /// The MCP tool behind a model-facing name.
    pub fn mcp_tool(&self, name: &str) -> Option<&crate::mcp::McpTool> {
        if !crate::mcp::is_mcp(name) {
            return None;
        }
        self.mcp.iter().find(|tool| tool.name == name)
    }
}

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub content: String,
    pub is_error: bool,
}

impl ToolResult {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            content: json!({"ok": false, "error": message.into()}).to_string(),
            is_error: true,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Assessment {
    pub risk: Risk,
    pub summary: String,
    pub invalid: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApprovalRequest {
    pub session_id: String,
    pub call_id: String,
    pub name: String,
    pub args: Value,
    pub risk: Risk,
    pub summary: String,
    pub reason: String,
    /// What « Toujours autoriser » would cover; None when it is not offered.
    pub always: Option<AllowRule>,
}

/// Row of the tool list shown in the settings.
#[derive(Debug, Clone, Serialize)]
pub struct ToolInfo {
    pub name: &'static str,
    pub group: Group,
    pub risk: Risk,
    pub title: &'static str,
    pub description: &'static str,
    /// Capability switch that must be on for the tool to be offered.
    pub requires: Requires,
}

pub struct ToolRegistry;

impl ToolRegistry {
    pub fn find(name: &str) -> Option<&'static ToolSpec> {
        catalog::TOOLS.iter().find(|spec| spec.name == name)
    }

    /// OpenAI-style function definitions for the tools offered in this context.
    pub fn definitions(ctx: &ToolContext) -> Vec<Value> {
        let builtin = catalog::TOOLS.iter().filter(|spec| ctx.offers(spec)).map(|spec| {
            json!({
                "type": "function",
                "function": {
                    "name": spec.name,
                    "description": spec.description,
                    "parameters": (spec.parameters)()
                }
            })
        });
        let mcp = ctx.mcp.iter().filter(|tool| !ctx.disabled(&tool.name)).map(|tool| {
            json!({
                "type": "function",
                "function": {
                    "name": tool.name,
                    "description": format!("[MCP {}] {}", tool.server, tool.description),
                    "parameters": tool.schema
                }
            })
        });
        let mut definitions: Vec<Value> = builtin.chain(mcp).collect();
        if cfg!(windows) {
            if let Some(tool) = definitions.iter_mut().find(|tool| tool["function"]["name"] == "run_command") {
                tool["function"]["parameters"]["properties"]["command"]["description"] = json!(if shell::speaks_bash(ctx.sandbox_enabled) {
                    "Commande pour bash (Git Bash sous Windows). Chemins : C:/dossier. Double la barre des options des programmes Windows : cmd //C, taskkill //F."
                } else {
                    "Commande pour cmd.exe : enchaîne avec && et non ;. Ni grep, ni head, ni autre outil Unix."
                });
            }
        }
        definitions
    }

    /// Changes something: refused in plan mode and by sub-agents that only read.
    pub fn mutates(ctx: &ToolContext, name: &str, args: &Value) -> bool {
        if let Some(tool) = ctx.mcp_tool(name) {
            return !tool.read_only;
        }
        let action = args["action"].as_str().unwrap_or_default();
        match name {
            // These ask first (Write risk) but change nothing: plan mode may use them.
            "browse" | "screenshot" => false,
            "clipboard" => action == "write",
            "computer" => !computer::looks(action),
            "browser_session" => browser_session::acts(action),
            "code_navigation" => action == "rename",
            // Its own writes ask one by one; here, it tells that files may change.
            "delegate" => bool_or(args, "write", false),
            _ => Self::find(name).is_some_and(|spec| call_risk(ctx, spec, args).mutates()),
        }
    }

    pub fn catalog() -> Vec<ToolInfo> {
        catalog::TOOLS
            .iter()
            .map(|spec| ToolInfo {
                name: spec.name,
                group: spec.group,
                risk: spec.risk,
                title: spec.title,
                description: spec.description,
                requires: spec.requires,
            })
            .collect()
    }

    /// Resolves the paths of a call and describes it, before any approval.
    pub fn assess(ctx: &ToolContext, name: &str, args: &Value) -> Assessment {
        if let Some(tool) = ctx.mcp_tool(name) {
            return assess_mcp(tool);
        }
        let Some(spec) = Self::find(name) else {
            return Assessment {
                risk: Risk::Shell,
                summary: name.to_string(),
                invalid: Some(format!("outil inconnu : {name}")),
            };
        };
        let paths = resolve_paths(ctx, spec, args);
        Assessment {
            risk: html_page(spec, args, &paths, call_risk(ctx, spec, args)),
            summary: summarize(spec, args, &paths),
            invalid: paths.invalid,
        }
    }

    /// What « Toujours autoriser » would cover for this call: the command, the
    /// site, or the tool. None for what is asked each time: a deletion,
    /// a command that holds a key.
    pub fn allow_rule(ctx: &ToolContext, name: &str, args: &Value, assessment: &Assessment) -> Option<AllowRule> {
        if assessment.invalid.is_some() || assessment.risk == Risk::Destructive {
            return None;
        }
        let tool = name.to_string();
        if ctx.mcp_tool(name).is_some() {
            return Some(AllowRule { tool, label: assessment.summary.clone(), ..Default::default() });
        }
        let spec = Self::find(name)?;
        let action = args["action"].as_str().unwrap_or_default();
        let site = |url: &str| match url::Url::parse(url) {
            Ok(url) if matches!(url.scheme(), "http" | "https") => url.origin().ascii_serialization(),
            _ => "les fichiers locaux".to_string(),
        };
        let mut folder = String::new();
        if assessment.risk == Risk::Shell {
            let cwd = ctx.guard.resolve(&str_or(args, "cwd", ".")).ok()?;
            folder = cwd.path.to_string_lossy().to_string();
        }
        let (target, label) = match name {
            "run_command" => {
                // The whole command, never its beginning: « git push » must not
                // open the way to « git push --force », nor to « && … ».
                let command = args["command"].as_str()?.trim();
                if command.is_empty() || crate::redact::secrets(command) != command {
                    return None;
                }
                (command.to_string(), format!("la commande « {} »", truncate_chars(command, 80).0))
            }
            "http_request" => {
                let target = format!("{} {}", str_or(args, "method", "GET").to_uppercase(), site(args["url"].as_str()?));
                (target.clone(), format!("les requêtes {target}"))
            }
            "browse" | "download_file" => {
                let target = site(args["url"].as_str()?);
                (target.clone(), format!("« {} » sur {target}", spec.title))
            }
            "browser_session" if action == "open" => {
                let target = site(args["url"].as_str()?);
                (format!("open {target}"), format!("ouvrir {target} dans le navigateur"))
            }
            "browser_session" => {
                let target = site(&browser_session::current_url()?);
                (target.clone(), format!("cliquer et écrire sur {target}"))
            }
            _ if !action.is_empty() => (action.to_string(), format!("« {} : {action} »", spec.title)),
            _ => (String::new(), format!("le tool « {} » ({name})", spec.title)),
        };
        Some(AllowRule { tool, target, folder, label })
    }

    pub async fn execute(
        ctx: &ToolContext,
        name: &str,
        args: &Value,
        max_chars: usize,
    ) -> ToolResult {
        let result = match Self::find(name).map(|spec| &spec.handler) {
            Some(Handler::Blocking(run)) => {
                let (run, ctx, args) = (*run, ctx.clone(), args.clone());
                tokio::task::spawn_blocking(move || run(&ctx, &args))
                    .await
                    .unwrap_or_else(|e| Err(format!("tâche interrompue : {e}")))
            }
            Some(Handler::Async(run)) => run(ctx, args).await,
            Some(Handler::Agent) => Err(format!("{name} ne peut pas être lancé hors d'un run")),
            None => Err(format!("outil inconnu : {name}")),
        };
        Self::wrap(result, max_chars)
    }

    /// Serializes a tool outcome into the `{ok, result | error}` envelope the
    /// model reads, capped to `max_chars`.
    pub fn wrap(result: Result<Value, String>, max_chars: usize) -> ToolResult {
        let (value, is_error) = match result {
            Ok(value) => (json!({"ok": true, "result": value}), false),
            Err(error) => (json!({"ok": false, "error": error}), true),
        };
        ToolResult {
            content: cap_json(value.to_string(), max_chars),
            is_error,
        }
    }
}

/// Risk of one call. The catalog gives the highest a tool can reach; the
/// actions known to do less are named here.
fn call_risk(ctx: &ToolContext, spec: &ToolSpec, args: &Value) -> Risk {
    let action = args["action"].as_str().unwrap_or_default();
    match spec.name {
        // Reading the servers, or trying one, changes nothing.
        "mcp_manage" if action == "list" => Risk::Read,
        "mcp_manage" if action == "test" => Risk::Network,
        "http_request" if matches!(str_or(args, "method", "GET").to_uppercase().as_str(), "GET" | "HEAD") => Risk::Network,
        "browser_session" if browser_session::looks(action) => Risk::Read,
        // A picture of whatever is open: ask first, as screenshot does.
        "computer" if computer::looks(action) => Risk::Write,
        "code_navigation" if action == "rename" => Risk::Write,
        // Starting a language server runs code of the project (build.rs,
        // proc-macros), as diagnostics does. Once it runs, looking is free.
        "code_navigation" => match opt_str(args, "path").and_then(|path| ctx.guard.resolve(&path).ok()) {
            Some(file) if lsp_to_start(ctx, &file.path) => Risk::Shell,
            _ => Risk::Read,
        },
        _ => spec.risk,
    }
}

fn lsp_to_start(ctx: &ToolContext, path: &std::path::Path) -> bool {
    crate::lsp::is_installed(path) && !crate::lsp::is_running(ctx, path)
}

/// Configured by the user, but its effects are unknown: anything not
/// declared read-only is treated as a write.
fn assess_mcp(tool: &crate::mcp::McpTool) -> Assessment {
    Assessment {
        risk: if tool.read_only { Risk::Network } else { Risk::Write },
        summary: format!("{} › {}", tool.server, tool.tool),
        invalid: None,
    }
}

/// Path arguments of a call, as the guard sees them.
struct ResolvedPaths {
    /// Field and path shown to the user.
    pretty: Vec<(&'static str, String)>,
    /// First refusal of the guard.
    invalid: Option<String>,
}

fn resolve_paths(ctx: &ToolContext, spec: &ToolSpec, args: &Value) -> ResolvedPaths {
    let mut paths = ResolvedPaths {
        pretty: Vec::new(),
        invalid: None,
    };
    for field in spec.paths {
        let Some(raw) = args.get(*field).and_then(|v| v.as_str()) else {
            continue;
        };
        if raw.trim().is_empty() {
            continue;
        }
        if let Some(file) = preview_name(ctx, spec.name, raw) {
            paths.pretty.push((field, file));
            continue;
        }
        match ctx.guard.resolve(raw) {
            Ok(resolved) => paths.pretty.push((field, ctx.guard.pretty(&resolved.path))),
            Err(error) => {
                paths.invalid.get_or_insert(error);
            }
        }
    }
    paths
}

/// File name of a capture the image tools may read, even in the restricted mode.
fn preview_name(ctx: &ToolContext, name: &str, raw: &str) -> Option<String> {
    if !matches!(name, "view_image" | "read_image_text") {
        return None;
    }
    let path = image::preview_path(ctx, raw)?;
    Some(path.file_name().unwrap_or_default().to_string_lossy().to_string())
}

/// inspect_artifact runs an HTML page's scripts in Chrome: it asks first, like browse.
/// The files a call names, for the hooks and the instructions of a folder.
pub fn action_paths(ctx: &ToolContext, name: &str, args: &Value) -> Vec<PathBuf> {
    let fields = ToolRegistry::find(name).map_or(&[][..], |spec| spec.paths).iter().filter(|field| **field != "cwd");
    let mut raw: Vec<String> = fields.filter_map(|field| args[*field].as_str().map(str::to_string)).collect();
    if name == "apply_patch" {
        let lines = args["patch"].as_str().unwrap_or_default().lines();
        let named = lines.filter_map(|line| line.strip_prefix("+++ ").or_else(|| line.strip_prefix("--- ")).or_else(|| line.strip_prefix("*** ").and_then(|line| line.split_once(": ")).map(|(_, path)| path)));
        let named = named.map(|path| path.split('\t').next().unwrap_or(path).trim()).filter(|path| *path != "/dev/null");
        raw.extend(named.map(|path| path.strip_prefix("a/").or_else(|| path.strip_prefix("b/")).unwrap_or(path).to_string()));
        raw.dedup();
    }
    raw.iter().filter_map(|path| ctx.guard.resolve(path).ok()).map(|resolved| resolved.path).collect()
}

fn html_page(spec: &ToolSpec, args: &Value, paths: &ResolvedPaths, risk: Risk) -> Risk {
    let is_html = |path: &str| {
        let path = path.trim().to_ascii_lowercase();
        path.ends_with(".html") || path.ends_with(".htm")
    };
    // Le chemin résolu compte aussi : « index.html. » sous Windows, ou un lien vers une page.
    let html = opt_str(args, "path").is_some_and(|path| is_html(&path))
        || paths.pretty.iter().any(|(_, path)| is_html(path));
    if spec.name == "inspect_artifact" && html && risk == Risk::Read {
        return Risk::Write;
    }
    risk
}

fn summarize(spec: &ToolSpec, args: &Value, paths: &ResolvedPaths) -> String {
    if spec.name == "browser_session" {
        if let Some(summary) = browser_session::describe(args) {
            return summary;
        }
    }
    let quoted = |field: &str| quoted_arg(args, &paths.pretty, field);
    let mut summary = spec.title.to_string();
    if let Some(value) = spec.subject.and_then(quoted) {
        summary.push_str(&format!(" « {value} »"));
    }
    if let Some((field, word)) = spec.also {
        if let Some(value) = quoted(field).filter(|value| value != ".") {
            summary.push_str(&format!(" {word} « {value} »"));
        }
    }
    if let Some(error) = &paths.invalid {
        summary.push_str(&format!(" ({error})"));
    }
    summary
}

/// An argument as quoted in a summary: its resolved path, or its raw text.
fn quoted_arg(args: &Value, pretty: &[(&str, String)], field: &str) -> Option<String> {
    if let Some((_, path)) = pretty.iter().find(|(key, _)| *key == field) {
        return Some(path.clone());
    }
    let raw = args.get(field)?.as_str()?.trim();
    (!raw.is_empty()).then(|| truncate_chars(raw, 140).0.replace('\n', " "))
}

pub fn str_arg(args: &Value, key: &str) -> Result<String, String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| format!("paramètre « {key} » manquant ou invalide"))
}

pub fn opt_str(args: &Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}

pub fn str_or(args: &Value, key: &str, default: &str) -> String {
    opt_str(args, key).unwrap_or_else(|| default.to_string())
}

pub fn bool_or(args: &Value, key: &str, default: bool) -> bool {
    args.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

pub fn u64_or(args: &Value, key: &str, default: u64) -> u64 {
    args.get(key).and_then(|v| v.as_u64()).unwrap_or(default)
}

pub fn truncate_chars(input: &str, max: usize) -> (String, bool) {
    if input.chars().count() <= max {
        return (input.to_string(), false);
    }
    let mut out = String::with_capacity(max + 32);
    for (i, c) in input.chars().enumerate() {
        if i >= max {
            break;
        }
        out.push(c);
    }
    out.push_str("\n… [tronqué]");
    (out, true)
}

fn cap_json(content: String, max_chars: usize) -> String {
    if content.chars().count() <= max_chars {
        return content;
    }

    // An error stays an error once cut; content that is not JSON reads as a success.
    let parsed = serde_json::from_str::<Value>(&content).ok();
    let ok = parsed.as_ref().and_then(|value| value.get("ok")).cloned().unwrap_or(Value::Bool(true));
    // Keep the shape of the result (path, counts, errors...) and shorten what
    // is long, instead of replacing everything with an opaque preview.
    if let Some(result) = parsed.as_ref().and_then(|value| value.get("result")) {
        if let Some(shaped) = shrink(result, &ok, max_chars) {
            return shaped;
        }
    }

    let total = content.chars().count();
    let head_len = max_chars.saturating_mul(60) / 100;
    let tail_len = max_chars.saturating_mul(25) / 100;
    let head: String = content.chars().take(head_len).collect();
    let tail: String = content
        .chars()
        .skip(total.saturating_sub(tail_len))
        .collect();
    json!({
        "ok": ok,
        "result": {
            "truncated": true,
            "total_chars": total,
            "head": head,
            "tail": tail,
            "note": "Sortie trop volumineuse, tronquée en tête et en queue."
        }
    })
    .to_string()
}

/// Texts up to this length are never cut: past it, list items go instead.
const MIN_TEXT: usize = 400;

/// The result envelope brought under `max` characters, using most of them:
/// long texts lose their middle, then lists lose their last items. None when
/// that is not enough.
fn shrink(result: &Value, ok: &Value, max: usize) -> Option<String> {
    let envelope = |result: &Value| {
        json!({
            "ok": ok,
            "result": result,
            "truncated": true,
            "note": "Sortie trop volumineuse : textes longs coupés en leur milieu, fins de listes retirées. Utilise offset/limit, max_results ou un chemin plus précis."
        })
        .to_string()
    };
    let mut lengths = Vec::new();
    measure(result, &mut lengths);
    // Escapes make the JSON longer than its texts: corrected at each pass.
    let mut room = max;
    loop {
        let share = crate::context::fair_share(&lengths, room);
        if share < MIN_TEXT {
            break;
        }
        let shaped = envelope(&cut(result, share, usize::MAX));
        let length = shaped.chars().count();
        if length <= max {
            return Some(shaped);
        }
        room = room * max / length * 98 / 100;
    }
    let mut items = longest_list(result);
    while items > 0 {
        let shaped = envelope(&cut(result, MIN_TEXT, items));
        let length = shaped.chars().count();
        if length <= max {
            return Some(shaped);
        }
        items = (items * max / length).min(items - 1);
    }
    None
}

/// Length of every text of a value.
fn measure(value: &Value, lengths: &mut Vec<usize>) {
    match value {
        Value::String(text) => lengths.push(text.chars().count()),
        Value::Array(items) => items.iter().for_each(|item| measure(item, lengths)),
        Value::Object(map) => map.values().for_each(|item| measure(item, lengths)),
        _ => {}
    }
}

fn longest_list(value: &Value) -> usize {
    match value {
        Value::Array(items) => items.iter().map(longest_list).max().unwrap_or(0).max(items.len()),
        Value::Object(map) => map.values().map(longest_list).max().unwrap_or(0),
        _ => 0,
    }
}

/// A copy with texts of `chars` characters and lists of `items` items at most.
fn cut(value: &Value, chars: usize, items: usize) -> Value {
    match value {
        Value::String(text) => json!(crate::context::cut_middle(text, chars)),
        Value::Array(list) => {
            let mut kept: Vec<Value> = list.iter().take(items).map(|item| cut(item, chars, items)).collect();
            if list.len() > items {
                kept.push(json!({"_omitted": list.len() - items}));
            }
            Value::Array(kept)
        }
        Value::Object(map) => map.iter().map(|(key, item)| (key.clone(), cut(item, chars, items))).collect(),
        other => other.clone(),
    }
}

#[cfg(test)]
pub(crate) fn test_context(dir: &std::path::Path) -> ToolContext {
    ToolContext {
        guard: PathGuard::new(dir, false),
        workspace: dir.to_path_buf(),
        data_dir: dir.to_path_buf(),
        resource_dir: dir.to_path_buf(),
        tools: crate::config::ToolsConfig::default(),
        shell_enabled: false,
        python_enabled: false,
        computer_enabled: false,
        hooks: Vec::new(),
        sandbox_enabled: false,
        subagents: false,
        vision: false,
        output_cap: 16_000,
        skills: Vec::new(),
        user: true,
        session: String::new(),
        mcp: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_allowing_covers_what_was_shown_and_nothing_more() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("web")).unwrap();
        let ctx = test_context(tmp.path());
        let rule = |name: &str, args: Value| {
            let assessment = ToolRegistry::assess(&ctx, name, &args);
            ToolRegistry::allow_rule(&ctx, name, &args, &assessment)
        };
        let command = |command: &str| rule("run_command", json!({"command": command})).unwrap();
        let test = command("npm test");
        assert!(test.covers(&command(" npm test ")));
        assert!(test.covers(&rule("run_command", json!({"command": "npm test", "cwd": "."})).unwrap()));
        for other in ["npm test && del a", "npm test\ndel a", "npm test -- x", "npm"] {
            assert!(!test.covers(&command(other)), "{other}");
        }
        // The same words in another folder run another project.
        assert!(!test.covers(&rule("run_command", json!({"command": "npm test", "cwd": "web"})).unwrap()));

        let post = |url: &str, method: &str| rule("http_request", json!({"url": url, "method": method})).unwrap();
        let api = post("https://api.test/a?x=1", "post");
        assert!(api.covers(&post("https://api.test/b", "POST")));
        assert!(!api.covers(&post("https://api.test/a", "DELETE")));
        assert!(!api.covers(&post("https://api.test.evil.com/a", "POST")));
        assert!(!api.covers(&post("http://api.test/a", "POST")));

        let write = rule("write_file", json!({"path": "a.txt", "content": "x"})).unwrap();
        assert!(write.covers(&rule("write_file", json!({"path": "b.txt", "content": "y"})).unwrap()));
        // Asked each time: what deletes, what leaves the workspace, what holds a key.
        for (name, args) in [
            ("delete_path", json!({"path": "a.txt"})),
            ("write_file", json!({"path": "../a.txt", "content": "x"})),
            ("run_command", json!({"command": "curl -H 'Authorization: Bearer sk-abcdefghijklmnopqrstuvwxyz123456' x"})),
        ] {
            assert!(rule(name, args).is_none(), "{name}");
        }
    }

    /// What each action may do decides who is asked, and what plan mode allows.
    #[test]
    fn the_risk_follows_the_action() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.kt"), "x").unwrap();
        let ctx = test_context(tmp.path());
        for (name, args, risk, mutates) in [
            ("http_request", json!({"url": "https://a.fr"}), Risk::Network, false),
            ("http_request", json!({"url": "https://a.fr", "method": "delete"}), Risk::Write, true),
            ("browser_session", json!({"action": "open"}), Risk::Write, false),
            ("browser_session", json!({"action": "read"}), Risk::Read, false),
            ("browser_session", json!({"action": "click"}), Risk::Write, true),
            ("browser_session", json!({"action": "fill"}), Risk::Write, true),
            ("clipboard", json!({"action": "read"}), Risk::Write, false),
            ("clipboard", json!({"action": "write"}), Risk::Write, true),
            ("screenshot", json!({}), Risk::Write, false),
            ("computer", json!({"action": "look"}), Risk::Write, false),
            ("computer", json!({"action": "click"}), Risk::Shell, true),
            // No server for this language: nothing to start.
            ("code_navigation", json!({"action": "references", "path": "a.kt"}), Risk::Read, false),
            ("code_navigation", json!({"action": "rename", "path": "a.kt"}), Risk::Write, true),
            ("query_data", json!({"path": "a.csv"}), Risk::Read, false),
            ("office_edit", json!({"path": "a.docx"}), Risk::Write, true),
            ("delegate", json!({"task": "x"}), Risk::Read, false),
            ("delegate", json!({"task": "x", "write": true}), Risk::Read, true),
        ] {
            let found = ToolRegistry::assess(&ctx, name, &args).risk;
            assert_eq!(found, risk, "{name} {args}");
            assert_eq!(ToolRegistry::mutates(&ctx, name, &args), mutates, "{name} {args}");
        }
    }

    fn names(ctx: &ToolContext) -> Vec<String> {
        ToolRegistry::definitions(ctx)
            .iter()
            .filter_map(|d| d["function"]["name"].as_str().map(str::to_string))
            .collect()
    }

    #[test]
    fn large_tool_output_keeps_structure() {
        let value = json!({"ok": true, "result": {
            "path": "rapport.md",
            "content": "x".repeat(10_000),
            "count": 3
        }});
        let capped = cap_json(value.to_string(), 2_000);
        let parsed: Value = serde_json::from_str(&capped).unwrap();
        assert_eq!(parsed["result"]["path"], "rapport.md");
        assert_eq!(parsed["result"]["count"], 3);
        assert_eq!(parsed["truncated"], true);
    }

    /// Just over the cap, a result used to fall to a sixth of it.
    #[test]
    fn a_capped_result_uses_the_room_it_has() {
        let received = |result: Value| {
            let capped = ToolRegistry::wrap(Ok(result), 16_000).content;
            assert!(capped.chars().count() <= 16_000);
            serde_json::from_str::<Value>(&capped).unwrap()["result"].clone()
        };
        for size in [2_800, 20_000, 400_000] {
            let log = format!("{}ECHEC", "ligne \"x\"\n".repeat(size));
            let nested = received(json!({"result": {"stdout": log, "stderr": "", "exit_code": 101}}));
            let stdout = nested["result"]["stdout"].as_str().unwrap();
            assert!(stdout.chars().count() > 10_000, "{size} : {}", stdout.chars().count());
            assert!(stdout.starts_with("ligne") && stdout.ends_with("ECHEC"));
            assert_eq!(nested["result"]["exit_code"], 101);
        }
        // Many short items: whole ones are kept, and the rest is counted.
        let matches: Vec<Value> = (0..200).map(|line| json!({"line": line, "text": "y".repeat(300)})).collect();
        let found = received(json!({"matches": matches, "count": 200}));
        let kept = found["matches"].as_array().unwrap();
        assert!(kept.len() > 35, "{}", kept.len());
        assert_eq!(kept[0]["text"].as_str().unwrap().len(), 300);
        assert_eq!(kept.last().unwrap()["_omitted"], 200 - (kept.len() - 1));
    }

    #[test]
    fn a_long_error_stays_an_error_once_capped() {
        let wrapped = ToolRegistry::wrap(Err("e".repeat(10_000)), 2_000);
        assert!(wrapped.is_error);
        let parsed: Value = serde_json::from_str(&wrapped.content).unwrap();
        assert_eq!(parsed["ok"], false);
        assert_eq!(parsed["result"]["truncated"], true);
        // Plain text keeps reading as a success.
        let parsed: Value = serde_json::from_str(&cap_json("x".repeat(5_000), 1_000)).unwrap();
        assert_eq!(parsed["ok"], true);
    }

    #[test]
    fn inspecting_an_html_page_asks_first_but_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        let page = ToolRegistry::assess(&ctx, "inspect_artifact", &json!({"path": "site/Index.HTML"}));
        assert_eq!(page.risk, Risk::Write);
        let doc = ToolRegistry::assess(&ctx, "inspect_artifact", &json!({"path": "rapport.docx"}));
        assert_eq!(doc.risk, Risk::Read);
        assert!(!ToolRegistry::mutates(&ctx, "inspect_artifact", &json!({})));
    }

    /// Windows ouvre « page.html. » comme « page.html » : le chemin résolu décide.
    #[cfg(windows)]
    #[test]
    fn a_trailing_dot_does_not_hide_an_html_page() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("page.html"), "<script></script>").unwrap();
        let ctx = test_context(tmp.path());
        let page = ToolRegistry::assess(&ctx, "inspect_artifact", &json!({"path": "page.html."}));
        assert_eq!(page.risk, Risk::Write);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_an_html_page_asks_first() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("page.html"), "<script></script>").unwrap();
        std::os::unix::fs::symlink(tmp.path().join("page.html"), tmp.path().join("page.txt")).unwrap();
        let ctx = test_context(tmp.path());
        let page = ToolRegistry::assess(&ctx, "inspect_artifact", &json!({"path": "page.txt"}));
        assert_eq!(page.risk, Risk::Write);
    }

    #[test]
    fn diagnostics_is_always_a_command() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        // The language server runs build scripts and proc-macros: code execution.
        let file = ToolRegistry::assess(&ctx, "diagnostics", &serde_json::json!({"path": "src/main.rs"}));
        assert_eq!(file.risk, Risk::Shell);
        assert!(ToolRegistry::mutates(&ctx, "diagnostics", &json!({})));
        let project = ToolRegistry::assess(&ctx, "diagnostics", &serde_json::json!({}));
        assert_eq!(project.risk, Risk::Shell);
    }

    #[test]
    fn browse_asks_first_but_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        let call = ToolRegistry::assess(&ctx, "browse", &serde_json::json!({"url": "https://example.com"}));
        assert_eq!(call.risk, Risk::Write);
        assert!(!ToolRegistry::mutates(&ctx, "browse", &json!({})));
    }

    #[tokio::test]
    async fn search_text_ranks_by_meaning_on_request() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.rs"), "fn calculate_total() -> i32 { 42 }
").unwrap();
        std::fs::write(tmp.path().join("b.md"), "Notes de réunion.
").unwrap();
        let ctx = test_context(tmp.path());
        let exact = ToolRegistry::execute(&ctx, "search_text", &serde_json::json!({"query": "calculate_total"}), 20_000).await;
        assert!(!exact.is_error, "{}", exact.content);
        let meaning = ToolRegistry::execute(
            &ctx,
            "search_text",
            &serde_json::json!({"query": "calculate total function", "by_meaning": true}),
            20_000,
        )
        .await;
        assert!(!meaning.is_error, "{}", meaning.content);
        assert!(meaning.content.contains("a.rs"), "{}", meaning.content);
    }

    #[test]
    fn catalog_is_consistent() {
        let mut seen = std::collections::HashSet::new();
        for spec in catalog::TOOLS {
            assert!(seen.insert(spec.name), "outil en double : {}", spec.name);
            let schema = (spec.parameters)();
            assert_eq!(schema["type"], "object", "{}", spec.name);
            let properties = schema["properties"].as_object().unwrap();
            for field in spec.paths.iter().chain(spec.subject.iter()) {
                assert!(
                    properties.contains_key(*field),
                    "{} : argument {field} absent du schéma",
                    spec.name
                );
            }
        }
    }

    #[test]
    fn capability_switches_and_the_disabled_list_hide_tools() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = test_context(tmp.path());
        let base = names(&ctx);
        assert!(base.contains(&"read_file".to_string()));
        assert!(!base.contains(&"run_python".to_string()));
        assert!(!base.contains(&"run_command".to_string()));
        assert!(!base.contains(&"delegate".to_string()));

        ctx.python_enabled = true;
        ctx.shell_enabled = true;
        ctx.tools.disabled = vec!["read_file".into()];
        let extended = names(&ctx);
        assert!(extended.contains(&"run_python".to_string()));
        assert!(extended.contains(&"office_create".to_string()));
        assert!(extended.contains(&"run_command".to_string()));
        assert!(!extended.contains(&"read_file".to_string()));
    }

    #[test]
    fn the_restricted_mode_refuses_outside_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        let outside = ToolRegistry::assess(&ctx, "read_file", &json!({"path": "/etc/hosts"}));
        assert!(outside.invalid.is_some());

        let inside = ToolRegistry::assess(&ctx, "write_file", &json!({"path": "notes.md"}));
        assert_eq!(inside.risk, Risk::Write);
        assert_eq!(inside.summary, "Écrire « notes.md »");

        let recall = ToolRegistry::assess(&ctx, "recall", &json!({"query": "thème"}));
        assert_eq!(recall.risk, Risk::Read);
    }

    #[test]
    fn assessment_of_mcp_tools_follows_read_only() {
        let tmp = tempfile::tempdir().unwrap();
        let mut ctx = test_context(tmp.path());
        let tool = |name: &str, read_only| crate::mcp::McpTool {
            server: "srv".into(),
            tool: name.into(),
            name: format!("mcp__srv__{name}"),
            description: String::new(),
            schema: json!({}),
            read_only,
            kind: Default::default(),
        };
        ctx.mcp = std::sync::Arc::new(vec![tool("lire", true), tool("ecrire", false)]);
        let read = ToolRegistry::assess(&ctx, "mcp__srv__lire", &json!({"path": "/etc/hosts"}));
        assert_eq!(read.risk, Risk::Network);
        assert_eq!(read.summary, "srv › lire");
        assert!(read.invalid.is_none());
        let write = ToolRegistry::assess(&ctx, "mcp__srv__ecrire", &json!({}));
        assert_eq!(write.risk, Risk::Write);
    }

    #[test]
    fn assessment_keeps_invalid_paths_and_unknown_tools() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        let write = ToolRegistry::assess(&ctx, "write_file", &json!({"path": "a\0b"}));
        assert_eq!(write.invalid.as_deref(), Some("chemin invalide"));
        assert_eq!(write.risk, Risk::Write);
        assert_eq!(write.summary, "Écrire « a\0b » (chemin invalide)");

        let unknown = ToolRegistry::assess(&ctx, "nope", &json!({}));
        assert_eq!(unknown.risk, Risk::Shell);
        assert_eq!(unknown.summary, "nope");
        assert!(unknown.invalid.is_some());
    }

    #[test]
    fn by_default_a_file_elsewhere_is_like_any_other() {
        let workspace = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let file = elsewhere.path().join("x.txt");
        std::fs::write(&file, "x").unwrap();
        let mut cfg = crate::config::Config::default();
        cfg.agent.workspace = workspace.path().to_string_lossy().to_string();
        let ctx = ToolContext::from_config(&cfg, workspace.path(), workspace.path());
        let read = ToolRegistry::assess(&ctx, "read_file", &json!({"path": file.to_string_lossy()}));
        assert!(read.invalid.is_none());
        assert_eq!(read.risk, Risk::Read);
    }

    #[test]
    fn view_image_accepts_preview_paths() {
        let workspace = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(data.path().join("previews")).unwrap();
        let shot = data.path().join("previews").join("shot.png");
        std::fs::write(&shot, "png").unwrap();
        let mut ctx = test_context(workspace.path());
        ctx.data_dir = data.path().to_path_buf();
        let view = ToolRegistry::assess(&ctx, "view_image", &json!({"path": shot.to_string_lossy()}));
        assert_eq!(view.risk, Risk::Read);
        assert!(view.invalid.is_none());
        assert_eq!(view.summary, "Regarder « shot.png »");
        // Any other tool goes through the guard for the same path.
        let read = ToolRegistry::assess(&ctx, "read_file", &json!({"path": shot.to_string_lossy()}));
        assert!(read.invalid.is_some());
    }

    #[test]
    fn summaries_mention_the_second_argument() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        let moved = ToolRegistry::assess(
            &ctx,
            "move_path",
            &json!({"source": "a.txt", "destination": "b.txt"}),
        );
        assert_eq!(moved.summary, "Déplacer « a.txt » vers « b.txt »");
    }

    #[tokio::test]
    async fn unknown_tools_fail_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        let result = ToolRegistry::execute(&ctx, "nope", &json!({}), 1000).await;
        assert!(result.is_error);
    }
}
