// Réponse d'une analyse : ses noms, son graphique, son tableau et son fichier. L'éditeur s'en sert, et tout écran
// qui montrera une analyse enregistrée fera de même : un même calcul se lit partout pareil.

import { PARTLY, axisNumber, shareChart, timeChart } from './chart.js';
import { datedColumns, durationsChart, funnelCsv, funnelNotes, funnelOf, funnelSentence, funnelSilence, rulesText, stepName, stepsChart, stepsTable } from './entonnoir.js';
import { FILTER_NAMES, displayLabel, eventLabel } from './labels.js';
import { pathsCsv, pathsHeadline, pathsNotes, pathsOf, pathsRules, pathsSentence, pathsSilence, pathsTable, flowChart } from './parcours.js';
import { retentionCsv, retentionHeadline, retentionNotes, retentionOf, retentionRules, retentionSentence, retentionSilence, retentionTable, returnTime, returns, stepsAfter } from './retention.js';
import { change, count, csv, dayLabel, duration, fr, h, longYear, nf, share, stepLabel } from './ui.js';

/** Courbes d'un graphique : au-delà, les couleurs ne se distinguent plus, et le tableau prend le relais. */
const DRAWN = 8;
/** Courbes dont la période d'avant est tracée aussi. */
const COMPARED = 3;
const FIGURES = 4;
const ROWS = 60;
const COLUMNS = 24;

const STAGES = { new: ['Nouveaux', 1], returning: ['Fidèles', 3], back: ['Revenus', 7], gone: ['Partis', 2] };
export const STEP_NAMES = { hour: ['heure', 'heures'], day: ['jour', 'jours'], week: ['semaine', 'semaines'], month: ['mois', 'mois'] };
export const PER_STEP = { hour: 'par heure', day: 'par jour', week: 'par semaine', month: 'par mois' };
/** Affichages qui additionnent les séries ou les dates, tels que la liste des réglages les nomme. */
export const SUMS = [['stacked', 'Barres empilées'], ['area', 'Aires'], ['cumulative', 'Cumul'], ['shares', 'Parts']];
const NUMBER_MATHS = {
  sum: 'Somme de', avg: 'Moyenne de', min: 'Plus petite valeur de', max: 'Plus grande valeur de', median: 'Médiane de',
  p75: '75 % sont sous :', p90: '90 % sont sous :', p95: '95 % sont sous :', p99: '99 % sont sous :',
};
const PAGE_NAMES = { path: 'Page', host: 'Domaine', title: 'Titre de la page' };
const SESSION_NAMES = { ...FILTER_NAMES, entry: "Page d'entrée", exit: 'Page de sortie' };

/** Nom d'une propriété, tel que l'écran l'écrit. */
export const propertyName = ({ on, key }) => (on === 'page' ? PAGE_NAMES[key] : on === 'session' ? SESSION_NAMES[key] : null) ?? key;

/** Nom d'une série : celui qu'on lui a donné, sinon ce qu'elle compte. */
export function seriesName(one, goals = [], kind = 'trends') {
  if (kind === 'funnel') return stepName(one, goals);
  if (one.label) return one.label;
  const events = (one.events ?? []).filter(Boolean);
  const views = events.length === 1 && events[0] === '$pageview';
  const what = one.what === 'page' ? one.page || '…' : one.what === 'event' ? events.map(eventLabel).join(' ou ')
    : one.what === 'goal' ? goals.find((goal) => String(goal.id) === String(one.goal))?.name ?? 'objectif supprimé' : '';
  const where = one.what === 'page' ? ` sur ${what}` : what ? ` avec « ${what} »` : '';
  if (NUMBER_MATHS[one.math]) return `${NUMBER_MATHS[one.math]} « ${one.property || '…'} »${what ? `, ${what}` : ''}`;
  if (kind !== 'trends' && one.what === 'site') return 'Tout le site';
  switch (one.math) {
    case 'visitors': return `Visiteurs${where}`;
    case 'sessions': return `Visites${where}`;
    case 'active_7d': return `Utilisateurs actifs sur 7 jours${where}`;
    case 'active_30d': return `Utilisateurs actifs sur 30 jours${where}`;
    default: {
      const base = one.what === 'site' ? 'Événements' : views ? 'Pages vues' : one.what === 'page' ? `Pages vues${where}` : what || 'Événement à choisir';
      return one.math === 'per_visitor' ? `${base}, par visiteur` : base;
    }
  }
}

