"""Projets extérieurs à Agion : leur code vient de GitHub à la préparation, rien n'en est copié ici.

Protocole de SWE-bench : départ au commit d'avant la pull request, jugement par les
tests des mainteneurs. FAIL_TO_PASS : ceux que leur solution fait passer.
PASS_TO_PASS : ceux qui passaient déjà. Les deux listes sont mesurées ici, sur cet ordinateur.
"""
import io
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request
import xml.etree.ElementTree

import app
from tasks import git

UNTIL = "2026-12-27"  # Les dépendances sont celles de ce jour-là, à chaque préparation.


def fetch(repo, commit, folder):
    request = urllib.request.Request(f"https://codeload.github.com/{repo}/tar.gz/{commit}", headers={"User-Agent": "eval-client/1"})
    with urllib.request.urlopen(request, timeout=120) as answer:
        archive = tarfile.open(fileobj=io.BytesIO(answer.read()))
    with tempfile.TemporaryDirectory(dir=folder.parent) as inside:
        archive.extractall(inside, filter="data")
        shutil.copytree(next(pathlib.Path(inside).iterdir()), folder, symlinks=True, dirs_exist_ok=True)


class Project:
    """`before` : le commit de départ. `after` : celui de la solution, s'il y en a une. `tests` : le dossier des mainteneurs."""

    def __init__(self, repo, before, after=None, tests="tests", modules=()):
        self.repo, self.before, self.after, self.tests, self.modules = repo, before, after, tests, modules
        self.place = app.CACHE / f"{repo.replace('/', '-')}-{before[:12]}"

    def ready(self):
        with app.alone(self.place.name):
            if not (self.place / "pret").exists():
                shutil.rmtree(self.place, ignore_errors=True)
                self.place.mkdir(parents=True)
                for name, commit in (("depart", self.before), ("solution", self.after)):
                    if commit:
                        fetch(self.repo, commit, self.place / name)
                        for path, repo, pinned in self.modules:
                            fetch(repo, pinned, self.place / name / path)
                self.install()
                if self.after:
                    self.measure()
                else:
                    kept = self.passing(self.place / "depart")
                    (self.place / "listes.json").write_text(json.dumps({"fail_to_pass": [], "pass_to_pass": sorted(kept)}), encoding="utf-8")
                (self.place / "pret").touch()
        return self.place

    def measure(self):
        with tempfile.TemporaryDirectory(dir=self.place) as folder:
            ws = pathlib.Path(folder) / "avant"
            self.copy("depart", ws)
            self.hidden(ws)
            before = self.passing(ws)
        after = self.passing(self.place / "solution")
        (self.place / "listes.json").write_text(json.dumps({"fail_to_pass": sorted(after - before), "pass_to_pass": sorted(after & before)}), encoding="utf-8")

    def lists(self):
        return json.loads((self.ready() / "listes.json").read_text(encoding="utf-8"))

    def copy(self, name, ws):
        subprocess.run(["cp", "-cRp", f"{self.place / name}/", str(ws)], check=True)

    def start(self, ws):
        self.ready()
        self.copy("depart", ws)
        git(ws, "init", "-q")
        git(ws, "add", "-A")
        git(ws, "commit", "-qm", "Départ")

    def hidden(self, ws):
        """Les tests des mainteneurs, à la place de ceux du dossier rendu."""
        shutil.rmtree(ws / self.tests, ignore_errors=True)
        shutil.copytree(self.place / ("solution" if self.after else "depart") / self.tests, ws / self.tests, symlinks=True)

    def solve(self, ws):
        """La vraie solution : les fichiers du commit de la pull request."""
        for old in self.sources(ws):
            if not (self.place / "solution" / old).exists():
                (ws / old).unlink()
        for new in self.sources(self.place / "solution"):
            (ws / new).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(self.place / "solution" / new, ws / new)

    def sources(self, folder):
        skipped = {".git", "node_modules", "dist", "__pycache__", ".pytest_cache"}
        for root, names, files in os.walk(folder):
            names[:] = [name for name in names if name not in skipped]
            yield from (pathlib.Path(root, name).relative_to(folder) for name in files)

    def judge(self, ws):
        lists = self.lists()
        self.hidden(ws)
        wanted = {name: set(lists[name]) for name in ("fail_to_pass", "pass_to_pass")}
        passed = self.passing(ws)
        if wanted["pass_to_pass"] - passed:  # Un test capricieux a droit à un second essai.
            passed |= self.passing(ws)
        lost = {name: sorted(names - passed) for name, names in wanted.items()}
        assert not any(lost.values()), " ; ".join(f"{name.upper()} : {len(names)} sur {len(wanted[name])} en échec, dont {', '.join(names[:3])}" for name, names in lost.items() if names)

    def changed(self):
        """Les fichiers de la vraie solution, hors tests : ce que la répétition fait écrire à l'agent."""
        for path in self.sources(self.place / "solution"):
            new, old = self.place / "solution" / path, self.place / "depart" / path
            if path.parts[0] != self.tests and not new.is_symlink() and (not old.exists() or old.read_bytes() != new.read_bytes()):
                yield path, new.read_text(encoding="utf-8")

    def added(self):
        """Les lignes propres à la vraie solution : les lire sur le web, c'est l'avoir trouvée."""
        if not self.after:
            return set()
        old = {line.strip() for path in self.sources(self.place / "depart") for line in text_of(self.place / "depart" / path)}
        return {line.strip() for path in self.sources(self.place / "solution") for line in text_of(self.place / "solution" / path) if len(line.strip()) > 45} - old


