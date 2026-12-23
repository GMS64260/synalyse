// Agir sur une personne : ses propriétés, la réunion de deux fiches, l'export et l'effacement (docs/personnes.md).
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import http from 'node:http';
import { API, BASE, BROWSER, call, dayIn, eventually, importEvents, login, newProject, newToken, track } from './helpers.mjs';

const DAY = 86_400_000;
const page = (path, extra = {}) => ({ t: 'pageview', u: `https://demo.test${path}`, ...extra });
const person = { t: 'person', u: 'https://demo.test/' };
/** Une empreinte anonyme propre à chaque essai. */
const browser = () => `${BROWSER} Essai/${Math.random().toString(36).slice(2)}`;
const consent = () => crypto.randomUUID();

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI;
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const skip = !PSQL || !CLI ? 'demande SYNALYSE_TEST_PSQL et SYNALYSE_TEST_CLI (bin/dev test)' : false;

function run(command, args, input = '', env = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { env: { ...process.env, ...env } });
    let stdout = ''; let stderr = '';
    child.stdout.on('data', (d) => { stdout += d; });
    child.stderr.on('data', (d) => { stderr += d; });
    child.on('error', reject);
    child.on('close', (code) => resolve({ code, stdout, stderr }));
    child.stdin.end(input);
  });
}
async function sql(text) {
  const r = await run(PSQL[0], [...PSQL.slice(1), '-U', process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse', '-d', DB, '-v', 'ON_ERROR_STOP=1', '-qAt', '-f', '-'], text);
  assert.equal(r.code, 0, r.stderr);
  return r.stdout.trim();
}
/** Un passage de la tâche, rejoué si le serveur la tient au même moment. */
async function purge(task = 'people_purge', env = {}) {
  const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX ? [process.env.SYNALYSE_TEST_CLI_PREFIX] : [];
  for (let i = 0; ; i += 1) {
    const r = await run(CLI, [...prefix, 'jobs', 'run', '--now', ...task.split(' ')], '', env);
    if (!env.SYNALYSE_DATA_DIR) assert.equal(r.code, 0, r.stderr);
    if (!/occupée/.test(r.stdout) || i === 10) return r;
    await new Promise((wait) => setTimeout(wait, 1000));
  }
}
/** Le premier passage de l'effacement demandé en dernier, jusqu'au bout ; rend son bilan. */
const erased = (s) => eventually(async () => { await purge(); return (await s.get('/erasures')).body.erasures[0]; }, (one) => one.erased_at, { timeout: 60_000 });
/** Les effacements d'un site, comme demandés trois minutes plus tôt. */
const askedEarlier = (s) => sql(`UPDATE person_erasure_numbers SET asked_at = asked_at - interval '3 minutes' WHERE project_id = ${s.project.id}`);
/** Tous les effacements d'un site jusqu'au bout, second passage compris, sans attendre le lendemain. */
async function secondPass(s) {
  await eventually(async () => {
    await sql(`UPDATE person_erasures SET due_at = now() WHERE project_id = ${s.project.id} AND due_at IS NOT NULL`);
    await purge();
    return sql(`SELECT count(*) FROM person_erasures WHERE project_id = ${s.project.id} AND due_at IS NOT NULL`);
  }, (n) => n === '0', { timeout: 60_000 });
}

async function site(options) {
  const cookie = await login();
  const project = await newProject(cookie, options);
  const root = `${API}/projects/${project.id}`;
  const get = (path) => call('GET', root + path, { cookie });
  const today = dayIn('Europe/Paris');
  return {
    cookie, project, root, get,
    send: (method, path, body, auth = { cookie }) => call(method, root + path, { ...auth, body }),
    summary: async () => (await get(`/stats/summary?from=${today}&to=${today}`)).body,
    people: async () => (await get('/visitors')).body.visitors,
    one: async (user) => (await get('/visitors')).body.visitors.find((v) => v.user === user),
    feed: async (id) => (await get(`/visitors/${id}/events`)).body.events.map((e) => (e.kind === 'page' ? e.path : e.name)).reverse(),
  };
}

test('une personne qui a consenti puis se connecte garde sa visite, son passé et une seule fiche', async () => {
  const s = await site();
  const [ua, id] = [browser(), consent()];
  const visit = (events, extra) => track(s.project.public_key, events, { ua, ...extra });
  await visit([page('/')], { distinct: id });
  await visit([page('/tarifs')], { distinct: id, extra: { tr: { source: 'salon', offre: 'essai' } } });
  await eventually(s.summary, (r) => r.pageviews === 2);
  const [before] = await s.people();
  assert.equal(before.user, null, 'un consentement ne nomme personne');

  // La connexion : c.js envoie l'identifiant qu'il portait jusqu'ici.
  await visit([person], { distinct: 'u:marie', extra: { pd: id, tr: { offre: 'pro' } } });
  await visit([page('/compte')], { distinct: 'u:marie' });
  const after = await eventually(s.summary, (r) => r.pageviews === 3);
  assert.deepEqual([after.sessions, after.visitors], [1, 1], 'ni seconde visite, ni second visiteur');
  const people = await s.people();
  assert.equal(people.length, 1);
  const [marie] = people;
  assert.deepEqual([marie.user, marie.sessions, marie.traits], ['marie', 1, { source: 'salon', offre: 'pro' }]);
  assert.equal(marie.first_seen, before.first_seen, 'connue depuis sa première visite');
  const detail = (await s.get(`/visitors/${marie.id}`)).body;
  assert.deepEqual(detail.identifiers, ['marie', id]);
  assert.deepEqual(await s.feed(marie.id), ['/', '/tarifs', '/compte'], 'tout son fil, dans l\'ordre');
  assert.equal((await s.get(`/visitors/${before.id}`)).status, 404, 'l\'ancienne fiche n\'existe plus');

  // Le consentement d'avant, revenu d'un autre onglet, mène à la même personne.
  await visit([page('/aide')], { distinct: id });
  await eventually(s.summary, (r) => r.pageviews === 4);
  assert.deepEqual((await s.people()).map((one) => [one.user, one.sessions]), [['marie', 1]]);
});

test('une connexion envoyée avec les premières pages ne fait qu\'une personne', async () => {
  const s = await site();
  const [ua, id] = [browser(), consent()];
  await Promise.all([
    track(s.project.public_key, [page('/', { o: 900 })], { ua, distinct: id }),
    track(s.project.public_key, [person], { ua, distinct: 'u:luc', extra: { pd: id } }),
    track(s.project.public_key, [page('/compte')], { ua, distinct: 'u:luc' }),
  ]);
  await eventually(s.summary, (r) => r.pageviews === 2);
  const people = await eventually(s.people, (list) => list.length === 1 && list[0].user === 'luc');
  assert.deepEqual(people.map((one) => one.user), ['luc']);
});

test('un envoi public ne réunit jamais deux utilisateurs, ni ne prend la place d\'un autre', async () => {
  const s = await site();
  const key = s.project.public_key;
  await track(key, [page('/')], { ua: browser(), distinct: 'u:utilisateur-1' });
  await track(key, [page('/')], { ua: browser(), distinct: 'u:utilisateur-2' });
  await eventually(s.summary, (r) => r.pageviews === 2);
  // L'identifiant d'un autre utilisateur, tel quel ou sans son préfixe.
  for (const pd of ['u:utilisateur-1', 'utilisateur-1', 'court', '203.0.113.7', 12, null]) {
    await track(key, [person], { ua: browser(), distinct: 'u:utilisateur-2', extra: { pd } });
  }
  // Un visiteur qui n'est pas connecté ne réunit rien non plus.
  const [a, b] = [consent(), consent()];
  await track(key, [page('/')], { ua: browser(), distinct: a });
  await track(key, [page('/'), person], { ua: browser(), distinct: b, extra: { pd: a } });
  await eventually(s.summary, (r) => r.pageviews === 4);
  await new Promise((r) => setTimeout(r, 400));
  assert.equal((await s.people()).length, 4);
});

test('un inconnu ne prend pas d\'avance l\'identifiant d\'un utilisateur à venir', async () => {
  const s = await site();
  const key = s.project.public_key;
  // Il se dit connecté, et dit s'être appelé comme eux avant ; pour le second, il a même mesuré une page sous ce nom.
  await track(key, [page('/')], { ua: browser(), distinct: 'paul.martin' });
  for (const pd of ['marie.durand', 'paul.martin']) await track(key, [person], { ua: browser(), distinct: 'u:intrus', extra: { pd } });
  await eventually(async () => (await s.one('intrus'))?.sessions, (n) => n === 1);
  await track(key, [page('/compte')], { ua: browser(), distinct: 'u:marie.durand', extra: { tr: { nom: 'Marie' } } });
  await track(key, [page('/compte')], { ua: browser(), distinct: 'u:paul.martin' });
  await importEvents({ cookie: s.cookie }, s.project.id, [{ ts: Date.now() - DAY, visitor: 'v', user: 'marie.durand', ua: BROWSER, u: 'https://demo.test/hier' }]);
  const people = await eventually(s.people, (list) => list.length === 3);
  assert.deepEqual(people.map((one) => [one.user, one.sessions, one.traits]).sort(), [['intrus', 1, {}], ['marie.durand', 2, { nom: 'Marie' }], ['paul.martin', 1, {}]]);
  // Il recommence : trop tard.
  await track(key, [person], { ua: browser(), distinct: 'u:intrus', extra: { pd: 'marie.durand' } });
  await track(key, [page('/fin')], { ua: browser(), distinct: 'u:intrus' });
  await eventually(async () => (await s.one('intrus')).sessions, (n) => n === 2);
  assert.equal((await s.people()).length, 3);
  assert.deepEqual((await s.get(`/visitors/${(await s.one('marie.durand')).id}`)).body.identifiers, ['marie.durand']);
});

test('pris d\'avance par un inconnu, un identifiant revient à son utilisateur, avec ses visites et son effacement', { skip }, async () => {
  const s = await site();
  const key = s.project.public_key;
  const names = ['client-1', 'client-2'];
  // Deux accords forgés, qui s'écrivent comme deux clients à venir, réunis à la fiche d'un troisième.
  await track(key, [person], { ua: browser(), distinct: 'pirate-00' });
  for (const name of names) await track(key, [person], { ua: browser(), distinct: name });
  for (const pd of names) await track(key, [person], { ua: browser(), distinct: 'u:pirate-00', extra: { pd } });
  await eventually(() => s.one('pirate-00'), Boolean);
  const [ua, id] = [browser(), consent()];
  await track(key, [page('/accord')], { ua, distinct: id });
  await track(key, [page('/compte')], { ua, distinct: 'u:client-1', extra: { pd: id } });
  await track(key, [page('/autre')], { ua: browser(), distinct: 'u:client-2' });
  const both = await eventually(async () => Promise.all(names.map(s.one)), ([a, b]) => a?.sessions === 1 && b?.sessions === 1);
  assert.deepEqual(await Promise.all(both.map((one) => s.feed(one.id))), [['/accord', '/compte'], ['/autre']]);
  assert.deepEqual((await s.get(`/visitors/${both[0].id}`)).body.identifiers, ['client-1', id]);

  // Effacer l'inconnu ne prend rien aux deux autres : ni leur fiche, ni leur passé qui s'importe, ni un envoi en retard.
  assert.equal((await s.send('POST', '/erasures', { user: 'pirate-00' })).status, 202);
  const past = await importEvents({ cookie: s.cookie }, s.project.id, [{ ts: Date.now() - 2 * DAY, visitor: 'v', user: 'client-2', ua: BROWSER, u: 'https://demo.test/achat' }]);
  assert.deepEqual(past.body, { accepted: 1, rejected: 0, duplicates: 0 });
  await track(key, [page('/hors-ligne', { o: 600_000 })], { ua: browser(), distinct: 'u:client-2' });
  await eventually(() => s.feed(both[1].id), (feed) => feed.length === 3);
  await erased(s);

  // Effacé puis revenu, un client ne partage le numéro de personne : effacer un autre ne l'atteint pas.
  assert.equal((await s.send('POST', '/erasures', { user: 'client-1' })).status, 202);
  assert.equal((await erased(s)).events, 2);
  await track(key, [page('/retour')], { ua: browser(), distinct: 'u:client-1' });
  const back = await eventually(() => s.one('client-1'), Boolean);
  await secondPass(s);
  assert.deepEqual(await s.feed(back.id), ['/retour']);
  assert.deepEqual(await s.feed(both[1].id), ['/achat', '/hors-ligne', '/autre']);
});

test('un utilisateur dont le nom porte le préfixe des autres est quelqu\'un d\'autre', { skip }, async () => {
  const s = await site();
  const key = s.project.public_key;
  await track(key, [page('/vrai')], { ua: browser(), distinct: 'u:42' });
  await track(key, [page('/faux')], { ua: browser(), distinct: 'u:u:42' });
  const people = await eventually(s.people, (list) => list.length === 2);
  assert.deepEqual(people.map((one) => one.user).sort(), ['42', 'u:42']);
  assert.equal((await s.send('POST', '/erasures', { user: 'u:42' })).status, 202);
  assert.equal((await erased(s)).events, 1);
  await track(key, [page('/suite')], { ua: browser(), distinct: 'u:42' });
  const real = await eventually(() => s.one('42'), (one) => one?.sessions === 2);
  await secondPass(s);
  assert.deepEqual(await s.feed(real.id), ['/vrai', '/suite']);
});

test('la fiche d\'un accord réunie à un client ne se partage pas avec l\'utilisateur du même nom', { skip }, async () => {
  const s = await site();
  const key = s.project.public_key;
  // Un accord s'écrit « paul.martin ». Un membre du site réunit à sa fiche celle d'un client.
  await track(key, [page('/visite')], { ua: browser(), distinct: 'paul.martin' });
  const [kept] = await eventually(s.people, (list) => list.length === 1);
  await importEvents({ cookie: s.cookie }, s.project.id, [1, 2, 3].map((n) => ({ ts: Date.now() - n * DAY, visitor: 'c', user: 'client-1', ua: BROWSER, u: `https://demo.test/achat-${n}` })));
  assert.equal((await s.send('POST', `/visitors/${kept.id}/merge`, { visitor: (await s.one('client-1')).id })).status, 200);
  await track(key, [page('/compte')], { ua: browser(), distinct: 'u:paul.martin' });
  const paul = await eventually(() => s.one('paul.martin'), Boolean);
  assert.notEqual(paul.id, kept.id);
  assert.equal((await s.send('POST', '/erasures', { user: 'paul.martin' })).status, 202);
  assert.equal((await erased(s)).events, 1);
  assert.deepEqual(await s.feed(kept.id), ['/achat-3', '/achat-2', '/achat-1', '/visite']);
});

test('une visite commencée anonyme rejoint l\'utilisateur, sauf s\'il en a déjà une d\'ouverte ailleurs', async () => {
  const s = await site();
  const key = s.project.public_key;
  const [phone, desk] = [browser(), browser()];
  await track(key, [page('/telephone')], { ua: phone });
  await track(key, [page('/compte')], { ua: phone, distinct: 'u:nadia' });
  const nadia = await eventually(() => s.one('nadia'), Boolean);
  assert.deepEqual(await s.feed(nadia.id), ['/telephone', '/compte']);
  await track(key, [page('/bureau')], { ua: desk });
  await track(key, [page('/compte-2')], { ua: desk, distinct: 'u:nadia' });
  const today = await eventually(s.summary, (r) => r.pageviews === 4);
  assert.deepEqual([today.sessions, (await s.one('nadia')).sessions], [2, 1]);
  assert.deepEqual(await s.feed(nadia.id), ['/telephone', '/compte', '/compte-2'], 'la page du bureau reste anonyme');
});

test('des fiches réunies pendant la mesure : aucun événement ne se perd', async () => {
  const s = await site();
  const [key, base] = [s.project.public_key, Date.now() - DAY];
  const names = Array.from({ length: 48 }, (_, i) => `p${i}`);
  await importEvents({ cookie: s.cookie }, s.project.id, names.map((user, i) => ({ ts: base + i, visitor: user, user, ua: BROWSER, u: 'https://demo.test/debut' })));
  const ids = Object.fromEntries((await s.people()).map((one) => [one.user, one.id]));
  const agents = names.map(() => browser());
  let [done, sent, imported] = [false, 0, 0];
  const live = (async () => {
    while (!done) {
      await Promise.all(names.map((user, i) => track(key, [page('/direct')], { ua: agents[i], distinct: `u:${user}` })));
      sent += names.length;
    }
  })();
  const past = (async () => {
    for (let k = 1; !done && k < 1000; k += 1) {
      const events = names.map((user, i) => ({ ts: base + k * 60_000 + i, visitor: user, user, ua: BROWSER, u: 'https://demo.test/importe' }));
      const { status, body } = await importEvents({ cookie: s.cookie }, s.project.id, events);
      assert.equal(status, 200, JSON.stringify(body));
      imported += body.accepted;
    }
  })();
  // Deux par deux, puis les paires entre elles, à quatre demandes à la fois.
  const statuses = new Set();
  for (let step = 1; step < names.length; step *= 2) {
    const pairs = names.flatMap((_, i) => (i % (2 * step) === 0 && i + step < names.length ? [[i, i + step]] : []));
    await Promise.all(Array.from({ length: 4 }, async () => {
      for (let pair = pairs.pop(); pair; pair = pairs.pop()) {
        const [into, from] = pair.map((i) => ids[names[i]]);
        statuses.add((await s.send('POST', `/visitors/${into}/merge`, { visitor: from })).status);
      }
    }));
  }
  done = true;
  await Promise.all([live, past]);
  assert.deepEqual([...statuses], [200]);
  const today = await eventually(s.summary, (r) => r.pageviews >= sent, { timeout: 15_000 });
  assert.equal(today.pageviews, sent);
  const [kept, ...others] = await s.people();
  assert.deepEqual([kept.user, others.length], ['p0', 0]);
  const { lines } = await exported(s, kept.id);
  assert.equal(lines.filter((one) => one.type === 'event').length, sent + imported + names.length, 'tout, sur une seule fiche');
});

test('propriétés : posées, posées si absentes, retirées, sans page vue ni événement', async () => {
  const s = await site();
  const key = s.project.public_key;
  const tell = (extra, events = [person]) => track(key, events, { distinct: 'u:p1', extra });
  const traits = async () => (await s.one('p1'))?.traits;
  await tell({ tr: { offre: 'essai', ville: 'Pau' }, to: { premiere: 'salon', offre: 'jamais' } });
  assert.deepEqual(await eventually(traits, Boolean), { offre: 'essai', ville: 'Pau', premiere: 'salon' });
  assert.deepEqual([(await s.summary()).pageviews, (await s.one('p1')).sessions], [0, 0], 'ni page vue ni visite');
  await tell({ to: { premiere: 'lettre' }, tu: ['ville'] });
  assert.deepEqual(await eventually(traits, (t) => !t.ville), { offre: 'essai', premiere: 'salon' });
  // Par les propriétés réservées d'un événement, dans l'ordre des événements d'un même envoi.
  await tell({}, [
    { t: 'event', n: 'Achat', u: 'https://demo.test/', p: { prix: 3, $set: { offre: 'pro' }, $set_once: { achat: 1 }, $unset: ['premiere'] } },
    { t: 'event', n: 'Achat', u: 'https://demo.test/', p: { $set_once: { achat: 2, premiere: 'retour' } } },
  ]);
  assert.deepEqual(await eventually(traits, (t) => t.offre === 'pro'), { offre: 'pro', achat: 1, premiere: 'retour' });
  const { events } = (await s.get(`/visitors/${(await s.one('p1')).id}/events`)).body;
  assert.deepEqual(events.flatMap((e) => Object.entries(e.props ?? {})), [['prix', 3]], 'rien n\'en reste sur l\'événement');
  // Ce que l'envoi change vient avant ses événements, une seule fois.
  await tell({ tr: { offre: 'essai' }, to: { source: 'lien' } }, [
    { t: 'event', n: 'Achat', u: 'https://demo.test/', p: { $set: { offre: 'entreprise' }, $unset: ['source'] } }, page('/merci'),
  ]);
  await eventually(s.summary, (r) => r.pageviews === 1);
  assert.deepEqual(await traits(), { offre: 'entreprise', achat: 1, premiere: 'retour' });
  await tell({ tr: { offre: 'pro' } });
  await eventually(traits, (t) => t.offre === 'pro');
  // Un inconnu n'a pas de fiche à changer, une adresse IP ne se garde pas, pas même pour nom.
  await track(key, [person], { ua: browser(), extra: { tr: { offre: 'x' } } });
  await tell({ tr: { adresse: '203.0.113.7', '203.0.113.8': 1, $ip: 'x', liste: [1], fin: true } });
  assert.deepEqual(await eventually(traits, (t) => t.fin), { offre: 'pro', achat: 1, premiere: 'retour', fin: true });
  assert.equal((await s.people()).length, 1);
});

test('une fiche garde cent propriétés et huit Kio au plus : au-delà, elle prend ce qui tient', async () => {
  const s = await site();
  const some = (letter, count, value = 0) => Object.fromEntries(Array.from({ length: count }, (_, j) => [`${letter}${String(j).padStart(2, '0')}`, value]));
  const tell = (distinct, tr, extra = {}) => track(s.project.public_key, [person], { distinct, extra: { tr, ...extra } });
  const held = async (user) => Object.keys((await s.one(user))?.traits ?? {});
  for (const letter of ['a', 'b', 'c']) await tell('u:plein', some(letter, 30));
  await eventually(() => held('plein'), (keys) => keys.length === 90);
  // Dans le même envoi, une valeur corrigée et trente propriétés de trop : la correction passe, puis les dix premières.
  await tell('u:plein', { ...some('d', 29), a00: 'corrigée' });
  assert.deepEqual((await eventually(() => held('plein'), (keys) => keys.length === 100)).filter((key) => key > 'd').sort(), Object.keys(some('d', 10)));
  const plein = await s.one('plein');
  assert.equal(plein.traits.a00, 'corrigée');
  const refused = await s.send('PATCH', `/visitors/${plein.id}`, { set: { de_trop: 1 } });
  assert.equal(refused.status, 400);
  assert.match(refused.body.error.message, /cent au plus/);
  assert.equal((await s.send('PATCH', `/visitors/${plein.id}`, { set: { de_trop: 1 }, unset: ['a00'] })).status, 200, 'une de plus, une de moins');

  // Huit Kio : la même mesure des deux côtés, et on peut toujours alléger.
  await tell('u:lourd', { ...some('x', 9, 'v'.repeat(1000)), petit: 1 });
  assert.deepEqual((await eventually(() => held('lourd'), (keys) => keys.length > 0)).sort(), ['petit', ...Object.keys(some('x', 8))]);
  const { id } = await s.one('lourd');
  assert.equal((await s.send('PATCH', `/visitors/${id}`, { set: some('y', 2, 'v'.repeat(1000)) })).status, 400);
  await tell('u:lourd', undefined, { tu: ['x00'] });
  await eventually(() => held('lourd'), (keys) => !keys.includes('x00'));

  // Réunir ne perd rien sans le dire.
  const merged = await s.send('POST', `/visitors/${plein.id}/merge`, { visitor: id });
  assert.deepEqual([merged.status, merged.body.error?.code], [400, 'bad_request']);
  assert.match(merged.body.error.message, /dépassent cent propriétés/);
  assert.equal((await s.people()).length, 2);
});

test('la première fois est la première visite, pas le message qui l\'annonce', async () => {
  const s = await site();
  const key = s.project.public_key;
  const id = consent();
  // Ce que fait c.js : identify, puis set, puis la première page.
  await track(key, [person], { distinct: 'u:neuf', extra: { tr: { offre: 'pro' } } });
  await eventually(() => s.one('neuf'), Boolean);
  await track(key, [page('/')], { distinct: 'u:neuf' });
  // Un visiteur venu avant de se connecter à une fiche qu'un message avait ouverte.
  await track(key, [page('/')], { ua: browser(), distinct: id });
  await track(key, [person], { distinct: 'u:connu', extra: { tr: { offre: 'pro' } } });
  await eventually(s.summary, (r) => r.pageviews === 2);
  await track(key, [person], { distinct: 'u:connu', extra: { pd: id } });
  // Une personne dont on n'a que des messages.
  await track(key, [person], { distinct: 'u:absent', extra: { tr: { offre: 'pro' } } });
  await eventually(async () => (await s.people()).map((one) => [one.user, one.sessions]).sort().join(), (list) => list === 'absent,0,connu,1,neuf,1');
  const body = { kind: 'trends', series: [{ math: 'first_ever' }], period: '7d' };
  const { lines } = (await s.send('POST', '/insights/preview', body)).body;
  assert.equal(lines[0].total, 2);
});

test('corriger une fiche à la main : contrôlé, journalisé sans valeur, réservé aux membres', async () => {
  const s = await site();
  const base = Date.now() - 3 * DAY;
  await importEvents({ cookie: s.cookie }, s.project.id, [{ ts: base, visitor: 'v', user: 'nadia', traits: { offre: 'essai', ville: 'Pau' }, ua: BROWSER, u: 'https://demo.test/' }]);
  const { id } = await s.one('nadia');
  const changed = await s.send('PATCH', `/visitors/${id}`, { set: { offre: 'pro', sièges: 4 }, set_once: { ville: 'Oloron', note: 'à rappeler' }, unset: ['absente'] });
  assert.equal(changed.status, 200, JSON.stringify(changed.body));
  assert.deepEqual(changed.body.traits, { offre: 'pro', ville: 'Pau', note: 'à rappeler', sièges: 4 });
  assert.deepEqual((await s.send('PATCH', `/visitors/${id}`, { unset: ['note'] })).body.traits, { offre: 'pro', ville: 'Pau', sièges: 4 });
  for (const body of [{}, { set: { x: { a: 1 } } }, { set: { x: null } }, { set: { x: '203.0.113.7' } }, { set: { $ip: 'x' } }, { set: { ['a'.repeat(61)]: 1 } }, { set: { x: 'a'.repeat(1025) } }, { set_once: { '': 1 } }]) {
    assert.equal((await s.send('PATCH', `/visitors/${id}`, body)).status, 400, JSON.stringify(body));
  }
  assert.equal((await s.send('PATCH', '/visitors/1', { set: { a: 1 } })).status, 404);
  assert.equal((await s.send('PATCH', `/visitors/${id}`, { autre: 1 })).status, 422);
  const audit = (await call('GET', `${API}/orgs/${s.project.org_id}/audit?project=${s.project.id}`, { cookie: s.cookie })).body.entries.filter((e) => e.action === 'person.update');
  assert.deepEqual(audit.map((e) => e.after.properties), [['note'], ['note', 'offre', 'sièges']]);
  assert.ok(!JSON.stringify(audit).includes('rappeler'), 'jamais une valeur');

  for (const [scope, status] of [['read', 403], ['read_personal', 403], ['ingest', 403], ['erase', 403], ['admin', 200]]) {
    const { token } = await newToken(s.cookie, s.project.id, scope);
    assert.equal((await s.send('PATCH', `/visitors/${id}`, { set: { par: scope } }, { token })).status, status, scope);
  }
});

test('réunir deux fiches : visites, fil, identifiants et analyses suivent la personne gardée', async () => {
  const s = await site();
  const at = (days, hour) => Date.parse(`${dayIn('Europe/Paris', new Date(Date.now() - days * DAY))}T${hour}:00:00Z`);
  const visit = (user, ts, path) => ({ ts, visitor: user, user, ua: BROWSER, u: `https://demo.test${path}` });
  await importEvents({ cookie: s.cookie }, s.project.id, [
    { ...visit('ancienne', at(9, '09'), '/a'), traits: { offre: 'essai', ville: 'Pau' } }, visit('ancienne', at(6, '09'), '/b'),
    { ...visit('actuelle', at(4, '09'), '/c'), traits: { offre: 'pro' } }, visit('troisieme', at(3, '09'), '/d'), visit('autre', at(2, '09'), '/e'),
  ]);
  const ids = Object.fromEntries((await s.people()).map((one) => [one.user, one.id]));
  const visitors = async () => (await s.get(`/stats/summary?from=${dayIn('Europe/Paris', new Date(at(10, '09')))}&to=${dayIn('Europe/Paris')}`)).body.visitors;
  assert.equal(await visitors(), 4);

  const merged = await s.send('POST', `/visitors/${ids.actuelle}/merge`, { visitor: ids.ancienne });
  assert.equal(merged.status, 200, JSON.stringify(merged.body));
  assert.deepEqual([merged.body.id, merged.body.user, merged.body.sessions, merged.body.traits], [ids.actuelle, 'actuelle', 3, { offre: 'pro', ville: 'Pau' }]);
  assert.deepEqual(merged.body.identifiers, ['actuelle', 'ancienne']);
  assert.equal(Date.parse(merged.body.first_seen), at(9, '09'));
  assert.deepEqual(await s.feed(ids.actuelle), ['/a', '/b', '/c']);
  assert.equal(await visitors(), 3, 'une personne de moins dans les analyses');

  // Réunie à son tour, elle emmène ceux qui l'avaient rejointe.
  assert.equal((await s.send('POST', `/visitors/${ids.troisieme}/merge`, { visitor: ids.actuelle })).status, 200);
  assert.deepEqual(await s.feed(ids.troisieme), ['/a', '/b', '/c', '/d']);
  const { user, identifiers } = (await s.get(`/visitors/${ids.troisieme}`)).body;
  assert.deepEqual([user, identifiers[0], identifiers.length], ['troisieme', 'troisieme', 3], 'son propre identifiant reste le premier');
  await importEvents({ cookie: s.cookie }, s.project.id, [visit('ancienne', at(1, '09'), '/f')]);
  assert.deepEqual(await s.feed(ids.troisieme), ['/a', '/b', '/c', '/d', '/f'], 'un ancien identifiant mène à elle');
  assert.equal((await s.get(`/visitors/${ids.troisieme}`)).body.sessions, 5);

  assert.equal((await s.send('POST', `/visitors/${ids.autre}/merge`, { visitor: ids.autre })).status, 400);
  assert.equal((await s.send('POST', `/visitors/${ids.autre}/merge`, { visitor: ids.ancienne })).status, 404, 'déjà partie');
  const other = await site();
  assert.equal((await other.send('POST', `/visitors/${ids.autre}/merge`, { visitor: ids.troisieme })).status, 404, 'd\'un autre site');
});

/** L'export, ligne par ligne. */
async function exported(s, id, auth = { headers: { cookie: s.cookie } }) {
  const res = await fetch(`${BASE}${s.root}/visitors/${id}/export`, auth);
  const text = await res.text();
  return { status: res.status, headers: res.headers, lines: res.status === 200 ? text.trimEnd().split('\n').map((l) => JSON.parse(l)) : [] };
}

test('un utilisateur réuni à un visiteur sans nom lui donne le sien, et un visiteur se trouve par son numéro', async () => {
  const s = await site();
  const id = consent();
  await track(s.project.public_key, [page('/')], { ua: browser(), distinct: id });
  await track(s.project.public_key, [page('/compte')], { ua: browser(), distinct: 'u:camille' });
  const people = await eventually(s.people, (list) => list.length === 2);
  const [visitor, camille] = [people.find((one) => !one.user), people.find((one) => one.user)];

  // L'écran le nomme « Visiteur », puis les six derniers chiffres de son numéro.
  const found = async (q) => (await s.get(`/visitors?q=${encodeURIComponent(q)}`)).body.visitors.map((one) => one.id);
  const shown = visitor.id.slice(-6);
  for (const q of [shown, `Visiteur ${shown}`, visitor.id]) assert.deepEqual(await found(q), [visitor.id], q);
  assert.deepEqual(await found(shown.slice(1)), [], 'cinq chiffres : un identifiant, pas un numéro');
  assert.deepEqual(await found(id), [], 'l\'identifiant d\'un consentement ne se cherche pas');

  const merged = await s.send('POST', `/visitors/${visitor.id}/merge`, { visitor: camille.id });
  assert.deepEqual([merged.status, merged.body.id, merged.body.user], [200, visitor.id, 'camille']);
  assert.deepEqual([merged.body.identifiers, merged.body.identifiers_count], [['camille', id], 2]);
  assert.deepEqual((await s.people()).map((one) => one.user), ['camille']);
});

test('une fiche montre vingt identifiants, et dit combien elle en a', async () => {
  const s = await site();
  const ts = Date.now() - DAY;
  const names = Array.from({ length: 22 }, (_, i) => `appareil-${String(i).padStart(2, '0')}`);
  await importEvents({ cookie: s.cookie }, s.project.id, names.map((user) => ({ ts, visitor: user, user, ua: BROWSER, u: 'https://demo.test/' })));
  const people = await s.people();
  const [kept, ...others] = names.map((name) => people.find((one) => one.user === name).id);
  for (const visitor of others) assert.equal((await s.send('POST', `/visitors/${kept}/merge`, { visitor })).status, 200);
  const { body } = await s.get(`/visitors/${kept}`);
  assert.deepEqual([body.user, body.identifiers.length, body.identifiers_count], [names[0], 20, 22]);
});

test('exporter une personne : tout ce qui est gardé d\'elle, et rien d\'une autre', async () => {
  const s = await site();
  const base = Date.now() - 5 * DAY;
  const events = Array.from({ length: 1203 }, (_, i) => ({ ts: base + i * 60_000, visitor: 'v', user: 'nadia', ua: BROWSER, u: `https://demo.test/p${i % 7}` }));
  events.push({ ts: base, visitor: 'w', user: 'autre', ua: BROWSER, u: 'https://demo.test/secret' });
  assert.equal((await importEvents({ cookie: s.cookie }, s.project.id, events)).body.accepted, 1204);
  const { id } = await s.one('nadia');
  const { headers, lines } = await exported(s, id);
  assert.match(headers.get('content-type'), /ndjson/);
  assert.match(headers.get('content-disposition'), new RegExp(`attachment; filename="personne-${id}.ndjson"`));
  assert.equal(lines[0].type, 'person');
  assert.deepEqual([lines[0].user, lines[0].identifiers], ['nadia', ['nadia']]);
  const kinds = Object.groupBy(lines, (l) => l.type);
  assert.equal(kinds.event.length, 1203);
  assert.equal(kinds.session.length, (await s.one('nadia')).sessions);
  assert.equal(typeof kinds.session[0].id, 'string');
  assert.ok(!('actor_id' in kinds.session[0]) && !('project_id' in kinds.session[0]));
  assert.deepEqual(kinds.end, [{ type: 'end', lines: lines.length - 1 }]);
  assert.ok(!JSON.stringify(lines).includes('/secret'));
  // Chaque événement tel qu'il est gardé, domaine compris ; sa visite est l'une des lignes `session`.
  const visits = new Set(kinds.session.map((one) => one.id));
  for (const { ts, uuid, session, ...event } of kinds.event.slice(0, 20)) {
    assert.ok(ts && uuid && visits.has(session), JSON.stringify({ ts, uuid, session }));
    assert.deepEqual({ ...event, path: '' }, { type: 'event', name: '$pageview', host: 'demo.test', path: '', distinct_id: 'nadia' });
  }

  const auth = async (scope) => ({ headers: { authorization: `Bearer ${(await newToken(s.cookie, s.project.id, scope)).token}` } });
  assert.equal((await exported(s, id, await auth('read'))).status, 403);
  assert.equal((await exported(s, id, await auth('read_personal'))).status, 200);
  assert.equal((await exported(s, '1')).status, 404);
  const audit = (await call('GET', `${API}/orgs/${s.project.org_id}/audit?project=${s.project.id}`, { cookie: s.cookie })).body.entries;
  assert.equal(audit.filter((e) => e.action === 'person.export').length, 2);
});

test('réunie à une autre pendant son export, une personne n\'a pas de fichier qui se dise complet', async () => {
  const s = await site();
  const long = 'x'.repeat(400);
  for (let k = 0; k < 4; k += 1) {
    const events = Array.from({ length: 5000 }, (_, i) => ({ ts: Date.now() - 28 * DAY + (k * 5000 + i) * 110_000, visitor: 'v', user: 'gros', ua: BROWSER, u: `https://demo.test/${long}/${i}` }));
    assert.equal((await importEvents({ cookie: s.cookie }, s.project.id, events)).status, 200);
  }
  await importEvents({ cookie: s.cookie }, s.project.id, [{ ts: Date.now() - DAY, visitor: 'w', user: 'autre', ua: BROWSER, u: 'https://demo.test/' }]);
  const [gros, autre] = [await s.one('gros'), await s.one('autre')];
  // Un lecteur lent : la réunion passe pendant que le fichier part.
  const lines = await new Promise((resolve, reject) => {
    http.get(`${BASE}${s.root}/visitors/${gros.id}/export`, { headers: { cookie: s.cookie } }, async (res) => {
      res.pause();
      assert.equal((await s.send('POST', `/visitors/${autre.id}/merge`, { visitor: gros.id })).status, 200);
      let text = '';
      res.setEncoding('utf8');
      res.on('data', (part) => { text += part; });
      res.on('close', () => resolve(text.split('\n')));
      res.resume();
    }).on('error', reject);
  });
  assert.ok(lines.length > 1);
  assert.ok(!lines.some((line) => line.includes('"type":"end"')), 'la dernière ligne manque : le fichier est incomplet');
  assert.equal((await exported(s, autre.id)).lines.at(-1).type, 'end');
});

test('un envoi chargé de noms de propriétés ne retarde pas les autres sites', async () => {
  const [s, other] = [await site(), await site()];
  const key = s.project.public_key;
  const names = (from) => Object.fromEntries(Array.from({ length: 30 }, (_, i) => [`p${from + i}`.padEnd(60, 'x'), 'y'.repeat(40)]));
  for (let k = 0; k < 4; k += 1) await track(key, [person], { ua: browser(), distinct: 'u:chargee', extra: { tr: names(k * 30) } });
  await eventually(() => s.one('chargee'), Boolean);
  const heavy = { t: 'person', u: 'https://demo.test/', p: { $set: names(0), $set_once: names(200), $unset: Object.keys(names(400)) } };
  await Promise.all(Array.from({ length: 4 }, () => track(key, Array.from({ length: 12 }, () => heavy), { ua: browser(), distinct: 'u:chargee' })));
  const start = performance.now();
  await track(other.project.public_key, [page('/')], { ua: browser() });
  await eventually(other.summary, (r) => r.pageviews === 1);
  assert.ok(performance.now() - start < 3000, `${Math.round(performance.now() - start)} ms`);
  const held = (await s.one('chargee')).traits;
  assert.ok(Object.keys(held).length <= 100 && JSON.stringify(held).length <= 8192);
});

test('effacer une personne : plus rien d\'elle dans aucune table, et tout des autres', { skip }, async () => {
  const s = await site();
  const key = s.project.public_key;
  const [ua, id] = [browser(), consent()];
  // Un passé importé, une visite commencée anonyme, un consentement, puis une connexion.
  const base = Date.now() - 5 * DAY;
  await importEvents({ cookie: s.cookie }, s.project.id, Array.from({ length: 700 }, (_, i) => ({ ts: base + i * 400_000, visitor: 'v', user: 'nadia', ua: BROWSER, u: 'https://demo.test/ancien' })));
  await track(key, [page('/anonyme')], { ua });
  await eventually(s.summary, (r) => r.pageviews >= 1);
  await track(key, [page('/accord')], { ua, distinct: id });
  await track(key, [person], { ua, distinct: 'u:nadia', extra: { pd: id, tr: { ville: 'Pau' } } });
  await track(key, [page('/compte')], { ua, distinct: 'u:nadia' });
  await track(key, [page('/')], { ua: browser(), distinct: 'u:reste' });
  await track(key, [page('/')], { ua: browser() });
  const nadia = await eventually(() => s.one('nadia'), (one) => one?.traits.ville === 'Pau');
  const all = Number(await eventually(() => sql(`SELECT count(*) FROM events WHERE project_id = ${s.project.id}`), (n) => n === '705'));
  assert.equal(all, 705);
  await sql(`INSERT INTO recordings (project_id, id, actor_id, started_at, last_at) SELECT ${s.project.id}, 'essai-' || n, ${nadia.id}, now(), now() FROM generate_series(1, 3) n`).catch(() => {});

  const { token } = await newToken(s.cookie, s.project.id, 'erase');
  assert.equal((await s.send('POST', '/erasures', { user: 'inconnu' }, { token })).status, 404);
  const asked = await s.send('POST', '/erasures', { user: 'nadia' }, { token });
  assert.equal(asked.status, 202, JSON.stringify(asked.body));
  assert.equal((await s.one('nadia')), undefined, 'sa fiche a disparu aussitôt');
  assert.equal((await s.get(`/visitors/${nadia.id}`)).status, 404);
  assert.equal((await s.send('POST', '/erasures', { user: 'nadia' }, { token })).status, 404, 'déjà partie');

  const done = await erased(s);
  assert.deepEqual([done.id, done.events], [asked.body.id, 703]);
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${s.project.id}`), '2', 'les deux autres visiteurs restent');
  assert.equal(await sql(`SELECT count(*) FROM sessions WHERE project_id = ${s.project.id}`), '2');
  assert.equal(await sql(`SELECT string_agg(distinct_id, ',') FROM person_distinct_ids WHERE project_id = ${s.project.id}`), 'reste');
  assert.equal(await sql(`SELECT count(*) FROM person_overrides WHERE project_id = ${s.project.id}`), '0');
  assert.equal(await sql(`SELECT count(*) FROM recordings WHERE project_id = ${s.project.id}`), '0');

  // Un envoi d'avant la demande, arrivé après elle, ne s'écrit pas, ni sous son nom ni sous le consentement d'avant.
  const late = { o: 1_800_000 };
  await track(key, [page('/en-retard', late)], { ua: browser(), distinct: id });
  await track(key, [page('/en-retard', late)], { ua: browser(), distinct: 'u:nadia', extra: { pd: id } });
  const again = await importEvents({ cookie: s.cookie }, s.project.id, [{ ts: base, visitor: 'v', user: 'nadia', ua: BROWSER, u: 'https://demo.test/ancien' }]);
  assert.deepEqual(again.body, { accepted: 0, rejected: 1, duplicates: 0 });
  assert.equal(await sql(`SELECT string_agg(distinct_id, ',') FROM person_distinct_ids WHERE project_id = ${s.project.id}`), 'reste');
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${s.project.id}`), '2');

  // Revenue, elle est une inconnue : une fiche neuve, une visite neuve.
  await track(key, [page('/retour')], { ua, distinct: 'u:nadia' });
  const back = await eventually(() => s.one('nadia'), Boolean);
  assert.deepEqual([back.sessions, back.traits], [1, {}]);
  assert.deepEqual(await s.feed(back.id), ['/retour']);
  // Le second passage n'emporte rien d'elle, ni d'une fiche qu'on lui a réunie entre-temps.
  await importEvents({ cookie: s.cookie }, s.project.id, [{ ts: base, visitor: 'w', user: 'ancien-compte', ua: BROWSER, u: 'https://demo.test/passe' }]);
  assert.equal((await s.send('POST', `/visitors/${back.id}/merge`, { visitor: (await s.one('ancien-compte')).id })).status, 200);
  await secondPass(s);
  assert.deepEqual([(await s.one('nadia')).sessions, await s.feed(back.id)], [2, ['/passe', '/retour']]);
  assert.equal(await sql(`SELECT person_id || actors::text || visit_actors::text || visit_ids::text FROM person_erasures WHERE project_id = ${s.project.id}`), '0{}{}{}', 'un effacement fini ne désigne plus personne');
  assert.equal(await sql(`SELECT (SELECT coalesce(sum(cardinality(authors)), 0) FROM person_erasures WHERE project_id = ${s.project.id}) + (SELECT count(*) FROM person_erasure_numbers WHERE project_id = ${s.project.id})`), '0');
});

