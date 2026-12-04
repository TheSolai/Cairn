//! The Cairn application: state, layout and the transitions between them.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use cairn_core::model::{Atom, Artifact, ChatMessage, ExportTier, Pattern};
use cairn_core::store::Vault;
use parking_lot::Mutex;

use crate::theme;
use crate::views;
use crate::workers::{self, AppEvent};

/// Which screen the app is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stage {
    /// No vault yet — offer to create one or unlock an existing one.
    Welcome,
    /// Creating a vault: name, then five questions.
    Onboarding { step: usize },
    /// The recovery phrase, shown once.
    Recovery { phrase: String },
    /// An existing vault, waiting for the recovery phrase.
    Unlock,
    /// The app itself.
    Main,
}

/// The main sections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Cairn,
    Vault,
    Memories,
    Patterns,
    Exports,
    Settings,
}

impl Tab {
    pub fn title(&self) -> &'static str {
        match self {
            Tab::Cairn => "Cairn",
            Tab::Vault => "Vault",
            Tab::Memories => "Memories",
            Tab::Patterns => "Patterns",
            Tab::Exports => "Exports",
            Tab::Settings => "Settings",
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Tab::Cairn => "◆",
            Tab::Vault => "▤",
            Tab::Memories => "◈",
            Tab::Patterns => "❋",
            Tab::Exports => "↗",
            Tab::Settings => "⚙",
        }
    }

    pub fn all() -> [Tab; 6] {
        [
            Tab::Cairn,
            Tab::Vault,
            Tab::Memories,
            Tab::Patterns,
            Tab::Exports,
            Tab::Settings,
        ]
    }
}

/// The five onboarding questions.
///
/// These are the questions that build a persona: how someone thinks, how they want to
/// be spoken to, who matters, what they are working on, and what must not be lost.
pub const QUESTIONS: [(&str, &str, &str); 5] = [
    (
        "What should we call you?",
        "The name that goes on your memories. A first name is plenty.",
        "Annemarie",
    ),
    (
        "How do you decide things?",
        "Big calls, small calls — how do you actually make them?",
        "Best in the morning, with one trusted second opinion",
    ),
    (
        "How do you want to be spoken to?",
        "Blunt? Warm? Short answers or long ones? We will remember this.",
        "Direct and plain. Skip the preamble.",
    ),
    (
        "Who matters, and what are you working on?",
        "The people who matter, and whatever you are in the middle of right now.",
        "Building a small studio. My partner and two kids matter most.",
    ),
    (
        "What must not be lost?",
        "The thing you would be furious to lose. We will keep this one carefully.",
        "My mother's recipes, and the record of how she talked.",
    ),
];

/// The application state.
pub struct CairnApp {
    pub stage: Stage,
    pub vault: Option<Arc<Mutex<Vault>>>,
    pub engine: Arc<dyn cairn_core::engine::ModelEngine>,
    pub tx: Sender<AppEvent>,
    pub rx: Receiver<AppEvent>,

    // Onboarding
    pub ob_display_name: String,
    pub ob_companion_name: String,
    pub ob_answers: [String; 5],
    pub phrase_confirmed: bool,

    // Unlock
    pub unlock_input: String,
    pub unlock_error: Option<String>,

    // Main
    pub tab: Tab,
    pub companion_name: String,
    pub display_name: String,

    // Chat
    pub chat_input: String,
    pub messages: Vec<ChatMessage>,
    pub streaming: Option<String>,
    pub citations: Vec<String>,
    pub chat_busy: bool,

    // Vault
    pub artifacts: Vec<Artifact>,
    pub import_label: Option<String>,
    pub import_progress: (f64, String),
    pub watched_folder: Option<std::path::PathBuf>,

    // Memories
    pub atoms: Vec<Atom>,
    pub atom_search: String,
    pub atom_kind_filter: Option<cairn_core::model::AtomKind>,
    pub selected_atom: Option<String>,
    pub edit_text: String,
    pub edit_reason: String,
    pub show_review_only: bool,

    // Patterns
    pub patterns: Vec<Pattern>,

    // Exports
    pub export_tier: ExportTier,
    pub export_text: Option<String>,
    pub export_cited: Vec<String>,
    pub export_include_private: bool,

    // Settings
    pub mcp_url: Option<String>,
    pub mcp_tokens: Vec<(String, String, Vec<String>, String)>,
    pub new_token_label: String,
    pub new_token_scopes: Vec<String>,
    pub last_token: Option<String>,
    pub notice: Option<String>,
    pub error: Option<String>,
}

