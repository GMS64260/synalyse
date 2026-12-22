// Entonnoirs (docs/analyses.md), comparés à une recherche de tous les chemins possibles, faite ici sur le même jeu
// d'essai ; personnes suivies d'une visite à l'autre ; ce que ferment le mode sans bandeau, un jeton et un lien.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { generateVisits, siteDay, SITE } from '../dev/fixtures.mjs';
import { API, BROWSER, call, importEvents, login, newProject, newToken } from './helpers.mjs';

const NOVEMBER = { from: '2026-11-01', to: '2026-11-30' };
const CART = 'Panier › Ajout';
const visits = generateVisits();
const pathOf = (url) => (url.slice(SITE.url.length) || '/').replace(/[?#].*$/, '');
const browserOf = (ua) => (ua.includes('Firefox') ? 'Firefox' : ua.includes('iPhone') ? 'Safari' : 'Chrome');

let cookie; let site;
const url = (project, path = '') => `${API}/projects/${project.id}/insights${path}`;
const preview = (project, query, { params = '', auth = { cookie } } = {}) =>
  call('POST', url(project, `/preview${params}`), { ...auth, body: { kind: 'funnel', period: NOVEMBER, ...query } });
async function answer(project, query, options) {
  const res = await preview(project, query, options);
  assert.equal(res.status, 200, JSON.stringify(res.body));
  return res.body;
}

const page = (path) => ({ page: path });
const cart = { events: [CART] };
const product = { events: ['$pageview'], filters: [{ on: 'page', key: 'path', op: 'starts_with', values: ['/produits/'] }] };
/** Étape du jeu d'essai : sa définition, et ce qui la remplit. */
const STEPS = {
  home: [page('/'), (a) => a.type === 'page' && pathOf(a.url) === '/'],
  list: [page('/produits'), (a) => a.type === 'page' && pathOf(a.url) === '/produits'],
  product: [product, (a) => a.type === 'page' && pathOf(a.url).startsWith('/produits/')],
  add: [cart, (a) => a.type === 'event'],
  cart: [page('/panier'), (a) => a.type === 'page' && pathOf(a.url) === '/panier'],
};

/** Tous les chemins d'une visite, puis le meilleur : le plus profond, arrivé le premier, parti le plus tard. */
function best(actions, wanted, { order = 'loose', seconds = Infinity } = {}) {
  let kept = [];
  const better = (one) => {
    if (one.length !== kept.length) return one.length > kept.length;
    const ends = (path) => [path.at(-1), -path[0], ...path];
    const [a, b] = [ends(one), ends(kept)];
    const at = a.findIndex((n, i) => n !== b[i]);
    return at >= 0 && a[at] < b[at];
  };
  const walk = (path, done) => {
    if (path.length && better(path)) kept = path;
    const from = path.length ? path.at(-1) + 1 : 0;
    for (let i = from; i < actions.length; i++) {
      if (path.length && order === 'strict' && i !== from) break;
      if (path.length && actions[i].ts - actions[path[0]].ts > seconds) break;
      wanted.forEach((fits, step) => {
        if ((order === 'any' ? !done.includes(step) : step === path.length) && fits(actions[i])) walk([...path, i], [...done, step]);
      });
    }
  };
  walk([], []);
  return kept.map((i) => actions[i].ts);
}
const median = (list) => {
  const all = [...list].sort((a, b) => a - b); const mid = all.length / 2;
  return all.length ? (all[Math.floor(mid - (all.length % 2 ? 0 : 0.5))] + all[Math.floor(mid)]) / 2 : null;
};
function reference(names, options = {}, list = visits) {
  const wanted = names.map((name) => STEPS[name][1]);
  const paths = list.map((v) => ({ day: siteDay(v.actions[0].ts), path: best(v.actions, wanted, options) }));
  const reached = names.map((_, i) => paths.filter(({ path }) => path.length > i).length);
  return {
    reached,
    median: names.slice(1).map((_, i) => median(paths.filter(({ path }) => path.length > i + 1).map(({ path }) => path[i + 1] - path[i]))),
    on: (day) => {
      const mine = paths.filter((one) => one.day === day && one.path.length);
      return [mine.length, mine.filter((one) => one.path.length === names.length).length];
    },
  };
}
const series = (names) => names.map((name) => STEPS[name][0]);

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  const events = visits.flatMap((v) => v.actions.map((a) => ({
    ts: a.ts * 1000, visitor: `v${v.id}`, ua: v.ua, u: a.url, r: v.referrer || undefined,
    ...(a.type === 'page' ? { ti: a.title } : { t: 'event', n: CART, p: { produit: a.n } }),
  })));
  for (let i = 0; i < events.length; i += 2000) {
    const res = await importEvents({ cookie }, site.id, events.slice(i, i + 2000));
    assert.equal(res.body.rejected, 0);
  }
});

