// Rédacteur (architecture § 5.4) : un événement que la base refuse est isolé par bissection et
// écarté seul ; aucun texte reçu ne fait échouer un lot ; la file se mesure en octets.
// Le lot « poison » demande au serveur de dev le réglage d'essai SYNALYSE_TEST_POISON_PATH (bin/dev
// run et la CI le posent) : un événement de ce chemin reçoit à l'écriture un hôte que PostgreSQL refuse.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { API, BASE, BROWSER, call, eventually, login, newProject, probe, track } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const METRICS = process.env.SYNALYSE_TEST_METRICS;
const POISON = process.env.SYNALYSE_TEST_POISON_PATH;
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';

function sql(text) {
  return new Promise((resolve, reject) => {
    const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-qAt', '-c', text], { stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '', err = '';
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.on('close', (code) => (code === 0 ? resolve(out.trim()) : reject(new Error(err))));
  });
}

/** Import rejoué sur 503 après son Retry-After, comme le contrat de l'API le demande (une tâche de
 * fond peut tenir une journée du projet). */
async function importing(cookie, project, events) {
  for (let i = 0; ; i += 1) {
    const res = await call('POST', `${API}/projects/${project}/import`, { cookie, body: { events } });
    if (res.status !== 503 || i === 5) return res;
    await new Promise((r) => setTimeout(r, Number(res.headers.get('retry-after') ?? 1) * 1000));
  }
}

async function counter(line) {
  const text = await (await fetch(`${METRICS}/metrics`)).text();
  return Number(text.split('\n').find((l) => l.startsWith(`${line} `))?.split(' ')[1] ?? NaN);
}

test('lot poison : seul l\'événement refusé par la base est écarté, les 4 999 autres sont écrits une fois', {
  skip: PSQL && METRICS && POISON ? false : 'SYNALYSE_TEST_PSQL, SYNALYSE_TEST_METRICS et SYNALYSE_TEST_POISON_PATH requis',
  timeout: 120000,
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  const base = Date.now() - 3 * 3600 * 1000;
  const events = Array.from({ length: 5000 }, (_, i) => ({
    ts: base + i * 500,
    visitor: `poison-${i % 400}`,
    ua: BROWSER,
    u: i === 2500 ? `https://demo.test${POISON}` : `https://demo.test/lot/${i % 37}`,
  }));
  // À l'import, l'événement écarté est un refus que la réponse annonce, pas une perte.
  const refused = 'synalyse_ingest_rejected_total{reason="import"}';
  const lost = 'synalyse_ingest_lost_total{reason="data_error"}';
  const [refusedBefore, lostBefore] = [await counter(refused), await counter(lost)];
  const first = await importing(cookie, p.id, events);
  assert.equal(first.status, 200, JSON.stringify(first.body));
  assert.deepEqual(first.body, { accepted: 4999, rejected: 1, duplicates: 0 });
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${p.id}`), '4999');
  assert.equal(await sql(`SELECT count(DISTINCT uuid) FROM events WHERE project_id = ${p.id}`), '4999', 'chacun une fois');
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${p.id} AND path = '${POISON}'`), '0');
  // Compteur de toute l'instance : d'autres fichiers de tests importent en même temps.
  assert.ok(await counter(refused) >= refusedBefore + 1, 'l\'événement écarté est compté');
  assert.equal(await counter(lost), lostBefore, 'sans perte');
  // Rejoué : les 4 999 sont des doublons, le poison est de nouveau écarté.
  const again = await importing(cookie, p.id, events);
  assert.deepEqual(again.body, { accepted: 0, rejected: 1, duplicates: 4999 });
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${p.id}`), '4999');
  // Les visites sont entières : leurs compteurs suivent les événements écrits.
  assert.equal(await sql(`SELECT sum(events) FROM sessions WHERE project_id = ${p.id}`), '4999');
});

test('en direct, l\'événement refusé par la base est perdu seul et compté ; ses voisins sont écrits', {
  skip: PSQL && METRICS && POISON ? false : 'SYNALYSE_TEST_PSQL, SYNALYSE_TEST_METRICS et SYNALYSE_TEST_POISON_PATH requis',
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  const lost = 'synalyse_ingest_lost_total{reason="data_error"}';
  const before = await counter(lost);
  const r = await track(p.public_key, [
    { u: 'https://demo.test/avant' },
    { u: `https://demo.test${POISON}` },
    { u: 'https://demo.test/apres' },
  ]);
  assert.equal(r.status, 204);
  const paths = await eventually(
    () => sql(`SELECT string_agg(path, ',' ORDER BY ts) FROM events WHERE project_id = ${p.id}`),
    (out) => out.split(',').length === 2,
  );
  assert.equal(paths, '/avant,/apres');
  await eventually(() => counter(lost), (n) => n === before + 1);
  assert.equal(await sql(`SELECT sum(events) FROM sessions WHERE project_id = ${p.id}`), '2');
});

