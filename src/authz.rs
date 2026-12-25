//! Point d'autorisation unique (architecture § 8.1) : `check(principal, portée, permission,
//! ressource)`.
//!
//! Toute route de l'API passe par ici avant de lire ou d'écrire quoi que ce soit ; une couche
//! posée sur le routeur de `/api` (`guard`) refuse une réponse réussie qui ne l'aurait pas fait.
//!
//! - **Rôle sur un projet** : celui de `project_memberships` s'il y en a un, sinon le rôle dans
//!   l'organisation. Les propriétaires et administrateurs de l'organisation gardent le leur sur
//!   tous ses projets. Le rôle de projet `none` retire tout accès au projet.
//! - **Jetons d'API** : leur seul projet, ou tous ceux de leur organisation, selon leur portée :
//!   `read` (analyses), `read_personal` (analyses, personnes et enregistrements), `ingest`, `erase`
//!   (effacer une personne), `admin`. De l'organisation elle-même, un jeton ne voit que le nom et les projets ; avec la
//!   portée `admin`, il en crée.
//! - **Support** : un compte du personnel (`users.support_staff`) n'a aucun droit propre sur les
//!   organisations dont il n'est pas membre. Un administrateur de l'organisation lui ouvre un
//!   accès borné dans le temps (`support_grants`), en lecture seule par défaut, avec ou sans les
//!   personnes et les enregistrements ; « avec modifications » ne couvre que les objectifs, les
//!   entonnoirs et les analyses, jamais les réglages d'un site. Chaque action passée par cet accès est écrite au
//!   journal d'audit de l'organisation, qui le lit, avec la personne ou l'enregistrement consulté.
//!
//! - **Lien de partage** : [`shared`] ouvre à qui le suit un seul tableau, ou une seule analyse, sans compte. Le
//!   créer demande [`Permission::ManageShares`], qu'aucun jeton ni accès du support ne donne.
//!
//! Un projet inconnu, d'une autre organisation ou fermé à l'utilisateur donne la même réponse
//! (404) : son existence ne fuit pas. Un droit manquant sur un projet visible donne 403.
//!
//! Un site mesuré sans bandeau (`crate::exempt`) n'ouvre à personne ses personnes ni ses
//! enregistrements, quel que soit le droit de l'appelant : 403, avec la raison.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use tokio_postgres::GenericClient;
use utoipa::ToSchema;

use crate::audit;
use crate::auth::{Principal, Scope, Target};
use crate::error::AppError;
use crate::exempt;
use crate::ids;

/// Catalogue des permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// Lire son propre compte (`/me`).
    ReadAccount,
    /// Voir un projet et ses réglages.
    ReadProject,
    /// Lire les analyses : audience, tendances, objectifs, entonnoirs, parcours, rétention.
    ReadAnalytics,
    /// Voir les personnes : liste, fiche, fil d'activité.
    ViewPeople,
    /// Corriger les propriétés d'une personne, ou la réunir à une autre.
    ManagePeople,
    /// Effacer une personne et tout ce qu'elle a fait. Reste ouvert en mode sans bandeau : un site a pu connaître des
    /// personnes avant.
    ErasePeople,
    /// Voir et rejouer les enregistrements de session.
    ViewRecordings,
    /// Supprimer un enregistrement.
    DeleteRecordings,
    /// Gérer les objectifs, les entonnoirs et les analyses enregistrées.
    ManageDefinitions,
    /// Ouvrir un tableau ou une analyse par un lien, et changer ce qu'un lien montre déjà. Depuis une session
    /// seulement : ce que voit le public se décide par une personne de l'organisation.
    ManageShares,
    /// Laisser sortir par un lien une analyse qui pourrait nommer quelqu'un. Depuis une session seulement.
    ApproveShares,
    /// Importer des événements datés.
    Ingest,
    /// Gérer les jetons d'API.
    ManageTokens,
    /// Donner un rôle propre à un projet.
    ManageMembers,
    /// Administrer le projet : nom, domaines, fuseau, conservation, enregistrements, Matomo.
    AdminProject,
    /// Supprimer le projet et toutes ses données.
    DeleteProject,
    /// Voir l'organisation et ses projets.
    ReadOrganization,
    /// Créer un projet dans l'organisation.
    CreateProject,
    /// Administrer l'organisation : son nom, le journal d'audit, ses jetons.
    AdminOrganization,
    /// Lire le journal d'audit de l'organisation.
    ReadAudit,
    /// Ouvrir et fermer l'accès du support.
    ManageSupport,
    /// Voir l'état du service (page « État »).
    ViewStatus,
}

