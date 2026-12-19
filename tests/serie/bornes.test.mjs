// Bornes de la mémoire du serveur, toutes atteintes en même temps (tâche « petit », architecture
// § 2.2) : la file d'écriture pleine (table `events` verrouillée, le rédacteur attend), le budget
// d'admission tenu par des envois lents, des connexions lentes vers l'API (en-têtes et corps lus
// avant l'authentification), des vérifications de mot de passe et des clés inventées. Le serveur
// doit tenir sous son plafond, répondre pendant ce temps sur l'écoute interne, puis vider sa file.
// La tâche « petit » vérifie qu'aucun processus n'a été tué et relève la pointe.
//
// Lancé seul, après les autres tests, et seulement par la tâche « petit » (SYNALYSE_TEST_BORNES=1) :
// le binaire de debug du serveur de dev n'a pas le plafond qu'il s'agit d'éprouver.
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { spawn } from 'node:child_process';
import { BASE, BROWSER, call, login, newProject, track } from '../helpers.mjs';

const ON = process.env.SYNALYSE_TEST_BORNES === '1';
const METRICS = process.env.SYNALYSE_TEST_METRICS;
const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
/** Vérifications de mot de passe à la fois (SYNALYSE_PASSWORD_CHECKS de deploy/petit). */
const CHECKS = Number(process.env.SYNALYSE_TEST_PASSWORD_CHECKS || 1);
const KIB = 1024;
const MIB = 1024 * KIB;

async function gauge(name) {
  const text = await (await fetch(`${METRICS}/metrics`)).text();
  return Number(text.split('\n').find((l) => l.startsWith(`${name} `))?.split(' ')[1]);
}

/** Attend que la jauge des octets admis se stabilise, et la rend. */
async function settled() {
  let last = -1;
  let value = await gauge('synalyse_ingest_admitted_bytes');
  for (let i = 0; i < 50 && value !== last; i += 1) {
    await new Promise((r) => setTimeout(r, 200));
    [last, value] = [value, await gauge('synalyse_ingest_admitted_bytes')];
  }
  return value;
}

function psql(input, onStderr) {
  const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-qAt', '-f', '-'], { stdio: ['pipe', 'pipe', 'pipe'] });
  let out = '', err = '';
  child.stdout.on('data', (d) => { out += d; });
  child.stderr.on('data', (d) => { err += d; onStderr?.(err); });
  child.stdin.end(input);
  return new Promise((resolve) => child.on('close', (code) => resolve({ code, out: out.trim(), err })));
}

/** Verrou exclusif sur `events`, tenu jusqu'à `release` : le rédacteur attend, la file se remplit. */
function lockEvents() {
  const name = `synalyse bornes ${Date.now()}`;
  let started;
  const ready = new Promise((resolve) => { started = resolve; });
  const done = psql(`SET application_name = '${name}';\nBEGIN;\nLOCK TABLE events IN ACCESS EXCLUSIVE MODE;\n\\warn verrou-pris\nSELECT pg_sleep(120);\nCOMMIT;\n`,
    (err) => { if (err.includes('verrou-pris')) started(true); });
  done.then(() => started(false));
  const release = async () => {
    await psql(`SELECT pg_cancel_backend(pid) FROM pg_stat_activity WHERE application_name = '${name}'`);
    await done;
  };
  return { ready, release };
}

/** Envoi annoncé à `announced` octets dont seuls `sent` arrivent, avec `pad` octets d'en-têtes. */
function slow(path, announced, sent, { pad = 0, type = 'text/plain' } = {}) {
  const headers = { 'content-type': type, 'content-length': announced, 'user-agent': BROWSER };
  if (pad) headers['x-remplissage'] = 'x'.repeat(pad);
  const req = http.request(`${BASE}${path}`, { method: 'POST', headers });
  req.on('error', () => {});
  req.on('response', (res) => res.resume());
  req.write('x'.repeat(sent));
  return req;
}

