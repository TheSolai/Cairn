//! Retrieval: finding the small number of atoms that matter for the question in front
//! of you.
//!
//! This is the module that answers the objection raised in the one real community
//! thread on AI memory vaults: *"What happens if you continue to increase the amount
//! of text in storage? Could it become excessively large to be manageable within the
//! context?"* The answer is that the vault never enters the prompt. A selected,
//! budgeted, cited slice does.

use crate::model::{Atom, AtomKind, Sensitivity};
use crate::store::Vault;

/// A retrieved atom with the score that got it there.
#[derive(Debug, Clone)]
pub struct Hit {
    pub atom: Atom,
    pub score: f32,
    /// How it matched: `semantic`, `lexical`, or `both`.
    pub matched_by: &'static str,
}

/// How many atoms to consider, and the character budget for the context block.
#[derive(Debug, Clone, Copy)]
pub struct RetrievalBudget {
    pub max_atoms: usize,
    pub max_chars: usize,
}

impl Default for RetrievalBudget {
    fn default() -> Self {
        // Roughly 1,500 tokens of context — enough to be useful, small enough that
        // the on-device model still has room to think.
        Self {
            max_atoms: 24,
            max_chars: 6_000,
        }
    }
}

/// Searches the vault for atoms relevant to `query`.
///
/// Blends two signals: semantic similarity over sentence embeddings, and a lexical
/// match over the atom text. A semantic hit alone is not enough — an atom can be
/// topically similar but not about the thing asked — so lexical matches are given a
/// floor.
pub fn search(
    vault: &Vault,
    query: &str,
    query_embedding: Option<&[f32]>,
    limit: usize,
) -> Result<Vec<Hit>, crate::store::VaultError> {
    let atoms = vault.atoms(None)?;
    let query_lower = query.to_lowercase();
    let query_terms: Vec<&str> = query_lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() > 2)
        .collect();

    let embeddings = vault.embeddings()?;
    let mut scored: Vec<Hit> = Vec::new();

    for atom in atoms {
        if atom.hidden {
            continue;
        }

        // Lexical score: fraction of query terms present in the atom text.
        let text_lower = atom.text.to_lowercase();
        let mut term_hits = 0usize;
        for term in &query_terms {
            if text_lower.contains(term) {
                term_hits += 1;
            }
        }
        let lexical = if query_terms.is_empty() {
            0.0
        } else {
            term_hits as f32 / query_terms.len() as f32
        };

        // Semantic score: cosine similarity against the stored embedding.
        let mut semantic = 0.0f32;
        if let Some(q) = query_embedding {
            if let Some((_, vec)) = embeddings.iter().find(|(id, _)| *id == atom.atom_id) {
                semantic = cosine(q, vec);
                // Map cosine [-1, 1] onto [0, 1].
                semantic = ((semantic + 1.0) / 2.0).clamp(0.0, 1.0);
            }
        }

        if lexical == 0.0 && semantic < 0.5 {
            continue;
        }

        // Lexical evidence is a gate, not a competitor: if the words are there, the
        // atom is about the thing asked, whatever the embedding says.
        let score = if lexical > 0.0 {
            0.55 + 0.35 * lexical + 0.10 * semantic
        } else {
            semantic * 0.7
        };

        let matched_by = match (lexical > 0.0, semantic >= 0.5) {
            (true, true) => "both",
            (true, false) => "lexical",
            _ => "semantic",
        };

        // A retired or superseded fact is history, not current truth.
        let score = if atom.is_current() { score } else { score * 0.4 };

        scored.push(Hit {
            atom,
            score,
            matched_by,
        });
    }

    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    scored.truncate(limit);
    Ok(scored)
}

