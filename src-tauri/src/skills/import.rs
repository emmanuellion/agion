//! Skills the other agents of this computer have: found in their folders, then
//! copied into Agion's with the files they come with. The originals are only read.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::{clean_id, folder_for, list, save, skills_dir, source_file, Skill};

/// Agents whose folder does not say their name.
const NAMES: [(&str, &str); 14] = [
    (".agents", "Commun à plusieurs agents"),
    (".config/agents", "Commun à plusieurs agents"),
    (".codeium/windsurf", "Windsurf"),
    (".codex", "Codex"),
    (".commandcode", "Command Code"),
    (".config/goose", "Goose"),
    (".config/opencode", "OpenCode"),
    (".copilot", "GitHub Copilot"),
    (".cursor", "Cursor"),
    (".dsh", "DeepSeek Harness"),
    (".factory", "Droid"),
    (".gemini", "Gemini CLI"),
    (".gemini/config", "Antigravity"),
    (".snowflake/cortex", "Cortex Code"),
];

/// An agent, or one account of it, and its skills.
#[derive(Debug, Serialize)]
pub struct Source {
    pub name: String,
    pub folder: String,
    pub skills: Vec<Found>,
}

#[derive(Debug, Serialize)]
pub struct Found {
    pub name: String,
    pub description: String,
    /// Its folder, links followed: what `import` takes.
    pub path: String,
    /// Agion has it already, from there or the same from elsewhere.
    pub imported: bool,
    #[serde(skip)]
    instructions: String,
}

/// Every agent of this computer that has skills, Claude Code first.
pub fn sources(data_dir: &Path) -> Vec<Source> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let accounts = crate::agent::claude_code::import::accounts()
        .into_iter()
        .map(|folder| {
            if folder.is_empty() {
                home.join(".claude")
            } else {
                folder.into()
            }
        })
        .collect::<Vec<PathBuf>>();
    sources_in(&home, &accounts, data_dir)
}

fn sources_in(home: &Path, accounts: &[PathBuf], data_dir: &Path) -> Vec<Source> {
    let mine: Vec<(Skill, String)> = list(data_dir)
        .into_iter()
        .filter_map(|skill| {
            let source = std::fs::read_to_string(source_file(data_dir, &skill.id)).ok()?;
            Some((skill, source))
        })
        .collect();
    let mut folders: Vec<(String, PathBuf)> = accounts
        .iter()
        .map(|folder| ("Claude Code".to_string(), folder.clone()))
        .collect();
    folders.extend(
        others(home)
            .into_iter()
            .filter(|(_, folder)| !accounts.contains(folder)),
    );
    folders
        .into_iter()
        .map(|(name, folder)| {
            let mut skills: Vec<Found> = Vec::new();
            for found in roots(&folder).iter().flat_map(|root| skills_under(root)) {
                // An account may hold one twice: its own, and that of a plugin.
                if !skills.iter().any(|known| known.name == found.name) {
                    skills.push(found);
                }
            }
            for found in &mut skills {
                found.imported = mine.iter().any(|(skill, source)| {
                    *source == found.path
                        || skill.name == found.name && skill.instructions == found.instructions
                });
            }
            skills.sort_by_key(|found| found.name.to_lowercase());
            let folder = folder
                .strip_prefix(home)
                .map_or(folder.display().to_string(), |inner| {
                    Path::new("~").join(inner).display().to_string()
                });
            Source {
                name,
                folder,
                skills,
            }
        })
        .filter(|source| !source.skills.is_empty())
        .collect()
}

fn children(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

/// `~/.agent` and `~/.config/agent`, known or not, when they hold `skills`.
fn others(home: &Path) -> Vec<(String, PathBuf)> {
    let hidden = |path: &PathBuf| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with('.'))
    };
    let nested = NAMES.iter().map(|(folder, _)| home.join(folder));
    let mut seen = HashSet::new();
    children(home)
        .into_iter()
        .filter(hidden)
        .chain(children(&home.join(".config")))
        .chain(nested)
        .filter(|folder| folder.join("skills").is_dir() && seen.insert(folder.clone()))
        .map(|folder| {
            let known = NAMES
                .iter()
                .find(|(inner, _)| home.join(inner) == folder)
                .map(|(_, name)| name.to_string());
            let name = known.unwrap_or_else(|| {
                folder
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .trim_start_matches('.')
                    .to_string()
            });
            (name, folder)
        })
        .collect()
}

