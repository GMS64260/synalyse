// Cohortes (docs/cohortes.md) : leurs règles, leurs listes, et ce qui les lit.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { randomUUID } from 'node:crypto';
import { API, BROWSER, call, dayIn, eventually, importEvents, login, newProject, newToken, track } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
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
/** Range des personnes. Un 503 se rejoue, comme le contrat le demande : d'autres essais tiennent le budget d'admission au même moment. */
async function arrange(project, list, body) {
  for (let i = 0; ; i += 1) {
    const res = await call('POST', at(project, `cohorts/${list}/people`), { cookie, body });
    if (res.status !== 503 || i === 10) return res;
    await new Promise((r) => setTimeout(r, Number(res.headers.get('retry-after') ?? 1) * 1000));
  }
}
async function sql(text) {
  const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse', '-d', DB, '-v', 'ON_ERROR_STOP=1', '-qAt', '-f', '-'], { stdio: ['pipe', 'pipe', 'inherit'] });
  let out = '';
  child.stdout.on('data', (d) => { out += d; });
  child.stdin.end(text);
  assert.equal(await new Promise((resolve) => child.on('close', resolve)), 0);
  return out.trim();
}

const on = (day) => dayIn('Europe/Paris', new Date(NOW - day * DAY));
const buy = { events: ['Achat'] };
const cart = { events: ['Panier'] };
const did = (more = {}) => ({ kind: 'did', what: buy, ...more });
const plan = (value, op = 'is') => ({ kind: 'person', filter: { on: 'person', key: 'offre', op, values: [value] } });
const all = (...rules) => ({ groups: [{ rules }] });
const any = (...rules) => ({ groups: [{ match: 'any', rules }] });
const inside = (cohort, not = false) => ({ kind: 'cohort', cohort, not });
const where = (key, value = 'in', op = 'is') => ({ on: 'cohort', key: String(key), op, values: [value] });

/** Une action datée : `day` jours avant maintenant, `later` heures après. */
const deed = (user, name, day, later = 0, extra = {}) => ({
  ts: NOW - day * DAY + later * HOUR, visitor: `v-${user}`, user, u: 'https://demo.test/boutique',
  ...(name ? { t: 'event', n: name } : {}), ...extra,
});
const PEOPLE = [
  // Ada achète il y a quarante jours, puis il y a cinq.
  deed('ada', null, 40, 0, { traits: { offre: 'pro' } }), deed('ada', 'Achat', 40), deed('ada', null, 5), deed('ada', 'Achat', 5),
  // Ben achète une fois, il y a vingt jours.
  deed('ben', null, 20, 0, { traits: { offre: 'libre' } }), deed('ben', 'Achat', 20),
  // Cam vient cinq jours de suite sans rien acheter.
  ...[5, 4, 3, 2, 1].map((day) => deed('cam', null, day, 0, { traits: { offre: 'libre' } })),
  // Dan met au panier, puis achète deux fois, deux heures après.
  deed('dan', null, 3, 0, { traits: { offre: 'pro' } }), deed('dan', 'Panier', 3), deed('dan', 'Achat', 3, 2), deed('dan', 'Achat', 3, 2.2, { ts: NOW - 3 * DAY + 2.2 * HOUR }),
  // Un anonyme achète aussi : il n'est d'aucune cohorte.
  { ts: NOW - 2 * DAY, visitor: 'inconnu', u: 'https://demo.test/', t: 'event', n: 'Achat' },
];

