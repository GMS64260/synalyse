// Outils de l'interface : éléments, nombres, dates, appels à l'API. Rien ici ne connaît un écran.
// Tout texte venu des données passe par textContent : jamais de HTML construit à la main.

export const nf = new Intl.NumberFormat('fr-FR');
export const pf = new Intl.NumberFormat('fr-FR', { style: 'percent', maximumFractionDigits: 1 });
const whole = new Intl.NumberFormat('fr-FR', { style: 'percent', maximumFractionDigits: 0 });
/** Une part. Calculée sur des nombres arrondis, elle n'a pas de décimale à montrer, sauf quand elle seule dit
 *  que ce n'est ni rien ni tout. */
export const share = (part, rounded) => (rounded && (part === 0 || part === 1 || (part >= 0.005 && part < 0.995)) ? whole : pf).format(part);

/** Crée un élément. `attrs` : attributs, `on*` pour les écouteurs, `text` pour le contenu texte. */
export function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === null || value === undefined || value === false) continue;
    if (key === 'text') el.textContent = value;
    else if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else el.setAttribute(key, value === true ? '' : value);
  }
  for (const child of children.flat()) if (child) el.append(child);
  return el;
}

export function svg(tag, attrs = {}, ...children) {
  const el = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [key, value] of Object.entries(attrs)) if (value !== null && value !== undefined) el.setAttribute(key, value);
  for (const child of children) el.append(child);
  return el;
}

