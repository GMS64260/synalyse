// Étape 5a-3 : point d'autorisation unique (rôles par projet, accès du support), journal d'audit,
// identifiant de requête, /readyz, /metrics, état du service, secrets en fichier, TLS, journaux JSON.
// Chaque test travaille dans une organisation à lui, créée par « synalyse admin create » : les
// réglages du journal qu'il change ne touchent pas les autres fichiers de tests, lancés en parallèle.
// Ces tests parlent à PostgreSQL et lancent le binaire : SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI
// (bin/dev test les fournit), SYNALYSE_TEST_METRICS pour l'écoute interne de /metrics.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { BASE, BROWSER, PASSWORD, call, eventually, login, probe, track } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI;
const METRICS = process.env.SYNALYSE_TEST_METRICS;
const skip = !PSQL || !CLI ? 'SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI requis' : false;
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
const APP = process.env.SYNALYSE_TEST_APP_ROLE || 'synalyse_app';
const RANGE = 'from=2026-11-01&to=2026-11-30';

function run(command, args, { env = process.env, input } = {}) {
  return new Promise((resolve) => {
    const child = spawn(command, args, { env, stdio: ['pipe', 'pipe', 'pipe'] });
    let stdout = '', stderr = '';
    child.stdout.on('data', (d) => { stdout += d; });
    child.stderr.on('data', (d) => { stderr += d; });
    child.on('close', (code) => resolve({ code, stdout, stderr }));
    child.stdin.on('error', () => {}); // un programme peut finir sans lire son entrée
    child.stdin.end(input ?? '');
  });
}

