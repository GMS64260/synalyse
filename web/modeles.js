// Modèles de tableaux de bord : ce qu'un site peut montrer sans rien régler. Rien ici ne touche à la page.

import { LETTERS } from './definition.js';
import { count, cut } from './ui.js';

/** Sites d'un même tableau, au plus : au-delà, il ne se lit plus d'un coup d'œil. */
const SITES = 24;
const sized = (text, most = 100) => (text.length > most ? `${cut(text, most - 1)}…` : text);

/** Entonnoirs que le site peut montrer, d'après ses pages, ses événements et ses objectifs : [titre, ce qu'il montre,
 *  définition]. Une vitrine mène à sa page de contact, une boutique du panier à la commande, une application à
 *  l'inscription. */
export function funnelsFor({ pages, events, goals, exempt }) {
  const funnel = (...steps) => ({ kind: 'funnel', series: steps.map((step, i) => ({ id: LETTERS[i], ...step })), period: '90d' });
  const [home, any] = [{ page: '/' }, { events: ['$pageview'] }];
  // « orderCompleted » se lit « order Completed ».
  const event = (pattern) => events.find((name) => !name.startsWith('$') && pattern.test(name.replace(/(\p{Ll})(?=\p{Lu})/gu, '$1 ')));
  const page = (pattern) => pages.find((path) => path !== '/' && pattern.test(path));
  const [cart, order] = [event(/panier|add.?to.?cart|(?<![a-z])cart(?![a-z])/i), event(/commande|achat|paiement|(?<![a-z])orders?(?![a-z])|purchase|payment/i)];
  const joined = event(/inscription|compte cr|sign.?up|register/i);
  const contact = page(/contact|devis|rendez-vous|reserv/i);
  const second = pages.find((path) => path !== '/' && path !== contact);
  const start = pages.includes('/') ? home : any;
  const goal = goals.find((one) => !exempt || one.kind !== 'page_prefix');
  return [
    cart && order && cart !== order ? ['Du panier à la commande', `Où l’on s’arrête entre « ${cart} » et « ${order} ».`, funnel(start, { events: [cart] }, { events: [order] })] : null,
    joined ? ['De l’arrivée à l’inscription', `La part des visites qui vont jusqu’à « ${joined} ».`, funnel(any, { events: [joined] })] : null,
    goal ? [`Jusqu’à « ${goal.name} »`, 'La part des visites qui atteignent cet objectif, et en combien de temps.', funnel(any, { goal: goal.id })] : null,
    contact ? ['De l’accueil à la prise de contact', `Où l’on s’arrête avant ${contact}.`, funnel(start, ...(second ? [{ page: second }] : []), { page: contact })]
      : second && pages.includes('/') ? [`De l’accueil à ${sized(second, 40)}`, 'Deux pages à changer d’un clic, et d’autres à ajouter.', funnel(home, { page: second })] : null,
  ].filter(Boolean);
}

/** Parcours que le site peut montrer : [titre, ce qu'il montre, définition]. */
export function pathsFor({ pages, events, goals, exempt }) {
  const paths = (more = {}) => ({ kind: 'paths', ...more, period: '30d' });
  const own = events.some((name) => !name.startsWith('$'));
  const contact = pages.find((path) => path !== '/' && /contact|devis|rendez-vous|reserv/i.test(path));
  const other = pages.find((path) => path !== '/' && path !== contact);
  // Un objectif se vise par ce qui le déclenche.
  const aims = goals.filter((goal) => (exempt ? ['page'] : ['page', 'page_prefix', 'event']).includes(goal.kind)).slice(0, 2).map((goal) => [goal, goal.kind === 'event' ? { event: goal.value } : { page: goal.kind === 'page_prefix' ? `${goal.value}*` : goal.value }]);
  return [
    pages.length ? ['Depuis l’arrivée sur le site', 'La première page vue, puis où l’on va, étape par étape.', paths()] : null,
    ...aims.map(([goal, end]) => [`Ce qui mène à « ${goal.name} »`, 'Le chemin des visites qui atteignent cet objectif, en remontant.', paths({ ...(end.event ? { through: 'all' } : {}), end })]),
    contact ? [`Ce qui mène à ${sized(contact, 40)}`, 'Les pages vues juste avant.', paths({ end: { page: contact } })] : null,
    other ? [`Après ${sized(other, 40)}`, 'Où l’on va en quittant cette page, à changer d’un clic.', paths({ start: { page: other } })] : null,
    own && !exempt ? ['Les événements, l’un après l’autre', 'Ce que l’on fait, dans quel ordre, sans les pages vues.', paths({ through: 'events' })] : null,
  ].filter(Boolean);
}

