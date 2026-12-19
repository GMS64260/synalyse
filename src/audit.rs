//! Journal d'audit (architecture § 8.1) : qui a fait quoi, sur quoi, quand, par quelle requête.
//!
//! - `record` s'appelle dans la transaction du changement : l'action et sa trace sont validées
//!   ensemble, ou pas du tout.
//! - Ni secret ni valeur de jeton : avant et après ne gardent que des réglages et des noms.
//! - Ajout seul : le rôle application n'a ni UPDATE, ni DELETE, ni TRUNCATE sur `audit_log`
//!   (`maint::grant`). La purge passe par la connexion propriétaire (tâche `audit_purge`), et
//!   s'écrit elle-même au journal.
//! - Adresse IP des utilisateurs de l'interface (décision 7) : pour les seuls événements
//!   d'authentification (`auth.…`), complète, tronquée (/24, /48) ou absente selon le réglage de
//!   l'organisation, effacée après `audit_ip_days` (183 par défaut). Ce chemin est distinct de
//!   l'ingestion : l'adresse d'un visiteur n'y entre jamais.

use std::net::IpAddr;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use tokio_postgres::GenericClient;

use crate::authz::Actor;
use crate::error::AppError;
use crate::jobs::{Next, Step};

/// Durée de garde des entrées sans organisation (connexions refusées d'un compte inconnu,
/// comptes du support, commandes d'administration).
pub const INSTANCE_RETENTION_DAYS: i32 = 365;
/// Durée de garde des adresses IP des entrées sans organisation.
pub const INSTANCE_IP_DAYS: i32 = 183;
/// Garde minimale du journal d'une organisation (un an) : le réglage ne peut que l'allonger.
pub const MIN_RETENTION_DAYS: i32 = 365;
/// Garde maximale des adresses IP (décision 7 : six mois) : le réglage ne peut que la raccourcir.
pub const MAX_IP_DAYS: i32 = 183;
/// Lignes traitées par étape de la purge.
const PURGE_BATCH: i64 = 10_000;

/// Une entrée à écrire.
#[derive(Debug, Clone)]
pub struct Entry {
    pub org_id: Option<i64>,
    pub project_id: Option<i64>,
    pub actor: Actor,
    /// Libellé d'un auteur système (commande, tâche) ; les autres sont lus en base.
    pub system: &'static str,
    pub action: &'static str,
    pub target_type: &'static str,
    pub target_id: String,
    pub before: Option<Value>,
    pub after: Option<Value>,
    pub ip: Option<IpAddr>,
}

impl Entry {
    pub fn new(actor: Actor, action: &'static str) -> Self {
        Self {
            org_id: None,
            project_id: None,
            actor,
            system: "",
            action,
            target_type: "",
            target_id: String::new(),
            before: None,
            after: None,
            ip: None,
        }
    }

    pub fn system(label: &'static str, action: &'static str) -> Self {
        Self { system: label, ..Self::new(Actor::System, action) }
    }

    pub fn org(mut self, org: Option<i64>) -> Self {
        self.org_id = org;
        self
    }

    pub fn project(mut self, project: Option<i64>) -> Self {
        self.project_id = project;
        self
    }

    pub fn target(mut self, kind: &'static str, id: impl ToString) -> Self {
        self.target_type = kind;
        self.target_id = id.to_string();
        self
    }

    pub fn before(mut self, value: Value) -> Self {
        self.before = Some(value);
        self
    }

    pub fn after(mut self, value: Value) -> Self {
        self.after = Some(value);
        self
    }

    /// Adresse de l'utilisateur de l'interface : gardée pour les seuls événements d'authentification.
    pub fn ip(mut self, ip: IpAddr) -> Self {
        self.ip = Some(ip);
        self
    }

    /// Avant et après réduits aux clés qui changent.
    pub fn changes(mut self, before: &Value, after: &Value) -> Self {
        let (b, a) = diff(before, after);
        self.before = Some(b);
        self.after = Some(a);
        self
    }
}

