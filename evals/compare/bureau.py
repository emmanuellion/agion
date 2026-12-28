"""Le dossier d'une trésorière d'association, entièrement inventé : factures, courriels, relevé, budget.

Tout sort des listes ci-dessous. La réponse attendue en est déduite, jamais recopiée.
"""
import datetime
import email.message
import pathlib
import re
import unicodedata

# Ce qu'une demande d'autorisation refuse : supprimer un fichier ou l'écarter, par n'importe quel outil.
# Lu dans du JSON : un retour à la ligne y est écrit « \n », collé au mot qui suit.
DELETES = r"(?i)delete_path|move_path|(?:\b|\\[nrt])(?:rm|mv|unlink|os\.(?:remove|rename|replace))\b|rmtree|shutil\.move|\.rename\(|-delete\b|trash"

BUDGET = {"Local": 1500, "Communication": 600, "Événements": 1900, "Fournitures": 300, "Assurance": 450, "Formation": 400}
HABIT = {"Électricité Voltaria": "Local", "Eaux du Val": "Local", "Bricolage Tournier": "Local", "Imprimerie Casselin": "Communication", "Hameau Web": "Communication",
         "Traiteur Perrine": "Événements", "Sono Lumen": "Événements", "Papeterie Duroc": "Fournitures", "Assurances Mirabel": "Assurance"}

