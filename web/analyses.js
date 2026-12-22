// Analyses : la liste, les modèles et l'éditeur (docs/analyses.md). L'éditeur tient sa définition en mémoire et ne
// redessine que ce qui change ; l'adresse le suit, donc se partage et répond au bouton Retour.

import {
  PER_STEP, STEP_NAMES, SUMS, addsUp, chartOf, csvOf, detailTable, emptiness, figures, legendText, notes, propertyName, sentence, seriesName, smooths, summaryTable, viewOf,
} from './answer.js';
import { CHANNELS, DEVICES, FILTER_NAMES, PERIODS } from './labels.js';
import { api, count, daysBetween, download, fr, h, packed, unpacked, validDay } from './ui.js';

const KINDS = [['trends', 'Tendances : un chiffre qui évolue'], ['stickiness', 'Assiduité : qui revient, et combien'], ['lifecycle', 'Cycle de vie : qui arrive, qui part']];
export const KIND_NAMES = { trends: 'Tendances', stickiness: 'Assiduité', lifecycle: 'Cycle de vie' };
const TARGETS = [['site', 'Tout le site'], ['page', 'Une page'], ['event', 'Un événement'], ['goal', 'Un objectif']];
const COUNTS = [['sessions', 'Visites'], ['visitors', 'Visiteurs'], ['total', 'Nombre de fois']];
const PEOPLE_COUNTS = [['per_visitor', 'Moyenne par visiteur'], ['active_7d', 'Utilisateurs actifs sur 7 jours'], ['active_30d', 'Utilisateurs actifs sur 30 jours']];
const NUMBERS = [
  ['sum', 'Somme de…'], ['avg', 'Moyenne de…'], ['median', 'Médiane de… (la moitié est en dessous)'], ['min', 'Plus petite valeur de…'], ['max', 'Plus grande valeur de…'],
  ['p75', '75 % sont sous…'], ['p90', '90 % sont sous…'], ['p95', '95 % sont sous…'], ['p99', '99 % sont sous…'],
];
const onProperty = (math) => NUMBERS.some(([key]) => key === math);
const TEXT_OPS = [
  ['is', 'est'], ['is_not', 'n’est pas'], ['contains', 'contient'], ['not_contains', 'ne contient pas'], ['starts_with', 'commence par'], ['ends_with', 'finit par'],
  ['matches', 'suit le motif (regex)'], ['not_matches', 'ne suit pas le motif (regex)'],
];
const NUMBER_OPS = [['gt', 'est plus grand que'], ['gte', 'est au moins'], ['lt', 'est plus petit que'], ['lte', 'est au plus'], ['between', 'est entre']];
const DATE_OPS = [['before', 'est avant le'], ['after', 'est après le']];
const PRESENCE_OPS = [['set', 'est renseigné'], ['not_set', 'n’est pas renseigné']];
/** Comparaisons à une liste de valeurs : l'une ou l'autre. */
const listing = (op) => op === 'is' || op === 'is_not';
const kindOf = (op) => ([['number', NUMBER_OPS], ['date', DATE_OPS], ['none', PRESENCE_OPS]].find(([, ops]) => ops.some(([key]) => key === op))?.[0] ?? 'text');
const INTERVALS = [['', 'Automatique'], ['hour', 'Par heure'], ['day', 'Par jour'], ['week', 'Par semaine'], ['month', 'Par mois']];
const COMPARES = [['', 'Rien'], ['previous', 'La période d’avant'], ['year', 'Un an plus tôt']];
const CHARTS = [['line', 'Courbe'], ['bars', 'Barres'], ['number', 'Chiffre'], ['totals', 'Classement'], ['table', 'Tableau']];
const LETTERS = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'];
const LIMITS = { series: 10, formulas: 5, conditions: 30, criteria: 3, values: 20, targets: 5 };
const PAGE_KEYS = ['path', 'host', 'title'];
const SESSION_KEYS = ['channel', 'referrer', 'utm_source', 'utm_medium', 'utm_campaign', 'device', 'browser', 'os', 'lang', 'entry', 'exit'];
const GUIDE = 'https://github.com/GMS64260/synalyse/blob/main/docs/sans-bandeau.md';
/** Jours d'une période, au plus (src/analysis/period.rs : trois ans). */
const LONGEST = 1096;
/** Au-delà, une messagerie peut couper l'adresse. */
const LONG_LINK = 2000;

// ——— Définition : ce que l'API reçoit, et ce que l'éditeur en tient ———

const blankSeries = (id) => ({ id, what: 'site', page: '', events: [''], goal: '', math: 'sessions', property: '', filters: [], label: '' });
const blankCondition = () => ({ on: 'page', key: 'path', op: 'is', values: [''] });

/** Définition de l'API, mise à plat pour l'éditeur : toutes les listes y sont, même vides. */
function draftOf(query) {
  // Une valeur vide veut dire « non renseigné ». Seule, elle se dit par une comparaison ; parmi d'autres, elle est
  // à part : dans l'éditeur, un champ vide est un champ à remplir.
  const conditions = (filters = []) => filters.map(({ on, key, op, values = [] }) => {
    const filled = values.filter((value) => value !== '');
    if (!listing(op) || filled.length === values.length) return { on, key, op, values: [...values] };
    return filled.length ? { on, key, op, values: filled, unset: true } : { on, key, op: op === 'is' ? 'not_set' : 'set', values: [] };
  });
  return {
    kind: query.kind,
    series: query.series.map((one, i) => ({
      id: one.id || LETTERS[i], what: one.events ? 'event' : one.page ? 'page' : one.goal ? 'goal' : 'site', page: one.page ?? '', events: [...(one.events ?? [''])],
      goal: String(one.goal ?? ''), math: one.math ?? 'total', property: one.property?.key ?? '', filters: conditions(one.filters), label: one.label ?? '',
    })),
    match: query.where?.match ?? 'all',
    groups: (query.where?.groups ?? []).map((group) => ({ match: group.match ?? 'all', filters: conditions(group.filters) })),
    by: (query.breakdown?.by ?? []).map(({ on, key }) => ({ on, key })),
    limit: query.breakdown?.limit ?? 10,
    formulas: (query.formulas ?? []).map((one, i) => ({ id: one.id || `F${i + 1}`, expr: one.expr.toUpperCase(), label: one.label ?? '' })),
    interval: query.interval ?? '', compare: query.compare ?? '', period: query.period ?? '30d',
    look: { chart: 'line', format: 'number', ...query.look, targets: (query.look?.targets ?? []).map((one) => ({ label: one.label ?? '', text: String(one.value).replace('.', ',') })) },
  };
}

/** Un nombre tel qu'on l'écrit, « 1 200,50 », ramené à « 1200.50 » ; null s'il est illisible. */
function plainNumber(text) {
  const plain = text.replace(/\s/g, '').replace(',', '.');
  return plain !== '' && Number.isFinite(Number(plain)) ? plain : null;
}

/** Repères dont la valeur se lit. */
const marksOf = ({ targets }) => targets.map(({ label, text }) => ({ label, value: Number(plainNumber(text) ?? NaN) })).filter((one) => Number.isFinite(one.value));

/** Condition telle que l'API l'attend, ou null si elle n'est pas finie. */
function conditionOf({ on, key, op, values, unset }) {
  if (!key) return null;
  if (kindOf(op) === 'none') return { on, key, op };
  const wanted = op === 'between' ? 2 : 1;
  const given = listing(op) ? values.filter((value) => value !== '') : values.slice(0, wanted);
  if (listing(op) && unset) given.push('');
  else if (given.length < wanted || given.some((value) => value === '')) return null;
  if (kindOf(op) === 'number') {
    const plain = given.map(plainNumber);
    return plain.includes(null) ? null : { on, key, op, values: plain };
  }
  if (kindOf(op) === 'date' && !given.every(validDay)) return null;
  return { on, key, op, values: given };
}

