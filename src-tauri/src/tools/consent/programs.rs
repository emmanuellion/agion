//! What each program does with its arguments, as far as an approval goes.
//! A program or an option that is not here asks.

use std::sync::LazyLock;

use regex::Regex;

/// What a command may do, from the least to the most.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Does {
    /// Reads, and changes nothing.
    Reads,
    /// Runs the tests, the build or the linters of the project: its code runs,
    /// so it goes alone only where the sandbox holds it.
    Checks,
    /// Changes something, or is not known. A family (« cargo run ») can be
    /// allowed once and for all; without one, only the exact command can.
    Asks(Option<String>),
    /// Deletes, rewrites or publishes what may not come back.
    Destroys,
}

use Does::*;

fn family(name: impl Into<String>) -> Does {
    Asks(Some(name.into()))
}

const EXACT: Does = Asks(None);

fn is(args: &[&str], known: &[&str]) -> bool {
    args.first().is_some_and(|first| known.contains(first))
}

fn any(args: &[&str], known: &[&str]) -> bool {
    args.iter()
        .any(|arg| known.contains(&arg.split('=').next().unwrap_or(arg)))
}

fn starts(args: &[&str], prefixes: &[&str]) -> bool {
    args.iter()
        .any(|arg| prefixes.iter().any(|prefix| arg.starts_with(prefix)))
}

/// One of `letters` in a group of short options: `-ro` holds `o`.
fn short(args: &[&str], letters: &[char]) -> bool {
    args.iter()
        .any(|arg| arg.starts_with('-') && !arg.starts_with("--") && arg.contains(letters))
}

/// Arguments that are not options. The value of an option counts: at worst, it asks.
fn plain(args: &[&str]) -> usize {
    args.iter()
        .filter(|arg| !arg.starts_with('-') || **arg == "-")
        .count()
}

fn reads_if(safe: bool) -> Does {
    if safe {
        Reads
    } else {
        EXACT
    }
}

/// Programs that only read whatever their options, even one a `*` would bring.
pub const ONLY_READ: [&str; 44] = [
    "ls",
    "cat",
    "head",
    "tail",
    "wc",
    "pwd",
    "echo",
    "printf",
    "basename",
    "dirname",
    "realpath",
    "readlink",
    "stat",
    "du",
    "df",
    "cmp",
    "comm",
    "diff",
    "cut",
    "tr",
    "nl",
    "column",
    "which",
    "type",
    "uname",
    "id",
    "whoami",
    "groups",
    "true",
    "false",
    "test",
    "sleep",
    "seq",
    "fold",
    "paste",
    "tac",
    "cksum",
    "md5",
    "md5sum",
    "shasum",
    "sha1sum",
    "sha256sum",
    "strings",
    "sw_vers",
];

static SED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+(,(\d+|\$))?|\$|/[^/\\;]*/)?[pd=]$").unwrap());
/// A script meant to check something, by its name.
static CHECK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(tests?|lint|types?|type-?check|tsc|check|build|compile|validate|verify|unit|e2e|coverage|format[:-]check|fmt[:-]check)([:._-].*)?$").unwrap()
});
/// … unless its name says it goes further.
static ACTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(deploy|publish|release|push|upload|fix|write|update|clean|prod|watch|dev|serve)")
        .unwrap()
});

fn is_check(script: &str) -> bool {
    CHECK.is_match(script) && !ACTS.is_match(script)
}

