//! Normalisation (architecture § 5.3) : les entrées en direct (traceur `/i`, `/matomo.php`) et
//! l'import de l'API produisent ici leur `CanonicalEvent`, prêt à écrire : `build_event`, avec
//! l'identité du navigateur (`identify`) ou celle d'un envoi serveur (`import_context`). L'import
//! Matomo historique écrit ses journées archivées et ses visites par son propre chemin
//! (`matomo_import`), mais ses actions passent par les mêmes règles (`written`).
//!
//! - **L'adresse IP du visiteur n'est vue qu'ici** (principe P6) : `Browser` la lit dans la
//!   requête, `identify` en calcule l'empreinte du jour, puis elle est oubliée. Seules autres
//!   lectures : sa comparaison aux adresses exclues du projet (`exclusion`), et la recherche de son pays, de
//!   sa région et de sa ville dans la base du serveur (`crate::geoip`), qui seuls sont gardés. Un envoi serveur
//!   authentifié (import) n'a jamais d'empreinte : son visiteur est un identifiant stable.
//! - **Politique de propriétés** (§ 3.2), appliquée par `properties` à toutes les entrées :
//!   adresses IP et géolocalisation retirées, chaîne de requête ôtée des URL, propriétés de
//!   transport et celles recopiées en colonnes retirées, `$set` envoyé à la fiche de la personne,
//!   octets nuls retirés, chaînes tronquées, profondeur bornée, et plafond de 2 Kio par événement :
//!   au-delà, les propriétés sont abandonnées et l'abandon compté (`rejected{reason="properties"}`).
//!   Aucun texte ne peut ainsi faire échouer le lot qui le porte (§ 5.4).
//! - Le contexte d'une visite (navigateur, système, écran, langue) vient de l'agent et des champs du
//!   hit, jamais des propriétés de l'événement.
//! - **Mode sans bandeau** d'un site (`crate::exempt`) : l'empreinte du jour, propre au domaine, est
//!   la seule identité, la chaîne de requête de l'adresse n'est pas lue, ni le titre d'une page ni les
//!   propriétés d'une action ne sont gardés, la langue perd son pays, la largeur de l'écran n'est
//!   pas gardée et le lieu n'est pas cherché.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use axum::http::{HeaderMap, header};
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use serde_json::{Map, Value};

use super::{Project, RawEvent, SaltStore, client_ip};
use crate::error::AppError;
use crate::exempt;
use crate::geoip::{Geoip, Place};
use crate::meta::groups::{self, Group};
use crate::meta::persons::Change;
use crate::metrics::{self, Rejection};
use crate::referrer::{self, Acquisition};
use crate::store::{PAGEVIEW, bridge_name, with_title};
use crate::ua::{self, Agent};
use crate::{ids, ingest};

/// Plafond des propriétés d'un événement, une fois nettoyées (palier S).
pub const MAX_PROPS_BYTES: usize = 2048;
/// Texte JSON des propriétés (ou des traits) d'un import lu au plus : au-delà, il est abandonné
/// sans être analysé (l'analyse d'un objet en `Value` coûte plusieurs fois sa taille). Le traceur
/// n'en envoie jamais plus, son corps étant borné à 64 Kio. Tout est perdu, même ce qui aurait
/// tenu après nettoyage (chaînes tronquées, clés retirées) : `$set`, et les propriétés qui
/// nomment un événement de pont Matomo (`$outlink` redevient `outlink`).
pub const MAX_RAW_PROPS_BYTES: usize = 64 << 10;
/// Plafond des propriétés de la personne dans un envoi (`tr`, `traits`, `$set`) : celui de sa fiche.
const MAX_TRAITS_BYTES: usize = 8192;
/// Propriétés d'une personne qu'un envoi change au plus. Sa fiche en garde cent (`person_properties`, migration 0023).
const MAX_TRAITS: usize = 30;
/// Longueur maximale d'une chaîne, en caractères, et d'un nom de propriété.
const MAX_STRING_CHARS: usize = 1024;
const MAX_KEY_CHARS: usize = 200;
/// Profondeur maximale d'imbrication des propriétés : au-delà, la valeur est retirée.
const MAX_DEPTH: usize = 5;

/// Propriétés retirées toujours : transport, recalculées, ou recopiées en colonnes (§ 3.2).
const DROPPED: [&str; 14] = [
    "$ip",
    "token",
    "distinct_id",
    "$session_id",
    "$current_url",
    "$host",
    "$pathname",
    "$raw_user_agent",
    "$insert_id",
    "$time",
    "$lib_custom_api_host",
    "$config_defaults",
    "$is_identified",
    "$process_person_profile",
];
/// Propriétés dont la valeur est une URL : la chaîne de requête et l'ancre en sont ôtées.
const URLS: [&str; 3] = ["$referrer", "$session_entry_url", "$session_entry_referrer"];

/// Propriétés à poser sur des groupes.
pub type GroupTraits = Vec<(Group, Map<String, Value>)>;

/// Événement prêt à être écrit, quelle que soit son entrée.
#[derive(Debug, Clone)]
pub struct CanonicalEvent {
    pub project_id: i64,
    pub tz: Tz,
    pub ts: DateTime<Utc>,
    pub visitor: i64,
    /// Autres identités sous lesquelles une session en cours peut exister : l'empreinte
    /// calculée avec le sel de la veille (la session ne se coupe pas à minuit UTC) et, pour
    /// un visiteur qui vient d'être identifié, son empreinte anonyme (sa visite continue).
    pub fallbacks: [Option<i64>; 2],
    pub identified: bool,
    /// Identifiant d'utilisateur donné par le site (« u:… ») : la personne est identifiée.
    pub user: bool,
    /// Identifiant stable sous sa forme canonique (sans « u: »), pour la fiche. None pour un anonyme.
    pub distinct: Option<String>,
    /// Propriétés de la personne à poser ou à retirer : traits transmis avec identify, puis ceux de l'événement.
    pub change: Option<Box<Change>>,
    /// Identifiant du consentement sous lequel ce visiteur était connu avant de se connecter, sous sa forme canonique.
    pub before: Option<Box<str>>,
    /// Groupes dont il fait partie, un par type.
    pub groups: Arc<[Group]>,
    /// Propriétés à poser sur ces groupes.
    pub group_traits: Option<Box<GroupTraits>>,
    /// Message sur la personne ou sur ses groupes : ni visite, ni événement.
    pub silent: bool,
    /// Nom de l'événement : « $pageview » pour une page vue, « $outlink »… pour le pont Matomo.
    pub name: String,
    pub host: String,
    pub path: String,
    /// Propriétés nettoyées, titre de la page compris (`$title`) : elles sont écrites telles quelles.
    pub props: Option<Value>,
    pub acquisition: Acquisition,
    pub agent: Agent,
    pub lang: Option<String>,
    pub screen_w: Option<i32>,
    pub place: Option<Arc<Place>>,
    /// Identifiant fixé par l'import (déterministe, ou donné par le client) : un import rejoué
    /// ne double pas ses événements. None en direct : le rédacteur tire un uuid v7.
    pub uuid: Option<ids::Uuid>,
}

