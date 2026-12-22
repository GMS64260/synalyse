// Tableaux de bord (docs/tableaux.md) : leurs réglages, comparés à l'analyse calculée seule ; ce que chacun en
// voit selon ses droits, et ce qu'il ne peut pas perdre d'un autre.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { promisify } from 'node:util';
import { API, call, importEvents, login, newProject, newToken, PASSWORD } from './helpers.mjs';

const PSQL = process.env.SYNALYSE_TEST_PSQL?.split(' ').filter(Boolean);
const CLI = process.env.SYNALYSE_TEST_CLI;
const DB = process.env.SYNALYSE_TEST_DB || 'synalyse';
const SUPER = process.env.SYNALYSE_TEST_SUPERUSER || 'synalyse';
const NOVEMBER = { from: '2026-11-01', to: '2026-11-30' };
const WEEK = { from: '2026-11-02', to: '2026-11-08' };

let cookie; let site; let second;
const boards = (project, path = '') => `${API}/projects/${project.id}/dashboards${path}`;
const insights = (project, path = '') => `${API}/projects/${project.id}/insights${path}`;
const trends = (extra = {}) => ({ kind: 'trends', period: NOVEMBER, series: [{ events: ['$pageview'] }], ...extra });
const on = (key, ...values) => ({ on: 'session', key, op: 'is', values });
const ana = { on: 'person', key: 'email', op: 'is', values: ['ana@exemple.test'] };

async function ok(method, path, body, auth = { cookie }) {
  const res = await call(method, path, { ...auth, body });
  assert.equal(res.status, 200, `${method} ${path} ${JSON.stringify(res.body)}`);
  return res.body;
}
const save = async (project, query, name = 'Pages vues') => (await ok('POST', insights(project), { name, query })).id;
const create = (project, tiles, more = {}) =>
  ok('POST', boards(project), { name: 'Suivi', ...more, content: { groups: [{ tiles }], ...more.content } });
const total = (body) => body.lines[0].total;
const tile = (project, board, id, body = {}, auth) => ok('POST', boards(project, `/${board.id}/tiles/${id}/report`), body, auth);
const journal = async (project) =>
  (await ok('GET', `${API}/orgs/${project.org_id}/audit?limit=50&project=${project.id}`)).entries;

async function sql(text) {
  const child = spawn(PSQL[0], [...PSQL.slice(1), '-U', SUPER, '-d', DB, '-v', 'ON_ERROR_STOP=1', '-q', '-f', '-'], { stdio: ['pipe', 'ignore', 'inherit'] });
  child.stdin.end(text);
  assert.equal(await new Promise((resolve) => child.on('close', resolve)), 0);
}

/** Trente jours de visites : canal et navigateur changent d'une visite à l'autre. */
const visits = Array.from({ length: 300 }, (_, i) => ({
  ts: Date.parse(`2026-11-${String((i % 30) + 1).padStart(2, '0')}T10:00:00Z`) + i * 1000,
  phone: i % 3 === 0, search: i % 4 === 0, pages: 1 + (i % 2),
}));
const pages = (wanted) => visits.filter(wanted).reduce((n, v) => n + v.pages, 0);
const inWeek = (v) => v.ts >= Date.parse('2026-11-02T00:00:00Z') && v.ts < Date.parse('2026-11-09T00:00:00Z');

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  second = await newProject(cookie, { domains: ['second.test'] });
  const phone = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1';
  const desk = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0';
  const events = visits.flatMap((v, i) => Array.from({ length: v.pages }, (_, n) => ({
    ts: v.ts + n * 30_000, visitor: `v${i}`, ua: v.phone ? phone : desk, u: `https://demo.test/p${n}`,
    r: n === 0 && v.search ? 'https://www.google.com/' : undefined,
  })));
  assert.equal((await importEvents({ cookie }, site.id, events)).body.rejected, 0);
  const few = events.slice(0, 40).map((e) => ({ ...e, u: e.u.replace('demo.test', 'second.test') }));
  assert.equal((await importEvents({ cookie }, second.id, few)).body.rejected, 0);
});

