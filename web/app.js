// Synalyse — interface. JavaScript simple, sans dépendance ni étape de build.
// Tout texte venu des données passe par textContent : jamais de HTML construit à la main.

const app = document.getElementById('app');
const nf = new Intl.NumberFormat('fr-FR');
const pf = new Intl.NumberFormat('fr-FR', { style: 'percent', maximumFractionDigits: 1 });
const whole = new Intl.NumberFormat('fr-FR', { style: 'percent', maximumFractionDigits: 0 });
/** Une part. Calculée sur des nombres arrondis, elle n'a pas de décimale à montrer, sauf quand elle seule dit
 *  que ce n'est ni rien ni tout. */
const share = (part, rounded) => (rounded && (part === 0 || part === 1 || (part >= 0.005 && part < 0.995)) ? whole : pf).format(part);

const CHANNELS = { 0: 'Accès direct', 1: 'Moteurs de recherche', 2: 'Réseaux sociaux', 3: 'Sites référents', 4: 'Campagnes', 5: 'Assistants IA' };
const DEVICES = { 0: 'Inconnu', 1: 'Ordinateur', 2: 'Mobile', 3: 'Tablette' };
// Événements système : leur nom technique commence par « $ » ; l'interface affiche un libellé.
const SYSTEM_EVENTS = { $pageview: 'Page vue', $outlink: 'Lien sortant', $download: 'Téléchargement', $matomo_goal: 'Objectif Matomo' };
/** Libellé d'un nom d'événement : seuls les noms système ont le leur (un nom « constructor » reste tel quel). */
const eventLabel = (name) => (Object.hasOwn(SYSTEM_EVENTS, name) ? SYSTEM_EVENTS[name] : name);
const PERIODS = [
  ['today', "Aujourd'hui"], ['yesterday', 'Hier'], ['7d', '7 derniers jours'], ['30d', '30 derniers jours'],
  ['month', 'Ce mois-ci'], ['12m', '12 derniers mois'], ['custom', 'Période personnalisée'],
];
const METRICS = [
  { key: 'visitors', label: 'Visiteurs', chart: true },
  { key: 'sessions', label: 'Visites', chart: true },
  { key: 'pageviews', label: 'Pages vues', chart: true },
  { key: 'bounce_rate', label: 'Taux de rebond', format: (v) => pf.format(v), lowerIsBetter: true },
  { key: 'avg_session_seconds', label: 'Durée moyenne', format: duration },
];
// Chaque onglet : dimension de l'API, libellé, et le filtre posé quand on clique une ligne.
const PANELS = [
  { title: 'Pages', tabs: [['page', 'Pages vues'], ['entry', "Pages d'entrée"], ['exit', 'Pages de sortie']] },
  { title: 'Provenance', tabs: [['channel', 'Canaux'], ['referrer', 'Sites'], ['utm_campaign', 'Campagnes']] },
  { title: 'Appareils', tabs: [['device', 'Type'], ['browser', 'Navigateur'], ['os', 'Système']] },
  { title: 'Événements', tabs: [['event', 'Événements']] },
];
// Site mesuré sans bandeau de consentement (docs/sans-bandeau.md) : ce que l'API n'ouvre pas ne s'affiche pas.
const EXEMPT_CLOSED = { tabs: ['channel', 'utm_campaign'], sections: ['retention', 'utilisateurs', 'enregistrements'] };
const GUIDE = 'https://github.com/GMS64260/synalyse/blob/main/docs/sans-bandeau.md';
const ROUNDED = 'Site mesuré sans bandeau de consentement : les nombres sont arrondis à la dizaine, zéro veut dire moins de cinq visiteurs.';
const FILTER_NAMES = {
  page: 'Page', entry: 'Entrée', exit: 'Sortie', channel: 'Canal', referrer: 'Site référent', utm_campaign: 'Campagne',
  utm_source: 'Source', utm_medium: 'Support', device: 'Appareil', browser: 'Navigateur', os: 'Système', lang: 'Langue',
};

// ——— Outils ———

/** Crée un élément. `attrs` : attributs, `on*` pour les écouteurs, `text` pour le contenu texte. */
function h(tag, attrs = {}, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(attrs)) {
    if (value === null || value === undefined || value === false) continue;
    if (key === 'text') el.textContent = value;
    else if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else el.setAttribute(key, value === true ? '' : value);
  }
  for (const child of children.flat()) if (child) el.append(child);
  return el;
}

function svg(tag, attrs = {}, ...children) {
  const el = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value);
  for (const child of children) el.append(child);
  return el;
}

// Le signe de Synalyse : une courbe en S qui monte vers un point, la mesure.
function logoMark() {
  return svg('svg', { viewBox: '0 0 32 32', 'aria-hidden': 'true' },
    svg('path', { class: 'mark-curve', d: 'M4.5 25.5C16 25.5 13 9.5 21.5 8' }),
    svg('circle', { class: 'mark-point', cx: 26, cy: 7.5, r: 3.6 }));
}

function duration(seconds) {
  const s = Math.round(seconds);
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m} min ${String(s % 60).padStart(2, '0')} s` : `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, '0')}`;
}

class ApiError extends Error {
  constructor(status, message) { super(message); this.status = status; }
}

async function api(path, { method = 'GET', body } = {}) {
  const res = await fetch(path, {
    method,
    headers: body === undefined ? {} : { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
    credentials: 'same-origin',
  });
  const data = await res.json().catch(() => null);
  if (!res.ok) throw new ApiError(res.status, data?.error?.message || 'Le serveur ne répond pas. Réessayez dans un instant.');
  return data;
}

// ——— Dates : toujours des chaînes AAAA-MM-JJ, dans le fuseau du projet ———

const toDay = (date) => date.toISOString().slice(0, 10);
const addDays = (day, n) => toDay(new Date(Date.parse(day + 'T00:00:00Z') + n * 86400000));
const daysBetween = (from, to) => Math.round((Date.parse(to) - Date.parse(from)) / 86400000);
const todayIn = (timezone) => new Intl.DateTimeFormat('en-CA', { timeZone: timezone, year: 'numeric', month: '2-digit', day: '2-digit' }).format(new Date());
const validDay = (value) => /^\d{4}-\d{2}-\d{2}$/.test(value || '') && !Number.isNaN(Date.parse(value));
const shortDay = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', timeZone: 'UTC' });
const longDay = new Intl.DateTimeFormat('fr-FR', { weekday: 'long', day: 'numeric', month: 'long', timeZone: 'UTC' });
const dayLabel = (day, format = shortDay) => format.format(new Date(day + 'T00:00:00Z'));

function resolvePeriod(params, timezone) {
  const today = todayIn(timezone);
  let preset = params.get('period') || '30d';
  let from; let to = today;
  switch (preset) {
    case 'today': from = today; break;
    case 'yesterday': from = to = addDays(today, -1); break;
    case '7d': from = addDays(today, -6); break;
    case 'month': from = today.slice(0, 8) + '01'; break;
    case '12m': from = addDays(today, -364); break;
    case 'custom':
      if (validDay(params.get('from')) && validDay(params.get('to')) && params.get('from') <= params.get('to')) {
        from = params.get('from'); to = params.get('to');
        break;
      }
      preset = '30d'; // période personnalisée incomplète : on retombe sur le défaut
    // falls through
    default: preset = PERIODS.some(([key]) => key === preset) ? preset : '30d'; from = addDays(today, -29);
  }
  const length = daysBetween(from, to) + 1;
  return { preset, from, to, prevFrom: addDays(from, -length), prevTo: addDays(from, -1), hourly: from === to };
}

// ——— Adresse : l'état de l'écran vit dans le fragment d'URL, donc se partage et suit le bouton Retour ———

function readRoute() {
  const [path, query = ''] = location.hash.replace(/^#/, '').split('?');
  const parts = path.split('/').filter(Boolean);
  return { view: parts[0] || '', id: Number(parts[1]) || 0, sub: parts[2] || '', params: new URLSearchParams(query) };
}

function go(path, params) {
  const query = params ? params.toString() : '';
  location.hash = '#' + path + (query ? '?' + query : '');
}

let me = null;
let liveTimer = null;
let renderToken = 0;

function mount(...nodes) {
  clearInterval(liveTimer);
  app.removeAttribute('aria-busy');
  app.replaceChildren(...nodes);
}

async function boot() {
  try {
    me = await api('/api/v1/me');
  } catch (error) {
    if (error.status === 401) return renderLogin();
    return mount(h('div', { class: 'screen' }, brand(), h('h1', { text: 'Synalyse est injoignable' }), h('p', { class: 'lead', text: error.message })));
  }
  render();
}

function render() {
  if (!me) return renderLogin();
  const route = readRoute();
  const project = me.projects.find((p) => p.id === route.id);
  if (route.view === 'new') return renderNewProject();
  if (!me.projects.length) return renderNewProject(true);
  if (!project) return go(`p/${me.projects[0].id}`);
  if (route.sub === 'installation') return renderInstall(project);
  if (route.sub === 'objectifs') return renderGoals(project, route.params);
  if (route.sub === 'entonnoirs') return renderFunnels(project, route.params);
  if (route.sub === 'parcours') return renderPaths(project, route.params);
  if (route.sub === 'enregistrements') return renderRecordings(project, route.params);
  if (route.sub === 'retention') return renderRetention(project, route.params);
  if (route.sub === 'utilisateurs') return renderPeople(project, route.params);
  if (route.sub === 'etat') return renderStatus(project, route.params);
  if (route.sub === 'journal') return renderJournal(project, route.params);
  renderDashboard(project, route.params);
}

const brand = () => h('a', { class: 'brand', href: '#', translate: 'no' }, logoMark(), h('span', { text: 'Synalyse' }));

// ——— Connexion ———

function renderLogin() {
  const error = h('p', { class: 'error', role: 'alert' });
  const button = h('button', { class: 'btn', type: 'submit', text: 'Se connecter' });
  const form = h('form', { class: 'form', onsubmit: async (event) => {
    event.preventDefault();
    button.disabled = true;
    error.textContent = '';
    const data = new FormData(form);
    try {
      await api('/api/v1/auth/login', { method: 'POST', body: { email: data.get('email'), password: data.get('password') } });
      await boot();
    } catch (e) {
      error.textContent = e.message;
      button.disabled = false;
    }
  } },
  h('label', {}, 'Adresse e-mail', h('input', { class: 'field', type: 'email', name: 'email', autocomplete: 'username', required: true, spellcheck: 'false', autofocus: matchMedia('(pointer: fine)').matches })),
  h('label', {}, 'Mot de passe', h('input', { class: 'field', type: 'password', name: 'password', autocomplete: 'current-password', required: true })),
  error, button);
  mount(h('div', { class: 'screen' }, brand(), h('h1', { text: 'Connexion' }),
    h('p', { class: 'lead', text: "Vos statistiques restent sur votre serveur. Connectez-vous pour les consulter." }), form));
}

// ——— Nouveau projet et installation du traceur ———

function renderNewProject(first = false) {
  const admin = me.organizations.filter((o) => o.role === 'owner' || o.role === 'admin');
  if (!admin.length) {
    return mount(h('div', { class: 'screen' }, brand(), h('h1', { text: 'Aucun site pour le moment' }),
      h('p', { class: 'lead', text: "Demandez à un administrateur de votre organisation d'ajouter un site." })));
  }
  const error = h('p', { class: 'error', role: 'alert' });
  const button = h('button', { class: 'btn', type: 'submit', text: 'Ajouter le site' });
  const zone = Intl.DateTimeFormat().resolvedOptions().timeZone || 'Europe/Paris';
  const exempt = exemptChoice(true);
  const form = h('form', { class: 'form', onsubmit: async (event) => {
    event.preventDefault();
    button.disabled = true;
    error.textContent = '';
    const data = new FormData(form);
    try {
      const project = await api(`/api/v1/orgs/${data.get('org')}/projects`, { method: 'POST', body: {
        name: data.get('name'), timezone: data.get('timezone'), domains: [data.get('domain')].filter(Boolean),
        exempt_mode: exempt.box.checked,
      } });
      me = await api('/api/v1/me');
      go(`p/${project.id}/installation`);
    } catch (e) {
      error.textContent = e.message;
      button.disabled = false;
    }
  } },
  admin.length > 1
    ? h('label', {}, 'Organisation', h('select', { class: 'field', name: 'org' }, admin.map((o) => h('option', { value: o.id, text: o.name }))))
    : h('input', { type: 'hidden', name: 'org', value: admin[0].id }),
  h('label', {}, 'Nom du site', h('input', { class: 'field', name: 'name', required: true, maxlength: 100, placeholder: 'Boutique en ligne…', autocomplete: 'off' })),
  h('label', {}, 'Domaine', h('input', { class: 'field', name: 'domain', placeholder: 'exemple.fr…', autocomplete: 'off', spellcheck: 'false', inputmode: 'url' }),
    h('small', { text: 'Seules les pages de ce domaine et de ses sous-domaines seront comptées. Laissez vide pour tout accepter ; sans bandeau, un visiteur compte alors une fois sur chaque sous-domaine.' })),
  h('label', {}, 'Fuseau horaire', h('input', { class: 'field', name: 'timezone', value: zone, required: true, spellcheck: 'false', autocomplete: 'off' }),
    h('small', { text: 'Une journée de statistiques commence à minuit dans ce fuseau.' })),
  exempt.label,
  error,
  h('div', { class: 'row-actions' }, button, first ? null : h('a', { class: 'btn quiet', href: '#', text: 'Annuler' })));
  mount(h('div', { class: 'screen' }, brand(), h('h1', { text: first ? 'Ajoutez votre premier site' : 'Ajouter un site' }),
    h('p', { class: 'lead', text: 'Synalyse vous donnera ensuite la ligne de code à poser sur vos pages.' }), form));
}

/** Case « sans bandeau », la même à la création d'un site et dans ses réglages. */
function exemptChoice(checked) {
  const box = h('input', { type: 'checkbox', name: 'exempt_mode', checked });
  return { box, label: h('label', { class: 'check' }, box, h('span', {}, 'Mesurer sans bandeau de consentement',
    h('small', { text: 'Pages, sites de provenance, appareils et objectifs, sans identifiant ni campagne. Les listes sont arrondies à la dizaine. Décochez pour suivre les campagnes, les utilisateurs ou les enregistrements : le consentement des visiteurs est alors nécessaire.' }))) };
}

async function renderInstall(summary) {
  const token = ++renderToken;
  let project;
  try {
    project = await api(`/api/v1/projects/${summary.id}`);
  } catch (error) {
    return mount(h('div', { class: 'screen' }, brand(), h('p', { class: 'error', text: error.message })));
  }
  if (token !== renderToken) return;
  // L'interface peut être ouverte à une autre adresse que celle, publique, où les pages envoient.
  const tracker = project.tracker_url ?? `${location.origin}/c.js`;
  const code = `<script async src="${tracker}" data-key="${project.public_key}"></script>`;
  const copy = h('button', { class: 'btn quiet', type: 'button', text: 'Copier le code', onclick: async () => {
    try { await navigator.clipboard.writeText(code); copy.textContent = 'Code copié'; } catch { copy.textContent = 'Sélectionnez le code pour le copier'; }
  } });
  // Rôle effectif sur ce site (un rôle propre au projet l'emporte sur celui de l'organisation).
  // Le support ne règle jamais un site, même avec un accès « modifications permises ».
  const canAdmin = ['owner', 'admin'].includes(summary.role);
  const consent = h('li');
  const explain = (exempt) => consent.replaceChildren(...(exempt
    ? [h('strong', { text: 'Aucun bandeau à ajouter pour cette mesure. ' }), "Synalyse ne dépose rien dans le navigateur, et l'empreinte d'un visiteur change chaque nuit. Présentez la mesure dans votre politique de confidentialité : ",
      h('a', { href: GUIDE, target: '_blank', rel: 'noreferrer', text: 'un texte est prêt à copier' }), '.']
    : [h('strong', { text: 'Demander le consentement. ' }), "Ce site n'est pas réglé pour une mesure sans bandeau : ne chargez ce code qu'une fois le visiteur d'accord."]));
  explain(project.exempt_mode);
  mount(h('div', { class: 'screen wide' }, brand(),
    h('h1', { text: `Installer Synalyse sur ${project.name}` }),
    h('p', { class: 'lead', text: 'Collez cette ligne dans le <head> de toutes les pages à mesurer.' }),
    h('pre', { class: 'snippet', tabindex: '0', translate: 'no' }, h('code', { text: code })),
    h('div', { class: 'row-actions' }, copy, h('a', { class: 'btn', href: `#p/${project.id}`, text: 'Voir les statistiques' })),
    h('ol', { class: 'steps' },
      consent,
      h('li', {}, h('strong', { text: 'Permettre le refus. ' }), 'Collez cette ligne dans votre politique de confidentialité : elle y affiche une case à cocher.',
        h('pre', { class: 'snippet', tabindex: '0', translate: 'no' }, h('code', { text: `<script src="${new URL('refus.js', tracker).href}"></script>` }))),
      h('li', {}, h('strong', { text: 'Mesurer une action. ' }), "Appelez synalyse('event', 'Inscription') au moment où elle se produit.")),
    canAdmin ? exemptSettings(project, explain) : null,
    canAdmin ? exclusionSettings(project) : null,
    canAdmin ? matomoSettings(project) : null,
    canAdmin ? audienceSettings(project) : null,
    canAdmin ? tokenSettings(`/api/v1/projects/${project.id}`) : null,
    summary.role === 'owner' ? deletionSettings(project) : null));
}

