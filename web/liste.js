// Liste d'objets enregistrés (analyses, tableaux de bord) : cherchée par nom, lue page par page.

import { api, fr, h } from './ui.js';

const savedDate = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'long', year: 'numeric' });
/** Auteur et date d'un objet enregistré, dans les deux dernières cases de sa ligne. */
export const signature = (one, changed) => [h('span', { class: 'fig', text: one.created_by ? `Par ${one.created_by}` : '' }),
  h('span', { class: 'fig', text: `${changed} le ${savedDate.format(new Date(one.updated_at))}` })];

/**
 * `url` : la route de la liste, et ses paramètres ; `key` : le champ de sa réponse ; `row(objet)` : les cases d'une ligne ; `name` : le
 * nom de la liste ; `search` : ce que dit le champ de recherche ; `none` : ce qui se lit quand elle est vide ;
 * `missing(texte)` : quand la recherche ne trouve rien ; `first(page)` : reçoit la première page.
 * Rend le champ de recherche, la liste, et `load()`.
 */
export function savedList(ctx, { url, key, row, name, search: asking, none, missing, first = null }) {
  const rows = h('ul', { class: 'lines' });
  const more = h('button', { class: 'btn quiet', type: 'button', text: 'Afficher la suite', hidden: true });
  const empty = h('p', { class: 'empty', role: 'status' });
  let search = ''; let cursor = null; let timer = null; let asked = 0;
  async function load(next = null) {
    const mine = ++asked;
    more.disabled = true;
    try {
      const page = await api(`${url}${url.includes('?') ? '&' : '?'}limit=50${search ? `&q=${encodeURIComponent(search)}` : ''}${next ? `&cursor=${encodeURIComponent(next)}` : ''}`);
      if (mine !== asked || ctx.stale()) return;
      if (!next) rows.replaceChildren();
      rows.append(...page[key].map((one) => h('li', {}, row(one))));
      cursor = page.next_cursor;
      more.hidden = !cursor;
      empty.hidden = rows.children.length > 0;
      empty.textContent = fr(search ? missing(search) : none);
      if (!next && !search) {
        finder.hidden = !cursor && rows.children.length < 10;
        first?.(page);
      }
    } catch (error) { if (mine === asked) { empty.hidden = false; ctx.fail(empty)(error); } } finally { more.disabled = false; }
  }
  more.addEventListener('click', () => load(cursor));
  const finder = h('input', { class: 'field', type: 'search', name: 'q', 'aria-label': asking, placeholder: 'Chercher…', autocomplete: 'off', hidden: true, oninput: (event) => {
    search = event.target.value.trim();
    clearTimeout(timer);
    timer = setTimeout(load, 300);
  } });
  return { finder, load, el: [h('section', { class: 'slab', 'aria-label': name }, rows, empty), h('div', { class: 'row-actions' }, more)] };
}
