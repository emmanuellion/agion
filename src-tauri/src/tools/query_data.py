"""Answer an SQL question about a CSV or SQLite file, with an optional chart.

Reads one JSON request on stdin, prints one JSON object. Read-only: the file
is opened as such and SQLite refuses anything but a SELECT.
"""
import csv
import json
import pathlib
import re
import sqlite3
import sys
import time

MAX_BYTES = 200 * 1024 * 1024
MAX_SECONDS = 40
CHART_ROWS = 2000


class Refused(Exception):
    pass


def converter(values):
    """How to read a column: whole numbers, decimals (1.5 or 1 234,56) or text."""
    filled = [value for value in (value.strip() for value in values) if value]
    # 01000 is a postcode, not a thousand.
    if not filled or any(re.match(r"-?0\d", value) for value in filled):
        return None
    if all(re.fullmatch(r"-?\d{1,18}", value) for value in filled):
        return int
    if all(re.fullmatch(r"-?\d+(\.\d+)?([eE][+-]?\d+)?", value) for value in filled):
        return float
    if all(re.fullmatch(r"-?\d{1,3}([ \u00a0\u202f]?\d{3})*(,\d+)?", value) for value in filled):
        return lambda value: float(re.sub(r"[ \u00a0\u202f]", "", value).replace(",", "."))
    return None


def load_csv(path):
    raw = path.read_bytes()
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeDecodeError:
        text = raw.decode("cp1252", errors="replace")
    first = text.partition("\n")[0]
    delimiter = max(";,\t|", key=first.count)
    rows = [row for row in csv.reader(text.splitlines(keepends=True), delimiter=delimiter) if row]
    if not rows:
        raise Refused("fichier vide")
    header, rows = rows[0], rows[1:]
    names = []
    for index, name in enumerate(header):
        name = name.strip() or f"colonne_{index + 1}"
        base, number = name, 2
        # SQLite ignores case in column names.
        while name.lower() in (known.lower() for known in names):
            name, number = f"{base}_{number}", number + 1
        names.append(name)
    width = len(names)
    rows = [(row + [""] * width)[:width] for row in rows]
    columns = [list(column) for column in zip(*rows)] if rows else [[] for _ in names]
    kinds = []
    for index, column in enumerate(columns):
        convert = converter(column)
        kinds.append("INTEGER" if convert is int else "REAL" if convert else "TEXT")
        columns[index] = [
            None if not value.strip() else convert(value.strip()) if convert else value for value in column
        ]
    base = sqlite3.connect(":memory:")
    quoted = ['"' + name.replace('"', '""') + '"' for name in names]
    base.execute(f"CREATE TABLE data ({', '.join(f'{name} {kind}' for name, kind in zip(quoted, kinds))})")
    base.executemany(f"INSERT INTO data VALUES ({','.join('?' * width)})", zip(*columns))
    base.commit()
    return base


def open_base(path):
    if path.stat().st_size > MAX_BYTES:
        raise Refused("fichier trop volumineux (200 Mo maximum)")
    with path.open("rb") as file:
        if file.read(16) == b"SQLite format 3\0":
            return sqlite3.connect(path.resolve().as_uri() + "?mode=ro", uri=True)
    if path.suffix.lower() in (".csv", ".tsv", ".txt"):
        return load_csv(path)
    raise Refused("format non pris en charge : fichier CSV, TSV ou base SQLite")


def lock(base):
    allowed = {sqlite3.SQLITE_SELECT, sqlite3.SQLITE_READ, sqlite3.SQLITE_FUNCTION, sqlite3.SQLITE_RECURSIVE}
    base.set_authorizer(lambda action, *_: sqlite3.SQLITE_OK if action in allowed else sqlite3.SQLITE_DENY)
    limit = time.monotonic() + MAX_SECONDS
    base.set_progress_handler(lambda: time.monotonic() > limit, 100_000)


def plain(value):
    return f"({len(value)} octets)" if isinstance(value, bytes) else value


def describe(base):
    tables = []
    for (name,) in base.execute("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%'").fetchall():
        quoted = '"' + name.replace('"', '""') + '"'
        columns = [{"name": row[1], "type": row[2]} for row in base.execute(f"PRAGMA table_info({quoted})")]
        count = base.execute(f"SELECT count(*) FROM {quoted}").fetchone()[0]
        sample = [[plain(value) for value in row] for row in base.execute(f"SELECT * FROM {quoted} LIMIT 3")]
        tables.append({"table": name, "rows": count, "columns": columns, "sample": sample})
    return {"tables": tables}