test('une tuile compte ce que compte son analyse, avec la période et les conditions du tableau', async () => {
  // La définition se contente d'une condition sur deux : celles du tableau s'y ajoutent, sans l'élargir.
  const any = { match: 'any', groups: [{ filters: [on('os', 'iOS')] }, { filters: [on('browser', 'Firefox')] }] };
  const [all, either] = [await save(site, trends()), await save(site, trends({ interval: 'month', where: any }))];
  const board = await create(site, [
    { id: 'tout', insight: all },
    { id: 'choix', insight: either },
    { id: 'seule', insight: all, own: { alone: true, period: NOVEMBER, interval: 'week' } },
    { id: 'autre', insight: all, own: { filters: [on('browser', 'Firefox')] } },
  ]);
  assert.equal(total(await tile(site, board, 'tout')), pages(() => true));
  assert.equal(total(await tile(site, board, 'choix')), pages(() => true));

  const settings = { period: WEEK, filters: [on('browser', 'Safari')] };
  const tried = await tile(site, board, 'tout', { settings });
  assert.deepEqual([total(tried), tried.interval, tried.axis.length], [pages((v) => v.phone && inWeek(v)), 'day', 7]);
  const narrowed = await tile(site, board, 'choix', { settings });
  assert.deepEqual([total(narrowed), narrowed.interval], [pages((v) => v.phone && inWeek(v)), 'day'],
    'ni élargie par « au moins une », ni au pas du mois, qui allait avec sa période');
  const alone = await tile(site, board, 'seule', { settings });
  assert.deepEqual([total(alone), alone.interval], [pages(() => true), 'week']);
  assert.equal(total(await tile(site, board, 'autre', { settings })), pages((v) => !v.phone && inWeek(v)), 'la sienne remplace celle du tableau');
  assert.equal((await tile(site, board, 'tout', { settings: { period: NOVEMBER, interval: 'week' } })).interval, 'week');

  // Essayer n'enregistre rien ; enregistrer vaut pour tous.
  assert.deepEqual((await ok('GET', boards(site, `/${board.id}`))).content, board.content);
  const kept = await ok('PATCH', boards(site, `/${board.id}`), { version: board.version, content: { ...board.content, settings } });
  assert.deepEqual([kept.version, kept.content.settings], [board.version + 1, settings]);
  assert.equal(total(await tile(site, board, 'tout')), total(tried));
  assert.equal(total(await tile(site, board, 'tout', { settings: {} })), pages(() => true), 'tous les réglages ensemble');

  for (const [body, status] of [[{ settings: { period: 'hier' } }, 422], [{ settings: { filters: [on('taille', 'x')] } }, 400], [{ filtres: [] }, 422]]) {
    assert.equal((await call('POST', boards(site, `/${board.id}/tiles/tout/report`), { cookie, body })).status, status, JSON.stringify(body));
  }
  assert.equal((await call('POST', boards(site, `/${board.id}/tiles/absente/report`), { cookie, body: {} })).status, 404);
});

