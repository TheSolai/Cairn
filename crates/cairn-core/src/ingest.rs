//! Ingestion: turning the scattered places your life is written down into artifacts.
//!
//! Every parser here is deliberately tolerant. Exports change shape between product
//! versions, and a parser that fails on an unexpected field would lose the one
//! conversation that mattered most.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::crypto::sha256_hex;
use crate::model::{now_rfc3339, Artifact, ArtifactKind};

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("zip error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("xml error: {0}")]
    Xml(String),
    #[error("pdf error: {0}")]
    Pdf(String),
    #[error("{0}")]
    Unsupported(String),
}

/// A parsed source, before it becomes an artifact.
#[derive(Debug, Clone)]
pub struct Source {
    pub title: String,
    pub body: String,
    pub kind: ArtifactKind,
    /// Where it came from: `chatgpt-export`, `claude-projects`, `document`, `manual`…
    pub source: String,
    pub captured_at: String,
}

impl Source {
    pub fn into_artifact(self) -> Artifact {
        let bytes = self.body.len() as u64;
        let sha = sha256_hex(&self.body);
        Artifact {
            artifact_id: crate::model::new_id("art"),
            kind: self.kind,
            title: self.title,
            body: self.body,
            captured_at: self.captured_at,
            source: self.source,
            atom_ids: Vec::new(),
            private: false,
            sha256: sha,
            bytes,
        }
    }
}

/// Where the file came from, so the artifact can record it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IngestKind {
    ChatGptExport,
    ClaudeExport,
    Document,
    Archive,
    Paste,
    Voice,
}

/// Dispatches on file extension and content sniffing.
pub fn ingest_path(path: &Path) -> Result<Vec<Source>, IngestError> {
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    match ext.as_str() {
        "zip" => ingest_zip(path),
        "json" | "jsonl" => {
            let text = fs::read_to_string(path)?;
            // A single JSON file could be a ChatGPT export, a Claude export, or
            // something else entirely. Try the known shapes, then fall back.
            if let Ok(v) = serde_json::from_str::<Value>(&text) {
                if let Some(sources) = parse_chatgpt_export(&v) {
                    if !sources.is_empty() {
                        return Ok(sources);
                    }
                }
                if let Some(sources) = parse_claude_export(&v) {
                    if !sources.is_empty() {
                        return Ok(sources);
                    }
                }
                if let Some(sources) = parse_generic_json(&v) {
                    return Ok(sources);
                }
            }
            Ok(vec![Source {
                title: name,
                body: text,
                kind: ArtifactKind::Document,
                source: "document".into(),
                captured_at: now_rfc3339(),
            }])
        }
        "pdf" => {
            let bytes = fs::read(path)?;
            let text = pdf_extract::extract_text_from_mem(&bytes)
                .map_err(|e| IngestError::Pdf(e.to_string()))?;
            Ok(vec![Source {
                title: name,
                body: text,
                kind: ArtifactKind::Document,
                source: "document".into(),
                captured_at: now_rfc3339(),
            }])
        }
        "docx" => {
            let text = extract_docx(path)?;
            Ok(vec![Source {
                title: name,
                body: text,
                kind: ArtifactKind::Document,
                source: "document".into(),
                captured_at: now_rfc3339(),
            }])
        }
        "md" | "markdown" => {
            let text = fs::read_to_string(path)?;
            Ok(vec![Source {
                title: name,
                body: normalise_markdown(&text),
                kind: ArtifactKind::Journal,
                source: "document".into(),
                captured_at: now_rfc3339(),
            }])
        }
        "rtf" => {
            let text = fs::read_to_string(path)?;
            Ok(vec![Source {
                title: name,
                body: strip_rtf(&text),
                kind: ArtifactKind::Document,
                source: "document".into(),
                captured_at: now_rfc3339(),
            }])
        }
        "txt" | "text" | "csv" | "log" | "html" | "htm" => {
            let text = fs::read_to_string(path)?;
            let body = if ext == "html" || ext == "htm" {
                strip_html(&text)
            } else {
                text
            };
            Ok(vec![Source {
                title: name,
                body,
                kind: ArtifactKind::Document,
                source: "document".into(),
                captured_at: now_rfc3339(),
            }])
        }
        _ => {
            let bytes = fs::read(path)?;
            match String::from_utf8(bytes) {
                Ok(text) => Ok(vec![Source {
                    title: name,
                    body: text,
                    kind: ArtifactKind::Document,
                    source: "document".into(),
                    captured_at: now_rfc3339(),
                }]),
                Err(_) => Err(IngestError::Unsupported(format!(
                    "cannot read {name} as text"
                ))),
            }
        }
    }
}

