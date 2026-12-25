// Les personnes que le site reconnaît : leur liste, la fiche de l'une d'elles, et ce qu'on y fait (docs/personnes.md).

import { placesFrom } from './carte.js';
import { listsDialog } from './cohortes.js';
import { plainNumber } from './definition.js';
import { dialog, entry, menu } from './dialogue.js';
import { CHANNELS, DEVICES, displayLabel, eventLabel } from './labels.js';
import { seenAt, traitText, traitValue, visitorName } from './personnes.js';
import { api, count, duration, fr, h, nf, save } from './ui.js';

const LIST = 100;
const minute = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
const dayOnly = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', year: 'numeric' });
const when = (instant, format = seenAt) => format.format(new Date(instant));
/** Un instant dans une liste : l'année seulement quand ce n'est pas celle en cours. */
const briefly = (instant) => when(instant, new Date(instant).getFullYear() === new Date().getFullYear() ? minute : seenAt);
/** Un utilisateur se nomme entre guillemets ; un visiteur sans nom, non. */
const called = (person) => (person.user ? `« ${person.user} »` : visitorName(person));

const GONE = 'Cette fiche n’existe plus : elle a été effacée, ou réunie à une autre.';
/** Dit pourquoi une fiche ne répond plus. */
const there = (answer) => answer.catch((error) => { throw error.status === 404 ? new Error(GONE) : error; });
/** À la place d'une fiche qui n'existe plus : un ancien lien y mène encore. */
export const missing = (ctx) => h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: GONE }),
  h('p', {}, h('a', { class: 'btn quiet', href: ctx.href({ v: null }), text: 'Tous les utilisateurs' })));

/** Suite d'une liste, à la demande : le bouton disparaît avec la dernière page. */
export function following(cursor, text, load) {
  const failure = h('p', { class: 'problem', role: 'alert' });
  let busy = false;
  // Occupé sans être désactivé : un bouton désactivé perdrait le clavier, qui repartirait du haut de la page.
  const button = h('button', { class: 'btn quiet', type: 'button', text, onclick: async () => {
    if (busy) return;
    busy = true;
    button.setAttribute('aria-disabled', 'true');
    failure.textContent = '';
    try {
      cursor = await load(cursor);
      if (!cursor) box.remove();
    } catch (error) { failure.textContent = error.message; }
    busy = false;
    button.removeAttribute('aria-disabled');
  } });
  const box = cursor ? h('div', { class: 'following' }, button, failure) : null;
  return box;
}
/** Ajoute des lignes à une liste, et pose le clavier sur la première : la suite se lit d'où elle commence. */
export function append(list, rows) {
  list.append(...rows);
  const first = rows[0]?.querySelector('a') ?? rows[0];
  if (!first) return;
  if (first.tagName !== 'A') first.tabIndex = -1;
  first.focus({ preventScroll: true });
}

// ——— Liste ———

/** Une personne dans une liste de personnes. */
export const personRow = (ctx, visitor) => h('li', {}, h('a', { class: 'rec person', href: ctx.href({ v: visitor.id, q: null, vue: null, c: null }) },
  h('span', { class: 'rec-when', text: visitorName(visitor) }),
  h('span', { class: 'rec-page', text: traitText(visitor.traits) || (visitor.user ? '' : 'A donné son accord') }),
  h('span', { class: 'rec-fig' }, h('strong', { text: nf.format(visitor.sessions) }), visitor.sessions > 1 ? ' visites' : ' visite'),
  h('span', { class: 'rec-fig', text: `Vu le ${briefly(visitor.last_seen)}` }),
  h('span', { class: 'rec-place', text: `Arrivé le ${when(visitor.first_seen, dayOnly)}` })));

/** La personne qu'on vient d'effacer, et son site : la liste le dit une fois. */
let justErased = null;

