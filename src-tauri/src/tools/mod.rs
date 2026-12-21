use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;

use crate::security::PathGuard;

pub mod artifact;
pub mod browser;
mod catalog;
pub mod diagnostics;
pub mod document;
pub mod files;
pub mod git;
pub mod image;
pub mod office;
pub mod outline;
pub mod patch;
pub mod project;
pub mod python;
pub mod schema;
pub mod shell;
pub mod test_runner;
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
    pub sandbox_enabled: bool,
    pub subagents: bool,
    /// The model reads images (view_image).
    pub vision: bool,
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
        let guard = PathGuard::new(&workspace, cfg.agent.allow_outside_workspace).allow_paths(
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
            sandbox_enabled: cfg.agent.sandbox_enabled,
            subagents: cfg.agent.subagents_enabled,
            vision: cfg.vision(),
            mcp: Default::default(),
        }
    }

    /// Best-effort snapshot used by the undo feature. A failed snapshot never
    /// blocks the actual tool operation.
    pub fn backup(&self, paths: &[&std::path::Path], label: &str) {
        if let Err(error) = crate::backup::snapshot(&self.data_dir, paths, label) {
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
    pub outside: bool,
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
        builtin.chain(mcp).collect()
    }

    /// Changes something: refused in plan mode and by sub-agents.
    pub fn mutates(ctx: &ToolContext, name: &str) -> bool {
        match ctx.mcp_tool(name) {
            Some(tool) => !tool.read_only,
            // browse asks first (Write risk) but changes nothing: plan mode may use it.
            None if name == "browse" => false,
            None => Self::find(name).is_some_and(|spec| spec.risk.mutates()),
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
                outside: false,
                invalid: Some(format!("outil inconnu : {name}")),
            };
        };
        let paths = resolve_paths(ctx, spec, args);
        Assessment {
            risk: html_page(spec, args, &paths, escalate(spec.risk, &paths)),
            summary: summarize(spec, args, &paths),
            outside: paths.outside,
            invalid: paths.invalid,
        }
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

/// Configured by the user, but its effects are unknown: anything not
/// declared read-only is treated as a write.
fn assess_mcp(tool: &crate::mcp::McpTool) -> Assessment {
    Assessment {
        risk: if tool.read_only { Risk::Network } else { Risk::Write },
        summary: format!("{} › {}", tool.server, tool.tool),
        outside: false,
        invalid: None,
    }
}

/// Path arguments of a call, as the guard sees them.
struct ResolvedPaths {
    /// Field and path shown to the user.
    pretty: Vec<(&'static str, String)>,
    outside: bool,
    /// First refusal of the guard.
    invalid: Option<String>,
}

fn resolve_paths(ctx: &ToolContext, spec: &ToolSpec, args: &Value) -> ResolvedPaths {
    let mut paths = ResolvedPaths {
        pretty: Vec::new(),
        outside: false,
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
            Ok(resolved) => {
                paths.outside |= resolved.outside;
                paths.pretty.push((field, ctx.guard.pretty(&resolved.path)));
            }
            Err(error) => {
                paths.outside |= error.contains("hors de l'espace de travail");
                paths.invalid.get_or_insert(error);
            }
        }
    }
    paths
}

/// File name of a capture view_image may read outside the workspace.
fn preview_name(ctx: &ToolContext, name: &str, raw: &str) -> Option<String> {
    if name != "view_image" {
        return None;
    }
    let path = image::preview_path(ctx, raw)?;
    Some(path.file_name().unwrap_or_default().to_string_lossy().to_string())
}

/// A read outside the workspace is shown and gated like a sensitive action.
fn escalate(risk: Risk, paths: &ResolvedPaths) -> Risk {
    if (paths.outside || paths.invalid.is_some()) && risk == Risk::Read {
        return Risk::Destructive;
    }
    risk
}

/// inspect_artifact runs an HTML page's scripts in Chrome: it asks first, like browse.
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
    // Keep the shape of the result (path, counts, errors...) and shrink the
    // largest fields instead of replacing everything with an opaque preview.
    if let Some(mut value) = parsed {
        if let Some(result) = value.get_mut("result") {
            *result = shrink_value(result.clone(), max_chars.saturating_sub(300));
            let shaped = json!({
                "ok": ok,
                "result": result,
                "truncated": true,
                "note": "Sortie trop volumineuse : champs volumineux tronqués. Utilise offset/limit, max_results ou un chemin plus précis."
            })
            .to_string();
            if shaped.chars().count() <= max_chars {
                return shaped;
            }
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

fn shrink_value(value: Value, max_chars: usize) -> Value {
    match value {
        Value::String(text) => {
            let limit = (max_chars / 3).clamp(200, 3000);
            if text.chars().count() > limit {
                let head_len = limit * 2 / 3;
                let tail_len = limit / 3;
                let head: String = text.chars().take(head_len).collect();
                let tail: String = text
                    .chars()
                    .skip(text.chars().count().saturating_sub(tail_len))
                    .collect();
                Value::String(format!("{head}\n… [tronqué] …\n{tail}"))
            } else {
                Value::String(text)
            }
        }
        Value::Array(items) => {
            let mut result: Vec<Value> = items
                .iter()
                .take(20)
                .cloned()
                .map(|item| shrink_value(item, max_chars / 2))
                .collect();
            if items.len() > 20 {
                result.push(json!({"_omitted": items.len() - 20}));
            }
            Value::Array(result)
        }
        Value::Object(map) => {
            let mut result = serde_json::Map::new();
            for (key, item) in map {
                result.insert(key, shrink_value(item, max_chars / 2));
            }
            Value::Object(result)
        }
        other => other,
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
        sandbox_enabled: false,
        subagents: false,
        vision: false,
        mcp: Default::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!ToolRegistry::mutates(&ctx, "inspect_artifact"));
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
        assert!(ToolRegistry::mutates(&ctx, "diagnostics"));
        let project = ToolRegistry::assess(&ctx, "diagnostics", &serde_json::json!({}));
        assert_eq!(project.risk, Risk::Shell);
    }

    #[test]
    fn browse_asks_first_but_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        let call = ToolRegistry::assess(&ctx, "browse", &serde_json::json!({"url": "https://example.com"}));
        assert_eq!(call.risk, Risk::Write);
        assert!(!ToolRegistry::mutates(&ctx, "browse"));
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
    fn assessment_escalates_outside_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let ctx = test_context(tmp.path());
        let outside = ToolRegistry::assess(&ctx, "read_file", &json!({"path": "/etc/hosts"}));
        assert!(outside.outside);
        assert!(outside.invalid.is_some());
        assert_eq!(outside.risk, Risk::Destructive);

        let inside = ToolRegistry::assess(&ctx, "write_file", &json!({"path": "notes.md"}));
        assert!(!inside.outside);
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
        assert!(!read.outside);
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
        assert!(!write.outside);
        assert_eq!(write.summary, "Écrire « a\0b » (chemin invalide)");
        // An invalid path on a read is gated like an outside read.
        let read = ToolRegistry::assess(&ctx, "read_file", &json!({"path": "a\0b"}));
        assert_eq!(read.risk, Risk::Destructive);

        let unknown = ToolRegistry::assess(&ctx, "nope", &json!({}));
        assert_eq!(unknown.risk, Risk::Shell);
        assert_eq!(unknown.summary, "nope");
        assert!(unknown.invalid.is_some());
    }

    #[test]
    fn allowed_outside_read_still_escalates() {
        let workspace = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let file = elsewhere.path().join("x.txt");
        std::fs::write(&file, "x").unwrap();
        let mut ctx = test_context(workspace.path());
        ctx.guard = PathGuard::new(workspace.path(), true);
        let read = ToolRegistry::assess(&ctx, "read_file", &json!({"path": file.to_string_lossy()}));
        assert!(read.outside);
        assert!(read.invalid.is_none());
        assert_eq!(read.risk, Risk::Destructive);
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
        assert!(!view.outside);
        assert!(view.invalid.is_none());
        assert_eq!(view.summary, "Regarder « shot.png »");
        // Any other tool goes through the guard for the same path.
        let read = ToolRegistry::assess(&ctx, "read_file", &json!({"path": shot.to_string_lossy()}));
        assert_eq!(read.risk, Risk::Destructive);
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
