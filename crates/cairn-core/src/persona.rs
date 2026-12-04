//! Persona exports — the four trust levels.
//!
//! Each tier is a different *audience*, not a different length. A Whisper is what
//! you hand a chatbot so it stops treating you as a stranger. A Crisis Handoff is
//! what a doctor reads when you cannot speak for yourself.

use crate::engine::{ModelEngine, SynthesisedPersona};
use crate::model::{now_rfc3339, Atom, ExportTier};
use crate::retrieve::{may_export, persona_candidates};
use crate::store::Vault;

/// The result of building a persona export.
#[derive(Debug, Clone)]
pub struct PersonaDocument {
    pub tier: ExportTier,
    pub document: String,
    /// The atoms the export actually leaned on.
    pub cited_atom_ids: Vec<String>,
    /// Every atom considered when building it.
    pub considered: usize,
    /// True when the model was unavailable and a deterministic document was built.
    pub fallback: bool,
}

/// The maximum number of atoms each tier draws on.
fn tier_atom_budget(tier: ExportTier) -> usize {
    match tier {
        ExportTier::Whisper => 40,
        ExportTier::Briefing => 120,
        ExportTier::FullMirror => 10_000,
        ExportTier::CrisisHandoff => 60,
    }
}

/// The instruction given to the model for each tier.
fn tier_instructions(tier: ExportTier, companion: &str, display_name: &str) -> String {
    match tier {
        ExportTier::Whisper => format!(
            "You are writing a Whisper for {companion}: a short personal briefing about {display_name}, \
             to be handed to an AI assistant at the start of a conversation.\n\n\
             Rules:\n\
             - About 300 words. Hard limit 350.\n\
             - Plain prose, second person or third person, no headings, no lists, no preamble.\n\
             - Cover: how this person thinks, what they care about, who matters to them, \
               how they want to be spoken to, what they are working on right now.\n\
             - Use only the facts supplied. Never invent, never speculate, never flatter.\n\
             - If a fact is uncertain in the source, leave it out."
        ),
        ExportTier::Briefing => format!(
            "You are writing a Briefing for {companion}: a deep-context briefing about {display_name}, \
             for an AI assistant about to do serious work with this person.\n\n\
             Rules:\n\
             - One to two pages.\n\
             - Use short sections with plain headings: who they are, how they decide, \
               what they are working on, the people around them, how they communicate, \
               what they have already decided, what is still open.\n\
             - Use only the facts supplied. Never invent, never speculate.\n\
             - Keep the voice plain and specific. No advice, no encouragement."
        ),
        ExportTier::FullMirror => format!(
            "You are writing a Full Mirror for {companion}: a complete behavioural model of \
             {display_name}, for a tool that has been given complete trust.\n\n\
             Rules:\n\
             - As long as the facts require, but no padding.\n\
             - Cover everything: facts, preferences, relationships, beliefs, goals, skills, \
               how they decide, how they communicate, what they value, what they avoid, \
               how they have changed.\n\
             - Use only the facts supplied. Never invent, never speculate.\n\
             - Organise with clear headings so it can be read in pieces."
        ),
        ExportTier::CrisisHandoff => format!(
            "You are writing a Crisis Handoff for {companion}: a document for a doctor, therapist, \
             lawyer or executor dealing with {display_name} when they cannot speak for themselves.\n\n\
             Rules:\n\
             - One page maximum.\n\
             - Facts only: medical conditions, allergies, medications, diagnoses, legal names, \
               emergency contacts, advance directives, known risks, ongoing legal or financial matters.\n\
             - Use only the facts supplied. Never invent a condition, a medication or a contact. \
               Omit rather than guess.\n\
             - Terse, factual, structured. No reassurance, no commentary."
        ),
    }
}

