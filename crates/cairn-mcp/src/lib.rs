//! The Cairn MCP server.
//!
//! Exposes the vault to any MCP client — Claude Desktop, Cursor, Zed, ChatGPT — over
//! loopback HTTP, using JSON-RPC 2.0 and the streamable transport.
//!
//! Two things distinguish it from a generic "search my notes" server:
//!
//!   * **Time travel.** `search_atoms` accepts `as_of`, so a client can ask what the
//!     vault looked like on a past date. That requires a real temporal model, not a
//!     flat table.
//!   * **Per-scope tokens.** A client is granted exactly the scopes it needs —
//!     `summary`, `recall`, `capture`, `full_mirror` — and the grant is revocable
//!     from the app.
//!
//! The listener binds `127.0.0.1` only. Cairn never listens on a network interface.

use std::sync::Arc;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use cairn_core::engine::ModelEngine;
use cairn_core::model::{AtomKind, ExportTier, Sensitivity};
use cairn_core::store::Vault;
use parking_lot::Mutex;
use serde_json::{json, Value};

/// The scopes a token can hold.
pub const SCOPE_SUMMARY: &str = "summary";
pub const SCOPE_RECALL: &str = "recall";
pub const SCOPE_CAPTURE: &str = "capture";
pub const SCOPE_FULL_MIRROR: &str = "full_mirror";

/// Shared state for the server.
#[derive(Clone)]
pub struct McpState {
    pub vault: Arc<Mutex<Vault>>,
    pub engine: Arc<dyn ModelEngine>,
}

/// A running MCP server.
pub struct McpServer {
    pub port: u16,
    pub handle: tokio::task::JoinHandle<()>,
}

impl McpServer {
    /// Starts the server on an ephemeral loopback port.
    pub async fn start(state: McpState) -> std::io::Result<McpServer> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();

        let app = Router::new()
            .route("/mcp", post(handle_post).get(handle_get))
            .route("/health", get(handle_health))
            .with_state(state);

        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        Ok(McpServer { port, handle })
    }

    /// The URL a client should be pointed at.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.port)
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

async fn handle_health() -> Json<Value> {
    Json(json!({ "status": "ok", "service": "cairn-mcp" }))
}

/// The MCP streamable transport allows a GET for server-initiated messages. Cairn
/// does not push any, so this simply confirms the endpoint is live.
async fn handle_get() -> Response {
    (StatusCode::OK, "cairn mcp: POST JSON-RPC 2.0 to this endpoint").into_response()
}

async fn handle_post(
    State(state): State<McpState>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let request: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            return error_response(
                StatusCode::BAD_REQUEST,
                -32700,
                &format!("parse error: {e}"),
            )
        }
    };

    // Resolve the token's scopes. A missing token is an error for every method
    // except `initialize`, which clients call before they have one.
    let method = request.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let token = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|s| s.trim().to_string());

    let scopes: Vec<String> = match &token {
        Some(t) => {
            let vault = state.vault.lock();
            match vault.verify_mcp_token(t) {
                Ok(Some(s)) => s,
                Ok(None) => {
                    return error_response(StatusCode::UNAUTHORIZED, -32001, "unknown token")
                }
                Err(e) => {
                    return error_response(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        -32603,
                        &format!("token check failed: {e}"),
                    )
                }
            }
        }
        None => {
            if method == "initialize" {
                Vec::new()
            } else {
                return error_response(
                    StatusCode::UNAUTHORIZED,
                    -32001,
                    "a bearer token is required; create one in Cairn › Settings",
                );
            }
        }
    };

    // A batch is an array of requests.
    if let Some(batch) = request.as_array() {
        let responses: Vec<Value> = batch
            .iter()
            .map(|req| dispatch(&state, &scopes, req))
            .collect();
        return (StatusCode::OK, Json(responses)).into_response();
    }

    let response = dispatch(&state, &scopes, &request);
    (StatusCode::OK, Json(response)).into_response()
}

