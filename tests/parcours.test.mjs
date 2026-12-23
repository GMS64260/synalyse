// Parcours (docs/analyses.md) : chaque étape et chaque passage sont comparés à un compte fait ici, visite par visite, sur
// des définitions tirées au sort ; les personnes derrière une page ; ce que ferment le mode sans bandeau, un jeton, un lien.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { siteDay } from '../dev/fixtures.mjs';
import { API, BROWSER, call, importEvents, login, newProject, newToken } from './helpers.mjs';

const DAY = 86_400_000;
const NOW = Date.now();
const FIREFOX = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';

let cookie; let site;
const url = (project, path = '') => `${API}/projects/${project.id}/insights${path}`;
const ask = (query, { project = site, auth = { cookie }, params = '' } = {}) => call('POST', url(project, `/preview${params}`), { ...auth, body: { kind: 'paths', period, ...query } });
async function answer(query, options) {
  const { status, body } = await ask(query, options);
  assert.equal(status, 200, `${JSON.stringify(query)} ${JSON.stringify(body)}`);
  return body.paths;
}

let seed = 90_017;
const draw = (n = 0) => { seed = (seed * 1103515245 + 12345) % 2147483648; const part = seed / 2147483648; return n ? Math.floor(part * n) : part; };
const one = (list) => list[draw(list.length)];
const dayOf = (ts) => siteDay(ts / 1000);
const ago = (days) => dayOf(NOW - days * DAY);
const period = { from: ago(22), to: ago(5) };

/** Des visites de une à neuf actions, dont des rechargements, et des fiches de produit en nombre. */
const people = Array.from({ length: 260 }, (_, who) => {
  const known = who % 4 !== 0; const browser = who % 3 ? 'Chrome' : 'Firefox';
  const days = [...new Set(Array.from({ length: 1 + draw(3) }, () => 3 + draw(22)))].sort((a, b) => b - a);
  return days.map((days) => {
    let ts = Date.parse(`${ago(days)}T07:00:00Z`) + draw(600) * 60_000;
    const actions = Array.from({ length: 1 + draw(9) }, (_, i) => {
      ts += i ? 1000 * (1 + draw(400)) : 0;
      const place = one(['page', 'page', 'fiche', 'fiche', 'event']);
      return { ts, ...(place === 'page' ? { page: one(['/', '/', '/tarifs', '/aide']) } : place === 'fiche' ? { page: `/p/${1 + draw(draw(2) ? 3 : 14)}` } : { event: one(['Achat', 'Devis']) }) };
    });
    return { who: `p${who}`, known, browser, day: dayOf(actions[0].ts), actions };
  });
});
const visits = people.flat();
const inside = (visit) => visit.day >= period.from && visit.day <= period.to;

const fits = (pattern, path) => new RegExp(`^${pattern.split('*').map((part) => part.replace(/[.\\/+?^${}()|[\]]/g, '\\$&')).join('.*')}$`, pattern.includes('*') ? 'i' : '').test(path);
const ORDER = ['page', 'event', 'step', 'others', 'more'];
const HERE = ['others', 'more'];
const text = (stop) => (stop ? (HERE.includes(stop.on) ? `(${stop.on})` : `${stop.on} ${stop.value}`) : '|');

/** Ce qui se montre d'une suite d'actions, du départ à l'arrivée ; null si elle n'y passe pas. `ends` : les étapes
 *  d'entonnoir, avec la page de chacune. */
function shown(actions, { through = 'pages', start, end, exclude = [], groups = [] }, ends = []) {
  let hushed = false;
  let list = actions.flatMap((a) => {
    const group = a.page && groups.find((pattern) => fits(pattern, a.page));
    const is = (stage) => Boolean(stage && (stage.page ? a.page && (fits(stage.page, a.page) || group === stage.page) : a.event === stage.event));
    const one = { on: a.page ? 'page' : 'event', value: a.page ? group || a.page : a.event, page: a.page, visit: a.visit, ts: a.ts, start: is(start), end: is(end), hushed };
    const read = through === 'all' || (through === 'pages') === Boolean(a.page);
    if (!one.start && !one.end && (!read || exclude.some(is))) { hushed ||= read || Boolean(a.page); return []; }
    hushed = false;
    return [one];
  });
  if (start) list = list.slice(list.findIndex((one) => one.start) >>> 0);
  if (end) {
    // Recharger la page du départ n'est pas y revenir.
    const again = (i) => Boolean(start) && list.slice(0, i + 1).every((one, k) => one.page && one.page === list[0].page && (!k || !one.hushed));
    const to = list.findIndex((one, i) => one.end && !again(i) && (i > 0 || !start));
    if (to < 0) return null;
    list = list.slice(0, to + 1);
  }
  if (!list.length && !ends.some(Boolean)) return null;
  const way = [];
  if (ends[0]) way.push({ ...ends[0], pages: [ends[0].page] });
  list.forEach((one, i) => {
    const last = way.at(-1); const arrives = Boolean(end) && i === list.length - 1;
    const same = last && one.page && last.visit === one.visit && (last.on === 'step' ? last.pages[0] === one.page : last.on === 'page' && last.value === one.value);
    if (!same || (arrives && start && way.length === 1)) { way.push({ ...one, pages: [one.page] }); return; }
    last.pages.push(one.page);
    if (arrives) last.ts = one.ts;
  });
  if (ends[1]) {
    const last = way.at(-1);
    if (last?.on === 'page' && ends[1].page && last.visit === ends[1].visit && last.pages.every((page) => page === ends[1].page)) way.pop();
    way.push(ends[1]);
  }
  return way;
}

