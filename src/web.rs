//! Interface web embarquée dans le binaire.
//!
//! En développement, `SYNALYSE_WEB_DIR` fait lire les fichiers sur le disque à chaque
//! requête : on modifie l'interface sans recompiler.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

use crate::error::AppError;
use crate::{AppState, authz, ids};

struct Asset {
    path: &'static str,
    mime: &'static str,
    bytes: &'static [u8],
}

const ASSETS: &[Asset] = &[
    Asset { path: "index.html", mime: "text/html; charset=utf-8", bytes: include_bytes!("../web/index.html") },
    Asset { path: "app.css", mime: "text/css; charset=utf-8", bytes: include_bytes!("../web/app.css") },
    Asset { path: "app.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/app.js") },
    Asset { path: "fiche.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/fiche.js") },
    Asset { path: "analyses.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/analyses.js") },
    Asset { path: "answer.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/answer.js") },
    Asset {
        path: "definition.js",
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../web/definition.js"),
    },
    Asset { path: "fields.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/fields.js") },
    Asset { path: "formes.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/formes.js") },
    Asset { path: "ajout.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/ajout.js") },
    Asset { path: "dialogue.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/dialogue.js") },
    Asset { path: "liste.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/liste.js") },
    Asset { path: "modeles.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/modeles.js") },
    Asset { path: "notes.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/notes.js") },
    Asset { path: "tableau.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/tableau.js") },
    Asset { path: "tableaux.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/tableaux.js") },
    Asset { path: "texte.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/texte.js") },
    Asset {
        path: "entonnoir.js",
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../web/entonnoir.js"),
    },
    Asset {
        path: "retention.js",
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../web/retention.js"),
    },
    Asset { path: "parcours.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/parcours.js") },
    Asset {
        path: "contraste.js",
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../web/contraste.js"),
    },
    Asset {
        path: "personnes.js",
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../web/personnes.js"),
    },
    Asset { path: "carte.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/carte.js") },
    Asset { path: "cohortes.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/cohortes.js") },
    Asset { path: "groupes.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/groupes.js") },
    Asset { path: "regles.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/regles.js") },
    Asset { path: "monde.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/monde.js") },
    Asset { path: "tuile.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/tuile.js") },
    Asset { path: "chart.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/chart.js") },
    Asset { path: "labels.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/labels.js") },
    Asset { path: "ui.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/ui.js") },
    Asset { path: "logo.svg", mime: "image/svg+xml", bytes: include_bytes!("../web/logo.svg") },
    Asset { path: "partage.html", mime: "text/html; charset=utf-8", bytes: include_bytes!("../web/partage.html") },
    Asset { path: "partage.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/partage.js") },
    Asset { path: "liens.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/liens.js") },
    Asset { path: "image.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/image.js") },
    Asset { path: "player.html", mime: "text/html; charset=utf-8", bytes: include_bytes!("../web/player.html") },
    Asset { path: "player.css", mime: "text/css; charset=utf-8", bytes: include_bytes!("../web/player.css") },
    Asset { path: "player.js", mime: "text/javascript; charset=utf-8", bytes: include_bytes!("../web/player.js") },
    Asset {
        path: "replay.min.js",
        mime: "text/javascript; charset=utf-8",
        bytes: include_bytes!("../vendor/rrweb/replay.min.js"),
    },
    Asset {
        path: "replay.min.css",
        mime: "text/css; charset=utf-8",
        bytes: include_bytes!("../vendor/rrweb/replay.min.css"),
    },
    Asset { path: "manrope.woff2", mime: "font/woff2", bytes: include_bytes!("../web/fonts/manrope.woff2") },
];

/// Politique de sécurité de l'interface : aucun contenu tiers, aucun script ni style en ligne.
const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; \
                   connect-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

/// Politique du lecteur d'enregistrements, page à part affichée dans un cadre de l'interface.
/// Une page rejouée recharge ses images, ses polices et ses feuilles de style depuis le site
/// d'origine et porte des styles en ligne : ces sources sont ouvertes ici, et ici seulement.
/// Aucun script hors des nôtres ne s'exécute, où que ce soit.
/// Seul `https:` est ouvert : un enregistrement forgé ne peut pas faire interroger le réseau
/// local de la personne qui le regarde.
const PLAYER_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline' https:; \
                          img-src 'self' data: blob: https:; font-src 'self' data: https:; \
                          media-src https: data: blob:; connect-src 'self'; frame-src 'self'; base-uri 'none'; \
                          form-action 'none'; frame-ancestors 'self'";

