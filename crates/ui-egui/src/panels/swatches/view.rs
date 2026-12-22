//! How the Swatches panel shows its list: the display size and the type filter, kept with the interface settings for
//! every document, and the `swatches.view` command that changes them.

use std::collections::{HashMap, HashSet};

use designcraft_color::{SwatchClass, SwatchKind, SwatchMode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::rows::{self, RowKey, RowKind};
use crate::DesignApp;

/// The display size of the list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SwatchSize {
    #[default]
    Name,
    SmallName,
    SmallSwatch,
    LargeSwatch,
}

impl SwatchSize {
    pub const ALL: [SwatchSize; 4] = [SwatchSize::Name, SwatchSize::SmallName, SwatchSize::SmallSwatch, SwatchSize::LargeSwatch];

    /// The value `swatches.view` and the settings file take.
    pub fn id(self) -> &'static str {
        match self {
            SwatchSize::Name => "name",
            SwatchSize::SmallName => "smallName",
            SwatchSize::SmallSwatch => "smallSwatch",
            SwatchSize::LargeSwatch => "largeSwatch",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SwatchSize::Name => "Name",
            SwatchSize::SmallName => "Small Name",
            SwatchSize::SmallSwatch => "Small Swatch",
            SwatchSize::LargeSwatch => "Large Swatch",
        }
    }

    /// Whether the size shows a grid of chips without names.
    pub fn chips_only(self) -> bool {
        matches!(self, SwatchSize::SmallSwatch | SwatchSize::LargeSwatch)
    }
}

/// Which swatches the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, craft_ui::contract::MemoProps)]
#[serde(rename_all = "camelCase")]
pub enum SwatchFilter {
    #[default]
    All,
    Color,
    Gradient,
    /// The colour groups, with the colours in them.
    Groups,
}

impl SwatchFilter {
    pub const ALL: [SwatchFilter; 4] = [SwatchFilter::All, SwatchFilter::Color, SwatchFilter::Gradient, SwatchFilter::Groups];

    /// The value `swatches.view`, `swatch.selectUnused` and the settings file take.
    pub fn id(self) -> &'static str {
        match self {
            SwatchFilter::All => "all",
            SwatchFilter::Color => "color",
            SwatchFilter::Gradient => "gradient",
            SwatchFilter::Groups => "groups",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SwatchFilter::All => "Show All Swatches",
            SwatchFilter::Color => "Show Color Swatches",
            SwatchFilter::Gradient => "Show Gradient Swatches",
            SwatchFilter::Groups => "Show Color Groups",
        }
    }

    /// Whether a swatch of `kind` shows; `[None]` does except among the colour groups, where it can't be.
    pub fn shows(self, kind: SwatchKind) -> bool {
        match (self, kind.class()) {
            (SwatchFilter::Groups, class) => class == SwatchClass::Color,
            (SwatchFilter::All, _) | (_, SwatchClass::NoneSwatch) => true,
            (SwatchFilter::Color, class) => class == SwatchClass::Color,
            (SwatchFilter::Gradient, class) => class == SwatchClass::Gradient,
        }
    }
}

/// The view settings of the panel, `swatchesView` in the settings file. A value this version doesn't know reads as the
/// default, so the rest of the file still loads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Value")]
pub struct SwatchesView {
    pub size: SwatchSize,
    pub filter: SwatchFilter,
}

fn size_of(v: &Value) -> Option<SwatchSize> {
    SwatchSize::ALL.into_iter().find(|size| v.as_str() == Some(size.id()))
}

fn filter_of(v: &Value) -> Option<SwatchFilter> {
    SwatchFilter::ALL.into_iter().find(|filter| v.as_str() == Some(filter.id()))
}

impl From<Value> for SwatchesView {
    fn from(v: Value) -> Self {
        SwatchesView { size: v.get("size").and_then(size_of).unwrap_or_default(), filter: v.get("filter").and_then(filter_of).unwrap_or_default() }
    }
}

/// `swatches.view {size?, filter?}`: changes what is given, and nothing when a value is unknown. A selected swatch the
/// filter hides leaves the selection.
pub(crate) fn set(app: &mut DesignApp, p: &Value) -> Result<Value, String> {
    let given = |key: &str| p.get(key).filter(|v| !v.is_null());
    let mut view = app.ui.swatches_view;
    if let Some(v) = given("size") {
        view.size = size_of(v).ok_or("swatches.view: size must be name, smallName, smallSwatch or largeSwatch")?;
    }
    if let Some(v) = given("filter") {
        view.filter = filter_of(v).ok_or("swatches.view: filter must be all, color, gradient or groups")?;
    }
    app.ui.swatches_view = view;
    rows::settle(app);
    Ok(json!(view))
}

