// Pays, région et ville d'une visite, quand un import les donne (docs/localisation.md) : rapports, analyses, fiche, archives,
// partage ; et la carte qui les montre. La base de localisation du serveur a ses essais dans tests/serie/localisation.test.mjs.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { drawnAs, notes, viewOf } from '../web/answer.js';
import { levelText, levels, placesSaid } from '../web/carte.js';
import { mappable, showsPlaces } from '../web/definition.js';
import { countries, displayLabel } from '../web/labels.js';
import { API, BASE, BROWSER, call, dayIn, importEvents, login, newProject } from './helpers.mjs';

const CLI = process.env.SYNALYSE_TEST_CLI;
const ago = (n) => dayIn('UTC', new Date(Date.now() - n * 86_400_000));
const plain = (text) => text.replace(/[\u00a0\u202f]/g, ' ');

let cookie; let site;
const at = (project, path) => `${API}/projects/${project.id}/${path}`;
const here = (path) => at(site, path);
async function ok(method, path, body) {
  const res = await call(method, path, { cookie, body });
  assert.equal(res.status, 200, `${method} ${path} ${JSON.stringify(res.body)}`);
  return res.body;
}
const span = `from=${ago(6)}&to=${ago(1)}`;
const rows = async (dim, more = '', project = site) => (await ok('GET', at(project, `stats/breakdown?dim=${dim}&${span}${more}`))).rows.map((row) => [row.label, row.sessions]);
const trend = async (more) => ok('POST', here('insights/preview'), { kind: 'trends', period: { from: ago(6), to: ago(1) }, series: [{ math: 'sessions' }], ...more });

/** Visites d'un jour, chacune d'un visiteur : lieu donné, et tel qu'il doit se lire. */
const PLACES = [
  [{ country: 'fr', region: ' Nouvelle-Aquitaine ', city: 'Pau' }, 'FR', 'Nouvelle-Aquitaine, FR', 'Pau, FR'],
  [{ country: 'FR', region: 'Nouvelle-Aquitaine', city: 'Bayonne' }, 'FR', 'Nouvelle-Aquitaine, FR', 'Bayonne, FR'],
  [{ country: 'US', region: 'District of Columbia', city: 'Washington, D.C.' }, 'US', 'District of Columbia, US', 'Washington, D.C., US'],
  [{ country: 'ES', city: 'Valencia' }, 'ES', '', 'Valencia, ES'],
  [{ country: 'VE', city: 'Valencia' }, 'VE', '', 'Valencia, VE'],
  [{ country: 'xx', region: 'Nulle part', city: 'Rien' }, '', '', ''],
  [{ country: 'France', city: 'Pau' }, '', '', ''],
  [{ region: 'Bretagne', city: 'Brest' }, '', '', ''],
  [{}, '', '', ''],
];
const tally = (labels) => Object.entries(labels.reduce((all, one) => ({ ...all, [one]: (all[one] ?? 0) + 1 }), {})).toSorted();
const visits = (day, first = 0) => PLACES.map(([place], i) => ({ ts: Date.parse(`${day}T10:00:00Z`) + i * 1000, user: `u${first + i}`, visitor: `v${first + i}`, ua: BROWSER, u: 'https://demo.test/', ...place }));

before(async () => {
  cookie = await login();
  site = await newProject(cookie, { timezone: 'UTC' });
  const events = visits(ago(2));
  // La visite de Pau continue ailleurs : elle garde le lieu de son début.
  events.push({ ...events[0], ts: events[0].ts + 60_000, u: 'https://demo.test/tarifs', country: 'BE', city: 'Namur' });
  assert.equal((await importEvents({ cookie }, site.id, events)).body.rejected, 0);
});

