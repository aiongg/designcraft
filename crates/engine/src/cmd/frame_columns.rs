//! Text frame columns that have a width (Fixed Width, Flexible Width): the options
//! `object.textFrameOptions` takes for them, and the column count a resized frame gets.

use std::sync::Arc;

use designcraft_doc::{ColumnRuleLength, ColumnRuleType, ColumnsKind, Document, Item, ItemFlags, ItemId, TextFrameOptions};
use designcraft_geom::Rect;
use serde_json::Value;

use super::bad;
use super::object::frame_choice_param;
use crate::Result;

const ID: &str = "object.textFrameOptions";
/// The widest column (points).
const MAX_WIDTH: f64 = 15552.0;

/// The `object.textFrameOptions` parameters of the columns' maximum width and of the rules' length,
/// type and overprint; `None` keeps the frame's.
pub(crate) struct ColumnEdits {
    max_width: Option<f64>,
    rule_length: Option<ColumnRuleLength>,
    rule_type: Option<ColumnRuleType>,
    rule_overprint: Option<bool>,
}

impl ColumnEdits {
    pub(crate) fn parse(p: &Value) -> Result<Self> {
        let max_width = match p.get("columnMaxWidth") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(|x| (0.0..=MAX_WIDTH).contains(x))
                    .ok_or_else(|| bad(ID, format!("columnMaxWidth must be a number of points from 0 to {MAX_WIDTH}, not {v}")))?,
            ),
        };
        let rule_overprint = match p.get("columnRuleOverprint") {
            None | Some(Value::Null) => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(v) => return Err(bad(ID, format!("columnRuleOverprint must be true or false, not {v}"))),
        };
        Ok(ColumnEdits {
            max_width,
            rule_length: frame_choice_param(p, "columnRuleLength", "text|column")?,
            rule_type: frame_choice_param(p, "columnRuleType", "solid|dashed|dotted")?,
            rule_overprint,
        })
    }

    pub(crate) fn apply(&self, o: &mut TextFrameOptions) {
        o.column_max_width = self.max_width.unwrap_or(o.column_max_width);
        o.column_rule_length = self.rule_length.unwrap_or(o.column_rule_length);
        o.column_rule_type = self.rule_type.unwrap_or(o.column_rule_type);
        o.column_rule_overprint = self.rule_overprint.unwrap_or(o.column_rule_overprint);
    }
}

/// The kind of the columns of frame `id`, before the command changes it.
pub(crate) fn kind(d: &Document, id: ItemId) -> Option<ColumnsKind> {
    Some(d.item(id)?.text_frame()?.options.columns_kind)
}

/// Brings frame `id` and its columns together after `object.textFrameOptions` set the options `p`
/// names; `was` is the kind of its columns before. Fixed Number columns that get a width take the
/// one they have in the frame, unless `p` gives another, and Flexible Width a maximum of twice
/// that. Fixed Width sizes the frame to its columns; Flexible Width counts the columns that fit.
/// Fails for a maximum below the width.
pub(crate) fn settle(d: &mut Document, id: ItemId, p: &Value, was: Option<ColumnsKind>) -> Result<()> {
    let given = |key: &str| p.get(key).is_some_and(|v| !v.is_null());
    if !["columnsKind", "columnWidth", "columnMaxWidth", "columns", "gutter", "inset"].into_iter().any(given) {
        return Ok(());
    }
    let Some(vertical) = d.item(id).map(|it| d.frame_vertical(it)) else { return Ok(()) };
    let Some(it) = d.item_mut(id) else { return Ok(()) };
    let measure = it.column_measure(vertical);
    let Some(tf) = it.text_frame_mut() else { return Ok(()) };
    let o = &mut tf.options;
    if was != Some(o.columns_kind) && o.columns_kind != ColumnsKind::FixedNumber {
        let from_number = was == Some(ColumnsKind::FixedNumber);
        if o.column_width <= 0.0 || (from_number && !given("columnWidth")) {
            let even = TextFrameOptions { columns_kind: ColumnsKind::FixedNumber, ..o.clone() };
            o.column_width = even.column_width_in(measure).min(MAX_WIDTH);
        }
        let flexible = o.columns_kind == ColumnsKind::FlexibleWidth;
        if flexible && !given("columnMaxWidth") && (from_number || o.column_max_width < o.column_width) {
            o.column_max_width = (o.column_width * 2.0).min(MAX_WIDTH);
        }
    }
    match o.columns_kind {
        ColumnsKind::FixedWidth if o.column_width > 0.0 => size_to_columns(d, id, vertical),
        ColumnsKind::FixedNumber | ColumnsKind::FixedWidth => Ok(()),
        ColumnsKind::FlexibleWidth => {
            let limits = ["columnsKind", "columnWidth", "columnMaxWidth"].into_iter().any(given);
            if limits && o.column_max_width > 0.0 && o.column_max_width < o.column_width {
                return Err(bad(ID, "columnMaxWidth must be at least columnWidth"));
            }
            it.count_columns(vertical);
            Ok(())
        }
    }
}

