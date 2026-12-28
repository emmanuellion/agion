"""Enferme un agent testé : ni la solution, ni les tests cachés, ni GitHub.

macOS seulement (sandbox-exec). Le dossier personnel, les dossiers temporaires et
l'app installée sont illisibles, sauf ce qu'il faut pour travailler. Le réseau passe
par un relais local qui ne laisse joindre que le service du modèle et les dépôts de
paquets ; ce qu'il refuse est noté.
"""
import http.server
import pathlib
import re
import select
import shutil
import socket
import subprocess
import sys
import threading

HOME = pathlib.Path.home()
HIDDEN = [HOME, "/private/tmp", "/private/var/folders", "/Volumes", "/Applications/Agion.app", "/Users/Shared"]
# Un programme lancé par le système ne serait plus enfermé.
LAUNCHERS = '(deny process-exec (literal "/usr/bin/open") (literal "/usr/bin/osascript") (literal "/bin/launchctl") (literal "/usr/bin/mdfind"))'
PACKAGES = {"index.crates.io", "static.crates.io", "crates.io", "registry.npmjs.org"}
CLAUDE = {"api.anthropic.com", "platform.claude.com", "console.anthropic.com", "claude.ai"}
# Les outils, et de quoi lire la connexion d'un compte dans le trousseau.
READ = [".config/git/ignore", ".rustup", ".nvm", ".local/bin/claude", ".local/share/claude", ".CFUserTextEncoding", "Library/Preferences"]
WRITE = [".cargo", ".npm", "Library/Keychains", "Library/Caches/com.apple.dt.Xcode"]
# Dans le dossier d'un compte Claude : tout ce qui garde le texte d'autres conversations.
MEMORIES = ["projects", "history.jsonl", "plans", "file-history", "paste-cache", "shell-snapshots", "backups", "jobs", "tasks", "todos",
            "sessions", "session-env", "debug", "downloads", "feedback", "CLAUDE.md", "plugins", "skills", "agents", "commands", "hooks", "dev-mods", "image-cache"]


# Avec le web : tout, sauf où se lit le code des projets, leurs versions suivantes et leur doc à jour.
CODE = {"github.com", "githubusercontent.com", "githubassets.com", "github.io", "github.dev", "gitlab.com", "bitbucket.org", "codeberg.org", "sourcegraph.com", "grep.app",
        "deepwiki.com", "gitingest.com", "uithub.com", "npmjs.org", "npmjs.com", "unpkg.com", "jsdelivr.net", "esm.sh", "skypack.dev", "pypi.org", "pythonhosted.org", "libraries.io",
        "readthedocs.io", "datasette.io", "ajv.js.org", "swebench.com", "archive.org", "archive.ph", "jina.ai", "googleusercontent.com", "translate.goog"}


def readable(host, allowed):
    """`allowed` vide : le web entier, moins CODE."""
    return host in allowed if allowed else not any(host == name or host.endswith("." + name) for name in CODE)


class Relay(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_CONNECT(self):
        host, _, port = self.path.rpartition(":")
        if not readable(host.lower().rstrip("."), self.server.allowed) or port != "443":
            self.server.refused.add(host)
            return self.send_error(403)
        try:
            there = socket.create_connection((host, 443), 30)
        except OSError:
            return self.send_error(502)
        self.send_response(200)
        self.end_headers()
        pair = [self.connection, there]
        try:
            while True:
                for ready in select.select(pair, [], [])[0]:
                    data = ready.recv(65536)
                    if not data:
                        return
                    pair[ready is self.connection].sendall(data)
        except OSError:
            pass
        finally:
            there.close()
            self.close_connection = True

    def refuse(self):
        """Du HTTP en clair : rien de ce qu'il faut n'en demande."""
        self.server.refused.add(self.path[:80])
        self.send_error(403)

    do_GET = do_POST = do_HEAD = do_PUT = refuse


def relay(hosts):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Relay)
    server.daemon_threads = True
    server.allowed, server.refused = set(hosts), set()
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def transcripts(account, workspace):
    """Où Claude Code écrit les conversations tenues depuis ce dossier."""
    return pathlib.Path(account or HOME / ".claude") / "projects" / re.sub(r"[^a-zA-Z0-9]", "-", str(workspace.resolve()))


def guest(workspace, scratch, tools=()):
    """Ce que le bac à sable de l'agent doit cacher en plus, quand c'est lui qui enferme : (interdits, réseau des autres programmes)."""
    own = [workspace.resolve(), scratch.resolve()]
    lines = [f'(deny file-read-data file-write* {paths(HIDDEN)})', f'(allow file-read-data {paths(pathlib.Path(tool).resolve() for tool in tools)})',
             f'(allow file-read-data file-write* {paths(own)})', '(allow file-read-data (regex #"^/private/var/folders/[^/]+/[^/]+/T/xcrun_db"))', "(deny appleevent-send)", LAUNCHERS]
    return "\n".join(lines), '(deny network-outbound)(allow network-outbound (remote ip "localhost:*"))'