/** Une valeur d'une répartition, telle qu'elle se lit. */
export const valueName = (labels, draft) => labels.map((text, i) => displayLabel(draft.by[i].on === 'session' ? draft.by[i].key : '', text)).join(' · ');

const sumOf = (values) => values.reduce((sum, value) => sum + (value ?? 0), 0);
const known = (value) => value !== null && value !== undefined;

/** Somme depuis le début de la période. */
export function running(values) {
  let sum = 0; let open = false;
  return values.map((value) => {
    if (known(value)) { sum += value; open = true; }
    return open && known(value) ? sum : null;
  });
}

/** Moyenne des dernières valeurs, celle-ci comprise ; une valeur inconnue ne compte pas. */
export const smoothed = (values, size) => values.map((value, i) => {
  if (!known(value)) return null;
  const last = values.slice(Math.max(0, i + 1 - size), i + 1).filter(known);
  return sumOf(last) / last.length;
});

/** Écrit un nombre selon l'affichage choisi. */
function formatter(look, own) {
  const digits = look.decimals;
  const number = (value, most) => new Intl.NumberFormat('fr-FR', {
    minimumFractionDigits: digits ?? 0, maximumFractionDigits: digits ?? most,
  }).format(value);
  // Un taux et les séries dont il vient n'ont pas la même unité : celle qu'on choisit est celle du taux.
  const format = own ? look.format : 'number';
  const text = {
    percent: (value) => `${number(value, 1)} %`,
    euro: (value) => new Intl.NumberFormat('fr-FR', { style: 'currency', currency: 'EUR', minimumFractionDigits: digits ?? 0, maximumFractionDigits: digits ?? 2 }).format(value),
    seconds: (value) => duration(value),
  }[format] ?? ((value) => number(value, 2));
  const [before, after] = own ? [look.prefix, look.suffix] : [];
  return (value) => `${before ? `${before} ` : ''}${text(value)}${after ? ` ${after}` : ''}`;
}

const GRADUATIONS = { percent: (value) => `${axisNumber(value)} %`, euro: (value) => `${axisNumber(value)} €`, seconds: duration };

/**
 * Ce qu'un écran montre d'une réponse. `draft` : la définition telle que l'éditeur la tient (analyses.js).
 */
