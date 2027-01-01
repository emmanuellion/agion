//! One line per command: what it does decides who is asked.
#![cfg(not(windows))]

use super::*;

/// A project with a folder, a script, a key and a branch that has the name of
/// no file.
fn project() -> (tempfile::TempDir, ToolContext) {
    let tmp = tempfile::tempdir().unwrap();
    for file in ["src/a.rs", "scripts/go.sh", ".env", ".env.example", "a.txt"] {
        let path = tmp.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }
    let ctx = crate::tools::test_context(tmp.path());
    (tmp, ctx)
}

fn read(ctx: &ToolContext, command: &str) -> Verdict {
    judge(ctx, command, &ctx.guard.workspace)
}

/// The kinds a command can be allowed by, `!` when only itself can.
fn kinds(ctx: &ToolContext, command: &str) -> String {
    let workspace = &ctx.guard.workspace;
    read(ctx, command).families.map_or("!".into(), |found| {
        let name = |(kind, folder): &(String, PathBuf)| match folder
            .strip_prefix(workspace)
            .unwrap()
            .to_string_lossy()
        {
            inside if inside.is_empty() => kind.clone(),
            inside => format!("{kind} @{inside}"),
        };
        found.iter().map(name).collect::<Vec<_>>().join(", ")
    })
}

#[test]
fn what_only_reads_goes_alone() {
    let (_tmp, ctx) = project();
    for command in [
        "ls -la src",
        "cat a.txt | head -5 && wc -l < a.txt",
        "git status --short; git diff HEAD~1 -- src/a.rs",
        "git log --oneline -20 | grep fix 2>/dev/null",
        "cd src && ls && cd .. && pwd",
        "rg -n 'fn main' src || true",
        "grep -rn TODO src",
        "find . -name '*.rs' -not -path './target/*'",
        "sed -n '1,20p' a.txt",
        "awk '{print $1}' a.txt",
        "cat .env.example",
        "git branch --show-current",
        "/usr/bin/grep x a.txt",
        "RUST_LOG=debug git log -1",
        "time ls",
        "timeout 5 ls",
        "node --version",
        "rtk git status && rtk bypass cat a.txt",
    ] {
        let verdict = read(&ctx, command);
        assert_eq!(
            (verdict.level, verdict.why.as_deref()),
            (Level::Reads, None),
            "{command}"
        );
    }
}

#[test]
fn what_runs_the_project_goes_alone_only_when_it_is_held() {
    let (_tmp, mut ctx) = project();
    let checks = [
        "npm test",
        "npm run lint",
        "npx tsc --noEmit",
        "cargo test --lib agent",
        "cargo clippy 2>&1 | tail -5",
        "go vet ./...",
        "python -m pytest -q",
        "make test",
    ];
    for command in checks {
        let verdict = read(&ctx, command);
        assert_eq!(verdict.level, Level::Checks, "{command}");
        assert!(verdict.why.is_some(), "{command}");
    }
    ctx.sandbox_enabled = true;
    for command in checks {
        assert_eq!(
            read(&ctx, command).why.is_none(),
            crate::sandbox::available(),
            "{command}"
        );
    }
    // The scripts that go further than their name keep asking.
    for command in [
        "npm run deploy",
        "npm run test:update",
        "npm test -- -u",
        "npx vitest -u",
        "cargo run",
        "cargo clippy --fix",
    ] {
        assert_eq!(read(&ctx, command).level, Level::Asks, "{command}");
    }
}

#[test]
fn what_deletes_asks_each_time() {
    let (_tmp, ctx) = project();
    for command in [
        "rm a.txt",
        "ls && rm -rf src",
        "/bin/rm a.txt",
        "rtk bypass rm a.txt",
        "sudo rm a.txt",
        "find . -name '*.o' -delete",
        "find . -exec rm {} +",
        "ls | xargs rm",
        "sh -c 'rm -rf src'",
        "git reset --hard",
        "git -C src reset --hard HEAD~1",
        "git -c x=y clean -fd",
        "git clean -fd",
        "git checkout -- a.txt",
        "git checkout a.txt",
        "git push --force",
        "git push origin +main",
        "git branch -D old",
        "git stash drop",
        "dd if=/dev/zero of=a.txt",
        "npm publish",
        "echo $(rm a.txt)",
        "for f in *; do rm \"$f\"; done",
    ] {
        let verdict = read(&ctx, command);
        assert_eq!(verdict.level, Level::Destroys, "{command}");
        assert!(verdict.why.is_some(), "{command}");
        assert_eq!(verdict.families, None, "{command}");
    }
}

