// Cloisonnement entre organisations et droits des jetons.
import test from 'node:test';
import assert from 'node:assert/strict';
import { BASE, call, login, newProject, newToken, PASSWORD } from './helpers.mjs';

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

test('un jeton d\'organisation ouvre tous ses projets, présents et à venir, dans sa portée', async () => {
  const cookie = await login();
  const other = await login('autre@synalyse.test');
  const before = await newProject(cookie);
  const foreign = await newProject(other);
  const org = `/api/v1/orgs/${before.org_id}`;
  const made = [];
  const create = async (scope) => {
    const res = await call('POST', `${org}/tokens`, { cookie, body: { name: `organisation ${scope}`, scope } });
    assert.equal(res.status, 200, JSON.stringify(res.body));
    made.push(res.body);
    return res.body.token;
  };
  try {
    const [read, personal, ingest, admin] = [await create('read'), await create('read_personal'), await create('ingest'), await create('admin')];
    const after = await newProject(cookie);
    const status = async (method, path, token, body) => (await call(method, path, { token, body })).status;
    const event = { ts: Date.parse('2026-11-10T09:00:00Z'), visitor: 'v1', u: 'https://demo.test/' };

    for (const project of [before, after]) {
      const root = `/api/v1/projects/${project.id}`;
      assert.equal(await status('GET', `${root}/stats/summary?${RANGE}`, read), 200);
      assert.equal(await status('GET', `${root}/visitors`, read), 403, 'les personnes demandent read_personal');
      assert.equal(await status('GET', `${root}/visitors`, personal), 200);
      assert.equal(await status('POST', `${root}/import`, read, { events: [event] }), 403);
      assert.equal(await status('POST', `${root}/import`, ingest, { events: [event] }), 200);
      assert.equal(await status('GET', `${root}/stats/summary?${RANGE}`, ingest), 403, 'un jeton d\'import ne lit pas');
      assert.equal(await status('PATCH', root, read, { name: 'Non' }), 403);
      assert.equal(await status('GET', `${root}/tokens`, admin), 200);
      assert.equal(await status('GET', `${root}/members`, admin), 403, 'un jeton ne gère pas les rôles');
    }

    // La liste des projets, sans leurs réglages d'administration ; rien d'une autre organisation.
    const listed = await call('GET', `${org}/projects`, { token: read });
    assert.equal(listed.status, 200);
    for (const project of [before, after]) assert.ok(listed.body.projects.some((p) => p.id === project.id && p.excluded_ips === null));
    assert.ok(listed.body.projects.every((p) => p.org_id === before.org_id));
    // Ni rôle, ni réglages du journal : le nom seulement.
    const own = (await call('GET', org, { token: read })).body;
    assert.deepEqual([own.id, own.role, own.audit], [before.org_id, null, null]);
    assert.ok(own.name);
    assert.ok((await call('GET', org, { cookie })).body.audit.retention_days >= 365);
    assert.equal(await status('GET', `/api/v1/projects/${foreign.id}`, admin), 404);
    assert.equal(await status('GET', `/api/v1/orgs/${foreign.org_id}/projects`, admin), 404);

    // Ajouter un site demande la portée d'administration.
    for (const token of [read, personal, ingest]) assert.equal(await status('POST', `${org}/projects`, token, { name: 'Non' }), 403);
    const added = await call('POST', `${org}/projects`, { token: admin, body: { name: 'Site ajouté par un outil', domains: ['ajout.test'] } });
    assert.equal(added.status, 200, JSON.stringify(added.body));
    assert.equal(await status('GET', `/api/v1/projects/${added.body.id}`, read), 200);

    // De l'organisation elle-même, rien de plus, même avec la portée d'administration.
    for (const [method, path, body] of [
      ['GET', '/api/v1/me'],
      ['PATCH', org, { name: 'Pirate' }],
      ['GET', `${org}/audit`],
      ['GET', `${org}/support`],
      ['GET', `${org}/status`],
      ['GET', `${org}/tokens`],
      ['POST', `${org}/tokens`, { name: 'successeur', scope: 'admin' }],
      ['DELETE', `${org}/tokens/${made[0].id}`],
    ]) {
      assert.equal(await status(method, path, admin, body), 403, `${method} ${path}`);
    }
    assert.equal(await status('GET', `${org}/projects`, ingest), 403);

    // Un jeton de projet n'ouvre toujours pas l'organisation ; ses rapports hérités de Matomo
    // demandent, eux, un jeton de projet.
    const single = await newToken(cookie, before.id, 'admin');
    assert.equal(await status('GET', `${org}/projects`, single.token), 403);
    const report = await fetch(`${BASE}/index.php`, { method: 'POST', body: new URLSearchParams({
      module: 'API', method: 'VisitsSummary.get', format: 'JSON', idSite: '1', period: 'day', date: '2026-11-10', token_auth: read,
    }) });
    assert.equal(report.status, 401);
    await report.arrayBuffer();
  } finally {
    // Révocation : par son organisation seulement.
    for (const { id } of made) {
      assert.equal((await call('DELETE', `/api/v1/projects/${before.id}/tokens/${id}`, { cookie })).status, 404);
      assert.equal((await call('DELETE', `/api/v1/orgs/${foreign.org_id}/tokens/${id}`, { cookie: other })).status, 404);
      assert.equal((await call('DELETE', `${org}/tokens/${id}`, { cookie })).status, 200);
    }
  }
  assert.equal((await call('GET', `${org}/projects`, { token: made[0].token })).status, 401, 'révoqué');
});

test('les jetons d\'organisation se gèrent à part de ceux des projets, par ses administrateurs', async () => {
  const cookie = await login();
  const other = await login('autre@synalyse.test');
  const project = await newProject(cookie);
  const tokens = `/api/v1/orgs/${project.org_id}/tokens`;
  assert.equal((await call('GET', tokens, { cookie: other })).status, 404);
  assert.equal((await call('POST', tokens, { cookie: other, body: { name: 'intrus', scope: 'read' } })).status, 404);
  for (const body of [{ name: ' ', scope: 'read' }, { name: 'x', scope: 'root' }, { name: 'x', scope: 'read', matomo_compatible: true }]) {
    assert.equal((await call('POST', tokens, { cookie, body })).status, 400, JSON.stringify(body));
  }
  const created = await call('POST', tokens, { cookie, body: { name: 'Tableau de bord', scope: 'read' } });
  assert.match(created.body.token, /^syn_[0-9a-f]{64}$/);
  try {
    const listed = await call('GET', tokens, { cookie });
    const mine = listed.body.tokens.find((t) => t.id === created.body.id);
    assert.deepEqual([mine.name, mine.scope, mine.created_by, mine.last_used_at], ['Tableau de bord', 'read', 'dev@synalyse.test', null]);
    assert.ok(!JSON.stringify(listed.body).includes(created.body.token), 'la valeur n\'est jamais relisible');
    const ofProject = await call('GET', `/api/v1/projects/${project.id}/tokens`, { cookie });
    assert.deepEqual(ofProject.body.tokens, [], 'il n\'est pas un jeton du projet');
  } finally {
    assert.equal((await call('DELETE', `${tokens}/${created.body.id}`, { cookie })).status, 200);
  }
  assert.equal((await call('DELETE', `${tokens}/${created.body.id}`, { cookie })).status, 404, 'déjà révoqué');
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
