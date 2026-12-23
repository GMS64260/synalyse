// Liens de partage (docs/partage.md) : ce que voit qui n'a pas de compte, ce qu'il ne voit pas, et qui en décide.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { API, BASE, call, importEvents, login, newProject, newToken } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
const NOVEMBER = { from: '2026-11-01', to: '2026-11-30' };
const UNKNOWN = 'a'.repeat(64);

let cookie; let site; let exempt;
const at = (project, path) => `${API}/projects/${project.id}/${path}`;
const trends = (extra = {}) => ({ kind: 'trends', period: NOVEMBER, series: [{ events: ['$pageview'] }], ...extra });
const by = (on, key) => ({ breakdown: { by: [{ on, key }] } });
const ios = { on: 'session', key: 'os', op: 'is', values: ['iOS'] };

async function ok(method, path, body, auth = { cookie }) {
  const res = await call(method, path, { ...auth, body });
  assert.equal(res.status, 200, `${method} ${path} ${JSON.stringify(res.body)}`);
  return res.body;
}
async function refused(status, method, path, body, auth = { cookie }) {
  const res = await call(method, path, { ...auth, body });
  assert.equal(res.status, status, `${method} ${path} ${JSON.stringify(res.body)}`);
  return res.body.error;
}
async function sql(text) {
  const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-q', '-f', '-'], { stdio: ['pipe', 'ignore', 'inherit'] });
  child.stdin.end(text);
  assert.equal(await new Promise((resolve) => child.on('close', resolve)), 0);
}
const save = async (project, query, name = 'Pages vues') => (await ok('POST', at(project, 'insights'), { name, query })).id;
const create = (project, tiles, settings) => ok('POST', at(project, 'dashboards'), { name: 'Suivi', content: { settings, groups: [{ tiles }] } });
const share = (project, what, auth) => ok('POST', at(project, 'shares'), { locked: false, ...what }, auth);
const open = (token, pass, path = '') => call('GET', `${API}/shared/${token}${path}`, { headers: pass ? { 'x-synalyse-pass': pass } : {} });
/** Réponse d'une tuile, redemandée tant que le serveur la calcule. */
async function report(token, tile = 't1', pass) {
  for (let i = 0; ; i += 1) {
    const res = await open(token, pass, `/tiles/${tile}/report`);
    if (res.status !== 503 || res.body.error.code !== 'unavailable' || i === 10) return res;
    await new Promise((resolve) => { setTimeout(resolve, 1000); });
  }
}
const unlock = (token, password) => call('POST', `${API}/shared/${token}/unlock`, { body: { password } });
const journal = async (project) => (await ok('GET', `${API}/orgs/${project.org_id}/audit?limit=50&project=${project.id}`)).entries.filter((e) => e.action.startsWith('share.'));

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  exempt = await newProject(cookie, { exempt: true });
  const phone = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';
  const desk = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';
  const visits = (first) => Array.from({ length: 60 }, (_, i) => ({ ts: first + (i % 30) * 86_400_000 + i * 1000, visitor: `v${i}`, ua: i % 3 ? desk : phone, u: 'https://demo.test/tarifs' }));
  assert.equal((await importEvents({ cookie }, site.id, visits(Date.parse('2026-11-01T10:00:00Z')))).body.rejected, 0);
});

