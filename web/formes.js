// Ce qu'une tendance montre d'autre qu'une valeur par pas (docs/analyses.md) : l'activité à chaque heure de la semaine,
// l'étendue de ses valeurs, et leur répartition en tranches. Leurs dessins, leurs tableaux, leur fichier et leurs phrases ;
// answer.js s'en sert, comme d'entonnoir.js pour les entonnoirs.

import { STEP_NAMES, further, periodText, seriesName } from './answer.js';
import { axisNumber, boxRange, timeChart } from './chart.js';
import { count, csv, fr, h, nf, share, undrawn } from './ui.js';

export const FORMS = [['hours', 'Heures de la semaine'], ['box', 'Étendue des valeurs'], ['histogram', 'Répartition des valeurs']];
/** Vrai si une définition de tendance montre autre chose qu'une valeur par pas. */
export const formed = ({ kind, shape }) => kind === 'trends' && FORMS.some(([key]) => key === shape);
/** Vrai si elle étale des valeurs : « Visites » y veut dire « nombre de fois par visite ». */
export const spreads = (draft) => formed(draft) && draft.shape !== 'hours';

const DAYS = ['lundi', 'mardi', 'mercredi', 'jeudi', 'vendredi', 'samedi', 'dimanche'];
export const SHORT_DAYS = ['lun.', 'mar.', 'mer.', 'jeu.', 'ven.', 'sam.', 'dim.'];
const ROWS = 60;
/** Sous cette largeur, les heures se lisent de haut en bas : vingt-quatre colonnes n'y tiendraient pas. */
const NARROW = 640;
/** Dans la grille des heures : le nom d'une ligne, son total, et ce qui sépare deux cases (app.css). */
const [HEAD, SUM, APART] = [40, 58, 2];
/** Le moins qu'elle occupe (app.css) : sept jours où tient un nombre écrit au plus court. Plus étroit, son cadre défile. */
const LEAST = 322;
const known = (value) => value !== null && value !== undefined;
const capital = (text) => `${text[0].toUpperCase()}${text.slice(1)}`;
const hourText = (hour) => `${hour} h`;

/** Une borne est un nombre rond : elle s'écrit en entier, si petite soit-elle. */
const exact = new Intl.NumberFormat('fr-FR', { maximumFractionDigits: 12 });
/** Décimales pour distinguer deux nombres séparés de `gap`. */
const decimals = (gap, more) => (gap > 0 && Number.isFinite(gap) ? Math.max(0, Math.min(12, Math.ceil(-Math.log10(gap)) + more)) : 0);

/** Une tranche, en toutes lettres : de sa première borne comprise à la seconde exclue. `whole` : que des nombres entiers,
 *  la tranche de 5 à 10 se lit alors « de 5 à 9 ». */
export function rangeText({ from, to }, { say = exact.format, whole = false } = {}) {
  if (!known(from) && !known(to)) return 'Tous les nombres';
  if (!known(from)) return `Moins de ${say(to)}`;
  if (!known(to)) return `${say(from)} ou plus`;
  if (!whole) return `De ${say(from)} à moins de ${say(to)}`;
  return to - from === 1 ? say(from) : `De ${say(from)} à ${say(to - 1)}`;
}

/** Bornes d'une tranche d'après son nom, `10|20` ; null si ce n'en est pas un (src/analysis/bins.rs). */
export function rangeOf(name) {
  const [from, to, more] = name.split('|').map((text) => (text === '' ? null : Number(text)));
  return more === undefined && to !== undefined && ![from, to].some(Number.isNaN) ? { from, to } : null;
}
/** Le nom sous lequel le serveur retrouve une tranche. */
export const rangeName = ({ from, to }) => `${from ?? ''}|${to ?? ''}`;