export function peopleList(ctx, list, q, erasures) {
  const news = justErased?.site === ctx.project.id ? h('p', { class: 'hint told', tabindex: '-1', 'data-news': true, text: fr(`${justErased.who} : fiche effacée. Ses visites et ses actions suivent dans les minutes qui viennent.`) }) : null;
  justErased = null;
  if (!list.total) {
    return [news, h('section', { class: 'slab blank' },
      h('h2', { class: 'blank-title', text: 'Aucun visiteur reconnu pour l’instant' }),
      h('p', { text: 'Cette liste réunit les visiteurs que le site reconnaît d’une visite à l’autre. Dans une application, appelez synalyse(\'identify\', identifiant) quand un utilisateur est connecté ; vous pouvez joindre des propriétés : synalyse(\'identify\', \'42\', { offre: \'pro\' }).' }),
      h('p', { text: 'Sur un site public, synalyse(\'consent\', true) après l’accord du visiteur suffit. Sans cela, un visiteur reste anonyme et ne figure pas ici.' })), erased(erasures)];
  }
  const input = h('input', { class: 'field', type: 'search', name: 'q', value: q, placeholder: 'Identifiant ou numéro…', 'aria-label': 'Rechercher par identifiant, ou par numéro de visiteur', autocomplete: 'off', spellcheck: 'false' });
  const search = h('form', { class: 'toolbar', role: 'search', onsubmit: (event) => { event.preventDefault(); ctx.update({ q: input.value.trim() || null }); } },
    input, h('button', { class: 'btn quiet', type: 'submit', text: 'Rechercher' }),
    q ? h('a', { class: 'btn quiet', href: ctx.href({ q: null }), text: 'Tout afficher' }) : null,
    h('span', { class: 'hint inline', text: `${count(list.total, 'visiteur reconnu', 'visiteurs reconnus')}, dont ${count(list.users, 'utilisateur identifié', 'utilisateurs identifiés')}` }));
  const row = (visitor) => personRow(ctx, visitor);
  const rows = h('ul', { class: 'recs' }, list.visitors.map(row));
  return [news, search,
    h('section', { class: 'slab' }, list.visitors.length ? rows : h('p', { class: 'empty', text: fr(`Aucun utilisateur ne correspond à « ${q} ».`) })),
    following(list.next_cursor, 'Voir les suivants', async (cursor) => {
      const next = await api(`${ctx.root}/visitors?limit=${LIST}&cursor=${encodeURIComponent(cursor)}${q ? `&q=${encodeURIComponent(q)}` : ''}`);
      append(rows, next.visitors.map(row));
      return next.next_cursor;
    }), erased(erasures)];
}

/** Effacements demandés : qui, on ne le sait plus ; quand, et ce qui est parti, oui. */
function erased(erasures) {
  if (!erasures?.length) return null;
  const gone = (one) => [[one.sessions, 'visite', 'visites'], [one.events, 'page vue ou action', 'pages vues et actions'], [one.recordings, 'enregistrement', 'enregistrements']]
    .filter(([n]) => n).map((part) => count(...part)).join(', ') || 'Aucune visite gardée';
  return h('details', { class: 'slab editor erasures' }, h('summary', { text: `Personnes effacées (${nf.format(erasures.length)})` }),
    h('ul', { class: 'rows' }, erasures.map((one) => h('li', {},
      h('strong', { text: `Demandé le ${when(one.asked_at)}` }),
      h('span', { class: 'sub', text: one.erased_at ? `${gone(one)}. Terminé le ${when(one.erased_at)}.` : 'Effacement en cours.' })))),
    h('p', { class: 'hint flush', text: 'Une personne effacée ne laisse pas de nom ici. Seuls les 50 derniers effacements sont affichés.' }));
}

// ——— Fiche ———

/** Lieu d'une visite, du plus précis connu : « Pau (France) ». */
const visitPlace = ({ country, region, city }) => (country ? displayLabel(city || region ? 'city' : 'country', city || region ? `${city || region}, ${country}` : country) : null);

