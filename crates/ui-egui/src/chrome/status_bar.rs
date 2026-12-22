use super::{DesignApp, json, panels};

/// The widest a document tab grows, which the tab tests hold the tab strip to.
#[cfg(test)]
pub(super) const DOC_TAB_MAX_W: f32 = 260.0;

/// Draw bounded document tabs with active, dirty, preview and zoom state, plus activation and close actions.
pub fn doc_tabs(app: &mut DesignApp, ui: &mut egui::Ui) {
    framework::doc_tabs(app, ui);
}

/// Show the Preflight panel. An open Preflight flyout stays: `window.panel` would close it.
fn show_preflight(app: &mut DesignApp) {
    if app.ui.docking_flyout.as_deref() != Some("preflight")
        && let Err(e) = app.run("window.panel", json!({"panel": "preflight"}))
    {
        app.status(e);
    }
}

/// The background exports, left of the status message: the newest unfinished one's progress and how many there are.
/// Clicking it opens Background Tasks. They belong to the session, so it shows with no document open too.
fn export_indicator(app: &mut DesignApp, ui: &mut egui::Ui) {
    let Some((fraction, label)) = crate::export_jobs::indicator(app) else { return };
    let response = ui.add(egui::ProgressBar::new(fraction).desired_width(140.0).desired_height(12.0).text(label));
    let name = crate::i18n::tr(&app.ui.language, "Background Tasks").to_owned();
    let open = ui.interact(response.rect, ui.scope_id().with("exports_open"), egui::Sense::click());
    open.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    if open.clicked() {
        let _ = app.run("app.panel.backgroundTasks", serde_json::json!({}));
    }
    ui.add_space(8.0);
}

pub fn status_bar(app: &mut DesignApp, ui: &mut egui::Ui) {
    framework::status_bar(app, ui);
}

/// The document tabs and the status bar on the framework's components: the same commands, the same page box and
/// Preflight menu, and the same refusal to run anything for a click that a longer press turns into something else.
mod framework {
    use super::{DesignApp, export_indicator, json, panels};
    use crate::widgets::color_drag::{ColorDrag, copy_rows, refuse_rows_behind};
    use craft_behavior::{SelectionChange, keyed};
    use craft_ui_widgets::bars::{Bar, BarKind};
    use craft_ui_widgets::buttons::{Button, IconButton};
    use craft_ui_widgets::contract::{
        Bind, CollectionEvent, DropKind, DropPlace, Entry, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Sizing, Trigger,
    };
    use craft_ui_widgets::display::{Divider, Picture, Shade, Text};
    use craft_ui_widgets::list::ThumbAspect;
    use craft_ui_widgets::menu::{Menu, MenuItem};
    use craft_ui_widgets::pickers::Select;
    use craft_ui_widgets::primitives::IconSpec;
    use craft_ui_widgets::runtime::drag::{dragging, ended_with};
    use craft_ui_widgets::runtime::env::{Label, UnitKind};
    use craft_ui_widgets::style::{TypeRole, Variant};
    use craft_ui_widgets::tabs::{Tab, TabStrip};
    use craft_ui_widgets::text::{NumberField, NumberPick};
    use designcraft_doc::presets::same_name;
    use designcraft_engine::cmd::preflight::{resolved, working_name};
    use std::borrow::Cow;

    /// Zoom percentage bounds, matching `canvas::view`'s `0.05..=40.0` clamp.
    const ZOOM_MIN_PERCENT: f64 = 5.0;
    const ZOOM_MAX_PERCENT: f64 = 4000.0;
    /// Zoom presets listed in the status bar's dropdown (percent).
    const ZOOM_PRESETS: &[f64] = &[5.0, 12.5, 25.0, 50.0, 75.0, 100.0, 200.0, 400.0, 800.0, 1600.0];

    /// An open document as its tab shows it.
    struct DocTab {
        uid: u64,
        epoch: u64,
        label: String,
        close: String,
        modified: bool,
    }

