// Un parcours tel qu'il se lit : son diagramme, son tableau, son fichier et ses phrases. answer.js s'en sert pour les
// réponses de ce type, comme d'entonnoir.js pour les entonnoirs.

import { further } from './answer.js';
import { giveBack } from './chart.js';
import { dialog } from './dialogue.js';
import { ACROSS, stepName } from './entonnoir.js';
import { eventLabel } from './labels.js';
import { ROUNDED_FEW, count, csv, duration, fr, h, nf, share, svg } from './ui.js';

const ROWS = 60;
/** Passages listés sous le diagramme, avant qu'on en demande plus. */
const FIRST = 12;
/** Voisines d'une étape montrées dans sa fenêtre. */
const NEAR = 6;
/** Largeur sous laquelle un diagramme ne se lit plus : ses étapes se listent, l'une sous l'autre. */
const NARROW = 560;
/** Largeur d'une étape, au moins. */
export const PITCH = 150;
const BAR = 10;
const GAP = 18;
const TOP = 32;
/** Hauteur d'un texte de deux lignes, et d'un bouton d'une seule. */
const LINE = 36;
const ONE = 24;
const OTHERS = { pages: 'Autres pages', events: 'Autres événements', all: 'Autres pages et événements' };
const FOLLOWED = { pages: 'Pages vues l’une après l’autre', events: 'Événements faits l’un après l’autre', all: 'Pages vues et événements faits l’un après l’autre' };
/** « les 6 pages les plus suivies ». */
const MOST = { pages: 'pages les plus suivies', events: 'événements les plus suivis', all: 'pages et événements les plus suivis' };
const known = (value) => value !== null && value !== undefined;
const sum = (list) => list.reduce((all, one) => all + one.count, 0);

/** Ce que vise un bout d'un parcours, ou ce qu'il passe sous silence. */
export const stageName = (one) => (one.what === 'page' ? one.page || 'Page à choisir' : one.what === 'event' ? (one.event ? eventLabel(one.event) : 'Événement à choisir') : '');

/** L'étape d'un entonnoir, par son rang. Sans ordre, ce rang est celui où on la franchit : ce n'est aucune en particulier. */
export const stepOf = ({ of, series }, rank, goals = []) => (!series[rank] ? 'Étape' : of.order === 'any' ? `${rank ? `${rank + 1}e` : '1re'} étape franchie` : stepName(series[rank], goals));

/** Ce que l'on suit : d'où l'on part, où l'on va, et dans quel sens les étapes se comptent. */
export function endsOf({ from, to, funnel }, goals = []) {
  if (!funnel) return { start: stageName(from), end: stageName(to), backward: !from.what && Boolean(to.what), closed: Boolean(from.what && to.what) };
  const { series, step, side } = funnel;
  const at = series.findIndex((one) => one.id === step);
  const name = (rank) => stepOf(funnel, rank, goals);
  const [here, before] = [name(at), at ? name(at - 1) : ''];
  return { start: side === 'before' ? '' : side === 'between' ? before : here, end: side === 'before' || side === 'between' ? here : '', backward: side === 'before', closed: side === 'between' };
}

/** Ce qu'il faut pour montrer un parcours : chaque étape connaît les passages qui y mènent et ceux qui en partent. */
export function pathsOf(answer, draft, goals = []) {
  const { visits, followed, levels, links } = answer.paths;
  const ends = endsOf(draft, goals);
  const nameOf = ({ on, value }) => {
    if (on === 'step') return stepName(draft.funnel?.series.find((one) => one.id === value) ?? {}, goals);
    return { page: value, event: eventLabel(value), others: OTHERS[draft.through], more: 'Étapes entre les deux' }[on];
  };
  const [least, most] = [draft.look.least, draft.look.most].map(Number);
  const drawn = (link) => (!least || link.count >= least) && (!most || link.count <= most);
  const all = links.map((link) => ({ ...link, drawn: drawn(link) })).sort((a, b) => a.level - b.level || b.count - a.count);
  const nodes = levels.map((list, level) => list.map((one, rank) => {
    const before = all.filter((link) => link.level === level - 1 && link.to === rank);
    const next = all.filter((link) => link.level === level && link.from === rank);
    return { ...one, level, rank, name: nameOf(one), before, next, drawn: !all.length || [...before, ...next].some((link) => link.drawn) };
  }));
  return { ...ends, visits, followed, nodes, links: all, hidden: all.filter((link) => !link.drawn).length, unit: ACROSS[draft.funnel?.across] ?? ACROSS.visit };
}

