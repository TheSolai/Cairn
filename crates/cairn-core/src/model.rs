//! Cairn core — the domain of a private, portable memory.
//!
//! The types here implement the AI Memory Portability Standard v0.1 (published by
//! Konshus, `konshus.ai/ai-memory-portability-standard`) so that exports are
//! importable by other tools rather than being a private format.

use serde::{Deserialize, Serialize};

/// The kind of thing an atom asserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AtomKind {
    Fact,
    Preference,
    Relationship,
    Belief,
    Goal,
    Skill,
}

impl AtomKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            AtomKind::Fact => "fact",
            AtomKind::Preference => "preference",
            AtomKind::Relationship => "relationship",
            AtomKind::Belief => "belief",
            AtomKind::Goal => "goal",
            AtomKind::Skill => "skill",
        }
    }

    /// Parses a model-supplied kind string, defaulting to `fact`.
    ///
    /// The model will occasionally invent a kind — "decision", "habit", "trait" —
    /// so those are mapped onto the nearest canonical kind rather than discarded.
    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "preference" | "preferences" | "habit" | "habits" | "style" => AtomKind::Preference,
            "relationship" | "relationships" | "relation" | "person" | "people" => {
                AtomKind::Relationship
            }
            "belief" | "beliefs" | "trait" | "traits" | "value" | "values" | "opinion" => {
                AtomKind::Belief
            }
            "goal" | "goals" | "decision" | "decisions" | "plan" | "plans" | "project" => {
                AtomKind::Goal
            }
            "skill" | "skills" | "expertise" => AtomKind::Skill,
            _ => AtomKind::Fact,
        }
    }
}

/// Sensitivity label. These travel with the atom; they never get dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sensitivity {
    Public,
    Private,
    Medical,
    Financial,
    Legal,
}

impl Sensitivity {
    pub fn as_str(&self) -> &'static str {
        match self {
            Sensitivity::Public => "public",
            Sensitivity::Private => "private",
            Sensitivity::Medical => "medical",
            Sensitivity::Financial => "financial",
            Sensitivity::Legal => "legal",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "private" => Sensitivity::Private,
            "medical" | "health" => Sensitivity::Medical,
            "financial" | "money" => Sensitivity::Financial,
            "legal" => Sensitivity::Legal,
            _ => Sensitivity::Public,
        }
    }

    /// Whether this is a regulated category: medical, financial or legal.
    ///
    /// These are the atoms an ordinary export leaves out. `private` is *not* one of
    /// them — "private" means personal rather than regulated, and the whole point of
    /// a persona export is that the owner chooses who receives it.
    pub fn is_regulated(&self) -> bool {
        matches!(
            self,
            Sensitivity::Medical | Sensitivity::Financial | Sensitivity::Legal
        )
    }

    /// Whether the atom is marked private.
    pub fn is_private(&self) -> bool {
        !matches!(self, Sensitivity::Public)
    }
}

/// How an atom came to exist. `Inferred` requires provenance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Derivation {
    /// The subject said this directly.
    Stated,
    /// A model concluded this from artifacts.
    Inferred,
    /// Captured passively from behaviour.
    Observed,
}

impl Derivation {
    pub fn as_str(&self) -> &'static str {
        match self {
            Derivation::Stated => "stated",
            Derivation::Inferred => "inferred",
            Derivation::Observed => "observed",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "stated" => Derivation::Stated,
            "observed" => Derivation::Observed,
            _ => Derivation::Inferred,
        }
    }
}

/// The kind of raw source an artifact holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ArtifactKind {
    Chat,
    Document,
    Journal,
    Voice,
    Message,
    Email,
    Calendar,
}

impl ArtifactKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ArtifactKind::Chat => "chat",
            ArtifactKind::Document => "document",
            ArtifactKind::Journal => "journal",
            ArtifactKind::Voice => "voice",
            ArtifactKind::Message => "message",
            ArtifactKind::Email => "email",
            ArtifactKind::Calendar => "calendar",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "chat" | "conversation" => ArtifactKind::Chat,
            "journal" => ArtifactKind::Journal,
            "voice" | "audio" => ArtifactKind::Voice,
            "message" => ArtifactKind::Message,
            "email" => ArtifactKind::Email,
            "calendar" => ArtifactKind::Calendar,
            _ => ArtifactKind::Document,
        }
    }
}

/// The human the vault belongs to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Subject {
    pub subject_id: String,
    pub display_name: String,
    pub locale: String,
    /// The name the user gave their companion.
    pub companion_name: String,
    pub created_at: String,
}

/// Where an atom came from.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Provenance {
    pub derivation: Derivation,
    #[serde(default)]
    pub artifact_ids: Vec<String>,
    pub extractor: String,
    #[serde(default)]
    pub human_reviewed: bool,
}

impl Default for Derivation {
    fn default() -> Self {
        Derivation::Inferred
    }
}