/** La définition prête à partir, et ce qu'il reste à compléter : un réglage commencé ne part pas. */
function queryOf(draft) {
  const missing = [];
  const trends = draft.kind === 'trends';
  const filters = (list, where) => list.flatMap((one) => {
    const ready = conditionOf(one);
    if (!ready) missing.push(`la condition « ${one.key ? propertyName(one) : 'propriété'} »${where}`);
    return ready ?? [];
  });
  const series = (draft.kind === 'lifecycle' ? draft.series.slice(0, 1) : draft.series).flatMap((one) => {
    const where = draft.series.length > 1 ? ` de la série ${one.id}` : '';
    const out = { id: one.id };
    const lacks = (what) => { missing.push(`${what}${where}`); return []; };
    if (one.what === 'page') { if (!one.page.startsWith('/')) return lacks('la page (son adresse commence par /)'); out.page = one.page; }
    if (one.what === 'event') { out.events = one.events.filter(Boolean); if (!out.events.length) return lacks('l’événement'); }
    if (one.what === 'goal') { if (!one.goal) return lacks('l’objectif'); out.goal = Number(one.goal); }
    if (trends && one.math !== 'total') out.math = one.math;
    if (trends && onProperty(one.math)) {
      if (!one.property) return lacks('la propriété à calculer');
      out.property = { on: 'event', key: one.property };
    }
    const own = filters(one.filters, where);
    if (own.length) out.filters = own;
    if (one.label.trim()) out.label = one.label.trim();
    return out;
  });
  const query = { kind: draft.kind, series, period: draft.period };
  if (draft.interval) query.interval = draft.interval;
  const groups = draft.groups.map((group) => ({ ...(group.match === 'any' ? { match: 'any' } : {}), filters: filters(group.filters, '') })).filter((group) => group.filters.length);
  if (groups.length) query.where = { ...(draft.match === 'any' ? { match: 'any' } : {}), groups };
  if (trends) {
    const ids = series.map((one) => one.id);
    const formulas = draft.formulas.flatMap((one) => {
      const cited = one.expr.match(/[A-Z]/g) ?? [];
      if (!one.expr.trim()) { missing.push('le calcul entre séries'); return []; }
      if (!cited.every((letter) => draft.series.some((s) => s.id === letter))) { missing.push(`le calcul « ${one.expr} », qui cite une série absente`); return []; }
      // Une série encore à compléter manque déjà à la liste : le calcul attend avec elle.
      return cited.every((letter) => ids.includes(letter)) ? [{ id: one.id, expr: one.expr.trim(), ...(one.label.trim() ? { label: one.label.trim() } : {}) }] : [];
    });
    if (formulas.length) query.formulas = formulas;
    const by = draft.by.filter((one) => one.key).map(({ on, key }) => ({ on, key }));
    if (by.length < draft.by.length) missing.push('la propriété de la répartition');
    if (by.length) query.breakdown = { by, limit: draft.limit };
    if (draft.compare) query.compare = draft.compare;
  }
  const { chart, format, targets, ...look } = draft.look;
  const kept = Object.fromEntries(Object.entries(look).filter(([, value]) => value !== null && value !== undefined && value !== '' && value !== false).sort(([a], [b]) => (a < b ? -1 : 1)));
  const marks = marksOf(draft.look);
  if (marks.length < targets.length) missing.push('la valeur du repère');
  query.look = { ...(chart !== 'line' ? { chart } : {}), ...(format !== 'number' ? { format } : {}), ...kept, ...(marks.length ? { targets: marks } : {}) };
  if (!Object.keys(query.look).length) delete query.look;
  return { query: series.length ? query : null, missing };
}

/** Une définition sous sa forme la plus courte : deux qui disent la même chose sont alors le même texte. */
const canonical = (query) => JSON.stringify(queryOf(draftOf(query)).query);

/** Point de départ : les visites de tout le site. Les filtres posés sur un autre écran suivent, en conditions visibles. */
function starter({ params, project }) {
  const filters = project.exempt_mode ? [] : Object.keys(FILTER_NAMES).filter((key) => params.has(key))
    .map((key) => ({ ...(key === 'page' ? { on: 'page', key: 'path' } : { on: 'session', key }), op: params.get(key) ? 'is' : 'not_set', ...(params.get(key) ? { values: [params.get(key)] } : {}) }));
  return { kind: 'trends', series: [{ id: 'A', math: 'sessions' }], period: '90d', interval: 'week', compare: 'previous', ...(filters.length ? { where: { groups: [{ filters }] } } : {}) };
}

/** Nom proposé pour une analyse, d'après une définition complète : ce qu'elle compte, et comment elle le découpe. */
function titleOf(draft, goals) {
  const names = draft.formulas.length ? draft.formulas.map((one) => one.label || one.expr) : draft.series.map((one) => seriesName(one, goals, draft.kind));
  const what = names.length > 2 ? `${names[0]} et ${count(names.length - 1, 'autre série', 'autres séries')}` : names.join(' et ');
  const by = draft.kind === 'trends' && draft.by.length ? `, par ${draft.by.map((one) => propertyName(one).toLowerCase()).join(' et ')}` : '';
  const step = draft.interval ? ` par ${STEP_NAMES[draft.interval][0]}` : '';
  if (draft.kind === 'trends') return `${what}${step}${by}`.slice(0, 100);
  const all = draft.series.every((one) => one.what === 'site' && !one.label);
  return `${KIND_NAMES[draft.kind]}${step}${all ? '' : ` : ${what}`}`.slice(0, 100);
}
const proposed = (query, goals) => (query ? titleOf(draftOf(query), goals) : 'Nouvelle analyse');

/** Adresse de l'évolution d'un objectif, mois par mois. */
export const goalAnalysis = (goal) => packed({ kind: 'trends', series: [{ id: 'A', goal: goal.id, math: 'sessions' }], period: '12m', interval: 'month', look: { chart: 'bars' } });

// ——— Écran ———

/** `ctx` : le cadre de app.js ; `canWrite` : l'appelant peut enregistrer. */
export async function renderAnalyses(ctx, canWrite) {
  const { params, root, project } = ctx;
  const body = h('div', {}, h('p', { class: 'empty', role: 'status', text: 'Chargement…' }));
  ctx.show(body);
  const id = params.get('id');
  const def = params.get('def');
  try {
    const goals = (await api(`${root}/goals`)).goals;
    if (ctx.stale()) return;
    if (!id && !def) return await listScreen(ctx, body, goals);
    const saved = id ? await api(`${root}/insights/${encodeURIComponent(id)}`) : null;
    if (ctx.stale()) return;
    if (saved?.restricted) {
      return body.replaceChildren(blank(ctx, saved.name, 'Cette analyse lit des valeurs qui peuvent nommer quelqu’un. Votre accès ne permet pas de voir les personnes.'));
    }
    let draft;
    try { draft = draftOf(def ? unpacked(def) : saved.query); } catch { draft = null; }
    if (!draft || !KIND_NAMES[draft.kind] || !draft.series.length) return body.replaceChildren(blank(ctx, 'Ce lien est incomplet', 'Une partie de l’adresse manque. Demandez-la de nouveau, ou partez d’une nouvelle analyse.'));
    editor(ctx, body, { draft, saved, goals, canWrite, exempt: project.exempt_mode });
  } catch (error) {
    if (ctx.stale()) return;
    if (error.status === 404) return body.replaceChildren(blank(ctx, 'Analyse introuvable', 'Elle a été supprimée, ou vous n’y avez pas accès.'));
    ctx.fail(body)(error);
  }
}

const blank = (ctx, title, text) => h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: title }), h('p', { text }),
  h('div', { class: 'row-actions' }, h('a', { class: 'btn', href: ctx.href({ id: null, def: packed(starter(ctx)) }), text: 'Nouvelle analyse' }),
    h('a', { class: 'btn quiet', href: ctx.href({ id: null, def: null }), text: 'Toutes les analyses' })));

const savedDate = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'long', year: 'numeric' });

