//! Command-line parsing. Mirrors GNU cp's short/long option grammar for the
//! commonly used subset, plus the project's own `-V` (SHA-256 verify) option.

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymlinkMode {
    /// -P / -d: never follow symlinks found in the source tree.
    Never,
    /// -H: follow only symlinks named on the command line.
    CommandLine,
    /// -L: always follow symlinks.
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overwrite {
    Clobber,
    NoClobber,
    Interactive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMode {
    Copy,
    Hard,
    Symbolic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reflink {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressMode {
    /// On when stderr is a terminal and the output is not otherwise disturbed.
    Auto,
    /// Always on (--progress).
    Always,
    /// Always off (--no-progress).
    Never,
}

#[derive(Debug, Clone)]
pub struct Options {
    pub recursive: bool,
    pub symlinks: SymlinkMode,
    pub overwrite: Overwrite,
    pub force: bool,
    pub update: bool,
    pub verbose: bool,
    pub quiet: bool,
    pub preserve_mode: bool,
    pub preserve_ownership: bool,
    pub preserve_timestamps: bool,
    pub preserve_acl: bool,
    pub preserve_links: bool,
    pub preserve_xattr: bool,
    pub no_target_directory: bool,
    pub one_file_system: bool,
    pub remove_destination: bool,
    pub parents: bool,
    pub progress: ProgressMode,
    pub report: bool,
    pub link: LinkMode,
    pub reflink: Reflink,
    pub verify: bool,
    pub stats: bool,
    pub no_color: bool,
    pub banner: bool,
    pub github: bool,
    pub target_dir: Option<PathBuf>,
    pub paths: Vec<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            recursive: false,
            symlinks: SymlinkMode::Always,
            overwrite: Overwrite::Clobber,
            force: false,
            update: false,
            verbose: false,
            quiet: false,
            preserve_mode: false,
            preserve_ownership: false,
            preserve_timestamps: false,
            preserve_acl: false,
            preserve_links: false,
            preserve_xattr: false,
            no_target_directory: false,
            one_file_system: false,
            remove_destination: false,
            parents: false,
            progress: ProgressMode::Auto,
            report: false,
            link: LinkMode::Copy,
            reflink: Reflink::Auto,
            verify: false,
            stats: false,
            no_color: false,
            banner: false,
            github: false,
            target_dir: None,
            paths: Vec::new(),
        }
    }
}

pub enum Parsed {
    Run(Options),
    Help,
    Version,
    /// Hidden: `--ddlc` prints the bundled poem.
    Poem,
}

pub const VERSION: &str = "cp (cp-rs) 0.1.0 — just Monika";

pub const HELP: &str = r#"Usage: cp [OPTION]... [-T] SOURCE DEST
  or:  cp [OPTION]... SOURCE... DIRECTORY
  or:  cp [OPTION]... -t DIRECTORY SOURCE...
Copy SOURCE to DEST, or multiple SOURCE(s) to DIRECTORY.
A familiar little command, with a little more personality.

  -a, --archive          same as -dR --preserve=all
  -d                     same as --no-dereference --preserve=links
  -r, -R, --recursive    copy directories recursively
  -f, --force            remove existing destinations that cannot be opened
  -i, --interactive      prompt before overwriting
  -n, --no-clobber       do not overwrite an existing file
  -u, --update           copy only when SOURCE is newer than DEST
  -v, --verbose          explain what is being done
  -p, --preserve[=LIST]  preserve mode, ownership, timestamps, and ACLs
                         (LIST: all, mode, ownership, timestamps, links, xattr)
  -l, --link             hard link files instead of copying
  -s, --symbolic-link    make symbolic links instead of copying
  -P, --no-dereference   never follow symbolic links in SOURCE
  -L, --dereference      always follow symbolic links in SOURCE
  -H                     follow symbolic links given on the command line
  -t, --target-directory=DIRECTORY
                         copy all SOURCE arguments into DIRECTORY
  -T, --no-target-directory
                         treat DEST as a normal file, never as a directory
  -x, --one-file-system  do not descend into other file systems
      --remove-destination
                         remove each existing destination before copying
      --parents          append the source's path to DEST (dest/a/b/f for a/b/f)
      --progress         show a progress bar on stderr (default: only on a terminal)
      --no-progress      never show the progress bar
      --report           print one [OK] line per copy even when not on a terminal
  -V                     verify every copy with SHA-256 (cp-rs extension)
      --verify           verify every copy with SHA-256 (same as -V)
      --reflink[=WHEN]   auto (default), always, never; see README
      --stats            print copy statistics to stderr
  -q, --quiet            suppress verbose output and statistics
      --no-color         disable colored output (NO_COLOR is also honored)
      --banner           print the startup banner
      --github           show the project card, links, and credits
      --help             display this help and exit
      --version          display version information and exit
"#;

pub fn parse<I>(args: I) -> Result<Parsed, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    let mut o = Options::default();
    let mut symlinks: Option<SymlinkMode> = None;
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut only_paths = false;

    while let Some(arg) = args.next() {
        // Non-UTF-8 names can never be options, so treat them as operands.
        let s = arg.to_str().unwrap_or("");

        if only_paths || s == "-" || !s.starts_with('-') {
            paths.push(PathBuf::from(&arg));
            continue;
        }
        if s == "--" {
            only_paths = true;
            continue;
        }

        if let Some(long) = s.strip_prefix("--") {
            let (name, value) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (long, None),
            };
            match name {
                "help" => return Ok(Parsed::Help),
                "version" => return Ok(Parsed::Version),
                "recursive" => o.recursive = true,
                "archive" => archive(&mut o, &mut symlinks),
                "dereference" => symlinks = Some(SymlinkMode::Always),
                "no-dereference" => symlinks = Some(SymlinkMode::Never),
                "force" => force(&mut o),
                "interactive" => o.overwrite = Overwrite::Interactive,
                "no-clobber" => o.overwrite = Overwrite::NoClobber,
                "update" => o.update = true,
                "verbose" => o.verbose = true,
                "quiet" => o.quiet = true,
                "preserve" => apply_preserve_list(&mut o, value)?,
                "link" => o.link = LinkMode::Hard,
                "symbolic-link" => o.link = LinkMode::Symbolic,
                "target-directory" => {
                    let dir = match value {
                        Some(v) => PathBuf::from(v),
                        None => PathBuf::from(args.next().ok_or_else(|| {
                            "option '--target-directory' requires an argument".to_string()
                        })?),
                    };
                    o.target_dir = Some(dir);
                }
                "reflink" => {
                    o.reflink = match value {
                        None | Some("auto") => Reflink::Auto,
                        Some("always") => Reflink::Always,
                        Some("never") => Reflink::Never,
                        Some(v) => return Err(format!("invalid argument '{v}' for '--reflink'")),
                    }
                }
                "verify" => o.verify = true,
                "no-target-directory" => o.no_target_directory = true,
                "one-file-system" => o.one_file_system = true,
                "remove-destination" => o.remove_destination = true,
                "parents" => o.parents = true,
                "progress" => o.progress = ProgressMode::Always,
                "no-progress" => o.progress = ProgressMode::Never,
                "report" => o.report = true,
                "ddlc" => return Ok(Parsed::Poem),
                "stats" => o.stats = true,
                "no-color" => o.no_color = true,
                "banner" => o.banner = true,
                "github" => o.github = true,
                _ => return Err(format!("unrecognized option '--{name}'")),
            }
            continue;
        }

        // Short option cluster, e.g. "-rv" or "-tDIR".
        for (idx, c) in s[1..].char_indices() {
            match c {
                'r' | 'R' => o.recursive = true,
                'a' => archive(&mut o, &mut symlinks),
                'd' => {
                    symlinks = Some(SymlinkMode::Never);
                    o.preserve_links = true;
                }
                'f' => force(&mut o),
                'i' => o.overwrite = Overwrite::Interactive,
                'n' => o.overwrite = Overwrite::NoClobber,
                'u' => o.update = true,
                'v' => o.verbose = true,
                'q' => o.quiet = true,
                'p' => preserve_default(&mut o),
                'l' => o.link = LinkMode::Hard,
                's' => o.link = LinkMode::Symbolic,
                'P' => symlinks = Some(SymlinkMode::Never),
                'L' => symlinks = Some(SymlinkMode::Always),
                'H' => symlinks = Some(SymlinkMode::CommandLine),
                'V' => o.verify = true,
                'T' => o.no_target_directory = true,
                'x' => o.one_file_system = true,
                't' => {
                    // `s` is "-...", so the attached value starts after "-" + 't'.
                    let attached = &s[2 + idx..];
                    let dir = if attached.is_empty() {
                        PathBuf::from(
                            args.next()
                                .ok_or_else(|| "option requires an argument -- 't'".to_string())?,
                        )
                    } else {
                        PathBuf::from(attached)
                    };
                    o.target_dir = Some(dir);
                    break;
                }
                _ => return Err(format!("invalid option -- '{c}'")),
            }
        }
    }

    o.paths = paths;
    o.symlinks = symlinks.unwrap_or(if o.recursive {
        SymlinkMode::Never
    } else {
        SymlinkMode::Always
    });
    Ok(Parsed::Run(o))
}

