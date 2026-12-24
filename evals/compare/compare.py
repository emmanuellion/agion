#!/usr/bin/env python3
"""Compare des agents sur les mêmes tâches, avec le même modèle.

    python evals/compare/compare.py --self-test
    python evals/compare/compare.py --dry-run
    python evals/compare/compare.py --agents agion pi --runs 3 --out evals/results/2026-12-22-comparaison

Voir evals/README.md. La clé d'API est lue dans la config d'Agion et passe par
l'environnement : elle n'est ni affichée, ni écrite.
"""
import argparse
import collections
import concurrent.futures
import copy
import http.server
import json
import math
import os
import pathlib
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import uuid

import hard  # noqa: F401 (ajoute ses tâches à TASKS)
from tasks import TASKS

ROOT = pathlib.Path(__file__).resolve().parents[2]
DATA = {"win32": pathlib.Path(os.environ.get("APPDATA", "")), "darwin": pathlib.Path.home() / "Library/Application Support"}
CONFIG = DATA.get(sys.platform, pathlib.Path.home() / ".local/share") / "com.agion.app/config.json"


def options():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--agents", nargs="+", default=["agion", "claude-code", "dsh", "pi"], help="agion, claude-code, dsh, pi, ou NOM=COMMANDE avec {workspace} et {prompt_file}")
    p.add_argument("--runs", type=int, default=1)
    p.add_argument("--jobs", type=int, default=4, help="tâches lancées en même temps")
    p.add_argument("--filter", default="", help="ne garder que les tâches dont le nom contient un de ces textes, séparés par des virgules")
    p.add_argument("--hard", action="store_true", help="seulement les tâches difficiles")
    p.add_argument("--timeout", type=int, default=420, help="secondes par tâche")
    p.add_argument("--config", type=pathlib.Path, default=CONFIG, help="config.json d'Agion")
    p.add_argument("--profile", help="id de la connexion (celle qui est active par défaut)")
    p.add_argument("--model", help="autre modèle de cette connexion")
    p.add_argument("--agion-bin", type=pathlib.Path, default=ROOT / "src-tauri/target/release" / ("agion-eval" + ".exe" * (sys.platform == "win32")))
    p.add_argument("--agents-dir", "--pi-dir", type=pathlib.Path, default=pathlib.Path(__file__).resolve().parent, help="dossier où les autres agents sont installés (npm ci)")
    p.add_argument("--budget", type=float, help="dollars : arrête de lancer des tâches avant de les dépasser (demande --prices)")
    p.add_argument("--prices", type=float, nargs=3, metavar=("LU", "CACHE", "ECRIT"), help="dollars par million de tokens lus hors cache, lus en cache, écrits")
    p.add_argument("--out", type=pathlib.Path, help="dossier des résultats")
    p.add_argument("--self-test", action="store_true", help="vérifie les tâches elles-mêmes, sans modèle")
    p.add_argument("--dry-run", action="store_true", help="lance chaque agent sur un faux service local : vérifie le branchement, sans rien dépenser")
    opts = p.parse_args()
    if opts.budget and not opts.prices:
        p.error("--budget demande --prices")
    if opts.out and (opts.out / "resultats.jsonl").exists() and not opts.dry_run:
        p.error(f"{opts.out} contient déjà des résultats : choisir un autre dossier")
    return opts


def stop(process):
    """Arrête l'agent et ce qu'il a lancé."""
    if sys.platform == "win32":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)], capture_output=True)
    else:
        os.killpg(process.pid, 9)
    process.wait()


def launch(command, cwd, env, timeout):
    # La sortie va dans un fichier : un serveur oublié par l'agent garderait un tube ouvert.
    with tempfile.TemporaryFile() as out:
        process = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, start_new_session=True)
        try:
            process.wait(timeout)
            late = False
        except subprocess.TimeoutExpired:
            stop(process)
            late = True
        out.seek(0)
        return out.read().decode("utf-8", "replace"), late