test('un lieu importé se range par pays, région et ville, chacun avec le code de son pays', async () => {
  for (const [dim, n] of [['country', 1], ['region', 2], ['city', 3]]) assert.deepEqual((await rows(dim)).toSorted(), tally(PLACES.map((one) => one[n])), dim);
  // Chaque ligne d'une répartition se retrouve par son filtre, « inconnu » compris.
  for (const dim of ['country', 'region', 'city']) {
    for (const [label, sessions] of await rows(dim)) assert.deepEqual(await rows(dim, `&${dim}=${encodeURIComponent(label)}`), [[label, sessions]], `${dim} ${label}`);
  }
  assert.deepEqual(await rows('page', '&country=be'), [], 'le lieu d’une visite est celui de son début');
  const [pau] = (await ok('GET', here('visitors?q=u0'))).visitors;
  const [visit] = (await ok('GET', here(`visitors/${pau.id}`))).recent_sessions;
  const exported = await (await fetch(`${BASE}${here(`visitors/${pau.id}/export`)}`, { headers: { cookie } })).text();
  const kept = exported.trim().split('\n').map((line) => JSON.parse(line)).find((line) => line.type === 'session');
  for (const place of [visit, kept]) assert.deepEqual([place.country, place.region, place.city], ['FR', 'Nouvelle-Aquitaine', 'Pau']);
});

test('une analyse lit les lieux : condition, répartition, valeurs proposées', async () => {
  const by = (key) => ({ breakdown: { by: [{ on: 'session', key }], limit: 50 } });
  const where = (key, op, values) => ({ where: { groups: [{ filters: [{ on: 'session', key, op, values }] }] } });
  for (const [key, n] of [['country', 1], ['region', 2], ['city', 3]]) {
    const { lines } = await trend(by(key));
    assert.deepEqual(lines.map((line) => [line.labels[0], line.total]).toSorted(), tally(PLACES.map((one) => one[n])), key);
    const { values } = await ok('GET', here(`insights/catalog/values?on=session&key=${key}`));
    assert.deepEqual(values.map((one) => one.value).filter(Boolean).toSorted(), [...new Set(PLACES.map((one) => one[n]).filter(Boolean))].toSorted());
  }
  for (const [filter, total] of [
    [where('country', 'is', ['fr']), 2], [where('country', 'is_not', ['FR', 'ES']), 6], [where('country', 'not_set', []), 4], [where('country', 'is', ['']), 4], [where('country', 'is', ['FR', '']), 6],
    [where('city', 'is', ['Valencia, ES']), 1], [where('city', 'contains', ['valencia']), 2], [where('region', 'set', []), 3],
  ]) assert.equal((await trend(filter)).lines[0].total, total, JSON.stringify(filter));
  const refused = await call('POST', here('insights/preview'), { cookie, body: { kind: 'trends', series: [{}], ...where('country', 'is', ['France']) } });
  assert.deepEqual([refused.status, /deux lettres/.test(refused.body.error.message)], [400, true]);
});

test('sans bandeau, un lieu importé n\'est ni gardé, ni montré', async () => {
  const exempt = await newProject(cookie, { timezone: 'UTC', exempt: true });
  assert.equal((await importEvents({ cookie }, exempt.id, visits(ago(2)))).body.rejected, 0);
  for (const dim of ['country', 'region', 'city']) assert.equal((await call('GET', at(exempt, `stats/breakdown?dim=${dim}&${span}`), { cookie })).status, 403);
  await ok('PATCH', `${API}/projects/${exempt.id}`, { exempt_mode: false });
  for (const dim of ['country', 'region', 'city']) assert.deepEqual(await rows(dim, '', exempt), [['', PLACES.length]], dim);
});

test('une journée archivée garde un compte par lieu', { skip: CLI ? false : 'SYNALYSE_TEST_CLI requis' }, async () => {
  const old = await newProject(cookie, { timezone: 'UTC' });
  assert.equal((await importEvents({ cookie }, old.id, [...visits(ago(5)), ...visits(ago(1), 100)])).body.rejected, 0);
  const before = await Promise.all(['country', 'region', 'city'].map((dim) => rows(dim, '', old)));
  await ok('PATCH', `${API}/projects/${old.id}`, { audience_retention_days: 2 });
  await promisify(execFile)(CLI, [process.env.SYNALYSE_TEST_CLI_PREFIX, 'jobs', 'run', '--now', '--project', String(old.id), 'retention'].filter(Boolean));
  assert.equal((await ok('GET', at(old, `stats/summary?${span}`))).archived_days, 1);
  const after = await Promise.all(['country', 'region', 'city'].map((dim) => rows(dim, '', old)));
  assert.deepEqual(after.map((one) => one.toSorted()), before.map((one) => one.toSorted()));
});