/// Where an agent keeps skills: its own, then those of the plugins of Claude Code.
fn roots(folder: &Path) -> Vec<PathBuf> {
    let plugins = folder.join("plugins");
    let mut roots = vec![folder.join("skills"), plugins.join("synced")];
    let installed =
        std::fs::read_to_string(plugins.join("installed_plugins.json")).unwrap_or_default();
    let installed: serde_json::Value = serde_json::from_str(&installed).unwrap_or_default();
    let versions = installed["plugins"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, versions)| versions.as_array())
        .flatten();
    roots.extend(
        versions
            .filter_map(|version| version["installPath"].as_str())
            .map(|path| Path::new(path).join("skills")),
    );
    roots
}

/// The folders with a SKILL.md under this one, links followed. Hidden ones hold
/// what an agent deleted or ships for itself.
fn skills_under(root: &Path) -> Vec<Found> {
    let mut found = Vec::new();
    let mut walk = walkdir::WalkDir::new(root)
        .min_depth(1)
        .max_depth(5)
        .follow_links(true)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0
                || entry.file_type().is_dir() && !name.starts_with('.') && name != "node_modules"
        });
    while let Some(entry) = walk.next() {
        let Ok(entry) = entry else { continue };
        if entry.path().join("SKILL.md").is_file() {
            walk.skip_current_dir();
            found.extend(read(entry.path()));
        }
    }
    found
}

fn read(folder: &Path) -> Option<Found> {
    let (fields, instructions) =
        crate::plugins::front_matter(&crate::plugins::read_text(&folder.join("SKILL.md"))?);
    let field = |name: &str| {
        fields
            .get(name)
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
    };
    if instructions.is_empty() {
        return None;
    }
    Some(Found {
        name: field("name").or_else(|| Some(folder.file_name()?.to_string_lossy().to_string()))?,
        description: field("description").unwrap_or_default(),
        path: crate::security::canonicalize(folder)
            .ok()?
            .display()
            .to_string(),
        imported: false,
        instructions,
    })
}

/// Copies one of the skills `sources` gave, switched off.
pub fn import(data_dir: &Path, path: &str) -> Result<Skill, String> {
    copy_in(data_dir, sources(data_dir), path)
}

