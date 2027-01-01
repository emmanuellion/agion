use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::PathBuf;

use crate::config::AllowRule;
use crate::security::PathGuard;

pub mod artifact;
pub mod browser;
pub mod browser_session;
mod catalog;
pub mod computer;
pub mod consent;
pub mod data;
pub mod diagnostics;
pub mod document;
pub mod files;
pub mod hooks;
pub mod image;
pub mod lean;
pub mod mcp_manage;
mod native;
pub mod navigation;
pub mod office;
pub mod outline;
pub mod patch;
pub mod private;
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
    /// What the conversation read, for the requests that go out.
    pub ledger: private::Shared,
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
            ledger: Default::default(),
        }
    }

    /// Best-effort snapshot used by the undo feature. A failed snapshot never
    /// blocks the actual tool operation.
    pub fn backup(&self, paths: &[&std::path::Path], label: &str) {
        crate::peers::touched(&self.session, paths);
        if let Err(error) = crate::backup::snapshot(&self.data_dir, &self.session, paths, label) {
            crate::note!("sauvegarde impossible ({label}) : {error}");
        }
    }

    /// Saves the workspace before a command. What the command changed is noted
    /// when the value given back is dropped: keep it until the command ends.
    pub fn watch(&self, label: &str) -> Option<crate::backup::Watched> {
        if self.data_dir.starts_with(&self.workspace) {
            return None;
        }
        crate::backup::watch(&self.data_dir, &self.session, &self.workspace, label)
            .inspect_err(|error| crate::note!("sauvegarde impossible ({label}) : {error}"))
            .ok()
    }

    pub fn ledger(&self) -> std::sync::MutexGuard<'_, private::Ledger> {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Notes what the messages of a conversation already hold.
    pub fn recall(&self, session: &crate::sessions::Session) {
        let read = private::Ledger::of(self, session);
        *self.ledger() = read;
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
            Requires::Computer => {
                cfg!(windows) && self.computer_enabled && self.vision && self.user
            }
            Requires::Skills => crate::skills::has_long(&self.data_dir, &self.skills),
            Requires::User => self.user,
        }
    }

    fn offers(&self, spec: &ToolSpec) -> bool {
        self.provides(spec.requires)
            && !self.disabled(spec.name)
            && (spec.name != "read_image_text" || screen::reads_text())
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
    /// Why it needs the user, in their words. None for what goes alone.
    pub why: Option<String>,
}

/// What « Toujours autoriser » may cover for a call.
#[derive(Debug, Clone, PartialEq)]
pub struct Rules {
    /// This very call.
    pub exact: AllowRule,
    /// The kinds of commands it is made of: together, they cover it too.
    pub kinds: Vec<AllowRule>,
}