export function viewOf(answer, draft, goals) {
  const funnel = answer.kind === 'funnel';
  const retention = answer.kind === 'retention';
  // Sans bandeau, un entonnoir n'a pas de durées à montrer, même enregistré avec elles.
  const look = funnel || retention ? { ...draft.look, format: 'percent', ...(funnel && answer.rounded && draft.look.chart === 'durations' ? { chart: 'steps' } : {}) } : draft.look;
  const lifecycle = answer.kind === 'lifecycle';
  const split = draft.by.length > 0;
  // Une formule se nomme F1 à F9 : « F » seul est la sixième série.
  const formulas = answer.kind === 'trends' && answer.lines.some((line) => /^F\d$/.test(line.id));
  const many = new Set(answer.lines.map((line) => line.id)).size > 1;

  const read = retention && !returns(draft) ? answer.lines.map((line) => ({ ...line, values: line.values.slice(1) })) : answer.lines;
  const lines = read.map((line) => {
    const series = draft.series.find((one) => one.id === line.id);
    const formula = draft.formulas.find((one) => one.id === line.id);
    const base = funnel ? 'Vont au bout' : retention ? (look.chart === 'number' ? `Reviennent ${returnTime(answer, draft)}` : 'Reviennent') : lifecycle ? STAGES[line.id][0] : formula ? formula.label || formula.expr : seriesName(series, goals, answer.kind);
    // Un lien de partage peut taire toutes les valeurs d'une rétention : il ne reste que l'ensemble.
    const label = line.rest ? 'Autres' : !line.labels.length ? 'Ensemble' : valueName(line.labels, draft);
    const name = !split ? base : many ? `${base} : ${label}` : label;
    const format = funnel && answer.rounded ? (value) => share(value / 100, true) : formatter(look, !formulas || Boolean(formula));
    // Sans bandeau, un zéro arrondi veut dire « moins de cinq visiteurs » ; seuls ces totaux-là sont exacts.
    const exact = !answer.rounded || (series && ((series.what === 'site' && series.math !== 'total')
      || (series.what === 'event' && series.math === 'total' && series.events.every((event) => event === '$pageview'))));
    // Le graphique d'un cycle de vie descend les départs sous zéro ; leur nombre se lit sans signe.
    const say = (value) => {
      if (!known(value)) return '—';
      if (!exact && value === 0) return formula || funnel ? '—' : 'moins de 5';
      return format(lifecycle ? Math.abs(value) : value);
    };
    // Ce que pèse un taux : le plus petit des nombres dont il vient. Une moyenne, on ne le sait pas.
    const cited = formula ? answer.lines.filter((one) => formula.expr.includes(one.id) && one.rest === line.rest && one.labels.join('\0') === line.labels.join('\0')) : [];
    const entries = answer.funnel?.lines.find((one) => one.rest === line.rest && one.labels.join('\0') === line.labels.join('\0'));
    const weight = entries ? [entries.reached[0], entries.previous?.[0] ?? 0] : cited.length ? [Math.min(...cited.map((one) => one.total ?? 0)), Math.min(...cited.map((one) => one.previous?.total ?? 0))] : undefined;
    const averaged = series && !['total', 'visitors', 'sessions', 'active_7d', 'active_30d', 'sum'].includes(series.math);
    // Un maximum ne se soustrait pas : il se lit à côté, sans écart.
    const loose = line.estimated || line.previous?.estimated;
    // Un taux tiré d'un nombre tu ne se compare pas ; un nombre tu se dit comme à l'écran.
    const hushed = !exact && line.previous && (line.previous.total === 0 || line.total === 0);
    const gap = !line.previous || (hushed && (formula || funnel)) ? null
      : loose ? (known(line.total) && known(line.previous.total) ? { text: `contre ${line.previous.estimated ? '≈ ' : ''}${say(line.previous.total)}`, tone: '' } : null)
        : change(line.total, line.previous.total, { format: hushed ? say : format, rounded: !exact, whole: funnel && !exact, points: look.format === 'percent' && (!formulas || Boolean(formula)), weight: weight ?? (averaged ? [Infinity, Infinity] : undefined) });
    // Une moyenne de nombres entiers n'a pas besoin de deux décimales, et celle de nombres arrondis, d'aucune.
    const middle = mean(line.values);
    const plain = !formula && (formulas || (look.format === 'number' && !look.decimals)) && line.values.every((value) => !known(value) || Number.isInteger(value));
    const average = plain && known(middle) ? Number(middle.toFixed(exact ? 1 : 0)) : middle;
    return { ...line, name, format, exact, say, gap, formula: Boolean(formula), average, last: line.values.findLast(known) ?? null };
  });
  // Une formule est la réponse ; les séries dont elle vient la suivent.
  lines.sort((a, b) => b.formula - a.formula);

  // Une formule se lit seule : ses séries, d'un autre ordre de grandeur, restent dans le tableau.
  const main = formulas ? lines.filter((line) => line.formula) : lines;
  const ranked = main.filter((line) => !line.rest);
  const largest = new Set(ranked.toSorted((a, b) => (b.total ?? 0) - (a.total ?? 0)).slice(0, DRAWN));
  let next = 0;
  for (const line of main) line.color = lifecycle ? STAGES[line.id][1] : line.rest ? 0 : largest.has(line) ? (next += 1) : null;

  const steps = retention ? stepsAfter(answer, draft) : answer.kind === 'stickiness'
    ? answer.axis.map((n) => ({ short: n, long: `${count(Number(n), ...STEP_NAMES[answer.interval])} de présence`, incomplete: false }))
    : answer.axis.map((start, i) => ({ ...stepLabel(start, answer.interval), incomplete: answer.incomplete.includes(i) }));
  const view = { answer, draft, look, lines, main, drawn: main.filter((line) => line.color !== null), steps, lifecycle, split };
  if (retention) return { ...view, goals, retention: retentionOf(answer, draft, lines) };
  if (answer.kind === 'paths') return { ...view, goals, paths: pathsOf(answer, { ...draft, look }, goals) };
  return funnel ? { ...view, goals, funnel: funnelOf(answer, draft, goals, lines) } : view;
}

