// Les personnes derrière un nombre (docs/analyses.md) : chaque liste est comparée au nombre que montre l'analyse, et à
// un compte fait ici ; ce que ferment un jeton, le mode sans bandeau et l'effacement d'une personne.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { siteDay } from '../dev/fixtures.mjs';
import { API, BROWSER, call, importEvents, login, newProject, newToken } from './helpers.mjs';

const DAY = 86_400_000;
const NOW = Date.now();
const FIREFOX = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';
const PAGES = ['/', '/tarifs', '/aide'];

let cookie; let site;
const url = (project, path = '') => `${API}/projects/${project.id}/insights${path}`;
const preview = async (query, project = site) => {
  const res = await call('POST', url(project, '/preview'), { cookie, body: query });
  assert.equal(res.status, 200, JSON.stringify(res.body));
  return res.body;
};
const ask = (query, point, { project = site, auth = { cookie }, params = '' } = {}) => call('POST', url(project, `/people?limit=200${params}`), { ...auth, body: { query, point } });
/** Les identifiants des personnes, triés, et combien d'anonymes. */
async function behind(query, point, options) {
  const { status, body } = await ask(query, point, options);
  assert.equal(status, 200, `${JSON.stringify(query)} ${JSON.stringify(point)} ${JSON.stringify(body)}`);
  assert.equal(body.total, body.people.length, 'tout tient dans une page');
  return { users: body.people.map((one) => one.user).sort(), anonymous: body.anonymous };
}

// Facultatif : la commande psql (bin/dev test et la CI la donnent) efface une fiche en laissant ses visites, ce qu'aucune route ne fait.
const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
async function sql(text) {
  const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-q', '-f', '-'], { stdio: ['pipe', 'ignore', 'inherit'] });
  child.stdin.end(text);
  assert.equal(await new Promise((resolve) => child.on('close', resolve)), 0);
}

let seed = 77_221;
const draw = (n) => { seed = (seed * 1103515245 + 12345) % 2147483648; return Math.floor((seed / 2147483648) * n); };
const dayOf = (ts) => siteDay(ts / 1000);
const ago = (days) => dayOf(NOW - days * DAY);

/** Des visites sur vingt jours : deux personnes sur trois sont reconnues. */
const visits = Array.from({ length: 48 }, (_, who) => {
  const known = who % 3 !== 2; const ua = who % 4 ? BROWSER : FIREFOX;
  const days = [...new Set(Array.from({ length: 1 + draw(6) }, () => 1 + draw(20)))];
  return days.map((days) => {
    const start = Date.parse(`${ago(days)}T07:00:00Z`) + draw(600) * 60_000;
    const actions = Array.from({ length: 1 + draw(5) }, (_, i) => ({ ts: start + i * 180_000, ...(draw(4) ? { page: PAGES[draw(3)] } : { event: 'Achat', prix: draw(3) ? String(5 * draw(9)) : 'offert' }) }));
    return { who: `p${who}`, known, browser: who % 4 ? 'Chrome' : 'Firefox', ua, start, day: dayOf(start), actions };
  });
}).flat();

/** Qui compte, d'après ce qu'on garde de chaque visite ; un anonyme compte une fois par jour. */
const count = (keep) => {
  const kept = visits.filter(keep);
  return { users: [...new Set(kept.filter((v) => v.known).map((v) => v.who))].sort(), anonymous: new Set(kept.filter((v) => !v.known).map((v) => `${v.who} ${v.day}`)).size };
};
const bought = (visit) => visit.actions.some((a) => a.event === 'Achat');
const period = { from: ago(14), to: ago(1) };
const inside = (visit) => visit.day >= period.from && visit.day <= period.to;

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

