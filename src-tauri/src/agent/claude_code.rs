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

mod program;
mod talk;
use talk::*;
pub use program::*;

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
        // The folder may be named through a link (`/var` on macOS).
        let real = tools.guard.resolve(path).map_or_else(|_| path.into(), |resolved| resolved.path);
        tools.guard.pretty(&real)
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

#[cfg(test)]
mod tests;
