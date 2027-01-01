//! Conversations held by an agent of this computer, Claude Code first: the
//! program the user installed and signed in to, run as it is, in place of
//! Agion's own loop. Agion never sees the account. It shows what the agent does,
//! answers its requests for approval with the user's rules, and saves each file
//! before it changes.
//!
//! The exchange is JSON lines on the standard streams, the one the Claude Agent
//! SDK uses (`--input-format stream-json`). The others are brought to it by a
//! bridge: Codex, and those of the Agent Client Protocol.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::BoxFuture;
use futures_util::stream::{FuturesUnordered, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::process::Command;

use super::{
    ask, covered, finish, models, parse_tool_args, should_ask, tell_hook, AgentError, AgentHost,
    Done, Mode, Run, DELEGATE,
};
use crate::commands::ApiProbe;
use crate::config::{ApiProfile, ApprovalMode, Config, Hook, HookWhen, Program};
use crate::events::AgentEvent;
use crate::llm::{ChatClient, LlmError};
use crate::peers;
use crate::sessions::{ClaudeSession, Message, Session, ToolCall, Usage};
use crate::tools::hooks::{self, AtEnd, Failure};
use crate::tools::{ApprovalRequest, Assessment, Risk, ToolContext, ToolRegistry, ToolResult};

mod bridge;
pub mod import;
pub mod others;
mod ping;
mod program;
mod talk;
use others::{sign_in, unsigned};
pub use ping::read_again;
pub use program::*;
use talk::*;

/// Text of another model's conversation handed to Claude Code, at most.
const MAX_HANDOVER: usize = 100_000;
/// What Agion lends it, as a tool server it holds itself on the same exchange.
const SERVER: &str = "agion";
const DELEGATE_THERE: &str = "mcp__agion__delegate";
/// Starts a site as a command of Agion: known to the live page, and still there
/// after the answer, while what its own Bash starts ends with it.
const LAUNCH: &str = "launch_site";
const LAUNCH_THERE: &str = "mcp__agion__launch_site";
const FOLLOW: &str = "command_status";
const FOLLOW_THERE: &str = "mcp__agion__command_status";
/// See the other conversations of the project, and write to them.
const SEE_THERE: &str = "mcp__agion__other_sessions";
const TELL_THERE: &str = "mcp__agion__tell_session";
/// Names of the user's hooks on this exchange.
const ON_EDIT: &str = "edit";
const ON_END: &str = "end";
const ON_ACT: &str = "act";
/// Its own ways to start agents: on its account's models, whatever the user
/// allows. A workflow would also be cut at the end of the answer.
const OWN_AGENTS: [&str; 3] = ["Agent", "Task", "Workflow"];
/// Silence after a result that was not for the user's message: it was lost.
const LOST: Duration = Duration::from_secs(60);

fn failed(who: Program, message: impl Into<String>) -> AgentError {
    AgentError::Llm(LlmError::Program(who, message.into()))
}

/// How a conversation names the agent that holds it.
fn kept_as(who: Program) -> &'static str {
    if who == Program::ClaudeCode {
        ""
    } else {
        who.id()
    }
}

/// The usage of the account is used up: the same request works later. A spending
/// limit does not lift by itself.
fn is_limit(text: &str) -> bool {
    let text = text.to_lowercase();
    text.contains("limit")
        && ["hit your", "usage limit", "limit reached"]
            .iter()
            .any(|sign| text.contains(sign))
        && !text.contains("spend")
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
        "Skill" | "skill" => ("load_skill", &[("skill", "name")]),
        DELEGATE_THERE => (DELEGATE, &[]),
        LAUNCH_THERE => ("run_command", &[]),
        FOLLOW_THERE => (FOLLOW, &[]),
        SEE_THERE => (peers::SEE, &[]),
        TELL_THERE => (peers::TELL, &[]),
        _ => return (name.to_string(), input.clone()),
    };
    let mut args = input.clone();
    if let Some(fields) = args.as_object_mut() {
        for (from, to) in renamed {
            if let Some(value) = fields.remove(*from) {
                fields.insert((*to).into(), value);
            }
        }
        if name == LAUNCH_THERE {
            fields.insert("background".into(), json!(true));
        }
    }
    (tool.into(), args)
}

