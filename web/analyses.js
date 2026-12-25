// Analyses : la liste, les modèles et l'éditeur (docs/analyses.md). L'éditeur tient sa définition en mémoire et ne
// redessine que ce qui change ; l'adresse le suit, donc se partage et répond au bouton Retour.

import {
  PER_STEP, STEP_NAMES, SUMS, addsUp, chartOf, csvOf, detailTable, drawnAs, emptiness, figures, legendText, notes, sentence, seriesName, smooths, summaryTable, viewOf, weekly,
} from './answer.js';
import { placesFrom } from './carte.js';
import { giveBack } from './chart.js';
import { addToBoard } from './ajout.js';
import { nextText, stepName } from './entonnoir.js';
import { FORMS, formPoint, formed, rangeName, spreads } from './formes.js';
import { contrastDialog } from './contraste.js';
import { ANY_ORDER, BINS, COUNTED, KIND_NAMES, bareFunnel, binnable, blankStage, fewestSteps, mappable, showsPlaces, stageQuery, LETTERS, NUMBERS, attributionOf, blankCondition, blankSeries, blankStep, canonical, draftOf, marksOf, onProperty, proposed, queryOf, titleOf, usualWindow, wavers } from './definition.js';
import { entry, menu } from './dialogue.js';
import { SESSION_KEYS, catalogue, conditionFields, formFields, nameCited, suggestions, targetFields as targets } from './fields.js';
import { saveImage } from './image.js';
import { FILTER_NAMES, INTERVALS, PERIODS, groupTypeName } from './labels.js';
import { shareDialog } from './liens.js';
import { savedList, signature } from './liste.js';
import { funnelsFor, pathsFor, retentionsFor } from './modeles.js';
import { noteBook, noteLinks, readNotes } from './notes.js';
import { nodeDialog, nodePoint, pathsPoint, stepOf, wayTo } from './parcours.js';
import { peopleDialog } from './personnes.js';
import { USUAL_STEPS, retentionPoint, returns } from './retention.js';
import { api, count, cut, dateRange, daysBetween, download, fileName, fr, h, keepingPlace, nf, packed, todayIn, typedDates, unpacked } from './ui.js';

const KINDS = [['trends', 'Tendances : un chiffre qui évolue'], ['stickiness', 'Assiduité : combien de fois chacun est venu'], ['lifecycle', 'Cycle de vie : qui arrive, qui part'], ['funnel', 'Entonnoir : où l’on s’arrête en chemin'], ['retention', 'Rétention : qui revient après une première fois'], ['paths', 'Parcours : par où l’on passe']];
const TARGETS = [['site', 'Tout le site'], ['page', 'Une page'], ['event', 'Un événement'], ['goal', 'Un objectif']];
const COUNTS = [['sessions', 'Visites'], ['visitors', 'Visiteurs'], ['total', 'Nombre de fois']];
/** Ce que compte chaque nombre d'une étendue ou d'une répartition. */
const SPREAD_COUNTS = [['sessions', 'Nombre de fois par visite'], ['per_visitor', 'Nombre de fois par personne reconnue'], ['avg', 'Valeurs d’une propriété']];
const PEOPLE_COUNTS = [['per_visitor', 'Moyenne par visiteur'], ['first_ever', 'Personnes, la toute première fois'], ['active_7d', 'Utilisateurs actifs sur 7 jours'], ['active_30d', 'Utilisateurs actifs sur 30 jours']];
const COMPARES = [['', 'Rien'], ['previous', 'La période d’avant'], ['year', 'Un an plus tôt']];
const CHARTS = [['line', 'Courbe'], ['bars', 'Barres'], ['number', 'Chiffre'], ['totals', 'Classement'], ['slope', 'Pente, du début à la fin'], ['map', 'Carte du monde'], ['table', 'Tableau']];
const FUNNEL_CHARTS = [['steps', 'Étapes'], ['line', 'Évolution du taux'], ['durations', 'Durées'], ['number', 'Chiffre'], ['table', 'Tableau']];
const RETENTION_CHARTS = [['table', 'Cohortes'], ['line', 'Courbe'], ['number', 'Chiffre']];
const PATHS_CHARTS = [['flow', 'Diagramme'], ['table', 'Tableau']];
const THROUGH = [['pages', 'Les pages vues'], ['events', 'Les événements'], ['all', 'Les pages et les événements']];
const STAGES = [['page', 'Une page'], ['event', 'Un événement']];
/** Ce que l'on suit autour d'une étape d'entonnoir. */
const SIDES = [['before', 'Ce qui mène à cette étape'], ['between', 'De l’étape d’avant à celle-ci'], ['after', 'Ce qui la suit'], ['stopped', 'Ce que font ceux qui s’arrêtent là']];
const STARTS = [['first_in_period', 'La première fois de la période'], ['first_ever', 'La toute première fois'], ['recurring', 'Chaque fois']];
const ACROSS_CHOICES = [['visit', 'Une même visite'], ['visitor', 'Une personne reconnue']];
/** Un type de groupe dans un choix qui offre aussi autre chose. */
const GROUPED = 'groupe:';
const ORDERS = [['loose', 'Dans l’ordre'], ['strict', 'À la suite, sans rien entre deux'], ['any', 'Dans n’importe quel ordre']];
const WINDOW_UNITS = [['minute', 'minutes'], ['hour', 'heures'], ['day', 'jours']];
const LIMITS = { steps: 12, anyOrder: ANY_ORDER, exclude: 5, series: 10, formulas: 5, conditions: 30, criteria: 3, values: 20, targets: 5, rules: 20 };
/** Pays qu'une carte demande : autant que le serveur en rend. */
const MAPPED = 50;
const GUIDE = 'https://github.com/GMS64260/synalyse/blob/main/docs/sans-bandeau.md';
/** Jours d'une période, au plus (src/analysis/period.rs : trois ans). */
const LONGEST = 1096;
/** Au-delà, une messagerie peut couper l'adresse. */
const LONG_LINK = 2000;

/** Ce que dit l'écran, selon qu'il montre toutes les analyses ou un seul type. */
const WORDS = {
  all: { one: 'Analyse', the: 'l’analyse', e: 'e', fresh: 'Nouvelle analyse', every: 'Toutes les analyses', saved: 'Analyses enregistrées', none: 'Aucune analyse enregistrée. Partez d’un modèle, ou créez la vôtre.', lost: ['Analyse introuvable', 'Elle a été supprimée, ou vous n’y avez pas accès.'] },
  funnel: { one: 'Entonnoir', the: 'l’entonnoir', e: '', fresh: 'Nouvel entonnoir', every: 'Tous les entonnoirs', saved: 'Entonnoirs enregistrés', none: 'Aucun entonnoir enregistré. Un entonnoir suit une suite d’étapes, par exemple accueil, fiche produit, commande, et compte ceux qui franchissent chacune.', lost: ['Entonnoir introuvable', 'Il a été supprimé, ou vous n’y avez pas accès.'] },
  paths: { one: 'Parcours', the: 'le parcours', e: '', fresh: 'Nouveau parcours', every: 'Tous les parcours', saved: 'Parcours enregistrés', none: 'Aucun parcours enregistré. Un parcours montre les pages que l’on voit l’une après l’autre, depuis l’arrivée, après une page ou avant une autre.', lost: ['Parcours introuvable', 'Il a été supprimé, ou vous n’y avez pas accès.'] },
  retention: { one: 'Rétention', the: 'la rétention', e: 'e', fresh: 'Nouvelle rétention', every: 'Toutes les rétentions', saved: 'Rétentions enregistrées', none: 'Aucune rétention enregistrée. Une rétention suit ceux qui viennent une première fois, et compte ceux qui reviennent la semaine suivante, puis celle d’après.', lost: ['Rétention introuvable', 'Elle a été supprimée, ou vous n’y avez pas accès.'] },
};

/** Point de départ : les visites de tout le site, ou l'accueil et une étape à choisir. Les filtres posés sur un autre
 *  écran suivent, en conditions visibles. */
function starter({ params, project }, kind) {
  const filters = project.exempt_mode ? [] : Object.keys(FILTER_NAMES).filter((key) => params.has(key))
    .map((key) => ({ ...(key === 'page' ? { on: 'page', key: 'path' } : { on: 'session', key }), op: params.get(key) ? 'is' : 'not_set', ...(params.get(key) ? { values: [params.get(key)] } : {}) }));
  const where = filters.length ? { where: { groups: [{ filters }] } } : {};
  if (kind === 'funnel') return { kind, series: [{ id: 'A', page: '/' }, { id: 'B', page: '' }], period: '30d', ...where };
  if (kind === 'paths') return { kind, period: '30d', ...where };
  if (kind === 'retention') return { kind, series: [{ id: 'A' }], start: 'first_ever', interval: 'week', period: '90d', ...where };
  return { kind: 'trends', series: [{ id: 'A', math: 'sessions' }], period: '90d', interval: 'week', compare: 'previous', ...where };
}

/** Un parcours gardé d'avant que les parcours soient des analyses : son adresse disait la page de départ, le nombre d'étapes
 *  et la période. */
function oldPath(ctx) {
  const { params } = ctx;
  const [start, depth, period, from, to] = ['start', 'depth', 'period', 'from', 'to'].map((key) => params.get(key));
  const dated = period === 'custom' ? (from && to ? { from, to } : null) : PERIODS.some(([key]) => key === period) ? period : null;
  return packed({ ...starter(ctx, 'paths'), ...(start ? { start: { page: start } } : {}), depth: Math.min(8, Math.max(2, Number(depth) || 4)), ...(dated ? { period: dated } : {}) });
}

/** Adresse de l'évolution d'un objectif, mois par mois. */
export const goalAnalysis = (goal) => packed({ kind: 'trends', series: [{ id: 'A', goal: goal.id, math: 'sessions' }], period: '12m', interval: 'month', look: { chart: 'bars' } });

// ——— Écran ———

/** `ctx` : le cadre de app.js ; `access` : ce que l'appelant peut enregistrer, et où (tableaux.js) ; `kind` : le seul
 *  type que montre l'écran, s'il en a un. */
export async function renderAnalyses(ctx, access, kind = null) {
  const { canWrite } = access;
  const { params, root, project } = ctx;
  const body = h('div', {}, h('p', { class: 'empty', role: 'status', text: 'Chargement…' }));
  ctx.show(body);
  // Une adresse gardée d'avant que les entonnoirs soient des analyses.
  if (params.has('funnel')) return location.replace(ctx.href({ id: params.get('funnel'), funnel: null, edit: null }));
  if (kind === 'paths' && ['start', 'depth'].some((key) => params.has(key))) return location.replace(ctx.href({ def: oldPath(ctx), start: null, depth: null }));
  const words = WORDS[kind ?? 'all'];
  // On y vient en choisissant un autre site dans la liste : la section reste dans l'adresse.
  if (kind === 'retention' && project.exempt_mode) {
    return body.replaceChildren(h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: 'Pas de rétention sur ce site' }),
      h('p', { text: 'Il est mesuré sans bandeau de consentement : personne n’y est suivi d’une visite à l’autre.' }),
      h('div', { class: 'row-actions' }, h('a', { class: 'btn quiet', href: GUIDE, target: '_blank', rel: 'noreferrer', text: 'Ce que ferme la mesure sans bandeau' }))));
  }
  const id = params.get('id');
  const def = params.get('def');
  try {
    const goals = (await api(`${root}/goals`)).goals;
    if (ctx.stale()) return;
    if (!id && !def) return await listScreen(ctx, body, goals, kind);
    const saved = id ? await api(`${root}/insights/${encodeURIComponent(id)}`) : null;
    if (ctx.stale()) return;
    if (saved?.restricted) {
      return body.replaceChildren(blank(ctx, kind, saved.name, 'Cette analyse lit des valeurs qui peuvent nommer quelqu’un. Votre accès ne permet pas de voir les personnes.'));
    }
    let draft;
    try { draft = draftOf(def ? unpacked(def) : saved.query); } catch { draft = null; }
    if (draft) draft = setAside(draft);
    if (!draft || !KIND_NAMES[draft.kind] || (draft.kind !== 'paths' && !draft.series.length)) return body.replaceChildren(blank(ctx, kind, 'Ce lien est incomplet', 'Une partie de l’adresse manque. Demandez-la de nouveau, ou recommencez ici.'));
    await nameCited(root, draft);
    if (ctx.stale()) return;
    editor(ctx, body, { draft, saved, goals, access, exempt: project.exempt_mode, words, only: kind });
  } catch (error) {
    if (ctx.stale()) return;
    if (error.status === 404) return body.replaceChildren(blank(ctx, kind, ...words.lost));
    ctx.fail(body)(error);
  }
}

