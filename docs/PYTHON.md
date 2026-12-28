# Python et suite Office

Agion peut exécuter des scripts Python avec l'outil `run_python`. Cela permet
de créer et modifier des documents Word, des classeurs Excel, des
présentations PowerPoint, des images et des traitements de données.

## Runtime inclus

Agion embarque un runtime **Python 3.12 autonome** et les bibliothèques Office
dans l'application :

- macOS : `Agion.app/Contents/Resources/python/`
- Windows : `python\` à côté de `agion.exe`

Aucune installation de Python n'est nécessaire chez le destinataire. L'outil
`python_setup` vérifie simplement que le runtime embarqué est prêt ; il ne
télécharge rien dans ce cas.

## Installation des bibliothèques

Les paquets sont déjà présents dans le runtime embarqué. En développement, ou
si un paquet manque, `python_setup` peut créer un venv et installer :

- `python-docx` — Word (`.docx`)
- `openpyxl` — Excel (`.xlsx`)
- `python-pptx` — PowerPoint (`.pptx`)
- `Pillow` — images
- `PyMuPDF` — rendu PDF et aperçus
- `mammoth` — conversion Word → HTML pour l'aperçu

Dans le cas normal, aucune étape réseau n'est nécessaire.

## Exemples

### Word

```python
from docx import Document
from docx.shared import Pt

doc = Document()
doc.add_heading("Rapport", level=1)
doc.add_paragraph("Bonjour, voici le rapport.")
doc.save("rapport.docx")
```

### Excel

```python
from openpyxl import Workbook
from openpyxl.styles import Font

wb = Workbook()
ws = wb.active
ws.title = "Données"
ws["A1"] = "Produit"
ws["B1"] = "Prix"
ws["A1"].font = Font(bold=True)
ws["A2"] = "Café"
ws["B2"] = 4.5
wb.save("donnees.xlsx")
```

### PowerPoint

```python
from pptx import Presentation
from pptx.util import Inches

prs = Presentation()
slide = prs.slides.add_slide(prs.slide_layouts[0])
slide.shapes.title.text = "Agion"
slide.placeholders[1].text = "Présentation générée localement"
prs.save("presentation.pptx")
```

## Contrôles et aperçus

Après génération, l'outil `inspect_artifact` effectue des contrôles structurels
sans vision : taille, paragraphes, titres, tableaux, images, feuilles, formules,
erreurs, diapositives, liens locaux, pages PDF, etc.

Il tente ensuite de produire un aperçu PNG :

1. LibreOffice headless (si installé) pour Word/Excel/PowerPoint ;
2. QuickLook sur macOS ;
3. Chrome/Edge headless pour HTML et pour les conversions de secours.

Les contrôles et les aperçus sont affichés directement dans la carte d'outil du
chat. L'agent ne voit pas les images : il s'appuie sur les contrôles et c'est
l'utilisateur qui juge le rendu visuel. Un bouton **Ouvrir le fichier** permet de
lancer l'application par défaut.

## Sécurité

`run_python` exécute du code écrit par le modèle. Chaque appel demande ton accord, sauf en
mode **Sans validation** ou si tu l'as toujours autorisé dans ce dossier. Avec le bac à
sable (actif au départ sur macOS, à activer sur Windows), le script n'a pas de réseau et
n'écrit que dans le dossier de travail et les dossiers temporaires, mais il peut lire tes
autres fichiers. Sans lui, il a tous tes droits : relis le code avant d'accepter.

## Vérification

Après génération, demande à l'agent de vérifier le fichier (existence, taille,
réouverture avec la bibliothèque). Pour un rendu visuel, ouvre le fichier avec
l'application par défaut depuis un chemin cliquable.
