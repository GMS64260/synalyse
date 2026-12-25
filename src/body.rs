//! Lecture bornée des corps de requête (architecture § 5.2) : en taille, en temps, et pour les
//! routes de collecte, dans le budget d'admission (`admission`).
//!
//! Un corps au-delà du plafond de sa route reçoit 413 `payload_too_large` après avoir été lu à vide
//! (dans une borne de taille et de temps) : le client reçoit la réponse au lieu d'une connexion
//! coupée. Un corps qui arrive trop lentement reçoit 408 `request_timeout`. Aucune route ne s'en
//! remet plus à `DefaultBodyLimit`, qui répondait avant d'avoir lu et coupait la connexion.
//!
//! Plafonds du palier S : 64 Kio pour les envois publics (`/i`, `/matomo.php`, `/index.php`) et
//! pour l'API, 8 Mio pour l'import de l'API, un Mio pour les personnes d'une liste, 2 Mio pour un
//! morceau d'enregistrement (`/r`).

use std::time::Duration;

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::Request;
use axum::http::{HeaderValue, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::admission::{self, Class, Reserved};
use crate::error::AppError;

/// Bornes de lecture d'un corps.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Corps gardé au plus.
    pub keep: usize,
    /// Au-delà de `keep`, octets lus et jetés au plus avant de répondre 413.
    pub drain: u64,
    /// Temps accordé à la lecture à vide.
    pub drain_time: Duration,
    /// Temps accordé à la lecture d'un corps gardé : au-delà, 408.
    pub read_time: Duration,
}

impl Limits {
    /// Envois publics de collecte et API JSON.
    pub const SMALL: Self =
        Self { keep: 64 << 10, drain: 8 << 20, drain_time: Duration::from_secs(5), read_time: Duration::from_secs(10) };
    /// Import de l'API : 5 000 événements.
    pub const IMPORT: Self = Self {
        keep: 8 << 20,
        drain: 16 << 20,
        drain_time: Duration::from_secs(10),
        read_time: Duration::from_secs(60),
    };
    /// Personnes rangées dans une liste : dix mille identifiants.
    pub const PEOPLE: Self =
        Self { keep: 1 << 20, drain: 8 << 20, drain_time: Duration::from_secs(5), read_time: Duration::from_secs(30) };
    /// Morceau d'enregistrement de session, compressé ou non.
    pub const RECORDING: Self =
        Self { keep: 2 << 20, drain: 8 << 20, drain_time: Duration::from_secs(5), read_time: Duration::from_secs(30) };
}

/// Taille du corps quand elle est connue d'avance : `Content-Length`, ou zéro pour une requête
/// sans corps ; None pour un corps en flux (HTTP/1.1 `chunked`, HTTP/2 sans longueur).
pub fn announced(body: &Body) -> Option<u64> {
    body.size_hint().exact()
}

/// Réservation d'un corps dans le budget d'admission, prise au fil de la lecture : un envoi lent
/// ne tient que les octets qu'il a vraiment envoyés, plus un pas d'avance.
pub struct Admission {
    held: Reserved,
    /// Octets du corps couverts par la réservation.
    covered: usize,
    /// Octets réservés en plus du corps (adresse de la requête).
    extra: usize,
    class: Class,
}

/// Pas de réservation : 16 Kio, ou le corps entier s'il est plus petit.
const STEP: usize = 16 * 1024;

impl Admission {
    /// Couvre `total` octets de corps ; faux si le budget manque.
    fn cover(&mut self, total: usize) -> bool {
        if total <= self.covered {
            return true;
        }
        let step = (total - self.covered).max(STEP);
        match admission::budget().try_reserve_for(step, self.class) {
            Some(more) => {
                self.held.merge(more);
                self.covered += step;
                true
            }
            None => false,
        }
    }

    /// Le corps ne sera pas gardé (lu à vide) : sa place est rendue tout de suite.
    fn release_body(&mut self) {
        self.held.shrink_to(self.extra);
        self.covered = 0;
    }

    /// La réservation, ramenée au corps lu et à l'adresse.
    pub fn into_reserved(mut self, body_len: usize) -> Reserved {
        self.held.shrink_to(self.extra + body_len);
        self.held
    }
}