test('effacée pendant sa visite, une personne n\'y laisse pas d\'événement sans visite', { skip }, async () => {
  const s = await site();
  const [ua, key] = [browser(), s.project.public_key];
  await track(key, [page('/un')], { ua, distinct: 'u:vive' });
  const { id } = await eventually(() => s.one('vive'), Boolean);
  assert.equal((await s.send('POST', '/erasures', { visitor: id })).status, 202);
  await erased(s);
  // Le rédacteur tient encore cette visite en mémoire.
  await track(key, [page('/deux')], { ua, distinct: 'u:vive' });
  const back = await eventually(() => s.one('vive'), Boolean);
  assert.deepEqual(await s.feed(back.id), ['/deux']);
  assert.equal(back.sessions, 1);
  assert.equal(await sql(`SELECT count(*) FROM events e WHERE e.project_id = ${s.project.id} AND NOT EXISTS (SELECT 1 FROM sessions s WHERE s.project_id = e.project_id AND s.id = e.session_id)`), '0');
});

test('un enregistrement commencé entre l\'accord et la connexion suit la personne, jusqu\'à son effacement', { skip }, async () => {
  const s = await site();
  const key = s.project.public_key;
  assert.equal((await s.send('PATCH', '', { recording: { enabled: true } })).status, 200);
  const [ua, id] = [browser(), consent()];
  const film = async (rid, d) => {
    const e = [{ type: 4, timestamp: Date.now(), data: { href: 'https://demo.test/', width: 800, height: 600 } }];
    const res = await fetch(`${BASE}/r?k=${key}&rid=${rid}`, { method: 'POST', headers: { 'content-type': 'text/plain', 'user-agent': ua }, body: JSON.stringify({ d, e }) });
    assert.ok(res.status < 300, `morceau : ${res.status}`);
  };
  const recordings = () => sql(`SELECT count(*) FROM recordings WHERE project_id = ${s.project.id}`);
  await track(key, [page('/')], { ua });
  // L'accord sur une page déjà comptée : le film part avant tout événement sous cet identifiant.
  await eventually(async () => { await film('a'.repeat(32), id); return recordings(); }, (n) => n === '1');
  await track(key, [person], { ua, distinct: 'u:marc', extra: { pd: id } });
  const marc = await eventually(() => s.one('marc'), Boolean);
  assert.equal((await s.get(`/visitors/${marc.id}`)).body.recordings, 1);

  assert.equal((await s.send('POST', '/erasures', { user: 'marc' })).status, 202);
  await erased(s);
  assert.equal(await recordings(), '0');
  // Revenu, il a un numéro neuf : un film commencé avant sa première page le suit encore.
  await askedEarlier(s);
  await film('b'.repeat(32), 'u:marc');
  await track(key, [page('/retour')], { ua, distinct: 'u:marc' });
  const back = await eventually(() => s.one('marc'), Boolean);
  assert.notEqual(back.id, marc.id);
  assert.equal((await s.get(`/visitors/${back.id}`)).body.recordings, 1);
});

