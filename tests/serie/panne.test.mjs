// Base arrêtée : les envois d'un site connu sont acceptés, attendent en mémoire et s'écrivent au
// retour de la base, une fois chacun (src/ingest/writer.rs). La panne est simulée en fermant le rôle
// du serveur, connexions ouvertes comprises : pour lui, PostgreSQL ne répond plus. Lancé seul, après
// les autres tests : leurs lectures échoueraient en même temps.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { eventually, login, newProject, track } from '../helpers.mjs';

const METRICS = process.env.SYNALYSE_TEST_METRICS;
const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
const APP = process.env.SYNALYSE_TEST_APP_ROLE || 'synalyse_app';
const pause = (ms) => new Promise((r) => setTimeout(r, ms));

function sql(text) {
  return new Promise((resolve, reject) => {
    const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-qAt', '-c', text], { stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '', err = '';
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.on('close', (code) => (code === 0 ? resolve(out.trim()) : reject(new Error(err))));
  });
}

/** Valeurs d'une famille de métriques, étiquettes comprises. */
async function metric(name) {
  const text = await (await fetch(`${METRICS}/metrics`)).text();
  return Object.fromEntries(text.split('\n').filter((l) => l.startsWith(name)).map((l) => l.split(' ')).map(([k, v]) => [k, Number(v)]));
}
const queued = async () => Object.values(await metric('synalyse_ingest_queue_bytes'))[0];

test('base arrêtée : les visites attendent, puis s\'écrivent toutes, une fois', {
  skip: METRICS && PSQL ? false : 'SYNALYSE_TEST_METRICS et SYNALYSE_TEST_PSQL requis',
  timeout: 90000,
}, async () => {
  const project = await newProject(await login(), { timezone: 'UTC' });
  const see = async (path) => (await track(project.public_key, [{ t: 'pageview', u: `https://demo.test${path}` }])).status;
  const paths = () => sql(`SELECT coalesce(string_agg(path, ' ' ORDER BY ts), '') FROM events WHERE project_id = ${project.id}`);
  // Comme sur un service qui tourne : le site, le sel du jour et le mois sont connus du serveur.
  assert.equal(await see('/avant'), 204);
  assert.equal(await eventually(paths, (p) => p === '/avant'), '/avant');
  await eventually(queued, (bytes) => bytes === 0);
  const lost = await metric('synalyse_ingest_lost_total');

  const during = [1, 2, 3, 4, 5].map((i) => `/panne-${i}`);
  await sql(`ALTER ROLE ${APP} NOLOGIN`);
  try {
    await sql(`SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE usename = '${APP}'`);
    for (const path of during) {
      assert.equal(await see(path), 204, `${path} accepté pendant la panne`);
      await pause(500);
    }
    assert.ok(await queued() > 0, 'les visites gardent leur place dans la file');
    assert.equal(await paths(), '/avant', 'rien ne s\'écrit pendant la panne');
  } finally {
    await sql(`ALTER ROLE ${APP} LOGIN`);
  }
  const all = ['/avant', ...during].join(' ');
  assert.equal(await eventually(paths, (p) => p === all, { timeout: 20000 }), all);
  assert.equal(await eventually(queued, (bytes) => bytes === 0), 0, 'la file se vide');
  assert.deepEqual(await metric('synalyse_ingest_lost_total'), lost, 'aucune perte');
  assert.equal(await sql(`SELECT count(*) || ' ' || sum(pageviews) FROM sessions WHERE project_id = ${project.id}`), '1 6', 'une seule visite');
});
