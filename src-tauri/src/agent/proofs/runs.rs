//! What the journal of a conversation shows of the checks that ran: which
//! kind, how each one ended, and the line that sums it up.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::sessions::Message;

use super::Kind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Passed,
    Failed,
    Unclear,
}

#[derive(Debug, Clone)]
pub struct Run {
    pub kinds: Vec<Kind>,
    /// The part of the command that checks.
    pub command: String,
    pub outcome: Outcome,
    pub started: i64,
    pub ended: i64,
    /// In the background: files may have changed while it ran.
    pub apart: bool,
    /// A script of its own, which may be anything.
    pub script: bool,
    output: String,
}

impl Run {
    pub fn checks(&self) -> bool {
        self.kinds
            .iter()
            .any(|kind| matches!(kind, Kind::Tests | Kind::Build | Kind::Analysis))
    }

    /// Its output counts `number` tests that passed: « 27 passed », « pass 27 ».
    pub fn counts(&self, number: &str) -> bool {
        static COUNTED: LazyLock<Regex> =
            LazyLock::new(|| regex(r"(?i)\b(\d+) (?:tests? )?(?:pass|ok\b)|\bpass(?:ed)?:? (\d+)"));
        COUNTED.captures_iter(&self.output).any(|found| {
            found
                .get(1)
                .or(found.get(2))
                .is_some_and(|told| told.as_str() == number)
        })
    }

    /// The line of its output that says the most on `kind`.
    pub fn says(&self, kind: Kind) -> Option<String> {
        let line = match self.outcome {
            Outcome::Passed => {
                let (_, sums) = SUMS.iter().find(|(known, _)| *known == kind)?;
                sums.find_iter(&self.output).last()?.as_str()
            }
            Outcome::Failed => {
                let found = FAILED_COUNT
                    .find_iter(&self.output)
                    .last()
                    .or_else(|| FAILURES.find_iter(&self.output).last())?;
                let start = self.output[..found.start()]
                    .rfind('\n')
                    .map_or(0, |at| at + 1);
                let end = self.output[found.end()..]
                    .find('\n')
                    .map_or(self.output.len(), |at| found.end() + at);
                &self.output[start..end]
            }
            Outcome::Unclear => return None,
        };
        let line = line.trim().trim_matches(['=', '-', ' ']);
        (!line.is_empty()).then(|| line.to_string())
    }

    /// Its output holds `number`.
    pub fn holds(&self, number: &str) -> bool {
        let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        self.output.match_indices(number).any(|(at, _)| {
            let before = self.output[..at].chars().next_back();
            let after = self.output[at + number.len()..].chars().next();
            digits(number)
                && !before.is_some_and(|c| c.is_ascii_digit())
                && !after.is_some_and(|c| c.is_ascii_digit())
        })
    }
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap()
}

/// What only wraps a command, before it.
static WRAPPER: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r#"^(?:[({!]|(?:then|do|if|time|nohup|command|exec|env|sudo|nice|caffeinate(?: -\S+)*|rtk(?: bypass| proxy)?|timeout(?: -\S+)* \S+|npx|bunx|pnpx|npm exec|pnpm exec|pnpm dlx|yarn exec|uv run|poetry run|pipenv run|hatch run|bundle exec|python3? -m)(?: --?(?:yes|no|no-install|bun|y|package=\S+|with \S+|frozen))*\s|[A-Za-z_]\w*=(?:"[^"]*"|'[^']*'|\S*)\s)\s*"#,
    )
});

const NPM: &str = r"^(?:npm|pnpm|yarn|bun)(?: (?:--prefix|-C|--filter|-F|-w|--workspace|--cwd) \S+| -\S+)*(?: run| run-script)?(?: -\S+)*";