/** Un site avec ces personnes, et Eva, que le site a nommée sans qu'elle vienne jamais. */
async function shop() {
  const project = await newProject(cookie);
  const res = await importEvents({ cookie }, project.id, PEOPLE);
  assert.deepEqual([res.body.accepted, res.body.rejected], [PEOPLE.length, 0]);
  await track(project.public_key, [{ t: 'person', u: 'https://demo.test/' }], { ua: `${BROWSER} Eva`, distinct: 'u:eva', extra: { tr: { offre: 'aucune' } } });
  await eventually(() => ok('GET', at(project, 'visitors')), (r) => r.total === 5);
  return project;
}
const names = (list) => list.map((one) => one.user).sort().join(' ');
/** Ce que ces règles réunissent maintenant. */
const tried = async (rules, project = site) => {
  const res = await ok('POST', at(project, 'cohorts/preview'), { rules });
  assert.deepEqual([res.total, res.anonymous], [res.people.length, 0]);
  return names(res.people);
};
/** Une cohorte, une fois calculée. */
const settled = (id, project = site) => eventually(() => ok('GET', at(project, `cohorts/${id}`)), (one) => !one.pending && one.computed_at, { timeout: 30_000 });
async function make(rules, name = 'Cohorte', project = site) {
  const { id, pending } = await ok('POST', at(project, 'cohorts'), { name, rules });
  assert.equal(pending, true);
  const one = await settled(id, project);
  assert.equal(one.error, null);
  return one;
}
const members = async (id, project = site) => {
  const res = await ok('GET', at(project, `visitors?cohort=${id}`));
  assert.equal(res.total, res.visitors.length);
  return names(res.visitors);
};
const id = async (user, project = site) => (await ok('GET', at(project, `visitors?q=${user}`))).visitors.find((one) => one.user === user).id;

before(async () => {
  cookie = await login();
  site = await shop();
});

test('avoir fait, ou non, tant de fois, pendant tel temps', async () => {
  for (const [why, rule, expected] of [
    ['un jour ou l’autre', did(), 'ada ben dan'],
    ['jamais : Eva n’est pas même venue', did({ not: true }), 'cam eva'],
    ['trente jours', did({ when: { days: 30 } }), 'ada ben dan'],
    ['dix jours', did({ when: { days: 10 } }), 'ada dan'],
    ['pas depuis dix jours', did({ when: { days: 10 }, not: true }), 'ben cam eva'],
    ['deux fois', did({ times: { op: 'at_least', n: 2 } }), 'ada dan'],
    ['deux fois en dix jours', did({ times: { op: 'at_least', n: 2 }, when: { days: 10 } }), 'dan'],
    ['une fois tout juste', did({ times: { op: 'exactly', n: 1 } }), 'ben'],
    ['une fois au plus, jamais compris', did({ times: { op: 'at_most', n: 1 } }), 'ben cam eva'],
    ['plus d’une fois, dit à l’envers', did({ times: { op: 'at_most', n: 1 }, not: true }), 'ada dan'],
    ['entre deux dates', did({ when: { from: on(25), to: on(15) } }), 'ben'],
    ['depuis une date', did({ when: { from: on(6) } }), 'ada dan'],
    ['cinq visites', { kind: 'did', what: {}, times: { op: 'at_least', n: 5 } }, 'cam'],
    ['une page', { kind: 'did', what: { page: '/boutique' } }, 'ada ben cam dan'],
    ['une page que personne n’a vue', { kind: 'did', what: { page: '/rien' }, not: true }, 'ada ben cam dan eva'],
  ]) assert.equal(await tried(all(rule)), expected, why);
});