/// Navigateur d'un envoi public : son adresse, lue ici et oubliée après `identify`.
pub struct Browser<'a> {
    ip: IpAddr,
    user_agent: &'a str,
    pub agent: Agent,
}

impl<'a> Browser<'a> {
    /// None pour un robot reconnu.
    pub fn from_request(headers: &'a HeaderMap, peer: SocketAddr, trusted_proxies: usize) -> Option<Self> {
        let user_agent = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
        let agent = ua::parse(user_agent);
        if agent.bot {
            return None;
        }
        Some(Self { ip: client_ip(headers, peer, trusted_proxies), user_agent, agent })
    }

    /// Vrai si l'adresse de l'envoi est exclue de la mesure de ce projet.
    pub fn excluded_from(&self, project: &Project) -> bool {
        project.excludes(self.ip)
    }

    /// Lieu de l'envoi, d'après la base du serveur ; jamais cherché en mode sans bandeau.
    pub fn place(&self, project: &Project, geoip: &Geoip) -> Option<Arc<Place>> {
        if project.exempt { None } else { geoip.place(self.ip).map(Arc::new) }
    }
}

/// Identité d'un visiteur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub visitor: i64,
    pub fallbacks: [Option<i64>; 2],
    /// Identifiant stable canonique, et vrai si c'est un identifiant d'utilisateur (« u:… »).
    pub distinct: Option<(String, bool)>,
}

/// Empreinte d'un visiteur sans consentement : dépend du jour, du projet, de l'adresse
/// et du navigateur, et du site web s'il est donné ([`site`]). L'adresse IP n'est ni stockée ni
/// journalisée.
pub fn fingerprint(salt: &[u8; 32], project_id: i64, site: &str, ip: IpAddr, user_agent: &str) -> i64 {
    let ip = ip.to_string();
    hash_on(site, &[salt, &project_id.to_be_bytes(), ip.as_bytes(), user_agent.as_bytes()])
}

/// Site web dont dépend l'empreinte d'un visiteur en mode sans bandeau, d'après l'adresse d'une page ;
/// vide pour un site ordinaire, où elle vaut pour tous les domaines du projet.
pub fn site(project: &Project, page: &str) -> String {
    let page = if project.exempt { referrer::parse_url(page) } else { None };
    page.map_or_else(String::new, |url| project.site(&url.host).to_string())
}

/// Identifiant tiré de ces éléments, et du site web s'il n'est pas vide.
fn hash_on(site: &str, parts: &[&[u8]]) -> i64 {
    let mut parts = parts.to_vec();
    parts.extend((!site.is_empty()).then_some(site.as_bytes()));
    ids::hash_to_id(&parts)
}

/// Identité d'un visiteur du navigateur. L'empreinte anonyme est calculée dans tous les cas :
/// pour un visiteur identifié, elle sert à retrouver la visite qu'il avait commencée avant de
/// l'être. Le sel de la veille ne sert que jusqu'à 2 h UTC : une visite commencée avant minuit continue.
/// En mode sans bandeau, l'identifiant envoyé par la page n'est pas lu, et l'empreinte change d'un site
/// web à l'autre (`site`).
pub async fn identify(
    salts: &SaltStore,
    pool: &deadpool_postgres::Pool,
    project: &Project,
    browser: &Browser<'_>,
    distinct: Option<&str>,
    site: &str,
    now: DateTime<Utc>,
) -> Result<Identity, AppError> {
    let project_id = project.id;
    let distinct = distinct.filter(|_| !project.exempt);
    let salt = salts.today(pool, now).await?;
    let previous = salts.previous(pool, now).await?;
    let anonymous = fingerprint(&salt, project_id, site, browser.ip, browser.user_agent);
    let anonymous_prev =
        previous.map(|previous| fingerprint(&previous, project_id, site, browser.ip, browser.user_agent));
    let distinct = ingest::stable_id(distinct).map(|d| ingest::canonical(&d));
    Ok(match distinct {
        Some(distinct) => Identity {
            visitor: ingest::stable_visitor(project_id, &distinct.0),
            fallbacks: [Some(anonymous), anonymous_prev],
            distinct: Some(distinct),
        },
        None => Identity { visitor: anonymous, fallbacks: [anonymous_prev, None], distinct: None },
    })
}

/// Contexte d'un événement importé par l'API (envoi serveur authentifié) : jamais d'empreinte.
/// Avec un identifiant d'utilisateur, le visiteur est celui de cet identifiant, comme en direct ;
/// sans, un identifiant stable tiré de l'identifiant de visiteur fourni. En mode sans bandeau,
/// l'utilisateur n'est pas lu, et le même visiteur ne se reconnaît ni d'un jour à l'autre, ni d'un site
/// web à l'autre (`page` est l'adresse de la page) : seule une visite commencée la veille continue
/// après minuit.
#[allow(clippy::too_many_arguments)]
pub fn import_context(
    project: Arc<Project>,
    ts: DateTime<Utc>,
    page: &str,
    user: Option<&str>,
    visitor: &str,
    traits: Option<Value>,
    agent: Agent,
    lang: Option<&str>,
    screen_w: Option<i32>,
    place: Option<Place>,
    groups: (Arc<[Group]>, GroupTraits),
) -> VisitorContext {
    let user = user.filter(|_| !project.exempt).map(|u| format!("u:{u}"));
    let identity = ingest::stable_id(user.as_deref()).map(|d| ingest::canonical(&d));
    let (visitor, fallbacks) = match &identity {
        Some((d, _)) => (ingest::stable_visitor(project.id, d), [None, None]),
        None if project.exempt => {
            let (day, site) = (ts.with_timezone(&project.tz).date_naive(), site(&project, page));
            let on = |day: NaiveDate| day_visitor(b"import-visitor", project.id, &site, day, visitor);
            (on(day), [day.pred_opt().map(on), None])
        }
        None => (ingest::import_visitor(project.id, visitor), [None, None]),
    };
    VisitorContext {
        lang: language(&project, lang),
        screen_w: screen_width(&project, screen_w),
        place: place.filter(|_| !project.exempt).map(Arc::new),
        project,
        visitor,
        fallbacks,
        identified: identity.is_some(),
        user: identity.is_some(),
        change: identity.as_ref().map_or_else(Change::default, |_| person_change(traits, None, None)),
        before: None,
        groups: groups.0,
        group_traits: groups.1,
        distinct: identity.map(|(d, _)| d),
        agent,
    }
}

