// Groupes d'un site (docs/groupes.md) : ceux de chaque type, la fiche de l'un d'eux, et ce qu'on y change.

import { peopleTabs } from './cohortes.js';
import { dialog, entry, menu } from './dialogue.js';
import { append, following, traitsDialog } from './fiche.js';
import { groupTypesOf } from './fields.js';
import { eventLabel, groupTypeName } from './labels.js';
import { aboutGroup, seenAt, traitText, traitValue, visitorName } from './personnes.js';
import { api, count, fr, h, nf, packed } from './ui.js';

const LIST = 100;
const GUIDE = 'https://github.com/GMS64260/synalyse/blob/main/docs/groupes.md';
const when = (instant) => seenAt.format(new Date(instant));
const at = (ctx, more = {}) => ctx.href({ vue: 'groupes', g: null, q: null, type: null, ...more });
const GONE = 'Ce groupe n’a plus de fiche : elle a été supprimée, ou son type a été retiré.';
/** Dit pourquoi une fiche ne répond plus. */
const there = (answer) => answer.catch((error) => { throw error.status === 404 ? new Error(GONE) : error; });

/** Écran des groupes. `ctx` : le cadre de app.js ; `rights` : { name, edit, erase }, ce que le compte peut changer. */
export async function renderGroups(ctx, body, rights, focus = '') {
  const id = ctx.params.get('g');
  if (ctx.project.exempt_mode) return body.replaceChildren(h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: 'Pas de groupes sur ce site' }), h('p', { text: 'Il est mesuré sans bandeau : Synalyse n’y relie personne à une entreprise ou à un club.' })));
  try {
    const types = await groupTypesOf(ctx.root);
    if (ctx.stale()) return;
    if (id) await file(ctx, body, types, id, rights);
    else await list(ctx, body, types, rights);
    if (focus && !ctx.stale()) body.querySelector(`[name="${focus}"]`)?.focus({ preventScroll: true });
  } catch (error) {
    if (ctx.stale()) return;
    if (id && [400, 404].includes(error.status)) return body.replaceChildren(h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: GONE }), h('p', {}, h('a', { class: 'btn quiet', href: at(ctx), text: 'Tous les groupes' }))));
    ctx.fail(body)(error);
  }
}

// ——— Liste ———

/** Le groupe ou le type qu'on vient de supprimer : la liste le dit une fois. */
let news = null;

function empty() {
  return h('section', { class: 'slab blank' }, h('h2', { class: 'blank-title', text: 'Aucun groupe pour l’instant' }),
    h('p', { text: 'Un groupe est ce que vos utilisateurs ont en commun : leur entreprise, leur club, leur équipe. Vos analyses peuvent alors compter des entreprises au lieu de personnes.' }),
    h('p', { text: 'Votre site le dit quand l’utilisateur est connecté : synalyse(\'group\', \'entreprise\', \'42\', { name: \'Boulangerie Durand\' }). Le type, ici « entreprise », est à vous de choisir ; un site en a cinq au plus.' }),
    h('p', {}, h('a', { href: GUIDE, target: '_blank', rel: 'noreferrer', text: 'Le guide des groupes' })));
}