test('premières fois, arrêts, retours, assiduité et enchaînements', async () => {
  const then = (within, more) => ({ kind: 'then', what: cart, next: buy, within, ...more });
  const regular = (least, of, unit, more) => ({ kind: 'regular', what: {}, least, of, unit, ...more });
  for (const [why, rule, expected] of [
    ['premier achat en dix jours', { kind: 'first', what: buy, when: { days: 10 } }, 'dan'],
    ['première visite en trente jours', { kind: 'first', what: {}, when: { days: 30 } }, 'ben cam dan'],
    ['première visite entre deux dates', { kind: 'first', what: {}, when: { from: on(45), to: on(15) } }, 'ada ben'],
    ['pas leur premier achat', { kind: 'first', what: buy, when: { days: 10 }, not: true }, 'ada ben cam eva'],
    ['plus d’achat depuis dix jours', { kind: 'stopped', what: buy, days: 10 }, 'ben'],
    ['depuis dix jours, après un achat dans les onze d’avant', { kind: 'stopped', what: buy, days: 10, before: 11 }, 'ben'],
    ['depuis dix jours, après un achat dans les dix d’avant', { kind: 'stopped', what: buy, days: 10, before: 10 }, ''],
    ['de retour après trente jours', { kind: 'resumed', what: buy, days: 10, gap: 30 }, 'ada'],
    ['après trente-cinq jours : pas davantage', { kind: 'resumed', what: buy, days: 10, gap: 35 }, ''],
    ['de retour, mais pas ces derniers jours', { kind: 'resumed', what: buy, days: 4, gap: 30 }, ''],
    ['quatre jours sur sept', regular(4, 7, 'day'), 'cam'],
    ['deux visites dans la journée', regular(1, 7, 'day', { times: 2 }), 'dan'],
    ['deux mois sur deux', regular(2, 2, 'month'), 'ada'],
    ['une semaine sur une', regular(1, 1, 'week'), 'ada cam dan'],
    ['panier puis achat le même jour', then({ n: 1, unit: 'day' }), 'dan'],
    ['en une heure : trop tard', then({ n: 1, unit: 'hour' }), ''],
    ['l’inverse n’arrive jamais', { ...then({ n: 1, unit: 'day' }), what: buy, next: cart }, ''],
    ['sans l’enchaîner', then({ n: 1, unit: 'day' }, { not: true }), 'ada ben cam eva'],
  ]) assert.equal(await tried(all(rule)), expected, why);
});

