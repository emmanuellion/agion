//! The other agents of this computer: where each is, how it starts, its
//! accounts, models and conversations, and one-off questions.

use super::bridge::{acp, codex, lent, Bridge, Called, Terms};
use super::import::{titled, Found};
use super::*;

/// What a start and a few answers take at most.
const ANSWERS: Duration = Duration::from_secs(40);
/// Names the folder of an account to Codex.
const CODEX_HOME: &str = "CODEX_HOME";

/// How to sign in, for the user.
pub(super) fn sign_in(who: Program) -> &'static str {
    match who {
        Program::ClaudeCode => "Lance « claude » dans un terminal et connecte-toi, puis réessaie.",
        Program::Codex => "Lance « codex login » dans un terminal, puis réessaie.",
        Program::CommandCode => {
            "Lance « cmd login » dans un terminal (« cmdc login » sous Windows), puis réessaie."
        }
        Program::Gemini => {
            "Lance « gemini » dans un terminal et choisis une connexion, puis réessaie."
        }
        Program::OpenCode => "Lance « opencode auth login » dans un terminal, puis réessaie.",
        Program::Cursor => "Lance « cursor-agent login » dans un terminal, puis réessaie.",
    }
}

/// Whether an error is about the account.
pub(super) fn unsigned(error: &str) -> bool {
    let error = error.to_lowercase();
    [
        "authent",
        "api key is missing",
        "not logged",
        "not signed",
        "login",
        "log in",
        "sign in",
        "unauthorized",
    ]
    .iter()
    .any(|sign| error.contains(sign))
}

fn missing(who: Program) -> String {
    format!("{} n'est pas installé sur cet ordinateur.", who.name())
}

/// The program, on the PATH or where installers put it: an application started
/// from the desktop does not always get the PATH of the terminal.
pub(super) fn find(who: Program) -> Option<PathBuf> {
    let names: &[&str] = match who {
        Program::ClaudeCode => return program(),
        Program::Codex => &["codex"],
        // `cmd` is the shell of Windows.
        Program::CommandCode if cfg!(windows) => &["command-code", "commandcode", "cmdc"],
        Program::CommandCode => &["command-code", "commandcode", "cmdc", "cmd"],
        Program::Gemini => &["gemini"],
        Program::OpenCode => &["opencode"],
        Program::Cursor => &["cursor-agent"],
    };
    if cfg!(windows) {
        return names
            .iter()
            .map(|name| crate::mcp::resolve_program(name))
            .find(|found| found.is_file());
    }
    let mut folders: Vec<PathBuf> = std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .collect();
    if let Some(home) = dirs::home_dir() {
        let inside = [
            ".local/bin",
            ".opencode/bin",
            ".npm-global/bin",
            ".bun/bin",
            ".volta/bin",
            "Library/pnpm",
        ];
        folders.extend(inside.map(|folder| home.join(folder)));
        // One folder by version of Node: the latest first.
        let mut nodes: Vec<PathBuf> = std::fs::read_dir(home.join(".nvm/versions/node"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        let version = |path: &PathBuf| -> Vec<u32> {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            name.trim_start_matches('v')
                .split('.')
                .filter_map(|part| part.parse().ok())
                .collect()
        };
        nodes.sort_by_key(|path| std::cmp::Reverse(version(path)));
        folders.extend(nodes.into_iter().map(|node| node.join("bin")));
    }
    folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    folders
        .iter()
        .flat_map(|folder| names.iter().map(|name| folder.join(name)))
        .find(|path| path.is_file())
}

/// The folder of an account as it is kept. Only Codex has several.
pub(super) fn kept_for(who: Program, config_dir: &str) -> String {
    match who {
        Program::ClaudeCode => kept(config_dir),
        Program::Codex => {
            let folder: PathBuf = crate::config::expand_tilde(config_dir)
                .components()
                .collect();
            let default = dirs::home_dir().is_some_and(|home| folder == home.join(".codex"));
            if default {
                String::new()
            } else {
                folder.to_string_lossy().into()
            }
        }
        _ => String::new(),
    }
}

/// The command of an agent, as its account and the rules of Agion want it.
fn start(who: Program, program: &Path, args: &[&str], config_dir: &str, terms: &Terms) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_remove("AGION_API_KEY")
        .kill_on_drop(true);
    // Most are scripts of the Node next to them, which the PATH may not have.
    let known = std::env::var_os("PATH").unwrap_or_default();
    let folders = program
        .parent()
        .map(Path::to_path_buf)
        .into_iter()
        .chain(std::env::split_paths(&known));
    if let Ok(path) = std::env::join_paths(folders) {
        command.env("PATH", path);
    }
    match who {
        Program::Codex => {
            match kept_for(who, config_dir).as_str() {
                "" => command.env_remove(CODEX_HOME),
                folder => command.env(CODEX_HOME, folder),
            };
        }
        Program::OpenCode => {
            let mut rights = if terms.apart {
                json!({"*": "deny"})
            } else {
                json!({"*": "ask", "task": "deny"})
            };
            for (tool, on) in [
                ("bash", terms.shell),
                ("websearch", terms.search),
                ("webfetch", terms.fetch),
            ] {
                if !on {
                    rights[tool] = json!("deny");
                }
            }
            command.env("OPENCODE_PERMISSION", rights.to_string());
            // A mission of a sub-agent is longer than what it waits for.
            if std::env::var_os("OPENCODE_CONFIG_CONTENT").is_none() {
                command.env(
                    "OPENCODE_CONFIG_CONTENT",
                    json!({"experimental": {"mcp_timeout": 7_200_000}}).to_string(),
                );
            }
        }
        // Agion has its own question for a folder.
        Program::Gemini => {
            command.env("GEMINI_CLI_TRUST_WORKSPACE", "true");
        }
        _ => {}
    }
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    #[cfg(unix)]
    command.process_group(0);
    command
}

fn protocol(who: Program) -> &'static str {
    match who {
        Program::Codex => "app-server",
        Program::Gemini => "--acp",
        _ => "acp",
    }
}

