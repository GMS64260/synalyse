// Règles d'une cohorte (docs/cohortes.md) : ce que l'API reçoit, le brouillon qu'un éditeur en tient, et la phrase qui
// les dit. Rien ici ne touche à la page.

import { blankStep, conditionOf, conditionText, plainNumber, seriesOf } from './definition.js';
import { conditionsOf, windowText } from './entonnoir.js';
import { cohortName, eventLabel } from './labels.js';
import { count, dayLabel, longYear, nf, validDay } from './ui.js';

/** Bornes du serveur (src/analysis/cohort.rs). */
export const MOST_RULES = 20;
const MOST_DAYS = 1096;
const MOST_TIMES = 10_000;
const MOST_WINDOW = 90;

/** Ce qu'une règle demande. « .not » : la même, retournée. */
export const RULE_KINDS = [
  ['Ce qu’elles font', [['did', 'ont fait'], ['did.not', 'n’ont pas fait'], ['first', 'ont fait pour la toute première fois'], ['then', 'ont fait, puis fait autre chose'],
    ['regular', 'font régulièrement'], ['stopped', 'ont arrêté de faire'], ['resumed', 'ont recommencé à faire']]],
  ['Ce qu’elles sont', [['person', 'ont une propriété'], ['cohort', 'sont dans une cohorte'], ['cohort.not', 'ne sont pas dans une cohorte']]],
];
const KINDS = new Set(RULE_KINDS.flatMap(([, list]) => list.map(([key]) => key.split('.')[0])));
export const kindKey = (one) => (['did', 'cohort'].includes(one.kind) && one.not ? `${one.kind}.not` : one.kind);
/** Celles que la liste ne retourne pas : une case le fait. Une propriété a ses propres comparaisons pour cela. */
export const turnable = ({ kind }) => !['did', 'cohort', 'person'].includes(kind);
export const TIMES_OPS = [['at_least', 'au moins'], ['at_most', 'au plus, ou jamais'], ['exactly', 'exactement']];
export const EVERY = { day: ['jour', 'jours'], week: ['semaine', 'semaines'], month: ['mois', 'mois'] };
const EVERY_DAYS = { day: 1, week: 7, month: 30 };
export const WHENS = [['always', 'Depuis toujours'], ['days', 'Les derniers jours'], ['dates', 'Entre deux dates']];

const deedDraft = (series) => (series ? seriesOf(series, '') : blankStep('', 'event'));

/** Une règle telle que l'éditeur la tient : à plat, avec ce que les autres genres en feraient. Échoue si son genre est inconnu : une
 *  adresse transmise peut contenir n'importe quoi. */
export function ruleDraft(rule = { kind: 'did', when: { days: 30 } }) {
  const { kind, when = {}, times } = rule;
  if (!KINDS.has(kind)) throw new Error('genre de règle inconnu');
  return {
    kind, not: Boolean(rule.not), what: deedDraft(rule.what), next: deedDraft(rule.next),
    filters: [rule.filter ? { ...rule.filter, values: [...(rule.filter.values ?? [''])] } : { on: 'person', key: '', op: 'is', values: [''], free: true }],
    cohort: rule.cohort ? String(rule.cohort) : '',
    op: times?.op ?? 'at_least', n: String((typeof times === 'object' ? times?.n : null) ?? 1),
    when: when.days ? 'days' : when.from ? 'dates' : 'always', days: String(when.days ?? 30), from: when.from ?? '', to: when.to ?? '',
    idle: String(kind === 'stopped' ? rule.days : 30), before: kind === 'stopped' && rule.before ? String(rule.before) : '',
    recent: String(kind === 'resumed' ? rule.days : 7), gap: String(rule.gap ?? 30),
    least: String(rule.least ?? 3), of: String(rule.of ?? 4), unit: rule.unit ?? 'week', each: String(kind === 'regular' ? times ?? 1 : 1),
    within: rule.within ? { n: String(rule.within.n), unit: rule.within.unit } : { n: '7', unit: 'day' },
  };
}

export const rulesDraft = (rules) => ({
  match: rules.match ?? 'all', groups: rules.groups.map((group) => ({ match: group.match ?? 'all', rules: group.rules.map(ruleDraft) })),
});

/** Ce qu'une règle vise, tel que l'API l'attend ; null s'il manque quelque chose. */
function deedOf(one, missing) {
  const out = {};
  const lacks = (what) => { missing.push(what); return null; };
  if (one.what === 'page') { if (!one.page.startsWith('/')) return lacks('la page (son adresse commence par /)'); out.page = one.page; }
  if (one.what === 'event') { out.events = one.events.filter(Boolean); if (!out.events.length) return lacks('l’événement'); }
  if (one.what === 'goal') { if (!one.goal) return lacks('l’objectif'); out.goal = Number(one.goal); }
  const filters = one.filters.map(conditionOf);
  if (filters.includes(null)) return lacks('une condition');
  return filters.length ? { ...out, filters } : out;
}

