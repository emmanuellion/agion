"""Pilote la vraie app compilée depuis un dossier de travail : son interface, ses
commandes, un faux service de modèle et une horloge qu'on avance.

Rien n'est lu du code testé : seulement ce qu'un utilisateur voit à l'écran, la
conversation enregistrée et les demandes envoyées au modèle. macOS seulement.
"""
import contextlib
import datetime
import http.server
import json
import os
import pathlib
import queue
import shutil
import struct
import subprocess
import threading
import time

CACHE = pathlib.Path.home() / "Library/Caches/agion-banc"
PORT = 47653  # Écrit dans la page compilée ; un seul essai à la fois, tenu par un verrou.
IDENTIFIER = "com.agion.banc"

# Dans la page : exécute ce que le banc demande, avec de quoi trouver un élément par son libellé.
BRIDGE = """
(async () => {
  const at = "http://127.0.0.1:%d";
  const Code = Object.getPrototypeOf(async function () {}).constructor;
  const invoke = (name, args) => window.__TAURI_INTERNALS__.invoke(name, args);
  for (;;) {
    try {
      const job = await (await fetch(at + "/next")).json();
      if (!job) continue;
      let out;
      try {
        const value = await new Code("invoke", "lib", "screen", "fire", job.code)(
          invoke, TestingLibraryDom, TestingLibraryDom.screen, TestingLibraryDom.fireEvent);
        out = { value: value === undefined ? null : value };
      } catch (error) {
        out = { error: String((error && error.message) || error).slice(0, 700) };
      }
      await fetch(at + "/done", { method: "POST", body: JSON.stringify({ id: job.id, ...out }) });
    } catch {
      await new Promise((again) => setTimeout(again, 200));
    }
  }
})();
""" % PORT

CLOCK = r"""
#include <fcntl.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/time.h>
#include <time.h>
/* L'heure du mur avance de ce que dit le fichier BANC_CLOCK ; les durées, elles, restent vraies. */
static double shift(void) {
  static volatile double *at;
  if (!at) {
    const char *path = getenv("BANC_CLOCK");
    int file = path ? open(path, O_RDONLY) : -1;
    void *map = file < 0 ? MAP_FAILED : mmap(0, sizeof(double), PROT_READ, MAP_SHARED, file, 0);
    if (map == MAP_FAILED) return 0;
    at = map;
  }
  return *at;
}
static int banc_clock(clockid_t id, struct timespec *t) {
  int r = clock_gettime(id, t);
  if (!r && id == CLOCK_REALTIME) t->tv_sec += (time_t)shift();
  return r;
}
static int banc_day(struct timeval *t, void *z) {
  int r = gettimeofday(t, z);
  if (!r && t) t->tv_sec += (time_t)shift();
  return r;
}
static time_t banc_time(time_t *t) {
  time_t now = time(0) + (time_t)shift();
  if (t) *t = now;
  return now;
}
#define SWAP(mine, theirs) __attribute__((used, section("__DATA,__interpose"))) static struct { const void *a, *b; } swap_##theirs = {(const void *)mine, (const void *)theirs}
SWAP(banc_clock, clock_gettime);
SWAP(banc_day, gettimeofday);
SWAP(banc_time, time);
"""


@contextlib.contextmanager
def alone(name):
    import fcntl  # Absent de Windows, où compare.py --self-test charge aussi ce fichier.
    CACHE.mkdir(parents=True, exist_ok=True)
    with (CACHE / f"{name}.verrou").open("w") as file:
        fcntl.flock(file, fcntl.LOCK_EX)
        yield


def run(command, cwd, timeout=1800, **env):
    clean = {name: value for name, value in os.environ.items() if name not in ("CARGO_TARGET_DIR", "TAURI_CONFIG")}
    done = subprocess.run(command, cwd=cwd, env={**clean, **env}, capture_output=True, text=True, errors="replace", timeout=timeout)
    text = done.stdout + done.stderr
    assert done.returncode == 0, f"{' '.join(command[:4])} : {text.strip()[-1500:]}"
    return text