test('une visite franchit les étapes que trouve une recherche de tous les chemins', async () => {
  const cases = [
    [['home', 'product', 'add', 'cart']],
    [['list', 'list', 'cart']],
    [['home', 'list'], { order: 'strict' }],
    [['list', 'product', 'add'], { order: 'strict' }],
    [['cart', 'list', 'add'], { order: 'any' }],
    [['home', 'add', 'cart'], { seconds: 240 }, { window: { n: 4, unit: 'minute' } }],
    [['product', 'cart'], { order: 'strict', seconds: 60 }, { window: { n: 1, unit: 'minute' } }],
  ];
  for (const [names, options = {}, more = {}] of cases) {
    const body = await answer(site, { series: series(names), order: options.order ?? 'loose', interval: 'day', ...more });
    const wanted = reference(names, options); const said = `${names} ${JSON.stringify(options)}`;
    const [whole] = body.funnel.lines;
    assert.ok(wanted.reached.at(-1) > 0, `cas sans intérêt : ${said}`);
    assert.deepEqual(whole.reached, wanted.reached, said);
    assert.deepEqual(body.funnel.steps, [...'ABCD'].slice(0, names.length));
    if (options.order !== 'any') assert.deepEqual(whole.median, wanted.median, said);
    body.axis.forEach((day, i) => {
      if (whole.entered[i] === null) return assert.ok(day < siteDay(visits[0].actions[0].ts), `${day} mesuré`);
      assert.deepEqual([whole.entered[i], whole.converted[i]], wanted.on(day), `${said} ${day}`);
      const rate = whole.entered[i] >= 5 ? whole.converted[i] * 100 / whole.entered[i] : null;
      return assert.equal(body.lines[0].values[i], rate, 'sous cinq entrées, un taux ne veut rien dire');
    });
    assert.equal(body.lines.length, 1);
    assert.equal(body.lines[0].total, wanted.reached.at(-1) * 100 / wanted.reached[0]);
    const bins = body.funnel.durations.reduce((n, bin) => n + bin.count, 0);
    assert.equal(bins, wanted.reached.at(-1), 'chaque durée tombe dans une tranche');
    assert.equal(body.funnel.unknown_visitors, null);
    assert.equal(whole.settled === null, !more.window);
  }
});

test('les conditions communes choisissent la visite, celles d\'une étape son événement', async () => {
  const names = ['list', 'add'];
  const saw = (path) => (v) => v.actions.some((a) => a.type === 'page' && pathOf(a.url) === path);
  const path = (op, ...values) => ({ on: 'page', key: 'path', op, values });
  const cases = [
    [[path('is', '/panier')], saw('/panier')],
    [[path('is_not', '/panier')], (v) => !saw('/panier')(v)],
    [[path('not_contains', 'lampe')], (v) => !v.actions.some((a) => pathOf(a.url).includes('lampe'))],
    [[path('is', '/panier'), { on: 'session', key: 'browser', op: 'is', values: ['Firefox'] }], (v) => saw('/panier')(v) && browserOf(v.ua) === 'Firefox'],
  ];
  for (const [filters, keep] of cases) {
    const wanted = reference(names, {}, visits.filter(keep)).reached;
    assert.ok(wanted[0] > 0);
    const where = await answer(site, { series: series(names), where: { groups: [{ filters }] } });
    assert.deepEqual(where.funnel.lines[0].reached, wanted, JSON.stringify(filters));
  }
  const either = await answer(site, { series: series(names), where: { groups: [{ match: 'any', filters: [cases[0][0][0], cases[3][0][1]] }] } });
  assert.deepEqual(either.funnel.lines[0].reached, reference(names, {}, visits.filter((v) => saw('/panier')(v) || browserOf(v.ua) === 'Firefox')).reached);
  // Un filtre de l'audience et une condition sur la visite, à une étape.
  const filtered = await answer(site, { series: series(names) }, { params: '?browser=Firefox&page=/panier' });
  assert.deepEqual(filtered.funnel.lines[0].reached, reference(names, {}, visits.filter(cases[3][1])).reached);
  const second = await answer(site, { series: [STEPS.list[0], { ...cart, filters: [cases[3][0][1]] }] });
  const [all, firefox] = [reference(names).reached, reference(names, {}, visits.filter((v) => browserOf(v.ua) === 'Firefox')).reached];
  assert.deepEqual(second.funnel.lines[0].reached, [all[0], firefox[1]], 'une condition d\'étape ne filtre pas les autres étapes');
});

