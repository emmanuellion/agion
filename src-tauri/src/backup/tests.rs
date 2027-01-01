use super::*;

#[test]
fn a_file_is_compared_with_its_state_before_the_conversation() {
    let data = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let (a, b) = (ws.path().join("a.txt"), ws.path().join("b.txt"));
    std::fs::write(&a, "un").unwrap();
    // Another conversation came first: its state is not the one to compare with.
    super::snapshot(data.path(), "autre", &[&a], "écriture de fichier").unwrap();
    std::fs::write(&a, "deux").unwrap();
    super::snapshot(data.path(), "s", &[ws.path()], SHELL).unwrap();
    std::fs::write(&a, "trois").unwrap();
    super::snapshot(data.path(), "s", &[&a], "écriture de fichier").unwrap();
    super::snapshot(data.path(), "s", &[&b], "écriture de fichier").unwrap();

    let Some(Before::Saved(saved)) = before(data.path(), "s", &a, 0) else {
        panic!("a.txt")
    };
    assert_eq!(std::fs::read_to_string(saved).unwrap(), "deux");
    assert_eq!(before(data.path(), "s", &b, 0), Some(Before::Missing));
    assert_eq!(before(data.path(), "rien", &a, 0), None);
    let changed: Vec<_> = changed_since(data.path(), "s", 0)
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    assert_eq!(changed, [b, a]);
}

fn snapshot(data_dir: &Path, paths: &[&Path], label: &str) -> std::io::Result<()> {
    super::snapshot(data_dir, "conversation", paths, label).map(|_| ())
}

#[test]
fn a_command_counts_for_the_files_it_changed() {
    let data = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let at = |name: &str| ws.path().join(name);
    let changed = || {
        let mut paths: Vec<_> = changed_since(data.path(), "s", 0)
            .into_iter()
            .map(|(_, path)| path)
            .collect();
        paths.sort();
        paths
    };
    std::fs::create_dir(at("node_modules")).unwrap();
    for name in ["change.txt", "deleted.txt", "kept.txt"] {
        std::fs::write(at(name), "avant").unwrap();
    }
    let command = watch(data.path(), "s", ws.path(), PYTHON).unwrap();
    // Same length: the size alone would not tell.
    std::fs::write(at("change.txt"), "apres").unwrap();
    std::fs::write(at("kept.txt"), "avant").unwrap();
    std::fs::write(at("new.txt"), "neuf").unwrap();
    std::fs::write(at("node_modules/x.js"), "x").unwrap();
    std::fs::remove_file(at("deleted.txt")).unwrap();
    assert!(changed().is_empty(), "not known while it runs");
    drop(command);
    assert_eq!(
        changed(),
        [at("change.txt"), at("deleted.txt"), at("new.txt")]
    );
    // Undoing it puts the whole folder back: the list says so.
    assert_eq!(list(data.path())[0].paths, [ws.path().to_string_lossy()]);

    // One that only reads counts for nothing.
    drop(watch(data.path(), "s", ws.path(), SHELL).unwrap());
    assert_eq!(changed().len(), 3);
}

#[test]
fn a_command_in_a_folder_too_large_to_save_is_told_by_the_dates() {
    let data = tempfile::tempdir().unwrap();
    let ws = tempfile::tempdir().unwrap();
    let old = ws.path().join("old.bin");
    let file = std::fs::File::create(&old).unwrap();
    file.set_len(MAX_BACKUP_BYTES + 1).unwrap();
    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60))
        .unwrap();
    let command = watch(data.path(), "s", ws.path(), SHELL).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let new = ws.path().join("new.txt");
    std::fs::write(&new, "neuf").unwrap();
    drop(command);
    let changed: Vec<_> = changed_since(data.path(), "s", 0)
        .into_iter()
        .map(|(_, path)| path)
        .collect();
    assert_eq!(changed, std::slice::from_ref(&new));
    assert_eq!(
        before(data.path(), "s", &new, 0),
        None,
        "what it was is not known"
    );
}

