// Champs des éditeurs : choix, saisies, nombres, listes de valeurs, et les conditions sur une propriété. L'éditeur
// d'analyses et les tableaux de bord s'en servent. Chaque champ porte un nom : c'est lui qui garde le clavier quand
// les réglages se redessinent.

import { propertyName } from './answer.js';
import { DATE_OPS, NUMBER_OPS, PRESENCE_OPS, TEXT_OPS, kindOf, listing, plainNumber } from './definition.js';
import { CHANNELS, DEVICES, countries, groupKey, nameCohorts, nameGroupTypes } from './labels.js';
import { api, h } from './ui.js';

/** Valeurs d'une comparaison, au plus. */
const MOST_VALUES = 20;
const PAGE_KEYS = ['path', 'host', 'title'];
/** Qui en est, et les autres. */
const MEMBERS = [['in', 'en font partie'], ['out', 'n’en font pas partie']];
export const SESSION_KEYS = ['channel', 'referrer', 'utm_source', 'utm_medium', 'utm_campaign', 'device', 'browser', 'os', 'lang', 'country', 'region', 'city', 'entry', 'exit'];

/** Les cohortes du site ; leurs noms servent ensuite partout où une définition en cite une. */
export const cohortsOf = (root) => api(`${root}/cohorts`).then(({ cohorts }) => { nameCohorts(cohorts); return cohorts; });
/** Les types de groupes du site ; leurs noms servent ensuite de même. */
export const groupTypesOf = (root) => api(`${root}/groups/types`).then(({ types }) => { nameGroupTypes(types); return types; });
/** Lit les noms des cohortes et des types de groupes que citent ces définitions, s'il y en a : l'écran les montre par leur nom. */
export async function nameCited(root, ...definitions) {
  const text = JSON.stringify(definitions);
  await Promise.all([
    text.includes('"on":"cohort"') ? cohortsOf(root).catch(() => {}) : null,
    /"on":"group"|"group":"/.test(text) ? groupTypesOf(root).catch(() => {}) : null,
  ]);
}

/** De même pour les analyses d'un tableau, qui peuvent venir de plusieurs sites. */
export function nameShown(insights) {
  const sites = new Map();
  for (const one of insights) if (one.query) sites.set(one.project_id, [...(sites.get(one.project_id) ?? []), one.query]);
  return Promise.all([...sites].map(([site, queries]) => nameCited(`/api/v1/projects/${site}`, ...queries)));
}

/** Ce que le site a envoyé, demandé une fois et au besoin. Une liste qui échoue est vide : la saisie reste libre. */
export function catalogue({ root, project }) {
  const kept = new Map();
  const once = (path, read) => () => {
    if (!kept.has(path)) kept.set(path, api(`${root}/${path}`).then(read).catch(() => []));
    return kept.get(path);
  };
  let gathered = null;
  const cohorts = () => { gathered ??= cohortsOf(root).then((list) => list.map(({ id, name }) => ({ key: String(id), name }))).catch(() => []); return gathered; };
  let typed = null;
  const types = () => { typed ??= (project.exempt_mode ? Promise.resolve([]) : groupTypesOf(root)).catch(() => []); return typed; };
  /** Ce qu'on sait des groupes, type par type : leur nom, leur clé, puis leurs propriétés. */
  let joined = null;
  const ofGroups = () => { joined ??= readGroups(); return joined; };
  const readGroups = async () => (await Promise.all((await types()).map(async ({ key }) => {
    const own = await api(`${root}/insights/catalog/properties?on=group&group=${encodeURIComponent(key)}`).then((data) => data.properties, () => []);
    // « name » se lit déjà sous « nom », qui vaut la clé pour un groupe qui n'en a pas.
    return [{ key: '$name' }, { key: '$key' }, ...own.filter((one) => one.key !== 'name')].map((one) => ({ ...one, key: `${key}:${one.key}` }));
  }))).flat();
  const recent = { to: new Date().toISOString().slice(0, 10), from: new Date(Date.now() - 90 * 86_400_000).toISOString().slice(0, 10) };
  return {
    types,
    pages: once(`stats/breakdown?dim=page&limit=100&from=${recent.from}&to=${recent.to}`, (data) => data.rows.map((row) => row.label)),
    events: once('insights/catalog/events', (data) => data.events.map((event) => event.name)),
    properties: (on) => (project.exempt_mode ? Promise.resolve([]) : on === 'cohort' ? cohorts() : on === 'group' ? ofGroups() : once(`insights/catalog/properties?on=${on}`, (data) => data.properties)()),
    values: (on, key) => once(`insights/catalog/values?on=${on}&key=${encodeURIComponent(key)}`, (data) => data.values.map((one) => one.value).filter(Boolean))(),
  };
}

