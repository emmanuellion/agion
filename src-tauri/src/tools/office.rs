use serde_json::{json, Value};

use super::{str_arg, str_or, ToolContext};

pub async fn create(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let format = str_or(args, "format", "docx").to_ascii_lowercase();
    if !matches!(format.as_str(), "docx" | "xlsx" | "pptx") {
        return Err("format Office invalide (docx, xlsx ou pptx)".into());
    }
    let path = str_arg(args, "path")?;
    let resolved = ctx.guard.resolve(&path)?;
    if resolved.path.is_dir() {
        return Err("la destination est un dossier".into());
    }
    let title = str_or(args, "title", "Document");
    let content = args.get("content").cloned().unwrap_or_else(|| json!({}));
    let code = script(&format, &resolved.path.to_string_lossy(), &title, &content)?;
    let result = super::python::run(
        ctx,
        &json!({
            "code": code,
            "purpose": format!("Créer un fichier {format}"),
            "cwd": ctx.guard.pretty(resolved.path.parent().unwrap_or(&ctx.workspace))
        }),
    )
    .await?;
    if result["success"].as_bool() == Some(false) {
        return Err(format!(
            "création Office impossible : {}",
            result["stderr"].as_str().unwrap_or("erreur Python")
        ));
    }
    Ok(json!({
        "format": format,
        "path": ctx.guard.pretty(&resolved.path),
        "python": result
    }))
}

/// `office_edit`: changes an existing file and leaves the rest as it is.
pub async fn edit(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let resolved = ctx.guard.resolve(&str_arg(args, "path")?)?;
    let shown = ctx.guard.pretty(&resolved.path);
    if !resolved.path.is_file() {
        return Err(format!(
            "« {shown} » n'existe pas : crée-le avec office_create"
        ));
    }
    ctx.backup(&[&resolved.path], "modification Office");
    let mut request = args.clone();
    request["path"] = json!(resolved.path.to_string_lossy());
    let timeout = std::time::Duration::from_secs(120);
    let mut done =
        super::python::own_script(ctx, include_str!("office_edit.py"), &request, timeout)
            .await
            .map_err(|error| format!("« {shown} » n'a pas été modifié : {error}"))?;
    done["path"] = json!(shown);
    Ok(done)
}

