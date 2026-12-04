//! The Apple Intelligence backend, expressed as a `ModelEngine`.
//!
//! This is the only place in Cairn that knows the model is Apple's. Everything above
//! it — the vault, retrieval, persona synthesis, the MCP server — talks to the
//! `ModelEngine` trait, so swapping the backend would not touch a line of domain
//! code.

use cairn_core::engine::{ExtractedAtom, ModelEngine, SynthesisedPersona};

use crate as bridge;

/// An on-device Apple Intelligence engine.
pub struct AppleEngine;

impl AppleEngine {
    pub fn new() -> Self {
        Self
    }
}

impl Default for AppleEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelEngine for AppleEngine {
    fn available(&self) -> Result<(), String> {
        match bridge::probe() {
            bridge::Availability::Available => Ok(()),
            bridge::Availability::Unavailable(reason) => Err(format!(
                "Apple Intelligence is not available on this Mac ({reason}). \
                 Turn it on in System Settings › Apple Intelligence & Siri."
            )),
        }
    }

    fn describe(&self) -> String {
        match bridge::probe() {
            bridge::Availability::Available => {
                "Apple Intelligence · on-device · never leaves this Mac".to_string()
            }
            bridge::Availability::Unavailable(reason) => {
                format!("Apple Intelligence unavailable ({reason})")
            }
        }
    }

    fn extract(&self, instructions: &str, source: &str) -> Result<Vec<ExtractedAtom>, String> {
        let result = bridge::extract(instructions, source).map_err(|e| e.to_string())?;
        Ok(result
            .atoms
            .into_iter()
            .map(|a| ExtractedAtom {
                text: a.text,
                kind: a.kind,
                confidence: a.confidence,
                sensitivity: a.sensitivity,
            })
            .collect())
    }

    fn synthesise(&self, instructions: &str, atoms_json: &str) -> Result<SynthesisedPersona, String> {
        let persona = bridge::persona(instructions, atoms_json).map_err(|e| e.to_string())?;
        Ok(SynthesisedPersona {
            document: persona.document,
            cited_atom_ids: persona.cited_atom_ids,
        })
    }

    fn embed(&self, text: &str) -> Result<Vec<f32>, String> {
        bridge::embed(text).map_err(|e| e.to_string())
    }

    fn respond(&self, instructions: &str, context: &str, user: &str) -> Result<String, String> {
        bridge::chat(instructions, context, user).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// This test only runs where Apple Intelligence is switched on. It is the
    /// end-to-end proof that the Rust side can drive the on-device model.
    #[test]
    fn on_device_model_is_reachable_and_typed() {
        let engine = AppleEngine::new();
        if engine.available().is_err() {
            eprintln!("SKIP: Apple Intelligence is not available on this machine");
            return;
        }

        let atoms = engine
            .extract(
                "Extract atomic facts about the subject.",
                "Annemarie prefers async written feedback. She decides best in the morning.",
            )
            .expect("extraction should succeed");
        assert!(!atoms.is_empty());
        assert!(atoms.iter().all(|a| !a.text.trim().is_empty()));
        assert!(atoms.iter().all(|a| (0.0..=1.0).contains(&a.confidence)));

        let embedding = engine.embed("a short sentence").expect("embedding should work");
        assert!(embedding.len() > 0);

        let answer = engine
            .respond("You are terse.", "", "Say hello in three words.")
            .expect("chat should succeed");
        assert!(!answer.trim().is_empty());
    }
}