test('un film commencé avant la demande d\'effacement n\'est jamais à la fiche d\'après', { skip }, async () => {
  const s = await site();
  const key = s.project.public_key;
  assert.equal((await s.send('PATCH', '', { recording: { enabled: true } })).status, 200);
  const ua = browser();
  // Son premier morceau arrive après la demande, et montre une page ouverte depuis une minute.
  const late = async (rid, age) => {
    const at = Date.now();
    const page = { type: 4, timestamp: at - (age ?? 60_000), data: { href: 'https://demo.test/avant', width: 800, height: 600 } };
    // Une page restée calme n'a que son état de départ : seul l'envoi dit de quand il date.
    const e = age ? [page] : [page, { type: 3, timestamp: at, data: { source: 1 } }];
    const res = await fetch(`${BASE}/r?k=${key}&rid=${rid}${age ? `&a=${age}` : ''}`, { method: 'POST', headers: { 'content-type': 'text/plain', 'user-agent': ua }, body: JSON.stringify({ d: 'u:nadia', e }) });
    return res.status;
  };
  const visit = async (path) => { await track(key, [page(path)], { ua, distinct: 'u:nadia' }); return eventually(() => s.one('nadia'), Boolean); };
  const first = await visit('/');
  assert.equal((await s.send('POST', '/erasures', { user: 'nadia' })).status, 202);
  assert.equal(await late('d'.repeat(32)), 410, 'avant son retour');
  const back = await visit('/retour');
  assert.notEqual(back.id, first.id);
  assert.equal(await late('e'.repeat(32)), 410, 'après son retour');
  await askedEarlier(s);
  assert.equal(await late('1'.repeat(32), 240_000), 410, 'une page restée calme');
  assert.equal(await late('2'.repeat(32), 25 * 3_600_000), 410, 'un ordinateur resté en veille');
  assert.equal(await late('3'.repeat(32), 1_000), 204, 'commencé après');
  assert.equal(await sql(`SELECT count(*) FROM recordings WHERE project_id = ${s.project.id} AND actor_id = ${back.id}`), '1');
  await secondPass(s);

  // Sa fiche porte un numéro tiré au hasard, et celui que donne son identifiant n'est plus à personne.
  assert.equal((await s.send('POST', '/erasures', { user: 'nadia' })).status, 202);
  assert.equal(await late('f'.repeat(32)), 410, 'effacée de nouveau');
  await secondPass(s);
  assert.equal(await sql(`SELECT count(*) FROM recordings WHERE project_id = ${s.project.id}`), '0');
  assert.equal(await sql(`SELECT count(*) FROM person_erasure_numbers WHERE project_id = ${s.project.id}`), '0');
});

