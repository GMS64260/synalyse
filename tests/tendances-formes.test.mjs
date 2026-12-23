// Ce qu'une tendance montre d'autre qu'une valeur par pas (docs/analyses.md) : l'heure de la semaine, l'étendue et la
// répartition des valeurs, les tranches de nombres et les premières fois. Chaque nombre est comparé à un compte fait ici.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { siteDay } from '../dev/fixtures.mjs';
import { fitsExempt, proposed } from '../web/definition.js';
import { drawnAs, emptiness, notes, viewOf } from '../web/answer.js';
import { axisNumber } from '../web/chart.js';
import { rangeOf, rangeText, weekLayout } from '../web/formes.js';
import { csv } from '../web/ui.js';
import { API, BROWSER, call, importEvents, login, newProject } from './helpers.mjs';

const DAY = 86_400_000;
const NOW = Date.now();
const FIREFOX = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';
const PAGES = ['/', '/tarifs', '/aide'];

let cookie; let site;
const send = (query, project = site) => call('POST', `${API}/projects/${project.id}/insights/preview`, { cookie, body: query });
const preview = async (query, project) => {
  const res = await send(query, project);
  assert.equal(res.status, 200, `${JSON.stringify(query)} ${JSON.stringify(res.body)}`);
  return res.body;
};
async function behind(query, point) {
  const { status, body } = await call('POST', `${API}/projects/${site.id}/insights/people?limit=200`, { cookie, body: { query, point } });
  assert.equal(status, 200, `${JSON.stringify(query)} ${JSON.stringify(point)} ${JSON.stringify(body)}`);
  return { users: body.people.map((one) => one.user).sort(), anonymous: body.anonymous };
}

let seed = 41_807;
const draw = (n) => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor((seed / 2147483648) * n); };
const dayOf = (ts) => siteDay(ts / 1000);
const ago = (days) => dayOf(NOW - days * DAY);
const clockOf = (ts) => {
  const parts = Object.fromEntries(new Intl.DateTimeFormat('en-GB', { timeZone: 'Europe/Paris', weekday: 'short', hour: '2-digit', hourCycle: 'h23' }).formatToParts(ts).map((one) => [one.type, one.value]));
  return [['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'].indexOf(parts.weekday), Number(parts.hour)];
};

/** Des visites sur trente jours : deux personnes sur trois sont reconnues. */
const visits = Array.from({ length: 60 }, (_, who) => {
  const known = who % 3 !== 2; const ua = who % 4 ? BROWSER : FIREFOX;
  const days = [...new Set(Array.from({ length: 1 + draw(7) }, () => 1 + draw(30)))];
  return days.map((back) => {
    const start = Date.parse(`${ago(back)}T07:00:00Z`) + draw(600) * 60_000;
    const actions = Array.from({ length: 1 + draw(6) }, (_, i) => ({ ts: start + i * 180_000, ...(draw(5) > 1 ? { page: PAGES[draw(3)] } : { event: 'Achat', prix: draw(5) ? String(5 * draw(30)) : 'offert' }) }));
    return { who: `p${who}`, known, browser: who % 4 ? 'Chrome' : 'Firefox', ua, start, day: dayOf(start), clock: clockOf(start), actions };
  });
}).flat();

const period = { from: ago(14), to: ago(1) };
const inside = (visit) => visit.day >= period.from && visit.day <= period.to;
const seen = visits.filter(inside);
const buys = (visit) => visit.actions.filter((one) => one.event === 'Achat');
const prices = (list) => list.flatMap((visit) => buys(visit).map((one) => Number(one.prix)).filter((n) => !Number.isNaN(n)));
const actor = (visit) => (visit.known ? visit.who : `${visit.who} ${visit.day}`);
const people = (list) => new Set(list.map(actor)).size;
const users = (list) => [...new Set(list.filter((v) => v.known).map((v) => v.who))].sort();
const near = (a, b, why) => assert.ok(a === b || (a !== null && b !== null && Math.abs(a - b) < 1e-6 * Math.max(1, Math.abs(b))), `${why} : ${a} au lieu de ${b}`);

/** Le nombre sous lequel se trouve cette part des autres, entre deux nombres s'il le faut. */
function part(sorted, share) {
  const at = (sorted.length - 1) * share; const low = Math.floor(at);
  return sorted[low] + (at - low) * ((sorted[low + 1] ?? sorted[low]) - sorted[low]);
}
function extent(numbers) {
  if (!numbers.length) return null;
  const sorted = [...numbers].sort((a, b) => a - b);
  return { least: sorted[0], low: part(sorted, 0.25), middle: part(sorted, 0.5), high: part(sorted, 0.75), most: sorted.at(-1), average: sorted.reduce((a, b) => a + b) / sorted.length, count: sorted.length };
}
function sameExtent(given, numbers, why) {
  const wanted = extent(numbers);
  assert.equal(given === null, wanted === null, `${why} : ${JSON.stringify(given)} ${JSON.stringify(wanted)}`);
  for (const key of Object.keys(wanted ?? {})) near(given[key], wanted[key], `${why} ${key}`);
}
/** Combien de fois chaque personne reconnue, ou chaque visite, fait ce que `times` compte. */
function tally(list, times, key) {
  const out = new Map();
  for (const visit of list) if (times(visit)) out.set(key(visit), (out.get(key(visit)) ?? 0) + times(visit));
  return [...out.values()];
}

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  const events = visits.flatMap((visit) => visit.actions.map((action) => ({
    ts: action.ts, visitor: `${visit.who}-${visit.known ? '' : visit.day}`, ...(visit.known ? { user: visit.who } : {}), ua: visit.ua, u: `https://demo.test${action.page ?? '/'}`,
    ...(action.event ? { t: 'event', n: action.event, p: { prix: action.prix } } : {}),
  })));
  const res = await importEvents({ cookie }, site.id, events.sort((a, b) => a.ts - b.ts));
  assert.equal(res.body.rejected, 0, JSON.stringify(res.body));
});

