//! What an answer says was checked, next to what the journal of the
//! conversation shows: the command, how it ended, what changed since.
//! It tells what a claim rests on, never that the claim is true: a test may
//! pass and look at something else.

mod claims;
mod runs;

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::json;

use crate::sessions::{Message, Session};

use super::{AgentEvent, AgentHost};

use self::claims::Claim;
use self::runs::{Outcome, Run};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Tests,
    Build,
    /// Lint, types, format.
    Analysis,
    /// Seen in a browser.
    Page,
    /// « vérifié », without saying how.
    Look,
    /// « testé », without saying how.
    Tried,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// It ran, it succeeded, and nothing changed since.
    Held,
    /// It succeeded, then files changed.
    Stale,
    Failed,
    /// It ran, and what came of it cannot be read.
    Unclear,
    Missing,
}

/// One kind of check an answer claims, and what the journal has of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Proof {
    pub kind: Kind,
    pub state: State,
    /// The words of the answer.
    pub claim: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// The line of its output that sums it up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// Files changed since.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
    /// Numbers of the claim that no output of the conversation holds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unseen: Vec<String>,
    /// Another check of the same kind, which failed since the last change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// The answer tells of failures itself.
    #[serde(skip)]
    pub admitted: bool,
}

/// Longest claim or command kept.
const SHOWN_CHARS: usize = 160;
/// Most files named as changed since.
const SHOWN_FILES: usize = 3;

/// What `answer` claims, checked against the messages before it. `changes`
/// holds the files changed, each with its time.
fn read(answer: &str, messages: &[Message], changes: &[(i64, String)]) -> Vec<Proof> {
    let acted = messages.iter().any(|message| message.role == "tool");
    let claims = claims::of(answer, acted);
    if claims.is_empty() {
        return Vec::new();
    }
    let runs = runs::of(messages);
    let admitted = claims::admits(answer);
    let proofs = claims
        .into_iter()
        .filter_map(|claim| prove(claim, &runs, changes));
    proofs.map(|proof| Proof { admitted, ..proof }).collect()
}

fn prove(claim: Claim, runs: &[Run], changes: &[(i64, String)]) -> Option<Proof> {
    let kind = claim.kind;
    let since = |run: &Run| changed_after(run, runs, changes);
    let own: Vec<&Run> = runs
        .iter()
        .filter(|run| run.kinds.contains(&kind))
        .collect();
    let fresh: Vec<&Run> = own
        .iter()
        .copied()
        .filter(|run| since(run).is_empty())
        .collect();
    let mut proof = Proof {
        kind,
        state: State::Missing,
        claim: shown(&claim.text),
        command: None,
        said: None,
        changed: Vec::new(),
        unseen: Vec::new(),
        failed: None,
        admitted: false,
    };
    // A claim that does not say how is only told when nothing holds it.
    if matches!(kind, Kind::Look | Kind::Tried) {
        let Some(last) = own.last() else {
            return Some(proof);
        };
        if !fresh.is_empty() {
            return None;
        }
        proof.changed = since(last);
        proof.state = State::Stale;
        return Some(proof);
    }
    // The command it speaks of: by its numbers, then by its name, else the
    // last one that ran on the files as they are.
    let fit = |run: &Run| {
        let counts = claim.about.iter().any(|number| run.counts(number));
        let named = claim
            .tools
            .iter()
            .any(|tool| run.command.contains(tool.as_str()));
        (counts, named, since(run).is_empty())
    };
    let top = own.iter().map(|run| fit(run)).max();
    let among: Vec<&&Run> = own.iter().filter(|run| Some(fit(run)) == top).collect();
    // One that cannot be read leaves the word to a success before it, not to a failure.
    let clear = among
        .iter()
        .rev()
        .find(|run| run.outcome != Outcome::Unclear)
        .filter(|run| run.outcome == Outcome::Passed);
    let best = match among.last() {
        Some(last) if last.outcome == Outcome::Unclear => clear.or(Some(last)),
        last => last,
    };
    let Some(best) = best else {
        // A script of its own may be what it calls a test.
        let script = runs
            .iter()
            .rev()
            .find(|run| run.script && kind == Kind::Tests && since(run).is_empty());
        if let Some(script) = script {
            proof.state = State::Unclear;
            proof.command = Some(shown(&script.command));
        }
        return Some(proof);
    };
    proof.command = Some(shown(&best.command));
    proof.said = best.says(kind).as_deref().map(shown);
    proof.changed = since(best);
    proof.state = match best.outcome {
        Outcome::Failed => State::Failed,
        _ if !proof.changed.is_empty() => State::Stale,
        Outcome::Passed => State::Held,
        Outcome::Unclear => State::Unclear,
    };
    proof.unseen = claim
        .numbers
        .into_iter()
        .filter(|number| !runs.iter().any(|run| run.holds(number)))
        .collect();
    // The same command, run again since, tells the last word.
    let last = |run: &Run| {
        own.iter()
            .rev()
            .find(|other| other.command == run.command)
            .is_some_and(|other| std::ptr::eq(*other, run))
    };
    proof.failed = fresh
        .iter()
        .find(|run| run.outcome == Outcome::Failed && run.command != best.command && last(run))
        .map(|run| shown(&run.command));
    Some(proof)
}

