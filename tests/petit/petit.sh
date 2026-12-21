#!/usr/bin/env bash
# Tâche « petit » (architecture § 11) : la pile de deploy/petit (PostgreSQL plafonné à 176 Mio,
# Synalyse à 124 Mio, sans swap), éprouvée de bout en bout :
#
# 1. plafonds vérifiés dans les cgroups (memory.max, memory.swap.max à 0) ;
# 2. cache de PostgreSQL rempli d'abord (pg_prewarm sur une table de 90 Mo, dans une base à part) :
#    sa mémoire partagée compte dès le départ, comme sur un serveur qui tourne depuis longtemps ;
# 3. suite d'intégration, puis tests en série, dont la phase « bornes » (tests/serie/bornes.test.mjs :
#    file pleine, budget plein, connexions lentes et mots de passe en même temps) ;
# 4. banc en charge de référence et en mode strict (traceur, imports, enregistrements, lectures ;
#    échec sur toute perte ou tout événement manquant) ;
# 5. tâches de fond lancées dans le conteneur du serveur, comme un exploitant le ferait
#    (docker compose exec synalyse synalyse jobs run), VACUUM et ANALYZE, puis sauvegarde par
#    le service « sauvegarde » de deploy/petit (bin/backup) ; synalyse status doit la voir.
#
# Échec si la pointe d'un conteneur (anon + shmem + swap, cache de pages exclu) dépasse son seuil
# (SYNALYSE_PETIT_SEUIL_SYNALYSE, 100 Mio ; SYNALYSE_PETIT_SEUIL_POSTGRES, 150 Mio : une marge
# sous chaque plafond), si un processus est tué faute de mémoire, si un conteneur redémarre, ou si
# un test échoue. Le relevé donne aussi memory.peak (cache compris, une borne haute) et, pour le
# serveur, VmHWM : la pointe exacte de son processus, sans dépendre de l'échantillonnage.
#
# CI : SYNALYSE_IMAGE nomme l'image construite. bin/dev petit : SYNALYSE_PETIT_LOCAL=1, le binaire
# de release est monté dans la base de l'image (tests/petit/local.yml). DOCKER : commande docker
# (« sudo -n docker » sur la machine de dev). SYNALYSE_PETIT_GARDER=1 laisse la pile en place.
# SYNALYSE_PETIT_SURCOUCHE : surcouche de diagnostic (autres plafonds, autre image) ; les plafonds
# ne sont alors pas exigés. Les tests qui lancent le binaire (SYNALYSE_TEST_CLI) et le lot
# « poison » (binaire de debug) se sautent : le job de test les joue.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"
read -r -a DOCKER <<< "${DOCKER:-docker}"
PROJECT="${SYNALYSE_PETIT_PROJECT:-synalyse_petit}"
export SYNALYSE_PORT="${SYNALYSE_PORT:-8392}" SYNALYSE_PETIT_METRICS_PORT="${SYNALYSE_PETIT_METRICS_PORT:-9392}"
export SYNALYSE_BASE_URL="http://127.0.0.1:$SYNALYSE_PORT" SYNALYSE_DEV_URL="http://127.0.0.1:$SYNALYSE_PORT"
: "${SYNALYSE_IMAGE:?SYNALYSE_IMAGE : image de Synalyse (ou base debian avec SYNALYSE_PETIT_LOCAL=1)}"
export SYNALYSE_IMAGE
declare -A SEUIL=([synalyse]="${SYNALYSE_PETIT_SEUIL_SYNALYSE:-$((100 << 20))}" [postgres]="${SYNALYSE_PETIT_SEUIL_POSTGRES:-$((150 << 20))}")
declare -A PLAFOND=([synalyse]=$((124 << 20)) [postgres]=$((176 << 20)))
WORK="$ROOT/target/petit/pile"
REPORT="$ROOT/target/petit/memoire.txt"
mib() { awk -v b="$1" 'BEGIN { printf "%.1f Mio", b / 1048576 }'; }

