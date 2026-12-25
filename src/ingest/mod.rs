//! Réception des événements : validation, enrichissement, puis remise au rédacteur
//! (`writer`) qui les écrit par lots.

pub mod exclusion;
pub mod matomo;
pub mod matomo_import;
pub mod normalize;
pub mod salts;
pub mod writer;

pub(crate) use normalize::{
    Browser, CanonicalEvent, GroupTraits, VisitorContext, build_event, clip, person_change, trait_name,
};
pub use salts::SaltStore;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::Utc;
use chrono_tz::Tz;
use deadpool_postgres::Pool;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::AppState;
use crate::error::AppError;
use crate::ids;
use crate::meta::persons::Change;
use crate::metrics::{self, Rejection};
use crate::recording::RecordingSettings;

const MAX_EVENTS_PER_REQUEST: usize = 50;
/// Retard maximal accepté pour un événement envoyé par le navigateur (file d'attente hors ligne).
const MAX_CLIENT_DELAY_MS: u64 = 3_600_000;

#[derive(Debug, Clone)]
pub struct Project {
    pub id: i64,
    pub tz: Tz,
    pub domains: Vec<String>,
    pub recording: RecordingSettings,
    /// Adresses dont les envois publics ne sont pas comptés.
    pub excluded: Vec<exclusion::Network>,
    /// Mode sans bandeau (`crate::exempt`) : ce qui est gardé d'un envoi est réduit.
    pub exempt: bool,
}

impl Project {
    /// Vrai si un administrateur a exclu cette adresse de la mesure.
    pub fn excludes(&self, ip: IpAddr) -> bool {
        self.excluded.iter().any(|network| network.contains(ip))
    }

    /// Vrai si l'hôte est autorisé à envoyer des événements pour ce projet.
    pub fn accepts_host(&self, host: &str) -> bool {
        self.domains.is_empty() || self.covering(host).next().is_some()
    }

    /// Site web d'une page : le plus large des domaines déclarés qui la couvrent, ou son hôte si aucun
    /// n'est déclaré.
    pub fn site<'a>(&'a self, host: &'a str) -> &'a str {
        self.covering(host).min_by_key(|domain| domain.len()).unwrap_or(host.trim_start_matches("www."))
    }

    /// Domaines déclarés dont l'hôte fait partie, lui-même ou par un sous-domaine.
    fn covering<'a>(&'a self, host: &'a str) -> impl Iterator<Item = &'a str> {
        let host = host.trim_start_matches("www.");
        self.domains
            .iter()
            .map(|domain| domain.trim_start_matches("www."))
            .filter(move |domain| host.strip_suffix(domain).is_some_and(|head| head.is_empty() || head.ends_with('.')))
    }
}

/// Instant de la lecture en base et projet trouvé (None : clé inconnue).
type CachedProject = (Instant, Option<Arc<Project>>);

/// Projets connus par clé publique et par site Matomo, gardés une minute en mémoire (absences
/// comprises) : un envoi ne prend pas de connexion à la base pour trouver son projet. Un projet
/// modifié sur ce serveur vide le cache ; sur les autres serveurs, l'ancienne valeur sert encore
/// une minute au plus, ou jusqu'au retour de la base si elle est coupée (`settle`).
#[derive(Default)]
pub struct ProjectCache {
    entries: RwLock<HashMap<String, CachedProject>>,
    matomo: RwLock<HashMap<i32, CachedProject>>,
    /// Augmenté par `invalidate` : une lecture commencée avant ne remet pas l'ancienne valeur.
    generation: AtomicU64,
}

const PROJECT_TTL: Duration = Duration::from_secs(60);
/// Entrées au plus par index : au-delà, les entrées échues sont retirées, puis tout l'index s'il
/// reste plein. Les clés ayant une forme bornée (`plausible_key`), le cache tient en quelques Mio.
const PROJECT_CACHE_MAX: usize = 10_000;
/// Longueur maximale d'une clé publique cherchée : les clés tirées par le serveur en font 24.
const KEY_MAX: usize = 64;

/// Clé publique de forme possible : sinon le projet est inconnu, sans lecture de la base ni place
/// dans le cache (une clé inventée de 60 Kio n'y entre pas).
fn plausible_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= KEY_MAX && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