export function duration(seconds) {
  const s = Math.round(seconds);
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m} min ${String(s % 60).padStart(2, '0')} s` : `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, '0')}`;
}

/** Ce qu'un graphique ne montre pas : « 3 autres sont dans le tableau », si ce tableau est sous les yeux. */
export const undrawn = (n, table) => (table ? `${count(n, 'autre est', 'autres sont')} dans le tableau` : `${count(n, 'autre n’y est', 'autres n’y sont')} pas`);

/** Phrase française composée ici : ses signes doubles et ses guillemets ne passent pas seuls à la ligne. */
export const fr = (text) => text.replace(/« /g, '«\u00a0').replace(/ (?=[»:;?!%])/g, '\u00a0');

export const count = (n, one, many) => `${nf.format(n)} ${Math.abs(n) >= 2 ? many : one}`;

export class ApiError extends Error {
  /** `code` : celui de docs/api.md ; `retryAfter` : secondes à attendre quand un nouvel essai peut aboutir. */
  constructor(status, message, code = null, retryAfter = 0) { super(message); Object.assign(this, { status, code, retryAfter }); }
}

/** Appel de l'API. `signal` abandonne la requête : le serveur arrête alors le calcul en cours. */
export async function api(path, { method = 'GET', body, signal, headers = {} } = {}) {
  const res = await fetch(path, {
    method,
    signal,
    headers: { ...headers, ...(body === undefined ? {} : { 'content-type': 'application/json' }) },
    body: body === undefined ? undefined : JSON.stringify(body),
    credentials: 'same-origin',
  }).catch((error) => {
    // Sans réponse du tout, le navigateur donne sa propre phrase, en anglais.
    throw error.name === 'AbortError' ? error : new ApiError(0, 'Le serveur est injoignable. Vérifiez votre connexion, puis réessayez.');
  });
  // Abandonnée pendant que sa réponse arrive, elle reste abandonnée : elle n'est pas vide.
  const data = await res.json().catch((error) => { if (error.name === 'AbortError') throw error; return null; });
  if (!res.ok) {
    throw new ApiError(res.status, data?.error?.message || 'Le serveur ne répond pas. Réessayez dans un instant.',
      data?.error?.code, Number(res.headers.get('retry-after')) || 0);
  }
  return data;
}

/** Refait un morceau de l'écran sans perdre la place du clavier : un champ se retrouve par son nom, curseur compris, un lien
 *  par son adresse. `focus` : le nom d'un autre champ, où aller ensuite. */
export function keepingPlace(root, draw, focus = null) {
  const before = document.activeElement;
  const mark = (el) => ['name', 'href'].filter((key) => el.getAttribute(key)).map((key) => `[${key}="${CSS.escape(el.getAttribute(key))}"]`)[0];
  const held = focus ? `[name="${CSS.escape(focus)}"]` : root.contains(before) ? mark(before) : null;
  const caret = !focus && ['text', 'search'].includes(before.type) ? [before.selectionStart, before.selectionEnd] : null;
  draw();
  const after = held ? root.querySelector(held) : null;
  if (!after || after === document.activeElement) return;
  after.focus();
  if (caret && after.type === before.type) after.setSelectionRange(...caret);
}

// ——— Écarts ———

/** Sous ce nombre, un pourcentage trompe : de 2 à 3 visites, « +50 % » ne dit rien. */
const FEW = 30;
/** Et sous celui-ci, quand les nombres sont à la dizaine. */
export const ROUNDED_FEW = 100;

/**
 * Écart entre deux valeurs, tel qu'il se lit : { text, tone }, ou null s'il n'y en a pas à dire.
 * weight : ce que comptent les deux périodes, quand la valeur est une moyenne ou un taux ; par défaut, elle-même.
 * rounded : valeurs à la dizaine, où une visite de plus peut en montrer dix.
 * points : la valeur est un pourcentage, dont l'écart se dit en points et non en pourcentage de pourcentage.
 * whole : les deux valeurs s'écrivent sans décimale, leur écart aussi.
 */
export function change(now, before, { format = nf.format, weight = [now, before], rounded = false, points = false, whole = false, lowerIsBetter = false } = {}) {
  if (now === null || before === null || now === undefined || before === undefined) return null;
  const small = Math.min(...weight) < (rounded ? ROUNDED_FEW : FEW);
  if (rounded && small) return { text: `contre ${format(before)}`, tone: '' };
  const gap = whole ? Math.round(now) - Math.round(before) : now - before;
  const sign = gap > 0 ? '+' : gap < 0 ? '−' : '';
  if (points && !small) {
    const size = Math.round(Math.abs(gap) * 10) / 10;
    return size ? { text: `${sign}${count(size, 'point', 'points')}`, tone: (gap < 0) === lowerIsBetter ? 'up' : 'down' } : { text: 'stable', tone: '' };
  }
  if (small || before === 0) {
    const own = weight[0] === now && weight[1] === before;
    return own ? { text: gap ? `${sign}${format(Math.abs(gap))}` : 'stable', tone: '' } : null;
  }
  const part = gap / Math.abs(before);
  if (Math.abs(part) < 0.001) return { text: 'stable', tone: '' };
  return { text: `${sign}${pf.format(Math.abs(part))}`, tone: (gap < 0) === lowerIsBetter ? 'up' : 'down' };
}

// ——— Fichiers et adresses ———

/** Texte d'un tableur : « ; » entre les colonnes, virgule décimale. Un nom vient du site, par une clé publique :
 *  une apostrophe empêche qu'il soit lu comme une formule, et des guillemets qu'un tableur réglé sur la virgule ou
 *  la tabulation le coupe en deux. */
export function csv(rows) {
  const cell = (value) => {
    if (value === null || value === undefined) return '';
    // Le reste d'un calcul binaire (0,1 + 0,2) ne s'écrit pas ; un entier sort tel quel.
    if (typeof value === 'number') return String(Number.isInteger(value) ? value : Number(value.toPrecision(15))).replace('.', ',');
    const text = /^[\s]*[=+\-@]/.test(value) ? `'${value}` : value;
    return /[;,\t"\r\n]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text;
  };
  return `\ufeff${rows.map((row) => row.map(cell).join(';')).join('\r\n')}\r\n`;
}

/** Texte d'un fichier. Un tableur de Windows n'écrit pas toujours en UTF-8 : ses accents se lisent quand même. */
export function decoded(bytes) {
  const [first, second] = new Uint8Array(bytes);
  if (first === 0xff && second === 0xfe) return new TextDecoder('utf-16le').decode(bytes);
  if (first === 0xfe && second === 0xff) return new TextDecoder('utf-16be').decode(bytes);
  try { return new TextDecoder('utf-8', { fatal: true }).decode(bytes); } catch { return new TextDecoder('windows-1252').decode(bytes); }
}

const once = (all) => [...new Set(all.map((one) => one.trim()).filter(Boolean))];
const linesOf = (text) => text.replace(/^\ufeff/, '').split(/\r\n|\r|\n/);

/** Noms écrits ou collés : un par ligne, tel quel. Collées d'un tableur, seule la première case de chaque ligne compte. */
export const typedNames = (text) => once(linesOf(text).map((line) => line.split('\t', 1)[0]));

