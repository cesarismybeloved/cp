//! Presentation: the colored help screen, the `--github` card and terminal geometry.
//! Purely cosmetic; it only runs when the user asks for it.

use std::os::raw::{c_int, c_ulong};

use crate::cli::HELP;
use crate::colors::{Palette, Style};

pub const REPO_URL: &str = "https://github.com/cesarismybeloved/cp";
pub const ISSUES_URL: &str = "https://github.com/cesarismybeloved/cp/issues";
pub const DEVELOPER: &str = "Monika";

#[repr(C)]
struct Winsize {
    ws_row: u16,
    ws_col: u16,
    ws_xpixel: u16,
    ws_ypixel: u16,
}

extern "C" {
    fn ioctl(fd: c_int, request: c_ulong, ...) -> c_int;
}

/// TIOCGWINSZ, the request that reads the terminal size. Its value depends on the OS.
/// On other platforms the lookup is skipped and the default width is used.
#[cfg(any(target_os = "linux", target_os = "android"))]
const TIOCGWINSZ: Option<c_ulong> = Some(0x5413);
#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
))]
const TIOCGWINSZ: Option<c_ulong> = Some(0x4008_7468);
#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios",
    target_os = "freebsd",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "dragonfly"
)))]
const TIOCGWINSZ: Option<c_ulong> = None;

/// Columns of the terminal on `fd`, or 80 when unknown.
pub fn terminal_width_fd(fd: c_int) -> usize {
    let mut ws = Winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    if let Some(request) = TIOCGWINSZ {
        // SAFETY: TIOCGWINSZ writes a struct winsize into the pointer we pass.
        let rc = unsafe { ioctl(fd, request, &mut ws as *mut Winsize) };
        if rc == 0 && ws.ws_col >= 20 {
            return ws.ws_col as usize;
        }
    }
    std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|w| *w >= 20)
        .unwrap_or(80)
}

/// Columns of the terminal on stdout, or 80 when unknown.
pub fn terminal_width() -> usize {
    terminal_width_fd(1)
}

/// The help screen with colors per part. Plain text when colors are off.
pub fn styled_help(pal: &Palette) -> String {
    let mut out = String::new();
    for line in HELP.lines() {
        let painted = if line.is_empty() {
            String::new()
        } else if line.starts_with("Usage:") || line.starts_with("  or:") {
            colorize_usage(pal, line)
        } else if line.trim_start().starts_with('-') {
            option_line(pal, line)
        } else if line.starts_with("Copy ") {
            pal.paint_out(Style::Pink, line)
        } else {
            pal.paint_out(Style::Gray, line)
        };
        out.push_str(&painted);
        out.push('\n');
    }
    out
}

fn colorize_usage(pal: &Palette, line: &str) -> String {
    match line.find("cp ") {
        Some(pos) => format!(
            "{}{}{}",
            pal.paint_out(Style::Pink, &line[..pos]),
            pal.paint_out(Style::DarkPink, "cp"),
            pal.paint_out(Style::Gray, &line[pos + 2..])
        ),
        None => pal.paint_out(Style::Gray, line),
    }
}

/// An option line: the flags in rose, the description in gray. Works for any indent,
/// because some options are indented by two spaces and others by six.
fn option_line(pal: &Palette, line: &str) -> String {
    let body = line.trim_start();
    let indent = " ".repeat(line.len() - body.len());
    match body.find("  ") {
        Some(pos) => format!(
            "{}{}{}",
            indent,
            pal.paint_out(Style::Rose, &body[..pos]),
            pal.paint_out(Style::Gray, &body[pos..])
        ),
        None => format!("{}{}", indent, pal.paint_out(Style::Rose, body)),
    }
}

/// One labeled line of the card. Returns the styled text and its visible width.
fn labeled(pal: &Palette, label: &str, value: &str, style: Style) -> (String, usize) {
    let label = format!("{label:<16}");
    let visible = label.chars().count() + value.chars().count();
    (
        format!(
            "{}{}",
            pal.paint_out(Style::Lilac, &label),
            pal.paint_out(style, value)
        ),
        visible,
    )
}

/// Pads `styled` so that, inside a block of `block` columns, it sits centered.
fn centered_in(block: usize, styled: &str, visible: usize) -> String {
    format!(
        "{}{}",
        " ".repeat(block.saturating_sub(visible) / 2),
        styled
    )
}

/// The `--github` card: title, developer, source and issues links, centered on the terminal.
pub fn github_card(pal: &Palette) -> String {
    let width = terminal_width();
    let info = [
        labeled(pal, "Developer:", DEVELOPER, Style::Rose),
        labeled(pal, "repository:", REPO_URL, Style::Cyan),
        labeled(pal, "issues:", ISSUES_URL, Style::Cyan),
    ];
    let block = info.iter().map(|(_, w)| *w).max().unwrap_or(0);
    let left = " ".repeat(width.saturating_sub(block) / 2);

    let title = format!(
        "{} {} {}",
        pal.paint_out(Style::Rose, "♡"),
        pal.paint_out(Style::DarkPink, "cp"),
        pal.paint_out(Style::Rose, "♡")
    );
    let subtitle = pal.paint_out(Style::Lilac, "just monika");
    let rule = pal.paint_out(Style::Dim, &"─".repeat(block));
    let footer = pal.paint_out(Style::Rose, "Just Monika. ♡");

    let mut out = String::from("\n");
    out.push_str(&format!("{left}{}\n", centered_in(block, &title, 6)));
    out.push_str(&format!("{left}{}\n", centered_in(block, &subtitle, 11)));
    out.push_str(&format!("{left}{rule}\n\n"));
    for (styled, _) in &info {
        out.push_str(&format!("{left}{styled}\n"));
    }
    out.push_str(&format!("\n{left}{}\n", centered_in(block, &footer, 14)));
    out
}

const POEM: &str = include_str!("../poems/something.poem");

/// Hidden `--ddlc`: prints the poem bundled into the binary. The first line, if it
/// starts with "# ", is the title.
pub fn print_poem(pal: &Palette) {
    let mut lines = POEM.lines();
    if let Some(title) = lines.next() {
        let title = title.trim_start_matches("# ").trim();
        println!("{}", pal.paint_out(Style::DarkPink, title));
    }
    for line in lines {
        if line.trim().is_empty() {
            println!();
        } else {
            println!("  {}", pal.paint_out(Style::Rose, line));
        }
    }
}
