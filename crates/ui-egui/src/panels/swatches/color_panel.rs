//! The Color panel.

use craft_color_ui::ui::{ColorWheel, WheelInner};
use craft_theme::{ColorModel, HsbModel, ModelValues, Srgba};
use craft_ui_widgets::buttons::{Button, IconButton};
use craft_ui_widgets::choice::Segmented;
use craft_ui_widgets::contract::{Bind, Entry, PopupKind, Props as _, Show as _, ShowContainer as _, Sizing, Trigger};
use craft_ui_widgets::display::{Divider, Elide, Shade, Text};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::menu::{Menu, MenuItem};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::runtime::env::UnitKind;
use craft_ui_widgets::text::NumberField;
use craft_ui_widgets::value_drag::Slider;
use designcraft_color::Color;
use egui::Ui;
use serde_json::json;

use crate::DesignApp;
use crate::color_entry::{ColorEntry, EntryEdit, EntryMode, EntryOptions, EntryOutput, color_bar, mode_select, screen_color};
use crate::gradient_stop::{RampSel, Target, color_stop, stops_json, track};
use crate::i18n::tr;
use crate::widgets::fill_stroke::FillStrokeProxy;
use crate::widgets::gradient_edit::Mark;
use crate::widgets::stop_color::StopPaint;

/// The colour models of the Color panel, as its mode combo and its menu list them.
const MODES: [EntryMode; 4] = [EntryMode::Cmyk, EntryMode::Rgb, EntryMode::Hsb, EntryMode::Lab];

/// The Color panel's colour model: the one last chosen, else CMYK for a print document and RGB for others.
pub(crate) fn panel_mode(app: &DesignApp) -> EntryMode {
    EntryMode::parse(&app.ui.color_panel_mode).filter(|m| MODES.contains(m)).unwrap_or_else(|| {
        let print = app.session.active().is_none_or(|d| d.doc.settings.intent == designcraft_doc::Intent::Print);
        if print { EntryMode::Cmyk } else { EntryMode::Rgb }
    })
}

/// `app.colorEntryMode {mode?}`: the panel's colour model by name, or the next one.
pub(crate) fn set_mode(app: &mut DesignApp, mode: Option<&str>) -> Result<serde_json::Value, String> {
    let mode = match mode {
        None | Some("next") => panel_mode(app).next(),
        Some(id) => EntryMode::parse(id).filter(|m| MODES.contains(m)).ok_or_else(|| format!("unknown mode {id} (cmyk, rgb, hsb, lab or next)"))?,
    };
    app.ui.color_panel_mode = mode.id().to_owned();
    Ok(json!({"mode": mode.id()}))
}

/// What the panel's edits colour now: the document, what is selected in it, fill or stroke, text or container, the edges
/// chosen for a cell stroke, and the gradient's stop.
fn edit_target(app: &DesignApp, stroke: bool, stop: Option<Mark>) -> egui::Id {
    let selected = app.session.active().map(|st| {
        let s = &st.selection;
        (st.uid, st.identity_epoch, format!("{:?}", (&s.items, s.content, &s.text, &s.cells, &s.anchored)))
    });
    let edges = crate::panels::colors_affect_cells(app).then(|| crate::panels::cell_stroke_edges(app).to_string());
    egui::Id::unique(("color-panel-target", selected, stroke, crate::panels::colors_affect_text(app), edges, stop))
}

/// The colour a slider of the panel is being dragged to and the frame it was in: the box in front shows it on the next.
const PREVIEW: &str = "color-panel-preview";

