use serde_json::Value;
use std::path::Path;
use tokio::io::AsyncWriteExt;

/// Appends one JSON line to the audit log (JSONL).
pub async fn append(path: &Path, entry: Value) {
    if let Some(parent) = path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let mut line = match serde_json::to_string(&entry) {
        Ok(s) => s,
        Err(_) => return,
    };
    line.push('\n');
    if let Ok(mut file) = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await
    {
        let _ = file.write_all(line.as_bytes()).await;
    }
}

pub fn tail(path: &Path, n: usize) -> String {
    let Ok(data) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let lines: Vec<&str> = data.lines().collect();
    let start = lines.len().saturating_sub(n);
    lines[start..].join("\n")
}