/// The command that holds a conversation, and what carries it.
pub(super) struct Held {
    pub(super) command: Command,
    pub(super) bridge: Box<dyn Bridge>,
    pub(super) called: Option<tokio::sync::mpsc::UnboundedReceiver<Called>>,
    /// Kept as long as the run.
    pub(super) _kept: (Option<lent::Lent>, Option<Passing>),
}

/// A file for one run, gone with it.
pub(super) struct Passing(PathBuf);

impl Drop for Passing {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What Gemini must refuse or ask, whatever it was allowed elsewhere. The commands
/// it finds safe still run without a question, so a shell cut off is refused.
fn policy(terms: &Terms) -> std::io::Result<Passing> {
    let mut rules = String::new();
    let mut rule = |tool: &str, decision: &str, modes: &str| {
        rules += &format!(
            "[[rule]]\ntoolName = \"{tool}\"\ndecision = \"{decision}\"\npriority = 900\n{modes}"
        )
    };
    rule("invoke_agent", "deny", "");
    for (tool, on) in [
        ("run_shell_command", terms.shell),
        ("web_fetch", terms.fetch),
        ("google_web_search", terms.search),
    ] {
        if !on {
            rule(tool, "deny", "");
        } else if tool != "google_web_search" {
            // Its plan mode refuses them, which must stay.
            rule(tool, "ask_user", "modes = [\"default\"]\n");
        }
    }
    let path = std::env::temp_dir().join(format!("agion-{}.toml", uuid::Uuid::new_v4()));
    std::fs::write(&path, rules)?;
    Ok(Passing(path))
}

pub(super) async fn hold(
    who: Program,
    program: &Path,
    config_dir: &str,
    terms: Terms,
    folders: &[String],
) -> std::io::Result<Held> {
    let include = format!("--include-directories={}", folders.join(","));
    let mut args = vec![protocol(who)];
    if who == Program::Gemini && !folders.is_empty() {
        args.push(&include);
    }
    let policy = if who == Program::Gemini {
        Some(policy(&terms)?)
    } else {
        None
    };
    let place = policy
        .as_ref()
        .map(|file| format!("--admin-policy={}", file.0.display()));
    args.extend(place.as_deref());
    let command = start(who, program, &args, config_dir, &terms);
    if who == Program::Codex {
        return Ok(Held {
            command,
            bridge: Box::new(codex::Codex::new(terms)),
            called: None,
            _kept: (None, None),
        });
    }
    let (lent, called) = if terms.apart {
        (None, None)
    } else {
        lent::serve()
            .await
            .map(|(lent, called)| (Some(lent), Some(called)))?
    };
    let bridge = Box::new(acp::Acp::new(
        who,
        terms,
        lent.as_ref().map(|lent| lent.url.clone()),
    ));
    Ok(Held {
        command,
        bridge,
        called,
        _kept: (lent, policy),
    })
}

/// Rights and wishes of a run, for an agent other than Claude Code.
pub(super) fn terms(cfg: &Config, resume: Option<&ClaudeSession>, crew: Option<&Crew>) -> Terms {
    Terms {
        folder: cfg.agent.workspace.clone(),
        model: cfg
            .model
            .active()
            .map_or(String::new(), |profile| profile.model.clone()),
        effort: cfg.agent.reasoning_effort.clone(),
        rules: rules(cfg, crew, false),
        resume: resume.map(|kept| (kept.id.clone(), kept.fork)),
        reads_only: cfg.agent.plan_mode,
        held: cfg
            .holds_agents()
            .then(|| cfg.agent.extra_allowed_paths.clone()),
        shell: cfg.agent.shell_enabled,
        search: cfg.tools.search_enabled,
        fetch: cfg.tools.fetch_enabled,
        room: cfg.agent.context_limit,
        apart: false,
    }
}

/// A few requests to an agent, one after the other.
struct Line {
    who: Program,
    input: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    next: u64,
    /// What it told besides its answers.
    notices: Vec<Value>,
    _tree: crate::sandbox::Unfinished,
    _child: tokio::process::Child,
}

impl Line {
    /// Starts it in `folder`, and greets it: what it answers to that.
    async fn open(who: Program, config_dir: &str, folder: &Path) -> Result<(Self, Value), String> {
        let program = find(who).ok_or_else(|| missing(who))?;
        let mut child = start(
            who,
            &program,
            &[protocol(who)],
            config_dir,
            &Terms {
                apart: true,
                ..Default::default()
            },
        )
        .current_dir(folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{} ne démarre pas : {error}", who.name()))?;
        let tree = crate::sandbox::Unfinished::of(&child);
        let (input, output) = (
            child.stdin.take().expect("piped"),
            child.stdout.take().expect("piped"),
        );
        let mut line = Line {
            who,
            input,
            lines: BufReader::new(output).lines(),
            next: 0,
            notices: Vec::new(),
            _tree: tree,
            _child: child,
        };
        let hello = if who == Program::Codex {
            codex::hello_codex()
        } else {
            acp::hello_acp()
        };
        let told = line.ask("initialize", hello).await?;
        if who == Program::Codex {
            let _ = send(&mut line.input, json!({"method": "initialized"})).await;
        }
        Ok((line, told))
    }

    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next += 1;
        let _ = send(
            &mut self.input,
            json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params}),
        )
        .await;
        while let Ok(Some(line)) = self.lines.next_line().await {
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            if value["method"].is_string() {
                if let Some(id) = value.get("id") {
                    let _ = send(&mut self.input, json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "Method not found"}})).await;
                } else {
                    self.notices.push(value);
                }
            } else if value["id"] == self.next {
                return match value["error"]["message"].as_str() {
                    Some(error) => Err(error.into()),
                    None => Ok(value["result"].clone()),
                };
            }
        }
        Err(format!(
            "{} s'est arrêté sans répondre. Mets-le à jour, puis réessaie.",
            self.who.name()
        ))
    }
}

