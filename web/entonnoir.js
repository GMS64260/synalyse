// Un entonnoir tel qu'il se lit : ses étapes, ses durées, son tableau, son fichier et ses phrases. answer.js s'en sert
// pour les réponses de ce type ; rien d'autre n'a à les distinguer.

import { conditionText, wavers } from './definition.js';
import { eventLabel } from './labels.js';
import { change, count, csv, duration, fr, h, nf, share, undrawn } from './ui.js';

/** Ce que suit un entonnoir, au singulier et au pluriel, et le « e » qui l'accorde. */
export const ACROSS = { visit: ['visite', 'visites', 'e'], visitor: ['personne', 'personnes', 'e'], group: ['groupe', 'groupes', ''] };
/** « 12 visites entrées », « 1 groupe entré ». */
export const entries = (n, [one, many, e], done = 'entré') => count(n, `${one} ${done}${e}`, `${many} ${done}${e}s`);
const UNITS = { minute: ['minute', 'minutes'], hour: ['heure', 'heures'], day: ['jour', 'jours'] };
const known = (value) => value !== null && value !== undefined;

/** Délai, en toutes lettres. */
export const windowText = ({ n, unit }) => count(Number(n), ...UNITS[unit]);

const DAY = 86_400;
/** Une durée, qui peut tenir plusieurs jours : le délai va jusqu'à quatre-vingt-dix. */
function lasted(seconds) {
  if (seconds < 2 * DAY) return duration(seconds);
  const hours = Math.round(seconds / 3600);
  return hours % 24 ? `${Math.floor(hours / 24)} j ${hours % 24} h` : count(hours / 24, ...UNITS.day);
}

const filled = (one) => (one.filters ?? []).filter((filter) => filter.key);
/** Les conditions d'une étape, entre parenthèses ; vide s'il n'y en a pas. */
export function conditionsOf(one) {
  const filters = filled(one);
  return filters.length ? ` (${filters.length > 1 ? count(filters.length, 'condition', 'conditions') : conditionText(filters[0])})` : '';
}

/** Nom d'une étape : celui qu'on lui a donné, sinon ce qui la valide. `partial` : un lien de partage la dit limitée par
 *  des conditions, sans dire lesquelles. */
export function stepName(one, goals = []) {
  if (one.label) return one.label;
  const filters = filled(one);
  const pages = one.what === 'event' && one.events?.length === 1 && one.events[0] === '$pageview';
  const what = one.what === 'page' ? one.page || 'Page à choisir'
    : pages ? (filters.length ? 'Page' : one.partial ? 'Certaines pages' : 'N’importe quelle page')
      : one.what === 'event' ? (one.events ?? []).filter(Boolean).map(eventLabel).join(' ou ') || 'Événement à choisir'
        : one.what === 'goal' ? goals.find((goal) => String(goal.id) === String(one.goal))?.name ?? (one.goal ? 'Objectif supprimé' : 'Objectif à choisir') : one.partial ? 'Certaines actions' : 'N’importe quelle action';
  return `${what}${one.math === 'first_ever' ? ', la toute première fois' : ''}${conditionsOf(one)}`;
}