/** Le nom d'une étape du parcours, au-dessus de sa colonne. */
export function levelName({ paths: { nodes, start, end, backward } }, level) {
  const last = nodes.length - 1;
  if (backward) return level === last ? 'Arrivée' : `${count(last - level, 'étape', 'étapes')} avant`;
  if (end && level === last) return 'Arrivée';
  return level === 0 && start ? 'Départ' : `Étape ${level + 1}`;
}

/** Les deux bouts d'un passage. */
const endsOfLink = ({ nodes }, { level, from, to }) => [known(from) ? nodes[level][from] : null, known(to) ? nodes[level + 1][to] : null];
const linkNames = (paths, link) => { const [from, to] = endsOfLink(paths, link); return [from?.name ?? 'Début de la visite', to?.name ?? 'Fin de la visite']; };
/** Ceux qui font un passage, parmi tous ceux de l'étape d'où il part, ou de celle où la visite commence. */
const amongOf = (paths, link) => { const [from, to] = endsOfLink(paths, link); return (from ?? to).count; };
const partOf = (paths, link, rounded) => { const among = amongOf(paths, link); return among ? share(Math.min(1, link.count / among), rounded) : '—'; };

/** Le nombre que lit personnes.js, pour une étape ou un passage ; null si personne ne peut s'y retrouver : ce qui est réuni
 *  n'a pas de nom. */
const named = (node) => ['page', 'event'].includes(node.on);
const pointed = (node) => named(node) || node.on === 'step';
const stageOf = (node) => ({ [node.on]: node.value });
const distance = ({ nodes, backward }, level) => (backward ? nodes.length - 1 - level : level);
export const nodePoint = (paths, node) => (pointed(node) ? { step: distance(paths, node.level), stage: stageOf(node) } : null);
export function linkPoint(paths, link) {
  const [from, to] = endsOfLink(paths, link);
  const point = nodePoint(paths, from ?? to);
  if (!point || (to && !pointed(to))) return null;
  return { ...point, ...(from && to ? { next: stageOf(to) } : { missed: true }) };
}

// ——— Phrases ———

const verb = (n, one, many) => (n >= 2 ? many : one);

/** Vrai si des conditions, de l'analyse ou de son tableau, choisissent les visites. */
const narrowed = (draft) => Boolean(draft.narrowed) || draft.groups.some((group) => group.filters.length);

/** « 320 visites partent de « /tarifs », soit 12 % de celles de la période. » : [le nombre, la suite]. */
function said({ answer, draft, paths }) {
  const { followed: n, visits, start, end, unit, backward, closed } = paths;
  const what = verb(n, ...unit);
  const { side } = draft.funnel ?? {};
  const doing = side === 'stopped' ? `${verb(n, 's’arrête', 's’arrêtent')} à « ${start} »`
    : side === 'between' ? `${verb(n, 'va', 'vont')} de « ${start} » à « ${end} »`
      : side ? `${verb(n, 'franchit', 'franchissent')} « ${end || start} »`
        : closed ? `${verb(n, 'va', 'vont')} de « ${start} » à « ${end} »`
          : backward ? `${verb(n, 'arrive', 'arrivent')} à « ${end} »`
            : start ? `${verb(n, 'passe', 'passent')} par « ${start} »` : { pages: `${verb(n, 'voit', 'voient')} au moins une page`, events: `${verb(n, 'fait', 'font')} au moins un événement`, all: `${verb(n, 'voit', 'voient')} une page ou ${verb(n, 'fait', 'font')} un événement` }[draft.through];
  // À la dizaine, une part de peu de visites tromperait, et celle de toutes n'est que l'effet de l'arrondi.
  const telling = answer.rounded ? (start || end) && visits >= ROUNDED_FEW : start || end || n < visits;
  const part = visits && telling ? `, ${share(Math.min(1, n / visits), answer.rounded)} de celles ${narrowed(draft) ? 'qui remplissent les conditions' : 'de la période'}` : '';
  return [`${answer.rounded ? '≈ ' : ''}${nf.format(n)}`, ` ${what} ${doing}${part}.`];
}
export const pathsHeadline = (view) => { const [n, rest] = said(view); return h('p', { class: 'funnel-summary' }, h('strong', { text: n }), fr(rest)); };
export const pathsSaid = (view) => said(view).join('');

