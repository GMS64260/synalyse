// Graphiques : séries dans le temps (courbes, aires, barres) et parts d'un tout. SVG, sans dépendance.
// Les couleurs viennent des classes c1 à c8 (app.css), données par l'appelant : une série garde la sienne
// quand une autre disparaît. c0 est le gris des « autres ».

import { cut, h, nf, svg } from './ui.js';

const compact = new Intl.NumberFormat('fr-FR', { notation: 'compact', maximumFractionDigits: 1 });
export const axisNumber = (value) => (Math.abs(value) >= 10000 ? compact : nf).format(value);
/** Courbes nommées à leur bout, en plus de la légende. */
const NAMED = 4;
/** Se lit après une date que la période, ou l'instant présent, coupe. */
export const PARTLY = ' (en partie)';
const given = (value) => value !== null && value !== undefined;

/** Graduations d'un axe qui contient zéro : des nombres ronds, quatre ou cinq intervalles au plus. */
export function graduations(min, max, whole = false) {
  const low = Math.min(0, min); const high = Math.max(0, max);
  const rough = (high - low || 1) / 4;
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = [1, 2, 2.5, 5, 10, 20].map((m) => Number((m * power).toPrecision(3)))
    .find((size) => size >= rough && (!whole || Number.isInteger(size))) || 1;
  const first = Math.floor(low / step); const last = Math.max(first + 1, Math.ceil(high / step));
  return Array.from({ length: last - first + 1 }, (_, i) => Number(((first + i) * step).toPrecision(12)));
}

/** Morceaux empilés : bas et haut de chacun. Une valeur absente ne prend pas de place, et les valeurs négatives
 *  s'empilent sous zéro. */
export function stacked(lists) {
  const above = []; const below = [];
  return lists.map((values) => values.map((value, i) => {
    const base = value < 0 ? below : above;
    const low = base[i] || 0;
    base[i] = low + (value || 0);
    return [low, base[i]];
  }));
}

/** Hauteurs de libellés qui ne se touchent pas, au plus près de celles qu'on demande. */
export function spread(wanted, gap, max) {
  const order = wanted.map((y, i) => [y, i]).sort((a, b) => a[0] - b[0]);
  let last = -Infinity;
  for (const one of order) { one[0] = Math.max(one[0], last + gap); last = one[0]; }
  let limit = max;
  for (const one of order.toReversed()) { one[0] = Math.min(one[0], limit); limit = one[0] - gap; }
  const out = [];
  for (const [y, i] of order) out[i] = y;
  return out;
}

/** Après un nouveau dessin de `root`, rend le clavier à ce qui le tenait ; faux si rien ne peut le reprendre. Une note
 *  n'a sa place qu'une fois la largeur connue : le graphique le lui rendra. */
export function giveBack(held, root) {
  if (!held || held.isConnected) return true;
  const pins = held.classList.contains('pin') ? root.querySelector('.pins') : null;
  if (pins) { pins.dataset.held = held.name; return true; }
  const taker = (held.name && root.querySelector(`[name="${held.name}"]`)) || (held.classList.contains('plot') ? root.querySelector('.plot') : null);
  taker?.focus({ preventScroll: true });
  return Boolean(taker);
}

/** Tracé d'une ligne, interrompu là où une valeur manque. */
export function linePath(values, x, y) {
  let open = false;
  return values.map((value, i) => {
    if (value === null || value === undefined) { open = false; return ''; }
    const command = open ? 'L' : 'M';
    open = true;
    return `${command}${x(i).toFixed(1)},${y(value).toFixed(1)}`;
  }).join('');
}

/** Surface entre deux tracés, coupée là où une valeur manque. */
function areaPath(tops, feet, x, y) {
  let d = ''; let run = [];
  const close = () => {
    const at = (i, value) => `${x(i).toFixed(1)},${y(value).toFixed(1)}`;
    if (run.length) d += `M${run.map((i) => at(i, tops[i])).join('L')}L${run.toReversed().map((i) => at(i, feet[i])).join('L')}Z`;
    run = [];
  };
  tops.forEach((value, i) => { if (value === null || value === undefined) close(); else run.push(i); });
  close();
  return d;
}

