// Outils communs aux tests d'intégration, lancés contre le serveur de développement.
import { description, validate } from './openapi.mjs';

export const BASE = process.env.SYNALYSE_DEV_URL || 'http://127.0.0.1:8292';
/** Préfixe de l'API. `SYNALYSE_API_PREFIX=/api` pour un binaire d'avant la version 1 (jeu de reprise). */
export const API = process.env.SYNALYSE_API_PREFIX || '/api/v1';
/** Chaque réponse JSON de l'API est validée contre sa description OpenAPI (tests/openapi.mjs). */
const VALIDATE = API === '/api/v1';
export const PASSWORD = 'dev-password-local-1234'; // comptes d'essai de la base de dev, voir bin/dev test
export const BROWSER = 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36';

/** Appel d'API. Renvoie { status, body } sans lever d'erreur : les tests vérifient aussi les refus. */
export async function call(method, path, { cookie, token, body, headers = {} } = {}) {
  const h = { ...headers };
  if (cookie) h.cookie = cookie;
  if (token) h.authorization = `Bearer ${token}`;
  if (body !== undefined) h['content-type'] = 'application/json';
  const res = await fetch(BASE + path, { method, headers: h, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let parsed = null;
  try { parsed = text ? JSON.parse(text) : null; } catch { parsed = text; }
  if (VALIDATE && path.startsWith(`${API}/`)) {
    validate(await description(BASE, API), method, path, res.status, res.headers.get('content-type'), parsed);
  }
  return { status: res.status, body: parsed, headers: res.headers };
}

/** Import, rejoué sur 503 après son Retry-After, comme le contrat de l'API le demande : un autre essai
 *  peut tenir au même moment la part du budget d'admission laissée aux envois en gros, ou une tâche de
 *  fond une journée du projet. */
export async function importEvents(auth, project, events) {
  for (let i = 0; ; i += 1) {
    const res = await call('POST', `${API}/projects/${project}/import`, { ...auth, body: { events } });
    if (res.status !== 503 || i === 5) return res;
    await new Promise((r) => setTimeout(r, Number(res.headers.get('retry-after') ?? 1) * 1000));
  }
}

/** Requête dont seuls l'état et les en-têtes comptent. Le corps est lu jusqu'au bout : une réponse
 *  volumineuse laissée en plan garde sa connexion ouverte et empêche le programme de test de finir. */
export async function probe(url, init) {
  const res = await fetch(url.startsWith('http') ? url : BASE + url, init);
  await res.arrayBuffer();
  return res;
}

/** Ouvre une session et renvoie la valeur d'en-tête Cookie à réutiliser. */
export async function login(email = 'dev@synalyse.test', password = PASSWORD) {
  const res = await call('POST', `${API}/auth/login`, { body: { email, password } });
  if (res.status !== 200) throw new Error(`connexion refusée pour ${email} : ${res.status}`);
  return res.headers.get('set-cookie').split(';')[0];
}

/** Crée un projet neuf dans l'organisation du compte : chaque test travaille sur ses propres données.
 *  Un site mesure sans bandeau par défaut ; les tests ont besoin de tout le reste (`exempt` à vrai :
 *  tests/sans-bandeau.test.mjs). */
export async function newProject(cookie, { name = `Essai ${Date.now()}-${Math.random().toString(36).slice(2, 7)}`, timezone = 'Europe/Paris', domains = ['demo.test'], exempt = false } = {}) {
  const me = await call('GET', `${API}/me`, { cookie });
  const org = me.body.organizations[0].id;
  const res = await call('POST', `${API}/orgs/${org}/projects`, { cookie, body: { name, timezone, domains, exempt_mode: exempt } });
  if (res.status !== 200) throw new Error(`création de projet refusée : ${res.status} ${JSON.stringify(res.body)}`);
  return res.body;
}

/** Un site dans l'aperçu de son organisation : d'autres essais en créent pendant ce temps, il peut être sur une page suivante. */
export async function siteOverview(cookie, project, range) {
  for (let cursor = ''; ;) {
    const { status, body } = await call('GET', `${API}/orgs/${project.org_id}/overview?${range}&limit=100${cursor}`, { cookie });
    if (status !== 200) throw new Error(`aperçu ${status} ${JSON.stringify(body)}`);
    const site = body.sites.find((one) => one.project_id === project.id);
    if (site || !body.next_cursor) return site;
    cursor = `&cursor=${body.next_cursor}`;
  }
}

export async function newToken(cookie, projectId, scope) {
  const res = await call('POST', `${API}/projects/${projectId}/tokens`, { cookie, body: { name: `test ${scope}`, scope } });
  if (res.status !== 200) throw new Error(`création de jeton refusée : ${res.status}`);
  return res.body;
}

/** Envoi public du traceur, comme le ferait un navigateur. */
export function track(key, events, { ua = BROWSER, distinct, extra = {} } = {}) {
  return fetch(`${BASE}/i`, {
    method: 'POST',
    headers: { 'content-type': 'text/plain;charset=UTF-8', 'user-agent': ua },
    body: JSON.stringify({ k: key, d: distinct, sw: 1440, l: 'fr-FR', e: events, ...extra }),
  });
}

/** Attend qu'une lecture satisfasse une condition : l'ingestion publique est asynchrone. */
export async function eventually(read, ok, { timeout = 4000 } = {}) {
  const end = Date.now() + timeout;
  let last;
  for (;;) {
    last = await read();
    if (ok(last) || Date.now() > end) return last;
    await new Promise((r) => setTimeout(r, 100));
  }
}

/** Jour (AAAA-MM-JJ) d'un instant dans un fuseau. */
export function dayIn(timezone, date = new Date()) {
  return new Intl.DateTimeFormat('en-CA', { timeZone: timezone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(date);
}