/** La partie montrée d'un parcours, par distance au bout fixe ; null s'il n'y en a pas. */
function followed(part, { start, end, depth = 5 }, side) {
  if (!part?.length) return null;
  const closed = side ? side === 'between' : Boolean(start && end);
  const backward = side ? side === 'before' : Boolean(end && !start);
  const long = part.length > depth;
  if (closed) return { stops: long ? [...part.slice(0, depth - 2), { on: 'more', value: '' }, part.at(-1)] : part, cut: true, backward };
  return { stops: backward ? part.slice(-depth).reverse() : part.slice(0, depth), cut: long || part.length === depth, backward };
}

/** Les niveaux et les passages, tels que l'API les range. */
function drawn(ways, { nodes = 6 }) {
  const { backward } = ways[0] ?? {};
  const size = Math.max(0, ...ways.map(({ stops }) => stops.length));
  const levels = Array.from({ length: size }, (_, i) => {
    const counts = new Map();
    for (const { stops } of ways) if (stops[i]) counts.set(text(stops[i]), { on: stops[i].on, value: stops[i].value, count: (counts.get(text(stops[i]))?.count ?? 0) + 1 });
    const all = [...counts.values()].sort((a, b) => b.count - a.count || ORDER.indexOf(a.on) - ORDER.indexOf(b.on) || (a.value < b.value ? -1 : 1));
    const plain = all.filter((node) => ['page', 'event'].includes(node.on)).slice(0, nodes);
    const kept = all.filter((node) => ['step', 'more'].includes(node.on) || plain.includes(node));
    const others = all.filter((node) => !kept.includes(node)).reduce((sum, node) => sum + node.count, 0);
    return others ? [...kept, { on: 'others', value: '', count: others }] : kept;
  });
  const label = (i, stop) => (stop && !levels[i].some((node) => text(node) === text(stop)) ? '(others)' : text(stop));
  const links = new Map();
  for (const { stops, cut } of ways) {
    stops.forEach((stop, i) => {
      const next = stops[i + 1];
      if (!next && cut) return;
      const [near, far] = [label(i, stop), next ? label(i + 1, next) : '|'];
      const level = backward ? size - 2 - i : i;
      if (level < 0) return;
      const key = JSON.stringify([level, ...(backward ? [far, near] : [near, far])]);
      const found = links.get(key) ?? { count: 0, times: [] };
      found.count += 1;
      if (next?.ts && stop.ts) found.times.push(Math.abs(next.ts - stop.ts) / 1000);
      links.set(key, found);
    });
  }
  const mean = (times) => (times.length ? Number((times.reduce((a, b) => a + b, 0) / times.length).toFixed(6)) : null);
  return {
    followed: ways.length,
    levels: (backward ? levels.reverse() : levels).map((level) => level.map((node) => `${text(node)} ${node.count}`)),
    links: Object.fromEntries([...links].map(([key, { count, times }]) => [key, [count, mean(times)]]).sort()),
  };
}
/** La réponse, dite pareil. */
const read = ({ followed, levels, links }) => ({
  followed,
  levels: levels.map((level) => level.map((node) => `${text(node)} ${node.count}`)),
  links: Object.fromEntries(links.map(({ level, from, to, count, average }) => [JSON.stringify([level, text(levels[level][from]), text(levels[level + 1]?.[to])]), [count, average === null ? null : Number(average.toFixed(6))]]).sort()),
});

