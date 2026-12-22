// Tous les sites d'une organisation : mêmes chiffres que le résumé de chacun, comparaison à la même
// heure pour une période en cours, et rien d'un site que l'appelant ne peut pas ouvrir.
import test from 'node:test';
import assert from 'node:assert/strict';
import { BROWSER, call, dayIn, eventually, login, newProject, newToken, track } from './helpers.mjs';

const RANGE = 'from=2026-11-08&to=2026-11-14';
const page = (ts, visitor, path = '/') => ({ ts, visitor, ua: BROWSER, u: `https://demo.test${path}` });

async function load(cookie, project, events) {
  const res = await call('POST', `/api/v1/projects/${project.id}/import`, { cookie, body: { events } });
  assert.equal(res.body.accepted, events.length, JSON.stringify(res.body));
}

/** Élément d'un site dans l'aperçu de son organisation. */
async function site(auth, project, range = RANGE) {
  const res = await call('GET', `/api/v1/orgs/${project.org_id}/overview?${range}`, auth);
  assert.equal(res.status, 200, JSON.stringify(res.body));
  return res.body.sites.find((s) => s.project_id === project.id);
}

test('chaque site a les chiffres de son résumé, dans son fuseau', async () => {
  const cookie = await login('autre@synalyse.test');
  const paris = await newProject(cookie, { timezone: 'Europe/Paris', domains: ['demo.test', 'exemple.test'] });
  const tokyo = await newProject(cookie, { timezone: 'Asia/Tokyo' });
  const at = (text) => Date.parse(text);
  // 14 novembre après 23 h à Paris : déjà le 15 à Tokyo. La visite de « d » commence avant celle de
  // « b » et finit après elle.
  const events = [
    page(at('2026-11-10T09:00:00Z'), 'a'), page(at('2026-11-10T09:01:00Z'), 'a', '/suite'),
    page(at('2026-11-14T22:30:00Z'), 'b'),
    page(at('2026-11-14T22:05:00Z'), 'd'), page(at('2026-11-14T22:34:00Z'), 'd', '/suite'),
    page(at('2026-11-03T09:00:00Z'), 'c'), page(at('2026-11-05T09:00:00Z'), 'c'),
  ];
  for (const project of [paris, tokyo]) await load(cookie, project, events);

  for (const [project, sessions] of [[paris, 3], [tokyo, 1]]) {
    const found = await site({ cookie }, project);
    assert.deepEqual(
      [found.name, found.domains, found.timezone, found.partial, found.last_5_minutes],
      [project.name, project.domains, project.timezone, false, 0],
    );
    assert.equal(found.current.sessions, sessions, project.timezone);
    for (const [side, range] of [['current', RANGE], ['previous', 'from=2026-11-01&to=2026-11-07']]) {
      const { body } = await call('GET', `/api/v1/projects/${project.id}/stats/summary?${range}`, { cookie });
      assert.deepEqual(found[side], Object.fromEntries(Object.keys(found[side]).map((key) => [key, body[key]])), `${project.timezone} ${side}`);
      if (side === 'current') assert.deepEqual(found.by_day, body.by_day);
    }
    assert.deepEqual([found.previous.sessions, found.previous.visitors], [2, 1]);
    assert.equal(Date.parse(found.last_visit_at), at('2026-11-14T22:34:00Z'), 'la fin la plus tardive');
  }
});

test('une période en cours se compare à la précédente jusqu\'à la même heure', async () => {
  const cookie = await login('autre@synalyse.test');
  // Un fuseau où il est à peu près midi : les événements de part et d'autre restent dans la journée.
  const now = Date.now();
  const offset = 12 - new Date(now).getUTCHours();
  const timezone = offset === 0 ? 'Etc/GMT' : `Etc/GMT${offset > 0 ? '-' : '+'}${Math.abs(offset)}`;
  const project = await newProject(cookie, { timezone });
  const [week, minutes] = [7 * 86_400_000, 60_000];
  await load(cookie, project, [
    page(now - week - 60 * minutes, 'avant'), page(now - week + 60 * minutes, 'après'), page(now - 10 * minutes, 'maintenant'),
    page(now - week - 10 * minutes, 'pendant'), page(now - week + 10 * minutes, 'pendant', '/suite'),
  ]);
  const day = (ts) => dayIn(timezone, new Date(ts));
  const running = await site({ cookie }, project, `from=${day(now - 6 * 86_400_000)}&to=${day(now)}`);
  assert.deepEqual([running.partial, running.current.sessions, running.previous.sessions], [true, 1, 2]);
  assert.equal(running.previous.pageviews, 3, 'une visite commencée avant cette heure compte entière');
  assert.equal(running.last_5_minutes, 0, 'vu il y a dix minutes');
  // La même semaine d'avant, demandée pour elle-même, est entière.
  const whole = await site({ cookie }, project, `from=${day(now - week - 6 * 86_400_000)}&to=${day(now - week)}`);
  assert.deepEqual([whole.partial, whole.current.sessions], [false, 3]);
});

