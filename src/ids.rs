//! Identifiants aléatoires, empreintes et hachage des mots de passe.

use argon2::Argon2;
use sha2::{Digest, Sha256};

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).expect("générateur aléatoire du système indisponible");
    buf
}

pub fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok()).collect()
}

/// Jeton secret (session, API) : 32 octets aléatoires en hexadécimal.
pub fn random_token() -> String {
    hex(&random_bytes::<32>())
}

/// Clé publique d'un projet, lisible dans le code des pages.
pub fn random_public_key() -> String {
    hex(&random_bytes::<12>())
}

/// Identifiant aléatoire positif sur 63 bits (compatible BIGINT).
pub fn random_id() -> i64 {
    (u64::from_be_bytes(random_bytes::<8>()) >> 1) as i64
}

pub fn sha256(parts: &[&[u8]]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    for part in parts {
        // Longueur en préfixe : deux découpages différents ne donnent jamais la même empreinte.
        hasher.update((part.len() as u64).to_be_bytes());
        hasher.update(part);
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(hasher.finalize().as_slice());
    out
}

/// Empreinte ramenée à un entier positif sur 63 bits.
pub fn hash_to_id(parts: &[&[u8]]) -> i64 {
    let digest = sha256(parts);
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    (u64::from_be_bytes(first) >> 1) as i64
}

/// Identifiant d'événement (UUID, 16 octets), envoyé à PostgreSQL sous sa forme binaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid(pub [u8; 16]);

impl tokio_postgres::types::ToSql for Uuid {
    fn to_sql(
        &self,
        _: &tokio_postgres::types::Type,
        out: &mut bytes::BytesMut,
    ) -> Result<tokio_postgres::types::IsNull, Box<dyn std::error::Error + Sync + Send>> {
        // Format binaire du type uuid : les 16 octets, dans l'ordre.
        out.extend_from_slice(&self.0);
        Ok(tokio_postgres::types::IsNull::No)
    }

    tokio_postgres::types::accepts!(UUID);
    tokio_postgres::types::to_sql_checked!();
}

impl Uuid {
    /// Lit un UUID sous sa forme texte : 32 chiffres hexadécimaux, avec ou sans les tirets de
    /// la forme canonique (8-4-4-4-12).
    pub fn parse(text: &str) -> Option<Self> {
        let digits: String = if text.len() == 36 {
            let dashes = [8, 13, 18, 23];
            if !text.char_indices().all(|(i, c)| dashes.contains(&i) == (c == '-')) {
                return None;
            }
            text.chars().filter(|c| *c != '-').collect()
        } else {
            text.to_string()
        };
        // `from_str_radix` accepterait un signe « + » : seuls des chiffres hexadécimaux passent.
        if digits.len() != 32 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self(unhex(&digits)?.try_into().ok()?))
    }
}

impl std::fmt::Display for Uuid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let h = hex(&self.0);
        write!(f, "{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
    }
}

/// Dernier couple (milliseconde, compteur) servi par `uuid_v7` : les identifiants d'un même
/// processus croissent dans l'ordre où ils sont tirés, même à la même milliseconde.
static UUID_CLOCK: std::sync::Mutex<(u64, u16)> = std::sync::Mutex::new((0, 0));

/// UUID version 7 (RFC 9562) : 48 bits d'horodatage en millisecondes, un compteur de 12 bits
/// pour l'ordre à milliseconde égale, puis 62 bits aléatoires.
pub fn uuid_v7() -> Uuid {
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let (ms, counter) = {
        let mut clock = UUID_CLOCK.lock().expect("horloge des UUID");
        let next = if now > clock.0 {
            (now, 0)
        } else if clock.1 < 0x0FFF {
            (clock.0, clock.1 + 1)
        } else {
            // Compteur épuisé, ou horloge qui recule : on avance d'une milliseconde.
            (clock.0 + 1, 0)
        };
        *clock = next;
        next
    };
    uuid_v7_from(ms, counter, random_bytes::<8>())
}

fn uuid_v7_from(ms: u64, counter: u16, random: [u8; 8]) -> Uuid {
    let mut b = [0u8; 16];
    b[..6].copy_from_slice(&ms.to_be_bytes()[2..]);
    b[6] = 0x70 | ((counter >> 8) as u8 & 0x0F);
    b[7] = counter as u8;
    b[8..].copy_from_slice(&random);
    b[8] = 0x80 | (b[8] & 0x3F);
    Uuid(b)
}

