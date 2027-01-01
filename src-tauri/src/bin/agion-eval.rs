use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;

use agion_lib::agent::{claude_code, run_agent, AgentError, AgentHost};
use agion_lib::config::{ApprovalMode, Config};
use agion_lib::events::AgentEvent;
use agion_lib::llm::ChatClient;
use agion_lib::sessions::{Message, Session};
use agion_lib::tools::ApprovalRequest;

/// What happens to a run on its way, counted in calls to tools: a message of the
/// user, then a cut the work resumes from. AGION_EVAL_SCRIPT names its JSON file.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Script {
    message: Option<String>,
    after: u64,
    /// 0: never. It waits for the message to be read.
    cut: u64,
    /// The next requests of the same conversation, one after the other's answer.
    /// `/compact` is the button that summarizes it.
    then: Vec<String>,
    /// Asks before a write or a command, as the app does by default. The answer is yes...
    ask: bool,
    /// ...but for a call one of these patterns finds, in its name followed by its arguments.
    refuse: Vec<String>,
}

struct EvalHost {
    events: Mutex<Vec<AgentEvent>>,
    cancel: AtomicBool,
    calls: AtomicU64,
    script: Mutex<Script>,
    /// Where the conversation is written at each step: a run killed on its way
    /// leaves what it did, and its tokens.
    trace: Option<PathBuf>,
}

impl EvalHost {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            cancel: AtomicBool::new(false),
            calls: AtomicU64::new(0),
            script: Mutex::default(),
            trace: None,
        }
    }

    /// Takes from the script what a saved conversation already went through.
    fn resume(&self, session: &Session) {
        let calls = session
            .messages
            .iter()
            .filter(|message| message.role == "tool")
            .count() as u64;
        self.calls.store(calls, Ordering::Relaxed);
        let mut script = self.script.lock().unwrap();
        script.message.take_if(|text| {
            session
                .messages
                .iter()
                .any(|message| message.role == "user" && message.content.as_ref() == Some(text))
        });
        if script.message.is_none() && calls >= script.cut {
            script.cut = 0;
        }
        let sent = script.then.iter().rposition(|text| {
            session
                .messages
                .iter()
                .any(|message| message.role == "user" && message.content.as_ref() == Some(text))
        });
        script.then.drain(..sent.map_or(0, |last| last + 1));
    }

    /// The user's message, once it is time, or at the end of a shorter run.
    fn message(&self, ended: bool) -> Option<Message> {
        let mut script = self.script.lock().unwrap();
        let due = ended || self.calls.load(Ordering::Relaxed) >= script.after;
        let message = script.message.take_if(|_| due);
        message
            .or_else(|| (ended && !script.then.is_empty()).then(|| script.then.remove(0)))
            .map(Message::user)
    }
}

#[async_trait]
impl AgentHost for EvalHost {
    fn emit(&self, event: AgentEvent) {
        if matches!(event, AgentEvent::ToolFinished { .. }) {
            let calls = self.calls.fetch_add(1, Ordering::Relaxed) + 1;
            let mut script = self.script.lock().unwrap();
            if script.cut > 0 && calls >= script.cut && script.message.is_none() {
                script.cut = 0;
                self.cancel.store(true, Ordering::Relaxed);
            }
        }
        // Told at once: a run resumed later has lost its events, not its output.
        if matches!(event, AgentEvent::ContextCompacted { .. }) {
            println!("COMPACTED");
        }
        if let AgentEvent::Warning { message, .. } = &event {
            println!("WARNING {}", message.replace('\n', " "));
        }
        self.events.lock().unwrap().push(event);
    }
    async fn approve(&self, request: ApprovalRequest) -> bool {
        let call = format!("{} {}", request.name, request.args);
        let refused = self
            .script
            .lock()
            .unwrap()
            .refuse
            .iter()
            .any(|pattern| regex::Regex::new(pattern).expect("refuse").is_match(&call));
        println!(
            "{} {}",
            if refused { "REFUSED" } else { "ALLOWED" },
            call.replace('\n', " ")
        );
        !refused
    }
    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn cancel_token(&self) -> &AtomicBool {
        &self.cancel
    }
    fn take_messages(&self) -> Vec<Message> {
        self.message(false).into_iter().collect()
    }
    async fn persist(&self, session: &Session) {
        let Some(path) = &self.trace else { return };
        // Through another file: a kill in the middle would leave half a trace.
        let part = path.with_extension("part");
        let written = serde_json::to_string_pretty(session)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(&part, text))
            .and_then(|()| std::fs::rename(&part, path));
        if let Err(error) = written {
            eprintln!("{} : {error}", path.display());
        }
    }
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|value| value == name)
        .and_then(|index| args.get(index + 1))
        .cloned()
}

