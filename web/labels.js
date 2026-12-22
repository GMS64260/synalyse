// Mots de l'interface : ce que l'API désigne par un code ou un numéro, tel qu'une personne le lit.

export const CHANNELS = { 0: 'Accès direct', 1: 'Moteurs de recherche', 2: 'Réseaux sociaux', 3: 'Sites référents', 4: 'Campagnes', 5: 'Assistants IA' };
export const DEVICES = { 0: 'Inconnu', 1: 'Ordinateur', 2: 'Mobile', 3: 'Tablette' };
// Événements système : leur nom technique commence par « $ » ; l'interface affiche un libellé.
const SYSTEM_EVENTS = { $pageview: 'Page vue', $outlink: 'Lien sortant', $download: 'Téléchargement', $matomo_goal: 'Objectif Matomo' };
/** Libellé d'un nom d'événement : seuls les noms système ont le leur (un nom « constructor » reste tel quel). */
export const eventLabel = (name) => (Object.hasOwn(SYSTEM_EVENTS, name) ? SYSTEM_EVENTS[name] : name);

export const PERIODS = [
  ['today', "Aujourd'hui"], ['yesterday', 'Hier'], ['7d', '7 derniers jours'], ['14d', '14 derniers jours'], ['30d', '30 derniers jours'],
  ['90d', '90 derniers jours'], ['month', 'Ce mois-ci'], ['last_month', 'Mois dernier'], ['12m', '12 derniers mois'], ['year', 'Depuis le 1er janvier'],
  ['custom', 'Période personnalisée'],
];

/** Découpage d'une période en dates. */
export const INTERVALS = [['', 'Automatique'], ['hour', 'Par heure'], ['day', 'Par jour'], ['week', 'Par semaine'], ['month', 'Par mois']];

export const FILTER_NAMES = {
  page: 'Page', entry: 'Entrée', exit: 'Sortie', channel: 'Canal', referrer: 'Site référent', utm_campaign: 'Campagne',
  utm_source: 'Source', utm_medium: 'Support', device: 'Appareil', browser: 'Navigateur', os: 'Système', lang: 'Langue',
};

/** Valeur d'une dimension : un canal et un appareil sont des numéros, et une valeur vide se dit. */
export function displayLabel(dim, label) {
  if (dim === 'channel') return CHANNELS[label] ?? label;
  if (dim === 'device') return DEVICES[label] ?? label;
  if (dim === 'event') return eventLabel(label);
  if (label === '') return dim === 'referrer' ? 'Aucun site référent' : dim === 'utm_campaign' ? 'Hors campagne' : '(non renseigné)';
  return label;
}
