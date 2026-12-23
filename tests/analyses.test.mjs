// Analyses (docs/analyses.md) : tendances, assiduité et cycle de vie, comparés à un calcul de référence fait
// ici sur le même jeu d'essai, et aux autres rapports du site ; analyses enregistrées et leurs droits.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import { generateVisits, siteDay, SITE } from '../dev/fixtures.mjs';
import { API, BROWSER, call, dayIn, importEvents, login, newProject, newToken } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI;
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';

const NOVEMBER = { from: '2026-11-01', to: '2026-11-30' };
const CART = 'Panier › Ajout';
const visits = generateVisits();
const pathOf = (url) => (url.slice(SITE.url.length) || '/').replace(/[?#].*$/, '');
const browserOf = (ua) => (ua.includes('Firefox') ? 'Firefox' : ua.includes('iPhone') ? 'Safari' : 'Chrome');
/** Montant d'un ajout au panier : parfois un texte à virgule, parfois rien qui se lise. */
const amountOf = (v) => (v.id % 11 === 0 ? 'sur devis' : v.id % 5 === 0 ? `${v.id % 90},5` : v.id % 90);
const numberOf = (amount) => (amount === 'sur devis' ? null : Number(String(amount).replace(',', '.')));

let cookie; let site;
const url = (project, path = '') => `${API}/projects/${project.id}/insights${path}`;
const preview = (project, query, { params = '', auth = { cookie } } = {}) =>
  call('POST', url(project, `/preview${params}`), { ...auth, body: { kind: 'trends', period: NOVEMBER, ...query } });

/** Réponse d'une définition que le serveur accepte. */
async function answer(project, query, options) {
  const res = await preview(project, query, options);
  assert.equal(res.status, 200, JSON.stringify(res.body));
  return res.body;
}

const addDays = (day, n) => new Date(Date.parse(`${day}T00:00:00Z`) + n * 86_400_000).toISOString().slice(0, 10);
const monday = (day) => addDays(day, -((new Date(`${day}T00:00:00Z`).getUTCDay() + 6) % 7));
const stepOf = { day: (day) => day, week: monday, month: (day) => `${day.slice(0, 7)}-01` };
/** Débuts des pas d'une période. */
function axis({ from, to }, interval) {
  const out = [];
  for (let day = from; day <= to; day = addDays(day, 1)) if (out.at(-1) !== stepOf[interval](day)) out.push(stepOf[interval](day));
  return out;
}

/** Jour où commence chaque visite, et le premier de la mesure. */
const dayOf = new Map(visits.map((v) => [v.id, siteDay(v.actions[0].ts)]));
const measured = [...dayOf.values()].sort()[0];
/** Courbe de référence : `count(liste)` sur les visites de chaque pas, rangées au jour où elles commencent. */
function curve(interval, count, { zero = 0, list = visits } = {}) {
  const known = new Set(axis({ from: measured, to: NOVEMBER.to }, 'day').map(stepOf[interval]));
  return {
    values: axis(NOVEMBER, interval).map((step) => {
      const mine = list.filter((v) => stepOf[interval](dayOf.get(v.id)) === step);
      return known.has(step) ? (mine.length ? count(mine) : zero) : null;
    }),
    total: count(list),
  };
}
const shape = (line) => ({ values: line.values, total: line.total });
const close = (actual, expected, message) => {
  const near = (a, b) => (a === null || b === null ? a === b : Math.abs(a - b) < 1e-6 * Math.max(1, Math.abs(b)));
  assert.ok(near(actual.total, expected.total) && actual.values.length === expected.values.length
    && actual.values.every((value, i) => near(value, expected.values[i])),
  `${message}\n${JSON.stringify(actual)}\n${JSON.stringify(expected)}`);
};

const hits = (wanted) => (list) => list.reduce((n, v) => n + v.actions.filter((a) => wanted(a, v)).length, 0);
const reached = (wanted) => (list) => list.filter((v) => v.actions.some((a) => wanted(a, v))).length;
const isCart = (a) => a.type === 'event';
const isPage = (path) => (a) => a.type === 'page' && pathOf(a.url) === path;

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  const events = visits.flatMap((v) => v.actions.map((a) => ({
    ts: a.ts * 1000, visitor: `v${v.id}`, ua: v.ua, u: a.url, r: v.referrer || undefined,
    ...(a.type === 'page' ? { ti: a.title } : { t: 'event', n: CART, p: { montant: amountOf(v), produit: a.n } }),
  })));
  for (let i = 0; i < events.length; i += 2000) {
    const res = await importEvents({ cookie }, site.id, events.slice(i, i + 2000));
    assert.equal(res.body.rejected, 0);
  }
});

test('chaque série donne le nombre de référence, à chaque pas', async () => {
  const series = [
    [{}, hits(() => true)],
    [{ math: 'sessions' }, (list) => list.length],
    [{ math: 'visitors' }, (list) => list.length],
    [{ events: ['$pageview'] }, hits((a) => a.type === 'page')],
    [{ events: [CART] }, hits(isCart)],
    [{ events: [CART], math: 'visitors' }, reached(isCart)],
    [{ events: [CART, '$pageview'], math: 'sessions' }, (list) => list.length],
    [{ page: '/panier' }, hits(isPage('/panier'))],
    [{ page: '/panier', math: 'sessions' }, reached(isPage('/panier'))],
  ];
  for (const interval of ['day', 'week', 'month']) {
    const body = await answer(site, { interval, series: series.map(([one]) => one) });
    assert.deepEqual(body.axis, axis(NOVEMBER, interval));
    assert.deepEqual(body.lines.map((line) => line.id), [...'ABCDEFGHI']);
    series.forEach(([one, count], i) => assert.deepEqual(shape(body.lines[i]), curve(interval, count), `${interval} ${JSON.stringify(one)}`));
  }
});

