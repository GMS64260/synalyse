// Banc de débit de bout en bout du rédacteur (architecture § 5.4) : une rafale du traceur, puis une
// rafale d'import, contre le serveur de développement. Le débit est mesuré de bout en bout : du
// premier envoi à la dernière ligne écrite dans `events`, lue en base.
//
//   node tests/banc/rafale.mjs [--evenements 30000] [--paralleles 32] [--imports 10] [--visiteurs melanges|groupes]
//                              [--reference] [--strict] [--debit 2000] [--projet <id>]
//
// Le débit de bout en bout est borné par ce client (une requête attendue à la fois par envoi
// parallèle). Le débit propre au rédacteur se lit dans ses compteurs (/metrics) : événements
// écrits par seconde passée en transaction d'écriture, quelle que soit la cadence des envois.
//
// Rafale du traceur : des visiteurs distincts (agent différent, même adresse), dont 30 % ne font
// qu'un événement ; les autres en font de 2 à 12, envoyés par 1 à 4 dans des requêtes successives.
// Rafale d'import : `--imports` appels de 5 000 événements, deux clients à la fois (le serveur
// les écrit un par un ; un 503 est rejoué après son Retry-After). Visiteurs « melanges » (défaut) :
// 700 visiteurs dont les événements alternent, si bien que chaque tranche retouche les mêmes
// visites (le pire cas) ; « groupes » : sept événements consécutifs par visiteur.
// Lecture de la base par SYNALYSE_TEST_PSQL (comme bin/dev test), réponses et pertes comptées.
//
// --reference (tâche « petit », architecture § 2.2) : charge de référence plutôt que mesure de
// débit. Traceur cadencé (--debit, 2 000 événements par seconde par défaut, bien au-delà d'un site
// du palier S), imports et morceaux d'enregistrement en même temps ; vingt appels d'import de
// 1 000 événements à 1,5 Kio de propriétés chacun ; puis des lectures de statistiques, cinq à la fois.
// --strict (ou SYNALYSE_BANC_STRICT=1) : sortie en erreur sur une réponse inattendue (un 503
// d'import est rejoué), une perte comptée, un événement envoyé et non écrit, ou un tour de lectures
// de plus de 5 s.
//
// --projet <id> (étape 5a-4c, tests/volume) : traceur et imports écrivent dans ce projet existant,
// sur son premier domaine, au lieu de deux projets neufs. Chaque index d'`events` commence par
// `project_id` : un projet neuf écrit dans un sous-arbre neuf, petit et chaud, alors que le projet
// d'une base remplie écrit au milieu de ses index pleins. Les événements écrits se comptent alors
// depuis le début du banc (les imports sont datés d'une heure plus tôt).

import { spawn } from 'node:child_process';
import { gzipSync } from 'node:zlib';
import { API, BASE, BROWSER, call, dayIn, login, newProject } from '../helpers.mjs';

const args = Object.fromEntries(
  process.argv.slice(2).reduce((pairs, arg, i, all) => (arg.startsWith('--') ? [...pairs, [arg.slice(2), all[i + 1]]] : pairs), []),
);
const EVENTS = Number(args.evenements ?? 30_000);
const PARALLEL = Number(args.paralleles ?? 32);
const IMPORTS = Number(args.imports ?? ('reference' in args ? 20 : 10));
const GROUPED = args.visiteurs === 'groupes';
const REFERENCE = 'reference' in args;
const STRICT = 'strict' in args || process.env.SYNALYSE_BANC_STRICT === '1';
/** Débit du traceur en charge de référence (événements par seconde) ; sans cadence sinon : un
 * envoi plus rapide que le rédacteur remplit la file, qui refuse alors par 503, par conception. */
const RATE = Number(args.debit ?? (REFERENCE ? 2000 : 0));
/** Événements par appel d'import : moins en charge de référence, leurs propriétés pèsent
 * (environ 5 Kio en mémoire chacun, contre 12 Mio pour un appel). */
