//! `code_navigation`: definition, uses and rename of a symbol. A language
//! server answers when there is one; without it, a text search does, except
//! for a rename, which must be exact.

use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{str_arg, ToolContext};

const MAX_PLACES: usize = 100;
/// A large project is indexed before its first answer.
const LOADING: Duration = Duration::from_secs(90);

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let action = str_arg(args, "action")?;
    if !matches!(action.as_str(), "definition" | "references" | "rename") {
        return Err(format!(
            "action inconnue : {action} (definition, references, rename)"
        ));
    }
    let symbol = str_arg(args, "symbol")?.trim().to_string();
    let path = ctx.guard.resolve(&str_arg(args, "path")?)?.path;
    let text = std::fs::read_to_string(&path).map_err(|e| {
        format!(
            "lecture de « {} » impossible : {e}",
            ctx.guard.pretty(&path)
        )
    })?;
    let line = args["line"].as_u64().map(|line| line as usize);
    let (line, column) = position(&text, &symbol, line)?;

    let server = match crate::lsp::server_for(ctx, &path).await {
        Ok(server) => server,
        Err(error) if action == "rename" => {
            return Err(format!("{error} Sans lui, le renommage n'est pas sûr : cherche les usages avec references, puis modifie-les avec edit_file."))
        }
        Err(error) => {
            let mut found = by_text(ctx, &action, &symbol).await?;
            found["note"] = json!(format!("Recherche dans le texte, à vérifier : {error}"));
            return Ok(found);
        }
    };
    let (uri, _) = server.sync(&path).await?;
    let loaded = server.settle(LOADING).await;
    let mut params =
        json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": column}});
    let method = match action.as_str() {
        "definition" => "textDocument/definition",
        "references" => {
            params["context"] = json!({"includeDeclaration": true});
            "textDocument/references"
        }
        _ => {
            let new_name = str_arg(args, "new_name")?.trim().to_string();
            if new_name.is_empty() || new_name == symbol {
                return Err("new_name doit être un nouveau nom".into());
            }
            params["newName"] = json!(new_name);
            "textDocument/rename"
        }
    };
    let answer = server
        .request(method, params, Duration::from_secs(60))
        .await?;
    let mut value = if action == "rename" {
        let files = rename(ctx, &answer)?;
        json!({"action": action, "symbol": symbol, "files": files, "undo_available": true})
    } else {
        let places = places(ctx, &answer);
        json!({"action": action, "symbol": symbol, "count": places.len(), "matches": places[..places.len().min(MAX_PLACES)]})
    };
    value["server"] = json!(server.name);
    if !loaded {
        value["note"] = json!(
            "Le serveur de langage analyse encore le projet : la réponse peut être incomplète."
        );
    }
    Ok(value)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// Byte offsets of `symbol` as a whole word in a line.
fn words<'a>(line: &'a str, symbol: &'a str) -> impl Iterator<Item = usize> + 'a {
    line.match_indices(symbol)
        .map(|(at, _)| at)
        .filter(move |at| {
            !line[..*at].chars().next_back().is_some_and(is_word)
                && !line[at + symbol.len()..]
                    .chars()
                    .next()
                    .is_some_and(is_word)
        })
}

/// Where the symbol is, as language servers count: from 0, columns in UTF-16.
fn position(text: &str, symbol: &str, line: Option<usize>) -> Result<(usize, usize), String> {
    if symbol.is_empty() {
        return Err("symbol est vide".into());
    }
    let column = |line: &str| {
        words(line, symbol)
            .next()
            .map(|at| line[..at].encode_utf16().count())
    };
    let mut lines = text.lines().enumerate();
    let found = match line {
        Some(wanted) => lines
            .nth(wanted.saturating_sub(1))
            .and_then(|(index, line)| Some((index, column(line)?))),
        None => lines.find_map(|(index, line)| Some((index, column(line)?))),
    };
    found.ok_or_else(|| match line {
        Some(line) => format!("« {symbol} » n'est pas à la ligne {line} : relis le fichier"),
        None => format!("« {symbol} » n'est pas dans ce fichier"),
    })
}