/** Ce que ce parcours enchaîne, en une phrase sans point. */
export function pathsRules({ draft, paths: { start, end, unit } }) {
  const { side } = draft.funnel ?? {};
  const bounds = start && end ? `, de « ${start} » à « ${end} »` : end ? `, jusqu’à « ${end} »` : start ? `, à partir de « ${start} »${side === 'stopped' ? ', sans franchir l’étape suivante de l’entonnoir' : ''}` : '';
  const person = unit === ACROSS.visitor;
  return `${FOLLOWED[draft.through]}${bounds}, ${side === 'between' && person ? 'd’une visite à l’autre' : 'dans une même visite'}${person ? ' de chaque personne reconnue' : ''}`;
}

export function pathsSentence(view) {
  const { paths } = view;
  const first = paths.links.find((link) => link.drawn && known(link.from) && known(link.to));
  return `${pathsSaid(view)}${first ? ` Passage le plus suivi au début : ${linkNames(paths, first).join(' → ')}, ${count(first.count, ...paths.unit)}.` : ''}`;
}

export function pathsNotes({ paths, answer, draft }) {
  const out = [];
  if (draft.skip.length) out.push(`Passé sous silence : ${draft.skip.map(stageName).join(', ')}. Ce qui vient avant et ce qui vient après se suivent alors.`);
  if (draft.skips) out.push('Des pages ou des événements sont passés sous silence.');
  if (paths.hidden) out.push(`${count(paths.hidden, 'passage n’est pas montré', 'passages ne sont pas montrés')} : ${[draft.look.least ? `moins de ${count(Number(draft.look.least), ...paths.unit)}` : '', draft.look.most ? `plus de ${count(Number(draft.look.most), ...paths.unit)}` : ''].filter(Boolean).join(', ou ')}.`);
  if (paths.nodes.some((list) => list.some((one) => one.on === 'others'))) out.push(`« ${OTHERS[draft.through]} » réunit ce qui n’est pas parmi les ${nf.format(draft.nodes)} ${MOST[draft.through]} de chaque étape.`);
  if (paths.nodes.some((list) => list.some((one) => one.on === 'more'))) out.push(`« Étapes entre les deux » réunit le milieu des parcours de plus de ${count(Number(draft.depth), 'étape', 'étapes')}.`);
  if (draft.through !== 'events') out.push('Recharger une page ne compte pas pour une étape.');
  if (answer.rounded) out.push(`Les nombres sont à la dizaine. Ce qui est trop peu suivi rejoint « ${OTHERS[draft.through]} ».`);
  return out;
}

/** Pourquoi un parcours ne montre rien ; null s'il a quelque chose à montrer. */
export function pathsSilence({ paths, answer, draft }) {
  const { followed, visits, start, end, closed, unit } = paths;
  const nothing = !paths.nodes.some((list) => list.some((one) => one.drawn));
  const [least, most] = [draft.look.least, draft.look.most].map(Number);
  const hushed = { text: `Moins de cinq ${unit[1]} : un parcours aussi peu suivi ne se montre pas.`, actions: ['year'] };
  if (followed && !nothing) return null;
  if (followed && (least || most)) return { text: `Aucun passage ne compte ${least && most ? `de ${nf.format(least)} à ${count(most, ...unit)}` : `${least ? 'au moins' : 'au plus'} ${count(least || most, ...unit)}`}.`, actions: ['every'] };
  if (followed) return hushed;
  const through = draft.funnel?.side === 'stopped' ? `ne s’arrête à « ${start} »` : closed ? `ne va de « ${start} » à « ${end} »` : end ? `n’arrive à « ${end} »` : start ? `ne passe par « ${start} »` : { pages: 'ne voit de page', events: 'ne fait d’événement', all: 'ne voit de page ni ne fait d’événement' }[draft.through];
  const filtered = narrowed(draft);
  if (answer.rounded && visits !== 0) return hushed;
  if (visits === 0) return { text: `Aucune visite sur cette période${filtered ? ', avec ces conditions' : ''}.`, actions: [...(filtered ? ['unfilter'] : []), 'year'] };
  return { text: `Aucune ${unit[0]} ${through} sur cette période${filtered ? ', avec ces conditions' : ''}.`, actions: [...(filtered ? ['unfilter'] : []), 'year'] };
}