fn assess(tools: &ToolContext, name: &str, args: &Value) -> Assessment {
    if ToolRegistry::find(name).is_some() {
        return ToolRegistry::assess(tools, name, args);
    }
    // Its sandbox stops a command at each new address.
    if let ("SandboxNetworkAccess", Some(host)) = (name, args["host"].as_str()) {
        let why = Some(format!(
            "Une commande retenue par le sandbox veut joindre {host}."
        ));
        return Assessment {
            risk: Risk::Network,
            summary: format!("Se connecter à {host}"),
            invalid: None,
            why,
        };
    }
    // One Agion does not know: its description, when it gives one.
    let about = args["description"]
        .as_str()
        .map(|text| format!("{name} : {text}"));
    let risk = if name.starts_with("mcp__") {
        Risk::Network
    } else {
        Risk::Read
    };
    let why = Some(format!("Agion ne sait pas ce que fait « {name} »."));
    Assessment {
        risk,
        summary: about.unwrap_or_else(|| name.into()),
        invalid: None,
        why,
    }
}

/// The result of a call, with the fields the interface reads from Agion's tools.
fn result_of(
    tools: &ToolContext,
    name: &str,
    args: &Value,
    block: &Value,
    details: &Value,
) -> ToolResult {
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
        let real = tools
            .guard
            .resolve(path)
            .map_or_else(|_| path.into(), |resolved| resolved.path);
        tools.guard.pretty(&real)
    };
    let outcome = if block["is_error"] == true {
        Err(text)
    } else {
        Ok(match name {
            "write_file" => json!({"path": path(), "created": details["type"] == "create"}),
            "edit_file" => json!({"path": path(), "created": false}),
            FOLLOW | peers::SEE | peers::TELL => {
                serde_json::from_str(&text).unwrap_or_else(|_| json!({"output": text}))
            }
            "run_command" => serde_json::from_str(&text)
                .ok()
                .filter(|_| args["background"] == true)
                .unwrap_or_else(|| json!({"command": args["command"], "output": text})),
            DELEGATE => serde_json::from_str(&text).unwrap_or_else(|_| json!({"answer": text})),
            _ => json!({"text": text}),
        })
    };
    ToolRegistry::wrap(outcome, tools.output_cap)
}

/// What a program that never saw this conversation is given of it.
pub fn handed_over(session: &Session, data_dir: &Path) -> String {
    request_text(session, false, "", data_dir, &[])
}