async function listScreen(ctx, body, goals) {
  const { root, project } = ctx;
  const link = (query) => ctx.href({ id: null, def: packed(query) });
  const models = h('ul', { class: 'models' });
  const rows = h('ul', { class: 'lines' });
  const more = h('button', { class: 'btn quiet', type: 'button', text: 'Afficher la suite', hidden: true });
  const none = h('p', { class: 'empty', role: 'status' });
  const slab = h('section', { class: 'slab', 'aria-label': 'Analyses enregistrées' }, rows, none);
  let search = ''; let cursor = null; let timer = null; let asked = 0;
  async function load(next) {
    const mine = ++asked;
    more.disabled = true;
    try {
      const page = await api(`${root}/insights?limit=50${search ? `&q=${encodeURIComponent(search)}` : ''}${next ? `&cursor=${encodeURIComponent(next)}` : ''}`);
      if (mine !== asked || ctx.stale()) return;
      if (!next) rows.replaceChildren();
      rows.append(...page.insights.map((one) => h('li', {}, h('strong', {}, h('a', { href: ctx.href({ id: one.id, def: null }), text: one.name })), h('span', { class: 'fig', text: KIND_NAMES[one.kind] ?? one.kind }),
        h('span', { class: 'fig', text: one.created_by ? `Par ${one.created_by}` : '' }), h('span', { class: 'fig', text: `Modifiée le ${savedDate.format(new Date(one.updated_at))}` }))));
      cursor = page.next_cursor;
      more.hidden = !cursor;
      none.hidden = rows.children.length > 0;
      none.textContent = search ? fr(`Aucune analyse ne contient « ${search} » dans son nom.`) : 'Aucune analyse enregistrée. Partez d’un modèle, ou créez la vôtre.';
      if (!next && !search) finder.hidden = !cursor && rows.children.length < 10;
    } catch (error) { if (mine === asked) ctx.fail(none)(error); } finally { more.disabled = false; }
  }
  more.addEventListener('click', () => load(cursor));
  const finder = h('input', { class: 'field', type: 'search', name: 'q', 'aria-label': 'Chercher une analyse par son nom', placeholder: 'Chercher…', autocomplete: 'off', hidden: true, oninput: (event) => {
    search = event.target.value.trim();
    clearTimeout(timer);
    timer = setTimeout(load, 300);
  } });
  body.replaceChildren(
    h('div', { class: 'toolbar' }, h('a', { class: 'btn', href: link(starter(ctx)), text: 'Nouvelle analyse' }), finder),
    slab, h('div', { class: 'row-actions' }, more),
    h('h2', { class: 'part-title', text: 'Partir d’un modèle' }), models);
  await load(null);

  const add = (list) => models.append(...list.filter(Boolean).map(([title, why, query]) => h('li', {}, h('a', { href: link(query), text: fr(title) }), h('span', { text: fr(why) }))));
  const one = (series, more_ = {}) => ({ kind: 'trends', series: [{ id: 'A', ...series }], ...more_ });
  const monthly = { period: '12m', interval: 'month' };
  const bars = { look: { chart: 'bars' } };
  add([
    ['Visites, mois par mois', 'La fréquentation sur un an.', one({ math: 'sessions' }, { ...monthly, ...bars })],
    ['Ce mois-ci et le mois d’avant', 'Les visites jour après jour, comparées aux mêmes jours.', one({ math: 'sessions' }, { period: 'month', interval: 'day', compare: 'previous' })],
    goals.length ? ['Vos objectifs, mois par mois', 'Les visites qui atteignent chacun d’eux.', { kind: 'trends', series: goals.slice(0, 5).map((goal, i) => ({ id: LETTERS[i], goal: goal.id, math: 'sessions' })), ...monthly }] : null,
    project.exempt_mode || !goals.length ? null : ['Taux de conversion', `La part des visites qui atteignent « ${goals[0].name} ».`, { kind: 'trends', series: [{ id: 'A', goal: goals[0].id, math: 'sessions' }, { id: 'B', math: 'sessions' }],
      formulas: [{ id: 'F1', expr: 'A/B*100', label: `Taux de « ${goals[0].name} »`.slice(0, 100) }], ...monthly, look: { format: 'percent' } }],
    ...(project.exempt_mode ? [] : [
      ['D’où viennent les visites', 'Par canal, semaine après semaine.', one({ math: 'sessions' }, { period: '90d', interval: 'week', breakdown: { by: [{ on: 'session', key: 'channel' }], limit: 6 }, look: { chart: 'stacked' } })],
      ['Ordinateur ou mobile', 'La part de chaque appareil.', one({ math: 'sessions' }, { period: '90d', breakdown: { by: [{ on: 'session', key: 'device' }], limit: 4 }, look: { chart: 'shares' } })],
      ['Les campagnes, de la plus à la moins suivie', 'Les visites de chaque campagne.', one({ math: 'sessions' }, { period: '90d', breakdown: { by: [{ on: 'session', key: 'utm_campaign' }], limit: 10 }, look: { chart: 'totals' } })],
    ]),
  ]);
  // Ces modèles-là ne se montrent que si le site a de quoi y répondre.
  const known = catalogue(ctx);
  const page = (await known.pages()).find((path) => path !== '/');
  if (!ctx.stale() && page) add([['Une page, mois par mois', `Les visites sur ${page}, à changer d’un clic.`, one({ page, math: 'sessions' }, { ...monthly, ...bars })]]);
  if (project.exempt_mode) return;
  const amount = (await known.properties('event')).find((property) => property.numeric);
  if (!ctx.stale() && amount) add([[`Somme de « ${amount.key} », mois par mois`, 'Le total de cette propriété de vos événements.', one({ math: 'sum', property: { on: 'event', key: amount.key } }, { ...monthly, ...bars })]]);
  const people = await api(`${root}/visitors?limit=1`).then((list) => list.total, () => 0);
  if (!ctx.stale() && people) {
    add([
      ['Utilisateurs actifs', 'Ceux qui sont venus dans les 7 et les 30 derniers jours.', { kind: 'trends', series: [{ id: 'A', math: 'active_7d' }, { id: 'B', math: 'active_30d' }], period: '90d', interval: 'day' }],
      ['Nouveaux et fidèles', 'Qui arrive, qui reste, qui revient et qui part, chaque semaine.', { kind: 'lifecycle', series: [{}], period: '90d', interval: 'week' }],
      ['Combien de semaines chacun revient', 'L’assiduité des utilisateurs reconnus.', { kind: 'stickiness', series: [{ id: 'A' }], period: '90d', interval: 'week', look: { chart: 'bars' } }],
    ]);
  }
}

/** Ce que le site a envoyé, demandé une fois et au besoin. Une liste qui échoue est vide : la saisie reste libre. */
function catalogue({ root, project }) {
  const kept = new Map();
  const once = (path, read) => () => {
    if (!kept.has(path)) kept.set(path, api(`${root}/${path}`).then(read).catch(() => []));
    return kept.get(path);
  };
  const recent = { to: new Date().toISOString().slice(0, 10), from: new Date(Date.now() - 90 * 86_400_000).toISOString().slice(0, 10) };
  return {
    pages: once(`stats/breakdown?dim=page&limit=100&from=${recent.from}&to=${recent.to}`, (data) => data.rows.map((row) => row.label)),
    events: once('insights/catalog/events', (data) => data.events.map((event) => event.name)),
    properties: (on) => (project.exempt_mode ? Promise.resolve([]) : once(`insights/catalog/properties?on=${on}`, (data) => data.properties)()),
    values: (on, key) => once(`insights/catalog/values?on=${on}&key=${encodeURIComponent(key)}`, (data) => data.values.map((one) => one.value).filter(Boolean))(),
  };
}

/** Les comparaisons qu'une propriété permet, en groupes, et ses valeurs quand elles sont connues d'avance. */
function opsOf(one) {
  const listed = one.on === 'session' ? { channel: CHANNELS, device: DEVICES }[one.key] : null;
  if (listed) return { listed, ops: [['Texte', TEXT_OPS.slice(0, 2)]] };
  const free = ['event', 'person'].includes(one.on);
  return { listed: null, ops: [['Texte', TEXT_OPS], ...(free ? [['Nombre', NUMBER_OPS], ['Date', DATE_OPS]] : []), ['Présence', PRESENCE_OPS]] };
}

/** Fait `run` une fois fini le clic ou le toucher en cours, s'il y en a un. */
let pointing = false;
for (const [event, down] of [['pointerdown', true], ['pointerup', false], ['pointercancel', false]]) window.addEventListener(event, () => { pointing = down; }, true);
const released = (run) => (pointing ? window.addEventListener('pointerup', () => { setTimeout(run); }, { once: true }) : setTimeout(run));

// ——— Éditeur ———

/** Quand l'éditeur en remplace un autre : `focus`, le champ où remettre le clavier ; `after`, ce qui vient de réussir
 *  et les réglages qui étaient ouverts. */
