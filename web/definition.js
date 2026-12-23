// Définition d'une analyse (docs/analyses.md) : ce que l'API reçoit, et le brouillon qu'un éditeur en tient. Rien ici
// ne touche à la page.

import { STEP_NAMES, propertyName, seriesName } from './answer.js';
import { conditionsOf } from './entonnoir.js';
import { displayLabel } from './labels.js';
import { USUAL_STEPS, returns } from './retention.js';
import { count, cut, dayLabel, longYear, validDay } from './ui.js';

export const KIND_NAMES = { trends: 'Tendances', stickiness: 'Assiduité', lifecycle: 'Cycle de vie', funnel: 'Entonnoir', retention: 'Rétention' };
/** Pas suivis par une rétention, au plus (src/analysis/retention.rs). */
const MOST_STEPS = 31;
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

export const blankSeries = (id) => ({ id, what: 'site', page: '', events: [''], goal: '', math: 'sessions', property: '', filters: [], label: '' });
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
  const said = kindOf(op) === 'date' ? values.map((day) => dayLabel(day, longYear)) : values.map((value) => displayLabel(on === 'session' ? key : '', value));
  return [propertyName({ on, key }), OP_NAMES[op] ?? op, said.join(op === 'between' ? ' et ' : ' ou ')].filter(Boolean).join(' ');
}

const seriesOf = (one, id) => ({
  id: one.id || id, what: one.events ? 'event' : one.page !== undefined ? 'page' : one.goal ? 'goal' : 'site', page: one.page ?? '', events: [...(one.events ?? [''])],
  goal: String(one.goal ?? ''), math: one.math ?? 'total', property: one.property?.key ?? '', filters: conditions(one.filters), label: one.label ?? '',
});

/** Affichage d'un type quand sa définition n'en dit rien ; les autres sont en courbe. */
const USUAL_CHART = { funnel: 'steps', retention: 'table' };

/** Définition de l'API, mise à plat pour l'éditeur : toutes les listes y sont, même vides. */
export function draftOf(query) {
  const series = query.series.map((one, i) => seriesOf(one, LETTERS[i]));
  const retention = query.kind === 'retention';
  // L'éditeur montre toujours un départ et un retour : sans le second, toute nouvelle visite en est un.
  if (retention && series.length === 1) series.push(blankStep(series[0].id === 'B' ? 'A' : 'B', 'site'));
  const interval = query.interval ?? (retention ? 'week' : '');
  return {
    kind: query.kind, series,
    across: query.across ?? 'visit', order: query.order ?? 'loose',
    window: query.window ? { n: String(query.window.n), unit: query.window.unit } : query.across === 'visitor' ? usualWindow() : null,
    exclude: (query.exclude ?? []).map((one) => ({ ...seriesOf(one.what, ''), after: one.after || series[0].id, before: one.before || series.at(-1).id })),
    attribution: query.attribution ?? 'first', at: query.at ?? '', timing: query.timing ? { ...query.timing } : null,
    start: query.start ?? 'first_in_period', cumulative: Boolean(query.cumulative), against: query.against ?? 'start', average: query.average ?? 'weighted',
    steps: String(query.steps ?? USUAL_STEPS[interval] ?? ''),
    match: query.where?.match ?? 'all',
    groups: (query.where?.groups ?? []).map((group) => ({ match: group.match ?? 'all', filters: conditions(group.filters) })),
    by: (query.breakdown?.by ?? []).map(({ on, key }) => ({ on, key })),
    limit: query.breakdown?.limit ?? 10,
    formulas: (query.formulas ?? []).map((one, i) => ({ id: one.id || `F${i + 1}`, expr: one.expr.toUpperCase(), label: one.label ?? '' })),
    interval, compare: query.compare ?? '', period: query.period ?? '30d',
    look: { chart: USUAL_CHART[query.kind] ?? 'line', format: 'number', ...query.look, targets: (query.look?.targets ?? []).map((one) => ({ label: one.label ?? '', text: String(one.value).replace('.', ',') })) },
  };
}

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

