//! What a print that failed says: the step that failed, the cause where it is a known one, and what to try next.

#[cfg(not(target_arch = "wasm32"))]
use super::places;
use crate::{EngineError, Session};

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
/// reported as `raw`. The text of a print system comes last, without file paths and network addresses.
#[cfg(not(target_arch = "wasm32"))]
pub fn describe_failure(stage: PrintStage, printer: Option<&str>, raw: &str) -> String {
    let raw = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let printer = printer.filter(|name| !name.trim().is_empty());
    let shown = printer.map(places::printer_name);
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
    lead + &details(printer, &raw)
}

/// The system's own words, to end a message with.
#[cfg(not(target_arch = "wasm32"))]
fn details(printer: Option<&str>, raw: &str) -> String {
    let raw = places::hide(raw, printer, "");
    if raw.is_empty() { raw } else { format!(" Details: {raw}") }
}

/// A job the system's print queue didn't take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrintFailure {
    /// What `file.print` answered.
    pub message: String,
    /// What a user can pass on to whoever helps: the step, the printer, the job's title, how the job was sent and the message.
    /// It has nothing of the pages in it, and no file path or network address that `places` knows.
    pub details: String,
}

impl Session {
    /// Why the last `file.print` couldn't send its job, once; `None` when it didn't get that far or the job went out.
    pub fn take_print_failure(&mut self) -> Option<PrintFailure> {
        self.print_failure.take()
    }
}

fn unprepared(raw: &str) -> String {
    let raw = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    format!("The pages could not be prepared for printing: {raw}")
}

/// The error of a print whose pages can't be made.
pub(super) fn preparing(error: EngineError) -> EngineError {
    let raw = match error {
        EngineError::BadParams { msg, .. } => msg,
        other => other.to_string(),
    };
    EngineError::Other(unprepared(&raw))
}

/// The error of a print whose `job` the queue refused with `error` after it took `sent` of the print's `total` jobs. The
/// session keeps what [`Session::take_print_failure`] gives.
#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sending(s: &mut Session, error: &craft_print::Error, job: &craft_print::Job, sent: usize, total: usize) -> EngineError {
    let printer = job.printer.as_deref().filter(|name| !name.trim().is_empty());
    let raw = error.to_string();
    let message = if sent == 0 {
        describe_failure(PrintStage::Sending, printer, &raw)
    } else {
        let raw = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        let taken = "jobs were accepted before the error. Check the queue before printing again, to avoid duplicates.";
        format!("{sent} of {total} {taken}{}", details(printer, &raw))
    };
    let quoted = |arg: &String| if arg.is_empty() || arg.contains(char::is_whitespace) { format!("\"{arg}\"") } else { arg.clone() };
    let command = craft_print::command_preview(job).unwrap_or_default().iter().map(quoted).collect::<Vec<_>>().join(" ");
    let text = format!(
        "Step: Sending to the printer\nPrinter: {}\nJob: {}\nCommand: {command}\nMessage: {message}",
        printer.unwrap_or("System default"),
        job.title
    );
    s.print_failure = Some(PrintFailure { message: message.clone(), details: places::hide(&text, printer, &job.title) });
    EngineError::Other(message)
}
