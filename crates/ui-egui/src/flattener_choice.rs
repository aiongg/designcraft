//! The transparency flattener preset the output dialogs offer and start with. The session's default
//! preset of kind `flattener` is the one a dialog shows until a flattener is chosen in it;
//! `UiState::flattener` is a copy of it for older builds, which know the built-ins' ids only.
//!
//! Values are those of [`flattener::choices`]: a built-in's id, a user preset's name, or empty to keep
//! transparency live.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use craft_ui_widgets::contract::{Politeness, Props as _, Show as _, Sizing, announce};
use craft_ui_widgets::display::{Shade, Text};
use designcraft_compose::Cache;
use designcraft_doc::page_range::{PageNumbering, resolve_page_range};
use designcraft_doc::presets::same_name;
use designcraft_doc::{Document, FlattenerSettings};
use designcraft_engine::flattener::{self, TransparentPages};
use designcraft_engine::presets::{self, PresetKind};
use egui::Ui;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::dialogs::Dialog;
use crate::i18n::tr;

/// The value of the default flattener preset.
pub(crate) fn default_value(app: &DesignApp) -> String {
    flattener::default_choice(&app.session)
}

/// The value PDF export uses: the Export PDF dialog's last choice, else the default preset. A preset
/// that no longer exists counts as none, as the dialog shows it.
pub(crate) fn export_value(app: &DesignApp) -> String {
    let default = default_value(app);
    flattener::choice(&app.session, app.ui.pdf_export.resolved_flatten(&default)).unwrap_or_default()
}

/// Preset name `name` as shown: a built-in's is translated inside its brackets.
pub(crate) fn caption(lang: &str, name: &str) -> String {
    match name.strip_prefix('[').and_then(|n| n.strip_suffix(']')) {
        Some(builtin) => format!("[{}]", tr(lang, builtin)),
        None => name.to_owned(),
    }
}

/// The rows of a flattener select, as (value, caption): None, the built-ins, then the user presets.
pub(crate) fn rows(app: &DesignApp) -> Vec<(String, String)> {
    let lang = app.ui.language.as_str();
    std::iter::once((String::new(), tr(lang, "None").to_owned()))
        .chain(flattener::choices(&app.session).into_iter().map(|(value, name)| (value, caption(lang, &name))))
        .collect()
}

/// The rows of the flattener select of a dialog whose choice is `chosen`, its `flatten` field: those
/// of [`rows`], and Custom while the choice is a settings object, which the select has as its text.
pub(crate) fn rows_for(app: &DesignApp, chosen: Option<&Value>) -> Vec<(String, String)> {
    let mut rows = rows(app);
    if let Some(settings) = chosen.filter(|v| v.is_object()) {
        rows.insert(1, (settings.to_string(), tr(&app.ui.language, "Custom").to_owned()));
    }
    rows
}

/// `app.flattener`: makes the preset `value` names (an id, a name, or empty for none) the default,
/// and lets the Export PDF dialog follow it again.
pub(crate) fn set_default(app: &mut DesignApp, value: &str) -> Result<Value, String> {
    let chosen = flattener::choice(&app.session, value).ok_or_else(|| format!("unknown preset `{value}`"))?;
    let named = flattener::resolve(&app.session, "app.flattener", (!chosen.is_empty()).then(|| json!(chosen)).as_ref()).map_err(|e| e.to_string())?;
    if export_value(app) != chosen {
        app.ui.pdf_export.preset = "Custom".into();
    }
    app.run("preset.setDefault", json!({"kind": FlattenerSettings::ID, "name": named.map(|(name, _)| name)}))?;
    app.ui.pdf_export.flatten.clear();
    app.ui.pdf_export.flatten_chosen = false;
    Ok(json!(chosen))
}

/// Copies the default preset `default` into the interface preferences for older builds.
fn copy_default(app: &mut DesignApp, default: &str) {
    app.ui.flattener = if flattener::builtin(default).is_some() { default.to_owned() } else { String::new() };
}