const PER_CALL = REFERENCE ? 1000 : 5000;
const EXISTING = args.projet === undefined ? null : Number(args.projet);
if (EXISTING !== null && !(Number.isInteger(EXISTING) && EXISTING > 0)) {
  console.error('--projet : identifiant de projet attendu');
  process.exit(2);
}
/** Écrits comptés depuis cet instant (secondes Unix) : les imports sont datés d'une heure avant. */
const SINCE = Math.floor(Date.now() / 1000) - 7200;
let HOST = 'banc.test';
const failures = [];
const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
if (!PSQL) {
  console.error('SYNALYSE_TEST_PSQL requis (lancer par bin/dev banc)');
  process.exit(2);
}

function sql(text) {
  return new Promise((resolve, reject) => {
    const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-qAt', '-c', text], { stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '', err = '';
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.on('close', (code) => (code === 0 ? resolve(out.trim()) : reject(new Error(err))));
  });
}

/** Événements écrits du traceur (`live`) ou des imports. Dans un projet existant, que traceur et
 * imports partagent : depuis le début du banc, distingués par leurs chemins (/p/…, /import/…). */
const baseline = new Map();
const rawCount = async (project, kind) => Number(await sql(`SELECT count(*) FROM events WHERE project_id = ${project}${EXISTING === null ? ''
  : ` AND ts >= to_timestamp(${SINCE}) AND path LIKE '${kind === 'live' ? '/p/' : '/import/'}%'`}`));
const count = async (project, kind) => (await rawCount(project, kind)) - (baseline.get(kind) ?? 0);

/** Attend que `expected` événements soient écrits, ou que le compte cesse d'avancer 3 s. */
async function written(project, expected) {
  let last = -1, still = Date.now();
  for (;;) {
    const n = await count(project, 'live');
    if (n >= expected) return { n, at: Date.now() };
    if (n !== last) { last = n; still = Date.now(); }
    if (Date.now() - still > 3000) return { n, at: still };
    await new Promise((r) => setTimeout(r, 100));
  }
}

async function metrics() {
  const url = process.env.SYNALYSE_TEST_METRICS;
  if (!url) return {};
  const text = await (await fetch(`${url}/metrics`)).text();
  const lost = {};
  for (const line of text.split('\n')) {
    const m = line.match(/^synalyse_ingest_lost_total\{reason="([a-z_]+)"\} (\d+)/);
    if (m) lost[m[1]] = Number(m[2]);
  }
  return lost;
}

/** Compteurs du rédacteur pour une file : transactions, secondes d'écriture, événements écrits. */
async function writer(queue) {
  const url = process.env.SYNALYSE_TEST_METRICS;
  if (!url) return null;
  const text = await (await fetch(`${url}/metrics`)).text();
  const value = (line) => Number(text.split('\n').find((l) => l.startsWith(`${line} `))?.split(' ')[1] ?? NaN);
  return {
    writes: value(`synalyse_ingest_writes_total{queue="${queue}"}`),
    seconds: value(`synalyse_ingest_write_seconds_total{queue="${queue}"}`),
    events: value(`synalyse_events_written_total{source="${queue}"}`),
  };
}

/** Débit propre au rédacteur entre deux relevés. */
function writerRate(before, after) {
  if (!before || !after) return '';
  const [writes, seconds, events] = [after.writes - before.writes, after.seconds - before.seconds, after.events - before.events];
  return ` ; rédacteur : ${writes} transactions, ${seconds.toFixed(2)} s d'écriture, ${Math.round(events / seconds)} événements/s d'écriture, ${Math.round(events / writes)} par transaction`;
}

