// Ce qui distingue ceux qui vont au bout d'un entonnoir de ceux qui s'arrêtent en chemin : la fenêtre qui le dit
// (docs/analyses.md). Le serveur ne rend que les écarts que le hasard ne donnerait pas ; ici, on les met en phrases.

import { propertyName } from './answer.js';
import { placesFrom } from './carte.js';
import { dialog } from './dialogue.js';
import { displayLabel, eventLabel } from './labels.js';
import { api, count, fr, h, nf, share } from './ui.js';

/** Écarts montrés d'un coup. */
const SHOWN = 10;
/** Visites ou personnes qu'il faut de chaque côté (src/analysis/contrast.rs). */
const FEWEST = 10;
const AMONG = [['actions', 'Ce qu’ils ont vu et fait en chemin'], ['visit', 'Leur visite : canal, appareil, campagne…'], ['person', 'Leurs propriétés'], ['event', 'Les propriétés d’un événement']];
const COMPARED = { actions: ['page ou événement comparé', 'pages et événements comparés'], visit: ['valeur comparée', 'valeurs comparées'] };

/** Le trait que porte une ligne. */
export function traitName({ on, key, value }) {
  if (on === 'page') return `Ont vu ${value}`;
  if (on === 'event') return `Ont fait « ${eventLabel(value)} »`;
  return `${propertyName({ on, key })} : ${displayLabel(on === 'session' ? key : '', value)}`;
}

/** « 62 % de ceux qui vont au bout, 13 % des autres. » */
export const contrastText = (line, { done, lost }) => `${share(line.done / done)} de ceux qui vont au bout, ${share(line.lost / lost)} des autres.`;

/** Ce qui a été comparé, ou pourquoi rien ne l'a été. */
export function comparedText({ done, lost, recent, compared, lines }, among, unit) {
  const late = recent ? ` ${count(recent, `${unit[0]} entrée`, `${unit[1]} entrées`)} trop récemment, dont le délai court encore, ${recent > 1 ? 'ne sont pas comparées' : 'n’est pas comparée'}.` : '';
  const sides = `${count(done, ...unit)} ${done > 1 ? 'vont' : 'va'} au bout, ${nf.format(lost)} ${lost > 1 ? 's’arrêtent' : 's’arrête'} en chemin`;
  if (Math.min(done, lost) < FEWEST) return `Il en faut au moins ${FEWEST} de chaque côté pour comparer : ${sides}. Choisissez une période plus longue.${late}`;
  const tried = count(compared, ...(COMPARED[among] ?? COMPARED.visit));
  return `${sides}. ${tried}${lines.length ? '' : ' : rien ne les distingue nettement'}.${late}`;
}

const bar = (part, own) => { const box = h('i', { class: own ? 'own' : null }); box.style.width = `${part ? Math.max(0.5, part * 100) : 0}%`; return h('span', { class: 'contrast-bar' }, box); };

/**
 * Ouvre la comparaison. `ctx` : le cadre de app.js ; `query` : la définition de l'entonnoir ; `unit` : ce qu'il compte, au
 * singulier et au pluriel ; `people` : on peut lire les propriétés ; `events()` : les événements du site ;
 * `split(critère)` : répartir l'entonnoir par lui.
 */
