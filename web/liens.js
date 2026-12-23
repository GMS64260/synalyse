// Liens de partage : montrer un tableau ou une analyse à qui n'a pas de compte. Une fenêtre les ouvre, les règle et
// les coupe ; les réglages d'un site donnent la liste de tous ceux qui le montrent.

import { dialog } from './dialogue.js';
import { afterwards, api, count, dateField, dayLabel, fr, h, longYear, toDay, typingIn } from './ui.js';

const day = (at) => dayLabel(at.slice(0, 10), longYear);
const address = (token) => `${location.origin}/partage/${token}`;
const frame = (token, name) => `<iframe src="${address(token)}" title="${name.replaceAll('&', '&amp;').replaceAll('"', '&quot;').replaceAll('<', '&lt;')}" width="100%" height="600" loading="lazy"></iframe>`;

/** Bouton qui copie, et le dit ; `field` se sélectionne quand le navigateur refuse. */
function copier(name, text, value, field) {
  const button = h('button', { class: 'btn quiet', type: 'button', name, text, onclick: async () => {
    try { await navigator.clipboard.writeText(value); button.textContent = 'Copié'; } catch { field.focus(); field.select(); button.textContent = 'Copiez la sélection'; }
    setTimeout(() => { button.textContent = text; }, 4000);
  } });
  return button;
}
const shown = (name, label, value, tall = false) => {
  const field = h(tall ? 'textarea' : 'input', { class: 'field', name, readonly: true, 'aria-label': label, spellcheck: 'false', ...(tall ? { rows: 3 } : { type: 'text' }) });
  field.value = value;
  field.addEventListener('focus', () => field.select());
  return h('div', { class: 'copy-line' }, field, copier(`${name}.copier`, 'Copier', value, field));
};
/** Bouton qui demande une seconde fois. */
function surely(name, text, sure, run) {
  let asked = false;
  const button = h('button', { class: 'link', type: 'button', name, text, onblur: () => { asked = false; button.textContent = text; }, onclick: () => {
    if (!asked) { asked = true; button.textContent = sure; return; }
    run();
  } });
  return button;
}
const BAD_DAY = (until) => (until.validity.badInput ? 'Complétez le dernier jour, ou effacez-le.' : 'Choisissez un jour à venir.');
/** Bouton qu'un envoi occupe : il le montre, et garde le clavier. */
const busy = (button, on) => { if (on) button.setAttribute('aria-disabled', 'true'); else button.removeAttribute('aria-disabled'); };

/** Ce qu'il faut savoir d'un lien, en une ligne. */
function summary(one) {
  return fr([
    one.expired ? `Échu depuis le ${day(one.until)}` : one.until ? `Jusqu’au ${day(one.until)}` : 'Sans date de fin',
    !one.locked ? 'sans mot de passe' : one.managed && !one.passwords.length ? 'fermé : aucun mot de passe' : 'avec mot de passe',
    one.last_viewed_at ? `ouvert la dernière fois le ${day(one.last_viewed_at)}` : 'jamais ouvert',
  ].join(', ')) + '.';
}

/**
 * Un lien et ce qu'on peut en faire. `url` : son adresse dans l'API ; `changed(lien)` : il a changé, ou null s'il est
 * coupé. `memory` garde d'un dessin à l'autre le lien tel que le serveur l'a dit en dernier (`one`), et ce qu'il ne
 * redira pas : les mots de passe qui viennent d'être tirés ({ id, password }), le nom qu'on est en train de taper, la
 * raison d'un refus.
 */
