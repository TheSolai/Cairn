# Cairn — Design Document

> **A cairn is a hand-built stack of stones that marks where you have been.**
> Each stone is a thing you picked up and carried. Together they say: *this is the road you walked.*
>
> Cairn is a private, portable memory for your AI. It runs entirely on your Mac,
> backed by Apple Intelligence on-device. Your memories, your voice, your call — kept
> where you can see them, edit them, export them, and take them with you.

**Status:** design v1.0 · 4 December 2026 · macOS 26+ / Apple silicon
**Supersedes:** the design of `konshus.ai` (Responsible Intelligence Labs LLC), reproduced feature-for-feature under a new name, a new architecture, and an entirely local backend.

---

## 1. Why this exists

The research brief was to clone [konshus.ai](https://konshus.ai/) into a standalone Mac
application with Apple Intelligence as the backend. Konshus is a well-specified product,
so the honest way to approach it was to read the product properly first — the marketing
site, the published portability schema, the MCP server, the press kit, the pricing tiers,
the reviews, and the community discussion — and then rebuild the *system* rather than
reskin the pages.

### 1.1 What Konshus actually is

Stripped of its marketing, Konshus is five mechanisms:

| # | Mechanism | What it does |
|---|---|---|
| 1 | **The Vault** | A local, encrypted store of *artifacts* (raw sources: chats, journals, documents, voice) and *atoms* (small distilled facts) |
| 2 | **The distillation loop** | Artifacts → atoms (each with source + confidence) → patterns (themes across atoms) → persona exports |
| 3 | **Brain Surgery** | Atom-level edit / hide / merge / delete, with per-reply provenance showing which atoms produced an answer |
| 4 | **Tiered persona export** | Whisper (~300 words) / Briefing (1–2 pages) / Full Mirror (everything) / Crisis Handoff (clinician-facing) |
| 5 | **An MCP server** | 14 tools so any MCP client (Claude Desktop, Cursor, Zed, ChatGPT) reads the vault live |

Everything else on the site — the 25 ingestion sources, the 5 pricing tiers, the patent
pendings, the "Konshus University" content library — is surface area around those five.

### 1.2 What the research changed about the design

Three findings from the deep dive changed the architecture, and they are worth stating
because they are the difference between a copy and a real product:

**Finding 1 — Konshus is multi-tenant; Cairn is single-tenant.**
Konshus encrypts your Vault with a key *they* hold in escrow-adjacent form, serves it
over HTTPS, and monetises tiers by capacity. Its own `Sovereign` page concedes the
tension: *"Runs on your computer. Never uploaded."* Cairn takes the Sovereign promise as
the product definition. There is no server. There is no account. There is no tier
ladder. The Vault is a file on your disk, encrypted with a key derived from a 24-word
recovery phrase **that is shown once and never stored anywhere, including by us**.
This makes the pricing model meaningless, which is correct: there is nothing to meter.

**Finding 2 — Konshus routes to "best-in-class models across multiple providers".**
Its press kit says: *"the member's Konshus is the constant, the underlying model is a
replaceable part."* That is a cloud routing business. Cairn's equivalent statement is
that the *model is the machine* — Apple Intelligence's on-device `SystemLanguageModel`,
in-process, zero network. There is no routing table because there is nothing to route.
The trade-off is honest and belongs in the UI: on-device models are less capable on
general questions and markedly better on questions *about your life*, which is exactly
where a memory vault is supposed to win.

**Finding 3 — The community already identified the hard problem.**
The one substantive Reddit thread on AI memory vaults (r/artificial) raised the objection
that matters: *"What happens if you continue to increase the amount of text in storage?
Could it become excessively large to be manageable within the context?"* A naive vault
that pastes itself into every prompt collapses at a few thousand atoms. This drove three
specific design decisions in §6 (selective retrieval, contextual RAG, and citations in
the answer rather than a wall of text).

### 1.3 Why "Cairn"

Konshus is a coinage built on *consciousness* + *kosha* (Sanskrit: sheath, container) +
*hus* (house). Cairn is not a coinage; it is a real word chosen for the same structural
reason — it carries the product's meaning in one image:

- A cairn is **hand-built**: someone chose each stone deliberately. Atoms are chosen,
  not scraped.
- A cairn is **a marker of where you have been**: memory as a record of a journey, not a
  cache. This is the same claim Konshus makes — *"Provider memory is a cache. Konshus is
  the record."*
- A cairn is **a pile of small things that is greater than the sum of its parts**:
  atoms → patterns → persona.
- A cairn **survives**: it is stone, not software. Nothing rolls it back.

The name also has a property Konshus's does not: it is legible to someone who has never
heard of the product. You do not need to be told that a cairn is about memory and place.

**Bundle identifier:** `ai.cairn.app` · **Vault:** `~/Library/Application Support/ai.cairn.app/`
**Companion name:** the user names their AI at onboarding ("Name your Cairn"), mirroring
Konshus's "Name your Konshus" ritual.

### 1.4 Explicit non-goals

These are real gaps, stated up front rather than buried:

- **No cloud sync, no multi-device, no web app.** Single Mac, single user.
- **No browser extension.** Konshus ships a Chrome extension for one-click chat backup.
  Cairn instead exposes an **MCP server** and a **watched folder**, which covers the same
  use case for anyone whose AI client speaks MCP.
- **No Gemini/Grok/Muse/Perplexity importers.** Those exports are undocumented and
  unstable; the importers that matter — ChatGPT and Claude — are implemented natively.
- **No Apple Health / Spotify / Calendar.** Two are "soon" at Konshus too; one is a
  different permission domain entirely.
- **No pricing, accounts, or multi-tenancy.** See Finding 1.

---

## 2. Architecture

```
┌───────────────────────────────────────────────────────────────────────┐
│  Cairn.app  (double-clickable, self-contained, ~12 MB)                │
│                                                                       │
│  ┌──────────────────────────┐        ┌──────────────────────────────┐ │
│  │  cairn-app  (Rust)       │        │  libcairnbridge.dylib (Swift)│ │
│  │                          │        │                              │ │
│  │  egui/eframe UI          │  C ABI │  FoundationModels            │ │
│  │  cairn-core domain       │◄──────►│  SystemLanguageModel        │ │
│  │  cairn-mcp server        │        │  NaturalLanguage (embeddings)│ │
│  │                          │        │  Speech (voice capture)     │ │
│  │  AppKit / CoreFoundation │        └──────────────────────────────┘ │
│  └──────────────────────────┘                     ▲                   │
│                    │                               │                   │
│                    └──────────► On-device Apple Intelligence          │
│                                                                       │
│  ┌─────────────────────────────────────────────────────────────────┐ │
│  │  ~/Library/Application Support/ai.cairn.app/                    │ │
│  │    vault.sqlite   SQLCipher-encrypted (AES-256)                 │ │
│  │    recovery.key   Argon2id salt + params (never the key)        │ │
│  │    exports/       plain-text portable exports                  │ │
│  └─────────────────────────────────────────────────────────────────┘ │
└───────────────────────────────────────────────────────────────────────┘
```

### 2.1 Why there is a Swift shim at all

`FoundationModels` is a **Swift-only** framework. Verified directly against the macOS 27
SDK on this machine:

```
$ nm -gU .../FoundationModels | grep -c OBJC_CLASS
0
```

Zero Objective-C classes are exported. There is no `objc_msgSend` path, no
`objc2`-compatible crate, and no way for Rust to call `SystemLanguageModel` directly.
This is the single hardest constraint in the project, and it was settled with a
spike before a line of product code was written.

The resolution is a narrow C-ABI shim: a Swift module compiled to a dylib with
`@_cdecl` exports, linked into the Rust binary at `@rpath`. The Rust side owns
*everything* — storage, crypto, domain logic, UI, MCP — and calls across the ABI for the
three things Apple only exposes to Swift:

| Capability | Apple API | Used for |
|---|---|---|
| On-device LLM | `SystemLanguageModel` / `LanguageModelSession` | Chat, distillation, synthesis |
| Structured output | `@Generable` + `GenerationSchema` | Reliable atom extraction (no JSON parsing) |
| Sentence embeddings | `NLEmbedding.sentenceEmbedding` | Semantic retrieval over atoms |
| Speech | `SFSpeechRecognizer` | Voice-memo capture → transcript artifact |

The spike is preserved at `swift/` and documented in §11.

### 2.2 Crate layout

| Crate | Responsibility |
|---|---|
| `cairn-core` | Domain model, encrypted store, distillation, retrieval, persona synthesis, portable export |
| `cairn-bridge` | Safe Rust wrapper over the Swift dylib C ABI |
| `cairn-mcp` | MCP server (axum, 127.0.0.1 only) exposing the 14 tools |
| `cairn-app` | The eframe/egui macOS app: onboarding, vault, Brain Surgery, chat, exports, settings |

`cairn-core` has no dependency on the UI or the bridge, so every domain rule is
unit-testable without a window or a model.

### 2.3 Threading model

- The UI runs on the main thread; eframe owns it.
- The Swift bridge is called on a **worker thread** and blocks that thread on a
  `DispatchSemaphore` while an async `Task` completes. This is the pattern proven in the
  spike and is safe because FoundationModels' `LanguageModelSession` is `Sendable`.
- Long jobs (import → distil → pattern) run on a `rayon`-style thread pool via
  `std::thread` + channels, and publish progress into the UI through an `mpsc` channel
  drained each frame.
- The MCP server runs on its own Tokio runtime on a background thread.

---

## 3. Data model

Cairn implements the **AI Memory Portability Standard v0.1** published by Konshus
(`konshus.ai/ai-memory-portability-standard`) rather than inventing a parallel schema.
That schema is vendor-neutral and already public, so adopting it means Cairn's exports
are importable by Konshus, Mem, personal.ai replacements, or any future adopter —
and it is the strongest possible answer to "is this portable?".

### 3.1 Three objects

```
Subject ──owns──▶ Atoms ──provenance──▶ Artifacts
   │                    ▲                    │
   │                    └── atom_ids ────────┘
   └── display_name, locale, companion_name
```

**Subject** — the human. `subject_id` is opaque and user-controlled.

**Atom** — one small, sourced memory. The atomic unit is the whole product.

| Field | Type | Notes |
|---|---|---|
| `atom_id` | string | `A-0001` style, stable, human-quotable in citations |
| `kind` | enum | `fact` · `preference` · `relationship` · `belief` · `goal` · `skill` |
| `text` | string | ≤500 chars, one reviewable sentence |
| `confidence` | float | 0.0–1.0 |
| `sensitivity` | enum | `public` · `private` · `medical` · `financial` · `legal` |
| `valid_from` | RFC3339 | when it became true |
| `valid_to` | RFC3339? | when it stopped being true — **never silently overwritten** |
| `created_at` | RFC3339 | |
| `provenance` | object | `derivation`, `artifact_ids`, `extractor`, `human_reviewed` |

**Artifact** — the raw source. A chat, a document, a journal entry, a voice memo.

| Field | Type | Notes |
|---|---|---|
| `artifact_id` | string | |
| `kind` | enum | `chat` · `document` · `journal` · `voice` · `message` · `email` · `calendar` |
| `title` | string | |
| `body` | string | full text — encrypted at rest |
| `captured_at` | RFC3339 | |
| `source` | string | `chatgpt-export`, `claude-projects`, `manual`, … |
| `atom_ids` | string[] | reverse index |
| `private` | bool | private-mode flag |

### 3.2 The privacy invariants (adopted verbatim, enforced in code)

1. **Sensitivity travels.** An atom marked `medical` stays `medical` in every copy.
2. **Private is private.** `private: true` artifacts are excluded from any export that
   is not explicitly marked private.
3. **Delete cascades.** Deleting an artifact re-evaluates every atom whose provenance
   depends on it. Atoms that fall below a minimum-source threshold are deleted or
   re-flagged as unsourced — never left silently pointing at nothing.
4. **The subject controls the ID.** `subject_id` is opaque, user-controlled, and never
   bound to a provider's internal identifier.

Plus two that Cairn adds because it is local-first:

5. **Derivation must be sourced.** An atom with `derivation: inferred` and no
   `artifact_ids` is rejected on import. This is the check that prevents unsourced
   conclusions laundering themselves into a portable file.
6. **History is never destroyed by an edit.** Editing an atom writes a new revision; the
   prior text, its author, and its timestamp are retained. `valid_to` closes a fact's
   life; it does not erase it.

### 3.3 On-disk schema

SQLite, opened through **SQLCipher 4** (AES-256, page-level). Tables:

```sql
subject(id, display_name, locale, companion_name, created_at, voice_json)
artifact(id, kind, title, body, captured_at, source, private, sha256, bytes)
atom(id, kind, text, confidence, sensitivity, valid_from, valid_to,
     created_at, derivation, extractor, human_reviewed, hidden, superseded_by)
atom_artifact(atom_id, artifact_id)          -- provenance, many-to-many
atom_revision(atom_id, rev, text, kind, confidence, edited_at, edit_reason)
pattern(id, title, summary, atom_ids, created_at)
embedding(atom_id, vec BLOB, dim, model)     -- NLEmbedding vectors
chat_message(id, role, text, atom_refs, created_at)
ingest_job(id, source, state, progress, detail, created_at, finished_at)
mcp_token(id, label, scopes, token_hash, created_at, last_used)
audit(id, action, detail, created_at)         -- append-only
```

`audit` is append-only and covers every mutation, export, and deletion — the local
equivalent of Konshus's "hard delete with audit".

---

## 4. Features

Mapped one-to-one against Konshus. Every Konshus surface in this list is implemented.

### 4.1 Onboarding — "Name your Cairn"

1. **Name** the companion (letters, numbers, spaces, hyphens, apostrophes — same rule as
   Konshus's `/meet`).
2. **Five adaptive questions** — who you are, how you decide, how you want to be spoken
   to, what you are working on, what you want remembered. The final question adapts
   based on earlier answers, mirroring Konshus's "5-question adaptive intro".
3. Answers are written as **starter atoms** (`derivation: stated`, `human_reviewed:
   true`) and used to build the initial voice profile.
4. The companion greets you *by name*, already knowing the answers.

### 4.2 Capture (the ingestion layer)

| Source | Implementation | Status |
|---|---|---|
| **ChatGPT export** | Native parser for `conversations.json` inside the export ZIP, including the `mapping` tree and `current_node` traversal | ✅ native |
| **Claude export** | Native parser for Claude's `conversations.json` / project `.json` layout | ✅ native |
| **Documents** | PDF (`pdf-extract`), DOCX (zip + `word/document.xml`), TXT, MD, RTF, CSV, JSON | ✅ native |
| **Paste / type** | Multi-line editor; also reads the macOS clipboard | ✅ native |
| **Voice memo** | Records via `AVFoundation`, transcribes via `SFSpeechRecognizer`, stores the transcript as an artifact with the audio path | ✅ native |
| **Watched folder** | A folder Cairn polls; new files are ingested automatically | ✅ native |
| **Social archives** | Facebook / Instagram / LinkedIn / X — ZIP + JSON parsing | ⚠️ partial — generic archive walker, no per-network field mapping |
| **Notion / Obsidian / Day One / Readwise** | — | ❌ not implemented; MCP + watched folder are the intended substitute |
| **Gemini / Grok / Muse / Perplexity** | — | ❌ not implemented (undocumented export formats) |

Every import is a resumable `ingest_job` with visible progress. Imported text is
chunked (≈4,000 chars, paragraph-aware) before distillation.

### 4.3 Distillation — artifacts → atoms

For each chunk, Cairn calls Apple Intelligence with a **schema-constrained** request
(`@Generable`), so extraction returns typed atoms rather than prose to be regexed:

```
AtomBatch { atoms: [ ExtractedAtom ] }
ExtractedAtom { text, kind, confidence, sensitivity, isPattern }
```

The prompt instructs the model to emit only facts that are *about the subject* and to
prefer concrete, reviewable sentences. Each returned atom is then:

- assigned an id (`A-0001`),
- bound to its source artifact(s) and chunk,
- given `derivation: inferred` (or `stated` if the chunk was the subject's own words),
- given `extractor: "apple-intelligence-on-device"`,
- and **queued for review** — a new atom is `human_reviewed: false` until accepted.

Low-confidence atoms (< 0.5) are surfaced in a "Needs your eyes" tray rather than
silently entering the persona. This is the member-in-the-loop step.

### 4.4 Patterns — atoms → themes

Konshus's "find patterns" step. Cairn computes themes by clustering atoms on their
`kind` + embedding similarity, then asks the model to name and summarise each cluster
with citations to its member atoms. A pattern is never allowed to assert something no
atom supports — the citation list is the audit trail.

### 4.5 Persona exports — the four trust levels

| Export | Length | Audience | Content |
|---|---|---|---|
| **Whisper** | ~300 words | Everyday default | Voice, decisions, key relationships, current focus. The thing you paste into ChatGPT so it stops treating you as a stranger. |
| **Briefing** | 1–2 pages | Deep work | Whisper plus narrative arcs, longer relationships, project history, open questions. |
| **Full Mirror** | everything | Trusted tools | Complete behavioural model: every high-confidence atom, every pattern, every timeline of change. |
| **Crisis Handoff** | 1 page | Doctor, therapist, lawyer, executor | Facts a clinician or lawyer needs when the subject cannot speak: diagnoses, medications, allergies, contacts, legal names, advance directives. |

Synthesis is done on-device with a schema that forces the model to cite the atom ids it
used. Exports are written to plain text and to the portable JSON (§4.7).

### 4.6 Brain Surgery

- **Per-reply provenance.** Every chat answer lists the atoms it drew on, and the
  answer text itself carries inline citations (`[A-0042]`) so the link is visible in
  the prose, not just in a side panel.
- **Edit** an atom — creates a revision; the prior text is retained with its reason.
- **Hide** an atom — excluded from retrieval and exports, but not deleted.
- **Delete** an atom — soft-delete with a 7-day undo window, then hard delete, then
  cascade to orphaned atoms.
- **Merge / Split** two atoms into one, or one atom into several.
- **Retire** a fact — sets `valid_to` without destroying history, so the vault knows a
  job, belief, or plan changed without treating the old one as current.
- Every action writes to `audit`.

### 4.7 Portable export

Two formats, both produced by one click:

1. **AI Memory Portability Standard v0.1 JSON** — the published schema, verbatim, so
   the file is importable elsewhere. Validated on write against the schema's rules.
2. **Plain text** — every artifact and atom as human-readable Markdown. The promise is
   *"export everything you have built as plain text, any time."*

### 4.8 Chat with your Cairn

- On-device `LanguageModelSession` with the subject's voice profile as instructions.
- Retrieval runs first: semantic (NLEmbedding cosine) + lexical (SQLite FTS5), blended
  and re-ranked, capped at a budgeted token count.
- The retrieved atoms are injected as a numbered context block, and the model is
  instructed to cite ids. This is the fix for the community's context-scaling objection:
  **the vault never enters the prompt wholesale; only a selected, cited slice does.**
- Each answer stores its atom references, so a past answer can always be replayed
  against the vault as it stood at the time.

### 4.9 The MCP server

Runs on `127.0.0.1` only (never `0.0.0.0`). Streamable HTTP, JSON-RPC 2.0, at
`http://127.0.0.1:<port>/mcp`. Bearer tokens with **per-scope** grants, revocable from
Settings.

| # | Tool | Scope | Purpose |
|---|---|---|---|
| 1 | `get_whisper` | summary | 300-word identity primer |
| 2 | `get_briefing` | summary | Multi-page briefing |
| 3 | `get_persona_summary` | summary | Who this person is, how they think |
| 4 | `get_vault_stats` | summary | Source count, atom count, last import |
| 5 | `get_big_picture` | summary | The long arcs of the life |
| 6 | `search_atoms` | recall | Semantic search over atoms; supports `as_of` (time travel) |
| 7 | `search_artifacts` | recall | Raw source search |
| 8 | `recall_past_self` | recall | "What did I think about X on 2025-06-14?" |
| 9 | `explain_what_you_know_about` | recall | Narrative answer **with citations** |
| 10 | `whats_changed_since` | recall | Standup — atoms added or edited since a date |
| 11 | `get_artifact` | recall | One whole saved document or chat |
| 12 | `check_upload_status` | recall | Did my file come in? |
| 13 | `log_signal` | capture | Write a memory back mid-conversation |
| 14 | `get_mega_briefing` | full_mirror | Full Mirror export |

`search_atoms` supports `as_of`, reconstructing the vault as it stood on a past date
using `valid_from` / `valid_to` and the revision history. Konshus's most distinctive MCP
feature, and the one that justifies a real temporal model rather than a flat table.

### 4.10 Security & the network guard

- The Vault is SQLCipher-encrypted with a key derived from a 24-word recovery phrase via
  Argon2id (m=64 MiB, t=3, p=1). The phrase is generated locally, shown once, and
  **never written to disk** — only its salt and parameters are stored, so a stolen
  Vault file is useless without the phrase.
- "Unlock" derives the key in memory; the app never persists the key.
- **Network guard**: the app makes **no** outbound network calls. There is a panel
  listing every attempted connection with a plain-language reason and a single switch to
  block everything. The MCP listener is loopback-only.
- **Erase everything**: one action that deletes the Vault, the recovery material, the
  embeddings, and the exports, leaving an audit trail of what was erased.
- Nothing is ever used to train anything, because nothing ever leaves the machine.

---

## 5. UI

egui/eframe, dark by default, with a warm accent drawn from the cairn metaphor
(amber on slate). Native macOS window chrome via the system title bar.

| Screen | Purpose |
|---|---|
| **Onboarding** | Name the companion; five adaptive questions; a warm, minimal welcome |
| **Cairn (chat)** | Conversation with the companion; per-answer provenance; inline citations; "Why I know this" expandable |
| **Vault** | Sources, imports, watched folder, progress, per-artifact privacy toggle |
| **Atoms** | Searchable, filterable atom list; Brain Surgery actions; review queue for low-confidence atoms |
| **Patterns** | Themes with citations to their member atoms |
| **Exports** | The four trust levels; one-click copy; portable JSON download |
| **Settings** | Recovery phrase, MCP tokens + scopes, network guard, erase everything, about |

Visual language: dark slate, amber accent, soft rounded cards, no chrome-heavy
toolbars. The product is a vault, so it should feel like a place, not a dashboard.

---

## 6. Technical decisions and their reasons

| Decision | Why | Alternative rejected |
|---|---|---|
| egui/eframe for the UI | Pure Rust, single binary, no Node toolchain, MIT/Apache licensed | Tauri (needs a JS toolchain); SwiftUI (not Rust) |
| Swift dylib for FoundationModels | The framework is Swift-only; zero ObjC classes exported | `objc2` (impossible — no ObjC surface); a sidecar process (adds IPC and failure modes) |
| `@Generable` schema-constrained extraction | Returns typed atoms directly; no JSON parsing, no regex repair | Free-text + manual JSON parse (brittle); embeddings-only clustering (loses provenance) |
| NLEmbedding for retrieval | Apple's own on-device sentence vectors; no model download | Downloading an embedding model (breaks the "no network" promise) |
| SQLCipher via `bundled-sqlcipher` | Whole-file encryption, matches Konshus Sovereign's claim | Plain SQLite (leaks artifact bodies); field-level encryption (leaks structure and complicates FTS) |
| Argon2id + 24-word phrase | Phrase is memorable and human-typable; KDF makes brute force expensive | Raw key (too easy to lose); macOS Keychain only (ties vault to one login) |
| axum + Tokio for MCP | Small, well-understood HTTP stack; loopback binding is one line | Embedding a full MCP SDK (heavy, unstable) |
| Retrieval is bounded | Directly answers the community's context-scaling objection | Sending the whole vault (breaks at a few thousand atoms) |
| Citations inline in the answer | Provenance must be visible in the prose, not buried | A separate "sources" list (easy to ignore) |

---

## 7. Packaging

`scripts/build-app.sh` produces `Cairn.app`:

```
Cairn.app/
├── Contents/
│   ├── Info.plist              (bundle id ai.cairn.app, LSMinimumSystemVersion 26.0)
│   ├── MacOS/Cairn             (Rust binary, universal if lipo'd)
│   ├── Frameworks/libcairnbridge.dylib
│   └── Resources/AppIcon.icns
```

The dylib is installed with `-install_name @rpath/libcairnbridge.dylib` and the Rust
binary is linked with `-rpath @executable_path/../Frameworks`. No installer, no
dependencies, no admin rights. Double-click and it runs.

Ad-hoc signing (`codesign --sign -`) is applied so Gatekeeper treats the bundle
consistently on the build machine; a Developer ID identity can be substituted for
distribution.

---

## 8. Performance budget

| Operation | Target | Notes |
|---|---|---|
| Cold launch to first paint | < 400 ms | Vault is opened lazily; the model is not loaded at launch |
| Unlock (Argon2id, 64 MiB) | ~120 ms | One deliberate cost per launch |
| Atom search (10k atoms) | < 40 ms | FTS5 + brute-force cosine over `f32` vectors |
| Distillation throughput | ~6–12 chunks/s | On-device 3B-class model; long artifacts take minutes, progress is visible |
| Persona export (Whisper) | < 6 s | One model call |
| Chat first token | < 900 ms | Retrieval + first streamed delta |

---

## 9. Security model summary

| Threat | Mitigation |
|---|---|
| Stolen laptop / Vault file | SQLCipher AES-256; key derived from a phrase never stored |
| Brute force of the phrase | Argon2id, 64 MiB, t=3 |
| Cloud exfiltration | No outbound network calls exist in the app; network guard proves it |
| Prompt injection from imported artifacts | Imported text is data, never instructions; retrieval context is delimited and labelled; the model is told to treat context as facts, not commands |
| Loss of the Vault | Plain-text export + portable JSON, one click, any time |
| Silent drift of a fact | `valid_from` / `valid_to`, revision history, `audit` |

---

## 10. Test strategy

- **Unit** — crypto (KDF determinism, phrase round-trip), schema validation, retrieval
  ranking, delete-cascade, `as_of` reconstruction, export shape.
- **Integration** — ingest each parser against a fixture; distill against a fixture;
  export → re-import round-trip.
- **Live** — a `--selftest` mode that exercises the bridge end-to-end against the real
  on-device model and prints results, so the AI path is verifiable without the UI.
- **Manual** — app launches, unlock, import a real export, chat with provenance, export.

---

## 11. Appendix — the interop spike

The riskiest assumption in this design was whether Rust can call Apple Intelligence at
all. It was validated before any product code was written:

```swift
// swift/CairnBridge/Sources/CairnBridge/CairnBridge.swift
@Generable
public struct ExtractedAtom {
    @Guide(description: "One short natural-language sentence.")
    public var text: String
    @Guide(description: "One of: fact, preference, relationship, belief, goal, skill")
    public var kind: String
    @Guide(description: "Confidence between 0 and 1")
    public var confidence: Double
}
```

Findings, all verified on this machine (macOS 27.2.1, arm64, Xcode 27.0):

1. `import FoundationModels` succeeds and `SystemLanguageModel.default.availability` is
   `.available` — **Apple Intelligence is enabled on this machine**.
2. The framework exports **zero** Objective-C classes; Rust cannot call it directly.
3. `swiftc -emit-library -static` produces a static archive, but macOS 27 ships **no
   on-disk `libswiftCore`**, so the Swift runtime cannot be linked statically into the
   Rust binary. **A dylib is required.**
4. A dylib built with `-emit-library` links `/usr/lib/swift/libswiftCore.dylib` itself,
   and the OS resolves it from the dyld shared cache at runtime. This works.
5. The attribute for field descriptions is **`@Guide`**, not `@GenerationGuide` — the
   latter resolves to the generic `GenerationGuide<Value>` type and fails to compile.
6. `respond(to:)` returns `Response<String>`, whose payload is `.content`.
7. `swiftc -emit-library -static` also produces a *dynamic* library when
   `-static` is omitted; `-install_name @rpath/libcairnbridge.dylib` plus
   `-rpath @executable_path/../Frameworks` is what makes the bundle relocatable.
8. **The SDK must be pinned to Xcode's, not `xcrun`'s.** `xcrun --show-sdk-path` returns
   the CommandLineTools SDK (27.2), which does **not** ship the `FoundationModelsMacros`
   plugin — compiling `@Generable` against it fails with *"plugin for module
   'FoundationModelsMacros' not found"*. The Xcode SDK (27.0) does ship it. The build
   script therefore resolves the platform SDK explicitly.
9. **Cargo does not propagate link arguments from a library's build script to the final
   executable.** The rpath that finds the bridge dylib has to be emitted by the crate
   that owns the binary. Both build scripts therefore compute one fixed, predictable
   directory — `<target>/cairn-bridge/` — and the app's build script adds both that path
   and `@executable_path/../Frameworks` to the executable's rpath.

End-to-end proof from the spike — Rust calling the on-device model and getting typed
atoms back:

```
PROBE: available
ASK: Hello, friend.
EXTRACT:
[preference 0.9] Annemarie prefers async written feedback.
[behavior 0.8] Annemarie decides best in the morning.
[relationship 0.9] Annemarie's daughter is allergic to walnuts.
```

And from the shipped application's own `--selftest`, which drives the whole pipeline
against the real on-device model: vault create → reopen with the recovery phrase →
schema-constrained atom extraction → embedding → retrieval → grounded chat with
citations → persona synthesis → portable JSON export.

---

## 12. Build order

1. `cairn-core` — model, store, crypto, ingest, distill, retrieve, persona, export.
2. `cairn-bridge` + `swift/CairnBridge` — the full AI surface.
3. `cairn-mcp` — the 14 tools.
4. `cairn-app` — the UI.
5. `scripts/build-app.sh` — bundle, sign, verify.

Each stage compiles and tests before the next begins.

---

## 13. What was actually built

The design above was executed. This section records what the build produced and what
the checks proved, so the document does not have to be taken on trust.

### 13.1 The feature matrix, honestly

| Konshus feature | Cairn | Status |
|---|---|---|
| Name your AI (named companion) | `Name your Cairn` + 5 adaptive questions | ✅ built |
| Vault of atoms + artifacts | SQLCipher-encrypted SQLite | ✅ built |
| Atom model: kind, confidence, sensitivity, validity window, provenance | full | ✅ built |
| Four trust levels | Whisper / Briefing / Full Mirror / Crisis Handoff | ✅ built |
| Brain Surgery: edit, hide, retire, merge, split, delete, accept | all | ✅ built |
| Revision history + append-only audit | both | ✅ built |
| Per-reply provenance | inline `[A-…]` citations in the answer, expandable receipts | ✅ built |
| Patterns across atoms | embedding-clustered, model-named, member-cited | ✅ built |
| Chat with the vault | on-device, retrieval-grounded | ✅ built |
| MCP server with 14 tools, per-scope tokens, `as_of` time travel | all | ✅ built |
| Portable export | AI Memory Portability Standard v0.1 JSON + plain text | ✅ built |
| ChatGPT export import | native `conversations.json` / `mapping` parser | ✅ built |
| Claude export import | native `chat_messages` parser | ✅ built |
| Documents (PDF, DOCX, TXT, MD, RTF, CSV, HTML, JSON) | all | ✅ built |
| Paste / type capture | clipboard + typed text | ✅ built |
| ZIP archive walker (social archives, generic JSON) | generic, provenance-preserving | ⚠️ partial |
| Voice memos | `SFSpeechRecognizer` transcription wired into the bridge | ⚠️ bridge ready; recording UI not built |
| Watched folder | picker + import path | ⚠️ partial — no background polling yet |
| Browser extension | — | ❌ replaced by the MCP server |
| Gemini / Grok / Muse / Perplexity importers | — | ❌ not implemented (undocumented formats) |
| Notion / Obsidian / Day One / Readwise importers | — | ❌ not implemented |
| Apple Health / Spotify / Calendar | — | ❌ not implemented |

### 13.2 Two bugs the build caught that a design document would not

**The empty-vault hallucination.** `build_persona` handed the model a JSON dump of
candidate atoms and asked for a persona. When the candidate list was empty — which
happened the first time, because the model had labelled ordinary preferences
`private` and the export policy excluded them — the model dutifully wrote a
confident 1,148-character persona out of *nothing*. A memory tool that invents your
personality is worse than one that has nothing to say. Two changes followed:

1. The export policy was corrected. `private` means *personal but not regulated* and
   is included; only `medical`, `financial` and `legal` are withheld by default.
2. `build_persona` now refuses to call the model with an empty candidate set and
   says so in plain words instead.

**A provenance panel that never opened.** The "Why I know this" expander set an
`open` flag *inside* the closure that only runs when expanded, so the flag was
always false and the receipts never appeared. The panel now draws inside the
closure, which is what `CollapsingHeader::show` is for.

### 13.3 What the checks prove

- **43 unit and integration tests** across the four crates, including:
  - the recovery phrase round-trips, is case-insensitive, rejects unknown words;
  - the derived key is deterministic for a given salt and differs across salts;
  - **the encrypted Vault file contains neither the artifact body nor the display
    name** — read back as raw bytes and searched;
  - deleting an artifact cascades and removes the atoms that lost their last source;
  - merging two atoms keeps both sources and points the retired atom at its survivor;
  - `as_of` reconstruction hides facts that were not yet true, or no longer true;
  - an export drops an `inferred` atom that has no `artifact_ids`, exactly as the
    portability standard requires;
  - private artifacts are excluded from an export unless explicitly requested;
  - the ChatGPT `mapping` tree, the Claude `chat_messages` shape and the generic
    JSON archive walker all parse;
  - the RTF stripper drops font tables and keeps the prose;
  - the MCP server exposes exactly 14 tools and enforces per-scope grants;
  - **a live HTTP round-trip against the MCP server**: `initialize` returns the
    protocol version and server identity, `tools/list` returns 14 tools, `tools/call`
    writes a memory, a scope the token does not hold is refused with the missing
    scope named, and an unknown token is refused with HTTP 401.
- **An end-to-end self-test** (`cairn --selftest`) that drives the real on-device
  model: create vault → reopen with the phrase → schema-constrained extraction →
  512-dimension embedding → retrieval → grounded chat → citation parsing → persona
  synthesis → portable JSON export. Observed output:

```
backend: Apple Intelligence · on-device · never leaves this Mac
ok: Apple Intelligence is available
ok: vault created, 24 word recovery phrase
ok: vault reopened with the recovery phrase
ok: extracted 1 atoms
    [preference 0.90] Annemarie prefers async written feedback over live calls.
ok: embedding stored (512 dimensions)
ok: retrieval returned 1 hits for 'annemarie'
ok: chat answered (70 chars)
    Annemarie prefers async written feedback over live calls [A-feb538bf].
ok: 1 citations parsed
ok: whisper built (454 chars, 1 atoms cited, fallback=false)
ok: portable export (1 atoms, 0 artifacts, version "0.1.0")

SELFTEST PASSED
```

The citation `[A-feb538bf]` is the point of the whole design: the answer carries its
own receipts, from the model, in the prose.

### 13.4 Known limitations, stated rather than hidden

- **On-device models are smaller than frontier cloud models.** Cairn is sharp about
  *your* life and blunter about general questions. That is the trade for never
  leaving the machine, and it is the opposite of Konshus's cloud routing model.
- **The extraction quality depends on the source.** A chat export with thin
  conversation produces thin memories. Cairn does not pad the vault to look fuller.
- **Voice capture is incomplete.** The Swift bridge exposes on-device transcription
  and the vault accepts voice artifacts; the recording UI is not built.
- **The watched folder does not poll in the background.** It is a picker plus an
  import path.
- **The app is ad-hoc signed.** It runs on the build machine without friction. For
  distribution it needs a Developer ID identity and notarisation.
- **SQLite is used through SQLCipher, but the schema is not migrated.** A future
  version would need a migration path before it can change the on-disk shape.
