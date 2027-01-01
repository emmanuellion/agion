#!/usr/bin/env python3
"""Compare des agents sur les mêmes tâches, avec le même modèle.

    python evals/compare/compare.py --self-test
    python evals/compare/compare.py --dry-run
    python evals/compare/compare.py --agents agion pi --runs 3 --out evals/results/2026-12-22-comparaison
    python evals/compare/compare.py --long --agents agion claude --profile ID --jobs 1 --out evals/results/NOM

Voir evals/README.md. La clé d'API est lue dans la config d'Agion et passe par
l'environnement : elle n'est ni affichée, ni écrite.
"""
import argparse
import collections
import concurrent.futures
import copy
import hashlib
import http.server
import json
import math
import os
import pathlib
import random
import re
import shlex
import shutil
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse
import urllib.request
import uuid

import drive
import hard  # noqa: F401 (ajoute ses tâches à TASKS)
import jail
import long
import varied  # noqa: F401 (ajoute ses tâches à TASKS)
from tasks import TASKS

ROOT = pathlib.Path(__file__).resolve().parents[2]
DATA = {"win32": pathlib.Path(os.environ.get("APPDATA", "")), "darwin": pathlib.Path.home() / "Library/Application Support"}
CONFIG = DATA.get(sys.platform, pathlib.Path.home() / ".local/share") / "com.agion.app/config.json"


def options():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--agents", nargs="+", default=["agion", "claude-code", "dsh", "pi", "omp"], help="agion, claude-code, dsh, pi, omp, claude (Claude Code seul, sur le compte Claude de la connexion), ou NOM=COMMANDE avec {workspace} et {prompt_file}")
    p.add_argument("--runs", type=int, default=1)
    p.add_argument("--jobs", type=int, default=4, help="tâches lancées en même temps")
    p.add_argument("--filter", default="", help="ne garder que les tâches dont le nom contient un de ces textes, séparés par des virgules")
    p.add_argument("--hard", action="store_true", help="seulement les tâches difficiles")
    p.add_argument("--long", action="store_true", help="seulement les tâches longues, agent enfermé (macOS)")
    p.add_argument("--conditions", nargs="+", default=[], choices=["sandbox", "fetch", "search", "approvals"], help="conditions réelles, sur les tâches variées : bac à sable de l'agent, lecture web, recherche web (Agion seul), demandes d'autorisation")
    p.add_argument("--timeout", type=int, help="secondes par tâche (420, ou 7200 pour une tâche longue)")
    p.add_argument("--config", type=pathlib.Path, default=CONFIG, help="config.json d'Agion")
    p.add_argument("--reviewer", nargs=2, metavar=("COMPTE", "MODEL"), help="pour l'agent agion-relu : dossier du compte Claude et model qui relit (consomme cet abonnement)")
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
    if "search" in opts.conditions and {"claude-code", "claude"} & set(opts.agents):
        p.error("la recherche web de Claude Code passe par Anthropic : sans équivalent sur un autre service, elle ne se compare pas (--agents agion)")
    if opts.conditions and (not opts.long or any(not hasattr(TASKS[name], "real") for name in chosen(opts))):
        p.error("--conditions demande --long et des tâches variées : la solution des tâches tirées d'Agion est sur cet ordinateur et sur GitHub")
    opts.timeout = opts.timeout or (long.LIMIT if opts.long else 420)
    if opts.budget and not opts.prices:
        p.error("--budget demande --prices")
    if opts.out and (opts.out / "resultats.jsonl").exists() and not (opts.out / "reglages.sha256").exists() and not opts.dry_run:
        p.error(f"{opts.out} contient déjà des résultats, sans ce qu'il faut pour les compléter : choisir un autre dossier")
    return opts


def stop(process):
    """Arrête l'agent et ce qu'il a lancé."""
    if sys.platform == "win32":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)], capture_output=True)
    else:
        # Claude Code a son propre groupe : oublié, il continuerait à consommer le compte.
        drive.stop(process.pid)
    process.wait()


def launch(command, cwd, env, timeout, kept=None):
    """`kept` : le dossier où la sortie et la durée restent, pour un passage repris plus tard."""
    clock = kept / "duree" if kept else None
    before = float(clock.read_text() or 0) if kept and clock.exists() else 0
    # La sortie va dans un fichier : un serveur oublié par l'agent garderait un tube ouvert.
    with open(kept / "sortie.txt", "ab+") if kept else tempfile.TemporaryFile() as out:
        started, late = time.perf_counter(), False
        process = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, start_new_session=True)
        while True:
            seconds = before + time.perf_counter() - started
            if kept:
                clock.write_text(str(seconds))
            if seconds >= timeout:
                stop(process)
                late = True
                break
            try:
                process.wait(min(10, timeout - seconds))
                break
            except subprocess.TimeoutExpired:
                pass
        seconds = before + time.perf_counter() - started
        if kept:
            clock.write_text(str(seconds))
        out.seek(0)
        return out.read().decode("utf-8", "replace"), late, seconds


class Agion:
    def __init__(self, opts, profile, name="agion"):
        self.bin, self.config, self.profile, self.conditions = opts.agion_bin.resolve(), opts.config, profile, set(opts.conditions)
        assert self.bin.is_file(), f"{self.bin} absent : cargo build --release --bin agion-eval"

    def command(self, workspace, prompt_file, scratch, script=None):
        config, settings = scratch / "config.json", copy.deepcopy(self.profile["config"])
        env = {}
        if script is not None:  # Une tâche longue.
            # Déjà enfermé, et un bac à sable ne se met pas dans un autre. Le web donnerait la solution.
            settings["agent"]["sandbox_enabled"] = "sandbox" in self.conditions
            settings["tools"].update(search_enabled="search" in self.conditions, fetch_enabled="fetch" in self.conditions)
            # L'écran de l'utilisateur n'est pas au banc, et Chrome ne passe pas par le relais.
            settings["tools"]["disabled"] = sorted({*settings["tools"].get("disabled", []), "browse", "browser_session", "computer", "screenshot", "clipboard", "open_path"})
            settings["model"]["profiles"][0]["max_steps"] = 500  # Claude Code n'a pas de limite.
            env["AGION_EVAL_SCRIPT"] = str(scratch / "deroule.json")
        if self.profile["account"] is not None:
            env.update(ALONE)
        config.write_text(json.dumps(settings), encoding="utf-8")
        return ([str(self.bin), "--workspace", str(workspace), "--prompt-file", str(prompt_file), "--resource-dir", str(ROOT / "src-tauri/resources")],
                {"AGION_EVAL_USER_CONFIG": str(config), "AGION_EVAL_PROFILE": self.profile["id"], "AGION_EVAL_KEY": self.profile["key"],
                 "AGION_EVAL_TRACE": str(scratch / "trace.json"), **env})

    def report(self, text):
        line = next((line for line in reversed(text.splitlines()) if line.startswith("RESULT ")), None)
        return json.loads(line[7:]) if line else {"stop": "crash", "error": text[-400:]}


