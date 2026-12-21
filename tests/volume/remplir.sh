#!/usr/bin/env bash
# Remplit un projet existant d'événements répartis sur plusieurs jours (étape 5a-4c, mesures du
# stockage à volume) : une journée par transaction (tests/volume/jour.sql), dans l'ordre des jours,
# du plus ancien à la veille. Jamais contre une base de production.
#
#   tests/volume/remplir.sh --projet 12 --evenements 1000000 [--jours 90] [--fin 2026-12-18]
#                           [--larges 0.5] [--identifies 0.4] [--personnes 20000]
#                           [--hote site.test] [--graine 1]
#
# Répartition : jours ouvrés plus chargés que la fin de semaine (1,15 contre 0,65), activité qui
# croît de 30 % sur la période. Base visée par SYNALYSE_TEST_PSQL (commande psql, par exemple
# « docker exec -i <base> psql »), SYNALYSE_TEST_SUPERUSER et SYNALYSE_TEST_DB, comme les tests
# d'intégration. Les partitions des jours remplis doivent exister : la tâche « partitions » tient
# les mois de la plus longue conservation de l'instance (395 jours par défaut).
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
projet="" evenements="" jours=90 fin="" larges=0.5 identifies=0.4 personnes="" hote="site.test" graine=1
while [ $# -gt 0 ]; do
  case "$1" in
    --projet) projet="$2" ;;
    --evenements) evenements="$2" ;;
    --jours) jours="$2" ;;
    --fin) fin="$2" ;;
    --larges) larges="$2" ;;
    --identifies) identifies="$2" ;;
    --personnes) personnes="$2" ;;
    --hote) hote="$2" ;;
    --graine) graine="$2" ;;
    *) echo "remplir : option inconnue $1" >&2; exit 2 ;;
  esac
  shift 2
done
[ -n "$projet" ] && [ -n "$evenements" ] || { echo "remplir : --projet et --evenements sont requis" >&2; exit 2; }
for value in "$projet" "$evenements" "$jours" "$graine"; do
  [[ "$value" =~ ^[0-9]+$ ]] || { echo "remplir : entier attendu, pas « $value »" >&2; exit 2; }
done
for value in "$larges" "$identifies"; do
  [[ "$value" =~ ^(0(\.[0-9]+)?|1(\.0+)?)$ ]] || { echo "remplir : part entre 0 et 1 attendue, pas « $value »" >&2; exit 2; }
done
[[ "$hote" =~ ^[a-z0-9.-]+$ ]] || { echo "remplir : hôte invalide" >&2; exit 2; }
# --personnes et --fin entrent dans le SQL (variable psql non citée) et dans une commande que awk
# construit : validés comme les autres.
[ -z "$personnes" ] || [[ "$personnes" =~ ^[1-9][0-9]*$ ]] || { echo "remplir : --personnes, entier positif attendu" >&2; exit 2; }
[ -z "$fin" ] || { [[ "$fin" =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]] && date -u -d "$fin" +%F >/dev/null 2>&1; } \
  || { echo "remplir : --fin, date AAAA-MM-JJ attendue" >&2; exit 2; }
: "${SYNALYSE_TEST_PSQL:?SYNALYSE_TEST_PSQL : commande psql vers la base}"
read -r -a PSQL <<< "$SYNALYSE_TEST_PSQL"
SUPER="${SYNALYSE_TEST_SUPERUSER:-postgres}" DB="${SYNALYSE_TEST_DB:-synalyse}"
fin="${fin:-$(date -u -d yesterday +%F)}"
# Une personne identifiée pour cinquante événements, par défaut.
personnes="${personnes:-$(( evenements / 50 > 0 ? evenements / 50 : 1 ))}"

# Événements de chaque jour : poids du jour de la semaine et de la croissance, ramenés au total.
mapfile -t plan < <(awk -v n="$evenements" -v d="$jours" -v fin="$fin" 'BEGIN {
  cmd = "date -u -d \"" fin " - " (d - 1) " days\" +%s"; cmd | getline start; close(cmd)
  total = 0
  for (i = 0; i < d; i++) {
    t = start + i * 86400
    dow = strftime("%u", t, 1)
    w[i] = (dow >= 6 ? 0.65 : 1.15) * (1 + 0.3 * i / (d > 1 ? d - 1 : 1))
    total += w[i]
  }
  reste = n
  for (i = 0; i < d; i++) {
    k = (i == d - 1) ? reste : int(n * w[i] / total + 0.5)
    if (k > reste) k = reste
    reste -= k
    print strftime("%Y-%m-%d", start + i * 86400, 1), i, k
  }
}')

started=$(date +%s.%N)
done_events=0
for line in "${plan[@]}"; do
  read -r jour rang n <<< "$line"
  [ "$n" -gt 0 ] || continue
  "${PSQL[@]}" -U "$SUPER" -d "$DB" -qAt -v ON_ERROR_STOP=1 \
    -v projet="$projet" -v jour="$jour" -v rang="$rang" -v jours="$jours" -v n="$n" -v larges="$larges" \
    -v identifies="$identifies" -v personnes="$personnes" -v hote="$hote" -v graine="$graine" \
    < "$HERE/jour.sql" >/dev/null
  done_events=$((done_events + n))
  if [ $(( (rang + 1) % 10 )) -eq 0 ] || [ "$rang" -eq $((jours - 1)) ]; then
    awk -v s="$started" -v now="$(date +%s.%N)" -v e="$done_events" -v j="$jour" \
      'BEGIN { t = now - s; printf "remplir : %s, %d événements visés en %.0f s (%.0f par seconde)\n", j, e, t, e / (t > 0 ? t : 1) }' >&2
  fi
done
"${PSQL[@]}" -U "$SUPER" -d "$DB" -qAt -c "SELECT 'remplir : projet $projet, ' || count(*) || ' événements, '
  || (SELECT count(*) FROM sessions WHERE project_id = $projet) || ' visites, '
  || (SELECT count(*) FROM persons WHERE project_id = $projet) || ' personnes'
  FROM events WHERE project_id = $projet"