// ——— Une étape ———

const row = (name, n, part, extra = '') => {
  const el = h('div', { class: 'row c1' }, h('span', { class: 'name', text: name }), h('span', { class: 'num', text: `${nf.format(n)}${extra}` }));
  el.style.setProperty('--part', `${Math.min(1, part) * 100}%`);
  return h('li', {}, el);
};

/** La fenêtre d'une étape : ce qui y mène, ce qui la suit, et ce qu'on peut en faire. `acts` : [[texte, action]]. */
export function nodeDialog(view, node, acts = []) {
  const { paths, answer } = view;
  const near = (title, links, name) => {
    if (!links.length) return null;
    const more = links.length - NEAR;
    return h('div', { class: 'dialog-part' }, h('h3', { text: title }),
      h('ul', { class: 'rows ranking' }, links.slice(0, NEAR).map((link) => row(name(link), link.count, link.count / (node.count || 1), ` · ${share(Math.min(1, link.count / (node.count || 1)), answer.rounded)}${known(link.average) ? ` · ${duration(link.average)}` : ''}`))),
      more > 0 ? h('p', { class: 'hint', text: `Et ${count(more, 'autre passage', 'autres passages')}.` }) : null);
  };
  const part = paths.followed ? `, ${share(Math.min(1, node.count / paths.followed), answer.rounded)} de tous les parcours` : '';
  const { box, close } = dialog(node.name, [
    h('p', { text: fr(`${levelName(view, node.level)} : ${count(node.count, ...paths.unit)}${part}.`) }),
    near('Juste avant', node.before, (link) => linkNames(paths, link)[0]),
    near('Juste après', node.next, (link) => linkNames(paths, link)[1]),
    acts.length ? h('div', { class: 'dialog-part acts' }, acts.map(([text, run]) => h('button', { class: 'link', type: 'button', text: fr(text), onclick: () => {
      // La fenêtre rend d'abord le clavier ; l'action peut le poser ailleurs ensuite.
      box.addEventListener('close', () => run(), { once: true });
      close();
    } }))) : null,
  ]);
  return box;
}

// ——— Diagramme ———

let numbered = 0;

/** Place de chaque étape et de chaque passage, dans un cadre de `W` par `H` au moins. */
export function flowLayout({ nodes: levels, links }, W, H) {
  const columns = levels.map((list) => list.filter((one) => one.drawn));
  const shown = links.filter((link) => link.drawn);
  // Arrondis chacun de son côté, les passages d'une étape peuvent dépasser son nombre : elle est dessinée assez haute
  // pour les porter tous.
  const size = (one) => Math.max(one.count, sum(one.next.filter((link) => link.drawn)), sum(one.before.filter((link) => link.drawn)));
  const tallest = Math.max(...columns.map((list) => list.length), 1);
  const room = Math.max(H - TOP - GAP * tallest, 60);
  const scale = room / Math.max(...columns.map((list) => list.reduce((all, one) => all + size(one), 0)), 1);
  const pitch = W / Math.max(levels.length, 1);
  const boxes = new Map();
  let bottom = 0;
  columns.forEach((list, level) => {
    let y = TOP;
    for (const one of list) {
      const high = Math.max(3, size(one) * scale);
      boxes.set(one, { node: one, x: level * pitch, y, h: high, out: 0, in: 0 });
      // Même minces, deux étapes qui se suivent gardent chacune la hauteur d'un bouton.
      y += Math.max(high + GAP, ONE + (high - 3) / 2);
    }
    bottom = Math.max(bottom, y);
  });
  const rankOf = (level, rank) => (known(rank) ? columns[level]?.findIndex((one) => one.rank === rank) ?? -1 : Infinity);
  const bands = [];
  for (const link of [...shown].sort((a, b) => a.level - b.level || rankOf(a.level, a.from) - rankOf(b.level, b.from) || rankOf(a.level + 1, a.to) - rankOf(b.level + 1, b.to))) {
    const [from, to] = [known(link.from) ? boxes.get(levels[link.level][link.from]) : null, known(link.to) ? boxes.get(levels[link.level + 1][link.to]) : null];
    const t = Math.max(1, link.count * scale);
    const band = { link, t };
    if (from) { band.x1 = from.x + BAR; band.y1 = from.y + from.out; from.out += t; }
    if (to) { band.x2 = to.x; band.y2 = to.y + to.in; to.in += t; }
    bands.push(band);
  }
  return { width: W, height: Math.ceil(Math.max(bottom, TOP + 60)), pitch, boxes: [...boxes.values()], bands };
}

