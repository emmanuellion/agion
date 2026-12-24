//! Conversations held by Claude Code: the program the user installed and signed
//! in to, run as it is, in place of Agion's own loop. Agion never sees the
//! account. It shows what Claude Code does, answers its requests for approval
//! with the user's rules, and saves each file before it changes.
//!
//! The exchange is JSON lines on the standard streams, the one the Claude Agent
//! SDK uses (`--input-format stream-json`).

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use futures_util::stream::{FuturesUnordered, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Command;

use super::{ask, finish, models, tell_hook, parse_tool_args, should_ask, AgentError, AgentHost, Done, Mode, Run, DELEGATE};
use crate::commands::ApiProbe;
use crate::config::{ApprovalMode, Config, Hook, HookWhen};
use crate::events::AgentEvent;
use crate::llm::{ChatClient, LlmError};
use crate::sessions::{ClaudeSession, Message, Session, ToolCall, Usage};
use crate::tools::hooks::{self, AtEnd, Failure};
use crate::tools::{ApprovalRequest, Assessment, Risk, ToolContext, ToolRegistry, ToolResult};

/// Text of another model's conversation handed to Claude Code, at most.
const MAX_HANDOVER: usize = 100_000;
/// Agion's sub-agents, as a tool server it holds itself on the same exchange.
const SERVER: &str = "agion";
const DELEGATE_THERE: &str = "mcp__agion__delegate";
/// Names of the user's hooks on this exchange.
const ON_EDIT: &str = "edit";
const ON_END: &str = "end";
const ON_ACT: &str = "act";
/// Its own ways to start agents: on its account's models, whatever the user
/// allows. A workflow would also be cut at the end of the answer.
const OWN_AGENTS: [&str; 3] = ["Agent", "Task", "Workflow"];
/// Silence after a result that was not for the user's message: it was lost.
const LOST: Duration = Duration::from_secs(60);

fn failed(message: impl Into<String>) -> AgentError {
    AgentError::Llm(LlmError::ClaudeCode(message.into()))
}

/// The usage of the account is used up: the same request works later. A spending
/// limit does not lift by itself.
fn is_limit(text: &str) -> bool {
    let text = text.to_lowercase();
    text.contains("limit") && ["hit your", "usage limit", "limit reached"].iter().any(|sign| text.contains(sign)) && !text.contains("spend")
}

/// The program, where its installers put it: an application started from the
/// desktop does not always get the PATH of the terminal.
fn program() -> Option<PathBuf> {
    let found = crate::mcp::resolve_program("claude");
    if found.is_file() {
        return Some(found);
    }
    let name = if cfg!(windows) { "claude.exe" } else { "claude" };
    let home = dirs::home_dir()?;
    let mut folders = vec![home.join(".local/bin"), home.join(".claude/local")];
    if cfg!(unix) {
        folders.extend(std::env::var_os("PATH").iter().flat_map(std::env::split_paths));
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    folders.into_iter().map(|folder| folder.join(name)).find(|path| path.is_file())
}

fn command(program: &Path, args: &[String]) -> Command {
    let mut command = Command::new(program);
    // Its own key and sign-in stay as the user set them: only Agion's key is not for it.
    command.args(args).env_remove("AGION_API_KEY").kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    #[cfg(unix)]
    command.process_group(0);
    command
}

#[derive(Debug, Serialize)]
pub struct Status {
    pub signed_in: bool,
    /// What pays for it, in words: a plan or a key.
    pub account: String,
}

/// Whether Claude Code is on this computer, and signed in. None: not installed.
pub async fn status() -> Result<Option<Status>, String> {
    let Some(program) = program() else { return Ok(None) };
    let command = command(&program, &["auth", "status"].map(String::from));
    let output = crate::sandbox::output_within(command, Duration::from_secs(15))
        .await
        .map_err(|error| format!("Claude Code ne démarre pas : {error}"))?;
    let value: Value = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Claude Code n'a pas dit s'il est connecté. Mets-le à jour, puis réessaie.".to_string())?;
    Ok(Some(read_status(&value)))
}

/// Keeps nothing of the account but its kind: no name, no address.
fn read_status(value: &Value) -> Status {
    let plan = value["subscriptionType"].as_str().unwrap_or_default();
    let mut letters = plan.chars();
    let plan = letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>());
    Status {
        signed_in: value["loggedIn"] == true,
        account: match (value["authMethod"].as_str(), plan) {
            (Some("claude.ai"), Some(plan)) => format!("abonnement {plan}"),
            (Some("claude.ai"), None) => "compte Claude".into(),
            _ => "clé d'API".into(),
        },
    }
}

fn stream_args() -> Vec<String> {
    ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"].map(String::from).to_vec()
}

async fn send(input: &mut (impl AsyncWrite + Unpin), value: Value) -> std::io::Result<()> {
    input.write_all(format!("{value}\n").as_bytes()).await?;
    input.flush().await
}

/// The models of the account. Asks the program, not a model: nothing is spent.
pub async fn models() -> Result<ApiProbe, String> {
    let program = program().ok_or("Claude Code n'est pas installé sur cet ordinateur.")?;
    let started = Instant::now();
    let mut args = stream_args();
    // Without the user's hooks and servers, which a question should not start.
    args.extend(["--safe-mode", "--no-session-persistence"].map(String::from));
    let answer = async {
        let mut child = command(&program, &args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        let _tree = crate::sandbox::Unfinished::of(&child);
        let (mut input, output) = (child.stdin.take().expect("piped"), child.stdout.take().expect("piped"));
        send(&mut input, hello(false, &[], false)).await?;
        let mut lines = BufReader::new(output).lines();
        while let Some(line) = lines.next_line().await? {
            let value: Value = serde_json::from_str(&line).unwrap_or_default();
            if value["type"] == "control_response" {
                return Ok(value);
            }
        }
        Err(std::io::Error::other("aucune réponse"))
    };
    let value = tokio::time::timeout(Duration::from_secs(30), answer)
        .await
        .map_err(|_| "Claude Code ne répond pas.".to_string())?
        .map_err(|error: std::io::Error| format!("Claude Code ne démarre pas : {error}"))?;
    let list = &value["response"]["response"]["models"];
    let models = read_models(list);
    if models.is_empty() {
        return Err("Claude Code n'a donné aucun model. Vérifie qu'il est connecté.".into());
    }
    Ok(ApiProbe { models, efforts: read_efforts(list), latency_ms: started.elapsed().as_millis() as u64, ..Default::default() })
}

/// A model that has not answered such a question by then will not.
const APART: Duration = Duration::from_secs(300);

/// One question to a model of the account, answered from this text alone:
/// without tools, the user's settings, or a conversation kept there.
pub async fn ask_apart(model: &str, rules: &str, text: &str, cancel: &AtomicBool) -> Result<String, LlmError> {
    let broken = |error: std::io::Error| LlmError::ClaudeCode(format!("il ne répond pas : {error}"));
    let program = program().ok_or_else(|| LlmError::ClaudeCode("le programme n'est pas installé sur cet ordinateur.".into()))?;
    let answer = async {
        let mut child = command(&program, &apart_args(model, rules))
            // No project there: it would read its files for context.
            .current_dir(std::env::temp_dir())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(broken)?;
        let _tree = crate::sandbox::Unfinished::of(&child);
        let mut input = child.stdin.take().expect("piped");
        // A program that closes its input early says why in its output.
        let _ = input.write_all(text.as_bytes()).await;
        drop(input);
        let output = child.wait_with_output().await.map_err(broken)?;
        read_apart(&output.stdout, &output.stderr)
    };
    tokio::select! {
        answer = tokio::time::timeout(APART, answer) => {
            answer.unwrap_or_else(|_| Err(LlmError::ClaudeCode("il ne répond pas.".into())))
        }
        _ = crate::llm::cancelled(cancel) => Err(LlmError::Cancelled),
    }
}

fn apart_args(model: &str, rules: &str) -> Vec<String> {
    [
        "-p", "--output-format", "json", "--safe-mode", "--no-session-persistence", "--tools", "",
        "--model", model, "--effort", "low", "--system-prompt", rules,
    ]
    .map(String::from)
    .to_vec()
}

fn read_apart(output: &[u8], errors: &[u8]) -> Result<String, LlmError> {
    let Ok(value) = serde_json::from_slice::<Value>(output) else {
        let why = crate::sandbox::decode_output(if errors.is_empty() { output } else { errors });
        return Err(LlmError::ClaudeCode(crate::redact::excerpt(why.trim(), 500)));
    };
    let text = value["result"].as_str().unwrap_or_default().trim();
    match (value["is_error"] == true, text) {
        (true, "") => Err(LlmError::ClaudeCode("il a échoué sans dire pourquoi.".into())),
        (true, why) => Err(LlmError::ClaudeCode(why.into())),
        (false, "") => Err(LlmError::Parse("réponse vide".into())),
        (false, text) => Ok(text.into()),
    }
}

fn hello(serves: bool, hooks: &[Hook], reviewed: bool) -> Value {
    let servers: &[&str] = if serves { &[SERVER] } else { &[] };
    let mut request = json!({"subtype": "initialize", "sdkMcpServers": servers});
    // It calls Agion back then, which runs them as for its own loop. In seconds, past those of a hook.
    if hooks.iter().any(|hook| hook.when == HookWhen::Edit) {
        request["hooks"]["PostToolUse"] = json!([{"matcher": "Write|Edit|NotebookEdit", "hookCallbackIds": [ON_EDIT], "timeout": 1200}]);
    }
    if reviewed || hooks.iter().any(|hook| hook.when == HookWhen::End) {
        request["hooks"]["Stop"] = json!([{"hookCallbackIds": [ON_END], "timeout": 6000}]);
    }
    if hooks.iter().any(|hook| hook.when == HookWhen::Before) {
        request["hooks"]["PreToolUse"] = json!([{"hookCallbackIds": [ON_ACT], "timeout": 1200}]);
    }
    json!({"type": "control_request", "request_id": "agion", "request": request})
}

/// Names to call the models by, that of the account's default first.
fn read_models(list: &Value) -> Vec<String> {
    let list = list.as_array().map(Vec::as_slice).unwrap_or_default();
    let default = list.iter().find(|model| model["value"] == "default").map(|model| &model["resolvedModel"]);
    let mut named: Vec<&Value> = list.iter().filter(|model| model["value"] != "default").collect();
    named.sort_by_key(|model| Some(&model["resolvedModel"]) != default);
    named.iter().filter_map(|model| model["value"].as_str().map(str::to_string)).collect()
}

/// Levels of effort of each model; none for one that does not take any.
fn read_efforts(list: &Value) -> std::collections::HashMap<String, Vec<String>> {
    let levels = |model: &Value| {
        let levels = model["supportedEffortLevels"].as_array().filter(|_| model["supportsEffort"] == true);
        crate::commands::known_efforts(levels.map_or(&[], Vec::as_slice))
    };
    let list = list.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|model| Some((model["value"].as_str()?.to_string(), levels(model)))).collect()
}

/// A tool of Claude Code as Agion names its own: same rules, same line in the
/// conversation, same card under the answer.
fn translated(name: &str, input: &Value) -> (String, Value) {
    let (tool, renamed): (&str, &[(&str, &str)]) = match name {
        "Write" => ("write_file", &[("file_path", "path")]),
        "Edit" => ("edit_file", &[("file_path", "path")]),
        "NotebookEdit" => ("edit_file", &[("notebook_path", "path")]),
        "Read" => ("read_file", &[("file_path", "path")]),
        "Glob" => ("find_files", &[]),
        "Grep" => ("search_text", &[("pattern", "query")]),
        "Bash" | "PowerShell" => ("run_command", &[]),
        "WebSearch" => ("web_search", &[]),
        "WebFetch" => ("fetch_url", &[]),
        DELEGATE_THERE => (DELEGATE, &[]),
        _ => return (name.to_string(), input.clone()),
    };
    let mut args = input.clone();
    if let Some(fields) = args.as_object_mut() {
        for (from, to) in renamed {
            if let Some(value) = fields.remove(*from) {
                fields.insert((*to).into(), value);
            }
        }
    }
    (tool.into(), args)
}

fn assess(tools: &ToolContext, name: &str, args: &Value) -> Assessment {
    if ToolRegistry::find(name).is_some() {
        return ToolRegistry::assess(tools, name, args);
    }
    // One Agion does not know: its description, when it gives one.
    let about = args["description"].as_str().map(|text| format!("{name} : {text}"));
    let risk = if name.starts_with("mcp__") { Risk::Network } else { Risk::Read };
    Assessment { risk, summary: about.unwrap_or_else(|| name.into()), invalid: None }
}

/// The result of a call, with the fields the interface reads from Agion's tools.
fn result_of(tools: &ToolContext, name: &str, args: &Value, block: &Value, details: &Value) -> ToolResult {
    let text = match &block["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .map(|part| part["text"].as_str().unwrap_or("[image]"))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    };
    let path = || {
        let path = args["path"].as_str().unwrap_or_default();
        tools.guard.pretty(Path::new(path))
    };
    let outcome = if block["is_error"] == true {
        Err(text)
    } else {
        Ok(match name {
            "write_file" => json!({"path": path(), "created": details["type"] == "create"}),
            "edit_file" => json!({"path": path(), "created": false}),
            "run_command" => json!({"command": args["command"], "output": text}),
            DELEGATE => serde_json::from_str(&text).unwrap_or_else(|_| json!({"answer": text})),
            _ => json!({"text": text}),
        })
    };
    ToolRegistry::wrap(outcome, tools.output_cap)
}

/// What a conversation has that Claude Code has not read, then the request.
fn request_text(session: &Session, resumed: bool, instructions: &str, data_dir: &Path, ids: &[String]) -> String {
    let seen = session.claude.as_ref().filter(|_| resumed).map_or(0, |claude| claude.seen);
    let new = session.messages.get(seen..).unwrap_or_default();
    let Some(end) = new.iter().rposition(|message| message.role == "user") else {
        // An answer to write again, or a work that broke off.
        return "Reprends ma dernière demande : continue ce qui n'est pas fini, ou réponds de nouveau si tout était fait. Ne refais pas une action déjà faite.".into();
    };
    // Several in a row are all to answer: they were written while it worked, or
    // the first ones got nothing.
    let last = new[..end].iter().rposition(|message| message.role != "user").map_or(0, |at| at + 1);
    let mut before = String::new();
    let summary = session.compacted_summary.as_deref().filter(|_| session.summary_through > seen);
    if let Some(summary) = summary {
        before = format!("Résumé du début : {summary}\n\n");
    }
    let skipped = summary.map_or(0, |_| session.summary_through.saturating_sub(seen)).min(last);
    for message in &new[skipped..last] {
        let summary = message.meta.as_ref().and_then(|meta| meta["summary"].as_str());
        let line = match (message.role.as_str(), message.content.as_deref().unwrap_or_default(), summary) {
            ("user", text, _) => format!(
                "Utilisateur : {}",
                crate::skills::expand_command(data_dir, ids, text).unwrap_or_else(|| text.to_string())
            ),
            ("assistant", text, _) if !text.is_empty() => format!("Assistant : {text}"),
            ("tool", _, Some(summary)) => format!("(action faite : {summary})"),
            _ => continue,
        };
        before += &line;
        before += "\n\n";
    }
    let length = before.chars().count();
    let before: String = before.chars().skip(length.saturating_sub(MAX_HANDOVER)).collect();

    let mut text = new[last..=end].iter().map(|message| said(message, data_dir, ids)).collect::<Vec<_>>().join("\n\n");
    if !before.is_empty() {
        text = format!("# Conversation jusqu'ici\n{before}\n# Ma demande\n{text}");
    }
    if !resumed && !instructions.is_empty() {
        text = format!("# Mes consignes pour cette conversation\n{instructions}\n\n{text}");
    }
    if let Some(goal) = super::goal::current(session) {
        text = format!("{}\n\n{text}", super::goal::rule(goal));
    }
    text
}

/// A message of the user, with the files joined to it. A `/skill` command is
/// replaced by what it asks the agent to do.
fn said(message: &Message, data_dir: &Path, ids: &[String]) -> String {
    let mut text = message.content.clone().unwrap_or_default();
    if message.role == "user" {
        if let Some(expanded) = crate::skills::expand_command(data_dir, ids, &text) {
            text = expanded;
        }
    }
    let attachments = message.attachments();
    if !attachments.is_empty() {
        text.push_str(&crate::attachments::prompt_lines(&attachments));
    }
    text
}

/// It gives `id` back when it reads the message.
fn user_line(id: &str, text: &str) -> Value {
    json!({"type": "user", "uuid": id, "message": {"role": "user", "content": [{"type": "text", "text": text}]}, "parent_tool_use_id": null})
}

/// Rights of one run, as options of the program.
fn run_args(cfg: &Config, resume: Option<&str>, crew: Option<&Crew>) -> Vec<String> {
    let mut args = stream_args();
    let mut add = |option: &str, value: String| args.push(format!("{option}={value}"));
    add("--permission-prompt-tool", "stdio".into());
    add("--permission-mode", if cfg.agent.plan_mode { "plan" } else { "default" }.into());
    // Agion decides: what the user already allowed in Claude Code comes to it too,
    // else a file would change without its copy.
    let mut asked = vec!["Write", "Edit", "NotebookEdit", "Bash", "PowerShell"];
    if cfg.agent.approval_mode == ApprovalMode::AlwaysAsk {
        asked.extend(["Read", "Glob", "Grep", "WebSearch", "WebFetch"]);
    }
    // Past that length it keeps the output in a file and reads only its start:
    // the user's setting, within what it takes.
    let output = cfg.agent.max_tool_output_chars.clamp(4_000, 128_000);
    add("--settings", json!({"permissions": {"ask": asked}, "bashOutputMaxChars": output}).to_string());
    // Those two need an interface Agion does not give: it asks in its answer instead.
    let mut refused = vec!["AskUserQuestion", "ExitPlanMode"];
    refused.extend(OWN_AGENTS);
    let off = [
        (cfg.agent.shell_enabled, ["Bash", "PowerShell"].as_slice()),
        (cfg.tools.search_enabled, &["WebSearch"]),
        (cfg.tools.fetch_enabled, &["WebFetch"]),
    ];
    refused.extend(off.iter().filter(|(on, _)| !on).flat_map(|(_, tools)| *tools));
    add("--disallowedTools", refused.join(","));
    if let Some(profile) = cfg.model.active() {
        add("--model", profile.model.clone());
    }
    let effort = match cfg.agent.reasoning_effort.as_str() {
        // It has no level under that one.
        "none" | "minimal" => "low",
        effort => effort,
    };
    add("--effort", effort.into());
    if cfg.agent.context_limit != 0 {
        add("--autocompact", cfg.agent.context_limit.to_string());
    }
    for folder in &cfg.agent.extra_allowed_paths {
        add("--add-dir", folder.clone());
    }
    if let Some(id) = resume {
        add("--resume", id.into());
    }
    let mut told = "Cette conversation s'affiche dans Agion. À la fin de ta réponse, ce qui tourne encore en arrière-plan est arrêté : attends la fin de ce que tu lances, et ne promets pas de revenir plus tard. ".to_string();
    told += super::prompt::SHOW_MEDIA;
    if cfg.run_chat {
        told += super::prompt::CHAT;
    } else if !cfg.agent.restrict_to_workspace {
        told += "Le dossier de travail est seulement ton point de départ : tu peux lire et modifier des fichiers ailleurs sur l'ordinateur, même si cela t'a été refusé plus tôt. ";
    }
    if let Some(crew) = crew {
        add("--mcp-config", json!({"mcpServers": {SERVER: {"type": "sdk", "name": SERVER}}}).to_string());
        let names: Vec<&str> = crew.run.models.iter().map(|choice| choice.key.as_str()).collect();
        told += &format!(
            "Sous-agents : l'utilisateur n'autorise que ces modèles : {}. Passe toujours par l'outil {DELEGATE_THERE}, un appel par mission, plusieurs dans la même réponse pour qu'ils travaillent en même temps, avec write: true aussi : donne alors à chacun ses propres fichiers. Ne lance aucun autre agent ni modèle, même par une commande.",
            names.join(", ")
        );
    } else {
        told += "L'utilisateur n'autorise aucun sous-agent : travaille seul, sans lancer d'agent ni de modèle, même par une commande.";
    }
    add("--append-system-prompt", told);
    args.extend(["--include-partial-messages", "--replay-user-messages"].map(String::from));
    args
}

/// The answer being written.
#[derive(Default)]
struct Turn {
    /// The message its blocks come from.
    text: String,
    calls: Vec<ToolCall>,
    /// Text shown since the last message, for a run that breaks off.
    partial: String,
}

/// The sub-agents of Agion, lent to Claude Code.
struct Crew<'a> {
    run: Run<'a>,
    /// Held by a mission on the model of this computer: one at a time.
    turn: tokio::sync::Mutex<()>,
}

impl<'a> Crew<'a> {
    /// None when the user allows no model to the sub-agents.
    async fn new(
        host: &'a dyn AgentHost,
        client: &'a ChatClient,
        cfg: &'a Config,
        session_id: &str,
        data_dir: &'a Path,
        resource_dir: &'a Path,
    ) -> Option<Self> {
        let choices = models::choices(cfg, client.http(), data_dir).await;
        let mode = if cfg.agent.plan_mode { Mode::Plan } else { Mode::Normal };
        let mut run = Run::new(host, client, cfg, data_dir, resource_dir, mode, Default::default());
        run.tools.session = session_id.into();
        models::describe(&mut run.definitions, &choices, None);
        models::describe_agents(&mut run.definitions, &cfg.agent.custom_agents);
        // It waits for each call: the ones it wants together go in one answer.
        if let Some(tool) = run.definitions.iter_mut().find(|tool| tool["function"]["name"] == DELEGATE) {
            if let Some(fields) = tool["function"]["parameters"]["properties"].as_object_mut() {
                fields.remove("background");
            }
        }
        run.models = choices;
        let offered = !run.models.is_empty() && run.definitions.iter().any(|tool| tool["function"]["name"] == DELEGATE);
        offered.then(|| Self { run, turn: Default::default() })
    }

    /// Answers a message to the tool server, except the call itself.
    fn answer(&self, message: &Value) -> Value {
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => json!({
                "protocolVersion": message["params"]["protocolVersion"],
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
            }),
            "tools/list" => {
                let tool = self.run.definitions.iter().find(|tool| tool["function"]["name"] == DELEGATE);
                let tool = tool.map(|tool| &tool["function"]).unwrap_or(&Value::Null);
                json!({"tools": [{
                    "name": DELEGATE,
                    "description": tool["description"],
                    "inputSchema": tool["parameters"],
                    // Lets it start several at once; those on the local model wait for their turn here.
                    "annotations": {"readOnlyHint": true},
                    "_meta": {"anthropic/alwaysLoad": true},
                }]})
            }
            _ => json!({}),
        };
        json!({"jsonrpc": "2.0", "id": message.get("id").unwrap_or(&json!(0)), "result": result})
    }

    async fn mission(&self, session_id: &str, message: &Value) -> Value {
        let params = &message["params"];
        let mut args = params["arguments"].clone();
        self.run.take_role(&mut args);
        let args = &args;
        let fresh = uuid::Uuid::new_v4().to_string();
        let call_id = params["_meta"]["claudecode/toolUseId"].as_str().unwrap_or(&fresh);
        let outcome = match crate::tools::schema::validate_tool_arguments(&self.run.definitions, DELEGATE, args) {
            Ok(()) => {
                let alone = !self.run.delegates_online(args);
                let _turn = if alone { Some(self.turn.lock().await) } else { None };
                self.run.delegate(session_id, call_id, args).await
            }
            Err(error) => Err(error),
        };
        let failed = outcome.is_err();
        let text = outcome.map_or_else(|error| error, |value| value.to_string());
        json!({"jsonrpc": "2.0", "id": message["id"], "result": {"content": [{"type": "text", "text": text}], "isError": failed}})
    }
}