test('un visiteur ne prend ni le numéro d\'un visiteur importé, ni l\'import d\'un client', async () => {
  const s = await site();
  const key = s.project.public_key;
  const at = (hours, extra) => ({ ts: Date.now() - hours * 3_600_000, ua: BROWSER, u: 'https://demo.test/import', ...extra });
  assert.equal((await importEvents({ cookie: s.cookie }, s.project.id, [at(3, { visitor: 'v-1' }), at(2, { visitor: 'v-1' })])).body.accepted, 2);
  await track(key, [page('/direct')], { ua: browser(), distinct: 'u:import:v-1' });
  const taker = await eventually(() => s.one('import:v-1'), Boolean);
  assert.deepEqual([taker.sessions, await s.feed(taker.id)], [1, ['/direct']]);

  // Un visiteur sans nom porte l'identifiant d'un client. L'effacer n'écarte pas l'import de ce client.
  await track(key, [page('/forge')], { ua: browser(), distinct: 'client-000042' });
  const forged = (await eventually(s.people, (people) => people.some((one) => !one.user))).find((one) => !one.user);
  assert.equal((await s.send('POST', '/erasures', { visitor: forged.id })).status, 202);
  const client = at(1, { visitor: 'x', user: 'client-000042' });
  assert.equal((await importEvents({ cookie: s.cookie }, s.project.id, [client])).body.accepted, 1);
  assert.equal((await s.one('client-000042')).sessions, 1);
  // Effacé par son identifiant, si.
  assert.equal((await s.send('POST', '/erasures', { user: 'client-000042' })).status, 202);
  await importEvents({ cookie: s.cookie }, s.project.id, [{ ...client, ts: client.ts + 1 }]);
  assert.equal(await s.one('client-000042'), undefined);
});