/// After a `preset.*` command: copies the default for older builds, and calls the remembered Export
/// PDF preset Custom when the dialog follows a default that preset doesn't flatten with.
pub(crate) fn follow_default(app: &mut DesignApp) {
    let default = default_value(app);
    copy_default(app, &default);
    let pdf = &mut app.ui.pdf_export;
    let preset = designcraft_engine::cmd::pdf_preset(&pdf.preset);
    if pdf.uses_global_flatten() && preset.is_some_and(|p| p.0.get("flatten").and_then(Value::as_str).unwrap_or_default() != default) {
        pdf.preset = "Custom".into();
    }
}

/// After command `id` with `params` gave `done`: what remembers a flattener preset by name follows a rename, and the
/// default follows every change of the presets.
pub(crate) fn follow_presets(app: &mut DesignApp, id: &str, params: &Value, done: &Value) {
    if !id.starts_with("preset.") {
        return;
    }
    if id == "preset.rename" {
        follow_rename(app, params, done);
    }
    follow_default(app);
}

/// After `preset.rename` with `params`, whose answer is `renamed`: what the interface remembers under
/// a flattener preset's old name follows it to the new one: Export PDF's choice, Flattener Preview's,
/// and the choices of the dialogs open now and of the exports that can still be run again. The default follows in the engine. A document's stored
/// output settings keep the name they were stored with.
pub(crate) fn follow_rename(app: &mut DesignApp, params: &Value, renamed: &Value) {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(|s| s.trim().to_owned());
    if text(params, "kind").as_deref() != Some(FlattenerSettings::ID) {
        return;
    }
    let (Some(old), Some(new)) = (text(params, "name"), text(renamed, "name")) else { return };
    // A file copied into the presets folder can have had a built-in's name, which still means the built-in.
    if flattener::builtin(&old).is_some() {
        return;
    }
    let follows = |kept: &str| same_name(kept.trim(), &old);
    for kept in [&mut app.ui.pdf_export.flatten, &mut app.ui.flattener_preset] {
        if follows(kept.as_str()) {
            kept.clone_from(&new);
        }
    }
    rename_in_dialogs(app.ui.dialog.as_mut(), &old, &new);
    app.exports.rename_flattener(&old, &new);
}

/// The choice of the flattener preset `old` in the dialog `open` and in those it goes back to becomes `new`.
pub(crate) fn rename_in_dialogs(mut open: Option<&mut Dialog>, old: &str, new: &str) {
    while let Some(d) = open {
        let key = match d.id.as_str() {
            crate::flattener_preview_dialog::ID | crate::spread_flattener_dialog::ID => "preset",
            _ => "flatten",
        };
        if d.fields.get(key).and_then(Value::as_str).is_some_and(|kept| same_name(kept.trim(), old)) {
            d.fields.insert(key.into(), json!(new));
        }
        crate::dialogs::rename_flattener_held(d, old, new);
        rename_in_dialogs(d.held.as_deref_mut(), old, new);
        open = d.under.as_deref_mut();
    }
}

/// Gives the dialog `d` flattener settings of its own, which are no preset's.
pub(crate) fn give_settings(d: &mut Dialog, settings: &FlattenerSettings) {
    d.fields.insert("flatten".into(), json!(settings));
    d.fields.remove(crate::dialogs::FLATTEN_NOTE);
}

impl DesignApp {
    /// At start, once the interface preferences and the presets are loaded: the global flattener an
    /// older build kept in the preferences becomes the default preset, on the first start only
    /// ([`presets::adopt_legacy_default`]).
    pub fn adopt_saved_flattener(&mut self) {
        match presets::adopt_legacy_default(&mut self.session, &self.ui.flattener) {
            Ok(()) => {
                let default = default_value(self);
                copy_default(self, &default);
            }
            // The preferences keep it for the next start.
            Err(e) => log::warn!("flattener: the saved default `{}` could not become the default preset: {e}", self.ui.flattener),
        }
    }
}

/// Whether an export with these `file.exportPdf` values can't keep transparency, so that it is flattened with High
/// Resolution where no preset is chosen.
pub(crate) fn always_flattens(standard: &str, compatibility: &str) -> bool {
    matches!(standard, "x1a" | "x3") || compatibility == "1.3"
}