/** Ce qu'il faut pour montrer un entonnoir. `lines` : celles de `viewOf`, qui ont leur nom et leur couleur. */
export function funnelOf(answer, draft, goals, lines) {
  const { funnel } = answer;
  const names = funnel.steps.map((id, i) => {
    if (draft.order === 'any') return i + 1 === funnel.steps.length ? `Les ${i + 1} étapes` : i ? `Au moins ${i + 1} étapes` : 'Au moins une étape';
    return stepName(draft.series.find((one) => one.id === id) ?? {}, goals);
  });
  const rows = funnel.lines.map((line) => {
    const drawn = lines.find((one) => one.rest === line.rest && one.labels.join('\0') === line.labels.join('\0'));
    const whole = !line.rest && !line.labels.length;
    // Sans bandeau, un taux tiré d'un nombre tu ne se compare pas.
    const hushed = answer.rounded && !(line.reached.at(-1) && line.previous?.at(-1));
    const gap = drawn?.gap ?? (line.previous && !hushed ? change(rateOf(line.reached), rateOf(line.previous),
      { format: (value) => share(value / 100, answer.rounded), rounded: answer.rounded, whole: answer.rounded, points: true, weight: [line.reached[0], line.previous[0]] }) : null);
    return { ...line, whole, gap, name: whole ? 'Ensemble' : drawn?.name ?? '', color: whole ? 1 : drawn?.color ?? null };
  });
  // Sans bandeau, un zéro arrondi veut dire « moins de cinq visiteurs ».
  const say = (n) => (answer.rounded && n === 0 ? 'moins de 5' : nf.format(n));
  /** La part de `among` que fait `n` ; elle ne se dit pas d'un nombre tu. */
  const rate = (n, among) => (among && !(answer.rounded && n === 0) ? share(n / among, answer.rounded) : '—');
  return { ...funnel, say, rate, names, whole: rows.find((row) => row.whole), values: rows.filter((row) => !row.whole), unit: ACROSS[draft.across === 'visitor' && draft.group ? 'group' : draft.across] ?? ACROSS.visit };
}

const rateOf = (reached) => (reached[0] ? (reached.at(-1) / reached[0]) * 100 : null);
const part = (n, among) => (among ? n / among : 0);
const lost = (row, i) => (i + 1 < row.reached.length ? row.reached[i] - row.reached[i + 1] : 0);

/** « 45 % des visites entrées vont au bout », et l'écart avec la période d'avant. */
function headline(view) {
  const { funnel: { whole, unit }, answer } = view;
  const { gap } = whole;
  const [entered, done] = [whole.reached[0], whole.reached.at(-1)];
  if (answer.rounded && !done) return h('p', { class: 'funnel-summary', text: `Moins de cinq visiteurs vont au bout${entered ? `, sur ${entries(entered, unit)}` : ''}.` });
  if (!entered) return h('p', { class: 'funnel-summary', text: `Aucun${unit[2]} ${unit[0]} entré${unit[2]} sur cette période.` });
  return h('p', { class: 'funnel-summary' }, h('strong', { text: share(part(done, entered), answer.rounded) }),
    fr(` des ${unit[1]} entré${unit[2]}s vont au bout : ${nf.format(done)} sur ${nf.format(entered)}${gap ? ' · ' : '.'}`),
    gap ? h('span', { class: `delta ${gap.tone}`, text: gap.text }) : null);
}

function bar(row, i, color) {
  const width = part(row.reached[i], row.reached[0]) * 100;
  const before = i ? part(row.reached[i - 1], row.reached[0]) * 100 : width;
  const box = h('div', { class: `funnel-bar${known(color) ? ` c${color}` : ''}` }, h('i'), before > width ? h('b') : null);
  box.firstChild.style.width = `${row.reached[i] ? Math.max(0.5, width) : 0}%`;
  if (before > width) { box.lastChild.style.left = `${width}%`; box.lastChild.style.width = `${before - width}%`; }
  return box;
}

/** Une barre par étape ; répartie, une par valeur, chacune rapportée à ses propres entrées. `after(rang)` : ce qui
 *  suit une étape où l'on s'arrête. */
