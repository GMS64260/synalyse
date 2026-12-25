// Cohortes d'un site (docs/cohortes.md) : leur liste, l'une d'elles avec ses personnes, et l'éditeur de leurs règles.

import { blankCondition } from './definition.js';
import { dialog, entry, menu } from './dialogue.js';
import { append, following, personRow } from './fiche.js';
import { catalogue, cohortsOf, conditionFields, formFields, suggestions, targetFields } from './fields.js';
import { personLine, seenAt } from './personnes.js';
import { EVERY, MOST_RULES, RULE_KINDS, TIMES_OPS, WHENS, kindKey, modelRules, ruleDraft, ruleText, rulesDraft, rulesOf, turnable } from './regles.js';
import { api, count, decoded, firstColumn, fr, h, keepingPlace, nf, packed, parcels, typedDates, typedNames, unpacked } from './ui.js';

const LIST = 100;
/** Ce qu'une demande range dans une liste, au plus : des personnes (src/api/cohorts.rs), et des octets, un peu moins que ce
 *  que le serveur accepte (src/body.rs). */
const AT_ONCE = 10_000;
const BYTES_AT_ONCE = 1_000_000;
/** Un fichier plus lourd n'est pas une liste d'identifiants. */
const MOST_FILE = 20_000_000;
/** Conditions de ce qu'une règle vise, au plus. */
const MOST_CONDITIONS = 10;
const WHAT = [['event', 'Un événement'], ['page', 'Une page'], ['goal', 'Un objectif'], ['site', 'Une visite']];
const UNITS = [['minute', 'minutes'], ['hour', 'heures'], ['day', 'jours']];
const when = (instant) => seenAt.format(new Date(instant));
const people = (n) => count(n, 'personne', 'personnes');

/** Les vues de la section : les personnes une à une, ce qui les réunit, et les groupes où elles sont. */
export const peopleTabs = (ctx, current) => h('nav', { class: 'tabs board-tabs', 'aria-label': 'Utilisateurs' }, [['personnes', 'Personnes'], ['cohortes', 'Cohortes'], ['groupes', 'Groupes']].map(([key, text]) => h('a', {
  href: ctx.href({ vue: key === 'personnes' ? null : key, c: null, g: null, type: null, v: null, q: null, edit: null, def: null }), 'aria-current': key === current ? 'page' : null, text,
})));

const at = (ctx, id, more = {}) => ctx.href({ vue: 'cohortes', c: id, q: null, edit: null, def: null, ...more });
const back = (ctx) => h('a', { class: 'back', href: at(ctx, null), text: 'Toutes les cohortes' });

/** Écran des cohortes. `ctx` : le cadre de app.js ; `edit` : on peut les créer et les modifier. */
export async function renderCohorts(ctx, body, edit) {
  const { params, root } = ctx;
  const id = params.get('c');
  try {
    // Leurs noms d'abord : une règle peut en citer une autre.
    const [cohorts, { goals }] = await Promise.all([cohortsOf(root), api(`${root}/goals`)]);
    if (ctx.stale()) return;
    if (!id) return listScreen(ctx, body, cohorts, goals, edit);
    if (id === 'nouvelle' && edit) return editor(ctx, body, null, cohorts, goals);
    const cohort = await api(`${root}/cohorts/${encodeURIComponent(id)}`);
    if (ctx.stale()) return;
    if (params.has('edit') && edit && cohort.rules) return editor(ctx, body, cohort, cohorts, goals);
    await page(ctx, body, cohort, goals, edit);
  } catch (error) {
    if (ctx.stale()) return;
    if (id && (error.status === 404 || error.status === 400)) return body.replaceChildren(h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: 'Cohorte introuvable' }), h('p', { text: 'Elle a été supprimée, ou vous n’y avez pas accès.' }),
      h('div', { class: 'row-actions' }, h('a', { class: 'btn', href: at(ctx, null), text: 'Toutes les cohortes' }))));
    ctx.fail(body)(error);
  }
}

// ——— Liste ———

/** Où en est son calcul, ou son remplissage, en quelques mots. */
const freshness = (one) => (one.pending ? (one.kind === 'list' ? 'Se remplit encore…' : 'Calcul en cours…')
  : one.error ? 'Le dernier calcul n’a pas abouti' : one.kind === 'list' ? `Modifiée le ${when(one.updated_at)}` : `Calculée le ${when(one.computed_at)}`);
/** Ses personnes ont été connues au moins une fois : d'ici là, leur nombre ne veut rien dire. */
const known = (one) => one.kind === 'list' || Boolean(one.computed_at);
/** Ce qui la réunit : sa règle si elle n'en a qu'une, sinon leur nombre. */
function gist({ kind, rules }, goals) {
  if (kind === 'list') return 'Liste tenue à la main';
  const all = rules?.groups.flatMap((group) => group.rules) ?? [];
  return !all.length ? 'Règles d’une version plus récente de Synalyse' : all.length === 1 ? `Celles qui ${ruleText(all[0], goals)}` : count(all.length, 'règle', 'règles');
}

