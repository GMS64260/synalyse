//! Pays, région et ville d'une visite, lus dans une base posée sur le serveur.
//!
//! Aucune base n'est livrée : l'exploitant installe la sienne (`synalyse geoip install`, voir
//! `docs/localisation.md`), au format MaxMind DB (DB-IP Lite, GeoLite2…). Sans elle, rien n'est cherché. Synalyse
//! n'interroge aucun service extérieur : l'adresse du visiteur ne quitte pas la mémoire du serveur, où elle est
//! oubliée après la recherche (`ingest::normalize::Browser`).
//!
//! Le fichier est projeté en mémoire, pas chargé : une base de villes pèse 120 Mo, et le système n'en garde que les
//! pages lues. [`install`] ne modifie jamais un fichier en place : il en pose un nouveau sous le même nom, que
//! [`Geoip::watch`] ouvre en quelques secondes, sans redémarrage.

use std::io::{Cursor, Read, Write};
use std::net::IpAddr;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use maxminddb::{Mmap, Reader, WithinOptions};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::ingest::clip;

/// Nom de la base dans `SYNALYSE_DATA_DIR`. `bin/backup` ne la copie pas : elle se télécharge de nouveau.
pub const FILE: &str = "geoip.mmdb";
/// Taille d'une base une fois décompressée, au plus. Celles des villes font 60 à 130 Mo.
const MAX_BYTES: u64 = 1 << 30;
/// Attente entre deux regards sur le fichier.
const LOOK: Duration = Duration::from_secs(5);
/// Réseaux lus à l'installation pour y trouver un pays.
const PROBED: usize = 10_000;
/// Longueur d'un nom de région ou de ville.
const MAX_NAME_CHARS: usize = 120;

/// Lieu d'une visite. La région et la ville ne vont jamais sans le pays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Code à deux lettres, en capitales (ISO 3166-1).
    pub country: String,
    pub region: Option<String>,
    pub city: Option<String>,
}

impl Place {
    /// None sans un code de pays. « ZZ » et « XX » disent un pays inconnu.
    pub fn new(country: &str, region: Option<&str>, city: Option<&str>) -> Option<Self> {
        let country = country.trim().to_ascii_uppercase();
        let known = country.len() == 2 && country.bytes().all(|b| b.is_ascii_uppercase());
        let name = |text: Option<&str>| text.map(|text| clip(text, MAX_NAME_CHARS)).filter(|text| !text.is_empty());
        (known && country != "ZZ" && country != "XX").then(|| Self { country, region: name(region), city: name(city) })
    }
}

/// Ce que Synalyse lit d'une adresse dans la base.
#[derive(Deserialize)]
struct Record<'a> {
    #[serde(borrow)]
    country: Option<Country<'a>>,
    #[serde(borrow)]
    subdivisions: Option<Vec<Area<'a>>>,
    #[serde(borrow)]
    city: Option<Area<'a>>,
}

#[derive(Deserialize)]
struct Country<'a> {
    iso_code: Option<&'a str>,
}

#[derive(Deserialize)]
struct Area<'a> {
    #[serde(borrow)]
    names: Option<Names<'a>>,
}

#[derive(Deserialize)]
struct Names<'a> {
    fr: Option<&'a str>,
    en: Option<&'a str>,
}

impl<'a> Area<'a> {
    /// En français s'il est donné : DB-IP Lite ne nomme les villes qu'en anglais.
    fn name(&self) -> Option<&'a str> {
        self.names.as_ref().and_then(|names| names.fr.or(names.en))
    }
}

impl Record<'_> {
    fn place(&self) -> Option<Place> {
        // La première subdivision est la plus grande : la région, avant le département.
        let country = self.country.as_ref()?.iso_code?;
        let region = self.subdivisions.as_ref().and_then(|areas| areas.first()).and_then(Area::name);
        Place::new(
            country,
            region.map(|name| region_name(country, name)),
            self.city.as_ref().and_then(Area::name).map(town),
        )
    }
}