/// The Color panel: the Fill and Stroke boxes, Formatting Affects Container and Text, the tint of a named swatch, the
/// colour entry, the spectrum or wheel and Add to Swatches. Edits apply unnamed colours (`object.color`).
pub fn color_panel(app: &mut DesignApp, ui: &mut Ui) {
    let target = crate::panels::color_target_or_defaults(app);
    let lang = app.ui.language.clone();
    let Some((fill, fill_tint, stroke_sw, stroke_tint)) = target else {
        Text::new(tr(&lang, "Select an object or text to color its fill or stroke.").to_owned()).shade(Shade::Muted).show(ui);
        return;
    };
    let text = crate::panels::colors_affect_text(app);
    let Some(doc) = app.session.active().map(|d| d.doc.clone()) else { return };
    let stroke = app.ui.stroke_front;
    let preview: Option<(u64, Color)> = ui.data(|d| d.get_temp(egui::Id::unique(PREVIEW)));
    let preview = preview.filter(|(frame, _)| ui.ctx().cumulative_frame_nr() <= frame + 1).map(|(_, c)| c);
    let proxy = FillStrokeProxy::new(app, egui::Id::unique("color-panel-proxy")).preview(preview);
    let name = if stroke { stroke_sw.clone() } else { fill.clone() };
    // The row spans the panel: the swatch's name takes the room the boxes and the buttons leave.
    let shown = Row::new().id_salt("color-panel-proxy").fill_width().show(ui, |ui, _| {
        let boxes = proxy.show(ui);
        let affects = crate::panels::affect_buttons(app, ui, "color-affects");
        Text::new(name.clone()).shade(Shade::Faint).elide(Elide::End).sizing(Sizing::FillWidth).show(ui);
        (boxes, affects, panel_menu(app, ui, can_add(&doc, &name, if stroke { stroke_tint } else { fill_tint })))
    });
    let (boxes, affects, menu) = shown.inner.unwrap_or_default();
    boxes.run(app);
    if let Some(on) = affects {
        let _ = app.run("app.formattingAffectsText", json!({"on": on}));
    }
    match menu {
        Some(MenuChoice::Run(id, params)) => {
            let _ = app.run(id, params);
        }
        Some(MenuChoice::Add) => add_to_swatches(app, &name, stroke),
        None => {}
    }
    // The box clicked this pass is the one edited from here on.
    let stroke = app.ui.stroke_front;
    let name = if stroke { stroke_sw.clone() } else { fill.clone() };
    let target = if stroke { "stroke" } else { "fill" };
    // A gradient: the stop selected in the Gradient panel, as InDesign's Color panel shows it.
    if !text && let Some(g) = designcraft_color::swatch::resolve_gradient(&doc.swatches, &name).cloned() {
        // Cells have no gradient strokes: a gradient swatch on a cell stroke has no stops to edit here, and its
        // stop edits must not reach the cells' fill.
        if stroke && crate::panels::colors_affect_cells(app) {
            let msg = tr(&lang, "Cell strokes can't be gradients: choose a color swatch for the stroke.");
            Text::new(msg.to_owned()).shade(Shade::Muted).show(ui);
            return;
        }
        gradient_stop(app, ui, &g, stroke);
        return;
    }
    let sw = doc.swatch(&name).cloned();
    let Some(c) = doc.resolve_color(&name, 1.0) else {
        // The hint names what is on screen: the wheel or the spectrum ramp.
        let hint = if app.ui.color_panel_wheel { "[None] — choose a colour on the wheel." } else { "[None] — choose a colour on the ramp." };
        Text::new(tr(&lang, hint).to_owned()).shade(Shade::Muted).show(ui);
        if let Some(m) = mode_select(ui, &lang, "color", &MODES, panel_mode(app)) {
            app.ui.color_panel_mode = m.id().to_owned();
        }
        spectrum_or_wheel(app, ui, stroke, None);
        return;
    };
    let edited = edit_target(app, stroke, None);
    let mixed_ink = sw.as_ref().is_some_and(|w| w.mixed.is_some());
    // A named swatch shows its tint; mixing its values makes an unnamed colour.
    if let Some(sw) = sw.as_ref().filter(|w| !w.locked && (mixed_ink || !w.hidden)) {
        let cur = f64::from(if stroke { stroke_tint } else { fill_tint }) * 100.0;
        let shown = Row::new().id_salt("color-tint").show(ui, |ui, _| {
            Text::new("T").show(ui);
            // The slider applies on release; the field applies a typed value, clamped, on a commit.
            // A tint that differs between the selected cells (NaN): the field is empty, the slider at full.
            // Both belong to the swatch and what it colours: an edit in progress ends without applying when either changes.
            let slid = Slider::new(Bind::given(if cur.is_finite() { cur.round() } else { 100.0 }), 0.0..=100.0)
                .step(1.0)
                .label(tr(&lang, "Tint").to_owned())
                .id_salt(("color_tint_slider", edited, &sw.name))
                .show(ui)
                .events
                .committed()
                .copied();
            let typed = NumberField::new(tr(&lang, "Tint").to_owned(), Bind::given(Some(cur).filter(|t| t.is_finite())))
                .id_salt(("color_tint", edited, &sw.name))
                .unit_kind(UnitKind::Percent)
                .range(0.0..=100.0)
                .fixed_decimals(0)
                .show(ui)
                .edit
                .events
                .committed()
                .copied()
                .flatten();
            slid.or(typed)
        });
        if let Some(v) = shown.inner.flatten().filter(|v| v.is_finite()) {
            let _ = crate::panels::apply_swatch(app, stroke, &sw.name, Some((v.clamp(0.0, 100.0) / 100.0) as f32));
        }
    }
    // A mixed ink is no colour of one model: its tint is all there is to set here, and its inks are in its options.
    if !mixed_ink {
        let options = EntryOptions { modes: &MODES, hex: true, bar: false, gamut: true, default_stop: false, id_salt: "color" };
        let entry = ColorEntry { color: c, mode: panel_mode(app), options, target: edited, tandem: app.ui.color_sliders_tandem, lang: &lang };
        let out = entry.show(ui);
        take(app, ui, out, stroke, |app, c| apply_color(app, json!(c), target));
        spectrum_or_wheel(app, ui, stroke, Some(c));
    }
    let addable = can_add(&doc, &name, if stroke { stroke_tint } else { fill_tint });
    if Button::new(tr(&lang, "Add to Swatches").to_owned()).id_salt("add-to-swatches").enabled(addable).show(ui).clicked() {
        add_to_swatches(app, &name, stroke);
    }
}

