import test from 'node:test';
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { BASE, BROWSER, call, dayIn, login, newProject } from './helpers.mjs';

const exec = promisify(execFile);
const script = fileURLToPath(new URL('../bin/compare-matomo.mjs', import.meta.url));
const dateAgo = (days) => dayIn('UTC', new Date(Date.now() - days * 86_400_000));

/** Matomo d'essai : une réponse par méthode et par période, et la liste des appels reçus. */
async function fakeMatomo(token, reports) {
  const calls = [];
  const server = createServer(async (request, response) => {
    let body = '';
    for await (const chunk of request) body += chunk;
    const fields = Object.fromEntries(new URLSearchParams(body));
    calls.push({ url: request.url, ...fields });
    const known = fields.token_auth === token && reports[fields.method];
    response.setHeader('content-type', 'application/json');
    response.end(JSON.stringify(known ? known[fields.date] ?? [] : { result: 'error', message: 'refus' }));
  });
  await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
  return { url: `http://127.0.0.1:${server.address().port}`, calls, close: () => server.close() };
}

test('la comparaison avec Matomo additionne les jours gardés, sources et pages comprises', async (t) => {
  const cookie = await login();
  const project = await newProject(cookie, { timezone: 'UTC' });
  const site = String(project.id + 300_000);
  const root = `/api/v1/projects/${project.id}`;
  assert.equal((await call('PATCH', root, { cookie, body: { matomo_site_id: Number(site) } })).status, 200);
  const { token } = (await call('POST', `${root}/tokens`, { cookie, body: { name: 'Comparaison', scope: 'read', matomo_compatible: true } })).body;

  const [first, skipped, last] = [dateAgo(4), dateAgo(3), dateAgo(2)];
  const hit = (day, visitor, props) => ({ visitor, ts: Date.parse(`${day}T09:00:00Z`), u: 'https://demo.test/fr', ua: BROWSER, ...props });
  const imported = await call('POST', `${root}/import`, { cookie, body: { events: [
    hit(first, 'a', { r: 'https://www.google.fr/' }), hit(first, 'a', { t: 'event', n: 'Acheter' }),
    hit(skipped, 'a', {}), hit(last, 'b', { u: 'https://demo.test/fr/?source=lettre' }),
  ] } });
  assert.equal(imported.body.accepted, 4);

  const matomo = await fakeMatomo('jeton-matomo-essai', {
    'VisitsSummary.get': { [`${first},${last}`]: {
      [first]: { nb_visits: 2, nb_uniq_visitors: 2, nb_actions: 3 }, [skipped]: { nb_visits: 99, nb_uniq_visitors: 99, nb_actions: 99 }, [last]: [],
    } },
    'Actions.get': { [`${first},${last}`]: { [first]: { nb_pageviews: 2 }, [skipped]: { nb_pageviews: 99 }, [last]: [] } },
    'Referrers.getReferrerType': { [`${first},${first}`]: [
      { label: 'Search Engines', segment: 'referrerType==search', nb_visits: 1 }, { label: 'Direct Entry', segment: 'referrerType==direct', nb_visits: '1' },
    ] },
    'Actions.getPageUrls': { [`${first},${first}`]: [{ label: '/fr', url: 'https://demo.test/fr?x=1', nb_hits: 1 }, { label: '/index', nb_hits: 1 }] },
    'Events.getAction': { [`${first},${first}`]: [{ label: 'Acheter', nb_events: 1 }] },
  });
  t.after(matomo.close);
  const run = (args = [], env = {}) => exec(process.execPath, [script, site, first, last, '--sans', skipped, ...args], {
    env: { ...process.env, MATOMO_URL: matomo.url, MATOMO_TOKEN: 'jeton-matomo-essai', SYNALYSE_URL: BASE, SYNALYSE_TOKEN: token, ...env },
  });

  const totals = JSON.parse((await run(['--json'])).stdout);
  const pair = (reference, received) => ({ matomo: reference, synalyse: received });
  assert.deepEqual([totals.jours, totals.jours_ecartes], [2, [skipped]]);
  assert.deepEqual(totals.totaux, { visites: pair(2, 2), visiteurs_uniques: pair(2, 2), pages_vues: pair(2, 2), actions: pair(3, 3) });
  assert.deepEqual(totals.sources, { direct: pair(1, 1), search: pair(1, 1) });
  assert.deepEqual(totals.evenements, pair(1, 1));
  assert.deepEqual(Object.keys(totals.par_jour), [first, last]);
  assert.deepEqual(totals.par_jour[last].visites, pair(0, 1));
  assert.doesNotMatch(JSON.stringify(totals), /\/fr|Acheter/, 'des totaux seulement');

  // Le jeton reste dans le corps, et le jour écarté n'est demandé à aucun rapport de période.
  assert.ok(matomo.calls.every((c) => c.url === '/index.php' && c.idSite === site));
  assert.deepEqual(matomo.calls.filter((c) => c.method === 'Actions.getPageUrls').map((c) => c.date), [`${first},${first}`, `${last},${last}`]);

  // En texte : les pages de même chemin sont réunies, paramètres et barre finale ôtés.
  const { stdout } = await run();
  assert.match(stdout, /Visiteurs uniques/);
  assert.match(stdout, /'\/fr' *│ 1 +│ 2 /);
  assert.match(stdout, /'\/' *│ 1 +│ 0 /);

  await assert.rejects(run([], { MATOMO_TOKEN: 'jeton-faux' }), (error) => error.code === 1
    && /MATOMO refuse/.test(error.stderr) && !error.stderr.includes('jeton-faux'));
});