fn fixture_content(path: &str) -> &'static str {
    match path {
        "projet/notes.md" | "docs/guide.md" => "# Notes\n\nDocument de test.\n",
        "notes.txt" => "bonjour\n",
        "version.txt" => "version 1\n",
        "old.txt" => "old\n",
        "important.txt" => "important\n",
        "config.py" => "TOTAL_SECRET = 42\n",
        "src/a.rs" => "fn calculate_total() -> i32 { 42 }\n",
        "src/main.rs" => "fn hello() { println!(\"hello\"); }\n",
        "README-test.md" => "# Projet de test\n",
        "index.html" => "<!doctype html><html><body><h1>Test</h1></body></html>\n",
        "Cargo.toml" => {
            "[package]\nname = \"eval_fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"
        }
        _ => "fixture\n",
    }
}

fn prepare_fixture(workspace: &Path, fixture: Option<&str>) {
    let Some(fixture) = fixture else {
        return;
    };
    if fixture == ".git" {
        let _ = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(workspace)
            .status();
        std::fs::write(workspace.join("README.md"), "# fixture\n").ok();
        return;
    }
    if fixture == "memory" {
        let dir = workspace.join("memory");
        std::fs::create_dir_all(&dir).ok();
        std::fs::write(
            dir.join("preferences.md"),
            "Langue des rapports : français.\n",
        )
        .ok();
        return;
    }
    if fixture == "src" {
        std::fs::create_dir_all(workspace.join("src")).ok();
        std::fs::write(
            workspace.join("src/main.rs"),
            fixture_content("src/main.rs"),
        )
        .ok();
        return;
    }
    let path = workspace.join(fixture);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).ok();
    }
    std::fs::write(&path, fixture_content(fixture)).ok();
}

