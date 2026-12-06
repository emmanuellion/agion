import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from html.parser import HTMLParser
from pathlib import Path


def emit(payload):
    print("AGION_JSON:" + json.dumps(payload, ensure_ascii=False))


def add_check(checks, label, ok, detail=""):
    checks.append({"label": label, "ok": bool(ok), "detail": str(detail)})


def run(cmd, timeout=90, cwd=None):
    try:
        return subprocess.run(
            cmd,
            cwd=str(cwd) if cwd else None,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=timeout,
        )
    except Exception as error:
        return None


def find_chrome():
    candidates = []
    if sys.platform == "darwin":
        candidates = [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
        ]
    elif sys.platform.startswith("win"):
        for root in (os.environ.get("PROGRAMFILES"), os.environ.get("PROGRAMFILES(X86)"), os.environ.get("LOCALAPPDATA")):
            if not root:
                continue
            candidates.extend([
                str(Path(root) / "Google/Chrome/Application/chrome.exe"),
                str(Path(root) / "Microsoft/Edge/Application/msedge.exe"),
            ])
    else:
        for name in ("google-chrome", "chromium", "chromium-browser", "microsoft-edge"):
            found = shutil.which(name)
            if found:
                candidates.append(found)
    for candidate in candidates:
        if candidate and Path(candidate).exists():
            return candidate
    return shutil.which("chrome") or shutil.which("google-chrome") or shutil.which("chromium")


def find_soffice():
    candidates = [
        shutil.which("soffice"),
        shutil.which("libreoffice"),
        "/Applications/LibreOffice.app/Contents/MacOS/soffice",
        r"C:\Program Files\LibreOffice\program\soffice.exe",
        r"C:\Program Files (x86)\LibreOffice\program\soffice.exe",
    ]
    for candidate in candidates:
        if candidate and Path(candidate).exists():
            return candidate
    return None


def find_qlmanage():
    if sys.platform != "darwin":
        return None
    candidate = "/usr/bin/qlmanage"
    return candidate if Path(candidate).exists() else None


def pdf_pages(pdf_path, out_dir, max_pages):
    try:
        import fitz
    except Exception:
        return [], "PyMuPDF absent"
    try:
        document = fitz.open(str(pdf_path))
    except Exception as error:
        return [], str(error)
    previews = []
    for index in range(min(document.page_count, max_pages)):
        page = document[index]
        pix = page.get_pixmap(matrix=fitz.Matrix(1.5, 1.5), alpha=False)
        output = Path(out_dir) / f"page-{index + 1}.png"
        pix.save(str(output))
        previews.append({"path": str(output), "label": f"Page {index + 1}"})
    return previews, None


def chrome_print(html_path, out_dir):
    chrome = find_chrome()
    if not chrome:
        return None, "Chrome/Edge introuvable"
    pdf_path = Path(out_dir) / "render.pdf"
    result = run([
        chrome,
        "--headless",
        "--disable-gpu",
        # The page is untrusted: a dead proxy fails every remote and loopback fetch, file:// still loads.
        "--proxy-server=http://127.0.0.1:9",
        "--proxy-bypass-list=<-loopback>",
        "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
        "--no-pdf-header-footer",
        "--virtual-time-budget=3000",
        f"--print-to-pdf={pdf_path}",
        Path(html_path).resolve().as_uri(),
    ], timeout=90)
    if result is None or not pdf_path.exists() or pdf_path.stat().st_size == 0:
        return None, "Chrome n'a pas produit de PDF"
    return pdf_path, None


def quicklook(path, out_dir):
    qlmanage = find_qlmanage()
    if not qlmanage:
        return [], "QuickLook indisponible"
    target = Path(out_dir) / "quicklook"
    target.mkdir(exist_ok=True)
    result = run([qlmanage, "-t", "-s", "1400", "-o", str(target), str(path)], timeout=60)
    images = sorted(target.glob("*.png"), key=lambda p: p.stat().st_mtime, reverse=True)
    if result is None or not images:
        return [], "QuickLook n'a pas produit d'aperçu"
    image = images[0]
    output = Path(out_dir) / "preview.png"
    shutil.copyfile(image, output)
    return [{"path": str(output), "label": "Aperçu"}], None


