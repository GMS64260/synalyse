//! Réunir deux personnes : tout ce que l'une a fait revient à l'autre, sans retour possible.
//!
//! Les analyses lisent la personne dans `sessions.actor_id` : les visites sont donc réécrites, tout de suite. Les
//! événements ne le sont jamais ; une surcharge dit sous quel numéro les retrouver (`persons::actor_set`).

use chrono::{DateTime, Utc};
use deadpool_postgres::{Pool, Transaction};
use serde_json::Value;

use super::{cohorts, erasures, persons};
use crate::error::AppError;
use crate::ids;
use crate::ingest::stable_visitor;
use crate::store::pg::write;

/// Durée maximale d'une instruction, attente des verrous comprise, comme pour un lot d'événements.
const STATEMENT_TIMEOUT: &str = "SET LOCAL statement_timeout = '5s'";

/// Un visiteur reconnu (consentement donné) qui vient de se connecter : sa fiche d'avant rejoint celle de l'utilisateur.
#[derive(Debug, Clone)]
pub struct Login {
    pub project_id: i64,
    /// Identifiant du consentement, sous sa forme canonique.
    pub before: String,
    /// Identifiant d'utilisateur, sous sa forme canonique.
    pub user: String,
    /// Quand il l'a dit, au plus tard.
    pub at: DateTime<Utc>,
}

/// Réunit la personne d'avant une connexion à celle de l'utilisateur, avant que le lot qui la porte ne s'écrive : la
/// visite en cours continue. Vrai si deux fiches ont été réunies.
///
/// Un envoi public ne réunit jamais deux utilisateurs : une personne déjà identifiée garde sa fiche.
pub async fn login(pool: &Pool, login: &Login) -> Result<bool, AppError> {
    let Login { project_id, before, user, at } = login;
    let project = *project_id;
    if before == user {
        return Ok(false);
    }
    let mut client = pool.get().await?;
    let tx = client.transaction().await?;
    tx.batch_execute(STATEMENT_TIMEOUT).await?;
    // Les correspondances se relisent sous les verrous de ceux qu'elles désignent, et des numéros que donnent les deux
    // identifiants : deux lots qui ouvrent la même fiche passent l'un après l'autre.
    let found = async || -> Result<_, AppError> {
        Ok((persons::find(&*tx, project, before, false).await?, persons::find(&*tx, project, user, true).await?))
    };
    let (from, into) = found().await?;
    if from.is_some() && from == into {
        return Ok(false);
    }
    let numbers = [stable_visitor(project, before), stable_visitor(project, user)];
    let authors = [persons::author(project, before, false), persons::author(project, user, true)];
    let people: Vec<i64> = numbers.into_iter().chain(from).chain(into).collect();
    persons::lock(&tx, project, &people).await?;
    if found().await? != (from, into) {
        return Err(AppError::Moved);
    }
    // Un envoi d'avant une demande d'effacement, arrivé après elle, ne rouvre rien.
    let erased = erasures::pending(&tx, &authors.map(|author| (project, author))).await?;
    if erased.values().any(|asked| at <= asked) {
        return Ok(false);
    }
    let opened = |rank: usize, person: i64| persons::Opened {
        project,
        waiting: authors[rank],
        person,
        since: erased.get(&(project, authors[rank])).copied(),
    };
    let taken = persons::taken(&*tx, &numbers.map(|number| (project, number))).await?;
    let free = numbers.map(|number| !taken.contains(&(project, number)));
    let fresh = into.is_none();
    let into = into.unwrap_or_else(|| if free[1] { numbers[1] } else { ids::random_id() });
    if fresh {
        if persons::find(&*tx, project, user, false).await?.is_some() {
            // Un consentement avait pris cet identifiant : l'utilisateur ouvre sa propre fiche.
            persons::separate(&tx, project, user, into).await?;
        } else {
            persons::link(&tx, &[(project, user.clone(), into)]).await?;
        }
        persons::claim(&tx, &[opened(1, into)]).await?;
    }
    let united = match from {
        // Jamais vu : son identifiant mène d'emblée à l'utilisateur, dont le lot écrit la fiche. Un enregistrement a pu
        // commencer avant sa première page.
        None => {
            tx.execute(
                "INSERT INTO person_distinct_ids (project_id, distinct_id, person_id, joined) VALUES ($1, $2, $3, true)
                 ON CONFLICT DO NOTHING",
                &[&project, before, &into],
            )
            .await?;
            let own = free[0].then_some(persons::Opened { project, waiting: numbers[0], person: into, since: None });
            let waiting: Vec<_> = own.into_iter().chain([opened(0, into)]).collect();
            persons::claim(&tx, &waiting).await?;
            false
        }
        Some(from) => {
            let user: Option<bool> = tx
                .query_opt("SELECT is_identified FROM persons WHERE project_id = $1 AND id = $2", &[&project, &from])
                .await?
                .map(|row| row.get(0));
            match user {
                // Déjà un utilisateur, ou plus de fiche.
                Some(true) | None => false,
                Some(false) => {
                    // Première connexion de cet utilisateur : la fiche du visiteur devient la sienne. Celle qu'un
                    // consentement de même nom avait ouverte est désormais à un utilisateur.
                    tx.execute(
                        "INSERT INTO persons (project_id, id, is_identified, properties, created_at, first_seen, last_seen,
                                              first_day)
                         SELECT project_id, $3, true, '{}', created_at, first_seen, last_seen, first_day FROM persons
                          WHERE project_id = $1 AND id = $2
                         ON CONFLICT (project_id, id) DO UPDATE SET is_identified = true",
                        &[&project, &from, &into],
                    )
                    .await?;
                    unite(&tx, project, from, into).await?;
                    true
                }
            }
        }
    };
    tx.commit().await?;
    Ok(united)
}

