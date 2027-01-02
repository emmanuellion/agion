//! A conversation as it travels between computers, without what is true of one only.
//!
//! Its messages go as they are, but for the paths of the files Agion keeps
//! for it: the data folder of each computer is written as a mark, which the
//! other one replaces with its own.

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::config::Config;
use crate::sessions::{Message, Session, SessionModel};

/// What another version of Agion would read otherwise. A newer one is refused.
const FORMAT: u64 = 1;
/// A part is closed past one of these.
const PART_BYTES: usize = 256 * 1024;
const PART_MESSAGES: usize = 200;
/// True of one computer only.
const LOCAL: [&str; 5] = ["claude", "keep_warm", "warmed_at", "worktree", "draft"];
/// Where Agion keeps the files a conversation shows.
const FOLDERS: [&str; 3] = ["attachments", "images", "previews"];
/// Stands for the data folder, followed by how it was written, then `}`. An
/// `x` there: the text held these very letters.
const MARK: &str = "{agion-data:";

/// A file the conversation shows: `attachments/<id>/<name>`, `images/<name>`
/// or `previews/<folder>/<name>`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Joined {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct Packed {
    /// All but the messages and what belongs to this computer.
    pub session: Value,
    /// The messages, in parts: one more message changes the last part only.
    pub messages: Vec<Vec<u8>>,
    pub files: Vec<Joined>,
    /// SHA-256 of `session` and `messages`: the same content, the same print,
    /// on this computer. Another one has other folders and other connections.
    pub print: String,
}

/// How two copies of one conversation stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    /// The same messages.
    Same,
    /// The first holds all of the second, then more.
    Ahead,
    Behind,
    /// Each holds something the other does not.
    Apart,
}

pub fn sha(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn inside(text: &str) -> String {
    let quoted = serde_json::to_string(text).unwrap_or_default();
    quoted[1..quoted.len() - 1].to_string()
}

/// With `/` and as in a link. Windows takes the first one too, and it is
/// written the same in JSON, in JSON kept in a string, and so on.
fn plain(folder: &Path) -> (String, String) {
    let plain = folder.to_string_lossy().replace('\\', "/");
    let link = plain.replace(' ', "%20");
    (plain, link)
}

/// The ways a folder is written in the JSON of a message. On Windows, also
/// with its own separators, in JSON (`a`), in JSON kept in a string (`b`, the
/// arguments of a tool) or in JSON kept in that one (`c`). The longest first:
/// each is a part of the next.
fn forms(folder: &Path) -> Vec<(char, String)> {
    let (slashes, link) = plain(folder);
    let mut forms = vec![('0', slashes)];
    if link != forms[0].1 {
        forms.push(('l', link));
    }
    let own = folder.to_string_lossy();
    if own.contains('\\') {
        let once = inside(&own);
        let twice = inside(&once);
        forms.push(('c', inside(&twice)));
        forms.push(('b', twice));
        forms.push(('a', once));
    }
    forms.sort_by_key(|(_, text)| std::cmp::Reverse(text.len()));
    forms
}

/// What follows the folder, when it is one of those that travel.
fn leads_to_a_file(rest: &str) -> bool {
    let name = rest.trim_start_matches(['/', '\\']);
    name.len() < rest.len()
        && FOLDERS.iter().any(|folder| {
            name.strip_prefix(folder)
                .is_some_and(|rest| rest.starts_with(['/', '\\']))
        })
}

/// The data folder becomes the mark.
fn mark<'a>(line: &'a str, forms: &[(char, String)]) -> Cow<'a, str> {
    let forms: Vec<_> = forms
        .iter()
        .filter(|(_, text)| line.contains(text))
        .collect();
    if forms.is_empty() && !line.contains(MARK) {
        return Cow::Borrowed(line);
    }
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let next = forms
            .iter()
            .filter_map(|(form, text)| Some((rest.find(text.as_str())?, Some((form, text)))))
            .chain(rest.find(MARK).map(|at| (at, None)))
            // At the same place, the longest: they come in that order.
            .min_by_key(|(at, _)| *at);
        let Some((at, found)) = next else {
            break;
        };
        out.push_str(&rest[..at]);
        match found {
            None => {
                out.push_str(MARK);
                out.push_str("x}");
                rest = &rest[at + MARK.len()..];
            }
            Some((form, text)) => {
                let after = &rest[at + text.len()..];
                if leads_to_a_file(after) {
                    out.push_str(MARK);
                    out.push(*form);
                    out.push('}');
                } else {
                    out.push_str(text);
                }
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The mark becomes the data folder of this computer.
fn unmark<'a>(line: &'a str, folder: &Path) -> Result<Cow<'a, str>, String> {
    if !line.contains(MARK) {
        return Ok(Cow::Borrowed(line));
    }
    let (slashes, link) = plain(folder);
    let own = folder.to_string_lossy();
    let windows = own.contains('\\');
    let mut out = String::with_capacity(line.len() + 64);
    let mut rest = line;
    while let Some(at) = rest.find(MARK) {
        out.push_str(&rest[..at]);
        rest = &rest[at + MARK.len()..];
        let (form, after) = rest.split_once('}').ok_or("marque de dossier illisible")?;
        rest = after;
        let depth = match form {
            "x" => {
                out.push_str(MARK);
                continue;
            }
            "0" => {
                out.push_str(&slashes);
                continue;
            }
            "l" => {
                out.push_str(&link);
                continue;
            }
            "a" => 1,
            "b" => 2,
            "c" => 3,
            _ => return Err("marque de dossier illisible".into()),
        };
        if windows {
            out.push_str(&(0..depth).fold(own.to_string(), |text, _| inside(&text)));
            continue;
        }
        out.push_str(&slashes);
        // Written on Windows: its separators, up to the end of the path.
        let separator = "\\".repeat(1 << depth);
        while let Some(name) = rest.strip_prefix(separator.as_str()) {
            let end = name.find(['\\', '/', '"']).unwrap_or(name.len());
            out.push('/');
            out.push_str(&name[..end]);
            rest = &name[end..];
        }
    }
    out.push_str(rest);
    Ok(Cow::Owned(out))
}

