//! Ce que montre un lien de partage (`docs/partage.md`).
//!
//! Un lien ouvre un tableau de bord, ou une seule analyse, montrée comme un tableau d'une tuile. [`Board`] réunit
//! ce qu'il faut pour le rendre ; [`Board::state`] dit, tuile par tuile, si elle peut sortir. Une analyse qui lit ce
//! qui peut nommer quelqu'un, ou qui se répartit par page ou par campagne, reste fermée tant qu'un administrateur de
//! son site ne l'a pas acceptée. Son accord vise la définition du moment ([`seal`]) : changée, elle se referme.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};
use tokio_postgres::GenericClient;

use crate::analysis::board::{self, Content, Group, Height, Settings, Tile};
use crate::analysis::cohort::Rules;
use crate::analysis::insight::{Condition, Query};
use crate::audit;
use crate::auth::Principal;
use crate::authz::{self, Access, Rights, Shown};
use crate::error::AppError;
use crate::ids;
use crate::meta::cohorts;

/// Tuile d'une analyse partagée seule.
pub const ONLY: &str = "t1";

/// Un tableau, ses analyses et leurs sites, tels qu'en base.
pub struct Board {
    pub name: String,
    pub content: Content,
    pub cited: BTreeMap<i64, Cited>,
    /// Cohortes de leurs sites, si l'une d'elles y est lue.
    pub cohorts: BTreeMap<i64, Gathered>,
}

/// Ce qui réunit une cohorte.
pub struct Gathered {
    /// Ses règles, et celle de chaque objectif qu'elles comptent ; null pour une liste.
    pub rules: Value,
    /// Cohortes qu'elle cite.
    pub cites: BTreeSet<i64>,
}

/// Analyse montrée.
pub struct Cited {
    pub project: i64,
    /// Nom de son site.
    pub site: String,
    /// Son site est mesuré sans bandeau de consentement.
    pub exempt: bool,
    pub name: String,
    /// None : écrite par une version plus récente de Synalyse.
    pub query: Option<Query>,
    /// Règle de chaque objectif qu'elle compte. Un objectif supprimé n'y est plus.
    pub goals: Vec<Rule>,
}

/// Règle d'un objectif : son numéro, son type et ce qu'il vise.
pub type Rule = (i64, String, String);

/// Ce qu'un lien fait d'une tuile d'analyse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Open,
    /// Fermée jusqu'à l'accord d'un administrateur, qui vise cette empreinte.
    Sensitive(String),
    /// Ouverte par cet accord.
    Approved(String),
    /// Supprimée, d'un site supprimé, ou illisible par cette version.
    Gone,
}

