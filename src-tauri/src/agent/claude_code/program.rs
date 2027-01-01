//! The claude program: where it is, its status, its models, one-off questions.

use super::*;

/// Names the folder of an account to Claude Code.
pub(super) const CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";

/// The program, where its installers put it: an application started from the
/// desktop does not always get the PATH of the terminal.
pub(super) fn program() -> Option<PathBuf> {
    let found = crate::mcp::resolve_program("claude");
    if found.is_file() {
        return Some(found);
    }
    let name = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    let home = dirs::home_dir()?;
    let mut folders = vec![home.join(".local/bin"), home.join(".claude/local")];
    if cfg!(unix) {
        folders.extend(
            std::env::var_os("PATH")
                .iter()
                .flat_map(std::env::split_paths),
        );
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    folders
        .into_iter()
        .map(|folder| folder.join(name))
        .find(|path| path.is_file())
}

/// The folder of an account as it is kept: empty for the default one. A slash at
/// its end would name another account to Claude Code.
pub(super) fn kept(config_dir: &str) -> String {
    let folder: PathBuf = crate::config::expand_tilde(config_dir)
        .components()
        .collect();
    let default = dirs::home_dir().is_some_and(|home| folder == home.join(".claude"));
    if default {
        String::new()
    } else {
        folder.to_string_lossy().into()
    }
}

/// `config_dir` is the folder of the account, empty for the default one.
pub(super) fn command(program: &Path, args: &[String], config_dir: &str) -> Command {
    let mut command = Command::new(program);
    match kept(config_dir).as_str() {
        // Not named: Claude Code finds no sign-in in its default folder when it is.
        "" => command.env_remove(CONFIG_DIR),
        folder => command.env(CONFIG_DIR, folder),
    };
    // Its own key and sign-in stay as the user set them: only Agion's key is not for it.
    command
        .args(args)
        .env_remove("AGION_API_KEY")
        .kill_on_drop(true);
    // The telemetry the user may have turned on there says who asked: Agion, not their terminal.
    command.env("OTEL_SERVICE_NAME", "agion");
    // Each command starts in the folder of the conversation, where Agion judges it and
    // saves the files it changes. It also ends the failed calls that follow a `cd`.
    command.env("CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR", "1");
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    #[cfg(unix)]
    command.process_group(0);
    command
}

#[derive(Debug, Serialize)]
pub struct Status {
    /// Folder of the account, empty for the default one.
    pub config_dir: String,
    pub signed_in: bool,
    /// What pays for it, in words: a plan or a key.
    pub account: String,
}

/// Claude Code writes this file in each folder it was given for an account.
fn holds_account(folder: &Path) -> bool {
    folder.join(".claude.json").is_file()
}

/// The folders of accounts found on this computer, the default one first: the one
/// the environment names, then `~/.claude-*` and `~/.config/claude*`.
pub(super) fn folders(home: &Path, named: Option<PathBuf>) -> Vec<String> {
    let inside = |folder: PathBuf, start: &str| {
        let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(start))
            .map(|entry| entry.path())
            .collect();
        found.sort();
        found
    };
    let mut found = vec![String::new()];
    let others = named
        .into_iter()
        .chain(inside(home.to_path_buf(), ".claude"))
        .chain(inside(home.join(".config"), "claude"));
    for folder in others.filter(|folder| *folder != home.join(".claude") && holds_account(folder)) {
        let folder = kept(&folder.to_string_lossy());
        if !found.contains(&folder) {
            found.push(folder);
        }
    }
    found
}

/// The accounts of Claude Code on this computer, signed in or not. None: it is
/// not installed.
pub async fn accounts() -> Result<Option<Vec<Status>>, String> {
    let (Some(_), Some(home)) = (program(), dirs::home_dir()) else {
        return Ok(None);
    };
    let folders = folders(&home, std::env::var_os(CONFIG_DIR).map(PathBuf::from));
    let answers = futures_util::future::join_all(folders.iter().map(|folder| status(folder))).await;
    // One folder that cannot be read does not hide the others.
    let (known, failed): (Vec<_>, Vec<_>) = answers.into_iter().partition(Result::is_ok);
    let known: Vec<Status> = known.into_iter().flatten().flatten().collect();
    match failed.into_iter().find_map(Result::err) {
        Some(error) if known.is_empty() => Err(error),
        _ => Ok(Some(known)),
    }
}

