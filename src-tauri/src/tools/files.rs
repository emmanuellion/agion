use serde_json::{json, Value};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::{bool_or, str_arg, str_or, u64_or, ToolContext};

const MAX_READ_BYTES: u64 = 8 * 1024 * 1024;
const MAX_WRITE_BYTES: usize = 8 * 1024 * 1024;
const MAX_LIST_ENTRIES: usize = 500;

fn modified_ms(meta: &fs::Metadata) -> Option<u64> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
}

fn kind_of(meta: &fs::Metadata) -> &'static str {
    if meta.is_dir() {
        "dir"
    } else if meta.is_file() {
        "file"
    } else if meta.file_type().is_symlink() {
        "symlink"
    } else {
        "other"
    }
}

fn display_path(ctx: &ToolContext, path: &Path) -> String {
    ctx.guard.pretty(path)
}

pub fn list_dir(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_or(args, "path", ".");
    let depth = u64_or(args, "depth", 1).clamp(1, 3) as usize;
    let include_hidden = bool_or(args, "include_hidden", false);
    let resolved = ctx.guard.resolve(&raw)?;
    if !resolved.path.is_dir() {
        return Err(format!(
            "« {} » n'est pas un dossier",
            display_path(ctx, &resolved.path)
        ));
    }

    let mut entries = Vec::new();
    let mut truncated = false;
    walk_dir(
        ctx,
        &resolved.path,
        depth,
        include_hidden,
        &mut entries,
        &mut truncated,
    );

    Ok(json!({
        "path": display_path(ctx, &resolved.path),
        "entries": entries,
        "count": entries.len(),
        "truncated": truncated
    }))
}

fn walk_dir(
    ctx: &ToolContext,
    dir: &Path,
    depth_left: usize,
    include_hidden: bool,
    out: &mut Vec<Value>,
    truncated: &mut bool,
) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    let mut children: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
    children.sort_by(|a, b| {
        let ad = a.is_dir();
        let bd = b.is_dir();
        bd.cmp(&ad).then_with(|| a.file_name().cmp(&b.file_name()))
    });

    for path in children {
        if out.len() >= MAX_LIST_ENTRIES {
            *truncated = true;
            return;
        }
        let Some(name) = path.file_name().map(|s| s.to_string_lossy().to_string()) else {
            continue;
        };
        if !include_hidden && name.starts_with('.') {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let kind = kind_of(&meta);
        out.push(json!({
            "name": name,
            "path": display_path(ctx, &path),
            "kind": kind,
            "size": if meta.is_file() { meta.len() } else { 0 },
            "modified_ms": modified_ms(&meta),
        }));
        if meta.is_dir() && depth_left > 1 {
            walk_dir(ctx, &path, depth_left - 1, include_hidden, out, truncated);
        }
    }
}

pub fn read_file(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "path")?;
    let resolved = ctx.guard.resolve(&raw)?;
    let meta = fs::metadata(&resolved.path).map_err(|e| {
        format!(
            "impossible de lire « {} » : {e}",
            display_path(ctx, &resolved.path)
        )
    })?;
    if meta.is_dir() {
        return Err("c'est un dossier ; utilise list_dir".into());
    }
    if meta.len() > MAX_READ_BYTES {
        return Err(format!(
            "fichier trop volumineux ({} octets, limite {}). Cherche le passage utile avec search_text.",
            meta.len(),
            MAX_READ_BYTES
        ));
    }
    let bytes = fs::read(&resolved.path).map_err(|e| format!("lecture impossible : {e}"))?;
    if bytes.iter().take(8192).any(|b| *b == 0) {
        return Err("fichier binaire : read_file ne lit que du texte. Pour un PDF ou un fichier Office, utilise read_document.".into());
    }
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let total = lines.len();
    let offset = u64_or(args, "offset", 1).max(1) as usize;
    let limit = u64_or(args, "limit", 2000).clamp(1, 5000) as usize;
    let start = (offset - 1).min(total);
    let wanted = (start + limit).min(total);
    // Whole lines that fit in one result, escapes counted; the rest of the
    // fields and the path need some room too.
    let room = ctx.output_cap.saturating_sub(600);
    let mut used = 0;
    let fitting = lines[start..wanted]
        .iter()
        .take_while(|line| {
            used += json!(line).to_string().chars().count();
            used <= room
        })
        .count();
    // A line longer than a whole result: its start, then the next lines.
    let cut_line = fitting == 0 && start < wanted;
    let end = start + if cut_line { 1 } else { fitting };
    let content = if cut_line {
        super::truncate_chars(lines[start], room / 2).0
    } else {
        lines[start..end].join("\n")
    };

    let mut value = json!({
        "path": display_path(ctx, &resolved.path),
        "content": content,
        "total_lines": total,
        "start_line": if total == 0 { 0 } else { start + 1 },
        "end_line": end,
        "truncated": end < total || start > 0,
        "size": meta.len()
    });
    if end < wanted || cut_line {
        let cut = if cut_line {
            format!(
                "La ligne {} est trop longue : seul son début est donné. ",
                start + 1
            )
        } else {
            String::new()
        };
        value["note"] = json!(format!(
            "{cut}Lignes {} à {end} sur {total}. Pour la suite, passe offset: {}.",
            start + 1,
            end + 1
        ));
    }
    Ok(value)
}

