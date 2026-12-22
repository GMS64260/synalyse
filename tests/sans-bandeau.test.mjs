// Mode sans bandeau (src/exempt.rs, docs/sans-bandeau.md) : ce qu'un site mesuré sans demander le
// consentement garde d'une visite, ce qu'il en montre, et ce qu'il refuse.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { generateVisits, siteDay } from '../dev/fixtures.mjs';
import { API, BASE, BROWSER, call, dayIn, eventually, importEvents, login, newProject, newToken, probe, track } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI;
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
const RANGE = 'from=2026-11-01&to=2026-11-30';
const DIMS = ['page', 'event', 'entry', 'exit', 'referrer', 'device', 'browser', 'os', 'lang'];

const rounded = (n) => Math.floor((n + 5) / 10) * 10;
const url = (project, path = '') => `${API}/projects/${project.id}${path}`;

function run(command, args, input = '') {
  const child = spawn(command, args, { stdio: ['pipe', 'pipe', 'pipe'] });
  let stdout = ''; let stderr = '';
  child.stdout.on('data', (d) => { stdout += d; });
  child.stderr.on('data', (d) => { stderr += d; });
  child.stdin.on('error', () => {}); // un programme peut finir sans lire son entrée
  child.stdin.end(input);
  return new Promise((resolve) => child.on('close', (code) => resolve({ code, stdout, stderr })));
}

