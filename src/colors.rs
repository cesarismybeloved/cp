//! Terminal styling with a DDLC-inspired palette (256-color codes).
//!
//! Colors are only emitted when the target stream is a terminal, `NO_COLOR`
//! is unset (or empty), `TERM` is not `dumb`, and `--no-color` was not given.

use std::io::{self, IsTerminal};

const RESET: &str = "\x1b[0m";

#[derive(Clone, Copy)]
pub enum Style {
    /// Soft pink: main highlight.
    Pink,
    /// Rose: values and paths.
    Rose,
    /// Dark pink, bold: titles and emphasis.
    DarkPink,
    /// Lilac: labels and separators.
    Lilac,
    /// Pale cyan: links and secondary information.
    Cyan,
    /// Green: successful operations.
    Green,
    /// Red, bold: errors.
    Red,
    /// Light gray: normal text.
    Gray,
    /// Dim gray: rules and quiet decoration.
    Dim,
}

impl Style {
    fn code(self) -> &'static str {
        match self {
            Style::Pink => "\x1b[1;38;5;213m",
            Style::Rose => "\x1b[38;5;205m",
            Style::DarkPink => "\x1b[1;38;5;198m",
            Style::Lilac => "\x1b[38;5;177m",
            Style::Cyan => "\x1b[38;5;123m",
            Style::Green => "\x1b[38;5;121m",
            Style::Red => "\x1b[1;38;5;196m",
            Style::Gray => "\x1b[38;5;252m",
            Style::Dim => "\x1b[38;5;244m",
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    out: bool,
    err: bool,
}

impl Palette {
    pub fn new(no_color_flag: bool) -> Self {
        let env_off = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
        let dumb = std::env::var("TERM").is_ok_and(|t| t == "dumb");
        let base = !no_color_flag && !env_off && !dumb;
        Palette {
            out: base && io::stdout().is_terminal(),
            err: base && io::stderr().is_terminal(),
        }
    }

    pub fn paint_out(&self, style: Style, text: &str) -> String {
        paint(self.out, style, text)
    }

    pub fn paint_err(&self, style: Style, text: &str) -> String {
        paint(self.err, style, text)
    }

    pub fn banner(&self) -> String {
        format!(
            "{} {} {}",
            self.paint_out(Style::Rose, "♡"),
            self.paint_out(Style::DarkPink, "cp"),
            self.paint_out(Style::Rose, "♡  just monika")
        )
    }
}

fn paint(on: bool, style: Style, text: &str) -> String {
    if on {
        format!("{}{}{}", style.code(), text, RESET)
    } else {
        text.to_string()
    }
}