test('un tableau réunit plusieurs sites, et chacun n\'y voit que les siens', async () => {
  const [here, there] = [await save(site, trends()), await save(second, trends(), 'Pages du second')];
  const board = await create(site, [
    { id: 'a', insight: here }, { id: 'b', insight: there, width: 6, own: { period: WEEK } }, { id: 'c', text: '## Notes' },
  ]);
  assert.deepEqual(board.insights.map((one) => [one.id, one.project_id, one.project, one.state, one.elsewhere]),
    [[here, site.id, site.name, 'open', false], [there, second.id, second.name, 'open', false]]);
  assert.ok(total(await tile(site, board, 'b')) > 0);

  const [read, admin] = await Promise.all(['read', 'admin'].map(async (scope) => ({ token: (await newToken(cookie, site.id, scope)).token })));
  const one = boards(site, `/${board.id}`);
  const seen = await ok('GET', one, undefined, read);
  assert.deepEqual(seen.content.groups[0].tiles[1], { id: 'b', width: 6, height: 'medium', closed: true });
  assert.ok(!JSON.stringify(seen).includes(second.name) && !JSON.stringify(seen).includes('Pages du second'));
  assert.deepEqual([seen.insights.map((i) => i.id), seen.created_by, seen.restricted], [[here], null, false]);
  assert.ok(total(await tile(site, board, 'a', {}, read)) > 0);
  assert.equal((await call('POST', `${one}/tiles/b/report`, { ...read, body: {} })).status, 404);
  assert.equal((await call('PATCH', one, { ...read, body: { version: 1, name: 'x' } })).status, 403);

  // Qui ne voit pas une tuile peut la déplacer ou l'ôter, jamais la changer ni la perdre par mégarde.
  const moved = structuredClone(seen.content);
  moved.groups[0].tiles.reverse();
  moved.groups[0].tiles[1].width = 3;
  const after = await ok('PATCH', one, { version: seen.version, content: moved }, admin);
  assert.deepEqual(after.content.groups[0].tiles[1], { id: 'b', width: 3, height: 'medium', closed: true });
  const whole = await ok('GET', one);
  assert.deepEqual(whole.content.groups[0].tiles[1], { id: 'b', width: 3, height: 'medium', insight: there, own: { period: WEEK } });
  for (const [bad, why] of [
    [{ id: 'z', insight: there }, 'l\'analyse d\'un site fermé'], [{ id: 'z', insight: 999_999_999 }, 'une analyse inconnue'], [{ id: 'z', closed: true }, 'une tuile fermée inconnue'],
  ]) {
    const res = await call('PATCH', one, { ...admin, body: { version: after.version, content: { groups: [{ tiles: [bad] }] } } });
    assert.equal(res.status, 400, why);
  }
  // Une même phrase, que l'analyse n'existe pas ou qu'elle soit fermée.
  const said = await Promise.all([there, 999_999_999].map(async (insight) =>
    (await call('POST', boards(site), { ...admin, body: { name: 'x', content: { groups: [{ tiles: [{ insight }] }] } } })).body));
  assert.deepEqual(said[0], said[1]);

  // Le second site sait quel tableau le montre ; un jeton du second site n'en sait rien.
  const listed = await ok('GET', boards(second));
  assert.deepEqual(listed.elsewhere.filter((d) => d.id === board.id), [{ id: board.id, name: 'Suivi', project_id: site.id, project: site.name }]);
  assert.deepEqual((await ok('GET', boards(second), undefined, { token: (await newToken(cookie, second.id, 'read')).token })).elsewhere, []);
  assert.equal((await ok('GET', insights(second, `/${there}`))).dashboards, 1);
  const stranger = { cookie: await login('autre@synalyse.test') };
  for (const [method, path, body] of [['GET', one], ['GET', boards(site)], ['PATCH', one, { version: 1 }], ['DELETE', one], ['POST', `${one}/tiles/a/report`, {}]]) {
    assert.equal((await call(method, path, { ...stranger, body })).status, 404, `${method} ${path}`);
  }
  assert.equal((await call('GET', boards(second, `/${board.id}`), { cookie })).status, 404, 'le tableau d\'un autre site');
});

