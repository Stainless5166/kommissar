# Architecture and tooling

## The split: C++ for KDE, Rust for files

Kommissar uses both languages, separated by a **process boundary** rather than
linked together.

```
┌───────────────────────────┐         ┌──────────────────────────────┐
│ kommissar-gui (C++/QML)   │  JSON   │ kommissar worker (Rust)      │
│ Kirigami UI, review panel │ ──────► │ parse · detect · redact      │
│ portals, notifications    │ ◄────── │ render · verify              │
│ never parses a document   │ pixels  │ one sandboxed process per file│
└───────────────────────────┘         └──────────────────────────────┘
                                                      ▲
        kommissar scan / redact / verify (Rust) ──────┘
```

There are two binaries:

| Binary | Language | Role |
|---|---|---|
| `kommissar-gui` | C++ | The desktop application |
| `kommissar` | Rust | Command-line tool. `kommissar worker` is the sandboxed engine, started by the application or by the command line itself |


Why processes instead of an in-process bridge (`cxx` or `cxx-qt`):

- Rust prevents most memory-safety bugs, but not crashes, runaway memory use or
  endless loops caused by a hostile file. A separate process contains those, and
  also contains ONNX Runtime, which is C++.
- The worker can drop privileges completely; a GUI process cannot.
- The CLI and GUI use exactly the same engine.
- No generated bindings, and each side builds and tests with its normal tools.

### Rules

1. The C++ side never opens, parses or previews document content. Pages arrive as
   rendered pixels and text positions.
2. The parent opens files and passes **file descriptors**. The worker never sees paths.
3. The worker locks itself down before reading any input: Landlock for files,
   seccomp for system calls (no sockets, no new programs, no executable
   memory), and a memory limit. If this fails, it exits. Runaway processing time
   is handled by the parent, which stops a worker that does not answer.
4. The parent writes the final file atomically, and only after verification passes.
5. Document text never appears in logs, crash reports or error messages.

### Separate workers per file type (later)

v1 has one worker that handles every format. It can later be split into, for
example, `kommissar-worker-pdf` and `kommissar-worker-office`, so that each
carries only the parsers and system-call permissions it needs. To keep that open:

- the handshake states which formats and operations a worker supports;
- one function on each side chooses which program to start for a file type;
- format crates do not depend on each other, only on `kommissar-model`;
- workers are found only in the installation directory, never through `PATH`
  or user settings, so this cannot become a way to load untrusted code.

### Protocol

Length-prefixed JSON messages over stdin and stdout, starting with a version
handshake. Page images travel through shared memory (`memfd`). Errors are fixed
codes, so document text cannot reach a log through them. The example messages in
`protocol/examples` are read by both the Rust and the C++ tests, which keeps the
two implementations in step.

Version 1 has only `hello`. Planned requests: `open`, `render`, `detect`,
`redact`, `verify`, `cancel`.

The system-call list depends on the C library, not only on our code: a newer
glibc needed one more call than an older one. Test on the newest distribution,
not just the oldest.

### Detection

Every format is reduced to the same model: text spans, each with a link back to
its exact source. Detectors only see spans, so they work for all formats.

1. **Patterns** with validation (NHS modulus 11, IBAN modulus 97, and so on)
2. **Context** words that raise or lower confidence
3. **Names** from a local model, plus allow and deny lists
4. **Merge** overlapping findings and attach the reason for each

Matching runs on text joined across spans, because one name is often split
between several formatting runs. Do not rely on a PDF library's string search:
in our experiment, different MuPDF versions and bindings returned different
numbers of matches for the same file.

### PDF redaction

1. `hayro-interpret` runs the page and reports every glyph with its character
   code, Unicode text and position, including invisible text.
2. Findings and drawn boxes select glyphs to remove.
3. `lopdf` decodes the same content, and each text instruction is matched to the
   reported glyphs in order. Any disagreement in count or character code stops
   the redaction of that page.
4. Selected glyphs are deleted and replaced by an equal amount of spacing, so
   the remaining text does not move.
5. Nested content used in several places is copied before it is changed, so that
   only the intended use is affected.
6. Images under a box are decoded, erased and re-encoded.
7. The document is written as a new file with unused objects dropped.

If step 3 or 6 cannot be done with confidence, the page is refused or flattened
to a picture. It is never exported partly redacted.

### Verification

A redaction is accepted only if, after a full rewrite:

- detection run again finds none of the accepted findings;
- a structural pass using `hayro-syntax`, a different parser from the one that
  wrote the file, walks every string and decompressed stream without finding a
  removed value;