pub fn write_file(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "path")?;
    let content = str_arg(args, "content")?;
    check_write_size(&content, "contenu trop volumineux")?;
    let create_parents = bool_or(args, "create_parents", true);
    let overwrite = bool_or(args, "overwrite", true);
    // A long file is written in several calls: each one stays under the
    // answer's token limit.
    let append = bool_or(args, "append", false);
    let resolved = ctx.guard.resolve(&raw)?;
    let path = &resolved.path;
    let existed = path.exists();
    check_destination(path, overwrite || append)?;
    let content = after_previous(path, content, append && existed)?;
    check_write_size(&content, "fichier trop volumineux après ajout")?;
    if create_parents {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("création du dossier impossible : {e}"))?;
        }
    }
    ctx.backup(&[path], "écriture de fichier");
    write_atomic(path, content.as_bytes())?;
    Ok(json!({
        "path": display_path(ctx, path),
        "bytes": content.len(),
        "lines": content.lines().count(),
        "created": !existed,
        "appended": append && existed
    }))
}

fn check_write_size(content: &str, what: &str) -> Result<(), String> {
    if content.len() > MAX_WRITE_BYTES {
        return Err(format!(
            "{what} ({} octets, limite {})",
            content.len(),
            MAX_WRITE_BYTES
        ));
    }
    Ok(())
}

/// An existing destination must be a file that may be replaced or appended to.
fn check_destination(path: &Path, replaceable: bool) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    if path.is_dir() {
        return Err("la destination est un dossier".into());
    }
    if !replaceable {
        return Err("le fichier existe déjà (overwrite=false)".into());
    }
    Ok(())
}

/// `content` after the file's current text when it appends to it.
fn after_previous(path: &Path, content: String, append: bool) -> Result<String, String> {
    if !append {
        return Ok(content);
    }
    let mut previous =
        fs::read_to_string(path).map_err(|e| format!("lecture avant ajout : {e}"))?;
    previous.push_str(&content);
    Ok(previous)
}

/// Opens a file or folder with its default application, as a double click
/// would. Files that can run code are refused: only the user opens those.
pub fn open_path(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "path")?;
    let resolved = ctx.guard.resolve(&raw)?;
    let path = resolved.path.to_string_lossy().to_string();
    crate::local_path::open(&path, &ctx.workspace, false).map_err(|error| {
        if error.starts_with("__confirm__:") {
            "ce fichier peut exécuter du code : il ne s'ouvre pas depuis un outil. Donne son chemin à l'utilisateur pour qu'il l'ouvre lui-même.".to_string()
        } else {
            error
        }
    })?;
    Ok(json!({ "path": display_path(ctx, &resolved.path), "opened": true }))
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "destination sans dossier parent".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("dossier parent : {e}"))?;
    let permissions = fs::metadata(path).ok().map(|meta| meta.permissions());
    // Refused on every OS: Windows cannot rename over a read-only file anyway.
    if permissions.as_ref().is_some_and(|p| p.readonly()) {
        return Err("le fichier est en lecture seule".into());
    }
    let tmp = parent.join(format!(".agion-tmp-{}", uuid::Uuid::new_v4()));
    {
        let mut file =
            fs::File::create(&tmp).map_err(|e| format!("création du fichier temporaire : {e}"))?;
        file.write_all(bytes)
            .map_err(|e| format!("écriture : {e}"))?;
        file.sync_all().ok();
    }
    // Keeps the exec bit and the mode of the file it replaces.
    if let Some(permissions) = permissions {
        fs::set_permissions(&tmp, permissions).ok();
    }
    // rename replaces an existing file, on Windows too.
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("enregistrement impossible : {e}")
    })
}