/// What `program args` does. `exists` tells whether a file goes by that name,
/// for `git checkout`, which takes a branch or a file.
pub fn does(program: &str, args: &[&str], exists: &dyn Fn(&str) -> bool) -> Does {
    let first = args.first().copied().unwrap_or_default();
    if ONLY_READ.contains(&program) || matches!(args, ["--version"]) {
        return Reads;
    }
    match program {
        "file" => reads_if(!short(args, &['C']) && !starts(args, &["--c"])),
        "base64" | "od" | "hexdump" => reads_if(!short(args, &['o']) && !starts(args, &["--o"])),
        "xxd" | "uniq" => reads_if(plain(args) <= 1),
        "sort" => reads_if(!short(args, &['o']) && !starts(args, &["--o", "--co"])),
        "tree" => reads_if(!short(args, &['o', 'R']) && !starts(args, &["--o"])),
        "grep" | "egrep" | "fgrep" => {
            // Without the names of the files, a line of a `.env` looks like any other.
            let nameless = short(args, &['h']) || any(args, &["--no-filename"]);
            let deep = short(args, &['r', 'R']) || starts(args, &["--rec", "--deref"]);
            reads_if(!(nameless && deep) || any(args, &["--include"]))
        }
        "rg" => reads_if(!starts(args, &["--pre", "--hostname-bin"])),
        "fd" => {
            let runs = |arg: &&str| {
                arg.starts_with("--ex")
                    && !arg.starts_with("--exclude")
                    && !arg.starts_with("--extension")
            };
            reads_if(!short(args, &['x', 'X']) && !args.iter().any(runs))
        }
        "find" => {
            let runs = args
                .iter()
                .position(|arg| arg.starts_with("-exec") || arg.starts_with("-ok"));
            if args.contains(&"-delete")
                || runs.is_some_and(|at| args.get(at + 1).is_some_and(|run| deletes(run)))
            {
                Destroys
            } else {
                reads_if(runs.is_none() && !starts(args, &["-fprint", "-fls"]))
            }
        }
        "sed" => reads_if(sed_reads(args)),
        "awk" | "gawk" => reads_if(awk_reads(args)),
        "jq" => reads_if(!args.iter().any(|arg| {
            arg.contains("$ENV")
                || arg
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|word| word == "env")
        })),
        "date" => reads_if(args.iter().all(|arg| {
            arg.starts_with('+') || arg.starts_with("-I") || ["-u", "-R", "--utc"].contains(arg)
        })),
        "set" => reads_if(
            !args.is_empty()
                && args.iter().all(|arg| {
                    [
                        "-e", "-u", "-x", "-eu", "-ex", "-eux", "-o", "-euo", "-exo", "-euxo",
                        "pipefail",
                    ]
                    .contains(arg)
                }),
        ),
        // `E`, or `e` without a dash, shows the variables of the programs: keys, often.
        "ps" => reads_if(
            args.iter().all(|arg| {
                ["aux", "ax", "-p", "-o", "-u"].contains(arg)
                    || arg.starts_with('-') && !arg.contains('E')
                    || arg.chars().all(|c| c.is_ascii_digit() || c == ',')
            }) || matches!(args, ["-p", _, "-o", columns] if !columns.contains("env")),
        ),
        "lsof" => reads_if(args.iter().all(|arg| {
            ["-n", "-P", "-nP", "-Pn", "-t"].contains(arg)
                || arg.starts_with("-i")
                || arg.starts_with("-s")
                || arg.starts_with(':')
        })),
        "pgrep" | "nm" | "otool" | "size" | "zcat" | "gzcat" | "nproc" | "arch" | "uptime" => Reads,
        "sysctl" => reads_if(
            !args
                .iter()
                .any(|arg| arg.contains('=') || arg.starts_with("-w")),
        ),
        "plutil" => reads_if(["-p", "-lint"].contains(&first)),
        "tar" => reads_if(
            matches!(args, [list, archive] if !archive.starts_with('-') && list.trim_start_matches('-').starts_with('t') && list.trim_start_matches('-').chars().all(|c| "tvzjJf".contains(c))),
        ),
        "unzip" => reads_if(["-l", "-Z1"].contains(&first)),
        "command" => reads_if(["-v", "-V"].contains(&first)),
        "git" => git(args, exists),
        "npm" | "pnpm" | "yarn" | "bun" => scripts(program, args, exists),
        "npx" | "bunx" | "pnpx" => {
            let rest = &args[args
                .iter()
                .take_while(|arg| ["-y", "--yes", "--no", "--no-install", "--bun"].contains(arg))
                .count()..];
            through(program, rest, exists)
        }
        "uv" | "poetry" | "pipenv" | "bundle" | "hatch" if ["run", "exec"].contains(&first) => {
            through(&format!("{program} {first}"), &args[1..], exists)
        }
        "tsc" | "vue-tsc" | "svelte-check" | "mocha" | "ava" | "knip" | "depcheck" | "pytest"
        | "mypy" | "pyright" | "flake8" | "pylint" | "tox" | "nox" | "ctest" | "rspec"
        | "phpunit" | "shellcheck" | "hadolint" | "actionlint" | "yamllint" | "oxlint"
        | "stylelint" | "eslint" | "vitest" | "jest" | "golangci-lint" => {
            if starts(args, &["--fix", "--write", "--update", "--watch"])
                || (["vitest", "jest"].contains(&program) && any(args, &["-u", "-w"]))
                || is(args, &["watch"])
            {
                family(program)
            } else {
                Checks
            }
        }
        "prettier" | "black" | "isort" => {
            if any(
                args,
                &["--check", "-c", "-l", "--list-different", "--check-only"],
            ) && !any(args, &["--write", "-w"])
            {
                Checks
            } else {
                family(program)
            }
        }
        "ruff" | "biome" => {
            let safe = matches!(
                (program, first),
                ("ruff", "check") | ("biome", "check" | "lint" | "ci")
            ) || first == "format" && any(args, &["--check"]);
            if safe && !starts(args, &["--fix", "--unsafe", "--write", "--apply"]) {
                Checks
            } else {
                family(format!("{program} {first}").trim_end())
            }
        }
        "playwright" | "vite" | "next" | "astro" | "turbo" | "nx" | "ng" => {
            let task = if first == "run" {
                args.get(1).copied().unwrap_or_default()
            } else {
                first
            };
            if is_check(task) && !any(args, &["--watch", "-u", "--update-snapshots"]) {
                Checks
            } else {
                family(format!("{program} {first}").trim_end())
            }
        }
        "cargo" => cargo(args),
        "go" => match first {
            "test" | "build" | "vet" | "list" => Checks,
            "version" => Reads,
            "run" | "fmt" | "generate" => family(format!("go {first}")),
            _ => EXACT,
        },
        "python" | "python3" | "py" => match args {
            ["-V"] => Reads,
            ["-m", module, rest @ ..] => match *module {
                "unittest" | "compileall" => Checks,
                "pip" => does("pip", rest, exists),
                _ => does(module, rest, exists),
            },
            [file, ..] if !file.starts_with('-') => family(format!("{program} {file}")),
            _ => EXACT,
        },
        "pip" | "pip3" => reads_if(["list", "show", "freeze", "check"].contains(&first)),
        "node" => match args {
            ["-v"] | ["--check", _] => Reads,
            ["--test", ..] => Checks,
            [file, ..] if !file.starts_with('-') => family(format!("node {file}")),
            _ => EXACT,
        },
        "tsx" | "ts-node" if !first.is_empty() && !first.starts_with('-') => {
            family(format!("{program} {first}"))
        }
        "bash" | "sh" | "zsh" => match args {
            ["-n", _] => Reads,
            [file, ..] if !file.starts_with('-') => family(format!("{program} {file}")),
            _ => EXACT,
        },
        "deno" => match first {
            "test" | "lint" | "check" => Checks,
            "fmt" if any(args, &["--check"]) => Checks,
            _ => EXACT,
        },
        "make" | "just" | "task" => {
            let options = args
                .iter()
                .any(|arg| arg.starts_with('-') || arg.contains('='));
            if !options && !args.is_empty() && args.iter().all(|target| is_check(target)) {
                Checks
            } else if !options && args.len() <= 1 {
                family(format!("{program} {first}").trim_end())
            } else {
                EXACT
            }
        }
        "gradle" | "./gradlew" | "mvn" | "./mvnw" | "dotnet" | "swift" | "zig" | "mix"
        | "flutter" | "dart" | "composer" | "xcodebuild" => {
            let tasks: Vec<&&str> = args.iter().filter(|arg| !arg.starts_with('-')).collect();
            let known =
                |task: &str| is_check(task) || ["analyze", "assemble", "package"].contains(&task);
            if program == "dotnet" && ["--info", "--list-sdks"].contains(&first) {
                Reads
            } else if [
                "dotnet", "swift", "zig", "mix", "flutter", "dart", "composer",
            ]
            .contains(&program)
            {
                if known(first) {
                    Checks
                } else {
                    EXACT
                }
            } else if !tasks.is_empty() && tasks.iter().all(|task| known(task)) {
                Checks
            } else {
                EXACT
            }
        }
        "cmake" => {
            if first == "--build" {
                Checks
            } else {
                EXACT
            }
        }
        "terraform" => match first {
            "validate" => Checks,
            "destroy" => Destroys,
            _ => EXACT,
        },
        "docker" | "podman" => match args {
            ["ps" | "images" | "version" | "logs", ..] | ["compose", "ps" | "logs", ..] => Reads,
            ["rm" | "rmi" | "prune", ..] | [_, "rm" | "prune" | "remove", ..] => Destroys,
            ["compose", "down", ..] if any(args, &["-v", "--volumes"]) => Destroys,
            ["compose", action @ ("up" | "build" | "restart" | "stop"), ..] => {
                family(format!("{program} compose {action}"))
            }
            _ => EXACT,
        },
        "gh" => match args {
            [_, "delete", ..] => Destroys,
            [what @ ("pr" | "issue" | "run" | "repo" | "release" | "workflow"), action @ ("view" | "list" | "diff" | "checks" | "status"), ..] => {
                family(format!("gh {what} {action}"))
            }
            _ => EXACT,
        },
        "brew" => reads_if(["list", "--prefix", "deps", "--cellar"].contains(&first)),
        "kubectl" => match first {
            "delete" => Destroys,
            _ if args.iter().any(|arg| arg.starts_with("secret")) => EXACT,
            "get" | "describe" | "logs" => family(format!("kubectl {first}")),
            _ => EXACT,
        },
        "mkdir" | "touch" => family(program),
        "crontab" if args.contains(&"-r") => Destroys,
        "diskutil" if ["list", "info"].contains(&first) => Reads,
        _ if deletes(program) => Destroys,
        // A script of the project.
        _ if program.contains('/') => family(program),
        _ => EXACT,
    }
}

