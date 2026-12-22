//! The Links panel's columns: their keys and titles, the arrangement saved in the preferences and the sort their
//! headers cycle through.

use craft_behavior::ColumnKey;
use craft_ui_widgets::contract::{ColumnLayout, ColumnSort};

/// A column of the Links panel, in the default order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Column {
    Name,
    Status,
    Page,
    Layer,
    Type,
    ColorSpace,
    ActualPpi,
    EffectivePpi,
    Size,
    Modified,
}

impl Column {
    /// Every column, in the default order.
    pub const ALL: [Column; 10] = [
        Column::Name,
        Column::Status,
        Column::Page,
        Column::Layer,
        Column::Type,
        Column::ColorSpace,
        Column::ActualPpi,
        Column::EffectivePpi,
        Column::Size,
        Column::Modified,
    ];

    /// The name saved in the preferences and used on the control channel. Never changes.
    pub fn id(self) -> &'static str {
        match self {
            Column::Name => "name",
            Column::Status => "status",
            Column::Page => "page",
            Column::Layer => "layer",
            Column::Type => "type",
            Column::ColorSpace => "colorSpace",
            Column::ActualPpi => "actualPpi",
            Column::EffectivePpi => "effectivePpi",
            Column::Size => "size",
            Column::Modified => "modified",
        }
    }

    /// The header, in English (its translation key).
    pub fn title(self) -> &'static str {
        match self {
            Column::Name => "Name",
            Column::Status => "Status",
            Column::Page => "Page",
            Column::Layer => "Layer",
            Column::Type => "Type",
            Column::ColorSpace => "Color Space",
            Column::ActualPpi => "Actual PPI",
            Column::EffectivePpi => "Effective PPI",
            Column::Size => "Size",
            Column::Modified => "Last Modified",
        }
    }

    pub fn key(self) -> ColumnKey {
        ColumnKey::new(self.id())
    }

    pub fn of(key: &ColumnKey) -> Option<Self> {
        Self::ALL.into_iter().find(|column| key.as_str() == Some(column.id()))
    }

    /// Whether the column shows until the user arranges the columns.
    pub fn shown_by_default(self) -> bool {
        matches!(self, Column::Name | Column::Status | Column::Page | Column::EffectivePpi)
    }

    /// Whether the first press on the header sorts the largest first.
    pub fn starts_descending(self) -> bool {
        matches!(self, Column::Size | Column::Modified)
    }
}

/// The arrangement to show: `saved` with the keys no column has and the repeated ones left out, and the columns it
/// doesn't mention added at the end, shown or hidden as by default. The Name column always shows. `None` is the
/// default arrangement.
pub(crate) fn layout(saved: Option<&ColumnLayout>) -> ColumnLayout {
    let mut out = ColumnLayout::default();
    if let Some(saved) = saved {
        for key in saved.order.iter().filter(|key| Column::of(key).is_some()) {
            if !out.order.contains(key) {
                out.order.push(key.clone());
            }
        }
        for key in saved.hidden.iter().filter(|key| Column::of(key).is_some_and(|column| column != Column::Name)) {
            if !out.hidden.contains(key) {
                out.hidden.push(key.clone());
            }
        }
        for (key, width) in saved.widths.iter().filter(|(key, width)| Column::of(key).is_some() && width.is_finite() && *width >= 1.0) {
            if !out.widths.iter().any(|(held, _)| held == key) {
                out.widths.push((key.clone(), *width));
            }
        }
    }
    for column in Column::ALL {
        let key = column.key();
        if !out.order.contains(&key) {
            if !column.shown_by_default() && !out.hidden.contains(&key) {
                out.hidden.push(key.clone());
            }
            out.order.push(key);
        }
    }
    out
}

/// The ids of the columns `layout` shows, in order.
pub(crate) fn shown(layout: &ColumnLayout) -> Vec<&'static str> {
    layout.order.iter().filter(|key| !layout.hidden.contains(key)).filter_map(Column::of).map(Column::id).collect()
}

/// The sort after a press on the header of `key`: its first direction, the other one, then none (the document's order).
pub(crate) fn next_sort(current: Option<&ColumnSort>, key: &ColumnKey) -> Option<ColumnSort> {
    let first = Column::of(key).is_some_and(Column::starts_descending);
    match current.filter(|sort| sort.key == *key) {
        None => Some(ColumnSort::new(key.clone(), first)),
        Some(sort) if sort.descending == first => Some(ColumnSort::new(key.clone(), !first)),
        Some(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A saved arrangement from another version or edited by hand: an unknown key, a repeated one, columns missing.
    #[test]
    fn a_damaged_arrangement_still_lists_every_column_once_and_keeps_the_users_choices() {
        let saved = ColumnLayout {
            order: vec![Column::Type.key(), ColumnKey::new("rating"), Column::Name.key(), Column::Type.key()],
            widths: vec![(Column::Name.key(), 140.0), (Column::Name.key(), 80.0), (ColumnKey::new("rating"), 20.0), (Column::Page.key(), f32::NAN)],
            hidden: vec![Column::Page.key(), Column::Name.key(), ColumnKey::new("rating"), Column::Page.key()],
        };
        let shown = layout(Some(&saved));
        assert_eq!(shown.order.len(), Column::ALL.len());
        assert!(Column::ALL.iter().all(|column| shown.order.contains(&column.key())));
        assert_eq!(shown.order[..2], [Column::Type.key(), Column::Name.key()]);
        assert_eq!(shown.widths, [(Column::Name.key(), 140.0)]);
        assert!(!shown.hidden.contains(&Column::Name.key()) && !shown.hidden.contains(&Column::Type.key()));
        assert_eq!(shown.hidden.iter().filter(|key| **key == Column::Page.key()).count(), 1);
        assert!(shown.hidden.contains(&Column::Layer.key()), "a column the arrangement doesn't mention shows as by default");
        assert_eq!(layout(Some(&shown)), shown);
    }
}
