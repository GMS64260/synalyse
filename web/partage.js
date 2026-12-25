// Page d'un lien de partage : un tableau, ou une seule analyse, à lire sans compte. Elle n'écrit rien dans le
// navigateur, sauf le laissez-passer reçu contre un mot de passe : il évite de le retaper pendant une journée.

import { placed } from './answer.js';
import { placesFrom } from './carte.js';
import { nameCohorts } from './labels.js';
import { readNotes } from './notes.js';
import { lane, tileCard } from './tuile.js';
import { api, fr, h } from './ui.js';

const token = location.pathname.split('/').filter(Boolean)[1] ?? '';
const root = `/api/v1/shared/${encodeURIComponent(token)}`;
const page = document.getElementById('partage');
/** Calculs demandés à la fois. */
const AT_ONCE = 2;
/** Un écran laissé ouvert se tient à jour, au rythme où le serveur refait ses réponses. */
const AGAIN = 30 * 60 * 1000;
/** Et réessaie plus tôt après une panne. */
const SOON = 2 * 60 * 1000;
/** Une réponse plus vieille que cela n'a pas pu être refaite à temps. */
const LATE = 45 * 60 * 1000;

// ——— Laissez-passer ———

const PLACE = 'synalyse.partage';
/** Sans stockage, comme dans certains cadres, il ne vit que le temps de la page. */
let kept = {};
const now = () => Date.now();
function passes() {
  try { kept = JSON.parse(localStorage.getItem(PLACE)) ?? {}; } catch { /* il reste celui de la page */ }
  return kept;
}
const pass = () => { const one = passes()[token]; return one && one.until > now() ? one.pass : null; };
function keep(one) {
  const all = Object.fromEntries(Object.entries(passes()).filter(([key, { until }]) => key !== token && until > now()));
  if (one) all[token] = { pass: one.pass, until: Date.parse(one.expires_at) };
  kept = all;
  try {
    if (Object.keys(all).length) localStorage.setItem(PLACE, JSON.stringify(all)); else localStorage.removeItem(PLACE);
  } catch { /* le lien se rouvrira par son mot de passe */ }
}
const read = (path, options = {}) => api(`${root}${path}`, { ...options, headers: pass() ? { 'x-synalyse-pass': pass() } : {} });

// ——— Écrans ———

let cards = [];
/** Le tableau affiché, tel que le serveur l'a dit. */
let current = null;
/** Des chiffres restés d'avant : la page dit de quand ils datent, et redemande plus tôt. */
const late = (card) => Boolean(card.view) && (card.failed || now() - Date.parse(card.answer.computed_at) > LATE);
function show(...content) {
  for (const card of cards) card.stop();
  cards = [];
  current = null;
  page.replaceChildren(...content.filter(Boolean));
  page.setAttribute('aria-busy', 'false');
}
const instant = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'long', hour: '2-digit', minute: '2-digit' });
const plain = (title, ...content) => h('section', { class: 'slab shared-plain' }, h('h1', { text: title }), ...content);

function dead() {
  document.title = 'Lien fermé';
  show(plain('Ce lien ne s’ouvre pas', h('p', { text: fr('Il a pu être coupé, arriver à sa fin, ou être mal recopié. Demandez-en un nouveau à la personne qui vous l’a envoyé.') })));
}

function broken(error) {
  show(plain('Cette page ne s’affiche pas', h('p', { text: error.message }), h('button', { class: 'btn', type: 'button', text: 'Réessayer', onclick: enter })));
}

function locked(why = '') {
  document.title = 'Mot de passe demandé';
  const error = h('p', { class: 'error', role: 'alert', text: why });
  // En clair : vingt signes recopiés d'un message ne se relisent pas sous des points.
  const field = h('input', { class: 'field', name: 'mot-de-passe', type: 'text', autocomplete: 'off', autocapitalize: 'none', spellcheck: 'false', maxlength: 60, required: true });
  const go = h('button', { class: 'btn', type: 'submit', text: 'Ouvrir' });
  show(plain('Ce lien demande un mot de passe', h('form', { class: 'form', novalidate: true, onsubmit: async (event) => {
    event.preventDefault();
    if (go.disabled) return;
    if (!field.value.trim()) { error.textContent = 'Tapez le mot de passe.'; field.focus(); return; }
    go.disabled = true;
    error.textContent = '';
    try { keep(await api(`${root}/unlock`, { method: 'POST', body: { password: field.value } })); await enter(); page.focus(); } catch (problem) {
      if (problem.status === 404) dead(); else { error.textContent = problem.message; field.select(); }
    } finally { go.disabled = false; }
  } }, h('label', {}, 'Mot de passe', field), h('p', { class: 'hint', text: 'La personne qui vous a envoyé ce lien vous l’a donné.' }), error, h('div', { class: 'row-actions' }, go))));
  if (window === window.parent) field.focus();
}

