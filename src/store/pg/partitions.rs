//! Partitions mensuelles d'`events` et de `sessions` (architecture § 3.7).
//!
//! Le DDL ne passe que par la connexion propriétaire, depuis la tâche « partitions » et la
//! migration 0009 : création par une `CREATE TABLE` séparée, avec la contrainte des bornes, puis
//! `ATTACH PARTITION`, qui ne prend sur la table mère que SHARE UPDATE EXCLUSIVE ; suppression par
//! `DETACH PARTITION … CONCURRENTLY`, puis `DROP` de la table détachée. Jamais `CREATE TABLE …
//! PARTITION OF` ni `DROP` d'une partition rattachée, qui prennent ACCESS EXCLUSIVE sur la mère.
//!
//! Le rédacteur et les imports ne font que lire le catalogue : un mois absent est demandé dans
//! `partition_requests`, et la tâche le crée.
//!
//! Tous les noms sont qualifiés par `public` : le DDL ne dépend pas du `search_path` de la
//! connexion propriétaire (un schéma « $user » placé avant `public` y recevrait les tables).

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use deadpool_postgres::Client;
use tokio_postgres::GenericClient;

use crate::db::next_month;
use crate::error::AppError;
use crate::maint::DDL_LOCK_TIMEOUT;

/// Classe des verrous consultatifs d'un mois : partagés par les imports qui y écrivent, exclusif
/// pour la tâche qui le supprime.
const MONTH_LOCK: i32 = 0x5359_4E50;

/// ANALYZE automatique d'une partition après 1 000 lignes modifiées plus 0,2 % de ses lignes, au
/// lieu de 10 % : en fin de mois, au moins 1,4 h d'événements (0,2 % de 30 jours), environ 2 h à
/// 1 M d'événements par mois et 4 h à 0,3 M.
///
/// Les lectures visent surtout la tête de la série (aujourd'hui, hier). Aucun index ne commence
/// par `ts` ni par `anchor_at` : PostgreSQL ne peut pas lire leur maximum réel, et il estime à une
/// ligne toute période postérieure au dernier ANALYZE. Avec 10 %, la tête restait hors des
/// statistiques jusqu'à trois jours en fin de mois ; la jointure des événements et des visites du
/// jour devenait une boucle imbriquée quadratique : 20 s pour 20 000 événements et 3 000 visites
/// dans une base de 3 M d'événements, 0,9 s une fois les statistiques à jour (étape 5a-4c). Un
/// ANALYZE lit un échantillon de 15 000 lignes (`default_statistics_target = 50` au palier S) :
/// 0,6 s pour une partition de 490 Mio (1 M d'événements par mois).
const ANALYZE_OPTIONS: &str = "autovacuum_analyze_threshold = 1000, autovacuum_analyze_scale_factor = 0.002";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    Events,
    Sessions,
}

impl Table {
    pub const BOTH: [Table; 2] = [Table::Events, Table::Sessions];

    pub fn name(self) -> &'static str {
        match self {
            Self::Events => "events",
            Self::Sessions => "sessions",
        }
    }

    fn key_column(self) -> &'static str {
        match self {
            Self::Events => "ts",
            Self::Sessions => "anchor_at",
        }
    }

    /// Paramètres de chaque partition, posés à sa création et à son rattachement (la migration 0014
    /// les a posés sur les partitions qui existaient avant elle) :
    /// - les visites sont mises à jour : 20 % de place libre pour des mises à jour HOT (§ 3.6) ;
    /// - statistiques tenues à jour par l'ANALYZE automatique ([`ANALYZE_OPTIONS`]).
    fn params(self) -> String {
        match self {
            Self::Events => ANALYZE_OPTIONS.to_owned(),
            Self::Sessions => format!("fillfactor = 80, {ANALYZE_OPTIONS}"),
        }
    }

    /// Clause `WITH (…)` de la création d'une partition.
    fn options(self) -> String {
        format!(" WITH ({})", self.params())
    }

    /// Nom de la partition d'un mois, par exemple `events_y2026m11`. Construit à partir d'une
    /// date, jamais d'une saisie.
    pub fn partition(self, month: NaiveDate) -> String {
        format!("{}_y{}m{:02}", self.name(), month.year(), month.month())
    }
}