const ways = (query, list = visits.filter(inside)) => list.flatMap((visit) => {
  const way = followed(shown(visit.actions, query), query);
  return way ? [{ ...way, visit }] : [];
});

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  const events = visits.flatMap((visit) => visit.actions.map((a) => ({
    ts: a.ts, visitor: `${visit.who}-${visit.known ? '' : visit.day}`, ...(visit.known ? { user: visit.who } : {}), ua: visit.browser === 'Firefox' ? FIREFOX : BROWSER,
    u: `https://demo.test${a.page ?? '/fiche'}`, ...(a.event ? { t: 'event', n: a.event } : {}),
  })));
  const res = await importEvents({ cookie }, site.id, events.sort((a, b) => a.ts - b.ts));
  assert.equal(res.body.rejected, 0, JSON.stringify(res.body));
});

test('chaque étape et chaque passage, sur des définitions tirées au sort', async () => {
  const stage = () => one([{ page: '/' }, { page: '/tarifs' }, { page: '/p/2' }, { page: '/P/*' }, { event: 'Achat' }, { page: '/*' }]);
  let long = 0; let full = 0;
  for (let n = 0; n < 160; n += 1) {
    const query = {
      through: one(['pages', 'pages', 'events', 'all', 'all']),
      ...(draw(2) ? { start: stage() } : {}), ...(draw(3) ? {} : { end: stage() }),
      ...(draw(3) ? {} : { exclude: Array.from({ length: 1 + draw(2) }, stage) }), ...(draw(3) ? {} : { groups: one([['/p/*'], ['/p/1*', '/p/*'], ['/*a*', '/p/*']]) }),
      depth: 3 + draw(5), nodes: 2 + draw(8),
    };
    const wanted = drawn(ways(query), query);
    const found = await answer(query);
    assert.deepEqual(read(found), wanted, JSON.stringify(query));
    assert.equal(found.visits, visits.filter(inside).length);
    long += Object.keys(wanted.links).some((key) => key.includes('(more)')); full += wanted.followed > 50;
  }
  assert.ok(long > 5 && full > 60, `cas sans intérêt : ${long}, ${full}`);
  assert.deepEqual(read(await answer({})), drawn(ways({}), {}), 'cinq étapes et six pages par défaut');
});

test('les liens arrivent du plus au moins suivi, et les conditions choisissent les visites', async () => {
  const { links } = await answer({ nodes: 15 });
  links.slice(1).forEach((link, i) => assert.ok(link.level > links[i].level || (link.level === links[i].level && link.count <= links[i].count)));
  const cases = [
    [[{ on: 'session', key: 'browser', op: 'is', values: ['Firefox'] }], (v) => v.browser === 'Firefox'],
    [[{ on: 'page', key: 'path', op: 'is', values: ['/tarifs'] }], (v) => v.actions.some((a) => a.page === '/tarifs')],
    [[{ on: 'page', key: 'path', op: 'is_not', values: ['/tarifs'] }], (v) => !v.actions.some((a) => a.page === '/tarifs')],
  ];
  for (const [filters, keep] of cases) {
    const list = visits.filter((v) => inside(v) && keep(v));
    const found = await answer({ start: { page: '/' }, where: { groups: [{ filters }] } });
    assert.deepEqual(read(found), drawn(ways({ start: { page: '/' } }, list), {}), JSON.stringify(filters));
    assert.equal(found.visits, list.length);
  }
  const firefox = await answer({}, { params: '?browser=Firefox' });
  assert.deepEqual([read(firefox), firefox.visits], [drawn(ways({}, visits.filter((v) => inside(v) && v.browser === 'Firefox')), {}), visits.filter((v) => inside(v) && v.browser === 'Firefox').length]);
  const empty = await answer({ start: { page: '/jamais' } });
  assert.deepEqual([empty.followed, empty.levels, empty.links], [0, [], []]);
});

/** Le chemin retenu d'un entonnoir, cherché parmi tous : le plus profond, arrivé le premier, parti le plus tard. */
function best(actions, steps, { any, span = Infinity }) {
  let kept = []; let series = [];
  const rank = (path) => [path.at(-1), -path[0], ...path];
  const better = (path) => {
    if (path.length !== kept.length) return path.length > kept.length;
    const [a, b] = [rank(path), rank(kept)]; const at = a.findIndex((n, i) => n !== b[i]);
    return at >= 0 && a[at] < b[at];
  };
  const walk = (path, done) => {
    if (path.length && better(path)) { kept = path; series = done; }
    for (let i = path.length ? path.at(-1) + 1 : 0; i < actions.length; i += 1) {
      if (!path.length && !inside(actions[i].visit)) continue;
      if (path.length && actions[i].ts - actions[path[0]].ts > span) break;
      steps.forEach((step, n) => { if ((any ? !done.includes(n) : n === path.length) && step(actions[i])) walk([...path, i], [...done, n]); });
    }
  };
  walk([], []);
  return kept.map((i, n) => ({ ...actions[i], series: series[n] }));
}