/// Programs made to delete, or to write over a disk.
pub fn deletes(program: &str) -> bool {
    matches!(
        program.rsplit('/').next().unwrap_or(program),
        "rm" | "unlink"
            | "shred"
            | "srm"
            | "dd"
            | "truncate"
            | "fdisk"
            | "diskutil"
            | "wipefs"
            | "dropdb"
            | "dropuser"
            | "del"
            | "erase"
            | "rd"
            | "Remove-Item"
    ) || program.starts_with("mkfs")
}

/// A tool started by npx, uv run…: known, or anything the network has.
fn through(launcher: &str, args: &[&str], exists: &dyn Fn(&str) -> bool) -> Does {
    let Some((tool, rest)) = args
        .split_first()
        .filter(|(tool, _)| !tool.starts_with('-'))
    else {
        return EXACT;
    };
    match does(tool, rest, exists) {
        Reads | Checks => Checks,
        // A package of the network, under its full name.
        Asks(Some(_)) if tool.contains('@') => EXACT,
        Asks(Some(name)) => family(format!("{launcher} {name}")),
        other => other,
    }
}

fn scripts(program: &str, args: &[&str], exists: &dyn Fn(&str) -> bool) -> Does {
    // Options before the command: which package it is about.
    let mut rest = args;
    while let Some((option, after)) = rest
        .split_first()
        .filter(|(option, _)| option.starts_with('-'))
    {
        rest = match *option {
            "-s" | "--silent" | "-r" | "--recursive" | "-ws" | "--workspaces" | "-v" => after,
            "-w" | "--workspace" | "--prefix" | "-C" | "--filter" | "-F" | "--cwd" => {
                after.get(1..).unwrap_or_default()
            }
            option if option.contains('=') => after,
            _ => return EXACT,
        };
    }
    let Some((action, after)) = rest.split_first() else {
        return reads_if(args == ["-v"]);
    };
    // `npm test -- -u` writes the snapshots again.
    let writes = any(after, &["-u"]) || starts(after, &["--update", "--fix", "--write"]);
    let script = |name: &str| {
        if is_check(name) && !writes {
            Checks
        } else {
            family(format!("{program} run {name}"))
        }
    };
    match *action {
        "test" | "t" => {
            if writes {
                family(format!("{program} test"))
            } else {
                Checks
            }
        }
        "run" | "run-script" => after
            .first()
            .filter(|name| !name.starts_with('-'))
            .map_or(EXACT, |name| script(name)),
        "start" | "dev" | "stop" => family(format!("{program} {action}")),
        "ls" | "list" | "root" | "why" | "explain" => Reads,
        "install" | "i" | "ci" if plain(after) == 0 => family(format!("{program} {action}")),
        "outdated" | "audit" | "view" | "info" | "search" if !after.contains(&"fix") => {
            family(format!("{program} {action}"))
        }
        "publish" | "unpublish" => Destroys,
        "exec" | "dlx" | "x" => through(&format!("{program} {action}"), after, exists),
        name if ["yarn", "pnpm", "bun"].contains(&program) && is_check(name) && !writes => Checks,
        _ => EXACT,
    }
}