/** Ce que compte chaque nombre étalé, ou chaque case. */
const UNITS = { visitors: ['visiteur', 'visiteurs'], sessions: ['visite', 'visites'], per_visitor: ['personne', 'personnes'] };
const seesPages = ({ what, events = [] }) => what === 'page' || (what === 'event' && events.length > 0 && events.every((event) => event === '$pageview'));
const unitOf = ({ draft: { series: [one], shape } }) => (one.group && one.math === 'per_visitor' ? ['groupe', 'groupes'] : one.property && shape !== 'hours' ? ['valeur', 'valeurs'] : UNITS[one.math] ?? (seesPages(one) ? ['page vue', 'pages vues'] : ['événement', 'événements']));

/** Comment s'écrivent des nombres dont deux voisins sont séparés de `gap`. `bounds` : des bornes qui se suivent, dont deux ne
 *  doivent pas se lire pareil, quoi qu'on ait choisi. */
function writer(formatOf, gap, more, bounds = []) {
  const told = bounds.map(formatOf(decimals(gap, more)));
  const format = formatOf(decimals(gap, more), told.some((text, i) => i && text === told[i - 1]));
  return (value) => (known(value) ? format(value) : '—');
}

/** Ce qu'il faut pour montrer cette réponse. `formatOf` : comment s'écrit une de ses valeurs, avec tant de décimales, au plus
 *  juste si on le lui demande. */
export function formOf(answer, draft, goals, lines, formatOf) {
  const { week, boxes, histogram } = answer;
  const name = seriesName(draft.series[0], goals, spreads(draft) ? 'spread' : 'trends');
  if (week) return { week: weekOf(week, draft), name, say: writer(formatOf, 1, 0) };
  if (histogram) {
    const bounds = [...new Set(histogram.bins.flatMap(({ from, to }) => [from, to]).filter(known))];
    const say = writer(formatOf, Math.min(...bounds.slice(1).map((to, i) => to - bounds[i])), 1, bounds);
    // La dernière seconde d'une tranche s'arrondirait à la première de la suivante.
    const whole = histogram.whole && (draft.look.format !== 'seconds' || bounds.at(-1) <= 60);
    const bins = histogram.bins.map((bin) => ({ ...bin, text: rangeText(bin, { say, whole }) }));
    return { histogram: { ...histogram, bins }, name, say };
  }
  // Chaque ligne a l'ordre de grandeur de ses valeurs : des centimes ne s'écrivent pas comme des milliers.
  const own = ({ steps, whole }) => {
    const all = [...steps, whole].filter(Boolean).flatMap((one) => [one.low, one.high]);
    const [low, high] = [all.reduce((a, b) => Math.min(a, b), Infinity), all.reduce((a, b) => Math.max(a, b), -Infinity)];
    return writer(formatOf, high - low || Math.abs(high), 2);
  };
  const rows = boxes.lines.map((line, i) => ({ ...line, name: lines[i].name, color: lines[i].color, say: own(line) }));
  return { boxes: { ...boxes, rows, sharp: rows.some(({ steps, whole }) => [...steps, whole].some((one) => known(one?.least))) }, name, say: rows[0]?.say ?? writer(formatOf, 1, 2) };
}

/** Les cases à montrer : leur somme sur la période, ou ce que vaut en moyenne chacune de ces heures. */
function weekOf(week, draft) {
  const average = draft.look.figure === 'average' && week.adds;
  const per = (value, times) => (!known(value) ? null : average ? value / times : value);
  const days = week.lived.map((row) => Math.max(...row));
  const cells = week.cells.map((row, day) => row.map((value, hour) => per(value, week.lived[day][hour])));
  let top = null;
  week.cells.forEach((row, day) => row.forEach((value, hour) => { if (value && (!top || cells[day][hour] > cells[top.day][top.hour])) top = { day, hour }; }));
  return { ...week, average, cells, top, days: week.days.map((value, day) => per(value, days[day])),
    hours: week.hours.map((value, hour) => per(value, week.lived.reduce((sum, row) => sum + row[hour], 0))), max: top ? cells[top.day][top.hour] : 0 };
}