export function contrastDialog(ctx, query, { unit, people, events, split }) {
  let request = null; let answer = null; let shown = SHOWN;
  const hidden = new Set();
  const name = (line) => JSON.stringify([line.on, line.key, line.value]);
  const among = h('select', { class: 'field', name: 'comparer', onchange: () => follow() }, AMONG.filter(([key]) => people || !['person', 'event'].includes(key)).map(([value, text]) => h('option', { value, text })));
  const event = h('select', { class: 'field', name: 'evenement', onchange: () => load() });
  const which = h('label', { class: 'setting', hidden: true }, h('span', { text: 'Événement' }), event);
  const said = h('p', { class: 'crowd-said', role: 'status', tabindex: '-1' });
  const list = h('ul', { class: 'contrasts' });
  const more = h('button', { class: 'link', type: 'button', hidden: true, onclick: () => { const from = shown; shown += SHOWN; draw(); list.children[from]?.querySelector('button')?.focus(); } });
  const note = h('p', { class: 'hint', hidden: true, text: fr('Un écart montre où regarder, il ne dit pas la cause. Seuls ceux que le hasard ne donnerait pas une fois sur mille sont là.') });

  const credit = h('div', { class: 'contrast-credit' });

  /** Compare ce qui est choisi. Les événements du site ne se lisent que si l'on en veut un ; `wanted` : lequel. */
  async function follow(wanted = null) {
    which.hidden = among.value !== 'event';
    if (which.hidden) return load();
    if (!event.options.length || (wanted && ![...event.options].some((one) => one.value === wanted))) {
      const names = [...new Set([...(wanted ? [wanted] : []), ...(await events()).filter((one) => one !== '$pageview')])];
      event.replaceChildren(...names.map((one) => h('option', { value: one, text: eventLabel(one) })));
    }
    if (wanted) event.value = wanted;
    return load();
  }
  function detail(line) {
    among.value = 'event';
    among.focus();
    follow(line.value);
  }
  const about = (line) => ({ 'aria-label': fr(`Masquer : ${traitName(line)}`) });
  function row(line, i) {
    return h('li', {},
      h('div', { class: 'contrast-said' }, h('strong', { text: fr(traitName(line)) }), h('span', { text: fr(contrastText(line, answer)) })),
      h('div', { class: 'contrast-bars', 'aria-hidden': 'true' }, bar(line.done / answer.done, true), bar(line.lost / answer.lost, false)),
      h('div', { class: 'contrast-acts' },
        line.on === 'event' && people ? h('button', { class: 'link', type: 'button', text: 'Ses propriétés', 'aria-label': fr(`Comparer les propriétés de « ${eventLabel(line.value)} »`), onclick: () => detail(line) }) : null,
        ['session', 'person'].includes(line.on) ? h('button', { class: 'link', type: 'button', text: 'Répartir l’entonnoir', 'aria-label': fr(`Répartir l’entonnoir par ${propertyName(line).toLowerCase()}`), onclick: () => {
          // La fenêtre rend d'abord le clavier ; la répartition le pose ensuite sur son réglage.
          box.addEventListener('close', () => split({ on: line.on, key: line.key }), { once: true });
          box.close();
        } }) : null,
        h('button', { class: 'link', type: 'button', text: 'Masquer', ...about(line), onclick: () => { hidden.add(name(line)); draw(); (list.children[Math.min(i, list.children.length - 1)]?.querySelector('.contrast-acts button:last-child') ?? said).focus(); } })));
  }
  function draw() {
    const lines = answer.lines.filter((line) => !hidden.has(name(line)));
    list.replaceChildren(...lines.slice(0, shown).map(row));
    more.hidden = lines.length <= shown;
    more.textContent = `Afficher ${count(Math.min(lines.length - shown, SHOWN), 'écart', 'écarts')} de plus`;
    note.hidden = !lines.length;
    credit.replaceChildren(...[lines.some((line) => line.on === 'session' && ['country', 'region', 'city'].includes(line.key)) ? placesFrom(ctx.geoip) : null].filter(Boolean));
  }
  async function load() {
    request?.abort();
    const mine = request = new AbortController();
    const asked = among.value;
    said.textContent = 'Calcul…';
    said.classList.add('waiting');
    list.replaceChildren();
    credit.replaceChildren();
    more.hidden = note.hidden = true;
    shown = SHOWN;
    if (asked === 'event' && !event.value) { said.classList.remove('waiting'); said.textContent = 'Ce site n’a encore envoyé aucun événement.'; return; }
    try {
      answer = await api(`${ctx.root}/insights/contrast`, { method: 'POST', body: { query, among: asked, ...(asked === 'event' ? { event: event.value } : {}) }, signal: mine.signal });
      said.textContent = fr(comparedText(answer, asked, unit));
      draw();
    } catch (error) {
      if (error.name === 'AbortError') return;
      said.textContent = error.message;
    } finally { if (request === mine) { request = null; said.classList.remove('waiting'); } }
  }
  const { box } = dialog('Qu’est-ce qui distingue ceux qui vont au bout ?', [h('div', { class: 'crowd-choices' }, h('label', { class: 'setting' }, h('span', { text: 'Comparer' }), among), which), said, list, more, note, credit]);
  box.classList.add('wide');
  box.addEventListener('close', () => request?.abort());
  load();
  return box;
}