/// Table et mois d'un nom de partition, ou None pour une autre table (`events_y2026m11_v1`…).
pub fn parse_partition(name: &str) -> Option<(Table, NaiveDate)> {
    let (table, rest) = name.split_once("_y")?;
    let table = match table {
        "events" => Table::Events,
        "sessions" => Table::Sessions,
        _ => return None,
    };
    let (year, month) = rest.split_once('m')?;
    if year.len() != 4 || month.len() != 2 || !(year.bytes().chain(month.bytes())).all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((table, NaiveDate::from_ymd_opt(year.parse().ok()?, month.parse().ok()?, 1)?))
}

/// État d'une table de partition dans le catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attachment {
    Attached,
    /// `DETACH … CONCURRENTLY` interrompu : à terminer par `FINALIZE`.
    DetachPending,
    /// Table détachée restée là (suppression interrompue).
    Detached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    pub table: Table,
    pub month: NaiveDate,
    pub state: Attachment,
}

/// Tables de partition mensuelles présentes dans le schéma, rattachées ou non.
pub async fn catalog(client: &impl GenericClient) -> Result<Vec<Found>, AppError> {
    let rows = client
        .query(
            "SELECT c.relname::text, i.inhrelid IS NOT NULL, COALESCE(i.inhdetachpending, false)
               FROM pg_class c
               LEFT JOIN pg_inherits i ON i.inhrelid = c.oid
                     AND i.inhparent IN ('public.events'::regclass, 'public.sessions'::regclass)
              WHERE c.relnamespace = 'public'::regnamespace AND c.relkind = 'r'
                AND c.relname ~ '^(events|sessions)_y[0-9]{4}m[0-9]{2}$'",
            &[],
        )
        .await?;
    let mut found = Vec::with_capacity(rows.len());
    for row in rows {
        let Some((table, month)) = parse_partition(row.get(0)) else { continue };
        let state = match (row.get::<_, bool>(1), row.get::<_, bool>(2)) {
            (true, true) => Attachment::DetachPending,
            (true, false) => Attachment::Attached,
            (false, _) => Attachment::Detached,
        };
        found.push(Found { table, month, state });
    }
    found.sort_by_key(|f| (f.month, f.table));
    Ok(found)
}

