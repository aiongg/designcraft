use super::{DesignApp, FIELD_H, Tokens, Value, block, divider, json, sel_info, sub, units};
use crate::app::file_dialogs::Bound;
use crate::app::import_queue::Source;

mod clip;
pub(crate) mod columns;
mod eps;
mod footer;
mod info;
mod inspect;
pub(crate) mod menu;
mod navigate;
mod pass;
mod rows;
mod state;
mod table;
#[cfg(test)]
mod tests;
pub(crate) use clip::copy_info;
pub(crate) use info::lead_link;
pub(crate) use rows::PARTS as LINK_PARTS;
pub(crate) use inspect::report;
pub(crate) use state::{show_link, show_placement};
pub use state::{LinkKey, LinksViews, RowSize};

/// Links: status (missing / modified / embedded), page and effective resolution of every placed
/// graphic and linked text file, and what can be done with the selected ones.
pub fn links_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
    let measuring = pass::measuring(ui);
    // The installed runtime owns Escape and exposes it as an untaken window Cancel, so
    // egui's raw key_pressed no longer sees it. Give only our existing confirmation that
    // real event; never invent a key, bypass a popup, or confirm/replace the story here.
    if !measuring && app.ui.dialog.as_ref().is_some_and(|d| d.id == "updateLink") && !egui::Popup::is_any_open(ui.ctx()) {
        use craft_ui_widgets::runtime::keys::{Intent, with_window_intents};
        if with_window_intents(ui.ctx(), crate::i18n::is_rtl(&app.ui.language), |keys| keys.take(Intent::Cancel)) {
            crate::dialogs::cancel(app);
        }
    }
    // The panel scrolls itself, so its height is known here: inside a scrolling body no height bounds it.
    let room = info::panel_room(ui);
    let pass = pass::Pass::of(app, ui, room, measuring);
    // The body can run several times in a pass, to measure it and then to show it, so it only reads the app.
    let shared: &DesignApp = app;
    use craft_ui_widgets::contract::{Props as _, ShowContainer as _};
    let mut shown = craft_ui_widgets::layout_components::Stack::new()
        .id_salt("links_panel_body")
        .fill_width()
        .scroll(craft_ui_widgets::contract::Scroll::vertical())
        .show(ui, |ui, _| table::links_body(shared, &pass, ui, room));
    // `settle` answers only when a run showed the body, and that run's outcome is the one `inner` holds.
    let ran = shown.settle(|_, _| ()).is_some();
    if ran && let Some(outcome) = shown.inner {
        pass.finish(app, ui.ctx(), outcome);
    }
}

/// The placed graphics and linked text files the Links panel lists, and whether their statuses could not be checked;
/// `None` without a document. A `measuring` run gets what is known so far.
///
/// Whether a linked file is still there and unchanged is asked of the file system, and a network path may take an
/// operating-system timeout to answer: the links are listed from the document, and their statuses come from a check on
/// a background worker.
#[cfg(not(target_arch = "wasm32"))]
fn link_rows(app: &mut DesignApp, ui: &egui::Ui, measuring: bool) -> Option<(std::sync::Arc<Vec<Value>>, bool)> {
    let details = info::details_wanted(app);
    let st = app.session.active()?;
    let doc = std::sync::Arc::clone(&st.doc);
    let snapshot = crate::links_worker::Snapshot {
        key: crate::links_worker::Key::new(st.uid, &doc, st.path.as_deref()),
        doc: std::sync::Arc::clone(&doc),
        cache: std::sync::Arc::clone(&app.session.cache),
        document: st.path.as_ref().map(std::path::PathBuf::from),
        details,
    };
    let known = if measuring { app.links_worker.peek(&snapshot) } else { app.links_worker.rows(ui.ctx(), snapshot) };
    // A file the check read and found unchanged isn't read again, in this session or the next.
    if !known.verified.is_empty() {
        designcraft_engine::cmd::remember_link_files(&mut app.session, &doc, &known.verified);
    }
    Some((known.values, known.unavailable))
}

/// [`link_rows`] in the browser, which has no file system to wait for: the list is made again at most twice a second.
#[cfg(target_arch = "wasm32")]
fn link_rows(app: &mut DesignApp, ui: &egui::Ui, measuring: bool) -> Option<(std::sync::Arc<Vec<Value>>, bool)> {
    use std::sync::Arc;
    /// When the rows were listed, for which state of which document, and the rows.
    type Listed = (f64, (u64, u64, u64, bool), Arc<Vec<Value>>);
    let details = info::details_wanted(app);
    let st = app.session.active()?;
    let of = (st.uid, st.identity_epoch, st.revision, details);
    let memory = egui::Id::unique("links_panel");
    let now = ui.input(|i| i.time);
    let last: Option<Listed> = ui.data(|d| d.get_temp(memory));
    if let Some((at, listed_of, rows)) = &last
        && *listed_of == of
        && (measuring || now - at < 0.5)
    {
        return Some((Arc::clone(rows), false));
    }
    if measuring {
        return Some((Arc::new(designcraft_engine::cmd::preview_document_links(&st.doc, &app.session.cache, None)), false));
    }
    let listed = app.session.execute("links.list", &json!({"details": details}));
    let fresh = listed.ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    // What is made from the rows is kept while they are the same allocation.
    let rows = match last {
        Some((_, _, rows)) if *rows == fresh => rows,
        _ => Arc::new(fresh),
    };
    ui.data_mut(|d| d.insert_temp::<Listed>(memory, (now, of, Arc::clone(&rows))));
    Some((rows, false))
}