const few = new Intl.NumberFormat('fr-FR', { maximumFractionDigits: 1 });
export const hourNumber = (value) => (value >= 1000 ? nf.format(Math.round(value)) : few.format(value));
const compact = [0, 1].map((digits) => new Intl.NumberFormat('fr-FR', { notation: 'compact', maximumFractionDigits: digits }));
/** Le même, au plus court. */
const briefly = (value) => (value < 100 ? hourNumber(value) : compact[/^\d[^\d]*$/.test(compact[0].format(value)) && value >= 1000 ? 1 : 0].format(value));
/** Largeur d'un nombre dans une case, à peu près : un chiffre y fait sept points. */
const roomOf = (text) => [...text].reduce((sum, sign) => sum + (/[\d]/.test(sign) ? 6.9 : /[a-zA-Z]/.test(sign) ? 9 : 3.4), 3);
const widest = (values) => Math.max(0, ...values.filter(known).map((value) => roomOf(hourNumber(value))));

/** Comment ranger la semaine dans cette largeur pour que tous ses nombres se lisent : un jour par ligne, sinon une heure par
 *  ligne ; et s'ils s'écrivent au plus court. */
export function weekLayout({ cells, hours, days }, width) {
  const room = (columns) => (Math.max(width, LEAST) - HEAD - SUM - APART * (columns + 3)) / columns;
  if (width >= NARROW && widest([...cells.flat(), ...hours]) <= room(24)) return { across: true, brief: false };
  return { across: false, brief: widest([...cells.flat(), ...days]) > room(7) };
}

/** Plus l'heure est active, plus sa case est foncée ; à moitié au plus, le texte y reste lisible. */
export const shade = (value, max) => (max ? 50 * Math.sqrt(value / max) : 0);

/** Une case, à sa place dans la semaine. `write` : comment s'y écrit son nombre. */
function hourCell(view, day, hour, write) {
  const { form: { week }, answer } = view;
  const value = week.cells[day][hour];
  if (!known(value)) return h('td', { class: 'cell pending' }, h('span', { class: 'sr-only', text: 'Hors de la période' }));
  const cell = h('td', { class: 'cell', 'data-at': `${day + 1}T${String(hour).padStart(2, '0')}`,
    title: fr(`${capital(DAYS[day])}, de ${hour} h à ${hour + 1} h : ${hourNumber(value)}${week.average ? ' en moyenne' : ` ${unitOf(view)[value >= 2 ? 1 : 0]}`}${answer.from === answer.to ? '' : `. Cette heure est revenue ${nf.format(week.lived[day][hour])} fois dans la période`}`) },
  h('span', { class: value ? null : 'nil', text: write(value) }));
  cell.style.setProperty('--fond', `${shade(value, week.max).toFixed(1)}%`);
  return cell;
}

/** Les vingt-quatre heures de chaque jour. `across` : une ligne par jour, sinon une par heure ; `brief` : des nombres au plus
 *  court ; `tight` : les seules couleurs, pour la place d'une tuile. */
