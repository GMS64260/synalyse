// API versionnée : préfixe /api/v1, description OpenAPI, erreurs normalisées, pagination par
// curseur, security.txt.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { API, BASE, BROWSER, call, login, newProject } from './helpers.mjs';

test('la description OpenAPI est servie sans authentification, identique à docs/openapi.json', async () => {
  const res = await fetch(`${BASE}/api/v1/openapi.json`);
  assert.equal(res.status, 200);
  assert.match(res.headers.get('content-type'), /^application\/json/);
  const doc = await res.json();
  assert.equal(doc.openapi, '3.1.0');
  assert.ok(doc.paths['/api/v1/projects/{project_id}/visitors'].get);
  assert.deepEqual(Object.keys(doc.components.securitySchemes).sort(), ['jeton', 'jeton_organisation', 'session']);
  assert.ok(doc.components.schemas.ErrorCode.enum.includes('gone'));
  const saved = JSON.parse(await readFile(new URL('../docs/openapi.json', import.meta.url), 'utf8'));
  assert.deepEqual(doc, saved, 'docs/openapi.json est la description servie');
  assert.equal(doc.info.version, '1', 'version de l\'API, pas celle du binaire');

  // Servie avec une empreinte : un client qui l'a déjà reçoit 304, sans corps.
  const etag = res.headers.get('etag');
  assert.match(etag, /^"[0-9a-f]{32}"$/);
  const again = await fetch(`${BASE}/api/v1/openapi.json`, { headers: { 'if-none-match': etag } });
  assert.equal(again.status, 304);
  assert.equal(again.headers.get('etag'), etag);
  assert.equal((await again.arrayBuffer()).byteLength, 0);
  const other = await fetch(`${BASE}/api/v1/openapi.json`, { headers: { 'if-none-match': '"autre"' } });
  assert.equal(other.status, 200);
  await other.arrayBuffer();
});

test('l\'ancien préfixe sans version répond 410 et donne l\'adresse versionnée', async () => {
  const cookie = await login();
  for (const [method, path] of [
    ['GET', '/api/me'],
    ['POST', '/api/auth/login'],
    ['GET', '/api/projects/1/stats/summary?from=2026-01-01&to=2026-01-02'],
    ['DELETE', '/api/projects/1/recordings/0123456789abcdef'],
    ['GET', '/api'],
  ]) {
    const res = await fetch(BASE + path, { method, headers: { cookie } });
    assert.equal(res.status, 410, path);
    const body = await res.json();
    assert.equal(body.error.code, 'gone', path);
  }
  const me = await (await fetch(`${BASE}/api/me`, { headers: { cookie } })).json();
  assert.match(me.error.message, /\/api\/v1\/me/);
  // Sous /api/v1, une adresse inconnue reste un 404 normalisé ; une version inconnue aussi.
  const unknown = await call('GET', `${API}/inconnue`, { cookie });
  assert.deepEqual([unknown.status, unknown.body.error.code], [404, 'not_found']);
  const v2 = await fetch(`${BASE}/api/v2/me`, { headers: { cookie } });
  assert.equal(v2.status, 404);
  // Les routes publiques de collecte ne bougent pas.
  assert.equal((await fetch(`${BASE}/c.js`)).status, 200);
  assert.equal((await fetch(`${BASE}/healthz`)).status, 200);
});

test('les refus du cadre ont la forme normalisée, avec leur statut et leur code', async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  const goals = `${BASE}${API}/projects/${project.id}/goals`;
  const post = (body, type = 'application/json') => fetch(goals, { method: 'POST', headers: { cookie, 'content-type': type }, body });
  for (const [body, type, status, code] of [
    ['{', 'application/json', 400, 'bad_request'],
    ['{"name": 1}', 'application/json', 422, 'invalid_body'],
    ['{}', 'text/plain', 415, 'unsupported_media_type'],
  ]) {
    const res = await post(body, type);
    assert.equal(res.status, status, body);
    const value = await res.json();
    assert.equal(value.error.code, code, body);
    assert.ok(value.error.message.length > 0);
  }
  const method = await fetch(`${BASE}${API}/projects/${project.id}/stats/realtime`, { method: 'DELETE', headers: { cookie } });
  assert.equal(method.status, 405);
  assert.match(method.headers.get('allow'), /GET/);
  assert.equal((await method.json()).error.code, 'method_not_allowed');
  const path = await call('GET', `${API}/projects/pas-un-nombre`, { cookie });
  assert.deepEqual([path.status, path.body.error.code], [400, 'bad_request']);
  const anonymous = await call('GET', `${API}/projects/${project.id}`);
  assert.deepEqual([anonymous.status, anonymous.body.error.code], [401, 'unauthorized']);
});

test('pagination par curseur des personnes et de leur fil : rien de perdu ni de répété à instant égal', async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  const ts = Date.UTC(2026, 9, 1, 10);
  const page = (path, i = 0) => ({ ts, visitor: 'v-fil', user: 'fil', ua: BROWSER, t: 'pageview', u: `https://demo.test/p${i}${path}` });
  // Cinq personnes vues au même instant, une plus tôt ; la personne « fil » a six pages au même instant.
  const events = ['a', 'b', 'c', 'd', 'e'].map((u, i) => ({ ts, visitor: `v${i}`, user: `egal-${u}`, ua: BROWSER, t: 'pageview', u: 'https://demo.test/' }));
  events.push({ ts: ts - 60000, visitor: 'v9', user: 'avant', ua: BROWSER, t: 'pageview', u: 'https://demo.test/' });
  for (let i = 0; i < 6; i += 1) events.push(page('', i));
  const imported = await call('POST', `${API}/projects/${project.id}/import`, { cookie, body: { events } });
  assert.equal(imported.body.accepted, events.length);

  const read = async (path, key, limit) => {
    const seen = [];
    let cursor = null;
    for (let n = 0; n < 20; n += 1) {
      const res = await call('GET', `${API}/projects/${project.id}${path}?limit=${limit}${cursor ? `&cursor=${cursor}` : ''}`, { cookie });
      assert.equal(res.status, 200);
      assert.ok(res.body[key].length <= limit);
      seen.push(...res.body[key]);
      cursor = res.body.next_cursor;
      if (!cursor) return seen;
    }
    throw new Error('pagination sans fin');
  };
  const people = await read('/visitors', 'visitors', 2);
  assert.equal(people.length, 7);
  assert.equal(new Set(people.map((v) => v.id)).size, 7, 'aucune personne deux fois');
  assert.equal(people.at(-1).user, 'avant');
  const fil = people.find((v) => v.user === 'fil');
  const feed = await read(`/visitors/${fil.id}/events`, 'events', 4);
  assert.deepEqual(feed.map((e) => e.path).sort(), ['/p0', '/p1', '/p2', '/p3', '/p4', '/p5']);
  // Un curseur du fil n'ouvre pas la liste des personnes, ni l'inverse.
  const first = await call('GET', `${API}/projects/${project.id}/visitors/${fil.id}/events?limit=1`, { cookie });
  const wrong = await call('GET', `${API}/projects/${project.id}/visitors?cursor=${first.body.next_cursor}`, { cookie });
  assert.deepEqual([wrong.status, wrong.body.error.code], [400, 'bad_request']);
});

test('security.txt n\'est servi que si l\'exploitant donne un contact', async () => {
  // Le serveur de dev n'en donne pas : 404, sans contact inventé.
  const res = await fetch(`${BASE}/.well-known/security.txt`);
  assert.equal(res.status, 404);
  await res.arrayBuffer();
});