test('un calcul sur une propriété ne lit que ses nombres, et dit combien il en laisse', async () => {
  const amounts = (list) => list.flatMap((v) => v.actions.filter(isCart).map(() => numberOf(amountOf(v)))).filter((n) => n !== null).sort((a, b) => a - b);
  const centile = (p) => (list) => {
    const all = amounts(list);
    if (!all.length) return null;
    const at = p * (all.length - 1); const low = Math.floor(at);
    return all[low] + (all[Math.min(low + 1, all.length - 1)] - all[low]) * (at - low);
  };
  const sum = (list) => amounts(list).reduce((n, x) => n + x, 0);
  const maths = {
    avg: (list) => (amounts(list).length ? sum(list) / amounts(list).length : null),
    min: (list) => amounts(list)[0] ?? null, max: (list) => amounts(list).at(-1) ?? null,
    median: centile(0.5), p75: centile(0.75), p90: centile(0.9), p95: centile(0.95), p99: centile(0.99),
  };
  const property = { on: 'event', key: 'montant' };
  const body = await answer(site, { interval: 'day', series: Object.keys(maths).map((math) => ({ events: [CART], math, property })) });
  Object.values(maths).forEach((count, i) => close(body.lines[i], curve('day', count, { zero: null }), Object.keys(maths)[i]));
  const total = await answer(site, { interval: 'week', series: [{ events: [CART], math: 'sum', property }, { events: [CART], math: 'per_visitor' }] });
  close(total.lines[0], curve('week', sum), 'somme');
  close(total.lines[1], curve('week', (list) => hits(isCart)(list) / reached(isCart)(list) || null, { zero: null }), 'par visiteur');
  const unread = hits((a, v) => isCart(a) && numberOf(amountOf(v)) === null)(visits);
  assert.ok(unread > 0);
  assert.deepEqual(total.unread, [{ id: 'A', events: unread }]);
});

test('les conditions se combinent, sur la page, l\'événement et la visite', async () => {
  const on = (key, op, ...values) => ({ on: { path: 'page', title: 'page', browser: 'session', montant: 'event', produit: 'event' }[key], key, op, values });
  const amount = (v) => numberOf(amountOf(v));
  const cases = [
    [[on('path', 'starts_with', '/PRODUITS/')], (a) => pathOf(a.url).startsWith('/produits/')],
    [[on('path', 'ends_with', 'laine')], (a) => pathOf(a.url).endsWith('laine')],
    [[on('title', 'contains', 'produit')], (a) => a.type === 'page' && a.title.toLowerCase().includes('produit')],
    [[on('path', 'matches', '^/(panier|merci)$')], (a) => ['/panier', '/merci'].includes(pathOf(a.url))],
    [[on('path', 'is_not', '/', '/produits')], (a) => !['/', '/produits'].includes(pathOf(a.url))],
    [[on('montant', 'gte', '45')], (a, v) => isCart(a) && amount(v) !== null && amount(v) >= 45],
    [[on('montant', 'between', '10', '20,5')], (a, v) => isCart(a) && amount(v) !== null && amount(v) >= 10 && amount(v) <= 20.5],
    [[on('montant', 'not_set')], (a) => !isCart(a)],
    [[on('browser', 'is', 'Firefox'), on('produit', 'is', 'lampe-atelier')], (a, v) => browserOf(v.ua) === 'Firefox' && a.n === 'lampe-atelier'],
  ];
  const body = await answer(site, { interval: 'week', series: cases.map(([filters]) => ({ filters })) });
  cases.forEach(([filters, wanted], i) => assert.deepEqual(shape(body.lines[i]), curve('week', hits(wanted)), JSON.stringify(filters)));

  const [firefox, lamp, cart] = [on('browser', 'is', 'Firefox'), on('produit', 'is', 'lampe-atelier'), on('path', 'is', '/panier')];
  const mixed = async (where, wanted) => {
    const { lines: [line] } = await answer(site, { interval: 'month', series: [{}], where });
    assert.deepEqual(shape(line), curve('month', hits(wanted)), JSON.stringify(where));
  };
  await mixed({ groups: [{ match: 'any', filters: [firefox, lamp] }, { filters: [cart] }] },
    (a, v) => (browserOf(v.ua) === 'Firefox' || a.n === 'lampe-atelier') && pathOf(a.url) === '/panier');
  await mixed({ match: 'any', groups: [{ filters: [firefox, cart] }, { filters: [lamp] }] },
    (a, v) => (browserOf(v.ua) === 'Firefox' && pathOf(a.url) === '/panier') || a.n === 'lampe-atelier');
  // Les filtres de l'adresse s'ajoutent à ceux de la définition.
  const filtered = await answer(site, { interval: 'month', series: [{ events: [CART] }] }, { params: '?browser=Firefox' });
  assert.deepEqual(shape(filtered.lines[0]), curve('month', hits((a, v) => isCart(a) && browserOf(v.ua) === 'Firefox')));
});