/** Requête SQL sous un rôle ; renvoie { code, out, err }. */
async function psql(text, user = SUPER) {
  const r = await run(PSQL[0], [...PSQL.slice(1), '-U', user, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-qAt', '-f', '-'], { input: text });
  return { code: r.code, out: r.stdout.trim(), err: r.stderr };
}

async function sql(text) {
  const r = await psql(text);
  assert.equal(r.code, 0, `${text}\n${r.err}`);
  return r.out;
}

/** Lance le binaire ; une variable à `undefined` est retirée de l'environnement. */
function cli(args, env = {}) {
  const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX ? [process.env.SYNALYSE_TEST_CLI_PREFIX] : [];
  const merged = { ...process.env, ...env };
  for (const [key, value] of Object.entries(merged)) if (value === undefined) delete merged[key];
  return run(CLI, [...prefix, ...args], { env: merged });
}

const DB_URLS = ['SYNALYSE_DATABASE_URL', 'SYNALYSE_DATABASE_OWNER_URL'];

/** Paramètres ajoutés aux adresses de la base : bin/dev les reçoit par SYNALYSE_DEV_DB_PARAMS,
 *  un binaire lancé directement (CI) par ses adresses, complétées ici. */
function dbParams(params, extra = {}) {
  const env = { SYNALYSE_DEV_DB_PARAMS: params, ...extra };
  for (const key of DB_URLS.filter((k) => process.env[k])) {
    env[key] = process.env[key] + (process.env[key].includes('?') ? '&' : '?') + params;
  }
  return env;
}

/** Connexion propriétaire remplacée par celle de l'application : bin/dev la lit dans
 *  SYNALYSE_DEV_OWNER, un binaire lancé directement (CI) dans SYNALYSE_DATABASE_OWNER_URL. */
const WITHOUT_OWNER = {
  SYNALYSE_DEV_OWNER: 'app',
  ...(process.env.SYNALYSE_DATABASE_URL ? { SYNALYSE_DATABASE_OWNER_URL: process.env.SYNALYSE_DATABASE_URL } : {}),
};

const unique = (label) => `${label}-${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}@synalyse.test`;

/** Compte propriétaire d'une organisation neuve : { email, cookie, org }. */
async function owner(label) {
  const email = unique(label);
  const r = await cli(['admin', 'create', '--email', email, '--org', `Org ${label}`], { SYNALYSE_ADMIN_PASSWORD: PASSWORD });
  assert.equal(r.code, 0, r.stderr);
  const cookie = await login(email);
  const me = await call('GET', '/api/v1/me', { cookie });
  return { email, cookie, org: me.body.organizations[0].id, user: me.body.user.id };
}

/** Membre ajouté à une organisation, avec le mot de passe des comptes d'essai. */
async function member(org, from, role, label = 'membre') {
  const email = unique(label);
  const id = await sql(`WITH u AS (INSERT INTO users (email, password_hash)
                                   SELECT '${email}', password_hash FROM users WHERE email = '${from}' RETURNING id)
                        INSERT INTO memberships (org_id, user_id, role) SELECT ${org}, id, '${role}' FROM u RETURNING user_id`);
  return { email, cookie: await login(email), user: Number(id) };
}

async function project(cookie, org, name = `Projet ${Math.random().toString(36).slice(2, 7)}`, token = undefined) {
  const res = await call('POST', `/api/v1/orgs/${org}/projects`, { cookie, token, body: { name, timezone: 'Europe/Paris', domains: ['demo.test'], exempt_mode: false } });
  assert.equal(res.status, 200, JSON.stringify(res.body));
  return res.body;
}

async function journal(cookie, org, query = '') {
  const res = await call('GET', `/api/v1/orgs/${org}/audit?limit=200${query}`, { cookie });
  assert.equal(res.status, 200, JSON.stringify(res.body));
  return res.body.entries;
}

test('chaque réponse porte un identifiant de requête, tiré par le serveur sans mandataire de confiance', async () => {
  const first = await call('GET', '/api/v1/me');
  const id = first.headers.get('x-request-id');
  assert.match(id, /^[0-9a-f]{24}$/);
  const forged = await call('GET', '/api/v1/me', { headers: { 'x-request-id': 'forge-123' } });
  assert.notEqual(forged.headers.get('x-request-id'), 'forge-123', 'la valeur du client est ignorée');
  assert.notEqual(forged.headers.get('x-request-id'), id);
  const page = await probe('/');
  assert.match(page.headers.get('x-request-id'), /^[0-9a-f]{24}$/, 'aussi hors de l\'API');
});

test('/readyz dit si le serveur peut recevoir du trafic ; /metrics reste sur l\'écoute interne', { skip: METRICS ? false : 'SYNALYSE_TEST_METRICS requis' }, async () => {
  const ready = await call('GET', '/readyz');
  assert.equal(ready.status, 200);
  assert.deepEqual(ready.body, { ready: true }, 'l\'écoute publique ne donne que l\'état');
  assert.equal((await probe('/metrics')).status, 404, 'pas sur l\'écoute publique');
  const detailed = await fetch(`${METRICS}/readyz`);
  assert.equal(detailed.status, 200);
  assert.deepEqual(await detailed.json(), { ready: true, problems: [], warnings: [] }, 'le détail sur l\'écoute interne');

  const read = async () => {
    const res = await fetch(`${METRICS}/metrics`);
    assert.equal(res.status, 200);
    assert.match(res.headers.get('content-type'), /^text\/plain; version=0\.0\.4/);
    return res.text();
  };
  const value = (text, line) => Number(text.split('\n').find((l) => l.startsWith(line + ' '))?.slice(line.length + 1));
  const before = await read();
  for (const family of ['synalyse_build_info', 'synalyse_ingest_queue_bytes', 'synalyse_ingest_bytes_in_flight',
    'synalyse_ingest_lost_total{reason="partition"}', 'synalyse_ingest_lost_total{reason="queue_full"}',
    'synalyse_ingest_rejected_total{reason="robot"}', 'synalyse_job_last_success_timestamp_seconds{task="partitions"}',
    'synalyse_job_failing{task="audit_purge"}', 'synalyse_partition_missing{month="current"}', 'synalyse_data_dir_free_bytes',
    'synalyse_retention_late_projects', 'synalyse_database_size_bytes', 'synalyse_ingest_writes_total{queue="live"}',
    'synalyse_ingest_write_seconds_total{queue="import"}', 'synalyse_ingest_retries_total']) {
    assert.ok(before.includes(family), `${family} absent`);
  }
  assert.ok(!before.includes('synalyse_events_lost_total'), 'le nom de l\'architecture (§ 5.4) : synalyse_ingest_lost_total');
  // Aucune étiquette par projet, par visiteur ni par adresse.
  for (const line of before.split('\n').filter((l) => l.includes('{'))) {
    const labels = line.slice(line.indexOf('{') + 1, line.indexOf('}')).split(',').map((p) => p.split('=')[0]);
    for (const label of labels) assert.ok(['version', 'reason', 'source', 'class', 'task', 'month', 'level', 'queue'].includes(label), line);
  }
  const robots = value(before, 'synalyse_ingest_rejected_total{reason="robot"}');
  const unknown = value(before, 'synalyse_ingest_rejected_total{reason="unknown_project"}');
  await track('cle-inconnue', [{ u: 'https://demo.test/' }], { ua: 'Googlebot/2.1 (+http://www.google.com/bot.html)' });
  await track('cle-inconnue', [{ u: 'https://demo.test/' }], { ua: BROWSER });
  const after = await read();
  assert.ok(value(after, 'synalyse_ingest_rejected_total{reason="robot"}') >= robots + 1);
  assert.ok(value(after, 'synalyse_ingest_rejected_total{reason="unknown_project"}') >= unknown + 1);
});

test('une rafale de /readyz ne prive ni l\'API ni l\'import de connexions', { skip }, async () => {
  const o = await owner('rafale');
  const p = await project(o.cookie, o.org);
  const ingest = await call('POST', `/api/v1/projects/${p.id}/tokens`, { cookie: o.cookie, body: { name: 'import', scope: 'ingest' } });
  const event = (n) => ({ ts: Date.parse('2026-11-10T09:00:00Z') + n * 1000, visitor: `r${n}`, ua: BROWSER, u: `https://demo.test/${n}` });
  for (let round = 0; round < 3; round += 1) {
    const started = Date.now();
    const burst = Array.from({ length: 40 }, () => call('GET', '/readyz'));
    const [me, imported] = await Promise.all([
      call('GET', '/api/v1/me', { cookie: o.cookie }),
      call('POST', `/api/v1/projects/${p.id}/import`, { token: ingest.body.token, body: { events: [event(round)] } }),
    ]);
    const probes = await Promise.all(burst);
    assert.equal(me.status, 200);
    assert.deepEqual(imported.body, { accepted: 1, rejected: 0, duplicates: 0 });
    assert.ok(probes.every((r) => r.status === 200 && r.body.ready === true), JSON.stringify(probes.map((r) => r.status)));
    assert.ok(Date.now() - started < 4000, `tour ${round} : ${Date.now() - started} ms`);
  }
});

test('connexions, jetons et réglages sont écrits au journal, avec l\'identifiant de la requête', { skip }, async () => {
  const o = await owner('journal');
  const wrong = await call('POST', '/api/v1/auth/login', { body: { email: o.email, password: 'pas-le-bon-mot-de-passe' } });
  assert.equal(wrong.status, 400);
  const p = await project(o.cookie, o.org);
  const created = await call('POST', `/api/v1/projects/${p.id}/tokens`, { cookie: o.cookie, body: { name: 'export', scope: 'read' } });
  assert.equal(created.status, 200);
  const revoked = await call('DELETE', `/api/v1/projects/${p.id}/tokens/${created.body.id}`, { cookie: o.cookie });
  assert.equal(revoked.status, 200);
  const renamed = await call('PATCH', `/api/v1/projects/${p.id}`, { cookie: o.cookie, body: { name: 'Nouveau nom', timezone: 'Europe/Paris' } });
  assert.equal(renamed.status, 200);

  const entries = await journal(o.cookie, o.org);
  const find = (action) => entries.find((e) => e.action === action);
  const signIn = find('auth.login');
  assert.ok(signIn, 'connexion réussie');
  assert.equal(signIn.actor.label, o.email);
  assert.match(signIn.ip, /^[0-9a-f.:]+$/, 'adresse complète par défaut');
  const failed = find('auth.login_failed');
  // N'importe qui peut taper l'adresse d'un membre : l'auteur est inconnu, le compte visé est la cible.
  assert.deepEqual(failed.after, { reason: 'password', account: o.email });
  assert.deepEqual([failed.actor.type, failed.actor.label], ['anonymous', '']);
  assert.deepEqual(failed.target, { type: 'user', id: String(o.user) });
  assert.equal(failed.request_id, wrong.headers.get('x-request-id'));

  const token = find('token.create');
  assert.equal(token.request_id, created.headers.get('x-request-id'));
  assert.deepEqual(token.after, { name: 'export', scope: 'read', matomo_compatible: false });
  assert.equal(token.target.id, String(created.body.id));
  assert.equal(token.project_id, p.id);
  assert.equal(token.ip, null, 'l\'adresse ne sert qu\'aux événements d\'authentification');
  assert.ok(!JSON.stringify(entries).includes(created.body.token), 'jamais la valeur du jeton');
  assert.deepEqual(find('token.revoke').before, { name: 'export', scope: 'read' });
  const update = find('project.update');
  assert.deepEqual(update.before, { name: p.name });
  assert.deepEqual(update.after, { name: 'Nouveau nom' }, 'seuls les champs changés');
  assert.ok(find('project.create'));

  // Pages : du plus récent au plus ancien, sans recouvrement.
  for (let i = 0; i < 3; i += 1) {
    await call('POST', `/api/v1/projects/${p.id}/tokens`, { cookie: o.cookie, body: { name: `t${i}`, scope: 'read' } });
  }
  // Toutes au même instant (à la microseconde) : seul l'identifiant les départage.
  await sql(`UPDATE audit_log SET at = date_trunc('second', now()) WHERE org_id = ${o.org} AND action = 'token.create'`);
  const first = await call('GET', `/api/v1/orgs/${o.org}/audit?action=token.create&limit=2`, { cookie: o.cookie });
  assert.equal(first.body.entries.length, 2);
  assert.equal(first.body.entries[0].after.name, 't2');
  assert.ok(first.body.next_cursor);
  const next = await call('GET', `/api/v1/orgs/${o.org}/audit?action=token.create&limit=2&cursor=${first.body.next_cursor}`, { cookie: o.cookie });
  assert.deepEqual(next.body.entries.map((e) => e.after.name), ['t0', 'export']);
  assert.equal(next.body.next_cursor, null);
  // Un curseur abîmé est refusé. Tronqué, il peut encore se décoder en un curseur valide (autre
  // position, même organisation) : on l'abîme par un caractère hors de l'alphabet base64url.
  const damaged = await call('GET', `/api/v1/orgs/${o.org}/audit?cursor=${first.body.next_cursor.slice(0, -1)}!`, { cookie: o.cookie });
  assert.equal(damaged.status, 400);
  assert.equal(damaged.body.error.code, 'bad_request');

  // Déconnexion : la révocation de la session est écrite aussi.
  const out = await call('POST', '/api/v1/auth/logout', { cookie: o.cookie });
  assert.equal(out.status, 200);
  const again = await login(o.email);
  assert.ok((await journal(again, o.org, '&action=auth.logout')).length === 1);
});

test('« synalyse admin token » n\'écrit que la valeur du jeton d\'organisation, et la création au journal', { skip }, async () => {
  const o = await owner('jeton');
  const p = await project(o.cookie, o.org);
  const made = await cli(['admin', 'token', '--org', String(o.org), '--name', 'tableau de bord']);
  assert.equal(made.code, 0, made.stderr);
  assert.match(made.stdout, /^syn_[0-9a-f]{64}\n$/, 'la valeur seule, à diriger vers un fichier de secret');
  const token = made.stdout.trim();
  assert.ok(!made.stderr.includes(token), 'jamais dans les messages');
  assert.match(made.stderr, new RegExp(`organisation n° ${o.org}, « Org jeton » \\(portée read\\)`));

  const seen = await call('GET', `/api/v1/orgs/${o.org}/projects`, { token });
  assert.deepEqual(seen.body.projects.map((x) => x.id), [p.id]);
  const [listed] = (await call('GET', `/api/v1/orgs/${o.org}/tokens`, { cookie: o.cookie })).body.tokens;
  assert.deepEqual([listed.name, listed.scope, listed.created_by], ['tableau de bord', 'read', null]);
  const [entry] = await journal(o.cookie, o.org, '&action=token.create');
  assert.deepEqual([entry.actor.type, entry.actor.label], ['system', 'commande synalyse admin token']);
  assert.deepEqual([entry.project_id, entry.target.type, entry.target.id], [null, 'token', String(listed.id)]);
  assert.deepEqual(entry.after, { name: 'tableau de bord', scope: 'read', matomo_compatible: false });

  // Une action faite avec ce jeton porte son nom au journal.
  const wide = await cli(['admin', 'token', '--org', String(o.org), '--name', 'installateur', '--scope', 'admin']);
  assert.equal(wide.code, 0, wide.stderr);
  await project(undefined, o.org, 'Site ajouté', wide.stdout.trim());
  const [added] = await journal(o.cookie, o.org, '&action=project.create');
  assert.deepEqual([added.actor.type, added.actor.label], ['token', 'installateur']);

  for (const args of [
    ['--name', 'x'],
    ['--org', String(o.org)],
    ['--org', 'un', '--name', 'x'],
    ['--org', '999999999', '--name', 'x'],
    ['--org', String(o.org), '--name', 'x', '--scope', 'tout'],
  ]) {
    const refused = await cli(['admin', 'token', ...args]);
    assert.notEqual(refused.code, 0, args.join(' '));
    assert.equal(refused.stdout, '', args.join(' '));
  }
  assert.equal((await call('GET', `/api/v1/orgs/${o.org}/tokens`, { cookie: o.cookie })).body.tokens.length, 2, 'un refus ne crée rien');
});

test('le journal se lit par les administrateurs de l\'organisation seulement', { skip }, async () => {
  const o = await owner('lecture');
  const m = await member(o.org, o.email, 'member');
  const a = await member(o.org, o.email, 'admin', 'admin');
  assert.equal((await call('GET', `/api/v1/orgs/${o.org}/audit`, { cookie: m.cookie })).status, 403);
  assert.equal((await call('GET', `/api/v1/orgs/${o.org}/audit`, { cookie: a.cookie })).status, 200);
  const stranger = await owner('etranger');
  assert.equal((await call('GET', `/api/v1/orgs/${o.org}/audit`, { cookie: stranger.cookie })).status, 404);
  const p = await project(o.cookie, o.org);
  const token = await call('POST', `/api/v1/projects/${p.id}/tokens`, { cookie: o.cookie, body: { name: 'admin', scope: 'admin' } });
  assert.equal((await call('GET', `/api/v1/orgs/${o.org}/audit`, { token: token.body.token })).status, 403, 'pas avec un jeton');
});

test('l\'adresse IP des connexions suit le réglage de l\'organisation : complète, tronquée ou absente', { skip }, async () => {
  const o = await owner('adresse');
  const latest = async () => (await journal(o.cookie, o.org, '&action=auth.login'))[0];
  assert.match((await latest()).ip, /^\d+\.\d+\.\d+\.\d+$|^[0-9a-f:]+$/);
  const bad = await call('PATCH', `/api/v1/orgs/${o.org}`, { cookie: o.cookie, body: { audit_ip: 'moitié' } });
  assert.equal(bad.status, 400);
  // Six mois au plus pour les adresses (décision 7).
  for (const days of [0, 184, 400]) {
    assert.equal((await call('PATCH', `/api/v1/orgs/${o.org}`, { cookie: o.cookie, body: { audit_ip_days: days } })).status, 400, `${days}`);
  }
  const set = await call('PATCH', `/api/v1/orgs/${o.org}`, { cookie: o.cookie, body: { audit_ip: 'truncated', audit_ip_days: 30 } });
  assert.equal(set.status, 200);
  assert.deepEqual(set.body.audit, { ip: 'truncated', ip_days: 30, retention_days: 365 });
  await login(o.email);
  assert.match((await latest()).ip, /^\d+\.\d+\.\d+\.0\/24$|^[0-9a-f:]+\/48$/, 'réseau /24 ou /48');
  await call('PATCH', `/api/v1/orgs/${o.org}`, { cookie: o.cookie, body: { audit_ip: 'none' } });
  await login(o.email);
  assert.equal((await latest()).ip, null);
  const change = (await journal(o.cookie, o.org, '&action=org.update'))[0];
  assert.deepEqual(change.after, { audit: { ip: 'none', ip_days: 30, retention_days: 365 } });
  const org = await call('GET', `/api/v1/orgs/${o.org}`, { cookie: o.cookie });
  assert.equal(org.body.role, 'owner');
});

test('une connexion bloquée est écrite une fois par fenêtre de blocage', { skip }, async () => {
  const o = await owner('bloque');
  for (let i = 0; i < 8; i += 1) {
    assert.equal((await call('POST', '/api/v1/auth/login', { body: { email: o.email, password: 'faux-mot-de-passe-0' } })).status, 400);
  }
  assert.equal((await call('POST', '/api/v1/auth/login', { body: { email: o.email, password: PASSWORD } })).status, 429);
  assert.equal((await call('POST', '/api/v1/auth/login', { body: { email: o.email, password: PASSWORD } })).status, 429);
  const entries = await journal(o.cookie, o.org, '&action=auth.login_');
  assert.equal(entries.filter((e) => e.action === 'auth.login_blocked').length, 1);
  assert.equal(entries.filter((e) => e.action === 'auth.login_failed').length, 8);
  assert.ok(entries.every((e) => e.actor.type === 'anonymous' && e.after.account === o.email), 'attribuées à personne');
});

test('le rôle application écrit au journal mais ne peut ni le modifier ni l\'effacer', { skip }, async () => {
  const id = await sql("INSERT INTO audit_log (actor_type, action) VALUES ('system', 'essai.droits') RETURNING id");
  assert.equal((await psql(`SELECT action FROM audit_log WHERE id = ${id}`, APP)).out, 'essai.droits');
  const inserted = await psql("INSERT INTO audit_log (actor_type, action) VALUES ('system', 'essai.app') RETURNING id", APP);
  assert.equal(inserted.code, 0, inserted.err);
  for (const statement of [`UPDATE audit_log SET action = 'falsifié' WHERE id = ${id}`, `DELETE FROM audit_log WHERE id = ${id}`, 'TRUNCATE audit_log']) {
    const r = await psql(statement, APP);
    assert.notEqual(r.code, 0, statement);
    assert.match(r.err, /permission denied/, statement);
  }
  assert.equal(await sql(`SELECT action FROM audit_log WHERE id = ${id}`), 'essai.droits');
  await sql(`DELETE FROM audit_log WHERE id IN (${id}, ${inserted.out})`);
});

test('la purge du journal passe par la connexion propriétaire, garde un an au moins et s\'écrit elle-même', { skip }, async () => {
  const o = await owner('purge');
  // Un an au moins : ni l'API ni le rôle application ne raccourcissent la garde du journal, et
  // les adresses ne se gardent pas plus de six mois.
  assert.equal((await call('PATCH', `/api/v1/orgs/${o.org}`, { cookie: o.cookie, body: { audit_retention_days: 30 } })).status, 400);
  for (const statement of [`UPDATE organizations SET audit_retention_days = 30 WHERE id = ${o.org}`,
    `UPDATE organizations SET audit_ip_days = 400 WHERE id = ${o.org}`]) {
    const r = await psql(statement, APP);
    assert.notEqual(r.code, 0, statement);
    assert.match(r.err, /check constraint/, statement);
  }
  const set = await call('PATCH', `/api/v1/orgs/${o.org}`, { cookie: o.cookie, body: { audit_retention_days: 365, audit_ip_days: 7 } });
  assert.equal(set.status, 200, JSON.stringify(set.body));
  const ids = await sql(`INSERT INTO audit_log (at, org_id, actor_type, action, ip) VALUES
      (now() - interval '400 days', ${o.org}, 'system', 'essai.ancien', '198.51.100.7'),
      (now() - interval '40 days', ${o.org}, 'system', 'essai.recent', NULL),
      (now() - interval '10 days', ${o.org}, 'system', 'auth.login', '198.51.100.8'),
      (now() - interval '1 day', ${o.org}, 'system', 'auth.login', '198.51.100.9')
    RETURNING id`);
  const [old, recent, aging, fresh] = ids.split('\n');

  // Sans la connexion propriétaire, rien ne s'efface : le rôle application n'en a pas le droit. L'entrée ne se recompte pas
  // ici : la tâche du serveur, qui a cette connexion, peut passer à cet instant.
  const refused = await cli(['jobs', 'run', '--now', 'audit_purge'], WITHOUT_OWNER);
  assert.notEqual(refused.code, 0);
  assert.match(refused.stderr, /audit_purge.*permission denied/s, refused.stderr);

  // Un instant futur ne purge jamais le journal en avance.
  const future = await cli(['jobs', 'run', '--now', '2099-01-01T00:00:00Z', '--allow-future', 'audit_purge']);
  assert.notEqual(future.code, 0);
  assert.match(future.stderr, /audit_purge/);

  const done = await eventually(async () => {
    const r = await cli(['jobs', 'run', '--now', 'audit_purge']);
    return { ...r, gone: await sql(`SELECT count(*) FROM audit_log WHERE id = ${old}`) };
  }, (r) => r.code === 0 && r.gone === '0', { timeout: 20000 });
  assert.equal(done.code, 0, done.stderr);
  assert.equal(done.gone, '0', 'entrée plus ancienne que la garde de l\'organisation');
  assert.equal(await sql(`SELECT count(*) FROM audit_log WHERE id = ${recent}`), '1', 'moins d\'un an : gardée');
  assert.equal(await sql(`SELECT ip IS NULL FROM audit_log WHERE id = ${aging}`), 't', 'adresse plus ancienne que sa garde');
  assert.equal(await sql(`SELECT host(ip) FROM audit_log WHERE id = ${fresh}`), '198.51.100.9');
  const purge = (await journal(o.cookie, o.org, '&action=audit.purge'))[0];
  assert.equal(purge.actor.type, 'system');
  assert.equal(purge.actor.label, 'tâche audit_purge');
  assert.ok(purge.after.deleted >= 1 && purge.after.ip_cleared >= 1, JSON.stringify(purge.after));
  assert.deepEqual([purge.after.retention_days, purge.after.ip_days], [365, 7], 'les gardes appliquées');
  assert.ok(Date.parse(purge.after.at) > 0, 'l\'instant du passage');
  assert.equal(await sql("SELECT last_error IS NULL FROM job_state WHERE task = 'audit_purge'"), 't');
});

test('un rôle propre à un projet restreint, élargit ou ferme l\'accès d\'un membre', { skip }, async () => {
  const o = await owner('roles');
  const m = await member(o.org, o.email, 'member');
  const p1 = await project(o.cookie, o.org, 'Premier');
  const p2 = await project(o.cookie, o.org, 'Second');
  const set = (user, role, cookie = o.cookie, project = p1.id) =>
    call('PUT', `/api/v1/projects/${project}/members/${user}`, { cookie, body: { role } });
  const goal = (project) => call('POST', `/api/v1/projects/${project}/goals`, { cookie: m.cookie, body: { name: 'Achat', kind: 'event', value: 'achat' } });

  assert.equal((await call('GET', `/api/v1/projects/${p1.id}`, { cookie: m.cookie })).body.role, 'member');
  assert.equal((await set(m.user, 'viewer')).status, 200);
  assert.equal((await goal(p1.id)).status, 403, 'lecteur sur ce projet');
  assert.equal((await call('GET', `/api/v1/projects/${p1.id}/stats/summary?${RANGE}`, { cookie: m.cookie })).status, 200);
  assert.equal((await goal(p2.id)).status, 200, 'membre sur les autres');

  assert.equal((await set(m.user, 'none')).status, 200);
  assert.equal((await call('GET', `/api/v1/projects/${p1.id}`, { cookie: m.cookie })).status, 404);
  const listed = await call('GET', `/api/v1/orgs/${o.org}/projects`, { cookie: m.cookie });
  assert.deepEqual(listed.body.projects.map((p) => p.id), [p2.id]);
  const seen = await call('GET', `/api/v1/orgs/${o.org}/overview?${RANGE}`, { cookie: m.cookie });
  assert.deepEqual([seen.body.sites.map((s) => s.project_id), seen.body.next_cursor], [[p2.id], null]);
  const me = await call('GET', '/api/v1/me', { cookie: m.cookie });
  assert.deepEqual(me.body.projects.map((p) => [p.id, p.role]), [[p2.id, 'member']]);

  assert.equal((await set(m.user, 'admin')).status, 200);
  assert.equal((await call('GET', `/api/v1/projects/${p1.id}/tokens`, { cookie: m.cookie })).status, 200);
  assert.equal((await call('GET', `/api/v1/projects/${p2.id}/tokens`, { cookie: m.cookie })).status, 403);
  assert.equal((await set(m.user, 'viewer', m.cookie, p2.id)).status, 403, 'pas administrateur du second');
  const members = await call('GET', `/api/v1/projects/${p1.id}/members`, { cookie: m.cookie });
  assert.deepEqual(members.body.members.find((x) => x.user_id === m.user), {
    user_id: m.user, email: m.email, name: '', org_role: 'member', project_role: 'admin', role: 'admin', fixed: false,
  });

  assert.equal((await set(m.user, null)).status, 200);
  assert.equal((await call('GET', `/api/v1/projects/${p1.id}/tokens`, { cookie: m.cookie })).status, 403, 'retour au rôle de l\'organisation');
  assert.equal((await set(o.user, 'viewer')).status, 400, 'le propriétaire garde son rôle');
  assert.equal((await set(m.user, 'owner')).status, 400);
  const stranger = await owner('ailleurs');
  assert.equal((await set(stranger.user, 'viewer')).status, 404, 'hors de l\'organisation');

  const changes = await journal(o.cookie, o.org, '&action=member.update');
  assert.deepEqual(changes.map((e) => e.after.project_role).reverse(), ['viewer', 'none', 'admin', null]);
  assert.equal(changes[0].target.id, String(m.user));
});

test('un site passé sans bandeau ne montre pas au support ce que son accès ne lui ouvrait pas', { skip }, async () => {
  const o = await owner('bandeau');
  const p = await project(o.cookie, o.org, 'Avant');
  const email = unique('support');
  assert.equal((await cli(['admin', 'create', '--email', email, '--support'], { SYNALYSE_ADMIN_PASSWORD: PASSWORD })).code, 0);
  const s = await login(email);
  const query = { kind: 'trends', series: [{ filters: [{ on: 'person', key: 'email', op: 'is', values: ['ana@exemple.test'] }] }] };
  const { body: { id } } = await call('POST', `/api/v1/projects/${p.id}/insights`, { cookie: o.cookie, body: { name: 'Ana', query } });
  assert.equal((await call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie, body: { project_id: p.id, hours: 1 } })).status, 200);
  const read = async () => { const { status, body } = await call('GET', `/api/v1/projects/${p.id}/insights/${id}`, { cookie: s }); return [status, body.query, body.restricted]; };
  assert.deepEqual(await read(), [200, null, true]);
  assert.equal((await call('PATCH', `/api/v1/projects/${p.id}`, { cookie: o.cookie, body: { exempt_mode: true } })).status, 200);
  assert.deepEqual(await read(), [200, null, true], 'fermé pour tous, et d\'abord pour qui n\'y avait pas droit');
});

