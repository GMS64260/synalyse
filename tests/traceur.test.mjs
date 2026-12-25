// Le traceur et le formulaire de refus, exécutés dans un navigateur factice : où le traceur envoie, ce
// qu'il écrit (rien sans accord), et jusqu'où porte un refus.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import vm from 'node:vm';

const read = (name) => readFile(new URL(`../tracker/${name}`, import.meta.url), 'utf8');
const source = await read('c.js');
/** Fin du tour : ce que la page a demandé part alors, en une requête. */
const settle = () => new Promise((resolve) => setImmediate(resolve));

/** Charge c.js comme le ferait une page, et garde ses envois, ses lectures et ses écritures. */
function load(src, { attributes = {}, recording = false, url = 'https://demo.test/tarifs?jeton=1', queue } = {}) {
  const sent = [];
  const fetched = [];
  const scripts = [];
  const stored = new Map();
  const listeners = {};
  const location = new URL(url);
  const emit = (event) => listeners[event.type]?.forEach((fn) => fn(event));
  const window = {
    screen: { width: 1440 }, synalyse: queue && { q: queue },
    crypto: { randomUUID: () => '00000000-0000-4000-8000-000000000001' },
    localStorage: { getItem: (k) => stored.get(k) ?? null, setItem: (k, v) => stored.set(k, String(v)), removeItem: (k) => stored.delete(k) },
    addEventListener: (name, fn) => { (listeners[name] ??= []).push(fn); }, dispatchEvent: emit, location,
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
  vm.runInNewContext(source, { window, document, navigator, history, location, URL, Event, fetch: window.fetch, encodeURIComponent, Blob });
  return { window, history, sent, fetched, scripts, stored };
}

test('les envois suivent l\'adresse du script, à la racine comme sous un préfixe', async () => {
  const key = { 'data-key': 'cle' };
  const addresses = async (...args) => {
    const page = load(...args);
    await settle();
    return page.sent.map((s) => s.address);
  };
  for (const [src, expected] of [
    ['https://stats.test/c.js', 'https://stats.test/i'],
    ['https://stats.test/c.js?v=2', 'https://stats.test/i'],
    ['https://stats.test/mesure/c.js', 'https://stats.test/mesure/i'],
    ['https://stats.test:8443/a/b/c.js#x', 'https://stats.test:8443/a/b/i'],
  ]) {
    assert.deepEqual(await addresses(src, { attributes: key }), [expected], src);
  }
  assert.deepEqual(await addresses('https://cdn.test/c.js', { attributes: { ...key, 'data-api': 'https://stats.test/i' } }), ['https://stats.test/i']);
  assert.deepEqual(await addresses('https://stats.test/c.js'), [], 'sans clé, rien');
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

test('une application à page unique envoie une page vue par adresse, avec la précédente comme référent', async () => {
  const page = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle' }, url: 'https://demo.test/a' });
  page.history.pushState(null, '', '/b');
  page.history.pushState(null, '', '/b');
  await settle();
  assert.equal(page.sent.length, 1, 'un tour, un envoi');
  assert.deepEqual(page.sent[0].body.e.map((e) => [e.u, e.r]), [
    ['https://demo.test/a', undefined],
    ['https://demo.test/b', 'https://demo.test/a'],
  ]);
  for (let n = 0; n < 45; n += 1) page.history.pushState(null, '', `/p${n}`);
  await settle();
  assert.deepEqual(page.sent.slice(1).map((s) => s.body.e.length), [20, 20, 5], 'un envoi reste court');
  const manual = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle', 'data-manual': '' } });
  await settle();
  assert.equal(manual.sent.length, 0, 'data-manual : le site décide quand envoyer');
  manual.window.synalyse('event', 'Inscription', { offre: 'pro' });
  await settle();
  assert.deepEqual(manual.sent[0].body.e, [{ t: 'event', n: 'Inscription', u: 'https://demo.test/tarifs?jeton=1', ti: 'Tarifs', p: { offre: 'pro' } }]);
  manual.window.synalyse('page');
  manual.history.pushState(null, '', '/fiche');
  manual.history.pushState(null, '', '/tarifs');
  manual.window.synalyse('page');
  await settle();
  assert.deepEqual(manual.sent[1].body.e.map((e) => new URL(e.u).pathname), ['/tarifs', '/tarifs'], 'retour d\'une page non comptée');
});

/** Une page chargée, et ce qu'elle dit de la personne depuis la fois d'avant : événements, identifiant, puis ce qui change. */
async function visit(attributes = {}) {
  const page = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle', ...attributes } });
  const said = async () => {
    await settle();
    return page.sent.splice(0).map(({ body }) => {
      const change = Object.fromEntries(['tr', 'to', 'tu', 'pd'].filter((name) => name in body).map((name) => [name, body[name]]));
      return [body.e.map((e) => e.n ?? e.t).join(' '), body.d, change];
    });
  };
  assert.deepEqual(await said(), attributes['data-manual'] === undefined ? [['pageview', undefined, {}]] : []);
  return { ...page, said, synalyse: page.window.synalyse };
}
const CONSENT = '00000000-0000-4000-8000-000000000001';

test('une propriété qui ne s\'écrit pas en JSON est ignorée, sans rien casser ni rien perdre d\'autre', async () => {
  const { synalyse, said, history } = await visit();
  const user = {};
  user.self = user;
  synalyse('identify', '42', { offre: 'pro' });
  synalyse('event', 'Achat', { total: 10n });
  synalyse('event', '$achat', { total: 1 });
  synalyse('event');
  assert.deepEqual(await said(), [['Achat', 'u:42', { tr: { offre: 'pro' } }]]);
  synalyse('set', user);
  synalyse('identify', '42', user);
  history.pushState(null, '', '/suite');
  assert.deepEqual(await said(), [['pageview', 'u:42', {}]]);
});

test('une valeur illisible, un emoji coupé ou un envoi trop lourd ne perdent qu\'eux-mêmes', async () => {
  const { synalyse, said, sent, history } = await visit();
  synalyse('identify', '42', { offre: 'pro', total: 10n, prenom: 'Zoé \u{1f600}'.slice(0, 5), adresse: { ville: 'Pau' }, note: 'n'.repeat(5000) });
  synalyse('event', 'Achat', { n: 3, total: 10n, chemin: 'C:\\ud83d' });
  await settle();
  const [{ body }] = sent.splice(0);
  assert.deepEqual([body.tr.offre, body.tr.prenom, body.tr.note.length], ['pro', 'Zoé \ufffd', 1024]);
  assert.deepEqual(Object.keys(body.tr), ['offre', 'prenom', 'note'], 'une fiche ne tient que des valeurs simples');
  assert.deepEqual(body.e[0].p, { n: 3, chemin: 'C:\\ud83d' }, 'une barre oblique inverse n\'est pas un emoji');

  // Ni le navigateur ni le serveur ne laissent passer plus de 64 Kio d'un coup. Un texte se coupe où le serveur le couperait.
  const long = (n) => Object.fromEntries(Array.from({ length: n }, (_, i) => [`t${i}`, '\u{1f600}'.repeat(1500)]));
  history.pushState(null, '', '/liste');
  for (let i = 0; i < 12; i += 1) {
    synalyse('event', `Fiche ${i}`, { ...long(4), pile: ['x'.repeat(31_000)] });
    synalyse('set', { etape: i, ...Object.fromEntries(Array.from({ length: 5 }, (_, j) => [`note ${i % 2} ${j}`, 'é'.repeat(2000)])) });
  }
  synalyse('event', 'Trop lourde', long(20));
  await settle();
  const bodies = sent.splice(0).map((one) => one.body);
  assert.ok(bodies.every((one) => Buffer.byteLength(JSON.stringify(one)) < 65_536));
  const events = bodies.flatMap((one) => one.e).filter((e) => e.t !== 'person');
  assert.deepEqual(events.map((e) => e.n ?? e.t), ['pageview', ...Array.from({ length: 12 }, (_, i) => `Fiche ${i}`), 'Trop lourde']);
  assert.deepEqual([events[12].p.t0, events[12].p.pile[0].length, events[13].p], ['\u{1f600}'.repeat(1024), 1024, undefined]);
  const told = bodies.flatMap((one) => Object.entries(one.tr ?? {}));
  assert.deepEqual([told.length, new Set(told.map(([name]) => name)).size, Object.fromEntries(told).etape], [11, 11, 11]);
  assert.deepEqual(await said(), []);
});

test('un tour coupé en plusieurs envois ne dit la personne qu\'une fois, à la fin', async () => {
  const { synalyse, sent } = await visit();
  synalyse('consent', true);
  await settle();
  sent.length = 0;
  synalyse('identify', '42', { offre: 'pro' });
  for (let i = 0; i < 45; i += 1) {
    synalyse('set', { etape: i });
    synalyse('event', 'Clic', { i });
  }
  await settle();
  const bodies = sent.map((one) => one.body);
  assert.deepEqual(bodies.map((one) => one.e.length), [20, 20, 5]);
  assert.deepEqual(bodies.map((one) => one.d), ['u:42', 'u:42', 'u:42']);
  assert.deepEqual(bodies.map((one) => [one.tr, one.pd]), [[undefined, undefined], [undefined, undefined], [{ offre: 'pro', etape: 44 }, '00000000-0000-4000-8000-000000000001']]);
  assert.deepEqual(bodies.flatMap((one) => one.e.map((e) => e.p.i)), Array.from({ length: 45 }, (_, i) => i));
});

test('un objet qui dit lui-même comment s\'écrire est cru', async () => {
  const { synalyse, said, sent } = await visit();
  class Client {
    #offre = 'pro';
    jeton = 'secret';
    toJSON() { return { offre: this.#offre }; }
  }
  synalyse('identify', '42', new Client());
  assert.deepEqual(await said(), [['person', 'u:42', { tr: { offre: 'pro' } }]]);
  sent.length = 0;
  synalyse('event', 'Achat', new Client());
  synalyse('event', 'Date', new Date(0));
  synalyse('event', 'Casse', { toJSON() { throw new Error('non'); }, jeton: 'secret' });
  await settle();
  assert.deepEqual(sent.flatMap((one) => one.body.e.map((e) => e.p)), [{ offre: 'pro' }, undefined, undefined]);
});

test('ce qu\'une action dit de la personne prend sa place parmi les autres changements', async () => {
  const { synalyse, said } = await visit();
  synalyse('event', 'Anonyme', { $set: { offre: 'essai' }, n: 1 });
  assert.deepEqual(await said(), [['Anonyme', undefined, {}]]);
  synalyse('identify', '42');
  synalyse('event', 'Essai', { $set: { offre: 'essai', reste: 1 }, $set_once: { source: 'salon' }, $unset: ['ville'], n: 1 });
  synalyse('set', { offre: 'pro' });
  synalyse('unset', 'reste');
  synalyse('event', 'Fin', { $unset: { source: '', age: '' } });
  assert.deepEqual(await said(), [['Essai Fin', 'u:42', { tr: { offre: 'pro' }, tu: ['ville', 'reste', 'source', 'age'] }]]);
});

test('une action suivie du retrait de son cadre part quand même', async () => {
  const { synalyse, sent, window } = await visit();
  synalyse('event', 'Ferme');
  window.dispatchEvent({ type: 'pagehide' });
  assert.deepEqual(sent.map(({ body }) => body.e.map((e) => e.n)), [['Ferme']], 'sans attendre la fin du tour');
});

test('une connexion dit qui était là avant, une seule fois, et jamais d\'un utilisateur à l\'autre', async () => {
  const { synalyse, said } = await visit();
  synalyse('identify', 'marie');
  assert.deepEqual(await said(), [], 'un anonyme n\'a rien à réunir');
  synalyse('consent', false);
  synalyse('consent', true);
  synalyse('identify', 'marie');
  synalyse('identify', 'marie');
  synalyse('identify', 'luc');
  assert.deepEqual(await said(), [['person', 'u:marie', { pd: CONSENT }]]);
});

test('ce qui a eu lieu avant une connexion ou un choix part sous le nom d\'avant', async () => {
  const { synalyse, said } = await visit();
  synalyse('event', 'Anonyme');
  synalyse('consent', true);
  synalyse('set', { source: 'salon' });
  synalyse('identify', 'marie', { offre: 'pro' });
  synalyse('event', 'Connexion');
  synalyse('consent', false);
  synalyse('event', 'Sans accord');
  assert.deepEqual(await said(), [
    ['Anonyme', undefined, {}],
    ['person', CONSENT, { tr: { source: 'salon' } }],
    ['Connexion', 'u:marie', { tr: { offre: 'pro' }, pd: CONSENT }],
    ['Sans accord', undefined, {}],
  ]);
});

test('les propriétés d\'une personne se posent, se complètent et se retirent ; rien pour un anonyme', async () => {
  const { synalyse, said } = await visit();
  synalyse('set', { offre: 'pro' });
  synalyse('setOnce', { source: 'salon' });
  synalyse('unset', 'offre');
  assert.deepEqual(await said(), [], 'un visiteur que rien ne reconnaît n\'a pas de fiche');

  const given = { offre: 'pro', ville: 'Pau' };
  synalyse('identify', '42', given);
  assert.deepEqual(await said(), [['person', 'u:42', { tr: given }]], 'la page vue est déjà partie : elles ne l\'attendent pas');
  synalyse('set', { taille: 12 });
  synalyse('setOnce', { source: 'salon', taille: 13 });
  synalyse('unset', ['ville', 'constructor']);
  synalyse('unset');
  synalyse('set', 'offre');
  synalyse('event', 'Achat');
  assert.deepEqual(await said(), [['Achat', 'u:42', { tr: { taille: 12 }, to: { source: 'salon' }, tu: ['ville', 'constructor'] }]]);
  synalyse('event', 'Achat');
  assert.deepEqual(await said(), [['Achat', 'u:42', {}]], 'elles partent une fois : la fiche les garde');
  assert.deepEqual(given, { offre: 'pro', ville: 'Pau' }, 'l\'objet du site n\'est pas changé');
});

test('des changements du même instant partent ensemble : le dernier l\'emporte', async () => {
  const { synalyse, said } = await visit();
  synalyse('identify', '42', { offre: 'essai' });
  synalyse('identify', '42');
  synalyse('identify', '42', { ville: 'Pau' });
  synalyse('set', { offre: 'pro', taille: 1 });
  synalyse('unset', 'taille');
  synalyse('setOnce', { taille: 2 });
  synalyse('unset', 'ville');
  assert.deepEqual(await said(), [['person', 'u:42', { tr: { offre: 'pro', taille: 2 }, tu: ['ville'] }]]);
  // Au-delà de trente noms, le serveur ne lirait pas la suite.
  synalyse('set', Object.fromEntries(Array.from({ length: 70 }, (_, i) => [`p${i}`, i])));
  assert.deepEqual((await said()).map(([, , { tr }]) => Object.keys(tr).length), [30, 30, 10]);
  // La suite est à qui était là, même si un autre se connecte aussitôt.
  synalyse('set', Object.fromEntries(Array.from({ length: 40 }, (_, i) => [`p${i}`, i])));
  synalyse('set', { p0: 'dernier', ['n'.repeat(9000)]: 1 });
  synalyse('identify', '43');
  assert.deepEqual((await said()).map(([, who, { tr }]) => [who, tr && Object.keys(tr).length, tr?.p0]), [['u:42', 30, undefined], ['u:42', 10, 'dernier']]);
});

test('avant la page vue, les propriétés l\'attendent ; avec data-manual, elles n\'attendent rien', async () => {
  const early = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle' }, queue: [['identify', '42', { offre: 'pro' }]] });
  await settle();
  assert.deepEqual(early.sent.map(({ body }) => [body.e.map((e) => e.t), body.tr]), [[['pageview'], { offre: 'pro' }]]);
  const manual = await visit({ 'data-manual': '' });
  manual.synalyse('identify', '42', { offre: 'pro' });
  assert.deepEqual(await manual.said(), [['person', 'u:42', { tr: { offre: 'pro' } }]]);
});

test('un refus retient ce qui décrit la personne, et un autre onglet qui change d\'utilisateur l\'oublie', async () => {
  const { synalyse, said, window, history } = await visit();
  synalyse('identify', 'alice');
  synalyse('optout');
  synalyse('set', { nom: 'Alice' });
  synalyse('event', 'Refusé');
  assert.deepEqual(await said(), []);
  synalyse('optout', false);
  history.pushState(null, '', '/suite');
  assert.deepEqual(await said(), [['pageview', 'u:alice', { tr: { nom: 'Alice' } }]]);
  synalyse('optout');
  synalyse('set', { nom: 'Alice B.' });
  await said();
  synalyse('optout', false);
  window.dispatchEvent({ type: 'storage', key: 'synalyse_id', newValue: 'u:bruno' });
  history.pushState(null, '', '/fin');
  assert.deepEqual(await said(), [['pageview', 'u:bruno', {}]]);
});

test('les scripts servis tiennent sur des lignes entières : ni texte ni commentaire à cheval sur deux', async () => {
  // Le serveur en retire les lignes de commentaire et les retraits (`light`, src/main.rs).
  for (const name of ['c.js', 'refus.js', 'r.js', 'matomo.js']) {
    const code = await read(name);
    const lines = code.split('\n').map((line) => line.trim());
    assert.ok(!lines.some((line) => line.startsWith('/*') && !line.endsWith('*/')), name);
    assert.ok(!lines.some((line) => !line.startsWith('//') && (line.endsWith('\\') || line.includes('`'))), name);
  }
});

/** Navigateur d'un visiteur : ses cookies, que les domaines partagent selon les règles du web, et un
 *  stockage local par adresse, dont les autres pages ouvertes de cette adresse sont prévenues. `blocked` : ni
 *  l'un ni l'autre, comme un navigateur réglé pour les refuser ; `cookies` à faux : le stockage local seul. */
function browser({ blocked = false, cookies = true } = {}) {
  const jar = new Map();
  const origins = new Map();
  const covers = (domain, host) => host === domain || host.endsWith(`.${domain}`);
  const refuse = () => { throw new Error('SecurityError'); };

  /** Ouvre une page et y exécute les scripts nommés ; rend ses envois et ses cases de refus. */
  function open(url, scripts, { navigator = {}, lang = 'fr', referrer = '', queue } = {}) {
    const location = new URL(url);
    const { hostname: host, origin, protocol } = location;
    if (!origins.has(origin)) origins.set(origin, { stored: new Map(), pages: [] });
    const { stored, pages } = origins.get(origin);
    const listeners = {};
    const emit = (event) => listeners[event.type]?.forEach((fn) => fn(event));
    pages.push(emit);
    const tell = (key, newValue) => pages.filter((page) => page !== emit).forEach((page) => page({ type: 'storage', key, newValue }));
    const element = (tag) => ({
      tag, dataset: {}, children: [], listeners: {}, textContent: '',
      append(...items) { this.children.push(...items); }, appendChild(item) { this.children.push(item); },
      after(item) { shown.push(item); }, setAttribute() {},
      addEventListener(name, fn) { this.listeners[name] = fn; },
    });
    const [sent, shown] = [[], []];
    const script = Object.assign(element('script'), { getAttribute: (name) => (name === 'data-key' ? 'cle' : null), hasAttribute: () => false });
    const document = {
      currentScript: script, referrer, title: '', visibilityState: 'visible', readyState: 'complete',
      documentElement: { lang }, body: { contains: (item) => item === script }, getElementById: () => null, createElement: element, addEventListener() {},
      get cookie() {
        if (blocked) refuse();
        return [...jar.values()].filter((c) => (c.wide ? covers(c.domain, host) : c.domain === host) && (!c.secure || protocol === 'https:'))
          .map((c) => `${c.name}=${c.value}`).join('; ');
      },
      set cookie(text) {
        if (blocked) refuse();
        if (!cookies) return;
        const [pair, ...rest] = text.split('; ');
        const [name, value] = pair.split('=');
        const attributes = Object.fromEntries(rest.map((a) => a.split('=')));
        const [wide, secure] = ['Domain' in attributes, 'Secure' in attributes];
        const domain = attributes.Domain ?? host;
        // Un domaine d'un seul mot est celui d'un registre : le navigateur ne le confie à personne.
        if (!covers(domain, host) || (wide && !domain.includes('.'))) return;
        const key = `${name} ${domain} ${wide}`;
        if (attributes['Max-Age'] === '0') jar.delete(key); else jar.set(key, { name, value, domain, wide, secure });
      },
    };
    const storage = {
      getItem: (k) => stored.get(k) ?? null, setItem: (k, v) => { stored.set(k, String(v)); tell(k, String(v)); },
      removeItem: (k) => { if (stored.delete(k)) tell(k, null); },
    };
    const window = {
      location, screen: {}, _paq: queue, addEventListener: (name, fn) => { (listeners[name] ??= []).push(fn); }, dispatchEvent: emit,
      get localStorage() { return blocked ? refuse() : storage; },
    };
    // c.js envoie du JSON, matomo.js un formulaire : l'adresse de la page dans les deux cas.
    const beacon = (_, body) => sent.push(body.startsWith('{') ? JSON.parse(body).e[0].u : Object.fromEntries(new URLSearchParams(body)));
    const context = { window, document, location, URL, URLSearchParams, Event, Blob, history: {}, navigator: { language: 'fr', sendBeacon: beacon, ...navigator },
      // La fin du tour vient aussitôt : ces essais ne regardent que ce qui part, et si cela part.
      Promise: { resolve: () => ({ then: (fn) => fn() }) } };
    for (const [name, code] of scripts) {
      script.src = `https://stats.test/${name}`;
      vm.runInNewContext(code, context);
    }
    const boxes = shown.map((root) => root.children[1].children[0]);
    const [box] = boxes;
    return { sent, window, boxes, box, status: shown[0]?.children[2], emit, tick(checked) { box.checked = checked; box.listeners.change(); } };
  }
  return { open, jar };
}

const tracker = [['c.js', source]];
const form = [['refus.js', await read('refus.js')]];
const bridge = [['matomo.js', await read('matomo.js')]];

test('le refus se lit et s\'écrit de la même façon dans les trois scripts', () => {
  const blocks = [tracker, form, bridge].map(([[name, code]]) => {
    const block = code.match(/^ {2}\/\/ ——— Refus du visiteur.*?^ {2}\/\/ ——— Fin du refus ———$/ms)?.[0];
    assert.ok(block, name);
    return block;
  });
  assert.equal(new Set(blocks).size, 1);
});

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

  // Retiré depuis un autre sous-domaine, il l'est aussi là où il avait été donné.
  page.tick(true);
  visitor.open('https://boutique.demo.test/confidentialite', form).tick(false);
  assert.deepEqual(hosts.map(counted), [true, true, true]);
  assert.equal(visitor.open('https://www.demo.test/confidentialite', form).box.checked, false);

  // Donné en https, il vaut pour les pages que le site sert encore en http.
  page.tick(true);
  assert.equal(visitor.open('http://boutique.demo.test/', tracker).sent.length, 0);
});

test('un nouveau refus s\'étend au domaine, même si une adresse en portait déjà un', () => {
  const visitor = browser();
  const old = { name: 'mtm_consent_removed', value: '1700000000000', domain: 'www.demo.test', wide: false };
  visitor.jar.set('ancien', old);
  const counted = (host) => visitor.open(`https://${host}/`, tracker).sent.length === 1;
  assert.deepEqual(['www.demo.test', 'boutique.demo.test'].map(counted), [false, true]);
  visitor.open('https://www.demo.test/', tracker).window.synalyse('optout');
  assert.deepEqual(['www.demo.test', 'boutique.demo.test'].map(counted), [false, false]);
  assert.equal(visitor.jar.get('ancien'), old, 'un cookie posé par le serveur du site reste en place');
});

test('chaque case ouverte montre le refus tel qu\'il est', () => {
  const visitor = browser();
  const page = visitor.open('https://demo.test/confidentialite', [...tracker, ...form, ...form]);
  const other = visitor.open('https://demo.test/mentions', form);
  const checked = () => [...page.boxes, other.box].map((box) => box.checked);
  page.tick(true);
  assert.deepEqual(checked(), [true, true, true]);
  page.window.synalyse('optout', false);
  assert.deepEqual(checked(), [false, false, false]);
  // Au retour sur la page, le navigateur recoche la case comme il l'avait laissée.
  other.box.checked = true;
  other.emit({ type: 'pageshow' });
  assert.equal(other.box.checked, false);
  // Le stockage local ne prévient pas un onglet d'un autre sous-domaine : sa case se relit quand on y revient.
  const elsewhere = visitor.open('https://boutique.demo.test/confidentialite', form);
  page.tick(true);
  assert.equal(elsewhere.box.checked, false);
  elsewhere.emit({ type: 'visibilitychange' });
  assert.equal(elsewhere.box.checked, true);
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
  const local = browser({ cookies: false });
  const here = local.open('https://www.demo.test/confidentialite', form);
  here.tick(true);
  assert.deepEqual([here.box.checked, here.status.textContent], [true, ' Votre navigateur n’a pas pu enregistrer ce choix.']);
  assert.deepEqual(['www.demo.test', 'demo.test'].map((host) => local.open(`https://${host}/`, tracker).sent.length), [0, 1]);
  here.tick(false);
  assert.deepEqual([here.box.checked, here.status.textContent], [false, '']);
  for (const navigator of [{ doNotTrack: '1' }, { globalPrivacyControl: true }]) {
    assert.match(browser().open('https://demo.test/confidentialite', form, { navigator }).status.textContent, /ne sont pas comptées/);
  }
});

test('un bouton de refus fait avec les commandes de Matomo garde son effet', () => {
  const visitor = browser();
  const state = [];
  // Une case faite sur mesure lit son état dans une fonction confiée au traceur.
  const read = [function () { state.push(this.isUserOptedOut()); }];
  const page = visitor.open('https://www.demo.test/', bridge, { queue: [['trackPageView'], read, ['setSiteId', 4]] });
  assert.equal(page.sent.length, 1);
  for (const [refuse, accept] of [['optUserOut', 'forgetUserOptOut'], ['forgetConsentGiven', 'rememberConsentGiven']]) {
    page.window._paq.push([refuse], read);
    assert.equal(visitor.open('https://boutique.demo.test/', tracker).sent.length, 0, refuse);
    assert.equal(visitor.open('https://demo.test/', form).box.checked, true, refuse);
    page.window._paq.push([accept], read);
    assert.equal(visitor.open('https://boutique.demo.test/', tracker).sent.length, 1, accept);
  }
  assert.deepEqual(state, [false, true, false, true, false]);
});

test('un site qui demande l\'accord avant de mesurer attend toujours sa réponse', () => {
  const visitor = browser();
  const queue = () => [['setSiteId', 4], ['trackPageView', 'Accueil'], ['requireConsent']];
  const open = () => visitor.open('https://demo.test/', bridge, { queue: queue() });
  const page = open();
  page.window._paq.push(['trackEvent', 'Clic', 'Devis']);
  assert.equal(page.sent.length, 0);
  page.window._paq.push(['setConsentGiven']);
  assert.deepEqual(page.sent.map((hit) => hit.e_a ?? hit.action_name), ['Devis', 'Accueil'].reverse());
  assert.equal(open().sent.length, 0, 'un accord pour cette page seulement');
  open().window._paq.push(['rememberConsentGiven']);
  assert.equal(open().sent.length, 1, 'un accord à retenir');
});

test('un bandeau qui redit le choix du visiteur à chaque page n\'efface pas son refus, et ne l\'invente pas', () => {
  const visitor = browser();
  // À chaque page, le bandeau dit au traceur s'il connaît un accord, comme la documentation de Matomo le montre.
  const open = (known) => visitor.open('https://www.demo.test/', bridge, { queue: [['requireConsent'], ['setSiteId', 4], ['trackPageView'], known] });
  const elsewhere = () => visitor.open('https://boutique.demo.test/', tracker).sent.length;
  const box = () => visitor.open('https://demo.test/confidentialite', form);

  // Une première visite, aucun choix : rien ne part. Puis le visiteur accepte.
  const first = open(['forgetConsentGiven']);
  assert.deepEqual([first.sent.length, elsewhere(), box().box.checked], [0, 0, true]);
  first.window._paq.push(['setConsentGiven'], ['trackEvent', 'Bandeau', 'Accepter']);
  assert.deepEqual(first.sent.map((hit) => hit.e_a ?? 'arrivée'), ['arrivée', 'Accepter']);
  assert.deepEqual([open(['setConsentGiven']).sent.length, elsewhere(), box().box.checked], [1, 1, false]);

  // Il s'oppose par la case : ni l'accord répété, ni son absence, ne lève ce refus.
  box().tick(true);
  for (const known of [['setConsentGiven'], ['rememberConsentGiven'], ['forgetConsentGiven'], ['setConsentGiven']]) {
    assert.deepEqual([open(known).sent.length, open(known).sent.length, elsewhere(), box().box.checked], [0, 0, 0, true], known[0]);
  }
  box().tick(false);
  assert.deepEqual([open(['setConsentGiven']).sent.length, elsewhere()], [1, 1]);
});

test('un site qui attend l\'accord sait qu\'il manque, et sa case le donne', () => {
  const visitor = browser();
  const seen = [];
  const read = [function () { seen.push([this.isUserOptedOut(), this.hasRememberedConsent()]); }];
  const page = visitor.open('https://demo.test/', bridge, { queue: [['requireConsent'], ['setSiteId', 4], ['trackPageView'], read] });
  page.window._paq.push(['forgetUserOptOut'], read, ['rememberConsentGiven'], read, ['forgetConsentGiven'], read);
  assert.deepEqual(seen, [[true, false], [false, false], [false, true], [true, false]]);
  assert.equal(page.sent.length, 1);
});

test('le référent choisi par le site remplace celui du navigateur, et une commande fautive ne casse rien', () => {
  const open = (...queue) => browser().open('https://demo.test/a', bridge, { referrer: 'https://autre.test/x', queue: [['setSiteId', 4], ...queue, ['trackPageView']] }).sent.map((hit) => hit.urlref);
  assert.deepEqual(open(), ['https://autre.test/x']);
  assert.deepEqual(open(['setReferrerUrl', '']), ['']);
  assert.deepEqual(open(['setReferrerUrl', 'https://demo.test/entree']), ['https://demo.test/entree']);
  assert.deepEqual(open(['setCustomUrl', 'https://'], ['commandeInconnue'], [function () { this.getVisitorId(); }]), ['https://autre.test/x']);
});

test('les groupes suivent chaque envoi, et ne s\'écrivent que pour un visiteur reconnu', async () => {
  const page = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle' } });
  const { synalyse } = page.window;
  synalyse('event', 'Avant');
  synalyse('group', 'entreprise', 42, { name: 'Acme', postes: 3, liste: [1] });
  synalyse('event', 'Après');
  await settle();
  assert.deepEqual(page.sent.map(({ body }) => [body.g, body.gs, body.e.map((one) => one.n ?? one.t)]), [
    [undefined, undefined, ['pageview', 'Avant']], [{ entreprise: '42' }, { entreprise: { name: 'Acme', postes: 3 } }, ['Après']],
  ], 'ce qui a eu lieu avant reste sans groupe');
  assert.equal(page.stored.size, 0, 'un anonyme : rien au navigateur');

  synalyse('identify', '7');
  assert.equal(page.stored.get('synalyse_groups'), '{"entreprise":"42"}', 'le groupe déjà dit suit la connexion');
  synalyse('group', 'club', 'judo');
  synalyse('group', 'entreprise', '');
  synalyse('event', 'Ensuite');
  await settle();
  assert.deepEqual(page.sent.at(-1).body.g, { club: 'judo' });
  synalyse('identify', '8');
  synalyse('event', 'Un autre');
  await settle();
  assert.equal(page.sent.at(-1).body.g, undefined, 'un autre utilisateur n\'hérite de rien');
  synalyse('group', 'club', 'judo');
  synalyse('consent', false);
  assert.equal(page.stored.size, 0, 'l\'accord retiré les efface');
});

test('deux onglets ouverts sur deux entreprises ne se mélangent pas', async () => {
  const page = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle' } });
  const { synalyse, dispatchEvent } = page.window;
  // Ce que fait un autre onglet du même navigateur.
  const elsewhere = (key, value) => {
    if (value === null) page.stored.delete(key); else page.stored.set(key, value);
    dispatchEvent({ type: 'storage', key, newValue: value });
  };
  const seen = async () => { synalyse('event', 'Suite'); await settle(); return page.sent.at(-1).body.g; };
  synalyse('identify', '7');
  synalyse('group', 'entreprise', 'acme');
  elsewhere('synalyse_groups', '{"entreprise":"brio","club":"judo"}');
  assert.deepEqual(await seen(), { entreprise: 'acme', club: 'judo' }, 'ce que la page a dit reste, le reste suit');
  synalyse('group', 'club', null);
  assert.equal(page.stored.get('synalyse_groups'), '{"entreprise":"brio"}', 'elle ne reprend pas ce que l\'autre a dit après elle');
  elsewhere('synalyse_groups', '{"entreprise":"brio","club":"judo"}');
  assert.deepEqual(await seen(), { entreprise: 'acme' }, 'un groupe quitté ne revient pas non plus');
  synalyse('group', 'entreprise', 'acme');
  assert.equal(JSON.parse(page.stored.get('synalyse_groups')).entreprise, 'acme', 'le dernier qui parle est cru');

  elsewhere('synalyse_groups', null);
  elsewhere('synalyse_id', 'u:8');
  assert.equal(await seen(), undefined, 'un autre utilisateur n\'hérite de rien');
  elsewhere('synalyse_groups', '{"club":"judo"}');
  assert.deepEqual(await seen(), { club: 'judo' });
  elsewhere('synalyse_groups', null);
  elsewhere('synalyse_id', null);
  assert.equal(await seen(), undefined);
});

test('des propriétés de groupe seules partent d\'elles-mêmes, et un nom impossible est ignoré', async () => {
  const page = load('https://stats.test/c.js', { attributes: { 'data-key': 'cle' } });
  await settle();
  const { synalyse } = page.window;
  for (const args of [[], [''], ['$interne', 'x'], ['club'], ['club', null]]) synalyse('group', ...args);
  await settle();
  assert.equal(page.sent.length, 1);
  synalyse('group', '__proto__', 'x', { __proto__: { a: 1 } });
  synalyse('group', 'club', 'judo', Object.fromEntries(Array.from({ length: 40 }, (_, i) => [`p${i}`, i])));
  await settle();
  const said = page.sent.slice(1).map(({ body }) => [body.e.map((one) => one.t), Object.keys(body.gs?.club ?? {}).length]);
  assert.deepEqual(said.filter(([, n]) => n), [[['person'], 30], [['person'], 10]], 'trente noms par envoi');
});
