// Cloisonnement entre organisations et droits des jetons.
import test from 'node:test';
import assert from 'node:assert/strict';
import { call, login, newProject, newToken, PASSWORD } from './helpers.mjs';

const RANGE = 'from=2026-11-01&to=2026-11-30';

test('sans authentification, l\'API répond 401', async () => {
  for (const [method, path] of [['GET', '/api/v1/me'], ['GET', '/api/v1/orgs/1/projects'], ['GET', `/api/v1/projects/1/stats/summary?${RANGE}`], ['POST', '/api/v1/projects/1/import']]) {
    const res = await call(method, path, { body: method === 'POST' ? { events: [] } : undefined });
    assert.equal(res.status, 401, `${method} ${path}`);
  }
  assert.equal((await call('GET', '/api/v1/me', { cookie: 'synalyse_session=' + 'a'.repeat(64) })).status, 401);
  assert.equal((await call('GET', '/api/v1/me', { token: 'syn_' + 'a'.repeat(64) })).status, 401);
});

test('la connexion refuse un mauvais mot de passe sans dire si le compte existe', async () => {
  const wrong = await call('POST', '/api/v1/auth/login', { body: { email: 'dev@synalyse.test', password: 'mauvais-mot-de-passe' } });
  const unknown = await call('POST', '/api/v1/auth/login', { body: { email: 'personne@synalyse.test', password: 'mauvais-mot-de-passe' } });
  assert.equal(wrong.status, 400);
  assert.deepEqual(wrong.body, unknown.body);
  assert.equal(wrong.headers.get('set-cookie'), null);
  const ok = await call('POST', '/api/v1/auth/login', { body: { email: ' DEV@synalyse.test ', password: PASSWORD } });
  assert.equal(ok.status, 200);
  assert.match(ok.headers.get('set-cookie'), /HttpOnly; SameSite=Lax/);
});

test('une organisation ne voit ni ne modifie les projets d\'une autre', async () => {
  const mine = await login('dev@synalyse.test');
  const other = await login('autre@synalyse.test');
  const project = await newProject(mine);
  const myOrg = project.org_id;

  assert.equal((await call('GET', `/api/v1/projects/${project.id}`, { cookie: mine })).status, 200);
  // Même réponse que pour un projet inexistant : l'existence ne fuit pas.
  for (const [method, path, body] of [
    ['GET', `/api/v1/projects/${project.id}`],
    ['PATCH', `/api/v1/projects/${project.id}`, { name: 'Piraté' }],
    ['GET', `/api/v1/projects/${project.id}/stats/summary?${RANGE}`],
    ['GET', `/api/v1/projects/${project.id}/tokens`],
    ['POST', `/api/v1/projects/${project.id}/tokens`, { name: 'x', scope: 'admin' }],
    ['POST', `/api/v1/projects/${project.id}/import`, { events: [] }],
    ['GET', `/api/v1/orgs/${myOrg}/projects`],
    ['POST', `/api/v1/orgs/${myOrg}/projects`, { name: 'Intrus' }],
  ]) {
    const res = await call(method, path, { cookie: other, body });
    assert.equal(res.status, 404, `${method} ${path}`);
  }
  const missing = await call('GET', '/api/v1/projects/999999999', { cookie: other });
  const foreign = await call('GET', `/api/v1/projects/${project.id}`, { cookie: other });
  assert.deepEqual(foreign.body, missing.body);
  assert.equal((await call('GET', `/api/v1/projects/${project.id}`, { cookie: mine })).body.name, project.name);

  const listed = await call('GET', '/api/v1/me', { cookie: other });
  assert.ok(!listed.body.projects.some((p) => p.id === project.id));
});

test('une organisation ne lit ni ne règle l\'organisation, l\'accès du support ou les membres d\'une autre', async () => {
  const mine = await login('dev@synalyse.test');
  const other = await login('autre@synalyse.test');
  const project = await newProject(mine);
  const myOrg = project.org_id;
  const otherOrg = (await call('GET', '/api/v1/me', { cookie: other })).body.organizations[0].id;
  const grant = await call('POST', `/api/v1/orgs/${myOrg}/support`, { cookie: mine, body: { project_id: project.id, hours: 1 } });
  assert.equal(grant.status, 200, JSON.stringify(grant.body));
  try {
    for (const [method, path, body] of [
      ['GET', `/api/v1/orgs/${myOrg}`],
      ['PATCH', `/api/v1/orgs/${myOrg}`, { name: 'Pirate' }],
      ['GET', `/api/v1/orgs/${myOrg}/support`],
      ['DELETE', `/api/v1/orgs/${myOrg}/support/${grant.body.id}`],
      ['GET', `/api/v1/orgs/${myOrg}/status`],
      ['GET', `/api/v1/projects/${project.id}/members`],
      ['PUT', `/api/v1/projects/${project.id}/members/1`, { role: 'viewer' }],
    ]) {
      const res = await call(method, path, { cookie: other, body });
      assert.equal(res.status, 404, `${method} ${path}`);
    }
    // L'accès d'une organisation ne se ferme pas par l'adresse d'une autre.
    const crossed = await call('DELETE', `/api/v1/orgs/${otherOrg}/support/${grant.body.id}`, { cookie: other });
    assert.equal(crossed.status, 404);
    assert.equal((await call('GET', `/api/v1/orgs/${myOrg}/support`, { cookie: mine })).body.grants.find((g) => g.id === grant.body.id).open, true);
    assert.equal((await call('GET', `/api/v1/orgs/${myOrg}`, { cookie: mine })).body.name !== 'Pirate', true);
    // Un jeton, même d'administration, ne gère ni les membres ni l'organisation.
    const admin = await newToken(mine, project.id, 'admin');
    assert.equal((await call('GET', `/api/v1/projects/${project.id}/members`, { token: admin.token })).status, 403);
    assert.equal((await call('GET', `/api/v1/orgs/${myOrg}`, { token: admin.token })).status, 403);
  } finally {
    await call('DELETE', `/api/v1/orgs/${myOrg}/support/${grant.body.id}`, { cookie: mine });
  }
});

