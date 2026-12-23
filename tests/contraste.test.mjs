// Ce qui distingue ceux qui vont au bout d'un entonnoir (docs/analyses.md) : chaque écart est comparé à un compte fait
// ici, personne par personne, et à un test exact écrit à part ; puis ce que ferment un jeton et le mode sans bandeau.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { siteDay } from '../dev/fixtures.mjs';
import { API, BROWSER, call, importEvents, login, newProject, newToken } from './helpers.mjs';

const DAY = 86_400_000;
const MINUTE = 60_000;
const NOW = Date.now();
const FIREFOX = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';

let cookie; let site;
const url = (project, path = '/contrast') => `${API}/projects/${project.id}/insights${path}`;
const ask = (query, more = {}, { project = site, auth = { cookie }, params = '' } = {}) => call('POST', `${url(project)}${params}`, { ...auth, body: { query, ...more } });
async function contrast(query, more, options) {
  const { status, body } = await ask(query, more, options);
  assert.equal(status, 200, JSON.stringify(body));
  return body;
}

let seed = 4_211;
const draw = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
const dayOf = (ts) => siteDay(ts / 1000);
const ago = (days) => dayOf(NOW - days * DAY);
const period = { from: ago(25), to: ago(4) };

/** Des visites : elles entrent par « / », et vont plus souvent au bout après « /tarifs » ou avec Firefox. */
const people = Array.from({ length: 420 }, (_, who) => {
  const known = who % 4 !== 0; const quick = draw() < 0.4; const plan = ['essai', 'pro'][who % 2];
  const visits = Array.from({ length: 1 + Math.floor(draw() * 3) }, (_, n) => {
    const start = Date.parse(`${ago(24 - n * 6 - Math.floor(draw() * 5))}T08:00:00Z`) + Math.floor(draw() * 300) * MINUTE;
    const actions = [{ page: draw() < 0.9 ? '/' : '/blog' }];
    const prices = draw() < 0.45;
    if (prices) actions.push({ page: '/tarifs' });
    if (draw() < 0.35) actions.push({ page: '/aide' });
    if (draw() < 0.3) actions.push({ event: 'Devis', offre: prices ? 'or' : 'argent', url: 'x'.repeat(300) });
    if (draw() < 0.2) actions.push({ page: '/' });
    if (draw() < (prices ? 0.5 : 0.12) + (quick ? 0.25 : 0)) actions.push({ event: 'Commande' });
    if (draw() < 0.3) actions.push({ page: '/merci' });
    return { who: `p${who}`, known, plan, browser: quick ? 'Firefox' : 'Chrome', start, day: dayOf(start), actions: actions.map((one, i) => ({ ...one, ts: start + i * 2 * MINUTE })) };
  });
  return visits.sort((a, b) => a.start - b.start);
});

/** Chance que le hasard donne un écart au moins aussi grand, par somme directe. */
function chance(a, c, n, m) {
  if (a / n < c / m) return chance(c, a, m, n);
  const log = (n, k) => { let sum = 0; for (let i = 1; i <= k; i += 1) sum += Math.log((n - k + i) / i); return sum; };
  let tail = 0;
  for (let x = a; x <= Math.min(n, a + c); x += 1) tail += Math.exp(log(n, x) + log(m, a + c - x) - log(n + m, a + c));
  return Math.min(1, 2 * tail);
}

const isFirst = (one) => one.page === '/';
const isLast = (one) => one.event === 'Commande';
/** Le parcours de chacun : une visite, ou une personne qui a tant de jours pour finir. Avec un délai, seules comptent les
 *  entrées qui l'ont eu en entier : `late` en rend les autres. */
function courses(across, days, late = false) {
  const lists = across === 'visit' ? people.flat().filter((visit) => visit.day >= period.from && visit.day <= period.to).map((visit) => ({ visits: [visit], known: true }))
    : people.filter(([visit]) => visit.known).map((visits) => ({ visits }));
  return lists.flatMap(({ visits }) => {
    const all = visits.flatMap((visit) => visit.actions.map((one) => ({ ...one, visit }))).sort((a, b) => a.ts - b.ts);
    const span = days ? days * DAY : Infinity;
    const begun = all.filter((one) => isFirst(one) && one.visit.day >= period.from && one.visit.day <= period.to);
    const starts = begun.filter((one) => !days || one.ts + span <= NOW);
    if (late) return begun.length && !starts.length ? [visits] : [];
    if (!starts.length) return [];
    const end = all.find((one) => isLast(one) && starts.some((start) => start.ts < one.ts && one.ts - start.ts <= span));
    const start = end ? starts.findLast((one) => one.ts < end.ts) : starts[0];
    const until = end ? end.ts : start.ts + span + 1;
    return [{ done: Boolean(end), visit: start.visit, way: all.filter((one) => one.ts > start.ts && one.ts < until && !isFirst(one) && !isLast(one)) }];
  });
}

