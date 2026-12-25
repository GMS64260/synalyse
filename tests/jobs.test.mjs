// Tâches de fond (job_state, `synalyse jobs run`), partitions tenues par la tâche et non par le
// rédacteur, import historique rejouable, conservation, sel non journalisé.
// Ces tests parlent à PostgreSQL et lancent le binaire : SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI
// (bin/dev test les fournit). Le serveur de dev porte aussi le rôle worker : ses passages
// peuvent croiser ceux des tests, qui en tiennent compte.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { BASE, BROWSER, call, dayIn, eventually, login, newProject } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI;
const skip = !PSQL || !CLI ? 'SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI requis' : false;
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
const DAY = 86_400_000;

/** Lance une commande ; `onStderr` reçoit l'erreur standard au fil de l'eau. */
function run(command, args, { env = process.env, input, onStderr } = {}) {
  const child = spawn(command, args, { env, stdio: ['pipe', 'pipe', 'pipe'] });
  let stdout = '', stderr = '';
  child.stdout.on('data', (d) => { stdout += d; });
  child.stderr.on('data', (d) => { stderr += d; onStderr?.(stderr); });
  child.stdin.on('error', () => {}); // un programme peut finir sans lire son entrée
  child.stdin.end(input ?? '');
  return new Promise((resolve) => child.on('close', (code) => resolve({ code, stdout, stderr })));
}