/// Clés d'un objet JSON dont la valeur change, avant et après.
pub fn diff(before: &Value, after: &Value) -> (Value, Value) {
    let empty = serde_json::Map::new();
    let (b, a) = (before.as_object().unwrap_or(&empty), after.as_object().unwrap_or(&empty));
    let mut old = serde_json::Map::new();
    let mut new = serde_json::Map::new();
    for key in b.keys().chain(a.keys().filter(|k| !b.contains_key(*k))) {
        let (x, y) = (b.get(key).unwrap_or(&Value::Null), a.get(key).unwrap_or(&Value::Null));
        if x != y {
            old.insert(key.clone(), x.clone());
            new.insert(key.clone(), y.clone());
        }
    }
    (Value::Object(old), Value::Object(new))
}

fn actor_columns(actor: Actor) -> (&'static str, Option<i64>) {
    match actor {
        Actor::User(id) => ("user", Some(id)),
        Actor::Token(id) => ("token", Some(id)),
        Actor::Support { user, .. } => ("support", Some(user)),
        Actor::System => ("system", None),
        Actor::Anonymous => ("anonymous", None),
    }
}

/// Vrai si une entrée identique (même organisation, même site, même auteur, même action, même
/// cible, même détail : pour le support, le détail nomme l'accès) a été écrite depuis moins de
/// `minutes` : de quoi regrouper les consultations répétées d'une même page, le journal étant en
/// ajout seul.
pub async fn written_recently(client: &impl GenericClient, entry: &Entry, minutes: i32) -> Result<bool, AppError> {
    let (kind, actor_id) = actor_columns(entry.actor);
    let row = client
        .query_opt(
            "SELECT 1 FROM audit_log
              WHERE org_id = $1 AND at > now() - make_interval(mins => $2)
                AND project_id IS NOT DISTINCT FROM $3 AND actor_type = $4 AND actor_id IS NOT DISTINCT FROM $5
                AND action = $6 AND target_type = $7 AND target_id = $8 AND after IS NOT DISTINCT FROM $9
              LIMIT 1",
            &[
                &entry.org_id,
                &minutes,
                &entry.project_id,
                &kind,
                &actor_id,
                &entry.action,
                &entry.target_type,
                &entry.target_id,
                &entry.after,
            ],
        )
        .await?;
    Ok(row.is_some())
}

/// Écrit une entrée, dans la transaction de l'action si `client` en est une.
pub async fn record(client: &impl GenericClient, entry: Entry) -> Result<(), AppError> {
    let (kind, actor_id) = actor_columns(entry.actor);
    let grant = match entry.actor {
        Actor::Support { grant, .. } => Some(grant),
        _ => None,
    };
    let ip = entry.ip.filter(|_| entry.action.starts_with("auth.")).map(|ip| ip.to_string());
    let request = crate::request::current_id();
    client
        .execute(
            "INSERT INTO audit_log (org_id, project_id, actor_type, actor_id, actor_label, action, target_type,
                                    target_id, before, after, request_id, ip)
             SELECT $1, $2, $3, $4,
                    CASE $3 WHEN 'token' THEN COALESCE((SELECT name FROM api_tokens WHERE id = $4), '')
                            WHEN 'system' THEN $12::text
                            WHEN 'anonymous' THEN ''
                            ELSE COALESCE((SELECT email FROM users WHERE id = $4), '') END
                      || CASE WHEN $13::bigint IS NULL THEN '' ELSE ' (accès du support n° ' || $13::bigint || ')' END,
                    $5, $6, $7, $8, $9, $10,
                    CASE WHEN $11::text IS NULL THEN NULL
                         WHEN COALESCE(o.audit_ip, 'full') = 'full' THEN $11::text::inet
                         WHEN o.audit_ip = 'truncated'
                              THEN network(set_masklen($11::text::inet,
                                                       CASE family($11::text::inet) WHEN 4 THEN 24 ELSE 48 END))::inet
                         ELSE NULL END
               FROM (SELECT 1) AS one LEFT JOIN organizations o ON o.id = $1",
            &[
                &entry.org_id,
                &entry.project_id,
                &kind,
                &actor_id,
                &entry.action,
                &entry.target_type,
                &entry.target_id,
                &entry.before,
                &entry.after,
                &request,
                &ip,
                &entry.system,
                &grant,
            ],
        )
        .await?;
    Ok(())
}