fn cargo(args: &[&str]) -> Does {
    let args = if args.first().is_some_and(|first| first.starts_with('+')) {
        &args[1..]
    } else {
        args
    };
    let first = args.first().copied().unwrap_or_default();
    match first {
        "clippy" if starts(args, &["--fix"]) => family("cargo clippy --fix"),
        "test" | "t" | "build" | "b" | "check" | "c" | "clippy" | "doc" | "bench" | "nextest" => {
            Checks
        }
        "tree" | "metadata" | "-V" => Checks,
        "fmt" if any(args, &["--check"]) => Checks,
        "fmt" | "fix" => family(format!("cargo {first}")),
        "run" | "r" => family("cargo run"),
        "publish" | "yank" => Destroys,
        _ => EXACT,
    }
}

fn git(args: &[&str], exists: &dyn Fn(&str) -> bool) -> Does {
    let mut rest = args;
    let mut elsewhere = false;
    while let Some((option, after)) = rest
        .split_first()
        .filter(|(option, _)| option.starts_with('-'))
    {
        rest = match *option {
            "--no-pager" | "-P" | "--no-optional-locks" => after,
            // The settings of another repository may run programs.
            "-C" => {
                elsewhere = true;
                after.get(1..).unwrap_or_default()
            }
            // `-c` may name any program: only what deletes is still looked for.
            _ => {
                let known = ["reset", "clean", "push", "rm", "restore"];
                let at = after.iter().position(|arg| known.contains(arg));
                return if at.is_some_and(|at| git(&after[at..], exists) == Destroys) {
                    Destroys
                } else {
                    EXACT
                };
            }
        };
    }
    let does = git_action(rest, exists);
    if elsewhere && does == Reads {
        Checks
    } else {
        does
    }
}