/// Held from the reading of a file to its writing: of two agents in the same
/// file, the second edits what the first wrote.
pub(super) fn editing() -> std::sync::MutexGuard<'static, ()> {
    static EDITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    EDITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn edit_file(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "path")?;
    // One replacement, or several in one call with `edits`.
    let edits: Vec<Value> = match args.get("edits").and_then(Value::as_array) {
        Some(list) if !list.is_empty() => list.clone(),
        _ => vec![args.clone()],
    };
    if edits.len() > 50 {
        return Err("50 remplacements maximum par appel".into());
    }
    let resolved = ctx.guard.resolve(&raw)?;
    let _editing = editing();
    let meta = fs::metadata(&resolved.path).map_err(|e| format!("fichier introuvable : {e}"))?;
    if meta.len() > MAX_READ_BYTES {
        return Err("fichier trop volumineux pour une édition ciblée".into());
    }
    let mut text = fs::read_to_string(&resolved.path)
        .map_err(|e| format!("le fichier n'est pas du texte UTF-8 : {e}"))?;
    let several = edits.len() > 1;
    let mut replacements = 0;
    // Applied in order on the text in memory: nothing is written if one fails.
    for (index, edit) in edits.iter().enumerate() {
        let which = if several {
            format!("remplacement {} : ", index + 1)
        } else {
            String::new()
        };
        let (edited, count) = apply_edit(&text, edit, &which, several)?;
        text = edited;
        replacements += count;
    }
    ctx.backup(&[&resolved.path], "modification de fichier");
    write_atomic(&resolved.path, text.as_bytes())?;
    Ok(json!({
        "path": display_path(ctx, &resolved.path),
        "replacements": replacements,
        "bytes": text.len()
    }))
}

/// Applies one edit of edit_file to `text`: returns the new text and the
/// number of replacements. `which` prefixes the errors when there are several.
fn apply_edit(
    text: &str,
    edit: &Value,
    which: &str,
    several: bool,
) -> Result<(String, usize), String> {
    let old = str_arg(edit, "old_string").map_err(|e| format!("{which}{e}"))?;
    let new = str_arg(edit, "new_string").map_err(|e| format!("{which}{e}"))?;
    let replace_all = bool_or(edit, "replace_all", false);
    if old.is_empty() {
        return Err(format!("{which}old_string ne peut pas être vide"));
    }
    // read_file shows lines without \r: a multi-line old_string written
    // from it has \n where a CRLF file has \r\n.
    let crlf = text.contains("\r\n");
    let old = if crlf && old.contains('\n') && !old.contains("\r\n") {
        old.replace('\n', "\r\n")
    } else {
        old
    };
    // The file alone decides: a line added to a CRLF file ends in \r\n too.
    let new = if crlf {
        new.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        new
    };
    let count = text.matches(&old).count();
    if count == 0 {
        return Err(format!(
            "{which}old_string introuvable. Vérifie les espaces, les retours à la ligne et la casse ; relis le fichier.{}",
            if several { " Aucun remplacement n'a été écrit." } else { "" }
        ));
    }
    if count > 1 && !replace_all {
        return Err(format!(
            "{which}old_string apparaît {count} fois. Ajoute du contexte pour le rendre unique, ou passe replace_all=true."
        ));
    }
    if replace_all {
        Ok((text.replace(&old, &new), count))
    } else {
        Ok((text.replacen(&old, &new, 1), 1))
    }
}