test('en direct, une rafale de 400 événements avec un poison : seul le poison est perdu', {
  skip: PSQL && METRICS && POISON ? false : 'SYNALYSE_TEST_PSQL, SYNALYSE_TEST_METRICS et SYNALYSE_TEST_POISON_PATH requis',
  timeout: 60000,
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  const lost = 'synalyse_ingest_lost_total{reason="data_error"}';
  const before = await counter(lost);
  // Quarante envois simultanés : le rédacteur les réunit en un ou quelques lots, que la
  // bissection découpe jusqu'au poison.
  const sends = Array.from({ length: 40 }, (_, b) => track(
    p.public_key,
    Array.from({ length: 10 }, (_, i) => ({ u: b === 20 && i === 5 ? `https://demo.test${POISON}` : `https://demo.test/rafale/${b}/${i}` })),
    { distinct: `rafale-${b}-abcdefgh` },
  ));
  assert.deepEqual([...new Set((await Promise.all(sends)).map((r) => r.status))], [204]);
  await eventually(() => sql(`SELECT count(*) FROM events WHERE project_id = ${p.id}`), (n) => n === '399', { timeout: 30000 });
  await eventually(() => counter(lost), (n) => n === before + 1);
  assert.equal(await sql(`SELECT sum(events) FROM sessions WHERE project_id = ${p.id}`), '399');
});

test('une erreur passagère donne un nouvel essai : l\'événement est écrit une fois, sans perte', {
  skip: PSQL && METRICS && POISON ? false : 'SYNALYSE_TEST_PSQL, SYNALYSE_TEST_METRICS et SYNALYSE_TEST_POISON_PATH requis',
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  const names = ['synalyse_ingest_retries_total', 'synalyse_ingest_lost_total{reason="write_error"}', 'synalyse_ingest_lost_total{reason="data_error"}'];
  const before = await Promise.all(names.map(counter));
  // Le serveur de dev fait échouer une fois, sur une erreur de sérialisation, le lot qui porte ce chemin.
  const r = await track(p.public_key, [{ u: `https://demo.test${POISON}-passager` }, { u: 'https://demo.test/voisin' }]);
  assert.equal(r.status, 204);
  await eventually(() => sql(`SELECT count(*) FROM events WHERE project_id = ${p.id}`), (n) => n === '2');
  assert.equal(await sql(`SELECT count(DISTINCT uuid) FROM events WHERE project_id = ${p.id}`), '2');
  const after = await Promise.all(names.map(counter));
  assert.ok(after[0] >= before[0] + 1, 'un nouvel essai');
  assert.deepEqual(after.slice(1), before.slice(1), 'aucune perte');
  assert.equal(await sql(`SELECT sum(events) FROM sessions WHERE project_id = ${p.id}`), '2');
});

test('un utm_* porteur d\'un caractère de contrôle est nettoyé, sans faire échouer le lot', {
  skip: PSQL && METRICS ? false : 'SYNALYSE_TEST_PSQL et SYNALYSE_TEST_METRICS requis',
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie, { timezone: 'UTC' });
  const lost = 'synalyse_ingest_lost_total{reason="data_error"}';
  const before = await counter(lost);
  const r = await track(p.public_key, [{ u: 'https://demo.test/c?utm_source=%00&utm_medium=x%00y&utm_campaign=a%01b' }]);
  assert.equal(r.status, 204);
  // Un script d'une autre origine lit le délai d'un refus.
  assert.equal(r.headers.get('access-control-expose-headers'), 'retry-after');
  const site = p.id + 300_000;
  assert.equal((await call('PATCH', `${API}/projects/${p.id}`, { cookie, body: { matomo_site_id: site } })).status, 200);
  const args = new URLSearchParams({ idsite: site, rec: '1', send_image: '0', url: 'https://demo.test/m?utm_source=%00&utm_campaign=b%00', urlref: 'https://ailleurs.test/' });
  const hit = await probe(`${BASE}/matomo.php?${args}`, { headers: { 'user-agent': 'Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0' } });
  assert.equal(hit.status, 204);
  await eventually(() => sql(`SELECT count(*) FROM events WHERE project_id = ${p.id}`), (n) => n === '2');
  const rows = await sql(`SELECT coalesce(utm_source, '-') || '|' || coalesce(utm_medium, '-') || '|' || coalesce(utm_campaign, '-')
                            FROM sessions WHERE project_id = ${p.id} ORDER BY started_at, entry_path`);
  assert.deepEqual(rows.split('\n').sort(), ['-|-|b', '-|xy|ab'].sort());
  assert.equal(await counter(lost), before, 'aucune perte');
});