/// Whether a file another computer sent may be written here: in the folder of
/// this conversation, or among the pictures, and nowhere else.
pub fn safe_name(name: &str, session_id: &str) -> bool {
    let parts: Vec<&str> = name.split('/').collect();
    let place = match parts.as_slice() {
        ["attachments", id, _] => *id == session_id,
        ["images", _] | ["previews", _, _] => true,
        _ => false,
    };
    place
        && parts.iter().all(|part| {
            let stem = part.split('.').next().unwrap_or_default();
            let device = ["con", "prn", "aux", "nul"]
                .iter()
                .any(|name| stem.eq_ignore_ascii_case(name))
                || (stem.len() == 4
                    && stem.ends_with(|c: char| c.is_ascii_digit())
                    && ["com", "lpt"]
                        .iter()
                        .any(|name| stem.to_ascii_lowercase().starts_with(name)));
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(['.', ' '])
                && !part.contains(|c: char| c.is_control() || "<>:\"|?*\\".contains(c))
                && part.len() <= 255
                && !device
        })
}

fn is_file(path: &Path) -> bool {
    // Not through a link: it could lead anywhere.
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// The pictures a marked line shows, by their names.
fn shown(line: &str, data_dir: &Path, found: &mut BTreeSet<Joined>) {
    for start in line.split(MARK).skip(1) {
        let Some((form, rest)) = start.split_once('}') else {
            continue;
        };
        let rest = rest.trim_start_matches(['/', '\\']);
        if !rest.starts_with("images") && !rest.starts_with("previews") {
            continue;
        }
        let end = rest.find(['"', '\n', '<', '>']).unwrap_or(rest.len());
        let mut name = rest[..end].trim_end_matches('\\').to_string();
        while name.contains('\\') && name.contains("\\\\") {
            name = name.replace("\\\\", "\\");
        }
        name = name.replace('\\', "/");
        if form == "l" {
            name = name.replace("%20", " ");
        }
        // In a text, more words may follow the path.
        loop {
            let path = data_dir.join(&name);
            if safe_name(&name, "") && is_file(&path) {
                found.insert(Joined { name, path });
                break;
            }
            match name.rfind([')', ' ', ',', ';', '\'', '`', '/']) {
                Some(at) if at > "previews/".len() || name.starts_with("images/") && at > 7 => {
                    name.truncate(at)
                }
                _ => break,
            }
        }
    }
}

fn attached(session_id: &str, data_dir: &Path, found: &mut BTreeSet<Joined>) {
    let Ok(folder) = crate::attachments::dir(data_dir, session_id) else {
        return;
    };
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let name = format!("attachments/{session_id}/{name}");
        if safe_name(&name, session_id) && is_file(&entry.path()) {
            found.insert(Joined {
                name,
                path: entry.path(),
            });
        }
    }
}

fn home() -> Option<PathBuf> {
    dirs::home_dir()
}

fn from_home(path: &str, home: Option<&Path>) -> String {
    let inside = home.and_then(|home| Path::new(path).strip_prefix(home).ok());
    match inside {
        Some(rest) => format!("~/{}", rest.to_string_lossy().replace('\\', "/")),
        None => path.into(),
    }
}