/** Barre d'une valeur : le bout de la donnée arrondi, le pied droit. */
function barPath(left, width, foot, head) {
  const r = Math.min(4, width / 2, Math.abs(head - foot));
  const inward = head < foot ? r : -r;
  return `M${left},${foot}V${head + inward}Q${left},${head} ${left + r},${head}H${left + width - r}Q${left + width},${head} ${left + width},${head + inward}V${foot}Z`;
}

/**
 * Graphique de séries dans le temps.
 * steps : [{ short, long, incomplete }] ; series : [{ name, color, values, previous? }], une valeur absente vaut null.
 * kind : line, area (empilée au-delà d'une série), bars, stacked. goals : [{ label, value }]. written : écrit les
 * valeurs sur le graphique. axis(value) : une graduation ; say(value, série) : une valeur telle qu'elle se lit.
 * height : hauteur du dessin ; sans elle, celle qui va à la largeur.
 * marks : [{ step, notes: [{ text }] }], des notes sous l'axe ; open(notes) : on en choisit une, ou plusieurs trop
 * proches pour deux boutons. read(pas) : la dernière date lue sur le graphique.
 */
export function timeChart({
  steps, series, kind = 'line', goals = [], format = nf.format, axis = axisNumber, whole = true, written = false, height = null,
  marks = [], open = null, read = null, pick = null, label, previousLabel = 'Période précédente',
  say = (value) => (value === null || value === undefined ? '—' : format(value)),
}) {
  const hidden = new Set();
  const compared = series.some((s) => s.previous?.some((value) => value));
  const bars = kind === 'bars' || kind === 'stacked';
  const noted = new Map(marks.map(({ step, notes }) => [step, notes.map((note) => note.text)]));
  // Un curseur (« slider ») reçoit les flèches même d'un lecteur d'écran, qui en garde l'usage sur un simple groupe.
  const plot = h('div', { class: pick ? 'plot pickable' : 'plot', tabindex: '0', role: 'slider', 'aria-label': `${label}, valeur par valeur${pick ? '. Entrée montre les personnes' : ''}`,
    'aria-valuemin': 1, 'aria-valuemax': steps.length, 'aria-valuenow': steps.length, 'aria-valuetext': phrase(steps.length - 1, series) });
  const tip = h('div', { class: 'tip', 'aria-hidden': 'true', hidden: true });
  const pins = marks.length ? h('div', { class: 'pins', role: 'group', 'aria-label': 'Notes' }) : null;
  let width = 0; let scene = null; let at = null;

  /** Un pas, en une phrase. */
  function phrase(i, shown) {
    if (!steps[i]) return '';
    const values = shown.map((s) => `${s.name} ${say(s.values[i], s)}${s.previous && compared ? `, avant ${say(s.previous[i], s)}` : ''}`);
    const notes = noted.has(i) ? `. Note : ${noted.get(i).join(' ; ')}` : '';
    return `${steps[i].long}${steps[i].incomplete ? PARTLY : ''} : ${values.join(' ; ')}${notes}`;
  }

  function draw() {
    const shown = series.filter((s) => !hidden.has(s));
    const piled = kind === 'stacked' || (kind === 'area' && shown.length > 1) ? stacked(shown.map((s) => s.values)) : null;
    let min = 0; let max = 0; let columns = null;
    const seen = (value) => { if (Number.isFinite(value)) { min = Math.min(min, value); max = Math.max(max, value); } };
    goals.forEach((goal) => seen(goal.value));
    (piled ? piled.flat(2) : shown.flatMap((s) => s.values)).forEach(seen);
    if (!piled) shown.forEach((s) => s.previous?.forEach(seen));
    const ticks = graduations(min, max, whole);

    const W = width; const H = height ?? (W < 560 ? 210 : 270);
    const texts = ticks.map(axis);
    // Le nom au bout de chaque courbe, quand il y a la place : l'œil n'a pas à chercher la couleur dans la légende.
    const named = !bars && kind === 'line' && W >= 640 && shown.length > 1 && shown.length <= NAMED;
    const short = (name) => (name.length > 18 ? `${cut(name, 17)}…` : name);
    const margin = named ? Math.max(...shown.map((s) => short(s.name).length)) * 7 + 16 : 12;
    const left = Math.max(...texts.map((t) => t.length)) * 7 + 14; const right = W - margin; const top = written ? 24 : 12; const bottom = H - 26;
    const band = (right - left) / steps.length;
    const x = bars || steps.length === 1 ? (i) => left + (i + 0.5) * band : (i) => left + (i * (right - left)) / (steps.length - 1);
    const y = (value) => bottom - ((value - ticks[0]) / (ticks.at(-1) - ticks[0])) * (bottom - top);
    const root = svg('svg', { viewBox: `0 0 ${W} ${H}`, width: W, height: H, 'aria-hidden': 'true' });

    ticks.forEach((value, i) => {
      root.append(svg('line', { class: value === 0 ? 'grid zero' : 'grid', x1: left, x2: right, y1: y(value), y2: y(value) }));
      const text = svg('text', { class: 'axis', x: left - 8, y: y(value) + 4, 'text-anchor': 'end' });
      text.textContent = texts[i];
      root.append(text);
    });
    // Un libellé sur l'axe tous les 78 points environ, jamais deux qui se touchent en bout de ligne.
    const every = Math.max(1, Math.ceil(steps.length / Math.max(2, Math.floor((right - left) / 78))));
    steps.forEach((step, i) => {
      if (i % every !== 0) return;
      const text = svg('text', { class: 'axis', x: x(i), y: H - 6, 'text-anchor': !bars && i === 0 && steps.length > 1 ? 'start' : i > steps.length - every / 2 ? 'end' : 'middle' });
      text.textContent = step.short;
      root.append(text);
    });

    const cursor = bars ? svg('rect', { class: 'cursor-band', y: top, width: band, height: bottom - top, visibility: 'hidden' })
      : svg('line', { class: 'cursor', y1: top, y2: bottom, visibility: 'hidden' });
    for (const { step } of marks) root.append(svg('line', { class: 'note-line', x1: x(step), x2: x(step), y1: top, y2: bottom }));
    root.append(cursor);

    if (bars) {
      const count = kind === 'stacked' ? 1 : Math.max(1, shown.length);
      const gap = band > 6 ? 2 : 0;
      const size = Math.max(1, Math.min(24, (band * 0.72 - gap * (count - 1)) / count));
      const start = (i) => x(i) - (size * count + gap * (count - 1)) / 2;
      columns = { start, width: size + gap };
      shown.forEach((s, rank) => {
        const group = svg('g', { class: `bar c${s.color}` });
        s.values.forEach((value, i) => {
          if (!value) return;
          const from = start(i) + (kind === 'stacked' ? 0 : rank * (size + gap));
          const partial = steps[i].incomplete ? 'partial' : null;
          if (kind === 'stacked') {
            const [low, high] = piled[rank][i];
            const height = Math.max(0.5, Math.abs(y(low) - y(high)) - (low ? gap : 0));
            group.append(svg('rect', { class: partial, x: from, width: size, y: Math.min(y(low), y(high)), height }));
          } else group.append(svg('path', { class: partial, d: barPath(from, size, y(0), y(value)) }));
        });
        root.append(group);
      });
    }
    goals.forEach((goal) => {
      root.append(svg('line', { class: 'goal', x1: left, x2: right, y1: y(goal.value), y2: y(goal.value) }));
      const text = svg('text', { class: 'goal-name', x: right, y: y(goal.value) - 6, 'text-anchor': 'end' });
      text.textContent = `${goal.label ? `${goal.label} : ` : ''}${format(goal.value)}`;
      root.append(text);
    });
    // Empilée ou non, une valeur inconnue interrompt sa courbe : la tracer à zéro la ferait lire « rien ».
    const topsOf = (s, rank) => (piled ? piled[rank].map(([, high], i) => (given(s.values[i]) ? high : null)) : s.values);
    if (!bars) {
      shown.forEach((s, rank) => {
        const group = svg('g', { class: `c${s.color}` });
        const tops = topsOf(s, rank);
        if (kind === 'area') {
          const feet = piled ? piled[rank].map(([low]) => low) : s.values.map((value) => (value === null ? null : 0));
          group.append(svg('path', { class: 'fill', d: areaPath(tops, feet, x, y) }));
        }
        if (s.previous && !piled) group.append(svg('path', { class: shown.length > 1 ? 'before' : 'before alone', d: linePath(s.previous.slice(0, steps.length), x, y) }));
        // Un pas que la période ou l'instant présent coupe n'est pas une baisse : son trait est en pointillé.
        const whole = tops.map((value, i) => (steps[i].incomplete ? null : value));
        const partial = tops.map((value, i) => (steps[i].incomplete || steps[i - 1]?.incomplete || steps[i + 1]?.incomplete ? value : null));
        group.append(svg('path', { class: 'line', d: linePath(whole, x, y) }), svg('path', { class: 'line partial', d: linePath(partial, x, y) }));
        tops.forEach((value, i) => {
          const alone = value !== null && value !== undefined && (tops[i - 1] ?? null) === null && (tops[i + 1] ?? null) === null;
          if (alone) group.append(svg('circle', { class: 'point', cx: x(i), cy: y(value), r: 4 }));
        });
        root.append(group);
      });
    }
    if (named) {
      const ends = shown.map((s) => s.values.findLast((value) => value !== null && value !== undefined));
      const heights = spread(ends.map((value) => y(value ?? 0) + 4), 15, bottom);
      shown.forEach((s, rank) => {
        if (ends[rank] === undefined) return;
        const text = svg('text', { class: 'end', x: right + 8, y: heights[rank] });
        text.textContent = short(s.name);
        root.append(text);
      });
    }
    // Des valeurs qui se touchent ne se lisent plus : elles restent dans l'infobulle et le tableau.
    if (written && band >= 34 && (kind === 'stacked' || shown.length === 1)) {
      steps.forEach((step, i) => {
        if (!shown.some((s) => given(s.values[i]))) return;
        const value = kind === 'stacked' ? shown.reduce((sum, s) => sum + (s.values[i] ?? 0), 0) : shown[0].values[i];
        const head = kind === 'stacked' ? Math.max(0, ...shown.map((s, rank) => piled[rank][i][1])) : Math.max(0, value);
        const text = svg('text', { class: 'written', x: x(i), y: y(head) - 7, 'text-anchor': !bars && i === 0 ? 'start' : 'middle' });
        text.textContent = kind === 'stacked' && value ? format(value) : say(value, shown[0]);
        root.append(text);
      });
    }
    const dots = bars ? [] : shown.map((s, rank) => {
      const dot = svg('circle', { class: `point c${s.color}`, r: 4, visibility: 'hidden' });
      root.append(dot);
      return { dot, tops: topsOf(s, rank) };
    });
    pin(x, left, right);
    plot.replaceChildren(root);
    scene = { shown, x, y, band, left, right, W, cursor, dots, piled, columns };
    if (at !== null) show(at);
  }

  /** Un bouton par note, sous sa date ; deux trop proches n'en font qu'un, qui dit combien. */
  function pin(x, left, right) {
    if (!pins) return;
    const apart = matchMedia('(pointer: coarse)').matches ? 44 : 24;
    const groups = [];
    for (const { step, notes } of marks) {
      const last = groups.at(-1);
      if (last && x(step) - last.x < apart) last.steps.push({ step, notes }); else groups.push({ x: x(step), steps: [{ step, notes }] });
    }
    const held = pins.contains(document.activeElement) ? document.activeElement.name : pins.dataset.held;
    delete pins.dataset.held;
    pins.replaceChildren(...groups.map((group) => {
      const notes = group.steps.flatMap((one) => one.notes);
      const said = group.steps.map(({ step }) => `${steps[step].long} : ${noted.get(step).join(' ; ')}`).join('. ');
      const button = h('button', { class: 'pin', type: 'button', name: `note.${group.steps[0].step}`, title: said, 'aria-label': `${notes.length > 1 ? `${notes.length} notes` : 'Note'}, ${said}`,
        onclick: () => open?.(notes) }, h('i', { text: notes.length > 1 ? String(notes.length) : '' }));
      button.style.left = `${Math.max(left, Math.min(right, group.x))}px`;
      return button;
    }));
    if (held) ([...pins.children].find((button) => button.name === held) ?? plot).focus({ preventScroll: true });
  }

  function show(i) {
    if (!scene) return;
    at = Math.max(0, Math.min(steps.length - 1, i));
    read?.(at);
    const { shown, x, y, band, W, cursor, dots } = scene;
    cursor.setAttribute('visibility', 'visible');
    if (bars) cursor.setAttribute('x', x(at) - band / 2);
    else { cursor.setAttribute('x1', x(at)); cursor.setAttribute('x2', x(at)); }
    dots.forEach(({ dot, tops }) => {
      const value = tops[at] ?? null;
      dot.setAttribute('visibility', value === null ? 'hidden' : 'visible');
      if (value !== null) { dot.setAttribute('cx', x(at)); dot.setAttribute('cy', y(value)); }
    });
    plot.setAttribute('aria-valuenow', at + 1);
    plot.setAttribute('aria-valuetext', phrase(at, shown));
    tip.replaceChildren(
      h('span', { class: 'tip-when', text: `${steps[at].long}${steps[at].incomplete ? PARTLY : ''}` }),
      h('ul', {}, shown.map((s) => h('li', { class: `c${s.color}` }, h('i'), h('strong', { text: say(s.values[at], s) }),
        h('span', { text: s.name }), s.previous && compared ? h('em', { text: `avant : ${say(s.previous[at], s)}` }) : null))),
      ...(noted.get(at) ?? []).map((text) => h('p', { class: 'tip-note', text })));
    tip.hidden = false;
    // À droite du curseur, ou à gauche s'il n'y a plus la place.
    const size = tip.offsetWidth; const gapped = x(at) + 14;
    tip.style.left = `${Math.max(4, gapped + size > W ? x(at) - 14 - size : gapped)}px`;
  }
  const hide = () => {
    at = null;
    tip.hidden = true;
    scene?.cursor.setAttribute('visibility', 'hidden');
    scene?.dots.forEach(({ dot }) => dot.setAttribute('visibility', 'hidden'));
  };
  const nearest = (event) => {
    const { left, right, band } = scene;
    const px = event.clientX - plot.getBoundingClientRect().left - left;
    return bars ? Math.floor(px / band) : Math.round((px / (right - left)) * (steps.length - 1));
  };
  /** La courbe, la barre ou la part que vise la souris. */
  const aimed = (event) => {
    const { shown, y, piled, columns, dots } = scene;
    const box = plot.getBoundingClientRect();
    const [px, py] = [event.clientX - box.left, event.clientY - box.top];
    if (piled) return shown.find((_, rank) => { const [low, high] = piled[rank][at] ?? []; return py <= Math.max(y(low), y(high)) && py >= Math.min(y(low), y(high)); });
    if (columns) return shown[Math.floor((px - columns.start(at)) / columns.width)];
    const far = dots.map(({ tops }) => (given(tops[at]) ? Math.abs(y(tops[at]) - py) : Infinity));
    return shown[far.indexOf(Math.min(...far))];
  };
  // Un doigt choisit d'abord la valeur à lire ; seule la souris, qui l'a déjà sous elle, ouvre la suite.
  if (pick) plot.addEventListener('click', (event) => { if (scene && at !== null && event.pointerType !== 'touch') pick(at, aimed(event)?.line ?? null); });
  plot.addEventListener('pointermove', (event) => scene && show(nearest(event)));
  plot.addEventListener('pointerdown', (event) => scene && show(nearest(event)));
  // Le doigt qui se lève n'efface pas la valeur qu'il vient de choisir.
  plot.addEventListener('pointerleave', (event) => event.pointerType === 'mouse' && hide());
  plot.addEventListener('blur', hide);
  plot.addEventListener('keydown', (event) => {
    const last = steps.length - 1;
    const before = (at ?? last + 1) - 1; const after = (at ?? last - 1) + 1;
    const move = { ArrowLeft: before, ArrowDown: before, ArrowRight: after, ArrowUp: after, Home: 0, End: last }[event.key];
    if (event.key === 'Escape') hide();
    if (event.key === 'Enter' && pick) { event.preventDefault(); pick(at ?? last, null); }
    if (move === undefined) return;
    event.preventDefault();
    show(move);
  });
  new ResizeObserver(([entry]) => {
    const now = Math.round(entry.contentRect.width);
    if (now > 0 && now !== width) { width = now; draw(); }
  }).observe(plot);

  const legend = series.length > 1 || compared ? h('ul', { class: bars || kind === 'area' ? 'keys blocks' : 'keys' },
    series.map((s) => h('li', {}, series.length === 1 ? h('span', { class: `key c${s.color}` }, h('i'), s.name)
      : h('button', { class: `key c${s.color}`, type: 'button', 'aria-pressed': 'true', onclick: (event) => {
        if (!hidden.delete(s)) hidden.add(s);
        event.currentTarget.setAttribute('aria-pressed', String(!hidden.has(s)));
        draw();
      } }, h('i'), h('span', { text: s.name })))),
    compared && !bars ? h('li', {}, h('span', { class: 'key before' }, h('i'), previousLabel)) : null) : null;
  return h('div', { class: 'chart multi' }, legend, plot, pins, tip);
}

