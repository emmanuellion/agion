//! Hooks: the user's own commands, run by Agion around what the agent does.
//! They run whether or not the agent may use the shell, in the sandbox when it
//! is on: they start code the agent can write (tests, scripts of the project).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::agent::reviewer::Reviewer;
use crate::config::{Hook, HookWhen};
use crate::context::cut_middle;

use super::ToolContext;

/// What the model reads of a failure.
const OUTPUT_CHARS: usize = 4_000;
/// Times a failure at the end puts the agent back to work, in one run.
const RELAUNCHES: u32 = 3;
/// shortcut: files one hook with {file} runs for at once; a hook on the whole project has no such limit.
const MAX_FILES: usize = 20;

fn wants(ctx: &ToolContext, hook: &Hook, path: &Path) -> bool {
    hook.files.is_empty()
        || hook.files.iter().any(|filter| {
            let target = super::files::glob_target(filter, &ctx.workspace, path);
            glob::Pattern::new(&filter.replace('\\', "/"))
                .is_ok_and(|pattern| pattern.matches(&target))
        })
}

/// A path as one argument, whatever its name holds: the agent chose it.
fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy();
    if cfg!(windows) {
        // No file name holds a quote there.
        format!("\"{path}\"")
    } else {
        format!("'{}'", path.replace('\'', r"'\''"))
    }
}

/// Runs one hook for the files it wants. Gives what failed.
async fn run(ctx: &ToolContext, hook: &Hook, files: &[PathBuf], timeout: u64) -> Vec<String> {
    let commands: Vec<String> = if hook.command.contains("{file}") {
        let files = files.iter().filter(|path| path.is_file()).take(MAX_FILES);
        files
            .map(|path| hook.command.replace("{file}", &quoted(path)))
            .collect()
    } else {
        vec![hook.command.clone()]
    };
    let mut failed = Vec::new();
    for command in commands {
        if let Some(why) = failure(ctx, &command, timeout).await {
            failed.push(format!("Hook `{command}` en échec : {why}"));
        }
    }
    failed
}

/// Runs a command of the user. Gives why it failed, if it did.
async fn failure(ctx: &ToolContext, command: &str, timeout: u64) -> Option<String> {
    match super::shell::execute(ctx, command, &ctx.workspace, timeout, false).await {
        Ok(done) if done["success"] == true => None,
        Ok(done) => {
            let text = |field: &str| done[field].as_str().unwrap_or_default().trim().to_string();
            let output = format!("{}\n{}", text("stdout"), text("stderr"));
            Some(format!(
                "code {}\n{}",
                done["exit_code"],
                cut_middle(output.trim(), OUTPUT_CHARS)
            ))
        }
        Err(error) => Some(error),
    }
}

/// The hooks of an action about to change something. Gives why it is refused.
pub async fn before_action(
    ctx: &ToolContext,
    name: &str,
    args: &serde_json::Value,
) -> Option<String> {
    let hooks: Vec<&Hook> = ctx
        .hooks
        .iter()
        .filter(|hook| hook.when == HookWhen::Before)
        .collect();
    if hooks.is_empty() {
        return None;
    }
    let paths = super::action_paths(ctx, name, args);
    for hook in hooks {
        let wanted: Vec<&PathBuf> = paths.iter().filter(|path| wants(ctx, hook, path)).collect();
        if !hook.files.is_empty() && wanted.is_empty() {
            continue;
        }
        // In a file: a command line is too short for the text of a write, and its quotes are not to be trusted.
        let folder = crate::sandbox::scratch_dir(&ctx.data_dir);
        let told = folder.join(format!("hook-{}.json", uuid::Uuid::new_v4()));
        let content = serde_json::json!({"tool": name, "args": args}).to_string();
        let ready = std::fs::create_dir_all(&folder).and_then(|()| std::fs::write(&told, content));
        if let Err(error) = ready {
            return Some(format!(
                "un hook de l'utilisateur n'a pas pu vérifier cette action : {error}"
            ));
        }
        let command = hook
            .command
            .replace("{tool}", name)
            .replace("{args}", &quoted(&told));
        let each: Vec<String> = match command.contains("{file}") {
            true => wanted
                .iter()
                .map(|path| command.replace("{file}", &quoted(path)))
                .collect(),
            false => vec![command],
        };
        let mut refusal = None;
        for command in each {
            refusal = failure(ctx, &command, 60).await;
            if refusal.is_some() {
                break;
            }
        }
        let _ = std::fs::remove_file(&told);
        if let Some(why) = refusal {
            return Some(format!(
                "un hook de l'utilisateur (`{}`) bloque cette action, qui n'a pas été faite : {why}\nN'essaie pas de le contourner : fais autrement, ou dis ce qui bloque.",
                hook.command
            ));
        }
    }
    None
}

