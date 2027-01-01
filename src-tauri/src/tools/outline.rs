//! `outline`: the declarations of a source file with their line numbers, so
//! the model reads only the part it needs.

use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

use super::{str_arg, ToolContext};
use crate::panics::Held;

const MAX_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SYMBOLS: usize = 400;
const MAX_LINE_CHARS: usize = 140;

/// Names that look like a call followed by a block but are statements.
const KEYWORDS: &[&str] = &[
    "if", "for", "while", "switch", "catch", "return", "else", "do", "try", "with", "foreach",
    "using", "lock", "sizeof", "new", "delete", "throw", "await", "match", "loop", "elif",
];

struct Language {
    /// Lines that declare something.
    pattern: &'static str,
    /// Group 1 of `pattern`, when present, must not be a keyword.
    named: bool,
}

fn language(extension: &str) -> Option<Language> {
    let pattern = match extension {
        "rs" => {
            r#"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:(?:async|const|unsafe|default|extern\s+"[^"]*")\s+)*(?:fn|struct|enum|trait|impl|mod|union|macro_rules!)\b|^\s*(?:pub(?:\([^)]*\))?\s+)?(?:type|const|static)\s+[A-Z_][A-Za-z0-9_]*\s*[:=<]"#
        }
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" | "vue" | "svelte" => {
            return Some(Language {
                pattern: r"^\s*(?:export\s+)?(?:default\s+)?(?:declare\s+)?(?:abstract\s+)?(?:async\s+)?(?:function\*?\s*\w*|class\s+\w+|interface\s+\w+|enum\s+\w+|type\s+\w+[^=]*=|namespace\s+\w+)|^\s*(?:export\s+)?(?:const|let|var)\s+\w+\s*(?::[^=]+)?=\s*(?:async\s+)?(?:function\b|\([^)]*\)\s*(?::[^=]+)?=>|\w+\s*=>)|^\s+(?:(?:public|private|protected|static|readonly|async|override|get|set)\s+)*\*?(\w+)\s*(?:<[^>]*>)?\([^)]*\)\s*(?::\s*[^{]+)?\{\s*$",
                named: true,
            })
        }
        "py" | "pyi" => r"^\s*(?:async\s+)?def\s+\w+|^\s*class\s+\w+",
        "go" => r"^func\s|^type\s+\w+",
        "java" | "cs" | "kt" | "kts" | "scala" | "swift" | "php" | "dart" => {
            return Some(Language {
                pattern: r"^\s*(?:@\w+\s+)*(?:(?:public|private|protected|internal|static|abstract|final|sealed|override|virtual|async|partial|open|data|inline|suspend)\s+)*(?:class|interface|enum|struct|record|object|trait|fun|func|function|def)\s+\w+|^\s+(?:(?:public|private|protected|internal|static|final|abstract|override|virtual|async|synchronized)\s+)+[\w<>\[\],.?\s]+?\s+(\w+)\s*\(",
                named: true,
            })
        }
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" => {
            return Some(Language {
                pattern: r"^\s*(?:typedef\s+)?(?:struct|class|enum|union|namespace)\s+\w+[^;]*$|^[A-Za-z_][\w:<>\*&,\s]*?[\s\*&]+[\*&]*([A-Za-z_][\w:~]*)\s*\([^;]*$",
                named: true,
            })
        }
        "rb" => r"^\s*(?:def|class|module)\s+",
        "lua" => r"^\s*(?:local\s+)?function\s+",
        "sh" | "bash" | "zsh" => {
            r"^\s*(?:function\s+)?[A-Za-z_][\w-]*\s*\(\)\s*\{?|^\s*function\s+\w+"
        }
        "ps1" | "psm1" => r"(?i)^\s*(?:function|filter|class)\s+[\w-]+",
        "md" | "markdown" | "mdx" => r"^#{1,6}\s+\S",
        "css" | "scss" | "less" => r"^[^\s@/][^{;]*\{\s*$|^@(?:media|keyframes|supports|layer)\b",
        "sql" => {
            r"(?i)^\s*create\s+(?:or\s+replace\s+)?(?:table|view|function|procedure|index|trigger|type)\b"
        }
        "toml" => r"^\s*\[\[?[^\]]+\]\]?",
        "yaml" | "yml" => r"^[A-Za-z_][\w-]*\s*:",
        _ => return None,
    };
    Some(Language {
        pattern,
        named: false,
    })
}

fn compiled(pattern: &'static str) -> Regex {
    static CACHE: OnceLock<std::sync::Mutex<std::collections::HashMap<&'static str, Regex>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.held();
    cache
        .entry(pattern)
        .or_insert_with(|| Regex::new(pattern).expect("motif d'outline invalide"))
        .clone()
}