test('un lien ouvre une analyse sans compte, et ne dit rien de ses conditions', async () => {
  const id = await save(site, trends({ where: { groups: [{ filters: [ios] }] } }), 'Téléphones');
  const { share: link, password } = await share(site, { insight_id: id });
  assert.deepEqual([password, link.locked, link.managed, link.name, link.exempt, link.last_viewed_at], [null, false, true, 'Téléphones', false, null]);
  const page = (await open(link.token)).body;
  assert.equal(page.locked, false);
  const [tile] = page.board.groups[0].tiles;
  assert.deepEqual([page.board.name, tile.id, tile.closed, tile.insight.filtered, tile.insight.site], ['Téléphones', 't1', false, true, null]);
  assert.ok(!JSON.stringify(page).includes('iOS') && !JSON.stringify(page).includes(`${id}`), 'ni condition, ni identifiant interne');
  const answer = await report(link.token);
  assert.equal(answer.status, 200, JSON.stringify(answer.body));
  assert.deepEqual([answer.body.answer.lines[0].total, answer.body.notes, 'unread' in answer.body.answer], [20, [], false]);
  for (const res of [await open(link.token), answer]) {
    assert.deepEqual(['cache-control', 'referrer-policy', 'x-robots-tag', 'set-cookie'].map((name) => res.headers.get(name)), ['no-store', 'no-referrer', 'noindex', null]);
  }
  const [seen] = (await ok('GET', at(site, `shares?insight=${id}`))).shares;
  assert.ok(seen.last_viewed_at, 'la dernière ouverture se lit');
  assert.equal((await ok('GET', at(site, `insights/${id}`))).shared, true);

  // Coupé, échu, inconnu, supprimé : une seule réponse.
  const one = at(site, `shares/${link.id}`);
  const closed = async (why) => {
    const [page404, tile404, pass404] = [await open(link.token), await open(link.token, null, '/tiles/t1/report'), await unlock(link.token, 'x')];
    const unknown = await open(UNKNOWN);
    for (const res of [page404, tile404, pass404]) assert.deepEqual([res.status, res.body], [404, unknown.body], why);
  };
  assert.equal((await ok('PATCH', one, { until: '2020-01-01' })).expired, true);
  await closed('échu');
  assert.equal((await ok('PATCH', one, { until: null })).until, null);
  for (const until of ['-5000-01-01', '+200000-01-01', '1999-12-31']) await refused(400, 'PATCH', one, { until });
  assert.equal((await open(link.token)).status, 200, 'rouvert');
  assert.equal((await open(link.token, null, '/tiles/t2/report')).status, 404, 'aucune autre tuile');
  await ok('DELETE', at(site, `insights/${id}`));
  await closed('analyse supprimée');
  const again = (await share(site, { insight_id: await save(site, trends()) })).share;
  await ok('DELETE', at(site, `shares/${again.id}`));
  assert.equal((await open(again.token)).status, 404, 'coupé');
  await refused(404, 'PATCH', at(site, `shares/${again.id}`), { locked: false });
  for (const bad of ['', 'x', '../me', UNKNOWN.slice(1), UNKNOWN.toUpperCase()]) assert.equal((await open(encodeURIComponent(bad))).status, 404, bad);
});

test('un mot de passe ferme tout jusqu\'à ce qu\'on le donne, et le retirer referme', async () => {
  const id = await save(site, trends(), 'Secret de Polichinelle');
  const { share: link, password } = await share(site, { insight_id: id, locked: true });
  assert.match(password, /^[0-9a-z]{5}(-[0-9a-z]{5}){3}$/);
  assert.deepEqual((await open(link.token)).body, { locked: true }, 'pas même son nom');
  assert.equal((await open(link.token, null, '/tiles/t1/report')).status, 401);
  assert.equal((await unlock(link.token, 'raté')).status, 400);
  const { body: { pass } } = await unlock(link.token, ` ${password.toUpperCase().replaceAll('-', ' ')} `);
  assert.equal((await open(link.token, pass)).body.board.name, 'Secret de Polichinelle');
  assert.equal((await report(link.token, 't1', pass)).body.answer.lines[0].total, 60);

  // Un laissez-passer ne vaut que pour son lien.
  const other = await share(site, { insight_id: id, locked: true });
  assert.deepEqual((await open(other.share.token, pass)).body, { locked: true });
  assert.equal((await unlock(other.share.token, password)).status, 400);

  // Un second mot de passe se retire sans déranger le premier ; le dernier retiré, rien ne s'ouvre.
  const passwords = at(site, `shares/${link.id}/passwords`);
  const second = await ok('POST', passwords, { note: ' Pour Ana ' });
  const { body: { pass: hers } } = await unlock(link.token, second.password);
  const [seen] = (await ok('GET', at(site, `shares?insight=${id}`))).shares.filter((one) => one.id === link.id);
  assert.deepEqual(seen.passwords.map((one) => one.note), ['', 'Pour Ana']);
  assert.ok(!JSON.stringify(seen).includes(second.password));
  await ok('DELETE', `${passwords}/${second.id}`);
  assert.deepEqual([(await open(link.token, hers)).body.locked, (await open(link.token, pass)).body.locked], [true, false]);
  await ok('DELETE', `${passwords}/${seen.passwords[0].id}`);
  assert.deepEqual((await open(link.token, pass)).body, { locked: true }, 'le verrou reste');
  assert.equal((await ok('PATCH', at(site, `shares/${link.id}`), { locked: false })).locked, false);
  assert.equal((await open(link.token)).body.locked, false);

  const written = JSON.stringify(await journal(site));
  assert.ok(![password, second.password, pass, link.token].some((secret) => written.includes(secret)), 'le journal n’en garde rien');
});