/// The hooks of each change, on the files just changed. Gives what the model must know.
pub async fn after_change(ctx: &ToolContext, files: &[PathBuf]) -> Vec<String> {
    let mut told = Vec::new();
    for hook in ctx.hooks.iter().filter(|hook| hook.when == HookWhen::Edit) {
        let files: Vec<PathBuf> = files
            .iter()
            .filter(|path| wants(ctx, hook, path))
            .cloned()
            .collect();
        if files.is_empty() {
            continue;
        }
        let read = || {
            files
                .iter()
                .map(|path| std::fs::read(path).ok())
                .collect::<Vec<_>>()
        };
        let before = read();
        told.extend(run(ctx, hook, &files, 60).await);
        for (path, _) in files
            .iter()
            .zip(before.iter().zip(read()))
            .filter(|(_, (before, after))| *before != after)
        {
            told.push(format!(
                "Le hook `{}` a modifié {} après toi : relis-le avant de le modifier encore.",
                hook.command,
                ctx.guard.pretty(path)
            ));
        }
    }
    told
}

/// A hook of the end that failed.
pub struct Failure {
    pub message: String,
    /// Said before it when the user is told instead of the agent.
    pub told: &'static str,
    /// The agent goes back to work. False once it had its chances.
    pub again: bool,
}

/// The hooks of the end of a run.
pub struct AtEnd {
    /// Changes since then were not checked yet.
    since: i64,
    changed: BTreeSet<PathBuf>,
    relaunches: u32,
    started: i64,
    /// Gone once it gave its opinion: one review a request.
    reviewer: Option<Reviewer>,
}

impl AtEnd {
    /// Made when the run starts.
    pub fn new(reviewer: Option<Reviewer>) -> Self {
        let started = crate::sessions::now_ms();
        Self {
            since: started,
            changed: BTreeSet::new(),
            relaunches: 0,
            started,
            reviewer,
        }
    }

