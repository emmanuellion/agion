use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

use super::{str_arg, str_or, u64_or, ToolContext};

const MAX_FILES: usize = 2_000;
const MAX_FILE_BYTES: u64 = 256 * 1024;
const MAX_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
const CHUNK_CHARS: usize = 1_200;
const CHUNK_OVERLAP: usize = 200;
const TOP_K: usize = 8;

#[derive(Debug)]
struct Chunk {
    path: String,
    start_line: usize,
    text: String,
    terms: HashMap<String, u32>,
    length: usize,
}

fn ignored_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | "node_modules" | "target" | "dist" | "release" | "vendor" | "__pycache__"
    )
}

fn ignored_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.starts_with(".env")
        || lower.contains("secret")
        || lower.contains("credential")
        || lower == "id_rsa"
        || lower == "id_ed25519"
}

fn text_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default(),
        "md" | "txt"
            | "rs"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "py"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "html"
            | "css"
            | "sh"
            | "sql"
            | "csv"
            | "xml"
            | "svg"
            | "mjs"
            | "cjs"
            | "vue"
            | "svelte"
            | "go"
            | "java"
            | "kt"
            | "cs"
            | "swift"
            | "php"
            | "dart"
            | "rb"
            | "lua"
            | "c"
            | "h"
            | "cpp"
            | "cc"
            | "hpp"
    )
}

/// Words of a text. An identifier also yields its parts, so "calculate
/// total" finds calculate_total and calculateTotal.
fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '_') {
        let mut parts: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut previous_lower = false;
        for c in word.chars() {
            if (c == '_' || (c.is_uppercase() && previous_lower)) && !current.is_empty() {
                parts.push(std::mem::take(&mut current));
            }
            if c != '_' {
                current.extend(c.to_lowercase());
            }
            previous_lower = c.is_lowercase() || c.is_ascii_digit();
        }
        if !current.is_empty() {
            parts.push(current);
        }
        let whole = word.to_lowercase();
        if parts.len() > 1 {
            out.extend(parts);
        }
        out.push(whole);
    }
    out.retain(|term| term.len() >= 2 && term.len() <= 64);
    out
}

fn add_chunk(chunks: &mut Vec<Chunk>, path: &Path, start_line: usize, text: String) {
    let terms = tokenize(&text);
    if terms.is_empty() {
        return;
    }
    let mut frequencies = HashMap::new();
    for term in &terms {
        *frequencies.entry(term.clone()).or_insert(0) += 1;
    }
    chunks.push(Chunk {
        path: path.to_string_lossy().to_string(),
        start_line,
        text,
        terms: frequencies,
        length: terms.len(),
    });
}

/// Calls `visit` with each source or text file of `root`, dependencies and
/// secrets left out, until it returns false.
pub(super) fn each_source(root: &Path, mut visit: impl FnMut(&Path, &str) -> bool) {
    let mut files = 0usize;
    let mut total = 0u64;
    for entry in walkdir::WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.file_type().is_dir() {
                !ignored_dir(&entry.file_name().to_string_lossy())
            } else {
                true
            }
        })
        .flatten()
    {
        if files >= MAX_FILES || total >= MAX_TOTAL_BYTES {
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if ignored_file(&path.file_name().unwrap_or_default().to_string_lossy())
            || !text_extension(path)
        {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.len() > MAX_FILE_BYTES {
            continue;
        }
        let Ok(content) = std::fs::read_to_string(path) else {
            continue;
        };
        if content.contains('\0') {
            continue;
        }
        files += 1;
        total += metadata.len();
        if !visit(path, &content) {
            break;
        }
    }
}

fn build_index(root: &Path) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    each_source(root, |path, content| {
        let lines: Vec<&str> = content.lines().collect();
        let mut text = String::new();
        let mut start_line = 1usize;
        for (index, line) in lines.iter().enumerate() {
            if text.len() + line.len() + 1 > CHUNK_CHARS && !text.is_empty() {
                add_chunk(&mut chunks, path, start_line, text.clone());
                let keep: String = text
                    .chars()
                    .rev()
                    .take(CHUNK_OVERLAP)
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                text = keep;
                start_line = index + 1;
            }
            text.push_str(line);
            text.push('\n');
        }
        if !text.trim().is_empty() {
            add_chunk(&mut chunks, path, start_line, text);
        }
        true
    });
    chunks
}

