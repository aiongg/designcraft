//! Frame Fitting Options, on every selected graphic: a value they don't share shows blank, and OK sends only what was
//! changed.

use craft_behavior::{Anchor9, Mixed};
use craft_ui_panels::sections::GroupBox;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Props, Show as _, ShowContainer as _, TooltipSpec};
use craft_ui_widgets::form::FieldGroup;
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::pickers::ReferencePoint;
use designcraft_doc::{Fitting, FittingOptions, Graphic};
use designcraft_engine::cmd::{NO_ROOM, fitting_name};
use egui::Ui;
use serde_json::{Map, Value, json};

use super::frame_forms::{captioned, field, resolved, select};
use super::framework::Form;
use super::{Dialog, text_forms};
use crate::DesignApp;
use crate::fitting::{OPTIONS, graphics};
use crate::i18n::tr;

/// Frame Fitting Options.
pub(crate) const FORM: Form = Form::new(show);
const DIALOG_ID: &str = "fittingOptions";

/// The draft key of the values the dialog opened with: OK sends the ones that differ.
const OPENED: &str = "_opened";
const CROP: [(&str, &str); 4] = [("cropTop", "Top:"), ("cropLeft", "Left:"), ("cropBottom", "Bottom:"), ("cropRight", "Right:")];
const CONTENT_AWARE: &str = "contentAwareFit";

/// The dialog on the selected graphics: a value they don't share is left out of the draft and shows blank.
pub(crate) fn dialog(app: &DesignApp) -> Result<Dialog, String> {
    let graphics: Vec<&Graphic> = graphics(app).into_iter().map(|(g, _)| g).collect();
    let Some(first) = graphics.first() else { return Err("select a frame with a placed graphic".into()) };
    let shared = |of: &dyn Fn(&Graphic) -> Value| Some(of(first)).filter(|value| graphics.iter().all(|g| of(g) == *value));
    let unit = app.session.active().map_or(designcraft_geom::Unit::Picas, |st| st.doc.settings.horizontal_units);
    let mut d = Dialog::new(DIALOG_ID, Value::Object(Map::new()));
    (d.unit, d.vertical_unit) = (unit, Some(unit));
    let options: [(&str, &dyn Fn(&Graphic) -> Value); 4] = [
        ("autoFit", &|g: &Graphic| json!(g.auto_fit != Fitting::None)),
        ("fitting", &|g: &Graphic| json!(fitting_name(&g.fitting_options()))),
        ("align", &|g: &Graphic| json!(g.fit_align)),
        ("centerInFrame", &|g: &Graphic| json!(g.center_in_frame)),
    ];
    for (key, of) in options {
        if let Some(value) = shared(of) {
            d.fields.insert(key.into(), value);
        }
    }
    for (side, (key, _)) in CROP.into_iter().enumerate() {
        let of = |g: &Graphic| g.crop.get(side).copied();
        if let Some(amount) = of(first).filter(|amount| graphics.iter().all(|g| of(g) == Some(*amount))) {
            d.set_measure(key, amount);
        }
    }
    let opened = Value::Object(d.fields.clone());
    d.fields.insert(OPENED.into(), opened);
    Ok(d)
}

/// Why Center In Frame can't be set with the fitting `fitting` ("": the graphics have several).
fn center_off(fitting: &str) -> Option<&'static str> {
    match fitting {
        "none" => Some("Choose a proportional fitting to center the content"),
        "fitContentToFrame" => Some("The content already covers the frame"),
        CONTENT_AWARE => Some("Content-Aware Fit places the content itself"),
        _ => None,
    }
}

/// Turns `control` off, saying why, when there is a `reason`.
fn unless<C: Props>(control: C, reason: Option<&str>) -> C {
    match reason {
        Some(reason) => {
            let tip = TooltipSpec::new(reason.to_owned()).disabled_text(reason.to_owned());
            control.enabled(false).description(reason.to_owned()).tooltip(tip)
        }
        None => control,
    }
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let no_room = no_room(app, d);
    body(ui, d, &app.ui.language, no_room);
    // Why OK was refused, when the crop amounts don't say it already.
    let status = d.s("status");
    if !status.is_empty() && status != NO_ROOM {
        text_forms::message(ui, tr(&app.ui.language, &status), true);
    }
    None
}