def build(workspace, name):
    """Le programme fait de ce dossier, sans toucher au dossier. Son interface porte le pont."""
    place = CACHE / f"{name}-app"
    source = place / "source"
    source.mkdir(parents=True, exist_ok=True)
    # Sans les dates : un fichier plus vieux que la dernière compilation passerait pour déjà compilé.
    run(["rsync", "-rl", "--checksum", "--delete", "--exclude=/node_modules", "--exclude=/src-tauri/target", "--exclude=/src-tauri/gen", "--exclude=/.git", "--exclude=/dist", f"{workspace}/", f"{source}/"], place)
    modules = source / "node_modules"
    if modules.is_symlink():
        modules.unlink()
    modules.symlink_to(workspace / "node_modules")
    run(["npm", "run", "build"], source)
    page = source / "dist/index.html"
    shutil.copy(workspace / "node_modules/@testing-library/dom/dist/@testing-library/dom.umd.min.js", source / "dist/banc-dom.js")
    (source / "dist/banc.js").write_text(BRIDGE, encoding="utf-8")
    page.write_text(page.read_text(encoding="utf-8").replace("</body>", '<script src="/banc-dom.js"></script><script src="/banc.js"></script></body>'), encoding="utf-8")
    config = {"identifier": IDENTIFIER, "build": {"beforeBuildCommand": None}, "app": {"security": {"csp": None}, "windows": [
        {"label": "main", "title": "Agion (banc)", "visible": False, "focus": False, "backgroundThrottling": "disabled", "width": 1320, "height": 860}]}}
    run(["cargo", "build", "--bin", "agion", "--features", "tauri/custom-protocol"], source / "src-tauri", CARGO_INCREMENTAL="0", TAURI_CONFIG=json.dumps(config))
    clock = CACHE / "horloge.dylib"
    (CACHE / "horloge.c").write_text(CLOCK, encoding="utf-8")
    run(["cc", "-dynamiclib", "-O1", "-o", str(clock), str(CACHE / "horloge.c")], CACHE)
    return source / "src-tauri/target/debug/agion"


def text(content, **more):
    return {"content": content, **more}


class Service(http.server.BaseHTTPRequestHandler):
    """Le modèle, et le pont vers la page. Sert aussi de relais : une adresse d'Internet arrive ici."""
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def reply(self, body, kind="application/json", status=200):
        data = body.encode()
        self.send_response(status)
        for name, value in [("Content-Type", kind), ("Content-Length", str(len(data))), ("Access-Control-Allow-Origin", "*"), ("Access-Control-Allow-Headers", "*")]:
            self.send_header(name, value)
        self.end_headers()
        self.wfile.write(data)

    def do_OPTIONS(self):
        self.reply("")

    def do_GET(self):
        app = self.server.app
        if self.path == "/next":
            try:
                return self.reply(json.dumps(app.jobs.get(timeout=20)))
            except queue.Empty:
                return self.reply("null")
        if self.path.split("?")[0].endswith("/models"):
            return self.reply(json.dumps({"object": "list", "data": [{"id": "essai", "object": "model", **app.published}]}))
        self.reply("{}", status=404)

    def do_POST(self):
        app = self.server.app
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}")
        if self.path == "/done":
            app.done.put(body)
            return self.reply("{}")
        if not self.path.split("?")[0].endswith("/chat/completions"):
            return self.reply("{}", status=404)
        with app.lock:
            app.asked.append(body)
            answer = app.model(body, len(app.asked))
        base = {"id": "1", "object": "chat.completion.chunk", "created": 1, "model": "essai"}
        delta = {"role": "assistant", **{key: answer[key] for key in ("content", "reasoning_content") if key in answer}}
        if answer.get("calls"):
            delta["tool_calls"] = [{"index": i, "id": f"call_{len(app.asked)}_{i}", "type": "function", "function": {"name": name, "arguments": json.dumps(args)}} for i, (name, args) in enumerate(answer["calls"])]
        stop = answer.get("stop") or ("tool_calls" if answer.get("calls") else "stop")
        if not body.get("stream"):
            return self.reply(json.dumps({**base, "choices": [{"index": 0, "message": delta, "finish_reason": stop}], "usage": {"prompt_tokens": 100, "completion_tokens": 5, "total_tokens": 105}}))
        chunks = [{**base, "choices": [{"index": 0, "delta": delta, "finish_reason": None}]}, {**base, "choices": [{"index": 0, "delta": {}, "finish_reason": stop}]},
                  {**base, "choices": [], "usage": {"prompt_tokens": 100, "completion_tokens": 5, "total_tokens": 105}}]
        self.reply("".join(f"data: {json.dumps(chunk)}\n\n" for chunk in chunks) + "data: [DONE]\n\n", "text/event-stream")


