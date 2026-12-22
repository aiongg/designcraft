use super::super::table_layout_kit as kit;
use crate::DesignApp;
use designcraft_color::{Color, Swatch};
use designcraft_doc::{Document, ItemId};
use egui::{Event, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use serde_json::{Value, json};
use std::sync::Arc;

const BUTTON: &[Role] = &[Role::Button];

fn doc_mut(app: &mut DesignApp) -> &mut Document {
    Arc::make_mut(&mut app.session.doc_mut().unwrap().doc)
}

/// Two frames, one filled with the swatch Brand and one with an unnamed color, and the swatch Accent.
fn app() -> (DesignApp, [ItemId; 2]) {
    let mut app = kit::app(1, false);
    let mut frame = |x: f64| {
        let made = app.run("frame.create", json!({"rect": [x, 72.0, x + 60.0, 132.0], "content": "unassigned"})).unwrap();
        ItemId(made["id"].as_u64().unwrap())
    };
    let ids = [frame(72.0), frame(160.0)];
    app.run("selection.set", json!({"ids": []})).unwrap();
    let d = doc_mut(&mut app);
    let unnamed = Color::rgb(0.2, 0.4, 0.6);
    d.swatches.extend([
        Swatch::color("Brand", Color::rgb(1.0, 0.0, 0.0)),
        Swatch::color("Accent", Color::rgb(0.0, 0.0, 1.0)),
        Swatch { hidden: true, ..Swatch::color("mixed", unnamed) },
        Swatch { hidden: true, ..Swatch::color("not used", Color::rgb(0.6, 0.4, 0.2)) },
    ]);
    d.item_mut(ids[0]).unwrap().fill.swatch = "Brand".into();
    d.item_mut(ids[1]).unwrap().fill.swatch = "mixed".into();
    (app, ids)
}

fn fill(h: &Harness<'_, DesignApp>, id: ItemId) -> String {
    h.state().session.doc().unwrap().doc.item(id).unwrap().fill.swatch.clone()
}

/// Picks `choice` in the picker named `label` by searching for it: only the rows in view have nodes, and the unnamed colors
/// and New Color Swatch… are at the end of a list longer than its popup.
fn pick(h: &mut Harness<'_, DesignApp>, label: &str, choice: &str) {
    kit::click(h, &[Role::ComboBox], label, 0);
    kit::steps(h, 3);
    kit::event(h, Event::Text(choice.to_owned()));
    kit::steps(h, 3);
    kit::click(h, &[Role::ListBoxOption], choice, 0);
}

/// #2852: a color in use that the Swatches panel doesn't list can be found by its values, and replaced.
#[test]
fn an_unnamed_color_in_use_is_offered_and_replaced() {
    let (app, ids) = app();
    let unnamed = super::unnamed_colors(&app.session.doc().unwrap().doc);
    assert_eq!(unnamed.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["mixed"], "only what something uses");
    let mut app = app;
    app.run("app.findColor", json!({"swatch": "Brand"})).unwrap();
    let mut h = kit::harness(app);
    assert_eq!(kit::draft(&h).s("status"), "1 object");
    assert!(kit::disabled(&h, BUTTON, "Change All", 0), "there is no Change Color yet");
    pick(&mut h, "Find Color:", &format!("Unnamed color {}", unnamed[0].1));
    pick(&mut h, "Change Color:", "Accent");
    assert!(kit::disabled(&h, BUTTON, "Change", 0), "nothing selected uses it");
    kit::click(&mut h, BUTTON, "Find Next", 0);
    assert_eq!(h.state().session.active().unwrap().selection.items, [ids[1]]);
    assert!(!kit::disabled(&h, BUTTON, "Change", 0));
    kit::click(&mut h, BUTTON, "Change All", 0);
    assert_eq!((fill(&h, ids[0]), fill(&h, ids[1])), ("Brand".to_owned(), "Accent".to_owned()));
}

/// New Color Swatch… comes back to the Find/Change it opened from, with the swatch made last as the Change Color and the
/// keyboard on that picker, however it closes.
#[test]
fn a_swatch_made_from_change_color_becomes_the_change_color() {
    for (buttons, change) in [(&["Done"][..], "Accent"), (&["Add", "Done"][..], "Plum"), (&["OK"][..], "Plum")] {
        let (mut app, _) = app();
        app.run("app.findColor", json!({"swatch": "Brand"})).unwrap();
        let mut h = kit::harness(app);
        pick(&mut h, "Change Color:", "Accent");
        pick(&mut h, "Change Color:", "New Color Swatch…");
        kit::click(&mut h, &[Role::CheckBox], "Name with Color Value", 0);
        kit::type_into(&mut h, "Swatch Name:", 0, "Plum");
        for button in buttons {
            kit::click(&mut h, BUTTON, button, 0);
        }
        let d = kit::draft(&h);
        assert_eq!((d.id.as_str(), d.s("colorFind")), ("findChange", "Brand".to_owned()));
        assert_eq!(d.fields.get("colorChange"), Some(&Value::from(change)));
        assert!(h.get_by_role_and_label(Role::ComboBox, "Change Color:").is_focused(), "after {buttons:?}");
    }
}
