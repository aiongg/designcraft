//! Reading what the Package dialog lists, on a thread of its own: every linked file and, for a book, every document is
//! looked through. The dialog is there at once, says how far that is, and can be left or closed, which stops it.
//!
//! The dialog holds the number of the reading it waits for ([`READING`]), so a result only ever goes to the dialog that
//! asked for it last.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use designcraft_engine::cmd::{LinkListChecks, PackageProgress};
use serde_json::{Value, json};

use super::lists::{INVENTORY, READING, arrived, inventory_params};
use super::{ID, same_target, tr};
use crate::DesignApp;
use crate::dialogs::Dialog;

type Found = (Result<Value, String>, LinkListChecks);

/// A reading going on. Dropping it stops it at its next file.
pub(super) struct Reading {
    number: u64,
    progress: Arc<PackageProgress>,
    found: Receiver<Found>,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.progress.cancel();
    }
}

/// Starts to read what dialog `d` lists. What it lists stays until then. Tests and `DESIGNCRAFT_SYNC_RENDER` read here
/// and now.
pub(super) fn read(app: &mut DesignApp, d: &mut Dialog) -> Result<(), String> {
    // The one before would be of what the dialog showed then.
    app.package.reading = None;
    d.fields.remove(READING);
    same_target(app, d)?;
    let job = app.session.prepare_inventory(&inventory_params(d)).map_err(|e| e.to_string())?;
    let job = job.knowing(std::mem::take(&mut app.package.checks));
    let progress = Arc::new(PackageProgress::default());
    let (tx, found) = channel();
    let background = crate::preflight_worker::background();
    #[cfg(test)]
    let gate = app.package.read_gate.take();
    #[cfg(test)]
    let background = background || gate.is_some();
    let (ctx, shared) = (app.egui_ctx.clone(), Arc::clone(&progress));
    let work = move || {
        #[cfg(test)]
        if let Some(gate) = gate {
            let _ = gate.recv();
        }
        let read = catch_unwind(AssertUnwindSafe(|| job.run(&shared)));
        let read = match read {
            Ok((found, checks)) => (found.map_err(|e| e.to_string()), checks),
            Err(panic) => (Err(designcraft_engine::guard::panic_message(panic.as_ref())), LinkListChecks::default()),
        };
        let _ = tx.send(read);
        if let Some(ctx) = ctx {
            ctx.request_repaint();
        }
    };
    if !background {
        work();
        let (read, checks) = found.recv().map_err(|e| e.to_string())?;
        app.package.checks = checks;
        arrived(app, d, read?);
        return Ok(());
    }
    std::thread::Builder::new().name("designcraft-package-inventory".into()).spawn(work).map_err(|e| e.to_string())?;
    app.package.readings += 1;
    let number = app.package.readings;
    d.fields.insert(READING.into(), json!(number));
    app.package.reading = Some(Reading { number, progress, found });
    Ok(())
}

/// Takes the lists once they are read. A reading whose dialog is gone is stopped.
pub(super) fn poll(app: &mut DesignApp) {
    let waits = app.ui.dialog.as_ref().filter(|d| d.id == ID).and_then(|d| d.fields.get(READING)).and_then(Value::as_u64);
    let Some(waits) = waits else {
        app.package.reading = None;
        return;
    };
    let Some(mut d) = app.ui.dialog.take() else { return };
    let ended = match app.package.reading.as_ref().filter(|reading| reading.number == waits) {
        // The dialog was left while it read, and is back.
        None => Some(read(app, &mut d)),
        Some(reading) => match reading.found.try_recv() {
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(tr(app, "The lists could not be read"))),
            Ok((found, checks)) => {
                app.package.checks = checks;
                Some(found.and_then(|found| same_target(app, &d).map(|()| arrived(app, &mut d, found))))
            }
        },
    };
    let failed = match ended {
        None => {
            if let Some(ctx) = &app.egui_ctx {
                ctx.request_repaint_after(super::job::REFRESH);
            }
            None
        }
        Some(ended) => {
            // Unless it was only started again.
            if d.fields.get(READING).and_then(Value::as_u64) == Some(waits) {
                d.fields.remove(READING);
                app.package.reading = None;
            }
            ended.err()
        }
    };
    if let Some(why) = failed {
        d.fields.insert("status".into(), json!(why));
        d.announce_status = true;
    } else if d.fields.contains_key(INVENTORY) && !d.fields.contains_key(READING) {
        announce(app);
    }
    app.ui.dialog = Some(d);
}

fn announce(app: &DesignApp) {
    use craft_ui_widgets::contract::Politeness;
    if let Some(ctx) = &app.egui_ctx {
        craft_ui_widgets::contract::announce(ctx, tr(app, "The lists are up to date").as_str(), Politeness::Polite);
    }
}

/// What the reading dialog `d` waits for is doing, in words.
pub(super) fn words(app: &DesignApp, d: &Dialog) -> Option<String> {
    let waits = d.fields.get(READING).and_then(Value::as_u64)?;
    let reading = app.package.reading.as_ref().filter(|reading| reading.number == waits);
    let words = tr(app, "Looking through the document");
    let document = reading.and_then(|reading| reading.progress.at().0);
    Some(document.map_or_else(|| words.clone(), |name| format!("{name}: {words}")) + "…")
}