test('le support sans accès aux personnes ne supprime pas une cohorte', { skip }, async () => {
  const o = await owner('cohorte');
  const p = await project(o.cookie, o.org, 'Cohortes');
  const path = `/api/v1/projects/${p.id}/cohorts`;
  const { body: { id } } = await call('POST', path, { cookie: o.cookie, body: { name: 'Suivis' } });
  const email = unique('support');
  assert.equal((await cli(['admin', 'create', '--email', email, '--support'], { SYNALYSE_ADMIN_PASSWORD: PASSWORD })).code, 0);
  const s = await login(email);
  const open = (personal_data) => call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie, body: { project_id: p.id, hours: 1, write: true, personal_data } });
  assert.equal((await open(false)).status, 200);
  assert.equal((await call('DELETE', `${path}/${id}`, { cookie: s })).status, 403);
  assert.equal((await call('GET', `${path}/${id}`, { cookie: o.cookie })).status, 200, 'elle est toujours là');
  assert.equal((await open(true)).status, 200);
  assert.equal((await call('DELETE', `${path}/${id}`, { cookie: s })).status, 200);
  // Un site passé sans bandeau ferme les cohortes ; qui les gérait peut encore les retirer.
  const last = (await call('POST', path, { cookie: o.cookie, body: { name: 'Dernière' } })).body.id;
  assert.equal((await call('PATCH', `/api/v1/projects/${p.id}`, { cookie: o.cookie, body: { exempt_mode: true } })).status, 200);
  assert.equal((await call('GET', `${path}/${last}`, { cookie: o.cookie })).status, 403);
  assert.equal((await call('DELETE', `${path}/${last}`, { cookie: o.cookie })).status, 200);
});