impl Permission {
    #[cfg(test)]
    pub const ALL: [Permission; 22] = [
        Self::ReadAccount,
        Self::ReadProject,
        Self::ReadAnalytics,
        Self::ViewPeople,
        Self::ManagePeople,
        Self::ErasePeople,
        Self::ViewRecordings,
        Self::DeleteRecordings,
        Self::ManageDefinitions,
        Self::ManageShares,
        Self::ApproveShares,
        Self::Ingest,
        Self::ManageTokens,
        Self::ManageMembers,
        Self::AdminProject,
        Self::DeleteProject,
        Self::ReadOrganization,
        Self::CreateProject,
        Self::AdminOrganization,
        Self::ReadAudit,
        Self::ManageSupport,
        Self::ViewStatus,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::ReadAccount => "read_account",
            Self::ReadProject => "read_project",
            Self::ReadAnalytics => "read_analytics",
            Self::ViewPeople => "view_people",
            Self::ManagePeople => "manage_people",
            Self::ErasePeople => "erase_people",
            Self::ViewRecordings => "view_recordings",
            Self::DeleteRecordings => "delete_recordings",
            Self::ManageDefinitions => "manage_definitions",
            Self::ManageShares => "manage_shares",
            Self::ApproveShares => "approve_shares",
            Self::Ingest => "ingest",
            Self::ManageTokens => "manage_tokens",
            Self::ManageMembers => "manage_members",
            Self::AdminProject => "admin_project",
            Self::DeleteProject => "delete_project",
            Self::ReadOrganization => "read_organization",
            Self::CreateProject => "create_project",
            Self::AdminOrganization => "admin_organization",
            Self::ReadAudit => "read_audit",
            Self::ManageSupport => "manage_support",
            Self::ViewStatus => "view_status",
        }
    }

    /// Lecture qui montre une personne à la fois : le mode sans bandeau d'un site la ferme.
    fn shows_people(self) -> bool {
        matches!(self, Self::ViewPeople | Self::ManagePeople | Self::ViewRecordings)
    }

    fn level(self) -> Level {
        match self {
            Self::ReadAccount => Level::Account,
            Self::ReadOrganization
            | Self::CreateProject
            | Self::AdminOrganization
            | Self::ReadAudit
            | Self::ManageSupport
            | Self::ViewStatus => Level::Organization,
            _ => Level::Project,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Account,
    Organization,
    Project,
}

/// Rôle d'un utilisateur, dans une organisation ou sur un projet, du moins au plus puissant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Rôle de projet seulement : aucun accès au projet.
    None,
    Viewer,
    Member,
    Admin,
    Owner,
}

impl Role {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "none" => Some(Self::None),
            "viewer" => Some(Self::Viewer),
            "member" => Some(Self::Member),
            "admin" => Some(Self::Admin),
            "owner" => Some(Self::Owner),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Viewer => "viewer",
            Self::Member => "member",
            Self::Admin => "admin",
            Self::Owner => "owner",
        }
    }

    /// Rôle effectif sur un projet : les administrateurs de l'organisation gardent le leur, les
    /// autres prennent celui du projet s'il y en a un.
    pub fn on_project(org: Role, project: Option<Role>) -> Role {
        if org >= Role::Admin { org } else { project.unwrap_or(org) }
    }

    pub fn allows(self, permission: Permission) -> bool {
        use Permission::*;
        match permission {
            ReadAccount => false,
            ReadProject | ReadAnalytics | ViewPeople | ViewRecordings | ReadOrganization => self >= Role::Viewer,
            DeleteRecordings | ManagePeople | ManageDefinitions | ManageShares => self >= Role::Member,
            Ingest | ErasePeople | ManageTokens | ManageMembers | AdminProject | ApproveShares => self >= Role::Admin,
            CreateProject | AdminOrganization | ReadAudit | ManageSupport | ViewStatus => self >= Role::Admin,
            // Sans retour possible : aux seuls propriétaires de l'organisation (un rôle de projet ne l'est jamais).
            DeleteProject => self >= Role::Owner,
        }
    }
}

/// Ce que permet la portée d'un jeton d'API sur un projet qu'il ouvre. La description OpenAPI en
/// tire les portées annoncées pour chaque route (test de `api::doc`).
pub fn token_allows(scope: Scope, permission: Permission) -> bool {
    use Permission::*;
    match scope {
        // Un jeton de lecture circule (tableaux de bord tiers, adresses `?token_auth=`) : les
        // personnes et les enregistrements demandent une portée explicite.
        Scope::Read => matches!(permission, ReadProject | ReadAnalytics),
        Scope::ReadPersonal => matches!(permission, ReadProject | ReadAnalytics | ViewPeople | ViewRecordings),
        Scope::Ingest => permission == Ingest,
        Scope::Erase => permission == ErasePeople,
        // Un jeton ne donne jamais d'accès à une personne, ni au public ; volé, il n'efface pas un site.
        Scope::Admin => {
            permission.level() == Level::Project
                && !matches!(permission, ManageMembers | ManageShares | ApproveShares | DeleteProject)
        }
    }
}

/// Ce que permet la portée d'un jeton d'organisation sur l'organisation elle-même : la voir avec
/// ses projets et, avec `admin`, en créer. Jamais ses réglages, son journal, l'accès du support ni
/// ses jetons : un jeton volé ne se donne pas de successeur aussi large, et ne raccourcit pas la
/// garde du journal où il a laissé ses traces.
pub fn org_token_allows(scope: Scope, permission: Permission) -> bool {
    match permission {
        Permission::ReadOrganization => !matches!(scope, Scope::Ingest | Scope::Erase),
        Permission::CreateProject => scope == Scope::Admin,
        _ => false,
    }
}

/// Accès ouvert au support par une organisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant {
    pub id: i64,
    /// Modifier les objectifs et les entonnoirs.
    pub write: bool,
    /// Voir les personnes et les enregistrements.
    pub personal_data: bool,
}

impl Grant {
    /// Lecture des analyses toujours ; personnes et enregistrements, modification des objectifs
    /// et des entonnoirs sur demande. Jamais les réglages d'un site (domaines, conservation,
    /// enregistrement des sessions : des décisions du responsable de traitement), ni les jetons,
    /// les rôles, l'accès du support ou le journal.
    pub fn allows(&self, permission: Permission) -> bool {
        use Permission::*;
        match permission {
            ReadProject | ReadAnalytics => true,
            ViewPeople | ViewRecordings => self.personal_data,
            ManageDefinitions => self.write,
            _ => false,
        }
    }
}

/// Auteur d'une action, tel que l'écrit le journal d'audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Actor {
    User(i64),
    Token(i64),
    Support {
        user: i64,
        grant: i64,
    },
    /// Commande en ligne ou tâche de fond.
    System,
    /// Auteur inconnu : connexion refusée ou bloquée, quel que soit le compte visé.
    Anonymous,
}