/** Première colonne d'un fichier de tableur, sans doublon. Le séparateur se lit sur la première ligne écrite. */
export function firstColumn(text) {
  const lines = linesOf(text);
  const head = (lines.find((line) => line.trim()) ?? '').replace(/"(?:[^"]|"")*"/g, '');
  const mark = ['\t', ';', ','].find((one) => head.includes(one));
  return once(lines.map((line) => {
    const quoted = /^\s*"((?:[^"]|"")*)"/.exec(line);
    return quoted ? quoted[1].replaceAll('""', '"') : mark ? line.split(mark, 1)[0] : line;
  }));
}

/** Une longue liste de textes en autant d'envois qu'il faut : `most` textes et `bytes` octets de JSON au plus dans chacun. */
export function parcels(all, most, bytes) {
  const text = new TextEncoder();
  const out = [[]];
  let held = 0;
  for (const one of all) {
    const weight = text.encode(JSON.stringify(one)).length + 1;
    if (out.at(-1).length === most || (held && held + weight > bytes)) { out.push([]); held = 0; }
    out.at(-1).push(one);
    held += weight;
  }
  return out;
}

/** Le début d'un texte, sans jamais couper un emoji en deux : sa moitié seule fait échouer un envoi ou une image. */
export const cut = (text, most) => text.slice(0, most).replace(/[\uD800-\uDBFF]$/, '');

/** Nom de fichier tiré d'un nom libre : des lettres, des chiffres et des tirets. */
export const fileName = (text) => text.normalize('NFKD').replace(/\p{M}/gu, '').replace(/\W+/g, '-').replace(/^-+|-+$/g, '').toLowerCase();

export const download = (name, text, type = 'text/csv') => save(name, new Blob([text], { type: `${type};charset=utf-8` }));

export function save(name, blob) {
  const href = URL.createObjectURL(blob);
  h('a', { href, download: name }).click();
  setTimeout(() => URL.revokeObjectURL(href), 10_000);
}

/** Un objet dans une adresse, et retour ; null si le texte est coupé ou illisible. */
export const packed = (value) => btoa(String.fromCharCode(...new TextEncoder().encode(JSON.stringify(value))))
  .replaceAll('+', '-').replaceAll('/', '_').replace(/=+$/, '');
export function unpacked(text) {
  try {
    const bytes = Uint8Array.from(atob(text.replaceAll('-', '+').replaceAll('_', '/')), (c) => c.charCodeAt(0));
    return JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes));
  } catch { return null; }
}

// ——— Dates : toujours des chaînes AAAA-MM-JJ, dans le fuseau du projet ———

