// Schéma : rôle application sans DDL, refus de démarrer sur un schéma en retard, migration 0009
// d'une base au schéma 0008 avec données, et écriture du nouveau schéma par le rédacteur.
// Ces tests parlent à PostgreSQL directement : SYNALYSE_TEST_PSQL donne la commande psql
// (bin/dev test : docker exec dans le conteneur de la base de dev).
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { readFileSync, readdirSync } from 'node:fs';
import { BROWSER, call, eventually, importEvents, login, newProject, track } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI;
const skip = !PSQL || !CLI ? 'SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI requis' : false;
const MAIN = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
const OWNER = process.env.SYNALYSE_TEST_OWNER_ROLE || 'synalyse_owner';
const APP = process.env.SYNALYSE_TEST_APP_ROLE || 'synalyse_app';
const ROOT = new URL('..', import.meta.url).pathname;

function run(command, args, { env = process.env, input } = {}) {
  return new Promise((resolve) => {
    const child = spawn(command, args, { env, stdio: ['pipe', 'pipe', 'pipe'] });
    let stdout = '', stderr = '';
    child.stdout.on('data', (d) => { stdout += d; });
    child.stderr.on('data', (d) => { stderr += d; });
    child.on('close', (code) => resolve({ code, stdout, stderr }));
    child.stdin.end(input ?? '');
  });
}

/** Requête SQL sous un rôle donné ; renvoie { code, out, err }. */
async function sql(db, user, text) {
  const r = await run(PSQL[0], [...PSQL.slice(1), '-U', user, '-d', db, '-v', 'ON_ERROR_STOP=1', '-qAt', '-f', '-'], { input: text });
  return { code: r.code, out: r.stdout.trim(), err: r.stderr };
}

async function sqlOk(db, user, text) {
  const r = await sql(db, user, text);
  assert.equal(r.code, 0, `${text}\n${r.err}`);
  return r.out;
}

/** Commande du binaire contre une autre base : bin/dev lit SYNALYSE_DEV_DB_NAME, la CI réécrit les adresses. */
function cli(db, args, extra = {}) {
  const env = { ...process.env, SYNALYSE_DEV_DB_NAME: db, ...extra };
  for (const key of ['SYNALYSE_DATABASE_URL', 'SYNALYSE_DATABASE_OWNER_URL']) {
    if (env[key]) env[key] = env[key].replace(/\/[^/?]*(\?.*)?$/, `/${db}$1`);
  }
  const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX ? [process.env.SYNALYSE_TEST_CLI_PREFIX] : [];
  return run(CLI, [...prefix, ...args], { env });
}

async function freshDatabase(label) {
  const db = `synalyse_essai_${label}_${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
  await sqlOk(MAIN, SUPER, `CREATE DATABASE ${db} OWNER ${OWNER}`);
  return db;
}

async function dropDatabase(db) {
  await sqlOk(MAIN, SUPER, `DROP DATABASE IF EXISTS ${db} WITH (FORCE)`);
}

/** Schéma 0008 tel que l'ancien binaire le laissait : migrations 1 à 8 et leur table de suivi. */
function schema0008() {
  const files = readdirSync(`${ROOT}migrations`).filter((f) => /^000[1-8]_/.test(f)).sort();
  const scripts = files.map((f) => readFileSync(`${ROOT}migrations/${f}`, 'utf8')).join('\n');
  const rows = files.map((f, i) => `(${i + 1}, '${f.slice(5, -4)}')`).join(', ');
  return `${scripts}
CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TIMESTAMPTZ NOT NULL DEFAULT now());
INSERT INTO schema_migrations (version, name) VALUES ${rows};`;
}

/**
 * Événements ajoutés au jeu 0008 avant de le migrer, dans la première visite du projet
 * « Reprise boutique » : un événement personnalisé qui porte à la fois un titre de page et une
 * propriété « title », et un ancien événement personnalisé nommé « $… ».
 */
const OLD_EXTRA_EVENTS = `
CREATE TEMP TABLE premiere AS
  SELECT s.* FROM sessions s JOIN projects p ON p.id = s.project_id
   WHERE p.name = 'Reprise boutique' AND s.id > 0 ORDER BY s.started_at, s.id LIMIT 1;