pub fn delete_path(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "path")?;
    let permanent = bool_or(args, "permanent", false);
    let resolved = ctx.guard.resolve(&raw)?;
    // Delete the link itself when the requested path is a symlink, not its target.
    let path = &resolved.requested;
    let meta = fs::symlink_metadata(path).map_err(|e| format!("introuvable : {e}"))?;
    ctx.guard.assert_deletable(path)?;
    let kind = kind_of(&meta);

    ctx.backup(&[path], "suppression");
    if permanent {
        if meta.is_dir() {
            fs::remove_dir_all(path).map_err(|e| format!("suppression du dossier : {e}"))?;
        } else {
            fs::remove_file(path).map_err(|e| format!("suppression du fichier : {e}"))?;
        }
        Ok(json!({
            "path": display_path(ctx, path),
            "kind": kind,
            "permanent": true
        }))
    } else {
        trash::delete(path).map_err(|e| {
            format!("mise à la corbeille impossible ({e}). Utilise permanent=true pour supprimer définitivement.")
        })?;
        Ok(json!({
            "path": display_path(ctx, path),
            "kind": kind,
            "permanent": false,
            "note": "Élément placé dans la corbeille."
        }))
    }
}

pub fn move_path(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let src_raw = str_arg(args, "source")?;
    let dst_raw = str_arg(args, "destination")?;
    let copy = bool_or(args, "copy", false);
    let overwrite = bool_or(args, "overwrite", false);
    let src = ctx.guard.resolve(&src_raw)?;
    let dst = ctx.guard.resolve(&dst_raw)?;
    check_move(ctx, &src.path, &dst.path, overwrite)?;
    // Copying leaves the source untouched: only the destination changes.
    let touched: &[&Path] = if copy {
        &[&dst.path]
    } else {
        &[&src.path, &dst.path]
    };
    ctx.backup(touched, if copy { "copie" } else { "déplacement" });
    replace_with(&src.path, &dst.path, copy)?;
    Ok(json!({
        "source": display_path(ctx, &src.path),
        "destination": display_path(ctx, &dst.path),
        "copied": copy
    }))
}

/// Safety checks of move_path, run before anything is written.
fn check_move(ctx: &ToolContext, src: &Path, dst: &Path, overwrite: bool) -> Result<(), String> {
    if !src.exists() {
        return Err("la source n'existe pas".into());
    }
    if src == ctx.guard.workspace {
        return Err("refus de déplacer la racine de l'espace de travail".into());
    }
    if src == dst {
        return Err("source et destination sont identiques".into());
    }
    // Onto a parent, overwrite would delete the source with it (onto "." the
    // whole workspace); into itself, a copy would never end.
    if src.starts_with(dst) || dst.starts_with(src) {
        return Err("la source et la destination se contiennent l'une l'autre".into());
    }
    if dst.exists() {
        if !overwrite {
            return Err("la destination existe déjà (overwrite=false)".into());
        }
        ctx.guard.assert_deletable(dst)?;
    }
    Ok(())
}

/// Replaces `dst` by a copy of `src`, or by `src` itself; checked and backed
/// up by move_path.
fn replace_with(src: &Path, dst: &Path, copy: bool) -> Result<(), String> {
    if dst.exists() {
        remove_any(dst).map_err(|e| format!("destination : {e}"))?;
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("dossier de destination : {e}"))?;
    }

    if copy {
        copy_recursive(src, dst).map_err(|e| format!("copie : {e}"))?;
    } else if fs::rename(src, dst).is_err() {
        // Cross-device move: copy then delete.
        let skipped = copy_recursive(src, dst).map_err(|e| format!("déplacement : {e}"))?;
        // Deleting the source would lose the links the copy left out.
        if skipped > 0 {
            return Err(format!("déplacement : {skipped} lien(s) symbolique(s) non copié(s), la source est conservée"));
        }
        remove_any(src).map_err(|e| format!("nettoyage source : {e}"))?;
    }
    Ok(())
}