/// Builds a persona export at the given tier.
pub fn build_persona(
    engine: &dyn ModelEngine,
    vault: &Vault,
    tier: ExportTier,
    include_private: bool,
) -> Result<PersonaDocument, crate::store::VaultError> {
    let subject = vault.subject()?;
    let candidates: Vec<Atom> = persona_candidates(vault)?
        .into_iter()
        .filter(|a| may_export(a, include_private))
        .take(tier_atom_budget(tier))
        .collect();

    let considered = candidates.len();

    // With nothing to draw on, do not ask the model to write a persona. It would
    // produce a confident document out of nothing, which is the one thing a memory
    // tool must never do.
    if candidates.is_empty() {
        return Ok(PersonaDocument {
            tier,
            document: format!(
                "There is nothing in this vault to build a {} from yet.\n\n\
                 Import a source — a chat export, a document, a journal — and Cairn will \
                 distil it into memories you can turn into a persona.",
                tier.title()
            ),
            cited_atom_ids: Vec::new(),
            considered: 0,
            fallback: false,
        });
    }

    // The atom dump handed to the model. Deliberately plain: id, kind, text.
    let dump = serde_json::json!({
        "subject": subject.display_name,
        "companion": subject.companion_name,
        "atoms": candidates
            .iter()
            .map(|a| serde_json::json!({
                "id": a.atom_id,
                "kind": a.kind.as_str(),
                "text": a.text,
            }))
            .collect::<Vec<_>>(),
    })
    .to_string();

    let instructions = tier_instructions(tier, &subject.companion_name, &subject.display_name);

    match engine.synthesise(&instructions, &dump) {
        Ok(SynthesisedPersona {
            document,
            cited_atom_ids,
        }) if !document.trim().is_empty() => {
            // Only credit citations that point at atoms we actually supplied.
            let valid: Vec<String> = cited_atom_ids
                .into_iter()
                .filter(|id| candidates.iter().any(|a| &a.atom_id == id))
                .collect();
            Ok(PersonaDocument {
                tier,
                document,
                cited_atom_ids: valid,
                considered,
                fallback: false,
            })
        }
        _ => Ok(PersonaDocument {
            tier,
            document: fallback_document(tier, &subject.display_name, &subject.companion_name, &candidates),
            cited_atom_ids: candidates.iter().map(|a| a.atom_id.clone()).collect(),
            considered,
            fallback: true,
        }),
    }
}