export function stepsChart(view, { after = null, ways = null } = {}) {
  const { funnel, split, answer } = view;
  const { whole, names, unit, say, rate } = funnel;
  // Une valeur peut n'avoir que des entrées à certaines dates, et aucune étape : elle ne sert qu'à l'évolution.
  const bars = split ? funnel.values.filter((row) => known(row.color) && (row.reached[0] || row.previous?.[0])) : [];
  const steps = names.map((name, i) => {
    const drop = lost(whole, i);
    const middle = i ? whole.median[i - 1] : null;
    const told = !answer.rounded || whole.reached[i] > 0;
    const few = answer.rounded && whole.reached[i] > 0 && whole.reached[i + 1] === 0;
    return h('li', { class: 'funnel-step' },
      h('div', { class: 'funnel-head' },
        h('span', { class: 'funnel-name' }, h('span', { class: 'funnel-index', 'aria-hidden': 'true', text: String(i + 1) }), h('span', { text: name })),
        h('span', { class: 'funnel-figures' }, h('span', {}, h('strong', { text: say(whole.reached[i]) }), ` ${whole.reached[i] >= 2 || !told ? unit[1] : unit[0]}`,
          i && told && whole.reached[0] ? h('span', { text: ` · ${share(part(whole.reached[i], whole.reached[0]), answer.rounded)} du début` }) : null,
          i > 1 && told && whole.reached[i - 1] ? h('span', { text: ` · ${share(part(whole.reached[i], whole.reached[i - 1]), answer.rounded)} de l’étape d’avant` }) : null,
          known(middle) ? h('span', { text: ` · ${lasted(middle)} en médiane` }) : null), ways && whole.reached[i] ? ways(i) : null)),
      bars.length ? h('ul', { class: 'funnel-values' }, bars.map((row) => h('li', {}, h('span', { class: 'name', text: row.name }), bar(row, i, row.color),
        h('span', { class: 'num', text: `${say(row.reached[i])} · ${rate(row.reached[i], row.reached[0])}` })))) : bar(whole, i, null),
      few ? h('p', { class: 'funnel-drop', text: 'Moins de cinq visiteurs vont plus loin.' }) : drop > 0 ? h('p', { class: 'funnel-drop' }, h('strong', { text: count(drop, 'abandon', 'abandons') }),
        fr(` (${share(part(drop, whole.reached[i]), answer.rounded)}) après cette étape. `), after?.(i) ?? null) : null);
  });
  return h('div', { class: 'funnel etapes' }, headline(view), h('ol', { class: 'funnel-steps' }, steps));
}

/** Où vont ceux qui s'arrêtent à une étape, en une phrase. */
export function nextText({ stopped, left, pages, others }) {
  if (!stopped) return 'Trop peu pour dire où ils vont.';
  const ways = [left ? `${nf.format(left)} ${left > 1 ? 'quittent' : 'quitte'} le site` : '', ...pages.map(({ path, count: n }) => `${nf.format(n)} ${n > 1 ? 'vont' : 'va'} sur ${path}`), others ? `${nf.format(others)} ailleurs` : ''].filter(Boolean);
  return ways.length ? `Ensuite, ${ways.join(', ')}.` : 'Trop peu pour dire où ils vont.';
}

const binText = ({ from, to }) => {
  if (from === 0 && to === null) return 'Toutes durées';
  // Une tranche de jours entiers se dit en jours, dès que deux jours y tiennent.
  if (from % DAY === 0 && (to ?? from) % DAY === 0 && (to ?? from) >= 2 * DAY) {
    return to === null ? `Plus de ${from / DAY} jours` : from === 0 ? `Moins de ${to / DAY} jours` : `De ${from / DAY} à ${to / DAY} jours`;
  }
  const [low, high] = [from, to].map((one) => (known(one) ? duration(one).replace(/ 00( s)?$/, '') : null));
  return high === null ? `Plus de ${low}` : from === 0 ? `Moins de ${high}` : `De ${low} à ${high}`;
};

/** Entre quelles étapes se mesurent les durées. */
export function timed({ draft, funnel }) {
  const at = (letter, usual) => { const rank = funnel.steps.indexOf(letter); return funnel.names[rank < 0 ? usual : rank]; };
  if (draft.order === 'any') return 'De la première étape faite à la dernière';
  return `De « ${at(draft.timing?.from, 0)} » à « ${at(draft.timing?.to, funnel.names.length - 1)} »`;
}