/// Whether the account of a folder is signed in. None: Claude Code is not installed.
pub async fn status(config_dir: &str) -> Result<Option<Status>, String> {
    let Some(program) = program() else {
        return Ok(None);
    };
    let config_dir = kept(config_dir);
    // Claude Code would make it one.
    if !config_dir.is_empty() && !holds_account(Path::new(&config_dir)) {
        return Err(format!(
            "{config_dir} n'est pas un dossier de configuration de Claude Code."
        ));
    }
    let command = command(&program, &["auth", "status"].map(String::from), &config_dir);
    let output = crate::sandbox::output_within(command, Duration::from_secs(15))
        .await
        .map_err(|error| format!("Claude Code ne démarre pas : {error}"))?;
    let value: Value = serde_json::from_slice(&output.stdout).map_err(|_| {
        "Claude Code n'a pas dit s'il est connecté. Mets-le à jour, puis réessaie.".to_string()
    })?;
    Ok(Some(Status {
        config_dir,
        ..read_status(&value)
    }))
}

/// Keeps nothing of the account but its kind: no name, no address.
pub(super) fn read_status(value: &Value) -> Status {
    let plan = value["subscriptionType"].as_str().unwrap_or_default();
    let mut letters = plan.chars();
    let plan = letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect::<String>());
    Status {
        config_dir: String::new(),
        signed_in: value["loggedIn"] == true,
        account: match (value["authMethod"].as_str(), plan) {
            (Some("claude.ai"), Some(plan)) => format!("abonnement {plan}"),
            (Some("claude.ai"), None) => "compte Claude".into(),
            _ => "clé d'API".into(),
        },
    }
}

pub(super) fn stream_args() -> Vec<String> {
    [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
    ]
    .map(String::from)
    .to_vec()
}

pub(super) async fn send(
    input: &mut (impl AsyncWrite + Unpin),
    value: Value,
) -> std::io::Result<()> {
    input.write_all(format!("{value}\n").as_bytes()).await?;
    input.flush().await
}