const PROJECT_COLUMNS: &str = "id, timezone, domains, settings, exempt_mode";

fn cached<K: std::hash::Hash + Eq>(map: &RwLock<HashMap<K, CachedProject>>, key: &K) -> Option<Option<Arc<Project>>> {
    match map.read().expect("verrou du cache").get(key) {
        Some((at, project)) if at.elapsed() < PROJECT_TTL => Some(project.clone()),
        _ => None,
    }
}

/// Garde le résultat d'une lecture, sauf si le cache a été vidé depuis son début (`generation`).
fn remember<K: std::hash::Hash + Eq>(
    map: &RwLock<HashMap<K, CachedProject>>,
    generation: (&AtomicU64, u64),
    key: K,
    project: &Option<Arc<Project>>,
) {
    let mut entries = map.write().expect("verrou du cache");
    if generation.0.load(Ordering::Acquire) != generation.1 {
        return;
    }
    if entries.len() >= PROJECT_CACHE_MAX {
        entries.retain(|_, (at, _)| at.elapsed() < PROJECT_TTL);
        if entries.len() >= PROJECT_CACHE_MAX {
            entries.clear();
        }
    }
    entries.insert(key, (Instant::now(), project.clone()));
}

/// Rend le résultat d'une lecture et le garde. Si la base est saturée ou coupée, le projet déjà connu
/// sert encore une minute : l'envoi rejoint la file, qui attend la base, alors qu'une erreur le
/// perdrait (le traceur ne renvoie pas). Une absence, elle, n'est jamais prolongée.
fn settle<K: std::hash::Hash + Eq>(
    map: &RwLock<HashMap<K, CachedProject>>,
    generation: (&AtomicU64, u64),
    key: K,
    read: Result<Option<Arc<Project>>, AppError>,
) -> Result<Option<Arc<Project>>, AppError> {
    let project = match read {
        Ok(project) => project,
        Err(error) => {
            let known = map.read().expect("verrou du cache").get(&key).and_then(|(_, project)| project.clone());
            Some(known.ok_or(error)?)
        }
    };
    remember(map, generation, key, &project);
    Ok(project)
}

fn project_of(row: &tokio_postgres::Row) -> Arc<Project> {
    let tz: String = row.get(1);
    let settings: serde_json::Value = row.get(3);
    let exempt: bool = row.get(4);
    let mut recording = RecordingSettings::from_settings(&settings);
    // Le réglage du site reste en base, et reprend effet avec la fin du mode.
    recording.enabled &= !exempt;
    Arc::new(Project {
        id: row.get(0),
        tz: tz.parse().unwrap_or(chrono_tz::UTC),
        domains: row.get(2),
        recording,
        excluded: exclusion::from_settings(&settings),
        exempt,
    })
}

async fn read_project(
    pool: &Pool,
    sql: &str,
    key: &(dyn tokio_postgres::types::ToSql + Sync),
) -> Result<Option<Arc<Project>>, AppError> {
    Ok(pool.get().await?.query_opt(sql, &[key]).await?.as_ref().map(project_of))
}

impl ProjectCache {
    pub async fn by_key(&self, pool: &Pool, key: &str) -> Result<Option<Arc<Project>>, AppError> {
        if !plausible_key(key) {
            return Ok(None);
        }
        if let Some(project) = cached(&self.entries, &key.to_string()) {
            return Ok(project);
        }
        let generation = self.generation.load(Ordering::Acquire);
        let sql = format!("SELECT {PROJECT_COLUMNS} FROM projects WHERE public_key = $1 AND archived_at IS NULL");
        let read = read_project(pool, &sql, &key).await;
        settle(&self.entries, (&self.generation, generation), key.to_string(), read)
    }