/** La règle prête à partir, ou null ; `missing` reçoit ce qu'il reste à compléter. */
export function ruleOf(one, missing = []) {
  const start = missing.length;
  const whole = (text, most, what) => {
    const n = Number(plainNumber(text) ?? NaN);
    if (Number.isInteger(n) && n >= 1 && n <= most) return n;
    missing.push(`${what}, de 1 à ${nf.format(most)}`);
    return null;
  };
  const when = () => {
    if (one.when === 'days') return { when: { days: whole(one.days, MOST_DAYS, 'le nombre de jours') } };
    if (one.when !== 'dates') return {};
    if (!validDay(one.from)) missing.push('le premier jour');
    else if (one.to && (!validDay(one.to) || one.to < one.from)) missing.push('le dernier jour, après le premier');
    return { when: { from: one.from, ...(one.to ? { to: one.to } : {}) } };
  };
  const what = ['person', 'cohort'].includes(one.kind) ? null : deedOf(one.what, missing);
  const read = {
    person: () => { const filter = conditionOf(one.filters[0]); if (!filter) missing.push('la propriété et sa valeur'); return { filter }; },
    cohort: () => { if (!one.cohort) missing.push('la cohorte'); return { cohort: Number(one.cohort) }; },
    did: () => {
      const n = whole(one.n, MOST_TIMES, 'le nombre de fois');
      return { what, ...(one.op === 'at_least' && n === 1 ? {} : { times: { op: one.op, n } }), ...when() };
    },
    first: () => {
      if (one.when === 'always') missing.push('le temps où chercher la première fois');
      return { what, ...when() };
    },
    stopped: () => ({ what, days: whole(one.idle, MOST_DAYS, 'le nombre de jours'), ...(one.before.trim() ? { before: whole(one.before, MOST_DAYS, 'les jours d’avant') } : {}) }),
    resumed: () => ({ what, days: whole(one.recent, MOST_DAYS, 'le nombre de jours'), gap: whole(one.gap, MOST_DAYS, 'les jours sans') }),
    regular: () => {
      const of = whole(one.of, Math.floor(MOST_DAYS / EVERY_DAYS[one.unit]), `le nombre de ${EVERY[one.unit][1]} à regarder`);
      const least = whole(one.least, of ?? MOST_DAYS, `le nombre de ${EVERY[one.unit][1]} où c’est fait`);
      const times = whole(one.each, MOST_TIMES, 'le nombre de fois');
      return { what, least, of, unit: one.unit, ...(times > 1 ? { times } : {}) };
    },
    then: () => {
      const most = { minute: MOST_WINDOW * 1440, hour: MOST_WINDOW * 24, day: MOST_WINDOW }[one.within.unit];
      return { what, next: deedOf(one.next, missing), within: { n: whole(one.within.n, most, 'le délai'), unit: one.within.unit }, ...when() };
    },
  }[one.kind]();
  if (missing.length > start) return null;
  return { kind: one.kind, ...read, ...(one.not && one.kind !== 'person' ? { not: true } : {}) };
}

/** Les règles prêtes à partir, et ce qu'il reste à compléter : une règle commencée en ferait une autre cohorte. */
export function rulesOf(draft) {
  const missing = [];
  const groups = draft.groups.map((group) => ({ ...(group.match === 'any' ? { match: 'any' } : {}), rules: group.rules.map((one) => ruleOf(one, missing)) })).filter((group) => group.rules.length);
  if (!groups.length) missing.push('une règle au moins');
  return { rules: missing.length ? null : { ...(draft.match === 'any' ? { match: 'any' } : {}), groups }, missing: [...new Set(missing)] };
}

// ——— En toutes lettres ———

/** Un geste, sous les formes que demandent les phrases. */
function deedText(series, goals) {
  const one = seriesOf(series, '');
  const said = conditionsOf(one);
  const forms = (past, never, now, act, link) => ({ past: past + said, never: never + said, now: now + said, act: act + said, link });
  if (one.what === 'page') return forms(`ont vu la page ${one.page}`, `n’ont pas vu la page ${one.page}`, `voient la page ${one.page}`, `voir la page ${one.page}`, 'de ');
  if (one.what === 'goal') {
    const name = goals.find((goal) => String(goal.id) === String(one.goal))?.name;
    const it = name ? `l’objectif « ${name} »` : 'un objectif supprimé';
    return forms(`ont atteint ${it}`, `n’ont pas atteint ${it}`, `atteignent ${it}`, `atteindre ${it}`, 'd’');
  }
  if (one.what === 'event') {
    if (one.events.length === 1 && one.events[0] === '$pageview') return forms('ont vu une page', 'n’ont pas vu de page', 'voient des pages', 'voir des pages', 'de ');
    const it = one.events.map((name) => `« ${eventLabel(name)} »`).join(' ou ');
    return forms(`ont fait ${it}`, `n’ont pas fait ${it}`, `font ${it}`, `faire ${it}`, 'de ');
  }
  return forms('sont venues', 'ne sont pas venues', 'viennent', 'venir', 'de ');
}

