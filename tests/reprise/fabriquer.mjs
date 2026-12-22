// Fabrique le jeu de reprise : des données synthétiques écrites par le binaire du commit 558e09d
// (schéma 0008), que la tâche « reprise » charge, migre et relit avec le binaire courant.
//
// Ce script a servi une fois ; il reste versionné pour que le jeu puisse être refait à l'identique.
// Procédure suivie (base vide, serveur et CLI du commit 558e09d, comptes d'essai créés par
// `synalyse admin create`, mot de passe dev-password-local-1234) :
//   SYNALYSE_API_PREFIX=/api SYNALYSE_DEV_URL=http://127.0.0.1:8294 SYNALYSE_TEST_CLI=<cli du binaire 558e09d> node tests/reprise/fabriquer.mjs
//   SYNALYSE_API_PREFIX=/api SYNALYSE_DEV_URL=http://127.0.0.1:8294 node tests/reprise/reponses.mjs --capturer
//   pg_dump --no-owner --no-privileges (sels, sessions de connexion et jetons retirés) > tests/reprise/0008.sql
// Les dates sont fixes, sauf celles des envois publics (traceur, pont Matomo), datés du jour de fabrication.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { generateVisits } from '../../dev/fixtures.mjs';
import { API, BASE, BROWSER, call, eventually, login, track } from '../helpers.mjs';

const exec = promisify(execFile);
const cli = process.env.SYNALYSE_TEST_CLI;
const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX;
if (!cli) throw new Error('SYNALYSE_TEST_CLI attendu : commande du binaire 558e09d');

export const PROJETS = { boutique: 'Reprise boutique', archives: 'Reprise archives', autre: 'Reprise autre' };
export const SITES = { boutique: 900001, archives: 900002 };

async function run(args, input) {
  const child = execFile(cli, [prefix, ...args].filter(Boolean));
  const done = new Promise((resolve, reject) => {
    let out = '';
    child.stdout.on('data', (d) => { out += d; });
    child.stderr.on('data', (d) => { out += d; });
    child.on('close', (code) => (code === 0 ? resolve(out) : reject(new Error(`${args.join(' ')} : ${code} ${out}`))));
  });
  child.stdin.end(input ?? '');
  return done;
}

async function project(cookie, name, { timezone, site, retention }) {
  const me = await call('GET', `${API}/me`, { cookie });
  const org = me.body.organizations[0].id;
  const created = await call('POST', `${API}/orgs/${org}/projects`, { cookie, body: { name, timezone, domains: ['demo.test'], exempt_mode: false } });
  assert.equal(created.status, 200);
  const patch = {};
  if (site) patch.matomo_site_id = site;
  if (retention) patch.audience_retention_days = retention;
  if (Object.keys(patch).length) assert.equal((await call('PATCH', `${API}/projects/${created.body.id}`, { cookie, body: patch })).status, 200);
  return created.body;
}

async function importer(cookie, id, events) {
  for (let i = 0; i < events.length; i += 2000) {
    const res = await call('POST', `${API}/projects/${id}/import`, { cookie, body: { events: events.slice(i, i + 2000) } });
    assert.equal(res.status, 200, JSON.stringify(res.body));
    assert.equal(res.body.rejected, 0, JSON.stringify(res.body));
  }
}

const at = (iso) => Date.parse(iso);
const page = (ts, visitor, path, extra = {}) => ({ ts, visitor, ua: BROWSER, u: `https://demo.test${path}`, ti: `Page ${path}`, ...extra });
const event = (ts, visitor, path, name, props, extra = {}) => ({ ts, visitor, ua: BROWSER, u: `https://demo.test${path}`, t: 'event', n: name, p: props, ...extra });

