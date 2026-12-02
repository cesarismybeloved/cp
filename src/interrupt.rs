//! Interrupt rollback.
//!
//! Every path this run creates is appended to a journal. On SIGINT, SIGTERM or SIGHUP
//! the handler walks the journal backwards and removes those paths. Children are always
//! journaled after their parents, so backwards order empties each directory before its
//! rmdir. Paths that existed before the run are never journaled, so they are never removed.
//!
//! The handler is async-signal-safe. The journal is append-only, and an entry is written
//! completely before LEN is published with Release, so the handler reads only finished
//! entries. The handler uses only unlink(2), rmdir(2), write(2) and _exit(2).

use std::ffi::{c_char, c_int, c_void};
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};

const CAP: usize = 4 * 1024 * 1024;
const MAX_PATH: usize = 4096;
const TAG_FILE: u8 = b'f';
const TAG_DIR: u8 = b'd';

const SIGHUP: c_int = 1;
const SIGINT: c_int = 2;
const SIGTERM: c_int = 15;

#[cfg(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    all(
        any(target_os = "linux", target_os = "android"),
        any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        )
    )
))]
const SIG_BLOCK: c_int = 1;
#[cfg(not(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    all(
        any(target_os = "linux", target_os = "android"),
        any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        )
    )
)))]
const SIG_BLOCK: c_int = 0;

#[cfg(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    all(
        any(target_os = "linux", target_os = "android"),
        any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        )
    )
))]
const SIG_SETMASK: c_int = 3;
#[cfg(not(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    all(
        any(target_os = "linux", target_os = "android"),
        any(
            target_arch = "mips",
            target_arch = "mips64",
            target_arch = "sparc",
            target_arch = "sparc64"
        )
    )
)))]
const SIG_SETMASK: c_int = 2;

#[cfg(target_os = "linux")]
#[repr(C)]
#[derive(Clone, Copy)]
struct SigSet([usize; 128 / std::mem::size_of::<usize>()]);

#[cfg(all(target_os = "android", target_pointer_width = "64"))]
#[repr(C)]
#[derive(Clone, Copy)]
struct SigSet(u64);

#[cfg(any(
    target_vendor = "apple",
    target_os = "openbsd",
    all(target_os = "android", target_pointer_width = "32")
))]
#[repr(C)]
#[derive(Clone, Copy)]
struct SigSet(u32);

#[cfg(any(target_os = "freebsd", target_os = "netbsd", target_os = "dragonfly"))]
#[repr(C)]
#[derive(Clone, Copy)]
struct SigSet([u32; 4]);

#[cfg(any(
    target_os = "linux",
    all(target_os = "android", target_pointer_width = "32")
))]
#[repr(C)]
struct SigAction {
    sa_handler: usize,
    sa_mask: SigSet,
    sa_flags: c_int,
    sa_restorer: usize,
}

#[cfg(all(target_os = "android", target_pointer_width = "64"))]
#[repr(C)]
struct SigAction {
    sa_flags: c_int,
    sa_handler: usize,
    sa_mask: SigSet,
    sa_restorer: usize,
}

#[cfg(any(target_vendor = "apple", target_os = "openbsd", target_os = "netbsd"))]
#[repr(C)]
struct SigAction {
    sa_handler: usize,
    sa_mask: SigSet,
    sa_flags: c_int,
}

#[cfg(any(target_os = "freebsd", target_os = "dragonfly"))]
#[repr(C)]
struct SigAction {
    sa_handler: usize,
    sa_flags: c_int,
    sa_mask: SigSet,
}

/// Entries are `[tag][path bytes][0]`, back to back.
static JOURNAL: [AtomicU8; CAP] = [const { AtomicU8::new(0) }; CAP];
static LEN: AtomicUsize = AtomicUsize::new(0);
static OVERFLOW: AtomicBool = AtomicBool::new(false);
static IN_HANDLER: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy)]
pub enum Kind {
    File,
    Dir,
}

extern "C" {
    fn sigemptyset(set: *mut SigSet) -> c_int;
    fn sigaddset(set: *mut SigSet, signum: c_int) -> c_int;
    fn sigaction(signum: c_int, act: *const SigAction, oldact: *mut SigAction) -> c_int;
    fn sigprocmask(how: c_int, set: *const SigSet, oldset: *mut SigSet) -> c_int;
    fn unlink(path: *const c_char) -> c_int;
    fn rmdir(path: *const c_char) -> c_int;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn _exit(status: c_int) -> !;
}

fn handled_signal_mask() -> SigSet {
    let mut set = unsafe { std::mem::zeroed::<SigSet>() };
    // SAFETY: `set` points to valid, aligned storage for SigSet.
    unsafe {
        sigemptyset(&mut set);
        sigaddset(&mut set, SIGHUP);
        sigaddset(&mut set, SIGINT);
        sigaddset(&mut set, SIGTERM);
    }
    set
}

#[cfg(test)]
fn journal_len() -> usize {
    LEN.load(Ordering::Relaxed)
}

#[cfg(test)]
fn journal_truncate(len: usize) {
    LEN.store(len, Ordering::Release);
}