test('bornes : file pleine, budget plein, connexions lentes et mots de passe en même temps', {
  skip: ON && METRICS && PSQL ? false : 'SYNALYSE_TEST_BORNES=1, SYNALYSE_TEST_METRICS et SYNALYSE_TEST_PSQL requis (tâche « petit »)',
  timeout: 240000,
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  assert.equal((await call('PATCH', `/api/v1/projects/${p.id}`, { cookie, body: { recording: { enabled: true } } })).status, 200);
  const queueCapacity = await gauge('synalyse_ingest_queue_capacity_bytes');
  const held = [];
  const lock = lockEvents();
  assert.ok(await lock.ready, 'verrou sur events pris');
  let queued = 0;
  try {
    // 1. La file : des envois de 25 événements à 40 petites propriétés (le cas où la mémoire
    //    d'un événement dépasse le plus son texte), jusqu'à ce qu'elle refuse.
    const props = Object.fromEntries(Array.from({ length: 40 }, (_, k) => [`c${k}`, k % 2 ? k : `v${k}`]));
    let full = false;
    for (let round = 0; round < 60 && !full; round += 1) {
      const answers = await Promise.all(Array.from({ length: 8 }, (_, i) => track(p.public_key,
        Array.from({ length: 25 }, (_, k) => ({ t: 'event', n: 'remplit', u: `https://demo.test/file/${round}/${i}/${k}`, p: props })))));
      full = answers.some((r) => r.status === 503);
    }
    queued = await gauge('synalyse_ingest_queue_bytes');
    assert.ok(queued >= queueCapacity - 256 * KIB, `file remplie : ${queued} sur ${queueCapacity}`);

    // 2. Le budget d'admission : morceaux d'enregistrement presque entiers, un à la fois jusqu'au
    //    premier refusé (partis ensemble, ceux qui sont refusés en cours de lecture rendraient une
    //    part que plus personne ne reprend), puis envois publics lents, autant que la place, et
    //    de plus en plus petits pour le reste. Peu de connexions : le palier S en sert 128.
    const rid = () => crypto.randomUUID().replaceAll('-', '');
    const room = (await gauge('synalyse_ingest_admission_capacity_bytes')) - 8 * MIB;
    let admitted = await settled();
    for (let i = 0; i < 9; i += 1) {
      held.push(slow(`/r?k=${p.public_key}&rid=${rid()}`, 2 * MIB, 2 * MIB - 4 * KIB));
      const now = await settled();
      if (now <= admitted + 64 * KIB) break;
      admitted = now;
    }
    const wave = Math.ceil((room - admitted) / (64 * KIB)) + 4;
    for (let i = 0; i < wave; i += 1) held.push(slow('/i', 64 * KIB, 60 * KIB));
    admitted = await settled();
    for (let i = 0; i < 10 && room - admitted >= 256 * KIB; i += 1) {
      held.push(slow('/i', 64 * KIB, Math.min(60 * KIB, Math.floor((room - admitted) / 2))));
      admitted = await settled();
    }
    assert.ok(admitted >= room - 256 * KIB, `budget rempli : ${admitted} sur ${room} (hors décompression)`);
    // 3. Connexions lentes vers l'API : 24 Kio d'en-têtes et 60 Kio de corps chacune, avant toute
    //    authentification.
    for (let i = 0; i < 20; i += 1) {
      held.push(slow('/api/v1/auth/login', 64 * KIB, 60 * KIB, { pad: 24 * KIB, type: 'application/json' }));
    }
    await new Promise((r) => setTimeout(r, 1000));

    // 4. Pendant ce temps : des connexions au compte (Argon2), autant que de tours, deux fois.
    for (let round = 0; round < 2; round += 1) {
      const sessions = await Promise.all(Array.from({ length: CHECKS }, () => login()));
      assert.ok(sessions.every(Boolean), 'connexions ouvertes');
    }
    // 5. Des clés inventées de 30 Kio : ni cherchées ni gardées.
    for (let round = 0; round < 30; round += 1) {
      const answers = await Promise.all(Array.from({ length: 10 }, (_, i) =>
        fetch(`${BASE}/r/config?k=${`${round}${i}`.padEnd(30 * KIB, 'k')}`).then(async (r) => { await r.arrayBuffer(); return r.status; })));
      assert.deepEqual([...new Set(answers)], [200]);
    }
    // L'écoute interne répond toujours.
    assert.equal((await fetch(`${METRICS}/healthz`)).status, 200);
  } finally {
    for (const req of held) req.destroy();
    await lock.release();
  }
  // La file se vide et le budget est rendu.
  let left = Infinity;
  for (let i = 0; i < 120 && left > 0; i += 1) {
    await new Promise((r) => setTimeout(r, 500));
    left = await gauge('synalyse_ingest_queue_bytes');
  }
  assert.equal(left, 0, `file vidée (${queued} octets au départ)`);
  let admitted = Infinity;
  for (let i = 0; i < 50 && admitted > 1 * MIB; i += 1) {
    await new Promise((r) => setTimeout(r, 200));
    admitted = await gauge('synalyse_ingest_admitted_bytes');
  }
  assert.ok(admitted <= 1 * MIB, `budget rendu : ${admitted}`);
  assert.equal((await track(p.public_key, [{ u: 'https://demo.test/apres' }])).status, 204);
});