test('autour d\'une étape d\'entonnoir : ce qui y mène, ce qui la suit, et où l\'on abandonne', async () => {
  const series = [{ page: '/' }, { page: '/tarifs' }, { events: ['Achat'] }];
  const steps = [(a) => a.page === '/', (a) => a.page === '/tarifs', (a) => a.event === 'Achat'];
  let seen = 0;
  for (const more of [{}, { order: 'any' }, { across: 'visitor', window: { n: 6, unit: 'day' } }, { where: { groups: [{ filters: [{ on: 'session', key: 'browser', op: 'is', values: ['Chrome'] }] }] } }]) {
    const lists = (more.across ? people.filter(([visit]) => visit.known) : visits.filter(inside).map((visit) => [visit])).filter(([visit]) => !more.where || visit.browser === 'Chrome');
    const paths = lists.flatMap((list) => {
      const actions = list.flatMap((visit) => visit.actions.map((a) => ({ ...a, visit })));
      const path = best(actions, steps, { any: more.order === 'any', span: more.window ? 6 * DAY : Infinity });
      return path.length ? [{ path, actions }] : [];
    });
    for (const [rank, step] of ['A', 'B', 'C'].entries()) for (const side of ['before', 'between', 'after', 'stopped']) {
      const query = { through: one(['pages', 'all', 'events']), depth: 3 + draw(4), nodes: 3 + draw(4), ...(draw(2) ? { groups: ['/p/*'] } : {}), funnel: { of: { series, ...more }, step, side } };
      if ((side === 'between' && !rank) || (side === 'stopped' && rank === 2)) { assert.equal((await ask(query)).status, 400); continue; }
      const list = paths.filter(({ path }) => (side === 'stopped' ? path.length === rank + 1 : path.length > rank)).map(({ path, actions }) => {
        const at = path[rank];
        const end = (n) => ({ on: 'step', value: 'ABC'[path[n].series], page: query.through === 'events' ? undefined : path[n].page, visit: path[n].visit, ts: path[n].ts });
        const mine = side === 'between' ? actions : actions.filter((a) => a.visit === at.visit);
        const kept = mine.filter((a) => (side === 'before' ? a.ts < at.ts : side === 'between' ? a.ts > path[rank - 1].ts && a.ts < at.ts : a.ts > at.ts));
        return followed(shown(kept, query, side === 'before' ? [null, end(rank)] : side === 'between' ? [end(rank - 1), end(rank)] : [end(rank)]), query, side);
      });
      const found = await answer(query);
      assert.deepEqual(read(found), drawn(list, query), JSON.stringify(query));
      assert.equal(found.visits, null);
      seen += list.length > 20;
    }
  }
  assert.ok(seen > 25, `cas sans intérêt : ${seen}`);
  // Autant que l'entonnoir en montre.
  const funnel = (await call('POST', url(site, '/preview'), { cookie, body: { kind: 'funnel', series, period } })).body.funnel.lines[0].reached;
  assert.equal((await answer({ funnel: { of: { series, period: '7d', breakdown: { by: [{ on: 'session', key: 'device' }] } }, step: 'B', side: 'after' } })).followed, funnel[1]);
});

