// Un entonnoir tel qu'il se lit : ses étapes, ses durées, son tableau, son fichier et ses phrases. answer.js s'en sert
// pour les réponses de ce type ; rien d'autre n'a à les distinguer.

import { conditionText } from './definition.js';
import { eventLabel } from './labels.js';
import { change, count, csv, duration, fr, h, nf, share } from './ui.js';

export const ACROSS = { visit: ['visite', 'visites'], visitor: ['personne', 'personnes'] };
const UNITS = { minute: ['minute', 'minutes'], hour: ['heure', 'heures'], day: ['jour', 'jours'] };
const known = (value) => value !== null && value !== undefined;

/** Délai, en toutes lettres. */
export const windowText = ({ n, unit }) => count(Number(n), ...UNITS[unit]);

/** Nom d'une étape : celui qu'on lui a donné, sinon ce qui la valide. */
export function stepName(one, goals = []) {
  if (one.label) return one.label;
  const filters = (one.filters ?? []).filter((filter) => filter.key);
  const pages = one.what === 'event' && one.events?.length === 1 && one.events[0] === '$pageview';
  const what = one.what === 'page' ? one.page || 'Page à choisir'
    : pages ? (filters.length ? 'Page' : 'N’importe quelle page')
      : one.what === 'event' ? (one.events ?? []).filter(Boolean).map(eventLabel).join(' ou ') || 'Événement à choisir'
        : one.what === 'goal' ? goals.find((goal) => String(goal.id) === String(one.goal))?.name ?? (one.goal ? 'Objectif supprimé' : 'Objectif à choisir') : 'N’importe quelle action';
  if (!filters.length) return what;
  return `${what} (${filters.length > 1 ? count(filters.length, 'condition', 'conditions') : conditionText(filters[0])})`;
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
    return { ...line, whole, name: whole ? 'Ensemble' : drawn?.name ?? '', color: whole ? 1 : drawn?.color ?? null };
  });
  return { ...funnel, names, whole: rows.find((row) => row.whole), values: rows.filter((row) => !row.whole), unit: ACROSS[draft.across] ?? ACROSS.visit };
}

const part = (n, among) => (among ? n / among : 0);
const lost = (row, i) => (i + 1 < row.reached.length ? row.reached[i] - row.reached[i + 1] : 0);

