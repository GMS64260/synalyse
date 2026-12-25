// Groupes (docs/groupes.md) : ce que le site envoie, ce qu'une analyse en compte, et leur fiche.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { API, BROWSER, call, dayIn, eventually, importEvents, login, newProject, newToken, track } from './helpers.mjs';

const DAY = 86_400_000;
const HOUR = 3_600_000;
const NOW = Date.now();
let cookie; let site;
const at = (project, path) => `${API}/projects/${project.id}/${path}`;
async function ok(method, path, body, auth = { cookie }) {
  const res = await call(method, path, { ...auth, body });
  assert.equal(res.status, 200, `${method} ${path} ${JSON.stringify(res.body)}`);
  return res.body;
}
async function refused(status, method, path, body, auth = { cookie }) {
  const res = await call(method, path, { ...auth, body });
  assert.equal(res.status, status, `${method} ${path} ${JSON.stringify(res.body)}`);
  return res.body.error.message;
}
const on = (day) => dayIn('Europe/Paris', new Date(NOW - day * DAY));
const PERIOD = { from: on(45), to: on(1) };
const of = (key, value, op = 'is') => ({ on: 'group', key: `entreprise:${key}`, op, ...(value === undefined ? {} : { values: [value].flat() }) });
const only = (...filters) => ({ where: { groups: [{ filters }] } });

/** Une action datée, dans une entreprise. `user` absent : un anonyme. */
const deed = (user, firm, name, day, later = 0, extra = {}) => ({
  ts: NOW - day * DAY + later * HOUR, visitor: `v-${user}`, ...(user.startsWith('?') ? {} : { user }), u: 'https://demo.test/boutique',
  ...(firm ? { groups: { entreprise: firm } } : {}), ...(name ? { t: 'event', n: name } : {}), ...extra,
});
const about = (firm, traits, day) => ({ group_traits: { entreprise: traits }, groups: { entreprise: firm }, day });
const ACTS = [
  // Acme : Ana et Bob, deux achats à trois jours d'écart, puis un retour.
  deed('ana', 'acme', null, 30, 0, about('acme', { name: 'Acme SA', offre: 'pro', postes: 40 })), deed('ana', 'acme', 'Panier', 30, 0.1),
  deed('bob', 'acme', 'Achat', 27), deed('ana', 'acme', 'Achat', 12), deed('bob', 'acme', null, 5),
  // Brio : Cléo met au panier et n'achète pas.
  deed('cleo', 'brio', null, 20, 0, about('brio', { name: 'Brio', offre: 'libre', postes: 3 })), deed('cleo', 'brio', 'Panier', 20, 0.1), deed('cleo', 'brio', null, 13),
  // Cube : un visiteur que le site ne nomme pas.
  deed('?1', 'cube', 'Achat', 4),
  // Dan achète, mais dans aucune entreprise.
  deed('dan', null, 'Achat', 10),
];

async function shop(options) {
  const project = await newProject(cookie, options);
  const res = await importEvents({ cookie }, project.id, ACTS.map(({ day, ...act }) => act));
  assert.deepEqual([res.body.accepted, res.body.rejected], [ACTS.length, 0], JSON.stringify(res.body));
  return project;
}
const ask = (query, project = site) => ok('POST', at(project, 'insights/preview'), { period: PERIOD, ...query });
const lines = (answer) => answer.lines.map((line) => [...(line.labels ?? []), line.total]).sort();
const behind = (query, point, project = site) => ok('POST', at(project, 'insights/people'), { query: { period: PERIOD, ...query }, point });
const firms = (found) => found.groups.map((one) => one.key).sort().join(' ');
const listed = async (project = site, more = '') => (await ok('GET', at(project, `groups?type=entreprise${more}`))).groups;
const idOf = async (key, project = site) => (await listed(project)).find((one) => one.key === key).id;

before(async () => {
  cookie = await login();
  site = await shop();
});

test('un type et ses groupes se créent au premier envoi', async () => {
  assert.deepEqual(await ok('GET', at(site, 'groups/types')), { types: [{ key: 'entreprise', name: '', groups: 3 }], most: 5 });
  const all = await listed();
  assert.deepEqual(all.map((one) => [one.key, one.name]), [['cube', 'cube'], ['acme', 'Acme SA'], ['brio', 'Brio']], 'du plus récent au plus ancien');
  assert.deepEqual(all[1].traits, { name: 'Acme SA', offre: 'pro', postes: 40 });
  assert.deepEqual((await listed(site, '&q=acme%20s')).map((one) => one.key), ['acme'], 'par le nom');
  assert.deepEqual((await listed(site, '&q=BRI')).map((one) => one.key), ['brio'], 'par la clé');
  await refused(404, 'GET', at(site, 'groups?type=club'));
  const seen = [];
  for (let cursor = ''; ;) {
    const page = await ok('GET', at(site, `groups?type=entreprise&limit=1${cursor}`));
    seen.push(...page.groups.map((one) => one.key));
    if (!page.next_cursor) break;
    cursor = `&cursor=${page.next_cursor}`;
  }
  assert.deepEqual(seen, ['cube', 'acme', 'brio']);
});

