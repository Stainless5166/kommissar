# Kommissar v1 roadmap

Kommissar finds personal data in documents and produces a clean copy that has
been checked for leftovers. It runs entirely on the user's own Linux machine,
as a native KDE Plasma 6 application with a matching command-line tool.

How it is built is covered in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Goals

1. **Removal is real.** Redacted content is deleted from the file, not covered.
2. **Every export is verified.** The output is reopened and searched again
   before the user is told it is clean. If verification fails, no output is written.
3. **People are found, not just patterns.** Names are detected as well as
   numbers, emails and identifiers.
4. **The user decides.** Findings are suggestions with a reason and a
   confidence. Nothing is removed without review unless a batch policy says so.
5. **Offline and complete by default.** No telemetry, and nothing leaves the
   machine unless the user chooses a remote service for a stage and enters its
   address. Any model download is explicit and checksum-verified.
6. **Originals are never modified.** Output is always a new file.
7. **Limits are visible.** Anything Kommissar could not inspect is reported
   as "not checked", never as "clean".

## v1 scope

| Format | Detect | Redact | Notes |
|---|---|---|---|
| PDF | Yes | Yes | Pages, forms, annotations, attachments, bookmarks, metadata |
| ODT, ODS, ODP | Yes | Yes | Includes tracked changes, comments and metadata |
| DOCX, XLSX, PPTX | Yes | Yes | Same treatment; hidden sheets and cached values included |
| CSV, TSV, plain text | Yes | Yes | Per-column rules for tabular data |

Built-in profiles:

- **UK/EU GDPR:** names, postal addresses, emails, phone numbers, dates of birth,
  National Insurance numbers, IBANs, IP addresses. Terms suggesting
  special-category data are flagged for review.
- **Health data:** NHS numbers, record numbers in a user-defined format, dates of
  birth, and coverage mapped to the 18 HIPAA Safe Harbor identifier types.
  Types that cannot be detected automatically, such as photographs, are listed
  for manual review.

A profile helps a person meet an obligation. It does not certify compliance,
and the interface and reports must not suggest that it does.

### Not in v1

- OCR. This is important and planned as v1.1 (see "After v1"). Until then,
  scanned pages can be redacted by drawing boxes, and are reported as
  "not checked" for text. The global "OCR processor" setting exists already, but
  its choices (built in, local Tesseract, remote service) are stand-ins.
- Standalone images, email archives, and legacy DOC, XLS and PPT files
- PCI DSS and secrets profiles
- Whole-disk discovery, clipboard monitoring, and server or multi-user use
- Reversible pseudonymisation (no re-identification key is ever saved)
- Files containing macros, or that are encrypted without a password supplied:
  refused with an explanation

## Milestones

Each milestone ends in something that runs. The order puts PDF first and
proves safety before breadth.

### M0: Foundations (done)
- Cargo workspace and CMake project; one command builds both
- Engine protocol, version 1, and a C++ window that talks to a Rust worker
- A single `check` command for all tests, lints, licence and vulnerability checks
  in both languages, run locally and in CI
- CI in three levels: quick on a push, everything but the application's build on
  a pull request, and the whole application on a release
- Synthetic test-document generator (no real personal data, ever)

**Done when** CI builds from a clean checkout and the window shows a reply
from a sandboxed worker.

### M1: PDF redaction by hand
The largest and riskiest milestone, because Kommissar has its own PDF redactor
rather than relying on a library's.

- Open and view a PDF; select text or draw a box; export
- Remove individual glyphs without moving the text around them, including in
  nested content blocks (form XObjects)
- Erase image pixels and vector artwork under a box
- Where a page uses something the redactor cannot rewrite safely, refuse, or
  offer to replace that page with a flattened picture
- Removal across every place listed under "PDF leak checklist" below
- Verification step and full rewrite of the output
- `kommissar redact` and `kommissar verify` commands

**Progress:** everything in this list is built. The application also shows hidden
parts, and texts can be kept, removed in single places, or removed except for an
initial. What is left is to use it on a real Plasma desktop: so far the window
has only been tested without one.

**Done when** the hostile PDF set leaves no marker recoverable by any of three
independent PDF readers (Poppler, PDFium and MuPDF), and the
[MuPDF comparison](tools/mupdf-compare/README.md) passes on the agreed test set:
the PDF files that pypdf and pikepdf test with, as far as MuPDF can read them.

