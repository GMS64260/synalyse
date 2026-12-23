// Tuile d'un tableau de bord : une analyse et son résultat, un texte ou un lien. Elle reçoit de quoi calculer et lire
// les objectifs ; elle ne connaît ni l'écran qui la porte, ni la session.

import { briefText, chartOf, csvOf, drawnAs, emptiness, figures, notes, propertyName, sentence, summaryTable, viewOf } from './answer.js';
import { giveBack } from './chart.js';
import { citesGoal, composed, conditionText, lookOf } from './definition.js';
import { stepName } from './entonnoir.js';
import { richText, safeUrl } from './texte.js';
import { fr, h } from './ui.js';

export const WIDTHS = [[2, 'Un tiers'], [3, 'La moitié'], [4, 'Deux tiers'], [6, 'Toute la largeur']];
export const HEIGHTS = [['small', 'Basse'], ['medium', 'Moyenne'], ['large', 'Haute']];
const PLOT = { small: 120, medium: 200, large: 340 };
/** Essais d'une tuile quand le serveur n'a pas de place pour elle, avant de laisser la main. */
const PATIENCE = 8;

/** Fait passer au plus `size` calculs à la fois, dans l'ordre où ils sont demandés : le serveur n'en prend pas plus. */
export function lane(size) {
  const waiting = [];
  let busy = 0;
  const next = () => {
    if (busy >= size || !waiting.length) return;
    busy += 1;
    waiting.shift()().finally(() => { busy -= 1; next(); });
  };
  return (run) => new Promise((resolve, reject) => { waiting.push(() => run().then(resolve, reject)); next(); });
}

/** Pourquoi une analyse ne se montre pas. */
const CLOSED = {
  restricted: 'Elle lit des valeurs qui peuvent nommer quelqu’un. Votre accès ne permet pas de voir les personnes.',
  newer: 'Une version plus récente de Synalyse l’a enregistrée.',
  unshared: 'Ce lien ne la montre pas.',
};

/** Séries d'une analyse partagée qui ne comptent qu'une partie des visites : le lien le dit, sans dire laquelle. Sans
 *  ordre, les lignes d'un entonnoir comptent des étapes faites : l'étape se nomme elle-même. */
function partial(insight, view) {
  const some = (id) => insight.partial?.includes(id);
  const { series, order } = view.draft;
  if (view.form) return insight.partial?.length ? [`« ${view.form.name} »`] : [];
  if (view.paths) return (view.draft.funnel?.series ?? []).filter((one) => some(one.id)).map((one) => `« ${stepName(one, view.goals)} »`);
  if (view.retention) return ['le départ', 'le retour'].filter((_, i) => series[i] && some(series[i].id));
  const names = view.funnel ? series.map((one, i) => [one.id, order === 'any' ? stepName(one, view.goals) : view.funnel.names[i]]) : view.lines.map((line) => [line.id, line.name]);
  return [...new Set(names.filter(([id]) => some(id)).map(([, name]) => `« ${name} »`))];
}

/** Ce que des conditions laissent de côté, dit en une phrase ; vide sans condition. */
function scope({ query, filtered, ...insight }, filters, view) {
  const some = partial(insight, view).join(view.retention ? ' et ' : ', ');
  // Un cycle de vie n'a qu'une série, dont ses lignes ne portent pas le nom.
  if (view.lifecycle && insight.partial?.length) return 'Une partie des visites seulement.';
  if (filtered) return `Une partie des visites seulement${some ? `, et moins encore pour ${some}` : ''}.`;
  if (view.paths && some) return `Seulement ceux qui remplissent les conditions de ${some}.`;
  if (some) return view.form || (view.lines.length === 1 && !view.funnel && !view.retention) ? 'Une partie des visites seulement.' : `Une partie des visites seulement pour ${some}.`;
  const groups = query.where?.groups ?? [];
  const all = [...groups.flatMap((group) => group.filters), ...filters];
  if (!all.length) return '';
  // Au-delà de deux, ou quand l'une suffit, la phrase ne serait plus juste : les propriétés se nomment.
  const plain = all.length <= 2 && !groups.some((group) => group.match === 'any' && group.filters.length > 1) && query.where?.match !== 'any';
  return `Une partie des visites seulement (${plain ? all.map(conditionText).join(' ; ') : [...new Set(all.map(propertyName))].join(', ').toLowerCase()}).`;
}

const visible = new WeakMap();
const seen = new IntersectionObserver((entries) => {
  for (const { isIntersecting, target } of entries) if (isIntersecting) visible.get(target)?.();
}, { rootMargin: '400px' });

