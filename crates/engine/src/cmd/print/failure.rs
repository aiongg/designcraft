//! What a print that failed says: the step that failed, the cause where it is a known one, and what to try next.

#[cfg(not(target_arch = "wasm32"))]
use craft_print::submission::{Failure, NativeStatus};

use crate::EngineError;

/// How many characters of a system's text a message has at most.
const LONGEST: usize = 1000;

/// `text`, which another program gave, on one line: without control characters, the colour and cursor sequences of a terminal
/// and what turns the reading direction, and cut when it is very long.
fn one_line(text: &str) -> String {
    let turns = |c: char| matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let mut start = String::new();
    let mut chars = text.chars().take(LONGEST).peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.next_if_eq(&'[').is_some() {
            while chars.next_if(|c| (' '..='?').contains(c)).is_some() {}
            chars.next_if(|c| ('@'..='~').contains(c));
        } else if c.is_control() {
            start.push(' ');
        } else if !turns(c) {
            start.push(c);
        }
    }
    if text.chars().nth(LONGEST).is_some() {
        start.push('\u{2026}');
    }
    start.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The step of a print that failed.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintStage {
    /// Making the PDF.
    Preparing,
    /// Making its pages grey.
    Grey,
    /// Showing the printer driver's own dialog.
    DriverSettings,
}

/// A failure a print system reports in words this module knows.
#[cfg(not(target_arch = "wasm32"))]
struct Cause {
    /// Any of these in the system's text, in lower case.
    says: &'static [&'static str],
    /// The message about the printer `{name}`.
    named: &'static str,
    /// The message about the system's default printer.
    default: &'static str,
    next: &'static str,
}

/// Said of an option or a file too, so it counts only after one of [`PRINTER_WORDS`].
#[cfg(not(target_arch = "wasm32"))]
const MISSING: &str = "does not exist";
#[cfg(not(target_arch = "wasm32"))]
const PRINTER_WORDS: [&str; 4] = ["printer", "class", "destination", "queue"];

#[cfg(not(target_arch = "wasm32"))]
const GONE: Cause = Cause {
    says: &[MISSING, "unknown destination", "no such printer"],
    named: "The printer {name} is no longer available.",
    default: "The default printer is no longer available.",
    next: "Choose another printer and print again.",
};

/// The connection may also be lost after the queue has the job.
#[cfg(not(target_arch = "wasm32"))]
const NO_SERVICE: Cause = Cause {
    says: &["unable to connect", "connection refused", "server is not responding"],
    named: "The print service can't be reached.",
    default: "The print service can't be reached.",
    next: "Check that it is running or that the network is up, and look in the printer's queue before printing again.",
};

/// The first that matches counts.
#[cfg(not(target_arch = "wasm32"))]
static CAUSES: [Cause; 4] = [
    GONE,
    NO_SERVICE,
    Cause {
        says: &["not accepting", "rejecting jobs"],
        named: "The queue {name} is not accepting jobs.",
        default: "The default printer's queue is not accepting jobs.",
        next: "Ask whoever manages it to enable the queue, or choose another printer.",
    },
    Cause {
        says: &["forbidden", "not authorized", "authentication required"],
        named: "You are not allowed to print to {name}.",
        default: "You are not allowed to print to the default printer.",
        next: "Choose another printer or ask for access.",
    },
];

#[cfg(not(target_arch = "wasm32"))]
impl Cause {
    /// The one the system's text `raw`, on one line, gives for a job for `printer`. The printer's name doesn't count as part of
    /// the text, nor does any other name that has one of the words in it.
    fn of(raw: &str, printer: Option<&str>) -> Option<&'static Self> {
        let said = raw.to_lowercase();
        let said = match shown_name(printer) {
            Some(name) => without_name(&said, &name.to_lowercase()),
            None => said,
        };
        let says = |words: &str| words_at(&said, words).any(|at| words != MISSING || ends_with_a_printer(&said[..at]));
        CAUSES.iter().find(|cause| cause.says.iter().any(|&words| says(words)))
    }

    fn text(&self, printer: Option<&str>) -> String {
        format!("{} {}", about(printer, self.named, self.default), self.next)
    }
}

/// Where `words` stand in `text`, not as a part of a longer word or name.
#[cfg(not(target_arch = "wasm32"))]
fn words_at<'a>(text: &'a str, words: &'a str) -> impl Iterator<Item = usize> + 'a {
    let in_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-');
    text.match_indices(words)
        .filter(move |(at, _)| !text[..*at].ends_with(in_name) && !text[at + words.len()..].starts_with(in_name))
        .map(|(at, _)| at)
}