    /// Projet associé à un site Matomo (`idsite`), s'il a au moins un domaine autorisé : un hit
    /// de `matomo.js` n'a pas de clé à vérifier, seul le domaine du site l'authentifie.
    pub async fn by_matomo_site(&self, pool: &Pool, site_id: i32) -> Result<Option<Arc<Project>>, AppError> {
        if let Some(project) = cached(&self.matomo, &site_id) {
            return Ok(project);
        }
        let generation = self.generation.load(Ordering::Acquire);
        let sql = format!(
            "SELECT {PROJECT_COLUMNS} FROM projects
              WHERE matomo_site_id = $1 AND archived_at IS NULL AND cardinality(domains) > 0"
        );
        let read = read_project(pool, &sql, &site_id).await;
        settle(&self.matomo, (&self.generation, generation), site_id, read)
    }

    /// À appeler quand un projet est modifié sur ce serveur.
    pub fn invalidate(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.entries.write().expect("verrou du cache").clear();
        self.matomo.write().expect("verrou du cache").clear();
    }
}

/// Identifiant d'un visiteur qui porte un identifiant stable (consentement, import, utilisateur connecté).
pub fn stable_visitor(project_id: i64, distinct_id: &str) -> i64 {
    // Un identifiant qui s'écrit comme un visiteur sans nom d'un import n'en prend pas le numéro ([`import_visitor`]).
    let domain: &[u8] = if distinct_id.starts_with(IMPORTED) { b"stable-named" } else { b"stable" };
    ids::hash_to_id(&[domain, &project_id.to_be_bytes(), distinct_id.as_bytes()])
}

/// Ce qui précède, dans un numéro, l'identifiant d'un visiteur sans nom.
const IMPORTED: &str = "import:";

/// Visiteur sans nom d'un import, d'après l'identifiant que l'import lui donne.
pub fn import_visitor(project_id: i64, visitor: &str) -> i64 {
    ids::hash_to_id(&[b"stable", &project_id.to_be_bytes(), format!("{IMPORTED}{visitor}").as_bytes()])
}

/// Forme canonique d'un identifiant stable : sans le préfixe « u: », que c.js et l'import
/// ajoutent (architecture § 3.3). Vrai si le préfixe y était : c'est un identifiant
/// d'utilisateur donné par le site.
pub fn canonical(distinct: &str) -> (String, bool) {
    match distinct.strip_prefix("u:") {
        Some(rest) if !rest.is_empty() => (rest.to_string(), true),
        _ => (distinct.to_string(), false),
    }
}

/// Identifiant stable envoyé par le navigateur, nettoyé, ou None s'il n'est pas recevable.
/// Un identifiant d'utilisateur connecté (`u:…`) peut être court ; un identifiant tiré au
/// hasard par le traceur fait au moins huit caractères.
pub(crate) fn stable_id(raw: Option<&str>) -> Option<String> {
    let id = clip(raw?, 200);
    let bare = id.strip_prefix("u:").unwrap_or(&id);
    // Une adresse IP ne devient jamais un identifiant : elle irait dans la fiche de la personne.
    if normalize::is_ip(bare) {
        return None;
    }
    let user = !bare.is_empty() && bare.len() < id.len();
    (user || id.len() >= 8).then_some(id)
}

/// Identifiant d'avant une connexion, sous sa forme canonique : celui d'un consentement, jamais d'un autre utilisateur, et
/// seulement pour quelqu'un qui se connecte.
fn before(now: Option<&(String, bool)>, sent: Option<&str>) -> Option<Box<str>> {
    let (user, true) = now? else { return None };
    let (before, false) = canonical(&stable_id(sent)?) else { return None };
    (before != *user).then(|| before.into_boxed_str())
}

/// Vrai si le visiteur refuse tout suivi par un réglage de son navigateur (`DNT`, `Sec-GPC`) : son
/// envoi n'est ni lu plus loin ni gardé, quels que soient l'entrée et le site.
pub fn refuses_tracking(headers: &HeaderMap) -> bool {
    let refuses = ["dnt", "sec-gpc"].iter().any(|key| headers.get(*key).is_some_and(|value| value == "1"));
    if refuses {
        metrics::reject(Rejection::DoNotTrack, 1);
    }
    refuses
}

