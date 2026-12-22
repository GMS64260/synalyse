// Réponses de l'API avant une sauvegarde et après sa restauration, pour la tâche « restauration »
// (bin/dev restauration, CI) :
//   node tests/restauration/reponses.mjs --capturer <fichier>   interroge le serveur, écrit les réponses ;
//   node tests/restauration/reponses.mjs --comparer <fichier>   interroge le serveur sur la base
//                                                               restaurée et compare, sans écart admis.
// Les projets les plus récents des deux comptes d'essai : réglages, audience, objectifs, entonnoirs,
// rétention, analyses enregistrées, personnes et leur fil, enregistrements et leurs événements (qui viennent du dossier de
// données restauré), jetons, membres, journal d'audit (sans les connexions, que la capture elle-même
// ajoute). La période couvre les 800 jours qui finissent aujourd'hui : capture et comparaison se font
// le même jour.
import { createHash } from 'node:crypto';
import { readFile, writeFile } from 'node:fs/promises';
import { API, BASE, call, dayIn, login } from '../helpers.mjs';

const PROJETS_PAR_COMPTE = 25;
// Projets plus anciens dont les enregistrements sont relus en plus, par compte.
const PROJETS_ENREGISTRES = 3;

/** Écarts entre deux valeurs JSON : liste de { path, before, after }. (tests/reprise/reponses.mjs
 *  lance sa propre capture à l'import : la fonction est recopiée ici.) */
function differences(before, after, path = []) {
  if (Object.is(before, after)) return [];
  if (before && after && typeof before === 'object' && typeof after === 'object' && Array.isArray(before) === Array.isArray(after)) {
    const keys = new Set([...Object.keys(before), ...Object.keys(after)]);
    return [...keys].flatMap((k) => differences(before[k], after[k], [...path, k]));
  }
  return [{ path, before, after }];
}
const DIMENSIONS = ['channel', 'referrer', 'device', 'browser', 'entry', 'page', 'event'];

