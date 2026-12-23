// La carte du monde : chaque pays d'autant plus foncé que son nombre est grand. Ses contours (monde.js) ne se chargent que
// s'il y a une carte à dessiner. Une liste, à côté ou dessous, dit les mêmes nombres : la carte n'est jamais seule à les donner.

import { countryName } from './labels.js';
import { count, fr, h, nf, svg } from './ui.js';

/** Classes d'une carte, au plus : au-delà, deux teintes voisines ne se distinguent plus. */
const LEVELS = 5;
/** Ce que montre la carte : le monde, ou l'Europe, trop petite sur la première. */
const FRAMES = [['world', 'Monde', '0 0 10000 4321'], ['europe', 'Europe', '4080 262 2080 899']];
const SAID = 10;

let world;
const outlines = () => {
  world ??= import('./monde.js').catch((error) => { world = undefined; throw error; });
  return world;
};
/** Le cadre choisi sur chaque carte : il survit à un nouveau calcul. */
const framed = new Map();

/** Bornes basses des classes, de la plus petite à la plus grande : des nombres ronds, de plus en plus espacés, parce qu'un
 *  pays compte souvent cent fois plus que les autres. */
export function levels(values) {
  const some = values.filter((value) => value > 0);
  if (!some.length) return [];
  const [low, high] = [Math.min(...some), Math.max(...some)];
  const first = Math.floor(Math.log10(low));
  const bounds = (marks, pace) => {
    const all = [];
    for (let power = first; 10 ** power <= high; power += pace) all.push(...marks.map((mark) => Number((mark * 10 ** power).toPrecision(3))));
    const kept = all.filter((bound) => bound <= high);
    return kept.slice(Math.max(0, kept.findLastIndex((bound) => bound <= low)));
  };
  let found = [];
  for (const [marks, pace] of [[[1, 2, 5], 1], [[1, 3], 1], [[1], 1], [[1], 2], [[1], 3], [[1], 5]]) {
    found = bounds(marks, pace);
    if (found.length <= LEVELS) break;
  }
  return found.slice(-LEVELS);
}

/** Une classe, en toutes lettres. `next` : la borne de la suivante ; `whole` : que des nombres entiers. */
export function levelText(from, next, { say = nf.format, whole = true } = {}) {
  if (next === undefined) return `${say(from)} ou plus`;
  if (!whole) return `${say(from)} à ${say(next)}`;
  return next - from === 1 ? say(from) : `${say(from)} à ${say(next - 1)}`;
}

/** Force d'une teinte, en pourcentage : la première se distingue déjà d'un pays sans rien. */
const depth = (level, of) => (of < 2 ? 100 : Math.round(26 + (74 * level) / (of - 1)));

/**
 * Carte d'un nombre par pays.
 * items : [{ code, value, text, more? }], `text` : le nombre tel qu'il se lit, `more` : ce que l'infobulle ajoute.
 * say : écrit une borne de la légende. none : ce que dit l'infobulle d'un pays sans rien. named : nombre de pays à nommer
 * sous la carte, quand aucune liste ne l'accompagne. pick(code) : un clic sur un pays
 * qui a un nombre. height : hauteur au plus.
 */
