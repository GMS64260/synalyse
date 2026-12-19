#!/bin/sh
# Rôles de Synalyse, créés une fois, au premier démarrage d'une base vide : le propriétaire du
# schéma (migrations, partitions) et l'application (données, sans droit de modifier le schéma).
# Leurs mots de passe viennent des secrets écrits par secrets.sh ; psql les lit lui-même, ils
# n'apparaissent dans la ligne de commande d'aucun processus. Une instruction en échec n'est pas
# recopiée dans le journal de PostgreSQL (log_min_error_statement), mot de passe compris.
set -eu
psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" <<'SQL'
\set owner `cat /run/secrets/owner_password`
\set app `cat /run/secrets/app_password`
SET log_min_error_statement = panic;
CREATE ROLE synalyse_owner LOGIN PASSWORD :'owner';
CREATE ROLE synalyse_app LOGIN PASSWORD :'app';
ALTER DATABASE synalyse OWNER TO synalyse_owner;
SQL
