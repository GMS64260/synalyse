//! Accès PostgreSQL aux données qui restent dans PostgreSQL à tous les paliers : personnes,
//! identifiants distincts et surcharges (architecture § 3.3), groupes et cohortes.

pub mod cohorts;
pub mod erasures;
pub mod groups;
pub mod merges;
pub mod persons;
