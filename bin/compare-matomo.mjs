#!/usr/bin/env node
// Compare les rapports d’un site dans Matomo et dans Synalyse pour une période fixe, par des
// requêtes de lecture seulement. Variables et mode d’emploi : README, « Comparer les deux collectes ».
import { parseArgs } from 'node:util';

const USAGE = 'Usage : node bin/compare-matomo.mjs <id du site> <AAAA-MM-JJ> <AAAA-MM-JJ> [--sans <AAAA-MM-JJ>[,…]] [--json]';
const DAY = 86_400_000;
/** Lignes demandées par rapport : le plafond de Synalyse. */
const LIMIT = 500;
const TOP_PAGES = 10;
const CHANNELS = {
  direct: 'Entrées directes', search: 'Moteurs de recherche', website: 'Sites web',
  social: 'Réseaux sociaux', campaign: 'Campagnes', ai: 'Assistants IA',
};
/** Mesures quotidiennes : nom, rapport, champ. */
const MEASURES = [
  ['visites', 'visits', 'nb_visits'], ['visiteurs_uniques', 'visits', 'nb_uniq_visitors'],
  ['pages_vues', 'pages', 'nb_pageviews'], ['actions', 'visits', 'nb_actions'],
];
const LABELS = {
  visites: 'Visites', visiteurs_uniques: 'Visiteurs uniques (somme des jours)', pages_vues: 'Pages vues', actions: 'Actions',
};

const formatDate = (ms) => new Date(ms).toISOString().slice(0, 10);
function date(text) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(text ?? '')) return NaN;
  const value = Date.parse(`${text}T00:00:00Z`);
  return Number.isFinite(value) && formatDate(value) === text ? value : NaN;
}

/** Suites de jours gardés : sans les jours écartés, un rapport de période se lit sur chacune. */
function runs(days) {
  const result = [];
  for (const day of days) {
    const last = result.at(-1);
    if (last && date(day) - date(last.to) === DAY) last.to = day;
    else result.push({ from: day, to: day });
  }
  return result;
}

/** Métrique d’une ligne : zéro pour un jour sans visite, null si la source ne la fournit pas. */
function metric(row, field) {
  if (!row || Array.isArray(row) || Object.keys(row).length === 0) return 0;
  if (row[field] === undefined) return null;
  const value = Number(row[field]);
  if (!Number.isFinite(value)) throw new Error(`Métrique invalide (${field}).`);
  return value;
}
/** Somme ; null si un terme n’est pas fourni. */
const sum = (values) => values.reduce((total, value) => (total === null || value === null ? null : total + value), 0);

/** Canal d’une ligne de sources : le segment, commun aux deux, plutôt que le libellé traduit. */
function channelOf(row) {
  const key = String(row.segment ?? '').split('==')[1] ?? String(row.label ?? '');
  return /^ai\b/.test(key) ? 'ai' : key;
}

/** Chemin d’une page sans ses paramètres. Matomo donne l’adresse entière (`url`) dans un rapport à
 *  plat, ou un libellé où « /index » tient lieu de barre finale ; Synalyse donne le chemin. */
function pathOf(row) {
  let path = row.url === undefined ? String(row.label ?? '').replace(/(^|\/)index$/, '$1') : String(row.url);
  try { path = new URL(path, 'https://site.invalid').pathname; } catch { /* libellé libre, gardé tel quel */ }
  try { path = decodeURI(path); } catch { /* séquence invalide, gardée telle quelle */ }
  return path.length > 1 ? path.replace(/\/+$/, '') : path || '/';
}