test('une exclusion fait sortir la visite, et se dit', async () => {
  const list = visits.filter((v) => {
    const path = best(v.actions, [STEPS.home[1], STEPS.cart[1]]);
    if (!path.length) return false;
    const until = path[1] ?? Infinity;
    return v.actions.some((a) => STEPS.add[1](a) && a.ts > path[0] && a.ts < until);
  });
  const names = ['home', 'cart'];
  const body = await answer(site, { series: series(names), exclude: [{ what: cart }] });
  assert.ok(list.length > 0);
  assert.equal(body.funnel.excluded, list.length);
  assert.deepEqual(body.funnel.lines[0].reached, reference(names, {}, visits.filter((v) => !list.includes(v))).reached);
});

test('une répartition donne une ligne par valeur, et réunit le reste', async () => {
  const names = ['home', 'product', 'add'];
  const of = (browser) => reference(names, {}, visits.filter((v) => browserOf(v.ua) === browser)).reached;
  const body = await answer(site, { series: series(names), breakdown: { by: [{ on: 'session', key: 'browser' }], limit: 2 } });
  const [whole, ...lines] = body.funnel.lines;
  assert.deepEqual(whole.reached, reference(names).reached);
  assert.deepEqual(lines.map((line) => line.rest), [false, false, true]);
  const ranked = ['Chrome', 'Firefox', 'Safari'].sort((a, b) => of(b)[0] - of(a)[0]);
  assert.deepEqual(lines.slice(0, 2).map((line) => line.labels), ranked.slice(0, 2).map((one) => [one]));
  lines.forEach((line, i) => assert.deepEqual(line.reached, of(ranked[i])));
  assert.deepEqual(body.lines.map((line) => [line.id, ...line.labels]), [['rate', ranked[0]], ['rate', ranked[1]], ['rate']]);
  assert.equal(body.funnel.valued_at[0], whole.reached[0]);

  // Une propriété qui n'est donnée qu'à la dernière étape vient de là.
  const by = { by: [{ on: 'event', key: 'produit' }] };
  const late = await answer(site, { series: series(names), breakdown: by });
  assert.deepEqual(late.funnel.valued_at, [whole.reached[0] - whole.reached[2], 0, whole.reached[2]]);
  const step = await answer(site, { series: series(names), breakdown: by, attribution: 'step', at: 'C' });
  const values = step.funnel.lines.slice(1);
  assert.ok(values.length > 2 && values.every((line) => line.labels[0] && line.reached[0] === line.reached[2]));
  assert.equal(values.reduce((n, line) => n + line.reached[2], 0), whole.reached[2]);
  const every = await answer(site, { series: series(names), breakdown: { by: [{ on: 'session', key: 'browser' }] }, attribution: 'every' });
  assert.deepEqual(every.funnel.lines.slice(1).map((line) => line.reached), ranked.map(of));
});

test('une période se compare à celle d\'avant, sur les mêmes valeurs', async () => {
  const names = ['home', 'add'];
  const week = (from, to) => visits.filter((v) => { const day = siteDay(v.actions[0].ts); return day >= from && day <= to; });
  const body = await answer(site, {
    series: series(names), compare: 'previous', interval: 'day', period: { from: '2026-11-16', to: '2026-11-22' },
    breakdown: { by: [{ on: 'session', key: 'browser' }] },
  });
  const before = reference(names, {}, week('2026-11-09', '2026-11-15')).reached;
  assert.deepEqual([body.compared.from, body.compared.to], ['2026-11-09', '2026-11-15']);
  assert.deepEqual(body.funnel.lines[0].previous, before);
  const chrome = body.funnel.lines.find((line) => line.labels[0] === 'Chrome');
  const past = reference(names, {}, week('2026-11-09', '2026-11-15').filter((v) => browserOf(v.ua) === 'Chrome')).reached;
  assert.deepEqual(chrome.previous, past);
  const rate = body.lines.find((line) => line.labels[0] === 'Chrome');
  assert.equal(rate.previous.total, past[1] * 100 / past[0]);
});

