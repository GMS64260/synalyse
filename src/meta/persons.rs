//! Personnes, identifiants distincts et surcharges.
//!
//! Une personne a une fiche dès qu'elle porte un identifiant stable (consentement, utilisateur
//! connecté, import nommé). Un anonyme sans consentement n'en a jamais.

use std::collections::{BTreeSet, HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use deadpool_postgres::Transaction;
use serde_json::{Map, Value};
use tokio_postgres::GenericClient;

use crate::error::AppError;
use crate::ids;
use crate::ingest::normalize::is_ip;
use crate::ingest::{clip, stable_visitor, trait_name};
use crate::store::pg::people::ActorSet;
use crate::store::pg::write;

/// Clé du verrou consultatif d'une identité : visiteur, empreinte ou personne.
pub fn lock_key(project: i64, actor: i64) -> i64 {
    ids::hash_to_id(&[b"synalyse:actor", &project.to_be_bytes(), &actor.to_be_bytes()])
}

/// Prend les verrous de ces personnes jusqu'à la fin de la transaction, comme le rédacteur pour celles d'un lot : ce qui
/// s'écrivait pour elles est fini, le reste attend.
pub async fn lock(tx: &Transaction<'_>, project: i64, people: &[i64]) -> Result<(), AppError> {
    let mut keys: Vec<i64> = people.iter().map(|person| lock_key(project, *person)).collect();
    keys.sort_unstable();
    keys.dedup();
    write::lock_actors(tx, &keys).await
}

/// La personne à laquelle mène un identifiant distinct.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub person: i64,
    /// Identifiant d'un consentement, réuni à un utilisateur : il ne vaut pas pour l'utilisateur qui s'écrirait pareil.
    pub joined: bool,
}

/// Correspondances d'un lot, par (projet, identifiant distinct).
pub type Links = HashMap<(i64, String), Link>;

/// Personnes déjà connues pour des couples (projet, identifiant distinct), en une requête.
pub async fn resolve(tx: &Transaction<'_>, keys: &[(i64, String)]) -> Result<Links, AppError> {
    if keys.is_empty() {
        return Ok(HashMap::new());
    }
    let (projects, distincts): (Vec<i64>, Vec<&str>) = keys.iter().map(|(p, d)| (*p, d.as_str())).unzip();
    let query = tx
        .prepare_cached(
            "SELECT m.project_id, m.distinct_id, m.person_id, m.joined
               FROM unnest($1::bigint[], $2::text[]) AS k(project_id, distinct_id)
               JOIN person_distinct_ids m ON m.project_id = k.project_id AND m.distinct_id = k.distinct_id",
        )
        .await?;
    let rows = tx.query(&query, &[&projects, &distincts]).await?;
    Ok(rows.iter().map(|r| ((r.get(0), r.get(1)), Link { person: r.get(2), joined: r.get(3) })).collect())
}

/// Personne à laquelle mène un identifiant distinct, d'un utilisateur ou d'un consentement.
pub async fn find(
    client: &impl GenericClient,
    project: i64,
    distinct: &str,
    user: bool,
) -> Result<Option<i64>, AppError> {
    let row = client
        .query_opt(
            "SELECT person_id FROM person_distinct_ids
              WHERE project_id = $1 AND distinct_id = $2 AND NOT (joined AND $3)",
            &[&project, &distinct, &user],
        )
        .await?;
    Ok(row.map(|r| r.get(0)))
}

/// Qui un envoi dit être, en un numéro : un utilisateur, ou un consentement qui s'écrirait pareil. Ce n'est jamais celui
/// d'une personne : `stable_visitor`, lui, peut être à une autre ([`taken`]).
pub fn author(project: i64, distinct: &str, user: bool) -> i64 {
    ids::hash_to_id(&[b"synalyse:author", &project.to_be_bytes(), &[u8::from(user)], distinct.as_bytes()])
}

