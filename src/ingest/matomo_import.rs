//! Import de visites closes depuis un export NDJSON de la base Matomo.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, Read};

use chrono::{DateTime, Utc};
use deadpool_postgres::{Client, Pool};
use serde::Deserialize;

use super::matomo::{self, Fields};
use super::{Project, clip};
use crate::store::pg::write;
use crate::store::{EventRow, EventStore, NewSession, PAGEVIEW, PreparedBatch, SessionDelta, bridge_name, with_title};
use crate::{db, error::AppError, ids, maint, referrer};

const MAX_LINE: u64 = 4 << 20;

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

pub async fn run(pool: &Pool, owner: &Pool, project_id: i64) -> Result<(), String> {
    let mut db = pool.get().await.map_err(|e| e.to_string())?;
    let row = db
        .query_opt(
            "SELECT matomo_site_id, timezone, domains FROM projects WHERE id = $1 AND archived_at IS NULL",
            &[&project_id],
        )
        .await
        .map_err(|e| e.to_string())?
        .ok_or("projet inconnu")?;
    let site_id = row.get::<_, Option<i32>>(0).ok_or("associer d’abord le site Matomo au projet")?;
    let timezone: String = row.get(1);
    let project = Project {
        id: project_id,
        tz: timezone.parse().map_err(|_| "fuseau horaire du projet invalide")?,
        domains: row.get(2),
        recording: Default::default(),
    };
    if project.domains.is_empty() {
        return Err("renseigner les domaines autorisés du projet avant l’import".into());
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
        save(&mut db, owner, &project, visit, &mut months, &mut totals)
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

async fn save(
    db: &mut Client,
    owner: &Pool,
    project: &Project,
    visit: Visit,
    months: &mut HashSet<chrono::NaiveDate>,
    totals: &mut Totals,
) -> Result<(), AppError> {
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
    let Some(entry) = entry else {
        totals.skipped += 1;
        totals.skipped_hits += visit.expected;
        return Ok(());
    };
    hits.sort_by_key(|(time, _, _)| *time);
    for month in std::iter::once(visit.first)
        .chain(hits.iter().map(|(time, _, _)| *time))
        .map(|time| db::month_of(time.date_naive()))
    {
        if months.insert(month) {
            maint::ensure_partitions(&mut owner.get().await?, month).await?;
        }
    }

    let tx = db.transaction().await?;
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

    let day = visit.first.with_timezone(&project.tz).date_naive();
    if crate::archive::sealed_days(&tx, project.id, vec![day]).await?.contains(&day) {
        totals.skipped += 1;
        totals.skipped_hits += visit.expected;
        return Ok(());
    }
    let session_id = -ids::hash_to_id(&[b"matomo-visit", &visit.site.to_be_bytes(), &visit.id.to_be_bytes()]);
    let visit_id = visit.id.to_string();
    // Un visiteur historique reste anonyme. Le même identifiant ne relie jamais deux jours.
    let visitor_id = ids::hash_to_id(&[
        b"matomo-visitor",
        &project.id.to_be_bytes(),
        day.to_string().as_bytes(),
        visit.visitor.as_deref().filter(|id| !id.is_empty()).unwrap_or(&visit_id).as_bytes(),
    ]);
    let mut acq = referrer::classify(&entry, visit.referrer.as_deref());
    if visit.referrer_type == Some(6) {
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
        let name = match hit.n {
            None => PAGEVIEW.to_string(),
            Some(name) => {
                let name = clip(&name, 100);
                bridge_name(&name, hit.p.as_ref()).map_or(name, str::to_string)
            }
        };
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
            name,
            actor_id: visitor_id,
            distinct_id: None,
            session_id: Some(session_id),
            host: clip(&url.host, 255),
            path,
            props: with_title(hit.p, hit.ti.map(|title| clip(&title, 300))),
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
        lang: visit.language.map(|value| clip(&value, 16)),
        screen_w: None,
        country: visit.country.map(|value| clip(&value, 2)),
    };
    write::insert_sessions(&tx, &[&session]).await?;
    EventStore::default().persist(&tx, &PreparedBatch { events }).await?;
    let pageviews = counts.pageviews;
    tx.commit().await?;
    totals.visits += 1;
    totals.pageviews += pageviews as usize;
    totals.hits += count as usize;
    totals.skipped_hits += visit.expected - count as usize;
    Ok(())
}