test('un nombre extrême se garde, se relit et s\'exporte', async () => {
  const s = await site();
  const [most, least] = [Number.MAX_VALUE, Number.MIN_VALUE];
  await track(s.project.public_key, [{ t: 'event', n: 'Record', u: 'https://demo.test/', p: { score: -most } }], { ua: browser(), distinct: 'u:max', extra: { tr: { plafond: most, plancher: least } } });
  const { id } = await eventually(() => s.one('max'), Boolean);
  assert.deepEqual((await s.get(`/visitors/${id}`)).body.traits, { plafond: most, plancher: least });
  assert.equal((await s.send('PATCH', `/visitors/${id}`, { set: { plafond: -most } })).status, 200);
  assert.equal((await s.one('max')).traits.plafond, -most);
  assert.equal((await s.get(`/visitors/${id}/events`)).body.events[0].props.score, -most);
  const file = await fetch(`${BASE}${s.root}/visitors/${id}/export`, { headers: { cookie: s.cookie } });
  assert.match(await file.text(), /"type":"end"/);
});

test('sans le dossier des enregistrements, l\'effacement attend ; un fichier resté là ne revient pas', { skip }, async () => {
  const s = await site();
  const key = s.project.public_key;
  assert.equal((await s.send('PATCH', '', { recording: { enabled: true } })).status, 200);
  const [ua, rid] = [browser(), 'c'.repeat(32)];
  const film = async (path) => {
    const e = [{ type: 4, timestamp: Date.now(), data: { href: `https://demo.test${path}`, width: 800, height: 600 } }];
    const res = await fetch(`${BASE}/r?k=${key}&rid=${rid}`, { method: 'POST', headers: { 'content-type': 'text/plain', 'user-agent': ua }, body: JSON.stringify({ d: 'u:zoe', e }) });
    assert.ok(res.status < 300, `morceau : ${res.status}`);
  };
  const seen = async () => (await fetch(`${BASE}${s.root}/recordings/${rid}/events`, { headers: { cookie: s.cookie } })).text();
  await track(key, [page('/avant')], { ua, distinct: 'u:zoe' });
  await eventually(() => s.one('zoe'), Boolean);
  await film('/avant');
  assert.match(await seen(), /avant/);
  // Le fichier reste là, sans sa ligne : une base restaurée, ou une écriture coupée.
  await sql(`DELETE FROM recordings WHERE project_id = ${s.project.id}`);
  await film('/apres');
  const now = await seen();
  assert.match(now, /apres/);
  assert.doesNotMatch(now, /avant/, 'un enregistrement neuf ne reprend pas un fichier d\'avant');

  const { id } = await s.one('zoe');
  assert.equal((await s.send('POST', '/erasures', { user: 'zoe' })).status, 202);
  assert.equal((await erased(s)).recordings, 1);

  // Lancée là où ce dossier n'est pas, la tâche garde la ligne qui mène au fichier. Un second passage : le serveur, lui,
  // ne regarde qu'une fois par minute.
  const held = () => sql(`SELECT count(*) FROM recordings WHERE project_id = ${s.project.id}`);
  await sql(`INSERT INTO recordings (project_id, id, actor_id, started_at, last_at) VALUES (${s.project.id}, 'tardif', ${id}, now() - interval '1 hour', now());
    UPDATE person_erasures SET due_at = now() - interval '1 hour' WHERE project_id = ${s.project.id}`);
  const lost = await purge('people_purge', { SYNALYSE_DATA_DIR: '/tmp/ailleurs' });
  assert.match(lost.stdout + lost.stderr, /dossier des enregistrements introuvable/);
  assert.equal(await held(), '1');
  await secondPass(s);
  assert.equal(await held(), '0');
});