/// Parmi ces numéros (projet, personne), ceux sous lesquels personne ne peut s'ouvrir : une fiche, une personne réunie à
/// une autre ou un effacement en cours y tient déjà ses événements.
pub async fn taken(client: &impl GenericClient, numbers: &[(i64, i64)]) -> Result<HashSet<(i64, i64)>, AppError> {
    if numbers.is_empty() {
        return Ok(HashSet::new());
    }
    let (projects, people): (Vec<i64>, Vec<i64>) = numbers.iter().copied().unzip();
    let rows = client
        .query(
            "WITH k AS MATERIALIZED (SELECT * FROM unnest($1::bigint[], $2::bigint[]) AS k(project_id, person))
             SELECT k.project_id, k.person FROM k JOIN persons p ON p.project_id = k.project_id AND p.id = k.person
             UNION
             SELECT k.project_id, k.person FROM k JOIN person_overrides o
                 ON o.project_id = k.project_id AND o.old_person_id = k.person AND o.session_id = 0
             UNION
             SELECT k.project_id, k.person FROM k JOIN person_erasure_numbers e
                 ON e.project_id = k.project_id AND e.number = k.person",
            &[&projects, &people],
        )
        .await?;
    Ok(rows.iter().map(|row| (row.get(0), row.get(1))).collect())
}

/// Acteur d'un identifiant distinct hors du rédacteur (enregistrements de session) : sa personne si elle existe, sinon le
/// numéro sous lequel elle s'ouvrira. S'il est pris, ses enregistrements l'attendent sous le numéro de leur auteur
/// ([`claim`]).
pub async fn actor_for(client: &impl GenericClient, project: i64, distinct: &str, user: bool) -> Result<i64, AppError> {
    if let Some(person) = find(client, project, distinct, user).await? {
        return Ok(person);
    }
    let number = stable_visitor(project, distinct);
    let free = taken(client, &[(project, number)]).await?.is_empty();
    Ok(if free { number } else { author(project, distinct, user) })
}

/// Fait mener un identifiant à une personne neuve : celui d'un utilisateur qu'un consentement avait pris avant lui. Il
/// n'est plus là si la personne vient d'être effacée : à relire.
pub async fn separate(tx: &Transaction<'_>, project: i64, distinct: &str, person: i64) -> Result<(), AppError> {
    let moved = tx
        .execute(
            "UPDATE person_distinct_ids SET person_id = $3, joined = false, created_at = clock_timestamp()
              WHERE project_id = $1 AND distinct_id = $2",
            &[&project, &distinct, &person],
        )
        .await?;
    if moved == 0 { Err(AppError::Moved) } else { Ok(()) }
}

/// Une personne qui s'ouvre, et le numéro sous lequel ses enregistrements l'attendaient.
pub struct Opened {
    pub project: i64,
    pub waiting: i64,
    pub person: i64,
    /// Effacement en cours de qui portait son identifiant : ce qui a commencé avant n'est pas à elle.
    pub since: Option<DateTime<Utc>>,
}

/// Des personnes s'ouvrent : les enregistrements commencés avant leur première page les rejoignent.
pub async fn claim(tx: &Transaction<'_>, opened: &[Opened]) -> Result<(), AppError> {
    if opened.is_empty() {
        return Ok(());
    }
    let project: Vec<i64> = opened.iter().map(|one| one.project).collect();
    let waiting: Vec<i64> = opened.iter().map(|one| one.waiting).collect();
    let person: Vec<i64> = opened.iter().map(|one| one.person).collect();
    let since: Vec<Option<DateTime<Utc>>> = opened.iter().map(|one| one.since).collect();
    let update = tx
        .prepare_cached(
            "UPDATE recordings r SET actor_id = k.person
               FROM unnest($1::bigint[], $2::bigint[], $3::bigint[], $4::timestamptz[])
                    AS k(project_id, waiting, person, since)
              WHERE r.project_id = k.project_id AND r.actor_id = k.waiting
                AND (k.since IS NULL OR r.started_at > k.since)",
        )
        .await?;
    tx.execute(&update, &[&project, &waiting, &person, &since]).await?;
    Ok(())
}

