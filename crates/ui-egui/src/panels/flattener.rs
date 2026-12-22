//! Window › Output › Flattener Preview: what the canvas highlights of what the transparency
//! flattener does, the preset it follows, and how current it is. [`crate::flattener_preview`] works
//! the results out.

use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{
    ActivateOn, Bind, CollectionEvent, Entry, Props as _, SelectMode, Show as _, ShowCollection as _, ShowContainer as _, Sizing,
};
use craft_ui_widgets::display::{Progress, Shade, Text};
use craft_ui_widgets::form::Field;
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::list::{List, ListRow};
use craft_ui_widgets::pickers::Select;
use craft_ui_widgets::runtime::keys::{Intent, with_window_intents};
use craft_ui_widgets::runtime::{focus, measure};
use craft_ui_widgets::style::TypeRole;
use designcraft_doc::{BlendSpace, SpreadFlatten, SpreadRef};
use designcraft_engine::flattener as engine;
use serde_json::{Value, json};

use crate::DesignApp;
use crate::flattener_preview::{self as preview, NO_PRESET, Rows, Status};
use crate::i18n::tr;
use crate::state::FlattenerHighlight as H;

const ID: &str = "view.flattenerPreview";

/// `view.flattenerPreview`: `highlight`, `preset`, `autoRefresh` and `ignoreSpreadOverrides` set the
/// panel's choices, `refresh` and `cancel` start and stop a refresh; `on` alone (or nothing) turns the
/// highlight of objects that involve transparency on or off, keeping another highlight that is
/// already on. Everything is checked before anything changes.
pub(crate) fn run(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let given = |k: &str| p.get(k).filter(|v| !v.is_null());
    let flag = |k: &str| given(k).map(|v| v.as_bool().ok_or_else(|| format!("{ID}: `{k}` is true or false, not {v}"))).transpose();
    let on = flag("on")?;
    let (auto, ignore) = (flag("autoRefresh")?, flag("ignoreSpreadOverrides")?);
    let (refresh, cancel) = (flag("refresh")? == Some(true), flag("cancel")? == Some(true));
    let preset = given("preset").map(|v| preset_value(app, v)).transpose()?;
    let highlight = match given("highlight") {
        Some(v) => Some(v.as_str().and_then(H::parse).ok_or_else(|| {
            let keys: Vec<&str> = H::ALL.iter().map(|h| h.1).collect();
            format!("{ID}: unknown highlight {v} ({})", keys.join(", "))
        })?),
        None => None,
    };
    if on == Some(false) && highlight.is_some_and(|h| h != H::None) {
        return Err(format!("{ID}: `on: false` with a highlight other than none"));
    }
    if refresh && cancel {
        return Err(format!("{ID}: give `refresh` or `cancel`, not both"));
    }
    let now = app.ui.flattener_highlight;
    let only_settings = preset.is_some() || auto.is_some() || ignore.is_some() || refresh || cancel;
    let next = match highlight {
        Some(h) => h,
        None if only_settings && on.is_none() => now,
        None => match on.unwrap_or(now == H::None) {
            false => H::None,
            true if now == H::None => H::Transparent,
            true => now,
        },
    };
    if refresh && next == H::None {
        return Err(format!("{ID}: choose a highlight to refresh"));
    }
    if let Some(value) = preset {
        app.ui.flattener_preset = value;
    }
    // Turning Auto Refresh on also takes back an earlier Cancel.
    let resumed = auto == Some(true) && !app.ui.flattener_auto_refresh;
    app.ui.flattener_auto_refresh = auto.unwrap_or(app.ui.flattener_auto_refresh);
    app.ui.flattener_ignore_overrides = ignore.unwrap_or(app.ui.flattener_ignore_overrides);
    app.ui.flattener_highlight = next;
    if next != H::None && (now == H::None || resumed) {
        app.flattener_preview.wake();
    }
    if cancel {
        preview::cancel(app);
    }
    if refresh {
        preview::refresh(app).map_err(|e| format!("{ID}: {e}"))?;
    }
    let progress = app.flattener_preview.progress().map(|(done, total)| json!({"done": done, "total": total}));
    Ok(json!({
        "on": next != H::None,
        "highlight": next.key(),
        "preset": app.ui.flattener_preset,
        "settings": preview::choice(app).settings,
        "autoRefresh": app.ui.flattener_auto_refresh,
        "ignoreSpreadOverrides": app.ui.flattener_ignore_overrides,
        "state": preview::status(app).id(),
        "progress": progress,
    }))
}