/** Lignes d'une requête, en JSON. */
async function rows(text) {
  const query = `SELECT coalesce(json_agg(t), '[]') FROM (${text}) t`;
  const r = await run(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-qAt', '-f', '-'], query);
  assert.equal(r.code, 0, `${text}\n${r.stderr}`);
  return JSON.parse(r.stdout);
}

async function load(auth, project, events) {
  for (let i = 0; i < events.length; i += 2000) {
    const part = events.slice(i, i + 2000);
    const res = await importEvents(auth, project.id, part);
    assert.equal(res.body.accepted, part.length, JSON.stringify(res.body));
  }
}

const setMode = async (cookie, project, value) => {
  const res = await call('PATCH', url(project), { cookie, body: { exempt_mode: value } });
  assert.equal(res.status, 200, JSON.stringify(res.body));
  assert.equal(res.body.exempt_mode, value);
};

let cookie; let site;
before(async () => {
  cookie = await login();
  site = await newProject(cookie, { exempt: true });
  await load({ cookie }, site, generateVisits().flatMap((v) => v.actions.map((a) => ({
    ts: a.ts * 1000, visitor: `v${v.id}`, ua: v.ua, u: a.url, r: v.referrer || undefined, lang: v.id % 3 ? 'fr-FR' : 'en-GB',
    ...(a.type === 'page' ? { ti: a.title } : { t: 'event', n: `${a.c} › ${a.a}` }),
  }))));
  // Après le jeu d'essai, une visite par jour, qui passe par une page que personne d'autre n'ouvre.
  await load({ cookie }, site, [24, 25, 26].flatMap((day) => ['/', '/page-rare'].map((path, minute) => ({
    ts: Date.UTC(2026, 10, day, 10, minute), visitor: `rare-${day}`, ua: BROWSER, u: `https://demo.test${path}`,
  }))));
});

test('un site mesure sans bandeau par défaut, et ses visites se gardent vingt-cinq mois au plus', async () => {
  const org = site.org_id;
  const plain = await call('POST', `${API}/orgs/${org}/projects`, { cookie, body: { name: 'Sans rien dire' } });
  assert.equal(plain.body.exempt_mode, true);
  assert.equal((await call('GET', url(plain.body), { cookie })).body.exempt_mode, true);
  assert.equal((await call('GET', `${API}/me`, { cookie })).body.projects.find((p) => p.id === plain.body.id).exempt_mode, true);

  const keep = (body) => call('PATCH', url(plain.body), { cookie, body });
  assert.equal((await keep({ audience_retention_days: 761 })).status, 400);
  assert.equal((await keep({ audience_retention_days: 760 })).status, 200);
  assert.equal((await keep({ audience_retention_days: 800, exempt_mode: false })).status, 200);
  assert.equal((await keep({ exempt_mode: true })).status, 400, 'la durée d\'abord');
  assert.equal((await keep({ audience_retention_days: 395, exempt_mode: true })).status, 200);

  const { entries } = (await call('GET', `${API}/orgs/${org}/audit?limit=20&project=${plain.body.id}`, { cookie })).body;
  const modes = entries.filter((e) => e.after?.exempt_mode !== undefined).map((e) => [e.action, e.before?.exempt_mode, e.after.exempt_mode]);
  assert.deepEqual(modes, [['project.update', false, true], ['project.update', true, false], ['project.create', undefined, true]]);
});

test('les listes sont arrondies à la dizaine, les totaux exacts', async () => {
  const stats = async (path) => {
    const res = await call('GET', url(site, `/stats/${path}`), { cookie });
    assert.equal(res.status, 200, `${path} ${JSON.stringify(res.body)}`);
    return res.body;
  };
  const read = async () => ({
    summary: await stats(`summary?${RANGE}`),
    lists: Object.fromEntries(await Promise.all(DIMS.map(async (dim) => [dim, await stats(`breakdown?dim=${dim}&limit=500&${RANGE}`)]))),
  });
  const shown = await read();
  const short = Object.fromEntries(await Promise.all(DIMS.map(async (dim) => [dim, await stats(`breakdown?dim=${dim}&limit=3&${RANGE}`)])));
  await setMode(cookie, site, false);
  const exact = await read();
  await setMode(cookie, site, true);

  // Visites, visiteurs et pages vues sont exacts. Les autres actions s'y ajoutent telles que leur liste les montre :
  // le total ne dit rien de plus qu'elle, sur la période comme chaque jour.
  const listed = (list) => list.rows.reduce((sum, row) => sum + row.count, 0);
  const daily = Object.fromEntries(await Promise.all(exact.summary.by_day.map(async ({ day }) => [day, listed(await stats(`breakdown?dim=event&limit=500&from=${day}&to=${day}`))])));
  const whole = (one) => ({ ...one, events: one.pageviews + (one.day ? daily[one.day] : listed(shown.lists.event)) });
  assert.deepEqual(shown.summary, { ...whole(exact.summary), by_day: exact.summary.by_day.map(whole) });
  assert.ok(shown.summary.events > shown.summary.pageviews, 'le jeu d\'essai a des actions fréquentes');
  const quiet = exact.summary.by_day.filter((d) => d.visitors >= 5 && d.events > d.pageviews && daily[d.day] === 0).map((d) => d.day);
  assert.ok(quiet.length > 0, 'le jeu d\'essai a un jour fréquenté dont les actions sont rares');
  for (const { day, events, pageviews } of shown.summary.by_day.filter((d) => quiet.includes(d.day))) assert.equal(events, pageviews, day);
  for (const dim of DIMS) {
    const [list, reference] = [shown.lists[dim], exact.lists[dim]];
    const volume = dim === 'page' ? 'pageviews' : dim === 'event' ? 'count' : 'sessions';
    assert.deepEqual([list.rounded, reference.rounded, reference.others], [true, false, null], dim);
    const visible = reference.rows.filter((r) => r.visitors >= 5);
    const hidden = reference.rows.filter((r) => r.visitors < 5);
    if (dim === 'page') assert.ok(hidden.some((r) => r.label === '/page-rare'), 'le jeu d\'essai a une page rare');
    const expected = visible.map((r) => ({
      ...r, visitors: rounded(r.visitors), sessions: rounded(r.sessions),
      ...(r.pageviews === undefined ? {} : { pageviews: rounded(r.pageviews) }), ...(r.count === undefined ? {} : { count: rounded(r.count) }),
      ...(r.bounce_rate === undefined ? {} : { bounce_rate: rounded(Math.round(r.bounce_rate * r.sessions)) / rounded(r.sessions) }),
    // L'ordre des nombres montrés, puis celui des libellés : l'ordre exact dirait laquelle de deux lignes égales
    // est la plus grande.
    })).sort((a, b) => b.visitors - a.visitors || b.sessions - a.sessions || (volume === 'sessions' ? 0 : b[volume] - a[volume]) || (a.label < b.label ? -1 : 1));
    assert.deepEqual(list.rows, expected, dim);
    assert.deepEqual(list.others, { labels: rounded(hidden.length), [volume]: rounded(hidden.reduce((n, r) => n + r[volume], 0)) }, dim);
    // Une limite garde les premières de ces lignes, et ne change rien aux lignes tues.
    assert.deepEqual(short[dim], { ...list, rows: expected.slice(0, 3) }, `${dim} : limite`);
  }
});

test('ce que le mode ferme répond 403 avec la raison, à tout appelant', async () => {
  const { token } = await newToken(cookie, site.id, 'read_personal');
  const admin = (await newToken(cookie, site.id, 'admin')).token;
  const day = 'from=2026-11-12&to=2026-11-12';
  const closed = [
    `/stats/summary?channel=1&${RANGE}`, `/stats/breakdown?dim=page&browser=Firefox&${RANGE}`, `/stats/breakdown?dim=device&page=%2F&${RANGE}`,
    `/stats/breakdown?dim=channel&${RANGE}`, `/stats/breakdown?dim=utm_source&${RANGE}`, `/stats/breakdown?dim=utm_medium&${RANGE}`,
    `/stats/breakdown?dim=utm_campaign&${RANGE}`, `/stats/summary?interval=hour&${day}`, `/goals/report?device=1&${RANGE}`, `/paths?os=Windows&${RANGE}`,
    `/retention?${RANGE}`, '/visitors', '/visitors/424242', '/visitors/424242/events', '/recordings', `/recordings/${'a'.repeat(32)}`,
  ];
  for (const path of closed) {
    for (const auth of [{ cookie }, { token }, { token: admin }]) {
      const res = await call('GET', url(site, path), auth);
      assert.equal(res.status, 403, path);
      assert.match(res.body.error.message, /^Site mesuré sans bandeau de consentement : .+\.$/, path);
    }
  }
  const steps = [{ kind: 'page', match: 'equals', pattern: '/' }, { kind: 'page', match: 'equals', pattern: '/panier' }];
  assert.equal((await call('POST', url(site, `/funnels/preview?lang=fr&${RANGE}`), { cookie, body: { steps } })).status, 403);
  // Un droit qui manque se dit d'abord, et un site inconnu le reste.
  const read = (await newToken(cookie, site.id, 'read')).token;
  assert.doesNotMatch((await call('GET', url(site, '/visitors'), { token: read })).body.error.message, /sans bandeau/);
  assert.equal((await call('GET', url(site, '/visitors'), { cookie: await login('autre@synalyse.test') })).status, 404);
});

test('une étape d\'entonnoir est une page ou un événement précis, jamais un motif', async () => {
  const project = await newProject(cookie, { timezone: 'UTC' });
  const steps = (match) => [{ kind: 'page', match, pattern: '/' }, { kind: 'page', match: 'equals', pattern: '/merci' }];
  const { body: { id } } = await call('POST', url(project, '/funnels'), { cookie, body: { name: 'Avant', steps: steps('starts_with') } });
  const report = () => call('GET', url(project, `/funnels/${id}/report?${RANGE}`), { cookie });
  const uses = (match) => Promise.all([
    call('POST', url(project, `/funnels/preview?${RANGE}`), { cookie, body: { steps: steps(match) } }),
    call('POST', url(project, '/funnels'), { cookie, body: { name: match, steps: steps(match) } }),
    call('PUT', url(project, `/funnels/${id}`), { cookie, body: { name: match, steps: steps(match) } }),
  ]);
  const statuses = async (match) => (await uses(match)).map((r) => r.status);
  for (const match of ['starts_with', 'contains', 'ends_with', 'regex']) {
    assert.deepEqual([await statuses(match), (await report()).status], [[200, 200, 200], 200], match);
  }
  await setMode(cookie, project, true);
  for (const match of ['starts_with', 'contains', 'ends_with', 'regex']) {
    for (const res of [...await uses(match), await report()]) {
      assert.equal(res.status, 403, match);
      assert.match(res.body.error.message, /^Site mesuré sans bandeau de consentement : une étape d'entonnoir /);
    }
  }
  assert.deepEqual([await statuses('equals'), (await report()).status], [[200, 200, 200], 200]);
});

test('les visites répétées d\'une seule personne ne montrent rien d\'elle', async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  const at = (day, hour, minute, visitor, what) => ({ ts: Date.UTC(2026, 10, day, hour, minute), visitor, ua: BROWSER, u: `https://demo.test${what}` });
  const alone = (day) => [8, 9, 10, 11, 12, 13].flatMap((hour) => [at(day, hour, 0, 'seule', '/'), at(day, hour, 1, 'seule', '/seule')]);
  // Le 3, une personne vient six fois, et cinq autres une fois ; une sixième ne fait qu'une action. Le 4, la première seule.
  await load({ cookie }, project, [
    ...alone(3), ...alone(4), ...[1, 2, 3, 4, 5].flatMap((i) => [at(3, 15, i, `v${i}`, '/'), at(3, 15, i + 10, `v${i}`, '/commun')]),
    { ...at(3, 17, 0, 'appel', '/'), t: 'event', n: 'Appel' },
  ]);
  for (const value of ['/seule', '/commun']) {
    assert.equal((await call('POST', url(project, '/goals'), { cookie, body: { name: value, kind: 'page', value } })).status, 200);
  }
  const read = async (path) => {
    const res = await call('GET', url(project, `${path}from=2026-11-03&to=2026-11-03`), { cookie });
    assert.equal(res.status, 200, path);
    return res.body;
  };
  const funnel = async (page) => {
    const steps = ['/', page].map((pattern) => ({ kind: 'page', match: 'equals', pattern }));
    return (await call('POST', url(project, '/funnels/preview?from=2026-11-03&to=2026-11-03'), { cookie, body: { steps } })).body;
  };
  const [reached, lost] = [await funnel('/seule'), await funnel('/absente')];
  const [pages, goals, paths, summary] = await Promise.all(['/stats/breakdown?dim=page&', '/goals/report?', '/paths?depth=3&', '/stats/summary?'].map(read));
  assert.deepEqual([pages.rows.map((r) => [r.label, r.visitors, r.pageviews]), pages.others], [[['/', 10, 10], ['/commun', 10, 10]], { labels: 0, pageviews: 10 }]);
  assert.deepEqual(goals.goals.map((g) => [g.name, g.hits, g.converted_sessions]), [['/commun', 10, 10], ['/seule', 0, 0]]);
  assert.deepEqual(reached.steps.map((s) => [s.sessions, s.next_after_drop]), [[10, []], [0, []]]);
  const unnamed = (read) => read.steps.map(({ name, ...step }) => step);
  assert.deepEqual(unnamed(reached), unnamed(lost), 'une page tue ne se distingue pas d\'une page que personne n\'a vue');
  assert.deepEqual(paths.levels.map((level) => level.map((n) => [n.label, n.sessions])), [[['/', 10]], [['/commun', 10]]]);
  assert.deepEqual(paths.links.map((l) => [l.from, l.to, l.sessions]), [['/', '/commun', 10], ['/commun', '__sortie__', 10]]);
  assert.deepEqual([summary.sessions, reached.sessions_in_period, paths.sessions_in_period], [12, 12, 12], 'la visite sans page vue comprise');

  const own = (await call('GET', url(project, '/stats/summary?from=2026-11-04&to=2026-11-04'), { cookie })).body;
  assert.deepEqual([own.visitors, own.sessions, own.bounce_rate, own.avg_session_seconds], [1, 6, null, null]);
});

test('un objectif suit la règle des listes : à la dizaine, et rien sous cinq visiteurs', async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  // Le 3 novembre, 16 visites, dont 6 vont deux fois sur /merci et 4 sur /rare ; le 5, une seule, sur /merci.
  const visit = (day, i, path, minute = 0) => ({ ts: Date.UTC(2026, 10, day, 8, minute, i), visitor: `v${i}`, ua: BROWSER, u: `https://demo.test${path}` });
  await load({ cookie }, project, [
    ...Array.from({ length: 16 }, (_, i) => visit(3, i, '/')),
    ...Array.from({ length: 6 }, (_, i) => [visit(3, i, '/merci', 1), visit(3, i, '/merci', 2)]).flat(),
    ...Array.from({ length: 4 }, (_, i) => [1, 2, 3].map((minute) => visit(3, 10 + i, '/rare', minute))).flat(),
    visit(5, 0, '/merci'),
  ]);
  for (const [name, value] of [['Demande', '/merci'], ['Rare', '/rare'], ['Toutes', '/']]) {
    assert.equal((await call('POST', url(project, '/goals'), { cookie, body: { name, kind: 'page', value } })).status, 200);
  }
  const report = async (range) => (await call('GET', url(project, `/goals/report?${range}`), { cookie })).body;
  const numbers = ({ goals }) => goals.map((g) => [g.name, g.hits, g.converted_sessions, g.sessions, g.rate]);
  const day = await report('from=2026-11-03&to=2026-11-03');
  assert.equal(day.rounded, true);
  assert.deepEqual(numbers(day), [
    ['Demande', 10, 10, 16, 10 / 16], // 12 déclenchements, 6 visites
    ['Rare', 0, 0, 16, 0], // 12 déclenchements, mais quatre visiteurs
    ['Toutes', 20, 20, 16, 1], // 20 visites montrées sur 16 : jamais plus que tout
  ]);
  // La visite du 5 se compte, mais ajouter ce jour ne dit pas ce qu'elle a fait.
  assert.deepEqual(numbers(await report('from=2026-11-03&to=2026-11-05')).map(([name, , converted, sessions]) => [name, converted, sessions]),
    [['Demande', 10, 17], ['Rare', 0, 17], ['Toutes', 20, 17]]);
  assert.deepEqual(numbers(await report('from=2026-11-05&to=2026-11-05')), ['Demande', 'Rare', 'Toutes'].map((name) => [name, 0, 0, 1, 0]));
  const alone = (await call('GET', url(project, '/stats/summary?from=2026-11-05&to=2026-11-05'), { cookie })).body;
  assert.deepEqual([alone.sessions, alone.pageviews, alone.bounce_rate, alone.avg_session_seconds], [1, 1, null, null]);
});