/// Relink… on the desktop: asks for the new file of graphic `aid` (linked story `aid` when
/// `is_text`), starting where Preferences › File Handling › Default Relink Folder says. With the Links
/// Panel Menu › Search for Missing Links in the Chosen Folder on, a graphic's relink also relinks the
/// other missing graphics found beside the new file (`findOthers`), and the status line says how
/// many.
pub(crate) fn relink_link(app: &mut DesignApp, aid: u64, is_text: bool) {
    if is_text {
        relink_target(app, json!({"story": aid}), None);
    } else {
        relink_target(app, json!({"asset": aid}), Some(aid));
    }
}

/// [`relink_link`] for placement `item` of graphic `asset` alone: its other placements keep their file.
fn relink_placement(app: &mut DesignApp, item: u64, asset: u64) {
    relink_target(app, json!({"item": item}), Some(asset));
}

/// Asks for the new file of `target`, the selector of `links.relink`; `asset` is the graphic it shows, `None` for a
/// linked story. With File › Place Options › Show Import Options on, a graphic's file is asked about first.
fn relink_target(app: &mut DesignApp, mut target: Value, asset: Option<u64>) {
    if asset.is_some() && app.ui.relink_search_folder {
        target["findOthers"] = json!(true);
    }
    let start = app.relink_start_folder(asset);
    let asked = app.ask_open_at("relink", Bound::Document, start, move |app, path| {
        app.remember_relink_pick(&path);
        if asset.is_some() && crate::dialogs::graphic_import::ask_relink(app, &target, &Source::Path(path.clone())) {
            return Ok(Value::Null);
        }
        if let Ok(r) = app.run("links.relink", crate::app::file_dialogs::with_path(&target, "path", path)) {
            crate::dialogs::relink_forms::relink_status(app, &r);
        }
        Ok(Value::Null)
    });
    if let Err(e) = asked {
        app.status_error("Relink", e);
    }
}

/// Relink Parent…: asks where the document is now that holds the parent of the linked object or story `key`. Only that
/// document is taken.
pub(crate) fn relink_parent(app: &mut DesignApp, key: LinkKey) {
    let target = key.selector();
    let asked = app.ask_open("relinkParent", Bound::Document, move |app, path| {
        app.run("content.relinkParent", crate::app::file_dialogs::with_path(&target, "path", path))
            .inspect(|_| app.status_announced(crate::i18n::tr(&app.ui.language, "The parent was relinked")))
    });
    if let Err(e) = asked {
        app.status_error("Relink", e);
    }
}

/// The proxy of a linked graphic as its import options read it, drawn to fit a square of `edge` points. `None` when the
/// graphic has no proxy or it can't be decoded; the answer is kept per proxy so a failed decode isn't retried every frame.
fn proxy_thumb(ctx: &egui::Context, uid: u64, doc: &designcraft_doc::Document, asset: u64, edge: f32) -> Option<egui::TextureHandle> {
    let shown = doc.assets.get(&designcraft_doc::AssetId(asset))?;
    let proxy = shown.proxy.as_ref()?;
    let look = designcraft_render::images::Look::preview(shown);
    let key = egui::Id::NULL.with(("links_thumb", uid, asset, look.key(proxy.data.key()).0, shown.opaque_paper(), edge.to_bits()));
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<egui::TextureHandle>>(key)) {
        return cached;
    }
    let tex = designcraft_render::images::decoded_as(&proxy.data, 0, &look).and_then(|pm| {
        let pm = if shown.opaque_paper() { std::sync::Arc::new(designcraft_render::on_white(&pm)) } else { pm };
        let (w, h) = (pm.width() as usize, pm.height() as usize);
        if w == 0 || h == 0 {
            return None;
        }
        // Nearest-neighbour reduction to the thumbnail's size at twice the density.
        let k = f64::from(2.0 * edge) / w.max(h) as f64;
        let (tw, th) = (((w as f64 * k) as usize).clamp(1, w), ((h as f64 * k) as usize).clamp(1, h));
        let src = pm.data_as_u8_slice();
        let mut px: Vec<u8> = Vec::with_capacity(tw * th * 4);
        for y in 0..th {
            for x in 0..tw {
                let i = ((y * h / th) * w + x * w / tw) * 4;
                let c = src.get(i..i + 4)?;
                px.extend_from_slice(c);
            }
        }
        Some(ctx.load_texture(format!("links-thumb-{asset}"), egui::ColorImage::from_rgba_premultiplied([tw, th], &px), egui::TextureOptions::LINEAR))
    });
    ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
    tex
}

impl DesignApp {
    /// Unembed Link for `target`, `{asset}` or `{assets}`: each graphic is linked to its original file when
    /// that still holds the same bytes, else to a copy written into a folder the user picks.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn unembed_links(&mut self, target: Value) {
        if self.run("links.unembed", target.clone()).is_ok() {
            return;
        }
        let asked = self.ask_folder("Choose a folder for the linked file", Bound::Document, move |app, dir| {
            app.run("links.unembed", crate::app::file_dialogs::with_path(&target, "dir", dir)).inspect_err(|e| app.status_error("Unembed", e))
        });
        if let Err(e) = asked {
            self.status_error("Unembed", e);
        }
    }
}

