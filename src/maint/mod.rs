//! Connexion propriétaire du schéma : migrations et droits du rôle application. Les partitions
//! mensuelles sont tenues par la tâche « partitions » (`crate::jobs::partitions`).
//!
//! Seule la commande `synalyse migrate` applique une migration. `serve` et les autres
//! commandes vérifient le schéma et refusent de démarrer s'il est en retard (architecture § 10.1).

pub mod etendre;
pub mod restore;

use deadpool_postgres::{Client, Pool};
use futures_util::future::BoxFuture;
use tokio_postgres::GenericClient;
use tokio_postgres::error::SqlState;

use crate::error::AppError;

/// Étape d'une migration : un script SQL appliqué en une transaction, ou une étape Rust qui
/// avance par tranches, reprenable, avec son état dans `schema_migrations.progress`.
pub enum Step {
    Sql(&'static str),
    Rust(for<'a> fn(&'a mut Client) -> BoxFuture<'a, Result<(), AppError>>),
}

pub struct Migration {
    pub version: i32,
    pub name: &'static str,
    /// Lourde : copie de données, serveur arrêté. Jamais appliquée par `serve --migrate`.
    pub heavy: bool,
    pub step: Step,
}

const fn sql(version: i32, name: &'static str, script: &'static str) -> Migration {
    Migration { version, name, heavy: false, step: Step::Sql(script) }
}

pub const MIGRATIONS: &[Migration] = &[
    sql(1, "init", include_str!("../../migrations/0001_init.sql")),
    sql(2, "funnels", include_str!("../../migrations/0002_funnels.sql")),
    sql(3, "recordings", include_str!("../../migrations/0003_recordings.sql")),
    sql(4, "visitors", include_str!("../../migrations/0004_visitors.sql")),
    sql(5, "matomo", include_str!("../../migrations/0005_matomo.sql")),
    sql(6, "matomo_import", include_str!("../../migrations/0006_matomo_import.sql")),
    sql(7, "goals", include_str!("../../migrations/0007_goals.sql")),
    sql(8, "audience_archive", include_str!("../../migrations/0008_audience_archive.sql")),
    Migration { version: 9, name: "etendre", heavy: true, step: Step::Rust(etendre::run) },
    sql(10, "taches", include_str!("../../migrations/0010_taches.sql")),
    sql(11, "acces", include_str!("../../migrations/0011_acces.sql")),
    sql(12, "instance", include_str!("../../migrations/0012_instance.sql")),
    sql(13, "connexions", include_str!("../../migrations/0013_connexions.sql")),
    sql(14, "statistiques", include_str!("../../migrations/0014_statistiques.sql")),
    sql(15, "index_visite", include_str!("../../migrations/0015_index_visite.sql")),
    sql(16, "jetons_organisation", include_str!("../../migrations/0016_jetons_organisation.sql")),
    sql(17, "sels", include_str!("../../migrations/0017_sels.sql")),
    sql(18, "analyses", include_str!("../../migrations/0018_analyses.sql")),
    sql(19, "tableaux", include_str!("../../migrations/0019_tableaux.sql")),
    sql(20, "notes", include_str!("../../migrations/0020_notes.sql")),
    sql(21, "partage", include_str!("../../migrations/0021_partage.sql")),
    sql(22, "entonnoirs", include_str!("../../migrations/0022_entonnoirs.sql")),
    sql(23, "personnes", include_str!("../../migrations/0023_personnes.sql")),
    sql(24, "lieux", include_str!("../../migrations/0024_lieux.sql")),
    sql(25, "cohortes", include_str!("../../migrations/0025_cohortes.sql")),
    sql(26, "groupes", include_str!("../../migrations/0026_groupes.sql")),
];

/// Verrou consultatif : un seul processus migre à la fois.
const MIGRATION_LOCK: i64 = 0x5359_4E41_4C59_5345;

/// Nom de connexion des serveurs, visible dans `pg_stat_activity`.
pub const SERVE_APPLICATION: &str = "synalyse serve";

/// Version minimale de PostgreSQL (architecture, principe P2).
const MIN_SERVER_VERSION: i32 = 160_000;

/// Délai d'attente d'un verrou pour le DDL : une table mère occupée par une requête longue fait
/// échouer vite l'opération, au lieu de bloquer derrière elle toutes les lectures (§ 3.7).
pub const DDL_LOCK_TIMEOUT: &str = "5s";

/// Options de `synalyse migrate`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Faux pour `serve --migrate` : une migration lourde est refusée, sauf sur une base neuve.
    pub allow_heavy: bool,
    /// Lance une migration lourde malgré d'autres connexions ouvertes sur la base.
    pub force: bool,
}