test('un lien de partage montre les pays ; une région ou une ville attend un accord', async () => {
  const save = async (key) => (await ok('POST', here('insights'), { name: `Par ${key}`, query: { kind: 'trends', period: { from: ago(6), to: ago(1) }, series: [{ math: 'sessions' }], breakdown: { by: [{ on: 'session', key }] } } })).id;
  for (const [key, open] of [['country', true], ['region', false], ['city', false]]) {
    const { share } = await ok('POST', here('shares'), { insight_id: await save(key), locked: false });
    assert.equal(share.sensitive.length, open ? 0 : 1, key);
    const page = async () => (await call('GET', `${API}/shared/${share.token}`)).body.board;
    assert.equal((await page()).groups[0].tiles[0].closed, !open, key);
    // La licence de la base demande qu'on la nomme : la page dit laquelle, ou null sans base.
    assert.ok('geoip' in await page());
    if (!open) {
      await ok('PUT', here(`shares/${share.id}/approvals/${share.sensitive[0].seal}`));
      assert.equal((await page()).groups[0].tiles[0].closed, false, key);
    }
  }
});

// ——— La carte, sans navigateur ———

test('les classes d\'une carte ont des bornes rondes, et rangent toute valeur', () => {
  assert.deepEqual(levels([]), []);
  assert.deepEqual(levels([0, -3]), []);
  assert.deepEqual(levels([7]), [5]);
  assert.deepEqual(levels([1, 2, 3]), [1, 2]);
  assert.deepEqual(levels([1, 40]), [1, 2, 5, 10, 20]);
  assert.deepEqual(levels([1, 400]), [1, 10, 100]);
  assert.deepEqual(levels([3, 12_000]), [1, 10, 100, 1000, 10_000]);
  assert.deepEqual(levels([0.02, 0.4]), [0.02, 0.05, 0.1, 0.2]);
  let seed = 7;
  const draw = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
  for (let i = 0; i < 2000; i += 1) {
    const values = Array.from({ length: 1 + Math.floor(draw() * 40) }, () => Number((10 ** (draw() * 9 - 2)).toPrecision(3)));
    const bounds = levels(values);
    assert.ok(bounds.length >= 1 && bounds.length <= 5, `${bounds}`);
    assert.ok(bounds.every((bound, n) => n === 0 || bound > bounds[n - 1]), `${bounds}`);
    assert.ok(bounds[0] <= Math.min(...values) && bounds.at(-1) <= Math.max(...values), `${values} ${bounds}`);
  }
});

test('une classe se dit en toutes lettres', () => {
  const said = (from, next, more) => plain(levelText(from, next, more));
  assert.deepEqual([said(1, 2), said(2, 5), said(1000, 3000), said(50)], ['1', '2 à 4', '1 000 à 2 999', '50 ou plus']);
  assert.equal(said(0.5, 1, { whole: false }), '0,5 à 1');
});

test('la base est nommée, avec son adresse si on la connaît', () => {
  const said = (base) => plain(placesSaid(base));
  assert.match(said({ name: 'DB-IP', url: 'https://db-ip.com' }), /avec la base DB-IP \(db-ip\.com\)\.$/);
  assert.match(said({ name: 'Maison-City', url: null }), /avec la base Maison-City\.$/);
});