/// The draft fields of the options `o`, with every value set.
pub(crate) fn put(d: &mut Dialog, o: &FittingOptions) {
    d.fields.insert("autoFit".into(), json!(o.fitting != Fitting::None));
    d.fields.insert("fitting".into(), json!(fitting_name(o)));
    d.fields.insert("align".into(), json!(o.align));
    d.fields.insert("centerInFrame".into(), json!(o.center_in_frame));
    for ((key, _), amount) in CROP.into_iter().zip(o.crop) {
        d.set_measure(key, amount);
    }
}

/// The draft's options as `object.fittingOptions` takes them, each of them given.
pub(crate) fn given(d: &Dialog) -> Value {
    let aware = d.s("fitting") == CONTENT_AWARE;
    json!({
        "autoFit": d.b("autoFit"),
        "fitting": d.s("fitting"),
        "align": d.n("align").map_or(4, |at| at.max(0.0) as u64),
        "centerInFrame": d.b("centerInFrame") && !aware,
        "crop": CROP.map(|(key, _)| d.m(key).unwrap_or(0.0)),
    })
}

/// The controls of the options over the draft: the dialog's, and the page of Object Style Options.
pub(crate) fn body(ui: &mut Ui, d: &mut Dialog, lang: &str, no_room: bool) {
    let tr = |s: &str| tr(lang, s).to_owned();
    let fittings = captioned(
        lang,
        &[
            ("none", "None"),
            ("fillProportionally", "Fill Frame Proportionally"),
            ("fitProportionally", "Fit Content Proportionally"),
            (CONTENT_AWARE, "Content-Aware Fit"),
            ("fitContentToFrame", "Fit Content to Frame"),
            ("centerContent", "Center Content"),
        ],
    );
    Stack::new().id_salt("frame_fitting").fill_width().show(ui, |ui, _| {
        let auto = d.fields.get("autoFit").and_then(Value::as_bool);
        if let Some(on) = text_forms::toggle(ui, "frame_fitting_auto", &tr("Auto-Fit"), auto, true) {
            d.fields.insert("autoFit".into(), json!(on));
        }
        GroupBox::new(tr("Content Fitting"), None).id_salt("frame_fitting_box").show(ui, |ui, _| {
            FieldGroup::new(tr("Content Fitting")).id_salt("frame_fitting_fields").show(ui, |ui, _| {
                field(ui, &tr("Fitting:"), "fitting", |ui| select(ui, d, "fitting", &tr("Fitting:"), &fittings, true));
                let aware = d.s("fitting") == CONTENT_AWARE;
                field(ui, &tr("Align From:"), "align", |ui| {
                    let off = aware.then(|| tr("Content-Aware Fit places the content itself"));
                    align_from(ui, d, &tr("Align From:"), off.as_deref());
                });
            });
            let fitting = d.s("fitting");
            center_in_frame(ui, d, &tr("Center In Frame"), center_off(&fitting).map(tr).as_deref(), fitting == CONTENT_AWARE);
        });
        GroupBox::new(tr("Crop Amount"), None).id_salt("frame_fitting_crop_box").show(ui, |ui, _| {
            FieldGroup::new(tr("Crop Amount")).id_salt("frame_fitting_crop").show(ui, |ui, _| {
                for (key, caption) in CROP {
                    field(ui, &tr(caption), key, |ui| {
                        // Typed arithmetic ("0.4375 in*2") is worked out when the field is left.
                        resolved(ui, d, key, &tr(caption), true, Some((-10_000.0, 10_000.0)));
                    });
                }
            });
            if no_room {
                text_forms::message(ui, &tr(NO_ROOM), true);
            }
        });
    });
}