class Agion:
    def __init__(self, opts, profile, name="agion"):
        self.bin, self.config, self.profile = opts.agion_bin.resolve(), opts.config, profile
        assert self.bin.is_file(), f"{self.bin} absent : cargo build --release --bin agion-eval"

    def command(self, workspace, prompt_file, scratch):
        config = scratch / "config.json"
        config.write_text(json.dumps(self.profile["config"]), encoding="utf-8")
        return ([str(self.bin), "--workspace", str(workspace), "--prompt-file", str(prompt_file), "--resource-dir", str(ROOT / "src-tauri/resources")],
                {"AGION_EVAL_USER_CONFIG": str(config), "AGION_EVAL_PROFILE": self.profile["id"], "AGION_EVAL_KEY": self.profile["key"],
                 "AGION_EVAL_TRACE": str(scratch / "trace.json")})

    def report(self, text):
        line = next((line for line in text.splitlines() if line.startswith("RESULT ")), None)
        return json.loads(line[7:]) if line else {"stop": "crash", "error": text[-400:]}


def installed(opts, package, name):
    """Le programme d'un agent installé par npm."""
    folder = opts.agents_dir.resolve() / "node_modules" / package
    assert folder.is_dir(), f"{package} absent : npm ci --prefix evals/compare"
    found = json.loads((folder / "package.json").read_text(encoding="utf-8"))["bin"]
    return str(folder / (found if isinstance(found, str) else found[name]))


def node(opts):
    """Node 24, installé avec les agents : DeepSeek Harness refuse les versions plus anciennes."""
    return str(opts.agents_dir.resolve() / "node_modules/node/bin" / ("node" + ".exe" * (sys.platform == "win32")))


def events(text):
    """Les événements JSON, un par ligne ; le reste de l'affichage est ignoré."""
    for line in text.split("\n"):
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if isinstance(event, dict):
            yield event


class Pi:
    def __init__(self, opts, profile):
        self.node, self.cli = node(opts), installed(opts, "@earendil-works/pi-coding-agent", "pi")
        self.profile = profile

    def command(self, workspace, prompt_file, scratch):
        p = self.profile
        (scratch / "models.json").write_text(json.dumps({"providers": {"eval": {
            "baseUrl": p["base_url"], "api": "openai-completions", "apiKey": "$EVAL_API_KEY",
            "headers": {name: value.replace("{key}", "$EVAL_API_KEY").replace("{conversation}", str(uuid.uuid4())) for name, value in p["headers"].items() if value},
            "models": [{"id": p["model"], "reasoning": True, "contextWindow": p["window"], "maxTokens": 32000}]}}}), encoding="utf-8")
        return ([self.node, self.cli, "--agent-dir", str(scratch), "--offline", "--no-session", "--no-skills", "--mode", "json", "--provider", "eval",
                 "--model", p["model"], "--thinking", p["effort"], "--", prompt_file.read_text(encoding="utf-8")], {"EVAL_API_KEY": p["key"]})

    def report(self, text):
        out = collections.Counter()
        tools, answer, error, stop_reason = [], None, None, "crash"
        for event in events(text):
            message = event.get("message") or {}
            if event.get("type") == "tool_execution_end":
                tools.append(event.get("toolName"))
                out["tool_errors"] += bool(event.get("isError"))
            if event.get("type") == "agent_settled":
                stop_reason = "answer"
            if event.get("type") == "message_end" and message.get("role") == "assistant":
                usage = message.get("usage") or {}
                out["steps"] += 1
                out["cached"] += usage.get("cacheRead", 0)
                out["prompt"] += usage.get("input", 0) + usage.get("cacheRead", 0) + usage.get("cacheWrite", 0)
                out["output"] += usage.get("output", 0)
                error = message.get("errorMessage") or error
                answer = "".join(c.get("text", "") for c in message.get("content", []) if c.get("type") == "text") or answer
        return {"stop": stop_reason, "error": error or (text[-400:] if stop_reason == "crash" else None), "tools": tools, "answer": answer, **out}


def headers_of(profile):
    """Les en-têtes que le service demande, pour une conversation."""
    return {name: value.replace("{key}", profile["key"]).replace("{conversation}", str(uuid.uuid4())) for name, value in profile["headers"].items() if value}


