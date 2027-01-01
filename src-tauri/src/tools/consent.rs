//! What a shell command does, to ask the user only when there is something to
//! decide. `git log` and `npm test` need nobody; `rm` always does.

mod programs;
mod words;

use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;

use self::programs::Does;
use self::words::Word;
use super::{private, ToolContext};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Reads, and changes nothing: goes alone.
    Reads,
    /// Runs the tests or the build of the project: goes alone in the sandbox.
    Checks,
    Asks,
    /// Asks each time.
    Destroys,
}

#[derive(Debug)]
pub struct Verdict {
    pub level: Level,
    /// Why it asks, in the words of the user. None when it goes alone.
    pub why: Option<String>,
    /// The kinds of commands to allow for it to go alone next time, each with
    /// its folder. None when only the exact command can be allowed.
    pub families: Option<Vec<(String, PathBuf)>>,
    /// A file it names that usually holds keys.
    pub private: Option<String>,
}

/// Variables that change how a tool speaks, never what it runs.
const VARIABLES: [&str; 9] = [
    "CI",
    "NODE_ENV",
    "RUST_BACKTRACE",
    "RUST_LOG",
    "FORCE_COLOR",
    "NO_COLOR",
    "TZ",
    "LANG",
    "LC_ALL",
];

/// Looked for in a command that could not be read in full.
static DELETES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(^|[\s;&|({`'"/])(rm|unlink|shred|truncate|mkfs\S*|dropdb)\s|\bdd\s+(if|of)=|\sgit\s+(reset\s+--hard|clean\s+-\w*f|push\s[^;&|]*(--force|\s-f\b))|\s-delete\b"#,
    )
    .unwrap()
});

/// Reads `command`, run from `cwd` (canonical).
pub fn judge(ctx: &ToolContext, command: &str, cwd: &Path) -> Verdict {
    let bash = super::shell::speaks_bash(ctx.sandbox_enabled);
    let steps = if bash {
        words::steps(command)
    } else {
        batch(command)
    };
    let Some(steps) = steps else {
        let deletes = DELETES.is_match(&format!(" {command}"));
        return Verdict {
            level: if deletes {
                Level::Destroys
            } else {
                Level::Asks
            },
            why: Some(
                if deletes {
                    "Elle semble supprimer des données, et Agion n'a pas pu la lire en entier."
                } else {
                    "Agion n'a pas pu lire cette commande en entier."
                }
                .into(),
            ),
            families: None,
            private: private::named(ctx, command, cwd),
        };
    };
    let mut verdict = Verdict {
        level: Level::Reads,
        why: None,
        families: Some(Vec::new()),
        private: None,
    };
    let mut folder = cwd.to_path_buf();
    for step in &steps {
        verdict.add(judge_step(ctx, step, &mut folder, bash));
    }
    // What the project runs is held by the sandbox, or asked for.
    if verdict.level == Level::Checks && held(ctx, cwd) {
        verdict.why = None;
    }
    verdict
}

/// Whether Agion's sandbox really holds what runs from `cwd`: no network, and
/// nothing written out of the project.
fn held(ctx: &ToolContext, cwd: &Path) -> bool {
    let workspace = &ctx.guard.workspace;
    // A workspace that holds the home folder leaves everything open.
    let whole = dirs::home_dir()
        .and_then(|home| crate::security::canonicalize(home).ok())
        .is_none_or(|home| home.starts_with(workspace));
    ctx.sandbox_enabled && crate::sandbox::available() && cwd.starts_with(workspace) && !whole
}

/// cmd.exe has rules of its own: only plain words joined by `&&` are read.
fn batch(command: &str) -> Option<Vec<Vec<Word>>> {
    let plain = |c: char| c.is_alphanumeric() || " _-./\\:=,@+".contains(c);
    let steps: Vec<&str> = command.trim().split("&&").collect();
    steps
        .iter()
        .all(|step| step.chars().all(plain) && !step.trim().is_empty())
        .then(|| {
            steps
                .iter()
                .map(|step| {
                    step.split_whitespace()
                        .map(|text| Word {
                            text: text.into(),
                            glob: false,
                        })
                        .collect()
                })
                .collect()
        })
}

struct Step {
    level: Level,
    why: Option<String>,
    family: Option<(String, PathBuf)>,
    private: Option<String>,
}

impl Step {
    fn asks(why: impl Into<String>) -> Self {
        Self {
            level: Level::Asks,
            why: Some(why.into()),
            family: None,
            private: None,
        }
    }
}

impl Verdict {
    fn add(&mut self, step: Step) {
        if step.why.is_some() && (self.why.is_none() || step.level > self.level) {
            self.why = step.why;
        }
        self.level = self.level.max(step.level);
        self.private = self.private.take().or(step.private);
        if step.level > Level::Reads {
            match (step.family, &mut self.families) {
                (Some(family), Some(families)) if !families.contains(&family) => {
                    families.push(family)
                }
                (Some(_), Some(_)) => {}
                _ => self.families = None,
            }
        }
    }
}

fn judge_step(ctx: &ToolContext, words: &[Word], folder: &mut PathBuf, bash: bool) -> Step {
    let assigned = |word: &&Word| {
        word.text.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
    };
    let variables = words.iter().take_while(assigned).count();
    let mut names = words[..variables]
        .iter()
        .filter_map(|word| word.text.split('=').next());
    // What only wraps a command says nothing of what it does.
    let mut wrapper = names.find(|name| !VARIABLES.contains(name));
    let mut words = &words[variables..];
    while let Some((first, rest)) = words.split_first() {
        let skipped = match first.text.as_str() {
            "time" | "nohup" => 0,
            // It shortens the output of the command that follows.
            "rtk" => usize::from(
                rest.first()
                    .is_some_and(|word| ["bypass", "proxy"].contains(&word.text.as_str())),
            ),
            "command" if !rest.first().is_some_and(|word| word.text.starts_with('-')) => 0,
            "timeout"
                if rest
                    .first()
                    .is_some_and(|word| word.text.starts_with(|c: char| c.is_ascii_digit())) =>
            {
                1
            }
            "sudo" | "doas" | "exec" | "env" | "nice" | "xargs" | "eval" | "stdbuf"
            | "caffeinate" => {
                wrapper = wrapper.or(Some(&first.text));
                rest.iter()
                    .take_while(|word| word.text.starts_with('-') || assigned(word))
                    .count()
            }
            _ => break,
        };
        words = rest.get(skipped..).unwrap_or_default();
    }
    let Some((program, rest)) = words.split_first() else {
        return Step::asks("Agion ne sait pas ce qu'elle change.");
    };
    let name = plain_name(&program.text);
    let args: Vec<&str> = rest.iter().map(|word| word.text.as_str()).collect();

    let private = words
        .iter()
        .find_map(|word| private::named(ctx, &word.text, folder));
    if name == "cd" && wrapper.is_none() {
        return match (
            args.as_slice(),
            args.first()
                .map(|to| folder.join(crate::config::expand_tilde(to))),
        ) {
            ([to], Some(path)) if !to.starts_with('-') && !rest[0].glob && path.is_dir() => {
                *folder = crate::security::canonicalize(&path).unwrap_or(path);
                Step {
                    level: Level::Reads,
                    why: None,
                    family: None,
                    private: None,
                }
            }
            _ => Step::asks("Agion ne sait pas dans quel dossier elle se place."),
        };
    }

    let exists = |name: &str| folder.join(name).exists();
    // `*` may become a file named `-delete`: only a program without such an option takes it.
    let loose = rest
        .iter()
        .any(|word| word.glob && word.text.starts_with('*'));
    let does = if program.glob || loose && !programs::ONLY_READ.contains(&name) && name != "grep" {
        Does::Asks(None)
    } else {
        programs::does(name, &args, &exists)
    };
    // A text given to another shell, here or elsewhere.
    let nested = [
        "sh", "bash", "zsh", "ssh", "su", "watch", "parallel", "find", "docker",
    ]
    .contains(&name)
        || wrapper.is_some();
    if does == Does::Destroys || nested && DELETES.is_match(&format!(" {} ", args.join(" "))) {
        return Step {
            level: Level::Destroys,
            why: Some(format!(
                "« {name} » supprime ou réécrit ce qui ne reviendra pas toujours."
            )),
            family: None,
            private,
        };
    }
    if let Some(file) = private {
        return Step {
            private: Some(file.clone()),
            ..Step::asks(private::reason(&file))
        };
    }
    if let Some(wrapper) = wrapper {
        return Step::asks(format!(
            "« {wrapper} » change la façon dont elle s'exécute."
        ));
    }

    let family = |name: String| (!strays(ctx, &args, folder)).then(|| (name, folder.clone()));
    match does {
        Does::Reads if args.iter().any(|arg| unreachable(ctx, arg, folder)) => {
            Step::asks("Elle lit en dehors du projet.")
        }
        Does::Reads if bash => Step {
            level: Level::Reads,
            why: None,
            family: None,
            private: None,
        },
        // cmd.exe looks for a program in the folder first: it may come from the project.
        Does::Reads | Does::Checks => Step {
            level: Level::Checks,
            why: Some(
                "Elle peut exécuter du code du projet, sans bac à sable pour le retenir.".into(),
            ),
            family: family(kind(name, &args)),
            private: None,
        },
        Does::Asks(Some(kind)) => Step {
            family: family(kind),
            ..Step::asks("Elle peut modifier des fichiers ou lancer du code.")
        },
        Does::Asks(None) => Step::asks(format!("Agion ne sait pas ce que « {name} » va changer.")),
        Does::Destroys => unreachable!("returned above"),
    }
}

/// `/usr/bin/grep` is grep, and `node_modules/.bin/tsc` is tsc. A program
/// anywhere else keeps its path: its name says nothing.
fn plain_name(program: &str) -> &str {
    let known = [
        "/bin/",
        "/usr/bin/",
        "/sbin/",
        "/usr/sbin/",
        "/opt/homebrew/bin/",
        "/usr/local/bin/",
        "node_modules/.bin/",
        "./node_modules/.bin/",
    ];
    let name = known
        .iter()
        .find_map(|folder| program.strip_prefix(folder))
        .filter(|name| !name.contains('/'))
        .unwrap_or(program);
    name.strip_suffix(".exe").unwrap_or(name)
}

/// « cargo test », « npm run lint »: what a check is called.
fn kind(program: &str, args: &[&str]) -> String {
    let mut words = vec![program];
    for arg in args
        .iter()
        .filter(|arg| !arg.starts_with('-') || **arg == "-m")
    {
        words.push(arg);
        if !["run", "run-script", "exec", "-m", "dlx"].contains(arg) {
            break;
        }
    }
    words.join(" ")
}

/// A path a word may stand for: itself, or what follows `=`, `:` or `@`.
fn paths(word: &str) -> impl Iterator<Item = &str> {
    let after = |mark: char| word.split_once(mark).map(|(_, rest)| rest);
    let glued = word
        .starts_with('-')
        .then(|| word.find(['/', '~']).map(|at| &word[at..]))
        .flatten();
    [Some(word), after('='), after(':'), after('@'), glued]
        .into_iter()
        .flatten()
        .filter(|path| path.contains(['/', '~']) || *path == "..")
}

fn unreachable(ctx: &ToolContext, word: &str, folder: &Path) -> bool {
    paths(word).any(|path| {
        ctx.guard
            .resolve(
                &folder
                    .join(crate::config::expand_tilde(path))
                    .to_string_lossy(),
            )
            .is_err()
    })
}

/// Names something out of the project: a rule for the project does not cover it.
fn strays(ctx: &ToolContext, args: &[&str], folder: &Path) -> bool {
    let out = |path: &str| {
        let path = folder.join(crate::config::expand_tilde(path));
        ctx.guard
            .resolve(&path.to_string_lossy())
            .map_or(true, |resolved| {
                !resolved.path.starts_with(&ctx.guard.workspace)
            })
    };
    args.iter().any(|arg| paths(arg).any(out))
}

#[cfg(test)]
mod tests;