// Portées proposées à la création d'un jeton, dans l'ordre des droits (docs/api.md), et leur effet ;
// en dernier, celui d'un jeton d'organisation quand il va plus loin.
const SCOPE_CHOICES = [
  ['read', 'Lecture des analyses', 'Audience, objectifs, entonnoirs, parcours et rétention.'],
  ['read_personal', 'Analyses, personnes et enregistrements', 'En plus des analyses : les utilisateurs reconnus et les enregistrements de session.'],
  ['ingest', 'Import d’événements', 'Envoi d’événements datés, par exemple une reprise d’historique.'],
  ['admin', 'Administration', 'Tout le site : réglages, jetons, objectifs, entonnoirs, données personnelles.', 'Tous les sites : réglages, jetons, objectifs, entonnoirs, données personnelles. Peut aussi en ajouter.'],
];
const scopeLabel = (scope) => SCOPE_CHOICES.find(([value]) => value === scope)?.[1] ?? scope;

/** Jetons d'un site, ou de toute l'organisation (`everySite`) : `owner` est l'adresse de l'un ou de l'autre dans l'API. */
function tokenSettings(owner, everySite = false) {
  const base = `${owner}/tokens`;
  const title = everySite ? 'Jetons pour tous les sites' : 'Jetons d’API';
  const summary = h('summary', { text: title });
  const list = h('div', {}, h('p', { class: 'hint flush', role: 'status', text: 'Chargement des jetons…' }));
  const reveal = h('div', { class: 'token-reveal', hidden: true });

  const line = (token) => {
    const failure = h('p', { class: 'problem', role: 'alert' });
    const revoke = h('button', { class: 'btn quiet danger', type: 'button', text: 'Révoquer', 'aria-label': `Révoquer le jeton ${token.name}`, onclick: async () => {
      if (!confirm(`Révoquer le jeton « ${token.name} » ? Les outils qui s’en servent perdront l’accès aussitôt.`)) return;
      revoke.disabled = true;
      try {
        await api(`${base}/${token.id}`, { method: 'DELETE' });
        refresh();
      } catch (problem) {
        failure.textContent = problem.message;
        revoke.disabled = false;
      }
    } });
    return h('li', {},
      h('span', {}, h('strong', { text: token.name }),
        h('span', { class: 'sub', text: `Créé le ${fullDate.format(new Date(token.created_at))}${token.created_by ? ` par ${token.created_by}` : ''}` })),
      h('span', { class: 'fig' }, scopeLabel(token.scope)),
      h('span', { class: 'fig' }, token.last_used_at ? `Utilisé le ${fullDate.format(new Date(token.last_used_at))}` : 'Jamais utilisé'),
      h('span', { class: 'end' }, revoke), failure);
  };
  async function refresh() {
    try {
      const { tokens } = await api(base);
      summary.textContent = tokens.length ? `${title} : ${count(tokens.length, 'jeton actif', 'jetons actifs')}` : title;
      list.replaceChildren(tokens.length
        ? h('ul', { class: 'lines flush grants tokens' }, tokens.map(line))
        : h('p', { class: 'hint flush', text: everySite ? 'Aucun jeton actif pour l’ensemble des sites.' : 'Aucun jeton actif sur ce site.' }));
    } catch (problem) {
      list.replaceChildren(h('p', { class: 'problem', role: 'alert', text: problem.message }));
    }
  }

  const name = h('input', { class: 'field', name: 'token_name', required: true, maxlength: 100, autocomplete: 'off', placeholder: 'Tableau de bord de l’équipe…' });
  const scope = h('select', { class: 'field', name: 'token_scope' }, SCOPE_CHOICES.map(([value, label]) => h('option', { value, text: label })));
  const scopeHint = h('small', { text: SCOPE_CHOICES[0][2] });
  scope.addEventListener('change', () => {
    const [, , site, every] = SCOPE_CHOICES.find(([value]) => value === scope.value);
    scopeHint.textContent = (everySite && every) || site;
  });
  const matomo = h('input', { type: 'checkbox', name: 'token_matomo', onchange: () => {
    // Un jeton compatible Matomo ne lit que les analyses : la portée suit.
    if (matomo.checked) { scope.value = 'read'; scope.dispatchEvent(new Event('change')); }
    scope.disabled = matomo.checked;
  } });
  const error = h('p', { class: 'error', role: 'alert' });
  const submit = h('button', { class: 'btn', type: 'submit', text: 'Créer le jeton' });
  const form = h('form', { class: 'form', onsubmit: async (event) => {
    event.preventDefault();
    submit.disabled = true;
    error.textContent = '';
    try {
      const created = await api(base, { method: 'POST', body: { name: name.value, scope: scope.value, matomo_compatible: matomo.checked } });
      const value = h('pre', { class: 'snippet', tabindex: '0', translate: 'no', 'aria-label': `Valeur du jeton ${created.name}` }, h('code', { text: created.token }));
      const copy = h('button', { class: 'btn quiet', type: 'button', text: 'Copier le jeton', onclick: async () => {
        try { await navigator.clipboard.writeText(created.token); copy.textContent = 'Jeton copié'; } catch { copy.textContent = 'Sélectionnez le jeton pour le copier'; }
      } });
      reveal.replaceChildren(
        h('p', { class: 'hint flush', role: 'status' }, h('strong', { text: `Jeton « ${created.name} » créé. ` }), 'Copiez-le maintenant : sa valeur ne sera plus affichée.'),
        value,
        h('div', { class: 'row-actions' }, copy, h('button', { class: 'btn quiet', type: 'button', text: 'J’ai copié le jeton', onclick: () => { reveal.hidden = true; reveal.replaceChildren(); } })));
      reveal.hidden = false;
      value.focus();
      form.reset();
      scope.disabled = false;
      scope.dispatchEvent(new Event('change'));
      refresh();
    } catch (problem) {
      error.textContent = problem.message;
    } finally {
      submit.disabled = false;
    }
  } },
  h('div', { class: 'settings-grid' }, h('label', {}, 'Nom', name), h('label', {}, 'Portée', scope, scopeHint)),
  everySite ? null : h('label', { class: 'check' }, matomo, h('span', {}, 'Compatible Matomo', h('small', { text: 'Lettres et chiffres seulement, pour les clients Matomo qui refusent tout autre caractère dans token_auth. Lecture des analyses seulement.' }))),
  error, submit);

  refresh();
  return h('details', { class: 'slab settings' }, summary,
    h('p', { class: 'hint flush' }, `Un jeton ouvre ${everySite ? 'tous les sites de l’organisation, présents et à venir,' : 'ce seul site'} à un script ou à un outil, sans compte ni mot de passe, dans la portée choisie. Il s’envoie dans l’en-tête `,
      h('code', { text: 'Authorization: Bearer' }), '. Opérations, paramètres et réponses : ',
      h('a', { href: '/api/v1/openapi.json', target: '_blank', rel: 'noopener', text: 'description OpenAPI de l’API' }), '.'),
    list, reveal,
    h('h2', { class: 'form-title', text: 'Créer un jeton' }),
    form);
}

/** `changed` reçoit le mode enregistré : les consignes d'installation en dépendent. */
function exemptSettings(project, changed) {
  let current = project.exempt_mode;
  const title = () => `Mesure sans bandeau : ${current ? 'oui' : 'non'}`;
  const summary = h('summary', { text: title() });
  const { box, label } = exemptChoice(current);
  const result = h('p', { class: 'hint', role: 'status' });
  const save = h('button', { class: 'btn', type: 'submit', text: 'Enregistrer le mode de mesure' });
  return h('details', { class: 'slab settings' }, summary,
    h('form', { class: 'form', onsubmit: async (event) => {
      event.preventDefault();
      if (current && !box.checked && !confirm('Quitter la mesure sans bandeau ? Il faudra le consentement de vos visiteurs avant de les mesurer. Les visites déjà reçues s’ouvriront aussi aux filtres et au détail par heure : pour les garder fermées, créez plutôt un second site.')) return;
      save.disabled = true;
      result.textContent = '';
      try {
        current = (await api(`/api/v1/projects/${project.id}`, { method: 'PATCH', body: { exempt_mode: box.checked } })).exempt_mode;
        me = await api('/api/v1/me');
        summary.textContent = title();
        changed(current);
        result.textContent = current ? 'Mesure sans bandeau activée.' : 'Mesure sans bandeau arrêtée : demandez le consentement de vos visiteurs.';
      } catch (error) { result.textContent = error.message; }
      finally { save.disabled = false; }
    } }, label,
    h('p', { class: 'hint flush', text: 'Le réglage vaut aussi pour la lecture de ce qui a déjà été reçu. Quitter ce mode rouvre ce qu’il ferme, mais ne rend pas ce qu’il n’a pas gardé : les campagnes, les utilisateurs et les propriétés des visites reçues entre-temps ; et, pour les jours archivés entre-temps, les canaux, les campagnes, et toutes les listes d’un jour de moins de cinq visiteurs.' }),
    result, save));
}

function exclusionSettings(project) {
  const title = (list) => list.length ? `Adresses exclues : ${count(list.length, 'adresse', 'adresses')}` : 'Adresses exclues';
  const current = project.excluded_ips ?? [];
  const summary = h('summary', { text: title(current) });
  const list = h('input', { class: 'field', name: 'excluded_ips', value: current.join(', '), autocomplete: 'off', spellcheck: 'false', placeholder: '203.0.113.7' });
  const result = h('p', { class: 'hint', role: 'status' });
  const save = h('button', { class: 'btn', type: 'submit', text: 'Enregistrer les adresses exclues' });
  return h('details', { class: 'slab settings' }, summary,
    h('form', { class: 'form', onsubmit: async (event) => {
      event.preventDefault();
      save.disabled = true;
      result.textContent = '';
      try {
        const saved = await api(`/api/v1/projects/${project.id}`, { method: 'PATCH', body: { excluded_ips: list.value.split(/[\s,;]+/).filter(Boolean) } });
        list.value = saved.excluded_ips.join(', ');
        summary.textContent = title(saved.excluded_ips);
        result.textContent = saved.excluded_ips.length ? 'Adresses exclues enregistrées.' : 'Plus aucune adresse exclue.';
      } catch (error) { result.textContent = error.message; }
      finally { save.disabled = false; }
    } },
    h('p', { class: 'hint flush', text: 'Vos visites et celles de vos outils de contrôle ne sont pas comptées. Seuls les nouveaux envois sont concernés.' }),
    h('label', {}, 'Adresses IP ou réseaux', list, h('small', { text: 'Séparez-les par une virgule. En IPv6, indiquez le réseau de votre box, par exemple 2001:db8:1:2::/64 : la fin de l’adresse change souvent.' })),
    result, save));
}

function audienceSettings(project) {
  let current = project.audience_retention_days;
  const days = h('input', { class: 'field', name: 'audience_retention_days', type: 'number', min: 1, max: 800,
    step: 1, inputmode: 'numeric', autocomplete: 'off', required: true, value: current });
  const result = h('p', { class: 'hint', role: 'status' });
  const save = h('button', { class: 'btn', type: 'submit', text: 'Enregistrer la durée de conservation' });
  return h('details', { class: 'slab settings' },
    h('summary', { text: 'Conservation des données d’audience' }),
    h('form', { class: 'form', onsubmit: async (event) => {
      event.preventDefault();
      const next = days.valueAsNumber;
      if (next < current && !confirm('Réduire la durée de conservation ? Les visites concernées seront agrégées, puis leurs détails seront supprimés.')) return;
      save.disabled = true;
      result.textContent = '';
      try {
        const saved = await api(`/api/v1/projects/${project.id}`, { method: 'PATCH', body: { audience_retention_days: next } });
        current = saved.audience_retention_days;
        days.value = current;
        result.textContent = 'Durée de conservation enregistrée.';
      } catch (error) { result.textContent = error.message; }
      finally { save.disabled = false; }
    } },
    h('label', {}, 'Visites détaillées (jours)', days),
    h('p', { class: 'hint', text: 'Une fois le délai écoulé, Synalyse conserve les totaux et répartitions par jour. Sans bandeau de consentement, un jour de moins de cinq visiteurs ne garde que ses totaux. Les analyses qui nécessitent le détail utilisent les visites encore conservées.' }),
    result, save));
}

function matomoSettings(project) {
  const site = h('input', { class: 'field', name: 'matomo_site_id', type: 'number', min: 1, max: 2147483647, step: 1,
    inputmode: 'numeric', autocomplete: 'off', value: project.matomo_site_id });
  const domains = h('input', { class: 'field', name: 'domains', value: project.domains.join(', '), autocomplete: 'off', spellcheck: 'false' });
  const result = h('p', { class: 'hint', role: 'status' });
  const save = h('button', { class: 'btn', type: 'submit', text: 'Enregistrer la compatibilité Matomo' });
  return h('details', { class: 'slab settings', open: project.matomo_site_id !== null },
    h('summary', { text: 'Compatibilité Matomo' }),
    h('form', { class: 'form', onsubmit: async (event) => {
      event.preventDefault();
      const matomoSiteId = site.value === '' ? null : site.valueAsNumber;
      const allowed = domains.value.split(',').map((domain) => domain.trim()).filter(Boolean);
      if (matomoSiteId && !allowed.length) {
        result.textContent = 'Indiquez au moins un domaine autorisé pour recevoir les visites Matomo.';
        domains.focus();
        return;
      }
      save.disabled = true;
      result.textContent = '';
      try {
        const saved = await api(`/api/v1/projects/${project.id}`, { method: 'PATCH', body: { matomo_site_id: matomoSiteId, domains: allowed } });
        site.value = saved.matomo_site_id ?? '';
        domains.value = saved.domains.join(', ');
        result.textContent = saved.matomo_site_id ? 'Site Matomo associé.' : 'Association Matomo retirée.';
      } catch (error) { result.textContent = error.message; }
      finally { save.disabled = false; }
    } },
    h('label', {}, 'Identifiant du site Matomo', site, h('small', { text: 'Laissez vide pour désactiver la collecte Matomo sur ce projet.' })),
    h('label', {}, 'Domaines autorisés', domains, h('small', { text: 'Séparez les domaines par une virgule.' })), result, save));
}

/** Suppression d'un site, pour ses propriétaires. Retaper son nom évite d'en effacer un pour un autre. */
function deletionSettings(project) {
  // Ce que l'écran ne montre pas, ou que le clavier ne donne pas : espaces doubles ou insécables, apostrophe courbe.
  const plain = (text) => text.normalize('NFKC').replace(/’/g, "'").replace(/\s+/g, ' ').trim();
  const name = h('input', { class: 'field', name: 'site_name', autocomplete: 'off', spellcheck: 'false', required: true });
  const error = h('p', { class: 'error', role: 'alert' });
  const remove = h('button', { class: 'btn quiet danger', type: 'submit', text: 'Supprimer le site et ses données' });
  return h('details', { class: 'slab settings' }, h('summary', { text: 'Supprimer ce site' }),
    h('form', { class: 'form', onsubmit: async (event) => {
      event.preventDefault();
      error.textContent = '';
      if (plain(name.value) !== plain(project.name)) {
        error.textContent = `Ce nom n’est pas celui du site : « ${project.name} ».`;
        name.focus();
        return;
      }
      remove.disabled = true;
      try {
        await api(`/api/v1/projects/${project.id}`, { method: 'DELETE' });
        me.projects = me.projects.filter((p) => p.id !== project.id);
        renderDeleted(project);
      } catch (problem) {
        error.textContent = problem.message;
        remove.disabled = false;
      }
    } },
    h('p', { class: 'hint flush', text: 'Synalyse cesse aussitôt de mesurer ce site, et ses jetons ne servent plus. Ses visites, ses utilisateurs, ses enregistrements et ses réglages sont ensuite effacés, sans retour possible ; les sauvegardes déjà faites les gardent jusqu’à leur propre suppression. Vos pages web, elles, restent en ligne.' }),
    h('label', {}, 'Nom du site', name, h('small', { text: `Pour confirmer, tapez « ${project.name} ».` })),
    error, remove));
}

function renderDeleted(project) {
  const title = h('h1', { tabindex: '-1', text: `${project.name} est supprimé` });
  mount(h('div', { class: 'screen' }, brand(), title,
    h('p', { class: 'lead', text: 'Ses données s’effacent maintenant, en moins de deux heures pour un site ordinaire. Le journal d’audit en gardera la trace.' }),
    h('p', { class: 'lead', text: 'Retirez aussi la ligne de Synalyse des pages de ce site.' }),
    h('div', { class: 'row-actions' }, h('a', { class: 'btn', href: '#', text: me.projects.length ? 'Voir mes autres sites' : 'Ajouter un site' }))));
  title.focus();
}

// ——— Cadre commun aux écrans d'un site : barre du haut, sections, période, filtres ———

const SECTIONS = [['', 'Audience'], ['objectifs', 'Objectifs'], ['entonnoirs', 'Entonnoirs'], ['parcours', 'Parcours'], ['retention', 'Rétention'], ['utilisateurs', 'Utilisateurs'], ['enregistrements', 'Enregistrements']];
const SHARED_PARAMS = ['period', 'from', 'to', ...Object.keys(FILTER_NAMES)];