impl Board {
    pub async fn load(client: &impl GenericClient, org: i64, shown: Shown) -> Result<Self, AppError> {
        let (name, content) = match shown {
            Shown::Dashboard(id) => {
                let text = "SELECT name, content FROM dashboards WHERE id = $1 AND deleted_at IS NULL";
                let row = client.query_opt(text, &[&id]).await?.ok_or(AppError::NotFound)?;
                let content = serde_json::from_value(row.get(1)).map_err(|_| AppError::NotFound)?;
                (row.get(0), content)
            }
            Shown::Insight(id) => {
                let text = "SELECT name FROM insights WHERE id = $1 AND deleted_at IS NULL";
                let row = client.query_opt(text, &[&id]).await?.ok_or(AppError::NotFound)?;
                let tile =
                    Tile { id: ONLY.into(), width: 6, height: Height::Large, insight: Some(id), ..Tile::default() };
                let group = Group { id: "g1".into(), tiles: vec![tile], ..Group::default() };
                (row.get(0), Content { groups: vec![group], ..Content::default() })
            }
        };
        let rows = client
            .query(
                "SELECT i.id, i.project_id, p.name, i.name, i.query, p.exempt_mode
                   FROM insights i JOIN projects p ON p.id = i.project_id
                  WHERE i.id = ANY($1) AND i.deleted_at IS NULL AND p.org_id = $2 AND p.archived_at IS NULL",
                &[&content.insights().into_iter().collect::<Vec<_>>(), &org],
            )
            .await?;
        let mut cited: BTreeMap<i64, Cited> = BTreeMap::new();
        for row in &rows {
            let query = serde_json::from_value(row.get(4)).ok();
            let (project, site, exempt, name) = (row.get(1), row.get(2), row.get(5), row.get(3));
            cited.insert(row.get(0), Cited { project, site, exempt, name, query, goals: Vec::new() });
        }
        let counted = |one: &Cited| -> Vec<i64> {
            one.query.iter().flat_map(Query::counted).filter_map(|series| series.goal).collect()
        };
        let filters = content.settings.filters.iter().chain(content.tiles().flat_map(|tile| &tile.own.filters));
        let mut gathers = filters.map(Condition::cohort).any(|one| one.is_some());
        gathers |= cited.values().filter_map(|one| one.query.as_ref()).any(|query| !query.cohorts().is_empty());
        let mut rules: BTreeMap<i64, Option<Rules>> = BTreeMap::new();
        if gathers {
            let sites: BTreeSet<i64> = cited.values().map(|one| one.project).collect();
            for site in sites {
                rules.append(&mut cohorts::rules(client, site).await?);
            }
        }
        let gathered = rules.values().flatten().flat_map(Rules::goals);
        let goals: Vec<i64> = cited.values().flat_map(counted).chain(gathered).collect();
        let mut known: Vec<Rule> = Vec::new();
        if !goals.is_empty() {
            let text =
                "SELECT id, kind, value, project_id FROM goals WHERE id = ANY($1) AND deleted_at IS NULL ORDER BY id";
            let rows = client.query(text, &[&goals]).await?;
            for one in cited.values_mut() {
                let its = counted(one);
                let its = rows.iter().filter(|row| row.get::<_, i64>(3) == one.project && its.contains(&row.get(0)));
                one.goals = its.map(|row| (row.get(0), row.get(1), row.get(2))).collect();
            }
            known = rows.iter().map(|row| (row.get(0), row.get(1), row.get(2))).collect();
        }
        let gathered = |rules: Option<Rules>| {
            let (goals, cites) = rules.iter().map(|rules| (rules.goals(), rules.cohorts())).next().unwrap_or_default();
            let goals: Vec<&Rule> = known.iter().filter(|(id, ..)| goals.contains(id)).collect();
            Gathered { rules: rules.map_or(Value::Null, |rules| json!([rules, goals])), cites }
        };
        let cohorts = rules.into_iter().map(|(id, rules)| (id, gathered(rules))).collect();
        Ok(Self { name, cited, content, cohorts })
    }

    pub fn cited(&self, tile: &Tile) -> Option<&Cited> {
        self.cited.get(&tile.insight?)
    }

    /// Sites dont il montre une analyse.
    pub fn sites(&self) -> BTreeSet<i64> {
        self.cited.values().map(|one| one.project).collect()
    }

    /// Réglages d'une tuile, ceux du tableau compris.
    pub fn settings(&self, tile: &Tile) -> Settings {
        board::compose(&self.content.settings, &tile.own)
    }

    /// Ce que le lien fait d'une tuile d'analyse. `approved` : les empreintes acceptées.
    pub fn state(&self, tile: &Tile, approved: &[String]) -> State {
        let Some((cited, query)) = self.cited(tile).and_then(|one| Some((one, one.query.as_ref()?))) else {
            return State::Gone;
        };
        let filters = self.settings(tile).filters;
        if !query.sensitive() && !board::personal(&filters) {
            return State::Open;
        }
        let seal = seal(cited, query, &filters, &self.gathered(query, &filters));
        if approved.contains(&seal) { State::Approved(seal) } else { State::Sensitive(seal) }
    }

    /// Les cohortes que lisent une analyse et les conditions de sa tuile, avec celles qu'elles citent.
    fn gathered(&self, query: &Query, filters: &[Condition]) -> BTreeMap<i64, &Value> {
        let mut left: Vec<i64> =
            query.cohorts().into_iter().chain(filters.iter().filter_map(Condition::cohort)).collect();
        let mut out = BTreeMap::new();
        while let Some(id) = left.pop() {
            if let Some(one) = self.cohorts.get(&id)
                && out.insert(id, &one.rules).is_none()
            {
                left.extend(&one.cites);
            }
        }
        out
    }

    /// Parmi les empreintes acceptées, celles qui valent encore, quel que soit le site : une analyse modifiée ou
    /// retirée perd la sienne.
    pub fn still(&self, approved: &[String]) -> Vec<String> {
        let states = self.content.tiles().map(|tile| self.state(tile, approved));
        let kept: BTreeSet<String> =
            states.filter_map(|state| if let State::Approved(seal) = state { Some(seal) } else { None }).collect();
        kept.into_iter().collect()
    }
}