async function boutique(cookie) {
  const p = await project(cookie, PROJETS.boutique, { timezone: 'Europe/Paris', site: SITES.boutique, retention: 800 });
  // Trafic de novembre : le jeu d'essai de dev, avec des visiteurs qui reviennent et des utilisateurs identifiés.
  const visits = generateVisits();
  const events = visits.flatMap((v) => v.actions.map((a) => {
    const user = v.id % 9 === 0 ? `client-${v.id % 5}` : undefined;
    return {
      ts: a.ts * 1000, visitor: `v${v.id % 380}`, ua: v.ua, u: a.url, r: v.referrer || undefined, lang: 'fr-FR', screen_w: 1440,
      ...(user ? { user, traits: { offre: v.id % 2 ? 'pro' : 'essai', rang: v.id % 4 } } : {}),
      ...(a.type === 'page' ? { ti: a.title } : { t: 'event', n: `${a.c} › ${a.a}`, p: { produit: a.n } }),
    };
  }));
  // Une visite à cheval sur deux mois UTC : la visite est rangée en octobre, son second événement en novembre.
  events.push(page(at('2026-10-31T23:50:00Z'), 'nuit', '/'), page(at('2026-11-01T00:05:00Z'), 'nuit', '/produits'));
  // Noms réservés du pont Matomo, avec et sans le prédicat qui les reconnaît, et un objectif dans une visite.
  const t0 = at('2026-11-24T10:00:00Z');
  events.push(
    page(t0, 'reserve', '/telechargements'),
    event(t0 + 10_000, 'reserve', '/telechargements', 'outlink', { target_host: 'exemple.org' }),
    event(t0 + 20_000, 'reserve', '/telechargements', 'download', { target_host: 'cdn.exemple.org' }),
    event(t0 + 30_000, 'reserve', '/telechargements', 'download', { version: '2.1' }),
    event(t0 + 40_000, 'reserve', '/telechargements', 'matomo_goal', { goal_id: 7, revenue: 12.5 }),
    event(t0 + 50_000, 'reserve', '/telechargements', 'outlink', { lien: 'sans prédicat' }),
    event(t0 + 60_000, 'reserve', '/telechargements', 'Acheter', { montant: 3 }),
    page(t0 + 70_000, 'reserve', '/merci'),
  );
  // Rétention : quatre utilisateurs en mai 2026, assez loin pour que le tableau ne bouge plus.
  const may = (day, hour = 12) => at(`2026-05-${String(day).padStart(2, '0')}T${String(hour).padStart(2, '0')}:00:00Z`);
  for (const [user, days] of Object.entries({ ana: [4, 11, 12, 18, 26], ben: [5, 19], cleo: [9], dan: [11, 17, 25] })) {
    for (const day of days) events.push(page(may(day), `r-${user}`, '/', { user, traits: { equipe: user.length } }));
  }
  events.push(page(may(11), 'passant', '/'));
  events.sort((a, b) => a.ts - b.ts);
  await importer(cookie, p.id, events);

  // Envois publics du jour : visite anonyme rattachée à l'utilisateur qui se connecte, visiteur consentant.
  const ua = `${BROWSER} Reprise/1`;
  await track(p.public_key, [{ t: 'pageview', u: 'https://demo.test/', ti: 'Accueil' }], { ua });
  await track(p.public_key, [{ t: 'pageview', u: 'https://demo.test/tarifs', ti: 'Tarifs' }], { ua });
  await new Promise((r) => setTimeout(r, 400));
  await track(p.public_key, [{ t: 'pageview', u: 'https://demo.test/compte', ti: 'Compte' }, { t: 'event', n: 'Connexion', u: 'https://demo.test/compte' }],
    { ua, distinct: 'u:77', extra: { tr: { offre: 'pro', sieges: 3 } } });
  const consent = 'c0nsent-reprise-0001';
  await track(p.public_key, [{ t: 'pageview', u: 'https://demo.test/blog' }], { ua: `${BROWSER} Reprise/2`, distinct: consent });
  await track(p.public_key, [{ t: 'event', n: 'Lecture', u: 'https://demo.test/blog', p: { duree: 30 } }], { ua: `${BROWSER} Reprise/2`, distinct: consent });
  // Pont Matomo : page, événement, lien sortant et objectif d'une même visite.
  const matomo = (fields) => fetch(`${BASE}/matomo.php?${new URLSearchParams({ idsite: SITES.boutique, rec: '1', send_image: '0', url: 'https://demo.test/pont', ...fields })}`,
    { headers: { 'user-agent': `${BROWSER} Reprise/3` } }).then((r) => r.arrayBuffer());
  await matomo({ action_name: 'Pont' });
  await matomo({ e_c: 'Clic', e_a: 'Acheter', e_n: 'Lampe', e_v: '2' });
  await matomo({ link: 'https://exemple.org/page' });
  await matomo({ download: 'https://demo.test/fichier.pdf' });
  await matomo({ idgoal: '7', revenue: '5' });
  // Enregistrement de session du visiteur consentant.
  assert.equal((await call('PATCH', `${API}/projects/${p.id}`, { cookie, body: { recording: { enabled: true } } })).status, 200);
  const now = Date.now();
  const rec = await fetch(`${BASE}/r?k=${p.public_key}&rid=0123456789abcdef0123456789abcdef`, {
    method: 'POST', headers: { 'content-type': 'text/plain', 'user-agent': `${BROWSER} Reprise/2` },
    body: JSON.stringify({ d: consent, e: [
      { type: 4, timestamp: now, data: { href: 'https://demo.test/blog', width: 1280, height: 720 } },
      { type: 2, timestamp: now + 10, data: { node: { type: 0, id: 1, childNodes: [] }, initialOffset: { left: 0, top: 0 } } },
    ] }),
  });
  assert.equal(rec.status, 204);

  // Import de visites Matomo : identifiants de visite négatifs, pays, objectif.
  const visit = (id, first, hits) => JSON.stringify({
    site: SITES.boutique, id, visitor: `abcdef${id}`, first, last: hits.at(-1).time, entry: 'https://demo.test/import',
    referrer: 'https://www.qwant.com/', referrer_type: 2, device: 1, browser: 'FF', os: 'LIN', language: 'fr-fr', country: 'fr',
    expected: hits.length, hits,
  });
  const ndjson = [
    visit(501, '2026-11-25T08:00:00Z', [
      { time: '2026-11-25T08:00:00Z', url: 'https://demo.test/import', action_name: 'Import' },
      { time: '2026-11-25T08:01:00Z', url: 'https://demo.test/import', e_c: 'Clic', e_a: 'Comparer' },
      { time: '2026-11-25T08:02:00Z', url: 'https://demo.test/import', idgoal: '7', revenue: '9' },
    ]),
    visit(502, '2026-11-26T22:59:00Z', [
      { time: '2026-11-26T22:59:00Z', url: 'https://demo.test/import/b', action_name: 'Import B' },
      { time: '2026-11-26T23:10:00Z', url: 'https://demo.test/import/b', link: 'https://exemple.org/' },
    ]),
  ].join('\n') + '\n';
  await run(['matomo', 'import', String(p.id)], ndjson);

  assert.equal((await call('POST', `${API}/projects/${p.id}/goals`, { cookie, body: { name: 'Merci', kind: 'page', value: '/merci' } })).status, 200);
  assert.equal((await call('POST', `${API}/projects/${p.id}/goals`, { cookie, body: { name: 'Produits', kind: 'page_prefix', value: '/produits' } })).status, 200);
  assert.equal((await call('POST', `${API}/projects/${p.id}/goals`, { cookie, body: { name: 'Ajout', kind: 'event', value: 'Panier › Ajout' } })).status, 200);
  assert.equal((await call('POST', `${API}/projects/${p.id}/goals`, { cookie, body: { name: 'Objectif 7', kind: 'matomo', value: '7' } })).status, 200);
  const steps = [
    { name: 'Accueil', kind: 'page', match: 'equals', pattern: '/' },
    { name: 'Fiche', kind: 'page', match: 'starts_with', pattern: '/produits/' },
    { name: 'Ajout', kind: 'event', match: 'equals', pattern: 'Panier › Ajout' },
    { name: 'Merci', kind: 'page', match: 'ends_with', pattern: '/merci' },
  ];
  assert.equal((await call('POST', `${API}/projects/${p.id}/funnels`, { cookie, body: { name: 'Achat', steps } })).status, 200);
  // Les envois publics sont asynchrones : on attend qu'ils soient écrits.
  const today = new Intl.DateTimeFormat('en-CA', { timeZone: 'Europe/Paris' }).format(new Date());
  await eventually(() => call('GET', `${API}/projects/${p.id}/stats/summary?from=${today}&to=${today}`, { cookie }), (r) => r.body.events >= 12, { timeout: 8000 });
}