/// Adresse du visiteur, compte tenu des mandataires de confiance.
pub fn client_ip(headers: &HeaderMap, peer: SocketAddr, trusted_proxies: usize) -> IpAddr {
    if trusted_proxies == 0 {
        // Un mandataire local qui transmet l'adresse du visiteur, alors qu'aucun n'est déclaré :
        // toutes les requêtes portent l'adresse du mandataire (empreintes des visiteurs fausses,
        // limiteur de connexions commun à tous). Dit une fois, sans aucune adresse.
        if headers.contains_key("x-forwarded-for") && is_local(peer.ip()) {
            static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                tracing::warn!(
                    "requête relayée par un mandataire local (X-Forwarded-For) alors que \
                     SYNALYSE_TRUSTED_PROXIES vaut 0 : réglez-le au nombre de mandataires"
                );
            }
        }
        return peer.ip();
    }
    let forwarded: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect();
    // Un mandataire déclaré qui ne transmet pas l'adresse : toutes les requêtes portent la
    // sienne. Dit une fois, sans aucune adresse.
    if forwarded.is_empty() {
        static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !WARNED.swap(true, Ordering::Relaxed) {
            tracing::warn!(
                "requête sans X-Forwarded-For alors que SYNALYSE_TRUSTED_PROXIES vaut {trusted_proxies} : \
                 le mandataire doit écrire l'adresse du visiteur (nginx : proxy_set_header \
                 X-Forwarded-For $remote_addr)"
            );
        }
    }
    // Chaque mandataire de confiance ajoute une adresse à droite : celle du visiteur
    // est la n-ième en partant de la fin. Tout ce qui est plus à gauche est falsifiable.
    forwarded
        .len()
        .checked_sub(trusted_proxies)
        .and_then(|i| forwarded.get(i))
        .and_then(|v| v.parse().ok())
        .unwrap_or_else(|| peer.ip())
}

/// Adresse de bouclage ou de réseau privé : celle d'un mandataire posé devant le serveur.
fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00
                || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback() || v4.is_private())
        }
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RawEvent {
    /// Type : « pageview » (défaut) ou « event ».
    #[serde(default)]
    pub t: Option<String>,
    /// Nom de l'événement personnalisé.
    #[serde(default)]
    pub n: Option<String>,
    /// URL complète de la page.
    pub u: String,
    /// Référent.
    #[serde(default)]
    pub r: Option<String>,
    /// Titre de la page.
    #[serde(default)]
    pub ti: Option<String>,
    /// Propriétés libres.
    #[serde(default)]
    pub p: Option<serde_json::Value>,
    /// Ancienneté de l'événement en millisecondes au moment de l'envoi.
    #[serde(default)]
    pub o: Option<u64>,
}

/// Corps d'un envoi du traceur. Ce que le site y a mis (propriétés, événements) se lit à part : ce qui n'est pas lisible,
/// une moitié d'emoji ou des objets emboîtés sans fin, ne perd pas le reste.
#[derive(Debug, Deserialize)]
struct Payload<'a> {
    k: String,
    #[serde(default)]
    d: Option<String>,
    #[serde(default)]
    sw: Option<i32>,
    #[serde(default)]
    l: Option<String>,
    #[serde(default, borrow)]
    tr: Option<&'a RawValue>,
    #[serde(default, borrow)]
    to: Option<&'a RawValue>,
    #[serde(default, borrow)]
    tu: Option<&'a RawValue>,
    #[serde(default)]
    pd: Option<String>,
    #[serde(default, borrow)]
    g: Option<&'a RawValue>,
    #[serde(default, borrow)]
    gs: Option<&'a RawValue>,
    #[serde(borrow)]
    e: Vec<&'a RawValue>,
}

impl Payload<'_> {
    /// La clé du site, et ce que l'envoi porte de lisible.
    fn read(self) -> (String, LiveHit) {
        fn read<T: serde::de::DeserializeOwned>(raw: &RawValue) -> Option<T> {
            serde_json::from_str(raw.get()).ok()
        }
        let hit = LiveHit {
            d: self.d,
            sw: self.sw,
            l: self.l,
            tr: self.tr.and_then(read),
            to: self.to.and_then(read),
            tu: self.tu.and_then(read),
            pd: self.pd,
            g: self.g.and_then(read),
            gs: self.gs.and_then(read),
            e: self.e.into_iter().filter_map(read).collect(),
        };
        (self.k, hit)
    }
}