test('une tendance compte des groupes, et s’en sert pour filtrer et répartir', async () => {
  const visitors = { math: 'visitors', group: 'entreprise' };
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [visitors] })), [[3]]);
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ events: ['Achat'], ...visitors }] })), [[2]], 'Dan n’est dans aucune');
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ events: ['Achat'] }], breakdown: { by: [{ on: 'group', key: 'entreprise:$name' }] } })), [['', 1], ['Acme SA', 2], ['cube', 1]].sort());
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ events: ['Achat'] }], ...only(of('offre', 'pro')) })), [[2]]);
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ events: ['Achat'] }], ...only(of('$key', ['acme', 'cube'])) })), [[3]]);
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [visitors], ...only(of('postes', '10', 'gt')) })), [[1]]);
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [visitors], ...only(of('offre', undefined, 'not_set')) })), [[1]], 'cube n’a pas d’offre');
  // Quatre achats, dont trois dans deux entreprises.
  const [mean] = (await ask({ kind: 'trends', interval: 'month', series: [{ events: ['Achat'], math: 'per_visitor', group: 'entreprise' }] })).lines;
  assert.equal(mean.total, 1.5);
  const [people] = (await ask({ kind: 'trends', series: [{ events: ['Achat'], math: 'visitors' }] })).lines;
  assert.equal(people.total, 4, 'les personnes se comptent comme avant');
});

test('chaque trait de la visite se lit aussi quand on compte des groupes', async () => {
  for (const key of ['channel', 'referrer', 'utm_source', 'utm_medium', 'utm_campaign', 'device', 'browser', 'os', 'lang', 'country', 'region', 'city', 'entry', 'exit']) {
    const answer = await ask({ kind: 'trends', series: [{ math: 'visitors', group: 'entreprise' }], breakdown: { by: [{ on: 'session', key }] } });
    assert.equal(answer.lines.length >= 1, true, key);
  }
  const own = await ask({ kind: 'trends', series: [{ math: 'visitors', group: 'entreprise' }], breakdown: { by: [{ on: 'person', key: 'x' }] } });
  assert.deepEqual(lines(own), [['', 3]]);
});

test('assiduité, cycle de vie, actifs, entonnoir et rétention suivent des groupes', async () => {
  const unit = { group: 'entreprise' };
  const steady = await ask({ kind: 'stickiness', interval: 'week', series: [unit] });
  assert.equal(steady.lines[0].total, 3);
  const cycle = await ask({ kind: 'lifecycle', interval: 'month', series: [unit] });
  assert.equal(cycle.lines.find((line) => line.id === 'new').total, 3, JSON.stringify(cycle.lines.map((line) => [line.id, line.total])));
  const active = await ask({ kind: 'trends', interval: 'day', series: [{ math: 'active_30d', ...unit }], period: { from: on(3), to: on(1) } });
  assert.ok(active.lines[0].values.every((value) => value === 3 || value === 2), JSON.stringify(active.lines[0].values));

  const steps = { kind: 'funnel', across: 'visitor', window: { n: 14, unit: 'day' }, series: [{ events: ['Panier'] }, { events: ['Achat'] }] };
  const reached = async (more) => (await ask({ ...steps, ...more })).funnel.lines.find((line) => !line.labels?.length).reached;
  assert.deepEqual(await reached({}), [2, 0], 'Ana achète trop tard');
  assert.deepEqual(await reached(unit), [2, 1], 'mais Bob, de la même entreprise, à temps');

  const kept = await ask({ kind: 'retention', interval: 'week', steps: 3, start: 'first_in_period', series: [{}], ...unit });
  const met = (answer) => answer.retention.lines[0].sizes.reduce((sum, n) => sum + (n ?? 0), 0);
  assert.equal(met(kept), 3);
  const ever = await ask({ kind: 'retention', interval: 'week', steps: 3, start: 'first_ever', series: [{ events: ['Achat'] }], ...unit });
  assert.equal(met(ever), 2, 'Acme n’achète pour la première fois qu’une fois, quel que soit l’acheteur');
  assert.equal(met(await ask({ kind: 'retention', interval: 'week', steps: 3, start: 'first_ever', series: [{ events: ['Achat'] }] })), 3, 'des personnes : Ana, Bob et Dan');
});