fn copy_in(data_dir: &Path, sources: Vec<Source>, path: &str) -> Result<Skill, String> {
    let found = sources
        .into_iter()
        .flat_map(|source| source.skills)
        .find(|found| found.path == path)
        .ok_or("ce skill n'est plus sur l'ordinateur")?;
    if found.imported {
        return Err(format!("« {} » est déjà importé", found.name));
    }
    // Another of that name stays as it is, one of Agion's own included.
    let taken: Vec<String> = list(data_dir).into_iter().map(|skill| skill.id).collect();
    let base = clean_id(&found.name);
    let id = std::iter::once(base.clone())
        .chain((2..).map(|n| format!("{base}-{n}")))
        .find(|id| !taken.contains(id))
        .unwrap_or(base);
    let skill = Skill {
        id,
        name: found.name,
        description: found.description,
        instructions: found.instructions,
        builtin: false,
    };
    // Saved first: it checks the name and the length.
    let skill = save(data_dir, skill)?;
    let staging = skills_dir(data_dir).join(format!("_{}", uuid::Uuid::new_v4()));
    let folder = folder_for(data_dir, &skill.id);
    let copied = crate::plugins::copy(Path::new(path), &staging)
        .and_then(|()| {
            if folder.exists() {
                crate::plugins::remove_dir(&folder).map_err(|e| e.to_string())
            } else {
                Ok(())
            }
        })
        .and_then(|()| std::fs::rename(&staging, &folder).map_err(|e| e.to_string()))
        .and_then(|()| {
            std::fs::write(source_file(data_dir, &skill.id), path).map_err(|e| e.to_string())
        });
    if let Err(error) = copied {
        let _ = crate::plugins::remove_dir(&staging);
        let _ = super::delete(data_dir, &skill.id);
        return Err(error);
    }
    Ok(skill)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn skill(folder: PathBuf, name: &str, text: &str) {
        std::fs::create_dir_all(folder.join("scripts")).unwrap();
        std::fs::write(
            folder.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: Pour {name}\n---\n{text}"),
        )
        .unwrap();
        std::fs::write(folder.join("scripts/fait.py"), "print(1)").unwrap();
    }

    fn names(source: &Source) -> Vec<&str> {
        source
            .skills
            .iter()
            .map(|found| found.name.as_str())
            .collect()
    }

    #[test]
    fn the_skills_of_every_agent_are_found() {
        let (home, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let at = |path: &str| home.path().join(path);
        skill(at(".claude/skills/pdf"), "pdf", "Lis.");
        skill(at(".claude/skills/synced/compte/docx"), "docx", "Écris.");
        skill(at(".claude/skills/.trash/vieux"), "vieux", "Rien.");
        skill(
            at(".claude/plugins/synced/compte/design/skills/design"),
            "design",
            "Dessine.",
        );
        skill(at("ailleurs/skills/revue"), "revue", "Relis.");
        let installed = json!({"plugins": {"revue@x": [{"installPath": at("ailleurs")}]}});
        std::fs::write(
            at(".claude/plugins/installed_plugins.json"),
            installed.to_string(),
        )
        .unwrap();
        skill(at(".claude-perso/skills/perso"), "perso", "À moi.");
        skill(at(".codex/skills/tests"), "tests", "Teste.");
        skill(at(".codex/skills/.system/interne"), "interne", "Non.");
        skill(at(".config/opencode/skills/build"), "build", "Construis.");
        skill(at(".nouveau/skills/a"), "a", "A.");
        std::fs::create_dir_all(at(".vide/skills")).unwrap();

        let accounts = [at(".claude"), at(".claude-perso")];
        let found = sources_in(home.path(), &accounts, data.path());
        let told: Vec<_> = found
            .iter()
            .map(|source| (source.name.as_str(), names(source)))
            .collect();
        assert_eq!(
            told,
            [
                ("Claude Code", vec!["design", "docx", "pdf", "revue"]),
                ("Claude Code", vec!["perso"]),
                ("Codex", vec!["tests"]),
                ("nouveau", vec!["a"]),
                ("OpenCode", vec!["build"]),
            ]
        );
        assert_eq!(
            Path::new(&found[1].folder),
            Path::new("~").join(".claude-perso")
        );
    }

    #[test]
    fn a_skill_comes_with_its_files_and_leaves_with_them() {
        let (home, data) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let at = |path: &str| home.path().join(path);
        skill(
            at(".codex/skills/revue"),
            "Code Review",
            "Lance ${CLAUDE_SKILL_DIR}/scripts/fait.py.",
        );
        skill(at(".cursor/skills/revue"), "Code Review", "Autrement.");
        skill(at(".copie/skills/revue"), "Code Review", "Autrement.");
        let all = || sources_in(home.path(), &[], data.path());
        let path = |name: &str| {
            all()
                .iter()
                .find(|source| source.name == name)
                .unwrap()
                .skills[0]
                .path
                .clone()
        };
        let done = || {
            all()
                .iter()
                .map(|source| (source.name.clone(), source.skills[0].imported))
                .collect::<Vec<_>>()
        };

        // Agion ships a « code-review »: it is not replaced.
        let first = copy_in(data.path(), all(), &path("Codex")).unwrap();
        assert_eq!(first.id, "code-review-2");
        assert_eq!(
            copy_in(data.path(), all(), &path("Cursor")).unwrap().id,
            "code-review-3"
        );
        // The same one, held by two agents, is there once.
        assert!(done().iter().all(|(_, imported)| *imported), "{:?}", done());
        assert!(copy_in(data.path(), all(), &path("copie")).is_err());
        assert!(copy_in(data.path(), all(), &home.path().display().to_string()).is_err());

        // Short, but its files are only reached through load_skill.
        let ids = [first.id.clone()];
        assert!(super::super::has_long(data.path(), &ids));
        let mut ctx = crate::tools::test_context(data.path());
        ctx.skills = ids.to_vec();
        let loaded = super::super::load(&ctx, &json!({"name": first.id})).unwrap();
        assert_eq!(loaded["files"], json!(["scripts/fait.py"]));
        let folder = loaded["folder"].as_str().unwrap();
        assert!(
            loaded["instructions"].as_str().unwrap().contains(folder),
            "{loaded}"
        );
        let file = super::super::load(&ctx, &json!({"name": first.id, "file": "scripts/fait.py"}))
            .unwrap();
        assert_eq!(file["content"], "print(1)");
        assert!(super::super::load(
            &ctx,
            &json!({"name": first.id, "file": "../code-review-3.json"})
        )
        .is_err());
        // Claude Code has no load_skill: it gets the text itself.
        let told =
            super::super::expand_whole(data.path(), &ids, "/code-review-2 ce fichier").unwrap();
        assert!(
            told.contains("ce fichier")
                && told.contains("Lance ")
                && told.contains(folder)
                && !told.contains("load_skill"),
            "{told}"
        );

        super::super::delete(data.path(), &first.id).unwrap();
        assert!(!Path::new(folder).exists());
        assert!(at(".codex/skills/revue/SKILL.md").is_file());
        assert_eq!(done().iter().filter(|(_, imported)| *imported).count(), 2);
        // Nothing named: nothing deleted.
        super::super::delete(data.path(), " ").unwrap();
        assert!(folder_for(data.path(), "code-review-3").is_dir());
    }
}
