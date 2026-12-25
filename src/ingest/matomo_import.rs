//! Import de visites closes depuis un export NDJSON de la base Matomo.
//!
//! Rejouable : une visite déjà importée est reconnue par `matomo_imported_visits` (garde gardée
//! même avec les uuid déterministes, car les événements migrés par 0009 portent l'uuid de
//! l'ancienne séquence), et une journée archivée reste scellée. Un mois sans partition est
//! demandé à la tâche « partitions », que l'import attend.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Read};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::{Client, Pool};
use serde::Deserialize;

use super::matomo::{self, Fields};
use super::{Project, clip, normalize};
use crate::geoip::Place;
use crate::jobs::retention::sealed_days;
use crate::store::pg::{partitions, write};
use crate::store::{EventRow, EventStore, NewSession, PreparedBatch, SessionDelta};
use crate::{db, error::AppError, ids, referrer};

const MAX_LINE: u64 = 4 << 20;
/// Attente des partitions demandées : la tâche regarde les demandes toutes les dix secondes.
const PARTITION_WAIT: Duration = Duration::from_secs(300);
/// Essais d'une visite dont un mois disparaît (supprimé entre-temps, ou en cours de suppression)
/// entre l'attente et l'écriture : chaque essai redemande le mois.
const WRITE_ATTEMPTS: usize = 3;

#[derive(Deserialize)]
struct Visit {
    site: i32,
    id: i64,
    visitor: Option<String>,
    first: DateTime<Utc>,
    last: DateTime<Utc>,
    entry: Option<String>,
    referrer: Option<String>,
    referrer_type: Option<u8>,
    campaign: Option<String>,
    device: Option<u8>,
    browser: Option<String>,
    os: Option<String>,
    language: Option<String>,
    country: Option<String>,
    expected: usize,
    hits: Vec<Hit>,
}

#[derive(Deserialize)]
struct Hit {
    time: DateTime<Utc>,
    #[serde(flatten)]
    fields: HashMap<String, Option<String>>,
}

#[derive(Default)]
struct Totals {
    visits: usize,
    existing: usize,
    skipped: usize,
    pageviews: usize,
    hits: usize,
    skipped_hits: usize,
}