fn git_action(args: &[&str], exists: &dyn Fn(&str) -> bool) -> Does {
    let Some((action, args)) = args.split_first() else {
        return EXACT;
    };
    let first = args.first().copied().unwrap_or_default();
    // Options that write a file or run a program, however they are shortened.
    let harmless = !starts(
        args,
        &[
            "--ou",
            "--ext",
            "--textc",
            "--op",
            "-O",
            "--upload-pack",
            "--receive-pack",
            "--exec",
        ],
    );
    match *action {
        "status" | "diff" | "log" | "show" | "rev-parse" | "rev-list" | "ls-files" | "ls-tree"
        | "cat-file" | "blame" | "shortlog" | "describe" | "merge-base" | "for-each-ref"
        | "check-ignore" | "check-attr" | "show-ref" | "name-rev" | "cherry" | "count-objects"
        | "diff-tree" | "diff-index" | "diff-files" | "whatchanged" | "range-diff"
        | "show-branch" | "grep" | "version" => reads_if(harmless),
        "branch" => {
            if short(args, &['D']) || short(args, &['d']) && any(args, &["-f", "--force"]) {
                return Destroys;
            }
            let lists = any(
                args,
                &[
                    "--list",
                    "-l",
                    "--contains",
                    "--merged",
                    "--no-merged",
                    "--points-at",
                ],
            );
            let option = |arg: &&str| {
                [
                    "-a",
                    "-r",
                    "-v",
                    "-vv",
                    "-l",
                    "-av",
                    "-avv",
                    "--all",
                    "--remotes",
                    "--list",
                    "--show-current",
                    "--verbose",
                    "--contains",
                    "--merged",
                    "--no-merged",
                    "--points-at",
                    "--sort",
                    "--format",
                ]
                .contains(&arg.split('=').next().unwrap_or(arg))
            };
            reads_if(args.iter().all(|arg| {
                if arg.starts_with('-') {
                    option(arg)
                } else {
                    lists
                }
            }))
        }
        "tag" => reads_if(
            args.is_empty()
                || any(
                    args,
                    &["-l", "--list", "--sort", "--contains", "--points-at"],
                ) && !short(args, &['d', 'f', 'a', 's', 'm', 'F'])
                    && !starts(args, &["--d", "--fo", "--fi", "--cr"]),
        ),
        "remote" => reads_if(args.is_empty() || args == ["-v"] || first == "get-url"),
        "submodule" => reads_if(first == "status"),
        "stash" => match first {
            "list" | "show" => reads_if(harmless),
            "drop" | "clear" => Destroys,
            _ => EXACT,
        },
        "reflog" => match first {
            "expire" | "delete" => Destroys,
            _ => reads_if(harmless),
        },
        "worktree" => match first {
            "list" => Reads,
            "remove" | "prune" => Destroys,
            _ => EXACT,
        },
        "clean" => {
            if (short(args, &['n']) || any(args, &["--dry-run"]))
                && !short(args, &['f'])
                && !starts(args, &["--f"])
            {
                Reads
            } else {
                Destroys
            }
        }
        "reset" => {
            if starts(args, &["--h", "--mer", "--k"]) {
                Destroys
            } else {
                EXACT
            }
        }
        "restore" => {
            if any(args, &["--staged", "-S"])
                && !any(args, &["--worktree", "-W"])
                && !short(args, &['W'])
            {
                EXACT
            } else {
                Destroys
            }
        }
        // Files named here lose what was changed in them.
        "checkout" => {
            if any(
                args,
                &["--", ".", "-f", "--force", "--ours", "--theirs", "-B"],
            ) || args.iter().any(|arg| !arg.starts_with('-') && exists(arg))
                && !args.contains(&"-b")
            {
                Destroys
            } else {
                EXACT
            }
        }
        "switch" => {
            if any(
                args,
                &["-f", "--force", "--discard-changes", "-C", "--force-create"],
            ) {
                Destroys
            } else {
                EXACT
            }
        }
        "push" => {
            let rewrites = short(args, &['f', 'd'])
                || starts(args, &["--f", "--de", "--mi", "--pru", "+", ":"]);
            if rewrites {
                Destroys
            } else {
                EXACT
            }
        }
        "rm" => {
            if any(args, &["--cached"]) {
                EXACT
            } else {
                Destroys
            }
        }
        "update-ref" | "filter-branch" | "filter-repo" | "prune" | "gc" => Destroys,
        "add" => family("git add"),
        "commit" if !starts(args, &["--am", "--no-v"]) && !short(args, &['n']) => {
            family("git commit")
        }
        "fetch" if harmless && !args.iter().any(|arg| arg.contains("::")) => family("git fetch"),
        _ => EXACT,
    }
}

