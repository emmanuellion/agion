use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use tokio::io::AsyncWriteExt;

/// Past this size the log moves to audit.1.jsonl and starts again.
const MAX_BYTES: u64 = 5 * 1024 * 1024;
/// tail reads at most this much from the end of the log.
const TAIL_BYTES: u64 = 256 * 1024;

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
    // One append at a time: two concurrent rotations would move the fresh
    // file over audit.1.jsonl and lose the history.
    static APPEND: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = APPEND.lock().await;
    if tokio::fs::metadata(path)
        .await
        .is_ok_and(|meta| meta.len() > MAX_BYTES)
    {
        // An antivirus scanning the fresh file can hold it for a moment on
        // Windows; past the retries, keep appending and rotate next time.
        for attempt in 0..5 {
            if tokio::fs::rename(path, path.with_extension("1.jsonl"))
                .await
                .is_ok()
            {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50 << attempt)).await;
        }
    }
    if let Ok(mut file) = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await
    {
        let _ = file.write_all(line.as_bytes()).await;
        // write_all only hands the bytes over. Until flush returns they may not be
        // in the file: the next entry could overtake this one, or a quit lose it.
        let _ = file.flush().await;
    }
}

pub fn tail(path: &Path, n: usize) -> String {
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let start = len.saturating_sub(TAIL_BYTES);
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(start)).is_err() || file.read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    let data = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<&str> = data.lines().collect();
    // Started mid-file: the first line is cut.
    if start > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    let first = lines.len().saturating_sub(n);
    lines[first..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rotates_a_large_log_and_tails_its_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        std::fs::write(&path, format!("{}\n", "x".repeat(1000)).repeat(6 * 1024)).unwrap();
        assert_eq!(
            tail(&path, 2),
            format!("{}\n{}", "x".repeat(1000), "x".repeat(1000))
        );
        append(&path, serde_json::json!({"n": 1})).await;
        assert!(dir.path().join("audit.1.jsonl").exists());
        assert_eq!(tail(&path, 5), r#"{"n":1}"#);
    }

    #[tokio::test]
    async fn an_entry_is_on_disk_when_append_returns() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        for n in 0..300 {
            append(&path, serde_json::json!({"n": n})).await;
            assert_eq!(
                tail(&path, 1),
                format!(r#"{{"n":{n}}}"#),
                "entrée {n} absente au retour d'append"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn concurrent_appends_rotate_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("audit.jsonl");
        std::fs::write(&path, format!("{}\n", "x".repeat(1000)).repeat(6 * 1024)).unwrap();
        let appends = (0..8).map(|n| {
            let path = path.clone();
            tokio::spawn(async move { append(&path, serde_json::json!({"n": n})).await })
        });
        futures_util::future::join_all(appends).await;
        let rotated = std::fs::metadata(dir.path().join("audit.1.jsonl"))
            .unwrap()
            .len();
        assert!(rotated > MAX_BYTES, "historique perdu : {rotated} octets");
        assert_eq!(std::fs::read_to_string(&path).unwrap().lines().count(), 8);
    }
}