/** Les écarts attendus : `traits` donne ceux d'un parcours, chacun en `[on, key, value]`. */
function expected(list, traits) {
  const of = { done: list.filter((one) => one.done).length, lost: list.filter((one) => !one.done).length };
  const seen = new Map();
  for (const one of list) for (const trait of new Set(traits(one).map((trait) => JSON.stringify(trait)))) {
    const found = seen.get(trait) ?? { done: 0, lost: 0 };
    found[one.done ? 'done' : 'lost'] += 1; seen.set(trait, found);
  }
  const compared = [...seen].filter(([, { done, lost }]) => done + lost >= 10);
  const gap = ({ done, lost }) => Math.abs(done / of.done - lost / of.lost);
  const lines = compared.filter(([, one]) => gap(one) >= 0.02 && chance(one.done, one.lost, of.done, of.lost) < Math.min(0.001, 0.05 / compared.length))
    .sort(([, a], [, b]) => gap(b) - gap(a)).map(([trait, one]) => { const [on, key, value] = JSON.parse(trait); return { on, ...(key ? { key } : {}), value, ...one }; });
  return { ...of, recent: null, compared: compared.length, lines };
}

const actions = ({ way }) => way.map((one) => (one.page ? ['page', '', one.page] : ['event', '', one.event]));
const funnel = (more = {}) => ({ kind: 'funnel', series: [{ page: '/' }, { events: ['Commande'] }], period, ...more });

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  const events = people.flat().flatMap((visit) => visit.actions.map((one) => ({
    ts: one.ts, visitor: `${visit.who}${visit.known ? '' : `-${visit.day}`}`, ...(visit.known ? { user: visit.who, traits: { plan: visit.plan, numero: visit.who } } : {}),
    ua: visit.browser === 'Firefox' ? FIREFOX : BROWSER, u: `https://demo.test${one.page ?? '/fiche'}`, ...(one.event ? { t: 'event', n: one.event, p: { offre: one.offre, url: one.url, liste: [1, 2] } } : {}),
  })));
  const res = await importEvents({ cookie }, site.id, events.sort((a, b) => a.ts - b.ts));
  assert.equal(res.body.rejected, 0, JSON.stringify(res.body));
});

test('les pages et les événements du chemin, visite par visite', async () => {
  const wanted = expected(courses('visit'), actions);
  assert.ok(wanted.lines.some((one) => one.value === '/tarifs') && !wanted.lines.some((one) => one.value === '/aide'), JSON.stringify(wanted));
  const found = await contrast(funnel());
  assert.deepEqual(found, wanted);
  assert.ok(found.lines.every((one) => one.value !== '/merci' || one.done === 0), 'ce qui suit la dernière étape n\'y mène pas');
  // Répartir l'entonnoir n'y change rien.
  assert.deepEqual(await contrast(funnel({ breakdown: { by: [{ on: 'session', key: 'browser' }] } })), wanted);
  // Autant que l'entonnoir en montre.
  const { funnel: { lines: [whole] } } = (await call('POST', url(site, '/preview'), { cookie, body: funnel() })).body;
  assert.deepEqual(whole.reached, [wanted.done + wanted.lost, wanted.done]);
});

test('une personne reconnue, d\'une visite à l\'autre, dans son délai', async () => {
  for (const days of [1, 7, 20]) {
    const recent = courses('visitor', days, true).length;
    assert.deepEqual(await contrast(funnel({ across: 'visitor', window: { n: days, unit: 'day' } })), { ...expected(courses('visitor', days), actions), recent }, `${days} jours`);
    assert.equal(recent > 20, days === 20, `${recent}`);
  }
});

