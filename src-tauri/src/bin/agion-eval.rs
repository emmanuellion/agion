use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use async_trait::async_trait;
use serde_json::Value;

use agion_lib::agent::{run_agent, AgentHost};
use agion_lib::config::{ApprovalMode, Config};
use agion_lib::events::AgentEvent;
use agion_lib::llm::ChatClient;
use agion_lib::sessions::{Message, Session};
use agion_lib::tools::ApprovalRequest;

struct EvalHost {
    events: Mutex<Vec<AgentEvent>>,
    cancel: AtomicBool,
}

impl EvalHost {
    fn new() -> Self {
        Self {
            events: Mutex::new(Vec::new()),
            cancel: AtomicBool::new(false),
        }
    }
}

#[async_trait]
impl AgentHost for EvalHost {
    fn emit(&self, event: AgentEvent) {
        self.events.lock().unwrap().push(event);
    }
    async fn approve(&self, _request: ApprovalRequest) -> bool {
        true
    }
    fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
    fn cancel_token(&self) -> &AtomicBool {
        &self.cancel
    }
    async fn persist(&self, _session: &Session) {}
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
/// - AGION_EVAL_DUMP_TOOLS: write the tool definitions sent to the model.
fn apply_env_options(cfg: &mut Config, data_dir: &Path, resource_dir: &Path) {
    if let Ok(path) = std::env::var("AGION_EVAL_USER_CONFIG") {
        if let Some(user) = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Config>(raw.trim_start_matches('\u{feff}')).ok())
        {
            cfg.agent.shell_enabled = user.agent.shell_enabled;
            cfg.agent.sandbox_enabled = user.agent.sandbox_enabled;
            cfg.agent.python_enabled = user.agent.python_enabled;
            cfg.agent.subagents_enabled = user.agent.subagents_enabled;
            cfg.tools = user.tools;
        }
    }
    if let Ok(list) = std::env::var("AGION_EVAL_DISABLED") {
        cfg.tools.disabled = list.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
    }
    if std::env::var("AGION_EVAL_PRESERVE_REASONING").is_ok() {
        cfg.agent.preserve_reasoning = true;
    }
    if let Some(max) = std::env::var("AGION_EVAL_MAX_TOKENS").ok().and_then(|v| v.parse().ok()) {
        cfg.agent.max_tokens = max;
    }
    if let Ok(path) = std::env::var("AGION_EVAL_DUMP_TOOLS") {
        let ctx = agion_lib::tools::ToolContext::from_config(cfg, data_dir, resource_dir);
        let defs = agion_lib::tools::ToolRegistry::definitions(&ctx);
        std::fs::write(&path, serde_json::to_string_pretty(&defs).unwrap_or_default()).ok();
    }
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
        for needle in check["contains"].as_array().into_iter().flatten().filter_map(Value::as_str) {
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
    cfg.agent.approval_mode = ApprovalMode::AutoAll;
    cfg.agent.max_steps = 18;
    cfg.agent.max_tokens = 1_200;
    cfg.agent.temperature = 0.2;
    cfg.agent.plan_mode = task["category"].as_str() == Some("plan");
    cfg.server.ctx = 16_384;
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
        cfg.tools.mcp_servers = serde_json::from_str(&servers).map_err(|e| format!("mcp_servers : {e}"))?;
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
            AgentEvent::Message { message, .. } if message.role == "assistant" => {
                if let Some(content) = &message.content {
                    final_content = content.clone();
                }
            }
            _ => {}
        }
    }
    let mut failures = Vec::new();
    if let Err(error) = outcome {
        failures.push(format!("agent: {error}"));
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
    let (mut steps, mut tokens) = (0u32, 0u64);
    for event in &events {
        if let AgentEvent::RunFinished { steps: s, usage, .. } = event {
            steps = *s;
            tokens = usage.total_tokens;
        }
    }
    let mut used: Vec<&String> = tools.iter().collect();
    used.sort();
    println!("METRICS {id} steps={steps} tokens={tokens} tools={used:?}");
    Ok((failures.is_empty(), failures, final_content, elapsed))
}

#[tokio::main]
async fn main() {
    // The Windows sandbox probe relaunches this executable and expects an
    // immediate exit 0 (same hook as src/main.rs): without it, evals never
    // see the sandbox.
    if std::env::var_os("SANDBOXRS_PROBE_SELF").is_some() {
        return;
    }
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
    let raw = std::fs::read_to_string(&tasks_path).expect("tasks.json");
    let tasks_doc: Value = serde_json::from_str(&raw).expect("tasks JSON");
    let tasks = tasks_doc["tasks"].as_array().expect("tasks array");
    let local = base_url.contains("127.0.0.1") || base_url.contains("localhost");
    let client = ChatClient::from_url(base_url.clone(), reqwest::Client::new())
        .with_api_key(api_key)
        .with_model(model)
        .with_local(local);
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
            Err(error) => {
                failed += 1;
                println!("FAIL {id}: {error}");
            }
        }
    }
    // MCP servers keep a pipe read pending: stop them so the runtime can end.
    agion_lib::mcp::stop_all();
    println!("\n{passed} passed, {failed} failed, {ran} run");
    std::fs::remove_dir_all(&root).ok();
    if failed > 0 {
        std::process::exit(1);
    }
}
