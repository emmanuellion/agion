//! What is on the user's screen: clipboard, screenshot, text in an image.

use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

use super::{bool_or, str_arg, str_or, u64_or, ToolContext};

const TIMEOUT: Duration = Duration::from_secs(60);

pub fn clipboard(_ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let mut clipboard =
        arboard::Clipboard::new().map_err(|e| format!("presse-papiers indisponible : {e}"))?;
    if str_or(args, "action", "read") == "write" {
        let text = str_arg(args, "text")?;
        let characters = text.chars().count();
        // shortcut: on Linux the text is lost once this handle goes; keep the handle for the app's life if Linux is supported.
        clipboard
            .set_text(text)
            .map_err(|e| format!("copie impossible : {e}"))?;
        return Ok(json!({"copied": characters}));
    }
    match clipboard.get_text() {
        Ok(text) => Ok(json!({"characters": text.chars().count(), "text": text})),
        Err(arboard::Error::ContentNotAvailable) => {
            Err("le presse-papiers ne contient pas de texte".into())
        }
        Err(e) => Err(format!("lecture du presse-papiers impossible : {e}")),
    }
}

pub async fn screenshot(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let file = super::image::new_preview_dir(ctx)?.join("ecran.png");
    let request = json!({"action": "capture", "target": file.to_string_lossy(), "all_screens": bool_or(args, "all_screens", false)});
    let done = super::python::own_script(ctx, include_str!("image_tools.py"), &request, TIMEOUT)
        .await
        .map_err(|error| format!("capture impossible : {error}"))?;
    let next = if ctx.vision {
        "view_image pour la regarder, ou read_image_text pour son texte"
    } else {
        "read_image_text pour lire son texte"
    };
    Ok(json!({
        "path": file.to_string_lossy(),
        "width": done["width"],
        "height": done["height"],
        "previews": [{"path": file.to_string_lossy(), "label": "Capture d'écran"}],
        "note": format!("Passe path à {next}.")
    }))
}

/// Text of an image, or of the pages of a scanned PDF, read by the system.
pub async fn read_text(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let raw = str_arg(args, "path")?;
    let path = match super::image::preview_path(ctx, &raw) {
        Some(path) => path,
        None => ctx.guard.resolve(&raw)?.path,
    };
    let shown = ctx.guard.pretty(&path);
    if !path.is_file() {
        return Err(format!("« {shown} » n'est pas un fichier"));
    }
    if !path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
    {
        let text = recognize(&path).await?;
        return Ok(json!({"path": shown, "characters": text.chars().count(), "text": text}));
    }

    let (first, count) = (
        u64_or(args, "page", 1).max(1),
        u64_or(args, "pages", 3).clamp(1, 10),
    );
    let dir = super::image::new_preview_dir(ctx)?;
    let request = json!({"action": "render", "path": path.to_string_lossy(), "target": dir.to_string_lossy(), "first": first, "count": count});
    let read = async {
        let done =
            super::python::own_script(ctx, include_str!("image_tools.py"), &request, TIMEOUT)
                .await?;
        let mut pages = Vec::new();
        for page in done["files"].as_array().into_iter().flatten() {
            let text = recognize(Path::new(page["file"].as_str().unwrap_or_default())).await?;
            pages.push(json!({"page": page["page"], "text": text}));
        }
        Ok::<_, String>((done["total"].as_u64().unwrap_or(0), pages))
    }
    .await;
    let _ = std::fs::remove_dir_all(&dir);
    let (total, pages) =
        read.map_err(|error| format!("lecture de « {shown} » impossible : {error}"))?;
    if pages.is_empty() {
        return Err(format!(
            "page {first} absente : « {shown} » a {total} page(s)"
        ));
    }
    let next = first + pages.len() as u64;
    let mut value = json!({"path": shown, "total_pages": total, "pages": pages});
    if next <= total {
        value["note"] = json!(format!("Pour la suite, passe page: {next}."));
    }
    Ok(value)
}