/// Relink to Folder: asks for the folder holding the moved graphics, starting where a relink of
/// the chosen graphic `asset` would, and looks links up there by name: the missing ones while the Links
/// Panel Menu › Search for Missing Links in the Chosen Folder is on, else every graphic.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn relink_to_folder(app: &mut DesignApp, asset: Option<u64>) -> Result<Value, String> {
    relink_from_folder(app, asset, None)
}

/// Asks for a folder, starting where a relink of graphic `from` would, and relinks to it by name: the graphics
/// `assets`, missing or not, or the document's as [`relink_to_folder`] does.
fn relink_from_folder(app: &mut DesignApp, from: Option<u64>, assets: Option<Vec<u64>>) -> Result<Value, String> {
    let title = crate::i18n::tr(&app.ui.language, "Relink to Folder").to_string();
    let start = app.relink_start_folder(from);
    app.ask_folder_at(&title, Bound::Document, start, move |app, dir| {
        app.remember_relink_pick(&dir);
        let params = match &assets {
            Some(assets) => json!({"dir": dir, "assets": assets, "missingOnly": false}),
            None => json!({"dir": dir, "missingOnly": app.ui.relink_search_folder}),
        };
        if let Ok(v) = app.run("links.relinkFolder", params) {
            crate::dialogs::relink_forms::relink_folder_status(app, &v);
        }
        Ok(Value::Null)
    })
}

/// Update Link from the Links panel or the menu, with the parameters of `links.update` (`{}` for all): asks
/// first when a linked text story edited in the layout would lose those edits, as InDesign's
/// Links panel does. The `links.update` command itself doesn't ask (as in InDesign scripting).
/// Returns the command's result; `None` when it asks, or failed.
pub fn update_links(app: &mut DesignApp, target: Value) -> Option<Value> {
    let edited = edited_linked_stories(app, &target);
    if edited.is_empty() {
        return run_update_links(app, target).ok();
    }
    let question = crate::dialogs::relink_forms::update_question(app, &target, &edited.join(", "));
    crate::dialogs::replace_dialog(app, question);
    None
}

/// The names of the linked text files `links.update target` would read again over edits made
/// in the layout: stories edited here whose files changed too.
pub(crate) fn edited_linked_stories(app: &mut DesignApp, target: &Value) -> Vec<String> {
    // As `links.update` reads them: a null parameter isn't given, and without any it updates everything.
    let given = |key: &str| target.get(key).filter(|value| !value.is_null());
    let several = given("stories").and_then(Value::as_array).into_iter().flatten();
    let stories: Vec<u64> = given("story").into_iter().chain(several).filter_map(Value::as_u64).collect();
    let all = ["asset", "assets", "story", "stories"].into_iter().all(|key| given(key).is_none());
    let wanted = |r: &Value| (all || r["story"].as_u64().is_some_and(|story| stories.contains(&story))) && r["edited"] == true;
    // Which linked stories were edited in the layout is in the document. Only when one was are
    // the files asked whether it changed too: `links.list` asks every linked file, on this
    // thread, and a share that doesn't answer would hold up every other update.
    let any_edited = app.session.active().is_some_and(|st| {
        let document = st.path.as_deref().map(std::path::Path::new);
        designcraft_engine::cmd::preview_document_links(&st.doc, &app.session.cache, document).iter().any(wanted)
    });
    if !any_edited {
        return Vec::new();
    }
    let rows = app.session.execute("links.list", &json!({})).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default();
    rows.iter().filter(|r| wanted(r) && r["status"] == "modified").filter_map(|r| r["name"].as_str().map(str::to_owned)).collect()
}

/// Runs `links.update` with `target`: one call and one undo step for all the graphics and stories it names. Its
/// warnings (a graphic left as it was, say) go to the status bar.
pub(crate) fn run_update_links(app: &mut DesignApp, target: Value) -> Result<Value, String> {
    let r = app.run("links.update", target)?;
    if let Some(warnings) = update_warnings(&r) {
        app.status_announced(warnings);
    }
    Ok(r)
}

/// The warnings of `r`, the result of a `links.update`, as one line; `None` without any. [`run_update_links`] shows them:
/// a caller with something of its own to say afterwards keeps them in the status line.
pub(crate) fn update_warnings(r: &Value) -> Option<String> {
    let warnings: Vec<&str> = r["warnings"].as_array()?.iter().filter_map(Value::as_str).collect();
    (!warnings.is_empty()).then(|| warnings.join("; "))
}

pub fn info_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
    framework::info_panel(app, ui)
}