/// `text` with a mark in place of each `name`.
#[cfg(not(target_arch = "wasm32"))]
fn without_name(text: &str, name: &str) -> String {
    let (mut out, mut from) = (String::with_capacity(text.len()), 0);
    for at in words_at(text, name) {
        out.push_str(&text[from..at]);
        out.push('?');
        from = at + name.len();
    }
    out + &text[from..]
}

/// Whether `text` ends with one of [`PRINTER_WORDS`], or with one and a name.
#[cfg(not(target_arch = "wasm32"))]
fn ends_with_a_printer(text: &str) -> bool {
    text.split_whitespace().rev().take(2).any(|word| PRINTER_WORDS.contains(&word.trim_matches(|c: char| !c.is_alphanumeric())))
}

/// `printer` as a message shows it; `None` for the system's default one.
#[cfg(not(target_arch = "wasm32"))]
fn shown_name(printer: Option<&str>) -> Option<String> {
    printer.map(one_line).filter(|name| !name.is_empty())
}

/// `named` with the name of `printer`, or `default` for the system's default one.
#[cfg(not(target_arch = "wasm32"))]
fn about(printer: Option<&str>, named: &str, default: &str) -> String {
    shown_name(printer).map_or_else(|| default.to_owned(), |name| named.replace("{name}", &name))
}

/// The refusal of a job for `printer`, which is none of the system's queues.
#[cfg(unix)]
pub(super) fn gone(printer: &str) -> EngineError {
    EngineError::Other(GONE.text(Some(printer)))
}

/// The refusal of a job while the print service doesn't answer.
#[cfg(unix)]
pub(super) fn no_service() -> EngineError {
    EngineError::Other(NO_SERVICE.text(None))
}

/// The message for a failure of `stage` on `printer` (`None`: the system's default one) that the system or the export
/// reported as `raw`. The text of a print system comes last, in its own words.
#[cfg(not(target_arch = "wasm32"))]
pub fn describe_failure(stage: PrintStage, printer: Option<&str>, raw: &str) -> String {
    let raw = one_line(raw);
    match stage {
        PrintStage::Preparing => unprepared(&raw),
        PrintStage::Grey => format!("The pages could not be converted to grey: {raw}"),
        PrintStage::DriverSettings => {
            about(printer, "The settings of the printer {name} could not be opened.", "The printer's settings could not be opened.") + &details(&raw)
        }
    }
}

/// The system's own words `raw`, to end a message with.
#[cfg(not(target_arch = "wasm32"))]
fn details(raw: &str) -> String {
    if raw.is_empty() { String::new() } else { format!(" Details: {raw}") }
}

fn unprepared(raw: &str) -> String {
    format!("The pages could not be prepared for printing: {}", one_line(raw))
}

/// The error of a print whose pages can't be made.
pub(super) fn preparing(error: EngineError) -> EngineError {
    let raw = match error {
        EngineError::BadParams { msg, .. } => msg,
        other => other.to_string(),
    };
    EngineError::Other(unprepared(&raw))
}

/// The error of a print whose job for `printer` (`None`: the system's default one) ended with `failure` after the queue took
/// `sent` of the print's `total` jobs. It tells to print again only when the job can't be in the queue.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn sending(failure: &Failure, printer: Option<&str>, sent: usize, total: usize) -> EngineError {
    let (message, status, open, receipt) = match failure {
        Failure::NotSubmitted { message, status } => (message, status, false, None),
        Failure::OutcomeUnknown { message, status, receipt } => (message, status, true, receipt.as_ref()),
    };
    let mut raw = one_line(message);
    let lead = if sent > 0 {
        format!("{sent} of {total} jobs were accepted before the error. Check the queue before printing again, to avoid duplicates.")
    } else if let Some(receipt) = receipt {
        let took = about(printer, "The printer {name} took the job", "The default printer took the job");
        let id = receipt.job_id.as_ref().map(|id| format!(" ({})", one_line(&id.to_string()))).unwrap_or_default();
        format!("{took}{id}, but an error followed. Check the printer's queue before printing again, to avoid a duplicate.")
    } else if let Some(cause) = Cause::of(&raw, printer) {
        cause.text(printer)
    } else if open {
        let lead = about(printer, "The printer {name} did not confirm the job, which may still print.", "The default printer did not confirm the job, which may still print.");
        format!("{lead} Check the printer's queue before printing again.")
    } else {
        about(printer, "The printer {name} did not accept the job.", "The default printer did not accept the job.")
    };
    // The exit code of `lp` only says that it failed.
    if let Some(status) = status.filter(|status| !matches!(status, NativeStatus::ProcessExit(_))) {
        raw = format!("{raw} ({status})");
    }
    EngineError::Other(lead + &details(raw.trim_start()))
}