#[test]
fn restores_a_modified_file() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let file = dir.path().join("notes.txt");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(&file, "avant").unwrap();
    snapshot(&data, &[&file], "modifier notes").unwrap();
    std::fs::write(&file, "après").unwrap();
    undo_last(&data).unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "avant");
}

#[test]
fn an_operation_knows_its_conversation_and_whether_it_is_a_command() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    snapshot(&data, &[&dir.path().join("a.txt")], "écriture de fichier").unwrap();
    snapshot(&data, &[&dir.path().join("work")], SHELL).unwrap();
    let listed: Vec<_> = list(&data)
        .into_iter()
        .map(|entry| (entry.session, entry.command))
        .collect();
    assert_eq!(
        listed,
        [
            ("conversation".to_string(), true),
            ("conversation".to_string(), false)
        ]
    );
}

#[test]
fn removes_a_created_file() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let file = dir.path().join("new.txt");
    std::fs::create_dir_all(&data).unwrap();
    snapshot(&data, &[&file], "créer new").unwrap();
    std::fs::write(&file, "nouveau").unwrap();
    undo_last(&data).unwrap();
    assert!(!file.exists());
}

#[test]
fn restores_a_deleted_directory() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let folder = dir.path().join("projet");
    std::fs::create_dir_all(folder.join("sous")).unwrap();
    std::fs::write(folder.join("sous/file.txt"), "donnée").unwrap();
    snapshot(&data, &[&folder], "supprimer projet").unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    undo_last(&data).unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join("sous/file.txt")).unwrap(),
        "donnée"
    );
}

#[test]
fn restoring_a_folder_keeps_files_added_since() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let workspace = dir.path().join("espace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("a.txt"), "avant").unwrap();
    snapshot(&data, &[&workspace], "exécution Python").unwrap();
    std::fs::write(workspace.join("a.txt"), "après").unwrap();
    std::fs::write(workspace.join("mien.txt"), "à garder").unwrap();
    undo_last(&data).unwrap();
    assert_eq!(
        std::fs::read_to_string(workspace.join("a.txt")).unwrap(),
        "avant"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("mien.txt")).unwrap(),
        "à garder"
    );
}

#[test]
fn the_history_lists_every_operation_and_undoes_the_chosen_one() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let notes = dir.path().join("notes.txt");
    let other = dir.path().join("autre.txt");
    std::fs::write(&notes, "v0").unwrap();
    std::fs::write(&other, "a0").unwrap();
    snapshot(&data, &[&notes], "premier").unwrap();
    std::fs::write(&notes, "v1").unwrap();
    snapshot(&data, &[&other], "ailleurs").unwrap();
    std::fs::write(&other, "a1").unwrap();
    snapshot(&data, &[&notes], "second").unwrap();
    std::fs::write(&notes, "v2").unwrap();

    let history = list(&data);
    let labels: Vec<&str> = history.iter().map(|item| item.label.as_str()).collect();
    assert_eq!(labels, ["second", "ailleurs", "premier"]);
    assert!(history.iter().all(|item| item.undoable && !item.restored));
    // "second" came later on the same file: undoing "premier" writes over it.
    assert_eq!(history[2].later, ["second"]);
    assert!(history[1].later.is_empty() && history[0].later.is_empty());
    assert!(history[2].paths[0].ends_with("notes.txt"));

    // The middle one, alone: the other file goes back, notes are left as they are.
    let message = undo(&data, &history[1].id).unwrap();
    assert!(message.ends_with("ailleurs"), "{message}");
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "a0");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "v2");
    assert!(list(&data)[1].restored);
    assert!(undo(&data, &history[1].id)
        .unwrap_err()
        .contains("déjà annulée"));

    // The oldest, over the later one.
    undo(&data, &history[2].id).unwrap();
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "v0");
    assert!(undo(&data, "../ailleurs").is_err());
    assert!(undo(&data, &uuid::Uuid::new_v4().to_string()).is_err());
}