function weekTable(view, { across, brief = false, tight = 0 }) {
  const { week } = view.form;
  const total = week.average ? 'Moyenne' : 'Total';
  const write = brief ? briefly : hourNumber;
  // Au bout d'une ligne, la place ne dépend pas des cases ; sous une colonne, c'est la même.
  const sum = (value) => h('td', { class: 'num', text: !known(value) ? '—' : roomOf(hourNumber(value)) > SUM ? briefly(value) : hourNumber(value) });
  const under = (value) => h('td', { class: 'num', text: known(value) ? write(value) : '—' });
  const named = h('th', { scope: 'row' }, h('span', { 'aria-hidden': 'true', text: week.average ? 'Moy.' : total }), h('span', { class: 'sr-only', text: total }));
  const day = (index) => h('th', { scope: across ? 'row' : 'col' }, h('span', { 'aria-hidden': 'true', text: SHORT_DAYS[index] }), h('span', { class: 'sr-only', text: DAYS[index] }));
  // Collées, les vingt-quatre heures ne s'écriraient pas toutes.
  const hour = (index) => h('th', { scope: across ? 'col' : 'row', class: 'step' }, h('span', { 'aria-hidden': 'true', text: across ? (tight && index % 6 ? '' : String(index)) : hourText(index) }), h('span', { class: 'sr-only', text: hourText(index) }));
  const list = (length, of) => Array.from({ length }, (_, index) => of(index));
  const [head, rows] = across
    ? [[...list(24, hour), ...(tight ? [] : [h('th', { scope: 'col', class: 'num', text: total })])],
      [...list(7, (d) => h('tr', {}, day(d), list(24, (n) => hourCell(view, d, n, write)), tight ? null : sum(week.days[d]))),
        tight ? null : h('tr', { class: 'sums' }, named, week.hours.map(under), h('td', { class: 'num', text: week.average ? '' : sum(week.total).textContent }))]]
    : [[...list(7, day), h('th', { scope: 'col', class: 'num', text: total })],
      [...list(24, (n) => h('tr', {}, hour(n), list(7, (d) => hourCell(view, d, n, write)), sum(week.hours[n]))),
        h('tr', { class: 'sums' }, named, week.days.map(under), h('td', { class: 'num', text: week.average ? '' : sum(week.total).textContent }))]];
  const table = h('table', {}, h('caption', { class: 'sr-only', text: `${view.form.name}, selon l’heure et le jour` }), h('thead', {}, h('tr', {}, h('td'), head)), h('tbody', {}, rows));
  if (tight) table.style.setProperty('--haut', `${tight}px`);
  return table;
}

/** `height` : la place d'une tuile, où seules les couleurs tiennent. */
function weekChart(view, { height = null } = {}) {
  const box = h('div', { class: height ? 'week tight' : 'week', tabindex: height ? null : '0', role: 'group', 'aria-label': 'Activité par heure et par jour' });
  let shown = '';
  new ResizeObserver(([entry]) => {
    if (!entry.contentRect.width) return;
    const layout = height ? { across: true, tight: Math.max(12, Math.min(34, Math.floor((height - 24) / 7) - 2)) } : weekLayout(view.form.week, entry.contentRect.width);
    if (JSON.stringify(layout) === shown) return;
    shown = JSON.stringify(layout);
    box.replaceChildren(weekTable(view, layout));
  }).observe(box);
  return box;
}

/** Une ligne dont un lien de partage tait la période entière, mais pas toutes les dates. */
const silent = ({ steps, whole }) => !whole && steps.some(Boolean);
/** Une ligne qui n'a rien à montrer. */
const bare = ({ steps, whole }) => !whole && !steps.some(Boolean);
/** « la moitié entre 20 et 80, de 5 à 145 » */
const boxText = (one, say) => (one ? `la moitié entre ${say(one.low)} et ${say(one.high)}${known(one.least) ? `, de ${say(one.least)} à ${say(one.most)}` : ''}` : '');

function boxChart(view, more) {
  const { form: { boxes, say }, steps, drawn } = view;
  const rows = boxes.rows.filter((_, i) => drawn.includes(view.lines[i]));
  return timeChart({ ...more, steps, kind: 'box', format: say, say: (value, { line }) => line.say(value), whole: false,
    series: rows.map((row) => ({ line: view.lines[boxes.rows.indexOf(row)], name: view.split ? row.name : 'médiane', color: row.color ?? 1,
      values: row.steps.map((one) => one?.middle ?? null), boxes: row.steps, detail: (i) => (row.steps[i] ? `${boxText(row.steps[i], row.say)} (${nf.format(row.steps[i].count)})` : '') })) });
}

