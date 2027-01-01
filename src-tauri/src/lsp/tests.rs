use super::*;

fn state() -> State {
    State {
        pending: HashMap::new(),
        published: HashMap::new(),
        busy: HashSet::new(),
        active: false,
        last_activity: Instant::now(),
        closed: false,
    }
}

#[tokio::test]
async fn a_real_server_follows_the_edits_of_a_file() {
    // Whichever is installed; none is required to run the tests.
    let cases = [
        (
            "pyright-langserver",
            "a.py",
            "x: int = 'texte'\n",
            "x: int = 1\n",
        ),
        (
            "typescript-language-server",
            "a.ts",
            "const x: number = 'texte';\n",
            "const x: number = 1;\n",
        ),
        (
            "clangd",
            "a.cpp",
            "int main() { return inconnu; }\n",
            "int main() { return 0; }\n",
        ),
    ];
    for (program, file, bad, good) in cases {
        if find_program(program).is_none() {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let ctx = crate::tools::test_context(&crate::security::canonicalize(dir.path()).unwrap());
        let path = ctx.workspace.join(file);
        std::fs::write(&path, bad).unwrap();
        let args = json!({"path": file});
        let errors = |found: Value| {
            found["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["severity"] == "error")
                .count()
        };
        assert!(!is_running(&ctx, &path));
        assert_eq!(
            errors(diagnostics(&ctx, &args).await.unwrap()),
            1,
            "{program}"
        );
        assert!(is_running(&ctx, &path));
        std::fs::write(&path, good).unwrap();
        assert_eq!(
            errors(diagnostics(&ctx, &args).await.unwrap()),
            0,
            "{program}"
        );
        table()
            .lock()
            .unwrap()
            .remove(&(ctx.workspace.clone(), program));
    }
}

#[test]
fn keeps_the_diagnostics_of_each_file() {
    let (sent, asked, other) = if cfg!(windows) {
        (
            "file:///c:/p/a.rs",
            "file:///C:/p/a.rs",
            "file:///C:/p/b.rs",
        )
    } else {
        ("file:///p/a.rs", "file:///p/a.rs", "file:///p/b.rs")
    };
    let mut state = state();
    state.receive(json!({
        "method": "textDocument/publishDiagnostics",
        "params": {"uri": sent, "diagnostics": [{
            "range": {"start": {"line": 2, "character": 4}, "end": {"line": 2, "character": 8}},
            "severity": 1, "message": "erreur", "source": "rust-analyzer"
        }]}
    }));
    let (count, found) = &state.published[&file_key(asked)];
    assert_eq!((*count, found.len(), found[0].line), (1, 1, 3));
    assert_eq!(found[0].severity, "error");
    assert!(!state.published.contains_key(&file_key(other)));
}

/// A server that asks and gets nothing back stops working.
#[test]
fn answers_what_the_server_asks() {
    let mut state = state();
    let reply = state
        .receive(
            json!({"id": 7, "method": "workspace/configuration", "params": {"items": [{}, {}]}}),
        )
        .unwrap();
    assert_eq!(reply["id"], 7);
    assert_eq!(reply["result"], json!([null, null]));
    let progress = |kind: &str| json!({"method": "$/progress", "params": {"token": 1, "value": {"kind": kind}}});
    assert!(state.receive(progress("begin")).is_none());
    assert_eq!(state.busy.len(), 1);
    state.receive(progress("end"));
    assert!(state.busy.is_empty());
}
