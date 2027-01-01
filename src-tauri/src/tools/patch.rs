use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{str_arg, str_or, ToolContext};

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let patch = str_arg(args, "patch")?;
    if patch.trim().is_empty() {
        return Err("patch vide".into());
    }
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?;
    if !cwd.path.is_dir() {
        return Err("le dossier du patch n'existe pas".into());
    }
    // Not `git apply`: it runs the clean/smudge filters a repository's
    // .gitattributes and .git/config name, i.e. code chosen by the repository.
    // Models often write "@@" without line numbers, or slightly wrong ones:
    // each hunk is placed by its context instead.
    let files = apply_by_context(ctx, &cwd.path, &patch)
        .map_err(|e| format!("le patch ne s'applique pas : {e}"))?;
    Ok(json!({
        "cwd": ctx.guard.pretty(&cwd.path),
        "result": format!("{} fichier(s) modifié(s) en plaçant chaque bloc par son contexte", files.len()),
        "files": files,
        "undo_available": true
    }))
}

struct FilePatch {
    old: Option<String>,
    new: Option<String>,
    /// Each hunk: the old start line of its @@ header, if any, and its lines.
    hunks: Vec<Hunk>,
    /// Whether the new side ends with a newline, when a
    /// "\ No newline at end of file" marker says so.
    eol: Option<bool>,
}

/// `a/src/x.rs` -> `src/x.rs`; `/dev/null` -> None.
fn patch_path(raw: &str) -> Option<String> {
    let path = raw.split('\t').next().unwrap_or(raw).trim();
    if path == "/dev/null" {
        return None;
    }
    Some(
        path.strip_prefix("a/")
            .or_else(|| path.strip_prefix("b/"))
            .unwrap_or(path)
            .to_string(),
    )
}

fn parse_unified(patch: &str) -> Result<Vec<FilePatch>, String> {
    let mut files: Vec<FilePatch> = Vec::new();
    let lines: Vec<&str> = patch
        .lines()
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    for (i, &line) in lines.iter().enumerate() {
        // "--- x" is a file header only before "+++ y" and "@@": inside a
        // hunk it is a removed line starting with "--" (an SQL or Lua comment).
        let header =
            |at: usize, prefix: &str| lines.get(i + at).is_some_and(|l| l.starts_with(prefix));
        if let Some(rest) = line
            .strip_prefix("--- ")
            .filter(|_| header(1, "+++ ") && header(2, "@@"))
        {
            files.push(FilePatch {
                old: patch_path(rest),
                new: None,
                hunks: Vec::new(),
                eol: None,
            });
        } else if let Some(rest) = line
            .strip_prefix("+++ ")
            .filter(|_| i > 0 && lines[i - 1].starts_with("--- ") && header(1, "@@"))
        {
            let file = files.last_mut().ok_or("ligne +++ sans ligne --- avant")?;
            file.new = patch_path(rest);
        } else if line.starts_with("@@") {
            files
                .last_mut()
                .ok_or("bloc @@ sans fichier")?
                .hunks
                .push((hunk_old_start(line), Vec::new()));
        } else if let Some(file) = files.last_mut().filter(|f| !f.hunks.is_empty()) {
            push_hunk_line(file, line);
        }
    }
    if files.iter().all(|f| f.hunks.is_empty()) {
        return Err("aucun bloc reconnu (lignes ---, +++ puis @@)".into());
    }
    Ok(files)
}

/// "@@ -12,3 +12,4 @@": 12 only breaks ties between equal contexts.
fn hunk_old_start(line: &str) -> Option<usize> {
    line.strip_prefix("@@ -")
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|digits| digits.parse().ok())
}