impl CairnApp {
    pub fn new(engine: Arc<dyn cairn_core::engine::ModelEngine>) -> Self {
        let (tx, rx) = channel();
        let paths = cairn_core::store::default_paths();
        let stage = if Vault::exists(&paths) {
            Stage::Unlock
        } else {
            Stage::Welcome
        };

        Self {
            stage,
            vault: None,
            engine,
            tx,
            rx,
            ob_display_name: String::new(),
            ob_companion_name: String::new(),
            ob_answers: Default::default(),
            phrase_confirmed: false,
            unlock_input: String::new(),
            unlock_error: None,
            tab: Tab::Cairn,
            companion_name: "your Cairn".into(),
            display_name: "you".into(),
            chat_input: String::new(),
            messages: Vec::new(),
            streaming: None,
            citations: Vec::new(),
            chat_busy: false,
            artifacts: Vec::new(),
            import_label: None,
            import_progress: (0.0, String::new()),
            watched_folder: None,
            atoms: Vec::new(),
            atom_search: String::new(),
            atom_kind_filter: None,
            selected_atom: None,
            edit_text: String::new(),
            edit_reason: String::new(),
            show_review_only: false,
            patterns: Vec::new(),
            export_tier: ExportTier::Whisper,
            export_text: None,
            export_cited: Vec::new(),
            export_include_private: false,
            mcp_url: None,
            mcp_tokens: Vec::new(),
            new_token_label: "Claude Desktop".into(),
            new_token_scopes: vec![
                cairn_mcp::SCOPE_SUMMARY.to_string(),
                cairn_mcp::SCOPE_RECALL.to_string(),
            ],
            last_token: None,
            notice: None,
            error: None,
        }
    }