/** Visites du traceur : la liste des requêtes à envoyer, dans l'ordre de chaque visiteur. */
function visits(total) {
  const requests = [];
  let events = 0, visitor = 0, single = 0;
  while (events < total) {
    visitor += 1;
    const ua = `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/${100 + (visitor % 40)}.0.${visitor}.0 Safari/537.36`;
    const n = Math.random() < 0.3 ? 1 : 2 + Math.floor(Math.random() * 11);
    if (n === 1) single += 1;
    const pages = Array.from({ length: Math.min(n, total - events) }, (_, i) =>
      i % 3 === 2 ? { t: 'event', n: 'Ajout au panier', u: `https://${HOST}/p/${i}`, p: { sku: `s${i}` } }
        : { u: `https://${HOST}/p/${visitor % 200}/${i}`, r: i === 0 ? 'https://www.google.com/' : undefined, ti: `Page ${i}` });
    const chain = [];
    for (let i = 0; i < pages.length;) {
      const size = 1 + Math.floor(Math.random() * 4);
      chain.push({ ua, e: pages.slice(i, i + size) });
      i += size;
    }
    requests.push(chain);
    events += pages.length;
  }
  return { requests, events, visitors: visitor, single };
}

async function burst(key, plan) {
  const statuses = {};
  let next = 0;
  let dispatched = 0;
  const start = Date.now();
  const worker = async () => {
    while (next < plan.requests.length) {
      const chain = plan.requests[next++];
      for (const { ua, e } of chain) {
        // Cadencé en charge de référence : chaque envoi part à son heure, au débit fixé.
        if (RATE) {
          const due = start + (dispatched / RATE) * 1000;
          dispatched += e.length;
          if (due > Date.now()) await new Promise((r) => setTimeout(r, due - Date.now()));
        }
        const res = await fetch(`${BASE}/i`, {
          method: 'POST',
          headers: { 'content-type': 'text/plain;charset=UTF-8', 'user-agent': ua },
          body: JSON.stringify({ k: key, sw: 1440, l: 'fr-FR', e }),
        });
        await res.arrayBuffer();
        statuses[res.status] = (statuses[res.status] ?? 0) + 1;
      }
    }
  };
  await Promise.all(Array.from({ length: PARALLEL }, worker));
  return statuses;
}

/** Propriétés d'environ 1,5 Kio : 20 valeurs de 60 caractères. */
function heavyProps(i) {
  return Object.fromEntries(Array.from({ length: 20 }, (_, k) => [`champ_${k}`, `${i}-${k}-`.padEnd(60, 'v')]));
}

/** Morceaux d'enregistrement compressés (environ 300 Kio de rrweb chacun), deux envois à la fois. */
async function recordings(key, chunks) {
  const statuses = {};
  let next = 0;
  const text = 'texte de la page '.repeat(18_000);
  const worker = async () => {
    while (next < chunks) {
      const n = next++;
      const start = Date.now() - 60_000 + n * 1000;
      const events = [
        { type: 4, timestamp: start, data: { href: `https://${HOST}/enregistre`, width: 1280, height: 720 } },
        { type: 2, timestamp: start + 10, data: { node: { type: 3, id: 1, textContent: `${n} ${text}` }, initialOffset: { left: 0, top: 0 } } },
      ];
      const body = gzipSync(JSON.stringify({ d: `banc-enregistre-${n % 5}`, e: events }));
      const res = await fetch(`${BASE}/r?k=${encodeURIComponent(key)}&rid=${String(n % 5).padStart(32, 'b')}&z=1`, {
        method: 'POST',
        headers: { 'content-type': 'text/plain', 'user-agent': BROWSER },
        body,
      });
      await res.arrayBuffer();
      statuses[res.status] = (statuses[res.status] ?? 0) + 1;
    }
  };
  await Promise.all([worker(), worker()]);
  return statuses;
}

/** Lectures de statistiques du jour, `parallel` à la fois, `rounds` fois. Durée de chaque tour en
 * secondes. Le premier tour suit de quelques secondes les événements écrits pour le jour, avant que
 * l'autovacuum ne les ait analysés : PostgreSQL croit alors le jour presque vide. Les rapports
 * écartent pour cela les boucles imbriquées (`report_transaction`, src/api/stats.rs) ; sans quoi la
 * répartition par page prenait 25 s par tour dans une petite base, 77 s dans une base d'un million. */