test('les essais de mots de passe sont freinés par adresse, sans fermer la connexion des comptes', { skip: !PSQL }, async () => {
  const { share: link, password } = await share(site, { insight_id: await save(site, trends()), locked: true });
  const tries = [];
  try {
    for (let i = 0; i < 51; i += 1) tries.push((await unlock(link.token, `faux-${i}`)).status);
    assert.ok(tries.slice(0, 40).every((status) => status === 400) && tries.at(-1) === 429, tries.join(' '));
    assert.equal((await unlock(link.token, password)).status, 429);
    assert.equal((await open(link.token)).status, 200, 'la page, elle, se lit toujours');
    assert.ok(await login(), 'un compte se connecte encore');
  } finally { await sql('DELETE FROM login_attempts WHERE failures >= 50;'); }
});

test('ce qui peut nommer quelqu\'un reste fermé jusqu\'à l\'accord d\'un administrateur, qui vise une définition', async () => {
  const [pages, channels] = [await save(site, trends(by('page', 'path')), 'Par page'), await save(site, trends(by('session', 'channel')), 'Par canal')];
  const board = await create(site, [{ id: 'pages', insight: pages }, { id: 'canaux', insight: channels }, { id: 'mot', text: 'Bonjour' }]);
  const { share: link } = await share(site, { dashboard_id: board.id });
  const tiles = async () => Object.fromEntries((await open(link.token)).body.board.groups[0].tiles.map((tile) => [tile.id, tile]));
  let seen = await tiles();
  assert.deepEqual([seen.pages.closed, seen.pages.insight, seen.canaux.closed, seen.mot.text], [true, null, false, 'Bonjour']);
  assert.ok(!JSON.stringify(seen).includes('Par page'), 'pas même son nom');
  assert.equal((await open(link.token, null, '/tiles/pages/report')).status, 404);
  assert.equal((await open(link.token, null, '/tiles/mot/report')).status, 404);

  const [one] = link.sensitive;
  assert.deepEqual([link.sensitive.length, one.name, one.approved, one.approvable], [1, 'Par page', false, true]);
  const approvals = at(site, `shares/${link.id}/approvals`);
  await refused(404, 'PUT', `${approvals}/${UNKNOWN}`);
  assert.equal((await ok('PUT', `${approvals}/${one.seal}`)).sensitive[0].approved, true);
  assert.equal((await report(link.token, 'pages')).body.answer.lines[0].labels[0], '/tarifs');

  // La période et l'affichage n'y changent rien ; une autre répartition la referme.
  await ok('PATCH', at(site, `insights/${pages}`), { query: trends({ ...by('page', 'path'), interval: 'week', look: { chart: 'bars' } }) });
  assert.equal((await tiles()).pages.closed, false);
  await ok('PATCH', at(site, `insights/${pages}`), { query: trends(by('page', 'title')) });
  seen = await tiles();
  assert.equal(seen.pages.closed, true);
  await ok('PATCH', at(site, `insights/${pages}`), { query: trends(by('page', 'path')) });
  const [back] = (await ok('GET', at(site, `shares?dashboard=${board.id}`))).shares;
  assert.equal((await ok('DELETE', `${approvals}/${back.sensitive[0].seal}`)).sensitive[0].approved, false);
  assert.equal((await tiles()).pages.closed, true);
  assert.deepEqual((await journal(site)).slice(0, 2).map((e) => e.action), ['share.disapprove', 'share.approve']);
});