/** Le brouillon tel qu'il était à cette étape de l'historique, avec ce que son affichage met de côté et que l'adresse ne dit
 *  pas : le bouton Retour et un rechargement le retrouvent. Une adresse qui dit autre chose a raison. */
function setAside(draft) {
  try {
    const whole = { ...draft, ...history.state?.draft };
    return canonical(queryOf(whole).query) === canonical(queryOf(draft).query) ? whole : draft;
  } catch { return draft; }
}

const blank = (ctx, kind, title, text) => h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: title }), h('p', { text }),
  h('div', { class: 'row-actions' }, h('a', { class: 'btn', href: ctx.href({ id: null, def: packed(starter(ctx, kind)) }), text: WORDS[kind ?? 'all'].fresh }),
    h('a', { class: 'btn quiet', href: ctx.href({ id: null, def: null }), text: WORDS[kind ?? 'all'].every })));

async function listScreen(ctx, body, goals, kind) {
  const { root, project } = ctx;
  const words = WORDS[kind ?? 'all'];
  const link = (query) => ctx.href({ id: null, def: packed(query) });
  const models = h('ul', { class: 'models' });
  const offered = h('h2', { class: 'part-title', hidden: true, text: 'Partir d’un modèle' });
  const list = savedList(ctx, {
    url: `${root}/insights${kind ? `?kind=${kind}` : ''}`, key: 'insights', name: words.saved, search: 'Chercher par nom',
    row: (one) => [h('strong', {}, h('a', { href: ctx.href({ id: one.id, def: null }), text: one.name })), kind ? null : h('span', { class: 'fig', text: KIND_NAMES[one.kind] ?? one.kind }), ...signature(one, `Modifié${words.e}`)],
    none: words.none, missing: (text) => `Aucun nom ne contient « ${text} ».`,
  });
  body.replaceChildren(
    h('div', { class: 'toolbar' }, h('a', { class: 'btn', href: link(starter(ctx, kind)), text: words.fresh }), list.finder),
    ...list.el,
    offered, models);
  await list.load();

  const add = (choices) => {
    models.append(...choices.filter(Boolean).map(([title, why, query]) => h('li', {}, h('a', { href: link(query), text: fr(title) }), h('span', { text: fr(why) }))));
    offered.hidden = !models.firstChild;
  };
  const one = (series, more_ = {}) => ({ kind: 'trends', series: [{ id: 'A', ...series }], ...more_ });
  const known = catalogue(ctx);
  const follow = async () => {
    const [pages, events] = await Promise.all([known.pages(), known.events()]);
    if (!ctx.stale()) add(funnelsFor({ pages, events, goals, exempt: project.exempt_mode }));
  };
  const nothing = () => { if (!ctx.stale() && offered.hidden) models.replaceWith(h('p', { class: 'hint', text: 'Des modèles se proposeront ici quand le site aura envoyé quelques pages.' })); };
  if (kind === 'funnel') {
    await follow();
    nothing();
    return;
  }
  if (kind === 'paths') {
    const [pages, events] = await Promise.all([known.pages(), known.events()]);
    if (!ctx.stale()) add(pathsFor({ pages, events, goals, exempt: project.exempt_mode }));
    nothing();
    return;
  }
  if (kind === 'retention') {
    const events = await known.events();
    if (!ctx.stale()) add(retentionsFor({ events, goals }));
    nothing();
    return;
  }
  const monthly = { period: '12m', interval: 'month' };
  const bars = { look: { chart: 'bars' } };
  add([
    ['Visites, mois par mois', 'La fréquentation sur un an.', one({ math: 'sessions' }, { ...monthly, ...bars })],
    ['Ce mois-ci et le mois d’avant', 'Les visites jour après jour, comparées aux mêmes jours.', one({ math: 'sessions' }, { period: 'month', interval: 'day', compare: 'previous' })],
    goals.length ? ['Vos objectifs, mois par mois', 'Les visites qui atteignent chacun d’eux.', { kind: 'trends', series: goals.slice(0, 5).map((goal, i) => ({ id: LETTERS[i], goal: goal.id, math: 'sessions' })), ...monthly }] : null,
    project.exempt_mode || !goals.length ? null : ['Taux de conversion', `La part des visites qui atteignent « ${goals[0].name} ».`, { kind: 'trends', series: [{ id: 'A', goal: goals[0].id, math: 'sessions' }, { id: 'B', math: 'sessions' }],
      formulas: [{ id: 'F1', expr: 'A/B*100', label: cut(`Taux de « ${goals[0].name} »`, 100) }], ...monthly, look: { format: 'percent' } }],
    ...(project.exempt_mode ? [] : [
      ['D’où viennent les visites', 'Par canal, semaine après semaine.', one({ math: 'sessions' }, { period: '90d', interval: 'week', breakdown: { by: [{ on: 'session', key: 'channel' }], limit: 6 }, look: { chart: 'stacked' } })],
      ['Quand vient-on ?', 'Les visites à chaque heure de la semaine.', one({ math: 'sessions' }, { shape: 'hours', period: '90d' })],
      ['Combien de pages voit-on par visite', 'Une seule, quelques-unes, ou beaucoup.', one({ events: ['$pageview'], math: 'sessions' }, { shape: 'histogram', period: '90d' })],
      ['Ordinateur ou mobile', 'La part de chaque appareil.', one({ math: 'sessions' }, { period: '90d', breakdown: { by: [{ on: 'session', key: 'device' }], limit: 4 }, look: { chart: 'shares' } })],
      ['Les campagnes, de la plus à la moins suivie', 'Les visites de chaque campagne.', one({ math: 'sessions' }, { period: '90d', breakdown: { by: [{ on: 'session', key: 'utm_campaign' }], limit: 10 }, look: { chart: 'totals' } })],
    ]),
  ]);
  // Ces modèles-là ne se montrent que si le site a de quoi y répondre.
  const page = (await known.pages()).find((path) => path !== '/');
  if (!ctx.stale() && page) add([['Une page, mois par mois', `Les visites sur ${page}, à changer d’un clic.`, one({ page, math: 'sessions' }, { ...monthly, ...bars })]]);
  await follow();
  if (project.exempt_mode) return;
  const amount = (await known.properties('event')).find((property) => property.numeric);
  if (!ctx.stale() && amount) {
    const property = { on: 'event', key: amount.key };
    add([[`Somme de « ${amount.key} », mois par mois`, 'Le total de cette propriété de vos événements.', one({ math: 'sum', property }, { ...monthly, ...bars })],
      [`Combien vaut « ${amount.key} »`, 'Les petites valeurs, les grandes, et les plus courantes.', one({ math: 'avg', property }, { shape: 'histogram', period: '90d' })]]);
  }
  const people = await api(`${root}/visitors?limit=1`).then((list) => list.total, () => 0);
  if (!ctx.stale() && people) {
    add([
      ['Utilisateurs actifs', 'Ceux qui sont venus dans les 7 et les 30 derniers jours.', { kind: 'trends', series: [{ id: 'A', math: 'active_7d' }, { id: 'B', math: 'active_30d' }], period: '90d', interval: 'day' }],
      ['Nouveaux et fidèles', 'Qui arrive, qui reste, qui revient et qui part, chaque semaine.', { kind: 'lifecycle', series: [{}], period: '90d', interval: 'week' }],
      ['Combien de semaines chacun revient', 'L’assiduité des utilisateurs reconnus.', { kind: 'stickiness', series: [{ id: 'A' }], period: '90d', interval: 'week', look: { chart: 'bars' } }],
    ]);
  }
}

// ——— Éditeur ———

/** Quand l'éditeur en remplace un autre : `focus`, le champ où remettre le clavier ; `after`, ce qui vient de réussir
 *  et les réglages qui étaient ouverts. */
