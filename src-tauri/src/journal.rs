//! The journal of errors: what goes wrong in Agion is written to
//! `logs/agion.log`, so that a failure can be explained afterwards.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Past this size the journal moves to `agion.1.log` and starts again.
const MAX_BYTES: u64 = 1024 * 1024;
/// One entry: an answer of a service can be a whole page.
const MAX_CHARS: usize = 4000;
const START: &str = "démarre";
const END: &str = "Agion se ferme";

static FILE: OnceLock<PathBuf> = OnceLock::new();

/// Writes a line to the journal, with `format!`'s arguments.
#[macro_export]
macro_rules! note {
    ($($text:tt)*) => {
        $crate::journal::write(&format!($($text)*))
    };
}

pub fn file(logs_dir: &Path) -> PathBuf {
    logs_dir.join("agion.log")
}

/// Starts the journal of this launch, and keeps in it every failure of the code.
pub fn open(logs_dir: &Path) {
    let path = file(logs_dir);
    let abrupt = ended_abruptly(&path);
    let report = abrupt.then(|| crash_report(&path)).flatten();
    if FILE.set(path).is_err() {
        return;
    }
    if abrupt {
        let report = report
            .map(|path| format!(" Rapport du système : {}", path.display()))
            .unwrap_or_default();
        write(&format!(
            "La dernière fois, Agion s'est arrêté sans se fermer normalement.{report}"
        ));
    }
    write(&format!(
        "Agion {} {START} ({}, {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    std::panic::set_hook(Box::new(|failure| {
        let thread = std::thread::current();
        write(&format!(
            "Panne dans le code, fil « {} » : {failure}",
            thread.name().unwrap_or("sans nom")
        ));
    }));
}

/// Last line of a launch that ended as it should.
pub fn close() {
    write(END);
}

pub fn write(text: &str) {
    eprintln!("agion: {text}");
    if let Some(path) = FILE.get() {
        append(path, text);
    }
}

/// Without a lock that is waited for: the code that failed may hold it.
fn append(path: &Path, text: &str) {
    static ROTATE: Mutex<()> = Mutex::new(());
    if fs::metadata(path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
        if let Ok(_alone) = ROTATE.try_lock() {
            let _ = fs::rename(path, path.with_extension("1.log"));
        }
    }
    // The lines after the first are set back: an entry starts with its date.
    let text = crate::redact::excerpt(text.trim(), MAX_CHARS).replace('\n', "\n    ");
    let line = format!(
        "{} {text}\n",
        jiff::Zoned::now().strftime("%Y-%m-%d %H:%M:%S")
    );
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Whether the last launch left no closing line: a crash, or a forced end.
fn ended_abruptly(path: &Path) -> bool {
    let last = crate::audit::tail(path, usize::MAX);
    last.lines()
        .rev()
        .find_map(|line| {
            let text = line.get(20..)?;
            let started = text.starts_with("Agion ") && text.contains(START);
            (started || text == END).then_some(started)
        })
        .unwrap_or(false)
}

/// The report macOS wrote about the end of the last launch: newer than the
/// last line of its journal.
fn crash_report(journal: &Path) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let since = fs::metadata(journal)
        .and_then(|meta| meta.modified())
        .ok()?;
    let reports = fs::read_dir(dirs::home_dir()?.join("Library/Logs/DiagnosticReports")).ok()?;
    reports
        .flatten()
        // `agion-2026-…`, and not the reports of `agion-eval`.
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("agion-2"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .filter(|(when, _)| *when >= since)
        .max()
        .map(|(_, path)| path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_has_its_date_and_no_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(dir.path());
        append(
            &path,
            "échec : Bearer abcdefghijklmnop123456\ndeuxième ligne",
        );
        append(&path, "la suite");
        let text = fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 3, "{text}");
        assert!(
            lines[0].starts_with("20") && lines[0].ends_with(" échec : [secret masqué]"),
            "{text}"
        );
        assert_eq!(lines[1], "    deuxième ligne");
    }

    #[test]
    fn a_launch_that_did_not_close_is_known() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(dir.path());
        assert!(!ended_abruptly(&path), "premier lancement");
        append(&path, "Agion 1.0.0 démarre (macos, aarch64)");
        append(&path, "une erreur");
        assert!(ended_abruptly(&path));
        append(&path, END);
        assert!(!ended_abruptly(&path));
    }

    #[test]
    fn a_long_journal_starts_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(dir.path());
        fs::write(&path, "x".repeat(MAX_BYTES as usize + 1)).unwrap();
        append(&path, "neuf");
        assert!(fs::read_to_string(&path).unwrap().ends_with("neuf\n"));
        assert!(fs::metadata(&path).unwrap().len() < 100);
        assert!(fs::metadata(dir.path().join("agion.1.log")).unwrap().len() > MAX_BYTES);
    }
}
