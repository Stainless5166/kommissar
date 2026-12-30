//! Runs the real binary.

#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::process::{Command, Output, Stdio};

use kommissar_engine::worker::EXIT_PROTOCOL;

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
