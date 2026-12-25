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
  country: 'Pays', region: 'Région', city: 'Ville',
};

const regions = new Intl.DisplayNames('fr', { type: 'region', fallback: 'none' });
/** Pays d'un code à deux lettres ; un code inconnu reste tel quel. */
export function countryName(code) {
  try { return regions.of(code) ?? code; } catch { return code; }
}

const COUNTRY_CODES = 'AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO JP KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS XK YE YT ZA ZM ZW'.split(' ');
/** Tous les pays, par nom : `[[code, nom], …]`. */
export const countries = () => COUNTRY_CODES.map((code) => [code, countryName(code)]).sort(([, a], [, b]) => a.localeCompare(b, 'fr'));

/** Une région ou une ville porte le code de son pays : « Pau, FR » se lit « Pau (France) ». */
function placeName(label) {
  const at = label.lastIndexOf(', ');
  return at < 1 ? label : `${label.slice(0, at)} (${countryName(label.slice(at + 2))})`;
}

/** Noms des cohortes, par numéro, à mesure que l'écran les lit. */
const cohorts = new Map();
export const nameCohorts = (list) => { for (const { id, name } of list) cohorts.set(String(id), name); };
export const cohortName = (id) => cohorts.get(String(id)) ?? `n° ${id}`;

/** Noms des types de groupes, par clé, à mesure que l'écran les lit : ceux de tous les sites, un même type s'y nomme pareil. */
const groupTypes = new Map();
export const nameGroupTypes = (list) => { for (const { key, name } of list) groupTypes.set(key, name || key); };
export const groupTypeName = (key) => groupTypes.get(key) ?? key;
/** Type et propriété que nomme « entreprise:offre ». */
export function groupKey(key) {
  const at = key.indexOf(':');
  return { type: key.slice(0, at), property: key.slice(at + 1) };
}
const GROUP_PROPERTIES = { $key: 'identifiant', $name: 'nom' };
export const groupPropertyName = (key) => { const { type, property } = groupKey(key); return `${groupTypeName(type)} : ${GROUP_PROPERTIES[property] ?? (property || '…')}`; };

/** Valeur d'une dimension : un canal et un appareil sont des numéros, et une valeur vide se dit. */
export function displayLabel(dim, label) {
  if (dim === 'channel') return CHANNELS[label] ?? label;
  if (dim === 'device') return DEVICES[label] ?? label;
  if (dim === 'event') return eventLabel(label);
  if (label && dim === 'country') return countryName(label);
  if (label && (dim === 'region' || dim === 'city')) return placeName(label);
  if (dim === 'country') return 'Pays inconnu';
  if (dim === 'region') return 'Région inconnue';
  if (dim === 'city') return 'Ville inconnue';
  if (label === '') return dim === 'referrer' ? 'Aucun site référent' : dim === 'utm_campaign' ? 'Hors campagne' : '(non renseigné)';
  return label;
}

/** Valeur d'une propriété, telle qu'elle se lit : en faire partie ou non, pour une cohorte. */
export function valueLabel({ on, key }, value) {
  if (on === 'cohort') return `${value === 'in' ? 'Dans' : 'Hors de'} « ${cohortName(key)} »`;
  return displayLabel(on === 'session' ? key : '', value);
}