/// Message d'une erreur de verrou (`lock_timeout`), ou None pour une autre erreur.
pub fn lock_timeout_message(error: &tokio_postgres::Error, what: &str) -> Option<String> {
    (error.code() == Some(&SqlState::LOCK_NOT_AVAILABLE)).then(|| {
        format!(
            "{what} : verrou non obtenu en {DDL_LOCK_TIMEOUT}, une autre connexion utilise la table \
             (serveur Synalyse encore lancé, requête longue) ; arrêtez-la puis relancez"
        )
    })
}

/// État du schéma d'une base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Aucune table `schema_migrations` : base neuve.
    Empty,
    UpToDate,
    /// Migrations à appliquer ou à terminer, et vrai si l'une d'elles est lourde.
    Behind {
        versions: Vec<i32>,
        heavy: bool,
    },
}

/// Compare les migrations appliquées (version, terminée) à celles que connaît ce binaire.
pub fn status_of(applied: Option<&[(i32, bool)]>) -> Status {
    let Some(applied) = applied else { return Status::Empty };
    let pending: Vec<&Migration> =
        MIGRATIONS.iter().filter(|m| !applied.iter().any(|(v, done)| *v == m.version && *done)).collect();
    if pending.is_empty() {
        Status::UpToDate
    } else {
        Status::Behind { versions: pending.iter().map(|m| m.version).collect(), heavy: pending.iter().any(|m| m.heavy) }
    }
}

/// Migrations appliquées, ou None si la base n'a pas encore de schéma. Lisible par le rôle
/// application, et par une base que ce binaire n'a jamais migrée (sans la colonne `completed`).
pub async fn applied(client: &impl GenericClient) -> Result<Option<Vec<(i32, bool)>>, AppError> {
    let exists: bool = client.query_one("SELECT to_regclass('schema_migrations') IS NOT NULL", &[]).await?.get(0);
    if !exists {
        return Ok(None);
    }
    let rows = client
        .query("SELECT version, COALESCE((to_jsonb(m) ->> 'completed')::boolean, true) FROM schema_migrations m", &[])
        .await?;
    Ok(Some(rows.iter().map(|r| (r.get(0), r.get(1))).collect()))
}

/// Message destiné à l'exploitant quand le schéma n'est pas à jour.
pub fn refusal(status: &Status) -> Option<String> {
    match status {
        Status::UpToDate => None,
        Status::Empty => Some("la base n'a pas de schéma : lancez d'abord « synalyse migrate »".into()),
        Status::Behind { versions, heavy } => {
            let list = versions.iter().map(i32::to_string).collect::<Vec<_>>().join(", ");
            Some(if *heavy {
                format!(
                    "le schéma de la base est en retard (migrations à appliquer : {list}, dont une lourde) : \
                     arrêtez les serveurs, sauvegardez la base, puis lancez « synalyse migrate »"
                )
            } else {
                format!(
                    "le schéma de la base est en retard (migrations à appliquer : {list}) : \
                     lancez « synalyse migrate » ou « synalyse serve --migrate »"
                )
            })
        }
    }
}

/// Vérifie que le schéma est à jour ; sinon, le message à afficher.
pub async fn check(pool: &Pool) -> Result<(), String> {
    let client = pool.get().await.map_err(|e| format!("connexion à la base : {e}"))?;
    match schema_problem(&**client).await {
        Ok(None) => Ok(()),
        Ok(Some(message)) => Err(message),
        Err(error) => Err(format!("lecture du schéma : {error}")),
    }
}

