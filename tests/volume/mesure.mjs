// Mesures du stockage à volume (étape 5a-4c ; architecture § 2.2, § 3.2, § 3.7, § 3.9 et § 13),
// contre un serveur et sa base remplie par tests/volume/remplir.sh :
//
//   node tests/volume/mesure.mjs --projet <id> [--phases tailles,lectures,ingestion,ddl,conservation]
//                                [--sortie target/volume/mesure.json] [--conservation 7] [--debit 100]
//
// - tailles : octets par événement de chaque partition (tas, TOAST, chaque index), propriétés
//   compressées ou non, réglages de compression ;
// - lectures : les écrans d'analyse du projet (résumé, répartitions, filtre de page, temps réel,
//   entonnoir, parcours, rétention, visiteurs, fiche et fil d'une personne, rapport Matomo) sur 7,
//   30, 90 et 365 jours, puis des analyses (docs/analyses.md) des plus simples aux plus lourdes,
//   sans leur cache : première lecture et médiane de trois ;
// - ingestion : banc de référence (tests/banc/rafale.mjs --reference --strict --projet <id>) dans le
//   projet rempli, donc au milieu de ses index pleins, pendant qu'une exploration de 30 jours tourne
//   en boucle sur ce projet (ventilation des pages, entonnoir, parcours, l'un après l'autre, comme un
//   analyste) : journal d'écriture (pg_stat_wal), points de reprise, pages lues hors du cache par
//   index, mises à jour HOT des visites, durée des explorations ;
// - ddl : un mois créé, puis détaché, pendant une requête de 60 s sur events, sous une charge
//   cadencée du traceur dont les latences sont relevées ;
// - conservation : la conservation du projet ramenée à --conservation jours, rattrapage par
//   « synalyse jobs run --now --project <id> retention » répété jusqu'au bout, sous une charge
//   cadencée du traceur (--debit événements par seconde) : durée, lignes par seconde, journal
//   d'écriture, latences de /i. Destructif : la dernière phase à lancer.
//
// Base par SYNALYSE_TEST_PSQL (avec SYNALYSE_TEST_SUPERUSER et SYNALYSE_TEST_DB), serveur par
// SYNALYSE_DEV_URL, ligne de commande du serveur par SYNALYSE_TEST_CLI, comme les tests
// d'intégration. Le compte dev@synalyse.test doit pouvoir administrer le projet. Jamais contre une
// base de production.

import { spawn } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname } from 'node:path';
import { performance } from 'node:perf_hooks';
import { API, BASE, BROWSER, call, dayIn, login, newProject } from '../helpers.mjs';

const args = Object.fromEntries(
  process.argv.slice(2).reduce((pairs, arg, i, all) => (arg.startsWith('--') ? [...pairs, [arg.slice(2), all[i + 1]]] : pairs), []),
);
const PROJECT = Number(args.projet);
const PHASES = (args.phases ?? 'tailles,lectures').split(',').filter(Boolean);
const OUTPUT = args.sortie ?? 'target/volume/mesure.json';
const RETENTION = Number(args.conservation ?? 7);
const RATE = Number(args.debit ?? 100);
const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI?.split(' ').filter(Boolean);
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'postgres';
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
if (!Number.isInteger(PROJECT) || PROJECT <= 0 || !PSQL) {
  console.error('mesure : --projet <id> et SYNALYSE_TEST_PSQL sont requis');
  process.exit(2);
}
const KNOWN = ['tailles', 'lectures', 'ingestion', 'ddl', 'conservation'];
for (const phase of PHASES) {
  if (!KNOWN.includes(phase)) {
    console.error(`mesure : phase inconnue « ${phase} » (${KNOWN.join(', ')})`);
    process.exit(2);
  }
}

function run(command, argv, { input } = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, argv, { stdio: ['pipe', 'pipe', 'pipe'] });
    let out = '';
    let err = '';
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.on('error', reject);
    // En échec, la sortie standard reste jointe à l'erreur (`out`) : les relevés d'un banc strict
    // en échec ne sont pas perdus.
    child.on('close', (code) => (code === 0 ? resolve(out) : reject(Object.assign(new Error(`${command} ${argv.slice(-3).join(' ')} : sortie ${code} ${err.slice(0, 500)}`), { out }))));
    child.stdin.end(input ?? '');
  });
}