test('un site mesuré sans bandeau garde son mot de passe, compte jusqu\'à la veille, et changer de mode coupe ses liens', async () => {
  const id = await save(exempt, { kind: 'trends', series: [{ math: 'sessions' }], period: '7d' }, 'Visites');
  assert.match((await refused(400, 'POST', at(exempt, 'shares'), { insight_id: id, locked: false })).message, /mot de passe/);
  const { share: link, password } = await share(exempt, { insight_id: id, locked: true });
  assert.equal(link.exempt, true);
  await refused(400, 'PATCH', at(exempt, `shares/${link.id}`), { locked: false });
  const { body: { pass } } = await unlock(link.token, password);
  const { answer } = (await report(link.token, 't1', pass)).body;
  const day = (n) => new Intl.DateTimeFormat('en-CA', { timeZone: 'Europe/Paris' }).format(new Date(Date.now() + n * 86_400_000));
  assert.deepEqual([answer.to, answer.incomplete, answer.axis.length], [day(-1), [], 7]);

  // Un tableau d'un autre site, ouvert sans mot de passe, ne peut pas le montrer ensuite.
  const board = await create(site, [{ id: 'a', insight: await save(site, trends()) }]);
  const free = (await share(site, { dashboard_id: board.id })).share;
  const content = structuredClone(board.content);
  content.groups[0].tiles.push({ id: 'b', width: 3, height: 'medium', insight: id });
  assert.match((await refused(400, 'PATCH', at(site, `dashboards/${board.id}`), { version: board.version, content })).message, /sans mot de passe/);
  await ok('PATCH', at(site, `shares/${free.id}`), { locked: true });
  await ok('PATCH', at(site, `dashboards/${board.id}`), { version: board.version, content });
  assert.deepEqual((await ok('GET', at(exempt, 'shares'))).shares.map((one) => one.id).sort((a, b) => a - b), [link.id, free.id], 'un site voit tous les liens qui le montrent');

  await ok('PATCH', `${API}/projects/${exempt.id}`, { exempt_mode: false });
  assert.deepEqual((await ok('GET', at(exempt, 'shares'))).shares, []);
  assert.deepEqual([(await open(link.token, pass)).status, (await open(free.token)).status], [404, 404]);
  assert.deepEqual((await journal(exempt)).slice(0, 2).map((e) => [e.action, e.after]), Array(2).fill(['share.revoke', { reason: 'exempt_mode' }]));
});

test('un jeton n\'ouvre rien au public, ni ne change ce qu\'un lien montre', async () => {
  const id = await save(site, trends());
  const board = await create(site, [{ id: 'a', insight: id }]);
  const { token } = await newToken(cookie, site.id, 'admin');
  const auth = { token };
  await refused(403, 'POST', at(site, 'shares'), { dashboard_id: board.id, locked: true }, auth);
  await refused(403, 'GET', at(site, 'shares'), undefined, auth);
  await ok('PATCH', at(site, `insights/${id}`), { name: 'Avant le lien' }, auth);
  const { share: link } = await share(site, { dashboard_id: board.id });
  assert.match((await refused(403, 'PATCH', at(site, `insights/${id}`), { query: trends({ interval: 'week' }) }, auth)).message, /lien de partage/);
  await refused(403, 'PATCH', at(site, `dashboards/${board.id}`), { version: 1, name: 'Autre' }, auth);
  await ok('PATCH', at(site, `insights/${id}`), { name: 'Par sa membre' });
  assert.equal((await ok('GET', at(site, `dashboards/${board.id}`), undefined, auth)).shared, true, 'il sait qu’un lien existe');
  await ok('DELETE', at(site, `shares/${link.id}`));
  await ok('PATCH', at(site, `dashboards/${board.id}`), { version: 1, name: 'Autre' }, auth);
  await refused(400, 'POST', at(site, 'shares'), { locked: true });
  await refused(400, 'POST', at(site, 'shares'), { locked: true, dashboard_id: board.id, insight_id: id });
  const elsewhere = await newProject(cookie);
  const theirs = await create(elsewhere, [{ id: 'a', insight: await save(elsewhere, trends()) }]);
  await refused(404, 'POST', at(site, 'shares'), { locked: true, dashboard_id: theirs.id });
});

