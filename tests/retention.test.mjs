// Rétention (docs/analyses.md), comparée à un compte fait ici, personne par personne, sur un jeu d'essai tiré au sort
// d'une graine fixe ; ce qui n'est pas fini, ce qui n'est pas suivi, et ce que ferment un jeton, le mode sans bandeau
// et un lien de partage.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { siteDay } from '../dev/fixtures.mjs';
import { API, BROWSER, call, importEvents, login, newProject, newToken } from './helpers.mjs';

const DAY = 86_400_000;
const NOW = Date.now();
const FIREFOX = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';
const IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';
const PAGES = ['/', '/tarifs', '/aide'];

let cookie; let site;
const url = (project, path = '') => `${API}/projects/${project.id}/insights${path}`;
const preview = (project, query, { auth = { cookie } } = {}) => call('POST', url(project, '/preview'), { ...auth, body: { kind: 'retention', ...query } });
async function answer(project, query, options) {
  const res = await preview(project, query, options);
  assert.equal(res.status, 200, JSON.stringify(res.body));
  return res.body;
}

/** Tirage sans hasard : les mêmes visites à chaque passage. */
let seed = 20261223;
const draw = (n) => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor((seed / 2147483648) * n); };

/** Des visites sur cent jours : trois personnes sur quatre sont reconnues, certaines passent minuit. */
const visits = Array.from({ length: 80 }, (_, who) => {
  const known = who % 4 !== 3; const ua = who % 3 ? BROWSER : FIREFOX; const first = 3 + draw(97);
  const days = [...new Set(Array.from({ length: 1 + draw(9) }, () => draw(first + 1)))];
  return days.map((ago) => {
    const start = NOW - ago * DAY - 3_600_000 * (1 + draw(20)) - 1000 * draw(3000);
    const actions = Array.from({ length: 1 + draw(4) }, (_, i) => ({ ts: start + i * 240_000, ...(draw(3) ? { page: PAGES[draw(3)] } : { event: 'Achat', plan: ['essai', 'pro'][draw(2)] }) }));
    return { who: `p${who}`, known, browser: who % 3 ? 'Chrome' : 'Firefox', ua, start, actions };
  });
}).flat();

const stepOf = { day: (day) => day, month: (day) => `${day.slice(0, 7)}-01`, week: (day) => { const at = new Date(`${day}T12:00:00Z`); at.setUTCDate(at.getUTCDate() - ((at.getUTCDay() + 6) % 7)); return at.toISOString().slice(0, 10); } };
const nextOf = (interval, start) => {
  const at = new Date(`${start}T12:00:00Z`);
  if (interval === 'month') at.setUTCMonth(at.getUTCMonth() + 1); else at.setUTCDate(at.getUTCDate() + (interval === 'week' ? 7 : 1));
  return at.toISOString().slice(0, 10);
};
const dayOf = (ts) => siteDay(ts / 1000);