static KINDS: LazyLock<[(Kind, Regex); 3]> = LazyLock::new(|| {
    let any = |patterns: &[String]| regex(&format!("(?:{})", patterns.join("|")));
    [
        (
            Kind::Tests,
            any(&[
                format!(r"{NPM} (?:t|(?:\S+[:._-])?(?:tests?|unit|e2e|spec|coverage)(?:[:._-]\S*)?)(?:\s|$)"),
                r"^\S*?\b(?:vitest|jest|mocha|ava|c8|nyc|cypress|playwright test|pytest|unittest|tox|nox|ctest|rspec|phpunit|karma)\b".into(),
                r"^cargo(?: \+\S+)? (?:test|t|nextest)\b".into(),
                r"^(?:go|deno|bun) test\b".into(),
                r"^node .*--test\b".into(),
                r"^(?:make|just|task)\b.*\b(?:tests?|check)\b".into(),
                r"^(?:gradle|\./gradlew|mvn|\./mvnw|xcodebuild|dotnet|swift|zig|mix|flutter|dart|composer|bazel|rake|sbt)\b.*\b(?:tests?|check|verify)\b".into(),
                r"^(?:node|python3?|tsx|ts-node|bash|sh|zsh|ruby|php|deno run|bun(?: run)?)(?: -\S+)* \S*(?:test|spec)\S*".into(),
            ]),
        ),
        (
            Kind::Build,
            any(&[
                format!(r"{NPM} (?:\S+[:._-])?(?:build|compile|bundle|package|dist)(?:[:._-]\S*)?(?:\s|$)"),
                r"^\S*?\b(?:webpack|rollup|esbuild|tsup|electron-builder|tsc|vue-tsc)\b".into(),
                r"^\S*?\b(?:vite|next|astro|nuxt|ng|turbo|turbo run|nx|parcel|tauri|expo|docker|docker compose|swift|dotnet|zig|flutter|bazel|hugo|mkdocs) build\b".into(),
                // These compile what they run or look at.
                r"^cargo(?: \+\S+)? (?:build|b|check|c|clippy|test|t|run|r|nextest|bench|tauri)\b".into(),
                r"^go (?:build|test|vet|run)\b".into(),
                r"^(?:gcc|g\+\+|cc|clang|clang\+\+|javac|rustc|swiftc|make|cmake --build|xcodebuild|msbuild|ninja|swift test|dotnet test)(?:\s|$)".into(),
                r"^(?:gradle|\./gradlew|mvn|\./mvnw)\b.*\b(?:build|assemble\w*|package|compile\w*|install|verify|test)\b".into(),
            ]),
        ),
        (
            Kind::Analysis,
            any(&[
                format!(r"{NPM} (?:\S+[:._-])?(?:lint|type-?check|types|tsc|check|prettier|format[:-]check|fmt[:-]check)(?:[:._-]\S*)?(?:\s|$)"),
                r"^\S*?\b(?:eslint|tsc|vue-tsc|svelte-check|prettier|biome|oxlint|stylelint|ruff|mypy|pyright|flake8|pylint|black|isort|shellcheck|hadolint|actionlint|yamllint|golangci-lint|knip|phpstan|rubocop|ktlint|swiftlint)\b".into(),
                r"^cargo(?: \+\S+)? (?:clippy|fmt|check|c)\b".into(),
                r"^(?:go vet|gofmt|deno (?:lint|check|fmt)|terraform validate)\b".into(),
            ]),
        ),
    ]
});
static SCRIPT: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"^(?:node|python3?|tsx|ts-node|bash|sh|zsh|ruby|php|perl|deno|bun|\./\S+)(?:\s|$)")
});
static SEES: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)playwright|puppeteer|chrom(e|ium)|headless|screencapture|webkit|selenium")
});

