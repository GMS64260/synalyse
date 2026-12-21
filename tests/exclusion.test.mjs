// Adresses exclues d'un site : ni comptées, ni enregistrées, ni montrées à qui n'administre pas.
import test from 'node:test';
import assert from 'node:assert/strict';
import { API, BASE, BROWSER, call, dayIn, eventually, login, newProject, newToken, probe, track } from './helpers.mjs';

/** Le serveur d'essai voit la machine des tests derrière un réseau Docker ou en local. */
const HERE = ['10.0.0.0/8', '127.0.0.0/8', '172.16.0.0/12', '192.168.0.0/16', '::1', 'fd00::/16'];
const today = dayIn('Europe/Paris');
const page = (path) => ({ u: `https://demo.test${path}` });
const patch = (cookie, project, body) => call('PATCH', `${API}/projects/${project.id}`, { cookie, body });
const pageviews = (cookie, project) =>
  call('GET', `${API}/projects/${project.id}/stats/summary?from=${today}&to=${today}`, { cookie }).then((r) => r.body.pageviews);
/** Une seule page comptée, y compris après le temps qu'il faut à une page indésirable pour arriver. */
const onlyOne = async (cookie, project) => {
  assert.equal(await eventually(() => pageviews(cookie, project), (n) => n >= 1), 1);
  await new Promise((r) => setTimeout(r, 400));
  assert.equal(await pageviews(cookie, project), 1);
};

test('un envoi d\'une adresse exclue reçoit la réponse habituelle et ne compte pas', async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  assert.deepEqual(project.excluded_ips, []);
  assert.equal((await patch(cookie, project, { excluded_ips: HERE })).status, 200);
  assert.equal((await track(project.public_key, [page('/exclue')])).status, 204);

  // La même machine compte de nouveau dès que la liste est vidée : c'est bien la liste qui l'écartait.
  assert.deepEqual((await patch(cookie, project, { excluded_ips: [] })).body.excluded_ips, []);
  assert.equal((await track(project.public_key, [page('/comptee')])).status, 204);
  await onlyOne(cookie, project);
});

test('une liste sans rapport avec le visiteur ne l\'écarte pas', async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  await patch(cookie, project, { excluded_ips: ['203.0.113.7', '2001:db8::/32'] });
  await track(project.public_key, [page('/')]);
  assert.equal(await eventually(() => pageviews(cookie, project), (n) => n >= 1), 1);
});

test('la compatibilité Matomo et les enregistrements suivent la même liste', async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  const site = project.id + 100_000;
  assert.equal((await patch(cookie, project, { matomo_site_id: site, recording: { enabled: true }, excluded_ips: HERE })).status, 200);
  const hit = (path) => probe(`/matomo.php?${new URLSearchParams({ idsite: site, rec: '1', send_image: '0', url: `https://demo.test${path}` })}`, { headers: { 'user-agent': BROWSER } });
  const chunk = () => probe(`/r?k=${project.public_key}&rid=${'a1'.repeat(16)}`, {
    method: 'POST', headers: { 'content-type': 'text/plain', 'user-agent': BROWSER },
    body: JSON.stringify({ d: 'visiteur-consentant-1', e: [{ type: 4, timestamp: Date.now(), data: { href: 'https://demo.test/', width: 1280, height: 720 } }] }),
  });
  assert.equal((await hit('/exclue')).status, 204);
  assert.equal((await chunk()).status, 410, 'l\'enregistreur s\'arrête');

  const kept = await patch(cookie, project, { excluded_ips: [] });
  assert.equal(kept.body.recording.enabled, true, 'vider la liste ne touche pas aux autres réglages');
  assert.equal((await hit('/comptee')).status, 204);
  await onlyOne(cookie, project);
});

test('les adresses sont remises en forme, bornées et refusées si elles sont illisibles', async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  const saved = await patch(cookie, project, { excluded_ips: [' 203.0.113.7/24', '203.0.113.0/24', '2001:DB8::1', '::ffff:198.51.100.4', ''] });
  assert.equal(saved.status, 200);
  assert.deepEqual(saved.body.excluded_ips, ['203.0.113.0/24', '2001:db8::1', '198.51.100.4']);
  for (const bad of ['exemple.fr', '203.0.113.7/33', '0.0.0.0/0', '::/0', '203.0.113.7:443']) {
    const refused = await patch(cookie, project, { excluded_ips: ['198.51.100.4', bad] });
    assert.equal(refused.status, 400, bad);
    assert.equal(refused.body.error.code, 'bad_request');
    assert.match(refused.body.error.message, /invalide/);
  }
  assert.equal((await patch(cookie, project, { excluded_ips: Array.from({ length: 51 }, (_, i) => `198.51.100.${i}`) })).status, 400);
  const after = await call('GET', `${API}/projects/${project.id}`, { cookie });
  assert.deepEqual(after.body.excluded_ips, saved.body.excluded_ips, 'un refus ne change rien');
  assert.deepEqual((await patch(cookie, project, { name: 'Renommé' })).body.excluded_ips, saved.body.excluded_ips, 'un autre réglage non plus');
});

test('la liste n\'est montrée qu\'à qui administre le site, et le journal n\'en garde que le nombre', async () => {
  const cookie = await login();
  const project = await newProject(cookie);
  await patch(cookie, project, { excluded_ips: ['203.0.113.7'] });
  await patch(cookie, project, { excluded_ips: ['203.0.113.8'] });

  const read = (token) => call('GET', `${API}/projects/${project.id}`, { token }).then((r) => r.body.excluded_ips);
  assert.equal(await read((await newToken(cookie, project.id, 'read')).token), null);
  assert.deepEqual(await read((await newToken(cookie, project.id, 'admin')).token), ['203.0.113.8']);
  const list = await call('GET', `${API}/orgs/${project.org_id}/projects`, { cookie });
  assert.equal(list.body.projects.find((p) => p.id === project.id).excluded_ips, null);

  const audit = await call('GET', `${API}/orgs/${project.org_id}/audit?action=project.update&project=${project.id}`, { cookie });
  assert.equal(audit.status, 200);
  assert.doesNotMatch(JSON.stringify(audit.body), /203\.0\.113/);
  assert.deepEqual(audit.body.entries.map((e) => [e.before.excluded_ips, e.after.excluded_ips]), [
    [{ count: 1, changed: false }, { count: 1, changed: true }],
    [{ count: 0, changed: false }, { count: 1, changed: true }],
  ], 'remplacer une adresse par une autre se voit aussi');
});
