// Mettre une tuile dans un tableau de bord, depuis un autre tableau ou depuis une analyse.

import { dialog } from './dialogue.js';
import { api, h } from './ui.js';

export const LIMITS = { tiles: 50, groups: 20, filters: 10, undo: 20 };
/** Nouvel identifiant de tuile ou de groupe. */
export const fresh = (kind) => `${kind}-${crypto.getRandomValues(new Uint32Array(1))[0].toString(36)}`;
export const tilesOf = (content) => content.groups.flatMap((group) => group.tiles);
export const urlOf = (site, id = '') => `/api/v1/projects/${site}/dashboards${id ? `/${id}` : ''}`;

/** Champs d'une fenêtre : le site, son tableau ou un nouveau. `send(tuile)` l'y ajoute, et rend ce tableau. */
export function boardPicker(access, project, except = null) {
  const sites = access.sites.filter(access.writes);
  const site = h('select', { class: 'field', name: 'site' }, sites.map((one) => h('option', { value: one.id, text: one.name, selected: one.id === project.id })));
  const target = h('select', { class: 'field', name: 'tableau' });
  const name = h('input', { class: 'field', name: 'nouveau', maxlength: 100, autocomplete: 'off', placeholder: 'Nom du tableau…' });
  const named = h('label', {}, 'Nom du nouveau tableau', name);
  const NEW = '';
  const spell = () => { named.hidden = target.value !== NEW; };
  async function load() {
    const { value } = site;
    const list = await api(`${urlOf(value)}?limit=200`).then((page) => page.dashboards, () => []);
    if (value !== site.value) return;
    target.replaceChildren(...list.filter((one) => one.id !== except).map((one) => h('option', { value: one.id, text: one.name })), h('option', { value: NEW, text: 'Nouveau tableau…' }));
    spell();
  }
  site.addEventListener('change', load);
  target.addEventListener('change', () => { spell(); if (!named.hidden) name.focus(); });
  load();
  return { el: h('div', { class: 'dialog-fields' }, sites.length > 1 ? h('label', {}, 'Site', site) : null, h('label', {}, 'Tableau', target), named), send: async (tile) => {
    const url = urlOf(site.value);
    if (target.value === NEW) {
      if (!name.value.trim()) throw new Error('Donnez un nom au tableau.');
      return api(url, { method: 'POST', body: { name: name.value.trim(), content: { groups: [{ tiles: [tile] }] } } });
    }
    const { version, content } = await api(`${url}/${target.value}`);
    if (tilesOf(content).length >= LIMITS.tiles) throw new Error(`Ce tableau a déjà ${LIMITS.tiles} tuiles, le plus qu’il peut montrer.`);
    if (!content.groups.length) content.groups.push({ tiles: [] });
    content.groups.at(-1).tiles.push(tile);
    return api(`${url}/${target.value}`, { method: 'PATCH', body: { version, content } });
  } };
}

/** Met une analyse enregistrée dans un tableau. `done(tableau)` : c'est fait. */
export function addToBoard(access, project, insight, done) {
  const picker = boardPicker(access, project);
  dialog('Ajouter à un tableau', [picker.el], { submit: 'Ajouter', run: async () => {
    const target = await picker.send({ id: fresh('t'), width: 3, height: 'medium', insight: insight.id });
    return () => done(target);
  } });
}