/**
 * Tuile. `ask(tuile, { refresh, signal })` : la réponse de l'API ; `queue` : la file des calculs ([`lane`]) ;
 * `goalsOf(analyse)` : les objectifs de son site ; `marksOf(analyse, réponse)` : ses notes, et `open(analyse, notes)` les ouvre ;
 * `href(analyse)` : son adresse, ou null ; `done(tuile)` : un calcul vient de finir ; `lost(erreur)` : la session est finie.
 */
export function tileCard({ ask, queue, goalsOf, marksOf, open, href, done, lost }) {
  const title = h('h3');
  const site = h('span', { class: 'tile-site' });
  const tools = h('div', { class: 'tile-tools' });
  const head = h('header', {}, h('div', { class: 'tile-title' }, title, site), tools);
  const body = h('div', { class: 'tile-body', tabindex: '-1' });
  const el = h('article', { class: 'tile slab' }, head, body);
  // `at` : instant du dernier essai ; `failed` : il a échoué, même si la réponse d'avant est encore là.
  const card = { el, tools, tile: null, insight: null, answer: null, view: null, failed: false, at: null };
  let common = {}; let wanted = null; let asked = null; let request = null;

  const message = (text, ...actions) => h('div', { class: 'empty' }, h('p', { text: fr(text) }), actions.length ? h('div', { class: 'row-actions' }, actions) : null);
  const say = (text, ...actions) => { body.classList.remove('pending'); body.replaceChildren(message(text, ...actions)); };
  const again = () => h('button', { class: 'btn quiet', type: 'button', text: 'Réessayer', onclick: () => { body.focus(); card.load(); } });

  /** Ce que la tuile montre, et la place qu'elle prend. `several` : ses voisines viennent d'autres sites. */
  card.set = (tile, insight, { several, common: shared }) => {
    const before = card.tile;
    [card.tile, card.insight, common] = [tile, insight, shared];
    el.dataset.tile = tile.id;
    el.className = `tile slab w${tile.width} ${tile.height}${tile.insight || tile.closed ? '' : ' plain'}`;
    if (tile.text !== undefined) {
      if (before?.text !== tile.text) body.replaceChildren(h('div', { class: 'rich' }, ...richText(tile.text)));
      title.textContent = '';
    } else if (tile.link) {
      const { label, url, quiet } = tile.link;
      const to = safeUrl(url);
      body.replaceChildren(to ? h('a', { class: quiet ? 'btn quiet' : 'btn', href: to, target: '_blank', rel: 'noopener noreferrer', text: label }) : h('p', { text: label }));
      title.textContent = '';
    } else {
      const to = insight ? href(insight) : null;
      const name = tile.closed ? 'Analyse d’un autre site' : insight?.name ?? 'Analyse supprimée';
      title.replaceChildren(to ? h('a', { href: to, text: name }) : name);
      site.textContent = several && insight ? insight.project : '';
      if (before?.height !== tile.height && card.view) draw();
    }
    title.hidden = !title.textContent;
    site.hidden = !site.textContent;
    const readable = insight?.state === 'open';
    if (tile.closed) say('Votre accès n’ouvre pas ce site.');
    else if (tile.insight && !insight) say('Cette analyse a été supprimée.');
    else if (insight?.state === 'waiting') say('Calcul…');
    else if (insight && !readable) say(CLOSED[insight.state]);
    // Ce qui change la réponse, et rien d'autre : déplacer une tuile ne refait pas son calcul.
    wanted = readable ? JSON.stringify([tile.insight, insight.query, composed(common, tile.own)]) : null;
    if (!wanted) { request?.abort(); request = null; asked = null; card.answer = card.view = null; }
  };

  /** Calcule si la question a changé, dès que la tuile approche de l'écran. */
  card.ask = () => {
    if (!wanted || wanted === asked) return;
    if (!card.view && !body.firstChild) say('Calcul…');
    body.classList.add('pending');
    // Observer à nouveau redonne aussitôt sa place, même si elle n'a pas bougé.
    seen.unobserve(el);
    visible.set(el, () => { if (wanted && wanted !== asked) card.load(); });
    seen.observe(el);
  };

  /** Calcule. `keep` : une panne laisse la réponse d'avant, pour un écran qui se tient à jour seul. */
  card.load = async (refresh = false, { keep = false } = {}) => {
    if (!wanted) return;
    seen.unobserve(el);
    request?.abort();
    const mine = new AbortController();
    request = mine;
    asked = wanted;
    card.failed = false;
    body.classList.add('pending');
    const { tile, insight } = card;
    const filters = composed(common, tile.own).filters;
    try {
      const [answer, goals] = await Promise.all([
        queue(() => patient(() => ask(tile, { refresh, signal: mine.signal }), mine.signal)),
        citesGoal(insight.query) ? goalsOf(insight) : [],
      ]);
      if (request !== mine) return;
      const marks = await marksOf(insight, answer);
      if (request !== mine) return;
      const shown = lookOf(insight.query);
      for (const one of shown.funnel?.series ?? shown.series) one.partial = insight.partial?.includes(one.id);
      shown.skips = Boolean(insight.skips);
      // Un lien tait les conditions, mais dit qu'il y en a.
      shown.narrowed = Boolean(insight.filtered) || filters.length > 0;
      Object.assign(card, { answer, goals, filters, marks, view: viewOf(answer, shown, goals) });
      draw();
    } catch (error) {
      if (request !== mine || error.name === 'AbortError') return;
      card.failed = true;
      if (keep && card.view && (!error.status || error.status >= 500)) return;
      card.answer = card.view = null;
      if (error.status === 401) return lost(error);
      say(error.status === 404 ? 'Cette analyse n’est plus disponible.' : error.message, ...(!error.status || error.status >= 500 ? [again()] : []));
    } finally {
      if (request === mine) { request = null; card.at = Date.now(); body.classList.remove('pending'); done(card); }
    }
  };

  /** Le serveur n'a pas de place : la tuile le dit, et redemande quand il le conseille. */
  async function patient(send, signal) {
    for (let tries = 1; ; tries += 1) {
      if (signal.aborted) throw new DOMException('', 'AbortError');
      try { return await send(); } catch (error) {
        if (error.status !== 503 || !error.retryAfter || tries === PATIENCE || signal.aborted) throw error;
        if (!card.view) body.replaceChildren(message('En attente : d’autres analyses se calculent.'));
        await new Promise((resolve) => { setTimeout(resolve, error.retryAfter * 1000); });
      }
    }
  }

  function draw() {
    const held = body.contains(document.activeElement) ? document.activeElement : null;
    paint();
    // Redessinée sous le clavier, la tuile lui rend sa note, ou son graphique.
    if (!giveBack(held, body)) tools.querySelector('summary')?.focus({ preventScroll: true });
  }

  function paint() {
    const { view, tile, insight, filters } = card;
    const empty = emptiness(view);
    const small = h('p', { class: 'tile-note', text: [briefText(view), scope(insight, filters, view)].filter(Boolean).map(fr).join(' ') });
    if (empty) return body.replaceChildren(message(empty.brief ?? empty.text), small);
    const { chart } = view.look;
    const table = chart === 'table' ? summaryTable(view) : null;
    const list = table || ['totals', 'steps', 'durations'].includes(drawnAs(view));
    const drawn = table ?? chartOf(view, insight.name, { height: PLOT[tile.height], named: 3, marks: card.marks, open: (notes) => open(insight, notes) });
    // Un chiffre seul, sous un titre qui dit la même chose : le lire deux fois n'apprend rien.
    if (view.lines.length === 1 && view.lines[0].name === insight.name) (chart === 'number' ? drawn : null)?.querySelector('dt').classList.add('sr-only');
    // Une longue liste défile dans la tuile : elle ne doit pas repousser les autres.
    body.replaceChildren(...[list || chart === 'number' ? null : figures(view), list ? h('div', { class: 'tile-scroll', tabindex: '0', role: 'group', 'aria-label': insight.name }, drawn) : drawn, small].filter(Boolean));
  }

  /** Ce qu'il faut savoir pour lire la tuile sans se tromper. */
  card.notes = () => (card.view && !emptiness(card.view) ? notes(card.view, false) : []);
  /** Relit ses notes, sans refaire son calcul. */
  card.mark = async () => {
    const { answer, insight } = card;
    if (!answer) return;
    const marks = await marksOf(insight, answer);
    if (card.answer === answer) { card.marks = marks; draw(); }
  };
  card.csv = () => csvOf(card.view);
  /** Vrai si elle montre un graphique, dont on peut faire une image. */
  card.drawn = () => Boolean(card.view) && !emptiness(card.view) && (card.view.look.chart !== 'table' || Boolean(card.view.retention));
  card.sentence = () => sentence(card.view);
  card.busy = () => Boolean(request);
  card.pending = () => Boolean(wanted && wanted !== asked);
  card.stop = () => { request?.abort(); request = null; seen.unobserve(el); };
  return card;
}
