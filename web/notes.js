// Notes datées : ce qui s'est passé un jour donné, sous les graphiques du site ou d'une seule de ses analyses.

import { placed } from './answer.js';
import { dialog } from './dialogue.js';
import { api, cut, dayLabel, fr, h, longYear } from './ui.js';

const MOST = 400;
/** Notes lues à la fois : l'API n'en donne pas plus. */
const PAGE = 500;

/** Date d'une note, en toutes lettres. */
const when = ({ at }) => `${dayLabel(at.slice(0, 10), longYear)}${at.length > 10 ? `, ${Number(at.slice(11, 13))} h ${at.slice(14)}` : ''}`;

/** Notes d'un site. `root` : ses routes ; `canWrite` : l'appelant peut en écrire. Une période n'est lue qu'une fois :
 *  les tuiles d'un tableau en partagent une seule. */
export function noteBook({ root, canWrite }) {
  const kept = new Map();
  const url = `${root}/annotations`;
  async function whole(range) {
    const all = [];
    for (let cursor = null, first = true; first || cursor; first = false) {
      const page = await api(`${url}?limit=${PAGE}&${range}${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`);
      all.push(...page.annotations);
      cursor = page.next_cursor;
    }
    return all;
  }
  return {
    url, canWrite,
    /** Notes à montrer sous une réponse. Une lecture qui échoue ne prive pas du graphique. */
    async on(answer, insight = null) {
      const range = `from=${answer.from}&to=${answer.to}`;
      if (!kept.has(range)) kept.set(range, whole(range).catch(() => { kept.delete(range); return []; }));
      return placed(answer, (await kept.get(range)).filter((note) => !note.insight_id || note.insight_id === insight));
    },
    forget: () => kept.clear(),
  };
}

/** Écrit une note, ou en corrige une. `insight` : l'analyse à qui la réserver, si l'on veut ; `done()` : c'est fait. */
export function writeNote(book, { note = null, day = '', insight = null, done }) {
  const date = h('input', { class: 'field', type: 'date', name: 'jour', value: note?.at.slice(0, 10) ?? day, min: '2000-01-01', max: '2100-12-31', required: true });
  const time = h('input', { class: 'field', type: 'time', name: 'heure', value: note?.at.slice(11) ?? '' });
  const text = h('textarea', { class: 'field', name: 'note', rows: 3, maxlength: MOST });
  text.value = note?.text ?? '';
  const only = h('input', { type: 'checkbox', name: 'seule', checked: Boolean(note?.insight_id) });
  const own = note?.insight_id ?? insight;
  dialog(note ? 'Modifier la note' : 'Ajouter une note', [
    h('label', {}, 'Ce qui s’est passé', text), h('div', { class: 'pair' }, h('label', {}, 'Date', date), h('label', {}, 'Heure, si elle compte', time)),
    own ? h('label', { class: 'check' }, only, h('span', { text: 'Sur cette analyse seulement' })) : null,
    h('p', { class: 'hint', text: own ? 'Sinon, elle se lit sous tous les graphiques de ce site.' : 'Elle se lit sous tous les graphiques de ce site.' }),
  ], { submit: note ? 'Enregistrer' : 'Ajouter', run: async () => {
    if (!text.value.trim()) throw new Error('Écrivez ce qui s’est passé.');
    if (!date.checkValidity()) { date.focus(); throw new Error(date.validity.badInput ? 'Complétez la date.' : date.value ? 'Donnez une date entre 2000 et 2100.' : 'Donnez une date.'); }
    if (time.validity.badInput) { time.focus(); throw new Error('Complétez l’heure, ou effacez-la.'); }
    const body = { at: time.value ? `${date.value}T${time.value.slice(0, 5)}` : date.value, text: text.value, insight_id: only.checked ? own : null };
    await api(note ? `${book.url}/${note.id}` : book.url, { method: note ? 'PUT' : 'POST', body });
    book.forget();
    return done;
  } });
  text.focus();
}

