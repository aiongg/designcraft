//! Load Conveyor (`loadConveyor`): puts the selected objects, those of some pages, or all of them on the Content Conveyor.

use super::Dialog;
use super::framework::Form;
use super::graphic_import::keep;
use crate::DesignApp;
use crate::i18n::tr;
use craft_ui_widgets::choice::{Checkbox, Radio, RadioGroup};
use craft_ui_widgets::contract::{Bind, Props as _, Show as _, ShowContainer as _};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::Stack;
use craft_ui_widgets::runtime::focus::Initial;
use designcraft_doc::page_range::resolve_page_range;
use egui::Ui;
use serde_json::{Value, json};

pub(crate) const ID: &str = "loadConveyor";
pub(crate) const FORM: Form = Form::new(form).width(380.0).initial_focus(Initial::First);

const SCOPE: &str = "scope";
const PAGES: &str = "pages";
const SINGLE: &str = "single";
/// Why the pages typed can't be loaded, in the interface language; the form keeps it current.
const PROBLEM: &str = "_problem";

pub(crate) fn open(app: &mut DesignApp) -> Result<Value, String> {
    let Some(st) = app.session.active() else { return Err(tr(&app.ui.language, "Open a document first").to_owned()) };
    let scope = if st.selection.items.is_empty() { "pages" } else { "selection" };
    super::replace_dialog(app, Dialog::new(ID, json!({SCOPE: scope, PAGES: "1", SINGLE: false})));
    Ok(Value::Null)
}

/// Why OK can't load what is chosen.
pub(super) fn problem(d: &Dialog) -> Option<String> {
    (d.s(SCOPE) == PAGES).then(|| d.s(PROBLEM)).filter(|problem| !problem.is_empty())
}

/// What is wrong with the pages typed, by the document's page names.
fn page_problem(app: &DesignApp, d: &Dialog) -> Option<String> {
    let st = app.session.active()?;
    let text = d.s(PAGES).trim().to_owned();
    if text.is_empty() {
        return Some(tr(&app.ui.language, "Type the pages to load, e.g. 1-3, 5").to_owned());
    }
    let read = resolve_page_range(Some(&st.doc), &text, st.doc.page_count(), super::typed_page_numbering(app));
    read.is_err().then(|| tr(&app.ui.language, "{text} is not a page range").replace("{text}", &text))
}

pub(crate) fn confirm(app: &mut DesignApp, d: Dialog) -> Result<Value, String> {
    let mut params = json!({SCOPE: d.s(SCOPE), SINGLE: d.b(SINGLE)});
    if d.s(SCOPE) == PAGES {
        params[PAGES] = json!(d.s(PAGES).trim());
    }
    app.run("conveyor.load", params).or_else(|e| keep(app, d, e))
}

fn form(app: &mut DesignApp, ui: &mut Ui, d: &mut Dialog) -> Option<bool> {
    let lang = app.ui.language.clone();
    let tr = |s: &str| tr(&lang, s).to_owned();
    Stack::new().id_salt("load_conveyor").fill_width().show(ui, |ui, _| {
        let before = d.s(SCOPE);
        let picked = RadioGroup::new(tr("Load"), Bind::given(before.clone())).id_salt("load_conveyor_scope").show(ui, |ui, _| {
            Stack::new().id_salt("load_conveyor_scopes").show(ui, |ui, _| {
                for (scope, caption) in [("selection", "Selection"), (PAGES, "Pages"), ("all", "All")] {
                    Radio::new(scope.to_owned()).label(tr(caption)).show(ui);
                }
            });
        });
        let mut next = before.clone();
        for event in picked.output.events {
            event.apply(&mut next);
        }
        if next != before {
            d.fields.insert(SCOPE.into(), json!(next));
        }
        let caption = tr("Pages");
        super::frame_forms::field(ui, &caption, PAGES, |ui| {
            super::frame_forms::text(ui, d, PAGES, &caption, next == PAGES);
        });
        let mut single = d.b(SINGLE);
        let out = Checkbox::new(Bind::given(single)).label(tr("Create Single Set")).id_salt("load_conveyor_single").show(ui);
        for event in out.events {
            event.apply(&mut single);
        }
        d.fields.insert(SINGLE.into(), json!(single));
        let problem = page_problem(app, d);
        d.fields.insert(PROBLEM.into(), json!(problem.clone().unwrap_or_default()));
        let status = d.s("status");
        if let Some(text) = problem.filter(|_| next == PAGES).or_else(|| (!status.is_empty()).then_some(status)) {
            Text::new(text).id_salt("load_conveyor_status").shade(Shade::Muted).show(ui);
        }
    });
    None
}