export const toDay = (date) => date.toISOString().slice(0, 10);
export const addDays = (day, n) => toDay(new Date(Date.parse(day + 'T00:00:00Z') + n * 86400000));
export const daysBetween = (from, to) => Math.round((Date.parse(to) - Date.parse(from)) / 86400000);
export const todayIn = (timezone) => new Intl.DateTimeFormat('en-CA', { timeZone: timezone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());
export const validDay = (value) => /^\d{4}-\d{2}-\d{2}$/.test(value || '') && !Number.isNaN(Date.parse(value));

/** Bouton de la souris, ou doigt, appuyé en ce moment. Suivi à partir du premier champ de date. */
let pressed = false;
let followed = false;
function followPointer() {
  if (followed) return;
  followed = true;
  for (const [type, now] of [['pointerdown', true], ['pointerup', false], ['pointercancel', false]]) document.addEventListener(type, () => { pressed = now; }, true);
}
/** Attend que le clavier soit posé ailleurs, et le clic en cours fini : redessiner entre les deux le ferait manquer. */
export function afterwards(run) {
  if (!pressed) { setTimeout(run); return; }
  const over = new AbortController();
  for (const type of ['pointerup', 'pointercancel']) document.addEventListener(type, () => { over.abort(); setTimeout(run); }, { capture: true, signal: over.signal });
}
/** Dates tapées, tant que le clavier reste dans des champs de date. */
const waiting = new Set();
const dates = new WeakSet();
/** Le champ où une date se tape, pas encore donnée. */
let typed = null;
/** Vrai si une date de `box` est en train d'être tapée : la redessiner la perdrait. */
export const typingIn = (box) => Boolean(typed) && box.contains(typed);
/** Donne tout de suite les dates tapées : à appeler avant d'enregistrer, car le clic arrive avant elles. */
export async function typedDates() {
  const all = [...waiting];
  waiting.clear();
  for (const give of all) await give();
}
/** Champ de date tapé, ou choisi à la souris ; `give()` lit sa valeur. */
function dateInput(attrs, give) {
  followPointer();
  const now = () => { typed = null; waiting.add(give); typedDates(); };
  const dated = (event) => dates.has(event.relatedTarget);
  const field = h('input', { class: 'field', type: 'date', ...attrs,
    // Ce qui attendait encore vient d'un écran qu'on a quitté.
    onfocus: (event) => { if (!dated(event)) waiting.clear(); },
    onkeydown: (event) => { if (event.key === 'Enter') { event.preventDefault(); now(); } else if (event.key !== 'Tab') typed = field; },
    onchange: () => { if (typed !== field) now(); },
    onblur: (event) => {
      if (typed === field) { typed = null; waiting.add(give); }
      if (!waiting.size || dated(event)) return;
      // Un clic qui mène ailleurs l'emporte : ces dates étaient celles de l'écran quitté.
      const { href } = location;
      afterwards(() => { if (location.href === href) typedDates(); else waiting.clear(); });
    } });
  dates.add(field);
  return field;
}
/**
 * Champ de date. Tapée au clavier, une date passe par d'autres avant d'être entière : elle n'est donnée à `done(jour)`
 * qu'avec Entrée, ou en quittant le champ ; choisie à la souris ou au doigt, tout de suite. '' : on l'a effacée. Une
 * date incomplète ou hors bornes ne l'est pas : le champ reprend la dernière, ou `wrong()` dit quoi faire. `done` rend
 * false, ou sa promesse, quand la date n'a pas été gardée.
 */
export function dateField(attrs, done, wrong = null) {
  let last = attrs.value ?? '';
  const field = dateInput(attrs, async () => {
    const { value } = field;
    if (!field.checkValidity()) { if (wrong) wrong(); else field.value = last; return; }
    if (value === last) return;
    const before = last;
    last = value;
    if (await done(value) === false) last = before;
  });
  return field;
}
/**
 * Les deux champs d'une période, { from, to }. Passer de l'un à l'autre ne quitte rien : leurs dates partent ensemble,
 * à `done({ from, to })`, sans quoi l'écran se redessinerait sous la seconde. Une date qui passe l'autre l'entraîne : la
 * période reste toujours lisible.
 */
export function dateRange(period, done, attrs = () => ({})) {
  let last = { from: period.from, to: period.to };
  let latest = 'from';
  const give = () => {
    const next = { ...last };
    for (const [key, field] of Object.entries(fields)) if (field.checkValidity()) next[key] = field.value;
    const changed = Object.keys(next).filter((key) => next[key] !== last[key]);
    if (next.from > next.to) {
      const kept = next[changed.length === 1 ? changed[0] : latest];
      next.from = next.to = kept;
    }
    last = next;
    for (const [key, field] of Object.entries(fields)) if (field.value !== next[key]) field.value = next[key];
    return changed.length ? done({ ...next }) : null;
  };
  const input = (key) => dateInput({ name: key, value: last[key], min: '2000-01-01', max: '2100-12-31', required: true, oninput: () => { latest = key; }, ...attrs(key) }, give);
  const fields = { from: input('from'), to: input('to') };
  return fields;
}

export const shortDay = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', timeZone: 'UTC' });
export const longDay = new Intl.DateTimeFormat('fr-FR', { weekday: 'long', day: 'numeric', month: 'long', timeZone: 'UTC' });
export const longYear = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' });
const shortMonth = new Intl.DateTimeFormat('fr-FR', { month: 'short', timeZone: 'UTC' });
const longMonth = new Intl.DateTimeFormat('fr-FR', { month: 'long', year: 'numeric', timeZone: 'UTC' });
/** Un jour, en toutes lettres : « 1er janvier », ce que le navigateur écrit « 1 janvier ». */
export const dayLabel = (day, format = shortDay) => format.format(new Date(day + 'T00:00:00Z')).replace(/(^|\s)1 (?=\p{L})/u, '$11er ');

/** Libellés d'un pas de l'axe, court et long, d'après son début tel que l'API le donne. */
export function stepLabel(start, interval) {
  const day = start.slice(0, 10);
  switch (interval) {
    case 'hour': {
      const hour = `${Number(start.slice(11, 13))} h`;
      return { short: hour === '0 h' ? dayLabel(day) : hour, long: `${dayLabel(day, longDay)}, ${hour}` };
    }
    case 'week': return { short: dayLabel(day), long: `semaine du ${dayLabel(day, longYear)}` };
    case 'month': return { short: day.slice(5, 7) === '01' ? day.slice(0, 4) : dayLabel(day, shortMonth), long: dayLabel(day, longMonth) };
    default: return { short: dayLabel(day), long: dayLabel(day, longDay) };
  }
}