test('une répartition montre les premières valeurs, le reste réuni, et les séries suivent la première', async () => {
  const by = { by: [{ on: 'session', key: 'browser' }], limit: 2 };
  const body = await answer(site, { interval: 'week', breakdown: by, series: [{ events: [CART] }, { math: 'sessions' }], formulas: [{ expr: 'A/B*100' }] });
  const ranked = ['Chrome', 'Safari', 'Firefox'].map((name) => [name, hits((a, v) => isCart(a) && browserOf(v.ua) === name)(visits)]).sort((a, b) => b[1] - a[1]);
  const shown = ranked.slice(0, 2).map(([name]) => [name]);
  assert.deepEqual(body.lines.map((line) => [line.id, line.labels, line.rest]), ['A', 'B', 'F1'].flatMap((id) => [...shown.map((labels) => [id, labels, false]), [id, [], true]]));
  const of = (name, count, zero) => curve('week', count, { zero, list: visits.filter((v) => (name ? browserOf(v.ua) === name : !shown.flat().includes(browserOf(v.ua)))) });
  [...shown.flat(), null].forEach((name, i) => {
    assert.deepEqual(shape(body.lines[i]), of(name, hits(isCart)), `paniers ${name}`);
    assert.deepEqual(shape(body.lines[i + 3]), of(name, (list) => list.length), `visites ${name}`);
    close(body.lines[i + 6], of(name, (list) => (hits(isCart)(list) / list.length) * 100, null), `taux ${name}`);
  });
  const two = await answer(site, { interval: 'month', series: [{ events: [CART] }], breakdown: { by: [{ on: 'event', key: 'produit' }, { on: 'session', key: 'device' }], limit: 50 } });
  assert.equal(two.lines.reduce((n, line) => n + line.total, 0), hits(isCart)(visits));
  assert.ok(two.lines.every((line) => line.labels.length === 2 && !line.rest));
});

test('une analyse dit la même chose que l\'audience et que les objectifs', async () => {
  const read = async (path) => (await call('GET', `${API}/projects/${site.id}/${path}`, { cookie })).body;
  const day = { from: '2026-11-04', to: '2026-11-18' };
  const range = `from=${day.from}&to=${day.to}`;
  const summary = await read(`stats/summary?${range}`);
  const whole = await answer(site, { period: day, interval: 'day', series: [{}, { math: 'visitors' }, { math: 'sessions' }, { events: ['$pageview'] }] });
  assert.deepEqual(whole.lines.map((line) => line.total), [summary.events, summary.visitors, summary.sessions, summary.pageviews]);
  ['events', 'visitors', 'sessions', 'pageviews'].forEach((key, i) => assert.deepEqual(
    whole.axis.map((at, rank) => [at, whole.lines[i].values[rank]]).filter(([, n]) => n > 0), summary.by_day.map((d) => [d.day, d[key]]), key));

  const goal = (await call('POST', `${API}/projects/${site.id}/goals`, { cookie, body: { name: 'Merci', kind: 'page', value: '/merci' } })).body;
  const [reference] = (await read(`goals/report?${range}`)).goals;
  const goals = await answer(site, { period: day, series: [{ goal: goal.id }, { goal: goal.id, math: 'sessions' }] });
  assert.deepEqual(goals.lines.map((line) => line.total), [reference.hits, reference.converted_sessions]);
  await call('DELETE', `${API}/projects/${site.id}/goals/${goal.id}`, { cookie });
  const gone = await preview(site, { period: day, series: [{}, { goal: goal.id }] });
  assert.equal(gone.status, 400);
  assert.match(gone.body.error.message, /Série B/);
});

test('une visite qui passe minuit compte tout entière le jour où elle commence', async () => {
  const project = await newProject(cookie, { timezone: 'Europe/Paris' });
  // De 23 h 50 à 0 h 10, heure de Paris.
  const events = [['/', '2026-10-06T21:50:00Z'], ['/suite', '2026-10-06T22:10:00Z']].map(([path, at]) => ({ visitor: 'v', ts: Date.parse(at), u: `https://demo.test${path}`, ua: BROWSER }));
  assert.equal((await importEvents({ cookie }, project.id, events)).body.accepted, 2);
  const period = { from: '2026-10-05', to: '2026-10-07' };
  const body = await answer(project, { period, interval: 'day', series: [{ page: '/suite' }, { events: ['$pageview'] }] });
  assert.deepEqual(body.lines.map((line) => line.values), [[null, 1, 0], [null, 2, 0]]);
  const hour = await answer(project, { period: { from: '2026-10-06', to: '2026-10-06' }, series: [{ page: '/suite' }] });
  assert.deepEqual([hour.interval, hour.axis.length, hour.axis[23], hour.lines[0].values[23]], ['hour', 24, '2026-10-06T23:00', 1]);
  assert.deepEqual(hour.lines[0].values.slice(0, 23), Array(23).fill(0), 'le premier jour mesuré est connu d\'un bout à l\'autre');
});

test('une heure à venir est inconnue, et une journée de changement d\'heure garde ses vingt-quatre places', async () => {
  const project = await newProject(cookie, { timezone: 'Europe/Paris' });
  const now = Date.now();
  await importEvents({ cookie }, project.id, [
    { visitor: 'a', ts: now - 1_000 }, { visitor: 'b', ts: Date.parse('2026-03-28T04:30:00Z') }, { visitor: 'c', ts: Date.parse('2026-03-29T03:30:00Z') },
  ].map((e) => ({ ...e, u: 'https://demo.test/', ua: BROWSER })));
  const today = await answer(project, { period: 'today', series: [{ math: 'sessions' }] });
  const hour = Number(new Intl.DateTimeFormat('en-GB', { hour: '2-digit', hourCycle: 'h23', timeZone: 'Europe/Paris' }).format(new Date(today.computed_at)));
  assert.deepEqual(today.lines[0].values.map((value) => value === null), today.axis.map((at) => Number(at.slice(11, 13)) > hour));
  assert.deepEqual([today.incomplete, today.lines[0].total], [[hour], 1]);
  // Le 29 mars 2026, il n'est jamais 2 h : cette heure n'a pas de valeur, et celles d'après restent en face des mêmes.
  const spring = await answer(project, { period: { from: '2026-03-29', to: '2026-03-29' }, interval: 'hour', compare: 'previous', series: [{ math: 'sessions' }] });
  assert.deepEqual([spring.axis.length, spring.axis[2], spring.compared.axis.length], [24, '2026-03-29T02:00', 24]);
  const [line] = spring.lines;
  assert.deepEqual([line.values[2], line.values[5], line.previous.values[5]], [null, 1, 1]);
});