/** `rights` : { edit, erase, gather } ; `reload(nom)` relit la fiche après un changement, et rend le clavier à ce bouton-là. */
export function personProfile(ctx, visitor, timeline, rights, reload) {
  const traits = Object.entries(visitor.traits).sort(([a], [b]) => a.localeCompare(b, 'fr'));
  const others = visitor.identifiers.filter((id) => id !== visitor.user);
  const unseen = visitor.identifiers_count - visitor.identifiers.length;
  const fact = (name, ...value) => h('div', {}, h('dt', { text: name }), h('dd', {}, ...value));
  const visit = (session) => h('li', {}, h('div', { class: 'rec person' },
    h('span', { class: 'rec-when', text: briefly(session.started_at) }),
    h('span', { class: 'rec-page', text: session.entry_path === session.exit_path ? session.entry_path : `${session.entry_path} → ${session.exit_path}` }),
    h('span', { class: 'rec-fig' }, h('strong', { text: nf.format(session.pageviews) }), `${session.pageviews > 1 ? ' pages' : ' page'} en ${duration(session.duration_seconds)}`),
    h('span', { class: 'rec-fig', text: session.referrer || CHANNELS[session.channel] }),
    h('span', { class: 'rec-place', text: [DEVICES[session.device], session.browser, session.os, visitPlace(session)].filter((part) => part && part !== 'Inconnu').join(', ') })));
  const moment = (event) => h('li', { class: event.kind === 'event' ? 'tl event' : 'tl' },
    h('time', { datetime: event.ts, text: briefly(event.ts) }),
    h('span', { class: 'tl-what' }, event.kind === 'event' ? h('strong', { text: eventLabel(event.name) }) : event.path,
      event.kind === 'event' ? (event.path ? h('span', { class: 'tl-where', text: ` sur ${event.path}` }) : null) : event.title ? h('span', { class: 'tl-where', text: ` ${event.title}` }) : null));
  const events = h('ol', { class: 'timeline' }, timeline.events.map(moment));
  justErased = null;
  const told = h('p', { class: 'hint told', role: 'status' });
  const refused = h('p', { class: 'problem alone', role: 'alert' });
  // Relue pendant que son fichier se prépare, la fiche le dit toujours.
  if (copying?.id === visitor.id) { Object.assign(copying, { told, refused }); told.textContent = PREPARING; }
  return [
    h('div', { class: 'toolbar' },
      h('a', { class: 'btn quiet', href: ctx.href({ v: null }), text: 'Tous les utilisateurs' }),
      visitor.recordings ? h('a', { class: 'btn quiet', href: `#p/${ctx.project.id}/enregistrements?visiteur=${visitor.id}`, text: count(visitor.recordings, 'enregistrement', 'enregistrements') }) : null,
      menu('Plus', 'Autres actions pour cette personne', () => [
        entry('Télécharger tout ce qui est gardé', () => copy(ctx, visitor, told, refused)),
        rights.gather ? entry('Ranger dans des listes…', () => listsDialog(ctx, visitor, reload)) : null,
        rights.edit ? entry('Réunir avec une autre fiche…', () => uniteDialog(ctx, visitor, reload)) : null,
        rights.erase ? entry('Effacer cette personne…', () => eraseDialog(ctx, visitor), { class: 'danger' }) : null,
      ], { name: 'plus' })), told, refused,
    h('section', { class: 'slab funnel' },
      h('h2', { class: 'blank-title', text: visitorName(visitor) }),
      h('dl', { class: 'facts' },
        fact('Type', visitor.user ? 'Utilisateur identifié par le site' : 'Visiteur ayant donné son accord'),
        fact('Connu depuis le', when(visitor.first_seen)),
        fact('Vu pour la dernière fois le', when(visitor.last_seen)),
        fact('Visites', nf.format(visitor.sessions)),
        visitor.cohorts.length ? fact(visitor.cohorts.length > 1 ? 'Dans les cohortes' : 'Dans la cohorte', ...visitor.cohorts.map((one) => h('a', { class: 'known-as', href: ctx.href({ vue: 'cohortes', c: one.id, v: null, q: null }), text: one.name }))) : null,
        visitor.groups.length ? fact(visitor.groups.length > 1 ? 'Dans les groupes' : 'Dans le groupe', ...visitor.groups.map((one) => h('a', { class: 'known-as', href: ctx.href({ vue: 'groupes', g: one.id, v: null, q: null }), text: `${one.name} (${one.type_name})` }))) : null,
        visitor.user && others.length ? fact(others.length > 1 ? 'Connu aussi sous' : 'Connu aussi comme', ...others.map((id) => h('span', { class: 'known-as', text: id })),
          unseen > 0 ? h('span', { class: 'known-as sub', text: `et ${count(unseen, 'autre', 'autres')}, dans le fichier à télécharger` }) : null) : null)),
    h('div', { class: 'part-head' }, h('h2', { class: 'part-title', text: 'Propriétés' }),
      rights.edit ? h('button', { class: 'btn quiet', type: 'button', name: 'proprietes', text: traits.length ? 'Modifier' : 'Ajouter', 'aria-label': traits.length ? 'Modifier les propriétés' : 'Ajouter une propriété', onclick: () => traitsDialog(visitorName(visitor), visitor.traits, 'Votre site peut les changer à son tour, dès la prochaine page de cette personne.', (body) => there(api(`${ctx.root}/visitors/${visitor.id}`, { method: 'PATCH', body })), reload) }) : null),
    h('section', { class: 'slab funnel' }, traits.length
      ? h('dl', { class: 'facts' }, traits.map(([key, value]) => fact(key, traitValue(value))))
      : h('p', { class: 'hint', text: 'Aucune propriété. Votre site peut en joindre avec synalyse(\'identify\', …) ou synalyse(\'set\', …).' })),
    h('h2', { class: 'part-title', text: 'Dernières visites' }),
    h('section', { class: 'slab' }, visitor.recent_sessions.length ? h('ul', { class: 'recs' }, visitor.recent_sessions.map(visit)) : h('p', { class: 'empty', text: 'Aucune visite.' })),
    ...[visitor.recent_sessions.some((session) => session.country) ? placesFrom(ctx.geoip) : null].filter(Boolean),
    h('h2', { class: 'part-title', text: 'Pages vues et actions' }),
    h('section', { class: 'slab' }, timeline.events.length ? events : h('p', { class: 'empty', text: 'Aucune activité.' })),
    following(timeline.next_cursor, 'Voir les précédentes', async (cursor) => {
      const next = await api(`${ctx.root}/visitors/${visitor.id}/events?limit=100&cursor=${encodeURIComponent(cursor)}`);
      append(events, next.events.map(moment));
      return next.next_cursor;
    }),
  ];
}