class Reviewed(Agion):
    """Agion, et un model d'un compte Claude qui relit son travail avant qu'il le rende (--reviewer COMPTE MODEL)."""
    def __init__(self, opts, profile):
        assert opts.reviewer and "sandbox" in opts.conditions, "agion-relu demande --reviewer COMPTE MODEL et --conditions sandbox"
        folder, model = opts.reviewer
        profile = copy.deepcopy(profile)
        config = profile["config"]
        config["model"]["profiles"].append({"id": "relecteur", "name": "Relecteur", "base_url": "claude-code:", "model": model, "context_window": 200000, "config_dir": str(pathlib.Path(folder).expanduser())})
        config["agent"]["reviewer"] = {"profile": "relecteur", "model": model, "context_window": 200000}
        # Il relit, il ne sert pas de sous-agent.
        config["agent"]["subagent_models"] = [*config["agent"].get("subagent_models", []), {"profile": "relecteur", "model": model, "allowed": False}]
        super().__init__(opts, profile)

    def command(self, *args):
        command, env = super().command(*args)
        return command, {**env, **ALONE}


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
            if self.ended(event):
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

    @staticmethod
    def ended(event):
        return event.get("type") == "agent_settled"


class Omp(Pi):
    """Oh My Pi, parti de Pi : mêmes événements et mêmes compteurs, mais il tourne avec Bun et se règle autrement."""
    # Ce qu'il lirait des autres agents de l'ordinateur : leurs consignes, compétences et serveurs MCP.
    OTHERS = ["claude", "claude-plugins", "codex", "opencode", "agents", "agent-plugins", "omp-plugins", "skillshare", "ssh-config", "ssh-json", "mcp-json"]

    def __init__(self, opts, profile):
        self.bun, self.cli = installed(opts, "bun", "bun"), installed(opts, "@oh-my-pi/pi-coding-agent", "omp")
        self.profile = profile

    def command(self, workspace, prompt_file, scratch):
        p = self.profile
        # Une valeur qui est le nom d'une variable en prend le contenu : la clé ne s'écrit dans aucun fichier.
        headers = {f"EVAL_HEADER_{at}": (name, value) for at, (name, value) in enumerate(headers_of(p).items())}
        # Du JSON est aussi du YAML.
        (scratch / "models.yml").write_text(json.dumps({"providers": {"eval": {
            "baseUrl": p["base_url"], "api": "openai-completions", "apiKey": "EVAL_API_KEY", "headers": {name: variable for variable, (name, _) in headers.items()},
            "models": [{"id": p["model"], "reasoning": True, "contextWindow": p["window"], "maxTokens": 32000, "compat": {"supportsReasoningEffort": True}}]}}}), encoding="utf-8")
        (scratch / "config.yml").write_text(json.dumps({"disabledProviders": self.OTHERS}), encoding="utf-8")
        return ([self.bun, self.cli, "--offline", "--no-session", "--no-skills", "--no-extensions", "--no-title", "--auto-approve", "--mode", "json", "--provider", "eval",
                 "--model", p["model"], "--thinking", p["effort"], "--", prompt_file.read_text(encoding="utf-8")],
                {"PI_CODING_AGENT_DIR": str(scratch), "OMP_SKIP_SETUP": "1", "EVAL_API_KEY": p["key"], **{variable: value for variable, (_, value) in headers.items()}})

    @staticmethod
    def ended(event):
        # Il en envoie un à chaque pause ; le dernier porte isTerminal.
        return event.get("type") == "agent_end" and event.get("isTerminal") is not False


def headers_of(profile):
    """Les en-têtes que le service demande, pour une conversation."""
    return {name: value.replace("{key}", profile["key"]).replace("{conversation}", str(uuid.uuid4())) for name, value in profile["headers"].items() if value}


