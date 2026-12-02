//! Error formatting in GNU style: "cp: cannot ...: <strerror>".

use std::io;

use crate::colors::{Palette, Style};

/// Returns the OS message without Rust's " (os error N)" suffix.
pub fn io_msg(err: &io::Error) -> String {
    let text = err.to_string();
    match text.find(" (os error") {
        Some(pos) => text[..pos].to_string(),
        None => text,
    }
}

pub fn report(pal: &Palette, msg: &str) {
    eprintln!("{} {}", pal.paint_err(Style::Red, "cp:"), msg);
}