/// The lines that sum up a success, for each kind.
static SUMS: LazyLock<[(Kind, Regex); 3]> = LazyLock::new(|| {
    [
        (
            Kind::Tests,
            regex(
                r"(?im)^.*(?:\b[1-9]\d* (?:tests? )?(?:passed|passing)\b|test result: ok|# pass [1-9]|ℹ pass [1-9]|^OK\b).*$",
            ),
        ),
        (
            Kind::Build,
            regex(
                r"(?im)^.*(?:\bbuilt in\b|BUILD SUCCESS|compiled successfully|^\s*Finished\b).*$",
            ),
        ),
        (
            Kind::Analysis,
            regex(
                r"(?im)^.*(?:All checks passed|no issues found|All matched files use Prettier|\b0 (?:errors?|problems?)\b|^\s*Finished\b).*$",
            ),
        ),
    ]
});
/// « 5 failed, 4937 passed » says more than « error: test failed ».
static FAILED_COUNT: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?im)^.*\b[1-9]\d* (?:tests? )?(?:failed|failing|errors?|problems?)\b.*$")
});
/// Counts of a summary: « 3 failed ».
static FAILURES: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?im)\b[1-9]\d* (?:tests? )?(?:failed|failing|failures?|échecs?|errors?|erreurs?)\b|\bfail(?:ures?|ed)?[:=]? [1-9]|^# fail [1-9]|test result: FAILED|error TS\d+|^error\[E\d+\]|^error: (?:could not compile|test failed|aborting)|npm ERR!|npm error|^make: \*\*\*|BUILD FAILED|✖ [1-9]\d* problems?",
    )
});
static SUCCESSES: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?im)^.*(?:\b[1-9]\d* (?:tests? )?(?:passed|passing)\b|test result: ok|# pass [1-9]|ℹ pass [1-9]|^OK\b|^ok\s+\S+|BUILD SUCCESS|\bbuilt in\b|^\s*Finished\b|All checks passed|no issues found|compiled successfully|All matched files use Prettier|\b0 (?:errors?|problems?)\b).*$",
    )
});
static WRONG: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?im)^(?:error|FAIL|FAILED|fatal|panic)\b|Traceback \(most recent|command not found|No such file or directory|Cannot find module|AssertionError",
    )
});
/// `echo "code $?"` after the check.
static TOLD_CODE: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?im)(?:exit|code|status|rc|statut)\w*\W{0,4}(\d{1,3})\s*$"));

#[derive(Debug, PartialEq)]
struct Part {
    text: String,
    /// What joins it to the next: `&&`, `||`, `|`, `;`, or nothing.
    then: &'static str,
}

/// The commands of a line and what joins them. It only looks for names:
/// what it misreads is told as unclear, or missed.
fn parts(command: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut text = String::new();
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    let mut heredocs: Vec<String> = Vec::new();
    let mut close = |text: &mut String, then: &'static str| {
        let kept = std::mem::take(text);
        if !kept.trim().is_empty() {
            parts.push(Part {
                text: kept.trim().into(),
                then,
            });
        }
    };
    while let Some(c) = chars.next() {
        if let Some(open) = quote {
            text.push(c);
            if c == '\\' && open == '"' {
                text.extend(chars.next());
            } else if c == open {
                quote = None;
            }
            continue;
        }
        match c {
            '\\' => {
                if chars.next_if_eq(&'\n').is_some() {
                    text.push(' ');
                } else {
                    text.push(c);
                    text.extend(chars.next());
                }
            }
            '\'' | '"' => {
                quote = Some(c);
                text.push(c);
            }
            '#' if text.is_empty() || text.ends_with([' ', '\t']) => {
                while chars.next_if(|c| *c != '\n').is_some() {}
            }
            '<' if chars.peek() == Some(&'<') => {
                chars.next();
                chars.next_if_eq(&'-');
                while chars.next_if_eq(&' ').is_some() {}
                let mut word = String::new();
                while let Some(c) = chars.next_if(|c| c.is_alphanumeric() || "_'\"".contains(*c)) {
                    word.push(c);
                }
                heredocs.push(word.trim_matches(['\'', '"']).to_string());
            }
            '\n' => {
                close(&mut text, ";");
                // The text given to the command is not a command.
                for end in std::mem::take(&mut heredocs) {
                    loop {
                        let mut line = String::new();
                        while let Some(c) = chars.next_if(|c| *c != '\n') {
                            line.push(c);
                        }
                        if chars.next().is_none() || line.trim() == end {
                            break;
                        }
                    }
                }
            }
            ';' => close(&mut text, ";"),
            '|' => {
                let or = chars.next_if_eq(&'|').is_some();
                chars.next_if_eq(&'&');
                close(&mut text, if or { "||" } else { "|" });
            }
            '&' if chars.next_if_eq(&'&').is_some() => close(&mut text, "&&"),
            '&' if text.ends_with('>') || chars.peek() == Some(&'>') => text.push(c),
            '&' => close(&mut text, ";"),
            c => text.push(c),
        }
    }
    close(&mut text, "");
    parts
}

/// A command without what wraps it.
fn bare(text: &str) -> &str {
    let mut text = text.trim();
    while let Some(found) = WRAPPER.find(text).filter(|found| found.end() > 0) {
        text = &text[found.end()..];
    }
    if text.contains('(') {
        text
    } else {
        text.trim_end_matches([')', ' '])
    }
}