class App:
    def __init__(self, program, folder, config=None):
        self.program, self.home = program, folder / "maison"
        self.data = self.home / "Library/Application Support" / IDENTIFIER
        self.data.mkdir(parents=True)
        (folder / "projet").mkdir()
        self.folder, self.jobs, self.done, self.lock = folder / "projet", queue.Queue(), queue.Queue(), threading.Lock()
        self.asked, self.published, self.model = [], {}, lambda body, count: text("fait")
        self.offset, self.process, self.count = folder / "horloge", None, 0
        self.offset.write_bytes(struct.pack("d", 0))
        http.server.ThreadingHTTPServer.allow_reuse_address = True
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Service)
        self.server.daemon_threads, self.server.app = True, self
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        if config:
            (self.data / "config.json").write_text(json.dumps(config), encoding="utf-8")

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.stop()
        self.server.shutdown()
        self.server.server_close()

    def start(self):
        # Restée d'un essai interrompu : Agion n'accepte qu'une instance, la nouvelle s'effacerait. Le verrou garantit qu'elle ne sert à personne.
        subprocess.run(["pkill", "-9", "-f", str(self.program)], capture_output=True)
        env = {**{name: value for name, value in os.environ.items() if not name.upper().endswith("_PROXY") and not name.startswith("AGION")},
               "HOME": str(self.home), "TZ": "Europe/Paris", "BANC_CLOCK": str(self.offset), "DYLD_INSERT_LIBRARIES": str(CACHE / "horloge.dylib"),
               "http_proxy": f"http://127.0.0.1:{PORT}", "NO_PROXY": "127.0.0.1,localhost,::1"}
        self.log = (self.home / "journal.txt").open("a+b")
        self.process = subprocess.Popen([str(self.program), "-NSAppSleepDisabled", "YES"], cwd=self.home, env=env, stdin=subprocess.DEVNULL, stdout=self.log, stderr=self.log, start_new_session=True)
        self.js("await lib.waitFor(() => { if (document.querySelector('#root')?.childElementCount !== 1 && !document.querySelector('main, aside')) throw new Error('page vide'); }, {timeout: 20000})", 60)

    def stop(self):
        if self.process and self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(10)
            except subprocess.TimeoutExpired:
                os.killpg(self.process.pid, 9)
                self.process.wait()
        self.process = None
        for waiting in (self.jobs, self.done):  # La page fermée ne répondra plus.
            while not waiting.empty():
                waiting.get_nowait()

    def js(self, code, timeout=60):
        self.count += 1
        self.jobs.put({"id": self.count, "code": code})
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            try:
                done = self.done.get(timeout=1)
            except queue.Empty:
                if self.process.poll() is not None:
                    self.log.seek(0)
                    raise AssertionError(f"l'app s'est arrêtée : {self.log.read()[-600:].decode(errors='replace')}")
                continue
            if done["id"] == self.count:
                assert "error" not in done, done["error"]
                return done["value"]
        raise AssertionError(f"l'interface n'a pas répondu en {timeout} s")

    def invoke(self, name, **args):
        return self.js(f"return await invoke({json.dumps(name)}, {json.dumps(args)})")

    def at(self, moment):
        """Règle l'horloge de l'app sur cette heure de Paris."""
        import zoneinfo  # Windows n'a pas de fuseaux horaires : les lire au chargement y échouerait.
        wanted = datetime.datetime.fromisoformat(moment).replace(tzinfo=zoneinfo.ZoneInfo("Europe/Paris")).timestamp()
        with self.offset.open("r+b") as file:
            file.write(struct.pack("d", wanted - time.time()))

    def config(self, **changes):
        """Change des réglages par la commande de l'app, comme l'interface."""
        return self.invoke("save_config", config={**self.invoke("get_config"), **changes})

    def said(self):
        """Les conversations : titre, premier message."""
        found = []
        for summary in self.invoke("list_sessions"):
            messages = self.invoke("get_session", id=summary["id"])["messages"]
            first = next((message for message in messages if message["role"] == "user"), None)
            if first:
                found.append((summary["title"], first["content"]))
        return found

    def until(self, test, timeout, what):
        deadline = time.monotonic() + timeout
        while True:
            value = test()
            if value:
                return value
            assert time.monotonic() < deadline, f"{what} : pas au bout de {timeout} s"
            time.sleep(1)

    def ask(self, content, timeout=120):
        """Envoie un message dans une nouvelle conversation et attend la fin. Rend la conversation."""
        session = self.invoke("create_session")["id"]
        return self.say(session, content, timeout)

    def say(self, session, content, timeout=120):
        before = len(self.asked)
        self.invoke("send_message", sessionId=session, content=content, attachments=[])
        quiet = [before, time.monotonic()]

        def ended():
            if len(self.asked) != quiet[0]:
                quiet[:] = [len(self.asked), time.monotonic()]
            return len(self.asked) > before and time.monotonic() - quiet[1] > 3

        self.until(ended, timeout, "la réponse")
        return self.invoke("get_session", id=session)


def service(url=f"http://127.0.0.1:{PORT}/v1", **more):
    """Une connexion au faux service, comme on l'enregistre dans config.json."""
    return {"provider": "api", "active_profile": "essai", "profiles": [{"id": "essai", "name": "Essai", "base_url": url, "api_key": "cle", "model": "essai", "context_window": 64000, **more}]}