async fn in_time<T>(
    who: Program,
    work: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout(ANSWERS, work)
        .await
        .unwrap_or_else(|_| Err(format!("{} ne répond pas.", who.name())))
}

/// A session of nothing, in a folder of nothing: it tells the models and the account.
async fn probe(who: Program) -> Result<Value, String> {
    let folder = std::env::temp_dir();
    let (mut line, _) = Line::open(who, "", &folder).await?;
    line.ask("session/new", json!({"cwd": folder, "mcpServers": []}))
        .await
}

/// An agent of this computer, with its accounts.
#[derive(Debug, Serialize)]
pub struct Agent {
    pub program: Program,
    pub accounts: Vec<Status>,
    /// Why its accounts could not be read.
    pub error: Option<String>,
}

/// The agents installed on this computer.
pub async fn agents() -> Vec<Agent> {
    let one = |who: Program| async move {
        find(who)?;
        let found = match who {
            Program::ClaudeCode => accounts().await.map(Option::unwrap_or_default),
            _ => {
                let known = futures_util::future::join_all(
                    folders_of(who)
                        .into_iter()
                        .map(|folder| async move { status_of(who, &folder).await }),
                )
                .await;
                let (known, failed): (Vec<_>, Vec<_>) = known.into_iter().partition(Result::is_ok);
                let known: Vec<Status> = known.into_iter().flatten().flatten().collect();
                match failed.into_iter().find_map(Result::err) {
                    Some(error) if known.is_empty() => Err(error),
                    _ => Ok(known),
                }
            }
        };
        let (accounts, error) = found.map_or_else(
            |error| (Vec::new(), Some(error)),
            |accounts| (accounts, None),
        );
        Some(Agent {
            program: who,
            accounts,
            error,
        })
    };
    futures_util::future::join_all(Program::ALL.map(one))
        .await
        .into_iter()
        .flatten()
        .collect()
}