test('les personnes derrière une page, un passage ou une sortie', async () => {
  const count = (list) => ({
    users: [...new Set(list.filter(({ visit }) => visit.known).map(({ visit }) => visit.who))].sort(),
    anonymous: new Set(list.filter(({ visit }) => !visit.known).map(({ visit }) => `${visit.who} ${visit.day}`)).size,
  });
  const behind = async (query, point) => {
    const { status, body } = await call('POST', url(site, '/people?limit=300'), { cookie, body: { query: { kind: 'paths', period, ...query }, point } });
    assert.equal(status, 200, JSON.stringify(body));
    return { users: body.people.map((person) => person.user).sort(), anonymous: body.anonymous };
  };
  const stageOf = (node) => ({ [node.on]: node.value });
  for (const query of [{ groups: ['/p/*'] }, { through: 'all', start: { page: '/tarifs' }, depth: 4 }, { end: { event: 'Achat' }, through: 'all', depth: 4 }, { start: { page: '/' }, end: { page: '/tarifs' }, depth: 4 }]) {
    const list = ways(query);
    const found = await answer(query);
    const backward = Boolean(query.end && !query.start);
    const step = (level) => (backward ? found.levels.length - 1 - level : level);
    const at = (way, i, node) => way.stops[i]?.on === node.on && way.stops[i].value === node.value;
    assert.deepEqual(await behind(query, {}), count(list));
    assert.deepEqual(await behind(query, { step: 3 }), count(list.filter((way) => way.stops.length > 3)), 'ceux qui vont jusque-là');
    for (const [level, nodes] of found.levels.entries()) for (const node of nodes.filter((node) => !HERE.includes(node.on)).slice(0, 3)) {
      assert.deepEqual(await behind(query, { step: step(level), stage: stageOf(node) }), count(list.filter((way) => at(way, step(level), node))), `${JSON.stringify(query)} ${level} ${text(node)}`);
    }
    for (const link of found.links.filter((_, i) => i % 4 === 0)) {
      const [from, to] = [found.levels[link.level][link.from], found.levels[link.level + 1]?.[link.to]];
      if ([from, to].some((node) => node && HERE.includes(node.on))) continue;
      const [near, far] = backward ? [step(link.level + 1), step(link.level)] : [link.level, link.level + 1];
      const [here, there] = backward ? [to, from] : [from, to];
      const wanted = count(list.filter((way) => at(way, near, here) && (there ? at(way, far, there) : !way.stops[far])));
      const point = !there ? { step: near, stage: stageOf(here), missed: true } : { step: backward ? far : near, stage: stageOf(from), next: stageOf(to) };
      assert.deepEqual(await behind(query, point), wanted, `${JSON.stringify(query)} ${JSON.stringify(point)}`);
    }
  }
  const series = [{ page: '/' }, { page: '/tarifs' }];
  const around = { funnel: { of: { series }, step: 'A', side: 'stopped' } };
  const stopped = (await call('POST', url(site, '/people?limit=300'), { cookie, body: { query: { kind: 'funnel', series, period }, point: { id: 'A', missed: true } } })).body;
  const after = await behind(around, {});
  assert.deepEqual([after.users.length, after.anonymous], [stopped.total, stopped.anonymous], 'les mêmes que l\'entonnoir');
  assert.equal((await call('POST', url(site, '/people'), { cookie, body: { query: { kind: 'paths' }, point: { step: 5 } } })).status, 400);
  // Ce que le parcours ne montre pas ne s'ouvre pas : un zéro y serait faux.
  const [a, b] = [{ page: '/' }, { page: '/tarifs' }];
  for (const [query, point] of [[{}, { stage: b }], [{ depth: 2 }, { step: 1, missed: true }], [{ depth: 2 }, { step: 1, next: b }], [{ start: a, end: b }, { step: 1, missed: true }], [{ end: b }, { step: 0, next: a }]]) {
    const { status, body } = await call('POST', url(site, '/people'), { cookie, body: { query: { kind: 'paths', ...query }, point } });
    assert.deepEqual([status, body.error?.code], [400, 'bad_request'], JSON.stringify([query, point]));
  }
  // Entre deux étapes, l'arrivée n'est pas à la même distance pour tous.
  const between = { funnel: { of: { series, across: 'visitor' }, step: 'B', side: 'between' } };
  const { levels, links } = await answer(between);
  const arrivals = levels.flatMap((nodes, level) => nodes.filter((node) => node.value === 'B').map((node) => [level, node.count]));
  assert.ok(arrivals.length > 1, 'cas sans intérêt');
  for (const [level, wanted] of arrivals) assert.equal((await behind(between, { step: level, stage: { step: 'B' } })).users.length, wanted);
  for (const link of links.filter((one) => levels[one.level + 1]?.[one.to]?.value === 'B' && levels[one.level][one.from].on === 'page')) {
    assert.equal((await behind(between, { step: link.level, stage: stageOf(levels[link.level][link.from]), next: { step: 'B' } })).users.length, link.count);
  }
});

/** Un site à part : `plan` dit combien font chaque suite, une action toutes les minutes, ou au même instant si elle commence
 *  par « = ». Une adresse commence par « / » ; « ~ » passe au lendemain. */
async function madeOf(plan, settings) {
  const project = await newProject(cookie, settings);
  const start = Date.parse(`${ago(10)}T09:00:00Z`);
  const events = plan.flatMap(([n, way], k) => Array.from({ length: n }, (_, i) => {
    let ts = start - 60_000;
    return way.split(' ').flatMap((one) => {
      if (one === '~') { ts += DAY; return []; }
      const name = one.replace('=', '');
      if (!one.startsWith('=')) ts += 60_000;
      const page = name.startsWith('/');
      return [{ ts, visitor: `${k}-${i}`, user: `u${k}-${i}`, ua: BROWSER, u: `https://demo.test${page ? name : '/'}`, ...(page ? {} : { t: 'event', n: name }), ...(name === 'matomo_goal' ? { p: { goal_id: 3 } } : {}) }];
    });
  }).flat());
  const res = await importEvents({ cookie }, project.id, events);
  assert.equal(res.body.rejected, 0, JSON.stringify(res.body));
  return project;
}
/** Les étapes d'un parcours, une ligne chacune. */
const told = ({ levels }) => levels.map((nodes) => nodes.map((node) => `${node.on === 'others' ? '*' : node.value} ${node.count}`).join(', '));