function mean(values) {
  const read = values.filter(known);
  return read.length ? sumOf(read) / read.length : null;
}

/** Vrai si cet affichage a un sens ici : un cumul, un empilement ou des parts additionnent. */
export const addsUp = (view) => view.main.every((line) => line.adds);

const longMonthDay = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'long', timeZone: 'UTC' });
/** Période, en toutes lettres. */
export function periodText(from, to) {
  const last = dayLabel(to, longYear);
  return from === to ? `le ${last}` : `du ${dayLabel(from, from.slice(0, 4) === to.slice(0, 4) ? longMonthDay : longYear)} au ${last}`;
}

const total = (line, of = line) => `${of?.estimated && of.total ? '≈ ' : ''}${line.say(of?.total)}`;
const figureOf = (line, figure) => (figure === 'average' ? line.say(line.average) : figure === 'last' ? line.say(line.last) : total(line));

/** Chiffres clés : un par série, tant qu'ils tiennent sur une rangée. */
export function figures(view, { large = false } = {}) {
  if (view.paths) return pathsHeadline(view);
  if (!large && view.retention) return retentionHeadline(view);
  if (!large && (view.funnel || view.split || view.lifecycle || view.answer.kind === 'stickiness' || view.lines.length > FIGURES)) return null;
  const figure = large ? view.look.figure ?? 'total' : 'total';
  const shown = large ? view.drawn : view.lines;
  return h('dl', { class: large ? 'figures large' : 'figures' }, shown.map((line) => h('div', {},
    h('dt', { text: line.name }),
    h('dd', {}, h('span', { class: 'value', text: figureOf(line, figure) }),
      line.gap && figure === 'total' ? h('span', { class: `delta ${line.gap.tone}`, text: line.gap.text }) : null))));
}

/** Vrai quand l'affichage choisi additionne ce qui ne s'additionne pas : une courbe le remplace. */
const replaced = (view) => !view.lifecycle && SUMS.some(([key]) => key === view.look.chart) && !addsUp(view) && !(view.look.chart === 'area' && view.drawn.length < 2);

/** Vrai si lisser a un sens ici : une tendance au jour, dont le graphique suit les dates. */
export const smooths = (view) => view.answer.kind === 'trends' && view.answer.interval === 'day' && ['line', 'bars', 'stacked', 'area'].includes(view.look.chart);

/** Notes rangées par pas de l'axe : [{ step, notes }]. */
export function placed({ kind, axis, interval }, notes) {
  if (kind === 'stickiness' || kind === 'retention') return [];
  const steps = new Map();
  for (const note of notes.toReversed()) {
    const size = interval === 'hour' ? 13 : 10;
    const at = (note.at.length > 10 ? note.at : `${note.at}T00:00`).slice(0, size);
    const step = axis.findLastIndex((start) => start.slice(0, size) <= at);
    if (step >= 0) steps.set(step, [...(steps.get(step) ?? []), note]);
  }
  return [...steps].sort(([a], [b]) => a - b).map(([step, list]) => ({ step, notes: list }));
}

/** Graphique de la réponse ; null quand l'affichage choisi n'en a pas. `more` : la hauteur et les notes,
 *  voir `timeChart`. */
