//! Conversations started in Claude Code outside Agion: found in the folder of
//! each account, then read into one of Agion's. Its files are only read. Their
//! format is its own and may change: what does not hold together is refused.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom};

use serde::Deserialize;

use super::*;

/// Read at each end of a file to list it: its folder is at the start, its title near the end.
const HEAD: u64 = 256 * 1024;
const TAIL: u64 = 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct Found {
    pub program: Program,
    pub id: String,
    /// Folder of the account, empty for the default one.
    pub config_dir: String,
    pub title: String,
    /// Folder it worked in.
    pub folder: String,
    pub updated_at: i64,
}

/// The conversations of every account of this computer, the latest first.
pub fn list() -> Vec<Found> {
    let mut found: Vec<Found> = accounts()
        .iter()
        .flat_map(|account| in_account(account))
        .collect();
    found.sort_by_key(|session| std::cmp::Reverse(session.updated_at));
    found
}

/// Their folders, empty for the default one.
pub(crate) fn accounts() -> Vec<String> {
    dirs::home_dir().map_or(Vec::new(), |home| {
        folders(
            &home,
            std::env::var_os(program::CONFIG_DIR).map(PathBuf::from),
        )
    })
}

fn projects(config_dir: &str) -> PathBuf {
    let folder = if config_dir.is_empty() {
        dirs::home_dir().unwrap_or_default().join(".claude")
    } else {
        config_dir.into()
    };
    folder.join("projects")
}

fn files(config_dir: &str) -> Vec<PathBuf> {
    let inside = |folder: &Path| {
        std::fs::read_dir(folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>()
    };
    inside(&projects(config_dir))
        .iter()
        .flat_map(|project| inside(project))
        .filter(|path| path.extension().is_some_and(|kind| kind == "jsonl"))
        .collect()
}

pub(super) fn in_account(config_dir: &str) -> Vec<Found> {
    files(config_dir)
        .iter()
        .filter_map(|path| summary(path, config_dir))
        .collect()
}

/// None: nothing to resume, or a conversation a program holds, such as Agion's own.
fn summary(path: &Path, config_dir: &str) -> Option<Found> {
    let mut file = std::fs::File::open(path).ok()?;
    let about = file.metadata().ok()?;
    let mut head = Vec::new();
    file.by_ref().take(HEAD).read_to_end(&mut head).ok()?;
    let mut tail = Vec::new();
    file.seek(SeekFrom::Start(about.len().saturating_sub(TAIL)))
        .ok()?;
    file.read_to_end(&mut tail).ok()?;
    let lines = |part: &[u8]| -> Vec<Value> {
        String::from_utf8_lossy(part)
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    };
    let (head, tail) = (lines(&head), lines(&tail));
    if head.iter().any(|line| line["entrypoint"] == "sdk-cli") {
        return None;
    }
    let last = |field: &str| {
        tail.iter()
            .rev()
            .chain(head.iter().rev())
            .find_map(|line| line[field].as_str().filter(|text| !text.trim().is_empty()))
    };
    let title = last("customTitle")
        .or_else(|| last("aiTitle"))
        .or_else(|| last("lastPrompt"))?;
    let modified = about
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?;
    Some(Found {
        program: Program::ClaudeCode,
        id: path.file_stem()?.to_str()?.into(),
        config_dir: config_dir.into(),
        title: titled(title),
        folder: folder_of(path, head.iter().filter_map(|line| line["cwd"].as_str()))?,
        updated_at: modified.as_millis() as i64,
    })
}

pub(super) fn titled(text: &str) -> String {
    crate::tools::truncate_chars(&text.split_whitespace().collect::<Vec<_>>().join(" "), 70).0
}

/// The folder a conversation is filed under, the one it is resumed from: it may
/// have moved to others since.
fn folder_of<'a>(path: &Path, mut seen: impl Iterator<Item = &'a str>) -> Option<String> {
    let filed = path.parent()?.file_name()?.to_str()?;
    let first = seen.next()?;
    let named = |folder: &str| {
        folder
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .eq(filed.chars())
    };
    Some(
        if named(first) {
            first
        } else {
            seen.find(|folder| named(folder)).unwrap_or(first)
        }
        .into(),
    )
}

/// What links the lines of a file.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    #[serde(default, rename = "type")]
    kind: String,
    uuid: Option<String>,
    parent_uuid: Option<String>,
    /// Across a summary, where the parent is not named.
    logical_parent_uuid: Option<String>,
    cwd: Option<String>,
    ai_title: Option<String>,
    custom_title: Option<String>,
    message: Option<Answer>,
}

#[derive(Deserialize)]
struct Answer {
    id: Option<String>,
}

/// Reads one conversation into a new one of Agion. The answer goes to a copy.
pub fn read(
    cfg: &Config,
    id: &str,
    config_dir: &str,
    data_dir: &Path,
    resource_dir: &Path,
) -> Result<Session, String> {
    if !accounts().iter().any(|account| account == config_dir) {
        return Err("Ce compte Claude Code n'est plus sur cet ordinateur.".into());
    }
    let path = files(config_dir)
        .into_iter()
        .find(|path| path.file_stem().is_some_and(|name| name == id))
        .ok_or("Cette session Claude Code n'existe plus.")?;
    read_file(cfg, &path, config_dir, data_dir, resource_dir)
}

