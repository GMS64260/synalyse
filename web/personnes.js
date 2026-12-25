// Les personnes derrière un nombre d'une analyse : la fenêtre qui les liste, et ce qu'on y choisit (docs/analyses.md).
// Un point du graphique ou une case du tableau ne fait que remplir ces choix : au clavier, on arrive au même endroit.

import { STEP_NAMES, seriesName, valueName } from './answer.js';
import { dialog } from './dialogue.js';
import { hourChoices, rangeName, spreads } from './formes.js';
import { linkPoint, levelName, nodePoint } from './parcours.js';
import { api, count, csv, dayLabel, download, fr, h, longYear, nf, stepLabel } from './ui.js';

/** Personnes lues d'un coup, à l'écran puis pour un tableur (src/api/insights.rs en permet mille). */
const PAGE = 50;
const FILE_PAGE = 1000;
const FILE_PAGES = 20;
const known = (value) => value !== null && value !== undefined;
export const seenAt = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', year: 'numeric', hour: '2-digit', minute: '2-digit' });

/** Comment se nomme un visiteur reconnu : par l'identifiant que donne le site, sinon par la fin du sien. */
export const visitorName = (visitor) => visitor.user || `Visiteur ${visitor.id.slice(-6)}`;
/** Un nombre posé sur une fiche se lit tel quel : ni arrondi, ni espace dans une année ou un numéro de client. */
const exact = new Intl.NumberFormat('fr-FR', { maximumFractionDigits: 20, useGrouping: false });
/** La valeur d'une propriété, telle qu'elle se lit. */
export const traitValue = (value) => (typeof value === 'boolean' ? (value ? 'oui' : 'non') : typeof value === 'number' ? exact.format(value) : value || '(vide)');
export const traitText = (traits) => Object.entries(traits).map(([key, value]) => `${key} : ${traitValue(value)}`).join(', ');

/** Une personne dans une liste serrée : qui elle est, ce qu'on en sait, et où la retrouver. */
export const personLine = (ctx, person) => h('li', {},
  h('a', { href: `#p/${ctx.project.id}/utilisateurs?v=${person.id}` }, h('strong', { text: visitorName(person) }), h('span', { text: traitText(person.traits) || (person.user ? '' : 'A donné son accord') })),
  h('span', { class: 'fig', text: count(person.sessions, 'visite', 'visites') }),
  h('span', { class: 'fig', text: `Vu le ${seenAt.format(new Date(person.last_seen))}` }),
  person.recordings ? h('a', { class: 'fig', href: `#p/${ctx.project.id}/enregistrements?visiteur=${person.id}`, text: count(person.recordings, 'enregistrement', 'enregistrements') }) : null);

/** Un groupe dans une liste serrée. */
export const groupLine = (ctx, group) => h('li', {},
  h('a', { href: `#p/${ctx.project.id}/utilisateurs?vue=groupes&g=${group.id}` }, h('strong', { text: group.name }), h('span', { text: traitText(aboutGroup(group)) || (group.name === group.key ? '' : group.key) })),
  h('span', { class: 'fig', text: `Vu le ${seenAt.format(new Date(group.last_seen))}` }));
/** Ce qu'on sait d'un groupe, en plus de son nom. */
export const aboutGroup = ({ traits: { name, ...rest } }) => rest;

const WHOLE = ['', 'Toute la période'];
const steps = ({ answer }, starts = answer.axis) => starts.map((start) => [start, stepLabel(start, answer.interval).long]);

/** Les choix qu'offre cette réponse : [nom, libellé, options, valeur de départ]. Le nom est celui d'un champ du point
 *  que lit le serveur, sauf `labels`, un rang parmi `values`, et `end`, l'issue. */