/// Mois (premiers jours) dont la partition d'`events` ou de `sessions` n'est pas rattachée.
pub async fn missing(client: &impl GenericClient, months: &[NaiveDate]) -> Result<Vec<NaiveDate>, AppError> {
    if months.is_empty() {
        return Ok(Vec::new());
    }
    let rows = client
        .query(
            "SELECT m::date FROM unnest($1::date[]) AS m
              WHERE (SELECT count(*) FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
                      WHERE i.inhparent IN ('public.events'::regclass, 'public.sessions'::regclass)
                        AND NOT i.inhdetachpending AND c.relnamespace = 'public'::regnamespace
                        AND c.relname IN ('events_' || to_char(m, '\"y\"YYYY\"m\"MM'),
                                          'sessions_' || to_char(m, '\"y\"YYYY\"m\"MM'))) < 2
              ORDER BY 1",
            &[&months],
        )
        .await?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

fn month_key(month: NaiveDate) -> i32 {
    month.year() * 12 + month.month0() as i32
}

/// Verrous partagés des mois où un import va écrire, jusqu'à la fin de sa transaction : la tâche
/// ne supprime pas un mois pendant qu'on y écrit. Sans attendre (le rédacteur ne bloque jamais
/// derrière la tâche) : faux si un mois est en cours de suppression. À prendre avant de vérifier
/// que les partitions existent.
pub async fn try_lock_months_shared(tx: &impl GenericClient, months: &[NaiveDate]) -> Result<bool, AppError> {
    let mut keys: Vec<i32> = months.iter().map(|m| month_key(*m)).collect();
    keys.sort_unstable();
    keys.dedup();
    let row = tx
        .query_one(
            "SELECT COALESCE(bool_and(pg_try_advisory_xact_lock_shared($1, k)), true) FROM unnest($2::int[]) AS k",
            &[&MONTH_LOCK, &keys],
        )
        .await?;
    Ok(row.get(0))
}

/// Verrou exclusif d'un mois pour sa suppression, sans attendre : faux si un import y écrit.
/// Verrou de session, rendu par `unlock_month` ou à la fin du passage.
pub async fn try_lock_month(client: &Client, month: NaiveDate) -> Result<bool, AppError> {
    Ok(client.query_one("SELECT pg_try_advisory_lock($1, $2)", &[&MONTH_LOCK, &month_key(month)]).await?.get(0))
}

pub async fn unlock_month(client: &Client, month: NaiveDate) -> Result<(), AppError> {
    client.query_one("SELECT pg_advisory_unlock($1, $2)", &[&MONTH_LOCK, &month_key(month)]).await?;
    Ok(())
}

/// Demande la création de mois absents : la tâche « partitions » les voit à son prochain coup
/// d'œil, sans attendre son heure.
pub async fn request(client: &impl GenericClient, months: &[NaiveDate]) -> Result<(), AppError> {
    if months.is_empty() {
        return Ok(());
    }
    client
        .execute(
            "INSERT INTO partition_requests (month) SELECT DISTINCT m FROM unnest($1::date[]) AS m
             ON CONFLICT (month) DO UPDATE SET requested_at = now()",
            &[&months],
        )
        .await?;
    Ok(())
}

/// Mois demandés depuis `since`, du plus ancien au plus récent.
pub async fn requests(client: &impl GenericClient, since: DateTime<Utc>) -> Result<Vec<NaiveDate>, AppError> {
    let rows =
        client.query("SELECT month FROM partition_requests WHERE requested_at >= $1 ORDER BY month", &[&since]).await?;
    Ok(rows.iter().map(|r| r.get(0)).collect())
}

/// Oublie les demandes antérieures à `before`, et celles des mois `dropped` (supprimés par le
/// passage, à heure injectée) : leurs mois ne sont plus protégés ni recréés.
pub async fn forget_requests(
    client: &impl GenericClient,
    before: DateTime<Utc>,
    dropped: &[NaiveDate],
) -> Result<u64, AppError> {
    Ok(client
        .execute("DELETE FROM partition_requests WHERE requested_at < $1 OR month = ANY($2)", &[&before, &dropped])
        .await?)
}

/// Plus longue conservation des projets de l'instance, en jours ; None sans projet.
/// Conservation par défaut d'un projet (colonne `projects.audience_retention_days`, migration 8).
pub const DEFAULT_RETENTION_DAYS: i64 = 395;

/// Plus longue conservation de l'instance : celle des projets, et au moins la valeur par défaut,
/// pour qu'un projet créé après le passage de la tâche trouve déjà ses mois.
pub async fn max_retention_days(client: &impl GenericClient) -> Result<Option<i64>, AppError> {
    let row = client
        .query_one(
            "SELECT GREATEST(COALESCE(max(audience_retention_days), 0)::bigint, $1::bigint) FROM projects",
            &[&DEFAULT_RETENTION_DAYS],
        )
        .await?;
    Ok(row.get(0))
}

fn bound(month: NaiveDate) -> String {
    format!("'{month} 00:00:00+00'")
}

/// Création d'un mois : table séparée avec la contrainte de ses bornes, rattachement, qui ne
/// parcourt pas la table grâce à cette contrainte, puis retrait de la contrainte.
fn create_sql(table: Table, month: NaiveDate) -> String {
    let (parent, name, column) = (table.name(), table.partition(month), table.key_column());
    let (from, to) = (bound(month), bound(next_month(month)));
    format!(
        "SET LOCAL lock_timeout = '{DDL_LOCK_TIMEOUT}';
         CREATE TABLE public.{name} (LIKE public.{parent} INCLUDING DEFAULTS INCLUDING CONSTRAINTS INCLUDING STORAGE
                                                          INCLUDING COMPRESSION,
                                     CONSTRAINT {name}_bornes CHECK ({column} >= {from} AND {column} < {to})){options};
         ALTER TABLE public.{parent} ATTACH PARTITION public.{name} FOR VALUES FROM ({from}) TO ({to});
         ALTER TABLE public.{name} DROP CONSTRAINT {name}_bornes;",
        options = table.options()
    )
}

/// Une table détachée (rapportée d'un export ou d'une restauration) peut ne pas porter les
/// paramètres des partitions : ils sont posés avant le rattachement, qui verrouille déjà la table.
fn attach_sql(table: Table, month: NaiveDate) -> String {
    format!(
        "SET LOCAL lock_timeout = '{DDL_LOCK_TIMEOUT}';
         ALTER TABLE public.{name} SET ({params});
         ALTER TABLE public.{parent} ATTACH PARTITION public.{name} FOR VALUES FROM ({from}) TO ({to});",
        parent = table.name(),
        name = table.partition(month),
        params = table.params(),
        from = bound(month),
        to = bound(next_month(month))
    )
}

fn finalize_sql(table: Table, month: NaiveDate) -> String {
    format!("ALTER TABLE public.{} DETACH PARTITION public.{} FINALIZE", table.name(), table.partition(month))
}

fn detach_sql(table: Table, month: NaiveDate) -> String {
    format!("ALTER TABLE public.{} DETACH PARTITION public.{} CONCURRENTLY", table.name(), table.partition(month))
}

fn drop_sql(table: Table, month: NaiveDate) -> String {
    format!("DROP TABLE IF EXISTS public.{}", table.partition(month))
}

fn any_row_sql(table: Table, month: NaiveDate) -> String {
    format!("SELECT NOT EXISTS (SELECT 1 FROM public.{})", table.partition(month))
}

/// Crée la partition d'un mois (`create_sql`). PostgreSQL crée au rattachement les index de la
/// table mère. Sous `lock_timeout`, dans une transaction : un échec ne laisse aucune table.
pub async fn create(client: &mut Client, table: Table, month: NaiveDate) -> Result<(), AppError> {
    let tx = client.transaction().await?;
    tx.batch_execute(&create_sql(table, month))
        .await
        .map_err(|e| ddl_error(&e, &format!("création de la partition {}", table.partition(month))))?;
    tx.commit().await?;
    Ok(())
}

/// Rattache une table de partition restée détachée (le rattachement vérifie son contenu).
pub async fn attach(client: &mut Client, table: Table, month: NaiveDate) -> Result<(), AppError> {
    let tx = client.transaction().await?;
    tx.batch_execute(&attach_sql(table, month))
        .await
        .map_err(|e| ddl_error(&e, &format!("rattachement de la partition {}", table.partition(month))))?;
    tx.commit().await?;
    Ok(())
}

/// Termine un `DETACH … CONCURRENTLY` interrompu. Hors transaction, sous le `lock_timeout` de la session.
pub async fn finalize(client: &Client, table: Table, month: NaiveDate) -> Result<(), AppError> {
    client
        .batch_execute(&finalize_sql(table, month))
        .await
        .map_err(|e| ddl_error(&e, &format!("fin du détachement de {}", table.partition(month))))
}

/// Détache une partition sans bloquer les lectures ni les écritures de la table mère. Ne peut
/// pas tourner dans une transaction : sous le `lock_timeout` de la session. Interrompu, il laisse
/// un détachement en attente, que le passage suivant termine.
pub async fn detach(client: &Client, table: Table, month: NaiveDate) -> Result<(), AppError> {
    client
        .batch_execute(&detach_sql(table, month))
        .await
        .map_err(|e| ddl_error(&e, &format!("détachement de {}", table.partition(month))))
}

/// Supprime une table de partition, seulement si elle n'est plus rattachée : supprimer une
/// partition rattachée prendrait ACCESS EXCLUSIVE sur la table mère.
pub async fn drop_detached(client: &Client, table: Table, month: NaiveDate) -> Result<(), AppError> {
    let name = table.partition(month);
    let attached: bool = client
        .query_one(
            "SELECT EXISTS (SELECT 1 FROM pg_inherits i JOIN pg_class c ON c.oid = i.inhrelid
                             WHERE c.relname = $1 AND c.relnamespace = 'public'::regnamespace)",
            &[&name],
        )
        .await?
        .get(0);
    if attached {
        return Err(AppError::Internal(format!("{name} est encore rattachée : elle n'est pas supprimée")));
    }
    client.batch_execute(&drop_sql(table, month)).await.map_err(|e| ddl_error(&e, &format!("suppression de {name}")))
}

