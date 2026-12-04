#!/usr/bin/env node
// Compare les rapports d’un site pour une période fixe, par deux requêtes de lecture indépendantes.
const [site, from, to] = process.argv.slice(2);
const DAY = 86_400_000;
const formatDate = (ms) => new Date(ms).toISOString().slice(0, 10);
function date(text) {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(text ?? '')) return NaN;
  const value = Date.parse(`${text}T00:00:00Z`);
  return Number.isFinite(value) && formatDate(value) === text ? value : NaN;
}

async function read(prefix) {
  const raw = process.env[`${prefix}_URL`];
  const token = process.env[`${prefix}_TOKEN`];
  if (!raw || !token) throw new Error(`Renseignez ${prefix}_URL et ${prefix}_TOKEN.`);
  const url = new URL(raw);
  if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password || url.search || url.hash) {
    throw new Error(`Adresse ${prefix}_URL invalide.`);
  }
  url.pathname = url.pathname.replace(/\/?$/, '/index.php');
  async function report(method, period, extra = {}) {
    const result = await fetch(url, {
      method: 'POST', redirect: 'error', signal: AbortSignal.timeout(20_000),
      body: new URLSearchParams({ module: 'API', format: 'JSON', token_auth: token, method,
        idSite: site, period, date: `${from},${to}`, ...extra }),
    }).catch(() => { throw new Error(`${prefix} ne répond pas à ${method}.`); });
    if (!result.ok) throw new Error(`${prefix} refuse ${method} (HTTP ${result.status}).`);
    const data = await result.json().catch(() => { throw new Error(`${prefix} renvoie un rapport illisible.`); });
    if (!data || typeof data !== 'object' || data.result === 'error') throw new Error(`${prefix} refuse ${method}.`);
    return data;
  }
  const [visits, pages, events] = await Promise.all([
    report('VisitsSummary.get', 'day'), report('Actions.get', 'day'),
    report('Events.getAction', 'range', { filter_limit: '200' }),
  ]);
  if (!Array.isArray(events)) throw new Error(`${prefix} renvoie un rapport d’événements illisible.`);
  return { visits, pages, events: new Map(events.map((row) => [row.label, metric(row, 'nb_events')])) };
}

function metric(row, field) {
  if (!row || Array.isArray(row) || Object.keys(row).length === 0) return 0;
  const value = Number(row[field]);
  if (!Number.isFinite(value)) throw new Error(`Métrique manquante ou invalide (${field}).`);
  return value;
}

const compare = (label, reference, received) => ({
  mesure: label, Matomo: reference, Synalyse: received, écart: received - reference,
  'écart relatif': reference ? `${((received - reference) * 100 / reference).toFixed(1)} %` : '—',
});

async function main() {
  const start = date(from), end = date(to);
  if (!/^[1-9]\d*$/.test(site ?? '') || !Number.isFinite(start + end) || end < start || end - start > 800 * DAY) {
    throw new Error('Usage : node bin/compare-matomo.mjs <id du site> <AAAA-MM-JJ> <AAAA-MM-JJ>');
  }
  const [reference, candidate] = await Promise.all([read('MATOMO'), read('SYNALYSE')]);
  const days = [];
  let visitsReference = 0, visitsCandidate = 0, pagesReference = 0, pagesCandidate = 0;
  for (let ms = start; ms <= end; ms += DAY) {
    const day = formatDate(ms);
    const vr = metric(reference.visits[day], 'nb_visits'), vc = metric(candidate.visits[day], 'nb_visits');
    const pr = metric(reference.pages[day], 'nb_pageviews'), pc = metric(candidate.pages[day], 'nb_pageviews');
    visitsReference += vr;
    visitsCandidate += vc;
    pagesReference += pr;
    pagesCandidate += pc;
    days.push({ jour: day, 'visites Matomo': vr, 'visites Synalyse': vc, 'pages Matomo': pr, 'pages Synalyse': pc });
  }
  console.table([compare('Visites', visitsReference, visitsCandidate), compare('Pages vues', pagesReference, pagesCandidate)]);
  console.table(days);
  const actions = new Set([...reference.events.keys(), ...candidate.events.keys()]);
  if (actions.size) {
    console.log('Événements suivis (jusqu’à 200 actions par source)');
    console.table([...actions].sort().map((action) => compare(action, reference.events.get(action) ?? 0, candidate.events.get(action) ?? 0)));
  }
}

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
