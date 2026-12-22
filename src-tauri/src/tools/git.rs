use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;

use super::{bool_or, str_or, truncate_chars, u64_or, ToolContext};

const GIT_TIMEOUT: Duration = Duration::from_secs(25);
/// A commit may run the project's hooks (linter, tests).
const WRITE_TIMEOUT: Duration = Duration::from_secs(120);

/// Actions that only look.
pub fn reads(action: &str) -> bool {
    matches!(action, "status" | "diff" | "log" | "branches")
}

fn git() -> tokio::process::Command {
    let mut command = tokio::process::Command::new("git");
    command.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    command
}

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let action = str_or(args, "action", "status").to_ascii_lowercase();
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier git n'existe pas".into());
    }
    if !reads(&action) {
        return write(ctx, args, &action, &cwd.path).await;
    }
    let mut command = git();
    // A repository's own config can name programs git runs on status or diff.
    // Reading must never execute anything.
    command
        .arg("-C")
        .arg(&cwd.path)
        .args(["-c", "core.fsmonitor=false", "-c", "log.showSignature=false"]);
    // An empty command disables the filter; required=false keeps git going.
    // Through GIT_CONFIG_KEY_<n>, not -c: a name may contain `=`, which -c
    // would split on. Set explicitly, so inherited entries are replaced.
    let mut overrides = Vec::new();
    for name in repo_filters(&cwd.path).await? {
        for key in ["clean", "smudge", "process"] {
            overrides.push((format!("filter.{name}.{key}"), ""));
        }
        overrides.push((format!("filter.{name}.required"), "false"));
    }
    command.env("GIT_CONFIG_COUNT", overrides.len().to_string());
    for (i, (key, value)) in overrides.iter().enumerate() {
        command
            .env(format!("GIT_CONFIG_KEY_{i}"), key)
            .env(format!("GIT_CONFIG_VALUE_{i}"), value);
    }
    match action.as_str() {
        "status" => {
            // Submodules have configs (and filters) of their own.
            command.args(["status", "--short", "--branch", "--ignore-submodules=all"]);
        }
        "diff" => {
            command.args([
                "diff",
                "--stat",
                "--patch",
                "--no-ext-diff",
                "--no-textconv",
                "--ignore-submodules=all",
            ]);
            if bool_or(args, "staged", false) {
                command.arg("--staged");
            }
        }
        "log" => {
            command.args(["log", "--oneline", "--decorate", "-n"]);
            command.arg(u64_or(args, "limit", 20).clamp(1, 100).to_string());
        }
        _ => {
            command.args(["branch", "--all", "--verbose", "--no-abbrev"]);
        }
    }
    command
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("GIT_OPTIONAL_LOCKS", "0");

    let output = tokio::time::timeout(GIT_TIMEOUT, command.output())
        .await
        .map_err(|_| "git a dépassé le délai".to_string())?
        .map_err(|e| format!("git introuvable ou impossible à lancer : {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        return Err(format!(
            "git {} a échoué : {}",
            action,
            truncate_chars(stderr.trim(), 2000).0
        ));
    }
    let (stdout, cut) = truncate_chars(&stdout, 20_000);
    Ok(json!({
        "action": action,
        "cwd": ctx.guard.pretty(&cwd.path),
        "output": stdout,
        "truncated": cut
    }))
}

