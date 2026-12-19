#!/bin/sh
# Écrit une fois les secrets de compose.yml dans ./secrets : mot de passe du superutilisateur de
# PostgreSQL, des rôles propriétaire et application, et les adresses de la base qu'en tire
# Synalyse. Le dossier est fermé aux autres comptes de la machine ; ses fichiers restent lisibles
# dans les conteneurs, qui ne tournent pas sous le même compte (Docker Compose monte les secrets
# tels quels hors Swarm).
set -eu
cd "$(dirname "$0")"
if [ -e secrets ]; then
  echo "secrets.sh : ./secrets existe déjà ; rien n'est réécrit." >&2
  exit 1
fi
umask 077
mkdir secrets
pass() { od -An -tx1 -N24 /dev/urandom | tr -d ' \n'; }
pass > secrets/postgres_password
pass > secrets/owner_password
pass > secrets/app_password
printf 'postgres://synalyse_owner:%s@postgres/synalyse\n' "$(cat secrets/owner_password)" > secrets/owner_url
printf 'postgres://synalyse_app:%s@postgres/synalyse\n' "$(cat secrets/app_password)" > secrets/app_url
chmod 644 secrets/*
echo "secrets écrits dans $(pwd)/secrets (dossier en 700)"