/// Noms gardés d'un lot pour une même personne, dans chaque liste : bien plus qu'une fiche n'en tient, car certains y sont
/// déjà et d'autres en partent. Le reste est écarté : des milliers de noms envoyés d'un coup retiendraient l'écriture de
/// tous les sites.
const MOST_NAMES: usize = 1000;

/// Ce qu'un envoi change aux propriétés d'une personne. Une clé n'est que dans une des trois listes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    /// Valeurs posées (`$set`).
    pub set: Map<String, Value>,
    /// Valeurs posées seulement si la fiche n'en a pas (`$set_once`).
    pub once: Map<String, Value>,
    /// Propriétés retirées (`$unset`).
    pub unset: BTreeSet<String>,
}

impl Change {
    /// Un changement tel qu'on le demande, où une clé peut être citée deux fois : posée si absente, puis retirée, puis posée.
    pub fn new(set: Map<String, Value>, once: Map<String, Value>, unset: impl IntoIterator<Item = String>) -> Self {
        let mut change = Self { once, ..Self::default() };
        for key in unset {
            change.once.remove(&key);
            change.unset.insert(key);
        }
        for (key, value) in set {
            change.once.remove(&key);
            change.unset.remove(&key);
            change.set.insert(key, value);
        }
        change
    }

    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.once.is_empty() && self.unset.is_empty()
    }

    /// Le même changement, suivi d'un autre.
    pub fn then(&mut self, later: Change) {
        let room = |map: &Map<String, Value>, key: &str| map.len() < MOST_NAMES || map.contains_key(key);
        for (key, value) in later.once {
            if self.unset.contains(&key) {
                // Retirée juste avant : il n'y a plus rien, la valeur est donc posée.
                if room(&self.set, &key) {
                    self.unset.remove(&key);
                    self.set.insert(key, value);
                }
            } else if !self.set.contains_key(&key) && room(&self.once, &key) {
                self.once.entry(key).or_insert(value);
            }
        }
        for key in later.unset {
            self.once.remove(&key);
            self.set.remove(&key);
            if self.unset.len() < MOST_NAMES {
                self.unset.insert(key);
            }
        }
        for (key, value) in later.set {
            if room(&self.set, &key) {
                self.once.remove(&key);
                self.unset.remove(&key);
                self.set.insert(key, value);
            }
        }
    }

    /// Les propriétés d'une fiche après ce changement, et les noms de celles qui ont vraiment changé. Refuse d'en garder trop.
    pub(super) async fn applied(self, tx: &Transaction<'_>, held: Value) -> Result<(Value, Vec<String>), AppError> {
        let Value::Object(held) = held else {
            return Err(AppError::Internal("propriétés illisibles".into()));
        };
        let mut kept = held.clone();
        for (name, value) in self.once {
            kept.entry(name).or_insert(value);
        }
        kept.retain(|name, _| !self.unset.contains(name));
        kept.extend(self.set);
        let changed: BTreeSet<&String> =
            held.keys().chain(kept.keys()).filter(|name| held.get(*name) != kept.get(*name)).collect();
        let changed: Vec<String> = changed.into_iter().cloned().collect();
        let (held, kept) = (Value::Object(held), Value::Object(kept));
        if !changed.is_empty() && !fits(&**tx, &held, &kept).await? {
            return Err(AppError::bad("Trop de propriétés : cent au plus, et huit Kio en tout."));
        }
        Ok((kept, changed))
    }

    /// Paramètres de `person_properties` : posées si absentes, retirées, posées.
    pub(super) fn columns(&self) -> [Option<Value>; 3] {
        let map = |map: &Map<String, Value>| (!map.is_empty()).then(|| Value::Object(map.clone()));
        let gone = (!self.unset.is_empty()).then(|| self.unset.iter().cloned().map(Value::String).collect());
        [map(&self.once), gone, map(&self.set)]
    }
}

/// Ce qu'un lot apporte à la fiche d'une personne.
#[derive(Debug, Clone)]
pub struct Seen {
    pub project_id: i64,
    pub id: i64,
    pub identified: bool,
    /// Changements pliés dans l'ordre du lot.
    pub change: Change,
    pub first: DateTime<Utc>,
    pub last: DateTime<Utc>,
    /// Absent si le lot n'a d'elle que des messages : elle n'est pas venue, et `first` n'est pas une première fois.
    pub first_day: Option<NaiveDate>,
}

