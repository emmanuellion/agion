use std::path::{Path, PathBuf};

use crate::config::expand_tilde;

/// `std::fs::canonicalize` without the Windows `\\?\C:\` verbatim prefix:
/// cmd.exe refuses it as a working directory (falls back to C:\Windows) and it
/// leaks into every path shown to the model. std re-adds it for long paths.
pub fn canonicalize(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let path = std::fs::canonicalize(path)?;
    #[cfg(windows)]
    if let Some(rest) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        if rest.as_bytes().get(1) == Some(&b':') {
            return Ok(PathBuf::from(rest));
        }
    }
    Ok(path)
}

/// The key that opens the secrets of Agion, or its interface on a server. No tool
/// reads it, whatever the user approves. Known by what is beside it, so a copy of
/// the whole folder is refused too: a project may well have an `access.key`.
pub fn is_own_key(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name == "vault.key" || name == "access.key")
        && path.with_file_name("config.json").is_file()
        && path.with_file_name("sessions").is_dir()
}

/// Resolves every path the model gives us and, in the restricted mode,
/// guarantees it stays inside the workspace.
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
}

impl PathGuard {
    pub fn new(workspace: &Path, allow_outside: bool) -> Self {
        let workspace = canonicalize(workspace).unwrap_or_else(|_| workspace.to_path_buf());
        Self {
            workspace,
            allow_outside,
            extra_allowed: Vec::new(),
        }
    }

    pub fn allow_paths(mut self, paths: impl IntoIterator<Item = PathBuf>) -> Self {
        self.extra_allowed = paths
            .into_iter()
            .filter_map(|path| canonicalize(path).ok())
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
        let roots: Vec<&Path> = std::iter::once(self.workspace.as_path())
            .chain(self.extra_allowed.iter().map(PathBuf::as_path))
            .collect();
        if is_network_path(raw, &roots) {
            return Err(format!(
                "chemin réseau refusé : {raw}. Seuls les fichiers de cet ordinateur sont accessibles."
            ));
        }

        let mut candidate = expand_tilde(raw);
        if !candidate.is_absolute() {
            candidate = self.workspace.join(candidate);
        }
        // "~///host/s" expands to "//host/s": check the expanded path too.
        if is_network_path(&candidate.to_string_lossy(), &roots) {
            return Err(format!(
                "chemin réseau refusé : {raw}. Seuls les fichiers de cet ordinateur sont accessibles."
            ));
        }

        // Walk up to the first existing ancestor, canonicalize it (resolving
        // symlinks), then re-attach the missing suffix.
        let mut existing = candidate.clone();
        let mut suffix: Vec<std::ffi::OsString> = Vec::new();
        while !existing.exists() {
            let Some(name) = existing.file_name() else {
                return Err(format!("chemin introuvable : {raw}"));
            };
            suffix.push(name.to_os_string());
            if !existing.pop() {
                return Err(format!("chemin introuvable : {raw}"));
            }
        }

        let mut resolved =
            canonicalize(&existing).map_err(|e| format!("impossible de résoudre {raw} : {e}"))?;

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

        if is_own_key(&resolved) {
            return Err(
                "accès refusé : ce fichier est une clé d'Agion, aucun tool ne peut l'ouvrir."
                    .into(),
            );
        }

        if !self.allow_outside && !roots.iter().any(|root| is_within(root, &resolved)) {
            return Err(format!(
                "accès refusé : {} est hors de l'espace de travail ({}). Indique à l'utilisateur le réglage : Réglages, Dossiers et autorisations, « Mode restreint ». L'espace de travail se change au même endroit.",
                resolved.display(),
                self.workspace.display()
            ));
        }

        Ok(ResolvedPath {
            path: resolved,
            requested: candidate,
        })
    }