/// The folders of its accounts, the default one first.
fn folders_of(who: Program) -> Vec<String> {
    let mut found = vec![String::new()];
    let Some(home) = dirs::home_dir().filter(|_| who == Program::Codex) else {
        return found;
    };
    let mut others: Vec<PathBuf> = std::env::var_os(CODEX_HOME)
        .map(PathBuf::from)
        .into_iter()
        .collect();
    let beside = std::fs::read_dir(&home).into_iter().flatten().flatten();
    others.extend(
        beside
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".codex-"))
            .map(|entry| entry.path()),
    );
    others.sort();
    for folder in others
        .iter()
        .filter(|folder| folder.join("auth.json").is_file() || folder.join("config.toml").is_file())
    {
        let folder = kept_for(who, &folder.to_string_lossy());
        if !found.contains(&folder) {
            found.push(folder);
        }
    }
    found
}

/// Whether an account is signed in. None: the agent is not installed.
pub async fn status_of(who: Program, config_dir: &str) -> Result<Option<Status>, String> {
    if who == Program::ClaudeCode {
        return status(config_dir).await;
    }
    let Some(program) = find(who) else {
        return Ok(None);
    };
    let config_dir = kept_for(who, config_dir);
    // Codex would not start without it.
    if !config_dir.is_empty() && !Path::new(&config_dir).is_dir() {
        return Err(format!(
            "{config_dir} n'est pas un dossier de cet ordinateur."
        ));
    }
    let known = |signed_in: bool, account: &str| Status {
        config_dir: config_dir.clone(),
        signed_in,
        account: account.into(),
    };
    let found = match who {
        Program::Codex => {
            let told = in_time(who, async {
                let (mut line, _) = Line::open(who, &config_dir, &std::env::temp_dir()).await?;
                line.ask("account/read", json!({})).await
            });
            read_account(&told.await?, &config_dir)
        }
        Program::CommandCode => {
            let command = start(who, &program, &["whoami"], "", &Terms::default());
            let output = crate::sandbox::output_within(command, Duration::from_secs(20))
                .await
                .map_err(|error| format!("{} ne démarre pas : {error}", who.name()))?;
            known(
                output.status.is_some_and(|status| status.success()),
                "compte Command Code",
            )
        }
        // It has free models too: there is always something to answer.
        Program::OpenCode => known(true, "comptes réglés dans OpenCode"),
        _ => match in_time(who, probe(who)).await {
            Ok(_) => known(true, &format!("compte {}", who.name())),
            Err(error) if unsigned(&error) => known(false, ""),
            Err(error) => return Err(error),
        },
    };
    Ok(Some(found))
}

/// Keeps nothing of the account but its kind: no name, no address.
pub(super) fn read_account(told: &Value, config_dir: &str) -> Status {
    let account = &told["account"];
    let plan = account["planType"]
        .as_str()
        .filter(|plan| *plan != "unknown")
        .unwrap_or_default();
    let mut letters = plan.chars();
    let plan = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect::<String>());
    Status {
        config_dir: config_dir.into(),
        signed_in: !account.is_null() || told["requiresOpenaiAuth"] == false,
        account: match (account["type"].as_str(), plan) {
            (Some("chatgpt"), Some(plan)) => format!("abonnement ChatGPT {plan}"),
            (Some("chatgpt"), None) => "compte ChatGPT".into(),
            (Some(_), _) => "clé d'API".into(),
            (None, _) => "service réglé dans Codex".into(),
        },
    }
}