/// Taille au-delà de laquelle `is_empty` croit les statistiques qui comptent des lignes vivantes.
const SMALL_TABLE_BYTES: i64 = 8 << 20;

/// Vrai si la table d'un mois ne contient aucune ligne.
///
/// Une grande table que les statistiques disent peuplée n'est pas relue : après une purge, la
/// lecture parcourrait toutes les lignes mortes, et le VACUUM automatique que déclenche une purge
/// de cette taille remet le compte à jour. Une petite table est toujours relue : son compte peut
/// rester faux (statistiques de deux connexions reçues dans le désordre, puis ramenées à zéro, et
/// pas de VACUUM pour quelques lignes mortes), et la lire ne coûte rien.
pub async fn is_empty(client: &Client, table: Table, month: NaiveDate) -> Result<bool, AppError> {
    let stats = client
        .query_opt(
            "SELECT pg_relation_size(c.oid), s.n_live_tup
               FROM pg_class c LEFT JOIN pg_stat_user_tables s ON s.relid = c.oid
              WHERE c.oid = to_regclass($1)",
            &[&format!("public.{}", table.partition(month))],
        )
        .await?;
    if let Some(row) = stats {
        let (size, live): (i64, Option<i64>) = (row.get(0), row.get(1));
        if size > SMALL_TABLE_BYTES && live.is_some_and(|n| n > 0) {
            return Ok(false);
        }
    }
    Ok(client.query_one(&any_row_sql(table, month), &[]).await?.get(0))
}