- no earlier revision, attachment or metadata that should be gone remains.

The redactor and verifier share `hayro`'s font handling, so a mistake there could
hide from both. CI therefore also reads the output with Poppler, PDFium and
MuPDF, run as external programs.

### MuPDF comparison

[`tools/mupdf-compare`](../tools/mupdf-compare/README.md) redacts the same file
with MuPDF and compares text and appearance with Kommissar's result. It calls the
system's `mutool` program and is outside the main Cargo workspace, so MuPDF is
never linked, bundled or a build requirement for the product.

## Layout

Present now: `kommissar-engine`, `kommissar-cli`, `kommissar-testdocs`, `app`,
`protocol`, `ci` and `tools`. The rest is planned.

```
crates/
  kommissar-model/      spans, findings, policies
  kommissar-detect/     patterns, context, names
  kommissar-pdf/        PDF reading, redaction, rendering
  kommissar-package/    shared ZIP+XML layer; ODF and OOXML
  kommissar-tabular/    CSV and TSV
  kommissar-verify/     independent output checks
  kommissar-engine/     sandboxed worker and protocol (library)
  kommissar-cli/        builds the `kommissar` binary
  kommissar-testdocs/   generators for synthetic documents
app/                    C++ and QML application, builds `kommissar-gui`
profiles/               GDPR and health profiles (TOML)
protocol/examples/      messages shared by the Rust and C++ tests
ci/                     development and CI container
tools/mupdf-compare/    test-only comparison with MuPDF (exists now)
packaging/              Flatpak manifest, desktop and AppStream files
```

Office and ODF test files are generated during the test run, not committed.

## Tools

### Engine (Rust)

| Need | Choice | Notes |
|---|---|---|
| PDF reading and rendering | `hayro`, `hayro-interpret`, `hayro-syntax` | Apache-2.0 or MIT, pure Rust, `unsafe` code forbidden. Pre-1.0: pin exactly |
| PDF rewriting | `lopdf` | MIT, pure Rust |
| ZIP and XML | `zip`, `quick-xml` | One layer for ODF and OOXML. Edits parts directly so untouched content is preserved |
| CSV and encodings | `csv`, `encoding_rs` | |
| Pattern matching | `regex`, `aho-corasick` | Linear-time matching, so no regex denial of service |
| Identifier validation | `phonenumber`, `iban_validate`, `nhs-number` | |
| Name detection | `ort` (ONNX Runtime) with `tokenizers` | Pre-1.0: pin exactly. `gline-rs` pins an older `ort` and enables HTTP in `tokenizers`, so call `ort` directly |
| Sandbox | `landlock`, `seccompiler` | All sandbox tests also pass inside Flatpak (checked by hand with 1.14) |

### Toolchain

LLVM is used throughout: Clang for C++, LLD to link both languages, and rustc,
which is itself built on LLVM. It is set in `CMakePresets.json` and
`.cargo/config.toml`. The C++ standard library is GNU `libstdc++`, because Qt and
KDE Frameworks are built against it and LLVM's `libc++` is not compatible.

### Application (C++)

| Need | Choice |
|---|---|
| Language and UI | C++20, Qt 6, QML, Kirigami |
| Build | CMake 3.29 with Extra CMake Modules and Ninja; Corrosion to drive Cargo |
| KDE Frameworks | KCoreAddons, KI18n; Kirigami from QML. KConfig and KNotifications when needed. Not KCrash, because its reports could contain document text |
| File access | XDG desktop portals |
| Dolphin | Service menu file first; a compiled plugin only if needed |

Declared minimum: Qt 6.8 and KDE Frameworks 6.20. CI tests Qt 6.10 and Frameworks
6.24 on Ubuntu 26.04 (`ci/Containerfile`); older versions are untested.

### Quality

| Need | Choice |
|---|---|
| Rust tests | `cargo test`, `proptest`, `insta` |
| C++ and QML tests | Qt Test, Qt Quick Test, `ctest` |
| Fuzzing | `cargo-fuzz` on every parser and on the protocol |
| Lints | `clippy`, `rustfmt`, `clang-tidy`, `clang-format`, `qmllint` |
| Memory checks | AddressSanitizer and UBSan builds of the C++ code |
| PDF compatibility | `tools/mupdf-compare`, plus Poppler and PDFium |
| Supply chain | `cargo-deny`, REUSE licence data; `cargo-auditable` for releases |
| One command | `check` runs every linter, analyser and test for both languages and gives one pass or fail, locally and in CI |
| CI | GitHub Actions |

Library versions are recorded in `Cargo.lock` once M0 lands, not in this document.