/** Les gestes d'une série : ses événements, ou ses visites si elle prend tout le site. */
const gestures = (fits) => visits.flatMap((visit) => (fits ? visit.actions.filter(fits).map((action) => ({ visit, action, ts: action.ts })) : [{ visit, ts: visit.start }]));
/** La même rétention, comptée personne par personne. La dernière cohorte va au bout de son pas, ou jusqu'à aujourd'hui. */
function reference({ start, back = null, kind = 'first_in_period', interval, columns, from, to: until, cumulative = false, only = () => true }) {
  const at = (ts) => stepOf[interval](dayOf(ts));
  const end = siteDay(Date.parse(`${nextOf(interval, stepOf[interval](until))}T12:00:00Z`) / 1000 - 86_400);
  const to = [end, dayOf(NOW)].sort()[0];
  const cohorts = [];
  for (let step = stepOf[interval](from); step <= to; step = nextOf(interval, step)) cohorts.push(step);
  const steps = [...cohorts];
  while (steps.length < cohorts.length + columns) steps.push(nextOf(interval, steps.at(-1)));
  const inside = ({ visit }) => dayOf(visit.start) >= cohorts[0] && dayOf(visit.start) <= to && only(visit);
  const departures = new Map(); const unknown = new Set();
  const all = gestures(start).sort((a, b) => a.ts - b.ts);
  const firsts = new Map();
  for (const one of all) if (!firsts.has(one.visit.who)) firsts.set(one.visit.who, one);
  for (const one of kind === 'first_ever' ? [...firsts.values()].filter(inside) : all.filter(inside)) {
    if (!one.visit.known) { unknown.add(one.visit.who); continue; }
    const key = kind === 'recurring' ? `${one.visit.who} ${at(one.visit.start)}` : one.visit.who;
    if (!departures.has(key)) departures.set(key, one);
  }
  const sizes = cohorts.map(() => 0); const returned = cohorts.map(() => Array(columns + 1).fill(0));
  const returns = gestures(back);
  for (const { visit, ts } of departures.values()) {
    const cohort = cohorts.indexOf(at(visit.start));
    sizes[cohort] += 1;
    const ranks = new Set(returns.filter((one) => one.visit.who === visit.who && one.ts > ts && steps.indexOf(at(one.visit.start)) >= cohort)
      .map((one) => steps.indexOf(at(one.visit.start)) - cohort).filter((rank) => rank <= columns));
    const last = Math.max(-1, ...ranks);
    for (let rank = 0; rank <= columns; rank += 1) if (cumulative ? rank <= last : ranks.has(rank)) returned[cohort][rank] += 1;
  }
  const now = at(NOW);
  const cells = returned.map((row, cohort) => row.map((n, rank) => (steps[cohort + rank] <= now ? n : null)));
  const done = cohorts.map((_, cohort) => Array.from({ length: columns + 1 }, (_, rank) => steps[cohort + (cumulative ? columns : rank)] < now).filter(Boolean).length);
  return { cohorts, sizes, returned: cells, done, unknown: unknown.size };
}
/** La moyenne pondérée, sur les cases finies. */
const averages = ({ sizes, returned, done }, columns, { against = 'start', average = 'weighted' } = {}) => Array.from({ length: columns + 1 }, (_, rank) => {
  const pairs = sizes.map((size, i) => [returned[i][rank], against === 'previous' && rank > 1 ? returned[i][rank - 1] : size, done[i]]).filter(([, whole, finished]) => finished > rank && whole > 0);
  if (!pairs.length) return null;
  const sum = (list) => list.reduce((a, b) => a + b, 0);
  return 100 * (average === 'simple' ? sum(pairs.map(([n, whole]) => n / whole)) / pairs.length : sum(pairs.map(([n]) => n)) / sum(pairs.map(([, whole]) => whole)));
});
const near = (found, wanted, said) => {
  assert.equal(found.length, wanted.length, said);
  found.forEach((value, i) => (wanted[i] === null ? assert.equal(value, null, said) : assert.ok(Math.abs(value - wanted[i]) < 1e-9, `${said} : ${value} au lieu de ${wanted[i]}`)));
};

const ago = (days) => dayOf(NOW - days * DAY);
const home = [{ page: '/' }, (a) => a.page === '/'];
const buy = [{ events: ['Achat'] }, (a) => a.event === 'Achat'];
const pro = [{ events: ['Achat'], filters: [{ on: 'event', key: 'plan', op: 'is', values: ['pro'] }] }, (a) => a.plan === 'pro'];
const any = [{}, null];

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  const events = visits.flatMap((visit) => visit.actions.map((action) => ({
    ts: action.ts, visitor: `${visit.who}-${visit.known ? '' : dayOf(visit.start)}`, ...(visit.known ? { user: visit.who } : {}), ua: visit.ua, u: `https://demo.test${action.page ?? '/'}`,
    ...(action.event ? { t: 'event', n: action.event, p: { plan: action.plan } } : {}),
  })));
  const res = await importEvents({ cookie }, site.id, events.sort((a, b) => a.ts - b.ts));
  assert.equal(res.body.rejected, 0, JSON.stringify(res.body));
});