test('un tableau se crée avec ses analyses, sur plusieurs sites, tout ou rien', async () => {
  const project = await newProject(cookie);
  const body = {
    name: 'Tous les sites',
    content: { groups: [{ name: 'Visites', tiles: [{ id: 'un' }, { id: 'deux' }, { id: 'lien', link: { label: 'Le site', url: 'https://demo.test' } }] }] },
    insights: [{ tile: 'un', name: 'Ici', query: trends() }, { tile: 'deux', project_id: second.id, name: 'Là', query: trends() }],
  };
  const count = async (p) => (await ok('GET', insights(p, '?limit=200'))).insights.length;
  const before = await count(second);
  for (const [change, status] of [
    [{ insights: [...body.insights, { tile: 'lien', name: 'x', query: trends() }] }, 400],
    [{ insights: [body.insights[0]] }, 400], // la tuile « deux » reste vide
    [{ insights: [body.insights[0], { ...body.insights[1], query: trends({ series: [] }) }] }, 400],
    [{ insights: [body.insights[0], { ...body.insights[1], name: ' ' }] }, 400],
    [{ insights: [body.insights[0], { ...body.insights[1], project_id: 999_999_999 }] }, 404],
    [{ name: '' }, 400],
  ]) assert.equal((await call('POST', boards(project), { cookie, body: { ...body, ...change } })).status, status, JSON.stringify(change).slice(0, 120));
  assert.deepEqual([await count(project), await count(second)], [0, before], 'un refus n\'enregistre rien');
  const { token } = await newToken(cookie, project.id, 'admin');
  assert.equal((await call('POST', boards(project), { token, body })).status, 404, 'le jeton d\'un site n\'écrit pas sur un autre');

  const board = await ok('POST', boards(project), body);
  assert.deepEqual(board.insights.map((one) => [one.project_id, one.name, one.query.series.length]).sort(), [[project.id, 'Ici', 1], [second.id, 'Là', 1]].sort());
  assert.deepEqual([board.tiles, board.version, await count(project), await count(second)], [3, 1, 1, before + 1]);
  assert.ok(total(await tile(project, board, 'deux')) > 0);
  const [entry] = (await journal(second)).filter((e) => e.action === 'insight.create');
  assert.equal(entry.after.name, 'Là');

  // Supprimé avec ses analyses : seulement celles qu'aucun autre tableau ne montre.
  const [mine, other] = [board.insights.find((i) => i.project_id === project.id).id, board.insights.find((i) => i.project_id === second.id).id];
  const copy = await create(second, [{ insight: other }]);
  assert.ok((await ok('GET', boards(project, `/${board.id}`))).insights.find((i) => i.id === other).elsewhere);
  assert.deepEqual(await ok('DELETE', boards(project, `/${board.id}?insights=true`)), { deleted: board.id, insights: [mine] });
  assert.equal((await call('GET', insights(project, `/${mine}`), { cookie })).status, 404);
  assert.deepEqual(await ok('DELETE', boards(second, `/${copy.id}`)), { deleted: copy.id, insights: [] });
  assert.equal((await ok('GET', insights(second, `/${other}`))).dashboards, 0);
  assert.equal((await call('GET', boards(project, `/${board.id}`), { cookie })).status, 404);
});

test('deux personnes ne s\'effacent pas, et le journal ne garde que ce qui compte', async () => {
  const project = await newProject(cookie);
  const id = await save(project, trends());
  const board = await create(project, [{ id: 'a', insight: id }, { id: 'b', text: 'Bonjour' }]);
  const one = boards(project, `/${board.id}`);
  const wide = structuredClone(board.content); wide.groups[0].tiles[0].width = 6;
  const next = await ok('PATCH', one, { version: 1, content: wide });
  assert.equal(next.version, 2);
  const late = await call('PATCH', one, { cookie, body: { version: 1, name: 'Trop tard' } });
  assert.deepEqual([late.status, late.body.error.code], [409, 'conflict']);
  const same = await ok('PATCH', one, { version: 2, content: wide });
  assert.deepEqual([same.version, same.updated_at], [2, next.updated_at], 'rien n\'a changé');
  const trace = async () => (await journal(project)).filter((e) => e.target.type === 'dashboard');
  assert.deepEqual((await trace()).map((e) => e.action), ['dashboard.create'], 'élargir une tuile ne laisse rien au journal');

  const kept = structuredClone(wide); kept.settings = { filters: [on('utm_source', 'lettre-secrete')] };
  await ok('PATCH', one, { version: 2, name: 'Ventes', content: kept });
  kept.settings.filters[0].values = ['autre-lettre'];
  await ok('PATCH', one, { version: 3, content: kept });
  const [values, edit] = await trace();
  assert.deepEqual([edit.before, edit.after], [{ name: 'Suivi', conditions: [], content: null }, { name: 'Ventes', conditions: ['session.utm_source'], content: { changed: true } }]);
  assert.deepEqual(values.after, { content: { changed: true } });
  assert.ok(!JSON.stringify(await trace()).includes('lettre'), 'ni la valeur d\'une condition');

  // L'analyse supprimée laisse sa tuile, et le tableau reste modifiable.
  await ok('DELETE', insights(project, `/${id}`));
  const orphan = await ok('GET', one);
  assert.deepEqual([orphan.insights, orphan.content.groups[0].tiles[0].insight], [[], id]);
  assert.equal((await call('POST', `${one}/tiles/a/report`, { cookie, body: {} })).status, 404);
  assert.equal((await ok('PATCH', one, { version: 4, content: { ...orphan.content, tabs: true } })).content.tabs, true);
  await ok('DELETE', one);
  assert.equal((await call('DELETE', one, { cookie })).status, 404);
});