def html_document(title, body):
    return f"""<!doctype html>
<html lang="fr"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{html.escape(str(title))}</title>
<style>
@page {{ margin: 18mm; }}
body {{ font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Arial, sans-serif; color: #1c2430; line-height: 1.55; }}
h1, h2, h3 {{ line-height: 1.2; }}
table {{ border-collapse: collapse; width: 100%; margin: 12px 0; font-size: 11px; }}
th, td {{ border: 1px solid #cbd3de; padding: 4px 6px; text-align: left; vertical-align: top; }}
th {{ background: #eef2f7; }}
.slide {{ border: 1px solid #d5dce5; border-radius: 8px; padding: 20px; margin: 18px 0; page-break-inside: avoid; }}
.slide h2 {{ margin-top: 0; }}
.muted {{ color: #667085; }}
</style></head><body>{body}</body></html>"""


def preview_with_chrome(html, out_dir, max_pages):
    html_path = Path(out_dir) / "preview.html"
    html_path.write_text(html, encoding="utf-8")
    pdf_path, error = chrome_print(html_path, out_dir)
    if not pdf_path:
        return [], None, error
    previews, render_error = pdf_pages(pdf_path, out_dir, max_pages)
    return previews, "chrome", render_error


def office_preview(path, out_dir, max_pages):
    soffice = find_soffice()
    if soffice:
        result = run([soffice, "--headless", "--convert-to", "pdf", "--outdir", str(out_dir), str(path)], timeout=120)
        pdf = Path(out_dir) / (Path(path).stem + ".pdf")
        if result is not None and pdf.exists():
            previews, error = pdf_pages(pdf, out_dir, max_pages)
            if previews:
                return previews, "libreoffice", error

    if find_qlmanage():
        previews, error = quicklook(path, out_dir)
        if previews:
            return previews, "quicklook", error

    suffix = Path(path).suffix.lower()
    body = ""
    title = Path(path).name
    try:
        if suffix == ".docx":
            import mammoth
            with open(path, "rb") as handle:
                result = mammoth.convert_to_html(handle)
            body = result.value
        elif suffix == ".xlsx":
            from openpyxl import load_workbook
            workbook = load_workbook(path, data_only=False, read_only=True)
            parts = []
            for sheet in workbook.worksheets:
                parts.append(f"<h2>{html.escape(str(sheet.title))}</h2><table>")
                for row in sheet.iter_rows(min_row=1, max_row=min(sheet.max_row, 80), max_col=min(sheet.max_column, 16), values_only=True):
                    parts.append("<tr>" + "".join(f"<td>{'' if cell is None else html.escape(str(cell))}</td>" for cell in row) + "</tr>")
                parts.append("</table>")
            body = "".join(parts)
        elif suffix == ".pptx":
            from pptx import Presentation
            presentation = Presentation(path)
            parts = []
            for index, slide in enumerate(presentation.slides, start=1):
                texts = []
                for shape in slide.shapes:
                    if hasattr(shape, "text") and shape.text.strip():
                        texts.append(f"<p>{html.escape(str(shape.text))}</p>")
                parts.append(f"<section class='slide'><h2>Diapositive {index}</h2>{''.join(texts) or '<p class=muted>(vide)</p>'}</section>")
            body = "".join(parts)
    except Exception as error:
        return [], "none", f"conversion HTML impossible : {error}"

    if body:
        previews, renderer, error = preview_with_chrome(html_document(title, body), out_dir, max_pages)
        if previews:
            return previews, renderer, error
        return [], "none", error
    return [], "none", "aucun moteur de rendu disponible"