export function chartOf(view, label, more = {}) {
  const { answer, look, steps, lifecycle, drawn } = view;
  const chart = lifecycle ? 'stacked' : replaced(view) ? 'line' : look.chart;
  if (chart === 'steps') return stepsChart(view, more);
  if (chart === 'flow') return flowChart(view, { ...more, label });
  if (chart === 'durations') return durationsChart(view);
  if (chart === 'number') return figures(view, { large: true });
  if (chart === 'table') return null;
  const format = drawn[0]?.format ?? nf.format;
  if (chart === 'shares' || chart === 'totals') {
    const items = drawn.map((line) => ({ name: line.name, color: line.color, value: line.total ?? 0, text: total(line), vague: !known(line.total) || (!line.exact && !line.total), line }))
      .sort((a, b) => (a.line.rest - b.line.rest) || b.value - a.value);
    return chart === 'shares' ? shareChart({ items, percent: (part) => share(part, answer.rounded), label }) : ranking(items);
  }
  const smooth = look.smooth && smooths(view) ? (values) => smoothed(values, look.smooth) : (values) => values;
  const shape = (values, line) => (chart === 'cumulative' ? running(values) : lifecycle && line.id === 'gone' ? values.map((value) => (value ? -value : value)) : smooth(values));
  const kind = chart === 'cumulative' ? 'line' : chart;
  const compare = drawn.length <= COMPARED && kind !== 'stacked';
  return timeChart({
    ...more, steps, kind, format, label, written: Boolean(look.values), axis: GRADUATIONS[look.format] ?? axisNumber,
    goals: look.targets.filter((target) => Number.isFinite(target.value)),
    whole: drawn.every((line) => line.values.every((value) => !known(value) || Number.isInteger(value))) && !look.smooth,
    say: (value, { line }) => line.say(value),
    series: drawn.map((line) => ({ line, name: line.name, color: line.color, values: shape(line.values, line), previous: compare && line.previous ? shape(line.previous.values, line) : null })),
    previousLabel: view.draft.compare === 'year' ? 'Un an plus tôt' : 'Période d’avant',
  });
}

/** Totaux, du plus grand au plus petit, chacun sur sa barre. */
function ranking(items) {
  const max = Math.max(...items.map((item) => Math.abs(item.value)), 0);
  return h('ul', { class: 'rows ranking' }, items.map(({ line, color, value }) => {
    const row = h('div', { class: `row c${color}` }, h('span', { class: 'name', text: line.name }), h('span', { class: 'num', text: total(line) }),
      line.gap ? h('span', { class: `delta ${line.gap.tone}`, text: line.gap.text }) : null);
    row.style.setProperty('--part', `${max ? (Math.abs(value) / max) * 100 : 0}%`);
    return h('li', {}, row);
  }));
}

const swatch = (line) => (line.color === null || line.color === undefined ? null : h('i', { class: `swatch c${line.color}` }));

/** Montre la suite d'un tableau. Son bouton peut disparaître : le clavier reprend à la première ligne ajoutée. */
export function further(body, fill) {
  const from = body.children.length;
  fill();
  const first = body.children[from]?.firstChild;
  first?.setAttribute('tabindex', '-1');
  first?.focus();
}

/** Une ligne par série : total, moyenne, période d'avant, écart. */
export function summaryTable(view) {
  if (view.funnel) return stepsTable(view);
  if (view.retention) return retentionTable(view);
  if (view.paths) return pathsTable(view);
  const { answer, lines } = view;
  const people = answer.kind === 'stickiness';
  const average = !people && answer.axis.length > 1;
  const compared = lines.some((line) => line.previous);
  const body = h('tbody');
  const more = h('button', { class: 'link', type: 'button', onclick: () => further(body, fill) });
  const fill = () => {
    const from = body.children.length;
    body.append(...lines.slice(from, from + ROWS).map((line) => h('tr', {},
      h('th', { scope: 'row' }, h('span', {}, swatch(line), line.name)),
      h('td', { text: total(line) }),
      average ? h('td', { class: 'mean', text: line.say(line.average) }) : null,
      compared ? h('td', { text: total(line, line.previous) }) : null,
      compared ? h('td', { class: `delta ${line.gap?.tone ?? ''}`, text: line.gap && !line.gap.text.startsWith('contre') ? line.gap.text : '—' }) : null)));
    const left = lines.length - body.children.length;
    more.hidden = left <= 0;
    more.textContent = `Afficher ${count(Math.min(left, ROWS), 'ligne', 'lignes')} de plus`;
  };
  fill();
  return h('div', { class: 'table-scroll' }, h('table', { class: 'figures-table' },
    h('caption', { class: 'sr-only', text: 'Total de chaque série sur la période' }),
    h('thead', {}, h('tr', {}, h('th', { scope: 'col', text: people ? 'Personnes reconnues' : 'Série' }), h('th', { scope: 'col', text: 'Total' }),
      average ? h('th', { class: 'mean', scope: 'col', text: `Moyenne ${PER_STEP[answer.interval]}` }) : null,
      compared ? h('th', { scope: 'col', text: 'Avant' }) : null, compared ? h('th', { scope: 'col', text: 'Écart' }) : null)),
    body), more);
}