/** Durées, de la plus courte à la plus longue : de la première tranche qui compte quelqu'un à la dernière. */
export function durationsChart(view) {
  const { draft, funnel: { durations: bins, unit, whole } } = view;
  const to = draft.series.findIndex((one) => one.id === draft.timing?.to);
  const filled = bins.map((bin) => bin.count !== 0);
  const durations = bins.slice(filled.indexOf(true), filled.lastIndexOf(true) + 1);
  const max = Math.max(...durations.map((bin) => bin.count), 1);
  // Par un lien, celles de moins de cinq visites se taisent.
  if (!durations.length) return h('p', { class: 'empty', text: whole.reached[to < 0 ? whole.reached.length - 1 : to] ? `Moins de cinq ${unit[1]} sont allé${unit[2]}s jusque-là : leurs durées ne se donnent pas.` : 'Personne n’est allé au bout : il n’y a pas de durée à montrer.' });
  return h('div', {}, h('p', { class: 'hint pad', text: fr(`${timed(view)}, en nombre de ${unit[1]}.`) }), h('ul', { class: 'rows ranking' }, durations.map((bin) => {
    const row = h('div', { class: 'row c1' }, h('span', { class: 'name', text: binText(bin) }), h('span', { class: 'num', text: nf.format(bin.count) }));
    row.style.setProperty('--part', `${(bin.count / max) * 100}%`);
    return h('li', {}, row);
  })));
}

const cells = (tag, list) => list.map((text) => h(tag, tag === 'th' ? { scope: 'col', text } : { text }));

/** Chaque étape sur sa ligne ; répartie, chaque valeur sur la sienne. */
export function stepsTable(view) {
  const { funnel, split, answer } = view;
  const { whole, names, unit, say, rate } = funnel;
  const compared = known(whole.previous);
  const delta = (gap) => h('td', { class: `delta ${gap?.tone ?? ''}`, text: gap?.text ?? '—' });
  /** Ceux qui s'arrêtent là ; inconnus quand la suite est un nombre tu. */
  const stops = (i) => (i + 1 === names.length || (answer.rounded && !whole.reached[i + 1]) ? '—' : nf.format(lost(whole, i)));
  const title = `${unit[1][0].toUpperCase()}${unit[1].slice(1)}`;
  const head = split ? ['Valeur', ...names, 'Au bout', ...(compared ? ['Écart'] : [])] : ['Étape', title, 'Du début', 'De la précédente', 'Abandons', 'Temps médian', ...(compared ? ['Avant', 'Écart'] : ['Temps moyen'])];
  const body = split ? [whole, ...funnel.values].map((row) => h('tr', {},
    h('th', { scope: 'row' }, h('span', {}, known(row.color) && !row.whole ? h('i', { class: `swatch c${row.color}` }) : null, row.name)),
    cells('td', [...row.reached.map(say), rate(row.reached.at(-1), row.reached[0])]), compared ? delta(row.gap) : null))
    : names.map((name, i) => {
      const gap = compared ? change(whole.reached[i], whole.previous[i], { format: say, rounded: answer.rounded }) : null;
      return h('tr', {}, h('th', { scope: 'row', text: `${i + 1}. ${name}` }),
        cells('td', [say(whole.reached[i]), rate(whole.reached[i], whole.reached[0]), i ? rate(whole.reached[i], whole.reached[i - 1]) : '—', stops(i),
          ...(compared ? [whole.median] : [whole.median, whole.average]).map((list) => (i && known(list[i - 1]) ? lasted(list[i - 1]) : '—')), ...(compared ? [say(whole.previous[i])] : [])]),
        compared ? delta(gap) : null);
    });
  return h('div', { class: 'table-scroll', tabindex: '0', role: 'group', 'aria-label': 'Tableau des étapes' }, h('table', { class: 'figures-table' }, h('caption', { class: 'sr-only', text: 'Ce que franchit chaque étape' }),
    h('thead', {}, h('tr', {}, cells('th', head))), h('tbody', {}, body)));
}

/** Ce qu'il se passe à chaque date : qui entre, qui va au bout, et le taux. Répartie, le taux de chaque valeur. */
export function datedColumns({ funnel: { whole, say }, lines, split }) {
  if (split) return lines;
  const number = (name, values) => ({ name, values, say: (value) => (known(value) ? say(value) : '—') });
  return [number('Entrées', whole.entered), number('Au bout', whole.converted), ...lines.map((line) => ({ ...line, name: 'Taux' }))];
}