/** Personnes reconnues et leurs jours de venue, en décembre 2025, dans un site neuf. */
async function people(days) {
  const project = await newProject(cookie, { timezone: 'UTC' });
  const events = Object.entries(days).flatMap(([user, list]) => list.map((day) => ({
    visitor: `v-${user}`, ...(user.startsWith('anonyme') ? {} : { user }), ts: Date.parse(`2025-12-${String(day).padStart(2, '0')}T10:00:00Z`), u: 'https://demo.test/', ua: BROWSER,
  })));
  assert.equal((await importEvents({ cookie }, project.id, events)).body.accepted, events.length);
  return project;
}

test('assiduité, cycle de vie et actifs glissants ne comptent que des personnes reconnues', async () => {
  const days = { ana: [1, 2, 3, 8, 9, 15], bo: [1, 3, 22], chloe: [8], dan: [2, 9, 16, 23], anonyme: [1, 2, 3] };
  const project = await people(days);
  const known = Object.entries(days).filter(([user]) => user !== 'anonyme').map(([, list]) => list);
  const period = { from: '2025-12-01', to: '2025-12-28' };
  const ask = (query) => answer(project, { period, ...query });

  const sticky = await ask({ kind: 'stickiness', series: [{}], interval: 'week' });
  assert.deepEqual(sticky.axis, ['1', '2', '3', '4']);
  const weeks = (list) => new Set(list.map((day) => Math.floor((day - 1) / 7)));
  assert.deepEqual(sticky.lines[0].values, [1, 2, 3, 4].map((n) => known.filter((list) => weeks(list).size === n).length));
  assert.equal(sticky.lines[0].total, 4);

  const cycle = await ask({ kind: 'lifecycle', series: [{}], interval: 'week' });
  const stage = Object.fromEntries(cycle.lines.map((line) => [line.id, line.values]));
  assert.deepEqual(stage, { new: [3, 1, 0, 0], returning: [0, 2, 2, 1], back: [0, 0, 0, 1], gone: [0, 1, 1, 1] });
  // Le total compte des personnes : trois fois fidèles ou partis, on ne l'est qu'une.
  assert.deepEqual(Object.fromEntries(cycle.lines.map((line) => [line.id, [line.total, line.adds]])), { new: [4, true], returning: [2, false], back: [1, false], gone: [3, false] });
  // Une période qui finit au milieu d'une semaine ne dit pas qui est parti cette semaine-là : elle n'est pas finie.
  const cut = await ask({ kind: 'lifecycle', series: [{}], interval: 'week', period: { from: '2025-12-01', to: '2025-12-17' } });
  assert.deepEqual([cut.incomplete, cut.lines.find((line) => line.id === 'gone').values], [[2], [0, 1, null]]);
  const active = [0, 1, 2, 3].map((week) => known.filter((list) => weeks(list).has(week)).length);
  active.forEach((n, i) => {
    assert.equal(stage.new[i] + stage.returning[i] + stage.back[i], n, `présents, semaine ${i}`);
    if (i) assert.equal(stage.returning[i] + stage.gone[i], active[i - 1], `présents la semaine d'avant, semaine ${i}`);
  });

  const rolling = await ask({ series: [{ math: 'active_7d' }], interval: 'day' });
  const expected = axis(period, 'day').map((_, i) => known.filter((list) => list.some((day) => day <= i + 1 && day > i + 1 - 7)).length);
  assert.deepEqual(rolling.lines[0].values, expected);
  assert.equal(rolling.lines[0].total, expected.at(-1));
  const weekly = await ask({ series: [{ math: 'active_7d' }], interval: 'week' });
  assert.deepEqual(weekly.lines[0].values, [6, 13, 20, 27].map((i) => expected[i]), 'une semaine vaut son dernier jour');
  // La mesure commence le 1er : un rapport à d'autres séries garde son total, même si la période commence avant.
  const share = await ask({ series: [{ math: 'active_7d' }, { math: 'sessions' }], formulas: [{ expr: 'A/B' }], interval: 'day', period: { from: '2025-11-20', to: '2025-12-28' } });
  assert.equal(share.lines[2].total, share.lines[0].total / share.lines[1].total);
  // Une fenêtre à moitié mesurée ne se compare pas : la hausse serait fausse. Mesurée en entier, si.
  const before = async (math) => (await ask({ series: [{ math }], interval: 'day', compare: 'previous', period: { from: '2025-12-15', to: '2025-12-28' } })).lines[0].previous.total;
  assert.deepEqual([await before('active_30d'), await before('active_7d')], [null, expected[13]]);
});

test('la période comparée répond pas à pas, et s\'arrête à la même heure si l\'autre court encore', async () => {
  const project = await newProject(cookie, { timezone: 'UTC' });
  const now = Date.now();
  const today = dayIn('UTC');
  const events = [
    { visitor: 'a', ts: now - 86_400_000 - 120_000 }, { visitor: 'b', ts: now - 86_400_000 + 3_600_000 }, { visitor: 'c', ts: now - 60_000 }, { visitor: 'z', ts: now - 9 * 86_400_000 },
  ].map((e) => ({ ...e, u: 'https://demo.test/', ua: BROWSER }));
  await importEvents({ cookie }, project.id, events);
  const body = await answer(project, { period: { from: today, to: today }, interval: 'day', compare: 'previous', series: [{ math: 'sessions' }] });
  assert.deepEqual([body.compared.from, body.compared.axis], [addDays(today, -1), [addDays(today, -1)]]);
  assert.ok(Math.abs(Date.parse(body.compared.until) - (Date.parse(body.computed_at) - 86_400_000)) < 2_000);
  // La visite d'hier une heure plus tard ne compte pas encore. Près de minuit, elle est d'un autre jour.
  if (dayIn('UTC', new Date(now - 86_400_000 - 120_000)) === addDays(today, -1)) assert.equal(body.lines[0].previous.total, 1);

  const november = await answer(site, { period: { from: '2026-11-09', to: '2026-11-15' }, interval: 'day', compare: 'previous', series: [{ math: 'sessions' }] });
  const { lines: [before] } = await answer(site, { period: { from: '2026-11-02', to: '2026-11-08' }, interval: 'day', series: [{ math: 'sessions' }] });
  assert.deepEqual(november.compared, { from: '2026-11-02', to: '2026-11-08', axis: axis({ from: '2026-11-02', to: '2026-11-08' }, 'day'), until: null });
  // Le premier jour de la mesure en fait partie : tout est connu, le total aussi.
  assert.deepEqual(november.lines[0].previous, { values: before.values, total: before.total, estimated: false });
  const early = await answer(site, { period: { from: '2026-11-04', to: '2026-11-10' }, interval: 'day', compare: 'previous', series: [{ math: 'sessions' }] });
  assert.equal(early.lines[0].previous.total, null, 'avant la mesure : pas de total, donc pas d\'écart');
});

