//! `view_image`: shows an image to a model that reads images. The tool keeps
//! a copy; the request builder joins it to the conversation right after the
//! tool result, as a user message (tool results carry text only).

use base64::Engine;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

use super::{str_arg, ToolContext};

const MAX_BYTES: u64 = 10 * 1024 * 1024;
/// Rough prompt cost of one image, for the context budget.
// shortcut: fixed estimate, images are not resized; read the real size from
// the server's /tokenize once it counts images.
pub const IMAGE_TOKENS: usize = 1_500;
/// Images kept in the requests; older ones are replaced by a line of text.
pub const KEEP_IMAGES: usize = 6;

fn mime(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        _ => return None,
    })
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// A capture made by browse or inspect_artifact: readable although it lives
/// in the app data folder, outside the workspace.
pub fn preview_path(ctx: &ToolContext, raw: &str) -> Option<PathBuf> {
    if crate::security::is_network_path(raw, &[&ctx.data_dir]) {
        return None;
    }
    let root = crate::security::canonicalize(ctx.data_dir.join("previews")).ok()?;
    let path = crate::security::canonicalize(Path::new(raw.trim())).ok()?;
    (path.starts_with(&root) && path.is_file()).then_some(path)
}

/// A picture Agion keeps for a conversation, a capture or the copy of an image
/// looked at: the interface may show it wherever the workspace is.
pub fn kept(data_dir: &Path, raw: &str) -> Option<PathBuf> {
    if crate::security::is_network_path(raw, &[data_dir]) {
        return None;
    }
    let path = crate::security::canonicalize(Path::new(raw)).ok()?;
    ["previews", "images"]
        .iter()
        .filter_map(|folder| crate::security::canonicalize(data_dir.join(folder)).ok())
        .any(|root| path.starts_with(&root))
        .then_some(path)
        .filter(|path| path.is_file())
}

/// Copies an image next to the conversations, and gives its name there: they
/// must not change if the file does.
fn keep(data_dir: &Path, extension: &str, bytes: &[u8]) -> Result<String, String> {
    let id = format!("{}.{extension}", uuid::Uuid::new_v4());
    let dir = data_dir.join("images");
    std::fs::create_dir_all(&dir).map_err(|e| format!("dossier images impossible : {e}"))?;
    remove_older_than(&dir, std::time::Duration::from_secs(30 * 24 * 3600));
    // Written, not fs::copy: on Windows a copy keeps the source's date, and the
    // cleanup above would take a new copy of an old file for an old one.
    std::fs::write(dir.join(&id), bytes)
        .map_err(|e| format!("copie de l'image impossible : {e}"))?;
    Ok(id)
}

fn looked_at(data_dir: &Path, id: &str) -> Value {
    json!({"path": data_dir.join("images").join(id).to_string_lossy(), "label": "Image regardée"})
}

/// The images another agent read, as it gives them in a result: kept, to be shown.
pub fn keep_read(data_dir: &Path, block: &Value) -> Vec<Value> {
    let parts = block["content"].as_array().into_iter().flatten();
    parts
        .filter_map(|part| {
            let source = &part["source"];
            let extension = match source["media_type"].as_str()? {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                "image/gif" => "gif",
                _ => return None,
            };
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(source["data"].as_str()?)
                .ok()?;
            let id = keep(data_dir, extension, &bytes).ok()?;
            Some(looked_at(data_dir, &id))
        })
        .collect()
}

/// A new folder for one capture, where the interface and view_image may read.
pub fn new_preview_dir(ctx: &ToolContext) -> Result<PathBuf, String> {
    let dir = ctx
        .data_dir
        .join("previews")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&dir).map_err(|e| format!("dossier aperçu impossible : {e}"))?;
    Ok(dir)
}

pub fn view(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "path")?;
    let path = match preview_path(ctx, &raw) {
        Some(path) => path,
        None => ctx.guard.resolve(&raw)?.path,
    };
    let extension = extension(&path);
    mime(&extension).ok_or("format non pris en charge : png, jpg, webp, gif ou bmp")?;
    let size = std::fs::metadata(&path)
        .map_err(|e| format!("image introuvable : {e}"))?
        .len();
    if size > MAX_BYTES {
        return Err("image trop lourde (10 Mo maximum)".into());
    }
    let bytes = std::fs::read(&path).map_err(|e| format!("lecture de l'image impossible : {e}"))?;
    let id = keep(&ctx.data_dir, &extension, &bytes)?;
    Ok(json!({
        "path": ctx.guard.pretty(&path),
        "previews": [looked_at(&ctx.data_dir, &id)],
        "image_id": id,
        "bytes": size,
        "note": "L'image est jointe juste après ce résultat : décris ce que tu y vois."
    }))
}

/// Best effort: copies kept for old conversations; attach then shows them
/// as removed from the context.
fn remove_older_than(dir: &Path, age: std::time::Duration) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let old = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|elapsed| elapsed > age);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Tools whose result comes with its image, for the model.
pub fn shows(name: &str) -> bool {
    matches!(name, "view_image" | "computer")
}

/// The image a result points to: (id, path shown to the model).
fn image_ref(message: &Value) -> Option<(String, String)> {
    let content = message["content"].as_str()?;
    let envelope: Value = match message["role"].as_str()? {
        "tool" if message["name"].as_str().is_some_and(shows) => {
            serde_json::from_str(content).ok()?
        }
        // Structured protocol: the result travels in a user message.
        "user" => {
            let wrapped: Value = serde_json::from_str(content).ok()?;
            if !wrapped["tool_result"]["tool"].as_str().is_some_and(shows) {
                return None;
            }
            serde_json::from_str(wrapped["tool_result"]["content"].as_str()?).ok()?
        }
        _ => return None,
    };
    let result = &envelope["result"];
    Some((
        result["image_id"].as_str()?.to_string(),
        result["path"].as_str().unwrap_or("image").to_string(),
    ))
}