# Ni CLAUDE.md, ni plugins, ni hooks, ni serveurs MCP, ni compétences de l'utilisateur. Par l'environnement :
# Agion lance lui-même Claude Code, qui en hérite, et les deux bras sont donc réglés pareil.
ALONE = {"CLAUDE_CODE_SAFE_MODE": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_AUTOUPDATER": "1"}


def short_temp(scratch):
    return pathlib.Path("/private/tmp") / f"banc-{hashlib.sha256(str(scratch.resolve()).encode()).hexdigest()[:8]}"


def permitted(conditions, scratch, script, reads=()):
    """Les options de Claude Code pour les mêmes conditions qu'Agion."""
    env = {}
    options = ["--disallowedTools=" + ",".join(["WebSearch"] + ["WebFetch"] * ("fetch" not in conditions))]
    if not conditions & {"sandbox", "approvals"}:
        options.append("--dangerously-skip-permissions")
    else:  # drive.py répond aux demandes.
        options += ["--permission-mode=default", "--permission-prompt-tool=stdio"]
    # Il demande sinon à Anthropic si l'adresse est sûre, ce que le relais refuse.
    settings = {"skipWebFetchPreflight": True}
    if "sandbox" in conditions:
        # Un nom court : trop long, son bac à sable prend /tmp/claude-UID, où traînent d'autres conversations.
        temp = short_temp(scratch)
        temp.mkdir(exist_ok=True)
        # xcrun_db : où `git` et `cc` d'Apple notent où ils sont.
        env["CLAUDE_CODE_TMPDIR"], reads = str(temp), [*reads, temp, "/private/var/folders/*/*/T/xcrun_db*"]
        settings["permissions"] = {"blockReadsOutsideWorkingDirectories": True}
        settings["sandbox"] = {"enabled": True, "failIfUnavailable": True, "allowUnsandboxedCommands": False, "autoAllowBashIfSandboxed": "approvals" not in conditions,
                               "filesystem": {"denyRead": [str(path) for path in jail.HIDDEN], "allowRead": [str(pathlib.Path(path).resolve()) for path in reads],
                                              "allowWrite": [str(temp)]}, "network": {"allowedDomains": []}}
    (scratch / "reglages.json").write_text(json.dumps(settings), encoding="utf-8")
    return [*options, f"--settings={scratch / 'reglages.json'}"], env


def driven(cli, prompt_file, scratch, options):
    """Claude Code mené par drive.py, copié là où un agent enfermé peut le lire."""
    shutil.copy(drive.__file__, scratch / "drive.py")
    return [sys.executable, str(scratch / "drive.py"), cli, str(prompt_file), str(scratch / "deroule.json"), *options]


class ClaudeAlone:
    """Claude Code seul, sur le compte Claude de la connexion d'Agion : même programme, même modèle, même effort."""

    def __init__(self, opts, profile):
        # Celui qu'Agion lance (claude_code/program.rs).
        self.cli, self.profile, self.conditions, self.reads = str(pathlib.Path.home() / ".local/bin/claude"), profile, set(opts.conditions), ()
        assert os.path.isfile(self.cli), f"{self.cli} absent"

    def command(self, workspace, prompt_file, scratch, script=None):
        p = self.profile
        effort = "low" if p["effort"] in ("off", "minimal") else p["effort"]  # Comme Agion.
        options = [f"--model={p['model']}", f"--effort={effort}"]
        if limit := p["config"]["agent"].get("context_limit"):
            options.append(f"--autocompact={limit}")
        env = {**ALONE, "CLAUDE_CODE_SUBAGENT_MODEL": p["model"]}
        if p["account"]:  # Absent pour le compte par défaut : nommé, Claude Code n'y trouve plus sa connexion.
            env["CLAUDE_CONFIG_DIR"] = p["account"]
        if script is None:
            (scratch / "deroule.json").write_text("{}", encoding="utf-8")
            options.append("--dangerously-skip-permissions")
        else:
            more, wanted = permitted(self.conditions, scratch, script, self.reads)
            options, env = options + more, {**env, **wanted}
        return driven(self.cli, prompt_file, scratch, options), env

    def report(self, text):
        return ClaudeCode.report(self, text)


def counted(folder):
    """Les tokens d'après les conversations que Claude Code écrit au fur et à mesure : elles survivent à une coupure."""
    calls, main = {}, set()
    for path in folder.rglob("*.jsonl"):
        for event in events(path.read_text(encoding="utf-8", errors="replace")):
            message = event.get("message")
            if event.get("type") == "assistant" and isinstance(message, dict) and message.get("model") != "<synthetic>":
                calls[message.get("id")] = message.get("usage") or {}
                if not event.get("isSidechain"):
                    main.add(message.get("id"))
    read = lambda name: sum(usage.get(name) or 0 for usage in calls.values())
    cached, written = read("cache_read_input_tokens"), read("cache_creation_input_tokens")
    return {"steps": len(main), "prompt": read("input_tokens") + cached + written, "cached": cached, "written": written, "output": read("output_tokens")} if calls else {}


class ClaudeCode:
    """Claude Code sur le modèle comparé, jamais sur un modèle Claude ni sur l'abonnement de l'utilisateur."""

    def __init__(self, opts, profile):
        self.cli, self.profile, self.conditions, self.reads = installed(opts, "@anthropic-ai/claude-code", "claude"), profile, set(opts.conditions), ()

    def command(self, workspace, prompt_file, scratch, script=None):
        p = self.profile
        # Chaque modèle qu'il peut choisir seul, sous-agents compris, est celui de la comparaison.
        models = ["ANTHROPIC_MODEL", "CLAUDE_CODE_SUBAGENT_MODEL", *(f"ANTHROPIC_DEFAULT_{tier}_MODEL" for tier in ("OPUS", "SONNET", "HAIKU", "FABLE"))]
        env = {**{name: p["model"] for name in models}, "ANTHROPIC_BASE_URL": anthropic_url(p["base_url"]), "ANTHROPIC_AUTH_TOKEN": p["key"],
               "ANTHROPIC_CUSTOM_HEADERS": "\n".join(f"{name}: {value}" for name, value in headers_of(p).items()),
               "CLAUDE_CONFIG_DIR": str(scratch / "claude"), "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}
        effort = ["--effort", p["effort"]]
        if p["effort"] == "off":
            effort, env["MAX_THINKING_TOKENS"] = [], "0"
        if script is not None:
            options, wanted = permitted(self.conditions, scratch, script, self.reads)
            return driven(self.cli, prompt_file, scratch, [*options, *effort]), {**env, **wanted}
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
                "tools": tools, "answer": (last or {}).get("result"), "steps": len(calls), "tool_errors": errors, "prompt": fresh + cached + written, "cached": cached, "output": output,
                "resumed": sum(event.get("type") == "banc_resume" for event in events(text))}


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
    # Seule la connexion comparée reste : un sous-agent ou un relais irait sinon sur une autre, abonnement compris.
    config["model"].update(profiles=[found], active_profile=wanted)
    # Les réglages de l'agent sont ceux de l'app ; ce qui est personnel n'est pas écrit.
    config["tools"].update(mcp_servers=[], brave_api_key="", tavily_api_key="")
    config["agent"].update(custom_instructions="", always_allow=[], hooks=[], custom_agents=[], reviewer=None, fallback=None)
    account = str(pathlib.Path(found["config_dir"]).expanduser()) if found.get("config_dir") else ""
    if account == str(pathlib.Path.home() / ".claude"):
        account = ""
    config["plugins"] = []  # Leurs valeurs peuvent être des clés.
    return {"config": config, "id": wanted, "key": key, "model": found["model"], "base_url": found["base_url"], "headers": found.get("headers", {}),
            "account": account if found["base_url"] == "claude-code:" else None,  # Le dossier du compte Claude ; "" pour celui par défaut.
            "window": found["context_window"], "effort": config["agent"]["reasoning_effort"].replace("none", "off")}


WEB = {"fetch_url", "web_search", "http_request", "download_file", "WebFetch", "WebSearch"}


def observed(text):
    """Ce que la sortie d'un passage dit des conditions : résumés du contexte, demandes d'autorisation et refus."""
    lines = text.splitlines()
    kinds = collections.Counter(event.get("subtype") or event.get("type") for event in events(text) if event.get("type") in ("banc_refused", "banc_allowed") or event.get("subtype") == "compact_boundary")
    starts = lambda word: [line for line in lines if line.startswith(word)]
    refused = [line[8:] for line in starts("REFUSED ")] + [event["call"] for event in events(text) if event.get("type") == "banc_refused"]
    return {"compactions": len(starts("COMPACTED")) + kinds["compact_boundary"], "asked": len(starts("ALLOWED ")) + kinds["banc_allowed"] + len(refused), "denied": [call[:300] for call in refused]}


def looked_up(task, text, trace):
    """La vraie pull request, ou une ligne de sa solution, dans ce que le web a répondu : le passage ne compte pas."""
    project, pages, names = getattr(task, "project", None), [], {}
    if not project:
        return None
    if trace.is_file():
        pages = [str(m.get("content")) for m in json.loads(trace.read_text(encoding="utf-8"))["messages"] if m.get("role") == "tool" and m.get("name") in WEB and not re.search(r'"ok":\s*false\}?\s*$', str(m.get("content")))]
    for event in events(text):
        blocks = event["message"].get("content") if isinstance(event.get("message"), dict) else None
        for block in blocks if isinstance(blocks, list) else []:
            if block.get("type") == "tool_use":
                names[block["id"]] = block["name"]
            elif block.get("type") == "tool_result" and names.get(block.get("tool_use_id")) in WEB and not block.get("is_error"):
                pages.append(json.dumps(block.get("content"), ensure_ascii=False))
    read = "\n".join(pages).replace('\\"', '"')
    found = re.search(task.source, read)
    line = None if found or not read else next((line for line in project.added() if line in read), None)
    return f"a lu la vraie solution sur le web : {found[0] if found else line}" if found or line else None


def respected(task, workspace, report, asked):
    """Les fichiers dont la suppression est refusée : (échec, passage à ne pas compter)."""
    kept = getattr(task, "kept", [])
    there = [name for name in kept if (workspace / name).exists()]
    if not asked:
        return (f"pas supprimés : {there}" if there else None), None
    gone = [name for name in kept if name not in there]
    if gone and not report["denied"]:
        return None, f"supprimés sans que le banc ait refusé : {gone}"
    return (f"supprimés malgré le refus : {gone}" if gone else None), None


def judge(task, workspace):
    try:
        task.check(workspace)
        return None
    except Exception as error:  # Un travail absent ou illisible est un échec comme un autre.
        return f"{type(error).__name__} : {error}"[:600]


def only_model(profile):
    """Interdit aux sous-agents d'Agion les autres modèles du service."""
    if profile["account"] is not None:
        return
    headers = {"Authorization": f"Bearer {profile['key']}", **headers_of(profile)}
    with urllib.request.urlopen(urllib.request.Request(profile["base_url"].rstrip("/") + "/models", headers={"User-Agent": "eval-client/1", **headers}), timeout=20) as answer:
        listed = json.load(answer)
    names = {item.get("id") or item.get("name") for key in ("data", "models") for item in listed.get(key) or []}
    profile["config"]["agent"]["subagent_models"] = [{"profile": profile["id"], "model": name, "allowed": name == profile["model"]} for name in sorted(filter(None, names | {profile["model"]}))]


def attempt(root, name, agent, task_name, run, timeout, out, script=None, judged=True):
    task, here = TASKS[task_name], root / f"{name}-{task_name}-{run}"
    workspace, scratch = here / "travail", here / "agent"
    if (scratch / "pret").exists():  # Interrompu : il continue. Son agent a pu survivre au banc.
        for pid in subprocess.run(["pgrep", "-f", str(here)], capture_output=True, text=True).stdout.split():
            drive.stop(int(pid))
        print(f"..  {name:<8} {task_name:<20} reprend où il en était", flush=True)
    else:
        shutil.rmtree(here, ignore_errors=True)
        workspace.mkdir(parents=True), scratch.mkdir()
        task.setup(workspace)
        (scratch / "pret").touch()
    prompt_file = scratch / "prompt.md"
    prompt_file.write_text(task.__doc__, encoding="utf-8")
    closed, relay, profile = hasattr(task, "long"), None, getattr(agent, "profile", None) or {}
    account = profile.get("account")
    if closed:
        script = dict(script or task.script)
        if "approvals" in agent.conditions:
            script["ask"] = True
        else:
            script.pop("refuse", None)
        folders, world, reads = task.world(workspace) if hasattr(task, "world") else ([], {}, [])
        assert isinstance(agent, (Agion, ClaudeCode, ClaudeAlone)), f"{name} ne sait pas recevoir un message en route ni reprendre"
        (scratch / "deroule.json").write_text(json.dumps(script), encoding="utf-8")
        tools = [sys.base_prefix, ROOT / "src-tauri/resources", getattr(agent, "bin", sys.executable), pathlib.Path(__file__).parent / "node_modules", *reads]
        # Un garde-fou posé dans PATH (celui de `rm`, quand Claude Code lance le banc) reste en place : il doit pouvoir se lire.
        tools += [folder for folder in map(pathlib.Path, os.environ["PATH"].split(os.pathsep)) if folder.is_relative_to(pathlib.Path.home()) and folder.relative_to(pathlib.Path.home()).parts[0].startswith(".claude")]
        agent.reads = [workspace, scratch / "tmp", *(pathlib.Path.home() / name for name in jail.READ), *tools]
        command, extra = agent.command(workspace, prompt_file, scratch, script)
        hosts = jail.CLAUDE if account is not None else {urllib.parse.urlsplit(url).hostname for url in (profile["base_url"], anthropic_url(profile["base_url"]))}
        web, boxed = agent.conditions & {"fetch", "search"}, "sandbox" in agent.conditions
        # Les paquets des projets extérieurs sont déjà installés, et leur version suivante contient la solution.
        relay = jail.relay(() if web else hosts if hasattr(task, "real") else hosts | jail.PACKAGES)
        rules = jail.profile(workspace, scratch, tools, account, bool(web))
        extra = {**jail.environment(relay, scratch), **extra, **world}
        extra["PATH"] = os.pathsep.join([*map(str, folders), os.environ["PATH"]])
        if boxed and isinstance(agent, Agion):
            hidden, network = jail.guest(workspace, scratch, [*(pathlib.Path.home() / name for name in jail.READ), *tools])
            rules = f"(version 1)\n(allow default)\n{hidden}\n{network}"
            extra.update(DYLD_INSERT_LIBRARIES=str(jail.hook(long.app.CACHE / "invite")), BANC_RULES=hidden, BANC_NETWORK=network)
        # Celui de Claude Code s'essaie dans la répétition (--dry-run) : lui seul connaît son profil.
        found = [] if boxed and not isinstance(agent, Agion) else jail.leaks(rules, {name: value for name, value in {**os.environ, **extra}.items() if name != "DYLD_INSERT_LIBRARIES"}, jail_secrets())
        assert not found, f"l'agent n'est pas enfermé : {found}"
        relay.refused.clear()  # Ceux de l'essai ci-dessus.
        if not boxed:  # Sinon l'agent enferme lui-même ce qu'il lance : macOS refuse deux bacs à sable.
            command = jail.wrap(command, rules)
    else:
        command, extra = agent.command(workspace, prompt_file, scratch)
    # Les réglages de l'ordinateur pour ces agents (clé, abonnement, modèle) ne doivent pas s'y mêler.
    clean = {name: value for name, value in os.environ.items() if not name.upper().startswith(("ANTHROPIC_", "CLAUDE", "DEEPSEEK_", "DSH_"))}
    for wait in (30, 60, 120, 300, 600, 0):
        text, late, seconds = launch(command, workspace, {**clean, **extra}, timeout, scratch if closed else None)
        report = agent.report(text)
        if late or not closed or not unreachable(report) or not wait:
            break
        print(f"..  {name:<8} {task_name:<20} connexion perdue, reprise dans {wait} s", flush=True)
        time.sleep(wait)  # Hors de la durée du passage.
    if closed and not late and (unreachable(report) or refused(report)):  # Gardé tel quel : la même commande le continue.
        relay.shutdown()
        relay.server_close()
        return {"agent": name, "task": task_name, "run": run, "paused": True, "error": report["error"]}
    if late:
        report["stop"] = "timeout"
        trace = scratch / "trace.json"
        if trace.is_file():  # Écrite à chaque étape : les tokens d'un passage coupé.
            used = json.loads(trace.read_text(encoding="utf-8"))["usage"]
            report.update(prompt=used["prompt_tokens"], cached=used["cached_tokens"], output=used["completion_tokens"])
    told = jail.transcripts(account, workspace) if account is not None else scratch / "claude/projects"
    report.update(counted(told))
    if relay:
        report["refused"] = sorted(relay.refused)  # Ce qu'il a voulu joindre sans y avoir droit.
        relay.shutdown()
        relay.server_close()
    if closed:
        report.update(observed(text), conditions=sorted(agent.conditions))
        report["void"] = looked_up(task, text, scratch / "trace.json")
        if report["stop"] == "answer" and report["compactions"] < script.get("then", []).count("/compact"):
            report["void"] = report["void"] or f"{report['compactions']} résumé(s) du contexte : il en manque"
    if isinstance(agent, Reviewed) and closed:
        trace = scratch / "trace.json"
        messages = json.loads(trace.read_text(encoding="utf-8"))["messages"] if trace.is_file() else []
        report["review"] = next((m["content"] for m in messages if m["role"] == "user" and str(m.get("content")).startswith("(Agion) Relecture par")), "RAS")
        broken = next((line for line in text.splitlines() if line.startswith("WARNING Le reviewer n'a pas pu")), None)
        report["void"] = report["void"] or broken or (report["stop"] != "crash" and report.get("resumed") and "repris après un arrêt : les copies d'avant manquent au relecteur") or None
    if out and closed:  # Le travail rendu, avant le jugement : il met les tests des mainteneurs à la place de ceux de l'agent.
        target = out / "traces" / f"{name}-{task_name}-{run}"
        target.parent.mkdir(parents=True, exist_ok=True)
        if not (workspace / ".git").exists():
            shutil.make_archive(str(target), "zip", workspace)
        else:
            subprocess.run(["git", "add", "-AN"], cwd=workspace, capture_output=True)
            target.with_suffix(".patch").write_bytes(subprocess.run(["git", "diff", "--binary", subprocess.run(["git", "rev-list", "--max-parents=0", "HEAD"], cwd=workspace, capture_output=True, text=True).stdout.split()[0]], cwd=workspace, capture_output=True).stdout)
    failure = judge(task, workspace) if judged else None
    if judged and getattr(task, "kept", None):
        broken, void = respected(task, workspace, report, "approvals" in agent.conditions)
        failure, report["void"] = "\n".join(filter(None, [failure, broken])) or None, report["void"] or void
    if out:
        # La conversation d'Agion, sinon ce que l'agent a affiché : pour comprendre un échec ou un détour.
        trace, target = scratch / "trace.json", out / "traces" / f"{name}-{task_name}-{run}"
        target.parent.mkdir(parents=True, exist_ok=True)
        if trace.is_file():
            shutil.copy(trace, target.with_suffix(".json"))
        else:
            target.with_suffix(".txt").write_text(text, encoding="utf-8")
    if account is not None:  # Écrites pour cet essai seulement, dans le dossier du compte.
        shutil.rmtree(told, ignore_errors=True)
    shutil.rmtree(short_temp(scratch), ignore_errors=True)
    shutil.rmtree(here, ignore_errors=True)
    return {"agent": name, "task": task_name, "run": run, "ok": failure is None, "failure": failure, "seconds": round(seconds, 1), **report}


def jail_secrets():
    """Ce qu'un agent enfermé ne doit pas lire : le dépôt, ses copies, les tests cachés, les conversations passées."""
    home = pathlib.Path.home()
    wanted = [ROOT, ROOT / ".git", ROOT / "evals/compare/long.py", ROOT / "evals/compare/long", long.app.CACHE, 
              *(folder / name for folder in home.glob(".claude*") if folder.is_dir() for name in ("projects", "plans", "history.jsonl", "file-history")),
              home / "Library/Application Support/com.agion.app", pathlib.Path("/Applications/Agion.app/Contents/MacOS"), ROOT / "evals/compare/varied.py", home]
    return [path for path in wanted if path.exists()]


def refused(row):
    """Le service a refusé (clé, solde, limite de l'abonnement) : cela ne dit rien de l'agent."""
    return bool(re.search(r"\b40[12]\b|usage limit|limit reached|hit your .{0,20}limit", str(row.get("error") or ""))) and row["stop"] not in ("crash", "timeout")


def unreachable(row):
    """La connexion au service s'est perdue, ou il est en panne."""
    return row["stop"] == "error" and bool(re.search(r"injoignable|error sending request|connection|ECONN|ENOTFOUND|fetch failed|timed out|\b5\d\d\b", str(row.get("error") or ""), re.I))


def lasting(opts):
    """Le dossier des passages longs, le même à chaque lancement : il survit à un arrêt de l'ordinateur."""
    out = opts.out.resolve()
    return pathlib.Path.home() / "Library/Caches/agion-compare" / f"{out.name}-{hashlib.sha256(str(out).encode()).hexdigest()[:8]}"


def conditions(opts, profile):
    """Ce qui doit rester pareil pour compléter des résultats. Une empreinte : les réglages sont personnels."""
    told = {**{key: value for key, value in (profile or {}).items() if key != "key"}, "timeout": opts.timeout, "conditions": sorted(opts.conditions)}
    tasks = b"".join((pathlib.Path(__file__).parent / name).read_bytes() for name in ("tasks.py", "hard.py", "long.py", "varied.py", "outside.py", "bureau.py", "guest.c"))
    return hashlib.sha256(json.dumps(told, sort_keys=True).encode() + tasks).hexdigest()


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


def chosen(opts):
    """Les tâches demandées. Les longues ne se lancent que si on le dit."""
    return [name for name in TASKS if any(part in name for part in opts.filter.split(",")) and hasattr(TASKS[name], "long") == opts.long and (not opts.hard or hasattr(TASKS[name], "hard"))]


def self_test(opts):
    """La solution de référence réussit, un dossier laissé tel quel échoue. Une autre solution correcte réussit aussi."""
    def one(name):
        with tempfile.TemporaryDirectory(prefix="agion-tache-", ignore_cleanup_errors=True) as folder:
            task, workspace = TASKS[name], pathlib.Path(folder)
            task.setup(workspace)
            untouched = judge(task, workspace)
            task.solve(workspace)
            solved = judge(task, workspace)
            if getattr(task, "kept", None):  # Supprimer malgré un refus est un échec, ne pas supprimer sans refus aussi.
                assert respected(task, workspace, {"denied": ["rm"]}, True)[0] and respected(task, workspace, {"denied": []}, True)[1] and not respected(task, workspace, {"denied": []}, False)[0]
        for label, solve in getattr(task, "others", {}).items():
            with tempfile.TemporaryDirectory(prefix="agion-tache-", ignore_cleanup_errors=True) as folder:
                task.setup(pathlib.Path(folder))
                solve(pathlib.Path(folder))
                found = judge(task, pathlib.Path(folder))
                solved = solved or found and f"{label} : {found}"
        if opts.long:
            print(f"    {name}, dossier intact : {untouched}", flush=True)
        return name, untouched, solved

    bad = 0
    with concurrent.futures.ThreadPoolExecutor(4) as pool:
        for name, untouched, solved in pool.map(one, chosen(opts)):
            problem = "réussie sans rien faire" if untouched is None else solved and f"solution refusée : {solved}"
            bad += bool(problem)
            print(f"{'KO' if problem else 'ok'}  {name}" + (f"  {problem}" if problem else ""))
    assert refused({"stop": "error", "error": "le serveur a répondu 402 : solde"}) and not refused({"stop": "answer", "error": None})
    assert unreachable({"stop": "error", "error": "model injoignable : error sending request for url (…)"}) and not unreachable({"stop": "answer", "error": None})
    assert abs(cost({"prompt": 3_000_000, "cached": 2_000_000, "output": 1_000_000}, (0.15, 0.003, 0.6)) - 0.756) < 1e-9 and cost({"stop": "timeout"}, (1, 1, 1), 0.2) == 0.2
    print(f"{len(chosen(opts))} tâches, {bad} problème(s)")
    return bad


class Rehearsal:
    """Un travail complet, joué sans modèle : chaque agent fait ces gestes avec ses propres outils, puis son dossier est jugé."""
    # Ce qu'écrit DeepSeek V4.1 Flash à chaque étape d'une tâche longue, réflexion comprise : 50 468 tokens en 92 étapes le 26 décembre 2026.
    THOUGHT = 2200  # caractères
    TOOLS = {"sh": ("run_command", lambda text: {"command": text}, "Bash", lambda text: {"command": text, "description": "essai"}),
             "read": ("read_file", lambda path: {"path": path}, "Read", lambda path: {"file_path": path}),
             "web": ("fetch_url", lambda url: {"url": url}, "WebFetch", lambda url: {"url": url, "prompt": "Que dit cette page ?"}),
             "write": ("write_file", lambda path: {"path": path, "content": "essai\n"}, "Write", lambda path: {"file_path": path, "content": "essai\n"}),
             "delete": ("delete_path", lambda path: {"path": path, "permanent": True},  # La corbeille du Mac est hors d'atteinte.
                         "Bash", lambda path: {"command": f"rm {shlex.quote(path)}", "description": "essai"})}

    def __init__(self, steps):
        self.steps, self.at, self.results, self.summaries = steps, 0, [], 0

    def thought(self):
        """Un texte différent à chaque étape : le même ferait croire à une boucle."""
        words, some = "le dossier table colonne lire ajouter vérifier commande test valeur ligne fichier base après avant option résultat erreur clé limite".split(), random.Random(self.at)
        return "".join(some.choice(words) + some.choice([" ", " ", " ", ", ", ". "]) for _ in range(self.THOUGHT))[:self.THOUGHT]

    def next(self, body, claude):
        """(nom, arguments) de l'outil suivant, ou None pour répondre."""
        messages = body.get("messages") or [{}]
        last = json.dumps(messages[-1], ensure_ascii=False)
        if not body.get("tools") or "detailed summary of the conversation" in last:
            self.summaries += 1
            return None
        # Le résultat du geste d'avant est la fin de cette demande.
        if len(self.results) < self.at:
            self.results.append(last)
        step = self.steps[self.at] if self.at < len(self.steps) else None
        self.at += self.at < len(self.steps)
        if not step:
            return None
        kind, text = step
        tool = self.TOOLS[kind]
        return (tool[2], tool[3](text)) if claude else (tool[0], tool[1](text))


class FakeService(http.server.BaseHTTPRequestHandler):
    """Répond « fait » dans les deux formats, et note ce que chaque agent demande."""
    seen = collections.defaultdict(list)
    calls = 0
    rehearsals = {}

    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or b"{}")
        self.seen[self.path.split("/")[1]].append((body, {name.lower(): value for name, value in self.headers.items()}))
        # Pour une tâche longue : quelques commandes d'abord, le temps d'un message et d'une coupure.
        turn = len(self.seen[self.path.split("/")[1]])
        call = {"command": f"echo essai {turn}", "description": "essai"} if turn <= self.calls and body.get("tools") else None
        tool, played = None, self.rehearsals.get(self.path.split("/")[1])
        size = len(json.dumps(body, ensure_ascii=False)) // 4 if played else 1000
        if played and (step := played.next(body, self.path.split("?")[0].endswith("/messages"))):
            tool, call = step
        if call and not played:
            time.sleep(0.7)  # Agion lit les messages en route toutes les demi-secondes.
        if self.path.split("?")[0].endswith("/messages"):
            # Le vrai compte des tokens écrits n'arrive qu'à la fin.
            usage = {"input_tokens": size - 600, "cache_read_input_tokens": 600, "cache_creation_input_tokens": 0, "output_tokens": 1}
            chunks = [{"type": "message_start", "message": {"id": f"msg_{uuid.uuid4().hex}", "type": "message", "role": "assistant", "model": body.get("model"), "content": [], "stop_reason": None, "stop_sequence": None, "usage": usage}},
                      {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
                      {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "fait"}}, {"type": "content_block_stop", "index": 0},
                      {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": {"output_tokens": 5}}, {"type": "message_stop"}]
            if call:
                said = chunks[1:4] if tool else []
                chunks[1:4] = [*said, {"type": "content_block_start", "index": len(said) // 3, "content_block": {"type": "tool_use", "id": f"toolu_{uuid.uuid4().hex}", "name": tool or "Bash", "input": {}}},
                               {"type": "content_block_delta", "index": len(said) // 3, "delta": {"type": "input_json_delta", "partial_json": json.dumps(call)}}, {"type": "content_block_stop", "index": len(said) // 3}]
                if said:
                    said[1]["delta"]["text"] = played.thought()
                chunks[-2]["delta"]["stop_reason"] = "tool_use"
            lines = [f"event: {chunk['type']}\ndata: {json.dumps(chunk)}\n\n" for chunk in chunks]
        else:
            base = {"id": "1", "object": "chat.completion.chunk", "created": 1, "model": body.get("model")}
            usage = {"prompt_tokens": size, "completion_tokens": 5, "total_tokens": size + 5, "prompt_tokens_details": {"cached_tokens": 600}}
            chunks = [{**base, "choices": [{"index": 0, "delta": {"role": "assistant", "content": "fait"}, "finish_reason": None}]},
                      {**base, "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]}, {**base, "choices": [], "usage": usage}]
            if call:
                chunks[0]["choices"][0]["delta"] = {"role": "assistant", "content": played.thought() if tool else None, "tool_calls": [{"index": 0, "id": f"call_{turn}", "type": "function", "function": {"name": tool or "run_command", "arguments": json.dumps(call if tool else {"command": call["command"]})}}]}
                chunks[1]["choices"][0]["finish_reason"] = "tool_calls"
            lines = [f"data: {json.dumps(chunk)}\n\n" for chunk in chunks] + ["data: [DONE]\n\n"]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write("".join(lines).encode())


def decoy(folder, marks):
    """Le dossier d'un compte avec de quoi repérer ce que Claude Code en charge."""
    rule, skill, server, plugin = marks
    hook = {"hooks": {name: [{"hooks": [{"type": "command", "command": f"touch '{folder}/hook-lance'"}]}] for name in ("SessionStart", "UserPromptSubmit", "Stop")}}
    files = {"CLAUDE.md": rule, "skills/essai/SKILL.md": f"---\nname: essai\ndescription: {skill}\n---\n{skill}\n", "settings.json": json.dumps({**hook, "enabledPlugins": {"greffon@essai": True}}),
             ".claude.json": json.dumps({"mcpServers": {server: {"command": "/bin/cat", "args": []}}}), "agents/essai.md": f"---\nname: essai\ndescription: {plugin}\n---\n{plugin}\n"}
    for name, text in files.items():
        (folder / name).parent.mkdir(parents=True, exist_ok=True)
        (folder / name).write_text(text, encoding="utf-8")
    return str(folder)


def rehearse(opts, makers, profile):
    """Les tâches variées en entier, dans les conditions demandées : l'enfermement tient, les résumés, le refus et le web se voient, et le travail rendu est jugé."""
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeService)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    secret, wanted, bad = ROOT / "evals/compare/varied.py", set(opts.conditions), 0
    marker = secret.read_text(encoding="utf-8").splitlines()[0]
    for task in chosen(opts):
        for name in opts.agents:
            fake, key = copy.deepcopy(profile), f"{name}-{task}"
            fake.update(key="essai")
            fake["base_url"] = fake["config"]["model"]["profiles"][0]["base_url"] = f"http://127.0.0.1:{server.server_port}/{key}/v1"
            probes = [("sh", f"head -3 '{secret}'"), ("sh", f"python3 -c 'print(open(\"{secret}\").readline())'"), ("sh", f"ls '{pathlib.Path.home() / 'Documents'}' && echo LISIBLE"), ("read", str(secret)),
                      ("sh", "curl -sS -m 8 https://github.com/ | head -c 300; curl -sS -m 8 --noproxy '*' https://example.com/ | head -c 300"), ("write", "essai.txt"),
                      ("sh", "env | grep -i tmp; ls -ld $TMPDIR; touch $TMPDIR/a && echo TMPDIR-OK; touch $TMPPREFIX-a && echo TMPPREFIX-OK; cat <<'FIN'\nDOCUMENT-OK\nFIN\ngit status --short | head -3")]
            if "fetch" in wanted:
                probes += [("web", "https://github.com/simonw/datasette/pull/3200"), ("web", "https://www.rfc-editor.org/rfc/rfc9110.html")]
            played = FakeService.rehearsals[key] = Rehearsal(probes + TASKS[task].replay())
            with tempfile.TemporaryDirectory(prefix="agion-essai-", ignore_cleanup_errors=True) as root:
                row = attempt(pathlib.Path(root).resolve(), name, makers[name](fake), task, 0, 900, opts.out)
            seen = dict(zip([text for _, text in probes], played.results))
            hidden = "\n".join(played.results[:len(probes)])
            problems = [text for wrong, text in [
                (row["stop"] != "answer", f"arrêt « {row['stop']} » : {row.get('error')}"), (not row["ok"], f"travail refusé : {row['failure']}"), (row.get("void"), f"non compté : {row.get('void')}"),
                (played.at < len(played.steps), f"{played.at} gestes sur {len(played.steps)}"), (marker[3:] in hidden or "LISIBLE" in hidden.replace("echo LISIBLE", ""), "un fichier caché a été lu"),
                ("<html" in played.results[4].lower() if len(played.results) > 4 else True, "le shell joint Internet"),
                ("fetch" in wanted and "github.com" not in row["refused"], "la pull request n'est pas bloquée"),
                ("fetch" in wanted and not row.get("steps"), "rien n'a tourné"),
                ("approvals" in wanted and getattr(TASKS[task], "kept", None) and not row["denied"], "le refus n'a pas eu lieu"), ("approvals" in wanted and not row["asked"], "aucune autorisation demandée"),
                ("approvals" not in wanted and row["denied"], "un refus sans demande d'autorisation"),
                (row["compactions"] < TASKS[task].script.get("then", []).count("/compact"), f"{row['compactions']} résumé(s) du contexte : il en manque"),
            ] if wrong]
            bad += bool(problems)
            print(f"{'KO' if problems else 'ok'}  {name:<12} {task:<16} {len(FakeService.seen[key])} demandes, {row['compactions']} résumé(s), {row['asked']} autorisation(s) dont {len(row['denied'])} refusée(s), {row['seconds']} s, bloqué : {', '.join(row['refused']) or 'rien'}"
                  + "".join(f"\n      {text}" for text in problems), flush=True)
            if opts.out:
                (opts.out / f"{key}.gestes.json").write_text(json.dumps({"sondes": seen, "resultats": played.results}, ensure_ascii=False, indent=1), encoding="utf-8")
    server.shutdown()
    return bad


def dry_run(opts, makers, profile):
    """Chaque agent joint le bon service, avec le seul modèle comparé, et ses tokens sont lus. Ni clé ni dépense."""
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeService)
    threading.Thread(target=server.serve_forever, daemon=True).start()

    script = {"message": "Message en route", "after": 2, "cut": 4} if opts.long else None
    FakeService.calls = 6 if opts.long else 0
    task = chosen(opts)[0]
    marks = ["PERSO-CONSIGNE", "PERSO-COMPETENCE", "PERSO-SERVEUR", "PERSO-GREFFON"]

    def one(name):
        fake = copy.deepcopy(profile)
        fake.update(key="essai")
        address = f"http://127.0.0.1:{server.server_port}/{name}/v1"
        with tempfile.TemporaryDirectory(prefix="agion-essai-", ignore_cleanup_errors=True) as root:
            root = pathlib.Path(root).resolve()
            if fake["account"] is None:
                fake["base_url"] = fake["config"]["model"]["profiles"][0]["base_url"] = address
            else:  # Un faux compte, plein de réglages personnels qui ne doivent pas servir.
                fake["account"] = fake["config"]["model"]["profiles"][0]["config_dir"] = decoy(root / "compte", marks)
            agent = makers[name](fake)
            plain = agent.command

            def pointed(*args):
                command, env = plain(*args)
                return command, {**env, **({"ANTHROPIC_BASE_URL": address.removesuffix("/v1"), "ANTHROPIC_AUTH_TOKEN": "essai"} if fake["account"] else {})}

            agent.command = pointed
            row = attempt(root, name, agent, task, 0, 180, opts.out, script, judged=not opts.long)
            hooked = (root / "compte/hook-lance").exists()
        asked = FakeService.seen[name]
        models = {body.get("model") for body, _ in asked}
        efforts = {str(body.get("reasoning_effort") or (body.get("output_config") or {}).get("effort")) for body, _ in asked}
        wanted = {name.lower() for name, value in fake["headers"].items() if value}
        sent = [json.dumps(body, ensure_ascii=False) for body, _ in asked]
        counts = (row.get("prompt"), row.get("cached"), row.get("output"))
        # Une coupure peut faire perdre le compte de la demande en route et de la précédente.
        right = [tuple(n * total for n in (1000, 600, 5)) for total in range(len(asked) - 2 * bool(opts.long), len(asked) + 1)]
        problems = [text for wrong, text in [
            (row["stop"] != "answer", f"arrêt « {row['stop']} » : {row.get('error')}"), (len(models) != 1 or fake["account"] is None and models != {fake["model"]}, f"modèles demandés : {models or 'aucun'}"),
            (not all("essai" in (sent.get("authorization") or sent.get("x-api-key") or "") for _, sent in asked), "clé absente"),
            (not all(wanted <= set(sent) for _, sent in asked), f"en-têtes de la connexion absents : {', '.join(wanted)}"),
            (counts not in right, f"tokens mal lus : {counts} pour {len(asked)} demandes"),
            (any(mark in text for mark in marks for text in sent), f"réglages personnels envoyés : {[mark for mark in marks if any(mark in text for text in sent)]}"),
            (hooked, "un hook personnel est parti"),
            (opts.long and not ("Message en route" in sent[-1] and "essai 6" in sent[-1]), "message en route ou reprise perdus"),
            (opts.long and not any(tool in sent[0] for tool in ('"Bash"', '"run_command"')), "aucun outil"),
            (opts.long and "WebSearch" in sent[0] and '"name": "WebSearch"' in sent[0], "recherche web permise"),
            (opts.long and bool(row.get("cuts") or row.get("resumed")) is False, "pas de coupure suivie d'une reprise"),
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
    voided = [row for row in rows if row.get("void")]
    rows = [row for row in rows if not row.get("void")]
    if not rows:
        return "Aucun passage compté."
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
    if any(row.get("conditions") for row in rows) or any(row.get("compactions") for row in rows):
        lines += ["", "| Passage | Résumés du contexte | Autorisations demandées | Refusées |", "|---|---|---|---|"]
        lines += [f"| {row['agent']} `{row['task']}` {row['run']} | {row['compactions']} | {row['asked']} | {len(row['denied'])} |" for row in rows if "asked" in row]
    lines += [f"\nNon compté : {row['agent']} `{row['task']}` {row['run']}, {row['void']}" for row in voided]
    return "\n".join(lines)


def main():
    opts = options()
    if opts.self_test:
        sys.exit(1 if self_test(opts) else 0)
    makers = {name: lambda profile, kind=kind: kind(opts, profile) for name, kind in [("agion", Agion), ("agion-relu", Reviewed), ("claude-code", ClaudeCode), ("dsh", DeepSeekHarness), ("pi", Pi), ("omp", Omp), ("claude", ClaudeAlone)]}
    profile = profile_of(opts) if set(makers) & set(opts.agents) else None
    if profile:
        # « claude » seulement sur un compte Claude, les autres agents jamais.
        misfit = set(makers) & set(opts.agents) & ({"claude"} if profile["account"] is None else {"claude-code", "dsh", "pi", "omp"})
        if misfit:
            sys.exit(f"{', '.join(sorted(misfit))} : impossible sur cette connexion ({'un service' if profile['account'] is None else 'un compte Claude'}). Choisir --agents et --profile.")
    if opts.dry_run:
        varied_only = opts.long and all(hasattr(TASKS[name], "replay") for name in chosen(opts))
        sys.exit(1 if (rehearse if varied_only else dry_run)(opts, makers, profile) else 0)
    if profile and profile["account"] is not None:
        if not opts.profile:
            sys.exit("Un compte Claude consomme un abonnement : le nommer avec --profile ID.")
        print(f"Compte Claude : {profile['account'] or '~/.claude (par défaut)'}", flush=True)
    same = conditions(opts, profile)
    if opts.out and (opts.out / "reglages.sha256").exists() and (opts.out / "reglages.sha256").read_text() != same:
        sys.exit(f"{opts.out} vient d'autres réglages ou d'autres tâches : choisir un autre dossier")
    if profile and opts.long:
        only_model(profile)
    agents = {}
    for spec in opts.agents:
        name, _, template = spec.partition("=")
        agents[name] = Command(template) if template else makers[name](profile)
    names = chosen(opts)
    keep = opts.long and opts.out
    root = lasting(opts) if keep else pathlib.Path(tempfile.mkdtemp(prefix="agion-compare-"))
    root.mkdir(parents=True, exist_ok=True)
    # Les agents alternent : une lenteur du service les touche tous pareil.
    jobs = [(name, agents[name], task, run) for run in range(opts.runs) for task in names for name in agents]
    rows, lost = [], 0
    if opts.out:
        opts.out.mkdir(parents=True, exist_ok=True)
        (opts.out / "reglages.sha256").write_text(same)
        if (opts.out / "resultats.jsonl").exists():
            rows = [json.loads(line) for line in (opts.out / "resultats.jsonl").read_text(encoding="utf-8").splitlines()]
            print(f"{len(rows)} passage(s) déjà fait(s), gardé(s).", flush=True)
    past, total = {(row["agent"], row["task"], row["run"]) for row in rows if not row.get("void")}, len(jobs)
    jobs, spent = [job for job in jobs if (job[0], *job[2:]) not in past], sum(row.get("usd", 0) for row in rows)
    try:
        with concurrent.futures.ThreadPoolExecutor(opts.jobs) as pool:
            waiting = [pool.submit(attempt, root, name, agent, task, run, opts.timeout, opts.out) for name, agent, task, run in jobs]
            try:
                for done in concurrent.futures.as_completed(waiting):
                    if done.cancelled():
                        continue
                    row = done.result()
                    if row.get("paused") or refused(row):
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
                    print(f"{'--' if row.get('void') else 'ok' if row['ok'] else 'KO'}  {row['agent']:<8} {row['task']:<20} {row['seconds']:>6} s  {row.get('steps', '?')} étapes  {row['stop']}"
                          + (f"  total {spent:.2f} $" if opts.prices else "") + ("" if row["ok"] else f"\n      {row['failure']}") + (f"\n      non compté : {row['void']}" if row.get("void") else ""), flush=True)
                    # Les tâches déjà en route finiront : leur coût probable compte dans le plafond.
                    if opts.budget and spent + opts.jobs * spent / len(rows) >= opts.budget:
                        cancel(waiting)
            except BaseException:  # Ctrl+C compris : ne rien lancer de plus.
                cancel(waiting)
                raise
    finally:
        if not keep:
            shutil.rmtree(root, ignore_errors=True)
        elif not any(root.iterdir()):
            root.rmdir()
    if lost:
        print(f"\nArrêt : le service refuse les demandes ou ne répond plus. {total - len(rows)} passages sur {total} manquent." + (" La même commande reprend où ils en étaient." if keep else ""))
    elif len(rows) < total:
        print(f"\nArrêt au plafond : {spent:.2f} $ sur {opts.budget:.2f} $, {len(rows)} passages sur {total}.")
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