impl Seen {
    /// Un événement de plus du lot ; `day` est absent pour un message sur la personne.
    pub fn absorb(&mut self, ts: DateTime<Utc>, day: Option<NaiveDate>) {
        self.last = self.last.max(ts);
        self.first = match (self.first_day, day) {
            (None, Some(_)) => ts,
            (Some(_), None) => self.first,
            _ => self.first.min(ts),
        };
        self.first_day = [self.first_day, day].into_iter().flatten().min();
    }
}

/// Crée ou met à jour les fiches, triées par clé. Une fiche n'est réécrite qu'en cas de
/// changement réel : propriétés, première visite qui recule, personne qui devient identifiée,
/// ou dernière visite qui avance d'au moins une heure. Les fiches neuves sont insérées d'abord ;
/// la mise à jour ne touche ensuite que les lignes qui changent : PostgreSQL ne verrouille pas
/// celles que son `WHERE` écarte, contrairement à `ON CONFLICT DO UPDATE`.
pub async fn upsert(tx: &Transaction<'_>, seen: &[Seen]) -> Result<(), AppError> {
    if seen.is_empty() {
        return Ok(());
    }
    let mut sorted: Vec<&Seen> = seen.iter().collect();
    sorted.sort_by_key(|s| (s.project_id, s.id));
    let project: Vec<i64> = sorted.iter().map(|s| s.project_id).collect();
    let id: Vec<i64> = sorted.iter().map(|s| s.id).collect();
    let identified: Vec<bool> = sorted.iter().map(|s| s.identified).collect();
    let [mut once, mut gone, mut given] = [const { Vec::<Option<Value>>::new() }; 3];
    for seen in &sorted {
        let [a, b, c] = seen.change.columns();
        once.push(a);
        gone.push(b);
        given.push(c);
    }
    let first: Vec<DateTime<Utc>> = sorted.iter().map(|s| s.first).collect();
    let last: Vec<DateTime<Utc>> = sorted.iter().map(|s| s.last).collect();
    let first_day: Vec<Option<NaiveDate>> = sorted.iter().map(|s| s.first_day).collect();
    const ROWS: &str =
        "unnest($1::bigint[], $2::bigint[], $3::bool[], $4::timestamptz[], $5::timestamptz[], $6::date[],
                                $7::jsonb[], $8::jsonb[], $9::jsonb[])
                             AS r(project_id, id, identified, first, last, first_day, once, gone, given)";
    // Un lot ordinaire ne change aucune propriété : la fonction, lente, ne se lit pas.
    const QUIET: &str = "COALESCE(r.once, r.gone, r.given) IS NULL";
    let insert = tx
        .prepare_cached(&format!(
            "INSERT INTO persons (project_id, id, is_identified, properties, version, created_at, first_seen,
                                  last_seen, first_day)
             SELECT r.project_id, r.id, r.identified,
                    CASE WHEN {QUIET} THEN '{{}}' ELSE person_properties('{{}}', r.once, r.gone, r.given) END, 0,
                    r.first, r.first, r.last, r.first_day
               FROM {ROWS}
             ON CONFLICT (project_id, id) DO NOTHING"
        ))
        .await?;
    let params: [&(dyn tokio_postgres::types::ToSql + Sync); 9] =
        [&project, &id, &identified, &first, &last, &first_day, &once, &gone, &given];
    tx.execute(&insert, &params).await?;
    let update = tx
        .prepare_cached(&format!(
            "UPDATE persons p SET
                 properties = CASE WHEN {QUIET} THEN p.properties
                                   ELSE person_properties(p.properties, r.once, r.gone, r.given) END,
                 version = p.version + CASE WHEN {QUIET} THEN 0
                     ELSE (person_properties(p.properties, r.once, r.gone, r.given) <> p.properties)::int END,
                 is_identified = p.is_identified OR r.identified,
                 first_seen = CASE WHEN r.first_day IS NULL THEN p.first_seen
                                   WHEN p.first_day IS NULL THEN r.first
                                   ELSE LEAST(p.first_seen, r.first) END,
                 first_day = LEAST(p.first_day, r.first_day),
                 last_seen = GREATEST(p.last_seen, r.last)
               FROM {ROWS}
              WHERE p.project_id = r.project_id AND p.id = r.id
                AND (CASE WHEN {QUIET} THEN false
                          ELSE person_properties(p.properties, r.once, r.gone, r.given) <> p.properties END
                     OR (r.identified AND NOT p.is_identified)
                     OR (r.first_day IS NOT NULL AND (p.first_day IS NULL OR r.first < p.first_seen))
                     OR r.first_day < p.first_day
                     OR r.last >= p.last_seen + interval '1 hour')"
        ))
        .await?;
    tx.execute(&update, &params).await?;
    Ok(())
}

