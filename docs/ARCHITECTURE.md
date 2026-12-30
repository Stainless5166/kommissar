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

Requests: `hello`, `open`, `page`, `find`, `select`, `scan`, `redact` and
`verify`. To cancel, the parent stops the worker. The application also stops it if
an answer takes more than a minute, or 15 minutes for scanning, redacting and
verifying; a worker cannot use more than an hour of processor time in any case.
Documents are passed as descriptors 3 (input) and 4 (output), announced by `kommissar worker --files N`.

The system-call list depends on the C library, not only on our code: a newer
glibc needed one more call than an older one. Test on the newest distribution,
not just the oldest.

### Dataflow

The purpose is to let the user see everything in a document, visible or not,
and to make sure that it is clean. The scanners and reviews point things out;
they do not certify anything, and the user decides.

```
 1 quick scan      known formats, hidden parts, page triage
        │
        ├── nothing to read ─► page skipped
        ├── text ────────────► 2a language scan ◄── seeds: findings, hidden parts
        └── images ──────────► 2b text recognition ──► 2a as each page is done
                                        │
 3 decision        everything in the application: accept, reject,
        │          mark texts and areas by hand
        ▼
 4 redaction       new file, in memory only
        │
        ├── 5a informed review: knows what had to go
        └── 5b blind review:    sees only the new file
        │
 6 look again      the clean copy, shown in the same way as the original;
                   save it, or go back to 3
```

| Stage | State |
|---|---|
| 1 quick scan | Works; its patterns are a placeholder |
| 2a language scan, 2b text recognition | Not there. Reported as "not run", with the pages that need them |
| 3 decision | Works in the application; on the command line only as options |
| 4 redaction | Works |
| 5a informed review | Works, as a search for leftovers of the job. To become a language review as well |
| 5b blind review | Runs stages 1 and 2 on the new file, so only stage 1 so far |
| 6 look again | Works |

Rules:

- Only 5a can stop a file from being saved: something the user wanted gone is
  still there. Everything else is advice.
- What did not run or could not be read is always said, never left out.
- Hidden parts are of two kinds. Those outside the pages, such as metadata,
  notes and earlier versions, are never copied. Text on the pages that cannot be
  seen (invisible, covered, white, off the page) goes unless the user keeps it.
- When in doubt, text counts as visible, because the user is asked about
  visible text and hidden text may go without a question.
- The application holds the original and the copy in memory files. Nothing is
  written to a disk before the user saves.
- A page is skipped only if there is certainly nothing to read: no letters or
  digits, no images, no unreadable characters, and no drawings that could be
  letters. Finding no known format does *not* clear a page, because a name
  matches no format. Pages with text always go to the language scan.
- A page can need both slow stages. On a page with text, drawings are not sent
  to text recognition, so words drawn as shapes there are missed.
- The two reviews run at the same time in separate workers, and neither sees the
  original. The blind one gets no findings, hidden parts or terms, so it also
  points out what the user kept on purpose.
- Format crates and detectors do not know each other. They share only the types
  in `kommissar-model`, and the engine joins them (`scan.rs`). A new format
  supplies `Contents`; a new detector takes text and returns ranges.
- A **passage** is text in reading order that knows where each character is. The
  scan and the redactor use the same code to order the characters.
- A **finding** is one text with every place it occurs. Accepting it removes that
  text in every place, unless the user excludes some (see Decisions).
- Findings go back to the redactor as text, not as positions. The redactor looks
  for them itself and refuses the job if one is not there, so a scan of another
  or a changed file cannot lead to a file that only seems clean.
- Removal is repeated until nothing matches, because taking something out can
  bring two parts of another text together.
- Findings are the only messages that contain document text. They exist to be
  shown to the user and must not be logged; `kommissar scan` prints them only
  with `--show`. An answer that is too large is an error, never cut short.

### Decisions

A decision is made for a single place, a text wherever it occurs, or an entity.
Everything that is found starts ticked, which means it will be removed. What the
user unticks is not redacted.

- An **entity** is a person or organisation with all its data: spellings of the
  name, address, numbers, dates. The language scan will propose entities; until it
  exists, every finding is on its own.
- Data that belongs to more than one entity, such as a shared address, belongs to
  none of them in the list. It is an entity of its own that says who shares it
  (`Entity::group`). A decision about a person never changes it.
- The engine gets the outcome, not the groups. A job has texts that go and texts
  that stay (`keep`), each for all or for single places. It locates each again
  itself, and refuses the job if an accepted finding is not there.