/// Ressource précise visée, quand la route en a une. La décision ne la regarde pas encore
/// (l'appartenance au projet est vérifiée par le SQL de chaque route) ; l'entrée écrite au journal
/// pour un accès du support la nomme, par son seul identifiant, jamais par une propriété.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource<'a> {
    None,
    /// Personne, par son identifiant pseudonyme.
    Visitor(i64),
    Recording(&'a str),
    Goal(i64),
    Funnel(i64),
    Insight(i64),
    Dashboard(i64),
    Annotation(i64),
    Cohort(i64),
    /// Groupe (une entreprise, un club…), par son numéro.
    Group(i64),
    Share(i64),
    Token(i64),
    User(i64),
    Grant(i64),
}

impl Resource<'_> {
    /// Type et identifiant de la cible d'une entrée du journal.
    fn target(self) -> Option<(&'static str, String)> {
        match self {
            Self::None => None,
            Self::Visitor(id) => Some(("visitor", id.to_string())),
            Self::Recording(id) => Some(("recording", id.to_string())),
            Self::Goal(id) => Some(("goal", id.to_string())),
            Self::Funnel(id) => Some(("funnel", id.to_string())),
            Self::Insight(id) => Some(("insight", id.to_string())),
            Self::Dashboard(id) => Some(("dashboard", id.to_string())),
            Self::Annotation(id) => Some(("annotation", id.to_string())),
            Self::Cohort(id) => Some(("cohort", id.to_string())),
            Self::Group(id) => Some(("group", id.to_string())),
            Self::Share(id) => Some(("share", id.to_string())),
            Self::Token(id) => Some(("token", id.to_string())),
            Self::User(id) => Some(("user", id.to_string())),
            Self::Grant(id) => Some(("support_grant", id.to_string())),
        }
    }
}

/// Ce que vise une vérification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    /// Le compte de l'appelant.
    Account,
    Org(i64),
    Project(i64),
}

/// Accès accordé : de quoi écrire au journal d'audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub org_id: Option<i64>,
    pub project_id: Option<i64>,
    pub actor: Actor,
    /// Rôle effectif d'un utilisateur membre (dans l'organisation, ou sur le projet).
    pub role: Option<Role>,
}

impl Access {
    /// Entrée du journal d'audit pour une action faite avec cet accès.
    pub fn audit(&self, action: &'static str) -> audit::Entry {
        audit::Entry::new(self.actor, action).org(self.org_id).project(self.project_id)
    }

    pub fn user_id(&self) -> Option<i64> {
        match self.actor {
            Actor::User(id) | Actor::Support { user: id, .. } => Some(id),
            _ => None,
        }
    }
}

tokio::task_local! {
    static CHECKED: Arc<AtomicBool>;
}

fn mark() {
    let _ = CHECKED.try_with(|checked| checked.store(true, Ordering::Relaxed));
}

/// Route volontairement ouverte sans principal (connexion, déconnexion) : le garde la laisse passer.
pub fn public() {
    mark();
}

/// Vérifie que `principal` a `permission` sur `on`, pour `resource`. Le seul point de décision
/// de l'API. Seul un accès accordé marque la requête pour le garde : une route qui ignore un refus
/// et répond 200 est changée en erreur.
///
/// À appeler hors de la transaction de l'action : l'entrée qu'écrit un accès du support (accordé
/// ou refusé) est alors validée même si l'action échoue ensuite.
pub async fn check(
    client: &impl GenericClient,
    principal: &Principal,
    on: On,
    permission: Permission,
    resource: Resource<'_>,
) -> Result<Access, AppError> {
    settle(decide(client, principal, on, permission, resource).await)
}

/// Marque la requête pour le garde si l'accès est accordé, et seulement alors.
fn settle(decision: Result<Access, AppError>) -> Result<Access, AppError> {
    if decision.is_ok() {
        mark();
    }
    decision
}

async fn decide(
    client: &impl GenericClient,
    principal: &Principal,
    on: On,
    permission: Permission,
    resource: Resource<'_>,
) -> Result<Access, AppError> {
    let level = match on {
        On::Account => Level::Account,
        On::Org(_) => Level::Organization,
        On::Project(_) => Level::Project,
    };
    if permission.level() != level {
        return Err(AppError::Internal(format!("permission {} demandée au mauvais niveau", permission.name())));
    }
    match (principal, on) {
        (Principal::User { id, .. }, On::Account) => {
            Ok(Access { org_id: None, project_id: None, actor: Actor::User(*id), role: None })
        }
        (Principal::Token { .. }, On::Account) => Err(AppError::Forbidden),
        (Principal::Token { target: Target::Project(_), .. }, On::Org(_)) => Err(AppError::Forbidden),
        (Principal::Token { id, target: Target::Org(own), scope }, On::Org(org)) => {
            if *own != org {
                return Err(AppError::NotFound);
            }
            if !org_token_allows(*scope, permission) {
                return Err(AppError::Forbidden);
            }
            Ok(Access { org_id: Some(org), project_id: None, actor: Actor::Token(*id), role: None })
        }
        (Principal::Token { id, target, scope }, On::Project(project)) => {
            if matches!(target, Target::Project(own) if *own != project) {
                return Err(AppError::NotFound);
            }
            let row = client
                .query_opt(
                    "SELECT org_id, exempt_mode FROM projects WHERE id = $1 AND archived_at IS NULL",
                    &[&project],
                )
                .await?
                .ok_or(AppError::NotFound)?;
            let org: i64 = row.get(0);
            if matches!(target, Target::Org(own) if *own != org) {
                return Err(AppError::NotFound);
            }
            if !token_allows(*scope, permission) {
                return Err(AppError::Forbidden);
            }
            if row.get(1) && permission.shows_people() {
                return Err(people_closed());
            }
            Ok(Access { org_id: Some(org), project_id: Some(project), actor: Actor::Token(*id), role: None })
        }
        (Principal::User { id, .. }, On::Org(org)) => {
            let role = client
                .query_opt("SELECT role FROM memberships WHERE org_id = $1 AND user_id = $2", &[&org, id])
                .await?
                .and_then(|row| Role::parse(row.get(0)))
                .ok_or(AppError::NotFound)?;
            if !role.allows(permission) {
                return Err(AppError::Forbidden);
            }
            Ok(Access { org_id: Some(org), project_id: None, actor: Actor::User(*id), role: Some(role) })
        }
        (Principal::User { id, staff }, On::Project(project)) => {
            let row = client
                .query_opt(
                    "SELECT p.org_id, m.role, pm.role, p.exempt_mode FROM projects p
                       LEFT JOIN memberships m ON m.org_id = p.org_id AND m.user_id = $2
                       LEFT JOIN project_memberships pm ON pm.project_id = p.id AND pm.user_id = $2
                      WHERE p.id = $1 AND p.archived_at IS NULL",
                    &[&project, id],
                )
                .await?
                .ok_or(AppError::NotFound)?;
            let org: i64 = row.get(0);
            let org_role = row.get::<_, Option<&str>>(1).and_then(Role::parse);
            let project_role = row.get::<_, Option<&str>>(2).and_then(Role::parse);
            let closed = row.get(3) && permission.shows_people();
            let Some(org_role) = org_role else {
                return support(client, *id, *staff, org, project, permission, closed, resource).await;
            };
            let role = Role::on_project(org_role, project_role);
            if role == Role::None {
                return Err(AppError::NotFound);
            }
            if !role.allows(permission) {
                return Err(AppError::Forbidden);
            }
            if closed {
                return Err(people_closed());
            }
            Ok(Access { org_id: Some(org), project_id: Some(project), actor: Actor::User(*id), role: Some(role) })
        }
    }
}