/// Whether Add to Swatches makes something of swatch `name` at `tint`: an unnamed colour becomes a swatch, a colour or
/// tint swatch below 100 % a tint swatch.
fn can_add(doc: &designcraft_doc::Document, name: &str, tint: f32) -> bool {
    use designcraft_color::SwatchKind;
    doc.swatch(name).is_some_and(|w| {
        w.hidden || tint < super::list::FULL_TINT && matches!(w.kind(), SwatchKind::Process | SwatchKind::Spot | SwatchKind::Black | SwatchKind::Tint)
    })
}

fn add_to_swatches(app: &mut DesignApp, name: &str, stroke: bool) {
    let Ok(mut params) = crate::panels::paint_params(app, stroke) else { return };
    params["swatch"] = json!(name);
    super::menu::execute(app, "swatch.addToSwatches", params);
}

/// What a row of the panel menu asks for.
enum MenuChoice {
    Run(&'static str, serde_json::Value),
    Add,
}

/// The panel menu: the colour models, Move Sliders in Tandem and Add to Swatches, on when `addable`; what the row that
/// ran asks for.
fn panel_menu(app: &DesignApp, ui: &mut Ui, addable: bool) -> Option<MenuChoice> {
    let lang = &app.ui.language;
    let (mode, tandem) = (panel_mode(app), app.ui.color_sliders_tandem);
    let name = tr(lang, "Color").to_owned();
    let opener = IconButton::new(IconSpec::svg(crate::icons::id("menu")))
        .id_salt("color-menu-opener")
        .label(name.clone())
        .tooltip(name.clone())
        .popup(PopupKind::Menu)
        .show(ui);
    let shown = Menu::new(name).id_salt("color-menu").opened_by(&opener, Trigger::Click).show(ui, |ui, _| {
        let mut ran = None;
        for m in MODES {
            if MenuItem::new(tr(lang, m.name()).to_owned()).id_salt(m.id()).radio_mark(m == mode).show(ui).ran {
                ran = Some(MenuChoice::Run("app.colorEntryMode", json!({"mode": m.id()})));
            }
        }
        Divider::horizontal().show(ui);
        if MenuItem::new(tr(lang, "Move Sliders in Tandem").to_owned()).id_salt("tandem").check(tandem).show(ui).ran {
            ran = Some(MenuChoice::Run("app.colorSlidersTandem", json!({"on": !tandem})));
        }
        Divider::horizontal().show(ui);
        if MenuItem::new(tr(lang, "Add to Swatches").to_owned()).id_salt("add-to-swatches").enabled(addable).show(ui).ran {
            ran = Some(MenuChoice::Add);
        }
        ran
    });
    shown.inner.flatten()
}

/// Does what the entry or the colour bar reported. `apply` colours what is in front (the stroke when `stroke`) and
/// says whether it did.
fn take(app: &mut DesignApp, ui: &Ui, out: EntryOutput, stroke: bool, apply: impl Fn(&mut DesignApp, Color) -> bool) {
    if let Some(m) = out.mode_changed {
        app.ui.color_panel_mode = m.id().to_owned();
    }
    if let Some(news) = out.announce {
        app.ui.status_announce = Some(news);
    }
    take_edit(app, ui, out.edit, stroke, apply);
    // Last: a command that ran may have written its own line.
    if let Some(status) = out.status {
        app.status(status);
    }
}

fn take_edit(app: &mut DesignApp, ui: &Ui, edit: Option<EntryEdit>, stroke: bool, apply: impl Fn(&mut DesignApp, Color) -> bool) {
    // A pick made away from the fields is said aloud.
    let (c, on_stroke, done) = match edit {
        None => return,
        Some(EntryEdit::Preview(c)) => {
            // Read before `data_mut`, which holds the context's lock.
            let frame = ui.ctx().cumulative_frame_nr();
            ui.data_mut(|d| d.insert_temp(egui::Id::unique(PREVIEW), (frame, c)));
            return;
        }
        Some(EntryEdit::Commit(c)) => {
            apply(app, c);
            return;
        }
        Some(EntryEdit::Printable(c) | EntryEdit::BarClick { color: c, other: false }) => (c, stroke, apply(app, c)),
        Some(EntryEdit::BarClick { color: c, other: true }) => (c, !stroke, apply_color(app, json!(c), if stroke { "fill" } else { "stroke" })),
    };
    if done {
        let said = if on_stroke { "Stroke colour changed to {name}" } else { "Fill colour changed to {name}" };
        let said = tr(&app.ui.language, said).replace("{name}", &designcraft_color::swatch::value_name(c));
        app.status_announced(said);
    }
}

/// Under the channels, the spectrum or the colour wheel, as chosen on the row above them (kept in the preferences);
/// a pick on either applies an unnamed colour to the stroke or fill in front. `c` is the colour shown, `None` for
/// [None].
fn spectrum_or_wheel(app: &mut DesignApp, ui: &mut Ui, stroke: bool, c: Option<Color>) {
    let lang = app.ui.language.clone();
    let target = if stroke { "stroke" } else { "fill" };
    let views = [Entry::new(false, tr(&lang, "Spectrum").to_owned()), Entry::new(true, tr(&lang, "Wheel").to_owned())];
    let chosen = Segmented::new(tr(&lang, "Color picker").to_owned(), Bind::given(app.ui.color_panel_wheel), &views)
        .id_salt("color-panel-view")
        .show(ui)
        .events
        .committed()
        .copied();
    if let Some(wheel) = chosen {
        app.ui.color_panel_wheel = wheel;
    }
    if app.ui.color_panel_wheel {
        let edited = edit_target(app, stroke, None);
        color_wheel(app, ui, target, edited, c);
    } else {
        let out = color_bar(ui, &lang, "color", edit_target(app, stroke, None), panel_mode(app));
        if out.edit.is_some() || out.mode_changed.is_some() {
            take(app, ui, out, stroke, |app, c| apply_color(app, json!(c), target));
        }
    }
}

/// The colour wheel: a hue ring round a saturation and brightness square over `c` (for [None], the full hue at red,
/// so a press on the ring gives a colour). A pick applies an unnamed RGB colour, as the spectrum's does; a drag ends
/// without one when what the panel colours (`edited`) changes.
fn color_wheel(app: &mut DesignApp, ui: &mut Ui, target: &str, edited: egui::Id, c: Option<designcraft_color::Color>) {
    let lang = app.ui.language.clone();
    let [r, g, b] = c.map_or([1.0, 0.0, 0.0], |c| c.to_rgb().map(|v| v.clamp(0.0, 1.0)));
    let shown = Srgba::rgb(r, g, b);
    // A grey has no hue and black no saturation: the values the wheel last set are kept while they still give the
    // colour shown, so the ring and the square stay where they were put.
    let kept_id = egui::Id::unique(("color-panel-wheel-hsb", target));
    let kept: Option<[f32; 3]> = ui.data(|d| d.get_temp(kept_id));
    let values = kept
        .map(|v| ModelValues::new(HsbModel.id(), &v))
        .filter(|v| rgb8(HsbModel.to_srgb(&v.values)) == rgb8(shown))
        .unwrap_or_else(|| HsbModel.from_srgb(shown));
    let out = ColorWheel::new(tr(&lang, "Color wheel").to_owned(), Bind::given(values))
        .inner(WheelInner::Square)
        .id_salt(("color-panel-wheel", edited))
        .show(ui);
    let Some(next) = out.edit.events.committed().cloned() else { return };
    ui.data_mut(|d| d.insert_temp(kept_id, [next.values[0], next.values[1], next.values[2]]));
    apply_color(app, json!(screen_color(EntryMode::Rgb, HsbModel.to_srgb(&next.values))), target);
}

/// `object.color` with an unnamed colour on `target` (fill or stroke) of what colour edits apply to: the text,
/// the selected cells (their fill or the edges chosen in the Stroke panel) or the selected objects. Whether it applied.
fn apply_color(app: &mut DesignApp, color: serde_json::Value, target: &str) -> bool {
    let mut p = json!({"color": color, "target": target, "text": crate::panels::colors_affect_text(app)});
    if crate::panels::colors_affect_cells(app) {
        p["cells"] = json!(true);
        if target == "stroke" {
            let Ok(edges) = crate::panels::chosen_cell_stroke_edges(app) else { return false };
            p["edges"] = edges;
        }
    }
    app.run("object.color", p).is_ok()
}

/// `c` in 8-bit RGB, the precision a colour is applied with.
fn rgb8(c: Srgba) -> [u8; 3] {
    [c.r, c.g, c.b].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// The Color panel on a gradient fill (or stroke): the stop selected in the Gradient panel (the stop before a
/// selected midpoint), in the panel's colour mode. The entry and its colour bar colour that stop.
fn gradient_stop(app: &mut DesignApp, ui: &mut Ui, g: &designcraft_color::Gradient, stroke: bool) {
    let lang = app.ui.language.clone();
    // An image in its frame can show a gradient that no edit reaches: `object.gradient` says why.
    let target = Target::of(app).ok().filter(|t| t.gradient.is_some());
    let tracked = target.as_ref().map(|t| track(app, Some(t)));
    let g = tracked.as_ref().map_or(g, |t| t.gradient());
    let i = app.ui.gradient_stop.marker.on(g.stops.len()).stop();
    let Some(stop) = g.stops.get(i) else { return };
    let c = stop.color;
    let values = match c {
        Color::Gray { k } => format!("K={}", (k * 100.0).round()),
        _ => designcraft_color::swatch::value_name(c),
    };
    Text::new(values).shade(Shade::Muted).show(ui);
    let options = EntryOptions { modes: &MODES, hex: true, bar: true, gamut: true, default_stop: false, id_salt: "stop" };
    let edited = edit_target(app, stroke, tracked.as_ref().and_then(|t| t.mark(RampSel::Stop(i))));
    let out = ColorEntry { color: c, mode: panel_mode(app), options, target: edited, tandem: app.ui.color_sliders_tandem, lang: &lang }.show(ui);
    take(app, ui, out, stroke, |app, color| match &target {
        Some(target) => color_stop(app, target, StopPaint { color, swatch: None }).is_ok(),
        None => {
            let mut stops = g.stops.clone();
            if let Some(stop) = stops.get_mut(i) {
                (stop.color, stop.swatch) = (color, None);
            }
            app.run("object.gradient", json!({"stops": stops_json(&stops), "target": if stroke { "stroke" } else { "fill" }})).is_ok()
        }
    });
}