/** Valeur de chaque date, construites à l'ouverture : une longue période répartie en cinquante valeurs pèse lourd. */
export function detailTable(view) {
  // Les cohortes et les passages disent déjà tout.
  if (view.retention || view.paths) return null;
  const { steps, answer } = view;
  const lines = view.funnel ? datedColumns(view) : view.lines;
  const shown = lines.slice(0, COLUMNS);
  const box = h('div', { class: 'table-scroll' });
  const build = () => {
    const body = h('tbody');
    const more = h('button', { class: 'link', type: 'button', onclick: () => further(body, fill) });
    const fill = () => {
      const from = body.children.length;
      body.append(...steps.slice(from, from + ROWS).map((step, i) => h('tr', {},
        h('th', { scope: 'row', text: `${step.long}${step.incomplete ? PARTLY : ''}` }), shown.map((line) => h('td', { text: line.say(line.values[from + i]) })))));
      more.hidden = body.children.length >= steps.length;
      more.textContent = `Afficher ${count(Math.min(steps.length - body.children.length, ROWS), 'ligne', 'lignes')} de plus`;
    };
    fill();
    box.replaceChildren(h('table', { class: 'figures-table' }, h('caption', { class: 'sr-only', text: 'Toutes les valeurs' }),
      h('thead', {}, h('tr', {}, h('th', { scope: 'col', text: answer.kind === 'stickiness' ? 'Présence' : 'Date' }), shown.map((line) => h('th', { scope: 'col' }, h('span', {}, swatch(line), line.name))))), body), more);
    const left = lines.length - shown.length;
    if (left > 0) box.append(h('p', { class: 'hint', text: left > 1 ? `Les ${left} autres séries sont dans le fichier CSV.` : 'Une autre série est dans le fichier CSV.' }));
  };
  return h('details', { class: 'more', ontoggle: (event) => event.target.open && !box.firstChild && build() },
    h('summary', { text: answer.kind === 'stickiness' ? 'Détail par durée de présence' : 'Détail par date' }), box);
}

/** Le détail complet, pour un tableur. Un nombre tu s'y dit comme à l'écran : zéro voudrait dire « rien ». */
export function csvOf(view) {
  if (view.funnel) return funnelCsv(view);
  if (view.retention) return retentionCsv(view);
  if (view.paths) return pathsCsv(view);
  const { answer, lines } = view;
  const before = lines.filter((line) => line.previous);
  const cell = (line, value) => (value === 0 && !line.exact ? line.say(0) : value);
  const rows = answer.axis.map((start, i) => [start.replace('T', ' '), ...lines.map((line) => cell(line, line.values[i])), ...before.map((line) => cell(line, line.previous.values[i]))]);
  return csv([[answer.kind === 'stickiness' ? 'Présence' : 'Date', ...lines.map((line) => line.name), ...before.map((line) => `${line.name} (avant)`)], ...rows,
    ['Total', ...lines.map((line) => cell(line, line.total)), ...before.map((line) => cell(line, line.previous.total))]]);
}

/** La réponse en une phrase, lue à voix haute à chaque nouveau résultat. */
export function sentence(view) {
  const { answer, lines } = view;
  if (view.funnel) return fr(`Résultat ${periodText(answer.from, answer.to)}. ${funnelSentence(view)}`);
  if (view.retention) return fr(`Résultat ${periodText(answer.from, answer.to)}. ${retentionSentence(view)}`);
  if (view.paths) return fr(`Résultat ${periodText(answer.from, answer.to)}. ${pathsSentence(view)}`);
  const read = lines.slice(0, 3).map((line) => `${line.name} : ${total(line)}${line.gap ? ` (${line.gap.text})` : ''}`);
  const rest = lines.length > 3 ? `, et ${count(lines.length - 3, 'autre série', 'autres séries')} dans le tableau` : '';
  return fr(`Résultat ${periodText(answer.from, answer.to)}. ${read.join(' ; ')}${rest}.`);
}