test('derrière un nombre de groupes, des groupes', async () => {
  const trend = { kind: 'trends', series: [{ events: ['Achat'], math: 'visitors', group: 'entreprise' }, { events: ['Achat'], math: 'visitors' }] };
  const found = await behind(trend, { id: 'A' });
  assert.deepEqual([firms(found), found.total, found.anonymous, found.people], ['acme cube', 2, 0, []]);
  const people = await behind(trend, { id: 'B' });
  assert.deepEqual([people.groups, people.people.map((one) => one.user).sort(), people.anonymous], [null, ['ana', 'bob', 'dan'], 1]);
  const steps = { kind: 'funnel', across: 'visitor', group: 'entreprise', window: { n: 14, unit: 'day' }, series: [{ events: ['Panier'] }, { events: ['Achat'] }] };
  assert.equal(firms(await behind(steps, { id: 'A', missed: true })), 'brio');
  assert.match(await refused(400, 'POST', at(site, 'cohorts'), { name: 'x', from: { insight: { query: { period: PERIOD, ...trend }, point: { id: 'A' } } } }), /groupes/);
});

test('la fiche d’un groupe : ses personnes, son fil, ses propriétés', async () => {
  const project = await shop();
  const id = await idOf('acme', project);
  const file = await ok('GET', at(project, `groups/${id}`));
  assert.deepEqual([file.type, file.key, file.name, file.recent.sessions, file.recent.visitors, file.recent.partial], ['entreprise', 'acme', 'Acme SA', 4, 2, false]);
  assert.deepEqual(file.recent.people.map((one) => one.user), ['bob', 'ana']);
  const feed = await ok('GET', at(project, `groups/${id}/events?limit=2`));
  assert.deepEqual(feed.events.map((one) => [one.name, one.user]), [[null, 'bob'], ['Achat', 'ana']]);
  const rest = await ok('GET', at(project, `groups/${id}/events?cursor=${feed.next_cursor}`));
  assert.deepEqual(rest.events.map((one) => one.name), ['Achat', 'Panier', null]);
  assert.equal(rest.next_cursor, null);

  const changed = await ok('PATCH', at(project, `groups/${id}`), { set: { offre: 'libre', ville: 'Pau' }, unset: ['postes'] });
  assert.deepEqual(changed.traits, { name: 'Acme SA', offre: 'libre', ville: 'Pau' });
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ events: ['Achat'] }], ...only(of('offre', 'pro')) }, project)), [[0]], 'la correction vaut pour les visites passées');
  assert.match(await refused(400, 'PATCH', at(project, `groups/${id}`), { set: { ip: '203.0.113.7' } }), /adresse IP/);

  // Et la fiche d'une personne, ses groupes.
  const [ana] = (await ok('GET', at(project, 'visitors?q=ana'))).visitors;
  const own = await ok('GET', at(project, `visitors/${ana.id}`));
  assert.deepEqual(own.groups.map(({ id: one, type, type_name, name }) => [one, type, type_name, name]), [[id, 'entreprise', 'entreprise', 'Acme SA']]);
  assert.equal(own.groups[0].last_seen.slice(0, 10), new Date(NOW - 12 * DAY).toISOString().slice(0, 10), 'son dernier passage, pas celui de Bob');
  const [dan] = (await ok('GET', at(project, 'visitors?q=dan'))).visitors;
  assert.deepEqual((await ok('GET', at(project, `visitors/${dan.id}`))).groups, []);

  // La copie d'une personne les nomme aussi.
  const copy = await fetch(`${process.env.SYNALYSE_DEV_URL || 'http://127.0.0.1:8292'}${at(project, `visitors/${ana.id}/export`)}`, { headers: { cookie } });
  const rows = (await copy.text()).trimEnd().split('\n').map((line) => JSON.parse(line)).filter((row) => row.type === 'event');
  assert.deepEqual(rows.map((row) => row.groups), [{ entreprise: 'acme' }, { entreprise: 'acme' }, { entreprise: 'acme' }]);
  assert.ok(!('group_0' in rows[0]));

  await ok('DELETE', at(project, `groups/${id}`));
  await refused(404, 'GET', at(project, `groups/${id}`));
  await refused(404, 'DELETE', at(project, `groups/${id}`));
  const left = await behind({ kind: 'trends', series: [{ math: 'visitors', group: 'entreprise' }] }, { id: 'A' }, project);
  assert.deepEqual([firms(left), left.total, left.anonymous], ['brio cube', 2, 1], 'il compte encore, sans nom');
});