/** Le tableau. Ses groupes en onglets se suivent par l'adresse : le bouton Retour y revient. */
function board(content) {
  const { name, tabs, groups } = content;
  document.title = name;
  const tiles = groups.flatMap((group) => group.tiles);
  const several = tiles.some((tile) => tile.insight?.site);
  const alone = tiles.length === 1 && tiles[0].insight?.name === name;
  const queue = lane(AT_ONCE);
  const foot = h('div', { class: 'board-foot' });
  const drawFoot = () => {
    const all = [...new Set(cards.flatMap((card) => card.notes()))];
    const oldest = cards.filter(late).map((card) => card.answer.computed_at).toSorted()[0];
    foot.replaceChildren(...[
      all.length ? h('ul', { class: 'notes' }, all.map((text) => h('li', { text }))) : null,
      placesFrom(content.geoip),
      oldest ? h('p', { class: 'hint', role: 'status', text: fr(`La mise à jour n’a pas abouti : des chiffres datent du ${instant.format(new Date(oldest))}. Elle se refera seule.`) }) : null,
    ].filter(Boolean));
  };
  const made = new Map(tiles.map((tile) => {
    const card = tileCard({
      ask: async (one, { signal }) => {
        const { answer, notes } = await read(`/tiles/${encodeURIComponent(one.id)}/report`, { signal });
        return { ...answer, unread: [], notes };
      },
      queue, done: drawFoot,
      lost: () => { keep(null); locked('Le mot de passe est à redonner.'); },
      goalsOf: (insight) => insight.goals,
      marksOf: (insight, answer) => placed(answer, answer.notes),
      open: (insight, notes) => readNotes({ canWrite: false }, notes, { done: () => {} }),
      href: () => null,
    });
    const { insight } = tile;
    if (insight) nameCohorts(insight.cohorts);
    const shown = tile.closed ? { name: 'Analyse non partagée', state: 'unshared' } : insight ? { ...insight, project: insight.site, state: 'open' } : null;
    card.set({ id: tile.id, width: tile.width, height: tile.height, own: {}, ...(shown ? { insight: tile.id } : {}), ...(tile.text !== null ? { text: tile.text } : {}), ...(tile.link ? { link: tile.link } : {}) }, shown, { several, common: {} });
    return [tile.id, card];
  }));
  const stage = h('div', { class: 'board' });
  const grid = (group) => h('div', { class: 'tiles' }, group.tiles.map((tile) => made.get(tile.id).el), group.tiles.length ? null : h('p', { class: 'empty', text: 'Aucune tuile dans ce groupe.' }));
  const nameOf = (group) => group.name || 'Général';
  const named = groups.length > 1 || Boolean(groups[0]?.name);
  const draw = () => {
    if (tabs && groups.length > 1) {
      const open = groups.find((group) => `#${group.id}` === location.hash) ?? groups[0];
      const held = document.activeElement?.getAttribute('name');
      stage.replaceChildren(h('nav', { class: 'tabs board-tabs', 'aria-label': 'Groupes' }, groups.map((group) => h('a', { href: `#${group.id}`, name: group.id, 'aria-current': group === open ? 'page' : null, text: nameOf(group) }))), grid(open));
      if (held) stage.querySelector(`[name="${CSS.escape(held)}"]`)?.focus();
    } else stage.replaceChildren(...groups.map((group) => (named ? h('details', { class: 'tile-group', open: true }, h('summary', {}, h('h2', { text: nameOf(group) })), grid(group)) : grid(group))));
    for (const card of cards) if (card.el.isConnected) card.ask();
  };
  show(h('h1', { class: alone ? 'sr-only' : 'insight-name', text: name }), tiles.length ? stage : h('p', { class: 'empty', text: 'Ce tableau est vide.' }), foot, h('p', { class: 'shared-by', text: 'Mesuré avec Synalyse' }));
  cards = [...made.values()];
  current = JSON.stringify(content);
  window.onhashchange = draw;
  draw();
}

function shut(had) {
  keep(null);
  locked(had ? 'Le mot de passe est à redonner.' : '');
}
async function enter() {
  const had = pass();
  try {
    const { locked: closed, board: content } = await read('');
    if (closed) shut(had); else board(content);
  } catch (error) { if (error.status === 404) dead(); else broken(error); }
}

/** Refait ce qui a vieilli. Le tableau d'abord : une analyse modifiée depuis se lirait sous son ancien nom. */
async function follow() {
  const due = () => cards.filter((card) => card.at && card.el.isConnected && !card.busy() && now() - card.at >= (late(card) || card.failed ? SOON : AGAIN));
  if (document.visibilityState !== 'visible' || !due().length) return;
  const before = current;
  try {
    const { locked: closed, board: content } = await read('');
    if (current !== before) return;
    if (closed) return shut(true);
    if (JSON.stringify(content) !== before) return board(content);
  } catch (error) { if (error.status === 404) return dead(); }
  // Injoignable : les tuiles le diront, en gardant leurs chiffres.
  for (const card of due()) card.load(false, { keep: true });
}
setInterval(follow, 60 * 1000);

// Dans une page d'un autre site, le cadre peut prendre la hauteur de son contenu : il suffit d'écouter ce message.
if (window !== window.parent) {
  document.body.classList.add('framed');
  new ResizeObserver(() => window.parent.postMessage({ type: 'synalyse:height', height: document.documentElement.offsetHeight }, '*')).observe(document.documentElement);
}

enter();