/// Envoi d'un navigateur, par le traceur ou par `matomo.js`.
#[derive(Debug)]
struct LiveHit {
    d: Option<String>,
    sw: Option<i32>,
    l: Option<String>,
    /// Propriétés du visiteur identifié (offre, rôle…).
    tr: Option<serde_json::Value>,
    /// Propriétés posées seulement si sa fiche n'en a pas.
    to: Option<serde_json::Value>,
    /// Noms des propriétés à retirer.
    tu: Option<serde_json::Value>,
    /// Identifiant du consentement que portait ce visiteur avant de se connecter.
    pd: Option<String>,
    /// Groupes du visiteur : la clé de chacun, par type.
    g: Option<serde_json::Value>,
    /// Propriétés de ces groupes, par type.
    gs: Option<serde_json::Value>,
    e: Vec<RawEvent>,
}

fn cors(mut response: Response) -> Response {
    let headers = response.headers_mut();
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    // Un script d'une autre origine lit `Retry-After` d'un refus 503 ou 429.
    headers.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("retry-after"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("POST, OPTIONS"));
    headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("content-type"));
    headers.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("86400"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub async fn preflight() -> Response {
    cors(StatusCode::NO_CONTENT.into_response())
}

/// `POST /i` : point d'entrée public du traceur. Répond toujours 204 quand la requête est
/// lisible, y compris pour un robot ou une clé inconnue : le traceur n'a rien à apprendre du refus.
/// Le corps est déjà lu et borné par `body::public`, dans le budget d'admission.
pub async fn collect(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    cors(match collect_inner(&state, peer, &headers, &body).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => e.into_response(),
    })
}

async fn collect_inner(state: &AppState, peer: SocketAddr, headers: &HeaderMap, body: &[u8]) -> Result<(), AppError> {
    let refused = |why: &'static str| {
        metrics::reject(Rejection::Payload, 1);
        AppError::bad(why)
    };
    let payload: Payload<'_> = serde_json::from_slice(body).map_err(|_| refused("Corps de requête illisible."))?;
    let sent = payload.e.len();
    if sent == 0 || sent > MAX_EVENTS_PER_REQUEST {
        return Err(refused("Nombre d'événements invalide."));
    }
    let (key, hit) = payload.read();
    if hit.e.is_empty() {
        return Err(refused("Corps de requête illisible."));
    }
    let unread = (sent - hit.e.len()) as u64;
    if refuses_tracking(headers) {
        return Ok(());
    }
    let Some(browser) = Browser::from_request(headers, peer, state.config.trusted_proxies) else {
        metrics::reject(Rejection::Robot, 1);
        return Ok(());
    };
    let Some(project) = state.projects.by_key(&state.pool, &key).await? else {
        metrics::reject(Rejection::UnknownProject, 1);
        return Ok(());
    };
    if browser.excluded_from(&project) {
        metrics::reject(Rejection::Excluded, 1);
        return Ok(());
    }
    if unread > 0 {
        metrics::reject(Rejection::InvalidEvent, unread);
    }
    write_live(state, project, browser, hit).await
}