impl Rules {
    /// The one the button gives: the kind when there is only one.
    pub fn offered(&self) -> &AllowRule {
        match self.kinds.as_slice() {
            [kind] => kind,
            _ => &self.exact,
        }
    }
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
        let builtin = catalog::TOOLS
            .iter()
            .filter(|spec| ctx.offers(spec))
            .map(|spec| {
                json!({
                    "type": "function",
                    "function": {
                        "name": spec.name,
                        "description": spec.description,
                        "parameters": (spec.parameters)()
                    }
                })
            });
        let mcp = ctx
            .mcp
            .iter()
            .filter(|tool| !ctx.disabled(&tool.name))
            .map(|tool| {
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
            if let Some(tool) = definitions
                .iter_mut()
                .find(|tool| tool["function"]["name"] == "run_command")
            {
                tool["function"]["parameters"]["properties"]["command"]["description"] = json!(
                    if shell::speaks_bash(ctx.sandbox_enabled) {
                        "Commande pour bash (Git Bash sous Windows). Chemins : C:/dossier. Double la barre des options des programmes Windows : cmd //C, taskkill //F."
                    } else {
                        "Commande pour cmd.exe : enchaîne avec && et non ;. Ni grep, ni head, ni autre outil Unix."
                    }
                );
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
            return assess_mcp(tool, args);
        }
        let Some(spec) = Self::find(name) else {
            return Assessment {
                risk: Risk::Shell,
                summary: name.to_string(),
                invalid: Some(format!("outil inconnu : {name}")),
                why: None,
            };
        };
        let paths = resolve_paths(ctx, spec, args);
        let risk = html_page(spec, args, &paths, call_risk(ctx, spec, args));
        Assessment {
            risk,
            summary: summarize(spec, args, &paths),
            why: why(ctx, spec, args, risk),
            invalid: paths.invalid,
        }
    }

    /// What « Toujours autoriser » may cover for this call: the command, the
    /// site, or the tool. None for what is asked each time: a deletion,
    /// what holds a key.
    pub fn rules(
        ctx: &ToolContext,
        name: &str,
        args: &Value,
        assessment: &Assessment,
    ) -> Option<Rules> {
        if assessment.invalid.is_some()
            || assessment.risk == Risk::Destructive
            || private::has_key(&args.to_string())
        {
            return None;
        }
        let rule = |target: String, folder: String, label: String| AllowRule {
            tool: name.to_string(),
            target,
            folder,
            label,
        };
        let alone = |exact: AllowRule| {
            Some(Rules {
                exact,
                kinds: Vec::new(),
            })
        };
        if ctx.mcp_tool(name).is_some() {
            return alone(rule(
                String::new(),
                String::new(),
                assessment.summary.clone(),
            ));
        }
        let spec = Self::find(name)?;
        let action = args["action"].as_str().unwrap_or_default();
        let site = |url: &str| match url::Url::parse(url) {
            Ok(url) if matches!(url.scheme(), "http" | "https") => {
                url.origin().ascii_serialization()
            }
            _ => "les fichiers locaux".to_string(),
        };
        if name == "run_command" {
            // The whole command, never its beginning: « git push » must not
            // open the way to « git push --force », nor to « && … ».
            let command = args["command"].as_str()?.trim();
            if command.is_empty() || crate::redact::secrets(command) != command {
                return None;
            }
            let folder = command_folder(ctx, args)?.to_string_lossy().to_string();
            // The ellipsis tells a kind from the command of the same name.
            let kind = |(kind, folder): (String, PathBuf)| {
                rule(
                    format!("{kind} …"),
                    folder.to_string_lossy().to_string(),
                    format!("les commandes « {kind} … »"),
                )
            };
            return Some(Rules {
                exact: rule(
                    command.to_string(),
                    folder,
                    format!("la commande « {} »", truncate_chars(command, 80).0),
                ),
                kinds: judged(ctx, args)?
                    .families
                    .unwrap_or_default()
                    .into_iter()
                    .map(kind)
                    .collect(),
            });
        }
        if let Some((path, _)) = apart(ctx, name, args, assessment.risk) {
            let label = format!("« {} » sur {}", spec.title, ctx.guard.pretty(&path));
            // Two files, two questions: the rule would only name one.
            return (action_paths(ctx, name, args).len() == 1).then(|| Rules {
                exact: rule(path.to_string_lossy().to_string(), String::new(), label),
                kinds: Vec::new(),
            });
        }
        let folder = match assessment.risk {
            Risk::Shell => command_folder(ctx, args)?.to_string_lossy().to_string(),
            // What changes files is allowed for this project.
            Risk::Write if !spec.paths.is_empty() => {
                ctx.guard.workspace.to_string_lossy().to_string()
            }
            _ => String::new(),
        };
        let (target, label) = match name {
            "http_request" => {
                let target = format!(
                    "{} {}",
                    str_or(args, "method", "GET").to_uppercase(),
                    site(args["url"].as_str()?)
                );
                (target.clone(), format!("les requêtes {target}"))
            }
            "browse" | "download_file" | "fetch_url" => {
                let target = site(args["url"].as_str()?);
                (target.clone(), format!("« {} » sur {target}", spec.title))
            }
            "browser_session" if action == "open" => {
                let target = site(args["url"].as_str()?);
                (
                    format!("open {target}"),
                    format!("ouvrir {target} dans le navigateur"),
                )
            }
            "browser_session" => {
                let target = site(&browser_session::current_url()?);
                (target.clone(), format!("cliquer et écrire sur {target}"))
            }
            _ if !action.is_empty() => {
                (action.to_string(), format!("« {} : {action} »", spec.title))
            }
            _ => (
                String::new(),
                format!("le tool « {} » ({name})", spec.title),
            ),
        };
        alone(rule(target, folder, label))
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
        "http_request"
            if matches!(
                str_or(args, "method", "GET").to_uppercase().as_str(),
                "GET" | "HEAD"
            ) =>
        {
            Risk::Network
        }
        "browser_session" if browser_session::looks(action) => Risk::Read,
        "run_command" => match judged(ctx, args).map(|verdict| verdict.level) {
            Some(consent::Level::Reads) => Risk::Read,
            Some(consent::Level::Destroys) => Risk::Destructive,
            _ => Risk::Shell,
        },
        // A picture of whatever is open: ask first, as screenshot does.
        "computer" if computer::looks(action) => Risk::Write,
        "code_navigation" if action == "rename" => Risk::Write,
        // Starting a language server runs code of the project (build.rs,
        // proc-macros), as diagnostics does. Once it runs, looking is free.
        "code_navigation" => {
            match opt_str(args, "path").and_then(|path| ctx.guard.resolve(&path).ok()) {
                Some(file) if lsp_to_start(ctx, &file.path) => Risk::Shell,
                _ => Risk::Read,
            }
        }
        _ => spec.risk,
    }
}

fn lsp_to_start(ctx: &ToolContext, path: &std::path::Path) -> bool {
    crate::lsp::is_installed(path) && !crate::lsp::is_running(ctx, path)
}

/// Configured by the user, but its effects are unknown: anything not
/// declared read-only is treated as a write.
fn assess_mcp(tool: &crate::mcp::McpTool, args: &Value) -> Assessment {
    let why = if private::has_key(&args.to_string()) {
        Some("Cet appel contient ce qui ressemble à une clé.".into())
    } else {
        (!tool.read_only).then(|| {
            format!(
                "« {} » n'est pas annoncé comme une simple lecture par son serveur.",
                tool.tool
            )
        })
    };
    Assessment {
        risk: if tool.read_only {
            Risk::Network
        } else {
            Risk::Write
        },
        summary: format!("{} › {}", tool.server, tool.tool),
        invalid: None,
        why,
    }
}

/// The folder a command runs in; None when the guard refuses it.
fn command_folder(ctx: &ToolContext, args: &Value) -> Option<PathBuf> {
    ctx.guard
        .resolve(&str_or(args, "cwd", "."))
        .ok()
        .map(|cwd| cwd.path)
}

fn judged(ctx: &ToolContext, args: &Value) -> Option<consent::Verdict> {
    Some(consent::judge(
        ctx,
        args["command"].as_str()?,
        &command_folder(ctx, args)?,
    ))
}

/// The file among those a call names that a rule for the whole project does
/// not cover, and why.
fn apart(ctx: &ToolContext, name: &str, args: &Value, risk: Risk) -> Option<(PathBuf, String)> {
    action_paths(ctx, name, args).into_iter().find_map(|path| {
        let inside = path.strip_prefix(&ctx.guard.workspace).ok();
        let why = if private::holds_keys(&path) {
            private::reason(&ctx.guard.pretty(&path))
        } else if !risk.mutates() {
            return None;
        } else if inside.is_none() {
            "Ce fichier est en dehors du projet.".to_string()
        } else if inside
            .is_some_and(|path| path.components().any(|part| part.as_os_str() == ".git"))
        {
            "Git peut exécuter ce qui est écrit dans ce dossier.".to_string()
        } else {
            return None;
        };
        Some((path, why))
    })
}

/// Why a call needs the user in the default mode. None for what goes alone.
fn why(ctx: &ToolContext, spec: &ToolSpec, args: &Value, risk: Risk) -> Option<String> {
    if spec.name == "run_command" {
        return match judged(ctx, args) {
            Some(verdict) => verdict.why,
            None => Some("Agion n'a pas pu lire cette commande.".into()),
        };
    }
    if matches!(
        spec.name,
        "web_search"
            | "fetch_url"
            | "http_request"
            | "browse"
            | "download_file"
            | "browser_session"
    ) {
        if let Some(why) = private::leaves(ctx, args) {
            return Some(why);
        }
    }
    if let Some((_, why)) = apart(ctx, spec.name, args, risk) {
        return Some(why);
    }
    let why = match (spec.name, risk) {
        (_, Risk::Read | Risk::Network) => return None,
        (_, Risk::Destructive) => "Elle supprime des fichiers.",
        ("run_python" | "speed_up", _) if ctx.sandbox_enabled && crate::sandbox::available() => {
            "Ce script peut modifier les fichiers du projet."
        }
        ("run_python" | "speed_up", _) => {
            "Ce script peut lire et modifier tes fichiers, sans bac à sable pour le retenir."
        }
        ("diagnostics" | "code_navigation" | "inspect_artifact", _) => {
            "Cela exécute du code du projet."
        }
        (
            "write_file" | "edit_file" | "apply_patch" | "make_dir" | "move_path" | "office_create"
            | "office_edit",
            _,
        ) => "Elle modifie le projet. Tu pourras revenir en arrière.",
        ("browse" | "browser_session", _) => {
            "Cette page s'ouvre et agit dans un navigateur, sur ton ordinateur."
        }
        ("http_request", _) => "Cette requête peut modifier des données sur ce site.",
        ("computer" | "screenshot", _) => "L'agent voit tout ce qui est ouvert à l'écran.",
        _ => "Cette action change quelque chose sur ton ordinateur.",
    };
    Some(why.into())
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
    Some(
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string(),
    )
}

/// inspect_artifact runs an HTML page's scripts in Chrome: it asks first, like browse.
/// The files a call names, for the hooks and the instructions of a folder.
pub fn action_paths(ctx: &ToolContext, name: &str, args: &Value) -> Vec<PathBuf> {
    let fields = ToolRegistry::find(name)
        .map_or(&[][..], |spec| spec.paths)
        .iter()
        .filter(|field| **field != "cwd");
    let mut raw: Vec<String> = fields
        .filter_map(|field| args[*field].as_str().map(str::to_string))
        .collect();
    if name == "apply_patch" {
        let lines = args["patch"].as_str().unwrap_or_default().lines();
        let named = lines.filter_map(|line| {
            line.strip_prefix("+++ ")
                .or_else(|| line.strip_prefix("--- "))
                .or_else(|| {
                    line.strip_prefix("*** ")
                        .and_then(|line| line.split_once(": "))
                        .map(|(_, path)| path)
                })
        });
        let named = named
            .map(|path| path.split('\t').next().unwrap_or(path).trim())
            .filter(|path| *path != "/dev/null");
        raw.extend(named.map(|path| {
            path.strip_prefix("a/")
                .or_else(|| path.strip_prefix("b/"))
                .unwrap_or(path)
                .to_string()
        }));
        raw.dedup();
    }
    raw.iter()
        .filter_map(|path| ctx.guard.resolve(path).ok())
        .map(|resolved| resolved.path)
        .collect()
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
    let ok = parsed
        .as_ref()
        .and_then(|value| value.get("ok"))
        .cloned()
        .unwrap_or(Value::Bool(true));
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
        Value::Array(items) => items
            .iter()
            .map(longest_list)
            .max()
            .unwrap_or(0)
            .max(items.len()),
        Value::Object(map) => map.values().map(longest_list).max().unwrap_or(0),
        _ => 0,
    }
}

/// A copy with texts of `chars` characters and lists of `items` items at most.
fn cut(value: &Value, chars: usize, items: usize) -> Value {
    match value {
        Value::String(text) => json!(crate::context::cut_middle(text, chars)),
        Value::Array(list) => {
            let mut kept: Vec<Value> = list
                .iter()
                .take(items)
                .map(|item| cut(item, chars, items))
                .collect();
            if list.len() > items {
                kept.push(json!({"_omitted": list.len() - items}));
            }
            Value::Array(kept)
        }
        Value::Object(map) => map
            .iter()
            .map(|(key, item)| (key.clone(), cut(item, chars, items)))
            .collect(),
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
        ledger: Default::default(),
    }
}

#[cfg(test)]
mod tests;
