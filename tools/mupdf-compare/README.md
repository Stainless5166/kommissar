# mupdf-compare

Test-only tool. It redacts a PDF with MuPDF, then checks that Kommissar's
output for the same file agrees with the result.

MuPDF is run as the external `mutool` program. It is never linked, bundled or
downloaded, and nothing in the product depends on this directory. Install it
from your distribution (`mupdf-tools` on Debian, Ubuntu and openSUSE; `mupdf` on Fedora).

```
cargo run -- original.pdf redacted.pdf "Zebedee Quill"
```

| Exit code | Meaning |
|---|---|
| 0 | Compatible |
| 1 | Differences found |
| 2 | The comparison could not be made |

It fails a file if a term is still readable, other text was lost or kept,
pages changed size or number, pixels differ outside the redacted areas, or
MuPDF had to repair the file.

**Limits**

- Agreement with MuPDF is a compatibility check, not proof of safety. It looks
  at page text and appearance only, not metadata, attachments or old revisions.
- MuPDF can leave text behind too. That is shown as a note, and the file being
  tested is still required to be clean.
- Accidental loss of a word that is part of a search term is not reported.
- Use synthetic documents only: terms appear in the process list and output.