    /// Refuses obviously catastrophic deletions even when access is allowed.
    pub fn assert_deletable(&self, path: &Path) -> Result<(), String> {
        let path = canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if path == self.workspace {
            return Err("refus de supprimer la racine de l'espace de travail".into());
        }
        if path.parent().is_none() {
            return Err("refus de supprimer la racine du système".into());
        }
        if let Some(home) = dirs::home_dir() {
            let home = canonicalize(&home).unwrap_or(home);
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

/// A raw path naming a network share (`\\host\share`, `//host/share`): even
/// exists() on it makes Windows connect to the host and send the user's NTLM
/// hash, so it is refused before any filesystem call. Local verbatim paths
/// (`\\?\C:\`) and paths under one of `roots` pass.
pub fn is_network_path(raw: &str, roots: &[&Path]) -> bool {
    let raw = raw.trim();
    let mut chars = raw.chars();
    let is_sep = |c: Option<char>| matches!(c, Some('\\' | '/'));
    if !(is_sep(chars.next()) && is_sep(chars.next())) {
        return false;
    }
    let normalize = |text: &str| {
        let text = text.replace('/', "\\");
        // canonicalize writes a share as \\?\UNC\host\share.
        let text = match text.strip_prefix(r"\\?\UNC\") {
            Some(rest) => format!(r"\\{rest}"),
            None => text,
        };
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text
        }
    };
    let candidate = normalize(raw);
    if let Some(rest) = candidate.strip_prefix(r"\\?\") {
        if rest.as_bytes().get(1) == Some(&b':') {
            return false;
        }
    }
    !roots.iter().any(|root| {
        let root = normalize(&root.to_string_lossy());
        let root = root.trim_end_matches('\\');
        root.starts_with(r"\\")
            && (candidate == root || candidate.starts_with(&format!("{root}\\")))
    })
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
    fn canonical_paths_have_no_verbatim_prefix() {
        let path = canonicalize(std::env::temp_dir()).unwrap();
        assert!(
            !path.to_string_lossy().starts_with(r"\\?\"),
            "{}",
            path.display()
        );
    }

    #[test]
    fn stays_inside_workspace() {
        let tmp = std::env::temp_dir().join(format!("agion-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let guard = PathGuard::new(&tmp, false);
        let inside = guard.resolve("notes/todo.txt").unwrap();
        assert!(inside.path.starts_with(canonicalize(&tmp).unwrap()));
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
        let elsewhere = tempfile::tempdir().unwrap();
        assert!(guard.resolve(&elsewhere.path().to_string_lossy()).is_ok());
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
    fn refuses_network_paths_before_touching_them() {
        let workspace = tempfile::tempdir().unwrap();
        let guard = PathGuard::new(workspace.path(), true);
        for raw in [
            r"\\evil.example\s\x",
            r"\\host@SSL\x",
            "//host/share/x",
            r"\\?\UNC\host\s",
            "~///evil.example/s/x",
        ] {
            assert!(guard.resolve(raw).unwrap_err().contains("réseau"), "{raw}");
        }
        assert!(!is_network_path(r"\\?\C:\Users\x", &[]));
        let share = Path::new(r"\\?\UNC\srv\share\ws");
        assert!(!is_network_path(r"\\srv\share\ws\a.txt", &[share]));
        assert!(is_network_path(r"\\srv\share\wsx\a.txt", &[share]));
    }

    #[test]
    fn explicit_extra_root_is_allowed() {
        let workspace = tempfile::tempdir().unwrap();
        let extra = tempfile::tempdir().unwrap();
        std::fs::write(extra.path().join("ok.txt"), "x").unwrap();
        let guard =
            PathGuard::new(workspace.path(), false).allow_paths([extra.path().to_path_buf()]);
        assert!(guard
            .resolve(&extra.path().join("ok.txt").to_string_lossy())
            .is_ok());
    }

    #[test]
    fn no_tool_opens_the_keys_of_agion() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["vault.key", "access.key", "config.json"] {
            std::fs::write(dir.path().join(name), "secret").unwrap();
        }
        let guard = PathGuard::new(dir.path(), true);
        // A project with a file of that name.
        assert!(guard.resolve("access.key").is_ok());
        std::fs::create_dir(dir.path().join("sessions")).unwrap();
        assert!(guard.resolve("access.key").is_err());
        assert!(guard.resolve("sessions/../vault.key").is_err());
        assert!(guard.resolve("config.json").is_ok());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("vault.key"), dir.path().join("lien"))
                .unwrap();
            assert!(guard.resolve("lien").is_err());
        }
    }
}