    /// Reloads everything the UI shows from the vault.
    pub fn refresh(&mut self) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let v = vault.lock();
        if let Ok(subject) = v.subject() {
            self.companion_name = subject.companion_name;
            self.display_name = subject.display_name;
        }
        self.atoms = v.atoms(None).unwrap_or_default();
        self.artifacts = v.artifacts().unwrap_or_default();
        self.patterns = v.patterns().unwrap_or_default();
        self.messages = v.chat_messages().unwrap_or_default();
        self.mcp_tokens = v.mcp_tokens().unwrap_or_default();
    }

    /// Drains worker events and applies them.
    fn pump(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                AppEvent::Progress { label, fraction, detail } => {
                    self.import_label = Some(label);
                    self.import_progress = (fraction, detail);
                }
                AppEvent::Imported { source, artifacts, atoms } => {
                    self.import_label = None;
                    self.notice = Some(format!(
                        "{source}: {artifacts} sources, {atoms} new memories."
                    ));
                    self.refresh();
                }
                AppEvent::Distilled { patterns, .. } => {
                    if patterns > 0 {
                        self.notice = Some(format!("Found {patterns} patterns."));
                    }
                    self.refresh();
                }
                AppEvent::ChatDelta(delta) => {
                    self.chat_busy = true;
                    let stream = self.streaming.get_or_insert_with(String::new);
                    stream.push_str(&delta);
                }
                AppEvent::ChatDone { text, citations } => {
                    self.chat_busy = false;
                    self.streaming = None;
                    self.citations = citations.clone();
                    let msg = ChatMessage {
                        id: cairn_core::model::new_id("msg"),
                        role: "assistant".into(),
                        text,
                        atom_refs: citations,
                        created_at: cairn_core::model::now_rfc3339(),
                    };
                    if let Some(vault) = self.vault.clone() {
                        let v = vault.lock();
                        let _ = v.add_chat_message(&msg);
                    }
                    self.messages.push(msg);
                }
                AppEvent::Error(e) => {
                    self.chat_busy = false;
                    self.streaming = None;
                    self.error = Some(e);
                }
                AppEvent::ExportReady {
                    tier,
                    document,
                    cited,
                    fallback,
                } => {
                    self.export_tier = tier;
                    self.export_cited = cited;
                    self.export_text = Some(document);
                    self.notice = Some(if fallback {
                        "Built without the model — a plainer, but exact, document.".into()
                    } else {
                        "Export ready.".into()
                    });
                }
                AppEvent::Notice(n) => {
                    self.notice = Some(n);
                }
            }
        }
    }

    /// Creates the vault and moves to the recovery-phrase screen.
    pub fn create_vault(&mut self) {
        let paths = cairn_core::store::default_paths();
        match Vault::create(paths, &self.ob_display_name, &self.ob_companion_name) {
            Ok((vault, phrase)) => {
                self.vault = Some(Arc::new(Mutex::new(vault)));
                self.stage = Stage::Recovery {
                    phrase: phrase.to_phrase_string(),
                };
            }
            Err(e) => self.error = Some(format!("Could not create the vault: {e}")),
        }
    }

    /// Writes the onboarding answers into the vault as starter memories.
    pub fn seed_starter_memories(&mut self) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let v = vault.lock();
        let now = cairn_core::model::now_rfc3339();

        let seeds: Vec<(&str, cairn_core::model::AtomKind, &str)> = vec![
            (
                &self.ob_answers[0],
                cairn_core::model::AtomKind::Belief,
                "How they decide",
            ),
            (
                &self.ob_answers[1],
                cairn_core::model::AtomKind::Preference,
                "How they want to be spoken to",
            ),
            (
                &self.ob_answers[2],
                cairn_core::model::AtomKind::Relationship,
                "Who matters, and what they are working on",
            ),
            (
                &self.ob_answers[3],
                cairn_core::model::AtomKind::Goal,
                "What must not be lost",
            ),
        ];

        for (text, kind, source) in seeds {
            let text = text.trim();
            if text.is_empty() {
                continue;
            }
            let atom = Atom {
                atom_id: cairn_core::model::new_id("A"),
                kind,
                text: text.to_string(),
                confidence: 1.0,
                sensitivity: cairn_core::model::Sensitivity::Private,
                valid_from: now.clone(),
                valid_to: None,
                created_at: now.clone(),
                provenance: cairn_core::model::Provenance {
                    derivation: cairn_core::model::Derivation::Stated,
                    artifact_ids: Vec::new(),
                    extractor: "onboarding".into(),
                    human_reviewed: true,
                },
                hidden: false,
                superseded_by: None,
            };
            let id = atom.atom_id.clone();
            let _ = v.add_atom(&atom, &[]);
            if let Ok(vec) = self.engine.embed(&atom.text) {
                let _ = v.set_embedding(&id, &vec);
            }
        }

        // The voice profile.
        let voice = serde_json::json!({
            "style": self.ob_answers[1],
            "notes": self.ob_answers[2],
            "decided": self.ob_answers[0],
            "keep": self.ob_answers[3],
        });
        let _ = v.set_voice(&voice);
        let _ = v.audit("onboarding.completed", &self.ob_display_name);
    }

    /// Unlocks an existing vault.
    pub fn unlock(&mut self) {
        let paths = cairn_core::store::default_paths();
        match cairn_core::RecoveryPhrase::parse(&self.unlock_input) {
            Ok(phrase) => match Vault::open(paths, &phrase) {
                Ok(vault) => {
                    self.vault = Some(Arc::new(Mutex::new(vault)));
                    self.unlock_input.clear();
                    self.unlock_error = None;
                    self.stage = Stage::Main;
                    self.refresh();
                    self.start_mcp();
                }
                Err(e) => self.unlock_error = Some(format!("Could not open the vault: {e}")),
            },
            Err(e) => self.unlock_error = Some(format!("That phrase did not work: {e}")),
        }
    }

    /// Starts the MCP server on a loopback port.
    pub fn start_mcp(&mut self) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let state = cairn_mcp::McpState {
            vault,
            engine: self.engine.clone(),
        };

        // The MCP server needs a Tokio runtime of its own; it runs on a background
        // thread so it never touches the UI thread's runtime.
        let (url_tx, url_rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(rt) => rt,
                Err(_) => return,
            };
            rt.block_on(async move {
                if let Ok(server) = cairn_mcp::McpServer::start(state).await {
                    let _ = url_tx.send(server.url());
                    // Keep the server alive for the life of the process.
                    std::future::pending::<()>().await;
                }
            });
        });

        // Collect the URL once it is bound.
        std::thread::spawn(move || {
            if let Ok(url) = url_rx.recv() {
                MCP_URL_SENDER.lock().replace(url);
            }
        });
    }

    /// Sends a question to the model.
    pub fn send_question(&mut self) {
        let question = self.chat_input.trim().to_string();
        if question.is_empty() || self.chat_busy {
            return;
        }
        let Some(vault) = self.vault.clone() else {
            return;
        };

        let msg = ChatMessage {
            id: cairn_core::model::new_id("msg"),
            role: "user".into(),
            text: question.clone(),
            atom_refs: Vec::new(),
            created_at: cairn_core::model::now_rfc3339(),
        };
        {
            let v = vault.lock();
            let _ = v.add_chat_message(&msg);
        }
        self.messages.push(msg);
        self.chat_input.clear();
        self.chat_busy = true;
        self.streaming = Some(String::new());

        let companion = self.companion_name.clone();
        let voice = {
            let v = vault.lock();
            v.voice().unwrap_or(serde_json::Value::Null)
        };
        workers::ask(
            vault,
            self.engine.clone(),
            self.tx.clone(),
            companion,
            voice,
            question,
        );
    }

    /// Starts an import of a file.
    pub fn start_import(&mut self, path: std::path::PathBuf) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        self.import_label = Some(
            path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
        );
        self.import_progress = (0.0, "starting".into());
        workers::import_and_distill(vault, self.engine.clone(), self.tx.clone(), path);
    }
}