/// What a conversation has that Claude Code has not read, then the request.
fn request_text(
    session: &Session,
    resumed: bool,
    instructions: &str,
    data_dir: &Path,
    ids: &[String],
) -> String {
    let seen = session
        .claude
        .as_ref()
        .filter(|_| resumed)
        .map_or(0, |claude| claude.seen);
    let new = session.messages.get(seen..).unwrap_or_default();
    let summary = session
        .compacted_summary
        .as_deref()
        .filter(|_| session.summary_through > seen);
    let skipped = summary.map_or(0, |_| session.summary_through.saturating_sub(seen));
    let told = |from: usize, to: usize| {
        let mut told = String::new();
        for message in new.get(from.max(skipped)..to).unwrap_or_default() {
            let summary = message
                .meta
                .as_ref()
                .and_then(|meta| meta["summary"].as_str());
            let line = match (
                message.role.as_str(),
                message.content.as_deref().unwrap_or_default(),
                summary,
            ) {
                ("user", text, _) => format!(
                    "Utilisateur : {}",
                    crate::skills::expand_command(data_dir, ids, text)
                        .unwrap_or_else(|| text.to_string())
                ),
                ("assistant", text, _) if !text.is_empty() => format!("Assistant : {text}"),
                ("tool", _, Some(summary))
                    if message
                        .meta
                        .as_ref()
                        .is_some_and(|meta| meta["is_error"] == true) =>
                {
                    format!("(action échouée : {summary})")
                }
                ("tool", _, Some(summary)) => format!("(action faite : {summary})"),
                _ => continue,
            };
            told += &line;
            told += "\n\n";
        }
        told
    };
    let recent = |text: String| -> String {
        let length = text.chars().count();
        text.chars()
            .skip(length.saturating_sub(MAX_HANDOVER))
            .collect()
    };
    // Its requests too: a record made without a model does not repeat them.
    let start = summary.map_or(String::new(), |summary| {
        let asked = crate::context::requests(session, MAX_HANDOVER);
        format!("Demandes du début, mot pour mot :\n{asked}\nRésumé du début : {summary}\n\n")
    });
    let Some(end) = new.iter().rposition(|message| message.role == "user") else {
        // An answer to write again, or a work that broke off.
        let mut text = String::from("Reprends ma dernière demande : continue ce qui n'est pas fini, ou réponds de nouveau si tout était fait. Ne refais pas une action déjà faite.");
        let since = recent(start + &told(0, new.len()));
        if !since.is_empty() {
            text += &format!("\n\n# Fait depuis par un autre model\n{since}");
        }
        return text;
    };
    // Several in a row are all to answer: they were written while it worked, or
    // the first ones got nothing.
    let last = new[..end]
        .iter()
        .rposition(|message| message.role != "user")
        .map_or(0, |at| at + 1);
    let before = recent(start + &told(0, last));

    let mut text = new[last..=end]
        .iter()
        .map(|message| said(message, data_dir, ids))
        .collect::<Vec<_>>()
        .join("\n\n");
    if !before.is_empty() {
        text = format!("# Conversation jusqu'ici\n{before}\n# Ma demande\n{text}");
    }
    // Another model, or another account, stopped in the middle of this request.
    let since = recent(told(end + 1, new.len()));
    if !since.is_empty() {
        text += &format!("\n\n# Déjà fait pour cette demande\n{since}Continue ce qui n'est pas fini. Ne refais pas une action déjà faite.");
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
        let called = crate::skills::called(message);
        if let Some(expanded) = called.or_else(|| crate::skills::expand_whole(data_dir, ids, &text))
        {
            text = expanded;
        }
    }
    text.insert_str(0, &message.quoted());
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
fn run_args(cfg: &Config, resume: Option<&ClaudeSession>, crew: Option<&Crew>) -> Vec<String> {
    let mut args = stream_args();
    let mut add = |option: &str, value: String| args.push(format!("{option}={value}"));
    add("--permission-prompt-tool", "stdio".into());
    add(
        "--permission-mode",
        if cfg.agent.plan_mode {
            "plan"
        } else {
            "default"
        }
        .into(),
    );
    // Agion decides: what the user already allowed in Claude Code comes to it too,
    // else a file would change without its copy.
    let mut asked = vec![
        "Write",
        "Edit",
        "NotebookEdit",
        "Bash",
        "PowerShell",
        LAUNCH_THERE,
    ];
    if cfg.agent.approval_mode == ApprovalMode::AlwaysAsk {
        asked.extend(["Read", "Glob", "Grep", "WebSearch", "WebFetch"]);
    }
    // Past that length it keeps the output in a file and reads only its start:
    // the user's setting, within what it takes.
    let output = cfg.agent.max_tool_output_chars.clamp(4_000, 128_000);
    let mut settings = json!({"permissions": {"ask": asked}, "bashOutputMaxChars": output});
    if cfg.holds_agents() {
        settings["sandbox"] = json!({
            "enabled": true,
            "failIfUnavailable": true,
            // Each command still comes to Agion, which copies the files first.
            "autoAllowBashIfSandboxed": false,
            // Nobody is there to say yes in that mode.
            "allowUnsandboxedCommands": cfg.agent.approval_mode != ApprovalMode::AutoAll,
            "network": {"allowLocalBinding": true},
        });
    }
    add("--settings", settings.to_string());
    // Those two need an interface Agion does not give: it asks in its answer instead.
    let mut refused = vec!["AskUserQuestion", "ExitPlanMode"];
    refused.extend(OWN_AGENTS);
    let off = [
        (cfg.agent.shell_enabled, ["Bash", "PowerShell"].as_slice()),
        (cfg.tools.search_enabled, &["WebSearch"]),
        (cfg.tools.fetch_enabled, &["WebFetch"]),
    ];
    refused.extend(
        off.iter()
            .filter(|(on, _)| !on)
            .flat_map(|(_, tools)| *tools),
    );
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
    if let Some(claude) = resume {
        add("--resume", claude.id.clone());
    }
    add(
        "--mcp-config",
        json!({"mcpServers": {SERVER: {"type": "sdk", "name": SERVER}}}).to_string(),
    );
    add("--append-system-prompt", rules(cfg, crew, true));
    if resume.is_some_and(|claude| claude.fork) {
        args.push("--fork-session".into());
    }
    args.extend(["--include-partial-messages", "--replay-user-messages"].map(String::from));
    args
}

/// What Agion tells an agent of the place it works in. Claude Code names the
/// tools of a server in full.
fn rules(cfg: &Config, crew: Option<&Crew>, full: bool) -> String {
    let named = |tool: &'static str| {
        if full {
            tool
        } else {
            tool.rsplit("__").next().unwrap_or(tool)
        }
    };
    let mut told = "Cette conversation s'affiche dans Agion. À la fin de ta réponse, ce qui tourne encore en arrière-plan est arrêté : attends la fin de ce que tu lances, et ne promets pas de revenir plus tard. ".to_string();
    told += super::prompt::SHOW_MEDIA;
    if cfg.run_question {
        told += super::prompt::QUESTION;
    }
    if cfg.run_chat {
        told += super::prompt::CHAT;
    } else if !cfg.agent.restrict_to_workspace {
        told += "Le dossier de travail est seulement ton point de départ : tu peux lire et modifier des fichiers ailleurs sur l'ordinateur, même si cela t'a été refusé plus tôt. ";
    }
    if !cfg.tools.disabled.iter().any(|name| name == peers::SEE) {
        told += peers::RULE;
    }
    if launches(cfg) {
        told += &format!("Pour un site ou un serveur, passe toujours par {} : il continue après ta réponse et l'utilisateur le voit dans Agion. Lancé par une autre commande, il s'arrête avec ta réponse et ne s'affiche pas. N'ouvre jamais l'application Terminal (open, fichier .command, osascript) : sa sortie s'affiche déjà dans le terminal d'Agion. ", named(LAUNCH_THERE));
    }
    if let Some(crew) = crew {
        let names: Vec<&str> = crew
            .run
            .models
            .iter()
            .map(|choice| choice.key.as_str())
            .collect();
        told += &format!(
            "Sous-agents : l'utilisateur n'autorise que ces modèles : {}. Passe toujours par l'outil {}, un appel par mission, plusieurs dans la même réponse pour qu'ils travaillent en même temps, avec write: true aussi : donne alors à chacun ses propres fichiers. Ne lance aucun autre agent ni modèle, même par une commande.",
            names.join(", "),
            named(DELEGATE_THERE)
        );
    } else {
        told += "L'utilisateur n'autorise aucun sous-agent : travaille seul, sans lancer d'agent ni de modèle, même par une commande.";
    }
    told
}