/// Adds one line to the last hunk of `file`, which has one.
fn push_hunk_line(file: &mut FilePatch, line: &str) {
    let Some((_, hunk)) = file.hunks.last_mut() else {
        return;
    };
    match line.chars().next() {
        Some(kind @ (' ' | '-' | '+')) => hunk.push((kind, line[1..].to_string())),
        None => hunk.push((' ', String::new())),
        // "\ No newline at end of file" is about the side of the line before it.
        Some('\\') => match hunk.last().map(|(kind, _)| *kind) {
            Some('-') => file.eol = file.eol.or(Some(true)),
            Some(_) => file.eol = Some(false),
            None => {}
        },
        _ => {} // "diff --git", "index"
    }
}

/// Finds `needle` in `lines`; a second pass ignores trailing spaces. When it
/// appears several times, the line number of the @@ header (`hint`, 0-based)
/// picks the closest one, as git does.
fn locate(lines: &[String], needle: &[String], hint: Option<usize>) -> Result<usize, String> {
    for loose in [false, true] {
        // File lines keep their own \r: it is not part of the text.
        let same = |a: &String, b: &String| {
            let a = a.strip_suffix('\r').unwrap_or(a);
            if loose {
                a.trim_end() == b.trim_end()
            } else {
                a == b.as_str()
            }
        };
        let found: Vec<usize> = (0..=lines.len().saturating_sub(needle.len()))
            .filter(|&i| {
                lines.len() >= needle.len()
                    && needle
                        .iter()
                        .enumerate()
                        .all(|(k, n)| same(&lines[i + k], n))
            })
            .collect();
        match (found.len(), hint) {
            (1, _) => return Ok(found[0]),
            (0, _) => continue,
            (_, Some(hint)) => return Ok(*found.iter().min_by_key(|&&i| i.abs_diff(hint)).unwrap()),
            _ => return Err("contexte présent plusieurs fois : ajoute des lignes de contexte ou le numéro de ligne dans @@".into()),
        }
    }
    Err("contexte introuvable dans le fichier".into())
}

/// One hunk: the old start line of its @@ header, if any, and its lines.
type Hunk = (Option<usize>, Vec<(char, String)>);
/// A path to write with its new text, or to remove (None).
type Write = (PathBuf, Option<String>);

/// Applies every hunk by matching its context lines, ignoring the numbers in
/// the @@ header. Nothing is written unless every hunk of every file fits.
fn apply_by_context(ctx: &ToolContext, root: &Path, patch: &str) -> Result<Vec<String>, String> {
    let _editing = super::files::editing();
    let mut writes: Vec<Write> = Vec::new();
    // A second section on a file would reread the disk and its write would
    // silently drop the first one's changes.
    let mut seen: Vec<PathBuf> = Vec::new();
    for file in parse_unified(patch)? {
        writes.extend(plan_file(ctx, root, &file, &mut seen)?);
    }
    write_all(ctx, &writes)
}

fn claim(seen: &mut Vec<PathBuf>, path: &Path, name: &str) -> Result<(), String> {
    if seen.iter().any(|p| p == path) {
        return Err(format!(
            "{name} est touché par plusieurs sections du patch : regroupe ses blocs dans une seule"
        ));
    }
    seen.push(path.to_path_buf());
    Ok(())
}

/// Checks one file section against the disk, without writing anything, and
/// returns its writes: the new text, then the old name of a rename.
fn plan_file(
    ctx: &ToolContext,
    root: &Path,
    file: &FilePatch,
    seen: &mut Vec<PathBuf>,
) -> Result<Vec<Write>, String> {
    let target = file
        .new
        .clone()
        .or(file.old.clone())
        .ok_or("chemin de fichier absent")?;
    let resolved = ctx.guard.resolve(&root.join(&target).to_string_lossy())?;
    let path = resolved.path;
    claim(seen, &path, &target)?;
    if file.new.is_none() {
        check_deletion(&path, &target, &file.hunks)?;
        // The link itself, not its target, as delete_path does.
        return Ok(vec![(resolved.requested, None)]);
    }
    let ((mut lines, crlf, trailing), renamed_from) =
        read_source(ctx, root, file.old.as_deref(), &path, &target, seen)?;
    let ending = if crlf { "\r" } else { "" };
    place_hunks(&mut lines, &file.hunks, ending).map_err(|e| format!("{target}, {e}"))?;
    // git writes "x\n" for a new file unless the marker says otherwise.
    let text = join_text(&lines, file.eol.unwrap_or(trailing));
    let mut writes = vec![(path, Some(text))];
    writes.extend(renamed_from.map(|source| (source, None)));
    Ok(writes)
}