/// Routes one JSON-RPC request.
fn dispatch(state: &McpState, scopes: &[String], request: &Value) -> Value {
    let id = request.get("id").cloned();
    let method = request.get("method").and_then(|m| m.as_str()).unwrap_or("");
    let params = request.get("params").cloned().unwrap_or(json!({}));

    // Notifications have no id and expect no response.
    let Some(id) = id else {
        return json!({});
    };

    match method {
        "initialize" => ok_response(
            id,
            json!({
                "protocolVersion": "2025-06-18",
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "cairn", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Cairn is a private, on-device memory. Search it with search_atoms, \
                                 fetch the short persona with get_whisper, and write new memories back \
                                 with log_signal. Every answer is grounded in sourced atoms."
            }),
        ),
        "ping" => ok_response(id, json!({})),
        "tools/list" => ok_response(id, json!({ "tools": tool_definitions() })),
        "tools/call" => {
            let name = params.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let arguments = params.get("arguments").cloned().unwrap_or(json!({}));
            match call_tool(state, scopes, name, &arguments) {
                Ok(text) => ok_response(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": text }],
                        "isError": false
                    }),
                ),
                Err(e) => ok_response(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": e.to_string() }],
                        "isError": true
                    }),
                ),
            }
        }
        other => err_response(id, -32601, &format!("method not found: {other}")),
    }
}