test('chaque cohorte compte ceux que trouve un compte fait personne par personne', async () => {
  const period = { from: ago(70), to: ago(0) };
  const cases = [
    { start: any, interval: 'week', columns: 8 },
    { start: any, interval: 'day', columns: 14 },
    { start: any, interval: 'month', columns: 3 },
    { start: any, interval: 'week', columns: 6, kind: 'first_ever' },
    { start: any, interval: 'week', columns: 6, kind: 'recurring' },
    { start: any, back: buy, interval: 'week', columns: 6 },
    { start: buy, back: buy, interval: 'week', columns: 6 },
    { start: buy, back: buy, interval: 'week', columns: 6, kind: 'first_ever' },
    { start: buy, back: home, interval: 'day', columns: 10, kind: 'recurring' },
    { start: pro, back: any, interval: 'week', columns: 5, cumulative: true },
    { start: home, back: pro, interval: 'month', columns: 2, cumulative: true, kind: 'first_ever' },
    { start: any, interval: 'week', columns: 4, kind: 'recurring', cumulative: true, past: { from: ago(95), to: ago(60) } },
  ];
  for (const { start, back, kind = 'first_in_period', interval, columns, cumulative = false, past } of cases) {
    const range = past ?? period;
    const said = JSON.stringify({ start: start[0], back: back?.[0], kind, interval, columns, cumulative });
    const wanted = reference({ start: start[1], back: back?.[1], kind, interval, columns, cumulative, ...range });
    for (const more of [{}, { against: 'previous' }, { average: 'simple' }]) {
      const { retention, axis, lines } = await answer(site, { series: [start[0], ...(back ? [back[0]] : [])], start: kind, interval, steps: columns, cumulative, period: range, ...more });
      const [whole] = retention.lines;
      assert.ok(wanted.sizes.reduce((a, b) => a + b, 0) > 5, `cas sans intérêt : ${said}`);
      assert.deepEqual(retention.cohorts, wanted.cohorts, said);
      assert.deepEqual(whole.sizes, wanted.sizes, said);
      assert.deepEqual(whole.returned, wanted.returned, said);
      assert.deepEqual(retention.done, wanted.done, said);
      assert.equal(retention.unknown_visitors > 0, wanted.unknown > 0, said);
      near(whole.rates, averages(wanted, columns, more), said);
      assert.deepEqual(axis, Array.from({ length: columns + 1 }, (_, i) => String(i)));
      assert.deepEqual([lines.length, lines[0].id, lines[0].total], [1, 'rate', whole.rates[1]]);
    }
  }
});

test('les conditions choisissent la visite du départ, jamais celle du retour', async () => {
  const period = { from: ago(70), to: ago(0) };
  const firefox = { on: 'session', key: 'browser', op: 'is', values: ['Firefox'] };
  const cases = [
    [firefox, (visit) => visit.browser === 'Firefox'],
    [{ on: 'page', key: 'path', op: 'is', values: ['/tarifs'] }, (visit) => visit.actions.some((a) => a.page === '/tarifs')],
    [{ on: 'event', key: 'plan', op: 'is_not', values: ['pro'] }, (visit) => !visit.actions.some((a) => a.plan === 'pro')],
  ];
  for (const [filter, only] of cases) {
    for (const kind of ['first_in_period', 'first_ever', 'recurring']) {
      const said = `${JSON.stringify(filter)} ${kind}`;
      const { retention } = await answer(site, { series: [{}], start: kind, interval: 'week', steps: 6, period, where: { groups: [{ filters: [filter] }] } });
      const wanted = reference({ start: null, kind, interval: 'week', columns: 6, only, ...period });
      assert.deepEqual(retention.lines[0].sizes, wanted.sizes, said);
      assert.deepEqual(retention.lines[0].returned, wanted.returned, said);
    }
  }
  // Les filtres de l'adresse font de même.
  const filtered = await call('POST', url(site, '/preview?browser=Firefox'), { cookie, body: { kind: 'retention', series: [{}], interval: 'week', steps: 6, period } });
  const wanted = reference({ start: null, interval: 'week', columns: 6, only: (visit) => visit.browser === 'Firefox', ...period });
  assert.deepEqual(filtered.body.retention.lines[0].returned, wanted.returned);
  // Une condition propre au retour ne change pas les effectifs.
  const own = await answer(site, { series: [{}, { filters: [firefox] }], interval: 'week', steps: 6, period });
  assert.deepEqual(own.retention.lines[0].sizes, reference({ start: null, interval: 'week', columns: 6, ...period }).sizes);
});