/// The Info panel's lines: the selection's position, size, fill and stroke, or the document's page, story and item
/// counts (none without a document).
fn info_lines(app: &mut DesignApp) -> Vec<String> {
    let u = units(app);
    match sel_info(app) {
        Some(i) => {
            let f = |v: f64| designcraft_geom::format_measure(v, u);
            vec![
                format!("X: {}   Y: {}", f(i.page_rect.x0), f(i.page_rect.y0)),
                format!("W: {}   H: {}", f(i.page_rect.width()), f(i.page_rect.height())),
                format!("{}: {}   {}: {}", crate::i18n::tr(&app.ui.language, "Fill"), i.fill, crate::i18n::tr(&app.ui.language, "Stroke"), i.stroke),
            ]
        }
        None => app
            .session
            .active()
            .map(|st| {
                format!(
                    "{} · {} · {}",
                    crate::i18n::count_label(&app.ui.language, "pages", st.doc.page_count()),
                    crate::i18n::count_label(&app.ui.language, "stories", st.doc.stories.len()),
                    crate::i18n::count_label(&app.ui.language, "items", st.doc.all_items().len())
                )
            })
            .into_iter()
            .collect(),
    }
}

/// The Info panel's last line: how long the canvas took to render.
fn render_line(app: &DesignApp) -> String {
    format!("{} {:.1} ms", crate::i18n::tr(&app.ui.language, "Render"), app.perf.render_ms)
}

// PREFLIGHT_ADAPTER_BEGIN
/// A result is a navigation target, never a row index or whichever item happens to be selected.
/// Keep the worker's last-known issues visible, but a held press cannot follow a new document
/// incarnation, revision, item, page, kind or message.
fn preflight_issue_button(app: &DesignApp, ui: &mut egui::Ui, issue: &designcraft_engine::cmd::preflight::Issue, page: Option<&str>) -> bool {
    let owner = app.session.active().map(|st| (st.uid, st.identity_epoch, st.revision));
    let id = ui.make_persistent_id(("preflight_issue", owner, issue.severity, issue.kind, &issue.message, issue.item, issue.page));
    let target_exists = app.session.active().is_some_and(|st| {
        issue.item.is_none_or(|id| st.doc.item(designcraft_doc::ItemId(id)).is_some()) && issue.page.is_none_or(|p| p < st.doc.page_count())
    });
    let sign = if issue.severity == "error" { "⛔" } else { "⚠" };
    let text = format!("{sign}  {}", issue.message);
    // Page and item context distinguish identical messages and expose the complete action name.
    let name = match (page, issue.item) {
        (Some(page), Some(item)) => format!("{text} · page {page} · item {item}"),
        (Some(page), None) => format!("{text} · page {page}"),
        (None, Some(item)) => format!("{text} · item {item}"),
        (None, None) => text,
    };
    use craft_behavior::Proposal;
    use craft_theme::ControlSize;
    use craft_ui_widgets::contract::{Props as _, Show as _};
    use craft_ui_widgets::display::{Elide, Shade, Text};
    use craft_ui_widgets::style::{TypeRole, Variant};
    // The row reads as the native one did: the sign at the panel's edge, the whole message wrapped beside it, and the
    // page on a line of its own under the message. The button covers the row and keeps the complete name as its
    // accessible name; its face paints nothing, for the sign and message laid over it (they take no input).
    const PAD_Y: f32 = 2.0;
    let width = ui.available_width();
    let mut mark = Text::new(sign).role(TypeRole::Label).enabled(target_exists);
    let mark_size = mark.measure_in(ui, Proposal::Ideal);
    let indent = mark_size.x + 4.0;
    let room = (width - indent).max(40.0);
    let mut message = Text::new(issue.message.clone()).role(TypeRole::Label).enabled(target_exists);
    let height = message.measure_in(ui, Proposal::Width(room)).y.max(mark_size.y);
    let row = block(ui, height + 2.0 * PAD_Y);
    let clicked = craft_ui_widgets::buttons::Button::new(name)
        .painted("")
        .id(id)
        .enabled(target_exists)
        .size(ControlSize::Sm)
        .variant(Variant::GHOST)
        .show_at(ui, row)
        .clicked();
    mark.show_at(ui, sub(row, 0.0, PAD_Y, mark_size.x, mark_size.y));
    message.show_at(ui, sub(row, indent, PAD_Y, room, height));
    if let Some(page) = page {
        let mut line = Text::new(format!("page {page}")).role(TypeRole::Caption).shade(Shade::Muted).elide(Elide::End);
        let line_h = line.measure_in(ui, Proposal::Ideal).y;
        let at = block(ui, line_h);
        line.show_at(ui, sub(at, indent, 0.0, room, line_h));
    }
    clicked
}
// PREFLIGHT_ADAPTER_END

pub fn preflight_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
    framework::preflight_panel(app, ui)
}

/// The Preflight panel's status: Checking, No errors, or the error and warning counts.
fn preflight_status(app: &DesignApp, checking: bool, issues: &[designcraft_engine::cmd::preflight::Issue], errors: usize) -> String {
    if checking {
        crate::i18n::tr(&app.ui.language, "Checking").to_string()
    } else if issues.is_empty() {
        crate::i18n::tr(&app.ui.language, "No errors").to_string()
    } else {
        format!(
            "{}, {}",
            crate::i18n::count_label(&app.ui.language, "errors", errors),
            crate::i18n::count_label(&app.ui.language, "warnings", issues.len() - errors)
        )
    }
}

/// The colour of the Preflight status dot: dim while checking, green without errors, red with them.
fn preflight_dot(t: &Tokens, checking: bool, errors: usize) -> egui::Color32 {
    if checking {
        t.text_dim
    } else if errors == 0 {
        t.good
    } else {
        t.bad
    }
}