struct Talk<'a, 'c> {
    host: &'a dyn AgentHost,
    crew: Option<&'a Crew<'c>>,
    /// What was sent and not read yet. The request is in the conversation
    /// already; what the user wrote since joins it once read.
    unread: Vec<(String, Option<Message>)>,
    /// Where the request starts, for one that is never read.
    from: usize,
    /// The last thing it did was to answer.
    answered: bool,
    /// When the limit of the account ends, once reached.
    limited: Option<i64>,
    cfg: &'a Config,
    tools: ToolContext,
    turn: Turn,
    /// When each call started.
    started: std::collections::HashMap<String, Instant>,
    /// What its sub-agents do, by the call that started each.
    agents: std::collections::HashMap<String, Vec<Value>>,
    steps: u32,
    /// Tokens in the context at the last answer.
    context: usize,
}

pub async fn run(
    host: &dyn AgentHost,
    cfg: &Config,
    session: &mut Session,
    http: &reqwest::Client,
    data_dir: &Path,
    resource_dir: &Path,
) -> Result<(), AgentError> {
    let program = program().ok_or_else(|| failed("le programme n'est pas installé sur cet ordinateur, ou a changé de place."))?;
    let folder = cfg.agent.workspace.clone();
    // It files its conversations by folder: from another one, it cannot find this one.
    session.claude.take_if(|claude| claude.folder != folder);
    // Stands for no model: a mission always names its own.
    let client = ChatClient::from_url(String::new(), http.clone());
    let crew = Crew::new(host, &client, cfg, &session.id, data_dir, resource_dir).await;
    let crew = crew.as_ref();
    let (mut usage, mut steps) = (Usage::default(), 0);
    let mut pursuit = super::goal::Pursuit::new(session);
    loop {
        let mut outcome = attempt(&program, host, crew, cfg, session, data_dir, resource_dir).await;
        // Its own copy is gone: it reads the conversation again from Agion's.
        if session.claude.is_some() && matches!(&outcome, Err(AgentError::Llm(LlmError::ClaudeCode(error))) if error.contains("No conversation found")) {
            session.claude = None;
            outcome = attempt(&program, host, crew, cfg, session, data_dir, resource_dir).await;
        }
        // The limit is not waited for here: the run stops, and the app plans
        // the resume for when the account is free again.
        if matches!(&outcome, Err(AgentError::Llm(LlmError::Limit { .. }))) {
            host.persist(session).await;
        }
        let (used, made) = outcome?;
        usage.add(used);
        steps += made;
        // Written while it closed: the next request.
        let waiting = host.take_messages();
        if waiting.is_empty() {
            if cfg.agent.plan_mode {
                break;
            }
            match pursuit.next(host, session).await {
                super::goal::Next::Again(text) => super::tell_agent(host, session, &text).await,
                super::goal::Next::End { reached } => {
                    if reached {
                        session.goal = None;
                        host.goal_reached(&session.id).await;
                    }
                    break;
                }
            }
            continue;
        }
        for message in waiting {
            host.emit(AgentEvent::Message { session_id: session.id.clone(), message: message.clone() });
            session.messages.push(message);
        }
        host.persist(session).await;
    }
    // Last of all: a message sent after it would wait for a run that is gone.
    host.emit(AgentEvent::RunFinished {
        session_id: session.id.clone(),
        usage,
        steps,
        tokens_per_second: None,
        prefill_tokens_per_second: None,
        stop: "answer",
        prefill_estimated: false,
    });
    Ok(())
}