class LinkParser(HTMLParser):
    def __init__(self):
        super().__init__()
        self.title = ""
        self._in_title = False
        self.images = []
        self.links = []
        self.has_viewport = False

    def handle_starttag(self, tag, attrs):
        values = dict(attrs)
        if tag == "title":
            self._in_title = True
        elif tag == "img":
            self.images.append(values.get("src", ""))
        elif tag == "a":
            self.links.append(values.get("href", ""))
        elif tag == "meta" and values.get("name", "").lower() == "viewport":
            self.has_viewport = True

    def handle_endtag(self, tag):
        if tag == "title":
            self._in_title = False

    def handle_data(self, data):
        if self._in_title:
            self.title += data


def check_html(path, checks):
    parser = LinkParser()
    try:
        parser.feed(Path(path).read_text(encoding="utf-8", errors="replace"))
    except Exception as error:
        add_check(checks, "Lecture HTML", False, str(error))
        return
    add_check(checks, "Titre", bool(parser.title.strip()), parser.title.strip() or "aucun <title>")
    add_check(checks, "Viewport mobile", parser.has_viewport, "meta viewport présent" if parser.has_viewport else "meta viewport absent")
    base = Path(path).parent
    missing_images = []
    for src in parser.images:
        if not src or src.startswith(("http://", "https://", "data:", "//", "#")):
            continue
        if not (base / src).exists():
            missing_images.append(src)
    add_check(checks, "Images locales", not missing_images, f"{len(parser.images)} image(s), manquantes: {', '.join(missing_images[:5])}" if missing_images else f"{len(parser.images)} image(s)")
    missing_links = []
    for href in parser.links:
        if not href or href.startswith(("http://", "https://", "mailto:", "tel:", "#", "//")):
            continue
        if not (base / href).exists():
            missing_links.append(href)
    add_check(checks, "Liens locaux", not missing_links, f"{len(missing_links)} lien(s) manquant(s): {', '.join(missing_links[:5])}" if missing_links else "liens locaux valides")


def check_docx(path, checks):
    try:
        from docx import Document
        document = Document(path)
        paragraphs = [p for p in document.paragraphs if p.text.strip()]
        headings = [p for p in paragraphs if p.style and p.style.name.lower().startswith("heading")]
        text = "\n".join(p.text for p in paragraphs)
        add_check(checks, "Contenu", bool(paragraphs), f"{len(paragraphs)} paragraphe(s), {len(text)} caractère(s)")
        add_check(checks, "Titres", bool(headings), f"{len(headings)} titre(s)")
        add_check(checks, "Tableaux", True, f"{len(document.tables)} tableau(x)")
        add_check(checks, "Images", True, f"{len(document.inline_shapes)} image(s)")
        if not paragraphs and not document.tables and not document.inline_shapes:
            add_check(checks, "Document vide", False, "aucun contenu détecté")
    except Exception as error:
        add_check(checks, "Lecture Word", False, str(error))


def check_xlsx(path, checks):
    try:
        from openpyxl import load_workbook
        workbook = load_workbook(path, data_only=False, read_only=True)
        formulas = 0
        errors = 0
        empty = []
        for sheet in workbook.worksheets:
            if sheet.max_row <= 1 and sheet.max_column <= 1 and sheet["A1"].value is None:
                empty.append(sheet.title)
            for row in sheet.iter_rows():
                for cell in row:
                    if isinstance(cell.value, str):
                        if cell.value.startswith("="):
                            formulas += 1
                        if cell.value in ("#REF!", "#VALUE!", "#DIV/0!", "#NAME?", "#N/A", "#NULL!", "#NUM!"):
                            errors += 1
        add_check(checks, "Feuilles", bool(workbook.worksheets), f"{len(workbook.worksheets)} feuille(s)")
        add_check(checks, "Cellules vides", not empty, "feuilles vides: " + ", ".join(empty) if empty else "aucune feuille vide")
        add_check(checks, "Formules", errors == 0, f"{formulas} formule(s), {errors} erreur(s)")
    except Exception as error:
        add_check(checks, "Lecture Excel", False, str(error))