/// One small, sourced memory. The atomic unit of the whole product.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Atom {
    pub atom_id: String,
    pub kind: AtomKind,
    pub text: String,
    pub confidence: f64,
    pub sensitivity: Sensitivity,
    /// When the fact became true.
    pub valid_from: String,
    /// When the fact stopped being true. `None` means "still true".
    pub valid_to: Option<String>,
    pub created_at: String,
    pub provenance: Provenance,
    /// Hidden atoms stay in the vault but are excluded from retrieval and export.
    #[serde(default)]
    pub hidden: bool,
    /// Set when this atom was retired and superseded by another.
    #[serde(default)]
    pub superseded_by: Option<String>,
}

impl Atom {
    /// Whether this atom counts as current (not retired, not superseded).
    pub fn is_current(&self) -> bool {
        self.valid_to.is_none() && self.superseded_by.is_none()
    }

    /// Whether the atom was true at a given RFC3339 timestamp.
    pub fn is_current_at(&self, at: &str) -> bool {
        let from_ok = self.valid_from.as_str() <= at;
        let to_ok = self.valid_to.as_ref().map(|t| t.as_str() > at).unwrap_or(true);
        from_ok && to_ok
    }
}

/// A raw source: a chat, a document, a journal entry, a voice memo.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Artifact {
    pub artifact_id: String,
    pub kind: ArtifactKind,
    pub title: String,
    pub body: String,
    pub captured_at: String,
    /// e.g. `chatgpt-export`, `claude-projects`, `manual`
    pub source: String,
    /// Atom ids derived from this artifact.
    #[serde(default)]
    pub atom_ids: Vec<String>,
    /// Private-mode artifacts are excluded from ordinary exports.
    #[serde(default)]
    pub private: bool,
    /// SHA-256 of the body, used to skip re-importing the same file.
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub bytes: u64,
}

/// A theme across atoms. Never asserts anything a member atom does not support.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pattern {
    pub pattern_id: String,
    pub title: String,
    pub summary: String,
    pub atom_ids: Vec<String>,
    pub created_at: String,
}

/// A message in the conversation with the companion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub role: String,
    pub text: String,
    /// Atoms that grounded this answer.
    #[serde(default)]
    pub atom_refs: Vec<String>,
    pub created_at: String,
}

/// An append-only record of every mutation, export and deletion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: i64,
    pub action: String,
    pub detail: String,
    pub created_at: String,
}

/// The four trust levels. Each is a different audience, not a different length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportTier {
    /// ~300 words. The everyday default.
    Whisper,
    /// 1–2 pages. For deep work.
    Briefing,
    /// Everything. For tools you trust completely.
    FullMirror,
    /// Clinician- or lawyer-facing.
    CrisisHandoff,
}

impl ExportTier {
    pub fn title(&self) -> &'static str {
        match self {
            ExportTier::Whisper => "Whisper",
            ExportTier::Briefing => "Briefing",
            ExportTier::FullMirror => "Full Mirror",
            ExportTier::CrisisHandoff => "Crisis Handoff",
        }
    }

    pub fn audience(&self) -> &'static str {
        match self {
            ExportTier::Whisper => "Everyday default. Enough for any AI to feel like it knows you.",
            ExportTier::Briefing => "Deep work. Writing, strategy, a coach.",
            ExportTier::FullMirror => "Tools you trust completely. Use rarely.",
            ExportTier::CrisisHandoff => "A doctor, therapist, lawyer or executor. When you cannot speak.",
        }
    }

    pub fn all() -> [ExportTier; 4] {
        [
            ExportTier::Whisper,
            ExportTier::Briefing,
            ExportTier::FullMirror,
            ExportTier::CrisisHandoff,
        ]
    }
}

/// Current wall-clock time as RFC3339.
pub fn now_rfc3339() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_string())
}

/// A short opaque id with a prefix.
pub fn new_id(prefix: &str) -> String {
    format!("{prefix}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atom_current_at_respects_validity_window() {
        let mut atom = Atom {
            atom_id: "A-1".into(),
            kind: AtomKind::Fact,
            text: "x".into(),
            confidence: 0.9,
            sensitivity: Sensitivity::Public,
            valid_from: "2025-01-01T00:00:00Z".into(),
            valid_to: Some("2026-01-01T00:00:00Z".into()),
            created_at: "2025-01-01T00:00:00Z".into(),
            provenance: Provenance::default(),
            hidden: false,
            superseded_by: None,
        };
        assert!(atom.is_current_at("2025-06-01T00:00:00Z"));
        assert!(!atom.is_current_at("2026-06-01T00:00:00Z"));
        assert!(!atom.is_current_at("2024-01-01T00:00:00Z"));
        atom.valid_to = None;
        assert!(atom.is_current_at("2030-01-01T00:00:00Z"));
    }

    #[test]
    fn kinds_parse_leniently() {
        assert_eq!(AtomKind::parse("Relationship"), AtomKind::Relationship);
        assert_eq!(AtomKind::parse("nonsense"), AtomKind::Fact);
        assert_eq!(Sensitivity::parse("Health"), Sensitivity::Medical);
    }
}