test('un lien qui montre deux sites se règle par qui les gère tous deux, et se coupe par l\'un des deux', { skip: !PSQL }, async () => {
  const other = await newProject(cookie);
  const board = await create(site, [{ id: 'a', insight: await save(site, trends()) }, { id: 'b', insight: await save(other, trends(by('page', 'path')), 'Pages de l’autre') }]);
  const email = `partage-${Date.now()}@synalyse.test`;
  // Membre de l'organisation, mais simple lecteur du site du tableau.
  await sql(`WITH u AS (INSERT INTO users (email, password_hash) SELECT '${email}', password_hash FROM users WHERE email = 'dev@synalyse.test' RETURNING id),
      m AS (INSERT INTO memberships (org_id, user_id, role) SELECT ${site.org_id}, id, 'member' FROM u)
    INSERT INTO project_memberships (project_id, user_id, role) SELECT ${site.id}, id, 'viewer' FROM u;`);
  const theirs = { cookie: await login(email) };
  try {
    await refused(403, 'POST', at(site, 'shares'), { dashboard_id: board.id, locked: true }, theirs);
    const { share: link, password } = await share(site, { dashboard_id: board.id, locked: true });
    const { body: { pass } } = await unlock(link.token, password);
    assert.deepEqual((await open(link.token, pass)).body.board.groups[0].tiles.map((tile) => [tile.closed, tile.insight?.site]), [[false, site.name], [true, undefined]]);
    const [seen] = (await ok('GET', at(other, 'shares'), undefined, theirs)).shares;
    assert.deepEqual([seen.id, seen.managed, seen.token, seen.passwords, seen.name], [link.id, false, null, [], 'Suivi']);
    assert.deepEqual(seen.sensitive.map((one) => [one.name, one.approvable]), [['Pages de l’autre', false]]);
    await refused(403, 'PATCH', at(other, `shares/${link.id}`), { locked: false }, theirs);
    await refused(403, 'POST', at(other, `shares/${link.id}/passwords`), {}, theirs);
    await refused(403, 'PUT', at(other, `shares/${link.id}/approvals/${seen.sensitive[0].seal}`), undefined, theirs);
    await refused(404, 'PUT', at(site, `shares/${link.id}/approvals/${seen.sensitive[0].seal}`), undefined);
    await ok('PUT', at(other, `shares/${link.id}/approvals/${seen.sensitive[0].seal}`));
    await ok('DELETE', at(other, `shares/${link.id}`), undefined, theirs);
    assert.equal((await open(link.token, pass)).status, 404);
  } finally { await sql(`DELETE FROM users WHERE email = '${email}';`); }
});

test('les notes ne sortent que si le lien le dit, sans leur auteur', async () => {
  const [id, its] = [await save(site, trends()), await save(site, trends())];
  await ok('POST', at(site, 'annotations'), { at: '2026-11-05', text: 'Mise en ligne' });
  await ok('POST', at(site, 'annotations'), { at: '2026-11-06T09:30', text: 'Pour une autre analyse', insight_id: its });
  await ok('POST', at(site, 'annotations'), { at: '2026-12-05', text: 'Hors période' });
  const { share: link } = await share(site, { insight_id: id });
  assert.deepEqual((await report(link.token)).body.notes, []);
  await ok('PATCH', at(site, `shares/${link.id}`), { notes: true });
  assert.deepEqual((await report(link.token)).body.notes, [{ at: '2026-11-05', text: 'Mise en ligne' }]);
});

test('la page d\'un lien ne se garde pas, ne se référence pas, et ne s\'encadre que si on l\'a permis', async () => {
  const { share: link } = await share(site, { insight_id: await save(site, trends()) });
  const page = async (token, query = '') => { const res = await fetch(`${BASE}/partage/${token}${query}`); return { status: res.status, headers: res.headers, text: await res.text() }; };
  const closed = await page(link.token);
  assert.deepEqual([closed.status, closed.headers.get('x-frame-options'), closed.headers.get('cache-control'), closed.headers.get('etag'), closed.headers.get('set-cookie')], [200, 'DENY', 'no-store', null, null]);
  assert.match(closed.headers.get('content-security-policy'), /frame-ancestors 'none'/);
  assert.match(closed.headers.get('x-robots-tag'), /noindex/);
  assert.equal(closed.headers.get('referrer-policy'), 'no-referrer');
  assert.ok(!closed.text.includes(link.token) && !closed.text.includes('data-theme'));
  await ok('PATCH', at(site, `shares/${link.id}`), { embed: true });
  const framed = await page(link.token, '?theme=dark');
  assert.deepEqual([framed.headers.get('x-frame-options'), framed.text.includes('<html lang="fr" data-theme="dark">')], [null, true]);
  assert.match(framed.headers.get('content-security-policy'), /frame-ancestors \*/);
  assert.ok(!(await page(link.token, '?theme=%22%3E%3Cscript%3E')).text.includes('data-theme'));
  const unknown = await page(UNKNOWN);
  assert.deepEqual([unknown.status, unknown.headers.get('x-frame-options'), unknown.text], [404, 'DENY', closed.text]);
  assert.equal((await fetch(`${BASE}/assets/partage.html`)).status, 404);
});