test('un type se nomme, se retire, et revient à zéro', async () => {
  const project = await shop();
  const [type] = (await ok('PATCH', at(project, 'groups/types/entreprise'), { name: ' Clients ' })).types;
  assert.deepEqual(type, { key: 'entreprise', name: 'Clients', groups: 3 });
  await refused(404, 'PATCH', at(project, 'groups/types/club'), { name: 'x' });
  assert.deepEqual((await ok('DELETE', at(project, 'groups/types/entreprise'))).types, []);
  const query = { kind: 'trends', series: [{ math: 'visitors', group: 'entreprise' }] };
  assert.match(await refused(400, 'POST', at(project, 'insights/preview'), { period: PERIOD, ...query }), /entreprise/);
  // Un autre type prend sa place sans hériter de ses événements.
  await track(project.public_key, [{ t: 'pageview', u: 'https://demo.test/' }], { distinct: 'u:eve', extra: { g: { club: 'judo' } } });
  await eventually(() => ok('GET', at(project, 'groups/types')), (r) => r.types.length === 1);
  const today = { period: { from: on(45), to: on(0) } };
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ math: 'visitors', group: 'club' }], ...today }, project)), [[1]]);
  const { entries } = await ok('GET', `${API}/orgs/${project.org_id}/audit?limit=50&project=${project.id}`);
  assert.deepEqual(entries.map((one) => one.action).filter((one) => one.startsWith('group')), ['group_type.delete', 'group_type.update']);
});

test('le traceur nomme les groupes d’un envoi ; un sixième type est ignoré', async () => {
  const project = await newProject(cookie);
  const g = Object.fromEntries(['entreprise', 'club', 'equipe', 'agence', 'ecole', 'sixieme'].map((kind) => [kind, `${kind}-1`]));
  await track(project.public_key, [{ t: 'pageview', u: 'https://demo.test/' }], { distinct: 'u:eve', extra: { g, gs: { club: { name: 'Judo', ville: 'Pau' } } } });
  const { types } = await eventually(() => ok('GET', at(project, 'groups/types')), (r) => r.types.length === 5);
  assert.equal(types.length, 5);
  const [club] = await eventually(async () => (types.some((one) => one.key === 'club') ? (await ok('GET', at(project, 'groups?type=club'))).groups : [{}]), (list) => list.length);
  if (club.key) assert.deepEqual([club.name, club.traits], ['Judo', { name: 'Judo', ville: 'Pau' }]);
  // Un message sur un groupe seul ne compte pas de visite.
  await track(project.public_key, [{ t: 'person', u: 'https://demo.test/' }], { distinct: 'u:eve', extra: { g: { [types[0].key]: 'autre' }, gs: { [types[0].key]: { name: 'Autre' } } } });
  await eventually(() => ok('GET', at(project, `groups?type=${types[0].key}`)), (r) => r.groups.length === 2);
  const seen = await ask({ kind: 'trends', series: [{ math: 'total' }], period: { from: on(0), to: on(0) } }, project);
  assert.equal(seen.lines[0].total, 1);
});

test('les cinq places prises, un type retiré rend la sienne : le suivant y compte dès sa première visite', async () => {
  const project = await newProject(cookie);
  const u = 'https://demo.test/';
  const say = (g, user) => track(project.public_key, [{ t: 'pageview', u }], { distinct: `u:${user}`, extra: { g } });
  const held = (n) => eventually(() => ok('GET', at(project, 'groups/types')), (r) => r.types.length === n);
  await say(Object.fromEntries(['entreprise', 'club', 'equipe', 'agence', 'ecole'].map((kind) => [kind, `${kind}-1`])), 'eve');
  await held(5);
  await ok('DELETE', at(project, 'groups/types/club'));
  await say({ foyer: 'f-1' }, 'fanny');
  const { types } = await held(5);
  assert.ok(types.some((one) => one.key === 'foyer'), JSON.stringify(types));
  const count = async (group) => lines(await ask({ kind: 'trends', series: [{ math: 'visitors', group }], period: { from: on(0), to: on(0) } }, project));
  assert.deepEqual(await count('foyer'), [[1]], 'sa première visite, et aucune du type d’avant');
  assert.deepEqual(await count('ecole'), [[1]]);
});

