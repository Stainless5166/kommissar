# kommissar
A linux native data redaction and pii scanner utility

Kommissar finds personal data in PDF, OpenDocument, Microsoft Office and CSV
files, shows what is hidden in them, and makes a clean copy. It works entirely offline and is
designed for KDE Plasma 6.

**Status:** early development. PDFs can be opened, looked through and redacted,
in the application and on the command line. Names are not found automatically yet.

- [v1 roadmap and goals](ROADMAP.md)
- [Architecture and tooling](docs/ARCHITECTURE.md)

## Building

You need Clang, LLD, CMake 3.29, Ninja, Rust 1.93, Corrosion, Qt 6.8, and KDE
Frameworks 6.20 with Extra CMake Modules and Kirigami. `ci/Containerfile` lists
the exact Ubuntu 26.04 packages.

```
cmake --preset release
cmake --build --preset release
./build/release/bin/kommissar-gui
```

## Using the application

Open or drop a PDF. The list on the right shows what looks like personal data,
text on the pages that you cannot see, and what is hidden in the file. Type a
name to remove it everywhere, or use *Mark Area* to draw boxes. What you untick
stays. Open an entry to choose single places, or use its menu to keep initials.
*Create Clean
Copy* shows the result in the same way, so that you can look through it before
you save it.

## Redacting a PDF on the command line

```
kommissar redact letter.pdf -o clean.pdf \
    --term "Zebedee Quill" --area 1:50,60,200,90
kommissar verify clean.pdf --term "Zebedee Quill"
```

`kommissar scan letter.pdf` lists hidden parts and what looks like personal data, and
`redact --find all` removes it. The scanner is a placeholder: it knows a few
patterns such as email addresses and phone numbers, and no names.

The program is `build/release/bin/kommissar`. Text inside images is not found
either: the report lists the pages to look at. Do not rely on it for real
documents before v1.0 without checking the result yourself.

`--keep "z.quill@example.org"` leaves a text alone even where something to remove is
part of it.

`kommissar config` shows the global settings. The OCR processor can be off, built
in, a local Tesseract or a remote service, but these are stand-ins: nothing reads
text in pictures yet. The application has the same under *Settings*.

## Checking a change

```
./check --container
```

This builds the application and runs every test, linter and analyser for both
languages in the same container as CI, and needs only Podman or Docker. Without
`--container` it uses the tools installed on your machine; `KOMMISSAR_CORPUS` then
names a folder with PDF files for the MuPDF comparison.

Two shorter versions are what CI runs for a push and for a pull request. Only a
release builds and tests the application there, so run the full check after changing it.

```
./check --quick
./check --no-build --container
```

Licensed under GPL-3.0.