test('un effacement prend aussi ce qui est daté d\'après la demande, et dit au journal son numéro, pas celui de la fiche', { skip }, async () => {
  const s = await site();
  const at = (hours) => ({ ts: Date.now() + hours * 3_600_000, visitor: 'v', user: 'avance', ua: BROWSER, u: 'https://demo.test/' });
  // Une horloge en avance, ou une heure locale envoyée comme UTC : l'import l'accepte jusqu'à un jour.
  assert.equal((await importEvents({ cookie: s.cookie }, s.project.id, [at(-24), at(2), at(20)])).body.accepted, 3);
  const asked = await s.send('POST', '/erasures', { user: 'avance' });
  assert.equal(asked.status, 202);
  const done = await erased(s);
  assert.deepEqual([done.events, done.sessions], [3, 3]);
  assert.equal(await sql(`SELECT (SELECT count(*) FROM events WHERE project_id = ${s.project.id}) + (SELECT count(*) FROM sessions WHERE project_id = ${s.project.id})`), '0');
  const [entry] = (await call('GET', `${API}/orgs/${s.project.org_id}/audit?project=${s.project.id}`, { cookie: s.cookie })).body.entries.filter((e) => e.action === 'person.erase');
  assert.deepEqual([entry.target.type, String(entry.target.id)], ['erasure', String(asked.body.id)]);
});