test('une place reprise lit l’histoire importée de son nouveau type, et rien de l’ancien', async () => {
  const project = await newProject(cookie);
  const five = Object.fromEntries(['entreprise', 'club', 'equipe', 'agence', 'ecole'].map((kind) => [kind, `${kind}-1`]));
  const send = (...events) => importEvents({ cookie }, project.id, events).then((res) => assert.equal(res.body.accepted, events.length, JSON.stringify(res.body)));
  await send(deed('eve', null, null, 20, 0, { groups: five }));
  await ok('DELETE', at(project, 'groups/types/entreprise'));
  await send(...[3, 6, 9].map((day) => deed(`fan-${day}`, null, null, day, 0, { groups: { foyer: `f-${day}` } })));
  const total = async (group) => lines(await ask({ kind: 'trends', series: [{ math: 'visitors', group }] }, project));
  assert.deepEqual([await total('foyer'), await total('club')], [[[3]], [[1]]]);
  const [last] = (await ok('GET', at(project, 'groups?type=foyer'))).groups;
  const file = await ok('GET', at(project, `groups/${last.id}`));
  assert.deepEqual([file.key, file.recent.sessions, file.recent.people.map((one) => one.user)], ['f-3', 1, ['fan-3']]);
  assert.equal((await ok('GET', at(project, `groups/${last.id}/events`))).events.length, 1);

  // Le même type, retiré puis renvoyé : ses anciennes visites ne reviennent pas avec lui.
  await ok('DELETE', at(project, 'groups/types/foyer'));
  await send(deed('fan-3', null, null, 2, 0, { groups: { foyer: 'f-3' } }));
  assert.deepEqual(await total('foyer'), [[1]]);
  const [again] = (await ok('GET', at(project, 'groups?type=foyer'))).groups;
  assert.equal((await ok('GET', at(project, `groups/${again.id}/events`))).events.length, 1);
  const [fan] = (await ok('GET', at(project, 'visitors?q=fan-9'))).visitors;
  assert.deepEqual((await ok('GET', at(project, `visitors/${fan.id}`))).groups, []);
});

test('dans un entonnoir et une rétention, ce qu’on demande à une entreprise porte sur elle, pas sur sa voisine', async () => {
  const project = await newProject(cookie);
  // Vic, dans la même visite, agit pour Acme puis pour Brio ; Zoé pour Cube, qui n'a pas de fiche complète.
  const act = (user, firm, offre, n, minutes, more = {}) => deed(user, firm, n, 10, minutes / 60, { ...(offre ? { group_traits: { entreprise: { offre } } } : {}), ...more });
  await importEvents({ cookie }, project.id, [
    act('vic', 'acme', 'pro', 'Panier', 0), act('vic', 'acme', 'pro', 'Achat', 2), act('vic', 'brio', 'libre', 'Panier', 4), act('vic', 'brio', 'libre', 'Achat', 6),
    act('zoe', 'cube', null, 'Panier', 0, { p: { montant: 5 } }), act('zoe', 'cube', null, 'Achat', 1),
  ]);
  const group = 'entreprise';
  const funnel = { kind: 'funnel', across: 'visitor', group, window: { n: 7, unit: 'day' }, series: [{ events: ['Panier'] }, { events: ['Achat'] }] };
  const kept = { kind: 'retention', interval: 'week', steps: 2, start: 'first_in_period', series: [{}], group };
  const counted = async (more) => [
    (await ask({ ...funnel, ...more }, project)).funnel.lines[0].reached[0],
    (await ask({ ...kept, ...more }, project)).retention.lines[0].sizes.reduce((sum, n) => sum + (n ?? 0), 0),
    (await ask({ kind: 'trends', series: [{ math: 'visitors', group }], ...more }, project)).lines[0].total,
  ];
  const big = { on: 'event', key: 'montant', op: 'gt', values: ['1'] };
  const any = (...filters) => ({ where: { groups: [{ filters, match: 'any' }] } });
  assert.deepEqual(await counted({}), [3, 3, 3]);
  assert.deepEqual(await counted(only(of('offre', 'pro'))), [1, 1, 1]);
  assert.deepEqual(await counted(only(of('offre', 'pro', 'is_not'))), [2, 2, 2], 'Brio et Cube, qui n’a pas d’offre');
  assert.deepEqual(await counted(only(of('offre', undefined, 'not_set'))), [1, 1, 1]);
  assert.deepEqual(await counted(any(of('offre', 'pro'), big)), [2, 2, 2], 'Acme par son offre, Cube par son montant');
  assert.deepEqual((await counted(only(of('offre', 'pro'), big))).slice(0, 2), [0, 0]);
  assert.deepEqual((await counted({ where: { match: 'any', groups: [{ filters: [of('offre', 'pro')] }, { filters: [of('$key', 'cube'), big] }] } })).slice(0, 2), [2, 2]);
  const entered = (path) => ({ on: 'session', key: 'entry', op: 'is', values: [path] });
  assert.deepEqual(await counted(only(of('offre', 'pro'), entered('/boutique'))), [1, 1, 1]);
  assert.deepEqual(await counted(only(of('offre', 'pro'), entered('/ailleurs'))), [0, 0, 0]);
  const found = await behind({ ...funnel, ...only(of('offre', 'pro')) }, { id: 'A' }, project);
  assert.deepEqual([firms(found), found.total], ['acme', 1]);
});