/// Goes to a Preflight issue: selects its item and shows its page.
fn preflight_go_to(app: &mut DesignApp, issue: &designcraft_engine::cmd::preflight::Issue) {
    if let Some(id) = issue.item {
        let _ = app.run("selection.set", json!({"ids": [id]}));
    }
    if let Some(p) = issue.page {
        crate::canvas::go_to_page(app, p);
    }
}

/// The Info and Preflight panels on the craft UI framework: every control and label is a framework component.
mod framework {
    use super::{
        DesignApp, FIELD_H, Tokens, block, divider, info_lines, preflight_dot, preflight_go_to, preflight_issue_button, preflight_status,
        render_line, sub,
    };
    use craft_ui_widgets::contract::Show as _;
    use craft_ui_widgets::display::{Shade, Text};

    pub(super) fn info_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
        for line in info_lines(app) {
            Text::new(line).show(ui);
        }
        Text::new(render_line(app)).shade(Shade::Muted).show(ui);
    }

    pub(super) fn preflight_panel(app: &mut DesignApp, ui: &mut egui::Ui) {
        let found = crate::preflight_worker::issues(app, ui.ctx());
        // The active document's first check hasn't ended.
        let checking = found.is_none() && app.session.active().is_some();
        let issues = found.unwrap_or_default();
        let errors = issues.iter().filter(|i| i.severity == "error").count();
        let b = block(ui, FIELD_H);
        // The status dot is drawing only; the status text after it is what is read out.
        let t = Tokens::get(ui.ctx());
        ui.painter().circle_filled(sub(b, 0.0, 6.0, 10.0, 10.0).center(), 4.5, preflight_dot(&t, checking, errors));
        Text::new(preflight_status(app, checking, &issues, errors)).show_at(ui, sub(b, 16.0, 0.0, (b.width() - 16.0).max(40.0), FIELD_H));
        divider(ui);
        for i in issues.iter() {
            let page = i.page.filter(|_| app.session.active().is_some()).map(|p| app.session.page_label(p));
            // The row shows the issue's page on its own line, under the message.
            if preflight_issue_button(app, ui, i, page.as_deref()) {
                preflight_go_to(app, i);
            }
        }
    }
}

