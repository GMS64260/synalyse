// Image d'un graphique, à coller dans un document. Elle se dessine depuis la réponse, toujours à la même largeur, sauf un
// long parcours, et en clair : ni l'écran, ni son thème, ni ce qu'on y a masqué n'y changent rien.

import { briefText, chartOf, figures, legendText } from './answer.js';
import { placesSaid } from './carte.js';
import { showsPlaces } from './definition.js';
import { rulesText, timed } from './entonnoir.js';
import { SHORT_DAYS, hourNumber, shade } from './formes.js';
import { PITCH, cutKeys, flowLayout, flowShapes, labelOf, levelName, pathsSaid } from './parcours.js';
import { retentionTable } from './retention.js';
import { cut, h, nf, save, share, svg } from './ui.js';

const USUAL = 960;
const PLOT = 380;
const PAD = 32;
/** Lignes et pas d'une grille de rétention, au plus : au-delà, ses cases ne se liraient plus. */
const GRID = { rows: 26, steps: 14 };
/** Deux points par point : lisible une fois agrandie, ou imprimée. */
const SCALE = 2;
const FONT = 'Manrope, system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif';
/** Ce que la feuille de style donne aux traits : une image n'en a pas, il faut l'écrire sur chacun. */
const STYLES = ['fill', 'fill-opacity', 'fill-rule', 'stroke', 'stroke-width', 'stroke-dasharray', 'stroke-linecap', 'stroke-linejoin', 'opacity', 'font-size', 'font-weight', 'paint-order', 'visibility', 'vector-effect'];

const ruler = document.createElement('canvas').getContext('2d');
// L'image est dessinée au double : des largeurs arrondies à l'écran y seraient trop courtes.
ruler.textRendering = 'geometricPrecision';
const widthOf = (text, size, weight = 400) => { ruler.font = `${weight} ${size}px ${FONT}`; return ruler.measureText(text).width; };

/** Coupe un texte en lignes, sans dépasser `lines`. */
function wrap(text, width, size, weight, lines = 3) {
  const out = [''];
  for (const word of text.split(/ /)) {
    const next = out.at(-1) ? `${out.at(-1)} ${word}` : word;
    if (widthOf(next, size, weight) <= width || !out.at(-1)) out[out.length - 1] = next;
    else out.push(word);
  }
  const kept = out.slice(0, lines);
  if (out.length > lines) kept[lines - 1] += '…';
  for (const i of kept.keys()) while (widthOf(kept[i], size, weight) > width && kept[i].length > 1) kept[i] = `${cut(kept[i].replace(/…$/, ''), -1)}…`;
  return kept;
}

/** La police de l'interface, écrite dans l'image : une image ne va rien chercher au-dehors. */
let typeface;
const face = () => {
  typeface ??= fetch('/assets/manrope.woff2').then((res) => (res.ok ? res.blob() : Promise.reject(new Error(res.status)))).then((blob) => new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(`@font-face { font-family: Manrope; font-weight: 200 800; src: url(${reader.result}) format("woff2"); }`);
    reader.onerror = reject;
    reader.readAsDataURL(blob);
  })).catch(() => { typeface = undefined; return ''; });
  return typeface;
};

/** Attend que le graphique soit dessiné : il l'est une fois sa largeur connue. */
async function ready(host) {
  for (let tries = 0; tries < 60; tries += 1) {
    const root = host.querySelector('svg');
    if (root) return root;
    await new Promise((resolve) => { requestAnimationFrame(resolve); });
  }
  throw new Error('Le graphique n’a pas pu être dessiné.');
}

/** Enregistre l'image de ce que montre `view`, sous le nom `name`. `site` : son site, `file` : le nom du fichier, `geoip` : la
 *  base de localisation, nommée sous des lieux. */
