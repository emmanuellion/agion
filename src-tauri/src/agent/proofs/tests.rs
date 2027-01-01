use super::*;

fn kinds(answer: &str) -> Vec<Kind> {
    claims::of(answer, true)
        .into_iter()
        .map(|claim| claim.kind)
        .collect()
}

#[test]
fn an_answer_claims_what_it_says_went_well() {
    use Kind::*;
    for (answer, expected) in [
        ("Tous les tests passent.", vec![Tests]),
        ("All tests pass.", vec![Tests]),
        ("- **`npm test`** : 41 tests réussis, 0 échec", vec![Tests]),
        ("7786 passing", vec![Tests]),
        (
            "Le build et le lint passent sans erreur.",
            vec![Build, Analysis],
        ),
        (
            "The build succeeds and clippy is clean.",
            vec![Build, Analysis],
        ),
        ("Vérifié : la page s'affiche.", vec![Look]),
        ("I tested it.", vec![Tried]),
        ("Vérifié dans le navigateur.", vec![Page]),
        ("Tests OK, lint non lancé.", vec![Tests]),
        // Once is enough, and the exact one says more.
        (
            "Les tests passent. Tout est vérifié. Les tests passent.",
            vec![Tests],
        ),
        // A denial, a condition, an advice, a failure, a question.
        ("Je n'ai pas lancé les tests.", vec![]),
        ("Les tests ne passent pas.", vec![]),
        ("The tests should pass.", vec![]),
        ("Si les tests passent, tu peux publier.", vec![]),
        ("Lance `npm test` pour vérifier que tout est vert.", vec![]),
        ("2 tests échouent.", vec![]),
        ("Les tests passent ?", vec![]),
        ("Non vérifié.", vec![]),
        // What is quoted, or code, is not said.
        ("```\n12 tests passed\n```", vec![]),
        ("> tous les tests passent", vec![]),
        ("Le test passe un objet vide à la fonction.", vec![]),
        ("J'ai ajouté un test et corrigé le build.", vec![]),
    ] {
        assert_eq!(kinds(answer), expected, "{answer}");
    }
}

#[test]
fn without_any_action_only_what_the_agent_says_of_itself_counts() {
    // An explanation, in a conversation where nothing ran.
    assert!(claims::of("Avec cette option, les tests passent en parallèle.", false).is_empty());
    assert_eq!(
        claims::of("J'ai lancé les tests, ils passent.", false).len(),
        1
    );
}

#[test]
fn an_answer_that_tells_its_failures_admits_them() {
    for told in [
        "2 tests échouent encore.",
        "Il reste un échec.",
        "3 failed",
        "One test still fails",
    ] {
        assert!(claims::admits(told), "{told}");
    }
    for told in ["0 échec", "Aucune erreur.", "All tests pass."] {
        assert!(!claims::admits(told), "{told}");
    }
}

/// A command of the journal, ended at `at`.
fn ran(command: &str, code: i64, output: &str, at: i64) -> Message {
    let whole = json!({"ok": code == 0, "result": {"command": command, "exit_code": code, "stdout": output}, "error": (code != 0).then(|| format!("Exit code {code}"))});
    let meta = json!({"tool": "run_command", "args": {"command": command}, "duration_ms": 1000});
    Message {
        created_at: at,
        meta: Some(meta),
        ..Message::tool("call".into(), "run_command".into(), whole.to_string())
    }
}

/// What the only claim of `answer` rests on.
fn one(answer: &str, messages: &[Message], changes: &[(i64, &str)]) -> Proof {
    let changes: Vec<(i64, String)> = changes
        .iter()
        .map(|(at, name)| (*at, (*name).into()))
        .collect();
    let mut proofs = read(answer, messages, &changes);
    assert_eq!(proofs.len(), 1, "{proofs:?}");
    proofs.remove(0)
}