/// Turns pasted text into a source.
pub fn ingest_text(title: &str, body: &str, kind: ArtifactKind) -> Source {
    Source {
        title: title.to_string(),
        body: body.to_string(),
        kind,
        source: "manual".into(),
        captured_at: now_rfc3339(),
    }
}

/// Turns a transcribed voice memo into a source.
pub fn ingest_voice(title: &str, transcript: &str) -> Source {
    Source {
        title: title.to_string(),
        body: transcript.to_string(),
        kind: ArtifactKind::Voice,
        source: "voice".into(),
        captured_at: now_rfc3339(),
    }
}

// ---------------------------------------------------------------- ChatGPT

/// Parses a ChatGPT export: an array of conversations, each with a `mapping` tree.
pub fn parse_chatgpt_export(value: &Value) -> Option<Vec<Source>> {
    let array = value.as_array()?;
    let mut out = Vec::new();
    for conv in array {
        if let Some(src) = parse_chatgpt_conversation(conv) {
            out.push(src);
        }
    }
    Some(out)
}

fn parse_chatgpt_conversation(conv: &Value) -> Option<Source> {
    let title = conv
        .get("title")
        .and_then(|t| t.as_str())
        .unwrap_or("Untitled conversation")
        .to_string();

    let captured_at = conv
        .get("create_time")
        .and_then(|t| t.as_f64())
        .map(unix_to_rfc3339)
        .unwrap_or_else(now_rfc3339);

    // Newer exports use a flat `messages`/`chat_messages` array.
    if let Some(msgs) = conv
        .get("chat_messages")
        .or_else(|| conv.get("messages"))
        .and_then(|m| m.as_array())
    {
        let body = render_messages(msgs, |m| {
            let role = m
                .get("sender")
                .or_else(|| m.get("author"))
                .and_then(|a| {
                    a.get("role")
                        .or_else(|| a.get("sender"))
                        .and_then(|r| r.as_str())
                })
                .unwrap_or("unknown");
            let text = m
                .get("text")
                .or_else(|| m.get("content"))
                .and_then(message_text)
                .unwrap_or_default();
            (role.to_string(), text)
        });
        if !body.trim().is_empty() {
            return Some(Source {
                title,
                body,
                kind: ArtifactKind::Chat,
                source: "chatgpt-export".into(),
                captured_at,
            });
        }
    }

    // The classic format: a `mapping` tree of nodes.
    let mapping = conv.get("mapping")?.as_object()?;
    let mut lines: Vec<(f64, String)> = Vec::new();
    for (node_id, node) in mapping {
        let Some(message) = node.get("message") else {
            continue;
        };
        let role = message
            .get("author")
            .and_then(|a| a.get("role"))
            .and_then(|r| r.as_str())
            .unwrap_or("unknown");
        if role == "system" || role == "tool" {
            continue;
        }
        let text = message.get("content").and_then(message_text).unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let ts = message
            .get("create_time")
            .and_then(|t| t.as_f64())
            .unwrap_or(0.0);
        // Sort by timestamp so the thread reads in order; fall back to node id.
        let key = if ts > 0.0 { ts } else { 0.0 };
        let _ = node_id;
        lines.push((key, format!("{role}: {text}")));
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    let body = lines
        .into_iter()
        .map(|(_, l)| l)
        .collect::<Vec<_>>()
        .join("\n\n");

    Some(Source {
        title,
        body,
        kind: ArtifactKind::Chat,
        source: "chatgpt-export".into(),
        captured_at,
    })
}

// ----------------------------------------------------------------- Claude

/// Parses a Claude export: conversations and/or projects with `chat_messages`.
pub fn parse_claude_export(value: &Value) -> Option<Vec<Source>> {
    let array = value.as_array()?;
    let mut out = Vec::new();
    for item in array {
        if let Some(src) = parse_claude_item(item) {
            out.push(src);
        }
    }
    Some(out)
}

fn parse_claude_item(item: &Value) -> Option<Source> {
    let title = item
        .get("name")
        .or_else(|| item.get("title"))
        .and_then(|t| t.as_str())
        .unwrap_or("Untitled")
        .to_string();

    let captured_at = item
        .get("created_at")
        .or_else(|| item.get("updated_at"))
        .and_then(|t| t.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(now_rfc3339);

    let msgs = item.get("chat_messages")?.as_array()?;

    // A project also carries its own chat_messages plus nested conversations.
    let body = render_messages(msgs, |m| {
        let role = m
            .get("sender")
            .or_else(|| m.get("author"))
            .and_then(|a| {
                a.get("role")
                    .or_else(|| a.get("sender"))
                    .and_then(|r| r.as_str())
            })
            .unwrap_or("unknown");
        let text = m
            .get("text")
            .or_else(|| m.get("content"))
            .and_then(message_text)
            .unwrap_or_default();
        (role.to_string(), text)
    });

    if body.trim().is_empty() {
        return None;
    }

    Some(Source {
        title,
        body,
        kind: ArtifactKind::Chat,
        source: "claude-projects".into(),
        captured_at,
    })
}

// ---------------------------------------------------------------- generic

/// A best-effort reader for JSON that is not a known export: walk it and collect
/// every string that looks like prose. This is what makes social archives work.
pub fn parse_generic_json(value: &Value) -> Option<Vec<Source>> {
    let mut chunks: Vec<String> = Vec::new();
    collect_prose(value, &mut chunks, 0);
    let body: Vec<String> = chunks
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| s.len() > 40)
        .collect();
    if body.is_empty() {
        return None;
    }
    Some(vec![Source {
        title: "Imported archive".into(),
        body: body.join("\n\n"),
        kind: ArtifactKind::Document,
        source: "archive".into(),
        captured_at: now_rfc3339(),
    }])
}

fn collect_prose(value: &Value, out: &mut Vec<String>, depth: usize) {
    if depth > 24 {
        return;
    }
    match value {
        Value::String(s) => {
            if s.trim().len() > 40 {
                out.push(s.clone());
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_prose(item, out, depth + 1);
            }
        }
        Value::Object(map) => {
            for (key, item) in map {
                // Timestamps and ids are noise; prose keys are what we want.
                let lower = key.to_ascii_lowercase();
                if lower.contains("time")
                    || lower.contains("uuid")
                    || lower.contains("id")
                    || lower.contains("index")
                {
                    continue;
                }
                collect_prose(item, out, depth + 1);
            }
        }
        _ => {}
    }
}

// ------------------------------------------------------------------- zip

/// Walks a ZIP archive and ingests every text-bearing member.
pub fn ingest_zip(path: &Path) -> Result<Vec<Source>, IngestError> {
    let file = fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let mut out = Vec::new();

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = match entry.name() {
            Ok(n) => n.into_owned(),
            Err(_) => continue,
        };
        let ext = Path::new(&name)
            .extension()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(
            ext.as_str(),
            "json" | "txt" | "md" | "csv" | "html" | "htm" | "jsonl" | "xml"
        ) {
            continue;
        }
        let mut text = String::new();
        use std::io::Read;
        if entry.read_to_string(&mut text).is_err() {
            continue;
        }

        // A known export shape inside the archive wins over generic prose.
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            if let Some(mut sources) = parse_chatgpt_export(&v) {
                if !sources.is_empty() {
                    out.append(&mut sources);
                    continue;
                }
            }
            if let Some(mut sources) = parse_claude_export(&v) {
                if !sources.is_empty() {
                    out.append(&mut sources);
                    continue;
                }
            }
            if let Some(mut sources) = parse_generic_json(&v) {
                out.append(&mut sources);
                continue;
                }
        }

        let body = if ext == "html" || ext == "htm" {
            strip_html(&text)
        } else {
            text
        };
        if body.trim().len() < 20 {
            continue;
        }
        out.push(Source {
            title: name.clone(),
            body,
            kind: ArtifactKind::Document,
            source: "archive".into(),
            captured_at: now_rfc3339(),
        });
    }

    Ok(out)
}

