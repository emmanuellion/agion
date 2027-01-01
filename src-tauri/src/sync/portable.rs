//! A conversation as it travels between computers, without what is true of one only.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::Config;
use crate::sessions::Session;

/// A file the conversation shows: `attachments/<name>` or `images/<name>`.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// SHA-256 of `session` and `messages`: the same content, the same print.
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

pub fn pack(_session: &Session, _data_dir: &Path, _cfg: &Config) -> Result<Packed, String> {
    Err("pas encore".into())
}

pub fn unpack(
    _session: &Value,
    _messages: &[Vec<u8>],
    _local: Option<&Session>,
    _data_dir: &Path,
    _cfg: &Config,
) -> Result<Session, String> {
    Err("pas encore".into())
}

pub fn relation(_one: &Session, _other: &Session) -> Relation {
    Relation::Apart
}
