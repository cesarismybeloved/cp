//! End-to-end tests that run the built `cp` binary.

use std::ffi::OsStr;
use std::fs::{self, FileTimes};
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, UNIX_EPOCH};

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cp-rs-{}-{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn cp(args: &[&OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cp"))
        .args(args)
        .env("NO_COLOR", "1")
        .output()
        .expect("failed to run cp")
}

fn stderr_of(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Some filesystems (notably Android/Termux app storage) refuse link(2) with
/// EPERM. Hard-link tests are skipped there instead of reporting a false failure.
fn hard_links_supported(dir: &Path) -> bool {
    let probe = dir.join("probe-src");
    fs::write(&probe, b"p").unwrap();
    let ok = fs::hard_link(&probe, dir.join("probe-dst")).is_ok();
    let _ = fs::remove_file(dir.join("probe-dst"));
    let _ = fs::remove_file(&probe);
    ok
}

fn set_mtime(path: &Path, secs: u64) {
    let f = fs::File::open(path).unwrap();
    f.set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(secs)))
        .unwrap();
}

#[test]
fn copies_content_and_mode() {
    let d = scratch("basic");
    let src = d.join("src.txt");
    let dst = d.join("dst.txt");
    fs::write(&src, b"hello cp").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o640)).unwrap();

    let out = cp(&[src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(&dst).unwrap(), b"hello cp");
    // New files get the source mode with the process umask applied (GNU behavior).
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o640 & !current_umask()
    );
}