const PREPARING = 'Préparation du fichier…';
/** Le fichier qui se prépare : la personne, et où dire la suite. */
let copying = null;
/** Télécharge tout ce que le site garde d'une personne. Le fichier n'est donné qu'entier : sa dernière ligne le dit. */
async function copy(ctx, visitor, told, refused) {
  if (copying) {
    if (copying.id !== visitor.id) {
      told.textContent = 'Un autre fichier est en préparation. Réessayez dans un instant.';
      copying.waiting = told;
    }
    return;
  }
  const mine = copying = { id: visitor.id, told, refused };
  const say = (done, problem) => { mine.told.textContent = done; mine.refused.textContent = problem; };
  say(PREPARING, '');
  try {
    const answer = await fetch(`${ctx.root}/visitors/${visitor.id}/export`);
    if (answer.status === 404) throw new Error(GONE);
    if (!answer.ok) throw new Error((await answer.json().catch(() => null))?.error?.message ?? 'Le serveur n’a pas répondu. Réessayez.');
    const file = await answer.blob();
    const end = (await file.slice(-1000).text()).trimEnd().split('\n').at(-1);
    let whole = false;
    try { whole = JSON.parse(end).type === 'end'; } catch { /* coupé au milieu d'une ligne */ }
    if (!whole) throw new Error('Le fichier est arrivé incomplet. Réessayez.');
    save(/filename="([^"]+)"/.exec(answer.headers.get('content-disposition') ?? '')?.[1] ?? 'personne.ndjson', file);
    say('Fichier téléchargé.', '');
  } catch (error) {
    const why = error instanceof TypeError ? 'Connexion coupée : le fichier n’a pas été téléchargé.' : error.message;
    // La fiche n'est plus à l'écran : une fenêtre le dit, au lieu d'un fichier attendu en vain.
    if (mine.refused.isConnected) say('', why);
    else dialog(fr(`Fichier de ${called(visitor)}`), [h('p', { class: 'error', role: 'alert', text: why })]);
  } finally {
    copying = null;
    if (mine.waiting) mine.waiting.textContent = '';
  }
}

const KINDS = [['string', 'Texte'], ['number', 'Nombre'], ['boolean', 'Oui ou non']];