fn people_closed() -> AppError {
    exempt::closed("ni les personnes ni les enregistrements ne se consultent.")
}

/// Fenêtre de regroupement des consultations identiques du support au journal.
const SUPPORT_ACCESS_GROUP_MINUTES: i32 = 10;

/// Route de la requête en cours, pour le journal : « GET /api/v1/projects/{project_id}/… ».
fn route() -> String {
    crate::request::current().map(|r| format!("{} {}", r.method, r.route.as_deref().unwrap_or("?"))).unwrap_or_default()
}

/// Accès d'un compte du support à un projet d'une organisation dont il n'est pas membre. `closed` :
/// le mode sans bandeau du site ferme cette lecture, quel que soit l'accès ouvert.
#[allow(clippy::too_many_arguments)]
async fn support(
    client: &impl GenericClient,
    user: i64,
    staff: bool,
    org: i64,
    project: i64,
    permission: Permission,
    closed: bool,
    resource: Resource<'_>,
) -> Result<Access, AppError> {
    if !staff {
        return Err(AppError::NotFound);
    }
    let grants: Vec<Grant> = client
        .query(
            "SELECT id, write, personal_data FROM support_grants
              WHERE org_id = $1 AND (project_id IS NULL OR project_id = $2)
                AND closed_at IS NULL AND expires_at > now()
              ORDER BY id DESC",
            &[&org, &project],
        )
        .await?
        .iter()
        .map(|r| Grant { id: r.get(0), write: r.get(1), personal_data: r.get(2) })
        .collect();
    let Some(first) = grants.first() else {
        // Aucun accès ouvert (ou plus) : l'essai est inscrit au journal de l'organisation visée,
        // au nom du compte du support, puis la route répond comme pour un projet inconnu.
        let entry = Access { org_id: Some(org), project_id: Some(project), actor: Actor::User(user), role: None }
            .audit("support.denied")
            .after(serde_json::json!({ "permission": permission.name(), "route": route(), "reason": "no_grant" }))
            .target("route", route());
        audit::record(client, entry).await?;
        return Err(AppError::NotFound);
    };
    let actor = Actor::Support { user, grant: first.id };
    let allowed = grants.iter().find(|g| g.allows(permission));
    let granted = allowed.filter(|_| !closed);
    let access = Access {
        org_id: Some(org),
        project_id: Some(project),
        actor: granted.map(|g| Actor::Support { user, grant: g.id }).unwrap_or(actor),
        role: None,
    };
    // Chaque action du support est écrite au journal de l'organisation, refus compris, avec ce
    // qu'elle visait (la personne ou l'enregistrement consulté, sinon la route) et l'accès qui
    // l'a permise. Une lecture d'analyses identique (même accès, même cible, même route) n'est
    // écrite qu'une fois par dix minutes : une page ouverte se recharge toutes les 30 secondes.
    // Les personnes, les enregistrements, les modifications et les refus sont tous écrits : une
    // liste parcourue page à page laisse une entrée par page.
    let route = route();
    let mut entry = access.audit(if granted.is_some() { "support.access" } else { "support.denied" }).after(
        serde_json::json!({ "permission": permission.name(), "route": route, "grant": granted.map_or(first.id, |g| g.id) }),
    );
    entry = match resource.target() {
        Some((kind, id)) => entry.target(kind, id),
        None => entry.target("route", route),
    };
    let grouped = granted.is_some() && matches!(permission, Permission::ReadProject | Permission::ReadAnalytics);
    if !grouped || !audit::written_recently(client, &entry, SUPPORT_ACCESS_GROUP_MINUTES).await? {
        audit::record(client, entry).await?;
    }
    if granted.is_none() {
        // Comme pour un membre ou un jeton : « fermé par le mode du site » ne se dit qu'à qui a le droit.
        return Err(if allowed.is_some() { people_closed() } else { AppError::Forbidden });
    }
    Ok(access)
}

