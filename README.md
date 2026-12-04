# Cairn

> **A cairn is a hand-built stack of stones that marks where you have been.**
> Each stone is a thing you picked up and carried. Together they say: *this is the road you walked.*

**Cairn is a private, portable memory for your AI.** It runs entirely on your Mac, backed by
Apple Intelligence on-device. Your memories, your voice, your call — kept where you can see
them, edit them, export them, and take them with you.

This is a standalone macOS application written in Rust. Nothing is uploaded, nothing is
trained on, and there is no account.

---

## Get it

**Free** — the built app, in one download:

**[github.com/TheSolAI/Cairn/releases/download/v1.0.0/Cairn-1.0.0.zip](https://github.com/TheSolAI/Cairn/releases/download/v1.0.0/Cairn-1.0.0.zip)**

Unzip it and double-click `Cairn.app`. No installer, no account, no network calls — the
app never phones home, because it has nothing to phone home about.

Requires **macOS 26 or later on Apple silicon**, with **Apple Intelligence** enabled.
The source is MIT licensed and free on GitHub, and the release carries it too. If you
would rather build it yourself, [Build it](#build-it) is how.

---

## What it does

- **Captures** your AI history and your life artifacts — ChatGPT and Claude exports,
  documents, journals, pasted text, voice memos, a watched folder.
- **Distils** them into *atoms*: small, sourced facts, each with a confidence and a
  provenance trail back to the exact artifact it came from.
- **Finds patterns** across those atoms — the themes that keep coming back.
- **Talks to you** with Apple Intelligence, grounded in your own memories, and shows you
  exactly which memories it used for each answer.
- **Lets you operate on that memory**: edit, hide, retire, merge, split or delete any atom,
  with the history of every change kept.
- **Exports** four versions of you — Whisper, Briefing, Full Mirror and Crisis Handoff —
  plus a portable JSON file in the open
  [AI Memory Portability Standard](https://konshus.ai/ai-memory-portability-standard).
- **Serves an MCP server** on localhost, so Claude Desktop, Cursor, Zed or ChatGPT can
  read your vault with scoped, revocable tokens.

## Build it

Requires macOS 26 or later on Apple silicon, with Apple Intelligence enabled, plus
Xcode (for the Swift bridge) and a Rust toolchain.

```bash
./scripts/build-app.sh
```

That produces `dist/Cairn.app` — double-clickable, self-contained, no installer.

To run the checks instead:

```bash
cargo test              # 43 unit and integration tests
cargo run -p cairn-app -- --selftest   # end-to-end against the real on-device model
```

## How it is put together

```
cairn/
├── crates/
│   ├── cairn-core/     domain model, encrypted store, distillation, retrieval, exports
│   ├── cairn-bridge/   Rust FFI over the Swift shim
│   ├── cairn-mcp/      the MCP server and its 14 tools
│   └── cairn-app/      the eframe/egui application
├── swift/CairnBridge/  the FoundationModels shim (C ABI)
├── scripts/            build and icon scripts
└── DESIGN.md           the full design document
```

The one genuinely hard constraint: **`FoundationModels` is Swift-only.** It exports zero
Objective-C classes, so Rust cannot call it directly, and macOS 27 ships no on-disk
`libswiftCore`, so the Swift runtime cannot be linked statically either. The answer is a
narrow Swift dylib with a C ABI, linked into the Rust binary at `@rpath`. `DESIGN.md` §11
documents how that was established, including the two traps (the SDK must be Xcode's, and
the attribute is `@Guide`, not `@GenerationGuide`).

## Privacy

- The Vault is encrypted at rest with **SQLCipher** (AES-256). The key is derived from a
  24-word recovery phrase with **Argon2id**. The phrase is shown once and never stored —
  not by the app, not anywhere.
- The app makes **no outbound network connections**. The MCP listener binds `127.0.0.1`
  and cannot be reached from the network.
- Exports are plain text and portable JSON. Delete everything in one click, with an
  audit trail recording that it happened.

## Licence

MIT. See [LICENSE](LICENSE).