test('au même instant qu\'une étape, une page n\'est ni perdue ni comptée deux fois', async () => {
  const project = await madeOf([[10, '/panier Commande =/merci /fin'], [5, '/panier Commande']]);
  const funnel = (side, step = 'B', series = [{ page: '/panier' }, { events: ['Commande'] }]) => answer({ funnel: { of: { series }, step, side } }, { project });
  assert.deepEqual(told(await funnel('after')), ['B 15', '/merci 10', '/fin 10']);
  assert.deepEqual(told(await funnel('before')), ['/panier 15', 'B 15']);
  assert.deepEqual(told(await funnel('between')), ['A 15', 'B 15']);
  // Deux étapes du même instant : la première précède l'autre, et n'est pas à sa suite.
  const tied = [{ page: '/merci' }, { events: ['Commande'] }];
  assert.deepEqual(told(await funnel('before', 'B', tied)), ['/panier 10', '/merci 10', 'B 10']);
  assert.deepEqual(told(await funnel('after', 'B', tied)), ['B 10', '/fin 10']);
  const next = await call('POST', url(project, '/next?step=A'), { cookie, body: { kind: 'funnel', period, series: [{ events: ['Commande'] }, { events: ['Rien'] }] } });
  assert.deepEqual([next.body.stopped, next.body.left, next.body.pages], [15, 5, [{ path: '/merci', count: 10 }]]);
});

test('une étape se nomme par ce que l\'on y fait vraiment, et sa page se recharge sans compter', async () => {
  const project = await madeOf([[10, '/tarifs / /aide'], [6, '/ /p/1 /p/1 /fin']]);
  const around = (of, step, side) => answer({ funnel: { of, step, side } }, { project });
  const any = { order: 'any', series: [{ page: '/' }, { page: '/tarifs' }] };
  assert.deepEqual(told(await around(any, 'B', 'before')), ['/tarifs 10', 'A 10'], 'la deuxième faite est « / »');
  assert.deepEqual(told(await around(any, 'A', 'after')), ['B 10, A 6', '/ 10, /p/1 6', '/aide 10, /fin 6']);
  const goal = (await call('POST', `${API}/projects/${project.id}/goals`, { cookie, body: { name: 'Fiche', kind: 'page', value: '/p/1' } })).body;
  assert.ok(goal.id, JSON.stringify(goal));
  for (const step of [{ page: '/p/1' }, { events: ['$pageview'], filters: [{ on: 'page', key: 'path', op: 'starts_with', values: ['/p/'] }] }, { goal: goal.id }]) {
    assert.deepEqual(told(await around({ series: [{ page: '/' }, step] }, 'B', 'after')), ['B 6', '/fin 6'], JSON.stringify(step));
  }
  assert.deepEqual(told(await around({ series: [{ page: '/' }, {}] }, 'B', 'after')), ['B 16', '/fin 6'], 'n\'importe quelle action : /aide, ou /p/1 rechargée');
  const visitor = await madeOf([[8, '/a ~ /a /b ~ /b /tarifs']]);
  const way = await answer({ funnel: { of: { across: 'visitor', series: [{ page: '/a' }, { page: '/tarifs' }] }, step: 'B', side: 'between' } }, { project: visitor });
  assert.deepEqual(told(way), ['A 8', '/b 8', '/b 8', 'B 8'], 'revue le lendemain, une page compte');
  // Deux étapes sur la même page, rechargée ou séparées par une page tue : la première reste.
  const reloaded = await madeOf([[7, '/x /x /fin'], [5, '/x /y /x /fin']]);
  const twice = (more) => answer({ ...more, funnel: { of: { series: [{ page: '/x' }, { page: '/x' }] }, step: 'B', side: 'between' } }, { project: reloaded });
  assert.deepEqual(told(await twice({})), ['A 12', 'B 7, /y 5', 'B 5']);
  const hushed = await twice({ exclude: [{ page: '/y' }] });
  assert.deepEqual([told(hushed), hushed.links[0].count, hushed.links[0].average], [['A 12', 'B 12'], 12, 85]);
});

