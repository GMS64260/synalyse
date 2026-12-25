// Un tableau de bord. Il se lit tel qu'il est enregistré ; la période et les conditions qu'on y essaie vivent dans
// l'adresse, et ne changent rien pour les autres. En modification, ses tuiles s'enregistrent d'elles-mêmes, un envoi à
// la fois.

import { LIMITS, boardPicker, fresh, tilesOf, urlOf } from './ajout.js';
import { placesFrom } from './carte.js';
import { blankCondition, citesGoal, conditionOf, conditionText, conditions, fitsExempt, showsPlaces } from './definition.js';
import { dialog, entry, menu } from './dialogue.js';
import { catalogue, conditionFields, formFields, nameShown, suggestions } from './fields.js';
import { saveImage } from './image.js';
import { INTERVALS, PERIODS } from './labels.js';
import { shareDialog } from './liens.js';
import { allNotes, noteBook, readNotes, writeNote } from './notes.js';
import { safeUrl } from './texte.js';
import { HEIGHTS, WIDTHS, lane, tileCard } from './tuile.js';
import { api, count, cut, dateRange, download, fileName, fr, h, packed, toDay, todayIn, typedDates, unpacked, validDay } from './ui.js';

/** Calculs demandés à la fois : ce que le serveur accorde à une organisation. */
const AT_ONCE = 2;
const copyOf = (value) => structuredClone(value);

/** Réglages lus dans l'adresse ; null s'il n'y en a pas, ou s'ils sont illisibles. */
function tried(text) {
  const read = text ? unpacked(text) : null;
  if (!read || typeof read !== 'object') return null;
  const { period, interval, filters } = read;
  return { ...(period ? { period } : {}), ...(interval ? { interval } : {}), ...(Array.isArray(filters) && filters.length ? { filters } : {}) };
}

/** Deux réglages qui disent la même chose donnent le même texte. */
const settled = ({ period = null, interval = null, filters = [] } = {}) => JSON.stringify([period, interval, filters.map(({ on, key, op, values = [] }) => [on, key, op, values])]);

/** Montre un tableau. `access` : voir tableaux.js ; `editing` : ouvert en modification ; `seen` : les réglages et le
 *  groupe qu'on y regardait, quand il se rouvre sans que l'écran change. */
