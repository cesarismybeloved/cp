//! Optional progress bar on stderr.
//!
//! Shown only when stderr is a terminal and the bar cannot get in the way: never with
//! -q, -v or -i, and never with --no-progress. It updates after each file, because a
//! copy of one file is a single kernel call, and reporting inside it would mean giving
//! up the kernel copy path.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::colors::{Palette, Style};
use crate::stats::human;
use crate::ui::terminal_width;

const BAR_WIDTH: usize = 24;
const REDRAW_EVERY: Duration = Duration::from_millis(100);
const MAX_WALK_DEPTH: usize = 256;

pub struct Progress {
    enabled: bool,
    drew: bool,
    total: u64,
    done: u64,
    started: Instant,
    last_draw: Option<Instant>,
    pal: Palette,
}

impl Progress {
    pub fn new(pal: Palette) -> Self {
        Progress {
            enabled: false,
            drew: false,
            total: 0,
            done: 0,
            started: Instant::now(),
            last_draw: None,
            pal,
        }
    }

    pub fn enable(&mut self, total: u64) {
        self.enabled = true;
        self.total = total;
        self.started = Instant::now();
    }

    /// Records `bytes` copied for the file `name`, and redraws if the last draw is old enough.
    pub fn add(&mut self, bytes: u64, name: &str) {
        if !self.enabled {
            return;
        }
        self.done = self.done.saturating_add(bytes);
        let now = Instant::now();
        if self
            .last_draw
            .is_some_and(|t| now.duration_since(t) < REDRAW_EVERY)
        {
            return;
        }
        self.last_draw = Some(now);
        self.draw(name);
    }

    fn draw(&mut self, name: &str) {
        let pct = (self.done.min(self.total) * 100)
            .checked_div(self.total)
            .unwrap_or(0) as usize;
        let filled = BAR_WIDTH * pct / 100;
        let secs = self.started.elapsed().as_secs_f64().max(0.001);
        let rate = self.done as f64 / 1_048_576.0 / secs;
        let room = terminal_width().saturating_sub(BAR_WIDTH + 48).max(8);
        let name: String = name.chars().take(room).collect();

        let bar = format!(
            "{}{}",
            self.pal.paint_err(Style::Pink, &"\u{2588}".repeat(filled)),
            self.pal
                .paint_err(Style::Dim, &"\u{2591}".repeat(BAR_WIDTH - filled))
        );
        eprint!(
            "\r\x1b[K{} {:>3}%  {} / {}  {:>7.1} MiB/s  {}",
            bar,
            pct,
            human(self.done),
            human(self.total),
            rate,
            self.pal.paint_err(Style::Lilac, &name)
        );
        let _ = io::stderr().flush();
        self.drew = true;
    }

    /// Clears the bar line, so the final report starts on a clean line.
    pub fn finish(&self) {
        if self.drew {
            eprint!("\r\x1b[K");
            let _ = io::stderr().flush();
        }
    }
}

/// Approximate number of bytes a copy of `sources` will move, used for the percentage.
/// Symlinks count as zero, and the walk stops at a fixed depth so symlink loops end.
pub fn total_bytes(sources: &[PathBuf], recursive: bool, follow: bool) -> u64 {
    sources.iter().map(|s| walk(s, recursive, follow, 0)).sum()
}

fn walk(path: &Path, recursive: bool, follow: bool, depth: usize) -> u64 {
    let meta = if follow {
        fs::metadata(path)
    } else {
        fs::symlink_metadata(path)
    };
    let Ok(meta) = meta else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if meta.is_dir() && recursive && depth < MAX_WALK_DEPTH {
        let Ok(entries) = fs::read_dir(path) else {
            return 0;
        };
        return entries
            .flatten()
            .map(|e| walk(&e.path(), recursive, follow, depth + 1))
            .sum();
    }
    0
}