test('un objectif vise une page précise, jamais un début de chemin', async () => {
  const project = await newProject(cookie, { timezone: 'UTC' });
  await load({ cookie }, project, [1, 2, 3, 4, 5, 6].map((i) => ({ ts: Date.UTC(2026, 10, 3, 8, i), visitor: `v${i}`, ua: BROWSER, u: 'https://demo.test/clients/a' })));
  const save = (method, path, kind) => call(method, url(project, path), { cookie, body: { name: kind, kind, value: '/clients/a' } });
  const { body: { id } } = await save('POST', '/goals', 'page_prefix');
  const hits = async () => (await call('GET', url(project, `/goals/report?${RANGE}`), { cookie })).body.goals.map((g) => [g.kind, g.hits]);
  assert.deepEqual(await hits(), [['page_prefix', 6]]);
  await setMode(cookie, project, true);
  for (const res of [await save('POST', '/goals', 'page_prefix'), await save('PUT', `/goals/${id}`, 'page_prefix')]) {
    assert.equal(res.status, 403);
    assert.match(res.body.error.message, /^Site mesuré sans bandeau de consentement : un objectif /);
  }
  assert.deepEqual(await hits(), [['page_prefix', 0]], 'créé avant ce mode, il n\'y compte rien');
  assert.equal((await save('PUT', `/goals/${id}`, 'page')).status, 200);
  assert.deepEqual(await hits(), [['page', 10]]);
});

