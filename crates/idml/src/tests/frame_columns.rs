//! Flexible Width columns and the column rule options `craft_idml`'s model has no fields for.

use super::*;
use designcraft_doc::{ColumnRuleLength, ColumnRuleType, ColumnsKind, TextFrameOptions};

fn flexible() -> TextFrameOptions {
    TextFrameOptions {
        columns: 3,
        columns_kind: ColumnsKind::FlexibleWidth,
        column_width: 80.0,
        column_max_width: 120.0,
        column_rule: true,
        column_rule_type: ColumnRuleType::Dashed,
        column_rule_overprint: true,
        ..Default::default()
    }
}

#[test]
fn flexible_columns_and_rule_type_and_overprint_round_trip() {
    for rule in [ColumnRuleType::Solid, ColumnRuleType::Dashed, ColumnRuleType::Dotted] {
        let mut d = small_doc();
        let id = d.spreads[0].items[0].id;
        let want = TextFrameOptions { column_rule_type: rule, column_rule_overprint: rule != ColumnRuleType::Solid, ..flexible() };
        d.item_mut(id).unwrap().text_frame_mut().unwrap().options = want.clone();
        let style = designcraft_doc::ObjectStyle { name: "Ruled".into(), text_frame: Some(want.clone()), ..Default::default() };
        std::sync::Arc::make_mut(&mut d.styles).object.push(style);

        let (bytes, warnings) = export_idml_report(&d, &ExportOptions::default());
        assert!(!warnings.iter().any(|w| w.contains("olumn rule")), "{warnings:?}");
        let back = import_idml(&bytes).unwrap();
        let frame = back.spreads[0].items.iter().find_map(|i| i.text_frame().filter(|t| t.options.column_rule)).unwrap();
        assert_eq!(frame.options, want);
        let style = back.styles.object_style("Ruled").unwrap().text_frame.as_ref().unwrap();
        assert!(style.general_eq(&want), "{style:?}");
        assert_eq!((style.column_rule_type, style.column_rule_overprint), (rule, want.column_rule_overprint));
    }
}

/// The format has no rule length: the export says so, once however many frames have one.
#[test]
fn a_rule_as_long_as_the_columns_is_reported() {
    let mut d = small_doc();
    let ids: Vec<_> = d.spreads.iter().flat_map(|s| s.items.iter()).filter(|i| i.is_text_frame()).map(|i| i.id).collect();
    assert!(ids.len() > 1);
    for id in ids {
        d.item_mut(id).unwrap().text_frame_mut().unwrap().options = TextFrameOptions { column_rule_length: ColumnRuleLength::Column, ..flexible() };
    }
    let (_, warnings) = export_idml_report(&d, &ExportOptions::default());
    assert_eq!(warnings.iter().filter(|w| w.contains("olumn rule")).count(), 1, "{warnings:?}");
}

#[test]
fn a_bad_maximum_width_leaves_a_usable_frame() {
    for bad in ["NaN", "inf", "-5", "1e300", "wide", ""] {
        let pref = format!(
            r#"<TextFramePreference TextColumnCount="3" UseFlexibleColumnWidth="true" TextColumnFixedWidth="80" TextColumnMaxWidth="{bad}"/>"#
        );
        let d = inset_fixture(&pref, "");
        let o = &d.spreads[0].items[0].text_frame().unwrap().options;
        assert_eq!((o.columns, o.columns_kind), (3, ColumnsKind::FlexibleWidth), "{bad}: the file's count stays");
        assert!((0.0..=15552.0).contains(&o.column_max_width), "{bad}: {}", o.column_max_width);
    }
}