/** Les comparaisons qu'une propriété permet, en groupes, et ses valeurs quand elles sont connues d'avance. */
function opsOf(one) {
  const listed = one.on === 'session' ? { channel: () => Object.entries(CHANNELS), device: () => Object.entries(DEVICES), country: countries }[one.key]?.() : null;
  if (listed) return { listed, ops: [['Texte', TEXT_OPS.slice(0, 2)], ...(one.key === 'country' ? [['Présence', PRESENCE_OPS]] : [])] };
  const free = ['event', 'person'].includes(one.on) || (one.on === 'group' && !groupKey(one.key).property.startsWith('$'));
  return { listed: null, ops: [['Texte', TEXT_OPS], ...(free ? [['Nombre', NUMBER_OPS], ['Date', DATE_OPS]] : []), ['Présence', PRESENCE_OPS]] };
}

/** Fait `run` une fois fini le clic ou le toucher en cours, s'il y en a un. */
let pointing = false;
for (const [event, down] of [['pointerdown', true], ['pointerup', false], ['pointercancel', false]]) window.addEventListener(event, () => { pointing = down; }, true);
const released = (run) => (pointing ? window.addEventListener('pointerup', () => { setTimeout(run); }, { once: true }) : setTimeout(run));

let numbered = 0;
/** Listes de suggestions, une par propriété, partagées par tous les champs qui la lisent et rangées dans `place`. */
export function suggestions(place) {
  const datalists = new Map();
  return (key, load, label = null) => {
    if (!datalists.has(key)) {
      const list = h('datalist', { id: `choix-${numbered += 1}` });
      datalists.set(key, list);
      place.append(list);
      load().then((values) => list.replaceChildren(...values.map((value) => h('option', { value, label: label?.(value) }))));
    }
    return datalists.get(key).id;
  };
}

/** Champs d'un éditeur. `touched(nom, { typed, shape, focus, gesture })` : ce qu'il fait d'un changement ; `typed`, la
 *  saisie continue ; `shape`, les réglages changent de forme ; `focus`, le champ où remettre le clavier ; `gesture`, un
 *  bouton pressé, dont chaque fois compte. */
export function formFields(touched) {
  const options = (choices, value) => choices.map(([key, label]) => (Array.isArray(label)
    ? h('optgroup', { label: key }, options(label, value)) : h('option', { value: key, text: label, selected: String(key) === String(value) })));
  /** Liste de choix. `about` précise, pour un lecteur d'écran, de quelle série ou condition elle parle. */
  const pick = (field, label, choices, value, set, { about = '', shape = true, bare = false } = {}) => {
    const control = h('select', { class: 'field', name: field, 'aria-label': about || bare ? `${label}${about}` : null, onchange: (event) => { set(event.target.value); touched(field, { shape }); } }, options(choices, value));
    return bare ? control : h('label', { class: 'setting' }, h('span', { text: label }), control);
  };
  const type = (field, label, value, set, { about = '', bare = false, ...attrs } = {}) => {
    const control = h('input', { class: 'field', name: field, value, autocomplete: 'off', spellcheck: 'false', 'aria-label': about || bare ? `${label}${about}` : null, ...attrs, oninput: (event) => { set(event.target.value); touched(field, { typed: true }); } });
    return bare ? control : h('label', { class: 'setting' }, h('span', { text: label }), control);
  };
  /** Un nombre à saisir. Illisible, il le dit sous son champ : la condition ou le repère attendent, sans rien effacer. */
  const amount = (field, label, value, set, attrs = {}) => {
    const wrong = h('p', { class: 'wrong', id: `erreur-${field}`, text: 'Écrivez un nombre, par exemple 1200,50.' });
    const judge = () => {
      const bad = control.value.trim() !== '' && plainNumber(control.value) === null;
      wrong.hidden = !bad;
      if (bad) { control.setAttribute('aria-invalid', 'true'); control.setAttribute('aria-describedby', wrong.id); } else { control.removeAttribute('aria-invalid'); control.removeAttribute('aria-describedby'); }
    };
    const control = type(field, label, value, set, { bare: true, inputmode: 'decimal', maxlength: 40, ...attrs });
    // Pendant la saisie, un signe moins seul n'est pas encore une faute ; corrigé, le nombre n'en est plus une. Le
    // message pousse ce qui suit : il attend la fin du clic qui a fait quitter le champ, ou le clic se perdrait.
    control.addEventListener('change', () => released(judge));
    control.addEventListener('input', () => { if (!wrong.hidden) judge(); });
    judge();
    return h('div', { class: 'amount' }, control, wrong);
  };
  const act = (field, text, run, focus, attrs = {}) => h('button', { class: 'link', type: 'button', name: field, text, onclick: () => { run(); touched(field, { shape: true, focus, gesture: true }); }, ...attrs });
  const remove = (field, about, run, focus) => act(field, 'Retirer', run, focus, { 'aria-label': `Retirer ${about}` });

  /** Une ou plusieurs valeurs, l'une ou l'autre. `most` : leur nombre, au plus ; `extra` : une ligne de plus. */
  function several(field, values, input, { about, most = MOST_VALUES, extra = null }) {
    // Le bouton paraît dès que la dernière valeur est saisie : un champ vide de plus n'aiderait à rien.
    const more = act(`${field}.ajouter`, 'Ou…', () => values.push(''), `${field}.${values.length}`, { 'aria-label': `Ajouter une valeur${about}` });
    const settle = () => { more.hidden = values.length >= most || !values.every(Boolean); };
    settle();
    return h('div', { class: 'several' },
      values.map((value, i) => h('div', { class: 'one' }, input(`${field}.${i}`, value, (next) => { values[i] = next; settle(); }),
        values.length > 1 ? remove(`${field}.${i}.retirer`, `la valeur ${i + 1}${about}`, () => values.splice(i, 1), `${field}.0`) : null)),
      extra, more);
  }

  return { touched, pick, type, amount, act, remove, several };
}