test('une personne reconnue se suit d\'une visite à l\'autre, dans le délai', async () => {
  const shop = await newProject(cookie);
  const now = Date.now(); const DAY = 86_400_000;
  const at = (user, days, path, more = {}) => ({
    visitor: `v-${user}-${days}`, ...(user.startsWith('x') ? {} : { user }), ts: now - days * DAY, u: `https://demo.test${path}`, ua: BROWSER, ...more,
  });
  const res = await importEvents({ cookie }, shop.id, [
    at('ana', 60, '/essai'), at('ana', 55, '/achat'),
    at('bob', 60, '/essai'), at('bob', 30, '/achat'),
    at('cam', 58, '/essai'), at('cam', 20, '/essai'), at('cam', 19, '/achat'),
    at('dan', 3, '/essai'),
    at('eve', 50, '/achat'), at('eve', 49, '/essai'),
    at('x1', 40, '/essai'), at('x2', 39, '/essai'), at('x3', 38, '/achat'),
  ]);
  assert.equal(res.body.rejected, 0);
  const query = { series: [page('/essai'), page('/achat')], across: 'visitor', period: '90d', interval: 'month' };
  const body = await answer(shop, query);
  const [whole] = body.funnel.lines;
  assert.deepEqual(whole.reached, [5, 2], 'Bob a dépassé quatorze jours');
  assert.deepEqual(whole.settled, [4, 2], 'Dan a encore le temps');
  assert.deepEqual([body.funnel.running, body.funnel.unknown_visitors], [1, 2]);
  assert.deepEqual(whole.median, [3 * DAY / 1000]);
  assert.ok(whole.entered.reduce((n, count) => n + count, 0) >= 5);
  const long = await answer(shop, { ...query, window: { n: 45, unit: 'day' } });
  assert.deepEqual(long.funnel.lines[0].reached, [5, 3]);
  // Par visite, chaque étape est dans une autre : personne n'aboutit.
  const visit = await answer(shop, { ...query, across: 'visit' });
  assert.deepEqual(visit.funnel.lines[0].reached, [8, 0]);
  // La suite compte même après la période ; le chemin est celui qui commence pendant elle.
  const day = (days) => siteDay((now - days * DAY) / 1000);
  const early = await answer(shop, { ...query, period: { from: day(61), to: day(57) } });
  assert.deepEqual(early.funnel.lines[0].reached, [3, 1]);
});

test('où vont ceux qui s\'arrêtent à une étape', async () => {
  const names = ['home', 'product', 'add'];
  const next = (step, { query = {}, params = '', auth = { cookie } } = {}) => call('POST', url(site, `/next?step=${step}${params}`), { ...auth, body: { kind: 'funnel', period: NOVEMBER, series: series(names), ...query } });
  for (const [rank, step] of [[0, 'A'], [1, 'B']]) {
    const stops = visits.map((v) => [v, best(v.actions, names.map((name) => STEPS[name][1]))]).filter(([, path]) => path.length === rank + 1);
    const pages = new Map();
    for (const [v, path] of stops) {
      const after = v.actions.find((a) => a.type === 'page' && a.ts > path.at(-1));
      const seen = after ? pathOf(after.url) : null;
      pages.set(seen, (pages.get(seen) ?? 0) + 1);
    }
    const left = pages.get(null) ?? 0;
    pages.delete(null);
    const ranked = [...pages].map(([path, n]) => ({ path, count: n })).sort((a, b) => b.count - a.count || (a.path < b.path ? -1 : 1));
    const { status, body } = await next(step);
    assert.equal(status, 200, JSON.stringify(body));
    assert.ok(stops.length > 0);
    assert.deepEqual(body, { stopped: stops.length, left, pages: ranked.slice(0, 5), others: ranked.slice(5).reduce((n, one) => n + one.count, 0) });
  }
  // La répartition n'y change rien, un filtre si.
  const split = { breakdown: { by: [{ on: 'session', key: 'browser' }] }, attribution: 'every' };
  assert.deepEqual((await next('A', { query: split })).body, (await next('A')).body);
  assert.ok((await next('A', { params: '&browser=Firefox' })).body.stopped < (await next('A')).body.stopped);
  assert.equal((await next('A', { query: { across: 'visitor' } })).status, 200);
  for (const step of ['C', 'Z', '']) assert.equal((await next(step)).status, 400, step);
  assert.equal((await next('A', { query: { kind: 'trends' } })).status, 400);
  const { token } = await newToken(cookie, site.id, 'read');
  assert.equal((await next('A', { auth: { token } })).status, 200);
  const secret = { exclude: [{ what: { ...cart, filters: [{ on: 'event', key: 'produit', op: 'is', values: ['tapis-laine'] }] } }] };
  assert.equal((await next('A', { auth: { token }, query: secret })).status, 403);
});

/** Un site neuf et ses événements : [visiteur, jours et secondes avant maintenant, page ou événement, le reste]. */
async function shopWith(events) {
  const shop = await newProject(cookie);
  const now = Math.floor(Date.now() / 86_400_000) * 86_400_000 - 43_200_000;
  const res = await importEvents({ cookie }, shop.id, events.map(([who, days, seconds, what, more = {}]) => ({
    visitor: `v-${who}-${days}`, user: who, ts: now - days * 86_400_000 + seconds * 1000, u: `https://demo.test${what.startsWith('/') ? what : '/'}`, ua: BROWSER,
    ...(what.startsWith('/') ? {} : { t: 'event', n: what }), ...more,
  })));
  assert.equal(res.body.rejected, 0, JSON.stringify(res.body));
  return { shop, day: (days) => siteDay((now - days * 86_400_000) / 1000) };
}
const crowd = (n, make) => Array.from({ length: n }, (_, i) => make(`p${i}`)).flat();