test('l\'activité par heure de la semaine, à l\'heure du site', async () => {
  const cases = [
    [{ math: 'visitors' }, people, () => true],
    [{ math: 'sessions' }, (list) => list.length, () => true],
    [{ events: ['Achat'], math: 'total' }, (list) => list.reduce((n, v) => n + buys(v).length, 0), (v) => buys(v).length],
    [{ page: '/tarifs', math: 'visitors' }, people, (v) => v.actions.some((one) => one.page === '/tarifs')],
  ];
  const lived = Array.from({ length: 7 }, () => Array(24).fill(0));
  for (let ts = Date.parse(`${period.from}T12:00:00Z`) - DAY; ts < NOW; ts += 3_600_000) {
    if (dayOf(ts) >= period.from && dayOf(ts) <= period.to) { const [day, hour] = clockOf(ts); lived[day][hour] += 1; }
  }
  for (const [series, count, keep] of cases) {
    const query = { kind: 'trends', shape: 'hours', period, series: [series] };
    const { week, lines, axis } = await preview(query);
    assert.deepEqual([lines, axis], [[], []]);
    assert.deepEqual(week.lived, lived);
    const kept = seen.filter(keep);
    for (let day = 0; day < 7; day++) {
      for (let hour = 0; hour < 24; hour++) {
        const own = kept.filter((v) => v.clock[0] === day && v.clock[1] === hour);
        assert.equal(week.cells[day][hour], count(own), `${JSON.stringify(series)} ${day} ${hour}`);
        if (own.length && day % 3 === 0) assert.deepEqual(await behind(query, { at: `${day + 1}T${String(hour).padStart(2, '0')}` }), { users: users(own), anonymous: people(own.filter((v) => !v.known)) });
      }
      assert.equal(week.days[day], count(kept.filter((v) => v.clock[0] === day)));
    }
    for (let hour = 0; hour < 24; hour++) assert.equal(week.hours[hour], count(kept.filter((v) => v.clock[1] === hour)));
    assert.equal(week.total, count(kept));
    assert.equal(week.adds, series.math !== 'visitors', 'une visite ne commence qu\'une fois');
  }
  // Une heure que la période n'a pas connue ne vaut pas zéro.
  const { week } = await preview({ kind: 'trends', shape: 'hours', period: { from: ago(2), to: ago(2) }, series: [{ math: 'visitors' }] });
  assert.equal(week.cells.filter((row) => row.every((one) => one === null)).length, 6);
  assert.equal(week.days.filter((one) => one === null).length, 6);
});

test('l\'étendue des valeurs, à chaque pas et sur la période', async () => {
  const price = { events: ['Achat'], math: 'avg', property: { on: 'event', key: 'prix' } };
  const pages = (v) => v.actions.filter((one) => one.page).length;
  const cases = [
    [price, (list) => prices(list)],
    [{ events: ['Achat'], math: 'per_visitor' }, (list) => tally(list.filter((v) => v.known), (v) => buys(v).length, (v) => v.who)],
    [{ events: ['Achat'], math: 'sessions' }, (list) => tally(list, (v) => buys(v).length, (v) => v.start + v.who)],
    [{ page: '', events: [], math: 'sessions' }, (list) => tally(list, pages, (v) => v.start + v.who), true],
  ];
  for (const [series, numbers, loose] of cases) {
    const query = { kind: 'trends', shape: 'box', interval: 'day', period, series: [loose ? { math: 'sessions' } : series] };
    const { boxes, axis, lines } = await preview(query);
    const [line] = boxes.lines;
    if (loose) { assert.equal(line.whole.count, seen.length); continue; }
    for (const [rank, at] of axis.entries()) {
      sameExtent(line.steps[rank], numbers(visits.filter((v) => v.day === at)), `${JSON.stringify(series)} ${at}`);
      near(lines[0].values[rank], line.steps[rank]?.middle ?? null, 'la ligne est la médiane');
    }
    sameExtent(line.whole, numbers(seen), `${JSON.stringify(series)} toute la période`);
    const anonymous = series.math === 'per_visitor' ? people(seen.filter((v) => !v.known && buys(v).length)) : null;
    assert.equal(boxes.unknown_visitors, anonymous);
  }
  // Par valeur d'une répartition, les autres réunies, et sur des semaines.
  const { boxes, axis, unread } = await preview({ kind: 'trends', shape: 'box', interval: 'week', period, series: [price], breakdown: { by: [{ on: 'session', key: 'browser' }], limit: 1 } });
  assert.equal(boxes.lines.length, 2);
  const first = prices(seen.filter((v) => v.browser === 'Chrome'));
  sameExtent(boxes.lines[0].whole, first, 'Chrome');
  sameExtent(boxes.lines[1].whole, prices(seen.filter((v) => v.browser !== 'Chrome')), 'le reste');
  assert.deepEqual([boxes.lines[0].labels, boxes.lines[1].rest], [['Chrome'], true]);
  assert.equal(boxes.lines[0].steps.length, axis.length);
  assert.equal(unread[0].events, seen.flatMap(buys).filter((one) => one.prix === 'offert').length);
});

test('un histogramme range tous les nombres, et chaque tranche dit qui', async () => {
  const cases = [
    [{ events: ['Achat'], math: 'sum', property: { on: 'event', key: 'prix' } }, prices(seen), (own) => (v) => prices([v]).some(own)],
    [{ events: ['Achat'], math: 'sessions' }, tally(seen, (v) => buys(v).length, (v) => v.start + v.who), (own) => (v) => buys(v).length && own(buys(v).length)],
    [{ events: ['Achat'], math: 'per_visitor' }, tally(seen.filter((v) => v.known), (v) => buys(v).length, (v) => v.who), (own) => (v) => v.known && buys(v).length && own(seen.filter((one) => one.who === v.who).reduce((n, one) => n + buys(one).length, 0))],
  ];
  for (const [series, numbers, who] of cases) {
    const query = { kind: 'trends', shape: 'histogram', interval: 'week', period, series: [series] };
    const { histogram, lines, axis, query: kept } = await preview(query);
    assert.deepEqual([lines, axis], [[], []]);
    if (kept) assert.equal(kept.interval ?? null, null, 'le pas ne compte pas');
    assert.deepEqual([histogram.count, histogram.whole], [numbers.length, true]);
    assert.equal(histogram.bins.reduce((n, one) => n + one.count, 0), numbers.length);
    for (const { from, to, count } of histogram.bins) {
      const own = (n) => (from === null || n >= from) && (to === null || n < to);
      assert.equal(count, numbers.filter(own).length, `${JSON.stringify(series)} ${from} ${to}`);
      const list = seen.filter(who(own));
      assert.deepEqual(await behind(query, { at: `${from ?? ''}|${to ?? ''}` }), { users: users(list), anonymous: people(list.filter((v) => !v.known)) }, `${JSON.stringify(series)} ${from} ${to}`);
    }
  }
  const none = await preview({ kind: 'trends', shape: 'histogram', period, series: [{ events: ['Jamais'], math: 'sessions' }] });
  assert.deepEqual([none.histogram.bins, none.histogram.count], [[], 0]);
});