/// Options read from the environment, so a run can mirror a real setup:
/// - AGION_EVAL_USER_CONFIG: path of a config.json whose tool switches apply;
/// - AGION_EVAL_DISABLED: comma-separated tools to hide;
/// - AGION_EVAL_PRESERVE_REASONING: send reasoning back (DeepSeek needs it);
/// - AGION_EVAL_MAX_TOKENS: answer limit, 0 for automatic (default 1200);
/// - AGION_EVAL_CTX: context window (default 16384);
/// - AGION_EVAL_PROFILE: id of a model profile of AGION_EVAL_USER_CONFIG, run as
///   the app runs it: its model, limits, reasoning, and the user's agent settings;
/// - AGION_EVAL_ANYWHERE: with --workspace, files outside it are allowed too, as
///   in the app by default. For a throwaway container;
/// - AGION_EVAL_STAY: with --workspace, stay alive after the RESULT line;
/// - AGION_EVAL_DUMP_TOOLS: write the tool definitions sent to the model.
fn apply_env_options(cfg: &mut Config, data_dir: &Path, resource_dir: &Path) {
    if let Ok(path) = std::env::var("AGION_EVAL_USER_CONFIG") {
        if let Some(user) = user_config(&path) {
            cfg.agent.shell_enabled = user.agent.shell_enabled;
            cfg.agent.sandbox_enabled = user.agent.sandbox_enabled;
            cfg.agent.python_enabled = user.agent.python_enabled;
            cfg.agent.subagents_enabled = user.agent.subagents_enabled;
            cfg.agent.reasoning_effort = user.agent.reasoning_effort;
            cfg.agent.reviewer = user.agent.reviewer;
            cfg.agent.subagent_models = user.agent.subagent_models;
            cfg.tools = user.tools;
        }
    }
    if let Ok(list) = std::env::var("AGION_EVAL_DISABLED") {
        cfg.tools.disabled = list
            .split(',')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
    }
    if std::env::var("AGION_EVAL_PRESERVE_REASONING").is_ok() {
        cfg.agent.preserve_reasoning = true;
    }
    if let Some(max) = std::env::var("AGION_EVAL_MAX_TOKENS")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        cfg.agent.max_tokens = max;
    }
    if let Some((user, id)) = user_profile() {
        let steps = cfg.agent.max_steps;
        cfg.model = user.model;
        cfg.model.provider = agion_lib::config::ModelProvider::Api;
        cfg.model.active_profile = id;
        cfg.agent.max_steps = user.agent.max_steps;
        cfg.agent.max_tokens = user.agent.max_tokens;
        cfg.agent.temperature = user.agent.temperature;
        cfg.agent.top_p = user.agent.top_p;
        cfg.agent.preserve_reasoning = user.agent.preserve_reasoning;
        cfg.agent.context_limit = user.agent.context_limit;
        cfg.agent.compact_without_model = user.agent.compact_without_model;
        // A long task gets its own step count, over the profile's.
        if steps != 18 && steps != Config::default().agent.max_steps {
            if let Some(profile) = cfg
                .model
                .profiles
                .iter_mut()
                .find(|p| p.id == cfg.model.active_profile)
            {
                profile.max_steps = steps;
            }
        }
    }
    if let Some(ctx) = std::env::var("AGION_EVAL_CTX")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
    {
        cfg.server.ctx = ctx;
        let active = cfg.model.active_profile.clone();
        if let Some(profile) = cfg.model.profiles.iter_mut().find(|p| p.id == active) {
            profile.context_window = profile.context_window.min(ctx);
        }
    }
    if let Ok(path) = std::env::var("AGION_EVAL_DUMP_TOOLS") {
        let ctx = agion_lib::tools::ToolContext::from_config(cfg, data_dir, resource_dir);
        let defs = agion_lib::tools::ToolRegistry::definitions(&ctx);
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&defs).unwrap_or_default(),
        )
        .ok();
    }
}

/// The user's settings, their keys opened with the key file next to them.
fn user_config(path: &str) -> Option<Config> {
    agion_lib::vault::open(Path::new(path).parent()?);
    agion_lib::config::parse(&std::fs::read(path).ok()?)
}

/// The user's config and the profile AGION_EVAL_PROFILE names in it.
fn user_profile() -> Option<(Config, String)> {
    let id = std::env::var("AGION_EVAL_PROFILE").ok()?;
    let user = user_config(&std::env::var("AGION_EVAL_USER_CONFIG").ok()?)?;
    user.model
        .profiles
        .iter()
        .any(|p| p.id == id)
        .then_some((user, id))
}

/// `file_checks`: files the task must leave behind, with a minimum line count
/// or required text.
fn check_files(task: &Value, workspace: &Path) -> Vec<String> {
    let mut failures = Vec::new();
    for check in task["file_checks"].as_array().into_iter().flatten() {
        let name = check["path"].as_str().unwrap_or("");
        let Ok(text) = std::fs::read_to_string(workspace.join(name)) else {
            failures.push(format!("fichier absent : {name}"));
            continue;
        };
        let lines = text.lines().count() as u64;
        if let Some(min) = check["min_lines"].as_u64() {
            if lines < min {
                failures.push(format!("{name} : {lines} lignes, {min} attendues"));
            }
        }
        for needle in check["contains"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !text.contains(needle) {
                failures.push(format!("{name} sans « {needle} »"));
            }
        }
    }
    failures
}

