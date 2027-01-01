#!/usr/bin/env bash
# Les quatre bancs d'Agion sur le serveur : Terminal-Bench et SWE-Atlas, en petit ou en complet.
#
#   banc.sh preparer                                vérifie tout et fabrique les petits bancs (gratuit)
#   banc.sh versions                                les versions d'Agion prêtes à tester
#   banc.sh construire VERSION                      compile src/ en une nouvelle version
#   banc.sh lancer tb|swe petit|complet NOM [VERSION] [--oui]
#                                                   sans --oui : dit la durée et le coût, et ne lance rien
#   banc.sh etat [NOM]                              où en est un passage (le dernier par défaut)
#   banc.sh arreter NOM | reprendre NOM             sans perdre les essais finis
#   banc.sh resultat NOM                            le score et les causes d'échec
#   banc.sh noter NOM                               note à nouveau un passage SWE-Atlas (les votes acquis sont gardés)
#   banc.sh comparer AVANT[,AVANT2] APRES[,APRES2]  dit si l'écart est réel
#
# Un seul passage à la fois : deux se ralentiraient, et les délais des tâches fausseraient la note.
set -euo pipefail
ICI="$(cd "$(dirname "$0")" && pwd)"
export BENCH="${BENCH:-$HOME/agion-bench}"
cd "$BENCH"
PY=venv/bin/python
FIN='FINI|bloqué|plafond de|arrêté'

dire() { echo "$*" >&2; }
non() { dire "$*"; exit 1; }
nom_sur() { [[ "$1" =~ ^[a-z0-9][a-z0-9.-]{0,40}$ ]] || non "Nom refusé : « $1 ». Minuscules, chiffres, points et tirets."; }
vivant() { [ -f "$1" ] && grep -qa supervise.py "/proc/$(cat "$1")/cmdline" 2>/dev/null; }
actif() { local p; for p in runs/*/pid; do if vivant "$p"; then basename "$(dirname "$p")"; fi; done; }
derniere() { ls -t versions/*.tar.gz 2>/dev/null | head -1 | xargs -r basename -s .tar.gz; }
essais_finis() { find "runs/$1/jobs" -mindepth 3 -maxdepth 3 -name result.json 2>/dev/null | wc -l; }
passage() { [ -f "runs/$1/banc.env" ] || non "Passage inconnu de banc.sh : $1"; . "runs/$1/banc.env"; }

regler() { # BANC TAILLE : ce qui ne change jamais d'un passage à l'autre, pour pouvoir les comparer
  PARALLEL=6
  case "$1-$2" in
    tb-petit)    TASKS="$BENCH/banc/taches/tb-petit";  ESSAIS=3; ATTENDUS=42;  BUDGET=8;  DUREE="environ 40 min";       COUT="environ 4 \$ CommandCode";;
    tb-complet)  TASKS="$BENCH/tasks/tasks";           ESSAIS=3; ATTENDUS=261; BUDGET=35; DUREE="environ 6 h 15";       COUT="environ 22 \$ CommandCode";;
    swe-petit)   TASKS="$BENCH/banc/taches/swe-petit"; ESSAIS=2; ATTENDUS=24;  BUDGET=8;  DUREE="environ 30 min";       COUT="environ 5 \$ CommandCode et 0,3 \$ OpenAI"; NOTATION=2;;
    swe-complet) TASKS="$BENCH/atlas/tasks";           ESSAIS=1; ATTENDUS=124; BUDGET=30; DUREE="environ 2 h 15";       COUT="environ 18 \$ CommandCode et 2 \$ OpenAI"; NOTATION=6;;
    *) non "Banc inconnu : $1 $2 (tb ou swe, petit ou complet)";;
  esac
}

place() { # Go libres sur le disque
  local disque; disque=$(df --output=avail -BG / | tail -1 | tr -dc 0-9)
  [ "$disque" -ge "$1" ] || non "Disque libre insuffisant : $disque Go, il en faut $1."
}

sans_suite() { pkill -fx "bash .*banc\.sh _fin $1" || true; }  # Deux attentes de fin noteraient deux fois.

libre() { # Refuse de partir si le serveur ne peut pas suivre
  local deja memoire
  deja="$(actif)"; [ -z "$deja" ] || non "Un passage tourne déjà : $deja. Attends sa fin ou arrête-le."
  [ -z "$(docker ps -q --filter ancestor=agion-bench-build)" ] || non "Une compilation tourne : attends sa fin."
  memoire=$(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo)
  [ "$memoire" -ge 12000 ] || non "Mémoire libre insuffisante : $memoire Mo, il en faut 12000."
  place 35
}

tirer_images() { # Le serveur efface chaque nuit les images sans conteneur
  xargs -P 3 -I{} sh -c 'docker image inspect "{}" >/dev/null 2>&1 || docker pull -q "{}" >/dev/null || { echo "image absente : {}" >&2; exit 1; }' < atlas/images
}

garder() { pgrep -fx 'bash (.*/)?garde\.sh' >/dev/null || (setsid nohup bash "$ICI/garde.sh" >/dev/null 2>&1 < /dev/null 9>&- &); }

