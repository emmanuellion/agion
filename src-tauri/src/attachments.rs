//! Files the user joins to a message. They are copied under the app's data
//! folder, one folder per conversation, so the agent can read them even when
//! they come from outside its workspace, and they outlive the original.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Largest file accepted: bigger ones belong in the workspace, not in a copy.
const MAX_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    /// Absolute path of the copy.
    pub path: String,
    pub size: u64,
    pub image: bool,
}

/// Folder of a conversation's attachments.
pub fn dir(data_dir: &Path, session_id: &str) -> Result<PathBuf, String> {
    // Session ids are generated (uuid): anything else would let a caller pick the folder.
    if session_id.is_empty()
        || !session_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("identifiant de conversation invalide".into());
    }
    Ok(data_dir.join("attachments").join(session_id))
}

fn is_image(name: &str) -> bool {
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        extension.as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp"
    )
}

/// Bare file name, without folders or characters Windows refuses.
fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_control() || "<>:\"|?*".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').to_string();
    if cleaned.is_empty() {
        "fichier".into()
    } else {
        crate::tools::truncate_chars(&cleaned, 120).0
    }
}

/// `name`, or `name (2)`, `name (3)`... when a file of that name is already there.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let candidate = dir.join(name);
    if !candidate.exists() {
        return candidate;
    }
    let path = Path::new(name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    (2..)
        .map(|index| dir.join(format!("{stem} ({index}){extension}")))
        .find(|path| !path.exists())
        .expect("an unbounded range always finds a free name")
}

fn describe(path: &Path, size: u64) -> Attachment {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    Attachment {
        image: is_image(&name),
        name,
        path: path.to_string_lossy().to_string(),
        size,
    }
}

/// Copies a file of the user's computer into the conversation's folder.
pub fn add_file(dir: &Path, source: &Path) -> Result<Attachment, String> {
    let meta = std::fs::metadata(source)
        .map_err(|e| format!("« {} » est inaccessible : {e}", source.display()))?;
    if !meta.is_file() {
        return Err(format!("« {} » n'est pas un fichier", source.display()));
    }
    if meta.len() > MAX_BYTES {
        return Err(format!(
            "« {} » dépasse 50 Mo : place-le dans le dossier de travail",
            source.display()
        ));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("dossier des pièces jointes : {e}"))?;
    let name = clean_name(&source.file_name().unwrap_or_default().to_string_lossy());
    let target = free_path(dir, &name);
    std::fs::copy(source, &target).map_err(|e| format!("copie de « {name} » : {e}"))?;
    Ok(describe(&target, meta.len()))
}

/// Saves pasted bytes, an image from the clipboard for example.
pub fn add_data(dir: &Path, name: &str, bytes: &[u8]) -> Result<Attachment, String> {
    if bytes.len() as u64 > MAX_BYTES {
        return Err("le contenu collé dépasse 50 Mo".into());
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("dossier des pièces jointes : {e}"))?;
    let target = free_path(dir, &clean_name(name));
    std::fs::write(&target, bytes)
        .map_err(|e| format!("enregistrement de la pièce jointe : {e}"))?;
    Ok(describe(&target, bytes.len() as u64))
}

/// Keeps only attachments stored in `dir`: a path from elsewhere is not one of ours.
pub fn validate(dir: &Path, attachments: Vec<Attachment>) -> Result<Vec<Attachment>, String> {
    let root = crate::security::canonicalize(dir).ok();
    attachments
        .into_iter()
        .map(|attachment| {
            let inside = root.as_ref().is_some_and(|root| {
                crate::security::canonicalize(&attachment.path)
                    .is_ok_and(|path| path.starts_with(root))
            });
            if inside {
                Ok(attachment)
            } else {
                Err(format!("pièce jointe inconnue : {}", attachment.name))
            }
        })
        .collect()
}

/// Lines appended to the user's message in the request, so the model knows the files.
pub fn prompt_lines(attachments: &[Attachment]) -> String {
    let mut out = String::from(
        "\n\n[Pièces jointes de l'utilisateur. Lis-les avec tes outils à ces chemins absolus.]",
    );
    for attachment in attachments {
        out.push_str(&format!("\n- {}", attachment.path));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_keep_both_files_of_the_same_name() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("rapport.pdf");
        std::fs::write(&source, b"%PDF").unwrap();
        let dir = dir(root.path(), "s-1").unwrap();
        let first = add_file(&dir, &source).unwrap();
        let second = add_file(&dir, &source).unwrap();
        assert_eq!(first.name, "rapport.pdf");
        assert_eq!(second.name, "rapport (2).pdf");
        assert!(!first.image);
        assert_eq!(validate(&dir, vec![first, second]).unwrap().len(), 2);
    }

    #[test]
    fn pasted_names_lose_their_folders_and_foreign_paths_are_refused() {
        let root = tempfile::tempdir().unwrap();
        let dir = dir(root.path(), "s").unwrap();
        let image = add_data(&dir, "../../capture:1.png", b"png").unwrap();
        assert_eq!(image.name, "capture_1.png");
        assert!(image.image);
        assert!(Path::new(&image.path).starts_with(root.path()));

        let outside = root.path().join("ailleurs.txt");
        std::fs::write(&outside, b"x").unwrap();
        let foreign = describe(&outside, 1);
        assert!(validate(&dir, vec![foreign]).is_err());
        assert!(super::dir(root.path(), "../x").is_err());
    }
}