test('une répartition par tranches : dans l\'ordre, sans rien perdre, la même pour la période d\'avant', async () => {
  const breakdown = { by: [{ on: 'event', key: 'prix' }], bins: 4 };
  const query = { kind: 'trends', interval: 'day', period, compare: 'previous', series: [{ events: ['Achat'], math: 'total' }], breakdown };
  const { lines } = await preview(query);
  const all = seen.flatMap(buys);
  const range = (label) => label.split('|').map((one) => (one === '' ? null : Number(one)));
  const named = lines.filter((line) => line.labels[0]);
  assert.ok(named.length >= 3 && named.length <= 4, JSON.stringify(lines.map((line) => line.labels)));
  assert.equal(lines.at(-1).labels[0], '', 'ce qui n\'est pas un nombre vient en dernier');
  assert.deepEqual(named.map((line) => range(line.labels[0])[0]), named.map((line) => range(line.labels[0])[0]).toSorted((a, b) => (a ?? -Infinity) - (b ?? -Infinity)));
  const before = visits.filter((v) => v.day >= ago(28) && v.day <= ago(15)).flatMap(buys);
  for (const line of lines) {
    const [from, to] = line.labels[0] ? range(line.labels[0]) : [];
    const own = (one) => { const n = Number(one.prix); return line.labels[0] ? !Number.isNaN(n) && (from === null || n >= from) && (to === null || n < to) : Number.isNaN(n); };
    assert.equal(line.total, all.filter(own).length, line.labels[0]);
    assert.equal(line.previous.total, before.filter(own).length, `avant ${line.labels[0]}`);
    const list = seen.filter((v) => buys(v).some(own));
    assert.deepEqual(await behind(query, { labels: line.labels }), { users: users(list), anonymous: people(list.filter((v) => !v.known)) }, line.labels[0]);
  }
  // Un entonnoir et une rétention les rangent aussi.
  const steps = await preview({ kind: 'funnel', period, series: [{ events: ['Achat'] }, { page: '/aide' }], breakdown });
  const names = steps.funnel.lines.slice(1).map((line) => line.labels[0]);
  assert.ok(names.length >= 3 && names.filter(Boolean).every((name) => name.includes('|')), JSON.stringify(names));
  assert.equal(steps.funnel.lines.slice(1).reduce((n, line) => n + line.reached[0], 0), steps.funnel.lines[0].reached[0]);
  const back = await preview({ kind: 'retention', interval: 'day', steps: 3, period, series: [{ events: ['Achat'] }], breakdown });
  assert.ok(back.retention.lines.slice(1).every((line) => line.labels[0] === '' || line.labels[0].includes('|')));
});

test('une première fois de toujours ne compte qu\'une fois, et sans avant', async () => {
  const known = visits.filter((v) => v.known);
  const firsts = (does) => {
    const out = new Map();
    for (const visit of known.filter(does).toSorted((a, b) => a.start - b.start)) if (!out.has(visit.who)) out.set(visit.who, visit);
    return [...out.values()].filter(inside);
  };
  const cases = [[{}, () => true], [{ events: ['Achat'] }, (v) => buys(v).length], [{ page: '/tarifs' }, (v) => v.actions.some((one) => one.page === '/tarifs')]];
  for (const [series, does] of cases) {
    const wanted = firsts(does);
    assert.ok(wanted.length && wanted.length < users(seen.filter(does)).length, 'cas sans intérêt');
    const query = { kind: 'trends', interval: 'day', period, series: [{ ...series, math: 'first_ever' }] };
    const { lines: [line], axis } = await preview(query);
    assert.equal(line.total, wanted.length, JSON.stringify(series));
    assert.deepEqual(await behind(query, {}), { users: users(wanted), anonymous: 0 });
    for (const [rank, at] of axis.entries()) {
      const own = wanted.filter((v) => v.day === at);
      assert.equal(line.values[rank], own.length, `${JSON.stringify(series)} ${at}`);
      assert.deepEqual((await behind(query, { at })).users, users(own));
    }
    // La condition de l'analyse se vérifie sur la première fois, elle ne la choisit pas.
    const where = { groups: [{ filters: [{ on: 'session', key: 'browser', op: 'is', values: ['Firefox'] }] }] };
    const some = await preview({ ...query, where });
    assert.equal(some.lines[0]?.total ?? 0, wanted.filter((v) => v.browser === 'Firefox').length);
    const split = await preview({ ...query, breakdown: { by: [{ on: 'session', key: 'browser' }] } });
    for (const one of split.lines) assert.equal(one.total, wanted.filter((v) => v.browser === one.labels[0]).length);
  }
  // En première étape d'un entonnoir.
  for (const [series, does] of cases) {
    const funnel = { kind: 'funnel', period, across: 'visitor', window: { n: 14, unit: 'day' }, series: [{ ...series, math: 'first_ever' }, { page: '/aide' }] };
    const { funnel: read } = await preview(funnel);
    assert.equal(read.lines[0].reached[0], firsts(does).length, JSON.stringify(series));
  }
});

/** Un site à part, dont chaque ligne est [qui, combien de jours avant aujourd'hui, minutes, page ou événement, plus]. */
async function made(rows) {
  const project = await newProject(cookie);
  const events = rows.map(([user, back, minutes, what, more = {}]) => ({ ts: Date.parse(`${ago(back)}T09:00:00Z`) + minutes * 60_000, visitor: user, user, ua: BROWSER, u: `https://demo.test${what.startsWith('/') ? what : '/'}`, ...(what.startsWith('/') ? {} : { t: 'event', n: what }), ...more }));
  const res = await importEvents({ cookie }, project.id, events.sort((a, b) => a.ts - b.ts));
  assert.equal(res.body.rejected, 0, JSON.stringify(res.body));
  return project;
}
const under = (filters) => ({ groups: [{ filters }] });