fn kinds_of(text: &str) -> Vec<Kind> {
    // « grep pytest » names a check and runs none.
    KINDS
        .iter()
        .filter(|(_, pattern)| pattern.is_match(text))
        .map(|(kind, _)| *kind)
        .collect()
}

/// How the check at `at` ended, by the code when it is its own, else by what it wrote.
fn outcome(parts: &[Part], at: usize, code: Option<i64>, output: &str, whole: &str) -> Outcome {
    let after = &parts[at..];
    let pipefail = whole.contains("pipefail");
    let strict = parts[..at].iter().any(|part| {
        part.text.starts_with("set -")
            && part
                .text
                .split_whitespace()
                .nth(1)
                .is_some_and(|flags| flags.contains('e'))
    });
    // What follows runs only if it succeeded, or takes its code.
    let mut own = true;
    for (index, part) in after.iter().enumerate() {
        let last = index + 1 == after.len();
        own &=
            last || part.then == "&&" || part.then == "|" && pipefail || part.then == ";" && strict;
    }
    let last = at + 1 == parts.len();
    let alone = checks(parts) <= 1;
    if own && code == Some(0) {
        return Outcome::Passed;
    }
    if own && last && code.is_some() {
        return Outcome::Failed;
    }
    // `check; echo $?`
    if parts[at].then == ";"
        && parts
            .get(at + 1)
            .is_some_and(|next| next.text.contains("$?"))
    {
        if let Some(told) = TOLD_CODE.captures(output).filter(|_| alone) {
            return if &told[1] == "0" {
                Outcome::Passed
            } else {
                Outcome::Failed
            };
        }
    }
    if FAILURES.is_match(output) || WRONG.is_match(output) && !SUCCESSES.is_match(output) {
        // With several checks in one command, which one failed is not known.
        if alone {
            Outcome::Failed
        } else {
            Outcome::Unclear
        }
    } else if SUCCESSES.is_match(output) {
        Outcome::Passed
    } else {
        Outcome::Unclear
    }
}

fn checks(parts: &[Part]) -> usize {
    parts
        .iter()
        .filter(|part| !kinds_of(bare(&part.text)).is_empty())
        .count()
}

fn strip_colors(text: &str) -> String {
    static COLOR: LazyLock<Regex> = LazyLock::new(|| regex(r"\x1b\[[0-9;]*[A-Za-z]"));
    COLOR.replace_all(text, "").into_owned()
}

/// What a command of the journal is, once it ended.
struct Ended<'a> {
    command: &'a str,
    code: Option<i64>,
    output: String,
    started: i64,
    ended: i64,
    apart: bool,
}

fn push_command(runs: &mut Vec<Run>, ended: Ended) {
    let output = strip_colors(&ended.output);
    let parts = parts(ended.command);
    let before = runs.len();
    for (at, part) in parts.iter().enumerate() {
        let text = bare(&part.text);
        let mut kinds = kinds_of(text);
        let script = kinds.is_empty() && SCRIPT.is_match(text);
        if kinds.is_empty() && !script {
            continue;
        }
        if SEES.is_match(ended.command) {
            kinds.push(Kind::Page);
        }
        let outcome = outcome(&parts, at, ended.code, &output, ended.command);
        runs.push(Run {
            command: part.text.trim_start_matches(['(', '{', ' ']).into(),
            outcome,
            started: ended.started,
            ended: ended.ended,
            apart: ended.apart,
            script,
            output: String::new(),
            kinds,
        });
    }
    if runs.len() == before {
        runs.push(Run {
            command: ended.command.into(),
            kinds: if SEES.is_match(ended.command) {
                vec![Kind::Page]
            } else {
                Vec::new()
            },
            outcome: Outcome::Unclear,
            started: ended.started,
            ended: ended.ended,
            apart: ended.apart,
            script: false,
            output: String::new(),
        });
    }
    for run in &mut runs[before..] {
        run.kinds.extend([Kind::Look, Kind::Tried]);
        run.output.clone_from(&output);
    }
}

/// Said to the agent when a command of the background ends.
static ENDED_APART: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?s)^\(Agion\) La commande en arrière-plan \d+ est terminée, code (-?\d+)\.\n([^\n]*)\n(.*)$",
    )
});