/// Declaration lines of `text`, as « line: text », indentation kept.
pub fn outline_text(text: &str, extension: &str) -> Option<(Vec<String>, usize)> {
    let language = language(extension)?;
    let pattern = compiled(language.pattern);
    let mut found = Vec::new();
    let mut total = 0;
    let mut in_fence = false;
    for (index, line) in text.lines().enumerate() {
        total = index + 1;
        // Markdown: a « # » inside a code block is not a heading.
        if matches!(extension, "md" | "markdown" | "mdx") && line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }
        let Some(caps) = pattern.captures(line) else {
            continue;
        };
        if language.named {
            if let Some(name) = caps.get(1) {
                if KEYWORDS.contains(&name.as_str()) {
                    continue;
                }
            }
        }
        if found.len() == MAX_SYMBOLS {
            break;
        }
        let shown: String = line.trim_end().chars().take(MAX_LINE_CHARS).collect();
        found.push(format!("{}: {shown}", index + 1));
    }
    Some((found, total.max(text.lines().count())))
}

pub fn outline(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let resolved = ctx.guard.resolve(&str_arg(args, "path")?)?;
    let path = &resolved.path;
    if path.is_dir() {
        return Err(
            "outline prend un fichier : liste le dossier avec list_dir ou find_files".into(),
        );
    }
    let meta = std::fs::metadata(path).map_err(|e| format!("fichier introuvable : {e}"))?;
    if meta.len() > MAX_BYTES {
        return Err("fichier trop volumineux (8 Mo maximum)".into());
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("le fichier n'est pas du texte UTF-8 : {e}"))?;
    let (symbols, lines) = outline_text(&text, &extension).ok_or_else(|| {
        format!("type de fichier non pris en charge (.{extension}) : lis-le avec read_file")
    })?;
    let mut value = json!({
        "path": ctx.guard.pretty(path),
        "lines": lines,
        "outline": symbols.join("\n"),
    });
    if symbols.len() == MAX_SYMBOLS {
        value["note"] = json!(format!(
            "Plan limité aux {MAX_SYMBOLS} premières déclarations : lis la suite avec read_file et offset."
        ));
    } else if symbols.is_empty() {
        value["note"] = json!("Aucune déclaration trouvée : lis le fichier avec read_file.");
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str, extension: &str) -> Vec<String> {
        outline_text(text, extension).unwrap().0
    }

    #[test]
    fn rust_declarations_with_their_lines() {
        let found = lines(
            "use std::fs;\n\npub struct Point {\n    x: i32,\n}\n\nimpl Point {\n    pub async fn norm(&self) -> f64 {\n        if self.x > 0 { 1.0 } else { 0.0 }\n    }\n}\nconst MAX: usize = 3;\n",
            "rs",
        );
        assert_eq!(
            found,
            vec![
                "3: pub struct Point {",
                "7: impl Point {",
                "8:     pub async fn norm(&self) -> f64 {",
                "12: const MAX: usize = 3;"
            ]
        );
    }

    #[test]
    fn typescript_functions_classes_and_methods_but_not_statements() {
        let found = lines(
            "import x from 'y';\nexport function App() {\n  if (ok) {\n  }\n}\nexport const total = (a: number) => a + 1;\nclass Store {\n  async load(id: string): Promise<void> {\n    for (const a of b) {\n    }\n  }\n}\ninterface Props { a: string }\n",
            "tsx",
        );
        assert_eq!(
            found,
            vec![
                "2: export function App() {",
                "6: export const total = (a: number) => a + 1;",
                "7: class Store {",
                "8:   async load(id: string): Promise<void> {",
                "13: interface Props { a: string }"
            ]
        );
    }

    #[test]
    fn python_and_markdown_outside_code_blocks() {
        assert_eq!(
            lines(
                "class A:\n    def run(self):\n        pass\n\nasync def main():\n    pass\n",
                "py"
            ),
            vec![
                "1: class A:",
                "2:     def run(self):",
                "5: async def main():"
            ]
        );
        assert_eq!(
            lines(
                "# Titre\ntexte\n```sh\n# commentaire\n```\n## Partie\n",
                "md"
            ),
            vec!["1: # Titre", "6: ## Partie"]
        );
        assert_eq!(
            lines("```\n# commentaire\n```\n# Fin\n", "markdown"),
            vec!["4: # Fin"]
        );
    }

    #[test]
    fn unknown_types_and_folders_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = crate::tools::test_context(dir.path());
        std::fs::write(dir.path().join("photo.bin"), "x").unwrap();
        assert!(outline(&ctx, &json!({"path": "photo.bin"}))
            .unwrap_err()
            .contains("non pris en charge"));
        assert!(outline(&ctx, &json!({"path": "."})).is_err());
        std::fs::write(dir.path().join("a.py"), "def f():\n    return 1\n").unwrap();
        let value = outline(&ctx, &json!({"path": "a.py"})).unwrap();
        assert_eq!(value["outline"], "1: def f():");
        assert_eq!(value["lines"], 2);
    }
}
