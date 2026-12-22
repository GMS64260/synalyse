//! Calculs d'analyse produit, indépendants de la base.
//!
//! `funnel` et `paths` reçoivent les événements session par session, dans l'ordre chronologique. `insight`
//! décrit les autres analyses, que `store::pg::trends` calcule en SQL ; `interval` et `period` en posent le temps,
//! et `formula` les calculs entre séries.

pub mod formula;
pub mod funnel;
pub mod insight;
pub mod interval;
pub mod paths;
pub mod period;
