//! Background work.
//!
//! Everything that talks to the on-device model happens off the UI thread. The model
//! takes seconds to answer, and an app that freezes while it thinks is an app that
//! feels broken. Jobs report progress back over a channel that the UI drains once a
//! frame.

use std::sync::mpsc::Sender;
use std::sync::Arc;

use cairn_bridge::engine::AppleEngine;
use cairn_core::engine::ModelEngine;
use cairn_core::model::{now_rfc3339, Atom, AtomKind, Derivation, Pattern, Provenance, Sensitivity};
use cairn_core::retrieve::cosine;
use cairn_core::store::Vault;
use parking_lot::Mutex;

/// What a worker tells the UI.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// A long job is progressing.
    Progress { label: String, fraction: f64, detail: String },
    /// An import finished.
    Imported { source: String, artifacts: usize, atoms: usize },
    /// Distillation finished.
    Distilled { atoms: usize, patterns: usize },
    /// A chat answer is streaming in.
    ChatDelta(String),
    /// A chat answer is complete, with the atoms it cited.
    ChatDone { text: String, citations: Vec<String> },
    /// Something went wrong.
    Error(String),
    /// A finished persona export.
    ExportReady {
        tier: cairn_core::model::ExportTier,
        document: String,
        cited: Vec<String>,
        fallback: bool,
    },
    /// A toast for the user.
    Notice(String),
}

/// The instruction used for atom extraction.
///
/// It matters that this says "about the subject" — a model handed a chat transcript
/// will otherwise happily extract facts about the weather.
pub const EXTRACT_INSTRUCTIONS: &str = "\
You extract durable, personal memories about the person whose words or life appear in the text.

Rules:
- Each memory is ONE short sentence (under 25 words) that a person could read in five seconds and understand.
- Only record things about the subject: how they think, what they care about, what they have decided, \
who is important to them, how they work, what they want.
- Do not record facts about the weather, the news, the software, or the conversation itself.
- Do not record anything that is merely passing opinion or speculation by someone else.
- Prefer specificity. 'Prefers async written feedback over live calls' beats 'likes communication'.
- If the text contains nothing durable about the subject, return an empty list.
- Never invent. Never guess. Only what the text supports.";

/// The instruction used for pattern discovery.
pub const PATTERN_INSTRUCTIONS: &str = "\
You are naming and describing a theme that runs through a group of memories about one person.

Rules:
- Give the theme a short, concrete title (two to five words). No abstract jargon.
- Summarise what the theme is in two or three sentences, grounded only in the memories supplied.
- List the ids of the memories that support the theme. Cite only ids you were given.
- If the group does not really share a theme, say so and give a title that says exactly what the group has in common.";

/// The instruction used for chat answers.
pub fn chat_instructions(companion: &str, voice: &serde_json::Value) -> String {
    let mut s = format!(
        "You are {companion}, a private, on-device memory companion. You know the person you are \
         talking to from their own recorded memories. Speak plainly and specifically, like a \
         thoughtful person who has known them for years — not like a manual. Use their words where \
         you can. Do not flatter. Do not pad. If you do not know something, say so plainly."
    );
    if let Some(notes) = voice.get("notes").and_then(|n| n.as_str()) {
        if !notes.trim().is_empty() {
            s.push_str(&format!("\n\nHow to speak to them: {notes}"));
        }
    }
    if let Some(style) = voice.get("style").and_then(|n| n.as_str()) {
        if !style.trim().is_empty() {
            s.push_str(&format!("\nTheir own style, in their words: {style}"));
        }
    }
    s
}

