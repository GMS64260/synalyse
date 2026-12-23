// Pays, région et ville des visites (src/geoip.rs, docs/localisation.md). La base de localisation est celle du serveur : ces
// tests l'installent, la remplacent et la retirent, donc seuls. Un serveur de dev qui en avait une est à la réinstaller.
import test from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { gzipSync } from 'node:zlib';
import { API, BROWSER, call, dayIn, eventually, login, newProject, track } from '../helpers.mjs';
import { mmdb, town } from '../mmdb.mjs';

const CLI = process.env.SYNALYSE_TEST_CLI;
const skip = CLI ? false : 'SYNALYSE_TEST_CLI requis (bin/dev test)';

function geoip(args, input) {
  return new Promise((resolve) => {
    const child = spawn(CLI, [process.env.SYNALYSE_TEST_CLI_PREFIX, 'geoip', ...args].filter(Boolean), { stdio: ['pipe', 'pipe', 'pipe'] });
    let out = '', err = '';
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { err += d; });
    child.stdin.on('error', () => {}); // refusée dès ses premiers octets
    child.stdin.end(input ?? '');
    child.on('close', (code) => resolve({ code, out, err }));
  });
}

// Le serveur d'essai voit arriver les visites d'une adresse privée : celle du réseau de Docker, ou la machine elle-même.
const NEAR = ['10.0.0.0/8', '127.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '::1/128', 'fd00::/8'];
const near = (record, more = [], about) => mmdb([...NEAR.map((network) => [network, record]), ...more], about);
const installed = async (cookie, name) => eventually(async () => (await call('GET', `${API}/me`, { cookie })).body.geoip, (base) => (base?.name ?? null) === name, { timeout: 15000 });

test('base de localisation : installée, lue, remplacée, refusée, retirée', { skip }, async (t) => {
  t.after(() => geoip(['remove']));
  await geoip(['remove']);
  const none = await geoip(['status']);
  assert.equal(none.code, 0);
  assert.match(none.out, /Aucune base/);
  assert.notEqual((await geoip(['lookup', '203.0.113.9'])).code, 0, 'rien à chercher sans base');

  const base = near(town('FR', { en: 'New Aquitaine', fr: 'Nouvelle-Aquitaine' }, 'Pau'), [
    ['203.0.113.0/24', town('DE', 'Berlin', 'Berlin (Mitte)')], ['198.51.100.0/25', town('FR', 'Île-de-France', 'Paris 15 Vaugirard')],
    ['192.0.2.0/24', town('CH')], ['2001:db8::/32', town('BE', 'Wallonia', 'Namur')],
  ], { built: new Date('2026-12-01T00:00:00Z') });
  const done = await geoip(['install'], gzipSync(base));
  assert.equal(done.code, 0, done.err);
  assert.match(done.out, /DBIP-City-Lite.*2026-12-01/);

  const lookup = async (address) => (await geoip(['lookup', address])).out.trim().split('\n').filter((line) => /^(Pays|Région|Ville|Lieu)/.test(line));
  assert.deepEqual(await lookup('172.18.0.1'), ['Pays : FR', 'Région : Nouvelle-Aquitaine', 'Ville : Pau'], 'le nom français, s’il existe');
  assert.deepEqual(await lookup('203.0.113.9'), ['Pays : DE', 'Région : Berlin', 'Ville : Berlin'], 'sans le quartier');
  assert.deepEqual(await lookup('::ffff:198.51.100.7'), ['Pays : FR', 'Région : Île-de-France', 'Ville : Paris'], 'ni l’arrondissement');
  assert.deepEqual(await lookup('192.0.2.1'), ['Pays : CH']);
  assert.deepEqual(await lookup('2001:db8::7'), ['Pays : BE', 'Région : Wallonia', 'Ville : Namur']);
  assert.deepEqual(await lookup('198.51.100.200'), ['Lieu inconnu.']);

  // Un envoi raté laisse la base en place.
  for (const [wrong, why] of [['', /rien reçu/], ['<html>404</html>', /illisible/], [base.subarray(base.length >> 1), /illisible|abîmée/], [gzipSync(base).subarray(0, 200), /lecture|illisible/],
    [mmdb([['203.0.113.0/24', { asn: 'Réseau' }]], { kind: 'GeoLite2-ASN' }), /ne donne pas de pays/]]) {
    const refused = await geoip(['install'], wrong);
    assert.notEqual(refused.code, 0);
    assert.match(refused.err + refused.out, why);
  }
  assert.match((await geoip(['status'])).out, /DBIP-City-Lite/);
});

test('visites localisées : au direct, en rapport, en analyse, en fiche ; jamais sans bandeau', { skip }, async (t) => {
  t.after(() => geoip(['remove']));
  const cookie = await login();
  assert.equal((await geoip(['install'], near(town('FR', 'Nouvelle-Aquitaine', 'Pau')))).code, 0);
  assert.deepEqual(await installed(cookie, 'DB-IP'), { name: 'DB-IP', url: 'https://db-ip.com' }, 'relue sans redémarrer');

  const [site, exempt] = [await newProject(cookie, { timezone: 'UTC' }), await newProject(cookie, { timezone: 'UTC', exempt: true })];
  const root = `${API}/projects/${site.id}`;
  const today = dayIn('UTC');
  const span = `from=${today}&to=${today}`;
  const see = (key, ua, extra = {}) => track(key, [{ t: 'pageview', u: 'https://demo.test/' }], { ua, ...extra });
  const count = (project) => async () => (await call('GET', `${API}/projects/${project.id}/stats/summary?${span}`, { cookie })).body.sessions;
  const rows = async (dim, more = '') => (await call('GET', `${root}/stats/breakdown?dim=${dim}&${span}${more}`, { cookie })).body.rows?.map((row) => [row.label, row.visitors]);

  await see(site.public_key, BROWSER, { distinct: 'u1' });
  for (const n of [1, 2, 3, 4, 5, 6]) await see(exempt.public_key, `${BROWSER} v${n}`);
  await eventually(count(site), (n) => n === 1);
  await eventually(count(exempt), (n) => n === 6);

  // Une autre base : les visites suivantes viennent d'ailleurs, celles d'avant n'en changent pas.
  assert.equal((await geoip(['install'], near(town('BE', 'Wallonia', 'Namur'), [], { kind: 'GeoLite2-City' }))).code, 0);
  assert.equal((await installed(cookie, 'MaxMind')).url, 'https://www.maxmind.com');
  await see(site.public_key, `${BROWSER} autre`);
  await see(site.public_key, BROWSER, { distinct: 'u1' });
  await eventually(async () => (await call('GET', `${root}/stats/summary?${span}`, { cookie })).body.pageviews, (n) => n === 3);

  assert.deepEqual((await rows('country')).toSorted(), [['BE', 1], ['FR', 1]], 'une visite garde le lieu de son début');
  assert.deepEqual((await rows('region')).toSorted(), [['Nouvelle-Aquitaine, FR', 1], ['Wallonia, BE', 1]]);
  assert.deepEqual((await rows('city')).toSorted(), [['Namur, BE', 1], ['Pau, FR', 1]]);
  assert.deepEqual(await rows('country', '&country=fr'), [['FR', 1]], 'un code en minuscules convient');
  assert.deepEqual(await rows('page', `&city=${encodeURIComponent('Pau, FR')}`), [['/', 1]]);
  assert.deepEqual(await rows('page', '&city=Pau'), [], 'une ville se nomme avec son pays');

  const trend = async (more) => (await call('POST', `${root}/insights/preview`, { cookie, body: { kind: 'trends', series: [{ math: 'visitors' }], period: { from: today, to: today }, ...more } })).body;
  const split = await trend({ breakdown: { by: [{ on: 'session', key: 'country' }], limit: 50 }, look: { chart: 'map' } });
  assert.deepEqual(split.lines?.map((line) => [line.labels[0], line.total]).toSorted(), [['BE', 1], ['FR', 1]], JSON.stringify(split));
  const only = await trend({ where: { groups: [{ filters: [{ on: 'session', key: 'region', op: 'is', values: ['Wallonia, BE'] }] }] } });
  assert.equal(only.lines[0].total, 1);

  // Sans bandeau : rien n'est cherché, rien ne s'ouvre.
  for (const dim of ['country', 'region', 'city']) {
    const closed = await call('GET', `${API}/projects/${exempt.id}/stats/breakdown?dim=${dim}&${span}`, { cookie });
    assert.equal(closed.status, 403);
    assert.match(closed.body.error.message, /lieux/);
  }
  assert.equal((await call('PATCH', `${API}/projects/${exempt.id}`, { cookie, body: { exempt_mode: false } })).status, 200);
  const opened = (await call('GET', `${API}/projects/${exempt.id}/stats/breakdown?dim=country&${span}`, { cookie })).body.rows;
  assert.deepEqual(opened.map((row) => [row.label, row.visitors]), [['', 6]], 'le lieu n’a pas été gardé en silence');

  // L'état du service et la commande disent la même base.
  const org = (await call('GET', `${API}/me`, { cookie })).body.organizations[0].id;
  const beat = await eventually(async () => (await call('GET', `${API}/orgs/${org}/status`, { cookie })).body.servers?.map((server) => server.stats?.geoip).find(Boolean), (base) => base?.base === 'GeoLite2-City', { timeout: 40000 });
  assert.ok(beat, 'le battement donne la base');
});