export function board(ctx, body, saved, access, { editing = ctx.params.has('modifier'), seen = null } = {}) {
  const { project } = ctx;
  const url = urlOf(project.id, saved.id);
  const writable = access.canWrite && !saved.restricted;
  editing &&= writable;
  let { version, name, content } = saved;
  let kept = copyOf(content); // le dernier contenu que le serveur a accepté
  const insights = new Map(saved.insights.map((one) => [one.id, one]));
  let view = saved.restricted ? null : seen ? seen.view : tried(ctx.params.get('vue'));
  if (view && settled(view) === settled(content.settings)) view = null;
  let shownGroup = seen ? seen.group : ctx.params.get('groupe');
  let printing = false;
  const undo = [];
  const cards = new Map();
  const folded = new Set();
  const goals = new Map();
  const books = new Map(); // les notes, un carnet par site
  const queue = lane(AT_ONCE);
  /** L'écran s'en va, ou se refait : les calculs qui attendent n'ont plus personne à qui répondre. */
  const quit = () => { window.removeEventListener('hashchange', left); for (const card of cards.values()) card.stop(); };
  const left = () => { if (ctx.stale()) quit(); };
  window.addEventListener('hashchange', left);

  const head = h('div', { class: 'insight-head' });
  const bar = h('div', { class: 'board-bar' });
  const live = h('p', { class: 'sr-only', role: 'status' });
  const wrong = h('p', { class: 'error board-error', role: 'alert' });
  const silence = h('p', { class: 'notice', hidden: true });
  const stage = h('div', { class: 'board' });
  const adds = h('div', { class: 'adds board-adds' });
  const foot = h('div', { class: 'board-foot' });
  body.replaceChildren(h('a', { class: 'back', href: `#p/${project.id}/tableaux`, text: 'Tous les tableaux' }), head, bar, live, wrong, silence,
    saved.restricted ? h('p', { class: 'notice', text: 'Des conditions de ce tableau portent sur ce qui peut nommer quelqu’un. Votre accès ne permet pas de voir les personnes : elles ne vous sont pas montrées, et le tableau ne se modifie pas.' }) : '', stage, adds, foot);

  const common = () => view ?? content.settings ?? {};
  const siteOf = (id) => access.sites.find((one) => one.id === id) ?? { id, exempt_mode: false };
  /** Analyses que ses tuiles montrent, sans celles qui ont été supprimées. */
  const cited = () => [...new Set(tilesOf(content).map((tile) => insights.get(tile.insight)).filter(Boolean))];
  const several = () => new Set([project.id, ...cited().map((one) => one.project_id)]).size > 1;
  const exemptAll = () => project.exempt_mode && cited().every((one) => siteOf(one.project_id).exempt_mode);
  const announce = (text) => { live.textContent = ''; setTimeout(() => { live.textContent = fr(text); }, 50); };
  const place = () => ctx.href({ vue: view ? packed(view) : null, groupe: shownGroup, modifier: null });

  function bookOf(id) {
    if (!books.has(id)) books.set(id, noteBook({ root: `/api/v1/projects/${id}`, canWrite: access.writes(siteOf(id)) }));
    return books.get(id);
  }
  /** Une note du site a changé : ses tuiles la montrent, sans recalcul. */
  const mark = (id) => { for (const tile of tilesOf(content)) { const card = cards.get(tile.id); if (card?.insight?.project_id === id) card.mark(); } };

  // ——— Tuiles ———

  function cardOf(tile) {
    if (!cards.has(tile.id)) {
      cards.set(tile.id, tileCard({
        ask: (one, { refresh, signal }) => api(`${url}/tiles/${encodeURIComponent(one.id)}/report`, { method: 'POST', signal, body: { ...(view ? { settings: view } : {}), ...(refresh ? { refresh } : {}) } }),
        queue, done: drawFoot, lost: ctx.fail(body),
        marksOf: (insight, answer) => bookOf(insight.project_id).on(answer, insight.id),
        open: (insight, notes) => readNotes(bookOf(insight.project_id), notes, { done: () => mark(insight.project_id) }),
        goalsOf: ({ project_id: site }) => {
          if (!goals.has(site)) goals.set(site, api(`/api/v1/projects/${site}/goals`).then((data) => data.goals, () => []));
          return goals.get(site);
        },
        href: (insight) => (insight.state === 'open' ? `#p/${insight.project_id}/analyses?id=${insight.id}` : null),
      }));
    }
    return cards.get(tile.id);
  }

  /** Donne à chaque tuile son contenu et ses réglages du moment. */
  function settle() {
    const present = new Set();
    const mixed = several();
    for (const tile of tilesOf(content)) {
      present.add(tile.id);
      const card = cardOf(tile);
      card.set(tile, insights.get(tile.insight) ?? null, { several: mixed, common: common() });
      drawTools(card);
    }
    for (const [id, card] of cards) if (!present.has(id)) { card.stop(); card.el.remove(); }
    drawFoot();
  }
  /** Calcule les tuiles dont la question a changé, à mesure qu'elles approchent de l'écran. */
  const compute = () => { for (const tile of tilesOf(content)) cards.get(tile.id).ask(); };

  /** Menu et poignées d'une tuile. Ils ne se refont que s'ils changent : un enregistrement qui aboutit ne doit pas
   *  fermer un menu ouvert. */
  function drawTools(card) {
    const label = card.insight?.name ?? (card.tile.text !== undefined ? 'texte' : card.tile.link?.label ?? 'tuile');
    const shape = JSON.stringify([editing, label, card.insight?.state]);
    if (card.shape === shape) return;
    card.shape = shape;
    const attrs = { name: `tuile.${card.tile.id}` };
    card.el.querySelector(':scope > .edge')?.remove();
    if (editing) {
      const handle = h('span', { class: 'handle', 'aria-hidden': 'true', title: 'Glisser pour déplacer', text: '⠿', onpointerdown: (event) => drag(event, card) });
      const edge = h('span', { class: 'edge', 'aria-hidden': 'true', title: 'Tirer pour changer la largeur', onpointerdown: (event) => stretch(event, card) });
      card.el.append(edge);
      card.tools.replaceChildren(handle, menu('⋯', fr(`Modifier la tuile « ${label} »`), () => editItems(card.tile), attrs));
    } else {
      const items = () => [
        h('a', { href: `#p/${card.insight.project_id}/analyses?id=${card.insight.id}`, text: 'Ouvrir l’analyse' }),
        card.drawn() ? entry('Télécharger l’image (PNG)', async () => {
          const { name: called, project: site } = card.insight;
          try { await saveImage(card.view, { name: called, site, file: fileName(called) || 'analyse', geoip: ctx.geoip }); } catch (error) { tell(error.message); }
        }) : null,
        card.view ? entry('Télécharger (CSV)', () => download(`${fileName(card.insight.name) || 'analyse'}.csv`, card.csv())) : null,
        entry('Refaire le calcul', async () => { await card.load(true); if (card.view) announce(card.sentence()); }),
      ];
      card.tools.replaceChildren(...(card.insight?.state === 'open' ? [menu('⋯', fr(`Actions pour « ${label} »`), items, attrs)] : []));
    }
  }

  // ——— Dessin ———

  /** Refait la page sans refaire les tuiles : elles changent de place avec leur résultat, et le clavier y reste. */
  function draw({ ask = false, focus = null } = {}) {
    const held = focus ?? document.activeElement?.getAttribute?.('name');
    const within = body.contains(document.activeElement);
    drawHead();
    drawBar();
    drawAdds();
    settle();
    const { groups } = content;
    const named = groups.length > 1 || Boolean(groups[0]?.name);
    const tabs = content.tabs && groups.length > 1 && !editing && !printing;
    if (!groups.some((group) => group.id === shownGroup)) shownGroup = null;
    const nameOf = (group) => group.name || 'Général';
    const current = tabs ? groups.find((group) => group.id === shownGroup) ?? groups[0] : null;
    const grid = (group) => h('div', { class: 'tiles', 'data-group': group.id }, group.tiles.map((tile) => cards.get(tile.id).el),
      group.tiles.length ? null : h('p', { class: 'empty', text: editing ? 'Aucune tuile dans ce groupe.' : content.groups.length > 1 ? 'Aucune tuile dans ce groupe.' : 'Ce tableau est vide.' }));
    stage.classList.toggle('editing', editing);
    stage.replaceChildren(...[
      tabs ? h('nav', { class: 'tabs board-tabs', 'aria-label': 'Groupes' }, groups.map((group) => h('a', {
        href: ctx.href({ vue: view ? packed(view) : null, groupe: group.id, modifier: null }), name: `onglet.${group.id}`, 'aria-current': group === current ? 'page' : null, text: nameOf(group),
        onclick: (event) => {
          if (event.metaKey || event.ctrlKey || event.shiftKey) return;
          event.preventDefault();
          shownGroup = group.id;
          history.pushState(null, '', place());
          draw({ ask: true, focus: `onglet.${group.id}` });
        },
      }))) : null,
      ...(current ? [grid(current)] : groups.map((group, i) => (editing
        ? h('section', { class: 'tile-group' }, h('div', { class: 'group-head' }, h('input', { class: 'field', name: `groupe.${group.id}`, value: group.name ?? '', maxlength: 100, autocomplete: 'off', 'aria-label': `Nom du groupe ${i + 1}`, placeholder: groups.length > 1 ? 'Général' : 'Groupe sans nom…',
          onchange: (event) => { const text = event.target.value.trim(); commit((next) => { next.groups[i].name = text; }, { still: true }); } }),
        groups.length > 1 ? menu('⋯', `Modifier le groupe ${i + 1}`, () => groupItems(i), { name: `menu.${group.id}` }) : null), grid(group))
        : named ? h('details', { class: 'tile-group', open: printing || !folded.has(group.id), ontoggle: (event) => { if (!printing) folded[event.target.open ? 'delete' : 'add'](group.id); } }, h('summary', {}, h('h2', { text: nameOf(group) })), grid(group))
          : grid(group)))),
    ].filter(Boolean));
    if (ask) compute();
    if (!focus && !(within && !body.contains(document.activeElement))) return;
    // Ce qui avait le clavier a pu disparaître, comme une condition retirée : il va au plus proche.
    [held, 'conditions', 'periode', 'terminer', 'plus'].map((key) => key && body.querySelector(`[name="${CSS.escape(key)}"]`)).find(Boolean)?.focus();
  }

  function drawHead() {
    const title = editing
      ? h('input', { class: 'field insight-name', name: 'nom', value: name, maxlength: 100, autocomplete: 'off', 'aria-label': 'Nom du tableau', onchange: (event) => {
        const next = event.target.value.trim();
        if (!next) { event.target.value = name; return; }
        if (next !== name) { name = next; push(); }
      } })
      : h('h2', { class: 'insight-name', text: name });
    const actions = editing ? [
      h('span', { class: 'told', name: 'etat', text: status }),
      button('annuler', 'Annuler', back, { disabled: !undo.length, 'aria-label': 'Annuler le dernier changement' }),
      button('terminer', 'Terminer', () => { editing = false; status = ''; history.replaceState(null, '', place()); draw({ focus: 'modifier' }); }, { class: 'btn' }),
    ] : [
      tilesOf(content).some((tile) => tile.insight) ? button('actualiser', 'Actualiser', refresh) : null,
      writable ? button('modifier', 'Modifier', () => { editing = true; status = ''; draw({ focus: 'terminer' }); }) : null,
      menu('Plus', 'Autres actions pour ce tableau', () => [
        entry('Copier le lien', async () => {
          try { await navigator.clipboard.writeText(location.href); announce('Lien copié.'); tell('Lien copié.'); } catch { tell('Copiez l’adresse de la page.'); }
        }),
        access.canWrite ? entry('Ajouter une note…', () => writeNote(bookOf(project.id), { day: todayIn(project.timezone), done: () => mark(project.id) })) : null,
        entry('Toutes les notes', () => allNotes(bookOf(project.id), { day: todayIn(project.timezone), done: () => mark(project.id) })),
        entry('Imprimer, ou enregistrer en PDF', print),
        access.canShare && !saved.restricted ? entry('Partager…', () => shareDialog({ root: ctx.root, what: { dashboard_id: saved.id }, name, exempt: project.exempt_mode || cited().some((one) => siteOf(one.project_id).exempt_mode) })) : null,
        access.canWrite ? entry('Dupliquer', duplicate) : null,
        access.sites.some((one) => one.id !== project.id && access.writes(one)) ? entry('Dupliquer pour un autre site…', duplicateFor) : null,
        writable ? entry('Supprimer…', remove, { class: 'danger' }) : null,
      ], { name: 'plus' }),
    ];
    head.replaceChildren(title, h('div', { class: 'insight-actions' }, actions));
  }
  const button = (key, text, onclick, attrs = {}) => h('button', { class: 'btn quiet', type: 'button', name: key, text, onclick, ...attrs });
  let quiet = null;
  /** Une phrase courte, qui s'efface seule. */
  function tell(text) {
    clearTimeout(quiet);
    const actions = head.querySelector('.insight-actions');
    actions.querySelector('.told')?.remove();
    actions.prepend(h('span', { class: 'told', text }));
    quiet = setTimeout(() => actions.querySelector('.told')?.remove(), 6000);
  }

  /** Période, découpage et conditions communes. Ce qu'on y change ne vaut que pour soi, jusqu'à « Garder pour tous ». */
  function drawBar() {
    const { period = '', interval = '', filters = [] } = common();
    const custom = typeof period === 'object';
    const select = (key, label, choices, value, set) => h('label', { class: 'setting' }, h('span', { text: label }), h('select', { class: 'field', name: key, onchange: (event) => set(event.target.value) },
      choices.map(([one, text]) => h('option', { value: one, text, selected: one === value }))));
    const change = (more) => { const next = { ...common(), ...more }; for (const key of Object.keys(next)) if (!next[key] || next[key].length === 0) delete next[key]; setView(next); };
    const days = custom ? dateRange(period, (next) => { if (!ctx.stale()) change({ period: next }); }) : null;
    const analysed = !saved.restricted && tilesOf(content).some((tile) => tile.insight || tile.closed);
    bar.hidden = !analysed;
    if (!analysed) return bar.replaceChildren();
    bar.replaceChildren(...[
      select('periode', 'Période', [['', 'Celle de chaque analyse'], ...PERIODS], custom ? 'custom' : period, (value) => change({
        period: value === 'custom' ? { from: toDay(new Date(Date.now() - 29 * 86_400_000)), to: toDay(new Date()) } : value, ...(value ? {} : { interval: '' }),
      })),
      ...(days ? [h('label', { class: 'setting' }, h('span', { text: 'Du' }), days.from), h('label', { class: 'setting' }, h('span', { text: 'Au' }), days.to)] : []),
      period || interval ? select('decoupage', 'Découpage', INTERVALS, interval, (value) => change({ interval: value })) : null,
      h('div', { class: 'board-filters' }, filters.map((one, i) => h('span', { class: 'chip' }, h('b', { text: fr(conditionText(one)) }),
        h('button', { type: 'button', name: `condition.${i}`, 'aria-label': fr(`Retirer la condition : ${conditionText(one)}`), text: '×', onclick: () => change({ filters: filters.filter((_, n) => n !== i) }) }))),
      exemptAll() ? null : button('conditions', filters.length ? 'Modifier les conditions' : 'Ajouter une condition', () => conditionsDialog(project, 'Conditions du tableau', filters, (next) => change({ filters: next })))),
      view ? h('div', { class: 'board-view' }, h('span', { text: 'Vous seul voyez ces réglages.' }),
        writable ? h('button', { class: 'link', type: 'button', name: 'garder', text: 'Garder pour tous', onclick: keep }) : null,
        h('button', { class: 'link', type: 'button', name: 'revenir', text: 'Revenir à ceux du tableau', onclick: () => setView(null, 'periode') })) : null,
    ].filter(Boolean));
  }

  function setView(next, focus = null) {
    view = next && settled(next) !== settled(content.settings) ? next : null;
    history.pushState(null, '', place());
    draw({ ask: true, focus });
  }
  async function keep() {
    await typedDates();
    const next = view;
    // Les dates tapées ramenaient aux réglages du tableau : il n'y a plus rien à garder.
    if (!next) return;
    view = null;
    history.replaceState(null, '', place());
    commit((one) => { one.settings = next; }, { focus: 'periode', said: 'Réglages gardés pour tous.' });
  }

  /** Sous les tuiles : l'heure du plus ancien résultat, et ce qu'il faut savoir pour les lire. */
  function drawFoot() {
    const shown = tilesOf(content).map((tile) => cards.get(tile.id)).filter((card) => card?.view);
    const notes = new Map();
    for (const card of shown) for (const text of card.notes()) notes.set(text, [...(notes.get(text) ?? []), card.insight.name]);
    const oldest = shown.map((card) => card.answer.computed_at).toSorted()[0];
    const silent = shown.length && shown.every((card) => !card.answer.measured_from);
    silence.hidden = !silent;
    if (silent) silence.replaceChildren(several() ? 'Ces sites n’ont encore rien envoyé. ' : 'Ce site n’a encore rien envoyé. ', h('a', { href: `#p/${project.id}/installation`, text: 'Vérifier le code de suivi' }));
    foot.replaceChildren(...[
      notes.size && !silent ? h('ul', { class: 'notes' }, [...notes].map(([text, names]) => h('li', { text: names.length < shown.length ? fr(`${text} (${[...new Set(names)].slice(0, 3).map((one) => `« ${one} »`).join(', ')}${new Set(names).size > 3 ? '…' : ''})`) : text }))) : null,
      shown.some((card) => showsPlaces(card.view.draft)) ? placesFrom(ctx.geoip) : null,
      oldest ? h('p', { class: 'hint', text: `Calculé à ${new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit' }).format(new Date(oldest))}${shown.length > 1 ? ', pour la tuile la plus ancienne' : ''}.` }) : null,
    ].filter(Boolean));
  }

  async function refresh() {
    announce('Calcul en cours.');
    const all = tilesOf(content).map((tile) => cards.get(tile.id)).filter((card) => card.insight?.state === 'open');
    await Promise.all(all.map((card) => card.load(true)));
    if (ctx.stale()) return;
    const failed = all.filter((card) => card.failed).length;
    announce(failed ? `${count(failed, 'tuile n’a pas pu être calculée', 'tuiles n’ont pas pu être calculées')}.` : 'Tableau à jour.');
    if (!failed && !editing) tell('À jour');
  }

  async function print() {
    printing = true;
    draw({ ask: true });
    announce('Préparation de l’impression.');
    const missing = tilesOf(content).map((tile) => cards.get(tile.id)).filter((card) => card.insight?.state === 'open' && !card.view && !card.failed);
    await Promise.all(missing.map((card) => card.load()));
    // Un graphique se trace une fois sa largeur connue.
    await new Promise((resolve) => { setTimeout(resolve, 150); });
    if (ctx.stale()) return;
    window.addEventListener('afterprint', () => { printing = false; draw({ focus: 'plus' }); }, { once: true });
    window.print();
  }

  // ——— Enregistrement : un envoi à la fois, le dernier état remplace ceux qui attendent ———

  let status = ''; let sending = false; let again = false;
  const setStatus = (text) => { status = text; const mark = head.querySelector('[name="etat"]'); if (mark) mark.textContent = text; };

  /** Change le contenu, le montre, et l'enregistre. `still` : rien d'autre que le champ quitté n'a changé à l'écran. */
  function commit(change, { focus = null, said = null, still = false } = {}) {
    undo.push(copyOf(content));
    if (undo.length > LIMITS.undo) undo.shift();
    const next = copyOf(content);
    change(next);
    content = next;
    // Un nom changé se quitte souvent d'un clic sur un bouton : redessiner la page le lui ferait manquer.
    if (still) { const undoing = head.querySelector('[name="annuler"]'); if (undoing) undoing.disabled = false; } else draw({ focus });
    push(said);
  }
  function back() {
    if (!undo.length) return;
    content = undo.pop();
    draw({ focus: undo.length ? 'annuler' : 'terminer' });
    push('Changement annulé.');
  }

  async function push(said = null) {
    if (sending) { again = true; return; }
    sending = true;
    wrong.replaceChildren();
    setStatus('Enregistrement…');
    try {
      let done;
      do {
        again = false;
        done = await api(url, { method: 'PATCH', body: { version, name, content } });
        version = done.version;
      } while (again);
      kept = copyOf(done.content);
      content = done.content;
      // Celles des tuiles retirées restent connues : « Annuler » les ramène.
      for (const tile of tilesOf(content)) insights.delete(tile.insight);
      await nameShown(done.insights);
      for (const one of done.insights) insights.set(one.id, one);
      if (ctx.stale()) return;
      setStatus('Enregistré');
      if (said) { announce(said); if (!editing) tell(said); }
      settle();
      compute();
    } catch (error) {
      if (ctx.stale()) return;
      if (error.status === 401) return ctx.fail(body)(error);
      setStatus('');
      if (error.status === 409) return reload();
      if (!error.status || error.status >= 500) {
        setStatus('Non enregistré');
        return wrong.replaceChildren(error.message, ' ', h('button', { class: 'link', type: 'button', text: 'Réessayer', onclick: () => push(said) }));
      }
      // Refusé : le tableau revient à ce que le serveur connaît.
      content = copyOf(kept);
      undo.length = 0;
      draw({ ask: true });
      wrong.textContent = error.message;
    } finally { sending = false; }
  }
  async function reload() {
    try {
      const now = await api(url);
      if (ctx.stale()) return;
      quit();
      board(ctx, body, now, access, { editing, seen: { view, group: shownGroup } });
      body.querySelector('.board-error').textContent = 'Ce tableau a été modifié ailleurs entre-temps. Voici sa dernière version : refaites votre changement.';
    } catch (error) { ctx.fail(body)(error); }
  }

  // ——— Déplacer et redimensionner ———

  const seat = (id) => { const at = content.groups.findIndex((group) => group.tiles.some((tile) => tile.id === id)); return [at, content.groups[at].tiles.findIndex((tile) => tile.id === id)]; };
  const spot = (id) => {
    const all = tilesOf(content);
    const [at] = seat(id);
    return `Tuile ${all.findIndex((tile) => tile.id === id) + 1} sur ${all.length}${content.groups.length > 1 ? `, groupe ${content.groups[at].name || 'Général'}` : ''}.`;
  };
  /** Change une tuile : `run(tuile, groupes)`. */
  const alter = (id, run, more = {}) => commit((next) => { for (const group of next.groups) for (const tile of group.tiles) if (tile.id === id) run(tile); }, { focus: `tuile.${id}`, ...more });
  function move(id, to, index) {
    commit((next) => {
      const [at, i] = seat(id);
      const [tile] = next.groups[at].tiles.splice(i, 1);
      next.groups[to].tiles.splice(index ?? next.groups[to].tiles.length, 0, tile);
    }, { focus: `tuile.${id}` });
    announce(spot(id));
  }
  /** D'une place vers l'avant ou l'arrière, en passant d'un groupe à l'autre. */
  function step(id, by) {
    const [at, i] = seat(id);
    const last = content.groups[at].tiles.length - 1;
    if (by < 0 && i === 0) return move(id, at - 1);
    if (by > 0 && i === last) return move(id, at + 1, 0);
    move(id, at, i + by);
  }

  function editItems(tile) {
    const [at, i] = seat(tile.id);
    const { groups } = content;
    const mine = tile.insight && insights.get(tile.insight);
    return [
      at > 0 || i > 0 ? entry('Avancer', () => step(tile.id, -1)) : null,
      at < groups.length - 1 || i < groups[at].tiles.length - 1 ? entry('Reculer', () => step(tile.id, 1)) : null,
      tile.text !== undefined ? entry('Modifier le texte…', () => textDialog(tile)) : null,
      tile.link ? entry('Modifier le lien…', () => linkDialog(tile)) : null,
      entry('Réglages de la tuile…', () => tileDialog(tile)),
      mine ? h('a', { href: `#p/${mine.project_id}/analyses?id=${mine.id}`, text: 'Modifier l’analyse' }) : null,
      tile.closed || (tile.insight && !mine) ? null : entry('Copier vers un autre tableau…', () => sendDialog(tile, false)),
      tile.closed || (tile.insight && !mine) ? null : entry('Déplacer vers un autre tableau…', () => sendDialog(tile, true)),
      entry('Retirer du tableau', () => {
        const all = tilesOf(content);
        const n = all.findIndex((one) => one.id === tile.id);
        const next = all[n + 1] ?? all[n - 1];
        commit((one) => { one.groups[at].tiles.splice(i, 1); }, { focus: next ? `tuile.${next.id}` : 'ajouter.analyse' });
        announce(`Tuile retirée${tile.insight ? '. L’analyse reste enregistrée' : ''}.`);
      }, { class: 'danger' }),
    ];
  }

  function groupItems(i) {
    const { groups } = content;
    const id = groups[i].id;
    const shift = (by) => { commit((next) => { const [one] = next.groups.splice(i, 1); next.groups.splice(i + by, 0, one); }, { focus: `menu.${id}` }); announce(`Groupe ${i + by + 1} sur ${groups.length}.`); };
    const into = i ? i - 1 : 1;
    return [
      i ? entry('Monter', () => shift(-1)) : null, i < groups.length - 1 ? entry('Descendre', () => shift(1)) : null,
      entry(groups[i].tiles.length ? fr(`Retirer le groupe, ses tuiles vont dans « ${groups[into].name || 'Général'} »`) : 'Retirer le groupe', () => {
        const target = groups[into].id;
        commit((next) => {
          const [one] = next.groups.splice(i, 1);
          const host = next.groups.find((group) => group.id === target);
          host.tiles = i ? [...host.tiles, ...one.tiles] : [...one.tiles, ...host.tiles];
          if (next.groups.length < 2) next.tabs = false;
        }, { focus: `groupe.${target}` });
      }, { class: 'danger' }),
    ];
  }

  /** Suit le pointeur jusqu'à ce qu'il se lève ; Échap abandonne. `moved(event)`, puis `end(gardé)`. */
  function follow(event, card, moved, end) {
    if (event.button !== 0) return;
    event.preventDefault();
    card.el.classList.add('held');
    document.body.classList.add('dragging');
    const finish = (good) => {
      window.removeEventListener('pointermove', moved);
      window.removeEventListener('pointerup', up);
      window.removeEventListener('pointercancel', drop);
      window.removeEventListener('keydown', key, true);
      card.el.classList.remove('held');
      document.body.classList.remove('dragging');
      end(good);
    };
    const up = () => finish(true); const drop = () => finish(false);
    const key = (one) => { if (one.key === 'Escape') { one.preventDefault(); finish(false); } };
    window.addEventListener('pointermove', moved);
    window.addEventListener('pointerup', up);
    window.addEventListener('pointercancel', drop);
    window.addEventListener('keydown', key, true);
  }
  function drag(event, card) {
    const { id } = card.tile;
    follow(event, card, (now) => {
      // Près du bord, la page suit.
      if (now.clientY < 60) window.scrollBy(0, -16); else if (now.clientY > innerHeight - 60) window.scrollBy(0, 16);
      const under = document.elementFromPoint(now.clientX, now.clientY);
      const grid = under?.closest('.tiles');
      if (!grid || !stage.contains(grid)) return;
      const over = under.closest('.tile');
      if (over === card.el) return;
      if (!over) { if (!grid.contains(card.el) || grid.lastElementChild !== card.el) { grid.querySelector(':scope > .empty')?.remove(); grid.append(card.el); } return; }
      const { left, top, width, height } = over.getBoundingClientRect();
      const wide = width > grid.clientWidth * 0.75;
      over[(wide ? now.clientY - top > height / 2 : now.clientX - left > width / 2) ? 'after' : 'before'](card.el);
    }, (good) => {
      const to = content.groups.findIndex((group) => group.id === card.el.parentElement.dataset.group);
      const index = [...card.el.parentElement.querySelectorAll(':scope > .tile')].indexOf(card.el);
      const [at, i] = seat(id);
      if (!good || (at === to && i === index)) return draw();
      move(id, to, index);
    });
  }
  function stretch(event, card) {
    const { id, width } = card.tile;
    const grid = card.el.parentElement;
    let next = width;
    follow(event, card, (now) => {
      const share = ((now.clientX - card.el.getBoundingClientRect().left) / grid.clientWidth) * 6;
      next = WIDTHS.map(([one]) => one).reduce((best, one) => (Math.abs(one - share) < Math.abs(best - share) ? one : best));
      card.el.classList.remove(...WIDTHS.map(([one]) => `w${one}`));
      card.el.classList.add(`w${next}`);
    }, (good) => { if (good && next !== width) alter(id, (tile) => { tile.width = next; }); else draw(); });
  }

  // ——— Fenêtres ———

  const labelled = (text, control, hint = null) => h('label', {}, text, control, hint ? h('small', { text: hint }) : null);
  const choice = (key, choices, value) => h('select', { class: 'field', name: key }, choices.map(([one, text]) => h('option', { value: one, text, selected: String(one) === String(value) })));

  /** Conditions à modifier. Rend l'élément, et `read()` : les conditions finies, ou une erreur dite en français. */
  function conditionsEditor(site, filters) {
    const list = conditions(filters);
    const lists = h('div', { hidden: true });
    const box = h('div', { class: 'insight-settings bare' });
    const known = catalogue({ root: `/api/v1/projects/${site.id}`, project: site });
    const properties = { event: [], person: [] };
    const form = formFields((field, { shape = false, focus = null } = {}) => { if (shape) redraw(focus ?? field); });
    const { condition } = conditionFields(form, { known, suggest: suggestions(lists), properties });
    function redraw(focus = null) {
      box.replaceChildren(h('ul', { class: 'conditions' }, list.map((_, i) => condition('si', list, i, '', 'si.ajouter'))), lists,
        list.length < LIMITS.filters ? form.act('si.ajouter', 'Ajouter une condition', () => list.push(blankCondition()), `si.${list.length}.quoi`) : '');
      if (focus) box.querySelector(`[name="${CSS.escape(focus)}"]`)?.focus();
    }
    Promise.all(['event', 'person', 'cohort', 'group'].map((on) => known.properties(on).then((found) => { properties[on] = found; }))).then(() => { if (box.isConnected) redraw(document.activeElement?.getAttribute('name')); });
    redraw();
    return { box, add: () => { list.push(blankCondition()); redraw(); }, read: () => {
      const ready = list.map(conditionOf);
      if (ready.includes(null)) throw new Error('Complétez chaque condition, ou retirez-la.');
      return ready;
    } };
  }
  function conditionsDialog(site, title, filters, done) {
    const editor = conditionsEditor(site, filters);
    if (!filters.length) editor.add();
    const { box } = dialog(title, [h('p', { class: 'hint flush', text: 'Elles s’ajoutent à celles de chaque analyse. Sur un site mesuré sans bandeau, une condition ferme les tuiles.' }), editor.box],
      { submit: 'Appliquer', run: () => { const next = editor.read(); return () => done(next); } });
    box.querySelector('select')?.focus();
  }

  function tileDialog(tile) {
    const [at] = seat(tile.id);
    const mine = tile.insight && insights.get(tile.insight);
    const own = tile.own ?? {};
    const width = choice('largeur', WIDTHS, tile.width); const height = choice('hauteur', HEIGHTS, tile.height);
    const group = content.groups.length > 1 ? choice('groupe', content.groups.map((one, i) => [i, one.name || (i ? `Groupe ${i + 1}` : 'Général')]), at) : null;
    const custom = typeof own.period === 'object';
    const period = choice('periode', [['', 'Celle du tableau ou de l’analyse'], ...PERIODS], custom ? 'custom' : own.period ?? '');
    const day = (key, ago) => h('input', { class: 'field', type: 'date', name: key, value: custom ? own.period[key] : toDay(new Date(Date.now() - ago * 86_400_000)) });
    const from = day('from', 29); const to = day('to', 0);
    const days = h('div', { class: 'pair' }, labelled('Du', from), labelled('Au', to));
    // Celui d'une rétention fait partie de sa question : aucun réglage ne le change.
    const paced = mine?.query?.kind !== 'retention';
    const interval = choice('decoupage', INTERVALS, own.interval ?? '');
    const spell = () => { days.hidden = period.value !== 'custom'; };
    period.addEventListener('change', spell);
    spell();
    const alone = h('input', { type: 'checkbox', name: 'seule', checked: Boolean(own.alone) });
    const site = mine ? siteOf(mine.project_id) : null;
    const editor = mine && !site.exempt_mode ? conditionsEditor(site, own.filters ?? []) : null;
    dialog('Réglages de la tuile', [
      h('div', { class: 'pair' }, labelled('Largeur', width), labelled('Hauteur', height)),
      group ? labelled('Groupe', group) : null,
      ...(mine ? [labelled('Période de cette tuile', period), days, paced ? labelled('Découpage', interval) : null] : []),
      ...(editor ? [h('div', { class: 'dialog-part' }, h('h3', { text: 'Conditions de cette tuile' }), editor.box)] : []),
      mine && (own.alone || content.settings?.filters?.length) ? h('label', { class: 'check' }, alone, h('span', { text: 'Ne pas appliquer les conditions du tableau à cette tuile' })) : null,
    ], { submit: 'Appliquer', run: () => {
      const next = { width: Number(width.value), height: height.value };
      if (mine) {
        const filters = editor ? editor.read() : own.filters ?? [];
        if (period.value === 'custom' && !(validDay(from.value) && validDay(to.value) && from.value <= to.value)) throw new Error('Donnez deux dates, la première avant la seconde.');
        const span = period.value === 'custom' ? { from: from.value, to: to.value } : period.value;
        next.own = { ...(span ? { period: span } : {}), ...(paced && interval.value ? { interval: interval.value } : {}), ...(filters.length ? { filters } : {}), ...(alone.checked ? { alone: true } : {}) };
      }
      const target = group ? Number(group.value) : at;
      return () => commit((one) => {
        const [g, i] = seat(tile.id);
        Object.assign(one.groups[g].tiles[i], next);
        if (target !== g) one.groups[target].tiles.push(...one.groups[g].tiles.splice(i, 1));
      }, { focus: `tuile.${tile.id}` });
    } });
  }

  /** Ajoute des tuiles à la fin d'un groupe, et y amène l'écran. */
  function append(tiles, at) {
    commit((next) => { next.groups[at].tiles.push(...tiles); }, { focus: `tuile.${tiles[0].id}` });
    announce(tiles.length > 1 ? `${tiles.length} tuiles ajoutées.` : spot(tiles[0].id));
    cards.get(tiles[0].id).el.scrollIntoView({ block: 'nearest' });
  }
  const whereTo = () => (content.groups.length > 1 ? choice('groupe', content.groups.map((one, i) => [i, one.name || (i ? `Groupe ${i + 1}` : 'Général')]), content.groups.length - 1) : null);
  const index = (group) => (group ? Number(group.value) : 0);

  function textDialog(tile = null) {
    const text = h('textarea', { class: 'field', name: 'texte', rows: 8, maxlength: 2000 });
    text.value = tile?.text ?? '';
    const group = tile ? null : whereTo();
    dialog(tile ? 'Modifier le texte' : 'Ajouter un texte', [labelled('Texte', text, '# Titre, - liste, **gras**, *italique*, [un lien](https://exemple.fr)'), group ? labelled('Groupe', group) : null], {
      submit: tile ? 'Appliquer' : 'Ajouter', run: () => {
        const said = text.value.trim();
        if (!said) throw new Error('Écrivez un texte.');
        return () => (tile ? alter(tile.id, (one) => { one.text = said; }) : append([{ id: fresh('t'), width: 3, height: 'small', text: said }], index(group)));
      },
    });
    text.focus();
  }
  function linkDialog(tile = null) {
    const label = h('input', { class: 'field', name: 'libelle', maxlength: 100, autocomplete: 'off', value: tile?.link.label ?? '', placeholder: 'Ouvrir la boutique…' });
    const to = h('input', { class: 'field', name: 'adresse', type: 'url', maxlength: 2000, autocomplete: 'off', value: tile?.link.url ?? '', placeholder: 'https://…' });
    const soft = h('input', { type: 'checkbox', name: 'discret', checked: Boolean(tile?.link.quiet) });
    const group = tile ? null : whereTo();
    dialog(tile ? 'Modifier le lien' : 'Ajouter un lien', [labelled('Texte du bouton', label), labelled('Adresse', to, 'Une page web (https://…) ou une adresse e-mail (mailto:…).'), h('label', { class: 'check' }, soft, h('span', { text: 'Bouton discret' })), group ? labelled('Groupe', group) : null], {
      submit: tile ? 'Appliquer' : 'Ajouter', run: () => {
        const link = { label: label.value.trim(), url: to.value.trim(), ...(soft.checked ? { quiet: true } : {}) };
        if (!link.label) throw new Error('Écrivez le texte du bouton.');
        if (!safeUrl(link.url)) throw new Error('Donnez une adresse complète, par exemple https://exemple.fr.');
        return () => (tile ? alter(tile.id, (one) => { one.link = link; }) : append([{ id: fresh('t'), width: 2, height: 'small', link }], index(group)));
      },
    });
    label.focus();
  }

  function insightDialog() {
    const group = whereTo();
    const list = h('div', { class: 'picks', role: 'group', 'aria-label': 'Analyses' });
    const more = h('button', { class: 'link', type: 'button', text: 'Afficher la suite', hidden: true });
    const chosen = new Map();
    const here = new Set(tilesOf(content).map((tile) => tile.insight));
    const sites = access.sites.length > 1 ? choice('site', access.sites.map((one) => [one.id, one.name]), project.id) : null;
    const search = h('input', { class: 'field', type: 'search', name: 'chercher', autocomplete: 'off', placeholder: 'Chercher…', 'aria-label': 'Chercher une analyse par son nom' });
    const site = () => Number(sites?.value ?? project.id);
    let asked = 0; let cursor = null; let timer = null;
    async function load(next = null) {
      const mine = ++asked;
      try {
        const q = search.value.trim();
        const page = await api(`/api/v1/projects/${site()}/insights?limit=30${q ? `&q=${encodeURIComponent(q)}` : ''}${next ? `&cursor=${encodeURIComponent(next)}` : ''}`);
        if (mine !== asked) return;
        if (!next) list.replaceChildren();
        list.append(...page.insights.map((one) => h('label', { class: 'check' }, h('input', { type: 'checkbox', checked: chosen.has(one.id), onchange: (event) => { if (event.target.checked) chosen.set(one.id, one); else chosen.delete(one.id); } }),
          h('span', {}, one.name, here.has(one.id) ? h('small', { text: 'Déjà dans ce tableau' }) : null))));
        cursor = page.next_cursor;
        more.hidden = !cursor;
        if (!list.children.length) list.replaceChildren(h('p', { class: 'hint flush', text: q ? fr(`Aucune analyse ne contient « ${q} ».`) : 'Ce site n’a pas encore d’analyse enregistrée.' }));
      } catch (error) { if (mine === asked) list.replaceChildren(h('p', { class: 'error', text: error.message })); }
    }
    more.addEventListener('click', () => load(cursor));
    sites?.addEventListener('change', () => load());
    search.addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(load, 300); });
    dialog('Ajouter des analyses', [
      sites ? labelled('Site', sites) : null, search, list, more,
      h('p', { class: 'hint flush' }, 'Celle qu’il vous faut n’existe pas ? ', h('a', { href: `#p/${project.id}/analyses`, text: 'Créez-la dans Analyses' }), ' : son bouton « Ajouter à un tableau » la mettra ici.'),
      group ? labelled('Groupe', group) : null,
    ], { submit: 'Ajouter', run: () => {
      if (!chosen.size) throw new Error('Cochez au moins une analyse.');
      if (tilesOf(content).length + chosen.size > LIMITS.tiles) throw new Error(`Un tableau montre ${LIMITS.tiles} tuiles au plus.`);
      return () => {
        // Sa définition arrive avec l'enregistrement : d'ici là, la tuile a déjà son nom.
        for (const one of chosen.values()) if (!insights.has(one.id)) insights.set(one.id, { ...one, project: siteOf(one.project_id).name, query: null, state: 'waiting' });
        append([...chosen.keys()].map((id) => ({ id: fresh('t'), width: 3, height: 'medium', insight: id })), index(group));
      };
    } });
    load();
  }

  function sendDialog(tile, moving) {
    const picker = boardPicker(access, project, saved.id);
    dialog(moving ? 'Déplacer vers un autre tableau' : 'Copier vers un autre tableau', [picker.el], { submit: moving ? 'Déplacer' : 'Copier', run: async () => {
      const target = await picker.send({ ...copyOf(tile), id: fresh('t') });
      return () => {
        if (moving) { const [at, i] = seat(tile.id); commit((one) => { one.groups[at].tiles.splice(i, 1); }, { focus: 'ajouter.analyse' }); }
        announce(`Tuile ${moving ? 'déplacée' : 'copiée'} dans « ${target.name} ».`);
        setStatus(fr(`${moving ? 'Déplacée' : 'Copiée'} dans « ${target.name} »`));
      };
    } });
  }

  /** Tuiles qu'une copie peut reprendre : ni fermées, ni sans analyse. */
  function movable() {
    const next = copyOf(content);
    for (const group of next.groups) group.tiles = group.tiles.filter((tile) => !tile.closed && (!tile.insight || insights.has(tile.insight)));
    return next;
  }
  async function duplicate() {
    const next = movable();
    const left = tilesOf(content).length - tilesOf(next).length;
    try {
      const done = await api(urlOf(project.id), { method: 'POST', body: { name: `${cut(name, 92)} (copie)`, content: next } });
      if (ctx.stale()) return;
      if (left) sessionStorage.setItem('synalyse.dit', `Copie faite, sans ${count(left, 'tuile fermée ou supprimée', 'tuiles fermées ou supprimées')}.`);
      location.hash = `#p/${project.id}/tableaux?id=${done.id}&modifier=oui`;
    } catch (error) { wrong.textContent = error.message; }
  }
  function duplicateFor() {
    const sites = access.sites.filter((one) => one.id !== project.id && access.writes(one));
    const site = choice('site', sites.map((one) => [one.id, one.name]), sites[0].id);
    dialog('Dupliquer pour un autre site', [
      labelled('Site', site),
      h('p', { class: 'hint flush', text: 'Les analyses de ce tableau sont recopiées sur l’autre site, avec ses chiffres à lui. Celles qui suivent un objectif restent ici : chaque site a les siens.' }),
    ], { submit: 'Dupliquer', run: async () => {
      const to = sites.find((one) => String(one.id) === site.value);
      const next = movable();
      const made = []; let left = tilesOf(content).length - tilesOf(next).length;
      for (const group of next.groups) {
        group.tiles = group.tiles.filter((tile) => {
          const one = insights.get(tile.insight);
          if (!one || one.project_id !== project.id) return true;
          const fits = one.query && !citesGoal(one.query) && (!to.exempt_mode || fitsExempt(one.query));
          if (!fits) { left += 1; return false; }
          delete tile.insight;
          if (to.exempt_mode) delete tile.own?.filters;
          made.push({ tile: tile.id, name: one.name, query: one.query });
          return true;
        });
      }
      if (to.exempt_mode) delete next.settings?.filters;
      const done = await api(urlOf(to.id), { method: 'POST', body: { name, content: next, insights: made } });
      if (left) sessionStorage.setItem('synalyse.dit', `${count(left, 'tuile n’a pas été reprise', 'tuiles n’ont pas été reprises')} : ${to.exempt_mode ? 'objectifs, conditions et répartitions' : 'les objectifs'} ne passent pas d’un site à l’autre.`);
      return () => { if (!ctx.stale()) location.hash = `#p/${to.id}/tableaux?id=${done.id}`; };
    } });
  }
  function remove() {
    const only = cited().filter((one) => !one.elsewhere && access.writes(siteOf(one.project_id)));
    const too = h('input', { type: 'checkbox', name: 'analyses' });
    dialog(fr(`Supprimer « ${name} » ?`), [
      h('p', { class: 'hint flush', text: 'Le tableau disparaît pour tout le monde. Ses analyses restent enregistrées.' }),
      only.length ? h('label', { class: 'check' }, too, h('span', { text: only.length > 1 ? `Supprimer aussi les ${only.length} analyses qu’aucun autre tableau ne montre` : 'Supprimer aussi l’analyse qu’aucun autre tableau ne montre' })) : null,
    ], { submit: 'Supprimer', danger: true, run: async () => {
      await api(`${url}${too.checked ? '?insights=true' : ''}`, { method: 'DELETE' });
      return () => { if (!ctx.stale()) location.hash = `#p/${project.id}/tableaux`; };
    } });
  }

  // ——— En modification, sous les tuiles : ce qu'on peut ajouter ———

  function drawAdds() {
    adds.hidden = !editing;
    const full = tilesOf(content).length >= LIMITS.tiles;
    adds.replaceChildren(button('ajouter.analyse', 'Ajouter des analyses', insightDialog, { disabled: full, class: 'btn' }), button('ajouter.texte', 'Ajouter un texte', () => textDialog(), { disabled: full }), button('ajouter.lien', 'Ajouter un lien', () => linkDialog(), { disabled: full }),
      button('ajouter.groupe', 'Ajouter un groupe', () => {
        const id = fresh('g');
        commit((next) => { next.groups.push({ id, name: '', tiles: [] }); }, { focus: `groupe.${id}` });
      }, { disabled: content.groups.length >= LIMITS.groups }),
      content.groups.length > 1 ? h('label', { class: 'check' }, h('input', { type: 'checkbox', name: 'onglets', checked: Boolean(content.tabs), onchange: (event) => { const on = event.target.checked; commit((next) => { next.tabs = on; }, { focus: 'onglets' }); } }), h('span', { text: 'Montrer un groupe à la fois, par onglets' })) : '');
  }

  if (!content.groups.length) content.groups.push({ id: 'g1', name: '', tiles: [] });
  draw({ ask: true });
  const said = sessionStorage.getItem('synalyse.dit');
  if (said) { sessionStorage.removeItem('synalyse.dit'); wrong.textContent = said; }
}