function editor(ctx, body, { draft, saved, goals, access, exempt, words, only = null, focus = null, after = {} }) {
  const { root } = ctx;
  const { canWrite } = access;
  // Un accès du support sans les personnes ne les voit nulle part ; la mesure sans bandeau n'en suit aucune.
  const seesPeople = !exempt && (!ctx.project.support || ctx.project.support.personal_data);
  const known = catalogue(ctx);
  let reference = saved ? canonical(saved.query) : null;
  let name = saved?.name ?? '';
  let told = after.told ?? ''; // ce qui vient de réussir, jusqu'au prochain changement
  let said = told; // la même chose, à dire avec le premier résultat
  let open = after.open ?? !saved; // les réglages, dépliés pour une analyse neuve
  // La dernière réponse, et la définition qui l'a demandée : les réglages ont pu changer depuis.
  let answer = null; let source = null; let asked = null; let shownLook = null;
  const book = noteBook({ root, canWrite });
  let marks = []; let lastRead = null; // ses notes, et la dernière date lue sur le graphique
  let request = null; let running = null; let timer = null; let lastField = null;
  // Une lettre retirée ne sert plus à une autre série de cette analyse : un calcul changerait de sens sans le dire.
  let letter = Math.max(-1, ...draft.series.map((one) => LETTERS.indexOf(one.id)));

  const heading = h('div', { class: 'insight-head' });
  const controls = h('div', { class: 'insight-controls' });
  const outcome = h('div', { class: 'outcome', tabindex: '-1' });
  const todo = h('p', { class: 'todo', role: 'status' });
  const live = h('p', { class: 'sr-only', role: 'status' });
  const slow = h('p', { class: 'slow', hidden: true });
  const settings = h('section', { class: 'slab insight-settings', id: 'reglages', 'aria-label': 'Réglages de l’analyse' });
  const lists = h('div', { hidden: true });
  const suggest = suggestions(lists);
  const properties = { event: [], person: [] };
  let types = []; // types de groupes du site
  const form = formFields(touched);
  const { pick, type, amount, act, remove, several } = form;
  const { property, condition } = conditionFields(form, { known, suggest, properties });
  const grid = h('div', { class: 'insight-grid' }, h('section', { class: 'slab insight-result', 'aria-label': 'Résultat' }, controls, todo, slow, outcome), settings);
  body.replaceChildren(h('a', { class: 'back', href: ctx.href({ id: null, def: null }), text: words.every }), heading, live, grid, lists);

  // ——— Changements : la définition, l'adresse, puis ce qui se voit ———

  const state = () => queryOf(draft);
  const dirty = (query) => !saved || JSON.stringify(query) !== reference || name.trim() !== saved.name;

  /** Après un changement. `field` : le champ touché ; `typed` : il se tape encore ; `shape` : les réglages changent de forme.
   *  Un champ changé plusieurs fois de suite ne laisse qu'une étape au bouton Retour ; un geste (`gesture`), une chaque fois. */
  function touched(field, { typed = false, shape = false, focus = null, gesture = false } = {}) {
    const { query, missing } = state();
    told = '';
    if (query) {
      const changed = !saved || JSON.stringify(query) !== reference;
      const href = ctx.href({ id: saved?.id ?? null, def: changed ? packed(query) : null });
      // Un champ qui n'a encore rien changé n'a pas d'étape à lui : il ne remplacerait que celle d'avant.
      if (href !== location.hash) { history[field === lastField && !gesture ? 'replaceState' : 'pushState']({ draft }, '', href); lastField = field; }
    }
    if (shape) redraw(focus); else rename();
    drawTodo(query, missing);
    drawActions();
    clearTimeout(timer);
    timer = setTimeout(compute, typed ? 400 : 0);
  }

  const nameOf = (one) => seriesName(one, goals, spreads(draft) ? 'spread' : draft.kind);

  /** Les noms des séries et des étapes suivent la frappe, sans redessiner : un bouton remplacé sous la souris perdrait
   *  son clic. */
  function rename() {
    const funnel = draft.kind === 'funnel';
    draft.series.forEach((one, i) => {
      const name = funnel || draft.kind === 'retention' ? stepName(one, goals) : nameOf(one);
      for (const title of settings.querySelectorAll(`[data-name="${one.id}"]`)) title.textContent = name;
      // Les listes où l'on choisit une étape ou une série.
      for (const option of settings.querySelectorAll(`option[value="${one.id}"]`)) option.textContent = `${funnel ? `${i + 1}.` : `${one.id} :`} ${name}`;
    });
  }

  /** Redessine les réglages sans perdre la place du clavier : chaque champ a un nom, et le garde, curseur compris. */
  function redraw(focus = null) {
    keepingPlace(body, () => { drawControls(); drawSettings(); if (answer) followAnswer(shownView()); }, focus);
  }

  // ——— Calcul ———

  /** Une ligne au-dessus du résultat, dite aussi à voix haute, et ce qu'on peut y faire ; sans texte, elle s'efface. */
  function tell(text = '', action = '', act = null) {
    const held = slow.contains(document.activeElement);
    slow.hidden = !text;
    slow.replaceChildren(fr(text), ' ', action ? h('button', { class: 'link', type: 'button', text: action, onclick: act }) : '');
    if (text) live.textContent = fr(text);
    if (held) (slow.querySelector('button') ?? outcome).focus();
  }
  /** Abandonne le calcul en cours : le serveur l'arrête aussi. */
  function drop() {
    request?.abort();
    request = null;
    outcome.classList.remove('pending');
    tell();
  }
  function stop() {
    drop();
    asked = null; // « Relancer » doit repartir, même pour les réglages du résultat affiché
    if (!answer) outcome.replaceChildren();
    tell(answer ? 'Calcul arrêté : ce résultat est celui d’avant.' : 'Calcul arrêté.', 'Relancer', () => compute());
    slow.querySelector('button').focus();
  }
  /** Remplace ce que montre le résultat. Le clavier y reste : sur le bouton du même nom, sinon sur le résultat. */
  function present(...nodes) {
    const held = outcome.contains(document.activeElement) ? document.activeElement : null;
    outcome.style.minHeight = '';
    outcome.replaceChildren(...nodes.filter(Boolean));
    if (!giveBack(held, outcome)) outcome.focus();
  }

  async function compute(refresh = false) {
    if (ctx.stale()) return;
    const { query } = state();
    if (!query) {
      // L'ancien résultat, sous des réglages qui ne sont plus les siens, se lirait pour le nouveau.
      drop();
      [answer, asked] = [null, null];
      // Sur un téléphone, les réglages sont dessous : sans sa hauteur, le champ qu'on remplit sauterait.
      const { offsetHeight } = outcome;
      present(h('p', { class: 'empty', text: 'Le résultat s’affichera quand les réglages seront complets.' }));
      outcome.style.minHeight = `${offsetHeight}px`;
      return drawActions();
    }
    const { look, ...work } = query;
    const key = JSON.stringify(work);
    if (key === asked && answer && !refresh) {
      // Un réglage changé puis remis : le calcul lancé entre-temps répondrait à l'autre. Celui qui refait ce
      // résultat, lui, continue.
      if (request && running !== key) drop();
      if (JSON.stringify(look) !== shownLook) drawAnswer();
      return;
    }
    // Le même calcul est déjà parti : seul l'affichage a changé, et il se lit à l'arrivée.
    if (request && running === key && !refresh) return;
    request?.abort();
    const mine = new AbortController();
    [request, running] = [mine, key];
    outcome.classList.add('pending');
    tell();
    const waiting = setTimeout(() => { if (request === mine) tell('Calcul en cours…', 'Arrêter', stop); }, 3000);
    try {
      const data = await patient(() => api(`${root}/insights/preview${refresh ? '?refresh=true' : ''}`, { method: 'POST', body: query, signal: mine.signal }), mine.signal);
      if (request !== mine || ctx.stale()) return;
      const noted = await book.on(data, saved?.id);
      if (request !== mine || ctx.stale()) return;
      [answer, source, asked, marks, lastRead] = [data, draftOf(query), key, noted, null];
      drawAnswer();
    } catch (error) {
      if (request !== mine || ctx.stale() || error.name === 'AbortError') return;
      [answer, asked] = [null, null];
      if (error.status === 401) return ctx.fail(outcome)(error);
      drawFailure(error);
    } finally {
      clearTimeout(waiting);
      if (request === mine) { tell(); outcome.classList.remove('pending'); request = null; }
    }
  }

  /** Toutes les places de calcul sont prises : un second essai, annoncé, quand le serveur le conseille. */
  async function patient(send, signal) {
    try { return await send(); } catch (error) {
      if (!error.retryAfter || signal.aborted) throw error;
      live.textContent = 'D’autres analyses se calculent. Nouvel essai dans quelques secondes.';
      await new Promise((resolve) => { setTimeout(resolve, error.retryAfter * 1000); });
      if (signal.aborted) throw new DOMException('', 'AbortError');
      return send();
    }
  }
  window.addEventListener('hashchange', () => { if (ctx.stale()) request?.abort(); }, { once: true });

  // ——— Résultat ———

  const ACTIONS = {
    install: () => h('a', { class: 'btn quiet', href: `#p/${ctx.project.id}/installation`, text: 'Vérifier le code de suivi' }),
    year: () => (draft.period === '12m' ? null : quick('Voir les 12 derniers mois', () => { draft.period = '12m'; pace('month'); })),
    month: () => quick('Compter par mois', () => { draft.interval = 'month'; }),
    days: () => (draft.period === '30d' ? null : quick('Voir les 30 derniers jours', () => { draft.period = '30d'; pace(''); })),
    unfilter: () => quick('Retirer les conditions', () => { draft.groups = []; draft.series.forEach((one) => { one.filters = []; }); }),
    include: () => quick('Retirer les exclusions', () => { draft.exclude = []; }),
    every: () => quick('Montrer tous les passages', () => { Object.assign(draft.look, { least: '', most: '' }); }),
    unsplit: () => (draft.by.length ? quick('Retirer la répartition', () => { draft.by = []; }) : null),
    visits: () => quick('Suivre une même visite', () => follow('visit')),
    // Étalé, un nombre de fois est celui de chaque visite.
    total: () => quick(`Compter le nombre de fois${spreads(draft) ? ' par visite' : ''}`, () => {
      (formed(draft) ? draft.series.slice(0, 1) : draft.series).forEach((one) => { if (onProperty(one.math)) one.math = spreads(draft) ? 'sessions' : 'total'; });
      // Un nombre de fois ne se lit pas en euros.
      if (!draft.series.some((one) => onProperty(one.math)) && !draft.formulas.length) Object.assign(draft.look, { format: 'number', prefix: '', suffix: '' });
    }),
    retry: () => h('button', { class: 'btn quiet', type: 'button', text: 'Réessayer', onclick: () => compute() }),
    list: () => h('a', { class: 'btn quiet', href: ctx.href({ id: null, def: null }), text: words.every }),
  };
  /** Change le découpage. Une rétention en a toujours un, et ce qu'elle suit se compte dans ce pas-là. */
  function pace(interval) {
    const next = interval || (draft.kind === 'retention' ? 'day' : '');
    if (draft.kind === 'retention' && next !== draft.interval) draft.steps = USUAL_STEPS[next];
    draft.interval = next;
  }
  function quick(text, act) {
    return h('button', { class: 'btn quiet', type: 'button', text, onclick: () => { act(); touched(text, { shape: true, gesture: true }); } });
  }
  const message = (text, actions, alert = false) => h('div', { class: 'empty', role: alert ? 'alert' : null }, h('p', { text: fr(text) }), h('div', { class: 'row-actions' }, actions.map((key) => ACTIONS[key]())));

  function drawFailure(error) {
    const closed = error.status === 403 && exempt;
    const long = typeof draft.period === 'object' && daysBetween(draft.period.from, draft.period.to) >= LONGEST;
    const ways = error.code === 'too_heavy' ? ['days', 'unsplit'] : closed ? ['list'] : long ? ['year'] : !error.status || error.status >= 500 ? ['retry'] : [];
    const said = message(error.message, ways, true);
    if (closed) said.append(h('p', {}, h('a', { href: GUIDE, target: '_blank', rel: 'noreferrer', text: 'Ce que ferme la mesure sans bandeau' })));
    present(said);
    live.textContent = '';
    drawActions();
  }

  /** La réponse, avec l'affichage choisi depuis ; celui d'un autre type d'analyse attend la sienne. */
  const shownView = () => {
    const look = draft.kind === source.kind && draft.shape === source.shape ? draft.look : source.look;
    return viewOf(answer, { ...source, look: { ...look, targets: marksOf(look) } }, goals);
  };

  function drawAnswer() {
    const { query } = state();
    shownLook = JSON.stringify(query?.look);
    const view = shownView();
    followAnswer(view);
    drawActions();
    const empty = emptiness(view);
    if (empty) {
      present(message(empty.text, empty.actions));
      live.textContent = empty.text;
      return;
    }
    // Une note vient de changer : le graphique la montre, sans recalcul.
    const remark = async () => {
      const on = answer;
      const found = await book.on(on, saved?.id);
      if (answer !== on || ctx.stale()) return;
      marks = found;
      drawAnswer();
    };
    /** À la demande : la page que voient ensuite ceux qui s'arrêtent à cette étape. */
    const after = (rank) => {
      const [on, { query }] = [answer, queryOf(source)];
      const said = h('span', { role: 'status', tabindex: '-1' });
      let asking = false;
      const ask = h('button', { class: 'link', type: 'button', text: fr('Où vont-ils ensuite ?'), 'aria-label': fr(`Où vont-ils ensuite ? Étape ${rank + 1}`), onclick: async () => {
        // Désactivé, le bouton perdrait le clavier.
        if (asking) return;
        asking = true;
        said.textContent = 'Calcul…';
        try {
          const next = await api(`${root}/insights/next?step=${on.funnel.steps[rank]}`, { method: 'POST', body: query });
          said.textContent = fr(nextText(next));
          if (document.activeElement === ask) said.focus();
          ask.remove();
        } catch (error) { said.textContent = error.message; asking = false; }
      } });
      return [ask, ' ', crowd ? h('button', { class: 'link', type: 'button', text: fr('Voir qui s’arrête là'), 'aria-label': fr(`Voir qui s’arrête à l’étape ${rank + 1}`), onclick: () => crowd({ id: on.funnel.steps[rank], missed: true }) }) : null, ' ', said].filter(Boolean);
    };
    /** Adresse du parcours autour d'une étape de cet entonnoir. */
    const wayLink = (step, side) => `#p/${ctx.project.id}/parcours?def=${packed({ kind: 'paths', funnel: { of: bareFunnel(queryOf(source).query), step, side }, period: source.period })}`;
    /** Les parcours que cet entonnoir permet de suivre, étape par étape. */
    const ways = (rank) => {
      const { steps } = answer.funnel;
      const open = SIDES.filter(([side]) => (side === 'between' ? rank > 0 : side !== 'stopped' || rank < steps.length - 1));
      return menu('Parcours', `Parcours autour de l’étape ${rank + 1}`, () => open.map(([side, text]) => h('a', { href: wayLink(steps[rank], side), text })), { name: `parcours.${rank}` });
    };
    /** Les personnes derrière un nombre de cette réponse. */
    const crowd = seesPeople ? (point) => peopleDialog(ctx, view, queryOf(source).query, point, { file: fileName(name.trim() || titleOf(source, goals)) || 'analyse', keep: canWrite }) : null;
    /** Vrai si tous les nombres de cette réponse comptent des groupes. */
    const counted = () => { const { group, series = [] } = queryOf(source).query; return Boolean(group) || (series.length > 0 && series.every((one) => one.group)); };
    /** Ce qui distingue ceux qui vont au bout de cet entonnoir. */
    const contrast = view.funnel && !exempt && !source.group && view.funnel.whole.reached[0] ? () => contrastDialog(ctx, queryOf(source).query, { unit: view.funnel.unit, people: seesPeople, events: known.events, split: (one) => { draft.by = [one]; draft.limit ||= 5; open = true; touched('par.0', { shape: true, focus: 'par.0' }); } }) : null;
    /** Le nombre que montre ce point du graphique. */
    const pointAt = (step, line) => {
      if (view.form?.histogram) return step === null ? {} : { at: rangeName(view.form.histogram.bins[step]) };
      if (view.retention) return { step: step + view.retention.from, ...(line?.labels.length ? { labels: line.labels } : {}) };
      const own = line && !line.formula && !line.rest && !view.funnel ? { id: line.id } : {};
      return { ...own, ...(step === null ? {} : { at: answer.axis[step] }), ...(line?.labels.length ? { labels: line.labels } : {}) };
    };
    const chart = chartOf(view, titleOf(source, goals), { after: exempt || source.group ? null : after, ways: exempt || source.group || source.order === 'any' ? null : ways, node: (one) => nodeDialog(view, one, nodeActs(view, one, crowd)), flow: crowd, marks, open: (some) => readNotes(book, some, { done: remark }), read: (step) => { lastRead = step; }, pick: crowd ? (step, line) => crowd(pointAt(step, line)) : null });
    const day = () => (lastRead === null || !answer.axis.length ? todayIn(ctx.project.timezone) : answer.axis[lastRead].slice(0, 10));
    // Les notes sont datées : un axe qui ne suit pas les dates n'en montre aucune.
    const dated = Boolean(chart?.querySelector('.plot')) && (!view.form || view.form.boxes) && view.look.chart !== 'slope' && !['retention', 'stickiness', 'paths'].includes(answer.kind);
    const read = notes(view);
    const table = summaryTable(view);
    if (crowd && view.retention && table) {
      table.classList.add('pickable');
      table.addEventListener('click', (event) => { const point = retentionPoint(view, event.target); if (point) crowd(point); });
    }
    if (crowd && view.form && !view.form.boxes) {
      for (const one of [chart, table]) {
        if (!one || one.querySelector('.plot')) continue;
        one.classList.add('pickable');
        one.addEventListener('click', (event) => { const point = formPoint(event.target); if (point) crowd(point); });
      }
    }
    if (crowd && view.paths && table) {
      table.classList.add('pickable');
      table.addEventListener('click', (event) => { const point = pathsPoint(view, event.target); if (point) crowd(point); });
    }
    present(
      view.look.chart === 'number' ? null : figures(view), chart,
      h('p', { class: 'hint pad', text: legendText(view) }),
      crowd || contrast ? h('div', { class: 'row-actions crowd-open' },
        crowd ? h('button', { class: 'btn quiet', type: 'button', name: 'personnes', text: counted() ? 'Voir les groupes' : 'Voir les personnes', onclick: () => crowd(lastRead === null || view.look.chart === 'table' ? {} : pointAt(lastRead, null)) }) : null,
        contrast ? h('button', { class: 'btn quiet', type: 'button', name: 'distinguer', text: 'Qu’est-ce qui distingue ceux qui vont au bout ?', onclick: contrast }) : null) : null,
      table, detailTable(view),
      read.length ? h('ul', { class: 'notes' }, read.map((text) => h('li', { text }))) : null,
      showsPlaces(draft) && ctx.geoip ? placesFrom(ctx.geoip) : null,
      h('p', { class: 'hint pad' }, `Calculé à ${new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit' }).format(new Date(answer.computed_at))}. `,
        h('button', { class: 'link', type: 'button', name: 'refaire', text: 'Refaire le calcul', onclick: () => compute(true) }), dated ? noteLinks(book, { day, insight: saved?.id, done: remark }) : null),
    );
    live.textContent = [said, sentence(view)].filter(Boolean).join('. ');
    said = '';
  }

  /** Ce qu'on peut faire d'une étape d'un parcours : en repartir, y arriver, la taire, la réunir à ses semblables. */
  function nodeActs(view, one, crowd) {
    const { paths } = view;
    const { on, value } = one;
    const act = (text, run) => [text, () => { run(); touched(text, { shape: true, gesture: true }); outcome.focus(); }];
    const point = nodePoint(paths, one);
    const people = crowd && point ? [['Voir les personnes', () => crowd(point)]] : [];
    if (!['page', 'event'].includes(on)) return people;
    const stage = { ...blankStage(on), [on]: value };
    const [here, there] = [draft.from, draft.to].map((end) => JSON.stringify(stageQuery(end)) === JSON.stringify({ [on]: value }));
    const single = on === 'page' && !value.includes('*');
    const folder = single ? value.replace(/[^/]+\/?$/, '*') : '';
    const way = draft.funnel ? [] : wayTo(paths, one);
    const step = (each, i) => ({ id: LETTERS[i], ...(each.event ? { events: [each.event] } : each.page.includes('*') ? { events: ['$pageview'], label: cut(each.page, 100), filters: [patternRule(each.page)] } : { page: each.page }) });
    return [
      ...people,
      ...(draft.funnel ? [] : [
        here ? null : act('Partir d’ici', () => { draft.from = stage; if (exempt || there) draft.to = blankStage(); widen(); }),
        there ? null : act(draft.from.what && !exempt && !here ? 'Aller jusqu’ici' : 'Voir ce qui y mène', () => { draft.to = stage; if (exempt || here) draft.from = blankStage(); widen(); }),
        way.length > 1 && way.length <= LIMITS.steps ? ['En faire un entonnoir', () => {
          const { query } = queryOf(source);
          location.hash = `#p/${ctx.project.id}/entonnoirs?def=${packed({ kind: 'funnel', series: way.map(step), ...(query.where ? { where: query.where } : {}), period: query.period })}`;
        }] : null,
      ]),
      ...(exempt ? [] : [
        here || there || draft.skip.length >= LIMITS.rules ? null : act('Passer sous silence', () => { draft.skip.push(stage); }),
        folder && folder !== '/*' && draft.pool.length < LIMITS.rules ? act(`Réunir toutes les pages ${folder}`, () => { draft.pool.push(folder); }) : null,
        on === 'page' && draft.pool.includes(value) ? act('Séparer ces pages', () => { draft.pool = draft.pool.filter((pattern) => pattern !== value); }) : null,
      ]),
    ].filter(Boolean);
  }
  /** Condition qui dit la même chose qu'un motif. */
  const patternRule = (pattern) => (pattern.indexOf('*') === pattern.length - 1 ? { on: 'page', key: 'path', op: 'starts_with', values: [pattern.slice(0, -1)] }
    : { on: 'page', key: 'path', op: 'matches', values: [`^${pattern.split('*').map((part) => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')).join('.*')}$`] });

  // ——— Au-dessus du graphique : période, découpage, comparaison, affichage ———

  /** Les choix qui dépendent de la réponse. Un cumul, un empilement ou des parts additionnent : ils se ferment quand
   *  elle ne s'additionne pas. Lisser demande des jours. */
  function followAnswer(view) {
    const smooth = settings.querySelector('[name="look.smooth"]');
    if (smooth) smooth.closest('label').hidden = !smooths(view);
    const off = settings.querySelector('[name="look.weekdays"]');
    if (off) off.closest('label').hidden = !weekly(view);
    const average = settings.querySelector('[name="look.figure"] [value="average"]');
    if (average && !formed(draft)) average.textContent = `Moyenne ${PER_STEP[view.answer.interval]}`;
    // Un repère se trace aussi sur la courbe qui remplace un affichage sans axe.
    offerMarks(axial() || (draft.kind === 'trends' && !formed(draft) && drawnAs(view) === 'line'));
    const closed = !addsUp(view);
    for (const option of controls.querySelectorAll('[name="chart"] option')) {
      const off = closed && SUMS.some(([key]) => key === option.value) && !(option.value === 'area' && view.drawn.length === 1);
      option.disabled = off && !option.selected;
      option.title = off ? 'Ces nombres ne s’additionnent pas' : '';
    }
  }

  function drawControls() {
    const custom = typeof draft.period === 'object';
    const funnel = draft.kind === 'funnel';
    const retention = draft.kind === 'retention';
    const paths = draft.kind === 'paths';
    const form = formed(draft);
    const people = draft.kind !== 'trends' || draft.series.some((one) => one.math.startsWith('active_'));
    const steps = INTERVALS.filter(([key]) => (key !== 'hour' || (!exempt && !people)) && (key || !retention));
    const charts = funnel ? FUNNEL_CHARTS.filter(([key]) => key !== 'durations' || !exempt) : retention ? RETENTION_CHARTS : paths ? PATHS_CHARTS : draft.kind === 'trends' ? [...CHARTS.filter(([key]) => key !== 'map' || !exempt), ['Qui additionnent', SUMS], ...(exempt ? [] : [['D’une seule série', FORMS]])] : CHARTS.filter(([key]) => ['line', 'bars', 'table'].includes(key));
    const days = custom ? dateRange(draft.period, (next) => {
      if (ctx.stale()) return;
      draft.period = next;
      touched('days', { shape: true });
    }) : null;
    controls.replaceChildren(...[
      pick('period', 'Période', PERIODS, custom ? 'custom' : draft.period, (value) => { draft.period = value === 'custom' ? { from: answer?.from ?? recentDay(30), to: answer?.to ?? recentDay(0) } : value; }),
      ...(days ? [h('label', { class: 'setting' }, h('span', { text: 'Du' }), days.from), h('label', { class: 'setting' }, h('span', { text: 'Au' }), days.to)] : []),
      // Le découpage d'un entonnoir ne se voit que sur son évolution.
      paths || (form && draft.shape !== 'box') || (funnel && draft.look.chart !== 'line') ? null : pick('interval', 'Découpage', steps, draft.interval, pace),
      paths ? pick('depth', 'Étapes montrées', Array.from({ length: 21 - fewestSteps(draft) }, (_, i) => [String(i + fewestSteps(draft)), nf.format(i + fewestSteps(draft))]), draft.depth, (value) => { draft.depth = value; }) : null,
      funnel || (draft.kind === 'trends' && !form) ? pick('compare', 'Comparer à', COMPARES, draft.compare, (value) => { draft.compare = value; }) : null,
      draft.kind === 'lifecycle' ? null : pick('chart', 'Affichage', charts, form ? draft.shape : draft.look.chart, show),
    ].filter(Boolean));
  }

  /** Propose de tracer un repère, ou dit que l'affichage ne trace pas ceux qu'on a posés. */
  function offerMarks(traced) {
    const [untraced, add] = ['.untraced', '[name="repere.ajouter"]'].map((one) => settings.querySelector(one));
    if (untraced) untraced.hidden = traced;
    if (add) add.hidden = !traced;
  }

  /** Vrai si l'affichage choisi a un axe où tracer un repère. */
  function axial() {
    if (formed(draft)) return draft.shape === 'box';
    const { chart } = draft.look;
    return ['funnel', 'retention', 'paths'].includes(draft.kind) ? chart === 'line' : !['number', 'totals', 'shares', 'map', 'table', 'slope'].includes(chart);
  }

  /** Change d'affichage. Les heures, l'étendue et la répartition des valeurs changent aussi ce qui se calcule. */
  function show(value) {
    if (draft.kind !== 'trends') { draft.look.chart = value; return; }
    const form = FORMS.some(([key]) => key === value);
    draft.shape = form ? value : 'series';
    if (!form) draft.look.chart = value;
    if (value === 'map' && !mappable(draft)) Object.assign(draft, { by: [{ on: 'session', key: 'country' }], limit: MAPPED, bins: null });
    const [one] = draft.series;
    const allowed = (math) => (value === 'hours' ? COUNTS.some(([key]) => key === math) : !form || SPREAD_COUNTS.some(([key]) => key === math));
    // Ce que comptait la série avant qu'un affichage lui en fasse compter autre chose lui revient d'abord : passer par un
    // autre ne change pas ce que celui-ci montre.
    const { instead } = draft;
    if (instead?.id === one.id && one.math === instead.to) one.math = instead.from;
    draft.instead = null;
    if (allowed(one.math)) return;
    draft.instead = { id: one.id, from: one.math, to: value !== 'hours' && onProperty(one.math) ? 'avg' : 'sessions' };
    one.math = draft.instead.to;
  }
  const recentDay = (ago) => new Date(Date.now() - ago * 86_400_000).toISOString().slice(0, 10);

  // ——— Réglages ———

  const drawTodo = (query, missing) => { todo.textContent = missing.length ? fr(`À compléter : ${[...new Set(missing)].join(' ; ')}.${query ? ' Le reste est calculé.' : ''}`) : ''; };

  const conditionCount = () => [...draft.groups, ...draft.series, ...draft.exclude].reduce((n, one) => n + one.filters.length, 0);
  const matching = (field, owner, about) => pick(field, 'Retenir', [['all', 'toutes ces conditions'], ['any', 'au moins une de ces conditions']], owner.match, (value) => { owner.match = value; }, { about });

  /** Ce que vise une série, une étape ou une exclusion. */
  const targetFields = (one, at, about, choices, label = 'Que mesurer') => targets(form, { known, suggest, goals }, one, { at, about, targets: choices, label, most: exempt ? 1 : LIMITS.values, choose: (value) => {
    // Un événement se compte d'abord par fois ; passer dessus sans s'y arrêter ne change pas ce qu'on comptait.
    if (value === 'event' && one.math === 'sessions') Object.assign(one, { math: 'total', lent: true });
    else if (one.lent) Object.assign(one, { math: 'sessions', lent: false });
    one.what = value;
  } });

  /** Les types de groupes du site, à offrir ; celui que cite l'analyse y reste, même retiré depuis. */
  function groupChoices(current, prefix) {
    const list = types.map((one) => [one.key, `${prefix} : ${one.name || one.key}`]);
    if (current && !types.some((one) => one.key === current)) list.push([current, `${prefix} : ${groupTypeName(current)}`]);
    return list;
  }
  /** Compter des personnes, ou des groupes à leur place. Rien à choisir tant que le site n'en envoie pas. */
  function followed(owner, at = 'suivi', about = '') {
    const choices = groupChoices(owner.group, 'Groupes');
    if (exempt || !choices.length) return null;
    return pick(`${at}.unite`, 'Compter des', [['', 'Personnes'], ...choices], owner.group, (value) => {
      owner.group = value;
    }, { about });
  }

  function seriesBlock(one, i) {
    const about = draft.series.length > 1 && !formed(draft) ? `, série ${one.id}` : '';
    const at = `serie.${one.id}`;
    const trends = draft.kind === 'trends';
    const form = formed(draft);
    const single = form || draft.series.length < 2;
    const maths = form ? (spreads(draft) ? SPREAD_COUNTS : COUNTS) : exempt ? COUNTS : [...COUNTS, ['Par personne', PEOPLE_COUNTS], ['Calcul sur une propriété', NUMBERS]];
    const numbers = () => properties.event.filter((item) => item.numeric).map((item) => item.key);
    return h('li', { class: 'series' },
      !single ? h('div', { class: 'series-head' }, h('b', { text: one.id }), h('span', { 'data-name': one.id, text: nameOf(one) }),
        remove(`${at}.retirer`, `la série ${one.id}`, () => {
          draft.series.splice(i, 1);
          const left = draft.formulas.filter((formula) => !(formula.expr.match(/[A-Z]/g) ?? []).includes(one.id));
          const fewer = left.length < draft.formulas.length;
          draft.formulas = left;
          if (fewer) plainUnit();
        }, 'serie.ajouter')) : null,
      targetFields(one, at, about, TARGETS),
      trends ? pick(`${at}.compter`, 'Compter', maths, one.math, (value) => Object.assign(one, { math: value, lent: false }), { about }) : null,
      !trends || COUNTED.includes(one.math) ? followed(one, at, about) : null,
      trends && onProperty(one.math) ? type(`${at}.propriete`, 'Propriété numérique', one.property, (value) => { one.property = value; }, {
        about, placeholder: 'montant…', maxlength: 200, list: suggest('numbers', async () => { await loaded; return numbers(); }),
      }) : null,
      one.filters.length ? h('ul', { class: 'conditions' }, one.filters.map((_, n) => condition(`${at}.si`, one.filters, n, about, `${at}.si.ajouter`))) : null,
      !exempt && (!single || one.filters.length) && conditionCount() < LIMITS.conditions
        ? act(`${at}.si.ajouter`, 'Seulement si…', () => one.filters.push(blankCondition()), `${at}.si.${one.filters.length}.quoi`, { 'aria-label': `Ajouter une condition à la série ${one.id}` }) : null);
  }

  /** Après Z, la première lettre libre : aucune formule ne la cite plus. */
  function freshLetter() {
    letter += 1;
    return LETTERS[letter] ?? LETTERS.find((one) => !draft.series.some((s) => s.id === one));
  }

  // ——— Entonnoir : ses étapes, et ce qui fait en sortir ———

  const STEP_TARGETS = [...TARGETS.slice(1), ...(exempt ? [] : [['site', 'N’importe quelle action']])];
  /** Une étape retirée ou déplacée : ce qui la citait revient à la première et à la dernière. */
  function mendSteps() {
    const rank = (id) => draft.series.findIndex((one) => one.id === id);
    const [first, last] = [draft.series[0].id, draft.series.at(-1).id];
    const right = (from, to) => rank(from) >= 0 && rank(from) < rank(to);
    // La fin retirée revient à la dernière étape ; le début qui lui reste se garde.
    const kept = (from, to) => rank(to) < 0 && right(from, last);
    for (const one of draft.exclude) if (!right(one.after, one.before)) Object.assign(one, { after: kept(one.after, one.before) ? one.after : first, before: last });
    if (draft.timing && !right(draft.timing.from, draft.timing.to)) draft.timing = kept(draft.timing.from, draft.timing.to) ? { from: draft.timing.from, to: last } : null;
    if (draft.attribution === 'step' && rank(draft.at) < 0) Object.assign(draft, { attribution: 'first', at: '' });
  }

  function stepBlock(one, i) {
    const about = `, étape ${i + 1}`;
    const at = `serie.${one.id}`;
    return h('li', { class: 'series' }, h('div', { class: 'series-head' }, h('b', { text: String(i + 1) }), h('span', { 'data-name': one.id, text: stepName(one, goals) }),
      i ? act(`${at}.monter`, 'Monter', () => { draft.series.splice(i - 1, 2, one, draft.series[i - 1]); mendSteps(); }, i > 1 ? `${at}.monter` : `${at}.quoi`, { 'aria-label': `Monter l’étape ${i + 1}` }) : null,
      draft.series.length > 2 ? remove(`${at}.retirer`, `l’étape ${i + 1}`, () => { draft.series.splice(i, 1); mendSteps(); }, 'serie.ajouter') : null),
    targetFields(one, at, about, STEP_TARGETS, 'Ce qu’on y fait'),
    exempt || (draft.group && draft.across === 'visitor') ? null : h('label', { class: 'check' }, h('input', { type: 'checkbox', name: `${at}.premiere`, checked: one.math === 'first_ever', 'aria-label': `Seulement la toute première fois${about}`, onchange: (event) => { one.math = event.target.checked ? 'first_ever' : 'total'; touched(`${at}.premiere`); } }), h('span', { text: 'Seulement la toute première fois' })),
    one.filters.length ? h('ul', { class: 'conditions' }, one.filters.map((_, n) => condition(`${at}.si`, one.filters, n, about, `${at}.si.ajouter`))) : null,
    !exempt && conditionCount() < LIMITS.conditions
      ? act(`${at}.si.ajouter`, 'Seulement si…', () => one.filters.push(blankCondition()), `${at}.si.${one.filters.length}.quoi`, { 'aria-label': `Ajouter une condition à l’étape ${i + 1}` }) : null);
  }

  /** Deux étapes, la première avant la seconde. */
  function stepPair(field, one, [from, to], labels, about = '') {
    const rank = (id) => draft.series.findIndex((step) => step.id === id);
    const names = draft.series.map((step, i) => [step.id, `${i + 1}. ${stepName(step, goals)}`]);
    return h('div', { class: 'pair' },
      pick(`${field}.de`, labels[0], names.slice(0, -1), one[from], (value) => { one[from] = value; if (rank(value) >= rank(one[to])) one[to] = draft.series[rank(value) + 1].id; }, { about }),
      pick(`${field}.a`, labels[1], names.slice(rank(one[from]) + 1), one[to], (value) => { one[to] = value; }, { about }));
  }

  function exclusionBlock(one, i) {
    const about = `, exclusion ${i + 1}`;
    const at = `sauf.${i}`;
    return h('li', { class: 'series' }, h('div', { class: 'series-head' }, h('span', { text: 'Sauf si, entre deux étapes' }), remove(`${at}.retirer`, `l’exclusion ${i + 1}`, () => draft.exclude.splice(i, 1), 'sauf.ajouter')),
      targetFields(one, at, about, TARGETS.slice(1), 'On a fait'),
      one.filters.length ? h('ul', { class: 'conditions' }, one.filters.map((_, n) => condition(`${at}.si`, one.filters, n, about, `${at}.si.ajouter`))) : null,
      conditionCount() < LIMITS.conditions
        ? act(`${at}.si.ajouter`, 'Seulement si…', () => one.filters.push(blankCondition()), `${at}.si.${one.filters.length}.quoi`, { 'aria-label': `Ajouter une condition à l’exclusion ${i + 1}` }) : null,
      stepPair(at, one, ['after', 'before'], ['Après', 'Avant'], about));
  }

  const windowFields = (label) => h('div', { class: 'pair' },
    type('delai.n', label, draft.window.n, (value) => { draft.window.n = value; }, { inputmode: 'numeric', maxlength: 4 }),
    pick('delai.unite', 'Unité', WINDOW_UNITS, draft.window.unit, (value) => { draft.window.unit = value; }));

  function addStep() {
    const id = freshLetter();
    // Une exclusion ou une durée qui allait jusqu'au bout y va toujours.
    const last = draft.series.at(-1).id;
    draft.series.push(blankStep(id));
    for (const one of draft.exclude) if (one.before === last) one.before = id;
    if (draft.timing?.to === last) draft.timing.to = id;
    return id;
  }

  /** Réglages avancés d'un entonnoir. */
  const funnelMore = () => [
    // Traverser la liste n'efface rien : ce qu'un ordre n'admet pas attend dans le brouillon.
    exempt ? null : pick('ordre', 'Ordre des étapes', ORDERS, draft.order, (value) => { draft.order = value; }),
    exempt || draft.across === 'visitor' ? null : draft.window
      ? h('div', {}, windowFields('En moins de'), act('delai.retirer', 'Retirer le délai', () => { draft.window = null; }, 'delai.ajouter'))
      : act('delai.ajouter', 'Limiter la durée', () => { draft.window = { n: '30', unit: 'minute' }; }, 'delai.n'),
    exempt || draft.order !== 'loose' ? null : [
      draft.exclude.length ? h('ul', { class: 'series-list' }, draft.exclude.map(exclusionBlock)) : null,
      draft.exclude.length < LIMITS.exclude ? act('sauf.ajouter', 'Exclure ceux qui…', () => draft.exclude.push({ ...blankStep('', 'event'), after: draft.series[0].id, before: draft.series.at(-1).id }), `sauf.${draft.exclude.length}.quoi`) : null,
    ],
    exempt || draft.order === 'any' || draft.look.chart !== 'durations' ? null
      : stepPair('duree', { get from() { return draft.timing?.from ?? draft.series[0].id; }, get to() { return draft.timing?.to ?? draft.series.at(-1).id; },
        set from(value) { draft.timing = { from: value, to: this.to }; }, set to(value) { draft.timing = { from: this.from, to: value }; } }, ['from', 'to'], ['Durée depuis', 'Jusqu’à']),
  ].flat();

  // ——— Rétention : un départ, et ce qui compte comme un retour ———

  /** Le départ ou le retour : ce qu'on y fait, et ses conditions. */
  function gestureFields(one, name, targets, label) {
    const at = `serie.${one.id}`;
    const about = `, ${name}`;
    return [...targetFields(one, at, about, targets, label),
      one.filters.length ? h('ul', { class: 'conditions' }, one.filters.map((_, n) => condition(`${at}.si`, one.filters, n, about, `${at}.si.ajouter`))) : null,
      conditionCount() < LIMITS.conditions ? act(`${at}.si.ajouter`, 'Seulement si…', () => one.filters.push(blankCondition()), `${at}.si.${one.filters.length}.quoi`, { 'aria-label': `Ajouter une condition au ${name}` }) : null];
  }
  const retentionMore = () => [
    pick('cumul', 'Compter à chaque pas', [['', 'Ceux qui reviennent ce pas-là'], ['oui', 'Ceux qui reviennent alors ou plus tard']], draft.cumulative ? 'oui' : '', (value) => { draft.cumulative = Boolean(value); }),
    pick('part', 'Part de', [['start', 'Tous ceux du départ'], ['previous', 'Ceux revenus au pas d’avant']], draft.against, (value) => { draft.against = value; }),
    pick('moyenne', 'Dans la moyenne', [['weighted', 'Chaque personne pèse autant'], ['simple', 'Chaque cohorte pèse autant']], draft.average, (value) => { draft.average = value; }),
  ];

  // ——— Parcours : d'où l'on part, où l'on va, ce qu'on réunit et ce qu'on tait ———

  /** La page ou l'événement que vise un bout d'un parcours. `none` : ce que dit l'absence de choix ; null, il en faut un. */
  function stageFields(one, at, label, none, { about = '', bare = false } = {}) {
    const choices = [...(none ? [['', none]] : []), ...STAGES.filter(([key]) => key === 'page' || !exempt)];
    return [pick(`${at}.quoi`, label, choices, one.what, (value) => { one.what = value; if (at !== 'depart' && at !== 'arrivee') return; if (exempt && value) Object.assign(at === 'depart' ? draft.to : draft.from, blankStage()); widen(); }, { about, bare }),
      one.what === 'page' ? type(`${at}.page`, 'Page', one.page, (value) => { one.page = value.trim(); }, { about, bare, placeholder: exempt ? '/contact…' : '/contact ou /produit/*…', list: suggest('pages', known.pages), inputmode: 'url', maxlength: 1024 }) : null,
      one.what === 'event' ? type(`${at}.evenement`, 'Événement', one.event, (value) => { one.event = value; }, { about, bare, placeholder: 'Nom de l’événement…', maxlength: 200, list: suggest('own', async () => (await known.events()).filter((name) => name !== '$pageview')) }) : null].filter(Boolean);
  }
  /** Entre un départ et une arrivée, un parcours montre une étape de plus au moins. */
  const widen = () => { if (Number(draft.depth) < fewestSteps(draft)) draft.depth = String(fewestSteps(draft)); };

  const pathsParts = (part) => {
    const { funnel: around } = draft;
    const at = around?.series.findIndex((one) => one.id === around.step);
    return [
      part('Ce qu’on suit',
        exempt ? null : pick('suivre', 'Enchaîner', THROUGH, draft.through, (value) => { draft.through = value; }),
        ...(around ? [
          pick('autour.etape', 'Étape de l’entonnoir', around.series.map((one, i) => [one.id, around.of.order === 'any' ? stepOf(around, i) : `${i + 1}. ${stepOf(around, i, goals)}`]), around.step, (value) => {
            around.step = value;
            const rank = around.series.findIndex((one) => one.id === value);
            if ((around.side === 'between' && !rank) || (around.side === 'stopped' && rank === around.series.length - 1)) around.side = 'after';
            widen();
          }),
          pick('autour.cote', 'Suivre', SIDES.filter(([side]) => (side === 'between' ? at > 0 : side !== 'stopped' || at < around.series.length - 1)), around.side, (value) => { around.side = value; widen(); }),
          act('autour.retirer', 'Ne plus suivre cet entonnoir', () => { draft.funnel = null; }, 'depart.quoi'),
        ] : [...stageFields(draft.from, 'depart', 'Départ', 'Le début de la visite'), ...stageFields(draft.to, 'arrivee', 'Arrivée', 'Où que l’on aille')])),
      exempt ? null : part('Pages réunies sous un même nom',
        draft.pool.length ? h('ul', { class: 'conditions' }, draft.pool.map((pattern, i) => h('li', { class: 'condition' },
          type(`reunir.${i}`, 'Motif', pattern, (value) => { draft.pool[i] = value; }, { about: ` ${i + 1}`, bare: true, placeholder: '/produit/*', inputmode: 'url', maxlength: 1024 }),
          remove(`reunir.${i}.retirer`, `le motif ${i + 1}`, () => draft.pool.splice(i, 1), 'reunir.ajouter')))) : null,
        draft.pool.length < LIMITS.rules ? act('reunir.ajouter', 'Réunir des pages…', () => draft.pool.push(''), `reunir.${draft.pool.length}`) : null,
        draft.pool.length ? h('p', { class: 'hint flush', text: fr('* remplace n’importe quoi : /produit/* réunit toutes les fiches.') }) : null),
      exempt ? null : part('Passer sous silence',
        draft.skip.length ? h('ul', { class: 'conditions' }, draft.skip.map((one, i) => {
          const [what, ...named] = stageFields(one, `taire.${i}`, 'Passer sous silence', null, { about: ` ${i + 1}`, bare: true });
          return h('li', { class: 'condition' }, what, remove(`taire.${i}.retirer`, `ce silence ${i + 1}`, () => draft.skip.splice(i, 1), 'taire.ajouter'), ...named);
        })) : null,
        draft.skip.length < LIMITS.rules ? act('taire.ajouter', 'Ne pas montrer…', () => draft.skip.push(blankStage('page')), `taire.${draft.skip.length}.page`) : null),
    ].filter(Boolean);
  };
  const crowdOf = () => (draft.funnel?.across === 'visitor' ? 'personnes' : 'visites');
  const pathsMore = () => [
    exempt ? null : pick('noeuds', { pages: 'Pages nommées à chaque étape', events: 'Événements nommés à chaque étape', all: 'Pages et événements nommés à chaque étape' }[draft.through], Array.from({ length: 14 }, (_, i) => [i + 2, nf.format(i + 2)]), draft.nodes, (value) => { draft.nodes = Number(value); }),
    type('passages.moins', `Ne montrer que les passages d’au moins (${crowdOf()})`, String(draft.look.least ?? ''), (value) => { draft.look.least = value; }, { inputmode: 'numeric', maxlength: 9, placeholder: 'Tous…' }),
    type('passages.plus', `Et d’au plus (${crowdOf()})`, String(draft.look.most ?? ''), (value) => { draft.look.most = value; }, { inputmode: 'numeric', maxlength: 9, placeholder: 'Tous…' }),
  ];

  function addSeries() {
    const id = freshLetter();
    draft.series.push({ ...blankSeries(id), math: draft.kind === 'trends' ? draft.series.at(-1)?.math ?? 'sessions' : 'total', property: '', what: 'page' });
    return id;
  }

  /** « Part de A sur B » : le calcul le plus demandé, sans rien écrire. */
  const RATE = /^([A-Z])\s*\/\s*([A-Z])\s*\*\s*100$/;
  function formulaBlock(one, i) {
    const about = `, calcul ${i + 1}`;
    const at = `calcul.${one.id}`;
    const rate = one.expr.match(RATE);
    const ids = draft.series.map((s) => [s.id, `${s.id} : ${seriesName(s, goals)}`]);
    const drop = remove(`${at}.retirer`, `le calcul ${i + 1}`, () => {
      draft.formulas.splice(i, 1);
      plainUnit();
    }, 'serie.ajouter');
    return h('li', { class: 'series' }, h('div', { class: 'series-head' }, h('span', { text: rate ? 'Taux' : 'Calcul entre séries' }), drop),
      ...(rate ? [
        pick(`${at}.part`, 'Part de', ids, rate[1], (value) => { one.expr = `${value}/${rate[2]}*100`; }, { about }),
        pick(`${at}.sur`, 'Sur', ids, rate[2], (value) => { one.expr = `${rate[1]}/${value}*100`; }, { about }),
      ] : [type(`${at}.expr`, 'Calcul', one.expr, (value) => { one.expr = value.toUpperCase(); }, { about, placeholder: '(A-B)/A*100…', maxlength: 200 })]),
      type(`${at}.nom`, 'Nom affiché', one.label, (value) => { one.label = value; }, { about, maxlength: 100, placeholder: 'Facultatif…' }));
  }
  const addFormula = (expr) => {
    const id = Array.from({ length: 9 }, (_, i) => `F${i + 1}`).find((one) => !draft.formulas.some((formula) => formula.id === one));
    draft.formulas.push({ id, expr, label: '' });
  };

  /** Vrai si les valeurs de cette propriété sont des nombres. */
  const numeric = ({ on, key }) => (properties[on] ?? []).some((item) => item.key === key && item.numeric);

  /** Change de type. L'affichage de chacun lui est propre : l'unité d'un taux, ou un lissage, n'y survit pas ; il
   *  revient avec lui. */
  const looks = new Map();
  /** Des étapes, un départ et son retour, ou des séries : chacun garde les siens, et les tendances, l'assiduité et le cycle
   *  de vie se partagent les leurs. */
  const shape = (kind) => (['funnel', 'retention', 'paths'].includes(kind) ? kind : 'series');
  const sets = new Map();
  /** Le découpage que se partagent les autres types : une rétention a le sien. */
  let common = '';
  /** Le dernier taux retiré emporte son unité, même rangée avec un autre type d'analyse. */
  function plainUnit() {
    if (draft.formulas.length) return;
    for (const look of [draft.look, looks.get('trends')?.look]) if (look?.format === 'percent') look.format = 'number';
  }
  function changeKind(kind) {
    looks.set(draft.kind, { look: draft.look, interval: draft.interval, steps: draft.steps });
    const back = looks.get(kind);
    if (shape(kind) !== shape(draft.kind)) {
      sets.set(shape(draft.kind), { series: draft.series, formulas: draft.formulas });
      // La première fois, il en reprend ce qu'il peut.
      const plain = (one) => ({ ...one, filters: one.filters.map((filter) => ({ ...filter })), events: [...one.events], math: shape(kind) === 'series' ? 'sessions' : 'total', property: '', lent: false });
      // Le nom d'une série ne la suit pas dans une rétention, qui en compte autre chose ; « toute nouvelle visite », que
      // personne n'a choisi, n'en devient pas une.
      const own = draft.kind === 'paths' ? stagesAsSeries() : draft.kind === 'retention' && !returns(draft) ? draft.series.slice(0, 1) : draft.series;
      if (kind === 'paths' && !sets.has('paths') && !draft.from.what && !draft.to.what) seriesAsStages();
      const taken = { funnel: own.filter((one) => one.what !== 'site'), retention: own.slice(0, 1).map((one) => ({ ...one, label: '' })) }[kind] ?? own.slice(0, LIMITS.series);
      Object.assign(draft, sets.get(shape(kind)) ?? { series: kind === 'paths' ? [] : taken.map(plain), formulas: [] });
      if (kind !== 'paths' && !draft.series.length) draft.series.push(blankSeries(freshLetter()));
      if (kind === 'retention' && draft.series.length < 2) draft.series.push(blankStep(freshLetter(), 'site'));
      while (kind === 'funnel' && draft.series.length < 2) draft.series.push(blankStep(freshLetter()));
      if (kind === 'funnel') { mendSteps(); if (draft.interval === 'hour') draft.interval = ''; }
    }
    if (draft.kind !== 'retention') common = draft.interval;
    const only = kind !== 'trends' && common === 'hour' ? 'day' : common;
    draft.interval = kind === 'retention' ? back?.interval ?? 'week' : back?.interval === 'hour' ? 'hour' : only;
    if (kind === 'retention') draft.steps = back?.steps ?? USUAL_STEPS[draft.interval];
    draft.look = back?.look ?? { chart: { stickiness: 'bars', funnel: 'steps', retention: 'table', paths: 'flow' }[kind] ?? 'line', format: 'number', targets: [] };
    draft.kind = kind;
  }

  /** D'un type à l'autre : le départ et l'arrivée d'un parcours font deux séries, ou deux étapes. */
  const stagesAsSeries = () => [draft.from, draft.to].filter(stageQuery).map((one, i) => ({ ...blankSeries(LETTERS[i]), what: one.what, page: one.page, events: [one.event] }));
  function seriesAsStages() {
    // Sans bandeau, un parcours ne part que d'une page, nommée.
    const usable = (one) => !exempt || (one.what === 'page' && !one.page.includes('*'));
    const stages = draft.series.map((one) => (!usable(one) ? null : (one.what === 'page' && one.page ? { ...blankStage('page'), page: one.page } : one.what === 'event' && one.events[0] && one.events[0] !== '$pageview' ? { ...blankStage('event'), event: one.events[0] } : null)));
    if (stages[0]) draft.from = stages[0];
    if (draft.kind === 'funnel' && stages.length > 1 && stages.at(-1) && !exempt) draft.to = stages.at(-1);
    if (stages.some((one) => one?.what === 'event')) draft.through = 'all';
    widen();
  }

  /** Le délai de chacun : passer d'une visite à une personne ne perd pas celui de l'autre. */
  const windows = new Map();
  function follow(across) {
    windows.set(draft.across, draft.window);
    draft.across = across;
    draft.window = windows.has(across) ? windows.get(across) : across === 'visitor' ? usualWindow() : null;
  }

  function drawSettings() {
    settings.hidden = !open;
    grid.classList.toggle('editing', open);
    if (!open) return;
    const advanced = settings.querySelector('.advanced')?.open ?? after.advanced;
    const trends = draft.kind === 'trends';
    const lifecycle = draft.kind === 'lifecycle';
    const funnel = draft.kind === 'funnel';
    const retention = draft.kind === 'retention';
    const paths = draft.kind === 'paths';
    const form = formed(draft);
    const plotted = !form || draft.shape === 'box';
    const { look } = draft;
    const marked = axial();
    const filters = draft.groups.flatMap((group) => group.filters);
    const part = (title, ...children) => h('div', { class: 'part' }, h('h3', { text: title }), ...children);
    const nextGroup = () => { if (!draft.groups.length) draft.groups.push({ match: 'all', filters: [] }); };

    settings.replaceChildren(...[
      // Un écran qui ne montre qu'un type n'en fait pas changer : l'analyse sortirait de sa liste.
      only === draft.kind ? null : pick('kind', 'Type d’analyse', KINDS.filter(([key]) => !exempt || ['trends', 'funnel', 'paths'].includes(key)).map(([key, label]) => [key, fr(label)]), draft.kind, changeKind),
      funnel ? part('Étapes',
        h('ol', { class: 'series-list' }, draft.series.map(stepBlock)),
        draft.series.length < (draft.order === 'any' ? LIMITS.anyOrder : LIMITS.steps) ? h('div', { class: 'adds' }, h('button', { class: 'btn quiet', type: 'button', name: 'serie.ajouter', text: 'Ajouter une étape', onclick: () => { const id = addStep(); touched('serie.ajouter', { shape: true, gesture: true, focus: `serie.${id}.quoi` }); } })) : null) : null,
      funnel && !exempt ? part('Qui doit aller au bout',
        pick('qui', 'Suivre', [...ACROSS_CHOICES, ...groupChoices(draft.group, 'Un groupe').map(([key, name]) => [`${GROUPED}${key}`, name])], draft.across === 'visitor' && draft.group ? `${GROUPED}${draft.group}` : draft.across, (value) => {
          draft.group = value.startsWith(GROUPED) ? value.slice(GROUPED.length) : '';
          // La toute première fois est celle d'une personne.
          if (draft.group) for (const one of draft.series) one.math = 'total';
          follow(draft.group ? 'visitor' : value);
        }),
        draft.across === 'visitor' ? windowFields('En moins de') : null) : null,
      retention ? part('Départ',
        gestureFields(draft.series[0], 'départ', [['site', 'Une visite'], ...TARGETS.slice(1)], 'Ce qu’on y fait'),
        followed(draft),
        pick('depart', 'Quel départ compte', STARTS, draft.start, (value) => { draft.start = value; })) : null,
      retention ? part('Retour',
        gestureFields(draft.series[1], 'retour', [['site', 'Toute nouvelle visite'], ...TARGETS.slice(1)], 'Ce qui compte comme un retour'),
        type('pas', `Nombre de ${STEP_NAMES[draft.interval][1]} à suivre`, draft.steps, (value) => { draft.steps = value; }, { inputmode: 'numeric', maxlength: 2 })) : null,
      ...(paths ? pathsParts(part) : []),
      funnel || retention || paths ? null : part('Ce qui est mesuré',
        h('ul', { class: 'series-list' }, (lifecycle || form ? draft.series.slice(0, 1) : draft.series).map(seriesBlock), trends && !form ? draft.formulas.map(formulaBlock) : null),
        form && draft.series.length > 1 ? h('p', { class: 'hint flush', text: 'Cet affichage montre la première série ; les autres reviennent avec les autres affichages, tant que l’analyse n’est pas enregistrée ainsi.' }) : null,
        lifecycle || form ? null : h('div', { class: 'adds' },
          draft.series.length < LIMITS.series ? h('button', { class: 'btn quiet', type: 'button', name: 'serie.ajouter', text: 'Ajouter une série', onclick: () => { const id = addSeries(); touched('serie.ajouter', { shape: true, gesture: true, focus: `serie.${id}.quoi` }); } }) : null,
          trends && draft.series.length > 1 && draft.formulas.length < LIMITS.formulas ? h('button', { class: 'btn quiet', type: 'button', name: 'taux.ajouter', text: 'Ajouter un taux', onclick: () => {
            addFormula(`${draft.series[1].id}/${draft.series[0].id}*100`);
            look.format = 'percent';
            touched('taux.ajouter', { shape: true, gesture: true, focus: `calcul.${draft.formulas.at(-1).id}.part` });
          } }) : null)),
      exempt ? h('p', { class: 'hint flush' }, 'Conditions et répartitions sont fermées sur un site mesuré sans bandeau. ', h('a', { href: GUIDE, target: '_blank', rel: 'noreferrer', text: 'Pourquoi ?' })) : paths && draft.funnel ? null : part(funnel || paths ? 'Seulement les visites où…' : retention ? 'Seulement si, à la visite du départ…' : 'Seulement si…',
        draft.groups.length > 1 ? pick('groupes', 'Retenir', [['all', 'tous ces groupes'], ['any', 'au moins un de ces groupes']], draft.match, (value) => { draft.match = value; }) : null,
        draft.groups.map((group, n) => {
          const about = draft.groups.length > 1 ? `, groupe ${n + 1}` : '';
          return h('div', { class: draft.groups.length > 1 ? 'group' : null },
            group.filters.length > 1 ? matching(`groupe.${n}`, group, about) : null,
            h('ul', { class: 'conditions' }, group.filters.map((_, i) => condition(`si.${n}`, group.filters, i, about, `si.${n}.ajouter`))),
            conditionCount() < LIMITS.conditions ? act(`si.${n}.ajouter`, 'Ajouter une condition', () => group.filters.push(blankCondition()), `si.${n}.${group.filters.length}.quoi`, { 'aria-label': `Ajouter une condition${about}` }) : null);
        }),
        draft.groups.length ? null : act('si.0.ajouter', 'Ajouter une condition', () => { nextGroup(); draft.groups[0].filters.push(blankCondition()); }, 'si.0.0.quoi'),
        filters.length && draft.groups.length < 5 ? act('groupe.ajouter', 'Ajouter un groupe', () => draft.groups.push({ match: 'all', filters: [blankCondition()] }), `si.${draft.groups.length}.0.quoi`) : null),
      exempt || !(trends || funnel || retention) || !plotted ? null : part('Répartir par',
        h('ul', { class: 'conditions' }, draft.by.map((one, i) => {
          const [subject, named] = property(`par.${i}`, 'Répartir par', one, `, critère ${i + 1}`);
          return h('li', { class: 'condition' }, subject, remove(`par.${i}.retirer`, `le critère ${i + 1}`, () => draft.by.splice(i, 1), 'par.ajouter'), named);
        })),
        draft.by.length < LIMITS.criteria ? act('par.ajouter', draft.by.length ? 'Croiser avec…' : 'Choisir un critère', () => {
          if (!draft.by.length) draft.limit = 5;
          const free = SESSION_KEYS.find((key) => !draft.by.some((one) => one.on === 'session' && one.key === key));
          draft.by.push({ on: 'session', key: free });
        }, `par.${draft.by.length}`) : null,
        binnable(draft) && (draft.bins || numeric(draft.by[0])) ? pick('par.tranches', 'Ses nombres', [['', 'Chacun à part'], ...BINS.concat(!draft.bins || BINS.includes(draft.bins) ? [] : [draft.bins]).map((n) => [n, `Rangés en ${n} tranches au plus`])], draft.bins ?? '', (value) => { draft.bins = value ? Number(value) : null; }) : null,
        draft.by.length && !(draft.bins && binnable(draft)) ? pick('par.limite', 'Valeurs montrées', [3, 5, 10, 20, 50].concat([3, 5, 10, 20, 50].includes(draft.limit) ? [] : [draft.limit]).map((n) => [n, `Les ${n} premières`]), draft.limit, (value) => { draft.limit = Number(value); }) : null,
        funnel && (attributionOf(draft) !== 'first' || wavers(draft)) ? pick('par.etape', 'Valeur prise', [['first', 'À la première étape qui la donne'], ['last', 'À la dernière étape qui la donne'], ['every', 'La même à toutes les étapes'],
          ...(draft.order === 'any' ? [] : draft.series.map((one, i) => [`step:${one.id}`, `À l’étape ${i + 1}`]))], attributionOf(draft) === 'step' ? `step:${draft.at}` : attributionOf(draft), (value) => {
          const [attribution, at = ''] = value.split(':');
          Object.assign(draft, { attribution, at });
        }) : null),
      h('details', { class: 'advanced', open: advanced }, h('summary', { text: 'Plus de réglages' }),
        funnel ? funnelMore() : retention ? retentionMore() : paths ? pathsMore() : null,
        trends && !form && draft.series.length && draft.formulas.length < LIMITS.formulas ? act('calcul.ajouter', 'Ajouter un calcul entre séries', () => addFormula(''), null) : null,
        (form ? draft.series.slice(0, 1) : draft.series).map((one, i) => (lifecycle || (retention && one.what === 'site') ? null : type(`serie.${one.id}.nom`, retention ? ['Nom du départ', 'Nom du retour'][i] : funnel ? `Nom de l’étape ${i + 1}` : draft.series.length > 1 && !form ? `Nom affiché de ${one.id}` : 'Nom affiché de la série', one.label, (value) => { one.label = value; }, { maxlength: 100, placeholder: nameOf({ ...one, label: '' }) }))),
        form && draft.shape === 'hours' && draft.series[0].math !== 'visitors' ? pick('look.figure', 'Dans chaque case', [['total', 'Total de la période'], ['average', 'Moyenne d’une heure']], look.figure === 'average' ? 'average' : 'total', (value) => { look.figure = value === 'total' ? null : value; }) : null,
        funnel || retention || paths || (form && draft.shape === 'hours') ? null : pick('look.format', draft.formulas.length && !form ? 'Unité du calcul' : 'Unité', [['number', 'Nombre'], ['percent', 'Pourcentage'], ['euro', 'Euros'], ['seconds', 'Durée, en secondes']], look.format, (value) => { look.format = value; }),
        funnel || retention || paths || (form && draft.shape === 'hours') ? null : pick('look.decimals', 'Décimales', [['', 'Automatique'], ...[0, 1, 2, 3, 4].map((n) => [n, String(n)])], look.decimals ?? '', (value) => { look.decimals = value === '' ? null : Number(value); }),
        funnel || retention || paths || (form && draft.shape === 'hours') ? null : h('div', { class: 'pair' }, type('look.prefix', 'Texte avant', look.prefix ?? '', (value) => { look.prefix = value; }, { maxlength: 12 }), type('look.suffix', 'Texte après', look.suffix ?? '', (value) => { look.suffix = value; }, { maxlength: 12 })),
        look.chart === 'number' && !form && !funnel && !retention ? pick('look.figure', 'Chiffre montré', [['total', 'Total de la période'], ['average', `Moyenne ${PER_STEP[answer?.interval ?? (draft.interval || 'day')]}`], ['last', 'Dernière valeur']], look.figure ?? 'total', (value) => { look.figure = value; }) : null,
        trends && !form ? pick('look.smooth', 'Lisser la courbe', [['', 'Non'], [7, 'Sur 7 jours'], [28, 'Sur 28 jours']], look.smooth ?? '', (value) => { look.smooth = value ? Number(value) : null; }) : null,
        (trends && !form) || lifecycle ? h('label', { class: 'check' }, h('input', { type: 'checkbox', name: 'look.weekdays', checked: Boolean(look.weekdays), onchange: (event) => { look.weekdays = event.target.checked; touched('look.weekdays'); } }), h('span', { text: 'Masquer les samedis et les dimanches' })) : null,
        (form ? draft.shape !== 'histogram' : ['number', 'totals', 'shares', 'table', 'steps', 'durations', 'flow', 'slope', 'map'].includes(look.chart)) ? null : h('label', { class: 'check' }, h('input', { type: 'checkbox', name: 'look.values', checked: Boolean(look.values), onchange: (event) => { look.values = event.target.checked; touched('look.values'); } }), h('span', { text: 'Écrire les valeurs sur le graphique' })),
        look.targets.length && trends && plotted ? h('p', { class: 'hint flush untraced', text: 'Cet affichage ne trace pas les repères ; ils reviennent avec les courbes et les barres.' }) : null,
        !marked && !(trends && plotted) ? null : h('ul', { class: 'conditions' }, look.targets.map((target, i) => h('li', { class: 'condition' },
          type(`repere.${i}.nom`, 'Nom du repère', target.label, (value) => { target.label = value; }, { about: ` ${i + 1}`, bare: true, maxlength: 100, placeholder: 'Objectif…' }),
          remove(`repere.${i}.retirer`, `le repère ${i + 1}`, () => look.targets.splice(i, 1), 'repere.ajouter'),
          amount(`repere.${i}.valeur`, 'Valeur du repère', target.text, (value) => { target.text = value; }, { about: ` ${i + 1}`, placeholder: '100' })))),
        (marked || (trends && plotted)) && look.targets.length < LIMITS.targets ? act('repere.ajouter', 'Tracer un repère', () => look.targets.push({ label: '', text: '' }), `repere.${look.targets.length}.nom`) : null),
    ].filter(Boolean));
    offerMarks(marked);
  }

  // ——— En-tête : nom, enregistrement, partage ———

  const notice = h('p', { class: 'error', role: 'alert' });
  const title = canWrite
    ? h('input', { class: 'field insight-name', name: 'nom', value: name, maxlength: 100, autocomplete: 'off', 'aria-label': `Nom de ${words.the}`, oninput: (event) => { name = event.target.value; drawActions(); } })
    : h('h2', { class: 'insight-name', text: name });
  const actions = h('div', { class: 'insight-actions' });
  heading.append(title, actions, notice);

  /** Une analyse changée l'est partout où elle se montre. */
  const it = words.e ? 'la' : 'le';
  const stored = ({ dashboards }) => `Enregistré${words.e}${dashboards ? `, aussi dans ${dashboards > 1 ? `les ${dashboards} tableaux qui ${it} montrent` : `le tableau qui ${it} montre`}` : ''}`;

  async function save(copy) {
    await typedDates();
    const { query, missing } = state();
    if (!query || missing.length) {
      open = true;
      redraw();
      drawActions();
      notice.textContent = fr(`À compléter avant d’enregistrer : ${[...new Set(missing)].join(' ; ')}.`);
      return;
    }
    const own = name.trim() || (proposed(query, goals) ?? words.fresh);
    const update = saved && !copy;
    // Seul ce qui a changé ici part : l'analyse a pu être modifiée ailleurs entre-temps.
    const change = update ? { ...(own !== saved.name ? { name: own } : {}), ...(JSON.stringify(query) !== reference ? { query } : {}) }
      : { name: copy && own === saved?.name ? `${cut(own, 92)} (copie)` : own, query };
    const pressed = document.activeElement?.getAttribute('name');
    notice.textContent = '';
    // Un réglage changé pendant l'envoi serait perdu.
    heading.inert = grid.inert = true;
    try {
      const done = await api(`${root}/insights${update ? `/${saved.id}` : ''}`, { method: update ? 'PATCH' : 'POST', body: change });
      if (ctx.stale()) return;
      // L'adresse courte remplace celle qui portait la définition : elle reste juste quand l'analyse change.
      history.replaceState(null, '', ctx.href({ id: done.id, def: null }));
      lastField = null;
      // Le serveur a réécrit la définition, ou quelqu'un d'autre l'a changée depuis : l'éditeur repart d'elle.
      if (canonical(done.query) !== JSON.stringify(query)) {
        const elsewhere = update && !change.query;
        return editor(ctx, body, { draft: draftOf(done.query), saved: done, goals, access, exempt, words, only, focus: 'modifier', after: {
          told: elsewhere ? `Enregistré${words.e}, avec les réglages changés entre-temps` : stored(done), open, advanced: settings.querySelector('.advanced')?.open,
        } });
      }
      [saved, reference, name, told] = [done, canonical(done.query), done.name, stored(done)];
      title.value = name;
      drawActions();
      live.textContent = `${words.one} enregistré${words.e}.`;
    } catch (error) {
      if (error.status === 401) return ctx.fail(body)(error);
      notice.textContent = error.message;
    } finally {
      heading.inert = grid.inert = false;
      if (!ctx.stale() && pressed && document.activeElement === document.body) (heading.querySelector(`[name="${pressed}"]`) ?? heading.querySelector('[name="modifier"]'))?.focus();
    }
  }

  /** Une phrase courte, à la place de la précédente. */
  function mention(text) {
    actions.querySelector('.told')?.remove();
    actions.prepend(h('span', { class: 'told', text }));
    live.textContent = text;
  }

  function drawActions() {
    const { query } = state();
    const changed = dirty(query);
    if (canWrite) title.placeholder = proposed(query, goals) ?? words.fresh; else if (!saved) title.textContent = proposed(query, goals) ?? words.fresh;
    const held = actions.contains(document.activeElement) ? document.activeElement.getAttribute('name') : null;
    const button = (key, text, onclick, attrs = {}) => h('button', { class: 'btn quiet', type: 'button', name: key, text, onclick, ...attrs });
    actions.replaceChildren(...[
      told && !changed ? h('span', { class: 'told', text: told }) : null,
      canWrite && changed ? button('enregistrer', 'Enregistrer', () => save(false), { class: 'btn' }) : null,
      canWrite && saved && changed ? button('copie', 'Enregistrer une copie', () => save(true)) : null,
      saved && changed ? h('a', { class: 'btn quiet', href: ctx.href({ id: saved.id, def: null }), text: 'Annuler les changements', onclick: (event) => {
        // L'adresse peut déjà être celle-là, quand seul le nom a changé.
        event.preventDefault();
        history.pushState(null, '', ctx.href({ id: saved.id, def: null }));
        editor(ctx, body, { draft: draftOf(saved.query), saved, goals, access, exempt, words, only, focus: 'modifier' });
      } }) : null,
      button('modifier', open ? 'Masquer les réglages' : 'Modifier', () => { open = !open; redraw(open ? null : 'modifier'); drawActions(); if (open) settings.querySelector('select, input')?.focus(); }, { 'aria-expanded': String(open), 'aria-controls': 'reglages' }),
      menu('Plus', 'Autres actions pour cette analyse', () => {
        const view = answer ? shownView() : null;
        const file = fileName(name.trim() || titleOf(source, goals)) || 'analyse';
        return [
          entry('Copier le lien', async () => {
            if (location.href.length > LONG_LINK) { notice.textContent = canWrite ? `Cette adresse est trop longue pour certaines messageries : enregistrez ${words.the}, son lien sera court.` : 'Cette adresse est longue : une messagerie peut la couper.'; }
            try { await navigator.clipboard.writeText(location.href); mention('Lien copié'); } catch { mention('Copiez l’adresse de la page'); }
          }, { name: 'lien' }),
          access.canShare && saved && !changed ? entry('Partager…', () => shareDialog({ root, what: { insight_id: saved.id }, name: saved.name, exempt }), { name: 'partager' }) : null,
          view && !emptiness(view) && (view.look.chart !== 'table' || view.retention) ? entry('Télécharger l’image (PNG)', async () => {
            try { await saveImage(view, { name: name.trim() || titleOf(source, goals), site: ctx.project.name, file, geoip: ctx.geoip }); } catch (error) { notice.textContent = error.message; }
          }, { name: 'image' }) : null,
          view ? entry('Télécharger (CSV)', () => download(`${file}.csv`, csvOf(view)), { name: 'csv' }) : null,
          canWrite && saved && !changed ? entry('Ajouter à un tableau…', () => addToBoard(access, ctx.project, saved, (board) => {
            saved = { ...saved, dashboards: saved.dashboards + 1 };
            notice.replaceChildren();
            told = '';
            drawActions();
            actions.prepend(h('span', { class: 'told' }, `Ajouté${words.e} à `, h('a', { href: `#p/${board.project_id}/tableaux?id=${board.id}`, text: board.name })));
            live.textContent = `Ajouté${words.e} à ${board.name}.`;
          }), { name: 'tableau' }) : null,
          canWrite && saved ? entry('Supprimer…', async () => {
            const shown = saved.dashboards ? ` ${count(saved.dashboards, `tableau de bord ${it} montre : sa tuile restera vide`, `tableaux de bord ${it} montrent : leur tuile restera vide`)}.` : '';
            if (!confirm(fr(`Supprimer ${words.the} « ${saved.name} » ?${shown}`))) return;
            try { await api(`${root}/insights/${saved.id}`, { method: 'DELETE' }); location.hash = ctx.href({ id: null, def: null }); } catch (error) { notice.textContent = error.message; }
          }, { name: 'supprimer', class: 'danger' }) : null,
        ];
      }, { name: 'plus' }),
    ].filter(Boolean));
    if (held) (actions.querySelector(`[name="${held}"]`) ?? actions.querySelector('[name="modifier"]')).focus();
  }

  const loaded = Promise.all([known.types().then((list) => { types = list; }), ...['event', 'person', 'cohort', 'group'].map((on) => known.properties(on).then((list) => { properties[on] = list; }))]).then(() => {
    if (!ctx.stale() && open && !exempt) redraw();
  });
  drawControls();
  drawSettings();
  drawActions();
  const { query, missing } = state();
  drawTodo(query, missing);
  outcome.replaceChildren(h('p', { class: 'empty', text: 'Calcul…' }));
  if (focus) body.querySelector(`[name="${focus}"]`)?.focus();
  compute();
}
