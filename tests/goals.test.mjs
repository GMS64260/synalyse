import test from 'node:test';
import assert from 'node:assert/strict';
import { call, login, newProject, newToken } from './helpers.mjs';

test('les objectifs distinguent les déclenchements des visites converties et appliquent les filtres', async () => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const base = `/api/v1/projects/${project.id}`;
  const today = '2026-10-12';
  const range = `from=${today}&to=${today}`;
  const add = (kind, value, name = kind) => call('POST', `${base}/goals`, { cookie, body: { kind, value, name } });
  const page = await add('page', '/merci');
  assert.equal(page.status, 200);
  assert.equal((await add('page_prefix', '/merc')).status, 200);
  assert.equal((await add('event', 'Acheter')).status, 200);
  assert.equal((await add('matomo', '042')).body.value, '42');
  assert.equal((await add('page', 'https://demo.test/merci')).status, 400);
  assert.equal((await add('matomo', '0')).status, 400);

  const start = Date.parse(`${today}T11:00:00Z`);
  const item = (visitor, seconds, path, type = {}, referrer) => ({
    visitor, ts: start + seconds * 1000, u: `https://demo.test${path}`, ...type, r: referrer,
  });
  const events = [
    item('a', 0, '/merci'), item('a', 3, '/merci'),
    item('a', 6, '/merci', { t: 'event', n: 'Acheter' }),
    item('b', 10, '/merci-suivant', {}, 'https://www.google.fr/'),
    item('b', 13, '/merci-suivant', { t: 'event', n: 'matomo_goal', p: { goal_id: 42 } }),
  ];
  assert.equal((await call('POST', `${base}/import`, { cookie, body: { events } })).body.accepted, 5);
  const read = (suffix = '', auth = { cookie }) => call('GET', `${base}/goals/report?${range}${suffix}`, auth);
  const report = await read();
  assert.equal(report.status, 200);
  const counts = Object.fromEntries(report.body.goals.map((g) => [g.kind, [g.hits, g.converted_sessions, g.sessions, g.rate]]));
  assert.deepEqual(counts, {
    page: [2, 1, 2, 0.5], page_prefix: [3, 2, 2, 1], event: [1, 1, 2, 0.5], matomo: [1, 1, 2, 0.5],
  });
  const filtered = await read('&channel=1');
  assert.deepEqual(filtered.body.goals.map((g) => g.sessions), [1, 1, 1, 1]);
  assert.equal(filtered.body.goals.find((g) => g.kind === 'page').hits, 0);
  assert.equal((await read('', { cookie: await login('autre@synalyse.test') })).status, 404);
  const { token } = await newToken(cookie, project.id, 'read');
  assert.equal((await read('', { token })).status, 200);
  const route = `${base}/goals/${page.body.id}`;
  assert.equal((await call('PUT', route, { token, body: { kind: 'event', value: 'Acheter', name: 'Achat' } })).status, 403);
  assert.equal((await call('PUT', route, { cookie, body: { kind: 'event', value: 'Acheter', name: 'Achat' } })).body.name, 'Achat');
  assert.equal((await call('DELETE', route, { cookie })).body.deleted, page.body.id);
  assert.equal((await read()).body.goals.length, 3);
});