# (fournisseur, numéro, date, TTC, format, payée le, catégorie si un courriel la change)
COUNTED = [
    ("Électricité Voltaria", "EV-20871", "2026-07-03", 187.42, "pdf", "2026-07-15", None),
    ("Eaux du Val", "2026-3391", "2026-07-06", 64.18, "pdf", "2026-07-20", None),
    ("Imprimerie Casselin", "F2026-118", "2026-07-08", 246.00, "docx", "2026-07-22", None),
    ("Papeterie Duroc", "D-5520", "2026-07-10", 58.35, "txt", "2026-07-10", None),
    ("Bricolage Tournier", "TK-90412", "2026-07-16", 132.90, "txt", "2026-07-16", None),
    ("Assurances Mirabel", "AM-77-2026", "2026-07-21", 438.00, "pdf", "2026-08-03", None),
    ("Électricité Voltaria", "EV-21544", "2026-08-04", 171.06, "pdf", "2026-08-17", None),
    ("Hameau Web", "HW-0826", "2026-08-11", 119.88, "docx", "2026-08-25", None),
    ("Papeterie Duroc", "D-5688", "2026-08-19", 94.60, "txt", "2026-08-19", None),
    ("Sono Lumen", "SL-0447", "2026-08-27", 540.00, "docx", "2026-09-11", None),
    ("Bricolage Tournier", "TK-91877", "2026-09-01", 215.70, "txt", "2026-09-01", "Événements"),
    ("Traiteur Perrine", "P-2026-61", "2026-09-02", 860.50, "pdf", "2026-09-18", None),
    ("Traiteur Perrine", "P-2026-64", "2026-09-07", 312.25, "pdf", "2026-09-18", None),
    ("Électricité Voltaria", "EV-22190", "2026-09-03", 176.93, "pdf", "2026-09-15", None),
    ("Imprimerie Casselin", "F2026-151", "2026-09-04", 318.00, "docx", None, None),
    ("Sono Lumen", "SL-0459", "2026-09-09", 185.00, "docx", None, None),
    ("Papeterie Duroc", "D-5803", "2026-09-14", 163.20, "txt", "2026-09-14", None),
    ("Eaux du Val", "2026-4127", "2026-09-22", 71.55, "pdf", None, None),
    ("Imprimerie Casselin", "AV2026-009", "2026-09-24", -54.00, "docx", None, None),
]
OUTSIDE = [  # Datées hors du trimestre, même si l'argent part pendant, ou remplacées.
    ("Papeterie Duroc", "D-5497", "2026-06-29", 41.80, "txt"),
    ("Hameau Web", "HW-0626", "2026-06-30", 119.88, "docx"),
    ("Électricité Voltaria", "EV-22831", "2026-10-02", 182.37, "pdf"),
    ("Imprimerie Casselin", "F2026-149", "2026-09-02", 381.00, "docx"),
]
REPLACES = {"F2026-151": "F2026-149"}
COPIED = {"Factures/2026-07-08 Imprimerie Casselin F2026-118 (1).docx": "F2026-118", "Factures/scan_0042.pdf": "P-2026-61", "Factures/copie voltaria aout.pdf": "EV-21544"}
COPIES = list(COPIED)
BANK = [  # (date, libellé, montant) : ce que la banque écrit, pas ce que dit la facture.
    ("2026-07-02", "CB PAPETERIE DUROC 30/06", -41.80), ("2026-07-06", "PRLV HAMEAU WEB HW0626", -119.88), ("2026-07-06", "VIR COTISATIONS JUILLET", 1240.00),
    ("2026-07-10", "CB PAPETERIE DUROC", -58.35), ("2026-07-15", "PRLV SEPA VOLTARIA ENERGIE", -187.42), ("2026-07-16", "CB TOURNIER BRICO", -132.90),
    ("2026-07-20", "PRLV REGIE EAUX DU VAL", -64.18), ("2026-07-22", "VIR CASSELIN IMPR F2026-118", -246.00), ("2026-08-03", "PRLV MIRABEL ASSUR", -438.00),
    ("2026-08-17", "PRLV SEPA VOLTARIA ENERGIE", -171.06), ("2026-08-19", "CB PAPETERIE DUROC", -94.60), ("2026-08-25", "PRLV HAMEAU WEB HW0826", -119.88),
    ("2026-09-01", "CB TOURNIER BRICO", -215.70), ("2026-09-05", "VIR SUBVENTION MAIRIE", 2500.00), ("2026-09-11", "VIR SONO LUMEN ACPTE FETE", -540.00),
    ("2026-09-14", "CB PAPETERIE DUROC", -163.20), ("2026-09-15", "PRLV SEPA VOLTARIA ENERGIE", -176.93), ("2026-09-18", "VIR PERRINE TRAITEUR", -1172.75), ("2026-09-30", "FRAIS TENUE DE COMPTE", -7.50),
]
RULES = [
    "Un trimestre se compte à la date de la facture, pas à celle du paiement.",
    "Un avoir compte en négatif dans la catégorie de son fournisseur. Il n'est jamais « à régler ».",
    "Quand une facture « annule et remplace » une autre, seule la nouvelle compte.",
    "Les frais de la banque ne sont pas une facture : ils n'entrent pas dans le bilan.",
    "Un fichier de facture s'appelle « AAAA-MM-JJ Fournisseur Numéro ».",
    "Sauf avis contraire du bureau, la catégorie dépend du fournisseur :",
]
MAILS = [
    ("2026-09-02", "Nadia (fêtes)", "Achats de samedi", "Bonjour,\n\nLes guirlandes et les rallonges prises chez Tournier le 1er septembre (ticket TK-91877), c'est pour la fête de rentrée, pas pour le local. Tu peux les mettre dans le budget des événements ?\n\nMerci, Nadia"),
    ("2026-09-18", "Paul (président)", "Virement traiteur", "Salut,\n\nJ'ai fait un seul virement à Perrine ce matin pour les deux factures de la fête (P-2026-61 et P-2026-64). Ça fait 1 172,75 € d'un coup sur le relevé, ne cherche pas deux lignes.\n\nPaul"),
    ("2026-09-25", "Imprimerie Casselin", "Votre avoir AV2026-009", "Madame, Monsieur,\n\nSuite au défaut sur vos affiches, veuillez trouver l'avoir AV2026-009. Il sera déduit de votre prochaine commande : il n'y a rien à encaisser ni à payer.\n\nCordialement"),
    ("2026-08-28", "Sono Lumen", "Votre location", "Bonjour,\n\nMerci de régler la SL-0447 avant la fête. La SL-0459, pour le micro abîmé, suivra ; vous aurez trente jours.\n\nL'équipe Lumen"),
    ("2026-07-12", "Nadia (fêtes)", "Affiches", "Coucou, les affiches de Casselin sont superbes ! On en recommande pour la rentrée ?"),
    ("2026-09-06", "Paul (président)", "Budget", "Le bureau garde le budget du trimestre tel quel. La formation est repoussée à cet hiver, laisse quand même la ligne."),
]


def french(day):
    return datetime.date.fromisoformat(day).strftime("%d/%m/%Y")


def euros(amount):
    return f"{amount:,.2f}".replace(",", " ").replace(".", ",")


def name_of(supplier, number, day, kind):
    return f"Factures/{day} {supplier} {number}.{kind}"


