// Une rétention telle qu'elle se lit : ses cohortes, sa moyenne, son fichier et ses phrases. answer.js s'en sert pour
// les réponses de ce type, comme d'entonnoir.js pour les entonnoirs.

import { STEP_NAMES, further } from './answer.js';
import { conditionsOf, stepName } from './entonnoir.js';
import { count, csv, dayLabel, fr, h, longYear, nf, share, stepLabel, undrawn } from './ui.js';

const ROWS = 60;
const NEXT = { day: 'le lendemain', week: 'la semaine suivante', month: 'le mois suivant' };
/** Le seul pas d'une rétention qui n'en suit qu'un. */
const ONLY = { day: 'le jour', week: 'la semaine', month: 'le mois' };
const FINISHED = { day: 'Jours terminés', week: 'Semaines terminées', month: 'Mois terminés' };
const SAME = { day: 'Même jour', week: 'Même semaine', month: 'Même mois' };
/** Pas suivis quand rien n'est dit (src/analysis/retention.rs). */
export const USUAL_STEPS = { day: '14', week: '8', month: '12' };
const known = (value) => value !== null && value !== undefined;

/** Vrai si le retour est un geste choisi : sinon, toute nouvelle visite en est un. Un lien de partage tait ses
 *  conditions, et dit seulement qu'il en a. */
export const returns = ({ series: [, back] }) => Boolean(back) && (back.what !== 'site' || back.filters.length > 0 || Boolean(back.partial));

/** Le moment du premier retour, dont la part est celle qu'on annonce : « la semaine suivante ou plus tard ». */
export const returnTime = ({ interval }, { cumulative }) => `${NEXT[interval]}${cumulative ? ' ou plus tard' : ''}`;

/** Les pas de l'axe. Celui du départ ne se montre que si le retour est un geste précis : revenir le jour même sans
 *  rien dire de plus n'apprend rien. */
export const stepsAfter = (answer, draft) => answer.axis.map((n) => (n === '0'
  ? { short: SAME[answer.interval], long: SAME[answer.interval], incomplete: false }
  : { short: `+${n}`, long: `${count(Number(n), ...STEP_NAMES[answer.interval])} après`, incomplete: false })).slice(returns(draft) ? 0 : 1);

/** Ce qu'il faut pour montrer une rétention. `lines` : celles de `viewOf`, qui ont leur nom et leur couleur. */
export function retentionOf(answer, draft, lines) {
  const { retention } = answer;
  const floor = [answer.measured_from, answer.detail_from].filter(Boolean).sort().at(-1) ?? '';
  const from = returns(draft) ? 0 : 1;
  const rows = retention.lines.map((line, i) => {
    const drawn = lines.find((one) => one.rest === line.rest && one.labels.join('\0') === line.labels.join('\0'));
    return { ...line, whole: i === 0, name: i === 0 ? 'Ensemble' : drawn?.name ?? '', color: i === 0 ? null : drawn?.color ?? null, rates: line.rates.slice(from), people: line.sizes.reduce((sum, size) => sum + (size ?? 0), 0) };
  });
  // Avant la mesure, un effectif est inconnu ; après, il est tu : celui de l'ensemble parce qu'il est petit, celui d'une
  // valeur parce qu'elle l'est, ou qu'elle en ferait retrouver une autre.
  const hushed = (row, i) => !known(row.sizes[i]) && retention.cohorts[i] >= floor;
  const said = (row, i) => (hushed(row, i) ? (row.whole ? 'moins de 5' : 'non montré') : null);
  return { ...retention, from, rows, whole: rows[0], values: rows.slice(1), said, quiet: (row) => retention.cohorts.some((_, i) => hushed(row, i)) };
}

/** Part d'une case : de toute la cohorte, ou de ceux revenus au pas d'avant. */
function partOf(row, cohort, column, against) {
  const among = against === 'previous' && column > 1 ? row.returned[cohort][column - 1] : row.sizes[cohort];
  const back = row.returned[cohort][column];
  return known(back) && among ? { back, among, part: back / among } : null;
}

/** Part moyenne de ceux qui reviennent au premier pas après le départ. */
const after = ({ retention: { whole, from } }) => whole.rates[1 - from];

const followed = ({ retention: { whole }, draft }) => (draft.start === 'recurring' ? count(whole.people, 'départ suivi', 'départs suivis') : draft.group ? count(whole.people, 'groupe suivi', 'groupes suivis') : count(whole.people, 'personne suivie', 'personnes suivies'));