function shell(project, params, section, { dated = true, filtered = dated, title: heading = null } = {}) {
  const token = ++renderToken;
  const period = resolvePeriod(params, project.timezone);
  const filters = Object.keys(FILTER_NAMES).filter((key) => params.has(key) && !project.exempt_mode).map((key) => [key, params.get(key)]);
  const root = `/api/v1/projects/${project.id}`;
  const filterQuery = filters.map(([k, v]) => `&${k}=${encodeURIComponent(v)}`).join('');
  const range = (from = period.from, to = period.to) => `from=${from}&to=${to}${filterQuery}`;
  const pathOf = (name) => `p/${project.id}${name ? '/' + name : ''}`;
  /** Paramètres qui suivent l'utilisateur d'une section à l'autre : période et filtres. */
  const shared = () => new URLSearchParams([...params].filter(([key]) => SHARED_PARAMS.includes(key)));

  /** Adresse du même écran avec des paramètres modifiés (null supprime) : sert aux liens, donc au clic milieu. */
  const href = (changes) => {
    const next = new URLSearchParams(params);
    for (const [key, value] of Object.entries(changes)) {
      if (value === null) next.delete(key); else next.set(key, value);
    }
    const query = next.toString();
    return `#${pathOf(section)}${query ? '?' + query : ''}`;
  };
  const update = (changes) => { location.hash = href(changes); };

  const live = h('span', { class: 'live', role: 'status' }, h('i'), h('span', { text: 'Temps réel…' }));
  const periodSelect = h('select', { class: 'field', 'aria-label': 'Période', onchange: (event) => {
    const value = event.target.value;
    update(value === 'custom' ? { period: 'custom', from: period.from, to: period.to } : { period: value, from: null, to: null });
  } }, PERIODS.map(([key, label]) => h('option', { value: key, text: label, selected: key === period.preset })));
  const custom = period.preset === 'custom' ? [
    h('input', { class: 'field', type: 'date', 'aria-label': 'Du', value: period.from, max: period.to, onchange: (e) => validDay(e.target.value) && update({ from: e.target.value }) }),
    h('input', { class: 'field', type: 'date', 'aria-label': 'Au', value: period.to, min: period.from, onchange: (e) => validDay(e.target.value) && update({ to: e.target.value }) }),
  ] : [];
  const projectPicker = me.projects.length > 1
    ? h('select', { class: 'field site', 'aria-label': 'Site', onchange: (e) => go(`p/${e.target.value}${section ? '/' + section : ''}`, new URLSearchParams([...shared()].filter(([key]) => ['period', 'from', 'to'].includes(key)))) },
      me.projects.map((p) => h('option', { value: p.id, text: p.name, selected: p.id === project.id })))
    : h('strong', { text: project.name });
  const topbar = h('header', { class: 'topbar' }, brand(), projectPicker, live, h('span', { class: 'spacer' }), ...(dated ? [...custom, periodSelect] : []),
    h('details', { class: 'menu' }, h('summary', { class: 'field', text: 'Réglages' }), h('div', { class: 'menu-items' },
      h('a', { href: `#${pathOf('installation')}`, text: 'Code de suivi et réglages' }),
      h('a', { href: '#new', text: 'Ajouter un site' }),
      h('button', { type: 'button', text: 'Se déconnecter', onclick: async () => {
        await api('/api/v1/auth/logout', { method: 'POST' }).catch(() => {});
        me = null;
        renderLogin();
      } }))));
  // État et Journal, à droite des analyses, pour qui administre l'organisation du site.
  // Un accès du support sans les personnes ne montre pas leurs sections, qu'il ne peut pas ouvrir.
  const hidden = project.exempt_mode ? EXEMPT_CLOSED.sections
    : project.support && !project.support.personal_data ? ['utilisateurs', 'enregistrements'] : [];
  const sections = [...SECTIONS.filter(([name]) => !hidden.includes(name)), ...(administered(project) ? ADMIN_SECTIONS : [])];
  const nav = h('nav', { class: 'sections', 'aria-label': 'Sections' }, sections.map(([name, label]) => {
    const query = shared().toString();
    return h('a', { href: `#${pathOf(name)}${query ? '?' + query : ''}`, class: name === ADMIN_SECTIONS[0][0] ? 'aside' : null,
      'aria-current': name === section ? 'page' : null, text: label });
  }));
  const support = project.support ? h('p', { class: 'notice' }, h('strong', { text: 'Accès du support. ' }),
    `Ouvert par l'organisation jusqu'au ${fullDate.format(new Date(project.support.until))}, ${project.support.write ? 'objectifs et entonnoirs modifiables' : 'en lecture seule'}${project.support.personal_data ? ', personnes et enregistrements compris' : ''}. Chaque page consultée est inscrite à son journal d'audit.`) : null;
  const chips = h('div', { class: 'filters' }, (filtered ? filters : []).map(([key, value]) => h('span', { class: 'chip' },
    h('span', { text: FILTER_NAMES[key] }), displayLabel(key, value),
    h('button', { type: 'button', 'aria-label': `Retirer le filtre ${FILTER_NAMES[key]}`, text: '×', onclick: () => update({ [key]: null }) }))));

  const stale = () => token !== renderToken;
  const fail = (target) => (error) => {
    if (stale()) return;
    if (error.status === 401) { me = null; return renderLogin(); }
    target.replaceChildren(h('p', { class: 'empty', text: error.message }));
  };
  // Temps réel, rafraîchi toutes les trente secondes tant que l'écran est affiché.
  const refreshLive = () => api(`${root}/stats/realtime`).then((data) => {
    if (stale()) return;
    const n = data.last_5_minutes;
    live.classList.toggle('on', n > 0);
    if (data.rounded && !n) return live.lastChild.replaceChildren('Moins de cinq visiteurs en ce moment');
    live.lastChild.replaceChildren(data.rounded ? 'Environ ' : '', h('b', { text: nf.format(n) }), n > 1 ? ' visiteurs en ce moment' : ' visiteur en ce moment');
  }).catch(() => {});
  const show = (...nodes) => {
    const title = heading || `${[...SECTIONS, ...ADMIN_SECTIONS].find(([name]) => name === section)[1]} de ${project.name}`;
    document.title = `${title} · Synalyse`;
    mount(h('a', { class: 'skip', href: '#contenu', text: 'Aller au contenu', onclick: (e) => { e.preventDefault(); document.getElementById('contenu').focus(); } }),
      topbar, h('main', { id: 'contenu', tabindex: '-1' }, h('h1', { class: 'sr-only', text: title }), nav, support, chips, ...nodes));
    // Sur un écran étroit, la barre des sections défile : la section affichée doit rester visible.
    const current = nav.querySelector('[aria-current]');
    if (current && nav.scrollWidth > nav.clientWidth) nav.scrollLeft = current.offsetLeft - (nav.clientWidth - current.offsetWidth) / 2;
    refreshLive();
    liveTimer = setInterval(() => document.visibilityState === 'visible' && refreshLive(), 30000);
  };
  return { project, params, period, root, range, update, href, stale, fail, show };
}

// ——— Audience ———

function renderDashboard(project, params) {
  const ctx = shell(project, params, '');
  const { period, href, stale, fail, range } = ctx;
  const base = `${ctx.root}/stats`;
  const metric = METRICS.some((m) => m.chart && m.key === params.get('metric')) ? params.get('metric') : 'visitors';
  const exempt = project.exempt_mode;
  const hourly = period.hourly && !exempt;

  // Dalle : chiffres clés et courbe
  const metricEls = METRICS.map((m) => {
    const value = h('span', { class: 'value', text: '–' });
    const delta = h('span', { class: 'delta' });
    const el = m.chart
      ? h('a', { class: 'metric', href: href({ metric: m.key }), 'aria-current': m.key === metric ? 'true' : null, title: `Afficher la courbe : ${m.label.toLowerCase()}` }, h('span', { class: 'label', text: m.label }), value, delta)
      : h('div', { class: 'metric' }, h('span', { class: 'label', text: m.label }), value, delta);
    return { ...m, el, value, delta };
  });
  const chart = h('div', { class: 'chart' });
  const archiveNotice = h('p', { class: 'hint archive-notice', role: 'status', hidden: true });
  const slab = h('section', { class: 'slab', 'aria-label': 'Chiffres clés' }, h('div', { class: 'metrics' }, metricEls.map((m) => m.el)), chart);

  // Panneaux
  const shown = PANELS.map((panel) => ({ ...panel, tabs: panel.tabs.filter(([dim]) => !exempt || !EXEMPT_CLOSED.tabs.includes(dim)) }));
  const panels = shown.map((panel) => {
    const stateKey = 'tab_' + panel.tabs[0][0];
    const active = panel.tabs.find(([dim]) => dim === params.get(stateKey)) || panel.tabs[0];
    const body = h('div', {}, h('p', { class: 'empty', text: 'Chargement…' }));
    const tabs = panel.tabs.length > 1 ? h('div', { class: 'tabs' }, panel.tabs.map(([dim, label]) =>
      h('a', { href: href({ [stateKey]: dim }), 'aria-current': dim === active[0] ? 'true' : null, text: label }))) : null;
    return { dim: active[0], body, el: h('section', { class: 'slab panel' }, h('header', {}, h('h2', { text: panel.title }), tabs), body) };
  });

  ctx.show(archiveNotice, slab, h('div', { class: 'panels' }, panels.map((p) => p.el)), exempt ? h('p', { class: 'hint',
    text: 'Site mesuré sans bandeau de consentement : les listes sont arrondies à la dizaine et ne nomment pas les lignes de moins de cinq visiteurs. Les chiffres clés ne sont pas arrondis ; le taux de rebond et la durée moyenne ne sont pas donnés sous cinq visiteurs.' }) : null);

  // Chiffres clés : période demandée et période précédente de même longueur.
  const interval = hourly ? '&interval=hour' : '';
  Promise.all([api(`${base}/summary?${range(period.from, period.to)}${interval}`), api(`${base}/summary?${range(period.prevFrom, period.prevTo)}${interval}`)])
    .then(([current, previous]) => {
      if (stale()) return;
      if (current.archived_days || previous.archived_days) {
        archiveNotice.hidden = false;
        archiveNotice.textContent = current.archive_excluded || previous.archive_excluded
          ? 'Les résultats filtrés et horaires portent sur les visites détaillées encore conservées.'
          : `${current.archived_days ? 'Cette période' : 'La période précédente'} contient des jours archivés. Les visiteurs uniques sur plusieurs jours sont estimés.${
            exempt ? ' Un jour archivé de moins de cinq visiteurs n’a gardé que ses totaux : ses visites manquent dans les listes.' : ''}`;
      }
      for (const m of metricEls) {
        const format = m.format || ((v) => nf.format(v));
        // Sans bandeau, une moyenne n'est pas donnée sous cinq visiteurs.
        const known = current[m.key] !== null;
        m.value.textContent = known ? (m.key === 'visitors' && current.visitors_estimated ? '≈ ' : '') + format(current[m.key]) : '–';
        const before = previous[m.key];
        if (known && before > 0 && current.sessions > 0) {
          const change = (current[m.key] - before) / before;
          const good = m.lowerIsBetter ? change < 0 : change > 0;
          m.delta.textContent = `${change > 0 ? '+' : change < 0 ? '−' : ''}${pf.format(Math.abs(change))}`;
          m.delta.title = 'Par rapport à la période précédente de même durée';
          m.delta.className = 'delta' + (Math.abs(change) < 0.001 ? '' : good ? ' up' : ' down');
        } else {
          m.delta.textContent = '';
        }
      }
      if (period.hourly && !hourly && current.sessions) {
        chart.replaceChildren(h('p', { class: 'empty', text: 'Sans bandeau de consentement, une journée ne se détaille pas par heure. Choisissez une période plus longue pour voir la courbe.' }));
      } else {
        drawChart(chart, seriesOf(current, period, metric, period.from), seriesOf(previous, period, metric, period.prevFrom), METRICS.find((m) => m.key === metric).label, current.sessions === 0);
      }
      for (const panel of panels) loadPanel(panel, current.visitors);
    })
    .catch(async (error) => {
      // Le mode du site a pu changer depuis l'ouverture de l'interface : l'écran se refait selon ses règles.
      if (error.status === 403 && !stale()) {
        me = await api('/api/v1/me').catch(() => me);
        if (me.projects.find((p) => p.id === project.id)?.exempt_mode !== exempt) return render();
      }
      fail(chart)(error);
    });

  function loadPanel(panel, totalVisitors) {
    api(`${base}/breakdown?dim=${panel.dim}&limit=9&${range()}`)
      .then((data) => {
        if (stale()) return;
        if (!data.rows.length) {
          const few = data.rounded && totalVisitors > 0;
          const none = panel.dim === 'event'
            ? `Aucun événement ${few ? 'de cinq visiteurs ou plus ' : ''}sur cette période. Envoyez-en avec synalyse('event', 'Nom').`
            : few ? 'Aucune ligne de cinq visiteurs ou plus à montrer sur cette période.' : 'Aucune donnée sur cette période.';
          return panel.body.replaceChildren(h('p', { class: 'empty', text: none }));
        }
        // Leur nombre est à la dizaine lui aussi : zéro, à côté d'un volume, veut dire quelques-unes.
        const { labels = 0, ...volume } = data.others ?? {};
        const rest = labels || Object.values(volume).some(Boolean)
          ? `Moins de cinq visiteurs : ${labels ? `environ ${nf.format(labels)}` : 'quelques'} lignes` : null;
        const max = Math.max(...data.rows.map((r) => r.visitors));
        const canFilter = panel.dim in FILTER_NAMES && !data.rounded;
        panel.body.replaceChildren(h('ul', { class: 'rows' },
          h('li', { class: 'head' }, h('span', { text: '' }), h('span', { text: 'Visiteurs' })),
          data.rows.map((row) => {
            const content = [h('span', { class: 'name' }, displayLabel(panel.dim, row.label)), h('span', { class: 'num', text: nf.format(row.visitors) }),
              data.rounded ? null : h('span', { class: 'pct', text: totalVisitors ? pf.format(row.visitors / totalVisitors) : '' })];
            const el = canFilter
              ? h('a', { class: 'row', href: href({ [panel.dim]: row.label }), title: 'Filtrer sur cette valeur' }, content)
              : h('div', { class: 'row' }, content);
            el.style.setProperty('--part', `${(row.visitors / max) * 100}%`);
            return h('li', {}, el);
          }),
          rest ? h('li', {}, h('div', { class: 'row' }, h('span', { class: 'name', text: rest }))) : null));
      })
      .catch(fail(panel.body));
  }
}

function displayLabel(dim, label) {
  if (dim === 'channel') return CHANNELS[label] ?? label;
  if (dim === 'device') return DEVICES[label] ?? label;
  if (dim === 'event') return eventLabel(label);
  if (label === '') return dim === 'referrer' ? 'Aucun site référent' : dim === 'utm_campaign' ? 'Hors campagne' : '(non renseigné)';
  return label;
}

/** Série complète de la période : les jours (ou heures) sans visite valent zéro. */
function seriesOf(summary, period, metric, from) {
  if (period.hourly) {
    const byHour = new Map((summary.by_hour || []).map((p) => [p.hour, p[metric]]));
    return Array.from({ length: 24 }, (_, hour) => ({ label: `${hour} h`, title: `${dayLabel(from, longDay)}, ${hour} h`, value: byHour.get(hour) || 0 }));
  }
  const byDay = new Map((summary.by_day || []).map((p) => [p.day, p[metric]]));
  const length = daysBetween(period.from, period.to) + 1;
  return Array.from({ length }, (_, i) => {
    const day = addDays(from, i);
    return { label: dayLabel(day), title: dayLabel(day, longDay), value: byDay.get(day) || 0 };
  });
}

/** Plafond de l'axe vertical : quatre intervalles égaux, toujours entiers. */
function niceMax(value) {
  const target = Math.max(1, value / 4);
  const pow = 10 ** Math.floor(Math.log10(target));
  const step = [1, 2, 5, 10].map((m) => m * pow).find((candidate) => candidate >= target);
  return Math.max(1, Math.ceil(step)) * 4;
}