/// Un lien vivant montre déjà ce tableau, ou cette analyse.
pub struct Live {
    /// L'un d'eux s'ouvre sans mot de passe.
    pub open: bool,
}

/// Les liens vivants qui montrent un tableau, ou une analyse, seule ou dans un tableau.
pub async fn live(client: &impl GenericClient, shown: Shown) -> Result<Option<Live>, AppError> {
    let (what, id) = match shown {
        Shown::Dashboard(id) => ("s.dashboard_id = $1", id),
        Shown::Insight(id) => (
            "(s.insight_id = $1 OR s.dashboard_id IN (
                 SELECT o.dashboard_id FROM dashboard_insights o JOIN dashboards d ON d.id = o.dashboard_id
                  WHERE o.insight_id = $1 AND d.deleted_at IS NULL))",
            id,
        ),
    };
    let text = format!(
        "SELECT bool_or(NOT s.locked) FROM shares s JOIN projects p ON p.id = s.project_id
          WHERE {what} AND s.revoked_at IS NULL AND p.archived_at IS NULL
            AND (s.until IS NULL OR s.until >= (now() AT TIME ZONE p.timezone)::date)"
    );
    let open: Option<bool> = client.query_one(&text, &[&id]).await?.get(0);
    Ok(open.map(|open| Live { open }))
}

/// Liens vivants, et chaque analyse qu'ils montrent.
const SHOWN: &str = "FROM shares s
    JOIN projects p ON p.id = s.project_id AND p.archived_at IS NULL
    JOIN insights i ON i.deleted_at IS NULL AND (i.id = s.insight_id OR EXISTS (
             SELECT 1 FROM dashboard_insights o JOIN dashboards d ON d.id = o.dashboard_id
              WHERE o.dashboard_id = s.dashboard_id AND o.insight_id = i.id AND d.deleted_at IS NULL))
   WHERE s.revoked_at IS NULL AND (s.until IS NULL OR s.until >= (now() AT TIME ZONE p.timezone)::date)";

/// Vrai si un lien vivant montre une analyse qui compte cet objectif, ou qui lit une cohorte dont une règle le compte : le
/// changer change ce que le lien montre.
pub async fn counts(client: &impl GenericClient, project: i64, goal: i64) -> Result<bool, AppError> {
    let text = format!(
        "SELECT EXISTS (SELECT 1 {SHOWN} AND i.project_id = $1
            AND (i.query -> 'series' @> jsonb_build_array(jsonb_build_object('goal', $2::bigint))
              OR i.query #> '{{funnel,of,series}}' @> jsonb_build_array(jsonb_build_object('goal', $2::bigint))
              OR i.query -> 'exclude' @> jsonb_build_array(
                     jsonb_build_object('what', jsonb_build_object('goal', $2::bigint)))
              OR i.query #> '{{funnel,of,exclude}}' @> jsonb_build_array(
                     jsonb_build_object('what', jsonb_build_object('goal', $2::bigint)))))"
    );
    if client.query_one(&text, &[&project, &goal]).await?.get(0) {
        return Ok(true);
    }
    let rules = cohorts::rules(client, project).await?;
    let counting = |one: &Option<Rules>| one.as_ref().is_some_and(|rules| rules.goals().contains(&goal));
    let these = rules.iter().filter(|(_, one)| counting(one)).map(|(id, _)| *id).collect();
    reads(client, project, &rules, these).await
}

/// Vrai si un lien vivant montre une analyse ou un tableau qui lit cette cohorte, elle-même ou par une autre qui la cite.
pub async fn gathers(client: &impl GenericClient, project: i64, cohort: i64) -> Result<bool, AppError> {
    let rules = cohorts::rules(client, project).await?;
    reads(client, project, &rules, BTreeSet::from([cohort])).await
}