port_libre() { local p; for p in $(seq 18850 18899); do ss -ltnH "sport = :$p" | grep -q . || { echo "$p"; return; }; done; non "Aucun port libre"; }

demarrer() { # NOM : lance ou reprend, avec les réglages de banc.env et le paquet gardé dans le passage
  local nom="$1" options=(-k "$ESSAIS") note
  [ "$BANC" = tb ] || { export UNJUDGED=1; options+=(--disable-verification); dire "Images des dépôts…"; tirer_images; }
  place 35; garder; sans_suite "$nom"
  rm -f "runs/$nom/etat"
  METER_PORT="$(port_libre)" BUDGET="$BUDGET" PARALLEL="$PARALLEL" TASKS="$TASKS" AGION_BUNDLE="$BENCH/runs/$nom/agion.tar.gz" \
    bash bench/run.sh "$nom" "${options[@]}" >/dev/null 9>&-  # Sinon le passage garderait le verrou.
  (setsid nohup bash "$ICI/banc.sh" _fin "$nom" >> "runs/$nom/fin.log" 2>&1 < /dev/null 9>&- &)
  for _ in $(seq 150); do sleep 1; grep -qE "en cours|ne répond pas|$FIN" "runs/$nom/etat" 2>/dev/null && break; done
  if grep -q "ne répond pas" "runs/$nom/etat" && [ -z "${ATTENDRE:-}" ]; then
    note="$(tail -1 "runs/$nom/calls.jsonl" 2>/dev/null | grep -o '"error": .*' | cut -c1-400 || true)"
    arreter "$nom" >/dev/null
    non "Le service du modèle refuse les appels, rien n'est lancé. ${note}
Plus tard : banc.sh reprendre $nom. Pour qu'il attende et parte seul : ATTENDRE=1 banc.sh reprendre $nom"
  fi
  etat "$nom"
}

lancer() {
  local oui="" mots=() mot version nom
  for mot in "$@"; do if [ "$mot" = --oui ]; then oui=1; else mots+=("$mot"); fi; done
  [ "${#mots[@]}" -ge 3 ] || non "Usage : banc.sh lancer tb|swe petit|complet NOM [VERSION] [--oui]"
  BANC="${mots[0]}" TAILLE="${mots[1]}"; nom_sur "${mots[2]}"; nom="$BANC-$TAILLE-${mots[2]}"; version="${mots[3]:-$(derniere)}"
  regler "$BANC" "$TAILLE"
  [ -n "$version" ] && [ -f "versions/$version.tar.gz" ] || non "Version inconnue : « $version ». Voir banc.sh versions."
  [ ! -e "runs/$nom" ] || non "Le passage $nom existe déjà : banc.sh reprendre $nom, ou choisis un autre nom."
  [ "$(find -L "$TASKS" -mindepth 2 -maxdepth 2 -name task.toml 2>/dev/null | wc -l)" -ge $((ATTENDUS / ESSAIS)) ] || non "Tâches absentes : lance d'abord banc.sh preparer."
  libre
  echo "$nom : version $version, $ATTENDUS essais, $PARALLEL à la fois. $DUREE, $COUT (arrêt à $BUDGET \$)."
  [ -n "$oui" ] || { echo "Rien n'est lancé. Ajoute --oui pour partir."; return; }
  mkdir -p "runs/$nom"
  cp "versions/$version.tar.gz" "runs/$nom/agion.tar.gz"
  printf '%s=%q\n' BANC "$BANC" TAILLE "$TAILLE" VERSION "$version" EMPREINTE "$(sha256sum "runs/$nom/agion.tar.gz" | cut -c1-12)" \
    PARALLEL "$PARALLEL" TASKS "$TASKS" ESSAIS "$ESSAIS" ATTENDUS "$ATTENDUS" BUDGET "$BUDGET" NOTATION "${NOTATION:-0}" > "runs/$nom/banc.env"
  demarrer "$nom"
}