- A text that stays protects every shorter text inside it: with
  `z.quill@example.org` kept, removing "Quill" leaves the address alone. A choice
  for single places beats one for the whole document. In all other cases, such as
  texts that overlap in part, removal wins.
- Areas drawn by hand, and hidden text that is to go, are removed even where a
  text stays. Metadata and the other parts outside the pages are never copied,
  whatever is unticked.
- A text can stay in part. The job names the characters, and the application
  offers the last initial or all initials.
- 5a applies the same rules when it searches the pages. In the other parts of the
  file it searches for every text that has no exception.

Planned: classes such as all dates or invoice numbers, correcting entities by
hand (merge, split), and profiles as another origin of decisions. The narrowest
scope wins: place, text, entity, class.

### Processors

Who does an optional stage is a global setting, not one of a document. It is in
`~/.config/kommissar/config.toml`, and `kommissar-processors` is the only code
that reads or writes it. The application's settings page uses
`kommissar config --json` and `--set-json`.

So far there is one such stage, text recognition (`[ocr]`):

| `processor` | Meaning | Settings |
|---|---|---|
| `off` | Default. Pages with pictures are reported as not checked | |
| `internal` | Part of Kommissar | |
| `tesseract` | The program installed on this computer | Program, languages |
| `remote` | A service | Address, protocol, sign-in |

**All of them are stand-ins.** They can be chosen, and their settings are checked
(is the program installed, is the address encrypted), but none reads anything
yet. The stage stays "not run", with the reason.

- All processors are behind one trait, `TextRecognition`: the picture of a page
  goes in, words with places come out. They never get a file.
- They run outside the sandbox, because they start programs or use the network.
- Passwords and tokens are never in the settings. `secret` is the name of an entry
  in the desktop's password store. Reading that store is not built.
- Addresses must use `https`, except on this computer.
- Settings that are not understood are an error, never replaced by defaults.

### Optional services (planned)

Kommissar is complete without a network, and that stays the default. An
organisation can still connect its own services to a stage:

| Service | Stage | Is sent | Returns |
|---|---|---|---|
| Text recognition | 2b | A picture of one page | Text with places |
| Language or LLM provider | 2a, 5a, 5b | Text of the pages; for 2a and 5a also seeds | Findings and entities |
| Context | Before 2a | What the user looks up, such as a case number | Known entities, as seeds |
| Audit | After 4 and 6 | Counts, kinds, versions and who decided. Never content | Nothing |

- A stage does not know who does its work. Built-in and connected providers
  answer the same messages, so the pipeline above does not change.
- The worker that reads files never gets a network. A connector is a program of
  its own, `kommissar-connect`, which will read the settings under Processors. It
  gets the messages for one stage and no
  file. Without it installed there is no code that could send anything.
- Nothing is connected by default. The user or administrator names each service,
  the application shows what goes where before the first time, and it marks
  documents of which something was sent.
- Answers are not trusted. A provider can only point at text that the engine then
  finds itself; it can neither change a file nor clear one. What it returns is
  never treated as an instruction.
- A service that fails counts as "not run". It never stops the work.
- Context is personal data too. It is kept in memory and ends with the document.

### Detection

**`kommissar-detect` is a placeholder** with four plain patterns: email, phone,
National Insurance number and NHS number. It has no checksums, context or names.
The real scanner replaces the inside of `Scanner::scan` and keeps its interface:

1. **Patterns** with validation (NHS modulus 11, IBAN modulus 97, and so on)
2. **Context** words that raise or lower confidence
3. **Names** from a local model, plus allow and deny lists
4. **Merge** overlapping findings and attach the reason for each

### PDF redaction

The output is a new document that takes over only what is needed, so anything
unexpected is left behind instead of having to be found.

1. `lopdf` reads each page into a tree of drawing instructions. Each use of
   nested content gets its own copy, so one use can change without the others.
   What form fields and annotations show becomes ordinary page content.
2. A scratch copy is written in which every text and image instruction has a
   numbered tag. `hayro-interpret` draws it and reports every character, visible
   or not, with its tag, code, meaning and position. No guessing by order is needed.
3. The characters must match the bytes of their instruction, and the page as a
   whole must match a reading of the original file. Any difference stops the page.
4. Terms are searched for twice: in drawing order and in reading order. Case,
   accents, spaces, hyphens and line breaks are ignored.