# Une copie de deploy/petit, avec ses propres secrets d'essai.
[ ! -d "$WORK/sauvegardes" ] || rmdir "$WORK/sauvegardes" 2>/dev/null \
  || { echo "petit : $WORK/sauvegardes n'est pas vide (sauvegarde d'un passage interrompu, à effacer sous root)" >&2; exit 1; }
# Plans des requêtes de plus de 3 s, un fichier par sorte de passage : en CI, le passage à volume suit
# le passage ordinaire dans le même dossier, et n'efface pas ses plans.
SLOW="$ROOT/target/petit/lentes${SYNALYSE_PETIT_VOLUME:+-volume}.txt"
rm -rf "$WORK" "$REPORT" "$REPORT.phase" "$REPORT.phases" "$ROOT"/target/petit/volume-* "$SLOW"; mkdir -p "$(dirname "$WORK")"
cp -r "$ROOT/deploy/petit" "$WORK"
rm -rf "$WORK/secrets"
"$WORK/secrets.sh" >/dev/null
# Variables de compose dans un fichier : « sudo » ne transmet pas l'environnement.
{
  echo "SYNALYSE_IMAGE=$SYNALYSE_IMAGE"
  echo "SYNALYSE_BASE_URL=$SYNALYSE_BASE_URL"
  echo "SYNALYSE_PORT=$SYNALYSE_PORT"
  echo "SYNALYSE_PETIT_METRICS_PORT=$SYNALYSE_PETIT_METRICS_PORT"
  [ -z "${SYNALYSE_PETIT_BIN:-}" ] || echo "SYNALYSE_PETIT_BIN=$SYNALYSE_PETIT_BIN"
  echo "SYNALYSE_OUTILS=$ROOT/bin"
  echo "SYNALYSE_SAUVEGARDES=$WORK/sauvegardes"
} > "$WORK/essai.env"
# Créé ici, il reste à notre compte : la sauvegarde y écrit sous root, le nettoyage aussi.
mkdir -p "$WORK/sauvegardes"
files=(--env-file "$WORK/essai.env" -f "$WORK/compose.yml" -f "$ROOT/tests/petit/essai.yml")
[ -n "${SYNALYSE_PETIT_LOCAL:-}" ] && files+=(-f "$ROOT/tests/petit/local.yml")
[ -n "${SYNALYSE_PETIT_SURCOUCHE:-}" ] && files+=(-f "$SYNALYSE_PETIT_SURCOUCHE")
compose() { "${DOCKER[@]}" compose -p "$PROJECT" "${files[@]}" "$@"; }

# Quelle que soit la sortie : échantillonneur arrêté, journaux sur un échec, pile démontée.
sampler=""
finish() {
  local code=$?
  if [ -n "$sampler" ]; then kill -TERM "$sampler" 2>/dev/null || true; wait "$sampler" 2>/dev/null || true; fi
  if [ "$code" -ne 0 ]; then compose logs --tail 200 >&2 || true; fi
  compose run --rm --no-deps --entrypoint sh sauvegarde -c 'rm -rf /sauvegardes/synalyse-* /sauvegardes/.synalyse-*' >/dev/null 2>&1 || true
  [ -n "${SYNALYSE_PETIT_GARDER:-}" ] || compose down -v --remove-orphans >/dev/null 2>&1 || true
  exit "$code"
}
trap finish EXIT

compose down -v --remove-orphans >/dev/null 2>&1 || true
compose up -d --quiet-pull
declare -A ID=([synalyse]="$(compose ps -q synalyse)" [postgres]="$(compose ps -q postgres)")
health=""
for _ in $(seq 1 120); do
  health=$("${DOCKER[@]}" inspect -f '{{.State.Health.Status}}' "${ID[synalyse]}")
  [ "$health" = healthy ] && break
  sleep 1
done
[ "$health" = healthy ] || { echo "petit : le serveur n'est pas prêt ($health)" >&2; exit 1; }