/// Refus faute de place : compté, 503.
fn saturated() -> AppError {
    crate::metrics::reject(crate::metrics::Rejection::Saturated, 1);
    admission::full()
}

/// Ouvre la réservation d'un corps avant de le lire : l'adresse (`extra`) et le premier pas du
/// corps. Rien n'est réservé pour un corps qui sera lu à vide. Budget plein : 503, sans lecture.
pub fn admit(announced: Option<u64>, limits: Limits, extra: usize, class: Class) -> Result<Admission, AppError> {
    let first = match announced {
        Some(n) if n > limits.keep as u64 => 0,
        Some(n) => (n as usize).min(STEP),
        None => STEP.min(limits.keep),
    };
    let held = admission::budget().try_reserve_for(extra + first, class).ok_or_else(saturated)?;
    Ok(Admission { held, covered: first, extra, class })
}

/// Lit le corps, `limits.keep` octets au plus, en étendant la réservation `admission` (s'il y en
/// a une) au fil des octets reçus. Un corps plus gros est lu jusqu'au bout et jeté au fil de l'eau
/// (la mémoire ne tient qu'un fragment), dans les bornes `drain` et `drain_time`, avant la réponse
/// 413 ; de même avant un 503 si le budget manque en cours de lecture. Un corps annoncé au-delà de
/// `drain` est refusé sans être lu.
pub async fn read(
    announced: Option<u64>,
    body: Body,
    limits: Limits,
    mut admission: Option<&mut Admission>,
) -> Result<Bytes, AppError> {
    use futures_util::StreamExt;

    /// Pourquoi le reste du corps est lu à vide.
    enum Drain {
        TooLarge,
        Full,
    }

    if announced.is_some_and(|n| n > limits.drain) {
        return Err(AppError::PayloadTooLarge);
    }
    let mut stream = body.into_data_stream();
    // Aucune préallocation sur la foi de `Content-Length` : la mémoire suit les octets reçus.
    let mut kept: Vec<u8> = Vec::new();
    let mut seen: u64 = 0;
    let read_until = tokio::time::Instant::now() + limits.read_time;
    // Taille annoncée déjà trop grande : rien n'est gardé, le corps est lu à vide tout de suite.
    let mut draining = announced
        .is_some_and(|n| n > limits.keep as u64)
        .then(|| (Drain::TooLarge, tokio::time::Instant::now() + limits.drain_time));
    loop {
        let until = draining.as_ref().map_or(read_until, |(_, until)| *until);
        let next = match tokio::time::timeout_at(until, stream.next()).await {
            Ok(next) => next,
            Err(_) => break,
        };
        let Some(chunk) = next else {
            return match draining {
                None => Ok(Bytes::from(kept)),
                Some((Drain::TooLarge, _)) => Err(AppError::PayloadTooLarge),
                Some((Drain::Full, _)) => Err(saturated()),
            };
        };
        let chunk = chunk.map_err(|_| AppError::bad("Corps de requête interrompu."))?;
        seen += chunk.len() as u64;
        if seen > limits.drain {
            return Err(AppError::PayloadTooLarge);
        }
        if draining.is_some() {
            continue;
        }
        let total = kept.len() + chunk.len();
        let drain_until = tokio::time::Instant::now() + limits.drain_time;
        let refusal = if total > limits.keep {
            // Trop gros : la suite est lue à vide.
            Some(Drain::TooLarge)
        } else if admission.as_deref_mut().is_some_and(|a| !a.cover(total)) {
            Some(Drain::Full)
        } else {
            None
        };
        if let Some(reason) = refusal {
            kept = Vec::new();
            if let Some(a) = admission.as_deref_mut() {
                a.release_body();
            }
            draining = Some((reason, drain_until));
        } else {
            kept.extend_from_slice(&chunk);
        }
    }
    // Délai écoulé : trop lent pour un corps gardé ; lecture à vide inachevée sinon.
    Err(match draining {
        None => AppError::RequestTimeout,
        Some((Drain::TooLarge, _)) => AppError::PayloadTooLarge,
        Some((Drain::Full, _)) => saturated(),
    })
}

