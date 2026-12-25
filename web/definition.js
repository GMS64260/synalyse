// Définition d'une analyse (docs/analyses.md) : ce que l'API reçoit, et le brouillon qu'un éditeur en tient. Rien ici
// ne touche à la page.

import { STEP_NAMES, propertyName, propertyWord, seriesName } from './answer.js';
import { conditionsOf } from './entonnoir.js';
import { formed, spreads } from './formes.js';
import { groupTypeName, valueLabel } from './labels.js';
import { endsOf } from './parcours.js';
import { USUAL_STEPS, returns } from './retention.js';
import { count, cut, dayLabel, longYear, validDay } from './ui.js';

export const KIND_NAMES = { trends: 'Tendances', stickiness: 'Assiduité', lifecycle: 'Cycle de vie', funnel: 'Entonnoir', retention: 'Rétention', paths: 'Parcours' };
/** Étapes d'un parcours, et pages nommées à chacune, quand rien n'est dit (src/analysis/paths.rs). */
const [USUAL_DEPTH, USUAL_NODES] = [5, 6];
/** Pas suivis par une rétention, au plus (src/analysis/retention.rs). */
const MOST_STEPS = 31;
/** Tranches d'une répartition, au plus (src/analysis/insight.rs). */
export const BINS = [3, 5, 10, 20];
export const LETTERS = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'];
export const NUMBERS = [
  ['sum', 'Somme de…'], ['avg', 'Moyenne de…'], ['median', 'Médiane de… (la moitié est en dessous)'], ['min', 'Plus petite valeur de…'], ['max', 'Plus grande valeur de…'],
  ['p75', '75 % sont sous…'], ['p90', '90 % sont sous…'], ['p95', '95 % sont sous…'], ['p99', '99 % sont sous…'],
];
export const onProperty = (math) => NUMBERS.some(([key]) => key === math);
export const TEXT_OPS = [
  ['is', 'est'], ['is_not', 'n’est pas'], ['contains', 'contient'], ['not_contains', 'ne contient pas'], ['starts_with', 'commence par'], ['ends_with', 'finit par'],
  ['matches', 'suit le motif (regex)'], ['not_matches', 'ne suit pas le motif (regex)'],
];
export const NUMBER_OPS = [['gt', 'est plus grand que'], ['gte', 'est au moins'], ['lt', 'est plus petit que'], ['lte', 'est au plus'], ['between', 'est entre']];
export const DATE_OPS = [['before', 'est avant le'], ['after', 'est après le']];
export const PRESENCE_OPS = [['set', 'est renseigné'], ['not_set', 'n’est pas renseigné']];
/** Comparaisons à une liste de valeurs : l'une ou l'autre. */
export const listing = (op) => op === 'is' || op === 'is_not';
export const kindOf = (op) => ([['number', NUMBER_OPS], ['date', DATE_OPS], ['none', PRESENCE_OPS]].find(([, ops]) => ops.some(([key]) => key === op))?.[0] ?? 'text');

export const blankSeries = (id) => ({ id, what: 'site', page: '', events: [''], goal: '', math: 'sessions', group: '', property: '', filters: [], label: '' });
/** Étape d'un entonnoir, ou ce que vise une exclusion. */
export const blankStep = (id, what = 'page') => ({ ...blankSeries(id), what, math: 'total' });
/** Délai d'une personne pour aller au bout, celui que le serveur prend quand rien n'est dit. */
export const usualWindow = () => ({ n: '14', unit: 'day' });
export const blankCondition = () => ({ on: 'page', key: 'path', op: 'is', values: [''] });

/** Conditions de l'API, telles qu'un éditeur les tient. Une valeur vide veut dire « non renseigné ». Seule, elle se
 *  dit par une comparaison ; parmi d'autres, elle est à part : dans l'éditeur, un champ vide est un champ à remplir. */
export const conditions = (filters = []) => filters.map(({ on, key, op, values = [] }) => {
  const filled = values.filter((value) => value !== '');
  if (!listing(op) || filled.length === values.length) return { on, key, op, values: [...values] };
  return filled.length ? { on, key, op, values: filled, unset: true } : { on, key, op: op === 'is' ? 'not_set' : 'set', values: [] };
});