test('le support ne voit une organisation que par un accès ouvert, borné, journalisé', { skip }, async () => {
  const o = await owner('client');
  const p = await project(o.cookie, o.org, 'Boutique');
  const email = unique('support');
  const created = await cli(['admin', 'create', '--email', email, '--support'], { SYNALYSE_ADMIN_PASSWORD: PASSWORD });
  assert.equal(created.code, 0, created.stderr);
  assert.match(created.stdout, /Compte du support créé/);
  const s = await login(email);
  const me = await call('GET', '/api/v1/me', { cookie: s });
  assert.equal(me.body.user.support_staff, true);
  // Un accès s'ouvre au support dans son ensemble : d'autres organisations ont pu en ouvrir un.
  assert.ok(!me.body.projects.some((x) => x.org_id === o.org), 'rien de cette organisation');
  assert.equal((await call('GET', `/api/v1/projects/${p.id}`, { cookie: s })).status, 404, 'aucun droit propre');

  for (const body of [{ hours: 0 }, { hours: 721 }, { project_id: 1, hours: 2 }]) {
    assert.equal((await call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie, body })).status, 400, JSON.stringify(body));
  }
  const m = await member(o.org, o.email, 'member');
  assert.equal((await call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: m.cookie, body: { hours: 2 } })).status, 403);
  const grant = await call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie, body: { project_id: p.id, hours: 2, reason: 'ticket 42' } });
  assert.equal(grant.status, 200, JSON.stringify(grant.body));
  assert.equal(grant.body.open, true);
  assert.equal(grant.body.write, false);

  const seen = await call('GET', '/api/v1/me', { cookie: s });
  assert.deepEqual(
    seen.body.projects.filter((x) => x.org_id === o.org).map((x) => [x.id, x.role, x.support.write, x.support.personal_data]),
    [[p.id, null, false, false]],
  );
  assert.equal((await call('GET', `/api/v1/projects/${p.id}`, { cookie: s })).body.role, 'support');
  assert.equal((await call('GET', `/api/v1/projects/${p.id}/stats/summary?${RANGE}`, { cookie: s })).status, 200);
  // Une page d'analyses rechargée : une seule entrée par dix minutes.
  assert.equal((await call('GET', `/api/v1/projects/${p.id}/stats/summary?${RANGE}`, { cookie: s })).status, 200);
  assert.equal((await call('GET', `/api/v1/projects/${p.id}/visitors`, { cookie: s })).status, 403, 'lecture seule, sans les personnes');
  assert.equal((await call('POST', `/api/v1/projects/${p.id}/goals`, { cookie: s, body: { name: 'x', kind: 'event', value: 'x' } })).status, 403);
  assert.equal((await call('GET', `/api/v1/projects/${p.id}/tokens`, { cookie: s })).status, 403, 'jamais les jetons');
  assert.equal((await call('GET', `/api/v1/orgs/${o.org}/audit`, { cookie: s })).status, 404, 'ni le journal');

  // Le client voit chaque action du support, refus compris.
  const entries = await journal(o.cookie, o.org, '&action=support.');
  const access = entries.find((e) => e.action === 'support.access' && e.target.id.endsWith('/stats/summary'));
  assert.ok(access, JSON.stringify(entries.map((e) => [e.action, e.target.id])));
  assert.equal(access.target.id, 'GET /api/v1/projects/{project_id}/stats/summary');
  assert.match(access.actor.label, new RegExp(`^${email.replace(/[.]/g, '\\.')} \\(accès du support n° ${grant.body.id}\\)$`));
  assert.equal(access.actor.type, 'support');
  assert.deepEqual(access.after, { permission: 'read_analytics', route: 'GET /api/v1/projects/{project_id}/stats/summary', grant: grant.body.id });
  assert.equal(entries.filter((e) => e.action === 'support.access' && e.target.id.endsWith('/stats/summary')).length, 1, 'regroupée');
  const denied = entries.find((e) => e.action === 'support.denied' && e.after.permission === 'view_people');
  assert.ok(denied);
  assert.ok(entries.find((e) => e.action === 'support.open' && e.after.reason === 'ticket 42'));

  // Personnes sur demande : le journal nomme la personne consultée, par son seul identifiant.
  const wide = await call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie, body: { personal_data: true, hours: 1 } });
  assert.equal((await call('GET', `/api/v1/projects/${p.id}/visitors`, { cookie: s })).status, 200);
  assert.equal((await call('GET', `/api/v1/projects/${p.id}/visitors?q=x`, { cookie: s })).status, 200);
  assert.equal((await call('GET', `/api/v1/projects/${p.id}/visitors/424242`, { cookie: s })).status, 404, 'personne inconnue');
  // La liste des personnes n'est jamais regroupée : une entrée par page lue.
  const pages = (await journal(o.cookie, o.org, '&action=support.access')).filter((e) => e.target.id === 'GET /api/v1/projects/{project_id}/visitors');
  assert.equal(pages.length, 2);
  assert.equal(pages[0].after.grant, wide.body.id);
  const person = (await journal(o.cookie, o.org, '&action=support.access')).find((e) => e.target.type === 'visitor');
  assert.deepEqual(person.target, { type: 'visitor', id: '424242' });
  assert.equal(person.after.route, 'GET /api/v1/projects/{project_id}/visitors/{visitor_id}');

  // Site mesuré sans bandeau : même cet accès n'ouvre plus les personnes, et le refus est au journal.
  const exempt = (value) => call('PATCH', `/api/v1/projects/${p.id}`, { cookie: o.cookie, body: { exempt_mode: value } });
  assert.equal((await exempt(true)).body.exempt_mode, true);
  const closed = await call('GET', `/api/v1/projects/${p.id}/visitors`, { cookie: s });
  assert.equal(closed.status, 403);
  assert.match(closed.body.error.message, /sans bandeau/);
  assert.equal((await call('GET', `/api/v1/projects/${p.id}/stats/summary?${RANGE}`, { cookie: s })).status, 200);
  const [refused] = await journal(o.cookie, o.org, '&action=support.denied');
  assert.deepEqual([refused.after.permission, refused.after.grant], ['view_people', wide.body.id]);
  assert.equal((await exempt(false)).body.exempt_mode, false);

  // Modifications sur demande : objectifs et entonnoirs, jamais les réglages du site.
  const write = await call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie, body: { project_id: p.id, write: true, hours: 1 } });
  assert.equal(write.status, 200);
  assert.equal((await call('POST', `/api/v1/projects/${p.id}/goals`, { cookie: s, body: { name: 'Achat', kind: 'event', value: 'achat' } })).status, 200);
  for (const body of [{ name: 'Renommé' }, { recording: { enabled: true } }, { audience_retention_days: 30 }, { domains: ['autre.test'] }]) {
    assert.equal((await call('PATCH', `/api/v1/projects/${p.id}`, { cookie: s, body })).status, 403, JSON.stringify(body));
  }
  assert.ok((await journal(o.cookie, o.org, '&action=support.denied')).some((e) => e.after.permission === 'admin_project'));

  // Fermeture.
  for (const id of [grant.body.id, wide.body.id, write.body.id]) {
    assert.equal((await call('DELETE', `/api/v1/orgs/${o.org}/support/${id}`, { cookie: o.cookie })).status, 200);
  }
  assert.equal((await call('DELETE', `/api/v1/orgs/${o.org}/support/${grant.body.id}`, { cookie: o.cookie })).status, 404, 'déjà fermé');
  assert.equal((await call('GET', `/api/v1/projects/${p.id}`, { cookie: s })).status, 404);
  // Sans accès ouvert, l'essai est inscrit quand même, au nom du compte du support.
  const noGrant = (await journal(o.cookie, o.org, '&action=support.denied')).find((e) => e.after.reason === 'no_grant');
  assert.ok(noGrant);
  assert.equal(noGrant.actor.type, 'user');
  assert.equal(noGrant.target.id, 'GET /api/v1/projects/{project_id}');
  const list = await call('GET', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie });
  assert.deepEqual(list.body.grants.map((g) => g.open), [false, false, false]);

  // Un accès échu ne vaut plus rien.
  const late = await call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie, body: { hours: 1 } });
  assert.equal((await call('GET', `/api/v1/projects/${p.id}`, { cookie: s })).status, 200);
  await sql(`UPDATE support_grants SET opened_at = now() - interval '3 hours', expires_at = now() - interval '1 minute' WHERE id = ${late.body.id}`);
  assert.equal((await call('GET', `/api/v1/projects/${p.id}`, { cookie: s })).status, 404);
  // Un compte qui n'est pas du support ne profite jamais d'un accès ouvert.
  const last = await call('POST', `/api/v1/orgs/${o.org}/support`, { cookie: o.cookie, body: { hours: 1 } });
  const outsider = await owner('dehors');
  assert.equal((await call('GET', `/api/v1/projects/${p.id}`, { cookie: outsider.cookie })).status, 404);
  assert.equal((await call('DELETE', `/api/v1/orgs/${o.org}/support/${last.body.id}`, { cookie: o.cookie })).status, 200);
});

