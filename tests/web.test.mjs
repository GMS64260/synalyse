// Interface embarquée : fichiers servis, en-têtes de sécurité, cache.
import test from 'node:test';
import assert from 'node:assert/strict';
import { readdirSync } from 'node:fs';
import { BASE, login, newProject, probe } from './helpers.mjs';
import { csvOf, emptiness, notes, viewOf } from '../web/answer.js';
import { csv } from '../web/ui.js';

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
  assert.equal(csv([['=1+1', 'x,=1+1', 'x\t=1+1', 'a;b', 1.5]]).trimEnd(), '\ufeff\'=1+1;"x,=1+1";"x\t=1+1";"a;b";1,5');
});

test('ce qui est inconnu ne se dit pas zéro', () => {
  const unknown = viewOf(answer([{ id: 'A', values: [null, null], total: null }], { measured_from: '2026-12-10' }), draft([{ id: 'A' }]), []);
  assert.match(plain(emptiness(unknown).text), /mesuré depuis le 10 décembre 2026 : avant, rien n’est connu/);
  const none = viewOf(answer([{ id: 'A', values: [0, 0], total: 0 }]), draft([{ id: 'A' }]), []);
  assert.match(emptiness(none).text, /Aucun résultat/);
  const stacked = viewOf(answer([{ id: 'A', values: [1, 2], total: 3, adds: false }, { id: 'B', values: [1, 2], total: 3, adds: false }]), draft([{ id: 'A' }, { id: 'B' }], { look: { chart: 'stacked', format: 'number', targets: [] } }), []);
  assert.ok(notes(stacked).some((text) => /une courbe remplace l’affichage « Barres empilées »/.test(plain(text))));
});