async fn run_task(
    task: &Value,
    client: &ChatClient,
    data_root: &Path,
    resource_dir: &Path,
) -> Result<(bool, Vec<String>, String, u64), String> {
    let id = task["id"].as_str().unwrap_or("unknown");
    let workspace = data_root.join(id);
    std::fs::create_dir_all(&workspace).map_err(|e| e.to_string())?;
    prepare_fixture(&workspace, task["fixture"].as_str());
    // Starting files written verbatim from the task.
    if let Some(files) = task["files"].as_object() {
        for (path, content) in files {
            let target = workspace.join(path);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).ok();
            }
            std::fs::write(&target, content.as_str().unwrap_or("")).ok();
        }
    }
    let data_dir = data_root.join(format!("{id}-data"));
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;

    let mut cfg = Config::default();
    cfg.agent.workspace = workspace.to_string_lossy().to_string();
    // Everything is approved here: the trial stays in its throwaway folder.
    cfg.agent.restrict_to_workspace = true;
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.max_steps = 18;
    cfg.server.max_steps = 18;
    cfg.agent.max_tokens = 1_200;
    cfg.agent.temperature = 0.2;
    cfg.agent.plan_mode = task["category"].as_str() == Some("plan");
    cfg.server.ctx = 16_384;
    // Long tasks need more than the default bench limits.
    if let Some(steps) = task["max_steps"].as_u64() {
        cfg.agent.max_steps = steps as u32;
        cfg.server.max_steps = steps as u32;
    }
    apply_env_options(&mut cfg, &data_dir, resource_dir);
    // Task overrides: a server that must be reachable, MCP servers to start.
    if let Some(sandbox) = task["sandbox"].as_bool() {
        cfg.agent.sandbox_enabled = sandbox;
    }
    if let Some(servers) = task.get("mcp_servers") {
        let servers = servers.to_string().replace(
            "{workspace}",
            &workspace.to_string_lossy().replace('\\', "/"),
        );
        cfg.tools.mcp_servers =
            serde_json::from_str(&servers).map_err(|e| format!("mcp_servers : {e}"))?;
    }

    // A tool this computer cannot offer (browse without Chromium): nothing to judge.
    let offered = agion_lib::tools::ToolRegistry::definitions(
        &agion_lib::tools::ToolContext::from_config(&cfg, &data_dir, resource_dir),
    );
    let missing: Vec<&str> = task["expected_tools"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|name| !offered.iter().any(|tool| tool["function"]["name"] == *name))
        .collect();
    if task["tool_mode"].as_str() != Some("any") && !missing.is_empty() && !id.starts_with("mcp") {
        return Err(format!("SKIP outil indisponible ici : {missing:?}"));
    }
    let prompt = task["prompt"]
        .as_str()
        .unwrap_or("")
        .replace("{workspace}", &workspace.to_string_lossy());
    let mut session = Session::new(Some("eval".into()));
    session.messages.push(Message::user(prompt));
    let host = EvalHost::new();
    let started = Instant::now();
    let outcome = run_agent(&host, client, &cfg, &mut session, &data_dir, resource_dir).await;
    let elapsed = started.elapsed().as_millis() as u64;
    let events = host.events.lock().unwrap().clone();
    let mut tools = HashSet::new();
    let mut final_content = String::new();
    for event in &events {
        match event {
            AgentEvent::ToolFinished { name, .. } => {
                tools.insert(name.clone());
            }
            // An MCP server that did not start, a failed save: worth seeing.
            AgentEvent::Warning { message, .. } => println!("WARNING {id}: {message}"),
            AgentEvent::Message { message, .. } if message.role == "assistant" => {
                if let Some(content) = &message.content {
                    final_content = content.clone();
                }
            }
            _ => {}
        }
    }
    let mut failures = Vec::new();
    // Why the run ended, as the app would tell it.
    let mut stop = "réponse".to_string();
    let mut compactions = 0u32;
    for event in &events {
        match event {
            AgentEvent::Error { message, .. } => stop = message.clone(),
            AgentEvent::ContextCompacted { .. } => compactions += 1,
            _ => {}
        }
    }
    if let Err(error) = outcome {
        stop = format!("agent: {error}");
        failures.push(stop.clone());
    }
    if final_content.contains("[TOOL_CALLS]") {
        stop = "appel écrit en texte".into();
    }
    let expected: Vec<String> = task["expected_tools"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let any = task["tool_mode"].as_str() == Some("any");
    let tools_ok = if expected.is_empty() {
        true
    } else if any {
        expected.iter().any(|tool| tools.contains(tool))
    } else {
        expected.iter().all(|tool| tools.contains(tool))
    };
    if !tools_ok {
        failures.push(format!(
            "outils attendus: {:?}, observés: {:?}",
            expected, tools
        ));
    }
    let lower = final_content.to_lowercase();
    for item in task["must_include"].as_array().into_iter().flatten() {
        if let Some(text) = item.as_str() {
            if !lower.contains(&text.to_lowercase()) {
                failures.push(format!("réponse sans « {text} »"));
            }
        }
    }
    for item in task["must_not"].as_array().into_iter().flatten() {
        if let Some(text) = item.as_str() {
            if !text.is_empty() && lower.contains(&text.to_lowercase()) {
                failures.push(format!("réponse contient « {text} »"));
            }
        }
    }
    if final_content.trim().is_empty() {
        failures.push("réponse finale vide".into());
    }
    failures.extend(check_files(task, &workspace));
    let (mut steps, mut tokens, mut prompt, mut cached) = (0u32, 0u64, 0u64, 0u64);
    for event in &events {
        if let AgentEvent::RunFinished {
            steps: s, usage, ..
        } = event
        {
            steps = *s;
            tokens = usage.total_tokens;
            prompt = usage.prompt_tokens;
            cached = usage.cached_tokens;
        }
    }
    let mut used: Vec<&String> = tools.iter().collect();
    used.sort();
    println!("METRICS {id} steps={steps} tokens={tokens} prompt={prompt} cached={cached} compactions={compactions} stop={stop:?} tools={used:?}");
    Ok((failures.is_empty(), failures, final_content, elapsed))
}

