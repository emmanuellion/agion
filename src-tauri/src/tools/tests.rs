use super::*;

#[test]
fn always_allowing_covers_what_was_shown_and_nothing_more() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("web")).unwrap();
    let ctx = test_context(tmp.path());
    let rule = |name: &str, args: Value| {
        let assessment = ToolRegistry::assess(&ctx, name, &args);
        ToolRegistry::allow_rule(&ctx, name, &args, &assessment)
    };
    let command = |command: &str| rule("run_command", json!({"command": command})).unwrap();
    let test = command("npm test");
    assert!(test.covers(&command(" npm test ")));
    assert!(test.covers(&rule("run_command", json!({"command": "npm test", "cwd": "."})).unwrap()));
    for other in ["npm test && del a", "npm test\ndel a", "npm test -- x", "npm"] {
        assert!(!test.covers(&command(other)), "{other}");
    }
    // The same words in another folder run another project.
    assert!(!test.covers(&rule("run_command", json!({"command": "npm test", "cwd": "web"})).unwrap()));

    let post = |url: &str, method: &str| rule("http_request", json!({"url": url, "method": method})).unwrap();
    let api = post("https://api.test/a?x=1", "post");
    assert!(api.covers(&post("https://api.test/b", "POST")));
    assert!(!api.covers(&post("https://api.test/a", "DELETE")));
    assert!(!api.covers(&post("https://api.test.evil.com/a", "POST")));
    assert!(!api.covers(&post("http://api.test/a", "POST")));

    let write = rule("write_file", json!({"path": "a.txt", "content": "x"})).unwrap();
    assert!(write.covers(&rule("write_file", json!({"path": "b.txt", "content": "y"})).unwrap()));
    // Asked each time: what deletes, what leaves the workspace, what holds a key.
    for (name, args) in [
        ("delete_path", json!({"path": "a.txt"})),
        ("write_file", json!({"path": "../a.txt", "content": "x"})),
        ("run_command", json!({"command": "curl -H 'Authorization: Bearer sk-abcdefghijklmnopqrstuvwxyz123456' x"})),
    ] {
        assert!(rule(name, args).is_none(), "{name}");
    }
}

/// What each action may do decides who is asked, and what plan mode allows.
#[test]
fn the_risk_follows_the_action() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.kt"), "x").unwrap();
    let ctx = test_context(tmp.path());
    for (name, args, risk, mutates) in [
        ("http_request", json!({"url": "https://a.fr"}), Risk::Network, false),
        ("http_request", json!({"url": "https://a.fr", "method": "delete"}), Risk::Write, true),
        ("browser_session", json!({"action": "open"}), Risk::Write, false),
        ("browser_session", json!({"action": "read"}), Risk::Read, false),
        ("browser_session", json!({"action": "click"}), Risk::Write, true),
        ("browser_session", json!({"action": "fill"}), Risk::Write, true),
        ("clipboard", json!({"action": "read"}), Risk::Write, false),
        ("clipboard", json!({"action": "write"}), Risk::Write, true),
        ("screenshot", json!({}), Risk::Write, false),
        ("computer", json!({"action": "look"}), Risk::Write, false),
        ("computer", json!({"action": "click"}), Risk::Shell, true),
        // No server for this language: nothing to start.
        ("code_navigation", json!({"action": "references", "path": "a.kt"}), Risk::Read, false),
        ("code_navigation", json!({"action": "rename", "path": "a.kt"}), Risk::Write, true),
        ("query_data", json!({"path": "a.csv"}), Risk::Read, false),
        ("office_edit", json!({"path": "a.docx"}), Risk::Write, true),
        ("delegate", json!({"task": "x"}), Risk::Read, false),
        ("delegate", json!({"task": "x", "write": true}), Risk::Read, true),
    ] {
        let found = ToolRegistry::assess(&ctx, name, &args).risk;
        assert_eq!(found, risk, "{name} {args}");
        assert_eq!(ToolRegistry::mutates(&ctx, name, &args), mutates, "{name} {args}");
    }
}