    /// The document tab strip: a tab per document with its title, the zoom of the view and the unsaved mark, the close
    /// button, and the overflow menu the strip has when the tabs run past its end. Swatch rows dragged from the active
    /// document's Swatches list drop on another document's tab, which copies them there.
    pub(super) fn doc_tabs(app: &mut DesignApp, ui: &mut egui::Ui) {
        let lang = app.ui.language.clone();
        let tr = |s: &str| crate::i18n::tr(&lang, s).to_string();
        let zoom = app.view().map(|v| v.zoom).unwrap_or(1.0);
        let active = app.session.active_index();
        let preview = app.ui.screen_mode == crate::ScreenMode::Preview;
        let docs: Vec<DocTab> = app
            .session
            .documents()
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let title = d.title();
                // The view-mode suffix only in Preview (InDesign shows its GPU mode there).
                let suffix = if Some(i) == active && preview { " [Preview]" } else { "" };
                DocTab {
                    uid: d.uid,
                    epoch: d.identity_epoch,
                    label: format!("{} @ {:.0}%{suffix}", crate::rtl::isolate(&title), zoom * 100.0),
                    close: format!("{} {title}", tr("Close")),
                    modified: d.is_dirty(),
                }
            })
            .collect();
        let shown_doc = active.and_then(|i| docs.get(i)).map(|d| (d.uid, d.epoch));
        // The strip's band: the framework's `TabStrip` has no look of its own ("its row is as high as its tabs"), so the
        // host paints it, as main's own code did with the tab-strip colour and a rule along its bottom edge. A `Frame`
        // paints its fill behind what it shows and takes no margin of its own here, so the band is exactly the strip's
        // height and the tabs sit in it rather than below it.
        let t = crate::theme::Tokens::get(ui.ctx());
        let band = egui::Frame::NONE.fill(t.tab_strip).show(ui, |ui| {
            let source = keyed(&docs, |d: &DocTab| d.uid).with_text(|d| Cow::Borrowed(d.label.as_str()));
            let mut strip = TabStrip::new(tr("Documents")).can_close(|_: &u64| true);
            if let Some((uid, _)) = shown_doc {
                strip = strip.shown(uid);
            }
            // The strip shows a tab that a drag it doesn't take rests on. Swatch rows are copied from the active document,
            // so while they are dragged from it the strip takes them and it stays in front.
            let rows = dragging::<ColorDrag>(ui.ctx()).is_some_and(|(drag, _)| drag.rows_source().is_some() && drag.rows_source() == shown_doc);
            if rows {
                strip = strip.takes_drop(DropKind::new(DropPlace::Onto, |drag: &ColorDrag, at| {
                    at.key().is_some_and(|over| drag.rows_source().is_some_and(|(uid, _)| uid != *over))
                }));
            }
            strip.show_items(ui, &source, &mut |key, _| {
                let Some(doc) = docs.iter().find(|d| d.uid == *key) else { return Tab::new(Label::default()).closable(false) };
                let tab = Tab::new(doc.label.clone()).close_label(doc.close.clone());
                if doc.modified { tab.modified() } else { tab }
            })
        });
        let shown = band.inner;
        // The rule along the band's bottom edge, in the border colour, as main's strip had it.
        ui.painter().line_segment([band.response.rect.left_bottom(), band.response.rect.right_bottom()], egui::Stroke::new(1.0, t.border));
        let index_of = |uid: u64| docs.iter().position(|d| d.uid == uid);
        let mut show_doc: Vec<u64> = Vec::new();
        for event in shown.response.events {
            match event {
                CollectionEvent::Selection { change: SelectionChange::Set(keys), .. } => show_doc.extend(keys.last().copied()),
                // A click on the tab already shown brings its document forward, over the start screen.
                CollectionEvent::Picked { key, .. } => show_doc.push(key),
                CollectionEvent::Dropped { at, payload, .. } => {
                    if let Some(drag) = payload.get::<ColorDrag>()
                        && let Some(to) = at.key().and_then(|uid| docs.iter().find(|d| d.uid == *uid))
                    {
                        copy_rows(app, drag, (to.uid, to.epoch));
                    }
                }
                _ => {}
            }
        }
        for uid in show_doc {
            activate(app, index_of(uid));
        }
        for uid in shown.closed {
            if let Some(i) = index_of(uid) {
                crate::menus::close_document(app, Some(i));
            }
        }
        if let Some(uid) = shown.picked {
            activate(app, index_of(uid));
        }
        // Rows whose document left the front during the drag, by a key or a script: no tab took them.
        if let Some(end) = ended_with::<ColorDrag>(ui.ctx(), ui.layer_id())
            && end.op.is_none()
            && band.response.rect.contains(end.at)
        {
            refuse_rows_behind(app, &end.payload);
        }
    }

    /// Shows the document at `index` of the tabs, over the start screen too.
    fn activate(app: &mut DesignApp, index: Option<usize>) {
        app.home_over = None;
        if let Some(i) = index {
            let _ = app.run("file.activate", json!({"index": i}));
        }
    }

    /// What a pass of the status bar asks for.
    enum Ask {
        Zoom(f64),
        Page(usize),
        PageBox(usize),
        PreflightOn(bool),
        PreflightForAll,
        PreflightProfile(panels::preflight::ProfileAsk),
        Preflight,
    }

    pub(super) fn status_bar(app: &mut DesignApp, ui: &mut egui::Ui) {
        let t = crate::theme::Tokens::get(ui.ctx());
        let lang = app.ui.language.clone();
        let tr = |s: &str| crate::i18n::tr(&lang, s).to_string();
        let has_doc = app.session.active().is_some();
        let view_key = app.view_key();
        let zoom = app.view().map(|v| v.zoom).unwrap_or(1.0);
        let pages = app.session.active().map(|d| d.doc.page_count()).unwrap_or(1);
        let cur = crate::canvas::current_page(app).unwrap_or(0);
        let page_box = crate::canvas::page_box(app);
        let live_preflight = crate::preflight_worker::live(app);
        let for_all = app.session.prefs.preflight.enable_for_all;
        let profile = resolved(&app.session);
        let profile_caption = if profile.unreadable.is_some() {
            tr("{name} (the document's own can't be read) ▾").replace("{name}", &profile.name)
        } else if same_name(&profile.name, &working_name(&app.session)) {
            tr("{name} (working) ▾").replace("{name}", &profile.name)
        } else {
            format!("{} ▾", profile.name)
        };
        let errors = if has_doc { panels::preflight_errors(app, ui.ctx()) } else { None };
        let status = crate::panels::color_theme::hover_text(app).unwrap_or(&app.ui.status).to_owned();
        let proof = crate::soft_proof::status_label(app);
        let mut asks: Vec<Ask> = Vec::new();
        let preflight_count = if !live_preflight {
            format!("{} ▾", tr("Off"))
        } else {
            match errors {
                // The active document's first check hasn't ended.
                None => format!("{} ▾", tr("Checking")),
                Some(0) => format!("{} ▾", tr("No errors")),
                Some(n) => {
                    format!(
                        "{} ▾",
                        crate::i18n::count_label(&lang, if n == 1 && !crate::i18n::category_first(&lang) { "error" } else { "errors" }, n)
                    )
                }
            }
        };
        // The bar is as tall as its small controls: a panel given less (the native bar's 17 pt) hides members that don't fit it whole.
        egui::Panel::bottom("status_bar").frame(egui::Frame::NONE).resizable(false).show(ui, |ui| {
            Bar::new(tr("Status"), BarKind::Status).show(ui, |ui, _| {
                if !has_doc {
                    // The exports belong to the session, not to a document: they stay visible and
                    // openable from the bar while every document is closed.
                    export_indicator(app, ui);
                    Text::new(status.clone()).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
                    return;
                }
                let zoom_label = tr("Zoom");
                let zoom_presets: Vec<Entry<NumberPick>> = ZOOM_PRESETS.iter().map(|&p| Entry::new(NumberPick::Number(p), format!("{p}%"))).collect();
                let mut zoom_field = NumberField::new(zoom_label, Bind::given(Some(zoom * 100.0)))
                    .id_salt("status_zoom")
                    .unit_kind(UnitKind::Percent)
                    .range(ZOOM_MIN_PERCENT..=ZOOM_MAX_PERCENT)
                    .max_decimals(2)
                    .presets(&zoom_presets)
                    .select_on_focus()
                    .sizing(Sizing::Content);
                if let Some(key) = view_key {
                    zoom_field = zoom_field.edit_target(key);
                }
                let zoom_out = zoom_field.show(ui);
                let next_zoom = match (zoom_out.edit.events.committed().copied(), zoom_out.preset) {
                    (Some(Some(v)), _) if v.is_finite() && v > 0.0 => Some(v),
                    (_, Some(NumberPick::Number(v))) if v.is_finite() && v > 0.0 => Some(v),
                    _ => None,
                };
                if let Some(percent) = next_zoom {
                    asks.push(Ask::Zoom((percent / 100.0).clamp(0.05, 40.0)));
                }
                Divider::vertical().show(ui);
                let nav = |ui: &mut egui::Ui, glyph: &'static str, label: &str| {
                    IconButton::new(IconSpec::svg(crate::icons::id(glyph)))
                        .id_salt(("status_nav", glyph))
                        .label(label.to_owned())
                        .tooltip(label.to_owned())
                        .show(ui)
                        .clicked()
                };
                if nav(ui, "first", &tr("First Spread")) {
                    asks.push(Ask::Page(0));
                }
                if nav(ui, "prev", &tr("Previous Spread")) {
                    asks.push(Ask::Page(cur.saturating_sub(1)));
                }
                // The page box, as InDesign's: the page in view, or the parent while one is shown ("A-Parent"); its list
                // holds the pages, then the parents. It is a select, so its accessible value is the name shown.
                if let Some(b) = &page_box {
                    let entries: Vec<Entry<usize>> = b.names.iter().enumerate().map(|(i, nm)| Entry::new(i, nm.clone())).collect();
                    let picked =
                        Select::new(tr("Page"), Bind::given(b.current), &entries).id_salt("status_page").show(ui).events.committed().copied();
                    if let Some(i) = picked {
                        asks.push(Ask::PageBox(i));
                    }
                }
                if nav(ui, "next", &tr("Next Spread")) {
                    asks.push(Ask::Page((cur + 1).min(pages.saturating_sub(1))));
                }
                if nav(ui, "last", &tr("Last Spread")) {
                    asks.push(Ask::Page(pages.saturating_sub(1)));
                }
                Divider::vertical().show(ui);
                asks.extend(panels::preflight::profile_menu(app, ui, &profile, &profile_caption, "status_profile").map(Ask::PreflightProfile));
                // Preflight: overset text is an error.
                Picture::painter("", ThumbAspect::SQUARE, move |cx, rect| {
                    panels::preflight::dot(&cx.painter, &t, rect.center(), errors, live_preflight);
                })
                .id_salt("status_preflight_light")
                .show(ui);
                // As in InDesign, the count opens a menu that leads to the Preflight panel; a double click shows the panel
                // straight away.
                let count_label = tr("Preflight");
                let count =
                    Button::new(count_label.clone()).painted(preflight_count.clone()).id_salt("status_preflight").variant(Variant::GHOST).show(ui);
                if count.clicks >= 2 {
                    asks.push(Ask::Preflight);
                }
                let _ = Menu::new(count_label).id_salt("status_preflight_menu").opened_by(&count.response, Trigger::Click).show(ui, |ui, _| {
                    if MenuItem::new(tr("Preflight Document")).id_salt("preflight_on").check(live_preflight).show(ui).ran {
                        asks.push(Ask::PreflightOn(!live_preflight));
                    }
                    if MenuItem::new(tr("Enable Preflight for All Documents")).id_salt("preflight_enable").check(for_all).show(ui).ran {
                        asks.push(Ask::PreflightForAll);
                    }
                    Divider::horizontal().show(ui);
                    if MenuItem::new(tr("Define Profiles…")).id_salt("preflight_define").show(ui).ran {
                        asks.push(Ask::PreflightProfile(panels::preflight::ProfileAsk::Define));
                    }
                    if MenuItem::new(tr("Preflight Panel…")).id_salt("preflight_panel").show(ui).ran {
                        asks.push(Ask::Preflight);
                    }
                });
                if let Some(proof) = &proof {
                    Divider::vertical().show(ui);
                    Text::new(proof.clone()).role(TypeRole::Caption).show(ui);
                    Divider::vertical().show(ui);
                }
                // Background exports' progress, left of the status message.
                export_indicator(app, ui);
                Text::new(status.clone()).role(TypeRole::Caption).shade(Shade::Muted).sizing(Sizing::FillWidth).show(ui);
            });
        });
        for ask in asks {
            match ask {
                Ask::Zoom(p) => {
                    let _ = app.run("view.zoom", json!({"zoom": p}));
                }
                Ask::Page(i) => crate::canvas::go_to_page(app, i),
                Ask::PageBox(i) => {
                    if let Some(b) = &page_box {
                        crate::canvas::page_box_go(app, b, i);
                    }
                }
                Ask::PreflightOn(on) => {
                    let _ = app.run("preflight.setOn", json!({"on": on}));
                }
                Ask::PreflightForAll => {
                    let _ = app.run(panels::preflight::FOR_ALL_COMMAND, json!({}));
                }
                Ask::PreflightProfile(ask) => panels::preflight::run_profile_ask(app, ask),
                Ask::Preflight => {
                    // A double click on the count shows the panel at once and leaves no menu open behind it (the first click
                    // opened it; the second would close it, but the click that shows the panel is the one the menu keeps).
                    craft_ui_widgets::runtime::overlay::close_popups(ui.ctx());
                    super::show_preflight(app);
                }
            }
        }
    }
}