# Plafonds réellement posés : ceux de deploy/petit, sans swap (sauf surcouche de diagnostic).
cgroup() {
  local candidate
  for candidate in "/sys/fs/cgroup/system.slice/docker-$1.scope" "/sys/fs/cgroup/docker/$1"; do
    [ -r "$candidate/memory.max" ] && { echo "$candidate"; return 0; }
  done
  return 1
}
declare -A DIR
limits=""
for name in postgres synalyse; do
  DIR[$name]=$(cgroup "${ID[$name]}") || { echo "petit : cgroup de $name introuvable" >&2; exit 1; }
  max=$(<"${DIR[$name]}/memory.max")
  swap=$(cat "${DIR[$name]}/memory.swap.max" 2>/dev/null || echo absent)
  limits+="${limits:+, }$name $([ "$max" = max ] && echo "sans plafond" || mib "$max") (swap : $swap)"
  if [ -z "${SYNALYSE_PETIT_SURCOUCHE:-}" ] && { [ "$max" != "${PLAFOND[$name]}" ] || [ "$swap" != 0 ]; }; then
    echo "petit : $name n'a pas les plafonds de deploy/petit (memory.max $max, memory.swap.max $swap)" >&2
    exit 1
  fi
done

for account in "dev@synalyse.test:Démo" "autre@synalyse.test:Autre organisation"; do
  compose exec -T -e SYNALYSE_ADMIN_PASSWORD=dev-password-local-1234 synalyse \
    synalyse admin create --email "${account%%:*}" --org "${account#*:}" >/dev/null
done

# Relevé de la mémoire pendant toute la charge.
"$ROOT/tests/petit/memoire.sh" "$REPORT" "postgres=${ID[postgres]}" "synalyse=${ID[synalyse]}" &
sampler=$!
sleep 1
kill -0 "$sampler" 2>/dev/null || { sampler=""; echo "petit : l'échantillonneur s'est arrêté" >&2; exit 1; }

# Clôt une phase du relevé : ses pointes sont notées à part.
mark() { echo "$1" > "$REPORT.phase"; kill -USR1 "$sampler"; sleep 0.5; }
pg() { compose exec -T postgres psql -U postgres -v ON_ERROR_STOP=1 -qAt "$@"; }
pg -d synalyse -c 'CREATE DATABASE chauffe' >/dev/null
pg -d chauffe -c "CREATE EXTENSION pg_prewarm;
  CREATE TABLE t AS SELECT g, repeat('x', 400) AS x FROM generate_series(1, 200000) g;
  SELECT pg_prewarm('t');" >/dev/null
server=$(pg -d synalyse -c 'SHOW server_version')
shared=$(pg -d synalyse -c 'SHOW shared_memory_size')
mark "démarrage et cache"

export SYNALYSE_TEST_PSQL="${DOCKER[*]} exec -i ${ID[postgres]} psql" SYNALYSE_TEST_SUPERUSER=postgres \
  SYNALYSE_TEST_DB=synalyse SYNALYSE_TEST_METRICS="http://127.0.0.1:$SYNALYSE_PETIT_METRICS_PORT" \
  SYNALYSE_TEST_BORNES=1 SYNALYSE_TEST_PASSWORD_CHECKS=1
unset SYNALYSE_TEST_CLI SYNALYSE_TEST_CLI_PREFIX SYNALYSE_TEST_POISON_PATH
status=0