test('une répartition range chacun sous la valeur de son départ, et réunit le reste', async () => {
  const period = { from: ago(70), to: ago(0) };
  const ask = (more) => answer(site, { series: [{ events: ['Achat'] }, {}], interval: 'week', steps: 5, period, ...more });
  const { retention, lines } = await ask({ breakdown: { by: [{ on: 'event', key: 'plan' }] } });
  assert.deepEqual(retention.lines.slice(1).map((line) => line.labels[0]).sort(), ['essai', 'pro']);
  assert.deepEqual(lines.map((line) => line.labels), retention.lines.slice(1).map((line) => line.labels));
  const [whole, ...values] = retention.lines;
  assert.deepEqual(whole.sizes, reference({ start: buy[1], interval: 'week', columns: 5, ...period }).sizes);
  const add = (list) => list.reduce((a, b) => a.map((n, i) => n + b[i]));
  assert.deepEqual(add(values.map((line) => line.sizes)), whole.sizes);
  // Répartir ne change pas l'ensemble : ce qui suit l'achat dans la même visite n'est pas un retour.
  assert.deepEqual(whole.returned, reference({ start: buy[1], interval: 'week', columns: 5, ...period }).returned);
  whole.returned.forEach((row, i) => row.forEach((n, rank) => assert.equal(n === null ? null : values.reduce((sum, line) => sum + line.returned[i][rank], 0), n)));
  // Une seule valeur montrée : la plus grande, et le reste.
  const people = (line) => line.sizes.reduce((a, b) => a + b, 0);
  const short = (await ask({ breakdown: { by: [{ on: 'event', key: 'plan' }], limit: 1 } })).retention.lines;
  assert.deepEqual(short.map((line) => [line.labels, line.rest]), [[[], false], [values[0].labels, false], [[], true]]);
  assert.ok(people(values[0]) >= people(values[1]));
  assert.deepEqual(short[2].returned, values[1].returned);
});

test('un retour a lieu après le départ, à son instant, et une nouvelle visite en est une autre', async () => {
  const shop = await newProject(cookie, { timezone: 'UTC' });
  const day = Date.parse(`${siteDay(NOW / 1000 - 9 * 86_400)}T10:00:00Z`);
  const page = (user, ts, path) => ({ visitor: user, user, ts, u: `https://demo.test${path}`, ua: BROWSER });
  const event = (user, ts, name, plan) => ({ ...page(user, ts, '/'), t: 'event', n: name, p: { plan } });
  await importEvents({ cookie }, shop.id, ['ana', 'bob'].flatMap((user, i) => [page(user, day, '/'), event(user, day + 60_000, 'Achat', ['essai', 'pro'][i]), page(user, day + 120_000, '/merci')]));
  const day_ = siteDay(day / 1000);
  const ask = async (series, more = {}) => (await answer(shop, { series, interval: 'day', steps: 2, period: { from: day_, to: day_ }, ...more })).retention.lines;
  const views = { events: ['$pageview'] };
  assert.deepEqual((await ask([buy[0]]))[0].returned, [[0, 0, 0]], 'continuer sa visite n\'est pas revenir');
  for (const on of ['event', 'page']) {
    const lines = await ask([buy[0]], { breakdown: { by: [{ on, key: on === 'event' ? 'plan' : 'path' }] } });
    assert.ok(lines.every((line) => line.returned[0][0] === 0), `réparti par ${on} : ${JSON.stringify(lines)}`);
  }
  assert.deepEqual((await ask([{}, { filters: [{ on: 'page', key: 'path', op: 'is', values: ['/merci'] }] }]))[0].returned, [[0, 0, 0]], 'une autre visite, même avec une condition de page');
  assert.deepEqual((await ask([buy[0], views]))[0].returned, [[2, 0, 0]], 'une page vue après l\'achat est un retour');
  assert.deepEqual((await ask([buy[0], { page: '/merci' }]))[0].returned, [[2, 0, 0]]);
  assert.deepEqual((await ask([{ page: '/merci' }, buy[0]]))[0].returned, [[0, 0, 0]], 'l\'achat précède');
  assert.deepEqual((await ask([views, views]))[0].returned, [[2, 0, 0]]);

  // Deux visites qui se chevauchent autour de minuit, reçues dans le désordre.
  const late = await newProject(cookie, { timezone: 'UTC' });
  const midnight = Date.parse(`${siteDay(NOW / 1000 - 6 * 86_400)}T00:00:00Z`);
  await importEvents({ cookie }, late.id, [page('zoe', midnight + 60_000, '/a'), page('zoe', midnight + 120_000, '/a')]);
  await importEvents({ cookie }, late.id, [page('zoe', midnight - 600_000, '/b'), event('zoe', midnight + 300_000, 'Achat')]);
  const eve = siteDay(midnight / 1000 - 3600);
  for (const back of [[], [{ page: '/a' }]]) {
    const { retention } = await answer(late, { series: [buy[0], ...back], interval: 'day', steps: 2, period: { from: eve, to: siteDay(midnight / 1000) } });
    assert.equal(retention.lines[0].returned.flat().some((n) => n > 0), false, `rien n'a lieu après l'achat : ${JSON.stringify(retention.lines[0])}`);
  }
});