/// Lit le corps à vide, dans les bornes de la lecture à vide, sans rien garder : un refus
/// prononcé avant la lecture (permission, budget plein) arrive ainsi au client, au lieu d'une
/// connexion coupée pendant qu'il envoie encore.
pub async fn discard(announced: Option<u64>, body: Body, limits: Limits) {
    use futures_util::StreamExt;

    if announced == Some(0) || announced.is_some_and(|n| n > limits.drain) {
        return;
    }
    let mut stream = body.into_data_stream();
    let until = tokio::time::Instant::now() + limits.drain_time;
    let mut seen: u64 = 0;
    while let Ok(Some(Ok(chunk))) = tokio::time::timeout_at(until, stream.next()).await {
        seen += chunk.len() as u64;
        if seen > limits.drain {
            break;
        }
    }
}

/// Lit le corps d'une requête dans ses bornes et le remet en mémoire : l'extracteur du
/// gestionnaire le relit sans nouvelle limite. `class` : réservé à ce titre dans le budget
/// d'admission au fil de la lecture, et gardé jusqu'à la fin du gestionnaire.
async fn bounded(request: Request, next: Next, limits: Limits, class: Option<Class>) -> Result<Response, AppError> {
    let (parts, body) = request.into_parts();
    let size = announced(&body);
    // Une requête sans corps (GET de /matomo.php) ne compte que son adresse.
    let mut admitted = match class.map(|class| admit(size, limits, parts.uri.to_string().len(), class)) {
        Some(Err(error)) => {
            discard(size, body, limits).await;
            return Err(error);
        }
        Some(Ok(admitted)) => Some(admitted),
        None => None,
    };
    let bytes = if size == Some(0) { Bytes::new() } else { read(size, body, limits, admitted.as_mut()).await? };
    let held = admitted.map(|a| a.into_reserved(bytes.len()));
    let response = next.run(Request::from_parts(parts, Body::from(bytes))).await;
    drop(held);
    Ok(response)
}

/// Couche des envois publics de collecte : budget d'admission, 64 Kio au plus. Les refus portent
/// `Access-Control-Allow-Origin` : un navigateur peut les lire.
pub async fn public(request: Request, next: Next) -> Response {
    match bounded(request, next, Limits::SMALL, Some(Class::Public)).await {
        Ok(response) => response,
        Err(error) => {
            let mut response = error.into_response();
            let headers = response.headers_mut();
            headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
            headers.insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("retry-after"));
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            response
        }
    }
}

/// Couche de l'API JSON : 64 Kio au plus, sans budget d'admission.
pub async fn api(request: Request, next: Next) -> Response {
    bounded(request, next, Limits::SMALL, None).await.unwrap_or_else(IntoResponse::into_response)
}

