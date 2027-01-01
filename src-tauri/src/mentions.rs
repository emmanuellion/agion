//! `@chemin` in a message: the file goes along with it, as it was when sent.
//! Kept in the meta of the message, so the server's cache holds afterwards.

use crate::security::PathGuard;

/// Files joined to one message, and what each may weigh.
const FILES: usize = 8;
const CHARS: usize = 40_000;
const FOLDER_ROWS: usize = 200;

/// Paths written after an `@`: `@src/main.rs`, or `@"mon dossier/a.txt"`.
fn paths(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut before = ' ';
    for (at, letter) in text.char_indices() {
        // An address (moi@site.fr) is not a mention.
        let starts =
            letter == '@' && (before.is_whitespace() || matches!(before, '(' | '\'' | '«'));
        before = letter;
        if !starts {
            continue;
        }
        let rest = &text[at + 1..];
        let path = match rest.strip_prefix('"') {
            Some(quoted) => quoted.split(['"', '\n']).next(),
            None => rest.split_whitespace().next(),
        };
        if let Some(path) =
            path.filter(|path| !path.is_empty() && !found.iter().any(|known| known == path))
        {
            found.push(path.to_string());
        }
    }
    found
}

/// The files a message names, for the model. None when it names none that exists.
pub fn expand(text: &str, guard: &PathGuard) -> Option<String> {
    let mut out = String::new();
    let mut count = 0;
    for written in paths(text) {
        // « regarde @a.txt, puis… »: the comma is not part of the name.
        let bare = written.trim_end_matches([',', '.', ';', ':', ')', '?', '!', '\'', '»']);
        let there = |raw: &str| {
            guard
                .resolve(raw)
                .ok()
                .map(|found| found.path)
                .filter(|path| path.exists())
        };
        let Some(path) = there(&written).or_else(|| there(bare)) else {
            continue;
        };
        if count == FILES {
            out.push_str(
                "\n(Les fichiers cités ensuite ne sont pas joints : lis-les avec tes outils.)",
            );
            break;
        }
        count += 1;
        out.push_str(&format!(
            "\n\n## {}\n{}",
            guard.pretty(&path),
            content(&path)
        ));
    }
    (count > 0).then(|| format!("\n\n[Fichiers cités par l'utilisateur, tels qu'ils étaient à l'envoi du message.]{out}"))
}

fn content(path: &std::path::Path) -> String {
    use std::io::Read;
    if path.is_dir() {
        let Ok(read) = std::fs::read_dir(path) else {
            return "(dossier illisible)".into();
        };
        let mut names: Vec<String> = read
            .flatten()
            .map(|entry| {
                let folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                format!(
                    "{}{}",
                    entry.file_name().to_string_lossy(),
                    if folder { "/" } else { "" }
                )
            })
            .collect();
        names.sort();
        names.truncate(FOLDER_ROWS);
        return format!("Dossier :\n{}", names.join("\n"));
    }
    let mut bytes = Vec::new();
    // Four bytes a character at most: never the whole of a huge file.
    let read = std::fs::File::open(path)
        .and_then(|file| file.take(CHARS as u64 * 4).read_to_end(&mut bytes));
    if read.is_err() {
        return "(fichier illisible)".into();
    }
    if bytes.contains(&0) {
        return "(fichier binaire : lis-le avec l'outil adapté)".into();
    }
    let whole = std::fs::metadata(path).is_ok_and(|meta| meta.len() <= bytes.len() as u64);
    let (text, cut) = crate::tools::truncate_chars(&String::from_utf8_lossy(&bytes), CHARS);
    let more = if cut || !whole {
        "\n(La suite n'est pas jointe : lis-la avec read_file.)"
    } else {
        ""
    };
    format!("<contenu>\n{text}\n</contenu>{more}")
}

/// Files and folders whose path holds the letters of `query`, best first, for
/// the menu of the message box.
pub fn search(root: &std::path::Path, query: &str) -> Vec<String> {
    const ROWS: usize = 12;
    // shortcut: the first files of a huge folder only; keep an index if one is not found.
    const SEEN: usize = 40_000;
    let query = query.to_lowercase().replace('\\', "/");
    let (mut found, mut seen) = (Vec::new(), 0);
    crate::tools::files::walk_entries(root, usize::MAX, |entry| {
        seen += 1;
        if let Ok(inside) = entry.path().strip_prefix(root) {
            let mut path = inside.to_string_lossy().replace('\\', "/");
            if entry.file_type().is_dir() {
                path.push('/');
            }
            if let Some(rank) = rank(&path.to_lowercase(), &query) {
                found.push((rank, path.len(), path));
            }
        }
        seen < SEEN
    });
    found.sort();
    found
        .into_iter()
        .take(ROWS)
        .map(|(_, _, path)| path)
        .collect()
}

/// How well a path answers, the lowest first: its name starts with the words,
/// holds them, its folders hold them, its letters follow in order.
fn rank(path: &str, query: &str) -> Option<u8> {
    let name = path
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path);
    if name.starts_with(query) {
        return Some(0);
    }
    if name.contains(query) {
        return Some(1);
    }
    if path.contains(query) {
        return Some(2);
    }
    let mut letters = path.chars();
    query
        .chars()
        .all(|wanted| letters.any(|letter| letter == wanted))
        .then_some(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_file_goes_with_the_message() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("mon dossier")).unwrap();
        std::fs::write(dir.path().join("a.txt"), "bonjour").unwrap();
        std::fs::write(dir.path().join("mon dossier/b.txt"), "é".repeat(CHARS + 5)).unwrap();
        std::fs::write(dir.path().join("c.bin"), [1u8, 0, 2]).unwrap();
        let guard = PathGuard::new(dir.path(), false);

        let told = expand(
            "Regarde @a.txt, puis @\"mon dossier/b.txt\" et @c.bin",
            &guard,
        )
        .unwrap();
        assert!(told.contains("## a.txt\n<contenu>\nbonjour"), "{told}");
        assert!(told.contains("La suite n'est pas jointe") && told.contains("fichier binaire"));
        assert!(expand("Voir @\"mon dossier\"", &guard)
            .unwrap()
            .contains("b.txt"));
        for text in ["moi@a.txt", "@media print", "rien", "@../ailleurs.txt"] {
            assert!(expand(text, &guard).is_none(), "{text}");
        }
    }

    #[test]
    fn the_search_puts_the_name_before_the_folders() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["app/chat", "node_modules/app"] {
            std::fs::create_dir_all(dir.path().join(folder)).unwrap();
        }
        for file in ["app/chat/z.ts", "App.tsx", "node_modules/app/app.js"] {
            std::fs::write(dir.path().join(file), "").unwrap();
        }
        assert_eq!(
            search(dir.path(), "app"),
            ["app/", "App.tsx", "app/chat/", "app/chat/z.ts"]
        );
        assert_eq!(search(dir.path(), "zts"), ["app/chat/z.ts"]);
    }
}
