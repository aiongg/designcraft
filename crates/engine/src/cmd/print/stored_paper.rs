//! The paper that a print preset keeps with its printer, where a job can't have it.

use serde_json::Value;

use crate::cmd::str_param;

/// Takes a paper key (`media`) out of the parameters `p` of a job when only stored settings gave it and the job can't have it: the
/// system has no CUPS queues, or no printer is chosen. With `ask` the printer is asked too whether it has the paper. Returns
/// what to tell of it. A paper that the call `given` names stays in `p`, to be refused.
pub(crate) fn settle(given: &Value, p: &mut Value, backend: Option<craft_print::Backend>, ask: bool) -> Option<String> {
    if given.get("media").is_some_and(|media| !media.is_null()) {
        return None;
    }
    let text = |key: &str| str_param(p, key).filter(|name| !name.trim().is_empty()).map(str::to_owned);
    let (media, printer) = (text("media")?, text("printer"));
    let why = match (&printer, backend) {
        (None, _) => "no printer is chosen".to_owned(),
        (Some(printer), Some(craft_print::Backend::Cups)) if ask && lacks(printer, &media) => format!("the printer {printer} doesn't offer it"),
        (Some(_), Some(craft_print::Backend::Cups)) => return None,
        (Some(_), _) => "printers on this system take no paper by its key".to_owned(),
    };
    p.as_object_mut()?.remove("media");
    Some(format!("the stored paper {media} is left out: {why}"))
}

/// Whether the queue `printer` is there and doesn't have the paper `media`.
#[cfg(unix)]
fn lacks(printer: &str, media: &str) -> bool {
    !super::run::offers(printer, media) && super::run::queue_names().is_some_and(|queues| super::run::is_queue(printer, &queues))
}

#[cfg(not(unix))]
fn lacks(_: &str, _: &str) -> bool {
    false
}