/// Couche des personnes d'une liste : un Mio au plus, pris sur le budget des envois en gros.
pub async fn people(request: Request, next: Next) -> Response {
    bounded(request, next, Limits::PEOPLE, Some(Class::Bulk)).await.unwrap_or_else(IntoResponse::into_response)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    const SMALL: Limits =
        Limits { keep: 10, drain: 100, drain_time: Duration::from_millis(200), read_time: Duration::from_millis(300) };

    /// Corps en fragments de `size` octets, `count` fois, qui compte ce qui en a été lu ; puis,
    /// avec `hang`, ne finit jamais.
    fn chunked(size: usize, count: usize, hang: bool, read: Arc<AtomicU64>) -> Body {
        let chunks = futures_util::stream::iter((0..count).map(move |_| {
            read.fetch_add(size as u64, Ordering::SeqCst);
            Ok::<_, std::io::Error>(Bytes::from(vec![b'x'; size]))
        }));
        if hang {
            use futures_util::StreamExt;
            Body::from_stream(chunks.chain(futures_util::stream::pending()))
        } else {
            Body::from_stream(chunks)
        }
    }

    #[tokio::test]
    async fn a_body_within_the_limit_is_kept() {
        let body = super::read(None, Body::from("0123456789"), SMALL, None).await.unwrap();
        assert_eq!(&body[..], b"0123456789");
        let counted = Arc::new(AtomicU64::new(0));
        let body = super::read(None, chunked(5, 2, false, counted), SMALL, None).await.unwrap();
        assert_eq!(body.len(), 10);
    }

    /// Un corps trop gros est lu jusqu'au bout avant le 413 : le client reçoit la réponse.
    #[tokio::test]
    async fn a_body_too_large_is_drained_before_the_refusal() {
        let counted = Arc::new(AtomicU64::new(0));
        let error = super::read(None, chunked(7, 12, false, counted.clone()), SMALL, None).await.unwrap_err();
        assert!(matches!(error, AppError::PayloadTooLarge));
        assert_eq!(counted.load(Ordering::SeqCst), 84, "tout le corps a été lu");
    }

    /// Lecture à vide bornée : en taille, en temps, et sans lecture pour une taille annoncée trop grande.
    #[tokio::test]
    async fn draining_is_bounded() {
        let counted = Arc::new(AtomicU64::new(0));
        let error = super::read(None, chunked(30, 10, false, counted.clone()), SMALL, None).await.unwrap_err();
        assert!(matches!(error, AppError::PayloadTooLarge));
        assert!(counted.load(Ordering::SeqCst) <= 120, "lecture arrêtée après la borne");

        let counted = Arc::new(AtomicU64::new(0));
        let started = std::time::Instant::now();
        let error = super::read(None, chunked(20, 1, true, counted), SMALL, None).await.unwrap_err();
        assert!(matches!(error, AppError::PayloadTooLarge));
        assert!(started.elapsed() < Duration::from_secs(5), "un envoi qui traîne n'est pas attendu sans fin");

        let counted = Arc::new(AtomicU64::new(0));
        let error = super::read(Some(101), chunked(1, 1, true, counted.clone()), SMALL, None).await.unwrap_err();
        assert!(matches!(error, AppError::PayloadTooLarge));
        assert_eq!(counted.load(Ordering::SeqCst), 0, "rien n'est lu");
        // Taille annoncée au-delà de ce qui est gardé : lecture à vide dès le premier octet.
        let counted = Arc::new(AtomicU64::new(0));
        let started = std::time::Instant::now();
        let error = super::read(Some(50), chunked(1, 1, true, counted), SMALL, None).await.unwrap_err();
        assert!(matches!(error, AppError::PayloadTooLarge));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// Un corps dans la limite qui arrive trop lentement reçoit 408, dans le délai de lecture.
    #[tokio::test]
    async fn a_slow_body_times_out() {
        let counted = Arc::new(AtomicU64::new(0));
        let started = std::time::Instant::now();
        let error = super::read(None, chunked(5, 1, true, counted), SMALL, None).await.unwrap_err();
        assert!(matches!(error, AppError::RequestTimeout), "{error:?}");
        assert!(started.elapsed() >= Duration::from_millis(250) && started.elapsed() < Duration::from_secs(2));
    }

    /// La réservation suit les octets reçus, pas la taille annoncée : un envoi qui annonce 2 Mio
    /// et n'envoie rien ne tient qu'un pas ; un corps lu est couvert entier, puis ramené à sa taille.
    #[tokio::test]
    async fn admission_follows_the_bytes_received() {
        let limits = Limits { keep: 2 << 20, ..SMALL };
        let slow = admit(Some(2 << 20), limits, 20, Class::Public).unwrap();
        assert_eq!(slow.held.bytes(), 20 + STEP, "un pas d'avance, pas les 2 Mio annoncés");
        let drained = admit(Some(5 << 20), limits, 0, Class::Public).unwrap();
        assert_eq!(drained.held.bytes(), 0, "un corps lu à vide ne réserve rien");

        let counted = Arc::new(AtomicU64::new(0));
        let limits = Limits { keep: 1 << 20, drain: 2 << 20, ..SMALL };
        let mut streamed = admit(None, limits, 0, Class::Public).unwrap();
        let body = super::read(None, chunked(4096, 40, false, counted), limits, Some(&mut streamed)).await.unwrap();
        assert_eq!(body.len(), 40 * 4096);
        assert!(streamed.held.bytes() >= body.len() && streamed.held.bytes() < body.len() + 2 * STEP);
        assert_eq!(streamed.into_reserved(body.len()).bytes(), 40 * 4096);
        drop((slow, drained));
    }
}