test('une personne compte une fois par pas, même entrée deux fois à plus d\'un délai', async () => {
  const { shop, day } = await shopWith(crowd(8, (who) => [[who, 30, 0, '/essai'], [who, 10, 0, '/essai'], [who, 9, 0, '/achat']]));
  const query = { series: [page('/essai'), page('/achat')], across: 'visitor', window: { n: 3, unit: 'day' } };
  const [whole] = (await answer(shop, { ...query, period: { from: day(30), to: day(0) }, interval: 'month' })).funnel.lines;
  assert.deepEqual(whole.reached, [8, 8]);
  // Les deux entrées tombent dans un mois ou dans deux, selon le jour de l'essai.
  const months = new Set([day(30), day(10)].map((one) => one.slice(0, 7))).size;
  assert.equal(whole.entered.reduce((n, one) => n + (one ?? 0), 0), 8 * months);
  assert.equal(whole.converted.reduce((n, one) => n + (one ?? 0), 0), 8);
  // Entré il y a longtemps et hier : il a encore le temps.
  const again = await shopWith(crowd(6, (who) => [[who, 25, 0, '/essai'], [who, 1, 0, '/essai']]));
  const body = await answer(again.shop, { ...query, period: '30d' });
  assert.deepEqual([body.funnel.running, body.funnel.lines[0].settled], [6, [6, 0]]);
});

test('au même instant, une étape large ne prend pas la place d\'une autre', async () => {
  const { shop } = await shopWith(crowd(40, (who) => [[who, 5, 0, 'Ouverture'], [who, 5, 0, '/merci'], [who, 5, 0, 'Commande']]));
  const steps = async (...list) => (await answer(shop, { series: list, period: '30d' })).funnel.lines[0].reached;
  const [open, thanks, order] = [{ events: ['Ouverture'] }, page('/merci'), { events: ['Commande'] }];
  for (const list of [[open, thanks, order], [{}, thanks, order], [order, {}, open], [{ events: ['Ouverture', '$pageview'] }, thanks], [{}, {}, {}]]) {
    assert.deepEqual(await steps(...list), list.map(() => 40), JSON.stringify(list));
  }
  assert.deepEqual(await steps({}, {}, {}, {}), [40, 40, 40, 0], 'un événement ne sert qu\'une fois');
});

test('une répartition montre les valeurs qui comptent le plus d\'entrées', async () => {
  const { shop } = await shopWith([
    ['ancien', 20, 0, '/ailleurs'],
    ...crowd(20, (who) => [[who, 8, 0, '/essai'], [who, 6, 0, '/achat', { u: 'https://demo.test/achat?utm_campaign=noel' }]]),
    ...Array.from({ length: 12 }, (_, n) => [0, 1].map((i) => [`petit${n}-${i}`, 8, 0, '/essai', { u: `https://demo.test/essai?utm_campaign=petite${n}` }])).flat(),
    // Jamais entrés : ils ne prennent la place de personne.
    ...Array.from({ length: 12 }, (_, n) => [0, 1, 2].map((i) => [`dehors${n}-${i}`, 8, 0, '/achat', { u: `https://demo.test/achat?utm_campaign=dehors${n}` }])).flat(),
  ]);
  const query = { series: [page('/essai'), page('/achat')], across: 'visitor', period: '30d', breakdown: { by: [{ on: 'session', key: 'utm_campaign' }], limit: 3 } };
  const body = await answer(shop, query);
  const [whole, first, ...others] = body.funnel.lines;
  assert.deepEqual([whole.reached, first.labels, first.reached], [[44, 20], ['noel'], [20, 20]]);
  assert.equal(others.length, 3);
  assert.ok(others.every((line) => line.rest || line.labels[0].startsWith('petite')), JSON.stringify(others));
  assert.equal(others.at(-1).rest, true);
  assert.equal([first, ...others].reduce((n, line) => n + line.reached[0], 0), 44);
  assert.equal(body.funnel.more_values, false);
  const every = await answer(shop, { ...query, attribution: 'every' });
  assert.ok(every.funnel.more_values && every.funnel.lines.every((line) => !line.rest), JSON.stringify(every.funnel.lines));
  // Rien sur la période, tout sur celle d'avant : l'écart se lit quand même.
  const past = await answer(shop, { ...query, period: '7d', compare: 'previous', across: 'visit' });
  assert.ok(past.lines.length > 0 && past.funnel.lines[0].previous[0] > 0, JSON.stringify(past.funnel.lines));
});