test('après la conservation, un jour de moins de cinq visiteurs ne laisse que ses totaux', { skip: PSQL && CLI ? false : 'SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI requis' }, async () => {
  const project = await newProject(cookie, { timezone: 'UTC' });
  const ago = (days) => dayIn('UTC', new Date(Date.now() - days * 86_400_000));
  const [quiet, busy] = [ago(5), ago(4)];
  const visit = (day, hour, visitor) => ({ ts: Date.parse(`${day}T${10 + hour}:00:00Z`), visitor: `v${visitor}`, ua: BROWSER, u: 'https://demo.test/a?utm_campaign=noel', r: 'https://exemple.test/' });
  // Reçues avant l'activation du mode, avec leur campagne : six visites d'une seule personne, puis de six.
  const act = (day, hour, visitor, name) => ({ ...visit(day, hour, visitor), ts: visit(day, hour, visitor).ts + 60_000, t: 'event', n: name });
  await load({ cookie }, project, [
    ...[0, 1, 2, 3, 4, 5].flatMap((i) => [visit(quiet, i, 0), visit(busy, i, i), act(busy, i, i, 'Envoi')]), act(quiet, 0, 0, 'Envoi'), act(busy, 0, 0, 'Rare'),
  ]);
  await setMode(cookie, project, true);
  assert.equal((await call('PATCH', url(project), { cookie, body: { audience_retention_days: 2 } })).status, 200);
  const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX ? [process.env.SYNALYSE_TEST_CLI_PREFIX] : [];
  const days = () => rows(`SELECT day, sessions, pageviews FROM audience_archive_days WHERE project_id = ${project.id} ORDER BY day`);
  for (let pass = 0; pass < 3 && (await days()).length < 2; pass++) {
    const done = await run(CLI, [...prefix, 'jobs', 'run', '--now', '--project', String(project.id), 'retention']);
    assert.equal(done.code, 0, done.stderr);
  }
  assert.deepEqual(await days(), [quiet, busy].map((day) => ({ day, sessions: 6, pageviews: 6 })));
  const kept = await rows(`SELECT day, dimension, label, visitors FROM audience_archive_breakdowns WHERE project_id = ${project.id} ORDER BY dimension`);
  assert.ok(kept.every((r) => r.day === busy), 'rien du jour creux');
  assert.deepEqual(kept.map((r) => r.dimension), ['browser', 'custom_event', 'custom_event', 'device', 'entry', 'event', 'event', 'exit', 'lang', 'os', 'page', 'referrer'], 'ni canal, ni campagne');
  const pages = (await call('GET', url(project, `/stats/breakdown?dim=page&from=${quiet}&to=${busy}`), { cookie })).body;
  assert.deepEqual([pages.rows.map((r) => [r.label, r.pageviews]), pages.others], [[['/a', 10]], { labels: 0, pageviews: 0 }]);
  // Le total des événements reste celui que montre leur liste, une fois les jours archivés.
  const { body: summary } = await call('GET', url(project, `/stats/summary?from=${quiet}&to=${busy}`), { cookie });
  assert.deepEqual([summary.pageviews, summary.events, summary.by_day.map((d) => d.events)], [12, 22, [6, 16]]);
  const { body: analysis } = await call('POST', url(project, '/insights/preview'), { cookie, body: { kind: 'trends', series: [{}], interval: 'day', period: { from: quiet, to: busy } } });
  assert.deepEqual([analysis.lines[0].total, analysis.lines[0].values], [22, [6, 16]]);
});