async function sql(text) {
  const r = await run(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-qAt', '-f', '-'], { input: text });
  assert.equal(r.code, 0, `${text}\n${r.stderr}`);
  return r.stdout.trim();
}

/** Commande du binaire contre la base des tests. */
function cli(args, { env = {}, input, onStderr } = {}) {
  const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX ? [process.env.SYNALYSE_TEST_CLI_PREFIX] : [];
  return run(CLI, [...prefix, ...args], { env: { ...process.env, ...env }, input, onStderr });
}

/** Lance une commande avec une pause d'essai ; se résout quand la pause commence, ou quand elle finit sans pause. */
function paused(args, ms = 4000) {
  let started;
  const ready = new Promise((resolve) => { started = resolve; });
  const done = cli(args, { env: { SYNALYSE_TEST_JOB_PAUSE_MS: String(ms) }, onStderr: (err) => { if (err.includes("pause d'essai")) started(true); } });
  done.then(() => started(false));
  return { ready, done };
}

/** Connexion propriétaire remplacée par celle de l'application (bin/dev et CI). */
const WITHOUT_OWNER = {
  SYNALYSE_DEV_OWNER: 'app',
  ...(process.env.SYNALYSE_DATABASE_URL ? { SYNALYSE_DATABASE_OWNER_URL: process.env.SYNALYSE_DATABASE_URL } : {}),
};

const partition = (table, year, month) => `${table}_y${year}m${String(month).padStart(2, '0')}`;
const monthStart = (year, month) => `${year}-${String(month).padStart(2, '0')}-01`;

/** Tables de partition d'un mois présentes et rattachées. */
async function attached(year, month) {
  const names = ['events', 'sessions'].map((t) => `'${partition(t, year, month)}'`).join(', ');
  return Number(await sql(`SELECT count(*) FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
    WHERE c.relname IN (${names}) AND NOT i.inhdetachpending`));
}

async function present(year, month) {
  const names = ['events', 'sessions'].map((t) => `'${partition(t, year, month)}'`).join(', ');
  return Number(await sql(`SELECT count(*) FROM pg_class WHERE relname IN (${names})`));
}

/** Mois ancien sans partition, tiré au hasard : les essais rejoués ne se gênent pas. */
async function absentMonth() {
  for (;;) {
    const year = 2001 + Math.floor(Math.random() * 19), month = 1 + Math.floor(Math.random() * 12);
    if (await present(year, month) === 0) return { year, month };
  }
}

const pause = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Verrou consultatif d'un mois (src/store/pg/partitions.rs) : classe et clé. */
const MONTH_LOCK = 0x5359_4E50;
const monthKey = ({ year, month }) => year * 12 + month - 1;

/** Passage forcé de la tâche « partitions », à l'heure réelle ou à `now` (futur permis), répété
 *  tant que le serveur de rôle worker tient le bail. */
async function partitionsPass(now) {
  const args = now ? ['--now', now, '--allow-future'] : ['--now'];
  for (let attempt = 0; attempt < 20; attempt++) {
    const r = await cli(['jobs', 'run', ...args, 'partitions']);
    if (!/bail tenu/.test(r.stdout)) return r;
    await pause(1000);
  }
  assert.fail('bail des partitions toujours tenu');
}

/** Passage forcé réussi de la tâche « partitions ». */
async function forcePartitions(now) {
  const r = await partitionsPass(now);
  assert.equal(r.code, 0, r.stdout + r.stderr);
  assert.match(r.stdout, /partitions : passage fait/);
  return r;
}

/** Session psql qui exécute `lock` dans une transaction et la garde ouverte ; `ready` se résout
 *  quand le verrou est pris. `release()` l'interrompt (la transaction est annulée). */
function hold(lock) {
  const name = `synalyse essai ${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
  let started;
  const ready = new Promise((resolve) => { started = resolve; });
  const done = run(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-qAt', '-f', '-'], {
    input: `SET application_name = '${name}';\nBEGIN;\n${lock}\n\\warn verrou-pris\nSELECT pg_sleep(120);\nCOMMIT;\n`,
    onStderr: (err) => { if (err.includes('verrou-pris')) started(true); },
  });
  done.then(() => started(false));
  const release = async () => {
    await sql(`SELECT pg_cancel_backend(pid) FROM pg_stat_activity WHERE application_name = '${name}'`);
    await done;
  };
  return { ready, done, release };
}

/** Tables d'un mois dont le détachement attend sa fin. */
async function detachPending(year, month) {
  const names = ['events', 'sessions'].map((t) => `'${partition(t, year, month)}'`).join(', ');
  return Number(await sql(`SELECT count(*) FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
    WHERE c.relname IN (${names}) AND i.inhdetachpending`));
}

/** Demande un mois comme le ferait un import ; `at` : instant de la demande (SQL). */
const requestMonth = ({ year, month }, at = 'now()') => sql(`INSERT INTO partition_requests (month, requested_at)
  VALUES ('${monthStart(year, month)}', ${at}) ON CONFLICT (month) DO UPDATE SET requested_at = EXCLUDED.requested_at`);
const forgetMonth = ({ year, month }) => sql(`DELETE FROM partition_requests WHERE month = '${monthStart(year, month)}'`);

/** Crée les mois demandés. */
async function createRequested(year, month) {
  await forcePartitions();
  return eventually(() => attached(year, month), (n) => n === 2, { timeout: 30_000 });
}

/** Le serveur de rôle worker ne prend pas le bail des partitions pendant `body`. */
async function holdingPartitions(body) {
  let taken = false;
  for (let attempt = 0; attempt < 40 && !taken; attempt++) {
    taken = await sql(`UPDATE job_state SET holder = 'essai : bail tenu', lease_until = now() + interval '2 minutes',
                              generation = generation + 1
                        WHERE task = 'partitions' AND project_id = 0 AND (lease_until IS NULL OR lease_until < now())
                       RETURNING 1`) === '1';
    if (!taken) await pause(500);
  }
  assert.ok(taken, 'bail des partitions pris par l\'essai');
  try {
    return await body();
  } finally {
    await sql("UPDATE job_state SET holder = NULL, lease_until = NULL WHERE task = 'partitions' AND holder = 'essai : bail tenu'");
  }
}

/** Le serveur de rôle worker ne passe pas sur ce projet : seuls les passages forcés du test le font. */
const quiet = (project) => sql(`INSERT INTO job_state (task, project_id, next_run) VALUES ('retention', ${project}, now() + interval '1 hour')
  ON CONFLICT (task, project_id) DO UPDATE SET next_run = EXCLUDED.next_run`);

test('le sel vit dans une table non journalisée et part deux heures après la fin de son jour', { skip }, async () => {
  assert.equal(await sql("SELECT relpersistence FROM pg_class WHERE oid = 'visitor_salts'::regclass"), 'u', 'UNLOGGED');
  // Le passage du serveur, programmé à 2 h UTC, ne doit pas croiser l'essai.
  const next = await sql("SELECT next_run FROM job_state WHERE task = 'salts_purge'");
  await sql("UPDATE job_state SET next_run = greatest(next_run, now() + interval '5 minutes') WHERE task = 'salts_purge'");
  try {
    const notDue = await cli(['jobs', 'run', 'salts_purge']);
    assert.equal(notDue.code, 0, notDue.stderr);
    assert.match(notDue.stdout, /salts_purge : pas encore due/);
    // Un serveur efface aussi les sels expirés au premier événement de son jour (cache vide,
    // après un redémarrage) : s'il croise l'essai, les deux sels de 2001 partent ensemble et
    // l'essai recommence.
    const days = () => sql("SELECT coalesce(string_agg(day::text, ',' ORDER BY day), '') FROM visitor_salts WHERE day < '2002-01-01'");
    // Une ligne supprimée reste lisible dans le fichier de la table : il doit changer avec l'effacement.
    const file = () => sql("SELECT pg_relation_filenode('visitor_salts')");
    const current = () => sql("SELECT coalesce(string_agg(day || encode(salt, 'hex'), ',' ORDER BY day), '') FROM visitor_salts WHERE day >= '2002-01-01'");
    let done = false;
    for (let attempt = 0; attempt < 5 && !done; attempt++) {
      await sql(`INSERT INTO visitor_salts (day, salt) VALUES ('2001-01-01', decode(repeat('ab', 32), 'hex')),
        ('2001-01-02', decode(repeat('cd', 32), 'hex')) ON CONFLICT (day) DO NOTHING`);
      const kept = await cli(['jobs', 'run', '--now', '2001-01-02T01:59:00Z', 'salts_purge']);
      assert.equal(kept.code, 0, kept.stderr);
      assert.doesNotMatch(kept.stdout, /sel\(s\) effacé/, 'la veille sert jusqu\'à 2 h');
      const before = await days();
      if (before === '') continue;
      assert.equal(before, '2001-01-01,2001-01-02', 'la veille sert jusqu\'à 2 h');
      const [old, salts] = [await file(), await current()];
      const purged = await cli(['jobs', 'run', '--now', '2001-01-02T02:00:01Z', 'salts_purge']);
      assert.equal(purged.code, 0, purged.stderr);
      const after = await days();
      if (after === '') continue;
      assert.match(purged.stdout, /salts_purge : 1 sel\(s\) effacé\(s\)/);
      assert.equal(after, '2001-01-02');
      assert.notEqual(await file(), old, 'l\'ancien sel ne reste pas dans le fichier de la table');
      assert.equal(await current(), salts, 'les sels encore utiles sont remis');
      done = true;
    }
    assert.ok(done, 'essai sans effacement concurrent en cinq tentatives');
    // Heure injectée : le calendrier ne bouge pas.
    assert.equal(await sql("SELECT next_run > now() + interval '4 minutes' FROM job_state WHERE task = 'salts_purge'"), 't');
  } finally {
    await sql("DELETE FROM visitor_salts WHERE day < '2002-01-01'");
    await sql(`UPDATE job_state SET next_run = '${next}' WHERE task = 'salts_purge'`);
  }
});

test('job_state : une ligne par tâche et par projet ; arguments de jobs run', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  const listed = await cli(['jobs', 'run', '--project', String(project.id), 'retention', 'recordings_purge']);
  assert.equal(listed.code, 0, listed.stderr);
  assert.equal(await sql(`SELECT count(*) FROM job_state WHERE task = 'retention' AND project_id = ${project.id}`), '1');
  assert.equal(await sql("SELECT string_agg(task, ',' ORDER BY task) FROM job_state WHERE project_id = 0"), 'audit_purge,cohorts,partitions,people_purge,projects_purge,recordings_purge,salts_purge');
  assert.equal(await sql("SELECT count(*) FROM job_state j WHERE task = 'retention' AND NOT EXISTS (SELECT 1 FROM projects p WHERE p.id = j.project_id)"), '0');
  const forced = await cli(['jobs', 'run', '--now', '--project', String(project.id), 'retention']);
  assert.equal(forced.code, 0, forced.stderr);
  // Sauf si le serveur tenait la ligne à cet instant.
  assert.match(forced.stdout, /retention : 1 projet\(s\) traité\(s\), 0 journée\(s\) archivée\(s\)|occupée/);
  assert.equal(await sql(`SELECT last_ok IS NOT NULL AND last_error IS NULL AND next_run > now() + interval '50 minutes'
    FROM job_state WHERE task = 'retention' AND project_id = ${project.id}`), 't', 'passage enregistré, prochain dans une heure');
  for (const bad of [['jobs', 'run', 'cuisine'], ['jobs', 'run', '--project', 'x'], ['jobs', 'run', '--project']]) {
    assert.equal((await cli(bad)).code, 2, bad.join(' '));
  }
  assert.equal((await cli(['jobs', 'run', '--now', '--project', '999999999', 'retention'])).stdout.trim(), 'retention : projet 999999999 inconnu');
  // Un instant futur avance les suppressions : il faut --allow-future, et jamais pour le sel ni
  // les enregistrements ; retention vise alors un seul projet.
  const future = new Date(Date.now() + 30 * DAY).toISOString();
  const refused = await cli(['jobs', 'run', '--now', future]);
  assert.notEqual(refused.code, 0);
  assert.match(refused.stderr, /dans le futur.*--allow-future/s);
  const salts = await cli(['jobs', 'run', '--now', future, '--allow-future', 'salts_purge']);
  assert.notEqual(salts.code, 0);
  assert.match(salts.stderr, /refusé pour salts_purge/);
  const everyone = await cli(['jobs', 'run', '--now', future, '--allow-future', 'retention']);
  assert.notEqual(everyone.code, 0);
  assert.match(everyone.stderr, /retention demande alors --project/);
});

test('serve sans rôle worker se passe de la connexion propriétaire ; le rôle worker l\'exige', { skip }, async () => {
  const front = await cli(['serve'], { env: { ...WITHOUT_OWNER, SYNALYSE_ROLES: 'web,ingest,query', SYNALYSE_LISTEN: '192.0.2.1:9' } });
  assert.notEqual(front.code, 0);
  assert.match(front.stderr, /écoute sur 192\.0\.2\.1:9/, `seule l'écoute échoue : ${front.stderr}`);
  const worker = await cli(['serve'], { env: { ...WITHOUT_OWNER, SYNALYSE_ROLES: 'worker', SYNALYSE_LISTEN: '192.0.2.1:9' } });
  assert.notEqual(worker.code, 0);
  assert.match(worker.stderr, /ne peut pas créer les partitions.*SYNALYSE_DATABASE_OWNER_URL.*SYNALYSE_ROLES/s, worker.stderr);
  const jobs = await cli(['jobs', 'run', '--now', 'partitions'], { env: WITHOUT_OWNER });
  assert.notEqual(jobs.code, 0);
  // Seule la tâche partitions est écartée : la connexion propriétaire reste pour audit_purge.
  assert.match(jobs.stderr, /partitions écartée : .*SYNALYSE_DATABASE_OWNER_URL/s, jobs.stderr);
  const unknown = await cli(['serve'], { env: { SYNALYSE_ROLES: 'web,cuisine' } });
  assert.notEqual(unknown.code, 0);
  assert.match(unknown.stderr, /rôle inconnu « cuisine »/);
});

