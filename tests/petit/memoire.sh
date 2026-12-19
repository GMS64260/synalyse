#!/usr/bin/env bash
# Mémoire en pointe de conteneurs Docker, mesurée comme l'architecture (§ 2.2) la définit :
# anon + shmem + swap du cgroup de chaque conteneur, cache de pages exclu, relevés toutes les
# 200 ms, plus les mises à mort par manque de mémoire (memory.events, oom_kill).
# Usage : memoire.sh <fichier du relevé> <nom=identifiant du conteneur>… ; arrêt par SIGTERM, qui
# écrit le relevé : une ligne « nom pointe anon shmem tués » par conteneur (octets ; anon et shmem
# en pointe chacun de son côté), puis « total pointe » (somme des conteneurs au même relevé).
# Un cgroup illisible un instant (conteneur qui redémarre) est sauté, pas fatal : petit.sh compte
# les redémarrages. SIGUSR1 clôt une phase : une ligne « phase<TAB>nom=pointe… » est ajoutée à
# <relevé>.phases, le nom de la phase lu dans <relevé>.phase, et les pointes de phase repartent
# de zéro.
set -uo pipefail
out="$1"; shift
names=(); dirs=(); peaks=(); anons=(); shmems=(); kills=(); phase=()
for spec in "$@"; do
  name="${spec%%=*}" id="${spec#*=}" dir=""
  for candidate in "/sys/fs/cgroup/system.slice/docker-$id.scope" "/sys/fs/cgroup/docker/$id"; do
    [ -r "$candidate/memory.stat" ] && dir="$candidate" && break
  done
  [ -n "$dir" ] || { echo "memoire.sh : cgroup de $name ($id) introuvable" >&2; exit 2; }
  names+=("$name"); dirs+=("$dir"); peaks+=(0); anons+=(0); shmems+=(0); phase+=(0)
  kills+=("$(awk '/^oom_kill / {print $2}' "$dir/memory.events")")
done
total_peak=0
report() {
  : > "$out"
  for i in "${!names[@]}"; do
    local now
    now=$(awk '/^oom_kill / {print $2}' "${dirs[$i]}/memory.events" 2>/dev/null || true)
    echo "${names[$i]} ${peaks[$i]} ${anons[$i]} ${shmems[$i]} $(( ${now:-${kills[$i]}} - kills[i] ))" >> "$out"
  done
  echo "total $total_peak" >> "$out"
  exit 0
}
mark() {
  local line i
  line=$(cat "$out.phase" 2>/dev/null || echo phase)
  for i in "${!names[@]}"; do line+=$'\t'"${names[$i]}=${phase[$i]}"; phase[i]=0; done
  echo "$line" >> "$out.phases"
}
trap report TERM INT
trap mark USR1
while :; do
  sum=0
  for i in "${!dirs[@]}"; do
    swap=0
    [ -r "${dirs[$i]}/memory.swap.current" ] && swap=$(cat "${dirs[$i]}/memory.swap.current" 2>/dev/null || echo 0)
    read -r anon shmem < <(awk '/^anon / {a = $2} /^shmem / {s = $2} END {print a + 0, s + 0}' "${dirs[$i]}/memory.stat" 2>/dev/null || echo "0 0")
    value=$((anon + shmem + swap))
    [ "$value" -gt "${peaks[$i]}" ] && peaks[i]=$value
    [ "$value" -gt "${phase[$i]}" ] && phase[i]=$value
    [ "$anon" -gt "${anons[$i]}" ] && anons[i]=$anon
    [ "$shmem" -gt "${shmems[$i]}" ] && shmems[i]=$shmem
    sum=$((sum + value))
  done
  [ "$sum" -gt "$total_peak" ] && total_peak=$sum
  sleep 0.2 &
  wait $! || true
done
