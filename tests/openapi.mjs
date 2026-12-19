// Validation des réponses de l'API contre sa description OpenAPI (GET /api/v1/openapi.json).
//
// `call()` (helpers.mjs) passe chaque réponse JSON de l'API ici : l'opération doit être décrite,
// son statut aussi, et le corps doit suivre le schéma annoncé. Les objets décrits sont fermés :
// une propriété renvoyée sans être décrite fait échouer le test. C'est ce qui garde la description,
// écrite à côté du code, d'accord avec les réponses que construisent les gestionnaires.
//
// Un validateur réduit, écrit pour les schémas que produit utoipa (JSON Schema 2020-12) : $ref,
// type (simple ou liste), properties, required, additionalProperties, items, enum, oneOf, anyOf,
// allOf, minimum, formats de date et d'entier.

let documentPromise;

/** Description servie, lue une fois. */
export function description(base, prefix) {
  documentPromise ??= fetch(`${base}${prefix}/openapi.json`).then(async (res) => {
    if (res.status !== 200) throw new Error(`description OpenAPI illisible : ${res.status}`);
    return res.json();
  });
  return documentPromise;
}

function resolve(doc, schema) {
  let s = schema;
  for (let i = 0; s && s.$ref && i < 20; i++) {
    const name = s.$ref.replace('#/components/schemas/', '');
    s = doc.components?.schemas?.[name];
    if (!s) throw new Error(`schéma ${name} introuvable`);
  }
  return s;
}

/** Propriétés connues d'un schéma objet, allOf compris. */
function knownProperties(doc, schema, seen = new Set()) {
  const s = resolve(doc, schema);
  if (!s || seen.has(s)) return new Set();
  seen.add(s);
  const out = new Set(Object.keys(s.properties ?? {}));
  for (const part of s.allOf ?? []) for (const k of knownProperties(doc, part, seen)) out.add(k);
  return out;
}

function typeOf(value) {
  if (value === null) return 'null';
  if (Array.isArray(value)) return 'array';
  if (typeof value === 'number') return Number.isInteger(value) ? 'integer' : 'number';
  return typeof value;
}

const DATE_TIME = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/;
const DATE = /^\d{4}-\d{2}-\d{2}$/;

/** Écarts entre une valeur et un schéma : liste de messages (vide si la valeur convient). */
export function check(doc, schema, value, path = '$', closed = true) {
  const s = resolve(doc, schema);
  if (!s || Object.keys(s).length === 0) return [];
  const problems = [];
  const at = (msg) => problems.push(`${path} : ${msg}`);
  if (s.type !== undefined) {
    const types = Array.isArray(s.type) ? s.type : [s.type];
    const actual = typeOf(value);
    const ok = types.includes(actual) || (actual === 'integer' && types.includes('number'));
    if (!ok) return [`${path} : ${actual} au lieu de ${types.join(' | ')} (${JSON.stringify(value)?.slice(0, 80)})`];
  }
  if (s.enum && !s.enum.some((e) => e === value)) at(`valeur ${JSON.stringify(value)} hors de l'énumération ${JSON.stringify(s.enum)}`);
  if (s.const !== undefined && s.const !== value) at(`valeur ${JSON.stringify(value)} au lieu de ${JSON.stringify(s.const)}`);
  if (typeof value === 'number' && typeof s.minimum === 'number' && value < s.minimum) at(`${value} < ${s.minimum}`);
  if (typeof value === 'string' && s.format === 'date-time' && !DATE_TIME.test(value)) at(`instant attendu, reçu ${value}`);
  if (typeof value === 'string' && s.format === 'date' && !DATE.test(value)) at(`jour attendu, reçu ${value}`);
  if (s.oneOf || s.anyOf) {
    const options = s.oneOf ?? s.anyOf;
    const results = options.map((o) => check(doc, o, value, path, closed));
    const passing = results.filter((r) => r.length === 0).length;
    if (passing === 0) at(`aucune des formes permises ne convient (${results.map((r) => r[0]).join(' ; ')})`);
    else if (s.oneOf && passing > 1 && !options.some((o) => resolve(doc, o)?.type === 'null')) at('plusieurs formes conviennent (oneOf)');
  }
  if (s.allOf) {
    for (const part of s.allOf) problems.push(...check(doc, part, value, path, false));
  }
  if (value && typeof value === 'object' && !Array.isArray(value)) {
    for (const key of s.required ?? []) if (!(key in value)) at(`propriété ${key} manquante`);
    for (const [key, sub] of Object.entries(s.properties ?? {})) {
      if (key in value) problems.push(...check(doc, sub, value[key], `${path}.${key}`));
    }
    const extra = s.additionalProperties;
    if (extra && typeof extra === 'object') {
      for (const [key, v] of Object.entries(value)) {
        if (!(s.properties && key in s.properties)) problems.push(...check(doc, extra, v, `${path}.${key}`));
      }
    } else if (closed && extra !== true && (s.properties || s.allOf)) {
      const known = knownProperties(doc, s);
      for (const key of Object.keys(value)) if (!known.has(key)) at(`propriété ${key} non décrite`);
    }
  }
  if (Array.isArray(value) && s.items) {
    value.forEach((item, i) => problems.push(...check(doc, s.items, item, `${path}[${i}]`)));
  }
  return problems;
}

/** Opération décrite pour une méthode et une adresse (sans requête) ; les adresses sans paramètre d'abord. */
export function operation(doc, method, pathname) {
  const candidates = Object.entries(doc.paths)
    .map(([template, item]) => ({ template, item, params: (template.match(/\{/g) ?? []).length }))
    .sort((a, b) => a.params - b.params);
  for (const { template, item } of candidates) {
    const pattern = new RegExp(`^${template.replace(/[.*+?^$()|[\]\\]/g, '\\$&').replace(/\\?\{[^}]+\\?\}/g, '[^/]+')}$`);
    if (pattern.test(pathname) && item[method.toLowerCase()]) return { template, op: item[method.toLowerCase()] };
  }
  return null;
}

/** Vérifie une réponse de l'API ; lève une erreur qui dit l'écart. */
export function validate(doc, method, url, status, contentType, body) {
  const pathname = new URL(url, 'http://x').pathname;
  const found = operation(doc, method, pathname);
  const errorSchema = { $ref: '#/components/schemas/ErrorBody' };
  const where = `${method} ${pathname} → ${status}`;
  if (!found) {
    // Adresse ou méthode inconnue : seule une erreur normalisée est permise.
    if (status < 400) throw new Error(`${where} : opération réussie mais non décrite dans la description OpenAPI`);
    const problems = check(doc, errorSchema, body);
    if (problems.length) throw new Error(`${where} : erreur non normalisée — ${problems.slice(0, 5).join(' ; ')}`);
    return;
  }
  const response = found.op.responses[String(status)] ?? found.op.responses.default;
  if (!response) throw new Error(`${where} : statut non décrit pour ${found.template} (${Object.keys(found.op.responses).join(', ')})`);
  const content = response.content ?? {};
  const json = content['application/json'];
  if (!json) {
    if (Object.keys(content).length && !Object.keys(content).some((t) => contentType?.startsWith(t))) {
      throw new Error(`${where} : type ${contentType} au lieu de ${Object.keys(content).join(', ')}`);
    }
    return;
  }
  if (!contentType?.startsWith('application/json')) throw new Error(`${where} : JSON décrit, reçu ${contentType}`);
  const problems = check(doc, json.schema ?? {}, body);
  if (problems.length) throw new Error(`${where} : réponse non conforme à sa description — ${problems.slice(0, 8).join(' ; ')}`);
}