const OP_NAMES = Object.fromEntries([...TEXT_OPS, ...NUMBER_OPS, ...DATE_OPS, ...PRESENCE_OPS]);
/** Une condition, en quelques mots. */
export function conditionText({ on, key, op, values = [] }) {
  if (on === 'cohort') return `${values[0] === 'out' ? 'hors de' : 'dans'} la cohorte ${propertyName({ on, key })}`;
  const said = kindOf(op) === 'date' ? values.map((day) => dayLabel(day, longYear)) : values.map((value) => valueLabel({ on, key }, value));
  return [propertyName({ on, key }), OP_NAMES[op] ?? op, said.join(op === 'between' ? ' et ' : ' ou ')].filter(Boolean).join(' ');
}

/** Une série de l'API, telle qu'un éditeur la tient. */
export const seriesOf = (one, id) => ({
  id: one.id || id, what: one.events ? 'event' : one.page !== undefined ? 'page' : one.goal ? 'goal' : 'site', page: one.page ?? '', events: [...(one.events ?? [''])],
  goal: String(one.goal ?? ''), math: one.math ?? 'total', group: one.group ?? '', property: one.property?.key ?? '', filters: conditions(one.filters), label: one.label ?? '',
});

/** Affichage d'un type quand sa définition n'en dit rien ; les autres sont en courbe. */
const USUAL_CHART = { funnel: 'steps', retention: 'table', paths: 'flow' };

/** Un bout d'un parcours, ou ce qu'il passe sous silence, tel que l'éditeur le tient : une page, un événement, ou rien. */
export const blankStage = (what = '') => ({ what, page: '', event: '' });
const stageOf = (one) => ({ ...blankStage(!one ? '' : one.event === undefined ? 'page' : 'event'), ...one });
/** L'étape d'entonnoir que suit un parcours. `of` : l'entonnoir tel que l'API le lit ; `series`, ses étapes telles qu'un
 *  écran les nomme. */
const aroundOf = ({ of, step, side }) => ({ of: bareFunnel(of), step, side, across: of.across ?? 'visit', series: of.series.map((one, i) => seriesOf(one, LETTERS[i])) });
/** Un entonnoir sans ce qui ne change pas qui franchit ses étapes, sous sa forme la plus courte. */
export function bareFunnel(query) {
  const { kind, period, look, breakdown, attribution, at, timing, interval, compare, ...of } = queryOf(draftOf({ ...query, kind: 'funnel' })).query ?? query;
  return of;
}

/** Définition de l'API, mise à plat pour l'éditeur : toutes les listes y sont, même vides. */
export function draftOf(query) {
  const series = (query.series ?? []).map((one, i) => seriesOf(one, LETTERS[i]));
  const retention = query.kind === 'retention';
  // L'éditeur montre toujours un départ et un retour : sans le second, toute nouvelle visite en est un.
  if (retention && series.length === 1) series.push(blankStep(series[0].id === 'B' ? 'A' : 'B', 'site'));
  const interval = query.interval ?? (retention ? 'week' : '');
  return {
    kind: query.kind, series, shape: query.shape ?? 'series',
    group: query.group ?? '', across: query.across ?? 'visit', order: query.order ?? 'loose',
    window: query.window ? { n: String(query.window.n), unit: query.window.unit } : query.across === 'visitor' ? usualWindow() : null,
    exclude: (query.kind === 'paths' ? [] : query.exclude ?? []).map((one) => ({ ...seriesOf(one.what, ''), after: one.after || series[0].id, before: one.before || series.at(-1).id })),
    attribution: query.attribution ?? 'first', at: query.at ?? '', timing: query.timing ? { ...query.timing } : null,
    start: retention ? query.start ?? 'first_in_period' : 'first_in_period', cumulative: Boolean(query.cumulative), against: query.against ?? 'start', average: query.average ?? 'weighted',
    steps: String(query.steps ?? USUAL_STEPS[interval] ?? ''),
    ...pathOf(query.kind === 'paths' ? query : {}),
    match: query.where?.match ?? 'all',
    groups: (query.where?.groups ?? []).map((group) => ({ match: group.match ?? 'all', filters: conditions(group.filters) })),
    by: (query.breakdown?.by ?? []).map(({ on, key }) => ({ on, key })),
    limit: query.breakdown?.bins ? 10 : query.breakdown?.limit ?? 10, bins: query.breakdown?.bins ?? null,
    formulas: (query.formulas ?? []).map((one, i) => ({ id: one.id || `F${i + 1}`, expr: one.expr.toUpperCase(), label: one.label ?? '' })),
    interval, compare: query.compare ?? '', period: query.period ?? '30d',
    look: { chart: USUAL_CHART[query.kind] ?? 'line', format: 'number', ...query.look, targets: (query.look?.targets ?? []).map((one) => ({ label: one.label ?? '', text: String(one.value).replace('.', ',') })) },
  };
}

