"""Extract plain text from a PDF or Office file. Prints one JSON object."""
import json
import sys


def parse_range(spec, total):
    if not spec:
        return list(range(total))
    wanted = set()
    for part in str(spec).replace(" ", "").split(","):
        if not part:
            continue
        first, _, last = part.partition("-")
        start = int(first)
        end = int(last) if last else start
        wanted.update(range(start - 1, end))
    return [index for index in sorted(wanted) if 0 <= index < total]


def read_pdf(path, spec):
    import fitz

    with fitz.open(path) as doc:
        total = doc.page_count
        parts = [(f"Page {i + 1}", doc[i].get_text("text")) for i in parse_range(spec, total)]
    return "pages", total, parts


def read_docx(path, _spec):
    from docx import Document

    doc = Document(path)
    lines = []
    for paragraph in doc.paragraphs:
        text = paragraph.text.strip()
        if not text:
            continue
        style = (paragraph.style.name or "").lower()
        if style.startswith("heading") or style.startswith("titre"):
            level = "".join(c for c in style if c.isdigit()) or "1"
            text = "#" * int(level) + " " + text
        lines.append(text)
    for table in doc.tables:
        lines.append("")
        for row in table.rows:
            lines.append(" | ".join(cell.text.strip() for cell in row.cells))
    return "sections", 1, [("Document", "\n".join(lines))]


def read_xlsx(path, spec):
    from openpyxl import load_workbook

    book = load_workbook(path, read_only=True, data_only=False)
    sheets = book.worksheets
    parts = []
    for index in parse_range(spec, len(sheets)):
        sheet = sheets[index]
        rows = []
        for row in sheet.iter_rows(values_only=True):
            if any(cell is not None for cell in row):
                rows.append("\t".join("" if cell is None else str(cell) for cell in row))
            if len(rows) >= 2000:
                rows.append("[lignes suivantes omises]")
                break
        parts.append((f"Feuille {sheet.title}", "\n".join(rows)))
    return "sheets", len(sheets), parts


def read_pptx(path, spec):
    from pptx import Presentation

    slides = list(Presentation(path).slides)
    parts = []
    for index in parse_range(spec, len(slides)):
        texts = []
        for shape in slides[index].shapes:
            if shape.has_text_frame:
                text = shape.text_frame.text.strip()
                if text:
                    texts.append(text)
        if slides[index].has_notes_slide:
            notes = slides[index].notes_slide.notes_text_frame.text.strip()
            if notes:
                texts.append("Notes : " + notes)
        parts.append((f"Diapositive {index + 1}", "\n".join(texts)))
    return "slides", len(slides), parts


READERS = {"pdf": read_pdf, "docx": read_docx, "xlsx": read_xlsx, "xlsm": read_xlsx, "pptx": read_pptx}


def main():
    request = json.loads(sys.stdin.read())
    path = request["path"]
    extension = path.rsplit(".", 1)[-1].lower()
    reader = READERS.get(extension)
    if reader is None:
        raise ValueError(f"format .{extension} non pris en charge (pdf, docx, xlsx, pptx)")
    unit, total, parts = reader(path, request.get("pages"))
    text = "\n\n".join(f"[{label}]\n{body.strip()}" for label, body in parts)
    limit = int(request["max_chars"])
    print(json.dumps({
        "unit": unit,
        "total": total,
        "returned": len(parts),
        "characters": len(text),
        "truncated": len(text) > limit,
        "content": text[:limit],
    }, ensure_ascii=False))


try:
    main()
except Exception as error:  # the caller reports the message to the model
    print(json.dumps({"error": f"{type(error).__name__}: {error}"}, ensure_ascii=False))