/// The MCP URL, published by the background thread that started the server.
static MCP_URL_SENDER: Mutex<Option<String>> = Mutex::new(None);

/// The current MCP URL, if the server is running.
pub fn mcp_url() -> Option<String> {
    MCP_URL_SENDER.lock().clone()
}

/// The operations the views call into.
impl CairnApp {
    /// Keeps pasted text as a source and distils it.
    pub fn start_paste(&mut self, text: String) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let source = cairn_core::ingest::ingest_text(
            "Pasted note",
            &text,
            cairn_core::model::ArtifactKind::Journal,
        );
        let artifact = source.into_artifact();
        let id = artifact.artifact_id.clone();
        {
            let v = vault.lock();
            if v.add_artifact(&artifact).is_ok() {
                let _ = v.audit("artifact.pasted", &id);
            }
        }
        self.refresh();
        self.notice = Some("Kept. Now distilling it.".into());
        self.distill_artifact(&id, &text);
    }

    /// Distils a single artifact that is already stored.
    fn distill_artifact(&mut self, artifact_id: &str, body: &str) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let tx = self.tx.clone();
        let engine = self.engine.clone();
        let artifact_id = artifact_id.to_string();
        let body = body.to_string();
        std::thread::spawn(move || {
            let chunks = cairn_core::ingest::chunk(&body, 4_000, 200);
            let total = chunks.len().max(1);
            let mut made = 0usize;
            for (i, chunk) in chunks.iter().enumerate() {
                let _ = tx.send(AppEvent::Progress {
                    label: "Pasted note".into(),
                    fraction: i as f64 / total as f64,
                    detail: format!("reading {} of {}", i + 1, total),
                });
                let extracted = match engine.extract(workers::EXTRACT_INSTRUCTIONS, chunk) {
                    Ok(a) => a,
                    Err(_) => break,
                };
                let v = vault.lock();
                for e in extracted {
                    let text = e.text.trim().to_string();
                    if text.len() < 8 {
                        continue;
                    }
                    let duplicate = v
                        .atoms(None)
                        .unwrap_or_default()
                        .iter()
                        .any(|a| a.text.eq_ignore_ascii_case(&text));
                    if duplicate {
                        continue;
                    }
                    let atom = cairn_core::model::Atom {
                        atom_id: cairn_core::model::new_id("A"),
                        kind: cairn_core::model::AtomKind::parse(&e.kind),
                        text,
                        confidence: e.confidence.clamp(0.0, 1.0),
                        sensitivity: cairn_core::model::Sensitivity::parse(&e.sensitivity),
                        valid_from: cairn_core::model::now_rfc3339(),
                        valid_to: None,
                        created_at: cairn_core::model::now_rfc3339(),
                        provenance: cairn_core::model::Provenance {
                            derivation: cairn_core::model::Derivation::Inferred,
                            artifact_ids: vec![artifact_id.clone()],
                            extractor: "apple-intelligence-on-device".into(),
                            human_reviewed: false,
                        },
                        hidden: false,
                        superseded_by: None,
                    };
                    let id = atom.atom_id.clone();
                    if v.add_atom(&atom, &[artifact_id.clone()]).is_ok() {
                        made += 1;
                        if let Ok(vec) = engine.embed(&atom.text) {
                            let _ = v.set_embedding(&id, &vec);
                        }
                    }
                }
            }
            let _ = tx.send(AppEvent::Distilled {
                atoms: made,
                patterns: 0,
            });
        });
    }

    /// Corrects an atom's text.
    pub fn edit_atom(&mut self, id: &str, text: &str, reason: &str) {
        if let Some(vault) = self.vault.clone() {
            let v = vault.lock();
            match v.edit_atom(id, text, reason) {
                Ok(()) => self.notice = Some("Correction saved. The old version is in its history.".into()),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        self.refresh();
    }

    /// Hides or shows an atom.
    pub fn toggle_hide(&mut self, id: &str) {
        if let Some(vault) = self.vault.clone() {
            let v = vault.lock();
            let hidden = v
                .atom(id)
                .ok()
                .flatten()
                .map(|a| a.hidden)
                .unwrap_or(false);
            let _ = v.hide_atom(id, !hidden);
        }
        self.refresh();
    }

    /// Retires a fact without destroying its history.
    pub fn retire_atom(&mut self, id: &str) {
        if let Some(vault) = self.vault.clone() {
            let v = vault.lock();
            let _ = v.retire_atom(id);
        }
        self.refresh();
        self.notice = Some("Retired. It is no longer current, but it is still on record.".into());
    }

    /// Marks an atom as reviewed.
    pub fn accept_atom(&mut self, id: &str) {
        if let Some(vault) = self.vault.clone() {
            let v = vault.lock();
            let _ = v.accept_atom(id);
        }
        self.refresh();
    }

    /// Deletes an atom.
    pub fn delete_atom(&mut self, id: &str) {
        if let Some(vault) = self.vault.clone() {
            let v = vault.lock();
            let _ = v.delete_atom(id);
        }
        self.selected_atom = None;
        self.refresh();
    }

    /// The edit history of an atom.
    pub fn revisions(&self, id: &str) -> Vec<(i64, String, String, String)> {
        let Some(vault) = self.vault.clone() else {
            return Vec::new();
        };
        let v = vault.lock();
        v.revisions(id).unwrap_or_default()
    }

    /// Builds the current persona export.
    ///
    /// The model takes seconds to answer, so this runs on a worker thread and the
    /// result is handed back over the event channel. Doing it inline would freeze
    /// the window for as long as the model thinks.
    pub fn build_export(&mut self) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let tier = self.export_tier;
        let include_private = self.export_include_private;
        let engine = self.engine.clone();
        let tx = self.tx.clone();

        self.export_text = None;
        self.export_cited.clear();
        self.notice = Some(format!("Building the {}…", tier.title()));

        std::thread::spawn(move || {
            let v = vault.lock();
            match cairn_core::persona::build_persona(engine.as_ref(), &v, tier, include_private) {
                Ok(doc) => {
                    let _ = tx.send(AppEvent::ExportReady {
                        tier,
                        document: doc.document,
                        cited: doc.cited_atom_ids,
                        fallback: doc.fallback,
                    });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::Error(format!("Could not build the export: {e}")));
                }
            }
        });
    }

    /// Writes the current export as a text file.
    pub fn save_export_text(&mut self, path: &std::path::Path) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let include_private = self.export_include_private;
        let v = vault.lock();
        match cairn_core::export::write_plain_text(&v, path, include_private) {
            Ok(()) => self.notice = Some(format!("Saved to {}", path.display())),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Writes the portable JSON export.
    pub fn save_portable_json(&mut self, path: &std::path::Path) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let include_private = self.export_include_private;
        let v = vault.lock();
        match cairn_core::export::write_portable_json(&v, path, include_private) {
            Ok(()) => self.notice = Some(format!("Saved to {}", path.display())),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// Creates an MCP token and shows it once.
    pub fn create_token(&mut self) {
        let Some(vault) = self.vault.clone() else {
            return;
        };
        let label = self.new_token_label.trim().to_string();
        let label = if label.is_empty() {
            "Unnamed client".to_string()
        } else {
            label
        };
        let scopes = self.new_token_scopes.clone();
        let token = cairn_core::crypto::random_token(24);
        let v = vault.lock();
        match v.add_mcp_token(&label, &scopes, &token) {
            Ok(_) => {
                self.last_token = Some(token);
                self.notice = Some("Token created. Copy it now — it is not shown again.".into());
            }
            Err(e) => self.error = Some(e.to_string()),
        }
        drop(v);
        self.refresh();
    }

    /// Revokes an MCP token.
    pub fn revoke_token(&mut self, id: &str) {
        if let Some(vault) = self.vault.clone() {
            let v = vault.lock();
            let _ = v.revoke_mcp_token(id);
        }
        self.refresh();
        self.notice = Some("Token revoked. That client has no access now.".into());
    }

    /// Erases everything.
    pub fn erase_everything(&mut self) {
        if let Some(vault) = self.vault.clone() {
            let v = vault.lock();
            let _ = v.erase_all();
        }
        self.atoms.clear();
        self.artifacts.clear();
        self.patterns.clear();
        self.messages.clear();
        self.mcp_tokens.clear();
        self.selected_atom = None;
        self.export_text = None;
        self.refresh();
        self.notice = Some("Everything has been erased. The audit trail records that it happened.".into());
    }
}

impl eframe::App for CairnApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        theme::apply(ctx);
        self.pump();

        match self.stage.clone() {
            Stage::Welcome => views::welcome(self, ctx),
            Stage::Onboarding { step } => views::onboarding(self, ctx, step),
            Stage::Recovery { .. } => views::recovery(self, ctx),
            Stage::Unlock => views::unlock(self, ctx),
            Stage::Main => {
                self.layout(ctx);
                if let Some(m) = self.notice.take() {
                    self.notice = Some(m);
                    ctx.request_repaint_after(std::time::Duration::from_millis(2500));
                }
            }
        }

        // Toast the notice and the error at the bottom of the window.
        egui::TopBottomPanel::bottom("toasts").show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(n) = &self.notice {
                    ui.label(theme::accent("•"));
                    ui.label(egui::RichText::new(n).color(theme::TEXT));
                }
                if let Some(e) = &self.error {
                    ui.label(egui::RichText::new("•").color(theme::DANGER));
                    ui.label(egui::RichText::new(e).color(theme::DANGER));
                }
            });
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(vault) = self.vault.clone() {
            let v = vault.lock();
            let _ = v.audit("app.exit", "");
        }
    }
}