/** « 45 % des visites entrées vont au bout », et l'écart avec la période d'avant. */
function headline(view) {
  const { funnel: { whole, unit }, answer, gap } = view;
  const [entered, done] = [whole.reached[0], whole.reached.at(-1)];
  return h('p', { class: 'funnel-summary' }, h('strong', { text: share(part(done, entered), answer.rounded) }),
    fr(` des ${unit[1]} entrées vont au bout : ${nf.format(done)} sur ${nf.format(entered)}. `),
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
export function stepsChart(view, { after = null } = {}) {
  const { funnel, split, answer } = view;
  const { whole, names, unit } = funnel;
  const bars = split ? funnel.values.filter((row) => known(row.color)) : [];
  const steps = names.map((name, i) => {
    const drop = lost(whole, i);
    const middle = i ? whole.median[i - 1] : null;
    return h('li', { class: 'funnel-step' },
      h('div', { class: 'funnel-head' },
        h('span', { class: 'funnel-name' }, h('span', { class: 'funnel-index', 'aria-hidden': 'true', text: String(i + 1) }), h('span', { text: name })),
        h('span', { class: 'funnel-figures' }, h('strong', { text: nf.format(whole.reached[i]) }), ` ${Math.abs(whole.reached[i]) >= 2 ? unit[1] : unit[0]}`,
          i ? h('span', { text: ` · ${share(part(whole.reached[i], whole.reached[0]), answer.rounded)} du début` }) : null,
          i > 1 ? h('span', { text: ` · ${share(part(whole.reached[i], whole.reached[i - 1]), answer.rounded)} de l’étape d’avant` }) : null,
          known(middle) ? h('span', { text: ` · ${duration(middle)} en médiane` }) : null)),
      bars.length ? h('ul', { class: 'funnel-values' }, bars.map((row) => h('li', {}, h('span', { class: 'name', text: row.name }), bar(row, i, row.color),
        h('span', { class: 'num', text: `${nf.format(row.reached[i])} · ${share(part(row.reached[i], row.reached[0]), answer.rounded)}` })))) : bar(whole, i, null),
      drop > 0 ? h('p', { class: 'funnel-drop' }, h('strong', { text: count(drop, 'abandon', 'abandons') }),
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
  const [low, high] = [from, to].map((one) => (known(one) ? duration(one).replace(/ 00 s$/, '') : null));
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
  const { funnel: { durations: bins, unit } } = view;
  const filled = bins.map((bin) => bin.count !== 0);
  const durations = bins.slice(filled.indexOf(true), filled.lastIndexOf(true) + 1);
  const max = Math.max(...durations.map((bin) => bin.count ?? 0), 1);
  if (!durations.length) return h('p', { class: 'empty', text: 'Personne n’est allé au bout : il n’y a pas de durée à montrer.' });
  return h('div', {}, h('p', { class: 'hint pad', text: fr(`${timed(view)}, en nombre de ${unit[1]}.`) }), h('ul', { class: 'rows ranking' }, durations.map((bin) => {
    const row = h('div', { class: 'row c1' }, h('span', { class: 'name', text: binText(bin) }), h('span', { class: 'num', text: known(bin.count) ? nf.format(bin.count) : 'moins de 5' }));
    row.style.setProperty('--part', `${((bin.count ?? 0) / max) * 100}%`);
    return h('li', {}, row);
  })));
}

const cells = (tag, list) => list.map((text) => h(tag, tag === 'th' ? { scope: 'col', text } : { text }));

/** Chaque étape sur sa ligne ; répartie, chaque valeur sur la sienne. */
export function stepsTable(view) {
  const { funnel, split, answer } = view;
  const { whole, names, unit } = funnel;
  const rate = (n, among) => (among ? share(n / among, answer.rounded) : '—');
  const compared = !split && known(whole.previous);
  const title = `${unit[1][0].toUpperCase()}${unit[1].slice(1)}`;
  const head = split ? ['Valeur', ...names, 'Au bout'] : ['Étape', title, 'Du début', 'De la précédente', 'Abandons', 'Temps médian', ...(compared ? ['Avant', 'Écart'] : ['Temps moyen'])];
  const body = split ? [whole, ...funnel.values].map((row) => h('tr', {},
    h('th', { scope: 'row' }, h('span', {}, known(row.color) && !row.whole ? h('i', { class: `swatch c${row.color}` }) : null, row.name)),
    cells('td', [...row.reached.map(nf.format), rate(row.reached.at(-1), row.reached[0])])))
    : names.map((name, i) => {
      const gap = compared ? change(whole.reached[i], whole.previous[i], { rounded: answer.rounded }) : null;
      return h('tr', {}, h('th', { scope: 'row', text: `${i + 1}. ${name}` }),
        cells('td', [nf.format(whole.reached[i]), rate(whole.reached[i], whole.reached[0]), i ? rate(whole.reached[i], whole.reached[i - 1]) : '—', i + 1 < names.length ? nf.format(lost(whole, i)) : '—',
          ...(compared ? [whole.median] : [whole.median, whole.average]).map((list) => (i && known(list[i - 1]) ? duration(list[i - 1]) : '—')), ...(compared ? [nf.format(whole.previous[i])] : [])]),
        compared ? h('td', { class: `delta ${gap?.tone ?? ''}`, text: gap?.text ?? '—' }) : null);
    });
  return h('div', { class: 'table-scroll', tabindex: '0', role: 'group', 'aria-label': 'Tableau des étapes' }, h('table', { class: 'figures-table' }, h('caption', { class: 'sr-only', text: 'Ce que franchit chaque étape' }),
    h('thead', {}, h('tr', {}, cells('th', head))), h('tbody', {}, body)));
}

/** Ce qu'il se passe à chaque date : qui entre, qui va au bout, et le taux. Répartie, le taux de chaque valeur. */
export function datedColumns({ funnel: { whole }, lines, split }) {
  if (split) return lines;
  const number = (name, values) => ({ name, values, say: (value) => (known(value) ? nf.format(value) : '—') });
  return [number('Entrées', whole.entered), number('Au bout', whole.converted), ...lines.map((line) => ({ ...line, name: 'Taux' }))];
}

/** Pour un tableur : les étapes, ou les dates quand c'est l'évolution qui se montre. */
export function funnelCsv(view) {
  const { funnel, answer, lines, look, split } = view;
  const rows = [...(split ? funnel.values : []), funnel.whole];
  if (look.chart === 'line') {
    return csv([['Date', ...rows.flatMap((row) => (split ? [`${row.name} : entrées`, `${row.name} : au bout`] : ['Entrées', 'Au bout'])), ...lines.map((line) => `${line.name} (%)`)],
      ...answer.axis.map((day, i) => [day, ...rows.flatMap((row) => [row.entered[i], row.converted[i]]), ...lines.map((line) => line.values[i])])]);
  }
  const rate = (n, among) => (among ? Math.round((n * 1000) / among) / 10 : null);
  return csv([[...(split ? ['Valeur'] : []), 'Rang', 'Étape', funnel.unit[1], 'Du début (%)', 'De la précédente (%)', 'Temps médian (s)', 'Temps moyen (s)', ...(answer.compared ? ['Avant'] : [])],
    ...rows.flatMap((row) => funnel.names.map((name, i) => [...(split ? [row.name] : []), i + 1, name, row.reached[i], rate(row.reached[i], row.reached[0]), i ? rate(row.reached[i], row.reached[i - 1]) : null,
      ...[row.median, row.average].map((list) => (i && known(list[i - 1]) ? Math.round(list[i - 1]) : null)), ...(answer.compared ? [row.previous?.[i] ?? null] : [])]))]);
}

/** Ce que veut dire « aller au bout », en une phrase. */
export function rulesText({ draft }) {
  const who = draft.across === 'visitor' ? 'par une même personne reconnue' : 'dans une même visite';
  const how = { loose: 'dans l’ordre', strict: 'l’une juste après l’autre', any: 'dans n’importe quel ordre' }[draft.order] ?? 'dans l’ordre';
  return `Étapes franchies ${who}, ${how}${draft.window ? `, en ${windowText(draft.window)} au plus` : ''}.`;
}

export function funnelSentence({ funnel: { whole, unit }, answer }) {
  const [entered, done] = [whole.reached[0], whole.reached.at(-1)];
  return `${count(entered, `${unit[0]} entrée`, `${unit[1]} entrées`)}, ${nf.format(done)} au bout, soit ${share(part(done, entered), answer.rounded)}.`;
}

/** Ce qu'il faut savoir pour ne pas se tromper en lisant ces nombres. */
export function funnelNotes({ funnel, answer, look, split, drawn, lines }) {
  const { whole, unit, running, unknown_visitors: unknown, excluded, valued_at: valued } = funnel;
  const out = [];
  if (running) {
    const [entered, done] = [whole.settled[0], whole.settled.at(-1)];
    out.push(`${count(running, `${unit[0]} entrée`, `${unit[1]} entrées`)} depuis peu ${running > 1 ? 'ont' : 'a'} encore le temps d’aller au bout.${entered ? ` Parmi les autres, ${share(done / entered, false)} y sont ${done > 1 ? 'allées' : 'allée'}.` : ''}`);
  }
  if (unknown) out.push(`${count(unknown, 'visiteur anonyme a fait', 'visiteurs anonymes ont fait')} la première étape sans pouvoir être suivi${unknown > 1 ? 's' : ''} d’une visite à l’autre : ${unknown > 1 ? 'ils ne sont' : 'il n’est'} pas dans ces nombres.`);
  if (excluded) out.push(`${count(excluded, `${unit[0]} écartée`, `${unit[1]} écartées`)} par une exclusion.`);
  const late = valued.slice(1).reduce((n, one) => n + one, 0);
  if (split && late) out.push(`Pour ${count(late, unit[0], unit[1])}, la valeur vient d’une étape après la première. ${unit[1] === 'visites' ? 'Les visites' : 'Les personnes'} qui s’arrêtent avant n’en ont pas : le taux de ces valeurs est donc trop haut.`);
  if (look.chart === 'line') {
    if (unit[0] === 'personne') out.push('Une personne qui entre à plusieurs dates compte à chacune : les dates ne s’additionnent pas.');
    if (lines.some((line) => line.values.some((value, i) => value === null && (whole.entered[i] ?? 0) > 0))) out.push('Une date de moins de cinq entrées n’a pas de taux.');
  }
  if (lines.length > drawn.length) out.push(`Le graphique montre les ${drawn.length} plus grandes valeurs ; ${count(lines.length - drawn.length, 'autre est', 'autres sont')} dans le tableau.`);
  if (answer.rounded) out.push('Site mesuré sans bandeau : les nombres sont à la dizaine, et les taux se calculent sur eux.');
  return out;
}

/** Pourquoi un entonnoir ne montre rien ; null s'il a quelque chose à montrer. */
export function funnelSilence({ funnel: { whole, names, unknown_visitors: unknown }, answer, draft }) {
  if (whole.reached[0] > 0 || whole.previous?.[0] > 0) return null;
  const first = draft.order === 'any' ? 'une étape' : `la première étape, « ${names[0]} »`;
  if (answer.rounded) return { text: `Moins de cinq visiteurs ont franchi ${first} : sans bandeau, ces nombres ne se donnent pas.`, actions: ['year'] };
  if (unknown) {
    return { brief: 'Aucune personne reconnue à la première étape.', text: `${count(unknown, 'visiteur a', 'visiteurs ont')} franchi ${first}, mais aucun n’est reconnu d’une visite à l’autre. Suivez plutôt les étapes d’une même visite.`, actions: ['visits', 'year'] };
  }
  const filtered = draft.groups.some((group) => group.filters.length) || draft.series.some((one) => one.filters.length);
  return { text: `Personne n’a franchi ${first} sur cette période${filtered ? ', avec ces conditions' : ''}.`, actions: [...(filtered ? ['unfilter'] : []), 'year'] };
}