/// One request to the program: what it used, and its number of steps.
async fn attempt(
    program: &Path,
    host: &dyn AgentHost,
    crew: Option<&Crew<'_>>,
    cfg: &Config,
    session: &mut Session,
    data_dir: &Path,
    resource_dir: &Path,
) -> Result<(Usage, u32), AgentError> {
    let resume = session.claude.as_ref().map(|claude| claude.id.clone());
    let project = cfg.run_project.as_ref().map_or("", |project| project.instructions.trim());
    let instructions = [cfg.agent.custom_instructions.trim(), project].join("\n\n");
    let text = request_text(session, resume.is_some(), instructions.trim(), data_dir, &cfg.agent.enabled_skills);

    let mut child = command(program, &run_args(cfg, resume.as_deref(), crew))
        .current_dir(&cfg.agent.workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| failed(format!("il ne démarre pas : {error}")))?;
    // Ends with the run, and all it started with it.
    let tree = crate::sandbox::Unfinished::of(&child);
    let input = child.stdin.take().expect("piped");
    let output = BufReader::new(child.stdout.take().expect("piped"));
    let errors = Arc::new(Mutex::new(Vec::new()));
    let (mut pipe, kept) = (child.stderr.take().expect("piped"), errors.clone());
    tokio::spawn(async move {
        let mut part = [0; 4096];
        while let Ok(read @ 1..) = pipe.read(&mut part).await {
            let mut kept = kept.lock().unwrap_or_else(|e| e.into_inner());
            kept.extend_from_slice(&part[..read]);
            let extra = kept.len().saturating_sub(4_000);
            kept.drain(..extra);
        }
    });

    let mut tools = ToolContext::from_config(cfg, data_dir, resource_dir);
    tools.session = session.id.clone();
    tools.output_cap = cfg.agent.max_tool_output_chars;
    let from = session.claude.as_ref().map_or(0, |claude| claude.seen);
    let mut talk = Talk { host, crew, unread: Vec::new(), from, answered: false, limited: None, cfg, tools, turn: Turn::default(), started: Default::default(), agents: Default::default(), steps: 0, context: 0 };
    let request = uuid::Uuid::new_v4().to_string();
    let mut outcome = tokio::select! {
        outcome = talk.hold(session, &request, &text, input, output) => outcome,
        _ = crate::llm::cancelled(host.cancel_token()) => Err(AgentError::Cancelled),
    };
    if matches!(&outcome, Err(AgentError::Llm(LlmError::Stream(_)))) {
        // It closed without a result: what it wrote on the way out says why.
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        let errors = errors.lock().unwrap_or_else(|e| e.into_inner());
        let errors = crate::sandbox::decode_output(&errors);
        let why = Some(errors.trim()).filter(|text| !text.is_empty()).unwrap_or("il s'est arrêté sans répondre.");
        outcome = Err(failed(crate::redact::secrets(why)));
    } else if outcome.is_ok() {
        // Its input is closed: it writes its own copy of the conversation, then leaves.
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    }
    drop(tree);
    talk.close(session, outcome.is_err()).await;
    outcome.map(|used| (used, talk.steps))
}