/// The text a section edits, split by `split_text` (none when it creates
/// `path`), and the old name to remove when it renames `old` to `path`.
type Source = ((Vec<String>, bool, bool), Option<PathBuf>);

fn read_source(
    ctx: &ToolContext,
    root: &Path,
    old: Option<&str>,
    path: &Path,
    target: &str,
    seen: &mut Vec<PathBuf>,
) -> Result<Source, String> {
    let Some(old) = old else {
        if path.exists() {
            return Err(format!("{target} existe déjà : le patch le crée"));
        }
        return Ok(((Vec::new(), false, true), None));
    };
    // A rename reads the old name, writes the new one, removes the old.
    let source = ctx.guard.resolve(&root.join(old).to_string_lossy())?;
    let text = std::fs::read_to_string(&source.path).map_err(|e| format!("{old} : {e}"))?;
    let mut renamed_from = None;
    if source.path != path {
        claim(seen, &source.path, old)?;
        if path.exists() {
            return Err(format!("{target} existe déjà : le patch y renomme {old}"));
        }
        renamed_from = Some(source.requested);
    }
    Ok((split_text(&text), renamed_from))
}

/// Deletion: only of a file holding exactly the lines it removes.
fn check_deletion(path: &Path, target: &str, hunks: &[Hunk]) -> Result<(), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{target} : {e}"))?;
    let removed: Vec<&str> = hunks
        .iter()
        .flat_map(|(_, h)| h)
        .filter(|(k, _)| *k != '+')
        .map(|(_, l)| l.as_str())
        .collect();
    if !text.lines().map(|l| l.trim_end_matches('\r')).eq(removed) {
        return Err(format!(
            "{target} : son contenu ne correspond pas aux lignes que le patch supprime"
        ));
    }
    Ok(())
}

/// A file's lines, whether CRLF is its most common ending, and whether it
/// ends with a newline (an empty file counts as one).
fn split_text(text: &str) -> (Vec<String>, bool, bool) {
    // Each line keeps its own ending; added lines take the most common one.
    let crlf = text.matches("\r\n").count() * 2 > text.matches('\n').count();
    let mut lines: Vec<String> = text
        .split_inclusive('\n')
        .map(|l| l.strip_suffix('\n').unwrap_or(l).to_string())
        .collect();
    if crlf && !text.ends_with('\n') {
        // Removed again in join_text if it stays the last line.
        lines
            .last_mut()
            .into_iter()
            .for_each(|last| last.push('\r'));
    }
    (lines, crlf, text.is_empty() || text.ends_with('\n'))
}

/// The text of `lines`, ending with a newline when `trailing` says so.
fn join_text(lines: &[String], trailing: bool) -> String {
    let mut text = lines.join("\n");
    if trailing && !lines.is_empty() {
        text.push('\n');
    } else if text.ends_with('\r') {
        text.pop(); // the last line's ending, with nothing after it
    }
    text
}