test('cinquante effacements demandés d\'affilée se font en un passage', { skip }, async () => {
  const s = await site();
  const names = Array.from({ length: 50 }, (_, i) => `compte-${i}`);
  await importEvents({ cookie: s.cookie }, s.project.id, names.flatMap((user, i) => [1, 2, 3].map((n) => ({ ts: Date.now() - DAY + i * 60_000 + n, visitor: user, user, ua: BROWSER, u: 'https://demo.test/' }))));
  const { token } = await newToken(s.cookie, s.project.id, 'erase');
  for (const user of names) assert.equal((await s.send('POST', '/erasures', { user }, { token })).status, 202);
  await purge();
  // Le serveur a pu en prendre une partie : le tout tient en quelques secondes, pas en minutes.
  const left = () => sql(`SELECT count(*) FROM person_erasures WHERE project_id = ${s.project.id} AND erased_at IS NULL`);
  await eventually(left, (n) => n === '0', { timeout: 10_000 });
  assert.equal(await sql(`SELECT count(*) FROM events WHERE project_id = ${s.project.id}`), '0');
});

test('demandé pendant une réunion, l\'effacement par identifiant prend la fiche gardée', async () => {
  const s = await site();
  const base = Date.now() - 3 * DAY;
  for (let i = 0; i < 4; i += 1) {
    const [kept, gone] = [`gardee-${i}`, `partie-${i}`];
    await importEvents({ cookie: s.cookie }, s.project.id, [kept, gone].flatMap((user) => Array.from({ length: 400 }, (_, n) => ({ ts: base + n * 60_000, visitor: user, user, ua: BROWSER, u: `https://demo.test/${n}` }))));
    const [into, from] = [(await s.one(kept)).id, (await s.one(gone)).id];
    const merging = s.send('POST', `/visitors/${into}/merge`, { visitor: from });
    await new Promise((r) => setTimeout(r, i * 3));
    const erased = await s.send('POST', '/erasures', { user: gone });
    const merged = await merging;
    assert.equal(erased.status, 202, JSON.stringify(erased.body));
    assert.ok([200, 404].includes(merged.status), `réunion : ${merged.status}`);
    assert.equal(await s.one(gone), undefined);
    assert.equal(Boolean(await s.one(kept)), merged.status === 404, 'réunie avant : elle est partie aussi');
  }
});