async function collecter() {
  const out = {};
  for (const email of ['dev@synalyse.test', 'autre@synalyse.test']) {
    const cookie = await login(email);
    const get = async (key, path) => {
      const res = await call('GET', path, { cookie });
      out[`${email} ${key}`] = { status: res.status, body: res.body };
      return res.body;
    };
    const me = await get('me', `${API}/me`);
    me.projects?.sort((a, b) => a.id - b.id);
    for (const org of me.organizations) {
      for (const prefix of ['project.', 'token.', 'goal.', 'funnel.', 'insight.', 'recording.', 'member.']) {
        await get(`org ${org.id} audit ${prefix}`, `${API}/orgs/${org.id}/audit?action=${prefix}&limit=100`);
      }
      await get(`org ${org.id} support`, `${API}/orgs/${org.id}/support`);
    }
    const projects = me.projects.filter((p) => p.role).slice(-PROJETS_PAR_COMPTE);
    for (const p of projects) {
      const root = `${API}/projects/${p.id}`;
      const project = await get(`${p.id} projet`, root);
      const to = dayIn(project.timezone);
      const from = new Date(Date.parse(`${to}T00:00:00Z`) - 799 * 86400000).toISOString().slice(0, 10);
      const range = `from=${from}&to=${to}`;
      await get(`${p.id} résumé`, `${root}/stats/summary?${range}`);
      for (const dim of DIMENSIONS) await get(`${p.id} répartition ${dim}`, `${root}/stats/breakdown?dim=${dim}&limit=50&${range}`);
      await get(`${p.id} objectifs`, `${root}/goals`);
      await get(`${p.id} conversions`, `${root}/goals/report?${range}`);
      const funnels = await get(`${p.id} entonnoirs`, `${root}/funnels`);
      for (const f of funnels.funnels ?? []) await get(`${p.id} entonnoir ${f.id}`, `${root}/funnels/${f.id}/report?${range}`);
      const insights = await get(`${p.id} analyses`, `${root}/insights?limit=200`);
      for (const one of insights.insights ?? []) {
        await get(`${p.id} analyse ${one.id}`, `${root}/insights/${one.id}`);
        const report = await get(`${p.id} calcul ${one.id}`, `${root}/insights/${one.id}/report?${range}&refresh=true`);
        // L'instant du calcul, et celui où s'arrête la période comparée, avancent d'une lecture à l'autre.
        delete report.computed_at;
        delete report.compared?.until;
      }
      await get(`${p.id} parcours`, `${root}/paths?${range}`);
      await get(`${p.id} rétention`, `${root}/retention?${range}&unit=month`);
      if (['owner', 'admin'].includes(project.role)) {
        await get(`${p.id} jetons`, `${root}/tokens`);
        await get(`${p.id} membres`, `${root}/members`);
      }
      const visitors = await get(`${p.id} personnes`, `${root}/visitors?limit=100`);
      if (visitors.next_cursor) await get(`${p.id} personnes page 2`, `${root}/visitors?limit=100&cursor=${visitors.next_cursor}`);
      for (const v of (visitors.visitors ?? []).slice(0, 5)) {
        await get(`${p.id} personne ${v.id}`, `${root}/visitors/${v.id}`);
        await get(`${p.id} personne ${v.id} fil`, `${root}/visitors/${v.id}/events?limit=200`);
      }
      await recordings(p.id);
    }
    // Les fichiers des enregistrements viennent du dossier de données, pas de la base : quelques
    // projets plus anciens qui en ont sont relus aussi, pour que la copie du dossier soit prouvée
    // même si les derniers projets n'en ont aucun.
    let extra = 0;
    for (const p of me.projects.filter((q) => q.role && !projects.includes(q)).reverse()) {
      if (extra >= PROJETS_ENREGISTRES) break;
      const probe = await call('GET', `${API}/projects/${p.id}/recordings?limit=1`, { cookie });
      if (probe.status !== 200 || !probe.body.recordings?.length) continue;
      await recordings(p.id);
      extra++;
    }

    async function recordings(id) {
      const root = `${API}/projects/${id}`;
      const list = await get(`${id} enregistrements`, `${root}/recordings?limit=200`);
      for (const r of (list.recordings ?? []).slice(0, 3)) {
        const res = await fetch(`${BASE}${root}/recordings/${r.id}/events`, { headers: { cookie } });
        const body = Buffer.from(await res.arrayBuffer());
        out[`${email} ${id} enregistrement ${r.id} événements`] = { status: res.status, bytes: body.length, sha256: createHash('sha256').update(body).digest('hex') };
      }
    }
  }
  return out;
}

/** Enregistrements relus avec succès et non vides : la preuve que le dossier de données suit. */
function relus(out) {
  return Object.entries(out).filter(([k, v]) => k.endsWith(' événements') && v.status === 200 && v.bytes > 0).length;
}

const [mode, file] = process.argv.slice(2);
if (mode === '--capturer' && file) {
  const out = await collecter();
  await writeFile(file, JSON.stringify(out) + '\n');
  console.log(`${Object.keys(out).length} réponses capturées sur ${BASE}, dont ${relus(out)} enregistrements relus`);
  if (!relus(out)) {
    console.error('aucun enregistrement relu : la comparaison ne prouverait pas la restauration du dossier de données');
    process.exit(1);
  }
} else if (mode === '--comparer' && file) {
  const expected = JSON.parse(await readFile(file, 'utf8'));
  const actual = await collecter();
  let problems = 0;
  for (const key of new Set([...Object.keys(expected), ...Object.keys(actual)])) {
    if (!(key in actual)) { console.log(`✗ ${key} : requête absente après restauration`); problems++; continue; }
    if (!(key in expected)) { console.log(`✗ ${key} : requête nouvelle après restauration`); problems++; continue; }
    for (const d of differences(expected[key], actual[key])) {
      problems++;
      if (problems <= 50) console.log(`✗ ${key} ${d.path.join('.')} : ${JSON.stringify(d.before)?.slice(0, 120)} → ${JSON.stringify(d.after)?.slice(0, 120)}`);
    }
  }
  console.log(`${Object.keys(expected).length} réponses comparées, ${problems} écart(s)`);
  if (problems) process.exit(1);
} else {
  console.error('usage : node tests/restauration/reponses.mjs --capturer|--comparer <fichier>');
  process.exit(2);
}