function histogramChart(view, more) {
  const { form: { histogram: { bins, whole, count: all }, say: write } } = view;
  // De grands nombres s'abrègent sur l'axe, tant que deux bornes ne s'y confondent pas ; le tableau les donne en entier.
  const bounds = [...new Set(bins.flatMap(({ from, to }) => [from, to]).filter(known))];
  const large = bounds.some((one) => Math.abs(one) >= 10_000) && new Set(bounds.map(more.axis)).size === bounds.length;
  const say = large ? more.axis : write;
  // Des nombres entiers se nomment sous le milieu de leur tranche, tant que c'est court ; une borne, sous son bord.
  const both = (bin) => (bin.to - bin.from === 1 ? say(bin.from) : `${say(bin.from)}–${say(bin.to - 1)}`);
  const full = bins.filter((bin) => known(bin.from) && known(bin.to));
  const named = whole && full.every((bin) => both(bin).length <= 9);
  const steps = bins.map((bin) => ({ short: !known(bin.from) ? `< ${say(bin.to)}` : !known(bin.to) ? `≥ ${say(bin.from)}` : named ? both(bin) : say(bin.from), long: bin.text, incomplete: false,
    edge: !named && full.includes(bin), open: !known(bin.to) }));
  return timeChart({ ...more, axis: axisNumber, steps, kind: 'bars', tight: true, written: Boolean(view.look.values), whole: true,
    series: [{ line: null, name: unitOf(view)[1], color: 1, values: bins.map((bin) => bin.count), detail: (i) => share(bins[i].count / all) }] });
}

/** Dessin de la réponse. `more` : voir `timeChart`. */
export function formChart(view, more) {
  if (view.form.week) return weekChart(view, more);
  return view.form.boxes ? boxChart(view, more) : histogramChart(view, more);
}

/** Vrai si une moustache sort du dessin : elle écraserait les boîtes. */
const offcut = ({ form: { boxes }, drawn, lines }) => Boolean(boxes) && boxRange(boxes.rows.filter((_, i) => drawn.includes(lines[i])).flatMap((row) => row.steps)).cut;

/** Ce que la réponse a de plus parlant, en une phrase. */
function headline(view) {
  const { form: { week, boxes, histogram, say } } = view;
  if (week) {
    if (!week.top) return '';
    const { day, hour } = week.top;
    return `Le plus actif : le ${DAYS[day]} de ${hour} h à ${hour + 1} h, avec ${hourNumber(week.cells[day][hour])} ${unitOf(view)[week.cells[day][hour] >= 2 ? 1 : 0]}${week.average ? ' en moyenne' : ''}.`;
  }
  if (histogram) {
    const all = count(histogram.count, ...unitOf(view));
    const top = histogram.bins.reduce((best, bin) => (!best || bin.count > best.count ? bin : best), null);
    const said = top?.text.replace(/^(De|Moins|Tous)/, (word) => word.toLowerCase());
    return top && histogram.bins.length > 1 ? `${all}. Le plus souvent : ${said} (${share(top.count / histogram.count)}).` : `${all}.`;
  }
  const [{ whole }] = boxes.rows;
  return view.split || !whole ? '' : `Médiane : ${say(whole.middle)}. ${capital(boxText(whole, say))}, sur ${count(whole.count, ...unitOf(view))}.`;
}
export function formHeadline(view) {
  const text = headline(view);
  return text ? h('p', { class: 'funnel-summary', text: fr(text) }) : null;
}

const swatch = (color) => (known(color) ? h('i', { class: `swatch c${color}` }) : null);
/** Un lien de partage tait les extrêmes, et la moyenne qui les redonnerait : leurs colonnes seraient vides. */
const EXTENT = [['count', 'Nombre'], ['least', 'Plus petite'], ['low', '1er quart'], ['middle', 'Médiane'], ['high', '3e quart'], ['most', 'Plus grande'], ['average', 'Moyenne']];
const columnsOf = ({ sharp }) => EXTENT.filter(([key]) => sharp || !['least', 'most', 'average'].includes(key));
const extentText = (one, key, say) => (!one ? '—' : key === 'count' ? nf.format(one.count) : say(one[key]));

const tableOf = (caption, head, body, more = null) => h('div', { class: 'table-scroll', tabindex: '0', role: 'group', 'aria-label': caption },
  h('table', { class: 'figures-table' }, h('caption', { class: 'sr-only', text: caption }), h('thead', {}, h('tr', {}, head.map((text) => h('th', { scope: 'col', text })))), body), more);