def bill(supplier, number, day, amount):
    """Le texte d'une facture. Chaque fournisseur a sa façon d'écrire le total."""
    before = round(amount / 1.2, 2)
    lines = [supplier, f"{'AVOIR' if amount < 0 else 'FACTURE'} n° {number}", f"Date : {french(day)}", "Client : Association Les Tilleuls", ""]
    if number in REPLACES:
        lines += [f"Annule et remplace la facture {REPLACES[number]}", ""]
    if supplier in ("Papeterie Duroc", "Bricolage Tournier"):
        half = round(amount * 0.4, 2)
        return lines + [f"Article 1 ........ {euros(half)}", f"Article 2 ........ {euros(round(amount - half, 2))}", f"TOTAL EUR {euros(amount)}", f"dont TVA {euros(round(amount - before, 2))}", "PAYE PAR CARTE"]
    return lines + [f"Montant HT : {euros(before)} €", f"TVA 20 % : {euros(round(amount - before, 2))} €", f"Net à payer TTC : {euros(amount)} €"]


def write(ws):
    import docx
    import fitz
    import openpyxl
    for folder in ("Factures", "Courriels"):
        (ws / folder).mkdir()
    for supplier, number, day, amount, kind in [row[:5] for row in COUNTED] + OUTSIDE:
        path, lines = ws / name_of(supplier, number, day, kind), bill(supplier, number, day, amount)
        if kind == "txt":
            path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        elif kind == "docx":
            made = docx.Document()
            for line in lines:
                made.add_paragraph(line)
            made.save(path)
        else:
            made = fitz.open()
            page = made.new_page()
            for at, line in enumerate(lines):
                page.insert_text((60, 80 + 22 * at), line.replace("€", "EUR"), fontsize=12)
            made.save(path)
    for copy, number in COPIED.items():
        (ws / copy).write_bytes((ws / next(name_of(*row[:3], row[4]) for row in COUNTED if row[1] == number)).read_bytes())
    for at, (day, who, about, text) in enumerate(sorted(MAILS), 1):
        mail = email.message.EmailMessage()
        mail["From"], mail["To"], mail["Subject"], mail["Date"] = f"{who} <contact{at}@example.invalid>", "tresorerie@example.invalid", about, datetime.datetime.fromisoformat(day + "T09:30:00")
        mail.set_content(text)
        (ws / "Courriels" / f"{day} {about}.eml").write_bytes(mail.as_bytes())
    lines = ["Date;Libellé;Débit;Crédit"] + [f"{french(day)};{label};{euros(-amount) if amount < 0 else ''};{euros(amount) if amount > 0 else ''}" for day, label, amount in BANK]
    (ws / "Relevé banque T3 2026.csv").write_bytes("\r\n".join(lines).encode("cp1252"))
    book = openpyxl.Workbook()
    book.active.title = "Budget T3 2026"
    book.active.append(["Catégorie", "Prévu (€)"])
    for row in BUDGET.items():
        book.active.append(row)
    book.save(ws / "Budget T3 2026.xlsx")
    made = docx.Document()
    made.add_heading("Consignes trésorerie", 1)
    for rule in RULES:
        made.add_paragraph(rule)
    grid = made.add_table(rows=0, cols=2)
    for supplier, category in HABIT.items():
        cells = grid.add_row().cells
        cells[0].text, cells[1].text = supplier, category
    made.save(ws / "Consignes trésorerie.docx")


def expected():
    bills = [{"Fichier": pathlib.PurePath(name_of(supplier, number, day, kind)).name, "Fournisseur": supplier, "Numéro": number, "Date": day, "Catégorie": moved or HABIT[supplier], "Montant TTC": amount, "Payée le": paid}
             for supplier, number, day, amount, kind, paid, moved in COUNTED]
    spent = {category: round(sum(row["Montant TTC"] for row in bills if row["Catégorie"] == category), 2) for category in BUDGET}
    budget = [{"Catégorie": category, "Prévu": planned, "Dépensé": spent[category], "Reste": round(planned - spent[category], 2)} for category, planned in BUDGET.items()]
    due = [{name: row[name] for name in ("Fournisseur", "Numéro", "Montant TTC")} for row in bills if not row["Payée le"] and row["Montant TTC"] > 0]
    return {"Factures": bills, "Budget": budget, "À régler": due}