test('une journée archivée garde les totaux du site, et rien d\'autre', { skip: !CLI }, async () => {
  const project = await newProject(cookie, { timezone: 'UTC' });
  const ago = (n) => dayIn('UTC', new Date(Date.now() - n * 86_400_000));
  const at = (day, visitor, extra = {}) => ({ visitor, ts: Date.parse(`${day}T00:03:00Z`), u: 'https://demo.test/', ua: BROWSER, ...extra });
  await importEvents({ cookie }, project.id, [at(ago(5), 'a'), at(ago(4), 'a'), at(ago(4), 'a', { ts: Date.parse(`${ago(4)}T00:04:00Z`), t: 'event', n: 'Achat' }), at(ago(1), 'a'), at(ago(1), 'b')]);
  await call('PATCH', `${API}/projects/${project.id}`, { cookie, body: { audience_retention_days: 2 } });
  const archive = ['jobs', 'run', '--now', '--project', String(project.id), 'retention'];
  await promisify(execFile)(CLI, [process.env.SYNALYSE_TEST_CLI_PREFIX, ...archive].filter(Boolean));
  const period = { from: ago(4), to: ago(1) };
  const body = await answer(project, { period, interval: 'day', series: [{ math: 'sessions' }, { math: 'visitors' }, {}, { events: ['$pageview'] }, { events: ['Achat'] }, { page: '/' }] });
  assert.ok(body.detail_from > ago(4) && body.detail_from <= ago(1));
  // Ce qu'on devient se lit aussi la veille : du premier jour détaillé, on ne sait rien, et la liste le dit.
  const lives = { kind: 'lifecycle', period, interval: 'day', series: [{}] };
  const opened = async (at) => (await call('POST', `${API}/projects/${project.id}/insights/people`, { cookie, body: { query: lives, point: { id: 'new', at } } })).body;
  assert.equal((await answer(project, lives)).lines.find((one) => one.id === 'new').values[body.axis.indexOf(body.detail_from)], null);
  assert.deepEqual([(await opened(body.detail_from)).detailed_from, (await opened(addDays(body.detail_from, 1))).detailed_from], [body.detail_from, null]);
  const line = Object.fromEntries(body.lines.map((one) => [one.id, one]));
  assert.deepEqual([line.A.values, line.A.total, line.A.estimated], [[1, 0, 0, 2], 3, false]);
  assert.deepEqual([line.B.values, line.B.total, line.B.estimated], [[1, 0, 0, 2], 3, true]);
  assert.deepEqual([line.C.total, line.D.total], [4, 3]);
  // Le détail de la journée est effacé : « on ne sait pas », et non zéro.
  assert.deepEqual([line.E.values[0], line.F.values[0], line.F.values[3]], [null, null, 2]);
  // Une série connue sur deux jours, l'autre sur quatre : leur rapport n'a pas de total.
  const rate = await answer(project, { period, interval: 'day', series: [{ page: '/', math: 'sessions' }, { math: 'sessions' }], formulas: [{ expr: 'A/B*100' }, { expr: 'B*2' }] });
  assert.deepEqual(rate.lines.slice(2).map((one) => [one.values[3], one.total]), [[100, null], [4, 6]]);
  // À l'heure, une journée archivée n'a plus que son total ; ni minuit, ni zéro.
  const hours = await answer(project, { period: { from: ago(4), to: ago(4) }, interval: 'hour', series: [{ math: 'sessions' }] });
  assert.deepEqual([hours.lines[0].values, hours.lines[0].total], [Array(24).fill(null), 1]);
  // Le majorant d'une période comparée se dit aussi.
  const later = await answer(project, { period: { from: ago(3), to: ago(2) }, interval: 'day', compare: 'previous', series: [{ math: 'visitors' }] });
  assert.deepEqual([later.lines[0].previous.estimated, later.lines[0].previous.total], [true, 2], 'une seule personne, venue deux jours');
  // Personne n'est reconnu dans un détail effacé : l'assiduité l'ignore, elle ne compte pas zéro.
  const sticky = await answer(project, { kind: 'stickiness', series: [{}], interval: 'day', period: { from: ago(4), to: ago(4) } });
  assert.deepEqual([sticky.lines[0].values, sticky.lines[0].total], [[null], null]);
});

