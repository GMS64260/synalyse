import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { BASE, BROWSER, call, dayIn, importEvents, login, newProject, newToken, siteOverview } from './helpers.mjs';

const cli = process.env.SYNALYSE_TEST_CLI;
const exec = promisify(execFile);

function matomo(method, token, options = {}) {
  return fetch(`${BASE}/index.php`, {
    method: 'POST',
    body: new URLSearchParams({ module: 'API', format: 'JSON', method, token_auth: token, ...options }),
  }).then(async (response) => ({ status: response.status, headers: response.headers, body: await response.json() }));
}

function dateAgo(days) {
  return dayIn('UTC', new Date(Date.now() - days * 86_400_000));
}

test('les rapports Matomo suivent le contrat d’une intégration existante et restent propres à un site', async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const idSite = project.id + 200_000;
  const root = `/api/v1/projects/${project.id}`;
  assert.equal((await call('PATCH', root, { cookie, body: { matomo_site_id: idSite } })).status, 200);
  const tokenRoute = `${root}/tokens`;
  const compatible = await call('POST', tokenRoute, { cookie, body: { name: 'Rapport Matomo', scope: 'read', matomo_compatible: true } });
  assert.equal(compatible.status, 200);
  const { token, id } = compatible.body;
  // Le formulaire existant n’accepte que les jetons alphanumériques.
  assert.match(token, /^[A-Za-z0-9]{16,128}$/);
  assert.equal((await call('POST', tokenRoute, { cookie, body: { name: 'Invalide', scope: 'admin', matomo_compatible: true } })).status, 400);
  const admin = (await newToken(cookie, project.id, 'admin')).token;
  const ingest = (await newToken(cookie, project.id, 'ingest')).token;
  const check = (name, key = token) => matomo(name, key).then(r => r.body);
  assert.equal(await check('UsersManager.hasSuperUserAccess'), false);
  assert.deepEqual(await check('SitesManager.getSitesIdWithAtLeastViewAccess'), [idSite]);
  assert.deepEqual(await check('SitesManager.getSitesIdWithAtLeastViewAccess', ingest), []);
  assert.deepEqual(await check('SitesManager.getSitesIdWithAdminAccess', admin), [idSite]);
  assert.deepEqual(await check('SitesManager.getSitesIdWithWriteAccess'), []);

  const day = dateAgo(2);
  const start = Date.parse(`${day}T09:00:00Z`);
  const item = (seconds, props = {}) => ({ visitor: 'a', ts: start + seconds * 1000, u: 'https://demo.test/fr', ua: BROWSER, ...props });
  const imported = await importEvents({ cookie }, project.id, [
    item(0, { r: 'https://www.google.fr/' }),
    item(30, { t: 'event', n: 'Acheter', p: { category: 'Clic' } }),
    item(60, { t: 'event', n: 'outlink', p: { target_host: 'example.com' } }),
  ]);
  assert.equal(imported.body.accepted, 3);
  const range = { idSite, period: 'range', date: 'last7' };
  const read = (method, fields) => matomo(method, token, { ...range, ...fields });
  const summary = await read('VisitsSummary.get');
  assert.equal(summary.status, 200);
  assert.equal(summary.headers.get('cache-control'), 'no-store');
  assert.deepEqual([summary.body.nb_visits, summary.body.nb_actions, summary.body.nb_pageviews, summary.body.avg_time_on_site], [1, 3, 1, 60]);
  assert.deepEqual((await read('API.get', { columns: 'nb_visits,nb_pageviews' })).body, summary.body);
  const daily = (await read('VisitsSummary.get', { period: 'day' })).body;
  assert.equal(Object.keys(daily).length, 7);
  assert.deepEqual([daily[day].nb_visits, daily[day].nb_uniq_visitors], [1, 1]);
  assert.equal(summary.body.nb_uniq_visitors, undefined, 'les visiteurs uniques ne s’additionnent pas d’un jour à l’autre');
  assert.deepEqual(daily[dateAgo(0)], []);
  const monthly = (await read('VisitsSummary.get', { period: 'month', date: 'last12' })).body;
  assert.equal(Object.keys(monthly).length, 12);
  assert.equal(monthly[day.slice(0, 7)].nb_visits, 1);
  assert.deepEqual((await read('Actions.getPageUrls', { filter_limit: '200', flat: '1' })).body, [{ label: '/fr', nb_hits: 1 }]);
  assert.deepEqual((await read('DevicesDetection.getType', { filter_limit: '5' })).body, [{ label: 'Bureau', nb_visits: 1 }]);
  assert.deepEqual((await read('Referrers.getReferrerType')).body, [{ label: 'Moteurs de recherche', segment: 'referrerType==search', nb_visits: 1 }]);
  assert.deepEqual((await read('Events.getAction')).body, [{ label: 'Acheter', nb_events: 1 }]);
  assert.equal((await read('VisitsSummary.get', { idSite: idSite + 1 })).status, 403);
  assert.equal((await read('VisitsSummary.get', { date: 'last1000000' })).status, 400);
  assert.equal((await read('SitesManager.deleteSite')).status, 400);
  assert.equal((await matomo('VisitsSummary.get', admin, range)).status, 403);
  assert.equal((await matomo('VisitsSummary.get', ingest, range)).status, 403);
  assert.equal((await call('DELETE', `${root}/tokens/${id}`, { cookie })).status, 200);
  assert.equal((await read('VisitsSummary.get')).status, 401);
});