test('des tranches rangent les nombres du type demandé, même si une condition en lit un autre', async () => {
  const project = await newProject(cookie);
  const events = Array.from({ length: 40 }, (_, i) => deed(`u${i}`, null, 'Achat', 3 + (i % 20), 0, { groups: { club: i % 2 ? 'judo' : 'aviron', entreprise: `e-${i}` }, group_traits: { entreprise: { postes: (i + 1) * 10 } } }));
  await importEvents({ cookie }, project.id, events);
  const bins = { series: [{ math: 'visitors', group: 'entreprise' }], breakdown: { by: [{ on: 'group', key: 'entreprise:postes' }], bins: 4 } };
  const plain = lines(await ask({ kind: 'trends', ...bins }, project));
  assert.equal(plain.length, 4);
  assert.deepEqual(lines(await ask({ kind: 'trends', ...bins, ...only({ on: 'group', key: 'club:$key', op: 'set' }) }, project)), plain);
});

test('parler d’un groupe n’est pas une visite : sa première fois attend quelqu’un', async () => {
  const project = await newProject(cookie);
  const told = (day, more) => ({ ...deed('ana', 'acme', null, day), ...more });
  const res = await importEvents({ cookie }, project.id, [told(30, { t: 'person', group_traits: { entreprise: { offre: 'pro' } } })]);
  assert.deepEqual([res.body.accepted, res.body.rejected], [1, 0], 'pris en compte, donc pas refusé');
  assert.deepEqual((await listed(project)).map((one) => [one.key, one.first_seen]), [['acme', null]]);
  await importEvents({ cookie }, project.id, [told(5)]);
  const [acme] = await listed(project);
  assert.equal(acme.first_seen.slice(0, 10), new Date(NOW - 5 * DAY).toISOString().slice(0, 10));
  const cycle = await ask({ kind: 'lifecycle', interval: 'week', series: [{ group: 'entreprise' }] }, project);
  assert.equal(cycle.lines.find((line) => line.id === 'new').total, 1, 'nouvelle le jour où quelqu’un vient');
});

test('supprimer une fiche ne change aucun nombre, et le site peut la recréer', async () => {
  const project = await shop();
  const ever = { kind: 'retention', interval: 'week', steps: 2, start: 'first_ever', series: [{}], group: 'entreprise' };
  const asked = (query) => ok('POST', at(project, 'insights/preview?refresh=true'), { period: PERIOD, ...query });
  const read = async () => [
    (await asked(ever)).retention.lines[0].sizes, lines(await asked({ kind: 'lifecycle', interval: 'week', series: [{ group: 'entreprise' }] })),
    lines(await asked({ kind: 'trends', series: [{ math: 'visitors', group: 'entreprise' }] })),
  ];
  const before = await read();
  await ok('DELETE', at(project, `groups/${await idOf('brio', project)}`));
  assert.deepEqual(await read(), before);
  assert.deepEqual((await listed(project)).map((one) => one.key), ['cube', 'acme']);
  assert.equal((await ok('GET', at(project, 'groups/types'))).types[0].groups, 2);
  const names = (await ok('GET', at(project, `insights/catalog/values?on=group&key=${encodeURIComponent('entreprise:$key')}`))).values.map((one) => one.value).sort();
  assert.deepEqual(names, ['acme', 'cube']);
  await importEvents({ cookie }, project.id, [deed('cleo', 'brio', null, 1)]);
  const [back] = await listed(project);
  assert.deepEqual([back.key, back.name, back.traits], ['brio', 'brio', {}], 'vide, sous sa clé');
  assert.equal(back.first_seen.slice(0, 10), new Date(NOW - 20 * DAY).toISOString().slice(0, 10), 'et il est venu il y a longtemps');
  assert.equal((await ok('DELETE', at(project, 'groups/types/entreprise'))).types.length, 0);
});

test('des types inventés à chaque message n’en prennent la place d’aucun', async () => {
  const project = await newProject(cookie);
  const names = ['entreprise', 'club', 'equipe', 'agence', 'ecole'];
  await track(project.public_key, [{ t: 'pageview', u: 'https://demo.test/' }], { distinct: 'u:eve', extra: { g: Object.fromEntries(names.map((kind) => [kind, '1'])) } });
  await eventually(() => ok('GET', at(project, 'groups/types')), (r) => r.types.length === 5);
  const events = Array.from({ length: 40 }, (_, i) => ({ t: 'event', n: 'Essai', u: 'https://demo.test/', p: { $groups: { [`faux${i}`]: 'x', club: '1' } } }));
  await track(project.public_key, events, { distinct: 'u:eve' });
  const count = () => ask({ kind: 'trends', series: [{ events: ['Essai'] }], period: { from: on(0), to: on(0) }, ...only({ on: 'group', key: 'club:$key', op: 'is', values: ['1'] }) }, project);
  await eventually(async () => lines(await ok('POST', at(project, 'insights/preview?refresh=true'), { kind: 'trends', series: [{ events: ['Essai'] }], period: { from: on(0), to: on(0) } })), (r) => r[0]?.[0] === 40);
  assert.deepEqual(lines(await count()), [[40]]);
  assert.deepEqual((await ok('GET', at(project, 'groups/types'))).types.map((one) => one.key).sort(), [...names].sort());
});

