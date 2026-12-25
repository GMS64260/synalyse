// Réponses de l'API sur le jeu de reprise. Deux modes :
//   --capturer : interroge un serveur au schéma 0008 (binaire du commit 558e09d, API sous /api :
//                SYNALYSE_API_PREFIX=/api) et écrit attendu.json ;
//   --comparer : interroge le serveur courant, sur la même base migrée, et compare avec attendu.json.
// Seuls les écarts annoncés par l'architecture sont admis ; chacun est vérifié par une règle ci-dessous.
// Les adresses suivent le préfixe de helpers.mjs (/api/v1 par défaut) : les clés d'attendu.json
// nomment les requêtes, pas leurs adresses.
import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { API, BASE, call, login } from '../helpers.mjs';

const FICHIER = new URL('./attendu.json', import.meta.url);
const PROJETS = { boutique: 'Reprise boutique', archives: 'Reprise archives', autre: 'Reprise autre' };
const PERIODES = {
  mai: 'from=2026-05-01&to=2026-05-31',
  novembre: 'from=2026-11-01&to=2026-11-30',
  tout: 'from=2026-05-01&to=2026-12-31',
};
const DIMENSIONS = ['channel', 'referrer', 'utm_source', 'utm_medium', 'utm_campaign', 'device', 'browser', 'os', 'lang', 'entry', 'exit', 'page', 'event'];
const ETAPES = [
  { name: 'Accueil', kind: 'page', match: 'equals', pattern: '/' },
  { name: 'Catalogue', kind: 'page', match: 'equals', pattern: '/produits' },
  { name: 'Ajout', kind: 'event', match: 'contains', pattern: 'Ajout' },
];
/** Noms réservés du pont Matomo, renommés « $… » par la migration 0009 quand leur prédicat les reconnaît. */
const RESERVES = ['outlink', 'download', 'matomo_goal'];

async function projets(cookie) {
  const me = (await call('GET', `${API}/me`, { cookie })).body;
  const out = {};
  for (const org of me.organizations) {
    for (const p of (await call('GET', `${API}/orgs/${org.id}/projects`, { cookie })).body.projects) out[p.name] = p;
  }
  return out;
}

function matomo(token, fields) {
  return fetch(`${BASE}/index.php`, {
    method: 'POST', body: new URLSearchParams({ module: 'API', format: 'JSON', token_auth: token, ...fields }),
  }).then(async (r) => ({ status: r.status, body: await r.json() }));
}