/** Le tableau sous le dessin ; celui des heures est déjà le dessin. */
export function formTable(view) {
  const { boxes, histogram } = view.form;
  if (boxes) {
    const columns = columnsOf(boxes);
    return tableOf('Étendue des valeurs sur toute la période', [view.split ? 'Valeur' : 'Série', ...columns.map(([, name]) => name)], h('tbody', {}, boxes.rows.map((row) => h('tr', {},
      h('th', { scope: 'row' }, h('span', {}, view.split ? swatch(row.color) : null, row.name)), columns.map(([key]) => h('td', { text: extentText(row.whole, key, row.say) }))))));
  }
  if (!histogram) return null;
  let below = 0;
  return tableOf('Nombre dans chaque tranche', ['Tranche', capital(unitOf(view)[1]), 'Part', 'Jusque-là'], h('tbody', {}, histogram.bins.map((bin) => {
    below += bin.count;
    return h('tr', { 'data-at': rangeName(bin) }, h('th', { scope: 'row', text: bin.text }), [nf.format(bin.count), share(bin.count / histogram.count), share(below / histogram.count)].map((text) => h('td', { text })));
  })));
}

/** L'étendue de chaque date, quand il n'y a qu'une série ; réparties, leurs médianes suffisent (answer.js). */
export function boxDetail(view) {
  const { form: { boxes, say }, steps } = view;
  const columns = columnsOf(boxes);
  const [row] = boxes.rows;
  const body = h('tbody');
  const more = h('button', { class: 'link', type: 'button', onclick: () => further(body, fill) });
  const fill = () => {
    const from = body.children.length;
    body.append(...steps.slice(from, from + ROWS).map((step, i) => h('tr', {}, h('th', { scope: 'row', text: `${step.long}${step.incomplete ? ' (en partie)' : ''}` }), columns.map(([key]) => h('td', { text: extentText(row.steps[from + i], key, say) })))));
    const left = steps.length - body.children.length;
    more.hidden = left <= 0;
    more.textContent = `Afficher ${count(Math.min(left, ROWS), 'ligne', 'lignes')} de plus`;
  };
  fill();
  return tableOf('Étendue des valeurs, date par date', ['Date', ...columns.map(([, name]) => name)], body, more);
}

/** Le nombre que montre la case ou la tranche touchée, tel que le lit personnes.js ; null ailleurs. */
export const formPoint = (target) => { const at = target.closest('[data-at]')?.dataset.at; return at ? { at } : null; };

/** Les choix de la fenêtre des personnes : un jour et une heure, les plus actifs si rien n'est demandé. */
export function hourChoices({ form: { week: { top } } }, { at }) {
  const pad = (hour) => String(hour).padStart(2, '0');
  const [day, hour] = at?.split('T') ?? [String((top?.day ?? 0) + 1), pad(top?.hour ?? 0)];
  return [['day', 'Jour', DAYS.map((name, i) => [String(i + 1), capital(name)]), day], ['hour', 'Heure', Array.from({ length: 24 }, (_, i) => [pad(i), `De ${i} h à ${i + 1} h`]), hour]];
}

/** Pour un tableur. Les nombres d'un jour y sont ceux de l'écran. */
export function formCsv(view) {
  const { week, boxes, histogram } = view.form;
  if (week) {
    const total = week.average ? 'Moyenne' : 'Total';
    return csv([['Jour', ...Array.from({ length: 24 }, (_, hour) => hourText(hour)), total], ...week.cells.map((row, day) => [capital(DAYS[day]), ...row, week.days[day]]), [total, ...week.hours, week.average ? null : week.total]]);
  }
  if (histogram) return csv([['De (compris)', 'À (exclu)', capital(unitOf(view)[1])], ...histogram.bins.map(({ from, to, count: n }) => [from, to, n])]);
  const columns = columnsOf(boxes);
  const line = (one) => columns.map(([key]) => one?.[key] ?? null);
  const named = (row) => (view.split ? [row.name] : []);
  return csv([['Date', ...(view.split ? ['Valeur'] : []), ...columns.map(([, name]) => name)],
    ...boxes.rows.flatMap((row) => [...view.answer.axis.map((start, i) => [start.replace('T', ' '), ...named(row), ...line(row.steps[i])]), ['Toute la période', ...named(row), ...line(row.whole)]])]);
}