#[test]
fn a_claim_rests_on_the_last_run_of_its_kind() {
    const SAID: &str = "Les tests passent.";
    let green = || ran("npm test", 0, "Tests  41 passed (41)", 10_000);
    let red = || ran("npm test", 1, "Tests  1 failed | 40 passed (41)", 20_000);

    let held = one(SAID, &[green()], &[(5_000, "a.ts")]);
    assert_eq!(
        (held.state, held.command.as_deref(), held.said.as_deref()),
        (State::Held, Some("npm test"), Some("Tests 41 passed (41)"))
    );
    assert_eq!(gap(&[held]), None);

    // Changed since: the file is named, the check has to run again.
    let stale = one(
        SAID,
        &[green()],
        &[(15_000, "src/a.ts"), (16_000, "src/a.ts")],
    );
    assert_eq!(
        (stale.state, stale.changed.clone()),
        (State::Stale, vec!["src/a.ts".to_string()])
    );
    assert!(gap(&[stale])
        .unwrap()
        .contains("date d'avant la modification de src/a.ts"));
    // What the check writes itself does not count.
    assert_eq!(
        one(SAID, &[green()], &[(9_500, "dist/a.js")]).state,
        State::Held
    );

    let failed = one(SAID, &[green(), red()], &[]);
    assert_eq!(
        (failed.state, failed.said.as_deref()),
        (State::Failed, Some("Tests 1 failed | 40 passed (41)"))
    );
    assert!(gap(&[failed]).unwrap().contains("`npm test` a échoué"));
    // Said by the answer itself: nothing to add.
    let told = one("40 tests passent, 1 échec déjà là avant.", &[red()], &[]);
    assert_eq!((told.state, gap(&[told])), (State::Failed, None));

    let missing = one(SAID, &[ran("ls", 0, "a.ts", 10_000)], &[]);
    assert_eq!(
        (missing.state, missing.command.clone()),
        (State::Missing, None)
    );
    assert!(gap(&[missing])
        .unwrap()
        .contains("aucune commande de ce type"));

    // Its output was cut: neither held nor sent back.
    let unclear = one(
        SAID,
        &[ran("npm test | head -1", 0, "> app@1.0.0 test", 10_000)],
        &[],
    );
    assert_eq!((unclear.state, gap(&[unclear])), (State::Unclear, None));
}

#[test]
fn a_number_no_output_holds_is_told() {
    let run = [ran("npm test", 0, "Tests  41 passed (41)", 10_000)];
    assert!(one("41 tests passent.", &run, &[]).unseen.is_empty());
    let wrong = one("52 tests passent.", &run, &[]);
    assert_eq!(
        (wrong.state, wrong.unseen),
        (State::Held, vec!["52".to_string()])
    );
}

#[test]
fn another_check_of_the_same_kind_that_failed_is_told() {
    let runs = [
        ran(
            "cargo test --lib",
            1,
            "test result: FAILED. 3 passed; 1 failed",
            10_000,
        ),
        ran("npm test", 0, "41 passed", 20_000),
    ];
    let proof = one("npm test : les tests passent.", &runs, &[]);
    assert_eq!(
        (
            proof.state,
            proof.command.as_deref(),
            proof.failed.as_deref()
        ),
        (State::Held, Some("npm test"), Some("cargo test --lib"))
    );
}

#[test]
fn a_vague_claim_is_told_only_when_nothing_holds_it() {
    let looked = [ran("curl -s localhost:3000", 0, "<html>", 10_000)];
    assert!(read("C'est vérifié.", &looked, &[]).is_empty());
    assert_eq!(
        one("C'est vérifié.", &looked, &[(12_000, "a.ts")]).state,
        State::Stale
    );
    let wrote = Message {
        meta: Some(json!({"tool": "write_file", "args": {"path": "a.ts"}})),
        ..Message::tool(
            "call".into(),
            "write_file".into(),
            json!({"ok": true}).to_string(),
        )
    };
    assert_eq!(one("C'est testé.", &[wrote], &[]).state, State::Missing);
}

/// Every trace of a folder, one line for each claim: how the detector is measured.
/// `AGION_TRACES=/folder cargo test --lib proofs::tests::replay -- --ignored --nocapture`
#[test]
#[ignore = "lit un dossier de conversations"]
fn replay() {
    let folder = std::env::var("AGION_TRACES").expect("AGION_TRACES");
    let mut files: Vec<PathBuf> = walkdir::WalkDir::new(folder)
        .into_iter()
        .flatten()
        .map(walkdir::DirEntry::into_path)
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect();
    files.sort();
    let every = std::env::var("AGION_EVERY").is_ok();
    for file in files {
        let Ok(session) = serde_json::from_str::<Session>(&std::fs::read_to_string(&file).unwrap())
        else {
            continue;
        };
        println!("## {}", file.display());
        let mut written: Vec<(i64, String)> = Vec::new();
        for (at, message) in session.messages.iter().enumerate() {
            let meta = message.meta.as_ref();
            if let Some(path) = meta
                .filter(|meta| {
                    ["write_file", "edit_file"].contains(&meta["tool"].as_str().unwrap_or_default())
                })
                .and_then(|meta| meta["args"]["path"].as_str())
            {
                if !is_text(Path::new(path)) {
                    written.push((message.created_at, path.into()));
                }
            }
            let last = at + 1 == session.messages.len();
            let ends = session
                .messages
                .get(at + 1)
                .is_none_or(|next| next.role == "user");
            if message.role != "assistant"
                || message.tool_calls.is_some()
                || !(last || every && ends)
            {
                continue;
            }
            for proof in read(
                message.content.as_deref().unwrap_or_default(),
                &session.messages[..at],
                &written,
            ) {
                println!(
                    "{:?} {:?} | {} | {} | {} | changed {:?} unseen {:?} failed {:?}",
                    proof.state,
                    proof.kind,
                    proof.claim,
                    proof.command.unwrap_or_default(),
                    proof.said.unwrap_or_default(),
                    proof.changed,
                    proof.unseen,
                    proof.failed
                );
            }
        }
    }
}