reprendre() {
  passage "$1"
  ! grep -q FINI "runs/$1/etat" 2>/dev/null || non "$1 est déjà fini : banc.sh resultat $1"
  local plafond="${PLAFOND:-$BUDGET}"; BUDGET="$plafond"
  libre; demarrer "$1"
}

arreter() {
  passage "$1"; sans_suite "$1"
  if vivant "runs/$1/pid"; then
    kill "$(cat "runs/$1/pid")"
    for _ in $(seq 100); do vivant "runs/$1/pid" || break; sleep 1; done
    ! vivant "runs/$1/pid" || non "$1 ne s'arrête pas : voir runs/$1/suivi.log"
  fi
  docker rm -f "agion-bench-meter-$1" >/dev/null 2>&1 || true
  echo "$1 arrêté, $(essais_finis "$1") essais gardés. Suite : banc.sh reprendre $1"
}

noter() {
  passage "$1"; [ "$BANC" = swe ] || non "$1 est un Terminal-Bench : ses tests le notent déjà."
  grep -q FINI "runs/$1/etat" || non "$1 n'est pas fini : sa note serait fausse."
  echo "en cours" > "runs/$1/notation"
  if uv/uv run --no-project -q --with pyarrow --with pyyaml python -I atlas/grade.py "runs/$1" atlas/test-00000-of-00001.parquet \
    atlas/rubric_evaluation_config.yaml cle-openai --budget "$NOTATION" --prices 0.125 0.01 0.5; then echo "terminée" > "runs/$1/notation"
  else echo "incomplète : voir fin.log, puis banc.sh noter $1" > "runs/$1/notation"; return 1; fi
}

rapport() {
  passage "$1"
  if [ "$BANC" = swe ]; then UNJUDGED=1 $PY bench/report.py "runs/$1"; else $PY bench/report.py "runs/$1" --reference ref/trials.csv.gz; fi
}

fin() { # Attend la fin du passage, écrit le rapport et note
  passage "$1"
  until grep -qE "$FIN" "runs/$1/etat" 2>/dev/null; do
    sleep 10
    vivant "runs/$1/pid" || { sleep 5; grep -qE "$FIN" "runs/$1/etat" 2>/dev/null || { dire "$1 coupé net : banc.sh reprendre $1"; return 1; }; }
  done
  grep -q "arrêté" "runs/$1/etat" && return
  docker rm -f "agion-bench-meter-$1" >/dev/null 2>&1 || true
  rapport "$1"
  [ "$BANC" = tb ] || ! grep -q FINI "runs/$1/etat" || [ -n "${SANS_NOTE:-}" ] || noter "$1"
}

etat() {
  local nom="${1:-$(ls -td runs/*/banc.env 2>/dev/null | head -1 | xargs -r dirname | xargs -r basename)}"
  [ -n "$nom" ] || { echo "Aucun passage lancé par banc.sh."; return; }
  passage "$nom"
  echo "$nom (version $VERSION) : $(cat "runs/$nom/etat" 2>/dev/null || echo "pas démarré")"
  vivant "runs/$nom/pid" || grep -qE "$FIN" "runs/$nom/etat" 2>/dev/null || echo "ATTENTION : coupé net (serveur redémarré ?). banc.sh reprendre $nom"
  $PY -I - "$nom" "$ATTENDUS" "$(essais_finis "$nom")" <<'P'
import json, pathlib, sys, time
nom, attendus, finis = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
journal = pathlib.Path("runs", nom, "calls.jsonl")
appels = []
for ligne in journal.read_text().splitlines() if journal.exists() else []:
    try: appels.append(json.loads(ligne))
    except ValueError: pass
print(f"{finis} essais finis sur {attendus} ({100 * finis // attendus} %), {sum(a.get('cost') or 0 for a in appels):.2f} $ dépensés, {sum(1 for a in appels if (a.get('status') or 0) >= 400)} appels refusés.")
if appels: print(f"Dernier appel au modèle il y a {(time.time() - appels[-1]['ts']) / 60:.0f} min.")
P
  [ ! -f "runs/$nom/notation" ] || echo "Notation : $(cat "runs/$nom/notation")"
  echo "Serveur : $(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo) Mo libres, charge $(cut -d' ' -f1 /proc/loadavg) sur $(nproc) cœurs, disque $(df --output=avail -h / | tail -1 | tr -d ' ') libre. Il est $(TZ=Europe/Paris date +%H:%M) à Paris."
}