/** Vrai si elle est répartie par pays, et par rien d'autre : une carte peut la montrer. */
export const mappable = ({ kind, by, shape }) => kind === 'trends' && ['series', undefined].includes(shape) && by.length === 1 && by[0].on === 'session' && by[0].key === 'country';
/** Vrai si elle montre des lieux : la base dont ils viennent se nomme alors à côté. */
export const showsPlaces = ({ by }) => by.some((one) => one.on === 'session' && ['country', 'region', 'city'].includes(one.key));
/** Vrai si une répartition peut ranger des nombres en tranches : une seule propriété, d'un événement ou d'une personne. */
export const binnable = ({ by }) => by.length === 1 && ['event', 'person', 'group'].includes(by[0].on);
/** Mesures d'une série qui comptent des personnes, et peuvent compter des groupes à leur place. */
export const COUNTED = ['visitors', 'per_visitor', 'active_7d', 'active_30d'];

/** Réglages propres à un parcours. */
const pathOf = ({ through, start, end, exclude = [], groups = [], depth, nodes, funnel }) => ({
  through: through ?? 'pages', from: stageOf(start), to: stageOf(end), skip: exclude.map(stageOf), pool: [...groups],
  depth: String(depth ?? USUAL_DEPTH), nodes: nodes ?? USUAL_NODES, funnel: funnel ? aroundOf(funnel) : null,
});

/** Un nombre tel qu'on l'écrit, « 1 200,50 », ramené à « 1200.50 » ; null s'il est illisible. */
export function plainNumber(text) {
  const plain = text.replace(/\s/g, '').replace(',', '.');
  return plain !== '' && Number.isFinite(Number(plain)) ? plain : null;
}

/** Repères dont la valeur se lit. */
export const marksOf = ({ targets }) => targets.map(({ label, text }) => ({ label, value: Number(plainNumber(text) ?? NaN) })).filter((one) => Number.isFinite(one.value));

/** Définition à montrer (`viewOf`), quand personne ne la modifie. */
export function lookOf(query) {
  const draft = draftOf(query);
  return { ...draft, look: { ...draft.look, targets: marksOf(draft.look) } };
}

