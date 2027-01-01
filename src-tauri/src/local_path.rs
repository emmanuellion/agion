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
    "exe",
    "msi",
    "bat",
    "cmd",
    "com",
    "scr",
    "ps1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "lnk",
    "url",
    "app",
    "dmg",
    "pkg",
    "deb",
    "rpm",
    "appimage",
    "sh",
    "command",
    "py",
    "pl",
    "rb",
    "jar",
    "reg",
    "hta",
    "cpl",
    "msc",
    "chm",
    "pif",
    "scf",
    "wsc",
    "sct",
    "psm1",
    "inf",
    "application",
    "appref-ms",
    "settingcontent-ms",
    "library-ms",
    "search-ms",
    "xll",
    "iso",
    "img",
    "vhd",
    "vhdx",
    "msp",
];

/// What the side panel shows of a file: text, Markdown, an image, or nothing readable.
#[derive(Debug, Clone, Serialize)]
pub struct FilePreview {
    pub name: String,
    pub path: String,
    /// text, markdown, image, audio, video, pdf or other.
    pub kind: &'static str,
    /// The text, or the image or sound as a data URL. Empty for other.
    pub content: String,
    pub size: u64,
    pub truncated: bool,
}

/// Text shown at most; past it the file is better read in its own app.
const PREVIEW_CHARS: usize = 200_000;
const PREVIEW_MEDIA_BYTES: u64 = 60 * 1024 * 1024;

/// Reads `path` for the preview panel. The caller checks it may be read.
pub fn preview(path: &Path) -> Result<FilePreview, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Fichier inaccessible : {e}"))?;
    if !meta.is_file() {
        return Err("Ce chemin n'est pas un fichier".into());
    }
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut out = FilePreview {
        name,
        path: path.to_string_lossy().to_string(),
        kind: "other",
        content: String::new(),
        size: meta.len(),
        truncated: false,
    };
    let mime = match extension.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        // Shown through <img>, where an SVG cannot run its scripts.
        "svg" => Some("image/svg+xml"),
        "avif" => Some("image/avif"),
        "ico" => Some("image/x-icon"),
        "mp3" => Some("audio/mpeg"),
        "wav" => Some("audio/wav"),
        "ogg" | "oga" | "opus" => Some("audio/ogg"),
        "m4a" => Some("audio/mp4"),
        "aac" => Some("audio/aac"),
        "flac" => Some("audio/flac"),
        "mp4" | "m4v" | "mov" => Some("video/mp4"),
        "webm" => Some("video/webm"),
        "pdf" => Some("application/pdf"),
        _ => None,
    };
    if let Some(mime) = mime {
        // shortcut: sent whole; stream it through a local address for longer films.
        if meta.len() <= PREVIEW_MEDIA_BYTES {
            use base64::Engine as _;
            let bytes = std::fs::read(path).map_err(|e| format!("Lecture impossible : {e}"))?;
            out.kind = match mime.split('/').next() {
                Some("application") => "pdf",
                Some(kind) => kind,
                None => "other",
            };
            out.content = format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            );
        }
        return Ok(out);
    }
    // Read a bounded prefix: a 4 bytes per char worst case covers the shown text.
    use std::io::Read as _;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(PREVIEW_CHARS as u64 * 4).read_to_end(&mut bytes))
        .map_err(|e| format!("Lecture impossible : {e}"))?;
    // A NUL byte or invalid UTF-8 at the start means a binary format (PDF, Office, zip...).
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        // A cut inside the last character is still text.
        Err(error) if error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap_or("")
        }
        Err(_) => return Ok(out),
    };
    if text.contains('\0') {
        return Ok(out);
    }
    let (content, cut) = crate::tools::truncate_chars(text, PREVIEW_CHARS);
    out.kind = if matches!(extension.as_str(), "md" | "markdown") {
        "markdown"
    } else {
        "text"
    };
    out.truncated = cut || (bytes.len() as u64) < meta.len();
    out.content = content;
    Ok(out)
}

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
        assert!(info("~///evil.example/s/x", tmp.path())
            .unwrap_err()
            .contains("réseau"));
    }

    #[test]
    fn rejects_missing_paths() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(info("missing.docx", tmp.path()).is_err());
    }

    #[test]
    fn previews_text_markdown_images_and_refuses_to_read_binaries() {
        let tmp = tempfile::tempdir().unwrap();
        let note = tmp.path().join("note.md");
        std::fs::write(
            &note,
            "# Titre
é",
        )
        .unwrap();
        let shown = preview(&note).unwrap();
        assert_eq!(
            (shown.kind, shown.content.as_str()),
            (
                "markdown",
                "# Titre
é"
            )
        );

        let image = tmp.path().join("a.png");
        std::fs::write(&image, b"\x89PNG").unwrap();
        assert!(preview(&image)
            .unwrap()
            .content
            .starts_with("data:image/png;base64,"));

        let sound = tmp.path().join("a.MP3");
        std::fs::write(&sound, b"ID3").unwrap();
        let sound = preview(&sound).unwrap();
        assert_eq!(
            (sound.kind, sound.content.as_str()),
            ("audio", "data:audio/mpeg;base64,SUQz")
        );

        let page = tmp.path().join("a.pdf");
        std::fs::write(&page, b"%PDF").unwrap();
        let page = preview(&page).unwrap();
        assert_eq!(
            (page.kind, page.content.as_str()),
            ("pdf", "data:application/pdf;base64,JVBERg==")
        );

        let binary = tmp.path().join("a.docx");
        std::fs::write(&binary, b"PK\x03\x04\0\0\xff").unwrap();
        let other = preview(&binary).unwrap();
        assert_eq!((other.kind, other.content.as_str()), ("other", ""));
    }
}
