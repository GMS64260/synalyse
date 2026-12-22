// Le traceur et le formulaire de refus, exécutés dans un navigateur factice : où le traceur envoie, ce
// qu'il écrit (rien sans accord), et jusqu'où porte un refus.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';

const read = (name) => readFile(new URL(`../tracker/${name}`, import.meta.url), 'utf8');
const source = await read('c.js');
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

/** Navigateur d'un visiteur : ses cookies, que les domaines partagent selon les règles du web, et un
 *  stockage local par adresse. `blocked` : ni l'un ni l'autre, comme un navigateur réglé pour les refuser. */
function browser({ blocked = false } = {}) {
  const jar = new Map();
  const storages = new Map();
  const covers = (domain, host) => host === domain || host.endsWith(`.${domain}`);
  const refuse = () => { throw new Error('SecurityError'); };

  /** Ouvre une page et y exécute les scripts nommés ; rend ses envois et sa case de refus. */
  function open(url, scripts, { navigator = {}, lang = 'fr' } = {}) {
    const location = new URL(url);
    const { hostname: host, origin } = location;
    if (!storages.has(origin)) storages.set(origin, new Map());
    const stored = storages.get(origin);
    const element = (tag) => ({
      tag, dataset: {}, children: [], listeners: {}, textContent: '',
      append(...items) { this.children.push(...items); }, appendChild(item) { this.children.push(item); },
      after(item) { document.shown = item; }, setAttribute() {},
      addEventListener(name, fn) { this.listeners[name] = fn; },
    });
    const sent = [];
    const script = Object.assign(element('script'), { getAttribute: (name) => (name === 'data-key' ? 'cle' : null), hasAttribute: () => false });
    const document = {
      currentScript: script, referrer: '', title: '', visibilityState: 'visible', readyState: 'complete', shown: null,
      documentElement: { lang }, body: { contains: (item) => item === script }, getElementById: () => null, createElement: element, addEventListener() {},
      get cookie() {
        if (blocked) refuse();
        return [...jar.values()].filter((c) => (c.wide ? covers(c.domain, host) : c.domain === host)).map((c) => `${c.name}=${c.value}`).join('; ');
      },
      set cookie(text) {
        if (blocked) refuse();
        const [pair, ...rest] = text.split('; ');
        const [name, value] = pair.split('=');
        const attributes = Object.fromEntries(rest.map((a) => a.split('=')));
        const wide = 'Domain' in attributes;
        const domain = attributes.Domain ?? host;
        // Un domaine d'un seul mot est celui d'un registre : le navigateur ne le confie à personne.
        if (!covers(domain, host) || (wide && !domain.includes('.'))) return;
        const key = `${name} ${domain} ${wide}`;
        if (attributes['Max-Age'] === '0') jar.delete(key); else jar.set(key, { name, value, domain, wide });
      },
    };
    const storage = { getItem: (k) => stored.get(k) ?? null, setItem: (k, v) => stored.set(k, String(v)), removeItem: (k) => stored.delete(k) };
    const window = { location, addEventListener() {}, get localStorage() { return blocked ? refuse() : storage; } };
    const context = {
      window, document, location, URL, history: {},
      navigator: { language: 'fr', sendBeacon: (_, body) => sent.push(JSON.parse(body).e[0].u), ...navigator },
    };
    for (const [name, code] of scripts) {
      script.src = `https://stats.test/${name}`;
      vm.runInNewContext(code, context);
    }
    const [, label, status] = document.shown?.children ?? [];
    const box = label?.children[0];
    return { sent, window, box, status, tick(checked) { box.checked = checked; box.listeners.change(); } };
  }
  return { open, jar };
}

const tracker = [['c.js', source]];
const form = [['refus.js', await read('refus.js')]];

test('un refus vaut pour tout le domaine, et se retire de même', () => {
  const visitor = browser();
  const counted = (host) => visitor.open(`https://${host}/`, tracker).sent.length === 1;
  const hosts = ['www.demo.test', 'demo.test', 'boutique.demo.test'];
  assert.deepEqual(hosts.map(counted), [true, true, true]);

  const page = visitor.open('https://www.demo.test/confidentialite', form);
  assert.equal(page.box.checked, false);
  page.tick(true);
  assert.deepEqual([page.box.checked, page.status.textContent], [true, '']);
  assert.deepEqual(hosts.map(counted), [false, false, false]);
  assert.equal(counted('autre.test'), true, 'un autre site n\'en sait rien');
  assert.equal(visitor.open('https://boutique.demo.test/confidentialite', form).box.checked, true);

  page.tick(false);
  assert.deepEqual(hosts.map(counted), [true, true, true]);
  assert.equal(visitor.jar.size, 0);
});

test('le bouton d\'un site fait la même chose que le formulaire', () => {
  const visitor = browser();
  const { window } = visitor.open('https://www.demo.test/', tracker);
  window.synalyse('optout');
  assert.equal(visitor.open('https://demo.test/', tracker).sent.length, 0);
  assert.equal(visitor.open('https://demo.test/confidentialite', form).box.checked, true);
  window.synalyse('optout', false);
  assert.equal(visitor.open('https://demo.test/', tracker).sent.length, 1);
  assert.equal(visitor.jar.size, 0);
});

test('un refus donné du temps de Matomo reste valable, et peut se retirer', () => {
  for (const [name, wide] of [['mtm_consent_removed', false], ['matomo_ignore', true]]) {
    const visitor = browser();
    visitor.jar.set(`${name} demo.test ${wide}`, { name, value: '1700000000000', domain: 'demo.test', wide });
    assert.equal(visitor.open('https://demo.test/', tracker).sent.length, 0, name);
    const page = visitor.open('https://demo.test/confidentialite', form);
    assert.equal(page.box.checked, true, name);
    page.tick(false);
    assert.equal(visitor.open('https://demo.test/', tracker).sent.length, 1, name);
  }
});

test('la case dit la vérité quand le navigateur ne garde rien, ou refuse déjà le suivi', () => {
  const page = browser({ blocked: true }).open('https://demo.test/confidentialite', form);
  page.tick(true);
  assert.equal(page.box.checked, false);
  assert.match(page.status.textContent, /n’a pas pu enregistrer/);
  const english = browser({ blocked: true }).open('https://demo.test/privacy', form, { lang: 'en-GB' });
  english.tick(true);
  assert.match(english.status.textContent, /could not save/);
  for (const navigator of [{ doNotTrack: '1' }, { globalPrivacyControl: true }]) {
    assert.match(browser().open('https://demo.test/confidentialite', form, { navigator }).status.textContent, /ne sont pas comptées/);
  }
});