/** Longueur du trait d'une visite qui finit, ou qui commence. */
const STUB = 24;
/** Les formes du diagramme. `ink(couleur)` : la valeur d'une couleur, pour une image ; à l'écran, la feuille de style les
 *  donne. */
export function flowShapes({ bands, boxes }, ink = null) {
  const id = `sortie-${numbered += 1}`;
  const paint = (attrs) => (ink ? attrs : {});
  const fade = (key, near, far) => svg('linearGradient', { id: `${id}-${key}` },
    ...[near, far].map((opacity, i) => svg('stop', { offset: i, class: 'fade', 'stop-opacity': opacity, ...paint({ 'stop-color': ink?.('--terre') }) })));
  const drawn = bands.map((band) => {
    const { x1, y1, x2, y2, t, link } = band;
    if (known(x1) && known(x2)) {
      const mid = (x1 + x2) / 2;
      const d = `M${x1},${y1}C${mid},${y1} ${mid},${y2} ${x2},${y2}V${y2 + t}C${mid},${y2 + t} ${mid},${y1 + t} ${x1},${y1 + t}Z`;
      return { link, el: svg('path', { class: 'flow', d, ...paint({ fill: ink?.('--serie'), 'fill-opacity': 0.16 }) }) };
    }
    const out = known(x1);
    return { link, el: svg('rect', { class: 'flow cut', x: out ? x1 : x2 - STUB, y: out ? y1 : y2, width: STUB, height: t, fill: `url(#${id}-${out ? 'out' : 'in'})` }) };
  });
  const bars = boxes.map(({ node, x, y, h: high }) => svg('rect', { class: `bar ${node.on}`, x, y, width: BAR, height: high, rx: 2,
    ...paint({ fill: ink?.(['others', 'more'].includes(node.on) ? '--c0' : '--serie') }) }));
  return { defs: svg('defs', {}, fade('out', 0.55, 0), fade('in', 0, 0.55)), drawn, bars };
}

/** Ce que veulent dire les traits qui s'effacent : [côté, sens]. */
export const cutKeys = ({ bands }) => [bands.some((band) => !known(band.x2)) ? ['out', 'Fin de la visite'] : null, bands.some((band) => !known(band.x1)) ? ['in', 'Début de la visite'] : null].filter(Boolean);

/** Le texte d'une étape tient sur deux lignes, ou sur une si la place manque. */
export const labelOf = ({ y, h: high }) => (high + GAP >= LINE + 10 ? { two: true, top: y - 2 } : { two: false, top: y + (high - ONE) / 2 });

/**
 * Le diagramme : une colonne par étape, et des passages aussi épais qu'ils sont suivis. Trop étroit, il se lit étape par
 * étape. `height` : sa hauteur ; `node(étape)` : on en choisit une ; `pick(passage)` : on clique sur un passage.
 */
