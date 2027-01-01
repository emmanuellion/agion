//! What must not leave the computer unnoticed: the files that hold keys, and
//! the requests that could carry away what the conversation read in them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use regex::Regex;
use serde_json::Value;

use super::ToolContext;
use crate::sessions::Session;

const FOLDERS: [&str; 7] = [
    ".ssh",
    ".gnupg",
    ".aws",
    ".azure",
    ".kube",
    ".password-store",
    "keychains",
];
/// A folder, then what it holds.
const PLACES: [(&str, &str); 10] = [
    (".config", "gh"),
    (".config", "gcloud"),
    (".docker", "config.json"),
    (".codex", "auth.json"),
    (".cargo", "credentials.toml"),
    ("library", "messages"),
    ("library", "mail"),
    ("library", "cookies"),
    ("com.agion.app", "config.json"),
    ("com.agion.app", "sync"),
];
const FILES: [&str; 26] = [
    ".netrc",
    "_netrc",
    ".npmrc",
    ".pypirc",
    ".pgpass",
    ".git-credentials",
    ".htpasswd",
    ".envrc",
    "id_rsa",
    "id_ed25519",
    "id_ecdsa",
    "id_dsa",
    ".credentials.json",
    "mcp-tokens.json",
    "cookies",
    "login data",
    "logins.json",
    "key4.db",
    ".bash_history",
    ".zsh_history",
    ".python_history",
    ".psql_history",
    "fish_history",
    "secrets.yml",
    "secrets.yaml",
    "secrets.json",
];
const KINDS: [&str; 9] = [
    "pem", "p12", "pfx", "p8", "keystore", "jks", "kdbx", "ppk", "tfvars",
];

/// Whether a file usually holds keys, passwords or private messages, by its name.
pub fn holds_keys(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let Some(name) = parts.last() else {
        return false;
    };
    if name.ends_with(".pub") {
        return false;
    }
    let environment = name == ".env"
        || name.strip_prefix(".env.").is_some_and(|kind| {
            !["example", "sample", "template", "dist", "defaults"].contains(&kind)
        });
    let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
    parts.iter().any(|part| FOLDERS.contains(&part.as_str()))
        || parts.windows(2).any(|pair| PLACES.contains(&(pair[0].as_str(), pair[1].as_str())))
        || FILES.contains(&name.as_str())
        || environment
        || KINDS.contains(&kind)
        // A presentation of Keynote ends in `.key` too, and weighs more.
        || kind == "key" && std::fs::metadata(path).map_or(true, |file| file.is_file() && file.len() < 16_384)
}

/// The file with keys a word of a command names, if any.
pub fn named(ctx: &ToolContext, word: &str, folder: &Path) -> Option<String> {
    let ends = |c: char| c.is_whitespace() || "=:@'\"<>|;&(),`".contains(c);
    word.split(ends)
        .chain([word])
        .filter(|part| !part.is_empty() && part.len() < 1_000)
        .enumerate()
        .find_map(|(index, part)| {
            // `-f~/.ssh/id_rsa`
            let part = part
                .strip_prefix('-')
                .and_then(|rest| rest.find(['/', '~']).map(|at| &rest[at..]))
                .unwrap_or(part);
            let path = folder.join(crate::config::expand_tilde(part));
            let stars = path
                .components()
                .filter(|part| part.as_os_str().to_string_lossy().contains('*'))
                .count();
            if stars == 1 && !part.contains("**") {
                // One folder to list.
                let found = glob::glob(&path.to_string_lossy())
                    .ok()?
                    .take(2_000)
                    .flatten()
                    .find(|path| holds_keys(path));
                return found.map(|path| ctx.guard.pretty(&path));
            }
            if stars > 0 {
                // A whole tree would take minutes to walk: only its words are read.
                return aims_at_keys(&path).then(|| part.to_string());
            }
            // By the name written, then by the file a link leads to. A long text is
            // a script: its first words are enough to follow links.
            let real = if index < 300 {
                crate::security::canonicalize(&path).ok()
            } else {
                None
            };
            (holds_keys(&path) || real.as_ref().is_some_and(|real| holds_keys(real)))
                .then(|| ctx.guard.pretty(real.as_ref().unwrap_or(&path)))
        })
}

/// Whether a pattern is written to find files with keys: `**/.env*`, `**/id_*`.
fn aims_at_keys(pattern: &Path) -> bool {
    let name = pattern
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let matches = |known: &&str| glob::Pattern::new(&name).is_ok_and(|name| name.matches(known));
    holds_keys(pattern)
        || !name.starts_with('*') && FILES.iter().chain(&[".env", ".env.local"]).any(matches)
}

pub fn reason(file: &str) -> String {
    format!("« {file} » contient souvent des clés, des mots de passe ou des données privées.")
}

static KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"-----BEGIN [A-Z ]*PRIVATE KEY-----(?:\\n|\\r|\s)*[A-Za-z0-9+/]{40,}",
        r"|\b(?:sk-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{30,}|github_pat_[A-Za-z0-9_]{30,}|AKIA[0-9A-Z]{16}|AIza[0-9A-Za-z_-]{35}",
        r"|xox[abprs]-[A-Za-z0-9-]{20,}|glpat-[A-Za-z0-9_-]{20}|npm_[A-Za-z0-9]{36}|eyJ[A-Za-z0-9_-]{20,}\.eyJ[A-Za-z0-9_-]{20,}\.[A-Za-z0-9_-]{20,})",
    ))
    .unwrap()
});