/// Location, Location[] or LocationLink[], as path, line and text of the line.
fn places(ctx: &ToolContext, answer: &Value) -> Vec<Value> {
    let list = match answer {
        Value::Array(list) => list.clone(),
        Value::Null => Vec::new(),
        one => vec![one.clone()],
    };
    let mut texts: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    list.iter()
        .filter_map(|place| {
            let uri = place["uri"].as_str().or(place["targetUri"].as_str())?;
            let range = if place["range"].is_object() {
                &place["range"]
            } else {
                &place["targetSelectionRange"]
            };
            let line = range["start"]["line"].as_u64()? as usize;
            let path = url::Url::parse(uri).ok()?.to_file_path().ok()?;
            let mut found = json!({"path": ctx.guard.pretty(&path), "line": line + 1});
            if ctx.guard.resolve(&path.to_string_lossy()).is_ok() {
                let lines = texts.entry(path.clone()).or_insert_with(|| {
                    std::fs::read_to_string(&path)
                        .unwrap_or_default()
                        .lines()
                        .map(str::to_string)
                        .collect()
                });
                if let Some(text) = lines.get(line) {
                    found["text"] = json!(super::truncate_chars(text.trim(), 200).0);
                }
            }
            Some(found)
        })
        .collect()
}

/// Applies the edits of a rename: all the files, or none.
fn rename(ctx: &ToolContext, edit: &Value) -> Result<Vec<String>, String> {
    let mut edits: BTreeMap<PathBuf, Vec<Value>> = BTreeMap::new();
    let mut add = |uri: &Value, list: &Value| -> Result<(), String> {
        let path = url::Url::parse(uri.as_str().unwrap_or_default())
            .ok()
            .and_then(|url| url.to_file_path().ok())
            .ok_or("fichier inattendu dans la réponse du serveur")?;
        let resolved = ctx.guard.resolve(&path.to_string_lossy())?;
        edits
            .entry(resolved.path)
            .or_default()
            .extend(list.as_array().into_iter().flatten().cloned());
        Ok(())
    };
    match edit["documentChanges"].as_array() {
        Some(changes) => {
            for change in changes {
                if change.get("kind").is_some() {
                    return Err("ce renommage déplace des fichiers : fais-le avec move_path".into());
                }
                add(&change["textDocument"]["uri"], &change["edits"])?;
            }
        }
        None => {
            for (uri, list) in edit["changes"].as_object().into_iter().flatten() {
                add(&json!(uri), list)?;
            }
        }
    }
    let mut writes = Vec::new();
    for (path, list) in &edits {
        let before = std::fs::read_to_string(path)
            .map_err(|e| format!("lecture de « {} » : {e}", ctx.guard.pretty(path)))?;
        let after = apply(&before, list)?;
        if after != before {
            writes.push((path, before, after));
        }
    }
    if writes.is_empty() {
        return Err("rien à renommer ici".into());
    }
    let paths: Vec<&Path> = writes.iter().map(|(path, _, _)| path.as_path()).collect();
    ctx.backup(&paths, "renommage");
    for (index, (path, _, after)) in writes.iter().enumerate() {
        if let Err(error) = super::files::write_atomic(path, after.as_bytes()) {
            for (path, before, _) in &writes[..index] {
                let _ = super::files::write_atomic(path, before.as_bytes());
            }
            return Err(format!(
                "« {} » : {error}. Aucun fichier n'a changé.",
                ctx.guard.pretty(path)
            ));
        }
    }
    Ok(writes
        .iter()
        .map(|(path, _, _)| ctx.guard.pretty(path))
        .collect())
}

/// Applies LSP text edits, whose ranges all refer to the original text.
fn apply(text: &str, edits: &[Value]) -> Result<String, String> {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(at, _)| at + 1))
        .collect();
    let offset = |position: &Value| -> Option<usize> {
        let start = *starts.get(position["line"].as_u64()? as usize)?;
        let mut units = position["character"].as_u64()? as usize;
        let mut at = start;
        for c in text[start..].chars() {
            if units == 0 || c == '\n' {
                break;
            }
            units = units.saturating_sub(c.len_utf16());
            at += c.len_utf8();
        }
        Some(at)
    };
    let mut ranges = Vec::new();
    for edit in edits {
        let (start, end) = (
            offset(&edit["range"]["start"]),
            offset(&edit["range"]["end"]),
        );
        let (Some(start), Some(end), Some(new)) = (start, end, edit["newText"].as_str()) else {
            return Err("réponse du serveur illisible".into());
        };
        ranges.push((start, end, new));
    }
    ranges.sort();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (start, end, new) in ranges {
        if start < at || end < start {
            return Err("le serveur propose des modifications qui se chevauchent".into());
        }
        out.push_str(&text[at..start]);
        out.push_str(new);
        at = end;
    }
    out.push_str(&text[at..]);
    Ok(out)
}