/** Fenêtre des propriétés d'une fiche. `traits` : celles qu'elle a ; `save({ set, unset })` les change ; `hint` : ce qu'il faut savoir. */
export function traitsDialog(name, traits, hint, send, done) {
  const held = Object.entries(traits).sort(([a], [b]) => a.localeCompare(b, 'fr'));
  const lines = [];
  const list = h('div', { class: 'traits' });
  /** Une propriété : son nom ne change pas une fois posée, sa valeur garde son genre. */
  const line = (name, value) => {
    const fresh = name === null;
    const one = { name, gone: false, kind: fresh ? 'string' : typeof value };
    const label = h('input', { class: 'field', type: 'text', maxlength: 60, autocomplete: 'off', spellcheck: 'false', placeholder: 'Nom', 'aria-label': 'Nom de la propriété' });
    const place = h('span', { class: 'trait-value' });
    const about = () => (fresh ? 'Valeur de la propriété' : `Valeur de ${name}`);
    const draw = (now) => {
      one.field = one.kind === 'boolean'
        ? h('select', { class: 'field', 'aria-label': about() }, [['true', 'oui'], ['false', 'non']].map(([key, text]) => h('option', { value: key, text, selected: String(now) === key })))
        // Un champ d'une ligne effacerait les retours à la ligne d'une adresse ou d'une note.
        : /[\r\n]/.test(now) ? h('textarea', { class: 'field', rows: 3, maxlength: 1024, 'aria-label': about() }, now)
          : h('input', { class: 'field', type: 'text', maxlength: 1024, value: one.kind === 'number' ? String(now).replace('.', ',') : now ?? '', autocomplete: 'off', placeholder: fresh ? 'Valeur' : null, 'aria-label': about() });
      place.replaceChildren(one.field);
      one.start = one.field.value;
    };
    const kind = fresh ? h('select', { class: 'field', 'aria-label': 'Genre de la valeur', onchange: (event) => { one.kind = event.target.value; draw(''); } }, KINDS.map(([key, text]) => h('option', { value: key, text }))) : null;
    const drop = h('button', { class: 'link', type: 'button', text: 'Retirer', 'aria-label': fresh ? 'Retirer cette nouvelle propriété' : `Retirer ${name}`, onclick: () => {
      one.gone = !one.gone;
      if (fresh) { lines.splice(lines.indexOf(one), 1); row.remove(); add.focus(); return; }
      row.classList.toggle('gone', one.gone);
      one.field.disabled = one.gone;
      drop.textContent = one.gone ? 'Garder' : 'Retirer';
      drop.setAttribute('aria-label', `${one.gone ? 'Garder' : 'Retirer'} ${name}`);
    } });
    draw(value);
    one.read = () => ({ name: fresh ? label.value.trim() : name, value: one.kind === 'boolean' ? one.field.value === 'true' : one.kind === 'number' ? Number(plainNumber(one.field.value) ?? NaN) : one.field.value });
    const row = h('div', { class: fresh ? 'trait fresh' : 'trait' }, fresh ? label : h('span', { class: 'trait-name', text: name }), kind, place, drop);
    lines.push(one);
    list.append(row);
    return { label };
  };
  for (const [name, value] of held) line(name, value);
  const add = h('button', { class: 'btn quiet', type: 'button', text: 'Ajouter une propriété', onclick: () => line(null, '').label.focus() });
  const opened = dialog(`Propriétés de ${name}`, [list, h('div', {}, add),
    h('p', { class: 'hint', text: hint })], { submit: 'Enregistrer', run: async () => {
    const set = {};
    const gone = new Set(lines.filter((one) => one.gone).map((one) => one.name));
    for (const one of lines) {
      if (one.gone) continue;
      const { name, value } = one.read();
      if (one.name === null && !name && (value === '' || Number.isNaN(value))) continue;
      if (!name) throw new Error('Donnez un nom à la nouvelle propriété.');
      if (one.name === null && ((Object.hasOwn(traits, name) && !gone.has(name)) || Object.hasOwn(set, name))) throw new Error(fr(`« ${name} » existe déjà : changez sa valeur plus haut.`));
      if (Number.isNaN(value)) throw new Error(fr(`« ${name} » attend un nombre.`));
      // Seulement ce qui a été touché : le reste a pu changer entre-temps, ou ne pas tenir tel quel dans un champ.
      if (one.name === null || one.field.value !== one.start) set[name] = value;
    }
    const unset = [...gone].filter((name) => !Object.hasOwn(set, name));
    if (!Object.keys(set).length && !unset.length) return null;
    await send({ set, unset });
    return () => done('proprietes');
  } });
  if (!held.length) line(null, '').label.focus();
  return opened;
}