/// Projet accessible à un utilisateur, avec son rôle effectif (ou l'accès du support).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = VisibleProject)]
pub struct Visible {
    pub id: i64,
    pub org_id: i64,
    pub name: String,
    pub timezone: String,
    /// Site mesuré sans bandeau de consentement.
    pub exempt_mode: bool,
    /// Rôle effectif ; null pour un projet ouvert par l'accès du support.
    pub role: Option<Role>,
    /// Accès du support qui ouvre ce projet, pour un compte du support.
    pub support: Option<SupportAccess>,
}

/// Accès du support ouvert sur un projet, vu par le compte du support.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SupportAccess {
    /// Échéance du plus long des accès ouverts.
    pub until: chrono::DateTime<chrono::Utc>,
    /// Objectifs et entonnoirs modifiables.
    pub write: bool,
    /// Personnes et enregistrements visibles.
    pub personal_data: bool,
}

/// Projets que `check` ouvrirait à cet utilisateur, pour `/me`.
pub async fn visible_projects(client: &impl GenericClient, user: i64, staff: bool) -> Result<Vec<Visible>, AppError> {
    let mut projects: Vec<Visible> = client
        .query(
            "SELECT p.id, p.org_id, p.name, p.timezone, m.role, pm.role, p.exempt_mode FROM projects p
               JOIN memberships m ON m.org_id = p.org_id AND m.user_id = $1
               LEFT JOIN project_memberships pm ON pm.project_id = p.id AND pm.user_id = $1
              WHERE p.archived_at IS NULL ORDER BY p.name, p.id",
            &[&user],
        )
        .await?
        .iter()
        .filter_map(|r| {
            let org_role = Role::parse(r.get(4))?;
            let role = Role::on_project(org_role, r.get::<_, Option<&str>>(5).and_then(Role::parse));
            (role != Role::None).then(|| Visible {
                id: r.get(0),
                org_id: r.get(1),
                name: r.get(2),
                timezone: r.get(3),
                exempt_mode: r.get(6),
                role: Some(role),
                support: None,
            })
        })
        .collect();
    if staff {
        let rows = client
            .query(
                "SELECT p.id, p.org_id, p.name, p.timezone, max(g.expires_at), bool_or(g.write), bool_or(g.personal_data),
                        p.exempt_mode
                   FROM support_grants g
                   JOIN projects p ON p.org_id = g.org_id AND (g.project_id IS NULL OR g.project_id = p.id)
                  WHERE g.closed_at IS NULL AND g.expires_at > now() AND p.archived_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM memberships m WHERE m.org_id = p.org_id AND m.user_id = $1)
                  GROUP BY p.id ORDER BY p.name, p.id",
                &[&user],
            )
            .await?;
        projects.extend(rows.iter().map(|r| Visible {
            id: r.get(0),
            org_id: r.get(1),
            name: r.get(2),
            timezone: r.get(3),
            exempt_mode: r.get(7),
            role: None,
            support: Some(SupportAccess { until: r.get(4), write: r.get(5), personal_data: r.get(6) }),
        }));
    }
    Ok(projects)
}

/// Ce qu'un appelant peut faire sur un site dont il lit les analyses.
#[derive(Debug, Clone)]
pub struct Rights {
    pub name: String,
    /// Voir les personnes ; le mode sans bandeau du site peut les fermer quand même.
    pub people: bool,
    /// Enregistrer des analyses.
    pub write: bool,
    /// Changer ce qu'un lien de partage en montre.
    pub share: bool,
    /// Y laisser sortir une analyse qui pourrait nommer quelqu'un.
    pub approve: bool,
}

/// Parmi `projects`, les sites de l'organisation dont l'appelant lit les analyses, et ce qu'il y peut. Pour une
/// réponse qui réunit plusieurs sites, comme un tableau de bord : elle tait ceux qui manquent ici. Rien ne s'écrit
/// au journal du support ; le calcul de chaque analyse, lui, passe par [`check`].
pub async fn rights(
    client: &impl GenericClient,
    principal: &Principal,
    org: i64,
    projects: &[i64],
) -> Result<HashMap<i64, Rights>, AppError> {
    let (target, scope) = match principal {
        Principal::User { id, staff } => {
            let visible = visible_projects(client, *id, *staff).await?.into_iter();
            let rights = |one: &Visible, permission: Permission, support: fn(&SupportAccess) -> bool| {
                one.role.is_some_and(|role| role.allows(permission)) || one.support.as_ref().is_some_and(support)
            };
            return Ok(visible
                .filter(|one| one.org_id == org && projects.contains(&one.id))
                .map(|one| {
                    let people = rights(&one, Permission::ViewPeople, |support| support.personal_data);
                    let write = rights(&one, Permission::ManageDefinitions, |support| support.write);
                    let share = rights(&one, Permission::ManageShares, |_| false);
                    let approve = rights(&one, Permission::ApproveShares, |_| false);
                    (one.id, Rights { name: one.name, people, write, share, approve })
                })
                .collect());
        }
        Principal::Token { target, scope, .. } => (target, *scope),
    };
    if !token_allows(scope, Permission::ReadAnalytics) {
        return Ok(HashMap::new());
    }
    let [people, write, share, approve] =
        [Permission::ViewPeople, Permission::ManageDefinitions, Permission::ManageShares, Permission::ApproveShares]
            .map(|permission| token_allows(scope, permission));
    let rows = client
        .query(
            "SELECT id, org_id, name FROM projects WHERE id = ANY($1) AND org_id = $2 AND archived_at IS NULL",
            &[&projects, &org],
        )
        .await?;
    let open = |row: &&tokio_postgres::Row| match target {
        Target::Project(own) => *own == row.get::<_, i64>(0),
        Target::Org(own) => *own == row.get::<_, i64>(1),
    };
    let rights = |row: &tokio_postgres::Row| Rights { name: row.get(2), people, write, share, approve };
    Ok(rows.iter().filter(open).map(|row| (row.get(0), rights(row))).collect())
}

