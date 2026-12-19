//! Admission par octets en vol (architecture § 5.2, principe P5) : la mémoire que tiennent les
//! envois reçus est bornée avant même la lecture de leur corps.
//!
//! Trois réserves, chacune un sémaphore pondéré en octets, partagées par tout le processus :
//!
//! - **le budget d'admission** (`SYNALYSE_INGEST_BUDGET_BYTES`, 24 Mio au palier S et au moins) :
//!   chaque envoi de `/i`, `/matomo.php`, `/index.php`, de l'import de l'API et de `/r` y réserve
//!   son corps **au fil de la lecture** (`body`) : un envoi lent ne tient que ce qu'il a envoyé.
//!   Plein, il fait répondre 503 avec `Retry-After`, après avoir lu à vide le reste du corps
//!   (dans les bornes de `body`) pour que la réponse arrive. Les envois en gros (`/r`, import) n'en
//!   prennent jamais les derniers `BULK_FLOOR` octets, gardés aux envois publics de la collecte ;
//! - **la part de décompression** : `UNPACK_BYTES` pris sur le budget d'admission, pour le texte
//!   d'un morceau d'enregistrement décompressé (un à la fois par processus) : il n'attend jamais
//!   la place des autres envois, et ne la leur prend pas ;
//! - **la file d'écriture** (`SYNALYSE_INGEST_QUEUE_BYTES`, 16 Mio au palier S) : chaque
//!   événement mis en file y réserve sa taille en mémoire, rendue quand son lot est écrit (lot en
//!   cours d'écriture compris). Pleine, l'événement est perdu et compté (`queue_full`).
//!
//! `synalyse_ingest_bytes_in_flight` est la somme des trois : ce qui est réservé, pas une
//! estimation. Aucune réserve n'attend : une demande qui ne passe pas tout de suite est refusée
//! (un sémaphore équitable donnerait à une grosse demande en attente chaque octet rendu).

use std::sync::{Arc, OnceLock};

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::error::AppError;

/// Budget d'admission par défaut (palier S), qui est aussi le plus petit accepté : la part de
/// décompression, un import de 8 Mio et la part des envois publics doivent y tenir.
pub const DEFAULT_BUDGET: usize = 24 << 20;
pub const MIN_BUDGET: usize = DEFAULT_BUDGET;
/// File d'écriture par défaut (palier S).
pub const DEFAULT_QUEUE: usize = 16 << 20;
/// Part du budget gardée pour la décompression d'un morceau d'enregistrement.
pub const UNPACK_BYTES: usize = 8 << 20;
/// Place du budget que les envois en gros (`/r`, import) laissent toujours aux envois publics.
pub const BULK_FLOOR: usize = 4 << 20;
/// Délai conseillé à un envoi refusé faute de place.
pub const RETRY_AFTER_SECONDS: u64 = 5;

/// Qui réserve : les envois publics de la collecte peuvent tout prendre ; les envois en gros
/// laissent `BULK_FLOOR` octets libres.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    Public,
    Bulk,
}

/// Sémaphore pondéré en octets.
pub struct Budget {
    semaphore: Arc<Semaphore>,
    capacity: usize,
    /// Place que les envois en gros laissent libre.
    floor: usize,
}

/// Octets réservés, rendus quand la réservation est détruite.
#[derive(Debug, Default)]
pub struct Reserved {
    permit: Option<OwnedSemaphorePermit>,
}

impl Reserved {
    pub fn bytes(&self) -> usize {
        self.permit.as_ref().map_or(0, OwnedSemaphorePermit::num_permits)
    }

    /// Rend ce qui dépasse `bytes` : la réservation était un plafond, la taille réelle est connue.
    pub fn shrink_to(&mut self, bytes: usize) {
        if let Some(permit) = self.permit.as_mut()
            && permit.num_permits() > bytes
        {
            drop(permit.split(permit.num_permits() - bytes));
        }
    }