function drawChart(container, points, previous, metricLabel, empty) {
  if (empty) {
    return container.replaceChildren(h('p', { class: 'empty', text: "Aucune visite sur cette période. Si le site vient d'être ajouté, vérifiez que le code est bien posé sur vos pages." }));
  }
  const W = Math.max(320, container.clientWidth - 24); const H = 260;
  const pad = { top: 10, right: 12, bottom: 26, left: 44 };
  const max = niceMax(Math.max(1, ...points.map((p) => p.value), ...previous.map((p) => p.value)));
  const x = (i) => pad.left + (points.length === 1 ? (W - pad.left - pad.right) / 2 : (i * (W - pad.left - pad.right)) / (points.length - 1));
  const y = (v) => pad.top + (1 - v / max) * (H - pad.top - pad.bottom);
  const path = (list) => list.map((p, i) => `${i ? 'L' : 'M'}${x(i).toFixed(1)},${y(p.value).toFixed(1)}`).join('');

  const root = svg('svg', { viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': `${metricLabel} sur la période : ${nf.format(points.reduce((s, p) => s + p.value, 0))} au total, maximum ${nf.format(Math.max(...points.map((p) => p.value)))}.` });
  for (let i = 0; i <= 4; i++) {
    const value = (max / 4) * i;
    root.append(svg('line', { class: 'grid', x1: pad.left, x2: W - pad.right, y1: y(value), y2: y(value) }));
    const text = svg('text', { class: 'axis', x: pad.left - 8, y: y(value) + 4, 'text-anchor': 'end' });
    text.textContent = nf.format(value);
    root.append(text);
  }
  const every = Math.max(1, Math.ceil(points.length / Math.max(2, Math.floor(W / 90))));
  points.forEach((p, i) => {
    if (i % every !== 0 || (points.length - 1 - i < every / 2 && i !== points.length - 1 && points.length > every)) return;
    const text = svg('text', { class: 'axis', x: x(i), y: H - 6, 'text-anchor': i === 0 ? 'start' : 'middle' });
    text.textContent = p.label;
    root.append(text);
  });
  if (previous.some((p) => p.value > 0)) root.append(svg('path', { class: 'prev', d: path(previous.slice(0, points.length)) }));
  const base = y(0);
  root.append(svg('path', { class: 'area', d: `${path(points)}L${x(points.length - 1).toFixed(1)},${base}L${x(0).toFixed(1)},${base}Z` }));
  root.append(svg('path', { class: 'line', d: path(points) }));
  const cursor = svg('line', { class: 'cursor', y1: pad.top, y2: base, visibility: 'hidden' });
  const dot = svg('circle', { class: 'dot', r: 4, visibility: 'hidden' });
  root.append(cursor, dot);

  const tip = h('div', { class: 'tip', hidden: true });
  const show = (clientX) => {
    const box = root.getBoundingClientRect();
    const ratio = (clientX - box.left) / box.width;
    const px = ratio * W;
    const i = points.length === 1 ? 0 : Math.max(0, Math.min(points.length - 1, Math.round(((px - pad.left) / (W - pad.left - pad.right)) * (points.length - 1))));
    cursor.setAttribute('x1', x(i)); cursor.setAttribute('x2', x(i));
    dot.setAttribute('cx', x(i)); dot.setAttribute('cy', y(points[i].value));
    cursor.setAttribute('visibility', 'visible'); dot.setAttribute('visibility', 'visible');
    tip.replaceChildren(h('span', { text: points[i].title }), h('strong', { text: `${nf.format(points[i].value)} ${metricLabel.toLowerCase()}` }),
      previous[i] && previous.some((p) => p.value > 0) ? h('span', { text: `${nf.format(previous[i].value)} sur la période précédente` }) : null);
    tip.hidden = false;
    const left = Math.max(90, Math.min(box.width - 90, (x(i) / W) * box.width));
    tip.style.left = `${left + 12}px`;
    tip.style.top = `${(y(points[i].value) / H) * box.height + 6}px`;
  };
  const hide = () => { tip.hidden = true; cursor.setAttribute('visibility', 'hidden'); dot.setAttribute('visibility', 'hidden'); };
  root.addEventListener('pointermove', (e) => show(e.clientX));
  root.addEventListener('pointerleave', hide);

  const legend = h('div', { class: 'legend' }, h('span', {}, h('i'), 'Période affichée'),
    previous.some((p) => p.value > 0) ? h('span', {}, h('i', { class: 'dashed' }), 'Période précédente') : null);
  container.replaceChildren(legend, root, tip);
}

// ——— Objectifs ———

const GOAL_RULES = {
  page: ['Page exacte', 'Chemin de la page', '/commande/merci'],
  page_prefix: ['Préfixe de page', 'Début du chemin', '/commande/'],
  event: ['Événement', 'Nom de l’événement', 'Acheter'],
  matomo: ['Objectif Matomo', 'Identifiant Matomo', '42'],
};

async function renderGoals(project, params) {
  const ctx = shell(project, params, 'objectifs');
  const canWrite = ['owner', 'admin', 'member'].includes(project.role) || Boolean(project.support?.write);
  const body = h('div', {}, h('p', { class: 'empty', role: 'status', text: 'Calcul des objectifs…' }));
  ctx.show(body);
  try {
    const edit = canWrite && params.get('edit');
    if (edit) {
      const existing = edit === 'new' ? null : (await api(`${ctx.root}/goals`)).goals.find((goal) => String(goal.id) === edit);
      if (ctx.stale()) return;
      if (edit === 'new' || existing) return body.replaceChildren(goalEditor(ctx, existing));
      return body.replaceChildren(h('p', { class: 'empty', text: 'Cet objectif est introuvable.' }),
        h('a', { class: 'btn quiet', href: ctx.href({ edit: null }), text: 'Retour aux objectifs' }));
    }
    const { goals, rounded } = await api(`${ctx.root}/goals/report?${ctx.range()}`);
    if (ctx.stale()) return;
    const add = canWrite ? h('a', { class: 'btn', href: ctx.href({ edit: 'new' }), text: 'Nouvel objectif' }) : null;
    if (!goals.length) return body.replaceChildren(h('section', { class: 'slab blank' },
      h('h2', { class: 'blank-title', text: 'Aucun objectif' }),
      h('p', { text: 'Comptez les visites qui atteignent une page, déclenchent un événement ou réalisent un objectif Matomo.' }), add));
    const metric = (label, value) => h('div', {}, h('dt', { text: label }), h('dd', { text: value }));
    const shown = (n) => (rounded && !n ? '—' : nf.format(n)); // à la dizaine, zéro veut dire moins de cinq visiteurs
    body.replaceChildren(...(add ? [h('div', { class: 'toolbar' }, add)] : []),
      h('ul', { class: 'slab goal-list' }, goals.map((goal) => h('li', {},
        h('div', { class: 'goal-rule' },
          canWrite ? h('a', { href: ctx.href({ edit: String(goal.id) }), text: goal.name }) : h('strong', { text: goal.name }),
          h('p', { text: `${GOAL_RULES[goal.kind][0]} · ${goal.value}` })),
        rounded && goal.kind === 'page_prefix'
          ? h('p', { class: 'goal-closed', text: 'Fermé sans bandeau de consentement : un objectif y vise une page précise.' })
          : h('dl', { class: 'goal-numbers' }, metric('Déclenchements', shown(goal.hits)),
            metric('Visites converties', `${shown(goal.converted_sessions)}${rounded ? '' : ` / ${nf.format(goal.sessions)}`}`),
            metric('Taux', goal.sessions && !(rounded && !goal.converted_sessions) ? share(goal.rate, rounded) : '—'))))),
      ...(rounded ? [h('p', { class: 'hint', text: `Site mesuré sans bandeau de consentement : les conversions sont arrondies à la dizaine, sur ${count(goals[0].sessions, 'visite', 'visites')} dans la période, et le taux se calcule sur ces nombres. Un tiret veut dire moins de cinq visiteurs.` })] : []));
  } catch (error) { ctx.fail(body)(error); }
}

function goalEditor(ctx, existing) {
  const name = h('input', { class: 'field', name: 'name', required: true, maxlength: 100, autocomplete: 'off', value: existing?.name });
  // Sans bandeau, un objectif vise une page précise ; un début de chemin d'avant ce mode reste lisible.
  const kinds = Object.entries(GOAL_RULES).filter(([key]) => key !== 'page_prefix' || !ctx.project.exempt_mode || key === existing?.kind);
  const kind = h('select', { class: 'field', name: 'kind' }, kinds.map(([key, [label]]) =>
    h('option', { value: key, text: label, selected: key === existing?.kind })));
  const value = h('input', { class: 'field', name: 'value', required: true, maxlength: 1024, autocomplete: 'off', value: existing?.value });
  const valueLabel = h('span');
  const updateField = () => {
    const [, label, example] = GOAL_RULES[kind.value];
    valueLabel.textContent = label;
    value.placeholder = `Ex. ${example}`;
    value.inputMode = kind.value === 'matomo' ? 'numeric' : 'text';
  };
  kind.addEventListener('change', updateField);
  updateField();
  const notice = h('p', { class: 'error', role: 'alert' });
  const save = h('button', { class: 'btn', type: 'submit', text: 'Enregistrer l’objectif' });
  const path = `${ctx.root}/goals${existing ? '/' + existing.id : ''}`;
  const close = () => { if (!ctx.stale()) ctx.update({ edit: null }); };
  const remove = existing ? h('button', { class: 'btn quiet danger', type: 'button', text: 'Supprimer', onclick: async () => {
    if (!confirm(`Supprimer l’objectif « ${existing.name} » ?`)) return;
    await run('DELETE');
  } }) : null;
  async function run(method, body) {
    notice.textContent = '';
    save.disabled = true;
    if (remove) remove.disabled = true;
    try { await api(path, { method, body }); close(); }
    catch (error) {
      notice.textContent = error.message;
      save.disabled = false;
      if (remove) remove.disabled = false;
    }
  }
  return h('form', { class: 'slab editor goal-editor', onsubmit: (event) => {
    event.preventDefault();
    run(existing ? 'PUT' : 'POST', { name: name.value, kind: kind.value, value: value.value });
  } },
  h('h2', { text: existing ? 'Modifier l’objectif' : 'Nouvel objectif' }),
  h('label', { class: 'editor-name' }, 'Nom de l’objectif', name),
  h('label', { class: 'editor-name' }, 'Déclencheur', kind),
  h('label', { class: 'editor-name' }, valueLabel, value), notice,
  h('div', { class: 'row-actions' }, save, h('a', { class: 'btn quiet', href: ctx.href({ edit: null }), text: 'Annuler' }), remove));
}

// ——— Entonnoirs ———

const STEP_KINDS = [['page', 'Page vue'], ['event', 'Événement']];
const STEP_MATCHES = [['equals', 'est'], ['starts_with', 'commence par'], ['contains', 'contient'], ['ends_with', 'finit par'], ['regex', 'correspond à (regex)']];
/** Brouillon en cours d'édition : survit aux rechargements de l'écran, pas à celui de la page. */
let funnelDraft = null;

async function renderFunnels(project, params) {
  const ctx = shell(project, params, 'entonnoirs');
  const body = h('div', {}, h('p', { class: 'empty', text: 'Chargement…' }));
  ctx.show(body);
  let funnels;
  try {
    funnels = (await api(`${ctx.root}/funnels`)).funnels;
  } catch (error) {
    return ctx.fail(body)(error);
  }
  if (ctx.stale()) return;

  const editing = params.get('edit');
  if (editing) return funnelEditor(ctx, body, funnels, editing === 'new' ? null : funnels.find((f) => String(f.id) === editing));
  funnelDraft = null;

  if (!funnels.length) {
    return body.replaceChildren(h('section', { class: 'slab blank' },
      h('h1', { text: 'Voyez où vos visiteurs abandonnent' }),
      h('p', { text: "Un entonnoir suit une suite d'étapes, par exemple accueil, fiche produit, panier, commande, et compte les visites qui franchissent chacune." }),
      h('button', { class: 'btn', type: 'button', text: 'Créer un entonnoir', onclick: () => ctx.update({ edit: 'new' }) })));
  }
  const current = funnels.find((f) => String(f.id) === params.get('funnel')) || funnels[0];
  const report = h('div', {}, h('p', { class: 'empty', text: 'Calcul…' }));
  body.replaceChildren(
    h('div', { class: 'toolbar' },
      h('select', { class: 'field', 'aria-label': 'Entonnoir', onchange: (e) => ctx.update({ funnel: e.target.value }) },
        funnels.map((f) => h('option', { value: f.id, text: f.name, selected: f.id === current.id }))),
      h('button', { class: 'btn quiet', type: 'button', text: 'Modifier', onclick: () => ctx.update({ edit: String(current.id) }) }),
      h('button', { class: 'btn quiet', type: 'button', text: 'Nouvel entonnoir', onclick: () => ctx.update({ edit: 'new' }) })),
    report);
  api(`${ctx.root}/funnels/${current.id}/report?${ctx.range()}`)
    .then((data) => !ctx.stale() && report.replaceChildren(funnelReport(data)))
    .catch(ctx.fail(report));
}

function funnelReport(data) {
  if (!data.entered) {
    const all = data.sessions_in_period;
    return h('section', { class: 'slab blank' }, h('p', { text: !all ? 'Aucune visite sur cette période.'
      : data.rounded ? `Moins de cinq visiteurs ont franchi la première étape, sur ${count(all, 'visite', 'visites')} dans la période. Choisissez une période plus longue, ou vérifiez cette étape.`
        : `Aucune des ${nf.format(all)} visites de la période n'a franchi la première étape. Vérifiez son motif.` }));
  }
  const steps = data.steps.map((step, i) => {
    const bar = h('div', { class: 'funnel-bar' }, h('i'));
    bar.firstChild.style.width = `${Math.max(0.5, step.rate_from_start * 100)}%`;
    if (i > 0) {
      const lost = h('b');
      lost.style.left = `${step.rate_from_start * 100}%`;
      lost.style.width = `${(data.steps[i - 1].rate_from_start - step.rate_from_start) * 100}%`;
      bar.append(lost);
    }
    const next = step.next_after_drop.map((n) => n.exit ? `${nf.format(n.sessions)} quittent le site` : `${nf.format(n.sessions)} vont sur ${n.path}`).join(', ');
    const drop = step.dropped > 0 ? h('p', { class: 'funnel-drop' },
      h('strong', { text: `${nf.format(step.dropped)} ${step.dropped > 1 ? 'abandons' : 'abandon'}` }),
      ` (${share(step.dropped / step.sessions, data.rounded)}) après cette étape`, next ? ` : ${next}` : '', '.') : null;
    return h('li', { class: 'funnel-step' },
      h('div', { class: 'funnel-head' },
        h('span', { class: 'funnel-name' }, h('span', { class: 'funnel-index', text: String(i + 1) }), step.name),
        h('span', { class: 'funnel-figures' }, h('strong', { text: nf.format(step.sessions) }), step.sessions > 1 ? ' visites' : ' visite',
          i > 0 ? h('span', { text: ` · ${share(step.rate_from_previous, data.rounded)} de l'étape précédente` }) : null,
          i > 0 && step.median_seconds_from_previous !== null ? h('span', { text: ` · ${duration(step.median_seconds_from_previous)} en médiane` }) : null)),
      bar, drop);
  });
  return h('section', { class: 'slab funnel' },
    h('p', { class: 'funnel-summary' }, h('strong', { text: share(data.conversion_rate, data.rounded) }),
      ` des visites entrées dans l'entonnoir vont au bout : ${nf.format(data.converted)} sur ${nf.format(data.entered)}.`),
    h('ol', { class: 'funnel-steps' }, steps),
    data.rounded ? h('p', { class: 'hint', text: `${ROUNDED} Les taux se calculent sur ces nombres.` }) : null);
}

async function funnelEditor(ctx, body, funnels, existing) {
  if (!funnelDraft || funnelDraft.id !== (existing?.id ?? null)) {
    funnelDraft = existing
      ? { id: existing.id, name: existing.name, steps: existing.steps.map((s) => ({ ...s })) }
      : { id: null, name: '', steps: [{ name: '', kind: 'page', match: 'equals', pattern: '' }, { name: '', kind: 'page', match: 'equals', pattern: '' }] };
  }
  const draft = funnelDraft;
  const error = h('p', { class: 'error', role: 'alert' });
  const preview = h('div', {});
  const list = h('ol', { class: 'step-editor' });
  const pagesList = h('datalist', { id: 'known-pages' });
  const eventsList = h('datalist', { id: 'known-events' });
  // Aide à la saisie : pages et événements réellement vus sur la période.
  for (const [dim, target] of [['page', pagesList], ['event', eventsList]]) {
    api(`${ctx.root}/stats/breakdown?dim=${dim}&limit=100&${ctx.range()}`)
      .then((data) => target.replaceChildren(...data.rows.map((r) => h('option', { value: r.label }))))
      .catch(() => {});
  }
  // Sans bandeau, une étape est une page ou un événement précis ; un motif d'avant ce mode reste lisible.
  const matches = (step) => STEP_MATCHES.filter(([value]) => !ctx.project.exempt_mode || value === 'equals' || value === step.match);
  const matchSelect = (step, i) => h('select', { class: 'field', 'aria-label': `Comparaison de l'étape ${i + 1}`, onchange: (e) => { step.match = e.target.value; } },
    matches(step).map(([value, label]) => h('option', { value, text: label, selected: step.match === value })));
  const drawSteps = () => list.replaceChildren(...draft.steps.map((step, i) => h('li', {},
    h('span', { class: 'funnel-index', text: String(i + 1) }),
    h('select', { class: 'field', 'aria-label': `Type de l'étape ${i + 1}`, onchange: (e) => { step.kind = e.target.value; drawSteps(); } },
      STEP_KINDS.map(([value, label]) => h('option', { value, text: label, selected: step.kind === value }))),
    matches(step).length > 1 ? matchSelect(step, i) : null,
    h('input', { class: 'field grow', 'aria-label': `Motif de l'étape ${i + 1}`, value: step.pattern, placeholder: step.kind === 'page' ? '/panier…' : "Nom de l'événement…", autocomplete: 'off', name: `motif-${i + 1}`,
      list: step.kind === 'page' ? 'known-pages' : 'known-events', spellcheck: 'false', oninput: (e) => { step.pattern = e.target.value; } }),
    h('input', { class: 'field', 'aria-label': `Nom de l'étape ${i + 1}`, value: step.name, placeholder: 'Nom affiché, facultatif…', autocomplete: 'off', name: `nom-${i + 1}`, maxlength: 80, oninput: (e) => { step.name = e.target.value; } }),
    h('button', { class: 'btn quiet', type: 'button', disabled: draft.steps.length <= 2, 'aria-label': `Retirer l'étape ${i + 1}`, text: 'Retirer',
      onclick: () => { draft.steps.splice(i, 1); drawSteps(); } }))));
  drawSteps();

  const guard = (action) => async () => {
    error.textContent = '';
    try { await action(); } catch (e) { if (e.status === 401) { me = null; return renderLogin(); } error.textContent = e.message; }
  };
  const close = (changes) => { funnelDraft = null; ctx.update({ edit: null, ...changes }); };
  const payload = () => ({ name: draft.name, steps: draft.steps });

  body.replaceChildren(h('section', { class: 'slab editor' },
    h('h1', { text: existing ? `Modifier « ${existing.name} »` : 'Nouvel entonnoir' }),
    h('label', { class: 'editor-name' }, 'Nom', h('input', { class: 'field', name: 'nom-entonnoir', autocomplete: 'off', value: draft.name, maxlength: 100, placeholder: 'Achat en ligne…', oninput: (e) => { draft.name = e.target.value; } })),
    h('p', { class: 'hint', text: "Une visite franchit une étape si elle la rencontre après la précédente ; d'autres pages peuvent s'intercaler." }),
    list, pagesList, eventsList,
    h('button', { class: 'btn quiet', type: 'button', text: 'Ajouter une étape', disabled: draft.steps.length >= 12,
      onclick: () => { draft.steps.push({ name: '', kind: 'page', match: 'equals', pattern: '' }); drawSteps(); } }),
    error,
    h('div', { class: 'row-actions' },
      h('button', { class: 'btn', type: 'button', text: 'Enregistrer', onclick: guard(async () => {
        const saved = existing
          ? await api(`${ctx.root}/funnels/${existing.id}`, { method: 'PUT', body: payload() })
          : await api(`${ctx.root}/funnels`, { method: 'POST', body: payload() });
        close({ funnel: String(saved.id) });
      }) }),
      h('button', { class: 'btn quiet', type: 'button', text: 'Essayer sans enregistrer', onclick: guard(async () => {
        preview.replaceChildren(h('p', { class: 'empty', text: 'Calcul…' }));
        try {
          preview.replaceChildren(funnelReport(await api(`${ctx.root}/funnels/preview?${ctx.range()}`, { method: 'POST', body: { steps: draft.steps } })));
        } catch (e) { preview.replaceChildren(); throw e; }
      }) }),
      h('button', { class: 'btn quiet', type: 'button', text: 'Annuler', onclick: () => close({}) }),
      existing ? h('button', { class: 'btn quiet danger', type: 'button', text: 'Supprimer', onclick: guard(async () => {
        if (!confirm(`Supprimer l'entonnoir « ${existing.name} » ?`)) return;
        await api(`${ctx.root}/funnels/${existing.id}`, { method: 'DELETE' });
        close({ funnel: null });
      }) }) : null)),
  preview);
}

// ——— Parcours ———

const EXIT = '__sortie__';
const OTHERS = '__autres__';
const pathLabel = (label) => (label === EXIT ? 'Sortie du site' : label === OTHERS ? 'Autres pages' : label);

async function renderPaths(project, params) {
  const ctx = shell(project, params, 'parcours');
  const depth = Math.min(8, Math.max(2, Number(params.get('depth')) || 4));
  const start = params.get('start') || '';
  const startSelect = h('select', { class: 'field', 'aria-label': 'Point de départ', onchange: (e) => ctx.update({ start: e.target.value || null }) },
    h('option', { value: '', text: "Depuis l'entrée sur le site" }), start ? h('option', { value: start, text: `Depuis ${start}`, selected: true }) : null);
  const depthSelect = h('select', { class: 'field', 'aria-label': "Nombre d'étapes", onchange: (e) => ctx.update({ depth: e.target.value }) },
    [3, 4, 5, 6].map((n) => h('option', { value: n, text: `${n} étapes`, selected: n === depth })));
  const diagram = h('div', { class: 'paths' }, h('p', { class: 'empty', text: 'Calcul…' }));
  const note = h('p', { class: 'hint' });
  ctx.show(h('div', { class: 'toolbar' }, startSelect, depthSelect), h('section', { class: 'slab' }, diagram), note);

  api(`${ctx.root}/stats/breakdown?dim=page&limit=40&${ctx.range()}`).then((data) => {
    if (ctx.stale()) return;
    for (const row of data.rows) if (row.label !== start) startSelect.append(h('option', { value: row.label, text: `Depuis ${row.label}` }));
  }).catch(() => {});

  api(`${ctx.root}/paths?depth=${depth}&max_nodes=6&start=${encodeURIComponent(start)}&${ctx.range()}`).then((data) => {
    if (ctx.stale()) return;
    if (!data.matched) {
      const few = data.rounded && data.sessions_in_period > 0;
      return diagram.replaceChildren(h('p', { class: 'empty', text: few ? `Moins de cinq visiteurs ${start ? `sont passés par ${start}` : 'ont vu une page'} sur cette période.`
        : start ? `Aucune visite n'est passée par ${start} sur cette période.` : 'Aucune visite sur cette période.' }));
    }
    note.textContent = (start
      ? `${data.rounded ? `Environ ${nf.format(data.matched)} visites` : `${nf.format(data.matched)} visites sur ${nf.format(data.sessions_in_period)}`} sont passées par ${start}. Cliquez sur une page pour repartir de là.`
      : `${nf.format(data.matched)} visites. L'épaisseur d'un lien est proportionnelle au nombre de visites ; cliquez sur une page pour repartir de là.`)
      + (data.rounded ? ` ${ROUNDED}` : '');
    drawPaths(diagram, data, (label) => ctx.update({ start: label }));
  }).catch(ctx.fail(diagram));
}

function drawPaths(container, data, onPick) {
  // Colonnes : les pages de chaque niveau, puis les sorties venues du niveau précédent.
  const columns = data.levels.map((level) => level.map((n) => ({ label: n.label, sessions: n.sessions })));
  columns.push([]);
  for (const link of data.links) {
    if (link.to !== EXIT) continue;
    const column = columns[link.level + 1];
    const node = column.find((n) => n.label === EXIT) || column[column.push({ label: EXIT, sessions: 0 }) - 1];
    node.sessions += link.sessions;
  }
  while (columns.length && !columns.at(-1).length) columns.pop();
  // Arrondis chacun de son côté, les liens d'une page peuvent dépasser son nombre : elle est dessinée assez
  // haute pour les porter tous.
  const linked = (keep) => data.links.reduce((sum, link) => sum + (keep(link) ? link.sessions : 0), 0);
  columns.forEach((column, i) => column.forEach((node) => {
    node.size = Math.max(node.sessions, linked((l) => l.level === i && l.from === node.label), linked((l) => l.level === i - 1 && l.to === node.label));
  }));

  const nodeW = 10; const gap = 14; const labelW = 170;
  const W = Math.max(columns.length * (nodeW + labelW), container.clientWidth - 32);
  const H = 420; const top = 8;
  const tallest = Math.max(...columns.map((c) => c.reduce((s, n) => s + n.size, 0)));
  const scale = (H - top - gap * (Math.max(...columns.map((c) => c.length)) - 1)) / tallest;
  const colX = (i) => (columns.length === 1 ? 0 : (i * (W - nodeW - labelW)) / (columns.length - 1));
  columns.forEach((column, i) => {
    let y = top;
    for (const node of column) {
      Object.assign(node, { x: colX(i), y, h: Math.max(2, node.size * scale), out: 0, in: 0 });
      y += node.h + gap;
    }
  });

  const root = svg('svg', { viewBox: `0 0 ${W} ${H}`, width: W, height: H, role: 'img', 'aria-label': 'Diagramme des parcours de pages, niveau par niveau.' });
  const find = (level, label) => columns[level]?.find((n) => n.label === label);
  // Liens triés selon l'ordre des pages d'arrivée : moins de croisements.
  const links = [...data.links].sort((a, b) => a.level - b.level
    || columns[a.level].findIndex((n) => n.label === a.from) - columns[b.level].findIndex((n) => n.label === b.from)
    || columns[a.level + 1].findIndex((n) => n.label === a.to) - columns[b.level + 1].findIndex((n) => n.label === b.to));
  for (const link of links) {
    const from = find(link.level, link.from); const to = find(link.level + 1, link.to);
    if (!from || !to) continue;
    const t = Math.max(1, link.sessions * scale);
    const x1 = from.x + nodeW; const x2 = to.x; const mid = (x1 + x2) / 2;
    const y1 = from.y + from.out; const y2 = to.y + to.in;
    from.out += t; to.in += t;
    const band = svg('path', { class: link.to === EXIT ? 'flow exit' : 'flow',
      d: `M${x1},${y1}C${mid},${y1} ${mid},${y2} ${x2},${y2}L${x2},${y2 + t}C${mid},${y2 + t} ${mid},${y1 + t} ${x1},${y1 + t}Z` });
    const title = svg('title');
    title.textContent = `${pathLabel(link.from)} → ${pathLabel(link.to)} : ${nf.format(link.sessions)} ${link.sessions > 1 ? 'visites' : 'visite'}`;
    band.append(title);
    root.append(band);
  }
  columns.forEach((column) => {
    for (const node of column) {
      const special = node.label === EXIT || node.label === OTHERS;
      const group = svg('g', { class: `node${node.label === EXIT ? ' exit' : ''}${special ? '' : ' pick'}` });
      group.append(svg('rect', { x: node.x, y: node.y, width: nodeW, height: node.h, rx: 2 }));
      const name = svg('text', { x: node.x + nodeW + 8, y: node.y + Math.min(node.h / 2, 14) + 4, class: 'node-name' });
      const text = pathLabel(node.label);
      name.textContent = text.length > 22 ? text.slice(0, 21) + '…' : text;
      const count = svg('text', { x: node.x + nodeW + 8, y: node.y + Math.min(node.h / 2, 14) + 20, class: 'node-count' });
      count.textContent = nf.format(node.sessions);
      const title = svg('title');
      // Les sorties s'additionnent ici : une somme d'arrondis n'est l'arrondi de rien, elle ne s'écrit pas.
      const counted = !(data.rounded && node.label === EXIT);
      title.textContent = text + (counted ? ` : ${nf.format(node.sessions)} ${node.sessions > 1 ? 'visites' : 'visite'}` : '');
      group.append(title, name);
      if (counted && node.h >= 26) group.append(count);
      if (!special) {
        group.setAttribute('tabindex', '0');
        group.setAttribute('role', 'button');
        group.setAttribute('aria-label', `Repartir de ${text}`);
        group.addEventListener('click', () => onPick(node.label));
        group.addEventListener('keydown', (e) => (e.key === 'Enter' || e.key === ' ') && (e.preventDefault(), onPick(node.label)));
      }
      root.append(group);
    }
  });
  container.replaceChildren(root);
}

// ——— Rétention ———

const RETENTION_UNITS = { day: ['Jour', 'Jour', 'le lendemain'], week: ['Semaine', 'Sem.', 'la semaine suivante'], month: ['Mois', 'Mois', 'le mois suivant'] };
const monthLabel = new Intl.DateTimeFormat('fr-FR', { month: 'long', year: 'numeric', timeZone: 'UTC' });

async function renderRetention(project, params) {
  const ctx = shell(project, params, 'retention', { filtered: false });
  const unit = params.get('unit') in RETENTION_UNITS ? params.get('unit') : 'week';
  const unitSelect = h('select', { class: 'field', 'aria-label': 'Regrouper par', onchange: (e) => ctx.update({ unit: e.target.value === 'week' ? null : e.target.value }) },
    Object.entries(RETENTION_UNITS).map(([key, [label]]) => h('option', { value: key, text: `Par ${label.toLowerCase()}`, selected: key === unit })));
  const body = h('div', {}, h('p', { class: 'empty', text: 'Calcul…' }));
  ctx.show(h('div', { class: 'toolbar' }, unitSelect), body);
  try {
    const data = await api(`${ctx.root}/retention?from=${ctx.period.from}&to=${ctx.period.to}&unit=${unit}`);
    if (ctx.stale()) return;
    body.replaceChildren(...retentionTable(data, unit).filter(Boolean));
  } catch (error) {
    ctx.fail(body)(error);
  }
}

function retentionTable(data, unit) {
  const [, short, next] = RETENTION_UNITS[unit];
  if (!data.visitors) {
    return [h('section', { class: 'slab blank' },
      h('h2', { class: 'blank-title', text: 'Aucun visiteur reconnu n\'est arrivé sur cette période' }),
      h('p', { text: 'La rétention suit les visiteurs que le site reconnaît d\'une visite à l\'autre : ceux qui ont donné leur accord (synalyse(\'consent\', true)) et les utilisateurs connectés (synalyse(\'identify\', identifiant)). Les autres visiteurs sont anonymes d\'un jour à l\'autre et ne peuvent pas y figurer.' }))];
  }
  const cohortLabel = (start) => (unit === 'month' ? monthLabel.format(new Date(start + 'T00:00:00Z')) : unit === 'week' ? `Semaine du ${dayLabel(start)}` : dayLabel(start, longDay));
  const columns = Math.max(...data.cohorts.map((c) => c.values.length)) - 1;
  // Part de ceux qui reviennent à la période suivante, sur les cohortes pour lesquelles elle a commencé.
  const judged = data.cohorts.filter((c) => c.size > 0 && c.values.length > 1);
  const base = judged.reduce((sum, c) => sum + c.size, 0);
  const back = judged.reduce((sum, c) => sum + c.values[1], 0);
  const head = h('tr', {}, h('th', { scope: 'col', text: 'Première visite' }), h('th', { scope: 'col', class: 'num', text: 'Visiteurs' }),
    Array.from({ length: columns }, (_, i) => h('th', { scope: 'col', class: 'num', text: `${short} ${i + 1}` })));
  const rows = data.cohorts.map((cohort) => h('tr', {},
    h('th', { scope: 'row', text: cohortLabel(cohort.start) }),
    h('td', { class: 'num', text: nf.format(cohort.size) }),
    Array.from({ length: columns }, (_, i) => {
      const value = cohort.values[i + 1];
      if (value === undefined) return h('td', { class: 'cell pending', 'aria-label': 'Pas encore écoulé' });
      const share = cohort.size ? value / cohort.size : 0;
      const cell = h('td', { class: 'cell', text: cohort.size ? pf.format(share) : '–', title: `${nf.format(value)} sur ${nf.format(cohort.size)}` });
      cell.style.setProperty('--part', String(share));
      if (share > 0.55) cell.classList.add('strong');
      return cell;
    })));
  return [
    h('section', { class: 'slab funnel' },
      h('p', { class: 'funnel-summary' }, base
        ? [h('strong', { text: pf.format(back / base) }), `des visiteurs reconnus reviennent ${next}.`]
        : `${nf.format(data.visitors)} ${data.visitors > 1 ? 'visiteurs reconnus sont arrivés' : 'visiteur reconnu est arrivé'} ; la période suivante n'a pas encore commencé.`)),
    h('section', { class: 'slab retention' }, columns > 0
      ? h('table', {}, h('caption', { class: 'sr-only', text: 'Part des visiteurs de chaque cohorte revenus, période après période' }), h('thead', {}, head), h('tbody', {}, rows))
      : h('table', {}, h('thead', {}, head), h('tbody', {}, rows))),
    h('p', { class: 'hint', text: 'Chaque ligne suit les visiteurs reconnus arrivés pendant la période indiquée. Une case donne la part d\'entre eux revenue ensuite ; les cases vides ne sont pas encore écoulées. Les visiteurs anonymes n\'y figurent pas.' }),
  ];
}

// ——— Utilisateurs ———

const visitorName = (visitor) => visitor.user || `Visiteur ${visitor.id.slice(-6)}`;
const traitText = (traits) => Object.entries(traits).map(([key, value]) => `${key} : ${value}`).join(', ');

async function renderPeople(project, params) {
  const ctx = shell(project, params, 'utilisateurs', { dated: false });
  const body = h('div', {}, h('p', { class: 'empty', text: 'Chargement…' }));
  ctx.show(body);
  const selected = /^\d+$/.test(params.get('v') || '') ? params.get('v') : '';
  try {
    if (selected) {
      const [visitor, timeline] = await Promise.all([api(`${ctx.root}/visitors/${selected}`), api(`${ctx.root}/visitors/${selected}/events?limit=100`)]);
      if (!ctx.stale()) body.replaceChildren(...personProfile(ctx, visitor, timeline).filter(Boolean));
      return;
    }
    const q = (params.get('q') || '').trim();
    const list = await api(`${ctx.root}/visitors?limit=100${q ? '&q=' + encodeURIComponent(q) : ''}`);
    if (!ctx.stale()) body.replaceChildren(...peopleList(ctx, list, q).filter(Boolean));
  } catch (error) {
    ctx.fail(body)(error);
  }
}

function peopleList(ctx, list, q) {
  if (!list.total) {
    return [h('section', { class: 'slab blank' },
      h('h2', { class: 'blank-title', text: 'Aucun visiteur reconnu pour l\'instant' }),
      h('p', { text: 'Cette liste réunit les visiteurs que le site reconnaît d\'une visite à l\'autre. Dans une application, appelez synalyse(\'identify\', identifiant) quand un utilisateur est connecté ; vous pouvez joindre des propriétés : synalyse(\'identify\', \'42\', { offre: \'pro\' }).' }),
      h('p', { text: 'Sur un site public, synalyse(\'consent\', true) après l\'accord du visiteur suffit. Sans cela, un visiteur reste anonyme et ne figure pas ici.' }))];
  }
  const input = h('input', { class: 'field', type: 'search', name: 'q', value: q, placeholder: 'Rechercher un identifiant…', 'aria-label': 'Rechercher un utilisateur par son identifiant', autocomplete: 'off', spellcheck: 'false' });
  const search = h('form', { class: 'toolbar', role: 'search', onsubmit: (event) => { event.preventDefault(); ctx.update({ q: input.value.trim() || null }); } },
    input, h('button', { class: 'btn quiet', type: 'submit', text: 'Rechercher' }),
    q ? h('a', { class: 'btn quiet', href: ctx.href({ q: null }), text: 'Tout afficher' }) : null,
    h('span', { class: 'hint inline', text: `${nf.format(list.total)} ${list.total > 1 ? 'visiteurs reconnus' : 'visiteur reconnu'}, dont ${nf.format(list.users)} ${list.users > 1 ? 'utilisateurs identifiés' : 'utilisateur identifié'}` }));
  const rows = list.visitors.map((visitor) => h('li', {}, h('a', { class: 'rec person', href: ctx.href({ v: visitor.id, q: null }) },
    h('span', { class: 'rec-when', text: visitorName(visitor) }),
    h('span', { class: 'rec-page', text: traitText(visitor.traits) || (visitor.user ? '' : 'A donné son accord') }),
    h('span', { class: 'rec-fig' }, h('strong', { text: nf.format(visitor.sessions) }), visitor.sessions > 1 ? ' visites' : ' visite'),
    h('span', { class: 'rec-fig', text: `Vu le ${fullDate.format(new Date(visitor.last_seen))}` }),
    h('span', { class: 'rec-place', text: `Arrivé le ${dayLabel(visitor.first_seen.slice(0, 10))}` }))));
  return [search,
    h('section', { class: 'slab' }, rows.length ? h('ul', { class: 'recs' }, rows) : h('p', { class: 'empty', text: `Aucun utilisateur ne correspond à « ${q} ».` })),
    list.next_cursor ? h('p', { class: 'hint', text: 'Seuls les 100 visiteurs vus le plus récemment sont affichés. Utilisez la recherche pour en trouver un autre.' }) : null];
}

function personProfile(ctx, visitor, timeline) {
  const traits = Object.entries(visitor.traits);
  const sessions = visitor.recent_sessions.map((session) => h('li', {}, h('div', { class: 'rec person' },
    h('span', { class: 'rec-when', text: fullDate.format(new Date(session.started_at)) }),
    h('span', { class: 'rec-page', text: session.entry_path === session.exit_path ? session.entry_path : `${session.entry_path} → ${session.exit_path}` }),
    h('span', { class: 'rec-fig' }, h('strong', { text: nf.format(session.pageviews) }), `${session.pageviews > 1 ? ' pages' : ' page'} en ${duration(session.duration_seconds)}`),
    h('span', { class: 'rec-fig', text: session.referrer || CHANNELS[session.channel] }),
    h('span', { class: 'rec-place', text: [DEVICES[session.device], session.browser, session.os].filter((part) => part && part !== 'Inconnu').join(', ') }))));
  const events = timeline.events.map((event) => h('li', { class: event.kind === 'event' ? 'tl event' : 'tl' },
    h('time', { datetime: event.ts, text: fullDate.format(new Date(event.ts)) }),
    h('span', { class: 'tl-what' }, event.kind === 'event' ? h('strong', { text: eventLabel(event.name) }) : event.path,
      event.kind === 'event' ? (event.path ? h('span', { class: 'tl-where', text: ` sur ${event.path}` }) : null) : event.title ? h('span', { class: 'tl-where', text: ` ${event.title}` }) : null)));
  return [
    h('div', { class: 'toolbar' },
      h('a', { class: 'btn quiet', href: ctx.href({ v: null }), text: 'Tous les utilisateurs' }),
      visitor.recordings ? h('a', { class: 'btn quiet', href: `#p/${ctx.project.id}/enregistrements?visiteur=${visitor.id}`, text: `${nf.format(visitor.recordings)} ${visitor.recordings > 1 ? 'enregistrements' : 'enregistrement'}` }) : null),
    h('section', { class: 'slab funnel' },
      h('h2', { class: 'blank-title', text: visitorName(visitor) }),
      h('dl', { class: 'facts' },
        h('div', {}, h('dt', { text: 'Type' }), h('dd', { text: visitor.user ? 'Utilisateur identifié par le site' : 'Visiteur ayant donné son accord' })),
        h('div', {}, h('dt', { text: 'Première visite' }), h('dd', { text: fullDate.format(new Date(visitor.first_seen)) })),
        h('div', {}, h('dt', { text: 'Dernière visite' }), h('dd', { text: fullDate.format(new Date(visitor.last_seen)) })),
        h('div', {}, h('dt', { text: 'Visites' }), h('dd', { text: nf.format(visitor.sessions) })),
        traits.map(([key, value]) => h('div', {}, h('dt', { text: key }), h('dd', { text: String(value) }))))),
    h('h2', { class: 'part-title', text: 'Dernières visites' }),
    h('section', { class: 'slab' }, sessions.length ? h('ul', { class: 'recs' }, sessions) : h('p', { class: 'empty', text: 'Aucune visite.' })),
    h('h2', { class: 'part-title', text: 'Dernières pages vues et actions' }),
    h('section', { class: 'slab' }, events.length ? h('ol', { class: 'timeline' }, events) : h('p', { class: 'empty', text: 'Aucune activité.' })),
    timeline.next_cursor ? h('p', { class: 'hint', text: 'Seules les 100 dernières pages vues et actions sont affichées.' }) : null,
  ];
}

// ——— Enregistrements de session ———

const fullDate = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
const megabytes = (bytes) => (bytes < 104858 ? `${nf.format(Math.ceil(bytes / 1024))} Ko` : `${new Intl.NumberFormat('fr-FR', { maximumFractionDigits: bytes < 10485760 ? 1 : 0 }).format(bytes / 1048576)} Mo`);
const recordingPlace = (rec) => [DEVICES[rec.device], rec.browser, rec.os].filter((part) => part && part !== 'Inconnu').join(', ');

async function renderRecordings(project, params) {
  const ctx = shell(project, params, 'enregistrements', { dated: false });
  const body = h('div', {}, h('p', { class: 'empty', text: 'Chargement…' }));
  ctx.show(body);
  const selected = params.get('rec');
  try {
    if (selected) {
      const rec = await api(`${ctx.root}/recordings/${encodeURIComponent(selected)}`);
      if (!ctx.stale()) body.replaceChildren(...recordingPlayer(ctx, rec).filter(Boolean));
      return;
    }
    const minActive = [0, 10, 60].includes(Number(params.get('actif'))) ? Number(params.get('actif')) : 0;
    const visitor = /^\d+$/.test(params.get('visiteur') || '') ? params.get('visiteur') : '';
    const [settings, list] = await Promise.all([
      api(ctx.root),
      api(`${ctx.root}/recordings?limit=50&min_active=${minActive}${visitor ? '&visitor=' + visitor : ''}`),
    ]);
    if (ctx.stale()) return;
    body.replaceChildren(...recordingList(ctx, settings.recording, list, minActive, visitor).filter(Boolean));
  } catch (error) {
    ctx.fail(body)(error);
  }
}

function recordingList(ctx, settings, list, minActive, visitor) {
  const form = recordingSettings(ctx, settings);
  if (!list.total) {
    return [h('section', { class: 'slab blank' },
      h('h2', { class: 'blank-title', text: settings.enabled ? 'Aucun enregistrement pour l\'instant' : 'Revoyez une visite comme si vous y étiez' }),
      h('p', { text: settings.enabled
        ? 'Les enregistrements sont activés. Une visite apparaît ici dès que le visiteur a donné son accord, ou qu\'un utilisateur connecté est identifié par votre application.'
        : 'Un enregistrement rejoue ce que le visiteur a vu et fait : souris, clics, défilement, navigation. Ce qu\'il saisit n\'est jamais capté : champs masqués, cases à cocher et champs cachés retirés.' }),
      h('p', { text: 'Seuls sont enregistrés les visiteurs qui y ont consenti : votre site appelle synalyse(\'consent\', true) après leur accord, ou synalyse(\'identify\', identifiant) pour un utilisateur connecté.' })), form];
  }
  const filter = h('select', { class: 'field', 'aria-label': 'Durée d\'activité', onchange: (e) => ctx.update({ actif: e.target.value === '0' ? null : e.target.value }) },
    [[0, 'Toutes les durées'], [10, 'Au moins 10 s d\'activité'], [60, 'Au moins 1 min d\'activité']].map(([value, label]) => h('option', { value, text: label, selected: value === minActive })));
  const rows = list.recordings.map((rec) => h('li', {}, h('a', { class: 'rec', href: ctx.href({ rec: rec.id }) },
    h('span', { class: 'rec-when', text: fullDate.format(new Date(rec.started_at)) }),
    h('span', { class: 'rec-page', text: rec.entry_path || '/', title: rec.entry_host + rec.entry_path }),
    h('span', { class: 'rec-fig' }, h('strong', { text: duration(rec.active_ms / 1000) }), ` actif sur ${duration(rec.duration_ms / 1000)}`),
    h('span', { class: 'rec-fig', text: `${nf.format(rec.pages)} ${rec.pages > 1 ? 'pages' : 'page'}, ${nf.format(rec.clicks)} ${rec.clicks > 1 ? 'clics' : 'clic'}` }),
    h('span', { class: 'rec-place', text: recordingPlace(rec) }))));
  return [
    h('div', { class: 'toolbar' }, filter,
      visitor ? h('a', { class: 'btn quiet', href: ctx.href({ visiteur: null }), text: 'Tous les visiteurs' }) : null,
      h('span', { class: 'hint inline', text: `${nf.format(list.total)} ${list.total > 1 ? 'enregistrements' : 'enregistrement'}, ${megabytes(list.stored_bytes)} sur ${nf.format(settings.max_mb)} Mo` })),
    h('section', { class: 'slab' }, rows.length
      ? h('ul', { class: 'recs' }, rows)
      : h('p', { class: 'empty', text: 'Aucun enregistrement ne correspond à ce filtre.' })),
    list.next_cursor ? h('p', { class: 'hint', text: 'Seuls les 50 enregistrements les plus récents sont affichés.' }) : null,
    form,
  ];
}

function recordingSettings(ctx, settings) {
  const error = h('p', { class: 'error', role: 'alert' });
  const enabled = h('input', { type: 'checkbox', name: 'enabled', checked: settings.enabled });
  const mask = h('input', { type: 'checkbox', name: 'mask_text', checked: settings.mask_text });
  const number = (name, value, min, max) => h('input', { class: 'field', type: 'number', name, value, min, max, step: 1, required: true, inputmode: 'numeric', autocomplete: 'off' });
  const sample = number('sample', settings.sample, 1, 100);
  const retention = number('retention_days', settings.retention_days, 1, 365);
  const cap = number('max_mb', settings.max_mb, 10, 100000);
  const save = h('button', { class: 'btn', type: 'submit', text: 'Enregistrer les réglages' });
  return h('details', { class: 'slab settings', open: !settings.enabled }, h('summary', { text: 'Réglages des enregistrements' }),
    h('form', { class: 'form', onsubmit: async (event) => {
      event.preventDefault();
      save.disabled = true;
      error.textContent = '';
      try {
        await api(ctx.root, { method: 'PATCH', body: { recording: {
          enabled: enabled.checked, mask_text: mask.checked,
          sample: Number(sample.value), retention_days: Number(retention.value), max_mb: Number(cap.value),
        } } });
        render();
      } catch (failure) {
        error.textContent = failure.status === 403 ? 'Seul un administrateur du site peut modifier ces réglages.' : failure.message;
        save.disabled = false;
      }
    } },
      h('label', { class: 'check' }, enabled, h('span', {}, 'Enregistrer les visites', h('small', { text: 'Uniquement celles des visiteurs qui y ont consenti ou des utilisateurs identifiés.' }))),
      h('label', { class: 'check' }, mask, h('span', {}, 'Masquer tout le texte des pages', h('small', { text: 'Les champs de saisie et les zones éditables sont toujours masqués, les cases à cocher retirées. Pour masquer une zone précise, ajoutez-lui l\'attribut data-synalyse-mask ; data-synalyse-block la retire entièrement.' }))),
      h('div', { class: 'settings-grid' },
        h('label', {}, 'Part des visites enregistrées (%)', sample),
        h('label', {}, 'Conservation (jours)', retention),
        h('label', {}, 'Plafond de stockage (Mo)', cap)),
      error, save));
}

function recordingPlayer(ctx, rec) {
  const error = h('p', { class: 'error', role: 'alert' });
  const remove = h('button', { class: 'btn quiet danger', type: 'button', text: 'Supprimer', onclick: async () => {
    if (!confirm('Supprimer définitivement cet enregistrement ?')) return;
    remove.disabled = true;
    try {
      await api(`${ctx.root}/recordings/${rec.id}`, { method: 'DELETE' });
      location.hash = ctx.href({ rec: null });
    } catch (failure) {
      error.textContent = failure.status === 403 ? 'Votre rôle ne permet pas de supprimer un enregistrement.' : failure.message;
      remove.disabled = false;
    }
  } });
  const frame = h('iframe', { src: `/player#${ctx.project.id}/${rec.id}`, title: 'Lecture de l\'enregistrement', allow: 'fullscreen', referrerpolicy: 'no-referrer' });
  // Le cadre prend les proportions de la fenêtre du visiteur, plus la place des commandes : pas de bandes vides.
  const fit = () => {
    if (!frame.isConnected) return window.removeEventListener('resize', fit);
    if (!rec.view_w || !rec.view_h) return;
    const width = frame.clientWidth;
    const controls = width < 620 ? 136 : 58;
    frame.style.height = `${Math.round(Math.max(260, Math.min(window.innerHeight * 0.78, width * rec.view_h / rec.view_w + controls)))}px`;
  };
  window.addEventListener('resize', fit);
  requestAnimationFrame(fit);
  return [
    h('div', { class: 'toolbar' },
      h('a', { class: 'btn quiet', href: ctx.href({ rec: null }), text: 'Tous les enregistrements' }),
      h('a', { class: 'btn quiet', href: ctx.href({ rec: null, visiteur: rec.visitor }), text: 'Autres visites de ce visiteur' }),
      h('span', { class: 'spacer' }), remove),
    error,
    h('section', { class: 'slab player' }, frame),
    h('dl', { class: 'facts' },
      h('div', {}, h('dt', { text: 'Début' }), h('dd', { text: fullDate.format(new Date(rec.started_at)) })),
      h('div', {}, h('dt', { text: 'Page d\'entrée' }), h('dd', { text: rec.entry_host + rec.entry_path })),
      h('div', {}, h('dt', { text: 'Activité' }), h('dd', { text: `${duration(rec.active_ms / 1000)} sur ${duration(rec.duration_ms / 1000)}` })),
      h('div', {}, h('dt', { text: 'Pages et clics' }), h('dd', { text: `${nf.format(rec.pages)} et ${nf.format(rec.clicks)}` })),
      h('div', {}, h('dt', { text: 'Appareil' }), h('dd', { text: recordingPlace(rec) || 'Inconnu' })),
      h('div', {}, h('dt', { text: 'Fenêtre' }), h('dd', { text: rec.view_w ? `${rec.view_w} × ${rec.view_h}` : 'Inconnue' }))),
  ];
}

// ——— Administration : état du service et journal d'audit ———
// Réservés aux propriétaires et administrateurs de l'organisation du site ; le serveur vérifie de son côté.

const ADMIN_SECTIONS = [['etat', 'État'], ['journal', 'Journal']];
/** Organisation du site, si l'utilisateur l'administre. */
const administered = (project) => me.organizations.find((org) => org.id === project.org_id && ['owner', 'admin'].includes(org.role));
const span = (s) => (s < 120 ? `${nf.format(s)} s` : s < 7200 ? `${nf.format(Math.floor(s / 60))} min` : s < 172800 ? `${nf.format(Math.floor(s / 3600))} h` : `${nf.format(Math.floor(s / 86400))} j`);
const ago = (s) => (s === null || s === undefined ? 'jamais' : s < 5 ? 'à l’instant' : `il y a ${span(s)}`);
const gigabytes = (bytes) => `${new Intl.NumberFormat('fr-FR', { maximumFractionDigits: 1 }).format(bytes / 1e9)} Go`;
const capitalize = (text) => text.charAt(0).toUpperCase() + text.slice(1);
const count = (n, one, many) => `${nf.format(n)} ${n > 1 ? many : one}`;
const clock = new Intl.DateTimeFormat('fr-FR', { hour: '2-digit', minute: '2-digit', second: '2-digit' });
const logDay = new Intl.DateTimeFormat('fr-FR', { day: 'numeric', month: 'short', year: 'numeric' });
/** Pastille d'état : la couleur double toujours un mot. */
const stateMark = (tone, text) => h('span', { class: `state ${tone}` }, h('i', { 'aria-hidden': 'true' }), text);
/** Jauge ; la largeur passe par le CSSOM, la politique de sécurité refusant l'attribut style. */
function meter(part, tone = '') {
  const fill = h('i');
  // Une jauge non vide se voit toujours, même à 0,1 % ; une jauge vide reste vide.
  fill.style.width = part > 0 ? `${Math.max(1, Math.min(100, part * 100))}%` : '0';
  return h('span', { class: `meter ${tone}`, 'aria-hidden': 'true' }, fill);
}

const SERVER_ROLES = { web: 'interface', ingest: 'collecte', query: 'requêtes', worker: 'tâches de fond' };
const TASKS = {
  partitions: ['Partitions mensuelles', 'Prépare les tables du mois en cours et du suivant.'],
  salts_purge: ['Renouvellement des sels', 'Efface les sels des jours passés : un visiteur anonyme n’est pas reconnu le lendemain.'],
  retention: ['Conservation des visites', 'Agrège puis supprime les visites détaillées au-delà du délai de chaque site.'],
  recordings_purge: ['Purge des enregistrements', 'Supprime les enregistrements expirés ou au-delà du plafond de stockage.'],
  projects_purge: ['Effacement des sites supprimés', 'Efface par étapes toutes les données d’un site supprimé.'],
  audit_purge: ['Purge du journal', 'Applique les durées de garde du journal d’audit et de ses adresses IP.'],
};
const LOSSES = {
  partition: 'Partition du mois absente', queue_full: 'File d’écriture pleine', write_error: 'Erreur d’écriture',
  data_error: 'Refusé par la base',
};
const REJECTIONS = {
  robot: 'Robot reconnu', do_not_track: 'Refus du suivi', excluded: 'Adresse exclue', unknown_project: 'Site ou clé inconnus', invalid_event: 'Événement invalide',
  payload: 'Requête illisible', import: 'Import refusé', recording: 'Enregistrement refusé',
  saturated: 'Serveur saturé', properties: 'Propriétés trop lourdes',
};
const ALERT_LEVELS = { error: ['Erreur', 'bad'], warning: ['Attention', 'warn'], info: ['À savoir', 'idle'] };

async function renderStatus(project, params) {
  const org = administered(project);
  if (!org) return go(`p/${project.id}`);
  const ctx = shell(project, params, 'etat', { dated: false, title: 'État du service' });
  const body = h('div', {}, h('p', { class: 'empty', text: 'Lecture de l’état du service…' }));
  const stamp = h('span', { class: 'hint inline' });
  // allSites : la liste complète des sites est demandée (ouverte une fois, elle le reste).
  const view = { allSites: false, loading: false };
  const load = async () => {
    if (view.loading) return;
    view.loading = true;
    try {
      const snapshot = await api(`/api/v1/orgs/${org.id}/status${view.allSites ? '?retention=all' : ''}`);
      if (ctx.stale()) return;
      body.replaceChildren(...statusView(snapshot, view));
      stamp.textContent = `Relevé à ${clock.format(new Date(snapshot.at))}, Synalyse ${snapshot.version}. Mis à jour toutes les 30 secondes.`;
    } catch (error) {
      ctx.fail(body)(error);
    } finally {
      view.loading = false;
    }
  };
  view.reload = load;
  ctx.show(h('div', { class: 'toolbar' }, h('button', { class: 'btn quiet', type: 'button', text: 'Actualiser', onclick: load }), stamp), body);
  // L'écran se tient à jour tant qu'il reste affiché.
  const timer = setInterval(() => {
    if (ctx.stale()) return clearInterval(timer);
    if (document.visibilityState === 'visible') load();
  }, 30000);
  await load();
}

function statusView(s, view) {
  const live = s.servers.filter((srv) => !srv.stale);
  const sum = (key) => live.reduce((total, srv) => total + (Number(srv.stats?.[key]) || 0), 0);
  // Pertes et refus viennent de la base : tous les serveurs, arrêtés compris.
  const counted = (counts, labels) => Object.entries(labels).map(([reason, label]) => [label, Number(counts?.[reason]) || 0]);
  const total = (counts) => Object.values(counts || {}).reduce((n, v) => n + (Number(v) || 0), 0);
  const lost = counted(s.ingest.lost_7d, LOSSES);
  const lostDay = total(s.ingest.lost_24h);
  const lostWeek = total(s.ingest.lost_7d);
  const queue = sum('queue');
  const capacity = sum('queue_capacity');
  const fill = capacity ? queue / capacity : 0;
  // Les compteurs d'écriture ne sont rendus que dans la vue de l'instance.
  const has = (key) => live.some((srv) => srv.stats && key in srv.stats);
  const gauge = (label, value, note, extra = null, tone = null) => h('div', { class: tone }, h('dt', { text: label }), h('dd', {}, value, h('small', { text: note }), extra));
  const nodes = [statusVerdict(s)];
  if (!s.database || s.schema) return nodes;
  nodes.push(
    h('h2', { class: 'part-title', text: 'Collecte et écriture' }),
    h('section', { class: 'slab' },
      h('dl', { class: 'gauges' },
        gauge('File d’écriture', megabytes(queue), `sur ${megabytes(capacity)}`, meter(fill, fill >= 0.8 ? 'warn' : ''), fill >= 0.8 ? 'warn' : null),
        gauge('En transit', megabytes(sum('bytes_in_flight')), has('admission_capacity') ? `reçus, pas encore écrits ; corps admis : ${megabytes(sum('admitted'))} sur ${megabytes(sum('admission_capacity'))}` : 'reçus, pas encore écrits'),
        has('written') ? gauge('Collectés', nf.format(sum('written')), 'événements écrits en base') : null,
        has('imported') ? gauge('Importés', nf.format(sum('imported')), 'événements, historique et API') : null,
        gauge('Pertes sur 24 heures', nf.format(lostDay), lostDay ? 'acceptés mais pas écrits' : 'aucun événement perdu', null, lostDay ? 'bad' : null)),
      h('div', { class: 'tallies' }, tally('Pertes sur 7 jours, par cause', lost),
        s.ingest.rejected_7d ? tally('Refus sur 7 jours, par motif', counted(s.ingest.rejected_7d, REJECTIONS)) : null)),
    h('p', { class: 'hint', text: `${s.ingest.rejected_7d ? 'Pertes et refus' : 'Pertes'} : tous les serveurs, arrêtés compris.${has('written') ? ' Collectés et importés : depuis le démarrage de chaque serveur actif.' : ''}${s.ingest.rejected_7d ? ' Un refus est voulu : robot, refus du suivi, site inconnu.' : ''} Une perte est un événement accepté que la base n’a pas reçu${lostWeek ? '.' : ' : aucune cette semaine.'}` }),
    h('h2', { class: 'part-title', text: 'Serveurs' }),
    h('section', { class: 'slab' }, s.servers.length
      ? h('ul', { class: 'lines' }, [...s.servers].sort((a, b) => a.stale - b.stale).map((srv) => serverLine(s, srv)))
      : h('p', { class: 'empty', text: 'Aucun serveur n’a donné signe de vie depuis une journée.' })),
    h('h2', { class: 'part-title', text: 'Tâches de fond' }),
    h('section', { class: 'slab' }, h('ul', { class: 'lines' }, s.tasks.map((task) => taskLine(s, task)))),
    ...retentionPanel(s, view),
    h('h2', { class: 'part-title', text: 'Stockage' }),
    storagePanel(s));
  return nodes;
}

function statusVerdict(s) {
  const errors = s.alerts.filter((a) => a.level === 'error').length;
  const warnings = s.alerts.filter((a) => a.level === 'warning').length;
  const [tone, title] = !s.database ? ['bad', 'Base de données injoignable']
    : errors ? ['bad', errors > 1 ? `${errors} problèmes à corriger` : 'Un problème à corriger']
      : warnings ? ['warn', warnings > 1 ? `${warnings} points à surveiller` : 'Un point à surveiller']
        : ['ok', 'Tout fonctionne'];
  const base = !s.database ? 'Synalyse ne joint plus sa base de données : le reste de l’état est inconnu.'
    : s.schema ? 'Base de données joignable, mais son schéma ne correspond pas à cette version : le reste de l’état est illisible.'
      : 'Base de données joignable, schéma à jour.';
  const order = { error: 0, warning: 1, info: 2 };
  const alerts = [...s.alerts].sort((a, b) => (order[a.level] ?? 3) - (order[b.level] ?? 3));
  return h('section', { class: 'slab verdict' },
    h('h2', {}, stateMark(tone, title)),
    h('p', { class: 'hint', text: base }),
    alerts.length ? h('ul', { class: 'alerts' }, alerts.map((alert) => {
      const [word, level] = ALERT_LEVELS[alert.level] || ALERT_LEVELS.info;
      return h('li', { class: level }, h('span', { class: 'level', text: word }), h('span', { text: capitalize(alert.message) }));
    })) : null);
}

function tally(title, rows) {
  const total = rows.reduce((sum, [, n]) => sum + n, 0);
  return h('div', { class: 'tally' }, h('h3', {}, title, h('span', { text: nf.format(total) })),
    h('dl', {}, rows.map(([label, n]) => h('div', { class: n ? null : 'zero' }, h('dt', { text: label }), h('dd', { text: nf.format(n) })))));
}

function serverLine(s, srv) {
  const uptime = Math.max(0, Math.round((Date.parse(s.at) - Date.parse(srv.started_at)) / 1000));
  const roles = srv.roles.split(',').map((role) => SERVER_ROLES[role] || role).join(', ');
  const queue = Number(srv.stats?.queue) || 0;
  return h('li', {},
    h('span', {}, h('strong', { class: 'ident', translate: 'no', text: srv.name }), h('span', { class: 'sub', text: capitalize(roles) })),
    h('span', {}, srv.stale ? stateMark('warn', 'Muet') : stateMark('ok', 'Actif'),
      h('span', { class: 'sub', text: srv.stale ? `Dernier signal ${ago(srv.age_seconds)}` : `Signal ${ago(srv.age_seconds)}` })),
    h('span', { class: 'fig' }, 'Démarré ', h('b', { text: ago(uptime) }), h('span', { class: 'sub', text: `Version ${srv.version}` })),
    h('span', { class: 'fig' }, 'File ', h('b', { text: megabytes(queue) }), ` sur ${megabytes(Number(srv.stats?.queue_capacity) || 0)}`));
}

function taskLine(s, task) {
  const [label, about] = TASKS[task.task] || [task.task, ''];
  const state = task.holder ? stateMark('ok', 'En cours')
    : task.failing ? stateMark('bad', 'En erreur')
      : task.overdue ? stateMark('warn', 'En retard')
        : task.last_ok ? stateMark('ok', 'À jour') : stateMark('idle', 'Pas encore passée');
  const next = task.next_run ? Math.round((Date.parse(task.next_run) - Date.parse(s.at)) / 1000) : null;
  const detail = task.rows > 1
    ? [task.failing ? `${count(task.failing, 'site en erreur', 'sites en erreur')}` : null, task.overdue ? `${count(task.overdue, 'site en retard', 'sites en retard')}` : null].filter(Boolean).join(', ')
    : '';
  // Une erreur écrite par un serveur d'une version antérieure n'a pas de date : elle reste affichée, sans âge.
  const error = task.last_error
    ? h('span', { class: 'fig' }, 'Erreur ', h('b', { text: task.last_error_at ? ago(task.last_error_age_seconds) : 'depuis une date inconnue' }))
    : task.last_error_at
      ? h('span', { class: 'fig' }, 'Dernière erreur ', h('b', { text: ago(task.last_error_age_seconds) }), h('span', { class: 'sub', text: 'Résolue' }))
      : h('span', { class: 'fig', text: 'Aucune erreur connue' });
  return h('li', {},
    h('span', {}, h('strong', { text: label }), h('span', { class: 'sub', text: about })),
    h('span', {}, state, detail ? h('span', { class: 'sub', text: detail }) : null),
    h('span', { class: 'fig' }, 'Dernier succès ', h('b', { text: ago(task.last_ok_age_seconds) }),
      h('span', { class: 'sub', text: next === null ? '' : next > 0 ? `Prochain passage dans ${span(next)}` : 'Passage dû' })),
    error,
    task.last_error ? h('p', { class: 'problem', text: task.last_error }) : null);
}

/** Conservation par site : les comptes viennent du serveur, la liste complète est demandée à l'ouverture. */
function retentionPanel(s, view) {
  const r = s.retention;
  if (!r.projects) return [];
  const at = Date.parse(s.at);
  const line = (p) => {
    const next = p.next_run ? Math.round((Date.parse(p.next_run) - at) / 1000) : null;
    return h('li', {},
      h('span', {}, h('strong', { text: p.name }), h('span', { class: 'sub', text: `Site n° ${p.project_id}` })),
      h('span', {}, p.last_error ? stateMark('bad', 'En erreur') : p.late ? stateMark('warn', 'En retard') : p.last_ok ? stateMark('ok', 'À jour') : stateMark('idle', 'Premier passage à venir')),
      h('span', { class: 'fig' }, 'Dernier succès ', h('b', { text: ago(p.last_ok_age_seconds) })),
      h('span', { class: 'fig', text: next === null ? 'Passage à planifier' : next > 0 ? `Prochain passage dans ${span(next)}` : 'Passage dû' }),
      p.last_error ? h('p', { class: 'problem', text: p.last_error }) : null);
  };
  const flagged = r.listed.filter((p) => p.last_error || p.late);
  const summary = r.flagged
    ? `${count(r.flagged, 'site demande', 'sites demandent')} votre attention, sur ${count(r.projects, 'site', 'sites')}.`
    : r.projects > 1 ? `Les ${nf.format(r.projects)} sites de l’organisation sont à jour.` : 'Le site de l’organisation est à jour.';
  const detail = [r.failing ? count(r.failing, 'en erreur', 'en erreur') : null, r.late ? count(r.late, 'en retard', 'en retard') : null,
    r.waiting ? `${count(r.waiting, 'site attend', 'sites attendent')} son premier passage` : null].filter(Boolean).join(', ');
  const list = h('ul', { class: 'lines compact' });
  if (r.complete) list.append(...r.listed.map(line));
  else list.append(h('li', { class: 'empty', text: 'Lecture de la liste complète…' }));
  const all = h('details', { class: 'more', ontoggle: () => {
    // La liste complète n'est demandée qu'à l'ouverture : une organisation peut compter des centaines de sites.
    if (all.open && !view.allSites) { view.allSites = true; view.reload(); }
  } }, h('summary', { text: r.projects > 1 ? `Voir les ${nf.format(r.projects)} sites` : 'Voir le site' }), list);
  if (view.allSites && r.complete) all.open = true;
  const shown = flagged.slice(0, 20);
  return [
    h('h2', { class: 'part-title', text: 'Conservation par site' }),
    h('section', { class: 'slab' },
      h('p', { class: 'lead-line' }, stateMark(r.failing ? 'bad' : r.flagged ? 'warn' : 'ok', summary),
        detail ? h('span', { class: 'sub', text: capitalize(detail) + '.' }) : null),
      shown.length ? h('ul', { class: 'lines' }, shown.map(line)) : null,
      r.flagged > shown.length ? h('p', { class: 'hint pad', text: `Et ${count(r.flagged - shown.length, 'autre', 'autres')} dans la liste complète.` }) : null,
      all),
  ];
}

/** Une ligne de disque : place libre, total, jauge ; seuils de l'alerte du serveur (10 %, 5 %). */
function diskLine(label, disk, path) {
  const free = disk.free_bytes / disk.total_bytes;
  const tone = free < 0.05 ? 'bad' : free < 0.1 ? 'warn' : 'ok';
  return h('span', { class: 'store-line disk' },
    stateMark(tone, `${label}${gigabytes(disk.free_bytes)} libres`),
    h('small', {}, `sur ${gigabytes(disk.total_bytes)}, soit ${pf.format(free)} libres`, path ? ', dans ' : '', path ? h('span', { class: 'ident', translate: 'no', text: path }) : null),
    meter(1 - free, tone === 'ok' ? '' : tone));
}

function storagePanel(s) {
  const partitions = h('div', {}, h('dt', { text: 'Partitions' }), h('dd', {}, s.partitions.map((p) => h('span', { class: 'store-line' },
    stateMark(p.present ? 'ok' : p.current ? 'bad' : 'warn', `${capitalize(monthLabel.format(new Date(p.month + 'T00:00:00Z')))} : ${p.present ? 'prête' : 'absente'}`)))));
  const old = s.backup && s.backup.age_seconds > 48 * 3600;
  const backup = h('div', {}, h('dt', { text: 'Dernière sauvegarde' }), s.backup
    ? h('dd', {}, stateMark(old ? 'warn' : 'ok', capitalize(ago(s.backup.age_seconds))), h('small', { text: logDay.format(new Date(s.backup.at)) + ', ' + clock.format(new Date(s.backup.at)) }))
    : h('dd', {}, stateMark('idle', 'Inconnue'), h('small', { text: 'Après chaque sauvegarde réussie, écrivez sa date dans le fichier last-backup, à la racine du dossier de données.' })));
  // Le disque de chaque serveur actif, tel que son battement le rapporte ; sinon celui du processus qui répond.
  const disks = s.servers.filter((srv) => !srv.stale && srv.stats?.disk?.total_bytes);
  const several = disks.length > 1;
  const lines = disks.length
    ? disks.map((srv) => diskLine(several ? `${srv.name} : ` : '', srv.stats.disk, several ? null : s.disk?.path))
    : s.disk?.total_bytes ? [diskLine('', s.disk, s.disk.path)] : [];
  const disk = h('div', {}, h('dt', { text: several ? 'Disques des données' : 'Disque des données' }),
    h('dd', {}, lines.length ? lines : stateMark('idle', 'Illisible')));
  const size = s.database_size_bytes == null ? null
    : h('div', {}, h('dt', { text: 'Base de données' }), h('dd', {}, h('b', { text: gigabytes(s.database_size_bytes) }), h('small', { text: 'index et tables partitionnées compris' })));
  return h('section', { class: 'slab' }, h('dl', { class: 'store' }, partitions, backup, disk, size));
}

// ——— Journal d'audit ———

const AUDIT_FILTERS = [
  ['', 'Toutes les actions'], ['auth.', 'Connexions'], ['support.', 'Support'], ['token.', 'Jetons d’API'], ['project.', 'Sites'],
  ['member.', 'Rôles'], ['goal.', 'Objectifs'], ['funnel.', 'Entonnoirs'], ['recording.', 'Enregistrements'], ['org.', 'Organisation'],
  ['account.', 'Comptes'], ['jobs.', 'Tâches de fond'], ['audit.', 'Purges du journal'],
];
const AUDIT_ACTIONS = {
  'auth.login': 'Connexion', 'auth.login_failed': 'Connexion refusée', 'auth.login_blocked': 'Connexions bloquées', 'auth.logout': 'Déconnexion',
  'account.create': 'Compte créé', 'account.support': 'Compte du support', 'org.update': 'Organisation modifiée',
  'project.create': 'Site ajouté', 'project.update': 'Site modifié', 'project.delete': 'Site supprimé', 'project.erase': 'Données du site effacées', 'member.update': 'Rôle sur un site modifié',
  'token.create': 'Jeton d’API créé', 'token.revoke': 'Jeton d’API révoqué',
  'goal.create': 'Objectif créé', 'goal.update': 'Objectif modifié', 'goal.delete': 'Objectif supprimé',
  'funnel.create': 'Entonnoir créé', 'funnel.update': 'Entonnoir modifié', 'funnel.delete': 'Entonnoir supprimé',
  'recording.delete': 'Enregistrement supprimé',
  'support.open': 'Accès du support ouvert', 'support.close': 'Accès du support fermé',
  'support.access': 'Consultation par le support', 'support.denied': 'Action refusée au support',
  'audit.purge': 'Purge du journal', 'jobs.retention': 'Conservation appliquée par commande',
};
const REFUSED_ACTIONS = ['auth.login_failed', 'auth.login_blocked', 'support.denied'];
const ACTOR_TYPES = { user: 'Utilisateur', token: 'Jeton d’API', support: 'Support', system: 'Système', anonymous: 'Auteur inconnu' };
const ROLE_NAMES = { owner: 'propriétaire', admin: 'administrateur', member: 'membre', viewer: 'lecteur', none: 'aucun accès' };
const IP_MODES = [['full', 'Adresse complète'], ['truncated', 'Adresse tronquée'], ['none', 'Aucune adresse']];
const TOKEN_SCOPES = { read: 'lecture des analyses', read_personal: 'analyses, personnes et enregistrements', ingest: 'import', admin: 'administration' };
const AUDIT_FIELDS = {
  name: 'Nom', domains: 'Domaines', timezone: 'Fuseau horaire', matomo_site_id: 'Site Matomo', audience_retention_days: 'Conservation des visites (jours)',
  exempt_mode: 'Mesure sans bandeau',
  'recording.enabled': 'Enregistrements', 'recording.sample': 'Part enregistrée (%)', 'recording.retention_days': 'Garde des enregistrements (jours)',
  'recording.mask_text': 'Texte masqué', 'recording.max_mb': 'Plafond de stockage (Mo)',
  'excluded_ips.count': 'Adresses exclues', 'excluded_ips.changed': 'Liste des adresses exclues modifiée',
  scope: 'Portée', matomo_compatible: 'Compatible Matomo', kind: 'Règle', value: 'Valeur', steps: 'Étapes',
  project_id: 'Site', hours: 'Durée (heures)', write: 'Modifications permises', personal_data: 'Personnes et enregistrements', reason: 'Motif',
  project_role: 'Rôle sur le site', role: 'Rôle', support_staff: 'Compte du support', permission: 'Permission demandée',
  'audit.ip': 'Adresse IP au journal', 'audit.ip_days': 'Garde des adresses (jours)', 'audit.retention_days': 'Garde du journal (jours)',
  deleted: 'Entrées supprimées', ip_cleared: 'Adresses effacées', ip_truncated: 'Adresses tronquées', at: 'Passage',
  retention_days: 'Garde du journal (jours)', ip_days: 'Garde des adresses (jours)',
  instant: 'Instant appliqué', archived_days: 'Jours archivés', rows: 'Lignes supprimées',
  account: 'Compte visé', route: 'Adresse consultée',
  started_at: 'Début', duration_ms: 'Durée', bytes: 'Taille',
};
const LOGIN_REASONS = { password: 'mot de passe incorrect', unknown_account: 'compte inconnu' };

async function renderJournal(project, params) {
  const org = administered(project);
  if (!org) return go(`p/${project.id}`);
  const ctx = shell(project, params, 'journal', { dated: false, title: `Journal de ${org.name}` });
  const body = h('div', {}, h('p', { class: 'empty', text: 'Chargement du journal…' }));
  ctx.show(body);
  const action = AUDIT_FILTERS.some(([key]) => key && key === params.get('action')) ? params.get('action') : '';
  const local = params.get('portee') === 'site';
  const base = `/api/v1/orgs/${org.id}`;
  const query = (cursor) => `${base}/audit?limit=50${action ? '&action=' + encodeURIComponent(action) : ''}${local ? '&project=' + project.id : ''}${cursor ? '&cursor=' + encodeURIComponent(cursor) : ''}`;
  try {
    const [settings, support, page] = await Promise.all([api(base), api(`${base}/support`), api(query())]);
    if (!ctx.stale()) body.replaceChildren(...journalView(ctx, { org, base, settings, grants: support.grants, page, query, action, local }).filter(Boolean));
  } catch (error) {
    ctx.fail(body)(error);
  }
}

function journalView(ctx, { org, base, settings, grants, page, query, action, local }) {
  const names = new Map(me.projects.map((p) => [p.id, p.name]));
  const filter = h('select', { class: 'field', 'aria-label': 'Actions affichées', onchange: (e) => ctx.update({ action: e.target.value || null }) },
    AUDIT_FILTERS.map(([key, label]) => h('option', { value: key, text: label, selected: key === action })));
  const scope = h('select', { class: 'field site', 'aria-label': 'Portée du journal', onchange: (e) => ctx.update({ portee: e.target.value || null }) },
    h('option', { value: '', text: 'Toute l’organisation', selected: !local }),
    h('option', { value: 'site', text: `${ctx.project.name} seulement`, selected: local }));
  const list = h('ol', { class: 'log' });
  const add = (entries) => list.append(...entries.map((entry) => auditEntry(entry, names)));
  add(page.entries);
  const note = h('p', { class: 'hint', role: 'status' });
  let next = page.next_cursor;
  const more = h('button', { class: 'btn quiet', type: 'button', text: 'Entrées plus anciennes', onclick: async () => {
    more.disabled = true;
    note.textContent = '';
    try {
      const older = await api(query(next));
      if (ctx.stale()) return;
      add(older.entries);
      next = older.next_cursor;
      pager.hidden = !next;
      note.textContent = next ? `${count(older.entries.length, 'entrée ajoutée', 'entrées ajoutées')}.` : 'Début du journal atteint.';
    } catch (error) {
      note.textContent = error.message;
    } finally {
      more.disabled = false;
    }
  } });
  const pager = h('div', { class: 'row-actions', hidden: !next }, more);
  const open = grants.some((grant) => grant.open);
  const support = supportPanel(ctx, base, org, grants, names);
  return [
    // Un accès ouvert au support se voit avant tout le reste.
    open ? support : null,
    h('div', { class: 'toolbar' }, filter, scope,
      h('span', { class: 'hint inline', text: `Entrées gardées ${count(settings.audit.retention_days, 'jour', 'jours')}, adresses IP ${settings.audit.ip === 'none' ? 'non notées' : count(settings.audit.ip_days, 'jour', 'jours')}.` })),
    h('section', { class: 'slab' }, page.entries.length ? list
      : h('p', { class: 'empty', text: action || local ? 'Aucune entrée ne correspond à ce filtre.' : 'Le journal est vide.' })),
    pager, note,
    open ? null : support,
    tokenSettings(base, true),
    auditSettings(base, settings),
  ];
}

/** Une valeur du journal, lisible : rôles, sites, durées et dates nommés. */
function auditValue(key, value, names) {
  if (value === null || value === undefined) return key === 'project_role' ? 'rôle de l’organisation' : key === 'project_id' ? 'tous les sites' : '—';
  if (typeof value === 'boolean') return value ? 'oui' : 'non';
  if (key === 'project_id') return names.get(value) || `site n° ${value}`;
  if (key === 'role' || key === 'project_role') return ROLE_NAMES[value] || value;
  if (key === 'scope') return TOKEN_SCOPES[value] || value;
  if (key === 'audit.ip') return (IP_MODES.find(([mode]) => mode === value) || [, value])[1].toLowerCase();
  if (key === 'kind' && GOAL_RULES[value]) return GOAL_RULES[value][0];
  if (key === 'duration_ms') return duration(value / 1000);
  if (key === 'bytes') return megabytes(value);
  if (Array.isArray(value)) return value.every((item) => typeof item !== 'object') ? value.join(', ') || '—' : count(value.length, 'élément', 'éléments');
  if (typeof value === 'number') return nf.format(value);
  if (typeof value === 'string' && /^\d{4}-\d{2}-\d{2}T/.test(value)) return fullDate.format(new Date(value));
  return typeof value === 'object' ? JSON.stringify(value) : String(value);
}

/** Avant et après d'une entrée, à plat : `{ recording: { enabled } }` devient `recording.enabled`. */
function flatValues(value) {
  const out = {};
  if (!value || typeof value !== 'object' || Array.isArray(value)) return out;
  for (const [key, inner] of Object.entries(value)) {
    if (inner && typeof inner === 'object' && !Array.isArray(inner)) for (const [sub, leaf] of Object.entries(inner)) out[`${key}.${sub}`] = leaf;
    else out[key] = inner;
  }
  return out;
}

function auditEntry(entry, names) {
  const before = flatValues(entry.before);
  const after = flatValues(entry.after);
  const site = entry.project_id ? names.get(entry.project_id) || `Site n° ${entry.project_id}` : entry.target.type === 'token' ? 'Tous les sites' : null;
  const label = (entry.after || entry.before || {}).name;
  const target = {
    token: `Jeton${label ? ` « ${label} »` : ''}`, goal: `Objectif${label ? ` « ${label} »` : ''}`, funnel: `Entonnoir${label ? ` « ${label} »` : ''}`,
    recording: 'Un enregistrement', visitor: `Visiteur n° ${entry.target.id}`, support_grant: `Accès n° ${entry.target.id}`, route: entry.target.id,
  }[entry.target.type] || (entry.target.type === 'user' && !entry.action.startsWith('auth.') ? `Compte n° ${entry.target.id}` : null);
  let changes = null;
  if (REFUSED_ACTIONS.includes(entry.action) && entry.action.startsWith('auth.')) {
    // Un refus n'a pas d'auteur connu : le compte visé est noté à part.
    const reason = entry.action === 'auth.login_failed' ? capitalize(LOGIN_REASONS[after.reason] || 'refusée') : 'Trop d’essais : connexions suspendues';
    changes = h('p', { class: 'changes', text: after.account ? `${reason}, compte ${after.account}` : reason });
  } else if (!entry.action.startsWith('auth.')) {
    // Un réglage imbriqué arrive entier : seules ses valeurs qui ont bougé sont montrées.
    const same = (key) => key in before && key in after && JSON.stringify(before[key]) === JSON.stringify(after[key]);
    // L'adresse consultée est déjà la cible de l'entrée quand rien d'autre n'est visé.
    const hidden = (key) => key === 'id' || key === 'public_key' || (key === 'route' && entry.target.type === 'route');
    const keys = [...new Set([...Object.keys(before), ...Object.keys(after)])].filter((key) => !hidden(key) && !same(key));
    if (keys.length) {
      changes = h('dl', { class: 'changes' }, keys.map((key) => h('div', {}, h('dt', { text: `${AUDIT_FIELDS[key] || key} :` }), h('dd', {},
        key in before && key in after
          ? [h('del', { text: auditValue(key, before[key], names) }), ' → ', h('ins', { text: auditValue(key, after[key], names) })]
          : auditValue(key, key in after ? after[key] : before[key], names)))));
    }
  }
  const at = new Date(entry.at);
  const who = entry.actor.label || ACTOR_TYPES[entry.actor.type] || entry.actor.type;
  return h('li', { class: REFUSED_ACTIONS.includes(entry.action) ? 'refused' : null },
    h('time', { datetime: entry.at }, h('span', { text: logDay.format(at) }), h('span', { text: clock.format(at) })),
    h('span', { class: 'log-what' }, h('strong', { text: AUDIT_ACTIONS[entry.action] || entry.action }),
      [site, target].some(Boolean) ? h('span', { class: 'sub', translate: entry.target.type === 'route' ? 'no' : null, text: [site, target].filter(Boolean).join(' · ') }) : null),
    h('span', { class: 'log-who' }, h('span', { text: who }),
      h('span', { class: 'sub', text: [entry.actor.label ? ACTOR_TYPES[entry.actor.type] : null, entry.ip ? `IP ${entry.ip}` : null].filter(Boolean).join(' · ') })),
    h('div', { class: 'log-detail' }, changes,
      entry.request_id ? h('span', { class: 'request ident', translate: 'no', text: `Requête ${entry.request_id}` }) : null));
}

const SUPPORT_HOURS = [[1, '1 heure'], [4, '4 heures'], [24, '24 heures'], [72, '3 jours'], [168, '7 jours'], [720, '30 jours']];

function supportPanel(ctx, base, org, grants, names) {
  const open = grants.filter((grant) => grant.open);
  const error = h('p', { class: 'error', role: 'alert' });
  const sites = me.projects.filter((p) => p.org_id === org.id && p.role);
  const site = h('select', { class: 'field', name: 'project' }, h('option', { value: '', text: 'Tous les sites de l’organisation' }),
    sites.map((p) => h('option', { value: p.id, text: p.name, selected: p.id === ctx.project.id })));
  const hours = h('select', { class: 'field', name: 'hours' }, SUPPORT_HOURS.map(([value, label]) => h('option', { value, text: label, selected: value === 24 })));
  const write = h('input', { type: 'checkbox', name: 'write' });
  const personal = h('input', { type: 'checkbox', name: 'personal_data' });
  const reason = h('input', { class: 'field', name: 'reason', maxlength: 300, autocomplete: 'off', placeholder: 'Ticket 1234, import qui échoue…' });
  const submit = h('button', { class: 'btn', type: 'submit', text: 'Ouvrir l’accès' });
  const form = h('form', { class: 'form', onsubmit: async (event) => {
    event.preventDefault();
    submit.disabled = true;
    error.textContent = '';
    try {
      await api(`${base}/support`, { method: 'POST', body: {
        project_id: site.value ? Number(site.value) : null, hours: Number(hours.value),
        write: write.checked, personal_data: personal.checked, reason: reason.value,
      } });
      render();
    } catch (failure) {
      error.textContent = failure.message;
      submit.disabled = false;
    }
  } },
  h('div', { class: 'settings-grid' }, h('label', {}, 'Sites ouverts', site), h('label', {}, 'Durée', hours)),
  h('label', { class: 'check' }, write, h('span', {}, 'Permettre de modifier les objectifs et entonnoirs', h('small', { text: 'Objectifs et entonnoirs seulement : jamais les réglages des sites, les jetons ni les rôles. Sans cette case, le support ne fait que lire.' }))),
  h('label', { class: 'check' }, personal, h('span', {}, 'Montrer les personnes et les enregistrements', h('small', { text: 'Utilisateurs reconnus et enregistrements de session. Sans cette case, le support ne voit que les statistiques.' }))),
  h('label', { class: 'narrow' }, 'Motif', reason, h('small', { text: 'Visible dans ce journal.' })),
  error, submit);
  const line = (grant) => {
    const where = grant.project_id ? grant.project_name || names.get(grant.project_id) || `Site n° ${grant.project_id}` : 'Tous les sites';
    const rights = [grant.write ? 'Lecture, objectifs et entonnoirs' : 'Lecture seule', grant.personal_data ? 'personnes et enregistrements compris' : null].filter(Boolean).join(', ');
    const failure = h('p', { class: 'problem', role: 'alert' });
    const close = grant.open ? h('button', { class: 'btn quiet danger', type: 'button', text: 'Fermer l’accès', onclick: async () => {
      close.disabled = true;
      try {
        await api(`${base}/support/${grant.id}`, { method: 'DELETE' });
        render();
      } catch (problem) {
        failure.textContent = problem.message;
        close.disabled = false;
      }
    } }) : null;
    return h('li', {},
      h('span', {}, h('strong', { text: where }), h('span', { class: 'sub', text: rights })),
      h('span', {}, grant.open ? stateMark('warn', 'Ouvert') : stateMark('idle', grant.closed_at ? 'Fermé' : 'Expiré'),
        h('span', { class: 'sub', text: grant.open ? `Jusqu’au ${fullDate.format(new Date(grant.expires_at))}` : `Le ${fullDate.format(new Date(grant.closed_at || grant.expires_at))}` })),
      h('span', { class: 'fig' }, grant.reason || 'Sans motif',
        h('span', { class: 'sub', text: `Ouvert le ${fullDate.format(new Date(grant.opened_at))}${grant.opened_by ? ` par ${grant.opened_by}` : ''}` })),
      h('span', { class: 'end' }, close), failure);
  };
  return h('details', { class: open.length ? 'slab settings ahead' : 'slab settings', open: open.length > 0 },
    h('summary', { text: open.length ? `Accès du support : ${count(open.length, 'accès ouvert', 'accès ouverts')}` : 'Accès du support' }),
    h('p', { class: 'hint flush', text: 'Le support de Synalyse ne voit vos sites que si vous lui ouvrez un accès, pour une durée limitée. Chacune de ses consultations est inscrite à ce journal.' }),
    grants.length ? h('ul', { class: 'lines flush grants' }, grants.slice(0, 10).map(line)) : null,
    h('h2', { class: 'form-title', text: 'Ouvrir un accès' }),
    form);
}

function auditSettings(base, settings) {
  let kept = settings.audit.retention_days;
  const mode = h('select', { class: 'field', name: 'audit_ip' }, IP_MODES.map(([value, label]) => h('option', { value, text: label, selected: value === settings.audit.ip })));
  const number = (name, value, min, max) => h('input', { class: 'field', type: 'number', name, value, min, max, step: 1, required: true, inputmode: 'numeric', autocomplete: 'off' });
  // Bornes du serveur : six mois au plus pour les adresses, un an au moins pour le journal.
  const ipDays = number('audit_ip_days', settings.audit.ip_days, 1, 183);
  const days = number('audit_retention_days', kept, 365, 3650);
  const result = h('p', { class: 'hint', role: 'status' });
  const save = h('button', { class: 'btn', type: 'submit', text: 'Enregistrer les réglages du journal' });
  return h('details', { class: 'slab settings' }, h('summary', { text: 'Réglages du journal' }),
    h('form', { class: 'form', onsubmit: async (event) => {
      event.preventDefault();
      const next = days.valueAsNumber;
      if (next < kept && !confirm('Raccourcir la garde du journal ? Les entrées plus anciennes seront supprimées au prochain passage de la purge.')) return;
      save.disabled = true;
      result.textContent = '';
      try {
        const saved = await api(base, { method: 'PATCH', body: { audit_ip: mode.value, audit_ip_days: ipDays.valueAsNumber, audit_retention_days: next } });
        kept = saved.audit.retention_days;
        result.textContent = 'Réglages du journal enregistrés.';
      } catch (error) {
        result.textContent = error.message;
      } finally {
        save.disabled = false;
      }
    } },
    h('div', { class: 'settings-grid' },
      h('label', {}, 'Adresse IP des connexions', mode),
      h('label', {}, 'Garde des adresses (jours)', ipDays),
      h('label', {}, 'Garde du journal (jours)', days)),
    h('p', { class: 'hint', text: 'L’adresse IP n’est notée que pour les connexions, les refus et les déconnexions, puis effacée passé le délai (183 jours au plus). Tronquée, elle ne garde que le réseau : /24 en IPv4, /48 en IPv6. « Aucune adresse » efface aussi celles déjà notées au prochain passage de la purge. Celle des visiteurs de vos sites n’est jamais enregistrée. Le journal se garde un an au moins.' }),
    result, save));
}

window.addEventListener('hashchange', () => me && render());
// Un entonnoir en cours de saisie n'est pas perdu sur une fermeture d'onglet accidentelle.
window.addEventListener('beforeunload', (event) => { if (funnelDraft) event.preventDefault(); });
let resizeTimer = null;
window.addEventListener('resize', () => {
  clearTimeout(resizeTimer);
  resizeTimer = setTimeout(() => me && readRoute().view === 'p' && ['', 'parcours'].includes(readRoute().sub) && render(), 200);
});
boot();