#[test]
fn preserve_keeps_mtime() {
    let d = scratch("preserve");
    let src = d.join("src");
    let dst = d.join("dst");
    fs::write(&src, b"data").unwrap();
    set_mtime(&src, 1_000_000_000);

    let out = cp(&[OsStr::new("-p"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::metadata(&dst).unwrap().mtime(), 1_000_000_000);
}

#[test]
fn archive_copies_tree_with_symlinks_and_hard_links() {
    let d = scratch("archive");
    if !hard_links_supported(&d) {
        eprintln!("skipping: filesystem refuses hard links");
        return;
    }
    let tree = d.join("tree");
    fs::create_dir_all(tree.join("a/deep")).unwrap();
    fs::write(tree.join("a/deep/file.txt"), b"nested").unwrap();
    symlink("deep/file.txt", tree.join("a/link")).unwrap();
    fs::write(tree.join("orig"), b"shared").unwrap();
    fs::hard_link(tree.join("orig"), tree.join("alias")).unwrap();
    let dst = d.join("out");
    fs::create_dir(&dst).unwrap();

    let out = cp(&[OsStr::new("-a"), tree.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));

    let copied = dst.join("tree");
    assert_eq!(fs::read(copied.join("a/deep/file.txt")).unwrap(), b"nested");
    assert_eq!(
        fs::read_link(copied.join("a/link")).unwrap(),
        PathBuf::from("deep/file.txt")
    );
    assert_eq!(
        fs::metadata(copied.join("orig")).unwrap().ino(),
        fs::metadata(copied.join("alias")).unwrap().ino(),
        "hard links must be preserved by -a"
    );
}

#[test]
fn dash_p_copies_symlink_itself_not_target() {
    let d = scratch("symlink");
    fs::write(d.join("target"), b"t").unwrap();
    symlink("target", d.join("link")).unwrap();
    let dst = d.join("copy");

    let out = cp(&[
        OsStr::new("-P"),
        d.join("link").as_os_str(),
        dst.as_os_str(),
    ]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read_link(&dst).unwrap(), PathBuf::from("target"));
}

#[test]
fn no_clobber_leaves_existing_destination() {
    let d = scratch("noclobber");
    let src = d.join("src");
    let dst = d.join("dst");
    fs::write(&src, b"new").unwrap();
    fs::write(&dst, b"old").unwrap();

    let out = cp(&[OsStr::new("-n"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(&dst).unwrap(), b"old");
}

#[test]
fn update_skips_newer_destination() {
    let d = scratch("update");
    let src = d.join("src");
    let dst = d.join("dst");
    fs::write(&src, b"older source").unwrap();
    set_mtime(&src, 1_000_000_000);
    fs::write(&dst, b"newer dest").unwrap();
    set_mtime(&dst, 2_000_000_000);

    let out = cp(&[OsStr::new("-u"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(&dst).unwrap(), b"newer dest");
}

#[test]
fn directory_without_r_is_omitted() {
    let d = scratch("omit");
    fs::create_dir(d.join("dir")).unwrap();
    let dst = d.join("copy");

    let out = cp(&[d.join("dir").as_os_str(), dst.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("-r not specified"));
    assert!(!dst.exists());
}

#[test]
fn several_sources_require_a_directory() {
    let d = scratch("multi");
    fs::write(d.join("a"), b"a").unwrap();
    fs::write(d.join("b"), b"b").unwrap();

    let out = cp(&[
        d.join("a").as_os_str(),
        d.join("b").as_os_str(),
        d.join("nope").as_os_str(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("is not a directory"));
}

#[test]
fn refuses_to_copy_file_onto_itself() {
    let d = scratch("same");
    let f = d.join("f");
    fs::write(&f, b"keep me").unwrap();

    let out = cp(&[f.as_os_str(), f.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("same file"));
    assert_eq!(fs::read(&f).unwrap(), b"keep me");
}

#[test]
fn refuses_to_copy_directory_into_itself() {
    let d = scratch("cycle");
    let x = d.join("x");
    fs::create_dir(&x).unwrap();

    let out = cp(&[OsStr::new("-r"), x.as_os_str(), x.join("sub").as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("into itself"));
    assert!(!x.join("sub").exists());
}

#[test]
fn dash_l_creates_hard_link() {
    let d = scratch("hardlink");
    if !hard_links_supported(&d) {
        eprintln!("skipping: filesystem refuses hard links");
        return;
    }
    let src = d.join("src");
    let dst = d.join("dst");
    fs::write(&src, b"shared").unwrap();

    let out = cp(&[OsStr::new("-l"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(
        fs::metadata(&src).unwrap().ino(),
        fs::metadata(&dst).unwrap().ino()
    );
}

#[test]
fn verify_flag_passes_on_good_copy() {
    let d = scratch("verify");
    let src = d.join("src");
    let dst = d.join("dst");
    let data: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
    fs::write(&src, &data).unwrap();

    let out = cp(&[OsStr::new("-V"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(&dst).unwrap(), data);
}

#[test]
fn unusual_filenames_survive() {
    let d = scratch("names");
    let name = "weird name\t'\"\\é\nend.txt";
    let src = d.join(name);
    fs::write(&src, b"odd").unwrap();
    let dst_dir = d.join("out dir");
    fs::create_dir(&dst_dir).unwrap();

    let out = cp(&[src.as_os_str(), dst_dir.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(dst_dir.join(name)).unwrap(), b"odd");
}

#[test]
fn reflink_modes_produce_correct_content() {
    let d = scratch("reflink");
    let src = d.join("src");
    let data: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 256) as u8).collect();
    fs::write(&src, &data).unwrap();

    for mode in ["--reflink=auto", "--reflink=never"] {
        let dst = d.join(format!("dst-{}", mode.len()));
        let out = cp(&[OsStr::new(mode), src.as_os_str(), dst.as_os_str()]);
        assert!(out.status.success(), "{mode}: {}", stderr_of(&out));
        assert_eq!(fs::read(&dst).unwrap(), data, "{mode}");
    }

    // `always` either clones (supported filesystem) or fails and leaves no partial file.
    let dst = d.join("dst-always");
    let out = cp(&[
        OsStr::new("--reflink=always"),
        src.as_os_str(),
        dst.as_os_str(),
    ]);
    if out.status.success() {
        assert_eq!(fs::read(&dst).unwrap(), data);
    } else {
        assert!(!dst.exists(), "failed clone must not leave a partial file");
    }
}

#[test]
fn existing_destination_keeps_its_mode() {
    let d = scratch("existing-mode");
    let src = d.join("src");
    let dst = d.join("dst");
    fs::write(&src, b"new").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(&dst, b"old").unwrap();
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o600)).unwrap();

    let out = cp(&[src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(&dst).unwrap(), b"new");
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn fifo_is_recreated_not_read() {
    use std::os::unix::fs::FileTypeExt;
    let d = scratch("fifo");
    let fifo = d.join("pipe");
    let made = Command::new("mkfifo").arg(&fifo).status();
    if !matches!(made, Ok(s) if s.success()) {
        eprintln!("skipping: mkfifo unavailable");
        return;
    }
    let dst = d.join("pipe-copy");

    // Would hang forever if cp tried to read the FIFO.
    let out = cp(&[OsStr::new("-r"), fifo.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(fs::symlink_metadata(&dst).unwrap().file_type().is_fifo());
}

#[test]
fn dereference_detects_symlink_cycle() {
    let d = scratch("cycle-l");
    let a = d.join("a");
    fs::create_dir(&a).unwrap();
    fs::write(a.join("file"), b"kept").unwrap();
    symlink(&a, a.join("loop")).unwrap(); // absolute link back to its own ancestor
    let out_dir = d.join("out");
    fs::create_dir(&out_dir).unwrap();

    let out = cp(&[OsStr::new("-RL"), a.as_os_str(), out_dir.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr_of(&out).contains("symlink cycle"),
        "{}",
        stderr_of(&out)
    );
    assert_eq!(fs::read(out_dir.join("a/file")).unwrap(), b"kept");
}

fn make_files(dir: &Path, prefix: &str, n: usize) -> Vec<PathBuf> {
    (0..n)
        .map(|i| {
            let p = dir.join(format!("{prefix}{i}"));
            fs::write(&p, b"x").unwrap();
            p
        })
        .collect()
}

#[test]
fn banner_alone_exits_cleanly() {
    let out = cp(&[OsStr::new("--banner")]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("monika"));
    assert!(!stderr_of(&out).contains("missing file operand"));
}

#[test]
fn github_card_shows_links_and_credits() {
    let out = cp(&[OsStr::new("--github")]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(text.contains("https://github.com/cesarismybeloved/cp"));
    assert!(text.contains("https://github.com/cesarismybeloved/cp/issues"));
    assert!(text.contains("Monika"));
}

#[test]
fn report_lists_copies_only_below_25() {
    let d = scratch("report");
    let few = make_files(&d, "few", 2);
    let out_few = d.join("out-few");
    fs::create_dir(&out_few).unwrap();
    let mut args: Vec<&OsStr> = vec![OsStr::new("--report")];
    args.extend(few.iter().map(|p| p.as_os_str()));
    args.push(out_few.as_os_str());
    let out = cp(&args);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert_eq!(text.matches("[OK]").count(), 2, "{text}");
    assert!(text.contains("| ("), "{text}");

    let many = make_files(&d, "many", 25);
    let out_many = d.join("out-many");
    fs::create_dir(&out_many).unwrap();
    let mut args: Vec<&OsStr> = vec![OsStr::new("--report")];
    args.extend(many.iter().map(|p| p.as_os_str()));
    args.push(out_many.as_os_str());
    let out = cp(&args);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).matches("[OK]").count(),
        0
    );
}

#[test]
fn quiet_suppresses_report() {
    let d = scratch("quiet");
    let files = make_files(&d, "q", 2);
    let out_dir = d.join("out");
    fs::create_dir(&out_dir).unwrap();
    let mut args: Vec<&OsStr> = vec![OsStr::new("-q")];
    args.extend(files.iter().map(|p| p.as_os_str()));
    args.push(out_dir.as_os_str());
    let out = cp(&args);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).matches("[OK]").count(),
        0
    );
}

/// Current process umask, read from a freshly created file (0o666 & !umask).
fn current_umask() -> u32 {
    let probe = scratch("umask").join("probe");
    fs::create_dir(&probe).unwrap();
    0o777 & !(fs::metadata(&probe).unwrap().permissions().mode() & 0o777)
}

#[test]
fn copying_directory_onto_its_own_location_is_refused() {
    let d = scratch("selfdir");
    let x = d.join("x");
    fs::create_dir(&x).unwrap();
    fs::write(x.join("keep"), b"k").unwrap();

    // Destination directory d already contains x, so the target is x itself.
    let out = cp(&[OsStr::new("-r"), x.as_os_str(), d.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("same file"), "{}", stderr_of(&out));
    assert_eq!(fs::read(x.join("keep")).unwrap(), b"k");
}

#[test]
fn dot_source_copies_contents_into_destination() {
    let d = scratch("dotsrc");
    let proj = d.join("cp-rs");
    fs::create_dir_all(proj.join("src")).unwrap();
    fs::write(proj.join("src/main.rs"), b"fn main() {}").unwrap();
    fs::write(proj.join("Cargo.toml"), b"[package]").unwrap();
    let dst = d.join("here");
    fs::create_dir(&dst).unwrap();

    // Same shape as `cp -r cp-rs/. .` run in the directory that holds cp-rs.
    let out = cp(&[
        OsStr::new("-r"),
        proj.join(".").as_os_str(),
        dst.as_os_str(),
    ]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(dst.join("src/main.rs")).unwrap(), b"fn main() {}");
    assert_eq!(fs::read(dst.join("Cargo.toml")).unwrap(), b"[package]");
    assert!(!dst.join("cp-rs").exists(), "must not create dest/cp-rs");
}

#[test]
fn symlink_timestamp_preserved_with_p() {
    let d = scratch("linktime");
    fs::write(d.join("t"), b"x").unwrap();
    symlink("t", d.join("link")).unwrap();
    let touched = Command::new("touch")
        .args(["-h", "-d", "@1000000000"])
        .arg(d.join("link"))
        .status();
    if !matches!(touched, Ok(s) if s.success()) {
        eprintln!("skipping: touch -h unavailable");
        return;
    }
    let dst = d.join("copy");
    let out = cp(&[
        OsStr::new("-P"),
        OsStr::new("-p"),
        d.join("link").as_os_str(),
        dst.as_os_str(),
    ]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::symlink_metadata(&dst).unwrap().mtime(), 1_000_000_000);
}

#[test]
fn device_node_is_recreated_or_reported() {
    use std::os::unix::fs::FileTypeExt;
    let d = scratch("device");
    let dst = d.join("null-copy");
    let out = cp(&[OsStr::new("-r"), OsStr::new("/dev/null"), dst.as_os_str()]);
    if out.status.success() {
        assert!(fs::symlink_metadata(&dst)
            .unwrap()
            .file_type()
            .is_char_device());
    } else {
        assert!(
            stderr_of(&out).contains("cannot create special file"),
            "{}",
            stderr_of(&out)
        );
    }
}

#[test]
fn xattrs_copied_with_archive() {
    let d = scratch("xattr");
    let src = d.join("src");
    fs::write(&src, b"x").unwrap();
    let set = Command::new("setfattr")
        .args(["-n", "user.cp_rs", "-v", "ok"])
        .arg(&src)
        .status();
    if !matches!(set, Ok(s) if s.success()) {
        eprintln!("skipping: setfattr unavailable or xattrs unsupported here");
        return;
    }
    let out_dir = d.join("out");
    fs::create_dir(&out_dir).unwrap();
    let out = cp(&[OsStr::new("-a"), src.as_os_str(), out_dir.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    if let Ok(got) = Command::new("getfattr")
        .args(["-n", "user.cp_rs", "--only-values"])
        .arg(out_dir.join("src"))
        .output()
    {
        assert_eq!(got.stdout, b"ok");
    }
}

#[test]
fn no_target_directory_treats_dest_as_file() {
    let d = scratch("dash-T");
    let src = d.join("src");
    fs::write(&src, b"file").unwrap();
    let dst = d.join("dst-as-file");

    let out = cp(&[OsStr::new("-T"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(&dst).unwrap(), b"file");
}

#[test]
fn no_target_directory_rejects_extra_operand() {
    let d = scratch("dash-T-extra");
    fs::write(d.join("a"), b"a").unwrap();
    fs::write(d.join("b"), b"b").unwrap();

    let out = cp(&[
        OsStr::new("-T"),
        d.join("a").as_os_str(),
        d.join("b").as_os_str(),
        d.join("c").as_os_str(),
    ]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr_of(&out).contains("extra operand"),
        "{}",
        stderr_of(&out)
    );
}

#[test]
fn remove_destination_replaces_symlink_without_writing_through() {
    let d = scratch("remove-dst");
    let src = d.join("src");
    fs::write(&src, b"new").unwrap();
    let victim = d.join("victim");
    fs::write(&victim, b"keep").unwrap();
    let dst = d.join("dst");
    symlink(&victim, &dst).unwrap();

    let out = cp(&[
        OsStr::new("--remove-destination"),
        src.as_os_str(),
        dst.as_os_str(),
    ]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(!fs::symlink_metadata(&dst).unwrap().file_type().is_symlink());
    assert_eq!(fs::read(&dst).unwrap(), b"new");
    assert_eq!(fs::read(&victim).unwrap(), b"keep");
}

#[test]
fn one_file_system_copies_normally_on_same_device() {
    let d = scratch("one-fs");
    let tree = d.join("tree");
    fs::create_dir_all(tree.join("a/b")).unwrap();
    fs::write(tree.join("a/b/f"), b"same fs").unwrap();
    let dst = d.join("out");
    fs::create_dir(&dst).unwrap();

    let out = cp(&[
        OsStr::new("-x"),
        OsStr::new("-r"),
        tree.as_os_str(),
        dst.as_os_str(),
    ]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(dst.join("tree/a/b/f")).unwrap(), b"same fs");
}

#[test]
fn sigint_removes_partial_destination() {
    let d = scratch("sigint");
    let src = d.join("big");
    // Random data, so the copy cannot finish instantly and the interrupt lands mid-write.
    let made = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "head -c {} /dev/urandom > {}",
            256 * 1024 * 1024,
            src.display()
        ))
        .status();
    if !matches!(made, Ok(s) if s.success()) {
        eprintln!("skipping: could not create source file");
        return;
    }
    let dst = d.join("copy");

    let mut child = Command::new(env!("CARGO_BIN_EXE_cp"))
        .arg(&src)
        .arg(&dst)
        .env("NO_COLOR", "1")
        .spawn()
        .expect("spawn cp");
    std::thread::sleep(Duration::from_millis(150));
    if child.try_wait().unwrap().is_some() {
        eprintln!("skipping: copy finished before the interrupt");
        return;
    }

    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("run kill");
    assert!(sent.success());
    let status = child.wait().unwrap();
    if status.code() == Some(0) {
        eprintln!("skipping: copy finished before the signal was handled");
        return;
    }
    assert_eq!(status.code(), Some(130), "{status:?}");
    assert!(
        !dst.exists(),
        "partial destination must be removed after SIGINT"
    );
}

#[test]
fn parents_recreates_source_path_under_destination() {
    let d = scratch("parents");
    fs::create_dir_all(d.join("src/deep")).unwrap();
    fs::write(d.join("src/deep/f.txt"), b"nested").unwrap();
    fs::create_dir(d.join("out")).unwrap();

    // Relative source, so the path under the destination is src/deep/f.txt.
    let out = Command::new(env!("CARGO_BIN_EXE_cp"))
        .current_dir(&d)
        .env("NO_COLOR", "1")
        .args(["--parents", "src/deep/f.txt", "out"])
        .output()
        .expect("run cp");
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(d.join("out/src/deep/f.txt")).unwrap(), b"nested");
}

#[test]
fn parents_rejects_parent_components() {
    let d = scratch("parents-dotdot");
    fs::create_dir_all(d.join("sub/out")).unwrap();
    fs::write(d.join("f"), b"x").unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_cp"))
        .current_dir(d.join("sub"))
        .env("NO_COLOR", "1")
        .args(["--parents", "../f", "out"])
        .output()
        .expect("run cp");
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr_of(&out).contains("'..'"), "{}", stderr_of(&out));
}

#[test]
fn progress_is_silent_when_stderr_is_not_a_terminal() {
    let d = scratch("progress");
    let src = d.join("src");
    fs::write(&src, vec![7u8; 1 << 20]).unwrap();
    let dst = d.join("dst");

    let out = cp(&[src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert!(!stderr_of(&out).contains('\r'));
}

#[test]
fn acl_copied_with_archive_and_preserve() {
    let d = scratch("acl");
    let src = d.join("src");
    fs::write(&src, b"x").unwrap();

    // A named-user entry for ourselves makes the file carry an extended ACL.
    let uid = match Command::new("id").arg("-u").output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => {
            eprintln!("skipping: id unavailable");
            return;
        }
    };
    let spec = format!("u:{uid}:r");
    let set = Command::new("setfacl")
        .args(["-m", &spec])
        .arg(&src)
        .status();
    if !matches!(set, Ok(s) if s.success()) {
        eprintln!("skipping: setfacl unavailable or ACLs unsupported here");
        return;
    }

    let out_dir = d.join("out");
    fs::create_dir(&out_dir).unwrap();
    let out = cp(&[OsStr::new("-p"), src.as_os_str(), out_dir.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));

    let want = Command::new("getfacl")
        .args(["-p", "--omit-header"])
        .arg(&src)
        .output();
    let got = Command::new("getfacl")
        .args(["-p", "--omit-header"])
        .arg(out_dir.join("src"))
        .output();
    if let (Ok(w), Ok(g)) = (want, got) {
        assert_eq!(w.stdout, g.stdout, "ACL must match after cp -p");
    }
}

#[test]
fn sigint_removes_directories_created_by_the_run() {
    let d = scratch("sigint-dir");
    let tree = d.join("tree");
    fs::create_dir(&tree).unwrap();
    let made = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "head -c {} /dev/urandom > {}",
            256 * 1024 * 1024,
            tree.join("big").display()
        ))
        .status();
    if !matches!(made, Ok(s) if s.success()) {
        eprintln!("skipping: could not create source file");
        return;
    }
    let dst = d.join("out");

    let mut child = Command::new(env!("CARGO_BIN_EXE_cp"))
        .arg("-r")
        .arg(&tree)
        .arg(&dst)
        .env("NO_COLOR", "1")
        .spawn()
        .expect("spawn cp");
    std::thread::sleep(Duration::from_millis(150));
    if child.try_wait().unwrap().is_some() {
        eprintln!("skipping: copy finished before the interrupt");
        return;
    }
    let sent = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("run kill");
    assert!(sent.success());
    let status = child.wait().unwrap();
    if status.code() == Some(0) {
        eprintln!("skipping: copy finished before the signal was handled");
        return;
    }
    assert_eq!(status.code(), Some(130), "{status:?}");
    assert!(
        !dst.exists(),
        "directory created by the run must be removed"
    );
    assert!(tree.join("big").exists(), "the source must be untouched");
}

#[test]
fn ddlc_flag_is_hidden_and_prints_the_poem() {
    let help = cp(&[OsStr::new("--help")]);
    assert!(!String::from_utf8_lossy(&help.stdout).contains("ddlc"));

    let out = cp(&[OsStr::new("--ddlc")]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let poem =
        fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/poems/something.poem")).unwrap();
    let first = poem
        .lines()
        .find(|l| !l.trim().is_empty() && !l.starts_with("# "))
        .unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains(first.trim()));
}

#[test]
fn recursive_copy_gives_new_directory_source_mode_without_p() {
    let d = scratch("dirmode");
    let src = d.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("f"), b"x").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o750)).unwrap();
    let dst = d.join("dst");

    let out = cp(&[OsStr::new("-r"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let mode = fs::metadata(&dst).unwrap().mode() & 0o7777;
    assert_eq!(mode, 0o750 & !current_umask());
}

#[test]
fn symlink_of_a_symlink_points_at_the_link_not_its_target() {
    let d = scratch("symlink-abs");
    fs::write(d.join("target"), b"t").unwrap();
    symlink("target", d.join("link")).unwrap();
    let dst = d.join("out");

    let out = cp(&[
        OsStr::new("-s"),
        d.join("link").as_os_str(),
        dst.as_os_str(),
    ]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let expected = fs::canonicalize(&d).unwrap().join("link");
    assert_eq!(fs::read_link(&dst).unwrap(), expected);
}

#[test]
fn preserve_timestamps_only_does_not_copy_mode() {
    let d = scratch("preserve-ts");
    let src = d.join("src");
    let dst = d.join("dst");
    fs::write(&src, b"ts").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o755)).unwrap();
    set_mtime(&src, 1_000_000_000);
    fs::write(&dst, b"old").unwrap();
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o600)).unwrap();

    let out = cp(&[
        OsStr::new("--preserve=timestamps"),
        src.as_os_str(),
        dst.as_os_str(),
    ]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::metadata(&dst).unwrap().mtime(), 1_000_000_000);
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn dash_s_handles_broken_source_symlink() {
    let d = scratch("sym-broken");
    let broken = d.join("broken");
    symlink("does-not-exist", &broken).unwrap();
    let dst = d.join("out");

    let out = cp(&[OsStr::new("-s"), broken.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let expected = fs::canonicalize(&d).unwrap().join("broken");
    assert_eq!(fs::read_link(&dst).unwrap(), expected);
}

#[test]
fn dash_sf_replaces_symlink_pointing_to_source() {
    let d = scratch("sym-sf");
    let src = d.join("src");
    fs::write(&src, b"x").unwrap();
    let dst = d.join("dst");
    symlink(&src, &dst).unwrap();

    let out = cp(&[OsStr::new("-sf"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    let expected = fs::canonicalize(&d).unwrap().join("src");
    assert_eq!(fs::read_link(&dst).unwrap(), expected);
}

#[test]
fn reflink_always_does_not_truncate_existing_dest_on_failure() {
    let d = scratch("reflink-notrunc");
    let src = d.join("src");
    let dst = d.join("dst");
    fs::write(&src, b"new-content").unwrap();
    fs::write(&dst, b"keep-existing").unwrap();

    let out = cp(&[
        OsStr::new("--reflink=always"),
        src.as_os_str(),
        dst.as_os_str(),
    ]);
    if !out.status.success() {
        assert_eq!(fs::read(&dst).unwrap(), b"keep-existing");
    }
}

#[test]
fn preserve_updates_zero_mode_existing_destination() {
    let d = scratch("zero-mode");
    let src = d.join("src");
    let dst = d.join("dst");
    fs::write(&src, b"data").unwrap();
    fs::set_permissions(&src, fs::Permissions::from_mode(0o640)).unwrap();
    set_mtime(&src, 1_000_000_000);
    fs::write(&dst, b"old").unwrap();
    fs::set_permissions(&dst, fs::Permissions::from_mode(0o000)).unwrap();

    let out = cp(&[OsStr::new("-pf"), src.as_os_str(), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::metadata(&dst).unwrap().mtime(), 1_000_000_000);
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o640
    );
}

#[test]
fn dot_source_with_trailing_slash_copies_contents() {
    let d = scratch("dotslash");
    let src = d.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("a.txt"), b"a").unwrap();
    let dst = d.join("dst");
    fs::create_dir(&dst).unwrap();

    let arg = format!("{}/./", src.display());
    let out = cp(&[OsStr::new("-r"), OsStr::new(&arg), dst.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(dst.join("a.txt")).unwrap(), b"a");
    assert!(!dst.join("src").exists());
}

#[test]
fn no_color_after_double_dash_is_treated_as_operand() {
    let d = scratch("dashdash-nocolor");
    fs::write(d.join("--no-color"), b"literal").unwrap();
    let dst = d.join("out");

    let out = Command::new(env!("CARGO_BIN_EXE_cp"))
        .current_dir(&d)
        .env("NO_COLOR", "1")
        .args(["--", "--no-color", dst.to_str().unwrap()])
        .output()
        .expect("run cp");
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(&dst).unwrap(), b"literal");
}

#[test]
fn update_follows_destination_symlink_for_mtime() {
    let d = scratch("update-sym");
    let src = d.join("src");
    let target = d.join("target");
    let link = d.join("link");
    fs::write(&src, b"newer-src").unwrap();
    set_mtime(&src, 1_500_000_000);
    fs::write(&target, b"older-target").unwrap();
    set_mtime(&target, 1_000_000_000);
    symlink(&target, &link).unwrap();

    let out = cp(&[OsStr::new("-u"), src.as_os_str(), link.as_os_str()]);
    assert!(out.status.success(), "{}", stderr_of(&out));
    assert_eq!(fs::read(&target).unwrap(), b"newer-src");
}