/// The stored form of preset `v` of the command: "" follows Export PDF, "none" is no preset, unless
/// a preset has that name.
fn preset_value(app: &DesignApp, v: &Value) -> Result<String, String> {
    let known = |name: &str| engine::choice(&app.session, name);
    v.as_str().and_then(|name| known(name).or_else(|| [NO_PRESET, "none"].contains(&name).then(|| NO_PRESET.to_owned()))).ok_or_else(|| {
        let names: Vec<String> = engine::choices(&app.session).into_iter().map(|(value, _)| value).collect();
        format!("{ID}: unknown preset {v} (\"\" to follow Export PDF, none, {})", names.join(", "))
    })
}

/// What the highlight shows, in a line under the choices.
fn describe(mode: H) -> &'static str {
    match mode {
        H::None => "Pick what to highlight on the canvas.",
        H::Transparent => "Objects that use opacity, blending, effects or knockout.",
        H::Affected => "Every object flattening changes: the transparent objects and what lies under them.",
        H::Rasterized => "Areas that become pictures.",
        H::ComplexRegions => "Areas that become pictures because cutting them into vector pieces takes more than the preset's balance allows.",
        H::Graphics => "Placed graphics that flattening changes.",
        H::OutlinedStrokes => "Objects whose strokes become filled outlines.",
        H::OutlinedText => "Objects whose text becomes outlines.",
        H::RasterFill => "Objects whose text or strokes are drawn into pictures.",
        H::Eps => "Placed EPS files that flattening changes.",
    }
}

/// What flattening does to document spread `si`.
fn summary(app: &DesignApp, lang: &str, si: usize) -> Option<String> {
    let p = preview::shown(app, preview::current(app).as_ref(), si)?.preview;
    let f = &p.flattening;
    Some(if p.flatten == Some(SpreadFlatten::None) && !f.flattened {
        tr(lang, "This spread ignores transparency (Spread Flattening: None).").to_owned()
    } else if f.settings.is_none() {
        tr(lang, "No preset: transparency stays live; nothing is flattened.").to_owned()
    } else if !f.flattened {
        tr(lang, "Nothing on this spread is flattened.").to_owned()
    } else {
        tr(lang, "On this spread: pictures: {pictures}; vector pieces: {pieces}; affected objects: {objects}.")
            .replace("{pictures}", &f.rasterized().count().to_string())
            .replace("{pieces}", &f.vector_pieces().to_string())
            .replace("{objects}", &f.affected_objects().to_string())
    })
}

/// The lines under the summary: how the preview and an export with the current settings can differ.
fn notes(app: &DesignApp, choice: &preview::Choice) -> Vec<String> {
    let lang = app.ui.language.as_str();
    let mut out = Vec::new();
    if let Some(name) = &choice.missing {
        out.push(tr(lang, "Flattener preset {name} no longer exists.").replace("{name}", name));
    }
    if app.ui.flattener_highlight == H::None {
        return out;
    }
    let mut say = |text: &str| out.push(tr(lang, text).to_owned());
    say("Highlights estimate what export does; the exported file is exact.");
    let export = &app.ui.pdf_export;
    let x1a = export.standard == "x1a";
    let rgb = app.session.active().is_some_and(|st| st.doc.settings.blend_space == BlendSpace::Rgb);
    if rgb {
        say(
            "This document blends in RGB: every transparent area becomes a picture, and the preset's balance, outline and clipping settings have no effect.",
        );
        if x1a || export.standard == "x4" {
            say("PDF/X export flattens in inks instead, so its result differs.");
        }
    } else if export.standard == "a2b" || export.destination == designcraft_color::cms::SRGB {
        say("PDF export blends in RGB with the current settings: there every transparent area becomes a picture.");
    }
    let value = crate::flattener_choice::export_value(app);
    if value.is_empty() && !x1a {
        say("PDF export keeps transparency with the current settings; this shows what the preset would flatten.");
    } else if !choice.follows_export && !value.is_empty() && value != app.ui.flattener_preset {
        say("PDF export uses another preset with the current settings.");
    }
    let has_overrides = app.session.active().is_some_and(|st| st.doc.spreads.iter().any(|sp| sp.flatten.is_some()));
    if has_overrides && export.ignore_spread_overrides != app.ui.flattener_ignore_overrides {
        say(if export.ignore_spread_overrides { "Export PDF ignores spread overrides." } else { "Export PDF follows spread overrides." });
    }
    out
}

