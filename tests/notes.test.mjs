// Notes datées (docs/analyses.md) : à l'heure du site, pour tout le site ou une seule analyse, et vraiment effacées.
import test, { before } from 'node:test';
import assert from 'node:assert/strict';
import { API, call, login, newProject, newToken } from './helpers.mjs';

let cookie; let site; let other;
const notes = (project, path = '') => `${API}/projects/${project.id}/annotations${path}`;
async function ok(method, path, body, auth = { cookie }) {
  const res = await call(method, path, { ...auth, body });
  assert.equal(res.status, 200, `${method} ${path} ${JSON.stringify(res.body)}`);
  return res.body;
}
const refused = async (method, path, body, status, auth = { cookie }) => {
  const res = await call(method, path, { ...auth, body });
  assert.equal(res.status, status, `${method} ${path} ${JSON.stringify(res.body)}`);
  return res.body.error;
};
const texts = (page) => page.annotations.map((note) => note.text);
const insight = async (project) => (await ok('POST', `${API}/projects/${project.id}/insights`, { name: 'Visites', query: { kind: 'trends', series: [{}] } })).id;

before(async () => {
  cookie = await login();
  site = await newProject(cookie);
  other = await newProject(cookie);
});

test('une note se lit à sa date, sur le site ou sur sa seule analyse', async () => {
  const [mine, its] = [await insight(site), await insight(site)];
  const day = await ok('POST', notes(site), { at: '2026-12-10', text: '  Lancement de la campagne  ' });
  assert.deepEqual([day.at, day.text, day.insight_id], ['2026-12-10', 'Lancement de la campagne', null]);
  assert.equal(typeof day.created_by, 'string');
  await ok('POST', notes(site), { at: '2026-12-10T14:30', text: 'Panne', insight_id: mine });
  await ok('POST', notes(site), { at: '2026-12-31T23:59', text: 'Dernière minute', insight_id: its });
  await ok('POST', notes(site), { at: '2027-01-01', text: 'Nouvel an' });
  assert.deepEqual(texts(await ok('GET', notes(site))), ['Nouvel an', 'Dernière minute', 'Panne', 'Lancement de la campagne']);
  assert.deepEqual(texts(await ok('GET', notes(site, '?from=2026-12-10&to=2026-12-31'))), ['Dernière minute', 'Panne', 'Lancement de la campagne'], 'le dernier jour est compris');
  assert.deepEqual(texts(await ok('GET', notes(site, `?insight=${mine}`))), ['Nouvel an', 'Panne', 'Lancement de la campagne']);
  assert.deepEqual(texts(await ok('GET', notes(other))), [], 'un autre site n’en voit rien');

  // Page par page, sans en perdre, même à la même date.
  await ok('POST', notes(site), { at: '2026-12-10', text: 'Même jour' });
  const read = [];
  for (let cursor = ''; cursor !== null;) {
    const page = await ok('GET', notes(site, `?limit=1${cursor ? `&cursor=${cursor}` : ''}`));
    read.push(...texts(page));
    cursor = page.next_cursor;
  }
  assert.deepEqual(read, ['Nouvel an', 'Dernière minute', 'Panne', 'Même jour', 'Lancement de la campagne']);

  // Une analyse supprimée emporte les siennes.
  await ok('DELETE', `${API}/projects/${site.id}/insights/${mine}`);
  assert.ok(!texts(await ok('GET', notes(site))).includes('Panne'));
});

test('une note se corrige, puis s\'efface avec son texte ; le journal ne garde que sa date', async () => {
  const project = await newProject(cookie);
  const note = await ok('POST', notes(project), { at: '2026-12-01', text: 'Appel de Mme Martin' });
  const moved = await ok('PUT', notes(project, `/${note.id}`), { at: '2026-12-02T08:00', text: 'Appel d’une cliente' });
  assert.deepEqual([moved.at, moved.text, moved.id], ['2026-12-02T08:00', 'Appel d’une cliente', note.id]);
  await ok('PUT', notes(project, `/${note.id}`), { at: '2026-12-02T08:00', text: 'Appel d’une cliente' });
  await ok('DELETE', notes(project, `/${note.id}`));
  await refused('DELETE', notes(project, `/${note.id}`), undefined, 404);
  await refused('PUT', notes(project, `/${note.id}`), { at: '2026-12-02', text: 'x' }, 404);
  const { entries } = await ok('GET', `${API}/orgs/${project.org_id}/audit?limit=50&project=${project.id}&action=annotation.`);
  assert.deepEqual(entries.map((entry) => entry.action), ['annotation.delete', 'annotation.update', 'annotation.create'], 'renvoyée telle quelle, elle n’écrit rien');
  assert.ok(!JSON.stringify(entries).includes('Appel'), JSON.stringify(entries));
});

test('ce qui est mal écrit est refusé, et les droits sont ceux des analyses', async () => {
  for (const body of [{ at: 'hier', text: 'x' }, { at: '2026-02-30', text: 'x' }, { at: '2026-12-01', text: '   ' }, { at: '2026-12-01', text: 'x', insight_id: await insight(other) }, { at: '0012-01-01', text: 'x' }]) {
    assert.equal((await refused('POST', notes(site), body, 400)).code, 'bad_request', JSON.stringify(body));
  }
  await refused('POST', notes(site), { at: '2026-12-01', text: 'x', couleur: 'rouge' }, 422);
  for (const query of ['?from=hier', '?to=99999-01-01', '?insight=x', '?cursor=x', '?from=-200000-01-01']) await refused('GET', notes(site, query), undefined, 400);
  assert.equal((await ok('POST', notes(site), { at: '2026-12-01', text: 'é'.repeat(900) })).text.length, 400);

  const read = { token: (await newToken(cookie, site.id, 'read')).token };
  const admin = { token: (await newToken(cookie, site.id, 'admin')).token };
  const page = await ok('GET', notes(site), undefined, read);
  assert.ok(page.annotations.length && page.annotations.every((note) => note.created_by === null), 'un jeton ne lit pas les noms');
  await refused('POST', notes(site), { at: '2026-12-01', text: 'x' }, 403, read);
  assert.equal((await ok('POST', notes(site), { at: '2026-12-01', text: 'Mise en ligne' }, admin)).created_by, null);
  await refused('GET', notes(other), undefined, 404, read);
  await refused('GET', notes(site), undefined, 401, {});
});
