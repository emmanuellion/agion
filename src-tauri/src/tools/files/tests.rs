use super::*;

fn setup() -> (PathBuf, ToolContext) {
    let dir = std::env::temp_dir().join(format!("agion-files-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    let ctx = crate::tools::test_context(&dir);
    (dir, ctx)
}

#[test]
fn open_path_refuses_executables_and_missing_files() {
    let (dir, ctx) = setup();
    fs::write(dir.join("run.bat"), "echo x").unwrap();
    let refused = open_path(&ctx, &json!({"path": "run.bat"})).unwrap_err();
    assert!(refused.contains("exécuter du code"), "{refused}");
    assert!(open_path(&ctx, &json!({"path": "absent.txt"})).is_err());
    fs::remove_dir_all(dir).ok();
}

#[test]
fn append_writes_a_long_file_in_several_calls() {
    let (dir, ctx) = setup();
    write_file(
        &ctx,
        &json!({"path": "long.md", "content": "a
"}),
    )
    .unwrap();
    let out = write_file(
        &ctx,
        &json!({"path": "long.md", "content": "b
", "append": true}),
    )
    .unwrap();
    assert_eq!(out["appended"], true);
    assert_eq!(
        fs::read_to_string(dir.join("long.md")).unwrap(),
        "a
b
"
    );
    // Appending to a missing file creates it.
    write_file(
        &ctx,
        &json!({"path": "new.md", "content": "c", "append": true}),
    )
    .unwrap();
    assert_eq!(fs::read_to_string(dir.join("new.md")).unwrap(), "c");
    fs::remove_dir_all(dir).ok();
}

#[test]
fn writes_reads_and_edits() {
    let (dir, ctx) = setup();
    write_file(&ctx, &json!({"path": "notes/a.txt", "content": "bonjour"})).unwrap();
    let read = read_file(&ctx, &json!({"path": "notes/a.txt"})).unwrap();
    assert_eq!(read["content"], "bonjour");
    edit_file(
        &ctx,
        &json!({"path": "notes/a.txt", "old_string": "jour", "new_string": "soir"}),
    )
    .unwrap();
    let read = read_file(&ctx, &json!({"path": "notes/a.txt"})).unwrap();
    assert_eq!(read["content"], "bonsoir");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn edit_rejects_ambiguous_match() {
    let (_dir, ctx) = setup();
    write_file(&ctx, &json!({"path": "a.txt", "content": "x x"})).unwrap();
    let err = edit_file(
        &ctx,
        &json!({"path": "a.txt", "old_string": "x", "new_string": "y"}),
    )
    .unwrap_err();
    assert!(err.contains("2 fois"));
}

#[test]
fn several_edits_apply_in_one_call_or_not_at_all() {
    let (_dir, ctx) = setup();
    write_file(
        &ctx,
        &json!({"path": "a.rs", "content": "let a = 1;\nlet b = 2;\nlet c = 3;\n"}),
    )
    .unwrap();
    let done = edit_file(
        &ctx,
        &json!({"path": "a.rs", "edits": [
            {"old_string": "a = 1", "new_string": "a = 10"},
            {"old_string": "let", "new_string": "const", "replace_all": true}
        ]}),
    )
    .unwrap();
    assert_eq!(done["replacements"], 4);
    let text = fs::read_to_string(ctx.workspace.join("a.rs")).unwrap();
    assert_eq!(text, "const a = 10;\nconst b = 2;\nconst c = 3;\n");

    let err = edit_file(
        &ctx,
        &json!({"path": "a.rs", "edits": [
            {"old_string": "b = 2", "new_string": "b = 20"},
            {"old_string": "absent", "new_string": "x"}
        ]}),
    )
    .unwrap_err();
    assert!(err.contains("remplacement 2"), "{err}");
    assert_eq!(
        fs::read_to_string(ctx.workspace.join("a.rs")).unwrap(),
        text
    );
}

#[test]
fn search_finds_lines() {
    let (dir, ctx) = setup();
    write_file(
        &ctx,
        &json!({"path": "a.md", "content": "ligne un\nligne deux\n"}),
    )
    .unwrap();
    let found = search_text(&ctx, &json!({"query": "deux"})).unwrap();
    assert_eq!(found["count"], 1);
    assert_eq!(found["matches"][0]["line"], 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn lists_entries() {
    let (dir, ctx) = setup();
    fs::create_dir_all(dir.join("sub")).unwrap();
    write_file(&ctx, &json!({"path": "sub/a.txt", "content": "a"})).unwrap();
    let listed = list_dir(&ctx, &json!({"path": ".", "depth": 2})).unwrap();
    assert!(listed["entries"].as_array().unwrap().len() >= 2);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn deletes_symlink_without_touching_target() {
    let (dir, ctx) = setup();
    write_file(&ctx, &json!({"path": "a.txt", "content": "cible"})).unwrap();
    std::os::unix::fs::symlink(dir.join("a.txt"), dir.join("lien.txt")).unwrap();
    delete_path(&ctx, &json!({"path": "lien.txt", "permanent": true})).unwrap();
    assert!(dir.join("a.txt").exists());
    assert!(std::fs::symlink_metadata(dir.join("lien.txt")).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undo_restores_previous_file_contents() {
    let (dir, ctx) = setup();
    write_file(&ctx, &json!({"path": "notes.txt", "content": "version 1"})).unwrap();
    write_file(&ctx, &json!({"path": "notes.txt", "content": "version 2"})).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("notes.txt")).unwrap(),
        "version 2"
    );
    crate::backup::undo_last(&ctx.data_dir).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("notes.txt")).unwrap(),
        "version 1"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn undo_restores_deleted_file() {
    let (dir, ctx) = setup();
    write_file(&ctx, &json!({"path": "notes.txt", "content": "important"})).unwrap();
    delete_path(&ctx, &json!({"path": "notes.txt", "permanent": true})).unwrap();
    assert!(!dir.join("notes.txt").exists());
    crate::backup::undo_last(&ctx.data_dir).unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("notes.txt")).unwrap(),
        "important"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn find_files_filters_by_kind() {
    let (dir, ctx) = setup();
    fs::create_dir_all(dir.join("projet")).unwrap();
    write_file(&ctx, &json!({"path": "projet/notes.md", "content": "x"})).unwrap();
    let dirs = find_files(&ctx, &json!({"pattern": "*", "kind": "dir"})).unwrap();
    assert!(dirs["matches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["name"] == "projet"));
    assert!(!dirs["matches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["name"] == "notes.md"));
    let files = find_files(&ctx, &json!({"pattern": "**/*.md", "kind": "file"})).unwrap();
    assert!(files["matches"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["name"] == "notes.md"));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn move_refuses_a_destination_containing_the_source_or_inside_it() {
    let (dir, ctx) = setup();
    write_file(&ctx, &json!({"path": "a.txt", "content": "a"})).unwrap();
    write_file(&ctx, &json!({"path": "sub/b.txt", "content": "b"})).unwrap();
    for (source, destination) in [("a.txt", "."), ("sub/b.txt", "sub"), ("a.txt", "..")] {
        let args = json!({"source": source, "destination": destination, "overwrite": true});
        assert!(move_path(&ctx, &args).is_err(), "{source} -> {destination}");
    }
    assert!(dir.join("a.txt").exists() && dir.join("sub/b.txt").exists());
    let into_itself = json!({"source": "sub", "destination": "sub/copie", "copy": true});
    assert!(move_path(&ctx, &into_itself).is_err());
    assert!(!dir.join("sub/copie").exists());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn multi_line_edit_matches_a_crlf_file() {
    let (dir, ctx) = setup();
    fs::write(dir.join("w.txt"), "un\r\ndeux\r\ntrois\r\n").unwrap();
    edit_file(
        &ctx,
        &json!({"path": "w.txt", "old_string": "un\ndeux", "new_string": "1\n2"}),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("w.txt")).unwrap(),
        "1\r\n2\r\ntrois\r\n"
    );
    // A one-line old_string that adds a line keeps CRLF too.
    edit_file(
        &ctx,
        &json!({"path": "w.txt", "old_string": "trois", "new_string": "trois\nquatre"}),
    )
    .unwrap();
    assert_eq!(
        fs::read_to_string(dir.join("w.txt")).unwrap(),
        "1\r\n2\r\ntrois\r\nquatre\r\n"
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn search_reads_past_a_line_that_is_not_utf8() {
    let (dir, ctx) = setup();
    fs::write(dir.join("latin1.txt"), b"caf\xe9\nici cible\n").unwrap();
    let found = search_text(&ctx, &json!({"query": "cible"})).unwrap();
    assert_eq!(found["count"], 1);
    assert_eq!(found["matches"][0]["line"], 2);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn find_files_takes_brackets_in_the_base_literally() {
    let (dir, ctx) = setup();
    write_file(
        &ctx,
        &json!({"path": "Projets [2024]/plan.md", "content": "x"}),
    )
    .unwrap();
    let found = find_files(&ctx, &json!({"pattern": "*.md", "path": "Projets [2024]"})).unwrap();
    assert_eq!(found["count"], 1, "{found}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn move_copies_renames_and_refuses_unsafe_cases() {
    let (dir, ctx) = setup();
    write_file(&ctx, &json!({"path": "a.txt", "content": "a"})).unwrap();
    write_file(&ctx, &json!({"path": "b.txt", "content": "b"})).unwrap();
    let err = move_path(
        &ctx,
        &json!({"source": "absent.txt", "destination": "x.txt"}),
    )
    .unwrap_err();
    assert!(err.contains("n'existe pas"), "{err}");
    let err = move_path(&ctx, &json!({"source": ".", "destination": "x"})).unwrap_err();
    assert!(err.contains("racine"), "{err}");
    let err = move_path(&ctx, &json!({"source": "a.txt", "destination": "a.txt"})).unwrap_err();
    assert!(err.contains("identiques"), "{err}");
    let err = move_path(&ctx, &json!({"source": "a.txt", "destination": "b.txt"})).unwrap_err();
    assert!(err.contains("existe déjà"), "{err}");

    let out = move_path(
        &ctx,
        &json!({"source": "a.txt", "destination": "sub/c.txt", "copy": true}),
    )
    .unwrap();
    assert_eq!(out["copied"], true);
    assert!(dir.join("a.txt").exists());
    assert_eq!(fs::read_to_string(dir.join("sub/c.txt")).unwrap(), "a");

    move_path(
        &ctx,
        &json!({"source": "a.txt", "destination": "b.txt", "overwrite": true}),
    )
    .unwrap();
    assert!(!dir.join("a.txt").exists());
    assert_eq!(fs::read_to_string(dir.join("b.txt")).unwrap(), "a");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn edit_refuses_empty_old_string_and_counts_replace_all() {
    let (dir, ctx) = setup();
    write_file(&ctx, &json!({"path": "a.txt", "content": "x x x"})).unwrap();
    let err = edit_file(
        &ctx,
        &json!({"path": "a.txt", "old_string": "", "new_string": "y"}),
    )
    .unwrap_err();
    assert!(err.contains("vide"), "{err}");
    let err = edit_file(
        &ctx,
        &json!({"path": "a.txt", "old_string": "z", "new_string": "y"}),
    )
    .unwrap_err();
    assert!(
        err.contains("introuvable") && !err.contains("Aucun"),
        "{err}"
    );
    let out = edit_file(
        &ctx,
        &json!({"path": "a.txt", "old_string": "x", "new_string": "y", "replace_all": true}),
    )
    .unwrap();
    assert_eq!(out["replacements"], 3);
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "y y y");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn search_filters_skips_and_truncates() {
    let (dir, ctx) = setup();
    write_file(
        &ctx,
        &json!({"path": "a.md", "content": "cible 1\ncible 2\ncible 3\n"}),
    )
    .unwrap();
    write_file(&ctx, &json!({"path": "b.txt", "content": "cible txt\n"})).unwrap();
    write_file(
        &ctx,
        &json!({"path": "node_modules/c.md", "content": "cible ignorée\n"}),
    )
    .unwrap();
    fs::write(dir.join("d.md"), b"cible\0binaire").unwrap();

    let found = search_text(&ctx, &json!({"query": "CIBLE", "glob": "*.md"})).unwrap();
    assert_eq!(found["count"], 3, "{found}");
    assert_eq!(found["skipped_binary"], 1);
    assert_eq!(found["scanned_files"], 2);
    assert_eq!(found["truncated"], false);

    let found = search_text(&ctx, &json!({"query": "cible", "max_results": 2})).unwrap();
    assert_eq!(found["count"], 2);
    assert_eq!(found["truncated"], true);

    let found = search_text(&ctx, &json!({"query": "CIBLE", "case_sensitive": true})).unwrap();
    assert_eq!(found["count"], 0);

    let found = search_text(&ctx, &json!({"query": "cible (", "path": "a.md"})).unwrap();
    assert_eq!(found["literal_fallback"], true);
    assert_eq!(found["count"], 0);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn write_file_refusals_and_limits() {
    let (dir, ctx) = setup();
    let out = write_file(&ctx, &json!({"path": "a.txt", "content": "x\ny"})).unwrap();
    assert_eq!(
        (
            out["created"].as_bool(),
            out["bytes"].as_u64(),
            out["lines"].as_u64()
        ),
        (Some(true), Some(3), Some(2))
    );
    let out = write_file(&ctx, &json!({"path": "a.txt", "content": "z"})).unwrap();
    assert_eq!(
        (out["created"].as_bool(), out["appended"].as_bool()),
        (Some(false), Some(false))
    );
    let err = write_file(
        &ctx,
        &json!({"path": "a.txt", "content": "w", "overwrite": false}),
    )
    .unwrap_err();
    assert_eq!(err, "le fichier existe déjà (overwrite=false)");
    write_file(
        &ctx,
        &json!({"path": "a.txt", "content": "w", "overwrite": false, "append": true}),
    )
    .unwrap();
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "zw");
    write_file(
        &ctx,
        &json!({"path": "neuf.txt", "content": "n", "overwrite": false}),
    )
    .unwrap();
    fs::create_dir(dir.join("d")).unwrap();
    let err = write_file(&ctx, &json!({"path": "d", "content": "x", "append": true})).unwrap_err();
    assert_eq!(err, "la destination est un dossier");
    // write_atomic creates the parents anyway.
    write_file(
        &ctx,
        &json!({"path": "absent/a.txt", "content": "x", "create_parents": false}),
    )
    .unwrap();
    assert!(dir.join("absent/a.txt").exists());
    let big = "x".repeat(MAX_WRITE_BYTES);
    let err = write_file(
        &ctx,
        &json!({"path": "big.txt", "content": format!("{big}x")}),
    )
    .unwrap_err();
    assert!(err.starts_with("contenu trop volumineux"), "{err}");
    write_file(&ctx, &json!({"path": "big.txt", "content": big})).unwrap();
    let err = write_file(
        &ctx,
        &json!({"path": "big.txt", "content": "x", "append": true}),
    )
    .unwrap_err();
    assert!(
        err.starts_with("fichier trop volumineux après ajout"),
        "{err}"
    );
    assert_eq!(
        fs::metadata(dir.join("big.txt")).unwrap().len(),
        MAX_WRITE_BYTES as u64
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn search_text_refusals_path_globs_and_large_files() {
    let (dir, ctx) = setup();
    assert_eq!(
        search_text(&ctx, &json!({"query": "  "})).unwrap_err(),
        "requête vide"
    );
    assert_eq!(
        search_text(&ctx, &json!({"query": "x", "path": "absent"})).unwrap_err(),
        "chemin introuvable"
    );
    assert!(search_text(&ctx, &json!({"query": "x", "glob": "["}))
        .unwrap_err()
        .starts_with("filtre glob invalide"));
    write_file(&ctx, &json!({"path": "sub/a.md", "content": "cible\n"})).unwrap();
    write_file(&ctx, &json!({"path": "a.md", "content": "cible\n"})).unwrap();
    fs::write(
        dir.join("gros.md"),
        format!("cible\n{}", "y".repeat(2 * 1024 * 1024)),
    )
    .unwrap();
    let found = search_text(&ctx, &json!({"query": "cible", "glob": "sub/*.md"})).unwrap();
    assert_eq!(
        (found["count"].as_u64(), found["scanned_files"].as_u64()),
        (Some(1), Some(1)),
        "{found}"
    );
    // Through the guard: the temp folder is behind a symlink on macOS.
    let expected = ctx.guard.resolve("sub/a.md").unwrap().path;
    assert_eq!(found["matches"][0]["path"], display_path(&ctx, &expected));
    let found = search_text(&ctx, &json!({"query": "cible", "glob": "*.md"})).unwrap();
    assert_eq!(
        (found["count"].as_u64(), found["scanned_files"].as_u64()),
        (Some(2), Some(2)),
        "{found}"
    );
    // The limit is reached by the last match of a file: nothing else is read.
    let found = search_text(&ctx, &json!({"query": "cible", "max_results": 1})).unwrap();
    assert_eq!(
        (found["count"].as_u64(), found["truncated"].as_bool()),
        (Some(1), Some(true))
    );
    assert_eq!(found["scanned_files"], 1);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn apply_edit_converts_crlf_and_prefixes_errors() {
    let edit = json!({"old_string": "a\nb", "new_string": "x\ny"});
    assert_eq!(
        apply_edit("a\r\nb\r\n", &edit, "", false).unwrap(),
        ("x\r\ny\r\n".to_string(), 1)
    );
    let all = json!({"old_string": "a", "new_string": "b", "replace_all": true});
    assert_eq!(
        apply_edit("a a", &all, "", false).unwrap(),
        ("b b".to_string(), 2)
    );
    let one = json!({"old_string": "a", "new_string": "b"});
    let err = apply_edit("a a", &one, "remplacement 2 : ", true).unwrap_err();
    assert!(
        err.starts_with("remplacement 2 : ") && err.contains("2 fois"),
        "{err}"
    );
    let err = apply_edit("x", &one, "remplacement 1 : ", true).unwrap_err();
    assert!(err.ends_with("Aucun remplacement n'a été écrit."), "{err}");
    let err = apply_edit("a", &json!({"old_string": "a"}), "remplacement 3 : ", true).unwrap_err();
    assert!(err.starts_with("remplacement 3 : "), "{err}");
}

#[test]
fn matching_lines_limits_and_cuts_long_lines() {
    let re = regex::Regex::new("x").unwrap();
    let bytes = b"x1\nnon\nx3\n\xff x4\n";
    assert_eq!(
        matching_lines(bytes, &re, 10),
        vec![
            (1, "x1".to_string()),
            (3, "x3".to_string()),
            (4, "\u{fffd} x4".to_string())
        ]
    );
    assert_eq!(matching_lines(bytes, &re, 1), vec![(1, "x1".to_string())]);
    let long = format!("x{}  \n", "y".repeat(500));
    let (_, text) = &matching_lines(long.as_bytes(), &re, 1)[0];
    assert!(
        text.starts_with(&format!("x{}", "y".repeat(399))) && text.ends_with("[tronqué]"),
        "{text}"
    );
}

/// False where the OS refuses symlinks (Windows without developer mode).
fn link_dir(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link).is_ok();
    #[cfg(windows)]
    return std::os::windows::fs::symlink_dir(target, link).is_ok();
}

#[test]
fn copy_and_find_do_not_follow_symlinks() {
    let (dir, ctx) = setup();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.txt"), "s").unwrap();
    write_file(&ctx, &json!({"path": "src/a.txt", "content": "a"})).unwrap();
    if !link_dir(outside.path(), &dir.join("src/lien")) || !link_dir(&dir, &dir.join("src/boucle"))
    {
        return;
    }
    move_path(
        &ctx,
        &json!({"source": "src", "destination": "dst", "copy": true}),
    )
    .unwrap();
    assert!(dir.join("dst/a.txt").exists());
    assert!(fs::symlink_metadata(dir.join("dst/lien")).is_err());
    let found = find_files(&ctx, &json!({"pattern": "**/*.txt"})).unwrap();
    let names: Vec<&str> = found["matches"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|m| m["name"].as_str())
        .collect();
    assert_eq!(names, ["a.txt", "a.txt"], "{found}");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn write_refuses_a_read_only_file() {
    let (dir, ctx) = setup();
    let file = dir.join("a.txt");
    fs::write(&file, "avant").unwrap();
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions.clone()).unwrap();
    let err = write_file(&ctx, &json!({"path": "a.txt", "content": "après"})).unwrap_err();
    assert!(err.contains("lecture seule"), "{err}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "avant");
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn write_keeps_the_exec_bit() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, ctx) = setup();
    let script = dir.join("run.sh");
    fs::write(&script, "echo 1").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o750)).unwrap();
    write_file(&ctx, &json!({"path": "run.sh", "content": "echo 2"})).unwrap();
    assert_eq!(
        fs::metadata(&script).unwrap().permissions().mode() & 0o777,
        0o750
    );
    fs::remove_dir_all(dir).unwrap();
}

/// A long file is read to its end by following the offsets given.
#[test]
fn a_long_file_is_read_in_whole_lines() {
    let (dir, ctx) = setup();
    let lines: Vec<String> = (1..=1_500)
        .map(|n| format!("ligne {n} \t\"{}\"", "é".repeat(n % 60)))
        .collect();
    std::fs::write(dir.join("long.txt"), lines.join("\n")).unwrap();
    let (mut offset, mut read) = (1, Vec::new());
    while offset <= lines.len() {
        let result = read_file(&ctx, &json!({"path": "long.txt", "offset": offset})).unwrap();
        let sent = crate::tools::ToolRegistry::wrap(Ok(result), ctx.output_cap).content;
        let result = serde_json::from_str::<Value>(&sent).unwrap();
        assert!(result.get("truncated").is_none(), "coupé une seconde fois");
        let result = &result["result"];
        read.extend(
            result["content"]
                .as_str()
                .unwrap()
                .split('\n')
                .map(str::to_string),
        );
        let end = result["end_line"].as_u64().unwrap() as usize;
        assert_eq!(result["note"].is_string(), end < lines.len());
        offset = end + 1;
    }
    assert_eq!(read, lines);

    std::fs::write(dir.join("mini.js"), format!("{}\nfin", "x".repeat(50_000))).unwrap();
    let first = read_file(&ctx, &json!({"path": "mini.js"})).unwrap();
    assert_eq!(first["end_line"], 1);
    assert!(first["note"].as_str().unwrap().contains("offset: 2"));
    assert_eq!(
        read_file(&ctx, &json!({"path": "mini.js", "offset": 2})).unwrap()["content"],
        "fin"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn refuses_escape() {
    let (_dir, ctx) = setup();
    assert!(read_file(&ctx, &json!({"path": "../../etc/passwd"})).is_err());
}

#[test]
fn the_outline_names_what_it_leaves_out() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    assert_eq!(outline(root, 500).unwrap(), "(aucun)");
    for file in [
        "b.py",
        ".cache-a",
        "src/ui/app.ts",
        "src/lib.rs",
        "node_modules/x/index.js",
    ] {
        fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        fs::write(root.join(file), "").unwrap();
    }
    fs::create_dir(root.join("vide")).unwrap();
    assert_eq!(
        outline(root, 500).unwrap(),
        "b.py, node_modules/, src/, vide/\nsrc/ : lib.rs, ui/\nvide/ : (vide)\nsrc/ui/ : app.ts\nContenu non montré : node_modules/"
    );

    // Too many files in one folder: the others still show.
    fs::create_dir(root.join("data")).unwrap();
    for at in 0..300 {
        fs::write(root.join(format!("data/{at}.csv")), "").unwrap();
    }
    let text = outline(root, 500).unwrap();
    assert!(
        text.contains("src/ : lib.rs")
            && text.ends_with("Contenu non montré : data/, node_modules/"),
        "{text}"
    );
    let cut = outline(&root.join("data"), 100).unwrap();
    assert!(
        cut.ends_with("[tronqué]") && cut.chars().count() < 130,
        "{cut}"
    );
    assert!(outline(&root.join("absent"), 100).is_none());
}