test('une tendance : qui a compté chaque jour, sur la période, sous une valeur', async () => {
  const cases = [
    [{}, () => true],
    [{ events: ['Achat'] }, bought],
    [{ events: ['Achat'], math: 'sum', property: { on: 'event', key: 'prix' } }, (v) => v.actions.some((a) => a.prix && a.prix !== 'offert')],
    [{ page: '/tarifs', math: 'visitors' }, (v) => v.actions.some((a) => a.page === '/tarifs')],
  ];
  for (const [series, keep] of cases) {
    const query = { kind: 'trends', interval: 'day', period, series: [{ page: '/aide' }, series] };
    const { axis } = await preview(query);
    assert.deepEqual(await behind(query, { id: 'B' }), count((v) => inside(v) && keep(v)), JSON.stringify(series));
    for (const at of axis) assert.deepEqual(await behind(query, { id: 'B', at }), count((v) => v.day === at && keep(v)), `${JSON.stringify(series)} ${at}`);
  }
  // Le nombre de la liste est celui de la courbe.
  const visitors = { kind: 'trends', interval: 'week', period, series: [{ math: 'visitors' }], breakdown: { by: [{ on: 'session', key: 'browser' }] } };
  const answer = await preview(visitors);
  for (const line of answer.lines) {
    for (const [rank, at] of answer.axis.entries()) {
      const { users, anonymous } = await behind(visitors, { id: 'A', at, labels: line.labels });
      assert.equal(users.length + anonymous, line.values[rank], `${line.labels} ${at}`);
    }
    assert.deepEqual(await behind(visitors, { labels: line.labels }), count((v) => inside(v) && v.browser === line.labels[0]));
  }
  // À l'heure, et sur une fenêtre de sept jours.
  const hourly = { kind: 'trends', interval: 'hour', period: { from: ago(3), to: ago(3) }, series: [{ math: 'visitors' }] };
  const hours = await preview(hourly);
  for (const [rank, at] of hours.axis.entries()) {
    const { users, anonymous } = await behind(hourly, { at });
    assert.equal(users.length + anonymous, hours.lines[0].values[rank] ?? 0, at);
  }
  for (const interval of ['day', 'week']) {
    const active = { kind: 'trends', interval, period: { from: ago(9), to: ago(1) }, series: [{ math: 'active_7d' }] };
    const week = await preview(active);
    for (const [rank, at] of week.axis.entries()) {
      const { users, anonymous } = await behind(active, { at });
      assert.deepEqual([users.length, anonymous], [week.lines[0].values[rank], 0], `${interval} ${at}`);
    }
  }
});

test('assiduité et cycle de vie : autant de personnes que le nombre montré', async () => {
  const sticky = { kind: 'stickiness', interval: 'day', period, series: [{}] };
  const { axis, lines } = await preview(sticky);
  for (const [rank, at] of axis.entries()) {
    const { users, anonymous } = await behind(sticky, { at: String(at) });
    assert.deepEqual([users.length, anonymous], [lines[0].values[rank], 0], `${at} jours`);
    const days = new Map(); visits.filter((v) => inside(v) && v.known).forEach((v) => days.set(v.who, (days.get(v.who) ?? new Set()).add(v.day)));
    assert.deepEqual(users, [...days].filter(([, set]) => set.size === rank + 1).map(([who]) => who).sort());
  }
  // Chaque série a les siennes.
  const both = { ...sticky, series: [{}, { page: '/aide' }] };
  const several = await preview(both);
  for (const line of several.lines) assert.equal((await behind(both, { id: line.id, at: '1' })).users.length, line.values[0], line.id);
  assert.notEqual(several.lines[0].values[0], several.lines[1].values[0]);
  for (const interval of ['day', 'week']) {
    const cycle = { kind: 'lifecycle', interval, period, series: [{}] };
    const lived = await preview(cycle);
    for (const line of lived.lines) {
      for (const [rank, at] of lived.axis.entries()) {
        const { users } = await behind(cycle, { id: line.id, at });
        assert.equal(users.length, line.values[rank] ?? 0, `${interval} ${line.id} ${at}`);
      }
      assert.equal((await behind(cycle, { id: line.id })).users.length, line.total ?? 0, `${interval} ${line.id}`);
    }
  }
});

test('un entonnoir : ceux qui franchissent une étape, et ceux qui s\'y arrêtent', async () => {
  const series = [{ page: '/' }, { page: '/tarifs' }, { events: ['Achat'] }];
  for (const more of [{}, { across: 'visitor', window: { n: 14, unit: 'day' } }, { order: 'any' }, { breakdown: { by: [{ on: 'session', key: 'browser' }] } }]) {
    const query = { kind: 'funnel', period, series, ...more };
    const { funnel, axis } = await preview(query);
    const people = async (point) => { const { users, anonymous } = await behind(query, point); return { users, size: users.length + anonymous }; };
    const [whole] = funnel.lines;
    const all = await people({ id: 'A' });
    assert.ok(all.size > 3, 'cas sans intérêt');
    if (more.across === 'visitor') for (const [rank, id] of ['A', 'B', 'C'].entries()) assert.equal((await people({ id })).size, whole.reached[rank], `${JSON.stringify(more)} ${id}`);
    for (const id of ['A', 'B']) {
      const [here, stopped, next] = [await people({ id }), await people({ id, missed: true }), await people({ id: id === 'A' ? 'B' : 'C' })];
      assert.ok(stopped.users.every((user) => here.users.includes(user)), 'on ne s\'arrête pas à une étape qu\'on n\'a pas franchie');
      assert.deepEqual([...new Set([...stopped.users, ...next.users])].sort(), here.users, 'on s\'arrête ou on continue');
      if (more.across === 'visitor') assert.equal(stopped.size + next.size, here.size);
    }
    // Pas à pas, ils se retrouvent tous.
    const steps = await Promise.all(axis.map((at) => people({ id: 'A', at })));
    assert.deepEqual([...new Set(steps.flatMap((one) => one.users))].sort(), all.users);
    if (more.breakdown) {
      const values = await Promise.all(funnel.lines.slice(1).map((line) => people({ id: 'A', labels: line.labels })));
      assert.ok(values.length === 2 && values.every((one) => one.size), 'deux navigateurs');
      assert.deepEqual([...new Set(values.flatMap((one) => one.users))].sort(), all.users);
      for (const [i, line] of funnel.lines.slice(1).entries()) assert.deepEqual(values[i].users.filter((user) => (user.slice(1) % 4 ? 'Chrome' : 'Firefox') !== line.labels[0]), []);
    }
  }
});