fn data_url(data_dir: &Path, id: &str) -> Option<String> {
    // The id comes from a stored conversation: never a path.
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return None;
    }
    let mime = mime(&extension(Path::new(id)))?;
    let bytes = std::fs::read(data_dir.join("images").join(id)).ok()?;
    Some(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// Joins the images of view_image results to the request, each after the
/// tool results of its step. Returns the messages and the images joined.
pub fn attach(messages: Vec<Value>, data_dir: &Path) -> (Vec<Value>, usize) {
    let total = messages
        .iter()
        .filter(|message| image_ref(message).is_some())
        .count();
    let mut skip = total.saturating_sub(KEEP_IMAGES);
    let mut out = Vec::with_capacity(messages.len() + total);
    let mut pending: Vec<(String, String)> = Vec::new();
    let mut joined = 0;
    let mut flush = |out: &mut Vec<Value>, pending: &mut Vec<(String, String)>| {
        if pending.is_empty() {
            return;
        }
        let names: Vec<&str> = pending.iter().map(|(_, path)| path.as_str()).collect();
        let mut parts = vec![
            json!({"type": "text", "text": format!("Image demandée avec view_image : {}", names.join(", "))}),
        ];
        for (id, path) in pending.drain(..) {
            let url = if skip > 0 {
                skip -= 1;
                None
            } else {
                data_url(data_dir, &id)
            };
            match url {
                Some(url) => {
                    joined += 1;
                    parts.push(json!({"type": "image_url", "image_url": {"url": url}}));
                }
                None => parts.push(json!({"type": "text", "text": format!("({path} : image retirée du contexte, regarde-la à nouveau si besoin)")})),
            }
        }
        out.push(json!({"role": "user", "content": parts}));
    };
    for message in messages {
        let is_tool = message["role"] == "tool";
        if !is_tool {
            flush(&mut out, &mut pending);
        }
        if let Some(image) = image_ref(&message) {
            pending.push(image);
        }
        out.push(message);
        if !is_tool {
            flush(&mut out, &mut pending);
        }
    }
    flush(&mut out, &mut pending);
    (out, joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_follows_the_tool_results_of_its_step() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = crate::tools::test_context(dir.path());
        std::fs::write(dir.path().join("logo.png"), b"\x89PNG fake").unwrap();
        let result = view(&ctx, &json!({"path": "logo.png"})).unwrap();
        assert!(view(&ctx, &json!({"path": "notes.txt"})).is_err());
        let content = json!({"ok": true, "result": result}).to_string();
        let messages = vec![
            json!({"role": "system", "content": "s"}),
            json!({"role": "assistant", "content": "", "tool_calls": []}),
            json!({"role": "tool", "name": "view_image", "tool_call_id": "a", "content": content}),
            json!({"role": "tool", "name": "read_file", "tool_call_id": "b", "content": "{}"}),
            json!({"role": "assistant", "content": "Je vois un logo."}),
        ];
        let (out, joined) = attach(messages, dir.path());
        assert_eq!(joined, 1);
        let roles: Vec<&str> = out.iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(
            roles,
            ["system", "assistant", "tool", "tool", "user", "assistant"]
        );
        let url = out[4]["content"][1]["image_url"]["url"].as_str().unwrap();
        assert!(url.starts_with("data:image/png;base64,"), "{url}");
    }

    #[test]
    fn previews_are_readable_and_ids_never_escape_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("ws");
        std::fs::create_dir_all(&workspace).unwrap();
        let mut ctx = crate::tools::test_context(&workspace);
        ctx.data_dir = dir.path().join("data");
        let shot = ctx
            .data_dir
            .join("previews")
            .join("run")
            .join("screenshot.png");
        std::fs::create_dir_all(shot.parent().unwrap()).unwrap();
        std::fs::write(&shot, b"png").unwrap();
        assert!(view(&ctx, &json!({"path": shot.to_string_lossy()})).is_ok());
        assert!(data_url(&ctx.data_dir, "../secret.png").is_none());
        assert!(preview_path(&ctx, r"\\evil.example\s\x.png").is_none());
        assert!(view(&ctx, &json!({"path": r"\\evil.example\s\x.png"})).is_err());
    }

    #[test]
    fn an_image_looked_at_can_be_shown() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = crate::tools::test_context(dir.path());
        std::fs::write(dir.path().join("logo.png"), b"png").unwrap();
        let seen = view(&ctx, &json!({"path": "logo.png"})).unwrap();
        let shown = |path: &str| kept(&ctx.data_dir, path);
        assert!(shown(seen["previews"][0]["path"].as_str().unwrap()).is_some());
        // Neither the rest of the disk, nor the rest of the data folder.
        assert!(shown(&dir.path().join("logo.png").to_string_lossy()).is_none());
        let out = ctx.data_dir.join("images/../logo.png");
        assert!(shown(&out.to_string_lossy()).is_none());
    }

    #[test]
    fn viewing_removes_copies_older_than_thirty_days() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = crate::tools::test_context(dir.path());
        let images = dir.path().join("images");
        std::fs::create_dir_all(&images).unwrap();
        let old = images.join("old.png");
        std::fs::write(&old, b"png").unwrap();
        let month = std::time::Duration::from_secs(31 * 24 * 3600);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - month)
            .unwrap();
        std::fs::write(dir.path().join("logo.png"), b"png").unwrap();
        let result = view(&ctx, &json!({"path": "logo.png"})).unwrap();
        assert!(!old.exists());
        assert!(images.join(result["image_id"].as_str().unwrap()).exists());
    }
}