fn names(ctx: &ToolContext) -> Vec<String> {
    ToolRegistry::definitions(ctx)
        .iter()
        .filter_map(|d| d["function"]["name"].as_str().map(str::to_string))
        .collect()
}

#[test]
fn large_tool_output_keeps_structure() {
    let value = json!({"ok": true, "result": {
        "path": "rapport.md",
        "content": "x".repeat(10_000),
        "count": 3
    }});
    let capped = cap_json(value.to_string(), 2_000);
    let parsed: Value = serde_json::from_str(&capped).unwrap();
    assert_eq!(parsed["result"]["path"], "rapport.md");
    assert_eq!(parsed["result"]["count"], 3);
    assert_eq!(parsed["truncated"], true);
}

/// Just over the cap, a result used to fall to a sixth of it.
#[test]
fn a_capped_result_uses_the_room_it_has() {
    let received = |result: Value| {
        let capped = ToolRegistry::wrap(Ok(result), 16_000).content;
        assert!(capped.chars().count() <= 16_000);
        serde_json::from_str::<Value>(&capped).unwrap()["result"].clone()
    };
    for size in [2_800, 20_000, 400_000] {
        let log = format!("{}ECHEC", "ligne \"x\"\n".repeat(size));
        let nested = received(json!({"result": {"stdout": log, "stderr": "", "exit_code": 101}}));
        let stdout = nested["result"]["stdout"].as_str().unwrap();
        assert!(stdout.chars().count() > 10_000, "{size} : {}", stdout.chars().count());
        assert!(stdout.starts_with("ligne") && stdout.ends_with("ECHEC"));
        assert_eq!(nested["result"]["exit_code"], 101);
    }
    // Many short items: whole ones are kept, and the rest is counted.
    let matches: Vec<Value> = (0..200).map(|line| json!({"line": line, "text": "y".repeat(300)})).collect();
    let found = received(json!({"matches": matches, "count": 200}));
    let kept = found["matches"].as_array().unwrap();
    assert!(kept.len() > 35, "{}", kept.len());
    assert_eq!(kept[0]["text"].as_str().unwrap().len(), 300);
    assert_eq!(kept.last().unwrap()["_omitted"], 200 - (kept.len() - 1));
}

#[test]
fn a_long_error_stays_an_error_once_capped() {
    let wrapped = ToolRegistry::wrap(Err("e".repeat(10_000)), 2_000);
    assert!(wrapped.is_error);
    let parsed: Value = serde_json::from_str(&wrapped.content).unwrap();
    assert_eq!(parsed["ok"], false);
    assert_eq!(parsed["result"]["truncated"], true);
    // Plain text keeps reading as a success.
    let parsed: Value = serde_json::from_str(&cap_json("x".repeat(5_000), 1_000)).unwrap();
    assert_eq!(parsed["ok"], true);
}

#[test]
fn inspecting_an_html_page_asks_first_but_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = test_context(tmp.path());
    let page = ToolRegistry::assess(&ctx, "inspect_artifact", &json!({"path": "site/Index.HTML"}));
    assert_eq!(page.risk, Risk::Write);
    let doc = ToolRegistry::assess(&ctx, "inspect_artifact", &json!({"path": "rapport.docx"}));
    assert_eq!(doc.risk, Risk::Read);
    assert!(!ToolRegistry::mutates(&ctx, "inspect_artifact", &json!({})));
}

/// Windows ouvre « page.html. » comme « page.html » : le chemin résolu décide.
#[cfg(windows)]
#[test]
fn a_trailing_dot_does_not_hide_an_html_page() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("page.html"), "<script></script>").unwrap();
    let ctx = test_context(tmp.path());
    let page = ToolRegistry::assess(&ctx, "inspect_artifact", &json!({"path": "page.html."}));
    assert_eq!(page.risk, Risk::Write);
}