INSERT INTO events (project_id, ts, session_id, visitor_id, day, kind, name, host, path, title, props)
SELECT project_id, started_at + interval '1 second', id, visitor_id, day, 1, 'Lecture reprise', entry_host, entry_path,
       'Blog', '{"title": "Article X"}'::jsonb FROM premiere
UNION ALL
SELECT project_id, started_at + interval '2 seconds', id, visitor_id, day, 1, '$ancien', entry_host, entry_path,
       NULL, NULL::jsonb FROM premiere;
UPDATE sessions s SET events = s.events + 2, last_at = GREATEST(s.last_at, s.started_at + interval '2 seconds')
  FROM premiere f WHERE s.project_id = f.project_id AND s.started_at = f.started_at AND s.id = f.id;`;

test('le rôle application lit et écrit les données, sans DDL ni accès aux anciennes tables', { skip }, async () => {
  const refused = async (text, why) => {
    const r = await sql(MAIN, APP, text);
    assert.notEqual(r.code, 0, `${why} : ${text}`);
    assert.match(r.err, /permission denied|must be owner|droit refusé|doit être le propriétaire/i, `${why} : ${r.err}`);
  };
  await refused('CREATE TABLE essai_ddl (x int)', 'création de table');
  await refused('ALTER TABLE events ADD COLUMN essai int', 'modification de table');
  await refused("CREATE TABLE events_y2099m01 PARTITION OF events FOR VALUES FROM ('2099-01-01') TO ('2099-02-01')", 'partition');
  await refused('TRUNCATE sessions', 'vidage');
  await refused("INSERT INTO schema_migrations (version, name) VALUES (999, 'essai')", 'état des migrations');
  await refused('UPDATE instance SET created_at = created_at', "identité de l'instance");
  // Gardées de côté sur une base reprise d'un ancien schéma ; absentes d'une première installation.
  if (await sqlOk(MAIN, SUPER, "SELECT to_regclass('events_v1') IS NOT NULL") === 't') {
    await refused('SELECT 1 FROM events_v1 LIMIT 1', 'anciennes tables');
  }
  await refused('SELECT 1 FROM migration_report LIMIT 1', 'rapport de migration');
  assert.match(await sqlOk(MAIN, APP, 'SELECT count(*) FROM schema_migrations WHERE version = 9 AND completed'), /^1$/);
  assert.match(await sqlOk(MAIN, APP, 'SELECT count(*) >= 0 FROM events'), /^t$/);
  assert.match(await sqlOk(MAIN, APP, "SELECT rolsuper OR rolcreatedb OR rolcreaterole FROM pg_roles WHERE rolname = current_user"), /^f$/);
  assert.equal(await sqlOk(MAIN, APP, "SELECT has_schema_privilege(current_user, 'public', 'CREATE')"), 'f', 'aucun droit de créer dans public');
});

test('serve et les autres commandes refusent un schéma en retard ; migrate le rattrape', { skip }, async () => {
  const late = await freshDatabase('retard');
  const empty = await freshDatabase('vide');
  const neuve = await freshDatabase('neuve');
  try {
    await sqlOk(late, OWNER, schema0008());
    // Sans droits, le rôle application ne lit même pas l'état du schéma : le message dit quoi faire.
    const blind = await cli(late, ['serve']);
    assert.notEqual(blind.code, 0);
    assert.match(blind.stderr, /synalyse migrate/);
    await sqlOk(late, OWNER, `GRANT SELECT ON schema_migrations TO ${APP}`);
    for (const args of [['serve'], ['audience', 'archive'], ['admin', 'create', '--email', 'retard@synalyse.test']]) {
      const r = await cli(late, args);
      assert.notEqual(r.code, 0, args.join(' '));
      assert.match(r.stderr, /en retard .*9.*lourde.*synalyse migrate/s, `${args.join(' ')} : ${r.stderr}`);
    }
    const vide = await cli(empty, ['serve']);
    assert.notEqual(vide.code, 0);
    assert.match(vide.stderr, /pas de schéma.*synalyse migrate/);
    // serve --migrate n'applique pas une migration lourde à une base qui a déjà un schéma.
    const auto = await cli(late, ['serve', '--migrate']);
    assert.notEqual(auto.code, 0);
    assert.match(auto.stderr, /migration 9 .*lourde.*synalyse migrate/s, auto.stderr);
    // Toute autre connexion à la base bloque la migration lourde, même sans nom d'application :
    // un serveur de la version précédente ne nomme pas les siennes.
    const others = `SELECT count(*) FROM pg_stat_activity WHERE datname = current_database() AND pid <> pg_backend_pid() AND usesysid IS NOT NULL`;
    const server = run(PSQL[0], [...PSQL.slice(1), '-U', OWNER, '-d', late, '-qAt', '-c', 'SELECT pg_sleep(60)']);
    try {
      assert.equal(await eventually(() => sqlOk(late, SUPER, others), (n) => n === '1'), '1', 'ancien serveur simulé');
      const busy = await cli(late, ['migrate']);
      assert.notEqual(busy.code, 0);
      assert.match(busy.stderr, /lourde et 1 autre\(s\) connexion\(s\) sont ouvertes sur la base \(synalyse_owner « psql »\).*--force/s, busy.stderr);
    } finally {
      await sqlOk(late, SUPER, others.replace('count(*)', 'pg_terminate_backend(pid)'));
      await server;
    }
    assert.equal(await eventually(() => sqlOk(late, SUPER, others), (n) => n === '0'), '0', 'connexion fermée');
    assert.equal(await sqlOk(late, SUPER, "SELECT count(*) FROM pg_tables WHERE tablename = 'persons'"), '0', 'rien n\'a été migré');

    const migrated = await cli(late, ['migrate']);
    assert.equal(migrated.code, 0, migrated.stderr);
    assert.match(migrated.stdout, /Migrations appliquées : 9/);
    assert.match(migrated.stderr, /migration appliquée/);
    assert.doesNotMatch(migrated.stdout, /migration appliquée/, 'le journal d\'une commande reste à part de ce qu\'elle rend');
    assert.match((await cli(late, ['migrate'])).stdout, /Schéma à jour/);
    const verified = await cli(late, ['migrate', 'verify', '9']);
    assert.equal(verified.code, 0, verified.stdout + verified.stderr);
    assert.match(verified.stdout, /aucun écart/);
    assert.notEqual((await cli(late, ['migrate', 'verify', '8'])).code, 0, 'pas de vérification pour 8');
    assert.equal(await sqlOk(late, APP, 'SELECT count(*) FROM persons'), '0', 'droits donnés par migrate');

    const fresh = await cli(empty, ['migrate']);
    assert.equal(fresh.code, 0, fresh.stderr);
    assert.match(fresh.stdout, /Migrations appliquées : 1, 2, 3, 4, 5, 6, 7, 8, 9/);

    // Base neuve : rien à copier, serve --migrate installe tout le schéma, lourde comprise.
    // L'adresse d'écoute n'existe pas : le serveur s'arrête juste après les migrations.
    const started = await cli(neuve, ['serve', '--migrate'], { SYNALYSE_LISTEN: '192.0.2.1:9' });
    assert.notEqual(started.code, 0);
    assert.match(started.stderr, /écoute sur 192\.0\.2\.1:9/, started.stderr);
    assert.equal(await sqlOk(neuve, SUPER, 'SELECT count(*) FROM schema_migrations WHERE completed'), '24');
    assert.equal(await sqlOk(neuve, SUPER, "SELECT count(*) FROM pg_class WHERE relname LIKE '%\\_v1'"), '0', 'pas d\'anciennes tables');
    assert.equal(await sqlOk(neuve, APP, 'SELECT count(*) FROM persons'), '0', 'droits donnés par serve --migrate');
    assert.equal(await sqlOk(neuve, APP, "SELECT has_table_privilege('visitor_salts', 'TRUNCATE')::text"), 'true', 'sels effacés pour de bon');
    // Limiteur des connexions (0013) : écrit par le rôle application, sur tous les serveurs.
    // Une liste de droits passe si l'un d'eux est accordé : chacun est vérifié à part.
    const rights = ['SELECT', 'INSERT', 'UPDATE', 'DELETE'].map((r) => `has_table_privilege('login_attempts', '${r}')`).join(' AND ');
    assert.equal(await sqlOk(neuve, APP, `SELECT (${rights})::text`), 'true');
  } finally {
    await dropDatabase(late);
    await dropDatabase(empty);
    await dropDatabase(neuve);
  }
});

test('la migration 0009 reprend sans perte une base au schéma 0008 avec données', { skip }, async () => {
  const db = await freshDatabase('reprise');
  try {
    await sqlOk(db, OWNER, readFileSync(`${ROOT}tests/reprise/0008.sql`, 'utf8'));
    await sqlOk(db, OWNER, OLD_EXTRA_EVENTS);
    const counts = await sqlOk(db, SUPER, `SELECT (SELECT count(*) FROM events) || ' ' || (SELECT count(*) FROM sessions) || ' ' || (SELECT count(*) FROM visitors)`);
    const migrated = await cli(db, ['migrate']);
    assert.equal(migrated.code, 0, migrated.stderr);
    const verified = await cli(db, ['migrate', 'verify', '9']);
    assert.equal(verified.code, 0, verified.stdout + verified.stderr);
    const q = (text) => sqlOk(db, SUPER, text);
    assert.equal(await q(`SELECT (SELECT count(*) FROM events) || ' ' || (SELECT count(*) FROM sessions) || ' ' || (SELECT count(*) FROM persons)`), counts);
    // Noms : pages vues, pont Matomo avec et sans prédicat.
    assert.equal(await q("SELECT count(*) FROM events_v1 WHERE kind = 0"), await q("SELECT count(*) FROM events WHERE name = '$pageview'"));
    assert.equal(await q("SELECT count(*) > 0 FROM events WHERE name = '$outlink'"), 't');
    assert.equal(await q("SELECT count(*) > 0 FROM events WHERE name = 'outlink' AND NOT props ? 'target_host'"), 't', 'outlink personnalisé gardé');
    assert.equal(await q("SELECT count(*) FROM events WHERE name = 'download' AND props ? 'target_host'"), '0');
    assert.equal(await q("SELECT count(*) FROM events WHERE name IS NULL OR name = ''"), '0');
    // Titre de page dans props sous « $title », sans écraser la propriété « title » du site ;
    // identifiants distincts sans préfixe.
    assert.equal(await q('SELECT count(*) FROM events_v1 WHERE title IS NOT NULL'), await q("SELECT count(*) FROM events WHERE props ? '$title'"));
    assert.equal(await q("SELECT props::text FROM events WHERE name = 'Lecture reprise'"), '{"title": "Article X", "$title": "Blog"}');
    assert.match(verified.stdout, /événements personnalisés nommés « \$… » .* : 1/);
    assert.equal(await q("SELECT count(*) FROM events WHERE distinct_id LIKE 'u:%'"), '0');
    // Actions recalculées : les conversions d'objectifs Matomo n'en sont plus.
    assert.equal(await q(`SELECT count(*) FROM sessions s WHERE s.actions <> (SELECT count(*) FROM events e
      WHERE e.project_id = s.project_id AND e.session_id = s.id AND (e.name IN ('$pageview', '$outlink', '$download') OR left(e.name, 1) <> '$'))`), '0');
    assert.equal(await q("SELECT (SELECT sum(events) FROM sessions) - (SELECT sum(actions) FROM sessions) = (SELECT count(*) FROM events WHERE name IN ('$matomo_goal', '$ancien'))"), 't');
    // Ordre : ORDER BY ts, uuid redonne l'ordre ORDER BY ts, id.
    assert.equal(await q(`SELECT bool_and(o.id = n.id) FROM
      (SELECT row_number() OVER (ORDER BY project_id, ts, id) AS r, id FROM events_v1) o JOIN
      (SELECT row_number() OVER (ORDER BY project_id, ts, uuid) AS r, ('x' || left(replace(uuid::text, '-', ''), 12))::bit(48)::bigint AS id FROM events) n USING (r)`), 't');
    assert.equal(await q("SELECT count(*) FROM events WHERE substr(uuid::text, 15, 1) <> '8'"), '0', 'uuid version 8');
    // Personnes : mêmes identifiants, « u:42 » et « 42 » vers la même personne.
    assert.equal(await q('SELECT count(*) FROM visitors_v1 v JOIN persons p USING (project_id, id) WHERE p.properties = v.traits AND p.first_day = v.first_day'), await q('SELECT count(*) FROM visitors_v1'));
    assert.equal(await q(`SELECT count(*) FROM visitors_v1 v WHERE v.distinct_id LIKE 'u:%' AND NOT EXISTS (
      SELECT 1 FROM person_distinct_ids a JOIN person_distinct_ids b ON b.project_id = a.project_id AND b.person_id = a.person_id
       WHERE a.project_id = v.project_id AND a.distinct_id = v.distinct_id AND b.distinct_id = substr(v.distinct_id, 3) AND a.person_id = v.id)`), '0');
    assert.equal(await q("SELECT count(*) FROM persons WHERE is_identified"), await q("SELECT count(*) FROM visitors_v1 WHERE distinct_id LIKE 'u:%'"));
    // Journées archivées : la part « pont Matomo » des libellés passe sous « $ », les totaux restent.
    assert.equal(await q("SELECT count(*) > 0 FROM audience_archive_breakdowns WHERE dimension = 'event' AND label = '$outlink'"), 't');
    assert.equal(await q("SELECT (SELECT sum(hits) FROM audience_archive_breakdowns) = (SELECT sum(hits) FROM audience_archive_breakdowns_v1)"), 't');
    assert.equal(await q("SELECT count(*) FROM audience_archive_days WHERE actions IS NOT NULL"), '0', 'ancienne définition gardée');
    // Ces journées ne connaissaient pas les lieux : toutes leurs visites y comptent comme venues d'un lieu inconnu (0024).
    const archived = (dimension) => q(`SELECT string_agg(day || ' ' || sessions, ',' ORDER BY project_id, day)
      FROM (SELECT project_id, day, sum(sessions) AS sessions FROM audience_archive_breakdowns WHERE dimension = '${dimension}' GROUP BY 1, 2) d`);
    const visits = await archived('channel');
    assert.ok(visits);
    for (const dimension of ['country', 'region', 'city']) assert.equal(await archived(dimension), visits, dimension);
    assert.equal(await q("SELECT count(*) FROM migration_report WHERE version = 9 AND item = 'visites' AND before <> after"), '0');
    assert.equal(await q("SELECT completed FROM schema_migrations WHERE version = 9"), 't');
    // Index secondaires construits après la copie ; plus d'index par visite sur les événements (0015).
    assert.equal(await q("SELECT count(*) FROM pg_indexes WHERE tablename IN ('events', 'sessions') AND indexname IN ('events_actor_idx', 'sessions_actor_idx')"), '2');
    assert.equal(await q("SELECT count(*) FROM pg_indexes WHERE indexname LIKE '%session\\_id\\_ts\\_idx' OR indexname = 'events_session_idx'"), '0');
    // Statistiques tenues à jour (0014) : chaque partition reprise porte les seuils de l'ANALYZE automatique.
    assert.equal(await q(`SELECT count(*) FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
      WHERE i.inhparent IN ('events'::regclass, 'sessions'::regclass)
        AND NOT coalesce(c.reloptions, '{}') @> ARRAY['autovacuum_analyze_threshold=1000', 'autovacuum_analyze_scale_factor=0.002']`), '0');
    assert.ok(Number(await q("SELECT count(*) FROM pg_inherits WHERE inhparent = 'events'::regclass")) > 0);
    // Les partitions reprises tiennent déjà les seuils de leur création, et 0009 ne construit plus
    // l'index par visite : 0014 et 0015 sont éprouvées sur l'état qu'elles corrigent. Une partition
    // de chaque table privée des seuils, l'index par visite reconstruit, versions 14 et 15
    // oubliées, puis migrate les rejoue. Le fillfactor des visites reste.
    const first = (table) => q(`SELECT c.relname FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
      WHERE i.inhparent = '${table}'::regclass ORDER BY 1 LIMIT 1`);
    const [eventsPart, sessionsPart] = [await first('events'), await first('sessions')];
    for (const part of [eventsPart, sessionsPart]) await q(`ALTER TABLE ${part} RESET (autovacuum_analyze_threshold, autovacuum_analyze_scale_factor)`);
    await q('CREATE INDEX events_session_idx ON events (project_id, session_id, ts) WHERE session_id IS NOT NULL');
    const visitIndexes = "SELECT count(*) FROM pg_indexes WHERE indexname LIKE '%session\\_id\\_ts\\_idx' OR indexname = 'events_session_idx'";
    assert.ok(Number(await q(visitIndexes)) > 1, 'index par visite reconstruit, partitions comprises');
    await q('DELETE FROM schema_migrations WHERE version IN (14, 15)');
    const replayed = await cli(db, ['migrate']);
    assert.equal(replayed.code, 0, replayed.stdout + replayed.stderr);
    assert.match(replayed.stdout, /Migrations appliquées : 14, 15 \(/);
    assert.equal(await q(visitIndexes), '0', 'index par visite retiré par 0015, partitions comprises');
    const sorted = (part) => q(`SELECT array_to_string(ARRAY(SELECT unnest(reloptions) ORDER BY 1), ',') FROM pg_class WHERE relname = '${part}'`);
    assert.equal(await sorted(eventsPart), 'autovacuum_analyze_scale_factor=0.002,autovacuum_analyze_threshold=1000');
    assert.equal(await sorted(sessionsPart), 'autovacuum_analyze_scale_factor=0.002,autovacuum_analyze_threshold=1000,fillfactor=80');
    // Vérification faite : les anciennes tables, et leurs données personnelles, peuvent partir.
    const dropped = await cli(db, ['migrate', 'verify', '9', '--drop']);
    assert.equal(dropped.code, 0, dropped.stdout + dropped.stderr);
    assert.match(dropped.stdout, /Anciennes tables supprimées/);
    assert.equal(await q("SELECT count(*) FROM pg_class WHERE relname LIKE '%\\_v1'"), '0');
    assert.match((await cli(db, ['migrate', 'verify', '9'])).stderr, /rien à comparer/);
    // Sans version : la vérification générale de la base (celle d'après une restauration).
    const general = await cli(db, ['migrate', 'verify']);
    assert.equal(general.code, 0, general.stdout + general.stderr);
    assert.match(general.stdout, /Schéma à jour\.[\s\S]*Sel du jour : table UNLOGGED[\s\S]*Partitions présentes[\s\S]*Lignes : organisations \d+[\s\S]*Base vérifiée\./);
    assert.ok(!general.stdout.includes('*_v1'), 'anciennes tables retirées : rien à en dire');
    assert.match((await cli(db, ['migrate', 'verify', '--drop'])).stderr, /verify 9 --drop/);
    assert.match(general.stderr, /enregistrement\(s\) sans fichier/, 'le jeu de reprise n\'a pas les fichiers de ses enregistrements');
  } finally {
    await dropDatabase(db);
  }
});

test('la migration 0009 interrompue reprend où elle s\'était arrêtée ; verify voit les écarts sans montrer de données', { skip }, async () => {
  const db = await freshDatabase('interruption');
  try {
    await sqlOk(db, OWNER, readFileSync(`${ROOT}tests/reprise/0008.sql`, 'utf8'));
    const q = (text) => sqlOk(db, SUPER, text);
    const total = await q('SELECT count(*) FROM events');
    const stopped = await cli(db, ['migrate'], { SYNALYSE_TEST_0009_STOP_AFTER: '1' });
    assert.notEqual(stopped.code, 0);
    assert.match(stopped.stderr, /arrêt demandé .* après 1 mois/, stopped.stderr);
    assert.equal(await q("SELECT completed || ' ' || jsonb_array_length(progress -> 'mois') FROM schema_migrations WHERE version = 9"), 'false 1');
    const partial = Number(await q('SELECT count(*) FROM events'));
    assert.ok(partial > 0 && partial < Number(total), `copie partielle : ${partial} sur ${total}`);
    const refused = await cli(db, ['serve']);
    assert.notEqual(refused.code, 0, 'schéma en retard : le serveur refuse');
    assert.match(refused.stderr, /synalyse migrate/);

    const resumed = await cli(db, ['migrate']);
    assert.equal(resumed.code, 0, resumed.stderr);
    assert.match(resumed.stdout, /Migrations appliquées : 9/);
    assert.equal(await q('SELECT count(*) FROM events'), total);
    const clean = await cli(db, ['migrate', 'verify', '9']);
    assert.equal(clean.code, 0, clean.stdout + clean.stderr);

    // Un événement perdu, une visite et une fiche modifiées : chaque contrôle le dit, sans
    // afficher d'identifiant d'utilisateur ni de propriété.
    await q("DELETE FROM events WHERE uuid = (SELECT uuid FROM events WHERE name = '$pageview' ORDER BY ts, uuid LIMIT 1)");
    // Actions : la suppression baisse le compte des événements, la hausse ici celui des visites ;
    // les deux ne peuvent pas s'annuler.
    await q('UPDATE sessions SET pageviews = pageviews + 1, actions = actions + 1 WHERE id = (SELECT id FROM sessions ORDER BY anchor_at, id LIMIT 1)');
    await q(`UPDATE persons SET properties = properties || '{"secret": "valeur-privee"}' WHERE id = (SELECT id FROM persons ORDER BY id LIMIT 1)`);
    const seen = await cli(db, ['migrate', 'verify', '9', '--drop']);
    assert.notEqual(seen.code, 0, 'des écarts');
    for (const check of ['visites', 'événements', 'contenu', 'actions', 'personnes']) assert.match(seen.stdout, new RegExp(`écart \\[${check}\\]`), check);
    assert.match(seen.stdout, /personne \d+ : fiche → différente : propriétés/);
    assert.doesNotMatch(seen.stdout, /valeur-privee|client-\d|secret/, 'aucune donnée personnelle dans la sortie');
    assert.match(seen.stderr, /écart\(s\) ; les anciennes tables sont gardées/);
    assert.equal(await q("SELECT to_regclass('events_v1') IS NOT NULL"), 't');
  } finally {
    await dropDatabase(db);
  }
});

test('reprise : un utilisateur migré garde sa fiche, par l\'import comme par le traceur', { skip }, async (t) => {
  // Seulement sur la base de la tâche « reprise » (jeu tests/reprise/0008.sql migré).
  const cookie = await login();
  const me = (await call('GET', '/api/v1/me', { cookie })).body;
  let project;
  for (const org of me.organizations) {
    const list = (await call('GET', `/api/v1/orgs/${org.id}/projects`, { cookie })).body.projects;
    project = project ?? list.find((p) => p.name === 'Reprise boutique');
  }
  if (!project) {
    t.skip('base de reprise absente');
    return;
  }
  const root = `/api/v1/projects/${project.id}`;
  const person = (await call('GET', `${root}/visitors?q=client-1`, { cookie })).body.visitors.find((v) => v.user === 'client-1');
  assert.ok(person, 'utilisateur migré');
  const total = (await call('GET', `${root}/visitors`, { cookie })).body.total;
  const ts = Date.now() - 60_000;
  const imported = await importEvents({ cookie }, project.id, [
    { ts, visitor: 'continuite', user: 'client-1', ua: BROWSER, u: 'https://demo.test/continuite', ti: 'Continuité' },
  ]);
  assert.deepEqual(imported.body, { accepted: 1, rejected: 0, duplicates: 0 });
  await track(project.public_key, [{ t: 'pageview', u: 'https://demo.test/continuite/traceur', ti: 'Traceur' }],
    { distinct: 'u:client-1', ua: `${BROWSER} Continuite/${Date.now()}` });
  const feed = await eventually(() => call('GET', `${root}/visitors/${person.id}/events?limit=5`, { cookie }),
    (r) => r.body.events?.[0]?.path === '/continuite/traceur');
  assert.deepEqual(feed.body.events.slice(0, 2).map((e) => [e.path, e.title]), [['/continuite/traceur', 'Traceur'], ['/continuite', 'Continuité']]);
  assert.equal((await call('GET', `${root}/visitors`, { cookie })).body.total, total, 'aucune nouvelle personne');
});

test('le rédacteur écrit le nouveau schéma par lots : uuid, acteur, identifiant canonique, fiche', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const start = Date.UTC(2026, 9, 5, 8);
  const events = [];
  for (let i = 0; i < 1200; i++) {
    const user = `lot-${i % 3}`;
    const ts = start + i * 1000;
    const kind = i % 4;
    const base = { ts, visitor: user, user, ua: BROWSER, u: `https://demo.test/p${i % 7}` };
    if (kind === 1) events.push({ ...base, t: 'event', n: 'outlink', p: { target_host: 'ailleurs.test' } });
    else if (kind === 2) events.push({ ...base, t: 'event', n: 'Achat', ti: 'Panier' });
    else events.push({ ...base, traits: { rang: i } });
  }
  const res = await importEvents({ cookie }, project.id, events);
  assert.deepEqual(res.body, { accepted: 1200, rejected: 0, duplicates: 0 });
  const q = (text) => sqlOk(MAIN, SUPER, text);
  const p = project.id;
  assert.equal(await q(`SELECT count(*) || ' ' || count(DISTINCT uuid) FROM events WHERE project_id = ${p}`), '1200 1200');
  // Import : uuid v8 déterministe ; rejoué, l'import ne double rien.
  assert.equal(await q(`SELECT count(*) FROM events WHERE project_id = ${p} AND substr(uuid::text, 15, 1) <> '8'`), '0', 'uuid v8');
  const uuids = await q(`SELECT md5(string_agg(uuid::text, ',' ORDER BY ts, uuid)) FROM events WHERE project_id = ${p}`);
  const replay = await importEvents({ cookie }, project.id, events);
  assert.deepEqual(replay.body, { accepted: 0, rejected: 0, duplicates: 1200 });
  assert.equal(await q(`SELECT md5(string_agg(uuid::text, ',' ORDER BY ts, uuid)) FROM events WHERE project_id = ${p}`), uuids);
  assert.equal(await q(`SELECT string_agg(DISTINCT distinct_id, ',' ORDER BY distinct_id) FROM events WHERE project_id = ${p}`), 'lot-0,lot-1,lot-2');
  assert.equal(await q(`SELECT count(*) FROM events e WHERE project_id = ${p} AND actor_id <> (SELECT person_id FROM person_distinct_ids m WHERE m.project_id = e.project_id AND m.distinct_id = e.distinct_id)`), '0');
  assert.equal(await q(`SELECT count(*) FROM events WHERE project_id = ${p} AND name = '$outlink'`), '300');
  assert.equal(await q(`SELECT count(*) FROM events WHERE project_id = ${p} AND name = 'Achat' AND props->>'$title' = 'Panier'`), '300');
  assert.equal(await q(`SELECT sum(pageviews) || ' ' || sum(actions) || ' ' || sum(events) FROM sessions WHERE project_id = ${p}`), '600 1200 1200');
  assert.equal(await q(`SELECT count(*) || ' ' || bool_and(is_identified) FROM persons WHERE project_id = ${p}`), '3 true');
  assert.equal(await q(`SELECT properties->>'rang' FROM persons p JOIN person_distinct_ids m ON m.project_id = p.project_id AND m.person_id = p.id WHERE p.project_id = ${p} AND m.distinct_id = 'lot-0'`), '1191', 'propriétés pliées dans l\'ordre');

  // Traceur : « u:77 » devient « 77 », la personne est identifiée.
  const live = await newProject(cookie);
  await track(live.public_key, [{ t: 'pageview', u: 'https://demo.test/' }], { distinct: 'u:77', ua: `${BROWSER} Lot/${Date.now()}` });
  const visitors = await eventually(() => call('GET', `/api/v1/projects/${live.id}/visitors`, { cookie }), (r) => r.body.total === 1);
  assert.equal(visitors.body.visitors[0].user, '77');
  assert.equal(await sqlOk(MAIN, SUPER, `SELECT string_agg(distinct_id, ',') FROM person_distinct_ids WHERE project_id = ${live.id}`), '77');
  assert.equal(await sqlOk(MAIN, SUPER, `SELECT distinct_id FROM events WHERE project_id = ${live.id}`), '77');
  // En direct : uuid v7, dans l'ordre d'arrivée même à instant égal.
  assert.equal(await sqlOk(MAIN, SUPER, `SELECT substr(uuid::text, 15, 1) FROM events WHERE project_id = ${live.id}`), '7');
});