/// Partitions d'un mois pour la migration 0009 (serveurs arrêtés) : crée ou rattache celles qui manquent.
pub async fn ensure(client: &mut Client, month: NaiveDate) -> Result<(), AppError> {
    let found = catalog(&***client).await?;
    for table in Table::BOTH {
        match found.iter().find(|f| f.table == table && f.month == month).map(|f| f.state) {
            Some(Attachment::Attached | Attachment::DetachPending) => {}
            Some(Attachment::Detached) => attach(client, table, month).await?,
            None => create(client, table, month).await?,
        }
    }
    Ok(())
}

/// Erreur de DDL : un verrou non obtenu dans le délai est dit comme tel, avec la conduite à tenir.
fn ddl_error(error: &tokio_postgres::Error, what: &str) -> AppError {
    if error.code() == Some(&tokio_postgres::error::SqlState::LOCK_NOT_AVAILABLE) {
        AppError::Internal(format!(
            "{what} : verrou non obtenu en {DDL_LOCK_TIMEOUT}, la table est occupée par une requête longue ; \
             nouvel essai au prochain passage"
        ))
    } else {
        AppError::Internal(format!("{what} : {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_names_round_trip() {
        let month = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        assert_eq!(Table::Events.partition(month), "events_y2024m03");
        assert_eq!(Table::Sessions.partition(month), "sessions_y2024m03");
        assert_eq!(parse_partition("events_y2024m03"), Some((Table::Events, month)));
        assert_eq!(parse_partition("sessions_y2024m03"), Some((Table::Sessions, month)));
        for other in ["events_y2024m03_v1", "events_y2024m13", "visitors_y2024m03", "events_y24m03", "events_y2024m+3"]
        {
            assert_eq!(parse_partition(other), None, "{other}");
        }
    }

    #[test]
    fn partition_ddl_names_are_qualified() {
        // Chaque nom de table (mère ou partition) est précédé de « public. » : le DDL ne suit pas
        // le search_path. Le nom d'une contrainte (`…_bornes`) n'est pas un nom de table.
        let month = NaiveDate::from_ymd_opt(2024, 3, 1).unwrap();
        let name = regex::Regex::new(r"\b(events|sessions)(_y[0-9]{4}m[0-9]{2})?\b").unwrap();
        for table in Table::BOTH {
            for sql in [
                create_sql(table, month),
                attach_sql(table, month),
                finalize_sql(table, month),
                detach_sql(table, month),
                drop_sql(table, month),
                any_row_sql(table, month),
            ] {
                let found: Vec<_> = name.find_iter(&sql).collect();
                assert!(!found.is_empty(), "{sql}");
                for m in found {
                    assert!(sql[..m.start()].ends_with("public."), "nom non qualifié « {} » dans : {sql}", m.as_str());
                }
            }
        }
    }

    #[test]
    fn analyze_options_match_migration_0014() {
        // Les partitions d'avant 0014 reçoivent ces paramètres de la migration, les suivantes de
        // `options()` : les deux textes doivent rester identiques.
        let migration = include_str!("../../../migrations/0014_statistiques.sql");
        assert!(migration.contains(&format!("SET ({ANALYZE_OPTIONS})")), "{migration}");
        for table in Table::BOTH {
            assert!(table.options().contains(ANALYZE_OPTIONS), "{table:?}");
            // Une table détachée qu'on rattache reçoit aussi tous les paramètres, avant l'ATTACH.
            let attach = attach_sql(table, NaiveDate::from_ymd_opt(2024, 3, 1).unwrap());
            let set = attach.find(&format!("SET ({})", table.params())).expect(&attach);
            assert!(set < attach.find("ATTACH PARTITION").unwrap(), "{attach}");
        }
        assert!(Table::Sessions.params().starts_with("fillfactor = 80, "));
    }

    #[test]
    fn month_lock_keys_are_distinct() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(month_key(d("2024-12-01")) + 1, month_key(d("2025-01-01")));
        assert_ne!(month_key(d("2000-01-01")), month_key(d("2001-01-01")));
    }
}