fn score(query: &[String], chunks: &[Chunk]) -> Vec<(usize, f64)> {
    if chunks.is_empty() {
        return Vec::new();
    }
    let avg = chunks.iter().map(|chunk| chunk.length as f64).sum::<f64>() / chunks.len() as f64;
    let mut document_frequency: HashMap<&str, usize> = HashMap::new();
    for chunk in chunks {
        for term in query {
            if chunk.terms.contains_key(term) {
                *document_frequency.entry(term.as_str()).or_insert(0) += 1;
            }
        }
    }
    let mut results = Vec::new();
    for (index, chunk) in chunks.iter().enumerate() {
        let mut value = 0.0;
        for term in query {
            let Some(frequency) = chunk.terms.get(term) else {
                continue;
            };
            let df = *document_frequency.get(term.as_str()).unwrap_or(&0) as f64;
            let idf = ((chunks.len() as f64 - df + 0.5) / (df + 0.5) + 1.0).ln();
            let tf = *frequency as f64;
            let denominator = tf + 1.2 * (1.0 - 0.75 + 0.75 * chunk.length as f64 / avg.max(1.0));
            value += idf * (tf * 2.2) / denominator.max(0.001);
        }
        if value > 0.0 {
            results.push((index, value));
        }
    }
    results.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    results
}

/// Indexes of the texts that share words with `query`, the closest first.
pub(crate) fn rank(query: &str, texts: &[String]) -> Vec<usize> {
    let mut terms = tokenize(query);
    // "de", "la": in every text, unless there is nothing else to look for.
    if terms.iter().any(|term| term.chars().count() > 3) {
        terms.retain(|term| term.chars().count() > 3);
    }
    let mut chunks = Vec::new();
    for (index, text) in texts.iter().enumerate() {
        // start_line carries the index: a text without words gives no chunk.
        add_chunk(&mut chunks, Path::new(""), index, text.clone());
    }
    score(&terms, &chunks)
        .into_iter()
        .map(|(chunk, _)| chunks[chunk].start_line)
        .collect()
}

/// `search_text`: exact text or regex by default, ranking by meaning with
/// by_meaning (the former project_search tool).
pub async fn search_text(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if args["by_meaning"].as_bool() == Some(true) {
        let mut args = args.clone();
        if args.get("limit").is_none() {
            if let Some(max) = args.get("max_results").and_then(Value::as_u64) {
                args["limit"] = json!(max.min(20));
            }
        }
        return search(ctx, &args).await;
    }
    let (ctx, args) = (ctx.clone(), args.clone());
    tokio::task::spawn_blocking(move || super::files::search_text(&ctx, &args))
        .await
        .unwrap_or_else(|e| Err(format!("tâche interrompue : {e}")))
}

pub async fn search(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let query = str_arg(args, "query")?;
    let terms = tokenize(&query);
    if terms.is_empty() {
        return Err("requête vide".into());
    }
    let path = str_or(args, "path", ".");
    let root = ctx.guard.resolve(&path)?;
    if !root.path.is_dir() {
        return Err("le dossier de recherche n'existe pas".into());
    }
    let chunks = tokio::task::spawn_blocking({
        let root = root.path.clone();
        move || build_index(&root)
    })
    .await
    .map_err(|error| format!("indexation interrompue : {error}"))?;
    let limit = u64_or(args, "limit", TOP_K as u64).clamp(1, 20) as usize;
    let ranked = score(&terms, &chunks);
    let results: Vec<Value> = ranked
        .into_iter()
        .take(limit)
        .map(|(index, score)| {
            let chunk = &chunks[index];
            let text = chunk.text.trim();
            let snippet: String = text.chars().take(1_200).collect();
            json!({
                "path": chunk.path,
                "start_line": chunk.start_line,
                "score": (score * 1000.0).round() / 1000.0,
                "snippet": snippet
            })
        })
        .collect();
    Ok(json!({
        "query": query,
        "root": ctx.guard.pretty(&root.path),
        "files_indexed": chunks.iter().map(|chunk| &chunk.path).collect::<std::collections::HashSet<_>>().len(),
        "chunks": chunks.len(),
        "results": results
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::tools::test_context as ctx;

    #[tokio::test]
    async fn ranks_relevant_chunks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(
            dir.path().join("src/a.rs"),
            "fn calculate_total() { let total = 42; }\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("src/b.rs"),
            "fn hello() { println!(\"bonjour\"); }\n",
        )
        .unwrap();
        let result = search(&ctx(dir.path()), &json!({"query": "calculate total"}))
            .await
            .unwrap();
        let results = result["results"].as_array().unwrap();
        assert!(!results.is_empty());
        assert!(results[0]["path"].as_str().unwrap().ends_with("a.rs"));
    }

    #[tokio::test]
    async fn skips_ignored_and_secret_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("node_modules")).unwrap();
        std::fs::write(dir.path().join("node_modules/secret.md"), "mot interdit").unwrap();
        std::fs::write(dir.path().join(".env"), "mot interdit").unwrap();
        std::fs::write(dir.path().join("notes.md"), "mot autorisé").unwrap();
        let result = search(&ctx(dir.path()), &json!({"query": "mot"}))
            .await
            .unwrap();
        let results = result["results"].as_array().unwrap();
        assert_eq!(results.len(), 1);
        assert!(results[0]["path"].as_str().unwrap().ends_with("notes.md"));
    }
}
