use std::fmt::{self, Display};
use std::io::IsTerminal;
use std::sync::OnceLock;

#[derive(Clone, Copy)]
pub enum Stream {
    Out,
    Err,
}

pub const RED: &str = "1;31";
pub const YELLOW: &str = "1;33";
pub const GREEN: &str = "1;32";
pub const BOLD: &str = "1";
pub const DIM: &str = "2";

fn wanted(env: impl Fn(&str) -> Option<String>, terminal: bool) -> bool {
    let set = |k: &str| env(k).is_some_and(|v| !v.is_empty());
    if set("NO_COLOR") {
        return false;
    }
    if env("CLICOLOR_FORCE").is_some_and(|v| v != "0" && !v.is_empty()) {
        return true;
    }
    terminal && env("TERM").as_deref() != Some("dumb")
}

pub fn color(stream: Stream) -> bool {
    static OUT: OnceLock<bool> = OnceLock::new();
    static ERR: OnceLock<bool> = OnceLock::new();
    let (cell, terminal): (_, fn() -> bool) = match stream {
        Stream::Out => (&OUT, || std::io::stdout().is_terminal()),
        Stream::Err => (&ERR, || std::io::stderr().is_terminal()),
    };
    *cell.get_or_init(|| wanted(|k| std::env::var(k).ok(), terminal()))
}

pub struct Painted<T> {
    on: bool,
    code: &'static str,
    text: T,
}

impl<T: Display> Display for Painted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.on {
            write!(f, "\x1b[{}m{}\x1b[0m", self.code, self.text)
        } else {
            write!(f, "{}", self.text)
        }
    }
}

impl<T> Painted<T> {
    fn new(on: bool, code: &'static str, text: T) -> Self {
        Painted { on, code, text }
    }
}

pub fn paint<T: Display>(stream: Stream, code: &'static str, text: T) -> Painted<T> {
    Painted::new(color(stream), code, text)
}

pub fn ok(msg: fmt::Arguments<'_>) {
    println!("{} {msg}", paint(Stream::Out, GREEN, "✓"));
}

pub fn warn(msg: fmt::Arguments<'_>) {
    println!(
        "{} {}",
        paint(Stream::Out, YELLOW, "!"),
        paint(Stream::Out, "33", msg)
    );
}

pub fn warn_err(msg: fmt::Arguments<'_>) {
    eprintln!(
        "{} {}",
        paint(Stream::Err, YELLOW, "!"),
        paint(Stream::Err, "33", msg)
    );
}

pub fn fail(msg: fmt::Arguments<'_>) {
    println!(
        "{} {}",
        paint(Stream::Out, RED, "✗"),
        paint(Stream::Out, "31", msg)
    );
}

#[macro_export]
macro_rules! say_ok {
    ($($t:tt)*) => { $crate::utils::term::ok(format_args!($($t)*)) };
}

#[macro_export]
macro_rules! say_warn {
    ($($t:tt)*) => { $crate::utils::term::warn(format_args!($($t)*)) };
}

#[macro_export]
macro_rules! say_warn_err {
    ($($t:tt)*) => { $crate::utils::term::warn_err(format_args!($($t)*)) };
}

#[macro_export]
macro_rules! say_fail {
    ($($t:tt)*) => { $crate::utils::term::fail(format_args!($($t)*)) };
}

#[derive(Debug)]
pub struct Aborted {
    pub answer: String,
}

impl Display for Aborted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.answer.is_empty() {
            write!(f, "you pressed Enter without typing yes")
        } else {
            write!(f, "you typed {:?}, not yes", self.answer)
        }
    }
}

impl std::error::Error for Aborted {}

fn indented(text: &str, by: &str) -> String {
    text.lines().collect::<Vec<_>>().join(&format!("\n{by}"))
}

pub fn report(e: &anyhow::Error) -> String {
    render(e, color(Stream::Err))
}

fn render(e: &anyhow::Error, on: bool) -> String {
    if let Some(a) = e.chain().find_map(|c| c.downcast_ref::<Aborted>()) {
        return format!(
            "{} {a}.\n  Nothing was done after the question. To go on, run the command again and type {} in full.",
            Painted::new(on, YELLOW, "Stopped:"),
            Painted::new(on, BOLD, "yes")
        );
    }
    let mut chain = e.chain();
    let mut out = format!(
        "{} {}",
        Painted::new(on, RED, "Error:"),
        Painted::new(
            on,
            BOLD,
            indented(
                &chain.next().map(|c| c.to_string()).unwrap_or_default(),
                "       "
            )
        )
    );
    for cause in chain {
        out.push_str(&format!(
            "\n  {} {}",
            Painted::new(on, DIM, "because:"),
            indented(&cause.to_string(), "           ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    fn render_plain(e: &anyhow::Error) -> String {
        render(e, false)
    }

    fn env<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |k| {
            pairs
                .iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn color_follows_the_terminal_and_the_usual_variables() {
        assert!(wanted(env(&[("TERM", "xterm")]), true));
        assert!(!wanted(env(&[]), false));
        assert!(!wanted(env(&[("NO_COLOR", "1")]), true));
        assert!(!wanted(env(&[("TERM", "dumb")]), true));
        assert!(wanted(env(&[("CLICOLOR_FORCE", "1")]), false));
        assert!(!wanted(
            env(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")]),
            false
        ));
    }

    #[test]
    fn each_cause_gets_its_own_line() {
        let e = Err::<(), _>(anyhow::anyhow!("nixos-generate-config failed: no /mnt"))
            .context("generate the hardware config")
            .unwrap_err();
        let r = render_plain(&e);
        assert!(r.starts_with("Error: generate the hardware config"), "{r}");
        assert!(
            r.contains("\n  because: nixos-generate-config failed: no /mnt"),
            "{r}"
        );
    }

    #[test]
    fn an_empty_answer_is_a_stop_not_an_error() {
        let e: anyhow::Error = Aborted {
            answer: String::new(),
        }
        .into();
        let r = render_plain(&e.context("restore"));
        assert!(
            r.starts_with("Stopped: you pressed Enter without typing yes."),
            "{r}"
        );
        assert!(!r.contains("--yes"), "{r}");
        let r = render_plain(&Aborted { answer: "y".into() }.into());
        assert!(r.contains("you typed \"y\", not yes"), "{r}");
    }
}