/// Journals `path` as created by this run. Called from the main thread only.
pub fn record(kind: Kind, path: &Path) {
    let bytes = path.as_os_str().as_bytes();
    let len = LEN.load(Ordering::Relaxed);
    let need = bytes.len() + 2;
    if bytes.is_empty() || bytes.len() >= MAX_PATH || len + need > CAP {
        OVERFLOW.store(true, Ordering::Relaxed);
        return;
    }
    let tag = match kind {
        Kind::File => TAG_FILE,
        Kind::Dir => TAG_DIR,
    };
    JOURNAL[len].store(tag, Ordering::Relaxed);
    for (i, &b) in bytes.iter().enumerate() {
        JOURNAL[len + 1 + i].store(b, Ordering::Relaxed);
    }
    JOURNAL[len + 1 + bytes.len()].store(0, Ordering::Relaxed);
    LEN.store(len + need, Ordering::Release);
}

/// Creates one directory with handled signals masked so an interrupt cannot observe
/// either a pre-existing directory in the journal or a newly created one missing from it.
pub fn create_dir_journaled(path: &Path) -> io::Result<()> {
    let mask = handled_signal_mask();
    let mut old = unsafe { std::mem::zeroed::<SigSet>() };
    // SAFETY: `mask` and `old` are valid SigSet values.
    let masked = unsafe { sigprocmask(SIG_BLOCK, &mask, &mut old) } == 0;
    let res = fs::create_dir(path);
    if res.is_ok() {
        record(Kind::Dir, path);
    }
    if masked {
        // SAFETY: `old` was populated by the matching sigprocmask(SIG_BLOCK).
        unsafe {
            sigprocmask(SIG_SETMASK, &old, std::ptr::null_mut());
        }
    }
    res
}

/// Like `fs::create_dir_all`, but every directory it creates is journaled.
pub fn create_dir_all_journaled(path: &Path) -> io::Result<()> {
    let mut missing = Vec::new();
    let mut cur = Some(path);
    while let Some(p) = cur {
        if p.as_os_str().is_empty() || p.is_dir() {
            break;
        }
        missing.push(p);
        cur = p.parent();
    }
    for dir in missing.into_iter().rev() {
        match create_dir_journaled(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && dir.is_dir() => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// Signal handler: undoes the journal from the newest entry to the oldest, then exits.
extern "C" fn on_interrupt(sig: c_int) {
    if IN_HANDLER.swap(true, Ordering::AcqRel) {
        return;
    }
    let mut end = LEN.load(Ordering::Acquire);
    let mut buf = [0u8; MAX_PATH + 1];
    while end > 0 {
        let term = end - 1;
        let mut start = term;
        while start > 0 && JOURNAL[start - 1].load(Ordering::Relaxed) != 0 {
            start -= 1;
        }
        let tag = JOURNAL[start].load(Ordering::Relaxed);
        let plen = term - start - 1;
        if plen > 0 && plen < MAX_PATH {
            for (i, slot) in buf.iter_mut().enumerate().take(plen) {
                *slot = JOURNAL[start + 1 + i].load(Ordering::Relaxed);
            }
            buf[plen] = 0;
            // SAFETY: buf is NUL-terminated within its bounds.
            unsafe {
                if tag == TAG_DIR {
                    rmdir(buf.as_ptr() as *const c_char);
                } else {
                    unlink(buf.as_ptr() as *const c_char);
                }
            }
        }
        end = start;
    }
    let msg: &[u8] = if OVERFLOW.load(Ordering::Relaxed) {
        b"\ncp: interrupted; journal was full, rollback is incomplete\n"
    } else {
        b"\ncp: interrupted; removed what this run created\n"
    };
    // SAFETY: write(2) and _exit(2) are async-signal-safe.
    unsafe {
        write(2, msg.as_ptr() as *const c_void, msg.len());
        _exit(128 + sig)
    }
}

/// Installs the rollback handler for SIGHUP, SIGINT and SIGTERM.
pub fn install_handler() {
    let act = SigAction {
        sa_handler: on_interrupt as extern "C" fn(c_int) as usize,
        sa_mask: handled_signal_mask(),
        sa_flags: 0,
        #[cfg(any(target_os = "linux", target_os = "android"))]
        sa_restorer: 0,
    };
    for sig in [SIGHUP, SIGINT, SIGTERM] {
        // SAFETY: `act` is a valid SigAction pointing to an async-signal-safe handler.
        unsafe {
            sigaction(sig, &act, std::ptr::null_mut());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_directories_are_not_journaled() {
        let base = std::env::temp_dir().join(format!("cp-rs-journal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let before = journal_len();
        create_dir_all_journaled(&base).unwrap();
        assert_eq!(
            journal_len(),
            before,
            "an existing directory must not be journaled"
        );

        let new = base.join("new");
        create_dir_all_journaled(&new).unwrap();
        assert!(new.is_dir());
        assert_eq!(journal_len(), before + new.as_os_str().len() + 2);

        journal_truncate(before);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn failed_create_leaves_no_journal_entry() {
        let base = std::env::temp_dir().join(format!("cp-rs-journal-fail-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let blocker = base.join("file");
        fs::write(&blocker, b"x").unwrap();

        let before = journal_len();
        assert!(create_dir_journaled(&blocker.join("sub")).is_err());
        assert_eq!(journal_len(), before);

        let _ = fs::remove_dir_all(&base);
    }
}