test('un jeton n\'ouvre que son projet et que sa portée', async () => {
  const cookie = await login();
  const a = await newProject(cookie);
  const b = await newProject(cookie);
  const read = await newToken(cookie, a.id, 'read');
  const ingest = await newToken(cookie, a.id, 'ingest');
  const stats = (id, token) => call('GET', `/api/v1/projects/${id}/stats/summary?${RANGE}`, { token });
  const imp = (id, token) => call('POST', `/api/v1/projects/${id}/import`, { token, body: { events: [] } });

  assert.equal((await stats(a.id, read.token)).status, 200);
  assert.equal((await imp(a.id, read.token)).status, 403, 'un jeton de lecture n\'importe pas');
  assert.equal((await imp(a.id, ingest.token)).status, 200);
  assert.equal((await stats(a.id, ingest.token)).status, 403, 'un jeton d\'import ne lit pas');
  assert.equal((await stats(b.id, read.token)).status, 404, 'autre projet');
  assert.equal((await call('GET', `/api/v1/projects/${a.id}/tokens`, { token: read.token })).status, 403);
  assert.equal((await call('GET', '/api/v1/me', { token: read.token })).status, 403);
  // Les personnes et les enregistrements demandent la portée read_personal.
  const personal = await newToken(cookie, a.id, 'read_personal');
  for (const path of [`/api/v1/projects/${a.id}/visitors`, `/api/v1/projects/${a.id}/recordings`]) {
    assert.equal((await call('GET', path, { token: read.token })).status, 403, `read : ${path}`);
    assert.equal((await call('GET', path, { token: personal.token })).status, 200, `read_personal : ${path}`);
  }
  assert.equal((await stats(a.id, personal.token)).status, 200);
  assert.equal((await imp(a.id, personal.token)).status, 403);
  const matomo = await call('POST', `/api/v1/projects/${a.id}/tokens`, { cookie, body: { name: 'm', scope: 'read_personal', matomo_compatible: true } });
  assert.equal(matomo.status, 400, 'un jeton compatible Matomo ne lit que les analyses');

  // La valeur du jeton n'est jamais relisible ; une fois révoqué, il ne passe plus.
  const list = await call('GET', `/api/v1/projects/${a.id}/tokens`, { cookie });
  assert.ok(list.body.tokens.length === 3 && !JSON.stringify(list.body).includes(read.token));
  assert.ok(list.body.tokens.every((t) => t.created_by === 'dev@synalyse.test'), 'l\'auteur de chaque jeton');
  assert.equal((await call('DELETE', `/api/v1/projects/${b.id}/tokens/${read.id}`, { cookie })).status, 404, 'révocation par le mauvais projet');
  assert.equal((await call('DELETE', `/api/v1/projects/${a.id}/tokens/${read.id}`, { cookie })).status, 200);
  assert.equal((await stats(a.id, read.token)).status, 401);
});

test('la déconnexion invalide la session', async () => {
  const cookie = await login();
  assert.equal((await call('GET', '/api/v1/me', { cookie })).status, 200);
  assert.equal((await call('POST', '/api/v1/auth/logout', { cookie })).status, 200);
  assert.equal((await call('GET', '/api/v1/me', { cookie })).status, 401);
});

test('les saisies invalides sont refusées avec un message', async () => {
  const cookie = await login();
  const me = await call('GET', '/api/v1/me', { cookie });
  const org = me.body.organizations[0].id;
  const bad = async (body) => (await call('POST', `/api/v1/orgs/${org}/projects`, { cookie, body })).status;
  assert.equal(await bad({ name: '   ' }), 400);
  assert.equal(await bad({ name: 'x', timezone: 'Mars/Olympus' }), 400);
  assert.equal(await bad({ name: 'x', domains: ['pas un domaine'] }), 400);
  const project = await newProject(cookie, { domains: ['https://www.Exemple.fr/chemin'] });
  assert.deepEqual(project.domains, ['exemple.fr']);
  assert.equal((await call('POST', `/api/v1/projects/${project.id}/tokens`, { cookie, body: { name: 'x', scope: 'root' } })).status, 400);
  assert.equal((await call('GET', `/api/v1/projects/${project.id}/stats/summary?from=2026-11-30&to=2026-11-01`, { cookie })).status, 400);
  assert.equal((await call('GET', `/api/v1/projects/${project.id}/stats/summary?from=hier&to=demain`, { cookie })).status, 400);
});
