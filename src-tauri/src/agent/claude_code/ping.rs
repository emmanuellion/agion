//! Has Claude Code read a conversation again during a pause, so that the service
//! keeps it in its cache.

use super::*;

const PING: &str = "(Agion) Garde le cache de la conversation. Réponds seulement : ok";
/// An answer of one word that has not come by then will not.
const PATIENCE: Duration = Duration::from_secs(120);

/// Asks for one word at the end of the conversation `claude`, on a copy that is not
/// kept: the conversation does not change, on either side. `cfg` is the one of its
/// last run, since another option could lose the cache.
pub async fn read_again(
    cfg: &Config,
    claude: &ClaudeSession,
    session_id: &str,
    http: &reqwest::Client,
    data_dir: &Path,
    resource_dir: &Path,
) -> Result<Usage, String> {
    let program = program().ok_or("Claude Code n'est pas installé")?;
    read_with(
        &program,
        cfg,
        claude,
        session_id,
        http,
        data_dir,
        resource_dir,
    )
    .await
}

pub(super) async fn read_with(
    program: &Path,
    cfg: &Config,
    claude: &ClaudeSession,
    session_id: &str,
    http: &reqwest::Client,
    data_dir: &Path,
    resource_dir: &Path,
) -> Result<Usage, String> {
    let host = super::super::Nobody;
    let client = ChatClient::from_url(String::new(), http.clone());
    let crew = Crew::new(&host, &client, cfg, session_id, data_dir, resource_dir).await;
    let copy = ClaudeSession {
        fork: true,
        ..claude.clone()
    };
    let mut args = run_args(cfg, Some(&copy), crew.as_ref());
    args.push("--no-session-persistence".into());
    let account = cfg.model.active().map_or("", |profile| &profile.config_dir);
    let mut child = command(program, &args, account)
        .current_dir(&cfg.agent.workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let _tree = crate::sandbox::Unfinished::of(&child);
    let input = child.stdin.take().expect("piped");
    let output = BufReader::new(child.stdout.take().expect("piped"));
    let answer = follow(cfg, crew.as_ref(), data_dir, input, output);
    let usage = tokio::time::timeout(PATIENCE, answer)
        .await
        .map_err(|_| "Claude Code ne répond pas".to_string())??;
    if let Some(profile) = cfg.model.active() {
        crate::usage::record_agent(data_dir, &profile.id, &profile.model, session_id, usage);
    }
    Ok(usage)
}

/// Sends the request and waits for its result. Every action is refused.
async fn follow(
    cfg: &Config,
    crew: Option<&Crew<'_>>,
    data_dir: &Path,
    mut input: impl AsyncWrite + Unpin,
    output: impl AsyncBufRead + Unpin,
) -> Result<Usage, String> {
    let told = |error: std::io::Error| error.to_string();
    // Without the user's hooks of Agion: nothing was done.
    send(&mut input, hello(true, &[], false))
        .await
        .map_err(told)?;
    let id = uuid::Uuid::new_v4().to_string();
    send(&mut input, user_line(&id, PING)).await.map_err(told)?;
    let mut lines = output.lines();
    while let Some(line) = lines.next_line().await.map_err(told)? {
        let event: Value = serde_json::from_str(&line).unwrap_or_default();
        let request = &event["request"];
        match (
            event["type"].as_str().unwrap_or_default(),
            request["subtype"].as_str().unwrap_or_default(),
        ) {
            ("control_request", asked) => {
                let message = &request["message"];
                let answer = match asked {
                    "can_use_tool" => {
                        json!({"behavior": "deny", "message": "Réponds seulement : ok"})
                    }
                    "mcp_message" if message["method"] == "tools/call" => {
                        json!({"mcp_response": call_answer(message, Err("Réponds seulement : ok".into()))})
                    }
                    "mcp_message" => {
                        json!({"mcp_response": tool_server(crew, launches(cfg), &cfg.tools.disabled, message)})
                    }
                    _ => json!({}),
                };
                send(&mut input, answer_line(&event["request_id"], answer))
                    .await
                    .map_err(told)?;
            }
            ("rate_limit_event", _) => {
                let info = &event["rate_limit_info"];
                let told = |at| crate::usage::quota::of_claude(info, at);
                crate::usage::quota::note(data_dir, &cfg.model.active_profile, told);
            }
            ("result", _) if event["is_error"] == true => {
                let why = event["result"].as_str().unwrap_or("échec sans raison");
                return Err(crate::redact::excerpt(why, 300));
            }
            ("result", _) => return Ok(usage_of(&event["usage"])),
            _ => {}
        }
    }
    Err("Claude Code s'est arrêté sans répondre".into())
}