/// Files changed after `run`: what a check writes itself does not count.
fn changed_after(run: &Run, runs: &[Run], changes: &[(i64, String)]) -> Vec<String> {
    let from = if run.apart { run.started } else { run.ended };
    let by_check = |at: i64| {
        runs.iter()
            .any(|run| run.checks() && !run.apart && (run.started..=run.ended).contains(&at))
    };
    let mut names: Vec<String> = Vec::new();
    for (_, name) in changes
        .iter()
        .filter(|(at, _)| *at > from && !by_check(*at))
    {
        if !names.contains(name) && names.len() < SHOWN_FILES {
            names.push(name.clone());
        }
    }
    names
}

fn shown(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (cut, short) = crate::tools::truncate_chars(&line, SHOWN_CHARS);
    if short {
        format!("{}…", cut.trim_end())
    } else {
        cut
    }
}

/// Files whose change makes no test run again.
fn is_text(path: &Path) -> bool {
    let extension = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    [
        "md", "mdx", "txt", "rst", "adoc", "png", "jpg", "jpeg", "gif", "webp", "ico", "pdf",
        "docx", "xlsx", "pptx", "csv", "log",
    ]
    .contains(&extension.as_str())
}

/// The files of the project changed for this conversation, with their times.
fn changes(data_dir: &Path, workspace: &Path, session: &Session) -> Vec<(i64, String)> {
    let since = session
        .messages
        .iter()
        .find(|message| message.role == "tool")
        .map_or(i64::MAX, |message| message.created_at - 86_400_000);
    let inside = |(at, path): (i64, PathBuf)| {
        Some((
            at,
            path.strip_prefix(workspace)
                .ok()?
                .to_string_lossy()
                .replace('\\', "/"),
        ))
    };
    crate::backup::changed_since(data_dir, &session.id, since)
        .into_iter()
        .filter(|(_, path)| !is_text(path))
        .filter_map(inside)
        .collect()
}

/// What the last answer of the conversation claims. None without an answer.
fn of_last(session: &Session, data_dir: &Path, workspace: &Path) -> Vec<Proof> {
    let Some(at) = last_answer(session) else {
        return Vec::new();
    };
    let answer = session.messages[at].content.as_deref().unwrap_or_default();
    // Cheap first: most answers claim nothing.
    if claims::of(answer, true).is_empty() {
        return Vec::new();
    }
    read(
        answer,
        &session.messages[..at],
        &changes(data_dir, workspace, session),
    )
}

fn last_answer(session: &Session) -> Option<usize> {
    let at = session.messages.len().checked_sub(1)?;
    let last = &session.messages[at];
    (last.role == "assistant" && last.tool_calls.is_none() && last.content.is_some()).then_some(at)
}

/// Keeps with the last answer what it rests on, and shows it. Gives what to
/// tell the agent when the journal does not follow.
pub async fn attach(
    host: &dyn AgentHost,
    session: &mut Session,
    data_dir: &Path,
    workspace: &Path,
) -> Option<String> {
    let at = last_answer(session)?;
    let proofs = of_last(session, data_dir, workspace);
    if proofs.is_empty() {
        return None;
    }
    let message = &mut session.messages[at];
    message.meta.get_or_insert_with(|| json!({}))["proofs"] = json!(proofs);
    let message = message.clone();
    host.emit(AgentEvent::Message {
        session_id: session.id.clone(),
        message,
    });
    host.persist(session).await;
    gap(&proofs)
}

fn name_of(kind: Kind) -> &'static str {
    match kind {
        Kind::Tests => "tests",
        Kind::Build => "build",
        Kind::Analysis => "lint ou types",
        Kind::Page => "navigateur",
        Kind::Look => "vérification",
        Kind::Tried => "essai",
    }
}

/// What to tell the agent when its answer claims what the journal does not
/// show. None when it has nothing to do again.
fn gap(proofs: &[Proof]) -> Option<String> {
    let lines: Vec<String> = proofs
        .iter()
        .filter_map(|proof| {
            let command = proof.command.as_deref().unwrap_or_default();
            let changed = proof.changed.join(", ");
            let why = match (proof.state, proof.kind) {
                (State::Held | State::Unclear, _) => return None,
                (State::Failed, _) if proof.admitted => return None,
                (State::Failed, _) => format!("`{command}` a échoué la dernière fois"),
                (State::Stale, Kind::Look | Kind::Tried) => {
                    format!("rien n'a été lancé ni relu depuis la modification de {changed}")
                }
                (State::Stale, _) => {
                    format!("`{command}` date d'avant la modification de {changed}")
                }
                (State::Missing, Kind::Look | Kind::Tried) => "aucune action ne le montre".into(),
                (State::Missing, _) => "aucune commande de ce type dans la conversation".into(),
            };
            Some(format!(
                "- {} (« {} ») : {why}.",
                name_of(proof.kind),
                proof.claim
            ))
        })
        .collect();
    (!lines.is_empty()).then(|| {
        format!(
            "(Agion) Ta réponse annonce une vérification que le journal ne montre pas.\n{}\n\nLance ce qui manque, puis réponds de nouveau en entier. Si tu ne peux pas ou si c'est inutile, réponds de nouveau en disant ce qui n'est pas vérifié.",
            lines.join("\n")
        )
    })
}

#[cfg(test)]
mod tests;