/// Événement d'authentification d'un compte (ou d'un compte inconnu, `user` absent) : une entrée
/// par organisation du compte, pour que chacune voie les connexions de ses membres.
///
/// Une connexion refusée ou bloquée n'a pas d'auteur connu : n'importe qui peut taper l'adresse
/// d'un membre. Elle est donc écrite au nom d'un auteur anonyme ; le compte visé reste la cible,
/// et son adresse e-mail figure dans `after.account`. L'adresse tapée pour un compte inconnu
/// n'est jamais écrite (une faute de frappe peut contenir un mot de passe).
pub async fn record_auth(
    client: &impl GenericClient,
    action: &'static str,
    user: Option<i64>,
    ip: IpAddr,
    detail: Option<Value>,
) -> Result<(), AppError> {
    let (account, orgs): (Option<String>, Vec<Option<i64>>) = match user {
        Some(user) => {
            let rows = client
                .query(
                    "SELECT u.email, m.org_id FROM users u LEFT JOIN memberships m ON m.user_id = u.id
                      WHERE u.id = $1 ORDER BY m.org_id",
                    &[&user],
                )
                .await?;
            (rows.first().map(|r| r.get(0)), rows.iter().filter_map(|r| r.get::<_, Option<i64>>(1)).map(Some).collect())
        }
        None => (None, Vec::new()),
    };
    let refused = auth_refused(action);
    let actor = match user {
        Some(user) if !refused => Actor::User(user),
        _ => Actor::Anonymous,
    };
    let mut after = detail.unwrap_or(Value::Null);
    if refused && let Some(account) = account {
        match &mut after {
            Value::Object(map) => {
                map.insert("account".into(), Value::String(account));
            }
            _ => after = json!({ "account": account }),
        }
    }
    for org in if orgs.is_empty() { vec![None] } else { orgs } {
        let mut entry = Entry::new(actor, action).org(org).ip(ip);
        if let Some(user) = user {
            entry = entry.target("user", user);
        }
        if !after.is_null() {
            entry = entry.after(after.clone());
        }
        record(client, entry).await?;
    }
    Ok(())
}

/// Événement d'une tentative refusée : son auteur n'est pas le compte visé.
fn auth_refused(action: &str) -> bool {
    matches!(action, "auth.login_failed" | "auth.login_blocked")
}

/// Entrées du journal d'une organisation, de la plus récente à la plus ancienne, après la
/// position `after` (instant, identifiant) de la page précédente. Chacune avec sa position.
pub async fn page(
    client: &impl GenericClient,
    org: i64,
    after: Option<(DateTime<Utc>, i64)>,
    limit: i64,
    action: Option<&str>,
    project: Option<i64>,
) -> Result<Vec<(DateTime<Utc>, i64, Value)>, AppError> {
    let (at, id) = after.unzip();
    let rows = client
        .query(
            "SELECT id, at, project_id, actor_type, actor_label, action, target_type, target_id, before, after,
                    request_id, abbrev(ip)
               FROM audit_log
              WHERE org_id = $1
                AND ($2::timestamptz IS NULL OR (at, id) < ($2, $6::bigint))
                AND ($3::text IS NULL OR starts_with(action, $3))
                AND ($4::bigint IS NULL OR project_id = $4)
              ORDER BY at DESC, id DESC LIMIT $5",
            &[&org, &at, &action, &project, &limit, &id],
        )
        .await?;
    Ok(rows
        .iter()
        .map(|r| {
            let entry = json!({
                "id": r.get::<_, i64>(0),
                "at": r.get::<_, DateTime<Utc>>(1),
                "project_id": r.get::<_, Option<i64>>(2),
                "actor": { "type": r.get::<_, String>(3), "label": r.get::<_, String>(4) },
                "action": r.get::<_, String>(5),
                "target": { "type": r.get::<_, String>(6), "id": r.get::<_, String>(7) },
                "before": r.get::<_, Option<Value>>(8),
                "after": r.get::<_, Option<Value>>(9),
                "request_id": r.get::<_, Option<String>>(10),
                "ip": r.get::<_, Option<String>>(11),
            });
            (r.get(1), r.get(0), entry)
        })
        .collect())
}

/// Périmètre d'une purge : une organisation, ou le journal de l'instance (`org` absent).
struct Scope {
    org: Option<i64>,
    retention_days: i32,
    ip_days: i32,
    ip_mode: String,
}

