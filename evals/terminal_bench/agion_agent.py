"""Agion dans Harbor : un essai lance agion-eval une fois, dans le conteneur de la tâche.

Tout ce qui sert au diagnostic va dans /logs/agent, que Harbor rapporte :
  reglages.json  les réglages, sans clé
  trace.json     la conversation complète, réécrite à chaque étape : elle reste même si le temps est écoulé
  sortie.txt     les avertissements, les résumés du contexte, puis la ligne RESULT
Les appels au modèle passent par meter.py, sur l'hôte : la clé n'entre jamais dans un conteneur.
"""
import json
import os
import pathlib
import shlex

from harbor.agents.installed.base import BaseInstalledAgent, with_prompt_template

BUNDLE = pathlib.Path(os.environ.get("AGION_BUNDLE", "agion.tar.gz"))
PORT, TOKEN = os.environ.get("METER_PORT", "18788"), os.environ.get("METER_TOKEN", "")
METER_LOG = pathlib.Path(os.environ.get("METER_LOG", "calls.jsonl"))
MODEL = "deepseek/deepseek-v4.1-flash"
LOGS, HOME = "/logs/agent", "/installed-agent/agion"
# Le relais tourne dans un conteneur publié sur cette seule adresse, celle de Docker sur l'hôte :
# les conteneurs le joignent sans ouvrir le pare-feu, et Internet non.
HOST = os.environ.get("METER_HOST", "172.17.0.1")


def settings(trial, token):
    """Les réglages d'origine d'Agion, sauf ce que le conteneur impose."""
    return {
        "model": {"provider": "api", "active_profile": "banc", "profiles": [{
            "id": "banc", "name": "Banc", "base_url": f"http://{HOST}:{PORT}/{token}/{trial}/v1", "model": MODEL,
            "context_window": 1000000, "max_steps": 500}]},  # Le plus qu'Agion accepte.
        "agent": {"reasoning_effort": "high", "sandbox_enabled": False},  # Le conteneur est déjà un bac à sable.
        # Sans web : le classement compte comme échec une réponse trouvée en ligne.
        "tools": {"search_enabled": False, "fetch_enabled": False,
                  "disabled": ["browse", "browser_session", "computer", "screenshot", "clipboard", "open_path"]},
    }


class Agion(BaseInstalledAgent):
    @staticmethod
    def name():
        return "agion"

    def get_version_command(self):
        return f"cat {HOME}/version"

    async def install(self, environment):
        await environment.upload_file(BUNDLE, "/installed-agent/agion.tar.gz")
        await self.exec_as_root(environment, command=f"tar xzf /installed-agent/agion.tar.gz -C /installed-agent && rm /installed-agent/agion.tar.gz && chmod -R a+rX {HOME} && mkdir -p {LOGS} && chmod 777 {LOGS}")

    @with_prompt_template
    async def run(self, instruction, environment, context):
        trial = self.logs_dir.parent.name
        shown, real = (shlex.quote(json.dumps(settings(trial, token))) for token in ("x", TOKEN))
        command = (
            f"printf %s {shlex.quote(instruction)} > {LOGS}/demande.md; "
            f"printf %s {shown} > {LOGS}/reglages.json; printf %s {real} > /tmp/agion-reglages.json; "
            f"export AGION_EVAL_USER_CONFIG=/tmp/agion-reglages.json AGION_EVAL_PROFILE=banc AGION_EVAL_KEY=aucune "
            f"AGION_EVAL_TRACE={LOGS}/trace.json AGION_EVAL_ANYWHERE=1 AGION_EVAL_STAY=1; "
            f': > {LOGS}/sortie.txt; {HOME}/agion-eval --workspace "$(pwd)" --prompt-file {LOGS}/demande.md --resource-dir {HOME}/resources '
            f">> {LOGS}/sortie.txt 2>&1 < /dev/null & pid=$!; "
            # Il reste en vie après sa réponse : les serveurs qu'il a lancés doivent tenir jusqu'aux tests.
            f"while kill -0 $pid 2>/dev/null; do grep -qE '^(RESULT|FAILED) ' {LOGS}/sortie.txt && exit 0; sleep 1; done; "
            f"grep -qE '^RESULT ' {LOGS}/sortie.txt")
        await self.exec_as_agent(environment, command=command)

    def populate_context_post_run(self, context):
        trial, total = self.logs_dir.parent.name, {"in": 0, "out": 0, "cached": 0, "cost": 0.0}
        for line in METER_LOG.read_text().splitlines() if METER_LOG.exists() else []:
            row = json.loads(line)
            if row["trial"] == trial:
                for key in total:
                    total[key] += row.get(key) or 0
        context.n_input_tokens, context.n_output_tokens = total["in"], total["out"]
        context.n_cache_tokens, context.cost_usd = total["cached"], total["cost"]
