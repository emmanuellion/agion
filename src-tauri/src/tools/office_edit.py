"""Edit an existing Word, Excel or PowerPoint file in place, keeping its layout.

Reads one JSON request on stdin, prints one JSON object. Nothing is written
unless every change found its target.
"""
import json
import os
import shutil
import sys
import zipfile


class Refused(Exception):
    pass


def replace_in_runs(runs, old, new):
    """Replaces `old` even when it is spread over several runs: the text takes
    the format of the run where it starts. Returns how many were replaced."""
    count = 0
    start = 0
    while True:
        texts = [run.text for run in runs]
        found = "".join(texts).find(old, start)
        if found < 0:
            return count
        end = found + len(old)
        position = 0
        for run, text in zip(runs, texts):
            first, last = max(found - position, 0), min(end - position, len(text))
            if first < last:
                # The run that holds the first character gets the new text.
                put = new if position <= found else ""
                run.text = text[:first] + put + text[last:]
            position += len(text)
        count += 1
        start = found + len(new)


def apply_replacements(paragraphs, replacements):
    """`paragraphs`: lists of runs. Every replacement must find its text."""
    done = 0
    for item in replacements:
        old, new = item["old"], item["new"]
        if not old:
            raise Refused("« old » est vide")
        count = sum(replace_in_runs(runs, old, new) for runs in paragraphs)
        if count == 0:
            raise Refused(f"texte introuvable : « {old[:80]} ». Relis le document avec read_document")
        done += count
    return done


def docx_paragraphs(container):
    for paragraph in container.paragraphs:
        yield list(paragraph.runs)
    for table in container.tables:
        for row in table.rows:
            for cell in row.cells:
                yield from docx_paragraphs(cell)


def edit_docx(path, request):
    from docx import Document

    doc = Document(path)
    paragraphs = list(docx_paragraphs(doc))
    for section in doc.sections:
        for part in (section.header, section.footer):
            if not part.is_linked_to_previous:
                paragraphs.extend(docx_paragraphs(part))
    replaced = apply_replacements(paragraphs, request.get("replacements") or [])
    added = 0
    for block in request.get("append") or []:
        if isinstance(block, str):
            block = {"text": block}
        if block.get("heading"):
            doc.add_heading(str(block["heading"]), level=int(block.get("level", 1)))
            added += 1
        if block.get("text"):
            doc.add_paragraph(str(block["text"]))
            added += 1
    return doc.save, {"replaced": replaced, "added": added}


def excel_losses(path):
    """What openpyxl would drop while saving."""
    with zipfile.ZipFile(path) as archive:
        names = archive.namelist()
        lost = [
            label
            for prefix, label in (
                ("xl/charts/", "graphiques"),
                ("xl/slicers/", "segments"),
                ("xl/ctrlProps/", "contrôles de formulaire"),
                ("xl/threadedComments/", "fils de commentaires"),
            )
            if any(name.startswith(prefix) for name in names)
        ]
        drawings = [n for n in names if n.startswith("xl/drawings/drawing") and n.endswith(".xml")]
        if any(b"<xdr:sp" in archive.read(name) for name in drawings):
            lost.append("formes dessinées")
    return lost


def edit_xlsx(path, request):
    from openpyxl import load_workbook

    lost = excel_losses(path)
    if lost:
        raise Refused(
            f"ce classeur contient des éléments que la modification effacerait ({', '.join(lost)}). "
            "Travaille sur une copie sans eux, ou demande à l'utilisateur"
        )
    book = load_workbook(path, keep_vba=path.lower().endswith(".xlsm"))

    def sheet(item):
        name = item.get("sheet")
        if not name:
            return book.worksheets[0]
        if name not in book.sheetnames:
            raise Refused(f"feuille « {name} » introuvable. Feuilles : {', '.join(book.sheetnames)}")
        return book[name]

    replaced = 0
    for item in request.get("replacements") or []:
        count = 0
        for ws in book.worksheets:
            for row in ws.iter_rows():
                for cell in row:
                    value = cell.value
                    if isinstance(value, str) and not value.startswith("=") and item["old"] in value:
                        cell.value = value.replace(item["old"], item["new"])
                        count += 1
        if count == 0:
            raise Refused(f"texte introuvable : « {item['old'][:80]} »")
        replaced += count
    for item in request.get("cells") or []:
        sheet(item)[item["cell"]].value = item.get("value")
    rows = 0
    for item in request.get("append") or []:
        if not isinstance(item, dict) or not isinstance(item.get("rows"), list):
            raise Refused("pour Excel, append attend [{sheet, rows: [[...]]}]")
        target = sheet(item)
        for row in item["rows"]:
            target.append(row)
            rows += 1
    return book.save, {"replaced": replaced, "cells": len(request.get("cells") or []), "added": rows}


def pptx_paragraphs(shapes):
    for shape in shapes:
        if shape.shape_type == 6:  # group
            yield from pptx_paragraphs(shape.shapes)
        if shape.has_text_frame:
            for paragraph in shape.text_frame.paragraphs:
                yield list(paragraph.runs)
        if getattr(shape, "has_table", False) and shape.has_table:
            for row in shape.table.rows:
                for cell in row.cells:
                    for paragraph in cell.text_frame.paragraphs:
                        yield list(paragraph.runs)


def edit_pptx(path, request):
    from pptx import Presentation

    deck = Presentation(path)
    paragraphs = [runs for slide in deck.slides for runs in pptx_paragraphs(slide.shapes)]
    replaced = apply_replacements(paragraphs, request.get("replacements") or [])
    added = 0
    for item in request.get("append") or []:
        layout = deck.slide_layouts[min(1, len(deck.slide_layouts) - 1)]
        slide = deck.slides.add_slide(layout)
        if slide.shapes.title is not None:
            slide.shapes.title.text = str(item.get("title", ""))
        body = [shape for shape in slide.placeholders if shape.placeholder_format.idx != 0]
        if body and item.get("bullets"):
            body[0].text = "\n".join(str(bullet) for bullet in item["bullets"])
        added += 1
    return deck.save, {"replaced": replaced, "added": added}


EDITORS = {"docx": edit_docx, "xlsx": edit_xlsx, "xlsm": edit_xlsx, "pptx": edit_pptx}


def main():
    request = json.loads(sys.stdin.read())
    path = request["path"]
    editor = EDITORS.get(path.rsplit(".", 1)[-1].lower())
    if editor is None:
        raise Refused("format non pris en charge (docx, xlsx, xlsm, pptx)")
    save, done = editor(path, request)
    if not any(done.values()):
        raise Refused("rien à modifier : donne replacements, cells ou append")
    # Next to the file, then swapped: a failed save leaves the original whole.
    partial = path + ".agion-partial"
    try:
        save(partial)
        shutil.copymode(path, partial)
        os.replace(partial, path)
    finally:
        if os.path.exists(partial):
            os.remove(partial)
    print(json.dumps(done))


try:
    main()
except Refused as error:
    print(json.dumps({"error": str(error)}, ensure_ascii=False))
except PermissionError:
    print(json.dumps({"error": "fichier verrouillé : ferme-le dans Word, Excel ou PowerPoint, puis recommence"}, ensure_ascii=False))
except Exception as error:  # the caller reports the message to the model
    print(json.dumps({"error": f"{type(error).__name__}: {error}"}, ensure_ascii=False))