def check_pptx(path, checks):
    try:
        from pptx import Presentation
        presentation = Presentation(path)
        slides = list(presentation.slides)
        empty = []
        pictures = 0
        for index, slide in enumerate(slides, start=1):
            texts = []
            for shape in slide.shapes:
                if hasattr(shape, "text") and shape.text.strip():
                    texts.append(shape.text.strip())
                if shape.shape_type == 13:
                    pictures += 1
            if not texts:
                empty.append(index)
        add_check(checks, "Diapositives", bool(slides), f"{len(slides)} diapositive(s)")
        add_check(checks, "Diapositives vides", not empty, "vides: " + ", ".join(map(str, empty)) if empty else "aucune")
        add_check(checks, "Images", True, f"{pictures} image(s)")
    except Exception as error:
        add_check(checks, "Lecture PowerPoint", False, str(error))


def check_pdf(path, checks):
    try:
        import fitz
        document = fitz.open(path)
        text = "".join(page.get_text() for page in document)
        add_check(checks, "Pages", document.page_count > 0, f"{document.page_count} page(s)")
        add_check(checks, "Texte extractible", bool(text.strip()), f"{len(text)} caractère(s)")
        add_check(checks, "Chiffrement", not document.is_encrypted, "non chiffré" if not document.is_encrypted else "chiffré")
    except Exception as error:
        add_check(checks, "Lecture PDF", False, str(error))


def main():
    payload = json.loads(sys.argv[1])
    path = Path(payload["path"])
    out_dir = Path(payload["out_dir"])
    max_pages = int(payload.get("max_pages", 4))
    out_dir.mkdir(parents=True, exist_ok=True)

    checks = []
    previews = []
    warnings = []
    renderer = "none"
    suffix = path.suffix.lower()

    add_check(checks, "Fichier", path.is_file(), f"{path.stat().st_size if path.exists() else 0} octet(s)")
    add_check(checks, "Taille", path.exists() and path.stat().st_size > 0, f"{path.stat().st_size if path.exists() else 0} octet(s)")

    if suffix in (".html", ".htm"):
        check_html(path, checks)
        if find_chrome():
            previews, renderer, error = preview_with_chrome(path.read_text(encoding="utf-8", errors="replace"), out_dir, max_pages)
            if not previews and find_qlmanage():
                previews, error = quicklook(path, out_dir)
                renderer = "quicklook" if previews else "none"
        else:
            previews, error = quicklook(path, out_dir) if find_qlmanage() else ([], "Chrome introuvable")
            renderer = "quicklook" if previews else "none"
        if error:
            warnings.append(error)
    elif suffix == ".pdf":
        check_pdf(path, checks)
        previews, error = pdf_pages(path, out_dir, max_pages)
        renderer = "pymupdf" if previews else "none"
        if error:
            warnings.append(error)
    elif suffix in (".docx", ".xlsx", ".pptx"):
        {"docx": check_docx, "xlsx": check_xlsx, "pptx": check_pptx}[suffix[1:]](path, checks)
        previews, renderer, error = office_preview(path, out_dir, max_pages)
        if error:
            warnings.append(error)
    elif suffix in (".png", ".jpg", ".jpeg", ".webp", ".gif"):
        try:
            from PIL import Image
            with Image.open(path) as image:
                add_check(checks, "Dimensions", True, f"{image.width} × {image.height}")
                image.thumbnail((1400, 1400))
                output = out_dir / "preview.png"
                image.convert("RGB").save(output, "PNG")
                previews = [{"path": str(output), "label": "Aperçu"}]
                renderer = "pillow"
        except Exception as error:
            add_check(checks, "Lecture image", False, str(error))
    else:
        add_check(checks, "Format", False, f"format non pris en charge : {suffix}")

    emit({
        "path": str(path),
        "kind": suffix.lstrip(".") or "inconnu",
        "checks": checks,
        "previews": previews,
        "renderer": renderer,
        "warnings": warnings,
    })


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        emit({"error": str(error), "checks": [], "previews": [], "warnings": []})
        sys.exit(1)
