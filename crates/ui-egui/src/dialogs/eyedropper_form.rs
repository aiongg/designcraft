//! Eyedropper Options: a section per list of attributes, each with a box for the whole section and a disclosure. The
//! draft holds one flag per attribute under its [`Attribute::key`]; OK stores them all with `tool.eyedropperSettings`.

use super::Dialog;
use super::frame_forms::check;
use super::framework::{Form, body_room};
use crate::DesignApp;
use craft_behavior::Mixed;
use craft_ui_widgets::choice::Checkbox;
use craft_ui_widgets::contract::{Bind, Gap, Props as _, Scroll, Show as _, ShowContainer as _};
use craft_ui_widgets::controls::disclosure::Disclosure;
use craft_ui_widgets::layout_components::{Row, Stack};
use designcraft_engine::cmd::eyedropper::{ATTRIBUTES, Attribute, AttributeSet, EyedropperOptions};
use egui::Ui;
use serde_json::{Map, Value, json};

pub(crate) const ID: &str = "eyedropperOptions";
/// The draft field Reset to Defaults sets.
const RESET: &str = "reset";

pub(crate) const FORM: Form = Form::new(show).actions(&[("Reset to Defaults", RESET)]);

/// The dialog over the stored options, with `fields` over them.
pub(crate) fn dialog(app: &DesignApp, fields: Value) -> Dialog {
    let mut d = Dialog::new(ID, app.session.prefs.eyedropper.to_json());
    if let Value::Object(fields) = fields {
        d.fields.extend(fields);
    }
    d
}

/// OK: the options become the draft's.
pub(super) fn confirm(app: &mut DesignApp, d: &Dialog) -> Result<Value, String> {
    let set: Map<String, Value> = ATTRIBUTES.iter().map(|a| (a.key.to_owned(), json!(d.b(a.key)))).collect();
    app.run("tool.eyedropperSettings", json!({"set": set}))
}

fn show(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    if d.fields.remove(RESET).is_some() {
        if let Value::Object(defaults) = EyedropperOptions::default().to_json() {
            d.fields.extend(defaults);
        }
        // The boxes change away from the focus, which stays on the button.
        d.fields.insert("status".into(), json!("Default options restored"));
        d.announce_status = true;
        ui.ctx().request_repaint();
    }
    let lang = app.ui.language.as_str();
    let room = body_room(ui);
    Stack::new().id_salt("eyedropper_options").fill_width().gap(Gap::Section).scroll(Scroll::vertical()).room_height(room).show(ui, |ui, _| {
        for set in AttributeSet::ALL {
            section(ui, lang, d, set);
        }
    });
    None
}

/// The attributes of `set` under a header: a disclosure that folds them, and a box that is mixed while some are off.
fn section(ui: &mut Ui, lang: &str, d: &mut Dialog, set: AttributeSet) {
    let tr = |s: &str| crate::i18n::tr(lang, s).to_owned();
    let attributes: Vec<&Attribute> = ATTRIBUTES.iter().filter(|a| a.set == set).collect();
    let on = attributes.iter().filter(|a| d.b(a.key)).count();
    let all = if on == 0 || on == attributes.len() { Mixed::Same(on > 0) } else { Mixed::Mixed };
    let title = tr(set.label());
    let folded = format!("folded.{}", set.label());
    let open = !d.b(&folded);
    Stack::new().id_salt(("eyedropper_set", set.label())).label(title.clone()).fill_width().show(ui, |ui, _| {
        Row::new().id_salt(("eyedropper_set_header", set.label())).show(ui, |ui, _| {
            let toggled = Disclosure::new(Bind::given(open))
                .id_salt(("eyedropper_set_open", set.label()))
                .label(tr("{} attributes").replace("{}", &title))
                .show(ui)
                .events
                .committed()
                .copied();
            if let Some(open) = toggled {
                d.fields.insert(folded.clone(), json!(!open));
            }
            let ticked = Checkbox::new(Bind::given(all))
                .id_salt(("eyedropper_set_all", set.label()))
                .label(title.clone())
                .show(ui)
                .events
                .committed()
                .copied();
            if let Some(on) = ticked {
                d.fields.extend(attributes.iter().map(|a| (a.key.to_owned(), json!(on))));
            }
        });
        if open {
            Stack::new().id_salt(("eyedropper_set_attributes", set.label())).indent(2).show(ui, |ui, _| {
                for a in &attributes {
                    check(ui, d, a.key, &tr(a.label), true);
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::super::table_layout_kit as kit;
    use super::*;
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::{
        Harness,
        kittest::{NodeT, Queryable},
    };

    const CHECK: &[Role] = &[Role::CheckBox];
    const BUTTON: &[Role] = &[Role::Button];

    /// The dialog over options with Fill Color, on by default, turned off.
    fn harness() -> Harness<'static, DesignApp> {
        let mut app = kit::app(1, false);
        app.run("tool.eyedropperSettings", json!({"set": {"fill.color": false}})).unwrap();
        kit::open(&mut app, "app.eyedropperOptions");
        kit::harness(app)
    }

    fn stored(h: &Harness<'_, DesignApp>) -> EyedropperOptions {
        h.state().session.prefs.eyedropper
    }

    #[test]
    fn cancel_keeps_the_options_and_reset_restores_the_defaults_on_ok() {
        let mut h = harness();
        let before = stored(&h);
        assert_ne!(before, EyedropperOptions::default());
        kit::click(&mut h, CHECK, "Fill Tint", 0);
        kit::click(&mut h, BUTTON, "Reset to Defaults", 0);
        assert!(kit::draft(&h).b("fill.color"));
        assert_eq!(stored(&h), before, "a reset waits for OK");
        kit::click(&mut h, BUTTON, "Cancel", 0);
        assert!(h.state().ui.dialog.is_none());
        assert_eq!(stored(&h), before);

        kit::reopen(&mut h, "app.eyedropperOptions");
        kit::click(&mut h, CHECK, "Fill Tint", 0);
        kit::click(&mut h, BUTTON, "Reset to Defaults", 0);
        kit::click(&mut h, BUTTON, "OK", 0);
        assert!(h.state().ui.dialog.is_none());
        assert_eq!(stored(&h), EyedropperOptions::default());
    }

    #[test]
    fn a_section_box_is_mixed_while_some_are_off_and_sets_only_its_own_section() {
        let mut h = harness();
        let state = |h: &Harness<'_, DesignApp>| h.get_by_role_and_label(Role::CheckBox, "Fill Settings").accesskit_node().toggled();
        let on = |h: &Harness<'_, DesignApp>, set: AttributeSet| {
            let of_set: Vec<bool> = ATTRIBUTES.iter().filter(|a| a.set == set).map(|a| kit::draft(h).b(a.key)).collect();
            (of_set.contains(&true), of_set.contains(&false))
        };
        let stroke = on(&h, AttributeSet::Stroke);
        assert_eq!(state(&h), Some(Toggled::Mixed));
        kit::click(&mut h, CHECK, "Fill Settings", 0);
        assert_eq!((state(&h), on(&h, AttributeSet::Fill)), (Some(Toggled::True), (true, false)));
        kit::click(&mut h, CHECK, "Fill Settings", 0);
        assert_eq!((state(&h), on(&h, AttributeSet::Fill)), (Some(Toggled::False), (false, true)));
        assert_eq!(on(&h, AttributeSet::Stroke), stroke);
    }
}
