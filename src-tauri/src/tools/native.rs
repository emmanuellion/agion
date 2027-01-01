//! `speed_up`: finds what is slow in a Python script, and puts a native version
//! of one function next to it, only once it has proved to do the same, faster.
//! The proof runs in `native.py`, in the sandbox of `run_python`.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::{opt_str, python, str_arg, str_or, u64_or, ToolContext};

/// First line of what is written: such a file may be replaced.
const MARK: &str = "# Version native écrite par Agion";
/// Overflow stops the program: Python has no limit, and a wrong number would go unseen.
const FLAGS: [&str; 4] = ["-C", "opt-level=3", "-C", "overflow-checks=on"];

/// The folder of one call, gone with it.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn library(name: &str) -> String {
    format!(
        "{}{name}{}",
        std::env::consts::DLL_PREFIX,
        std::env::consts::DLL_SUFFIX
    )
}

fn identifier(name: &str) -> bool {
    !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The whole module: what is checked is, to the letter, what is written.
fn module(script: &str, function: &str, name: &str, rust: bool, code: &str) -> String {
    let mut text = format!("{MARK} : {function}, de {script}.\n");
    if rust {
        let library = library(name);
        let flags = FLAGS.join(" ");
        text.push_str(&format!(
            "# Compilée pour cet ordinateur. Sur un autre système, la refaire avec :\n\
             # rustc --edition 2021 --crate-type cdylib {flags} {name}.rs -o {library}\n\
             from pathlib import Path\n\n\
             LIB = str(Path(__file__).with_name(\"{library}\"))\n\n"
        ));
    }
    text.push_str(code.trim());
    text.push('\n');
    text
}

fn rustc() -> Option<PathBuf> {
    let name = format!("rustc{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|folder| folder.join(&name))
        .find(|file| file.is_file())
}

/// Nothing of the user's is replaced.
fn check_free(file: &Path) -> Result<(), String> {
    match std::fs::read(file) {
        Ok(text) if !text.starts_with(MARK.as_bytes()) => Err(format!(
            "{} existe déjà et ne vient pas d'ici : renomme-le d'abord",
            file.display()
        )),
        _ => Ok(()),
    }
}

pub async fn run(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.python_enabled {
        return Err("l'exécution Python est désactivée dans les réglages".into());
    }
    let action = str_arg(args, "action")?;
    let path = ctx.guard.resolve(&str_arg(args, "path")?)?.path;
    if !path.is_file() || path.extension().is_none_or(|end| end != "py") {
        return Err("path doit être un script .py qui existe".into());
    }
    let cwd = ctx.guard.resolve(&str_or(args, "cwd", "."))?.path;
    if !cwd.is_dir() {
        return Err("le dossier d'exécution n'existe pas".into());
    }
    // Not resolved: the python of a venv is a link, and knows its folder by it.
    let python = opt_str(args, "python").map(|given| ctx.guard.workspace.join(given));
    if let Some(python) = python.as_ref().filter(|python| !python.is_file()) {
        return Err(format!("Python introuvable : {}", python.display()));
    }
    let timeout_secs = u64_or(args, "timeout_secs", 120).clamp(10, 300);

    let folder = Folder(
        crate::sandbox::scratch_dir(&ctx.data_dir).join(format!("native-{}", uuid::Uuid::new_v4())),
    );
    std::fs::create_dir_all(&folder.0).map_err(|e| format!("dossier de travail : {e}"))?;
    let mut request = json!({
        "action": action,
        "path": path,
        "folder": folder.0,
        "timeout_secs": timeout_secs,
    });

    let mut files = Vec::new();
    match action.as_str() {
        "profile" => {
            request["args"] = match &args["args"] {
                Value::Null => json!([]),
                Value::Array(list) if list.iter().all(Value::is_string) => json!(list),
                _ => return Err("args doit être une liste de textes".into()),
            };
        }
        "build" => {
            let function = str_arg(args, "function")?;
            if !identifier(&function) {
                return Err(
                    "function doit être le nom d'une fonction du script, hors classe".into(),
                );
            }
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let stem: String = stem
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            let name = format!("{stem}_{function}_native");
            let rust = opt_str(args, "rust");
            let script = path.file_name().unwrap_or_default().to_string_lossy();
            let text = module(
                &script,
                &function,
                &name,
                rust.is_some(),
                &str_arg(args, "code")?,
            );
            files.push(format!("{name}.py"));
            let write = |file: &str, text: &str| {
                std::fs::write(folder.0.join(file), text)
                    .map_err(|e| format!("écriture impossible : {e}"))
            };
            write(&files[0], &text)?;
            request["rustc"] = Value::Null;
            if let Some(rust) = &rust {
                request["rustc"] = json!(rustc().ok_or(
                    "Rust n'est pas installé sur cet ordinateur (https://rustup.rs). Sans lui, écris la version native avec Numba, si le Python du projet l'a."
                )?);
                files.push(format!("{name}.rs"));
                write(&files[1], rust)?;
                files.push(library(&name));
            }
            let next_to = path.with_file_name(&files[0]);
            check_free(&next_to)?;
            // Without its module, a source of that name is someone else's.
            for file in files[1..].iter().map(|file| path.with_file_name(file)) {
                if file.exists() && !next_to.exists() {
                    return Err(format!(
                        "{} existe déjà et ne vient pas d'ici : renomme-le d'abord",
                        file.display()
                    ));
                }
            }
            let tolerance = args["tolerance"].as_f64().unwrap_or(1e-9);
            if !(0.0..=0.01).contains(&tolerance) {
                return Err("tolerance va de 0 à 0.01".into());
            }
            request["function"] = json!(function);
            request["library"] = json!(library(&name));
            request["name"] = json!(name);
            request["flags"] = json!(FLAGS);
            request["make_input"] = json!(str_arg(args, "make_input")?);
            request["tolerance"] = json!(tolerance);
            request["cases"] = json!(u64_or(args, "cases", 300).clamp(30, 5000));
        }
        _ => return Err("action vaut profile ou build".into()),
    }

    // The code under test may change files: they can be taken back.
    let _watched = ctx.watch(crate::backup::PYTHON);
    // JSON twice: the second time makes a Python text of it.
    let harness = include_str!("native.py").replacen(
        "__REQUEST__",
        &json!(request.to_string()).to_string(),
        1,
    );
    let ended = python::execute(ctx, python, &cwd, &harness, timeout_secs).await;
    let result = std::fs::read(folder.0.join("result.json"))
        .ok()
        .and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let build = action == "build";
    let mut result = match (result, ended) {
        (Some(result), _) => result,
        // It crashed or never ended: the native version is the likeliest one to.
        (None, Err(error)) if build => json!({"accepted": false, "reason": error}),
        (None, Err(error)) => return Err(error),
        (None, Ok(ended)) => {
            let last = super::truncate_chars(ended.stderr.trim(), 2000).0;
            let code = ended
                .code
                .map_or("un signal".into(), |code| code.to_string());
            let reason = format!("le processus s'est arrêté sans réponse ({code}). {last}");
            if !build {
                return Err(reason);
            }
            json!({"accepted": false, "reason": reason})
        }
    };
    if let Some(error) = result["error"].as_str() {
        return Err(error.to_string());
    }
    if build {
        let accepted = result["accepted"] == true;
        if accepted {
            let mut written = Vec::new();
            // The module last: without it, nothing uses the others.
            for file in files.iter().rev() {
                let to = path.with_file_name(file);
                std::fs::copy(folder.0.join(file), &to)
                    .map_err(|e| format!("écriture de {} : {e}", to.display()))?;
                written.push(ctx.guard.pretty(&to));
            }
            result["files"] = json!(written);
        }
        result["hint"] = json!(if accepted {
            "Le script d'origine n'a pas changé : importe la fonction depuis le nouveau module, puis mesure le script entier avant et après."
        } else {
            "Rien n'a été écrit dans le projet."
        });
    }
    Ok(result)
}

#[cfg(test)]
mod tests;