def query(base, request):
    lock(base)
    try:
        cursor = base.execute(request["sql"])
    except sqlite3.Error as error:
        if "not authorized" in str(error):
            raise Refused("lecture seule : seules les requêtes SELECT sont permises") from None
        raise
    if cursor.description is None:
        raise Refused("lecture seule : seules les requêtes SELECT sont permises")
    columns = [column[0] for column in cursor.description]
    limit = int(request.get("limit") or 50)
    chart = request.get("chart")
    wanted = max(limit, CHART_ROWS) if chart else limit
    rows = [[plain(value) for value in row] for row in cursor.fetchmany(wanted + 1)]
    result = {"columns": columns, "rows": rows[:limit], "truncated": len(rows) > limit}
    if chart:
        if len(rows) > CHART_ROWS:
            raise Refused(f"plus de {CHART_ROWS} points : regroupe les lignes dans la requête")
        draw(columns, rows, chart, request["chart_file"])
        result["chart"] = request["chart_file"]
    return result


# ----- Chart

SURFACE, INK, MUTED, GRID = "#ffffff", "#191919", "#666666", "#e4e4e4"
# Checked for colour blindness in this order: never shuffled, never recycled.
SERIES = ["#257de0", "#f47230", "#00b894", "#f2a600"]
SCALE = 2


def font(size):
    from PIL import ImageFont

    for name in ("segoeui.ttf", "arial.ttf", "/System/Library/Fonts/Helvetica.ttc", "DejaVuSans.ttf"):
        try:
            return ImageFont.truetype(name, size * SCALE)
        except OSError:
            continue
    return ImageFont.load_default(size * SCALE)


