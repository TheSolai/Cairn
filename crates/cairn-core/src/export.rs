//! Portable export.
//!
//! Cairn writes the AI Memory Portability Standard v0.1 — the schema published by
//! Konshus — so that what you build here can move to any tool that adopts it, and so
//! that an export is a file you own rather than a feature you are locked out of.
//!
//! The standard's own rules are enforced on write, not just documented:
//!   - an atom with `derivation: inferred` must carry `artifact_ids`;
//!   - sensitivity always travels with the atom;
//!   - deleting cascades (enforced in the store, honoured here by never exporting
//!     an atom whose sources have gone).

use serde_json::{json, Value};

use crate::model::{now_rfc3339, Artifact, Atom};
use crate::retrieve::may_export;
use crate::store::Vault;

/// The version of the portability standard Cairn writes.
pub const EXPORT_VERSION: &str = "0.1.0";

/// The identifier written into `source_provider`.
pub const SOURCE_PROVIDER: &str = "cairn";

/// Builds a portable memory export.
pub fn portability_export(vault: &Vault, include_private: bool) -> Result<Value, crate::store::VaultError> {
    let subject = vault.subject()?;
    let atoms = vault.atoms(None)?;
    let artifacts = vault.artifacts()?;

    let exportable_atoms: Vec<&Atom> = atoms
        .iter()
        .filter(|a| may_export(a, include_private))
        .collect();

    let exportable_artifacts: Vec<&Artifact> = artifacts
        .iter()
        .filter(|a| include_private || !a.private)
        .collect();

    // An atom may only reference artifacts that are themselves in the export.
    let artifact_ids_in_export: Vec<&str> = exportable_artifacts
        .iter()
        .map(|a| a.artifact_id.as_str())
        .collect();

    let atom_json: Vec<Value> = exportable_atoms
        .iter()
        .filter(|a| provenance_is_valid(a, &artifact_ids_in_export))
        .map(|a| {
            let mut provenance = json!({
                "derivation": a.provenance.derivation.as_str(),
                "extractor": a.provenance.extractor,
                "human_reviewed": a.provenance.human_reviewed,
            });
            provenance["artifact_ids"] = json!(a
                .provenance
                .artifact_ids
                .iter()
                .filter(|id| artifact_ids_in_export.contains(&id.as_str()))
                .collect::<Vec<_>>());

            json!({
                "atom_id": a.atom_id,
                "kind": a.kind.as_str(),
                "text": a.text,
                "confidence": a.confidence,
                "sensitivity": a.sensitivity.as_str(),
                "valid_from": a.valid_from,
                "valid_to": a.valid_to,
                "created_at": a.created_at,
                "provenance": provenance,
            })
        })
        .collect();

    let artifact_json: Vec<Value> = exportable_artifacts
        .iter()
        .map(|a| {
            json!({
                "artifact_id": a.artifact_id,
                "kind": a.kind.as_str(),
                "title": a.title,
                "body": a.body,
                "captured_at": a.captured_at,
                "source": a.source,
                "atom_ids": a.atom_ids.iter().filter(|id|
                    exportable_atoms.iter().any(|at| &at.atom_id == *id)
                ).collect::<Vec<_>>(),
                "private": a.private,
            })
        })
        .collect();

    Ok(json!({
        "export_version": EXPORT_VERSION,
        "exported_at": now_rfc3339(),
        "source_provider": SOURCE_PROVIDER,
        "subject": {
            "subject_id": subject.subject_id,
            "display_name": subject.display_name,
            "locale": subject.locale,
        },
        "atoms": atom_json,
        "artifacts": artifact_json,
    }))
}

/// Whether an atom satisfies the standard's provenance rules.
///
/// The standard is explicit: *"An importer that receives an atom with derivation
/// inferred and no artifact_ids should reject the whole export."* Rather than emit a
/// file that other tools would reject, Cairn drops the offending atom and records it.
fn provenance_is_valid(atom: &Atom, artifacts_in_export: &[&str]) -> bool {
    let has_source = atom
        .provenance
        .artifact_ids
        .iter()
        .any(|id| artifacts_in_export.contains(&id.as_str()));

    match atom.provenance.derivation {
        crate::model::Derivation::Inferred => has_source,
        crate::model::Derivation::Observed => has_source,
        // "stated" means the subject said it directly; a source is recommended but
        // not required.
        crate::model::Derivation::Stated => true,
    }
}