/** Ce que vise une série, une étape ou une règle : son type, puis la page, les événements ou l'objectif. `targets` : les types
 *  offerts ; `choose(type)` : ce que change un autre ; `most` : événements au plus. */
export function targetFields({ pick, type, several }, { known, suggest, goals }, one, { at, about, targets, label, most = MOST_VALUES, choose = (value) => { one.what = value; } }) {
  const goalChoices = [['', goals.length ? 'Choisir…' : 'Aucun objectif sur ce site'], ...goals.map((goal) => [goal.id, goal.name])];
  if (one.goal && !goals.some((goal) => String(goal.id) === one.goal)) goalChoices.push([one.goal, 'Objectif supprimé']);
  return [
    pick(`${at}.quoi`, label, targets, one.what, choose, { about }),
    one.what === 'page' ? type(`${at}.page`, 'Page', one.page, (value) => { one.page = value.trim(); }, { about, placeholder: '/contact…', list: suggest('pages', known.pages), inputmode: 'url', maxlength: 1024 }) : null,
    one.what === 'event' ? h('div', { class: 'setting' }, h('span', { text: 'Événement' }), several(`${at}.evenement`, one.events, (field, value, set) => type(field, 'Événement', value, set, {
      about, bare: true, placeholder: 'Nom de l’événement…', maxlength: 200, list: suggest('events', known.events, (event) => (event === '$pageview' ? 'Page vue' : null)),
    }), { about, most })) : null,
    one.what === 'goal' ? pick(`${at}.objectif`, 'Objectif', goalChoices, one.goal, (value) => { one.goal = value; }, { about }) : null,
  ];
}

/** Conditions sur une propriété. `known` : le catalogue du site ; `suggest` : ses listes ([`suggestions`]) ;
 *  `properties` : propriétés connues des événements et des personnes, et cohortes, remplies quand le catalogue arrive ;
 *  `only` : ce sur quoi elles peuvent porter. */