/// Politique de la page d'un lien de partage, sans `frame-ancestors`, qui dépend du lien.
const SHARED_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; \
                          font-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'";

/// Contenu d'un fichier de l'interface.
async fn read(asset: &Asset) -> Vec<u8> {
    let name = asset.path;
    // La liste ci-dessus sert de liste blanche : `name` ne peut pas sortir du dossier.
    let disk = match std::env::var("SYNALYSE_WEB_DIR") {
        Ok(dir) => {
            let file = if name == "manrope.woff2" { "fonts/manrope.woff2" } else { name };
            // Les fichiers de `vendor/` ne sont pas dans ce dossier : la copie embarquée sert.
            tokio::fs::read(std::path::Path::new(&dir).join(file)).await.ok()
        }
        Err(_) => None,
    };
    disk.unwrap_or_else(|| asset.bytes.to_vec())
}

async fn serve(name: &str, request: &HeaderMap) -> Response {
    let Some(asset) = ASSETS.iter().find(|a| a.path == name) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let bytes = read(asset).await;
    let etag = format!("\"{}\"", ids::hex(&ids::sha256(&[&bytes])[..8]));
    let fresh = request.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v == etag);

    let mut response = if fresh { StatusCode::NOT_MODIFIED.into_response() } else { bytes.into_response() };
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(asset.mime));
    // Toujours revalider : une mise à jour du serveur est visible au rechargement suivant.
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    headers.insert(header::ETAG, HeaderValue::from_str(&etag).expect("empreinte hexadécimale"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if name == "index.html" {
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(CSP));
        headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
        headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    }
    if name == "player.html" {
        headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(PLAYER_CSP));
        headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
        headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("SAMEORIGIN"));
    }
    response
}

pub async fn index(headers: HeaderMap) -> Response {
    serve("index.html", &headers).await
}

pub async fn player(headers: HeaderMap) -> Response {
    serve("player.html", &headers).await
}

/// Thème qu'impose l'adresse d'un lien de partage ; absent ou inconnu, celui de l'appareil.
fn theme(query: Option<&str>) -> Option<&'static str> {
    let wanted = form_urlencoded::parse(query?.as_bytes()).find(|(key, _)| key == "theme")?.1;
    ["light", "dark"].into_iter().find(|theme| *theme == wanted)
}

/// Page d'un lien de partage. Elle est la même quel que soit le lien : ce qu'il montre se lit ensuite par l'API.
/// Un lien qui ne s'ouvre pas répond 404, avec la page qui le dit.
pub async fn shared(State(state): State<AppState>, Path(token): Path<String>, uri: Uri) -> Response {
    let door = match state.pool.get().await {
        Ok(client) => authz::shared(&**client, &token, None).await,
        Err(error) => Err(error.into()),
    };
    let (status, embed) = match door {
        Ok(door) => (StatusCode::OK, door.embed),
        Err(AppError::NotFound) => (StatusCode::NOT_FOUND, false),
        Err(error) => return error.into_response(),
    };
    let Some(page) = ASSETS.iter().find(|a| a.path == "partage.html") else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut html = String::from_utf8_lossy(&read(page).await).into_owned();
    if let Some(theme) = theme(uri.query()) {
        html = html.replacen("<html lang=\"fr\">", &format!("<html lang=\"fr\" data-theme=\"{theme}\">"), 1);
    }
    let mut response = (status, html).into_response();
    let headers = response.headers_mut();
    let csp = format!("{SHARED_CSP}; frame-ancestors {}", if embed { "*" } else { "'none'" });
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(page.mime));
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_str(&csp).expect("politique ASCII"));
    if !embed {
        headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    }
    // L'adresse vaut un accès : ni cache, ni moteur de recherche, ni page suivante ne doit la garder.
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow"));
    response
}

pub async fn asset(Path(name): Path<String>, headers: HeaderMap) -> Response {
    if name.ends_with(".html") {
        return StatusCode::NOT_FOUND.into_response();
    }
    serve(&name, &headers).await
}