/// Imports a file and distils it into atoms.
///
/// The whole pipeline runs on one thread: parse, chunk, extract, embed, store.
pub fn import_and_distill(
    vault: Arc<Mutex<Vault>>,
    engine: Arc<dyn ModelEngine>,
    tx: Sender<AppEvent>,
    path: std::path::PathBuf,
) {
    let label = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());

    let _ = tx.send(AppEvent::Progress {
        label: label.clone(),
        fraction: 0.02,
        detail: "reading".into(),
    });

    let sources = match cairn_core::ingest::ingest_path(&path) {
        Ok(s) => s,
        Err(e) => {
            let _ = tx.send(AppEvent::Error(format!("Could not read {label}: {e}")));
            return;
        }
    };
    if sources.is_empty() {
        let _ = tx.send(AppEvent::Notice(format!("{label} had nothing to take.")));
        return;
    }

    let total_sources = sources.len();
    let mut artifact_ids: Vec<(String, String)> = Vec::new(); // (artifact id, body)
    {
        let v = vault.lock();
        let job = v.start_job(&label).unwrap_or_default();
        for (i, source) in sources.into_iter().enumerate() {
            let artifact = source.into_artifact();
            let id = artifact.artifact_id.clone();
            match v.add_artifact(&artifact) {
                Ok(true) => {
                    artifact_ids.push((id, artifact.body));
                }
                Ok(false) => {
                    // Already imported — reuse the existing record.
                    if let Some(existing) = v
                        .artifacts()
                        .unwrap_or_default()
                        .into_iter()
                        .find(|a| a.sha256 == artifact.sha256)
                    {
                        artifact_ids.push((existing.artifact_id, existing.body));
                    }
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Error(format!("Could not store a source: {e}")));
                }
            }
            let _ = v.update_job(
                &job,
                (i + 1) as f64 / total_sources as f64 * 0.1,
                &format!("{} sources", i + 1),
                false,
            );
        }
        let _ = v.update_job(&job, 0.1, "reading complete", false);
    }

    let _ = tx.send(AppEvent::Progress {
        label: label.clone(),
        fraction: 0.1,
        detail: format!("{} sources", artifact_ids.len()),
    });

    // Distil.
    let total_chunks: usize = artifact_ids
        .iter()
        .map(|(_, body)| cairn_core::ingest::chunk(body, 4_000, 200).len())
        .sum();
    let mut done_chunks = 0usize;
    let mut new_atoms = 0usize;

    for (artifact_id, body) in &artifact_ids {
        let chunks = cairn_core::ingest::chunk(body, 4_000, 200);
        for chunk in chunks {
            let fraction = 0.1 + 0.8 * (done_chunks as f64 / total_chunks.max(1) as f64);
            let _ = tx.send(AppEvent::Progress {
                label: label.clone(),
                fraction,
                detail: format!("reading {} of {}", done_chunks + 1, total_chunks),
            });

            let extracted = match engine.extract(EXTRACT_INSTRUCTIONS, &chunk) {
                Ok(a) => a,
                Err(e) => {
                    let _ = tx.send(AppEvent::Error(format!("Distillation stopped: {e}")));
                    return;
                }
            };

            {
                let v = vault.lock();
                for e in extracted {
                    let text = e.text.trim().to_string();
                    if text.len() < 8 {
                        continue;
                    }
                    // Do not create the same memory twice.
                    let duplicate = v
                        .atoms(None)
                        .unwrap_or_default()
                        .iter()
                        .any(|a| a.text.eq_ignore_ascii_case(&text));
                    if duplicate {
                        continue;
                    }
                    let atom = Atom {
                        atom_id: cairn_core::model::new_id("A"),
                        kind: AtomKind::parse(&e.kind),
                        text,
                        confidence: e.confidence.clamp(0.0, 1.0),
                        sensitivity: Sensitivity::parse(&e.sensitivity),
                        valid_from: now_rfc3339(),
                        valid_to: None,
                        created_at: now_rfc3339(),
                        provenance: Provenance {
                            derivation: Derivation::Inferred,
                            artifact_ids: vec![artifact_id.clone()],
                            extractor: "apple-intelligence-on-device".into(),
                            human_reviewed: false,
                        },
                        hidden: false,
                        superseded_by: None,
                    };
                    let id = atom.atom_id.clone();
                    if v.add_atom(&atom, &[artifact_id.clone()]).is_ok() {
                        new_atoms += 1;
                        if let Ok(vec) = engine.embed(&atom.text) {
                            let _ = v.set_embedding(&id, &vec);
                        }
                    }
                }
            }
            done_chunks += 1;
        }
    }

    let _ = tx.send(AppEvent::Progress {
        label: label.clone(),
        fraction: 0.92,
        detail: "finding patterns".into(),
    });

    let patterns = build_patterns(&vault, &engine, &tx);

    {
        let v = vault.lock();
        let job = v.start_job(&label).unwrap_or_default();
        let _ = v.update_job(&job, 1.0, "complete", true);
        let _ = v.audit("import.complete", &label);
    }

    let _ = tx.send(AppEvent::Imported {
        source: label,
        artifacts: artifact_ids.len(),
        atoms: new_atoms,
    });
    let _ = tx.send(AppEvent::Distilled {
        atoms: new_atoms,
        patterns,
    });
}

