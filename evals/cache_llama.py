#!/usr/bin/env python3
"""Cache du llama-server embarqué (cache_n), sur les requêtes exactes d'Agion.

Lance le serveur de l'app installée avec les mêmes options, rejoue les requêtes
enregistrées par tests/agent_loop.rs (un token de réponse chacune), puis l'arrête.
Usage : python3 evals/cache_llama.py
"""
import json
import os
import pathlib
import subprocess
import tempfile
import time
import urllib.error
import urllib.request

ROOT = pathlib.Path(__file__).resolve().parent.parent
DATA = pathlib.Path.home() / "Library/Application Support/com.agion.app"
SERVER = "/Applications/Agion.app/Contents/MacOS/llama-server"
PORT = 18090


def post(body):
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}/v1/chat/completions",
                                     json.dumps(body).encode(), {"Content-Type": "application/json"})
    return json.load(urllib.request.urlopen(request, timeout=600))


with tempfile.TemporaryDirectory() as dump:
    subprocess.run(["cargo", "test", "-q", "--manifest-path", str(ROOT / "src-tauri/Cargo.toml"), "--test", "agent_loop",
                    "--", "prefix"],
                   env={**os.environ, "AGION_AUDIT_DUMP": dump}, capture_output=True)
    cfg = json.loads((DATA / "config.json").read_text())["server"]
    model = next((DATA / "models").glob("*.gguf"))
    command = [SERVER, "-m", str(model), "--host", "127.0.0.1", "--port", str(PORT), "-c", str(cfg["ctx"]),
               "-np", str(cfg["parallel"]), "-ngl", str(cfg["gpu_layers"]), "-fa", "1",
               "-ctk", cfg["kv_cache_type"], "-ctv", cfg["kv_cache_type"]]
    server = subprocess.Popen(command, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        while True:
            try:
                urllib.request.urlopen(f"http://127.0.0.1:{PORT}/health", timeout=2)
                break
            except OSError:
                assert server.poll() is None, "llama-server s'est arrêté"
                time.sleep(1)
        for path in sorted(pathlib.Path(dump).glob("*.json")):
            print(f"\n== {path.stem}\n  #  prompt   cache    %  lecture")
            for index, body in enumerate(json.loads(path.read_text()), 1):
                body.update(stream=False, max_tokens=1)
                body.pop("stream_options", None)
                try:
                    t = post(body)["timings"]
                except urllib.error.HTTPError as error:
                    print(f"{index:>3}  refusée : {error.read()[:200].decode()}")
                    continue
                total = t["cache_n"] + t["prompt_n"]
                print(f"{index:>3} {total:>7} {t['cache_n']:>7} {100 * t['cache_n'] // total:>3}% {t['prompt_ms'] / 1000:6.1f} s", flush=True)
    finally:
        server.terminate()
        server.wait()