test('une toute première visite : son jour, ses conditions, et la même partout', async () => {
  const weekday = (back) => new Date(`${ago(back)}T12:00:00Z`).getUTCDay();
  // Une période qui commence un mercredi : « tôt » est venu la première fois le lundi de cette semaine-là.
  const wednesday = [8, 9, 10, 11, 12, 13, 14].find((back) => weekday(back) === 3);
  const project = await made([
    ['tôt', wednesday + 2, 0, '/'], ['tôt', wednesday - 1, 0, '/'], ['ana', wednesday - 1, 0, '/'], ['ana', wednesday - 1, 1, '/tarifs'], ['ana', 1, 0, '/'],
    ['bob', wednesday - 2, 0, '/tarifs'], ['cid', 2, 0, '/'], ['cid', 1, 0, '/tarifs'],
  ]);
  const span = { from: ago(wednesday), to: ago(1) };
  const first = { kind: 'trends', period: span, series: [{ math: 'first_ever' }] };
  for (const interval of ['day', 'week', 'month']) {
    const { lines: [line] } = await preview({ ...first, interval }, project);
    assert.equal(line.total, 3, `${interval} : une première fois ne dépend pas du pas`);
  }
  // La condition porte sur toute la visite, comme pour un entonnoir et une rétention.
  const where = under([{ on: 'page', key: 'path', op: 'is', values: ['/tarifs'] }]);
  assert.equal((await preview({ ...first, interval: 'day', where }, project)).lines[0].total, 2, 'ana y arrive ensuite, bob y entre');
  const not = under([{ on: 'page', key: 'path', op: 'is_not', values: ['/tarifs'] }]);
  assert.equal((await preview({ ...first, interval: 'day', where: not }, project)).lines[0].total, 1);
  const funnel = await preview({ kind: 'funnel', across: 'visitor', period: span, where, series: [{ math: 'first_ever' }, { page: '/tarifs' }] }, project);
  assert.deepEqual(funnel.funnel.lines[0].reached, [2, 1], 'la seule page de bob est déjà sa première étape');
  // Une condition de la série sur la visite ou la personne n'y change rien.
  for (const filters of [[{ on: 'session', key: 'browser', op: 'is', values: ['Chrome'] }], [{ on: 'person', key: 'offre', op: 'not_set' }]]) {
    const series = [{ math: 'first_ever', filters }];
    const trend = await preview({ ...first, interval: 'day', where, series }, project);
    const { funnel: { lines: [{ reached }] } } = await preview({ kind: 'funnel', across: 'visitor', period: span, where, series: [...series, { page: '/tarifs' }] }, project);
    const { retention: { lines: [{ sizes }] } } = await preview({ kind: 'retention', start: 'first_ever', interval: 'month', period: span, where, series: [{ filters }] }, project);
    assert.deepEqual([trend.lines[0].total, reached[0], sizes.reduce((n, one) => n + (one ?? 0), 0)], [2, 2, 2], JSON.stringify(filters));
  }
});

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
test('une première visite commencée la veille, anonyme, n\'est pas nouvelle le lendemain', { skip: PSQL ? false : 'SYNALYSE_TEST_PSQL requis' }, async () => {
  const project = await made([['max', 9, 0, '/'], ['zoe', 3, 0, '/'], ['zoe', 3, 60, '/retour'], ['léo', 2, 0, '/']]);
  // Reconnue seulement après minuit : la fiche ne connaît que cet instant-là, la visite avait commencé avant.
  const earlier = `UPDATE sessions s SET started_at = started_at - interval '12 hours', anchor_at = anchor_at - interval '12 hours'
    FROM (SELECT id FROM sessions WHERE project_id = ${Number(project.id)} ORDER BY anchor_at OFFSET 1 LIMIT 1) f WHERE s.project_id = ${Number(project.id)} AND s.id = f.id`;
  const done = spawnSync(PSQL[0], [...PSQL.slice(1), '-U', process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse', '-d', process.env.SYNALYSE_TEST_DB || 'synalyse', '-v', 'ON_ERROR_STOP=1', '-c', earlier], { encoding: 'utf8' });
  assert.match(done.stdout, /UPDATE 1/, done.stderr);
  const count = async (from, to) => {
    const span = { from: ago(from), to: ago(to) };
    const trend = await preview({ kind: 'trends', interval: 'day', period: span, series: [{ math: 'first_ever' }] }, project);
    const { funnel } = await preview({ kind: 'funnel', across: 'visitor', period: span, series: [{ math: 'first_ever' }, { page: '/retour' }] }, project);
    const { retention } = await preview({ kind: 'retention', start: 'first_ever', interval: 'day', period: span, series: [{}] }, project);
    return [trend.lines[0].total, funnel.lines[0].reached[0], retention.lines[0].sizes.reduce((n, one) => n + (one ?? 0), 0)];
  };
  assert.deepEqual([await count(4, 4), await count(3, 3), await count(4, 2)], [[1, 1, 1], [0, 0, 0], [2, 2, 2]]);
});

test('une étape faite pour la première fois, avec ses propres conditions', async () => {
  const project = await made([
    ['ana', 5, 0, '/'], ['ana', 3, 0, '/aide'], ['bob', 4, 0, '/', { ua: FIREFOX }], ['bob', 2, 0, '/'], ['bob', 2, 1, '/aide'],
  ]);
  const span = { from: ago(6), to: ago(1) };
  const reached = async (across, filters) => (await preview({ kind: 'funnel', across, period: span, series: [{ math: 'first_ever', filters }, { page: '/aide' }] }, project)).funnel.lines[0].reached;
  const chrome = [{ on: 'session', key: 'browser', op: 'is', values: ['Chrome'] }];
  assert.deepEqual([await reached('visitor', chrome), await reached('visit', chrome)], [[2, 2], [2, 1]], 'la première visite avec ce navigateur');
  const known = [{ on: 'person', key: 'offre', op: 'not_set', values: [] }];
  assert.deepEqual([await reached('visitor', known), await reached('visit', known)], [[2, 2], [2, 0]]);
  // Deux gestes du même instant se répartissent au mieux : le premier de toujours n'en choisit pas un au hasard.
  const tied = await made(Array.from({ length: 12 }, (_, i) => [[`t${i}`, 3, 0, 'Ajout'], [`t${i}`, 3, 0, 'Devis']]).flat());
  const { funnel } = await preview({ kind: 'funnel', period: span, series: [{ events: ['Ajout', 'Devis'], math: 'first_ever' }, { events: ['Devis'] }] }, tied);
  assert.deepEqual(funnel.lines[0].reached, [12, 12]);
});

test('des tranches qui séparent les prix, et celles d\'une première fois', async () => {
  const buy = (user, back, prix, at = 0) => [user, back, at, 'Achat', { p: { prix } }];
  const project = await made([
    ...Array.from({ length: 30 }, (_, i) => buy(`a${i}`, 3, '9.99')), ...Array.from({ length: 70 }, (_, i) => buy(`b${i}`, 3, '19.99')),
    // Tous reviennent pour bien plus cher.
    ...Array.from({ length: 60 }, (_, i) => [buy(`b${i}`, 2, '500'), buy(`b${i}`, 2, '900', 5)]).flat(),
  ]);
  const query = (more, day = 3) => ({ kind: 'trends', interval: 'day', period: { from: ago(day), to: ago(day) }, series: [{ events: ['Achat'], ...more }], breakdown: { by: [{ on: 'event', key: 'prix' }], bins: 3 } });
  const told = ({ lines }) => lines.map((line) => [line.labels[0], line.total]);
  assert.deepEqual(told(await preview(query({ math: 'total' }), project)), [['|10', 30], ['10|', 70]]);
  const wide = (more) => ({ ...query(more), period: { from: ago(4), to: ago(1) } });
  assert.deepEqual(told(await preview(wide({ math: 'first_ever' }), project)), [['|10', 30], ['10|', 70]], 'bornes choisies parmi les premières fois');
  const steps = await preview({ ...wide({}), kind: 'funnel', interval: undefined, series: [{ events: ['Achat'], math: 'first_ever' }, { page: '/' }] }, project);
  assert.deepEqual(steps.funnel.lines.slice(1).map((line) => [line.labels[0], line.reached[0]]).sort(), [['10|', 70], ['|10', 30]].sort());
  // Une tranche écrite autrement que dans la réponse ne se retrouverait pas.
  const ask = (label) => call('POST', `${API}/projects/${project.id}/insights/people`, { cookie, body: { query: query({ math: 'total' }), point: { labels: [label] } } });
  assert.deepEqual([(await ask('|10')).body.total, (await ask('|10.0')).status, (await ask('+10|')).status], [30, 400, 400]);
});

test('un groupe serré, loin des autres nombres, se partage quand même', async () => {
  const buy = (n, prix) => [`c${n}`, 3, 0, 'Achat', { p: { prix } }];
  const bins = async (values, n) => (await preview({ kind: 'trends', interval: 'day', period: { from: ago(4), to: ago(1) }, series: [{ events: ['Achat'] }], breakdown: { by: [{ on: 'event', key: 'prix' }], bins: n } }, await made(values.map((prix, i) => buy(i, prix))))).lines.map((line) => line.total);
  const from = (start, step, count) => Array.from({ length: count }, (_, i) => start + i * step);
  for (const [values, wanted] of [[[0, ...from(1010, 1, 80)], 2], [[0, ...from(36.5, 0.04, 60)], 2], [[...from(1, 0.4, 50), ...from(1040, 0.7, 60)], 3]]) {
    const found = await bins(values, wanted);
    assert.ok(found.length === wanted && found.every((n) => Math.abs(n * wanted - values.length) * 4 <= values.length + 4 * wanted), `${values[1]}… : ${found}`);
  }
});

test('deux prix du même instant : la tranche de la première fois est celle de la liste', async () => {
  const buy = (user, prix) => [user, 3, 0, 'Article', { p: { prix } }];
  const project = await made([...[1, 2, 35, 50].flatMap((prix) => Array.from({ length: 8 }, (_, i) => buy(`p${prix}n${i}`, prix))), ...['x', 'y'].flatMap((user) => [buy(user, 2), buy(user, 35)])]);
  const common = { period: { from: ago(4), to: ago(1) }, breakdown: { by: [{ on: 'event', key: 'prix' }], bins: 4 } };
  const total = async (query, point) => {
    const { status, body } = await call('POST', `${API}/projects/${project.id}/insights/people?limit=200`, { cookie, body: { query, point } });
    assert.equal(status, 200, JSON.stringify(body));
    return body.total;
  };
  const trend = { kind: 'trends', interval: 'day', ...common, series: [{ id: 'A', events: ['Article'], math: 'first_ever' }] };
  const { lines } = await preview(trend, project);
  assert.equal(lines.reduce((n, line) => n + line.total, 0), 34);
  for (const line of lines) assert.equal(await total(trend, { labels: line.labels }), line.total, line.labels[0]);
  const kept = { kind: 'retention', start: 'first_ever', interval: 'month', ...common, series: [{ events: ['Article'] }] };
  const { retention } = await preview(kept, project);
  for (const line of retention.lines.filter((one) => one.labels.length)) {
    const cohort = line.sizes.findIndex((size) => size);
    assert.equal(await total(kept, { labels: line.labels, at: retention.cohorts[cohort] }), line.sizes[cohort], line.labels[0]);
  }
});

test('une valeur géante n\'écrase pas une petite répartition', async () => {
  const buy = (n, prix) => [`c${n}`, 3, 0, 'Achat', { p: { prix } }];
  const spread = async (values) => (await preview({ kind: 'trends', shape: 'histogram', period: { from: ago(4), to: ago(1) }, series: [{ events: ['Achat'], math: 'sum', property: { on: 'event', key: 'prix' } }] }, await made(values.map((prix, i) => buy(i, prix))))).histogram.bins;
  const huge = await spread([...Array.from({ length: 39 }, (_, i) => 10 + i), 90_000]);
  assert.deepEqual([huge.at(-1).to, huge.at(-1).count, huge[0].from], [null, 1, 10]);
  assert.ok(huge.length > 10, JSON.stringify(huge));
  const near = await spread(Array.from({ length: 30 }, (_, i) => 1 + i));
  assert.ok(near.every((bin) => bin.from !== null && bin.to !== null), 'tout près des autres, un extrême a sa tranche');
  assert.deepEqual(await spread(Array(8).fill(19.9)), [{ from: 19.8, to: 20, count: 8 }]);
});

test('ce qui n\'a pas de sens est refusé, et tout l\'est en mode sans bandeau', async () => {
  const one = { events: ['Achat'], math: 'sessions' };
  const by = (more) => ({ by: [{ on: 'event', key: 'prix' }], ...more });
  const refused = [
    { shape: 'hours', series: [{ math: 'per_visitor' }] },
    { shape: 'hours', series: [one], breakdown: by() },
    { shape: 'hours', series: [one, one] },
    { shape: 'box', series: [{ math: 'visitors' }] },
    { shape: 'box', series: [one], compare: 'previous' },
    { shape: 'histogram', series: [one], breakdown: by() },
    { series: [one], breakdown: by({ bins: 1 }) },
    { series: [one], breakdown: by({ bins: 21 }) },
    { series: [one], breakdown: { by: [{ on: 'session', key: 'browser' }], bins: 4 } },
    { series: [one], breakdown: { by: [{ on: 'event', key: 'prix' }, { on: 'event', key: 'autre' }], bins: 4 } },
  ];
  for (const more of refused) {
    const res = await send({ kind: 'trends', period, ...more });
    assert.ok([400, 422].includes(res.status), `${JSON.stringify(more)} ${res.status}`);
  }
  for (const [query, point] of [[{ shape: 'hours', series: [one] }, { at: '8T10' }], [{ shape: 'hours', series: [one] }, {}], [{ shape: 'histogram', series: [one] }, { at: '10' }]]) {
    const res = await call('POST', `${API}/projects/${site.id}/insights/people`, { cookie, body: { query: { kind: 'trends', period, ...query }, point } });
    assert.equal(res.status, 400, JSON.stringify(point));
  }
  const exempt = await newProject(cookie, { exempt: true });
  for (const more of [{ shape: 'hours', series: [{}] }, { shape: 'box', series: [one] }, { shape: 'histogram', series: [one] }, { series: [{ math: 'first_ever' }] }]) {
    const res = await send({ kind: 'trends', period: '7d', ...more }, exempt);
    assert.equal(res.status, 403, JSON.stringify(more));
  }
  const steps = await send({ kind: 'funnel', period: '7d', series: [{ page: '/', math: 'first_ever' }, { page: '/aide' }] }, exempt);
  assert.equal(steps.status, 403);
});

/** Ce que voit d'une analyse qui suit un lien de partage, accord donné. */
async function shared(query, project = site) {
  const at = (path) => `${API}/projects/${project.id}/${path}`;
  const { body: saved } = await call('POST', at('insights'), { cookie, body: { name: 'Partagée', query } });
  const { body: { share } } = await call('POST', at('shares'), { cookie, body: { insight_id: saved.id, locked: false } });
  for (const { seal } of share.sensitive) assert.equal((await call('PUT', at(`shares/${share.id}/approvals/${seal}`), { cookie })).status, 200);
  const res = await call('GET', `${API}/shared/${share.token}/tiles/t1/report`);
  assert.equal(res.status, 200, JSON.stringify(res.body));
  return res.body.answer;
}

test('par un lien de partage, ni extrême, ni tranche ou boîte de moins de cinq', async () => {
  const price = { events: ['Achat'], math: 'avg', property: { on: 'event', key: 'prix' } };
  const box = { kind: 'trends', shape: 'box', interval: 'day', period, series: [price], breakdown: { by: [{ on: 'session', key: 'browser' }] } };
  const [mine, theirs] = [await preview(box), await shared(box)];
  let hidden = 0;
  theirs.boxes.lines.forEach((line, i) => {
    const own = mine.boxes.lines.find((one) => one.rest === line.rest && one.labels[0] === line.labels[0]);
    [...line.steps, line.whole].forEach((one, step) => {
      const full = [...own.steps, own.whole][step];
      if (!full || full.count < 5) { hidden += full ? 1 : 0; assert.equal(one, null); } else assert.deepEqual(one, { ...full, least: null, most: null, average: null });
    });
    assert.deepEqual(theirs.lines[i].values, line.steps.map((one) => one?.middle ?? null), 'la médiane se tait avec sa boîte');
  });
  assert.ok(hidden, 'cas sans intérêt');
  assert.deepEqual([mine.boxes.hushed, theirs.boxes.hushed], [false, true], 'le lien dit qu\'il en tait');
  // La période moins les dates montrées rendrait ce qu'une autre tait : elle se tait aussi, sans emporter les dates.
  const buy = (back, prix, i) => [`c${back}n${i}`, back, i, 'Achat', { p: { prix } }];
  const alone = await made([...[12, 25, 31, 44, 58].map((prix, i) => buy(3, prix, i)), buy(2, 37, 0)]);
  const few = { ...box, breakdown: undefined, period: { from: ago(3), to: ago(2) } };
  const told = async (query) => { const { boxes, lines } = await shared(query, alone); return [boxes.lines.map(({ steps, whole }) => [steps.map((one) => one?.middle ?? null), whole]), lines.map((one) => one.total), boxes.hushed]; };
  assert.deepEqual(await told(few), [[[[31, null], null]], [null], true]);
  assert.deepEqual(await told({ ...few, breakdown: box.breakdown }), [[[[31, null], null]], [null], true]);
  assert.deepEqual(await told({ ...few, period: { from: ago(3), to: ago(3) } }), [[[[31], (await shared({ ...few, period: { from: ago(3), to: ago(3) } }, alone)).boxes.lines[0].steps[0]]], [31], false]);
  const histogram = { kind: 'trends', shape: 'histogram', period, series: [{ events: ['Achat'], math: 'per_visitor' }] };
  const [whole, open] = [(await preview(histogram)).histogram, (await shared(histogram)).histogram];
  assert.ok(whole.bins.some((bin) => bin.count && bin.count < 5), 'cas sans intérêt');
  assert.ok(open.bins.every((bin) => bin.count >= 5));
  assert.deepEqual([open.bins[0].from === null, open.bins.at(-1).to === null], [whole.bins[0].count < 5, whole.bins.at(-1).count < 5], 'une borne ne dit pas le nombre d\'une seule personne');
  assert.equal(open.bins.reduce((n, bin) => n + bin.count, 0), whole.count);
  const none = await shared({ ...histogram, series: [{ ...price, filters: [{ on: 'event', key: 'prix', op: 'gt', values: ['1000'] }] }] });
  assert.equal(none.histogram.count, 0);
  assert.deepEqual(none.histogram.bins, []);
});

test('à l\'écran, une tranche se lit, et une définition se nomme', () => {
  assert.deepEqual(['10|20', '|10', '20|', '|', '-1.5|2'].map((name) => plain(rangeText(rangeOf(name)))), ['De 10 à moins de 20', 'Moins de 10', '20 ou plus', 'Tous les nombres', 'De -1,5 à moins de 2']);
  assert.deepEqual([[5, 10], [5, 6]].map(([from, to]) => rangeText({ from, to }, { whole: true })), ['De 5 à 9', '5']);
  assert.deepEqual(['', 'a|b', '10', '1|2|3'].map(rangeOf), [null, null, null, null]);
  const query = { kind: 'trends', period: '30d', series: [{ id: 'A', math: 'sessions' }] };
  assert.equal(proposed({ ...query, shape: 'hours' }, []), 'Visites, selon l’heure et le jour');
  assert.equal(proposed({ ...query, shape: 'histogram' }, []), 'Événements, par visite : répartition');
  assert.deepEqual([fitsExempt(query), fitsExempt({ ...query, shape: 'hours' })], [true, false]);
});

const plain = (text) => text.replace(/[\u00a0\u202f]/g, ' ');
const steps = (first, days) => Array.from({ length: days }, (_, i) => new Date(Date.parse(`${first}T00:00:00Z`) + i * 86_400_000).toISOString().slice(0, 10));
const reply = (over) => ({ kind: 'trends', from: '2026-12-01', to: '2026-12-10', interval: 'day', axis: [], incomplete: [], compared: null, lines: [], unread: [], rounded: false, measured_from: '2026-01-01', detail_from: null, ...over });
const drawn = (over) => ({ kind: 'trends', shape: 'series', by: [], groups: [], formulas: [], compare: '', series: [{ id: 'A', what: 'event', events: ['Achat'], filters: [], math: 'avg', property: 'prix' }], ...over, look: { chart: 'line', format: 'number', targets: [], ...over.look } });
const line = (id, values, labels = []) => ({ id, labels, rest: false, values, total: values.find((value) => value !== null) ?? null, adds: false });

test('à l\'écran, deux bornes voisines ne se lisent jamais pareil', () => {
  const bins = (bounds, look, whole = false) => {
    const histogram = { id: 'A', whole, count: 9, bins: bounds.slice(1).map((to, i) => ({ from: bounds[i], to, count: 1 })) };
    return viewOf(reply({ histogram }), drawn({ shape: 'histogram', look }), []).form.histogram.bins.map((bin) => plain(bin.text));
  };
  assert.deepEqual(bins([0, 0.0005, 0.001]), ['De 0 à moins de 0,0005', 'De 0,0005 à moins de 0,001']);
  assert.deepEqual(bins([19.8, 20], { format: 'euro' }), ['De 19,8 € à moins de 20 €']);
  assert.deepEqual(bins([0.1, 0.2, 0.3], { format: 'euro', decimals: 0, suffix: 'HT' }), ['De 0,1 € HT à moins de 0,2 € HT', 'De 0,2 € HT à moins de 0,3 € HT'], 'des décimales choisies trop courtes');
  assert.deepEqual(bins([3600, 3610, 3620], { format: 'seconds' }, true), ['De 1 h à moins de 1 h 10 s', 'De 1 h 10 s à moins de 1 h 20 s']);
  assert.deepEqual(bins([0, 5, 10], { format: 'seconds' }, true), ['De 0 s à 4 s', 'De 5 s à 9 s']);
  const box = { low: 0.00105, middle: 0.0021, high: 0.00304, least: 0.0001, most: 0.004, average: 0.002, count: 9 };
  const view = viewOf(reply({ axis: ['2026-12-01'], lines: [line('A', [0.0021])], boxes: { hushed: false, lines: [{ steps: [box], whole: box }] } }), drawn({ shape: 'box' }), []);
  assert.deepEqual([view.form.say(box.low), view.form.say(box.middle), view.lines[0].say(0.0021)].map(plain), ['0,00105', '0,0021', '0,0021']);
  // Des secondes coupées, au-dessus d'une minute aussi, et avant zéro.
  const seconds = { format: 'seconds' };
  assert.deepEqual(bins([0.5, 1, 1.5], seconds), ['De 0,5 s à moins de 1 s', 'De 1 s à moins de 1,5 s']);
  assert.deepEqual(bins([59.5, 60, 60.5], seconds), ['De 59,5 s à moins de 1 min', 'De 1 min à moins de 1 min 0,5 s']);
  assert.deepEqual(bins([-3, -2.5, 0], seconds), ['De -3 s à moins de -2,5 s', 'De -2,5 s à moins de 0 s']);
  assert.deepEqual(bins([-3661.25, -3661, -3660.75], seconds), ['De -1 h 1 min 1,25 s à moins de -1 h 1 min 1 s', 'De -1 h 1 min 1 s à moins de -1 h 1 min 0,75 s']);
});

const around = (middle, step) => ({ low: middle - step, middle, high: middle + step, least: middle - 2 * step, most: middle + 2 * step, average: middle, count: 9 });
test('à l\'écran, chaque ligne d\'une étendue a ses propres décimales', () => {
  const boxes = (wholes, look) => viewOf(reply({ axis: ['2026-12-01'], lines: wholes.map((one, i) => line('A', [one.middle], [`v${i}`])), boxes: { hushed: false, lines: wholes.map((whole, i) => ({ labels: [`v${i}`], steps: [whole], whole })) } }), drawn({ shape: 'box', by: [{ on: 'event', key: 'offre' }], look }), []);
  assert.deepEqual(boxes([around(250, 20), around(0.0028, 0.0009)]).lines.map((one) => plain(one.say(one.total))), ['250', '0,0028']);
  assert.deepEqual(boxes([around(2.85, 0.6), around(400, 100)], { format: 'seconds' }).lines.map((one) => plain(one.say(one.total))), ['2,85 s', '6 min 40 s']);
});

test('à l\'écran, deux graduations d\'un axe ne se lisent jamais pareil', () => {
  assert.deepEqual([0, 0.0002, 0.0004].map((value) => axisNumber(value, 0.0002)), ['0', '0,0002', '0,0004']);
  assert.deepEqual([0, 2.5, 12_500].map((value) => plain(axisNumber(value, 2.5))), ['0', '2,5', '12,5 k']);
  // Une moyenne minuscule n'est pas nulle.
  const told = (format, value) => plain(viewOf(reply({ axis: ['2026-12-01'], lines: [line('A', [value])] }), drawn({ look: { format } }), []).lines[0].say(value));
  assert.deepEqual([told('number', 0.00283), told('euro', 0.00283), told('percent', 0.042), told('number', 0), told('number', 254.823)], ['0,0028', '0,0028 €', '0,042 %', '0', '254,82']);
});

test('un fichier rend les grands nombres entiers', () => {
  assert.equal(csv([[1_797_109_137_305, 0.1 + 0.2, 2_088_857_189_846_088, -1.5, 100 / 3]]), '\ufeff1797109137305;0,3;2088857189846088;-1,5;33,3333333333333\r\n');
});

test('à l\'écran, les heures changent de sens plutôt que de couper un nombre', () => {
  const week = (value) => ({ cells: Array.from({ length: 7 }, () => Array(24).fill(value)), hours: Array(24).fill(value * 7), days: Array(7).fill(value * 24) });
  assert.deepEqual(weekLayout(week(9), 760), { across: true, brief: false });
  assert.deepEqual(weekLayout(week(1237), 760), { across: false, brief: false }, 'quatre chiffres ne tiennent pas dans vingt-quatre colonnes');
  assert.deepEqual(weekLayout(week(9), 330), { across: false, brief: false });
  assert.deepEqual(weekLayout(week(1_250_000), 330), { across: false, brief: true });
  assert.deepEqual(weekLayout(week(9), 280), weekLayout(week(9), 322), 'plus étroit, le cadre défile');
});

test('à l\'écran, ce qu\'un dessin laisse de côté est dit', () => {
  const said = (view) => notes(view).map(plain);
  const axis = steps('2026-12-01', 3);
  const slope = (lines) => viewOf(reply({ axis, lines }), drawn({ by: [{ on: 'event', key: 'offre' }], look: { chart: 'slope' } }), []);
  assert.ok(said(slope([line('A', [1, 2, 3], ['a']), line('A', [null, 2, 3], ['b'])])).includes('1 courbe n’a pas de valeur au premier ou au dernier pas : elle n’est pas dessinée.'));
  assert.ok(said(slope([line('A', [1, 2, null], ['a']), line('A', [null, 2, 3], ['b'])])).some((note) => note.includes('une courbe la remplace')), 'aucune courbe n\'a les deux bouts');
  const ends = (first, days) => said(viewOf(reply({ axis: steps(first, days), lines: [line('A', Array(days).fill(1))] }), drawn({ look: { weekdays: true } }), [])).some((note) => note.includes('ne sont pas dessinés'));
  assert.deepEqual([ends('2026-12-01', 7), ends('2026-12-05', 2)], [true, false], 'seuls, le samedi et le dimanche restent dessinés');
  // Du lundi au vendredi, la période d'avant va du mercredi au dimanche : son week-end se masque aussi.
  const past = steps('2026-12-09', 5);
  const before = { from: past[0], to: past.at(-1), axis: past, incomplete: [], until: null };
  const week = viewOf(reply({ axis: steps('2026-12-14', 5), compared: before, lines: [{ ...line('A', Array(5).fill(9)), previous: { values: Array(5).fill(3), total: 15 } }] }), drawn({ compare: 'previous', look: { weekdays: true } }), []);
  assert.ok(said(week).includes('Les samedis et les dimanches de la période d’avant ne sont pas dessinés ; les totaux les comptent.'));
  // Une tuile ou un lien n'a pas de tableau où renvoyer.
  const many = viewOf(reply({ axis, lines: Array.from({ length: 10 }, (_, i) => line('A', [9 - i, 1, 1], [`v${i}`])) }), drawn({ by: [{ on: 'event', key: 'offre' }] }), []);
  const [here, there] = [true, false].map((table) => notes(many, table).map(plain).find((note) => note.startsWith('Le graphique montre')));
  assert.match(here, /; 2 autres sont dans le tableau\.$/);
  assert.match(there, /; 2 autres n’y sont pas\.$/);
  // Un repère se trace sur la courbe qui remplace des parts.
  const parts = (adds) => drawnAs(viewOf(reply({ axis, lines: [{ ...line('A', [1, 2, 3]), adds }] }), drawn({ look: { chart: 'shares' } }), []));
  assert.deepEqual([parts(true), parts(false)], ['shares', 'line']);
});

test('à l\'écran, une réponse vide dit la bonne raison', () => {
  const none = (over, answer = {}) => plain(emptiness(viewOf(reply({ axis: ['2026-12-01'], lines: [line('A', [0])], ...answer }), drawn(over), [])).text);
  const site = [{ id: 'A', what: 'site', filters: [], math: 'first_ever' }];
  assert.match(none({ series: site }), /^Aucune personne reconnue n’est venue pour la première fois sur cette période\. Cette analyse suit/);
  assert.equal(none({ series: [{ id: 'A', what: 'event', events: ['Achat'], filters: [], math: 'first_ever' }] }), 'Personne ne l’a fait pour la première fois sur cette période.');
  const people = { shape: 'histogram', series: [{ id: 'A', what: 'event', events: ['Achat'], filters: [], math: 'per_visitor' }] };
  assert.equal(none(people, { lines: [], histogram: { id: 'A', whole: true, count: 0, bins: [] } }), 'Aucune personne reconnue ne l’a fait sur cette période.');
  const boxes = { hushed: true, lines: [{ steps: [null], whole: null }] };
  assert.equal(none({ shape: 'box' }, { lines: [line('A', [null])], boxes }), 'Moins de cinq valeurs : ce lien ne les montre pas.');
});
