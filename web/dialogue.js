// Fenêtres et menus. Une fenêtre a un titre, un contenu et deux boutons ; le navigateur y retient le clavier et la
// ferme par Échap. Un menu se ferme dès qu'on choisit, qu'on en sort ou qu'on appuie sur Échap.

import { h } from './ui.js';

let opened = 0;

/**
 * Ouvre une fenêtre. `content` : ses éléments ; `submit`, le texte du bouton qui valide, et `run`, ce qu'il fait : la
 * fenêtre reste ouverte, avec la raison, si `run` échoue ; s'il rend une fonction, elle s'exécute une fois la fenêtre
 * fermée. Pendant l'envoi, elle ne se ferme pas : « Annuler » n'annulerait rien. Sans `submit`, elle ne fait que se
 * fermer.
 */
export function dialog(title, content, { submit = null, run = null, danger = false } = {}) {
  const back = document.activeElement;
  const error = h('p', { class: 'error', role: 'alert' });
  const id = `fenetre-${opened += 1}`;
  const go = submit ? h('button', { class: danger ? 'btn quiet danger' : 'btn', type: 'submit', text: submit }) : null;
  let after = null; let sending = false; let shut = false; let shown = 0;
  const wait = (now) => { sending = now; for (const button of [go, leave]) if (now) button.setAttribute('aria-disabled', 'true'); else button.removeAttribute('aria-disabled'); };
  const leave = h('button', { class: 'btn quiet', type: 'button', text: submit ? 'Annuler' : 'Fermer', onclick: () => { if (!sending) close(); } });
  const form = h('form', { class: 'form dialog-form', novalidate: true, onsubmit: async (event) => {
    event.preventDefault();
    if (!run || sending || (danger && performance.now() - shown < 700)) return;
    wait(true);
    error.textContent = '';
    try {
      const next = await run();
      // Fermée malgré tout, par le bouton Retour : ce qui est enregistré se termine quand même.
      if (shut) next?.(); else { after = next; close(); }
    } catch (problem) {
      if (shut) dialog(title, [h('p', { class: 'error', role: 'alert', text: problem.message })]); else error.textContent = problem.message;
    } finally { wait(false); }
  } },
  h('h2', { id, text: title }), ...content.filter(Boolean), error,
  h('div', { class: 'row-actions' }, go, leave));
  const box = h('dialog', { class: 'dialog', 'aria-labelledby': id }, form);
  // Un clic à côté ferme, sauf s'il a commencé dedans : une sélection de texte qui déborde ne perd rien. Le second d'un
  // double clic non plus : le premier vient d'ouvrir la fenêtre.
  let outside = false;
  box.addEventListener('pointerdown', (event) => { outside = event.target === box; });
  box.addEventListener('click', (event) => { if (event.target === box && outside && event.detail < 2 && !sending) close(); });
  box.addEventListener('cancel', (event) => { if (sending) event.preventDefault(); });
  // Changer d'écran, par le bouton Retour, ferme la fenêtre avec lui.
  const left = () => close();
  window.addEventListener('hashchange', left);
  box.addEventListener('close', () => {
    window.removeEventListener('hashchange', left);
    shut = true;
    box.remove();
    if (back?.isConnected) back.focus();
    after?.();
  });
  const close = () => box.close();
  // Une touche Entrée restée enfoncée depuis le bouton qui a ouvert la fenêtre ne la valide pas.
  box.addEventListener('keydown', (event) => { if (event.key === 'Enter' && event.repeat && event.target.tagName !== 'TEXTAREA') event.preventDefault(); });
  document.body.append(box);
  box.showModal();
  // Le second appui d'un double appui tombe parfois sur le bouton qui vient d'apparaître dessous : il ne détruit rien.
  shown = performance.now();
  // Le navigateur pose le clavier sur le premier bouton : jamais sur celui qui détruit.
  if (danger) leave.focus();
  return { box, close, fail: (text) => { error.textContent = text; } };
}

/** Menu d'actions ; un clic ailleurs le ferme (`app.js`). `about` : ce qu'il commande, pour un lecteur d'écran ; `items()` : ses boutons et ses liens, faits à
 *  chaque ouverture. */
export function menu(text, about, items, attrs = {}) {
  const list = h('div', { class: 'menu-items' });
  const head = h('summary', { class: 'field', 'aria-label': about, text, ...attrs });
  const box = h('details', { class: 'menu' }, head, list);
  box.addEventListener('toggle', () => { if (box.open) list.replaceChildren(...items().filter(Boolean)); });
  // Le bouton du menu reprend le clavier avant que l'action ne s'exécute : elle peut le poser ailleurs ensuite.
  list.addEventListener('click', () => { box.open = false; head.focus(); }, true);
  box.addEventListener('keydown', (event) => { if (event.key === 'Escape' && box.open) { box.open = false; head.focus(); } });
  box.addEventListener('focusout', (event) => { if (event.relatedTarget && !box.contains(event.relatedTarget)) box.open = false; });
  return box;
}

/** Entrée d'un menu. */
export const entry = (text, run, attrs = {}) => h('button', { type: 'button', text, onclick: run, ...attrs });