fn preserve_default(o: &mut Options) {
    o.preserve_mode = true;
    o.preserve_ownership = true;
    o.preserve_timestamps = true;
    o.preserve_acl = true;
}

fn archive(o: &mut Options, symlinks: &mut Option<SymlinkMode>) {
    o.recursive = true;
    preserve_default(o);
    o.preserve_links = true;
    o.preserve_xattr = true;
    *symlinks = Some(SymlinkMode::Never);
}

fn force(o: &mut Options) {
    o.force = true;
    if o.overwrite == Overwrite::Interactive {
        o.overwrite = Overwrite::Clobber;
    }
}

fn apply_preserve_list(o: &mut Options, value: Option<&str>) -> Result<(), String> {
    let Some(list) = value else {
        preserve_default(o);
        return Ok(());
    };
    for item in list.split(',') {
        match item {
            "all" => {
                preserve_default(o);
                o.preserve_links = true;
                o.preserve_xattr = true;
            }
            "mode" => o.preserve_mode = true,
            "ownership" => o.preserve_ownership = true,
            "timestamps" => o.preserve_timestamps = true,
            "links" => o.preserve_links = true,
            "xattr" => o.preserve_xattr = true,
            other => return Err(format!("invalid argument '{other}' for '--preserve'")),
        }
    }
    Ok(())
}