pub(super) fn read_file(
    cfg: &Config,
    path: &Path,
    config_dir: &str,
    data_dir: &Path,
    resource_dir: &Path,
) -> Result<Session, String> {
    const UNKNOWN: &str = "Agion ne sait pas lire cette session en entier : le format de Claude Code a peut-être changé. Rien n'a été importé.";
    let text = std::fs::read(path).map_err(|error| format!("lecture de la session : {error}"))?;
    let text = String::from_utf8_lossy(&text);
    let mut rows: Vec<(Row, &str)> = Vec::new();
    let mut lines = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .peekable();
    while let Some(line) = lines.next() {
        match serde_json::from_str(line) {
            Ok(row) => rows.push((row, line)),
            // Being written at this moment.
            Err(_) if lines.peek().is_none() => {}
            Err(_) => return Err(UNKNOWN.into()),
        }
    }

    // A message sent again leaves the first one in the file: only the branch of the last holds.
    let places: HashMap<&str, usize> = rows
        .iter()
        .enumerate()
        .filter_map(|(at, (row, _))| Some((row.uuid.as_deref()?, at)))
        .collect();
    let talks = |row: &Row| matches!(row.kind.as_str(), "user" | "assistant");
    let mut kept = HashSet::new();
    let mut broken = false;
    let mut next = rows
        .iter()
        .rposition(|(row, _)| talks(row) && row.uuid.is_some());
    while let Some(at) = next.filter(|at| kept.insert(*at)) {
        let row = &rows[at].0;
        let parent = row
            .parent_uuid
            .as_deref()
            .or(row.logical_parent_uuid.as_deref());
        next = parent.and_then(|parent| places.get(parent).copied());
        broken = parent.is_some() && next.is_none();
    }
    // Calls made together are blocks of one answer, on branches of their own.
    let answer = |row: &Row| row.message.as_ref().and_then(|message| message.id.clone());
    let answers: HashSet<String> = kept.iter().filter_map(|at| answer(&rows[*at].0)).collect();

    let mut tools_cfg = cfg.clone();
    let folder = folder_of(path, rows.iter().filter_map(|(row, _)| row.cwd.as_deref()));
    let folder = folder.filter(|folder| Path::new(folder).is_dir());
    if let Some(folder) = &folder {
        tools_cfg.agent.workspace = folder.clone();
    }
    let tools = ToolContext::from_config(&tools_cfg, data_dir, resource_dir);

    let mut session = Session::new(None);
    let mut told: Vec<(Option<String>, Message)> = Vec::new();
    let mut results: HashMap<String, (Value, Value, i64)> = HashMap::new();
    let mut summary = None;
    let mut tokens = 0;
    for (at, (row, line)) in rows.iter().enumerate() {
        let ours = kept.contains(&at) || answer(row).is_some_and(|id| answers.contains(&id));
        let result = row.kind == "user" && line.contains("\"tool_result\"");
        if !(ours && (talks(row) || row.kind == "attachment") || result) {
            continue;
        }
        let event: Value = serde_json::from_str(line).map_err(|_| UNKNOWN)?;
        let when = event["timestamp"]
            .as_str()
            .and_then(|text| text.parse::<jiff::Timestamp>().ok())
            .map_or(0, |time| time.as_millisecond());
        let content = &event["message"]["content"];
        for block in content
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "tool_result")
        {
            if let Some(id) = block["tool_use_id"].as_str() {
                results.insert(
                    id.into(),
                    (block.clone(), event["toolUseResult"].clone(), when),
                );
            }
        }
        if !ours || event["isSidechain"] == true {
            continue;
        }
        if row.kind == "assistant" {
            if event["isApiErrorMessage"] == true || event["message"]["model"] == "<synthetic>" {
                continue;
            }
            let fields = [
                "input_tokens",
                "cache_read_input_tokens",
                "cache_creation_input_tokens",
            ];
            tokens = fields
                .iter()
                .filter_map(|field| event["message"]["usage"][*field].as_u64())
                .sum::<u64>() as usize;
            let id = answer(row);
            let there = told
                .iter()
                .rposition(|(other, _)| id.is_some() && *other == id);
            let there = there.unwrap_or_else(|| {
                told.push((
                    id,
                    Message {
                        created_at: when,
                        ..Message::assistant(None, None, Vec::new())
                    },
                ));
                told.len() - 1
            });
            let message = &mut told[there].1;
            for block in content.as_array().into_iter().flatten() {
                match block["type"].as_str() {
                    Some("text") => message
                        .content
                        .get_or_insert_default()
                        .push_str(block["text"].as_str().unwrap_or_default()),
                    Some("tool_use") => {
                        let (name, args) =
                            translated(block["name"].as_str().unwrap_or_default(), &block["input"]);
                        let call = ToolCall::new(
                            block["id"].as_str().unwrap_or_default().into(),
                            name,
                            args.to_string(),
                        );
                        message.tool_calls.get_or_insert_default().push(call);
                    }
                    _ => {}
                }
            }
        } else if event["isCompactSummary"] == true {
            summary = Some((written(content), told.len()));
        } else if let Some(text) = asked_by_user(&event) {
            told.push((
                None,
                Message {
                    created_at: when,
                    ..Message::user(text)
                },
            ));
        }
    }
    // Before a summary, a missing part is told by it.
    if (broken && summary.is_none()) || !told.iter().any(|(_, message)| message.role == "user") {
        return Err(UNKNOWN.into());
    }

    let summarized = summary.as_ref().map_or(0, |(_, through)| *through);
    for (at, (_, message)) in told.into_iter().enumerate() {
        if at == summarized {
            session.summary_through = session.messages.len();
        }
        if message.role == "assistant" && message.content.is_none() && message.tool_calls.is_none()
        {
            continue;
        }
        let calls = message.tool_calls.clone().unwrap_or_default();
        let asked = message.created_at;
        session.messages.push(message);
        for call in calls {
            let name = call.function.name;
            let args = parse_tool_args(&call.function.arguments).unwrap_or_default();
            // Without one, another model would refuse the conversation.
            let (block, details, when) = results.remove(&call.id).unwrap_or_else(|| {
                (
                    json!({"is_error": true, "content": "Interrompu avant la fin."}),
                    Value::Null,
                    asked,
                )
            });
            let result = result_of(&tools, &name, &args, &block, &details);
            let assessment = assess(&tools, &name, &args);
            let meta = json!({
                "tool": name, "risk": assessment.risk, "summary": assessment.summary, "args": args,
                "duration_ms": (when - asked).max(0), "is_error": result.is_error,
            });
            session.messages.push(
                Message {
                    created_at: when,
                    ..Message::tool(call.id, name, result.content)
                }
                .with_meta(meta),
            );
        }
    }
    if let Some((text, through)) = summary {
        if through > 0 && session.summary_through == 0 {
            session.summary_through = session.messages.len();
        }
        session.compacted_summary = Some(text);
    }

    let last = |title: fn(&Row) -> Option<&String>| {
        rows.iter()
            .rev()
            .find_map(|(row, _)| title(row).filter(|title| !title.trim().is_empty()))
    };
    match last(|row| row.custom_title.as_ref()).or_else(|| last(|row| row.ai_title.as_ref())) {
        Some(title) => session.title = titled(title),
        None => {
            let first = session
                .messages
                .iter()
                .find(|message| message.role == "user")
                .and_then(|message| message.content.clone());
            session.maybe_set_title(&first.unwrap_or_default());
        }
    }
    session.claude = folder
        .clone()
        .zip(path.file_stem())
        .map(|(folder, id)| ClaudeSession {
            id: id.to_string_lossy().into(),
            agent: String::new(),
            seen: session.messages.len(),
            folder,
            tokens,
            fork: true,
        });
    session.workspace = folder;
    // Its own account goes on with all it read; another one gets what is shown here.
    let profile = cfg.model.profiles.iter().find(|profile| {
        profile.program() == Some(Program::ClaudeCode)
            && program::kept(&profile.config_dir) == config_dir
    });
    if let Some(profile) = profile {
        let mut cfg = cfg.clone();
        cfg.model.provider = crate::config::ModelProvider::Api;
        cfg.model.active_profile = profile.id.clone();
        session.choice = Some(crate::sessions::SessionModel::of(&cfg));
    }
    Ok(session)
}