function choices(view, start) {
  if (view.paths) return pathChoices(view, start);
  const { answer, draft, goals, lines, split } = view;
  if (view.form?.week) return { list: hourChoices(view, start), values: [] };
  if (view.form?.histogram) return { list: [['at', 'Tranche', view.form.histogram.bins.map((bin) => [rangeName(bin), bin.text]), start.at ?? rangeName(view.form.histogram.bins.reduce((best, bin) => (bin.count > best.count ? bin : best)))]], values: [] };
  const values = split ? [...new Map(lines.filter((line) => !line.rest).map((line) => [line.labels.join('\0'), line.labels])).values()] : [];
  const rank = values.findIndex((labels) => labels.join('\0') === start.labels?.join('\0'));
  const value = values.length ? ['labels', 'Valeur', [['', 'Toutes les valeurs'], ...values.map((labels, i) => [String(i), valueName(labels, draft)])], rank < 0 ? '' : String(rank)] : null;
  const shown = draft.series.filter((one) => answer.kind !== 'trends' || lines.some((line) => line.id === one.id));
  const series = shown.length > 1 ? ['id', 'Série', shown.map((one) => [one.id, `${one.id}. ${seriesName(one, goals, spreads(draft) ? 'spread' : answer.kind)}`]), start.id ?? shown[0].id] : null;
  const list = {
    trends: () => [series,
      ['at', 'Date', [WHOLE, ...steps(view)], start.at ?? ''], value],
    stickiness: () => [series, ['at', 'Présence', answer.axis.map((n) => [n, count(Number(n), ...STEP_NAMES[answer.interval])]), start.at ?? answer.axis[0]]],
    lifecycle: () => [['id', 'Qui', lines.map((line) => [line.id, line.name]), start.id ?? lines[0].id], ['at', 'Date', [WHOLE, ...steps(view)], start.at ?? '']],
    funnel: () => [
      ['id', 'Étape', view.funnel.names.map((name, i) => [answer.funnel.steps[i], `${i + 1}. ${name}`]), start.id ?? answer.funnel.steps[0]],
      ['end', 'Qui', [['', 'Tous ceux qui l’ont franchie'], ['missed', 'Ceux qui s’arrêtent là']], start.missed ? 'missed' : ''],
      ['at', 'Date d’entrée', [WHOLE, ...steps(view)], start.at ?? ''], value],
    retention: () => {
      const { cohorts, done, whole, from } = view.retention;
      const full = cohorts.findLast((_, i) => whole.sizes[i] && done[i] > from) ?? cohorts.findLast((_, i) => whole.sizes[i]) ?? cohorts[0];
      return [
        ['at', 'Départ', steps(view, cohorts), start.at ?? full],
        ['step', 'Retour', [['', 'Toute la cohorte'], ...view.steps.map((step, i) => [String(from + i), step.long])], known(start.step) ? String(start.step) : ''],
        ['end', 'Qui', [['', 'Ceux qui reviennent'], ['missed', 'Ceux qui ne reviennent pas']], start.missed ? 'missed' : ''], value];
    },
  }[answer.kind]();
  return { list: list.filter(Boolean), values };
}

/** Un parcours : une de ses étapes, puis ce qui la suit. Chaque option porte le point qu'elle demande. */
function pathChoices(view, start) {
  const { paths } = view;
  const key = JSON.stringify;
  const nodes = paths.nodes.flat().filter((one) => nodePoint(paths, one));
  const chosen = start.stage ? key({ step: start.step, stage: start.stage }) : '{}';
  const places = paths.nodes.map((list, level) => [levelName(view, level), list.filter((one) => nodePoint(paths, one)).map((one) => [key(nodePoint(paths, one)), one.name])]).filter(([, list]) => list.length);
  /** Ce qui suit l'étape choisie : la suivante, ou la fin de la visite ; aligné sur l'arrivée, son début aussi. */
  const following = (at) => {
    const node = nodes.find((one) => key(nodePoint(paths, one)) === at);
    if (!node) return null;
    const ways = [...node.next, ...node.before.filter((link) => link.from === null)].map((link) => [link, linkPoint(paths, link)]).filter(([, point]) => point);
    return [['', 'Peu importe la suite'], ...ways.map(([link, point]) => [key(point), link.from === null ? 'Leur visite commence là' : link.to === null ? 'Leur visite finit là' : `Puis ${paths.nodes[link.level + 1][link.to].name}`])];
  };
  return {
    list: [['place', 'Étape', [['{}', 'Tous ces parcours'], ...places], places.some(([, list]) => list.some(([value]) => value === chosen)) ? chosen : '{}'],
      ['then', 'Ensuite', following(chosen) ?? [['', 'Peu importe la suite']], start.next || start.missed ? key(start) : '']],
    values: [], following,
  };
}

/** Le point demandé, d'après ce qui est choisi. */
function pointOf({ id, at, step, end, labels, place, then, day, hour }, values) {
  if (day) return { at: `${day}T${hour}` };
  if (place) return JSON.parse(then || place);
  return { ...(id ? { id } : {}), ...(at ? { at } : {}), ...(step ? { step: Number(step) } : {}), ...(end ? { missed: true } : {}), ...(labels ? { labels: values[Number(labels)] } : {}) };
}