#[cfg(windows)]
async fn recognize(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("lecture de l'image impossible : {e}"))?;
    let read = move || -> windows::core::Result<Option<String>> {
        use windows::Graphics::Imaging::{
            BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform,
            ColorManagementMode, ExifOrientationMode,
        };
        use windows::Media::Ocr::OcrEngine;
        use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(&bytes)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
        let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
        // Screen text is small for the engine: doubled when that fits, and a
        // large image shrunk to the engine's limit.
        let largest = width.max(height).max(1);
        let limit = OcrEngine::MaxImageDimension()?;
        let scale = if largest * 2 <= limit.min(5_000) {
            2.0
        } else {
            (f64::from(limit) / f64::from(largest)).min(1.0)
        };
        let transform = BitmapTransform::new()?;
        transform.SetScaledWidth((f64::from(width) * scale) as u32)?;
        transform.SetScaledHeight((f64::from(height) * scale) as u32)?;
        let bitmap = decoder
            .GetSoftwareBitmapTransformedAsync(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Premultiplied,
                &transform,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::DoNotColorManage,
            )?
            .join()?;
        let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() else {
            return Ok(None);
        };
        let mut lines = Vec::new();
        for line in engine.RecognizeAsync(&bitmap)?.join()?.Lines()? {
            lines.push(line.Text()?.to_string());
        }
        Ok(Some(lines.join("\n")))
    };
    tokio::task::spawn_blocking(read)
        .await
        .map_err(|e| format!("lecture interrompue : {e}"))?
        .map_err(|e| format!("image illisible : {}", e.message()))?
        .ok_or_else(|| "aucune langue de reconnaissance de texte n'est installée dans Windows (Paramètres > Heure et langue > Langue)".into())
}

/// Whether this computer can read the text of an image: macOS and Windows do it
/// themselves, Linux needs tesseract.
pub fn reads_text() -> bool {
    cfg!(any(windows, target_os = "macos")) || crate::lsp::find_program("tesseract").is_some()
}

/// Apple's Vision framework through osascript on macOS, tesseract elsewhere.
#[cfg(not(windows))]
async fn recognize(path: &Path) -> Result<String, String> {
    const VISION: &str = r#"ObjC.import("Vision"); ObjC.import("Foundation");
function run(argv) {
  const handler = $.VNImageRequestHandler.alloc.initWithURLOptions($.NSURL.fileURLWithPath(argv[0]), $());
  const request = $.VNRecognizeTextRequest.alloc.init;
  request.usesLanguageCorrection = true;
  if (request.respondsToSelector("setAutomaticallyDetectsLanguage:")) request.automaticallyDetectsLanguage = true;
  const error = Ref();
  if (!handler.performRequestsError($([request]), error)) throw new Error(ObjC.unwrap(error[0].localizedDescription));
  return ObjC.unwrap(request.results).map((item) => ObjC.unwrap(item.topCandidates(1).firstObject.string)).join("\n");
}"#;
    let mut command = if cfg!(target_os = "macos") {
        let mut command = tokio::process::Command::new("osascript");
        command.args(["-l", "JavaScript", "-e", VISION]).arg(path);
        command
    } else {
        let mut command = tokio::process::Command::new("tesseract");
        command.arg(path).arg("stdout");
        command
    };
    let output = tokio::time::timeout(TIMEOUT, command.kill_on_drop(true).output())
        .await
        .map_err(|_| "lecture du texte trop longue".to_string())?
        .map_err(|e| format!("aucun lecteur de texte disponible (tesseract) : {e}"))?;
    if !output.status.success() {
        return Err(super::truncate_chars(String::from_utf8_lossy(&output.stderr).trim(), 400).0);
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    /// A real image, read by the system. Needs the bundled Python to draw it.
    #[tokio::test]
    async fn reads_the_text_of_an_image_and_of_a_scan() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext {
            python_enabled: true,
            ..crate::tools::test_context(dir.path())
        };
        let draw = "import json,sys\nfrom PIL import Image,ImageDraw,ImageFont\nd=json.loads(sys.stdin.read())['d']\ni=Image.new('RGB',(700,160),'white')\nImageDraw.Draw(i).text((20,20),'Facture 4821\\nTotal 95 euros',font=ImageFont.truetype('arial.ttf',28),fill='black')\ni.save(d+'/f.png')\ni.save(d+'/scan.pdf')\nprint('{}')";
        if let Err(error) = super::super::python::own_script(
            &ctx,
            draw,
            &json!({"d": dir.path().to_string_lossy()}),
            TIMEOUT,
        )
        .await
        {
            eprintln!("Pillow absent, test ignoré : {error}");
            return;
        }
        let image = match read_text(&ctx, &json!({"path": "f.png"})).await {
            Err(error) if error.contains("aucune langue") => return,
            image => image.unwrap(),
        };
        assert!(image["text"].as_str().unwrap().contains("4821"), "{image}");
        match read_text(&ctx, &json!({"path": "scan.pdf"})).await {
            Ok(scan) => assert!(
                scan["pages"][0]["text"].as_str().unwrap().contains("4821"),
                "{scan}"
            ),
            Err(error) => assert!(error.contains("No module named"), "{error}"),
        }
        assert!(read_text(&ctx, &json!({"path": "scan.pdf", "page": 9}))
            .await
            .is_err());
        std::fs::write(dir.path().join("faux.png"), "pas une image").unwrap();
        assert!(read_text(&ctx, &json!({"path": "faux.png"})).await.is_err());
        assert!(read_text(&ctx, &json!({"path": "../ailleurs.png"}))
            .await
            .is_err());
    }
}