/// The models of an account. Asks the program, not a model: nothing is spent.
pub async fn models_of(who: Program, config_dir: &str) -> Result<ApiProbe, String> {
    if who == Program::ClaudeCode {
        return super::models(config_dir).await;
    }
    let started = Instant::now();
    let mut found = ApiProbe::default();
    if who == Program::Codex {
        let told = in_time(who, async {
            let (mut line, _) = Line::open(who, config_dir, &std::env::temp_dir()).await?;
            line.ask("model/list", json!({"limit": 100})).await
        });
        let told = told.await?;
        let mut all: Vec<&Value> = told["data"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|model| model["hidden"] != true)
            .collect();
        all.sort_by_key(|model| model["isDefault"] != true);
        for model in all {
            let Some(name) = model["model"].as_str().or(model["id"].as_str()) else {
                continue;
            };
            let levels: Vec<Value> = model["supportedReasoningEfforts"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|level| level["reasoningEffort"].clone())
                .collect();
            found
                .efforts
                .insert(name.into(), crate::commands::known_efforts(&levels));
            found.models.push(name.into());
        }
        if found.models.is_empty() {
            return Err("Codex n'a donné aucun model. Mets-le à jour, puis réessaie.".into());
        }
    } else {
        let told = in_time(who, probe(who)).await.map_err(|error| {
            if unsigned(&error) {
                format!("{} n'est pas connecté. {}", who.name(), sign_in(who))
            } else {
                error
            }
        })?;
        let (models, levels) = acp::offered(&told);
        // One that does not let choose: its own settings do.
        found.models = if models.is_empty() {
            vec!["default".into()]
        } else {
            models
        };
        let levels: Vec<Value> = levels.into_iter().map(Value::from).collect();
        // Told for the model at work. With none to set, there is none for the others either.
        let known = if levels.is_empty() {
            found.models.len()
        } else {
            1
        };
        for model in &found.models[..known] {
            found
                .efforts
                .insert(model.clone(), crate::commands::known_efforts(&levels));
        }
    }
    found.latency_ms = started.elapsed().as_millis() as u64;
    Ok(found)
}

/// One question to a model of the account, answered from this text alone: every
/// action is refused, and Codex keeps no conversation of it.
pub(super) async fn ask_other(
    who: Program,
    profile: &ApiProfile,
    rules: &str,
    text: &str,
) -> Result<String, LlmError> {
    let broken =
        |error: std::io::Error| LlmError::Program(who, format!("il ne répond pas : {error}"));
    let program = find(who).ok_or_else(|| {
        LlmError::Program(
            who,
            "le programme n'est pas installé sur cet ordinateur.".into(),
        )
    })?;
    let folder = std::env::temp_dir();
    let terms = Terms {
        folder: folder.to_string_lossy().into(),
        model: profile.model.clone(),
        effort: "low".into(),
        rules: rules.into(),
        reads_only: true,
        apart: true,
        ..Default::default()
    };
    let mut held = hold(who, &program, &profile.config_dir, terms, &[])
        .await
        .map_err(broken)?;
    let mut child = held
        .command
        .current_dir(&folder)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(broken)?;
    let _tree = crate::sandbox::Unfinished::of(&child);
    let streams = (
        BufReader::new(child.stdout.take().expect("piped")),
        child.stdin.take().expect("piped"),
    );
    let (input, output, carry) = bridged(held.bridge, streams, held.called);
    together(question(who, text, input, output), carry).await
}