test('changer la règle d\'un objectif referme l\'analyse qu\'on avait acceptée', async () => {
  const rule = (kind, value) => ({ name: 'Tarifs vus', kind, value });
  const goal = await ok('POST', at(site, 'goals'), rule('page', '/tarifs'));
  const id = await save(site, trends({ series: [{ goal: goal.id }], ...by('page', 'path') }), 'Objectif par page');
  const { share: link } = await share(site, { insight_id: id });
  const accept = (from) => ok('PUT', at(site, `shares/${link.id}/approvals/${from.sensitive[0].seal}`));
  await accept(link);
  assert.deepEqual((await report(link.token)).body.answer.lines.map((line) => line.labels), [['/tarifs']]);
  await ok('PUT', at(site, `goals/${goal.id}`), { ...rule('page', '/tarifs'), name: 'Nouveau nom' });
  assert.equal((await report(link.token)).status, 200, 'son nom n’y change rien');
  await ok('PUT', at(site, `goals/${goal.id}`), rule('page_prefix', '/'));
  assert.equal((await report(link.token)).status, 404);
  const [seen] = (await ok('GET', at(site, `shares?insight=${id}`))).shares;
  assert.equal(seen.sensitive[0].approved, false);
  await accept(seen);
  assert.equal((await report(link.token)).status, 200);
  await ok('DELETE', at(site, `goals/${goal.id}`));
  assert.equal((await report(link.token)).status, 404, 'supprimé');
});

test('une série posée sur une page attend un accord : la page publique en donnerait l\'adresse', async () => {
  const { share: link } = await share(site, { insight_id: await save(site, trends({ series: [{ page: '/clients/jeanne-martin' }] }), 'Une page') });
  assert.equal(link.sensitive.length, 1);
  assert.ok(!JSON.stringify((await open(link.token)).body).includes('jeanne'));
});

test('ni jeton ni objectif ni note ne changent ce que lit le public, et ne suppriment ce qu\'il voit', async () => {
  const project = await newProject(cookie);
  const { token } = await newToken(cookie, project.id, 'admin');
  const auth = { token };
  const goal = await ok('POST', at(project, 'goals'), { name: 'Achat', kind: 'event', value: 'Achat' }, auth);
  const free = await ok('POST', at(project, 'goals'), { name: 'Autre', kind: 'event', value: 'Autre' }, auth);
  const [id, other] = [await save(project, trends({ series: [{ goal: goal.id }] })), await save(project, trends())];
  const note = await ok('POST', at(project, 'annotations'), { at: '2026-11-05', text: 'Avant' }, auth);
  const board = await create(project, [{ id: 'a', insight: id }]);
  const { share: link } = await share(project, { dashboard_id: board.id });
  const written = { name: 'Texte du jeton', kind: 'event', value: 'Achat' };
  assert.match((await refused(403, 'PUT', at(project, `goals/${goal.id}`), written, auth)).message, /lien de partage/);
  await refused(403, 'DELETE', at(project, `goals/${goal.id}`), undefined, auth);
  await ok('PUT', at(project, `goals/${free.id}`), written, auth);
  // Un parcours autour d'un entonnoir compte aussi les objectifs de ses étapes et de ses exclusions.
  const [step, barred] = [await ok('POST', at(project, 'goals'), { name: 'Étape', kind: 'event', value: 'Étape' }, auth), await ok('POST', at(project, 'goals'), { name: 'Exclu', kind: 'event', value: 'Exclu' }, auth)];
  const of = { series: [{ page: '/' }, { goal: step.id }], exclude: [{ what: { goal: barred.id }, after: 'A', before: 'B' }] };
  await share(project, { insight_id: await save(project, { kind: 'paths', period: NOVEMBER, funnel: { of, step: 'B', side: 'before' } }) });
  for (const one of [step, barred]) {
    await refused(403, 'PUT', at(project, `goals/${one.id}`), written, auth);
    await refused(403, 'DELETE', at(project, `goals/${one.id}`), undefined, auth);
  }
  await refused(403, 'DELETE', at(project, `insights/${id}`), undefined, auth);
  await refused(403, 'DELETE', at(project, `dashboards/${board.id}`), undefined, auth);
  // Le nom du site se lit sur les tuiles, et son fuseau décale les journées ; ses autres réglages ne se voient pas.
  await refused(403, 'PATCH', at(project, '').slice(0, -1), { name: 'Site du jeton' }, auth);
  await refused(403, 'PATCH', at(project, '').slice(0, -1), { timezone: 'Asia/Tokyo' }, auth);
  await ok('PATCH', at(project, '').slice(0, -1), { domains: ['demo.test'] }, auth);
  await ok('PATCH', at(project, '').slice(0, -1), { name: 'Site renommé' });
  // Un tableau sans lien se supprime, sans l'analyse qu'un lien montre ; un autre site ne dit rien de cette analyse.
  const loose = await create(project, [{ id: 'a', insight: await save(project, trends()) }, { id: 'b', insight: other }]);
  await share(project, { insight_id: other });
  const gone = await ok('DELETE', at(project, `dashboards/${loose.id}?insights=true`), undefined, auth);
  assert.deepEqual([gone.insights.length, gone.insights.includes(other)], [1, false]);
  const { token: stranger } = await newToken(cookie, site.id, 'admin');
  await refused(404, 'DELETE', at(site, `insights/${id}`), undefined, { token: stranger });
  // Les notes ne sont retenues que si le lien les donne, et seulement là où il les donne.
  await ok('PUT', at(project, `annotations/${note.id}`), { at: '2026-11-05', text: 'Encore libre' }, auth);
  await ok('PATCH', at(project, `shares/${link.id}`), { notes: true });
  await refused(403, 'POST', at(project, 'annotations'), { at: '2026-11-06', text: 'Par jeton' }, auth);
  await refused(403, 'POST', at(project, 'annotations'), { at: '2026-11-06', text: 'Par jeton', insight_id: id }, auth);
  await refused(403, 'PUT', at(project, `annotations/${note.id}`), { at: '2026-11-05', text: 'Par jeton', insight_id: other }, auth);
  await refused(403, 'DELETE', at(project, `annotations/${note.id}`), undefined, auth);
  const theirs = await ok('POST', at(project, 'annotations'), { at: '2026-11-06', text: 'Ailleurs', insight_id: other }, auth);
  await refused(403, 'PUT', at(project, `annotations/${theirs.id}`), { at: '2026-11-06', text: 'Ici' }, auth);
  await ok('PUT', at(project, `goals/${goal.id}`), { ...written, name: 'Par une membre' });
  await ok('POST', at(project, 'annotations'), { at: '2026-11-07', text: 'Par une membre' });
  assert.deepEqual((await report(link.token, 'a')).body.notes.map((one) => one.text), ['Par une membre', 'Encore libre']);
});