    /// Détache `bytes` octets de la réservation (au plus ce qu'elle tient), pour un usage à part.
    pub fn split(&mut self, bytes: usize) -> Reserved {
        let permit = match self.permit.as_mut() {
            Some(permit) if bytes > 0 => permit.split(bytes.min(permit.num_permits())),
            _ => None,
        };
        Reserved { permit }
    }

    /// Ajoute une autre réservation à celle-ci. Les deux doivent venir de la même réserve.
    pub fn merge(&mut self, other: Reserved) {
        match (self.permit.as_mut(), other.permit) {
            // Deux réserves différentes ne se fusionnent pas (tokio paniquerait) : une erreur de
            // programmation, vue par les tests.
            (Some(mine), Some(theirs)) => {
                debug_assert!(Arc::ptr_eq(mine.semaphore(), theirs.semaphore()), "réservations de deux réserves");
                mine.merge(theirs)
            }
            (None, theirs) => self.permit = theirs,
            (Some(_), None) => {}
        }
    }
}

impl Budget {
    pub fn new(capacity: usize) -> Self {
        Self::with_floor(capacity, 0)
    }

    /// Réserve dont les envois en gros laissent toujours `floor` octets libres.
    pub fn with_floor(capacity: usize, floor: usize) -> Self {
        let capacity = capacity.min(Semaphore::MAX_PERMITS);
        Self { semaphore: Arc::new(Semaphore::new(capacity)), capacity, floor: floor.min(capacity) }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Plus grosse demande qu'un envoi de cette sorte peut jamais obtenir.
    pub fn ceiling(&self, class: Class) -> usize {
        match class {
            Class::Public => self.capacity,
            Class::Bulk => self.capacity - self.floor,
        }
    }

    /// Octets réservés en ce moment.
    pub fn used(&self) -> usize {
        self.capacity.saturating_sub(self.semaphore.available_permits())
    }

    /// Réserve sans attendre ; None si la place manque. Zéro octet ne réserve rien.
    pub fn try_reserve(&self, bytes: usize) -> Option<Reserved> {
        self.try_reserve_for(bytes, Class::Public)
    }

    /// Réserve sans attendre pour un envoi de cette sorte. Le plancher des envois en gros est
    /// approché : deux demandes simultanées peuvent l'entamer de leur taille, jamais au-delà.
    pub fn try_reserve_for(&self, bytes: usize, class: Class) -> Option<Reserved> {
        if bytes == 0 {
            return Some(Reserved::default());
        }
        let count = u32::try_from(bytes).ok().filter(|n| *n as usize <= self.ceiling(class))?;
        if class == Class::Bulk && self.semaphore.available_permits() < bytes + self.floor {
            return None;
        }
        self.semaphore.clone().try_acquire_many_owned(count).ok().map(|permit| Reserved { permit: Some(permit) })
    }
}

static BUDGET: OnceLock<Budget> = OnceLock::new();
static UNPACK: OnceLock<Budget> = OnceLock::new();
static QUEUE: OnceLock<Budget> = OnceLock::new();

/// Fixe les tailles au démarrage du serveur ; sans effet si elles sont déjà fixées (tests). Le
/// budget d'admission comprend la part de décompression.
pub fn configure(budget_bytes: usize, queue_bytes: usize) {
    let budget_bytes = budget_bytes.max(MIN_BUDGET);
    let set = BUDGET.set(Budget::with_floor(budget_bytes - UNPACK_BYTES, BULK_FLOOR)).is_ok()
        & UNPACK.set(Budget::new(UNPACK_BYTES)).is_ok()
        & QUEUE.set(Budget::new(queue_bytes)).is_ok();
    if !set {
        tracing::warn!("réserves d'admission déjà en place : réglage ignoré");
    }
}

/// Budget d'admission des corps reçus, part de décompression non comprise.
pub fn budget() -> &'static Budget {
    BUDGET.get_or_init(|| Budget::with_floor(DEFAULT_BUDGET - UNPACK_BYTES, BULK_FLOOR))
}