test('entonnoirs et parcours : à la dizaine, sans visite nommée ni page rare', async () => {
  const steps = [{ kind: 'page', match: 'equals', pattern: '/' }, { kind: 'page', match: 'equals', pattern: '/produits' }, { kind: 'page', match: 'equals', pattern: '/merci' }];
  const read = async () => ({
    funnel: (await call('POST', url(site, `/funnels/preview?${RANGE}`), { cookie, body: { steps } })).body,
    paths: (await call('GET', url(site, `/paths?depth=4&max_nodes=15&${RANGE}`), { cookie })).body,
  });
  const shown = await read();
  await setMode(cookie, site, false);
  const exact = await read();
  await setMode(cookie, site, true);

  const { funnel } = shown;
  assert.deepEqual([funnel.rounded, exact.funnel.rounded], [true, false]);
  assert.equal(funnel.sessions_in_period, exact.funnel.sessions_in_period);
  const passed = exact.funnel.steps.map((s) => rounded(s.sessions));
  assert.deepEqual(funnel.steps.map((s) => [s.sessions, s.dropped]), passed.map((n, i) => [n, i + 1 < passed.length ? n - passed[i + 1] : 0]), 'abandons : l\'écart entre les nombres montrés');
  assert.ok(exact.funnel.steps[0].dropped_sessions.length > 0);
  assert.ok(funnel.steps.every((s) => s.dropped_sessions.length === 0 && s.next_after_drop.length === 0));
  assert.equal(funnel.steps[1].median_seconds_from_previous, exact.funnel.steps[1].median_seconds_from_previous);
  assert.deepEqual([funnel.conversion_rate, ...funnel.steps.map((s) => s.rate_from_previous)],
    [funnel.converted / funnel.entered, 1, ...funnel.steps.slice(1).map((s, i) => s.sessions / funnel.steps[i].sessions)], 'des nombres montrés');

  const { paths } = shown;
  assert.deepEqual([paths.rounded, paths.sessions_in_period], [true, exact.paths.sessions_in_period]);
  const names = (read) => read.levels.flat().map((n) => n.label);
  assert.deepEqual([exact.paths, paths].map((read) => names(read).includes('/page-rare')), [true, false]);
  paths.levels.forEach((level, i) => {
    for (const node of level) {
      assert.ok(node.sessions >= 10 && node.sessions % 10 === 0, JSON.stringify(node));
      const reference = exact.paths.levels[i].find((n) => n.label === node.label);
      if (node.label !== '__autres__') assert.equal(node.sessions, rounded(reference.sessions));
    }
  });
  assert.ok(paths.links.length > 0 && paths.links.every((l) => l.sessions >= 10 && l.sessions % 10 === 0));
  const fewer = (await call('GET', url(site, `/paths?depth=4&max_nodes=2&${RANGE}`), { cookie })).body;
  assert.deepEqual([fewer.levels, fewer.links], [paths.levels, paths.links], 'le nombre de pages nommées ne se choisit pas');
});