/// La même question pour l'une de ces cohortes ; `rules` : les règles de toutes celles du site.
async fn reads(
    client: &impl GenericClient,
    project: i64,
    rules: &BTreeMap<i64, Option<Rules>>,
    mut reach: BTreeSet<i64>,
) -> Result<bool, AppError> {
    if reach.is_empty() {
        return Ok(false);
    }
    loop {
        let cites = |rules: &Option<Rules>| rules.as_ref().is_some_and(|rules| !rules.cohorts().is_disjoint(&reach));
        let more: Vec<i64> =
            rules.iter().filter(|(id, one)| !reach.contains(id) && cites(one)).map(|(id, _)| *id).collect();
        if more.is_empty() {
            break;
        }
        reach.extend(more);
    }
    let keys: Vec<String> = reach.iter().map(i64::to_string).collect();
    let read = |column: &str| {
        format!(
            "jsonb_path_exists({column}, '$.** ? (@.on == \"cohort\" && @.key == $keys[*])', jsonb_build_object('keys', $2::text[]))"
        )
    };
    let text = format!(
        "SELECT EXISTS (SELECT 1 {SHOWN} AND i.project_id = $1 AND ({} OR EXISTS (
             SELECT 1 FROM dashboards d WHERE d.id = s.dashboard_id AND {})))",
        read("i.query"),
        read("d.content")
    );
    Ok(client.query_one(&text, &[&project, &keys]).await?.get(0))
}

/// Vrai si un lien vivant montre une analyse de ce site : son nom et ses journées s'y lisent.
pub async fn shows(client: &impl GenericClient, project: i64) -> Result<bool, AppError> {
    let text = format!("SELECT EXISTS (SELECT 1 {SHOWN} AND i.project_id = $1)");
    Ok(client.query_one(&text, &[&project]).await?.get(0))
}

/// Vrai si un lien vivant donne à lire les notes de ce site, ou celles de cette seule analyse.
pub async fn tells(client: &impl GenericClient, project: i64, insight: Option<i64>) -> Result<bool, AppError> {
    let text = format!(
        "SELECT EXISTS (SELECT 1 {SHOWN} AND i.project_id = $1 AND s.notes AND ($2::bigint IS NULL OR i.id = $2))"
    );
    Ok(client.query_one(&text, &[&project, &insight]).await?.get(0))
}

/// Retient une écriture sur le site de `access` quand elle change ce que montre un lien vivant.
pub async fn retain(client: &impl GenericClient, principal: &Principal, access: &Access) -> Result<(), AppError> {
    let (org, project) = access.org_id.zip(access.project_id).ok_or(AppError::NotFound)?;
    may_change(&authz::rights(client, principal, org, &[project]).await?, [project])
}

/// Refuse une écriture qui changerait ce que montre un lien vivant à qui n'en gère pas les liens : ce que voit le
/// public se décide depuis une session, par une personne de l'organisation.
pub fn may_change(rights: &HashMap<i64, Rights>, sites: impl IntoIterator<Item = i64>) -> Result<(), AppError> {
    let mut sites = sites.into_iter();
    if sites.all(|site| rights.get(&site).is_some_and(|rights| rights.share)) {
        return Ok(());
    }
    Err(AppError::Closed(
        "Un lien de partage le montre au public : seule une personne qui gère les liens de chaque site montré, connectée \
         à son compte, peut changer ce qu'il montre."
            .into(),
    ))
}

/// Refus de montrer sans mot de passe un site mesuré sans bandeau.
pub fn needs_password() -> AppError {
    AppError::bad("Un site mesuré sans bandeau de consentement ne se partage qu'avec un mot de passe.")
}

/// Ce qui coupe des liens.
pub enum Cut {
    /// On coupe ce lien.
    One(i64),
    /// Ce qu'ils montrent est supprimé.
    Gone(Shown),
    /// Le mode de mesure de ce site change, et ce qu'ils laisseraient voir avec lui.
    Mode(i64),
}