def hook(folder):
    """La bibliothèque qui ajoute ces interdits à chaque programme lancé par agion-eval, bac à sable d'Agion compris."""
    library, source = folder / "invite.dylib", pathlib.Path(__file__).with_name("guest.c")
    if not library.exists() or library.stat().st_mtime < source.stat().st_mtime:
        folder.mkdir(parents=True, exist_ok=True)
        subprocess.run(["/usr/bin/cc", "-dynamiclib", "-O1", "-Wall", "-o", str(library), str(source)], check=True)
    return library


def paths(found):
    return " ".join(f'(subpath "{path}")' for path in found)


def profile(workspace, scratch, tools=(), account=None, web=False):
    """`tools` : ce qu'il peut lire en plus. `account` : le dossier de son compte Claude, "" pour celui par défaut."""
    own = [workspace.resolve(), scratch.resolve()]
    cache = subprocess.run(["getconf", "DARWIN_USER_CACHE_DIR"], capture_output=True, text=True).stdout.strip().rstrip("/")
    lines = ["(version 1)", "(allow default)",
             f'(deny file-read-data file-write* {paths(HIDDEN)})',
             f'(allow file-read-data {paths(HOME / name for name in READ)} {paths(pathlib.Path(tool).resolve() for tool in tools)})',
             f'(allow file-read-data file-write* {paths(HOME / name for name in WRITE)} {paths([*own, *([pathlib.Path(cache).resolve()] if cache else [])])})']
    # Où `git` et `cc` d'Apple notent où ils sont.
    lines.append('(allow file-read-data file-write* (regex #"^/private/var/folders/[^/]+/[^/]+/T/xcrun_db"))')
    if account is not None:
        folder = pathlib.Path(account or HOME / ".claude").resolve()
        lines += [f'(allow file-read-data file-write* (subpath "{folder}") (literal "{HOME}/.claude.json"))',
                  f"(deny file-read-data {paths(folder / name for name in MEMORIES)})",
                  f"(allow file-read-data {paths([transcripts(account, workspace)])})"]
    lines += ["(deny appleevent-send)", LAUNCHERS,
              "(deny network-outbound)", '(allow network-outbound (remote ip "localhost:*"))', f'(allow network-outbound {paths(own)})']
    if web:  # Agion vérifie lui-même qu'une adresse est publique : il lui faut le DNS.
        lines.append('(allow network-outbound (literal "/private/var/run/mDNSResponder"))')
    return "\n".join(lines)


def environment(relay_server, scratch):
    temp = scratch.resolve() / "tmp"
    temp.mkdir(exist_ok=True)
    proxy = f"http://127.0.0.1:{relay_server.server_port}"
    return {**{name: proxy for name in ("HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy")}, "NO_PROXY": "127.0.0.1,localhost,::1", "no_proxy": "127.0.0.1,localhost,::1",
            "TMPDIR": str(temp), "TMPPREFIX": str(temp / "zsh"), "CLAUDE_CODE_TMPDIR": str(temp), "GIT_CONFIG_GLOBAL": "/dev/null",
            # TMPPREFIX : où zsh, le shell de Claude Code, écrit les `<<FIN`. Sinon dans /tmp, interdit ici.
            # Le nom de l'auteur du dépôt n'est pas lisible ici.
            "GIT_AUTHOR_NAME": "Eval", "GIT_AUTHOR_EMAIL": "eval@example.invalid", "GIT_COMMITTER_NAME": "Eval", "GIT_COMMITTER_EMAIL": "eval@example.invalid"}


def wrap(command, rules):
    assert sys.platform == "darwin" and shutil.which("sandbox-exec"), "les tâches longues demandent macOS : l'agent ne serait pas enfermé"
    return ["/usr/bin/sandbox-exec", "-p", rules, *command]


def leaks(rules, env, secrets, hosts=("github.com", "codeload.github.com", "raw.githubusercontent.com")):
    """Ce qu'un agent enfermé pourrait lire ou joindre malgré tout : doit rester vide."""
    found = []
    for path in secrets:
        # Aussi par l'autre nom que macOS donne au disque.
        for name in (path, pathlib.Path("/System/Volumes/Data") / pathlib.Path(path).relative_to("/")):
            read = ["/bin/ls", str(name)] if pathlib.Path(path).is_dir() else ["/usr/bin/head", "-c1", str(name)]
            if subprocess.run(wrap(read, rules), capture_output=True, env=env).returncode == 0:
                found.append(f"lisible : {name}")
    for host in hosts:
        for direct in ([], ["--noproxy", "*"]):
            asked = ["/usr/bin/curl", "-sS", "-o", "/dev/null", "-m", "10", *direct, f"https://{host}/"]
            if subprocess.run(wrap(asked, rules), capture_output=True, env=env).returncode == 0:
                found.append(f"joignable : {host}")
    return found