async function listScreen(ctx, body, cohorts, goals, edit) {
  const row = (one) => h('li', {}, h('strong', {}, h('a', { href: at(ctx, one.id), text: one.name }), h('span', { class: 'sub', text: fr(gist(one, goals)) })),
    h('span', { class: 'fig' }, h('b', { text: known(one) ? people(one.people) : '—' })),
    h('span', { class: 'fig', text: one.note }), h('span', { class: 'fig', text: freshness(one) }));
  const rows = h('ul', { class: 'lines' });
  const none = h('p', { class: 'empty', role: 'status' });
  const draw = (q = '') => {
    const found = cohorts.filter((one) => one.name.toLocaleLowerCase('fr').includes(q.toLocaleLowerCase('fr')));
    rows.replaceChildren(...found.map(row));
    none.hidden = found.length > 0;
    none.textContent = fr(q ? `Aucun nom ne contient « ${q} ».` : 'Aucune cohorte. Une cohorte réunit les personnes qui se ressemblent : les fidèles, les nouvelles, celles qui ne viennent plus. Elle sert ensuite dans vos analyses.');
  };
  draw();
  const models = h('ul', { class: 'models' });
  const offered = h('h2', { class: 'part-title', hidden: true, text: 'Partir d’un modèle' });
  body.replaceChildren(...[peopleTabs(ctx, 'cohortes'),
    h('div', { class: 'toolbar' }, edit ? h('a', { class: 'btn', href: at(ctx, 'nouvelle'), text: 'Nouvelle cohorte' }) : null,
      edit ? h('button', { class: 'btn quiet', type: 'button', text: 'Nouvelle liste', onclick: () => nameDialog('Nouvelle liste', 'Créer', { hint: 'Vous choisissez ses personnes une à une, ou par leurs identifiants.' }, (named) => create(ctx, named)) }) : null,
      cohorts.length > 10 ? h('input', { class: 'field', type: 'search', name: 'q', 'aria-label': 'Chercher une cohorte par son nom', placeholder: 'Chercher…', autocomplete: 'off', oninput: (event) => draw(event.target.value.trim()) }) : null),
    h('section', { class: 'slab', 'aria-label': 'Cohortes' }, rows, none), offered, models].filter(Boolean));
  if (cohorts.some((one) => one.pending)) follow(ctx, async () => {
    const next = await cohortsOf(ctx.root);
    if (ctx.stale()) return true;
    cohorts.splice(0, cohorts.length, ...next);
    keepingPlace(rows, () => draw(body.querySelector('[name="q"]')?.value.trim()));
    return !next.some((one) => one.pending);
  });
  if (!edit) return;
  const events = await catalogue(ctx).events();
  if (ctx.stale()) return;
  models.append(...modelRules(goals, events).map(([name, why, rules]) => h('li', {}, h('a', { href: at(ctx, 'nouvelle', { def: packed({ name, rules }) }), text: fr(name) }), h('span', { text: fr(why) }))));
  offered.hidden = false;
}

/** Redemande jusqu'à ce que `look` rende vrai, de moins en moins souvent, tant que l'écran est là. */
function follow(ctx, look, wait = 1500) {
  setTimeout(async () => {
    if (ctx.stale()) return;
    const over = document.visibilityState === 'visible' && await look().catch(() => false);
    if (!over) follow(ctx, look, Math.min(wait * 1.4, 15_000));
  }, wait);
}

// ——— Créer, nommer, supprimer ———

/** Demande un nom et une note. `send({ name, note })` rend ce qu'il faut faire une fois la fenêtre fermée. */
function nameDialog(title, submit, { name = '', note = '', hint = '' }, send) {
  const field = h('input', { class: 'field', name: 'nom', maxlength: 100, autocomplete: 'off', value: name });
  const about = h('textarea', { class: 'field', name: 'note', rows: 2, maxlength: 500 }, note);
  dialog(title, [hint ? h('p', { class: 'hint', text: hint }) : null, h('label', {}, 'Nom', field), h('label', {}, 'Note, facultative', about)], { submit, run: () => {
    if (!field.value.trim()) { field.focus(); throw new Error('Donnez-lui un nom.'); }
    return send({ name: field.value.trim(), note: about.value.trim() });
  } });
  field.focus();
}
async function create(ctx, content) {
  const done = await api(`${ctx.root}/cohorts`, { method: 'POST', body: content });
  return () => { if (!ctx.stale()) location.hash = at(ctx, done.id); };
}