export async function collecter() {
  const cookie = await login();
  const autre = await login('autre@synalyse.test');
  const mine = await projets(cookie);
  const theirs = await projets(autre);
  const out = {};
  const get = async (key, path, auth = { cookie }) => {
    const res = await call('GET', path, auth);
    out[key] = { status: res.status, body: res.body };
    return res.body;
  };
  for (const [nom, projet] of [['boutique', mine[PROJETS.boutique]], ['archives', mine[PROJETS.archives]]]) {
    assert.ok(projet, `projet ${nom} introuvable`);
    const root = `${API}/projects/${projet.id}`;
    const periodes = nom === 'boutique' ? Object.entries(PERIODES) : [['tout', 'from=2026-11-01&to=2026-12-31']];
    for (const [periode, range] of periodes) {
      await get(`${nom} summary ${periode}`, `${root}/stats/summary?${range}`);
      for (const dim of DIMENSIONS) await get(`${nom} breakdown ${dim} ${periode}`, `${root}/stats/breakdown?dim=${dim}&limit=100&${range}`);
      await get(`${nom} goals ${periode}`, `${root}/goals/report?${range}`);
    }
    for (const filtre of ['channel=1', 'device=2', 'referrer=', `page=${encodeURIComponent('/panier')}`, `entry=${encodeURIComponent('/')}`]) {
      await get(`${nom} summary filtre ${filtre}`, `${root}/stats/summary?${filtre}&${PERIODES.novembre}`);
      await get(`${nom} breakdown browser filtre ${filtre}`, `${root}/stats/breakdown?dim=browser&limit=100&${filtre}&${PERIODES.novembre}`);
      await get(`${nom} breakdown event filtre ${filtre}`, `${root}/stats/breakdown?dim=event&limit=100&${filtre}&${PERIODES.novembre}`);
    }
    await get(`${nom} summary heure`, `${root}/stats/summary?interval=hour&from=2026-11-12&to=2026-11-12`);
    await get(`${nom} goals liste`, `${root}/goals`);
    const funnels = await get(`${nom} funnels`, `${root}/funnels`);
    for (const f of funnels.funnels) {
      await get(`${nom} funnel ${f.name} novembre`, `${root}/funnels/${f.id}/report?${PERIODES.novembre}`);
      await get(`${nom} funnel ${f.name} filtre`, `${root}/funnels/${f.id}/report?device=1&${PERIODES.novembre}`);
    }
    const preview = await call('POST', `${root}/funnels/preview?${PERIODES.tout}`, { cookie, body: { steps: ETAPES } });
    out[`${nom} funnel essai`] = { status: preview.status, body: preview.body };
    await get(`${nom} paths`, `${root}/paths?depth=4&max_nodes=15&${PERIODES.novembre}`);
    await get(`${nom} paths depart`, `${root}/paths?depth=3&max_nodes=15&start=${encodeURIComponent('/produits')}&${PERIODES.tout}`);
    for (const unit of ['day', 'week', 'month']) await get(`${nom} retention ${unit}`, `${root}/retention?${PERIODES.mai}&unit=${unit}`);
    const list = await get(`${nom} visitors`, `${root}/visitors?limit=200`);
    await get(`${nom} visitors users`, `${root}/visitors?kind=users&limit=200`);
    await get(`${nom} visitors recherche`, `${root}/visitors?q=client`);
    const first = await get(`${nom} visitors page 1`, `${root}/visitors?limit=3`);
    // Page suivante : `before` (instant) avant la version 1, `cursor` (curseur opaque) depuis.
    if (first.next_cursor) await get(`${nom} visitors page 2`, `${root}/visitors?limit=3&cursor=${first.next_cursor}`);
    else if (first.next_before) await get(`${nom} visitors page 2`, `${root}/visitors?limit=3&before=${encodeURIComponent(first.next_before)}`);
    for (const v of list.visitors) {
      const label = v.user ?? `consentant ${v.first_seen}`;
      await get(`${nom} visitor ${label}`, `${root}/visitors/${v.id}`);
      await get(`${nom} visitor ${label} events`, `${root}/visitors/${v.id}/events?limit=500`);
    }
    await get(`${nom} recordings`, `${root}/recordings`);

    const token = (await call('POST', `${root}/tokens`, { cookie, body: { name: 'Reprise', scope: 'read' } })).body.token;
    const site = { boutique: 900001, archives: 900002 }[nom];
    const rapports = [
      ['VisitsSummary.get', { period: 'range', date: '2026-11-01,2026-11-30' }],
      ['VisitsSummary.get', { period: 'range', date: '2026-05-01,2026-12-31' }],
      ['VisitsSummary.get', { period: 'day', date: '2026-11-18,2026-11-26' }],
      ['VisitsSummary.get', { period: 'month', date: '2026-11-15' }],
      ['Actions.get', { period: 'range', date: '2026-11-01,2026-11-30' }],
      ['Actions.getPageUrls', { period: 'range', date: '2026-11-01,2026-11-30', filter_limit: '200' }],
      ['Referrers.getReferrerType', { period: 'range', date: '2026-11-01,2026-11-30' }],
      ['DevicesDetection.getType', { period: 'range', date: '2026-11-01,2026-11-30' }],
      ['Events.getAction', { period: 'range', date: '2026-05-01,2026-12-31' }],
    ];
    for (const [method, fields] of rapports) {
      out[`${nom} matomo ${method} ${fields.period} ${fields.date}`] = await matomo(token, { method, idSite: site, ...fields });
    }
  }
  const p = theirs[PROJETS.autre];
  assert.ok(p, 'projet de l’autre organisation introuvable');
  await get('autre summary', `${API}/projects/${p.id}/stats/summary?${PERIODES.novembre}`, { cookie: autre });
  await get('autre visitors', `${API}/projects/${p.id}/visitors`, { cookie: autre });
  out['autre cloisonnement'] = { status: (await call('GET', `${API}/projects/${p.id}/visitors`, { cookie })).status };
  return out;
}

/** Écarts entre deux valeurs JSON : liste de { path, before, after }. */
export function differences(before, after, path = []) {
  if (Object.is(before, after)) return [];
  if (typeof before === 'number' && typeof after === 'number' && Math.abs(before - after) < 1e-9) return [];
  if (before && after && typeof before === 'object' && typeof after === 'object' && Array.isArray(before) === Array.isArray(after)) {
    const keys = new Set([...Object.keys(before), ...Object.keys(after)]);
    return [...keys].flatMap((k) => differences(before[k], after[k], [...path, k]));
  }
  return [{ path, before, after }];
}