/** Parts d'un tout, en anneau. items : [{ name, color, value, text, vague }], déjà réunis au-delà de huit ; `text` :
 *  la valeur telle qu'elle se lit ; `vague` : elle n'est pas donnée, sa part non plus. */
export function shareChart({ items, percent, label }) {
  const kept = items.filter((item) => item.value > 0);
  const total = kept.reduce((sum, item) => sum + item.value, 0);
  const root = svg('svg', { viewBox: '-100 -100 200 200', role: 'img', 'aria-label': label });
  let angle = -Math.PI / 2;
  for (const item of kept) {
    const turn = (item.value / total) * 2 * Math.PI;
    const point = (radius, a) => `${(radius * Math.cos(a)).toFixed(2)},${(radius * Math.sin(a)).toFixed(2)}`;
    const large = turn > Math.PI ? 1 : 0;
    // Un tour complet n'est pas un arc : deux cercles.
    root.append(kept.length === 1
      ? svg('path', { class: `slice c${item.color}`, 'fill-rule': 'evenodd', d: 'M96,0A96,96 0 1 1 -96,0A96,96 0 1 1 96,0ZM58,0A58,58 0 1 1 -58,0A58,58 0 1 1 58,0Z' })
      : svg('path', { class: `slice c${item.color}`, d: `M${point(96, angle)}A96,96 0 ${large} 1 ${point(96, angle + turn)}L${point(58, angle + turn)}A58,58 0 ${large} 0 ${point(58, angle)}Z` }));
    angle += turn;
  }
  return h('div', { class: 'shares' }, root, h('ul', { class: 'keys blocks column' }, items.map((item) =>
    h('li', {}, h('span', { class: `key c${item.color}` }, h('i'), h('span', { text: item.name })),
      h('strong', { text: item.text }), h('span', { class: 'pct', text: total && !item.vague ? percent(item.value / total) : '—' })))));
}
