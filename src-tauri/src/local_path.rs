use serde::Serialize;
use std::path::{Path, PathBuf};

/// A path returned by the model, resolved for the "open" interaction.
#[derive(Debug, Clone, Serialize)]
pub struct PathInfo {
    pub path: String,
    pub resolved: String,
    pub name: String,
    pub is_dir: bool,
    pub dangerous: bool,
}

/// Extensions that can execute code when opened with their default handler.
/// The UI asks for confirmation before opening these.
const DANGEROUS_EXTENSIONS: &[&str] = &[
    "exe", "msi", "bat", "cmd", "com", "scr", "ps1", "vbs", "vbe", "js", "jse", "wsf", "wsh",
    "lnk", "url", "app", "dmg", "pkg", "deb", "rpm", "appimage", "sh", "command", "py", "pl", "rb",
    "jar", "reg", "hta", "cpl", "msc", "chm", "pif", "scf", "wsc", "sct", "psm1", "inf",
    "application", "appref-ms", "settingcontent-ms", "library-ms", "search-ms", "xll", "iso", "img",
    "vhd", "vhdx", "msp",
];

pub fn info(raw: &str, workspace: &Path) -> Result<PathInfo, String> {
    let path = resolve(raw, workspace)?;
    let meta = std::fs::metadata(&path).map_err(|e| format!("Chemin inaccessible : {e}"))?;
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    Ok(PathInfo {
        path: raw.to_string(),
        resolved: path.to_string_lossy().to_string(),
        name,
        is_dir: meta.is_dir(),
        dangerous: meta.is_file() && is_dangerous(&path),
    })
}

pub fn open(raw: &str, workspace: &Path, force: bool) -> Result<(), String> {
    let path = resolve(raw, workspace)?;
    let meta = std::fs::metadata(&path).map_err(|e| format!("Chemin inaccessible : {e}"))?;
    if meta.is_file() && is_dangerous(&path) && !force {
        return Err(
            "__confirm__:Ce fichier peut exécuter du code. Ouvre-le uniquement si tu fais confiance à son contenu."
                .into(),
        );
    }
    open::that(&path).map_err(|e| format!("Impossible d'ouvrir « {} » : {e}", path.display()))
}

fn resolve(raw: &str, workspace: &Path) -> Result<PathBuf, String> {
    let raw = raw
        .trim()
        .trim_matches(|c| c == '`' || c == '"' || c == '\'');
    if raw.is_empty() {
        return Err("Chemin vide".into());
    }
    let network = |path: &str| {
        crate::security::is_network_path(path, &[workspace])
            .then(|| format!("Chemin réseau refusé : {raw}"))
    };
    if let Some(error) = network(raw) {
        return Err(error);
    }

    // Accept file:// URLs too, in case a previous assistant produced one.
    if let Ok(url) = url::Url::parse(raw) {
        if url.scheme() == "file" {
            if let Ok(path) = url.to_file_path() {
                // file://host/share becomes \\host\share.
                if let Some(error) = network(&path.to_string_lossy()) {
                    return Err(error);
                }
                if path.exists() {
                    return Ok(path);
                }
            }
        }
    }

    let expanded = crate::config::expand_tilde(raw);
    // "~///host/s" expands to "//host/s".
    if let Some(error) = network(&expanded.to_string_lossy()) {
        return Err(error);
    }
    let candidates: Vec<PathBuf> = if expanded.is_absolute() {
        vec![expanded]
    } else {
        let mut candidates = vec![workspace.join(&expanded)];
        if let Some(home) = dirs::home_dir() {
            candidates.push(home.join(&expanded));
        }
        candidates
    };

    for candidate in &candidates {
        if candidate.exists() {
            return Ok(candidate.clone());
        }
    }
    Err(format!("Chemin introuvable : {raw}"))
}

fn is_dangerous(path: &Path) -> bool {
    // Follow symlinks so a .txt link to an .exe is still flagged.
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let extension = real
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    DANGEROUS_EXTENSIONS.contains(&extension.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_files_and_directories() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("notes.md"), "hello").unwrap();
        std::fs::create_dir(tmp.path().join("projet")).unwrap();

        let file = info("notes.md", tmp.path()).unwrap();
        assert!(!file.is_dir);
        assert!(!file.dangerous);

        let dir = info("projet", tmp.path()).unwrap();
        assert!(dir.is_dir);
    }

    #[test]
    fn flags_executables() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("setup.exe"), "MZ").unwrap();
        let found = info("setup.exe", tmp.path()).unwrap();
        assert!(found.dangerous);
    }

    #[test]
    fn flags_html_applications_and_refuses_network_paths() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("page.hta"), "<script>").unwrap();
        assert!(info("page.hta", tmp.path()).unwrap().dangerous);
        assert!(info(r"\\evil.example\s\x", tmp.path()).is_err());
        assert!(info("file://evil.example/s/x", tmp.path()).is_err());
        assert!(info("~///evil.example/s/x", tmp.path()).unwrap_err().contains("réseau"));
    }

    #[test]
    fn rejects_missing_paths() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(info("missing.docx", tmp.path()).is_err());
    }
}
