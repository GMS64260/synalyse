// Interface embarquée : fichiers servis, en-têtes de sécurité, cache.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { BASE, login, newProject, probe } from './helpers.mjs';
import { csvOf, emptiness, notes, placed, viewOf } from '../web/answer.js';
import { composed, conditionText, fitsExempt } from '../web/definition.js';
import { modelsOf } from '../web/modeles.js';
import { blocks, inline, safeUrl } from '../web/texte.js';
import { csv, cut } from '../web/ui.js';

test('la page d\'accueil est servie avec une politique de sécurité stricte', async () => {
  const res = await fetch(BASE + '/');
  assert.equal(res.status, 200);
  assert.match(res.headers.get('content-type'), /text\/html/);
  const csp = res.headers.get('content-security-policy');
  assert.match(csp, /default-src 'none'/);
  assert.match(csp, /script-src 'self'/);
  assert.match(csp, /frame-ancestors 'none'/);
  assert.ok(!csp.includes('unsafe-inline'));
  assert.equal(res.headers.get('x-content-type-options'), 'nosniff');
  const html = await res.text();
  assert.ok(!/<script(?![^>]*src=)/.test(html), 'aucun script en ligne');
  assert.ok(!/https?:\/\//.test(html), 'aucune ressource tierce');
});

test('les fichiers de l\'interface sont revalidés par ETag', async () => {
  // Un module oublié dans la liste des fichiers servis laisserait l'écran vide.
  const modules = readdirSync(new URL('../web/', import.meta.url)).filter((name) => name.endsWith('.js'));
  for (const [name, type] of [...modules.map((name) => [name, /javascript/]), ['app.css', /css/], ['manrope.woff2', /font\/woff2/], ['logo.svg', /svg/]]) {
    const res = await probe(`/assets/${name}`);
    assert.equal(res.status, 200, name);
    assert.match(res.headers.get('content-type'), type);
    const etag = res.headers.get('etag');
    const again = await probe(`/assets/${name}`, { headers: { 'if-none-match': etag } });
    assert.equal(again.status, 304, name);
  }
  // Le CSS et le JS ne chargent rien depuis un tiers.
  const css = await (await fetch(`${BASE}/assets/app.css`)).text();
  assert.ok(!/url\(["']?https?:/.test(css));
});

test('les couleurs sombres sont les mêmes, que l\'appareil ou l\'adresse les demande', async () => {
  const css = await (await fetch(`${BASE}/assets/app.css`)).text();
  const colors = (from) => { const at = css.indexOf(from); assert.ok(at > 0, from); return css.slice(css.indexOf('{', at) + 1, css.indexOf('}', at)).split(';').map((line) => line.trim()).filter(Boolean); };
  assert.deepEqual(colors(':root:not([data-theme="light"])'), colors(':root[data-theme="dark"]'));
});

test('un projet donne l\'adresse publique de son traceur', async () => {
  const project = await newProject(await login());
  // null : SYNALYSE_BASE_URL n'est pas réglée, l'interface donne sa propre adresse.
  const res = await fetch(project.tracker_url ?? `${BASE}/c.js`);
  assert.equal(res.status, 200);
  assert.match(res.headers.get('content-type'), /javascript/);
  assert.match(await res.text(), /data-key/);
});

test('seuls les fichiers prévus sont servis', async () => {
  for (const name of ['index.html', 'inconnu.js', '..%2fCargo.toml', '%2e%2e%2f%2e%2e%2fetc%2fpasswd', 'fonts%2fOFL.txt']) {
    assert.equal((await probe(`/assets/${name}`)).status, 404, name);
  }
  assert.equal((await probe('/n-importe-quoi')).status, 404);
});

// ——— Analyses à l'écran : ce qui se calcule sans navigateur ———

const plain = (text) => text.replace(/[\u00a0\u202f]/g, ' ');
const draft = (series, more = {}) => ({ kind: 'trends', by: [], formulas: [], groups: [], compare: '', look: { chart: 'line', format: 'number', targets: [] },
  series: series.map((one) => ({ what: 'site', math: 'sessions', events: [], filters: [], label: '', ...one })), ...more });
const answer = (lines, more = {}) => ({ kind: 'trends', from: '2026-12-01', to: '2026-12-02', interval: 'day', axis: ['2026-12-01', '2026-12-02'], incomplete: [], compared: null, unread: [], rounded: false,
  measured_from: '2026-01-01', detail_from: null, computed_at: '2026-12-02T10:00:00Z', lines: lines.map((line) => ({ labels: [], rest: false, adds: true, estimated: false, previous: null, ...line })), ...more });

test('la série F n\'est pas une formule, et un maximum ne donne pas d\'écart', () => {
  const letters = [...'ABCDEF'];
  const six = viewOf(answer(letters.map((id) => ({ id, values: [1, 2], total: 3 }))), draft(letters.map((id) => ({ id }))), []);
  assert.equal(six.drawn.length, 6);
  const rate = draft([{ id: 'A' }], { formulas: [{ id: 'F1', expr: 'A*2', label: '' }] });
  assert.deepEqual(viewOf(answer([{ id: 'A', values: [1, 2], total: 3 }, { id: 'F1', values: [2, 4], total: 6 }]), rate, []).drawn.map((line) => line.id), ['F1']);

  const gapOf = (estimated) => viewOf(answer([{ id: 'A', values: [70, 80], total: 150, previous: { values: [90, 110], total: 200, estimated } }]), draft([{ id: 'A' }]), []).lines[0].gap;
  assert.equal(plain(gapOf(false).text), '−25 %');
  assert.deepEqual([plain(gapOf(true).text), gapOf(true).tone], ['contre ≈ 200', '']);
});

test('le fichier dit « moins de 5 » où l\'écran le dit, et neutralise les formules', () => {
  const view = viewOf(answer([{ id: 'A', values: [0, 10], total: 10 }, { id: 'B', values: [0, 4], total: 4 }], { rounded: true }), draft([{ id: 'A', what: 'event', math: 'total', events: ['Devis'] }, { id: 'B' }]), []);
  assert.deepEqual(csvOf(view).trimEnd().split('\r\n'), ['\ufeffDate;Devis;Visites', '2026-12-01;moins de 5;0', '2026-12-02;10;4', 'Total;10;4']);
  assert.equal(csv([['=1+1', 'x,=1+1', 'x\t=1+1', 'a;b', 1.5, 39.75499999999999]]).trimEnd(), '\ufeff\'=1+1;"x,=1+1";"x\t=1+1";"a;b";1,5;39,755');
});

test('ce qui est inconnu ne se dit pas zéro', () => {
  const unknown = viewOf(answer([{ id: 'A', values: [null, null], total: null }], { measured_from: '2026-12-10' }), draft([{ id: 'A' }]), []);
  assert.match(plain(emptiness(unknown).text), /mesuré depuis le 10 décembre 2026 : avant, rien n’est connu/);
  const none = viewOf(answer([{ id: 'A', values: [0, 0], total: 0 }]), draft([{ id: 'A' }]), []);
  assert.match(emptiness(none).text, /Aucun résultat/);
  const stacked = viewOf(answer([{ id: 'A', values: [1, 2], total: 3, adds: false }, { id: 'B', values: [1, 2], total: 3, adds: false }]), draft([{ id: 'A' }, { id: 'B' }], { look: { chart: 'stacked', format: 'number', targets: [] } }), []);
  assert.ok(notes(stacked).some((text) => /une courbe remplace l’affichage « Barres empilées »/.test(plain(text))));
});

// ——— Tableaux de bord : ce qui se calcule sans navigateur ———

test('le texte d\'une tuile ne devient jamais du HTML, et ses liens n\'ouvrent que le web ou un e-mail', () => {
  assert.deepEqual(blocks('# Titre\nUne **ligne**\nsuite\n\n- a\n- b\n3. c\n<img src=x>'), [
    { tag: 'h1', lines: ['Titre'] }, { tag: 'p', lines: ['Une **ligne**', 'suite'] }, { tag: 'ul', lines: ['a', 'b'] }, { tag: 'ol', lines: ['c'], start: '3' }, { tag: 'p', lines: ['<img src=x>'] },
  ]);
  assert.deepEqual(inline('un **deux *trois*** `<b>` fin'), ['un ', { tag: 'strong', parts: ['deux ', { tag: 'em', parts: ['trois'] }] }, ' ', { tag: 'code', parts: ['<b>'] }, ' fin']);
  assert.deepEqual(inline('[là](https://exemple.fr/a)'), [{ tag: 'a', href: 'https://exemple.fr/a', parts: ['là'] }]);
  for (const url of ['javascript:alert(1)', 'JaVaScRiPt:alert(1)', 'data:text/html,x', 'vbscript:x', '//exemple.fr', '/chemin', 'exemple.fr']) assert.equal(safeUrl(url), null, url);
  assert.deepEqual(inline('[x](javascript:alert`1`)').filter((part) => part.tag === 'a'), []);
  assert.equal(safeUrl('mailto:contact@exemple.fr'), 'mailto:contact@exemple.fr');
  // Un texte de la plus grande taille se lit aussitôt, quels que soient ses signes.
  for (const text of ['*'.repeat(2000), '['.repeat(2000), '**a'.repeat(660), '`'.repeat(1999), '[a](b'.repeat(400)]) {
    const from = performance.now();
    inline(text);
    assert.ok(performance.now() - from < 200, text.slice(0, 5));
  }
});

test('l\'écran compose les réglages d\'une tuile comme le serveur', () => {
  const device = { on: 'session', key: 'device', op: 'is', values: ['2'] }; const other = { ...device, values: ['1'] }; const lang = { on: 'session', key: 'lang', op: 'is', values: ['fr'] };
  const common = { period: '30d', interval: 'week', filters: [device, lang] };
  assert.deepEqual(composed(common, {}), { period: '30d', interval: 'week', filters: [device, lang] });
  // Le pas choisi pour la période du tableau n'est pas celui d'une autre.
  assert.deepEqual(composed(common, { period: '7d' }), { period: '7d', interval: null, filters: [device, lang] });
  assert.deepEqual(composed(common, { filters: [other] }).filters, [lang, other]);
  assert.deepEqual(composed(common, { alone: true, filters: [other] }).filters, [other]);
  assert.equal(plain(conditionText(device)), 'Appareil est Mobile');
});

test('chaque modèle de tableau s\'enregistre et se calcule, avec ou sans bandeau', async () => {
  const cookie = await login();
  const ok = async (method, path, body) => {
    const res = await fetch(`${BASE}/api/v1${path}`, { method, headers: { cookie, origin: BASE, 'content-type': 'application/json' }, body: body && JSON.stringify(body) });
    assert.equal(res.status, 200, `${method} ${path} ${await res.clone().text()}`);
    return res.json();
  };
  const other = await newProject(cookie);
  for (const exempt of [false, true]) {
    const project = await newProject(cookie, { exempt });
    for (const [name, kind, value] of [['Contact', 'page', '/contact'], ['Devis', 'event', 'Devis'], ...(exempt ? [] : [['Blog', 'page_prefix', '/blog/']])]) await ok('POST', `/projects/${project.id}/goals`, { name, kind, value });
    const { goals } = await ok('GET', `/projects/${project.id}/goals`);
    const models = modelsOf(project, goals, { sites: [project, other], writes: () => true, org: 'Démo' });
    assert.deepEqual(models.map(([title]) => title), ['Vue d’ensemble', 'Objectifs', 'Tous les sites de Démo']);
    for (const [title, , model] of models) {
      const board = await ok('POST', `/projects/${project.id}/dashboards`, model);
      assert.equal(board.insights.length, model.insights.length, title);
      if (exempt && title !== 'Tous les sites de Démo') assert.ok(board.insights.every((one) => fitsExempt(one.query)), title);
      for (const tile of board.content.groups[0].tiles) await ok('POST', `/projects/${project.id}/dashboards/${board.id}/tiles/${tile.id}/report`, {});
    }
  }
  assert.deepEqual(modelsOf(other, [], {}).map(([title]) => title), ['Vue d’ensemble']);
});

test('une note se range au pas qui contient sa date', () => {
  const at = (answer, ...dates) => placed(answer, dates.map((date) => ({ at: date, text: date }))).map(({ step, notes }) => [step, notes.length]);
  const days = { kind: 'trends', interval: 'day', axis: ['2026-12-01', '2026-12-02', '2026-12-03'] };
  // L'API donne la plus récente d'abord ; un même jour réunit les siennes.
  assert.deepEqual(at(days, '2026-12-03T23:59', '2026-12-01T08:00', '2026-12-01'), [[0, 2], [2, 1]]);
  assert.deepEqual(at(days, '2026-11-30'), [], 'avant le premier pas');
  assert.deepEqual(at({ kind: 'lifecycle', interval: 'week', axis: ['2026-11-30', '2026-12-07'] }, '2026-12-06', '2026-12-07'), [[0, 1], [1, 1]]);
  assert.deepEqual(at({ kind: 'trends', interval: 'hour', axis: ['2026-12-01T00:00', '2026-12-01T01:00', '2026-12-01T02:00'] }, '2026-12-01T01:45', '2026-12-01'), [[0, 1], [1, 1]]);
  assert.deepEqual(at({ kind: 'stickiness', interval: 'day', axis: [1, 2, 3] }, '2026-12-01'), [], 'un axe sans dates');
});

test('un texte coupé ne garde jamais la moitié d\'un emoji', () => {
  assert.equal(cut('ab🎉cd', 3), 'ab');
  assert.equal(cut('ab🎉cd', 4), 'ab🎉');
  assert.equal(cut('ab🎉', -1), 'ab');
  assert.equal(cut('ab', 5), 'ab');
  assert.doesNotThrow(() => encodeURIComponent(cut('Demandes devis 2🎉 reçues', 17)));
});
