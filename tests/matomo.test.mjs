// Compatibilité des anciens traceurs Matomo et association à un projet Synalyse.
import test from 'node:test';
import assert from 'node:assert/strict';
import { BASE, BROWSER, call, dayIn, eventually, login, newProject, probe } from './helpers.mjs';

test('un identifiant Matomo peut être associé ou retiré par un administrateur', async () => {
  const cookie = await login();
  const a = await newProject(cookie);
  const b = await newProject(cookie);
  const site = a.id + 100_000;
  const update = (project, body, auth = cookie) => call('PATCH', `/api/v1/projects/${project.id}`, { cookie: auth, body });
  assert.equal(a.matomo_site_id, null);
  assert.equal((await update(a, { matomo_site_id: 0 })).status, 400);
  assert.equal((await update(a, { matomo_site_id: site }, await login('autre@synalyse.test'))).status, 404);
  assert.equal((await update(a, { matomo_site_id: site })).body.matomo_site_id, site);
  assert.equal((await update(b, { matomo_site_id: site })).status, 409);
  assert.equal((await update(a, { name: 'Un nouveau nom' })).body.matomo_site_id, site);
  assert.equal((await update(a, { matomo_site_id: null })).body.matomo_site_id, null);
  assert.equal((await update(b, { matomo_site_id: site })).body.matomo_site_id, site);
});

test('le pont reçoit pages, clics et objectifs sans importer les identifiants du navigateur', async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const site = project.id + 100_000;
  assert.equal((await call('PATCH', `/api/v1/projects/${project.id}`, { cookie, body: { matomo_site_id: site } })).status, 200);
  const send = (payload, { method = 'GET', headers = {} } = {}) => {
    const args = new URLSearchParams({ idsite: site, rec: '1', send_image: '0', url: 'https://demo.test/a?secret=123', ...payload });
    return probe(`${BASE}/matomo.php${method === 'POST' ? '' : '?' + args}`, {
      method, headers: { 'user-agent': BROWSER, ...headers }, body: method === 'POST' ? args : undefined,
    });
  };
  const page = await send({ send_image: '1', uid: 'employe-42', _id: '0123456789abcdef', action_name: 'Titre' });
  assert.equal(page.status, 200);
  assert.equal(page.headers.get('content-type'), 'image/gif');
  assert.equal(page.headers.get('cache-control'), 'no-store');
  assert.equal((await send({ e_c: 'Clic', e_a: 'Acheter', e_n: 'Produit', e_v: '2' }, { method: 'POST' })).status, 204);
  assert.equal((await send({ link: 'https://example.com/sensible?jeton=secret' })).status, 204);
  assert.equal((await send({ idgoal: '42' })).status, 204);
  await send({ url: 'https://hors-projet.test/a' });
  await send({ ping: '1' });
  await send({ idsite: '2147483647' });
  await send({}, { headers: { 'sec-gpc': '1' } });
  await send({}, { method: 'HEAD' });

  const date = dayIn('UTC');
  const stats = `/api/v1/projects/${project.id}/stats`;
  const range = `from=${date}&to=${date}`;
  const { body: summary } = await eventually(() => call('GET', `${stats}/summary?${range}`, { cookie }), r => r.body.events === 4);
  assert.deepEqual([summary.sessions, summary.pageviews, summary.events], [1, 1, 4]);
  const visitors = await call('GET', `/api/v1/projects/${project.id}/visitors`, { cookie });
  assert.equal(visitors.body.visitors.length, 0);
  const optOut = await probe('/index.php?module=CoreAdminHome&action=optOutJS');
  assert.equal(optOut.status, 200);
  assert.match(optOut.headers.get('content-type'), /javascript/);
  assert.equal((await probe('/index.php?module=API')).status, 404);
});