export function flowChart(view, { height = 420, node = (one) => nodeDialog(view, one), flow = null, label } = {}) {
  const { paths, answer } = view;
  const tip = h('div', { class: 'tip', hidden: true });
  const plot = h('div', { class: 'flow-plot' });
  const box = h('div', { class: 'paths', role: 'group', 'aria-label': label });
  const say = (one) => `${answer.rounded && !one.count ? 'moins de 5' : nf.format(one.count)}`;
  const held = () => (box.contains(document.activeElement) ? document.activeElement : null);
  const button = (one, ...children) => h('button', { class: 'flow-node', type: 'button', name: `etape.${one.level}.${one.rank}`, title: one.name,
    'aria-label': fr(`${levelName(view, one.level)} : ${one.name}, ${count(one.count, ...paths.unit)}. Ce qui la précède et la suit`), onclick: () => node(one) }, ...children);
  const ending = (one) => sum(one.next.filter((link) => !known(link.to)));

  function listed() {
    box.replaceChildren(...paths.nodes.map((list) => list.filter((one) => one.drawn)).filter((list) => list.length).map((list) => h('section', { class: 'flow-level' }, h('h4', { text: levelName(view, list[0].level) }),
      h('ul', { class: 'rows ranking' }, list.map((one) => {
        const el = button(one, h('span', { class: 'name', text: one.name }), h('span', { class: 'num', text: `${say(one)}${paths.followed ? ` · ${share(Math.min(1, one.count / paths.followed), answer.rounded)}` : ''}` }));
        el.classList.add('row', one.on === 'others' || one.on === 'more' ? 'c0' : 'c1');
        el.style.setProperty('--part', `${paths.followed ? Math.min(1, one.count / paths.followed) * 100 : 0}%`);
        const over = ending(one);
        return h('li', {}, el, over ? h('small', { text: fr(`${share(Math.min(1, over / one.count), answer.rounded)} finissent là`) }) : null);
      })))));
  }

  function drawn(width) {
    const layout = flowLayout(paths, Math.max(width, paths.nodes.length * PITCH), height);
    const { defs, drawn: bands, bars } = flowShapes(layout);
    const root = svg('svg', { viewBox: `0 0 ${layout.width} ${layout.height}`, width: layout.width, height: layout.height, 'aria-hidden': 'true' }, defs, ...bands.map(({ el }) => el), ...bars);
    plot.style.width = `${layout.width}px`;
    plot.style.height = `${layout.height}px`;
    const place = (el, { x, y, width: wide }) => { Object.assign(el.style, { left: `${x}px`, top: `${y}px`, ...(wide ? { width: `${wide}px` } : {}) }); return el; };
    /** Fait ressortir ce qui passe par là. */
    const light = (keep) => { root.classList.toggle('lit', Boolean(keep)); for (const { el, link } of bands) el.classList.toggle('on', Boolean(keep?.(link))); };
    const through = ({ level, rank }) => (link) => (link.level === level && link.from === rank) || (link.level === level - 1 && link.to === rank);
    const labels = layout.boxes.map((one) => {
      const { two, top } = labelOf(one);
      const el = button(one.node, h('span', { class: 'name', text: one.node.name }), h('span', { class: 'num', text: say(one.node) }));
      el.classList.toggle('two', two);
      for (const [event, on] of [['pointerenter', true], ['focus', true], ['pointerleave', false], ['blur', false]]) el.addEventListener(event, () => light(on ? through(one.node) : null));
      return place(el, { x: one.x + BAR + 5, y: top, width: layout.pitch - BAR - 14 });
    });
    const heads = paths.nodes.map((_, level) => place(h('span', { class: 'flow-head', text: levelName(view, level) }), { x: level * layout.pitch, y: 0, width: layout.pitch - 8 }));
    for (const { el, link } of bands) {
      const [from, to] = linkNames(paths, link);
      const point = flow && linkPoint(paths, link);
      if (point) el.classList.add('pick');
      el.addEventListener('pointermove', (event) => {
        light((one) => one === link);
        const { left, top } = plot.getBoundingClientRect();
        tip.replaceChildren(h('span', { class: 'tip-when', text: `${from} → ${to}` }), h('ul', {}, h('li', {}, h('strong', { text: count(link.count, ...paths.unit) }),
          h('span', { text: fr(`${partOf(paths, link, answer.rounded)} de l’étape`) }), known(link.average) ? h('em', { text: `${duration(link.average)} en moyenne` }) : null)));
        tip.hidden = false;
        const at = event.clientX - left;
        tip.style.left = `${Math.max(0, at + 14 + tip.offsetWidth > box.scrollLeft + box.clientWidth ? at - 14 - tip.offsetWidth : at + 14)}px`;
        tip.style.top = `${Math.max(0, Math.min(event.clientY - top + 12, layout.height - tip.offsetHeight))}px`;
      });
      el.addEventListener('pointerleave', () => { light(null); tip.hidden = true; });
      if (point) el.addEventListener('click', () => flow(point));
    }
    tip.hidden = true;
    plot.replaceChildren(root, ...heads, ...labels, tip);
    box.replaceChildren(plot, ...cutKeys(layout).map(([side, text]) => h('p', { class: `flow-key ${side}` }, h('i'), text)));
  }

  let width = 0; let opened = false;
  new ResizeObserver(([entry]) => {
    const now = Math.round(entry.contentRect.width);
    if (!now || now === width) return;
    width = now;
    const before = held();
    box.classList.toggle('listed', now < NARROW);
    if (now < NARROW) listed();
    else {
      drawn(now);
      // Ce qui mène à une arrivée se lit depuis elle : un long diagramme s'ouvre de ce côté.
      if (!opened && paths.backward) box.scrollLeft = box.scrollWidth;
      opened = true;
    }
    giveBack(before, box);
  }).observe(box);
  return box;
}