/// Prints or replaces: neither `w`, `e`, `-i` nor a script in a file.
fn sed_reads(args: &[&str]) -> bool {
    let mut script = None;
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match *arg {
            "-n" | "-E" | "-r" | "-nE" | "-En" | "-nr" => {}
            "-e" | "-ne" => match (rest.next(), script) {
                (Some(text), None) => script = Some(*text),
                _ => return false,
            },
            option if option.starts_with('-') => return false,
            text => script = script.or(Some(text)),
        }
    }
    let Some(script) = script else { return false };
    if script.contains('\n') {
        return false;
    }
    let replaces = |script: &str| {
        let Some(mark) = script
            .strip_prefix('s')
            .and_then(|rest| rest.chars().next())
            .filter(|mark| "/|#,:@".contains(*mark))
        else {
            return false;
        };
        let parts: Vec<&str> = script[2..].split(mark).collect();
        matches!(parts[..], [_, _, flags] if flags.chars().all(|c| "gIp0123456789".contains(c)))
    };
    script
        .split(';')
        .map(str::trim)
        .all(|part| SED.is_match(part) || replaces(part))
}

fn awk_reads(args: &[&str]) -> bool {
    let mut rest = args.iter();
    let program = loop {
        match rest.next() {
            Some(&"-F" | &"-v") => {
                rest.next();
            }
            Some(arg) if arg.starts_with("-F") => {}
            Some(arg) if arg.starts_with('-') => return false,
            Some(program) => break *program,
            None => return false,
        }
    };
    !["system", "getline", "ENVIRON", "|", ">", "@", "close"]
        .iter()
        .any(|word| program.contains(word))
        && !rest.any(|arg| arg.starts_with('-'))
}