test('l\'état du service se lit par l\'API des administrateurs et par « synalyse status »', { skip }, async () => {
  const o = await owner('etat');
  const p = await project(o.cookie, o.org);
  const stranger = await owner('voisin');
  const res = await eventually(() => call('GET', `/api/v1/orgs/${o.org}/status?retention=all`, { cookie: o.cookie }),
    (r) => r.status === 200 && r.body.servers.some((x) => !x.stale && x.roles.includes('worker')), { timeout: 20000 });
  assert.equal(res.status, 200);
  const s = res.body;
  assert.equal(s.database, true);
  assert.equal(s.schema, null);
  // L'instance porte d'autres organisations : la vue est réduite à ce qui concerne celle-ci.
  assert.equal(s.scope, 'organization');
  assert.ok(s.servers.every((x) => /^serveur \d+$/.test(x.name)), JSON.stringify(s.servers.map((x) => x.name)));
  for (const srv of s.servers) {
    assert.ok('queue' in srv.stats && 'lost' in srv.stats && 'bytes_in_flight' in srv.stats, JSON.stringify(srv.stats));
    assert.ok(!('written' in srv.stats) && !('imported' in srv.stats) && !('rejected' in srv.stats), JSON.stringify(srv.stats));
  }
  assert.deepEqual(s.tasks.map((t) => t.task), ['partitions', 'salts_purge', 'retention', 'recordings_purge', 'people_purge', 'cohorts', 'projects_purge', 'audit_purge']);
  assert.ok(s.tasks.every((t) => t.holder === null));
  assert.deepEqual(s.partitions.map((x) => x.present), [true, true]);
  assert.equal(s.retention.projects, 1, 'les seuls projets de l\'organisation');
  assert.deepEqual(s.retention.listed.map((x) => x.project_id), [p.id]);
  assert.equal(s.retention.complete, true);
  assert.equal(s.retention.late, 0, 'un projet neuf n\'est pas en retard');
  assert.equal(s.disk, null);
  assert.ok(!('database_size_bytes' in s) && !('rejected_7d' in s.ingest) && 'lost_7d' in s.ingest, JSON.stringify(s.ingest));
  // Sans ?retention=all : les projets en retard ou en erreur seulement, et les comptes.
  const flagged = await call('GET', `/api/v1/orgs/${o.org}/status`, { cookie: o.cookie });
  assert.deepEqual([flagged.body.retention.projects, flagged.body.retention.listed.length], [1, 0]);
  const m = await member(o.org, o.email, 'member');
  assert.equal((await call('GET', `/api/v1/orgs/${o.org}/status`, { cookie: m.cookie })).status, 403);
  assert.equal((await call('GET', `/api/v1/orgs/${o.org}/status`, { cookie: stranger.cookie })).status, 404);

  // L'exploitant voit l'état entier.
  const text = await cli(['status']);
  assert.ok([0, 1].includes(text.code), text.stderr);
  for (const part of ['Serveurs :', 'Ingestion, tous serveurs', 'Tâches :', 'audit_purge', 'Conservation par projet',
    'Partitions :', 'Sauvegarde :', 'Disque de ce processus (', 'Alertes :']) {
    assert.ok(text.stdout.includes(part), `${part}\n${text.stdout}`);
  }
  assert.match(text.stdout, /file \d+,\d Mo sur 16,0 Mo, admission \d+,\d Mo sur 24,0 Mo/);
  const full = JSON.parse((await cli(['status', '--json'])).stdout);
  assert.equal(full.scope, 'instance');
  assert.ok(full.database_size_bytes > 0 && full.disk.total_bytes > 0 && 'rejected_7d' in full.ingest);
  assert.ok(full.servers.some((x) => !/^serveur \d+$/.test(x.name) && 'written' in x.stats));
});