/// Rattache des identifiants distincts à leur personne. Une correspondance existante n'est jamais déplacée.
pub async fn link(tx: &Transaction<'_>, links: &[(i64, String, i64)]) -> Result<(), AppError> {
    if links.is_empty() {
        return Ok(());
    }
    let mut sorted: Vec<&(i64, String, i64)> = links.iter().collect();
    sorted.sort();
    sorted.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let project: Vec<i64> = sorted.iter().map(|l| l.0).collect();
    let distinct: Vec<&str> = sorted.iter().map(|l| l.1.as_str()).collect();
    let person: Vec<i64> = sorted.iter().map(|l| l.2).collect();
    let insert = tx
        .prepare_cached(
            "INSERT INTO person_distinct_ids (project_id, distinct_id, person_id)
             SELECT * FROM unnest($1::bigint[], $2::text[], $3::bigint[])
             ON CONFLICT DO NOTHING",
        )
        .await?;
    tx.execute(&insert, &[&project, &distinct, &person]).await?;
    Ok(())
}

/// Surcharge limitée à une visite : les événements écrits sous l'empreinte anonyme `old`
/// dans cette visite appartiennent désormais à la personne `new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Override {
    pub project_id: i64,
    pub old: i64,
    pub session_id: i64,
    pub new: i64,
}

pub async fn add_overrides(tx: &Transaction<'_>, overrides: &[Override]) -> Result<(), AppError> {
    if overrides.is_empty() {
        return Ok(());
    }
    let mut sorted = overrides.to_vec();
    sorted.sort();
    let project: Vec<i64> = sorted.iter().map(|o| o.project_id).collect();
    let old: Vec<i64> = sorted.iter().map(|o| o.old).collect();
    let session: Vec<i64> = sorted.iter().map(|o| o.session_id).collect();
    let new: Vec<i64> = sorted.iter().map(|o| o.new).collect();
    let insert = tx
        .prepare_cached(
            "INSERT INTO person_overrides (project_id, old_person_id, session_id, new_person_id)
             SELECT * FROM unnest($1::bigint[], $2::bigint[], $3::bigint[], $4::bigint[])
             ON CONFLICT DO NOTHING",
        )
        .await?;
    tx.execute(&insert, &[&project, &old, &session, &new]).await?;
    Ok(())
}

/// Identifiants sous lesquels les événements d'une personne ont été écrits.
pub async fn actor_set(client: &impl GenericClient, project: i64, person: i64) -> Result<ActorSet, AppError> {
    let mut set = ActorSet { actors: vec![person], visits: Vec::new() };
    for row in client
        .query(
            "SELECT old_person_id, session_id FROM person_overrides WHERE project_id = $1 AND new_person_id = $2
              ORDER BY old_person_id, session_id",
            &[&project, &person],
        )
        .await?
    {
        let (old, session): (i64, i64) = (row.get(0), row.get(1));
        if session == 0 {
            set.actors.push(old);
        } else {
            set.visits.push((old, session));
        }
    }
    Ok(set)
}

/// Fiche d'une personne telle que l'API la présente.
#[derive(Debug, Clone)]
pub struct Person {
    pub id: i64,
    /// Identifiant d'utilisateur donné par le site, pour une personne identifiée.
    pub user: Option<String>,
    pub first_seen: DateTime<Utc>,
    pub last_seen: DateTime<Utc>,
    pub properties: Value,
}