/// Tools that change or tell something, and look at nothing.
const BLIND: [&str; 12] = [
    "update_plan",
    "write_file",
    "edit_file",
    "apply_patch",
    "delete_path",
    "move_path",
    "office_create",
    "office_edit",
    "download_file",
    "remember",
    "ask_user",
    "use_tool",
];
const ACTS: [&str; 8] = [
    "run_python",
    "speed_up",
    "http_request",
    "browse",
    "browser_session",
    "computer",
    "command_status",
    "launch_site",
];

/// The commands and looks of a conversation, in order.
pub fn of(messages: &[Message]) -> Vec<Run> {
    let mut runs = Vec::new();
    for message in messages {
        let content = message.content.as_deref().unwrap_or_default();
        if message.role == "user" {
            if let Some(told) = ENDED_APART.captures(content) {
                let command = told.get(2).map_or("", |command| command.as_str());
                push_command(
                    &mut runs,
                    Ended {
                        command,
                        code: told[1].parse().ok(),
                        output: told[3].into(),
                        started: message.created_at,
                        ended: message.created_at,
                        apart: true,
                    },
                );
            }
            continue;
        }
        if message.role != "tool" {
            continue;
        }
        let meta = message.meta.as_ref();
        let field = |name: &str| meta.map(|meta| &meta[name]).unwrap_or(&Value::Null);
        let tool = field("tool")
            .as_str()
            .or(message.name.as_deref())
            .unwrap_or_default();
        let ended = message.created_at;
        let started = ended - field("duration_ms").as_i64().unwrap_or(0);
        let whole: Value = serde_json::from_str(content).unwrap_or(Value::Null);
        let result = &whole["result"];
        let command = result["command"]
            .as_str()
            .or(field("args")["command"].as_str());
        if let Some(command) =
            command.filter(|_| ["run_command", "command_status", "launch_site"].contains(&tool))
        {
            if result["running"] == true {
                continue;
            }
            let failed = whole["ok"] == false;
            let error = whole["error"].as_str().unwrap_or_default();
            // Another agent gives its code in the text of the failure, and nothing when all went well.
            let told = error
                .strip_prefix("Exit code ")
                .and_then(|rest| rest.split_whitespace().next()?.parse().ok());
            let own = result["output"].is_string() && tool == "run_command";
            let code = result["exit_code"].as_i64().or(told).or(own.then_some(0));
            if failed && told.is_none() && !error.contains("interrompue") {
                // Refused, or never started.
                continue;
            }
            let texts = [
                &result["stdout"],
                &result["stderr"],
                &result["output"],
                &whole["error"],
            ]
            .map(|text| text.as_str().unwrap_or_default());
            let output = if whole.is_null() {
                content.to_string()
            } else {
                texts.join("\n")
            };
            let seconds = result["seconds"]
                .as_i64()
                .map(|seconds| ended - seconds * 1000);
            push_command(
                &mut runs,
                Ended {
                    command,
                    code,
                    output,
                    started: seconds.unwrap_or(started),
                    ended,
                    apart: seconds.is_some(),
                },
            );
            continue;
        }
        if field("is_error") == true || whole["ok"] == false {
            continue;
        }
        let mut run = Run {
            kinds: Vec::new(),
            command: field("summary").as_str().unwrap_or(tool).into(),
            outcome: Outcome::Passed,
            started,
            ended,
            apart: false,
            script: tool == "run_python",
            output: strip_colors(content),
        };
        // What a sub-agent ran: its steps are kept, not what they gave.
        for step in field("agent")["steps"].as_array().into_iter().flatten() {
            let summary = step["summary"].as_str().unwrap_or_default();
            let command = summary
                .split_once(" : ")
                .map_or(summary, |(_, command)| command)
                .trim_matches('`');
            for part in parts(command) {
                let kinds = kinds_of(bare(&part.text));
                let at = step["at"].as_i64().unwrap_or(started);
                if !kinds.is_empty() {
                    runs.push(Run {
                        kinds,
                        command: part.text,
                        outcome: Outcome::Unclear,
                        started: at,
                        ended: at + step["duration_ms"].as_i64().unwrap_or(0),
                        output: String::new(),
                        ..run.clone()
                    });
                }
            }
        }
        if !BLIND.contains(&tool) {
            run.kinds.push(Kind::Look);
        }
        let other = tool.starts_with("mcp__") || field("agent").is_object();
        if ACTS.contains(&tool) || other {
            run.kinds.push(Kind::Tried);
        }
        if tool == "diagnostics" {
            run.kinds.push(Kind::Analysis);
            run.outcome = Outcome::Unclear;
        }
        if ["browse", "browser_session", "computer", "screenshot"].contains(&tool)
            || tool.starts_with("mcp__")
                && (tool.contains("browser")
                    || tool.contains("chrome")
                    || tool.contains("playwright"))
        {
            run.kinds.push(Kind::Page);
        }
        if !run.kinds.is_empty() {
            runs.push(run);
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(command: &str) -> Vec<Kind> {
        parts(command)
            .iter()
            .flat_map(|part| kinds_of(bare(&part.text)))
            .collect()
    }

    #[test]
    fn a_check_is_known_by_its_command() {
        use Kind::*;
        for (command, expected) in [
            ("npm test", vec![Tests]),
            (
                "cd app && CI=1 npm run test:unit -- --run 2>&1 | tail -5",
                vec![Tests],
            ),
            ("npx vitest run --exclude 'a|b'", vec![Tests]),
            ("node_modules/.bin/jest a", vec![Tests]),
            ("python3 -m pytest -q", vec![Tests]),
            ("uv run pytest", vec![Tests]),
            ("PATH=/x:$PATH cargo test --lib", vec![Tests, Build]),
            ("cargo clippy --all-targets", vec![Build, Analysis]),
            ("npm run build", vec![Build]),
            ("npx tsc --noEmit", vec![Build, Analysis]),
            ("pnpm --filter web lint", vec![Analysis]),
            ("make", vec![Build]),
            ("timeout 60 go test ./...", vec![Tests, Build]),
            ("node /tmp/spec_a.js", vec![Tests]),
            ("(cd b; npm run e2e)", vec![Tests]),
            ("grep -rn pytest src", vec![]),
            ("cat package.json # npm test", vec![]),
            ("echo 'npm test && ok'", vec![]),
            ("cat > a.sh <<'EOF'\nnpm test\nEOF\nls", vec![]),
            ("git commit -m \"tests; npm test\"", vec![]),
            ("npm install", vec![]),
        ] {
            assert_eq!(kinds(command), expected, "{command}");
        }
    }

    #[test]
    fn a_code_that_is_not_its_own_proves_nothing() {
        let end = |command: &str, code: i64, output: &str| {
            let mut runs = Vec::new();
            push_command(
                &mut runs,
                Ended {
                    command,
                    code: Some(code),
                    output: output.into(),
                    started: 0,
                    ended: 1,
                    apart: false,
                },
            );
            runs.into_iter().find(Run::checks).unwrap().outcome
        };
        assert_eq!(end("npm test", 0, ""), Outcome::Passed);
        assert_eq!(end("npm test", 1, "12 passing"), Outcome::Failed);
        assert_eq!(end("npm test && git status", 0, ""), Outcome::Passed);
        assert_eq!(end("npm test | tail -3", 0, "..."), Outcome::Unclear);
        assert_eq!(
            end("set -o pipefail; npm test | tail -3", 0, "..."),
            Outcome::Passed
        );
        assert_eq!(
            end("npm test | tail -3", 0, "2 failed, 9 passed"),
            Outcome::Failed
        );
        assert_eq!(
            end("npm test | tail -3", 0, "0 failed, 9 passed"),
            Outcome::Passed
        );
        assert_eq!(
            end("npm test || true", 0, "Error: Cannot find module 'x'"),
            Outcome::Failed
        );
        assert_eq!(
            end("npm test; echo \"code $?\"", 0, "rien\ncode 1"),
            Outcome::Failed
        );
        assert_eq!(
            end("npm test; echo \"code $?\"", 0, "rien\ncode 0"),
            Outcome::Passed
        );
        assert_eq!(end("npm test && npm run x", 1, "9 passed"), Outcome::Passed);
        // Which of the two failed is not known.
        assert_eq!(
            end("npm run build && npm test", 1, "error TS2339: x"),
            Outcome::Unclear
        );
        assert_eq!(end("npm test; ls", 0, ""), Outcome::Unclear);
    }
}