fn to_home(path: &str, home: Option<&Path>) -> String {
    match (path.strip_prefix("~/"), home) {
        (Some(""), Some(home)) => home.to_string_lossy().into(),
        // One folder at a time: with the separators of this computer.
        (Some(rest), Some(home)) => {
            let mut folder = home.to_path_buf();
            folder.extend(rest.split('/').filter(|name| !name.is_empty()));
            folder.to_string_lossy().into()
        }
        _ => path.into(),
    }
}

pub fn pack(session: &Session, data_dir: &Path, cfg: &Config) -> Result<Packed, String> {
    pack_from(session, data_dir, cfg, home().as_deref())
}

fn pack_from(
    session: &Session,
    data_dir: &Path,
    cfg: &Config,
    home: Option<&Path>,
) -> Result<Packed, String> {
    let failed = |error: serde_json::Error| format!("conversation illisible : {error}");
    // Without its messages, which may weigh 50 MB.
    let mut head = serde_json::to_value(Headed(session)).map_err(failed)?;
    let fields = head.as_object_mut().ok_or("conversation illisible")?;
    for name in LOCAL {
        fields.remove(name);
    }
    // A git copy stays on its computer: the project is where it came from.
    let folder = match &session.worktree {
        Some(worktree) => worktree.origin.as_deref(),
        None => session.workspace.as_deref(),
    };
    fields.insert(
        "workspace".into(),
        json!(folder.map(|folder| from_home(folder, home))),
    );
    // What finds the same connection on another computer. No key.
    let connection = session
        .choice
        .as_ref()
        .and_then(|choice| {
            let all = &cfg.model.profiles;
            all.iter().find(|profile| profile.id == choice.profile)
        })
        .map(|profile| json!({"name": profile.name, "base_url": profile.base_url}));
    fields.insert("connection".into(), json!(connection));
    fields.insert("format".into(), json!(FORMAT));

    let forms = forms(data_dir);
    let mut files = BTreeSet::new();
    attached(&session.id, data_dir, &mut files);
    let (mut messages, mut part, mut count) = (Vec::new(), Vec::new(), 0);
    for message in &session.messages {
        let line = serde_json::to_string(message).map_err(failed)?;
        let line = mark(&line, &forms);
        shown(&line, data_dir, &mut files);
        // Closed by what is in it, never by what follows: it stays the same after.
        if count >= PART_MESSAGES || (count > 0 && part.len() + line.len() >= PART_BYTES) {
            messages.push(std::mem::take(&mut part));
            count = 0;
        }
        part.extend_from_slice(line.as_bytes());
        part.push(b'\n');
        count += 1;
    }
    if count > 0 {
        messages.push(part);
    }
    let mut print = Sha256::new();
    // The map of serde_json keeps its keys sorted, or in the order they are
    // written here: the same for the same conversation.
    print.update(serde_json::to_vec(&head).map_err(failed)?);
    for part in &messages {
        print.update(part);
    }
    Ok(Packed {
        session: head,
        messages,
        files: files.into_iter().collect(),
        print: hex(&print.finalize()),
    })
}

/// What changes with the conversation, much faster to compute than its print.
pub fn look(session: &Session) -> String {
    let mut look = Sha256::new();
    look.update(serde_json::to_vec(&Headed(session)).unwrap_or_default());
    for message in &session.messages {
        look.update(&message.id);
        look.update(
            message
                .content
                .as_ref()
                .map_or(0, String::len)
                .to_le_bytes(),
        );
        look.update([u8::from(message.meta.is_some())]);
    }
    hex(&look.finalize())
}

/// A session written without its messages.
struct Headed<'a>(&'a Session);

impl serde::Serialize for Headed<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let all = self.0;
        // Everything but the messages: a clone of the small parts.
        Session {
            messages: Vec::new(),
            id: all.id.clone(),
            title: all.title.clone(),
            model: all.model.clone(),
            compacted_summary: all.compacted_summary.clone(),
            draft: None,
            workspace: all.workspace.clone(),
            worktree: None,
            collection: all.collection.clone(),
            color: all.color.clone(),
            claude: None,
            choice: all.choice.clone(),
            goal: all.goal.clone(),
            comparison: all.comparison.clone(),
            ..*all
        }
        .serialize(serializer)
    }
}

pub fn unpack(
    session: &Value,
    messages: &[Vec<u8>],
    local: Option<&Session>,
    data_dir: &Path,
    cfg: &Config,
) -> Result<Session, String> {
    unpack_to(session, messages, local, data_dir, cfg, home().as_deref())
}