5. Removed characters are replaced by a gap of the same width. Image pixels under
   an area are erased and the image is stored again. Drawings that reach into an
   area are removed; plain rectangles and straight lines, such as borders and
   backgrounds, only if they lie completely inside it.
6. Content of layers that are switched off is dropped, as are metadata,
   attachments, scripts, bookmarks, links and accessibility structure. The report
   says which of them were present.
7. The new document is written, with a new root and only what it refers to.

If any step cannot be done with confidence, the page is refused or, with
`--flatten`, replaced by a picture. It is never exported partly redacted.

Known limits:

- Encrypted files are refused, including those that open without a password.
- Form fields without a stored drawing are left out, and reported.
- An embedded font still shows which letters the document used, and its name is
  not inspected.
- The width of a gap can hint at what was removed.
- Text whose meaning the file does not give, and text in images, is reported as
  not checked.

### Verification

A redaction is accepted only if:

- every character that was not removed is still exactly where it was;
- a new search of the pages finds no term, and no text in the areas;
- a structural pass using `hayro-syntax`, a different parser from the one that
  wrote the file, finds no term in any string, name or decompressed stream;
- the file has one revision and none of the parts that are always dropped.

The worker checks this before it answers. The command line then has a second
worker, which never saw the original, check the finished file on disk, and only
then gives it its final name. The application does the
same, with the copy in memory instead of on disk.

The redactor and verifier share `hayro`'s font handling, so a mistake there could
hide from both. The tests therefore also read results with Poppler, MuPDF and
PDFium, run as external programs.

### MuPDF comparison

[`tools/mupdf-compare`](../tools/mupdf-compare/README.md) redacts the same file
with MuPDF and compares text and appearance with Kommissar's result. It calls the
system's `mutool` program and is outside the main Cargo workspace, so MuPDF is
never linked, bundled or a build requirement for the product.

### Fuzzing

`fuzz/run` feeds damaged input to the engine with libFuzzer: whole files, drawing
instructions in an otherwise good file, and protocol messages. Besides crashes and
hangs, it looks for results that still contain what had to go. It works with the
stable compiler, so it uses Clang's libFuzzer directly instead of `cargo fuzz`.

## Layout

Present now: `kommissar-model`, `kommissar-detect` (placeholder), `kommissar-processors` (stand-ins), `kommissar-pdf`, `kommissar-engine`, `kommissar-cli`, `kommissar-testdocs`, `app`,
`protocol`, `ci` and `tools`. The rest is planned.

```
crates/
  kommissar-model/      passages, findings, jobs, reports; later policies
  kommissar-detect/     patterns, context, names
  kommissar-processors/ settings and interface for OCR and later services
  kommissar-pdf/        PDF reading, redaction, rendering
  kommissar-package/    shared ZIP+XML layer; ODF and OOXML
  kommissar-tabular/    CSV and TSV
  kommissar-engine/     sandboxed worker and protocol (library)
  kommissar-cli/        builds the `kommissar` binary
  kommissar-testdocs/   generators for synthetic documents
app/                    C++ and QML application, builds `kommissar-gui`
profiles/               GDPR and health profiles (TOML)
protocol/examples/      messages shared by the Rust and C++ tests
fuzz/                   fuzzing of the PDF code and the protocol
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
| Fuzzing | libFuzzer on every parser and on the protocol (`fuzz/run`) |
| Lints | `clippy`, `rustfmt`, `clang-tidy`, `clang-format`, `qmllint` |
| Memory checks | AddressSanitizer and UBSan builds of the C++ code |
| PDF compatibility | `tools/mupdf-compare`, plus Poppler and PDFium |
| Supply chain | `cargo-deny`, REUSE licence data; `cargo-auditable` for releases |
| One command | `check` runs every linter, analyser and test for both languages and gives one pass or fail, locally and in CI |
| CI | GitHub Actions, in the three levels below |

| Event | Command | What runs |
|---|---|---|
| Push | `check --quick` | Formatting, licences, and whether the Rust code compiles |
| Pull request to `main` | `check --no-build --container` | All of that, every analyser for both languages, the vulnerability check, and the tests of the engine and the command line |
| Release tag `v*`, or started by hand | `check --container` | All of that, the application's build and its tests, the MuPDF comparison on real files, and fuzzing |

The tests of the Rust code compile what they test, but the application is not built
for a pull request. So a C++ mistake that only its tests can find shows up when a
release is made, or when `./check --container` is run by hand.

Library versions are recorded in `Cargo.lock` once M0 lands, not in this document.