test('fiche, groupes et cohortes citées se combinent', async () => {
  assert.equal(await tried(all(plan('pro'))), 'ada dan');
  assert.equal(await tried(all(plan('pro', 'is_not'), did())), 'ben');
  assert.equal(await tried(any(plan('aucune'), did({ when: { days: 10 } }))), 'ada dan eva');
  const split = { match: 'any', groups: [{ rules: [plan('pro'), did({ when: { days: 4 } })] }, { rules: [plan('libre'), did({ not: true })] }] };
  assert.equal(await tried(split), 'cam dan', 'l’un ou l’autre groupe');
  assert.equal(await tried({ ...split, match: 'all' }), '');

  const buyers = await make(all(did()), 'Acheteurs');
  assert.deepEqual([buyers.kind, buyers.people, await members(buyers.id)], ['rules', 3, 'ada ben dan']);
  assert.equal(await tried(all(inside(buyers.id), plan('pro'))), 'ada dan');
  assert.equal(await tried(all(inside(buyers.id, true))), 'cam eva');
  const pros = await make(all(inside(buyers.id), plan('pro')), 'Acheteurs pro');
  const third = await make(all(inside(pros.id)), 'Troisième');
  assert.match(await refused(400, 'POST', at(site, 'cohorts/preview'), { rules: all(inside(third.id)) }), /3 cohortes au plus/);
  assert.match(await refused(400, 'PATCH', at(site, `cohorts/${buyers.id}`), { rules: all(inside(third.id)) }), /tourner en rond/);
  assert.match(await refused(400, 'PATCH', at(site, `cohorts/${third.id}`), { rules: all(inside(third.id)) }), /tourner en rond/);
  assert.match(await refused(400, 'POST', at(site, 'cohorts/preview'), { rules: all(inside(1e9)) }), /n'existe pas/);
  assert.deepEqual((await ok('GET', at(site, `cohorts/${buyers.id}`))).used_by, { cohorts: [{ id: pros.id, name: 'Acheteurs pro' }], insights: 0, dashboards: 0 });
  assert.match(await refused(409, 'DELETE', at(site, `cohorts/${buyers.id}`)), /Acheteurs pro/);
  // Changer la première change les suivantes, d'elles-mêmes.
  await ok('PATCH', at(site, `cohorts/${buyers.id}`), { rules: all(did({ when: { days: 4 } })) });
  await eventually(() => members(third.id), (list) => list === 'dan', { timeout: 60_000 });
  assert.equal(await members(pros.id), 'dan');
});

test('une analyse lit une cohorte : condition, répartition, clics et personnes derrière un nombre', async () => {
  const project = await shop();
  const buyers = await make(all(did()), 'Acheteurs', project);
  const query = (more) => ({ kind: 'trends', period: { from: on(45), to: on(1) }, series: [{ math: 'visitors' }], ...more });
  const total = async (more) => (await ok('POST', at(project, 'insights/preview'), query(more))).lines.map((line) => [line.labels[0] ?? '', line.total]);
  const only = (...filters) => ({ where: { groups: [{ filters }] } });
  assert.deepEqual(await total({}), [['', 5]], 'l’anonyme compte');
  assert.deepEqual(await total(only(where(buyers.id))), [['', 3]]);
  assert.deepEqual(await total(only(where(buyers.id, 'out'))), [['', 2]], 'hors d’une cohorte : l’anonyme aussi');
  assert.deepEqual(await total(only(where(buyers.id, 'in', 'is_not'))), [['', 2]]);
  const split = { breakdown: { by: [{ on: 'cohort', key: String(buyers.id) }] } };
  assert.deepEqual((await total(split)).sort(), [['in', 3], ['out', 2]]);
  const behind = await ok('POST', at(project, 'insights/people'), { query: query(split), point: { id: 'A', labels: ['in'] } });
  assert.equal(names(behind.people), 'ada ben dan');

  const saved = await ok('POST', at(project, 'insights'), { name: 'Acheteurs', query: query(only(where(buyers.id))) });
  assert.equal((await ok('GET', at(project, `cohorts/${buyers.id}`))).used_by.insights, 1);
  const report = async () => (await ok('GET', at(project, `insights/${saved.id}/report`))).lines[0].total;
  assert.equal(await report(), 3);
  // Cam achète : au calcul suivant, la réponse gardée ne vaut plus.
  assert.equal((await importEvents({ cookie }, project.id, [deed('cam', 'Achat', 1, 0.1)])).body.accepted, 1);
  await ok('POST', at(project, `cohorts/${buyers.id}/refresh`));
  await settled(buyers.id, project);
  assert.equal(await members(buyers.id, project), 'ada ben cam dan');
  assert.equal(await report(), 4);

  // Supprimée, l'analyse le dit ; une cohorte inconnue ou mal nommée est refusée.
  await ok('DELETE', at(project, `cohorts/${buyers.id}`));
  assert.match(await refused(400, 'GET', at(project, `insights/${saved.id}/report`)), /n'existe pas, ou plus/);
  await refused(400, 'POST', at(project, 'insights/preview'), query(only({ on: 'cohort', key: 'abc', op: 'is', values: ['in'] })));
  await refused(400, 'POST', at(project, 'insights/preview'), query(only(where(1, 'peut-être'))));
  const other = await make(all(did()), 'Ailleurs');
  assert.match(await refused(400, 'POST', at(project, 'insights/preview'), query(only(where(other.id)))), /n'existe pas, ou plus/, 'celle d’un autre site');
});

test('entonnoir, rétention et parcours lisent aussi une cohorte', async () => {
  const buyers = await make(all(did()), 'Acheteurs');
  const period = { from: on(45), to: on(1) };
  const only = { where: { groups: [{ filters: [where(buyers.id)] }] } };
  const ask = (query) => ok('POST', at(site, 'insights/preview'), { period, ...query });
  const funnel = await ask({ kind: 'funnel', across: 'visitor', series: [{ events: ['$pageview'] }, buy], ...only });
  assert.deepEqual(funnel.funnel.lines[0].reached, [3, 3]);
  const { retention } = await ask({ kind: 'retention', series: [{}], interval: 'week', steps: 6, ...only });
  assert.equal(retention.lines[0].sizes.reduce((sum, size) => sum + (size ?? 0), 0), 3);
  const { paths } = await ask({ kind: 'paths', ...only });
  assert.ok(paths);
  const lives = await ask({ kind: 'lifecycle', series: [{}], interval: 'week', ...only });
  assert.ok(lives.lines.length);
});

test('une liste se remplit d’identifiants, d’une analyse ou d’une autre cohorte', async () => {
  const project = await shop();
  const list = await ok('POST', at(project, 'cohorts'), { name: 'À rappeler', note: 'Vus au salon' });
  assert.deepEqual([list.kind, list.rules, list.people, list.pending], ['list', null, 0, false]);
  const put = async (body) => { const res = await arrange(project, list.id, body); assert.equal(res.status, 200, JSON.stringify(res.body)); return res.body; };
  assert.deepEqual(await put({ add_users: ['ada', ' ben ', 'personne', 'ada'] }), { added: 2, removed: 0, unknown: 1, people: 2 });
  const [ada, cam] = [await id('ada', project), await id('cam', project)];
  assert.deepEqual(await put({ add: [cam, ada, 'x', '1'], remove: [ada, '2'] }), { added: 1, removed: 1, unknown: 2, people: 2 });
  assert.equal(await members(list.id, project), 'ben cam');
  assert.deepEqual((await ok('GET', at(project, `visitors/${cam}`))).cohorts, [{ id: list.id, name: 'À rappeler' }]);
  await refused(400, 'POST', at(project, `cohorts/${list.id}/people`), {});
  assert.match(await refused(400, 'PATCH', at(project, `cohorts/${list.id}`), { rules: all(did()) }), /liste/);

  const copy = await ok('POST', at(project, 'cohorts'), { name: 'Copie', from: { cohort: list.id } });
  assert.deepEqual([copy.kind, copy.people, await members(copy.id, project)], ['list', 2, 'ben cam']);
  await put({ remove: [cam] });
  assert.equal(await members(copy.id, project), 'ben cam', 'la copie ne suit pas');

  const query = { kind: 'trends', period: { from: on(45), to: on(1) }, series: [{ ...buy, math: 'visitors' }] };
  const taken = await ok('POST', at(project, 'cohorts'), { name: 'D’une analyse', from: { insight: { query, point: { id: 'A' } } } });
  assert.equal(await members(taken.id, project), 'ada ben dan');

  const rules = await make(all(did()), 'Par règles', project);
  assert.match(await refused(400, 'POST', at(project, `cohorts/${rules.id}/people`), { add: [cam] }), /suit des règles/);
  // Une cohorte qui cite une liste suit ses changements.
  const cites = await make(all(inside(list.id)), 'Cite la liste', project);
  assert.equal(await members(cites.id, project), 'ben');
  await put({ add_users: ['dan'] });
  await eventually(() => members(cites.id, project), (now) => now === 'ben dan', { timeout: 30_000 });
});

test('une liste reçoit dix mille identifiants à la fois, et un Mio', async () => {
  const project = await newProject(cookie);
  const list = await ok('POST', at(project, 'cohorts'), { name: 'Beaucoup' });
  const many = Array.from({ length: 10_000 }, () => randomUUID());
  const full = await arrange(project, list.id, { add_users: many });
  assert.deepEqual([full.status, full.body], [200, { added: 0, removed: 0, unknown: 10_000, people: 0 }]);
  const over = await arrange(project, list.id, { add_users: [...many, 'une de trop'] });
  assert.deepEqual([over.status, /10000 personnes/.test(over.body.error.message)], [400, true]);
  const heavy = await arrange(project, list.id, { add_users: many.map((one) => one.padEnd(200, 'é')) });
  assert.deepEqual([heavy.status, heavy.body.error.code], [413, 'payload_too_large']);
});

test('une liste nombreuse finit de se remplir sans faire attendre', async () => {
  const project = await newProject(cookie);
  const crowd = Array.from({ length: 5200 }, (_, i) => ({ ts: NOW - DAY, visitor: `v-${i}`, user: `u-${i}`, u: 'https://demo.test/' }));
  for (let i = 0; i < crowd.length; i += 1000) assert.equal((await importEvents({ cookie }, project.id, crowd.slice(i, i + 1000))).body.rejected, 0);
  const everyone = await make(all({ kind: 'did', what: {} }), 'Tout le monde', project);
  assert.equal(everyone.people, 5200);
  const list = await ok('POST', at(project, 'cohorts'), { name: 'Copie', from: { cohort: everyone.id } });
  assert.equal(list.kind, 'list');
  assert.equal((await settled(list.id, project)).people, 5200);
  const cites = await make(all(inside(list.id)), 'Cite la copie', project);
  assert.equal(cites.people, 5200);
});

test('d’ici là, ni changée ni copiée ; jamais calculée, une cohorte ne passe pas pour vide', { skip: !PSQL }, async () => {
  const project = await shop();
  const one = await make(all(did()), 'Acheteurs', project);
  const list = await ok('POST', at(project, 'cohorts'), { name: 'Suivis' });
  const put = { add_users: ['ada'] };
  assert.equal((await arrange(project, list.id, put)).status, 200);
  const state = (id, text) => sql(`UPDATE cohorts SET ${text}, due_at = now() + interval '1 hour' WHERE id = ${id}`);
  const copy = (id) => ['cohorts', { name: 'Copie', from: { cohort: id } }];
  const reading = (id) => [['insights/preview', { kind: 'trends', series: [{}], where: { groups: [{ filters: [where(id)] }] } }], ['cohorts/preview', { rules: all(inside(id)) }]];

  await state(list.id, 'asked = true, moving = edition');
  assert.equal((await ok('GET', at(project, `cohorts/${list.id}`))).pending, true);
  for (const [path, body] of [[`cohorts/${list.id}/people`, put], copy(list.id)]) {
    const res = await call('POST', at(project, path), { cookie, body });
    assert.deepEqual([res.status, res.headers.get('retry-after')], [503, '5'], path);
    assert.match(res.body.error.message, /se (remplit|range) encore/);
  }
  for (const [path, body] of reading(list.id)) await ok('POST', at(project, path), body);

  await state(one.id, 'computed_at = NULL, asked = true');
  for (const [path, body] of [copy(one.id), ...reading(one.id)]) assert.match(await refused(503, 'POST', at(project, path), body), /se calcule encore/, path);
  await state(one.id, "asked = false, error = 'Un objectif que comptent ces règles n''existe plus.'");
  for (const [path, body] of [copy(one.id), ...reading(one.id)]) assert.match(await refused(400, 'POST', at(project, path), body), /jamais pu être calculée\. Un objectif/, path);
  await ok('POST', at(project, `cohorts/${one.id}/refresh`));
  assert.equal((await settled(one.id, project)).people, 3);
  for (const [path, body] of [copy(one.id), ...reading(one.id)]) await ok('POST', at(project, path), body);
});

test('une personne effacée en sort, une fiche réunie laisse sa place', async () => {
  const project = await shop();
  const list = await ok('POST', at(project, 'cohorts'), { name: 'Suivis' });
  await ok('POST', at(project, `cohorts/${list.id}/people`), { add_users: ['ada', 'ben'] });
  const [ada, ben, dan] = [await id('ada', project), await id('ben', project), await id('dan', project)];
  const gone = await call('POST', at(project, 'erasures'), { cookie, body: { visitor: ada } });
  assert.equal(gone.status, 202, JSON.stringify(gone.body));
  assert.equal(await members(list.id, project), 'ben');
  const merged = await call('POST', at(project, `visitors/${dan}/merge`), { cookie, body: { visitor: ben } });
  assert.equal(merged.status, 200, JSON.stringify(merged.body));
  assert.equal(await members(list.id, project), 'dan');
});

test('qui voit les cohortes, qui les change, et ce qu’en garde le journal', async () => {
  const project = await shop();
  const made = await make(all(plan('secret-de-dan'), did()), 'Clients', project);
  const token = async (scope) => ({ token: (await newToken(cookie, project.id, scope)).token });
  const reader = await token('read');
  const people = await token('read_personal');
  const chief = await token('admin');
  for (const path of ['cohorts', `cohorts/${made.id}`, `visitors?cohort=${made.id}`]) {
    await refused(403, 'GET', at(project, path), undefined, reader);
    await ok('GET', at(project, path), undefined, people);
  }
  const query = { kind: 'trends', series: [{}], where: { groups: [{ filters: [where(made.id)] }] } };
  await refused(403, 'POST', at(project, 'insights/preview'), query, reader);
  await refused(403, 'POST', at(project, 'cohorts'), { name: 'x' }, people);
  await refused(403, 'DELETE', at(project, `cohorts/${made.id}`), undefined, people);
  await ok('PATCH', at(project, `cohorts/${made.id}`), { name: 'Clientes et clients' }, chief);
  await ok('PATCH', at(project, `cohorts/${made.id}`), { name: 'Clientes et clients' });
  await ok('PATCH', at(project, `cohorts/${made.id}`), { note: 'Rappeler Mme Durand' });
  const entries = (await ok('GET', `${API}/orgs/${project.org_id}/audit?limit=50&project=${project.id}`)).entries.filter((one) => one.action.startsWith('cohort.'));
  assert.deepEqual(entries.map((one) => one.action), ['cohort.update', 'cohort.update', 'cohort.create'], 'un enregistrement sans changement ne s’écrit pas');
  assert.deepEqual(entries[0].after, { note: { changed: true } });
  assert.ok(!/secret-de-dan|Durand/.test(JSON.stringify(entries)), 'ni valeur ni note au journal');
  const other = await login('autre@synalyse.test');
  await refused(404, 'GET', at(project, `cohorts/${made.id}`), undefined, { cookie: other });
  await refused(404, 'GET', at(site, `cohorts/${made.id}`));
  await refused(404, 'GET', at(site, `visitors?cohort=${made.id}`));
});

test('règles mal formées et site sans bandeau : refusés avec la raison', async () => {
  for (const [rules, why] of [
    [{ groups: [] }, /règle/], [all(), /règle/],
    [all(...Array.from({ length: 21 }, () => did())), /20|vingt/i],
    [all(did({ when: { days: 0 } })), /de 1 à/], [all(did({ when: { days: 3, from: on(3) } })), /pas les deux/],
    [all(did({ when: { from: on(1), to: on(3) } })), /après sa fin/], [all({ kind: 'first', what: buy, when: {} }), /choisissez-le/],
    [all({ kind: 'regular', what: {}, least: 8, of: 7, unit: 'day' }), /de 1 à 7/],
    [all({ kind: 'person', filter: { on: 'session', key: 'os', op: 'is', values: ['iOS'] } }), /propriété de personne/],
    [all({ kind: 'did', what: { events: ['Achat'], filters: [where(1)] } }), /cohorte/],
    [all({ kind: 'did', what: { goal: 1e9 } }), /objectif/],
  ]) assert.match(await refused(400, 'POST', at(site, 'cohorts/preview'), { rules }), why);
  await refused(400, 'POST', at(site, 'cohorts'), { name: ' ', rules: all(did()) });
  await refused(400, 'POST', at(site, 'cohorts'), { name: 'x', rules: all(did()), from: { cohort: 1 } });
  const exempt = await newProject(cookie, { exempt: true });
  await refused(403, 'POST', at(exempt, 'cohorts/preview'), { rules: all(did()) });
  await refused(403, 'POST', at(exempt, 'cohorts'), { name: 'x' });
});

test('un lien ne montre une cohorte qu’avec un accord, qui tombe avec ses règles', async () => {
  const project = await shop();
  const goal = await ok('POST', at(project, 'goals'), { name: 'Achat', kind: 'event', value: 'Achat' });
  const inner = await make(all({ kind: 'did', what: { goal: goal.id } }), 'Acheteurs', project);
  const outer = await make(all(inside(inner.id)), 'Autour', project);
  const query = { kind: 'trends', period: { from: on(45), to: on(1) }, series: [{ math: 'visitors' }], breakdown: { by: [{ on: 'cohort', key: String(outer.id) }] } };
  const saved = await ok('POST', at(project, 'insights'), { name: 'Par cohorte', query });
  const { share: link } = await ok('POST', at(project, 'shares'), { insight_id: saved.id, locked: false });
  const report = () => call('GET', `${API}/shared/${link.token}/tiles/t1/report`);
  assert.equal((await report()).status, 404);
  const accept = async () => {
    const [seen] = (await ok('GET', at(project, `shares?insight=${saved.id}`))).shares;
    assert.equal(seen.sensitive[0].approved, false);
    await ok('PUT', at(project, `shares/${link.id}/approvals/${seen.sensitive[0].seal}`));
    const res = await report();
    assert.equal(res.status, 200, JSON.stringify(res.body));
    return res.body.answer.lines.map((line) => [line.labels[0], line.total]).sort();
  };
  assert.deepEqual(await accept(), [['in', 3], ['out', 2]]);
  const page = await call('GET', `${API}/shared/${link.token}`);
  assert.deepEqual(page.body.board.groups[0].tiles[0].insight.cohorts, [{ id: outer.id, name: 'Autour' }]);
  await ok('PATCH', at(project, `cohorts/${outer.id}`), { name: 'Autre nom' });
  assert.equal((await report()).status, 200, 'son nom n’y change rien');

  // Un jeton ne change pas ce que voit le public, même par la cohorte citée.
  const auth = { token: (await newToken(cookie, project.id, 'admin')).token };
  for (const one of [inner, outer]) await refused(403, 'PATCH', at(project, `cohorts/${one.id}`), { rules: all(did({ not: true })) }, auth);
  // Ni par l'objectif que compte celle-ci.
  await refused(403, 'PUT', at(project, `goals/${goal.id}`), { name: 'Achat', kind: 'event', value: 'Panier' }, auth);
  await refused(403, 'DELETE', at(project, `goals/${goal.id}`), undefined, auth);
  await ok('PATCH', at(project, `cohorts/${inner.id}`), { rules: all(did({ when: { days: 10 } })) });
  assert.equal((await report()).status, 404, 'la règle de la cohorte citée a changé');
  await eventually(() => members(outer.id, project), (now) => now === 'ada dan', { timeout: 60_000 });
  assert.deepEqual(await accept(), [['in', 2], ['out', 3]]);
  await ok('DELETE', at(project, `cohorts/${outer.id}`));
  assert.equal((await report()).status, 404, 'supprimée');
});

test('un calcul manqué garde les personnes d’avant et dit pourquoi', { skip: !PSQL }, async () => {
  const project = await shop();
  const goal = await ok('POST', at(project, 'goals'), { name: 'Achat', kind: 'event', value: 'Achat' });
  const one = await make(all({ kind: 'did', what: { goal: goal.id } }), 'Acheteurs', project);
  await ok('DELETE', at(project, `goals/${goal.id}`));
  await ok('POST', at(project, `cohorts/${one.id}/refresh`));
  const after = await settled(one.id, project);
  assert.match(after.error, /objectif/);
  assert.deepEqual([after.people, await members(one.id, project)], [3, 'ada ben dan']);
  await ok('PATCH', at(project, `cohorts/${one.id}`), { rules: all(did({ when: { days: 10 } })) });
  const fixed = await settled(one.id, project);
  assert.deepEqual([fixed.error, fixed.people], [null, 2]);
  // Chaque heure, d'elle-même.
  assert.equal(await sql(`SELECT due_at BETWEEN now() + interval '55 min' AND now() + interval '61 min' FROM cohorts WHERE id = ${one.id}`), 't');
});