/// Visiteur d'une seule journée du site, et d'un seul site web s'il est donné ([`site`]) : le même
/// identifiant ne relie jamais deux jours. `source` sépare les imports entre eux.
pub(super) fn day_visitor(source: &[u8], project_id: i64, site: &str, day: NaiveDate, visitor: &str) -> i64 {
    hash_on(site, &[source, &project_id.to_be_bytes(), day.to_string().as_bytes(), visitor.as_bytes()])
}

/// Langue du navigateur, la première si l'envoi porte tout un en-tête `Accept-Language` : « fr-CA », ou
/// « fr » en mode sans bandeau, qui ne garde qu'un code de deux ou trois lettres.
pub(super) fn language(project: &Project, lang: Option<&str>) -> Option<String> {
    let first = lang?.split([',', ';']).next()?;
    if !project.exempt {
        return clip_opt(Some(first), 16);
    }
    let code = first.trim().split(['-', '_']).next()?.to_ascii_lowercase();
    ((2..=3).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_lowercase())).then_some(code)
}

/// Largeur de l'écran, en points ; pas en mode sans bandeau.
pub(super) fn screen_width(project: &Project, width: Option<i32>) -> Option<i32> {
    width.filter(|w| !project.exempt && (1..=20_000).contains(w))
}

/// Contexte commun aux événements d'un envoi.
pub struct VisitorContext {
    pub project: Arc<Project>,
    pub visitor: i64,
    pub fallbacks: [Option<i64>; 2],
    pub identified: bool,
    pub user: bool,
    pub distinct: Option<String>,
    pub change: Change,
    pub before: Option<Box<str>>,
    pub groups: Arc<[Group]>,
    pub group_traits: GroupTraits,
    pub agent: Agent,
    pub lang: Option<String>,
    pub screen_w: Option<i32>,
    pub place: Option<Arc<Place>>,
}

/// Texte d'une colonne : sans caractères de contrôle (octets nuls compris), borné.
pub(crate) fn clip(text: &str, max: usize) -> String {
    text.trim().chars().filter(|c| !c.is_control()).take(max).collect()
}

pub(crate) fn clip_opt(text: Option<&str>, max: usize) -> Option<String> {
    text.map(|t| clip(t, max)).filter(|t| !t.is_empty())
}

/// Chaîne d'une propriété : sans octet nul, que PostgreSQL refuse dans un `jsonb`, bornée.
fn clean_string(text: &str) -> String {
    text.chars().filter(|c| *c != '\0').take(MAX_STRING_CHARS).collect()
}

/// Vrai pour une adresse IP, nue ou habillée : avec un port, entre crochets, avec une zone
/// (`fe80::1%eth0`) ou un préfixe (`203.0.113.0/24`). Une adresse au milieu d'un texte libre
/// n'est pas cherchée. Une version en quatre nombres (`1.0.0.1`) se lit comme une adresse, et
/// est retirée comme elle.
pub(crate) fn is_ip(text: &str) -> bool {
    let text = text.trim();
    if text.parse::<IpAddr>().is_ok() || text.parse::<SocketAddr>().is_ok() {
        return true;
    }
    if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        return inner.parse::<IpAddr>().is_ok();
    }
    let head = text.split(['/', '%']).next().unwrap_or(text);
    head.len() < text.len() && head.parse::<IpAddr>().is_ok()
}

/// URL sans sa chaîne de requête ni son ancre : elles portent souvent des données personnelles.
fn without_query(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or(url)
}

/// Valeur d'une propriété d'URL (`$referrer`, `$initial_*`…) : une URL web perd sa chaîne de
/// requête et son ancre ; un autre texte (`$initial_utm_campaign`) reste entier.
fn url_value(key: &str, value: Value) -> Value {
    match value {
        Value::String(text) if URLS.contains(&key) || key.starts_with("$initial_") => {
            let lower = text.get(..8).unwrap_or(&text).to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                Value::String(without_query(&text).to_string())
            } else {
                Value::String(text)
            }
        }
        other => other,
    }
}

/// Clé retirée toujours, à toute profondeur et dans les propriétés de la personne : l'adresse
/// du visiteur, même prise pour nom, et sa géolocalisation.
fn private_key(key: &str) -> bool {
    key == "$ip" || key.starts_with("$geoip_") || is_ip(key)
}

fn clean_value(value: Value, depth: usize) -> Option<Value> {
    match value {
        Value::String(text) => {
            let text = clean_string(&text);
            (!is_ip(&text)).then_some(Value::String(text))
        }
        Value::Array(items) if depth < MAX_DEPTH => {
            Some(Value::Array(items.into_iter().filter_map(|item| clean_value(item, depth + 1)).collect()))
        }
        Value::Object(map) if depth < MAX_DEPTH => Some(Value::Object(clean_map(map, depth + 1))),
        Value::Array(_) | Value::Object(_) => None,
        // Les nombres de serde_json sont toujours finis et tiennent dans un `numeric`.
        other => Some(other),
    }
}

fn clean_map(map: Map<String, Value>, depth: usize) -> Map<String, Value> {
    map.into_iter()
        .filter_map(|(key, value)| {
            let key = clip(&key, MAX_KEY_CHARS);
            if key.is_empty() || private_key(&key) {
                return None;
            }
            // L'hôte de destination d'un lien sortant ou d'un téléchargement (pont Matomo) peut
            // être une adresse : c'est celle d'un site, pas celle du visiteur.
            if depth == 1
                && key == "target_host"
                && let Value::String(host) = value
            {
                return Some((key, Value::String(clean_string(&host))));
            }
            Some((key, clean_value(value, depth)?))
        })
        .collect()
}

/// Longueur au plus de la clé d'un type de groupe, et de celle d'un groupe, en caractères.
const MAX_KIND_CHARS: usize = 60;
const MAX_GROUP_CHARS: usize = 200;

/// Clé d'un type de groupe, nettoyée ; None si elle n'est pas recevable. Le signe « $ » reste au système, et « : » sépare un
/// type d'une de ses propriétés dans une analyse.
pub(crate) fn kind_key(raw: &str) -> Option<String> {
    let key = clip(raw, MAX_KIND_CHARS + 1).replace(':', "_");
    let fits = !key.is_empty() && key.chars().count() <= MAX_KIND_CHARS;
    (fits && !key.starts_with('$') && !is_ip(&key)).then_some(key)
}