export function worldMap({ items, label, say, none = 'Rien', pick = null, height = null, named = 0 }) {
  // Un pays à zéro, ou en dessous, a son nombre, mais pas de teinte.
  const known = new Map(items.map((item) => [item.code, item]));
  const ranked = [...known.values()].sort((a, b) => b.value - a.value);
  const bounds = levels(ranked.map((item) => item.value));
  const whole = ranked.every((item) => Number.isInteger(item.value));
  const inked = (item) => item?.value > 0;
  const shade = (item) => `${depth(bounds.findLastIndex((bound) => item.value >= bound), bounds.length)}%`;
  const tinted = (el, item) => { el.style.setProperty('--fond', typeof item === 'string' ? item : shade(item)); return el; };

  const tip = h('div', { class: 'tip', 'aria-hidden': 'true', hidden: true });
  const plot = h('div', { class: pick ? 'atlas pickable' : 'atlas' });
  if (height) plot.style.setProperty('--haut', `${height}px`);
  const said = ranked.slice(0, SAID).map((item) => `${countryName(item.code)} : ${item.text}`);
  const left = ranked.length - said.length;
  const root = svg('svg', { role: 'img', 'aria-label': fr(`${label}. ${said.join(' ; ') || none}${left > 0 ? ` ; et ${count(left, 'autre pays', 'autres pays')}` : ''}.`) });

  const frame = () => framed.get(label) ?? FRAMES[0][0];
  const place = () => {
    root.setAttribute('viewBox', FRAMES.find(([key]) => key === frame())[2]);
    plot.classList.toggle('near', frame() !== FRAMES[0][0]);
  };
  const views = h('div', { class: 'tabs', role: 'group', 'aria-label': 'Cadre de la carte' }, FRAMES.map(([key, name]) => h('button', {
    type: 'button', name: `cadre.${key}`, 'aria-pressed': String(frame() === key), text: name,
    onclick: ({ currentTarget }) => {
      framed.set(label, key);
      for (const one of currentTarget.parentElement.children) one.setAttribute('aria-pressed', String(one === currentTarget));
      hide();
      place();
    },
  })));
  place();

  let aimed = null;
  const outline = svg('path', { class: 'aimed', d: '' });
  function hide() { aimed = null; tip.hidden = true; outline.setAttribute('d', ''); }
  function show(event) {
    const land = event.target.closest?.('[data-code]');
    if (!land) return hide();
    const { code } = land.dataset;
    if (code !== aimed) {
      aimed = code;
      const item = known.get(code);
      outline.setAttribute('d', land.classList.contains('dot') ? '' : land.getAttribute('d'));
      tip.replaceChildren(h('span', { class: 'tip-when', text: countryName(code) }), h('ul', {},
        h('li', {}, item ? h('strong', { text: item.text }) : h('span', { text: none }), item?.more ? h('em', { text: item.more }) : null)));
      tip.hidden = false;
    }
    // Près du pointeur, sans sortir de la carte.
    const box = plot.getBoundingClientRect();
    const [x, y] = [event.clientX - box.left, event.clientY - box.top];
    const [wide, high] = [tip.offsetWidth, tip.offsetHeight];
    tip.style.left = `${Math.max(4, x + 14 + wide > box.width ? x - 14 - wide : x + 14)}px`;
    tip.style.top = `${Math.max(4, Math.min(box.height - high - 4, y - high / 2))}px`;
  }
  root.addEventListener('pointermove', show);
  root.addEventListener('pointerdown', show);
  root.addEventListener('pointerleave', (event) => event.pointerType === 'mouse' && hide());
  // Un doigt lit d'abord le nombre ; seule la souris, qui l'a déjà sous elle, ouvre la suite.
  if (pick) root.addEventListener('click', (event) => { if (event.pointerType !== 'touch' && known.has(aimed)) pick(aimed); });

  plot.append(tip);
  const mark = (item, kind, attributes) => (inked(item) ? tinted(svg('path', { class: `${kind} on`, ...attributes }), item) : svg('path', { class: item ? `${kind} nil` : kind, ...attributes }));
  outlines().then(({ SHAPES, DOTS }) => {
    for (const [code, d] of Object.entries(SHAPES)) {
      root.append(mark(known.get(code), 'land', { d, 'data-code': code }));
    }
    root.append(outline);
    // Un pays trop petit n'a qu'un point, et seulement s'il a un nombre à montrer. Celui qui a aussi un contour (`small`) s'en
    // passe sur l'Europe, où il se voit.
    for (const [code, [x, y]] of Object.entries(DOTS)) {
      const item = known.get(code);
      if (!item) continue;
      const d = `M${x},${y}h0`;
      const small = code in SHAPES ? ' small' : '';
      root.append(svg('path', { class: `ring${small}`, d }), mark(item, `dot${small}`, { d, 'data-code': code }));
    }
    plot.prepend(root);
  }).catch(() => plot.replaceChildren(h('p', { class: 'empty', text: 'La carte n’a pas pu être chargée.' })));

  const keys = !bounds.length ? null : h('ul', { class: 'levels' }, bounds.map((bound, i) =>
    h('li', {}, tinted(h('i'), `${depth(i, bounds.length)}%`), levelText(bound, bounds[i + 1], { say, whole }))));
  const first = ranked.slice(0, named).map((item) => `${countryName(item.code)} : ${item.text}`);
  return h('div', { class: 'world' }, plot, h('div', { class: 'world-foot' }, keys, views), first.length ? h('p', { class: 'hint world-first', text: fr(`${first.join(' ; ')}${ranked.length > named ? ' ; …' : '.'}`) }) : null);
}

/** D'où viennent les lieux : la licence de leur base demande qu'on la nomme partout où ils se montrent. `base` : ce que l'API
 *  en dit ({ name, url }) ; null sans base. */
export const placesFrom = (base) => (base ? h('p', { class: 'hint pad credit' }, fr('Lieux estimés d’après l’adresse IP, avec la base '),
  base.url ? h('a', { href: base.url, target: '_blank', rel: 'noreferrer', text: base.name }) : base.name, '.') : null);
/** La même chose sous une image, où rien ne se clique. */
export const placesSaid = (base) => `Lieux estimés d’après l’adresse IP, avec la base ${base.name}${base.url ? ` (${base.url.replace(/^https:\/\//, '')})` : ''}.`;