/** Ce que disent les chiffres d'une rétention répartie, dont chacun ne porte que le nom de sa valeur. */
const shareSaid = ({ look, split, answer, draft }) => (look.chart === 'number' && split ? `Part de ceux qui reviennent ${returnTime(answer, draft)}. ` : '');

/** Période, découpage et comparaison d'une réponse. */
export function legendText(view) {
  const { answer } = view;
  if (view.paths) return fr(`${pathsRules(view)}, ${periodText(answer.from, answer.to)}.`);
  const { compared } = answer;
  const dated = !view.funnel || view.look.chart === 'line';
  const text = `${periodText(answer.from, answer.to)}${dated ? `, ${PER_STEP[answer.interval]}` : ''}${view.funnel ? `. ${rulesText(view).slice(0, -1)}` : ''}`;
  if (view.retention) return fr(`${shareSaid(view)}Départs ${text}. ${retentionRules(view)}`);
  const until = compared?.until ? ', à la même heure' : '';
  if (answer.kind === 'stickiness') {
    const three = `3 ${STEP_NAMES[answer.interval][1]}`;
    return fr(`${text[0].toUpperCase()}${text.slice(1)}. « ${three} » compte les personnes venues au cours de ${three} ${answer.interval === 'week' ? 'différentes' : 'différents'}.`);
  }
  return `${text[0].toUpperCase()}${fr(text.slice(1))}${compared ? `. Comparé à la période ${periodText(compared.from, compared.to).replace(/^le /, 'du ')}${until}` : ''}.`;
}

/** La même chose en plus court, sous une tuile : le découpage si le graphique en a un, la comparaison sans ses dates. */
export function briefText(view) {
  const { answer, draft, look, lifecycle } = view;
  if (answer.kind === 'stickiness' || view.paths) return legendText(view);
  if (view.retention) return `${shareSaid(view)}Départs ${periodText(answer.from, answer.to)}, ${PER_STEP[answer.interval]}.`;
  const whole = !lifecycle && ['number', 'totals', 'shares', 'table', 'steps', 'durations'].includes(look.chart);
  const text = `${periodText(answer.from, answer.to)}${whole ? '' : `, ${PER_STEP[answer.interval]}`}`;
  return `${text[0].toUpperCase()}${text.slice(1)}.${answer.compared && look.chart !== 'durations' ? ` Écart avec ${draft.compare === 'year' ? 'l’année' : 'la période'} d’avant.` : ''}`;
}

/** Ce que la période demandée a d'inconnu. */
function unknowns({ answer }) {
  const day = (text) => dayLabel(text, longYear);
  return [
    answer.measured_from > answer.from ? `Ce site est mesuré depuis le ${day(answer.measured_from)} : avant, rien n’est connu.` : '',
    answer.detail_from > answer.from ? `Le détail des visites d’avant le ${day(answer.detail_from)} n’est plus conservé : seuls les totaux du site le sont.` : '',
  ].filter(Boolean).map(fr);
}

/** Ce qu'il faut savoir pour ne pas se tromper en lisant ces nombres. */
export function notes(view) {
  const { answer, draft, lines } = view;
  const out = unknowns(view);
  if (view.funnel) return [...out, ...funnelNotes(view).map(fr)];
  if (view.retention) return [...out, ...retentionNotes(view).map(fr)];
  if (view.paths) return [...out, ...pathsNotes(view).map(fr)];
  if (replaced(view)) out.push(`Ces nombres ne s’additionnent pas : une courbe remplace l’affichage « ${SUMS.find(([key]) => key === view.look.chart)[1]} ».`);
  if (lines.some((line) => line.formula && !known(line.total) && line.values.some(known))) out.push('Le calcul n’a pas de total : ses séries ne sont pas connues sur les mêmes jours.');
  if (answer.compared && lines.some((line) => known(line.total) && line.previous && !known(line.previous.total))) out.push('Écart non calculé : la période d’avant n’est pas entièrement connue.');
  if (lines.some((line) => line.estimated || line.previous?.estimated)) out.push('Les visiteurs de plusieurs jours archivés sont additionnés : leur nombre est un maximum.');
  if (view.lifecycle) out.push('Le total compte chaque personne une seule fois par état, même si elle y est passée plusieurs fois.');
  for (const { id, events } of answer.unread) {
    const series = draft.series.find((one) => one.id === id);
    out.push(`${count(events, 'événement laissé', 'événements laissés')} de côté : « ${series?.property} » n’y est pas un nombre.`);
  }
  const visitors = draft.kind === 'trends' && draft.series.some((one) => ['visitors', 'per_visitor'].includes(one.math));
  if (visitors && answer.from !== answer.to) out.push('Sans accord ni compte, une même personne compte une fois par jour.');
  const undrawn = view.main.length - view.drawn.length;
  if (undrawn > 0) out.push(`Le graphique montre les ${DRAWN} plus grandes séries ; ${count(undrawn, 'autre est', 'autres sont')} dans le tableau.`);
  if (view.look.smooth && smooths(view)) out.push(`Courbe lissée : chaque point est la moyenne de ${view.look.smooth} jours.`);
  if (answer.rounded) out.push('Site mesuré sans bandeau : les visites, les visiteurs et les pages vues de tout le site sont exacts ; les autres nombres sont à la dizaine.');
  return out.map(fr);
}

