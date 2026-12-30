//! Tries to break each sandbox layer from inside.
//!
//! Every probe runs in its own process, because the restrictions are permanent
//! and a violation is fatal. This replaces the usual test harness, which
//! would start threads first.

#![allow(unsafe_code, clippy::unwrap_used, clippy::undocumented_unsafe_blocks)]

use std::fs::{self, File};
use std::io::{self, Read};
use std::net::{TcpListener, UdpSocket};
use std::os::fd::IntoRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, ExitCode};

use kommissar_engine::{sandbox, worker};

#[derive(PartialEq, Debug)]
enum Expect {
    /// The probe ran and returned success.
    Allowed,
    /// The kernel ended the process for a forbidden system call.
    Killed,
    /// The probe panicked, and said only where.
    Panicked,
}
use Expect::{Allowed, Killed, Panicked};

type Probe = (&'static str, Expect, fn() -> bool);

const PROBES: &[Probe] = &[
    // Landlock on its own
    ("landlock: reading a file is denied", Allowed, || {
        assert!(File::open("/etc/passwd").is_ok());
        sandbox::restrict_files().unwrap();
        denied(File::open("/etc/passwd"))
    }),
    ("landlock: creating a file is denied", Allowed, || {
        let path = std::env::temp_dir().join(format!("kommissar-probe-{}", std::process::id()));
        fs::write(&path, "x").unwrap();
        fs::remove_file(&path).unwrap();
        sandbox::restrict_files().unwrap();
        denied(fs::write(&path, "x"))
    }),
    ("landlock: listing a directory is denied", Allowed, || {
        sandbox::restrict_files().unwrap();
        denied(fs::read_dir("/etc"))
    }),
    ("landlock: running a program is denied", Allowed, || {
        assert!(Command::new("/bin/true").status().is_ok());
        sandbox::restrict_files().unwrap();
        denied(Command::new("/bin/true").status())
    }),
    ("landlock: files already open still work", Allowed, || {
        let mut file = File::open("/etc/passwd").unwrap();
        sandbox::restrict_files().unwrap();
        file.read_to_string(&mut String::new()).unwrap() > 0
    }),
    // Everything together
    ("sandbox: ordinary work is possible", Allowed, || {
        sandbox::enter(0).unwrap();
        let data: Vec<u64> = (0..5_000_000).collect();
        let map: std::collections::HashMap<_, _> = data.iter().take(1000).map(|n| (n, n)).collect();
        println!("{}", map.len());
        data.len() == 5_000_000
    }),
    ("sandbox: opening a file", Killed, || {
        sandbox::enter(0).unwrap();
        File::open("/etc/passwd").is_ok()
    }),
    ("sandbox: checking whether a file exists", Killed, || {
        sandbox::enter(0).unwrap();
        fs::exists("/etc/passwd").is_ok()
    }),
    ("sandbox: TCP", Killed, || {
        sandbox::enter(0).unwrap();
        TcpListener::bind("127.0.0.1:0").is_ok()
    }),
    ("sandbox: UDP", Killed, || {
        sandbox::enter(0).unwrap();
        UdpSocket::bind("127.0.0.1:0").is_ok()
    }),
    ("sandbox: local sockets, including D-Bus", Killed, || {
        sandbox::enter(0).unwrap();
        UnixStream::connect("/run/dbus/system_bus_socket").is_ok()
    }),
    ("sandbox: starting a program", Killed, || {
        sandbox::enter(0).unwrap();
        Command::new("/bin/true").status().is_ok()
    }),
    ("sandbox: signalling another process", Killed, || {
        sandbox::enter(0).unwrap();
        unsafe { libc::kill(1, 0) == 0 }
    }),
    ("sandbox: executable memory", Killed, || {
        sandbox::enter(0).unwrap();
        let protection = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS;
        unsafe { libc::mmap(std::ptr::null_mut(), 4096, protection, flags, -1, 0) };
        true
    }),
    (
        "sandbox: files left open by the parent are closed",
        Allowed,
        || {
            let fd = File::open("/etc/passwd").unwrap().into_raw_fd();
            sandbox::enter(0).unwrap();
            let read = unsafe { libc::read(fd, [0u8; 8].as_mut_ptr().cast(), 8) };
            read == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::EBADF)
        },
    ),
    (
        "sandbox: only the announced files stay open",
        Allowed,
        || {
            let [first, second] = [0; 2].map(|_| File::open("/etc/passwd").unwrap().into_raw_fd());
            assert_eq!((first, second), (3, 4));
            sandbox::enter(1).unwrap();
            let read = |fd| unsafe { libc::read(fd, [0u8; 8].as_mut_ptr().cast(), 8) };
            read(first) == 8 && read(second) == -1
        },
    ),
    (
        "sandbox: a panic exits without its message",
        Panicked,
        || {
            worker::hide_panic_messages();
            sandbox::enter(0).unwrap();
            panic!("Zebedee Quill")
        },
    ),
    ("sandbox: memory use is limited", Allowed, || {
        sandbox::enter(0).unwrap();
        Vec::<u8>::new().try_reserve_exact(5 << 30).is_err()
    }),
];

fn denied<T>(result: io::Result<T>) -> bool {
    matches!(result, Err(e) if e.kind() == io::ErrorKind::PermissionDenied)
}

fn main() -> ExitCode {
    if let Ok(index) = std::env::var("KOMMISSAR_PROBE") {
        let (_, _, probe) = PROBES[index.parse::<usize>().unwrap()];
        return if probe() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    let mut failed = 0;
    for (index, (name, expected, _)) in PROBES.iter().enumerate() {
        let out = Command::new(std::env::current_exe().unwrap())
            .env("KOMMISSAR_PROBE", index.to_string())
            .output()
            .unwrap();
        let ok = match expected {
            Allowed => out.status.success(),
            Killed => out.status.signal() == Some(libc::SIGSYS),
            Panicked => {
                let said = String::from_utf8_lossy(&out.stderr);
                out.status.code() == Some(worker::EXIT_PANIC)
                    && said.contains("worker panicked at")
                    && !said.contains("Zebedee")
            }
        };
        println!(
            "{} {name} ({expected:?})",
            if ok { "ok    " } else { "FAILED" }
        );
        if !ok {
            failed += 1;
            println!(
                "       {}: {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
    println!("{} probes, {failed} failed", PROBES.len());
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