function uniteDialog(ctx, visitor, done) {
  let turn = 0;
  let chosen = null;
  const found = h('div', { class: 'picks', role: 'radiogroup', 'aria-label': 'L’autre fiche' });
  const told = h('p', { class: 'hint', role: 'status' });
  const effect = h('p', { class: 'hint', role: 'status' });
  const explain = () => {
    const name = chosen?.user && !visitor.user ? ` Elle s’appellera ${called(chosen)}.` : '';
    effect.textContent = chosen ? fr(`${called(chosen)} disparaît : ses visites, ses identifiants et ses enregistrements passent à la fiche ${called(visitor)}, qui garde ses propriétés et reçoit celles qu’elle n’avait pas.${name}`) : '';
  };
  const choice = (one) => h('label', { class: 'check' },
    h('input', { type: 'radio', name: 'autre', value: one.id, checked: one.id === chosen?.id, onchange: () => { chosen = one; opened.fail(''); explain(); } }),
    h('span', {}, h('strong', { text: visitorName(one) }), h('span', { class: 'sub', text: `${count(one.sessions, 'visite', 'visites')}, vu le ${when(one.last_seen)}` })));
  const more = h('div', {});
  const search = async (text) => {
    const mine = turn += 1;
    try {
      const path = `${ctx.root}/visitors?limit=20${text ? `&q=${encodeURIComponent(text)}` : ''}`;
      const { visitors, next_cursor: rest } = await api(path);
      if (mine !== turn) return;
      const others = (list) => list.filter((one) => one.id !== visitor.id);
      const people = others(visitors);
      if (!people.some((one) => one.id === chosen?.id)) chosen = null;
      explain();
      found.replaceChildren(...people.map(choice));
      found.hidden = !people.length;
      found.scrollTop = 0;
      const tell = (shown, left) => {
        told.textContent = !shown && !left ? (text ? fr(`Aucune autre fiche ne correspond à « ${text} ».`) : 'Aucune autre fiche sur ce site.')
          : !text ? 'Les personnes vues le plus récemment.'
            : left ? `Les ${shown} vues le plus récemment. Précisez la recherche, ou voyez les suivantes.` : count(shown, 'fiche trouvée', 'fiches trouvées');
      };
      tell(people.length, rest);
      more.replaceChildren(...[following(rest, 'Voir les suivantes', async (cursor) => {
        const next = await api(`${path}&cursor=${encodeURIComponent(cursor)}`);
        if (mine !== turn) return null;
        const rows = others(next.visitors).map(choice);
        found.append(...rows);
        found.hidden = !found.children.length;
        tell(found.children.length, next.next_cursor);
        // Une suite qui n'avait que la fiche ouverte n'ajoute rien : le clavier ne se perd pas avec le bouton.
        (rows[0]?.querySelector('input') ?? input).focus();
        return next.next_cursor;
      })].filter(Boolean));
    } catch (error) { if (mine === turn) told.textContent = error.message; }
  };
  let wait = null;
  const input = h('input', { class: 'field', type: 'search', placeholder: 'Identifiant ou numéro…', autocomplete: 'off', spellcheck: 'false', 'aria-label': 'Rechercher l’autre fiche par son identifiant ou son numéro',
    oninput: () => { clearTimeout(wait); wait = setTimeout(() => search(input.value.trim()), 250); },
    onkeydown: (event) => { if (event.key === 'Enter') { event.preventDefault(); clearTimeout(wait); search(input.value.trim()); } } });
  search('');
  const opened = dialog(fr(`Réunir une autre fiche à ${called(visitor)}`), [
    h('p', { class: 'hint', text: 'Quand la même personne a deux fiches : un autre appareil, un ancien identifiant. On ne pourra plus les séparer.' }),
    input, told, found, more, effect], { submit: 'Réunir', run: async () => {
    if (!chosen) throw new Error('Choisissez l’autre fiche.');
    await there(api(`${ctx.root}/visitors/${visitor.id}/merge`, { method: 'POST', body: { visitor: chosen.id } }));
    return () => done('plus');
  } });
  return opened;
}

function eraseDialog(ctx, visitor) {
  return dialog(fr(`Effacer ${called(visitor)} ?`), [
    h('p', { text: 'Sa fiche disparaît tout de suite. Ses visites, ses actions et ses enregistrements suivent dans les minutes qui viennent, et vos chiffres baissent d’autant.' }),
    h('p', { class: 'hint', text: 'Impossible à annuler. Si cette personne a demandé une copie de ses données, téléchargez-la d’abord. Si elle revient sur le site, elle y sera une inconnue.' }),
  ], { submit: 'Effacer définitivement', danger: true, run: async () => {
    await there(api(`${ctx.root}/erasures`, { method: 'POST', body: { visitor: visitor.id } }));
    return () => { if (!ctx.stale()) { justErased = { site: ctx.project.id, who: called(visitor) }; ctx.update({ v: null }); } };
  } });
}