function card(one, { base, changed, memory, heading = null }) {
  const url = `${base}/${one.id}`;
  const error = h('p', { class: 'error', role: 'alert', text: memory.problem ?? '' });
  memory.one ??= one;
  Object.assign(memory, { error, until: null, problem: '' });
  // Plusieurs gestes rapprochés partent l'un après l'autre, et le lien se redessine après le dernier : redessiné entre
  // deux, il montrerait un état que le geste suivant a déjà changé. Rien ne se désactive pendant ce temps : ce qui a le
  // clavier le perdrait. `then(réponse)` rend le lien tel qu'il est maintenant.
  const settle = () => {
    if (memory.sending || memory.one === one) return;
    if (typingIn(memory.part)) { memory.until.addEventListener('blur', () => afterwards(settle), { once: true }); return; }
    changed(memory.one);
  };
  const say = (text) => { memory.problem = memory.error.textContent = text; };
  const send = (path, options, then = (next) => next) => {
    memory.sending = (memory.sending ?? 0) + 1;
    say('');
    const run = async () => {
      let done = false;
      try { memory.one = then(await api(path, options)); done = true; } catch (problem) { say(problem.message); }
      memory.sending -= 1;
      settle();
      return done;
    };
    memory.line = (memory.line ?? Promise.resolve()).then(run);
    return memory.line;
  };
  const cut = surely('lien.couper', 'Couper ce lien', 'Couper pour de bon', () => send(url, { method: 'DELETE' }, () => null));
  const box = h('section', { class: 'share' }, heading);
  if (!one.managed) {
    box.append(h('p', { class: 'hint share-sum', text: summary(one) }), h('p', { class: 'hint', text: 'Il montre aussi un site dont vous ne gérez pas les liens : vous pouvez le couper, pas le régler.' }), error, h('div', { class: 'share-acts' }, cut));
    return box;
  }
  const name = one.name ?? 'Synalyse';
  const tick = (key, text, small, attrs = {}) => {
    const input = h('input', { type: 'checkbox', name: `lien.${key}`, checked: one[key], ...attrs, onchange: async () => {
      if (!await send(url, { method: 'PATCH', body: { [key]: input.checked } }) && memory.one) input.checked = memory.one[key];
    } });
    return h('label', { class: 'check' }, input, h('span', {}, text, h('small', { text: fr(small) })));
  };
  const until = dateField({ name: 'lien.until', value: one.until ?? '', min: toDay(new Date()), max: '2100-12-31' }, (value) => send(url, { method: 'PATCH', body: { until: value || null } }),
    () => { say(BAD_DAY(until)); wrongDay = true; });
  let wrongDay = false;
  memory.until = until;
  // Le reproche s'efface dès que le jour ne le mérite plus.
  for (const type of ['input', 'blur']) until.addEventListener(type, () => { if (wrongDay && until.checkValidity()) { wrongDay = false; say(''); } });
  const note = h('input', { class: 'field', name: 'lien.note', maxlength: 100, autocomplete: 'off', placeholder: 'Pour qui, par exemple', 'aria-label': 'Pour qui est ce mot de passe', value: memory.note ?? '', oninput: () => { memory.note = note.value; } });
  const more = h('button', { class: 'btn quiet', type: 'button', name: 'lien.mot', text: 'Nouveau mot de passe', onclick: () => draw() });
  busy(more, memory.drawing);
  const draw = async () => {
    // Deux clics, ou deux appuis sur Entrée, ne donnent qu'un mot de passe : le second peut tomber juste après la réponse.
    if (memory.drawing || Date.now() - (memory.drawn ?? 0) < 1000) return;
    memory.drawing = true;
    busy(more, true);
    const whom = note.value.trim();
    await send(`${url}/passwords`, { method: 'POST', body: { note: whom } }, ({ id, password }) => {
      Object.assign(memory, { secrets: [...memory.secrets ?? [], { id, password }], note: memory.note?.trim() === whom ? '' : memory.note, fresh: true, drawing: false, drawn: Date.now() });
      return { ...memory.one, passwords: [...memory.one.passwords, { id, note: whom, created_at: new Date().toISOString(), created_by: null }] };
    });
    memory.drawing = false;
    busy(more, false);
  };
  note.addEventListener('keydown', (event) => { if (event.key === 'Enter') { event.preventDefault(); draw(); } });
  const secrets = one.locked ? (memory.secrets ?? []).flatMap(({ id, password }) => one.passwords.filter((item) => item.id === id).map(({ note: whom }) => ({ id, password, whom }))) : [];
  box.append(h('p', { class: 'hint share-sum', role: 'status', text: summary(one) }), shown('lien.adresse', 'Adresse du lien', address(one.token)));
  for (const { id, password, whom } of secrets) {
    const label = whom ? fr(`Mot de passe pour « ${whom} »`) : 'Mot de passe';
    box.append(h('div', { class: 'token-reveal' }, h('p', { class: 'hint', role: 'status' }, h('strong', { text: `${label}. ` }), 'Copiez-le maintenant : il ne sera plus affiché ensuite.'), shown(`lien.secret.${id}`, label, password)));
  }
  // Ce qui reste fermé dans ce lien se dit avant les réglages : le destinataire verrait une tuile vide.
  if (one.sensitive.length) {
    box.append(h('h3', { text: 'Analyses à accepter' }), h('p', { class: 'hint', text: fr('Leurs réponses peuvent contenir ce que le site reçoit : une adresse de page, une campagne, une région, une ville, une propriété. Le lien ne les montre qu’avec l’accord d’un administrateur de leur site ; si l’une d’elles change, elle se referme.') }),
      h('ul', { class: 'share-list' }, one.sensitive.map((item) => h('li', {}, h('span', {}, h('a', { href: `#p/${item.project_id}/analyses?id=${item.insight_id}`, target: '_blank', rel: 'noopener', text: item.name }), h('small', { text: item.approved ? 'Montrée' : 'Non montrée' })),
        // L'accord se donne sur le site de l'analyse, qui n'est pas toujours celui de l'écran.
        item.approvable || item.approved ? h('button', { class: 'link', type: 'button', name: `lien.accord.${item.seal}`, text: item.approved ? 'Refermer' : 'Montrer', 'aria-label': fr(`${item.approved ? 'Refermer' : 'Montrer'} « ${item.name} »`), onclick: () => send(`/api/v1/projects/${item.project_id}/shares/${one.id}/approvals/${item.seal}`, { method: item.approved ? 'DELETE' : 'PUT' }) }) : null))));
  }
  box.append(h('div', { class: 'share-rules' },
    tick('locked', 'Demander un mot de passe', one.exempt ? 'Obligatoire : ce lien montre un site mesuré sans bandeau de consentement.' : 'Sans mot de passe, quiconque a l’adresse voit ces chiffres.', one.exempt && one.locked ? { disabled: true } : {}),
    tick('notes', 'Montrer les notes datées', 'Celles d’aujourd’hui, et celles qui s’ajouteront.'),
    tick('embed', 'Permettre de l’afficher dans une autre page', 'Dans un cadre, sur un site ou un intranet.'),
    h('label', { class: 'share-until' }, 'Dernier jour, si vous en voulez un', until)));
  if (one.embed) box.append(h('p', { class: 'hint', text: 'À coller dans la page :' }), shown('lien.cadre', 'Code du cadre', frame(one.token, name), true));
  if (one.locked) {
    box.append(h('h3', { text: 'Mots de passe' }), one.passwords.length ? h('ul', { class: 'share-list' }, one.passwords.map((item) => h('li', {},
      h('span', {}, item.note || 'Sans nom', h('small', { text: `Créé le ${day(item.created_at)}${item.created_by ? ` par ${item.created_by}` : ''}` })),
      surely(`lien.retirer.${item.id}`, 'Retirer', 'Retirer pour de bon', () => send(`${url}/passwords/${item.id}`, { method: 'DELETE' }, () => ({ ...memory.one, passwords: memory.one.passwords.filter((other) => other.id !== item.id) }))))))
      : h('p', { class: 'hint', text: 'Aucun : le lien ne s’ouvre à personne.' }),
    h('div', { class: 'copy-line' }, note, more));
  }
  box.append(error, h('div', { class: 'share-acts' }, h('a', { class: 'link', name: 'lien.voir', href: address(one.token), target: '_blank', rel: 'noopener noreferrer', text: 'Voir ce que montre ce lien' }), cut));
  return box;
}
/** Ce que [`card`] garde de chaque lien, le temps d'une fenêtre ou d'un écran. */
function memories() {
  const all = new Map();
  return (id) => { if (!all.has(id)) all.set(id, {}); return all.get(id); };
}
/** Le clavier va au mot de passe qui vient d'être tiré, une fois. */
function reveal(box, memory) {
  const fresh = memory.fresh ? [...box.querySelectorAll('.token-reveal .field')].at(-1) : null;
  memory.fresh = false;
  fresh?.focus();
  return Boolean(fresh);
}
/** Redessine un lien changé à sa place, seul : le reste de l'écran garde ce qu'on y tape. Le clavier y reste où il
 *  était, curseur compris. */