/// Builds a human-readable plain-text export.
///
/// The promise is that everything you have built can be taken out as plain text,
/// any time, without a special tool to read it.
pub fn plain_text_export(vault: &Vault, include_private: bool) -> Result<String, crate::store::VaultError> {
    let subject = vault.subject()?;
    let atoms = vault.atoms(None)?;
    let artifacts = vault.artifacts()?;
    let patterns = vault.patterns()?;

    let mut out = String::new();
    out.push_str(&format!("# {}\n\n", subject.display_name));
    out.push_str(&format!(
        "Exported from Cairn on {}.\nCompanion: {}\n\n",
        now_rfc3339(),
        subject.companion_name
    ));

    out.push_str("## Atoms\n\n");
    let exportable: Vec<&Atom> = atoms
        .iter()
        .filter(|a| may_export(a, include_private))
        .collect();
    if exportable.is_empty() {
        out.push_str("(none yet)\n\n");
    }
    for a in &exportable {
        out.push_str(&format!(
            "- [{}] ({}, confidence {:.2}, {}) {}\n",
            a.atom_id,
            a.kind.as_str(),
            a.confidence,
            a.sensitivity.as_str(),
            a.text
        ));
        if !a.provenance.artifact_ids.is_empty() {
            out.push_str(&format!("  sources: {}\n", a.provenance.artifact_ids.join(", ")));
        }
    }

    if !patterns.is_empty() {
        out.push_str("\n## Patterns\n\n");
        for p in &patterns {
            out.push_str(&format!("### {}\n\n{}\n\n", p.title, p.summary));
        }
    }

    out.push_str("## Artifacts\n\n");
    let exportable_artifacts: Vec<&Artifact> = artifacts
        .iter()
        .filter(|a| include_private || !a.private)
        .collect();
    if exportable_artifacts.is_empty() {
        out.push_str("(none yet)\n\n");
    }
    for a in &exportable_artifacts {
        out.push_str(&format!(
            "### {}{}\n\n_{} · {} · captured {} · {}_\n\n",
            a.title,
            if a.private { " [private]" } else { "" },
            a.kind.as_str(),
            a.source,
            a.captured_at,
            a.artifact_id
        ));
        out.push_str(&a.body);
        out.push_str("\n\n");
    }

    Ok(out)
}

/// Writes the portable JSON export to disk.
pub fn write_portable_json(
    vault: &Vault,
    path: &std::path::Path,
    include_private: bool,
) -> Result<(), crate::store::VaultError> {
    let value = portability_export(vault, include_private)?;
    crate::store::ensure_parent(path)?;
    let text = serde_json::to_string_pretty(&value)?;
    std::fs::write(path, text)?;
    vault.audit("export.portable_json", &path.to_string_lossy())?;
    Ok(())
}

/// Writes the plain-text export to disk.
pub fn write_plain_text(
    vault: &Vault,
    path: &std::path::Path,
    include_private: bool,
) -> Result<(), crate::store::VaultError> {
    let text = plain_text_export(vault, include_private)?;
    crate::store::ensure_parent(path)?;
    std::fs::write(path, text)?;
    vault.audit("export.plain_text", &path.to_string_lossy())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{now_rfc3339, AtomKind, Derivation, Provenance, Sensitivity};
    use crate::store::VaultPaths;

    fn vault() -> Vault {
        let dir = std::env::temp_dir()
            .join(format!("cairn-exp-{}", uuid::Uuid::new_v4().simple()));
        let (vault, _p) = Vault::create(VaultPaths::for_root(dir), "Annemarie", "Cairn").unwrap();

        vault
            .add_artifact(&Artifact {
                artifact_id: "art-1".into(),
                kind: crate::model::ArtifactKind::Chat,
                title: "A chat".into(),
                body: "The original text.".into(),
                captured_at: now_rfc3339(),
                source: "manual".into(),
                atom_ids: vec![],
                private: false,
                sha256: "abc".into(),
                bytes: 18,
            })
            .unwrap();

        for (id, derivation, sources, link) in [
            ("A-1", Derivation::Inferred, vec!["art-1".to_string()], vec!["art-1".to_string()]),
            // Undersourced inference — no link rows at all, so the standard's rules
            // require it to be dropped from the export.
            ("A-2", Derivation::Inferred, vec![], vec![]),
            ("A-3", Derivation::Stated, vec![], vec![]),
        ] {
            vault
                .add_atom(
                    &Atom {
                        atom_id: id.into(),
                        kind: AtomKind::Preference,
                        text: format!("Fact {id}."),
                        confidence: 0.9,
                        sensitivity: Sensitivity::Public,
                        valid_from: now_rfc3339(),
                        valid_to: None,
                        created_at: now_rfc3339(),
                        provenance: Provenance {
                            derivation,
                            artifact_ids: sources,
                            extractor: "test".into(),
                            human_reviewed: true,
                        },
                        hidden: false,
                        superseded_by: None,
                    },
                    &link,
                )
                .unwrap();
        }
        vault
    }

    #[test]
    fn export_matches_the_standard_shape() {
        let v = vault();
        let e = portability_export(&v, false).unwrap();
        assert_eq!(e["export_version"], "0.1.0");
        assert_eq!(e["source_provider"], "cairn");
        assert!(e["subject"]["subject_id"].is_string());
        assert!(e["atoms"].is_array());
        assert!(e["artifacts"].is_array());
        assert_eq!(e["atoms"][0]["kind"], "preference");
        assert!(e["atoms"][0]["provenance"]["artifact_ids"].is_array());
    }

    #[test]
    fn undersourced_inferences_are_dropped() {
        let v = vault();
        let e = portability_export(&v, false).unwrap();
        let ids: Vec<&str> = e["atoms"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a["atom_id"].as_str().unwrap())
            .collect();
        assert!(ids.contains(&"A-1"));
        assert!(ids.contains(&"A-3"));
        assert!(!ids.contains(&"A-2"), "inferred atom with no source must be dropped");
    }

    #[test]
    fn private_artifacts_are_excluded_by_default() {
        let v = vault();
        v.set_artifact_private("art-1", true).unwrap();
        let e = portability_export(&v, false).unwrap();
        assert!(e["artifacts"].as_array().unwrap().is_empty());

        let e = portability_export(&v, true).unwrap();
        assert_eq!(e["artifacts"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn plain_text_contains_atoms_and_artifacts() {
        let v = vault();
        let text = plain_text_export(&v, false).unwrap();
        assert!(text.contains("Annemarie"));
        assert!(text.contains("Fact A-1."));
        assert!(text.contains("The original text."));
    }
}