fn written(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        blocks => {
            let parts = blocks.as_array().into_iter().flatten().filter_map(|block| {
                match block["type"].as_str() {
                    Some("text") => block["text"]
                        .as_str()
                        .filter(|text| !text.starts_with("<system-reminder>")),
                    Some("image") => Some("[image]"),
                    _ => None,
                }
            });
            parts.collect::<Vec<_>>().join("\n")
        }
    }
}

/// What the user wrote, without what Claude Code files as theirs.
fn asked_by_user(event: &Value) -> Option<String> {
    // Written while it worked.
    let text = if event["type"] == "attachment" {
        let sent = &event["attachment"];
        if sent["type"] != "queued_command" || sent["commandMode"] != "prompt" {
            return None;
        }
        written(&sent["prompt"])
    } else {
        written(&event["message"]["content"])
    };
    let text = text.trim();
    let from = event["origin"]["kind"].as_str().unwrap_or("human");
    let told = [
        "<local-command-",
        "<task-notification",
        "[Request interrupted",
    ];
    if event["isMeta"] == true
        || from == "task-notification"
        || text.is_empty()
        || told.iter().any(|start| text.starts_with(start))
    {
        return None;
    }
    // A command of its own: `/name what follows`.
    let field = |name: &str| {
        text.split_once(&format!("<{name}>"))?
            .1
            .split_once(&format!("</{name}>"))
            .map(|(value, _)| value.trim())
    };
    if text.starts_with("<command-") {
        return Some(
            format!(
                "{} {}",
                field("command-name")?,
                field("command-args").unwrap_or_default()
            )
            .trim()
            .into(),
        );
    }
    Some(text.into())
}