    /// Called each time the agent is about to end. Nothing runs when no file
    /// changed since the last time: the same failure would come back.
    // shortcut: what a command left running in the background changed is not known.
    pub async fn run(&mut self, ctx: &ToolContext) -> Option<Failure> {
        let hooks: Vec<&Hook> = ctx
            .hooks
            .iter()
            .filter(|hook| hook.when == HookWhen::End)
            .collect();
        if hooks.is_empty() && self.reviewer.is_none() {
            return None;
        }
        // The copies made before each change, by the sub-agents and Claude Code too.
        let changed = crate::backup::changed_since(&ctx.data_dir, &ctx.session, self.since);
        // Each copy has its own time, the last one first: the clock could give that time again.
        self.since = changed.first()?.0 + 1;
        self.changed
            .extend(changed.into_iter().map(|(_, path)| path));
        let mut failed = Vec::new();
        for hook in hooks {
            let files: Vec<PathBuf> = self
                .changed
                .iter()
                .filter(|path| wants(ctx, hook, path))
                .cloned()
                .collect();
            if !files.is_empty() {
                failed.extend(run(ctx, hook, &files, 300).await);
            }
        }
        if failed.is_empty() {
            // Last: it reads what the hooks accept.
            let reviewer = self.reviewer.take()?;
            return reviewer
                .review(&ctx.data_dir, &ctx.session, self.started, &self.changed)
                .await;
        }
        self.relaunches += 1;
        Some(Failure {
            message: format!("(Agion) {}\n\nCorrige ce que tes changements ont cassé. Si l'échec n'a rien à voir, dis-le et termine.", failed.join("\n\n")),
            told: "Un hook échoue encore à la fin du travail.",
            again: self.relaunches <= RELAUNCHES,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(dir: &Path, hooks: &[(&str, &str, HookWhen)]) -> ToolContext {
        let mut cfg = crate::config::Config::default();
        cfg.agent.workspace = dir.join("work").to_string_lossy().into();
        cfg.agent.sandbox_enabled = false;
        cfg.agent.hooks = hooks
            .iter()
            .map(|(command, files, when)| Hook {
                command: command.to_string(),
                files: files.split_whitespace().map(String::from).collect(),
                when: *when,
            })
            .collect();
        std::fs::create_dir_all(dir.join("work/src")).unwrap();
        let mut ctx = ToolContext::from_config(&cfg, &dir.join("data"), dir);
        ctx.session = "s".into();
        ctx
    }

    #[tokio::test]
    async fn a_hook_runs_for_the_files_it_wants_and_tells_only_what_matters() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = context(
            dir.path(),
            &[
                ("echo propre> {file}", "*.txt", HookWhen::Edit),
                ("echo faute && exit 3", "src/*.rs", HookWhen::Edit),
                ("echo ok", "", HookWhen::Edit),
            ],
        );
        let write = |name: &str| {
            let path = ctx.workspace.join(name);
            std::fs::write(&path, "avant").unwrap();
            path
        };
        // Quiet: no hook of its own, and the one for every file passes.
        assert!(after_change(&ctx, &[write("a.md")]).await.is_empty());
        // A name the shell would split is one argument.
        let text = write("a & b $(c).txt");
        let told = after_change(&ctx, std::slice::from_ref(&text)).await;
        assert_eq!(told.len(), 1, "{told:?}");
        assert!(
            told[0].contains("relis-le")
                && !std::fs::read_to_string(&text).unwrap().contains("avant")
        );
        let told = after_change(&ctx, &[write("src/a.rs"), write("a.rs")]).await;
        assert!(
            told.len() == 1 && told[0].contains("code 3") && told[0].contains("faute"),
            "{told:?}"
        );
    }

    #[tokio::test]
    async fn an_action_is_blocked_by_the_hook_that_refuses_it() {
        let dir = tempfile::tempdir().unwrap();
        let find = if cfg!(windows) {
            "findstr interdit {args} && exit 1 || exit 0"
        } else {
            "! grep interdit {args}"
        };
        let ctx = context(
            dir.path(),
            &[
                ("exit 7", "*.lock", HookWhen::Before),
                (find, "", HookWhen::Before),
            ],
        );
        let write =
            |path: &str, content: &str| serde_json::json!({"path": path, "content": content});
        assert_eq!(
            before_action(&ctx, "write_file", &write("a.txt", "permis")).await,
            None
        );
        let why = before_action(&ctx, "write_file", &write("Cargo.lock", "permis"))
            .await
            .unwrap();
        assert!(why.contains("code 7"), "{why}");
        let why = before_action(
            &ctx,
            "run_command",
            &serde_json::json!({"command": "echo interdit"}),
        )
        .await
        .unwrap();
        assert!(why.contains("interdit"), "{why}");
        // Nothing of the arguments stays on the disk.
        assert_eq!(
            std::fs::read_dir(crate::sandbox::scratch_dir(&ctx.data_dir))
                .unwrap()
                .count(),
            0
        );
    }

    #[tokio::test]
    async fn the_end_is_checked_only_after_a_change_and_not_for_ever() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = context(dir.path(), &[("exit 1", "*.rs", HookWhen::End)]);
        let mut end = AtEnd::new(None);
        assert!(end.run(&ctx).await.is_none(), "nothing changed");
        ctx.backup(&[&ctx.workspace.join("a.md")], "écriture");
        assert!(end.run(&ctx).await.is_none(), "not a file it wants");
        for again in [true, true, true, false] {
            ctx.backup(&[&ctx.workspace.join("a.rs")], "écriture");
            assert_eq!(end.run(&ctx).await.unwrap().again, again);
            assert!(end.run(&ctx).await.is_none(), "nothing changed since");
        }
    }

    #[tokio::test]
    async fn the_end_is_checked_after_a_command_that_changed_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut ctx = context(dir.path(), &[("exit 1", "*.txt", HookWhen::End)]);
        ctx.shell_enabled = true;
        let mut end = AtEnd::new(None);
        let run = |command: &str| serde_json::json!({"command": command});
        crate::tools::shell::run(&ctx, &run("echo rien"))
            .await
            .unwrap();
        assert!(end.run(&ctx).await.is_none(), "it changed nothing");
        crate::tools::shell::run(&ctx, &run("echo a> a.txt"))
            .await
            .unwrap();
        assert!(end.run(&ctx).await.unwrap().again);
        assert!(end.run(&ctx).await.is_none(), "nothing changed since");
    }
}