test('la purge conserve les rapports, retire les détails et refuse de rouvrir un jour clos', { skip: !cli }, async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const idSite = project.id + 200_000;
  const root = `/api/v1/projects/${project.id}`;
  const older = dateAgo(4), newer = dateAgo(0);
  const day = (date) => Date.parse(`${date}T00:03:00Z`);
  const events = [
    { user: 'expiré', visitor: 'a', ts: day(older), u: 'https://demo.test/archive', ua: BROWSER, groups: { club: 'dissous' } },
    { user: 'expiré', visitor: 'a', ts: day(older) + 1000, u: 'https://demo.test/archive', t: 'event', n: 'Achat' },
    { user: 'expiré', visitor: 'a', ts: Date.parse(`${older}T23:50:00Z`), u: 'https://demo.test/archive', ua: BROWSER },
    { user: 'actif', visitor: 'b', ts: day(newer), u: 'https://demo.test/recente', ua: BROWSER, groups: { club: 'vivant' } },
  ];
  const patch = (body) => call('PATCH', root, { cookie, body });
  const data = (events) => importEvents({ cookie }, project.id, events);
  assert.equal((await patch({ matomo_site_id: idSite, audience_retention_days: 0 })).status, 400);
  assert.equal((await data(events)).body.accepted, 4);
  assert.equal((await patch({ matomo_site_id: idSite, audience_retention_days: 2 })).body.audience_retention_days, 2);
  const args = [process.env.SYNALYSE_TEST_CLI_PREFIX, 'audience', 'archive'].filter(Boolean);
  await exec(cli, args);
  await exec(cli, args);

  const stats = (route, parameters) => call('GET', `${root}/stats/${route}?${parameters}`, { cookie }).then(r => r.body);
  const range = `from=${older}&to=${newer}`;
  const summary = await stats('summary', range);
  assert.deepEqual([summary.sessions, summary.pageviews, summary.events, summary.archived_days, summary.visitors_estimated], [3, 3, 4, 1, true]);
  assert.deepEqual(summary.by_day.map(r => [r.day, r.sessions]), [[older, 2], [newer, 1]]);
  // L'aperçu de l'organisation compte les journées archivées comme le résumé.
  const overview = (from) => siteOverview(cookie, project, `from=${from}&to=${newer}`);
  const whole = await overview(older);
  assert.deepEqual(whole.current, Object.fromEntries(Object.keys(whole.current).map(key => [key, summary[key]])));
  assert.deepEqual(whole.by_day, summary.by_day);
  // Quatre jours jusqu'à maintenant : la même heure, quatre jours plus tôt, tombe sur la journée
  // archivée, qui ne se coupe pas. Sa visite de 23 h 50 compte.
  const running = await overview(dateAgo(3));
  assert.deepEqual([running.partial, running.previous.sessions, running.previous.pageviews], [true, 2, 2]);
  assert.equal((await stats('summary', `${range}&entry=%2Farchive`)).archive_excluded, true);
  const hourly = await stats('summary', `from=${older}&to=${older}&interval=hour`);
  assert.deepEqual([hourly.sessions, hourly.archive_excluded], [0, true]);
  const pages = await stats('breakdown', `dim=page&${range}`);
  assert.deepEqual(pages.rows.map(r => [r.label, r.pageviews]), [['/archive', 2], ['/recente', 1]]);
  const visitors = (await call('GET', `${root}/visitors`, { cookie })).body.visitors;
  assert.equal(visitors.length, 1);
  assert.equal(visitors[0].user, 'actif');
  const { groups } = (await call('GET', `${root}/groups?type=club`, { cookie })).body;
  assert.deepEqual(groups.map((one) => one.key), ['vivant'], 'un groupe sans visite gardée part avec elles');
  assert.deepEqual((await data([events[0]])).body, { accepted: 0, rejected: 1, duplicates: 0 });
  const { token } = await newToken(cookie, project.id, 'read');
  const report = await matomo('Events.getAction', token, { idSite, period: 'range', date: 'last7' });
  assert.deepEqual(report.body, [{ label: 'Achat', nb_events: 1 }]);
});