/** En tête de la colonne des effectifs. */
const counted = (draft) => (draft.start === 'recurring' ? 'Départs' : draft.group ? 'Groupes' : 'Personnes');

/** « 42 % des personnes reconnues reviennent la semaine suivante. » */
export function retentionHeadline(view) {
  const { answer, draft } = view;
  const first = after(view);
  const people = followed(view);
  const wait = Number(draft.steps) > 1 ? `ses ${count(Number(draft.steps), ...STEP_NAMES[answer.interval])}` : `${ONLY[answer.interval]} qui suit son départ`;
  return h('p', { class: 'funnel-summary' }, known(first)
    ? [h('strong', { text: share(first / 100) }), fr(` reviennent ${returnTime(answer, draft)}. ${people}.`)]
    : fr(draft.cumulative ? `${people}. Aucune cohorte n’a encore fini ${wait} : la moyenne attend.`
      : `${people} : ${NEXT[answer.interval]} n’est pas encore ${answer.interval === 'week' ? 'finie' : 'fini'}.`));
}

/** Plus la part est grande, plus la case est foncée. La racine sépare les petites parts, les plus courantes ; à moitié
 *  au plus, le texte y reste lisible. */
function shade(cell, part) {
  cell.style.setProperty('--fond', `${(50 * Math.sqrt(Math.min(1, part))).toFixed(1)}%`);
  return cell;
}

function cellOf(row, cohort, column, { answer, draft, retention }) {
  const value = row.returned[cohort][column];
  if (!known(value)) return h('td', { class: 'cell pending' }, h('span', { class: 'sr-only', text: known(row.sizes[cohort]) ? 'Pas encore commencé' : retention.said(row, cohort) ? 'Non montré' : 'Inconnu' }));
  const found = partOf(row, cohort, column, draft.against);
  const running = column >= retention.done[cohort];
  const cell = h('td', { class: `cell${running ? ' running' : ''}`, 'data-cohort': cohort, 'data-step': column, title: fr(`${nf.format(value)} sur ${nf.format(found?.among ?? 0)}${running ? ` : ${STEP_NAMES[answer.interval][0]} en cours` : ''}`) },
    found ? share(found.part) : '–', running ? h('span', { class: 'sr-only', text: ', en cours' }) : null);
  if (!running) shade(cell, found?.part ?? 0);
  return cell;
}

const rateCells = (values) => values.map((value) => {
  if (!known(value)) return h('td', { class: 'cell pending' }, h('span', { class: 'sr-only', text: 'Pas encore connu' }));
  return shade(h('td', { class: 'cell', text: share(value / 100) }), value / 100);
});

const frame = (name, head, body, more = null) => h('div', { class: 'table-scroll retention', tabindex: '0', role: 'group', 'aria-label': name },
  h('table', {}, h('caption', { class: 'sr-only', text: name }), h('thead', {}, head), body), more);

const heads = (first, view) => h('tr', {}, h('th', { scope: 'col', text: first }), h('th', { scope: 'col', class: 'num', text: counted(view.draft) }),
  view.steps.map((step) => h('th', { scope: 'col', class: 'step', title: step.long }, h('span', { 'aria-hidden': 'true', text: step.short }), h('span', { class: 'sr-only', text: step.long }))));

/** Une ligne par cohorte, une case par pas. */
function cohortsOf(view, row) {
  const { retention, answer, steps } = view;
  const body = h('tbody', { 'data-line': retention.rows.indexOf(row) }, h('tr', { class: 'mean-row', title: 'Part moyenne' }, h('th', { scope: 'row' }, 'Tous les départs', h('span', { class: 'sr-only', text: ', en moyenne' })), h('td', { class: 'num', text: nf.format(row.people) }), rateCells(row.rates)));
  const more = h('button', { class: 'link', type: 'button', onclick: () => further(body, fill) });
  const fill = () => {
    const from = body.children.length - 1;
    body.append(...retention.cohorts.slice(from, from + ROWS).map((start, i) => {
      const cohort = from + i;
      const size = row.sizes[cohort];
      const label = stepLabel(start, answer.interval);
      return h('tr', {}, h('th', { scope: 'row', title: label.long, text: answer.interval === 'month' ? label.long : label.short }),
        h('td', { class: 'num', ...(size ? { 'data-cohort': cohort } : {}), text: known(size) ? nf.format(size) : retention.said(row, cohort) ?? '—' }),
        steps.map((_, n) => cellOf(row, cohort, retention.from + n, view)));
    }));
    const left = retention.cohorts.length + 1 - body.children.length;
    more.hidden = left <= 0;
    more.textContent = `Afficher ${count(Math.min(left, ROWS), 'cohorte', 'cohortes')} de plus`;
  };
  fill();
  return frame('Part de chaque cohorte qui revient, pas après pas', heads('Départ', view), body, more);
}

