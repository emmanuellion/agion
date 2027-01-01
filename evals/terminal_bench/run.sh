#!/usr/bin/env bash
# Lance Terminal-Bench 2.1 avec Agion, en arrière-plan, sur un serveur Linux x86_64 avec Docker.
# supervise.py met en pause et reprend seul si le service tombe. Après un arrêt du serveur,
# relancer sous le même nom : les essais finis sont gardés.
#
#   run.sh NOM [options de harbor]     ex. run.sh essai -k 1 -i terminal-bench/fix-git
#
# Dans $BENCH (défaut ~/agion-bench) : cle (la clé du service, chmod 600), agion.tar.gz, tasks/, venv/.
# BUDGET : arrêt des appels à ce coût, en $ (défaut 25, par nom). PARALLEL : essais à la fois (défaut 3).
# AGION_BUNDLE : un autre paquet. TASKS : un autre dossier de tâches. UNJUDGED=1 avec --disable-verification : les réponses seront notées à part.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
BENCH="${BENCH:-$HOME/agion-bench}"
NAME="${1:?nom du passage}"; shift
RUN="$BENCH/runs/$NAME"
METER="agion-bench-meter-$NAME"
export METER_PORT="${METER_PORT:-18788}" METER_LOG="$RUN/calls.jsonl" AGION_BUNDLE="${AGION_BUNDLE:-$BENCH/agion.tar.gz}"
export HARBOR_TELEMETRY=0 PYTHONPATH="$HERE" PYTHONDONTWRITEBYTECODE=1
KEY_FILE="${KEY_FILE:-$BENCH/cle}"
[ -s "$KEY_FILE" ] || { echo "Pas de clé dans $KEY_FILE" >&2; exit 1; }
if [ -f "$RUN/pid" ] && kill -0 "$(cat "$RUN/pid")" 2>/dev/null; then echo "$NAME tourne déjà" >&2; exit 1; fi

mkdir -p "$RUN"
[ -f "$RUN/token" ] || (umask 077; od -An -N16 -tx1 /dev/urandom | tr -d ' \n' > "$RUN/token")
METER_TOKEN="$(cat "$RUN/token")"; export METER_TOKEN

# Le relais : seul à lire la clé, publié sur l'adresse interne de Docker seulement.
docker rm -f "$METER" >/dev/null 2>&1 || true
docker build -q -t agion-bench-meter - >/dev/null <<'D'
FROM python:3.13-slim
RUN pip install -q --no-cache-dir aiohttp==3.14.5
D
docker run -d --name "$METER" --restart unless-stopped --memory 1g --user "$(id -u):$(id -g)" \
  -p "172.17.0.1:$METER_PORT:18788" \
  -v "$HERE/meter.py:/meter.py:ro" -v "$KEY_FILE:/cle:ro" -v "$RUN:/run-log" \
  -e KEY_FILE=/cle -e METER_LOG=/run-log/calls.jsonl -e METER_TOKEN -e BUDGET="${BUDGET:-25}" ${UPSTREAM:+-e UPSTREAM="$UPSTREAM"} ${MODEL:+-e MODEL="$MODEL"} ${PRICES:+-e PRICES="$PRICES"} \
  agion-bench-meter python /meter.py >/dev/null
# Attendre qu'il écoute, sinon la première vérification du service échouerait.
curl -s -o /dev/null --retry 30 --retry-all-errors --retry-delay 1 "http://172.17.0.1:$METER_PORT/"

# Hors classement : ces deux tâches demandent une machine virtuelle.
# Le serveur a d'autres services : le banc passe après eux.
nohup setsid nice -n 10 "$BENCH/venv/bin/python" "$HERE/supervise.py" "$RUN" "${BUDGET:-25}" -- \
  "$BENCH/venv/bin/harbor" run -p "${TASKS:-$BENCH/tasks/tasks}" -a agion_agent:Agion -m deepseek/deepseek-v4.1-flash --job-name "$NAME" -o "$RUN/jobs" \
  -n "${PARALLEL:-3}" -x '*qemu-startup' -x '*qemu-alpine-ssh' -y -q "$@" >> "$RUN/suivi.log" 2>&1 < /dev/null &
echo $! > "$RUN/pid"
echo "Lancé. État : cat $RUN/etat ; arrêt sans perte : kill $(cat "$RUN/pid") ; rapport : $BENCH/venv/bin/python $HERE/report.py $RUN"