test('une visite reçue ne garde ni identité, ni campagne, ni propriété libre', { skip: PSQL ? false : 'SYNALYSE_TEST_PSQL requis' }, async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  const page = 'https://demo.test/devis?utm_source=lettre&utm_medium=email&utm_campaign=noel&gclid=abc&email=a%40b.test';
  const sent = await track(project.public_key, [
    { t: 'pageview', u: page, r: 'https://www.google.com/search?q=devis', ti: 'Devis' },
    { t: 'event', n: 'Envoi', u: page, ti: 'Devis', p: { label: 'Formulaire', value: 2, email: 'a@b.test', $set: { nom: 'x' }, detail: { a: 1 } } },
    { t: 'event', n: 'outlink', u: page, p: { target_host: 'autre.test' } },
  ], { distinct: 'u:client-42', extra: { l: 'fr-CA', sw: 1440, tr: { offre: 'pro' } } });
  assert.equal(sent.status, 204);
  const today = dayIn('UTC');
  const summary = () => call('GET', url(project, `/stats/summary?from=${today}&to=${today}`), { cookie }).then((r) => r.body);
  const received = await eventually(summary, (s) => s.pageviews === 1);
  assert.deepEqual([received.sessions, received.pageviews, received.events], [1, 1, 1], 'ses deux actions sont tues');

  const [session] = await rows(`SELECT * FROM sessions WHERE project_id = ${project.id}`);
  assert.deepEqual(
    [session.identified, session.utm_source, session.utm_medium, session.utm_campaign, session.referrer_host, session.lang, session.screen_w, session.country],
    [false, null, null, null, 'google.com', 'fr', null, null],
  );
  const events = await rows(`SELECT name, path, props, distinct_id FROM events WHERE project_id = ${project.id} ORDER BY name`);
  assert.deepEqual(events, [
    { name: '$outlink', path: '/devis', props: null, distinct_id: null },
    { name: '$pageview', path: '/devis', props: null, distinct_id: null },
    { name: 'Envoi', path: '/devis', props: null, distinct_id: null },
  ]);
  assert.deepEqual(await rows(`SELECT id FROM persons WHERE project_id = ${project.id}`), []);

  // Le temps réel et l'aperçu ne disent pas qu'une seule personne est là, ni à quelle minute.
  assert.deepEqual((await call('GET', url(project, '/stats/realtime'), { cookie })).body, { last_5_minutes: 0, last_30_minutes: 0, rounded: true });
  const overview = (await call('GET', `${API}/orgs/${project.org_id}/overview?from=${today}&to=${today}&limit=100`, { cookie })).body;
  const seen = overview.sites.find((s) => s.project_id === project.id);
  assert.deepEqual([seen.exempt_mode, seen.last_5_minutes, seen.current.sessions, seen.current.bounce_rate], [true, 0, 1, null]);
  assert.match(seen.last_visit_at, /T\d\d:00:00Z$/);
});

test('l\'aperçu ne dit pas à quelle heure sont venues les visites de la veille', async () => {
  // Un fuseau où il est à peu près midi : hier à la même heure, une heure avant et une heure après sont le même jour.
  const offset = 12 - new Date().getUTCHours();
  const timezone = offset === 0 ? 'Etc/GMT' : `Etc/GMT${offset > 0 ? '-' : '+'}${Math.abs(offset)}`;
  const yesterday = Date.now() - 86_400_000;
  const today = dayIn(timezone);
  for (const [exempt, seen] of [[true, 2], [false, 1]]) {
    const project = await newProject(cookie, { timezone, exempt });
    await load({ cookie }, project, [-1, 1].map((hours) => ({ ts: yesterday + hours * 3_600_000, visitor: `v${hours}`, ua: BROWSER, u: 'https://demo.test/' })));
    const { sites } = (await call('GET', `${API}/orgs/${project.org_id}/overview?from=${today}&to=${today}&limit=100`, { cookie })).body;
    const found = sites.find((s) => s.project_id === project.id);
    assert.deepEqual([found.partial, found.previous.sessions], [true, seen], exempt ? 'la veille entière' : 'jusqu\'à la même heure');
  }
});

test('quitter le mode ne rattache pas à une personne la visite commencée avant', async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  const send = (path) => track(project.public_key, [{ u: `https://demo.test${path}` }], { distinct: 'u:client-42' });
  const today = dayIn('UTC');
  const pages = async () => (await call('GET', url(project, `/stats/summary?from=${today}&to=${today}`), { cookie })).body.pageviews;
  assert.equal((await send('/avant')).status, 204);
  await eventually(pages, (n) => n === 1);
  await setMode(cookie, project, false);
  assert.equal((await send('/apres')).status, 204);
  await eventually(pages, (n) => n === 2);
  const { visitors: [person, ...rest] } = (await call('GET', url(project, '/visitors'), { cookie })).body;
  assert.deepEqual([person.user, rest], ['client-42', []]);
  const { events } = (await call('GET', url(project, `/visitors/${person.id}/events`), { cookie })).body;
  assert.deepEqual(events.map((e) => e.path), ['/apres']);
});

test('un visiteur n\'est pas reconnu d\'un domaine à l\'autre d\'un même site', { skip: PSQL ? false : 'SYNALYSE_TEST_PSQL requis' }, async () => {
  const hosts = ['demo.test', 'app.demo.test', 'autre.test'];
  const events = hosts.map((host) => ({ u: `https://${host}/` }));
  const arrivals = {
    'un envoi par page': async (project) => { for (const event of events) assert.equal((await track(project.public_key, [event])).status, 204); },
    'un seul envoi': async (project) => assert.equal((await track(project.public_key, events)).status, 204),
    'un import': (project) => load({ cookie }, project, events.map((event, i) => ({ ...event, ts: Date.UTC(2026, 10, 3, 9, i), visitor: 'v', ua: BROWSER }))),
  };
  for (const [name, send] of Object.entries(arrivals)) {
    const actors = async (exempt) => {
      const project = await newProject(cookie, { timezone: 'UTC', exempt, domains: ['demo.test', 'autre.test'] });
      await send(project);
      const read = () => rows(`SELECT host, actor_id::text AS actor FROM events WHERE project_id = ${project.id}`);
      const seen = Object.fromEntries((await eventually(read, (list) => list.length === 3)).map((r) => [r.host, r.actor]));
      return hosts.map((host) => seen[host] === seen['demo.test']);
    };
    assert.deepEqual(await actors(true), [true, true, false], `${name} : un sous-domaine reste le même site`);
    assert.deepEqual(await actors(false), [true, true, true], name);
  }
});