/** Le tableau : les valeurs d'une répartition d'abord, puis les cohortes de celle qu'on choisit. */
export function retentionTable(view) {
  const { retention: { whole, values }, split } = view;
  if (!split || !values.length) return cohortsOf(view, whole);
  const rows = [whole, ...values];
  const box = h('div', {}, cohortsOf(view, whole));
  const choice = h('label', { class: 'setting cohort-choice' }, h('span', { text: 'Cohortes de' }),
    h('select', { class: 'field', name: 'cohortes', onchange: (event) => box.replaceChildren(cohortsOf(view, rows[event.target.selectedIndex])) },
      rows.map((row) => h('option', { text: row.name }))));
  return h('div', {}, frame('Part moyenne de ceux qui reviennent, valeur par valeur', heads('Valeur', view),
    h('tbody', {}, rows.map((row) => h('tr', {}, h('th', { scope: 'row' }, h('span', {}, known(row.color) ? h('i', { class: `swatch c${row.color}` }) : null, row.name)), h('td', { class: 'num', text: nf.format(row.people) }), rateCells(row.rates))))),
  choice, box);
}

/** Le nombre que montre la case touchée, tel que le lit personnes.js ; null ailleurs. */
export function retentionPoint({ retention }, target) {
  const cell = target.closest('[data-cohort]');
  if (!cell) return null;
  const { labels, whole } = retention.rows[Number(cell.closest('[data-line]').dataset.line)];
  return { at: retention.cohorts[Number(cell.dataset.cohort)], ...(known(cell.dataset.step) ? { step: Number(cell.dataset.step) } : {}), ...(whole ? {} : { labels }) };
}

/** Pour un tableur : combien partent et combien reviennent, cohorte par cohorte, puis la moyenne. */
export function retentionCsv(view) {
  const { retention, steps, split, draft, answer } = view;
  const rows = split ? [...retention.values, retention.whole] : [retention.whole];
  const cell = (row, cohort, column) => row.returned[cohort][column] ?? null;
  return csv([[...(split ? ['Valeur'] : []), 'Départ', counted(draft), ...steps.map((step) => step.long), FINISHED[answer.interval]],
    ...rows.flatMap((row) => [
      ...retention.cohorts.map((start, i) => [...(split ? [row.name] : []), start, row.sizes[i] ?? retention.said(row, i), ...steps.map((_, n) => cell(row, i, retention.from + n)), Math.max(0, retention.done[i] - retention.from)]),
      [...(split ? [row.name] : []), 'Tous les départs (moyenne, en %)', row.people, ...row.rates.map((value) => (known(value) ? Math.round(value * 10) / 10 : null))],
    ])]);
}

const STARTS = { first_in_period: 'la première fois de la période', first_ever: 'la toute première fois', recurring: 'à chaque fois' };
/** Ce que compte cette rétention, en deux phrases. */
export function retentionRules({ draft, goals = [] }) {
  const [start, back] = draft.series;
  const asked = (one) => conditionsOf(one) || (one.partial ? ', sous conditions' : '');
  const from = start.what === 'site' ? `${{ first_in_period: 'première visite de la période', first_ever: 'toute première visite', recurring: 'chaque visite' }[draft.start]}${asked(start)}` : `« ${stepName(start, goals)} », ${STARTS[draft.start]}`;
  const to = back && back.what !== 'site' ? `« ${stepName(back, goals)} »` : `toute nouvelle visite${back ? asked(back) : ''}`;
  return `Départ : ${from}. Retour : ${to}${draft.cumulative ? ', ce pas-là ou plus tard' : ''}.`;
}

export function retentionSentence(view) {
  const first = after(view);
  return `${known(first) ? `${share(first / 100)} reviennent ${returnTime(view.answer, view.draft)}. ` : ''}${followed(view)}.`;
}