async function reads(cookie, project, parallel, rounds) {
  const statuses = {};
  const durations = [];
  const day = dayIn('Europe/Paris');
  const range = `from=${day}&to=${day}`;
  const paths = ['stats/summary?', 'stats/breakdown?dim=page&', 'stats/breakdown?dim=entry&', 'stats/breakdown?dim=browser&', 'stats/breakdown?dim=referrer&'].map((p) => `${p}${range}`);
  for (let round = 0; round < rounds; round += 1) {
    const t0 = Date.now();
    // Une lecture sans en-têtes au bout de 300 s (délai de fetch) compte comme une réponse
    // manquante, au lieu d'arrêter le banc avant ses relevés.
    const ask = (i) => call('GET', `${API}/projects/${project}/${paths[i % paths.length]}`, { cookie }).catch((e) => ({ status: `sans réponse (${e.cause?.code ?? e.message})` }));
    const answers = await Promise.all(Array.from({ length: parallel }, (_, i) => ask(i)));
    durations.push(((Date.now() - t0) / 1000).toFixed(1));
    for (const r of answers) statuses[r.status] = (statuses[r.status] ?? 0) + 1;
  }
  return { statuses, durations };
}

/** En mode strict, note un écart à la règle. */
function expect(ok, message) {
  if (!ok) failures.push(message);
}

async function imports(cookie, project, calls) {
  const statuses = {};
  let accepted = 0, next = 0;
  const base = Date.now() - 3_600_000;
  const worker = async () => {
    while (next < calls) {
      const call_ = next++;
      const events = Array.from({ length: PER_CALL }, (_, i) => ({
        ts: base + call_ * PER_CALL + i,
        visitor: GROUPED ? `imp-${call_}-${Math.floor(i / 7)}` : `imp-${call_}-${i % 700}`,
        ua: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15',
        u: `https://${HOST}/import/${i % 50}`,
        ...(REFERENCE ? { t: 'event', n: 'Commande', p: heavyProps(i) } : {}),
      }));
      // Un import s'écrit à la fois : 503 si le tour ne vient pas, l'appel est alors rejoué.
      let res;
      for (;;) {
        res = await call('POST', `${API}/projects/${project}/import`, { cookie, body: { events } });
        statuses[res.status] = (statuses[res.status] ?? 0) + 1;
        if (res.status !== 503) break;
        await new Promise((r) => setTimeout(r, Number(res.headers.get('retry-after') ?? 1) * 1000));
      }
      accepted += res.body?.accepted ?? 0;
    }
  };
  await Promise.all([worker(), worker()]);
  return { statuses, accepted };
}

const cookie = await login();
let live;
if (EXISTING === null) {
  live = await newProject(cookie, { name: `Banc direct ${Date.now()}`, domains: [] });
} else {
  const found = await call('GET', `${API}/projects/${EXISTING}`, { cookie });
  if (found.status !== 200) {
    console.error(`--projet ${EXISTING} : ${found.status}`);
    process.exit(2);
  }
  live = found.body;
  HOST = live.domains?.[0] ?? HOST;
  for (const kind of ['live', 'import']) baseline.set(kind, await rawCount(live.id, kind));
}
const plan = visits(EVENTS);
const lostBefore = await metrics();
const liveBefore = await writer('live');
let importRun = null;
let recordRun = null;
const target = IMPORTS > 0 ? (EXISTING === null ? await newProject(cookie, { name: `Banc import ${Date.now()}`, domains: [] }) : live) : null;
const importBefore = await writer('import');
if (REFERENCE) {
  const enabled = await call('PATCH', `${API}/projects/${live.id}`, { cookie, body: { recording: { enabled: true } } });
  expect(enabled.status === 200, `enregistrements non activés : ${enabled.status}`);
}
const t0 = Date.now();
// En charge de référence, imports et enregistrements partent avec le traceur.
if (REFERENCE && target) importRun = imports(cookie, target.id, IMPORTS).then((r) => ({ ...r, end: Date.now() }));
if (REFERENCE) recordRun = recordings(live.public_key, 60);
const statuses = await burst(live.public_key, plan);
const sent = Date.now();
const done = await written(live.id, plan.events);
const liveAfter = await writer('live');
const seconds = (done.at - t0) / 1000;
console.log(`traceur : ${plan.events} événements, ${plan.visitors} visiteurs (${plan.single} à un seul événement), ${PARALLEL} envois parallèles${RATE ? `, cadencés à ${RATE} événements/s` : ''}${REFERENCE ? ', en même temps que les imports et les enregistrements' : ''}`);
console.log(`  réponses ${JSON.stringify(statuses)} ; envoi ${((sent - t0) / 1000).toFixed(1)} s ; écrits ${done.n} en ${seconds.toFixed(1)} s : ${Math.round(done.n / seconds)} événements/s${writerRate(liveBefore, liveAfter)}`);
expect(Object.keys(statuses).every((code) => code === '204'), `traceur : réponses ${JSON.stringify(statuses)}`);
expect(done.n === plan.events, `traceur : ${done.n} écrits sur ${plan.events}`);