test('les valeurs montrées sont les bonnes, même quand la base en voit de plus fréquentes', async () => {
  const shop = await newProject(cookie);
  const base = Date.now() - 86_400_000;
  // Deux portes d'entrée, puis trente rubriques que tout le monde parcourt.
  const visit = (who) => [who % 3 ? '/guide' : '/blog', ...Array.from({ length: 30 }, (_, i) => `/rubrique-${i}`)]
    .map((path, i) => ({ visitor: `v${who}`, ts: base + who * 1000 + i * 5000, u: `https://demo.test${path}`, ua: BROWSER }));
  const sent = Array.from({ length: 12 }, (_, who) => visit(who)).flat();
  assert.equal((await importEvents({ cookie }, shop.id, sent)).body.rejected, 0);
  const series = [{ events: ['$pageview'] }, { events: ['Commande'] }];
  const ask = (more) => answer(shop, { series, period: '30d', breakdown: { by: [{ on: 'page', key: 'path' }], limit: 2 }, ...more });
  const lines = (found) => found.funnel.lines.map((line) => [line.rest ? 'reste' : line.labels[0] ?? '', line.reached[0]]);
  assert.deepEqual(lines(await ask({})), [['', 12], ['/guide', 8], ['/blog', 4]]);
  // Dans n'importe quelle visite, la même page du début à la fin : trente-deux valeurs, deux montrées.
  const each = await ask({ attribution: 'every' });
  assert.deepEqual([each.funnel.lines.length, each.funnel.lines[1].reached[0], each.funnel.more_values], [3, 12, true]);
  // Une exclusion vide toutes les valeurs, sauf celle de la page exclue, vue en dernier : elle seule doit se montrer.
  const left = await ask({ attribution: 'every', exclude: [{ what: page('/rubrique-29') }], breakdown: { by: [{ on: 'page', key: 'path' }], limit: 1 } });
  assert.deepEqual([lines(left), left.funnel.more_values], [[['', 0], ['/rubrique-29', 12]], false]);
});

test('une étape suivante sans la première ne compte pour aucune valeur', async () => {
  const shop = await newProject(cookie);
  const ts = Date.now() - 86_400_000;
  const act = (visitor, n, seconds, montant) => ({ visitor, ts: ts + seconds * 1000, u: 'https://demo.test/', t: 'event', n, p: { offre: montant }, ua: BROWSER });
  const sent = [act('a', 'Voir', 0, 'x'), act('a', 'Payer', 5, 'y'), act('b', 'Voir', 0, 'x'), act('c', 'Payer', 9, 'y')];
  assert.equal((await importEvents({ cookie }, shop.id, sent)).body.rejected, 0);
  const query = { series: [{ events: ['Voir'] }, { events: ['Payer'] }], period: '30d', breakdown: { by: [{ on: 'event', key: 'offre' }] } };
  const found = await answer(shop, { ...query, attribution: 'last' });
  assert.deepEqual(found.funnel.lines.map((line) => [line.labels[0] ?? '', line.reached]), [['', [2, 1]], ['x', [1, 0]], ['y', [1, 1]]]);
});

test('à la suite : une action du même instant que la première étape a pu la précéder', async () => {
  const shop = await newProject(cookie);
  const ts = Math.floor(Date.now() / 1000) * 1000 - 86_400_000;
  const act = (visitor, name, seconds) => ({ visitor, ts: ts + seconds * 1000, u: `https://demo.test${name[0] === '/' ? name : '/'}`, ...(name[0] === '/' ? {} : { t: 'event', n: name }), ua: BROWSER });
  const sent = [act('a', 'Clic', 0), act('a', '/un', 0), act('a', '/deux', 5), act('b', '/un', 0), act('b', 'Clic', 3), act('b', '/deux', 5)];
  assert.equal((await importEvents({ cookie }, shop.id, sent)).body.rejected, 0);
  const found = await answer(shop, { series: [page('/un'), page('/deux')], order: 'strict', period: '30d' });
  assert.deepEqual(found.funnel.lines[0].reached, [2, 1]);
});

test('une exclusion fait aussi sortir de l\'évolution', async () => {
  const { shop } = await shopWith(crowd(8, (who) => [[who, 12, 0, '/essai'], [who, 12, 60, 'Remboursement'], [who, 2, 0, '/essai']]));
  const body = await answer(shop, { series: [page('/essai'), page('/achat')], across: 'visitor', period: '30d', interval: 'day', exclude: [{ what: { events: ['Remboursement'] } }] });
  const [whole] = body.funnel.lines;
  assert.equal(whole.reached[0] + body.funnel.excluded, 8);
  assert.equal(whole.entered.reduce((n, one) => n + (one ?? 0), 0), whole.reached[0]);
});