test('supprimer ce que montre un lien le coupe, et n\'en garde aucun mot de passe', { skip: !PSQL }, async () => {
  const project = await newProject(cookie);
  const id = await save(project, trends());
  const board = await create(project, [{ id: 'a', insight: id }]);
  const links = [(await share(project, { insight_id: id, locked: true })).share, (await share(project, { dashboard_id: board.id, locked: true })).share];
  await ok('DELETE', at(project, `dashboards/${board.id}?insights=true`));
  // Refuse de passer si un mot de passe reste, ou si un lien n'est pas coupé.
  await sql(`SELECT 1 / (CASE WHEN count(*) = 0 THEN 1 ELSE 0 END) FROM share_passwords WHERE share_id IN (${links.map((one) => one.id)});
    SELECT 1 / (CASE WHEN count(*) = 2 THEN 1 ELSE 0 END) FROM shares WHERE id IN (${links.map((one) => one.id)}) AND revoked_at IS NOT NULL;`);
  assert.deepEqual((await journal(project)).slice(0, 2).map((e) => [e.action, e.after]), Array(2).fill(['share.revoke', { reason: 'deleted' }]));
});

test('un mot de passe donné pendant qu\'on coupe le lien part avec lui', { skip: !PSQL }, async () => {
  const project = await newProject(cookie);
  const board = await create(project, [{ id: 'a', insight: await save(project, trends()) }]);
  const { share: link } = await share(project, { dashboard_id: board.id, locked: true });
  // Ce que fait la route qui en donne un, retenu deux secondes avant de valider.
  const giving = sql(`BEGIN; SELECT 1 FROM shares WHERE id = ${link.id} FOR UPDATE;
    INSERT INTO share_passwords (share_id, note, hash) VALUES (${link.id}, 'Ana', decode(repeat('ab', 32), 'hex')); SELECT pg_sleep(2); COMMIT;`);
  await new Promise((resolve) => { setTimeout(resolve, 1000); });
  await ok('DELETE', at(project, `dashboards/${board.id}`));
  await giving;
  await sql(`SELECT 1 / (CASE WHEN count(*) = 0 THEN 1 ELSE 0 END) FROM share_passwords WHERE share_id = ${link.id};`);
});

