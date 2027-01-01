use serde::Serialize;
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: usize = 16_000;
const MAX_TOTAL_BYTES: usize = 256_000;
const MAX_FILES: usize = 64;

#[derive(Debug, Clone, Serialize)]
pub struct MemoryEntry {
    pub name: String,
    pub title: String,
    pub size: usize,
    pub updated_at: i64,
}

fn directory(data_dir: &Path) -> PathBuf {
    data_dir.join("memory")
}

fn sanitize_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("nom de mémoire vide".into());
    }
    let stem = name.strip_suffix(".md").unwrap_or(name);
    if stem.is_empty()
        || stem.len() > 64
        || !stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        || stem == "."
        || stem == ".."
    {
        return Err(
            "nom de mémoire invalide (lettres, chiffres, -, _, . ; 64 caractères max)".into(),
        );
    }
    Ok(format!("{stem}.md"))
}

fn path_for(data_dir: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(directory(data_dir).join(sanitize_name(name)?))
}

pub fn entries(data_dir: &Path) -> Vec<MemoryEntry> {
    let dir = directory(data_dir);
    let Ok(read) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("md") {
            continue;
        }
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let title = content
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("")
            .trim_start_matches('#')
            .trim()
            .chars()
            .take(120)
            .collect::<String>();
        let updated_at = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as i64)
            .unwrap_or(0);
        out.push(MemoryEntry {
            name: path
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            title,
            size: metadata.len() as usize,
            updated_at,
        });
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    out
}

fn total_bytes(data_dir: &Path) -> usize {
    entries(data_dir).iter().map(|entry| entry.size).sum()
}

pub fn remember(data_dir: &Path, name: &str, content: &str) -> Result<MemoryEntry, String> {
    let content = content.trim();
    if content.is_empty() {
        return Err("contenu de mémoire vide".into());
    }
    let bytes = content.len();
    if bytes > MAX_FILE_BYTES {
        return Err(format!(
            "mémoire trop volumineuse ({bytes} octets, maximum {MAX_FILE_BYTES}) ; résume-la"
        ));
    }
    let path = path_for(data_dir, name)?;
    let existing = std::fs::metadata(&path)
        .map(|m| m.len() as usize)
        .unwrap_or(0);
    if !path.exists() && entries(data_dir).len() >= MAX_FILES {
        return Err(format!(
            "limite de {MAX_FILES} mémoires atteinte ; supprime une mémoire avec forget"
        ));
    }
    let new_total = total_bytes(data_dir)
        .saturating_sub(existing)
        .saturating_add(bytes);
    if new_total > MAX_TOTAL_BYTES {
        return Err(format!(
            "mémoire locale pleine ({new_total} octets, maximum {MAX_TOTAL_BYTES}) ; résume ou supprime des mémoires"
        ));
    }

    std::fs::create_dir_all(directory(data_dir))
        .map_err(|e| format!("dossier mémoire inaccessible : {e}"))?;
    let tmp = path.with_extension("md.tmp");
    std::fs::write(&tmp, content.as_bytes())
        .map_err(|e| format!("écriture mémoire impossible : {e}"))?;
    // rename replaces an existing file, on Windows too: deleting it first
    // would lose both versions if the rename failed.
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("finalisation mémoire impossible : {e}")
    })?;

    Ok(MemoryEntry {
        name: path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default(),
        title: content
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("")
            .trim_start_matches('#')
            .trim()
            .chars()
            .take(120)
            .collect(),
        size: bytes,
        updated_at: crate::sessions::now_ms(),
    })
}

/// Whole text of one memory, for the user to read or edit.
pub fn read(data_dir: &Path, name: &str) -> Result<String, String> {
    std::fs::read_to_string(path_for(data_dir, name)?)
        .map_err(|_| format!("mémoire introuvable : {name}"))
}

pub fn forget(data_dir: &Path, name: &str) -> Result<String, String> {
    let path = path_for(data_dir, name)?;
    if !path.exists() {
        return Err(format!("mémoire introuvable : {name}"));
    }
    std::fs::remove_file(&path).map_err(|e| format!("suppression mémoire impossible : {e}"))?;
    Ok(format!("Mémoire supprimée : {name}"))
}

pub fn recall(
    data_dir: &Path,
    query: &str,
    limit: usize,
) -> Result<Vec<serde_json::Value>, String> {
    let query = query.trim();
    let limit = limit.clamp(1, 10);
    let needle = query.to_lowercase();
    let found: Vec<(MemoryEntry, String)> = entries(data_dir)
        .into_iter()
        .filter_map(|entry| {
            let path = directory(data_dir).join(format!("{}.md", entry.name));
            Some((entry, std::fs::read_to_string(path).ok()?))
        })
        .collect();
    let texts: Vec<String> = found
        .iter()
        .map(|(entry, content)| format!("{}\n{content}", entry.name))
        .collect();
    // The exact phrase first, then the memories that share words with it.
    let exact = |index: &usize| texts[*index].to_lowercase().contains(&needle);
    let mut order: Vec<usize> = (0..texts.len()).filter(exact).collect();
    order.extend(
        crate::tools::project::rank(query, &texts)
            .into_iter()
            .filter(|index| !exact(index)),
    );
    order.truncate(limit);

    let mut results = Vec::new();
    for index in order {
        let (entry, content) = &found[index];
        let snippet = if query.is_empty() {
            content.chars().take(700).collect::<String>()
        } else {
            let lower = content.to_lowercase();
            let position = lower
                .find(&needle)
                .or_else(|| {
                    needle
                        .split_whitespace()
                        .filter(|word| word.chars().count() > 3)
                        .find_map(|word| lower.find(word))
                })
                .unwrap_or(0);
            let start = char_index_of_lower(content, position).saturating_sub(250);
            content.chars().skip(start).take(900).collect::<String>()
        };
        results.push(serde_json::json!({
            "name": entry.name,
            "title": entry.title,
            "size": entry.size,
            "updated_at": entry.updated_at,
            "snippet": snippet,
        }));
    }
    Ok(results)
}

