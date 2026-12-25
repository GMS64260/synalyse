// Tableaux de bord (docs/tableaux.md) : la liste et les modèles. Un tableau ouvert est dans tableau.js.

import { urlOf } from './ajout.js';
import { nameCited, nameShown } from './fields.js';
import { savedList, signature } from './liste.js';
import { modelsOf } from './modeles.js';
import { board } from './tableau.js';
import { api, count, fr, h, unpacked } from './ui.js';

/**
 * Écran des tableaux de bord. `ctx` : le cadre de app.js ; `access` : { canWrite, sites, writes(site), org }, soit le
 * droit d'enregistrer sur ce site, les sites lisibles de l'organisation, le même droit sur un autre, et son nom.
 */
export async function renderDashboards(ctx, access) {
  const body = h('div', {}, h('p', { class: 'empty', role: 'status', text: 'Chargement…' }));
  ctx.show(body);
  const id = ctx.params.get('id');
  if (!id) return listScreen(ctx, body, access);
  try {
    const saved = await api(`${ctx.root}/dashboards/${encodeURIComponent(id)}`);
    await Promise.all([nameShown(saved.insights), nameCited(ctx.root, saved.content.settings, unpacked(ctx.params.get('vue') ?? ''))]);
    if (!ctx.stale()) board(ctx, body, saved, access);
  } catch (error) {
    if (ctx.stale()) return;
    if (error.status !== 404) return ctx.fail(body)(error);
    body.replaceChildren(h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: 'Tableau introuvable' }),
      h('p', { text: 'Il a été supprimé, ou vous n’y avez pas accès.' }), h('div', { class: 'row-actions' }, h('a', { class: 'btn', href: `#p/${ctx.project.id}/tableaux`, text: 'Tous les tableaux' }))));
  }
}

// ——— Liste et modèles ———

async function listScreen(ctx, body, access) {
  const { root, project } = ctx;
  const open = (id, site = project.id) => `#p/${site}/tableaux?id=${id}`;
  const others = h('div');
  const models = h('ul', { class: 'models' });
  const error = h('p', { class: 'error', role: 'alert' });
  const list = savedList(ctx, {
    url: `${root}/dashboards`, key: 'dashboards', name: 'Tableaux de bord', search: 'Chercher un tableau par son nom',
    row: (one) => [h('strong', {}, h('a', { href: open(one.id), text: one.name })), h('span', { class: 'fig', text: one.tiles ? count(one.tiles, 'tuile', 'tuiles') : 'Vide' }), ...signature(one, 'Modifié')],
    none: access.canWrite ? 'Aucun tableau de bord. Partez d’un modèle, ou d’un tableau vide.' : 'Aucun tableau de bord pour ce site.',
    missing: (text) => `Aucun tableau ne contient « ${text} » dans son nom.`,
    first: ({ elsewhere }) => others.replaceChildren(...(elsewhere.length ? [h('h2', { class: 'part-title', text: 'Tableaux d’autres sites qui montrent celui-ci' }),
      h('section', { class: 'slab' }, h('ul', { class: 'lines' }, elsewhere.map((one) => h('li', {}, h('strong', {}, h('a', { href: open(one.id, one.project_id), text: one.name })), h('span', { class: 'fig', text: one.project })))))] : [])),
  });
  const create = async (button, model) => {
    button.disabled = true;
    error.textContent = '';
    try {
      const done = await api(urlOf(project.id), { method: 'POST', body: model });
      if (!ctx.stale()) location.hash = `${open(done.id)}${model.content.groups[0].tiles.length ? '' : '&modifier=oui'}`;
    } catch (problem) { error.textContent = problem.message; button.disabled = false; }
  };
  const blank = h('button', { class: 'btn', type: 'button', text: 'Nouveau tableau', onclick: () => create(blank, { name: 'Nouveau tableau', content: { groups: [{ tiles: [] }] } }) });
  body.replaceChildren(h('div', { class: 'toolbar' }, access.canWrite ? blank : null, list.finder), error, ...list.el, others,
    ...(access.canWrite ? [h('h2', { class: 'part-title', text: 'Partir d’un modèle' }), models] : []));
  await list.load();
  if (!access.canWrite || ctx.stale()) return;
  const goals = await api(`${root}/goals`).then((data) => data.goals, () => []);
  if (ctx.stale()) return;
  models.append(...modelsOf(project, goals, access).map(([title, why, model]) => {
    const button = h('button', { class: 'link', type: 'button', text: fr(title), onclick: () => create(button, model) });
    return h('li', {}, button, h('span', { text: fr(why) }));
  }));
}
