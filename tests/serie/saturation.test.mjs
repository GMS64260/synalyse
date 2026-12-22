// Budget d'admission (architecture § 5.2). Un envoi réserve son corps au fil de la lecture : un
// envoi lent ne tient que ce qu'il a envoyé. Les morceaux d'enregistrement (et l'import) laissent
// toujours une part du budget aux traceurs. Budget plein, un envoi reçoit 503 avec Retry-After,
// et le service reprend dès que la place se libère. Lancé seul, après les autres tests (bin/dev
// test, CI) : remplir le budget ferait échouer les envois des tests voisins.
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { BASE, BROWSER, call, login, newProject, track } from '../helpers.mjs';

const METRICS = process.env.SYNALYSE_TEST_METRICS;
const KIB = 1024;
const MIB = 1024 * KIB;
/** Part du budget réservée à la décompression des enregistrements, et part gardée aux traceurs. */
const UNPACK = 8 * MIB;
const FLOOR = 4 * MIB;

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

/** Envoi annoncé à `announced` octets dont seuls `sent` arrivent : sa place reste prise. */
function slow(path, announced, sent, onResponse) {
  const req = http.request(`${BASE}${path}`, {
    method: 'POST',
    headers: { 'content-type': 'text/plain', 'content-length': announced, 'user-agent': BROWSER },
  });
  req.on('error', () => {});
  req.on('response', (res) => { res.resume(); onResponse?.(res.statusCode); });
  req.write('x'.repeat(sent));
  return req;
}

test('budget d\'admission : les envois lents ne tiennent que ce qu\'ils ont envoyé, les traceurs gardent leur part, puis 503 et reprise', {
  skip: METRICS ? false : 'SYNALYSE_TEST_METRICS requis',
  timeout: 90000,
}, async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  assert.equal((await call('PATCH', `/api/v1/projects/${p.id}`, { cookie, body: { recording: { enabled: true } } })).status, 200);
  const budget = (await gauge('synalyse_ingest_admission_capacity_bytes')) - UNPACK;
  const rid = () => crypto.randomUUID().replaceAll('-', '');
  const held = [];
  try {
    // Un envoi qui annonce 2 Mio et n'en envoie que le début ne tient qu'un pas de lecture.
    const before = await settled();
    held.push(slow(`/r?k=${p.public_key}&rid=${rid()}`, 2 * MIB, 100));
    const one = await settled();
    assert.ok(one - before < 64 * KIB, `réservé au fil de la lecture : ${one - before} octets`);
    // Un site inconnu ne réserve rien : sa clé est vérifiée avant.
    const unknown = [];
    for (let i = 0; i < 4; i += 1) {
      unknown.push(new Promise((resolve) => held.push(slow(`/r?k=inconnue&rid=${rid()}`, 2 * MIB, 100, resolve))));
    }
    assert.deepEqual(await Promise.all(unknown), [410, 410, 410, 410]);

    // Des morceaux presque entiers, puis bloqués, remplissent la part des envois en gros : la
    // part des traceurs reste libre. Un à la fois, jusqu'au premier refusé : partis ensemble, ils
    // se disputeraient la place, et ceux qui sont refusés en cours de lecture rendraient une part
    // que plus personne ne reprend.
    let bulk = await settled();
    for (let refused = false; !refused;) {
      held.push(slow(`/r?k=${p.public_key}&rid=${rid()}`, 2 * MIB, 2 * MIB - 4 * KIB, () => { refused = true; }));
      // Reçu en entier ou refusé : sur une machine lente, la jauge peut rester immobile entre les deux.
      while (!refused && (await gauge('synalyse_ingest_admitted_bytes')) < bulk + 2 * MIB - 64 * KIB) await new Promise((r) => setTimeout(r, 50));
      bulk = await settled();
    }
    assert.ok(bulk <= budget - FLOOR + 64 * KIB, `les morceaux laissent la part des traceurs : ${bulk} sur ${budget}`);
    // Le morceau refusé demandait ce qu'il a envoyé, plus un pas de lecture (16 Kio) et son adresse.
    assert.ok(bulk >= budget - FLOOR - 2 * MIB - 64 * KIB, `part des envois en gros remplie : ${bulk}`);
    assert.equal((await track(p.public_key, [{ u: 'https://demo.test/part' }])).status, 204, 'les traceurs passent');

    // Des envois publics lents prennent le reste, quelques-uns de plus que la place : budget
    // presque plein. Juste assez de connexions pour rester loin du plafond du palier S (128).
    // Ceux qui arrivent les derniers sont refusés en cours de lecture et rendent leur part :
    // la place qu'ils laissent est reprise juste après.
    const wave = Math.ceil((budget - bulk) / (64 * KIB)) + 8;
    for (let i = 0; i < wave; i += 1) held.push(slow('/i', 64 * KIB, 60 * KIB));
    let full = await settled();
    assert.ok(full >= budget - 1 * MIB, `budget presque rempli : ${full} sur ${budget}`);
    // Le reste, par des envois de plus en plus petits (chacun tient ce qu'il a envoyé plus un pas
    // de 16 Kio), jusqu'à moins de 48 Kio libres : une sonde de 60 Ko ne peut plus tenir, même
    // seule. Avec plus de place, des sondes servies l'une après l'autre passeraient toutes.
    for (let i = 0; i < 20 && budget - full >= 48 * KIB; i += 1) {
      held.push(slow('/i', 64 * KIB, Math.min(60 * KIB, Math.floor((budget - full) / 2))));
      full = await settled();
    }
    assert.ok(budget - full < 48 * KIB, `budget rempli : ${full} sur ${budget}`);
    assert.ok(await gauge('synalyse_ingest_bytes_in_flight') >= full, 'les octets en vol comptent le budget');

    // La place restante ne suffit à aucun envoi de 60 Ko.
    const pad = 'x'.repeat(60 * KIB);
    const probes = await Promise.all(Array.from({ length: 8 }, (_, i) => track(p.public_key, [{ u: `https://demo.test/plein/${i}`, p: { pad } }])));
    const refused = probes.find((r) => r.status === 503);
    assert.ok(refused, `statuts : ${probes.map((r) => r.status)}`);
    assert.deepEqual([...new Set(probes.map((r) => r.status))].filter((s) => s !== 503 && s !== 204), []);
    assert.equal(refused.headers.get('retry-after'), '5');
    assert.equal(refused.headers.get('access-control-allow-origin'), '*');
    assert.equal(refused.headers.get('access-control-expose-headers'), 'retry-after');
    assert.equal((await refused.json()).error.code, 'unavailable');
  } finally {
    for (const req of held) req.destroy();
  }
  // Les envois interrompus rendent leur place.
  let freed = Infinity;
  for (let i = 0; i < 50 && freed > 1 * MIB; i += 1) {
    await new Promise((r) => setTimeout(r, 100));
    freed = await gauge('synalyse_ingest_admitted_bytes');
  }
  assert.ok(freed <= 1 * MIB, `budget rendu : ${freed}`);
  assert.equal((await track(p.public_key, [{ u: 'https://demo.test/reprise' }])).status, 204);
});
