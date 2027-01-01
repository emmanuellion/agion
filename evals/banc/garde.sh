#!/usr/bin/env bash
# Laisse les applications du serveur passer avant le banc. Arrête le plus gros conteneur du banc avant de
# manquer de mémoire, et met les passages en pause avant de remplir le disque. S'arrête avec le dernier passage. Ne touche qu'aux conteneurs de Harbor.
cd ~/agion-bench; declare -A vus
pause() { for r in "$@"; do p=$(cat "$r"); kill -0 "$p" 2>/dev/null && kill "$p" && echo "$(date +%T) DISQUE $disque Mo : pause de $r" >> garde.log; done; }
actif() { local p; for p in runs/*/pid; do grep -qa supervise.py "/proc/$(cat "$p")/cmdline" 2>/dev/null && return; done; return 1; }
calme=0; : > charge.log
while sleep 5; do
  # Plus aucun passage depuis une minute : banc.sh le relancera avec le prochain.
  if actif; then calme=0; else calme=$((calme + 1)); [ "$calme" -lt 12 ] || exit 0; fi
  libre=$(awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo)
  disque=$(df --output=avail -BM / | tail -1 | tr -dc 0-9)
  noms=$(docker ps --format '{{.Names}}' | grep -E '__[a-z0-9]{7}__.*-1$')
  for n in $noms; do
    [ "${vus[$n]:-}" ] && continue
    case $n in qa-*) parts=100;; *) parts=400;; esac
    docker update --cpu-shares $parts "$n" >/dev/null 2>&1 && vus[$n]=1
  done
  if [ "$libre" -lt 1800 ] && [ "$noms" ]; then
    gros=$(docker stats --no-stream --format '{{.MemPerc}} {{.Name}}' $noms | sort -rn | head -1 | cut -d' ' -f2)
    echo "$(date +%T) MEMOIRE $libre Mo : arret de $gros" >> garde.log; docker kill "$gros" >/dev/null
  fi
  [ "$disque" -lt 12000 ] && pause runs/swe*/pid
  [ "$disque" -lt 7000 ] && pause runs/tb*/pid
  echo "$(date +%s) $libre $(cut -d' ' -f1 /proc/loadavg) $(echo "$noms" | grep -c .) $(sed -n 's/some.*avg60=\([0-9.]*\).*/\1/p' /proc/pressure/cpu) $disque" >> charge.log
done