function removal(ctx, cohort) {
  const { insights, dashboards } = cohort.used_by;
  const cited = [insights ? count(insights, 'analyse', 'analyses') : '', dashboards ? count(dashboards, 'tableau de bord', 'tableaux de bord') : ''].filter(Boolean).join(' et ');
  const several = insights + dashboards > 1;
  dialog(fr(`Supprimer « ${cohort.name} » ?`), [h('p', { text: 'Ses personnes ne changent pas : seul ce qui les réunit disparaît.' }),
    cited ? h('p', { text: `${cited} ${several ? 'la lisent et demanderont' : 'la lit et demandera'} d’en choisir une autre.` }) : null],
  { submit: 'Supprimer', danger: true, run: async () => {
    await api(`${ctx.root}/cohorts/${cohort.id}`, { method: 'DELETE' });
    return () => { if (!ctx.stale()) location.hash = at(ctx, null); };
  } });
}

// ——— Une cohorte et ses personnes ———

/** Ses règles, en toutes lettres. */
function rulesList({ match, groups }, goals) {
  const one = (group) => h('ul', { class: 'rules' }, group.rules.map((rule) => h('li', { text: fr(ruleText(rule, goals)) })));
  const heading = (group) => (group.rules.length < 2 ? 'Les personnes qui' : `Les personnes qui remplissent ${group.match === 'any' ? 'au moins une de ces règles' : 'toutes ces règles'}`);
  return groups.flatMap((group, i) => [i ? h('p', { class: 'rules-or', text: match === 'any' ? 'ou' : 'et aussi' }) : null, h('p', { class: 'hint', text: `${heading(group)} :` }), one(group)]).filter(Boolean);
}

/** Ce qui s'en sert, en une phrase ; vide si rien ne la lit. */
const usedBy = ({ cohorts, insights, dashboards }) => [insights ? count(insights, 'analyse', 'analyses') : '', dashboards ? count(dashboards, 'tableau de bord', 'tableaux de bord') : '', ...cohorts.map((one) => `la cohorte « ${one.name} »`)].filter(Boolean).join(', ');

/** Une analyse des visites de ses personnes. */
const activity = (cohort) => packed({ kind: 'trends', series: [{ id: 'A', math: 'visitors' }], period: '90d', interval: 'week', where: { groups: [{ filters: [{ on: 'cohort', key: String(cohort.id), op: 'is', values: ['in'] }] }] } });