test('une condition qui peut nommer quelqu\'un ne se donne qu\'à qui voit les personnes', async () => {
  const project = await newProject(cookie);
  const [plain, named] = [await save(project, trends()), await save(project, trends({ where: { groups: [{ filters: [ana] }] } }), 'Ana')];
  const board = await create(project, [{ id: 'a', insight: plain, own: { filters: [{ ...ana, key: 'nom' }, on('os', 'iOS')] } }, { id: 'b', insight: named }, { id: 'c', insight: plain, own: { alone: true } }],
    { content: { settings: { filters: [ana, on('browser', 'Firefox')] } } });
  const { token } = await newToken(cookie, project.id, 'read');
  const seen = await ok('GET', boards(project, `/${board.id}`), undefined, { token });
  assert.ok(!JSON.stringify(seen).includes('ana@'));
  assert.deepEqual([seen.restricted, seen.content.settings.filters.length, seen.content.groups[0].tiles[0].own.filters.length], [true, 1, 1]);
  assert.deepEqual(seen.insights.map((i) => [i.state, i.query === null]), [['open', false], ['restricted', true]]);
  const statuses = await Promise.all(['a', 'b', 'c'].map(async (id) => (await call('POST', boards(project, `/${board.id}/tiles/${id}/report`), { token, body: {} })).status));
  assert.deepEqual(statuses, [403, 403, 200]);
  assert.equal((await call('POST', boards(project, `/${board.id}/tiles/a/report`), { token, body: { settings: { filters: [ana] } } })).status, 403, 'ni en l\'essayant');
  const personal = await newToken(cookie, project.id, 'read_personal');
  assert.equal((await ok('GET', boards(project, `/${board.id}`), undefined, { token: personal.token })).restricted, false);
});

test('le support qui modifie sans voir les personnes n\'efface pas ce qu\'on lui tait', { skip: !CLI }, async () => {
  const email = `support-tableaux-${Date.now()}@synalyse.test`;
  const prefix = process.env.SYNALYSE_TEST_CLI_PREFIX;
  await promisify(execFile)(CLI, [...(prefix ? [prefix] : []), 'admin', 'create', '--email', email, '--support'], { env: { ...process.env, SYNALYSE_ADMIN_PASSWORD: PASSWORD } });
  const project = await newProject(cookie);
  const id = await save(project, trends());
  const board = await create(project, [{ id: 'a', insight: id }], { content: { settings: { filters: [ana] } } });
  const free = await create(project, [{ id: 'a', insight: id }]);
  const grant = await ok('POST', `${API}/orgs/${project.org_id}/support`, { project_id: project.id, hours: 1, write: true });
  try {
    const support = { cookie: await login(email) };
    const seen = await ok('GET', boards(project, `/${board.id}`), undefined, support);
    assert.deepEqual([seen.restricted, seen.content.settings], [true, undefined]);
    const patch = (which, body) => call('PATCH', boards(project, `/${which.id}`), { ...support, body: { version: which.version, ...body } });
    assert.equal((await patch(board, { content: seen.content })).status, 403);
    assert.equal((await patch(board, { name: 'Renommé' })).status, 200, 'le nom, lui, se change');
    assert.deepEqual((await ok('GET', boards(project, `/${board.id}`))).content.settings.filters, [ana]);
    assert.equal((await patch(free, { content: { ...free.content, settings: { filters: [ana] } } })).status, 403);
    assert.equal((await patch(free, { content: { ...free.content, settings: { filters: [on('os', 'iOS')] } } })).status, 200);
  } finally {
    await call('DELETE', `${API}/orgs/${project.org_id}/support/${grant.id}`, { cookie });
  }
});