test('un lieu se lit en français, avec son pays', () => {
  const said = (dim, label) => plain(displayLabel(dim, label));
  assert.deepEqual(['FR', 'XK', 'QQ', ''].map((code) => said('country', code)), ['France', 'Kosovo', 'QQ', 'Pays inconnu']);
  assert.deepEqual([said('city', 'Pau, FR'), said('city', 'Washington, D.C., US'), said('region', ''), said('city', '')], ['Pau (France)', 'Washington, D.C. (États-Unis)', 'Région inconnue', 'Ville inconnue']);
  const all = countries();
  assert.ok(all.length > 240 && all.every(([code, name]) => /^[A-Z]{2}$/.test(code) && name !== code), 'chaque code a son nom');
  assert.equal(new Set(all.map(([, name]) => name)).size, all.length, 'aucun nom en double');
});

test('une carte ne montre qu\'une série, et dit ce qu\'elle laisse', () => {
  const by = (key, on = 'session') => ({ on, key });
  const draft = (more = {}) => ({ kind: 'trends', shape: 'series', by: [by('country')], formulas: [], groups: [], compare: '', look: { chart: 'map', format: 'number', targets: [] },
    series: ['A', 'B'].map((id) => ({ id, what: 'site', math: 'sessions', events: [], filters: [], label: '' })), ...more });
  const line = (id, label, total, more = {}) => ({ id, labels: [label], values: [total], total, rest: false, adds: true, estimated: false, previous: null, ...more });
  const reply = (lines) => ({ kind: 'trends', from: '2026-12-01', to: '2026-12-01', interval: 'day', axis: ['2026-12-01'], incomplete: [], compared: null, unread: [], rounded: false, measured_from: '2026-01-01', detail_from: null, computed_at: '2026-12-02T10:00:00Z', lines });

  assert.deepEqual([draft(), draft({ by: [by('city')] }), draft({ by: [by('country'), by('device')] }), draft({ by: [by('country', 'event')] }), draft({ shape: 'hours' }), draft({ kind: 'funnel' })].map(mappable), [true, false, false, false, false, false]);
  assert.deepEqual([draft(), draft({ by: [by('device'), by('region')] }), draft({ by: [by('city', 'person')] }), draft({ by: [] })].map(showsPlaces), [true, true, false, false]);

  const view = viewOf(reply([line('A', 'FR', 12), line('B', 'FR', 3), line('A', 'BE', 2), line('B', 'BE', 1), line('A', '', 4), line('A', '', 9, { rest: true, labels: [] })]), draft(), []);
  assert.equal(drawnAs(view), 'map');
  assert.ok(view.main.every((one) => one.color === null), 'un pays se reconnaît à sa place');
  assert.deepEqual(notes(view).map(plain).filter((text) => /carte/.test(text)), ['La carte ne montre que la première série ; les autres sont dans le tableau.', 'La carte montre les 2 premiers pays ; les autres sont réunis dans le tableau.']);
  assert.ok(notes(view, false).every((text) => !text.includes('tableau')), 'une tuile n’a pas de tableau');
  assert.ok(notes(viewOf(reply([line('A', '', 4)]), draft(), [])).some((text) => /pays connu/.test(plain(text))));
  const map = (lines) => notes(viewOf(reply(lines), draft(), [])).map(plain).filter((text) => /carte|pays connu/.test(text));
  const rest = (id, total) => line(id, '', total, { rest: true, labels: [] });
  assert.deepEqual(map([line('A', 'FR', 12), rest('A', 5)]), ['La carte montre le premier pays ; les autres sont réunis dans le tableau.']);
  assert.deepEqual(map([line('A', '', 12), rest('A', 5)]), ['Aucun de ces nombres n’a de pays connu : montrez plus de valeurs pour voir les autres.']);
  assert.deepEqual(map([line('A', 'FR', 12), rest('A', 0), line('B', 'FR', 1), rest('B', 3)]), ['La carte ne montre que la première série ; les autres sont dans le tableau.']);
  const other = viewOf(reply([line('A', 'Pau, FR', 4)]), draft({ by: [by('city')] }), []);
  assert.equal(drawnAs(other), 'totals');
  assert.ok(notes(other).some((text) => /répartition par pays/.test(plain(text))));
});