fn unpack_to(
    session: &Value,
    messages: &[Vec<u8>],
    local: Option<&Session>,
    data_dir: &Path,
    cfg: &Config,
    home: Option<&Path>,
) -> Result<Session, String> {
    if session["format"]
        .as_u64()
        .is_none_or(|format| format > FORMAT)
    {
        return Err("Cette conversation vient d'une version plus récente d'Agion. Mets Agion à jour sur cet ordinateur.".into());
    }
    let mut read: Session = serde_json::from_value(session.clone())
        .map_err(|error| format!("conversation reçue illisible : {error}"))?;
    // Names a file here.
    crate::attachments::dir(data_dir, &read.id)?;
    read.messages.clear();
    for part in messages {
        let text = std::str::from_utf8(part).map_err(|_| "message reçu illisible")?;
        for line in text.lines() {
            let line = unmark(line, data_dir)?;
            let message: Message = serde_json::from_str(&line)
                .map_err(|error| format!("message reçu illisible : {error}"))?;
            read.messages.push(message);
        }
    }
    let past = read.messages.len();
    read.summary_through = read.summary_through.min(past);
    read.shortened_through = read.shortened_through.min(past);
    read.workspace = read.workspace.map(|folder| to_home(&folder, home));
    settle_connection(&mut read, &session["connection"], local, cfg);
    read.claude = None;
    (read.worktree, read.draft) = (None, None);
    (read.keep_warm, read.warmed_at) = (false, None);
    if let Some(local) = local {
        read.keep_warm = local.keep_warm;
        read.worktree = local.worktree.clone();
        if local.workspace.is_some() {
            read.workspace = local.workspace.clone();
        }
        // The agent of this computer still knows the first messages: it is told
        // those that came after.
        read.claude = local.claude.clone().filter(|kept| {
            let known = kept.seen.min(local.messages.len());
            kept.seen <= read.messages.len()
                && alike(&local.messages[..known], &read.messages[..known])
                && read.compacted_summary == local.compacted_summary
        });
    }
    Ok(read)
}

/// The same connection as this computer names it, else what it used here.
fn settle_connection(read: &mut Session, from: &Value, local: Option<&Session>, cfg: &Config) {
    let Some(choice) = &mut read.choice else {
        return;
    };
    if choice.is_local() {
        // The file is elsewhere: the one loaded here, if it bears the same name.
        let name = |path: &str| path.rsplit(['/', '\\']).next().map(str::to_lowercase);
        if let Some(here) = cfg
            .model_path
            .as_ref()
            .filter(|here| name(here) == name(&choice.model))
        {
            choice.model = here.clone();
            return;
        }
    }
    let all = &cfg.model.profiles;
    if all.iter().any(|profile| profile.id == choice.profile) {
        return;
    }
    let same_address = |profile: &&crate::config::ApiProfile| {
        from["base_url"].as_str() == Some(profile.base_url.as_str())
    };
    let found = all.iter().filter(same_address).max_by_key(|profile| {
        (
            profile.model == choice.model,
            from["name"].as_str() == Some(profile.name.as_str()),
        )
    });
    if let Some(profile) = found {
        choice.profile = profile.id.clone();
    } else if let Some(own) = local.and_then(|local| local.choice.as_ref()) {
        let known = |own: &&SessionModel| {
            own.is_local() || all.iter().any(|profile| profile.id == own.profile)
        };
        if let Some(own) = Some(own).filter(known) {
            *choice = own.clone();
        }
    }
    // None of them: Agion says so at the next message, and the user picks one.
}

fn alike(one: &[Message], other: &[Message]) -> bool {
    one.len() == other.len() && one.iter().zip(other).all(|(one, other)| same(one, other))
}

/// One message on both sides. What is added to it after (durations, state of a
/// tool) does not make two of it.
fn same(one: &Message, other: &Message) -> bool {
    one.id == other.id
        && one.role == other.role
        && one.tool_call_id == other.tool_call_id
        && text(one) == text(other)
}

/// Its separators and the spaces of its links aside: the path of a file is
/// written otherwise on another computer.
fn text(message: &Message) -> Option<Cow<'_, str>> {
    message.content.as_deref().map(|text| {
        if text.contains(['\\', '/']) {
            Cow::Owned(text.replace("%20", " ").replace(['\\', '/'], ""))
        } else {
            Cow::Borrowed(text)
        }
    })
}

/// Both as they are on this computer.
pub fn relation(one: &Session, other: &Session) -> Relation {
    let (ours, theirs) = (&one.messages, &other.messages);
    let shared = ours.len().min(theirs.len());
    if !alike(&ours[..shared], &theirs[..shared]) {
        return Relation::Apart;
    }
    match ours.len().cmp(&theirs.len()) {
        std::cmp::Ordering::Equal => Relation::Same,
        std::cmp::Ordering::Greater => Relation::Ahead,
        std::cmp::Ordering::Less => Relation::Behind,
    }
}

#[cfg(test)]
mod tests;
