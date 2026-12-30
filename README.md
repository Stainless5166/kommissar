# kommissar
A linux native data redaction and pii scanner utility

Kommissar finds personal data in PDF, OpenDocument, Microsoft Office and CSV
files, and produces a verified clean copy. It works entirely offline and is
designed for KDE Plasma 6.

**Status:** early development. The command line can redact PDFs; the application
starts its sandboxed engine, but cannot open documents yet.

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

## Redacting a PDF

```
kommissar redact letter.pdf -o clean.pdf --allow-uncleared \
    --term "Zebedee Quill" --area 1:50,60,200,90
kommissar verify clean.pdf --term "Zebedee Quill"
```

`kommissar scan letter.pdf` lists what looks like personal data, and
`redact --find all` removes it. The scanner is a placeholder: it knows a few
patterns such as email addresses and phone numbers, and no names.

A result is written only if two reviews clear it. One of them needs the scan for
names, which does not exist yet, so `--allow-uncleared` is needed for now.

The program is `build/release/bin/kommissar`. Text inside images is not found
either: the report lists the pages to look at. Do not rely on it for real
documents before v1.0 without checking the result yourself.

## Checking a change

```
./check --container
```

This runs every test, linter and analyser for both languages in the same
container as CI, and needs only Podman or Docker. Without `--container` it uses
the tools installed on your machine.

Licensed under GPL-3.0.
