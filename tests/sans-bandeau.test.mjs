// Mode sans bandeau (src/exempt.rs, docs/sans-bandeau.md) : ce qu'un site mesuré sans demander le
// consentement garde d'une visite, ce qu'il en montre, et ce qu'il refuse.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { generateVisits } from '../dev/fixtures.mjs';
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
  const short = await stats(`breakdown?dim=page&limit=3&${RANGE}`);
  await setMode(cookie, site, false);
  const exact = await read();
  await setMode(cookie, site, true);

  assert.deepEqual(shown.summary, exact.summary);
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
    })).sort((a, b) => b.visitors - a.visitors || b.sessions - a.sessions || (b.count ?? b.pageviews) - (a.count ?? a.pageviews) || (a.label < b.label ? -1 : 1));
    const byLabel = (rows) => Object.fromEntries(rows.map((r) => [r.label, r]));
    assert.deepEqual(byLabel(list.rows), byLabel(expected), dim);
    assert.deepEqual(list.rows.map((r) => r.visitors), expected.map((r) => r.visitors), `${dim} : ordre`);
    assert.deepEqual(list.others, { labels: hidden.length, [volume]: rounded(hidden.reduce((n, r) => n + r[volume], 0)) }, dim);
  }
  // Au-delà de la limite, les lignes rejoignent les autres.
  const pages = exact.lists.page.rows;
  const kept = short.rows.map((r) => r.label);
  assert.equal(kept.length, 3);
  const left = pages.filter((r) => !kept.includes(r.label));
  assert.deepEqual(short.others, { labels: left.length, pageviews: rounded(left.reduce((n, r) => n + r.pageviews, 0)) });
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

test('un objectif garde ses nombres exacts, sauf sous cinq visites', async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  const at = (day, hour) => Date.parse(`2026-11-${day}T${hour}:00:00Z`);
  const visit = (day, hour, path) => ({ ts: at(day, hour), visitor: `v${hour}`, ua: BROWSER, u: `https://demo.test${path}` });
  await load({ cookie }, project, [
    ...['08', '09', '10', '11'].map((h) => visit('03', h, '/')), visit('03', '12', '/merci'), visit('05', '09', '/merci'),
  ]);
  assert.equal((await call('POST', url(project, '/goals'), { cookie, body: { name: 'Demande', kind: 'page', value: '/merci' } })).status, 200);
  const goal = async (range) => {
    const { goals: [g] } = (await call('GET', url(project, `/goals/report?${range}`), { cookie })).body;
    return [g.hits, g.converted_sessions, g.sessions, g.rate];
  };
  assert.deepEqual(await goal('from=2026-11-03&to=2026-11-05'), [2, 2, 6, 2 / 6]);
  assert.deepEqual(await goal('from=2026-11-03&to=2026-11-03'), [1, 1, 5, 0.2]);
  assert.deepEqual(await goal('from=2026-11-05&to=2026-11-05'), [null, null, 1, null], 'une seule visite ce jour-là');
  const alone = (await call('GET', url(project, '/stats/summary?from=2026-11-05&to=2026-11-05'), { cookie })).body;
  assert.deepEqual([alone.sessions, alone.pageviews, alone.bounce_rate, alone.avg_session_seconds], [1, 1, null, null]);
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
  assert.deepEqual(funnel.steps.map((s) => [s.sessions, s.dropped]), exact.funnel.steps.map((s) => [rounded(s.sessions), rounded(s.dropped)]));
  assert.ok(exact.funnel.steps[0].dropped_sessions.length > 0);
  assert.ok(funnel.steps.every((s) => s.dropped_sessions.length === 0 && s.next_after_drop.every((n) => n.sessions >= 10 && n.sessions % 10 === 0)));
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
});