test('un lien d\'un site sans bandeau ne lit jamais la journée en cours, et montre « hier » comme l\'écran', async () => {
  const project = await newProject(cookie, { exempt: true });
  const day = (n) => new Intl.DateTimeFormat('en-CA', { timeZone: 'Europe/Paris' }).format(new Date(Date.now() + n * 86_400_000));
  const visits = (n, count) => Array.from({ length: count }, (_, i) => ({ ts: Date.parse(`${day(n)}T00:00:01Z`) + i * 1000, visitor: `j${n}v${i}`, u: 'https://demo.test/' }));
  assert.equal((await importEvents({ cookie }, project.id, [...visits(0, 7), ...visits(-1, 3), ...visits(-2, 5)].filter((one) => one.ts < Date.now()))).body.rejected, 0);
  const sessions = (extra) => ({ kind: 'trends', series: [{ math: 'sessions' }], ...extra });
  const read = async (query) => {
    const id = await save(project, sessions(query), 'Visites');
    const { share: link, password } = await share(project, { insight_id: id, locked: true });
    const { body: { pass } } = await unlock(link.token, password);
    const res = await report(link.token, 't1', pass);
    assert.equal(res.status, 200, JSON.stringify(res.body));
    return [res.body.answer, await ok('GET', at(project, `insights/${id}/report`))];
  };
  for (const [period, more] of [[{ from: day(0), to: day(30) }, {}], [{ from: day(0), to: day(30) }, { interval: 'week' }], [{ from: day(0), to: day(30) }, { interval: 'month' }], [{ from: day(1), to: day(30) }, { compare: 'previous' }], [{ from: day(7), to: day(37) }, { compare: 'previous', interval: 'week' }]]) {
    const [answer] = await read({ period, ...more });
    const [line] = answer.lines;
    assert.deepEqual([line.values.filter((value) => value !== null), line.total, line.previous?.values.filter((value) => value !== null) ?? []], [[], null, []], JSON.stringify([period, more]));
  }
  const [shared, own] = await read({ period: 'yesterday' });
  assert.deepEqual([shared.from, shared.to, shared.lines[0].total], [day(-1), day(-1), own.lines[0].total]);
  const [running] = await read({ period: { from: day(-2), to: day(30) } });
  assert.equal(running.to, day(-1));
});

test('un accord sur un site laisse ceux des autres sites, même fermés à qui le donne', { skip: !PSQL }, async () => {
  const other = await newProject(cookie);
  const board = await create(site, [{ id: 'a', insight: await save(site, trends(by('page', 'path')), 'Pages A') }, { id: 'b', insight: await save(other, trends(by('page', 'path')), 'Pages B') }]);
  const { share: link } = await share(site, { dashboard_id: board.id });
  const seal = (name) => link.sensitive.find((one) => one.name === name).seal;
  await ok('PUT', at(other, `shares/${link.id}/approvals/${seal('Pages B')}`));
  const email = `accord-${Date.now()}@synalyse.test`;
  await sql(`WITH u AS (INSERT INTO users (email, password_hash) SELECT '${email}', password_hash FROM users WHERE email = 'dev@synalyse.test' RETURNING id),
      m AS (INSERT INTO memberships (org_id, user_id, role) SELECT ${site.org_id}, id, 'member' FROM u)
    INSERT INTO project_memberships (project_id, user_id, role) SELECT p, id, r FROM u, (VALUES (${site.id}, 'admin'), (${other.id}, 'none')) AS t(p, r);`);
  const theirs = { cookie: await login(email) };
  try {
    const closed = async () => (await open(link.token)).body.board.groups[0].tiles.map((tile) => tile.closed);
    const approvals = at(site, `shares/${link.id}/approvals/${seal('Pages A')}`);
    await ok('PUT', approvals, undefined, theirs);
    assert.deepEqual(await closed(), [false, false]);
    await ok('DELETE', approvals, undefined, theirs);
    assert.deepEqual(await closed(), [true, false]);
  } finally { await sql(`DELETE FROM users WHERE email = '${email}';`); }
});
