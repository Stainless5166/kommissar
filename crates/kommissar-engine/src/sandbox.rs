//! Permanent restrictions a worker places on itself before reading any input.
//!
//! There are two independent layers. Landlock removes all access to the file
//! system. Seccomp then allows only the system calls needed to compute and to
//! use files that are already open; anything else ends the process.

use std::io;

use landlock::{
    ABI, Access, AccessFs, CompatLevel, Compatible, Ruleset, RulesetAttr, RulesetStatus, Scope,
};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule,
};

/// Most memory a worker may map.
const MAX_MEMORY: u64 = 4 * 1024 * 1024 * 1024;

/// Most processor time a worker may use, so that no document can keep one busy
/// for ever. Far more than any that can be handled needs.
const MAX_SECONDS: u64 = 60 * 60;

/// Applies every restriction. Must be called while there is only one thread.
///
/// The first `files` descriptors after standard error stay open.
///
/// # Errors
/// Fails if any restriction is unavailable. The caller must then exit.
pub fn enter(files: u32) -> io::Result<()> {
    limit_process(files)?;
    restrict_files()?;
    restrict_system_calls()
}

/// Closes stray files, except for the first `files`, and sets resource limits.
///
/// # Errors
/// Fails if a limit cannot be set.
#[allow(unsafe_code)]
pub fn limit_process(files: u32) -> io::Result<()> {
    // SAFETY: plain system calls. Nothing in this process owns the
    // descriptors being closed, so none is closed behind an owner's back.
    unsafe {
        check(libc::close_range(3 + files, libc::c_uint::MAX, 0))?;
        // Core dumps and debuggers would expose document content.
        check(libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0))?;
    }
    for (resource, value) in [
        (libc::RLIMIT_AS, MAX_MEMORY),
        (libc::RLIMIT_CPU, MAX_SECONDS),
        (libc::RLIMIT_CORE, 0),
    ] {
        let limit = libc::rlimit {
            rlim_cur: value,
            rlim_max: value,
        };
        // SAFETY: `limit` is valid for the duration of the call.
        check(unsafe { libc::setrlimit(resource, &raw const limit) })?;
    }
    Ok(())
}

/// Denies all file system access. Files that are already open keep working.
///
/// # Errors
/// Fails if the kernel does not support Landlock.
pub fn restrict_files() -> io::Result<()> {
    let status = Ruleset::default()
        // Linux 5.13 is the minimum; newer restrictions are used if present.
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(ABI::V1))
        .map_err(io::Error::other)?
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(ABI::V5))
        .map_err(io::Error::other)?
        .scope(Scope::from_all(ABI::V6))
        .map_err(io::Error::other)?
        .create()
        .map_err(io::Error::other)?
        .restrict_self()
        .map_err(io::Error::other)?;
    if status.ruleset == RulesetStatus::NotEnforced || !status.no_new_privs {
        return Err(io::Error::other("Landlock is not enforced"));
    }
    Ok(())
}

/// Allows only the system calls a worker needs.
///
/// # Errors
/// Fails if the kernel or processor architecture does not support the filter.
pub fn restrict_system_calls() -> io::Result<()> {
    // Memory may be mapped or changed, but never made executable.
    let not_executable = || {
        SeccompRule::new(vec![SeccompCondition::new(
            2,
            SeccompCmpArgLen::Dword,
            SeccompCmpOp::MaskedEq(libc::PROT_EXEC as u64),
            0,
        )?])
    };
    let allowed = [
        // Files that are already open
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_lseek,
        libc::SYS_close,
        libc::SYS_fstat,
        // Memory
        libc::SYS_brk,
        libc::SYS_munmap,
        libc::SYS_mremap,
        libc::SYS_madvise,
        // Locks, time and randomness
        libc::SYS_futex,
        libc::SYS_clock_gettime,
        libc::SYS_getrandom,
        // Signals within this process; newer C libraries use this in the allocator
        libc::SYS_rt_sigprocmask,
        // Shutdown
        libc::SYS_sigaltstack,
        libc::SYS_rt_sigreturn,
        libc::SYS_exit,
        libc::SYS_exit_group,
    ];
    let mut rules: std::collections::BTreeMap<_, _> =
        allowed.into_iter().map(|call| (call, vec![])).collect();
    for call in [libc::SYS_mmap, libc::SYS_mprotect] {
        rules.insert(call, vec![not_executable().map_err(io::Error::other)?]);
    }
    // Debug builds ask whether a file is open before they close it.
    let only_asks = SeccompCondition::new(
        1,
        SeccompCmpArgLen::Dword,
        SeccompCmpOp::Eq,
        libc::F_GETFD as u64,
    )
    .and_then(|condition| SeccompRule::new(vec![condition]))
    .map_err(io::Error::other)?;
    rules.insert(libc::SYS_fcntl, vec![only_asks]);
    let architecture = std::env::consts::ARCH
        .try_into()
        .map_err(io::Error::other)?;
    let program: BpfProgram = SeccompFilter::new(
        rules,
        SeccompAction::KillProcess,
        SeccompAction::Allow,
        architecture,
    )
    .and_then(TryInto::try_into)
    .map_err(io::Error::other)?;
    seccompiler::apply_filter_all_threads(&program).map_err(io::Error::other)
}

fn check(result: libc::c_int) -> io::Result<()> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
