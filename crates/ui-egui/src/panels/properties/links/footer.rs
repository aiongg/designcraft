//! The bar under the Links panel's list: how many links are selected, and buttons for what is done with them most.

use craft_behavior::IconId;
use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::contract::{Props as _, Show as _, ShowContainer as _, TooltipSpec};
use craft_ui_widgets::display::{Shade, Text};
use craft_ui_widgets::layout_components::Row;
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::style::TypeRole;

use super::LinkKey;
use super::menu::{Actions, Entry, Run};
use crate::list_select::DocKey;

/// Shows the footer for `actions` in document `doc`, whose lead row is `lead`. Returns what the pressed button runs.
pub(super) fn show(ui: &mut egui::Ui, doc: DocKey, lead: Option<LinkKey>, actions: &Actions<'_>) -> Option<Run> {
    let shown = Row::new().id_salt("links-footer").show(ui, |ui, _| {
        if let Some(count) = actions.count() {
            Text::new(count).role(TypeRole::Caption).shade(Shade::Muted).show(ui);
        }
        let mut pressed = None;
        for (entry, icon) in actions.footer() {
            if button(ui, doc, lead, &entry, icon) {
                pressed = entry.run.ok();
            }
        }
        pressed
    });
    shown.inner.flatten()
}

fn button(ui: &mut egui::Ui, doc: DocKey, lead: Option<LinkKey>, entry: &Entry, icon: &'static str) -> bool {
    let explanation = entry.explanation();
    let tip = explanation.iter().fold(entry.label.clone(), |tip, text| format!("{tip}\n{text}"));
    // The document and the lead are in the id: a held press can't end on another link's button.
    let mut button = IconButton::new(IconSpec::svg(IconId::new(icon)))
        .id_salt(("links-footer", doc, lead, entry.id))
        .size(craft_theme::ControlSize::Sm)
        .label(entry.label.clone())
        .tooltip(TooltipSpec::new(tip.clone()).disabled_text(tip))
        .enabled(entry.run.is_ok());
    if let Some(text) = explanation {
        button = button.description(text);
    }
    button.show(ui).clicked()
}