test('deux exécuteurs ne lancent jamais la même tâche en même temps', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const root = `/api/v1/projects/${project.id}`;
  await quiet(project.id);
  // Une visite d'hier, expirée seulement pour l'heure injectée : le serveur, à l'heure réelle, n'y touche pas.
  const ts = Date.parse(`${dayIn('UTC', new Date(Date.now() - DAY))}T12:00:00Z`);
  const imported = await call('POST', `${root}/import`, { cookie, body: { events: [
    { ts, visitor: 'concurrent', ua: BROWSER, u: 'https://demo.test/a' },
    { ts: ts + 30_000, visitor: 'concurrent', ua: BROWSER, u: 'https://demo.test/b' },
  ] } });
  assert.equal(imported.body.accepted, 2);
  assert.equal((await call('PATCH', root, { cookie, body: { audience_retention_days: 2 } })).status, 200);
  const later = ['--now', '2030-01-01T12:00:00Z', '--allow-future', '--project', String(project.id), 'retention'];

  // Étapes courtes : la ligne du projet est prise par FOR UPDATE SKIP LOCKED.
  let first, second;
  for (let attempt = 0; attempt < 3; attempt++) {
    const a = paused(['jobs', 'run', ...later]);
    if (await a.ready) {
      second = await cli(['jobs', 'run', ...later]);
      first = await a.done;
      break;
    }
    await a.done; // le serveur tenait la ligne à cet instant : nouvel essai
  }
  assert.ok(first, 'la pause d\'essai a eu lieu');
  assert.equal(second.code, 0, second.stderr);
  assert.match(second.stdout, new RegExp(`retention \\(projet ${project.id}\\) : occupée par un autre exécuteur`));
  assert.equal(first.code, 0, first.stderr);
  assert.match(first.stdout, /1 journée\(s\) archivée\(s\)/);
  assert.equal(await sql(`SELECT count(*) || ' ' || sum(sessions) FROM audience_archive_days WHERE project_id = ${project.id}`), '1 1');
  // Une suppression avancée par l'exploitant est écrite au journal de l'organisation du projet.
  const audit = await call('GET', `/api/v1/orgs/${project.org_id}/audit?action=jobs.retention&project=${project.id}`, { cookie });
  assert.equal(audit.status, 200);
  const entry = audit.body.entries.find((e) => e.after.archived_days === 1);
  assert.ok(entry, JSON.stringify(audit.body.entries));
  assert.deepEqual([entry.actor.type, entry.actor.label, entry.target.id], ['system', 'commande synalyse jobs run', String(project.id)]);
  assert.equal(Date.parse(entry.after.instant), Date.parse('2030-01-01T12:00:00Z'));

  // Tâche sous bail : le second exécuteur voit le bail et s'abstient.
  let lease, other;
  for (let attempt = 0; attempt < 3; attempt++) {
    const a = paused(['jobs', 'run', '--now', 'partitions']);
    if (await a.ready) {
      other = await cli(['jobs', 'run', '--now', 'partitions']);
      lease = await a.done;
      break;
    }
    await a.done;
  }
  assert.ok(lease, 'la pause d\'essai a eu lieu');
  assert.match(other.stdout, /partitions : bail tenu par « synalyse jobs run \d+/);
  assert.equal(lease.code, 0, lease.stderr);
  assert.match(lease.stdout, /partitions : passage fait/);

  // Bail repris par un autre (génération suivante) : l'exécuteur coupé s'arrête et n'enregistre rien.
  let cut;
  for (let attempt = 0; attempt < 3 && !cut; attempt++) {
    const a = paused(['jobs', 'run', '--now', 'partitions']);
    if (await a.ready) {
      await sql(`UPDATE job_state SET generation = generation + 1, holder = 'essai : reprise', lease_until = now() + interval '1 minute'
                  WHERE task = 'partitions'`);
      cut = await a.done;
    } else {
      await a.done;
    }
  }
  try {
    assert.ok(cut, 'la pause d\'essai a eu lieu');
    assert.notEqual(cut.code, 0);
    assert.match(cut.stderr, /bail perdu/);
    assert.equal(await sql("SELECT holder FROM job_state WHERE task = 'partitions'"), 'essai : reprise', 'rien enregistré par l\'exécuteur coupé');
  } finally {
    await sql("UPDATE job_state SET holder = NULL, lease_until = NULL WHERE task = 'partitions' AND holder = 'essai : reprise'");
  }
});

