//! Runs the real binary.

#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use kommissar_engine::worker::EXIT_PROTOCOL;
use kommissar_testdocs::{Pdf, hostile_pdf, marker};

fn kommissar(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kommissar"));
    command.args(args);
    command
}

fn worker(input: &[u8]) -> Output {
    let mut child = kommissar(&["worker"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn frame(body: &str) -> Vec<u8> {
    let length = u32::try_from(body.len()).unwrap();
    [&length.to_le_bytes(), body.as_bytes()].concat()
}

#[test]
fn status_reports_a_sandboxed_worker() {
    let out = kommissar(&["status"]).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("landlock, seccomp"), "{text}");
}

#[test]
fn unknown_commands_fail() {
    assert_eq!(kommissar(&["nonsense"]).status().unwrap().code(), Some(2));
    assert_eq!(kommissar(&[]).status().unwrap().code(), Some(2));
}

#[test]
fn worker_answers_the_documented_example() {
    let out = worker(&frame(include_str!(
        "../../../protocol/examples/hello-request.json"
    )));
    assert_eq!(out.status.code(), Some(0));
    let mut answer: serde_json::Value = serde_json::from_slice(&out.stdout[4..]).unwrap();
    answer["result"]["version"] = "0.1.0".into();
    let example = include_str!("../../../protocol/examples/hello-response.json");
    assert_eq!(
        answer,
        serde_json::from_str::<serde_json::Value>(example).unwrap()
    );
}

#[test]
fn worker_exits_cleanly_when_the_input_ends() {
    assert_eq!(worker(b"").status.code(), Some(0));
}

#[test]
fn worker_stops_on_garbage_without_repeating_it() {
    let out = worker(&frame("{\"id\": 1, \"method\": \"Zebedee Quill\"}"));
    assert_eq!(out.status.code(), Some(EXIT_PROTOCOL));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("Zebedee"));
    assert_eq!(worker(&[0xff; 64]).status.code(), Some(EXIT_PROTOCOL));
}

/// Reads the kernel's own record of the running worker, rather than trusting
/// what the worker says about itself.
#[test]
fn kernel_confirms_the_running_worker_is_restricted() {
    use std::io::Read;
    let mut child = kommissar(&["worker"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = frame(include_str!(
        "../../../protocol/examples/hello-request.json"
    ));
    child.stdin.as_mut().unwrap().write_all(&request).unwrap();
    child
        .stdout
        .as_mut()
        .unwrap()
        .read_exact(&mut [0; 4])
        .unwrap();
    let status = std::fs::read_to_string(format!("/proc/{}/status", child.id())).unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    let field = |name: &str| {
        let line = status.lines().find(|l| l.starts_with(name)).unwrap();
        line.split_whitespace().nth(1).unwrap().to_string()
    };
    assert_eq!(field("Seccomp:"), "2", "2 means a filter is active");
    assert_eq!(field("NoNewPrivs:"), "1");
    assert_eq!(field("Threads:"), "1");
}

fn run(folder: &Path, args: &[&str]) -> (Option<i32>, String) {
    let out = kommissar(args).current_dir(folder).output().unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.code(), String::from_utf8(text).unwrap())
}

#[test]
fn redacts_and_verifies_a_document() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    std::fs::write(folder.join("in.pdf"), hostile_pdf()).unwrap();
    let name = marker("page text");
    let terms = ["--term", name.as_str()];

    let (code, text) = run(folder, &[&["verify", "in.pdf"][..], &terms].concat());
    assert!(
        code == Some(1) && text.contains("Terms on pages: 1"),
        "{text}"
    );

    let redact = [&["redact", "in.pdf", "-o", "out.pdf"][..], &terms].concat();
    let (code, text) = run(folder, &redact);
    assert_eq!(code, Some(0), "{text}");
    assert!(text.contains("Term 1: 1 removed"), "{text}");
    assert!(
        text.contains("attachments") && !text.contains(&name),
        "{text}"
    );

    let (code, text) = run(folder, &[&["verify", "out.pdf"][..], &terms].concat());
    assert_eq!(code, Some(0), "{text}");

    // An existing file is only replaced on request, the input never.
    let (code, text) = run(folder, &redact);
    assert!(code == Some(1) && text.contains("already exists"), "{text}");
    assert_eq!(
        run(folder, &[&redact[..], &["--force"]].concat()).0,
        Some(0)
    );
    let onto_itself = [
        "redact", "in.pdf", "-o", "./in.pdf", "--force", "--term", "x",
    ];
    assert_eq!(run(folder, &onto_itself).0, Some(1));
    assert_eq!(std::fs::read(folder.join("in.pdf")).unwrap(), hostile_pdf());
}

#[test]
fn nothing_is_written_when_a_document_is_refused() {
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    std::fs::write(folder.join("in.pdf"), "not a PDF").unwrap();
    let (code, text) = run(
        folder,
        &["redact", "in.pdf", "-o", "out.pdf", "--term", "x"],
    );
    assert!(code == Some(1) && text.contains("not a PDF"), "{text}");
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1);
}

/// Drawing a page needs more of the system than anything else does.
#[test]
fn pages_can_be_flattened_inside_the_sandbox() {
    let mut pdf = Pdf::default();
    pdf.object(1, "<</Type/Catalog/Pages 2 0 R>>");
    pdf.object(2, "<</Type/Pages/Kids[3 0 R]/Count 1>>");
    let resources = "/Resources<</Font<</F 5 0 R>>>>";
    pdf.object(
        3,
        &format!("<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 100]/Contents 4 0 R{resources}>>"),
    );
    pdf.stream(
        4,
        "",
        "BT /F 12 Tf 10 50 Td (Zebedee) Tj ET unknown-operator (",
    );
    pdf.object(5, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>");
    let folder = tempfile::tempdir().unwrap();
    let folder = folder.path();
    std::fs::write(folder.join("in.pdf"), pdf.finish()).unwrap();
    let redact = ["redact", "in.pdf", "-o", "out.pdf", "--term", "zebedee"];
    let (code, text) = run(folder, &redact);
    assert!(code == Some(1) && text.contains("--flatten"), "{text}");
    let (code, text) = run(folder, &[&redact[..], &["--flatten"]].concat());
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("pictures: 1") && text.contains("Term 1: 1"),
        "{text}"
    );
}