/// Puts the question in the place of a conversation.
async fn question(
    who: Program,
    text: &str,
    mut input: tokio::io::DuplexStream,
    output: BufReader<tokio::io::DuplexStream>,
) -> Result<String, LlmError> {
    let _ = send(&mut input, hello(false, &[], false)).await;
    let _ = send(&mut input, user_line("question", text)).await;
    let mut lines = output.lines();
    let (mut said, mut until) = (String::new(), None);
    while let Ok(Some(line)) = lines.next_line().await {
        let event: Value = serde_json::from_str(&line).unwrap_or_default();
        match event["type"].as_str().unwrap_or_default() {
            "assistant" => {
                for block in event["message"]["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|block| block["type"] == "text")
                {
                    said = block["text"].as_str().unwrap_or_default().trim().into();
                }
            }
            "control_request" => {
                let refused = json!({"behavior": "deny", "message": "Réponds sans outil, à partir du texte seul."});
                let _ = send(&mut input, answer_line(&event["request_id"], refused)).await;
            }
            "rate_limit_event" if event["rate_limit_info"]["status"] == "rejected" => {
                until = event["rate_limit_info"]["resetsAt"].as_i64()
            }
            "result" if event["is_error"] == true => {
                let why = event["result"].as_str().unwrap_or_default().to_string();
                return Err(if event["limit"] == true {
                    LlmError::Limit {
                        program: who,
                        message: why,
                        until,
                    }
                } else {
                    LlmError::Program(who, why)
                });
            }
            "result" if said.is_empty() => return Err(LlmError::Parse("réponse vide".into())),
            "result" => return Ok(said),
            _ => {}
        }
    }
    Err(LlmError::Program(
        who,
        "il s'est arrêté sans répondre.".into(),
    ))
}

/// Puts a bridge before a program: its input and output as Claude Code's would be,
/// and the work that carries them.
pub(super) fn bridged(
    bridge: Box<dyn Bridge>,
    streams: (impl AsyncBufRead + Unpin, impl AsyncWrite + Unpin),
    called: Option<tokio::sync::mpsc::UnboundedReceiver<Called>>,
) -> (
    tokio::io::DuplexStream,
    BufReader<tokio::io::DuplexStream>,
    impl std::future::Future<Output = ()>,
) {
    let (input, said) = tokio::io::duplex(1 << 16);
    let (tell, output) = tokio::io::duplex(1 << 16);
    (
        input,
        BufReader::new(output),
        super::bridge::carry(bridge, (BufReader::new(said), tell), streams, called),
    )
}

/// Follows an exchange and carries it, and ends both together.
pub(super) async fn together<T>(
    follow: impl std::future::Future<Output = T>,
    carry: impl std::future::Future<Output = ()>,
) -> T {
    let (mut follow, mut carry) = (std::pin::pin!(follow), std::pin::pin!(carry));
    tokio::select! {
        outcome = &mut follow => {
            // Its last answers go out, then its input closes.
            let _ = tokio::time::timeout(Duration::from_secs(2), &mut carry).await;
            outcome
        }
        _ = &mut carry => follow.await,
    }
}

/// The conversations of the agents that can list theirs, but those in `held`:
/// Agion's own.
pub async fn sessions(held: &std::collections::HashSet<String>) -> Vec<Found> {
    let of = |who: Program, folder: String| async move {
        in_time(who, list_of(who, folder)).await.unwrap_or_default()
    };
    let all = [Program::Codex, Program::OpenCode, Program::CommandCode]
        .into_iter()
        .filter(|who| find(*who).is_some());
    let asked = all
        .flat_map(|who| folders_of(who).into_iter().map(move |folder| (who, folder)))
        .map(|(who, folder)| of(who, folder));
    let found = futures_util::future::join_all(asked).await;
    found
        .into_iter()
        .flatten()
        .filter(|session| !held.contains(&session.id))
        .collect()
}

async fn list_of(who: Program, config_dir: String) -> Result<Vec<Found>, String> {
    let (mut line, _) = Line::open(who, &config_dir, &std::env::temp_dir()).await?;
    let told = match who {
        Program::Codex => line.ask("thread/list", json!({"limit": 100})).await?,
        _ => line.ask("session/list", json!({})).await?,
    };
    Ok(read_list(who, &told, &config_dir))
}

pub(super) fn read_list(who: Program, told: &Value, config_dir: &str) -> Vec<Found> {
    // Where Agion asks its own questions.
    let apart = std::env::temp_dir().canonicalize().unwrap_or_default();
    let one = |session: &Value| {
        let text = |field: &str| {
            session[field]
                .as_str()
                .filter(|text| !text.trim().is_empty())
        };
        let (id, title, updated_at) = match who {
            Program::Codex => {
                if session["originator"] == "agion" || !session["parentThreadId"].is_null() {
                    return None;
                }
                (
                    text("id")?,
                    text("name").or(text("preview"))?,
                    session["updatedAt"].as_i64()? * 1000,
                )
            }
            _ => (
                text("sessionId")?,
                text("title")?,
                text("updatedAt")?
                    .parse::<jiff::Timestamp>()
                    .ok()?
                    .as_millisecond(),
            ),
        };
        let folder = text("cwd")?;
        let there = Path::new(folder).canonicalize().unwrap_or_default();
        (there != apart).then(|| Found {
            program: who,
            id: id.into(),
            config_dir: config_dir.into(),
            title: titled(title),
            folder: folder.into(),
            updated_at,
        })
    };
    let list = if who == Program::Codex {
        &told["data"]
    } else {
        &told["sessions"]
    };
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(one)
        .collect()
}

/// Reads one conversation into a new one of Agion. The answer goes to a copy, or
/// to a new one that is told all when the agent makes no copy.
pub async fn read(
    who: Program,
    cfg: &Config,
    id: &str,
    config_dir: &str,
    data_dir: &Path,
    resource_dir: &Path,
) -> Result<Session, String> {
    let config_dir = kept_for(who, config_dir);
    let known = in_time(who, list_of(who, config_dir.clone())).await?;
    let found = known
        .into_iter()
        .find(|session| session.id == id)
        .ok_or_else(|| format!("Cette session {} n'existe plus.", who.name()))?;
    let here = Path::new(&found.folder).is_dir();
    let lines = in_time(who, async {
        let started = if here {
            PathBuf::from(&found.folder)
        } else {
            std::env::temp_dir()
        };
        let (mut line, _) = Line::open(who, &config_dir, &started).await?;
        if who == Program::Codex {
            let told = line
                .ask("thread/read", json!({"threadId": id, "includeTurns": true}))
                .await?;
            let turns = told["thread"]["turns"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            return Ok(turns
                .iter()
                .flat_map(|turn| turn["items"].as_array().into_iter().flatten())
                .flat_map(codex::told_again)
                .collect::<Vec<_>>());
        }
        line.ask(
            "session/load",
            json!({"sessionId": id, "cwd": started, "mcpServers": []}),
        )
        .await?;
        let updates = line
            .notices
            .iter()
            .filter(|notice| notice["method"] == "session/update")
            .map(|notice| &notice["params"]["update"]);
        Ok(acp::told_again(who, updates))
    })
    .await?;
    let mut session = gathered(
        cfg,
        &lines,
        here.then_some(found.folder.as_str()),
        data_dir,
        resource_dir,
    );
    if !session
        .messages
        .iter()
        .any(|message| message.role == "user")
    {
        return Err(format!("Agion ne sait pas lire cette session : le format de {} a peut-être changé. Rien n'a été importé.", who.name()));
    }
    session.title = found.title;
    if here && who != Program::CommandCode {
        session.claude = Some(ClaudeSession {
            id: id.into(),
            agent: kept_as(who).into(),
            seen: session.messages.len(),
            folder: found.folder,
            tokens: 0,
            fork: true,
        });
    }
    if let Some(profile) = cfg.model.profiles.iter().find(|profile| {
        profile.program() == Some(who) && kept_for(who, &profile.config_dir) == config_dir
    }) {
        let mut cfg = cfg.clone();
        cfg.model.provider = crate::config::ModelProvider::Api;
        cfg.model.active_profile = profile.id.clone();
        session.choice = Some(crate::sessions::SessionModel::of(&cfg));
    }
    Ok(session)
}

/// A conversation from the lines of its bridge, as they would have been filed.
pub(super) fn gathered(
    cfg: &Config,
    lines: &[Value],
    folder: Option<&str>,
    data_dir: &Path,
    resource_dir: &Path,
) -> Session {
    let mut cfg = cfg.clone();
    if let Some(folder) = folder {
        cfg.agent.workspace = folder.into();
    }
    let tools = ToolContext::from_config(&cfg, data_dir, resource_dir);
    let mut session = Session::new(None);
    session.workspace = folder.map(str::to_string);
    let blocks = |line: &Value| {
        line["message"]["content"]
            .as_array()
            .cloned()
            .unwrap_or_default()
    };
    let mut results: std::collections::HashMap<String, (Value, Value)> = Default::default();
    for line in lines.iter().filter(|line| line["type"] == "user") {
        for block in blocks(line) {
            results.insert(
                block["tool_use_id"].as_str().unwrap_or_default().into(),
                (block, line["tool_use_result"].clone()),
            );
        }
    }
    for line in lines {
        if line["type"] == "said" {
            session.messages.push(Message::user(
                line["text"].as_str().unwrap_or_default().to_string(),
            ));
        }
        for block in blocks(line).iter().filter(|_| line["type"] == "assistant") {
            if block["type"] == "text" {
                session.messages.push(Message::assistant(
                    block["text"].as_str().map(str::to_string),
                    None,
                    Vec::new(),
                ));
                continue;
            }
            let (name, args) =
                translated(block["name"].as_str().unwrap_or_default(), &block["input"]);
            let call = ToolCall::new(
                block["id"].as_str().unwrap_or_default().into(),
                name.clone(),
                args.to_string(),
            );
            session
                .messages
                .push(Message::assistant(None, None, vec![call.clone()]));
            // Without one, another model would refuse the conversation.
            let (told, details) = results.remove(&call.id).unwrap_or_else(|| {
                (
                    json!({"is_error": true, "content": "Interrompu avant la fin."}),
                    Value::Null,
                )
            });
            let result = result_of(&tools, &name, &args, &told, &details);
            let assessment = assess(&tools, &name, &args);
            let meta = json!({"tool": name, "risk": assessment.risk, "summary": assessment.summary, "args": args, "duration_ms": 0, "is_error": result.is_error});
            session
                .messages
                .push(Message::tool(call.id, name, result.content).with_meta(meta));
        }
    }
    session
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_told_by_its_plan_alone() {
        let told = read_account(
            &json!({"account": {"type": "chatgpt", "email": "a@b.c", "planType": "go"}, "requiresOpenaiAuth": true}),
            "",
        );
        assert_eq!(
            (told.signed_in, told.account.as_str()),
            (true, "abonnement ChatGPT Go")
        );
        assert!(!read_account(&json!({"account": null, "requiresOpenaiAuth": true}), "").signed_in);
        assert!(read_account(&json!({"account": null, "requiresOpenaiAuth": false}), "").signed_in);
    }

    #[test]
    fn only_the_users_own_conversations_are_listed() {
        let thread = |id: &str, more: Value| {
            let mut thread = json!({"id": id, "preview": "Fais une page", "cwd": "/work", "updatedAt": 10, "parentThreadId": null});
            thread
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            thread
        };
        let all = [
            thread("a", json!({})),
            thread("b", json!({"originator": "agion"})),
            thread("c", json!({"parentThreadId": "a"})),
            thread("d", json!({"cwd": std::env::temp_dir()})),
        ];
        let found = read_list(Program::Codex, &json!({"data": all}), "/x");
        assert_eq!(
            found
                .iter()
                .map(|one| (one.id.as_str(), one.updated_at))
                .collect::<Vec<_>>(),
            [("a", 10_000)]
        );
        let found = read_list(
            Program::OpenCode,
            &json!({"sessions": [{"sessionId": "s", "cwd": "/work", "title": "Page", "updatedAt": "1970-01-01T00:00:10Z"}]}),
            "",
        );
        assert_eq!((found[0].id.as_str(), found[0].updated_at), ("s", 10_000));
    }

    #[test]
    fn gemini_is_refused_what_the_settings_cut_off() {
        let file = policy(&Terms {
            shell: false,
            search: true,
            fetch: true,
            ..Default::default()
        })
        .unwrap();
        let path = file.0.clone();
        let rules = std::fs::read_to_string(&path).unwrap();
        let decision = |tool: &str| {
            let rule = rules
                .split("[[rule]]")
                .find(|rule| rule.contains(&format!("toolName = \"{tool}\"\n")))?;
            rule.split_once("decision = \"")?
                .1
                .split('"')
                .next()
                .map(str::to_string)
        };
        assert_eq!(decision("run_shell_command").as_deref(), Some("deny"));
        assert_eq!(decision("web_fetch").as_deref(), Some("ask_user"));
        assert_eq!(decision("google_web_search"), None);
        drop(file);
        assert!(!path.exists());
    }
}