test('le premier de toujours suit le site qui change de fuseau', async () => {
  const moved = await newProject(cookie, { timezone: 'UTC' });
  // 23 h 30 à Londres, le lendemain à Paris.
  const night = Date.parse(`${siteDay(NOW / 1000 - 9 * 86_400)}T23:30:00Z`);
  await importEvents({ cookie }, moved.id, [['ana', night], ['bob', night + 12 * 3_600_000]].map(([user, ts]) => ({ visitor: user, user, ts, u: 'https://demo.test/', ua: BROWSER })));
  const patched = await call('PATCH', `${API}/projects/${moved.id}`, { cookie, body: { timezone: 'Europe/Paris' } });
  assert.equal(patched.status, 200, JSON.stringify(patched.body));
  const { retention } = await answer(moved, { series: [{}], start: 'first_ever', interval: 'day', steps: 1, period: { from: ago(12), to: ago(5) } });
  assert.equal(retention.lines[0].sizes.reduce((a, b) => a + (b ?? 0), 0), 2, JSON.stringify(retention.lines[0].sizes));
  const cycle = await call('POST', url(moved, '/preview'), { cookie, body: { kind: 'lifecycle', series: [{}], interval: 'day', period: { from: ago(8), to: ago(5) } } });
  assert.equal(cycle.body.lines.find((line) => line.id === 'new').total, 2, JSON.stringify(cycle.body.lines));
});

test('écrire un retour ne divise pas ce qu\'une réponse peut porter', async () => {
  for (const series of [[{}], [{}, {}]]) {
    const { status, body } = await preview(site, { series, interval: 'day', steps: 31, period: '90d', breakdown: { by: [{ on: 'session', key: 'browser' }], limit: 10 } });
    assert.equal(status, 200, JSON.stringify(body).slice(0, 200));
  }
});

test('ce qui n\'est pas commencé ou d\'avant la mesure est inconnu, pas nul', async () => {
  const fresh = await newProject(cookie);
  const at = (user, days) => ({ visitor: user, user, ts: NOW - days * DAY, u: 'https://demo.test/', ua: BROWSER });
  await importEvents({ cookie }, fresh.id, [at('ana', 9), at('ana', 2), at('bob', 9), at('bob', 1)]);
  const { retention } = await answer(fresh, { series: [{}], interval: 'day', steps: 14, period: { from: ago(12), to: ago(0) } });
  const [whole] = retention.lines;
  assert.deepEqual(whole.sizes.slice(0, 5), [null, null, null, 2, 0], 'rien n\'est connu avant le premier jour mesuré');
  assert.deepEqual(whole.returned[3].slice(6, 11), [0, 1, 1, 0, null], 'aujourd\'hui court encore, demain n\'existe pas');
  assert.equal(retention.done[3], 9, 'le jour en cours ne compte pas comme fini');
  assert.deepEqual(whole.rates.slice(7, 10), [50, 50, null]);
  // Personne n'est reconnu : la réponse le dit.
  const plain = await newProject(cookie);
  await importEvents({ cookie }, plain.id, [1, 2, 3].map((n) => ({ visitor: `x${n}`, ts: NOW - n * DAY, u: 'https://demo.test/', ua: BROWSER })));
  const none = (await answer(plain, { series: [{}], interval: 'day', steps: 3, period: '7d' })).retention;
  assert.deepEqual([none.unknown_visitors, none.lines.length, none.lines[0].sizes.every((n) => !n)], [3, 1, true]);
});

