use std::path::{Path, PathBuf};

use crate::config::expand_tilde;

/// Resolves every path the model gives us and guarantees it stays inside the
/// workspace unless the user explicitly allowed otherwise.
#[derive(Clone, Debug)]
pub struct PathGuard {
    pub workspace: PathBuf,
    pub allow_outside: bool,
    extra_allowed: Vec<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct ResolvedPath {
    /// Canonical path (symlinks resolved) used for policy checks.
    pub path: PathBuf,
    /// Path as requested by the model, used for operations that act on the
    /// link itself (deletion, for example).
    pub requested: PathBuf,
    pub outside: bool,
}

impl PathGuard {
    pub fn new(workspace: &Path, allow_outside: bool) -> Self {
        let workspace =
            std::fs::canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
        Self {
            workspace,
            allow_outside,
            extra_allowed: Vec::new(),
        }
    }

    pub fn allow_paths(mut self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        self.extra_allowed = paths
            .into_iter()
            .filter_map(|path| std::fs::canonicalize(path).ok())
            .collect();
        self
    }

    pub fn resolve(&self, raw: &str) -> Result<ResolvedPath, String> {
        let raw = raw.trim();
        if raw.is_empty() {
            return Err("chemin vide".into());
        }
        if raw.contains('\0') {
            return Err("chemin invalide".into());
        }

        let mut candidate = expand_tilde(raw);
        if !candidate.is_absolute() {
            candidate = self.workspace.join(candidate);
        }

        // Walk up to the first existing ancestor, canonicalize it (resolving
        // symlinks), then re-attach the missing suffix.
        let mut existing = candidate.clone();
        let mut suffix: Vec<std::ffi::OsString> = Vec::new();
        while !existing.exists() {
            let Some(name) = existing.file_name() else {
                return Err(format!("chemin introuvable : {raw}"));
            };
            if name == ".." || name == "." {
                return Err(format!("chemin invalide : {raw}"));
            }
            suffix.push(name.to_os_string());
            if !existing.pop() {
                return Err(format!("chemin introuvable : {raw}"));
            }
        }

        let mut resolved = std::fs::canonicalize(&existing)
            .map_err(|e| format!("impossible de résoudre {raw} : {e}"))?;

        // Refuse broken symlinks in the missing suffix: they would be created
        // or followed outside of the checked tree.
        for part in suffix.iter().rev() {
            resolved.push(part);
            if std::fs::symlink_metadata(&resolved).is_ok() && !resolved.exists() {
                return Err(format!(
                    "lien symbolique cassé refusé : {}",
                    resolved.display()
                ));
            }
        }

        let in_extra = self
            .extra_allowed
            .iter()
            .any(|root| is_within(root, &resolved));
        let outside = !is_within(&self.workspace, &resolved) && !in_extra;
        if outside && !self.allow_outside {
            return Err(format!(
                "accès refusé : {} est hors de l'espace de travail ({}). Demande à l'utilisateur de changer l'espace de travail dans Réglages → Agent & sécurité → Espace de travail, ou d'activer l'accès hors workspace.",
                resolved.display(),
                self.workspace.display()
            ));
        }

        Ok(ResolvedPath {
            path: resolved,
            requested: candidate,
            outside,
        })
    }

    /// Refuses obviously catastrophic deletions even when access is allowed.
    pub fn assert_deletable(&self, path: &Path) -> Result<(), String> {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if path == self.workspace {
            return Err("refus de supprimer la racine de l'espace de travail".into());
        }
        if path.parent().is_none() {
            return Err("refus de supprimer la racine du système".into());
        }
        if let Some(home) = dirs::home_dir() {
            let home = std::fs::canonicalize(&home).unwrap_or(home);
            if path == home {
                return Err("refus de supprimer le dossier personnel".into());
            }
        }
        Ok(())
    }

    /// Human readable relative path, used in approval prompts.
    pub fn pretty(&self, path: &Path) -> String {
        path.strip_prefix(&self.workspace)
            .map(|p| {
                if p.as_os_str().is_empty() {
                    ".".to_string()
                } else {
                    p.to_string_lossy().to_string()
                }
            })
            .unwrap_or_else(|_| path.to_string_lossy().to_string())
    }
}

#[cfg(windows)]
fn is_within(base: &Path, candidate: &Path) -> bool {
    let base = base.to_string_lossy().to_lowercase();
    let cand = candidate.to_string_lossy().to_lowercase();
    cand == base || cand.starts_with(&format!("{base}\\")) || cand.starts_with(&format!("{base}/"))
}

#[cfg(not(windows))]
fn is_within(base: &Path, candidate: &Path) -> bool {
    candidate.starts_with(base)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_inside_workspace() {
        let tmp = std::env::temp_dir().join(format!("agion-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let guard = PathGuard::new(&tmp, false);
        let inside = guard.resolve("notes/todo.txt").unwrap();
        assert!(inside
            .path
            .starts_with(std::fs::canonicalize(&tmp).unwrap()));
        assert!(!inside.outside);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn blocks_parent_escape() {
        let tmp = std::env::temp_dir().join(format!("agion-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let guard = PathGuard::new(&tmp, false);
        assert!(guard.resolve("../../etc/passwd").is_err());
        assert!(guard.resolve("/etc/passwd").is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn allows_outside_when_configured() {
        let tmp = std::env::temp_dir().join(format!("agion-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let guard = PathGuard::new(&tmp, true);
        let outside = guard.resolve("/tmp").unwrap();
        assert!(outside.outside);
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn blocks_symlink_escape() {
        let tmp = std::env::temp_dir().join(format!("agion-guard-{}", uuid::Uuid::new_v4()));
        let outside = std::env::temp_dir().join(format!("agion-out-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, tmp.join("escape")).unwrap();
        let guard = PathGuard::new(&tmp, false);
        assert!(guard.resolve("escape/secret.txt").is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
        std::fs::remove_dir_all(&outside).unwrap();
    }

    #[test]
    fn explicit_extra_root_is_allowed() {
        let workspace = tempfile::tempdir().unwrap();
        let extra = tempfile::tempdir().unwrap();
        std::fs::write(extra.path().join("ok.txt"), "x").unwrap();
        let guard =
            PathGuard::new(workspace.path(), false).allow_paths([extra.path().to_path_buf()]);
        let resolved = guard
            .resolve(&extra.path().join("ok.txt").to_string_lossy())
            .unwrap();
        assert!(!resolved.outside);
    }
}