/// Colonnes lues sur `persons p`. Une fiche d'avant la migration 0009 a deux fois son identifiant, avec et sans `u:` : c'est le
/// second qui la nomme.
const COLUMNS: &str = "p.id, p.first_seen, p.last_seen, p.properties,
    CASE WHEN p.is_identified THEN (SELECT m.distinct_id FROM person_distinct_ids m
                                     WHERE m.project_id = p.project_id AND m.person_id = p.id
                                     ORDER BY m.joined, m.distinct_id LIKE 'u:%', m.created_at, m.distinct_id LIMIT 1) END";

fn person(row: &tokio_postgres::Row) -> Person {
    Person { id: row.get(0), first_seen: row.get(1), last_seen: row.get(2), properties: row.get(3), user: row.get(4) }
}

/// Ce que cherche la liste : un motif ILIKE déjà échappé, dans les identifiants des utilisateurs ; et les chiffres par
/// lesquels finit le numéro d'une fiche, s'il s'agit d'un numéro.
#[derive(Debug, Clone)]
pub struct Search {
    pub user: String,
    pub number: Option<String>,
}

/// Ce que garde la liste.
#[derive(Debug, Clone, Default)]
pub struct Only {
    /// Seulement les utilisateurs identifiés.
    pub users: bool,
    pub search: Option<Search>,
    /// Seulement les personnes de cette cohorte.
    pub cohort: Option<i64>,
}

/// Personnes du projet, de la plus récemment vue à la plus ancienne, après `after` (dernière vue
/// et identifiant de la dernière ligne de la page précédente) s'il est donné.
pub async fn list(
    client: &impl GenericClient,
    project: i64,
    after: Option<(DateTime<Utc>, i64)>,
    only: &Only,
    limit: i64,
) -> Result<Vec<Person>, AppError> {
    let (at, id) = after.unzip();
    let search = only.search.as_ref();
    let user = search.map(|search| search.user.as_str());
    let number = search.and_then(|search| search.number.as_deref()).map(|digits| format!("%{digits}"));
    Ok(client
        .query(
            &format!(
                "SELECT {COLUMNS} FROM persons p
                  WHERE p.project_id = $1 AND p.deleted_at IS NULL
                    AND ($2::timestamptz IS NULL OR (p.last_seen <= $2 AND (p.last_seen < $2 OR p.id > $6)))
                    AND (NOT $3 OR p.is_identified)
                    AND ($4::text IS NULL OR p.id::text LIKE $7::text OR (p.is_identified AND EXISTS (
                         SELECT 1 FROM person_distinct_ids m WHERE m.project_id = p.project_id AND m.person_id = p.id
                            AND m.distinct_id ILIKE $4)))
                    AND ($8::int8 IS NULL OR EXISTS (
                         SELECT 1 FROM cohort_people c WHERE c.cohort_id = $8 AND c.person_id = p.id))
                  ORDER BY p.last_seen DESC, p.id LIMIT $5"
            ),
            &[&project, &at, &only.users, &user, &limit, &id, &number, &only.cohort],
        )
        .await?
        .iter()
        .map(person)
        .collect())
}

/// Numéros des fiches qui existent parmi celles-ci.
pub async fn present(client: &impl GenericClient, project: i64, ids: &[i64]) -> Result<Vec<i64>, AppError> {
    let text = "SELECT id FROM persons WHERE project_id = $1 AND id = ANY($2) AND deleted_at IS NULL";
    Ok(client.query(text, &[&project, &ids]).await?.iter().map(|row| row.get(0)).collect())
}

/// Numéros des fiches de ces utilisateurs, un par identifiant connu ; deux identifiants peuvent mener à la même.
pub async fn users(client: &impl GenericClient, project: i64, distinct: &[String]) -> Result<Vec<i64>, AppError> {
    let text = "SELECT m.person_id FROM person_distinct_ids m
                  JOIN persons p ON p.project_id = m.project_id AND p.id = m.person_id AND p.deleted_at IS NULL
                 WHERE m.project_id = $1 AND m.distinct_id = ANY($2) AND NOT m.joined";
    Ok(client.query(text, &[&project, &distinct]).await?.iter().map(|row| row.get(0)).collect())
}