/// What hides behind a word that looks harmless.
#[test]
fn what_could_do_more_than_it_says_asks() {
    let (_tmp, ctx) = project();
    for command in [
        "echo x > a.txt",
        "cat a.txt | tee b.txt",
        "ls $(touch b)",
        "ls `touch b`",
        "ls <(touch b)",
        "find . -exec touch b +",
        "find . -fprint b",
        "sort -o a.txt a.txt",
        "sed -i s/x/y/ a.txt",
        "sed -n 'w b' a.txt",
        "sed 's/x/touch b/e' a.txt",
        "awk 'BEGIN{system(\"touch b\")}'",
        "git diff --output=b",
        "git log --ext-diff",
        "git -c core.pager='touch b' log",
        "git grep -O x",
        "PATH=. ls",
        "LD_PRELOAD=./x.so ls",
        "GIT_EXTERNAL_DIFF=./x git diff",
        "env X=1 ls",
        "./ls",
        "scripts/ls",
        "rg --pre ./x y",
        "xargs ls",
        "python -c 'print(1)'",
        "node -e 1",
        "bash -c ls",
        "curl https://a.fr",
        "date 0101",
        "unknown",
        "ls & touch b",
        "ls\ntouch b",
        "if true; then touch b; fi",
        "ls 'unclosed",
    ] {
        let verdict = read(&ctx, command);
        assert!(
            verdict.level >= Level::Asks && verdict.why.is_some(),
            "{command}: {verdict:?}"
        );
    }
}

#[test]
fn a_file_with_keys_or_out_of_reach_asks() {
    let (tmp, ctx) = project();
    std::os::unix::fs::symlink(tmp.path().join(".env"), tmp.path().join("notes.txt")).unwrap();
    for command in [
        "cat .env",
        "cat ~/.ssh/id_rsa",
        "head -1 < .env",
        "grep KEY .env*",
        "cat notes.txt",
        "cd src && cat ../.env",
        "tar cf x.tar ~/.aws",
        "cat \".env\"",
        "cat .e''nv",
    ] {
        let verdict = read(&ctx, command);
        assert!(
            verdict.level >= Level::Asks && verdict.private.is_some() && verdict.why.is_some(),
            "{command}: {verdict:?}"
        );
    }
    assert!(read(&ctx, "cat .env").why.unwrap().contains(".env"));
}

#[test]
fn a_kind_is_allowed_in_its_folder() {
    let (_tmp, ctx) = project();
    for (command, expected) in [
        ("cargo run -- --port 3", "cargo run"),
        ("npm run dev", "npm run dev"),
        ("npx prettier --write src", "npx prettier"),
        ("git add src && git commit -m 'x y'", "git add, git commit"),
        ("cd src && cargo run", "cargo run @src"),
        ("cargo test --lib | tail -3", "cargo test"),
        ("scripts/go.sh fast", "scripts/go.sh"),
        ("mkdir -p src/b", "mkdir"),
        // Reading asks for nothing, and adds nothing to the rule.
        ("ls && mkdir b", "mkdir"),
        // Out of the project, or not known: this command and no other.
        ("mkdir ~/b", "!"),
        ("git push", "!"),
        ("curl https://a.fr", "!"),
        ("cargo run && curl https://a.fr", "!"),
        ("X=1 cargo run", "!"),
        ("git commit --amend", "!"),
        ("ls", ""),
    ] {
        assert_eq!(kinds(&ctx, command), expected, "{command}");
    }
}

/// The wrapper is what the user reads about, not what it wraps.
#[test]
fn the_reason_names_what_is_to_blame() {
    let (_tmp, ctx) = project();
    for (command, word) in [
        ("xargs ls", "xargs"),
        ("PATH=. ls", "PATH"),
        ("unknown -x", "unknown"),
        ("git reset --hard", "git"),
        ("ls && rm a.txt", "rm"),
    ] {
        let why = read(&ctx, command).why.unwrap();
        assert!(why.contains(&format!("« {word} »")), "{command}: {why}");
    }
}