// PREFLIGHT_TESTS_BEGIN
#[cfg(test)]
mod ui_preflight_navigation_tests {
    use super::*;
    use designcraft_doc::{Document, ItemId, Selection};
    use designcraft_engine::cmd::preflight::Issue;
    use egui::{Event, Key, Modifiers, PointerButton, vec2};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };
    use std::sync::Arc;

    type History = Vec<(String, Arc<Document>, Selection)>;
    struct QuietDoc {
        uid: u64,
        epoch: u64,
        document: Arc<Document>,
        saved: Arc<Document>,
        undo: History,
        redo: History,
        saved_revision: u64,
        history_limit: usize,
        dirty: bool,
        selection: Selection,
    }

    fn quiet(app: &DesignApp) -> Vec<QuietDoc> {
        let history = |entries: &[designcraft_engine::HistoryEntry]| -> History {
            entries.iter().map(|entry| (entry.label.clone(), entry.doc.clone(), entry.selection.clone())).collect()
        };
        app.session
            .documents()
            .iter()
            .map(|st| QuietDoc {
                uid: st.uid,
                epoch: st.identity_epoch,
                document: Arc::clone(&st.doc),
                saved: Arc::clone(&st.saved_doc),
                undo: history(&st.history.undo),
                redo: history(&st.history.redo),
                saved_revision: st.saved_revision,
                history_limit: st.history.limit,
                dirty: st.is_dirty(),
                selection: st.selection.clone(),
            })
            .collect()
    }

    fn assert_quiet(app: &DesignApp, before: &[QuietDoc], navigation_uid: Option<u64>) {
        let now = quiet(app);
        assert_eq!(now.len(), before.len());
        for (now, before) in now.iter().zip(before) {
            assert_eq!(
                (now.uid, now.epoch, now.saved_revision, now.history_limit, now.dirty),
                (before.uid, before.epoch, before.saved_revision, before.history_limit, before.dirty)
            );
            assert!(Arc::ptr_eq(&now.document, &before.document), "navigation preserves each document allocation");
            assert!(Arc::ptr_eq(&now.saved, &before.saved), "navigation preserves each saved allocation");
            assert_eq!(now.document.as_ref(), before.document.as_ref());
            assert_eq!(now.saved.as_ref(), before.saved.as_ref());
            assert_eq!(now.undo, before.undo);
            assert_eq!(now.redo, before.redo);
            if Some(now.uid) != navigation_uid {
                assert_eq!(now.selection, before.selection, "another document is not a navigation target");
            }
        }
    }

    fn fixture() -> (DesignApp, Vec<u64>) {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({"pages": 3, "facingPages": false})).unwrap();
        let mut items = Vec::new();
        for page in 0..3 {
            let spread = app.session.active().unwrap().doc.page_loc(page).unwrap().0;
            let text = if page == 2 { String::new() } else { "Words that do not fit the frame. ".repeat(40) };
            let result = app.run("frame.create", json!({"spread": spread, "rect": [72, 72, 200, 100], "content": "text", "text": text})).unwrap();
            items.push(result["id"].as_u64().unwrap());
        }
        app.run("selection.set", json!({"ids": []})).unwrap();
        app.canvas_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(800.0, 600.0)));
        app.view_mut().unwrap().zoom = 1.0;
        (app, items)
    }

    fn issue(app: &mut DesignApp, ctx: &egui::Context, item: u64, kind: &str) -> Issue {
        // This official test path executes the REAL check_document inline once per state.
        // No injected issues, invented worker result or claim about background-thread completion.
        crate::preflight_worker::issues(app, ctx).unwrap().iter().find(|issue| issue.item == Some(item) && issue.kind == kind).unwrap().clone()
    }

    fn name(app: &DesignApp, issue: &Issue) -> String {
        let text = format!("{}  {}", if issue.severity == "error" { "⛔" } else { "⚠" }, issue.message);
        match (issue.page.map(|p| app.session.page_label(p)), issue.item) {
            (Some(page), Some(item)) => format!("{text} · page {page} · item {item}"),
            (Some(page), None) => format!("{text} · page {page}"),
            (None, Some(item)) => format!("{text} · item {item}"),
            (None, None) => text,
        }
    }

    fn harness(mut app: DesignApp) -> Harness<'static, DesignApp> {
        let ctx = egui::Context::default();
        app.install_framework(&ctx);
        let mut ready = false;
        let mut h = Harness::builder().with_context(ctx).with_size(vec2(640.0, 700.0)).build_ui_state(
            move |ui, app: &mut DesignApp| {
                if !ready {
                    crate::theme::install_fonts(ui.ctx(), &app.ui.language);
                    crate::theme::apply(ui.ctx(), &crate::theme::default_tokens());
                    ready = true;
                    return;
                }
                let _ =
                    craft_ui_widgets::runtime::inspect::record(ui, egui::Id::NULL.with("preflight_issue_test_region"), |ui| preflight_panel(app, ui));
            },
            app,
        );
        h.input_mut().max_texture_side = Some(8192);
        idle(&mut h, 3);
        h
    }

    fn frame(h: &mut Harness<'_, DesignApp>, event: Option<Event>) {
        let mut raw = std::mem::take(h.input_mut());
        if let Some(event) = event {
            raw.events.push(event);
        }
        let ctx = h.ctx.clone();
        h.state_mut().raw_input_hook(&ctx, &mut raw);
        *h.input_mut() = raw;
        h.step();
    }
    fn idle(h: &mut Harness<'_, DesignApp>, count: usize) {
        for _ in 0..count {
            frame(h, None);
        }
    }
    fn pointer(h: &mut Harness<'_, DesignApp>, pos: egui::Pos2, pressed: bool) {
        frame(h, Some(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
    }
    fn click(h: &mut Harness<'_, DesignApp>, label: &str) {
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, label).rect().center();
        frame(h, Some(Event::PointerMoved(pos)));
        pointer(h, pos, true);
        pointer(h, pos, false);
        idle(h, 3);
    }
    fn key_event(h: &mut Harness<'_, DesignApp>, key: Key, pressed: bool) {
        frame(h, Some(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE }));
    }
    fn key(h: &mut Harness<'_, DesignApp>, key: Key) {
        key_event(h, key, true);
        key_event(h, key, false);
        idle(h, 3);
    }
    fn tab_to(h: &mut Harness<'_, DesignApp>, label: &str) {
        let count = h.query_all_by_role(egui::accesskit::Role::Button).count();
        for _ in 0..count + 1 {
            if h.get_by_role_and_label(egui::accesskit::Role::Button, label).is_focused() {
                return;
            }
            key(h, Key::Tab);
        }
        assert!(h.get_by_role_and_label(egui::accesskit::Role::Button, label).is_focused(), "natural Tab reaches the exact real issue row");
    }
    fn sdk_row(h: &Harness<'_, DesignApp>, label: &str) {
        let record = craft_ui_widgets::runtime::inspect::recorded(&h.ctx, egui::Id::NULL.with("preflight_issue_test_region")).unwrap();
        let matches: Vec<_> = record
            .elements
            .iter()
            .filter(|element| element.component == "Button" && element.facts.as_ref().and_then(|facts| facts.name.as_deref()) == Some(label))
            .collect();
        assert_eq!(matches.len(), 1, "the complete actual issue name resolves to one real SDK Button");
        assert!(!matches[0].facts.as_ref().unwrap().disabled);
        assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, label).count(), 1);
    }

    fn assert_navigation(h: &Harness<'_, DesignApp>, item: u64, page: usize, before: &[QuietDoc], journal_len: usize) {
        let app = h.state();
        let st = app.session.active().unwrap();
        assert_eq!(st.selection.items, vec![ItemId(item)]);
        assert_eq!(crate::canvas::current_page(app), Some(page));
        assert_eq!(app.session.journal.len(), journal_len + 1, "exactly one real selection command");
        assert_eq!(app.session.journal.last(), Some(&("selection.set".to_owned(), json!({"ids": [item]}))));
        assert_quiet(app, before, Some(st.uid));
    }

    #[test]
    fn ui_preflight_sdk_pointer_targets_duplicate_messages_on_distinct_pages_without_editing() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let a = issue(&mut app, &ctx, items[0], "overset");
        let b = issue(&mut app, &ctx, items[1], "overset");
        assert_eq!(a.message, b.message, "fixture exercises duplicate real messages");
        assert_eq!((a.page, b.page), (Some(0), Some(1)));
        let names = [name(&app, &a), name(&app, &b)];
        assert_ne!(names[0], names[1]);
        let mut h = harness(app);
        let before = quiet(h.state());
        for (at, page) in [(1, 1), (0, 0)] {
            assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, &names[at]).count(), 1);
            sdk_row(&h, &names[at]);
            let journal = h.state().session.journal.len();
            click(&mut h, &names[at]);
            assert_navigation(&h, items[at], page, &before, journal);
            let after = h.state().session.journal.clone();
            idle(&mut h, 3);
            assert_eq!(h.state().session.journal, after, "idle never repeats navigation");
        }
    }

    #[test]
    fn ui_preflight_sdk_natural_tab_enter_and_space_target_actual_error_and_warning() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let error = issue(&mut app, &ctx, items[1], "overset");
        let warning = issue(&mut app, &ctx, items[2], "emptyText");
        assert_eq!((error.severity, warning.severity), ("error", "warning"));
        let targets = [(name(&app, &error), items[1], 1, Key::Enter), (name(&app, &warning), items[2], 2, Key::Space)];
        let mut h = harness(app);
        let before = quiet(h.state());
        for (label, item, page, activate) in targets {
            sdk_row(&h, &label);
            let journal = h.state().session.journal.clone();
            let selection = h.state().session.active().unwrap().selection.clone();
            tab_to(&mut h, &label);
            assert_eq!(h.state().session.journal, journal, "Tab is navigation only, not activation");
            assert_eq!(h.state().session.active().unwrap().selection, selection);
            let focused = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).accesskit_node().id();
            let actual_focus: Vec<_> = h.query_all_by(|n| n.is_focused()).map(|n| n.accesskit_node().id()).collect();
            assert_eq!(actual_focus, vec![focused], "one actual AX-focused issue stop before activation");
            key(&mut h, activate);
            assert_navigation(&h, item, page, &before, journal.len());
        }
    }

    #[test]
    fn ui_preflight_status_counts_and_no_document_remain_real() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let found = crate::preflight_worker::issues(&mut app, &ctx).unwrap();
        let errors = found.iter().filter(|i| i.severity == "error").count();
        let status = format!(
            "{}, {}",
            crate::i18n::count_label(&app.ui.language, "errors", errors),
            crate::i18n::count_label(&app.ui.language, "warnings", found.len() - errors)
        );
        assert!(errors >= 2 && found.len() - errors >= 1);
        let warning = issue(&mut app, &ctx, items[2], "emptyText");
        let label = name(&app, &warning);
        let mut h = harness(app);
        assert!(h.query_by_label(&status).is_some());
        let before = quiet(h.state());
        let journal = h.state().session.journal.len();
        click(&mut h, &label);
        assert_navigation(&h, items[2], 2, &before, journal);
        h.state_mut().run("file.new", json!({"title": "Clean Preflight"})).unwrap();
        idle(&mut h, 3);
        assert!(h.query_by_label("No errors").is_some());
        assert_eq!(h.query_all_by_role(egui::accesskit::Role::Button).count(), 0);
        while !h.state().session.documents().is_empty() {
            h.state_mut().session.execute("file.close", &json!({"force": true})).unwrap();
        }
        let journal = h.state().session.journal.clone();
        idle(&mut h, 3);
        assert!(h.query_by_label("No errors").is_some());
        assert_eq!(h.query_all_by_role(egui::accesskit::Role::Button).count(), 0);
        assert_eq!(h.state().session.journal, journal);
    }

    #[test]
    fn ui_preflight_held_pointer_cannot_follow_switched_replaced_or_closed_document_and_recovers() {
        for change in ["switch", "replace", "close"] {
            let (mut app, items) = fixture();
            let ctx = egui::Context::default();
            let target = issue(&mut app, &ctx, items[1], "overset");
            let label = name(&app, &target);
            let mut h = harness(app);
            let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).rect().center();
            frame(&mut h, Some(Event::PointerMoved(pos)));
            pointer(&mut h, pos, true);
            let old_uid = h.state().session.active().unwrap().uid;
            let old_epoch = h.state().session.active().unwrap().identity_epoch;
            if change == "switch" {
                // The new document repeats the REAL item IDs/message/page: uid, not a row index,
                // distinguishes its actions from the old press.
                let doc = h.state().session.active().unwrap().doc.as_ref().clone();
                h.state_mut().run("file.new", json!({})).unwrap();
                let current = h.state_mut().session.active_mut().unwrap();
                current.doc = Arc::new(doc);
                current.bump_revision();
            } else if change == "replace" {
                let doc = h.state().session.active().unwrap().doc.as_ref().clone();
                let mut replacement = designcraft_engine::DocState::new(doc, None);
                replacement.uid = old_uid;
                assert_ne!(replacement.identity_epoch, old_epoch);
                *h.state_mut().session.active_mut().unwrap() = replacement;
            } else {
                h.state_mut().session.execute("file.close", &json!({"force": true})).unwrap();
            }
            frame(&mut h, None);
            let before = quiet(h.state());
            let journal = h.state().session.journal.clone();
            pointer(&mut h, pos, false);
            idle(&mut h, 3);
            assert_eq!(h.state().session.journal, journal, "old release cannot navigate a new incarnation or absent document: {change}");
            assert_quiet(h.state(), &before, None);
            if change == "close" {
                continue;
            }
            let current = issue(h.state_mut(), &ctx, items[1], "overset");
            let fresh = name(h.state(), &current);
            let journal = h.state().session.journal.len();
            click(&mut h, &fresh);
            assert_navigation(&h, items[1], 1, &before, journal);
        }
    }

    #[test]
    fn ui_preflight_held_enter_cannot_follow_document_switch_and_fresh_keyboard_recovers() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let target = issue(&mut app, &ctx, items[0], "overset");
        let label = name(&app, &target);
        let mut h = harness(app);
        tab_to(&mut h, &label);
        key_event(&mut h, Key::Enter, true);
        let doc = h.state().session.active().unwrap().doc.as_ref().clone();
        h.state_mut().run("file.new", json!({})).unwrap();
        let current = h.state_mut().session.active_mut().unwrap();
        current.doc = Arc::new(doc);
        current.bump_revision();
        frame(&mut h, None);
        let before = quiet(h.state());
        let journal = h.state().session.journal.clone();
        key_event(&mut h, Key::Enter, false);
        idle(&mut h, 3);
        assert_eq!(h.state().session.journal, journal, "held Enter cannot retarget the new document");
        assert_quiet(h.state(), &before, None);
        tab_to(&mut h, &label);
        let journal = h.state().session.journal.len();
        key(&mut h, Key::Enter);
        assert_navigation(&h, items[0], 0, &before, journal);
    }

    #[test]
    fn ui_preflight_held_pointer_drops_removed_issue_then_fresh_target_recovers() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let old = issue(&mut app, &ctx, items[1], "overset");
        let old_label = name(&app, &old);
        let mut h = harness(app);
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &old_label).rect().center();
        frame(&mut h, Some(Event::PointerMoved(pos)));
        pointer(&mut h, pos, true);
        h.state_mut().run("selection.set", json!({"ids": [items[1]]})).unwrap();
        h.state_mut().run("edit.clear", json!({})).unwrap();
        frame(&mut h, None);
        assert!(h.query_by_role_and_label(egui::accesskit::Role::Button, &old_label).is_none());
        let before = quiet(h.state());
        let journal = h.state().session.journal.clone();
        pointer(&mut h, pos, false);
        idle(&mut h, 3);
        assert_eq!(h.state().session.journal, journal, "the old press cannot follow the row now occupying that position");
        assert_quiet(h.state(), &before, None);
        let fresh = issue(h.state_mut(), &ctx, items[0], "overset");
        let fresh_label = name(h.state(), &fresh);
        let journal = h.state().session.journal.len();
        click(&mut h, &fresh_label);
        assert_navigation(&h, items[0], 0, &before, journal);
    }

    #[test]
    fn ui_preflight_whole_app_parent_opens_real_panel_and_navigates_exact_issue() {
        let (mut app, items) = fixture();
        let ctx = egui::Context::default();
        let target = issue(&mut app, &ctx, items[1], "overset");
        let label = name(&app, &target);
        let mut h = crate::test_window::open(app, vec2(1300.0, 850.0));
        let ctx = h.ctx.clone();
        h.state_mut().app.install_framework(&ctx);
        h.state_mut().app.run("window.panel", json!({"panel": "preflight"})).unwrap();
        fn step(h: &mut Harness<'_, crate::test_window::Window>, event: Option<Event>) {
            let mut raw = std::mem::take(h.input_mut());
            if let Some(event) = event {
                raw.events.push(event);
            }
            let ctx = h.ctx.clone();
            h.state_mut().app.raw_input_hook(&ctx, &mut raw);
            *h.input_mut() = raw;
            h.step();
        }
        for _ in 0..3 {
            step(&mut h, None);
        }
        assert_eq!(h.get_all_by_role_and_label(egui::accesskit::Role::Button, &label).count(), 1);
        let before = quiet(&h.state().app);
        let journal = h.state().app.session.journal.len();
        let pos = h.get_by_role_and_label(egui::accesskit::Role::Button, &label).rect().center();
        step(&mut h, Some(Event::PointerMoved(pos)));
        for pressed in [true, false] {
            step(&mut h, Some(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }));
        }
        for _ in 0..3 {
            step(&mut h, None);
        }
        let app = &h.state().app;
        assert_eq!(app.session.active().unwrap().selection.items, vec![ItemId(items[1])]);
        assert_eq!(crate::canvas::current_page(app), Some(1));
        assert_eq!(app.session.journal.len(), journal + 1);
        assert_eq!(app.session.journal.last(), Some(&("selection.set".to_owned(), json!({"ids": [items[1]]}))));
        assert_quiet(app, &before, Some(app.session.active().unwrap().uid));
        let journal = app.session.journal.clone();
        for _ in 0..3 {
            step(&mut h, None);
        }
        assert_eq!(h.state().app.session.journal, journal);
    }
}
// PREFLIGHT_TESTS_END