/// The atoms that should seed a persona export, ranked by usefulness.
///
/// Confidence matters more than recency here: a persona is only as good as the
/// weakest memory in it, so low-confidence atoms are excluded and the rest are
/// ordered so the strongest are always kept.
pub fn persona_candidates(vault: &Vault) -> Result<Vec<Atom>, crate::store::VaultError> {
    let mut atoms: Vec<Atom> = vault
        .atoms(None)?
        .into_iter()
        .filter(|a| !a.hidden && a.is_current() && a.confidence >= 0.5)
        .collect();

    // Relationships and preferences describe how a person is; facts describe the
    // world. For a short persona, the former earn their place first.
    let weight = |k: AtomKind| match k {
        AtomKind::Preference => 3.0,
        AtomKind::Relationship => 2.8,
        AtomKind::Goal => 2.6,
        AtomKind::Belief => 2.4,
        AtomKind::Skill => 2.0,
        AtomKind::Fact => 1.8,
    };
    atoms.sort_by(|a, b| {
        let wa = weight(a.kind) * a.confidence;
        let wb = weight(b.kind) * b.confidence;
        wb.partial_cmp(&wa).unwrap_or(std::cmp::Ordering::Equal)
    });
    Ok(atoms)
}

/// Builds the context block injected into the model's prompt.
///
/// Each atom carries its id so the model can cite it inline, which is what makes
/// per-reply provenance possible.
pub fn build_context(hits: &[Hit], budget: RetrievalBudget) -> (String, Vec<String>) {
    let mut used = Vec::new();
    let mut out = String::new();
    for hit in hits {
        let line = format!("[{}] {}\n", hit.atom.atom_id, hit.atom.text);
        if out.len() + line.len() > budget.max_chars {
            break;
        }
        out.push_str(&line);
        used.push(hit.atom.atom_id.clone());
    }
    // Never return an empty context: an over-long first atom is truncated rather
    // than dropped, because one relevant memory beats none.
    if out.is_empty() {
        if let Some(first) = hits.first() {
            let line = format!("[{}] {}\n", first.atom.atom_id, first.atom.text);
            let take = budget.max_chars.min(line.len());
            out.push_str(&line.chars().take(take).collect::<String>());
            used.push(first.atom.atom_id.clone());
        }
    }
    (out, used)
}