/// Makes frame `id` as long across its columns as they are with the gutters between them, its
/// insets and the part of its stroke inside it. Its top-left corner stays.
fn size_to_columns(d: &mut Document, id: ItemId, vertical: bool) -> Result<()> {
    let Some(it) = d.item(id) else { return Ok(()) };
    let Some(tf) = it.text_frame().filter(|tf| tf.options.path.is_none()) else { return Ok(()) };
    let (o, r) = (&tf.options, it.inner_bounds());
    let n = f64::from(o.columns.max(1));
    let (sides, now) = if vertical { (o.inset[0] + o.inset[2], r.height()) } else { (o.inset[1] + o.inset[3], r.width()) };
    let length = n * o.column_width + (n - 1.0) * o.gutter + sides + 2.0 * it.stroke_inside();
    if (now - length).abs() < 1e-9 {
        return Ok(());
    }
    let to = if vertical { Rect::new(r.x0, r.y0, r.x1, r.y0 + length) } else { Rect::new(r.x0, r.y0, r.x0 + length, r.y1) };
    let to = super::finite_rect(ID, to)?;
    crate::autosize::resize(d, id, to);
    Ok(())
}

/// Scales the columns of a horizontal frame that have a width, and their gutter, by as much as its
/// text area, `before` wide until now, has been scaled.
pub(crate) fn scale(it: &mut Item, before: f64) {
    let k = it.column_measure(false) / before;
    let Some(tf) = it.text_frame_mut() else { return };
    let o = &mut tf.options;
    if o.columns_kind != ColumnsKind::FixedNumber && k.is_finite() && k > 0.0 {
        for v in [&mut o.column_width, &mut o.column_max_width, &mut o.gutter] {
            *v = (*v * k).min(MAX_WIDTH);
        }
    }
}

/// Whether text frame options `was` and `now`, in text areas so long across the columns, hold the
/// same number of columns: nothing changed, or everything was scaled alike.
fn same_columns((was, was_measure): (&TextFrameOptions, f64), (now, measure): (&TextFrameOptions, f64)) -> bool {
    let k = if was_measure > 0.0 { measure / was_measure } else { 1.0 };
    let scaled = |a: f64, b: f64| (a * k - b).abs() < 1e-6;
    was.columns_kind == now.columns_kind
        && was.columns == now.columns
        && scaled(was_measure, measure)
        && scaled(was.column_width, now.column_width)
        && scaled(was.column_max_width, now.column_max_width)
        && scaled(was.gutter, now.gutter)
}

/// The frames on spreads and parents whose size gives their column count, with the count each gets
/// where a command that ran on `before` changed its size, its column options or its story's
/// direction. A frame no command touched keeps the count its file gave it, and so does a copy.
pub(crate) fn recounts(d: &Document, before: &Document) -> Vec<(ItemId, u32)> {
    let recount = |it: &Item| -> Option<u32> {
        let o = &it.text_frame().filter(|tf| tf.options.path.is_none())?.options;
        let measure = it.column_measure(d.frame_vertical(it));
        let n = o.column_count_for(measure).filter(|n| *n != o.columns)?;
        let was = before.item(it.id)?;
        let was_measure = was.column_measure(before.frame_vertical(was));
        let same = was.text_frame().is_some_and(|tf| same_columns((&tf.options, was_measure), (o, measure)));
        (!same).then_some(n)
    };
    let mut out = Vec::new();
    for sp in d.spreads.iter().chain(d.parents.iter()) {
        sp.items.for_each_with_flag(ItemFlags::COLUMN_WIDTH, |top| {
            let mut stack: Vec<&Item> = vec![&**top];
            while let Some(it) = stack.pop() {
                out.extend(recount(it).map(|n| (it.id, n)));
                stack.extend(it.children().iter().map(Arc::as_ref));
            }
        });
    }
    out
}

/// Stores the counts [`recounts`] gives.
pub(crate) fn store(d: &mut Document, counts: &[(ItemId, u32)]) {
    for (id, n) in counts {
        if let Some(tf) = d.item_mut(*id).and_then(Item::text_frame_mut) {
            tf.options.columns = *n;
        }
    }
}
