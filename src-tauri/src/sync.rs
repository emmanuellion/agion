//! Conversations shared between the computers of the user, through a folder of
//! their server. The server only keeps files: nothing of Agion runs there. See
//! docs/SYNCHRO.md.

pub mod link;
pub mod portable;
pub mod store;

use serde::Serialize;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    #[default]
    Off,
    Idle,
    Working,
    /// Agion works as usual, and sends when the server answers again.
    Offline,
    Error,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Status {
    pub phase: Phase,
    /// When everything was last the same on both sides, in milliseconds.
    pub last: Option<i64>,
    pub error: Option<String>,
    /// Conversations that wait to be sent.
    pub waiting: usize,
}

/// What the app holds of the synchronisation.
#[derive(Default)]
pub struct Syncer {}

impl Syncer {
    pub fn status(&self) -> Status {
        Status::default()
    }

    /// The computer a conversation was last written on, when it is another one
    /// and nothing was said here since.
    pub fn from_device(&self, _id: &str) -> Option<String> {
        None
    }

    pub fn continued_here(&self, _id: &str) {}
}
