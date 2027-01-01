//! What an old message becomes once the conversation is long. Always the same
//! between two passes: a request that changes loses the service's prompt cache.

use std::collections::{HashMap, HashSet};

use super::*;

/// What is left of a result, in characters, and the length under which it stays whole.
const SHORT_RESULT: usize = 600;
const LONG_RESULT: usize = 1_400;
/// Results nothing gives back, or that hold instructions still to follow.
const KEPT_WHOLE: [&str; 3] = ["delegate", "ask_user", "load_skill"];

/// An old message as it is sent.
pub(super) struct Cut {
    pub(super) message: Message,
    /// File that keeps what was taken out, and that text. None when the source
    /// read again says more than a copy would.
    pub(super) copy: Option<(PathBuf, String)>,
}

impl Cut {
    /// Its copy may be gone: the message is then sent whole again.
    pub(super) fn holds(&self) -> bool {
        self.copy.as_ref().is_none_or(|(path, _)| path.is_file())
    }
}

/// The messages before `through` that are sent shortened, by index. Only what
/// lies before `through` is looked at: the next steps change nothing.
pub(super) fn cuts(session: &Session, through: usize, folder: &Path) -> HashMap<usize, Cut> {
    let from = session.summary_through.min(through);
    let old = &session.messages[from..through];
    let mut stale = stale_reads(old);
    old.iter()
        .enumerate()
        .filter_map(|(index, message)| {
            let cut = match stale.remove(&index) {
                Some(note) => Cut {
                    message: Message {
                        content: Some(note),
                        ..message.clone()
                    },
                    copy: None,
                },
                None => short_result(message, folder).or_else(|| short_calls(message, folder))?,
            };
            Some((from + index, cut))
        })
        .collect()
}

/// The start and the end of a long result, and where the rest is.
fn short_result(message: &Message, folder: &Path) -> Option<Cut> {
    let name = message
        .name
        .as_deref()
        .filter(|name| message.role == "tool" && !KEPT_WHOLE.contains(name))?;
    let content = message
        .content
        .as_deref()
        .filter(|text| text.len() > LONG_RESULT)?;
    let text = crate::tools::lean::for_model(name, content);
    let length = text.chars().count();
    if length <= LONG_RESULT {
        return None;
    }
    let path = folder.join(format!("result-{}.txt", message.id));
    let content = format!(
        "{}\n\n(Agion) Ancien résultat raccourci : {length} caractères en tout. Si la suite te manque, lis-le en entier avec read_file : {}",
        cut_middle(&text, SHORT_RESULT),
        path.display()
    );
    Some(Cut {
        message: Message {
            content: Some(content),
            ..message.clone()
        },
        copy: Some((path, text)),
    })
}

/// An answer whose calls carry long texts, a file it wrote most often: their
/// start only, and where the rest is.
fn short_calls(message: &Message, folder: &Path) -> Option<Cut> {
    let calls = message
        .tool_calls
        .as_deref()
        .filter(|_| message.role == "assistant")?;
    let length: usize = calls
        .iter()
        .map(|call| call.function.arguments.chars().count())
        .sum();
    if length <= LONG_RESULT {
        return None;
    }
    let path = folder.join(format!("call-{}.txt", message.id));
    let mut short = message.clone();
    if !crate::sessions::shorten_calls(&mut short, &format!("en entier dans {}", path.display())) {
        return None;
    }
    let text = calls.iter().map(readable).collect::<Vec<_>>().join("\n\n");
    Some(Cut {
        message: short,
        copy: Some((path, text)),
    })
}

/// A call as a text to read: its JSON would escape every line of a file.
fn readable(call: &crate::sessions::ToolCall) -> String {
    fn add(out: &mut String, key: &str, value: &Value) {
        let mut each = |name: &str, value: &Value| {
            let key = if key.is_empty() {
                name.to_string()
            } else {
                format!("{key}.{name}")
            };
            add(out, &key, value);
        };
        match value {
            Value::Object(fields) => fields.iter().for_each(|(name, value)| each(name, value)),
            Value::Array(items) => items
                .iter()
                .enumerate()
                .for_each(|(at, value)| each(&at.to_string(), value)),
            Value::String(text) => out.push_str(&format!("\n## {key}\n{text}\n")),
            other => out.push_str(&format!("\n## {key}\n{other}\n")),
        }
    }
    let mut out = format!("# {}\n", call.function.name);
    match serde_json::from_str(&call.function.arguments) {
        Ok(args) => add(&mut out, "", &args),
        Err(_) => out.push_str(&call.function.arguments),
    }
    out
}

/// The files a call that succeeded read or changed.
pub(super) struct Touched {
    pub(super) changed: bool,
    pub(super) paths: Vec<String>,
    /// First and last lines of a read, when it says them.
    lines: Option<(u64, u64)>,
}

pub(super) fn touched(message: &Message) -> Option<Touched> {
    let name = message.name.as_deref().filter(|_| message.role == "tool")?;
    let changed = match name {
        "read_file" => false,
        "write_file" | "edit_file" | "apply_patch" => true,
        _ => return None,
    };
    let whole: Value = serde_json::from_str(message.content.as_deref()?).ok()?;
    if whole["ok"] != true {
        return None;
    }
    let result = &whole["result"];
    // Taken over from another agent, a result does not always name its file.
    let args = message
        .meta
        .as_ref()
        .map_or(&Value::Null, |meta| &meta["args"]);
    let paths: Vec<String> = match result["files"].as_array() {
        Some(files) => files
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        None => result["path"]
            .as_str()
            .or(args["path"].as_str())
            .map(str::to_string)
            .into_iter()
            .collect(),
    };
    let lines = result["start_line"]
        .as_u64()
        .zip(result["end_line"].as_u64());
    (!paths.is_empty()).then_some(Touched {
        changed,
        paths,
        lines,
    })
}

/// Reads that no longer say anything: the file changed since, or the same lines
/// were read again. By index, with the note that replaces each.
fn stale_reads(messages: &[Message]) -> HashMap<usize, String> {
    let mut stale = HashMap::new();
    let mut changed: HashSet<String> = HashSet::new();
    let mut read: HashMap<String, Vec<(u64, u64)>> = HashMap::new();
    // From the last one: what came after a read is then known.
    for (index, message) in messages.iter().enumerate().rev() {
        let Some(touched) = touched(message) else {
            continue;
        };
        if touched.changed {
            changed.extend(touched.paths);
            continue;
        }
        let path = &touched.paths[0];
        let again = touched.lines.is_some_and(|(start, end)| {
            read.get(path).is_some_and(|seen| {
                seen.iter()
                    .any(|(first, last)| *first <= start && end <= *last)
            })
        });
        let why = if again {
            "les mêmes lignes ont été relues plus bas."
        } else if changed.contains(path) {
            "le fichier a changé depuis. Relis-le avec read_file s'il te le faut."
        } else {
            read.entry(path.clone()).or_default().extend(touched.lines);
            continue;
        };
        let note = format!("(Agion) Ancienne lecture de « {path} » retirée : {why}");
        if message
            .content
            .as_ref()
            .is_some_and(|content| content.len() > note.len())
        {
            stale.insert(index, note);
        }
    }
    stale
}