test('une rétention : la cohorte, ceux qui reviennent, et ceux qui ne reviennent pas', async () => {
  for (const more of [{}, { cumulative: true }, { start: 'recurring' }, { breakdown: { by: [{ on: 'session', key: 'browser' }] } }]) {
    const query = { kind: 'retention', interval: 'day', steps: 5, period, series: [{}], ...more };
    const { retention } = await preview(query);
    for (const line of retention.lines) {
      const labels = line.labels.length ? { labels: line.labels } : {};
      for (const [cohort, at] of retention.cohorts.entries()) {
        const everyone = await behind(query, { at, ...labels });
        assert.deepEqual([everyone.users.length, everyone.anonymous], [line.sizes[cohort], 0], `${JSON.stringify(more)} ${at}`);
        if (cohort % 4) continue;
        for (let step = 0; step <= 5; step += 1) {
          if (line.returned[cohort][step] === null) continue;
          const back = await behind(query, { at, step, ...labels });
          const missed = await behind(query, { at, step, missed: true, ...labels });
          assert.equal(back.users.length, line.returned[cohort][step], `${JSON.stringify(more)} ${at} ${step}`);
          assert.deepEqual([...back.users, ...missed.users].sort(), everyone.users);
        }
      }
    }
  }
});

test('une rétention par page : deux départs du même instant, et un pas à venir', async () => {
  const shop = await newProject(cookie);
  const pages = ['/', '/tarifs', '/aide', '/panier'];
  const start = Date.parse(`${ago(12)}T09:00:00Z`);
  const events = Array.from({ length: 60 }, (_, i) => [0, 1, 7, 8].flatMap((day) => Array.from({ length: 3 }, (_, n) => (
    { user: `p${i}`, visitor: `p${i}`, ua: BROWSER, ts: start + day * DAY + (i % 7) * 60_000, u: `https://demo.test${pages[(i * 7 + day + n) % 4]}` })))).flat();
  assert.equal((await importEvents({ cookie }, shop.id, events)).body.rejected, 0);
  for (const from of ['recurring', 'first_in_period', 'first_ever']) {
    const query = { kind: 'retention', interval: 'day', steps: 3, start: from, period: { from: ago(13), to: ago(0) }, series: [{ events: ['$pageview'] }], breakdown: { by: [{ on: 'page', key: 'path' }] } };
    const { retention } = await preview(query, shop);
    let compared = 0;
    for (const line of retention.lines.filter((one) => one.labels.length)) for (const [cohort, at] of retention.cohorts.entries()) {
      if (!line.sizes[cohort]) continue;
      compared += 1;
      const found = async (point) => (await behind(query, { at, labels: line.labels, ...point }, { project: shop })).users.length;
      assert.deepEqual([await found({}), await found({ step: 1 })], [line.sizes[cohort], line.returned[cohort][1]], `${from} ${line.labels} ${at}`);
    }
    assert.ok(compared > (from === 'recurring' ? 6 : 1), 'cas sans intérêt');
    // De demain, on ne sait ni qui revient, ni qui ne revient pas.
    const last = retention.cohorts.at(-1);
    assert.equal(retention.lines[0].returned.at(-1)[2], null);
    assert.deepEqual(await behind(query, { at: last, step: 2, missed: true }, { project: shop }), { users: [], anonymous: 0 });
  }
});

