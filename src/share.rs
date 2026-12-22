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
use crate::analysis::insight::{Condition, Query};
use crate::audit;
use crate::authz::{Access, Rights, Shown};
use crate::error::AppError;
use crate::ids;

/// Tuile d'une analyse partagée seule.
pub const ONLY: &str = "t1";

/// Un tableau, ses analyses et leurs sites, tels qu'en base.
pub struct Board {
    pub name: String,
    pub content: Content,
    pub cited: BTreeMap<i64, Cited>,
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
}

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
        let cited = |row: &tokio_postgres::Row| {
            let query = serde_json::from_value(row.get(4)).ok();
            let cited = Cited { project: row.get(1), site: row.get(2), exempt: row.get(5), name: row.get(3), query };
            (row.get(0), cited)
        };
        Ok(Self { name, cited: rows.iter().map(cited).collect(), content })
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
        let seal = seal(cited.project, query, &filters);
        if approved.contains(&seal) { State::Approved(seal) } else { State::Sensitive(seal) }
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

/// Refuse une écriture qui changerait ce que montre un lien vivant à qui n'en gère pas les liens : ce que voit le
/// public se décide depuis une session, par une personne de l'organisation.
pub fn may_change(rights: &HashMap<i64, Rights>, sites: impl IntoIterator<Item = i64>) -> Result<(), AppError> {
    let mut sites = sites.into_iter();
    if sites.all(|site| rights.get(&site).is_some_and(|rights| rights.share)) {
        return Ok(());
    }
    Err(AppError::Closed(
        "Un lien de partage la montre au public : seule une personne de l'organisation, connectée à son compte, peut \
         changer ce qu'il montre."
            .into(),
    ))
}

/// Refus de montrer sans mot de passe un site mesuré sans bandeau.
pub fn needs_password() -> AppError {
    AppError::bad("Un site mesuré sans bandeau de consentement ne se partage qu'avec un mot de passe.")
}

/// Coupe tous les liens qui montrent un site : son mode de mesure change, et ce qu'ils laisseraient voir avec lui.
pub async fn cut(client: &impl GenericClient, access: &Access, project: i64) -> Result<(), AppError> {
    let rows = client
        .query(
            "UPDATE shares s SET revoked_at = now()
              WHERE s.revoked_at IS NULL
                AND (s.project_id = $1 OR s.dashboard_id IN (
                         SELECT o.dashboard_id FROM dashboard_insights o JOIN insights i ON i.id = o.insight_id
                          WHERE i.project_id = $1))
             RETURNING s.id",
            &[&project],
        )
        .await?;
    for row in rows {
        let entry = access.audit("share.revoke").target("share", row.get::<_, i64>(0));
        audit::record(client, entry.after(json!({ "reason": "exempt_mode" }))).await?;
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

/// Empreinte de ce qu'une analyse lit : son site, ses séries, sa répartition et toutes ses conditions. La période, le
/// pas, la comparaison et l'affichage n'y changent rien.
pub fn seal(project: i64, query: &Query, filters: &[Condition]) -> String {
    let mut read = json!(query);
    if let Value::Object(fields) = &mut read {
        for free in ["period", "interval", "compare", "look"] {
            fields.remove(free);
        }
    }
    ids::hex(&ids::sha256(&[b"synalyse:partage", json!([project, read, filters]).to_string().as_bytes()]))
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
        let cited = Cited { project: 3, site, exempt: false, name, query: Some(query(definition)) };
        Board {
            name: "Essai".into(),
            content: serde_json::from_value(content).unwrap(),
            cited: BTreeMap::from([(7, cited)]),
        }
    }

    fn state(definition: Value, settings: Value, approved: &[String]) -> State {
        let board = board(definition, settings);
        board.state(board.content.tile("t1").unwrap(), approved)
    }

    #[test]
    fn what_may_name_someone_waits_for_an_administrator() {
        let by = |on: &str, key: &str| json!({ "kind": "trends", "series": [{}], "breakdown": { "by": [{ "on": on, "key": key }] } });
        for (on, key) in [("session", "channel"), ("session", "device"), ("session", "referrer"), ("page", "host")] {
            assert_eq!(state(by(on, key), json!({}), &[]), State::Open, "{on}.{key}");
        }
        for (on, key) in [
            ("page", "path"),
            ("page", "title"),
            ("session", "entry"),
            ("session", "utm_campaign"),
            ("event", "ville"),
            ("person", "email"),
        ] {
            assert!(matches!(state(by(on, key), json!({}), &[]), State::Sensitive(_)), "{on}.{key}");
        }
        let sum = json!({ "kind": "trends", "series": [{ "events": ["Achat"], "math": "sum", "property": { "on": "event", "key": "prix" } }] });
        assert!(matches!(state(sum, json!({}), &[]), State::Sensitive(_)), "un calcul sur une propriété");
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
}
