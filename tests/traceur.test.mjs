// Le traceur, exécuté dans un navigateur factice : où il envoie, et ce qu'il écrit (rien sans accord).
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';

const source = await readFile(new URL('../tracker/c.js', import.meta.url), 'utf8');
const settle = () => new Promise((resolve) => setImmediate(resolve));

/** Charge c.js comme le ferait une page, et garde ses envois, ses lectures et ses écritures. */
function load(src, { attributes = {}, recording = false, url = 'https://demo.test/tarifs?jeton=1' } = {}) {
  const sent = [];
  const fetched = [];
  const scripts = [];
  const stored = new Map();
  const listeners = {};
  const location = new URL(url);
  const window = {
    screen: { width: 1440 },
    crypto: { randomUUID: () => '00000000-0000-4000-8000-000000000001' },
    localStorage: { getItem: (k) => stored.get(k) ?? null, setItem: (k, v) => stored.set(k, String(v)), removeItem: (k) => stored.delete(k) },
    addEventListener: (name, fn) => { listeners[name] = fn; },
    fetch: async (address) => { fetched.push(address); return { json: async () => ({ record: recording }) }; },
  };
  const history = { pushState(_state, _title, next) { location.href = new URL(next, location.href).href; }, replaceState() {} };
  const document = {
    currentScript: { src, getAttribute: (name) => attributes[name] ?? null, hasAttribute: (name) => name in attributes },
    referrer: '', title: 'Tarifs', visibilityState: 'visible',
    addEventListener() {}, removeEventListener() {},
    createElement: () => ({}), head: { appendChild: (el) => scripts.push(el.src) },
  };
  const navigator = { language: 'fr-FR', sendBeacon: (address, body) => { sent.push({ address, body: JSON.parse(body) }); return true; } };
  vm.runInNewContext(source, { window, document, navigator, history, location, URL, fetch: window.fetch, encodeURIComponent });
  return { window, history, sent, fetched, scripts, stored };
}

test('les envois suivent l\'adresse du script, à la racine comme sous un préfixe', () => {
  const key = { 'data-key': 'cle' };
  for (const [src, expected] of [
    ['https://stats.test/c.js', 'https://stats.test/i'],
    ['https://stats.test/c.js?v=2', 'https://stats.test/i'],
    ['https://stats.test/mesure/c.js', 'https://stats.test/mesure/i'],
    ['https://stats.test:8443/a/b/c.js#x', 'https://stats.test:8443/a/b/i'],
  ]) {
    assert.deepEqual(load(src, { attributes: key }).sent.map((s) => s.address), [expected], src);
  }
  const explicit = load('https://cdn.test/c.js', { attributes: { ...key, 'data-api': 'https://stats.test/i' } });
  assert.deepEqual(explicit.sent.map((s) => s.address), ['https://stats.test/i']);
  assert.equal(load('https://stats.test/c.js').sent.length, 0, 'sans clé, rien');
});

test('sans accord, la page est mesurée et rien n\'est écrit ni demandé d\'autre', async () => {
  const page = load('https://stats.test/mesure/c.js', { attributes: { 'data-key': 'cle' }, recording: true });
  await settle();
  assert.equal(page.sent.length, 1);
  assert.deepEqual(page.sent[0].body, {
    k: 'cle', sw: 1440, l: 'fr-FR', e: [{ t: 'pageview', u: 'https://demo.test/tarifs?jeton=1', ti: 'Tarifs' }],
  });
  assert.equal(page.stored.size, 0);
  assert.deepEqual([page.fetched, page.scripts], [[], []]);
});

test('avec accord, l\'enregistreur se charge depuis le même dossier', async () => {
  const page = load('https://stats.test/mesure/c.js', { attributes: { 'data-key': 'clé 1' }, recording: true });
  page.window.synalyse('consent', true);
  await settle();
  await settle();
  assert.deepEqual(page.fetched, [`https://stats.test/mesure/r/config?k=${encodeURIComponent('clé 1')}`]);
  assert.deepEqual(page.scripts, ['https://stats.test/mesure/r.js']);
  assert.equal(page.window.synalyse.rec.url, 'https://stats.test/mesure/r');
  assert.equal(page.stored.get('synalyse_id'), '00000000-0000-4000-8000-000000000001');
  page.window.synalyse('consent', false);
  assert.equal(page.stored.size, 0, 'le retrait efface l\'identifiant');
});

test('une application à page unique envoie une page vue par adresse, avec la précédente comme référent', () => {
  const page = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle' }, url: 'https://demo.test/a' });
  page.history.pushState(null, '', '/b');
  page.history.pushState(null, '', '/b');
  assert.deepEqual(page.sent.map((s) => [s.body.e[0].u, s.body.e[0].r]), [
    ['https://demo.test/a', undefined],
    ['https://demo.test/b', 'https://demo.test/a'],
  ]);
  const manual = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle', 'data-manual': '' } });
  assert.equal(manual.sent.length, 0, 'data-manual : le site décide quand envoyer');
  manual.window.synalyse('event', 'Inscription', { offre: 'pro' });
  assert.deepEqual(manual.sent[0].body.e, [{ t: 'event', n: 'Inscription', u: 'https://demo.test/tarifs?jeton=1', ti: 'Tarifs', p: { offre: 'pro' } }]);
});
