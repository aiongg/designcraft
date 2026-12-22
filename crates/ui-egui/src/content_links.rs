//! Linked content (Edit › Place and Link, the Content Placer) as the window shows it: the rows of the active document's
//! links for the Links panel, the canvas badges, menus and dialogs.
//!
//! An open parent is compared at once, from the documents alone. The file of a closed one, and that of a placed page, is
//! asked on a thread of its own: a share that doesn't answer keeps that thread waiting, never the window, and the row says
//! that it is being checked until the first answer.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use web_time::Instant;

use crate::DesignApp;
use crate::list_select::DocKey;

pub(crate) mod commands;
pub(crate) mod notice;
#[cfg(not(target_arch = "wasm32"))]
mod reader;
#[cfg(test)]
mod tests;
pub(crate) mod update;

/// Rows a list is made from, kept as one allocation while they stay the same.
pub(crate) type Rows = Arc<Vec<Value>>;

/// Working the rows out may take this long at every edit; when it takes longer it waits between edits, and what was up to
/// date is being checked meanwhile.
const QUICK: Duration = Duration::from_millis(8);

/// The state of everything the rows are made from: the active document, every open document (a parent can be in any) and
/// what the reader found.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Of {
    active: DocKey,
    /// The uid, revision and epoch of each document.
    docs: Vec<(u64, u64, u64)>,
    found: u64,
}

struct Kept {
    of: Of,
    rows: Rows,
    /// What shows in place of `rows` while they are of an earlier state than the documents ([`unsure`]).
    waiting: Option<Rows>,
    made: Instant,
    took: Duration,
}

/// The rows of links to files, placed pages and linked content together.
struct Joined {
    files: Rows,
    content: Rows,
    found: u64,
    /// The document's allocation: the rows of its placed pages are of that state.
    document: usize,
    all: Rows,
}

#[derive(Default)]
pub(crate) struct State {
    kept: Option<Kept>,
    joined: Option<Joined>,
    /// How often the reader found something new.
    found: u64,
    #[cfg(not(target_arch = "wasm32"))]
    reader: reader::Reader,
}

/// How long to wait before the rows are worked out again when that took `took`.
fn rest(took: Duration) -> Duration {
    if took <= QUICK { Duration::ZERO } else { took * 4 }
}

fn now_of(app: &DesignApp) -> Option<Of> {
    let active = app.session.active().map(|st| (st.uid, st.identity_epoch))?;
    let docs = app.session.documents().iter().map(|st| (st.uid, st.revision, st.identity_epoch)).collect();
    Some(Of { active, docs, found: app.content_links.found })
}

/// `rows` of an earlier state: an edit since may have changed what a link follows, so none says that it is up to date.
fn unsure(rows: &Rows) -> Rows {
    if rows.iter().all(|row| row["status"] != "ok") {
        return Arc::clone(rows);
    }
    let mut rows = Vec::clone(rows);
    for row in rows.iter_mut().filter(|row| row["status"] == "ok") {
        row["status"] = json!("checking");
        row["statusText"] = json!("Checking…");
    }
    Arc::new(rows)
}

/// The rows of the active document's linked content, as `content.links` gives them. A `measuring` run starts nothing.
pub(crate) fn rows(app: &mut DesignApp, ctx: &egui::Context, measuring: bool) -> Rows {
    #[cfg(not(target_arch = "wasm32"))]
    if !measuring {
        reader::look(app, ctx);
    }
    let Some(of) = now_of(app) else { return Rows::default() };
    if let Some(kept) = app.content_links.kept.as_mut().filter(|kept| kept.of.active == of.active) {
        if kept.of == of {
            kept.waiting = None;
            return Arc::clone(&kept.rows);
        }
        let left = rest(kept.took).saturating_sub(kept.made.elapsed());
        if left > Duration::ZERO {
            if !measuring {
                ctx.request_repaint_after(left);
            }
            return Arc::clone(kept.waiting.get_or_insert_with(|| unsure(&kept.rows)));
        }
    }
    let made = Instant::now();
    let fresh = work_out(app);
    let rows = match app.content_links.kept.take() {
        Some(kept) if *kept.rows == fresh => kept.rows,
        _ => Arc::new(fresh),
    };
    app.content_links.kept = Some(Kept { of, rows: Arc::clone(&rows), waiting: None, made, took: made.elapsed() });
    rows
}

#[cfg(not(target_arch = "wasm32"))]
fn work_out(app: &mut DesignApp) -> Vec<Value> {
    app.session.content_link_rows()
}

/// A browser has no files to wait for: a closed parent is missing at once.
#[cfg(target_arch = "wasm32")]
fn work_out(app: &mut DesignApp) -> Vec<Value> {
    let listed = app.session.execute("content.links", &json!({}));
    listed.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()
}

/// The rows last shown for the active document, for a caller that must not do more than look: menus, `ui.inspect`.
pub(crate) fn known(app: &DesignApp) -> Rows {
    let active = app.session.active().map(|st| (st.uid, st.identity_epoch));
    app.content_links
        .kept
        .as_ref()
        .filter(|kept| Some(kept.of.active) == active)
        .map(|kept| Arc::clone(kept.waiting.as_ref().unwrap_or(&kept.rows)))
        .unwrap_or_default()
}

/// `files`, the rows of the links to files, with those of the placed pages and of the linked content after them. The same
/// allocation comes back while nothing has changed.
pub(crate) fn with_content(app: &mut DesignApp, ctx: &egui::Context, files: Rows, measuring: bool) -> Rows {
    let content = rows(app, ctx, measuring);
    let Some(document) = app.session.active().map(|st| Arc::as_ptr(&st.doc) as usize) else { return files };
    let found = app.content_links.found;
    if let Some(joined) = &app.content_links.joined
        && Arc::ptr_eq(&joined.files, &files)
        && Arc::ptr_eq(&joined.content, &content)
        && (joined.found, joined.document) == (found, document)
    {
        return Arc::clone(&joined.all);
    }
    let all = joined_rows(app, &files, &content);
    app.content_links.joined = Some(Joined { files, content, found, document, all: Arc::clone(&all) });
    all
}

/// [`with_content`] for a caller that must not do more than look.
pub(crate) fn known_with_content(app: &DesignApp, files: &Rows) -> Rows {
    joined_rows(app, files, &known(app))
}

fn joined_rows(app: &DesignApp, files: &Rows, content: &Rows) -> Rows {
    let pages = app.session.placed_page_link_rows(files);
    if pages.is_empty() && content.is_empty() {
        return Arc::clone(files);
    }
    Arc::new(files.iter().chain(&pages).chain(content.iter()).cloned().collect())
}

/// The object or story the content row `row` is of. Both take their ids from one counter.
pub(crate) fn id_of(row: &Value) -> Option<u64> {
    row["item"].as_u64().or_else(|| row["story"].as_u64())
}