fn align_from(ui: &mut Ui, d: &mut Dialog, label: &str, off: Option<&str>) {
    let current = d.n("align").and_then(|at| Anchor9::ALL.get(at.max(0.0) as usize)).copied();
    let points = ReferencePoint::new(label.to_owned(), Bind::given(current)).id_salt("frame_fitting_align");
    let picked = unless(points, off).show(ui).events.committed().copied().flatten();
    if let Some(at) = picked.filter(|picked| Some(*picked) != current).and_then(|picked| Anchor9::ALL.iter().position(|anchor| *anchor == picked)) {
        d.fields.insert("align".into(), json!(at));
    }
}

/// Center In Frame, shown off while Content-Aware Fit (`aware`) is chosen. The tick is back when another fitting is.
fn center_in_frame(ui: &mut Ui, d: &mut Dialog, label: &str, off: Option<&str>, aware: bool) {
    let value = d.fields.get("centerInFrame").and_then(Value::as_bool);
    let shown = if aware { Mixed::Same(false) } else { value.map_or(Mixed::Mixed, Mixed::Same) };
    let check = Checkbox::new(Bind::given(shown)).label(label.to_owned()).id_salt("frame_fitting_center");
    if let Some(on) = unless(check, off).show(ui).events.committed().copied() {
        d.fields.insert("centerInFrame".into(), json!(on));
    }
}

/// Whether the crop amounts of the draft leave a selected graphic nothing to be fitted into.
fn no_room(app: &DesignApp, d: &Dialog) -> bool {
    let given = CROP.map(|(key, _)| d.m(key));
    graphics(app).into_iter().any(|(g, frame)| {
        let mut cropped = g.clone();
        for (side, given) in cropped.crop.iter_mut().zip(given) {
            *side = given.unwrap_or(*side);
        }
        cropped.crop != [0.0; 4] && cropped.fitting_area(frame).is_none()
    })
}