### M2: Finding people and personal data
The scan has stages: a quick one that also sorts the pages, then a language scan
seeded by it, with text recognition in parallel. Two reviews of the clean copy
run in parallel, one with and one without the earlier context. They point things
out; the user decides. See [Dataflow](docs/ARCHITECTURE.md#dataflow).

Decisions get finer: for one place, a text, a person with all their data, or a
class such as dates or invoice numbers; and to remove, to keep, or to keep in
part, such as the initial of a last name. See
[Decisions](docs/ARCHITECTURE.md#decisions). Single places, texts, keeping and
initials work, and so does the grouping by person. What is missing is the
language scan that recognises the persons, and decisions about classes.

The stages are defined so that other providers can answer the same messages
later. See [Optional services](docs/ARCHITECTURE.md#optional-services-planned).

**Progress:** this flow works from end to end with a placeholder quick scan of
four plain patterns. The language scan and text recognition are reported as not
run.

- Pattern detectors with checksum validation and surrounding-word context
- Name detection with a local model, plus user allow and deny lists
- Review panel: accept, reject, apply to all matches in the document
- Benchmark set and accuracy figures published in the repository

**Done when** accuracy targets are met and `kommissar scan` works on PDFs.

### M3: OpenDocument, CSV and text
- Package reader with limits on size, nesting and compression ratio
- Text matched across formatting boundaries, then replaced in place
- CSV column rules: remove, mask, or replace with consistent labels (`PERSON_1`)

**Done when** redacted files open without a repair prompt in LibreOffice and
pass verification.

### M4: Microsoft Office formats
- DOCX, XLSX and PPTX on the same package layer
- Spreadsheet specifics: hidden rows and sheets, shared strings, cached formula
  results, pivot caches, defined names, comments, external links

**Done when** the Office hostile set passes verification and files reopen cleanly.

### M5: Profiles, batch and reports
- GDPR and health profiles, editable as TOML
- Batch mode for folders, with a review queue
- Report in HTML and JSON: categories, counts, rules used, file hashes, items
  not checked. It never contains the values removed.
- Dolphin "Redact with Kommissar" context-menu entry

**Done when** a mixed folder can be processed end to end from both the
application and the command line.

### M6: Hardening and v1.0
- Fuzzing of every parser entry point; external security review if possible
- Accessibility (keyboard, screen reader), translation, user handbook
- Flatpak release, signed artefacts and software bill of materials

**Done when** the release checklist below is fully met.

## After v1

**v1.1: OCR and scanned documents.** Find text in scanned pages and in images
inside documents, then erase the matching pixels and any hidden text layer.
Four v1 decisions keep this straightforward to add:

- every finding points to an area on a page, whether or not text exists there;
- M1 already erases image pixels under an area;
- scanned pages are identified and reported from M1 onwards;
- who does it is a global setting, with an interface that every processor uses.

**Later: optional services.** Text recognition, language or LLM providers, context
from an API, and an audit server, each connected to one stage by a separate
program. Kommissar stays complete without them. See
[Optional services](docs/ARCHITECTURE.md#optional-services-planned).

## PDF leak checklist

M1 must handle each of these, with a test for each:

page text · invisible text · text split across fonts or runs · text inside
images · vector artwork · form field values and appearances · annotations and
their replies · attachments · bookmarks · document and XMP metadata ·
page thumbnails · optional layers · JavaScript · structure-tree alternative text ·
earlier revisions kept by incremental saves · leftover unused objects

Text inside images cannot be *found* without OCR. In v1, "handle" for images
means pixels under a box are erased and the image is reported as not checked.

### What the first experiment showed

A throwaway test planted one fake name throughout a PDF, then tried several approaches:

| Approach | Result |
|---|---|
| Draw black boxes | Name still selectable in the page text |
| MuPDF redaction, normal save | Page text clean; name left in form field, attachment and metadata |
| MuPDF redaction, metadata scrub, full rewrite | Attachment and metadata clean; **name still in the form field** |
| Any of the above | Text inside the image was never detected |

So even a mature library's redaction does not cover the whole checklist, and
verification has to look beyond page text.

A second experiment tested removal in pure Rust, using `hayro-interpret` to
locate glyphs and `lopdf` to rewrite the page. It removed the name from simple
and embedded fonts, including the copy split across two fonts, and the text that
followed did not move. It did not attempt nested content blocks, form fields or
images; the MuPDF comparison correctly failed the output for the first two.

## v1.0 release checklist

Percentages are proposed starting targets, to be confirmed against the M2 benchmark.

- [ ] Zero recoverable markers across all hostile document sets
- [ ] At least 99% recall for checksummed or fixed-format identifiers
- [ ] At least 95% recall for person names in English, with precision published
- [ ] Every parser fuzzed in the release run with no open crashes
- [ ] Engine worker has no network access and no filesystem access beyond the
      files it was handed, proven by tests
- [ ] No original file modified in any test, including crash and disk-full cases
- [ ] All main tasks possible by keyboard alone

## Open decisions

| Decision | Recommendation | Needed by |
|---|---|---|
| Pages the redactor cannot rewrite safely | Offer to flatten to a picture, with a warning that text will no longer be selectable | M1 |
| Name-detection model | Benchmark small GLiNER models; check each licence at source before shipping | M2 |
| Languages for name detection | English first | M2 |
| Distribution beyond Flatpak | Flatpak first, distribution packages after v1.0 | M6 |

Decided: MuPDF is used only as an external test tool, never shipped or linked.
OCR follows v1. Kommissar ships two binaries, one C++ and one Rust; workers may
later be split by file type, and optional connectors will be a program of their own.

## Main risks

| Risk | Response |
|---|---|
| Missed personal data creates false confidence | Mandatory review, "not checked" reporting, published accuracy |
| Our own PDF redactor misses an unusual construct | Refuse or flatten what is not understood; verify every export; compare with three other PDF readers in the tests |
| `hayro` is young and its text extraction is described as experimental | Pin versions, keep it behind our own interface, contribute fixes upstream |
| A crafted file attacks the parser | Isolated worker per document, fuzzing, resource limits |
| Name model is too large or slow for a desktop | Optional download; patterns and lists work without it |
| Rewriting Office files breaks them | Change only affected parts; reopen tests in LibreOffice |