/** Pour un tableur : les étapes, ou les dates quand c'est l'évolution qui se montre. Un nombre tu s'y dit comme à
 *  l'écran, et son taux ne se donne pas. */
export function funnelCsv(view) {
  const { funnel, answer, lines, look, split } = view;
  const rows = [...(split ? funnel.values : []), funnel.whole];
  const cell = (n) => (answer.rounded && n === 0 ? funnel.say(n) : n);
  if (look.chart === 'line') {
    return csv([['Date', ...rows.flatMap((row) => (split ? [`${row.name} : entrées`, `${row.name} : au bout`] : ['Entrées', 'Au bout'])), ...lines.map((line) => `${line.name} (%)`)],
      ...answer.axis.map((day, i) => [day, ...rows.flatMap((row) => [cell(row.entered[i]), cell(row.converted[i])]), ...lines.map((line) => (answer.rounded && line.values[i] === 0 ? null : line.values[i]))])]);
  }
  const rate = (n, among) => (among && !(answer.rounded && n === 0) ? Math.round((n * 1000) / among) / 10 : null);
  return csv([[...(split ? ['Valeur'] : []), 'Rang', 'Étape', funnel.unit[1], 'Du début (%)', 'De la précédente (%)', 'Temps médian (s)', 'Temps moyen (s)', ...(answer.compared ? ['Avant'] : [])],
    ...rows.flatMap((row) => funnel.names.map((name, i) => [...(split ? [row.name] : []), i + 1, name, cell(row.reached[i]), rate(row.reached[i], row.reached[0]), i ? rate(row.reached[i], row.reached[i - 1]) : null,
      ...[row.median, row.average].map((list) => (i && known(list[i - 1]) ? Math.round(list[i - 1]) : null)), ...(answer.compared ? [cell(row.previous?.[i] ?? null)] : [])]))]);
}

/** Ce que veut dire « aller au bout », en une phrase. */
export function rulesText({ draft }) {
  const who = draft.across !== 'visitor' ? 'dans une même visite' : draft.group ? 'dans un même groupe' : 'par une même personne reconnue';
  const how = { loose: 'dans l’ordre', strict: 'l’une juste après l’autre', any: 'dans n’importe quel ordre' }[draft.order] ?? 'dans l’ordre';
  return `Étapes franchies ${who}, ${how}${draft.window ? `, en ${windowText(draft.window)} au plus` : ''}.`;
}

export function funnelSentence({ funnel: { whole, unit }, answer }) {
  const [entered, done] = [whole.reached[0], whole.reached.at(-1)];
  if (answer.rounded && !entered) return 'Moins de cinq visiteurs sont entrés.';
  if (!entered) return `Aucun${unit[2]} ${unit[0]} entré${unit[2]}.`;
  if (answer.rounded && !done) return `${entries(entered, unit)}, moins de 5 au bout.`;
  return `${entries(entered, unit)}, ${nf.format(done)} au bout, soit ${share(part(done, entered), answer.rounded)}.`;
}

