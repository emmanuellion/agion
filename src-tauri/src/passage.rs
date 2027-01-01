//! The passage to the user's server: closed, unless the user opens it for one
//! conversation and a limited time.

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Open {
    pub session_id: String,
    /// When it closes, in milliseconds.
    pub until: i64,
}

/// Who could use the key without the passage.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct KeyState {
    pub found: bool,
    /// Protected by a passphrase.
    pub encrypted: bool,
    /// Held by the agent of the computer, which gives it to every program.
    pub in_agent: bool,
    /// Its passphrase is in the keychain of macOS.
    pub in_keychain: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub open: Option<Open>,
    pub key: KeyState,
}

/// What a command of this conversation gets in its environment.
pub fn environment(_session_id: &str) -> Option<(&'static str, std::path::PathBuf)> {
    None
}