/// Whether it may start sites through Agion.
fn launches(cfg: &Config) -> bool {
    cfg.agent.shell_enabled && !cfg.agent.plan_mode
}

/// Answers a message to the tool server, except a call.
fn tool_server(crew: Option<&Crew>, launches: bool, disabled: &[String], message: &Value) -> Value {
    let result = match message["method"].as_str().unwrap_or_default() {
        "initialize" => json!({
            "protocolVersion": message["params"]["protocolVersion"],
            "capabilities": {"tools": {}},
            "serverInfo": {"name": SERVER, "version": env!("CARGO_PKG_VERSION")},
        }),
        "tools/list" => {
            let mut tools: Vec<Value> = crew.map(Crew::tool).into_iter().collect();
            if launches {
                tools.push(json!({
                    "name": LAUNCH,
                    "description": "Lance un site, un serveur ou une autre commande qui ne s'arrête pas seule, et rend la main avec sa première sortie et un job_id. Il tourne jusqu'à la fermeture d'Agion ou jusqu'à ce que tu l'arrêtes avec command_status. N'ajoute ni & ni nohup. Écris le port dans la commande si le serveur n'affiche pas son adresse.",
                    "inputSchema": {
                        "type": "object",
                        "properties": {
                            "command": {"type": "string", "description": "Commande à exécuter"},
                            "cwd": {"type": "string", "description": "Dossier d'exécution. Défaut : le dossier de travail."},
                            "wait_secs": {"type": "integer", "description": "Secondes à attendre avant de rendre la première sortie, 3 par défaut", "minimum": 0, "maximum": 30},
                        },
                        "required": ["command"],
                    },
                    "_meta": {"anthropic/alwaysLoad": true},
                }));
                if let Some(spec) = ToolRegistry::find(FOLLOW) {
                    tools.push(json!({
                        "name": FOLLOW,
                        "description": format!("Suit une commande lancée avec {LAUNCH} : renvoie sa sortie récente et si elle tourne encore, ou l'arrête avec action stop. Sans job_id, liste ces commandes."),
                        "inputSchema": (spec.parameters)(),
                        "_meta": {"anthropic/alwaysLoad": true},
                    }));
                }
            }
            let offered = [peers::SEE, peers::TELL]
                .into_iter()
                .filter(|name| !disabled.iter().any(|off| off == name));
            tools.extend(offered.filter_map(ToolRegistry::find).map(|spec| {
                json!({
                    "name": spec.name,
                    "description": spec.description,
                    "inputSchema": (spec.parameters)(),
                    "annotations": {"readOnlyHint": true},
                    "_meta": {"anthropic/alwaysLoad": true},
                })
            }));
            json!({"tools": tools})
        }
        _ => json!({}),
    };
    json!({"jsonrpc": "2.0", "id": message.get("id").unwrap_or(&json!(0)), "result": result})
}