test('un import suit le mode en vigueur quand son tour vient, pas celui de son départ', { skip: PSQL ? false : 'SYNALYSE_TEST_PSQL requis' }, async () => {
  const project = await newProject(cookie, { timezone: 'UTC' });
  const text = JSON.stringify({ events: [{ ts: Date.now() - 60_000, visitor: 'v', user: '42', ua: BROWSER, u: 'https://demo.test/?utm_campaign=noel' }] });
  const half = Math.floor(text.length / 2);
  // Le corps arrive en deux morceaux ; le mode change entre les deux.
  const body = new ReadableStream({
    async start(controller) {
      controller.enqueue(new TextEncoder().encode(text.slice(0, half)));
      await new Promise((wait) => setTimeout(wait, 300));
      await setMode(cookie, project, true);
      controller.enqueue(new TextEncoder().encode(text.slice(half)));
      controller.close();
    },
  });
  const sent = await fetch(`${BASE}${url(project, '/import')}`, { method: 'POST', headers: { cookie, 'content-type': 'application/json' }, body, duplex: 'half' });
  assert.deepEqual([sent.status, await sent.json()], [200, { accepted: 1, rejected: 0, duplicates: 0 }]);
  const [session] = await rows(`SELECT identified, utm_campaign FROM sessions WHERE project_id = ${project.id}`);
  assert.deepEqual(session, { identified: false, utm_campaign: null });
});

test('un import ne relie pas un visiteur d\'un jour à l\'autre, mais garde sa visite de minuit', async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  const hit = (ts) => ({ ts: Date.parse(ts), visitor: 'client-42', user: '42', traits: { offre: 'pro' }, ua: BROWSER, u: 'https://demo.test/?utm_campaign=noel' });
  const hits = ['2026-11-03T09:00:00Z', '2026-11-04T09:00:00Z', '2026-11-04T23:50:00Z', '2026-11-05T00:10:00Z', '2026-11-05T09:00:00Z'].map(hit);
  await load({ cookie }, project, hits);
  const summary = async (from, to) => (await call('GET', url(project, `/stats/summary?from=${from}&to=${to}`), { cookie })).body;
  const week = await summary('2026-11-03', '2026-11-05');
  assert.deepEqual([week.visitors, week.sessions, week.pageviews], [3, 4, 5], 'un visiteur par jour, la visite de minuit entière');
  // L'uuid d'un événement ne dépend pas de l'utilisateur : le retrouver par essais n'apprend rien de plus.
  const replay = async (events) => {
    const { body } = await importEvents({ cookie }, project.id, events);
    return [body.accepted, body.duplicates];
  };
  assert.deepEqual(await replay([{ ...hits[0], user: '43' }]), [0, 1]);
  await setMode(cookie, project, false);
  assert.equal((await call('GET', url(project, '/visitors'), { cookie })).body.visitors.length, 0, 'aucune fiche, même une fois le mode quitté');
  // Ni du mode, ni du fuseau : le même fichier sans utilisateur, rejoué après l'un ou l'autre changement, ne
  // compte pas deux fois.
  const nameless = hits.map(({ user, ...hit }) => hit);
  assert.deepEqual(await replay(nameless), [0, 5]);
  assert.equal((await call('PATCH', url(project), { cookie, body: { timezone: 'America/New_York' } })).status, 200);
  assert.deepEqual(await replay(nameless), [0, 5]);
  assert.equal((await call('PATCH', url(project), { cookie, body: { timezone: 'UTC' } })).status, 200);
  const campaigns = await call('GET', url(project, `/stats/breakdown?dim=utm_campaign&from=2026-11-03&to=2026-11-05`), { cookie });
  assert.deepEqual(campaigns.body.rows.map((r) => r.label), ['']);
});

test('l\'historique Matomo suit les mêmes règles', { skip: PSQL && CLI ? false : 'SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI requis' }, async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  const matomo = project.id + 500_000;
  assert.equal((await call('PATCH', url(project), { cookie, body: { matomo_site_id: matomo } })).status, 200);
  const day = dayIn('UTC', new Date(Date.now() - 2 * 86_400_000));
  const [first, last] = [`${day}T10:00:00Z`, `${day}T10:01:00Z`];
  const visit = {
    site: matomo, id: 1, visitor: 'abcdef0123456789', first, last, entry: 'https://demo.test/a?utm_source=lettre', referrer: 'https://www.bing.com/',
    referrer_type: 6, campaign: 'noel', language: 'fr-fr', country: 'fr', expected: 2,
    hits: [{ time: first, url: 'https://demo.test/a?utm_source=lettre', action_name: 'A' }, { time: last, url: 'https://demo.test/a', idgoal: '3', revenue: '90' }],
  };
  const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX ? [process.env.SYNALYSE_TEST_CLI_PREFIX] : [];
  const done = await run(CLI, [...prefix, 'matomo', 'import', String(project.id)], `${JSON.stringify(visit)}\n`);
  assert.equal(done.code, 0, done.stderr);
  assert.match(done.stdout, /^Site mesuré sans bandeau : campagnes, pays, titres/, 'ce qui ne sera pas repris est dit d\'abord');
  const [session] = await rows(`SELECT * FROM sessions WHERE project_id = ${project.id}`);
  assert.deepEqual(
    [session.channel, session.utm_source, session.utm_campaign, session.referrer_host, session.lang, session.country],
    [1, null, null, 'bing.com', 'fr', null],
  );
  assert.deepEqual(await rows(`SELECT name, props FROM events WHERE project_id = ${project.id} ORDER BY name`), [
    { name: '$matomo_goal', props: { goal_id: 3 } }, { name: '$pageview', props: null },
  ]);
  // Une conversion n'est pas une action ; sans bandeau, rien ne la dit.
  const { token } = await newToken(cookie, project.id, 'read');
  const actions = async () => (await (await fetch(`${BASE}/index.php`, { method: 'POST', body: new URLSearchParams({
    module: 'API', format: 'JSON', method: 'VisitsSummary.get', token_auth: token, idSite: matomo, period: 'day', date: day,
  }) })).json()).nb_actions;
  assert.equal(await actions(), 1);
  await setMode(cookie, project, false);
  assert.equal(await actions(), 1);
});