/// Definition and uses found in the text of the workspace's source files.
async fn by_text(ctx: &ToolContext, action: &str, symbol: &str) -> Result<Value, String> {
    let (ctx, symbol, definition) = (ctx.clone(), symbol.to_string(), action == "definition");
    let action = action.to_string();
    let search = move || {
        let mut found = Vec::new();
        let mut truncated = false;
        super::project::each_source(&ctx.workspace, |path, text| {
            let extension = path
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            // Prose names symbols too: only source files count.
            if matches!(
                extension.as_str(),
                "md" | "txt" | "json" | "csv" | "xml" | "svg"
            ) || !text.contains(&symbol)
            {
                return true;
            }
            let declared: Vec<String> = if definition {
                super::outline::outline_text(text, &extension)
                    .map(|(lines, _)| lines)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            for (index, line) in text.lines().enumerate() {
                let kept = words(line, &symbol).next().is_some()
                    && (!definition
                        || declared.iter().any(|entry| {
                            entry
                                .strip_prefix(&format!("{}: ", index + 1))
                                .is_some_and(|entry| declares(entry, &symbol))
                        }));
                if kept {
                    if found.len() == MAX_PLACES {
                        truncated = true;
                        return false;
                    }
                    found.push(json!({"path": ctx.guard.pretty(path), "line": index + 1, "text": super::truncate_chars(line.trim(), 200).0}));
                }
            }
            true
        });
        json!({"action": action, "symbol": symbol, "count": found.len(), "matches": found, "truncated": truncated})
    };
    tokio::task::spawn_blocking(search)
        .await
        .map_err(|e| format!("recherche interrompue : {e}"))
}

/// Whether a declaration line declares `symbol` rather than using it: the
/// name comes before its parameters, its type or its value.
fn declares(line: &str, symbol: &str) -> bool {
    // `impl Trait for Type` and Go's `func (r *T) Name(` name others first.
    let line = line.trim_start();
    if line.starts_with("impl") {
        return false;
    }
    let head_from = if line.starts_with("func (") {
        line.find(')').map_or(0, |at| at + 1)
    } else {
        0
    };
    let head = &line[head_from..];
    let end = head.find(['(', '=', ':', '{', '<']).unwrap_or(head.len());
    words(&head[..end], symbol).next().is_some()
}

/// What `after_edit` tells the model, at most.
const MAX_PROBLEMS: usize = 10;

/// The files a call just changed, as they are now.
pub fn changed_files(ctx: &ToolContext, name: &str, args: &Value, result: &Value) -> Vec<PathBuf> {
    let files: Vec<&str> = match (name, result["files"].as_array()) {
        ("edit_file" | "write_file", _) => args["path"].as_str().into_iter().collect(),
        (_, Some(files)) => files.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let paths = files
        .into_iter()
        .filter_map(|file| ctx.guard.resolve(file).ok());
    paths
        .map(|resolved| resolved.path)
        .filter(|path| path.is_file())
        .collect()
}

/// Errors left in the files a call just changed. A language server that is not
/// running is started only when `start` is set: it runs code of the project.
pub async fn after_edit(ctx: &ToolContext, files: &[PathBuf], start: bool) -> Vec<Value> {
    let mut problems = Vec::new();
    for path in files.iter().take(5) {
        for (line, message) in file_errors(ctx, path, start).await {
            if problems.len() == MAX_PROBLEMS {
                return problems;
            }
            problems.push(json!({"path": ctx.guard.pretty(path), "line": line, "message": super::truncate_chars(&message, 300).0}));
        }
    }
    problems
}

async fn file_errors(ctx: &ToolContext, path: &Path, start: bool) -> Vec<(u64, String)> {
    if crate::lsp::is_running(ctx, path) || (start && crate::lsp::is_installed(path)) {
        // Short: the model waits for this after each change. A server that is
        // still loading will answer for the next one.
        let check = async {
            crate::lsp::server_for(ctx, path)
                .await?
                .check(path, Duration::from_secs(8))
                .await
        };
        if let Ok(found) = check.await {
            return found
                .into_iter()
                .filter(|item| item.severity == "error")
                .map(|item| (item.line, item.message))
                .collect();
        }
    }
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    match path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase()
        .as_str()
    {
        // These allow comments, which JSON does not.
        "json"
            if !name.starts_with("tsconfig")
                && !name.starts_with("jsconfig")
                && !path.components().any(|part| part.as_os_str() == ".vscode") =>
        {
            let Ok(text) = std::fs::read_to_string(path) else {
                return Vec::new();
            };
            match serde_json::from_str::<serde::de::IgnoredAny>(text.trim_start_matches('\u{feff}'))
            {
                Err(error) if !text.trim().is_empty() => {
                    vec![(error.line() as u64, format!("JSON invalide : {error}"))]
                }
                _ => Vec::new(),
            }
        }
        "py" => {
            // Parsed, never run.
            const PARSE: &str = "import ast, json, sys\nrequest = json.loads(sys.stdin.read())\ntry:\n    ast.parse(open(request['path'], 'rb').read())\n    print('{}')\nexcept SyntaxError as error:\n    print(json.dumps({'line': error.lineno or 1, 'message': error.msg}))\n";
            let request = json!({"path": path.to_string_lossy()});
            match super::python::own_script(ctx, PARSE, &request, Duration::from_secs(10)).await {
                Ok(found) if found["message"].is_string() => {
                    vec![(
                        found["line"].as_u64().unwrap_or(1),
                        format!(
                            "syntaxe Python : {}",
                            found["message"].as_str().unwrap_or_default()
                        ),
                    )]
                }
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context(dir: &Path) -> ToolContext {
        crate::tools::test_context(&crate::security::canonicalize(dir).unwrap())
    }

    #[test]
    fn finds_the_symbol_as_a_whole_word() {
        let text = "let total_ht = 1;\nlet é = total + 1;\n";
        assert_eq!(position(text, "total", None).unwrap(), (1, 8));
        assert_eq!(position(text, "total", Some(2)).unwrap(), (1, 8));
        assert!(position(text, "total", Some(1)).is_err());
        assert!(position(text, "", None).is_err());
        assert!(position(text, "total", Some(99)).is_err());
    }

    #[test]
    fn edits_apply_to_the_original_text() {
        let edit = |line: u64, from: u64, to: u64, new: &str| json!({"range": {"start": {"line": line, "character": from}, "end": {"line": line, "character": to}}, "newText": new});
        // Out of order, after an emoji (two UTF-16 units), with CRLF endings.
        let text = "a = '😀' + a\r\nprint(a)\r\n";
        let edits = [
            edit(1, 6, 7, "nom"),
            edit(0, 0, 1, "nom"),
            edit(0, 11, 12, "nom"),
        ];
        assert_eq!(
            apply(text, &edits).unwrap(),
            "nom = '😀' + nom\r\nprint(nom)\r\n"
        );
        assert!(apply(text, &[edit(0, 0, 3, "x"), edit(0, 1, 2, "y")]).is_err());
        assert!(apply(text, &[edit(40, 0, 1, "x")]).is_err());
    }

    #[test]
    fn a_rename_stays_in_the_workspace_in_restricted_mode() {
        let dir = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        let ctx = context(dir.path());
        let edit = json!([{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "newText": "b"}]);
        let uri = |path: PathBuf| {
            std::fs::write(&path, "a = 1\n").unwrap();
            url::Url::from_file_path(path).unwrap().to_string()
        };
        let inside = uri(ctx.workspace.join("x.py"));
        let outside = uri(crate::security::canonicalize(elsewhere.path())
            .unwrap()
            .join("y.py"));
        let both = json!({"changes": {inside.clone(): edit, outside: edit}});
        assert!(rename(&ctx, &both).is_err());
        let read = || std::fs::read_to_string(ctx.workspace.join("x.py")).unwrap();
        assert_eq!(read(), "a = 1\n");
        let one = json!({"documentChanges": [{"textDocument": {"uri": inside}, "edits": edit}]});
        assert_eq!(rename(&ctx, &one).unwrap(), ["x.py"]);
        assert_eq!(read(), "b = 1\n");
        crate::backup::undo_last(&ctx.data_dir).unwrap();
        assert_eq!(read(), "a = 1\n");
    }

    /// Without a language server, the text answers and says so.
    #[tokio::test]
    async fn falls_back_to_the_text() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = context(dir.path());
        std::fs::write(
            dir.path().join("a.rs"),
            "fn total(x: u8) {}\nfn main() { total(1); }\nfn subtotal() {}\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("b.rs"),
            "struct S;\nimpl S { fn go(total: u8) {} }\n",
        )
        .unwrap();
        let lines = |found: &Value| -> Vec<(String, u64)> {
            found["matches"]
                .as_array()
                .unwrap()
                .iter()
                .map(|m| {
                    (
                        m["path"].as_str().unwrap().into(),
                        m["line"].as_u64().unwrap(),
                    )
                })
                .collect()
        };
        let definition = by_text(&ctx, "definition", "total").await.unwrap();
        assert_eq!(
            lines(&definition),
            [("a.rs".to_string(), 1)],
            "{definition}"
        );
        let uses = by_text(&ctx, "references", "total").await.unwrap();
        assert_eq!(uses["count"], 3, "{uses}");
    }

    #[tokio::test]
    async fn a_change_that_breaks_a_file_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = context(dir.path());
        let check = |file: &str, text: &str| {
            std::fs::write(ctx.workspace.join(file), text).unwrap();
            let (ctx, args) = (ctx.clone(), json!({"path": file}));
            async move {
                after_edit(
                    &ctx,
                    &changed_files(&ctx, "edit_file", &args, &json!({})),
                    false,
                )
                .await
            }
        };
        let broken = check("a.json", "{\n  \"a\": 1,\n}").await;
        assert_eq!(broken[0]["line"], 3, "{broken:?}");
        assert!(check("a.json", "{\"a\": 1}").await.is_empty());
        assert!(check("tsconfig.json", "{ // commentaire\n}")
            .await
            .is_empty());
        assert_eq!(check("a.py", "x = 1\ndef f(:\n").await[0]["line"], 2);
        assert!(check("a.py", "import absent\n").await.is_empty());
        assert!(check("a.txt", "{").await.is_empty());
    }

    /// Real servers, when installed.
    #[tokio::test]
    async fn a_real_server_renames_across_files() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = context(dir.path());
        std::fs::write(
            ctx.workspace.join("a.ts"),
            "export function total() { return 'total'; }\n",
        )
        .unwrap();
        std::fs::write(
            ctx.workspace.join("b.ts"),
            "import { total } from './a';\ntotal();\n",
        )
        .unwrap();
        std::fs::write(ctx.workspace.join("tsconfig.json"), "{}").unwrap();
        if !crate::lsp::is_installed(&ctx.workspace.join("a.ts")) {
            return;
        }
        let call = |args: Value| {
            let ctx = ctx.clone();
            async move { run(&ctx, &args).await.unwrap() }
        };
        let found =
            call(json!({"action": "definition", "path": "b.ts", "line": 2, "symbol": "total"}))
                .await;
        assert_eq!(
            (&found["matches"][0]["path"], &found["matches"][0]["line"]),
            (&json!("a.ts"), &json!(1)),
            "{found}"
        );
        let uses = call(json!({"action": "references", "path": "a.ts", "symbol": "total"})).await;
        assert_eq!(uses["count"], 3, "{uses}");
        call(json!({"action": "rename", "path": "a.ts", "symbol": "total", "new_name": "somme"}))
            .await;
        let read = |file: &str| std::fs::read_to_string(ctx.workspace.join(file)).unwrap();
        assert_eq!(
            read("a.ts"),
            "export function somme() { return 'total'; }\n"
        );
        assert_eq!(read("b.ts"), "import { somme } from './a';\nsomme();\n");
        // The running server now checks each change by itself.
        std::fs::write(ctx.workspace.join("b.ts"), "import { total } from './a';\n").unwrap();
        let problems = after_edit(
            &ctx,
            &changed_files(&ctx, "edit_file", &json!({"path": "b.ts"}), &json!({})),
            false,
        )
        .await;
        assert!(
            problems[0]["message"].as_str().unwrap().contains("total"),
            "{problems:?}"
        );
    }
}