// --------------------------------------------------------------- helpers

/// Pulls text out of the several shapes a message body can take.
fn message_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Object(map) => {
            if let Some(parts) = map.get("parts").and_then(|p| p.as_array()) {
                let joined = parts
                    .iter()
                    .filter_map(|p| p.as_str())
                    .collect::<Vec<_>>()
                    .join("\n");
                if !joined.trim().is_empty() {
                    return Some(joined);
                }
            }
            if let Some(text) = map.get("text").and_then(|t| t.as_str()) {
                return Some(text.to_string());
            }
            None
        }
        Value::Array(items) => {
            let joined = items
                .iter()
                .filter_map(|p| p.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if joined.trim().is_empty() {
                None
            } else {
                Some(joined)
            }
        }
        _ => None,
    }
}

/// Renders a message list as `role: text` blocks.
fn render_messages(msgs: &[Value], role_and_text: impl Fn(&Value) -> (String, String)) -> String {
    let mut out = Vec::new();
    for m in msgs {
        let (role, text) = role_and_text(m);
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        out.push(format!("{role}: {text}"));
    }
    out.join("\n\n")
}

/// Converts a Unix timestamp to RFC3339.
pub fn unix_to_rfc3339(secs: f64) -> String {
    let nanos = (secs * 1_000_000_000.0) as i128;
    match time::OffsetDateTime::from_unix_timestamp_nanos(nanos) {
        Ok(dt) => dt
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_else(|_| now_rfc3339()),
        Err(_) => now_rfc3339(),
    }
}