/// Le nom d'une région, toujours le même : DB-IP Lite en donne plusieurs à une seule région, selon le réseau, et ses visites se
/// partageraient entre deux lignes. Celles de France sont dites en français ; celles d'ailleurs restent telles quelles, hors
/// les doublons d'Allemagne et d'Autriche.
fn region_name<'a>(country: &str, name: &'a str) -> &'a str {
    match (country, name) {
        ("FR", "New Aquitaine") => "Nouvelle-Aquitaine",
        ("FR", "Rhône-Alpes") => "Auvergne-Rhône-Alpes",
        ("FR", "Provence") => "Provence-Alpes-Côte d'Azur",
        ("FR", "Bourgogne") => "Bourgogne-Franche-Comté",
        ("FR", "Brittany") => "Bretagne",
        ("FR", "Normandy") => "Normandie",
        ("FR", "Corsica") => "Corse",
        ("DE", "Baden-Wurttemberg") => "Baden-Württemberg",
        ("DE", "State of Berlin") => "Berlin",
        ("DE", "City state Bremen") => "Bremen",
        ("AT", "State of Vienna") => "Vienna",
        ("AT", "State of Salzburg") => "Salzburg",
        _ => name,
    }
}

/// Une ville sans son quartier ni son arrondissement, que DB-IP Lite ajoute au nom des plus grandes : « Berlin (Mitte) »,
/// « Paris 15 Vaugirard », « Marseille 06 ». Une adresse IP ne dit pas si juste, et c'est plus que Synalyse n'en garde.
fn town(name: &str) -> &str {
    // Une autre ville que Francfort-sur-le-Main, que rien d'autre ne distingue.
    if name.starts_with("Frankfurt (Oder)") {
        return "Frankfurt (Oder)";
    }
    let name = name.split_once(" (").map_or(name, |(town, _)| town);
    let split = ["Paris", "Lyon", "Marseille"].into_iter().find(|town| {
        let district = name.strip_prefix(town).and_then(|rest| rest.strip_prefix(' '));
        district.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
    });
    split.unwrap_or(name)
}

/// Qui a fait la base : sa licence demande de le dire là où ses lieux sont montrés.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// Son type, tel qu'elle le donne : « DBIP-City-Lite », « GeoLite2-City »…
    pub kind: String,
    pub built_at: DateTime<Utc>,
}

impl Source {
    /// Nom et adresse de l'éditeur, s'il est connu.
    pub fn publisher(&self) -> Option<(&'static str, &'static str)> {
        let kind = self.kind.to_ascii_lowercase();
        if kind.starts_with("dbip") {
            Some(("DB-IP", "https://db-ip.com"))
        } else if kind.starts_with("geolite2") || kind.starts_with("geoip2") {
            Some(("MaxMind", "https://www.maxmind.com"))
        } else {
            None
        }
    }
}

/// Ce que l'interface dit de la base sous une liste de lieux.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = GeoipCredit)]
pub struct Credit {
    /// Éditeur de la base, ou à défaut le type qu'elle se donne.
    name: String,
    /// Site de l'éditeur : la licence de DB-IP Lite demande un lien, celle de GeoLite2 une mention.
    url: Option<&'static str>,
}

/// La base en une ligne, pour l'exploitant.
pub fn describe(source: &Source) -> String {
    let publisher = source.publisher().map_or(String::new(), |(name, url)| format!(" ({name}, {url})"));
    format!("{}{publisher}, construite le {}", source.kind, source.built_at.format("%Y-%m-%d"))
}

/// Une base ouverte.
struct Base {
    reader: Reader<Mmap>,
    source: Source,
}

