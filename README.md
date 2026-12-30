# kommissar
A linux native data redaction and pii scanner utility

Kommissar finds personal data in PDF, OpenDocument, Microsoft Office and CSV
files, and produces a verified clean copy. It works entirely offline and is
designed for KDE Plasma 6.

**Status:** early development. The application starts its sandboxed engine, but
cannot open documents yet.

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

## Checking a change

```
./check --container
```

This runs every test, linter and analyser for both languages in the same
container as CI, and needs only Podman or Docker. Without `--container` it uses
the tools installed on your machine.

Licensed under GPL-3.0.