export function conditionFields({ touched, pick, type, amount, remove, several }, { known, suggest, properties, only = ['session', 'page', 'event', 'person', 'cohort', 'group'] }) {
  function propertyChoices(current) {
    const encode = (on, key) => `${on}:${key}`;
    const group = (on, keys) => keys.map((key) => [encode(on, key), propertyName({ on, key })]);
    const own = (on) => {
      const keys = properties[on].map((one) => one.key);
      if (current?.on === on && current.key && !keys.includes(current.key)) keys.unshift(current.key);
      return [...group(on, keys), [encode(on, ''), on === 'event' ? 'Autre propriété d’événement…' : 'Autre propriété de personne…']];
    };
    const gathered = () => {
      const list = (properties.cohort ?? []).map((one) => [encode('cohort', one.key), one.name]);
      // Supprimée, ou d'un site que l'on ne voit pas : elle garde sa place, et l'analyse dit pourquoi elle ne répond pas.
      if (current?.on === 'cohort' && !list.some(([key]) => key === encode('cohort', current.key))) list.unshift([encode('cohort', current.key), properties.cohort ? 'Cohorte supprimée' : propertyName(current)]);
      return list;
    };
    const joined = () => {
      const list = (properties.group ?? []).map((one) => one.key);
      if (current?.on === 'group' && current.key && !list.includes(current.key)) list.unshift(current.key);
      return group('group', list);
    };
    const groups = { session: ['Visite', group('session', SESSION_KEYS)], page: ['Page', group('page', PAGE_KEYS)], event: ['Événement', own('event')], person: ['Personne', own('person')], cohort: ['Cohorte', gathered()], group: ['Groupe', joined()] };
    const choices = only.map((on) => groups[on]).filter(([, list]) => list.length);
    return choices.length > 1 ? choices : choices[0][1];
  }
  /** Change la propriété ou la comparaison d'une condition. Chaque flèche du clavier choisit : traverser la liste ne
   *  doit rien effacer, et revenir sur ses pas rend ce qui était saisi. */
  function turn(one, next) {
    one.shelf ??= new Map();
    // Une propriété dont on tape le nom a une seule place, quel que soit ce nom.
    const what = () => `${one.on}:${one.free ? '' : one.key}`;
    const at = () => `${what()}:${kindOf(one.op)}`;
    const subject = what();
    one.shelf.set(at(), { values: one.values, unset: one.unset }).set(subject, { op: one.op, key: one.key });
    next();
    const now = what();
    if (now !== subject) {
      const left = one.shelf.get(now);
      if (left) Object.assign(one, left);
      const { ops } = opsOf(one);
      if (!ops.some(([, group]) => group.some(([op]) => op === one.op))) one.op = 'is';
    }
    const kept = one.shelf.get(at());
    // Un nombre écrit pour « est » vaut aussi pour « est plus grand que ».
    const same = now === subject && kindOf(one.op) === 'number' && plainNumber(one.values[0] ?? '') !== null ? [one.values[0]] : [''];
    [one.values, one.unset] = [kept?.values ?? same, kept?.unset];
    if (one.on === 'cohort') Object.assign(one, { op: 'is', values: [one.values[0] === 'out' ? 'out' : 'in'], unset: false });
    while (one.values.length < (one.op === 'between' ? 2 : 1)) one.values.push('');
  }

  /** Choix d'une propriété, et son nom à taper quand le catalogue ne la connaît pas. */
  function property(field, label, one, about) {
    const set = (value) => { const at = value.indexOf(':'); Object.assign(one, { on: value.slice(0, at), key: value.slice(at + 1), free: at === value.length - 1 }); };
    return [
      pick(field, label, propertyChoices(one), one.free ? `${one.on}:` : `${one.on}:${one.key}`, (value) => ('op' in one ? turn(one, () => set(value)) : set(value)), { about, bare: true }),
      one.free ? type(`${field}.nom`, 'Nom de la propriété', one.key, (value) => { one.key = value; }, { about, bare: true, placeholder: 'Nom exact…', maxlength: 200 }) : null,
    ];
  }

  /** `back` : le champ où va le clavier quand on la retire ; null, elle ne se retire pas. */
  function condition(field, list, i, about, back) {
    const one = list[i];
    const which = `, condition ${i + 1}${about}`;
    const { listed, ops } = opsOf(one);
    const kind = kindOf(one.op);
    const value = (name_, current, set) => {
      if (listed) return pick(name_, 'Valeur', [['', 'Choisir…'], ...listed], current, set, { about: which, bare: true });
      if (kind === 'date') return h('input', { class: 'field', type: 'date', name: name_, value: current, 'aria-label': `Date${which}`, onchange: (event) => { set(event.target.value); touched(name_); } });
      if (kind === 'number') return amount(name_, 'Valeur', current, set, { about: which, placeholder: '0' });
      const hint = one.key && !['matches', 'not_matches'].includes(one.op) ? suggest(`${one.on}:${one.key}`, () => known.values(one.on, one.key)) : null;
      return type(name_, 'Valeur', current, set, { about: which, bare: true, list: hint, maxlength: 1000, placeholder: 'Valeur…' });
    };
    const values = `${field}.${i}.valeur`;
    const [subject, named] = property(`${field}.${i}.quoi`, 'Propriété', one, which);
    const unset = one.unset ? h('div', { class: 'one' }, h('span', { text: 'ou (non renseigné)' }), remove(`${values}.vide.retirer`, `« non renseigné »${which}`, () => { one.unset = false; }, `${values}.0`)) : null;
    const drop = back === null ? null : remove(`${field}.${i}.retirer`, `la condition ${i + 1}${about}`, () => list.splice(i, 1), back);
    if (one.on === 'cohort') return h('li', { class: 'condition' }, subject, drop, pick(values, 'Les personnes qui', MEMBERS, one.values[0], (next) => { one.values = [next]; }, { about: which, bare: true }));
    return h('li', { class: 'condition' }, subject, drop, named,
      pick(`${field}.${i}.op`, 'Comparaison', ops.length > 1 ? ops : ops[0][1], one.op, (op) => turn(one, () => { one.op = op; }), { about: which, bare: true }),
      kind === 'none' ? null : listing(one.op) ? several(values, one.values, value, { about: which, extra: unset })
        : h('div', { class: 'several' }, one.values.slice(0, one.op === 'between' ? 2 : 1).flatMap((current, n) => [n ? h('span', { text: 'et' }) : null, value(`${values}.${n}`, current, (next) => { one.values[n] = next; })])));
  }

  return { property, condition };
}
