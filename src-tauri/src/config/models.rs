//! Finds local models on disk and picks settings that suit them.

use super::*;

#[derive(Debug, Clone, Serialize)]
pub struct ModelCandidate {
    pub path: String,
    pub name: String,
    pub size: u64,
    /// Directory the file was found in.
    pub source: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub path: String,
    pub exists: bool,
    pub size: u64,
    pub name: String,
    pub error: Option<String>,
}

pub fn model_info(path: &str) -> ModelInfo {
    let p = expand_tilde(path);
    let name = p
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string());
    match std::fs::metadata(&p) {
        Ok(meta) if meta.is_file() => ModelInfo {
            path: p.to_string_lossy().to_string(),
            exists: true,
            size: meta.len(),
            name,
            error: None,
        },
        Ok(_) => ModelInfo {
            path: p.to_string_lossy().to_string(),
            exists: false,
            size: 0,
            name,
            error: Some("Ce chemin n'est pas un fichier".into()),
        },
        Err(e) => ModelInfo {
            path: p.to_string_lossy().to_string(),
            exists: false,
            size: 0,
            name,
            error: Some(e.to_string()),
        },
    }
}

/// Scans conventional folders (Downloads, Desktop, Documents, app models) for
/// GGUF files. The scan is shallow and skips heavy directories so it stays fast.
pub fn discover_models(extra_dirs: &[PathBuf]) -> Vec<ModelCandidate> {
    use std::collections::HashSet;

    let mut roots: Vec<(PathBuf, &'static str, usize)> = extra_dirs
        .iter()
        .map(|d| (d.clone(), "Dossier Agion", 2usize))
        .collect();

    if let Some(d) = dirs::download_dir() {
        roots.push((d, "Téléchargements", 4));
    }
    if let Some(d) = dirs::desktop_dir() {
        roots.push((d, "Bureau", 4));
    }
    if let Some(d) = dirs::document_dir() {
        roots.push((d, "Documents", 3));
    }
    if let Some(home) = dirs::home_dir() {
        for (sub, label) in [("Models", "Modèles"), ("models", "Modèles")] {
            roots.push((home.join(sub), label, 2));
        }
        roots.push((home.clone(), "Dossier personnel", 1));
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut visited_roots = HashSet::new();
    for (dir, source, max_depth) in roots {
        let key = dir.to_string_lossy().to_string();
        if !visited_roots.insert(key) {
            continue;
        }
        scan_models_in(&dir, max_depth, source, &mut seen, &mut out);
    }
    out.sort_by_key(|a| std::cmp::Reverse(a.size));
    out
}

pub(super) fn scan_models_in(
    dir: &std::path::Path,
    max_depth: usize,
    source: &str,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<ModelCandidate>,
) {
    if !dir.is_dir() {
        return;
    }
    let walker = walkdir::WalkDir::new(dir)
        .max_depth(max_depth)
        .follow_links(false)
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            if name.starts_with('.') {
                return false;
            }
            if entry.file_type().is_dir()
                && matches!(
                    name.as_ref(),
                    "node_modules"
                        | "target"
                        | "build"
                        | "Library"
                        | "AppData"
                        | "__pycache__"
                        | "Pods"
                        | "vendor"
                        | "git"
                )
            {
                return false;
            }
            true
        });

    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("gguf"))
            != Some(true)
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        // The image part of a multimodal model does not run alone.
        if entry.file_name().to_string_lossy().to_lowercase().contains("mmproj") {
            continue;
        }
        // Ignore tokenizer/vocab test files shipped by llama.cpp.
        if meta.len() < 100 * 1024 * 1024 {
            continue;
        }
        let key = path.to_string_lossy().to_string();
        if !seen.insert(key.clone()) {
            continue;
        }
        out.push(ModelCandidate {
            path: key,
            name: path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default(),
            size: meta.len(),
            source: source.to_string(),
        });
    }
}

pub(super) fn model_is_quantized(name: &str, size: u64) -> bool {
    let name = name.to_lowercase();
    let named = ["q2", "q3", "q4", "q5", "q6", "q8", "iq2", "iq3", "iq4"]
        .iter()
        .any(|marker| name.contains(marker));
    named || (size > 0 && size < 8 * 1024 * 1024 * 1024)
}

pub(super) fn model_score(candidate: &ModelCandidate, windows: bool) -> i64 {
    let name = candidate.name.to_lowercase();
    let mut score: i64 = 0;
    if name.contains("olala") {
        score += 500;
    }
    let quantized = model_is_quantized(&name, candidate.size);
    if windows {
        if quantized {
            score += 1000;
        }
        if name.contains("q5") {
            score += 200;
        } else if name.contains("q6") {
            score += 120;
        } else if name.contains("q4") {
            score += 80;
        }
    } else {
        if name.contains("bf16") {
            score += 1000;
        }
        if candidate.size > 8 * 1024 * 1024 * 1024 {
            score += 400;
        }
    }
    // Size only breaks ties: in GiB it stays below every bonus above (in MiB a
    // 13 GB bf16 outscored the quantized bonus on Windows).
    score + (candidate.size / (1024 * 1024 * 1024)) as i64
}