test('le navigateur qui refuse le suivi n\'est compté sur aucun site', async () => {
  const project = await newProject(cookie, { timezone: 'UTC' });
  const matomo = project.id + 600_000;
  assert.equal((await call('PATCH', url(project), { cookie, body: { matomo_site_id: matomo, recording: { enabled: true } } })).status, 200);
  const send = (headers) => fetch(`${BASE}/i`, {
    method: 'POST', headers: { 'user-agent': BROWSER, ...headers }, body: JSON.stringify({ k: project.public_key, e: [{ u: 'https://demo.test/refus' }] }),
  });
  assert.equal((await send({ dnt: '1' })).status, 204);
  assert.equal((await send({ 'sec-gpc': '1' })).status, 204);
  const pixel = `${BASE}/matomo.php?${new URLSearchParams({ idsite: matomo, rec: '1', send_image: '0', url: 'https://demo.test/refus' })}`;
  assert.equal((await probe(pixel, { headers: { 'user-agent': BROWSER, dnt: '1' } })).status, 204);
  const chunk = await probe(`${BASE}/r?k=${project.public_key}&rid=${'b'.repeat(32)}`, {
    method: 'POST', headers: { 'content-type': 'text/plain', 'user-agent': BROWSER, 'sec-gpc': '1' }, body: '{}',
  });
  assert.equal(chunk.status, 410, 'l\'enregistreur s\'arrête');
  assert.equal((await track(project.public_key, [{ u: 'https://demo.test/oui' }])).status, 204);
  const today = dayIn('UTC');
  const pages = () => call('GET', url(project, `/stats/breakdown?dim=page&from=${today}&to=${today}`), { cookie }).then((r) => r.body.rows.map((x) => x.label));
  assert.deepEqual(await eventually(pages, (list) => list.length > 0), ['/oui']);
});

test('aucun enregistrement n\'est demandé ni pris, même activé dans les réglages', async () => {
  const project = await newProject(cookie, { exempt: true });
  assert.equal((await call('PATCH', url(project), { cookie, body: { recording: { enabled: true } } })).body.recording.enabled, true);
  const config = await (await fetch(`${BASE}/r/config?k=${project.public_key}`)).json();
  assert.equal(config.record, false);
  const chunk = await probe(`${BASE}/r?k=${project.public_key}&rid=${'c'.repeat(32)}`, {
    method: 'POST', headers: { 'content-type': 'text/plain', 'user-agent': BROWSER }, body: JSON.stringify({ d: 'visiteur-consentant-1', e: [] }),
  });
  assert.equal(chunk.status, 410);
});

test('les rapports compatibles Matomo suivent les mêmes règles', async () => {
  const matomo = site.id + 700_000;
  assert.equal((await call('PATCH', url(site), { cookie, body: { matomo_site_id: matomo } })).status, 200);
  const { token } = await newToken(cookie, site.id, 'read');
  const report = async (method, fields = {}) => {
    const res = await fetch(`${BASE}/index.php`, { method: 'POST', body: new URLSearchParams({
      module: 'API', format: 'JSON', method, token_auth: token, idSite: matomo, period: 'range', date: '2026-11-01,2026-11-30', ...fields,
    }) });
    assert.equal(res.status, 200, method);
    return res.json();
  };
  assert.deepEqual(await report('Referrers.getReferrerType'), [], 'une liste vide, que les intégrations savent lire');
  const pages = await report('Actions.getPageUrls');
  assert.ok(pages.length > 0 && pages.every((p) => p.nb_hits >= 10 && p.nb_hits % 10 === 0));
  const { sessions } = (await call('GET', url(site, `/stats/summary?${RANGE}`), { cookie })).body;
  assert.equal((await report('VisitsSummary.get')).nb_visits, sessions, 'le total est exact');
  const days = await report('VisitsSummary.get', { period: 'day' });
  const averages = (day) => ['bounce_count', 'sum_visit_length', 'avg_time_on_site'].map((key) => days[day][key]);
  assert.deepEqual([days['2026-11-24'].nb_visits, ...averages('2026-11-24')], [1, null, null, null]);
  const { by_day: byDay } = (await call('GET', url(site, `/stats/summary?${RANGE}`), { cookie })).body;
  for (const { day, events } of byDay) assert.equal(days[day].nb_actions, events, `${day} : le nombre d'actions est celui de l'audience`);
  assert.ok(days['2026-11-02'].nb_visits >= 5 && averages('2026-11-02').every((n) => typeof n === 'number'));
});