def ticks(low, high):
    """Round steps that cover low..high, four to eight of them."""
    span = (high - low) or 1
    step = 10 ** len(str(int(span))) if span >= 1 else 1
    while span / step < 4:
        step = step / 2 if span / (step / 2) >= 4 else step / 5 if span / (step / 5) <= 8 else step / 10
    first = int(low // step)
    out = []
    while True:
        out.append(first * step)
        if out[-1] >= high:
            return out
        first += 1


def number(value):
    if isinstance(value, float) and not value.is_integer():
        text = f"{value:,.2f}" if abs(value) >= 1 else f"{value:.3g}"
    else:
        text = f"{int(value):,}"
    # French figures: thin space for thousands, comma for decimals.
    return text.replace(",", "\u202f").replace(".", ",")


def draw(columns, rows, chart, target):
    from PIL import Image, ImageDraw

    def index(name):
        if name not in columns:
            raise Refused(f"colonne « {name} » absente du résultat : {', '.join(columns)}")
        return columns.index(name)

    names = chart["y"] if isinstance(chart["y"], list) else [chart["y"]]
    if not 1 <= len(names) <= len(SERIES):
        raise Refused(f"un graphique montre 1 à {len(SERIES)} colonnes")
    x, ys = index(chart["x"]), [index(name) for name in names]
    if not rows:
        raise Refused("aucune ligne à dessiner")
    labels = ["" if row[x] is None else str(row[x]) for row in rows]
    values = [[row[y] for row in rows] for y in ys]
    known = [value for series in values for value in series if value is not None]
    if not known or not all(isinstance(value, (int, float)) for value in known):
        raise Refused("les colonnes y doivent être des nombres")
    scale = ticks(min(0, *known), max(0, *known)) if chart["type"] == "bar" else ticks(min(known), max(known))
    low, high = scale[0], scale[-1]

    small, title_font = font(13), font(18)
    probe = ImageDraw.Draw(Image.new("RGB", (1, 1)))

    def width(text, face=small):
        return probe.textlength(text, font=face) / SCALE

    def short(text, room):
        if width(text) <= room:
            return text
        while text and width(text + "…") > room:
            text = text[:-1]
        return text + "…"

    top = 20 + (34 if chart.get("title") else 0) + (28 if len(names) > 1 else 0)
    if chart["type"] == "bar":
        if len(rows) > 40:
            raise Refused(f"{len(rows)} barres sont illisibles : regroupe ou limite à 40, ou choisis line")
        labels = [short(label, 220) for label in labels]
        left = 24 + max(width(label) for label in labels)
        thick = 18 if len(names) == 1 else 12
        band = thick * len(names) + 2 * (len(names) - 1) + 14
        size = (900, int(top + band * len(rows) + 44))
        plot = (left, top, size[0] - 90, size[1] - 40)
    else:
        left = 24 + max(width(number(value)) for value in scale)
        size = (900, top + 420)
        plot = (left, top, size[0] - 90, size[1] - 40)

    image = Image.new("RGB", (size[0] * SCALE, size[1] * SCALE), SURFACE)
    pen = ImageDraw.Draw(image)

    def text(x0, y0, content, anchor, face=small, ink=MUTED):
        pen.text((x0 * SCALE, y0 * SCALE), content, font=face, fill=ink, anchor=anchor)

    def line(points, ink, thickness):
        pen.line([(a * SCALE, b * SCALE) for a, b in points], fill=ink, width=int(thickness * SCALE), joint="curve")

    def dot(cx, cy, radius, ink):
        pen.ellipse([(cx - radius) * SCALE, (cy - radius) * SCALE, (cx + radius) * SCALE, (cy + radius) * SCALE], fill=ink)

    x0, y0, x1, y1 = plot
    if chart.get("title"):
        text(20, 16, short(str(chart["title"]), 600), "lt", title_font, INK)
    if len(names) > 1:
        at = 20
        for name, ink in zip(names, SERIES):
            pen.rounded_rectangle([at * SCALE, (top - 26) * SCALE, (at + 12) * SCALE, (top - 14) * SCALE], 3 * SCALE, fill=ink)
            text(at + 18, top - 20, name, "lm")
            at += 18 + width(name) + 22

    if chart["type"] == "bar":
        across = lambda value: x0 + (value - low) / ((high - low) or 1) * (x1 - x0)
        for value in scale:
            line([(across(value), y0), (across(value), y1)], GRID, 1)
            text(across(value), y1 + 8, number(value), "mt")
        for row, label in enumerate(labels):
            start = y0 + row * band + 7
            text(x0 - 10, start + (band - 14) / 2, label, "rm", ink=INK)
            for position, series in enumerate(values):
                value = series[row]
                if value is None:
                    continue
                y = start + position * (thick + 2)
                a, b = sorted((across(0), across(value)))
                if b - a >= 1:
                    # Rounded at the data end only, square on the baseline.
                    corners = (False, value > 0, value > 0, False) if value > 0 else (True, False, False, True)
                    pen.rounded_rectangle([a * SCALE, y * SCALE, b * SCALE, (y + thick) * SCALE], min(4, (b - a) / 2) * SCALE, fill=SERIES[position], corners=corners)
                if value >= 0:
                    text(b + 6, y + thick / 2, number(value), "lm", ink=INK)
                else:
                    text(a - 6, y + thick / 2, number(value), "rm", ink=INK)
        line([(across(0), y0), (across(0), y1)], MUTED, 1)
    else:
        down = lambda value: y1 - (value - low) / ((high - low) or 1) * (y1 - y0)
        along = lambda row: x0 + 8 + (row / max(len(rows) - 1, 1)) * (x1 - x0 - 16)
        for value in scale:
            line([(x0, down(value)), (x1, down(value))], GRID, 1)
            text(x0 - 10, down(value), number(value), "rm")
        room = max(width(label) for label in labels) + 16
        every = max(1, -(-len(rows) * room // (x1 - x0)))
        for row in range(0, len(rows), int(every)):
            text(along(row), y1 + 10, short(labels[row], 160), "mt")
        for series, ink in zip(values, SERIES):
            # A missing value cuts the line instead of being invented.
            part = []
            for row, value in enumerate(series + [None]):
                if value is not None:
                    part.append((along(row), down(value)))
                    continue
                if len(part) > 1:
                    line(part, ink, 2)
                elif part:
                    dot(*part[0], 4, ink)
                part = []
        taken = []
        for series, ink in zip(values, SERIES):
            last = max((row for row, value in enumerate(series) if value is not None), default=None)
            if last is None:
                continue
            cx, cy = along(last), down(series[last])
            dot(cx, cy, 6, SURFACE)
            dot(cx, cy, 4, ink)
            # The end value, unless it would cover another one.
            if all(abs(cy - other) > 15 for other in taken):
                text(cx + 10, cy, number(series[last]), "lm", ink=INK)
                taken.append(cy)
    image.save(target)


def main():
    request = json.loads(sys.stdin.read())
    base = open_base(pathlib.Path(request["path"]))
    result = query(base, request) if request.get("sql") else describe(base)
    print(json.dumps(result, ensure_ascii=False, default=str))


try:
    main()
except Refused as error:
    print(json.dumps({"error": str(error)}, ensure_ascii=False))
except sqlite3.OperationalError as error:
    message = "requête trop longue, interrompue" if "interrupted" in str(error) else f"SQL : {error}"
    print(json.dumps({"error": message}, ensure_ascii=False))
except Exception as error:  # the caller reports the message to the model
    print(json.dumps({"error": f"{type(error).__name__}: {error}"}, ensure_ascii=False))