/// Normalise les événements d'un envoi du navigateur et les met en file, tous ou aucun.
async fn write_live(
    state: &AppState,
    project: Arc<Project>,
    browser: Browser<'_>,
    hit: LiveHit,
) -> Result<(), AppError> {
    let now = Utc::now();
    let count = hit.e.len() as u64;
    // Sel du jour introuvable (base arrêtée avant que ce serveur ne l'ait lu) : l'envoi est perdu, et
    // compté.
    let identify = async |distinct: Option<&str>, site: &str| {
        normalize::identify(&state.salts, &state.pool, &project, &browser, distinct, site, now)
            .await
            .inspect_err(|_| metrics::lose(metrics::Loss::WriteError, count))
    };
    let mut site = hit.e.first().map_or_else(String::new, |event| normalize::site(&project, &event.u));
    let identity = identify(hit.d.as_deref(), &site).await?;
    let (groups, group_traits) = normalize::groups(&project, hit.g, hit.gs);
    let mut ctx = VisitorContext {
        groups,
        group_traits,
        lang: normalize::language(&project, hit.l.as_deref()),
        screen_w: normalize::screen_width(&project, hit.sw),
        place: browser.place(&project, &state.geoip),
        project: project.clone(),
        visitor: identity.visitor,
        fallbacks: identity.fallbacks,
        identified: identity.distinct.is_some(),
        user: identity.distinct.as_ref().is_some_and(|(_, user)| *user),
        change: identity.distinct.as_ref().map_or_else(Change::default, |_| person_change(hit.tr, hit.to, hit.tu)),
        before: before(identity.distinct.as_ref(), hit.pd.as_deref()),
        distinct: identity.distinct.map(|(d, _)| d),
        agent: browser.agent,
    };
    let mut events = Vec::with_capacity(hit.e.len());
    for raw in hit.e {
        // Un envoi peut mêler les domaines d'un site sans bandeau : il ne doit pas les relier.
        let here = normalize::site(&project, &raw.u);
        if here != site {
            site = here;
            let other = identify(None, &site).await?;
            (ctx.visitor, ctx.fallbacks) = (other.visitor, other.fallbacks);
        }
        let delay = raw.o.unwrap_or(0).min(MAX_CLIENT_DELAY_MS);
        let ts = now - chrono::Duration::milliseconds(delay as i64);
        match build_event(&ctx, ts, raw) {
            Some(event) => {
                events.push(event);
                // Ce que l'envoi change à la personne vient avant ses événements, une fois : le deuxième ne défait pas ce
                // que le premier a changé.
                ctx.change = Change::default();
                ctx.group_traits = GroupTraits::new();
            }
            None => metrics::reject(Rejection::InvalidEvent, 1),
        }
    }
    state.writer.send(events)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Base saturée ou coupée : un projet connu reste mesuré, même après sa minute ; un inconnu, une
    /// absence ou un projet modifié entre-temps rendent l'erreur.
    #[test]
    fn a_known_project_outlives_a_database_outage() {
        let map = RwLock::new(HashMap::new());
        let generation = AtomicU64::new(0);
        let outage = || Err(AppError::Internal("base coupée".into()));
        let project = Arc::new(Project {
            id: 7,
            tz: chrono_tz::UTC,
            domains: vec![],
            recording: RecordingSettings::from_settings(&serde_json::json!({})),
            excluded: vec![],
            exempt: false,
        });
        assert!(settle(&map, (&generation, 0), "connu", outage()).is_err(), "jamais lu");
        assert_eq!(settle(&map, (&generation, 0), "connu", Ok(Some(project))).unwrap().unwrap().id, 7);
        let old = Instant::now().checked_sub(PROJECT_TTL * 2);
        if let Some(old) = old {
            map.write().unwrap().get_mut("connu").unwrap().0 = old;
            assert!(cached(&map, &"connu").is_none(), "échu");
        }
        assert_eq!(settle(&map, (&generation, 0), "connu", outage()).unwrap().unwrap().id, 7);
        assert!(cached(&map, &"connu").is_some(), "gardé une minute de plus : pas d'attente à chaque envoi");
        assert!(settle(&map, (&generation, 0), "absent", Ok(None)).unwrap().is_none());
        assert!(settle(&map, (&generation, 0), "absent", outage()).is_err());
        // `invalidate` a vidé le cache pendant la lecture.
        generation.store(1, Ordering::Release);
        map.write().unwrap().clear();
        assert!(settle(&map, (&generation, 0), "connu", outage()).is_err());
    }

    /// Une clé de forme impossible n'est ni cherchée ni gardée.
    #[test]
    fn keys_have_a_bounded_shape() {
        assert!(plausible_key("0123456789abcdef01234567"));
        assert!(plausible_key("cle_de-demo"));
        assert!(!plausible_key(""));
        assert!(!plausible_key(&"a".repeat(65)));
        assert!(!plausible_key("clé"));
        assert!(!plausible_key("a b"));
    }

    fn headers(xff: &[&str]) -> HeaderMap {
        let mut h = HeaderMap::new();
        for v in xff {
            h.append("x-forwarded-for", HeaderValue::from_str(v).unwrap());
        }
        h
    }

    #[test]
    fn client_ip_respects_trusted_proxies() {
        let peer: SocketAddr = "10.0.0.1:5000".parse().unwrap();
        let spoofed = headers(&["6.6.6.6, 203.0.113.7"]);
        assert_eq!(client_ip(&spoofed, peer, 0), peer.ip(), "sans mandataire, l'en-tête est ignoré");
        assert_eq!(client_ip(&spoofed, peer, 1).to_string(), "203.0.113.7", "l'adresse falsifiée à gauche est ignorée");
        assert_eq!(client_ip(&headers(&["6.6.6.6", "203.0.113.7, 10.0.0.9"]), peer, 2).to_string(), "203.0.113.7");
        assert_eq!(client_ip(&headers(&[]), peer, 1), peer.ip());
        assert_eq!(client_ip(&headers(&["n'importe quoi"]), peer, 1), peer.ip());
    }

    #[test]
    fn canonical_ids_drop_the_user_prefix() {
        assert_eq!(canonical("u:42"), ("42".to_string(), true));
        assert_eq!(canonical("123e4567-e89b"), ("123e4567-e89b".to_string(), false));
        assert_eq!(canonical("u:"), ("u:".to_string(), false));
        assert_eq!(
            stable_visitor(1, &canonical("u:42").0),
            stable_visitor(1, "42"),
            "avec ou sans préfixe : une personne"
        );
        // Un navigateur choisit son identifiant : il ne prend pas le numéro d'un visiteur sans nom d'un import.
        assert_ne!(stable_visitor(1, "import:v1"), import_visitor(1, "v1"));
    }

    /// Ce que le site a mis dans un envoi et qui ne se lit pas ne perd que lui-même.
    #[test]
    fn an_unreadable_part_does_not_lose_the_rest() {
        let deep = format!("{}1{}", "[".repeat(300), "]".repeat(300));
        let body = format!(
            r#"{{"k":"cle","d":"u:42","tr":{{"offre":"pro"}},"to":{{"nom":"\ud83d"}},"inconnu":{deep},"e":[
                {{"u":"https://demo.test/a"}},
                {{"t":"event","n":"Coup\ud83d","u":"https://demo.test/a"}},
                {{"t":"event","n":"Profond","u":"https://demo.test/a","p":{{"arbre":{deep}}}}},
                {{"t":"event","n":"Sans adresse"}},
                {{"t":"event","n":"Suite \ud83d\ude00","u":"https://demo.test/a"}}]}}"#
        );
        let payload: Payload<'_> = serde_json::from_str(&body).unwrap();
        assert_eq!(payload.e.len(), 5);
        let (key, hit) = payload.read();
        assert_eq!((key.as_str(), hit.d.as_deref()), ("cle", Some("u:42")));
        assert_eq!((hit.tr, hit.to), (Some(serde_json::json!({ "offre": "pro" })), None));
        let names: Vec<_> = hit.e.iter().map(|event| event.n.as_deref()).collect();
        assert_eq!(names, [None, Some("Suite \u{1f600}")]);
    }

    /// Le plus grand nombre s'écrit en base, et s'en relit.
    #[test]
    fn extreme_numbers_read_back() {
        for number in [f64::MAX, f64::MIN, f64::MIN_POSITIVE, 5e-324, 0.1 + 0.2] {
            // PostgreSQL rend un `numeric` en chiffres, sans exposant.
            let digits = format!("{number}");
            assert_eq!(serde_json::from_str::<serde_json::Value>(&digits).unwrap().as_f64(), Some(number));
        }
    }

    #[test]
    fn stable_ids() {
        assert_eq!(stable_id(Some("u:42")).as_deref(), Some("u:42"), "utilisateur connecté à identifiant court");
        assert_eq!(stable_id(Some(" 123e4567-e89b ")).as_deref(), Some("123e4567-e89b"));
        for bad in
            [None, Some(""), Some("u:"), Some("court"), Some("1234567"), Some("u:203.0.113.7"), Some("2001:db8::1")]
        {
            assert_eq!(stable_id(bad), None, "{bad:?}");
        }
    }
}
