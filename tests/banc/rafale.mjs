// Banc de débit de bout en bout du rédacteur (architecture § 5.4) : une rafale du traceur, puis une
// rafale d'import, contre le serveur de développement. Le débit est mesuré de bout en bout : du
// premier envoi à la dernière ligne écrite dans `events`, lue en base.
//
//   node tests/banc/rafale.mjs [--evenements 30000] [--paralleles 32] [--imports 10] [--visiteurs melanges|groupes]
//
// Le débit de bout en bout est borné par ce client (une requête attendue à la fois par envoi
// parallèle). Le débit propre au rédacteur se lit dans ses compteurs (/metrics) : événements
// écrits par seconde passée en transaction d'écriture, quelle que soit la cadence des envois.
//
// Rafale du traceur : des visiteurs distincts (agent différent, même adresse), dont 30 % ne font
// qu'un événement ; les autres en font de 2 à 12, envoyés par 1 à 4 dans des requêtes successives.
// Rafale d'import : `--imports` appels de 5 000 événements, deux clients à la fois (le serveur
// les écrit un par un ; un 503 est rejoué après son Retry-After). Visiteurs « melanges » (défaut) :
// 700 visiteurs dont les événements alternent, si bien que chaque transaction de 1 000 retouche
// les mêmes visites (le pire cas) ; « groupes » : sept événements consécutifs par visiteur.
// Lecture de la base par SYNALYSE_TEST_PSQL (comme bin/dev test), réponses et pertes comptées.

import { spawn } from 'node:child_process';
import { API, BASE, call, login, newProject } from '../helpers.mjs';

const args = Object.fromEntries(
  process.argv.slice(2).reduce((pairs, arg, i, all) => (arg.startsWith('--') ? [...pairs, [arg.slice(2), all[i + 1]]] : pairs), []),
);
const EVENTS = Number(args.evenements ?? 30_000);
const PARALLEL = Number(args.paralleles ?? 32);
const IMPORTS = Number(args.imports ?? 10);
const GROUPED = args.visiteurs === 'groupes';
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

const count = async (project) => Number(await sql(`SELECT count(*) FROM events WHERE project_id = ${project}`));

/** Attend que `expected` événements soient écrits, ou que le compte cesse d'avancer 3 s. */
async function written(project, expected) {
  let last = -1, still = Date.now();
  for (;;) {
    const n = await count(project);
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
      i % 3 === 2 ? { t: 'event', n: 'Ajout au panier', u: `https://banc.test/p/${i}`, p: { sku: `s${i}` } }
        : { u: `https://banc.test/p/${visitor % 200}/${i}`, r: i === 0 ? 'https://www.google.com/' : undefined, ti: `Page ${i}` });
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
  const worker = async () => {
    while (next < plan.requests.length) {
      const chain = plan.requests[next++];
      for (const { ua, e } of chain) {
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

async function imports(cookie, project, calls) {
  const statuses = {};
  let accepted = 0, next = 0;
  const base = Date.now() - 3_600_000;
  const worker = async () => {
    while (next < calls) {
      const call_ = next++;
      const events = Array.from({ length: 5000 }, (_, i) => ({
        ts: base + call_ * 5000 + i,
        visitor: GROUPED ? `imp-${call_}-${Math.floor(i / 7)}` : `imp-${call_}-${i % 700}`,
        ua: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Safari/605.1.15',
        u: `https://banc.test/import/${i % 50}`,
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
const live = await newProject(cookie, { name: `Banc direct ${Date.now()}`, domains: [] });
const plan = visits(EVENTS);
const lostBefore = await metrics();
const liveBefore = await writer('live');
const t0 = Date.now();
const statuses = await burst(live.public_key, plan);
const sent = Date.now();
const done = await written(live.id, plan.events);
const lostAfter = await metrics();
const liveAfter = await writer('live');
const lost = Object.fromEntries(Object.keys(lostAfter).map((k) => [k, lostAfter[k] - (lostBefore[k] ?? 0)]).filter(([, v]) => v));
const seconds = (done.at - t0) / 1000;
console.log(`traceur : ${plan.events} événements, ${plan.visitors} visiteurs (${plan.single} à un seul événement), ${PARALLEL} envois parallèles`);
console.log(`  réponses ${JSON.stringify(statuses)} ; envoi ${((sent - t0) / 1000).toFixed(1)} s ; écrits ${done.n} en ${seconds.toFixed(1)} s : ${Math.round(done.n / seconds)} événements/s ; pertes ${JSON.stringify(lost)}${writerRate(liveBefore, liveAfter)}`);

if (IMPORTS > 0) {
  const target = await newProject(cookie, { name: `Banc import ${Date.now()}`, domains: [] });
  const importBefore = await writer('import');
  const i0 = Date.now();
  const result = await imports(cookie, target.id, IMPORTS);
  const iseconds = (Date.now() - i0) / 1000;
  const n = await count(target.id);
  const importAfter = await writer('import');
  console.log(`import : ${IMPORTS} appels de 5 000, deux à la fois, visiteurs ${GROUPED ? 'groupés' : 'mélangés'} ; réponses ${JSON.stringify(result.statuses)} ; acceptés ${result.accepted}, écrits ${n} en ${iseconds.toFixed(1)} s : ${Math.round(n / iseconds)} événements/s${writerRate(importBefore, importAfter)}`);
}