/// Ce qu'un lien de partage montre, et comment.
#[derive(Debug, Clone)]
pub struct Shared {
    pub id: i64,
    pub org: i64,
    pub shown: Shown,
    /// Les notes datées des sites montrés sortent aussi.
    pub notes: bool,
    /// Empreintes des analyses sensibles qu'un administrateur laisse sortir.
    pub approved: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    Dashboard(i64),
    Insight(i64),
}

/// Lien de partage qui existe et n'est pas échu.
pub struct Door {
    pub id: i64,
    /// La page peut s'afficher dans une autre.
    pub embed: bool,
    /// Ce qu'il ouvre ; None s'il demande un mot de passe, et que le laissez-passer manque ou ne vaut plus.
    pub open: Option<Shared>,
}

/// Seule entrée des routes publiques d'un lien. Coupé, échu, inconnu, ou d'un tableau, d'une analyse ou d'un site
/// supprimés : la même réponse (404), qui n'apprend rien. Un site mesuré sans bandeau ne se montre jamais sans mot
/// de passe, même si un lien ouvert l'a précédé.
pub async fn shared(client: &impl GenericClient, token: &str, pass: Option<&str>) -> Result<Door, AppError> {
    let sound = |text: &str| text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit());
    if !sound(token) {
        return Err(AppError::NotFound);
    }
    let pass = pass.filter(|pass| sound(pass)).map(|pass| ids::sha256(&[pass.as_bytes()]).to_vec());
    let row = client
        .query_opt(
            "SELECT s.id, p.org_id, s.dashboard_id, s.insight_id, s.embed, s.notes, s.approved, s.locked,
                    EXISTS (SELECT 1 FROM share_passes a JOIN share_passwords w ON w.id = a.password_id
                             WHERE a.token_hash = $2 AND w.share_id = s.id AND a.expires_at > now()),
                    p.exempt_mode OR EXISTS (
                        SELECT 1 FROM dashboard_insights o JOIN insights n ON n.id = o.insight_id
                                 JOIN projects e ON e.id = n.project_id
                         WHERE o.dashboard_id = s.dashboard_id AND n.deleted_at IS NULL AND e.exempt_mode)
               FROM shares s
               JOIN projects p ON p.id = s.project_id
               LEFT JOIN dashboards d ON d.id = s.dashboard_id
               LEFT JOIN insights i ON i.id = s.insight_id
              WHERE s.token = $1 AND s.revoked_at IS NULL
                AND (s.until IS NULL OR s.until >= (now() AT TIME ZONE p.timezone)::date)
                AND p.archived_at IS NULL AND COALESCE(d.deleted_at, i.deleted_at) IS NULL",
            &[&token, &pass],
        )
        .await?
        .ok_or(AppError::NotFound)?;
    let (locked, passed, exempt): (bool, bool, bool) = (row.get(7), row.get(8), row.get(9));
    if exempt && !locked {
        return Err(AppError::NotFound);
    }
    let shown = match (row.get::<_, Option<i64>>(2), row.get::<_, Option<i64>>(3)) {
        (Some(dashboard), _) => Shown::Dashboard(dashboard),
        (None, Some(insight)) => Shown::Insight(insight),
        (None, None) => return Err(AppError::NotFound),
    };
    let open = (!locked || passed).then(|| Shared {
        id: row.get(0),
        org: row.get(1),
        shown,
        notes: row.get(5),
        approved: row.get(6),
    });
    mark();
    Ok(Door { id: row.get(0), embed: row.get(4), open })
}

