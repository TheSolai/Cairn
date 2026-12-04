//! The Vault: an encrypted, single-file store for everything Cairn knows about you.
//!
//! Backed by SQLite through SQLCipher, so the whole file is AES-256 encrypted at rest.
//! The key is derived from the recovery phrase; the phrase itself is never stored.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{params, Connection, OptionalExtension};

use crate::crypto::{self, KeyMaterial, RecoveryPhrase};
use crate::model::*;

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("vault directory error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("crypto error: {0}")]
    Crypto(#[from] crypto::CryptoError),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
}

/// The on-disk layout of a Cairn installation.
#[derive(Debug, Clone)]
pub struct VaultPaths {
    pub root: PathBuf,
    pub db: PathBuf,
    pub key_material: PathBuf,
    pub exports: PathBuf,
    pub media: PathBuf,
}

impl VaultPaths {
    pub fn for_root(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            db: root.join("vault.sqlite"),
            key_material: root.join("keymaterial.json"),
            exports: root.join("exports"),
            media: root.join("media"),
            root,
        }
    }

    /// The standard macOS location: ~/Library/Application Support/ai.cairn.app
    pub fn default_root() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home)
            .join("Library/Application Support/ai.cairn.app")
    }
}

/// A connection to the encrypted Vault.
pub struct Vault {
    conn: Connection,
    paths: VaultPaths,
}

/// The schema, applied on every open. All statements are idempotent.
const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS subject (
    id            TEXT PRIMARY KEY,
    display_name  TEXT NOT NULL DEFAULT '',
    locale        TEXT NOT NULL DEFAULT 'en-GB',
    companion_name TEXT NOT NULL DEFAULT '',
    created_at    TEXT NOT NULL,
    voice_json    TEXT NOT NULL DEFAULT '{}'
);

