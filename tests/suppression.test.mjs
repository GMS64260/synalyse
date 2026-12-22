// Suppression d'un site : fermé aussitôt, puis toutes ses données effacées par la tâche projects_purge.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { API, BASE, BROWSER, call, eventually, importEvents, login, newProject, newToken, track } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI;
const skip = !PSQL || !CLI ? 'SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI requis' : false;
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';

function run(command, args, input = '') {
  return new Promise((resolve) => {
    const child = spawn(command, args, { stdio: ['pipe', 'pipe', 'pipe'] });
    let stdout = '', stderr = '';
    child.stdout.on('data', (d) => { stdout += d; });
    child.stderr.on('data', (d) => { stderr += d; });
    child.on('close', (code) => resolve({ code, stdout, stderr }));
    child.stdin.on('error', () => {}); // un programme peut finir sans lire son entrée
    child.stdin.end(input);
  });
}

async function sql(text) {
  const r = await run(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-qAt', '-f', '-'], text);
  assert.equal(r.code, 0, `${text}\n${r.stderr}`);
  return r.stdout.trim();
}

/** Un passage de la tâche, rejoué si le serveur la tient au même moment. */
async function purge() {
  const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX ? [process.env.SYNALYSE_TEST_CLI_PREFIX] : [];
  for (let i = 0; ; i += 1) {
    const r = await run(CLI, [...prefix, 'jobs', 'run', '--now', 'projects_purge']);
    assert.equal(r.code, 0, r.stderr);
    if (!/occupée/.test(r.stdout) || i === 10) return r.stdout;
    await new Promise((wait) => setTimeout(wait, 1000));
  }
}

/** Lignes du projet dans chaque table qui le nomme, sauf le journal d'audit, gardé exprès, et les
 *  anciennes tables d'avant la migration 9. Une table ajoutée demain y entre d'elle-même. */
async function remains(project) {
  const tables = (await sql(`SELECT c.relname FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid
     WHERE a.attname = 'project_id' AND c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p')
       AND NOT c.relispartition AND c.relname <> 'audit_log' AND c.relname NOT LIKE '%\\_v1' ORDER BY 1`)).split('\n');
  assert.ok(tables.includes('events') && tables.includes('persons') && tables.length > 12, tables.join(' '));
  const counts = await sql(`${tables.map((t) => `SELECT '${t}', count(*) FROM ${t} WHERE project_id = ${project}`).join(' UNION ALL ')}
     UNION ALL SELECT 'projects', count(*) FROM projects WHERE id = ${project}`);
  return Object.fromEntries(counts.split('\n').map((line) => line.split('|')).filter(([, n]) => n !== '0').map(([t, n]) => [t, Number(n)]));
}

/** La suppression date de dix minutes, et avant toutes celles qui attendent : l'attente est passée, son tour est venu. */
const wait = (project) => sql(`UPDATE projects SET archived_at = (SELECT MIN(archived_at) FROM projects) - interval '10 minutes' WHERE id = ${project}`);

test('un site supprimé se ferme aussitôt, puis il n\'en reste que le journal d\'audit', { skip }, async () => {
  const cookie = await login();
  const [project, other] = [await newProject(cookie), await newProject(cookie)];
  const root = `${API}/projects/${project.id}`;
  const now = Date.now();
  const visits = ['a', 'b', 'c'].map((v, i) => ({ ts: now - 3_600_000 + i * 1000, visitor: v, ua: BROWSER, u: 'https://demo.test/', user: i ? undefined : 'jeanne' }));
  for (const p of [project, other]) assert.equal((await importEvents({ cookie }, p.id, visits)).body.accepted, 3);
  // De quoi remplir les tables qui dépendent d'un site.
  await call('PATCH', root, { cookie, body: { recording: { enabled: true }, matomo_site_id: 1_000_000 + project.id } });
  await call('POST', `${root}/goals`, { cookie, body: { name: 'Devis', kind: 'page', value: '/devis' } });
  await call('POST', `${root}/funnels`, { cookie, body: { name: 'Achat', steps: [{ kind: 'page', pattern: '/' }, { kind: 'page', pattern: '/devis' }] } });
  await call('POST', `${root}/insights`, { cookie, body: { name: 'Visites', query: { kind: 'trends', series: [{}] } } });
  const admin = await newToken(cookie, project.id, 'admin');
  const recording = '0123456789abcdef0123456789abcdef';
  const sent = await fetch(`${BASE}/r?k=${project.public_key}&rid=${recording}`, {
    method: 'POST',
    headers: { 'content-type': 'text/plain', 'user-agent': BROWSER },
    body: JSON.stringify({ d: 'visiteur-consentant', e: [
      { type: 4, timestamp: now - 60_000, data: { href: 'https://demo.test/', width: 1280, height: 720 } },
      { type: 2, timestamp: now - 59_990, data: { node: { type: 0, id: 1, childNodes: [] }, initialOffset: { left: 0, top: 0 } } }] }),
  });
  assert.equal(sent.status, 204);
  const before = await remains(project.id);
  for (const table of ['events', 'sessions', 'persons', 'person_distinct_ids', 'goals', 'funnels', 'insights', 'api_tokens', 'recordings', 'projects']) {
    assert.ok(before[table] > 0, `${table} : ${JSON.stringify(before)}`);
  }

  assert.equal((await call('DELETE', root, { token: admin.token })).status, 403, 'jamais un jeton, même d\'administration');
  assert.deepEqual((await call('DELETE', root, { cookie })).body, { deleted: project.id });
  assert.equal((await call('DELETE', root, { cookie })).status, 404);

  // Fermé : ni lecture, ni jeton, ni réception, et l'identifiant Matomo sert à un autre site.
  assert.equal((await call('GET', root, { cookie })).status, 404);
  assert.equal((await call('GET', root, { token: admin.token })).status, 404);
  assert.ok(!(await call('GET', `${API}/me`, { cookie })).body.projects.some((p) => p.id === project.id));
  assert.equal((await track(project.public_key, [{ t: 'pageview', u: 'https://demo.test/tard' }])).status, 204);
  assert.equal((await fetch(`${BASE}/r?k=${project.public_key}&rid=${recording}`, { method: 'POST', headers: { 'user-agent': BROWSER }, body: '{"d":"x","e":[]}' })).status, 410);
  assert.equal((await call('PATCH', `${API}/projects/${other.id}`, { cookie, body: { matomo_site_id: 1_000_000 + project.id } })).status, 200);

  // Pendant quelques minutes, un autre serveur peut encore vider sa file : rien n'est effacé.
  await purge();
  assert.equal((await remains(project.id)).events, before.events);

  await wait(project.id);
  assert.match(await purge(), new RegExp(`projects_purge : projet ${project.id} effacé`));
  assert.deepEqual(await remains(project.id), {});
  assert.equal((await remains(other.id)).events, 3, 'l\'autre site est intact');
  const listed = await eventually(async () => (await call('GET', `${API}/orgs/${project.org_id}/audit?project=${project.id}`, { cookie })).body.entries, () => true);
  const trace = listed.filter((e) => ['project.delete', 'project.erase'].includes(e.action));
  assert.deepEqual(trace.map((e) => [e.action, e.actor.type, (e.before ?? e.after).name]), [
    ['project.erase', 'system', project.name], ['project.delete', 'user', project.name]]);
});

test('un gros site part en plusieurs étapes, événements du même instant compris', { skip }, async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  // 12 000 événements au même instant : plus qu'une tranche ; puis 13 000 étalés.
  await sql(`INSERT INTO events (project_id, ts, uuid, name, actor_id)
     SELECT ${project.id}, date_trunc('hour', now()) - interval '1 day', gen_random_uuid(), '$pageview', g FROM generate_series(1, 12000) g;
     INSERT INTO events (project_id, ts, uuid, name, actor_id)
     SELECT ${project.id}, date_trunc('hour', now()) - interval '1 day' + g * interval '1 second', gen_random_uuid(), '$pageview', g FROM generate_series(1, 13000) g`);
  await call('DELETE', `${API}/projects/${project.id}`, { cookie });
  await wait(project.id);
  assert.match(await purge(), new RegExp(`projects_purge : projet ${project.id} effacé`));
  assert.deepEqual(await remains(project.id), {});
});