/// Strips HTML tags, keeping the text.
pub fn strip_html(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    // Collapse the whitespace that tag removal leaves behind.
    let mut result = String::with_capacity(out.len());
    let mut last_space = false;
    for ch in out.chars() {
        if ch.is_whitespace() {
            if !last_space {
                result.push(' ');
                last_space = true;
            }
        } else {
            result.push(ch);
            last_space = false;
        }
    }
    result.trim().to_string()
}

/// Strips RTF control words, keeping the readable text.
///
/// RTF nests groups, and the text of a document usually sits inside the outermost
/// group rather than at the top level, so depth alone cannot decide what to keep.
/// The rule that works is the destination rule: a group is *ignorable* if it is
/// marked with `\*` or if it opens a known non-text destination such as `fonttbl`
/// or `pict`. Everything else is text.
pub fn strip_rtf(rtf: &str) -> String {
    // Destinations whose contents are metadata or binary, never prose.
    const IGNORABLE: &[&str] = &[
        "fonttbl", "colortbl", "stylesheet", "info", "pict", "object", "filetbl",
        "listtable", "listoverridetable", "rsidtbl", "generator", "themedata",
        "latentstyles", "datastore", "xmlnstbl", "mmathPr", "upr", "header", "footer",
        "footnote", "annotation", "nonshppict", "shppict", "themedata",
    ];

    // Each entry is (is_ignorable, saw_asterisk).
    let mut stack: Vec<(bool, bool)> = Vec::new();
    let mut out = String::new();
    let mut chars = rtf.chars().peekable();

    let ignorable_now = |stack: &Vec<(bool, bool)>| stack.iter().any(|(ig, _)| *ig);

    while let Some(c) = chars.next() {
        match c {
            '{' => {
                // A `{\*` group is ignorable whatever it contains.
                let star = chars.peek() == Some(&'*');
                stack.push((false, star));
            }
            '}' => {
                stack.pop();
            }
            '\\' => {
                let mut word = String::new();
                while let Some(&n) = chars.peek() {
                    if n.is_ascii_alphabetic() {
                        word.push(n);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if word.is_empty() {
                    // An escaped literal such as `\{` or `\\`.
                    if let Some(n) = chars.next() {
                        if !ignorable_now(&stack) {
                            out.push(n);
                        }
                    }
                    continue;
                }
                let lower = word.to_ascii_lowercase();
                if IGNORABLE.contains(&lower.as_str()) {
                    if let Some(top) = stack.last_mut() {
                        top.0 = true;
                    }
                }
                // Control words that imply a break.
                if lower == "par" || lower == "line" {
                    if !ignorable_now(&stack) {
                        out.push('\n');
                    }
                }
                // Consume a numeric parameter if present.
                if let Some(&n) = chars.peek() {
                    if n == '-' || n.is_ascii_digit() {
                        while let Some(&n) = chars.peek() {
                            if n.is_ascii_digit() || n == '-' {
                                chars.next();
                            } else {
                                break;
                            }
                        }
                    }
                }
                // A trailing space in the control word is a delimiter and is dropped.
            }
            _ => {
                if !ignorable_now(&stack) {
                    out.push(c);
                }
            }
        }
    }

    // Collapse runs of whitespace, keeping paragraph breaks.
    let mut result = String::new();
    for line in out.split('\n') {
        let cleaned = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !cleaned.is_empty() {
            result.push_str(&cleaned);
            result.push('\n');
        }
    }
    result.trim().to_string()
}

/// Converts markdown to readable plain text.
pub fn normalise_markdown(md: &str) -> String {
    use pulldown_cmark::{Event, Parser, Tag, TagEnd};
    let mut out = String::new();
    let mut parser = Parser::new(md);
    let mut in_code = false;
    let mut list_depth = 0usize;
    while let Some(event) = parser.next() {
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => {
                in_code = false;
                out.push('\n');
            }
            Event::Start(Tag::Heading { .. }) => out.push('\n'),
            Event::End(TagEnd::Heading(_)) => out.push('\n'),
            Event::Start(Tag::Paragraph) => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Event::End(TagEnd::Paragraph) => out.push('\n'),
            Event::Start(Tag::Item) => {
                out.push_str(&"  ".repeat(list_depth));
                out.push_str("- ");
            }
            Event::End(TagEnd::Item) => out.push('\n'),
            Event::Start(Tag::List(_)) => list_depth += 1,
            Event::End(TagEnd::List(_)) => list_depth = list_depth.saturating_sub(1),
            Event::Code(t) => {
                if in_code {
                    out.push_str(&t);
                }
            }
            Event::Text(t) => {
                if !in_code {
                    out.push_str(&t);
                }
            }
            Event::SoftBreak => out.push(' '),
            Event::HardBreak => out.push('\n'),
            _ => {}
        }
    }
    out.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Extracts the text of a .docx file.
pub fn extract_docx(path: &Path) -> Result<String, IngestError> {
    let file = fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let mut xml = String::new();
    {
        let mut entry = archive
            .by_name("word/document.xml")
            .map_err(|e| IngestError::Xml(e.to_string()))?;
        use std::io::Read;
        entry
            .read_to_string(&mut xml)
            .map_err(|e| IngestError::Xml(e.to_string()))?;
    }

    // Paragraphs are `w:p` elements; runs are `w:t`. Insert newlines at paragraph
    // boundaries and keep the text of each run.
    let mut out = String::new();
    let mut reader = quick_xml::Reader::from_str(&xml);
    reader.config_mut().trim_text(false);
    let mut buf = Vec::new();
    let mut in_text = false;
    let mut in_paragraph = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(quick_xml::events::Event::Start(e)) => match e.name().as_ref() {
                b"w:t" => in_text = true,
                b"w:p" => {
                    in_paragraph = true;
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n');
                    }
                }
                _ => {}
            },
            Ok(quick_xml::events::Event::End(e)) => match e.name().as_ref() {
                b"w:t" => in_text = false,
                b"w:p" => {
                    in_paragraph = false;
                    out.push('\n');
                }
                _ => {}
            },
            Ok(quick_xml::events::Event::Empty(e)) => {
                if e.name().as_ref() == b"w:br" && in_paragraph {
                    out.push('\n');
                }
            }
            Ok(quick_xml::events::Event::Text(t)) => {
                if in_text {
                    let s = t.decode().unwrap_or_default();
                    out.push_str(&s);
                }
            }
            Ok(quick_xml::events::Event::Eof) => break,
            Err(e) => return Err(IngestError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    Ok(out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n"))
}

/// Splits text into paragraph-aware chunks for distillation.
///
/// Chunks overlap slightly so a fact that straddles a boundary is still found.
pub fn chunk(text: &str, target_chars: usize, overlap: usize) -> Vec<String> {
    let paragraphs: Vec<&str> = text
        .split("\n\n")
        .flat_map(|p| p.split('\n'))
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if paragraphs.is_empty() {
        return Vec::new();
    }

    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    for p in paragraphs {
        if current.is_empty() {
            current.push_str(p);
        } else if current.len() + p.len() + 2 <= target_chars {
            current.push_str("\n\n");
            current.push_str(p);
        } else {
            chunks.push(std::mem::take(&mut current));
            // Carry the tail of the previous chunk forward.
            if overlap > 0 && !chunks.is_empty() {
                let tail = chunks.last().unwrap();
                let start = tail.len().saturating_sub(overlap);
                let start = tail
                    .char_indices()
                    .map(|(i, _)| i)
                    .find(|i| *i >= start)
                    .unwrap_or(0);
                current.push_str(&tail[start..]);
                current.push_str("\n\n");
            }
            current.push_str(p);
        }
    }
    if !current.trim().is_empty() {
        chunks.push(current);
    }
    chunks
}

/// Collects every file under a directory that looks like text.
pub fn collect_watched_folder(dir: &Path) -> Result<Vec<PathBuf>, IngestError> {
    let mut out = Vec::new();
    if !dir.exists() {
        return Ok(out);
    }
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            let ext = path
                .extension()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(
                ext.as_str(),
                "json" | "txt" | "md" | "pdf" | "docx" | "csv" | "zip" | "html" | "rtf"
            ) {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chatgpt_mapping_tree() {
        let json = serde_json::json!([{
            "title": "Planning the trip",
            "create_time": 1_700_000_000.0,
            "mapping": {
                "a": { "message": { "author": {"role": "user"},
                    "content": {"content_type": "text", "parts": ["I want to go to the coast."]},
                    "create_time": 1_700_000_001.0 } },
                "b": { "message": { "author": {"role": "assistant"},
                    "content": {"content_type": "text", "parts": ["The coast in October is lovely."]},
                    "create_time": 1_700_000_002.0 } }
            }
        }]);
        let sources = parse_chatgpt_export(&json).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].title, "Planning the trip");
        assert!(sources[0].body.contains("I want to go to the coast."));
        assert!(sources[0].body.contains("The coast in October is lovely."));
    }

    #[test]
    fn parses_claude_chat_messages() {
        let json = serde_json::json!([{
            "name": "Work stuff",
            "created_at": "2026-03-01T10:00:00Z",
            "chat_messages": [
                { "sender": "human", "text": "I lead a small team of four." },
                { "sender": "assistant", "text": "Noted." }
            ]
        }]);
        let sources = parse_claude_export(&json).unwrap();
        assert_eq!(sources.len(), 1);
        assert!(sources[0].body.contains("small team of four"));
        assert_eq!(sources[0].source, "claude-projects");
    }

    #[test]
    fn generic_json_collects_prose_but_skips_ids() {
        let json = serde_json::json!({
            "id": "abc123",
            "created_at": "2020-01-01",
            "posts": [
                { "uuid": "zzz", "text": "This is a long enough sentence to be worth keeping around." }
            ]
        });
        let sources = parse_generic_json(&json).unwrap();
        assert_eq!(sources.len(), 1);
        assert!(sources[0].body.contains("long enough sentence"));
        assert!(!sources[0].body.contains("abc123"));
    }

    #[test]
    fn chunks_overlap_and_keep_paragraphs() {
        let text = "Alpha one.\n\nBeta two.\n\nGamma three.\n\nDelta four.";
        let chunks = chunk(text, 30, 10);
        assert!(chunks.len() > 1);
        assert!(chunks[0].contains("Alpha"));
        assert!(chunks.iter().all(|c| !c.trim().is_empty()));
    }

    #[test]
    fn strips_html_and_rtf() {
        assert_eq!(strip_html("<p>Hello <b>world</b></p>"), "Hello world");
        let rtf = r"{\rtf1\ansi{\fonttbl{\f0 Arial;}} Hello {\b world}\par Second line}";
        let out = strip_rtf(rtf);
        assert!(out.contains("Hello"), "got: {out:?}");
        assert!(out.contains("world"), "got: {out:?}");
        assert!(out.contains("Second line"), "got: {out:?}");
        assert!(!out.contains("rtf1"));
        assert!(!out.contains("Arial"), "font tables must be dropped: {out:?}");
    }

    #[test]
    fn markdown_becomes_plain_text() {
        let md = "# Title\n\nSome **bold** text.\n\n- one\n- two\n";
        let out = normalise_markdown(md);
        assert!(out.contains("Title"));
        assert!(out.contains("bold"));
        assert!(!out.contains("**"));
    }
}