const HOW = 'Une personne se reconnaît quand elle a donné son accord, ou quand elle est connectée.';
/** Combien elles sont, en une phrase ou deux. */
export function crowdText({ total, anonymous, groups, detailed_from: from }) {
  const older = from ? ` Avant le ${dayLabel(from, longYear)}, les visites ne sont plus détaillées : ceux d’alors n’y sont pas.` : '';
  if (groups) {
    const nameless = anonymous ? count(anonymous, 'groupe dont la fiche a été supprimée', 'groupes dont la fiche a été supprimée') : '';
    return `${total ? `${count(total, 'groupe', 'groupes')}${nameless ? `, et ${nameless}` : ''}.` : nameless ? `${nameless}.` : 'Aucun groupe ne compte dans ce nombre.'}${older}`;
  }
  const others = anonymous ? count(anonymous, 'visiteur anonyme', 'visiteurs anonymes') : '';
  const alone = anonymous > 1 ? 'qui ne se consultent pas un à un' : 'qui ne se consulte pas';
  const said = total ? `${count(total, 'personne reconnue', 'personnes reconnues')}${others ? `, et ${others} ${alone}` : ''}.`
    : others ? `Aucune personne reconnue ; ${others}, ${alone}. ${HOW}` : 'Personne ne compte dans ce nombre.';
  return `${said}${older}`;
}

/**
 * Ouvre la liste des personnes. `ctx` : le cadre de app.js ; `view` : la réponse à l'écran ; `query` : sa définition ;
 * `start` : le nombre d'où l'on vient, tel que le serveur le lit ; `file` : le nom du fichier pour un tableur ; `keep` : on
 * peut garder ces personnes en liste.
 */
