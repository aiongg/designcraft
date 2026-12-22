//! The opacity stops of the Gradient Feather page: the stop editor and Reverse Gradient.
//!
//! A drag of a stop, or a value being typed, is kept beside the draft ([`RUNNING`]) until it ends. The editor and the
//! preview show it, and only its end writes the draft: a drag is one edit however many frames it takes, and a cancelled
//! one is no edit, so it is not set on the other objects of the selection.

use std::borrow::Cow;

use craft_behavior::{EditEvent, GesturePhase};
use craft_color_ui::ui::gradient::{GradientEditor, GradientStops, OpacityStop, StopRows, StopRules};
use craft_theme::Srgba;
use craft_ui_widgets::buttons::Button;
use craft_ui_widgets::contract::{Bind, Politeness, Props as _, Show as _, announce};
use craft_ui_widgets::display::Text;
use craft_ui_widgets::style::TypeRole;
use designcraft_doc::{FEATHER_MIDPOINTS, FEATHER_STOPS, FeatherStop, GradientFeather};
use egui::Ui;
use serde_json::json;

use super::super::set;
use super::{PageCx, fx};
use crate::dialogs::Dialog;

/// The page that shows the stops, and the effect's key.
const PAGE: &str = "gradientFeather";
/// The stops as the drag or the typing under way has them, with the editor's own precision: it cancels a drag whose
/// value comes back changed.
const RUNNING: &str = "_runningStops";
/// Set while the page says why a stop stayed.
const REFUSED: &str = "_stopRefused";
/// What the page says while no stop can be added.
pub(in crate::effects_dialog) const FULL: &str = "A gradient feather can't have more than 32 stops.";
/// What the page says when one of the last two stops is to be removed.
pub(in crate::effects_dialog) const TWO_STOPS: &str = "A gradient feather needs two stops.";

/// The gradient feather of the draft.
fn drafted(d: &Dialog) -> GradientFeather {
    serde_json::from_value(fx(d, &[PAGE]).clone()).unwrap_or_default()
}

/// Makes `stops` the draft's, as an edit of the user's, with the two ends that go with them.
fn write(d: &mut Dialog, stops: &[FeatherStop]) {
    let mut feather = drafted(d);
    feather.set_stops(stops.to_vec());
    set(d, &[PAGE, "stops"], json!(stops));
    set(d, &[PAGE, "start"], json!(feather.start));
    set(d, &[PAGE, "end"], json!(feather.end));
}

fn feather_stop(s: &OpacityStop) -> FeatherStop {
    FeatherStop { location: s.location, opacity: s.opacity, midpoint: s.midpoint }
}

fn feather_stops(stops: &GradientStops) -> Vec<FeatherStop> {
    stops.opacity.iter().map(feather_stop).collect()
}

fn running(d: &Dialog) -> Option<GradientStops> {
    d.fields.get(RUNNING).and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// The draft with the drag or the typing under way in it: what the page shows, for the preview and for OK.
pub(crate) fn settled(d: &Dialog) -> Cow<'_, Dialog> {
    let Some(stops) = running(d) else { return Cow::Borrowed(d) };
    let mut d = d.clone();
    write(&mut d, &feather_stops(&stops));
    Cow::Owned(d)
}

/// Drops what the editor keeps for the page and the level it was shown on.
pub(in crate::effects_dialog) fn forget(d: &mut Dialog) {
    d.fields.remove(RUNNING);
    d.fields.remove(REFUSED);
}

/// [`forget`]s once `page` is another one than the editor's.
pub(crate) fn shown_page(d: &mut Dialog, page: &str) {
    if page != PAGE {
        forget(d);
    }
}

/// The gradient at `at`, for the editor's ramp and the stops it adds: the feather's curve between two stops, black.
fn sampled(stops: &GradientStops, at: f32) -> Srgba {
    let stops = &stops.opacity;
    let next = stops.partition_point(|s| s.location < at);
    let a = match (next.checked_sub(1).and_then(|i| stops.get(i)), stops.get(next)) {
        (Some(a), Some(b)) => feather_stop(a).opacity_towards(&feather_stop(b), at),
        (Some(end), None) | (None, Some(end)) => end.opacity,
        (None, None) => 1.0,
    };
    Srgba { a, ..Srgba::BLACK }
}

/// The stop editor, named `label`: the ramp with its stops and midpoints, and the fields of the selected one. Over
/// several objects it shows the first one's stops, as every control of the dialog does.
pub(super) fn editor(cx: &PageCx, ui: &mut Ui, d: &mut Dialog, label: &str) {
    let before = drafted(d).opacity_stops();
    let mut stops = running(d).unwrap_or_else(|| {
        let opacity = before.iter().map(|s| OpacityStop::new(s.location, s.opacity).with_midpoint(s.midpoint));
        GradientStops::with_opacity(Vec::new(), opacity.collect())
    });
    let rules = StopRules::new(StopRows::OpacityOnly).stops(*FEATHER_STOPS.start(), *FEATHER_STOPS.end()).midpoint_range(FEATHER_MIDPOINTS);
    let out = GradientEditor::new(label.to_owned(), Bind::bound(&mut stops)).rules(rules).sampler(&sampled).show(ui);
    let events = &out.edit.events;
    if let Some(after) = events.committed().map(feather_stops).filter(|after| *after != before) {
        write(d, &after);
        match after.len().cmp(&before.len()) {
            std::cmp::Ordering::Greater => {
                announce(ui.ctx(), cx.tr("Stop added"), Politeness::Polite);
                if after.len() >= *FEATHER_STOPS.end() {
                    announce(ui.ctx(), cx.tr(FULL), Politeness::Polite);
                }
            }
            std::cmp::Ordering::Less => announce(ui.ctx(), cx.tr("Stop removed"), Politeness::Polite),
            std::cmp::Ordering::Equal => {}
        }
    }
    if let Some(last) = events.last().map(EditEvent::phase) {
        if matches!(last, Some(GesturePhase::Begin | GesturePhase::Update)) {
            d.fields.insert(RUNNING.into(), json!(stops));
        } else {
            d.fields.remove(RUNNING);
        }
        d.fields.remove(REFUSED);
    }
    if out.removal_refused {
        d.fields.insert(REFUSED.into(), json!(true));
        announce(ui.ctx(), cx.tr(TWO_STOPS), Politeness::Polite);
    }
    if d.fields.contains_key(REFUSED) {
        Text::new(cx.tr(TWO_STOPS)).id_salt("fx_stop_refused").role(TypeRole::Caption).show(ui);
    }
    // The editor doesn't tell when it adds no stop, so this stands there as long as that is so.
    if drafted(d).opacity_stops().len() >= *FEATHER_STOPS.end() {
        Text::new(cx.tr(FULL)).id_salt("fx_stops_full").role(TypeRole::Caption).show(ui);
    }
}

/// The button named `label` that mirrors the stops, each midpoint with its segment.
pub(super) fn reverse(ui: &mut Ui, d: &mut Dialog, label: &str) {
    if Button::new(label.to_owned()).id_salt("fx_reverse_gradient").show(ui).clicked() {
        let mut feather = drafted(d);
        feather.reverse();
        write(d, &feather.opacity_stops());
        d.fields.remove(REFUSED);
    }
}