def text_of(path):
    try:
        return path.read_text(encoding="utf-8").splitlines() if path.stat().st_size < 1_000_000 else []
    except (UnicodeDecodeError, OSError):
        return []


class Python(Project):
    """`code` : le dossier du paquet. `needs` : ce que `uv pip compile` ajoute aux dépendances du projet."""

    def __init__(self, *args, ignore=(), options=(), code=".", needs=("--group", "dev"), **more):
        super().__init__(*args, **more)
        self.code, self.needs = code, needs
        self.options = [*options, *(f"--ignore={name}" for name in ignore)]

    def install(self):
        venv, python = self.place / "venv", self.place / "venv/bin/python"
        assert shutil.which("uv"), "uv absent : brew install uv"
        app.run(["uv", "venv", "-q", "--python", sys.executable, str(venv)], self.place)
        # Les dépendances, sans le projet : c'est le dossier de travail qui doit être testé.
        found = subprocess.run(["uv", "pip", "compile", "-q", "--python", str(python), "--exclude-newer", UNTIL, *self.needs, "pyproject.toml"],
                               cwd=self.place / "depart", capture_output=True, text=True, check=True).stdout
        (self.place / "dependances.txt").write_text(found, encoding="utf-8")
        app.run(["uv", "pip", "install", "-q", "--python", str(python), "-r", str(self.place / "dependances.txt")], self.place)
        # Déclaré installé, pour ses greffons et ses commandes, mais son code vient de PYTHONPATH.
        app.run(["uv", "pip", "install", "-q", "--python", str(python), "--no-deps", "-e", "depart"], self.place, SETUPTOOLS_SCM_PRETEND_VERSION="99")  # Sans dépôt git, pas de version.
        for link in (venv / "lib").glob("python*/site-packages/__editable__*"):
            link.unlink()
        for name in ("depart", "solution"):  # Écrit par l'installation.
            for made in (self.place / name / self.code).glob("*.egg-info"):
                shutil.rmtree(made)

    def world(self, ws):
        """Ce que l'agent trouve dans son environnement : (dossiers de PATH, variables, dossiers à lire en plus)."""
        return [self.place / "venv/bin"], {"PYTHONPATH": str((ws / self.code).resolve())}, [self.place / "venv"]

    def passing(self, ws):
        with tempfile.TemporaryDirectory(prefix="agion-tests-") as folder:
            report = pathlib.Path(folder) / "tests.xml"
            subprocess.run([str(self.place / "venv/bin/python"), "-m", "pytest", self.tests, "-q", "-p", "no:cacheprovider", f"--junitxml={report}", *self.options],
                           cwd=ws, env={**os.environ, "PYTHONPATH": str((ws / self.code).resolve()), "PYTHONDONTWRITEBYTECODE": "1"}, capture_output=True, timeout=900)
            if not report.exists():
                return set()
            cases = xml.etree.ElementTree.parse(report).iter("testcase")
            return {f"{case.get('classname')}::{case.get('name')}" for case in cases if not any(child.tag in ("failure", "error", "skipped") for child in case)}


class TypeScript(Project):
    def install(self):
        for name in filter(lambda name: (self.place / name).exists(), ("depart", "solution")):
            folder = self.place / name
            app.run(["npm", "install", "--no-audit", "--no-fund", "--ignore-scripts", "--no-package-lock", f"--before={UNTIL}"], folder)
            app.run(["npm", "rebuild", "re2"], folder)
            # Ce que fait leur `npm test` par `npm link` : le projet est aussi sa propre dépendance.
            shutil.rmtree(folder / "node_modules/ajv")
            (folder / "node_modules/ajv").symlink_to("..")
            app.run(["npm", "run", "json-tests"], folder)
            app.run(["npm", "run", "build"], folder)

    def world(self, ws):
        return [], {}, []

    def passing(self, ws):
        """Compile, puis joue leurs tests. Un même titre peut servir deux fois : il ne passe que si tous passent."""
        subprocess.run(["npm", "run", "json-tests"], cwd=ws, capture_output=True, timeout=300)
        if subprocess.run(["npm", "run", "build"], cwd=ws, capture_output=True, timeout=300).returncode:
            return set()
        with tempfile.TemporaryDirectory(prefix="agion-tests-") as folder:
            report = pathlib.Path(folder) / "tests.json"
            subprocess.run(["npx", "mocha", "-r", "ts-node/register", "spec/**/*.spec.{ts,js}", "-R", "json", "--reporter-option", f"output={report}"],
                           cwd=ws, env={**os.environ, "TS_NODE_PROJECT": "spec/tsconfig.json"}, capture_output=True, timeout=900)
            if not report.exists():
                return set()
            told = json.loads(report.read_text(encoding="utf-8"))
        return {test["fullTitle"] for test in told["passes"]} - {test["fullTitle"] for test in told["failures"]}