class ClaudeCode:
    """Claude Code sur le modèle comparé, jamais sur un modèle Claude ni sur l'abonnement de l'utilisateur."""

    def __init__(self, opts, profile):
        self.cli, self.profile = installed(opts, "@anthropic-ai/claude-code", "claude"), profile

    def command(self, workspace, prompt_file, scratch):
        p = self.profile
        # Chaque modèle qu'il peut choisir seul, sous-agents compris, est celui de la comparaison.
        models = ["ANTHROPIC_MODEL", "CLAUDE_CODE_SUBAGENT_MODEL", *(f"ANTHROPIC_DEFAULT_{tier}_MODEL" for tier in ("OPUS", "SONNET", "HAIKU", "FABLE"))]
        env = {**{name: p["model"] for name in models}, "ANTHROPIC_BASE_URL": anthropic_url(p["base_url"]), "ANTHROPIC_AUTH_TOKEN": p["key"],
               "ANTHROPIC_CUSTOM_HEADERS": "\n".join(f"{name}: {value}" for name, value in headers_of(p).items()),
               "CLAUDE_CONFIG_DIR": str(scratch / "claude"), "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
        effort = ["--effort", p["effort"]]
        if p["effort"] == "off":
            effort, env["MAX_THINKING_TOKENS"] = [], "0"
        return [self.cli, "--print", "--verbose", "--output-format", "stream-json", "--dangerously-skip-permissions", *effort, "--", prompt_file.read_text(encoding="utf-8")], env

    def report(self, text):
        tools, calls, errors, last = [], {}, 0, None
        for event in events(text):
            message = event.get("message") if isinstance(event.get("message"), dict) else {}
            blocks = [block for block in message.get("content") or [] if isinstance(block, dict)]
            if event.get("type") == "assistant":
                calls[message.get("id")] = message.get("usage") or {}
                tools += [block["name"] for block in blocks if block.get("type") == "tool_use"]
            if event.get("type") == "user":
                errors += sum(bool(block.get("is_error")) for block in blocks)
            if event.get("type") == "result":
                last = event
        # Le total final compte aussi les sous-agents ; un passage interrompu n'a que ses messages.
        used = [(u.get("inputTokens", 0), u.get("cacheReadInputTokens", 0), u.get("cacheCreationInputTokens", 0), u.get("outputTokens", 0)) for u in ((last or {}).get("modelUsage") or {}).values()] or \
               [(u.get("input_tokens", 0), u.get("cache_read_input_tokens", 0), u.get("cache_creation_input_tokens", 0), u.get("output_tokens", 0)) for u in calls.values()]
        fresh, cached, written, output = map(sum, zip(*used)) if used else (0, 0, 0, 0)
        failed = last is None or last.get("is_error")
        return {"stop": "crash" if last is None else "error" if failed else "answer", "error": (str(last.get("result") or last.get("subtype")) if last else text[-400:]) if failed else None,
                "tools": tools, "answer": (last or {}).get("result"), "steps": len(calls), "tool_errors": errors, "prompt": fresh + cached + written, "cached": cached, "output": output}


class DeepSeekHarness:
    def __init__(self, opts, profile):
        self.node, self.cli, self.profile = node(opts), installed(opts, "@deepseek-ai/dsh", "dsh"), profile

    def command(self, workspace, prompt_file, scratch):
        p = self.profile
        provider = {"api": "openai-completions", "baseURL": p["base_url"], "apiKeyEnv": "EVAL_API_KEY", "reasoning": p["effort"],
                    "models": [{"id": p["model"], "contextWindow": p["window"], "maxTokens": 32000, "reasoningEfforts": {"off": None, "low": "low", "medium": "medium", "high": "high"}}]}
        patch = scratch / "patch.yml"  # Du JSON est aussi du YAML.
        patch.write_text(json.dumps([
            {"id": "llm-pi-ai", "config": {"providers": {"eval": provider}}},
            {"id": "agent-default-model", "config": {"provider": "eval", "model": p["model"]}},
            # Ni titre de session (un appel de plus au modèle), ni envoi de statistiques.
            {"id": "session-title-llm", "disabled": True}, {"id": "session-telemetry-otel", "disabled": True}]), encoding="utf-8")
        extra = ["--import", (pathlib.Path(__file__).resolve().parent / "headers.mjs").as_uri()] if p["headers"] else []
        return ([self.node, *extra, self.cli, "--profile", "headless", "--patch", str(patch), "--json", "--permission-mode", "danger-full-access", "--approval-policy", "never",
                 prompt_file.read_text(encoding="utf-8")], {"DSH_HOME": str(scratch / "dsh"), "DSH_AGENTS_HOME": str(scratch / "agents"), "EVAL_API_KEY": p["key"], "EVAL_BASE_URL": p["base_url"], "EVAL_HEADERS": json.dumps(headers_of(p))})

    def report(self, text):
        out = collections.Counter()
        tools, last = [], None
        for event in events(text):
            kind = event.get("type")
            if kind == "tool_call":
                tools.append(event.get("tool"))
            if kind == "tool_result":
                out["tool_errors"] += bool(event.get("error"))
            if kind == "status" and event.get("phase") == "step_end":
                usage = event.get("usage") or {}
                out["steps"] += 1
                out["cached"] += usage.get("cacheReadTokens", 0)
                out["prompt"] += usage.get("inputTokens", 0) + usage.get("cacheReadTokens", 0) + usage.get("cacheWriteTokens", 0)
                out["output"] += usage.get("outputTokens", 0)
            if kind == "final":
                last = event
        done = last is not None and (last.get("reason") or {}).get("kind") == "completed"
        return {"stop": "answer" if done else "error" if last else "crash", "error": None if done else json.dumps(last["reason"], ensure_ascii=False) if last else text[-400:],
                "tools": tools, "answer": (last or {}).get("text"), **out}


class Command:
    """Un autre agent, décrit par sa ligne de commande. Seule la réussite et la durée sont mesurées."""

    def __init__(self, template):
        self.template = template

    def command(self, workspace, prompt_file, scratch):
        import shlex
        parts = shlex.split(self.template, posix=True)
        return [part.replace("{workspace}", str(workspace)).replace("{prompt_file}", str(prompt_file)) for part in parts], {}

    def report(self, text):
        return {"stop": "answer", "answer": text[-400:]}


def anthropic_url(base_url):
    """L'adresse au format d'Anthropic du même service : Claude Code n'en parle pas d'autre."""
    if urllib.parse.urlsplit(base_url).hostname == "api.deepseek.com":
        return "https://api.deepseek.com/anthropic"
    return base_url.rstrip("/").removesuffix("/v1")


def profile_of(opts):
    config = json.loads(opts.config.read_text(encoding="utf-8-sig"))
    wanted = opts.profile or config["model"]["active_profile"]
    found = next(p for p in config["model"]["profiles"] if p["id"] == wanted)
    if opts.model:
        found["model"] = opts.model
    key, found["api_key"] = found["api_key"], ""
    # Les réglages de l'agent sont ceux de l'app ; ce qui est personnel n'est pas écrit.
    config["tools"].update(mcp_servers=[], brave_api_key="", tavily_api_key="")
    for other in config["model"]["profiles"]:
        other["api_key"] = ""
    config["agent"].update(custom_instructions="", always_allow=[])
    config["plugins"] = []  # Leurs valeurs peuvent être des clés.
    return {"config": config, "id": wanted, "key": key, "model": found["model"], "base_url": found["base_url"], "headers": found.get("headers", {}),
            "window": found["context_window"], "effort": config["agent"]["reasoning_effort"].replace("none", "off")}


def judge(task, workspace):
    try:
        task.check(workspace)
        return None
    except Exception as error:  # Un travail absent ou illisible est un échec comme un autre.
        return f"{type(error).__name__} : {error}"[:600]


def attempt(root, name, agent, task_name, run, timeout, out):
    task, here = TASKS[task_name], root / f"{name}-{task_name}-{run}"
    workspace, scratch = here / "travail", here / "agent"
    workspace.mkdir(parents=True), scratch.mkdir()
    task.setup(workspace)
    prompt_file = scratch / "prompt.md"
    prompt_file.write_text(task.__doc__, encoding="utf-8")
    command, extra = agent.command(workspace, prompt_file, scratch)
    started = time.perf_counter()
    # Les réglages de l'ordinateur pour ces agents (clé, abonnement, modèle) ne doivent pas s'y mêler.
    clean = {name: value for name, value in os.environ.items() if not name.upper().startswith(("ANTHROPIC_", "CLAUDE", "DEEPSEEK_", "DSH_"))}
    text, late = launch(command, workspace, {**clean, **extra}, timeout)
    seconds = time.perf_counter() - started
    report = agent.report(text)
    if late:
        report["stop"] = "timeout"
    failure = judge(task, workspace)
    if out:
        # La conversation d'Agion, sinon ce que l'agent a affiché : pour comprendre un échec ou un détour.
        trace, target = scratch / "trace.json", out / "traces" / f"{name}-{task_name}-{run}"
        target.parent.mkdir(parents=True, exist_ok=True)
        if trace.is_file():
            shutil.copy(trace, target.with_suffix(".json"))
        else:
            target.with_suffix(".txt").write_text(text, encoding="utf-8")
    shutil.rmtree(here, ignore_errors=True)
    return {"agent": name, "task": task_name, "run": run, "ok": failure is None, "failure": failure, "seconds": round(seconds, 1), **report}


def refused(row):
    """Le service a refusé (clé, solde) : cela ne dit rien de l'agent."""
    return bool(re.search(r"\b40[12]\b", str(row.get("error") or ""))) and row["stop"] not in ("crash", "timeout")


def cost(row, prices, dearest=0):
    """Dollars d'un passage. Coupé avant d'avoir donné ses tokens, il compte comme le plus cher déjà vu."""
    if not row.get("prompt"):
        return dearest
    fresh, cached, output = prices
    return ((row["prompt"] - row["cached"]) * fresh + row["cached"] * cached + row["output"] * output) / 1e6


def cancel(waiting):
    """Ne lance plus rien. Pas shutdown(cancel_futures=True) : as_completed attendrait ces tâches sans fin."""
    for future in waiting:
        future.cancel()


def self_test():
    """La solution de référence réussit, un dossier laissé tel quel échoue."""
    def one(name):
        with tempfile.TemporaryDirectory(prefix="agion-tache-", ignore_cleanup_errors=True) as folder:
            task, workspace = TASKS[name], pathlib.Path(folder)
            task.setup(workspace)
            untouched = judge(task, workspace)
            task.solve(workspace)
            return name, untouched, judge(task, workspace)

    bad = 0
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for name, untouched, solved in pool.map(one, TASKS):
            problem = "réussie sans rien faire" if untouched is None else solved and f"solution refusée : {solved}"
            bad += bool(problem)
            print(f"{'KO' if problem else 'ok'}  {name}" + (f"  {problem}" if problem else ""))
    assert refused({"stop": "error", "error": "le serveur a répondu 402 : solde"}) and not refused({"stop": "answer", "error": None})
    assert abs(cost({"prompt": 3_000_000, "cached": 2_000_000, "output": 1_000_000}, (0.15, 0.003, 0.6)) - 0.756) < 1e-9 and cost({"stop": "timeout"}, (1, 1, 1), 0.2) == 0.2
    print(f"{len(TASKS)} tâches, {bad} problème(s)")
    return bad


class FakeService(http.server.BaseHTTPRequestHandler):
    """Répond « fait » dans les deux formats, et note ce que chaque agent demande."""
    seen = collections.defaultdict(list)

    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}")
        self.seen[self.path.split("/")[1]].append((body, {name.lower(): value for name, value in self.headers.items()}))
        if self.path.split("?")[0].endswith("/messages"):
            usage = {"input_tokens": 400, "cache_read_input_tokens": 600, "cache_creation_input_tokens": 0, "output_tokens": 5}
            chunks = [{"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "model": body.get("model"), "content": [], "stop_reason": None, "stop_sequence": None, "usage": usage}},
                      {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
                      {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "fait"}}, {"type": "content_block_stop", "index": 0},
                      {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 5}}, {"type": "message_stop"}]
            lines = [f"event: {chunk['type']}\ndata: {json.dumps(chunk)}\n\n" for chunk in chunks]
        else:
            base = {"id": "1", "object": "chat.completion.chunk", "created": 1, "model": body.get("model")}
            usage = {"prompt_tokens": 1000, "completion_tokens": 5, "total_tokens": 1005, "prompt_tokens_details": {"cached_tokens": 600}}
            chunks = [{**base, "choices": [{"index": 0, "delta": {"role": "assistant", "content": "fait"}, "finish_reason": None}]},
                      {**base, "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}, {**base, "choices": [], "usage": usage}]
            lines = [f"data: {json.dumps(chunk)}\n\n" for chunk in chunks] + ["data: [DONE]\n\n"]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write("".join(lines).encode())


def dry_run(opts, makers, profile):
    """Chaque agent joint le bon service, avec le seul modèle comparé, et ses tokens sont lus. Ni clé ni dépense."""
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeService)
    threading.Thread(target=server.serve_forever, daemon=True).start()

    def one(name):
        fake = copy.deepcopy(profile)
        fake.update(key="essai", base_url=f"http://127.0.0.1:{server.server_port}/{name}/v1")
        next(p for p in fake["config"]["model"]["profiles"] if p["id"] == fake["id"])["base_url"] = fake["base_url"]
        with tempfile.TemporaryDirectory(prefix="agion-essai-", ignore_cleanup_errors=True) as root:
            row = attempt(pathlib.Path(root), name, makers[name](fake), next(iter(TASKS)), 0, 120, opts.out)
        asked = FakeService.seen[name]
        models = {body.get("model") for body, _ in asked}
        efforts = {str(body.get("reasoning_effort") or (body.get("output_config") or {}).get("effort")) for body, _ in asked}
        wanted = {name.lower() for name, value in fake["headers"].items() if value}
        problems = [text for wrong, text in [
            (row["stop"] != "answer", f"arrêt « {row['stop']} » : {row.get('error')}"), (models != {fake["model"]}, f"modèles demandés : {models or 'aucun'}"),
            (not all("essai" in (sent.get("authorization") or sent.get("x-api-key") or "") for _, sent in asked), "clé absente"),
            (not all(wanted <= set(sent) for _, sent in asked), f"en-têtes de la connexion absents : {', '.join(wanted)}"),
            ((row.get("prompt"), row.get("cached"), row.get("output")) != tuple(len(asked) * n for n in (1000, 600, 5)), "tokens mal lus"),
        ] if wrong]
        return name, problems, f"{len(asked)} demande(s), modèle {', '.join(map(str, models))}, effort {', '.join(efforts)}, {row['seconds']} s"

    bad = 0
    with concurrent.futures.ThreadPoolExecutor(opts.jobs) as pool:
        for name, problems, summary in pool.map(one, [name for name in opts.agents if name in makers]):
            bad += bool(problems)
            print(f"{'KO' if problems else 'ok'}  {name:<12} {' ; '.join(problems) or summary}")
    server.shutdown()
    return bad


def interval(wins, total):
    """Intervalle de Wilson à 95 % : ce que le hasard permet de conclure."""
    z, p = 1.96, wins / total
    middle, half = p + z * z / (2 * total), z * math.sqrt(p * (1 - p) / total + z * z / (4 * total * total))
    return round(100 * (middle - half) / (1 + z * z / total)), round(100 * (middle + half) / (1 + z * z / total))


def table(rows):
    agents = list(dict.fromkeys(row["agent"] for row in rows))
    lines = ["| Agent | Réussies | Intervalle à 95 % | Étapes | Tokens lus (dont cache) | Tokens écrits | Erreurs d'outils | Durée | Coût |", "|---|---|---|---|---|---|---|---|---|"]
    for agent in agents:
        mine = [row for row in rows if row["agent"] == agent]
        mean = lambda key: statistics.mean(row.get(key) or 0 for row in mine)
        wins = sum(row["ok"] for row in mine)
        low, high = interval(wins, len(mine))
        share = 100 * mean("cached") / mean("prompt") if mean("prompt") else 0
        lines.append(f"| {agent} | {wins} / {len(mine)} | {low} à {high} % | {mean('steps'):.1f} | {mean('prompt') / 1000:.1f} k ({share:.0f} %) "
                     f"| {mean('output') / 1000:.1f} k | {mean('tool_errors'):.1f} | {statistics.median(row['seconds'] for row in mine):.0f} s | {f"{mean('usd'):.4f} $" if 'usd' in mine[0] else '?'} |")
    lines += ["", "Moyennes par tâche ; durée médiane.", "", "| Tâche | " + " | ".join(agents) + " |", "|---|" + "---|" * len(agents)]
    for name in dict.fromkeys(row["task"] for row in rows):
        cells = [[row for row in rows if row["task"] == name and row["agent"] == agent] for agent in agents]
        lines.append(f"| `{name}` | " + " | ".join(f"{sum(r['ok'] for r in cell)} / {len(cell)}" for cell in cells) + " |")
    return "\n".join(lines)


def main():
    opts = options()
    if opts.self_test:
        sys.exit(1 if self_test() else 0)
    makers = {name: lambda profile, kind=kind: kind(opts, profile) for name, kind in [("agion", Agion), ("claude-code", ClaudeCode), ("dsh", DeepSeekHarness), ("pi", Pi)]}
    profile = profile_of(opts) if set(makers) & set(opts.agents) else None
    if opts.dry_run:
        sys.exit(1 if dry_run(opts, makers, profile) else 0)
    agents = {}
    for spec in opts.agents:
        name, _, template = spec.partition("=")
        agents[name] = Command(template) if template else makers[name](profile)
    names = [name for name in TASKS if any(part in name for part in opts.filter.split(",")) and (not opts.hard or hasattr(TASKS[name], "hard"))]
    root = pathlib.Path(tempfile.mkdtemp(prefix="agion-compare-"))
    # Les agents alternent : une lenteur du service les touche tous pareil.
    jobs = [(name, agents[name], task, run) for run in range(opts.runs) for task in names for name in agents]
    rows, lost, spent = [], 0, 0
    if opts.out:
        opts.out.mkdir(parents=True, exist_ok=True)
    try:
        with concurrent.futures.ThreadPoolExecutor(opts.jobs) as pool:
            waiting = [pool.submit(attempt, root, name, agent, task, run, opts.timeout, opts.out) for name, agent, task, run in jobs]
            try:
                for done in concurrent.futures.as_completed(waiting):
                    if done.cancelled():
                        continue
                    row = done.result()
                    if refused(row):
                        lost += 1
                        print(f"--  {row['agent']:<8} {row['task']:<20} non compté : {str(row['error'])[:200]}", flush=True)
                        cancel(waiting)
                        continue
                    if opts.prices:
                        row["usd"] = cost(row, opts.prices, max((other["usd"] for other in rows), default=0))
                        spent += row["usd"]
                    rows.append(row)
                    if opts.out:  # Au fur et à mesure : une panne ne perd pas ce qui est payé.
                        with (opts.out / "resultats.jsonl").open("a", encoding="utf-8") as file:
                            file.write(json.dumps(row, ensure_ascii=False) + "\n")
                    print(f"{'ok' if row['ok'] else 'KO'}  {row['agent']:<8} {row['task']:<20} {row['seconds']:>6} s  {row.get('steps', '?')} étapes  {row['stop']}"
                          + (f"  total {spent:.2f} $" if opts.prices else "") + ("" if row["ok"] else f"\n      {row['failure']}"), flush=True)
                    # Les tâches déjà en route finiront : leur coût probable compte dans le plafond.
                    if opts.budget and spent + opts.jobs * spent / len(rows) >= opts.budget:
                        cancel(waiting)
            except BaseException:  # Ctrl+C compris : ne rien lancer de plus.
                cancel(waiting)
                raise
    finally:
        shutil.rmtree(root, ignore_errors=True)
    if lost:
        print(f"\nArrêt : le service refuse les demandes. {len(jobs) - len(rows)} passages sur {len(jobs)} manquent.")
    elif len(rows) < len(jobs):
        print(f"\nArrêt au plafond : {spent:.2f} $ sur {opts.budget:.2f} $, {len(rows)} passages sur {len(jobs)}.")
    if not rows:
        sys.exit(1)
    rows.sort(key=lambda row: (names.index(row["task"]), row["run"], list(agents).index(row["agent"])))
    text = (f"Modèle : `{profile['model']}`, effort {profile['effort']}. " if profile else "") + f"{len(names)} tâches, {opts.runs} passage(s).\n\n{table(rows)}\n"
    print("\n" + text)
    if opts.out:
        (opts.out / "resultats.jsonl").write_text("".join(json.dumps(row, ensure_ascii=False) + "\n" for row in rows), encoding="utf-8")
        (opts.out / "tableau.md").write_text(text, encoding="utf-8")


if __name__ == "__main__":
    main()