export async function saveImage(view, { name, site, file, geoip }) {
  const host = h('div', { class: 'paper', 'aria-hidden': 'true' });
  host.inert = true;
  document.body.append(host);
  try {
    const paper = getComputedStyle(host);
    const ink = (key) => paper.getPropertyValue(key).trim();
    const WIDTH = Math.max(USUAL, view.paths ? view.paths.nodes.length * PITCH + 2 * PAD : 0);
    const inner = WIDTH - 2 * PAD;
    const root = svg('svg', { xmlns: 'http://www.w3.org/2000/svg', 'font-family': FONT });
    const style = svg('style', {});
    style.textContent = await face();
    root.append(style);
    let y = PAD;
    const write = (text, x, size, { weight = 400, color = '--encre', anchor = 'start' } = {}) => {
      const el = svg('text', { x, y, 'font-size': size, 'font-weight': weight, fill: ink(color), 'text-anchor': anchor });
      el.textContent = text;
      root.append(el);
    };
    for (const line of wrap(name, inner, 24, 700, 2)) { y += 24; write(line, PAD, 24, { weight: 700 }); y += 6; }
    y += 2;
    const drawn = chartOf(view, name, { height: PLOT });
    const big = drawn?.classList.contains('figures');
    // La comparaison ne se dit que si l'image la montre.
    const compares = big || !drawn || drawn.querySelector('.key.before');
    const about = compares ? legendText(view) : briefText({ ...view, answer: { ...view.answer, compared: null } });
    const rules = view.paths ? [pathsSaid(view).slice(0, -1)] : view.funnel ? [compares ? '' : rulesText(view).slice(0, -1), view.look.chart === 'durations' ? `Durées ${timed(view).replace(/^De/, 'de')}` : ''] : [];
    for (const line of wrap([site, about.replace(/\.$/, ''), ...rules].filter(Boolean).join('. ').concat('.'), inner, 14, 400)) { y += 15; write(line, PAD, 14, { color: '--granit' }); y += 5; }
    y += 16;

    const ranking = drawn?.matches('.ranking') || drawn?.querySelector(':scope > .ranking');
    if (view.retention && !drawn) {
      const table = retentionTable(view).querySelector('table');
      const [head, ...lines] = table.rows;
      const steps = Math.min(GRID.steps, head.cells.length - 2);
      const [first, second] = [150, 90];
      const wide = (inner - first - second) / steps;
      const seen = (cell) => [...cell.childNodes].filter((node) => !node.classList?.contains('sr-only')).map((node) => node.textContent).join('');
      const middle = (n) => PAD + first + second + wide * (n + 0.5);
      y += 14;
      write(seen(head.cells[0]), PAD, 13, { color: '--granit' });
      write(seen(head.cells[1]), PAD + first + second - 14, 13, { color: '--granit', anchor: 'end' });
      for (let n = 0; n < steps; n += 1) write(wrap(seen(head.cells[n + 2]), wide - 2, 12, 400, 1)[0], middle(n), 12, { color: '--granit', anchor: 'middle' });
      y += 10;
      for (const line of lines.slice(0, GRID.rows)) {
        const strong = line.classList.contains('mean-row') ? 700 : 400;
        const top = y;
        for (let n = 0; n < steps; n += 1) {
          const cell = line.cells[n + 2];
          if (!cell || cell.classList.contains('pending')) continue;
          const running = cell.classList.contains('running');
          const box = { x: middle(n) - wide / 2 + 1.5, y: top, width: wide - 3, height: 27, rx: 4 };
          if (running) root.append(svg('rect', { ...box, fill: 'none', stroke: ink('--schiste') }));
          else root.append(svg('rect', { ...box, fill: ink('--neve') }), svg('rect', { ...box, fill: ink('--serie'), 'fill-opacity': Number.parseFloat(cell.style.getPropertyValue('--fond')) / 100 || 0 }));
          y = top + 18;
          write(seen(cell), middle(n), Math.min(13, wide / 3.4), { weight: strong, anchor: 'middle', color: running ? '--granit' : '--encre' });
        }
        y = top + 18;
        write(wrap(seen(line.cells[0]), first - 10, 13, 600, 1)[0], PAD, 13, { weight: 600 });
        write(seen(line.cells[1]), PAD + first + second - 14, 13, { weight: strong, anchor: 'end' });
        y = top + (strong === 700 ? 36 : 30);
      }
      if (lines.length > GRID.rows || head.cells.length - 2 > steps) { y += 14; write('La suite est dans le fichier CSV.', PAD, 13, { color: '--granit' }); }
    } else if (view.form?.week) {
      const { week } = view.form;
      const [first, last] = [54, 66];
      const wide = (inner - first - last) / 24;
      const middle = (hour) => PAD + first + wide * (hour + 0.5);
      const fit = (text, size) => Math.min(size, (size * (wide - 3)) / widthOf(text, size));
      const told = (value) => (value === null ? '—' : hourNumber(value));
      y += 12;
      for (let hour = 0; hour < 24; hour += 1) write(String(hour), middle(hour), 12, { color: '--granit', anchor: 'middle' });
      write(week.average ? 'Moyenne' : 'Total', WIDTH - PAD, 12, { color: '--granit', anchor: 'end' });
      y += 8;
      week.cells.forEach((row, day) => {
        const top = y;
        row.forEach((value, hour) => {
          if (value === null) return;
          const box = { x: middle(hour) - wide / 2 + 1, y: top, width: wide - 2, height: 34, rx: 4 };
          root.append(svg('rect', { ...box, fill: ink('--neve') }), svg('rect', { ...box, fill: ink('--serie'), 'fill-opacity': shade(value, week.max) / 100 }));
          y = top + 22;
          if (value) write(told(value), middle(hour), fit(told(value), 12), { anchor: 'middle' });
        });
        y = top + 22;
        write(SHORT_DAYS[day], PAD, 13, { weight: 600 });
        write(told(week.days[day]), WIDTH - PAD, 13, { weight: 600, anchor: 'end' });
        y = top + 36;
      });
      y += 16;
      week.hours.forEach((value, hour) => write(told(value), middle(hour), fit(told(value), 12), { color: '--granit', anchor: 'middle' }));
      if (!week.average) write(told(week.total), WIDTH - PAD, 13, { weight: 700, anchor: 'end' });
      y += 6;
    } else if (view.paths) {
      const layout = flowLayout(view.paths, inner, PLOT + 40);
      const { defs, drawn: bands, bars } = flowShapes(layout, ink);
      const top = y;
      const wide = layout.pitch - 26;
      root.append(svg('g', { transform: `translate(${PAD} ${top})` }, defs, ...bands.map(({ el }) => el), ...bars));
      view.paths.nodes.forEach((_, level) => { y = top + 13; write(wrap(levelName(view, level), wide, 12, 400, 1)[0], PAD + level * layout.pitch, 12, { color: '--granit' }); });
      for (const one of layout.boxes) {
        const { two, top: above } = labelOf(one);
        const [x, n] = [PAD + one.x + 15, view.answer.rounded && !one.node.count ? 'moins de 5' : nf.format(one.node.count)];
        const name = wrap(one.node.name, two ? wide : wide - widthOf(n, 12) - 6, 12, 600, 1)[0];
        y = top + above + (two ? 14 : 16);
        write(name, x, 12, { weight: 600 });
        if (two) { y += 17; write(n, x, 12); } else write(n, x + widthOf(name, 12, 600) + 6, 12);
      }
      y = top + layout.height;
      let x = PAD;
      for (const [side, text] of cutKeys(layout)) {
        const [near, far] = side === 'out' ? ['0', '1'] : ['1', '0'];
        root.append(svg('linearGradient', { id: `cle-${side}`, x1: near, x2: far }, svg('stop', { offset: 0, 'stop-color': ink('--terre'), 'stop-opacity': 0.6 }), svg('stop', { offset: 1, 'stop-color': ink('--terre'), 'stop-opacity': 0 })),
          svg('rect', { x, y, width: 22, height: 11, fill: `url(#cle-${side})` }));
        y += 10;
        write(text, x + 30, 13, { color: '--granit' });
        y -= 10;
        x += widthOf(text, 13) + 60;
      }
      y += 10;
    } else if (big || !drawn) {
      // Un chiffre par série, côte à côte : ceux de l'écran, ou ceux qui accompagnent un tableau.
      const cells = [...(big ? drawn : figures(view, { large: true })).querySelectorAll('dt')];
      const across = Math.min(3, cells.length);
      cells.forEach((cell, i) => {
        const x = PAD + (i % across) * (inner / across);
        const above = y;
        const [value, delta] = cell.nextElementSibling.children;
        y += 16; write(wrap(cell.textContent, inner / across - 20, 15, 400, 1)[0], x, 15, { color: '--granit' });
        y += 44; write(value.textContent, x, 40, { weight: 800 });
        if (delta) { y += 20; write(delta.textContent, x, 14, { weight: 600, color: delta.classList.contains('up') ? '--lichen' : delta.classList.contains('down') ? '--prune' : '--granit' }); }
        y = i % across === across - 1 || i === cells.length - 1 ? above + 104 : above;
      });
    } else if (drawn.classList.contains('etapes')) {
      const { funnel: { names, whole, values, unit, say: told, rate } } = view;
      const rows = values.filter((row) => row.color !== null);
      const say = (row, i) => `${told(row.reached[i])}${i ? ` · ${rate(row.reached[i], row.reached[0])}` : rows.length ? '' : ` ${unit[row.reached[i] > 1 || (view.answer.rounded && !row.reached[i]) ? 1 : 0]}`}`;
      names.forEach((name, i) => {
        y += 18;
        write(wrap(`${i + 1}. ${name}`, inner - 200, 15, 700, 1)[0], PAD, 15, { weight: 700 });
        write(say(whole, i), WIDTH - PAD, 15, { weight: 700, anchor: 'end' });
        y += 10;
        for (const row of rows.length ? rows : [whole]) {
          const [x, wide, high] = rows.length ? [PAD + 190, inner - 330, 14] : [PAD, inner, 24];
          const reached = (rank) => (row.reached[0] ? row.reached[rank] / row.reached[0] : 0) * wide;
          root.append(svg('rect', { x, y, width: wide, height: high, rx: 4, fill: ink('--neve') }));
          if (i) root.append(svg('rect', { x, y, width: reached(i - 1), height: high, rx: 4, fill: ink('--terre'), 'fill-opacity': 0.22 }));
          root.append(svg('rect', { x, y, width: Math.max(row.reached[i] ? 2 : 0, reached(i)), height: high, rx: 4, fill: ink(rows.length ? `--c${row.color}` : '--serie') }));
          if (rows.length) {
            y += 12;
            write(wrap(row.name, 180, 13, 400, 1)[0], PAD, 13);
            write(say(row, i), WIDTH - PAD, 13, { anchor: 'end' });
            y -= 12;
          }
          y += high + (rows.length ? 6 : 0);
        }
        y += 12;
      });
    } else if (ranking) {
      for (const row of drawn.querySelectorAll('.row')) {
        const color = ink(`--${[...row.classList].find((one) => /^c\d$/.test(one))}`);
        const part = Number.parseFloat(row.style.getPropertyValue('--part')) / 100;
        root.append(svg('rect', { x: PAD, y, width: inner, height: 30, rx: 5, fill: ink('--neve') }), svg('rect', { x: PAD, y, width: part ? Math.max(2, inner * part) : 0, height: 30, rx: 5, fill: color, 'fill-opacity': 0.28 }));
        y += 20;
        write(wrap(row.querySelector('.name').textContent, inner - 180, 14, 600, 1)[0], PAD + 10, 14, { weight: 600 });
        write(row.querySelector('.num').textContent, WIDTH - PAD - 10, 14, { weight: 700, anchor: 'end' });
        y += 16;
      }
    } else {
      host.append(drawn);
      const plot = await ready(host);
      const keys = [...drawn.querySelectorAll('.key')];
      const shares = drawn.classList.contains('shares');
      const map = drawn.classList.contains('world');
      const copy = plot.cloneNode(true);
      const from = [plot, ...plot.querySelectorAll('*')];
      [copy, ...copy.querySelectorAll('*')].forEach((el, i) => {
        const style = getComputedStyle(from[i]);
        for (const key of STYLES) { const value = style.getPropertyValue(key); if (value && value !== 'none' && value !== 'normal') el.setAttribute(key, value); else if (key === 'fill') el.setAttribute('fill', 'none'); }
        el.removeAttribute('class');
      });
      const swatch = (key, x) => {
        const before = key.classList.contains('before');
        const color = before ? ink('--granit') : ink(`--${[...key.classList].find((one) => /^c\d$/.test(one))}`);
        root.append(before ? svg('line', { x1: x, x2: x + 16, y1: y - 5, y2: y - 5, stroke: color, 'stroke-width': 2, 'stroke-dasharray': '4 3' }) : svg('rect', { x, y: y - 10, width: 11, height: 11, rx: 3, fill: color }));
      };
      if (map) {
        const [, , wide, high] = plot.getAttribute('viewBox').split(' ').map(Number);
        const tall = (inner * high) / wide;
        // Ces traits gardent leur épaisseur, que l'image double : elle les écrit doubles.
        for (const el of copy.querySelectorAll('[stroke-width]')) el.setAttribute('stroke-width', `${Number.parseFloat(el.getAttribute('stroke-width')) * SCALE}px`);
        for (const [key, value] of Object.entries({ x: PAD, y, width: inner, height: tall })) copy.setAttribute(key, value);
        root.append(copy);
        y += tall + 26;
        let x = PAD;
        for (const level of drawn.querySelectorAll('.levels li')) {
          const size = widthOf(level.textContent, 13) + 44;
          if (x > PAD && x + size > WIDTH - PAD) { x = PAD; y += 20; }
          root.append(svg('rect', { x, y: y - 10, width: 16, height: 11, rx: 3, fill: getComputedStyle(level.firstChild).backgroundColor }));
          write(level.textContent, x + 23, 13);
          x += size;
        }
      } else if (shares) {
        const above = y;
        for (const [key, value] of Object.entries({ x: PAD, y, width: 280, height: 280 })) copy.setAttribute(key, value);
        root.append(copy);
        const x = PAD + 330;
        for (const key of keys) {
          const line = key.closest('li');
          y += 22;
          swatch(key, x);
          write(wrap(key.textContent, 300, 15, 400, 1)[0], x + 22, 15);
          write(line.querySelector('strong').textContent, WIDTH - PAD - 80, 15, { weight: 700, anchor: 'end' });
          write(line.querySelector('.pct').textContent, WIDTH - PAD, 15, { color: '--granit', anchor: 'end' });
          y += 8;
        }
        y = Math.max(y, above + 280);
      } else {
        let x = PAD;
        if (keys.length) y += 12;
        for (const key of keys) {
          const text = wrap(key.textContent, 300, 13, 400, 1)[0];
          const size = widthOf(text, 13) + 44;
          if (x > PAD && x + size > WIDTH - PAD) { x = PAD; y += 20; }
          swatch(key, x);
          write(text, x + 22, 13);
          x += size;
        }
        if (keys.length) y += 14;
        const wide = Number(plot.getAttribute('width'));
        for (const [key, value] of Object.entries({ x: PAD, y, width: inner, height: (PLOT * inner) / wide })) copy.setAttribute(key, value);
        root.append(copy);
        y += (PLOT * inner) / wide;
      }
    }
    if (geoip && showsPlaces(view.draft)) { y += 26; write(placesSaid(geoip), PAD, 12, { color: '--granit' }); }
    y += PAD;
    const height = Math.ceil(y);
    for (const [key, value] of Object.entries({ viewBox: `0 0 ${WIDTH} ${height}`, width: WIDTH * SCALE, height: height * SCALE })) root.setAttribute(key, value);
    root.prepend(svg('rect', { width: WIDTH, height, fill: ink('--surface') }));

    const image = new Image();
    image.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(new XMLSerializer().serializeToString(root))}`;
    await image.decode();
    const canvas = h('canvas', { width: WIDTH * SCALE, height: height * SCALE });
    canvas.getContext('2d').drawImage(image, 0, 0);
    const blob = await new Promise((resolve) => { canvas.toBlob(resolve, 'image/png'); });
    if (!blob) throw new Error('L’image n’a pas pu être faite.');
    save(`${file}.png`, blob);
  } finally { host.remove(); }
}