test('un départ ou une arrivée d\'une autre sorte se voient, et réunir des pages ne les perd pas', async () => {
  const project = await madeOf([[10, '/ Achat /merci /p/1 /p/2 /fin'], [5, '/ /a']]);
  const ask = async (query) => told(await answer(query, { project }));
  assert.deepEqual(await ask({ start: { event: 'Achat' } }), ['Achat 10', '/merci 10', '/p/1 10', '/p/2 10', '/fin 10']);
  assert.deepEqual(await ask({ end: { event: 'Achat' } }), ['/ 10', 'Achat 10']);
  assert.deepEqual(await ask({ through: 'events', start: { page: '/' } }), ['/ 15', 'Achat 10']);
  assert.deepEqual(await ask({ groups: ['/P/*'], start: { page: '/p/1' }, end: { page: '/p/2' } }), ['/P/* 10', '/P/* 10']);
  assert.deepEqual((await answer({ groups: ['/p/*'], start: { page: '/p/2' } }, { project })).links[0].average, 60);
  // Même un événement système, que rien d'autre ne montre.
  const bridge = await madeOf([[6, '/a matomo_goal /b']]);
  for (const through of ['pages', 'events', 'all']) {
    const [from, to] = [await answer({ through, start: { event: '$matomo_goal' } }, { project: bridge }), await answer({ through, start: { page: '/a' }, end: { event: '$matomo_goal' } }, { project: bridge })];
    assert.deepEqual([told(from), told(to)], [through === 'events' ? ['$matomo_goal 6'] : ['$matomo_goal 6', '/b 6'], ['/a 6', '$matomo_goal 6']], through);
    assert.deepEqual(told(await answer({ through }, { project: bridge })), through === 'events' ? [] : ['/a 6', '/b 6'], 'sans l’avoir demandé, il ne se voit pas');
  }
});

test('une définition se garde telle quelle, et le journal dit ce qu\'elle lit', async () => {
  const query = { kind: 'paths', through: 'all', start: { page: '/' }, exclude: [{ page: '/aide' }], groups: ['/p/*'], depth: 7, nodes: 4, period, look: { chart: 'table', least: 5 } };
  const { status, body } = await call('POST', url(site), { cookie, body: { name: 'Depuis l\'accueil', query } });
  assert.equal(status, 200, JSON.stringify(body));
  assert.deepEqual(body.query, query);
  const report = (await call('GET', url(site, `/${body.id}/report`), { cookie })).body;
  assert.deepEqual(report.paths, await answer(query));
  assert.deepEqual([report.kind, report.axis, report.lines], ['paths', [], []]);
  assert.deepEqual((await call('GET', url(site, '?kind=paths'), { cookie })).body.insights.map((one) => one.id), [body.id]);
  for (const wrong of [{ groups: ['/p'] }, { depth: 1 }, { start: { page: 'tarifs' } }, { steps: 3 }, { nodes: 40 }, { start: { page: '/', event: 'Achat' } }, { start: {} }, { start: { page: '/' }, funnel: { of: { series: [{ page: '/' }, { page: '/a' }] }, step: 'A', side: 'after' } }]) {
    const res = await ask(wrong);
    assert.ok([400, 422].includes(res.status), `${JSON.stringify(wrong)} ${res.status}`);
    if (wrong.start?.page && wrong.start.event) assert.deepEqual([res.status, res.body.error.code], [422, 'invalid_body']);
  }
});

test('un jeton de lecture suit les pages, pas les personnes', async () => {
  const { token } = await newToken(cookie, site.id, 'read');
  assert.equal((await ask({}, { auth: { token } })).status, 200);
  assert.equal((await ask({ where: { groups: [{ filters: [{ on: 'person', key: 'email', op: 'is', values: ['a'] }] }] } }, { auth: { token } })).status, 403);
  assert.equal((await call('POST', url(site, '/people'), { token, body: { query: { kind: 'paths' }, point: {} } })).status, 403);
});

test('le mode sans bandeau suit les pages, à la dizaine, et rien de plus', async () => {
  const quiet = await newProject(cookie, { exempt: true });
  const start = Date.parse(`${ago(6)}T09:00:00Z`);
  const plan = [[14, ['/', '/a', '/fin']], [7, ['/', '/b', '/fin']], [3, ['/', '/rare', '/fin']]];
  const events = plan.flatMap(([n, pages], k) => Array.from({ length: n }, (_, i) => pages.map((page, j) => ({ ts: start + j * 60_000, visitor: `${k}-${i}`, ua: BROWSER, u: `https://demo.test${page}` }))).flat());
  assert.equal((await importEvents({ cookie }, quiet.id, events)).body.rejected, 0);
  const options = { project: quiet };
  const all = await answer({}, options);
  assert.deepEqual([all.visits, read(all)], [24, {
    followed: 20, levels: [['page / 20'], ['page /a 10', 'page /b 10'], ['page /fin 20']],
    links: { '[0,"page /","page /a"]': [10, null], '[0,"page /","page /b"]': [10, null], '[1,"page /a","page /fin"]': [10, null], '[1,"page /b","page /fin"]': [10, null], '[2,"page /fin","|"]': [20, null] },
  }]);
  assert.deepEqual(read(await answer({ end: { page: '/fin' }, depth: 2 }, options)).levels, [['page /a 10', 'page /b 10'], ['page /fin 20']]);
  assert.deepEqual(read(await answer({ start: { page: '/rare' } }, options)), { followed: 0, levels: [], links: {} });
  for (const closed of [{ through: 'all' }, { exclude: [{ page: '/a' }] }, { groups: ['/*'] }, { nodes: 5 }, { start: { page: '/' }, end: { page: '/fin' } }, { start: { event: 'Achat' } }, { start: { page: '/*' } },
    { funnel: { of: { series: [{ page: '/' }, { page: '/a' }] }, step: 'A', side: 'after' } }, { where: { groups: [{ filters: [{ on: 'session', key: 'browser', op: 'is', values: ['Chrome'] }] }] } }]) {
    assert.equal((await ask(closed, options)).status, 403, JSON.stringify(closed));
  }
});

