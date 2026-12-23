//! What a print that failed says: the step that failed, the cause where it is a known one, and what to try next.

use crate::EngineError;

/// How many characters of a system's text a message has at most.
const LONGEST: usize = 1000;

/// `text`, which another program gave, on one line: without control characters and those that turn the reading direction, and
/// cut when it is very long.
fn one_line(text: &str) -> String {
    let turns = |c: char| matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let mut start: String = text.chars().take(LONGEST).filter(|c| !turns(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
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
    /// Handing the job to the system's print queue.
    Sending,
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

/// The first that matches counts.
#[cfg(not(target_arch = "wasm32"))]
const CAUSES: [Cause; 4] = [
    Cause {
        says: &["does not exist", "unknown destination", "no such printer"],
        named: "The printer {name} is no longer available.",
        default: "The default printer is no longer available.",
        next: "Choose another printer and print again.",
    },
    Cause {
        says: &["unable to connect", "connection refused", "server is not responding"],
        named: "The print service can't be reached.",
        default: "The print service can't be reached.",
        next: "Check that it is running or that the network is up, then print again.",
    },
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

/// The message for a failure of `stage` on `printer` (`None`: the system's default one) that the system or the export
/// reported as `raw`. The text of a print system comes last, in its own words.
#[cfg(not(target_arch = "wasm32"))]
pub fn describe_failure(stage: PrintStage, printer: Option<&str>, raw: &str) -> String {
    let raw = one_line(raw);
    let shown = printer.filter(|name| !name.trim().is_empty()).map(one_line);
    let of = |named: &str, default: &str| shown.as_ref().map_or_else(|| default.to_owned(), |name| named.replace("{name}", name));
    let lead = match stage {
        PrintStage::Preparing => return unprepared(&raw),
        PrintStage::Grey => return format!("The pages could not be converted to grey: {raw}"),
        PrintStage::DriverSettings => of("The settings of the printer {name} could not be opened.", "The printer's settings could not be opened."),
        PrintStage::Sending => {
            let said = raw.to_lowercase();
            match CAUSES.iter().find(|cause| cause.says.iter().any(|words| said.contains(words))) {
                Some(cause) => format!("{} {}", of(cause.named, cause.default), cause.next),
                None => of("The printer {name} did not accept the job.", "The default printer did not accept the job."),
            }
        }
    };
    lead + &details(&raw)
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

/// The error of a print whose job for `printer` (`None`: the system's default one) the queue refused with `error` after it took
/// `sent` of the print's `total` jobs.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sending(error: &craft_print::Error, printer: Option<&str>, sent: usize, total: usize) -> EngineError {
    let raw = error.to_string();
    EngineError::Other(if sent == 0 {
        describe_failure(PrintStage::Sending, printer, &raw)
    } else {
        let taken = "jobs were accepted before the error. Check the queue before printing again, to avoid duplicates.";
        format!("{sent} of {total} {taken}{}", details(&one_line(&raw)))
    })
}