test('une visite reçue ne garde ni identité, ni campagne, ni propriété libre', { skip: PSQL ? false : 'SYNALYSE_TEST_PSQL requis' }, async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  const page = 'https://demo.test/devis?utm_source=lettre&utm_medium=email&utm_campaign=noel&gclid=abc&email=a%40b.test';
  const sent = await track(project.public_key, [
    { t: 'pageview', u: page, r: 'https://www.google.com/search?q=devis', ti: 'Devis' },
    { t: 'event', n: 'Envoi', u: page, ti: 'Devis', p: { label: 'Formulaire', value: 2, email: 'a@b.test', $set: { nom: 'x' }, detail: { a: 1 } } },
  ], { distinct: 'u:client-42', extra: { l: 'fr-CA', sw: 1440, tr: { offre: 'pro' } } });
  assert.equal(sent.status, 204);
  const today = dayIn('UTC');
  const summary = () => call('GET', url(project, `/stats/summary?from=${today}&to=${today}`), { cookie }).then((r) => r.body);
  assert.equal((await eventually(summary, (s) => s.events === 2)).events, 2);

  const [session] = await rows(`SELECT * FROM sessions WHERE project_id = ${project.id}`);
  assert.deepEqual(
    [session.identified, session.utm_source, session.utm_medium, session.utm_campaign, session.referrer_host, session.lang, session.screen_w, session.country],
    [false, null, null, null, 'google.com', 'fr', null, null],
  );
  const events = await rows(`SELECT name, path, props, distinct_id FROM events WHERE project_id = ${project.id} ORDER BY name`);
  assert.deepEqual(events, [
    { name: '$pageview', path: '/devis', props: { $title: 'Devis' }, distinct_id: null },
    { name: 'Envoi', path: '/devis', props: { label: 'Formulaire', value: 2, $title: 'Devis' }, distinct_id: null },
  ]);
  assert.deepEqual(await rows(`SELECT id FROM persons WHERE project_id = ${project.id}`), []);

  // Le temps réel et l'aperçu ne disent pas qu'une seule personne est là, ni à quelle minute.
  assert.deepEqual((await call('GET', url(project, '/stats/realtime'), { cookie })).body, { last_5_minutes: 0, last_30_minutes: 0, rounded: true });
  const overview = (await call('GET', `${API}/orgs/${project.org_id}/overview?from=${today}&to=${today}&limit=100`, { cookie })).body;
  const seen = overview.sites.find((s) => s.project_id === project.id);
  assert.deepEqual([seen.exempt_mode, seen.last_5_minutes, seen.current.sessions, seen.current.bounce_rate], [true, 0, 1, null]);
  assert.match(seen.last_visit_at, /T\d\d:00:00Z$/);
});

test('un import ne relie pas un visiteur d\'un jour à l\'autre, mais garde sa visite de minuit', async () => {
  const project = await newProject(cookie, { timezone: 'UTC', exempt: true });
  const hit = (ts) => ({ ts: Date.parse(ts), visitor: 'client-42', user: '42', traits: { offre: 'pro' }, ua: BROWSER, u: 'https://demo.test/?utm_campaign=noel' });
  await load({ cookie }, project, [
    hit('2026-11-03T09:00:00Z'), hit('2026-11-04T09:00:00Z'), hit('2026-11-04T23:50:00Z'), hit('2026-11-05T00:10:00Z'), hit('2026-11-05T09:00:00Z'),
  ]);
  const summary = async (from, to) => (await call('GET', url(project, `/stats/summary?from=${from}&to=${to}`), { cookie })).body;
  const week = await summary('2026-11-03', '2026-11-05');
  assert.deepEqual([week.visitors, week.sessions, week.pageviews], [3, 4, 5], 'un visiteur par jour, la visite de minuit entière');
  await setMode(cookie, project, false);
  assert.equal((await call('GET', url(project, '/visitors'), { cookie })).body.visitors.length, 0, 'aucune fiche, même une fois le mode quitté');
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
  const [session] = await rows(`SELECT * FROM sessions WHERE project_id = ${project.id}`);
  assert.deepEqual(
    [session.channel, session.utm_source, session.utm_campaign, session.referrer_host, session.lang, session.country],
    [1, null, null, 'bing.com', 'fr', null],
  );
  const [goal] = await rows(`SELECT props FROM events WHERE project_id = ${project.id} AND name = '$matomo_goal'`);
  assert.equal(goal.props.goal_id, 3);
  assert.ok(!('revenue' in goal.props), 'pas de montant');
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
  assert.ok(days['2026-11-02'].nb_visits >= 5 && averages('2026-11-02').every((n) => typeof n === 'number'));
});
