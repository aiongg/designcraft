//! The bar under the Links panel's list: the control that shows and hides Link Info, how many links are selected, and at
//! the end the buttons for what is done with them most.

use craft_behavior::IconId;
use craft_ui_widgets::buttons::IconButton;
use craft_ui_widgets::contract::{Props as _, Show as _, ShowContainer as _, Sizing, TooltipSpec};
use craft_ui_widgets::display::{Elide, Shade, Text};
use craft_ui_widgets::layout_components::{Row, Stack};
use craft_ui_widgets::primitives::IconSpec;
use craft_ui_widgets::style::TypeRole;

use super::LinkKey;
use super::menu::{Actions, Entry, Run};
use crate::list_select::DocKey;

/// Shows the footer for `actions` in document `doc`, whose lead row is `lead`. Returns what the pressed button runs.
pub(super) fn show(ui: &mut egui::Ui, doc: DocKey, lead: Option<LinkKey>, actions: &Actions<'_>) -> Option<Run> {
    let shown = Row::new().id_salt("links-footer").fill_width().show(ui, |ui, _| {
        let mut pressed = None;
        let (info, open) = actions.info_disclosure();
        if button(ui, doc, None, &info, if open { "chevron-down" } else { "chevron-right" }, Some(open)) {
            pressed = info.run.ok();
        }
        // It takes the room left, also without a count, so the buttons stay at the bar's end.
        Stack::new().id_salt("links-footer-count").fill_width().show(ui, |ui, _| {
            if let Some(count) = actions.count() {
                Text::new(count).role(TypeRole::Caption).shade(Shade::Muted).elide(Elide::End).sizing(Sizing::FillWidth).show(ui);
            }
        });
        for (entry, icon) in actions.footer() {
            if button(ui, doc, lead, &entry, icon, None) {
                pressed = entry.run.ok();
            }
        }
        pressed
    });
    shown.inner.flatten()
}

/// `open` is whether the section the button shows and hides is shown.
fn button(ui: &mut egui::Ui, doc: DocKey, lead: Option<LinkKey>, entry: &Entry, icon: &'static str, open: Option<bool>) -> bool {
    // The set's own icon where it has one of the name, else the framework's.
    let icon = if matches!(icon, "chevron-down" | "chevron-right" | "go-to-link") { crate::icons::id(icon) } else { IconId::new(icon) };
    let explanation = entry.explanation();
    let tip = explanation.iter().fold(entry.label.clone(), |tip, text| format!("{tip}\n{text}"));
    // The document and the lead are in the id: a held press can't end on another link's button.
    let mut button = IconButton::new(IconSpec::svg(icon))
        .id_salt(("links-footer", doc, lead, entry.id))
        .size(craft_theme::ControlSize::Sm)
        .label(entry.label.clone())
        .tooltip(TooltipSpec::new(tip.clone()).disabled_text(tip))
        .enabled(entry.run.is_ok());
    if let Some(open) = open {
        button = button.expanded(open);
    }
    if let Some(text) = explanation {
        button = button.description(text);
    }
    button.show(ui).clicked()
}