test('la liste des analyses se lit par type', async () => {
  const shop = await newProject(cookie);
  for (const [name, query] of [['Suite', { kind: 'funnel', series: [page('/a'), page('/b')] }], ['Courbe', { kind: 'trends', series: [{}] }]]) {
    assert.equal((await call('POST', url(shop), { cookie, body: { name, query } })).status, 200);
  }
  const names = async (params) => (await call('GET', url(shop, params), { cookie })).body.insights.map((one) => one.name);
  assert.deepEqual(await names('?kind=funnel'), ['Suite']);
  assert.deepEqual(await names('?kind=retention'), []);
  assert.deepEqual(await names(''), ['Courbe', 'Suite']);
});

test('ce qui n\'a pas de sens est refusé, avec une phrase', async () => {
  const two = [page('/a'), page('/b')];
  const cases = [
    [{ series: [page('/a')] }, 'au moins deux étapes'],
    [{ series: Array(13).fill(page('/a')) }, 'au plus 12 étapes'],
    [{ series: Array(9).fill(page('/a')), order: 'any' }, 'au plus 8 étapes'],
    [{ series: [page('/a'), { page: 'b' }] }, 'Étape 2 : une page se désigne'],
    [{ series: [page('/a'), { page: '/b', math: 'visitors' }] }, 'Étape 2'],
    [{ series: two, window: { n: 91, unit: 'day' } }, '90 jours'],
    [{ series: two, exclude: [{ what: {} }] }, 'Exclusion : choisissez'],
    [{ series: two, exclude: [{ what: page('/c'), after: 'B', before: 'A' }] }, 'étape suivante'],
    [{ series: two, order: 'strict', exclude: [{ what: page('/c') }] }, 'Une exclusion demande'],
    [{ series: two, timing: { from: 'B', to: 'B' } }, 'Une durée va'],
    [{ series: two, breakdown: { by: [{ on: 'session', key: 'os' }] }, attribution: 'step' }, 'Choisissez l\'étape'],
    [{ series: [page('/a'), { goal: 987654321 }] }, 'Étape 2 : Objectif supprimé'],
    [{ series: two, exclude: [{ what: { goal: 987654321 } }] }, 'Exclusion : Objectif supprimé'],
  ];
  for (const [query, said] of cases) {
    const { status, body } = await preview(site, query);
    assert.equal(status, 400, JSON.stringify(query));
    assert.ok(body.error.message.includes(said), `${said} : ${body.error.message}`);
  }
  assert.ok([400, 422].includes((await preview(site, { series: two, bidule: 1 })).status), 'une option inconnue ne se perd pas');
});

test('ce que lit une exclusion demande les mêmes droits que le reste', async () => {
  const { token } = await newToken(cookie, site.id, 'read');
  const query = { series: series(['home', 'add']) };
  assert.equal((await preview(site, query, { auth: { token } })).status, 200);
  const secret = { what: { ...cart, filters: [{ on: 'event', key: 'produit', op: 'is', values: ['tapis-laine'] }] } };
  assert.equal((await preview(site, { ...query, exclude: [secret] }, { auth: { token } })).status, 403);
  assert.equal((await preview(site, { ...query, breakdown: { by: [{ on: 'event', key: 'produit' }] } }, { auth: { token } })).status, 403);
});

test('sans bandeau : des nombres à la dizaine, et aucun réglage qui isole quelqu\'un', async () => {
  const names = ['home', 'list', 'cart'];
  const plain = await answer(site, { series: series(names) });
  const res = await call('PATCH', `${API}/projects/${site.id}`, { cookie, body: { exempt_mode: true } });
  assert.equal(res.status, 200, JSON.stringify(res.body));
  try {
    const body = await answer(site, { series: series(names), compare: 'previous' });
    const [whole] = body.funnel.lines;
    assert.ok(body.rounded);
    assert.deepEqual(whole.reached, plain.funnel.lines[0].reached.map((n) => Math.floor((n + 5) / 10) * 10));
    assert.ok(whole.entered.concat(whole.converted).every((n) => n === null || n % 10 === 0));
    assert.deepEqual([whole.average, whole.settled, body.funnel.durations, body.funnel.running], [[null, null], null, [], null]);
    const shorter = await answer(site, { series: series(names.slice(0, 2)) });
    assert.deepEqual(shorter.funnel.lines[0].reached, whole.reached.slice(0, 2));
    assert.deepEqual(shorter.funnel.lines[0].median, whole.median.slice(0, 1), 'l\'étape ajoutée ne change rien aux autres');
    const onward = await call('POST', url(site, '/next?step=B'), { cookie, body: { kind: 'funnel', period: NOVEMBER, series: series(names) } });
    assert.equal(onward.status, 403, 'la suite d\'une étape dirait si une page a été vue');
    const two = series(['home', 'cart']);
    for (const more of [
      { across: 'visitor' }, { order: 'any' }, { order: 'strict' }, { window: { n: 1, unit: 'hour' } }, { timing: { from: 'A', to: 'B' } },
      { exclude: [{ what: cart }] }, { breakdown: { by: [{ on: 'session', key: 'browser' }] } }, { series: [{}, page('/')] }, { series: [product, page('/')] },
      { series: [{ events: [CART, '$pageview'] }, page('/')] }, { where: { groups: [{ filters: [{ on: 'session', key: 'browser', op: 'set' }] }] } },
    ]) {
      assert.equal((await preview(site, { series: two, ...more })).status, 403, JSON.stringify(more));
    }
  } finally {
    await call('PATCH', `${API}/projects/${site.id}`, { cookie, body: { exempt_mode: false } });
  }
});

