//! The boundary between Cairn's domain and whatever model is doing the thinking.
//!
//! `cairn-core` knows nothing about Apple Intelligence, HTTP providers or any other
//! backend. It describes what it needs from a model and lets the host crate supply
//! one. That keeps the domain testable without a model and keeps the door open for
//! a second backend later without touching a line of domain code.

use serde::{Deserialize, Serialize};

/// An atom proposed by a model, before Cairn has reviewed and stored it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtractedAtom {
    pub text: String,
    pub kind: String,
    pub confidence: f64,
    pub sensitivity: String,
}

/// A persona document plus the atoms the model says it used.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SynthesisedPersona {
    pub document: String,
    #[serde(default)]
    pub cited_atom_ids: Vec<String>,
}

/// What Cairn needs from a language model.
pub trait ModelEngine: Send + Sync {
    /// Whether the backend is usable at all.
    fn available(&self) -> Result<(), String>;

    /// A human-readable description of the backend, for the UI.
    fn describe(&self) -> String;

    /// Extracts atoms from a chunk of source text.
    fn extract(&self, instructions: &str, source: &str) -> Result<Vec<ExtractedAtom>, String>;

    /// Synthesises a persona document from a JSON dump of atoms.
    fn synthesise(&self, instructions: &str, atoms_json: &str) -> Result<SynthesisedPersona, String>;

    /// Embeds text for semantic retrieval. Returns `None` if the backend has no
    /// embedding facility, in which case Cairn falls back to lexical search.
    fn embed(&self, text: &str) -> Result<Vec<f32>, String>;

    /// Generates a chat answer.
    fn respond(&self, instructions: &str, context: &str, user: &str) -> Result<String, String>;
}