/** « les 30 derniers jours », « la dernière semaine » : `n` pas, le dernier étant celui du calcul. */
function lastOnes(n, unit) {
  const [one, many] = EVERY[unit];
  const she = unit === 'week';
  return n === 1 ? (unit === 'day' ? 'aujourd’hui' : `${she ? 'la dernière' : 'le dernier'} ${one}`) : `les ${nf.format(n)} ${she ? 'dernières' : 'derniers'} ${many}`;
}
const within = (days) => (days === 1 ? 'aujourd’hui' : `dans ${lastOnes(days, 'day')}`);
const dated = (day) => dayLabel(day, longYear);
function whenText({ days, from, to } = {}) {
  if (days) return ` ${within(days)}`;
  if (!from) return '';
  return !to ? ` depuis le ${dated(from)}` : from === to ? ` le ${dated(from)}` : ` du ${dated(from)} au ${dated(to)}`;
}

/** Une règle en une phrase, dont le sujet est « les personnes qui… ». */
export function ruleText(rule, goals = []) {
  if (rule.kind === 'person') return `ont une fiche où ${conditionText(rule.filter)}`;
  if (rule.kind === 'cohort') return `${rule.not ? 'ne sont pas' : 'sont'} dans la cohorte « ${cohortName(rule.cohort)} »`;
  const what = deedText(rule.what, goals);
  if (rule.kind === 'did') {
    const { times } = rule;
    if (times?.op === 'at_most') return `${what.past} ${rule.not ? 'plus de' : 'au plus'} ${nf.format(times.n)} fois${whenText(rule.when)}${rule.not ? '' : ', ou jamais'}`;
    const often = times ? ` ${TIMES_OPS.find(([op]) => op === times.op)[1]} ${nf.format(times.n)} fois` : '';
    return `${rule.not ? what.never : what.past}${often}${whenText(rule.when)}`;
  }
  const text = {
    first: () => `${what.past} pour la toute première fois${whenText(rule.when)}`,
    then: () => `${what.past}, puis ${deedText(rule.next, goals).past} en moins de ${windowText(rule.within)}${whenText(rule.when)}`,
    stopped: () => `ont arrêté ${what.link}${what.act} depuis ${count(rule.days, 'jour', 'jours')}${rule.before ? `, après l’avoir fait dans les ${count(rule.before, 'jour', 'jours')} d’avant` : ''}`,
    resumed: () => `ont recommencé à ${what.act} ${within(rule.days)}, après plus de ${count(rule.gap, 'jour', 'jours')} sans`,
    regular: () => {
      const [step] = EVERY[rule.unit];
      const often = rule.times ? ` au moins ${nf.format(rule.times)} fois par ${step}` : '';
      if (rule.of === 1) return `${what.now}${often} ${rule.unit === 'day' ? 'aujourd’hui' : `pendant ${lastOnes(1, rule.unit)}`}`;
      const some = rule.least < rule.of ? `au moins ${nf.format(rule.least)}` : rule.unit === 'week' ? 'pendant chacune' : 'pendant chacun';
      return `${what.now}${often}, ${some} des${lastOnes(rule.of, rule.unit).slice(3)}`;
    },
  }[rule.kind]?.();
  // Des règles d'une version plus récente : la page le dit, sans deviner.
  if (!text) return 'suivent une règle que cette page ne connaît pas encore';
  return rule.not ? `ne sont pas de celles qui ${text}` : text;
}

/** Des règles à essayer : les cohortes qu'on se demande le plus souvent. */
export function modelRules(goals = [], events = []) {
  const bought = events.find((name) => !name.startsWith('$'));
  const one = (rule) => ({ groups: [{ rules: [rule] }] });
  return [
    ['Nouvelles', 'Venues pour la toute première fois ces 7 derniers jours.', one({ kind: 'first', what: {}, when: { days: 7 } })],
    ['Fidèles', 'Venues au moins 3 des 4 dernières semaines.', one({ kind: 'regular', what: {}, least: 3, of: 4, unit: 'week' })],
    ['Perdues de vue', 'Plus venues depuis 30 jours.', one({ kind: 'stopped', what: {}, days: 30 })],
    ['De retour', 'Revenues cette semaine, après plus de 30 jours sans.', one({ kind: 'resumed', what: {}, days: 7, gap: 30 })],
    goals.length ? [`Sans « ${goals[0].name} »`, 'Venues ces 30 derniers jours sans atteindre cet objectif.', { groups: [{ rules: [{ kind: 'did', what: {}, when: { days: 30 } }, { kind: 'did', what: { goal: goals[0].id }, when: { days: 30 }, not: true }] }] }] : null,
    bought ? [`Assidues de « ${bought} »`, 'Au moins 3 fois ces 30 derniers jours.', one({ kind: 'did', what: { events: [bought] }, times: { op: 'at_least', n: 3 }, when: { days: 30 } })] : null,
  ].filter(Boolean);
}