/// What to say under a flattener select, if anything. `standard` and `compatibility` are
/// `file.exportPdf`'s (`x1a`, `x3`; `1.3`), `chosen` the select's value, and `transparency` whether the
/// pages to output have any ([`pages_have_transparency`]), `None` while that isn't known. It is asked
/// only when the note depends on it, as finding out takes time.
pub(crate) fn note(
    lang: &str,
    standard: &str,
    compatibility: Option<&str>,
    chosen: &str,
    transparency: impl FnOnce() -> Option<bool>,
) -> Option<String> {
    let always = always_flattens(standard, compatibility.unwrap_or_default());
    if chosen.is_empty() && !always {
        return None;
    }
    let said = match (chosen.is_empty(), transparency()?) {
        (false, false) => "These pages have no transparency: the preset has no effect.",
        (true, true) => "This setting always flattens transparency: [High Resolution] is used.",
        _ => return None,
    };
    Some(tr(lang, said).to_owned())
}

/// The note for a dialog whose stored preset `name` is gone, so that it shows None.
pub(crate) fn missing_note(lang: &str, name: &str) -> String {
    tr(lang, "Flattener preset {name} no longer exists. None is chosen.").replace("{name}", name)
}

/// Draws `note` muted, and says it once through the polite live region when it changes, since what
/// changed it can be another control. `salt` tells the dialogs apart.
pub(crate) fn show_note(ui: &mut Ui, salt: &'static str, note: Option<String>) {
    let drawn = !(ui.is_sizing_pass() || craft_ui_widgets::runtime::measure::active(ui.ctx()));
    let said = egui::Id::unique(("flattener_note_said", salt));
    if drawn && ui.ctx().data(|d| d.get_temp::<Option<String>>(said)).flatten() != note {
        ui.ctx().data_mut(|d| d.insert_temp(said, note.clone()));
        if let Some(text) = &note {
            announce(ui.ctx(), text.as_str(), Politeness::Polite);
        }
    }
    if let Some(text) = note {
        Text::new(text).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
    }
}

/// The version of a document a [`Search`] looks at.
type Version = (u64, u64, u64);

/// A look through pages of one version of a document for something to flatten. It decodes placed
/// images and can write pages as PDF, so it doesn't hold up the window: a thread does it, or, where
/// there are none (in a browser), each pass of the dialog looks at one page.
#[derive(Clone)]
struct Search {
    of: Version,
    pages: Arc<[usize]>,
    /// Shared by the searches of one version, so that another page range decodes no image again.
    /// Locked while a page is looked at.
    known: Arc<Mutex<TransparentPages>>,
    /// The next of `pages` to look at.
    next: Arc<AtomicUsize>,
    answer: Arc<OnceLock<bool>>,
    /// Another search took this one's place.
    stopped: Arc<AtomicBool>,
    in_background: bool,
}

impl Search {
    fn new(of: Version, pages: Vec<usize>, known: Arc<Mutex<TransparentPages>>) -> Self {
        Self { of, pages: pages.into(), known, next: Arc::default(), answer: Arc::default(), stopped: Arc::default(), in_background: false }
    }