/// Réunit deux personnes d'un site, à la demande d'un membre : `from` disparaît, `into` garde ses propriétés et reçoit
/// celles qu'elle n'avait pas.
pub async fn asked(tx: &Transaction<'_>, project: i64, from: i64, into: i64) -> Result<(), AppError> {
    tx.batch_execute(STATEMENT_TIMEOUT).await?;
    persons::lock(tx, project, &[from, into]).await?;
    let found = tx
        .query_opt(
            "SELECT kept.properties, gone.properties || kept.properties FROM persons kept, persons gone
              WHERE kept.project_id = $1 AND kept.id = $3 AND kept.deleted_at IS NULL
                AND gone.project_id = $1 AND gone.id = $2 AND gone.deleted_at IS NULL",
            &[&project, &from, &into],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let (held, both): (Value, Value) = (found.get(0), found.get(1));
    // Sans retour possible : rien ne se perd sans qu'on l'ait choisi.
    if !persons::fits(&**tx, &held, &both).await? {
        return Err(AppError::bad(
            "Ensemble, ces deux fiches dépassent cent propriétés ou huit Kio. Retirez-en d'abord, puis réunissez-les.",
        ));
    }
    unite(tx, project, from, into).await
}

/// Les deux personnes existent, et leurs verrous sont pris.
async fn unite(tx: &Transaction<'_>, project: i64, from: i64, into: i64) -> Result<(), AppError> {
    let both: [&(dyn tokio_postgres::types::ToSql + Sync); 3] = [&project, &from, &into];
    // La fiche porte le nom du plus ancien de ses identifiants d'utilisateur : ceux qui arrivent passent après les siens, et
    // ceux d'un visiteur sans nom, d'où qu'ils viennent, ne la nomment pas. De deux visiteurs sans nom, seul celui qui reste
    // garde le sien : deux utilisateurs qui s'écriraient comme eux n'entreront pas dans la même fiche.
    tx.execute(
        "UPDATE person_distinct_ids m
            SET person_id = $3, joined = m.joined OR CASE WHEN whose.other THEN NOT whose.named ELSE m.person_id = $2 END,
                created_at = CASE WHEN m.person_id = $2 THEN clock_timestamp() ELSE m.created_at END
           FROM (SELECT p.id, p.is_identified AS named, bool_or(p.is_identified) OVER () AS other
                   FROM persons p WHERE p.project_id = $1 AND p.id IN ($2, $3)) whose
          WHERE m.project_id = $1 AND m.person_id IN ($2, $3) AND m.person_id = whose.id",
        &both,
    )
    .await?;
    // Une personne qui n'est jamais venue n'a pas de première fois.
    tx.execute(
        "UPDATE persons kept SET
             properties = person_properties(kept.properties, gone.properties, NULL, NULL),
             version = kept.version + 1,
             is_identified = kept.is_identified OR gone.is_identified,
             created_at = LEAST(kept.created_at, gone.created_at),
             first_seen = LEAST(CASE WHEN kept.first_day IS NOT NULL OR gone.first_day IS NULL THEN kept.first_seen END,
                                CASE WHEN gone.first_day IS NOT NULL OR kept.first_day IS NULL THEN gone.first_seen END),
             first_day = LEAST(kept.first_day, gone.first_day),
             last_seen = GREATEST(kept.last_seen, gone.last_seen)
           FROM persons gone
          WHERE kept.project_id = $1 AND kept.id = $3 AND gone.project_id = $1 AND gone.id = $2",
        &both,
    )
    .await?;
    // Une cohorte se range : les places que ce paquet donne à celle qui part se voient ensuite, et passent à l'autre.
    tx.execute("SELECT 1 FROM persons WHERE project_id = $1 AND id = $2 FOR UPDATE", &[&project, &from]).await?;
    cohorts::hand_over(&**tx, project, from, into).await?;
    tx.execute("DELETE FROM persons WHERE project_id = $1 AND id = $2", &[&project, &from]).await?;
    follow(tx, project, from, into).await
}

/// Ce qui est écrit sous le numéro `from` appartient désormais à `into`.
async fn follow(tx: &Transaction<'_>, project: i64, from: i64, into: i64) -> Result<(), AppError> {
    let both: [&(dyn tokio_postgres::types::ToSql + Sync); 3] = [&project, &from, &into];
    // Une personne déjà réunie à la première suit : une surcharge mène toujours droit à la personne d'aujourd'hui.
    tx.execute("UPDATE person_overrides SET new_person_id = $3 WHERE project_id = $1 AND new_person_id = $2", &both)
        .await?;
    tx.execute(
        "INSERT INTO person_overrides (project_id, old_person_id, new_person_id) VALUES ($1, $2, $3)
         ON CONFLICT (project_id, old_person_id, session_id) DO UPDATE SET new_person_id = EXCLUDED.new_person_id",
        &both,
    )
    .await?;
    write::move_sessions(tx, project, from, into).await?;
    tx.execute("UPDATE recordings SET actor_id = $3 WHERE project_id = $1 AND actor_id = $2", &both).await?;
    Ok(())
}