/** Règles des écarts admis. Chacune reçoit la clé, l'écart, et un accès à l'API courante. */
async function admis(key, diff, ctx) {
  const path = diff.path[0] === 'body' ? diff.path.slice(1) : diff.path;
  const last = path.at(-1);
  // 1. nb_actions ne compte plus les conversions d'objectifs Matomo ($matomo_goal) des jours détaillés.
  if (last === 'nb_actions' && key.includes(' matomo ')) {
    const [nom, , , period, date] = key.split(' ');
    let range;
    if (path.length === 1 && period === 'range') range = date.split(',');
    else if (path.length === 1 && period === 'month') {
      const [y, m] = date.split('-').map(Number);
      range = [`${date.slice(0, 7)}-01`, `${date.slice(0, 7)}-${new Date(Date.UTC(y, m, 0)).getUTCDate()}`];
    } else if (path.length === 2 && /^\d{4}-\d{2}-\d{2}$/.test(path[0])) range = [path[0], path[0]];
    if (!range) return null;
    const goals = await ctx.goalCount(nom, range[0], range[1]);
    return diff.before - diff.after === goals && goals > 0 ? `nb_actions sans les ${goals} conversions d’objectif` : null;
  }
  // 2. Le compteur de visites d'une fiche se lit maintenant sur les visites détaillées : les visites archivées n'y sont plus.
  if (last === 'sessions' && key.startsWith('archives visitor') && diff.after < diff.before) {
    return 'compteur de visites sans les visites archivées';
  }
  // 3. Les totaux d'une liste ne sont calculés que sur la première page (5a-3b) : null ensuite.
  if (['total', 'users'].includes(last) && path.length === 1 && / page [2-9]\d*$/.test(key) && diff.after === null) {
    return 'totaux sur la première page seulement';
  }
  // 4. Le rapport compatible Matomo rend désormais les visiteurs uniques d'une journée : ceux du résumé.
  if (last === 'nb_uniq_visitors' && diff.before === undefined && path.length === 2 && key.includes(' matomo VisitsSummary.get day ')) {
    const visitors = await ctx.visitors(key.split(' ')[0], path[0]);
    return visitors > 0 && diff.after === visitors ? 'visiteurs uniques de la journée, comme dans le résumé' : null;
  }
  // 5. Mode sans bandeau : deux champs de plus, qui disent ici que rien n'est arrondi. Un site d'avant n'y est pas.
  if (path.length === 1 && diff.before === undefined && ((last === 'rounded' && diff.after === false) || (last === 'others' && diff.after === null))) {
    return 'champ ajouté : rien n’est arrondi';
  }
  // 6. La fiche d'une personne donne ses identifiants : elle en a au moins un.
  if (key.includes(' visitor ') && path.length === 1 && diff.before === undefined
    && ((last === 'identifiers' && diff.after.length > 0) || (last === 'identifiers_count' && diff.after > 0))) {
    return 'champ ajouté : les identifiants de la personne';
  }
  // 7. Le lieu d'une visite, inconnu pour celles d'avant.
  if (key.includes(' visitor ') && path.length === 3 && path[0] === 'recent_sessions' && ['country', 'region', 'city'].includes(last)
    && diff.before === undefined && diff.after === null) {
    return 'champ ajouté : le lieu de la visite';
  }
  // 8. Ses cohortes et ses groupes : une base d'avant eux n'en a aucun.
  if (key.includes(' visitor ') && path.length === 1 && ['cohorts', 'groups'].includes(last) && diff.before === undefined && diff.after.length === 0) {
    return 'champ ajouté : les cohortes et les groupes de la personne';
  }
  return null;
}

/** Ventilation par événement : un nom réservé est partagé entre « X » et « $X » selon le prédicat. */
function eventRows(before, after) {
  const problems = [];
  const index = (rows) => Object.fromEntries(rows.map((r) => [r.label, r]));
  const old = index(before.rows);
  const now = index(after.rows);
  for (const [label, row] of Object.entries(old)) {
    if (!RESERVES.includes(label)) {
      if (JSON.stringify(row) !== JSON.stringify(now[label])) problems.push(`${label} : ${JSON.stringify(row)} → ${JSON.stringify(now[label])}`);
      continue;
    }
    const parts = [now[label], now[`$${label}`]].filter(Boolean);
    const sum = (k) => parts.reduce((n, r) => n + r[k], 0);
    const max = (k) => Math.max(...parts.map((r) => r[k]));
    if (sum('count') !== row.count || row.visitors < max('visitors') || row.visitors > sum('visitors')) {
      problems.push(`${label} : ${JSON.stringify(row)} → ${JSON.stringify(parts)}`);
    }
  }
  for (const label of Object.keys(now)) {
    const base = label.replace(/^\$/, '');
    if (!old[label] && !(label.startsWith('$') && RESERVES.includes(base) && old[base])) problems.push(`${label} : nouveau libellé`);
  }
  return problems;
}