/// Places each hunk in `lines` by its context and applies it; `ending` is
/// appended to added lines. Works on lines only: no file is read or written.
/// Errors start with "bloc N : ".
fn place_hunks(lines: &mut Vec<String>, hunks: &[Hunk], ending: &str) -> Result<(), String> {
    let original_len = lines.len();
    let mut previous: Option<usize> = None;
    // Lines added minus lines removed by the hunks already applied.
    let mut shift: isize = 0;
    for (n, (start, hunk)) in hunks.iter().enumerate() {
        let old: Vec<String> = hunk
            .iter()
            .filter(|(k, _)| *k != '+')
            .map(|(_, l)| l.clone())
            .collect();
        // The shift of earlier hunks only fits hunks given in file order.
        if let (Some(start), Some(before)) = (*start, previous) {
            if start < before {
                return Err(format!("bloc {} : @@ -{start} vient après @@ -{before} ; donne les blocs dans l'ordre du fichier", n + 1));
            }
        }
        previous = start.or(previous);
        if let Some(start) =
            start.filter(|&s| old.is_empty() && original_len > 0 && s > original_len)
        {
            return Err(format!(
                "bloc {} : la ligne {start} dépasse la fin du fichier ({original_len} lignes)",
                n + 1
            ));
        }
        // "-12,3" starts at line 12; "-12,0" (pure addition) inserts after it.
        let hint = start.map(|line| {
            let line = if old.is_empty() {
                line
            } else {
                line.saturating_sub(1)
            };
            line.saturating_add_signed(shift).min(lines.len())
        });
        let at = hunk_start(lines, &old, hint).map_err(|e| format!("bloc {} : {e}", n + 1))?;
        shift += splice_hunk(lines, at, hunk, ending);
    }
    Ok(())
}

/// Where a hunk whose old side is `old` starts in `lines`.
fn hunk_start(lines: &[String], old: &[String], hint: Option<usize>) -> Result<usize, String> {
    if !old.is_empty() {
        return locate(lines, old, hint);
    }
    match hint {
        Some(at) => Ok(at),
        None if lines.is_empty() => Ok(0),
        None => Err("aucune ligne de contexte pour le placer".into()),
    }
}

/// Replaces the hunk's old side at `at` by its new side; returns the change
/// in line count.
fn splice_hunk(lines: &mut Vec<String>, at: usize, hunk: &[(char, String)], ending: &str) -> isize {
    // Context lines keep the file's own text and ending.
    let mut end = at;
    let mut new = Vec::new();
    for (kind, line) in hunk {
        match kind {
            '+' => new.push(format!("{line}{ending}")),
            ' ' => {
                new.push(lines[end].clone());
                end += 1;
            }
            _ => end += 1,
        }
    }
    let shift = new.len() as isize - (end - at) as isize;
    lines.splice(at..end, new);
    shift
}