/** Rétentions que le site peut montrer : [titre, ce qu'elle montre, définition]. */
export function retentionsFor({ events, goals }) {
  const retention = (series, more) => ({ kind: 'retention', series: series.map((one, i) => ({ id: LETTERS[i], ...one })), start: 'first_ever', ...more });
  const event = (pattern) => events.find((name) => !name.startsWith('$') && pattern.test(name));
  const [order, joined] = [event(/commande|achat|paiement|order|purchase|payment/i), event(/inscription|compte cr|sign.?up|register/i)];
  const [weekly, monthly] = [{ interval: 'week', period: '90d' }, { interval: 'month', period: '12m' }];
  return [
    ['Qui revient, semaine après semaine', 'La part des nouveaux venus de chaque semaine qui reviennent ensuite.', retention([{}], weekly)],
    ['Qui revient le lendemain', 'La même chose jour par jour, sur deux semaines.', retention([{}], { interval: 'day', period: '30d' })],
    order ? ['Qui rachète, mois après mois', `La part de ceux qui refont « ${order} » après leur première fois.`, retention([{ events: [order] }, { events: [order] }], monthly)] : null,
    joined ? ['Après l’inscription', `La part de ceux qui reviennent après « ${joined} ».`, retention([{ events: [joined] }], weekly)] : null,
    goals.length ? [`Après « ${goals[0].name} »`, 'La part de ceux qui reviennent après avoir atteint cet objectif.', retention([{ goal: goals[0].id }], weekly)] : null,
    ['Par canal d’arrivée', 'D’où viennent ceux qui restent.', retention([{}], { ...weekly, breakdown: { by: [{ on: 'session', key: 'channel' }], limit: 5 } })],
  ].filter(Boolean);
}

/** Modèles : [titre, ce qu'il montre, tableau prêt à créer]. Ils ne proposent que ce que le site peut montrer. */
export function modelsOf(project, goals, { sites = [], writes = () => false, org = '' } = {}) {
  const exempt = project.exempt_mode;
  const one = (series, more = {}) => ({ kind: 'trends', series: [{ id: 'A', ...series }], period: '30d', ...more });
  const figure = (series) => one(series, { compare: 'previous', look: { chart: 'number' } });
  const by = (key, limit, chart, series = { math: 'sessions' }, on = 'session') => one(series, { breakdown: { by: [{ on, key }], limit }, look: { chart } });
  /** `parts` : [nom, largeur, hauteur, définition, site, réglages de la tuile]. */
  const model = (name, settings, parts) => ({
    name,
    content: { settings, groups: [{ id: 'g1', tiles: parts.map(([, width, height, , , own], i) => ({ id: `t${i + 1}`, width, height, ...(own ? { own } : {}) })) }] },
    insights: parts.map(([title, , , query, site], i) => ({ tile: `t${i + 1}`, ...(site ? { project_id: site } : {}), name: sized(title), query })),
  });
  const pageviews = { events: ['$pageview'] };
  const both = { kind: 'trends', series: [{ id: 'A', math: 'sessions' }, { id: 'B', math: 'visitors' }], period: '30d', compare: 'previous' };
  const out = [['Vue d’ensemble', exempt ? 'Visites, visiteurs et pages vues, sur trente jours et sur un an.' : 'Visites, provenance, appareils et pages, sur trente jours et sur un an.', model('Vue d’ensemble', {}, [
    ['Visites', 2, 'small', figure({ math: 'sessions' })], ['Visiteurs', 2, 'small', figure({ math: 'visitors' })], ['Pages vues', 2, 'small', figure(pageviews)],
    ['Visites et visiteurs, jour par jour', 6, 'medium', { ...both, interval: 'day' }],
    ...(exempt ? [] : [
      ['Pages les plus vues', 3, 'medium', by('path', 10, 'totals', pageviews, 'page')], ['D’où viennent les visites', 3, 'medium', by('channel', 6, 'totals')],
      ['Ordinateur ou mobile', 3, 'medium', by('device', 4, 'shares')], ['Visites venues d’une campagne', 3, 'medium', { ...by('utm_campaign', 10, 'totals'), where: { groups: [{ filters: [{ on: 'session', key: 'utm_campaign', op: 'set' }] }] } }],
    ]),
    ['Visites, mois par mois', 6, 'medium', { ...one({ math: 'sessions' }), period: '12m', interval: 'month', look: { chart: 'bars' } }],
  ])]];
  const reached = goals.filter((goal) => !exempt || goal.kind !== 'page_prefix').slice(0, 6);
  if (reached.length) {
    const first = reached.slice(0, 5);
    const series = first.map((goal, i) => ({ id: LETTERS[i], goal: goal.id, math: 'sessions' }));
    const site = LETTERS[first.length];
    const monthly = { period: '12m', interval: 'month' };
    out.push(['Objectifs', reached.length > 1 ? 'Les visites qui atteignent chacun de vos objectifs, mois par mois.' : `Les visites qui atteignent « ${reached[0].name} », mois par mois.`, model('Objectifs', {}, [
      ...(exempt ? [] : [['Taux de conversion', 6, 'medium', { kind: 'trends', series: [...series, { id: site, math: 'sessions' }], ...monthly,
        formulas: first.map((goal, i) => ({ id: `F${i + 1}`, expr: `${LETTERS[i]}/${site}*100`, label: sized(goal.name) })), look: { format: 'percent' } }]]),
      ...reached.map((goal) => [goal.name, reached.length > 1 ? 3 : 6, 'medium', { ...one({ goal: goal.id, math: 'sessions' }), ...monthly, look: { chart: 'bars' } }]),
    ])]);
  }
  const mine = sites.filter(writes).slice(0, SITES);
  if (mine.length > 1) {
    const all = mine.length === sites.length;
    out.push([`Tous les sites de ${org}`, all ? `Visites et visiteurs de ${count(mine.length, 'site', 'sites')}, côte à côte.` : `Visites et visiteurs de ${count(mine.length, 'site', 'sites')} sur ${sites.length}, côte à côte.`,
      model(sized(`Tous les sites de ${org}`), {}, mine.map((site) => ['Visites et visiteurs', 3, 'medium', both, site.id]))]);
  }
  return out;
}