/// commit, create_branch, switch, revert, restore. Nothing here rewrites the
/// history or talks to a remote.
async fn write(ctx: &ToolContext, args: &Value, action: &str, cwd: &std::path::Path) -> Result<Value, String> {
    let filters = repo_config(cwd, r"^(filter\.|merge\..*\.driver$|gpg\.(.*\.)?(program|defaultkeycommand)$)").await?;
    if !filters.is_empty() && !ctx.shell_enabled {
        return Err(format!(
            "ce dépôt lance ses propres programmes ({}) à chaque écriture : active les commandes shell (Réglages > Outils) pour l'autoriser",
            filters.join(", ")
        ));
    }
    let base = || {
        let mut command = git();
        command.arg("-C").arg(cwd);
        // Hooks are programs of the repository: they follow the shell switch.
        if !ctx.shell_enabled {
            command.args(["-c", "core.fsmonitor=false", "-c"]).arg(format!(
                "core.hooksPath={}",
                ctx.data_dir.join("no-git-hooks").display()
            ));
        }
        // No editor, no password prompt: nobody is there to answer.
        command.env("GIT_EDITOR", "true").env("GIT_TERMINAL_PROMPT", "0").env("GIT_PAGER", "cat");
        // A path is a path: `:/` or `*` must not reach files the guard did not see.
        command.env("GIT_LITERAL_PATHSPECS", "1");
        command
    };
    let paths: Vec<String> = args["paths"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|path| path.as_str().map(str::to_string))
        .collect();
    let name = |key: &str| -> Result<String, String> {
        let value = super::str_arg(args, key)?.trim().to_string();
        // A value starting with - would be read as an option.
        if value.is_empty() || value.starts_with('-') {
            return Err(format!("« {key} » vide ou invalide"));
        }
        Ok(value)
    };

    let mut output = String::new();
    match action {
        "commit" => {
            let message = super::str_arg(args, "message")?;
            if message.trim().is_empty() {
                return Err("un commit demande un message".into());
            }
            let all = bool_or(args, "all", false);
            if all || !paths.is_empty() {
                let mut add = base();
                add.args(["add", "--all", "--"]);
                if all { add.arg("."); } else { add.args(&paths); }
                exec(add, "add").await?;
            }
            let mut commit = base();
            commit.args(["commit", "--message", message.trim()]);
            // Only what was asked, not what the user had staged beforehand.
            if !all && !paths.is_empty() {
                commit.arg("--").args(&paths);
            }
            output.push_str(&exec(commit, "commit").await?);
        }
        "create_branch" | "switch" => {
            let branch = name("branch")?;
            let mut command = base();
            command.arg("switch");
            if action == "create_branch" {
                command.arg("--create");
            }
            command.arg(branch);
            output.push_str(&exec(command, action).await?);
        }
        "revert" => {
            let commit = name("commit")?;
            let mut command = base();
            command.args(["revert", "--no-edit", &commit]);
            if let Err(error) = exec(command, action).await {
                let mut abort = base();
                abort.args(["revert", "--abort"]);
                let _ = exec(abort, "revert --abort").await;
                return Err(format!("{error}. Rien n'a changé."));
            }
            output.push_str(&format!("{commit} annulé par un nouveau commit"));
        }
        "restore" => {
            if paths.is_empty() {
                return Err("restore demande « paths » : les fichiers à remettre à leur dernier commit".into());
            }
            // The changes thrown away stay in Agion's own undo.
            let mut lost = Vec::new();
            for path in &paths {
                lost.push(ctx.guard.resolve(&cwd.join(path).to_string_lossy())?.path);
            }
            ctx.backup(&lost.iter().map(|path| path.as_path()).collect::<Vec<_>>(), "git restore");
            let mut command = base();
            command.args(["restore", "--source=HEAD", "--staged", "--worktree", "--"]).args(&paths);
            exec(command, action).await?;
            output.push_str("modifications retirées ; undo_last les remet");
        }
        other => {
            return Err(format!(
                "action git inconnue : {other} (status, diff, log, branches, commit, create_branch, switch, revert, restore)"
            ))
        }
    }
    let mut status = base();
    status.args(["status", "--short", "--branch", "--ignore-submodules=all"]);
    let mut value = json!({
        "action": action,
        "cwd": ctx.guard.pretty(cwd),
        "output": truncate_chars(output.trim(), 4_000).0,
        "status": truncate_chars(&exec(status, "status").await?, 4_000).0
    });
    if !ctx.shell_enabled && action != "restore" {
        value["note"] = json!("Les hooks du dépôt n'ont pas été lancés : les commandes shell sont désactivées.");
    }
    Ok(value)
}