impl Talk<'_, '_> {
    /// Sends the request and follows the work until its result.
    async fn hold(
        &mut self,
        session: &mut Session,
        request: &str,
        text: &str,
        mut input: impl AsyncWrite + Unpin,
        output: impl AsyncBufRead + Unpin,
    ) -> Result<Usage, AgentError> {
        let gone = |error: std::io::Error| AgentError::Llm(LlmError::Stream(error.to_string()));
        let reviewer = super::reviewer::Reviewer::new(self.cfg, session);
        // A closed input is told better by the output, or by its absence.
        let _ = send(&mut input, hello(self.crew.is_some(), &self.tools.hooks, reviewer.is_some())).await;
        let _ = send(&mut input, user_line(request, text)).await;
        self.unread.push((request.into(), None));
        let crew = self.crew;
        let session_id = session.id.clone();
        let ctx = Arc::new(self.tools.clone());
        let end_hooks = Arc::new(tokio::sync::Mutex::new(AtEnd::new(reviewer)));
        // What takes time, each with the answer it ends on, and a failed hook.
        let mut missions: FuturesUnordered<BoxFuture<'_, (Value, Value, Option<Failure>)>> = FuturesUnordered::new();
        let mut usage = Usage::default();
        let mut lost: Option<Instant> = None;
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        let mut lines = output.lines();
        loop {
            let line = tokio::select! {
                line = lines.next_line() => line.map_err(gone)?,
                Some((id, answer, failure)) = missions.next(), if !missions.is_empty() => {
                    if let Some(failure) = failure {
                        self.flush(session).await;
                        tell_hook(self.host, session, &failure, failure.again).await;
                    }
                    let _ = send(&mut input, answer_line(&id, answer)).await;
                    continue;
                }
                _ = tick.tick() => {
                    // Written while it works: it reads them at its next step.
                    for message in self.host.take_messages() {
                        let id = uuid::Uuid::new_v4().to_string();
                        let said = said(&message, &self.tools.data_dir, &self.cfg.agent.enabled_skills);
                        let _ = send(&mut input, user_line(&id, &said)).await;
                        self.unread.push((id, Some(message)));
                    }
                    if lost.is_some_and(|since| since.elapsed() > LOST) {
                        return Err(failed("il n'a pas lu ton message. Relance-le."));
                    }
                    continue;
                }
            };
            let Some(line) = line else { break };
            let Ok(event) = serde_json::from_str::<Value>(&line) else { continue };
            lost = None;
            let main = event["parent_tool_use_id"].is_null();
            match event["type"].as_str().unwrap_or_default() {
                "system" => self.system(session, &event),
                "stream_event" if main => self.stream(session, &event["event"]).await,
                "assistant" if main => self.blocks(&event["message"]),
                "user" if event["isReplay"] == true => self.read(session, &event["uuid"]).await,
                "user" if main => {
                    self.flush(session).await;
                    self.results(session, &event).await;
                }
                "control_request" if event["request"]["subtype"] == "can_use_tool" => {
                    self.flush(session).await;
                    let answer = self.permission(session, &event["request"]).await?;
                    let _ = send(&mut input, answer_line(&event["request_id"], answer)).await;
                }
                "control_request" if event["request"]["subtype"] == "mcp_message" => {
                    let Some(crew) = crew else { continue };
                    let (id, message) = (event["request_id"].clone(), event["request"]["message"].clone());
                    if message["method"] == "tools/call" {
                        self.flush(session).await;
                        let session_id = session_id.clone();
                        missions.push(Box::pin(async move {
                            let answer = crew.mission(&session_id, &message).await;
                            (id, json!({"mcp_response": answer}), None)
                        }));
                    } else {
                        let _ = send(&mut input, answer_line(&id, json!({"mcp_response": crew.answer(&message)}))).await;
                    }
                }
                "control_request" if event["request"]["subtype"] == "hook_callback" => {
                    let (id, request) = (event["request_id"].clone(), &event["request"]);
                    let ctx = ctx.clone();
                    if request["callback_id"] == ON_END {
                        let end_hooks = end_hooks.clone();
                        missions.push(Box::pin(async move {
                            let failure = end_hooks.lock().await.run(&ctx).await;
                            let answer = match &failure {
                                Some(failure) if failure.again => json!({"decision": "block", "reason": failure.message}),
                                _ => json!({}),
                            };
                            (id, answer, failure)
                        }));
                    } else if request["callback_id"] == ON_ACT {
                        let (name, args) = translated(request["input"]["tool_name"].as_str().unwrap_or_default(), &request["input"]["tool_input"]);
                        missions.push(Box::pin(async move {
                            // One Agion does not know may change something, those of a server first.
                            let known = ToolRegistry::find(&name).is_some();
                            let acts = name != DELEGATE && if known { ToolRegistry::mutates(&ctx, &name, &args) } else { name.starts_with("mcp__") };
                            let blocked = if acts { hooks::before_action(&ctx, &name, &args).await } else { None };
                            let answer = blocked.map_or(json!({}), |reason| {
                                json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "deny", "permissionDecisionReason": reason}})
                            });
                            (id, answer, None)
                        }));
                    } else {
                        let input = &request["input"]["tool_input"];
                        let path = input["file_path"].as_str().or(input["notebook_path"].as_str());
                        let files: Vec<PathBuf> = path.map(PathBuf::from).into_iter().collect();
                        missions.push(Box::pin(async move {
                            let told = hooks::after_change(&ctx, &files).await;
                            let answer = match told.is_empty() {
                                true => json!({}),
                                false => json!({"hookSpecificOutput": {"hookEventName": "PostToolUse", "additionalContext": told.join("\n\n")}}),
                            };
                            (id, answer, None)
                        }));
                    }
                }
                "assistant" | "user" if !main => self.sub_agent(session, &event),
                "rate_limit_event" if event["rate_limit_info"]["status"] == "rejected" => {
                    self.limited = event["rate_limit_info"]["resetsAt"].as_i64();
                }
                "result" => {
                    self.flush(session).await;
                    usage.add(self.ended(session, &event)?);
                    // It first ends what a cut background task left, or a message
                    // came too late for this answer: the user's own is next.
                    if !self.unread.is_empty() {
                        lost = Some(Instant::now());
                        continue;
                    }
                    if !self.answered {
                        let text = event["result"].as_str().unwrap_or_default().trim();
                        if text.is_empty() {
                            return Err(failed("il a fini sans rien répondre. Relance ta demande."));
                        }
                        self.turn.text = text.into();
                        self.flush(session).await;
                    }
                    return Ok(usage);
                }
                _ => {}
            }
        }
        Err(AgentError::Llm(LlmError::Stream("fin inattendue".into())))
    }

    /// It read a message: one the user wrote meanwhile takes its place here.
    async fn read(&mut self, session: &mut Session, id: &Value) {
        let Some(at) = self.unread.iter().position(|(sent, _)| id == sent.as_str()) else { return };
        let (_, message) = self.unread.remove(at);
        self.flush(session).await;
        self.answered = false;
        if let Some(message) = message {
            session.messages.push(message.clone());
            self.host.emit(AgentEvent::Message { session_id: session.id.clone(), message });
        }
        self.save(session).await;
    }

    /// How much of the conversation it knows.
    fn seen(&self, session: &Session) -> usize {
        let unread = self.unread.iter().any(|(_, message)| message.is_none());
        if unread { self.from } else { session.messages.len() }
    }

    fn system(&self, session: &mut Session, event: &Value) {
        let activity = match event["subtype"].as_str().unwrap_or_default() {
            "init" => {
                if let Some(id) = event["session_id"].as_str() {
                    let seen = self.seen(session);
                    let tokens = session.claude.as_ref().map_or(0, |claude| claude.tokens);
                    session.claude = Some(ClaudeSession { id: id.into(), seen, folder: self.cfg.agent.workspace.clone(), tokens });
                }
                return;
            }
            "status" if event["status"] == "compacting" => "Claude Code résume la conversation",
            "api_retry" => "Le service ne répond pas, Claude Code réessaie",
            _ => return,
        };
        self.host.emit(AgentEvent::Activity { session_id: session.id.clone(), text: activity.into() });
    }

    async fn stream(&mut self, session: &mut Session, event: &Value) {
        match event["type"].as_str().unwrap_or_default() {
            "message_start" => self.steps += 1,
            "message_stop" => self.flush(session).await,
            "content_block_delta" => {
                let delta = &event["delta"];
                let (kind, text) = match delta["type"].as_str() {
                    Some("text_delta") => ("content", &delta["text"]),
                    Some("thinking_delta") => ("reasoning", &delta["thinking"]),
                    _ => return,
                };
                let Some(text) = text.as_str().filter(|text| !text.is_empty()) else { return };
                if kind == "content" {
                    self.turn.partial.push_str(text);
                }
                self.host.emit(AgentEvent::Delta { session_id: session.id.clone(), kind: kind.into(), text: text.into() });
            }
            _ => {}
        }
    }

    /// Takes the finished blocks of an answer: they come one by one.
    fn blocks(&mut self, message: &Value) {
        // What it says of an error in place of the model: the result has it too.
        if message["model"] == "<synthetic>" {
            return;
        }
        let used = &message["usage"];
        let fields = ["input_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"];
        self.context = fields.iter().filter_map(|field| used[*field].as_u64()).sum::<u64>() as usize;
        for block in message["content"].as_array().into_iter().flatten() {
            match block["type"].as_str() {
                Some("text") => self.turn.text.push_str(block["text"].as_str().unwrap_or_default()),
                Some("tool_use") => {
                    let (name, args) = translated(block["name"].as_str().unwrap_or_default(), &block["input"]);
                    let id = block["id"].as_str().unwrap_or_default();
                    self.turn.calls.push(ToolCall::new(id.into(), name, args.to_string()));
                }
                _ => {}
            }
        }
    }

    /// Tells what a sub-agent of Claude Code does, as for one of Agion's.
    fn sub_agent(&mut self, session: &Session, event: &Value) {
        let Some(parent) = event["parent_tool_use_id"].as_str() else { return };
        let session_id = session.id.clone();
        for block in event["message"]["content"].as_array().into_iter().flatten() {
            let steps = self.agents.entry(parent.into()).or_default();
            let told = match block["type"].as_str() {
                Some("text") if event["type"] == "assistant" => AgentEvent::Delta {
                    session_id: session_id.clone(),
                    kind: "content".into(),
                    text: block["text"].as_str().unwrap_or_default().into(),
                },
                Some("tool_use") => {
                    let (name, args) = translated(block["name"].as_str().unwrap_or_default(), &block["input"]);
                    let assessment = assess(&self.tools, &name, &args);
                    steps.push(json!({
                        "id": block["id"], "summary": assessment.summary, "risk": assessment.risk,
                        "at": crate::sessions::now_ms(), "duration_ms": 0, "is_error": false,
                    }));
                    AgentEvent::ToolStarted {
                        session_id: session_id.clone(),
                        call_id: block["id"].as_str().unwrap_or_default().into(),
                        name,
                        args,
                        risk: assessment.risk,
                        summary: assessment.summary,
                        needs_approval: false,
                    }
                }
                Some("tool_result") => {
                    let Some(step) = steps.iter_mut().find(|step| step["id"] == block["tool_use_id"]) else { continue };
                    let failed = block["is_error"] == true;
                    let duration = (crate::sessions::now_ms() - step["at"].as_i64().unwrap_or(0)).max(0);
                    step["duration_ms"] = json!(duration);
                    step["is_error"] = json!(failed);
                    AgentEvent::ToolFinished {
                        session_id: session_id.clone(),
                        call_id: block["tool_use_id"].as_str().unwrap_or_default().into(),
                        name: String::new(),
                        ok: !failed,
                        duration_ms: duration as u64,
                        output: String::new(),
                        summary: step["summary"].as_str().unwrap_or_default().into(),
                    }
                }
                _ => continue,
            };
            self.host.emit(AgentEvent::SubAgent { session_id: session_id.clone(), call_id: parent.into(), event: Box::new(told) });
        }
    }

    /// Files what was written as a message, and shows the calls it makes.
    async fn flush(&mut self, session: &mut Session) {
        let turn = std::mem::take(&mut self.turn);
        if turn.text.is_empty() && turn.calls.is_empty() {
            self.turn.partial = turn.partial;
            return;
        }
        let text = Some(turn.text).filter(|text| !text.is_empty());
        self.answered = text.is_some() && turn.calls.is_empty();
        let message = Message::assistant(text, None, turn.calls.clone());
        session.messages.push(message.clone());
        self.host.emit(AgentEvent::Message { session_id: session.id.clone(), message });
        for call in turn.calls {
            let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
            let assessment = assess(&self.tools, &call.function.name, &args);
            self.started.insert(call.id.clone(), Instant::now());
            self.host.emit(AgentEvent::ToolStarted {
                session_id: session.id.clone(),
                call_id: call.id,
                name: call.function.name,
                args,
                risk: assessment.risk,
                summary: assessment.summary,
                needs_approval: false,
            });
        }
        self.save(session).await;
    }

    async fn save(&self, session: &mut Session) {
        let seen = self.seen(session);
        if let Some(claude) = &mut session.claude {
            claude.seen = seen;
            if self.context > 0 {
                claude.tokens = self.context;
            }
        }
        self.host.persist(session).await;
    }

    async fn results(&mut self, session: &mut Session, event: &Value) {
        for block in event["message"]["content"].as_array().into_iter().flatten() {
            let Some(call) = block["tool_use_id"].as_str().and_then(|id| open_call(session, id)) else { continue };
            let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
            let result = result_of(&self.tools, &call.function.name, &args, block, &event["tool_use_result"]);
            self.done(session, call, args, result).await;
        }
    }

    async fn done(&mut self, session: &mut Session, call: ToolCall, args: Value, result: ToolResult) {
        let assessment = assess(&self.tools, &call.function.name, &args);
        let started = self.started.remove(&call.id);
        let id = call.id.clone();
        let mission = self.crew.and_then(|crew| crew.run.missions.lock().unwrap_or_else(|e| e.into_inner()).remove(&id));
        if let Some(mission) = &mission {
            session.usage.add(mission.usage);
        }
        let done = Done {
            call_id: call.id,
            name: call.function.name,
            args,
            result,
            risk: assessment.risk,
            summary: assessment.summary,
            duration_ms: started.map_or(0, |started| started.elapsed().as_millis() as u64),
            agent: mission.map(|mission| mission.told).or_else(|| {
                let steps = self.agents.remove(&id)?;
                Some(json!({"started_at": steps.first().map(|step| step["at"].clone()), "steps": steps}))
            }),
        };
        finish(self.host, session, done).await;
        // Next to its call, which another model wants there: this one may have
        // written more in the meantime.
        let holds = |message: &Message| message.tool_calls.iter().flatten().any(|call| call.id == id);
        if let (Some(at), Some(last)) = (session.messages.iter().rposition(holds), session.messages.pop()) {
            let results = session.messages[at + 1..].iter().take_while(|message| message.role == "tool").count();
            session.messages.insert(at + 1 + results, last);
        }
    }

    /// Whether Claude Code may make a call, by Agion's rules, then by the user.
    async fn permission(&mut self, session: &Session, request: &Value) -> Result<Value, AgentError> {
        let refused = |message: &str| json!({"behavior": "deny", "message": message});
        let (name, args) = translated(request["tool_name"].as_str().unwrap_or_default(), &request["input"]);
        let known = ToolRegistry::find(&name).is_some();
        let assessment = assess(&self.tools, &name, &args);
        if let Some(reason) = &assessment.invalid {
            return Ok(refused(reason));
        }
        // It asks for what it does not know to be harmless.
        let mutates = if known { ToolRegistry::mutates(&self.tools, &name, &args) } else { true };
        if self.cfg.agent.plan_mode && mutates {
            return Ok(refused("Mode plan actif : décris cette action dans le plan au lieu de l'exécuter."));
        }
        let agent = &self.cfg.agent;
        let risk = if known { assessment.risk } else { Risk::Write };
        // The sandbox stood for the user's approval, and it does not hold Claude Code.
        let uncontained = agent.sandbox_enabled && risk == Risk::Shell;
        let mut asks = should_ask(agent.approval_mode, risk) || uncontained;
        let rule = (asks && agent.approval_mode != ApprovalMode::AlwaysAsk)
            .then(|| ToolRegistry::allow_rule(&self.tools, &name, &args, &assessment))
            .flatten();
        if let Some(rule) = &rule {
            asks = !self.host.always_allowed(rule).await;
        }
        if asks {
            let approval = ApprovalRequest {
                session_id: session.id.clone(),
                call_id: uuid::Uuid::new_v4().to_string(),
                name: name.clone(),
                args: args.clone(),
                risk,
                summary: assessment.summary.clone(),
                reason: "Claude Code attend ton accord.".into(),
                always: rule,
            };
            let allowed = ask(self.host, approval, Vec::new()).await.is_some();
            if self.host.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if self.host.unanswered() {
                return Err(AgentError::Unanswered(assessment.summary));
            }
            if !allowed {
                return Ok(refused("L'utilisateur a refusé cette action. N'insiste pas : explique ce que tu voulais faire ou propose autre chose."));
            }
        }
        self.keep_copy(&name, &args);
        Ok(json!({"behavior": "allow", "updatedInput": request["input"]}))
    }

    /// Saves what the call is about to change, as Agion's own tools do.
    fn keep_copy(&self, name: &str, args: &Value) {
        match name {
            "write_file" | "edit_file" => {
                if let Some(path) = args["path"].as_str() {
                    self.tools.backup(&[Path::new(path)], "modification par Claude Code");
                }
            }
            "run_command" if !self.tools.data_dir.starts_with(&self.tools.workspace) => {
                self.tools.backup(&[&self.tools.workspace], crate::backup::SHELL);
            }
            _ => {}
        }
    }

    fn ended(&self, session: &mut Session, event: &Value) -> Result<Usage, AgentError> {
        let used = |field: &str| event["usage"][field].as_u64().unwrap_or(0);
        let (cached, written) = (used("cache_read_input_tokens"), used("cache_creation_input_tokens"));
        let prompt = used("input_tokens") + cached + written;
        let usage = Usage {
            prompt_tokens: prompt,
            completion_tokens: used("output_tokens"),
            total_tokens: prompt + used("output_tokens"),
            cached_tokens: cached,
            cache_write_tokens: written,
        };
        session.usage.add(usage);
        if event["is_error"] == true || event["subtype"] != "success" {
            let errors = event["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n");
            let why = event["result"].as_str().filter(|text| !text.is_empty()).unwrap_or(&errors);
            if is_limit(why) {
                return Err(AgentError::Llm(LlmError::Limit { message: why.into(), until: self.limited }));
            }
            return Err(failed(if why.is_empty() { "le travail s'est arrêté sur une erreur." } else { why }));
        }
        let window = event["modelUsage"].as_object().into_iter().flatten().filter_map(|(_, model)| model["contextWindow"].as_u64()).max();
        if let Some(window) = window.filter(|_| self.context > 0) {
            let limit = Some(self.cfg.agent.context_limit as usize).filter(|limit| *limit > 0).unwrap_or(usize::MAX);
            self.host.emit(AgentEvent::Context { session_id: session.id.clone(), tokens: self.context, budget: limit.min(window as usize) });
        }
        Ok(usage)
    }

    /// Leaves a conversation any model can take over: what was shown is kept,
    /// and each call has its result.
    async fn close(&mut self, session: &mut Session, broken: bool) {
        self.flush(session).await;
        let partial = std::mem::take(&mut self.turn.partial);
        if broken && !partial.trim().is_empty() {
            session.messages.push(Message::assistant(Some(partial), None, Vec::new()));
        }
        let open: Vec<ToolCall> = session.messages.iter().flat_map(|message| message.tool_calls.iter().flatten()).cloned().collect();
        for call in open {
            if open_call(session, &call.id).is_some() {
                let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
                self.done(session, call, args, ToolResult::error("appel interrompu")).await;
            }
        }
        session.touch();
        self.save(session).await;
    }
}