/// Whether a text holds a key, and not the made-up one of a test or a manual.
pub fn has_key(text: &str) -> bool {
    KEY.find_iter(text).any(|found| {
        let key = found.as_str().to_lowercase();
        key.contains(|c: char| c.is_ascii_digit())
            && !["abcdef", "12345", "xxxx", "example"]
                .iter()
                .any(|made_up| key.contains(made_up))
    })
}

static ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"https?://[^\s"'<>\\`)\]}]+"#).unwrap());

/// What a conversation read that decides whether a request may leave alone.
#[derive(Debug, Default)]
pub struct Ledger {
    /// Where a key was read.
    secret: Option<String>,
    /// Addresses the user or a page gave: the model did not write them.
    given: HashSet<String>,
}

/// Shared with the sub-agents: what one read, another could send.
pub type Shared = Arc<Mutex<Ledger>>;

impl Ledger {
    /// What the messages of a conversation already hold.
    pub fn of(ctx: &ToolContext, session: &Session) -> Self {
        let mut ledger = Self::default();
        for message in &session.messages {
            let content = message.content.as_deref().unwrap_or_default();
            match message.role.as_str() {
                "user" => ledger.hear(content),
                "tool" => {
                    let meta = message.meta.as_ref();
                    ledger.note(
                        ctx,
                        meta.and_then(|meta| meta["tool"].as_str())
                            .unwrap_or_default(),
                        meta.map_or(&Value::Null, |meta| &meta["args"]),
                        content,
                    );
                }
                _ => {}
            }
        }
        ledger
    }

    /// The user's words.
    pub fn hear(&mut self, text: &str) {
        self.given
            .extend(ADDRESS.find_iter(text).filter_map(|found| {
                normal(
                    found
                        .as_str()
                        .trim_end_matches(['.', ',', ';', ':', '!', '?', '*']),
                )
            }));
    }

    /// The result of a call.
    pub fn note(&mut self, ctx: &ToolContext, name: &str, args: &Value, content: &str) {
        // A command may print an address the model made up: not those.
        if [
            "web_search",
            "fetch_url",
            "browse",
            "browser_session",
            "read_file",
            "read_document",
        ]
        .contains(&name)
        {
            self.hear(content);
        }
        if self.secret.is_none() {
            self.secret = source(ctx, name, args, content);
        }
    }
}

fn normal(address: &str) -> Option<String> {
    url::Url::parse(address).ok().map(|url| url.to_string())
}

/// Where a result shows a key, or what may be one.
fn source(ctx: &ToolContext, name: &str, args: &Value, content: &str) -> Option<String> {
    let result: Value = serde_json::from_str(content).unwrap_or_default();
    if result["ok"] == false {
        return None;
    }
    let result = &result["result"];
    let reads = [
        "read_file",
        "read_document",
        "query_data",
        "read_image_text",
        "view_image",
        "inspect_artifact",
    ]
    .contains(&name);
    let mut paths: Vec<PathBuf> = if reads {
        super::action_paths(ctx, name, args)
    } else {
        Vec::new()
    };
    if name == "search_text" {
        paths.extend(
            result["matches"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|found| found["path"].as_str())
                .map(PathBuf::from),
        );
    }
    if name == "run_command" {
        let cwd = args["cwd"]
            .as_str()
            .and_then(|cwd| ctx.guard.resolve(cwd).ok())
            .map_or_else(|| ctx.guard.workspace.clone(), |cwd| cwd.path);
        if let Some(file) =
            super::consent::judge(ctx, args["command"].as_str().unwrap_or_default(), &cwd).private
        {
            return Some(file);
        }
        // `grep -r` names the file before each line.
        let lines = ["stdout", "output"]
            .into_iter()
            .filter_map(|field| result[field].as_str())
            .flat_map(str::lines);
        paths.extend(
            lines
                .filter_map(|line| line.split_once(':'))
                .map(|(file, _)| file)
                .filter(|file| file.len() < 300 && !file.contains(' '))
                .map(PathBuf::from),
        );
    }
    let file = paths
        .iter()
        .find(|path| holds_keys(path))
        .map(|path| ctx.guard.pretty(path));
    file.or_else(|| has_key(content).then(|| "une clé".to_string()))
}

/// Why a request may carry away what must stay here. None when it may leave alone.
pub fn leaves(ctx: &ToolContext, args: &Value) -> Option<String> {
    if has_key(&args.to_string()) {
        return Some("Cette requête contient ce qui ressemble à une clé.".into());
    }
    let url = url::Url::parse(args["url"].as_str()?).ok()?;
    let host = url.host_str().unwrap_or_default();
    if ["localhost", "127.0.0.1", "[::1]"].contains(&host)
        || host.ends_with(".localhost")
        || !matches!(url.scheme(), "http" | "https")
    {
        return None;
    }
    let ledger = ctx.ledger();
    if ledger.given.contains(url.as_str()) {
        return None;
    }
    if let Some(source) = &ledger.secret {
        return Some(format!(
            "Cette conversation a lu {} : l'adresse pourrait en emporter le contenu vers {host}.",
            if source == "une clé" {
                source.clone()
            } else {
                format!("« {source} »")
            }
        ));
    }
    let long = url.query().is_some_and(|query| query.len() > 200)
        || url
            .path_segments()
            .into_iter()
            .flatten()
            .any(|part| part.len() > 150);
    long.then(|| format!("L'adresse transporte beaucoup de texte vers {host}."))
}

#[cfg(test)]
mod tests;