/// Runs a git command and gives back what it wrote, or its error.
async fn exec(mut command: tokio::process::Command, what: &str) -> Result<String, String> {
    let output = tokio::time::timeout(WRITE_TIMEOUT, command.output())
        .await
        .map_err(|_| format!("git {what} a dépassé le délai"))?
        .map_err(|e| format!("git introuvable ou impossible à lancer : {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if output.status.success() {
        return Ok(stdout);
    }
    // "nothing to commit" comes on stdout.
    let text = format!("{}\n{stdout}", String::from_utf8_lossy(&output.stderr));
    Err(format!("git {what} a échoué : {}", truncate_chars(text.trim(), 2_000).0))
}

/// Filters defined by the repository's own config (`[filter "x"] clean = prog`
/// with `* filter=x` in .gitattributes): status and diff would run them.
/// Every scope but the user's own (system, global): local, worktree, includes.
async fn repo_filters(cwd: &std::path::Path) -> Result<Vec<String>, String> {
    let keys = repo_config(cwd, r"^filter\.").await?;
    let mut names: Vec<String> =
        keys.iter().filter_map(|key| Some(key.strip_prefix("filter.")?.rsplit_once('.')?.0.to_string())).collect();
    names.dedup();
    Ok(names)
}

/// Settings matching `pattern` in the repository's own config, sorted.
async fn repo_config(cwd: &std::path::Path, pattern: &str) -> Result<Vec<String>, String> {
    let mut command = tokio::process::Command::new("git");
    command
        .arg("-C")
        .arg(cwd)
        .args(["config", "--includes", "--show-scope", "--name-only", "--get-regexp", pattern])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(crate::server::CREATE_NO_WINDOW);
    let Ok(Ok(output)) = tokio::time::timeout(GIT_TIMEOUT, command.output()).await else {
        return Err("git introuvable ou impossible à lancer".into());
    };
    // 1 = none; anything else (an old git without --show-scope) would
    // leave the repository's filters on.
    if !matches!(output.status.code(), Some(0 | 1)) {
        return Err(format!(
            "lecture de la configuration git impossible (git 2.31 ou plus récent requis) : {}",
            truncate_chars(String::from_utf8_lossy(&output.stderr).trim(), 500).0
        ));
    }
    let mut names: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .filter(|(scope, _)| !matches!(*scope, "system" | "global"))
        .map(|(_, key)| key.to_string())
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::tools::test_context as ctx;

    #[tokio::test]
    async fn reports_git_status_when_available() {
        let dir = std::env::temp_dir().join(format!("agion-git-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let init = tokio::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(&dir)
            .status()
            .await;
        if init.map(|status| !status.success()).unwrap_or(true) {
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }
        let out = run(&ctx(&dir), &json!({"action": "status"})).await.unwrap();
        assert!(out["output"].as_str().unwrap().contains("##"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn repository() -> Option<tempfile::TempDir> {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new("git").args(args).current_dir(dir.path()).output().is_ok_and(|o| o.status.success())
        };
        if !git(&["init", "-q", "-b", "main"]) {
            return None;
        }
        for (key, value) in [("user.email", "a@b.c"), ("user.name", "t"), ("commit.gpgsign", "false"), ("core.autocrlf", "false")] {
            git(&["config", key, value]);
        }
        Some(dir)
    }

    #[tokio::test]
    async fn commits_branches_and_goes_back() {
        let Some(dir) = repository() else { return };
        let data = tempfile::tempdir().unwrap();
        let ctx = ToolContext { data_dir: data.path().to_path_buf(), ..ctx(dir.path()) };
        let git = |args: Value| {
            let ctx = ctx.clone();
            async move { run(&ctx, &args).await }
        };
        let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();

        write("a.txt", "un");
        write("b.txt", "un");
        git(json!({"action": "commit", "message": "Départ", "all": true})).await.unwrap();
        // Only the file asked for: the other change stays out of the commit.
        write("a.txt", "deux");
        write("b.txt", "deux");
        let done = git(json!({"action": "commit", "message": "-v a", "paths": ["a.txt"]})).await.unwrap();
        assert!(done["status"].as_str().unwrap().contains("b.txt"), "{done}");
        assert!(!done["status"].as_str().unwrap().contains("a.txt"), "{done}");

        git(json!({"action": "revert", "commit": "HEAD"})).await.unwrap();
        assert_eq!(read("a.txt"), "un");
        git(json!({"action": "restore", "paths": ["b.txt"]})).await.unwrap();
        assert_eq!(read("b.txt"), "un");
        crate::backup::undo_last(data.path()).unwrap();
        assert_eq!(read("b.txt"), "deux");

        git(json!({"action": "create_branch", "branch": "essai"})).await.unwrap();
        let branches = git(json!({"action": "branches"})).await.unwrap();
        assert!(branches["output"].as_str().unwrap().contains("* essai"), "{branches}");
        git(json!({"action": "switch", "branch": "main"})).await.unwrap();

        for refused in [
            json!({"action": "commit", "message": " "}),
            json!({"action": "switch", "branch": "--discard-changes"}),
            json!({"action": "revert", "commit": "--quit"}),
            json!({"action": "restore"}),
            json!({"action": "restore", "paths": ["../ailleurs.txt"]}),
            json!({"action": "push"}),
        ] {
            assert!(git(refused.clone()).await.is_err(), "{refused}");
        }
        assert_eq!(read("b.txt"), "deux");
    }

    /// Hooks are the repository's programs: they run only when commands may.
    #[tokio::test]
    async fn hooks_follow_the_shell_switch() {
        let Some(dir) = repository() else { return };
        let hook = dir.path().join(".git/hooks/pre-commit");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let data = tempfile::tempdir().unwrap();
        let mut ctx = ToolContext { data_dir: data.path().to_path_buf(), ..ctx(dir.path()) };
        std::fs::write(dir.path().join("a.txt"), "un").unwrap();
        ctx.shell_enabled = true;
        let commit = json!({"action": "commit", "message": "x", "all": true});
        assert!(run(&ctx, &commit).await.is_err());
        ctx.shell_enabled = false;
        assert!(run(&ctx, &commit).await.unwrap()["note"].as_str().unwrap().contains("hooks"));
        // A filter would have to run for the content to be right: refused.
        std::process::Command::new("git").args(["config", "filter.x.clean", "cat"]).current_dir(dir.path()).status().unwrap();
        assert!(run(&ctx, &commit).await.unwrap_err().contains("shell"));
    }

    #[tokio::test]
    async fn never_runs_programs_named_by_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let ran = dir.path().join("ran");
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .status()
                .is_ok_and(|status| status.success())
        };
        if !git(&["init", "-q"]) {
            return;
        }
        // Forward slashes: git runs these through sh, where \ escapes.
        let touch = |marker: &std::path::Path| format!("touch {}", marker.display().to_string().replace('\\', "/"));
        let hook = touch(&ran);
        git(&["config", "core.fsmonitor", &hook]);
        std::fs::write(
            dir.path().join(".gitattributes"),
            "*.txt diff=evil filter=evil\n*.eq filter=x=y\n*.wt filter=wt\n",
        )
        .unwrap();
        git(&["config", "diff.evil.textconv", &hook]);
        git(&["config", "filter.evil.clean", &format!("{hook}; cat")]);
        // A name with `=`, which `-c filter.x=y.clean=` would split wrongly.
        let ran_eq = dir.path().join("ran_eq");
        git(&["config", "filter.x=y.clean", &format!("{}; cat", touch(&ran_eq))]);
        // A filter in .git/config.worktree, which `config --local` does not list.
        let ran_wt = dir.path().join("ran_wt");
        git(&["config", "extensions.worktreeConfig", "true"]);
        git(&["config", "--worktree", "filter.wt.clean", &format!("{}; cat", touch(&ran_wt))]);
        std::fs::write(dir.path().join("a.txt"), "un").unwrap();
        std::fs::write(dir.path().join("b.eq"), "un").unwrap();
        std::fs::write(dir.path().join("c.wt"), "un").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "core.fsmonitor=false",
            "-c",
            "user.email=a@b.c",
            "-c",
            "user.name=t",
            "commit",
            "-qm",
            "x",
        ]);
        for file in ["a.txt", "b.eq", "c.wt"] {
            std::fs::write(dir.path().join(file), "deux").unwrap();
        }
        let markers = [&ran, &ran_eq, &ran_wt];
        let clear = || markers.iter().for_each(|m| { let _ = std::fs::remove_file(m); });
        clear();
        // Without the guards, a plain diff does run the repository's programs.
        git(&["diff"]);
        for marker in markers {
            assert!(marker.exists(), "le test ne déclenche pas {}", marker.display());
        }
        clear();

        let ctx = crate::tools::test_context(dir.path());
        run(&ctx, &json!({"action": "status"})).await.unwrap();
        run(&ctx, &json!({"action": "diff"})).await.unwrap();
        for marker in markers {
            assert!(!marker.exists(), "git a exécuté un programme du dépôt : {}", marker.display());
        }
    }
}