test('sans bandeau, une condition ferme la tuile au lieu de compter autre chose', async () => {
  const exempt = await newProject(cookie, { exempt: true });
  const id = await save(exempt, { kind: 'trends', series: [{}] });
  const board = await create(site, [{ id: 'a', insight: id }, { id: 'b', insight: id, own: { alone: true } }], { content: { settings: { filters: [on('os', 'iOS')] } } });
  const closed = await call('POST', boards(site, `/${board.id}/tiles/a/report`), { cookie, body: {} });
  assert.deepEqual([closed.status, closed.body.error.code], [403, 'forbidden']);
  assert.match(closed.body.error.message, /sans bandeau/);
  const hour = await tile(site, board, 'b', { settings: { period: 'today', interval: 'hour', filters: [on('os', 'iOS')] } });
  assert.deepEqual([hour.interval, hour.rounded ?? true], ['day', true], 'ni le pas de l\'heure');
});

test('la liste se lit par pages et par nom, et une demande mal formée dit pourquoi', async () => {
  const project = await newProject(cookie);
  for (const name of ['Ventes', 'Vente flash', 'Audience']) await ok('POST', boards(project), { name });
  const first = await ok('GET', boards(project, '?limit=2'));
  const rest = await ok('GET', boards(project, `?limit=2&cursor=${first.next_cursor}`));
  assert.deepEqual([...first.dashboards, ...rest.dashboards].map((d) => d.name), ['Audience', 'Vente flash', 'Ventes']);
  assert.equal(rest.next_cursor, null);
  assert.deepEqual((await ok('GET', boards(project, '?q=VENTE'))).dashboards.map((d) => [d.name, d.tiles]), [['Vente flash', 0], ['Ventes', 0]]);
  assert.equal((await call('GET', boards(project, '?cursor=zzz'), { cookie })).status, 400);

  const refused = async (content) => (await call('POST', boards(project), { cookie, body: { name: 'x', content } })).body.error;
  assert.match((await refused({ groups: [{ tiles: [{ link: { label: 'x', url: 'javascript:alert(1)' } }] }] })).message, /https:\/\//);
  assert.match((await refused({ groups: Array.from({ length: 2 }, () => ({ tiles: Array(26).fill({ text: 'x' }) })) })).message, /50 tuiles/);
  assert.match((await refused({ groups: [{ tiles: Array(30).fill({ text: 'x'.repeat(1900) }) }] })).message, /trop long/);
  assert.equal((await refused({ groupes: [] })).code, 'invalid_body');
});

test('un tableau ou une analyse plus récents que ce serveur ne ferment pas le reste', { skip: !PSQL }, async () => {
  const project = await newProject(cookie);
  const [old, recent] = [await save(project, trends()), await save(project, trends())];
  const board = await create(project, [{ id: 'a', insight: old }, { id: 'b', insight: recent }]);
  await sql(`UPDATE insights SET query = query || '{"nouveau": true}' WHERE id = ${recent};`);
  const seen = await ok('GET', boards(project, `/${board.id}`));
  assert.deepEqual(seen.insights.map((i) => i.state), ['open', 'newer']);
  assert.equal((await call('POST', boards(project, `/${board.id}/tiles/b/report`), { cookie, body: {} })).status, 409);
  await tile(project, board, 'a');
  await sql(`UPDATE dashboards SET content = content || '{"nouveau": true}' WHERE id = ${board.id};`);
  assert.equal((await call('GET', boards(project, `/${board.id}`), { cookie })).status, 409);
  assert.equal((await ok('GET', boards(project))).dashboards.length, 1, 'la liste le montre toujours');
  assert.deepEqual(await ok('DELETE', boards(project, `/${board.id}?insights=true`)), { deleted: board.id, insights: [] });
});