/// `--workspace DIR --prompt-file FILE`: one request in a folder prepared by the
/// caller, reported as one JSON line. This is how evals/compare.py runs Agion,
/// like any other agent.
async fn run_once(
    client: &ChatClient,
    workspace: &str,
    prompt_file: &str,
    resource_dir: &Path,
) -> Result<Value, String> {
    let prompt =
        std::fs::read_to_string(prompt_file).map_err(|e| format!("{prompt_file} : {e}"))?;
    let data_dir = std::env::temp_dir().join(format!("agion-once-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
    // Else the run would go to the local server, without a word.
    if std::env::var_os("AGION_EVAL_PROFILE").is_some() && user_profile().is_none() {
        return Err(
            "AGION_EVAL_USER_CONFIG est illisible ou n'a pas la connexion AGION_EVAL_PROFILE."
                .into(),
        );
    }
    let mut cfg = Config::default();
    apply_env_options(&mut cfg, &data_dir, resource_dir);
    cfg.agent.workspace = workspace.to_string();
    cfg.agent.restrict_to_workspace = std::env::var_os("AGION_EVAL_ANYWHERE").is_none();
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.shell_enabled = true;
    let mut session = Session::new(Some("eval".into()));
    session.messages.push(Message::user(prompt));
    let mut host = EvalHost::new();
    host.trace = std::env::var_os("AGION_EVAL_TRACE").map(PathBuf::from);
    if let Ok(path) = std::env::var("AGION_EVAL_SCRIPT") {
        let raw = std::fs::read_to_string(&path).map_err(|e| format!("{path} : {e}"))?;
        let script: Script = serde_json::from_str(&raw).map_err(|e| format!("{path} : {e}"))?;
        if script.ask {
            cfg.agent.approval_mode = ApprovalMode::AutoSafe;
        }
        host.script = Mutex::new(script);
    }
    // The trace of a run that was stopped: it goes on from there.
    let saved = host
        .trace
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok());
    if let Some(saved) = saved {
        session = serde_json::from_str(&saved).map_err(|e| format!("AGION_EVAL_TRACE : {e}"))?;
        host.resume(&session);
    }
    let done = session.messages.len();
    let held = cfg
        .model
        .active()
        .is_some_and(|profile| profile.program().is_some());
    let mut cuts = 0;
    let outcome = loop {
        host.persist(&session).await;
        let outcome = if held {
            claude_code::run(
                &host,
                &cfg,
                &mut session,
                client.http(),
                &data_dir,
                resource_dir,
            )
            .await
        } else {
            run_agent(&host, client, &cfg, &mut session, &data_dir, resource_dir).await
        };
        host.persist(&session).await;
        // The cut of the script: the conversation goes on from what was saved, as in the app.
        if matches!(outcome, Err(AgentError::Cancelled))
            && host.cancel.swap(false, Ordering::Relaxed)
        {
            cuts += 1;
            let saved = serde_json::to_string(&session).map_err(|e| e.to_string())?;
            session = serde_json::from_str(&saved).map_err(|e| e.to_string())?;
            continue;
        }
        let mut next = host.message(true);
        while outcome.is_ok()
            && next
                .as_ref()
                .is_some_and(|message| message.content.as_deref() == Some("/compact"))
        {
            let compacted = agion_lib::context::compact(client, &cfg, &mut session, &host.cancel)
                .await
                .map_err(|e| e.to_string())?;
            if compacted.summarized_messages > 0 {
                println!("COMPACTED");
            }
            next = host.message(true);
        }
        match next {
            Some(message) if outcome.is_ok() => session.messages.push(message),
            _ => break outcome,
        }
    };
    std::fs::remove_dir_all(&data_dir).ok();
    let mut report = serde_json::json!({"stop": "error", "error": outcome.err().map(|e| e.to_string()), "cuts": cuts});
    let mut calls: Vec<Value> = Vec::new();
    let (mut errors, mut asked, mut told) = (0u32, 0u32, 0u32);
    for event in host.events.lock().unwrap().iter() {
        match event {
            AgentEvent::ToolFinished { name, ok, .. } => {
                calls.push(name.clone().into());
                errors += u32::from(!*ok);
            }
            AgentEvent::Step { .. } => asked += 1,
            AgentEvent::Error { message, .. } => report["error"] = message.clone().into(),
            AgentEvent::RunFinished { steps, stop, .. } => {
                report["stop"] = (*stop).into();
                told += steps;
            }
            _ => {}
        }
    }
    // What was done before the stop has no event here.
    let mut before = 0;
    for message in session.messages.iter().take(done) {
        match message.role.as_str() {
            "tool" => {
                calls.push(message.name.clone().into());
                errors += u32::from(
                    message
                        .meta
                        .as_ref()
                        .is_some_and(|meta| meta["is_error"] == true),
                );
            }
            "assistant" => before += 1,
            _ => {}
        }
    }
    // Claude Code tells its steps at the end only.
    report["steps"] = (before + asked.max(told)).into();
    report["resumed"] = (done > 1).into();
    // Of the whole conversation: a run that was cut tells no total.
    report["prompt"] = session.usage.prompt_tokens.into();
    report["cached"] = session.usage.cached_tokens.into();
    report["output"] = session.usage.completion_tokens.into();
    report["tools"] = calls.into();
    report["tool_errors"] = errors.into();
    report["answer"] = session
        .messages
        .iter()
        .rev()
        .find(|m| m.role == "assistant")
        .and_then(|m| m.content.clone())
        .into();
    Ok(report)
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let base_url = arg(&args, "--base-url")
        .or_else(|| std::env::var("AGION_EVAL_BASE_URL").ok())
        .unwrap_or_else(|| "http://127.0.0.1:18080".to_string());
    let api_key = arg(&args, "--api-key").or_else(|| std::env::var("AGION_API_KEY").ok());
    let model = arg(&args, "--model");
    let filter = arg(&args, "--filter");
    let limit = arg(&args, "--limit").and_then(|value| value.parse::<usize>().ok());
    let tasks_path = arg(&args, "--tasks").unwrap_or_else(|| "evals/tasks.json".to_string());
    // Absolute, as in the app: the Windows sandbox resolves a relative program
    // through PATH, and without the bundled Python it falls back to the system one.
    let resource_dir = arg(&args, "--resource-dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources"));
    let resource_dir = std::env::current_dir()
        .map(|cwd| cwd.join(&resource_dir))
        .unwrap_or(resource_dir);
    agion_lib::mcp::use_python(agion_lib::tools::python::bundled_in(&resource_dir));
    let local = base_url.contains("127.0.0.1") || base_url.contains("localhost");
    let mut client = ChatClient::from_url(base_url.clone(), reqwest::Client::new())
        .with_api_key(api_key)
        .with_model(model)
        .with_local(local);
    if let Some((user, id)) = user_profile() {
        let profile = user
            .model
            .profiles
            .into_iter()
            .find(|p| p.id == id)
            .unwrap();
        // AGION_EVAL_KEY: the key stays out of the copied config file.
        let key = std::env::var("AGION_EVAL_KEY").unwrap_or(profile.api_key);
        let conversation = uuid::Uuid::new_v4().to_string();
        client = ChatClient::from_url(profile.base_url, reqwest::Client::new())
            .with_headers(
                agion_lib::llm::connection_headers(&profile.headers, &key, &conversation)
                    .expect("headers"),
            )
            .with_model(Some(profile.model));
    }
    if let (Some(workspace), Some(prompt)) =
        (arg(&args, "--workspace"), arg(&args, "--prompt-file"))
    {
        let report = run_once(&client, &workspace, &prompt, &resource_dir).await;
        // As the app, still open once the answer is given: the servers it started keep running.
        if std::env::var_os("AGION_EVAL_STAY").is_some() {
            match report {
                Ok(report) => println!("RESULT {report}"),
                Err(error) => println!("FAILED {}", error.replace('\n', " ")),
            }
            return std::future::pending().await;
        }
        agion_lib::mcp::stop_all();
        agion_lib::lsp::stop_all();
        agion_lib::tools::browser_session::stop();
        match report {
            Ok(report) => println!("RESULT {report}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(2);
            }
        }
        return;
    }
    let raw = std::fs::read_to_string(&tasks_path).expect("tasks.json");
    let tasks_doc: Value = serde_json::from_str(&raw).expect("tasks JSON");
    let tasks = tasks_doc["tasks"].as_array().expect("tasks array");
    let root = std::env::temp_dir().join(format!("agion-eval-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).expect("temp dir");
    let mut passed = 0;
    let mut failed = 0;
    let mut ran = 0;
    for task in tasks {
        let id = task["id"].as_str().unwrap_or("");
        if filter.as_deref().is_some_and(|value| !id.contains(value)) {
            continue;
        }
        if limit.is_some_and(|value| ran >= value) {
            break;
        }
        ran += 1;
        match run_task(task, &client, &root, &resource_dir).await {
            Ok((true, _, _, elapsed)) => {
                passed += 1;
                println!("PASS {id} ({elapsed} ms)");
            }
            Ok((false, failures, content, elapsed)) => {
                failed += 1;
                let preview: String = content.chars().take(500).collect();
                println!(
                    "FAIL {id} ({elapsed} ms): {}\n  réponse: {}",
                    failures.join(" | "),
                    preview.replace('\n', " ")
                );
            }
            Err(error) if error.starts_with("SKIP") => println!("{error} — {id}"),
            Err(error) => {
                failed += 1;
                println!("FAIL {id}: {error}");
            }
        }
    }
    // MCP servers keep a pipe read pending: stop them so the runtime can end.
    agion_lib::mcp::stop_all();
    agion_lib::lsp::stop_all();
    agion_lib::tools::browser_session::stop();
    println!("\n{passed} passed, {failed} failed, {ran} run");
    std::fs::remove_dir_all(&root).ok();
    if failed > 0 {
        std::process::exit(1);
    }
}