/** Une note et ce qu'on peut en faire. `close()` : fermer la fenêtre ; `removed(ligne)` : elle vient d'être supprimée. */
function row(book, note, { close, removed, done }) {
  const line = h('li', {}, h('p', { class: 'note-text', text: note.text }),
    h('p', { class: 'note-by', text: [when(note), note.created_by ? `par ${note.created_by}` : '', note.insight_id ? 'sur une seule analyse' : ''].filter(Boolean).join(', ') }));
  if (!book.canWrite) return line;
  const about = fr(`la note « ${cut(note.text, 60)} »`);
  // Une note supprimée l'est vraiment : le bouton demande une seconde fois, et l'oublie si l'on passe à autre chose.
  let sure = false;
  const say = (text) => { remove.textContent = text; remove.setAttribute('aria-label', `${text} ${about}`); };
  const remove = h('button', { class: 'link', type: 'button', onblur: () => { if (sure) { sure = false; say('Supprimer'); } }, onclick: async () => {
    if (!sure) { sure = true; say('Supprimer pour de bon'); return; }
    remove.disabled = true;
    try {
      await api(`${book.url}/${note.id}`, { method: 'DELETE' });
      book.forget();
      removed(line);
    } catch (error) { remove.disabled = false; sure = false; say('Supprimer'); line.append(h('p', { class: 'error', role: 'alert', text: error.message })); }
  } });
  say('Supprimer');
  line.append(h('div', { class: 'note-acts' },
    h('button', { class: 'link', type: 'button', text: 'Modifier', 'aria-label': `Modifier ${about}`, onclick: () => { close(); writeNote(book, { note, done }); } }), remove));
  return line;
}

/** Fenêtre d'une liste de notes. Ce qui a changé se redessine une fois la fenêtre fermée : le clavier, rendu au
 *  graphique, y reste. */
function listing(book, title, before, after, { emptied, done }) {
  const list = h('ul', { class: 'note-list' });
  const shown = dialog(title, [...before, list, ...after]);
  let changed = false;
  shown.box.addEventListener('close', () => { if (changed) done(); });
  const removed = (line) => {
    changed = true;
    const next = line.nextElementSibling ?? line.previousElementSibling;
    line.remove();
    if (next) next.querySelector('button').focus(); else emptied(shown);
  };
  return { ...shown, list, add: (notes) => list.append(...notes.map((note) => row(book, note, { close: shown.close, removed, done }))) };
}

/** Montre quelques notes, celles d'un point du graphique. */
export function readNotes(book, notes, { done }) {
  listing(book, notes.length > 1 ? `${notes.length} notes` : 'Note', [], [], { emptied: (shown) => shown.close(), done }).add(notes);
}

/** Toutes les notes du site, de la plus récente à la plus ancienne. */
export function allNotes(book, { day, done }) {
  const state = h('p', { class: 'hint', role: 'status', text: 'Chargement…' });
  const more = h('button', { class: 'link', type: 'button', text: 'Afficher la suite', hidden: true });
  const add = book.canWrite ? h('button', { class: 'btn', type: 'button', text: 'Ajouter une note', onclick: () => { all.close(); writeNote(book, { day, done }); } }) : null;
  const none = () => { state.textContent = 'Aucune note. Une mise en ligne, une campagne, une panne : ce qui s’écrit ici explique plus tard un pic ou un creux.'; };
  const all = listing(book, 'Notes de ce site', [add], [state, more], { emptied: ({ box }) => { none(); box.querySelector('button:not([hidden])').focus(); }, done });
  let cursor = null;
  const load = async () => {
    more.disabled = true;
    try {
      const page = await api(`${book.url}?limit=50${cursor ? `&cursor=${encodeURIComponent(cursor)}` : ''}`);
      all.add(page.annotations);
      cursor = page.next_cursor;
      more.hidden = !cursor;
      state.textContent = '';
      if (!all.list.children.length) none();
    } catch (error) { state.textContent = error.message; more.hidden = false; }
    more.disabled = false;
  };
  more.addEventListener('click', load);
  load();
}

/** Sous un graphique : écrire une note, les lire toutes. `day()` : la date à proposer. */
export function noteLinks(book, { day, insight = null, done }) {
  return [
    book.canWrite ? h('button', { class: 'link', type: 'button', name: 'note.ajouter', text: 'Ajouter une note', onclick: () => writeNote(book, { day: day(), insight, done }) }) : null,
    h('button', { class: 'link', type: 'button', name: 'note.toutes', text: 'Toutes les notes', onclick: () => allNotes(book, { day: day(), done }) }),
  ].filter(Boolean);
}