async function archives(cookie) {
  const p = await project(cookie, PROJETS.archives, { timezone: 'UTC', site: SITES.archives });
  const day = (iso, minutes) => at(`${iso}T09:00:00Z`) + minutes * 60_000;
  const events = [];
  for (const iso of ['2026-11-20', '2026-11-21']) {
    events.push(
      page(day(iso, 0), 'fidele', '/', { user: 'fidele', traits: { offre: 'pro' } }),
      event(day(iso, 1), 'fidele', '/', 'Achat', { montant: 2 }, { user: 'fidele' }),
      event(day(iso, 2), 'fidele', '/', 'outlink', { target_host: 'exemple.org' }, { user: 'fidele' }),
      event(day(iso, 3), 'fidele', '/', 'outlink', { lien: 'sans prédicat' }, { user: 'fidele' }),
      event(day(iso, 4), 'fidele', '/', 'matomo_goal', { goal_id: 3 }, { user: 'fidele' }),
      page(day(iso, 30), 'parti', '/depart', { user: 'parti' }),
      page(day(iso, 60), 'anonyme', '/anonyme'),
      page(day(iso, 61), 'anonyme', '/anonyme/suite'),
    );
  }
  events.push(page(at('2026-12-04T10:00:00Z'), 'fidele', '/retour', { user: 'fidele' }));
  await importer(cookie, p.id, events);
  // Conservation de deux jours : les journées de novembre sont agrégées puis purgées, « parti » disparaît.
  assert.equal((await call('PATCH', `${API}/projects/${p.id}`, { cookie, body: { audience_retention_days: 2 } })).status, 200);
  await run(['audience', 'archive']);
  await run(['audience', 'archive']);
  // Puis une conservation longue : le jeu ne bouge plus quand la tâche horaire repasse.
  assert.equal((await call('PATCH', `${API}/projects/${p.id}`, { cookie, body: { audience_retention_days: 800 } })).status, 200);
}

async function autre() {
  const cookie = await login('autre@synalyse.test');
  const p = await project(cookie, PROJETS.autre, { timezone: 'America/New_York', retention: 800 });
  await importer(cookie, p.id, [
    page(at('2026-11-10T15:00:00Z'), 'x', '/'),
    page(at('2026-11-10T15:05:00Z'), 'x', '/b', { user: 'voisin' }),
  ]);
}

if (process.argv[1] && import.meta.url.endsWith(process.argv[1].split('/').pop())) {
  const cookie = await login();
  await boutique(cookie);
  await archives(cookie);
  await autre();
  console.log('Jeu de reprise fabriqué sur', BASE);
}