impl Scope {
    /// Filtre SQL du périmètre, sur l'index `(org_id, at)` : `$1` est l'organisation.
    fn filter(&self) -> &'static str {
        match self.org {
            Some(_) => "org_id = $1",
            None => "org_id IS NULL AND $1::bigint IS NULL",
        }
    }
}

/// Une étape de la tâche `audit_purge`, par la connexion propriétaire, organisation par
/// organisation (index `(org_id, at)` et son index partiel des adresses) : entrées plus anciennes
/// que la garde de leur organisation, jamais moins d'un an ([`MIN_RETENTION_DAYS`]) ; adresses IP
/// plus anciennes que la leur, jamais plus de six mois ([`MAX_IP_DAYS`]) ; puis réglage « tronquée »
/// ou « aucune » appliqué aux adresses déjà écrites. Chaque organisation touchée reçoit une entrée
/// `audit.purge` avec les comptes et les gardes appliquées.
///
/// Les gardes lues en base sont bornées ici, côté propriétaire, en plus des contraintes de la
/// table : le rôle application, qui peut modifier `organizations`, ne fait pas effacer par la
/// purge l'année écoulée.
pub async fn purge(tx: &impl GenericClient, now: DateTime<Utc>) -> Result<Step, AppError> {
    // Organisations qui ont quelque chose à purger, par une sonde d'index chacune.
    let rows = tx
        .query(
            "SELECT o.id, GREATEST(o.audit_retention_days, $2), LEAST(o.audit_ip_days, $3), o.audit_ip
               FROM organizations o
              WHERE EXISTS (SELECT 1 FROM audit_log a
                             WHERE a.org_id = o.id
                               AND a.at < $1::timestamptz - make_interval(days => GREATEST(o.audit_retention_days, $2)))
                 OR EXISTS (SELECT 1 FROM audit_log a
                             WHERE a.org_id = o.id AND a.ip IS NOT NULL
                               AND (o.audit_ip = 'none'
                                    OR a.at < $1::timestamptz - make_interval(days => LEAST(o.audit_ip_days, $3))
                                    OR (o.audit_ip = 'truncated'
                                        AND masklen(a.ip) = CASE family(a.ip) WHEN 4 THEN 32 ELSE 128 END)))
              ORDER BY o.id",
            &[&now, &MIN_RETENTION_DAYS, &MAX_IP_DAYS],
        )
        .await?;
    let mut scopes = vec![Scope {
        org: None,
        retention_days: INSTANCE_RETENTION_DAYS,
        ip_days: INSTANCE_IP_DAYS,
        ip_mode: "full".into(),
    }];
    scopes.extend(rows.iter().map(|r| Scope {
        org: Some(r.get(0)),
        retention_days: r.get(1),
        ip_days: r.get(2),
        ip_mode: r.get(3),
    }));

    let mut budget = PURGE_BATCH;
    let mut totals = [0i64; 3];
    for scope in &scopes {
        if budget <= 0 {
            break;
        }
        let counts = purge_scope(tx, scope, now, &mut budget).await?;
        if counts.iter().all(|n| *n == 0) {
            continue;
        }
        for (total, n) in totals.iter_mut().zip(counts) {
            *total += n;
        }
        let entry = Entry::system("tâche audit_purge", "audit.purge").org(scope.org).after(json!({
            "deleted": counts[0],
            "ip_cleared": counts[1],
            "ip_truncated": counts[2],
            "at": now,
            "retention_days": scope.retention_days,
            "ip_days": scope.ip_days,
        }));
        record(tx, entry).await?;
    }
    let line = (totals.iter().any(|n| *n > 0)).then(|| {
        format!(
            "audit_purge : {} entrée(s) supprimée(s), {} adresse(s) effacée(s), {} tronquée(s)",
            totals[0], totals[1], totals[2]
        )
    });
    Ok(Step {
        rows: totals.iter().sum::<i64>() as u64,
        ..Step::new(if budget <= 0 { Next::Continue } else { Next::Interval }, line)
    })
}