async function page(ctx, body, cohort, goals, edit) {
  const { root } = ctx;
  const url = `${root}/cohorts/${cohort.id}`;
  const manual = cohort.kind === 'list';
  const q = (ctx.params.get('q') || '').trim();
  const listUrl = `${root}/visitors?limit=${LIST}&cohort=${cohort.id}${q ? `&q=${encodeURIComponent(q)}` : ''}`;
  const first = await api(listUrl);
  if (ctx.stale()) return;
  const said = h('p', { class: 'hint told', role: 'status' });
  const refused = h('p', { class: 'problem alone', role: 'alert' });
  const missed = h('p', { class: 'problem alone', role: 'alert' });
  const title = h('h2', { class: 'insight-name', tabindex: '-1' });
  const facts = h('dl', { class: 'facts' });

  /** Son nom, ses chiffres, et pourquoi le dernier calcul n'a pas abouti. */
  const drawFacts = () => {
    const uses = usedBy(cohort.used_by);
    const fact = (name, value) => h('div', {}, h('dt', { text: name }), h('dd', { text: fr(value) }));
    title.textContent = cohort.name;
    facts.replaceChildren(...[fact('Personnes', known(cohort) ? nf.format(cohort.people) : '—'),
      manual ? fact('Genre', cohort.pending ? 'Liste tenue à la main, qui se remplit encore…' : 'Liste tenue à la main')
        : fact('Calculée', cohort.pending ? 'Calcul en cours…' : known(cohort) ? `le ${when(cohort.computed_at)}, puis chaque heure` : 'Pas encore'),
      uses ? fact('Utilisée par', uses) : null, cohort.note ? fact('Note', cohort.note) : null].filter(Boolean));
    missed.textContent = cohort.error && !cohort.pending ? fr(`Le dernier calcul n’a pas abouti : ${cohort.error}${!manual && known(cohort) ? ' Elle garde les personnes du précédent.' : ''}`) : '';
  };

  const row = (person) => {
    const line = personRow(ctx, person);
    if (!manual || !edit) return line;
    const drop = h('button', { class: 'link', type: 'button', text: 'Retirer', 'aria-label': fr(`Retirer ${person.user || 'ce visiteur'} de la liste`), onclick: async () => {
      if (drop.getAttribute('aria-disabled')) return;
      drop.setAttribute('aria-disabled', 'true');
      refused.textContent = '';
      try {
        const done = await api(`${url}/people`, { method: 'POST', body: { remove: [person.id] } });
        if (ctx.stale()) return;
        cohort.people = done.people;
        drawFacts();
        const next = line.nextElementSibling ?? line.previousElementSibling;
        line.remove();
        said.textContent = `Retirée. ${done.people ? `Il en reste ${nf.format(done.people)}.` : 'La liste est vide.'}`;
        (next?.querySelector('button') ?? body.querySelector('[name="ajouter"]'))?.focus();
        // La dernière ligne montrée est partie : la suite, s'il y en a une, prend sa place.
        if (!next) await reread();
      } catch (error) { refused.textContent = error.message; drop.removeAttribute('aria-disabled'); }
    } });
    line.classList.add('with-act');
    line.append(drop);
    return line;
  };
  const input = h('input', { class: 'field', type: 'search', name: 'q', value: q, placeholder: 'Identifiant ou numéro…', 'aria-label': 'Rechercher parmi ses personnes', autocomplete: 'off', spellcheck: 'false' });
  const search = h('form', { class: 'toolbar', role: 'search', onsubmit: (event) => { event.preventDefault(); ctx.update({ q: input.value.trim() || null }); } },
    input, h('button', { class: 'btn quiet', type: 'submit', text: 'Rechercher' }), q ? h('a', { class: 'btn quiet', href: ctx.href({ q: null }), text: 'Tout afficher' }) : null);
  const rows = h('ul', { class: 'recs' });
  const none = h('p', { class: 'empty' });
  const rest = h('div', {});
  const crowd = h('div', {}, search, h('section', { class: 'slab' }, rows, none), rest);
  /** Pourquoi personne n'est montré. */
  const nobody = () => (q ? `Aucune de ses personnes ne correspond à « ${q} ».`
    : cohort.pending && (manual || !known(cohort)) ? 'Ses personnes arrivent dans quelques secondes.'
      : manual ? 'Cette liste est vide. Ajoutez des personnes par leur identifiant, ou depuis la fiche de chacune.'
        : known(cohort) ? 'Personne ne remplit ces règles pour l’instant.' : 'Ses personnes ne sont pas encore connues : aucun calcul n’a abouti.');
  const drawPeople = ({ visitors, next_cursor: cursor }) => keepingPlace(crowd, () => {
    rows.replaceChildren(...visitors.map(row));
    rows.hidden = !visitors.length;
    none.hidden = visitors.length > 0;
    none.textContent = fr(nobody());
    search.hidden = !q && !cursor && visitors.length < 10;
    rest.replaceChildren(...[following(cursor, 'Voir les suivantes', async (from) => {
      const next = await api(`${listUrl}&cursor=${encodeURIComponent(from)}`);
      append(rows, next.visitors.map(row));
      return next.next_cursor;
    })].filter(Boolean));
  });

  /** Relit la cohorte et ses personnes sur place, sans déplacer le clavier. `told` : ce qui vient de réussir. */
  async function reread(told = '') {
    if (told) said.textContent = fr(told);
    refused.textContent = '';
    try {
      const [next, list] = await Promise.all([api(url), api(listUrl)]);
      if (ctx.stale()) return;
      Object.assign(cohort, next);
      drawFacts();
      drawPeople(list);
      watch();
    } catch (error) { if (!ctx.stale()) refused.textContent = error.message; }
  }
  let watching = false;
  /** Suit un calcul demandé jusqu'à sa fin, puis montre ce qu'il a trouvé. */
  function watch() {
    if (!cohort.pending || watching) return;
    watching = true;
    follow(ctx, async () => {
      if ((await api(url)).pending) return ctx.stale();
      watching = false;
      await reread();
      if (!ctx.stale() && !cohort.error && !cohort.pending) said.textContent = fr(`${manual ? 'Liste remplie' : 'Calcul terminé'} : ${people(cohort.people)}.`);
      return true;
    });
  }

  drawFacts();
  drawPeople(first);
  body.replaceChildren(back(ctx),
    h('div', { class: 'insight-head' }, title, h('div', { class: 'insight-actions' },
      edit && manual ? h('button', { class: 'btn', type: 'button', name: 'ajouter', text: 'Ajouter des personnes', onclick: () => addDialog(ctx, cohort, reread) }) : null,
      edit && cohort.rules ? h('a', { class: 'btn', href: at(ctx, cohort.id, { edit: '1' }), text: 'Modifier' }) : null,
      h('a', { class: 'btn quiet', href: `#p/${ctx.project.id}/analyses?def=${activity(cohort)}`, text: 'Suivre son activité' }),
      edit ? menu('Plus', 'Autres actions pour cette cohorte', () => [
        manual ? entry('Renommer…', () => nameDialog('Renommer', 'Enregistrer', cohort, async (named) => { await api(url, { method: 'PATCH', body: named }); return () => reread('Enregistrée.'); })) : null,
        cohort.rules && !cohort.pending ? entry('Recalculer maintenant', async () => { try { await api(`${url}/refresh`, { method: 'POST' }); await reread('Calcul demandé.'); } catch (error) { refused.textContent = error.message; } }) : null,
        manual || !known(cohort) ? null : entry('Figer en liste…', () => nameDialog('Figer en liste', 'Créer la liste', { name: `${cohort.name.slice(0, 80)} (liste)`, hint: 'Une liste garde les personnes d’aujourd’hui, quoi qu’elles fassent ensuite.' }, (named) => create(ctx, { ...named, from: { cohort: cohort.id } }))),
        entry('Supprimer…', () => removal(ctx, cohort), { class: 'danger' }),
      ], { name: 'plus' }) : null)),
    said, refused, missed,
    h('section', { class: 'slab funnel' }, facts, ...(cohort.rules ? rulesList(cohort.rules, goals) : manual ? [] : [h('p', { class: 'hint', text: 'Ses règles ont été écrites par une version plus récente de Synalyse : mettez-la à jour pour les lire.' })])),
    h('h2', { class: 'part-title', text: 'Ses personnes' }), crowd);
  watch();
}