function swap(before, again, memory) {
  const from = before.contains(document.activeElement) ? document.activeElement : null;
  const caret = from?.type === 'text' ? [from.selectionStart, from.selectionEnd] : null;
  before.replaceWith(again);
  if (reveal(again, memory) || !from) return;
  const name = from.getAttribute('name');
  const held = [name, 'lien.note', 'lien.locked', 'lien.couper'].map((one) => one && again.querySelector(`[name="${CSS.escape(one)}"]`)).find(Boolean);
  held?.focus();
  if (caret && held?.name === name) held.setSelectionRange(...caret);
}

/**
 * Fenêtre de partage. `what` : { dashboard_id } ou { insight_id } ; `exempt` : un des sites montrés est mesuré sans
 * bandeau.
 */
export async function shareDialog({ root, what, name, exempt }) {
  const base = `${root}/shares`;
  const [key, id] = Object.entries(what)[0];
  const box = h('div', { class: 'dialog-part' }, h('p', { class: 'hint', role: 'status', text: 'Chargement…' }));
  dialog(fr(`Partager « ${name} »`), [box]);
  const memory = memories();
  let shares = [];

  function form() {
    const error = h('p', { class: 'error', role: 'alert' });
    let sending = false;
    const locked = h('input', { type: 'checkbox', name: 'locked', checked: true, disabled: exempt });
    const notes = h('input', { type: 'checkbox', name: 'notes' });
    const until = h('input', { class: 'field', type: 'date', name: 'until', min: toDay(new Date()), max: '2100-12-31' });
    const go = h('button', { class: 'btn', type: 'button', name: 'creer', text: 'Créer le lien', onclick: async () => {
      if (sending) return;
      if (!until.checkValidity()) { error.textContent = BAD_DAY(until); until.focus(); return; }
      sending = true;
      busy(go, true);
      error.textContent = '';
      try {
        const { share, password } = await api(base, { method: 'POST', body: { [key]: id, locked: locked.checked, notes: notes.checked, ...(until.value ? { until: until.value } : {}) } });
        shares = [share, ...shares];
        if (password) Object.assign(memory(share.id), { secrets: [{ id: share.passwords[0].id, password }], fresh: true });
        maker = null;
        draw();
        const made = memory(share.id).part;
        if (!reveal(made, memory(share.id))) made.querySelector('.copy-line .field').focus();
      } catch (problem) { error.textContent = problem.message; sending = false; busy(go, false); }
    } });
    return h('section', { class: 'share' },
      h('p', { class: 'hint', text: fr(`Qui a l’adresse du lien voit ${key === 'dashboard_id' ? 'ce tableau' : 'cette analyse'} et ses chiffres, à jour, sans compte. Il ne peut rien y changer, ni voir le reste. Les conditions d’une analyse ne lui sont pas données : il lit seulement qu’elle ne compte qu’une partie des visites.`) }),
      h('div', { class: 'share-rules' },
        h('label', { class: 'check' }, locked, h('span', {}, 'Demander un mot de passe', h('small', { text: exempt ? fr('Obligatoire : un site montré est mesuré sans bandeau de consentement. Le lien compte alors jusqu’à la veille.') : 'Synalyse le tire au hasard. Sans lui, quiconque a l’adresse voit ces chiffres.' }))),
        h('label', { class: 'check' }, notes, h('span', {}, 'Montrer les notes datées', h('small', { text: 'Celles d’aujourd’hui, et celles qui s’ajouteront.' }))),
        h('label', { class: 'share-until' }, 'Dernier jour, si vous en voulez un', until)),
      error, h('div', { class: 'row-actions' }, go));
  }

  const place = (one) => {
    const part = card(one, {
      base, memory: memory(one.id), heading: shares.length > 1 ? h('h3', { text: `Lien ${shares.length - shares.indexOf(one)}` }) : null,
      changed: (next) => {
        shares = next ? shares.map((other) => (other.id === next.id ? next : other)) : shares.filter((other) => other.id !== one.id);
        if (next) swap(memory(one.id).part, place(next), memory(one.id)); else { draw(); box.querySelector('button')?.focus(); }
      },
    });
    memory(one.id).part = part;
    return part;
  };
  /** Formulaire d'un lien de plus, ou null. Il reste ouvert, avec ce qu'on y a mis, quand un autre lien change. */
  let maker = null;
  function draw() {
    const cards = shares.map(place);
    const other = h('button', { class: 'link share-more', type: 'button', text: 'Créer un autre lien', onclick: () => { maker = form(); draw(); maker.querySelector('input:enabled')?.focus(); } });
    box.replaceChildren(...(maker ? [maker, ...cards] : cards.length ? [...cards, other] : [form()]));
  }

  try {
    shares = (await api(`${base}?${key === 'dashboard_id' ? 'dashboard' : 'insight'}=${id}`)).shares;
    draw();
  } catch (error) { box.replaceChildren(h('p', { class: 'error', role: 'alert', text: error.message })); }
}