impl Base {
    fn open(path: &Path) -> Result<Self, String> {
        // SAFETY: tronqué pendant qu'il est ouvert, ce fichier tuerait le serveur (SIGBUS). Synalyse ne le modifie jamais :
        // `install` en écrit un autre, puis le met à sa place d'un seul geste, et celui-ci garde son contenu tant qu'il est
        // ouvert. Contre un autre programme, il est posé en lecture seule, et la documentation dit de ne pas l'écrire à la main.
        let reader = unsafe { Reader::open_mmap(path) }.map_err(|e| format!("base de localisation illisible : {e}"))?;
        let metadata = reader.metadata();
        let built = i64::try_from(metadata.build_epoch).ok().and_then(|at| DateTime::from_timestamp(at, 0));
        let source =
            Source { kind: clip(&metadata.database_type, 60), built_at: built.unwrap_or(DateTime::UNIX_EPOCH) };
        Ok(Self { reader, source })
    }

    fn place(&self, ip: IpAddr) -> Option<Place> {
        self.reader.lookup(ip.to_canonical()).ok()?.decode::<Record<'_>>().ok()??.place()
    }

    /// Vérifie toute la base, et qu'elle sait nommer un pays.
    fn check(&self) -> Result<(), String> {
        self.reader.verify().map_err(|e| format!("base de localisation abîmée : {e}"))?;
        let networks = self.reader.networks(WithinOptions::default()).map_err(|e| e.to_string())?;
        let named = networks
            .take(PROBED)
            .filter_map(Result::ok)
            .any(|found| found.decode::<Record<'_>>().ok().flatten().is_some_and(|record| record.place().is_some()));
        if named {
            Ok(())
        } else {
            Err(format!("la base « {} » ne donne pas de pays sous « country.iso_code »", self.source.kind))
        }
    }
}

/// De quoi reconnaître qu'un autre fichier a pris la place du précédent.
type Mark = (u64, u64, i64, u64);

fn mark(path: &Path) -> Option<Mark> {
    std::fs::metadata(path).ok().map(|m| (m.dev(), m.ino(), m.mtime(), m.len()))
}

/// La base du serveur, relue quand elle change.
pub struct Geoip {
    path: PathBuf,
    current: RwLock<Option<Arc<Base>>>,
    /// Fichier vu au dernier regard, ouvert ou non.
    seen: Mutex<Option<Mark>>,
}

impl Geoip {
    /// Pour un serveur : une base illisible n'empêche pas de démarrer.
    pub fn open(data_dir: &Path) -> Self {
        let geoip = Self { path: data_dir.join(FILE), current: RwLock::default(), seen: Mutex::default() };
        geoip.refresh();
        geoip
    }

    /// Pour une commande : dit pourquoi une base ne s'ouvre pas. None s'il n'y en a pas.
    pub fn read(data_dir: &Path) -> Result<Option<Self>, String> {
        let path = data_dir.join(FILE);
        if !path.try_exists().map_err(|e| format!("{} : {e}", path.display()))? {
            return Ok(None);
        }
        let current = RwLock::new(Some(Arc::new(Base::open(&path)?)));
        Ok(Some(Self { path, current, seen: Mutex::default() }))
    }