/// Purge d'un périmètre, dans la limite de `budget` lignes : [supprimées, adresses effacées,
/// adresses tronquées].
async fn purge_scope(
    tx: &impl GenericClient,
    scope: &Scope,
    now: DateTime<Utc>,
    budget: &mut i64,
) -> Result<[i64; 3], AppError> {
    let filter = scope.filter();
    let mut counts = [0i64; 3];
    let cutoff = now - chrono::Duration::days(i64::from(scope.retention_days.max(MIN_RETENTION_DAYS)));
    counts[0] = tx
        .execute(
            &format!(
                "DELETE FROM audit_log WHERE id IN (
                   SELECT id FROM audit_log WHERE {filter} AND at < $2 ORDER BY at LIMIT $3)"
            ),
            &[&scope.org, &cutoff, &*budget],
        )
        .await? as i64;
    *budget -= counts[0];
    if *budget <= 0 {
        return Ok(counts);
    }
    // « Aucune » efface toutes les adresses, y compris celles écrites avant le réglage.
    let ip_cutoff = if scope.ip_mode == "none" {
        now + chrono::Duration::days(1)
    } else {
        now - chrono::Duration::days(i64::from(scope.ip_days.clamp(1, MAX_IP_DAYS)))
    };
    counts[1] = tx
        .execute(
            &format!(
                "UPDATE audit_log SET ip = NULL WHERE id IN (
                   SELECT id FROM audit_log WHERE {filter} AND ip IS NOT NULL AND at < $2 ORDER BY at LIMIT $3)"
            ),
            &[&scope.org, &ip_cutoff, &*budget],
        )
        .await? as i64;
    *budget -= counts[1];
    if *budget <= 0 || scope.ip_mode != "truncated" {
        return Ok(counts);
    }
    counts[2] = tx
        .execute(
            &format!(
                "UPDATE audit_log SET ip = network(set_masklen(ip, CASE family(ip) WHEN 4 THEN 24 ELSE 48 END))::inet
                  WHERE id IN (SELECT id FROM audit_log
                                WHERE {filter} AND ip IS NOT NULL
                                  AND masklen(ip) = CASE family(ip) WHEN 4 THEN 32 ELSE 128 END
                                LIMIT $2)"
            ),
            &[&scope.org, &*budget],
        )
        .await? as i64;
    *budget -= counts[2];
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_keep_only_what_moves() {
        let before = json!({"name": "A", "timezone": "UTC", "domains": ["a.fr"], "retention": 395});
        let after = json!({"name": "B", "timezone": "UTC", "domains": ["a.fr", "b.fr"], "retention": 395, "new": 1});
        let (b, a) = diff(&before, &after);
        assert_eq!(b, json!({"name": "A", "domains": ["a.fr"], "new": null}));
        assert_eq!(a, json!({"name": "B", "domains": ["a.fr", "b.fr"], "new": 1}));
        assert_eq!(diff(&before, &before), (json!({}), json!({})));
    }

    #[test]
    fn addresses_are_kept_for_authentication_only() {
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        let login = Entry::new(Actor::User(1), "auth.login").ip(ip);
        assert_eq!(login.ip.filter(|_| login.action.starts_with("auth.")), Some(ip));
        let token = Entry::new(Actor::User(1), "token.create").ip(ip);
        assert_eq!(token.ip.filter(|_| token.action.starts_with("auth.")), None, "jamais hors authentification");
    }

    #[test]
    fn refused_logins_have_no_author() {
        assert!(auth_refused("auth.login_failed"));
        assert!(auth_refused("auth.login_blocked"));
        assert!(!auth_refused("auth.login"));
        assert!(!auth_refused("auth.logout"));
    }

    #[test]
    fn purge_scope_uses_the_index() {
        let org = Scope { org: Some(3), retention_days: 400, ip_days: 30, ip_mode: "full".into() };
        assert_eq!(org.filter(), "org_id = $1");
        let instance = Scope { org: None, retention_days: 365, ip_days: 183, ip_mode: "full".into() };
        assert!(instance.filter().starts_with("org_id IS NULL"));
    }

    #[test]
    fn actors_map_to_columns() {
        assert_eq!(actor_columns(Actor::User(3)), ("user", Some(3)));
        assert_eq!(actor_columns(Actor::Support { user: 4, grant: 9 }), ("support", Some(4)));
        assert_eq!(actor_columns(Actor::Token(5)), ("token", Some(5)));
        assert_eq!(actor_columns(Actor::System), ("system", None));
    }
}