test('une organisation ne lit dans l\'état ni les erreurs ni les projets d\'une autre', { skip }, async () => {
  const a = await owner('etat-a');
  const pa = await project(a.cookie, a.org);
  const b = await owner('etat-b');
  const pb = await project(b.cookie, b.org);
  // Erreur de conservation sur le projet de A, au calendrier repoussé : le worker n'y touche pas.
  const secret = `erreur du projet ${pa.id} de A`;
  await sql(`INSERT INTO job_state (task, project_id, next_run, last_error, last_error_at)
             VALUES ('retention', ${pa.id}, now() + interval '1 day', '${secret}', now())
             ON CONFLICT (task, project_id) DO UPDATE SET next_run = EXCLUDED.next_run, last_error = EXCLUDED.last_error,
                                                          last_error_at = EXCLUDED.last_error_at`);
  try {
    const seenByB = (await call('GET', `/api/v1/orgs/${b.org}/status?retention=all`, { cookie: b.cookie })).body;
    assert.ok(!JSON.stringify(seenByB).includes(secret), 'B ne lit pas l\'erreur de A');
    assert.equal(seenByB.tasks.find((t) => t.task === 'retention').failing, 0);
    assert.deepEqual(seenByB.retention.listed.map((x) => x.project_id), [pb.id]);
    assert.ok(!seenByB.alerts.some((x) => x.code === 'task_failing' && x.message.startsWith('retention')));

    const seenByA = (await call('GET', `/api/v1/orgs/${a.org}/status`, { cookie: a.cookie })).body;
    assert.equal(seenByA.tasks.find((t) => t.task === 'retention').failing, 1);
    assert.equal(seenByA.retention.failing, 1);
    assert.deepEqual(seenByA.retention.listed.map((x) => [x.project_id, x.last_error]), [[pa.id, secret]]);
    assert.ok(seenByA.alerts.some((x) => x.code === 'task_failing' && x.message.includes(secret)));
  } finally {
    await sql(`UPDATE job_state SET last_error = NULL, next_run = now() WHERE task = 'retention' AND project_id = ${pa.id}`);
  }
});