/// Schéma en retard (le message à afficher), lu sur une connexion déjà tenue ; une erreur de la
/// base est rendue à part : elle ne dit rien du schéma.
pub async fn schema_problem(client: &impl GenericClient) -> Result<Option<String>, AppError> {
    let readable: bool = client
        .query_one(
            "SELECT t.oid IS NULL OR has_table_privilege(t.oid, 'SELECT')
               FROM (SELECT to_regclass('schema_migrations') AS oid) t",
            &[],
        )
        .await?
        .get(0);
    if !readable {
        return Ok(Some(
            "le rôle de connexion ne peut pas lire l'état du schéma : lancez « synalyse migrate » \
             (connexion propriétaire, SYNALYSE_DATABASE_OWNER_URL), qui lui donne ses droits"
                .into(),
        ));
    }
    let applied = applied(client).await?;
    Ok(refusal(&status_of(applied.as_deref())))
}

/// Applique les migrations manquantes avec la connexion propriétaire. Renvoie les versions appliquées.
pub async fn migrate(owner: &Pool, options: Options) -> Result<Vec<i32>, AppError> {
    let mut client = owner.get().await?;
    let version: i32 = client.query_one("SELECT current_setting('server_version_num')::int", &[]).await?.get(0);
    if version < MIN_SERVER_VERSION {
        return Err(AppError::bad(format!(
            "PostgreSQL 16 ou plus est nécessaire (version du serveur : {}.{})",
            version / 10_000,
            version % 10_000
        )));
    }
    client.execute("SELECT pg_advisory_lock($1)", &[&MIGRATION_LOCK]).await?;
    let result = run_migrations(&mut client, options).await;
    client.execute("SELECT pg_advisory_unlock($1)", &[&MIGRATION_LOCK]).await?;
    result
}

/// Autres connexions ouvertes sur la base, quel que soit leur rôle ou leur nom : un serveur d'une
/// version précédente ne nomme pas ses connexions. Les processus internes de PostgreSQL
/// (autovacuum…) n'ont pas d'utilisateur et ne comptent pas. Sans le droit `pg_read_all_stats`,
/// le rôle et le nom d'application des autres sessions restent lisibles.
async fn other_connections(client: &Client) -> Result<Vec<String>, AppError> {
    Ok(client
        .query(
            "SELECT COALESCE(usename, '?') || ' « ' || COALESCE(NULLIF(application_name, ''), 'sans nom') || ' »'
               FROM pg_stat_activity
              WHERE datname = current_database() AND pid <> pg_backend_pid() AND usesysid IS NOT NULL
              ORDER BY 1",
            &[],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect())
}

async fn run_migrations(client: &mut Client, options: Options) -> Result<Vec<i32>, AppError> {
    // Une base neuve n'a rien à copier : une migration lourde y est aussi rapide qu'une autre,
    // et `serve --migrate` peut installer le schéma complet.
    let fresh = applied(&***client).await?.is_none();
    client
        .batch_execute(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY, name TEXT NOT NULL, applied_at TIMESTAMPTZ NOT NULL DEFAULT now());
             ALTER TABLE schema_migrations
                ADD COLUMN IF NOT EXISTS heavy BOOLEAN NOT NULL DEFAULT false,
                ADD COLUMN IF NOT EXISTS completed BOOLEAN NOT NULL DEFAULT true,
                ADD COLUMN IF NOT EXISTS progress JSONB NOT NULL DEFAULT '{}'",
        )
        .await?;
    let applied = applied(&***client).await?.unwrap_or_default();
    let pending: Vec<&Migration> =
        MIGRATIONS.iter().filter(|m| !applied.iter().any(|(v, done)| *v == m.version && *done)).collect();
    if let Some(heavy) = pending.iter().find(|m| m.heavy && !fresh) {
        if !options.allow_heavy {
            return Err(AppError::bad(format!(
                "la migration {} « {} » est lourde : arrêtez les serveurs et lancez « synalyse migrate »",
                heavy.version, heavy.name
            )));
        }
        let others = other_connections(client).await?;
        if !others.is_empty() && !options.force {
            return Err(AppError::bad(format!(
                "la migration {} « {} » est lourde et {} autre(s) connexion(s) sont ouvertes sur la base ({}) : \
                 arrêtez les serveurs Synalyse, de quelque version qu'ils soient, et leur superviseur ; \
                 si ces connexions ne sont pas des serveurs, relancez avec « synalyse migrate --force »",
                heavy.version,
                heavy.name,
                others.len(),
                others.join(", ")
            )));
        }
        if !others.is_empty() {
            tracing::warn!(connexions = %others.join(", "), "migration lourde lancée malgré d'autres connexions (--force)");
        }
    }
    let mut done = Vec::new();
    for migration in pending {
        let started = std::time::Instant::now();
        match migration.step {
            Step::Sql(script) => apply_sql(client, migration, script).await?,
            Step::Rust(step) => step(client).await?,
        }
        tracing::info!(
            version = migration.version,
            name = migration.name,
            seconds = started.elapsed().as_secs_f64(),
            "migration appliquée"
        );
        done.push(migration.version);
    }
    // Première installation : les tables que la migration 9 garde de côté sont vides, il n'y a rien à
    // comparer.
    if fresh {
        crate::store::pg::verify::drop_v1(&***client).await?;
    }
    Ok(done)
}