test('une définition se complète, se garde et se retrouve par son type', async () => {
  const saved = await call('POST', url(site), { cookie, body: { name: 'Qui revient', query: { kind: 'retention', series: [{}] } } });
  assert.equal(saved.status, 200, JSON.stringify(saved.body));
  assert.deepEqual([saved.body.query.interval, saved.body.query.steps, saved.body.query.start], ['week', 8, 'first_in_period']);
  const { insights } = (await call('GET', url(site, '?kind=retention'), { cookie })).body;
  assert.deepEqual(insights.map((one) => one.name), ['Qui revient']);
  // Lire une autre période garde le pas de la définition.
  const other = await call('GET', url(site, `/${saved.body.id}/report?period=30d`), { cookie });
  assert.equal(other.status, 200, JSON.stringify(other.body));
  assert.equal(other.body.interval, 'week');
});

test('ce qui n\'a pas de sens est refusé, avec une phrase', async () => {
  const cases = [
    [{ series: [] }, 'un départ'],
    [{ series: [{}, {}, {}] }, 'un départ'],
    [{ series: [{}, { page: 'b' }] }, 'Retour : une page se désigne'],
    [{ series: [{ math: 'visitors' }] }, 'Départ'],
    [{ series: [{}], interval: 'hour' }, 'par jour, par semaine ou par mois'],
    [{ series: [{}], steps: 0 }, 'De 1 à 31'],
    [{ series: [{}], steps: 32 }, 'De 1 à 31'],
    [{ series: [{}, { goal: 987654321 }] }, 'Retour : Objectif supprimé'],
  ];
  for (const [query, said] of cases) {
    const { status, body } = await preview(site, query);
    assert.equal(status, 400, `${JSON.stringify(query)} ${JSON.stringify(body)}`);
    assert.ok(body.error.message.includes(said), `${said} : ${body.error.message}`);
  }
  for (const more of [{ compare: 'previous' }, { formulas: [] }, { bidule: 1 }]) assert.ok([400, 422].includes((await preview(site, { series: [{}], ...more })).status), JSON.stringify(more));
});

test('ce que ferment un jeton et le mode sans bandeau', async () => {
  const { token } = await newToken(cookie, site.id, 'read');
  assert.equal((await preview(site, { series: [{}] }, { auth: { token } })).status, 200);
  for (const more of [{ series: [{}, pro[0]] }, { series: [buy[0]], breakdown: { by: [{ on: 'event', key: 'plan' }] } }]) {
    assert.equal((await preview(site, more, { auth: { token } })).status, 403, JSON.stringify(more));
  }
  const exempt = await newProject(cookie, { exempt: true });
  for (const [path, body] of [['/preview', { kind: 'retention', series: [{}] }], ['', { name: 'Non', query: { kind: 'retention', series: [{}] } }]]) {
    assert.equal((await call('POST', url(exempt, path), { cookie, body })).status, 403);
  }
});

