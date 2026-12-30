# mupdf-compare

Test-only tool. It reads a PDF and Kommissar's redacted version of it with MuPDF,
and checks that only what had to go is gone.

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

The original decides what still has to be there. It fails a file if a term is
still readable, any other character is lost, moved or new, pages changed size or
number, the page looks different away from the redacted text, or MuPDF had to
repair the file. The same terms are also redacted with MuPDF, as a second opinion:
what it does differently is shown as a note, because it often takes neighbouring
letters away as well.

To compare many files, give it the `kommissar` program and a folder:

```
cargo run -- --folder ../../target/debug/kommissar /path/to/pdf/files
```

In each file it removes the most common longer word, everywhere, and compares. This
is part of the full `./check`, with the PDF files that pypdf and pikepdf test with.

**Limits**

- Agreement with MuPDF is a compatibility check, not proof of safety. It looks
  at page text and appearance only, not metadata, attachments or old revisions.
- MuPDF can leave text behind too. That is shown as a note, and the file being
  tested is still required to be clean.
- Of pages that were turned into pictures, only the rough appearance is compared.
- Notes and form fields that were left out on purpose are a note, not a failure.
- Files that MuPDF cannot read, or that have no text, are counted but not compared.
- Accidental loss of a word that is part of a search term is not reported.
- Use synthetic documents only: terms appear in the process list and output.