/// The Python code that writes the file. A JSON string literal is also a
/// valid Python one: the path and title go in as is; the content goes in as
/// a string holding its JSON text, for json.loads.
fn script(format: &str, path: &str, title: &str, content: &Value) -> Result<String, String> {
    let path_json = serde_json::to_string(path).map_err(|e| e.to_string())?;
    let title_json = serde_json::to_string(title).map_err(|e| e.to_string())?;
    let content_json = serde_json::to_string(&content.to_string()).map_err(|e| e.to_string())?;
    Ok(match format {
        "docx" => format!(
            r#"import json
from docx import Document
path = {path_json}
data = json.loads({content_json})
doc = Document()
doc.add_heading({title_json}, level=0)
for block in data.get("sections", []):
    heading = block.get("heading")
    if heading:
        doc.add_heading(str(heading), level=1)
    for paragraph in block.get("paragraphs", []):
        doc.add_paragraph(str(paragraph))
for paragraph in data.get("paragraphs", []):
    doc.add_paragraph(str(paragraph))
doc.save(path)
print(path)
"#
        ),
        "xlsx" => format!(
            r#"import json
from openpyxl import Workbook
path = {path_json}
data = json.loads({content_json})
wb = Workbook()
wb.remove(wb.active)
for index, sheet in enumerate(data.get("sheets", [])):
    ws = wb.create_sheet(str(sheet.get("name", f"Feuille{{index + 1}}")))
    for row in sheet.get("rows", []):
        ws.append(row)
if not wb.worksheets:
    wb.create_sheet("Feuille1")
wb.save(path)
print(path)
"#
        ),
        _ => format!(
            r#"import json
from pptx import Presentation
from pptx.util import Inches
path = {path_json}
data = json.loads({content_json})
prs = Presentation()
slide = prs.slides.add_slide(prs.slide_layouts[0])
slide.shapes.title.text = {title_json}
for entry in data.get("slides", []):
    slide = prs.slides.add_slide(prs.slide_layouts[1])
    slide.shapes.title.text = str(entry.get("title", "Diapositive"))
    body = slide.placeholders[1]
    body.text = "\n".join(str(item) for item in entry.get("bullets", []))
prs.save(path)
print(path)
"#
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Existing files are changed in place; a refusal leaves them untouched.
    #[tokio::test]
    async fn edits_existing_files_without_rebuilding_them() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext {
            python_enabled: true,
            ..crate::tools::test_context(dir.path())
        };
        // Text split over runs of different formats, a header, a formula, a chart.
        let make = r#"
import json, sys
d = json.loads(sys.stdin.read())["d"]
from docx import Document
doc = Document()
p = doc.add_paragraph("Cher ")
p.add_run("Mon").bold = True
p.add_run("sieur Du").italic = True
p.add_run("pont, merci.")
doc.sections[0].header.paragraphs[0].text = "Devis 2025"
doc.add_table(1, 1).cell(0, 0).text = "Dupont"
doc.save(d + "/a.docx")
from openpyxl import Workbook
from openpyxl.chart import BarChart, Reference
b = Workbook(); s = b.active; s.title = "Ventes"
s.append(["Ville", "Total"]); s.append(["Lyon", 10]); s["C1"] = "=SUM(B2:B9)"; s["B2"].number_format = "0.00"
b.save(d + "/a.xlsx")
c = BarChart(); c.add_data(Reference(s, min_col=2, min_row=1, max_row=2)); s.add_chart(c, "E2")
b.save(d + "/graphique.xlsx")
from pptx import Presentation
deck = Presentation(); slide = deck.slides.add_slide(deck.slide_layouts[0]); slide.shapes.title.text = "Bilan 2025"
deck.save(d + "/a.pptx")
print("{}")
"#;
        let read = r#"
import json, sys
d = json.loads(sys.stdin.read())["d"]
from docx import Document
from openpyxl import load_workbook
from pptx import Presentation
doc = Document(d + "/a.docx"); p = doc.paragraphs[0]
s = load_workbook(d + "/a.xlsx")["Ventes"]
slides = Presentation(d + "/a.pptx").slides
print(json.dumps({"text": p.text, "bold": [r.text for r in p.runs if r.bold], "header": doc.sections[0].header.paragraphs[0].text,
  "table": doc.tables[0].cell(0, 0).text, "last": doc.paragraphs[-1].text, "cells": [[c.value for c in row] for row in s.iter_rows()], "format": s["B2"].number_format,
  "slides": [x.shapes.title.text for x in slides]}))
"#;
        let folder = json!({"d": dir.path().to_string_lossy()});
        let run = |script: &'static str| {
            super::super::python::own_script(
                &ctx,
                script,
                &folder,
                std::time::Duration::from_secs(60),
            )
        };
        if let Err(error) = run(make).await {
            assert!(error.contains("No module named"), "{error}");
            return;
        }
        let change = |args: Value| {
            let ctx = ctx.clone();
            async move { edit(&ctx, &args).await }
        };
        change(json!({"path": "a.docx", "replacements": [{"old": "Monsieur Dupont", "new": "Madame Dupond"}, {"old": "2025", "new": "2026"}, {"old": "Dupont", "new": "Dupond"}], "append": [{"heading": "Suite"}, {"text": "Fin."}]})).await.unwrap();
        change(json!({"path": "a.xlsx", "cells": [{"cell": "B2", "value": 12.5}], "append": [{"sheet": "Ventes", "rows": [["Nîmes", 3]]}]})).await.unwrap();
        change(json!({"path": "a.pptx", "replacements": [{"old": "2025", "new": "2026"}], "append": [{"title": "Suite", "bullets": ["a", "b"]}]})).await.unwrap();
        let after = run(read).await.unwrap();
        assert_eq!(after["text"], "Cher Madame Dupond, merci.");
        assert_eq!(after["bold"], json!(["Madame Dupond"]));
        assert_eq!(
            (&after["header"], &after["table"], &after["last"]),
            (&json!("Devis 2026"), &json!("Dupond"), &json!("Fin."))
        );
        assert_eq!(
            after["cells"],
            json!([
                ["Ville", "Total", "=SUM(B2:B9)"],
                ["Lyon", 12.5, null],
                ["Nîmes", 3, null]
            ])
        );
        assert_eq!(
            (&after["format"], &after["slides"]),
            (&json!("0.00"), &json!(["Bilan 2026", "Suite"]))
        );

        for (file, args, reason) in [
            (
                "a.docx",
                json!({"replacements": [{"old": "Dupond", "new": "X"}, {"old": "absent", "new": "Y"}]}),
                "introuvable",
            ),
            (
                "a.xlsx",
                json!({"cells": [{"sheet": "Rien", "cell": "A1", "value": 1}]}),
                "Ventes",
            ),
            (
                "graphique.xlsx",
                json!({"cells": [{"cell": "A1", "value": 1}]}),
                "graphiques",
            ),
            ("a.pptx", json!({}), "rien à modifier"),
        ] {
            let before = std::fs::read(dir.path().join(file)).unwrap();
            let mut args = args;
            args["path"] = json!(file);
            let error = change(args).await.unwrap_err();
            assert!(error.contains(reason), "{error}");
            assert_eq!(
                std::fs::read(dir.path().join(file)).unwrap(),
                before,
                "{file}"
            );
        }
        assert!(change(json!({"path": "absent.docx"})).await.is_err());
    }

    #[test]
    fn path_title_and_content_reach_python_intact() {
        let path = r#"C:\Users\Émile\Doc "final".docx"#;
        let content =
            json!({"sections": [{"heading": "Intro", "paragraphs": ["a\nb", true, null]}]});
        for format in ["docx", "xlsx", "pptx"] {
            let code = script(format, path, "Titre \"x\"", &content).unwrap();
            assert!(!code.contains("path = json.loads("), "{code}");
            // Run the lines up to the data loading: the office modules may be missing.
            let head: Vec<&str> = code
                .lines()
                .filter(|line| {
                    line.starts_with("import json")
                        || line.starts_with("path =")
                        || line.starts_with("data =")
                })
                .collect();
            let snippet = format!(
                "{}\nprint(json.dumps([path, data], ensure_ascii=True))\n",
                head.join("\n")
            );
            let python = ["python3", "python"].into_iter().find(|name| {
                std::process::Command::new(name)
                    .arg("--version")
                    .output()
                    .is_ok_and(|out| out.status.success())
            });
            let Some(python) = python else {
                assert!(std::env::var_os("CI").is_none(), "Python introuvable en CI");
                eprintln!("Python introuvable : test ignoré");
                return;
            };
            let out = std::process::Command::new(python)
                .args(["-I", "-c", &snippet])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(printed, json!([path, content]));
        }
    }
}
