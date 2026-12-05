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
            "cwd": ctx.guard.pretty(&resolved.path.parent().unwrap_or(&ctx.workspace))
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

/// The Python code that writes the file. A JSON string literal is also a
/// valid Python one: the path and title go in as is; the content goes in as
/// a string holding its JSON text, for json.loads.
fn script(format: &str, path: &str, title: &str, content: &Value) -> Result<String, String> {
    let path_json = serde_json::to_string(path).map_err(|e| e.to_string())?;
    let title_json = serde_json::to_string(title).map_err(|e| e.to_string())?;
    let content_json =
        serde_json::to_string(&content.to_string()).map_err(|e| e.to_string())?;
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

    #[test]
    fn path_title_and_content_reach_python_intact() {
        let path = r#"C:\Users\Émile\Doc "final".docx"#;
        let content = json!({"sections": [{"heading": "Intro", "paragraphs": ["a\nb", true, null]}]});
        for format in ["docx", "xlsx", "pptx"] {
            let code = script(format, path, "Titre \"x\"", &content).unwrap();
            assert!(!code.contains("path = json.loads("), "{code}");
            // Run the lines up to the data loading: the office modules may be missing.
            let head: Vec<&str> = code
                .lines()
                .filter(|line| line.starts_with("import json") || line.starts_with("path =") || line.starts_with("data ="))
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
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            let printed: Value = serde_json::from_slice(&out.stdout).unwrap();
            assert_eq!(printed, json!([path, content]));
        }
    }
}