# Base remplie (étape 5a-4c) : avec SYNALYSE_PETIT_VOLUME=<événements>, un projet « Volume » est
# rempli par tests/volume/remplir.sh avant tout le reste (SYNALYSE_PETIT_VOLUME_JOURS jours jusqu'à
# la veille, 90 par défaut ; part d'événements larges SYNALYSE_PETIT_VOLUME_LARGES, 0,5 par défaut), puis
# ses tailles et ses lectures sont relevées (tests/volume/mesure.mjs). La suite, les tests en série
# et le banc tournent ensuite sur cette base, le banc par la phase « ingestion » de mesure.mjs, qui
# relève aussi le journal d'écriture ; enfin, DDL de partition pendant une requête longue, puis
# rattrapage de la conservation du projet (SYNALYSE_PETIT_VOLUME_FIN : phases de cette dernière
# mesure, « ddl,conservation » par défaut ; « ddl » garde la base remplie, pour des essais sur la
# pile gardée). Relevés dans target/petit/volume-*.{json,md}.
volume=""
if [ -n "${SYNALYSE_PETIT_VOLUME:-}" ]; then
  volume=$(node --input-type=module -e "import { login, newProject } from './tests/helpers.mjs';
    const p = await newProject(await login(), { name: 'Volume', domains: ['site.test'] }); console.log(p.id);")
  tests/volume/remplir.sh --projet "$volume" --evenements "$SYNALYSE_PETIT_VOLUME" \
    --jours "${SYNALYSE_PETIT_VOLUME_JOURS:-90}" --larges "${SYNALYSE_PETIT_VOLUME_LARGES:-0.5}"
  pg -d synalyse -c 'VACUUM ANALYZE events, sessions, persons, person_distinct_ids' >/dev/null
  mark "remplissage"
  node tests/volume/mesure.mjs --projet "$volume" --phases tailles,lectures --sortie "$ROOT/target/petit/volume-lectures.json" || status=1
  mark "lectures à volume"
fi

node --test tests/*.test.mjs || status=1
mark "suite d'intégration"
node --test --test-concurrency=1 tests/serie/*.test.mjs || status=1
mark "tests en série, bornes comprises"
if [ -n "$volume" ]; then
  node tests/volume/mesure.mjs --projet "$volume" --phases ingestion --sortie "$ROOT/target/petit/volume-ingestion.json" || status=1
else
  node tests/banc/rafale.mjs --reference --strict "$@" || status=1
fi
mark "banc de référence"
if [ -n "$volume" ]; then
  SYNALYSE_TEST_CLI="${DOCKER[*]} exec -i ${ID[synalyse]} synalyse" node tests/volume/mesure.mjs --projet "$volume" \
    --phases "${SYNALYSE_PETIT_VOLUME_FIN:-ddl,conservation}" --sortie "$ROOT/target/petit/volume-conservation.json" || status=1
  mark "DDL et rattrapage de la conservation"
fi
compose exec -T synalyse synalyse jobs run --now >/dev/null || { echo "petit : jobs run en échec" >&2; status=1; }
mark "tâches de fond"
pg -d synalyse -c 'VACUUM events, sessions' >/dev/null || status=1
mark "VACUUM"
pg -d synalyse -c 'ANALYZE events, sessions' >/dev/null || status=1
mark "ANALYZE"
saved=$(compose --profile outils run --rm sauvegarde 2>&1) || { echo "petit : sauvegarde en échec : $saved" >&2; status=1; }
echo "$saved" | grep '^Sauvegarde : ' || true
compose run --rm --no-deps --entrypoint sh sauvegarde -c 'test -s /sauvegardes/synalyse-*/base.dump && cd /sauvegardes/synalyse-* && sha256sum -c SHA256SUMS' >/dev/null \
  || { echo "petit : la sauvegarde est incomplète" >&2; status=1; }
code=0
report=$(compose exec -T synalyse synalyse status --json) || code=$?
# 1 : une alerte de niveau erreur ; au-delà, la commande a échoué.
[ "$code" -le 1 ] || { echo "petit : synalyse status en échec ($code)" >&2; status=1; }
echo "$report" | node -e 'let s = ""; process.stdin.on("data", (d) => { s += d; }).on("end", () => process.exit(JSON.parse(s).backup?.at ? 0 : 1))' \
  || { echo "petit : synalyse status ne voit pas la sauvegarde" >&2; status=1; }

mark "sauvegarde et état"
kill -TERM "$sampler"; wait "$sampler" || true; sampler=""
summary="PostgreSQL $server (mémoire partagée $shared) ; plafonds : $limits."
# Requêtes de plus de 3 s (auto_explain, tests/petit/essai.yml) : leurs plans, relevés sans échec.
compose logs --no-log-prefix postgres 2>/dev/null \
  | awk '/ LOG:  duration: [0-9.]+ ms  plan:/ { keep = 1; print; next } /^[0-9]{4}-[0-9]{2}-[0-9]{2} / { keep = 0 } keep' \
  > "$SLOW" || true
slow=$(grep -c ' LOG:  duration: ' "$SLOW" || true)
summary+=$'\n'"- requêtes de plus de 3 s : ${slow:-0}"
# Un `if` et non `$([ … ] && echo …)` : sous set -e, une substitution qui rend 1 arrêterait le script.
if [ "${slow:-0}" -gt 0 ]; then summary+=" (plans dans target/petit/$(basename "$SLOW"))"; fi
killed=0
over=0
while read -r name peak anon shmem kills; do
  if [ "$name" = total ]; then
    summary+=$'\n'"- ensemble : $(mib "$peak") au même relevé"
    continue
  fi
  # Un conteneur tué puis relancé (restart) a un cgroup neuf : ses redémarrages comptent aussi.
  read -r oom restarts < <("${DOCKER[@]}" inspect -f '{{.State.OOMKilled}} {{.RestartCount}}' "${ID[$name]}")
  peak_cg=$(cat "${DIR[$name]}/memory.peak" 2>/dev/null || echo 0)
  line="- $name : $(mib "$peak") en pointe (anon $(mib "$anon"), shmem $(mib "$shmem")), seuil $(mib "${SEUIL[$name]}"),"
  line+=" memory.peak $(mib "$peak_cg") (cache compris)"
  if [ "$name" = synalyse ]; then
    pid=$("${DOCKER[@]}" inspect -f '{{.State.Pid}}' "${ID[$name]}")
    hwm=$(awk '/^VmHWM:/ {print $2 * 1024}' "/proc/$pid/status" 2>/dev/null || true)
    [ -n "$hwm" ] && line+=", VmHWM du serveur $(mib "$hwm")"
  fi
  line+=" ; $kills tué(s) faute de mémoire, $restarts redémarrage(s)"
  summary+=$'\n'"$line"
  { [ "$kills" -gt 0 ] || [ "$oom" = true ] || [ "$restarts" -gt 0 ]; } && killed=1
  [ "$peak" -gt "${SEUIL[$name]}" ] && over=1
done < "$REPORT"
summary+=$'\n'"- pointes par phase :"
while IFS=$'\t' read -r name rest; do
  line="  - $name :"
  for pair in $rest; do line+=" ${pair%%=*} $(mib "${pair#*=}"),"; done
  summary+=$'\n'"${line%,}"
done < "$REPORT.phases"
echo "$summary"
if [ -n "${GITHUB_STEP_SUMMARY:-}" ]; then
  if [ -n "$volume" ]; then
    printf '### Tâche « petit » à volume (%s événements)\n\n%s\n\n' "$SYNALYSE_PETIT_VOLUME" "$summary" >> "$GITHUB_STEP_SUMMARY"
    cat "$ROOT"/target/petit/volume-*.md >> "$GITHUB_STEP_SUMMARY" 2>/dev/null || true
  else
    printf '### Tâche « petit »\n\n%s\n' "$summary" >> "$GITHUB_STEP_SUMMARY"
  fi
fi
if [ "$over" -ne 0 ]; then
  echo "petit : un conteneur dépasse son seuil" >&2; status=1
fi
if [ "$killed" -ne 0 ]; then
  echo "petit : un processus a été tué faute de mémoire, ou un conteneur a redémarré" >&2; status=1
fi
exit "$status"