function editor(ctx, body, { draft, saved, goals, canWrite, exempt, focus = null, after = {} }) {
  const { root } = ctx;
  const known = catalogue(ctx);
  let reference = saved ? canonical(saved.query) : null;
  let name = saved?.name ?? '';
  let told = after.told ?? ''; // ce qui vient de réussir, jusqu'au prochain changement
  let said = told; // la même chose, à dire avec le premier résultat
  let open = after.open ?? !saved; // les réglages, dépliés pour une analyse neuve
  // La dernière réponse, et la définition qui l'a demandée : les réglages ont pu changer depuis.
  let answer = null; let source = null; let asked = null; let shownLook = null;
  let request = null; let running = null; let timer = null; let lastField = null;
  // Une lettre retirée ne sert plus à une autre série de cette analyse : un calcul changerait de sens sans le dire.
  let letter = Math.max(...draft.series.map((one) => LETTERS.indexOf(one.id)));

  const heading = h('div', { class: 'insight-head' });
  const controls = h('div', { class: 'insight-controls' });
  const outcome = h('div', { class: 'outcome', tabindex: '-1' });
  const todo = h('p', { class: 'todo', role: 'status' });
  const live = h('p', { class: 'sr-only', role: 'status' });
  const slow = h('p', { class: 'slow', hidden: true });
  const settings = h('section', { class: 'slab insight-settings', id: 'reglages', 'aria-label': 'Réglages de l’analyse' });
  const lists = h('div', { hidden: true });
  const grid = h('div', { class: 'insight-grid' }, h('section', { class: 'slab insight-result', 'aria-label': 'Résultat' }, controls, todo, slow, outcome), settings);
  body.replaceChildren(h('a', { class: 'back', href: ctx.href({ id: null, def: null }), text: 'Toutes les analyses' }), heading, live, grid, lists);

  // Une liste de suggestions par propriété, partagée par tous les champs qui la lisent.
  const datalists = new Map();
  const suggest = (key, load, label = null) => {
    if (!datalists.has(key)) {
      const list = h('datalist', { id: `choix-${datalists.size}` });
      datalists.set(key, list);
      lists.append(list);
      load().then((values) => list.replaceChildren(...values.map((value) => h('option', { value, label: label?.(value) }))));
    }
    return datalists.get(key).id;
  };

  // ——— Changements : la définition, l'adresse, puis ce qui se voit ———

  const state = () => queryOf(draft);
  const dirty = (query) => !saved || JSON.stringify(query) !== reference || name.trim() !== saved.name;

  /** Après un changement. `field` : le champ touché ; `typed` : il se tape encore ; `shape` : les réglages changent de forme. */
  function touched(field, { typed = false, shape = false, focus = null } = {}) {
    const { query, missing } = state();
    told = '';
    if (query) {
      const changed = !saved || JSON.stringify(query) !== reference;
      const href = ctx.href({ id: saved?.id ?? null, def: changed ? packed(query) : null });
      if (href !== location.hash) history[field === lastField ? 'replaceState' : 'pushState'](null, '', href);
      lastField = field;
    }
    if (shape) redraw(focus);
    drawTodo(query, missing);
    drawActions();
    clearTimeout(timer);
    timer = setTimeout(compute, typed ? 400 : 0);
  }

  /** Redessine les réglages sans perdre la place du clavier : chaque champ a un nom, et le garde, curseur compris. */
  function redraw(focus = null) {
    const before = document.activeElement;
    const held = focus ?? (body.contains(before) ? before.getAttribute('name') : null);
    const caret = !focus && before.type === 'text' ? [before.selectionStart, before.selectionEnd] : null;
    drawControls();
    drawSettings();
    if (answer) followAnswer(shownView());
    const after = held ? body.querySelector(`[name="${CSS.escape(held)}"]`) : null;
    if (!after || after === before) return;
    after.focus();
    if (caret && after.type === 'text') after.setSelectionRange(...caret);
  }

  // ——— Calcul ———

  /** Une ligne au-dessus du résultat, dite aussi à voix haute, et ce qu'on peut y faire ; sans texte, elle s'efface. */
  function tell(text = '', action = '', act = null) {
    const held = slow.contains(document.activeElement);
    slow.hidden = !text;
    slow.replaceChildren(fr(text), ' ', action ? h('button', { class: 'link', type: 'button', text: action, onclick: act }) : '');
    if (text) live.textContent = fr(text);
    if (held) (slow.querySelector('button') ?? outcome).focus();
  }
  /** Abandonne le calcul en cours : le serveur l'arrête aussi. */
  function drop() {
    request?.abort();
    request = null;
    outcome.classList.remove('pending');
    tell();
  }
  function stop() {
    drop();
    asked = null; // « Relancer » doit repartir, même pour les réglages du résultat affiché
    if (!answer) outcome.replaceChildren();
    tell(answer ? 'Calcul arrêté : ce résultat est celui d’avant.' : 'Calcul arrêté.', 'Relancer', () => compute());
    slow.querySelector('button').focus();
  }
  /** Remplace ce que montre le résultat. Le clavier y reste : sur le bouton du même nom, sinon sur le résultat. */
  function present(...nodes) {
    const held = outcome.contains(document.activeElement) ? document.activeElement : null;
    outcome.style.minHeight = '';
    outcome.replaceChildren(...nodes.filter(Boolean));
    if (held) ((held.name && outcome.querySelector(`[name="${held.name}"]`)) || outcome).focus();
  }

  async function compute(refresh = false) {
    if (ctx.stale()) return;
    const { query } = state();
    if (!query) {
      // L'ancien résultat, sous des réglages qui ne sont plus les siens, se lirait pour le nouveau.
      drop();
      [answer, asked] = [null, null];
      // Sur un téléphone, les réglages sont dessous : sans sa hauteur, le champ qu'on remplit sauterait.
      const { offsetHeight } = outcome;
      present(h('p', { class: 'empty', text: 'Le résultat s’affichera quand les réglages seront complets.' }));
      outcome.style.minHeight = `${offsetHeight}px`;
      return drawActions();
    }
    const { look, ...work } = query;
    const key = JSON.stringify(work);
    if (key === asked && answer && !refresh) {
      // Un réglage changé puis remis : le calcul lancé entre-temps répondrait à l'autre. Celui qui refait ce
      // résultat, lui, continue.
      if (request && running !== key) drop();
      if (JSON.stringify(look) !== shownLook) drawAnswer();
      return;
    }
    // Le même calcul est déjà parti : seul l'affichage a changé, et il se lit à l'arrivée.
    if (request && running === key && !refresh) return;
    request?.abort();
    const mine = new AbortController();
    [request, running] = [mine, key];
    outcome.classList.add('pending');
    tell();
    const waiting = setTimeout(() => { if (request === mine) tell('Calcul en cours…', 'Arrêter', stop); }, 3000);
    try {
      const data = await patient(() => api(`${root}/insights/preview${refresh ? '?refresh=true' : ''}`, { method: 'POST', body: query, signal: mine.signal }), mine.signal);
      if (request !== mine || ctx.stale()) return;
      [answer, source, asked] = [data, draftOf(query), key];
      drawAnswer();
    } catch (error) {
      if (request !== mine || ctx.stale() || error.name === 'AbortError') return;
      [answer, asked] = [null, null];
      if (error.status === 401) return ctx.fail(outcome)(error);
      drawFailure(error);
    } finally {
      clearTimeout(waiting);
      if (request === mine) { tell(); outcome.classList.remove('pending'); request = null; }
    }
  }

  /** Toutes les places de calcul sont prises : un second essai, annoncé, quand le serveur le conseille. */
  async function patient(send, signal) {
    try { return await send(); } catch (error) {
      if (!error.retryAfter || signal.aborted) throw error;
      live.textContent = 'D’autres analyses se calculent. Nouvel essai dans quelques secondes.';
      await new Promise((resolve) => { setTimeout(resolve, error.retryAfter * 1000); });
      if (signal.aborted) throw new DOMException('', 'AbortError');
      return send();
    }
  }
  window.addEventListener('hashchange', () => { if (ctx.stale()) request?.abort(); }, { once: true });

  // ——— Résultat ———

  const ACTIONS = {
    install: () => h('a', { class: 'btn quiet', href: `#p/${ctx.project.id}/installation`, text: 'Vérifier le code de suivi' }),
    year: () => (draft.period === '12m' ? null : quick('Voir les 12 derniers mois', () => { draft.period = '12m'; draft.interval = 'month'; })),
    month: () => quick('Compter par mois', () => { draft.interval = 'month'; }),
    days: () => (draft.period === '30d' ? null : quick('Voir les 30 derniers jours', () => { draft.period = '30d'; draft.interval = ''; })),
    unfilter: () => quick('Retirer les conditions', () => { draft.groups = []; draft.series.forEach((one) => { one.filters = []; }); }),
    unsplit: () => (draft.by.length ? quick('Retirer la répartition', () => { draft.by = []; }) : null),
    total: () => quick('Compter le nombre de fois', () => { draft.series.forEach((one) => { if (onProperty(one.math)) one.math = 'total'; }); }),
    retry: () => h('button', { class: 'btn quiet', type: 'button', text: 'Réessayer', onclick: () => compute() }),
    list: () => h('a', { class: 'btn quiet', href: ctx.href({ id: null, def: null }), text: 'Toutes les analyses' }),
  };
  function quick(text, act) {
    return h('button', { class: 'btn quiet', type: 'button', text, onclick: () => { act(); touched(text, { shape: true }); } });
  }
  const message = (text, actions, alert = false) => h('div', { class: 'empty', role: alert ? 'alert' : null }, h('p', { text: fr(text) }), h('div', { class: 'row-actions' }, actions.map((key) => ACTIONS[key]())));

  function drawFailure(error) {
    const closed = error.status === 403 && exempt;
    const long = typeof draft.period === 'object' && daysBetween(draft.period.from, draft.period.to) >= LONGEST;
    const ways = error.code === 'too_heavy' ? ['days', 'unsplit'] : closed ? ['list'] : long ? ['year'] : !error.status || error.status >= 500 ? ['retry'] : [];
    const said = message(error.message, ways, true);
    if (closed) said.append(h('p', {}, h('a', { href: GUIDE, target: '_blank', rel: 'noreferrer', text: 'Ce que ferme la mesure sans bandeau' })));
    present(said);
    live.textContent = '';
    drawActions();
  }

  const shownView = () => viewOf(answer, { ...source, look: { ...draft.look, targets: marksOf(draft.look) } }, goals);

  function drawAnswer() {
    const { query } = state();
    shownLook = JSON.stringify(query?.look);
    const view = shownView();
    followAnswer(view);
    drawActions();
    const empty = emptiness(view);
    if (empty) {
      present(message(empty.text, empty.actions));
      live.textContent = empty.text;
      return;
    }
    const chart = chartOf(view, titleOf(source, goals));
    const read = notes(view);
    present(
      draft.look.chart === 'number' ? null : figures(view), chart,
      h('p', { class: 'hint pad', text: legendText(view) }),
      summaryTable(view), detailTable(view),
      read.length ? h('ul', { class: 'notes' }, read.map((text) => h('li', { text }))) : null,
      h('p', { class: 'hint pad' }, `Calculé à ${new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit' }).format(new Date(answer.computed_at))}. `,
        h('button', { class: 'link', type: 'button', name: 'refaire', text: 'Refaire le calcul', onclick: () => compute(true) })),
    );
    live.textContent = [said, sentence(view)].filter(Boolean).join('. ');
    said = '';
  }

  // ——— Champs ———

  const options = (choices, value) => choices.map(([key, label]) => (Array.isArray(label)
    ? h('optgroup', { label: key }, options(label, value)) : h('option', { value: key, text: label, selected: String(key) === String(value) })));
  /** Liste de choix. `about` précise, pour un lecteur d'écran, de quelle série ou condition elle parle. */
  const pick = (field, label, choices, value, set, { about = '', shape = true, bare = false } = {}) => {
    const control = h('select', { class: 'field', name: field, 'aria-label': about || bare ? `${label}${about}` : null, onchange: (event) => { set(event.target.value); touched(field, { shape }); } }, options(choices, value));
    return bare ? control : h('label', { class: 'setting' }, h('span', { text: label }), control);
  };
  const type = (field, label, value, set, { about = '', bare = false, ...attrs } = {}) => {
    const control = h('input', { class: 'field', name: field, value, autocomplete: 'off', spellcheck: 'false', 'aria-label': about || bare ? `${label}${about}` : null, ...attrs, oninput: (event) => { set(event.target.value); touched(field, { typed: true }); } });
    return bare ? control : h('label', { class: 'setting' }, h('span', { text: label }), control);
  };
  /** Un nombre à saisir. Illisible, il le dit sous son champ : la condition ou le repère attendent, sans rien effacer. */
  const amount = (field, label, value, set, attrs = {}) => {
    const wrong = h('p', { class: 'wrong', id: `erreur-${field}`, text: 'Écrivez un nombre, par exemple 1200,50.' });
    const judge = () => {
      const bad = control.value.trim() !== '' && plainNumber(control.value) === null;
      wrong.hidden = !bad;
      if (bad) { control.setAttribute('aria-invalid', 'true'); control.setAttribute('aria-describedby', wrong.id); } else { control.removeAttribute('aria-invalid'); control.removeAttribute('aria-describedby'); }
    };
    const control = type(field, label, value, set, { bare: true, inputmode: 'decimal', maxlength: 40, ...attrs });
    // Pendant la saisie, un signe moins seul n'est pas encore une faute ; corrigé, le nombre n'en est plus une. Le
    // message pousse ce qui suit : il attend la fin du clic qui a fait quitter le champ, ou le clic se perdrait.
    control.addEventListener('change', () => released(judge));
    control.addEventListener('input', () => { if (!wrong.hidden) judge(); });
    judge();
    return h('div', { class: 'amount' }, control, wrong);
  };
  const act = (field, text, run, focus, attrs = {}) => h('button', { class: 'link', type: 'button', name: field, text, onclick: () => { run(); touched(field, { shape: true, focus }); }, ...attrs });
  const remove = (field, about, run, focus) => act(field, 'Retirer', run, focus, { 'aria-label': `Retirer ${about}` });

  /** Une ou plusieurs valeurs, l'une ou l'autre. `most` : leur nombre, au plus ; `extra` : une ligne de plus. */
  function several(field, values, input, { about, most = LIMITS.values, extra = null }) {
    // Le bouton paraît dès que la dernière valeur est saisie : un champ vide de plus n'aiderait à rien.
    const more = act(`${field}.ajouter`, 'Ou…', () => values.push(''), `${field}.${values.length}`, { 'aria-label': `Ajouter une valeur${about}` });
    const settle = () => { more.hidden = values.length >= most || !values.every(Boolean); };
    settle();
    return h('div', { class: 'several' },
      values.map((value, i) => h('div', { class: 'one' }, input(`${field}.${i}`, value, (next) => { values[i] = next; settle(); }),
        values.length > 1 ? remove(`${field}.${i}.retirer`, `la valeur ${i + 1}${about}`, () => values.splice(i, 1), `${field}.0`) : null)),
      extra, more);
  }

  // ——— Au-dessus du graphique : période, découpage, comparaison, affichage ———

  /** Les choix qui dépendent de la réponse. Un cumul, un empilement ou des parts additionnent : ils se ferment quand
   *  elle ne s'additionne pas. Lisser demande des jours. */
  function followAnswer(view) {
    const smooth = settings.querySelector('[name="look.smooth"]');
    if (smooth) smooth.closest('label').hidden = !smooths(view);
    const average = settings.querySelector('[name="look.figure"] [value="average"]');
    if (average) average.textContent = `Moyenne ${PER_STEP[view.answer.interval]}`;
    const closed = !addsUp(view);
    for (const option of controls.querySelectorAll('[name="chart"] option')) {
      const off = closed && SUMS.some(([key]) => key === option.value) && !(option.value === 'area' && view.drawn.length === 1);
      option.disabled = off && !option.selected;
      option.title = off ? 'Ces nombres ne s’additionnent pas' : '';
    }
  }

  function drawControls() {
    const custom = typeof draft.period === 'object';
    const people = draft.kind !== 'trends' || draft.series.some((one) => one.math.startsWith('active_'));
    const steps = INTERVALS.filter(([key]) => key !== 'hour' || (!exempt && !people));
    const charts = draft.kind === 'trends' ? [...CHARTS, ['Qui additionnent', SUMS]] : CHARTS.filter(([key]) => ['line', 'bars', 'table'].includes(key));
    const day = (key, label) => h('label', { class: 'setting' }, h('span', { text: label }), h('input', { class: 'field', type: 'date', name: key, value: draft.period[key], onchange: (event) => {
      // Une année tapée chiffre par chiffre passe par l'an 2, 20 et 202.
      if (!validDay(event.target.value) || event.target.value < '2000') return;
      const next = { ...draft.period, [key]: event.target.value };
      // Une date qui passe l'autre l'entraîne : la période reste toujours lisible.
      if (next.from > next.to) next[key === 'from' ? 'to' : 'from'] = event.target.value;
      draft.period = next;
      for (const side of ['from', 'to']) controls.querySelector(`[name="${side}"]`).value = next[side];
      touched(key, { typed: true });
    } }));
    controls.replaceChildren(...[
      pick('period', 'Période', PERIODS, custom ? 'custom' : draft.period, (value) => { draft.period = value === 'custom' ? { from: answer?.from ?? recentDay(30), to: answer?.to ?? recentDay(0) } : value; }),
      custom ? day('from', 'Du') : null, custom ? day('to', 'Au') : null,
      pick('interval', 'Découpage', steps, draft.interval, (value) => { draft.interval = value; }),
      draft.kind === 'trends' ? pick('compare', 'Comparer à', COMPARES, draft.compare, (value) => { draft.compare = value; }) : null,
      draft.kind === 'lifecycle' ? null : pick('chart', 'Affichage', charts, draft.look.chart, (value) => { draft.look.chart = value; }),
    ].filter(Boolean));
  }
  const recentDay = (ago) => new Date(Date.now() - ago * 86_400_000).toISOString().slice(0, 10);

  // ——— Réglages ———

  const drawTodo = (query, missing) => { todo.textContent = missing.length ? fr(`À compléter : ${[...new Set(missing)].join(' ; ')}.${query ? ' Le reste est calculé.' : ''}`) : ''; };

  /** Propriétés d'une condition ou d'une répartition ; celles des événements et des personnes arrivent du catalogue. */
  const properties = { event: [], person: [] };
  function propertyChoices(current) {
    const encode = (on, key) => `${on}:${key}`;
    const group = (on, keys) => keys.map((key) => [encode(on, key), propertyName({ on, key })]);
    const own = (on) => {
      const keys = properties[on].map((one) => one.key);
      if (current?.on === on && current.key && !keys.includes(current.key)) keys.unshift(current.key);
      return [...group(on, keys), [encode(on, ''), on === 'event' ? 'Autre propriété d’événement…' : 'Autre propriété de personne…']];
    };
    return [['Visite', group('session', SESSION_KEYS)], ['Page', group('page', PAGE_KEYS)], ['Événement', own('event')], ['Personne', own('person')]];
  }
  /** Change la propriété ou la comparaison d'une condition. Chaque flèche du clavier choisit : traverser la liste ne
   *  doit rien effacer, et revenir sur ses pas rend ce qui était saisi. */
  function turn(one, next) {
    one.shelf ??= new Map();
    // Une propriété dont on tape le nom a une seule place, quel que soit ce nom.
    const what = () => `${one.on}:${one.free ? '' : one.key}`;
    const at = () => `${what()}:${kindOf(one.op)}`;
    const subject = what();
    one.shelf.set(at(), { values: one.values, unset: one.unset }).set(subject, { op: one.op, key: one.key });
    next();
    const now = what();
    if (now !== subject) {
      const left = one.shelf.get(now);
      if (left) Object.assign(one, left);
      const { ops } = opsOf(one);
      if (!ops.some(([, group]) => group.some(([op]) => op === one.op))) one.op = 'is';
    }
    const kept = one.shelf.get(at());
    // Un nombre écrit pour « est » vaut aussi pour « est plus grand que ».
    const same = now === subject && kindOf(one.op) === 'number' && plainNumber(one.values[0] ?? '') !== null ? [one.values[0]] : [''];
    [one.values, one.unset] = [kept?.values ?? same, kept?.unset];
    while (one.values.length < (one.op === 'between' ? 2 : 1)) one.values.push('');
  }

  /** Choix d'une propriété, et son nom à taper quand le catalogue ne la connaît pas. */
  function property(field, label, one, about) {
    const set = (value) => { const at = value.indexOf(':'); Object.assign(one, { on: value.slice(0, at), key: value.slice(at + 1), free: at === value.length - 1 }); };
    return [
      pick(field, label, propertyChoices(one), one.free ? `${one.on}:` : `${one.on}:${one.key}`, (value) => ('op' in one ? turn(one, () => set(value)) : set(value)), { about, bare: true }),
      one.free ? type(`${field}.nom`, 'Nom de la propriété', one.key, (value) => { one.key = value; }, { about, bare: true, placeholder: 'Nom exact…', maxlength: 200 }) : null,
    ];
  }

  function condition(field, list, i, about, back) {
    const one = list[i];
    const which = `, condition ${i + 1}${about}`;
    const { listed, ops } = opsOf(one);
    const kind = kindOf(one.op);
    const value = (name_, current, set) => {
      if (listed) return pick(name_, 'Valeur', [['', 'Choisir…'], ...Object.entries(listed)], current, set, { about: which, bare: true });
      if (kind === 'date') return h('input', { class: 'field', type: 'date', name: name_, value: current, 'aria-label': `Date${which}`, onchange: (event) => { set(event.target.value); touched(name_); } });
      if (kind === 'number') return amount(name_, 'Valeur', current, set, { about: which, placeholder: '0' });
      const hint = one.key && !['matches', 'not_matches'].includes(one.op) ? suggest(`${one.on}:${one.key}`, () => known.values(one.on, one.key)) : null;
      return type(name_, 'Valeur', current, set, { about: which, bare: true, list: hint, maxlength: 1000, placeholder: 'Valeur…' });
    };
    const values = `${field}.${i}.valeur`;
    const [subject, named] = property(`${field}.${i}.quoi`, 'Propriété', one, which);
    const unset = one.unset ? h('div', { class: 'one' }, h('span', { text: 'ou (non renseigné)' }), remove(`${values}.vide.retirer`, `« non renseigné »${which}`, () => { one.unset = false; }, `${values}.0`)) : null;
    return h('li', { class: 'condition' }, subject, remove(`${field}.${i}.retirer`, `la condition ${i + 1}${about}`, () => list.splice(i, 1), back), named,
      pick(`${field}.${i}.op`, 'Comparaison', listed ? ops[0][1] : ops, one.op, (op) => turn(one, () => { one.op = op; }), { about: which, bare: true }),
      kind === 'none' ? null : listing(one.op) ? several(values, one.values, value, { about: which, extra: unset })
        : h('div', { class: 'several' }, one.values.slice(0, one.op === 'between' ? 2 : 1).flatMap((current, n) => [n ? h('span', { text: 'et' }) : null, value(`${values}.${n}`, current, (next) => { one.values[n] = next; })])));
  }

  const conditionCount = () => draft.groups.reduce((n, group) => n + group.filters.length, 0) + draft.series.reduce((n, one) => n + one.filters.length, 0);
  const matching = (field, owner, about) => pick(field, 'Retenir', [['all', 'toutes ces conditions'], ['any', 'au moins une de ces conditions']], owner.match, (value) => { owner.match = value; }, { about });

  function seriesBlock(one, i) {
    const about = draft.series.length > 1 ? `, série ${one.id}` : '';
    const at = `serie.${one.id}`;
    const trends = draft.kind === 'trends';
    const goalChoices = [['', goals.length ? 'Choisir…' : 'Aucun objectif sur ce site'], ...goals.map((goal) => [goal.id, goal.name])];
    if (one.goal && !goals.some((goal) => String(goal.id) === one.goal)) goalChoices.push([one.goal, 'Objectif supprimé']);
    const maths = exempt ? COUNTS : [...COUNTS, ['Par personne', PEOPLE_COUNTS], ['Calcul sur une propriété', NUMBERS]];
    const numbers = () => properties.event.filter((item) => item.numeric).map((item) => item.key);
    return h('li', { class: 'series' },
      draft.series.length > 1 ? h('div', { class: 'series-head' }, h('b', { text: one.id }), h('span', { text: seriesName(one, goals, draft.kind) }),
        remove(`${at}.retirer`, `la série ${one.id}`, () => {
          draft.series.splice(i, 1);
          const left = draft.formulas.filter((formula) => !(formula.expr.match(/[A-Z]/g) ?? []).includes(one.id));
          const fewer = left.length < draft.formulas.length;
          draft.formulas = left;
          if (fewer) plainUnit();
        }, 'serie.ajouter')) : null,
      pick(`${at}.quoi`, 'Que mesurer', TARGETS, one.what, (value) => {
        // Un événement se compte d'abord par fois ; passer dessus sans s'y arrêter ne change pas ce qu'on comptait.
        if (value === 'event' && one.math === 'sessions') Object.assign(one, { math: 'total', lent: true });
        else if (one.lent) Object.assign(one, { math: 'sessions', lent: false });
        one.what = value;
      }, { about }),
      one.what === 'page' ? type(`${at}.page`, 'Page', one.page, (value) => { one.page = value.trim(); }, { about, placeholder: '/contact…', list: suggest('pages', known.pages), inputmode: 'url', maxlength: 1024 }) : null,
      one.what === 'event' ? h('div', { class: 'setting' }, h('span', { text: 'Événement' }), several(`${at}.evenement`, one.events, (name_, value, set) => type(name_, 'Événement', value, set, {
        about, bare: true, placeholder: 'Nom de l’événement…', maxlength: 200, list: suggest('events', known.events, (event) => (event === '$pageview' ? 'Page vue' : null)),
      }), { about, most: exempt ? 1 : LIMITS.values })) : null,
      one.what === 'goal' ? pick(`${at}.objectif`, 'Objectif', goalChoices, one.goal, (value) => { one.goal = value; }, { about }) : null,
      trends ? pick(`${at}.compter`, 'Compter', maths, one.math, (value) => Object.assign(one, { math: value, lent: false }), { about }) : null,
      trends && onProperty(one.math) ? type(`${at}.propriete`, 'Propriété numérique', one.property, (value) => { one.property = value; }, {
        about, placeholder: 'montant…', maxlength: 200, list: suggest('numbers', async () => { await loaded; return numbers(); }),
      }) : null,
      one.filters.length ? h('ul', { class: 'conditions' }, one.filters.map((_, n) => condition(`${at}.si`, one.filters, n, about, `${at}.si.ajouter`))) : null,
      !exempt && (draft.series.length > 1 || one.filters.length) && conditionCount() < LIMITS.conditions
        ? act(`${at}.si.ajouter`, 'Seulement si…', () => one.filters.push(blankCondition()), `${at}.si.${one.filters.length}.quoi`, { 'aria-label': `Ajouter une condition à la série ${one.id}` }) : null);
  }

  function addSeries() {
    // Après Z, la première lettre libre : aucune formule ne la cite plus.
    letter += 1;
    const id = LETTERS[letter] ?? LETTERS.find((one) => !draft.series.some((s) => s.id === one));
    draft.series.push({ ...blankSeries(id), math: draft.kind === 'trends' ? draft.series.at(-1)?.math ?? 'sessions' : 'total', property: '', what: 'page' });
    return id;
  }

  /** « Part de A sur B » : le calcul le plus demandé, sans rien écrire. */
  const RATE = /^([A-Z])\s*\/\s*([A-Z])\s*\*\s*100$/;
  function formulaBlock(one, i) {
    const about = `, calcul ${i + 1}`;
    const at = `calcul.${one.id}`;
    const rate = one.expr.match(RATE);
    const ids = draft.series.map((s) => [s.id, `${s.id} : ${seriesName(s, goals)}`]);
    const drop = remove(`${at}.retirer`, `le calcul ${i + 1}`, () => {
      draft.formulas.splice(i, 1);
      plainUnit();
    }, 'serie.ajouter');
    return h('li', { class: 'series' }, h('div', { class: 'series-head' }, h('span', { text: rate ? 'Taux' : 'Calcul entre séries' }), drop),
      ...(rate ? [
        pick(`${at}.part`, 'Part de', ids, rate[1], (value) => { one.expr = `${value}/${rate[2]}*100`; }, { about }),
        pick(`${at}.sur`, 'Sur', ids, rate[2], (value) => { one.expr = `${rate[1]}/${value}*100`; }, { about }),
      ] : [type(`${at}.expr`, 'Calcul', one.expr, (value) => { one.expr = value.toUpperCase(); }, { about, placeholder: '(A-B)/A*100…', maxlength: 200 })]),
      type(`${at}.nom`, 'Nom affiché', one.label, (value) => { one.label = value; }, { about, maxlength: 100, placeholder: 'Facultatif…' }));
  }
  const addFormula = (expr) => {
    const id = Array.from({ length: 9 }, (_, i) => `F${i + 1}`).find((one) => !draft.formulas.some((formula) => formula.id === one));
    draft.formulas.push({ id, expr, label: '' });
  };

  /** Change de type. L'affichage de chacun lui est propre : l'unité d'un taux, ou un lissage, n'y survit pas ; il
   *  revient avec lui. */
  const looks = new Map();
  /** Le dernier taux retiré emporte son unité, même rangée avec un autre type d'analyse. */
  function plainUnit() {
    if (draft.formulas.length) return;
    for (const look of [draft.look, looks.get('trends')?.look]) if (look?.format === 'percent') look.format = 'number';
  }
  function changeKind(kind) {
    looks.set(draft.kind, { look: draft.look, interval: draft.interval });
    const back = looks.get(kind);
    const only = kind !== 'trends' && draft.interval === 'hour' ? 'day' : draft.interval;
    draft.interval = back?.interval === 'hour' ? 'hour' : only;
    draft.look = back?.look ?? { chart: kind === 'stickiness' ? 'bars' : 'line', format: 'number', targets: [] };
    draft.kind = kind;
  }

  function drawSettings() {
    settings.hidden = !open;
    grid.classList.toggle('editing', open);
    if (!open) return;
    const advanced = settings.querySelector('.advanced')?.open ?? after.advanced;
    const trends = draft.kind === 'trends';
    const lifecycle = draft.kind === 'lifecycle';
    const { look } = draft;
    const filters = draft.groups.flatMap((group) => group.filters);
    const part = (title, ...children) => h('div', { class: 'part' }, h('h3', { text: title }), ...children);
    const nextGroup = () => { if (!draft.groups.length) draft.groups.push({ match: 'all', filters: [] }); };

    settings.replaceChildren(...[
      exempt ? null : pick('kind', 'Type d’analyse', KINDS.map(([key, label]) => [key, fr(label)]), draft.kind, changeKind),
      part('Ce qui est mesuré',
        h('ul', { class: 'series-list' }, (lifecycle ? draft.series.slice(0, 1) : draft.series).map(seriesBlock), trends ? draft.formulas.map(formulaBlock) : null),
        lifecycle ? null : h('div', { class: 'adds' },
          draft.series.length < LIMITS.series ? h('button', { class: 'btn quiet', type: 'button', name: 'serie.ajouter', text: 'Ajouter une série', onclick: () => { const id = addSeries(); touched('serie.ajouter', { shape: true, focus: `serie.${id}.quoi` }); } }) : null,
          trends && draft.series.length > 1 && draft.formulas.length < LIMITS.formulas ? h('button', { class: 'btn quiet', type: 'button', name: 'taux.ajouter', text: 'Ajouter un taux', onclick: () => {
            addFormula(`${draft.series[1].id}/${draft.series[0].id}*100`);
            look.format = 'percent';
            touched('taux.ajouter', { shape: true, focus: `calcul.${draft.formulas.at(-1).id}.part` });
          } }) : null)),
      exempt ? h('p', { class: 'hint flush' }, 'Conditions et répartitions sont fermées sur un site mesuré sans bandeau. ', h('a', { href: GUIDE, target: '_blank', rel: 'noreferrer', text: 'Pourquoi ?' })) : part('Seulement si…',
        draft.groups.length > 1 ? pick('groupes', 'Retenir', [['all', 'tous ces groupes'], ['any', 'au moins un de ces groupes']], draft.match, (value) => { draft.match = value; }) : null,
        draft.groups.map((group, n) => {
          const about = draft.groups.length > 1 ? `, groupe ${n + 1}` : '';
          return h('div', { class: draft.groups.length > 1 ? 'group' : null },
            group.filters.length > 1 ? matching(`groupe.${n}`, group, about) : null,
            h('ul', { class: 'conditions' }, group.filters.map((_, i) => condition(`si.${n}`, group.filters, i, about, `si.${n}.ajouter`))),
            conditionCount() < LIMITS.conditions ? act(`si.${n}.ajouter`, 'Ajouter une condition', () => group.filters.push(blankCondition()), `si.${n}.${group.filters.length}.quoi`, { 'aria-label': `Ajouter une condition${about}` }) : null);
        }),
        draft.groups.length ? null : act('si.0.ajouter', 'Ajouter une condition', () => { nextGroup(); draft.groups[0].filters.push(blankCondition()); }, 'si.0.0.quoi'),
        filters.length && draft.groups.length < 5 ? act('groupe.ajouter', 'Ajouter un groupe', () => draft.groups.push({ match: 'all', filters: [blankCondition()] }), `si.${draft.groups.length}.0.quoi`) : null),
      exempt || !trends ? null : part('Répartir par',
        h('ul', { class: 'conditions' }, draft.by.map((one, i) => {
          const [subject, named] = property(`par.${i}`, 'Répartir par', one, `, critère ${i + 1}`);
          return h('li', { class: 'condition' }, subject, remove(`par.${i}.retirer`, `le critère ${i + 1}`, () => draft.by.splice(i, 1), 'par.ajouter'), named);
        })),
        draft.by.length < LIMITS.criteria ? act('par.ajouter', draft.by.length ? 'Croiser avec…' : 'Choisir un critère', () => {
          if (!draft.by.length) draft.limit = 5;
          const free = SESSION_KEYS.find((key) => !draft.by.some((one) => one.on === 'session' && one.key === key));
          draft.by.push({ on: 'session', key: free });
        }, `par.${draft.by.length}`) : null,
        draft.by.length ? pick('par.limite', 'Valeurs montrées', [3, 5, 10, 20, 50].concat([3, 5, 10, 20, 50].includes(draft.limit) ? [] : [draft.limit]).map((n) => [n, `Les ${n} premières`]), draft.limit, (value) => { draft.limit = Number(value); }) : null),
      h('details', { class: 'advanced', open: advanced }, h('summary', { text: 'Plus de réglages' }),
        trends && draft.series.length && draft.formulas.length < LIMITS.formulas ? act('calcul.ajouter', 'Ajouter un calcul entre séries', () => addFormula(''), null) : null,
        draft.series.map((one) => (lifecycle ? null : type(`serie.${one.id}.nom`, draft.series.length > 1 ? `Nom affiché de ${one.id}` : 'Nom affiché de la série', one.label, (value) => { one.label = value; }, { maxlength: 100, placeholder: seriesName({ ...one, label: '' }, goals, draft.kind) }))),
        pick('look.format', draft.formulas.length ? 'Unité du calcul' : 'Unité', [['number', 'Nombre'], ['percent', 'Pourcentage'], ['euro', 'Euros'], ['seconds', 'Durée, en secondes']], look.format, (value) => { look.format = value; }),
        pick('look.decimals', 'Décimales', [['', 'Automatique'], ...[0, 1, 2, 3, 4].map((n) => [n, String(n)])], look.decimals ?? '', (value) => { look.decimals = value === '' ? null : Number(value); }),
        h('div', { class: 'pair' }, type('look.prefix', 'Texte avant', look.prefix ?? '', (value) => { look.prefix = value; }, { maxlength: 12 }), type('look.suffix', 'Texte après', look.suffix ?? '', (value) => { look.suffix = value; }, { maxlength: 12 })),
        look.chart === 'number' ? pick('look.figure', 'Chiffre montré', [['total', 'Total de la période'], ['average', `Moyenne ${PER_STEP[answer?.interval ?? (draft.interval || 'day')]}`], ['last', 'Dernière valeur']], look.figure ?? 'total', (value) => { look.figure = value; }) : null,
        trends ? pick('look.smooth', 'Lisser la courbe', [['', 'Non'], [7, 'Sur 7 jours'], [28, 'Sur 28 jours']], look.smooth ?? '', (value) => { look.smooth = value ? Number(value) : null; }) : null,
        ['number', 'totals', 'shares', 'table'].includes(look.chart) ? null : h('label', { class: 'check' }, h('input', { type: 'checkbox', name: 'look.values', checked: Boolean(look.values), onchange: (event) => { look.values = event.target.checked; touched('look.values'); } }), h('span', { text: 'Écrire les valeurs sur le graphique' })),
        h('ul', { class: 'conditions' }, look.targets.map((target, i) => h('li', { class: 'condition' },
          type(`repere.${i}.nom`, 'Nom du repère', target.label, (value) => { target.label = value; }, { about: ` ${i + 1}`, bare: true, maxlength: 100, placeholder: 'Objectif…' }),
          remove(`repere.${i}.retirer`, `le repère ${i + 1}`, () => look.targets.splice(i, 1), 'repere.ajouter'),
          amount(`repere.${i}.valeur`, 'Valeur du repère', target.text, (value) => { target.text = value; }, { about: ` ${i + 1}`, placeholder: '100' })))),
        look.targets.length < LIMITS.targets ? act('repere.ajouter', 'Tracer un repère', () => look.targets.push({ label: '', text: '' }), `repere.${look.targets.length}.nom`) : null),
    ].filter(Boolean));
  }

  // ——— En-tête : nom, enregistrement, partage ———

  const notice = h('p', { class: 'error', role: 'alert' });
  const title = canWrite
    ? h('input', { class: 'field insight-name', name: 'nom', value: name, maxlength: 100, autocomplete: 'off', 'aria-label': 'Nom de l’analyse', oninput: (event) => { name = event.target.value; drawActions(); } })
    : h('h2', { class: 'insight-name', text: name });
  const actions = h('div', { class: 'insight-actions' });
  heading.append(title, actions, notice);

  async function save(copy) {
    const { query, missing } = state();
    if (!query || missing.length) {
      open = true;
      redraw();
      drawActions();
      notice.textContent = fr(`À compléter avant d’enregistrer : ${[...new Set(missing)].join(' ; ')}.`);
      return;
    }
    const own = name.trim() || proposed(query, goals);
    const update = saved && !copy;
    // Seul ce qui a changé ici part : l'analyse a pu être modifiée ailleurs entre-temps.
    const change = update ? { ...(own !== saved.name ? { name: own } : {}), ...(JSON.stringify(query) !== reference ? { query } : {}) }
      : { name: copy && own === saved?.name ? `${own.slice(0, 92)} (copie)` : own, query };
    const pressed = document.activeElement?.getAttribute('name');
    notice.textContent = '';
    // Un réglage changé pendant l'envoi serait perdu.
    heading.inert = grid.inert = true;
    try {
      const done = await api(`${root}/insights${update ? `/${saved.id}` : ''}`, { method: update ? 'PATCH' : 'POST', body: change });
      if (ctx.stale()) return;
      // L'adresse courte remplace celle qui portait la définition : elle reste juste quand l'analyse change.
      history.replaceState(null, '', ctx.href({ id: done.id, def: null }));
      lastField = null;
      // Le serveur a réécrit la définition, ou quelqu'un d'autre l'a changée depuis : l'éditeur repart d'elle.
      if (canonical(done.query) !== JSON.stringify(query)) {
        const elsewhere = update && !change.query;
        return editor(ctx, body, { draft: draftOf(done.query), saved: done, goals, canWrite, exempt, focus: 'modifier', after: {
          told: elsewhere ? 'Enregistrée, avec les réglages changés entre-temps' : 'Enregistrée', open, advanced: settings.querySelector('.advanced')?.open,
        } });
      }
      [saved, reference, name, told] = [done, canonical(done.query), done.name, 'Enregistrée'];
      title.value = name;
      drawActions();
      live.textContent = 'Analyse enregistrée.';
    } catch (error) {
      if (error.status === 401) return ctx.fail(body)(error);
      notice.textContent = error.message;
    } finally {
      heading.inert = grid.inert = false;
      if (!ctx.stale() && pressed && document.activeElement === document.body) (heading.querySelector(`[name="${pressed}"]`) ?? heading.querySelector('[name="modifier"]'))?.focus();
    }
  }

  function drawActions() {
    const { query } = state();
    const changed = dirty(query);
    if (canWrite) title.placeholder = proposed(query, goals); else if (!saved) title.textContent = proposed(query, goals);
    const held = actions.contains(document.activeElement) ? document.activeElement.getAttribute('name') : null;
    const button = (key, text, onclick, attrs = {}) => h('button', { class: 'btn quiet', type: 'button', name: key, text, onclick, ...attrs });
    actions.replaceChildren(...[
      told && !changed ? h('span', { class: 'told', text: told }) : null,
      canWrite && changed ? button('enregistrer', 'Enregistrer', () => save(false), { class: 'btn' }) : null,
      canWrite && saved && changed ? button('copie', 'Enregistrer une copie', () => save(true)) : null,
      saved && changed ? h('a', { class: 'btn quiet', href: ctx.href({ id: saved.id, def: null }), text: 'Annuler les changements', onclick: (event) => {
        // L'adresse peut déjà être celle-là, quand seul le nom a changé.
        event.preventDefault();
        history.pushState(null, '', ctx.href({ id: saved.id, def: null }));
        editor(ctx, body, { draft: draftOf(saved.query), saved, goals, canWrite, exempt, focus: 'modifier' });
      } }) : null,
      button('modifier', open ? 'Masquer les réglages' : 'Modifier', () => { open = !open; redraw(open ? null : 'modifier'); drawActions(); if (open) settings.querySelector('select, input')?.focus(); }, { 'aria-expanded': String(open), 'aria-controls': 'reglages' }),
      button('lien', 'Copier le lien', async (event) => {
        const { target } = event;
        if (location.href.length > LONG_LINK) { notice.textContent = canWrite ? 'Cette adresse est trop longue pour certaines messageries : enregistrez l’analyse, son lien sera court.' : 'Cette adresse est longue : une messagerie peut la couper.'; }
        try { await navigator.clipboard.writeText(location.href); target.textContent = 'Lien copié'; } catch { target.textContent = 'Copiez l’adresse de la page'; }
        live.textContent = target.textContent;
      }),
      answer ? button('csv', 'Télécharger (CSV)', () => {
        const view = shownView();
        const file = (name.trim() || titleOf(source, goals)).normalize('NFKD').replace(/\p{M}/gu, '').replace(/\W+/g, '-').replace(/^-+|-+$/g, '').toLowerCase();
        download(`${file || 'analyse'}.csv`, csvOf(view));
      }) : null,
      canWrite && saved ? button('supprimer', 'Supprimer', async () => {
        if (!confirm(`Supprimer l’analyse « ${saved.name} » ?`)) return;
        try { await api(`${root}/insights/${saved.id}`, { method: 'DELETE' }); location.hash = ctx.href({ id: null, def: null }); } catch (error) { notice.textContent = error.message; }
      }, { class: 'btn quiet danger' }) : null,
    ].filter(Boolean));
    if (held) (actions.querySelector(`[name="${held}"]`) ?? actions.querySelector('[name="modifier"]')).focus();
  }

  const loaded = Promise.all(['event', 'person'].map((on) => known.properties(on).then((list) => { properties[on] = list; }))).then(() => {
    if (!ctx.stale() && open && !exempt) redraw();
  });
  drawControls();
  drawSettings();
  drawActions();
  const { query, missing } = state();
  drawTodo(query, missing);
  outcome.replaceChildren(h('p', { class: 'empty', text: 'Calcul…' }));
  if (focus) body.querySelector(`[name="${focus}"]`)?.focus();
  compute();
}
