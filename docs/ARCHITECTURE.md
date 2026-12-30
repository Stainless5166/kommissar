# Architecture and tooling

## The split: C++ for KDE, Rust for files

Kommissar uses both languages, separated by a **process boundary** rather than
linked together.

```
┌───────────────────────────┐         ┌──────────────────────────────┐
│ kommissar (C++/QML)       │  JSON   │ kommissar-engine (Rust)      │
│ Kirigami UI, review panel │ ──────► │ parse · detect · redact      │
│ portals, notifications    │ ◄────── │ render · verify              │
│ never parses a document   │ pixels  │ one sandboxed worker per file│
└───────────────────────────┘         └──────────────────────────────┘
                                                      ▲
                          kommissar CLI (Rust) ───────┘
```

Why processes instead of an in-process bridge (`cxx` or `cxx-qt`):

- Rust alone does not make parsing safe here: MuPDF is a C library. A separate
  process contains a memory-safety bug or crash in either language.
- The worker can drop privileges completely; a GUI process cannot.
- The CLI and GUI use exactly the same engine.
- No generated bindings, and each side builds and tests with its normal tools.

### Rules

1. The C++ side never opens, parses or previews document content. Pages arrive as
   rendered pixels and text positions.
2. The parent opens files and passes **file descriptors**. The worker never sees paths.
3. The worker locks itself down before reading any input: Landlock for files,
   seccomp for system calls (no sockets), and memory and CPU limits. If this
   fails, it exits.
4. The parent writes the final file atomically, and only after verification passes.
5. Document text never appears in logs, crash reports or error messages.

### Protocol

Length-prefixed JSON messages over stdin and stdout, starting with a version
handshake. Page images travel through shared memory (`memfd`). Rust types are
the source of truth and generate a JSON Schema; C++ tests validate against it.
Core requests: `open`, `render`, `detect`, `redact`, `verify`, `cancel`.

### Detection

Every format is reduced to the same model: text spans, each with a link back to
its exact source. Detectors only see spans, so they work for all formats.

1. **Patterns** with validation (NHS modulus 11, IBAN modulus 97, and so on)
2. **Context** words that raise or lower confidence
3. **Names** from a local model, plus allow and deny lists
4. **Merge** overlapping findings and attach the reason for each

Matching runs on text joined across spans, because one name is often split
between several formatting runs. Do not rely on the PDF library's string search:
in our experiment two MuPDF bindings returned different numbers of matches for
the same file.

### Verification

A redaction is accepted only if, after a full rewrite:

- detection run again finds none of the accepted findings;
- a separate structural reader, sharing no code with the redaction library,
  walks every string and decompressed stream without finding a removed value;
- no earlier revision, attachment or metadata that should be gone remains.

CI adds independent readers (Poppler and PDFium) as further cross-checks.

## Planned layout

```
crates/
  kommissar-model/      spans, findings, policies
  kommissar-detect/     patterns, context, names
  kommissar-pdf/        PDF reading, redaction, rendering
  kommissar-package/    shared ZIP+XML layer; ODF and OOXML
  kommissar-tabular/    CSV and TSV
  kommissar-verify/     independent output checks
  kommissar-engine/     sandboxed worker and protocol
  kommissar-cli/        command-line tool
app/                    C++ and QML application
profiles/               GDPR and health profiles (TOML)
tests/corpus/           generators for synthetic documents
packaging/              Flatpak manifest, desktop and AppStream files
```

Office and ODF test files are generated during the test run, not committed.

## Tools

### Engine (Rust)

| Need | Choice | Notes |
|---|---|---|
| PDF redaction and rendering | `mupdf` | AGPL-3.0. True redaction confirmed by experiment. Disable default features to drop JavaScript and unused formats |
| PDF structural verification | `lopdf` | MIT, pure Rust, independent of MuPDF |
| ZIP and XML | `zip`, `quick-xml` | One layer for ODF and OOXML. Edits parts directly so untouched content is preserved |
| CSV and encodings | `csv`, `encoding_rs` | |
| Pattern matching | `regex`, `aho-corasick` | Linear-time matching, so no regex denial of service |
| Identifier validation | `phonenumber`, `iban_validate`, `nhs-number` | |
| Name detection | `ort` (ONNX Runtime) with `tokenizers` | Pre-1.0: pin exactly. `gline-rs` pins an older `ort` and enables HTTP in `tokenizers`, so call `ort` directly |
| Sandbox | `landlock`, `seccompiler` | Confirm behaviour inside Flatpak during M0 |

### Application (C++)

| Need | Choice |
|---|---|
| Language and UI | C++20, Qt 6, QML, Kirigami |
| Build | CMake with Extra CMake Modules; Corrosion to drive Cargo |
| KDE Frameworks | KCoreAddons, KI18n, KConfig, KCrash, KNotifications |
| File access | XDG desktop portals |
| Dolphin | Service menu file first; a compiled plugin only if needed |

Proposed minimum: Qt 6.8 and KDE Frameworks 6.20, to be confirmed in M0.
Development and CI use the KDE Flatpak SDK or a current distribution container,
because older long-term-support releases do not carry KDE Frameworks 6.

### Quality

| Need | Choice |
|---|---|
| Rust tests | `cargo test`, `proptest`, `insta` |
| C++ and QML tests | Qt Test, Qt Quick Test, `ctest` |
| Fuzzing | `cargo-fuzz` on every parser and on the protocol |
| Lints | `clippy`, `rustfmt`, `clang-tidy`, `clang-format`, `qmllint` |
| Memory checks | AddressSanitizer and UBSan builds of the C++ code and MuPDF |
| Supply chain | `cargo-deny`, `cargo-auditable`, REUSE licence headers |
| CI | GitHub Actions |

Library versions are recorded in `Cargo.lock` once M0 lands, not in this document.
