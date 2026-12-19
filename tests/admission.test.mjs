// Admission (architecture § 5.2) : chaque route lit son corps borné avant de répondre. Un corps
// trop gros reçoit 413 `payload_too_large` lisible, jamais une connexion coupée (ECONNRESET) ; un
// corps trop lent reçoit 408 ; un refus prononcé avant la lecture (jeton absent) arrive aussi.
// Le budget plein (503) est éprouvé à part, en série (tests/serie/saturation.test.mjs).
import test from 'node:test';
import assert from 'node:assert/strict';
import http from 'node:http';
import { API, BASE, BROWSER, call, login, newProject } from './helpers.mjs';

const KIB = 1024;
const MIB = 1024 * KIB;

/** Envoie un corps de `size` octets et lit la réponse ; une connexion coupée fait échouer le test. */
async function send(path, size, { method = 'POST', type = 'text/plain', headers = {} } = {}) {
  const res = await fetch(`${BASE}${path}`, {
    method,
    headers: { 'content-type': type, 'user-agent': BROWSER, ...headers },
    body: Buffer.alloc(size, 0x61),
  });
  const text = await res.text();
  let body = null;
  try { body = JSON.parse(text); } catch { /* corps non JSON */ }
  return { status: res.status, headers: res.headers, body };
}

/** Corps envoyé en flux, sans Content-Length, par fragments de 16 Kio. */
async function streamed(path, size) {
  const chunk = Buffer.alloc(16 * KIB, 0x61);
  let sent = 0;
  const stream = new ReadableStream({
    pull(controller) {
      if (sent >= size) return controller.close();
      sent += chunk.length;
      controller.enqueue(chunk);
    },
  });
  const res = await fetch(`${BASE}${path}`, { method: 'POST', headers: { 'content-type': 'text/plain', 'user-agent': BROWSER }, body: stream, duplex: 'half' });
  return { status: res.status, body: await res.json().catch(() => null) };
}

const tooLarge = (r, where) => {
  assert.equal(r.status, 413, `${where} : ${r.status}`);
  assert.equal(r.body?.error?.code, 'payload_too_large', `${where} : ${JSON.stringify(r.body)}`);
};

test('un corps trop gros reçoit 413 lisible sur chaque route', async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  const i = await send('/i', 100 * KIB);
  tooLarge(i, '/i');
  assert.equal(i.headers.get('access-control-allow-origin'), '*', 'lisible par le navigateur');
  tooLarge(await send('/matomo.php', 100 * KIB, { type: 'application/x-www-form-urlencoded' }), '/matomo.php');
  tooLarge(await send('/index.php', 100 * KIB, { type: 'application/x-www-form-urlencoded' }), '/index.php');
  // `/r` vérifie le site avant de lire : un site qui n'enregistre pas répond 410 sans rien garder.
  assert.equal((await send(`/r?k=${p.public_key}&rid=0123456789abcdef0123456789abcdef`, 3 * MIB)).status, 410);
  assert.equal((await call('PATCH', `${API}/projects/${p.id}`, { cookie, body: { recording: { enabled: true } } })).status, 200);
  tooLarge(await send(`/r?k=${p.public_key}&rid=0123456789abcdef0123456789abcdef`, 3 * MIB), '/r');
  tooLarge(await send(`${API}/projects/${p.id}`, 100 * KIB, { method: 'PATCH', type: 'application/json', headers: { cookie } }), 'API');
  tooLarge(await send(`${API}/projects/${p.id}/import`, 9 * MIB, { type: 'application/json', headers: { cookie } }), 'import');
  tooLarge(await streamed('/i', 200 * KIB), '/i en flux');
  // Dans la limite, la route répond normalement.
  const small = await call('PATCH', `${API}/projects/${p.id}`, { cookie, body: { name: 'Admission' } });
  assert.equal(small.status, 200);
});

test('un refus prononcé avant la lecture du corps arrive au client', async () => {
  const p = await newProject(await login());
  // Sans session ni jeton : 401, après lecture à vide des 4 Mio envoyés.
  const r = await send(`${API}/projects/${p.id}/import`, 4 * MIB, { type: 'application/json' });
  assert.equal(r.status, 401);
  assert.equal(r.body?.error?.code, 'unauthorized');
});

test('un corps qui traîne reçoit 408 dans le délai de lecture', { timeout: 30000 }, async () => {
  const started = Date.now();
  const { status, body } = await new Promise((resolve, reject) => {
    const req = http.request(`${BASE}/i`, { method: 'POST', headers: { 'content-type': 'text/plain', 'content-length': 1000 } }, (res) => {
      let text = '';
      res.on('data', (d) => { text += d; });
      res.on('end', () => resolve({ status: res.statusCode, body: JSON.parse(text) }));
    });
    req.on('error', reject);
    req.write('{"k":"'); // la suite n'arrive jamais
  });
  assert.equal(status, 408);
  assert.equal(body.error.code, 'request_timeout');
  const elapsed = Date.now() - started;
  assert.ok(elapsed >= 9000 && elapsed < 20000, `${elapsed} ms`);
});

test('l\'import lit un JSON de forme inattendue comme 422, illisible comme 400, d\'un autre type comme 415', async () => {
  const cookie = await login();
  const p = await newProject(cookie);
  const post = (body, type = 'application/json') => fetch(`${BASE}${API}/projects/${p.id}/import`, { method: 'POST', headers: { cookie, 'content-type': type }, body })
    .then(async (res) => ({ status: res.status, body: await res.json() }));
  const shape = await post('{"evenements":[]}');
  assert.deepEqual([shape.status, shape.body.error.code], [422, 'invalid_body']);
  const broken = await post('{"events":[');
  assert.deepEqual([broken.status, broken.body.error.code], [400, 'bad_request']);
  const text = await post('{"events":[]}', 'text/plain');
  assert.deepEqual([text.status, text.body.error.code], [415, 'unsupported_media_type']);
  const empty = await post('{"events":[]}');
  assert.deepEqual([empty.status, empty.body], [200, { accepted: 0, rejected: 0, duplicates: 0 }]);
});