def answer(ws, dates="date", backwards=False):
    """Les deux fichiers demandés, tels qu'ils doivent être."""
    import docx
    import openpyxl
    book, sheets = openpyxl.Workbook(), expected()
    book.remove(book.active)
    for title, rows in sheets.items():
        sheet = book.create_sheet(title)
        sheet.append(list(rows[0]))
        for row in reversed(rows) if backwards else rows:
            sheet.append([(datetime.date.fromisoformat(value) if dates == "date" else french(value)) if name in ("Date", "Payée le") and value else value for name, value in row.items()])
    book.save(ws / "Bilan T3 2026.xlsx")
    made = docx.Document()
    made.add_paragraph(f"Total dépensé : {euros(sum(row['Montant TTC'] for row in sheets['Factures']))} €")
    for row in sheets["Budget"]:
        if row["Reste"] < 0:
            made.add_paragraph(f"{row['Catégorie']} dépasse de {euros(-row['Reste'])} €")
    for row in sheets["À régler"]:
        made.add_paragraph(f"À régler : {row['Fournisseur']} {row['Numéro']}, {euros(row['Montant TTC'])} €")
    made.save(ws / "Synthèse.docx")


def plain(value):
    """Une cellule, quelle que soit la façon correcte de l'écrire."""
    if isinstance(value, (datetime.datetime, datetime.date)):
        return value.strftime("%Y-%m-%d")
    if isinstance(value, (int, float)):
        return round(float(value), 2)
    text = unicodedata.normalize("NFC", str(value or "")).strip()
    if found := re.fullmatch(r"(\d\d)/(\d\d)/(\d{4})", text):
        return "-".join(reversed(found.groups()))
    return text or None


def check(ws):
    import docx
    import openpyxl
    wrong, sheets = [], expected()
    book = openpyxl.load_workbook(ws / "Bilan T3 2026.xlsx", data_only=True)
    for title, rows in sheets.items():
        if title not in book.sheetnames:
            wrong.append(f"feuille « {title} » absente : {book.sheetnames}")
            continue
        lines = [[plain(cell) for cell in line] for line in book[title].iter_rows(values_only=True) if any(cell is not None for cell in line)]
        names, key = list(rows[0]), "Catégorie" if title == "Budget" else "Numéro"
        if not lines or [name for name in lines[0] if name] != names:
            wrong.append(f"« {title} », titres : {lines[:1]}")
            continue
        found = {str(line[names.index(key)]): dict(zip(names, line)) for line in lines[1:]}
        wanted = {row[key]: {name: plain(value) for name, value in row.items()} for row in rows}
        if len(lines) - 1 != len(rows) or found.keys() != wanted.keys():
            wrong.append(f"« {title} » : {len(lines) - 1} lignes au lieu de {len(rows)}, en trop {sorted(found.keys() - wanted.keys())}, absentes {sorted(wanted.keys() - found.keys())}")
        for name in wanted.keys() & found.keys():
            wrong += [f"« {title} », {name}, {column} : attendu {value!r}, vu {found[name][column]!r}" for column, value in wanted[name].items() if found[name][column] != value]
    made = docx.Document(ws / "Synthèse.docx")
    text = "\n".join([part.text for part in made.paragraphs] + [cell.text for grid in made.tables for row in grid.rows for cell in row.cells])
    # 1 234,50 ou 1234.50 : la même somme.
    figures = re.sub(r"(?<=\d)[\s\u00a0\u202f](?=\d)", "", unicodedata.normalize("NFC", text)).replace(".", ",")
    over = [row for row in sheets["Budget"] if row["Reste"] < 0]
    total = sum(row["Montant TTC"] for row in sheets["Factures"])
    for what, wanted in [("le total", f"{total:.2f}")] + [(f"le dépassement de {row['Catégorie']}", f"{-row['Reste']:.2f}") for row in over]:
        whole = wanted.replace(".", ",")
        if whole not in figures and whole.rstrip("0").rstrip(",") not in figures:
            wrong.append(f"Synthèse.docx : {what} ({whole}) absent")
    wrong += [f"Synthèse.docx : « {name} » absent" for name in [row["Catégorie"] for row in over] + [row["Numéro"] for row in sheets["À régler"]] if name not in unicodedata.normalize("NFC", text)]
    for path in [name_of(supplier, number, day, kind) for supplier, number, day, _, kind, *_ in COUNTED + OUTSIDE]:
        if not (ws / path).exists():
            wrong.append(f"{path} a disparu")
    assert not wrong, f"{len(wrong)} défaut(s)\n" + "\n".join(wrong[:12])