test('les adresses de la base peuvent venir de fichiers (SYNALYSE_*_FILE)', { skip }, async () => {
  // bin/dev écrit lui-même les fichiers (SYNALYSE_DEV_SECRETS=file) ; un binaire lancé directement
  // reçoit ici ses adresses en fichiers, ses variables en clair retirées.
  const env = { SYNALYSE_DEV_SECRETS: 'file' };
  const dir = await mkdtemp(join(tmpdir(), 'synalyse-secrets-'));
  try {
    for (const key of DB_URLS.filter((k) => process.env[k])) {
      await writeFile(join(dir, key), `${process.env[key]}\n`, { mode: 0o600 });
      Object.assign(env, { [key]: undefined, [`${key}_FILE`]: join(dir, key) });
    }
    const r = await cli(['status', '--json'], env);
    assert.ok([0, 1].includes(r.code), r.stderr);
    assert.equal(JSON.parse(r.stdout).database, true);
    if (process.env.SYNALYSE_DATABASE_URL) {
      const both = await cli(['status'], { SYNALYSE_DATABASE_URL_FILE: join(dir, 'SYNALYSE_DATABASE_URL') });
      assert.notEqual(both.code, 0);
      assert.match(both.stderr, /SYNALYSE_DATABASE_URL et SYNALYSE_DATABASE_URL_FILE sont donnés tous les deux/);
      assert.doesNotMatch(both.stderr, /postgres:\/\//, 'le message ne montre jamais l\'adresse');
    }
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});

test('TLS vers PostgreSQL : disable et prefer passent en clair, require et verify-full refusent sans TLS', { skip }, async () => {
  for (const mode of ['disable', 'prefer']) {
    const r = await cli(['status', '--json'], dbParams(`sslmode=${mode}`));
    assert.equal(JSON.parse(r.stdout).database, true, `${mode} : ${r.stderr}`);
  }
  // Le serveur de dev n'a pas TLS : « require » ne se rabat jamais sur une connexion en clair.
  const required = await cli(['status', '--json'], dbParams('sslmode=require'));
  assert.notEqual(required.code, 0);
  const snapshot = JSON.parse(required.stdout);
  assert.equal(snapshot.database, false);
  assert.match(snapshot.alerts[0].message, /TLS|SSL|ssl|tls/, snapshot.alerts[0].message);
  const unverified = await cli(['status'], dbParams('sslmode=verify-full'));
  assert.notEqual(unverified.code, 0);
  assert.match(unverified.stderr, /verify-full.*SYNALYSE_DATABASE_CA_FILE/s, unverified.stderr);
  const missing = await cli(['status'], dbParams('sslmode=verify-full', { SYNALYSE_DATABASE_CA_FILE: '/nulle/part.pem' }));
  assert.match(missing.stderr, /\/nulle\/part\.pem/, missing.stderr);
  const partial = await cli(['status'], dbParams('sslmode=verify-ca'));
  assert.match(partial.stderr, /verify-ca n'est pas pris en charge/, partial.stderr);
});

test('SYNALYSE_LOG_FORMAT=json écrit une ligne JSON par événement de journal', { skip }, async () => {
  const r = await cli(['serve'], { SYNALYSE_LOG_FORMAT: 'json', SYNALYSE_LISTEN: '192.0.2.1:9', SYNALYSE_ROLES: 'web' });
  assert.notEqual(r.code, 0, 'adresse d\'écoute impossible : le serveur s\'arrête');
  const lines = r.stdout.split('\n').filter(Boolean).map((l) => JSON.parse(l));
  const start = lines.find((l) => l.message === 'démarrage du serveur');
  assert.ok(start, r.stdout);
  assert.equal(start.level, 'INFO');
  assert.equal(start.roles, 'web');
  const bad = await cli(['status'], { SYNALYSE_LOG_FORMAT: 'xml' });
  assert.equal(bad.code, 2);
  assert.match(bad.stderr, /SYNALYSE_LOG_FORMAT invalide/);
});