resultat() {
  passage "$1"
  grep -q FINI "runs/$1/etat" 2>/dev/null || echo "ATTENTION : passage non fini, ces chiffres sont partiels."
  rapport "$1" >/dev/null
  if [ "$BANC" = swe ]; then
    [ -f "runs/$1/notes.md" ] && cat "runs/$1/notes.md" || echo "Pas encore noté."
    echo; echo "Réponses : runs/$1/reponses/"
  else
    sed '/^## Outils en erreur/,$d' "runs/$1/rapport.md"
    echo "Une page par échec : runs/$1/echecs/. La suite : runs/$1/rapport.md"
  fi
}

lien() { # LISTE SOURCE SORTIE
  local tache; rm -rf "$3.neuf"; mkdir -p "$3.neuf"
  while read -r _ tache; do
    [ -f "$2/$tache/task.toml" ] || non "Tâche absente : $2/$tache"
    ln -s "$BENCH/$2/$tache" "$3.neuf/$tache"
  done < <(grep '^[+=]' "$1")
  rm -rf "$3"; mv "$3.neuf" "$3"
}

preparer() {
  local f
  [ -z "$(actif)" ] || non "Un passage tourne : $(actif)."
  for f in cle cle-openai venv/bin/harbor uv/uv ref/trials.csv.gz atlas/test-00000-of-00001.parquet atlas/rubric_evaluation_config.yaml atlas/images bench/run.sh atlas/grade.py; do
    [ -s "$f" ] || non "Il manque $BENCH/$f"; done
  mkdir -p versions runs
  lien "$ICI/petit-tb.txt" tasks/tasks banc/taches/tb-petit
  lien "$ICI/petit-swe.txt" atlas/tasks banc/taches/swe-petit
  dire "Images des dépôts SWE-Atlas…"; tirer_images; libre
  for f in "tb petit" "tb complet" "swe petit" "swe complet"; do
    regler $f; echo "$f : $(find -L "$TASKS" -mindepth 2 -maxdepth 2 -name task.toml | grep -vcE 'qemu-(startup|alpine-ssh)/') tâches × $ESSAIS, $DUREE, $COUT"; done
  echo "Prêt. Version par défaut : $(derniere)"
}

versions() {
  local f v; for f in $(ls -t versions/*.tar.gz); do v="$(basename -s .tar.gz "$f")"
    echo "$v  ($(TZ=Europe/Paris date -r "$f" '+%d/%m/%Y %H:%M'))  $(head -1 "versions/$v.txt" 2>/dev/null || true)"; done
}

construire() {
  nom_sur "$1"; [ ! -e "versions/$1.tar.gz" ] || non "La version $1 existe déjà : choisis un autre nom."
  libre; mkdir -p versions
  SRC="$BENCH/src" PAQUET="$1.neuf" bash bench/build.sh "$BENCH"
  # Docker l'écrit au nom de root : recopié pour qu'il soit à nous.
  cp "$1.neuf.tar.gz" "$1.copie"; rm -f "$1.neuf.tar.gz"; mv "$1.copie" "versions/$1.tar.gz"
  echo "${DESCRIPTION:-construite depuis src/}" > "versions/$1.txt"
  echo "Version $1 prête."
}

commande="${1:-aide}"; shift || true
case "$commande" in
  lancer) exec 9> .verrou; flock -n 9 || non "Un autre lancement est en cours."; lancer "$@";;
  reprendre) exec 9> .verrou; flock -n 9 || non "Un autre lancement est en cours."; reprendre "${1:?nom du passage}";;
  preparer|versions|etat) "$commande" "$@";;
  construire|arreter|resultat|noter) "$commande" "${1:?nom}";;
  comparer) exec $PY "$ICI/comparer.py" "${1:?passages avant}" "${2:?passages après}";;
  _fin) fin "$1";;
  *) sed -n '2,/^set/{/^set/d;s/^# \{0,1\}//p}' "$0";;
esac