export function peopleDialog(ctx, view, query, start = {}, { file = 'analyse', keep = false } = {}) {
  const { list, values, following } = choices(view, start);
  const url = `${ctx.root}/insights/people`;
  const body = () => ({ query, point: pointOf(Object.fromEntries(fields.map((field) => [field.name, field.disabled ? '' : field.value])), values) });
  let request = null; let cursor = null;

  const said = h('p', { class: 'crowd-said', role: 'status' });
  const rows = h('ul', { class: 'crowd' });
  const more = h('button', { class: 'link', type: 'button', hidden: true, onclick: () => load(true) });
  const save = h('button', { class: 'link', type: 'button', hidden: true, text: 'Télécharger la liste (CSV)', onclick: () => toFile() });

  async function load(next = false) {
    request?.abort();
    const mine = request = new AbortController();
    const held = document.activeElement === more;
    said.classList.add('waiting');
    if (!next) { said.textContent = 'Calcul…'; rows.replaceChildren(); cursor = null; more.hidden = save.hidden = true; }
    try {
      const found = await api(`${url}?limit=${PAGE}${next ? `&cursor=${encodeURIComponent(cursor)}` : ''}`, { method: 'POST', body: body(), signal: mine.signal });
      const from = rows.children.length;
      said.textContent = fr(crowdText(found));
      rows.append(...(found.groups ? found.groups.map((group) => groupLine(ctx, group)) : found.people.map((person) => personLine(ctx, person))));
      cursor = found.next_cursor;
      more.hidden = !cursor;
      more.textContent = `Afficher ${count(Math.min(PAGE, found.total - rows.children.length), ...(found.groups ? ['groupe', 'groupes'] : ['personne', 'personnes']))} de plus`;
      title.textContent = found.groups ? 'Les groupes derrière ce nombre' : 'Les personnes derrière ce nombre';
      save.hidden = !found.total;
      if (!next) gather.replaceChildren(...(keep && found.total && !found.groups ? [keeper()] : []));
      // Le bouton a pu disparaître : le clavier reprend à la première ligne ajoutée.
      if (held) rows.children[from]?.querySelector('a').focus();
    } catch (error) {
      if (error.name === 'AbortError') return;
      said.textContent = error.message;
    } finally { if (request === mine) { request = null; said.classList.remove('waiting'); } }
  }

  /** Garde ces personnes en liste, sous un nom : une cohorte qui ne change plus qu'à la main. */
  const gather = h('span', { class: 'gather' });
  const keeper = () => h('button', { class: 'link', type: 'button', text: 'Garder en liste…', onclick: () => {
    const asked = body();
    const name = h('input', { class: 'field', name: 'nom', maxlength: 100, autocomplete: 'off' });
    dialog('Garder ces personnes en liste', [h('p', { class: 'hint', text: 'La liste garde celles d’aujourd’hui. Elle se range dans Utilisateurs, avec les cohortes, et sert dans vos analyses.' }), h('label', {}, 'Nom de la liste', name)], { submit: 'Créer la liste', run: async () => {
      if (!name.value.trim()) { name.focus(); throw new Error('Donnez-lui un nom.'); }
      const done = await api(`${ctx.root}/cohorts`, { method: 'POST', body: { name: name.value.trim(), from: { insight: asked } } });
      return () => { const link = h('a', { href: `#p/${ctx.project.id}/utilisateurs?vue=cohortes&c=${done.id}`, text: fr(`Ouvrir la liste « ${done.name} »`) }); gather.replaceChildren(link); link.focus(); };
    } });
    name.focus();
  } });

  /** Toute la liste, page après page. */
  async function toFile() {
    if (save.getAttribute('aria-disabled')) return;
    save.setAttribute('aria-disabled', 'true');
    save.textContent = 'Préparation du fichier…';
    try {
      const people = []; let next = null; let pages = 0; let groups = false;
      const asked = body();
      do {
        const found = await api(`${url}?limit=${FILE_PAGE}${next ? `&cursor=${encodeURIComponent(next)}` : ''}`, { method: 'POST', body: asked });
        groups = Boolean(found.groups);
        people.push(...(found.groups ?? found.people)); next = found.next_cursor; pages += 1;
      } while (next && pages < FILE_PAGES);
      const keys = [...new Set(people.flatMap((person) => Object.keys(person.traits)))].sort();
      if (groups) download(`${file}-groupes.csv`, csv([['Clé', 'Nom', 'Vu la première fois', 'Vu la dernière fois', ...keys],
        ...people.map((group) => [group.key, group.name, group.first_seen, group.last_seen, ...keys.map((key) => group.traits[key] ?? null)])]));
      else download(`${file}-personnes.csv`, csv([['Identifiant', 'Première visite', 'Dernière visite', 'Visites', 'Enregistrements', ...keys],
        ...people.map((person) => [visitorName(person), person.first_seen, person.last_seen, person.sessions, person.recordings, ...keys.map((key) => person.traits[key] ?? null)])]));
      save.textContent = next ? `Télécharger la liste (les ${nf.format(people.length)} vues le plus récemment)` : 'Télécharger la liste (CSV)';
    } catch (error) { save.textContent = 'Télécharger la liste (CSV)'; said.textContent = error.message; } finally { save.removeAttribute('aria-disabled'); }
  }

  /** L'issue n'a pas toujours de sens : personne ne s'arrête à la dernière étape, et une cohorte entière n'en a pas. */
  const follow = (changed = '') => {
    const named = (name) => fields.find((field) => field.name === name);
    if (following) {
      const then = named('then');
      const found = following(named('place').value);
      if (changed === 'place') then.replaceChildren(...optionsOf(found ?? [['', '']], ''));
      then.disabled = !found || found.length < 2;
      then.closest('label').hidden = then.disabled;
      return;
    }
    const end = named('end');
    if (view.retention) {
      // Un pas qui n'a pas commencé ne dit rien de personne.
      const { cohorts, whole } = view.retention;
      const step = named('step');
      const returned = whole.returned[cohorts.indexOf(named('at').value)] ?? [];
      for (const option of step.options) option.disabled = option.value !== '' && !known(returned[Number(option.value)]);
      if (step.selectedOptions[0]?.disabled) step.value = '';
    }
    if (!end) return;
    const off = view.retention ? !named('step').value : named('id').value === view.answer.funnel.steps.at(-1);
    end.disabled = off;
    end.closest('label').hidden = off;
  };
  const optionsOf = (options, value) => options.map(([key, text]) => (Array.isArray(text) ? h('optgroup', { label: key }, optionsOf(text, value)) : h('option', { value: key, selected: key === value, text })));
  const fields = list.map(([name, , options, value]) => h('select', { class: 'field', name, onchange: () => { follow(name); load(); } }, optionsOf(options, value)));
  const settings = h('div', { class: 'crowd-choices' }, list.map(([, label], i) => h('label', { class: 'setting' }, h('span', { text: label }), fields[i])));
  const { box } = dialog('Les personnes derrière ce nombre', [settings, said, rows, h('div', { class: 'crowd-more' }, more, save, gather)]);
  box.classList.add('wide');
  const title = box.querySelector('h2');
  box.addEventListener('close', () => request?.abort());
  follow();
  load();
  return box;
}