test('le rédacteur ne crée aucune partition : un import vers un mois absent reçoit 503, la tâche crée le mois', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const root = `/api/v1/projects/${project.id}`;
  const { year, month } = await absentMonth();
  const ts = Date.UTC(year, month - 1, 15, 10);
  const events = [
    { ts, visitor: 'historique', ua: BROWSER, u: 'https://demo.test/ancien', ti: 'Ancien' },
    { ts: ts + 60_000, visitor: 'historique', ua: BROWSER, u: 'https://demo.test/ancien', t: 'event', n: 'Lecture' },
  ];
  const partitions = "SELECT count(*) FROM pg_inherits WHERE inhparent IN ('events'::regclass, 'sessions'::regclass)";
  await holdingPartitions(async () => {
    const before = await sql(partitions);
    const refused = await call('POST', `${root}/import`, { cookie, body: { events } });
    assert.equal(refused.status, 503);
    assert.equal(refused.headers.get('retry-after'), '15');
    assert.equal(refused.body.error.code, 'unavailable');
    assert.match(refused.body.error.message, new RegExp(`${year}-${String(month).padStart(2, '0')}`));
    assert.equal(await present(year, month), 0, 'aucune table créée par le rédacteur');
    assert.equal(await sql(partitions), before);
    assert.equal(await sql(`SELECT count(*) FROM partition_requests WHERE month = '${monthStart(year, month)}'`), '1', 'mois demandé');
    assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${project.id}`), '0');
  });

  assert.equal(await createRequested(year, month), 2, 'la tâche crée le mois demandé');
  await quiet(project.id);
  // Rattachement : la partition reçoit les index de la table mère, sans contrainte de bornes résiduelle.
  const indexes = (table) => sql(`SELECT count(*) FROM pg_indexes WHERE tablename = '${table}'`);
  assert.equal(await indexes(partition('events', year, month)), await indexes('events'));
  assert.equal(await indexes(partition('sessions', year, month)), await indexes('sessions'));
  // Paramètres posés à la création : place libre des visites, seuils de l'ANALYZE automatique (0014).
  const options = (table) => sql(`SELECT array_to_string(reloptions, ',') FROM pg_class WHERE relname = '${partition(table, year, month)}'`);
  const analyze = 'autovacuum_analyze_threshold=1000,autovacuum_analyze_scale_factor=0.002';
  assert.equal(await options('sessions'), `fillfactor=80,${analyze}`);
  assert.equal(await options('events'), analyze);
  assert.equal(await sql(`SELECT count(*) FROM pg_constraint WHERE conname LIKE '%y${year}m%\\_bornes'`), '0');

  const accepted = await call('POST', `${root}/import`, { cookie, body: { events } });
  assert.deepEqual(accepted.body, { accepted: 2, rejected: 0, duplicates: 0 });
  const replay = await call('POST', `${root}/import`, { cookie, body: { events: [...events, { ...events[0], ts: ts + 120_000 }] } });
  assert.deepEqual(replay.body, { accepted: 1, rejected: 0, duplicates: 2 }, 'import rejoué : doublons comptés, pas réécrits');
  const own = await call('POST', `${root}/import`, { cookie, body: { events: [
    { ...events[0], ts: ts + 180_000, uuid: '0190a6e2-7c1f-7000-8000-000000000001' },
    { ...events[0], ts: ts + 180_000, uuid: '0190a6e2-7c1f-7000-8000-000000000001' },
    { ...events[0], ts: ts + 240_000, uuid: 'pas-un-uuid' },
  ] } });
  assert.deepEqual(own.body, { accepted: 1, rejected: 1, duplicates: 1 }, 'uuid fourni : gardé, et doublon dans le même lot');
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${project.id} AND uuid = '0190a6e2-7c1f-7000-8000-000000000001'`), '1');

  // Au-delà de la conservation, le détail est archivé puis purgé ; la journée reste scellée.
  const archived = await cli(['jobs', 'run', '--now', '--project', String(project.id), 'retention']);
  assert.equal(archived.code, 0, archived.stderr);
  assert.equal(await sql(`SELECT count(*) FROM audience_archive_days WHERE project_id = ${project.id}`), '1');
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${project.id}`), '0');
  const sealed = await call('POST', `${root}/import`, { cookie, body: { events } });
  assert.deepEqual(sealed.body, { accepted: 0, rejected: 2, duplicates: 0 });

  // Une demande vieille de plus d'un jour est oubliée : le mois vide, hors de la fenêtre, part.
  await requestMonth({ year, month }, "now() - interval '25 hours'");
  const dropped = await forcePartitions();
  assert.match(dropped.stdout, new RegExp(`partitions : mois ${year}-${String(month).padStart(2, '0')} supprimé`));
  assert.equal(await present(year, month), 0, 'mois supprimé');
  assert.equal(await sql(`SELECT count(*) FROM partition_requests WHERE month = '${monthStart(year, month)}'`), '0');
});

test('une visite datée de deux ans s\'importe, par l\'API comme par l\'export Matomo', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const root = `/api/v1/projects/${project.id}`;
  const day = dayIn('UTC', new Date(Date.now() - 730 * DAY));
  const ts = Date.parse(`${day}T09:00:00Z`);
  const [year, month] = day.split('-').map(Number);
  const events = [{ ts, visitor: 'deux-ans', ua: BROWSER, u: 'https://demo.test/archives', ti: 'Archives' }];
  // Un client rejoue l'appel après le délai annoncé ; ici, la tâche est lancée sans attendre.
  let res = await call('POST', `${root}/import`, { cookie, body: { events } });
  if (res.status === 503) {
    assert.equal(await createRequested(year, month), 2);
    res = await call('POST', `${root}/import`, { cookie, body: { events } });
  }
  assert.equal(res.status, 200, JSON.stringify(res.body));
  assert.equal(res.body.accepted, 1);
  const summary = (from, to) => call('GET', `${root}/stats/summary?from=${from}&to=${to}`, { cookie }).then((r) => r.body);
  assert.equal((await summary(day, day)).sessions, 1, 'détail ou archive, la visite compte');

  // Export Matomo : la commande attend la partition demandée, puis importe ; rejouée, elle reconnaît la visite.
  const site = project.id + 300_000;
  assert.equal((await call('PATCH', root, { cookie, body: { matomo_site_id: site } })).status, 200);
  const other = dayIn('UTC', new Date(Date.now() - 731 * DAY));
  const at = (time) => `${other}T${time}Z`;
  const visit = (id, visitor) => JSON.stringify({
    site, id, visitor, first: at('10:00:00'), last: at('10:01:00'), entry: 'https://demo.test/matomo', expected: 2, country: 'fr',
    hits: [
      { time: at('10:00:00'), url: 'https://demo.test/matomo', action_name: 'Matomo' },
      { time: at('10:01:00'), url: 'https://demo.test/matomo/suite', action_name: 'Suite' },
    ],
  }) + '\n';
  const [otherYear, otherMonth] = other.split('-').map(Number);
  let asked = false;
  const importing = cli(['matomo', 'import', String(project.id)], { input: visit(1, 'v1'), onStderr: (err) => {
    if (!asked && err.includes('en attente de la tâche')) {
      asked = true;
      createRequested(otherYear, otherMonth).catch(() => {});
    }
  } });
  const done = await importing;
  assert.equal(done.code, 0, done.stderr);
  assert.match(done.stdout, /Visites importées : 1, déjà présentes : 0, ignorées : 0/);
  assert.match(done.stdout, /Pages vues : 2, actions importées : 2/);
  assert.equal(await sql(`SELECT country FROM sessions WHERE project_id = ${project.id} AND entry_path = '/matomo'`), 'FR', 'écrit comme celui d\'une visite mesurée ici');
  const again = await cli(['matomo', 'import', String(project.id)], { input: visit(1, 'v1') });
  assert.match(again.stdout, /Visites importées : 0, déjà présentes : 1, ignorées : 0/);
  assert.equal(await sql(`SELECT count(*) FROM matomo_imported_visits WHERE project_id = ${project.id}`), '1');
  // Archivée par la conservation, la journée est scellée : une autre visite de ce jour est ignorée.
  await cli(['jobs', 'run', '--now', '--project', String(project.id), 'retention']);
  assert.equal(await sql(`SELECT count(*) FROM audience_archive_days WHERE project_id = ${project.id} AND day IN ('${day}', '${other}')`), '2');
  const late = await cli(['matomo', 'import', String(project.id)], { input: visit(2, 'v2') });
  assert.equal(late.code, 0, late.stderr);
  assert.match(late.stdout, /Visites importées : 0, déjà présentes : 0, ignorées : 1/);
  assert.equal((await summary(other, day)).sessions, 2);
});

test('la conservation purge aussi les événements sans visite, projet par projet', { skip }, async () => {
  const cookie = await login();
  const short = await newProject(cookie, { timezone: 'UTC' });
  const long = await newProject(cookie, { timezone: 'UTC' });
  const fiveDays = Date.parse(`${dayIn('UTC', new Date(Date.now() - 5 * DAY))}T08:00:00Z`);
  const sixDays = fiveDays - DAY;
  // Une visite et une personne il y a cinq jours, pour le projet court.
  const imported = await call('POST', `/api/v1/projects/${short.id}/import`, { cookie, body: { events: [
    { ts: fiveDays, visitor: 'v', user: 'ancien-client', ua: BROWSER, u: 'https://demo.test/visite' },
  ] } });
  assert.equal(imported.body.accepted, 1);
  // Événements hors visite (ceux d'un serveur, à partir de 5b) : écrits ici directement.
  const serverEvent = (project, ms) => `(${project}, to_timestamp(${ms / 1000}), gen_random_uuid(), 'facture', 7, NULL, 'demo.test', '/x')`;
  await sql(`INSERT INTO events (project_id, ts, uuid, name, actor_id, session_id, host, path) VALUES
    ${serverEvent(short.id, fiveDays + 3_600_000)}, ${serverEvent(short.id, sixDays)},
    ${serverEvent(long.id, fiveDays)}, ${serverEvent(long.id, sixDays)}`);
  const count = (project) => sql(`SELECT count(*) FROM events WHERE project_id = ${project} AND session_id IS NULL`);
  assert.equal(await count(short.id), '2');
  // Réglées une fois tout écrit : un autre essai peut passer la conservation de tous les projets à tout moment.
  for (const [project, days] of [[short, 2], [long, 30]]) assert.equal((await call('PATCH', `/api/v1/projects/${project.id}`, { cookie, body: { audience_retention_days: days } })).status, 200);

  const run = await cli(['jobs', 'run', '--now', '--project', String(short.id), 'retention']);
  assert.equal(run.code, 0, run.stderr);
  assert.equal(await count(short.id), '0', 'événements sans visite purgés avec leur journée');
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${short.id}`), '0');
  // Seule la journée qui avait des visites est archivée (et scellée).
  assert.equal(await sql(`SELECT string_agg(day::text, ',') FROM audience_archive_days WHERE project_id = ${short.id}`), dayIn('UTC', new Date(fiveDays)));
  assert.equal(await sql(`SELECT count(*) FROM persons WHERE project_id = ${short.id}`), '0', 'personne inactive purgée');
  // L'autre projet garde trente jours : ses événements restent, quel que soit l'exécuteur passé.
  await cli(['jobs', 'run', '--now', '--project', String(long.id), 'retention']);
  assert.equal(await count(long.id), '2');
  assert.equal(await sql(`SELECT count(*) FROM audience_archive_days WHERE project_id = ${long.id}`), '0');
});

