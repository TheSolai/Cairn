//! Cairn core — a private, portable memory that lives on your own machine.
//!
//! The types implement the AI Memory Portability Standard v0.1, so an export from
//! Cairn can be imported by other tools rather than being locked in a private format.

pub mod crypto;
pub mod engine;
pub mod export;
pub mod ingest;
pub mod model;
pub mod persona;
pub mod retrieve;
pub mod store;

pub use crypto::{KeyMaterial, RecoveryPhrase};
pub use engine::{ExtractedAtom, ModelEngine, SynthesisedPersona};
pub use model::{
    now_rfc3339, new_id, Artifact, ArtifactKind, Atom, AtomKind, AuditEntry, ChatMessage,
    Derivation, ExportTier, Pattern, Provenance, Sensitivity, Subject,
};
pub use persona::{build_persona, PersonaDocument};
pub use retrieve::{build_context, extract_citations, search, Hit, RetrievalBudget};
pub use store::{default_paths, Vault, VaultError, VaultPaths};
