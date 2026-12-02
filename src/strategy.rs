//! Data-copy strategies plus the handful of libc calls the project needs.
//! Foreign functions are declared by hand so the crate stays dependency-free.
//!
//! Strategy order for regular files:
//!   1. FICLONE (copy-on-write clone) when `--reflink` allows it.
//!   2. `std::fs::copy`, which on Linux uses the kernel's copy_file_range /
//!      sendfile and falls back to read/write by itself.
//!
//! Under `--reflink=auto`, the first "clone not supported" answer from the
//! filesystem is remembered, so later files skip the clone attempt entirely.

use std::ffi::{c_long, CString};
use std::fs::{self};
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::fs::{File, OpenOptions};
use std::io;
#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    not(target_env = "musl")
))]
use std::os::raw::c_ulong;
use std::os::raw::{c_char, c_int, c_uint};
use std::os::unix::ffi::OsStrExt;
#[cfg(any(target_os = "linux", target_os = "android"))]
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use crate::cli::Reflink;

/// `_IOW(0x94, 9, int)`: clone the source file's extents into the destination.
#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    any(
        target_arch = "powerpc",
        target_arch = "powerpc64",
        target_arch = "sparc",
        target_arch = "sparc64",
        target_arch = "mips",
        target_arch = "mips64"
    )
))]
const FICLONE_NUM: u32 = 0x8004_9409;

#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    not(any(
        target_arch = "powerpc",
        target_arch = "powerpc64",
        target_arch = "sparc",
        target_arch = "sparc64",
        target_arch = "mips",
        target_arch = "mips64"
    ))
))]
const FICLONE_NUM: u32 = 0x4004_9409;

#[cfg(any(target_os = "linux", target_os = "android"))]
const AT_FDCWD: c_int = -100;
#[cfg(not(any(target_os = "linux", target_os = "android")))]
const AT_FDCWD: c_int = -2;

#[cfg(any(target_os = "linux", target_os = "android"))]
const AT_SYMLINK_NOFOLLOW: c_int = 0x100;
#[cfg(target_vendor = "apple")]
const AT_SYMLINK_NOFOLLOW: c_int = 0x0020;
#[cfg(target_os = "freebsd")]
const AT_SYMLINK_NOFOLLOW: c_int = 0x0200;
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    target_os = "freebsd"
)))]
const AT_SYMLINK_NOFOLLOW: c_int = 0x0002;

#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    target_env = "musl",
    target_pointer_width = "32"
))]
#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: c_long,
}

#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    target_arch = "x86_64",
    target_pointer_width = "32"
))]
#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

#[cfg(not(any(
    all(
        any(target_os = "linux", target_os = "android"),
        target_env = "musl",
        target_pointer_width = "32"
    ),
    all(
        any(target_os = "linux", target_os = "android"),
        target_arch = "x86_64",
        target_pointer_width = "32"
    )
)))]
#[repr(C)]
struct Timespec {
    tv_sec: c_long,
    tv_nsec: c_long,
}

#[cfg(all(any(target_os = "linux", target_os = "android"), target_env = "musl"))]
extern "C" {
    fn ioctl(fd: c_int, request: c_int, ...) -> c_int;
}

#[cfg(all(
    any(target_os = "linux", target_os = "android"),
    not(target_env = "musl")
))]
extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

#[cfg(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
extern "C" {
    fn umask(mask: u16) -> u16;
    fn mknod(path: *const c_char, mode: u16, dev: i32) -> c_int;
    fn utimensat(dirfd: c_int, path: *const c_char, times: *const Timespec, flags: c_int) -> c_int;
}

#[cfg(not(any(
    target_vendor = "apple",
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "dragonfly"
)))]
extern "C" {
    fn umask(mask: c_uint) -> c_uint;
    fn mknod(path: *const c_char, mode: c_uint, dev: u64) -> c_int;
    fn utimensat(dirfd: c_int, path: *const c_char, times: *const Timespec, flags: c_int) -> c_int;
}

static CLONE_UNSUPPORTED: AtomicBool = AtomicBool::new(false);
static CACHED_UMASK: OnceLock<u32> = OnceLock::new();

/// Outcome of one clone attempt.
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
enum CloneAttempt {
    /// The clone worked. The value is the number of bytes now in `dst`.
    Cloned(u64),
    /// This filesystem or platform cannot clone. Under `auto` this is remembered.
    Unsupported(io::Error),
    /// Opening or reading the files failed. This is a normal error, not a sign that cloning
    /// is unsupported, so it must not turn cloning off for the rest of the run.
    Failed(io::Error),
}

/// Copies the data of `src` into `dst`, honoring the reflink policy.
/// `dst` is created or truncated on success. Returns the number of bytes copied.
pub fn copy_data(src: &Path, dst: &Path, reflink: Reflink, force: bool) -> io::Result<u64> {
    let try_clone = match reflink {
        Reflink::Never => false,
        Reflink::Always => true,
        Reflink::Auto => !CLONE_UNSUPPORTED.load(Ordering::Relaxed),
    };
    if try_clone {
        match try_clone_file(src, dst, force) {
            CloneAttempt::Cloned(n) => return Ok(n),
            CloneAttempt::Unsupported(e) => {
                if reflink == Reflink::Always {
                    return Err(e);
                }
                CLONE_UNSUPPORTED.store(true, Ordering::Relaxed);
            }
            CloneAttempt::Failed(e) => {
                if reflink == Reflink::Always {
                    return Err(e);
                }
            }
        }
    }

    match fs::copy(src, dst) {
        Ok(n) => Ok(n),
        Err(e) if force && e.kind() == io::ErrorKind::PermissionDenied => {
            fs::remove_file(dst)?;
            fs::copy(src, dst)
        }
        Err(e) => Err(e),
    }
}