/// Essais d'une migration SQL dont un verrou n'a pas été obtenu.
pub(crate) const LOCK_ATTEMPTS: u32 = 5;
/// Attente entre deux essais.
pub(crate) const LOCK_RETRY_DELAY: std::time::Duration = std::time::Duration::from_secs(3);

/// Erreur d'un DDL qui n'a rien changé et peut être retentée : verrou non obtenu dans le délai,
/// ou interblocage, par exemple avec un ANALYZE automatique sur une table tout juste chargée.
fn retryable(error: &tokio_postgres::Error) -> bool {
    error.code() == Some(&SqlState::LOCK_NOT_AVAILABLE) || error.code() == Some(&SqlState::T_R_DEADLOCK_DETECTED)
}

/// Applique un script SQL en une transaction, sous `lock_timeout` (décision 11) : une migration
/// légère passe serveurs en marche, et une table chaude tenue par une requête longue ne doit pas
/// bloquer derrière elle toutes les requêtes des serveurs. Un verrou non obtenu est retenté
/// quelques fois, puis la migration s'arrête sans rien changer.
async fn apply_sql(client: &mut Client, migration: &Migration, script: &str) -> Result<(), AppError> {
    let mut attempt = 1;
    loop {
        let tx = client.transaction().await?;
        tx.batch_execute(&format!("SET LOCAL lock_timeout = '{DDL_LOCK_TIMEOUT}'")).await?;
        match tx.batch_execute(script).await {
            Ok(()) => {
                tx.execute(
                    "INSERT INTO schema_migrations (version, name, heavy, completed) VALUES ($1, $2, $3, true)",
                    &[&migration.version, &migration.name, &migration.heavy],
                )
                .await?;
                tx.commit().await?;
                return Ok(());
            }
            Err(error) if retryable(&error) => {
                drop(tx);
                if attempt >= LOCK_ATTEMPTS {
                    return Err(AppError::bad(format!(
                        "migration {} « {} » : verrou non obtenu en {DDL_LOCK_TIMEOUT} ou interblocage, {LOCK_ATTEMPTS} \
                         fois ; une requête longue tient une table (rapport, conservation, autre migration). Rien \
                         n'a changé : relancez « synalyse migrate » un peu plus tard",
                        migration.version, migration.name
                    )));
                }
                tracing::warn!(
                    version = migration.version,
                    essai = attempt,
                    "migration : verrou non obtenu, nouvel essai dans {} s",
                    LOCK_RETRY_DELAY.as_secs()
                );
                attempt += 1;
                tokio::time::sleep(LOCK_RETRY_DELAY).await;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// Droits du rôle application : lecture et écriture des données, aucun DDL, lecture seule de
/// l'état des migrations, ajout seul dans le journal d'audit (ni UPDATE, ni DELETE, ni TRUNCATE),
/// aucun accès aux anciennes tables `*_v1`. La table des sels se vide (`ingest::salts::purge`). Les
/// partitions créées plus tard par le propriétaire reçoivent les mêmes droits.
pub async fn grant(owner: &Pool, app_role: &str) -> Result<(), AppError> {
    let client = owner.get().await?;
    let role = quote_ident(app_role);
    // Créer dans `public` reste réservé au propriétaire du schéma. Avant PostgreSQL 15, tout rôle
    // y avait le droit CREATE, et une base montée depuis une de ces versions le garde : on le
    // retire quand on possède le schéma, puis on vérifie plus bas.
    client
        .batch_execute(&format!(
            "DO $$ BEGIN
               IF pg_has_role((SELECT nspowner FROM pg_namespace WHERE nspname = 'public'), 'USAGE') THEN
                 REVOKE CREATE ON SCHEMA public FROM PUBLIC;
                 REVOKE CREATE ON SCHEMA public FROM {role};
               END IF;
             END $$;
             GRANT USAGE ON SCHEMA public TO {role};
             GRANT SELECT, INSERT, UPDATE, DELETE ON ALL TABLES IN SCHEMA public TO {role};
             GRANT USAGE, SELECT, UPDATE ON ALL SEQUENCES IN SCHEMA public TO {role};
             GRANT TRUNCATE ON visitor_salts TO {role};
             REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON schema_migrations FROM {role};
             REVOKE UPDATE, DELETE, TRUNCATE ON audit_log FROM {role};
             REVOKE INSERT, UPDATE, DELETE, TRUNCATE ON instance FROM {role};
             ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT SELECT, INSERT, UPDATE, DELETE ON TABLES TO {role};
             ALTER DEFAULT PRIVILEGES IN SCHEMA public GRANT USAGE, SELECT, UPDATE ON SEQUENCES TO {role};"
        ))
        .await?;
    // Tables de l'ancien schéma et rapport de migration : réservés au propriétaire et à `verify`.
    let reserved: Vec<String> = client
        .query(
            "SELECT c.relname FROM pg_class c
              WHERE c.relnamespace = 'public'::regnamespace AND c.relkind IN ('r', 'p')
                AND (c.relname LIKE '%\\_v1' OR c.relname = 'migration_report')",
            &[],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    for table in reserved {
        client.batch_execute(&format!("REVOKE ALL ON {} FROM {role}", quote_ident(&table))).await?;
    }
    // « Sans DDL » se vérifie : ni superutilisateur, ni droit de créer dans le schéma, ni membre
    // du propriétaire des tables ; le journal d'audit, en ajout seul, aussi.
    let row = client
        .query_opt(
            "SELECT r.rolsuper, has_schema_privilege(r.oid, 'public', 'CREATE'),
                    pg_has_role(r.oid, c.relowner, 'MEMBER'),
                    has_table_privilege(r.oid, 'public.audit_log', 'UPDATE')
                      OR has_table_privilege(r.oid, 'public.audit_log', 'DELETE')
                      OR has_table_privilege(r.oid, 'public.audit_log', 'TRUNCATE')
               FROM pg_roles r CROSS JOIN pg_class c
              WHERE r.rolname = $1 AND c.oid = 'public.events'::regclass",
            &[&app_role],
        )
        .await?
        .ok_or_else(|| AppError::bad(format!("le rôle application « {app_role} » n'existe pas")))?;
    let problems: Vec<&str> = [
        (row.get::<_, bool>(0), "il est superutilisateur"),
        (
            row.get::<_, bool>(1),
            "il peut créer des objets dans le schéma public (droit CREATE, à retirer par son propriétaire)",
        ),
        (row.get::<_, bool>(2), "il est membre du rôle propriétaire des tables"),
        (
            row.get::<_, bool>(3),
            "il peut modifier ou effacer le journal d'audit (droit hérité d'un autre rôle, ou de PUBLIC)",
        ),
    ]
    .into_iter()
    .filter_map(|(bad, why)| bad.then_some(why))
    .collect();
    if !problems.is_empty() {
        return Err(AppError::bad(format!(
            "le rôle application « {app_role} » pourrait modifier le schéma : {}",
            problems.join(" ; ")
        )));
    }
    Ok(())
}

/// Vérifie que la connexion propriétaire peut créer les partitions mensuelles : droit CREATE sur
/// le schéma et droits du propriétaire de `events` et de `sessions`. Seuls en ont besoin le rôle
/// `worker`, qui porte la tâche « partitions », et `synalyse jobs run partitions`.
pub async fn check_owner(owner: &Pool) -> Result<(), String> {
    let client = owner.get().await.map_err(|e| format!("connexion propriétaire : {e}"))?;
    let able: bool = client
        .query_one(
            "SELECT has_schema_privilege('public', 'CREATE')
                AND pg_has_role((SELECT relowner FROM pg_class WHERE oid = 'public.events'::regclass), 'USAGE')
                AND pg_has_role((SELECT relowner FROM pg_class WHERE oid = 'public.sessions'::regclass), 'USAGE')",
            &[],
        )
        .await
        .map_err(|e| format!("connexion propriétaire : {e}"))?
        .get(0);
    if able {
        Ok(())
    } else {
        Err("la connexion propriétaire ne peut pas créer les partitions mensuelles d'events et de sessions : \
             donnez l'adresse du propriétaire du schéma dans SYNALYSE_DATABASE_OWNER_URL, ou retirez le rôle \
             worker de SYNALYSE_ROLES (un autre serveur le porte)"
            .into())
    }
}

/// Identifiant SQL entre guillemets : un nom de rôle ou de table n'est jamais interprété.
pub fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_ordered_and_only_0009_is_heavy() {
        let versions: Vec<i32> = MIGRATIONS.iter().map(|m| m.version).collect();
        assert_eq!(versions, (1..=26).collect::<Vec<_>>());
        let heavy: Vec<i32> = MIGRATIONS.iter().filter(|m| m.heavy).map(|m| m.version).collect();
        assert_eq!(heavy, [9]);
        assert!(matches!(MIGRATIONS[8].step, Step::Rust(_)));
    }

    #[test]
    fn schema_status_and_messages() {
        assert_eq!(status_of(None), Status::Empty);
        let old: Vec<(i32, bool)> = (1..=8).map(|v| (v, true)).collect();
        assert_eq!(status_of(Some(&old)), Status::Behind { versions: (9..=26).collect(), heavy: true });
        let message = refusal(&status_of(Some(&old))).unwrap();
        assert!(message.contains("synalyse migrate") && message.contains("lourde"), "{message}");
        let mut started = old.clone();
        started.push((9, false));
        assert_eq!(
            status_of(Some(&started)),
            Status::Behind { versions: (9..=26).collect(), heavy: true },
            "0009 interrompue"
        );
        let mut nine = old.clone();
        nine.push((9, true));
        assert_eq!(
            status_of(Some(&nine)),
            Status::Behind { versions: (10..=26).collect(), heavy: false },
            "0010 à 0026 sont légères"
        );
        let mut done = nine.clone();
        done.extend((10..=26).map(|version| (version, true)));
        assert_eq!(status_of(Some(&done)), Status::UpToDate);
        assert_eq!(refusal(&Status::UpToDate), None);
        let light = refusal(&Status::Behind { versions: vec![10], heavy: false }).unwrap();
        assert!(light.contains("serve --migrate"), "{light}");
        assert!(refusal(&Status::Empty).unwrap().contains("synalyse migrate"));
    }

    #[test]
    fn identifiers_are_quoted() {
        assert_eq!(quote_ident("synalyse_app"), "\"synalyse_app\"");
        assert_eq!(quote_ident("a\"b"), "\"a\"\"b\"");
    }
}
