//! Copy statistics, printed only when `--stats` is given.

use std::time::Instant;

use crate::colors::{Palette, Style};

#[derive(Default)]
pub struct Stats {
    pub files: u64,
    pub dirs: u64,
    pub links: u64,
    pub skipped: u64,
    pub bytes: u64,
    pub verified: u64,
    pub errors: u64,
    started: Option<Instant>,
}

impl Stats {
    pub fn start() -> Self {
        Stats {
            started: Some(Instant::now()),
            ..Default::default()
        }
    }

    pub fn report(&self, pal: &Palette) -> String {
        let secs = self.started.map_or(0.0, |t| t.elapsed().as_secs_f64());
        let mib = self.bytes as f64 / 1_048_576.0;
        let rate = if secs > 0.0 { mib / secs } else { 0.0 };

        let mut out = format!(
            "{} {} files, {} dirs, {} links, {} skipped, {} errors\n",
            pal.paint_err(Style::Pink, "stats:"),
            self.files,
            self.dirs,
            self.links,
            self.skipped,
            self.errors
        );
        out.push_str(&format!(
            "{} {} in {:.3} s ({:.1} MiB/s)",
            pal.paint_err(Style::Pink, "copied:"),
            human(self.bytes),
            secs,
            rate
        ));
        if self.verified > 0 {
            out.push_str(&format!(
                "\n{} {} files verified with SHA-256",
                pal.paint_err(Style::Green, "verify:"),
                self.verified
            ));
        }
        out
    }
}

pub fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut i = 0;
    while value >= 1024.0 && i < UNITS.len() - 1 {
        value /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.2} {}", UNITS[i])
    }
}