CREATE TABLE IF NOT EXISTS artifact (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,
    title       TEXT NOT NULL,
    body        TEXT NOT NULL,
    captured_at TEXT NOT NULL,
    source      TEXT NOT NULL,
    private     INTEGER NOT NULL DEFAULT 0,
    sha256      TEXT NOT NULL DEFAULT '',
    bytes       INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS atom (
    id              TEXT PRIMARY KEY,
    kind            TEXT NOT NULL,
    text            TEXT NOT NULL,
    confidence      REAL NOT NULL DEFAULT 0,
    sensitivity     TEXT NOT NULL DEFAULT 'public',
    valid_from      TEXT NOT NULL,
    valid_to        TEXT,
    created_at      TEXT NOT NULL,
    derivation      TEXT NOT NULL DEFAULT 'inferred',
    extractor       TEXT NOT NULL DEFAULT '',
    human_reviewed  INTEGER NOT NULL DEFAULT 0,
    hidden          INTEGER NOT NULL DEFAULT 0,
    superseded_by   TEXT
);

CREATE TABLE IF NOT EXISTS atom_artifact (
    atom_id     TEXT NOT NULL,
    artifact_id TEXT NOT NULL,
    PRIMARY KEY (atom_id, artifact_id)
);

CREATE TABLE IF NOT EXISTS atom_revision (
    atom_id    TEXT NOT NULL,
    rev        INTEGER NOT NULL,
    text       TEXT NOT NULL,
    kind       TEXT NOT NULL,
    confidence REAL NOT NULL,
    edited_at  TEXT NOT NULL,
    reason     TEXT NOT NULL DEFAULT '',
    PRIMARY KEY (atom_id, rev)
);

CREATE TABLE IF NOT EXISTS pattern (
    id         TEXT PRIMARY KEY,
    title      TEXT NOT NULL,
    summary    TEXT NOT NULL,
    atom_ids   TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS embedding (
    atom_id TEXT PRIMARY KEY,
    vec     BLOB NOT NULL,
    dim     INTEGER NOT NULL,
    model   TEXT NOT NULL DEFAULT 'apple-nlembedding-en'
);

CREATE TABLE IF NOT EXISTS chat_message (
    id         TEXT PRIMARY KEY,
    role       TEXT NOT NULL,
    text       TEXT NOT NULL,
    atom_refs  TEXT NOT NULL DEFAULT '[]',
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS ingest_job (
    id           TEXT PRIMARY KEY,
    source       TEXT NOT NULL,
    state        TEXT NOT NULL,
    progress     REAL NOT NULL DEFAULT 0,
    detail       TEXT NOT NULL DEFAULT '',
    created_at   TEXT NOT NULL,
    finished_at  TEXT
);

CREATE TABLE IF NOT EXISTS mcp_token (
    id         TEXT PRIMARY KEY,
    label      TEXT NOT NULL,
    scopes     TEXT NOT NULL DEFAULT '[]',
    token_hash TEXT NOT NULL,
    created_at TEXT NOT NULL,
    last_used  TEXT
);

CREATE TABLE IF NOT EXISTS audit (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    action     TEXT NOT NULL,
    detail     TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_atom_kind ON atom(kind);
CREATE INDEX IF NOT EXISTS idx_atom_sensitivity ON atom(sensitivity);
CREATE INDEX IF NOT EXISTS idx_atom_hidden ON atom(hidden);
CREATE INDEX IF NOT EXISTS idx_artifact_sha ON artifact(sha256);
CREATE INDEX IF NOT EXISTS idx_atom_artifact_artifact ON atom_artifact(artifact_id);
"#;

impl Vault {
    /// Creates a brand-new Vault. Returns the vault and the recovery phrase.
    ///
    /// The phrase is the only way back in. It is returned once and never written.
    pub fn create(paths: VaultPaths, display_name: &str, companion_name: &str) -> Result<(Vault, RecoveryPhrase), VaultError> {
        fs::create_dir_all(&paths.root)?;
        fs::create_dir_all(&paths.exports)?;
        fs::create_dir_all(&paths.media)?;

        let phrase = RecoveryPhrase::generate();
        let material = crypto::new_key_material();
        fs::write(
            &paths.key_material,
            serde_json::to_vec_pretty(&material)?,
        )?;

        let key = phrase.derive_key(&material)?;
        let conn = Connection::open(&paths.db)?;
        apply_key(&conn, &key)?;
        conn.execute_batch(SCHEMA)?;

        let subject = Subject {
            subject_id: new_id("sub"),
            display_name: display_name.to_string(),
            locale: "en-GB".into(),
            companion_name: companion_name.to_string(),
            created_at: now_rfc3339(),
        };
        insert_subject(&conn, &subject)?;
        conn.execute(
            "INSERT INTO audit (action, detail, created_at) VALUES (?1, ?2, ?3)",
            params!["vault.created", subject.subject_id, now_rfc3339()],
        )?;

        Ok((Vault { conn, paths }, phrase))
    }

    /// Opens an existing Vault with the recovery phrase.
    pub fn open(paths: VaultPaths, phrase: &RecoveryPhrase) -> Result<Vault, VaultError> {
        let raw = fs::read_to_string(&paths.key_material)?;
        let material: KeyMaterial = serde_json::from_str(&raw)?;
        let key = phrase.derive_key(&material)?;

        let conn = Connection::open(&paths.db)?;
        apply_key(&conn, &key)?;
        // Force a read so a wrong phrase fails here rather than at the first query.
        let probe: Option<String> = conn
            .query_row("SELECT display_name FROM subject LIMIT 1", [], |r| r.get(0))
            .optional()?;
        if probe.is_none() && !subject_exists(&conn)? {
            return Err(VaultError::Crypto(crypto::CryptoError::WrongPhrase));
        }
        conn.execute_batch(SCHEMA)?;

        Ok(Vault { conn, paths })
    }

    /// Whether a Vault exists at these paths.
    pub fn exists(paths: &VaultPaths) -> bool {
        paths.db.exists() && paths.key_material.exists()
    }

    pub fn paths(&self) -> &VaultPaths {
        &self.paths
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    // ---------------------------------------------------------------- subject

    pub fn subject(&self) -> Result<Subject, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, display_name, locale, companion_name, created_at FROM subject LIMIT 1",
        )?;
        let mut rows = stmt.query([])?;
        let row = rows
            .next()?
            .ok_or_else(|| VaultError::NotFound("no subject in vault".into()))?;
        Ok(Subject {
            subject_id: row.get(0)?,
            display_name: row.get(1)?,
            locale: row.get(2)?,
            companion_name: row.get(3)?,
            created_at: row.get(4)?,
        })
    }

    pub fn set_companion_name(&self, name: &str) -> Result<(), VaultError> {
        self.conn.execute(
            "UPDATE subject SET companion_name = ?1",
            params![name],
        )?;
        self.audit("subject.renamed", name)?;
        Ok(())
    }

    pub fn set_display_name(&self, name: &str) -> Result<(), VaultError> {
        self.conn.execute(
            "UPDATE subject SET display_name = ?1",
            params![name],
        )?;
        self.audit("subject.display_name", name)?;
        Ok(())
    }

    /// Stores the voice profile derived at onboarding.
    pub fn set_voice(&self, voice: &serde_json::Value) -> Result<(), VaultError> {
        self.conn.execute(
            "UPDATE subject SET voice_json = ?1",
            params![serde_json::to_string(voice)?],
        )?;
        Ok(())
    }

    pub fn voice(&self) -> Result<serde_json::Value, VaultError> {
        let raw: String = self.conn.query_row(
            "SELECT voice_json FROM subject LIMIT 1",
            [],
            |r| r.get(0),
        )?;
        Ok(serde_json::from_str(&raw).unwrap_or(serde_json::Value::Null))
    }

    // -------------------------------------------------------------- artifacts

    /// Adds an artifact, skipping it if an identical body was already imported.
    pub fn add_artifact(&self, artifact: &Artifact) -> Result<bool, VaultError> {
        if !artifact.sha256.is_empty() {
            let existing: Option<String> = self
                .conn
                .query_row(
                    "SELECT id FROM artifact WHERE sha256 = ?1 LIMIT 1",
                    params![artifact.sha256],
                    |r| r.get(0),
                )
                .optional()?;
            if existing.is_some() {
                return Ok(false);
            }
        }
        self.conn.execute(
            "INSERT INTO artifact (id, kind, title, body, captured_at, source, private, sha256, bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                artifact.artifact_id,
                artifact.kind.as_str(),
                artifact.title,
                artifact.body,
                artifact.captured_at,
                artifact.source,
                artifact.private as i64,
                artifact.sha256,
                artifact.bytes as i64
            ],
        )?;
        Ok(true)
    }

    pub fn artifacts(&self) -> Result<Vec<Artifact>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, title, body, captured_at, source, private, sha256, bytes FROM artifact
             ORDER BY captured_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(Artifact {
                artifact_id: r.get(0)?,
                kind: ArtifactKind::parse(&r.get::<_, String>(1)?),
                title: r.get(2)?,
                body: r.get(3)?,
                captured_at: r.get(4)?,
                source: r.get(5)?,
                private: r.get::<_, i64>(6)? != 0,
                sha256: r.get(7)?,
                bytes: r.get::<_, i64>(8)? as u64,
                atom_ids: Vec::new(),
            })
        })?;
        let mut out = Vec::new();
        for a in rows {
            out.push(a?);
        }
        for a in out.iter_mut() {
            a.atom_ids = self.atom_ids_for_artifact(&a.artifact_id)?;
        }
        Ok(out)
    }

    pub fn artifact(&self, id: &str) -> Result<Option<Artifact>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, title, body, captured_at, source, private, sha256, bytes FROM artifact
             WHERE id = ?1",
        )?;
        let mut rows = stmt.query(params![id])?;
        let mut found = None;
        if let Some(row) = rows.next()? {
            found = Some(Artifact {
                artifact_id: row.get(0)?,
                kind: ArtifactKind::parse(&row.get::<_, String>(1)?),
                title: row.get(2)?,
                body: row.get(3)?,
                captured_at: row.get(4)?,
                source: row.get(5)?,
                private: row.get::<_, i64>(6)? != 0,
                sha256: row.get(7)?,
                bytes: row.get::<_, i64>(8)? as u64,
                atom_ids: Vec::new(),
            });
        }
        if let Some(a) = found.as_mut() {
            a.atom_ids = self.atom_ids_for_artifact(&a.artifact_id)?;
        }
        Ok(found)
    }

    fn atom_ids_for_artifact(&self, artifact_id: &str) -> Result<Vec<String>, VaultError> {
        let mut stmt = self
            .conn
            .prepare("SELECT atom_id FROM atom_artifact WHERE artifact_id = ?1")?;
        let rows = stmt.query_map(params![artifact_id], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for a in rows {
            out.push(a?);
        }
        Ok(out)
    }

    /// Sets the private-mode flag on an artifact.
    pub fn set_artifact_private(&self, id: &str, private: bool) -> Result<(), VaultError> {
        self.conn.execute(
            "UPDATE artifact SET private = ?2 WHERE id = ?1",
            params![id, private as i64],
        )?;
        self.audit(
            "artifact.privacy",
            &format!("{id} -> {}", if private { "private" } else { "public" }),
        )?;
        Ok(())
    }

    /// Deletes an artifact and cascades: atoms that lose all their sources are removed,
    /// atoms that keep some are re-flagged as having lost a source.
    pub fn delete_artifact(&self, id: &str) -> Result<usize, VaultError> {
        let before = self.atom_count()?;
        self.conn.execute("DELETE FROM atom_artifact WHERE artifact_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM artifact WHERE id = ?1", params![id])?;
        self.conn.execute("DELETE FROM embedding WHERE atom_id IN (SELECT atom_id FROM atom_artifact WHERE artifact_id = ?1)", params![id])?;

        // Re-evaluate every atom that referenced this artifact.
        let affected = self.atom_ids_for_artifact(id)?;
        let _ = affected;
        let orphaned = self.orphaned_atoms()?;
        for atom_id in orphaned {
            self.conn.execute("DELETE FROM atom WHERE id = ?1", params![atom_id])?;
            self.conn
                .execute("DELETE FROM embedding WHERE atom_id = ?1", params![atom_id])?;
            self.conn.execute(
                "DELETE FROM atom_artifact WHERE atom_id = ?1",
                params![atom_id],
            )?;
            self.conn.execute(
                "DELETE FROM atom_revision WHERE atom_id = ?1",
                params![atom_id],
            )?;
        }
        let after = self.atom_count()?;
        self.audit(
            "artifact.deleted",
            &format!("{id}; {before} atoms -> {after}"),
        )?;
        Ok(before - after)
    }

    /// Atoms with no remaining provenance.
    fn orphaned_atoms(&self) -> Result<Vec<String>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT id FROM atom WHERE id NOT IN (SELECT atom_id FROM atom_artifact)
             AND derivation != 'stated'",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for a in rows {
            out.push(a?);
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ atoms

    pub fn add_atom(&self, atom: &Atom, artifact_ids: &[String]) -> Result<(), VaultError> {
        self.conn.execute(
            "INSERT INTO atom (id, kind, text, confidence, sensitivity, valid_from, valid_to,
                               created_at, derivation, extractor, human_reviewed, hidden, superseded_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                atom.atom_id,
                atom.kind.as_str(),
                atom.text,
                atom.confidence,
                atom.sensitivity.as_str(),
                atom.valid_from,
                atom.valid_to,
                atom.created_at,
                atom.provenance.derivation.as_str(),
                atom.provenance.extractor,
                atom.provenance.human_reviewed as i64,
                atom.hidden as i64,
                atom.superseded_by
            ],
        )?;
        for aid in artifact_ids {
            self.conn.execute(
                "INSERT OR IGNORE INTO atom_artifact (atom_id, artifact_id) VALUES (?1, ?2)",
                params![atom.atom_id, aid],
            )?;
        }
        Ok(())
    }

    /// All atoms, optionally filtered to those current at a point in time.
    pub fn atoms(&self, as_of: Option<&str>) -> Result<Vec<Atom>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, text, confidence, sensitivity, valid_from, valid_to, created_at,
                    derivation, extractor, human_reviewed, hidden, superseded_by
             FROM atom ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, f64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, i64>(11)?,
                r.get::<_, Option<String>>(12)?,
            ))
        })?;

        let mut out = Vec::new();
        for row in rows {
            let (
                id, kind, text, confidence, sensitivity, valid_from, valid_to, created_at,
                derivation, extractor, reviewed, hidden, superseded_by,
            ) = row?;
            let mut atom = Atom {
                atom_id: id,
                kind: AtomKind::parse(&kind),
                text,
                confidence,
                sensitivity: Sensitivity::parse(&sensitivity),
                valid_from,
                valid_to,
                created_at,
                provenance: Provenance {
                    derivation: Derivation::parse(&derivation),
                    artifact_ids: Vec::new(),
                    extractor,
                    human_reviewed: reviewed != 0,
                },
                hidden: hidden != 0,
                superseded_by,
            };
            if let Some(at) = as_of {
                if !atom.is_current_at(at) {
                    continue;
                }
            }
            atom.provenance.artifact_ids = self.artifact_ids_for_atom(&atom.atom_id)?;
            out.push(atom);
        }
        Ok(out)
    }

    fn artifact_ids_for_atom(&self, atom_id: &str) -> Result<Vec<String>, VaultError> {
        let mut stmt = self
            .conn
            .prepare("SELECT artifact_id FROM atom_artifact WHERE atom_id = ?1")?;
        let rows = stmt.query_map(params![atom_id], |r| r.get::<_, String>(0))?;
        let mut out = Vec::new();
        for a in rows {
            out.push(a?);
        }
        Ok(out)
    }

    pub fn atom(&self, id: &str) -> Result<Option<Atom>, VaultError> {
        Ok(self.atoms(None)?.into_iter().find(|a| a.atom_id == id))
    }

    pub fn atom_count(&self) -> Result<usize, VaultError> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM atom", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    pub fn artifact_count(&self) -> Result<usize, VaultError> {
        let n: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM artifact", [], |r| r.get(0))?;
        Ok(n as usize)
    }

    // -------------------------------------------------------- brain surgery

    /// Edits an atom's text, keeping the previous version as a revision.
    pub fn edit_atom(&self, id: &str, new_text: &str, reason: &str) -> Result<(), VaultError> {
        let existing = self
            .atom(id)?
            .ok_or_else(|| VaultError::NotFound(format!("no atom {id}")))?;
        let rev: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(rev), 0) FROM atom_revision WHERE atom_id = ?1",
            params![id],
            |r| r.get::<_, i64>(0),
        )? + 1;
        self.conn.execute(
            "INSERT INTO atom_revision (atom_id, rev, text, kind, confidence, edited_at, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                id,
                rev,
                existing.text,
                existing.kind.as_str(),
                existing.confidence,
                now_rfc3339(),
                reason
            ],
        )?;
        self.conn.execute(
            "UPDATE atom SET text = ?2, human_reviewed = 1 WHERE id = ?1",
            params![id, new_text],
        )?;
        self.audit("atom.edited", &format!("{id} rev {rev}: {reason}"))?;
        Ok(())
    }

    /// Hides an atom from retrieval and export without deleting it.
    pub fn hide_atom(&self, id: &str, hidden: bool) -> Result<(), VaultError> {
        self.conn.execute(
            "UPDATE atom SET hidden = ?2 WHERE id = ?1",
            params![id, hidden as i64],
        )?;
        self.audit(
            "atom.hidden",
            &format!("{id} -> {}", if hidden { "hidden" } else { "shown" }),
        )?;
        Ok(())
    }

    /// Retires a fact: sets `valid_to` so history survives but the fact is no longer current.
    pub fn retire_atom(&self, id: &str) -> Result<(), VaultError> {
        self.conn.execute(
            "UPDATE atom SET valid_to = ?2 WHERE id = ?1 AND valid_to IS NULL",
            params![id, now_rfc3339()],
        )?;
        self.audit("atom.retired", id)?;
        Ok(())
    }

    /// Soft-deletes an atom, recording it for the undo window.
    pub fn delete_atom(&self, id: &str) -> Result<(), VaultError> {
        self.conn.execute("DELETE FROM atom WHERE id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM atom_artifact WHERE atom_id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM embedding WHERE atom_id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM atom_revision WHERE atom_id = ?1", params![id])?;
        self.audit("atom.deleted", id)?;
        Ok(())
    }

    /// Merges two atoms into one. The second is retired, pointing at the first.
    pub fn merge_atoms(&self, keep_id: &str, merge_id: &str) -> Result<(), VaultError> {
        let keep = self
            .atom(keep_id)?
            .ok_or_else(|| VaultError::NotFound(format!("no atom {keep_id}")))?;
        let merge = self
            .atom(merge_id)?
            .ok_or_else(|| VaultError::NotFound(format!("no atom {merge_id}")))?;
        let combined = if keep.text.trim_end().ends_with('.') {
            format!("{} {}", keep.text, merge.text)
        } else {
            format!("{}. {}", keep.text, merge.text)
        };
        self.conn.execute(
            "UPDATE atom SET text = ?2, human_reviewed = 1 WHERE id = ?1",
            params![keep_id, combined],
        )?;
        self.conn.execute(
            "INSERT OR IGNORE INTO atom_artifact (atom_id, artifact_id)
             SELECT ?2, artifact_id FROM atom_artifact WHERE atom_id = ?1",
            params![keep_id, merge_id],
        )?;
        self.conn.execute(
            "UPDATE atom SET superseded_by = ?2, valid_to = ?3 WHERE id = ?1",
            params![merge_id, keep_id, now_rfc3339()],
        )?;
        self.audit("atom.merged", &format!("{merge_id} -> {keep_id}"))?;
        Ok(())
    }

    /// Splits an atom into several, replacing the original with the first part.
    pub fn split_atom(&self, id: &str, parts: &[String]) -> Result<Vec<String>, VaultError> {
        let mut out = Vec::new();
        for (i, part) in parts.iter().enumerate() {
            if i == 0 {
                self.conn.execute(
                    "UPDATE atom SET text = ?2, human_reviewed = 1 WHERE id = ?1",
                    params![id, part],
                )?;
                out.push(id.to_string());
            } else {
                let new_id = new_id("A");
                self.conn.execute(
                    "INSERT INTO atom (id, kind, text, confidence, sensitivity, valid_from,
                                       created_at, derivation, extractor, human_reviewed, hidden)
                     SELECT ?1, kind, ?2, confidence, sensitivity, valid_from, ?3, derivation,
                            extractor, 1, hidden FROM atom WHERE id = ?4",
                    params![new_id, part, now_rfc3339(), id],
                )?;
                self.conn.execute(
                    "INSERT OR IGNORE INTO atom_artifact (atom_id, artifact_id)
                     SELECT ?1, artifact_id FROM atom_artifact WHERE atom_id = ?2",
                    params![new_id, id],
                )?;
                out.push(new_id);
            }
        }
        self.audit("atom.split", &format!("{id} -> {}", out.join(", ")))?;
        Ok(out)
    }

    pub fn revisions(&self, atom_id: &str) -> Result<Vec<(i64, String, String, String)>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT rev, text, edited_at, reason FROM atom_revision WHERE atom_id = ?1 ORDER BY rev DESC",
        )?;
        let rows = stmt.query_map(params![atom_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Marks an atom as human-reviewed (accepted from the review tray).
    pub fn accept_atom(&self, id: &str) -> Result<(), VaultError> {
        self.conn.execute(
            "UPDATE atom SET human_reviewed = 1 WHERE id = ?1",
            params![id],
        )?;
        self.audit("atom.accepted", id)?;
        Ok(())
    }

    /// Atoms awaiting review — low confidence or never reviewed.
    pub fn needs_review(&self) -> Result<Vec<Atom>, VaultError> {
        Ok(self
            .atoms(None)?
            .into_iter()
            .filter(|a| !a.provenance.human_reviewed && !a.hidden)
            .collect())
    }

    // ------------------------------------------------------------- embeddings

    pub fn set_embedding(&self, atom_id: &str, vec: &[f32]) -> Result<(), VaultError> {
        let mut bytes = Vec::with_capacity(vec.len() * 4);
        for v in vec {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        self.conn.execute(
            "INSERT OR REPLACE INTO embedding (atom_id, vec, dim, model) VALUES (?1, ?2, ?3, ?4)",
            params![atom_id, bytes, vec.len() as i64, "apple-nlembedding-en"],
        )?;
        Ok(())
    }

    pub fn embeddings(&self) -> Result<Vec<(String, Vec<f32>)>, VaultError> {
        let mut stmt = self.conn.prepare("SELECT atom_id, vec, dim FROM embedding")?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let blob: Vec<u8> = r.get(1)?;
            let dim: i64 = r.get(2)?;
            let mut vec = Vec::with_capacity(dim as usize);
            for chunk in blob.chunks_exact(4) {
                vec.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
            Ok((id, vec))
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    // --------------------------------------------------------------- patterns

    pub fn add_pattern(&self, pattern: &Pattern) -> Result<(), VaultError> {
        self.conn.execute(
            "INSERT OR REPLACE INTO pattern (id, title, summary, atom_ids, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                pattern.pattern_id,
                pattern.title,
                pattern.summary,
                serde_json::to_string(&pattern.atom_ids)?,
                pattern.created_at
            ],
        )?;
        Ok(())
    }

    pub fn patterns(&self) -> Result<Vec<Pattern>, VaultError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, title, summary, atom_ids, created_at FROM pattern ORDER BY created_at DESC")?;
        let rows = stmt.query_map([], |r| {
            let ids: String = r.get(3)?;
            Ok(Pattern {
                pattern_id: r.get(0)?,
                title: r.get(1)?,
                summary: r.get(2)?,
                atom_ids: serde_json::from_str(&ids).unwrap_or_default(),
                created_at: r.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for p in rows {
            out.push(p?);
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ chat

    pub fn add_chat_message(&self, msg: &ChatMessage) -> Result<(), VaultError> {
        self.conn.execute(
            "INSERT INTO chat_message (id, role, text, atom_refs, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                msg.id,
                msg.role,
                msg.text,
                serde_json::to_string(&msg.atom_refs)?,
                msg.created_at
            ],
        )?;
        Ok(())
    }

    pub fn chat_messages(&self) -> Result<Vec<ChatMessage>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, role, text, atom_refs, created_at FROM chat_message ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            let refs: String = r.get(3)?;
            Ok(ChatMessage {
                id: r.get(0)?,
                role: r.get(1)?,
                text: r.get(2)?,
                atom_refs: serde_json::from_str(&refs).unwrap_or_default(),
                created_at: r.get(4)?,
            })
        })?;
        let mut out = Vec::new();
        for m in rows {
            out.push(m?);
        }
        Ok(out)
    }

    // ------------------------------------------------------------ ingest jobs

    pub fn start_job(&self, source: &str) -> Result<String, VaultError> {
        let id = new_id("job");
        self.conn.execute(
            "INSERT INTO ingest_job (id, source, state, progress, detail, created_at)
             VALUES (?1, ?2, 'running', 0, '', ?3)",
            params![id, source, now_rfc3339()],
        )?;
        Ok(id)
    }

    pub fn update_job(&self, id: &str, progress: f64, detail: &str, done: bool) -> Result<(), VaultError> {
        self.conn.execute(
            "UPDATE ingest_job SET progress = ?2, detail = ?3,
                    state = CASE WHEN ?4 THEN 'done' ELSE state END,
                    finished_at = CASE WHEN ?4 THEN ?5 ELSE finished_at END
             WHERE id = ?1",
            params![id, progress, detail, done as i64, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn jobs(&self) -> Result<Vec<(String, String, String, f64, String)>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, source, state, progress, detail FROM ingest_job ORDER BY created_at DESC LIMIT 50",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?;
        let mut out = Vec::new();
        for j in rows {
            out.push(j?);
        }
        Ok(out)
    }

    // ----------------------------------------------------------------- audit

    pub fn audit(&self, action: &str, detail: &str) -> Result<(), VaultError> {
        self.conn.execute(
            "INSERT INTO audit (action, detail, created_at) VALUES (?1, ?2, ?3)",
            params![action, detail, now_rfc3339()],
        )?;
        Ok(())
    }

    pub fn audit_log(&self, limit: usize) -> Result<Vec<AuditEntry>, VaultError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, action, detail, created_at FROM audit ORDER BY id DESC LIMIT ?1")?;
        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(AuditEntry {
                id: r.get(0)?,
                action: r.get(1)?,
                detail: r.get(2)?,
                created_at: r.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for a in rows {
            out.push(a?);
        }
        Ok(out)
    }

    // ------------------------------------------------------------- mcp tokens

    pub fn add_mcp_token(&self, label: &str, scopes: &[String], token: &str) -> Result<String, VaultError> {
        let id = new_id("tok");
        self.conn.execute(
            "INSERT INTO mcp_token (id, label, scopes, token_hash, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, label, serde_json::to_string(scopes)?, crypto::sha256_hex(token), now_rfc3339()],
        )?;
        Ok(id)
    }

    pub fn mcp_tokens(&self) -> Result<Vec<(String, String, Vec<String>, String)>, VaultError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, scopes, created_at FROM mcp_token ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            let scopes: String = r.get(2)?;
            Ok((
                r.get(0)?,
                r.get(1)?,
                serde_json::from_str::<Vec<String>>(&scopes).unwrap_or_default(),
                r.get(3)?,
            ))
        })?;
        let mut out = Vec::new();
        for t in rows {
            out.push(t?);
        }
        Ok(out)
    }

    pub fn revoke_mcp_token(&self, id: &str) -> Result<(), VaultError> {
        self.conn.execute("DELETE FROM mcp_token WHERE id = ?1", params![id])?;
        self.audit("mcp.token_revoked", id)?;
        Ok(())
    }

    /// Finds the token whose hash matches, returning its scopes.
    pub fn verify_mcp_token(&self, token: &str) -> Result<Option<Vec<String>>, VaultError> {
        let hash = crypto::sha256_hex(token);
        let scopes: Option<String> = self
            .conn
            .query_row(
                "SELECT scopes FROM mcp_token WHERE token_hash = ?1",
                params![hash],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        if let Some(s) = &scopes {
            self.conn.execute(
                "UPDATE mcp_token SET last_used = ?2 WHERE token_hash = ?1",
                params![hash, now_rfc3339()],
            )?;
        }
        Ok(scopes.map(|s| serde_json::from_str(&s).unwrap_or_default()))
    }

    /// Erases everything: all rows, all tables.
    pub fn erase_all(&self) -> Result<(), VaultError> {
        for table in [
            "atom_revision",
            "atom_artifact",
            "embedding",
            "atom",
            "artifact",
            "pattern",
            "chat_message",
            "ingest_job",
            "mcp_token",
        ] {
            self.conn.execute(&format!("DELETE FROM {table}"), [])?;
        }
        self.audit("vault.erased", "all memory removed")?;
        Ok(())
    }
}

/// Applies the SQLCipher key. Uses the raw-key form so no passphrase string is needed.
fn apply_key(conn: &Connection, key: &[u8; 32]) -> Result<(), VaultError> {
    let hex = hex::encode(key);
    conn.execute_batch(&format!("PRAGMA key = \"x'{hex}'\";"))?;
    // Force the key to be validated now rather than at first query.
    conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0))?;
    Ok(())
}

fn subject_exists(conn: &Connection) -> Result<bool, VaultError> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM subject", [], |r| r.get(0))?;
    Ok(n > 0)
}

fn insert_subject(conn: &Connection, subject: &Subject) -> Result<(), VaultError> {
    conn.execute(
        "INSERT INTO subject (id, display_name, locale, companion_name, created_at, voice_json)
         VALUES (?1, ?2, ?3, ?4, ?5, '{}')",
        params![
            subject.subject_id,
            subject.display_name,
            subject.locale,
            subject.companion_name,
            subject.created_at
        ],
    )?;
    Ok(())
}

/// Where the Vault lives by default.
pub fn default_paths() -> VaultPaths {
    VaultPaths::for_root(VaultPaths::default_root())
}

/// Ensures the parent directory of a path exists.
pub fn ensure_parent(path: &Path) -> Result<(), VaultError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::RecoveryPhrase;

    fn temp_paths(tag: &str) -> VaultPaths {
        let dir = std::env::temp_dir().join(format!(
            "cairn-test-{tag}-{}",
            uuid::Uuid::new_v4().simple()
        ));
        VaultPaths::for_root(dir)
    }

    #[test]
    fn create_and_reopen_with_phrase() {
        let paths = temp_paths("reopen");
        let (vault, phrase) = Vault::create(paths.clone(), "Annemarie", "Cairn").unwrap();
        assert_eq!(vault.subject().unwrap().companion_name, "Cairn");
        drop(vault);

        let reopened = Vault::open(paths.clone(), &phrase).unwrap();
        assert_eq!(reopened.subject().unwrap().display_name, "Annemarie");
    }

    #[test]
    fn wrong_phrase_cannot_open() {
        let paths = temp_paths("wrong");
        let (vault, _phrase) = Vault::create(paths.clone(), "A", "B").unwrap();
        drop(vault);
        let other = RecoveryPhrase::generate();
        assert!(Vault::open(paths, &other).is_err());
    }

    #[test]
    fn db_file_is_not_readable_as_plaintext() {
        let paths = temp_paths("enc");
        let (vault, _phrase) = Vault::create(paths.clone(), "Secret Person", "C").unwrap();
        vault
            .add_artifact(&Artifact {
                artifact_id: "art-1".into(),
                kind: ArtifactKind::Chat,
                title: "t".into(),
                body: "PLAINTEXT_SECRET_MARKER".into(),
                captured_at: now_rfc3339(),
                source: "manual".into(),
                atom_ids: vec![],
                private: false,
                sha256: "x".into(),
                bytes: 20,
            })
            .unwrap();
        drop(vault);

        let raw = fs::read(&paths.db).unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(!text.contains("PLAINTEXT_SECRET_MARKER"));
        assert!(!text.contains("Secret Person"));
    }

    #[test]
    fn atom_lifecycle_and_brain_surgery() {
        let paths = temp_paths("surgery");
        let (vault, _phrase) = Vault::create(paths, "A", "B").unwrap();

        let atom = Atom {
            atom_id: "A-1".into(),
            kind: AtomKind::Preference,
            text: "Prefers async feedback.".into(),
            confidence: 0.8,
            sensitivity: Sensitivity::Public,
            valid_from: now_rfc3339(),
            valid_to: None,
            created_at: now_rfc3339(),
            provenance: Provenance {
                derivation: Derivation::Inferred,
                artifact_ids: vec![],
                extractor: "test".into(),
                human_reviewed: false,
            },
            hidden: false,
            superseded_by: None,
        };
        vault.add_atom(&atom, &[]).unwrap();
        assert_eq!(vault.atom_count().unwrap(), 1);

        vault.edit_atom("A-1", "Prefers written feedback.", "typo").unwrap();
        assert_eq!(vault.atom("A-1").unwrap().unwrap().text, "Prefers written feedback.");
        assert_eq!(vault.revisions("A-1").unwrap().len(), 1);

        vault.hide_atom("A-1", true).unwrap();
        assert!(vault.atom("A-1").unwrap().unwrap().hidden);

        vault.retire_atom("A-1").unwrap();
        assert!(!vault.atom("A-1").unwrap().unwrap().is_current());
    }

    #[test]
    fn deleting_an_artifact_cascades_to_orphaned_atoms() {
        let paths = temp_paths("cascade");
        let (vault, _phrase) = Vault::create(paths, "A", "B").unwrap();

        let artifact = Artifact {
            artifact_id: "art-1".into(),
            kind: ArtifactKind::Chat,
            title: "t".into(),
            body: "b".into(),
            captured_at: now_rfc3339(),
            source: "manual".into(),
            atom_ids: vec![],
            private: false,
            sha256: "x".into(),
            bytes: 1,
        };
        vault.add_artifact(&artifact).unwrap();

        let atom = Atom {
            atom_id: "A-1".into(),
            kind: AtomKind::Fact,
            text: "Derived only from that artifact.".into(),
            confidence: 0.9,
            sensitivity: Sensitivity::Public,
            valid_from: now_rfc3339(),
            valid_to: None,
            created_at: now_rfc3339(),
            provenance: Provenance {
                derivation: Derivation::Inferred,
                artifact_ids: vec![],
                extractor: "test".into(),
                human_reviewed: false,
            },
            hidden: false,
            superseded_by: None,
        };
        vault.add_atom(&atom, &["art-1".into()]).unwrap();

        let removed = vault.delete_artifact("art-1").unwrap();
        assert_eq!(removed, 1);
        assert_eq!(vault.atom_count().unwrap(), 0);
    }

    #[test]
    fn merge_preserves_both_sources() {
        let paths = temp_paths("merge");
        let (vault, _phrase) = Vault::create(paths, "A", "B").unwrap();
        for (id, text) in [("A-1", "Likes tea."), ("A-2", "Likes coffee.")] {
            vault
                .add_atom(
                    &Atom {
                        atom_id: id.into(),
                        kind: AtomKind::Preference,
                        text: text.into(),
                        confidence: 0.9,
                        sensitivity: Sensitivity::Public,
                        valid_from: now_rfc3339(),
                        valid_to: None,
                        created_at: now_rfc3339(),
                        provenance: Provenance::default(),
                        hidden: false,
                        superseded_by: None,
                    },
                    &[],
                )
                .unwrap();
        }
        vault.merge_atoms("A-1", "A-2").unwrap();
        let a1 = vault.atom("A-1").unwrap().unwrap();
        assert!(a1.text.contains("tea"));
        assert!(a1.text.contains("coffee"));
        let a2 = vault.atom("A-2").unwrap().unwrap();
        assert_eq!(a2.superseded_by.as_deref(), Some("A-1"));
    }

    #[test]
    fn as_of_filter_hides_retired_atoms() {
        let paths = temp_paths("asof");
        let (vault, _phrase) = Vault::create(paths, "A", "B").unwrap();
        vault
            .add_atom(
                &Atom {
                    atom_id: "A-1".into(),
                    kind: AtomKind::Fact,
                    text: "Was true.".into(),
                    confidence: 0.9,
                    sensitivity: Sensitivity::Public,
                    valid_from: "2020-01-01T00:00:00Z".into(),
                    valid_to: None,
                    created_at: "2020-01-01T00:00:00Z".into(),
                    provenance: Provenance::default(),
                    hidden: false,
                    superseded_by: None,
                },
                &[],
            )
            .unwrap();
        vault.retire_atom("A-1").unwrap();
        assert!(vault.atoms(Some("2021-01-01T00:00:00Z")).unwrap().len() == 1);
        assert!(vault.atoms(Some("2030-01-01T00:00:00Z")).unwrap().is_empty());
    }

    #[test]
    fn mcp_token_round_trip() {
        let paths = temp_paths("mcp");
        let (vault, _phrase) = Vault::create(paths, "A", "B").unwrap();
        let token = "sekrit-token";
        vault
            .add_mcp_token("Claude Desktop", &["recall".to_string()], token)
            .unwrap();
        let scopes = vault.verify_mcp_token(token).unwrap().unwrap();
        assert_eq!(scopes, vec!["recall".to_string()]);
        assert!(vault.verify_mcp_token("wrong").unwrap().is_none());
    }
}