/// The panel.
pub fn show(app: &mut DesignApp, ui: &mut egui::Ui) {
    let lang = app.ui.language.clone();
    let tr = |s: &'static str| tr(&lang, s).to_owned();
    let note = |ui: &mut egui::Ui, text: String| {
        Text::new(text).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
    };
    if app.session.active().is_none() {
        note(ui, tr("Open a document to preview flattening."));
        return;
    }
    let mode = app.ui.flattener_highlight;
    let choice = preview::choice(app);
    let spread = match crate::canvas::current_spread(app) {
        Some(SpreadRef::Doc(si)) => Some(si),
        _ => None,
    };
    let on = mode != H::None;
    let state = preview::status(app);
    let failure = spread.filter(|_| on).and_then(|si| preview::failure(app, si));
    let summary = spread.filter(|_| on).and_then(|si| summary(app, &lang, si));
    let notes = notes(app, &choice);
    let rows = spread.filter(|_| on).map(|si| preview::rows(app, si)).unwrap_or_default();
    let progress = app.flattener_preview.progress();
    let (auto, ignore) = (app.ui.flattener_auto_refresh, app.ui.flattener_ignore_overrides);
    let selected = app.session.active().map(|st| st.selection.items.clone()).unwrap_or_default();

    let mut run = None;
    let mut open = false;
    let mut picked = None;
    let running = progress.is_some();
    // A flyout runs the panel hidden first, to measure it: that run takes no input and remembers nothing.
    let measuring = ui.is_sizing_pass() || measure::active(ui.ctx());
    let ctx = ui.ctx().clone();
    let panel = Stack::new().id_salt("flattener").fill_width();
    let ((), stops) = focus::stops_in(&ctx, || {
        panel.show(ui, |ui, _| {
            let label = tr("Highlight");
            let entries: Vec<_> = H::ALL.iter().enumerate().map(|(i, h)| Entry::new(i, crate::i18n::tr(&lang, h.2).to_owned())).collect();
            let at = H::ALL.iter().position(|h| h.0 == mode).unwrap_or(0);
            Field::new(label.clone()).id_salt("flattener_highlight_field").sizing(Sizing::FillWidth).show(ui, |ui, _| {
                let out = Select::new(label.clone(), Bind::given(at), &entries).id_salt("flattener_highlight").show(ui);
                if let Some(h) = out.events.committed().copied().filter(|i| *i != at).and_then(|i| H::ALL.get(i)) {
                    run = Some(json!({"highlight": h.1}));
                }
            });
            let mut check = |ui: &mut egui::Ui, label: &'static str, key: &str, now: bool| {
                let out = Checkbox::new(Bind::given(now)).label(tr(label)).id_salt(("flattener", label)).show(ui);
                if let Some(next) = out.events.committed().copied().filter(|next| *next != now) {
                    run = Some(json!({key: next}));
                }
            };
            check(ui, "Auto Refresh Highlight", "autoRefresh", auto);

            let (text, key) = if running { ("Cancel", "cancel") } else { ("Refresh", "refresh") };
            Row::new().id_salt("flattener_refresh").wrap(true).show(ui, |ui, _| {
                // One button, so the focus stays on it when a refresh starts and ends.
                let out = Button::new(tr(text)).id_salt("flattener_refresh_button").enabled(running || on).show(ui);
                // A press is for the action the button named when it began: a refresh that ends under a press on Cancel
                // isn't started again.
                let named = egui::Id::unique("flattener_refresh_named");
                if out.clicked() && ui.data(|d| d.get_temp::<bool>(named)) == Some(running) {
                    run = Some(json!({key: true}));
                }
                if !measuring && !out.held {
                    ui.data_mut(|d| d.insert_temp(named, running));
                }
                if let Some((done, total)) = progress {
                    let said = tr("Spread {n} of {total}")
                        .replace("{n}", &done.saturating_add(1).min(total).to_string())
                        .replace("{total}", &total.to_string());
                    Progress::new(done as f32 / total.max(1) as f32).label(said.clone()).show(ui);
                    Text::new(said).role(TypeRole::Caption).show(ui);
                }
            });

            let name = if choice.follows_export { tr("Preset: {name} (same as Export PDF)") } else { tr("Preset: {name}") };
            Text::new(name.replace("{name}", &choice.name)).sizing(Sizing::FillWidth).show(ui);
            open |= Button::new(tr("Choose Preset…")).id_salt("flattener_choose_preset").show(ui).clicked();
            let mut check = |ui: &mut egui::Ui, label: &'static str, key: &str, now: bool| {
                let out = Checkbox::new(Bind::given(now)).label(tr(label)).id_salt(("flattener", label)).show(ui);
                if let Some(next) = out.events.committed().copied().filter(|next| *next != now) {
                    run = Some(json!({key: next}));
                }
            };
            check(ui, "Ignore Spread Overrides", "ignoreSpreadOverrides", ignore);

            if on {
                let state = match state {
                    Status::Current => "Current",
                    Status::OutOfDate => "Out of date",
                    Status::Refreshing => "Refreshing",
                };
                Text::new(tr(state)).role(TypeRole::BodyStrong).sizing(Sizing::FillWidth).show(ui);
            }
            note(ui, tr(describe(mode)));
            if let Some(e) = &failure {
                Text::new(tr("Flattener preview failed: {reason}").replace("{reason}", e))
                    .tone(craft_theme::variant::Tone::Bad)
                    .sizing(Sizing::FillWidth)
                    .show(ui);
            }
            for text in summary.iter().chain(&notes) {
                note(ui, text.clone());
            }
            if !rows.rows.is_empty() {
                picked = picked.or(object_list(ui, tr("Highlighted objects"), &rows, &selected));
                if rows.more > 0 {
                    note(ui, tr("and {n} more").replace("{n}", &rows.more.to_string()));
                }
            }
        });
    });

    // Escape in the panel stops a refresh, and nothing else. The runtime keeps the key from egui's input.
    if running && !measuring && stops.focused && with_window_intents(&ctx, crate::i18n::is_rtl(&lang), |keys| keys.take(Intent::Cancel)) {
        run = Some(json!({"cancel": true}));
    }
    if let Some(p) = run
        && let Err(e) = app.run(ID, p)
    {
        app.status_error("Flattener Preview", e);
    }
    if open {
        crate::flattener_preview_dialog::open(app);
    }
    if let Some((id, on_spread)) = picked {
        if on_spread {
            let _ = app.run("selection.set", json!({"ids": [id.0]}));
        } else {
            app.status(tr("This object is on a parent page: open the parent to select it."));
        }
    }
}