async function comparer() {
  const expected = JSON.parse(await readFile(FICHIER, 'utf8'));
  const actual = await collecter();
  const cookie = await login();
  const mine = await projets(cookie);
  const ctx = {
    async goalCount(nom, from, to) {
      const id = mine[PROJETS[nom]].id;
      const res = await call('GET', `${API}/projects/${id}/stats/breakdown?dim=event&limit=500&from=${from}&to=${to}`, { cookie });
      return res.body.rows.find((r) => r.label === '$matomo_goal')?.count ?? 0;
    },
    async visitors(nom, day) {
      const id = mine[PROJETS[nom]].id;
      return (await call('GET', `${API}/projects/${id}/stats/summary?from=${day}&to=${day}`, { cookie })).body.visitors;
    },
  };
  let unexplained = 0;
  let explained = 0;
  for (const key of Object.keys(expected)) {
    if (!(key in actual)) { console.log(`✗ ${key} : requête absente`); unexplained++; continue; }
    let before = expected[key];
    const after = actual[key];
    if (key.includes(' retention ')) {
      // Les périodes écoulées dépendent du jour : seules celles déjà connues à la capture sont comparées.
      before = structuredClone(before);
      for (const [i, c] of (before.body.cohorts ?? []).entries()) {
        after.body.cohorts[i].values = after.body.cohorts[i]?.values.slice(0, c.values.length);
      }
    }
    // 3. Pagination : `next_before` (instant de la dernière ligne) est devenu `next_cursor` (curseur
    // opaque) avec l'API v1. Admis si les deux disent la même chose : une page suivante ou non.
    if (before.body && after.body && 'next_before' in before.body && 'next_cursor' in after.body) {
      const same = (before.body.next_before === null) === (after.body.next_cursor === null);
      if (!same) { unexplained++; console.log(`✗ ${key} : page suivante ${JSON.stringify(before.body.next_before)} → ${JSON.stringify(after.body.next_cursor)}`); }
      else explained++;
      before = structuredClone(before);
      delete before.body.next_before;
      after.body = { ...after.body };
      delete after.body.next_cursor;
    }
    if (key.includes(' breakdown event ')) {
      const problems = eventRows(before.body, after.body);
      for (const p of problems) console.log(`✗ ${key} : ${p}`);
      unexplained += problems.length;
      if (!problems.length && JSON.stringify(before.body.rows) !== JSON.stringify(after.body.rows)) {
        explained++;
        console.log(`≈ ${key} : noms réservés partagés entre « X » et « $X »`);
      }
      continue;
    }
    for (const diff of differences(before, after)) {
      const reason = await admis(key, diff, ctx);
      const where = `${key} ${diff.path.join('.')}`;
      if (reason) { explained++; console.log(`≈ ${where} : ${JSON.stringify(diff.before)} → ${JSON.stringify(diff.after)} (${reason})`); }
      else { unexplained++; console.log(`✗ ${where} : ${JSON.stringify(diff.before)} → ${JSON.stringify(diff.after)}`); }
    }
  }
  // La migration 0022 fait de chaque entonnoir une analyse, sous le même numéro : elle compte la même chose.
  for (const nom of ['boutique', 'archives']) {
    const root = `${API}/projects/${mine[PROJETS[nom]].id}`;
    for (const { id, name } of expected[`${nom} funnels`].body.funnels) {
      for (const [quoi, filtre] of [['novembre', ''], ['filtre', 'device=1&']]) {
        const old = expected[`${nom} funnel ${name} ${quoi}`].body.steps.map((step) => step.sessions);
        const { status, body } = await call('GET', `${root}/insights/${id}/report?${filtre}${PERIODES.novembre}`, { cookie });
        const now = body.funnel?.lines[0].reached;
        if (JSON.stringify(old) === JSON.stringify(now)) continue;
        unexplained++;
        console.log(`✗ ${nom} analyse de l'entonnoir ${name}, ${quoi} : ${old} → ${status} ${now}`);
      }
    }
  }
  console.log(`${Object.keys(expected).length} réponses comparées, ${explained} écarts admis, ${unexplained} écarts inexpliqués`);
  if (unexplained) process.exit(1);
}

if (process.argv.includes('--capturer')) {
  const out = await collecter();
  await writeFile(FICHIER, JSON.stringify(out, null, 1) + '\n');
  console.log(`${Object.keys(out).length} réponses capturées sur ${BASE}`);
} else if (process.argv.includes('--comparer')) {
  await comparer();
}