/// Extracts the atom ids the model cited, in order, without duplicates.
pub fn extract_citations(answer: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let bytes = answer.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some(close) = answer[i..].find(']') {
                let inner = &answer[i + 1..i + close];
                if inner.len() >= 3
                    && inner.starts_with('A')
                    && inner[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                {
                    if !out.iter().any(|x| x == inner) {
                        out.push(inner.to_string());
                    }
                }
                i += close + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Cosine similarity for two vectors.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let n = a.len().min(b.len());
    if n == 0 {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for i in 0..n {
        dot += a[i] * b[i];
        na += a[i] * a[i];
        nb += b[i] * b[i];
    }
    if na == 0.0 || nb == 0.0 {
        return 0.0;
    }
    dot / (na.sqrt() * nb.sqrt())
}

/// Whether an atom may appear in an export.
///
/// `include_regulated` controls the medical, financial and legal atoms. `private`
/// atoms are included either way: the owner is the one deciding who receives their
/// own persona, and "private" distinguishes personal facts from regulated ones.
pub fn may_export(atom: &Atom, include_regulated: bool) -> bool {
    if atom.hidden {
        return false;
    }
    if include_regulated {
        return true;
    }
    !atom.sensitivity.is_regulated()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{now_rfc3339, Derivation, Provenance};
    use crate::store::VaultPaths;

    fn vault_with_atoms() -> (Vault, std::path::PathBuf) {
        let dir = std::env::temp_dir()
            .join(format!("cairn-ret-{}", uuid::Uuid::new_v4().simple()));
        let paths = VaultPaths::for_root(dir.clone());
        let (vault, _phrase) = Vault::create(paths.clone(), "A", "B").unwrap();
        let mk = |id: &str, text: &str, kind: AtomKind, conf: f64| Atom {
            atom_id: id.into(),
            kind,
            text: text.into(),
            confidence: conf,
            sensitivity: Sensitivity::Public,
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
        };
        vault
            .add_atom(
                &mk("A-1", "Prefers async written feedback over live calls.", AtomKind::Preference, 0.9),
                &[],
            )
            .unwrap();
        vault
            .add_atom(
                &mk("A-2", "Daughter is allergic to walnuts.", AtomKind::Relationship, 0.95),
                &[],
            )
            .unwrap();
        vault
            .add_atom(
                &mk("A-3", "Low confidence guess about a project.", AtomKind::Fact, 0.3),
                &[],
            )
            .unwrap();
        vault
            .add_atom(
                &mk("A-4", "Walnuts are a household allergy.", AtomKind::Fact, 0.9),
                &[],
            )
            .unwrap();
        (vault, dir)
    }

    #[test]
    fn lexical_search_finds_the_right_atom() {
        let (vault, _dir) = vault_with_atoms();
        // "allergic" appears only in A-2 ("allergic to walnuts"); A-4 says
        // "allergy", which is a different word and must not match.
        let hits = search(&vault, "allergic", None, 5).unwrap();
        assert!(!hits.is_empty());
        assert_eq!(hits[0].atom.atom_id, "A-2");
    }

    #[test]
    fn hidden_atoms_are_never_retrieved() {
        let (vault, _dir) = vault_with_atoms();
        vault.hide_atom("A-2", true).unwrap();
        let hits = search(&vault, "walnuts", None, 5).unwrap();
        assert!(hits.iter().all(|h| h.atom.atom_id != "A-2"));
    }

    #[test]
    fn retired_atoms_rank_below_current_ones() {
        let (vault, _dir) = vault_with_atoms();
        // Both A-2 and A-4 match "walnuts". Retiring A-2 must push it below A-4.
        let hits = search(&vault, "walnuts", None, 5).unwrap();
        assert_eq!(hits[0].atom.atom_id, "A-4");

        vault.retire_atom("A-2").unwrap();
        let hits = search(&vault, "walnuts", None, 5).unwrap();
        assert_eq!(hits[0].atom.atom_id, "A-4", "a retired fact must not outrank a live one");
        assert!(hits.iter().any(|h| h.atom.atom_id == "A-2"), "history stays visible");
    }

    #[test]
    fn context_block_carries_ids_and_respects_budget() {
        let (vault, _dir) = vault_with_atoms();
        let hits = search(&vault, "walnuts feedback", None, 5).unwrap();
        let (ctx, used) = build_context(
            &hits,
            RetrievalBudget {
                max_atoms: 24,
                max_chars: 20,
            },
        );
        assert!(ctx.contains("[A-"), "context must never be empty: {ctx:?}");
        assert_eq!(used.len(), 1);
        assert!(ctx.len() <= 20, "budget must be respected: {ctx:?}");

        // With room, more than one atom is included.
        let (ctx2, used2) = build_context(
            &hits,
            RetrievalBudget {
                max_atoms: 24,
                max_chars: 6000,
            },
        );
        assert!(used2.len() >= 2, "both matching atoms should fit: {ctx2:?}");
    }

    #[test]
    fn citations_are_extracted_in_order_without_duplicates() {
        let answer = "You prefer feedback [A-1] and your daughter [A-2] matters [A-1].";
        let cites = extract_citations(answer);
        assert_eq!(cites, vec!["A-1".to_string(), "A-2".to_string()]);
    }

    #[test]
    fn persona_candidates_exclude_low_confidence() {
        let (vault, _dir) = vault_with_atoms();
        let cands = persona_candidates(&vault).unwrap();
        assert!(cands.iter().all(|a| a.confidence >= 0.5));
        assert!(cands.iter().all(|a| a.atom_id != "A-3"));
    }

    #[test]
    fn cosine_of_identical_vectors_is_one() {
        let v = vec![0.3f32, 0.4, 0.5];
        assert!((cosine(&v, &v) - 1.0).abs() < 1e-5);
    }
}