async function read(prefix, site, from, to, kept) {
  const raw = process.env[`${prefix}_URL`];
  const token = process.env[`${prefix}_TOKEN`];
  if (!raw || !token) throw new Error(`Renseignez ${prefix}_URL et ${prefix}_TOKEN.`);
  const url = URL.canParse(raw) ? new URL(raw) : null;
  if (!url || !['https:', 'http:'].includes(url.protocol) || url.username || url.password || url.search || url.hash) {
    throw new Error(`Adresse ${prefix}_URL invalide.`);
  }
  url.pathname = url.pathname.replace(/\/?$/, '/index.php');
  // Le jeton part dans le corps, jamais dans l’adresse : elle finit dans les journaux.
  async function report(method, period, range, extra = {}) {
    const result = await fetch(url, {
      method: 'POST', redirect: 'error', signal: AbortSignal.timeout(20_000),
      body: new URLSearchParams({ module: 'API', format: 'JSON', token_auth: token, method, idSite: site, period, date: range, ...extra }),
    }).catch(() => { throw new Error(`${prefix} ne répond pas à ${method}.`); });
    if (!result.ok) throw new Error(`${prefix} refuse ${method} (HTTP ${result.status}).`);
    const data = await result.json().catch(() => { throw new Error(`${prefix} renvoie un rapport illisible.`); });
    if (!data || typeof data !== 'object' || data.result === 'error') throw new Error(`${prefix} refuse ${method}.`);
    return data;
  }
  const truncated = new Set();
  /** Additionne les lignes d’un rapport de période sur les suites de jours gardés. */
  async function ranking(method, field, keyOf, extra = {}) {
    const totals = new Map();
    for (const run of kept) {
      const rows = await report(method, 'range', `${run.from},${run.to}`, { filter_limit: String(LIMIT), ...extra });
      if (!Array.isArray(rows)) throw new Error(`${prefix} renvoie un rapport illisible (${method}).`);
      if (rows.length >= LIMIT) truncated.add(method);
      for (const row of rows) {
        const key = keyOf(row);
        totals.set(key, (totals.get(key) ?? 0) + (metric(row, field) ?? 0));
      }
    }
    return totals;
  }
  const series = `${from},${to}`;
  const [visits, pages, channels, paths, events] = await Promise.all([
    report('VisitsSummary.get', 'day', series), report('Actions.get', 'day', series),
    ranking('Referrers.getReferrerType', 'nb_visits', channelOf),
    ranking('Actions.getPageUrls', 'nb_hits', pathOf, { flat: '1' }),
    ranking('Events.getAction', 'nb_events', (row) => String(row.label)),
  ]);
  return { visits, pages, channels, paths, events, truncated };
}

const percent = (value) => `${(value * 100).toFixed(1)} %`;
const compare = (label, { matomo, synalyse }, heading = 'mesure') => ({
  [heading]: label, Matomo: matomo ?? 'non fourni', Synalyse: synalyse ?? 'non fourni',
  écart: matomo === null || synalyse === null ? '—' : synalyse - matomo,
  'écart relatif': matomo && synalyse !== null ? percent((synalyse - matomo) / matomo) : '—',
});

/** Les deux valeurs d’une clé, dans l’ordre des plus gros totaux de Matomo puis de Synalyse. */
function pairs(reference, candidate) {
  const value = (key) => ({ matomo: reference.get(key) ?? 0, synalyse: candidate.get(key) ?? 0 });
  return [...new Set([...reference.keys(), ...candidate.keys()])]
    .map((key) => [key, value(key)])
    .sort(([a, x], [b, y]) => y.matomo - x.matomo || y.synalyse - x.synalyse || a.localeCompare(b));
}