/// Part de décompression des enregistrements.
pub fn unpack() -> &'static Budget {
    UNPACK.get_or_init(|| Budget::new(UNPACK_BYTES))
}

/// Place de la file d'écriture.
pub fn queue() -> &'static Budget {
    QUEUE.get_or_init(|| Budget::new(DEFAULT_QUEUE))
}

/// Octets admis (corps et texte décompressé) et capacité du budget d'admission entier.
pub fn admitted() -> (usize, usize) {
    (budget().used() + unpack().used(), budget().capacity() + unpack().capacity())
}

/// Octets en vol : corps admis, texte décompressé, événements en file ou en cours d'écriture.
pub fn bytes_in_flight() -> usize {
    admitted().0 + queue().used()
}

/// Réponse à un envoi refusé faute de place : 503, réessayer dans quelques secondes.
pub fn full() -> AppError {
    AppError::Unavailable {
        message: "Serveur momentanément saturé : réessayez dans quelques secondes.".into(),
        retry_after: RETRY_AFTER_SECONDS,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reservations_are_returned_on_drop() {
        let budget = Budget::new(100);
        let a = budget.try_reserve(60).unwrap();
        assert_eq!((budget.used(), a.bytes()), (60, 60));
        assert!(budget.try_reserve(50).is_none(), "plein");
        assert!(budget.try_reserve(101).is_none(), "jamais plus que la capacité");
        let b = budget.try_reserve(40).unwrap();
        assert_eq!(budget.used(), 100);
        drop(a);
        assert_eq!(budget.used(), 40);
        drop(b);
        assert_eq!(budget.used(), 0);
        assert_eq!(budget.try_reserve(0).unwrap().bytes(), 0, "zéro octet ne réserve rien");
    }

    #[test]
    fn a_ceiling_shrinks_to_the_real_size_and_reservations_merge() {
        let budget = Budget::new(100);
        let mut ceiling = budget.try_reserve(80).unwrap();
        ceiling.shrink_to(30);
        assert_eq!((ceiling.bytes(), budget.used()), (30, 30));
        ceiling.shrink_to(50);
        assert_eq!(ceiling.bytes(), 30, "rien n'est ajouté");
        let more = budget.try_reserve(20).unwrap();
        ceiling.merge(more);
        assert_eq!((ceiling.bytes(), budget.used()), (50, 50));
        let mut empty = Reserved::default();
        empty.merge(budget.try_reserve(10).unwrap());
        assert_eq!(empty.bytes(), 10);
        let part = ceiling.split(15);
        assert_eq!((part.bytes(), ceiling.bytes(), budget.used()), (15, 35, 60), "détachée, toujours comptée");
        drop(part);
        assert_eq!(budget.used(), 45);
        assert_eq!(ceiling.split(1000).bytes(), 35, "au plus ce qu'elle tient");
        drop((ceiling, empty));
        assert_eq!(budget.used(), 0);
    }

    #[test]
    fn bulk_senders_leave_the_floor_to_public_ones() {
        let budget = Budget::with_floor(100, 30);
        assert_eq!((budget.ceiling(Class::Public), budget.ceiling(Class::Bulk)), (100, 70));
        assert!(budget.try_reserve_for(71, Class::Bulk).is_none(), "jamais plus que capacité moins plancher");
        let bulk = budget.try_reserve_for(60, Class::Bulk).unwrap();
        assert!(budget.try_reserve_for(20, Class::Bulk).is_none(), "le plancher serait entamé");
        let public = budget.try_reserve_for(35, Class::Public).unwrap();
        assert_eq!(budget.used(), 95, "le public prend le plancher");
        drop((bulk, public));
        assert_eq!(budget.used(), 0);
    }
}