/// Nombre de personnes et de personnes identifiées du projet, ou d'une de ses cohortes.
pub async fn totals(client: &impl GenericClient, project: i64, cohort: Option<i64>) -> Result<(i64, i64), AppError> {
    let row = client
        .query_one(
            "SELECT COUNT(*), COUNT(*) FILTER (WHERE p.is_identified) FROM persons p
              WHERE p.project_id = $1 AND p.deleted_at IS NULL
                AND ($2::int8 IS NULL OR p.id IN (SELECT c.person_id FROM cohort_people c WHERE c.cohort_id = $2))",
            &[&project, &cohort],
        )
        .await?;
    Ok((row.get(0), row.get(1)))
}

pub async fn get(client: &impl GenericClient, project: i64, id: i64) -> Result<Option<Person>, AppError> {
    Ok(client
        .query_opt(
            &format!("SELECT {COLUMNS} FROM persons p WHERE p.project_id = $1 AND p.id = $2 AND p.deleted_at IS NULL"),
            &[&project, &id],
        )
        .await?
        .as_ref()
        .map(person))
}

/// Identifiants distincts d'une personne : celui que l'écran montre d'abord, puis les autres.
pub async fn identifiers(
    client: &impl GenericClient,
    project: i64,
    id: i64,
    limit: i64,
) -> Result<Vec<String>, AppError> {
    Ok(client
        .query(
            "SELECT distinct_id FROM person_distinct_ids WHERE project_id = $1 AND person_id = $2
              ORDER BY joined, distinct_id LIKE 'u:%', created_at, distinct_id LIMIT $3",
            &[&project, &id, &limit],
        )
        .await?
        .iter()
        .map(|row| row.get(0))
        .collect())
}

/// Combien d'identifiants distincts a une personne.
pub async fn identifiers_count(client: &impl GenericClient, project: i64, id: i64) -> Result<i64, AppError> {
    Ok(client
        .query_one(
            "SELECT COUNT(*) FROM person_distinct_ids WHERE project_id = $1 AND person_id = $2",
            &[&project, &id],
        )
        .await?
        .get(0))
}

/// Vrai si une fiche peut passer de ces propriétés-ci à celles-là, d'après la même mesure que `person_properties`.
pub async fn fits(client: &impl GenericClient, held: &Value, next: &Value) -> Result<bool, AppError> {
    Ok(client.query_one("SELECT person_fits($1, $2)", &[held, next]).await?.get(0))
}

/// Refuse, avec la raison, une propriété que le site n'aurait pas pu poser non plus.
pub fn acceptable(name: &str, value: &Value) -> Result<(), AppError> {
    if !trait_name(name) {
        return Err(AppError::bad(format!("Nom de propriété refusé : « {} ».", clip(name, 60))));
    }
    let refused = match value {
        Value::String(text) if is_ip(text) => "une adresse IP ne se garde pas",
        Value::String(text) if text.chars().count() > 1024 => "1 024 caractères au plus",
        Value::String(text) if text.contains('\0') => "caractère nul",
        Value::String(_) | Value::Number(_) | Value::Bool(_) => return Ok(()),
        _ => "du texte, un nombre ou oui/non",
    };
    Err(AppError::bad(format!("Valeur refusée pour « {name} » : {refused}.")))
}