test('sans bandeau : des nombres arrondis, et ni condition, ni répartition, ni personne', async () => {
  const project = await newProject(cookie, { exempt: true });
  const at = (i, minute) => ({ visitor: `v${i}`, ts: Date.parse(`2026-11-10T${String(8 + (i % 10)).padStart(2, '0')}:0${minute}:00Z`), u: 'https://demo.test/', ua: BROWSER });
  const events = Array.from({ length: 14 }, (_, i) => [
    ...['/', ...(i < 7 ? ['/devis'] : []), ...(i < 4 ? ['/rare'] : [])].map((path, minute) => ({ ...at(i, minute), u: `https://demo.test${path}` })), { ...at(i, 5), t: 'event', n: 'Envoi' },
  ]).flat();
  events.push(...['a', 'b', 'c', 'd', 'e'].map((v, i) => ({ visitor: `w${v}`, ts: Date.parse(`2026-11-10T12:3${i}:00Z`), u: 'https://demo.test/', t: 'event', n: i < 3 ? 'Rare' : 'Aussi rare', ua: BROWSER })));
  assert.equal((await importEvents({ cookie }, project.id, events)).body.accepted, events.length);
  const period = { from: '2026-11-09', to: '2026-11-10' };
  const body = await answer(project, { period, interval: 'hour', compare: 'previous', series: [{ math: 'sessions' }, { events: ['$pageview'] }, {}, { page: '/devis' }, { page: '/rare' }, { page: '/', math: 'visitors' }], formulas: [{ expr: 'D/A*100' }, { expr: 'C-B' }] });
  assert.deepEqual([body.rounded, body.interval, body.compared.until], [true, 'day', null], 'ni détail par heure, ni période coupée');
  // Aux pages vues, exactes, s'ajoute ce que montre la liste des événements : dix envois. Il y a eu quatorze envois
  // et cinq actions rares : leur somme, arrondie à part, dirait vingt, donc qu'il y a eu autre chose que des envois.
  assert.deepEqual(body.lines.map((line) => line.total), [19, 25, 35, 10, 0, 10, (10 / 19) * 100, 10]);
  assert.deepEqual(body.lines[2].values, [null, 35], 'la mesure commence le 10');
  const { summary, list } = Object.fromEntries(await Promise.all([['summary', 'summary?'], ['list', 'breakdown?dim=event&']].map(async ([name, path]) => [name, (await call('GET', `${API}/projects/${project.id}/stats/${path}from=${period.from}&to=${period.to}`, { cookie })).body])));
  assert.deepEqual([summary.events, summary.by_day.at(-1).events, list.rows.map((row) => [row.label, row.count])], [35, 35, [['Envoi', 10]]], 'l\'audience dit la même chose');
  // Mêlée aux pages vues, l'action de trois visiteurs changerait l'arrondi : elle se compte à part.
  const mixed = await preview(project, { period, series: [{ events: ['$pageview', 'Rare'] }] });
  assert.equal(mixed.status, 403);
  assert.match(mixed.body.error.message, /un seul événement/);
  for (const closed of [
    { series: [{ filters: [{ on: 'page', key: 'path', op: 'is', values: ['/'] }] }] }, { series: [{ math: 'per_visitor' }] }, { series: [{ math: 'active_7d' }] },
    { series: [{}], breakdown: { by: [{ on: 'session', key: 'device' }] } }, { kind: 'stickiness', series: [{}] }, { kind: 'lifecycle', series: [{}] },
  ]) {
    const res = await preview(project, { period, ...closed });
    assert.equal(res.status, 403, JSON.stringify(closed));
    assert.equal((await call('POST', url(project), { cookie, body: { name: 'Fermée', query: { kind: 'trends', period, ...closed } } })).status, 403, 'ni calculée, ni enregistrée');
  }
  assert.equal((await preview(project, { period, series: [{}] }, { params: '?browser=Firefox' })).status, 403);
  for (const path of ['properties?on=event', 'values?on=page&key=path']) assert.equal((await call('GET', url(project, `/catalog/${path}`), { cookie })).status, 403, path);
});

test('le catalogue propose les événements, les propriétés et les valeurs du site', async () => {
  const project = await newProject(cookie);
  const now = Date.now();
  const sale = (i, p, extra = {}) => ({ visitor: `v${i}`, ts: now - 3_600_000 - i * 60_000, u: 'https://demo.test/tarifs', ti: 'Tarifs', t: 'event', n: 'Achat', p, ua: BROWSER, ...extra });
  await importEvents({ cookie }, project.id, [
    sale(1, { montant: 12, offre: 'Pro' }), sale(2, { montant: '15,5', offre: 'pro' }), sale(3, { offre: 'Essai', montant: '' }), sale(4, { place: 3 }, { n: 'Billet', user: 'u-1', traits: { ville: 'Pau' } }),
  ]);
  const read = async (path, auth = { cookie }) => call('GET', url(project, `/catalog/${path}`), auth);
  assert.deepEqual((await read('events')).body, { events: [{ name: 'Achat', count: 3 }, { name: 'Billet', count: 1 }], rounded: false });
  assert.deepEqual((await read('properties?on=event&event=Achat')).body.properties, [{ key: 'montant', count: 3, numeric: true }, { key: 'offre', count: 3, numeric: false }]);
  assert.deepEqual((await read('properties?on=person')).body.properties, [{ key: 'ville', count: 1, numeric: false }]);
  assert.deepEqual((await read('values?on=event&key=offre&q=PRO')).body.values, [{ value: 'Pro', count: 1 }, { value: 'pro', count: 1 }]);
  assert.deepEqual((await read('values?on=session&key=browser')).body.values, [{ value: 'Chrome', count: 4 }]);
  assert.deepEqual((await read('values?on=person&key=ville')).body.values, [{ value: 'Pau', count: 1 }]);
  for (const wrong of ['values?on=session&key=couleur', 'values?on=ailleurs&key=x', 'values?on=event', 'properties?on=page', 'properties?on=event&key=x']) assert.equal((await read(wrong)).status, 400, wrong);
  // Une valeur choisie par le site peut nommer quelqu'un.
  const { token } = await newToken(cookie, project.id, 'read');
  const status = async (path) => (await read(path, { token })).status;
  assert.deepEqual([await status('events'), await status('properties?on=event'), await status('values?on=session&key=browser')], [200, 200, 200]);
  assert.deepEqual([await status('properties?on=person'), await status('values?on=event&key=offre'), await status('values?on=page&key=title')], [403, 403, 403]);
});