/** Condition telle que l'API l'attend, ou null si elle n'est pas finie. */
export function conditionOf({ on, key, op, values, unset }) {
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

/** Étapes d'un entonnoir sans ordre, au plus (src/insights.rs). Celles d'après restent dans le brouillon : revenir à un
 *  autre ordre les rend. */
export const ANY_ORDER = 8;
const crowded = ({ order, series }) => order === 'any' && series.length > ANY_ORDER;
/** D'où vient la valeur d'une répartition. Sans ordre, aucune étape n'est la première ni la troisième. */
export const attributionOf = ({ order, attribution }) => (order === 'any' && attribution === 'step' ? 'first' : attribution);

/** Vrai si la valeur d'une répartition peut changer d'une étape à l'autre d'un entonnoir. */
export const wavers = ({ by, across }) => by.some((one) => ['event', 'page'].includes(one.on) || (one.on === 'session' && across === 'visitor'));

/** Un bout de parcours tel que l'API l'attend ; null s'il n'est pas fini. */
export const stageQuery = ({ what, page, event }) => (what === 'page' && page.trim().startsWith('/') ? { page: page.trim() } : what === 'event' && event.trim() ? { event: event.trim() } : null);
/** Étapes qu'il faut montrer au moins : entre un départ et une arrivée, il en reste une. */
export const fewestSteps = ({ from, to, funnel }) => ((funnel ? funnel.side === 'between' : from.what && to.what) ? 3 : 2);

/** La définition d'un parcours. Un départ ou une arrivée à moitié dits en feraient un autre : il attend. */
function pathsQuery(draft, conditionsReady, missing) {
  const query = { kind: 'paths' };
  if (draft.through !== 'pages') query.through = draft.through;
  if (draft.funnel) {
    const { of, step, side } = draft.funnel;
    query.funnel = { of, step, side };
  }
  let whole = true;
  for (const [key, one, name] of draft.funnel ? [] : [['start', draft.from, 'de départ'], ['end', draft.to, 'd’arrivée']]) {
    if (!one.what) continue;
    const ready = stageQuery(one);
    if (ready) query[key] = ready; else { whole = false; missing.push(one.what === 'page' ? `la page ${name} (son adresse commence par /)` : `l’événement ${name}`); }
  }
  const skip = draft.skip.map(stageQuery);
  if (skip.includes(null)) missing.push('ce qu’il faut passer sous silence');
  if (skip.some(Boolean)) query.exclude = skip.filter(Boolean);
  const pool = draft.pool.map((one) => one.trim());
  const good = pool.filter((one) => one.startsWith('/') && one.includes('*'));
  if (good.length < pool.length) missing.push('le motif des pages à réunir (il commence par / et contient *)');
  if (good.length) query.groups = good;
  const depth = Number(plainNumber(draft.depth) ?? NaN);
  const fewest = fewestSteps(draft);
  if (Number.isInteger(depth) && depth >= fewest && depth <= 20) { if (depth !== USUAL_DEPTH) query.depth = depth; } else { whole = false; missing.push(`le nombre d’étapes, de ${fewest} à 20`); }
  if (draft.nodes !== USUAL_NODES) query.nodes = draft.nodes;
  const groups = draft.funnel ? [] : conditionsReady();
  if (groups.length) query.where = { ...(draft.match === 'any' ? { match: 'any' } : {}), groups };
  query.period = draft.period;
  const look = draft.look.chart === 'flow' ? {} : { chart: draft.look.chart };
  for (const key of ['least', 'most']) {
    const text = String(draft.look[key] ?? '').trim();
    if (!text) continue;
    const n = Number(plainNumber(text) ?? NaN);
    if (Number.isInteger(n) && n >= 0 && n < 2 ** 32) look[key] = n; else missing.push('le nombre de visites des passages à montrer');
  }
  if (Object.keys(look).length) query.look = look;
  return { query: whole ? query : null, missing };
}

/** La définition prête à partir, et ce qu'il reste à compléter : un réglage commencé ne part pas. */
export function queryOf(draft) {
  const missing = [];
  const trends = draft.kind === 'trends';
  const filters = (list, where) => list.flatMap((one) => {
    const ready = conditionOf(one);
    if (!ready) missing.push(`la condition « ${one.key ? propertyName(one) : 'propriété'} »${where}`);
    return ready ?? [];
  });
  const ready = () => draft.groups.map((group) => ({ ...(group.match === 'any' ? { match: 'any' } : {}), filters: filters(group.filters, '') })).filter((group) => group.filters.length);
  if (draft.kind === 'paths') return pathsQuery(draft, ready, missing);
  const funnel = draft.kind === 'funnel';
  const retention = draft.kind === 'retention';
  // Les heures, l'étendue et la répartition des valeurs n'ont qu'une série ; ce qu'elles n'admettent pas attend dans le
  // brouillon.
  const form = formed(draft);
  const read = (one, where) => {
    const out = one.id ? { id: one.id } : {};
    const lacks = (what) => { missing.push(`${what}${where}`); return []; };
    if (one.what === 'page') { if (!one.page.startsWith('/')) return lacks('la page (son adresse commence par /)'); out.page = one.page; }
    if (one.what === 'event') { out.events = one.events.filter(Boolean); if (!out.events.length) return lacks('l’événement'); }
    if (one.what === 'goal') { if (!one.goal) return lacks('l’objectif'); out.goal = Number(one.goal); }
    if ((trends && one.math !== 'total') || (funnel && one.math === 'first_ever')) out.math = one.math;
    if (one.group && ((trends && COUNTED.includes(one.math)) || !(trends || funnel || retention))) out.group = one.group;
    if (trends && onProperty(one.math)) {
      if (!one.property) return lacks('la propriété à calculer');
      out.property = { on: 'event', key: one.property };
    }
    const own = filters(one.filters, where);
    if (own.length) out.filters = own;
    if (one.label.trim()) out.label = one.label.trim();
    return out;
  };
  const asked = form || draft.kind === 'lifecycle' || (retention && !returns(draft) && !draft.series[1].label.trim()) ? draft.series.slice(0, 1) : draft.series;
  const series = asked.flatMap((one, i) => read(one, funnel ? ` de l’étape ${i + 1}` : retention ? [' du départ', ' du retour'][i] : draft.series.length > 1 ? ` de la série ${one.id}` : ''));
  const query = { kind: draft.kind, series, period: draft.period };
  if (form) query.shape = draft.shape;
  if (draft.interval && (!form || draft.shape === 'box')) query.interval = draft.interval;
  const groups = ready();
  if (groups.length) query.where = { ...(draft.match === 'any' ? { match: 'any' } : {}), groups };
  if (funnel) {
    if (draft.series.length < 2) missing.push('une seconde étape');
    if (crowded(draft)) missing.push(`la liste des étapes (${ANY_ORDER} au plus dans n’importe quel ordre)`);
    const steps = draft.series.map((one) => one.id);
    if (draft.across !== 'visit') query.across = draft.across;
    if (draft.across === 'visitor' && draft.group) query.group = draft.group;
    if (draft.order !== 'loose') query.order = draft.order;
    if (draft.window) {
      const n = Number(plainNumber(draft.window.n) ?? NaN);
      if (Number.isInteger(n) && n > 0) query.window = { n, unit: draft.window.unit }; else missing.push('le délai, en nombre entier');
    }
    if (draft.order === 'loose') {
      const exclude = draft.exclude.flatMap((one) => {
        const what = read({ ...one, id: '', label: '' }, ' à exclure');
        return Array.isArray(what) ? [] : [{ what, after: one.after, before: one.before }];
      });
      if (exclude.length) query.exclude = exclude;
    }
    if (draft.timing && draft.order !== 'any' && steps.indexOf(draft.timing.from) < steps.indexOf(draft.timing.to)) query.timing = draft.timing;
  }
  if (trends && !form) {
    const ids = series.map((one) => one.id);
    const formulas = draft.formulas.flatMap((one) => {
      const cited = one.expr.match(/[A-Z]/g) ?? [];
      if (!one.expr.trim()) { missing.push('le calcul entre séries'); return []; }
      if (!cited.every((letter) => draft.series.some((s) => s.id === letter))) { missing.push(`le calcul « ${one.expr} », qui cite une série absente`); return []; }
      // Une série encore à compléter manque déjà à la liste : le calcul attend avec elle.
      return cited.every((letter) => ids.includes(letter)) ? [{ id: one.id, expr: one.expr.trim(), ...(one.label.trim() ? { label: one.label.trim() } : {}) }] : [];
    });
    if (formulas.length) query.formulas = formulas;
  }
  if (retention) {
    query.start = draft.start;
    if (draft.group) query.group = draft.group;
    if (draft.cumulative) query.cumulative = true;
    if (draft.against !== 'start') query.against = draft.against;
    if (draft.average !== 'weighted') query.average = draft.average;
    const steps = Number(plainNumber(draft.steps) ?? NaN);
    if (Number.isInteger(steps) && steps >= 1 && steps <= MOST_STEPS) query.steps = steps; else missing.push(`le nombre de ${STEP_NAMES[draft.interval][1]} à suivre, de 1 à ${MOST_STEPS}`);
  }
  if ((trends && (!form || draft.shape === 'box')) || funnel || retention) {
    const by = draft.by.filter((one) => one.key).map(({ on, key }) => ({ on, key }));
    if (by.length < draft.by.length) missing.push('la propriété de la répartition');
    if (by.length) query.breakdown = draft.bins && binnable({ by }) ? { by, bins: draft.bins } : { by, limit: draft.limit };
    if (by.length && funnel && attributionOf(draft) !== 'first') {
      query.attribution = draft.attribution;
      if (draft.attribution === 'step') query.at = draft.at;
    }
    if (draft.compare && !retention && !form) query.compare = draft.compare;
  }
  const { chart, format, targets, ...rest } = draft.look;
  // Un entonnoir ou une rétention n'ont ni unité à choisir, ni courbe à lisser.
  const look = funnel || retention ? { values: rest.values } : form ? { figure: draft.shape === 'hours' ? rest.figure : null, ...(draft.shape === 'hours' ? {} : { decimals: rest.decimals, prefix: rest.prefix, suffix: rest.suffix, values: draft.shape === 'histogram' && rest.values }) } : rest;
  const kept = Object.fromEntries(Object.entries(look).filter(([, value]) => value !== null && value !== undefined && value !== '' && value !== false).sort(([a], [b]) => (a < b ? -1 : 1)));
  // Un repère se trace sur une valeur : les heures et les tranches n'ont pas d'axe où le poser.
  const marked = !form || draft.shape === 'box';
  const marks = marked ? marksOf(draft.look) : [];
  // Un entonnoir ou une rétention ne tracent leurs repères que sur leur courbe : ailleurs, leur champ n'est pas à l'écran.
  if (marked && marks.length < targets.length && (!(funnel || retention) || chart === 'line')) missing.push('la valeur du repère');
  query.look = { ...(!form && chart !== (USUAL_CHART[draft.kind] ?? 'line') ? { chart } : {}), ...(format !== 'number' && !funnel && !retention && !(form && draft.shape === 'hours') ? { format } : {}), ...kept, ...(marks.length ? { targets: marks } : {}) };
  if (!Object.keys(query.look).length) delete query.look;
  // Un entonnoir dont une étape manque en serait un autre : il attend. Une rétention aussi.
  const whole = funnel ? series.length === draft.series.length && series.length > 1 && !crowded(draft) : !retention || (series.length === asked.length && Boolean(query.steps));
  return { query: series.length && whole ? query : null, missing };
}

/** Réglages d'une tuile : les siens, puis ceux du tableau, comme le serveur les compose (src/analysis/board.rs). */
export function composed(common = {}, own = {}) {
  const replaced = (one) => (own.filters ?? []).some((mine) => mine.on === one.on && mine.key === one.key);
  return {
    period: own.period ?? common.period ?? null,
    interval: own.interval ?? (own.period ? null : common.interval ?? null),
    filters: [...(own.alone ? [] : (common.filters ?? []).filter((one) => !replaced(one))), ...(own.filters ?? [])],
  };
}

/** Vrai si un site mesuré sans bandeau peut calculer cette définition (docs/sans-bandeau.md). */
export const fitsExempt = (query) => (query.kind === 'paths' ? pathsFitExempt(query) : seriesFitExempt(query));

const pathsFitExempt = (query) => !(query.start && query.end) && [query.start, query.end].every((one) => !one || (one.page && !one.page.includes('*')))
  && !query.funnel && !query.where && !query.exclude?.length && !query.groups?.length && (query.through ?? 'pages') === 'pages' && (query.nodes ?? USUAL_NODES) === USUAL_NODES;

const seriesFitExempt = (query) => (query.kind === 'funnel' ? funnelFitsExempt(query) : query.kind === 'trends' && !query.shape) && !query.where && !query.breakdown && query.interval !== 'hour'
  && query.series.every((one) => !one.filters?.length && !one.property && ['total', 'visitors', 'sessions'].includes(one.math ?? 'total') && (one.events?.length ?? 0) <= 1);

const funnelFitsExempt = (query) => (query.across ?? 'visit') === 'visit' && (query.order ?? 'loose') === 'loose' && !query.window && !query.exclude?.length && !query.timing
  && query.series.every((one) => one.page || one.goal || one.events?.length === 1);

/** Vrai si une définition cite un objectif de son site. */
export const citesGoal = (query) => (query.series ?? query.funnel?.of.series ?? []).some((one) => one.goal);

/** Une définition sous sa forme la plus courte : deux qui disent la même chose sont alors le même texte. */
export const canonical = (query) => JSON.stringify(queryOf(draftOf(query)).query);

/** Nom proposé pour une analyse, d'après une définition complète : ce qu'elle compte, et comment elle le découpe. */
export function titleOf(draft, goals) {
  if (draft.kind === 'paths') {
    const { start, end } = endsOf(draft, goals);
    const { side } = draft.funnel ?? {};
    return cut(side === 'stopped' ? `Après l’abandon à « ${start} »` : start && end ? `De ${start} à ${end}` : end ? `Ce qui mène à ${end}` : start ? `Après ${start}` : { pages: 'Pages, depuis l’arrivée', events: 'Événements, l’un après l’autre', all: 'Pages et événements, depuis l’arrivée' }[draft.through], 100);
  }
  if (draft.kind === 'funnel') return cut(`${[draft.series[0], draft.series.at(-1)].map((one) => seriesName(one, goals, 'funnel')).join(' → ')}${draft.by.length ? `, par ${draft.by.map(propertyWord).join(' et ')}` : ''}`, 100);
  if (draft.kind === 'retention') {
    const [start, back] = draft.series.map((one) => (one.what !== 'site' ? seriesName(one, goals, 'funnel') : one.filters.length ? `Visite${conditionsOf(one)}` : ''));
    const what = start && back ? (start === back ? `${start}, encore` : `${start} → ${back}`) : start ? `après « ${start} »` : back ? `retour par « ${back} »` : '';
    return cut(`Rétention${draft.group ? ` des groupes « ${groupTypeName(draft.group)} »` : ''} par ${STEP_NAMES[draft.interval][0]}${what ? ` : ${what}` : ''}${draft.by.length ? `, par ${draft.by.map(propertyWord).join(' et ')}` : ''}`, 100);
  }
  if (formed(draft)) {
    const name = seriesName(draft.series[0], goals, spreads(draft) ? 'spread' : 'trends');
    const by = draft.shape === 'box' && draft.by.length ? `, par ${draft.by.map(propertyWord).join(' et ')}` : '';
    return cut({ hours: `${name}, selon l’heure et le jour`, box: `${name} : étendue${by}`, histogram: `${name} : répartition` }[draft.shape], 100);
  }
  const names = draft.formulas.length ? draft.formulas.map((one) => one.label || one.expr) : draft.series.map((one) => seriesName(one, goals, draft.kind));
  const what = names.length > 2 ? `${names[0]} et ${count(names.length - 1, 'autre série', 'autres séries')}` : names.join(' et ');
  const by = draft.kind === 'trends' && draft.by.length ? `, par ${draft.by.map(propertyWord).join(' et ')}` : '';
  const step = draft.interval ? ` par ${STEP_NAMES[draft.interval][0]}` : '';
  if (draft.kind === 'trends') return cut(`${what}${step}${by}`, 100);
  const all = draft.series.every((one) => one.what === 'site' && !one.label);
  return cut(`${KIND_NAMES[draft.kind]}${step}${all ? '' : ` : ${what}`}`, 100);
}
export const proposed = (query, goals) => (query ? titleOf(draftOf(query), goals) : null);