/// FICLONE through the kernel without truncating an existing `dst` until the clone succeeds.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn try_clone_file(src: &Path, dst: &Path, force: bool) -> CloneAttempt {
    let input = match File::open(src) {
        Ok(f) => f,
        Err(e) => return CloneAttempt::Failed(e),
    };
    let len = match input.metadata() {
        Ok(m) => m.len(),
        Err(e) => return CloneAttempt::Failed(e),
    };

    let (output, created_new) = match OpenOptions::new().write(true).create_new(true).open(dst) {
        Ok(f) => (f, true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            match OpenOptions::new().write(true).open(dst) {
                Ok(f) => (f, false),
                Err(e) if force && e.kind() == io::ErrorKind::PermissionDenied => {
                    if let Err(re) = fs::remove_file(dst) {
                        return CloneAttempt::Failed(re);
                    }
                    match OpenOptions::new().write(true).create_new(true).open(dst) {
                        Ok(f) => (f, true),
                        Err(e) => return CloneAttempt::Failed(e),
                    }
                }
                Err(e) => return CloneAttempt::Failed(e),
            }
        }
        Err(e) => return CloneAttempt::Failed(e),
    };

    #[cfg(target_env = "musl")]
    let req = FICLONE_NUM as c_int;
    #[cfg(not(target_env = "musl"))]
    let req = FICLONE_NUM as c_ulong;

    // SAFETY: both descriptors stay open for the duration of the call.
    let rc = unsafe { ioctl(output.as_raw_fd(), req, input.as_raw_fd()) };
    if rc == 0 {
        return CloneAttempt::Cloned(len);
    }
    let e = io::Error::last_os_error();
    drop(output);
    if created_new {
        let _ = fs::remove_file(dst);
    }
    if is_clone_unsupported(&e) {
        CloneAttempt::Unsupported(e)
    } else {
        CloneAttempt::Failed(e)
    }
}

/// FICLONE does not exist on other platforms. Under `auto` they use the normal copy path.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn try_clone_file(_src: &Path, _dst: &Path, _force: bool) -> CloneAttempt {
    CloneAttempt::Unsupported(io::Error::new(
        io::ErrorKind::Unsupported,
        "reflink is only available on Linux",
    ))
}

/// errno values meaning "this filesystem cannot clone". Only called for failures of
/// the FICLONE ioctl, after both files were opened, so PermissionDenied here means
/// the filesystem refuses the ioctl (seen on Android/Termux), not a file permission error.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn is_clone_unsupported(e: &io::Error) -> bool {
    if matches!(
        e.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
    ) {
        return true;
    }
    // EXDEV(18), EINVAL(22), ENOTTY(25), plus arch-specific EOPNOTSUPP (x86/ARM 95, MIPS 122).
    matches!(e.raw_os_error(), Some(18 | 22 | 25 | 95 | 122))
}

/// Creates a FIFO or device node at `path`. `mode` includes the file-type bits
/// (S_IFIFO, S_IFCHR, S_IFBLK); the umask applies to the permission bits.
/// Creating device nodes requires privileges.
pub fn make_node(path: &Path, mode: u32, rdev: u64) -> io::Result<()> {
    let c = to_cstring(path)?;
    #[cfg(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    ))]
    // SAFETY: c is a valid NUL-terminated string that outlives the call.
    let rc = unsafe { mknod(c.as_ptr(), mode as u16, rdev as i32) };

    #[cfg(not(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "dragonfly"
    )))]
    // SAFETY: c is a valid NUL-terminated string that outlives the call.
    let rc = unsafe { mknod(c.as_ptr(), mode as c_uint, rdev) };

    if rc == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Sets atime and mtime of `path` itself (for symlinks, the link, not its target).
pub fn set_times_nofollow(path: &Path, atime: (i64, i64), mtime: (i64, i64)) -> io::Result<()> {
    set_times_at(path, atime, mtime, AT_SYMLINK_NOFOLLOW)
}

/// Sets atime and mtime of `path`, following symlinks without opening the file.
pub fn set_times_follow(path: &Path, atime: (i64, i64), mtime: (i64, i64)) -> io::Result<()> {
    set_times_at(path, atime, mtime, 0)
}

fn set_times_at(path: &Path, atime: (i64, i64), mtime: (i64, i64), flags: c_int) -> io::Result<()> {
    let c = to_cstring(path)?;
    let times = [timespec(atime)?, timespec(mtime)?];
    // SAFETY: `times` holds two valid timespecs; c is NUL-terminated and outlives the call.
    if unsafe { utimensat(AT_FDCWD, c.as_ptr(), times.as_ptr(), flags) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[allow(clippy::useless_conversion)]
fn timespec((secs, nsec): (i64, i64)) -> io::Result<Timespec> {
    let range = || io::Error::new(io::ErrorKind::InvalidInput, "timestamp out of range");
    Ok(Timespec {
        tv_sec: TryFrom::try_from(secs).map_err(|_| range())?,
        tv_nsec: TryFrom::try_from(nsec).map_err(|_| range())?,
    })
}

fn to_cstring(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))
}

/// Reads and caches the process umask once.
#[allow(clippy::useless_conversion)]
pub fn current_umask() -> u32 {
    *CACHED_UMASK.get_or_init(|| {
        // SAFETY: umask(2) cannot fail; the previous value is restored immediately.
        unsafe {
            let old = umask(0o022);
            umask(old);
            u32::from(old)
        }
    })
}