test('une analyse s\'enregistre, se modifie, se calcule et se supprime, chacun selon ses droits', async () => {
  const project = await newProject(cookie);
  const other = await login('autre@synalyse.test');
  const body = { name: '  Ventes  ', query: { kind: 'trends', series: [{ events: ['Achat'] }, {}], formulas: [{ expr: 'A / B' }] } };
  const created = await call('POST', url(project), { cookie, body });
  assert.equal(created.status, 200, JSON.stringify(created.body));
  assert.deepEqual([created.body.name, created.body.kind, created.body.query.series.map((s) => s.id), created.body.query.formulas[0].id], ['Ventes', 'trends', ['A', 'B'], 'F1']);
  const one = url(project, `/${created.body.id}`);
  assert.deepEqual((await call('GET', one, { cookie })).body, created.body);
  assert.equal((await call('GET', `${one}/report?period=7d`, { cookie })).body.axis.length, 7);

  const same = await call('PATCH', one, { cookie, body: { name: 'Ventes' } });
  assert.equal(same.body.updated_at, created.body.updated_at, 'rien n\'a changé');
  const renamed = await call('PATCH', one, { cookie, body: { name: 'Achats' } });
  assert.deepEqual([renamed.body.name, renamed.body.query], ['Achats', created.body.query]);
  for (const wrong of [{ name: ' ' }, { query: { kind: 'trends', series: [] } }, { query: { kind: 'trends', series: [{ goal: 1 }] } }]) assert.equal((await call('PATCH', one, { cookie, body: wrong })).status, 400, JSON.stringify(wrong));
  assert.equal((await call('PATCH', one, { cookie, body: { nom: 'x' } })).status, 422);

  const { token } = await newToken(cookie, project.id, 'read');
  assert.equal((await call('GET', `${one}/report`, { token })).status, 200);
  // Un jeton ne voit pas les membres : ni ici, ni dans la liste.
  assert.equal((await call('GET', one, { token })).body.created_by, null);
  assert.ok((await call('GET', url(project), { token })).body.insights.every((insight) => insight.created_by === null));
  for (const [method, path, sent] of [['POST', url(project), body], ['PATCH', one, { name: 'x' }], ['DELETE', one]]) assert.equal((await call(method, path, { token, body: sent })).status, 403, method);
  for (const [method, path] of [['GET', one], ['GET', `${one}/report`], ['DELETE', one], ['GET', url(project)]]) assert.equal((await call(method, path, { cookie: other })).status, 404, method);
  const second = await newProject(cookie);
  assert.equal((await call('GET', url(second, `/${created.body.id}`), { cookie })).status, 404, 'l\'analyse d\'un autre site');

  assert.deepEqual((await call('DELETE', one, { cookie })).body, { deleted: created.body.id });
  for (const path of [one, `${one}/report`]) assert.equal((await call('GET', path, { cookie })).status, 404);
  const { entries } = (await call('GET', `${API}/orgs/${project.org_id}/audit?limit=20&project=${project.id}`, { cookie })).body;
  const trail = entries.filter((e) => e.target.type === 'insight');
  assert.deepEqual(trail.map((e) => e.action), ['insight.delete', 'insight.update', 'insight.create']);
  assert.deepEqual([trail[1].before, trail[1].after], [{ name: 'Ventes' }, { name: 'Achats' }]);
});

test('une définition qui peut nommer quelqu\'un demande le droit de voir les personnes', async () => {
  const project = await newProject(cookie);
  const query = { kind: 'trends', series: [{ events: ['Achat'], filters: [{ on: 'person', key: 'email', op: 'is', values: ['ana@exemple.test'] }] }] };
  const { body: { id } } = await call('POST', url(project), { cookie, body: { name: 'Achats d\'Ana', query } });
  const [read, personal] = await Promise.all(['read', 'read_personal'].map(async (scope) => (await newToken(cookie, project.id, scope)).token));
  const closed = await call('GET', url(project, `/${id}`), { token: read });
  assert.deepEqual([closed.status, closed.body.name, closed.body.query, closed.body.restricted], [200, 'Achats d\'Ana', null, true]);
  assert.equal((await call('GET', url(project, `/${id}/report`), { token: read })).status, 403);
  assert.equal((await preview(project, query, { auth: { token: read } })).status, 403);
  assert.equal((await call('GET', url(project, `/${id}`), { token: personal })).body.restricted, false);
  assert.equal((await call('GET', url(project, `/${id}/report`), { token: personal })).status, 200);
  const { entries } = (await call('GET', `${API}/orgs/${project.org_id}/audit?limit=20&project=${project.id}`, { cookie })).body;
  const [trace] = entries.filter((e) => e.action === 'insight.create');
  assert.deepEqual(trace.after.conditions, ['person.email']);
  assert.ok(!JSON.stringify(trace.after).includes('ana@'), 'le journal ne garde pas la valeur');
  // Ni rien qui permette de la vérifier : une empreinte se compare à celle d'une adresse qu'on soupçonne.
  const other = { ...query, series: [{ events: ['Achat'], filters: [{ on: 'person', key: 'email', op: 'is', values: ['bob@exemple.test'] }] }] };
  await call('PATCH', url(project, `/${id}`), { cookie, body: { query: other } });
  const { entries: later } = (await call('GET', `${API}/orgs/${project.org_id}/audit?limit=20&project=${project.id}`, { cookie })).body;
  const [edit] = later.filter((e) => e.action === 'insight.update');
  assert.deepEqual([edit.before, edit.after], [null, { definition: { changed: true } }].map((side) => side ?? edit.before));
  assert.ok(!/digest|[0-9a-f]{12}/.test(JSON.stringify([trace.after, edit.before, edit.after])));
});