const rid = () => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, '0')).join('');

/** Un enregistrement reçu comme d'un navigateur (avec consentement) : le serveur écrit son fichier. */
function record(key, id, start) {
  const events = [
    { type: 4, timestamp: start, data: { href: 'https://demo.test/tarifs', width: 1280, height: 720 } },
    { type: 2, timestamp: start + 10, data: { node: { type: 0, id: 1, childNodes: [] }, initialOffset: { left: 0, top: 0 } } },
  ];
  return fetch(`${BASE}/r?k=${encodeURIComponent(key)}&rid=${id}`, {
    method: 'POST',
    headers: { 'content-type': 'text/plain', 'user-agent': BROWSER },
    body: JSON.stringify({ d: 'visiteur-consentant-purge', e: events }),
  });
}

test('les enregistrements expirés partent avec leurs fichiers ; sans le dossier des serveurs, rien n\'est supprimé', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  assert.equal((await call('PATCH', `/api/v1/projects/${project.id}`, { cookie, body: { recording: { enabled: true } } })).status, 200);
  const received = rid();
  assert.equal((await record(project.public_key, received, Date.now() - 60_000)).status, 204);
  // Le serveur de rôle worker ne passe pas pendant l'essai.
  const next = await sql("SELECT next_run FROM job_state WHERE task = 'recordings_purge'");
  await sql("UPDATE job_state SET next_run = greatest(next_run, now() + interval '10 minutes') WHERE task = 'recordings_purge'");
  try {
    await sql(`UPDATE recordings SET started_at = now() - interval '41 days', last_at = now() - interval '40 days'
                WHERE project_id = ${project.id} AND id = '${received}'`);
    const row = (id, days) => `(${project.id}, '${id}', 1, now() - interval '${days + 1} days', now() - interval '${days} days')`;
    await sql(`INSERT INTO recordings (project_id, id, actor_id, started_at, last_at) VALUES
      ${row('00000000-0000-4000-8000-0000000000aa', 40)}, ${row('00000000-0000-4000-8000-0000000000bb', 2)}`);
    const rows = () => sql(`SELECT string_agg(id, ',' ORDER BY id) FROM recordings WHERE project_id = ${project.id}`);
    const all = await rows();

    // Sans le dossier où les serveurs écrivent, supprimer les lignes laisserait les fichiers pour toujours.
    const elsewhere = await cli(['jobs', 'run', '--now', 'recordings_purge'], { env: { SYNALYSE_DATA_DIR: '/nulle-part' } });
    assert.notEqual(elsewhere.code, 0);
    assert.match(elsewhere.stderr, /dossier des enregistrements introuvable.*rien n'est supprimé/s);
    assert.equal(await rows(), all, 'aucune ligne supprimée');

    let purged;
    for (let attempt = 0; attempt < 10; attempt++) {
      purged = await cli(['jobs', 'run', '--now', 'recordings_purge']);
      assert.equal(purged.code, 0, purged.stderr);
      if (!/occupée/.test(purged.stdout)) break;
      await pause(1000);
    }
    assert.equal(await rows(), '00000000-0000-4000-8000-0000000000bb', 'conservation par défaut : 30 jours');
    // Au moins un fichier trouvé et effacé : celui de l'enregistrement reçu. La ligne insérée sans
    // fichier est comptée à part.
    const deleted = Number(purged.stdout.match(/recordings_purge : (\d+) enregistrement\(s\) supprimé\(s\)/)?.[1] ?? 0);
    const missing = Number(purged.stdout.match(/(\d+) fichier\(s\) d'enregistrement introuvable/)?.[1] ?? 0);
    assert.ok(deleted >= 2 && missing >= 1 && missing < deleted, purged.stdout);
  } finally {
    await sql(`UPDATE job_state SET next_run = '${next}' WHERE task = 'recordings_purge'`);
  }
});

test('un fichier d\'enregistrement sans ligne (restauration, écriture en base manquée) est effacé par la purge', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  const root = `/api/v1/projects/${project.id}`;
  assert.equal((await call('PATCH', root, { cookie, body: { recording: { enabled: true } } })).status, 200);
  const orphan = rid(), kept = rid();
  assert.equal((await record(project.public_key, orphan, Date.now() - 60_000)).status, 204);
  assert.equal((await record(project.public_key, kept, Date.now() - 60_000)).status, 204);
  const saved = await sql(`SELECT actor_id FROM recordings WHERE project_id = ${project.id} AND id = '${orphan}'`);
  const purge = async (env = { SYNALYSE_TEST_ORPHAN_AGE_S: '2' }) => {
    let out;
    for (let attempt = 0; attempt < 10; attempt++) {
      out = await cli(['jobs', 'run', '--now', 'recordings_purge'], { env });
      assert.equal(out.code, 0, out.stderr);
      if (!/occupée/.test(out.stdout)) break;
      await pause(1000);
    }
    return out.stdout;
  };
  const restore = () => sql(`INSERT INTO recordings (project_id, id, actor_id, started_at, last_at)
                              VALUES (${project.id}, '${orphan}', ${saved}, now(), now())`);
  const drop = () => sql(`DELETE FROM recordings WHERE project_id = ${project.id} AND id = '${orphan}'`);
  // Un passage ordinaire (un jour d'âge, rien d'effacé ici) pose la marque de la base dans le
  // dossier de données s'il n'en a pas.
  assert.doesNotMatch(await purge({}), /non examinés/);
  const identity = await sql('SELECT id FROM instance');

  // Comme après une restauration : le fichier est là, la ligne non. Âge réduit à 2 s pour l'essai
  // (un jour sinon) : les fichiers des autres essais, toujours écrits juste avant leur ligne, ne
  // sont jamais aussi vieux sans ligne.
  await drop();
  await pause(2500);
  // Une autre base (identité changée le temps d'un passage) n'efface rien dans ce dossier.
  await sql("UPDATE instance SET id = '00000000-0000-4000-8000-00000000abcd'");
  let foreign;
  try {
    foreign = await purge();
  } finally {
    await sql(`UPDATE instance SET id = '${identity}'`);
  }
  assert.match(foreign, /marqué pour une autre base \(.+\) : fichiers orphelins non examinés/);
  assert.ok(foreign.includes(identity), 'le message donne de quoi rattacher le dossier');
  await restore();
  const keptFile = await fetch(`${BASE}${root}/recordings/${orphan}/events`, { headers: { cookie } });
  assert.equal(keptFile.status, 200, 'fichier gardé');
  await keptFile.arrayBuffer();
  await drop();

  assert.match(await purge(), /recordings_purge : .*\d+ fichier\(s\) orphelin\(s\) effacé\(s\)/);
  // La ligne remise, le fichier manque : il a bien été effacé ; l'autre enregistrement est intact.
  await restore();
  try {
    assert.equal((await call('GET', `${root}/recordings/${orphan}/events`, { cookie })).status, 404);
    const intact = await fetch(`${BASE}${root}/recordings/${kept}/events`, { headers: { cookie } });
    assert.equal(intact.status, 200);
    assert.ok((await intact.arrayBuffer()).byteLength > 0);
  } finally {
    await drop();
  }
});

test('une journée déjà archivée qui revient après un changement de fuseau s\'ajoute à son archive', { skip }, async () => {
  const cookie = await login();
  // Deux fuseaux voisins où il est à peu près midi : à toute heure, `day` y est expirée et le lendemain gardé. Un
  // passage sur tous les sites, lancé par un essai voisin, trouve donc la même chose que ceux d'ici.
  const noon = 12 - new Date().getUTCHours();
  const zone = (hours) => (hours === 0 ? 'Etc/GMT' : `Etc/GMT${hours > 0 ? '-' : '+'}${Math.abs(hours)}`);
  const [east, west] = [zone(noon), zone(noon - 1)];
  const project = await newProject(cookie, { timezone: east });
  const root = `/api/v1/projects/${project.id}`;
  await quiet(project.id);
  assert.equal((await call('PATCH', root, { cookie, body: { audience_retention_days: 2 } })).status, 200);
  const day = dayIn(west, new Date(Date.now() - 3 * DAY));
  const at = (time) => Date.parse(`${day}T${time}Z`) - (noon - 1) * 3_600_000;
  // À l'est, la visite de 23 h 30 est du lendemain.
  const imported = await call('POST', `${root}/import`, { cookie, body: { events: [
    { ts: at('10:00:00'), visitor: 'matin', ua: BROWSER, u: 'https://demo.test/matin' },
    { ts: at('23:30:00'), visitor: 'soir', ua: BROWSER, u: 'https://demo.test/soir' },
  ] } });
  assert.equal(imported.body.accepted, 2);
  const retention = () => cli(['jobs', 'run', '--now', '--project', String(project.id), 'retention']);
  const archive = () => sql(`SELECT coalesce(string_agg(day || ' ' || sessions, ',' ORDER BY day), '')
    FROM audience_archive_days WHERE project_id = ${project.id}`);
  const first = await retention();
  assert.equal(first.code, 0, first.stderr);
  assert.equal(await archive(), `${day} 1`);
  assert.equal(await sql(`SELECT count(*) FROM sessions WHERE project_id = ${project.id}`), '1');

  // Une heure plus à l'ouest, la visite du soir tombe dans la journée déjà archivée : ses comptes s'y
  // ajoutent, sans heurter la clé de l'archive ni bloquer la conservation.
  assert.equal((await call('PATCH', root, { cookie, body: { timezone: west } })).status, 200);
  const second = await retention();
  assert.equal(second.code, 0, second.stderr);
  assert.equal(await archive(), `${day} 2`);
  assert.equal(await sql(`SELECT count(*) FROM sessions WHERE project_id = ${project.id}`), '0');
  assert.equal(await sql(`SELECT last_error IS NULL FROM job_state WHERE task = 'retention' AND project_id = ${project.id}`), 't');
});

test('un détachement que bloque une transaction longue n\'empêche pas de créer un mois demandé, et se termine ensuite', { skip }, async () => {
  const old = await absentMonth();
  let asked = await absentMonth();
  while (asked.year === old.year && asked.month === old.month) asked = await absentMonth();
  // Un mois ancien, créé puis plus demandé : à supprimer, une fois l'heure injectée passée.
  await requestMonth(old);
  assert.equal(await createRequested(old.year, old.month), 2);
  await forgetMonth(old);
  const future = new Date(Date.now() + 2 * DAY).toISOString();

  // Une transaction ouverte sur events : DETACH … CONCURRENTLY attend sa fin, et abandonne au bout
  // de lock_timeout ; le détachement reste en attente.
  const reader = hold('SELECT count(*) FROM events WHERE false;');
  assert.ok(await reader.ready, 'transaction ouverte');
  try {
    const first = await partitionsPass(future);
    assert.notEqual(first.code, 0);
    assert.match(first.stderr, new RegExp(`détachement de ${partition('events', old.year, old.month)}`));
    assert.equal(await detachPending(old.year, old.month), 1, 'détachement en attente');

    // Un import demande un mois pendant ce temps : il est créé, alors que le détachement attend
    // toujours (la demande est datée pour l'heure injectée).
    await requestMonth(asked, "now() + interval '2 days'");
    const second = await partitionsPass(future);
    assert.equal(await attached(asked.year, asked.month), 2, `mois demandé créé : ${second.stdout}${second.stderr}`);
    assert.equal(await detachPending(old.year, old.month), 1, 'le détachement attend encore : la création ne l\'a pas attendu');
  } finally {
    await reader.release();
  }

  // La transaction finie, un passage termine le détachement et supprime les tables vides.
  const third = await partitionsPass(future);
  assert.equal(third.code, 0, third.stdout + third.stderr);
  assert.equal(await eventually(() => present(old.year, old.month), (n) => n === 0, { timeout: 30_000 }), 0);
  // Ménage : le mois demandé, oublié, part aussi.
  await forgetMonth(asked);
  await forcePartitions(future);
  assert.equal(await present(asked.year, asked.month), 0);
});

test('un import et la suppression d\'un mois ne se croisent pas', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const root = `/api/v1/projects/${project.id}`;
  const month = await absentMonth();
  await requestMonth(month);
  assert.equal(await createRequested(month.year, month.month), 2);
  await forgetMonth(month);
  const label = monthStart(month.year, month.month).slice(0, 7);
  const events = [{ ts: Date.UTC(month.year, month.month - 1, 10, 9), visitor: 'verrou', ua: BROWSER, u: 'https://demo.test/verrou' }];

  // La tâche tient le mois (verrou exclusif, pendant son détachement) : l'import reçoit 503 sans attendre.
  const task = hold(`SELECT pg_advisory_xact_lock(${MONTH_LOCK}, ${monthKey(month)});`);
  assert.ok(await task.ready);
  try {
    const refused = await call('POST', `${root}/import`, { cookie, body: { events } });
    assert.equal(refused.status, 503);
    assert.match(refused.body.error.message, /maintenance/);
  } finally {
    await task.release();
  }
  // Un import écrit dans le mois (verrou partagé) : la tâche le garde.
  const importer = hold(`SELECT pg_advisory_xact_lock_shared(${MONTH_LOCK}, ${monthKey(month)});`);
  assert.ok(await importer.ready);
  try {
    const kept = await forcePartitions();
    assert.match(kept.stdout, new RegExp(`partitions : mois ${label} gardé, un import y écrit`));
    assert.equal(await attached(month.year, month.month), 2);
  } finally {
    await importer.release();
  }
  // Sans import, le mois vide et non demandé part.
  const dropped = await forcePartitions();
  assert.match(dropped.stdout, new RegExp(`partitions : mois ${label} supprimé`));
  assert.equal(await present(month.year, month.month), 0);
});