async function list(ctx, body, types, rights) {
  const told = news?.site === ctx.project.id ? h('p', { class: 'hint told', tabindex: '-1', 'data-news': true, text: fr(news.text) }) : null;
  news = null;
  if (!types.length) {
    body.replaceChildren(...[peopleTabs(ctx, 'groupes'), told, empty()].filter(Boolean));
    body.querySelector('[data-news]')?.focus();
    return;
  }
  const type = types.find((one) => one.key === ctx.params.get('type')) ?? types[0];
  const q = (ctx.params.get('q') || '').trim();
  const url = `${ctx.root}/groups?type=${encodeURIComponent(type.key)}&limit=${LIST}${q ? `&q=${encodeURIComponent(q)}` : ''}`;
  const { groups, next_cursor: more } = await api(url);
  if (ctx.stale()) return;
  const row = (group) => h('li', {}, h('a', { class: 'rec person group', href: ctx.href({ g: group.id, q: null, type: null }) },
    h('span', { class: 'rec-when', text: group.name }),
    h('span', { class: 'rec-page', text: traitText(aboutGroup(group)) || (group.name === group.key ? '' : group.key) }),
    h('span', { class: 'rec-fig', text: group.first_seen ? `Vu le ${when(group.last_seen)}` : 'Aucune visite' })));
  const rows = h('ul', { class: 'recs' }, groups.map(row));
  const input = h('input', { class: 'field', type: 'search', name: 'q', value: q, placeholder: 'Nom ou clé…', 'aria-label': 'Rechercher un groupe par son nom ou sa clé', autocomplete: 'off', spellcheck: 'false' });
  const kind = types.length > 1 ? h('select', { class: 'field', name: 'type', 'aria-label': 'Type de groupe', onchange: (event) => ctx.update({ type: event.target.value, q: null }) },
    types.map((one) => h('option', { value: one.key, text: `${groupTypeName(one.key)} (${nf.format(one.groups)})`, selected: one === type }))) : null;
  body.replaceChildren(...[peopleTabs(ctx, 'groupes'), told,
    h('form', { class: 'toolbar', role: 'search', onsubmit: (event) => { event.preventDefault(); ctx.update({ q: input.value.trim() || null }); } },
      kind, input, h('button', { class: 'btn quiet', type: 'submit', text: 'Rechercher' }), q ? h('a', { class: 'btn quiet', href: ctx.href({ q: null }), text: 'Tout afficher' }) : null,
      h('span', { class: 'hint inline', text: fr(`${count(type.groups, 'groupe', 'groupes')} de type « ${groupTypeName(type.key)} »`) }),
      rights.name || rights.erase ? menu('Plus', 'Autres actions pour ce type de groupe', () => [
        rights.name ? entry('Nommer ce type…', () => nameType(ctx, body, type, rights)) : null,
        rights.erase ? entry('Retirer ce type…', () => retireType(ctx, body, type, rights), { class: 'danger' }) : null,
      ], { name: 'plus' }) : null),
    h('section', { class: 'slab' }, groups.length ? rows : h('p', { class: 'empty', text: fr(q ? `Aucun groupe ne correspond à « ${q} ».` : 'Aucun groupe de ce type n’a de fiche.') })),
    following(more, 'Voir les suivants', async (cursor) => {
      const next = await api(`${url}&cursor=${encodeURIComponent(cursor)}`);
      append(rows, next.groups.map(row));
      return next.next_cursor;
    })].filter(Boolean));
  body.querySelector('[data-news]')?.focus();
}

function nameType(ctx, body, type, rights) {
  const field = h('input', { class: 'field', name: 'nom', maxlength: 60, autocomplete: 'off', value: type.name, placeholder: type.key });
  dialog(fr(`Nommer « ${groupTypeName(type.key)} »`), [
    h('p', { class: 'hint', text: fr(`Le nom que montre Synalyse. Votre site continue d’envoyer « ${type.key} ». Vide, cette clé sert de nom.`) }),
    h('label', {}, 'Nom', field)], { submit: 'Enregistrer', run: async () => {
    await api(`${ctx.root}/groups/types/${encodeURIComponent(type.key)}`, { method: 'PATCH', body: { name: field.value.trim() } });
    return () => { if (!ctx.stale()) renderGroups(ctx, body, rights, 'plus'); };
  } });
  field.focus();
}

function retireType(ctx, body, type, rights) {
  dialog(fr(`Retirer le type « ${groupTypeName(type.key)} » ?`), [
    h('p', { text: `${type.groups ? `${count(type.groups, 'fiche disparaît', 'fiches disparaissent')}. ` : ''}Les visites restent, mais plus aucune analyse ne peut les compter par groupe de ce type.` }),
    h('p', { class: 'hint', text: 'Impossible à annuler. Si votre site l’envoie encore, il revient à zéro : retirez d’abord l’appel de vos pages.' }),
  ], { submit: 'Retirer définitivement', danger: true, run: async () => {
    await api(`${ctx.root}/groups/types/${encodeURIComponent(type.key)}`, { method: 'DELETE' });
    return () => {
      if (ctx.stale()) return;
      news = { site: ctx.project.id, text: `Type « ${groupTypeName(type.key)} » retiré, avec ses fiches.` };
      if (ctx.params.has('type')) ctx.update({ type: null }); else renderGroups(ctx, body, rights);
    };
  } });
}

// ——— Fiche ———

/** Une analyse des visites faites dans ce groupe. */
const activity = (group) => packed({ kind: 'trends', series: [{ id: 'A', math: 'sessions' }], period: '90d', interval: 'week', where: { groups: [{ filters: [{ on: 'group', key: `${group.type}:$key`, op: 'is', values: [group.key] }] }] } });

