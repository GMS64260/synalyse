//! Adresses exclues de la mesure d'un projet : postes de l'équipe, contrôles de disponibilité.
//!
//! La liste est donnée par un administrateur du projet et comparée, en mémoire, à l'adresse de
//! chaque envoi public. L'adresse d'un visiteur n'est ni gardée ni journalisée pour autant, et un
//! envoi écarté reçoit la réponse d'un envoi pris : il n'apprend rien de la liste.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use serde_json::Value;

/// Clé de la liste dans les réglages du projet (`projects.settings`).
pub const SETTING: &str = "excluded_ips";
/// Adresses et réseaux au plus par projet.
pub const MAX: usize = 50;
/// Réseaux les plus larges admis : au-delà, une faute de frappe couperait la mesure d'un pays.
const WIDEST_V4: u8 = 8;
const WIDEST_V6: u8 = 16;

/// Adresse seule ou réseau, réduit à sa première adresse (`203.0.113.7/24` vaut `203.0.113.0/24`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    base: IpAddr,
    prefix: u8,
}

impl Network {
    /// None si le texte n'est ni une adresse ni un réseau en notation CIDR, ou s'il est trop large.
    pub fn parse(text: &str) -> Option<Self> {
        let (address, prefix) = match text.trim().split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text.trim(), None),
        };
        let written: IpAddr = address.parse().ok()?;
        // Une adresse IPv4 écrite en IPv6 (`::ffff:203.0.113.7`) se compare en IPv4 ; un préfixe
        // n'y voudrait pas dire la même chose.
        let address = written.to_canonical();
        let (full, widest) = if address.is_ipv4() { (32, WIDEST_V4) } else { (128, WIDEST_V6) };
        let prefix = match prefix {
            None => full,
            Some(_) if address != written => return None,
            Some(digits) if digits.bytes().all(|b| b.is_ascii_digit()) => digits.parse::<u8>().ok()?,
            Some(_) => return None,
        };
        (widest..=full).contains(&prefix).then(|| Self { base: masked(address, prefix), prefix })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        ip.is_ipv4() == self.base.is_ipv4() && masked(ip, self.prefix) == self.base
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let full = if self.base.is_ipv4() { 32 } else { 128 };
        if self.prefix == full { write!(f, "{}", self.base) } else { write!(f, "{}/{}", self.base, self.prefix) }
    }
}

/// Première adresse du réseau de `ip` ; `prefix` ne dépasse pas la longueur de l'adresse.
fn masked(ip: IpAddr, prefix: u8) -> IpAddr {
    let free = |bits: u32| bits - u32::from(prefix);
    match ip {
        IpAddr::V4(v4) => IpAddr::V4(Ipv4Addr::from(u32::from(v4) & u32::MAX.checked_shl(free(32)).unwrap_or(0))),
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & u128::MAX.checked_shl(free(128)).unwrap_or(0))),
    }
}

/// Liste d'un projet, lue dans ses réglages ; une entrée illisible est ignorée.
pub fn from_settings(settings: &Value) -> Vec<Network> {
    let entries = settings.get(SETTING).and_then(Value::as_array).into_iter().flatten();
    entries.filter_map(Value::as_str).filter_map(Network::parse).take(MAX).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn network(text: &str) -> Network {
        Network::parse(text).unwrap_or_else(|| panic!("{text} refusé"))
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn an_address_excludes_itself_only() {
        let alone = network(" 203.0.113.7 ");
        assert!(alone.contains(ip("203.0.113.7")));
        assert!(!alone.contains(ip("203.0.113.8")));
        assert!(alone.contains(ip("::ffff:203.0.113.7")), "la même adresse, vue par une écoute IPv6");
        assert!(!alone.contains(ip("2001:db8::7")));
        assert_eq!(network("::ffff:203.0.113.7"), alone);
    }

    #[test]
    fn a_network_excludes_its_addresses() {
        let v4 = network("203.0.113.7/24");
        assert_eq!(v4.to_string(), "203.0.113.0/24", "réduit à sa première adresse");
        assert!(v4.contains(ip("203.0.113.255")) && !v4.contains(ip("203.0.114.0")));
        let v6 = network("2001:db8:1:2:aaaa::1/64");
        assert_eq!(v6.to_string(), "2001:db8:1:2::/64");
        assert!(v6.contains(ip("2001:db8:1:2:ffff:ffff:ffff:ffff")) && !v6.contains(ip("2001:db8:1:3::1")));
        assert!(!v6.contains(ip("203.0.113.7")), "autre famille : ni égalité ni débordement");
        assert_eq!(network("203.0.113.7/32").to_string(), "203.0.113.7");
        assert_eq!(network("2001:db8::1/128").to_string(), "2001:db8::1");
    }

    #[test]
    fn unreadable_or_too_wide_entries_are_refused() {
        for bad in [
            "",
            "exemple.fr",
            "203.0.113",
            "203.0.113.7/33",
            "203.0.113.7/",
            "203.0.113.7/+8",
            "203.0.113.7/24/2",
            "0.0.0.0/0",
            "10.0.0.0/7",
            "::/0",
            "2001:db8::/15",
            "2001:db8::/129",
            "::ffff:203.0.113.0/120",
            "203.0.113.7:443",
            "fe80::1%eth0",
        ] {
            assert_eq!(Network::parse(bad), None, "{bad:?}");
        }
        assert_eq!(network("10.0.0.0/8").to_string(), "10.0.0.0/8");
    }

    #[test]
    fn settings_ignore_what_they_cannot_read() {
        let settings = json!({ "excluded_ips": ["203.0.113.7", 12, "n'importe quoi", "2001:db8::/48"] });
        let read: Vec<String> = from_settings(&settings).iter().map(ToString::to_string).collect();
        assert_eq!(read, ["203.0.113.7", "2001:db8::/48"]);
        assert!(from_settings(&json!({})).is_empty());
        assert!(from_settings(&json!({ "excluded_ips": "203.0.113.7" })).is_empty());
    }
}