test('une action nomme son groupe elle-même, sans changer les autres', async () => {
  const project = await newProject(cookie);
  const u = 'https://demo.test/';
  await track(project.public_key, [{ t: 'event', n: 'Achat', u }, { t: 'event', n: 'Achat', u, p: { $groups: { entreprise: 'brio' }, montant: 3 } }], { distinct: 'u:eve', extra: { g: { entreprise: 'acme', club: 'judo' } } });
  const by = (kind) => ask({ kind: 'trends', series: [{ events: ['Achat'] }], breakdown: { by: [{ on: 'group', key: `${kind}:$key` }] }, period: { from: on(0), to: on(0) } }, project);
  await eventually(() => ok('GET', at(project, 'groups/types')), (r) => r.types.reduce((sum, one) => sum + one.groups, 0) === 3);
  assert.deepEqual(lines(await by('entreprise')), [['acme', 1], ['brio', 1]]);
  assert.deepEqual(lines(await by('club')), [['judo', 2]]);
  const [eve] = (await ok('GET', at(project, 'visitors?q=eve'))).visitors;
  const { events } = await ok('GET', at(project, `visitors/${eve.id}/events`));
  assert.deepEqual(events.map((one) => one.props ?? {}).filter((props) => '$groups' in props), []);
});

test('sans bandeau, aucun groupe', async () => {
  const project = await newProject(cookie, { exempt: true });
  await track(project.public_key, [{ t: 'pageview', u: 'https://demo.test/' }], { extra: { g: { entreprise: 'acme' }, gs: { entreprise: { name: 'Acme' } } } });
  await eventually(() => ok('GET', at(project, `stats/summary?from=${on(0)}&to=${on(0)}`)), (r) => r.pageviews === 1);
  await importEvents({ cookie }, project.id, ACTS.slice(0, 2).map(({ day, ...act }) => act));
  assert.deepEqual((await ok('GET', at(project, 'groups/types'))).types, []);
  await refused(403, 'GET', at(project, 'groups?type=entreprise'));
  await refused(403, 'POST', at(project, 'insights/preview'), { kind: 'trends', series: [{ math: 'visitors', group: 'entreprise' }], period: PERIOD });
});

test('passé sans bandeau, un site ne dit plus combien de groupes il a', async () => {
  const project = await shop();
  await ok('PATCH', `${API}/projects/${project.id}`, { exempt_mode: true });
  assert.deepEqual((await ok('GET', at(project, 'groups/types'))).types, [{ key: 'entreprise', name: '', groups: null }]);
  assert.deepEqual((await ok('DELETE', at(project, 'groups/types/entreprise'))).types, [], 'il peut encore le retirer');
});

test('qui voit les groupes et qui les change', async () => {
  const project = await shop();
  const id = await idOf('acme', project);
  const token = async (scope) => ({ token: (await newToken(cookie, project.id, scope)).token });
  const [reader, people, chief] = [await token('read'), await token('read_personal'), await token('admin')];
  const query = { kind: 'trends', series: [{ math: 'visitors', group: 'entreprise' }], period: PERIOD };
  await ok('GET', at(project, 'groups/types'), undefined, reader);
  for (const path of ['groups?type=entreprise', `groups/${id}`, `groups/${id}/events`, 'insights/catalog/properties?on=group&group=entreprise', 'insights/catalog/values?on=group&key=entreprise:offre']) {
    await refused(403, 'GET', at(project, path), undefined, reader);
    await ok('GET', at(project, path), undefined, people);
  }
  await refused(403, 'POST', at(project, 'insights/people'), { query, point: { id: 'A' } }, reader);
  for (const [method, path, body] of [['PATCH', `groups/${id}`, { set: { a: 1 } }], ['DELETE', `groups/${id}`], ['PATCH', 'groups/types/entreprise', { name: 'x' }], ['DELETE', 'groups/types/entreprise']]) {
    await refused(403, method, at(project, path), body, people);
  }
  await ok('PATCH', at(project, `groups/${id}`), { set: { note: 'secret-de-acme' } }, chief);
  const { entries } = await ok('GET', `${API}/orgs/${project.org_id}/audit?limit=50&project=${project.id}`);
  const [entry] = entries.filter((one) => one.action === 'group.update');
  assert.deepEqual(entry.after, { properties: ['note'] });
  assert.ok(!JSON.stringify(entries).includes('secret-de-acme'));
  const other = await login('autre@synalyse.test');
  await refused(404, 'GET', at(project, `groups/${id}`), undefined, { cookie: other });
  await refused(404, 'GET', at(site, `groups/${await idOf('brio', project)}`.replace(/\d+$/, '1')));
});