    fn base(&self) -> Option<Arc<Base>> {
        self.current.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Lieu d'une adresse ; None sans base, ou si la base ne la connaît pas (réseau privé par exemple).
    pub fn place(&self, ip: IpAddr) -> Option<Place> {
        self.base()?.place(ip)
    }

    pub fn source(&self) -> Option<Source> {
        self.base().map(|base| base.source.clone())
    }

    pub fn credit(&self) -> Option<Credit> {
        let source = self.source()?;
        Some(match source.publisher() {
            Some((name, url)) => Credit { name: name.into(), url: Some(url) },
            None => Credit { name: source.kind, url: None },
        })
    }

    /// Ouvre la base si le fichier a changé. Une base illisible laisse en service celle d'avant.
    fn refresh(&self) {
        let found = mark(&self.path);
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if *seen == found {
            return;
        }
        *seen = found;
        let opened = match found.map(|_| Base::open(&self.path)) {
            None => None,
            Some(Ok(base)) => Some(Arc::new(base)),
            Some(Err(error)) => {
                tracing::warn!(%error, "localisation inchangée");
                return;
            }
        };
        match &opened {
            Some(base) => {
                tracing::info!(base = %base.source.kind, date = %base.source.built_at.date_naive(), "localisation des visites")
            }
            None => tracing::info!("base de localisation retirée"),
        }
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = opened;
    }

    /// Suit le fichier jusqu'au signal d'arrêt.
    pub async fn watch(self: Arc<Self>, mut stop: tokio::sync::watch::Receiver<bool>) {
        loop {
            tokio::select! {
                () = tokio::time::sleep(LOOK) => {}
                _ = stop.changed() => return,
            }
            let geoip = self.clone();
            _ = tokio::task::spawn_blocking(move || geoip.refresh()).await;
        }
    }
}

/// Fichier provisoire, effacé s'il n'a pas pris sa place.
struct Draft(PathBuf);

impl Drop for Draft {
    fn drop(&mut self) {
        _ = std::fs::remove_file(&self.0);
    }
}

/// Âge à partir duquel un fichier provisoire est celui d'une installation interrompue.
const ABANDONED: Duration = Duration::from_secs(3600);

/// Efface les fichiers provisoires d'installations interrompues : chacun a la taille d'une base.
fn sweep(data_dir: &Path) {
    let prefix = format!(".{FILE}.");
    for entry in std::fs::read_dir(data_dir).into_iter().flatten().flatten() {
        let old = || entry.metadata().ok()?.modified().ok()?.elapsed().ok().filter(|age| *age > ABANDONED);
        if entry.file_name().to_string_lossy().starts_with(&prefix) && old().is_some() {
            _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Vrai pour une archive tar, la forme sous laquelle MaxMind livre ses bases.
fn archived(path: &Path) -> bool {
    let mut start = [0u8; 262];
    let read = std::fs::File::open(path).and_then(|mut file| file.read_exact(&mut start));
    read.is_ok() && &start[257..] == b"ustar"
}

/// Installe la base lue sur `input`, compressée par gzip ou non, à la place de la précédente. Elle est vérifiée en
/// entier avant.
pub fn install(data_dir: &Path, mut input: impl Read) -> Result<Source, String> {
    let read = |e: std::io::Error| format!("lecture de la base : {e}");
    let written = |e: std::io::Error| format!("écriture dans {} : {e}", data_dir.display());
    let mut head = Vec::with_capacity(2);
    input.by_ref().take(2).read_to_end(&mut head).map_err(read)?;
    if head.is_empty() {
        return Err("rien reçu sur l'entrée standard : le téléchargement a-t-il échoué ?".into());
    }
    let packed = head == [0x1f, 0x8b];
    let whole = Cursor::new(head).chain(input);
    let mut source: Box<dyn Read + '_> =
        if packed { Box::new(flate2::read::MultiGzDecoder::new(whole)) } else { Box::new(whole) };

    std::fs::create_dir_all(data_dir).map_err(written)?;
    sweep(data_dir);
    let draft = Draft(data_dir.join(format!(".{FILE}.{}", std::process::id())));
    _ = std::fs::remove_file(&draft.0);
    let mut file =
        std::fs::OpenOptions::new().write(true).create_new(true).mode(0o444).open(&draft.0).map_err(written)?;
    let mut buffer = vec![0u8; 1 << 16];
    let mut size = 0u64;
    loop {
        let count = source.read(&mut buffer).map_err(read)?;
        if count == 0 {
            break;
        }
        size += count as u64;
        if size > MAX_BYTES {
            return Err("base de plus de 1 Gio : ce n'est pas une base de pays ou de villes".into());
        }
        file.write_all(&buffer[..count]).map_err(written)?;
    }
    file.sync_all().map_err(written)?;
    drop(file);
    if archived(&draft.0) {
        return Err(
            "c'est une archive tar : extrayez-en le fichier .mmdb, puis envoyez-le (docs/localisation.md)".into()
        );
    }
    let base = Base::open(&draft.0)?;
    base.check()?;
    std::fs::rename(&draft.0, data_dir.join(FILE)).map_err(written)?;
    std::fs::File::open(data_dir).and_then(|dir| dir.sync_all()).map_err(written)?;
    Ok(base.source)
}

/// Retire la base ; faux s'il n'y en avait pas. Les lieux des visites déjà reçues restent.
pub fn remove(data_dir: &Path) -> Result<bool, String> {
    match std::fs::remove_file(data_dir.join(FILE)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{} : {e}", data_dir.join(FILE).display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_needs_a_country() {
        let place = Place::new(" fr", Some("Nouvelle-Aquitaine"), Some(" Pau\n")).unwrap();
        assert_eq!((place.country.as_str(), place.city.as_deref()), ("FR", Some("Pau")));
        assert_eq!(Place::new("FR", Some(" "), None).unwrap().region, None);
        for unknown in ["", "F", "FRA", "xx", "ZZ", "É", "1A"] {
            assert_eq!(Place::new(unknown, Some("Région"), Some("Ville")), None, "{unknown}");
        }
    }

    #[test]
    fn a_town_loses_its_district() {
        for (given, kept) in [
            ("Pau", "Pau"),
            ("Paris 15 Vaugirard", "Paris"),
            ("Marseille 06", "Marseille"),
            ("Lyon (9th arrondissement of Lyon)", "Lyon"),
            ("Berlin (Mitte)", "Berlin"),
            ("Marseille-en-Beauvaisis", "Marseille-en-Beauvaisis"),
            ("Lyons", "Lyons"),
            ("Villeneuve-sur-Lot", "Villeneuve-sur-Lot"),
            ("Frankfurt (Oder)", "Frankfurt (Oder)"),
            ("Frankfurt am Main (Innenstadt)", "Frankfurt am Main"),
        ] {
            assert_eq!(town(given), kept);
        }
    }

    #[test]
    fn a_region_has_one_name() {
        for (country, given, kept) in [
            ("FR", "New Aquitaine", "Nouvelle-Aquitaine"),
            ("FR", "Nouvelle-Aquitaine", "Nouvelle-Aquitaine"),
            ("DE", "Baden-Wurttemberg", "Baden-Württemberg"),
            ("BE", "Provence", "Provence"),
        ] {
            assert_eq!(region_name(country, given), kept);
        }
    }

    #[test]
    fn a_publisher_is_named_after_its_base() {
        let publisher =
            |kind: &str| Source { kind: kind.into(), built_at: DateTime::UNIX_EPOCH }.publisher().map(|(name, _)| name);
        assert_eq!(publisher("DBIP-City-Lite"), Some("DB-IP"));
        assert_eq!(publisher("GeoLite2-Country"), Some("MaxMind"));
        assert_eq!(publisher("Maison"), None);
    }

    /// Un envoi qui n'est pas une base ne laisse ni base, ni fichier provisoire.
    #[test]
    fn a_wrong_file_is_refused_whole() {
        let dir = std::env::temp_dir().join(format!("synalyse-geoip-{}", crate::ids::random_id()));
        for (sent, why) in [(&b""[..], "rien reçu"), (b"<html>404</html>", "illisible"), (&[0x1f, 0x8b, 0], "lecture")]
        {
            let said = install(&dir, sent).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
        assert!(Geoip::read(&dir).unwrap().is_none());
        let mut tar = vec![0u8; 1024];
        tar[257..262].copy_from_slice(b"ustar");
        assert!(install(&dir, &tar[..]).unwrap_err().contains("archive tar"));
        let left = dir.join(format!(".{FILE}.1"));
        let file = std::fs::File::create(&left).unwrap();
        install(&dir, &b"autre"[..]).unwrap_err();
        assert!(left.exists(), "une autre installation est peut-être en cours");
        file.set_modified(std::time::SystemTime::now() - ABANDONED * 2).unwrap();
        install(&dir, &b"autre"[..]).unwrap_err();
        assert_eq!(std::fs::read_dir(&dir).map_or(0, Iterator::count), 0, "fichier provisoire");
        assert_eq!(remove(&dir), Ok(false));
        _ = std::fs::remove_dir_all(&dir);
    }
}