fn answer_line(id: &Value, response: Value) -> Value {
    json!({"type": "control_response", "response": {"subtype": "success", "request_id": id, "response": response}})
}

/// The call `id`, as long as it has no result.
fn open_call(session: &Session, id: &str) -> Option<ToolCall> {
    if session.messages.iter().any(|message| message.tool_call_id.as_deref() == Some(id)) {
        return None;
    }
    session.messages.iter().rev().flat_map(|message| message.tool_calls.iter().flatten()).find(|call| call.id == id).cloned()
}

#[cfg(test)]
mod tests {
    use super::super::tests::TestHost;
    use super::*;

    fn talk<'a>(host: &'a TestHost, cfg: &'a Config, dir: &Path) -> Talk<'a, 'a> {
        let mut tools = ToolContext::from_config(cfg, &dir.join("data"), dir);
        tools.session = "s".into();
        Talk { host, crew: None, unread: Vec::new(), from: 0, answered: false, limited: None, cfg, tools, turn: Turn::default(), started: Default::default(), agents: Default::default(), steps: 0, context: 0 }
    }

    /// Plays `lines` as Claude Code's output; gives the conversation and what Agion sent.
    async fn play(host: &TestHost, cfg: &Config, dir: &Path, lines: &[Value]) -> (Session, Result<Usage, AgentError>, Vec<Value>) {
        let mut session = Session::new(None);
        session.messages.push(Message::user("Fais une page"));
        let output = std::iter::once(&read("r1")).chain(lines).map(|line| format!("{line}\n")).collect::<String>();
        let mut sent = Vec::new();
        let mut talk = talk(host, cfg, dir);
        let outcome = talk.hold(&mut session, "r1", "Fais une page", &mut sent, output.as_bytes()).await;
        talk.close(&mut session, outcome.is_err()).await;
        let sent = String::from_utf8(sent).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
        (session, outcome, sent)
    }

    fn settings(dir: &Path) -> Config {
        let mut cfg = Config::default();
        cfg.agent.workspace = dir.join("work").to_string_lossy().into();
        std::fs::create_dir_all(dir.join("work")).unwrap();
        cfg
    }

    fn call(id: &str, name: &str, input: Value) -> Value {
        json!({"type": "assistant", "message": {"model": "claude", "content": [{"type": "tool_use", "id": id, "name": name, "input": input}]}, "parent_tool_use_id": null})
    }

    fn asked(id: &str, name: &str, input: Value) -> Value {
        json!({"type": "control_request", "request_id": id, "request": {"subtype": "can_use_tool", "tool_name": name, "input": input}})
    }

    fn result(id: &str, text: &str, details: Value) -> Value {
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": id, "content": text}]}, "parent_tool_use_id": null, "tool_use_result": details})
    }

    /// Claude Code took the message `id`.
    fn read(id: &str) -> Value {
        json!({"type": "user", "uuid": id, "isReplay": true, "message": {"content": []}, "parent_tool_use_id": null})
    }

    fn text(text: &str) -> Value {
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}, "parent_tool_use_id": null})
    }

    /// As it does after a background task was cut: seen with version 2.1.357.
    #[tokio::test]
    async fn a_result_that_answers_something_else_does_not_end_the_run() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = settings(dir.path());
        let host = TestHost::new(true);
        let empty = json!({"type": "result", "subtype": "success", "is_error": false, "result": "", "origin": {"kind": "task-notification"}, "usage": {}});
        let play = |lines: Vec<Value>| {
            let (host, cfg, dir) = (&host, &cfg, dir.path());
            async move {
                let mut session = Session::new(None);
                session.messages.push(Message::user("Combien ?"));
                let output = lines.iter().map(|line| format!("{line}\n")).collect::<String>();
                let mut talk = talk(host, cfg, dir);
                let outcome = talk.hold(&mut session, "r1", "Combien ?", &mut Vec::new(), output.as_bytes()).await;
                talk.close(&mut session, outcome.is_err()).await;
                (session, outcome)
            }
        };
        let init = json!({"type": "system", "subtype": "init", "session_id": "abc"});
        let (session, outcome) = play(vec![init.clone(), empty.clone(), init.clone(), read("r1"), text("Deux."), end()]).await;
        outcome.unwrap();
        assert_eq!(session.messages.last().unwrap().content.as_deref(), Some("Deux."));
        assert_eq!(session.claude.unwrap().seen, 2);

        // Closed before it read the message: said, and the message goes again next time.
        let (session, outcome) = play(vec![init.clone(), empty.clone()]).await;
        assert!(outcome.is_err());
        assert!(request_text(&session, true, "", Path::new(""), &[]).contains("Combien ?"));
        // Read, and nothing answered: said too.
        let (_, outcome) = play(vec![init, read("r1"), empty]).await;
        assert!(outcome.unwrap_err().to_string().contains("sans rien répondre"));
    }

    #[tokio::test]
    async fn what_the_user_writes_meanwhile_is_read_at_the_next_step() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = settings(dir.path());
        let host = TestHost::new(true);
        host.inbox.lock().unwrap().push_back(vec![Message::user("Et en bleu")]);
        let mut session = Session::new(None);
        session.messages.push(Message::user("Fais une page"));
        let (input, theirs) = tokio::io::duplex(64_000);
        let (ours, mut output) = tokio::io::duplex(64_000);
        let program = async move {
            let mut lines = BufReader::new(theirs).lines();
            let mut late = Value::Null;
            for _ in 0..3 {
                late = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            }
            assert_eq!(late["message"]["content"][0]["text"], "Et en bleu");
            // The first answer ends before it reads the second message.
            for line in [read("r1"), text("Fait."), end(), read(late["uuid"].as_str().unwrap()), text("En bleu."), end()] {
                output.write_all(format!("{line}\n").as_bytes()).await.unwrap();
            }
        };
        let mut talk = talk(&host, &cfg, dir.path());
        let (outcome, ()) = tokio::join!(talk.hold(&mut session, "r1", "Fais une page", input, BufReader::new(ours)), program);
        outcome.unwrap();
        let said: Vec<_> = session.messages.iter().filter_map(|message| message.content.as_deref()).collect();
        assert_eq!(said, ["Fais une page", "Fait.", "Et en bleu", "En bleu."]);
    }

    #[tokio::test]
    async fn its_sub_agents_run_only_on_the_models_the_user_allows() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = settings(dir.path());
        let profile = |id: &str, url: &str, model: &str| crate::config::ApiProfile {
            id: id.into(), name: id.into(), base_url: url.into(), model: model.into(), context_window: 200_000, ..Default::default()
        };
        cfg.model.provider = crate::config::ModelProvider::Api;
        cfg.model.active_profile = "claude".into();
        // Nothing answers there: a mission that starts fails at once.
        cfg.model.profiles = vec![profile("claude", crate::config::CLAUDE_CODE, "opus"), profile("p", "http://127.0.0.1:9/v1", "petit")];
        cfg.model.profiles[1].base_url = "http://service.invalid/v1".into();
        let host = TestHost::new(true);
        let client = ChatClient::from_url(String::new(), reqwest::Client::new());
        let crew = Crew::new(&host, &client, &cfg, "s", dir.path(), dir.path()).await.unwrap();
        let args = run_args(&cfg, None, Some(&crew)).join(" ");
        assert!(args.contains("--autocompact=200000"), "{args}");
        assert!(args.contains("Agent,Task,Workflow") && args.contains("ces modèles : petit."), "{args}");
        let schema = crew.answer(&json!({"id": 1, "method": "tools/list"}))["result"]["tools"][0]["inputSchema"].clone();
        assert_eq!(schema["properties"]["model"]["enum"], json!(["petit"]));
        for asked in [json!({"task": "x"}), json!({"task": "x", "model": "opus"})] {
            let answer = crew.mission("s", &json!({"id": 2, "params": {"arguments": asked}})).await;
            assert_eq!(answer["result"]["isError"], true);
        }
        assert!(host.events.lock().unwrap().is_empty(), "no mission started");

        drop(crew);
        cfg.agent.subagents_enabled = false;
        assert!(Crew::new(&host, &client, &cfg, "s", dir.path(), dir.path()).await.is_none());
    }

    /// The service answers only once it has the requests of both.
    #[tokio::test]
    async fn missions_that_write_do_not_wait_for_each_other() {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let mut waiting = Vec::new();
            while waiting.len() < 2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut head = [0u8; 4];
                socket.read_exact(&mut head).await.unwrap();
                // The list of models is asked first: no answer, the one of the settings stands.
                if &head == b"POST" {
                    waiting.push(socket);
                }
            }
            for mut socket in waiting {
                tokio::spawn(async move {
                    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Fait.\"}}]}\n\ndata: [DONE]\n\n";
                    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                    socket.write_all(format!("{head}{body}").as_bytes()).await.unwrap();
                    socket.shutdown().await.unwrap();
                    let _ = socket.read_to_end(&mut Vec::new()).await;
                });
            }
        });
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = settings(dir.path());
        let profile = |id: &str, url: String, model: &str| crate::config::ApiProfile {
            id: id.into(), name: id.into(), base_url: url, model: model.into(), context_window: 200_000, ..Default::default()
        };
        cfg.model.provider = crate::config::ModelProvider::Api;
        cfg.model.active_profile = "claude".into();
        let service = format!("http://service.test:{}/v1", address.port());
        cfg.model.profiles = vec![profile("claude", crate::config::CLAUDE_CODE.into(), "opus"), profile("p", service, "petit")];
        let host = TestHost::new(true);
        let http = reqwest::Client::builder().no_proxy().resolve("service.test", address).build().unwrap();
        let client = ChatClient::from_url(String::new(), http);
        let crew = Crew::new(&host, &client, &cfg, "s", dir.path(), dir.path()).await.unwrap();
        let ask = |id: u8| json!({"id": id, "params": {"arguments": {"task": format!("Icône {id}"), "model": "petit", "write": true}}});
        let (first, second) = (ask(1), ask(2));
        let both = async { tokio::join!(crew.mission("s", &first), crew.mission("s", &second)) };
        let (first, second) = tokio::time::timeout(Duration::from_secs(20), both).await.expect("one waits for the other");
        for answer in [first, second] {
            assert_eq!(answer["result"]["isError"], false, "{answer}");
        }
    }

    fn end() -> Value {
        json!({"type": "result", "subtype": "success", "is_error": false, "result": "Fini.", "usage": {"input_tokens": 2, "cache_read_input_tokens": 10, "output_tokens": 5}})
    }

    #[tokio::test]
    async fn a_file_is_saved_before_it_changes_and_shown_as_agions_own() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = settings(dir.path());
        cfg.agent.approval_mode = ApprovalMode::AutoAll;
        let file = dir.path().join("work").join("index.html");
        std::fs::write(&file, "avant").unwrap();
        let input = json!({"file_path": file, "content": "après"});
        let host = TestHost::new(false);
        let (session, outcome, sent) = play(&host, &cfg, dir.path(), &[
            json!({"type": "system", "subtype": "init", "session_id": "abc"}),
            call("1", "Write", input.clone()),
            // Read before the first one has its result, as it does with calls made together.
            asked("r", "Write", input.clone()),
            call("2", "Read", json!({"file_path": file})),
            result("1", "ok", json!({"type": "update"})),
            result("2", "avant", json!({})),
            json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Fini."}]}, "parent_tool_use_id": null}),
            end(),
        ]).await;
        outcome.unwrap();
        // The first two lines are the greeting and the request.
        assert_eq!(sent[2]["response"]["response"], json!({"behavior": "allow", "updatedInput": input}));
        let saved = crate::backup::list(&dir.path().join("data"));
        assert_eq!((saved.len(), saved[0].session.as_str(), saved[0].command), (1, "s", false));

        let shape: Vec<&str> = session.messages.iter().map(|message| message.role.as_str()).collect();
        assert_eq!(shape, ["user", "assistant", "tool", "assistant", "tool", "assistant"]);
        let write = &session.messages[2];
        assert_eq!(write.name.as_deref(), Some("write_file"));
        let content: Value = serde_json::from_str(write.content.as_deref().unwrap()).unwrap();
        assert_eq!(content, json!({"ok": true, "result": {"path": "index.html", "created": false}}));
        let claude = session.claude.unwrap();
        assert_eq!((claude.id.as_str(), claude.seen), ("abc", 6));
        assert_eq!(session.usage.prompt_tokens, 12);
    }

    #[tokio::test]
    async fn the_users_hooks_run_for_claude_code_too() {
        let dir = tempfile::tempdir().unwrap();
        let mut cfg = settings(dir.path());
        cfg.agent.approval_mode = ApprovalMode::AutoAll;
        cfg.agent.sandbox_enabled = false;
        let hook = |command: &str, when| Hook { command: command.into(), files: Vec::new(), when };
        cfg.agent.hooks = vec![
            hook("echo mauvais style && exit 2", HookWhen::Edit),
            hook("echo test rouge && exit 1", HookWhen::End),
            hook("echo interdit && exit 2", HookWhen::Before),
        ];
        let file = dir.path().join("work").join("a.rs");
        let input = json!({"file_path": file, "content": "x"});
        let callback = |id: &str, name: &str| {
            json!({"type": "control_request", "request_id": id, "request": {"subtype": "hook_callback", "callback_id": name, "input": {"tool_name": "Write", "tool_input": input}}})
        };
        let host = TestHost::new(true);
        let mut session = Session::new(None);
        let (theirs, input_side) = tokio::io::duplex(64_000);
        let (ours, mut output) = tokio::io::duplex(64_000);
        let program = async {
            let mut lines = BufReader::new(input_side).lines();
            let mut next = async || serde_json::from_str::<Value>(&lines.next_line().await.unwrap().unwrap()).unwrap();
            let hello = next().await;
            assert_eq!(hello["request"]["hooks"]["Stop"][0]["hookCallbackIds"], json!(["end"]));
            assert_eq!(hello["request"]["hooks"]["PreToolUse"][0]["hookCallbackIds"], json!([ON_ACT]));
            next().await;
            let mut answers = Vec::new();
            for line in [read("r1"), call("1", "Write", input.clone()), asked("p", "Write", input.clone()), callback("e", ON_EDIT), callback("s", ON_END), callback("b", ON_ACT)] {
                output.write_all(format!("{line}\n").as_bytes()).await.unwrap();
                if line["type"] == "control_request" {
                    answers.push(next().await["response"]["response"].clone());
                }
            }
            for line in [text("Corrigé."), end()] {
                output.write_all(format!("{line}\n").as_bytes()).await.unwrap();
            }
            answers
        };
        let mut talk = talk(&host, &cfg, dir.path());
        let (outcome, answers) = tokio::join!(talk.hold(&mut session, "r1", "Écris", theirs, BufReader::new(ours)), program);
        outcome.unwrap();
        assert!(answers[1]["hookSpecificOutput"]["additionalContext"].as_str().unwrap().contains("mauvais style"));
        assert_eq!(answers[2]["decision"], "block");
        let act = &answers[3]["hookSpecificOutput"];
        assert_eq!(act["permissionDecision"], "deny");
        assert!(act["permissionDecisionReason"].as_str().unwrap().contains("interdit"));
        assert!(answers[2]["reason"].as_str().unwrap().contains("test rouge"));
        assert!(session.messages.iter().any(|message| message.role == "user" && message.content.as_deref().unwrap().contains("test rouge")));
        assert_eq!(session.messages.last().unwrap().content.as_deref(), Some("Corrigé."));
    }

    #[tokio::test]
    async fn the_users_rules_hold_for_claude_code() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = settings(dir.path());
        let command = json!({"command": "npm run build"});
        let decided = |cfg: Config, name: &'static str, input: Value, allow| {
            let dir = dir.path().to_path_buf();
            async move {
                let host = TestHost::new(allow);
                let (_, _, sent) = play(&host, &cfg, &dir, &[asked("r", name, input), end()]).await;
                let shown = host.events.lock().unwrap().iter().filter(|event| matches!(event, AgentEvent::ApprovalRequest { .. })).count();
                (sent[2]["response"]["response"]["behavior"].as_str().unwrap().to_string(), shown)
            }
        };
        let set = |change: &dyn Fn(&mut Config)| {
            let mut cfg = cfg.clone();
            change(&mut cfg);
            cfg
        };
        let is = |(behavior, shown): (String, usize), expected: (&str, usize)| assert_eq!((behavior.as_str(), shown), expected);
        is(decided(cfg.clone(), "Bash", command.clone(), true).await, ("allow", 1));
        is(decided(cfg.clone(), "Bash", command.clone(), false).await, ("deny", 1));
        let auto = set(&|cfg| cfg.agent.approval_mode = ApprovalMode::AutoAll);
        is(decided(auto.clone(), "Bash", command.clone(), false).await, ("allow", 0));
        // The sandbox does not hold it: its commands are asked for.
        let held = set(&|cfg| (cfg.agent.approval_mode, cfg.agent.sandbox_enabled) = (ApprovalMode::AutoAll, true));
        is(decided(held, "Bash", command.clone(), false).await, ("deny", 1));
        // Outside the folder, only the restricted mode refuses; in plan mode: no question.
        let outside = json!({"file_path": dir.path().join("ailleurs.txt"), "content": ""});
        is(decided(auto.clone(), "Write", outside.clone(), false).await, ("allow", 0));
        let mut restricted = auto;
        restricted.agent.restrict_to_workspace = true;
        is(decided(restricted, "Write", outside, true).await, ("deny", 0));
        let plan = set(&|cfg| cfg.agent.plan_mode = true);
        is(decided(plan, "Bash", command, true).await, ("deny", 0));
    }

    #[tokio::test]
    async fn its_sub_agents_are_followed_and_what_they_did_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = settings(dir.path());
        let host = TestHost::new(true);
        let under = |mut line: Value| {
            line["parent_tool_use_id"] = json!("1");
            line
        };
        let (session, outcome, _) = play(&host, &cfg, dir.path(), &[
            call("1", "Task", json!({"description": "Chercher", "prompt": "Cherche a"})),
            under(call("2", "Grep", json!({"pattern": "a"}))),
            under(result("2", "rien", json!({}))),
            result("1", "Rien trouvé", json!({})),
            end(),
        ]).await;
        outcome.unwrap();
        let told = host.events.lock().unwrap().iter().filter(|event| matches!(event, AgentEvent::SubAgent { call_id, .. } if call_id == "1")).count();
        assert_eq!(told, 2);
        // Its own calls stay out of the conversation.
        assert_eq!(session.messages.iter().filter(|message| message.role == "tool").count(), 1);
        let meta = session.messages.iter().find(|message| message.role == "tool").unwrap().meta.as_ref().unwrap();
        assert_eq!(meta["agent"]["steps"].as_array().unwrap().len(), 1);
        assert_eq!(meta["agent"]["steps"][0]["risk"], "read");
    }

    #[tokio::test]
    async fn a_work_that_breaks_off_leaves_a_whole_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = settings(dir.path());
        let host = TestHost::new(true);
        let (session, outcome, _) = play(&host, &cfg, dir.path(), &[
            call("1", "Bash", json!({"command": "echo a"})),
            json!({"type": "result", "subtype": "success", "is_error": true, "result": "Limite atteinte"}),
        ]).await;
        assert_eq!(outcome.unwrap_err().to_string(), "Claude Code : Limite atteinte");
        let last = session.messages.last().unwrap();
        assert_eq!((last.role.as_str(), last.tool_call_id.as_deref()), ("tool", Some("1")));
    }

    #[tokio::test]
    async fn a_limit_of_the_account_says_when_to_try_again() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = settings(dir.path());
        let host = TestHost::new(true);
        let text = "You've hit your 5-hour limit · resets 7:30pm (Europe/Paris)";
        let (session, outcome, _) = play(&host, &cfg, dir.path(), &[
            json!({"type": "system", "subtype": "init", "session_id": "abc"}),
            json!({"type": "rate_limit_event", "rate_limit_info": {"status": "rejected", "resetsAt": 1_798_050_600}}),
            json!({"type": "result", "subtype": "success", "is_error": true, "result": text}),
        ]).await;
        assert!(matches!(outcome, Err(AgentError::Llm(LlmError::Limit { until: Some(1_798_050_600), .. }))));
        // Read already: the next try asks to go on, not the same thing twice.
        assert!(request_text(&session, true, "", Path::new(""), &[]).starts_with("Reprends"));
        assert!(!is_limit("You've hit your monthly spend limit") && !is_limit("context limit"));
    }

    #[test]
    fn it_reads_only_what_it_missed() {
        let mut session = Session::new(None);
        session.messages = vec![
            Message::user("Bonjour"),
            Message::assistant(Some("Salut".into()), None, Vec::new()),
            Message::user("Continue"),
        ];
        let first = request_text(&session, false, "Sois bref", Path::new(""), &[]);
        assert!(first.contains("Sois bref") && first.contains("Assistant : Salut") && first.ends_with("Continue"), "{first}");
        session.claude = Some(ClaudeSession { id: "a".into(), seen: 2, folder: String::new(), tokens: 0 });
        assert_eq!(request_text(&session, true, "Sois bref", Path::new(""), &[]), "Continue");
        // Several messages in a row are all to answer.
        session.messages.push(Message::user("Et vite"));
        assert_eq!(request_text(&session, true, "", Path::new(""), &[]), "Continue\n\nEt vite");
        session.claude.as_mut().unwrap().seen = 4;
        assert!(request_text(&session, true, "", Path::new(""), &[]).starts_with("Reprends"));
    }

    #[test]
    fn the_account_is_told_without_its_owner() {
        let status = read_status(&json!({"loggedIn": true, "authMethod": "claude.ai", "subscriptionType": "max", "email": "a@b.c"}));
        assert_eq!((status.signed_in, status.account.as_str()), (true, "abonnement Max"));
        assert!(!read_status(&json!({"loggedIn": false})).signed_in);
    }

    #[test]
    fn a_question_apart_gives_its_answer_or_why_it_failed() {
        let read = |value: Value| read_apart(value.to_string().as_bytes(), b"");
        assert_eq!(read(json!({"is_error": false, "result": " Résumé. "})).unwrap(), "Résumé.");
        let refused = read(json!({"is_error": true, "result": "You've hit your limit"})).unwrap_err();
        assert!(matches!(refused, LlmError::ClaudeCode(why) if why.contains("limit")));
        // It answered nothing: the list of calls stands for the summary.
        assert!(matches!(read(json!({"is_error": false})), Err(LlmError::Parse(_))));
        assert!(matches!(read_apart(b"", b"unknown option"), Err(LlmError::ClaudeCode(why)) if why == "unknown option"));
    }

    #[test]
    fn the_accounts_own_model_comes_first() {
        let list = json!([
            {"value": "default", "resolvedModel": "claude-sonnet-5-6"},
            {"value": "opus", "resolvedModel": "claude-opus-5-6"},
            {"value": "sonnet", "resolvedModel": "claude-sonnet-5-6"},
        ]);
        assert_eq!(read_models(&list), ["sonnet", "opus"]);
        assert!(read_models(&Value::Null).is_empty());
    }
}