/// The models of the account. Asks the program, not a model: nothing is spent.
pub async fn models(config_dir: &str) -> Result<ApiProbe, String> {
    let program = program().ok_or("Claude Code n'est pas installé sur cet ordinateur.")?;
    let started = Instant::now();
    let mut args = stream_args();
    // Without the user's hooks and servers, which a question should not start.
    args.extend(["--safe-mode", "--no-session-persistence"].map(String::from));
    let answer = async {
        let mut child = command(&program, &args, config_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let _tree = crate::sandbox::Unfinished::of(&child);
        let (mut input, output) = (
            child.stdin.take().expect("piped"),
            child.stdout.take().expect("piped"),
        );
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
    Ok(ApiProbe {
        models,
        efforts: read_efforts(list),
        latency_ms: started.elapsed().as_millis() as u64,
        ..Default::default()
    })
}

/// A model that has not answered such a question by then will not.
pub(super) const APART: Duration = Duration::from_secs(300);

/// One question to a model of the account, answered from this text alone:
/// without tools, the user's settings, or a conversation kept there.
pub async fn ask_apart(
    profile: &ApiProfile,
    rules: &str,
    text: &str,
    cancel: &AtomicBool,
) -> Result<String, LlmError> {
    let who = profile.program().unwrap_or(Program::ClaudeCode);
    if who != Program::ClaudeCode {
        return tokio::select! {
            answer = tokio::time::timeout(APART, others::ask_other(who, profile, rules, text)) => {
                answer.unwrap_or_else(|_| Err(LlmError::Program(who, "il ne répond pas.".into())))
            }
            _ = crate::llm::cancelled(cancel) => Err(LlmError::Cancelled),
        };
    }
    let broken = |error: std::io::Error| {
        LlmError::Program(Program::ClaudeCode, format!("il ne répond pas : {error}"))
    };
    let program = program().ok_or_else(|| {
        LlmError::Program(
            Program::ClaudeCode,
            "le programme n'est pas installé sur cet ordinateur.".into(),
        )
    })?;
    let answer = async {
        let mut child = command(
            &program,
            &apart_args(&profile.model, rules),
            &profile.config_dir,
        )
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
            answer.unwrap_or_else(|_| Err(LlmError::Program(Program::ClaudeCode, "il ne répond pas.".into())))
        }
        _ = crate::llm::cancelled(cancel) => Err(LlmError::Cancelled),
    }
}

pub(super) fn apart_args(model: &str, rules: &str) -> Vec<String> {
    [
        "-p",
        "--output-format",
        "json",
        "--safe-mode",
        "--no-session-persistence",
        "--tools",
        "",
        "--model",
        model,
        "--effort",
        "low",
        "--system-prompt",
        rules,
    ]
    .map(String::from)
    .to_vec()
}

pub(super) fn read_apart(output: &[u8], errors: &[u8]) -> Result<String, LlmError> {
    let Ok(value) = serde_json::from_slice::<Value>(output) else {
        let why = crate::sandbox::decode_output(if errors.is_empty() { output } else { errors });
        return Err(LlmError::Program(
            Program::ClaudeCode,
            crate::redact::excerpt(why.trim(), 500),
        ));
    };
    let text = value["result"].as_str().unwrap_or_default().trim();
    match (value["is_error"] == true, text) {
        (true, "") => Err(LlmError::Program(
            Program::ClaudeCode,
            "il a échoué sans dire pourquoi.".into(),
        )),
        (true, why) => Err(LlmError::Program(Program::ClaudeCode, why.into())),
        (false, "") => Err(LlmError::Parse("réponse vide".into())),
        (false, text) => Ok(text.into()),
    }
}

/// `checked`: its answers are, by a reviewer or against the journal.
pub(super) fn hello(serves: bool, hooks: &[Hook], checked: bool) -> Value {
    let servers: &[&str] = if serves { &[SERVER] } else { &[] };
    let mut request = json!({"subtype": "initialize", "sdkMcpServers": servers});
    // It calls Agion back then, which runs them as for its own loop. In seconds, past those of a hook.
    if hooks.iter().any(|hook| hook.when == HookWhen::Edit) {
        request["hooks"]["PostToolUse"] = json!([{"matcher": "Write|Edit|NotebookEdit", "hookCallbackIds": [ON_EDIT], "timeout": 1200}]);
    }
    if checked || hooks.iter().any(|hook| hook.when == HookWhen::End) {
        request["hooks"]["Stop"] = json!([{"hookCallbackIds": [ON_END], "timeout": 6000}]);
    }
    if hooks.iter().any(|hook| hook.when == HookWhen::Before) {
        request["hooks"]["PreToolUse"] = json!([{"hookCallbackIds": [ON_ACT], "timeout": 1200}]);
    }
    json!({"type": "control_request", "request_id": "agion", "request": request})
}

/// Names to call the models by, that of the account's default first.
pub(super) fn read_models(list: &Value) -> Vec<String> {
    let list = list.as_array().map(Vec::as_slice).unwrap_or_default();
    let default = list
        .iter()
        .find(|model| model["value"] == "default")
        .map(|model| &model["resolvedModel"]);
    let mut named: Vec<&Value> = list
        .iter()
        .filter(|model| model["value"] != "default")
        .collect();
    named.sort_by_key(|model| Some(&model["resolvedModel"]) != default);
    named
        .iter()
        .filter_map(|model| model["value"].as_str().map(str::to_string))
        .collect()
}

/// Levels of effort of each model; none for one that does not take any.
pub(super) fn read_efforts(list: &Value) -> std::collections::HashMap<String, Vec<String>> {
    let levels = |model: &Value| {
        let levels = model["supportedEffortLevels"]
            .as_array()
            .filter(|_| model["supportsEffort"] == true);
        crate::commands::known_efforts(levels.map_or(&[], Vec::as_slice))
    };
    let list = list.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter()
        .filter_map(|model| Some((model["value"].as_str()?.to_string(), levels(model))))
        .collect()
}