/** Ce qu'il faut savoir pour ne pas se tromper en lisant ces nombres. */
export function funnelNotes({ funnel, answer, draft, look, split, drawn, lines }, table = true) {
  const { whole, unit, running, unknown_visitors: unknown, excluded, valued_at: valued } = funnel;
  const out = [];
  if (running) {
    const [entered, done] = [whole.settled[0], whole.settled.at(-1)];
    out.push(`${entries(running, unit)} depuis peu ${running > 1 ? 'ont' : 'a'} encore le temps d’aller au bout.${entered ? ` Parmi les entrées dont le délai est passé, ${share(done / entered, false)} vont au bout.` : ''}`);
  }
  if (unknown) out.push(`${count(unknown, 'visiteur anonyme a fait', 'visiteurs anonymes ont fait')} la première étape sans pouvoir être suivi${unknown > 1 ? 's' : ''} d’une visite à l’autre : ${unknown > 1 ? 'ils ne sont' : 'il n’est'} pas dans ces nombres.`);
  if (excluded) out.push(`${entries(excluded, unit, 'écarté')} par une exclusion.`);
  const late = valued.slice(1).reduce((n, one) => n + one, 0);
  if (split && late && draft.attribution === 'last') {
    // Une visite n'a qu'un appareil ou qu'un canal : ses taux se comparent quand même.
    if (wavers(draft)) out.push(`Chaque ${unit[0]} compte sous la dernière valeur connue, celle de l’étape où ${unit[2] ? 'elle' : 'il'} s’arrête ou d’avant : les taux de deux valeurs ne se comparent pas.`);
  } else if (split && late) out.push(`Pour ${count(late, unit[0], unit[1])}, la valeur vient d’une étape après la première. Les ${unit[1]} qui s’arrêtent avant n’en ont pas : le taux de ces valeurs est donc trop haut.`);
  if (funnel.more_values) out.push(`Seules les valeurs les plus suivies sont montrées. ${unit[2] ? 'Une' : 'Un'} même ${unit[0]} peut compter sous plusieurs : le reste ne se réunit pas.`);
  if (look.chart === 'line') {
    if (unit[0] !== 'visite') out.push(`${unit[2] ? 'Une' : 'Un'} ${unit[0]} qui entre à plusieurs dates compte à chacune : les dates ne s’additionnent pas.`);
    if (lines.some((line) => line.values.some((value, i) => value === null && (whole.entered[i] ?? 0) > 0))) out.push('Une date de moins de cinq entrées n’a pas de taux.');
  }
  if (lines.length > drawn.length) out.push(`Le graphique montre les ${drawn.length} plus grandes valeurs ; ${undrawn(lines.length - drawn.length, table)}.`);
  if (answer.rounded) out.push('Site mesuré sans bandeau : les nombres sont à la dizaine, « moins de 5 » veut dire moins de cinq visiteurs, et les taux se calculent sur eux.');
  return out;
}

/** Pourquoi un entonnoir ne montre rien ; null s'il a quelque chose à montrer. */
export function funnelSilence({ funnel: { whole, names, unit, excluded, unknown_visitors: unknown }, answer, draft }) {
  if (whole.reached[0] > 0 || whole.previous?.[0] > 0) return null;
  const first = draft.order === 'any' ? 'une étape' : `la première étape, « ${names[0]} »`;
  if (answer.rounded) return { text: `Moins de cinq visiteurs ont franchi ${first} : sans bandeau, ces nombres ne se donnent pas.`, actions: ['year'] };
  if (excluded) {
    const many = excluded > 1;
    return { text: `${count(excluded, unit[0], unit[1])} ${many ? 'ont' : 'a'} franchi ${first}, mais une exclusion ${many ? `les a tou${unit[2] ? 'tes' : 's'} écarté${unit[2]}s` : `l’a écarté${unit[2]}`}.`, actions: ['include', 'year'] };
  }
  if (unknown) {
    return { brief: 'Aucune personne reconnue à la première étape.', text: `${count(unknown, 'visiteur a', 'visiteurs ont')} franchi ${first}, mais aucun n’est reconnu d’une visite à l’autre. Suivez plutôt les étapes d’une même visite.`, actions: ['visits', 'year'] };
  }
  const filtered = draft.groups.some((group) => group.filters.length) || draft.series.some((one) => one.filters.length);
  if (unit === ACROSS.group) return { text: `Aucun groupe n’a franchi ${first} sur cette période${filtered ? ', avec ces conditions' : ''}. Seules comptent les actions faites dans un groupe.`, actions: [...(filtered ? ['unfilter'] : []), 'year'] };
  return { text: `Personne n’a franchi ${first} sur cette période${filtered ? ', avec ces conditions' : ''}.`, actions: [...(filtered ? ['unfilter'] : []), 'year'] };
}