pub async fn run(pool: &Pool, project_id: i64) -> Result<(), String> {
    let mut db = pool.get().await.map_err(|e| e.to_string())?;
    let row = db
        .query_opt(
            "SELECT matomo_site_id, timezone, domains, exempt_mode FROM projects
              WHERE id = $1 AND archived_at IS NULL",
            &[&project_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .ok_or("projet inconnu")?;
    let site_id = row.get::<_, Option<i32>>(0).ok_or("associer d’abord le site Matomo au projet")?;
    let timezone: String = row.get(1);
    let mut project = Project {
        id: project_id,
        tz: timezone.parse().map_err(|_| "fuseau horaire du projet invalide")?,
        domains: row.get(2),
        recording: Default::default(),
        excluded: Vec::new(),
        exempt: row.get(3),
    };
    if project.domains.is_empty() {
        return Err("renseigner les domaines autorisés du projet avant l’import".into());
    }
    if project.exempt {
        println!(
            "Site mesuré sans bandeau : campagnes, pays, titres et propriétés des actions ne sont pas repris. Pour \
             les garder, quittez d’abord ce mode dans les réglages du site : une visite déjà importée ne se relit pas."
        );
    }

    let mut input = io::stdin().lock();
    let mut line = String::new();
    let mut months = HashSet::new();
    let mut totals = Totals::default();
    for number in 1.. {
        line.clear();
        let read = (&mut input).take(MAX_LINE + 1).read_line(&mut line).map_err(|e| format!("ligne {number} : {e}"))?;
        if read == 0 {
            break;
        }
        if read as u64 > MAX_LINE {
            return Err(format!("ligne {number} : visite trop volumineuse (4 Mio par ligne)"));
        }
        if line.trim().is_empty() {
            continue;
        }
        let visit: Visit = serde_json::from_str(&line)
            .map_err(|e| format!("ligne {number}, colonne {} : export NDJSON invalide", e.column()))?;
        if visit.site != site_id
            || visit.id <= 0
            || visit.first > visit.last
            || visit.last > Utc::now()
            || visit.expected != visit.hits.len()
        {
            return Err(format!("ligne {number} : site, dates ou nombre d’actions incohérents"));
        }
        save(&mut db, &mut project, visit, &mut months, &mut totals)
            .await
            .map_err(|e| format!("ligne {number} : {e}"))?;
    }
    println!(
        "Visites importées : {}, déjà présentes : {}, ignorées : {}",
        totals.visits, totals.existing, totals.skipped
    );
    println!(
        "Pages vues : {}, actions importées : {}, actions ignorées : {}",
        totals.pageviews, totals.hits, totals.skipped_hits
    );
    Ok(())
}

/// Attend que les mois demandés aient leurs partitions. Un message dit une fois ce qu'on attend.
async fn wait_for_months(db: &Client, months: &[NaiveDate], known: &mut HashSet<NaiveDate>) -> Result<(), AppError> {
    let wanted: Vec<NaiveDate> = months.iter().copied().filter(|m| !known.contains(m)).collect();
    if wanted.is_empty() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let mut said = false;
    loop {
        let missing = partitions::missing(&***db, &wanted).await?;
        if missing.is_empty() {
            known.extend(wanted);
            return Ok(());
        }
        let list: Vec<String> = missing.iter().map(|m| m.format("%Y-%m").to_string()).collect();
        if started.elapsed() > PARTITION_WAIT {
            return Err(AppError::Internal(format!(
                "partitions toujours absentes pour {} après {} s : la tâche « partitions » ne les a pas créées \
                 (serveur de rôle worker arrêté, ou en erreur : voir job_state.last_error). Lancez « synalyse \
                 jobs run partitions » (connexion propriétaire), puis relancez l'import : les visites déjà \
                 importées sont reconnues",
                list.join(", "),
                PARTITION_WAIT.as_secs()
            )));
        }
        partitions::request(&***db, &missing).await?;
        if !said {
            eprintln!("Partitions demandées pour {}, en attente de la tâche « partitions »…", list.join(", "));
            said = true;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn save(
    db: &mut Client,
    project: &mut Project,
    visit: Visit,
    months: &mut HashSet<NaiveDate>,
    totals: &mut Totals,
) -> Result<(), AppError> {
    // Visite déjà importée ou journée archivée : rien à écrire, aucune partition à attendre.
    // Les mêmes vérifications sont refaites sous verrou dans la transaction d'écriture. Le mode du
    // site est relu : un historique est long à reprendre, et un réglage changé en route s'applique.
    let day = visit.first.with_timezone(&project.tz).date_naive();
    let known = db
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM matomo_imported_visits
                             WHERE project_id = $1 AND matomo_site_id = $2 AND visit_id = $3),
                    EXISTS (SELECT 1 FROM audience_archive_days WHERE project_id = $1 AND day = $4),
                    (SELECT exempt_mode FROM projects WHERE id = $1 AND archived_at IS NULL)",
            &[&project.id, &visit.site, &visit.id, &day],
        )
        .await?;
    project.exempt = known.get::<_, Option<bool>>(2).ok_or_else(|| AppError::bad("le site a été supprimé."))?;
    if known.get::<_, bool>(0) {
        totals.existing += 1;
        return Ok(());
    }
    if known.get::<_, bool>(1) {
        totals.skipped += 1;
        totals.skipped_hits += visit.expected;
        return Ok(());
    }
    let parse_local_url = |raw: &str| referrer::parse_url(raw).filter(|url| project.accepts_host(&url.host));
    let mut hits = Vec::new();
    let mut entry = visit.entry.as_deref().and_then(parse_local_url);
    for hit in visit.hits {
        let fields: Fields<'_> = hit
            .fields
            .iter()
            .filter_map(|(k, v)| Some((Cow::Borrowed(k.as_str()), Cow::Borrowed(v.as_deref()?))))
            .collect();
        let Some(raw) = matomo::event(&fields) else { continue };
        // Le préfixe « $ » est réservé aux événements système, comme pour le traceur.
        if raw.n.as_deref().is_some_and(|name| name.starts_with('$')) {
            continue;
        }
        let Some(url) = parse_local_url(&raw.u) else { continue };
        if hit.time < visit.first || hit.time > visit.last {
            continue;
        }
        if entry.is_none() {
            entry = Some(url.clone());
        }
        hits.push((hit.time, raw, url));
    }
    let Some(mut entry) = entry else {
        totals.skipped += 1;
        totals.skipped_hits += visit.expected;
        return Ok(());
    };
    hits.sort_by_key(|(time, _, _)| *time);
    let mut visit_months: Vec<NaiveDate> = std::iter::once(visit.first)
        .chain(hits.iter().map(|(time, _, _)| *time))
        .map(|time| db::month_of(time.date_naive()))
        .collect();
    visit_months.sort();
    visit_months.dedup();
    let session_id = -ids::hash_to_id(&[b"matomo-visit", &visit.site.to_be_bytes(), &visit.id.to_be_bytes()]);
    let visit_id = visit.id.to_string();
    // Un visiteur historique reste anonyme. Le même identifiant ne relie jamais deux jours, ni deux sites
    // web en mode sans bandeau : celui de la page d'entrée compte pour toute la visite.
    let visitor = visit.visitor.as_deref().filter(|id| !id.is_empty()).unwrap_or(&visit_id);
    let site = if project.exempt { project.site(&entry.host) } else { "" };
    let visitor_id = normalize::day_visitor(b"matomo-visitor", project.id, site, day, visitor);
    // En mode sans bandeau, ni campagne ni pays : mêmes règles qu'en direct.
    if project.exempt {
        entry.query.clear();
    }
    let mut acq = referrer::classify(&entry, visit.referrer.as_deref());
    if visit.referrer_type == Some(6) && !project.exempt {
        acq.channel = referrer::CHANNEL_CAMPAIGN;
        acq.utm_campaign = acq.utm_campaign.or_else(|| visit.campaign.as_deref().map(|name| clip(name, 200)));
    }
    let device: i16 = match visit.device {
        Some(0) => 1,
        Some(1 | 3 | 10) => 2,
        Some(2) => 3,
        _ => 0,
    };
    let browser = match visit.browser.as_deref() {
        Some("CH" | "CM" | "CI") => "Chrome",
        Some("FF" | "MF") => "Firefox",
        Some("SF" | "MFSA" | "SM") => "Safari",
        Some("PS" | "ED") => "Edge",
        Some("OP" | "OM") => "Opera",
        Some("SB") => "Samsung Internet",
        _ => "Autre",
    };
    let os = match visit.os.as_deref() {
        Some("WIN") => "Windows",
        Some("AND") => "Android",
        Some("IOS") => "iOS",
        Some("MAC") => "macOS",
        Some("LIN" | "UBT" | "DEB") => "Linux",
        Some("COS") => "ChromeOS",
        _ => "Autre",
    };
    let mut counts = SessionDelta::default();
    let mut events = Vec::with_capacity(hits.len());
    for (rank, (time, hit, url)) in hits.into_iter().enumerate() {
        let name = hit.n.map(|name| clip(&name, 100));
        let (name, kept) = normalize::written(project, name, hit.ti.as_deref(), hit.p, None);
        if kept.dropped {
            crate::metrics::reject(crate::metrics::Rejection::Properties, 1);
        }
        let path = clip(&url.path, 1024);
        counts.add(time, &name, &path);
        events.push(EventRow {
            project_id: project.id,
            ts: time,
            // Déterministe : la même action d'une même visite Matomo garde le même identifiant.
            uuid: ids::uuid_v8(&[
                b"matomo-hit",
                &project.id.to_be_bytes(),
                &visit.site.to_be_bytes(),
                &visit.id.to_be_bytes(),
                &(rank as u64).to_be_bytes(),
            ]),
            name: name.into(),
            actor_id: visitor_id,
            distinct_id: None,
            session_id: Some(session_id),
            host: clip(&url.host, 255).into(),
            path: path.into(),
            groups: Default::default(),
            props: kept.props.map(Cow::Owned),
        });
    }
    let count = counts.events;
    let session = NewSession {
        project_id: project.id,
        anchor_at: visit.first,
        id: session_id,
        actor_id: visitor_id,
        identified: false,
        started_at: visit.first,
        last_at: visit.last,
        pageviews: counts.pageviews,
        actions: counts.actions,
        events: count,
        entry_host: clip(&entry.host, 255),
        entry_path: clip(&entry.path, 1024),
        exit_path: counts.exit_path.clone().unwrap_or_else(|| clip(&entry.path, 1024)),
        exit_at: counts.exit_at,
        channel: acq.channel,
        referrer_host: acq.referrer_host,
        utm_source: acq.utm_source,
        utm_medium: acq.utm_medium,
        utm_campaign: acq.utm_campaign,
        device,
        browser: browser.into(),
        os: os.into(),
        lang: normalize::language(project, visit.language.as_deref()),
        screen_w: None,
        country: visit
            .country
            .filter(|_| !project.exempt)
            .and_then(|code| Place::new(&code, None, None))
            .map(|p| p.country),
        region: None,
        city: None,
    };
    let pageviews = counts.pageviews;
    for attempt in 1..=WRITE_ATTEMPTS {
        wait_for_months(db, &visit_months, months).await?;
        let tx = db.transaction().await?;
        // Verrous partagés des mois, puis nouvelle vérification : un mois ancien a pu être supprimé.
        let locked = partitions::try_lock_months_shared(&*tx, &visit_months).await?;
        if !locked || !partitions::missing(&*tx, &visit_months).await?.is_empty() {
            drop(tx);
            // Le mois sera redemandé et attendu.
            months.retain(|m| !visit_months.contains(m));
            if attempt == WRITE_ATTEMPTS {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        // Garde de l'idempotence, à conserver même quand l'import dédoublonnera par uuid : les
        // événements migrés par 0009 portent l'uuid de l'ancienne séquence, pas celui calculé ici.
        let claimed = tx
            .execute(
                "INSERT INTO matomo_imported_visits (project_id, matomo_site_id, visit_id) VALUES ($1, $2, $3)
                 ON CONFLICT DO NOTHING",
                &[&project.id, &visit.site, &visit.id],
            )
            .await?;
        if claimed == 0 {
            totals.existing += 1;
            return Ok(());
        }
        // Ce processus n'écrit que l'import : il peut attendre la fin d'une étape de conservation.
        let sealed = sealed_days(&tx, project.id, &[day], true).await?.unwrap_or_default();
        if sealed.contains(&day) {
            totals.skipped += 1;
            totals.skipped_hits += visit.expected;
            return Ok(());
        }
        write::insert_sessions(&tx, &[&session]).await?;
        EventStore::default().persist(&tx, &PreparedBatch { events }).await?;
        tx.commit().await?;
        totals.visits += 1;
        totals.pageviews += pageviews as usize;
        totals.hits += count as usize;
        totals.skipped_hits += visit.expected - count as usize;
        return Ok(());
    }
    Err(AppError::Internal(
        "un mois de la visite est supprimé ou en cours de suppression par la tâche « partitions » : relancez \
         l'import, les visites déjà importées sont reconnues"
            .into(),
    ))
}