/// The parameters of `object.fittingOptions` for the values that differ from those the dialog opened with, all of the
/// draft's in a dialog a script opened; `None` when nothing differs.
fn changes(d: &Dialog) -> Option<Value> {
    let opened = d.fields.get(OPENED).and_then(Value::as_object);
    let changed = |key: &str| d.fields.get(key).filter(|value| opened.is_none_or(|opened| opened.get(key) != Some(*value)));
    let mut out = Map::new();
    let aware = d.s("fitting") == CONTENT_AWARE;
    // Neither applies to Content-Aware Fit, which places the content itself.
    let placed: &[&str] = if aware { &[] } else { &["align", "centerInFrame"] };
    for key in ["autoFit", "fitting"].iter().chain(placed) {
        if let Some(value) = changed(key) {
            let whole = d.n(key).map(|n| json!(n.max(0.0) as u64));
            out.insert((*key).to_owned(), if *key == "align" { whole.unwrap_or(Value::Null) } else { value.clone() });
        }
    }
    let crop = CROP.map(|(key, _)| changed(key).map(|_| d.m(key).unwrap_or(0.0)));
    if crop.iter().any(Option::is_some) {
        out.insert("crop".into(), json!(crop));
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// OK. A refusal keeps the dialog open with its reason.
pub(crate) fn confirm(app: &mut DesignApp, mut d: Dialog) -> Result<Value, String> {
    d.fields.remove("status");
    let done = if no_room(app, &d) {
        Err(NO_ROOM.to_owned())
    } else {
        changes(&d).map_or(Ok(Value::Null), |params| app.run(OPTIONS, params))
    };
    if let Err(why) = &done {
        d.fields.insert("status".into(), json!(why));
        d.announce_status = true;
        app.ui.dialog = Some(d);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use designcraft_doc::ItemId;

    /// Selected graphic frames, 200 × 200 pt each, with a 40 × 20 picture in each.
    fn frames(n: usize) -> (DesignApp, Vec<u64>) {
        let mut app = DesignApp::new(designcraft_engine::Session::new(), crate::Services::default());
        app.run("file.new", json!({})).unwrap();
        app.run("document.preferences", json!({"horizontalUnits": "points"})).unwrap();
        let png = designcraft_render::Rendered { width: 40, height: 20, pixels: vec![200; 40 * 20 * 4] }.to_png();
        let ids: Vec<u64> = (0..n)
            .map(|i| {
                let x = 50 + 250 * i;
                let id = app.run("frame.create", json!({"rect": [x, 100, x + 200, 300]})).unwrap()["id"].as_u64().unwrap();
                app.run("file.place", json!({"base64": designcraft_engine::cmd::base64_encode(&png), "name": "a.png", "frame": id})).unwrap();
                id
            })
            .collect();
        app.run("selection.set", json!({"ids": ids})).unwrap();
        (app, ids)
    }

    fn graphic(app: &DesignApp, id: u64) -> Graphic {
        app.session.doc().unwrap().doc.item(ItemId(id)).unwrap().graphic().unwrap().clone()
    }

    fn set(app: &mut DesignApp, key: &str, value: Value) {
        app.ui.dialog.as_mut().unwrap().fields.insert(key.into(), value);
    }

    /// Frames with different options: OK changes what was set in the dialog and nothing else.
    #[test]
    fn ok_sends_only_what_was_changed_to_frames_that_differ() {
        let (mut app, ids) = frames(2);
        app.run(OPTIONS, json!({"ids": [ids[0]], "align": 0, "crop": [1, 2, 3, 4]})).unwrap();
        app.run("app.fittingOptions", json!({})).unwrap();
        let steps = app.session.doc().unwrap().history.undo.len();
        crate::dialogs::confirm(&mut app).unwrap();
        assert_eq!(app.session.doc().unwrap().history.undo.len(), steps, "nothing changed, no step");
        app.run("app.fittingOptions", json!({})).unwrap();
        set(&mut app, "cropTop", json!("7"));
        crate::dialogs::confirm(&mut app).unwrap();
        assert_eq!((graphic(&app, ids[0]).crop, graphic(&app, ids[1]).crop), ([7.0, 2.0, 3.0, 4.0], [7.0, 0.0, 0.0, 0.0]));
        assert_eq!((graphic(&app, ids[0]).fit_align, graphic(&app, ids[1]).fit_align), (0, 4));
    }

    /// Content-Aware Fit is stored so that the dialog shows it again, without Center In Frame.
    #[test]
    fn content_aware_fit_comes_back_when_the_dialog_opens_again() {
        let (mut app, ids) = frames(1);
        app.run(OPTIONS, json!({"autoFit": true, "fitting": "fillProportionally", "centerInFrame": true})).unwrap();
        app.run("app.fittingOptions", json!({})).unwrap();
        set(&mut app, "fitting", json!(CONTENT_AWARE));
        crate::dialogs::confirm(&mut app).unwrap();
        let g = graphic(&app, ids[0]);
        assert_eq!((g.auto_fit, g.content_aware, g.center_in_frame), (Fitting::FillProportionally, true, false));
        app.run("app.fittingOptions", json!({})).unwrap();
        assert_eq!(app.ui.dialog.as_ref().unwrap().s("fitting"), CONTENT_AWARE);
    }

    /// Crop amounts without room keep the dialog open and change nothing.
    #[test]
    fn crop_amounts_without_room_keep_the_dialog_open() {
        let (mut app, ids) = frames(1);
        let before = graphic(&app, ids[0]);
        app.run("app.fittingOptions", json!({})).unwrap();
        set(&mut app, "cropTop", json!("-120"));
        set(&mut app, "cropBottom", json!("-120"));
        assert_eq!(crate::dialogs::confirm(&mut app).unwrap_err(), NO_ROOM);
        assert!(app.ui.dialog.is_some());
        assert_eq!(graphic(&app, ids[0]), before);
    }
}