test('un site neuf n\'a rien, puis montre son premier visiteur', async () => {
  const cookie = await login('autre@synalyse.test');
  const project = await newProject(cookie, { timezone: 'UTC' });
  const today = dayIn('UTC');
  const read = () => site({ cookie }, project, `from=${today}&to=${today}`);
  const empty = await read();
  assert.deepEqual([empty.current.sessions, empty.previous.sessions, empty.by_day, empty.last_5_minutes, empty.last_visit_at], [0, 0, [], 0, null]);
  assert.equal((await track(project.public_key, [{ t: 'pageview', u: 'https://demo.test/' }])).status, 204);
  const seen = await eventually(read, (s) => s.last_5_minutes === 1);
  assert.equal(seen.last_5_minutes, 1);
  assert.ok(Math.abs(Date.parse(seen.last_visit_at) - Date.now()) < 60_000);
});

test('les sites se lisent par pages, du plus récent au plus ancien', async () => {
  const cookie = await login('autre@synalyse.test');
  const made = [];
  for (let i = 0; i < 3; i++) made.unshift(await newProject(cookie));
  const path = `/api/v1/orgs/${made[0].org_id}/overview?${RANGE}&limit=2`;
  const seen = [];
  let cursor = '';
  // D'autres tests peuvent ajouter un site entre-temps : il passe en tête, sans décaler la suite.
  while (!seen.includes(made[2].id)) {
    const { status, body } = await call('GET', path + cursor, { cookie });
    assert.equal(status, 200);
    assert.ok(body.sites.length <= 2 && seen.length < 60, JSON.stringify(seen));
    seen.push(...body.sites.map((s) => s.project_id));
    if (!seen.includes(made[2].id)) assert.ok(body.next_cursor);
    cursor = `&cursor=${body.next_cursor}`;
  }
  assert.equal(new Set(seen).size, seen.length, 'aucun site rendu deux fois');
  const ids = made.map((p) => p.id);
  assert.deepEqual(seen.filter((id) => ids.includes(id)), ids);
  assert.equal((await call('GET', `${path}&cursor=abc`, { cookie })).status, 400);
});

test('une longue période rend moins de sites par page', async () => {
  const cookie = await login('autre@synalyse.test');
  const { org_id: org } = await newProject(cookie);
  for (let i = 1; i < 13; i++) await newProject(cookie);
  const read = (range) => call('GET', `/api/v1/orgs/${org}/overview?${range}&limit=100`, { cookie });
  const long = await read('from=2024-09-05&to=2026-11-14');
  assert.equal(long.body.sites.length, 12, '801 jours : 10 000 journées de site au plus');
  assert.ok(long.body.next_cursor);
  assert.ok((await read(RANGE)).body.sites.length >= 13);
});

test('l\'aperçu suit les droits de l\'appelant', async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  const org = `/api/v1/orgs/${project.org_id}`;
  const path = `${org}/overview?${RANGE}`;
  const other = await login('autre@synalyse.test');
  assert.equal((await call('GET', path)).status, 401);
  assert.equal((await call('GET', path, { cookie: other })).status, 404);
  assert.equal((await call('GET', path, { token: (await newToken(cookie, project.id, 'admin')).token })).status, 403, 'le jeton d\'un seul site');
  for (const [scope, status] of [['read', 200], ['read_personal', 200], ['admin', 200], ['ingest', 403]]) {
    const made = await call('POST', `${org}/tokens`, { cookie, body: { name: `aperçu ${scope}`, scope } });
    const res = await call('GET', path, { token: made.body.token });
    assert.equal(res.status, status, scope);
    if (status === 200) assert.ok(res.body.sites.some((s) => s.project_id === project.id));
    assert.equal((await call('DELETE', `${org}/tokens/${made.body.id}`, { cookie })).status, 200);
  }
  for (const bad of ['', 'from=2026-11-14&to=2026-11-08', 'from=2020-01-01&to=2026-11-14', 'from=hier&to=2026-11-14']) {
    assert.equal((await call('GET', `${org}/overview?${bad}`, { cookie })).status, 400, bad);
  }
});