/// Change les propriétés d'une personne ; rend les noms de celles qui ont vraiment changé.
pub async fn change(tx: &Transaction<'_>, project: i64, id: i64, change: Change) -> Result<Vec<String>, AppError> {
    tx.batch_execute("SET LOCAL statement_timeout = '5s'").await?;
    let row = tx
        .query_opt(
            "SELECT properties FROM persons WHERE project_id = $1 AND id = $2 AND deleted_at IS NULL FOR UPDATE",
            &[&project, &id],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let (kept, changed) = change.applied(tx, row.get(0)).await?;
    if changed.is_empty() {
        return Ok(changed);
    }
    tx.execute(
        "UPDATE persons SET properties = $3, version = version + 1 WHERE project_id = $1 AND id = $2",
        &[&project, &id, &kept],
    )
    .await?;
    Ok(changed)
}

/// Fiches de ces personnes, de la plus récemment vue à la plus ancienne.
pub async fn several(client: &impl GenericClient, project: i64, ids: &[i64]) -> Result<Vec<Person>, AppError> {
    Ok(client
        .query(
            &format!(
                "SELECT {COLUMNS} FROM persons p WHERE p.project_id = $1 AND p.id = ANY($2) AND p.deleted_at IS NULL
                  ORDER BY p.last_seen DESC, p.id"
            ),
            &[&project, &ids],
        )
        .await?
        .iter()
        .map(person)
        .collect())
}

/// Premier jour de chaque personne arrivée pendant la période (cohortes de rétention).
pub async fn first_days(
    client: &impl GenericClient,
    project: i64,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<(i64, NaiveDate)>, AppError> {
    Ok(client
        .query(
            "SELECT id, first_day FROM persons WHERE project_id = $1 AND first_day BETWEEN $2 AND $3",
            &[&project, &from, &to],
        )
        .await?
        .iter()
        .map(|r| (r.get(0), r.get(1)))
        .collect())
}

/// Supprime les personnes inactives depuis `before`, avec leurs identifiants et leurs surcharges. Celle dont un
/// enregistrement reste, d'une conservation plus longue, garde sa fiche : sans elle, on ne saurait plus l'effacer.
pub async fn purge_inactive(client: &impl GenericClient, project: i64, before: DateTime<Utc>) -> Result<u64, AppError> {
    let gone: Vec<i64> = client
        .query(
            "DELETE FROM persons p WHERE p.project_id = $1 AND p.last_seen < $2
                AND NOT EXISTS (SELECT 1 FROM recordings r WHERE r.project_id = p.project_id AND r.actor_id = p.id)
             RETURNING p.id",
            &[&project, &before],
        )
        .await?
        .iter()
        .map(|r| r.get(0))
        .collect();
    detach(client, project, &gone).await?;
    Ok(gone.len() as u64)
}

/// Supprime des personnes, leurs identifiants et leurs surcharges ; rend le nombre de fiches.
pub async fn remove(client: &impl GenericClient, project: i64, gone: &[i64]) -> Result<u64, AppError> {
    let removed =
        client.execute("DELETE FROM persons WHERE project_id = $1 AND id = ANY($2)", &[&project, &gone]).await?;
    detach(client, project, gone).await?;
    Ok(removed)
}

/// Supprime les identifiants et les surcharges de personnes qui n'ont plus de fiche.
async fn detach(client: &impl GenericClient, project: i64, gone: &[i64]) -> Result<(), AppError> {
    if gone.is_empty() {
        return Ok(());
    }
    client
        .execute("DELETE FROM person_distinct_ids WHERE project_id = $1 AND person_id = ANY($2)", &[&project, &gone])
        .await?;
    client
        .execute("DELETE FROM person_overrides WHERE project_id = $1 AND new_person_id = ANY($2)", &[&project, &gone])
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Des noms par centaines dans un même lot n'empêchent pas une propriété connue de changer, et restent bornés.
    #[test]
    fn a_crowd_of_names_does_not_hide_a_known_one() {
        let set = |names: std::ops::Range<usize>| Change {
            set: names.map(|n| (format!("n{n}"), Value::from(n))).collect(),
            ..Change::default()
        };
        let mut change = Change::default();
        for from in (0..300).step_by(30) {
            change.then(set(from..from + 30));
        }
        change.then(Change { set: Map::from_iter([("offre".to_owned(), "pro".into())]), ..Change::default() });
        assert_eq!((change.set.len(), &change.set["offre"]), (301, &Value::from("pro")));
        change.then(set(300..5000));
        assert_eq!(change.set.len(), MOST_NAMES);
    }
}