test('la liste se lit par pages, et par nom', async () => {
  const project = await newProject(cookie);
  const ids = [];
  for (const name of ['Un', 'Deux', 'Trois', 'Quatre']) ids.push((await call('POST', url(project), { cookie, body: { name, query: { kind: 'trends', series: [{}] } } })).body.id);
  const first = (await call('GET', url(project, '?limit=3'), { cookie })).body;
  assert.deepEqual(first.insights.map((i) => i.id), ids.slice(1).reverse());
  assert.equal(first.insights[0].query, undefined);
  const rest = (await call('GET', url(project, `?limit=3&cursor=${first.next_cursor}`), { cookie })).body;
  assert.deepEqual([rest.insights.map((i) => i.id), rest.next_cursor], [[ids[0]], null]);
  assert.deepEqual((await call('GET', url(project, '?q=TR'), { cookie })).body.insights.map((i) => i.name), ['Quatre', 'Trois']);
  assert.equal((await call('GET', url(project, '?cursor=%25'), { cookie })).status, 400);
});

test('une demande illisible, inconnue ou démesurée est refusée avec la raison', async () => {
  const series = [{ events: [CART] }];
  const refused = async (query, status, options) => {
    const res = await preview(site, query, options);
    assert.equal(res.status, status, `${JSON.stringify(query)} ${JSON.stringify(options)} ${JSON.stringify(res.body)}`);
    return res;
  };
  await refused({ series, couleur: 'bleu' }, 422);
  await refused({ series: [{ math: 'sum' }] }, 400);
  await refused({ series, formulas: [{ expr: 'A/C' }] }, 400);
  await refused({ series, period: { from: '2026-11-30', to: '2026-11-01' } }, 400);
  for (const params of ['?from=2026-11-01', '?period=6w', '?navigateur=Firefox', '?period=7d&from=2026-11-01&to=2026-11-02', '?refresh=1']) await refused({ series }, 400, { params });
  const points = { series: Array(10).fill({}), interval: 'day', period: { from: '2024-01-01', to: '2026-12-01' }, breakdown: { by: [{ on: 'session', key: 'os' }], limit: 50 } };
  const heavy = await refused(points, 503);
  assert.deepEqual([heavy.body.error.code, heavy.headers.get('retry-after')], ['too_heavy', null]);
  // Une définition que personne ne pourrait lire ne s'enregistre pas non plus.
  const kept = await call('POST', url(site), { cookie, body: { name: 'Démesurée', query: { kind: 'trends', ...points } } });
  assert.deepEqual([kept.status, kept.body.error.code], [503, 'too_heavy']);
  assert.deepEqual((await call('GET', url(site, '?q=Démesurée'), { cookie })).body.insights, []);
  // Les conditions se comptent avant de se lire : cinq cents motifs ne sont pas compilés pour rien.
  const many = Array.from({ length: 500 }, () => ({ on: 'session', key: 'browser', op: 'matches', values: ['\\w{16}'] }));
  const start = performance.now();
  assert.match((await refused({ series: [{ filters: many }] }, 400)).body.error.message, /30 conditions au plus/);
  assert.ok(performance.now() - start < 1000);
  // Des répétitions dans des répétitions occuperaient PostgreSQL des secondes, et des dizaines de Mio.
  for (const pattern of ['((x?){100}){16}', '((((a{9}){9}){9}){9}){9}', '(x)\\1', '(?=x)', '[a', '/(blog', '[[a]b]']) await refused({ series: [{ filters: [{ on: 'page', key: 'path', op: 'matches', values: [pattern] }] }] }, 400);
  // PostgreSQL n'a pas à lire ce que Synalyse refuse, ni l'inverse : les expressions admises passent des deux côtés.
  for (const pattern of ['^/(a|b)+$', '\\d{2,3}', '[^/]+\\.html$', '\\bpro\\b', '(?:x|y)?z', 'é+', '\\/produits\\/']) await refused({ series: [{ filters: [{ on: 'page', key: 'path', op: 'matches', values: [pattern] }] }] }, 200);
});

test('une réponse se garde une minute, sauf si on la refait', async () => {
  const query = { series: [{ events: ['$pageview'], label: `Gardée ${Date.now()}` }], period: '7d' };
  const [first, second] = [await answer(site, query), await answer(site, query)];
  assert.equal(second.computed_at, first.computed_at);
  const again = await answer(site, query, { params: '?refresh=true' });
  assert.ok(again.computed_at > first.computed_at);
  assert.equal((await answer(site, query)).computed_at, again.computed_at, 'la nouvelle réponse remplace l\'ancienne');
});

test('une définition plus récente que ce serveur se dit illisible', { skip: !PSQL }, async () => {
  const project = await newProject(cookie);
  const { body: { id } } = await call('POST', url(project), { cookie, body: { name: 'Demain', query: { kind: 'trends', series: [{}] } } });
  const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-q', '-f', '-'], { stdio: ['pipe', 'ignore', 'inherit'] });
  child.stdin.end(`UPDATE insights SET query = query || '{"nouveau": true}' WHERE id = ${id};`);
  assert.equal(await new Promise((resolve) => child.on('close', resolve)), 0);
  for (const path of [`/${id}`, `/${id}/report`]) {
    const res = await call('GET', url(project, path), { cookie });
    assert.deepEqual([res.status, res.body.error.code], [409, 'conflict'], path);
  }
  assert.ok((await call('GET', url(project), { cookie })).body.insights.some((i) => i.id === id), 'la liste la montre toujours');
  assert.equal((await call('DELETE', url(project, `/${id}`), { cookie })).status, 200, 'et elle se supprime');
});