/** Tous les liens qui montrent un site, dans ses réglages. */
export function siteShares(project) {
  const base = `/api/v1/projects/${project.id}/shares`;
  const title = h('summary', { text: 'Liens de partage' });
  const list = h('div', { class: 'share-all' }, h('p', { class: 'hint', role: 'status', text: 'Chargement…' }));
  const box = h('details', { class: 'slab settings' }, title, list);
  const memory = memories();
  let shares = [];
  /** Un lien, replié. Changé, lui seul se redessine : les autres restent ouverts ou fermés. */
  const item = (one) => {
    const where = `#p/${one.project_id}/${one.dashboard_id ? `tableaux?id=${one.dashboard_id}` : `analyses?id=${one.insight_id}`}`;
    const part = h('details', { class: 'share-one', open: memory(one.id).part?.open ?? false }, h('summary', {}, h('strong', { text: one.name ?? 'Tableau d’un site que vous ne voyez pas' }), h('span', { text: summary(one) })),
      card(one, { base, memory: memory(one.id), heading: one.name ? h('p', { class: 'hint' }, h('a', { href: where, text: one.dashboard_id ? 'Ouvrir le tableau' : 'Ouvrir l’analyse' })) : null, changed: (next) => {
        shares = next ? shares.map((other) => (other.id === next.id ? next : other)) : shares.filter((other) => other.id !== one.id);
        const before = memory(one.id).part;
        if (next) swap(before, item(next), memory(one.id)); else { before.remove(); tally(); title.focus(); }
      } }));
    memory(one.id).part = part;
    return part;
  };
  const tally = () => { title.textContent = shares.length ? `Liens de partage : ${count(shares.length, 'lien', 'liens')}` : 'Liens de partage : aucun'; };
  const draw = () => {
    tally();
    list.replaceChildren(h('p', { class: 'hint flush', text: fr('Ils montrent ce site à qui n’a pas de compte. Un lien se crée depuis un tableau de bord ou une analyse, par « Partager ».') }), ...shares.map(item));
  };
  const load = async () => {
    try { shares = (await api(base)).shares; draw(); } catch (error) { list.replaceChildren(h('p', { class: 'problem', role: 'alert', text: error.message })); }
  };
  load();
  return box;
}