/** La réponse, dite à voix haute. */
export function formSentence(view) {
  const { form: { boxes }, split } = view;
  if (!boxes || !split) return headline(view);
  return `Médiane. ${boxes.rows.filter((row) => row.whole).slice(0, 3).map((row) => `${row.name} : ${row.say(row.whole.middle)}`).join(' ; ')}.`;
}

/** Ce que montre le dessin, et sur quelle période. */
export function formRules({ form: { week, boxes, name }, answer }) {
  const dated = periodText(answer.from, answer.to);
  if (week) return `${name}, ${dated}, à l’heure du site${week.average ? ' : moyenne de chaque heure' : ''}. Une visite compte à l’heure où elle commence.`;
  if (!boxes) return `${name}, ${dated}.`;
  return `${name}, ${dated}, par ${STEP_NAMES[answer.interval][0]}. La boîte réunit la moitié des valeurs, son trait est la médiane${boxes.sharp ? ', et ses moustaches vont de la plus petite à la plus grande' : ''}.`;
}

/** Ce qu'il faut savoir pour ne pas se tromper en lisant ces nombres. */
export function formNotes(view, table = true) {
  const { form: { week, boxes, histogram }, answer, draft, lines, drawn } = view;
  const [one] = draft.series;
  const out = [];
  if (week) {
    const times = new Set(week.lived.flat().filter(Boolean));
    if (times.size > 1 && !week.average) out.push('Certains jours de la semaine reviennent plus souvent que d’autres dans la période : leurs nombres en sont plus grands.');
    if (!week.adds) out.push(`Un ${one.group ? 'groupe' : 'visiteur'} venu à plusieurs heures compte à chacune, et une seule fois dans les totaux.`);
  }
  for (const { events } of answer.unread) out.push(`${count(events, 'événement laissé', 'événements laissés')} de côté : « ${one.property} » n’y est pas un nombre.`);
  const unknown = (boxes ?? histogram)?.unknown_visitors;
  if (unknown) out.push(`${count(unknown, 'visiteur anonyme n’est', 'visiteurs anonymes ne sont')} pas dans ces nombres : seules les personnes reconnues se suivent d’un jour à l’autre.`);
  if (boxes?.hushed) {
    out.push(`${view.split ? 'Ce qui réunit moins de cinq valeurs n’est pas montré' : 'Les dates de moins de cinq valeurs ne sont pas montrées'}${boxes.rows.some(silent) ? `, ni la période entière quand elle ${view.split ? 'le' : 'les'} laisserait deviner` : ''}.`);
  }
  if (boxes && offcut(view)) out.push('Les valeurs les plus éloignées sortent du dessin, pour que les boîtes restent lisibles.');
  if (boxes && lines.length > drawn.length) out.push(`Le graphique montre ${count(drawn.length, 'valeur', 'valeurs')} ; ${undrawn(lines.length - drawn.length, table)}.`);
  if (histogram && histogram.bins.some((bin) => !known(bin.from) || !known(bin.to))) out.push('Les nombres les plus rares, tout en bas ou tout en haut, sont réunis dans une seule tranche.');
  return out;
}

/** Vrai si la réponse n'a rien à montrer. */
export const formEmpty = ({ form: { week, boxes, histogram } }) => (week ? !week.total : histogram ? !histogram.count : boxes.rows.every(bare));
/** Ce qui se tait par un lien : des valeurs, mais trop peu pour les étaler. */
export const formHushed = ({ form: { boxes, histogram } }) => (histogram ? Boolean(histogram.count) && !histogram.bins.length : Boolean(boxes?.hushed) && boxes.rows.every(bare));