/// Groups atoms into themes and names each theme.
pub fn build_patterns(
    vault: &Arc<Mutex<Vault>>,
    engine: &Arc<dyn ModelEngine>,
    tx: &Sender<AppEvent>,
) -> usize {
    let (atoms, embeddings) = {
        let v = vault.lock();
        let atoms = v.atoms(None).unwrap_or_default();
        let embeddings = v.embeddings().unwrap_or_default();
        let map: std::collections::HashMap<String, Vec<f32>> = embeddings.into_iter().collect();
        (
            atoms
                .into_iter()
                .filter(|a| !a.hidden && a.confidence >= 0.6)
                .collect::<Vec<_>>(),
            map,
        )
    };
    if atoms.len() < 3 {
        return 0;
    }

    // Greedy clustering by embedding similarity.
    let threshold = 0.55f32;
    let mut clusters: Vec<Vec<usize>> = Vec::new();
    let mut assigned = vec![false; atoms.len()];

    for i in 0..atoms.len() {
        if assigned[i] {
            continue;
        }
        let Some(a) = embeddings.get(&atoms[i].atom_id) else {
            continue;
        };
        let mut cluster = vec![i];
        assigned[i] = true;
        for j in (i + 1)..atoms.len() {
            if assigned[j] {
                continue;
            }
            let Some(b) = embeddings.get(&atoms[j].atom_id) else {
                continue;
            };
            if cosine(a, b) >= threshold {
                cluster.push(j);
                assigned[j] = true;
            }
        }
        if cluster.len() >= 3 {
            clusters.push(cluster);
        }
    }

    let mut made = 0usize;
    for cluster in clusters {
        let members: Vec<&Atom> = cluster.iter().map(|i| &atoms[*i]).collect();
        let dump = serde_json::json!({
            "memories": members.iter().map(|a| serde_json::json!({
                "id": a.atom_id,
                "kind": a.kind.as_str(),
                "text": a.text,
            })).collect::<Vec<_>>(),
        })
        .to_string();

        let (title, summary, cited) = match engine.synthesise(PATTERN_INSTRUCTIONS, &dump) {
            Ok(p) if !p.document.trim().is_empty() => {
                let title = p
                    .document
                    .lines()
                    .next()
                    .unwrap_or("A theme")
                    .trim_start_matches("#")
                    .trim()
                    .to_string();
                let summary = p
                    .document
                    .lines()
                    .skip(1)
                    .collect::<Vec<_>>()
                    .join(" ")
                    .trim()
                    .to_string();
                (title, summary, p.cited_atom_ids)
            }
            _ => {
                // Deterministic fallback: the dominant kind names the theme.
                let mut counts = std::collections::HashMap::new();
                for m in &members {
                    *counts.entry(m.kind.as_str()).or_insert(0usize) += 1;
                }
                let (kind, n) = counts
                    .into_iter()
                    .max_by_key(|(_, c)| *c)
                    .unwrap_or(("memory", 0));
                let title = match kind {
                    "preference" => "How they prefer to work",
                    "relationship" => "The people around them",
                    "goal" => "What they are working towards",
                    "belief" => "What they believe",
                    "skill" => "What they are good at",
                    _ => "What is true about them",
                }
                .to_string();
                let summary = format!(
                    "{} memories of the same kind, gathered from {} sources.",
                    n,
                    members
                        .iter()
                        .map(|m| m.provenance.artifact_ids.join(", "))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                (
                    title,
                    summary,
                    members.iter().map(|m| m.atom_id.clone()).collect(),
                )
            }
        };

        let pattern = Pattern {
            pattern_id: cairn_core::model::new_id("pat"),
            title,
            summary,
            atom_ids: cited,
            created_at: now_rfc3339(),
        };
        let v = vault.lock();
        if v.add_pattern(&pattern).is_ok() {
            made += 1;
        }
        drop(v);
        let _ = tx.send(AppEvent::Progress {
            label: "patterns".into(),
            fraction: 0.95,
            detail: pattern.title.clone(),
        });
    }

    made
}

/// Answers a question, streaming the answer back.
pub fn ask(
    vault: Arc<Mutex<Vault>>,
    engine: Arc<dyn ModelEngine>,
    tx: Sender<AppEvent>,
    companion: String,
    voice: serde_json::Value,
    question: String,
) {
    // Retrieve before answering. The preamble is what makes provenance possible:
    // the model is told to cite the ids of the memories it used, so the answer
    // carries its own receipts rather than a side panel nobody reads.
    let (context, used) = {
        let v = vault.lock();
        let embedding = engine.embed(&question).ok();
        let hits = cairn_core::retrieve::search(
            &v,
            &question,
            embedding.as_deref(),
            cairn_core::retrieve::RetrievalBudget::default().max_atoms,
        )
        .unwrap_or_default();
        cairn_core::retrieve::build_context(&hits, cairn_core::retrieve::RetrievalBudget::default())
    };

    let mut instructions = chat_instructions(&companion, &voice);
    instructions.push_str(
        "\n\nWhen you use one of the numbered memories above, cite its id in square brackets \
         directly in your answer, like [A-0001]. If several apply, cite each. If none apply, \
         answer from general knowledge and do not invent an id.",
    );
    let _ = used;

    let tx_delta = tx.clone();
    let result = cairn_bridge::chat_stream(&instructions, &context, &question, move |delta| {
        let _ = tx_delta.send(AppEvent::ChatDelta(delta.to_string()));
    });

    match result {
        Ok(text) => {
            let citations = cairn_core::retrieve::extract_citations(&text);
            let _ = tx.send(AppEvent::ChatDone { text, citations });
        }
        Err(e) => {
            let _ = tx.send(AppEvent::Error(format!("The model could not answer: {e}")));
        }
    }
}

/// The Apple engine, boxed as a trait object.
pub fn apple_engine() -> Arc<dyn ModelEngine> {
    Arc::new(AppleEngine::new())
}