fn kind_id(kind: SwatchKind) -> &'static str {
    use designcraft_color::GradientShape;
    match kind {
        SwatchKind::None => "none",
        SwatchKind::Registration => "registration",
        SwatchKind::Paper => "paper",
        SwatchKind::Black => "black",
        SwatchKind::Process => "process",
        SwatchKind::Spot => "spot",
        SwatchKind::Tint => "tint",
        SwatchKind::Gradient(GradientShape::Linear) => "linearGradient",
        SwatchKind::Gradient(GradientShape::Radial) => "radialGradient",
        SwatchKind::MixedInk => "mixedInk",
        _ => "other",
    }
}

fn mode_id(mode: SwatchMode) -> &'static str {
    match mode {
        SwatchMode::Cmyk => "cmyk",
        SwatchMode::Lab => "lab",
        SwatchMode::MixedInk => "mixedInk",
        SwatchMode::Rgb => "rgb",
        SwatchMode::Gray => "gray",
        _ => "other",
    }
}

/// `ui.inspect`'s `swatchRows`: the rows the panel lists for the active document under the current filter, in display
/// order, whether or not the panel is open. A folded group lists its own row only; its `memberCount` counts every swatch in
/// it. A mixed ink that stands under its group has it in `mixedInkGroup`.
pub(crate) fn inspect_rows(app: &DesignApp) -> Value {
    let Some(st) = app.session.active() else { return json!([]) };
    let (swatches, groups) = (&st.doc.swatches, &st.doc.color_groups);
    let open = |key: &RowKey| app.egui_ctx.as_ref().is_none_or(|ctx| rows::row_open(ctx, key));
    let selected: HashSet<&RowKey> = app.ui.lists.swatches.keys_of(Some((st.uid, st.identity_epoch))).iter().collect();
    let by_name: HashMap<&str, &designcraft_color::Swatch> = swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
    let inks = st.doc.settings.intent == designcraft_doc::Intent::Print;
    // The marks and tooltips, which the spots are for, are no part of this.
    let shown = rows::rows(swatches, groups, &rows::mixed_runs(&st.doc), inks, app.ui.swatches_view.filter, &open, Default::default());
    shown
        .iter()
        .map(|row| {
            let picked = selected.contains(&row.key);
            match &row.key {
                RowKey::Group(name) | RowKey::MixedGroup(name) => {
                    let (kind, open, members) = match row.kind {
                        RowKind::Group { open, members } => ("group", open, members),
                        RowKind::MixedGroup { open, members, .. } => ("mixedInkGroup", open, members),
                        RowKind::Swatch(_) => ("group", false, 0),
                    };
                    json!({"key": name, "kind": kind, "mode": null, "selected": picked, "open": open, "memberCount": members})
                }
                RowKey::Swatch { group, name } => {
                    let swatch = by_name.get(name.as_str()).copied();
                    let mixed_group = if let RowKind::Swatch(shown) = &row.kind { shown.mixed_group.as_deref() } else { None };
                    let mut row = json!({
                        "key": name,
                        "kind": swatch.map(|w| kind_id(w.kind())),
                        "mode": swatch.and_then(|w| w.mode_with(&|name| by_name.get(name).copied())).map(mode_id),
                        "selected": picked,
                    });
                    if let Some(group) = group {
                        row["group"] = json!(group);
                    }
                    if let Some(group) = mixed_group {
                        row["mixedInkGroup"] = json!(group);
                    }
                    row
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view this version doesn't know loads as the default and leaves the rest of the settings file readable.
    #[test]
    fn unknown_view_settings_load_as_the_defaults() {
        let ui = crate::UiState::from_preferences_json(br#"{"swatchesView": {"size": "huge", "filter": "gradient"}, "uiScale": 1.5}"#).unwrap();
        assert_eq!(ui.swatches_view, SwatchesView { size: SwatchSize::default(), filter: SwatchFilter::Gradient });
        assert_eq!(ui.ui_scale, 1.5);
        let ui = crate::UiState::from_preferences_json(br#"{"swatchesView": 3, "uiScale": 1.5}"#).unwrap();
        assert_eq!((ui.swatches_view, ui.ui_scale), (SwatchesView::default(), 1.5));
    }
}