async function file(ctx, body, types, id, rights) {
  const url = `${ctx.root}/groups/${encodeURIComponent(id)}`;
  const [group, feed] = await Promise.all([api(url), api(`${url}/events?limit=${LIST}`)]);
  if (ctx.stale()) return;
  const traits = Object.entries(group.traits).sort(([a], [b]) => a.localeCompare(b, 'fr'));
  const fact = (name, value) => h('div', {}, h('dt', { text: name }), h('dd', { text: value }));
  const { recent } = group;
  const least = (n) => `${recent.partial ? 'au moins ' : ''}${nf.format(n)}`;
  const profile = (person) => `#p/${ctx.project.id}/utilisateurs?v=${person}`;
  const member = (person) => h('li', {}, h('a', { class: 'rec person group', href: profile(person.id) },
    h('span', { class: 'rec-when', text: visitorName(person) }), h('span', { class: 'rec-page', text: traitText(person.traits) }), h('span', { class: 'rec-fig', text: `Vu le ${when(person.last_seen)}` })));
  const moment = (event) => h('li', { class: event.kind === 'event' ? 'tl event' : 'tl' }, h('time', { datetime: event.ts, text: when(event.ts) }),
    h('span', { class: 'tl-what' }, event.kind === 'event' ? h('strong', { text: eventLabel(event.name) }) : event.path,
      event.kind === 'event' && event.path ? h('span', { class: 'tl-where', text: ` sur ${event.path}` }) : null,
      event.visitor ? h('span', { class: 'tl-where' }, ', par ', h('a', { href: profile(event.visitor), text: visitorName({ id: event.visitor, user: event.user }) })) : null));
  const events = h('ol', { class: 'timeline' }, feed.events.map(moment));
  const back = at(ctx, { type: types.length > 1 ? group.type : null });
  body.replaceChildren(...[
    h('div', { class: 'toolbar' }, h('a', { class: 'btn quiet', href: back, text: 'Tous les groupes' }),
      h('a', { class: 'btn quiet', href: `#p/${ctx.project.id}/analyses?def=${activity(group)}`, text: 'Suivre son activité' }),
      rights.erase ? menu('Plus', 'Autres actions pour ce groupe', () => [entry('Supprimer cette fiche…', () => removal(ctx, group, back), { class: 'danger' })], { name: 'plus' }) : null),
    h('section', { class: 'slab funnel' }, h('h2', { class: 'blank-title', text: group.name }), h('dl', { class: 'facts' },
      fact('Type', groupTypeName(group.type)), fact('Clé', group.key), group.first_seen ? fact('Connu depuis le', when(group.first_seen)) : null, fact(group.first_seen ? 'Vu pour la dernière fois le' : 'Dernières nouvelles le', when(group.last_seen)),
      fact('Visites sur 90 jours', least(recent.sessions)), fact('Visiteurs sur 90 jours', least(recent.visitors)))),
    h('div', { class: 'part-head' }, h('h2', { class: 'part-title', text: 'Propriétés' }),
      rights.edit ? h('button', { class: 'btn quiet', type: 'button', name: 'proprietes', text: traits.length ? 'Modifier' : 'Ajouter', 'aria-label': traits.length ? 'Modifier les propriétés' : 'Ajouter une propriété',
        onclick: () => traitsDialog(group.name, group.traits, 'Votre site peut les changer à son tour, dès qu’il parle à nouveau de ce groupe. « name » est le nom affiché.', (changes) => there(api(url, { method: 'PATCH', body: changes })), (focus) => { if (!ctx.stale()) renderGroups(ctx, body, rights, focus); }) }) : null),
    h('section', { class: 'slab funnel' }, traits.length ? h('dl', { class: 'facts' }, traits.map(([key, value]) => fact(key, traitValue(value))))
      : h('p', { class: 'hint', text: 'Aucune propriété. Votre site peut en joindre avec synalyse(\'group\', type, clé, { … }).' })),
    h('h2', { class: 'part-title', text: 'Ses personnes' }),
    h('section', { class: 'slab' }, recent.people.length ? h('ul', { class: 'recs' }, recent.people.map(member)) : h('p', { class: 'empty', text: 'Aucune personne reconnue dans ce groupe depuis 90 jours.' })),
    recent.people.length >= 50 ? h('p', { class: 'hint', text: 'Les 50 vues le plus récemment.' }) : null,
    h('h2', { class: 'part-title', text: 'Pages vues et actions' }),
    h('section', { class: 'slab' }, feed.events.length ? events : h('p', { class: 'empty', text: 'Aucune activité.' })),
    following(feed.next_cursor, 'Voir les précédentes', async (cursor) => {
      const next = await api(`${url}/events?limit=${LIST}&cursor=${encodeURIComponent(cursor)}`);
      append(events, next.events.map(moment));
      return next.next_cursor;
    }),
  ].filter(Boolean));
}

function removal(ctx, group, back) {
  dialog(fr(`Supprimer la fiche de « ${group.name} » ?`), [
    h('p', { text: 'Son nom, sa clé et ses propriétés disparaissent. Les visites de ses personnes restent, et ce groupe compte toujours dans vos analyses, sans nom.' }),
    h('p', { class: 'hint', text: 'Impossible à annuler. Si votre site l’envoie encore, une nouvelle fiche se crée.' }),
  ], { submit: 'Supprimer', danger: true, run: async () => {
    await there(api(`${ctx.root}/groups/${group.id}`, { method: 'DELETE' }));
    return () => { if (!ctx.stale()) { news = { site: ctx.project.id, text: `Fiche de « ${group.name} » supprimée.` }; location.hash = back; } };
  } });
}