/// Coupe des liens pour de bon : leurs mots de passe, avec le nom de qui les a reçus, et ce qu'ils ont ouvert n'ont
/// plus de raison d'être gardés.
pub async fn cut(client: &impl GenericClient, access: &Access, what: Cut) -> Result<(), AppError> {
    let (which, id, reason) = match what {
        Cut::One(id) => ("s.id = $1", id, None),
        Cut::Gone(Shown::Dashboard(id)) => ("s.dashboard_id = $1", id, Some("deleted")),
        Cut::Gone(Shown::Insight(id)) => ("s.insight_id = $1", id, Some("deleted")),
        Cut::Mode(project) => (
            "(s.project_id = $1 OR s.dashboard_id IN (
                 SELECT o.dashboard_id FROM dashboard_insights o JOIN insights i ON i.id = o.insight_id
                  WHERE i.project_id = $1 AND i.deleted_at IS NULL))",
            project,
            Some("exempt_mode"),
        ),
    };
    let text = format!(
        "WITH cut AS (UPDATE shares s SET revoked_at = now() WHERE s.revoked_at IS NULL AND {which} RETURNING s.id)
         SELECT id FROM cut ORDER BY id"
    );
    let cut: Vec<i64> = client.query(&text, &[&id]).await?.iter().map(|row| row.get(0)).collect();
    // À part : dans la même requête, un mot de passe donné pendant qu'elle attendait le lien lui échapperait.
    client.execute("DELETE FROM share_passwords WHERE share_id = ANY($1)", &[&cut]).await?;
    for id in cut {
        let mut entry = access.audit("share.revoke").target("share", id);
        if let Some(reason) = reason {
            entry = entry.after(json!({ "reason": reason }));
        }
        audit::record(client, entry).await?;
    }
    Ok(())
}

/// Signes d'un mot de passe : aucun ne se confond avec un autre.
const SIGNS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
const PASSWORD_SIGNS: usize = 20;

/// Mot de passe d'un lien, tiré au hasard : cent bits, par groupes de cinq signes.
pub fn password() -> String {
    let mut text = String::with_capacity(PASSWORD_SIGNS + 3);
    for (place, byte) in ids::random_bytes::<PASSWORD_SIGNS>().into_iter().enumerate() {
        if place > 0 && place % 5 == 0 {
            text.push('-');
        }
        text.push(char::from(SIGNS[usize::from(byte % 32)]));
    }
    text
}

/// Empreinte d'un mot de passe tel qu'on le tape : ni les majuscules, ni les tirets, ni un « o » pour un zéro n'y
/// changent rien. Il est trop long pour être deviné : une empreinte simple suffit.
pub fn password_hash(typed: &str) -> [u8; 32] {
    let sign = |sign: char| match sign.to_ascii_lowercase() {
        'o' => '0',
        'i' | 'l' => '1',
        other => other,
    };
    let text: String = typed.chars().filter(char::is_ascii_alphanumeric).map(sign).collect();
    ids::sha256(&[b"synalyse:partage:mot-de-passe", text.as_bytes()])
}