test('le catalogue propose les propriétés et les valeurs des groupes', async () => {
  const { properties } = await ok('GET', at(site, 'insights/catalog/properties?on=group&group=entreprise'));
  assert.deepEqual(properties.map((one) => [one.key, one.numeric]).sort(), [['name', false], ['offre', false], ['postes', true]]);
  const values = async (key) => (await ok('GET', at(site, `insights/catalog/values?on=group&key=${encodeURIComponent(`entreprise:${key}`)}`))).values.map((one) => one.value).sort();
  assert.deepEqual(await values('offre'), ['libre', 'pro']);
  assert.deepEqual(await values('$name'), ['Acme SA', 'Brio', 'cube']);
  assert.deepEqual(await values('$key'), ['acme', 'brio', 'cube']);
  await refused(400, 'GET', at(site, 'insights/catalog/properties?on=group'));
  await refused(400, 'GET', at(site, 'insights/catalog/values?on=group&key=offre'));
});

test('ce qu’une analyse refuse, et pourquoi', async () => {
  for (const [query, why] of [
    [{ kind: 'trends', series: [{ math: 'sessions', group: 'entreprise' }] }, /à la place de visiteurs/],
    [{ kind: 'trends', series: [{ math: 'first_ever', group: 'entreprise' }] }, /à la place de visiteurs/],
    [{ kind: 'trends', series: [{ math: 'visitors', group: 'club' }] }, /club/],
    [{ kind: 'trends', series: [{}], breakdown: { by: [{ on: 'group', key: 'offre' }] } }, /./],
    [{ kind: 'funnel', group: 'entreprise', series: [{ page: '/' }, { page: '/b' }] }, /d'une visite à l'autre/],
    [{ kind: 'funnel', across: 'visitor', group: 'entreprise', series: [{ events: ['Panier'], math: 'first_ever' }, { page: '/b' }] }, /première fois/],
    [{ kind: 'retention', series: [{ group: 'entreprise' }] }, /toute l'analyse/],
  ]) assert.match(await refused(400, 'POST', at(site, 'insights/preview'), { period: PERIOD, ...query }), why, JSON.stringify(query));
  assert.match(await refused(400, 'POST', at(site, 'cohorts/preview'), { rules: { groups: [{ rules: [{ kind: 'did', what: { events: ['Achat'], filters: [of('offre', 'pro')] } }] }] } }), /groupe/);
});

test('un lien ne montre des groupes qu’avec un accord', async () => {
  const project = await shop();
  for (const query of [
    { kind: 'trends', period: PERIOD, series: [{ math: 'visitors', group: 'entreprise' }] },
    { kind: 'trends', period: PERIOD, series: [{}], breakdown: { by: [{ on: 'group', key: 'entreprise:$name' }] } },
    { kind: 'trends', period: PERIOD, series: [{}], ...only(of('offre', 'pro')) },
  ]) {
    const saved = await ok('POST', at(project, 'insights'), { name: 'Entreprises', query });
    const { share: link } = await ok('POST', at(project, 'shares'), { insight_id: saved.id, locked: false });
    const report = () => call('GET', `${API}/shared/${link.token}/tiles/t1/report`);
    assert.equal((await report()).status, 404, JSON.stringify(query));
    const [seen] = (await ok('GET', at(project, `shares?insight=${saved.id}`))).shares;
    await ok('PUT', at(project, `shares/${link.id}/approvals/${seen.sensitive[0].seal}`));
    assert.equal((await report()).status, 200);
  }
});

test('un même navigateur, plusieurs entreprises : chaque action reste dans la sienne', async () => {
  const project = await newProject(cookie);
  const both = [deed('ana', 'acme', 'Achat', 2), deed('ana', 'brio', 'Achat', 2, 0.2), deed('ana', null, 'Achat', 2, 0.3)];
  const res = await importEvents({ cookie }, project.id, both);
  assert.equal(res.body.accepted, 3);
  const by = { breakdown: { by: [{ on: 'group', key: 'entreprise:$key' }] } };
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ events: ['Achat'] }], ...by }, project)), [['', 1], ['acme', 1], ['brio', 1]]);
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ events: ['Achat'], math: 'visitors', group: 'entreprise' }] }, project)), [[2]]);
  assert.deepEqual(lines(await ask({ kind: 'trends', series: [{ events: ['Achat'], math: 'visitors' }] }, project)), [[1]]);
});