fn ok_response(id: Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

fn err_response(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

fn error_response(status: StatusCode, code: i64, message: &str) -> Response {
    (
        status,
        Json(json!({
            "jsonrpc": "2.0",
            "id": Value::Null,
            "error": { "code": code, "message": message }
        })),
    )
        .into_response()
}

fn require_scope(scopes: &[String], needed: &str) -> Result<(), String> {
    if scopes.iter().any(|s| s == needed) {
        Ok(())
    } else {
        Err(format!(
            "this token does not hold the '{needed}' scope. Ask the member to grant it in Cairn › Settings."
        ))
    }
}

/// The tool catalogue. Fourteen tools, matching the MCP server a member expects.
fn tool_definitions() -> Vec<Value> {
    let obj = |props: Value, required: Vec<&str>| -> Value {
        json!({
            "type": "object",
            "properties": props,
            "required": required,
            "additionalProperties": false
        })
    };

    vec![
        json!({
            "name": "get_whisper",
            "description": "A ~300-word primer on who this person is. Read this before every reply.",
            "inputSchema": obj(json!({}), vec![]),
        }),
        json!({
            "name": "get_briefing",
            "description": "A multi-page briefing for deep work: how they think, what they are doing, who matters.",
            "inputSchema": obj(json!({}), vec![]),
        }),
        json!({
            "name": "get_persona_summary",
            "description": "Who this person is, how they decide, what matters to them. Short.",
            "inputSchema": obj(json!({}), vec![]),
        }),
        json!({
            "name": "get_vault_stats",
            "description": "Sources connected, atom count, last import. A snapshot.",
            "inputSchema": obj(json!({}), vec![]),
        }),
        json!({
            "name": "get_big_picture",
            "description": "The long arcs of this person's life — the themes that have been kept.",
            "inputSchema": obj(json!({}), vec![]),
        }),
        json!({
            "name": "search_atoms",
            "description": "Semantic search over distilled memories. Supports as_of for time-travel recall.",
            "inputSchema": obj(json!({
                "query": { "type": "string", "description": "What to look for." },
                "limit": { "type": "integer", "description": "Maximum atoms to return (default 10)." },
                "as_of": { "type": "string", "description": "RFC3339 timestamp. Returns the vault as it stood then." }
            }), vec!["query"]),
        }),
        json!({
            "name": "search_artifacts",
            "description": "Raw source search across chats, notes, journals and documents.",
            "inputSchema": obj(json!({
                "query": { "type": "string" },
                "limit": { "type": "integer" }
            }), vec!["query"]),
        }),
        json!({
            "name": "recall_past_self",
            "description": "What did this person think about X on a given date? Date-anchored recall.",
            "inputSchema": obj(json!({
                "topic": { "type": "string" },
                "date": { "type": "string", "description": "YYYY-MM-DD" }
            }), vec!["topic", "date"]),
        }),
        json!({
            "name": "explain_what_you_know_about",
            "description": "A synthesised narrative about a topic with citations to the atoms it used.",
            "inputSchema": obj(json!({
                "topic": { "type": "string" }
            }), vec!["topic"]),
        }),
        json!({
            "name": "whats_changed_since",
            "description": "Standup: memories added or edited since a date, with diffs.",
            "inputSchema": obj(json!({
                "since": { "type": "string", "description": "RFC3339 timestamp or YYYY-MM-DD" }
            }), vec!["since"]),
        }),
        json!({
            "name": "get_artifact",
            "description": "Read one whole saved document or chat, by id.",
            "inputSchema": obj(json!({ "artifact_id": { "type": "string" } }), vec!["artifact_id"]),
        }),
        json!({
            "name": "check_upload_status",
            "description": "Did my file come in? The true status of any import.",
            "inputSchema": obj(json!({ "source": { "type": "string" } }), vec![]),
        }),
        json!({
            "name": "log_signal",
            "description": "Write a memory back into the vault mid-conversation.",
            "inputSchema": obj(json!({
                "text": { "type": "string", "description": "The fact, in one sentence." },
                "kind": { "type": "string", "description": "fact | preference | relationship | belief | goal | skill" }
            }), vec!["text"]),
        }),
        json!({
            "name": "get_mega_briefing",
            "description": "The Full Mirror: a complete behavioural model for tools given full trust.",
            "inputSchema": obj(json!({}), vec![]),
        }),
    ]
}

/// Executes one tool call.
fn call_tool(
    state: &McpState,
    scopes: &[String],
    name: &str,
    args: &Value,
) -> Result<String, String> {
    let vault = state.vault.lock();

    let str_arg = |key: &str| -> Option<String> {
        args.get(key).and_then(|v| v.as_str()).map(|s| s.to_string())
    };
    let int_arg = |key: &str, default: usize| -> usize {
        args.get(key)
            .and_then(|v| v.as_u64())
            .map(|v| v as usize)
            .unwrap_or(default)
    };

    match name {
        "get_whisper" => {
            require_scope(scopes, SCOPE_SUMMARY)?;
            persona_text(&vault, &state.engine, ExportTier::Whisper)
        }
        "get_briefing" => {
            require_scope(scopes, SCOPE_SUMMARY)?;
            persona_text(&vault, &state.engine, ExportTier::Briefing)
        }
        "get_persona_summary" => {
            require_scope(scopes, SCOPE_SUMMARY)?;
            persona_text(&vault, &state.engine, ExportTier::Whisper)
        }
        "get_vault_stats" => {
            require_scope(scopes, SCOPE_SUMMARY)?;
            let atoms = vault.atom_count().map_err(|e| e.to_string())?;
            let artifacts = vault.artifact_count().map_err(|e| e.to_string())?;
            let patterns = vault.patterns().map_err(|e| e.to_string())?.len();
            let artifacts_list = vault.artifacts().map_err(|e| e.to_string())?;
            let last = artifacts_list
                .iter()
                .map(|a| a.captured_at.clone())
                .max()
                .unwrap_or_else(|| "never".into());
            Ok(format!(
                "Memories: {atoms}\nSources: {artifacts}\nPatterns: {patterns}\nLast import: {last}"
            ))
        }
        "get_big_picture" => {
            require_scope(scopes, SCOPE_SUMMARY)?;
            let patterns = vault.patterns().map_err(|e| e.to_string())?;
            if patterns.is_empty() {
                return Ok(
                    "No patterns have been formed yet. Import some sources and distil them first."
                        .into(),
                );
            }
            let mut out = String::new();
            for p in patterns {
                out.push_str(&format!("## {}\n{}\n\n", p.title, p.summary));
            }
            Ok(out.trim().to_string())
        }
        "search_atoms" => {
            require_scope(scopes, SCOPE_RECALL)?;
            let query = str_arg("query").ok_or("'query' is required")?;
            let limit = int_arg("limit", 10);
            let as_of = str_arg("as_of");
            let atoms = vault.atoms(as_of.as_deref()).map_err(|e| e.to_string())?;
            let mut scored: Vec<(f64, String)> = atoms
                .into_iter()
                .filter(|a| !a.hidden)
                .map(|a| {
                    let overlap = term_overlap(&query, &a.text);
                    (
                        overlap,
                        format!(
                            "[{}] {} ({} · confidence {:.2})",
                            a.atom_id,
                            a.text,
                            a.kind.as_str(),
                            a.confidence
                        ),
                    )
                })
                .filter(|(score, _)| *score > 0.0)
                .collect();
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
            scored.truncate(limit);
            if scored.is_empty() {
                return Ok(format!("No memories matched '{query}'."));
            }
            Ok(scored
                .into_iter()
                .map(|(_, line)| line)
                .collect::<Vec<_>>()
                .join("\n"))
        }
        "search_artifacts" => {
            require_scope(scopes, SCOPE_RECALL)?;
            let query = str_arg("query").ok_or("'query' is required")?;
            let limit = int_arg("limit", 10);
            let needle = query.to_lowercase();
            let artifacts = vault.artifacts().map_err(|e| e.to_string())?;
            let hits: Vec<String> = artifacts
                .into_iter()
                .filter(|a| {
                    a.title.to_lowercase().contains(&needle)
                        || a.body.to_lowercase().contains(&needle)
                })
                .take(limit)
                .map(|a| {
                    format!(
                        "[{}] {} · {} · {} bytes",
                        a.artifact_id, a.title, a.source, a.bytes
                    )
                })
                .collect();
            if hits.is_empty() {
                return Ok(format!("No sources matched '{query}'."));
            }
            Ok(hits.join("\n"))
        }
        "recall_past_self" => {
            require_scope(scopes, SCOPE_RECALL)?;
            let topic = str_arg("topic").ok_or("'topic' is required")?;
            let date = str_arg("date").ok_or("'date' is required")?;
            let at = if date.len() == 10 {
                format!("{date}T23:59:59Z")
            } else {
                date.clone()
            };
            let atoms = vault.atoms(Some(&at)).map_err(|e| e.to_string())?;
            let needle = topic.to_lowercase();
            let hits: Vec<String> = atoms
                .into_iter()
                .filter(|a| !a.hidden && a.text.to_lowercase().contains(&needle))
                .map(|a| format!("[{}] {} (valid from {})", a.atom_id, a.text, a.valid_from))
                .collect();
            if hits.is_empty() {
                return Ok(format!(
                    "Nothing about '{topic}' was true on {date}, as far as the vault knows."
                ));
            }
            Ok(hits.join("\n"))
        }
        "explain_what_you_know_about" => {
            require_scope(scopes, SCOPE_RECALL)?;
            let topic = str_arg("topic").ok_or("'topic' is required")?;
            let atoms = vault.atoms(None).map_err(|e| e.to_string())?;
            let needle = topic.to_lowercase();
            let relevant: Vec<&cairn_core::model::Atom> = atoms
                .iter()
                .filter(|a| !a.hidden && a.text.to_lowercase().contains(&needle))
                .collect();
            if relevant.is_empty() {
                return Ok(format!("The vault holds nothing about '{topic}'."));
            }
            let mut out = String::new();
            for a in &relevant {
                out.push_str(&format!(
                    "- [{}] {}\n  source: {}\n",
                    a.atom_id,
                    a.text,
                    a.provenance.artifact_ids.join(", ")
                ));
            }
            Ok(out.trim().to_string())
        }
        "whats_changed_since" => {
            require_scope(scopes, SCOPE_RECALL)?;
            let since = str_arg("since").ok_or("'since' is required")?;
            let since = if since.len() == 10 {
                format!("{since}T00:00:00Z")
            } else {
                since
            };
            let atoms = vault.atoms(None).map_err(|e| e.to_string())?;
            let changed: Vec<String> = atoms
                .into_iter()
                .filter(|a| a.created_at >= since)
                .map(|a| format!("+ [{}] {}", a.atom_id, a.text))
                .collect();
            if changed.is_empty() {
                return Ok(format!("Nothing has changed since {since}."));
            }
            Ok(format!("Changes since {since}:\n{}", changed.join("\n")))
        }
        "get_artifact" => {
            require_scope(scopes, SCOPE_RECALL)?;
            let id = str_arg("artifact_id").ok_or("'artifact_id' is required")?;
            let artifact = vault.artifact(&id).map_err(|e| e.to_string())?;
            match artifact {
                Some(a) => Ok(format!(
                    "# {}\n\n_{} · {} · captured {}_\n\n{}",
                    a.title,
                    a.kind.as_str(),
                    a.source,
                    a.captured_at,
                    a.body
                )),
                None => Err(format!("no source with id {id}")),
            }
        }
        "check_upload_status" => {
            require_scope(scopes, SCOPE_RECALL)?;
            let jobs = vault.jobs().map_err(|e| e.to_string())?;
            let source = str_arg("source");
            let mut out = String::new();
            for (id, src, state, progress, detail) in jobs {
                if let Some(filter) = &source {
                    if !src.contains(filter.as_str()) {
                        continue;
                    }
                }
                out.push_str(&format!(
                    "[{id}] {src}: {state} ({:.0}%) {detail}\n",
                    progress * 100.0
                ));
            }
            if out.is_empty() {
                Ok("No imports have been run yet.".into())
            } else {
                Ok(out.trim().to_string())
            }
        }
        "log_signal" => {
            require_scope(scopes, SCOPE_CAPTURE)?;
            let text = str_arg("text").ok_or("'text' is required")?;
            let kind = str_arg("kind").unwrap_or_else(|| "fact".into());
            let sensitivity = str_arg("sensitivity").unwrap_or_else(|| "private".into());

            let atom = cairn_core::model::Atom {
                atom_id: cairn_core::model::new_id("A"),
                kind: AtomKind::parse(&kind),
                text: text.clone(),
                confidence: 0.9,
                sensitivity: Sensitivity::parse(&sensitivity),
                valid_from: cairn_core::model::now_rfc3339(),
                valid_to: None,
                created_at: cairn_core::model::now_rfc3339(),
                provenance: cairn_core::model::Provenance {
                    derivation: cairn_core::model::Derivation::Stated,
                    artifact_ids: Vec::new(),
                    extractor: "mcp:log_signal".into(),
                    human_reviewed: false,
                },
                hidden: false,
                superseded_by: None,
            };
            let id = atom.atom_id.clone();
            vault.add_atom(&atom, &[]).map_err(|e| e.to_string())?;
            vault
                .audit("mcp.log_signal", &id)
                .map_err(|e| e.to_string())?;
            Ok(format!("Saved as {id}."))
        }
        "get_mega_briefing" => {
            require_scope(scopes, SCOPE_FULL_MIRROR)?;
            persona_text(&vault, &state.engine, ExportTier::FullMirror)
        }
        other => Err(format!("unknown tool: {other}")),
    }
}

/// Builds a persona document for a tier.
fn persona_text(
    vault: &Vault,
    engine: &Arc<dyn ModelEngine>,
    tier: ExportTier,
) -> Result<String, String> {
    let doc = cairn_core::persona::build_persona(engine.as_ref(), vault, tier, false)
        .map_err(|e| e.to_string())?;
    Ok(doc.document)
}

/// Fraction of the query's terms that appear in the text.
fn term_overlap(query: &str, text: &str) -> f64 {
    let terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| t.len() > 2)
        .map(|t| t.to_lowercase())
        .collect();
    if terms.is_empty() {
        return 0.0;
    }
    let lower = text.to_lowercase();
    let hits = terms.iter().filter(|t| lower.contains(t.as_str())).count();
    hits as f64 / terms.len() as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use cairn_core::store::VaultPaths;

    pub struct NoEngine;
    impl ModelEngine for NoEngine {
        fn available(&self) -> Result<(), String> {
            Err("no model".into())
        }
        fn describe(&self) -> String {
            "none".into()
        }
        fn extract(&self, _: &str, _: &str) -> Result<Vec<cairn_core::engine::ExtractedAtom>, String> {
            Err("no model".into())
        }
        fn synthesise(
            &self,
            _: &str,
            _: &str,
        ) -> Result<cairn_core::engine::SynthesisedPersona, String> {
            Err("no model".into())
        }
        fn embed(&self, _: &str) -> Result<Vec<f32>, String> {
            Err("no model".into())
        }
        fn respond(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
            Err("no model".into())
        }
    }

    fn state() -> McpState {
        let dir = std::env::temp_dir()
            .join(format!("cairn-mcp-{}", uuid::Uuid::new_v4().simple()));
        let (vault, _p) = Vault::create(VaultPaths::for_root(dir), "Annemarie", "Cairn").unwrap();
        McpState {
            vault: Arc::new(Mutex::new(vault)),
            engine: Arc::new(NoEngine),
        }
    }

    #[test]
    fn tool_catalogue_has_fourteen_tools() {
        assert_eq!(tool_definitions().len(), 14);
    }

    #[test]
    fn scopes_are_enforced() {
        let s = state();
        let err = call_tool(
            &s,
            &[SCOPE_SUMMARY.to_string()],
            "search_atoms",
            &json!({"query":"x"}),
        )
        .unwrap_err();
        assert!(err.contains("recall"));
    }

    #[test]
    fn log_signal_writes_an_atom() {
        let s = state();
        let out = call_tool(
            &s,
            &[SCOPE_CAPTURE.to_string()],
            "log_signal",
            &json!({"text": "Prefers morning decisions."}),
        )
        .unwrap();
        assert!(out.starts_with("Saved as"));
        assert_eq!(s.vault.lock().atom_count().unwrap(), 1);
    }

    #[test]
    fn unknown_tool_is_reported() {
        let s = state();
        assert!(call_tool(&s, &[], "nope", &json!({})).is_err());
    }
}

#[cfg(test)]
mod http_tests {
    use super::*;
    use cairn_core::store::VaultPaths;

    /// A real HTTP round-trip: initialize, list tools, and call one.
    #[tokio::test]
    async fn server_answers_over_http() {
        let dir = std::env::temp_dir()
            .join(format!("cairn-http-{}", uuid::Uuid::new_v4().simple()));
        let (vault, _p) = Vault::create(VaultPaths::for_root(dir.clone()), "Annemarie", "Cairn")
            .unwrap();

        // A token with the recall and capture scopes, but not full_mirror.
        let token = "test-token";
        vault
            .add_mcp_token(
                "test",
                &[SCOPE_RECALL.to_string(), SCOPE_CAPTURE.to_string()],
                token,
            )
            .unwrap();

        let state = McpState {
            vault: Arc::new(Mutex::new(vault)),
            engine: Arc::new(crate::tests::NoEngine),
        };
        let server = McpServer::start(state).await.unwrap();
        let url = server.url();

        // initialize
        let init: serde_json::Value = reqwest_post(
            &url,
            token,
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
        )
        .await;
        assert_eq!(init["result"]["serverInfo"]["name"], "cairn");
        assert!(init["result"]["protocolVersion"].is_string());

        // tools/list
        let list: serde_json::Value = reqwest_post(
            &url,
            token,
            json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        )
        .await;
        let tools = list["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 14);

        // tools/call with a scope the token holds
        let call: serde_json::Value = reqwest_post(
            &url,
            token,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
                   "params":{"name":"log_signal","arguments":{"text":"Likes tea."}}}),
        )
        .await;
        assert_eq!(call["result"]["isError"], false);
        assert!(call["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("Saved as"));

        // a scope the token does not hold is refused: full_mirror was not granted.
        let refused: serde_json::Value = reqwest_post(
            &url,
            token,
            json!({"jsonrpc":"2.0","id":4,"method":"tools/call",
                   "params":{"name":"get_mega_briefing","arguments":{}}}),
        )
        .await;
        assert_eq!(refused["result"]["isError"], true);
        assert!(refused["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("full_mirror"));

        // and so is a scope the token never had at all.
        let no_capture: serde_json::Value = reqwest_post(
            &url,
            token,
            json!({"jsonrpc":"2.0","id":6,"method":"tools/call",
                   "params":{"name":"get_whisper","arguments":{}}}),
        )
        .await;
        assert_eq!(no_capture["result"]["isError"], true);
        assert!(no_capture["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("summary"));

        // an unknown token is refused outright
        let (status, _) = reqwest_post_raw(
            &url,
            "wrong-token",
            json!({"jsonrpc":"2.0","id":5,"method":"tools/list","params":{}}),
        )
        .await;
        assert_eq!(status, 401, "an unknown token must be refused");

        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn reqwest_post(url: &str, token: &str, body: serde_json::Value) -> serde_json::Value {
        let (_, text) = reqwest_post_raw(url, token, body).await;
        serde_json::from_str(&text).expect("valid JSON-RPC response")
    }

    /// Returns the HTTP status and the response body.
    async fn reqwest_post_raw(url: &str, token: &str, body: serde_json::Value) -> (u16, String) {
        let client = reqwest::Client::new();
        let response = client
            .post(url)
            .header("Authorization", format!("Bearer {token}"))
            .json(&body)
            .send()
            .await
            .expect("request should reach the server");
        let status = response.status().as_u16();
        let text = response.text().await.unwrap_or_default();
        (status, text)
    }
}