test('une personne dont un enregistrement reste garde sa fiche, pour qu\'on sache encore l\'effacer', { skip }, async () => {
  const s = await site();
  assert.equal((await s.send('PATCH', '', { audience_retention_days: 30, recording: { enabled: true, retention_days: 365 } })).status, 200);
  await track(s.project.public_key, [page('/')], { ua: browser(), distinct: 'u:filmee' });
  await track(s.project.public_key, [page('/')], { ua: browser(), distinct: 'u:partie' });
  await eventually(s.people, (list) => list.length === 2);
  const { id } = await s.one('filmee');
  await sql(`UPDATE persons SET last_seen = now() - interval '60 days' WHERE project_id = ${s.project.id};
    INSERT INTO recordings (project_id, id, actor_id, started_at, last_at) VALUES (${s.project.id}, 'garde', ${id}, now() - interval '60 days', now() - interval '60 days')`);
  await purge(`--project ${s.project.id} retention`);
  assert.deepEqual((await s.people()).map((one) => one.user), ['filmee']);
  assert.equal((await s.send('POST', '/erasures', { user: 'filmee' })).status, 202);
  await eventually(async () => { await purge(); return sql(`SELECT count(*) FROM recordings WHERE project_id = ${s.project.id}`); }, (n) => n === '0', { timeout: 60_000 });
});

test('qui peut effacer, et par quel identifiant', async () => {
  const s = await site();
  await importEvents({ cookie: s.cookie }, s.project.id, [{ ts: Date.now() - DAY, visitor: 'v', user: 'x1', ua: BROWSER, u: 'https://demo.test/' }]);
  const { id } = await s.one('x1');
  for (const body of [{}, { user: 'x1', visitor: id }]) assert.equal((await s.send('POST', '/erasures', body)).status, 400);
  for (const [scope, status] of [['read', 403], ['read_personal', 403], ['ingest', 403]]) {
    const { token } = await newToken(s.cookie, s.project.id, scope);
    assert.equal((await s.send('POST', '/erasures', { user: 'x1' }, { token })).status, status, scope);
  }
  const { token } = await newToken(s.cookie, s.project.id, 'erase');
  for (const path of ['/visitors', '/stats/summary?from=2026-12-01&to=2026-12-02', `/visitors/${id}`]) {
    assert.equal((await call('GET', s.root + path, { token })).status, 403, `${path} : ce jeton ne lit rien`);
  }
  assert.equal((await call('GET', `${API}/orgs/${s.project.org_id}`, { token })).status, 403);
  const other = await login('autre@synalyse.test');
  assert.equal((await s.send('POST', '/erasures', { visitor: id }, { cookie: other })).status, 404);
  assert.equal((await s.send('POST', '/erasures', { visitor: id }, { token })).status, 202);
  assert.deepEqual(Object.keys((await call('GET', `${s.root}/erasures`, { token })).body.erasures[0]).sort(), ['asked_at', 'erased_at', 'events', 'id', 'recordings', 'sessions'], 'rien qui la désigne');
});

test('en mode sans bandeau, on n\'ouvre aucune fiche, mais on efface encore', async () => {
  const s = await site();
  await importEvents({ cookie: s.cookie }, s.project.id, [{ ts: Date.now() - DAY, visitor: 'v', user: 'x1', ua: BROWSER, u: 'https://demo.test/' }]);
  const { id } = await s.one('x1');
  assert.equal((await s.send('PATCH', '', { exempt_mode: true })).status, 200);
  assert.equal((await s.send('PATCH', `/visitors/${id}`, { set: { a: 1 } })).status, 403);
  assert.equal((await s.send('POST', `/visitors/${id}/merge`, { visitor: '1' })).status, 403);
  assert.equal((await exported(s, id)).status, 403);
  assert.equal((await s.send('POST', '/erasures', { user: 'x1' })).status, 202);
});
