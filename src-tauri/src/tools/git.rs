use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;

use super::{bool_or, str_or, truncate_chars, u64_or, ToolContext};

const GIT_TIMEOUT: Duration = Duration::from_secs(25);

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let action = str_or(args, "action", "status").to_ascii_lowercase();
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier git n'existe pas".into());
    }
    let mut command = tokio::process::Command::new("git");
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
        other => return Err(format!("action git inconnue : {other} (status, diff, log)")),
    }
    command
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .env("GIT_PAGER", "cat")
        .env("PAGER", "cat")
        .env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);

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

/// Filters defined by the repository's own config (`[filter "x"] clean = prog`
/// with `* filter=x` in .gitattributes): status and diff would run them.
/// Every scope but the user's own (system, global): local, worktree, includes.
async fn repo_filters(cwd: &std::path::Path) -> Result<Vec<String>, String> {
    let mut command = tokio::process::Command::new("git");
    command
        .arg("-C")
        .arg(cwd)
        .args(["config", "--includes", "--show-scope", "--name-only", "--get-regexp", r"^filter\."])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
    let Ok(Ok(output)) = tokio::time::timeout(GIT_TIMEOUT, command.output()).await else {
        return Err("git introuvable ou impossible à lancer".into());
    };
    // 1 = no filter; anything else (an old git without --show-scope) would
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
        .filter_map(|(_, key)| Some(key.strip_prefix("filter.")?.rsplit_once('.')?.0.to_string()))
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ToolsConfig;
    use crate::security::PathGuard;

    fn ctx(dir: &std::path::Path) -> ToolContext {
        ToolContext {
            guard: PathGuard::new(dir, false),
            workspace: dir.to_path_buf(),
            data_dir: dir.to_path_buf(),
            resource_dir: dir.to_path_buf(),
            tools: ToolsConfig::default(),
            shell_enabled: false,
            python_enabled: false,
            sandbox_enabled: false,
            subagents: false,
            vision: false,
            mcp: Default::default(),
            http: reqwest::Client::new(),
        }
    }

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
