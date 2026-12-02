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

use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::os::raw::{c_char, c_int, c_uint, c_ulong};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::cli::Reflink;

/// `_IOW(0x94, 9, int)`: clone the source file's extents into the destination.
const FICLONE: c_ulong = 0x4004_9409;
const AT_FDCWD: c_int = -100;
const AT_SYMLINK_NOFOLLOW: c_int = 0x100;

#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
    fn umask(mask: c_uint) -> c_uint;
    fn mknod(path: *const c_char, mode: c_uint, dev: u64) -> c_int;
    fn utimensat(dirfd: c_int, path: *const c_char, times: *const Timespec, flags: c_int) -> c_int;
}

static CLONE_UNSUPPORTED: AtomicBool = AtomicBool::new(false);

/// Copies the data of `src` into `dst`, honoring the reflink policy.
/// `dst` is created or truncated. Returns the number of bytes copied.
pub fn copy_data(src: &Path, dst: &Path, reflink: Reflink, force: bool) -> io::Result<u64> {
    let try_clone = match reflink {
        Reflink::Never => false,
        Reflink::Always => true,
        Reflink::Auto => !CLONE_UNSUPPORTED.load(Ordering::Relaxed),
    };
    if try_clone {
        match try_clone_file(src, dst) {
            Ok(n) => return Ok(n),
            Err(e) if reflink == Reflink::Always => return Err(e),
            Err(e) => {
                if is_clone_unsupported(&e) {
                    CLONE_UNSUPPORTED.store(true, Ordering::Relaxed);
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

fn try_clone_file(src: &Path, dst: &Path) -> io::Result<u64> {
    let input = File::open(src)?;
    let len = input.metadata()?.len();
    let output = File::create(dst)?;
    // SAFETY: both descriptors stay open for the duration of the call.
    let rc = unsafe { ioctl(output.as_raw_fd(), FICLONE, input.as_raw_fd()) };
    if rc == 0 {
        Ok(len)
    } else {
        Err(io::Error::last_os_error())
    }
}

/// errno values meaning "this filesystem cannot clone". Only called for failures of
/// the FICLONE ioctl, after the destination was already opened successfully, so
/// EPERM/EACCES here mean the filesystem refuses the ioctl (seen on Android/Termux),
/// not a permission problem with the destination.
fn is_clone_unsupported(e: &io::Error) -> bool {
    // EPERM(1), EACCES(13), EINVAL(22), ENOTTY(25), EXDEV(18), EOPNOTSUPP(95)
    matches!(
        e.raw_os_error(),
        Some(1) | Some(13) | Some(18) | Some(22) | Some(25) | Some(95)
    )
}

/// Creates a FIFO or device node at `path`. `mode` includes the file-type bits
/// (S_IFIFO, S_IFCHR, S_IFBLK); the umask applies to the permission bits.
/// Creating device nodes requires privileges.
pub fn make_node(path: &Path, mode: u32, rdev: u64) -> io::Result<()> {
    let c = to_cstring(path)?;
    // SAFETY: c is a valid NUL-terminated string that outlives the call.
    if unsafe { mknod(c.as_ptr(), mode as c_uint, rdev) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Sets atime and mtime of `path` itself (for symlinks, the link, not its target).
pub fn set_times_nofollow(path: &Path, atime: (i64, i64), mtime: (i64, i64)) -> io::Result<()> {
    let c = to_cstring(path)?;
    let times = [
        Timespec {
            tv_sec: atime.0,
            tv_nsec: atime.1,
        },
        Timespec {
            tv_sec: mtime.0,
            tv_nsec: mtime.1,
        },
    ];
    // SAFETY: `times` holds two valid timespecs; c is NUL-terminated and outlives the call.
    if unsafe { utimensat(AT_FDCWD, c.as_ptr(), times.as_ptr(), AT_SYMLINK_NOFOLLOW) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

fn to_cstring(path: &Path) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))
}

/// Reads the process umask. There is no read-only getter, so the value is set and restored.
pub fn current_umask() -> u32 {
    // SAFETY: umask(2) cannot fail; the previous value is restored immediately.
    let old = unsafe { umask(0o022) };
    unsafe { umask(old) };
    old
}