// ——— Ajouter des personnes à une liste ———

function addDialog(ctx, cohort, reread) {
  const text = h('textarea', { class: 'field', name: 'identifiants', rows: 8, spellcheck: 'false', autocomplete: 'off', placeholder: 'client-1024\nclient-2048' });
  const told = h('p', { class: 'hint', role: 'status' });
  const read = () => { const n = typedNames(text.value).length; told.textContent = n ? count(n, 'identifiant', 'identifiants') : ''; };
  text.addEventListener('input', read);
  const file = h('input', { type: 'file', class: 'field', accept: '.csv,.txt,.tsv,text/csv,text/plain', onchange: async () => {
    const [one] = file.files;
    if (!one) return;
    box.fail('');
    try {
      if (one.size > MOST_FILE) throw new Error('Ce fichier dépasse 20 Mo : ce n’est pas une liste d’identifiants.');
      const found = decoded(await one.arrayBuffer());
      if (found.includes('\0')) throw new Error('Ce fichier n’est pas du texte. Depuis un tableur, enregistrez-le en CSV.');
      text.value = firstColumn(found).join('\n');
      read();
    } catch (error) { file.value = ''; box.fail(error.message); }
  } });
  const box = dialog(fr(`Ajouter des personnes à « ${cohort.name} »`), [
    h('label', {}, 'Leurs identifiants, un par ligne', text, h('small', { text: 'Ceux que votre site donne à ses utilisateurs.' })),
    h('label', {}, 'Ou un fichier', file, h('small', { text: 'Texte ou CSV : la première colonne est lue, le fichier reste sur votre ordinateur.' })), told,
  ], { submit: 'Ajouter', run: async () => {
    const all = typedNames(text.value);
    if (!all.length) throw new Error('Donnez au moins un identifiant.');
    const parts = parcels(all, AT_ONCE, BYTES_AT_ONCE);
    let added = 0; let unknown = 0; let sent = 0;
    try {
      for (const part of parts) {
        if (parts.length > 1) told.textContent = `Envoi : ${nf.format(sent)} sur ${nf.format(all.length)}…`;
        const done = await api(`${ctx.root}/cohorts/${cohort.id}/people`, { method: 'POST', body: { add_users: part } });
        added += done.added; unknown += done.unknown; sent += part.length;
      }
    } catch (error) {
      // Ce qui est déjà rangé le reste : la page derrière le montre, et un nouvel essai ne le compte pas deux fois.
      read();
      if (sent) reread();
      throw error;
    }
    const already = all.length - added - unknown;
    return () => reread([added ? `${people(added)} ${added > 1 ? 'ajoutées' : 'ajoutée'}.` : 'Personne d’ajouté.', already > 0 ? `${people(already)} ${already > 1 ? 'y étaient' : 'y était'} déjà.` : '',
      unknown ? `${count(unknown, 'identifiant n’a', 'identifiants n’ont')} pas de fiche sur ce site.` : ''].filter(Boolean).join(' '));
  } });
  text.focus();
}

/** Range une personne dans des listes, ou l'en retire. */
export async function listsDialog(ctx, visitor, done) {
  const box = h('div', { class: 'picks' }, h('p', { class: 'hint', text: 'Lecture des listes…' }));
  const fresh = h('input', { class: 'field', name: 'nouvelle', maxlength: 100, autocomplete: 'off', placeholder: 'Son nom…' });
  const mine = new Set(visitor.cohorts.map((one) => one.id));
  const boxes = new Map();
  const opened = dialog('Ranger dans des listes', [box, h('label', {}, 'Ou dans une nouvelle liste', fresh)], { submit: 'Enregistrer', run: async () => {
    const send = (id, body) => api(`${ctx.root}/cohorts/${id}/people`, { method: 'POST', body });
    for (const [id, one] of boxes) if (one.checked !== mine.has(id)) { await send(id, one.checked ? { add: [visitor.id] } : { remove: [visitor.id] }); if (one.checked) mine.add(id); else mine.delete(id); }
    if (fresh.value.trim()) {
      const { id } = await api(`${ctx.root}/cohorts`, { method: 'POST', body: { name: fresh.value.trim() } });
      fresh.value = '';
      await send(id, { add: [visitor.id] });
    }
    return () => done('plus');
  } });
  try {
    const lists = (await cohortsOf(ctx.root)).filter((one) => one.kind === 'list');
    box.replaceChildren(...lists.map((one) => {
      const check = h('input', { type: 'checkbox', checked: mine.has(one.id) });
      boxes.set(one.id, check);
      return h('label', { class: 'check' }, check, h('span', {}, one.name, h('small', { text: people(one.people) })));
    }));
    box.hidden = !lists.length;
    if (!box.contains(document.activeElement)) (box.querySelector('input') ?? fresh).focus();
  } catch (error) { box.replaceChildren(); opened.fail(error.message); }
}