/// Garde du routeur de `/api` : une réponse réussie d'une route qui n'est passée ni par `check`
/// ni par `public` est remplacée par une erreur 500 et journalisée. Le test
/// `every_api_route_goes_through_authz` vérifie en plus le code de chaque route.
pub async fn guard(request: Request, next: Next) -> Response {
    let checked = Arc::new(AtomicBool::new(false));
    let route = request.extensions().get::<axum::extract::MatchedPath>().map(|p| p.as_str().to_string());
    let method = request.method().clone();
    let response = CHECKED.scope(checked.clone(), next.run(request)).await;
    if checked.load(Ordering::Relaxed) || !(response.status().is_success() || response.status().is_redirection()) {
        return response;
    }
    tracing::error!(%method, route = route.as_deref().unwrap_or("?"), "route d'API sans passage par authz : réponse refusée");
    (StatusCode::INTERNAL_SERVER_ERROR, AppError::Internal("route sans autorisation".into())).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_on_projects() {
        use Role::*;
        assert_eq!(Role::on_project(Member, Option::None), Member, "sans rôle de projet, celui de l'organisation");
        assert_eq!(Role::on_project(Member, Some(Viewer)), Viewer, "restreint sur un projet");
        assert_eq!(Role::on_project(Viewer, Some(Admin)), Admin, "élargi sur un projet");
        assert_eq!(Role::on_project(Member, Some(None)), None, "fermé");
        assert_eq!(Role::on_project(Admin, Some(None)), Admin, "un administrateur de l'organisation garde tout");
        assert_eq!(Role::on_project(Owner, Some(Viewer)), Owner);
    }

    #[test]
    fn rights_matrix() {
        use Permission::*;
        assert!(Role::Viewer.allows(ReadAnalytics) && Role::Viewer.allows(ViewPeople));
        assert!(!Role::Viewer.allows(ManageDefinitions));
        assert!(Role::Member.allows(ManageDefinitions) && Role::Member.allows(DeleteRecordings));
        assert!(
            !Role::Member.allows(ManageTokens) && !Role::Member.allows(Ingest) && !Role::Member.allows(AdminProject)
        );
        assert!(Role::Admin.allows(ManageTokens) && Role::Admin.allows(ManageMembers));
        assert!(!Role::Member.allows(ReadAudit) && Role::Admin.allows(ReadAudit) && Role::Owner.allows(ViewStatus));
        assert!(!Role::None.allows(ReadProject), "le rôle « none » ne lit rien");
        assert!(Role::Owner.allows(DeleteProject) && !Role::Admin.allows(DeleteProject));
        assert!(Role::Member.allows(ManagePeople) && !Role::Viewer.allows(ManagePeople));
        assert!(Role::Admin.allows(ErasePeople) && !Role::Member.allows(ErasePeople), "sans retour possible");
        assert!(ManagePeople.shows_people() && !ErasePeople.shows_people(), "sans bandeau, on efface encore");
        for permission in Permission::ALL {
            assert!(!Role::Owner.allows(ReadAccount) || permission != ReadAccount);
        }
    }

    #[test]
    fn token_scopes() {
        use Permission::*;
        assert!(token_allows(Scope::Read, ReadAnalytics) && token_allows(Scope::Read, ReadProject));
        assert!(
            !token_allows(Scope::Read, ViewPeople) && !token_allows(Scope::Read, ViewRecordings),
            "un jeton de lecture ne voit ni les personnes ni les enregistrements"
        );
        assert!(token_allows(Scope::ReadPersonal, ViewPeople) && token_allows(Scope::ReadPersonal, ViewRecordings));
        assert!(!token_allows(Scope::ReadPersonal, DeleteRecordings) && !token_allows(Scope::ReadPersonal, Ingest));
        assert!(!token_allows(Scope::Read, ManageDefinitions), "un jeton de lecture ne modifie rien");
        assert!(!token_allows(Scope::Read, Ingest) && token_allows(Scope::Ingest, Ingest));
        assert!(!token_allows(Scope::Ingest, ReadAnalytics), "un jeton d'import ne lit pas les statistiques");
        assert!(token_allows(Scope::Admin, ManageTokens) && token_allows(Scope::Admin, Ingest));
        assert!(!token_allows(Scope::Admin, ManageMembers), "un jeton ne donne pas de rôle à une personne");
        assert!(!token_allows(Scope::Admin, DeleteProject), "un jeton ne supprime pas un site");
        assert!(!token_allows(Scope::Admin, ManageShares), "un jeton n'ouvre rien au public");
        for permission in Permission::ALL {
            assert_eq!(token_allows(Scope::Erase, permission), permission == ErasePeople, "{}", permission.name());
        }
        for permission in Permission::ALL.into_iter().filter(|p| p.level() != Level::Project) {
            assert!(!token_allows(Scope::Admin, permission), "{}", permission.name());
        }
    }

    /// Un jeton d'organisation voit ses projets, en crée avec la portée `admin`, et rien de plus.
    #[test]
    fn organization_token_scopes() {
        use Permission::*;
        for scope in [Scope::Read, Scope::ReadPersonal, Scope::Ingest, Scope::Erase, Scope::Admin] {
            for permission in Permission::ALL {
                let expected = match permission {
                    ReadOrganization => !matches!(scope, Scope::Ingest | Scope::Erase),
                    CreateProject => scope == Scope::Admin,
                    _ => false,
                };
                assert_eq!(org_token_allows(scope, permission), expected, "{scope:?} {}", permission.name());
            }
        }
    }

    #[test]
    fn support_is_read_only_by_default() {
        use Permission::*;
        let read = Grant { id: 1, write: false, personal_data: false };
        assert!(read.allows(ReadAnalytics) && read.allows(ReadProject));
        for denied in [ViewPeople, ViewRecordings, ManageDefinitions, AdminProject, DeleteRecordings, Ingest] {
            assert!(!read.allows(denied), "{}", denied.name());
        }
        let personal = Grant { personal_data: true, ..read };
        assert!(personal.allows(ViewPeople) && personal.allows(ViewRecordings) && !personal.allows(AdminProject));
        let write = Grant { id: 2, write: true, personal_data: true };
        assert!(write.allows(ManageDefinitions) && !write.allows(ManageShares));
        // Domaines, conservation, enregistrement des sessions : jamais au support.
        for never in [
            AdminProject,
            DeleteProject,
            ManageTokens,
            ManageMembers,
            ManageSupport,
            ReadAudit,
            AdminOrganization,
            Ingest,
            DeleteRecordings,
            ManagePeople,
            ErasePeople,
        ] {
            assert!(!write.allows(never), "jamais au support : {}", never.name());
        }
    }

    #[test]
    fn resources_name_their_target() {
        assert_eq!(Resource::None.target(), None);
        assert_eq!(Resource::Visitor(42).target(), Some(("visitor", "42".to_string())));
        assert_eq!(Resource::Recording("abc").target(), Some(("recording", "abc".to_string())));
    }

    #[test]
    fn permission_names_are_unique() {
        let mut names: Vec<&str> = Permission::ALL.iter().map(|p| p.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Permission::ALL.len());
    }

    /// Le garde refuse une réponse réussie d'une route qui n'a pas demandé d'autorisation.
    #[tokio::test]
    async fn the_guard_refuses_a_route_without_authz() {
        use axum::Router;
        use axum::routing::get;
        use tower::ServiceExt;
        let router = Router::new()
            .route("/ouverte", get(|| async { "oubli" }))
            .route(
                "/publique",
                get(|| async {
                    public();
                    "connexion"
                }),
            )
            .route("/refusee", get(|| async { StatusCode::UNAUTHORIZED }))
            .layer(axum::middleware::from_fn(guard));
        let status = |path: &'static str| {
            let router = router.clone();
            async move {
                router
                    .oneshot(Request::builder().uri(path).body(axum::body::Body::empty()).unwrap())
                    .await
                    .unwrap()
                    .status()
            }
        };
        assert_eq!(status("/ouverte").await, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(status("/publique").await, StatusCode::OK);
        assert_eq!(status("/refusee").await, StatusCode::UNAUTHORIZED);
    }

    /// Le garde ne compte qu'un accès accordé : une route qui ignore un refus est changée en erreur.
    #[tokio::test]
    async fn an_ignored_refusal_does_not_satisfy_the_guard() {
        use axum::Router;
        use axum::routing::get;
        use tower::ServiceExt;
        let access = Access { org_id: Some(1), project_id: Some(2), actor: Actor::User(3), role: Some(Role::Viewer) };
        let router = Router::new()
            .route(
                "/refus-ignore",
                get(|| async {
                    // Ce que ferait `let _ = authz::check(…).await;` sur un refus.
                    let _ = settle(Err(AppError::Forbidden));
                    "200 quand même"
                }),
            )
            .route(
                "/accorde",
                get(move || async move {
                    let _ = settle(Ok(access));
                    "lu"
                }),
            )
            .layer(axum::middleware::from_fn(guard));
        let status = |path: &'static str| {
            let router = router.clone();
            async move {
                router
                    .oneshot(Request::builder().uri(path).body(axum::body::Body::empty()).unwrap())
                    .await
                    .unwrap()
                    .status()
            }
        };
        assert_eq!(status("/refus-ignore").await, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(status("/accorde").await, StatusCode::OK);
    }

    /// Chaque route du routeur de `/api` (et le rapport Matomo) appelle `authz::check` dans son
    /// gestionnaire, ou dans une fonction du même module qu'il appelle ; seules la connexion et la
    /// déconnexion appellent `authz::public`. Chaque appel de `check` se sert de son résultat :
    /// `.await?`, ou la lecture oui/non de `granted(…)`. Le garde est la dernière couche du
    /// routeur : une route ajoutée après lui y échapperait. Lu dans le code : une route ajoutée
    /// sans vérification fait échouer ce test, et le garde ci-dessus la refuserait à l'exécution.
    #[test]
    fn every_api_route_goes_through_authz() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("api");
        let router = std::fs::read_to_string(root.join("mod.rs")).unwrap();
        let body = function_body(&router, "router").expect("api::router");
        let statements = body.trim_end_matches('}').trim_end();
        assert!(
            statements.ends_with(".layer(axum::middleware::from_fn(authz::guard))"),
            "le garde est la dernière couche du routeur de /api"
        );
        let unused = regex::Regex::new(
            r"let\s+_\s*=\s*authz::check\(|authz::check\([^;]*\.await\s*\.(ok|is_ok|is_err|unwrap_or)",
        )
        .unwrap();
        for file in std::fs::read_dir(&root).unwrap() {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            assert!(!unused.is_match(&text), "{} : résultat d'authz::check ignoré", path.display());
            for (at, _) in text.match_indices("authz::check(") {
                let used = text[..at].trim_end().ends_with("granted(") || {
                    let rest = &text[at + "authz::check(".len()..];
                    let close = closing_parenthesis(rest).expect("appel d'authz::check fermé");
                    rest[close + 1..].trim_start().starts_with(".await?")
                };
                assert!(used, "{} : authz::check sans `.await?` ni `granted(…)`", path.display());
            }
        }
        let handler = regex::Regex::new(r"\b(?:get|post|put|patch|delete)\((\w+)::(\w+)\)").unwrap();
        let mut routes: Vec<(String, String)> =
            handler.captures_iter(&body).map(|c| (c[1].to_string(), c[2].to_string())).collect();
        routes.push(("matomo".into(), "report".into()));
        assert!(routes.len() >= 30, "routes lues : {}", routes.len());
        // Connexion, déconnexion et description OpenAPI : ouvertes sans principal.
        let public = [("account", "login"), ("account", "logout"), ("doc", "openapi")];
        // Un lien de partage : l'entrée est la sienne, et elle seule.
        let shared = [("shared", "get"), ("shared", "unlock"), ("shared", "report")];
        let mut missing = Vec::new();
        for (module, name) in &routes {
            let text = std::fs::read_to_string(root.join(format!("{module}.rs"))).unwrap();
            let body = function_body(&text, name).unwrap_or_else(|| panic!("{module}::{name} introuvable"));
            let route = (module.as_str(), name.as_str());
            let expected = if public.contains(&route) {
                "authz::public("
            } else if shared.contains(&route) {
                "authz::shared("
            } else {
                "authz::check("
            };
            let direct = body.contains(expected);
            // Une fonction du même module appelée par le gestionnaire, qui vérifie elle-même.
            let helper = || {
                let call = regex::Regex::new(r"\b(\w+)\(").unwrap();
                call.captures_iter(&body).any(|c| {
                    let callee = &c[1];
                    callee != name.as_str() && function_body(&text, callee).is_some_and(|b| b.contains("authz::check("))
                })
            };
            if !(direct || helper()) {
                missing.push(format!("{module}::{name}"));
            }
        }
        assert!(missing.is_empty(), "routes sans passage par authz : {missing:?}");
    }

    /// Position de la parenthèse qui ferme une liste ouverte juste avant `text`.
    fn closing_parenthesis(text: &str) -> Option<usize> {
        let mut depth = 1usize;
        for (i, c) in text.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// Corps d'une fonction `fn name(` d'un fichier source, accolades équilibrées.
    fn function_body(text: &str, name: &str) -> Option<String> {
        let signature = regex::Regex::new(&format!(r"\bfn {name}\b(<[^>]*>)?\s*\(")).unwrap().find(text)?;
        // Fin de la liste des paramètres (parenthèses équilibrées), puis première accolade : le corps.
        let mut depth = 1usize;
        let mut params_end = None;
        for (i, c) in text[signature.end()..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        params_end = Some(signature.end() + i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let params_end = params_end?;
        let open = params_end + text[params_end..].find('{')?;
        let mut depth = 0usize;
        for (i, c) in text[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(text[open..open + i + 1].to_string());
                    }
                }
                _ => {}
            }
        }
        None
    }
}