fn remove_any(path: &Path) -> std::io::Result<()> {
    if path.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Copies `src` without following symlinks: a link could pull outside data
/// into the workspace. Returns the number of links left out.
fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<usize> {
    let meta = fs::symlink_metadata(src)?;
    if meta.file_type().is_symlink() {
        return Ok(1);
    }
    if !meta.is_dir() {
        return fs::copy(src, dst).map(|_| 0);
    }
    fs::create_dir_all(dst)?;
    let mut skipped = 0;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        skipped += copy_recursive(&entry.path(), &dst.join(entry.file_name()))?;
    }
    Ok(skipped)
}

pub fn make_dir(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "path")?;
    let recursive = bool_or(args, "recursive", true);
    let resolved = ctx.guard.resolve(&raw)?;
    let path = &resolved.path;
    if path.exists() {
        if path.is_dir() {
            return Ok(json!({"path": display_path(ctx, path), "already_exists": true}));
        }
        return Err("un fichier porte déjà ce nom".into());
    }
    ctx.backup(&[path], "création de dossier");
    if recursive {
        fs::create_dir_all(path).map_err(|e| format!("création : {e}"))?;
    } else {
        fs::create_dir(path).map_err(|e| format!("création : {e}"))?;
    }
    Ok(json!({"path": display_path(ctx, path), "created": true}))
}

pub fn find_files(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let pattern = str_arg(args, "pattern")?;
    let base_raw = str_or(args, "path", ".");
    let max = u64_or(args, "max_results", 100).clamp(1, 500) as usize;
    let kind_filter = str_or(args, "kind", "any").to_ascii_lowercase();
    if !matches!(kind_filter.as_str(), "any" | "file" | "dir") {
        return Err("kind doit être any, file ou dir".into());
    }
    if Path::new(&pattern).is_absolute() || pattern.split(['/', '\\']).any(|p| p == "..") {
        return Err("le motif doit rester relatif à l'espace de travail".into());
    }
    let base = ctx.guard.resolve(&base_raw)?;
    if !base.path.is_dir() {
        return Err("le chemin de départ n'est pas un dossier".into());
    }
    let glob_pattern = glob::Pattern::new(&pattern.replace('\\', "/"))
        .map_err(|e| format!("motif glob invalide : {e}"))?;
    // As glob::glob did: `*` stays within one folder, case and dot files as is.
    let options = glob::MatchOptions {
        require_literal_separator: true,
        ..glob::MatchOptions::new()
    };

    let mut matches = Vec::new();
    // walkdir does not follow symlinked folders (a link to `.` never ends) and skips IGNORED_DIRS.
    // Without `**`, nothing deeper than the pattern can match.
    let depth = if pattern.contains("**") {
        usize::MAX
    } else {
        pattern.split(['/', '\\']).count()
    };
    let errors = walk_entries(&base.path, depth, |entry| {
        let relative = entry
            .path()
            .strip_prefix(&base.path)
            .unwrap_or(entry.path());
        if glob_pattern.matches_with(&relative.to_string_lossy().replace('\\', "/"), options) {
            matches.extend(found_entry(ctx, entry.path(), &kind_filter));
        }
        matches.len() < max
    });

    Ok(json!({
        "pattern": pattern,
        "matches": matches,
        "count": matches.len(),
        "truncated": matches.len() >= max,
        "errors": errors
    }))
}

/// One find_files match, unless it leaves the workspace or is not of `kind_filter`.
fn found_entry(ctx: &ToolContext, path: &Path, kind_filter: &str) -> Option<Value> {
    let resolved = ctx.guard.resolve(&path.to_string_lossy()).ok()?;
    let meta = fs::symlink_metadata(&resolved.path).ok()?;
    if kind_filter == "file" && !meta.is_file() {
        return None;
    }
    if kind_filter == "dir" && !meta.is_dir() {
        return None;
    }
    Some(json!({
        "path": display_path(ctx, &resolved.path),
        "parent": resolved.path.parent().map(|p| display_path(ctx, p)),
        "name": resolved.path.file_name().map(|s| s.to_string_lossy().to_string()),
        "kind": kind_of(&meta),
        "size": meta.len(),
        "modified_ms": modified_ms(&meta)
    }))
}