/// A deterministic persona, built without a model.
///
/// Used when the model is unavailable. It is plainer than a model-written persona,
/// but it is never wrong, which matters more in a document a doctor might read.
pub fn fallback_document(
    tier: ExportTier,
    display_name: &str,
    companion: &str,
    atoms: &[Atom],
) -> String {
    let grouped = |kind: crate::model::AtomKind| -> Vec<&Atom> {
        atoms.iter().filter(|a| a.kind == kind).collect()
    };

    let mut out = String::new();
    match tier {
        ExportTier::Whisper => {
            out.push_str(&format!("About {display_name}.\n\n"));
            let prefs = grouped(crate::model::AtomKind::Preference);
            if !prefs.is_empty() {
                out.push_str("How they like to be spoken to:\n");
                for a in prefs.iter().take(10) {
                    out.push_str(&format!("- {}\n", a.text));
                }
                out.push('\n');
            }
            let rels = grouped(crate::model::AtomKind::Relationship);
            if !rels.is_empty() {
                out.push_str("Who matters to them:\n");
                for a in rels.iter().take(8) {
                    out.push_str(&format!("- {}\n", a.text));
                }
                out.push('\n');
            }
            let goals = grouped(crate::model::AtomKind::Goal);
            if !goals.is_empty() {
                out.push_str("What they are working on:\n");
                for a in goals.iter().take(8) {
                    out.push_str(&format!("- {}\n", a.text));
                }
            }
            out.push_str(&format!(
                "\n(Curated by {companion} from {} confirmed memories.)",
                atoms.len()
            ));
        }
        ExportTier::Briefing | ExportTier::FullMirror => {
            out.push_str(&format!("# {display_name}\n\n"));
            for (label, kind) in [
                ("Facts", crate::model::AtomKind::Fact),
                ("Preferences", crate::model::AtomKind::Preference),
                ("Relationships", crate::model::AtomKind::Relationship),
                ("Beliefs", crate::model::AtomKind::Belief),
                ("Goals", crate::model::AtomKind::Goal),
                ("Skills", crate::model::AtomKind::Skill),
            ] {
                let items = grouped(kind);
                if items.is_empty() {
                    continue;
                }
                out.push_str(&format!("## {label}\n\n"));
                for a in items {
                    out.push_str(&format!("- {}\n", a.text));
                }
                out.push('\n');
            }
            out.push_str(&format!(
                "_Curated by {companion} on {} from {} confirmed memories._",
                now_rfc3339(),
                atoms.len()
            ));
        }
        ExportTier::CrisisHandoff => {
            out.push_str(&format!("# Crisis handoff — {display_name}\n\n"));
            let mut any = false;
            for kind in [
                crate::model::AtomKind::Fact,
                crate::model::AtomKind::Relationship,
                crate::model::AtomKind::Skill,
            ] {
                let items: Vec<&Atom> = atoms
                    .iter()
                    .filter(|a| {
                        a.kind == kind
                            && (a.sensitivity.is_private()
                                || a.sensitivity == crate::model::Sensitivity::Medical
                                || a.sensitivity == crate::model::Sensitivity::Legal
                                || a.sensitivity == crate::model::Sensitivity::Financial)
                    })
                    .collect();
                if items.is_empty() {
                    continue;
                }
                any = true;
                out.push_str(&format!("- {}\n", items[0].text));
            }
            if !any {
                out.push_str(
                    "No medical, legal or financial facts have been recorded. Nothing here \
                     should be relied upon in an emergency.\n",
                );
            }
            out.push_str(&format!("\n_Prepared by {companion} on {}._", now_rfc3339()));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{now_rfc3339, Derivation, Provenance, Sensitivity};
    use crate::store::VaultPaths;

    struct NoModel;
    impl ModelEngine for NoModel {
        fn available(&self) -> Result<(), String> {
            Err("no model".into())
        }
        fn describe(&self) -> String {
            "none".into()
        }
        fn extract(&self, _: &str, _: &str) -> Result<Vec<crate::engine::ExtractedAtom>, String> {
            Err("no model".into())
        }
        fn synthesise(&self, _: &str, _: &str) -> Result<SynthesisedPersona, String> {
            Err("no model".into())
        }
        fn embed(&self, _: &str) -> Result<Vec<f32>, String> {
            Err("no model".into())
        }
        fn respond(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
            Err("no model".into())
        }
    }

    fn vault() -> Vault {
        let dir = std::env::temp_dir()
            .join(format!("cairn-pers-{}", uuid::Uuid::new_v4().simple()));
        let (vault, _p) = Vault::create(VaultPaths::for_root(dir), "Annemarie", "Cairn").unwrap();
        for (id, text, kind, sens) in [
            ("A-1", "Prefers direct, unhedged feedback.", crate::model::AtomKind::Preference, Sensitivity::Public),
            ("A-2", "Co-founder with R. Kim.", crate::model::AtomKind::Relationship, Sensitivity::Public),
            ("A-3", "Type 1 diabetes.", crate::model::AtomKind::Fact, Sensitivity::Medical),
        ] {
            vault
                .add_atom(
                    &Atom {
                        atom_id: id.into(),
                        kind,
                        text: text.into(),
                        confidence: 0.9,
                        sensitivity: sens,
                        valid_from: now_rfc3339(),
                        valid_to: None,
                        created_at: now_rfc3339(),
                        provenance: Provenance {
                            derivation: Derivation::Inferred,
                            artifact_ids: vec![],
                            extractor: "test".into(),
                            human_reviewed: true,
                        },
                        hidden: false,
                        superseded_by: None,
                    },
                    &[],
                )
                .unwrap();
        }
        vault
    }

    #[test]
    fn falls_back_when_no_model_is_available() {
        let v = vault();
        let doc = build_persona(&NoModel, &v, ExportTier::Whisper, false).unwrap();
        assert!(doc.fallback);
        assert!(doc.document.contains("Annemarie"));
        assert!(doc.document.contains("unhedged"));
    }

    #[test]
    fn private_atoms_are_excluded_unless_requested() {
        let v = vault();
        let doc = build_persona(&NoModel, &v, ExportTier::CrisisHandoff, false).unwrap();
        assert!(!doc.document.contains("diabetes"));

        let doc = build_persona(&NoModel, &v, ExportTier::CrisisHandoff, true).unwrap();
        assert!(doc.document.contains("diabetes"));
    }

    #[test]
    fn each_tier_produces_a_distinct_document() {
        let v = vault();
        let whisper = build_persona(&NoModel, &v, ExportTier::Whisper, false).unwrap();
        let briefing = build_persona(&NoModel, &v, ExportTier::Briefing, false).unwrap();
        let mirror = build_persona(&NoModel, &v, ExportTier::FullMirror, false).unwrap();
        assert_ne!(whisper.document, briefing.document);
        assert_ne!(briefing.document, mirror.document);
        assert!(mirror.document.contains("## Preferences"));
    }
}