test('un lien de partage demande un accord, et tait ce que peu de visites font', async () => {
  const shop = await newProject(cookie);
  const start = Date.parse(`${ago(6)}T09:00:00Z`);
  const plan = [[9, ['/', '/a']], [3, ['/', '/b']], [2, ['/', '/c']], [6, ['/', '/cache', '/fin']]];
  // Multiplié par le vrai nombre de visites, un temps moyen à la milliseconde le donnerait.
  const events = plan.flatMap(([n, pages], k) => Array.from({ length: n }, (_, i) => pages.map((page, j) => ({ ts: start + j * (60_000 + 17 * i), visitor: `${k}-${i}`, ua: BROWSER, u: `https://demo.test${page}` }))).flat());
  assert.equal((await importEvents({ cookie }, shop.id, events)).body.rejected, 0);
  const saved = (await call('POST', url(shop), { cookie, body: { name: 'Parcours', query: { kind: 'paths', period, exclude: [{ page: '/cache' }] } } })).body;
  const link = (await call('POST', `${API}/projects/${shop.id}/shares`, { cookie, body: { locked: false, insight_id: saved.id } })).body.share;
  const shared = `${API}/shared/${link.token}`;
  assert.equal(link.sensitive.length, 1, 'des adresses de pages demandent un accord');
  const tile = async () => (await call('GET', shared)).body.board.groups[0].tiles[0];
  assert.equal((await tile()).closed, true);
  assert.equal((await call('PUT', `${API}/projects/${shop.id}/shares/${link.id}/approvals/${link.sensitive[0].seal}`, { cookie })).status, 200);
  const open = await tile();
  assert.deepEqual([open.insight.skips, open.insight.query.exclude, open.insight.filtered], [true, undefined, false], 'on sait que des pages manquent, pas lesquelles');
  const report = async (path) => (await call('GET', `${path}/tiles/t1/report`)).body.answer;
  const seen = await report(shared);
  assert.equal(seen.rounded, true);
  assert.deepEqual(read(seen.paths), {
    followed: 20, levels: [['page / 20'], ['page /a 10', 'page /fin 10', '(others) 10']],
    links: { '[0,"page /","(others)"]': [10, 60], '[0,"page /","page /a"]': [10, 60], '[0,"page /","page /fin"]': [10, 120], '[1,"page /a","|"]': [10, null], '[1,"page /fin","|"]': [10, null], '[1,"(others)","|"]': [10, null] },
  });
  // Moins de cinq visites : pas même leur nombre.
  const quiet = async (query) => {
    const few = (await call('POST', url(shop), { cookie, body: { name: 'Rare', query: { kind: 'paths', period, ...query } } })).body;
    const rare = (await call('POST', `${API}/projects/${shop.id}/shares`, { cookie, body: { locked: false, insight_id: few.id } })).body.share;
    await call('PUT', `${API}/projects/${shop.id}/shares/${rare.id}/approvals/${rare.sensitive[0].seal}`, { cookie });
    return (await report(`${API}/shared/${rare.token}`)).paths;
  };
  const only = (page) => ({ where: { groups: [{ filters: [{ on: 'page', key: 'path', op: 'is', values: [page] }] }] } });
  const nothing = { followed: 0, levels: [], links: [] };
  assert.deepEqual(await quiet({ start: { page: '/b' } }), { visits: 20, ...nothing });
  assert.deepEqual(await quiet(only('/b')), { visits: null, ...nothing }, 'ni même celui des visites que des conditions choisissent');
  assert.deepEqual(await quiet(only('/jamais')), { visits: 0, ...nothing });
  assert.equal((await quiet(only('/fin'))).visits, 10);
});
