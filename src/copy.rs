//! Core copy engine: dispatch by file type, recursion, overwrite policy,
//! links, modes, cleanup on failure, and optional verification.

use std::collections::HashMap;
use std::fs::{self, Metadata, Permissions};
use std::io::{self, BufRead, IsTerminal, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{lchown, symlink, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

use crate::cli::{LinkMode, Options, Overwrite, ProgressMode, SymlinkMode};
use crate::colors::{Palette, Style};
use crate::errors::{self, io_msg};
use crate::interrupt;
use crate::metadata;
use crate::progress::{self, Progress};
use crate::sha256;
use crate::stats::{self, Stats};
use crate::strategy;

/// File-type bits of st_mode (S_IFMT).
const S_IFMT: u32 = 0o170000;

const REPORT_MAX: usize = 24; // the report is shown only for fewer than 25 copies

struct ReportItem {
    src: PathBuf,
    dst: PathBuf,
    size: Option<u64>,
}

pub struct Copier {
    pub opts: Options,
    pub stats: Stats,
    pub failed: bool,
    pal: Palette,
    /// (dev, inode) -> first destination written, for `-a` / `-d` hard link preservation.
    links: HashMap<(u64, u64), PathBuf>,
    /// Directories on the current recursion path, to detect symlink cycles.
    ancestors: Vec<(u64, u64)>,
    report: Vec<ReportItem>,
    report_overflow: bool,
    /// Device of the current top-level source, for -x.
    root_dev: Option<u64>,
    progress: Progress,
    verify_buf: Vec<u8>,
}

impl Copier {
    pub fn new(opts: Options, pal: Palette) -> Self {
        Copier {
            opts,
            stats: Stats::start(),
            failed: false,
            pal,
            links: HashMap::new(),
            ancestors: Vec::new(),
            report: Vec::new(),
            report_overflow: false,
            root_dev: None,
            progress: Progress::new(pal),
            verify_buf: Vec::new(),
        }
    }

    pub fn run(&mut self, sources: &[PathBuf], dest: &Path) {
        if self.opts.parents && self.opts.no_target_directory {
            self.err("cannot combine --parents and -T".to_string());
            return;
        }
        self.setup_progress(sources);
        if self.opts.no_target_directory {
            // -T: DEST is always the target itself, never a directory to copy into.
            if self.opts.target_dir.is_some() {
                self.err("cannot combine -t and -T".to_string());
                return;
            }
            if sources.len() > 1 {
                self.err(format!("extra operand {}", quote(&sources[1])));
                return;
            }
            self.copy_top(&sources[0], dest);
            return;
        }

        let dest_is_dir = fs::metadata(dest).map(|m| m.is_dir()).unwrap_or(false);

        if self.opts.target_dir.is_some() {
            match fs::metadata(dest) {
                Ok(m) if m.is_dir() => {}
                Ok(_) => {
                    self.err(format!("target {} is not a directory", quote(dest)));
                    return;
                }
                Err(e) => {
                    self.err(format!("failed to access {}: {}", quote(dest), io_msg(&e)));
                    return;
                }
            }
        } else if sources.len() > 1 && !dest_is_dir {
            self.err(format!("target {} is not a directory", quote(dest)));
            return;
        }

        if self.opts.parents && !dest_is_dir {
            self.err(format!("target {} is not a directory", quote(dest)));
            return;
        }

        for src in sources {
            if self.opts.parents {
                self.copy_with_parents(src, dest);
                continue;
            }
            // `DIR/.` copies DIR's contents into dest instead of creating dest/DIR (as GNU cp does).
            let target = if dest_is_dir && !is_dot_source(src) {
                match src.file_name() {
                    Some(name) => dest.join(name),
                    None => {
                        self.err(format!("cannot determine the name of {}", quote(src)));
                        continue;
                    }
                }
            } else {
                dest.to_path_buf()
            };
            self.copy_top(src, &target);
        }
    }

    /// Remembers a finished copy for the end-of-run report.
    fn record(&mut self, src: &Path, dst: &Path, size: Option<u64>) {
        if self.report_overflow {
            return;
        }
        if self.report.len() >= REPORT_MAX {
            self.report.clear();
            self.report_overflow = true;
            return;
        }
        self.report.push(ReportItem {
            src: src.to_path_buf(),
            dst: dst.to_path_buf(),
            size,
        });
    }

    /// Prints one `[OK]` line per copy when the run had fewer than 25 of them.
    /// Silent with -q, and skipped with -v because -v already lists every copy.
    pub fn finish(&self) {
        self.progress.finish();
        // Scripts get no decorative output: the report needs a terminal or --report.
        let shown = self.opts.report || io::stdout().is_terminal();
        if !shown
            || self.report_overflow
            || self.report.is_empty()
            || self.opts.quiet
            || self.opts.verbose
        {
            return;
        }
        for item in &self.report {
            let size = match item.size {
                Some(n) => stats::human(n),
                None => "link".to_string(),
            };
            println!(
                "{}   {} {} {} | ({})",
                self.pal.paint_out(Style::DarkPink, "[OK]"),
                self.pal
                    .paint_out(Style::Pink, &item.src.display().to_string()),
                self.pal.paint_out(Style::Lilac, "->"),
                self.pal
                    .paint_out(Style::Rose, &item.dst.display().to_string()),
                self.pal.paint_out(Style::Cyan, &size),
            );
        }
    }

    /// Decides whether the progress bar is shown, and sizes it for this run.
    fn setup_progress(&mut self, sources: &[PathBuf]) {
        let interactive = self.opts.overwrite == Overwrite::Interactive;
        let wanted = match self.opts.progress {
            ProgressMode::Never => false,
            ProgressMode::Always => true,
            ProgressMode::Auto => io::stderr().is_terminal() && !self.opts.verbose && !interactive,
        };
        if wanted && !self.opts.quiet {
            let total = progress::total_bytes(
                sources,
                self.opts.recursive,
                self.opts.symlinks,
                self.opts.one_file_system,
            );
            self.progress.enable(total);
        }
    }

    /// --parents: the destination gets the source's path, e.g. dest/a/b/f for a/b/f.
    fn copy_with_parents(&mut self, src: &Path, dest: &Path) {
        let rel = match parents_relative(src) {
            Ok(rel) => rel,
            Err(msg) => {
                self.err(msg);
                return;
            }
        };
        let target = dest.join(&rel);
        if let Some(parent) = target.parent() {
            if let Err(e) = interrupt::create_dir_all_journaled(parent) {
                self.err(format!(
                    "cannot create directory {}: {}",
                    quote(parent),
                    io_msg(&e)
                ));
                return;
            }
        }
        self.copy_top(src, &target);
    }

    /// Which extended attributes to copy: all with -a, only ACLs with -p, none otherwise.
    fn xattr_set(&self) -> Option<metadata::XattrSet> {
        if self.opts.preserve_xattr {
            Some(metadata::XattrSet::All)
        } else if self.opts.preserve_acl {
            Some(metadata::XattrSet::AclOnly)
        } else {
            None
        }
    }

    fn preserve_what(&self) -> Option<metadata::Preserve> {
        if self.opts.preserve_mode || self.opts.preserve_ownership || self.opts.preserve_timestamps
        {
            Some(metadata::Preserve {
                mode: self.opts.preserve_mode,
                ownership: self.opts.preserve_ownership,
                timestamps: self.opts.preserve_timestamps,
            })
        } else {
            None
        }
    }

    fn err(&mut self, msg: String) {
        self.failed = true;
        self.stats.errors += 1;
        errors::report(&self.pal, &msg);
    }

    fn say(&self, src: &Path, dst: &Path) {
        if self.opts.verbose && !self.opts.quiet {
            println!(
                "{} {} {}",
                quote(src),
                self.pal.paint_out(Style::Pink, "->"),
                quote(dst)
            );
        }
    }

    /// Operand-level entry: command-line symlinks are followed unless -P.
    fn copy_top(&mut self, src: &Path, dst: &Path) {
        let follow = self.opts.symlinks != SymlinkMode::Never;
        match stat(src, follow) {
            Ok(meta) => {
                self.root_dev = Some(meta.dev());
                self.copy_entry(src, dst, &meta);
            }
            Err(e)
                if self.opts.link == LinkMode::Symbolic && e.kind() == io::ErrorKind::NotFound =>
            {
                match fs::symlink_metadata(src) {
                    Ok(meta) => {
                        self.root_dev = Some(meta.dev());
                        self.copy_file(src, dst, &meta);
                    }
                    Err(le) => self.err(format!("cannot stat {}: {}", quote(src), io_msg(&le))),
                }
            }
            Err(e) => self.err(format!("cannot stat {}: {}", quote(src), io_msg(&e))),
        }
    }

    fn copy_entry(&mut self, src: &Path, dst: &Path, meta: &Metadata) {
        let ft = meta.file_type();
        if ft.is_dir() {
            if self.opts.recursive {
                self.copy_dir(src, dst, meta);
            } else {
                self.err(format!(
                    "-r not specified; omitting directory {}",
                    quote(src)
                ));
            }
        } else if ft.is_symlink() {
            self.copy_symlink(src, dst, meta);
        } else if ft.is_file() {
            self.copy_file(src, dst, meta);
        } else if ft.is_fifo() || ft.is_char_device() || ft.is_block_device() {
            self.copy_special(src, dst, meta);
        } else {
            self.err(format!("{}: sockets are not supported", quote(src)));
        }
    }

    /// Tracks the recursion path so that a symlink pointing back at an ancestor
    /// (only reachable with -L / -H) is reported instead of recursing forever.
    fn copy_dir(&mut self, src: &Path, dst: &Path, meta: &Metadata) {
        let key = (meta.dev(), meta.ino());
        if self.ancestors.contains(&key) {
            self.err(format!(
                "not copying {}: would create a symlink cycle",
                quote(src)
            ));
            return;
        }
        self.ancestors.push(key);
        self.copy_dir_body(src, dst, meta);
        self.ancestors.pop();
    }

    fn copy_dir_body(&mut self, src: &Path, dst: &Path, meta: &Metadata) {
        // The destination may already be the source directory (e.g. `cp -r x .` run in
        // the directory that holds x). GNU reports "same file"; this must be checked
        // before anything is created or merged.
        if let Ok(real) = fs::metadata(dst) {
            if self.ancestors.len() == 1 && real.dev() == meta.dev() && real.ino() == meta.ino() {
                self.err(format!(
                    "{} and {} are the same file",
                    quote(src),
                    quote(dst)
                ));
                return;
            }
        }
        // Only the top-level directory needs these checks: if it does not contain the
        // destination, no subdirectory can. Checking every level costs O(depth^2) syscalls.
        if self.ancestors.len() == 1 && is_inside(src, dst) {
            self.err(format!(
                "cannot copy a directory, {}, into itself, {}",
                quote(src),
                quote(dst)
            ));
            return;
        }

        let dst_meta = fs::symlink_metadata(dst);
        let existed_dir = match &dst_meta {
            Ok(dm) if dm.is_dir() => true,
            Ok(dm) if dm.is_symlink() => fs::metadata(dst).is_ok_and(|m| m.is_dir()),
            _ => false,
        };
        match dst_meta {
            Ok(dm) if dm.is_dir() => {}
            Ok(dm) if dm.is_symlink() && existed_dir => {}
            Ok(_) => {
                if !self.opts.force {
                    self.err(format!(
                        "cannot overwrite non-directory {} with directory {}",
                        quote(dst),
                        quote(src)
                    ));
                    return;
                }
                if let Err(e) =
                    fs::remove_file(dst).and_then(|_| interrupt::create_dir_journaled(dst))
                {
                    self.err(format!(
                        "cannot create directory {}: {}",
                        quote(dst),
                        io_msg(&e)
                    ));
                    return;
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if let Err(e) = interrupt::create_dir_journaled(dst) {
                    self.err(format!(
                        "cannot create directory {}: {}",
                        quote(dst),
                        io_msg(&e)
                    ));
                    return;
                }
            }
            Err(e) => {
                self.err(format!("cannot stat {}: {}", quote(dst), io_msg(&e)));
                return;
            }
        }

        self.stats.dirs += 1;
        self.say(src, dst);

        // Collect entries first so we do not hold one open fd per directory level.
        let entries = match fs::read_dir(src).and_then(|rd| rd.collect::<io::Result<Vec<_>>>()) {
            Ok(v) => v,
            Err(e) => {
                self.err(format!(
                    "cannot read directory {}: {}",
                    quote(src),
                    io_msg(&e)
                ));
                return;
            }
        };

        let follow = self.opts.symlinks == SymlinkMode::Always;
        for entry in entries {
            let child_src = entry.path();
            let child_dst = dst.join(entry.file_name());
            match stat(&child_src, follow) {
                Ok(m) => {
                    // -x: a directory on another file system is skipped entirely.
                    if self.opts.one_file_system && m.is_dir() && Some(m.dev()) != self.root_dev {
                        self.stats.skipped += 1;
                    } else {
                        self.copy_entry(&child_src, &child_dst, &m);
                    }
                }
                Err(e) => self.err(format!("cannot stat {}: {}", quote(&child_src), io_msg(&e))),
            }
        }

        // Without -p, a new directory gets the source mode with the umask applied, as GNU cp
        // does. It is set after the children, so a read-only source directory still copies.
        // An existing destination directory keeps its own mode.
        if !self.opts.preserve_mode && !existed_dir {
            let mode = meta.mode() & 0o7777 & !strategy::current_umask();
            if let Err(e) = fs::set_permissions(dst, Permissions::from_mode(mode)) {
                self.err(format!("cannot set mode of {}: {}", quote(dst), io_msg(&e)));
            }
        }
        if let Some(what) = self.preserve_what() {
            if let Err(e) = metadata::apply(dst, meta, what) {
                self.err(format!(
                    "cannot preserve attributes of {}: {}",
                    quote(dst),
                    io_msg(&e)
                ));
            }
        }
        if let Some(set) = self.xattr_set() {
            if let Err(e) = metadata::copy_xattrs(src, dst, set) {
                self.err(format!(
                    "cannot copy attributes of {}: {}",
                    quote(dst),
                    io_msg(&e)
                ));
            }
        }
    }

    fn copy_special(&mut self, src: &Path, dst: &Path, meta: &Metadata) {
        if let Err(msg) = self.copy_special_inner(src, dst, meta) {
            self.err(msg);
        }
    }

    /// FIFOs and device nodes are recreated with mknod(2), never opened: opening a
    /// FIFO would block, and opening a device could have side effects. Creating
    /// device nodes needs privileges, so an unprivileged run reports the EPERM.
    fn copy_special_inner(
        &mut self,
        src: &Path,
        dst: &Path,
        meta: &Metadata,
    ) -> Result<(), String> {
        if let Ok(dm) = fs::symlink_metadata(dst) {
            if self.skip_existing(dst, meta, &dm) {
                return Ok(());
            }
            if dm.is_dir() {
                return Err(format!(
                    "cannot overwrite directory {} with special file",
                    quote(dst)
                ));
            }
            remove_dst(dst)?;
        }

        let mode = meta.mode() & (S_IFMT | 0o7777);
        interrupt::record(interrupt::Kind::File, dst);
        strategy::make_node(dst, mode, meta.rdev())
            .map_err(|e| format!("cannot create special file {}: {}", quote(dst), io_msg(&e)))?;

        if self.opts.preserve_xattr {
            metadata::copy_xattrs(src, dst, metadata::XattrSet::All)
                .map_err(|e| format!("cannot copy attributes of {}: {}", quote(dst), io_msg(&e)))?;
        }
        if self.opts.preserve_ownership {
            let _ = lchown(dst, Some(meta.uid()), Some(meta.gid()));
        }
        if self.opts.preserve_mode {
            fs::set_permissions(dst, Permissions::from_mode(meta.mode() & 0o7777)).map_err(
                |e| {
                    format!(
                        "cannot preserve attributes of {}: {}",
                        quote(dst),
                        io_msg(&e)
                    )
                },
            )?;
        }
        if self.opts.preserve_timestamps {
            let _ = strategy::set_times_nofollow(
                dst,
                (meta.atime(), meta.atime_nsec()),
                (meta.mtime(), meta.mtime_nsec()),
            );
        }
        self.stats.files += 1;
        self.record(src, dst, None);
        self.say(src, dst);
        Ok(())
    }

    fn copy_file(&mut self, src: &Path, dst: &Path, meta: &Metadata) {
        if let Err(msg) = self.copy_file_inner(src, dst, meta) {
            self.err(msg);
        }
    }

    fn copy_file_inner(&mut self, src: &Path, dst: &Path, meta: &Metadata) -> Result<(), String> {
        let existing = fs::symlink_metadata(dst).ok();

        let replacing_symlink = self.opts.link == LinkMode::Symbolic
            && (self.opts.force || self.opts.remove_destination)
            && existing.as_ref().is_some_and(|m| m.is_symlink());

        // Refuse to write through a destination that is the source itself.
        // Uses followed metadata so a symlink pointing at src is caught too.
        if !replacing_symlink {
            if let Ok(real) = fs::metadata(dst) {
                if real.dev() == meta.dev() && real.ino() == meta.ino() {
                    return Err(format!(
                        "{} and {} are the same file",
                        quote(src),
                        quote(dst)
                    ));
                }
            }
        }

        if let Some(dm) = &existing {
            if dm.is_dir() {
                return Err(format!(
                    "cannot overwrite directory {} with non-directory",
                    quote(dst)
                ));
            }
            let target_meta = if dm.is_symlink()
                && self.opts.link == LinkMode::Copy
                && !self.opts.remove_destination
            {
                fs::metadata(dst).ok()
            } else {
                None
            };
            let cmp_meta = target_meta.as_ref().unwrap_or(dm);
            if self.skip_existing(dst, meta, cmp_meta) {
                return Ok(());
            }
        }

        let mut exists = existing.is_some();
        let mut dst_is_symlink = existing.as_ref().is_some_and(|m| m.is_symlink());
        // An existing destination keeps its own mode (as GNU cp does without -p).
        let mut existing_mode = fs::metadata(dst).ok().map(|m| m.mode() & 0o7777);
        if self.opts.remove_destination && exists {
            // --remove-destination: unlink first, so links and odd modes are not written through.
            remove_dst(dst)?;
            exists = false;
            dst_is_symlink = false;
            existing_mode = None;
        }
        let mode = self.opts.link;
        match mode {
            LinkMode::Copy => {
                self.copy_data_or_hardlink(src, dst, meta, !exists, existing_mode, dst_is_symlink)?
            }
            LinkMode::Hard => {
                self.make_hard_link(src, dst, exists)?;
                self.record(src, dst, None);
            }
            LinkMode::Symbolic => {
                self.make_sym_link(src, dst, exists)?;
                self.record(src, dst, None);
            }
        }
        self.say(src, dst);
        Ok(())
    }

    /// Returns true when an existing destination must be left untouched.
    fn skip_existing(&mut self, dst: &Path, meta: &Metadata, dm: &Metadata) -> bool {
        let policy = self.opts.overwrite;
        match policy {
            Overwrite::NoClobber => {
                self.stats.skipped += 1;
                return true;
            }
            Overwrite::Interactive => {
                if !self.confirm(dst) {
                    self.stats.skipped += 1;
                    return true;
                }
            }
            Overwrite::Clobber => {}
        }
        if self.opts.update && (dm.mtime(), dm.mtime_nsec()) >= (meta.mtime(), meta.mtime_nsec()) {
            self.stats.skipped += 1;
            return true;
        }
        false
    }

    fn confirm(&self, dst: &Path) -> bool {
        eprint!(
            "{} overwrite {}? ",
            self.pal.paint_err(Style::Cyan, "cp:"),
            quote(dst)
        );
        let _ = io::stderr().flush();
        let mut line = String::new();
        match io::stdin().lock().read_line(&mut line) {
            Ok(n) if n > 0 => matches!(line.trim_start().chars().next(), Some('y' | 'Y')),
            _ => false,
        }
    }

    fn copy_data_or_hardlink(
        &mut self,
        src: &Path,
        dst: &Path,
        meta: &Metadata,
        created: bool,
        existing_mode: Option<u32>,
        dst_is_symlink: bool,
    ) -> Result<(), String> {
        let key = (meta.dev(), meta.ino());
        let track = self.opts.preserve_links && meta.nlink() > 1;

        if track {
            if let Some(prev) = self.links.get(&key).cloned() {
                if fs::symlink_metadata(dst).is_ok() {
                    remove_dst(dst)?;
                }
                fs::hard_link(&prev, dst).map_err(|e| {
                    format!(
                        "cannot create hard link {} to {}: {}",
                        quote(dst),
                        quote(&prev),
                        io_msg(&e)
                    )
                })?;
                interrupt::record(interrupt::Kind::File, dst);
                self.stats.links += 1;
                self.record(src, dst, None);
                return Ok(());
            }
        }

        self.data_copy(src, dst, meta, created, existing_mode, dst_is_symlink)?;
        if track {
            self.links.entry(key).or_insert_with(|| dst.to_path_buf());
        }
        Ok(())
    }

    fn data_copy(
        &mut self,
        src: &Path,
        dst: &Path,
        meta: &Metadata,
        created: bool,
        existing_mode: Option<u32>,
        dst_is_symlink: bool,
    ) -> Result<(), String> {
        // Journal the file before writing it, so an interrupt can remove a partial copy.
        if created {
            interrupt::record(interrupt::Kind::File, dst);
        }
        let bytes = match strategy::copy_data(src, dst, self.opts.reflink, self.opts.force) {
            Ok(n) => n,
            Err(e) => {
                // A failed copy must not leave a truncated file behind, but only
                // remove what this run created: a pre-existing destination is ours
                // to lose already (it was truncated), so it stays as it is.
                if created {
                    let _ = fs::remove_file(dst);
                }
                return Err(format!(
                    "cannot copy {} to {}: {}",
                    quote(src),
                    quote(dst),
                    io_msg(&e)
                ));
            }
        };

        let post = self.finish_data_copy(src, dst, meta, existing_mode, dst_is_symlink);
        if let Err(err) = post {
            if created {
                let _ = fs::remove_file(dst);
            }
            return Err(err);
        }

        self.stats.files += 1;
        self.stats.bytes += bytes;
        self.record(src, dst, Some(bytes));
        self.progress.add(bytes, &file_label(dst));
        Ok(())
    }

    fn finish_data_copy(
        &mut self,
        src: &Path,
        dst: &Path,
        meta: &Metadata,
        existing_mode: Option<u32>,
        dst_is_symlink: bool,
    ) -> Result<(), String> {
        if !dst_is_symlink {
            if let Some(what) = self.preserve_what() {
                metadata::apply(dst, meta, what).map_err(|e| {
                    format!(
                        "cannot preserve attributes of {}: {}",
                        quote(dst),
                        io_msg(&e)
                    )
                })?;
            }
            if !self.opts.preserve_mode {
                // Without --preserve=mode: existing destinations keep their mode, new files
                // get the source mode with the umask applied, as GNU cp does.
                let mode =
                    existing_mode.unwrap_or(meta.mode() & 0o7777 & !strategy::current_umask());
                fs::set_permissions(dst, Permissions::from_mode(mode))
                    .map_err(|e| format!("cannot set mode of {}: {}", quote(dst), io_msg(&e)))?;
            }
        }

        // Attributes and ACLs come after the mode: setting the mode rewrites the ACL mask.
        if let Some(set) = self.xattr_set() {
            metadata::copy_xattrs(src, dst, set)
                .map_err(|e| format!("cannot copy attributes of {}: {}", quote(dst), io_msg(&e)))?;
        }
        if self.opts.verify {
            self.verify(src, dst)?;
        }
        Ok(())
    }

    fn verify(&mut self, src: &Path, dst: &Path) -> Result<(), String> {
        let a = sha256::hash_file_with_buf(src, &mut self.verify_buf).map_err(|e| {
            format!(
                "cannot read {} for verification: {}",
                quote(src),
                io_msg(&e)
            )
        })?;
        let b = sha256::hash_file_with_buf(dst, &mut self.verify_buf).map_err(|e| {
            format!(
                "cannot read {} for verification: {}",
                quote(dst),
                io_msg(&e)
            )
        })?;
        if a != b {
            return Err(format!(
                "verification failed: {} does not match {}",
                quote(dst),
                quote(src)
            ));
        }
        self.stats.verified += 1;
        Ok(())
    }

    fn make_hard_link(&mut self, src: &Path, dst: &Path, exists: bool) -> Result<(), String> {
        if exists && self.opts.force {
            remove_dst(dst)?;
        }
        fs::hard_link(src, dst).map_err(|e| {
            format!(
                "cannot create hard link {} to {}: {}",
                quote(dst),
                quote(src),
                io_msg(&e)
            )
        })?;
        interrupt::record(interrupt::Kind::File, dst);
        self.stats.links += 1;
        Ok(())
    }

    fn make_sym_link(&mut self, src: &Path, dst: &Path, exists: bool) -> Result<(), String> {
        if exists && self.opts.force {
            remove_dst(dst)?;
        }
        // Absolute target, so the link keeps working from any directory.
        let target = absolute_link_target(src);
        symlink(&target, dst).map_err(|e| {
            format!(
                "cannot create symbolic link {} to {}: {}",
                quote(dst),
                quote(&target),
                io_msg(&e)
            )
        })?;
        interrupt::record(interrupt::Kind::File, dst);
        self.stats.links += 1;
        Ok(())
    }

    fn copy_symlink(&mut self, src: &Path, dst: &Path, meta: &Metadata) {
        if let Err(msg) = self.copy_symlink_inner(src, dst, meta) {
            self.err(msg);
        }
    }

    fn copy_symlink_inner(
        &mut self,
        src: &Path,
        dst: &Path,
        meta: &Metadata,
    ) -> Result<(), String> {
        let target = fs::read_link(src)
            .map_err(|e| format!("cannot read symbolic link {}: {}", quote(src), io_msg(&e)))?;

        if let Ok(dm) = fs::symlink_metadata(dst) {
            if dm.is_dir() {
                return Err(format!(
                    "cannot overwrite directory {} with symbolic link",
                    quote(dst)
                ));
            }
            if self.skip_existing(dst, meta, &dm) {
                return Ok(());
            }
            remove_dst(dst)?;
        }

        interrupt::record(interrupt::Kind::File, dst);
        symlink(&target, dst)
            .map_err(|e| format!("cannot create symbolic link {}: {}", quote(dst), io_msg(&e)))?;
        if self.opts.preserve_ownership {
            let _ = lchown(dst, Some(meta.uid()), Some(meta.gid()));
        }
        if self.opts.preserve_timestamps {
            let _ = strategy::set_times_nofollow(
                dst,
                (meta.atime(), meta.atime_nsec()),
                (meta.mtime(), meta.mtime_nsec()),
            );
        }
        if self.opts.preserve_xattr {
            // Best effort for links, like lchown above.
            let _ = metadata::copy_xattrs(src, dst, metadata::XattrSet::All);
        }
        self.stats.links += 1;
        self.record(src, dst, None);
        self.say(src, dst);
        Ok(())
    }
}

fn stat(path: &Path, follow: bool) -> io::Result<Metadata> {
    if follow {
        fs::metadata(path)
    } else {
        fs::symlink_metadata(path)
    }
}

/// Absolute path for a symbolic link that points at `src`. Directory components are
/// resolved, but the last component is not: a link given as the source keeps pointing
/// at that link, not at its final target, as GNU cp does.
fn absolute_link_target(src: &Path) -> PathBuf {
    let dir = match src.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    match (fs::canonicalize(dir), src.file_name()) {
        (Ok(real_dir), Some(name)) => real_dir.join(name),
        _ => std::path::absolute(src).unwrap_or_else(|_| src.to_path_buf()),
    }
}

/// True when `dst` resolves to a location at or below `src` (copying a directory into itself).
fn is_inside(src: &Path, dst: &Path) -> bool {
    let Ok(src_real) = fs::canonicalize(src) else {
        return false;
    };
    let parent = match dst.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let Ok(parent_real) = fs::canonicalize(parent) else {
        return false;
    };
    match dst.file_name() {
        Some(name) => parent_real.join(name).starts_with(&src_real),
        None => false,
    }
}

/// `.` and `DIR/.` name a directory's contents, not a new entry inside the destination.
fn is_dot_source(src: &Path) -> bool {
    let bytes = src.as_os_str().as_bytes();
    let Some(last) = bytes.iter().rposition(|&b| b != b'/') else {
        return false;
    };
    let trimmed = &bytes[..=last];
    trimmed == b"." || trimmed.ends_with(b"/.")
}

/// Path under the destination for --parents: normal components only.
fn parents_relative(src: &Path) -> Result<PathBuf, String> {
    let mut rel = PathBuf::new();
    for component in src.components() {
        match component {
            Component::Normal(name) => rel.push(name),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            Component::ParentDir => {
                return Err(format!(
                    "cannot use --parents with {}: '..' in path",
                    quote(src)
                ));
            }
        }
    }
    if rel.as_os_str().is_empty() {
        return Err(format!(
            "cannot determine a relative path for {}",
            quote(src)
        ));
    }
    Ok(rel)
}

fn file_label(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn remove_dst(dst: &Path) -> Result<(), String> {
    fs::remove_file(dst).map_err(|e| format!("cannot remove {}: {}", quote(dst), io_msg(&e)))
}

fn quote(p: &Path) -> String {
    format!("'{}'", p.display())
}