test('la liste se lit par pages, de la plus récemment vue à la plus ancienne, avec ses visites', async () => {
  const query = { kind: 'trends', interval: 'day', period: { from: ago(20), to: ago(0) }, series: [{}] };
  const seen = [];
  let cursor = ''; let pages = 0;
  do {
    const { status, body } = await call('POST', url(site, `/people?limit=7${cursor && `&cursor=${encodeURIComponent(cursor)}`}`), { cookie, body: { query } });
    assert.equal(status, 200, JSON.stringify(body));
    assert.equal(body.total, 32);
    seen.push(...body.people); cursor = body.next_cursor; pages += 1;
  } while (cursor && pages < 20);
  assert.deepEqual([pages, new Set(seen.map((one) => one.id)).size], [5, 32]);
  assert.deepEqual(seen.map((one) => one.last_seen), seen.map((one) => one.last_seen).sort().reverse());
  for (const one of seen) assert.equal(one.sessions, visits.filter((v) => v.who === one.user).length, one.user);
  // Les filtres de l'adresse comptent aussi.
  assert.deepEqual((await behind(query, {}, { params: '&browser=Firefox' })).users, count((v) => v.browser === 'Firefox').users);
});

test('un nombre qui n\'existe pas est refusé, avec une phrase', async () => {
  const trend = { kind: 'trends', interval: 'day', period, series: [{}] };
  const cohort = { kind: 'retention', interval: 'day', steps: 5, period, series: [{}] };
  const cases = [
    [trend, { id: 'Z' }, 'la lettre d\'une série'],
    [trend, { at: '1999-01-01' }, 'le début d\'un pas'],
    [trend, { labels: ['Chrome'] }, 'une valeur par critère'],
    [{ kind: 'stickiness', interval: 'day', period, series: [{}] }, {}, 'un nombre de pas'],
    [{ kind: 'lifecycle', interval: 'day', period, series: [{}] }, { id: 'A' }, 'new, returning, back ou gone'],
    [{ kind: 'funnel', period, series: [{ page: '/' }, { page: '/aide' }] }, { id: 'C' }, 'la lettre d\'une étape'],
    [cohort, {}, 'le début d\'une cohorte'],
    [cohort, { at: ago(5), step: 9 }, 'un pas que montre la rétention'],
    [cohort, { at: ago(5), missed: true }, 'le pas auquel ils ne reviennent pas'],
    [cohort, { at: ago(5), id: 'A' }, '« id » n\'a pas de sens'],
    [trend, { missed: true }, '« missed » n\'a pas de sens'],
    [trend, { stage: { page: '/' } }, '« stage » n\'a pas de sens'],
    [{ ...trend, breakdown: { by: [{ on: 'session', key: 'browser' }] } }, { labels: ['\u0000'] }, 'un caractère interdit'],
    [{ kind: 'paths', period }, { at: ago(5) }, '« at » n\'a pas de sens'],
  ];
  for (const [query, point, said] of cases) {
    const { status, body } = await ask(query, point);
    assert.equal(status, 400, `${JSON.stringify(point)} ${JSON.stringify(body)}`);
    assert.ok(body.error.message.includes(said), `${said} : ${body.error.message}`);
  }
  assert.ok([400, 422].includes((await ask(trend, { bidule: 1 })).status));
  assert.equal((await ask({ kind: 'paths', period }, { step: 0, stage: { page: '/', event: 'x' } })).status, 422);
  assert.equal((await ask(trend, {}, { params: '&cursor=nimporte' })).status, 400);
});

test('voir les personnes demande ce droit, et le mode sans bandeau le ferme', async () => {
  const query = { kind: 'trends', series: [{}] };
  const { token } = await newToken(cookie, site.id, 'read');
  assert.equal((await ask(query, {}, { auth: { token } })).status, 403);
  assert.equal((await ask(query, {}, { auth: { token: (await newToken(cookie, site.id, 'read_personal')).token } })).status, 200);
  assert.equal((await ask(query, {}, { auth: {} })).status, 401);
  assert.equal((await ask(query, {}, { project: await newProject(cookie, { exempt: true }) })).status, 403);
});

test('une personne effacée quitte la liste aussitôt', { skip: !PSQL && 'SYNALYSE_TEST_PSQL non fourni' }, async () => {
  const shop = await newProject(cookie);
  const at = (user, days) => ({ visitor: user, user, ts: NOW - days * DAY, u: 'https://demo.test/', ua: BROWSER });
  await importEvents({ cookie }, shop.id, [at('ana', 3), at('bob', 3), at('bob', 2)]);
  const query = { kind: 'trends', interval: 'day', period: { from: ago(6), to: ago(1) }, series: [{}] };
  assert.deepEqual((await behind(query, {}, { project: shop })).users, ['ana', 'bob']);
  await sql(`UPDATE persons SET deleted_at = now() FROM person_distinct_ids m WHERE m.project_id = ${shop.id} AND m.distinct_id IN ('bob', 'u:bob') AND persons.id = m.person_id AND persons.project_id = m.project_id`);
  assert.deepEqual(await behind(query, {}, { project: shop }), { users: ['ana'], anonymous: 1 }, 'sa visite compte encore, sans son nom');
});
