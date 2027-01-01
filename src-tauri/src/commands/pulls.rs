//! Pull requests of the project, read, reviewed and opened from Agion through
//! `gh`, the program of GitHub: it holds the account, Agion never sees a key.

use std::path::Path;

use serde_json::{json, Value};
use tauri::State;

use super::files::program;
use super::sessions::workspace_of;
use crate::state::AppState;

/// Longest diff shown.
const DIFF_CHARS: usize = 400_000;

async fn gh(folder: &Path, args: &[&str], input: Option<&str>) -> Result<String, String> {
    program("gh", folder, args, input, 60).await.map_err(|error| {
        if error.contains("introuvable") {
            return "gh, le programme de GitHub, n'est pas installé. Installe-le (winget install GitHub.cli, ou cli.github.com), lance « gh auth login », puis reviens.".into();
        }
        if error.contains("gh auth login") {
            return "gh n'est pas connecté à ton compte : lance « gh auth login » dans un terminal.".into();
        }
        error
    })
}

pub(crate) async fn gh_json(folder: &Path, args: &[&str]) -> Result<Value, String> {
    serde_json::from_str(&gh(folder, args, None).await?)
        .map_err(|e| format!("réponse de gh illisible : {e}"))
}

/// Open pull requests, and the branch the conversation is on.
#[tauri::command]
pub async fn list_pulls(state: State<'_, AppState>, session_id: String) -> Result<Value, String> {
    let folder = workspace_of(state.inner(), Some(&session_id)).await;
    const FIELDS: &str =
        "number,title,author,headRefName,baseRefName,isDraft,reviewDecision,updatedAt,url";
    let pulls = gh_json(&folder, &["pr", "list", "--limit", "50", "--json", FIELDS]).await?;
    let base = gh_json(&folder, &["repo", "view", "--json", "defaultBranchRef"]).await?;
    let branch = program("git", &folder, &["branch", "--show-current"], None, 10).await?;
    Ok(json!({"pulls": pulls, "branch": branch.trim(), "base": base["defaultBranchRef"]["name"]}))
}

/// One pull request: its text, what was said of it, its changes.
#[tauri::command]
pub async fn read_pull(
    state: State<'_, AppState>,
    session_id: String,
    number: u32,
) -> Result<Value, String> {
    let folder = workspace_of(state.inner(), Some(&session_id)).await;
    let number = number.to_string();
    const FIELDS: &str = "number,title,body,author,headRefName,baseRefName,isDraft,url,comments,reviews,statusCheckRollup";
    let (view, diff) = (
        ["pr", "view", &number, "--json", FIELDS],
        ["pr", "diff", &number],
    );
    let (pull, diff) = tokio::join!(gh_json(&folder, &view), gh(&folder, &diff, None));
    let mut pull = pull?;
    let (diff, cut) = crate::tools::truncate_chars(&diff?, DIFF_CHARS);
    pull["diff"] = json!(diff);
    pull["cut"] = json!(cut);
    Ok(pull)
}

/// Sends the branch of the conversation, then opens its pull request.
#[tauri::command]
pub async fn create_pull(
    state: State<'_, AppState>,
    session_id: String,
    title: String,
    body: String,
    base: String,
    draft: bool,
) -> Result<String, String> {
    let folder = workspace_of(state.inner(), Some(&session_id)).await;
    let title = title.trim();
    if title.is_empty() {
        return Err("Donne un titre à la pull request.".into());
    }
    let branch = program("git", &folder, &["branch", "--show-current"], None, 10).await?;
    let branch = branch.trim();
    if branch.is_empty() || branch == base {
        return Err(format!("Tu es sur « {base} » : crée d'abord une branche, avec une copie git ou « git switch -c »."));
    }
    // gh first: with no account, nothing must have been sent.
    gh(&folder, &["auth", "status"], None).await?;
    program(
        "git",
        &folder,
        &[
            "push",
            "--set-upstream",
            "origin",
            &format!("refs/heads/{branch}"),
        ],
        None,
        120,
    )
    .await?;
    let (title, base, head) = (
        format!("--title={title}"),
        format!("--base={}", base.trim()),
        format!("--head={branch}"),
    );
    let mut args = vec!["pr", "create", &title, "--body-file=-", &head];
    if !base.ends_with('=') {
        args.push(&base);
    }
    if draft {
        args.push("--draft");
    }
    Ok(gh(&folder, &args, Some(&body)).await?.trim().to_string())
}

#[derive(serde::Deserialize)]
pub struct LineNote {
    path: String,
    line: u32,
    /// The line is one that was removed.
    old: bool,
    text: String,
}

/// Publishes a review: `event` is COMMENT, APPROVE or REQUEST_CHANGES.
#[tauri::command]
pub async fn review_pull(
    state: State<'_, AppState>,
    session_id: String,
    number: u32,
    event: String,
    body: String,
    notes: Vec<LineNote>,
) -> Result<(), String> {
    let review = review(&event, &body, &notes)?;
    let folder = workspace_of(state.inner(), Some(&session_id)).await;
    let address = format!("repos/{{owner}}/{{repo}}/pulls/{number}/reviews");
    gh(
        &folder,
        &["api", "--method", "POST", &address, "--input", "-"],
        Some(&review.to_string()),
    )
    .await?;
    Ok(())
}

fn review(event: &str, body: &str, notes: &[LineNote]) -> Result<Value, String> {
    if !matches!(event, "COMMENT" | "APPROVE" | "REQUEST_CHANGES") {
        return Err(format!("avis inconnu : {event}"));
    }
    if event != "APPROVE" && body.trim().is_empty() && notes.is_empty() {
        return Err("Écris un avis, ou une note sur une ligne.".into());
    }
    // GitHub refuses a request for changes without a text of its own.
    let body = if event == "REQUEST_CHANGES" && body.trim().is_empty() {
        "Voir les notes sur les lignes."
    } else {
        body
    };
    let comments: Vec<Value> = notes
        .iter()
        .map(|note| json!({"path": note.path, "line": note.line, "side": if note.old { "LEFT" } else { "RIGHT" }, "body": note.text}))
        .collect();
    Ok(json!({"event": event, "body": body, "comments": comments}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_review_carries_its_notes_and_says_something() {
        let note = LineNote {
            path: "a.rs".into(),
            line: 3,
            old: true,
            text: "Pourquoi ?".into(),
        };
        let sent = review("REQUEST_CHANGES", " ", &[note]).unwrap();
        assert_eq!(
            sent["comments"][0],
            json!({"path": "a.rs", "line": 3, "side": "LEFT", "body": "Pourquoi ?"})
        );
        assert!(!sent["body"].as_str().unwrap().trim().is_empty());
        assert!(review("COMMENT", "", &[]).is_err() && review("MERGE", "x", &[]).is_err());
        assert!(review("APPROVE", "", &[]).is_ok());
    }
}