test('un import dont les événements ne tiendraient jamais dans le budget reçoit 413, pas 503', {
  skip: PSQL ? false : 'SYNALYSE_TEST_PSQL requis',
  timeout: 60000,
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  // 2 000 événements de 200 propriétés courtes : 3,5 Mo de corps, mais environ 18 Mo en mémoire.
  const props = Object.fromEntries(Array.from({ length: 200 }, (_, i) => [`k${i}`, i]));
  const base = Date.now() - 3600 * 1000;
  const events = Array.from({ length: 2000 }, (_, i) => ({ ts: base + i, visitor: `lourd-${i}`, ua: BROWSER, u: 'https://demo.test/', t: 'event', n: 'lourd', p: props }));
  // Un 503 n'est possible que si d'autres envois tiennent une part du budget au même moment.
  let r = await call('POST', `${API}/projects/${p.id}/import`, { cookie, body: { events } });
  for (let i = 0; i < 5 && r.status === 503; i += 1) {
    await new Promise((resolve) => setTimeout(resolve, 1000));
    r = await call('POST', `${API}/projects/${p.id}/import`, { cookie, body: { events } });
  }
  assert.equal(r.status, 413, JSON.stringify(r.body));
  assert.equal(r.body.error.code, 'payload_too_large');
  assert.match(r.body.error.message, /coupez/);
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${p.id}`), '0');
});

test('à l\'import, des propriétés de plus de 64 Kio sont abandonnées sans être analysées, l\'événement est gardé', {
  skip: PSQL && METRICS ? false : 'SYNALYSE_TEST_PSQL et SYNALYSE_TEST_METRICS requis',
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  const dropped = 'synalyse_ingest_rejected_total{reason="properties"}';
  const before = await counter(dropped);
  // Une chaîne de 70 Kio serait sinon tronquée à 1 024 caractères et gardée : ici, rien n'est lu.
  const ts = Date.now() - 60000;
  const events = [
    { ts, visitor: 'gros-1', ua: BROWSER, u: 'https://demo.test/gros', t: 'event', n: 'gros', p: { texte: 'x'.repeat(70 * 1024) } },
    { ts: ts + 1, visitor: 'gros-2', ua: BROWSER, u: 'https://demo.test/petit', t: 'event', n: 'petit', p: { a: 1 } },
  ];
  const r = await call('POST', `${API}/projects/${p.id}/import`, { cookie, body: { events } });
  assert.deepEqual(r.body, { accepted: 2, rejected: 0, duplicates: 0 });
  const rows = await sql(`SELECT string_agg(name || ':' || coalesce(props::text, '-'), ',' ORDER BY ts) FROM events WHERE project_id = ${p.id}`);
  assert.equal(rows, 'gros:-,petit:{"a": 1}');
  // Compteur de toute l'instance : d'autres fichiers de tests envoient en même temps.
  assert.ok(await counter(dropped) >= before + 1, 'les propriétés abandonnées sont comptées');
});

test('un texte que PostgreSQL refuserait (octet nul) est nettoyé, pas perdu', {
  skip: PSQL ? false : 'SYNALYSE_TEST_PSQL requis',
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  const r = await track(p.public_key, [
    { t: 'event', n: 'Nul\u0000', u: 'https://demo.test/nul', ti: 'Titre\u0000', p: { 'cle\u0000': 'valeur\u0000', liste: ['a\u0000'] } },
    { u: 'https://demo.test/voisin' },
  ], { extra: { l: 'fr\u0000', tr: { offre: 'pro\u0000' } }, distinct: 'u:nul-42' });
  assert.equal(r.status, 204);
  const rows = await eventually(
    () => sql(`SELECT name, props::text FROM events WHERE project_id = ${p.id} ORDER BY ts`),
    (out) => out.split('\n').filter(Boolean).length === 2,
  );
  const [first] = rows.split('\n');
  assert.equal(first, 'Nul|{"cle": "valeur", "liste": ["a"], "$title": "Titre"}');
});

test('la file d\'écriture se mesure en octets', { skip: METRICS ? false : 'SYNALYSE_TEST_METRICS requis' }, async () => {
  const text = await (await fetch(`${METRICS}/metrics`)).text();
  const value = (name) => Number(text.split('\n').find((l) => l.startsWith(`${name} `))?.split(' ')[1]);
  assert.equal(value('synalyse_ingest_queue_capacity_bytes'), 16 * 1024 * 1024);
  assert.equal(value('synalyse_ingest_admission_capacity_bytes'), 24 * 1024 * 1024);
  assert.ok(value('synalyse_ingest_queue_bytes') >= 0 && value('synalyse_ingest_admitted_bytes') >= 0);
  assert.ok(!text.includes('synalyse_ingest_queue_events'), 'plus de file comptée en messages');
});