async function main() {
  let options;
  try {
    options = parseArgs({ allowPositionals: true, options: { sans: { type: 'string', multiple: true, default: [] }, json: { type: 'boolean', default: false } } });
  } catch { throw new Error(USAGE); }
  const [site, from, to, ...rest] = options.positionals;
  const start = date(from), end = date(to);
  if (rest.length || !/^[1-9]\d*$/.test(site ?? '') || !Number.isFinite(start + end) || end < start || end - start > 800 * DAY) {
    throw new Error(USAGE);
  }
  const excluded = new Set(options.values.sans.flatMap((list) => list.split(',')).filter(Boolean));
  for (const day of excluded) {
    if (!(date(day) >= start && date(day) <= end)) throw new Error(`Jour à écarter hors de la période : ${day}.`);
  }
  const days = [];
  for (let ms = start; ms <= end; ms += DAY) if (!excluded.has(formatDate(ms))) days.push(formatDate(ms));
  if (!days.length) throw new Error('Tous les jours de la période sont écartés.');

  const kept = runs(days);
  const [reference, candidate] = await Promise.all([read('MATOMO', site, from, to, kept), read('SYNALYSE', site, from, to, kept)]);
  const daily = Object.fromEntries(days.map((day) => [day, Object.fromEntries(MEASURES.map(([name, report, field]) => [name, {
    matomo: metric(reference[report][day], field), synalyse: metric(candidate[report][day], field),
  }]))]));
  const totals = Object.fromEntries(MEASURES.map(([name]) => [name, {
    matomo: sum(days.map((day) => daily[day][name].matomo)), synalyse: sum(days.map((day) => daily[day][name].synalyse)),
  }]));
  // Un site mesuré sans bandeau ne donne pas ses sources : « non fourni », pas zéro.
  const sourced = candidate.channels.size > 0 || !totals.visites.synalyse;
  const channels = pairs(reference.channels, candidate.channels)
    .map(([key, { matomo, synalyse }]) => [key, { matomo, synalyse: sourced ? synalyse : null }]);

  // Totaux seulement : ni chemin de page, ni nom d’événement.
  if (options.values.json) {
    const all = (map) => sum([...map.values()]);
    console.log(JSON.stringify({
      site: Number(site), du: from, au: to, jours: days.length, jours_ecartes: [...excluded].sort(), totaux: totals,
      sources: Object.fromEntries(channels), evenements: { matomo: all(reference.events), synalyse: all(candidate.events) },
      par_jour: daily,
    }, null, 2));
    return;
  }

  console.log(`Site ${site}, du ${from} au ${to} : ${days.length} jour(s) comparé(s)${excluded.size ? `, sans ${[...excluded].sort().join(', ')}` : ''}.`);
  console.table(MEASURES.map(([name]) => compare(LABELS[name], totals[name])));

  console.log('Visites par source');
  const visits = { matomo: sum(channels.map(([, v]) => v.matomo)), synalyse: sum(channels.map(([, v]) => v.synalyse)) };
  if (!sourced) console.log('Synalyse ne les donne pas : site mesuré sans bandeau. Ses pages et événements sont arrondis à la dizaine ; seuls les totaux se comparent.');
  else console.table(channels.map(([key, value]) => {
    const share = (side) => (visits[side] ? value[side] / visits[side] : 0);
    return {
      source: CHANNELS[key] ?? key, Matomo: value.matomo, Synalyse: value.synalyse, écart: value.synalyse - value.matomo,
      'part Matomo': percent(share('matomo')), 'part Synalyse': percent(share('synalyse')),
      'écart de part': `${((share('synalyse') - share('matomo')) * 100).toFixed(1)} pt`,
    };
  }));

  console.log(`Pages vues par chemin (les ${TOP_PAGES} premières de chaque source)`);
  const first = (map) => pairs(map, new Map()).slice(0, TOP_PAGES).map(([key]) => key);
  const top = new Set([...first(reference.paths), ...first(candidate.paths)]);
  console.table(pairs(reference.paths, candidate.paths).filter(([key]) => top.has(key)).map(([key, value]) => compare(key, value, 'page')));

  console.log('Par jour');
  console.table(days.map((day) => ({
    jour: day,
    ...Object.fromEntries(MEASURES.flatMap(([name]) => {
      const label = name.replace('_', ' ');
      return [[`${label} Matomo`, daily[day][name].matomo ?? '—'], [`${label} Synalyse`, daily[day][name].synalyse ?? '—']];
    })),
  })));

  const events = pairs(reference.events, candidate.events);
  if (events.length) {
    console.log('Événements suivis');
    console.table(events.map(([key, value]) => compare(key, value, 'événement')));
  }
  for (const [name, { truncated }] of [['Matomo', reference], ['Synalyse', candidate]]) {
    for (const method of truncated) console.log(`Attention : ${name} a rendu ${LIMIT} lignes à ${method}, son plafond ; les suivantes manquent.`);
  }
}

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