// ——— Tableau et fichier ———

/** « 1 → 2 », ou « 2 avant → 1 avant » quand les étapes se comptent depuis l'arrivée. */
const between = ({ nodes, backward }, { level }) => {
  const last = nodes.length - 1;
  const name = (at) => (!backward ? at + 1 : at === last ? 'arrivée' : `${last - at} avant`);
  return `${name(level)} → ${name(level + 1)}`;
};

/** Un passage par ligne, étape après étape, du plus au moins suivi. */
export function pathsTable(view) {
  const { paths, answer } = view;
  const links = paths.links.filter((link) => link.drawn);
  if (!links.length) return null;
  const timed = links.some((link) => known(link.average));
  const body = h('tbody');
  const more = h('button', { class: 'link', type: 'button', onclick: () => further(body, fill) });
  const fill = () => {
    const from = body.children.length;
    body.append(...links.slice(from, from + (from || view.look.chart === 'table' ? ROWS : FIRST)).map((link) => {
      const [here, there] = linkNames(paths, link);
      return h('tr', { 'data-link': linkPoint(paths, link) ? paths.links.indexOf(link) : null }, h('th', { scope: 'row', text: here }), h('td', { class: 'to', text: there }), h('td', { text: between(paths, link) }), h('td', { text: nf.format(link.count) }),
        h('td', { text: partOf(paths, link, answer.rounded) }), timed ? h('td', { text: known(link.average) ? duration(link.average) : '—' }) : null);
    }));
    const left = links.length - body.children.length;
    more.hidden = left <= 0;
    more.textContent = `Afficher ${count(Math.min(left, ROWS), 'passage', 'passages')} de plus`;
  };
  fill();
  const { unit } = paths;
  return h('div', { class: 'table-scroll', tabindex: '0', role: 'group', 'aria-label': 'Tableau des passages' }, h('table', { class: 'figures-table passages' }, h('caption', { class: 'sr-only', text: 'Passages d’une étape à la suivante' }),
    h('thead', {}, h('tr', {}, ['De', 'À', 'Étapes', `${unit[1][0].toUpperCase()}${unit[1].slice(1)}`, 'Part', ...(timed ? ['Temps moyen'] : [])].map((text) => h('th', { scope: 'col', class: text === 'À' ? 'to' : null, text })))), body), more);
}

/** Le nombre que montre la ligne touchée ; null ailleurs. */
export function pathsPoint({ paths }, target) {
  const line = target.closest('[data-link]');
  return line ? linkPoint(paths, paths.links[Number(line.dataset.link)]) : null;
}

export function pathsCsv(view) {
  const { paths, answer } = view;
  return csv([['Étape', 'De', 'Vers', paths.unit[1], 'Part de l’étape (%)', 'Temps moyen (s)'],
    ...paths.links.filter((link) => link.drawn).map((link) => {
      const among = amongOf(paths, link);
      const part = among ? Math.min(100, (link.count / among) * 100) : null;
      return [paths.backward ? levelName(view, link.level) : link.level + 1, ...linkNames(paths, link), link.count, known(part) ? (answer.rounded ? Math.round(part) : Math.round(part * 10) / 10) : null, known(link.average) ? Math.round(link.average) : null];
    })]);
}

/** Les étapes de l'entonnoir qui suivrait ce chemin : le passage le plus suivi, remonté depuis `node`. Ce qui est réuni n'en
 *  donne pas. */
export function wayTo(paths, node) {
  const way = [node];
  for (let at = node; at.level > 0;) {
    const link = at.before.filter((one) => known(one.from) && named(paths.nodes[one.level][one.from])).toSorted((a, b) => b.count - a.count)[0];
    if (!link) break;
    at = paths.nodes[link.level][link.from];
    way.unshift(at);
  }
  return way.map((one) => stageOf(one));
}
