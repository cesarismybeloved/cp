//! Metadata preservation: ownership, mode and timestamps (`-p`, `--preserve`),
//! extended attributes (`-a`, `--preserve=xattr`), and POSIX ACLs. ACLs are stored as
//! the xattrs `system.posix_acl_access` and `system.posix_acl_default`, so they are
//! copied with the same machinery.

use std::ffi::{c_void, CString};
use std::fs::{self, File, FileTimes, Metadata, OpenOptions, Permissions};
use std::io;
use std::os::raw::{c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{chown, MetadataExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::strategy;

const ERANGE: i32 = 34;

extern "C" {
    fn llistxattr(path: *const c_char, list: *mut c_char, size: usize) -> isize;
    fn lgetxattr(
        path: *const c_char,
        name: *const c_char,
        value: *mut c_void,
        size: usize,
    ) -> isize;
    fn lsetxattr(
        path: *const c_char,
        name: *const c_char,
        value: *const c_void,
        size: usize,
        flags: c_int,
    ) -> c_int;
}

/// Which extended attributes to copy.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum XattrSet {
    /// Every attribute (`-a`, `--preserve=xattr`).
    All,
    /// Only POSIX ACLs (`-p`).
    AclOnly,
}

#[derive(Clone, Copy)]
pub struct Preserve {
    pub mode: bool,
    pub ownership: bool,
    pub timestamps: bool,
}

const ACL_PREFIX: &[u8] = b"system.posix_acl_";

fn systime(secs: i64, nsec: i64) -> SystemTime {
    let nsec = nsec.clamp(0, 999_999_999) as u32;
    if secs >= 0 {
        UNIX_EPOCH + Duration::new(secs as u64, nsec)
    } else {
        UNIX_EPOCH - Duration::from_secs(secs.unsigned_abs()) + Duration::new(0, nsec)
    }
}

/// Applies selected owner, timestamps and mode from `src` onto `path`.
///
/// Ownership is best-effort: an unprivileged user cannot give files away,
/// and GNU cp silently keeps the current owner in that case too.
/// Order matters: chown first (it clears setuid bits), then times, then mode.
pub fn apply(path: &Path, src: &Metadata, what: Preserve) -> io::Result<()> {
    if what.ownership {
        match chown(path, Some(src.uid()), Some(src.gid())) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
            Err(e) => return Err(e),
        }
    }
    if what.timestamps {
        let opened = match File::open(path) {
            Ok(f) => Ok(f),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && !src.is_dir() => {
                OpenOptions::new().write(true).open(path)
            }
            Err(e) => Err(e),
        };
        match opened {
            Ok(file) => {
                let times = FileTimes::new()
                    .set_accessed(systime(src.atime(), src.atime_nsec()))
                    .set_modified(systime(src.mtime(), src.mtime_nsec()));
                file.set_times(times)?;
            }
            // A 0000 file owned by the user cannot be opened, but utimensat(2) succeeds.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                strategy::set_times_follow(
                    path,
                    (src.atime(), src.atime_nsec()),
                    (src.mtime(), src.mtime_nsec()),
                )?;
            }
            Err(e) => return Err(e),
        }
    }
    if what.mode {
        fs::set_permissions(path, Permissions::from_mode(src.mode() & 0o7777))?;
    }
    Ok(())
}

/// Copies extended attributes from `src` to `dst`, without following symlinks.
/// Must run after `apply`: setting the mode rewrites the ACL mask, so ACLs go last.
///
/// Filesystems without xattrs, and namespaces we may not write (e.g. `trusted.*`
/// without root), are skipped silently, as GNU cp does.
pub fn copy_xattrs(src: &Path, dst: &Path, set: XattrSet) -> io::Result<()> {
    let s = cstring(src)?;
    let d = cstring(dst)?;

    let names = match list_xattrs(&s) {
        Ok(v) if v.is_empty() => return Ok(()),
        Ok(v) => v,
        Err(e) if is_unsupported(&e) => return Ok(()),
        Err(e) => return Err(e),
    };

    for name in names.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let acl = name.starts_with(ACL_PREFIX);
        if set == XattrSet::AclOnly && !acl {
            continue;
        }
        let cname = CString::new(name)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid xattr name"))?;

        let Some(value) = get_xattr(&s, &cname) else {
            continue;
        };

        // SAFETY: `value` holds initialized bytes for `value.len()`.
        let rc = unsafe {
            lsetxattr(
                d.as_ptr(),
                cname.as_ptr(),
                value.as_ptr() as *const c_void,
                value.len(),
                0,
            )
        };
        if rc != 0 {
            let e = io::Error::last_os_error();
            // EINVAL on an ACL: the filesystem rejected this ACL form. Skip it, as a
            // partial ACL copy is better than a failed copy.
            if acl && e.raw_os_error() == Some(22) {
                continue;
            }
            if !is_unsupported(&e) {
                return Err(e);
            }
        }
    }
    Ok(())
}

fn list_xattrs(path: &CString) -> io::Result<Vec<u8>> {
    for _ in 0..4 {
        // SAFETY: a null buffer with size 0 asks for the required length.
        let len = unsafe { llistxattr(path.as_ptr(), std::ptr::null_mut(), 0) };
        if len < 0 {
            return Err(io::Error::last_os_error());
        }
        if len == 0 {
            return Ok(Vec::new());
        }
        let mut names = vec![0u8; len as usize];
        // SAFETY: `names` is writable for names.len() bytes.
        let got = unsafe {
            llistxattr(
                path.as_ptr(),
                names.as_mut_ptr() as *mut c_char,
                names.len(),
            )
        };
        if got >= 0 {
            names.truncate(got as usize);
            return Ok(names);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(ERANGE) {
            return Err(e);
        }
    }
    Err(io::Error::from_raw_os_error(ERANGE))
}

fn get_xattr(path: &CString, cname: &CString) -> Option<Vec<u8>> {
    for _ in 0..4 {
        // SAFETY: cname is NUL-terminated; size 0 queries the required length.
        let vlen = unsafe { lgetxattr(path.as_ptr(), cname.as_ptr(), std::ptr::null_mut(), 0) };
        if vlen < 0 {
            return None;
        }
        let mut value = vec![0u8; vlen as usize];
        // SAFETY: `value` is writable for value.len() bytes.
        let got = unsafe {
            lgetxattr(
                path.as_ptr(),
                cname.as_ptr(),
                value.as_mut_ptr() as *mut c_void,
                value.len(),
            )
        };
        if got >= 0 {
            value.truncate(got as usize);
            return Some(value);
        }
        if io::Error::last_os_error().raw_os_error() != Some(ERANGE) {
            return None;
        }
    }
    None
}

fn cstring(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))
}

/// EPERM/EACCES: no permission for this namespace. ENOTSUP: no xattr support here.
fn is_unsupported(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
    ) || matches!(e.raw_os_error(), Some(45 | 95 | 122))
}