test('un lien de partage ne dit rien d\'une exclusion, et son objectif reste gardé', async () => {
  const goal = (await call('POST', `${API}/projects/${site.id}/goals`, { cookie, body: { name: 'Remboursement', kind: 'page', value: '/panier' } })).body;
  const query = {
    kind: 'funnel', period: NOVEMBER, series: [{ events: ['$pageview'] }, cart], exclude: [{ what: { goal: goal.id } }],
    breakdown: { by: [{ on: 'session', key: 'browser' }] },
  };
  const saved = await call('POST', url(site), { cookie, body: { name: 'Panier rempli', query } });
  assert.equal(saved.status, 200, JSON.stringify(saved.body));
  const link = await call('POST', `${API}/projects/${site.id}/shares`, { cookie, body: { locked: false, insight_id: saved.body.id } });
  assert.equal(link.status, 200, JSON.stringify(link.body));
  const { token } = link.body.share;
  const open = await call('GET', `${API}/shared/${token}`);
  assert.equal(open.status, 200, JSON.stringify(open.body));
  const [tile] = open.body.board.groups[0].tiles;
  assert.equal(tile.closed, false);
  assert.equal(JSON.stringify(open.body).includes('Remboursement'), false);
  assert.equal('exclude' in tile.insight.query, false);
  assert.equal(tile.insight.filtered, true, 'le lecteur sait que tout n\'est pas compté');
  const read = await call('GET', `${API}/shared/${token}/tiles/${tile.id}/report`);
  assert.equal(read.status, 200, JSON.stringify(read.body));
  assert.ok(read.body.answer.funnel.lines[0].reached[0] > 0);
  assert.deepEqual(read.body.answer.funnel.durations, [], 'les durées ne sortent que si elles se montrent');
  // L'objectif de l'exclusion change ce que le lien montre : seul qui gère les liens peut le changer.
  const { token: admin } = await newToken(cookie, site.id, 'admin');
  const change = await call('DELETE', `${API}/projects/${site.id}/goals/${goal.id}`, { token: admin });
  assert.equal(change.status, 403, JSON.stringify(change.body));
});

test('un lien de partage ne laisse pas retrouver la durée d\'une seule visite', async () => {
  const shop = await newProject(cookie);
  const firefox = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';
  const base = Date.now() - 86_400_000;
  const visit = (who, ua, seconds) => [['/', 0], ['/fin', seconds]].map(([path, after]) => ({ visitor: `v${who}`, ts: base + who * 1000 + after * 1000, u: `https://demo.test${path}`, ua }));
  const sent = [...Array.from({ length: 11 }, (_, i) => visit(i, BROWSER, 30 + i)), visit(20, firefox, 437)].flat();
  assert.equal((await importEvents({ cookie }, shop.id, sent)).body.rejected, 0);
  const shared = async (query) => {
    const saved = await call('POST', url(shop), { cookie, body: { name: 'Durées', query: { kind: 'funnel', series: [{ events: ['$pageview'] }, { events: ['$pageview'] }], period: '30d', ...query } } });
    assert.equal(saved.status, 200, JSON.stringify(saved.body));
    const link = await call('POST', `${API}/projects/${shop.id}/shares`, { cookie, body: { locked: false, insight_id: saved.body.id } });
    assert.equal(link.status, 200, JSON.stringify(link.body));
    const open = await call('GET', `${API}/shared/${link.body.share.token}`);
    return (await call('GET', `${API}/shared/${link.body.share.token}/tiles/${open.body.board.groups[0].tiles[0].id}/report`)).body.answer.funnel;
  };
  const split = await shared({ breakdown: { by: [{ on: 'session', key: 'browser' }] } });
  assert.deepEqual(split.lines.map((line) => [line.labels, line.reached, line.average[0]]), [[[], [12, 12], null], [['Chrome'], [11, 11], 35]]);
  assert.ok(split.lines[0].median[0] > 0, 'une médiane ne se soustrait pas');
  const whole = await shared({});
  assert.ok(whole.lines[0].average[0] > 60, 'sans répartition, rien ne se retrouve');
});