test('un lien de partage tait les cohortes de moins de cinq personnes', async () => {
  const shop = await newProject(cookie);
  const at = (user, days, path = '/') => ({ visitor: user, user, ts: NOW - days * DAY, u: `https://demo.test${path}`, ua: BROWSER });
  const many = ['a', 'b', 'c', 'd', 'e', 'f'];
  await importEvents({ cookie }, shop.id, [...many.map((user) => at(user, 20)), ...many.slice(0, 3).map((user) => at(user, 19)), at('seul', 10), at('seul', 9), ...['g', 'h', 'i'].map((user) => at(user, 8))]);
  const query = { kind: 'retention', series: [{}], interval: 'day', steps: 3, period: { from: ago(21), to: ago(1) } };
  const saved = await call('POST', url(shop), { cookie, body: { name: 'Retours', query } });
  const inside = (await answer(shop, query)).retention.lines[0];
  assert.deepEqual([inside.sizes[1], inside.sizes[11], inside.sizes[13]], [6, 1, 3]);
  assert.ok(Math.abs(inside.rates[1] - 40) < 1e-9);
  const link = await call('POST', `${API}/projects/${shop.id}/shares`, { cookie, body: { locked: false, insight_id: saved.body.id } });
  assert.equal(link.status, 200, JSON.stringify(link.body));
  const open = await call('GET', `${API}/shared/${link.body.share.token}`);
  const [tile] = open.body.board.groups[0].tiles;
  const read = await call('GET', `${API}/shared/${link.body.share.token}/tiles/${tile.id}/report`);
  assert.equal(read.status, 200, JSON.stringify(read.body));
  const [whole] = read.body.answer.retention.lines;
  assert.deepEqual([whole.sizes[1], whole.sizes[11], whole.sizes[13]], [6, null, null]);
  assert.deepEqual([whole.returned[1], whole.returned[11]], [[0, 3, 0, 0], [null, null, null, null]]);
  assert.equal(whole.rates[1], 50, 'la moyenne se refait sans elles');
  assert.equal(read.body.answer.lines[0].total, 50);

  // Réparti, une valeur tue ne se retrouve pas en ôtant les autres de l'ensemble.
  const mixed = await newProject(cookie);
  const from = (user, ua) => ({ ...at(user, 20), ua });
  await importEvents({ cookie }, mixed.id, [...many.map((user) => from(user, BROWSER)), ...Array.from({ length: 9 }, (_, i) => from(`i${i}`, IPHONE)), from('x', FIREFOX), from('y', FIREFOX)]);
  const split = await call('POST', url(mixed), { cookie, body: { name: 'Par navigateur', query: { ...query, breakdown: { by: [{ on: 'session', key: 'browser' }] } } } });
  const other = (await call('POST', `${API}/projects/${mixed.id}/shares`, { cookie, body: { locked: false, insight_id: split.body.id } })).body.share.token;
  const seen = (await call('GET', `${API}/shared/${other}/tiles/${(await call('GET', `${API}/shared/${other}`)).body.board.groups[0].tiles[0].id}/report`)).body.answer.retention;
  assert.deepEqual(seen.lines.map((line) => [line.labels, line.sizes[1]]), [[[], 17], [['Chrome'], 6]], 'Firefox se tait, et Safari avec lui');

  // Trois et trois : une autre valeur au moins se tait avec elles.
  const tied = await newProject(cookie);
  const ua = (name, version) => `Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36 ${name}/${version}`;
  await importEvents({ cookie }, tied.id, [['c', 20, BROWSER], ['i', 9, IPHONE], ['f', 3, FIREFOX], ['e', 3, ua('Edg', '130.0.0.0')]].flatMap(([name, n, agent]) => Array.from({ length: n }, (_, i) => from(`${name}${i}`, agent))));
  const quiet = await call('POST', url(tied), { cookie, body: { name: 'Par navigateur', query: { ...query, breakdown: { by: [{ on: 'session', key: 'browser' }] } } } });
  const third = (await call('POST', `${API}/projects/${tied.id}/shares`, { cookie, body: { locked: false, insight_id: quiet.body.id } })).body.share.token;
  const kept = (await call('GET', `${API}/shared/${third}/tiles/${(await call('GET', `${API}/shared/${third}`)).body.board.groups[0].tiles[0].id}/report`)).body.answer.retention;
  assert.deepEqual(kept.lines.map((line) => [line.labels, line.sizes[1]]), [[[], 35], [['Chrome'], 20]]);
});