if (target) {
  const i0 = REFERENCE ? t0 : Date.now();
  const result = await (importRun ?? imports(cookie, target.id, IMPORTS).then((r) => ({ ...r, end: Date.now() })));
  const iseconds = (result.end - i0) / 1000;
  const n = await count(target.id, 'import');
  const importAfter = await writer('import');
  const expected = IMPORTS * PER_CALL;
  console.log(`import : ${IMPORTS} appels de ${PER_CALL}${REFERENCE ? ' (1,5 Kio de propriétés chacun)' : ''}, deux à la fois, visiteurs ${GROUPED ? 'groupés' : 'mélangés'} ; réponses ${JSON.stringify(result.statuses)} ; acceptés ${result.accepted}, écrits ${n} en ${iseconds.toFixed(1)} s : ${Math.round(n / iseconds)} événements/s${writerRate(importBefore, importAfter)}`);
  expect(Object.keys(result.statuses).every((code) => code === '200' || code === '503') && result.statuses['200'] === IMPORTS, `import : réponses ${JSON.stringify(result.statuses)}`);
  expect(result.accepted === expected && n === expected, `import : ${result.accepted} acceptés, ${n} écrits sur ${expected}`);
}
if (recordRun) {
  const recorded = await recordRun;
  console.log(`enregistrements : 60 morceaux d'environ 300 Kio, deux à la fois ; réponses ${JSON.stringify(recorded)}`);
  expect(Object.keys(recorded).every((code) => code === '204'), `enregistrements : réponses ${JSON.stringify(recorded)}`);
}
if (REFERENCE) {
  const r0 = Date.now();
  const { statuses: read, durations } = await reads(cookie, live.id, 5, 4);
  console.log(`lectures : 4 × 5 requêtes de statistiques en parallèle en ${((Date.now() - r0) / 1000).toFixed(1)} s (tours : ${durations.join(', ')} s) ; réponses ${JSON.stringify(read)}`);
  expect(Object.keys(read).every((code) => code === '200'), `lectures : réponses ${JSON.stringify(read)}`);
  expect(durations.every((d) => Number(d) < 5), `lectures : un tour de plus de 5 s (${durations.join(', ')} s)`);
}
const lostAfter = await metrics();
const lost = Object.fromEntries(Object.keys(lostAfter).map((k) => [k, lostAfter[k] - (lostBefore[k] ?? 0)]).filter(([, v]) => v));
console.log(`pertes : ${JSON.stringify(lost)}`);
expect(Object.keys(lost).length === 0, `pertes : ${JSON.stringify(lost)}`);
if (STRICT && failures.length > 0) {
  console.error(`banc strict, en échec :\n- ${failures.join('\n- ')}`);
  process.exit(1);
}