#[cfg(unix)]
#[test]
fn a_link_to_an_html_page_asks_first() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("page.html"), "<script></script>").unwrap();
    std::os::unix::fs::symlink(tmp.path().join("page.html"), tmp.path().join("page.txt")).unwrap();
    let ctx = test_context(tmp.path());
    let page = ToolRegistry::assess(&ctx, "inspect_artifact", &json!({"path": "page.txt"}));
    assert_eq!(page.risk, Risk::Write);
}

#[test]
fn diagnostics_is_always_a_command() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = test_context(tmp.path());
    // The language server runs build scripts and proc-macros: code execution.
    let file = ToolRegistry::assess(&ctx, "diagnostics", &serde_json::json!({"path": "src/main.rs"}));
    assert_eq!(file.risk, Risk::Shell);
    assert!(ToolRegistry::mutates(&ctx, "diagnostics", &json!({})));
    let project = ToolRegistry::assess(&ctx, "diagnostics", &serde_json::json!({}));
    assert_eq!(project.risk, Risk::Shell);
}

#[test]
fn browse_asks_first_but_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = test_context(tmp.path());
    let call = ToolRegistry::assess(&ctx, "browse", &serde_json::json!({"url": "https://example.com"}));
    assert_eq!(call.risk, Risk::Write);
    assert!(!ToolRegistry::mutates(&ctx, "browse", &json!({})));
}

#[tokio::test]
async fn search_text_ranks_by_meaning_on_request() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.rs"), "fn calculate_total() -> i32 { 42 }
").unwrap();
    std::fs::write(tmp.path().join("b.md"), "Notes de réunion.
").unwrap();
    let ctx = test_context(tmp.path());
    let exact = ToolRegistry::execute(&ctx, "search_text", &serde_json::json!({"query": "calculate_total"}), 20_000).await;
    assert!(!exact.is_error, "{}", exact.content);
    let meaning = ToolRegistry::execute(
        &ctx,
        "search_text",
        &serde_json::json!({"query": "calculate total function", "by_meaning": true}),
        20_000,
    )
    .await;
    assert!(!meaning.is_error, "{}", meaning.content);
    assert!(meaning.content.contains("a.rs"), "{}", meaning.content);
}

#[test]
fn catalog_is_consistent() {
    let mut seen = std::collections::HashSet::new();
    for spec in catalog::TOOLS {
        assert!(seen.insert(spec.name), "outil en double : {}", spec.name);
        let schema = (spec.parameters)();
        assert_eq!(schema["type"], "object", "{}", spec.name);
        let properties = schema["properties"].as_object().unwrap();
        for field in spec.paths.iter().chain(spec.subject.iter()) {
            assert!(
                properties.contains_key(*field),
                "{} : argument {field} absent du schéma",
                spec.name
            );
        }
    }
}

#[test]
fn capability_switches_and_the_disabled_list_hide_tools() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ctx = test_context(tmp.path());
    let base = names(&ctx);
    assert!(base.contains(&"read_file".to_string()));
    assert!(!base.contains(&"run_python".to_string()));
    assert!(!base.contains(&"run_command".to_string()));
    assert!(!base.contains(&"delegate".to_string()));

    ctx.python_enabled = true;
    ctx.shell_enabled = true;
    ctx.tools.disabled = vec!["read_file".into()];
    let extended = names(&ctx);
    assert!(extended.contains(&"run_python".to_string()));
    assert!(extended.contains(&"office_create".to_string()));
    assert!(extended.contains(&"run_command".to_string()));
    assert!(!extended.contains(&"read_file".to_string()));
}

#[test]
fn the_restricted_mode_refuses_outside_paths() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = test_context(tmp.path());
    let outside = ToolRegistry::assess(&ctx, "read_file", &json!({"path": "/etc/hosts"}));
    assert!(outside.invalid.is_some());

    let inside = ToolRegistry::assess(&ctx, "write_file", &json!({"path": "notes.md"}));
    assert_eq!(inside.risk, Risk::Write);
    assert_eq!(inside.summary, "Écrire « notes.md »");

    let recall = ToolRegistry::assess(&ctx, "recall", &json!({"query": "thème"}));
    assert_eq!(recall.risk, Risk::Read);
}

