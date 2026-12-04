//! Cairn — a private, portable memory for your AI.
//!
//! A standalone macOS application, written in Rust, backed by Apple Intelligence
//! running on-device. Nothing is uploaded. Nothing is trained on. The memories are
//! yours to edit, export and delete.

mod app;
mod theme;
mod views;
mod workers;

use std::sync::Arc;

use cairn_core::engine::ModelEngine;

/// Runs the end-to-end self-test without opening a window.
///
/// This exists so the AI path can be verified on a machine with no display, and so
/// a build can be checked for regressions without clicking through the app.
fn selftest() -> i32 {
    use cairn_core::model::*;
    use cairn_core::store::*;

    let engine = workers::apple_engine();
    println!("backend: {}", engine.describe());

    if let Err(e) = engine.available() {
        println!("FAIL: {e}");
        return 1;
    }
    println!("ok: Apple Intelligence is available");

    // A throwaway vault.
    let dir = std::env::temp_dir().join(format!("cairn-selftest-{}", uuid::Uuid::new_v4().simple()));
    let paths = VaultPaths::for_root(&dir);
    let (vault, phrase) = Vault::create(paths.clone(), "Self Test", "Cairn").expect("create vault");
    println!("ok: vault created, {} word recovery phrase", phrase.words().len());

    let reopened = Vault::open(paths.clone(), &phrase).expect("reopen vault");
    println!("ok: vault reopened with the recovery phrase");

    // Extraction.
    let atoms = engine
        .extract(
            workers::EXTRACT_INSTRUCTIONS,
            "Annemarie prefers async written feedback over live calls. She decides best in the morning.",
        )
        .expect("extraction");
    println!("ok: extracted {} atoms", atoms.len());
    for a in &atoms {
        println!("    [{} {:.2}] {}", a.kind, a.confidence, a.text);
    }
    if atoms.is_empty() {
        println!("FAIL: extraction returned nothing");
        return 1;
    }

    // Store every extracted atom, not just the first: the model is free to return
    // them in any order, and a test that depends on that order is a flaky test.
    let mut stored: Vec<String> = Vec::new();
    for a in &atoms {
        let atom = Atom {
            atom_id: new_id("A"),
            kind: AtomKind::parse(&a.kind),
            text: a.text.clone(),
            confidence: a.confidence,
            sensitivity: Sensitivity::parse(&a.sensitivity),
            valid_from: now_rfc3339(),
            valid_to: None,
            created_at: now_rfc3339(),
            provenance: Provenance {
                derivation: Derivation::Stated,
                artifact_ids: vec![],
                extractor: "selftest".into(),
                human_reviewed: true,
            },
            hidden: false,
            superseded_by: None,
        };
        let id = atom.atom_id.clone();
        vault.add_atom(&atom, &[]).expect("add atom");
        if let Ok(vec) = engine.embed(&atom.text) {
            vault.set_embedding(&id, &vec).expect("embedding");
            if stored.is_empty() {
                println!("ok: embedding stored ({} dimensions)", vec.len());
            }
        }
        stored.push(id);
    }

    // Retrieve using a word that is definitely in one of the extracted memories.
    let probe = atoms
        .iter()
        .flat_map(|a| a.text.split_whitespace())
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
        .find(|w| w.len() > 4)
        .unwrap_or_else(|| "memory".to_string());
    let hits = cairn_core::retrieve::search(&vault, &probe, None, 5).expect("search");
    println!("ok: retrieval returned {} hits for '{probe}'", hits.len());
    if hits.is_empty() {
        println!("FAIL: retrieval found nothing");
        return 1;
    }

    // Chat with provenance.
    let context = cairn_core::retrieve::build_context(
        &hits,
        cairn_core::retrieve::RetrievalBudget::default(),
    )
    .0;
    let answer = engine
        .respond(
            "You are terse. When you use a memory above, cite its id in square brackets, \
             like [A-0001].",
            &context,
            "What do you know about this from my memories? Cite them.",
        )
        .expect("chat");
    println!("ok: chat answered ({} chars)", answer.len());
    println!("    {}", answer.replace('\n', " "));
    let citations = cairn_core::retrieve::extract_citations(&answer);
    println!("ok: {} citations parsed", citations.len());

    // Persona export.
    let persona = cairn_core::persona::build_persona(
        engine.as_ref(),
        &vault,
        ExportTier::Whisper,
        false,
    )
    .expect("persona");
    println!(
        "ok: whisper built ({} chars, {} atoms cited, fallback={})",
        persona.document.len(),
        persona.cited_atom_ids.len(),
        persona.fallback
    );

    // Portable export.
    let portable = cairn_core::export::portability_export(&vault, false).expect("export");
    println!(
        "ok: portable export ({} atoms, {} artifacts, version {})",
        portable["atoms"].as_array().unwrap().len(),
        portable["artifacts"].as_array().unwrap().len(),
        portable["export_version"]
    );

    // Clean up.
    let _ = std::fs::remove_dir_all(&dir);
    println!("\nSELFTEST PASSED");
    0
}

fn main() {
    env_logger::init();

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--selftest") {
        std::process::exit(selftest());
    }
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("cairn {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let engine: Arc<dyn ModelEngine> = workers::apple_engine();

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1180.0, 800.0])
            .with_min_inner_size([940.0, 640.0])
            .with_title("Cairn")
            .with_app_id("ai.cairn.app"),
        ..Default::default()
    };

    eframe::run_native(
        "Cairn",
        native_options,
        Box::new(|_cc| Ok(Box::new(app::CairnApp::new(engine)))),
    )
    .expect("failed to start Cairn");
}
