// Image d'un graphique, à coller dans un document. Elle se dessine depuis la réponse, toujours à la même largeur et
// en clair : ni l'écran, ni son thème, ni ce qu'on y a masqué n'y changent rien.

import { briefText, chartOf, figures, legendText } from './answer.js';
import { cut, h, save, svg } from './ui.js';

const WIDTH = 960;
const PLOT = 380;
const PAD = 32;
/** Deux points par point : lisible une fois agrandie, ou imprimée. */
const SCALE = 2;
const FONT = 'Manrope, system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif';
/** Ce que la feuille de style donne aux traits : une image n'en a pas, il faut l'écrire sur chacun. */
const STYLES = ['fill', 'fill-opacity', 'fill-rule', 'stroke', 'stroke-width', 'stroke-dasharray', 'stroke-linecap', 'stroke-linejoin', 'opacity', 'font-size', 'font-weight', 'paint-order', 'visibility'];

const ruler = document.createElement('canvas').getContext('2d');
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

/** Enregistre l'image de ce que montre `view`, sous le nom `name`. `site` : son site, `file` : le nom du fichier. */
export async function saveImage(view, { name, site, file }) {
  const host = h('div', { class: 'paper', 'aria-hidden': 'true' });
  host.inert = true;
  document.body.append(host);
  try {
    const paper = getComputedStyle(host);
    const ink = (key) => paper.getPropertyValue(key).trim();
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
    for (const line of wrap([site, about].filter(Boolean).join('. '), inner, 14, 400)) { y += 15; write(line, PAD, 14, { color: '--granit' }); y += 5; }
    y += 16;

    const ranking = drawn?.classList.contains('ranking');
    if (big || !drawn) {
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
    } else if (ranking) {
      for (const row of drawn.querySelectorAll('.row')) {
        const color = ink(`--${[...row.classList].find((one) => /^c\d$/.test(one))}`);
        const part = Number.parseFloat(row.style.getPropertyValue('--part')) / 100;
        root.append(svg('rect', { x: PAD, y, width: inner, height: 30, rx: 5, fill: ink('--neve') }), svg('rect', { x: PAD, y, width: Math.max(2, inner * part), height: 30, rx: 5, fill: color, 'fill-opacity': 0.28 }));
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
      if (shares) {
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