struct Names<'a>(&'a Rows);

impl craft_behavior::DisplayOrder<usize> for Names<'_> {
    fn len(&self) -> usize {
        self.0.rows.len()
    }
    fn key(&self, at: usize) -> usize {
        at
    }
    fn index_of(&self, key: &usize) -> Option<usize> {
        (*key < self.0.rows.len()).then_some(*key)
    }
    fn text(&self, at: usize) -> Option<std::borrow::Cow<'_, str>> {
        self.0.rows.get(at).map(|row| std::borrow::Cow::Borrowed(row.1.as_str()))
    }
}
impl craft_behavior::ItemSource<usize> for Names<'_> {}

/// The highlighted objects, which the canvas marks without a node of their own for screen readers.
/// Returns the one clicked, or chosen with Enter or Space, and whether it is on the spread itself.
fn object_list(ui: &mut egui::Ui, label: String, rows: &Rows, selected: &[designcraft_doc::ItemId]) -> Option<(designcraft_doc::ItemId, bool)> {
    use craft_behavior::Selection;
    let at = match selected {
        [one] => rows.rows.iter().position(|(id, ..)| id == one),
        _ => None,
    };
    let out = List::<usize>::new(label)
        .id_salt("flattener_objects")
        .select(SelectMode::Single)
        .activate(ActivateOn::Click)
        // The arrows move through the list; a click, Enter or Space selects the object.
        .arrows_select(false)
        .space(craft_ui_widgets::contract::SpaceAction::ActivateLead)
        .allow_empty(true)
        .natural_height(true)
        .sizing(Sizing::FillWidth)
        .selection(Bind::given(at.map(Selection::single).unwrap_or_default()))
        .show_items(ui, &Names(rows), &mut |key, _| rows.rows.get(*key).map_or_else(ListRow::spacer, |row| ListRow::new(row.1.clone())));
    out.events.into_iter().find_map(|event| match event {
        CollectionEvent::Activate(key) => rows.rows.get(key).map(|(id, _, on_spread)| (*id, *on_spread)),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    use crate::DesignApp;
    use crate::state::FlattenerHighlight as H;

    fn panel(app: DesignApp) -> Harness<'static, DesignApp> {
        let mut h = crate::test_window::builder::<DesignApp>().with_size(egui::vec2(320.0, 600.0)).build_ui_state(
            |ui, app: &mut DesignApp| {
                let id = egui::Id::unique("test_fonts");
                if ui.data(|d| d.get_temp::<bool>(id)).is_none() {
                    crate::theme::install_fonts(ui.ctx(), "");
                    ui.data_mut(|d| d.insert_temp(id, true));
                    return;
                }
                super::show(app, ui);
            },
            app,
        );
        h.run_steps(3);
        h
    }

    fn pick(h: &mut Harness<'static, DesignApp>, select: &str, option: &str) {
        h.get_by_role_and_label(Role::ComboBox, select).click();
        h.run_steps(3);
        h.get_by_role_and_label(Role::ListBoxOption, option).click();
        h.run_steps(3);
    }

    /// The panel's choice runs `view.flattenerPreview`, so View › Flattener Preview shows what the
    /// panel picked and turns it off; the menu item turns it on again as objects that involve
    /// transparency. Changing another setting leaves the highlight as it is.
    #[test]
    fn the_panel_and_the_view_menu_drive_one_highlight() {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        let mut h = panel(app);
        pick(&mut h, "Highlight", "All Rasterized Regions");
        let app = h.state_mut();
        app.run("view.flattenerPreview", json!({"preset": "low", "autoRefresh": false})).unwrap();
        assert_eq!(app.ui.flattener_highlight, H::Rasterized);
        assert_eq!(crate::menus::checked(app, "view.flattenerPreview", &json!({})), Some(true));
        app.run("view.flattenerPreview", json!({})).unwrap();
        assert_eq!(app.ui.flattener_highlight, H::None);
        let r = app.run("view.flattenerPreview", json!({})).unwrap();
        assert_eq!((app.ui.flattener_highlight, r["highlight"].as_str()), (H::Transparent, Some("transparent")));
        assert!(app.run("view.flattenerPreview", json!({"highlight": "everything"})).is_err());
    }

    /// Refresh by keyboard in the real window, where the panel is a flyout: the button keeps the focus while it is
    /// Cancel and when it is Refresh again, for a refresh of one spread and of many, ended and cancelled. A press on
    /// Cancel that the refresh ends under starts no other.
    #[test]
    fn refresh_and_cancel_keep_the_focus() {
        use egui::Key;
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum End {
            Done,
            Key(Key),
            UnderPress,
        }
        for (pages, end) in [(1, End::Done), (8, End::Done), (8, End::Key(Key::Enter)), (8, End::Key(Key::Escape)), (8, End::UnderPress)] {
            let case = format!("{pages} pages, {end:?}");
            let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
            app.run("file.new", json!({"pages": pages, "facingPages": false, "width": 200, "height": 200})).unwrap();
            app.run("window.panel", json!({"panel": "flattener"})).unwrap();
            app.run("view.flattenerPreview", json!({"highlight": "affected", "autoRefresh": false})).unwrap();
            let mut h = crate::test_window::open(app, egui::vec2(1440.0, 900.0));
            let app = &mut h.state_mut().app;
            let view = crate::state::View { zoom: 0.1, origin: designcraft_geom::Point::new(-500.0, -500.0), ..Default::default() };
            app.views.insert(app.session.active().unwrap().uid, view);
            h.run_steps(3);
            h.get_by_role_and_label(Role::Button, "Refresh").focus();
            h.run_steps(2);
            assert!(h.get_by_role_and_label(Role::Button, "Refresh").is_focused(), "{case}: before");

            h.key_press(Key::Enter);
            h.run_steps(1);
            if pages > 1 {
                assert_eq!(h.state().app.flattener_preview.progress().map(|p| p.1), Some(pages), "{case}");
                assert!(h.get_by_role_and_label(Role::Button, "Cancel").is_focused(), "{case}: while it runs");
            }
            match end {
                End::Done => h.run_steps(12),
                End::Key(key) => {
                    h.key_press(key);
                    h.run_steps(1);
                }
                End::UnderPress => {
                    let at = h.get_by_role_and_label(Role::Button, "Cancel").rect().center();
                    h.hover_at(at);
                    h.drag_at(at);
                    h.run_steps(12);
                    h.drop_at(at);
                    h.run_steps(1);
                }
            }
            assert!(!h.state().app.flattener_preview.is_refreshing(), "{case}");
            assert!(h.get_by_role_and_label(Role::Button, "Refresh").is_focused(), "{case}: after");
            let state = h.state_mut().app.run("view.flattenerPreview", json!({"highlight": "affected"})).unwrap()["state"].clone();
            assert_eq!(state, if matches!(end, End::Key(_)) { "outOfDate" } else { "current" }, "{case}");
        }
    }
}
