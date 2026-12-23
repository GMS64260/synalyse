#!/usr/bin/env node
// Fabrique web/monde.js, les contours des pays de la carte du monde, d'après Natural Earth (domaine public,
// https://www.naturalearthdata.com). Deux fichiers GeoJSON sont à donner :
//   bin/monde.mjs ne_110m_admin_0_countries.geojson ne_10m_admin_0_map_subunits.geojson
// Le premier donne les contours ; le second, la place des pays trop petits pour en avoir un, montrés par un point, ou un contour
// visible seulement de près.
// Projection Equal Earth, qui garde les surfaces (Šavrič, Patterson et Jenny, 2018).

import { readFileSync, writeFileSync } from 'node:fs';

const [countries, subunits] = process.argv.slice(2, 4).map((path) => JSON.parse(readFileSync(path, 'utf8')).features);
if (!subunits) throw new Error('deux fichiers attendus : voir en tête de ce script');

const WIDTH = 10_000;
const [NORTH, SOUTH] = [84, -56];
const RAD = Math.PI / 180;
const M = Math.sqrt(3) / 2;
const [A1, A2, A3, A4] = [1.340264, -0.081106, 0.000893, 0.003796];

function project([lon, lat]) {
  const t = Math.asin(M * Math.sin(lat * RAD));
  const [t2, t6] = [t ** 2, t ** 6];
  return [(lon * RAD * Math.cos(t)) / (M * (A1 + 3 * A2 * t2 + t6 * (7 * A3 + 9 * A4 * t2))), t * (A1 + A2 * t2 + t6 * (A3 + A4 * t2))];
}
const edge = project([180, 0])[0];
const scale = WIDTH / (2 * edge);
const top = project([0, NORTH])[1];
const place = (point) => { const [x, y] = project(point); return [Math.round((x + edge) * scale), Math.round((top - y) * scale)]; };
const height = place([0, SOUTH])[1];

/** Un contour, en pas relatifs ; les points confondus une fois arrondis disparaissent. */
function trace(ring) {
  const points = ring.map(place).filter(([x, y], i, all) => !i || x !== all[i - 1][0] || y !== all[i - 1][1]);
  if (points.length < 4) return '';
  let at = points[0];
  const steps = points.slice(1, -1).map((point) => { const step = [point[0] - at[0], point[1] - at[1]]; at = point; return step; });
  return `M${points[0].join(' ')}l${steps.map(([x, y]) => `${x} ${y}`).join(' ')}z`.replaceAll(' -', '-');
}

// Territoires que Natural Earth ne rattache à aucun code.
const NAMED = { 'N. Cyprus': 'CY', Somaliland: 'SO' };
const shapes = {};
for (const { properties, geometry } of countries) {
  const code = NAMED[properties.NAME] ?? properties.ISO_A2_EH;
  if (code === 'AQ') continue;
  if (!/^[A-Z]{2}$/.test(code)) throw new Error(`${properties.NAME} : pas de code`);
  for (const [outline] of geometry.type === 'Polygon' ? [geometry.coordinates] : geometry.coordinates) {
    // La Guyane a son propre code, que ce fichier range dans la France.
    const own = code === 'FR' && outline[0][0] < -40 ? 'GF' : code;
    shapes[own] = (shapes[own] ?? '') + trace(outline);
  }
}
/** Côté d'un pays, en dix-millièmes de la carte, sous lequel son contour ne se voit pas sur le monde entier. */
const SMALL = 40;
const side = (d) => {
  let [x, y] = [0, 0];
  const [xs, ys] = [[], []];
  for (const [, move, pairs] of d.matchAll(/([Ml])([^Mlz]+)/g)) {
    const numbers = pairs.match(/-?\d+/g).map(Number);
    for (let i = 0; i < numbers.length; i += 2) {
      [x, y] = move === 'M' ? [numbers[i], numbers[i + 1]] : [x + numbers[i], y + numbers[i + 1]];
      xs.push(x); ys.push(y);
    }
  }
  return Math.max(Math.max(...xs) - Math.min(...xs), Math.max(...ys) - Math.min(...ys));
};
// Sainte-Hélène, que Natural Earth range sous plusieurs îles sans code.
const dots = { SH: place([-5.71, -15.96]) };
for (const { properties } of subunits) {
  const code = properties.ISO_A2_EH;
  const at = [properties.LABEL_X, properties.LABEL_Y];
  if (/^[A-Z]{2}$/.test(code) && code !== 'XD' && (!shapes[code] || side(shapes[code]) < SMALL) && !dots[code] && at[1] < NORTH && at[1] > SOUTH) dots[code] = place(at);
}

const sorted = (record) => Object.fromEntries(Object.entries(record).sort(([a], [b]) => (a < b ? -1 : 1)));
writeFileSync(new URL('../web/monde.js', import.meta.url), `// Fabriqué par bin/monde.mjs d'après Natural Earth (domaine public) : ne pas modifier à la main.
// Contours des pays, par code à deux lettres, en projection Equal Earth, et place des plus petits.
export const SIZE = [${WIDTH}, ${height}];
export const SHAPES = ${JSON.stringify(sorted(shapes)).replaceAll('","', '",\n"')};
export const DOTS = ${JSON.stringify(sorted(dots))};
`);
console.log(`${Object.keys(shapes).length} contours, ${Object.keys(dots).length} points`);