/// Empreinte de ce qu'une analyse lit : son site, ses séries, la règle de leurs objectifs, sa répartition, toutes ses
/// conditions, et les règles des cohortes qu'elles citent. La période, le pas, la comparaison et l'affichage n'y changent
/// rien ; les personnes d'une liste non plus.
fn seal(cited: &Cited, query: &Query, filters: &[Condition], cohorts: &BTreeMap<i64, &Value>) -> String {
    let mut read = json!(query);
    if let Value::Object(fields) = &mut read {
        for free in ["period", "interval", "compare", "look"] {
            fields.remove(free);
        }
    }
    let mut parts = vec![json!(cited.project), read, json!(cited.goals), json!(filters)];
    if !cohorts.is_empty() {
        parts.push(cohorts.iter().map(|(id, rules)| json!([id, rules])).collect());
    }
    ids::hex(&ids::sha256(&[b"synalyse:partage", json!(parts).to_string().as_bytes()]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(value: Value) -> Query {
        serde_json::from_value(value).unwrap()
    }

    fn board(definition: Value, settings: Value) -> Board {
        let content = json!({ "settings": settings, "groups": [{ "id": "g1", "tiles": [{ "id": "t1", "insight": 7 }, { "id": "t2", "insight": 8 }] }] });
        let (site, name) = ("Site".into(), "Visites".into());
        let goals = vec![(4, "page".to_string(), "/merci".to_string())];
        let cited = Cited { project: 3, site, exempt: false, name, query: Some(query(definition)), goals };
        Board {
            name: "Essai".into(),
            content: serde_json::from_value(content).unwrap(),
            cited: BTreeMap::from([(7, cited)]),
            cohorts: BTreeMap::new(),
        }
    }

    fn state(definition: Value, settings: Value, approved: &[String]) -> State {
        let board = board(definition, settings);
        board.state(board.content.tile("t1").unwrap(), approved)
    }

    #[test]
    fn what_may_name_someone_waits_for_an_administrator() {
        let by = |on: &str, key: &str| json!({ "kind": "trends", "series": [{}], "breakdown": { "by": [{ "on": on, "key": key }] } });
        for (on, key) in [
            ("session", "channel"),
            ("session", "device"),
            ("session", "referrer"),
            ("session", "country"),
            ("page", "host"),
        ] {
            assert_eq!(state(by(on, key), json!({}), &[]), State::Open, "{on}.{key}");
        }
        for (on, key) in [
            ("page", "path"),
            ("page", "title"),
            ("session", "entry"),
            ("session", "utm_campaign"),
            ("session", "region"),
            ("session", "city"),
            ("event", "ville"),
            ("person", "email"),
        ] {
            assert!(matches!(state(by(on, key), json!({}), &[]), State::Sensitive(_)), "{on}.{key}");
        }
        let sum = json!({ "kind": "trends", "series": [{ "events": ["Achat"], "math": "sum", "property": { "on": "event", "key": "prix" } }] });
        assert!(matches!(state(sum, json!({}), &[]), State::Sensitive(_)), "un calcul sur une propriété");
        let page = json!({ "kind": "trends", "series": [{ "page": "/clients/jeanne-martin" }] });
        assert!(matches!(state(page, json!({}), &[]), State::Sensitive(_)), "une série posée sur une page la nomme");
        let plain = || json!({ "kind": "trends", "series": [{}] });
        let person = json!({ "filters": [{ "on": "person", "key": "email", "op": "is", "values": ["a@b.fr"] }] });
        assert!(matches!(state(plain(), person, &[]), State::Sensitive(_)), "une condition du tableau");
        assert_eq!(state(plain(), json!({ "period": "7d" }), &[]), State::Open);
        let board = board(plain(), json!({}));
        assert_eq!(board.state(board.content.tile("t2").unwrap(), &[]), State::Gone, "supprimée");
    }

    #[test]
    fn a_password_reads_as_typed() {
        let drawn = password();
        assert_eq!(drawn.len(), 23);
        assert_ne!(drawn, password());
        assert_eq!(password_hash(&drawn), password_hash(&format!(" {} ", drawn.to_uppercase().replace('-', " "))));
        assert_eq!(password_hash("0a1b1"), password_hash("oaIbl"));
        assert_ne!(password_hash(&drawn), password_hash(&drawn[1..]));
    }

    #[test]
    fn an_approval_covers_one_definition() {
        let by = |extra: Value| {
            let mut query =
                json!({ "kind": "trends", "series": [{}], "breakdown": { "by": [{ "on": "page", "key": "path" }] } });
            query.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            query
        };
        let State::Sensitive(seal) = state(by(json!({})), json!({}), &[]) else { panic!("fermée") };
        let approved = [seal.clone()];
        assert_eq!(state(by(json!({})), json!({}), &approved), State::Approved(seal));
        let look = json!({ "period": "7d", "interval": "week", "compare": "previous", "look": { "chart": "bars" } });
        assert!(
            matches!(state(by(look), json!({ "period": "90d" }), &approved), State::Approved(_)),
            "la même lecture"
        );
        let filter = json!({ "filters": [{ "on": "page", "key": "path", "op": "contains", "values": ["client"] }] });
        assert!(matches!(state(by(json!({})), filter, &approved), State::Sensitive(_)), "une condition de plus");
        let other = json!({ "breakdown": { "by": [{ "on": "page", "key": "title" }] } });
        assert!(matches!(state(by(other), json!({}), &approved), State::Sensitive(_)), "une autre répartition");
    }

    #[test]
    fn an_approval_falls_with_the_rule_of_a_goal() {
        let mut board = board(
            json!({ "kind": "trends", "series": [{ "goal": 4 }], "breakdown": { "by": [{ "on": "page", "key": "path" }] } }),
            json!({}),
        );
        let read = |board: &Board, approved: &[String]| board.state(board.content.tile("t1").unwrap(), approved);
        let State::Sensitive(seal) = read(&board, &[]) else { panic!("fermée") };
        let approved = [seal.clone(), "retirée".to_string()];
        assert_eq!(board.still(&approved), [seal]);
        board.cited.get_mut(&7).unwrap().goals[0] = (4, "page_prefix".into(), "/clients/".into());
        assert!(matches!(read(&board, &approved), State::Sensitive(_)), "l'objectif vise autre chose");
        board.cited.get_mut(&7).unwrap().goals.clear();
        assert!(matches!(read(&board, &approved), State::Sensitive(_)), "supprimé");
        assert!(board.still(&approved).is_empty());
    }
}