/** La définition prête à partir, et ce qu'il reste à compléter : un réglage commencé ne part pas. */
export function queryOf(draft) {
  const missing = [];
  const trends = draft.kind === 'trends';
  const filters = (list, where) => list.flatMap((one) => {
    const ready = conditionOf(one);
    if (!ready) missing.push(`la condition « ${one.key ? propertyName(one) : 'propriété'} »${where}`);
    return ready ?? [];
  });
  const funnel = draft.kind === 'funnel';
  const retention = draft.kind === 'retention';
  const read = (one, where) => {
    const out = one.id ? { id: one.id } : {};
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
  };
  const asked = draft.kind === 'lifecycle' || (retention && !returns(draft) && !draft.series[1].label.trim()) ? draft.series.slice(0, 1) : draft.series;
  const series = asked.flatMap((one, i) => read(one, funnel ? ` de l’étape ${i + 1}` : retention ? [' du départ', ' du retour'][i] : draft.series.length > 1 ? ` de la série ${one.id}` : ''));
  const query = { kind: draft.kind, series, period: draft.period };
  if (draft.interval) query.interval = draft.interval;
  const groups = draft.groups.map((group) => ({ ...(group.match === 'any' ? { match: 'any' } : {}), filters: filters(group.filters, '') })).filter((group) => group.filters.length);
  if (groups.length) query.where = { ...(draft.match === 'any' ? { match: 'any' } : {}), groups };
  if (funnel) {
    if (draft.series.length < 2) missing.push('une seconde étape');
    if (crowded(draft)) missing.push(`la liste des étapes (${ANY_ORDER} au plus dans n’importe quel ordre)`);
    const steps = draft.series.map((one) => one.id);
    if (draft.across !== 'visit') query.across = draft.across;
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
  }
  if (retention) {
    query.start = draft.start;
    if (draft.cumulative) query.cumulative = true;
    if (draft.against !== 'start') query.against = draft.against;
    if (draft.average !== 'weighted') query.average = draft.average;
    const steps = Number(plainNumber(draft.steps) ?? NaN);
    if (Number.isInteger(steps) && steps >= 1 && steps <= MOST_STEPS) query.steps = steps; else missing.push(`le nombre de ${STEP_NAMES[draft.interval][1]} à suivre, de 1 à ${MOST_STEPS}`);
  }
  if (trends || funnel || retention) {
    const by = draft.by.filter((one) => one.key).map(({ on, key }) => ({ on, key }));
    if (by.length < draft.by.length) missing.push('la propriété de la répartition');
    if (by.length) query.breakdown = { by, limit: draft.limit };
    if (by.length && funnel && attributionOf(draft) !== 'first') {
      query.attribution = draft.attribution;
      if (draft.attribution === 'step') query.at = draft.at;
    }
    if (draft.compare && !retention) query.compare = draft.compare;
  }
  const { chart, format, targets, ...rest } = draft.look;
  // Un entonnoir ou une rétention n'ont ni unité à choisir, ni courbe à lisser.
  const look = funnel || retention ? { values: rest.values } : rest;
  const kept = Object.fromEntries(Object.entries(look).filter(([, value]) => value !== null && value !== undefined && value !== '' && value !== false).sort(([a], [b]) => (a < b ? -1 : 1)));
  const marks = marksOf(draft.look);
  // Un entonnoir ou une rétention ne tracent leurs repères que sur leur courbe : ailleurs, leur champ n'est pas à l'écran.
  if (marks.length < targets.length && (!(funnel || retention) || chart === 'line')) missing.push('la valeur du repère');
  query.look = { ...(chart !== (USUAL_CHART[draft.kind] ?? 'line') ? { chart } : {}), ...(format !== 'number' && !funnel && !retention ? { format } : {}), ...kept, ...(marks.length ? { targets: marks } : {}) };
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
export const fitsExempt = (query) => (query.kind === 'funnel' ? funnelFitsExempt(query) : query.kind === 'trends') && !query.where && !query.breakdown && query.interval !== 'hour'
  && query.series.every((one) => !one.filters?.length && !one.property && ['total', 'visitors', 'sessions'].includes(one.math ?? 'total') && (one.events?.length ?? 0) <= 1);

const funnelFitsExempt = (query) => (query.across ?? 'visit') === 'visit' && (query.order ?? 'loose') === 'loose' && !query.window && !query.exclude?.length && !query.timing
  && query.series.every((one) => one.page || one.goal || one.events?.length === 1);

/** Une définition sous sa forme la plus courte : deux qui disent la même chose sont alors le même texte. */
export const canonical = (query) => JSON.stringify(queryOf(draftOf(query)).query);

/** Nom proposé pour une analyse, d'après une définition complète : ce qu'elle compte, et comment elle le découpe. */
export function titleOf(draft, goals) {
  if (draft.kind === 'funnel') return cut(`${[draft.series[0], draft.series.at(-1)].map((one) => seriesName(one, goals, 'funnel')).join(' → ')}${draft.by.length ? `, par ${draft.by.map((one) => propertyName(one).toLowerCase()).join(' et ')}` : ''}`, 100);
  if (draft.kind === 'retention') {
    const [start, back] = draft.series.map((one) => (one.what !== 'site' ? seriesName(one, goals, 'funnel') : one.filters.length ? `Visite${conditionsOf(one)}` : ''));
    const what = start && back ? (start === back ? `${start}, encore` : `${start} → ${back}`) : start ? `après « ${start} »` : back ? `retour par « ${back} »` : '';
    return cut(`Rétention par ${STEP_NAMES[draft.interval][0]}${what ? ` : ${what}` : ''}${draft.by.length ? `, par ${draft.by.map((one) => propertyName(one).toLowerCase()).join(' et ')}` : ''}`, 100);
  }
  const names = draft.formulas.length ? draft.formulas.map((one) => one.label || one.expr) : draft.series.map((one) => seriesName(one, goals, draft.kind));
  const what = names.length > 2 ? `${names[0]} et ${count(names.length - 1, 'autre série', 'autres séries')}` : names.join(' et ');
  const by = draft.kind === 'trends' && draft.by.length ? `, par ${draft.by.map((one) => propertyName(one).toLowerCase()).join(' et ')}` : '';
  const step = draft.interval ? ` par ${STEP_NAMES[draft.interval][0]}` : '';
  if (draft.kind === 'trends') return cut(`${what}${step}${by}`, 100);
  const all = draft.series.every((one) => one.what === 'site' && !one.label);
  return cut(`${KIND_NAMES[draft.kind]}${step}${all ? '' : ` : ${what}`}`, 100);
}
export const proposed = (query, goals) => (query ? titleOf(draftOf(query), goals) : null);