#[test]
fn assessment_of_mcp_tools_follows_read_only() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ctx = test_context(tmp.path());
    let tool = |name: &str, read_only| crate::mcp::McpTool {
        server: "srv".into(),
        tool: name.into(),
        name: format!("mcp__srv__{name}"),
        description: String::new(),
        schema: json!({}),
        read_only,
        kind: Default::default(),
    };
    ctx.mcp = std::sync::Arc::new(vec![tool("lire", true), tool("ecrire", false)]);
    let read = ToolRegistry::assess(&ctx, "mcp__srv__lire", &json!({"path": "/etc/hosts"}));
    assert_eq!(read.risk, Risk::Network);
    assert_eq!(read.summary, "srv › lire");
    assert!(read.invalid.is_none());
    let write = ToolRegistry::assess(&ctx, "mcp__srv__ecrire", &json!({}));
    assert_eq!(write.risk, Risk::Write);
}

#[test]
fn assessment_keeps_invalid_paths_and_unknown_tools() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = test_context(tmp.path());
    let write = ToolRegistry::assess(&ctx, "write_file", &json!({"path": "a\0b"}));
    assert_eq!(write.invalid.as_deref(), Some("chemin invalide"));
    assert_eq!(write.risk, Risk::Write);
    assert_eq!(write.summary, "Écrire « a\0b » (chemin invalide)");

    let unknown = ToolRegistry::assess(&ctx, "nope", &json!({}));
    assert_eq!(unknown.risk, Risk::Shell);
    assert_eq!(unknown.summary, "nope");
    assert!(unknown.invalid.is_some());
}

#[test]
fn by_default_a_file_elsewhere_is_like_any_other() {
    let workspace = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let file = elsewhere.path().join("x.txt");
    std::fs::write(&file, "x").unwrap();
    let mut cfg = crate::config::Config::default();
    cfg.agent.workspace = workspace.path().to_string_lossy().to_string();
    let ctx = ToolContext::from_config(&cfg, workspace.path(), workspace.path());
    let read = ToolRegistry::assess(&ctx, "read_file", &json!({"path": file.to_string_lossy()}));
    assert!(read.invalid.is_none());
    assert_eq!(read.risk, Risk::Read);
}

#[test]
fn view_image_accepts_preview_paths() {
    let workspace = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(data.path().join("previews")).unwrap();
    let shot = data.path().join("previews").join("shot.png");
    std::fs::write(&shot, "png").unwrap();
    let mut ctx = test_context(workspace.path());
    ctx.data_dir = data.path().to_path_buf();
    let view = ToolRegistry::assess(&ctx, "view_image", &json!({"path": shot.to_string_lossy()}));
    assert_eq!(view.risk, Risk::Read);
    assert!(view.invalid.is_none());
    assert_eq!(view.summary, "Regarder « shot.png »");
    // Any other tool goes through the guard for the same path.
    let read = ToolRegistry::assess(&ctx, "read_file", &json!({"path": shot.to_string_lossy()}));
    assert!(read.invalid.is_some());
}

#[test]
fn summaries_mention_the_second_argument() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = test_context(tmp.path());
    let moved = ToolRegistry::assess(
        &ctx,
        "move_path",
        &json!({"source": "a.txt", "destination": "b.txt"}),
    );
    assert_eq!(moved.summary, "Déplacer « a.txt » vers « b.txt »");
}

#[tokio::test]
async fn unknown_tools_fail_cleanly() {
    let tmp = tempfile::tempdir().unwrap();
    let ctx = test_context(tmp.path());
    let result = ToolRegistry::execute(&ctx, "nope", &json!({}), 1000).await;
    assert!(result.is_error);
}
