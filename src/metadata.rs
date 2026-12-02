//! Metadata preservation: ownership, mode and timestamps (`-p`), extended attributes
//! (`-a`, `--preserve=xattr`), and POSIX ACLs. ACLs are stored as the xattrs
//! `system.posix_acl_access` and `system.posix_acl_default`, so they are copied with
//! the same machinery; `-p` carries only ACLs, `-a` carries every attribute.

use std::ffi::{c_void, CString};
use std::fs::{File, FileTimes, Metadata, OpenOptions, Permissions};
use std::io;
use std::os::raw::{c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{chown, MetadataExt, PermissionsExt};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

const ACL_PREFIX: &[u8] = b"system.posix_acl_";

fn systime(secs: i64, nsec: i64) -> SystemTime {
    let nsec = nsec.clamp(0, 999_999_999) as u32;
    if secs >= 0 {
        UNIX_EPOCH + Duration::new(secs as u64, nsec)
    } else {
        UNIX_EPOCH - Duration::from_secs(secs.unsigned_abs()) + Duration::new(0, nsec)
    }
}

/// Applies owner, timestamps and mode from `src` onto `path`.
///
/// Ownership is best-effort: an unprivileged user cannot give files away,
/// and GNU cp silently keeps the current owner in that case too.
/// Order matters: chown first (it clears setuid bits), then times, then mode.
pub fn apply(path: &Path, src: &Metadata) -> io::Result<()> {
    match chown(path, Some(src.uid()), Some(src.gid())) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
        Err(e) => return Err(e),
    }
    // Read access is preferred. A file the owner can only write still needs its times
    // set, so fall back to a write-only open (this matters when running as root).
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied && !src.is_dir() => {
            OpenOptions::new().write(true).open(path)?
        }
        Err(e) => return Err(e),
    };
    let times = FileTimes::new()
        .set_accessed(systime(src.atime(), src.atime_nsec()))
        .set_modified(systime(src.mtime(), src.mtime_nsec()));
    file.set_times(times)?;
    file.set_permissions(Permissions::from_mode(src.mode() & 0o7777))?;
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

    // SAFETY: a null buffer with size 0 only asks for the required length.
    let len = unsafe { llistxattr(s.as_ptr(), std::ptr::null_mut(), 0) };
    if len < 0 {
        let e = io::Error::last_os_error();
        return if is_unsupported(&e) { Ok(()) } else { Err(e) };
    }
    if len == 0 {
        return Ok(());
    }

    let mut names = vec![0u8; len as usize];
    // SAFETY: `names` is writable for names.len() bytes.
    let len = unsafe { llistxattr(s.as_ptr(), names.as_mut_ptr() as *mut c_char, names.len()) };
    if len < 0 {
        return Err(io::Error::last_os_error());
    }
    names.truncate(len as usize);

    for name in names.split(|b| *b == 0).filter(|n| !n.is_empty()) {
        let acl = name.starts_with(ACL_PREFIX);
        if set == XattrSet::AclOnly && !acl {
            continue;
        }
        let cname = CString::new(name)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid xattr name"))?;

        // SAFETY: cname is NUL-terminated; the buffer is sized by the first call.
        let vlen = unsafe { lgetxattr(s.as_ptr(), cname.as_ptr(), std::ptr::null_mut(), 0) };
        if vlen < 0 {
            continue; // attribute vanished or cannot be read
        }
        let mut value = vec![0u8; vlen as usize];
        // SAFETY: `value` is writable for value.len() bytes.
        let got = unsafe {
            lgetxattr(
                s.as_ptr(),
                cname.as_ptr(),
                value.as_mut_ptr() as *mut c_void,
                value.len(),
            )
        };
        if got < 0 {
            continue;
        }

        // SAFETY: `value` holds `got` initialized bytes.
        let rc = unsafe {
            lsetxattr(
                d.as_ptr(),
                cname.as_ptr(),
                value.as_ptr() as *const c_void,
                got as usize,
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

fn cstring(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path contains NUL"))
}

/// EPERM/EACCES: no permission for this namespace. ENOTSUP: no xattr support here.
fn is_unsupported(e: &io::Error) -> bool {
    matches!(e.raw_os_error(), Some(1) | Some(13) | Some(95))
}