    /// Looks at the next page, or answers when none is left. A page that can't be looked at counts as
    /// transparent.
    fn step(&self, doc: &Document, cache: &Cache) {
        let at = self.next.fetch_add(1, Ordering::Relaxed);
        let found = self.pages.get(at).map(|page| {
            let look = || self.known.lock().unwrap_or_else(PoisonError::into_inner).has_transparency(doc, cache, *page);
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(look)).unwrap_or(true)
        });
        if found != Some(false) {
            self.answer.get_or_init(|| found.is_some());
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn run(&self, doc: &Document, cache: &Cache) {
        while self.answer.get().is_none() && !self.stopped.load(Ordering::Relaxed) {
            self.step(doc, cache);
        }
    }

    /// Starts a thread on the search. False when it could not be started.
    #[cfg(not(target_arch = "wasm32"))]
    fn spawn(&self, doc: &Arc<Document>, cache: &Arc<Cache>, ctx: &egui::Context) -> bool {
        let (search, doc, cache, ctx) = (self.clone(), Arc::clone(doc), Arc::clone(cache), ctx.clone());
        let run = move || {
            // Compositions the window hasn't made stay here: it draws with its own.
            search.run(&doc, &Cache::over(cache));
            ctx.request_repaint();
        };
        std::thread::Builder::new().name("designcraft-flattener-note".into()).spawn(run).is_ok()
    }
}

/// Whether the pages `pages` names (as the dialogs' page fields: a range, `all` or empty) of the
/// active document have something to flatten, as the engine's flattener finds it
/// ([`TransparentPages::has_transparency`]). True when that can't be told: no document, or a range
/// the export would refuse. `None` while a [`Search`] is looking; its end repaints the window. The
/// last search is kept in `ctx`, since dialogs ask every pass.
pub(crate) fn pages_have_transparency(app: &DesignApp, ctx: &egui::Context, pages: &str, numbering: PageNumbering) -> Option<bool> {
    let Some(st) = app.session.active() else { return Some(true) };
    let (doc, cache) = (&st.doc, &app.session.cache);
    let Ok(range) = resolve_page_range(Some(doc.as_ref()), pages, doc.page_count(), numbering) else { return Some(true) };
    let version: Version = (st.uid, st.identity_epoch, st.revision);
    let id = egui::Id::unique("flattener_pages_transparency");
    let last = ctx.data(|d| d.get_temp::<Search>(id));
    let search = match last {
        Some(search) if search.of == version && search.pages[..] == range[..] => search,
        last => {
            if let Some(old) = &last {
                old.stopped.store(true, Ordering::Relaxed);
            }
            let known = last.filter(|old| old.of == version).map(|old| old.known).unwrap_or_default();
            let mut search = Search::new(version, range, known);
            #[cfg(not(target_arch = "wasm32"))]
            if crate::flattener_preview::background() {
                search.in_background = search.spawn(doc, cache, ctx);
            } else {
                search.run(doc, cache);
            }
            #[cfg(target_arch = "wasm32")]
            {
                search.in_background = false;
            }
            ctx.data_mut(|d| d.insert_temp(id, search.clone()));
            search
        }
    };
    if !search.in_background && search.answer.get().is_none() {
        search.step(doc, cache);
        ctx.request_repaint();
    }
    search.answer.get().copied()
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use craft_host::MemorySections;
    use designcraft_doc::page_range::PageNumbering;
    use designcraft_doc::{AnchoredObject, ItemId, StoryId};
    use designcraft_engine::cmd::base64_encode;
    use designcraft_engine::presets::Place;
    use serde_json::{Value, json};

    use super::note;
    use crate::dialogs::table_layout_kit as kit;
    use crate::{DesignApp, UiState};

    /// Every combination of what the note depends on: it speaks of a preset without effect only when
    /// one is chosen and nothing is transparent, and of forced flattening only when None is chosen,
    /// something is transparent, and the output can't keep it.
    #[test]
    fn the_note_says_when_a_choice_has_no_effect_or_is_overruled() {
        for (standard, compatibility, always) in
            [("none", None, false), ("x4", Some("1.4"), false), ("x1a", None, true), ("x3", None, true), ("none", Some("1.3"), true)]
        {
            for chosen in ["", "high", "Fine"] {
                for transparency in [false, true] {
                    let mut asked = false;
                    let said = note("en", standard, compatibility, chosen, || {
                        asked = true;
                        Some(transparency)
                    });
                    let case = format!("{standard} {compatibility:?} {chosen:?} {transparency}");
                    assert_eq!(asked, always || !chosen.is_empty(), "looks through the pages only for a note: {case}");
                    assert_eq!(note("en", standard, compatibility, chosen, || None), None, "nothing is said before it is known: {case}");
                    assert_eq!(said.as_ref().is_some_and(|s| s.contains("no effect")), !chosen.is_empty() && !transparency, "{case}");
                    assert_eq!(said.as_ref().is_some_and(|s| s.contains("always")), always && chosen.is_empty() && transparency, "{case}");
                }
            }
        }
    }

    /// A 40 pt square image, half transparent when `clear`; otherwise it has no alpha channel.
    fn png(clear: bool) -> String {
        let image = |alpha| designcraft_render::Rendered { width: 4, height: 4, pixels: [100, 100, 100, alpha].repeat(16) };
        base64_encode(&if clear { image(128).to_png() } else { image(255).to_opaque_png().unwrap() })
    }

    fn place(app: &mut DesignApp, name: &str, base64: &str) {
        app.run("file.place", json!({"base64": base64, "name": name, "x": 60, "y": 60, "width": 40})).unwrap();
    }

    fn black_frame(app: &mut DesignApp, opacity: f64) -> Value {
        let id = app.run("frame.create", json!({"rect": [300, 60, 340, 90], "content": "unassigned"})).unwrap()["id"].clone();
        app.run("object.fill", json!({"swatch": "[Black]", "ids": [id]})).unwrap();
        app.run("object.opacity", json!({"opacity": opacity, "ids": [id]})).unwrap();
        id
    }

    /// Places a PDF of one black object: solid black overprints, a tint of it doesn't.
    fn place_pdf(app: &mut DesignApp, opacity: f64, tint: f64) {
        let mut source = kit::app(1, false);
        let id = black_frame(&mut source, opacity);
        source.run("object.fill", json!({"swatch": "[Black]", "tint": tint, "ids": [id]})).unwrap();
        let pdf = source.run("file.exportPdf", json!({})).unwrap()["base64"].as_str().unwrap().to_owned();
        place(app, "a.pdf", &pdf);
    }

    /// Whether the note finds something to flatten in `app`'s document, and whether its export flattens it.
    fn noted_and_flattened(app: &mut DesignApp) -> (Option<bool>, bool) {
        let noted = super::pages_have_transparency(app, &egui::Context::default(), "all", PageNumbering::Absolute);
        let exported = app.run("file.exportPdf", json!({"flatten": "high"})).unwrap();
        (noted, exported["flattening"]["spreads"][0]["flattened"].as_bool().unwrap())
    }

    /// A text frame with an object anchored in its text, or in a footnote of it.
    fn anchor(app: &mut DesignApp, in_note: bool, clear: bool) {
        let story =
            app.run("frame.create", json!({"rect": [60, 60, 260, 260], "content": "text", "text": "Words"})).unwrap()["story"].as_u64().unwrap();
        if in_note {
            app.run("text.select", json!({"story": story, "anchor": 5, "focus": 5})).unwrap();
            app.run("footnote.insert", json!({"text": "Note"})).unwrap();
        }
        let id = black_frame(app, 1.0).as_u64().unwrap();
        app.session
            .edit(|d, _| {
                let mut it = d.item(ItemId(id)).unwrap().clone();
                it.id = ItemId(d.alloc());
                it.opacity = if clear { 0.5 } else { 1.0 };
                let st = d.story_mut(StoryId(story)).unwrap();
                st.rev += 1;
                let text = if in_note { &mut Arc::make_mut(&mut st.notes[0]).text } else { st };
                text.insert_object(0, AnchoredObject::new(it, Default::default()));
                Ok(())
            })
            .unwrap();
    }

    /// The note calls a preset without effect exactly when the export flattens nothing, wherever the
    /// transparency is, in an export that blends in CMYK and in one that blends in RGB.
    #[test]
    fn the_note_and_the_export_agree_on_what_there_is_to_flatten() {
        type Draw = fn(&mut DesignApp, bool);
        let cases: [(&str, Draw); 8] = [
            ("an object", |app, clear| {
                black_frame(app, if clear { 0.5 } else { 1.0 });
            }),
            ("a placed image", |app, clear| place(app, "a.png", &png(clear))),
            ("a placed PDF", |app, clear| place_pdf(app, if clear { 0.5 } else { 1.0 }, 0.5)),
            ("a placed SVG", |app, clear| {
                let opacity = if clear { 0.5 } else { 1.0 };
                let svg = format!(
                    r##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"><rect width="40" height="40" fill="#804020" fill-opacity="{opacity}"/></svg>"##
                );
                place(app, "a.svg", &base64_encode(svg.as_bytes()));
            }),
            ("an anchored object", |app, clear| anchor(app, false, clear)),
            ("an object anchored in a footnote", |app, clear| anchor(app, true, clear)),
            ("a graphic cell", |app, clear| {
                let story = app.run("frame.create", json!({"rect": [60, 60, 260, 260], "content": "text", "text": ""})).unwrap()["story"].clone();
                app.run("text.select", json!({"story": story, "anchor": 0, "focus": 0})).unwrap();
                app.run("table.insert", json!({"rows": 2, "cols": 2})).unwrap();
                app.run("table.placeGraphic", json!({"base64": png(clear), "name": "a.png", "row": 0, "col": 0})).unwrap();
            }),
            ("a gradient", |app, clear| {
                let id = black_frame(app, 1.0);
                let black = json!({"c": 0, "m": 0, "y": 0, "k": 100});
                let stops = json!([{"location": 0, "color": black}, {"location": 100, "color": black, "opacity": if clear { 0 } else { 100 }}]);
                app.run("swatch.create", json!({"name": "Fade", "gradient": {"stops": stops}})).unwrap();
                app.run("object.fill", json!({"swatch": "Fade", "ids": [id]})).unwrap();
            }),
        ];
        for blend in ["cmyk", "rgb"] {
            for (what, draw) in &cases {
                for clear in [true, false] {
                    let mut app = kit::app(1, false);
                    app.run("edit.transparencyBlendSpace", json!({"space": blend})).unwrap();
                    draw(&mut app, clear);
                    assert_eq!(noted_and_flattened(&mut app), (Some(clear), clear), "{what}, {blend}, transparent: {clear}");
                }
            }
            // Overprinting in a placed PDF can need flattening without any transparency in the file.
            let mut app = kit::app(1, false);
            app.run("edit.transparencyBlendSpace", json!({"space": blend})).unwrap();
            place_pdf(&mut app, 1.0, 1.0);
            let (noted, flattened) = noted_and_flattened(&mut app);
            assert_eq!(noted, Some(flattened), "a placed PDF that overprints, {blend}");
        }
    }

    /// Another page range and a changed document are looked at anew, though the dialog keeps what it found.
    #[test]
    fn the_answer_is_for_the_pages_and_the_document_as_they_are() {
        let ctx = egui::Context::default();
        let mut app = kit::app(3, false);
        let id = black_frame(&mut app, 0.5);
        let found = |app: &DesignApp, pages: &str| super::pages_have_transparency(app, &ctx, pages, PageNumbering::Absolute);
        for (pages, expected) in [("2-3", false), ("all", true), ("2", false), ("1", true), ("9", true)] {
            assert_eq!(found(&app, pages), Some(expected), "{pages}");
        }
        app.run("object.opacity", json!({"opacity": 1.0, "ids": [id]})).unwrap();
        assert_eq!(found(&app, "1"), Some(false));
    }

    /// The global flattener of an older build's preferences becomes the default preset on the first
    /// start only. The preferences are written when the app quits, so a later start can still find the
    /// old value in them, or one an older build or another window wrote: a default cleared or set
    /// since stays as it is.
    #[test]
    fn an_older_builds_global_flattener_becomes_the_default_preset_once() {
        let preferences = |flattener: &str| {
            let saved = json!({"flattener": flattener, "pdfExport": {"preset": "Custom", "flatten": ""}});
            serde_json::to_vec(&saved).unwrap()
        };
        let start = |place: Place, saved: &[u8]| {
            let mut app = kit::app(1, false);
            app.session.set_preset_place(place);
            app.ui = UiState::read_preferences(saved).unwrap().ui;
            app.adopt_saved_flattener();
            app
        };
        let set_default = |app: &mut DesignApp, name: Value| app.run("preset.setDefault", json!({"kind": "flattener", "name": name})).unwrap();
        let now = |app: &DesignApp| (super::export_value(app), app.ui.flattener.clone());
        let both = |value: &str| (value.to_owned(), value.to_owned());
        for in_folder in [false, true] {
            // Where one user's presets are kept.
            let user = || -> Box<dyn Fn() -> Place> {
                if in_folder {
                    let dir = tempfile::tempdir().unwrap();
                    Box::new(move || Place::Folder(Some(dir.path().to_owned())))
                } else {
                    let store = Arc::new(MemorySections::default());
                    Box::new(move || Place::Sections(store.clone()))
                }
            };
            // Cleared, and the app killed before it wrote its preferences.
            let place = user();
            let mut app = start(place(), &preferences("medium"));
            assert_eq!(now(&app), both("medium"));
            set_default(&mut app, Value::Null);
            assert_eq!(now(&start(place(), &preferences("medium"))), both(""));

            // Cleared in one window; another quits last.
            let place = user();
            let mut one = start(place(), &preferences("low"));
            let other = start(place(), &preferences("low"));
            set_default(&mut one, Value::Null);
            assert_eq!(now(&start(place(), &serde_json::to_vec(&other.ui).unwrap())), both(""));

            // Nothing to adopt on the first start.
            let place = user();
            start(place(), &preferences(""));
            assert_eq!(now(&start(place(), &preferences("low"))), both(""));

            // Another default set since, one an older build can't read.
            let place = user();
            let mut app = start(place(), &preferences("medium"));
            app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {"gradientPpi": 300}})).unwrap();
            set_default(&mut app, json!("fine"));
            assert_eq!(now(&start(place(), &preferences("medium"))), ("Fine".to_owned(), String::new()));
        }
    }

    /// Export PDF's remembered choice, Flattener Preview's and an open dialog's follow a preset renamed
    /// under them, by the manager's command or in Preset Options; other choices stay.
    #[test]
    fn remembered_choices_follow_a_renamed_preset() {
        for in_options in [false, true] {
            for (kept, expected) in [("client a", "Client B"), ("Client C", "Client C"), ("high", "high"), ("", "")] {
                let mut app = kit::app(1, false);
                for name in ["Client A", "Client C"] {
                    app.run("preset.save", json!({"kind": "flattener", "name": name, "settings": {}})).unwrap();
                }
                app.ui.pdf_export.flatten = kept.into();
                app.ui.pdf_export.flatten_chosen = true;
                app.ui.flattener_preset = kept.into();
                if in_options {
                    app.run("app.flattenerPresetOptions", json!({"name": "Client A"})).unwrap();
                    app.ui.dialog.as_mut().unwrap().fields.insert("name".into(), json!("Client B"));
                    crate::dialogs::confirm(&mut app).unwrap();
                } else {
                    crate::dialogs::open_print(&mut app);
                    app.ui.dialog.as_mut().unwrap().fields.insert("flatten".into(), json!(kept));
                    app.run("preset.rename", json!({"kind": "flattener", "name": "CLIENT A", "newName": "Client B"})).unwrap();
                    assert_eq!(app.ui.dialog.as_ref().unwrap().s("flatten"), expected, "the open dialog, {kept:?}");
                }
                let case = format!("{kept:?}, in options: {in_options}");
                assert_eq!((app.ui.pdf_export.flatten.as_str(), app.ui.flattener_preset.as_str()), (expected, expected), "{case}");
                crate::dialogs::open_pdf_export(&mut app);
                assert_eq!(app.ui.dialog.as_ref().unwrap().s("flatten"), expected, "{case}");
            }
        }
    }

    /// Preset Options opened from a preset manager that lies over Export PDF: a rename there reaches the
    /// choice in Export PDF, which shows again later.
    #[test]
    fn a_rename_reaches_the_dialogs_under_preset_options() {
        let mut app = kit::app(1, false);
        app.run("preset.save", json!({"kind": "flattener", "name": "Client A", "settings": {}})).unwrap();
        crate::dialogs::open_pdf_export(&mut app);
        let mut export = app.ui.dialog.take().unwrap();
        export.fields.insert("flatten".into(), json!("Client A"));
        app.run("app.managePresets", json!({"kind": "flattener"})).unwrap();
        app.ui.dialog.as_mut().unwrap().under = Some(Box::new(export));
        app.run("app.flattenerPresetOptions", json!({"name": "Client A"})).unwrap();
        app.ui.dialog.as_mut().unwrap().fields.insert("name".into(), json!("Client B"));
        crate::dialogs::confirm(&mut app).unwrap();
        let manager = app.ui.dialog.as_ref().unwrap();
        assert_eq!(manager.under.as_ref().unwrap().s("flatten"), "Client B");
    }

    /// Settings made for one export: the select says Custom, and the preset remembered for the next export
    /// stays, chosen or following the default.
    #[test]
    fn settings_for_one_export_leave_the_remembered_preset_alone() {
        for (remembered, chosen) in [("low", true), ("", true), ("", false)] {
            let mut app = kit::app(1, false);
            app.answer_dialogs(crate::app::file_dialogs::testing::answer_with(None));
            app.ui.pdf_export.flatten = remembered.into();
            app.ui.pdf_export.flatten_chosen = chosen;
            crate::dialogs::open_pdf_export(&mut app);
            app.run("app.flattenerPresetOptions", json!({"custom": {"gradientPpi": 100}})).unwrap();
            crate::dialogs::confirm(&mut app).unwrap();
            assert!(app.ui.dialog.as_ref().unwrap().fields["flatten"].is_object());
            crate::dialogs::confirm(&mut app).unwrap();
            app.settle_dialogs();
            assert_eq!((app.ui.pdf_export.flatten.as_str(), app.ui.pdf_export.flatten_chosen), (remembered, chosen));
        }

        let mut app = kit::app(1, false);
        crate::dialogs::open_print(&mut app);
        app.run("app.flattenerPresetOptions", json!({"custom": {"gradientPpi": 100}})).unwrap();
        crate::dialogs::confirm(&mut app).unwrap();
        app.ui.dialog.as_mut().unwrap().fields.insert("section".into(), json!("output"));
        assert!(kit::picker_shows(&kit::harness(app), "Transparency Flattener", "Custom"));
    }

    /// The default set in the preset manager is what Export PDF and Print open on, also after a restart
    /// with the PDF preset the dialog starts with, until a flattener is chosen in the dialog.
    #[test]
    fn the_dialogs_open_on_the_default_preset_until_one_is_chosen() {
        let flatten = |app: &crate::DesignApp| app.ui.dialog.as_ref().unwrap().s("flatten");
        let mut app = kit::app(1, false);
        app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {}})).unwrap();
        app.run("preset.setDefault", json!({"kind": "flattener", "name": "Fine"})).unwrap();
        app.ui = UiState::read_preferences(&serde_json::to_vec(&app.ui).unwrap()).unwrap().ui;
        app.adopt_saved_flattener();
        crate::dialogs::open_pdf_export(&mut app);
        assert_eq!(flatten(&app), "Fine");
        crate::dialogs::open_print(&mut app);
        assert_eq!(flatten(&app), "Fine");

        // Saved again in another case, the preset takes that spelling; the default keeps the old one.
        app.run("preset.save", json!({"kind": "flattener", "name": "FINE", "settings": {}})).unwrap();
        crate::dialogs::open_print(&mut app);
        let offered: Vec<String> = super::rows(&app).into_iter().map(|(value, _)| value).collect();
        assert!(!flatten(&app).is_empty() && offered.contains(&flatten(&app)), "{} is none of {offered:?}", flatten(&app));

        app.ui.pdf_export.flatten = "low".into();
        app.ui.pdf_export.flatten_chosen = true;
        crate::dialogs::open_pdf_export(&mut app);
        assert_eq!(flatten(&app), "low");
    }

    /// A chosen preset deleted since: the dialog shows None, says so, and exports with live transparency.
    #[test]
    fn a_deleted_preset_shows_as_none_with_a_note() {
        let mut app = kit::app(1, false);
        app.run("preset.save", json!({"kind": "flattener", "name": "Fine", "settings": {}})).unwrap();
        app.ui.pdf_export.flatten = "fine".into();
        app.ui.pdf_export.flatten_chosen = true;
        crate::dialogs::open_pdf_export(&mut app);
        assert_eq!(app.ui.dialog.as_ref().unwrap().s("flatten"), "Fine", "the preset as it is spelled now");
        app.run("preset.delete", json!({"kind": "flattener", "names": ["Fine"]})).unwrap();
        crate::dialogs::open_pdf_export(&mut app);
        assert_eq!(app.ui.dialog.as_ref().unwrap().s("flatten"), "");
        app.ui.dialog.as_mut().unwrap().fields.insert("section".into(), json!("advanced"));
        let h = kit::harness(app);
        use egui_kittest::kittest::Queryable as _;
        assert!(h.query_all_by_label_contains("no longer exists").next().is_some(), "the note shows");
    }
}