/// UUID version 8 déterministe : empreinte des champs qui identifient un événement importé.
/// Rejouer le même import donne le même identifiant.
pub fn uuid_v8(parts: &[&[u8]]) -> Uuid {
    let digest = sha256(parts);
    let mut b = [0u8; 16];
    b.copy_from_slice(&digest[..16]);
    b[6] = 0x80 | (b[6] & 0x0F);
    b[8] = 0x80 | (b[8] & 0x3F);
    Uuid(b)
}

const ARGON_PREFIX: &str = "argon2id";

/// Hache un mot de passe (Argon2id, paramètres par défaut de la bibliothèque).
/// Coûteux : à appeler hors du fil d'exécution asynchrone.
pub fn hash_password(password: &str) -> String {
    let salt = random_bytes::<16>();
    let mut out = [0u8; 32];
    Argon2::default().hash_password_into(password.as_bytes(), &salt, &mut out).expect("paramètres Argon2 valides");
    format!("{ARGON_PREFIX}${}${}", hex(&salt), hex(&out))
}

pub fn verify_password(password: &str, stored: &str) -> bool {
    let mut parts = stored.split('$');
    let (Some(ARGON_PREFIX), Some(salt), Some(hash), None) = (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (Some(salt), Some(expected)) = (unhex(salt), unhex(hash)) else {
        return false;
    };
    let mut out = vec![0u8; expected.len()];
    if expected.is_empty() || Argon2::default().hash_password_into(password.as_bytes(), &salt, &mut out).is_err() {
        return false;
    }
    constant_time_eq(&out, &expected)
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_round_trip() {
        let stored = hash_password("correct horse");
        assert!(verify_password("correct horse", &stored));
        assert!(!verify_password("correct horsf", &stored));
        assert!(!verify_password("correct horse", "argon2id$zz$zz"));
        assert!(!verify_password("x", ""));
        assert_ne!(stored, hash_password("correct horse"), "le sel change à chaque hachage");
    }

    #[test]
    fn hashing_is_unambiguous_and_positive() {
        assert_ne!(sha256(&[b"ab", b"c"]), sha256(&[b"a", b"bc"]));
        for i in 0..200u32 {
            assert!(hash_to_id(&[&i.to_be_bytes()]) >= 0);
            assert!(random_id() >= 0);
        }
        assert_eq!(random_token().len(), 64);
        assert_eq!(hex(&[0, 255, 16]), "00ff10");
        assert_eq!(unhex("00ff10"), Some(vec![0, 255, 16]));
        assert_eq!(unhex("0g"), None);
    }

    #[test]
    fn uuid_versions_and_order() {
        let a = uuid_v7();
        let text = a.to_string();
        assert_eq!(text.len(), 36);
        assert_eq!(&text[14..15], "7", "version 7");
        assert!(matches!(&text[19..20], "8" | "9" | "a" | "b"), "variante RFC 9562");
        // Tirés à la suite, les identifiants croissent, même dans la même milliseconde.
        let many: Vec<Uuid> = (0..5000).map(|_| uuid_v7()).collect();
        assert!(many.windows(2).all(|w| w[0] < w[1]));
        assert!(a < many[0]);
        // Compteur épuisé : la milliseconde suivante prend le relais sans casser l'ordre.
        let last = uuid_v7_from(10, 0x0FFF, [0xFF; 8]);
        assert!(last < uuid_v7_from(11, 0, [0; 8]));

        let v8 = uuid_v8(&[b"import", b"42"]);
        assert_eq!(v8, uuid_v8(&[b"import", b"42"]), "déterministe");
        assert_ne!(v8, uuid_v8(&[b"import", b"43"]));
        assert_eq!(&v8.to_string()[14..15], "8");
    }

    #[test]
    fn uuids_parse_from_text() {
        let a = uuid_v7();
        assert_eq!(Uuid::parse(&a.to_string()), Some(a));
        assert_eq!(Uuid::parse(&a.to_string().replace('-', "")), Some(a));
        assert_eq!(Uuid::parse(&a.to_string().to_uppercase()), Some(a));
        for bad in [
            "",
            "abc",
            "0190a6e2-7c1f-7000-8000-00000000000",
            "0190a6e27-c1f-7000-8000-000000000000",
            "+190a6e2-7c1f-7000-8000-000000000000",
            "+190a6e27c1f70008000000000000000",
        ] {
            assert_eq!(Uuid::parse(bad), None, "{bad}");
        }
    }
}
