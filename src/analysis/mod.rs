//! Calculs d'analyse produit, indépendants de la base.
//!
//! `funnel` et `walk` reçoivent les événements session par session, dans l'ordre chronologique. `insight`
//! décrit les autres analyses, que `store::pg::trends` calcule en SQL ; `interval` et `period` en posent le temps,
//! `formula` les calculs entre séries, et `pattern` les motifs de ses conditions. `board` décrit un tableau de bord,
//! `cohort` les règles d'une cohorte.

pub mod bins;
pub mod board;
pub mod cohort;
pub mod contrast;
pub mod formula;
pub mod funnel;
pub mod insight;
pub mod interval;
pub mod journey;
pub mod paths;
pub mod pattern;
pub mod period;
pub mod point;
pub mod retention;
pub mod spread;
pub mod steps;
pub mod walk;
