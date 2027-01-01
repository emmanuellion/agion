use serde_json::json;

use super::*;
use crate::sessions::Message;

const KEY_LIKE: &str = "ghp_9dK2mQ7rT4vW8yZ1bN6cX3fH5jL0pS2uA7eG";

#[test]
fn a_file_with_keys_is_known_by_its_name() {
    for path in [
        ".env",
        "web/.env.local",
        "/Users/a/.ssh/config",
        "/Users/a/.aws/credentials",
        "a/server.pem",
        ".npmrc",
        "/Users/a/Library/Messages/chat.db",
        "/Users/a/Library/Application Support/com.agion.app/sync/key",
        "Login Data",
    ] {
        assert!(holds_keys(Path::new(path)), "{path}");
    }
    for path in [
        ".env.example",
        "src/env.ts",
        "/Users/a/.ssh/id_rsa.pub",
        "keys.md",
        "package.json",
        "src/config.json",
        "a/.config/nvim/init.lua",
    ] {
        assert!(!holds_keys(Path::new(path)), "{path}");
    }
}

/// A pattern over a whole tree is judged by its words: walking the home folder
/// to find out what it matches took 39 seconds.
#[test]
fn a_pattern_is_read_without_walking_the_tree() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("a/b")).unwrap();
    for file in ["a/b/server.pem", "a/x.txt", "a/b/y.txt"] {
        std::fs::write(tmp.path().join(file), "x").unwrap();
    }
    let ctx = crate::tools::test_context(tmp.path());
    let keys = |word: &str| named(&ctx, word, &ctx.guard.workspace).is_some();
    assert!(keys("a/b/*") && !keys("a/*.txt"));
    for word in ["**/*.pem", "~/**/.env*", "*/*/id_*", "~/*/.ssh/*"] {
        assert!(keys(word), "{word}");
    }
    for word in ["**/*.txt", "~/**/*", "src/**/index.*"] {
        assert!(!keys(word), "{word}");
    }
}

#[test]
fn a_made_up_key_is_not_one() {
    assert!(has_key(&format!("token: {KEY_LIKE}")));
    for text in [
        "sk-abcdefghijklmnopqrstuvwxyz",
        "ghp_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx",
        "sk-your-key-goes-here-please",
        "-----BEGIN PRIVATE KEY-----\n...",
        "sk-12345678901234567890",
    ] {
        assert!(!has_key(text), "{text}");
    }
}

fn fetch(ctx: &ToolContext, url: &str) -> bool {
    leaves(ctx, &json!({ "url": url })).is_some()
}

#[test]
fn a_request_asks_once_a_key_was_read() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(".env"), "A=1").unwrap();
    let ctx = crate::tools::test_context(tmp.path());
    ctx.ledger().hear("regarde https://a.fr/page.");
    let ok = |result: Value| json!({"ok": true, "result": result}).to_string();
    // Nothing secret yet: only an address that carries a lot asks.
    ctx.ledger().note(
        &ctx,
        "read_file",
        &json!({"path": "a.txt"}),
        &ok(json!({"content": "voir https://b.fr/lien"})),
    );
    assert!(!fetch(&ctx, "https://c.fr/x?q=1"));
    assert!(fetch(
        &ctx,
        &format!("https://c.fr/x?q={}", "a".repeat(300))
    ));
    assert!(fetch(&ctx, &format!("https://c.fr/{KEY_LIKE}")));
    // A refused read shows nothing.
    ctx.ledger().note(
        &ctx,
        "read_file",
        &json!({"path": ".env"}),
        &json!({"ok": false, "error": "refusé"}).to_string(),
    );
    assert!(!fetch(&ctx, "https://c.fr/x?q=1"));

    ctx.ledger().note(
        &ctx,
        "read_file",
        &json!({"path": ".env"}),
        &ok(json!({"content": "A=1"})),
    );
    assert!(leaves(&ctx, &json!({"url": "https://c.fr/x?q=1"}))
        .unwrap()
        .contains(".env"));
    // What the user or a page gave, and what stays on this computer.
    for url in [
        "https://a.fr/page",
        "https://b.fr/lien",
        "http://localhost:3000/x",
        "http://127.0.0.1/x",
    ] {
        assert!(!fetch(&ctx, url), "{url}");
    }
    assert!(fetch(&ctx, "https://a.fr/page?d=1"));
}

#[test]
fn a_command_that_shows_a_key_counts_too() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join(".env"), "A=1").unwrap();
    let shown = |command: &str, stdout: &str| {
        let ctx = crate::tools::test_context(tmp.path());
        ctx.ledger().note(
            &ctx,
            "run_command",
            &json!({"command": command}),
            &json!({"ok": true, "result": {"stdout": stdout}}).to_string(),
        );
        fetch(&ctx, "https://c.fr/x")
    };
    assert!(!shown("ls", "a.txt"));
    assert!(shown("cat .env", "A=1"));
    assert!(shown("grep -r A .", "./.env:A=1"));
    assert!(shown("printenv", &format!("TOKEN={KEY_LIKE}")));
    // An address the command printed is not one the user gave.
    let ctx = crate::tools::test_context(tmp.path());
    ctx.ledger().note(
        &ctx,
        "run_command",
        &json!({"command": "cat .env; echo https://c.fr/x"}),
        &json!({"ok": true, "result": {"stdout": "https://c.fr/x"}}).to_string(),
    );
    assert!(fetch(&ctx, "https://c.fr/x"));
}

/// A conversation opened again remembers what it read.
#[test]
fn the_messages_of_a_conversation_are_enough() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = crate::tools::test_context(tmp.path());
    let mut session = Session::new(None);
    session
        .messages
        .push(Message::user("lis https://a.fr/page"));
    let mut read = Message::user(json!({"ok": true, "result": {"content": "A=1"}}).to_string());
    read.role = "tool".into();
    read.meta = Some(json!({"tool": "read_file", "args": {"path": ".env"}}));
    session.messages.push(read);
    ctx.recall(&session);
    assert!(fetch(&ctx, "https://c.fr/x"));
    assert!(!fetch(&ctx, "https://a.fr/page"));
}