impl CairnApp {
    /// The main window: a sidebar and a content area.
    fn layout(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("nav")
            .exact_width(212.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(theme::SLATE_LIGHT)
                    .inner_margin(egui::Margin::symmetric(16, 18))
                    .stroke(egui::Stroke::NONE),
            )
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("◭")
                            .size(20.0)
                            .color(theme::AMBER),
                    );
                    ui.label(
                        egui::RichText::new("Cairn")
                            .size(17.0)
                            .color(theme::TEXT)
                            .strong(),
                    );
                });
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(&self.companion_name)
                        .size(12.0)
                        .color(theme::TEXT_FAINT),
                );
                ui.add_space(18.0);

                for tab in Tab::all() {
                    let selected = self.tab == tab;
                    let response = ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(format!("{}  {}", tab.icon(), tab.title()))
                                    .size(13.5)
                                    .color(if selected {
                                        theme::TEXT
                                    } else {
                                        theme::TEXT_DIM
                                    }),
                            )
                            .fill(if selected {
                                theme::SLATE_CARD
                            } else {
                                egui::Color32::TRANSPARENT
                            })
                            .stroke(egui::Stroke::NONE)
                            .min_size(egui::vec2(180.0, 30.0)),
                        )
                        .on_hover_text(tab.title());
                    if response.clicked() {
                        self.tab = tab;
                    }
                }

                ui.add_space(18.0);
                ui.separator();
                ui.add_space(8.0);
                if let Some(vault) = self.vault.clone() {
                    let v = vault.lock();
                    let atoms = v.atom_count().unwrap_or(0);
                    let sources = v.artifact_count().unwrap_or(0);
                    ui.label(theme::label("IN THIS VAULT"));
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(format!("{atoms}"))
                            .size(19.0)
                            .color(theme::AMBER)
                            .strong(),
                    );
                    ui.label(theme::label(&format!("memories · {sources} sources")));
                }
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("Apple Intelligence · on-device")
                        .size(10.5)
                        .color(theme::TEXT_FAINT),
                );
            });

        egui::TopBottomPanel::top("titlebar")
            .exact_height(52.0)
            .frame(
                egui::Frame::new()
                    .fill(theme::SLATE)
                    .inner_margin(egui::Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::title(self.tab.title()));
                        if self.tab == Tab::Cairn {
                            ui.label(theme::subtitle(&format!(
                                "with {}",
                                self.companion_name
                            )));
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::SLATE)
                    .inner_margin(egui::Margin::same(20)),
            )
            .show(ctx, |ui| match self.tab {
                Tab::Cairn => views::chat(self, ui),
                Tab::Vault => views::vault(self, ui),
                Tab::Memories => views::memories(self, ui),
                Tab::Patterns => views::patterns(self, ui),
                Tab::Exports => views::exports(self, ui),
                Tab::Settings => views::settings(self, ui),
            });
    }
}