/// Backs up, then writes or removes every path, in order.
fn write_all(ctx: &ToolContext, writes: &[Write]) -> Result<Vec<String>, String> {
    let paths: Vec<&Path> = writes.iter().map(|(p, _)| p.as_path()).collect();
    ctx.backup(&paths, "application de patch");
    let mut done = Vec::new();
    for (path, text) in writes {
        match text {
            Some(text) => super::files::write_atomic(path, text.as_bytes())?,
            None => std::fs::remove_file(path).map_err(|e| format!("suppression : {e}"))?,
        }
        done.push(ctx.guard.pretty(path));
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::tools::test_context as ctx;

    #[tokio::test]
    async fn places_hunks_without_line_numbers_by_context() {
        let dir = std::env::temp_dir().join(format!("agion-patch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/main.rs"),
            "use x;\r\nfn hello() {}\r\nfn main() {}\r\n",
        )
        .unwrap();
        let patch = "--- a/src/main.rs\n+++ b/src/main.rs\n@@\n-fn hello() {}\n+fn bonjour() {}\n fn main() {}\n";
        run(&ctx(&dir), &json!({"patch": patch})).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
            "use x;\r\nfn bonjour() {}\r\nfn main() {}\r\n"
        );
        // An ambiguous context changes nothing.
        std::fs::write(dir.join("b.txt"), "x\nx\n").unwrap();
        let ambiguous = "--- a/b.txt\n+++ b/b.txt\n@@\n-x\n+y\n";
        assert!(run(&ctx(&dir), &json!({"patch": ambiguous})).await.is_err());
        // With line numbers, the closest copy is changed, as git does, and a
        // pure addition lands after the named line.
        std::fs::write(dir.join("c.txt"), "x\na\nx\nb\n").unwrap();
        let numbered = "--- a/c.txt\n+++ b/c.txt\n@@ -3,1 +3,1 @@\n-x\n+y\n@@ -4,0 +5,1 @@\n+c\n";
        run(&ctx(&dir), &json!({"patch": numbered})).await.unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("c.txt")).unwrap(),
            "x\na\ny\nb\nc\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("b.txt")).unwrap(),
            "x\nx\n"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn applies_a_simple_patch() {
        let dir = std::env::temp_dir().join(format!("agion-patch-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), "ancien\n").unwrap();
        let patch = "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-ancien\n+nouveau\n";
        run(&ctx(&dir), &json!({"patch": patch, "cwd": "."}))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("a.txt")).unwrap(),
            "nouveau\n"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn removed_sql_comment_is_a_line_not_a_header() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("q.sql"), "select 1;\n-- TODO\nselect 2;\n").unwrap();
        let patch = "--- a/q.sql\n+++ b/q.sql\n@@ -1,3 +1,2 @@\n select 1;\n--- TODO\n select 2;\n";
        let out = run(&ctx(dir.path()), &json!({"patch": patch}))
            .await
            .unwrap();
        assert_eq!(out["files"], json!(["q.sql"]));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("q.sql")).unwrap(),
            "select 1;\nselect 2;\n"
        );
        let names: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert!(
            !names.iter().any(|n| n.to_string_lossy().contains("TODO")),
            "{names:?}"
        );
    }

    #[tokio::test]
    async fn creates_deletes_and_renames_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("old.txt"), "bye\n").unwrap();
        std::fs::write(dir.path().join("a.txt"), "un\ndeux\n").unwrap();
        let patch = "--- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+salut\n\
--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-bye\n\
--- a/a.txt\n+++ b/b.txt\n@@ -1,2 +1,2 @@\n un\n-deux\n+trois\n";
        run(&ctx(dir.path()), &json!({"patch": patch}))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("new.txt")).unwrap(),
            "salut\n"
        );
        assert!(!dir.path().join("old.txt").exists());
        assert!(!dir.path().join("a.txt").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("b.txt")).unwrap(),
            "un\ntrois\n"
        );
        // Creating a file that exists is refused.
        assert!(run(
            &ctx(dir.path()),
            &json!({"patch": "--- /dev/null\n+++ b/b.txt\n@@\n+x\n"})
        )
        .await
        .is_err());
        // So is renaming onto a file that exists.
        let onto = "--- a/new.txt\n+++ b/b.txt\n@@\n-salut\n+x\n";
        assert!(run(&ctx(dir.path()), &json!({"patch": onto}))
            .await
            .unwrap_err()
            .contains("y renomme new.txt"));
    }

    #[tokio::test]
    async fn a_file_in_two_sections_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "un\ndeux\n").unwrap();
        let twice =
            "--- a/a.txt\n+++ b/a.txt\n@@\n-un\n+1\n--- a/a.txt\n+++ b/a.txt\n@@\n-deux\n+2\n";
        let error = run(&ctx(dir.path()), &json!({"patch": twice}))
            .await
            .unwrap_err();
        assert!(error.contains("plusieurs sections"), "{error}");
        let rename_then_edit =
            "--- a/a.txt\n+++ b/b.txt\n@@\n-un\n+1\n--- a/a.txt\n+++ b/a.txt\n@@\n-deux\n+2\n";
        assert!(run(&ctx(dir.path()), &json!({"patch": rename_then_edit}))
            .await
            .is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "un\ndeux\n"
        );
        assert!(!dir.path().join("b.txt").exists());
    }

    #[tokio::test]
    async fn deletions_are_checked_before_anything_is_written() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "un\n").unwrap();
        std::fs::write(dir.path().join("old.txt"), "garde\r\n").unwrap();
        let missing = "--- a/a.txt\n+++ b/a.txt\n@@\n-un\n+1\n--- a/absent.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n";
        assert!(run(&ctx(dir.path()), &json!({"patch": missing}))
            .await
            .is_err());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "un\n"
        );
        let different = "--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-autre\n";
        let error = run(&ctx(dir.path()), &json!({"patch": different}))
            .await
            .unwrap_err();
        assert!(error.contains("ne correspond pas"), "{error}");
        assert!(dir.path().join("old.txt").exists());
        let same = "--- a/old.txt\n+++ /dev/null\n@@ -1 +0,0 @@\n-garde\n";
        run(&ctx(dir.path()), &json!({"patch": same}))
            .await
            .unwrap();
        assert!(!dir.path().join("old.txt").exists());
    }

    #[tokio::test]
    async fn numbered_hunks_must_be_in_order_and_inside_the_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "un\ndeux\n").unwrap();
        let reversed = "--- a/a.txt\n+++ b/a.txt\n@@ -2 +2 @@\n-deux\n+2\n@@ -1 +1 @@\n-un\n+1\n";
        assert!(run(&ctx(dir.path()), &json!({"patch": reversed}))
            .await
            .unwrap_err()
            .contains("ordre"));
        let past_end = "--- a/a.txt\n+++ b/a.txt\n@@ -500,0 +501 @@\n+fin\n";
        assert!(run(&ctx(dir.path()), &json!({"patch": past_end}))
            .await
            .unwrap_err()
            .contains("dépasse"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "un\ndeux\n"
        );
    }

    #[tokio::test]
    async fn line_endings_and_final_newline_follow_the_file_and_the_marker() {
        let dir = tempfile::tempdir().unwrap();
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap();
        // A mixed file keeps each line's own ending.
        std::fs::write(dir.path().join("mixed.txt"), "a\nb\r\nc\n").unwrap();
        run(
            &ctx(dir.path()),
            &json!({"patch": "--- a/mixed.txt\n+++ b/mixed.txt\n@@\n-a\n+A\n b\n"}),
        )
        .await
        .unwrap();
        assert_eq!(read("mixed.txt"), "A\nb\r\nc\n");
        // A line added after the last one of a CRLF file without final newline.
        std::fs::write(dir.path().join("crlf.txt"), "a\r\nb").unwrap();
        run(
            &ctx(dir.path()),
            &json!({"patch": "--- a/crlf.txt\n+++ b/crlf.txt\n@@ -2,0 +3 @@\n+c\n"}),
        )
        .await
        .unwrap();
        assert_eq!(read("crlf.txt"), "a\r\nb\r\nc");
        // New and empty files get a final newline unless the marker says otherwise.
        std::fs::write(dir.path().join("empty.txt"), "").unwrap();
        run(
            &ctx(dir.path()),
            &json!({"patch": "--- a/empty.txt\n+++ b/empty.txt\n@@ -0,0 +1 @@\n+x\n"}),
        )
        .await
        .unwrap();
        assert_eq!(read("empty.txt"), "x\n");
        let bare =
            "--- /dev/null\n+++ b/bare.txt\n@@ -0,0 +1 @@\n+x\n\\ No newline at end of file\n";
        run(&ctx(dir.path()), &json!({"patch": bare}))
            .await
            .unwrap();
        assert_eq!(read("bare.txt"), "x");
    }

    #[test]
    fn parse_unified_reads_headers_hunks_and_markers() {
        let patch = "diff --git a/x b/x\r\nindex 1..2\n--- a/x\n+++ b/y\t2024\n@@ -12,3 +12,4 @@ fn\n a\n\n-b\n\\ No newline at end of file\n--- c\n+++ d\n\
--- /dev/null\n+++ b/n\n@@\n+n\n\\ No newline\n@@ -x\n \n\\ marker\n";
        let files = parse_unified(patch).unwrap();
        assert_eq!(files.len(), 2);
        let first = &files[0];
        assert_eq!(
            (first.old.as_deref(), first.new.as_deref(), first.eol),
            (Some("x"), Some("y"), Some(true))
        );
        let lines = |h: &Hunk| {
            h.1.iter()
                .map(|(k, l)| format!("{k}{l}"))
                .collect::<Vec<_>>()
        };
        assert_eq!(first.hunks.len(), 1);
        assert_eq!(first.hunks[0].0, Some(12));
        assert_eq!(lines(&first.hunks[0]), [" a", " ", "-b", "--- c", "+++ d"]);
        let second = &files[1];
        assert_eq!(
            (second.old.as_deref(), second.new.as_deref(), second.eol),
            (None, Some("n"), Some(false))
        );
        assert_eq!(
            second.hunks.iter().map(|h| h.0).collect::<Vec<_>>(),
            [None, None]
        );
        assert_eq!(lines(&second.hunks[0]), ["+n"]);
        assert_eq!(lines(&second.hunks[1]), [" "]);
        // A "\" marker after a removed line does not override an earlier one.
        let kept = parse_unified("--- a\n+++ b\n@@\n+x\n\\ m\n-y\n\\ m\n").unwrap();
        assert_eq!(kept[0].eol, Some(false));
        let first_marker = parse_unified("--- a\n+++ b\n@@\n\\ m\n").unwrap();
        assert_eq!(first_marker[0].eol, None);
        assert_eq!(
            parse_unified("@@\n+x\n").err().unwrap(),
            "bloc @@ sans fichier"
        );
        assert_eq!(
            parse_unified("texte\n").err().unwrap(),
            "aucun bloc reconnu (lignes ---, +++ puis @@)"
        );
        assert_eq!(
            parse_unified("--- a\n+++ b\n@@ -1 @@\n--- a\n+++ b\n@@\n")
                .unwrap()
                .len(),
            2
        );
    }

    fn hunk(start: Option<usize>, lines: &[&str]) -> Hunk {
        (
            start,
            lines
                .iter()
                .map(|l| (l.chars().next().unwrap(), l[1..].to_string()))
                .collect(),
        )
    }

    fn placed(text: &str, hunks: &[Hunk]) -> Result<String, String> {
        let (mut lines, crlf, trailing) = split_text(text);
        place_hunks(&mut lines, hunks, if crlf { "\r" } else { "" })?;
        Ok(join_text(&lines, trailing))
    }

    #[test]
    fn place_hunks_works_on_lines_alone() {
        // By context, with the dominant CRLF ending on the added line.
        let swap = [hunk(None, &["-b", "+B", " c"])];
        assert_eq!(placed("a\r\nb\r\nc\r\n", &swap).unwrap(), "a\r\nB\r\nc\r\n");
        // Later hunks follow the shift of earlier ones.
        let two = [hunk(Some(1), &["+0"]), hunk(Some(2), &["-b", "+B"])];
        assert_eq!(placed("a\nb\nc\n", &two).unwrap(), "a\n0\nB\nc\n");
        // An empty file takes a pure addition without line number.
        assert_eq!(placed("", &[hunk(None, &["+x"])]).unwrap(), "x\n");
        // Errors name the hunk, without any file name.
        let none = [hunk(None, &["+x"])];
        assert_eq!(
            placed("a\n", &none).unwrap_err(),
            "bloc 1 : aucune ligne de contexte pour le placer"
        );
        let missing = [hunk(None, &["-a", "+b"]), hunk(None, &["-z", "+y"])];
        assert_eq!(
            placed("a\n", &missing).unwrap_err(),
            "bloc 2 : contexte introuvable dans le fichier"
        );
        let reversed = [hunk(Some(2), &["-b"]), hunk(Some(1), &["-a"])];
        assert!(placed("a\nb\n", &reversed)
            .unwrap_err()
            .starts_with("bloc 2 : @@ -1 vient après @@ -2"));
        let past_end = [hunk(Some(9), &["+z"])];
        assert_eq!(
            placed("a\n", &past_end).unwrap_err(),
            "bloc 1 : la ligne 9 dépasse la fin du fichier (1 lignes)"
        );
    }
}