#[test]
fn snapshots_in_the_same_millisecond_are_undone_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let file = dir.path().join("notes.txt");
    std::fs::write(&file, "v0").unwrap();
    // Far more snapshots than a millisecond can keep apart.
    for step in 1..=30 {
        snapshot(&data, &[&file], &format!("étape {step}")).unwrap();
        std::fs::write(&file, format!("v{step}")).unwrap();
    }
    for step in (1..=30).rev() {
        let message = undo_last(&data).unwrap();
        assert!(message.ends_with(&format!(" : étape {step}")), "{message}");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            format!("v{}", step - 1)
        );
    }
}

#[test]
fn an_operation_too_large_to_save_is_reported_then_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let small = dir.path().join("petit.txt");
    let large = dir.path().join("gros.bin");
    std::fs::write(&small, "avant").unwrap();
    snapshot(&data, &[&small], "modifier petit").unwrap();
    std::fs::write(&small, "après").unwrap();
    let file = std::fs::File::create(&large).unwrap();
    file.set_len(MAX_BACKUP_BYTES + 1).unwrap();
    snapshot(&data, &[&large], "écrire gros").unwrap();

    let error = undo_last(&data).unwrap_err();
    assert!(error.contains("écrire gros"), "{error}");
    assert_eq!(std::fs::read_to_string(&small).unwrap(), "après");
    undo_last(&data).unwrap();
    assert_eq!(std::fs::read_to_string(&small).unwrap(), "avant");
}

/// Un fichier verrouillé ne se copie pas : l'opération reste enregistrée,
/// sinon l'annulation suivante défait la précédente.
#[cfg(windows)]
#[test]
fn a_file_that_cannot_be_copied_is_reported_then_skipped() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let small = dir.path().join("petit.txt");
    let locked = dir.path().join("verrou.txt");
    std::fs::write(&small, "avant").unwrap();
    snapshot(&data, &[&small], "modifier petit").unwrap();
    std::fs::write(&small, "après").unwrap();
    std::fs::write(&locked, "x").unwrap();
    let _lock = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&locked)
        .unwrap();
    snapshot(&data, &[&locked], "écrire verrou").unwrap();

    let error = undo_last(&data).unwrap_err();
    assert!(error.contains("écrire verrou"), "{error}");
    assert_eq!(std::fs::read_to_string(&small).unwrap(), "après");
}

#[test]
fn size_stops_counting_past_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    for name in ["a", "b", "c", "d"] {
        std::fs::write(dir.path().join(name), [0u8; 10]).unwrap();
    }
    assert_eq!(dir_size(dir.path(), u64::MAX), 40);
    let partial = dir_size(dir.path(), 15);
    assert!(partial > 15 && partial < 40, "{partial}");
}

#[test]
fn a_move_is_undone_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let source = dir.path().join("a.txt");
    let destination = dir.path().join("b.txt");
    std::fs::write(&source, "contenu").unwrap();
    snapshot(&data, &[&source, &destination], "déplacement").unwrap();
    std::fs::rename(&source, &destination).unwrap();
    undo_last(&data).unwrap();
    assert_eq!(std::fs::read_to_string(&source).unwrap(), "contenu");
    assert!(!destination.exists());
}

#[test]
fn undo_restores_a_folder_replaced_by_a_file_and_the_reverse() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let folder = dir.path().join("d");
    let file = dir.path().join("a.txt");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("x.txt"), "dedans").unwrap();
    std::fs::write(&file, "texte").unwrap();
    snapshot(&data, &[&folder, &file], "remplacement").unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "fichier").unwrap();
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    undo_last(&data).unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.join("x.txt")).unwrap(),
        "dedans"
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "texte");
    assert!(undo_last(&data).is_err());
}

#[test]
fn pruning_removes_restored_then_oldest_backups() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let file = dir.path().join("f.txt");
    for content in ["un", "deux", "trois"] {
        std::fs::write(&file, content.repeat(1000)).unwrap();
        snapshot(&data, &[&file], content).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    // Room for one backup only: the newest must survive.
    prune(&data, 6000);
    std::fs::write(&file, "x").unwrap();
    assert_eq!(
        undo_last(&data).unwrap(),
        "Dernière modification annulée : trois"
    );
    assert!(undo_last(&data).is_err());
}