/** Pourquoi une réponse ne montre rien, et ce qu'on peut y faire ; null si elle a quelque chose à montrer. `brief` :
 *  la même raison, sans la manière d'y remédier, quand elle est plus courte. */
export function emptiness(view) {
  const why = silence(view);
  return why && { ...why, text: fr(why.text) };
}

function silence(view) {
  const { answer, draft, lines } = view;
  if (!answer.measured_from) return { text: 'Ce site n’a encore rien envoyé.', actions: ['install'] };
  if (view.paths ? !pathsSilence(view) : view.retention ? !retentionSilence(view) : view.funnel ? !funnelSilence(view) : lines.some((line) => line.total || line.values.some(Boolean))) return null;
  if (view.retention && retentionSilence(view).hushed) return retentionSilence(view);
  // Rien n'est connu, ce qui ne veut pas dire que rien n'a eu lieu.
  const missing = unknowns(view);
  // D'un entonnoir ou d'une rétention, ce sont les entrées qui le disent : sans aucune, un taux est toujours inconnu.
  // Un parcours n'a pas de dates : il ne sait rien d'une période finie avant la mesure, ou dont le détail est effacé.
  const over = answer.measured_from > answer.to || answer.detail_from > answer.to;
  const asked = view.paths ? [over ? null : 0] : view.funnel ? [view.funnel.whole.entered] : view.retention ? [view.retention.whole.sizes] : lines.map((line) => [line.total, ...line.values]);
  if (missing.length && !asked.flat().some(known)) return { text: missing.join(' '), actions: ['days', 'year'] };
  if (view.funnel) return funnelSilence(view);
  if (view.retention) return retentionSilence(view);
  if (view.paths) return pathsSilence(view);
  const people = answer.kind !== 'trends' || draft.series.every((one) => one.math.startsWith('active_'));
  if (people) {
    return { brief: 'Aucune personne reconnue sur cette période.', text: 'Aucune personne reconnue sur cette période. Cette analyse suit les visiteurs qui ont donné leur accord (synalyse(\'consent\', true)) et les utilisateurs connectés (synalyse(\'identify\', identifiant)) ; les autres sont anonymes d’un jour à l’autre.', actions: ['year'] };
  }
  if (answer.unread.length) {
    const series = draft.series.find((one) => one.id === answer.unread[0].id);
    return { text: `« ${series?.property} » n’a jamais été un nombre sur cette période.`, actions: ['total'] };
  }
  if (draft.groups.some((group) => group.filters.length) || draft.series.some((one) => one.filters.length)) return { text: 'Aucun résultat avec ces conditions.', actions: ['unfilter', 'year'] };
  if (answer.rounded && !lines.every((line) => line.exact)) {
    return { text: `Moins de cinq visiteurs ${PER_STEP[answer.interval]} : sans bandeau, ces nombres ne se donnent pas.`, actions: answer.interval === 'month' ? ['year'] : ['month', 'year'] };
  }
  return { text: 'Aucun résultat sur cette période.', actions: ['year'] };
}