/// Clé d'un groupe : un texte, ou un nombre.
fn group_key(raw: &Value) -> Option<String> {
    let text = match raw {
        Value::String(text) => clip(text, MAX_GROUP_CHARS),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    (!text.is_empty() && !is_ip(&text)).then_some(text)
}

/// Groupes lus au plus dans un envoi : plus qu'un projet n'a de types, pour que le rédacteur compte ceux qui n'ont pas de
/// place.
const MAX_NAMED: usize = 2 * groups::TYPES;

/// Groupes qu'un envoi nomme (`{"entreprise": "42"}`), un par type, et les propriétés qu'il leur pose
/// (`{"entreprise": {"offre": "pro"}}`). Rien en mode sans bandeau.
pub fn groups(project: &Project, named: Option<Value>, traits: Option<Value>) -> (Arc<[Group]>, GroupTraits) {
    let Some(Value::Object(named)) = named.filter(|_| !project.exempt) else { return Default::default() };
    let mut traits = match traits {
        Some(Value::Object(traits)) => traits,
        _ => Map::new(),
    };
    let (mut kept, mut given) = (Vec::<Group>::new(), GroupTraits::new());
    for (raw, key) in named {
        let (Some(kind), Some(key)) = (kind_key(&raw), group_key(&key)) else { continue };
        if kept.len() == MAX_NAMED || kept.iter().any(|group| group.kind == kind) {
            continue;
        }
        let group = Group { kind, key };
        let set = clean_traits(traits.remove(&raw));
        if !set.is_empty() {
            given.push((group.clone(), set));
        }
        kept.push(group);
    }
    (kept.into(), given)
}

/// Groupes d'un événement : ceux de l'envoi, où ceux que l'événement nomme lui-même remplacent ceux du même type.
fn joined(ctx: &VisitorContext, named: Option<Value>) -> Arc<[Group]> {
    let (own, _) = groups(&ctx.project, named, None);
    if own.is_empty() {
        return ctx.groups.clone();
    }
    let rest = ctx.groups.iter().filter(|group| own.iter().all(|one| one.kind != group.kind));
    own.iter().chain(rest).take(MAX_NAMED).cloned().collect()
}

/// Propriétés d'un événement et de sa personne, après la politique du § 3.2.
#[derive(Debug, Default, PartialEq)]
pub struct Properties {
    pub props: Option<Value>,
    /// `$set`, `$set_once` et `$unset` : propriétés de la personne, pour un événement avec profil seulement.
    pub change: Change,
    /// Groupes que l'événement nomme lui-même (`$groups`), par type.
    pub groups: Option<Value>,
    /// Vrai si les propriétés ont été abandonnées au-delà du plafond : à compter par l'appelant
    /// (`rejected{reason="properties"}`) s'il garde l'événement.
    pub dropped: bool,
}

/// Place qu'un titre de page prend dans les propriétés écrites (`"$title":"…",`).
pub fn title_bytes(title: Option<&str>) -> usize {
    title.map_or(0, |t| serde_json::to_string(t).map_or(usize::MAX / 2, |s| s.len()) + 10)
}

/// Applique la politique de propriétés à des propriétés reçues. Un objet seulement ; au-delà du
/// plafond, `reserved` octets compris (le titre de la page, écrit avec elles), les propriétés sont
/// abandonnées.
pub fn properties(raw: Option<Value>, distinct: Option<&str>, reserved: usize) -> Properties {
    let Some(Value::Object(map)) = raw else { return Properties::default() };
    let [mut set, mut once, mut unset, mut groups] = [const { None }; 4];
    let mut kept = Map::new();
    for (key, value) in clean_map(map, 1) {
        let apart = match key.as_str() {
            "$set" => Some(&mut set),
            "$set_once" => Some(&mut once),
            "$unset" => Some(&mut unset),
            "$groups" => Some(&mut groups),
            _ => None,
        };
        if let Some(apart) = apart {
            *apart = Some(value);
            continue;
        }
        if DROPPED.contains(&key.as_str()) {
            continue;
        }
        // Un identifiant d'appareil égal à l'identifiant de la personne ne dit rien de plus.
        if key == "$device_id" && value.as_str().is_some_and(|v| Some(v) == distinct) {
            continue;
        }
        let value = url_value(&key, value);
        kept.insert(key, value);
    }
    let change = distinct.map_or_else(Change::default, |_| person_change(set, once, unset));
    let props = Value::Object(kept);
    let size = serde_json::to_string(&props).map_or(usize::MAX, |s| s.len());
    if size.saturating_add(reserved) > MAX_PROPS_BYTES {
        return Properties { props: None, change, groups, dropped: true };
    }
    Properties { props: Some(props), change, groups, dropped: false }
}

/// Ce qui s'écrit d'un événement, dans le même ordre pour toutes les entrées : ses propriétés, titre de
/// la page compris (`$title`), puis son nom, celui du pont Matomo si elles le désignent (même prédicat
/// que la migration 0009). `name` vaut None pour une page vue.
///
/// En mode sans bandeau, ni titre ni propriété, sauf `exempt::essential` ; l'hôte visé par un lien sert
/// encore à nommer l'événement.
pub(super) fn written(
    project: &Project,
    name: Option<String>,
    title: Option<&str>,
    sent: Option<Value>,
    distinct: Option<&str>,
) -> (String, Properties) {
    let named = |props: Option<&Value>| match name {
        None => PAGEVIEW.to_string(),
        Some(name) => bridge_name(&name, props).map_or(name, str::to_string),
    };
    let title = clip_opt(title, 300);
    let mut kept = properties(sent, distinct, title_bytes(title.as_deref()));
    let name = named(kept.props.as_ref());
    if project.exempt {
        let props = exempt::essential(&name, kept.props.as_ref());
        return (name, Properties { props, ..Properties::default() });
    }
    kept.props = with_title(kept.props, title);
    (name, kept)
}

/// Ce qu'un envoi change à une personne : trois objets reçus tels quels, chacun de taille bornée. Les noms à retirer
/// sont une liste, ou les clés d'un objet.
pub(crate) fn person_change(set: Option<Value>, once: Option<Value>, unset: Option<Value>) -> Change {
    let names: Vec<String> = match unset {
        Some(Value::Array(names)) => names.into_iter().filter_map(|n| n.as_str().map(str::to_string)).collect(),
        Some(Value::Object(names)) => names.into_iter().map(|(name, _)| name).collect(),
        _ => Vec::new(),
    };
    let names = names.into_iter().filter(|name| trait_name(name)).take(MAX_TRAITS);
    Change::new(clean_traits(set), clean_traits(once), names)
}

/// Nom de propriété qu'une fiche peut porter.
pub(crate) fn trait_name(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= 60 && !name.chars().any(char::is_control) && !private_key(name)
}

/// Propriétés d'un visiteur : un objet de valeurs simples, trente au plus. Au-delà du plafond, celles qui tiennent.
fn clean_traits(traits: Option<Value>) -> Map<String, Value> {
    let Some(Value::Object(object)) = traits else { return Map::new() };
    let mut size = 2;
    object
        .into_iter()
        .filter(|(key, value)| trait_name(key) && (value.is_string() || value.is_number() || value.is_boolean()))
        .map(|(key, value)| match value {
            Value::String(text) => {
                let value = url_value(&key, Value::String(clean_string(&text)));
                (key, value)
            }
            other => (key, other),
        })
        .filter(|(_, value)| !value.as_str().is_some_and(is_ip))
        .filter(|(key, value)| {
            let more = serde_json::to_string(&(key, value)).map_or(usize::MAX / 2, |text| text.len());
            let fits = size + more <= MAX_TRAITS_BYTES;
            size += if fits { more } else { 0 };
            fits
        })
        .take(MAX_TRAITS)
        .collect()
}

/// Transforme un événement brut en événement canonique, ou None s'il est à ignorer. Des propriétés
/// abandonnées (trop lourdes après nettoyage) sont comptées, une fois l'événement gardé.
pub fn build_event(ctx: &VisitorContext, ts: DateTime<Utc>, raw: RawEvent) -> Option<CanonicalEvent> {
    let (event, dropped) = build_event_uncounted(ctx, ts, raw)?;
    if dropped {
        metrics::reject(Rejection::Properties, 1);
    }
    Some(event)
}

/// Comme `build_event`, sans compter : vrai en second si des propriétés ont été abandonnées.
/// L'import compte lui-même, une fois l'appel écrit.
pub fn build_event_uncounted(ctx: &VisitorContext, ts: DateTime<Utc>, raw: RawEvent) -> Option<(CanonicalEvent, bool)> {
    let mut url = referrer::parse_url(&raw.u)?;
    if !ctx.project.accepts_host(&url.host) {
        return None;
    }
    if ctx.project.exempt {
        url.query.clear();
    }
    let name = match raw.t.as_deref().unwrap_or("pageview") {
        "pageview" => None,
        // Le préfixe « $ » est réservé aux événements système.
        "event" => Some(clip_opt(raw.n.as_deref(), 100).filter(|name| !name.starts_with('$'))?),
        // Propriétés changées ou connexion, sans page vue ni événement : pour une personne reconnue, ou pour ses groupes.
        "person" if ctx.distinct.is_some() || !ctx.groups.is_empty() => None,
        _ => return None,
    };
    let silent = raw.t.as_deref() == Some("person");
    let (name, Properties { props, change: later, groups: named, dropped }) =
        written(&ctx.project, name, raw.ti.as_deref(), raw.p, ctx.distinct.as_deref());
    // Ce que change l'événement suit ce que change l'envoi.
    let mut change = ctx.change.clone();
    change.then(later);
    let event = CanonicalEvent {
        project_id: ctx.project.id,
        tz: ctx.project.tz,
        ts,
        visitor: ctx.visitor,
        fallbacks: ctx.fallbacks,
        identified: ctx.identified,
        user: ctx.user,
        distinct: ctx.distinct.clone(),
        change: (!change.is_empty()).then(|| Box::new(change)),
        before: ctx.before.clone(),
        groups: joined(ctx, named),
        group_traits: (!ctx.group_traits.is_empty()).then(|| Box::new(ctx.group_traits.clone())),
        silent,
        name,
        acquisition: referrer::classify(&url, raw.r.as_deref()),
        host: clip(&url.host, 255),
        path: clip(&url.path, 1024),
        props,
        agent: ctx.agent,
        lang: ctx.lang.clone(),
        screen_w: ctx.screen_w,
        place: ctx.place.clone(),
        uuid: None,
    };
    Some((event, dropped))
}

/// Un événement de page complet, pour les tests d'autres modules.
#[cfg(test)]
pub fn test_event(props: Value) -> CanonicalEvent {
    let ctx = tests::ctx(&["demo.test"]);
    let raw = RawEvent {
        p: Some(props),
        ..serde_json::from_str(r#"{"u":"https://demo.test/a?utm_source=lettre"}"#).unwrap()
    };
    build_event(&ctx, Utc::now(), raw).expect("événement d'essai")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::recording::RecordingSettings;

    #[test]
    fn fingerprints_depend_on_every_input() {
        let (s1, s2) = ([1u8; 32], [2u8; 32]);
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        let base = fingerprint(&s1, 1, "", ip, "UA");
        assert_eq!(base, fingerprint(&s1, 1, "", ip, "UA"));
        assert_ne!(base, fingerprint(&s2, 1, "", ip, "UA"), "autre jour");
        assert_ne!(base, fingerprint(&s1, 2, "", ip, "UA"), "autre projet : pas de suivi entre sites");
        assert_ne!(base, fingerprint(&s1, 1, "demo.test", ip, "UA"), "autre domaine d'un site sans bandeau");
        assert_ne!(base, fingerprint(&s1, 1, "", "203.0.113.8".parse().unwrap(), "UA"));
        assert_ne!(base, fingerprint(&s1, 1, "", ip, "UB"));
        // Un site ordinaire garde l'empreinte des versions précédentes : une mise à jour ne coupe pas les
        // visites du jour.
        assert_eq!(base, ids::hash_to_id(&[&s1, &1i64.to_be_bytes(), b"203.0.113.7", b"UA"]));
    }

    #[test]
    fn the_property_policy_strips_what_must_not_be_kept() {
        let raw = json!({
            "$ip": "203.0.113.7",
            "$geoip_city_name": "Pau",
            "adresse": "2001:db8::1",
            "token": "phc_x", "$current_url": "https://demo.test/a?b=1", "$insert_id": "x",
            "$referrer": "https://ailleurs.test/p?email=a@b.test#x",
            "$initial_referrer": "https://ailleurs.test/?q=1",
            "$initial_utm_campaign": "soldes?printemps#2",
            "$device_id": "abcdefgh",
            "port": "203.0.113.7:443",
            "crochets": "[2001:db8::1]:80",
            "nu": "[2001:db8::1]",
            "reseau": "203.0.113.0/24",
            "zone": "fe80::1%eth0",
            "target_host": "192.0.2.20",
            "texte": "client 203.0.113.7",
            "sku": "s\u{0}1",
            "liste": [1, "10.0.0.1", {"a\u{0}": "b"}],
            "": 1,
            "profond": {"a": {"b": {"c": {"d": {"e": 1}}}}},
        });
        let Properties { props, change, dropped, .. } = properties(Some(raw), Some("abcdefgh"), 0);
        assert_eq!((change, dropped), (Change::default(), false), "aucun $set");
        assert_eq!(
            props,
            Some(json!({
                "$referrer": "https://ailleurs.test/p",
                "$initial_referrer": "https://ailleurs.test/",
                "$initial_utm_campaign": "soldes?printemps#2",
                "target_host": "192.0.2.20",
                "texte": "client 203.0.113.7",
                "sku": "s1",
                "liste": [1, {"a": "b"}],
                "profond": {"a": {"b": {"c": {}}}},
            }))
        );
    }

    #[test]
    fn set_goes_to_the_person_only_with_a_profile() {
        let raw = json!({
            "$set": {"offre": "pro", "nul": "a\u{0}b"},
            "$set_once": {"offre": "gratuite", "premier": "2026-12-01", "adresse": "203.0.113.7"},
            "$unset": ["ancien", "offre", 3, "$ip", ""],
            "x": 1,
        });
        let with = properties(Some(raw.clone()), Some("u-42"), 0);
        assert_eq!(Value::Object(with.change.set), json!({"offre": "pro", "nul": "ab"}));
        assert_eq!(
            Value::Object(with.change.once),
            json!({"premier": "2026-12-01"}),
            "posée, donc plus « si absente »"
        );
        assert_eq!(with.change.unset.into_iter().collect::<Vec<_>>(), ["ancien"], "posée, donc plus retirée");
        assert_eq!(with.props, Some(json!({"x": 1})));
        let without = properties(Some(raw), None, 0);
        assert_eq!(
            (without.change, without.props),
            (Change::default(), Some(json!({"x": 1}))),
            "anonyme : pas de fiche"
        );
        let named = person_change(None, None, Some(json!({"a": "", "b": 1})));
        assert_eq!(named.unset.into_iter().collect::<Vec<_>>(), ["a", "b"], "les clés d'un objet");
    }

    #[test]
    fn oversized_properties_are_dropped() {
        let big = properties(Some(json!({"x": "a".repeat(3000)})), None, 0);
        assert_eq!(big.props, Some(json!({"x": "a".repeat(MAX_STRING_CHARS)})), "chaîne tronquée d'abord");
        let many: Map<String, Value> = (0..200).map(|i| (format!("clé{i}"), json!("valeur"))).collect();
        let many = properties(Some(Value::Object(many)), None, 0);
        assert_eq!((many.props, many.dropped), (None, true));
        assert_eq!(properties(Some(json!([1, 2])), None, 0), Properties::default(), "un objet seulement");
        // Le titre de la page est écrit avec les propriétés : il compte dans le plafond.
        let fits = json!({"x": "a".repeat(750), "y": "a".repeat(750)});
        assert!(!properties(Some(fits.clone()), None, title_bytes(Some("court"))).dropped);
        assert!(properties(Some(fits), None, title_bytes(Some(&"é".repeat(300)))).dropped);
    }

    #[test]
    fn addresses_are_recognised_dressed_up() {
        for ip in [
            "203.0.113.7",
            " ::1 ",
            "203.0.113.7:443",
            "[2001:db8::1]:80",
            "[2001:db8::1]",
            "203.0.113.0/24",
            "fe80::1%eth0",
        ] {
            assert!(is_ip(ip), "{ip}");
        }
        for text in ["client 203.0.113.7", "demo.test", "12h30", "a/b", "[x]", "%"] {
            assert!(!is_ip(text), "{text}");
        }
    }

    #[test]
    fn traits_are_small_flat_objects() {
        let ok = clean_traits(Some(json!({
            "offre": "pro", "sièges": 4, "essai": false, "liste": [1], "o": {}, "ip": "::1",
            "$ip": "inconnue", "$geoip_city_name": "Pau", "a\u{1}": "x", "hôte": "203.0.113.7:8080",
            "$initial_referrer": "https://ailleurs.test/p?email=a@b.test",
        })));
        assert_eq!(
            Value::Object(ok),
            json!({ "offre": "pro", "sièges": 4, "essai": false, "$initial_referrer": "https://ailleurs.test/p" })
        );
        for nothing in [Some(json!(["a"])), Some(json!({})), Some(json!({ "203.0.113.7": "nom" })), None] {
            assert!(clean_traits(nothing).is_empty());
        }
        let long = clean_traits(Some(json!({ "x": "a".repeat(3000) })));
        assert_eq!(Value::Object(long), json!({ "x": "a".repeat(MAX_STRING_CHARS) }), "chaîne tronquée");
        let many = |count: usize, size: usize| {
            let object = (0..count).map(|i| (format!("clé{i:02}"), json!("v".repeat(size)))).collect();
            clean_traits(Some(Value::Object(object)))
        };
        assert_eq!(many(40, 10).len(), MAX_TRAITS);
        let kept = many(12, 1000);
        assert_eq!(kept.len(), 8, "ce qui tient dans huit Kio");
        assert!(Value::Object(kept).to_string().len() <= MAX_TRAITS_BYTES);
    }

    #[test]
    fn groups_are_named_by_type() {
        let mut site = ctx(&["demo.test"]);
        let group = |kind: &str, key: &str| Group { kind: kind.into(), key: key.into() };
        let named = json!({
            " entreprise ": " 42 ", "école": 7, "$interne": "x", "a:b": "c", "vide": "", "nul": null, "liste": ["a"], "adresse": "203.0.113.7",
            "entreprise": "en double", "x".repeat(61): "trop long",
        });
        let traits =
            json!({"école": {"ville": "Pau", "nul": null, "ip": "203.0.113.7"}, "inconnu": {"a": 1}, "vide": {"a": 1}});
        let (kept, given) = groups(&site.project, Some(named), Some(traits));
        assert_eq!(*kept, [group("entreprise", "42"), group("a_b", "c"), group("école", "7")]);
        assert_eq!(given, [(group("école", "7"), json!({"ville": "Pau"}).as_object().unwrap().clone())]);
        assert_eq!(groups(&site.project, Some(json!("entreprise")), None), Default::default(), "pas un objet");

        // L'événement qui nomme ses groupes l'emporte, par type.
        (site.groups, site.group_traits) = (kept.clone(), given);
        let event = |site: &VisitorContext, sent: &str| build_event(site, Utc::now(), raw(sent));
        let own = r#"{"u":"https://demo.test/a","p":{"$groups":{"école":"9","club":"k"},"x":1}}"#;
        let own = event(&site, own).unwrap();
        assert_eq!(
            *own.groups,
            [group("club", "k"), group("école", "9"), group("entreprise", "42"), group("a_b", "c")]
        );
        assert_eq!(own.props, Some(json!({"x": 1})));
        assert_eq!(own.group_traits.unwrap()[0].0, group("école", "7"));
        // Un message sur un groupe, sans visite, vaut pour un visiteur anonyme ; sans groupe, pour personne.
        let message = r#"{"t":"person","u":"https://demo.test/a"}"#;
        assert!(event(&site, message).unwrap().silent);
        site.groups = Arc::default();
        assert!(event(&site, message).is_none());
        // Rien en mode sans bandeau, d'où que le nom vienne.
        let quiet = exempt(ctx(&["demo.test"]));
        assert_eq!(groups(&quiet.project, Some(json!({"entreprise": "42"})), None), Default::default());
        let sent = event(&quiet, r#"{"u":"https://demo.test/a","p":{"$groups":{"entreprise":"42"}}}"#).unwrap();
        assert!(sent.groups.is_empty());
    }

    pub(super) fn ctx(domains: &[&str]) -> VisitorContext {
        VisitorContext {
            project: Arc::new(Project {
                id: 1,
                tz: chrono_tz::Europe::Paris,
                domains: domains.iter().map(|d| d.to_string()).collect(),
                recording: RecordingSettings::default(),
                excluded: Vec::new(),
                exempt: false,
            }),
            visitor: 1,
            fallbacks: [None, None],
            identified: false,
            user: false,
            distinct: None,
            change: Change::default(),
            before: None,
            groups: Arc::default(),
            group_traits: GroupTraits::new(),
            agent: ua::parse("Mozilla/5.0 (Windows NT 10.0) Chrome/130.0 Safari/537.36"),
            lang: None,
            screen_w: None,
            place: None,
        }
    }

    fn raw(json: &str) -> RawEvent {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn builds_and_filters_events() {
        let now = Utc::now();
        let pv = build_event(&ctx(&[]), now, raw(r#"{"u":"https://demo.test/a?x=1","ti":"  Titre\n "}"#)).unwrap();
        assert_eq!((pv.name.as_str(), pv.path.as_str()), (PAGEVIEW, "/a"));
        assert_eq!(pv.props, Some(json!({ "$title": "Titre" })), "le titre est rangé dans les propriétés");

        let ev =
            build_event(&ctx(&[]), now, raw(r#"{"t":"event","n":"Ajout","u":"https://demo.test/a","p":{"sku":"x"}}"#))
                .unwrap();
        assert_eq!(ev.name, "Ajout");
        assert!(ev.props.is_some());

        let event = |json: &str| build_event(&ctx(&[]), now, raw(json)).map(|e| e.name);
        assert_eq!(
            event(r#"{"t":"event","n":"outlink","u":"https://demo.test/","p":{"target_host":"autre.test"}}"#)
                .as_deref(),
            Some("$outlink"),
            "lien sortant du pont Matomo"
        );
        let to_ip = build_event(
            &ctx(&[]),
            now,
            raw(r#"{"t":"event","n":"outlink","u":"https://demo.test/","p":{"target_host":"192.0.2.20"}}"#),
        )
        .unwrap();
        assert_eq!(to_ip.name, "$outlink", "l'hôte de destination n'est pas l'adresse du visiteur");
        assert_eq!(to_ip.props, Some(json!({"target_host": "192.0.2.20"})));
        assert_eq!(
            event(r#"{"t":"event","n":"download","u":"https://demo.test/","p":{"version":"2"}}"#).as_deref(),
            Some("download"),
            "téléchargement d'application : nom inchangé"
        );
        assert_eq!(event(r#"{"t":"event","n":"$pageview","u":"https://demo.test/"}"#), None, "préfixe réservé");

        assert!(
            build_event(&ctx(&[]), now, raw(r#"{"t":"event","u":"https://demo.test/a"}"#)).is_none(),
            "événement sans nom"
        );
        assert!(build_event(&ctx(&[]), now, raw(r#"{"t":"autre","u":"https://demo.test/a"}"#)).is_none());
        assert!(build_event(&ctx(&[]), now, raw(r#"{"u":"javascript:alert(1)"}"#)).is_none());
        let long = "a".repeat(1000);
        let big = format!(r#"{{"u":"https://demo.test/","p":{{"a":"{long}","b":"{long}","c":"{long}"}}}}"#);
        assert!(build_event(&ctx(&[]), now, raw(&big)).unwrap().props.is_none(), "propriétés trop lourdes écartées");
        let not_object = build_event(&ctx(&[]), now, raw(r#"{"u":"https://demo.test/","p":[1,2]}"#)).unwrap();
        assert!(not_object.props.is_none());
        let nul = build_event(
            &ctx(&[]),
            now,
            raw(r#"{"t":"event","n":"a\u0000b","u":"https://demo.test/","p":{"k":"\u0000"}}"#),
        )
        .unwrap();
        assert_eq!((nul.name.as_str(), nul.props), ("ab", Some(serde_json::json!({"k": ""}))), "octets nuls retirés");
    }

    fn exempt(mut ctx: VisitorContext) -> VisitorContext {
        Arc::get_mut(&mut ctx.project).expect("projet d'essai").exempt = true;
        ctx
    }

    /// Mode sans bandeau : ni titre, ni campagne, ni identifiant de clic, ni propriété, ni fiche.
    #[test]
    fn an_exempt_site_keeps_the_page_the_action_and_the_referring_host() {
        let sent = r#"{"t":"event","n":"Contact","u":"https://demo.test/a?utm_source=lettre&utm_campaign=c&gclid=x","ti":"Titre",
                       "r":"https://www.google.com/search?q=mot","p":{"label":"Devis","email":"a@b.test","$set":{"nom":"x"}}}"#;
        let open = build_event(&ctx(&[]), Utc::now(), raw(sent)).unwrap();
        assert_eq!((open.acquisition.channel, open.acquisition.utm_campaign.as_deref()), (4, Some("c")));

        let event = build_event(&exempt(ctx(&[])), Utc::now(), raw(sent)).unwrap();
        assert_eq!((event.name.as_str(), event.path.as_str()), ("Contact", "/a"));
        assert_eq!((event.props, event.change), (None, None));
        assert_eq!(
            event.acquisition,
            Acquisition { channel: 1, referrer_host: Some("google.com".into()), ..Acquisition::default() },
            "le canal vient du seul hôte de provenance"
        );
    }

    /// Mode sans bandeau : le pont Matomo nomme toujours ses événements, sans garder l'hôte visé ; des
    /// propriétés trop lourdes, qui ne sont pas gardées, ne se comptent pas comme perdues.
    #[test]
    fn an_exempt_site_names_matomo_events_without_their_properties() {
        let named = |json: &str| {
            let (event, dropped) = build_event_uncounted(&exempt(ctx(&[])), Utc::now(), raw(json)).unwrap();
            assert!(!dropped);
            (event.name, event.props)
        };
        let link = r#"{"t":"event","n":"outlink","u":"https://demo.test/","p":{"target_host":"autre.test"}}"#;
        assert_eq!(named(link), ("$outlink".into(), None));
        let goal = r#"{"t":"event","n":"matomo_goal","u":"https://demo.test/","p":{"goal_id":3,"revenue":90}}"#;
        assert_eq!(named(goal), ("$matomo_goal".into(), Some(json!({"goal_id": 3}))));
        // Le nom est alors celui que donnerait un site ordinaire : l'identifiant d'un import en dépend.
        let texts = vec![format!(r#""{}""#, "a".repeat(400)); 10].join(",");
        let heavy = link.replace(r#""p":{"#, &format!(r#""p":{{"a":[{texts}],"#));
        assert_eq!(build_event(&ctx(&[]), Utc::now(), raw(&heavy)).unwrap().name, "outlink");
        assert_eq!(named(&heavy), ("outlink".into(), None));
    }

    #[test]
    fn languages() {
        let (open, closed) = (ctx(&[]).project, exempt(ctx(&[])).project);
        let both = |lang: &str| (language(&open, Some(lang)), language(&closed, Some(lang)));
        let some = |open: &str, closed: &str| (Some(open.to_string()), Some(closed.to_string()));
        assert_eq!(both("fr-CA"), some("fr-CA", "fr"));
        assert_eq!(both("fr_FR"), some("fr_FR", "fr"));
        assert_eq!(both("FR"), some("FR", "fr"));
        assert_eq!(both("zh-Hant-TW"), some("zh-Hant-TW", "zh"));
        assert_eq!(both("fr,fr-FR;q=0.8,en-US;q=0.5"), some("fr", "fr"), "en-tête Accept-Language");
        assert_eq!(both("fr;q=0.9,en;q=0.8"), some("fr", "fr"));
        assert_eq!(both("jeanne.martin.pau"), (Some("jeanne.martin.pa".into()), None), "pas un code de langue");
        assert_eq!((both(""), both(";")), ((None, None), (None, None)));
        assert_eq!(language(&closed, None), None);
    }

    /// Un import ne relie ni les jours ni les domaines d'un visiteur d'un site en mode sans bandeau ; une
    /// visite commencée la veille au soir continue, par l'identité de repli.
    #[test]
    fn an_exempt_import_knows_a_visitor_for_one_day() {
        let project = |exempt: bool| {
            let mut ctx = ctx(&[]);
            Arc::get_mut(&mut ctx.project).unwrap().exempt = exempt;
            ctx.project
        };
        let on = |project: &Arc<Project>, ts: &str, page: &str, user: Option<&str>| {
            let traits = Some(json!({"offre": "pro"}));
            let (ts, agent) = (ts.parse().unwrap(), ua::parse(""));
            let place = Place::new("fr", None, Some("Pau"));
            import_context(
                project.clone(),
                ts,
                page,
                user,
                "v-1",
                traits,
                agent,
                Some("fr-CA"),
                Some(390),
                place,
                Default::default(),
            )
        };
        let at = |project: &Arc<Project>, ts: &str, user| on(project, ts, "https://www.demo.test/a", user);
        let (open, closed) = (project(false), project(true));
        // 22 h 50 et 23 h 10 UTC : la veille et le lendemain, à Paris.
        let (before, after) = ("2026-12-05T22:50:00Z", "2026-12-05T23:10:00Z");
        assert_eq!(at(&open, before, None).visitor, at(&open, after, None).visitor);
        let known = at(&open, before, Some("42"));
        assert!(known.identified && known.user && known.change.set.len() == 1);
        assert_eq!((known.lang.as_deref(), known.screen_w), (Some("fr-CA"), Some(390)));
        assert_eq!(known.place.map(|place| place.country.clone()).as_deref(), Some("FR"));

        let (first, next) = (at(&closed, before, Some("42")), at(&closed, after, Some("42")));
        assert_ne!(first.visitor, next.visitor);
        assert_eq!(next.fallbacks, [Some(first.visitor), None]);
        assert!(!next.identified && !next.user && next.change.is_empty() && next.distinct.is_none());
        assert_eq!((next.lang.as_deref(), next.screen_w, next.place.is_none()), (Some("fr"), None, true));
        assert_eq!(first.visitor, at(&closed, before, None).visitor, "l'utilisateur n'est pas lu");

        let host = |project, host: &str| on(project, before, &format!("https://{host}/b"), None).visitor;
        assert_eq!(host(&open, "demo.test"), host(&open, "autre.test"));
        assert_eq!(host(&closed, "demo.test"), first.visitor);
        assert_ne!(host(&closed, "autre.test"), first.visitor);
    }

    #[test]
    fn domain_allow_list() {
        let now = Utc::now();
        let allowed = ctx(&["demo.test"]);
        assert!(build_event(&allowed, now, raw(r#"{"u":"https://www.demo.test/"}"#)).is_some());
        assert!(build_event(&allowed, now, raw(r#"{"u":"https://app.demo.test/"}"#)).is_some());
        assert!(build_event(&allowed, now, raw(r#"{"u":"https://evildemo.test/"}"#)).is_none());
        assert!(build_event(&allowed, now, raw(r#"{"u":"https://autre.test/"}"#)).is_none());
    }

    /// Le site web d'une page, dont dépend l'empreinte en mode sans bandeau : les sous-domaines d'un
    /// domaine déclaré n'en font qu'un, deux domaines en font deux.
    #[test]
    fn a_page_belongs_to_one_site() {
        let several = ctx(&["app.demo.test", "www.demo.test", "autre.test"]).project;
        for (host, site) in [
            ("demo.test", "demo.test"),
            ("www.demo.test", "demo.test"),
            ("app.demo.test", "demo.test"),
            ("autre.test", "autre.test"),
        ] {
            assert_eq!(several.site(host), site);
        }
        let open = ctx(&[]).project;
        assert_eq!((open.site("www.demo.test"), open.site("app.demo.test")), ("demo.test", "app.demo.test"));
    }
}