// ——— Éditeur de règles ———

/** Ce que l'écran tenait à cette étape de l'historique : un rechargement et le bouton Retour le retrouvent. */
const heldHere = (id) => (history.state?.cohort?.id === id ? history.state.cohort : null);

function editor(ctx, body, saved, cohorts, goals) {
  const { root, params } = ctx;
  const id = saved?.id ?? null;
  const model = saved ? null : unpacked(params.get('def') ?? '');
  const start = () => {
    try { return { name: saved?.name ?? model?.name ?? '', note: saved?.note ?? '', draft: rulesDraft(saved?.rules ?? model?.rules ?? { groups: [{ rules: [{ kind: 'did', when: { days: 30 } }] }] }) }; } catch {
      return { name: '', note: '', draft: rulesDraft({ groups: [{ rules: [undefined] }] }) };
    }
  };
  const held = heldHere(id) ?? start();
  const { draft } = held;
  const error = h('p', { class: 'error', role: 'alert' });
  const todo = h('p', { class: 'todo', role: 'status' });
  const settings = h('section', { class: 'slab insight-settings rule-editor', 'aria-label': 'Règles' });
  const lists = h('div', { hidden: true });
  const total = h('p', { class: 'cohort-total', role: 'status' });
  const recent = h('ul', { class: 'crowd' });
  const latest = h('details', { class: 'latest', hidden: true, open: matchMedia('(min-width: 861px)').matches }, h('summary', { text: 'Les dernières venues d’entre elles' }), recent);
  const live = h('section', { class: 'slab cohort-live', 'aria-label': 'Aperçu' }, total, latest);

  const known = catalogue(ctx);
  const suggest = suggestions(lists);
  const properties = { event: [], person: [] };
  const form = formFields(touched);
  const { pick, type, act, remove } = form;
  const sources = { known, suggest, properties };
  const { condition } = conditionFields(form, { ...sources, only: ['session', 'page', 'event', 'person'] });
  const trait = conditionFields(form, { ...sources, only: ['person'] });
  let timer = null; let request = null;

  const keep = () => { history.replaceState({ ...history.state, cohort: { ...held, id } }, ''); error.textContent = ''; };
  function touched(field, { typed = false, shape = false, focus = null } = {}) {
    keep();
    if (shape) redraw(focus ?? field);
    clearTimeout(timer);
    timer = setTimeout(preview, typed ? 500 : 0);
  }
  const redraw = (focus = null) => keepingPlace(settings, draw, focus);

  /** Combien elles sont, à mesure que les règles s'écrivent. */
  async function preview() {
    request?.abort();
    if (ctx.stale()) return;
    const { rules, missing } = rulesOf(draft);
    todo.textContent = missing.length ? fr(`À compléter : ${missing.join(' ; ')}.`) : '';
    live.classList.toggle('waiting', Boolean(rules));
    if (!rules) { total.textContent = 'Leur nombre s’affichera ici dès que les règles seront complètes.'; latest.hidden = true; return; }
    if (!total.textContent) total.textContent = 'Calcul…';
    const mine = request = new AbortController();
    try {
      const found = await api(`${root}/cohorts/preview`, { method: 'POST', body: { rules }, signal: mine.signal });
      // D'autres règles se comptent déjà, ou l'écran a changé.
      if (request !== mine || ctx.stale()) return;
      total.replaceChildren(...(found.total ? [h('b', { text: nf.format(found.total) }), ` ${found.total > 1 ? 'personnes remplissent' : 'personne remplit'} ces règles maintenant.`] : ['Personne ne remplit ces règles pour l’instant.']));
      recent.replaceChildren(...found.people.map((person) => personLine(ctx, person)));
      latest.hidden = !found.people.length;
    } catch (problem) {
      if (problem.name === 'AbortError' || request !== mine) return;
      total.textContent = problem.message;
      latest.hidden = true;
    }
    if (request === mine) live.classList.remove('waiting');
  }

  /** Un nombre de la règle. */
  const number = (one, field, key, label, about, attrs = {}) => type(`${field}.${key}`, label, one[key], (value) => { one[key] = value; }, { about, inputmode: 'numeric', maxlength: 5, ...attrs });
  const day = (one, field, key, label, about) => h('label', { class: 'setting' }, h('span', { text: label }), h('input', { class: 'field', type: 'date', name: `${field}.${key}`, value: one[key], min: '2000-01-01', max: '2100-12-31', 'aria-label': `${label}${about}`, onchange: (event) => { one[key] = event.target.value; touched(`${field}.${key}`); } }));
  const fields = (...children) => h('div', { class: 'rule-fields' }, ...children.flat());

  /** Ce qu'il faut avoir fait, et ses conditions. */
  function deed(one, field, label, about) {
    return [fields(targetFields(form, { known, suggest, goals }, one, { at: field, about, targets: WHAT, label })),
      one.filters.length ? h('ul', { class: 'conditions' }, one.filters.map((_, i) => condition(`${field}.si`, one.filters, i, about, `${field}.si.ajouter`))) : null,
      one.filters.length < MOST_CONDITIONS ? act(`${field}.si.ajouter`, 'Seulement si…', () => one.filters.push(blankCondition()), `${field}.si.${one.filters.length}.quoi`, { 'aria-label': `Ajouter une condition${about}` }) : null];
  }
  const spell = (one, field, about) => [pick(`${field}.quand`, 'Quand', one.kind === 'first' ? WHENS.slice(1) : WHENS, one.when, (value) => { one.when = value; }, { about }),
    one.when === 'days' ? number(one, field, 'days', 'Nombre de jours', about) : null, one.when === 'dates' ? [day(one, field, 'from', 'Du', about), day(one, field, 'to', 'Au, facultatif', about)] : null].flat().filter(Boolean);
  const every = (one) => EVERY[one.unit][1];
  /** Ce que chaque genre de règle demande. */
  const PARTS = {
    did: (one, field, about) => [deed(one.what, field, 'Quoi', about), fields(pick(`${field}.op`, 'Combien', TIMES_OPS, one.op, (value) => { one.op = value; }, { about }), number(one, field, 'n', 'Fois', about), ...spell(one, field, about))],
    first: (one, field, about) => [deed(one.what, field, 'Quoi', about), fields(spell(one, field, about))],
    then: (one, field, about) => [deed(one.what, field, 'D’abord', about), deed(one.next, `${field}.puis`, 'Puis', about),
      fields(type(`${field}.delai`, 'En moins de', one.within.n, (value) => { one.within.n = value; }, { about, inputmode: 'numeric', maxlength: 6 }), pick(`${field}.unite`, 'Unité', UNITS, one.within.unit, (value) => { one.within.unit = value; }, { about }), ...spell(one, field, about))],
    regular: (one, field, about) => [deed(one.what, field, 'Quoi', about),
      fields(pick(`${field}.unite`, 'Compter par', Object.entries(EVERY).map(([key, [label]]) => [key, label]), one.unit, (value) => { one.unit = value; }, { about }),
        number(one, field, 'least', `Au moins (${every(one)})`, about, { maxlength: 4 }), number(one, field, 'of', `Sur (${every(one)})`, about, { maxlength: 4 }), number(one, field, 'each', `Fois par ${EVERY[one.unit][0]}, au moins`, about))],
    stopped: (one, field, about) => [deed(one.what, field, 'Quoi', about), fields(number(one, field, 'idle', 'Plus depuis (jours)', about), number(one, field, 'before', 'Après l’avoir fait dans les (jours) d’avant', about, { placeholder: 'N’importe quand…' }))],
    resumed: (one, field, about) => [deed(one.what, field, 'Quoi', about), fields(number(one, field, 'recent', 'Refait depuis (jours)', about), number(one, field, 'gap', 'Après plus de (jours) sans', about))],
    person: (one, field, about) => [h('ul', { class: 'conditions' }, trait.condition(`${field}.fiche`, one.filters, 0, about, null))],
    cohort: (one, field, about) => {
      const others = cohorts.filter((other) => other.id !== id).map((other) => [other.id, other.name]);
      if (one.cohort && !others.some(([key]) => String(key) === one.cohort)) others.push([one.cohort, 'Cohorte supprimée']);
      return [fields(pick(`${field}.cohorte`, 'Laquelle', [['', others.length ? 'Choisir…' : 'Aucune autre cohorte'], ...others], one.cohort, (value) => { one.cohort = value; }, { about }))];
    },
  };

  function ruleBlock(group, g, i) {
    const one = group.rules[i];
    const field = `regle.${g}.${i}`;
    const about = `, règle ${i + 1}${draft.groups.length > 1 ? ` du groupe ${g + 1}` : ''}`;
    const turn = (value) => {
      const [kind, not] = value.split('.');
      // « N'ont pas » suit d'une règle à l'autre ; la case des autres genres, non.
      Object.assign(one, { kind, not: Boolean(not) });
      if (kind === 'first' && one.when === 'always') one.when = 'days';
      const [filter] = one.filters;
      if (kind === 'person' && !filter.key && properties.person.length) Object.assign(filter, { key: properties.person[0].key, free: false });
    };
    const drop = () => { group.rules.splice(i, 1); if (!group.rules.length && draft.groups.length > 1) draft.groups.splice(g, 1); };
    const alone = draft.groups.length === 1 && group.rules.length === 1;
    return h('li', { class: 'series rule' }, i ? h('p', { class: 'joint', text: group.match === 'any' ? 'ou' : 'et' }) : null,
      h('div', { class: 'rule-head' }, pick(`${field}.genre`, 'Personnes qui', RULE_KINDS, kindKey(one), turn, { about }), alone ? null : remove(`${field}.retirer`, `la règle ${i + 1}`, drop, `ajouter.${Math.min(g, draft.groups.length - 1)}`)),
      ...PARTS[one.kind](one, field, about).flat(),
      turnable(one) ? h('label', { class: 'check' }, h('input', { type: 'checkbox', name: `${field}.inverse`, checked: one.not, 'aria-label': `Garder toutes les autres${about}`, onchange: (event) => { one.not = event.target.checked; touched(`${field}.inverse`); } }), h('span', { text: 'Garder toutes les autres : celles qui ne sont pas dans ce cas' })) : null);
  }

  function draw() {
    const all = draft.groups.reduce((n, group) => n + group.rules.length, 0);
    const fresh = () => ruleDraft();
    settings.replaceChildren(...[
      draft.groups.length > 1 ? pick('groupes', 'Retenir celles qui remplissent', [['all', 'tous ces groupes'], ['any', 'au moins un de ces groupes']], draft.match, (value) => { draft.match = value; }) : null,
      ...draft.groups.map((group, g) => h('div', { class: 'part', role: draft.groups.length > 1 ? 'group' : null, 'aria-label': draft.groups.length > 1 ? `Groupe ${g + 1}` : null },
        draft.groups.length > 1 ? h('h3', { text: `Groupe ${g + 1}` }) : null,
        group.rules.length > 1 ? pick(`groupe.${g}`, 'Retenir celles qui remplissent', [['all', 'toutes ces règles'], ['any', 'au moins une de ces règles']], group.match, (value) => { group.match = value; }) : null,
        h('ol', { class: 'series-list' }, group.rules.map((_, i) => ruleBlock(group, g, i))),
        all < MOST_RULES ? act(`ajouter.${g}`, 'Ajouter une règle', () => group.rules.push(fresh()), `regle.${g}.${group.rules.length}.genre`, { 'aria-label': draft.groups.length > 1 ? `Ajouter une règle au groupe ${g + 1}` : null }) : null)),
      all < MOST_RULES ? h('div', { class: 'part' }, act('groupe.ajouter', 'Ajouter un groupe', () => draft.groups.push({ match: 'all', rules: [fresh()] }), `regle.${draft.groups.length}.0.genre`)) : null,
    ].filter(Boolean));
  }

  const name = h('input', { class: 'field insight-name', name: 'nom', maxlength: 100, autocomplete: 'off', value: held.name, placeholder: 'Nom de la cohorte…', 'aria-label': 'Nom de la cohorte', oninput: () => { held.name = name.value; keep(); } });
  const note = h('input', { class: 'field', name: 'note', maxlength: 500, autocomplete: 'off', value: held.note, oninput: () => { held.note = note.value; keep(); } });
  const save = h('button', { class: 'btn', type: 'button', text: 'Enregistrer', onclick: async () => {
    if (save.getAttribute('aria-disabled')) return;
    await typedDates();
    const { rules, missing } = rulesOf(draft);
    const lacks = [name.value.trim() ? '' : 'son nom', ...missing].filter(Boolean);
    if (lacks.length) { error.textContent = fr(`À compléter avant d’enregistrer : ${lacks.join(' ; ')}.`); if (!name.value.trim()) name.focus(); return; }
    save.setAttribute('aria-disabled', 'true');
    error.textContent = '';
    try {
      const content = { name: name.value.trim(), note: note.value.trim(), rules };
      const done = await api(`${root}/cohorts${id ? `/${id}` : ''}`, { method: id ? 'PATCH' : 'POST', body: content });
      // L'éditeur ne reste pas derrière : le bouton Retour rend la liste.
      if (!ctx.stale()) location.replace(at(ctx, done.id));
    } catch (problem) { error.textContent = problem.message; } finally { save.removeAttribute('aria-disabled'); }
  } });
  body.replaceChildren(id ? h('a', { class: 'back', href: at(ctx, id), text: fr(`Revenir à « ${saved.name} »`) }) : back(ctx),
    h('div', { class: 'insight-head' }, name, h('div', { class: 'insight-actions' }, save), error),
    h('div', { class: 'insight-grid editing' }, h('div', { class: 'rule-side' }, todo, settings, h('label', { class: 'setting rule-note' }, h('span', { text: 'Note, facultative' }), note)), live), lists);
  draw();
  preview();
  if (!held.name) name.focus();
  Promise.all(['event', 'person'].map((on) => known.properties(on).then((found) => { properties[on] = found; }))).then(() => {
    if (!ctx.stale()) redraw();
  });
}