/// Lower case without accents, to search « resume » and find « résumé ».
pub(crate) fn fold(text: &str) -> String {
    fold_with_places(text).0
}

/// `fold`, with the char of `text` that each char of the result comes from.
pub(crate) fn fold_with_places(text: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(text.len());
    let mut places = Vec::with_capacity(text.len());
    for (place, c) in text.chars().enumerate() {
        for c in c.to_lowercase() {
            let c = match c {
                // An accent written apart from its letter, as macOS names files.
                '\u{300}'..='\u{36f}' => continue,
                'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
                'ç' => 'c',
                'è' | 'é' | 'ê' | 'ë' => 'e',
                'ì' | 'í' | 'î' | 'ï' => 'i',
                'ñ' => 'n',
                'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
                'ù' | 'ú' | 'û' | 'ü' => 'u',
                'ý' | 'ÿ' => 'y',
                other => other,
            };
            folded.push(c);
            places.push(place);
        }
    }
    (folded, places)
}

/// Char index in `text` of the byte `offset` of `text.to_lowercase()`, whose
/// byte lengths may differ (é is 2 bytes, İ lowercases to 3).
pub(crate) fn char_index_of_lower(text: &str, offset: usize) -> usize {
    let mut bytes = 0;
    text.chars()
        .take_while(|c| {
            bytes += c.to_lowercase().map(char::len_utf8).sum::<usize>();
            bytes <= offset
        })
        .count()
}

/// Compact index included in the system prompt.
pub fn prompt_index(data_dir: &Path, max_chars: usize) -> String {
    let mut out = String::new();
    for entry in entries(data_dir) {
        let line = format!("- {} — {}\n", entry.name, entry.title);
        if out.len() + line.len() > max_chars {
            break;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_recalls_and_forgets() {
        let dir = tempfile::tempdir().unwrap();
        remember(
            dir.path(),
            "projet",
            "# Préférences\nToujours répondre en français.",
        )
        .unwrap();
        let found = recall(dir.path(), "français", 5).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["name"], "projet");
        assert!(prompt_index(dir.path(), 200).contains("projet"));
        forget(dir.path(), "projet").unwrap();
        assert!(recall(dir.path(), "", 5).unwrap().is_empty());
    }

    #[test]
    fn recall_finds_words_out_of_order() {
        let dir = tempfile::tempdir().unwrap();
        remember(
            dir.path(),
            "style-rapports",
            "Les rapports sont en français, format Word.",
        )
        .unwrap();
        remember(
            dir.path(),
            "serveur",
            "Le serveur de test est sur le port 8080.",
        )
        .unwrap();
        for query in [
            "langue des rapports",
            "rapports Word",
            "format rapport",
            "style-rapports",
        ] {
            let found = recall(dir.path(), query, 5).unwrap();
            assert_eq!(
                found.iter().map(|m| &m["name"]).collect::<Vec<_>>(),
                ["style-rapports"],
                "{query}"
            );
        }
        assert!(recall(dir.path(), "vacances de Noël", 5)
            .unwrap()
            .is_empty());
        assert_eq!(recall(dir.path(), "", 5).unwrap().len(), 2);
    }

    #[test]
    fn snippet_reaches_a_match_after_multibyte_text() {
        let dir = tempfile::tempdir().unwrap();
        for (name, letter) in [("e", "é"), ("i", "İ")] {
            remember(dir.path(), name, &format!("{}cible", letter.repeat(400))).unwrap();
            let found = recall(dir.path(), "CIBLE", 5).unwrap();
            let snippet = found.iter().find(|m| m["name"] == name).unwrap()["snippet"]
                .as_str()
                .unwrap();
            assert!(snippet.ends_with("cible"), "{name}");
            assert_eq!(snippet.chars().count(), 255, "{name}");
        }
    }

    #[test]
    fn rejects_traversal_and_oversized_content() {
        let dir = tempfile::tempdir().unwrap();
        assert!(remember(dir.path(), "../secret", "x").is_err());
        assert!(remember(dir.path(), "ok", &"x".repeat(MAX_FILE_BYTES + 1)).is_err());
    }

    #[test]
    fn enforces_total_size() {
        let dir = tempfile::tempdir().unwrap();
        for index in 0..20 {
            let content = "x".repeat(MAX_FILE_BYTES);
            let result = remember(dir.path(), &format!("m{index}"), &content);
            if result.is_err() {
                return;
            }
        }
        panic!("la limite totale aurait dû être atteinte");
    }
}