/// Picks the most suitable model for this platform (bf16/Metal on macOS,
/// quantized/CPU on Windows when available).
pub fn pick_model_for_platform(candidates: &[ModelCandidate]) -> Option<ModelCandidate> {
    let windows = cfg!(windows);
    candidates
        .iter()
        .filter(|candidate| candidate.size > 100 * 1024 * 1024)
        .max_by_key(|candidate| model_score(candidate, windows))
        .cloned()
}

/// Hard-links (or copies) a model into Agion's models directory so that the
/// original download folder can be removed after the first launch.
pub fn import_model(
    models_dir: &std::path::Path,
    source: &std::path::Path,
) -> Result<PathBuf, String> {
    let source = std::fs::canonicalize(source).map_err(|e| format!("model introuvable : {e}"))?;
    let metadata = std::fs::metadata(&source).map_err(|e| format!("model illisible : {e}"))?;
    if !metadata.is_file() {
        return Err("le chemin du model n'est pas un fichier".into());
    }
    std::fs::create_dir_all(models_dir).map_err(|e| format!("dossier models : {e}"))?;
    let canonical_dir =
        std::fs::canonicalize(models_dir).unwrap_or_else(|_| models_dir.to_path_buf());
    if source.starts_with(&canonical_dir) {
        return Ok(source);
    }

    let file_name = source
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .ok_or_else(|| "nom de model invalide".to_string())?;
    let mut destination = canonical_dir.join(&file_name);
    if destination.exists() {
        if let Ok(existing) = std::fs::metadata(&destination) {
            if existing.len() == metadata.len() {
                return Ok(destination);
            }
        }
        let stem = source
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "modele".to_string());
        destination = canonical_dir.join(format!("{stem}-{}.gguf", metadata.len()));
    }

    match std::fs::hard_link(&source, &destination) {
        Ok(()) => Ok(destination),
        Err(_) => {
            // Different volume (USB drive, network share...): copy instead.
            std::fs::copy(&source, &destination)
                .map_err(|e| format!("copie du model impossible : {e}"))?;
            Ok(destination)
        }
    }
}

pub(super) fn total_ram_bytes() -> Option<u64> {
    #[cfg(target_os = "macos")]
    {
        let output = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        String::from_utf8_lossy(&output.stdout).trim().parse().ok()
    }
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/meminfo").ok()?;
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
                return Some(kb * 1024);
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let output = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
            ])
            .creation_flags(crate::server::CREATE_NO_WINDOW) // no console flash from the GUI app
            .output()
            .ok()?;
        String::from_utf8_lossy(&output.stdout).trim().parse().ok()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        None
    }
}

/// Chooses safe server defaults for an automatically imported model.
pub fn apply_model_defaults(cfg: &mut Config, model: &std::path::Path) {
    let name = model
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let size = std::fs::metadata(model).map(|m| m.len()).unwrap_or(0);
    let quantized = model_is_quantized(&name, size);
    let ram = total_ram_bytes();
    let gb = 1024u64 * 1024 * 1024;
    // If the RAM probe fails on Windows, be conservative and assume low RAM.
    let low_ram = ram.map(|r| r < 12 * gb).unwrap_or(cfg!(windows));
    let medium_ram = ram.map(|r| r < 24 * gb).unwrap_or(false);

    cfg.server.parallel = 1;
    if cfg!(target_os = "macos") {
        if quantized {
            cfg.server.gpu_layers = 0;
            cfg.server.kv_cache_type = "q8_0".into();
            cfg.server.no_repack = false;
            cfg.server.lazy_mode = low_ram;
            if low_ram {
                cfg.server.ctx = cfg.server.ctx.min(8192);
            }
        } else if medium_ram {
            // bf16 + Metal does not fit in 16 GB unified memory.
            cfg.server.gpu_layers = 0;
            cfg.server.kv_cache_type = "q8_0".into();
            cfg.server.lazy_mode = true;
            cfg.server.ctx = cfg.server.ctx.min(8192);
        } else {
            cfg.server.gpu_layers = 99;
            cfg.server.kv_cache_type = "f16".into();
            cfg.server.lazy_mode = false;
            cfg.server.no_repack = false;
        }
    } else {
        cfg.server.gpu_layers = 0;
        cfg.server.no_repack = true;
        cfg.server.kv_cache_type = "q8_0".into();
        // Windows/Linux: q5 on 8 GB and bf16 on 16 GB need lazy experts.
        cfg.server.lazy_mode = (low_ram && size > 4 * gb) || (!quantized && medium_ram);
        if cfg.server.lazy_mode {
            cfg.server.ctx = cfg.server.ctx.min(8192);
        }
    }
    cfg.normalize();
}

/// Imports a model automatically when the configured path is missing.
pub fn auto_import_model(models_dir: &std::path::Path, cfg: &mut Config) -> Option<PathBuf> {
    let configured_ok = cfg
        .model_path
        .as_deref()
        .map(|path| std::path::Path::new(path).is_file())
        .unwrap_or(false);
    if configured_ok {
        return None;
    }
    // The user removed the local model and answers with an API: keep it removed.
    if cfg.model_path.is_none() && matches!(cfg.model.provider, ModelProvider::Api) {
        return None;
    }
    let candidates = discover_models(&[models_dir.to_path_buf()]);
    let picked = pick_model_for_platform(&candidates)?;
    let imported = import_model(models_dir, std::path::Path::new(&picked.path)).ok()?;
    cfg.model_path = Some(imported.to_string_lossy().to_string());
    apply_model_defaults(cfg, &imported);
    Some(imported)
}
