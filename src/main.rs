//! cp — a familiar command, reinvented with care.

mod cli;
mod colors;
mod copy;
mod errors;
mod interrupt;
mod metadata;
mod progress;
mod sha256;
mod stats;
mod strategy;
mod ui;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use cli::{Options, Parsed};
use colors::Palette;

fn main() -> ExitCode {
    interrupt::install_handler();
    let raw: Vec<OsString> = std::env::args_os().skip(1).collect();
    let no_color_flag = raw
        .iter()
        .take_while(|a| a.to_str() != Some("--"))
        .any(|a| a.to_str() == Some("--no-color"));
    let pal = Palette::new(no_color_flag);

    let opts = match cli::parse(raw) {
        Ok(Parsed::Run(o)) => o,
        Ok(Parsed::Help) => {
            print!("{}", ui::styled_help(&pal));
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Poem) => {
            ui::print_poem(&pal);
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Version) => {
            println!("{}", cli::VERSION);
            return ExitCode::SUCCESS;
        }
        Err(msg) => {
            errors::report(&pal, &msg);
            eprintln!("Try 'cp --help' for more information.");
            return ExitCode::FAILURE;
        }
    };

    if opts.github {
        print!("{}", ui::github_card(&pal));
        return ExitCode::SUCCESS;
    }

    if opts.banner && !opts.quiet {
        println!("{}", pal.banner());
    }

    // `cp --banner` on its own only shows the banner.
    if opts.banner && opts.paths.is_empty() && opts.target_dir.is_none() {
        return ExitCode::SUCCESS;
    }

    let (sources, dest) = match split_operands(&opts) {
        Ok(v) => v,
        Err(msg) => {
            errors::report(&pal, &msg);
            eprintln!("Try 'cp --help' for more information.");
            return ExitCode::FAILURE;
        }
    };

    let want_stats = opts.stats && !opts.quiet;
    let mut copier = copy::Copier::new(opts, pal);
    copier.run(&sources, &dest);
    copier.finish();

    if want_stats {
        eprintln!("{}", copier.stats.report(&pal));
    }

    if copier.failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Splits positional operands into (sources, destination).
fn split_operands(opts: &Options) -> Result<(Vec<PathBuf>, PathBuf), String> {
    let mut paths = opts.paths.clone();
    if let Some(target) = &opts.target_dir {
        if paths.is_empty() {
            return Err("missing file operand".to_string());
        }
        return Ok((paths, target.clone()));
    }
    if paths.len() < 2 {
        return Err(match paths.first() {
            None => "missing file operand".to_string(),
            Some(p) => format!("missing destination file operand after '{}'", p.display()),
        });
    }
    let dest = paths
        .pop()
        .ok_or_else(|| "missing destination".to_string())?;
    Ok((paths, dest))
}