const IGNORED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    ".cache",
    ".idea",
    ".vscode",
];

/// The query as a regex, or taken literally when it is not a valid one
/// (the bool says so).
fn query_regex(query: &str, case_sensitive: bool) -> Result<(regex::Regex, bool), String> {
    match regex::RegexBuilder::new(query)
        .case_insensitive(!case_sensitive)
        .build()
    {
        Ok(re) => Ok((re, false)),
        Err(_) => {
            let escaped = regex::escape(query);
            let re = regex::RegexBuilder::new(&escaped)
                .case_insensitive(!case_sensitive)
                .build()
                .map_err(|e| format!("expression invalide : {e}"))?;
            Ok((re, true))
        }
    }
}

/// The first `limit` lines of `bytes` that match, as (line number, text cut
/// to 400 characters).
fn matching_lines(bytes: &[u8], regex: &regex::Regex, limit: usize) -> Vec<(usize, String)> {
    // Lossy: one line in another encoding must not hide the next matches.
    String::from_utf8_lossy(bytes)
        .lines()
        .enumerate()
        .filter(|(_, line)| regex.is_match(line))
        .take(limit)
        .map(|(idx, line)| (idx + 1, super::truncate_chars(line.trim_end(), 400).0))
        .collect()
}

/// Calls `visit` on every file under `dir`, skipping IGNORED_DIRS, until it
/// returns false.
fn walk_files(dir: &Path, mut visit: impl FnMut(&Path) -> bool) {
    walk_entries(dir, usize::MAX, |entry| {
        !entry.file_type().is_file()
            || crate::security::is_own_key(entry.path())
            || visit(entry.path())
    });
}

/// Calls `visit` on every entry under `dir` (not `dir` itself), skipping
/// IGNORED_DIRS, until it returns false. Returns the unreadable entries.
pub(crate) fn walk_entries(
    dir: &Path,
    max_depth: usize,
    mut visit: impl FnMut(&walkdir::DirEntry) -> bool,
) -> usize {
    let walker = walkdir::WalkDir::new(dir)
        .follow_links(false)
        .max_depth(max_depth)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().is_dir() {
                let name = e.file_name().to_string_lossy();
                !IGNORED_DIRS.contains(&name.as_ref())
            } else {
                true
            }
        });
    let mut errors = 0;
    for entry in walker {
        match entry {
            Ok(entry) if entry.depth() == 0 => {}
            Ok(entry) => {
                if !visit(&entry) {
                    break;
                }
            }
            Err(_) => errors += 1,
        }
    }
    errors
}