fn call_answer(message: &Value, outcome: Result<Value, String>) -> Value {
    let failed = outcome.is_err();
    let text = outcome.map_or_else(|error| error, |value| value.to_string());
    json!({"jsonrpc": "2.0", "id": message["id"], "result": {"content": [{"type": "text", "text": text}], "isError": failed}})
}

/// Set on a command that runs out of the sandbox of its agent.
const LEAVES: &str = "dangerouslyDisableSandbox";

/// Agion's sandbox does not hold what another agent runs.
fn unheld(tools: &ToolContext) -> ToolContext {
    ToolContext {
        sandbox_enabled: false,
        ..tools.clone()
    }
}

/// Starts a site, or follows one. Already approved, as any call it makes.
async fn site(tools: &ToolContext, message: &Value) -> Value {
    // It would cut a site from the network too.
    let tools = unheld(tools);
    let there = format!(
        "mcp__{SERVER}__{}",
        message["params"]["name"].as_str().unwrap_or_default()
    );
    let (_, args) = translated(&there, &message["params"]["arguments"]);
    let outcome = match there.as_str() {
        LAUNCH_THERE => crate::tools::shell::run(&tools, &args).await,
        FOLLOW_THERE => crate::tools::shell::status(&tools, &args).await,
        _ => Err("outil inconnu".into()),
    };
    call_answer(message, outcome)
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
        let mode = if cfg.agent.plan_mode {
            Mode::Plan
        } else {
            Mode::Normal
        };
        let mut run = Run::new(
            host,
            client,
            cfg,
            data_dir,
            resource_dir,
            mode,
            Default::default(),
        );
        run.tools.session = session_id.into();
        models::describe(&mut run.definitions, &choices, None);
        models::describe_agents(&mut run.definitions, &cfg.agent.custom_agents);
        // It waits for each call: the ones it wants together go in one answer.
        if let Some(tool) = run
            .definitions
            .iter_mut()
            .find(|tool| tool["function"]["name"] == DELEGATE)
        {
            if let Some(fields) = tool["function"]["parameters"]["properties"].as_object_mut() {
                fields.remove("background");
            }
        }
        run.models = choices;
        let offered = !run.models.is_empty()
            && run
                .definitions
                .iter()
                .any(|tool| tool["function"]["name"] == DELEGATE);
        offered.then(|| Self {
            run,
            turn: Default::default(),
        })
    }

    fn tool(&self) -> Value {
        let tool = self
            .run
            .definitions
            .iter()
            .find(|tool| tool["function"]["name"] == DELEGATE);
        let tool = tool.map(|tool| &tool["function"]).unwrap_or(&Value::Null);
        json!({
            "name": DELEGATE,
            "description": tool["description"],
            "inputSchema": tool["parameters"],
            // Lets it start several at once; those on the local model wait for their turn here.
            "annotations": {"readOnlyHint": true},
            "_meta": {"anthropic/alwaysLoad": true},
        })
    }

    async fn mission(&self, session_id: &str, message: &Value) -> Value {
        let params = &message["params"];
        let mut args = params["arguments"].clone();
        self.run.take_role(&mut args);
        let args = &args;
        let fresh = uuid::Uuid::new_v4().to_string();
        let call_id = params["_meta"]["claudecode/toolUseId"]
            .as_str()
            .unwrap_or(&fresh);
        let outcome = match crate::tools::schema::validate_tool_arguments(
            &self.run.definitions,
            DELEGATE,
            args,
        ) {
            Ok(()) => {
                let alone = !self.run.delegates_online(args);
                let _turn = if alone {
                    Some(self.turn.lock().await)
                } else {
                    None
                };
                self.run.delegate(session_id, call_id, args).await
            }
            Err(error) => Err(error),
        };
        call_answer(message, outcome)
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
    let who = cfg
        .model
        .active()
        .and_then(ApiProfile::program)
        .unwrap_or(Program::ClaudeCode);
    let program = others::find(who).ok_or_else(|| {
        failed(
            who,
            "le programme n'est pas installé sur cet ordinateur, ou a changé de place.",
        )
    })?;
    let folder = cfg.agent.workspace.clone();
    // It files its conversations by folder: from another one, it cannot find this
    // one. Nor can another agent.
    session
        .claude
        .take_if(|claude| claude.folder != folder || claude.agent != kept_as(who));
    // Stands for no model: a mission always names its own.
    let client = ChatClient::from_url(String::new(), http.clone());
    let crew = Crew::new(host, &client, cfg, &session.id, data_dir, resource_dir).await;
    let crew = crew.as_ref();
    let (mut usage, mut steps) = (Usage::default(), 0);
    let mut pursuit = super::goal::Pursuit::new(session);
    let id = session.id.clone();
    let limits = super::limits::Watch::new(host, cfg, data_dir, session, &id, false);
    loop {
        if let Some(over) = limits.check(session, usage) {
            if steps == 0 {
                return Err(AgentError::Limit(over.refusal()));
            }
            return Err(AgentError::Limit(over.stopped()));
        }
        let mut outcome = attempt(
            who,
            &program,
            host,
            crew,
            cfg,
            session,
            data_dir,
            resource_dir,
            &limits,
        )
        .await;
        // Its own copy is gone: it reads the conversation again from Agion's.
        if session.claude.is_some()
            && matches!(&outcome, Err(AgentError::Llm(LlmError::Program(_, error))) if error.contains("No conversation found"))
        {
            session.claude = None;
            outcome = attempt(
                who,
                &program,
                host,
                crew,
                cfg,
                session,
                data_dir,
                resource_dir,
                &limits,
            )
            .await;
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
        let waiting = super::heard(host, cfg, data_dir).await;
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
            host.emit(AgentEvent::Message {
                session_id: session.id.clone(),
                message: message.clone(),
            });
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
#[allow(clippy::too_many_arguments)]
async fn attempt(
    who: Program,
    program: &Path,
    host: &dyn AgentHost,
    crew: Option<&Crew<'_>>,
    cfg: &Config,
    session: &mut Session,
    data_dir: &Path,
    resource_dir: &Path,
    limits: &super::limits::Watch<'_>,
) -> Result<(Usage, u32), AgentError> {
    let resume = session.claude.clone();
    let project = cfg
        .run_project
        .as_ref()
        .map_or("", |project| project.instructions.trim());
    let instructions = [cfg.agent.custom_instructions.trim(), project].join("\n\n");
    let text = request_text(
        session,
        resume.is_some(),
        instructions.trim(),
        data_dir,
        &cfg.agent.enabled_skills,
    );

    let account = cfg.model.active().map_or("", |profile| &profile.config_dir);
    let mut held = None;
    let mut started = if who == Program::ClaudeCode {
        command(program, &run_args(cfg, resume.as_ref(), crew), account)
    } else {
        let terms = others::terms(cfg, resume.as_ref(), crew);
        let other =
            others::hold(who, program, account, terms, &cfg.agent.extra_allowed_paths).await;
        let others::Held {
            command,
            bridge,
            called,
            _kept,
        } = other.map_err(|error| failed(who, format!("il ne démarre pas : {error}")))?;
        held = Some((bridge, called, _kept));
        command
    };
    crate::passage::lend(&mut started, &session.id);
    let mut child = started
        .current_dir(&cfg.agent.workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| failed(who, format!("il ne démarre pas : {error}")))?;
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
    if let Some(crew) = crew {
        // Its sub-agents know what it read.
        tools.ledger = crew.run.tools.ledger.clone();
    }
    tools.recall(session);
    let from = session.claude.as_ref().map_or(0, |claude| claude.seen);
    let mut talk = Talk {
        host,
        crew,
        unread: Vec::new(),
        from,
        answered: false,
        limited: None,
        cfg,
        who,
        tools,
        turn: Turn::default(),
        started: Default::default(),
        commands: Default::default(),
        agents: Default::default(),
        steps: 0,
        context: 0,
        limits: Some(limits),
        live: Default::default(),
    };
    let request = uuid::Uuid::new_v4().to_string();
    let work = async {
        match held {
            None => talk.hold(session, &request, &text, input, output).await,
            Some((bridge, called, _kept)) => {
                let (input, output, carry) = others::bridged(bridge, (output, input), called);
                others::together(talk.hold(session, &request, &text, input, output), carry).await
            }
        }
    };
    let mut outcome = tokio::select! {
        outcome = work => outcome,
        _ = crate::llm::cancelled(host.cancel_token()) => Err(AgentError::Cancelled),
    };
    if who != Program::ClaudeCode && matches!(&outcome, Err(AgentError::Cancelled)) {
        // Its input is closed: it stops the commands it holds in groups of their own.
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
    }
    if matches!(&outcome, Err(AgentError::Llm(LlmError::Stream(_)))) {
        // It closed without a result: what it wrote on the way out says why.
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
        let errors = errors.lock().unwrap_or_else(|e| e.into_inner());
        let errors = crate::sandbox::decode_output(&errors);
        let why = Some(errors.trim())
            .filter(|text| !text.is_empty())
            .unwrap_or("il s'est arrêté sans répondre.");
        outcome = Err(failed(who, crate::redact::secrets(why)));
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