/** Lignes d'une requête, colonnes séparées par une tabulation. */
async function sql(text) {
  const out = await run(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-qAt', '-F', '\t', '-v', 'ON_ERROR_STOP=1', '-c', text]);
  return out.split('\n').filter((l) => l.length > 0).map((l) => l.split('\t'));
}

async function cli(argv) {
  if (!CLI) throw new Error('SYNALYSE_TEST_CLI requis pour cette phase');
  return run(CLI[0], [...CLI.slice(1), ...argv]);
}

const mib = (b) => `${(b / 1048576).toFixed(1)} Mio`;
const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const pct = (xs, p) => {
  if (!xs.length) return null;
  const s = [...xs].sort((a, b) => a - b);
  return s[Math.min(s.length - 1, Math.floor((p / 100) * s.length))];
};
const report = { projet: PROJECT, debut: new Date().toISOString(), phases: {} };
const lines = [];
const say = (line) => { lines.push(line); console.log(line); };

const cookie = await login();
const project = (await call('GET', `${API}/projects/${PROJECT}`, { cookie })).body;
if (!project?.id) throw new Error(`projet ${PROJECT} illisible`);
const today = dayIn(project.timezone);
const shift = (day, n) => new Date(Date.parse(`${day}T12:00:00Z`) + n * 86_400_000).toISOString().slice(0, 10);
const yesterday = shift(today, -1);

// ---------------------------------------------------------------------------------------------
async function sizes() {
  const parts = await sql(`SELECT c.relname, pg_relation_size(c.oid), COALESCE(pg_relation_size(c.reltoastrelid), 0),
                                  pg_indexes_size(c.oid), pg_total_relation_size(c.oid)
                             FROM pg_class c
                            WHERE c.relnamespace = 'public'::regnamespace AND c.relkind = 'r'
                              AND c.relname ~ '^(events|sessions)_y[0-9]{4}m[0-9]{2}$' AND pg_relation_size(c.oid) > 0
                            ORDER BY 1`);
  const indexes = await sql(`SELECT c.relname, x.relname, pg_relation_size(i.indexrelid)
                               FROM pg_index i JOIN pg_class c ON c.oid = i.indrelid JOIN pg_class x ON x.oid = i.indexrelid
                              WHERE c.relname ~ '^(events|sessions)_y[0-9]{4}m[0-9]{2}$' AND pg_relation_size(c.oid) > 0
                              ORDER BY 1, 2`);
  const out = [];
  for (const [name, heap, toast, idx, total] of parts) {
    // Lignes d'après le dernier VACUUM ou ANALYZE (exactes après le VACUUM ANALYZE du remplissage),
    // sans relire toute la partition.
    const [[rows]] = await sql(`SELECT GREATEST(reltuples, 0)::bigint FROM pg_class WHERE oid = 'public.${name}'::regclass`);
    const n = Number(rows);
    const own = indexes.filter((r) => r[0] === name).map(([, index, size]) => ({
      index: index.replace(`${name}_`, ''), octets: Number(size), par_ligne: n ? Math.round(Number(size) / n) : null,
    }));
    out.push({ partition: name, lignes: n, tas: Number(heap), toast: Number(toast), index: Number(idx), total: Number(total),
      par_ligne: n ? { tas: Math.round(heap / n), toast: Math.round(toast / n), index: Math.round(idx / n), total: Math.round(total / n) } : null,
      detail_index: own });
  }
  const [settings] = await sql(`SELECT current_setting('default_toast_compression'), current_setting('wal_compression'),
                                       current_setting('shared_buffers'), version(),
                                       (SELECT attcompression::text FROM pg_attribute WHERE attrelid = 'public.events'::regclass AND attname = 'props'),
                                       COALESCE((SELECT array_to_string(c.reloptions, ',') FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
                                                  WHERE i.inhparent = 'public.events'::regclass ORDER BY c.relname DESC LIMIT 1), '')`);
  const byName = await sql(`SELECT name, count(*), round(avg(pg_column_size(props))), round(avg(octet_length(props::text))),
                                   count(*) FILTER (WHERE pg_column_compression(props) IS NOT NULL), round(avg(pg_column_size(e.*))),
                                   count(*) FILTER (WHERE session_id IS NULL)
                              FROM events e WHERE project_id = ${PROJECT} GROUP BY name ORDER BY 2 DESC`);
  const props = byName.map(([name, n, stored, text, compressed, row, sessionless]) => ({
    nom: name, evenements: Number(n), proprietes_stockees: Number(stored || 0), proprietes_texte: Number(text || 0),
    compressees: Number(compressed), ligne: Number(row), sans_visite: Number(sessionless),
  }));
  report.phases.tailles = {
    reglages: { default_toast_compression: settings[0], wal_compression: settings[1], shared_buffers: settings[2], version: settings[3],
      compression_props: settings[4] || '(défaut)', options_derniere_partition: settings[5] },
    partitions: out, proprietes: props,
  };
  say(`## Tailles (${settings[3].split(' ').slice(0, 2).join(' ')}, compression ${settings[0]}, props ${settings[4] || 'défaut'}, WAL ${settings[1]})`);
  for (const p of out.filter((p) => p.lignes > 0)) {
    say(`- ${p.partition} : ${p.lignes} lignes, ${mib(p.total)} (tas ${mib(p.tas)}, TOAST ${mib(p.toast)}, index ${mib(p.index)}) ; `
      + `par ligne ${p.par_ligne.total} o (tas ${p.par_ligne.tas}, ${p.detail_index.map((i) => `${i.index} ${i.par_ligne}`).join(', ')})`);
  }
  const total = props.reduce((s, p) => s + p.evenements, 0);
  const compressed = props.reduce((s, p) => s + p.compressees, 0);
  say(`- projet ${PROJECT} : ${total} événements, ${compressed} propriétés compressées ; `
    + props.slice(0, 6).map((p) => `${p.nom} ${p.ligne} o/ligne`).join(', '));
}

// ---------------------------------------------------------------------------------------------
async function timed(label, method, path, body) {
  const runs = [];
  let status = 0;
  for (let i = 0; i < 3; i++) {
    const t = performance.now();
    const res = await call(method, path, { cookie, body });
    runs.push(performance.now() - t);
    status = res.status;
    if (res.status !== 200) break;
  }
  return { ecran: label, statut: status, premiere_ms: Math.round(runs[0]), mediane_ms: Math.round(median(runs)) };
}

async function reads() {
  const base = `${API}/projects/${PROJECT}`;
  const period = (days) => `from=${shift(yesterday, -(days - 1))}&to=${yesterday}`;
  const out = [];
  for (const days of [7, 30, 90, 365]) {
    out.push(await timed(`résumé ${days} j`, 'GET', `${base}/stats/summary?${period(days)}`));
  }
  out.push(await timed('résumé par heure (veille)', 'GET', `${base}/stats/summary?from=${yesterday}&to=${yesterday}&interval=hour`));
  for (const dim of ['page', 'referrer', 'channel', 'device', 'entry', 'event']) {
    out.push(await timed(`répartition ${dim} 30 j`, 'GET', `${base}/stats/breakdown?${period(30)}&dim=${dim}&limit=10`));
  }
  out.push(await timed('répartition page 90 j', 'GET', `${base}/stats/breakdown?${period(90)}&dim=page&limit=10`));
  out.push(await timed('résumé 30 j filtré par page', 'GET', `${base}/stats/summary?${period(30)}&page=${encodeURIComponent('/tarifs')}`));
  out.push(await timed('temps réel', 'GET', `${base}/stats/realtime`));
  const steps = [{ kind: 'page', match: 'equals', pattern: '/' }, { kind: 'page', match: 'equals', pattern: '/tarifs' },
    { kind: 'event', match: 'equals', pattern: 'Formulaire envoyé' }];
  out.push(await timed('entonnoir 30 j', 'POST', `${base}/funnels/preview?${period(30)}`, { steps }));
  out.push(await timed('parcours 30 j', 'GET', `${base}/paths?${period(30)}`));
  out.push(await timed('rétention 90 j par semaine', 'GET', `${base}/retention?${period(90)}&unit=week`));
  out.push(await timed('rétention 30 j par jour', 'GET', `${base}/retention?${period(30)}&unit=day`));
  out.push(await timed('visiteurs (50)', 'GET', `${base}/visitors?limit=50`));
  const busiest = await sql(`SELECT actor_id FROM events WHERE project_id = ${PROJECT} AND distinct_id IS NOT NULL
                                AND ts >= now() - interval '30 days' GROUP BY actor_id ORDER BY count(*) DESC LIMIT 1`);
  if (busiest.length) {
    out.push(await timed('fiche de la personne la plus active', 'GET', `${base}/visitors/${busiest[0][0]}`));
    out.push(await timed('fil de la personne la plus active (100)', 'GET', `${base}/visitors/${busiest[0][0]}/events?limit=100`));
  }
  const quantity = { on: 'event', key: 'quantite' };
  const quarter = { from: shift(yesterday, -89), to: yesterday };
  const any = { events: ['$pageview'] };
  const funnel = { kind: 'funnel', series: [{ page: '/' }, { page: '/tarifs' }, { events: ['Formulaire envoyé'] }] };
  const analyses = {
    'tout le site, visiteurs': { series: [{ math: 'visitors' }] },
    'trois séries et une formule, comparées': { compare: 'previous', formulas: [{ expr: 'B/A*100' }],
      series: [{ page: '/', math: 'sessions' }, { page: '/tarifs', math: 'sessions' }, { events: ['Formulaire envoyé'], math: 'visitors' }] },
    'pages vues réparties par adresse': { series: [{ events: ['$pageview'] }], breakdown: { by: [{ on: 'page', key: 'path' }], limit: 10 } },
    'visiteurs répartis par navigateur et appareil': { series: [{ math: 'visitors' }],
      breakdown: { by: [{ on: 'session', key: 'browser' }, { on: 'session', key: 'device' }], limit: 25 } },
    'somme d\'une propriété par module': { series: [{ events: ['saisie enregistrée', 'récolte saisie'], math: 'sum', property: quantity }],
      breakdown: { by: [{ on: 'event', key: 'module' }], limit: 10 } },
    'centile 95 d\'une propriété': { series: [{ events: ['saisie enregistrée'], math: 'p95', property: quantity }] },
    'condition sur le titre et la visite': { series: [{ events: ['$pageview'], math: 'visitors' }], where: { match: 'any', groups: [
      { match: 'all', filters: [{ on: 'page', key: 'title', op: 'contains', values: ['tarifs'] }] },
      { match: 'all', filters: [{ on: 'session', key: 'channel', op: 'is', values: ['1'] }] }] } },
    'actifs sur 7 et 30 jours': { series: [{ math: 'active_7d' }, { math: 'active_30d' }] },
    'dix séries réparties': { series: Array.from({ length: 10 }, (_, i) => ({ events: ['$pageview'], math: i % 2 ? 'visitors' : 'total' })),
      breakdown: { by: [{ on: 'page', key: 'path' }], limit: 50 } },
    assiduité: { kind: 'stickiness', series: [{}] },
    'cycle de vie': { kind: 'lifecycle', series: [{}] },
    entonnoir: funnel,
    'entonnoir de 90 jours, réparti et comparé': { ...funnel, period: quarter, compare: 'previous', breakdown: { by: [{ on: 'session', key: 'browser' }], limit: 10 } },
    'entonnoir par personne': { ...funnel, across: 'visitor' },
    'entonnoir de 90 jours, douze étapes fréquentes': { ...funnel, period: quarter, series: Array(12).fill(any) },
    'entonnoir de 90 jours, huit étapes sans ordre': { ...funnel, period: quarter, order: 'any', series: Array(8).fill(any) },
  };
  for (const [label, query] of Object.entries(analyses)) {
    out.push(await timed(`analyse 30 j : ${label}`, 'POST', `${base}/insights/preview?refresh=true`,
      { kind: 'trends', interval: 'day', period: { from: shift(yesterday, -29), to: yesterday }, ...query }));
  }
  out.push(await timed('suite d\'une étape, 90 j', 'POST', `${base}/insights/next?step=A&refresh=true`, { ...funnel, period: quarter }));
  for (const what of ['events', 'properties?on=event', 'values?on=event&key=module']) {
    out.push(await timed(`catalogue ${what}`, 'GET', `${base}/insights/catalog/${what}`));
  }
  // Sans bandeau, le total des événements se compte nom par nom.
  if ((await call('PATCH', base, { cookie, body: { exempt_mode: true } })).status === 200) {
    for (const days of [30, 90]) out.push(await timed(`sans bandeau, résumé ${days} j`, 'GET', `${base}/stats/summary?${period(days)}`));
    out.push(await timed('sans bandeau, analyse 90 j : tous les événements', 'POST', `${base}/insights/preview?refresh=true`,
      { kind: 'trends', interval: 'week', period: { from: shift(yesterday, -89), to: yesterday }, series: [{}] }));
    await call('PATCH', base, { cookie, body: { exempt_mode: false } });
  }
  // Rapport Matomo : site associé et jeton compatible, le temps de la mesure.
  const site = 900_000 + (PROJECT % 100_000);
  const patched = await call('PATCH', base, { cookie, body: { matomo_site_id: site } });
  if (patched.status === 200) {
    const token = await call('POST', `${base}/tokens`, { cookie, body: { name: 'mesure du volume', scope: 'read', matomo_compatible: true } });
    if (token.status === 200 || token.status === 201) {
      for (const date of ['last7', 'last30']) {
        const form = new URLSearchParams({ module: 'API', method: 'VisitsSummary.get', idSite: String(site), period: 'day', date,
          format: 'JSON', token_auth: token.body.token });
        const runs = [];
        let status = 0;
        for (let i = 0; i < 3; i++) {
          const t = performance.now();
          const res = await fetch(`${BASE}/index.php`, { method: 'POST', body: form,
            headers: { 'content-type': 'application/x-www-form-urlencoded', 'user-agent': BROWSER } });
          await res.arrayBuffer();
          runs.push(performance.now() - t);
          status = res.status;
        }
        out.push({ ecran: `Matomo VisitsSummary.get ${date}`, statut: status, premiere_ms: Math.round(runs[0]), mediane_ms: Math.round(median(runs)) });
      }
      await call('DELETE', `${base}/tokens/${token.body.id}`, { cookie });
    }
    await call('PATCH', base, { cookie, body: { matomo_site_id: null } });
  }
  report.phases.lectures = out;
  say('## Lectures (première, médiane de trois)');
  for (const r of out) say(`- ${r.ecran} : ${r.premiere_ms} ms, ${r.mediane_ms} ms${r.statut === 200 ? '' : ` (statut ${r.statut})`}`);
}

// ---------------------------------------------------------------------------------------------
async function counters() {
  const [[walRecords, walFpi, walBytes]] = await sql('SELECT wal_records, wal_fpi, wal_bytes FROM pg_stat_wal');
  const [[ins, upd, hot]] = await sql(`SELECT COALESCE(sum(n_tup_ins) FILTER (WHERE relname ~ '^events_y'), 0),
                                              COALESCE(sum(n_tup_upd) FILTER (WHERE relname ~ '^sessions_y'), 0),
                                              COALESCE(sum(n_tup_hot_upd) FILTER (WHERE relname ~ '^sessions_y'), 0)
                                         FROM pg_stat_user_tables`);
  const [[heapRead, heapHit, idxRead, idxHit]] = await sql(`SELECT COALESCE(sum(heap_blks_read), 0), COALESCE(sum(heap_blks_hit), 0),
                                                                   COALESCE(sum(idx_blks_read), 0), COALESCE(sum(idx_blks_hit), 0)
                                                              FROM pg_statio_user_tables WHERE relname ~ '^(events|sessions)_y'`);
  // Pages d'index lues hors du cache, par index de la table mère (clé primaire, acteur, visite…).
  const byIndex = Object.fromEntries((await sql(`SELECT regexp_replace(s.indexrelname, '^(events|sessions)_y[0-9]{4}m[0-9]{2}_', '\\1:'),
                                                        sum(s.idx_blks_read), sum(s.idx_blks_hit)
                                                   FROM pg_statio_user_indexes s WHERE s.relname ~ '^(events|sessions)_y'
                                                  GROUP BY 1 ORDER BY 1`)).map(([name, read, hit]) => [name, { read: Number(read), hit: Number(hit) }]));
  const [[timed, requested]] = await sql('SELECT num_timed, num_requested FROM pg_stat_checkpointer');
  return { walRecords: Number(walRecords), walFpi: Number(walFpi), walBytes: Number(walBytes), ins: Number(ins), upd: Number(upd),
    hot: Number(hot), heapRead: Number(heapRead), heapHit: Number(heapHit), idxRead: Number(idxRead), idxHit: Number(idxHit), byIndex,
    checkpoints: Number(timed) + Number(requested), requested: Number(requested), at: performance.now() };
}

function delta(a, b) {
  const events = b.ins - a.ins;
  return {
    evenements_ecrits: events, secondes: Math.round((b.at - a.at) / 100) / 10,
    wal_octets: b.walBytes - a.walBytes, wal_par_evenement: events ? Math.round((b.walBytes - a.walBytes) / events) : null,
    images_pleines: b.walFpi - a.walFpi, images_par_evenement: events ? Math.round(((b.walFpi - a.walFpi) / events) * 100) / 100 : null,
    visites_mises_a_jour: b.upd - a.upd, dont_hot: b.hot - a.hot,
    pages_lues_hors_cache: { tas: b.heapRead - a.heapRead, index: b.idxRead - a.idxRead },
    pages_lues_dans_le_cache: { tas: b.heapHit - a.heapHit, index: b.idxHit - a.idxHit },
    index_hors_cache: Object.fromEntries(Object.entries(b.byIndex).map(([name, v]) => [name, v.read - (a.byIndex[name]?.read ?? 0)])
      .filter(([, n]) => n > 0)),
    points_de_reprise: b.checkpoints - a.checkpoints, dont_demandes: b.requested - a.requested,
  };
}

/** Exploration de 30 jours en boucle, une requête à la fois, jusqu'à `stop()`. */
function explorations() {
  const base = `${API}/projects/${PROJECT}`;
  const period = `from=${shift(yesterday, -29)}&to=${yesterday}`;
  const steps = [{ kind: 'page', match: 'equals', pattern: '/' }, { kind: 'page', match: 'equals', pattern: '/tarifs' }];
  const screens = [
    ['répartition page', 'GET', `${base}/stats/breakdown?${period}&dim=page&limit=10`],
    ['entonnoir', 'POST', `${base}/funnels/preview?${period}`, { steps }],
    ['parcours', 'GET', `${base}/paths?${period}`],
  ];
  const done = [];
  let stop = false;
  const loop = (async () => {
    for (let i = 0; !stop; i++) {
      const [label, method, path, body] = screens[i % screens.length];
      const t = performance.now();
      // Une lecture sans réponse, ou une réponse que la description de l'API ne prévoit pas, compte
      // comme une erreur : le banc va à son terme et ses relevés restent.
      const statut = await call(method, path, { cookie, body }).then((res) => res.status, (e) => `erreur (${e.cause?.code ?? e.message.slice(0, 80)})`);
      done.push({ ecran: label, statut, ms: Math.round(performance.now() - t) });
    }
  })();
  return async () => {
    stop = true;
    await loop;
    return done;
  };
}

async function ingestion() {
  const before = await counters();
  const stopReads = explorations();
  const out = await run(process.execPath, ['tests/banc/rafale.mjs', '--reference', '--strict', '--projet', String(PROJECT)])
    .catch((e) => { report.echec = e.message; return e.out || e.message; });
  const reads = await stopReads();
  const after = await counters();
  const byScreen = {};
  for (const r of reads) (byScreen[r.ecran] ??= []).push(r.ms);
  report.phases.ingestion = { ...delta(before, after), banc: out.trim().split('\n').slice(-12),
    explorations: Object.fromEntries(Object.entries(byScreen).map(([k, ms]) => [k, { n: ms.length, mediane_ms: median(ms), max_ms: Math.max(...ms) }])),
    explorations_en_erreur: reads.filter((r) => r.statut !== 200).length };
  const d = report.phases.ingestion;
  say('## Ingestion dans le projet rempli (banc de référence), explorations de 30 jours en même temps');
  say(`- ${d.evenements_ecrits} événements en ${d.secondes} s ; journal ${mib(d.wal_octets)} (${d.wal_par_evenement} o par événement, `
    + `${d.images_par_evenement} image pleine par événement, ${d.points_de_reprise} points de reprise dont ${d.dont_demandes} demandés) ; `
    + `visites mises à jour ${d.visites_mises_a_jour}, dont HOT ${d.dont_hot}`);
  say(`- pages lues hors du cache : tas ${d.pages_lues_hors_cache.tas}, index ${d.pages_lues_hors_cache.index} `
    + `(${Object.entries(d.index_hors_cache).map(([k, v]) => `${k} ${v}`).join(', ')})`);
  say(`- explorations pendant le banc : ${Object.entries(d.explorations).map(([k, v]) => `${k} ×${v.n}, médiane ${v.mediane_ms} ms, max ${v.max_ms} ms`).join(' ; ')}`
    + `${d.explorations_en_erreur ? ` ; ${d.explorations_en_erreur} en erreur` : ''}`);
  for (const line of d.banc) say(`  ${line}`);
  if (report.echec) throw new Error(`banc en échec : ${report.echec.slice(0, 300)}`);
}

// ---------------------------------------------------------------------------------------------
/** Charge cadencée du traceur sur un projet à part : un envoi d'un événement par visiteur, au débit demandé. */
function trackerLoad(key, rate) {
  const latencies = [];
  const statuses = {};
  let stop = false;
  let sent = 0;
  const started = performance.now();
  const loop = (async () => {
    const inflight = new Set();
    while (!stop) {
      const due = Math.floor(((performance.now() - started) / 1000) * rate);
      while (sent < due && inflight.size < 64) {
        const n = sent++;
        const t = performance.now();
        const p = fetch(`${BASE}/i`, {
          method: 'POST',
          headers: { 'content-type': 'text/plain;charset=UTF-8', 'user-agent': `${BROWSER} charge/${n}` },
          body: JSON.stringify({ k: key, sw: 1440, l: 'fr-FR', e: [{ u: `https://site.test/charge/${n % 50}`, ti: 'Charge' }] }),
        }).then(async (res) => {
          await res.arrayBuffer();
          statuses[res.status] = (statuses[res.status] ?? 0) + 1;
          latencies.push(performance.now() - t);
        }, () => { statuses.erreur = (statuses.erreur ?? 0) + 1; }).finally(() => inflight.delete(p));
        inflight.add(p);
      }
      await new Promise((r) => setTimeout(r, 5));
    }
    await Promise.all(inflight);
  })();
  return async () => {
    stop = true;
    await loop;
    return { envois: sent, statuts: statuses, p50_ms: Math.round(pct(latencies, 50)), p99_ms: Math.round(pct(latencies, 99)),
      max_ms: Math.round(Math.max(0, ...latencies)), au_dela_de_1_s: latencies.filter((l) => l > 1000).length };
  };
}

async function loadProject() {
  const p = await newProject(cookie, { name: `Charge ${Date.now()}`, domains: ['site.test'] });
  return p.public_key;
}

async function ddl() {
  const key = await loadProject();
  const stopLoad = trackerLoad(key, RATE);
  await new Promise((r) => setTimeout(r, 2000));
  const long = run(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-qAt', '-c', 'SELECT pg_sleep(60) FROM events LIMIT 1']).catch((e) => e);
  await new Promise((r) => setTimeout(r, 2000));
  const month = '2003-01-01';
  await sql(`INSERT INTO partition_requests (month) VALUES ('${month}') ON CONFLICT (month) DO UPDATE SET requested_at = now()`);
  let t = performance.now();
  const created = await cli(['jobs', 'run', '--now', 'partitions']).catch((e) => `erreur : ${e.message}`);
  const createMs = Math.round(performance.now() - t);
  const [[attached]] = await sql(`SELECT count(*) FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
                                   WHERE c.relname IN ('events_y2003m01', 'sessions_y2003m01') AND NOT i.inhdetachpending`);
  // Puis le retrait du même mois, sa demande vieillie, toujours pendant la requête longue.
  await sql(`UPDATE partition_requests SET requested_at = now() - interval '2 days' WHERE month = '${month}'`);
  t = performance.now();
  const removed = await cli(['jobs', 'run', '--now', 'partitions']).catch((e) => `erreur : ${e.message}`);
  const removeMs = Math.round(performance.now() - t);
  const [[pending]] = await sql(`SELECT count(*) FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
                                  WHERE c.relname IN ('events_y2003m01', 'sessions_y2003m01')`);
  await long;
  // Le passage suivant termine ce que la requête longue a retenu.
  const after = await cli(['jobs', 'run', '--now', 'partitions']).catch((e) => `erreur : ${e.message}`);
  const [[left]] = await sql(`SELECT count(*) FROM pg_class WHERE relname IN ('events_y2003m01', 'sessions_y2003m01')`);
  const load = await stopLoad();
  report.phases.ddl = { creation_ms: createMs, rattachees: Number(attached), retrait_ms: removeMs, encore_rattachees_pendant: Number(pending),
    tables_restantes_apres: Number(left), charge: load, sorties: [created, removed, after].map((s) => s.trim().split('\n').slice(-4)) };
  say('## DDL de partition pendant une requête de 60 s');
  say(`- création et rattachement : ${createMs} ms, ${attached}/2 rattachées ; retrait : ${removeMs} ms, ${pending} table(s) encore `
    + `liée(s) pendant la requête, ${left} restante(s) après ; traceur : ${load.envois} envois, p50 ${load.p50_ms} ms, p99 ${load.p99_ms} ms, `
    + `max ${load.max_ms} ms, ${load.au_dela_de_1_s} au-delà d'1 s, statuts ${JSON.stringify(load.statuts)}`);
}

// ---------------------------------------------------------------------------------------------
async function retention() {
  const counts = async () => (await sql(`SELECT (SELECT count(*) FROM events WHERE project_id = ${PROJECT}),
                                                (SELECT count(*) FROM sessions WHERE project_id = ${PROJECT})`))[0].map(Number);
  const [eventsBefore, sessionsBefore] = await counts();
  const key = await loadProject();
  const patched = await call('PATCH', `${API}/projects/${PROJECT}`, { cookie, body: { audience_retention_days: RETENTION } });
  if (patched.status !== 200) throw new Error(`conservation refusée : ${patched.status}`);
  const stopLoad = trackerLoad(key, RATE);
  const before = await counters();
  const passes = [];
  const started = performance.now();
  for (let i = 0; i < 10_000; i++) {
    const t = performance.now();
    const out = await cli(['jobs', 'run', '--now', '--project', String(PROJECT), 'retention']);
    const ms = performance.now() - t;
    // Une ligne par journée : « journée J archivée », ou « journée J sans visite, N événement(s) purgé(s) ».
    const archived = (out.match(/^retention : projet \d+, journée [0-9-]+ archivée$/gm) ?? []).length;
    const purged = (out.match(/^retention : projet \d+, journée [0-9-]+ sans visite/gm) ?? []).length;
    passes.push({ ms: Math.round(ms), journees: archived + purged });
    if (archived + purged === 0) break;
  }
  // Durée de la boucle des passages seule : les relevés et les comptes qui suivent lisent des tables
  // pleines de lignes mortes (jusqu'à 49 s de plus mesurées à 3 M) et ne sont pas de la conservation.
  const totalMs = performance.now() - started;
  const after = await counters();
  const load = await stopLoad();
  const [eventsAfter, sessionsAfter] = await counts();
  const work = passes.filter((p) => p.journees > 0);
  const rows = eventsBefore - eventsAfter + sessionsBefore - sessionsAfter;
  report.phases.conservation = {
    conservation_jours: RETENTION, evenements: [eventsBefore, eventsAfter], visites: [sessionsBefore, sessionsAfter],
    passages: work.length, journees: work.reduce((s, p) => s + p.journees, 0), duree_s: Math.round(totalMs / 100) / 10,
    // Le serveur attend une minute entre deux passages d'un projet (jobs/mod.rs, YIELD_DELAY) ;
    // --now les enchaîne : la durée réelle d'un rattrapage est donc d'environ une minute par passage.
    duree_serveur_estimee_min: Math.round((work.length * 60 + work.reduce((s, p) => s + p.ms, 0) / 1000) / 6) / 10,
    lignes_par_seconde: Math.round(rows / (totalMs / 1000)), passage_le_plus_long_ms: Math.max(0, ...work.map((p) => p.ms)),
    journal: delta(before, after), charge: load,
  };
  const c = report.phases.conservation;
  say(`## Rattrapage de la conservation (${RETENTION} jours)`);
  say(`- ${eventsBefore - eventsAfter} événements et ${sessionsBefore - sessionsAfter} visites retirés en ${c.duree_s} s `
    + `(${c.lignes_par_seconde} lignes par seconde), ${c.journees} journées en ${c.passages} passages (le plus long ${c.passage_le_plus_long_ms} ms), `
    + `soit environ ${c.duree_serveur_estimee_min} min au rythme du serveur (une minute entre deux passages) ; `
    + `journal ${mib(c.journal.wal_octets)}, ${c.journal.images_pleines} images pleines`);
  say(`- traceur pendant ce temps : ${load.envois} envois, p50 ${load.p50_ms} ms, p99 ${load.p99_ms} ms, max ${load.max_ms} ms, `
    + `${load.au_dela_de_1_s} au-delà d'1 s, statuts ${JSON.stringify(load.statuts)}`);
}

const PHASE = { tailles: sizes, lectures: reads, ingestion, ddl, conservation: retention };
// Les relevés s'écrivent même si une phase échoue : ce sont eux qui disent pourquoi.
try {
  for (const phase of PHASES) await PHASE[phase]();
} finally {
  report.fin = new Date().toISOString();
  mkdirSync(dirname(OUTPUT), { recursive: true });
  writeFileSync(OUTPUT, `${JSON.stringify(report, null, 2)}\n`);
  writeFileSync(OUTPUT.replace(/\.json$/, '.md'), `${lines.join('\n')}\n`);
}