/** Ce qu'il faut savoir pour ne pas se tromper en lisant ces nombres. */
export function retentionNotes({ retention, answer, draft, look, lines, drawn, split }, table = true) {
  const out = [];
  const [start] = draft.series;
  const plain = start.what === 'site' && !start.filters.length;
  const unknown = retention.unknown_visitors;
  const step = STEP_NAMES[answer.interval][0];
  if (retention.done.some((done, i) => known(retention.whole.sizes[i]) && done <= Number(draft.steps))) out.push(`${look.chart === 'table' ? 'Les cases sans fond sont en cours : la moyenne ne les compte pas.' : 'La moyenne ne compte pas ce qui est en cours.'}${draft.cumulative ? ' Un cumul attend la fin du dernier pas montré.' : ''}`);
  if (draft.start === 'first_in_period') out.push(`Les habitués comptent aussi, à leur première fois de la période : les premières cohortes en réunissent davantage. « La toute première fois » ne garde que les nouveaux.`);
  if (draft.start === 'first_ever' && !plain && answer.detail_from) out.push(`La toute première fois se cherche dans ce que le site garde encore, depuis le ${dayLabel(answer.detail_from, longYear)}.`);
  if (draft.start === 'recurring') out.push(`${draft.group ? 'Un groupe' : 'Une personne'} compte dans la cohorte de chaque ${step} où ${draft.group ? 'il' : 'elle'} part : les effectifs ne s’additionnent pas en ${draft.group ? 'groupes' : 'personnes'}.`);
  if (draft.against === 'previous') out.push('À partir du deuxième pas, chaque part se rapporte à ceux qui sont revenus au pas d’avant.');
  if (unknown) out.push(`${count(unknown, 'visiteur anonyme a fait', 'visiteurs anonymes ont fait')} le départ sans pouvoir être suivi${unknown > 1 ? 's' : ''} d’une visite à l’autre : ${unknown > 1 ? 'ils ne sont' : 'il n’est'} pas dans ces nombres.`);
  if (retention.quiet(retention.whole)) out.push('Une cohorte de moins de cinq personnes ne se montre pas.');
  if (split && (retention.values.some(retention.quiet) || (retention.whole.people && !retention.values.length))) out.push('Une valeur de moins de cinq personnes ne se montre pas, et d’autres se taisent parfois avec elle, sans quoi une soustraction la donnerait. L’effectif et la moyenne d’une valeur ne comptent que ce qui est montré.');
  if (look.chart !== 'table' && lines.length > drawn.length) out.push(`${look.chart === 'line' ? 'La courbe montre' : 'Seules se montrent'} les ${drawn.length} valeurs où l’on revient le plus ; ${undrawn(lines.length - drawn.length, table)}.`);
  return out;
}

/** Pourquoi une rétention ne montre rien ; null si elle a quelque chose à montrer. */
export function retentionSilence({ retention: { whole, quiet, unknown_visitors: unknown }, draft }) {
  if (whole.people) return null;
  if (quiet(whole)) return { hushed: true, text: 'Chaque cohorte compte moins de cinq personnes : ce lien ne les montre pas.', actions: [] };
  const how = 'Une rétention suit les visiteurs qui ont donné leur accord (synalyse(\'consent\', true)) et les utilisateurs connectés (synalyse(\'identify\', identifiant)) ; les autres sont anonymes d’un jour à l’autre.';
  if (unknown) return { brief: 'Aucune personne reconnue au départ.', text: `${count(unknown, 'visiteur a', 'visiteurs ont')} fait le départ, mais aucun n’est reconnu d’une visite à l’autre. ${how}`, actions: ['year'] };
  const filtered = draft.groups.some((group) => group.filters.length) || draft.series.some((one) => one.filters.length);
  if (draft.group) return { brief: 'Aucun départ sur cette période.', text: `Aucun groupe n’a fait le départ sur cette période${filtered ? ', avec ces conditions' : ''}. Seules comptent les actions faites dans un groupe.`, actions: [...(filtered ? ['unfilter'] : []), 'year'] };
  return { brief: 'Aucun départ sur cette période.', text: `Personne n’a fait le départ sur cette période${filtered ? ', avec ces conditions' : ''}.${filtered ? '' : ` ${how}`}`, actions: [...(filtered ? ['unfilter'] : []), 'year'] };
}