test('ce qui a lieu après le délai n\'est plus en chemin, même dans une visite', async () => {
  const wanted = expected(courses('visit', 5 / 1440), actions);
  assert.notDeepEqual(wanted.lines, expected(courses('visit'), actions).lines);
  assert.deepEqual(await contrast(funnel({ window: { n: 5, unit: 'minute' } })), { ...wanted, recent: 0 });
});

test('la visite, la personne, et un événement', async () => {
  const visit = await contrast(funnel(), { among: 'visit' });
  const list = courses('visit');
  const browsers = expected(list, ({ visit }) => [['session', 'browser', visit.browser]]);
  assert.equal(browsers.lines.length, 2);
  assert.deepEqual(visit.lines.filter((one) => one.key === 'browser'), browsers.lines.filter((one) => one.value === 'Firefox'), 'Chrome est le reste');
  assert.ok(!visit.lines.some((one) => one.key === 'exit') && !visit.lines.some((one) => one.value === ''));

  const person = await contrast(funnel(), { among: 'person' });
  const plans = expected(list, ({ visit }) => (visit.known ? [['person', 'plan', visit.plan]] : []));
  assert.deepEqual([person.done, person.lost, person.compared, person.lines], [plans.done, plans.lost, 2, plans.lines], 'un numéro propre à chacun ne se compare pas');

  const event = await contrast(funnel(), { among: 'event', event: 'Devis' });
  assert.deepEqual(event, expected(list, ({ way }) => way.filter((one) => one.event === 'Devis').map((one) => ['property', 'offre', one.offre])));
  assert.ok(event.lines.length > 0);
});

test('conditions, étapes et filtres choisissent qui se compare', async () => {
  const only = courses('visit').filter(({ visit }) => visit.browser === 'Chrome');
  const wanted = expected(only, actions);
  const filters = [{ on: 'session', key: 'browser', op: 'is', values: ['Chrome'] }];
  assert.deepEqual(await contrast(funnel({ where: { groups: [{ filters }] } })), wanted);
  assert.deepEqual(await contrast(funnel(), {}, { params: '?browser=Chrome' }), wanted);
  assert.deepEqual(await contrast(funnel({ series: [{ page: '/', filters }, { events: ['Commande'] }] })), wanted, 'une condition de visite sur une étape ne cache pas la page');
  // Une page qui est une étape ne se compare pas : elle distingue par définition.
  const three = await contrast(funnel({ series: [{ page: '/' }, { page: '/tarifs' }, { events: ['Commande'] }] }));
  assert.ok(!three.lines.some((one) => one.value === '/tarifs'));
});

test('trop peu de monde d\'un côté : rien ne se compare', async () => {
  const none = await contrast(funnel({ series: [{ page: '/' }, { events: ['Jamais'] }] }));
  assert.deepEqual([none.done, none.compared, none.lines], [0, 0, []]);
  assert.ok(none.lost > 100);
});

test('les droits, et ce qui se refuse', async () => {
  const read = { token: (await newToken(cookie, site.id, 'read')).token }; const personal = { token: (await newToken(cookie, site.id, 'read_personal')).token };
  assert.equal((await ask(funnel(), {}, { auth: read })).status, 200);
  assert.equal((await ask(funnel(), { among: 'visit' }, { auth: read })).status, 200);
  for (const more of [{ among: 'person' }, { among: 'event', event: 'Devis' }]) {
    assert.equal((await ask(funnel(), more, { auth: read })).status, 403, JSON.stringify(more));
    assert.equal((await ask(funnel(), more, { auth: personal })).status, 200, JSON.stringify(more));
  }
  const secret = funnel({ where: { groups: [{ filters: [{ on: 'person', key: 'numero', op: 'is', values: ['p1'] }] }] } });
  assert.equal((await ask(secret, {}, { auth: read })).status, 403);
  assert.equal((await ask(funnel(), {}, { auth: {} })).status, 401);
  assert.equal((await ask(funnel(), {}, { project: await newProject(cookie, { exempt: true }) })).status, 403);
  for (const [query, more] of [[{ kind: 'trends', series: [{}] }, {}], [funnel(), { among: 'event' }], [funnel(), { event: 'Devis' }], [funnel(), { among: 'event', event: 'x'.repeat(201) }]]) {
    assert.equal((await ask(query, more)).status, 400, JSON.stringify(more));
  }
  assert.ok([400, 422].includes((await ask(funnel(), { among: 'tout' })).status));
});