/// The files under `root` in at most about `cap` characters, one line per folder,
/// the closest folders first: « src/ : lib.rs, main.rs, ui/ ». A folder left out
/// (ignored, too full, no room) is named on the last line. None when it can't be read.
pub(crate) fn outline(root: &Path, cap: usize) -> Option<String> {
    const FOLDERS: usize = 40;
    const NAMES: usize = 200;
    // Names in order, folders with a final `/`, and whether there are more.
    let names = |dir: &Path| -> Option<(Vec<String>, bool)> {
        let mut found: Vec<String> = Vec::new();
        for entry in fs::read_dir(dir).ok()?.flatten() {
            let name: String = entry
                .file_name()
                .to_string_lossy()
                .chars()
                .filter(|c| !c.is_control())
                .collect();
            if name.starts_with('.') {
                continue;
            }
            if found.len() == NAMES {
                return Some((found, true));
            }
            let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            found.push(if folder { name + "/" } else { name });
        }
        found.sort();
        Some((found, false))
    };
    let (first, more) = names(root)?;
    if first.is_empty() {
        return Some("(aucun)".into());
    }
    let (mut top, cut) = super::truncate_chars(&first.join(", "), cap);
    if cut || more {
        // Not even the first folder fits: the agent has list_dir for the rest.
        return Some(if cut { top } else { top + ", … [tronqué]" });
    }
    let mut room = cap.saturating_sub(top.chars().count());
    let mut lines = Vec::new();
    let mut hidden = Vec::new();
    let mut opened = 0;
    let mut waiting: std::collections::VecDeque<String> = first
        .into_iter()
        .filter(|name| name.ends_with('/'))
        .collect();
    while let Some(folder) = waiting.pop_front() {
        let own = folder
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        let inside = if IGNORED_DIRS.contains(&own) || opened == FOLDERS {
            None
        } else {
            names(&root.join(&folder))
        };
        opened += 1;
        let line = inside.as_ref().filter(|(_, more)| !more).map(|(names, _)| {
            format!(
                "{folder} : {}",
                if names.is_empty() {
                    "(vide)".into()
                } else {
                    names.join(", ")
                }
            )
        });
        match line.filter(|line| line.chars().count() < room) {
            Some(line) => {
                room -= line.chars().count() + 1;
                lines.push(line);
                waiting.extend(
                    inside
                        .into_iter()
                        .flat_map(|(names, _)| names)
                        .filter(|name| name.ends_with('/'))
                        .map(|name| folder.clone() + &name),
                );
            }
            None => hidden.push(folder),
        }
    }
    for line in &lines {
        top.push('\n');
        top.push_str(line);
    }
    // Shown where the folder is named, so that nothing looks empty by mistake.
    if !hidden.is_empty() {
        top.push_str(&format!(
            "\nContenu non montré : {}",
            super::truncate_chars(&hidden.join(", "), cap / 4).0
        ));
    }
    Some(top)
}

/// What a glob filter is matched against: the path under `base` when the
/// filter names folders, else the file name.
pub(super) fn glob_target(filter: &str, base: &Path, path: &Path) -> String {
    if filter.contains('/') || filter.contains('\\') {
        let relative = path.strip_prefix(base).unwrap_or(path);
        relative.to_string_lossy().replace('\\', "/")
    } else {
        path.file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    }
}

/// A regular file of 2 Mo at most.
fn is_small_file(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() <= 2 * 1024 * 1024)
}

pub fn search_text(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let query = str_arg(args, "query")?;
    if query.trim().is_empty() {
        return Err("requête vide".into());
    }
    let path_raw = str_or(args, "path", ".");
    let glob_filter = str_or(args, "glob", "*");
    let case_sensitive = bool_or(args, "case_sensitive", false);
    let max = u64_or(args, "max_results", 100).clamp(1, 200) as usize;
    let base = ctx.guard.resolve(&path_raw)?;

    let (regex, literal_fallback) = query_regex(&query, case_sensitive)?;
    let glob_pattern =
        glob::Pattern::new(&glob_filter).map_err(|e| format!("filtre glob invalide : {e}"))?;

    let mut matches = Vec::new();
    let mut scanned = 0usize;
    let mut skipped_binary = 0usize;
    let mut truncated = false;

    let mut visit = |path: &Path| -> bool {
        if matches.len() >= max {
            truncated = true;
            return false;
        }
        if !glob_pattern.matches(&glob_target(&glob_filter, &base.path, path))
            || !is_small_file(path)
        {
            return true;
        }
        scanned += 1;
        // Files here are 2 Mo at most.
        let Ok(bytes) = fs::read(path) else {
            return true;
        };
        if bytes.iter().take(4096).any(|b| *b == 0) {
            skipped_binary += 1;
            return true;
        }
        for (line, text) in matching_lines(&bytes, &regex, max - matches.len()) {
            matches.push(json!({
                "path": display_path(ctx, path),
                "line": line,
                "text": text
            }));
        }
        if matches.len() >= max {
            truncated = true;
            return false;
        }
        true
    };

    if base.path.is_file() {
        visit(&base.path);
    } else if base.path.is_dir() {
        walk_files(&base.path, visit);
    } else {
        return Err("chemin introuvable".into());
    }

    Ok(json!({
        "query": query,
        "literal_fallback": literal_fallback,
        "matches": matches,
        "count": matches.len(),
        "scanned_files": scanned,
        "skipped_binary": skipped_binary,
        "truncated": truncated
    }))
}

#[cfg(test)]
mod tests;
