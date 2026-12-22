//! Fixed Width and Flexible Width columns follow the size of their frame.
use designcraft_doc::{ColumnsKind, ItemId, StoryId, TextFrameOptions};
use designcraft_engine::Session;
use designcraft_geom::Rect;
use serde_json::{Value, json};

/// A selected text frame `length` long across its columns.
fn frame(s: &mut Session, length: f64, vertical: bool, options: Value) -> ItemId {
    let rect = if vertical { [36.0, 36.0, 236.0, 36.0 + length] } else { [36.0, 36.0, 36.0 + length, 236.0] };
    let id = s.execute("frame.create", &json!({"rect": rect, "content": "text", "text": "Some text"})).unwrap()["id"].as_u64().unwrap();
    s.execute("selection.set", &json!({"ids": [id]})).unwrap();
    s.execute("object.textFrameOptions", &json!({"vertical": vertical})).unwrap();
    s.execute("object.textFrameOptions", &options).unwrap();
    ItemId(id)
}

fn session() -> Session {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    s
}

fn options(s: &Session, id: ItemId) -> TextFrameOptions {
    s.doc().unwrap().doc.item(id).unwrap().text_frame().unwrap().options.clone()
}

fn size(s: &Session, id: ItemId) -> Rect {
    s.doc().unwrap().doc.item(id).unwrap().inner_bounds()
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// The columns the text of `id` is set in.
fn columns(s: &Session, id: ItemId) -> (Rect, Vec<Rect>) {
    let doc = &s.doc().unwrap().doc;
    let story: StoryId = doc.item(id).unwrap().text_frame().unwrap().story;
    let spec = designcraft_compose::frame_specs(doc, story).into_iter().find(|f| f.id == id).unwrap();
    (spec.area, spec.columns())
}

#[test]
fn resizing_a_frame_recounts_its_columns_in_the_same_undo_step() {
    for vertical in [false, true] {
        for kind in ["fixedWidth", "flexibleWidth"] {
            let mut s = session();
            let set = json!({"columnsKind": kind, "columnWidth": 90, "columnMaxWidth": 120, "gutter": 10, "columns": 3, "inset": [5, 7, 5, 7]});
            let id = frame(&mut s, 300.0, vertical, set);
            let side = if vertical { "height" } else { "width" };
            let before = (options(&s, id), size(&s, id));
            let steps = undo_steps(&s);
            s.execute("transform.set", &json!({side: 600, "ref": 0})).unwrap();
            let wide = options(&s, id);
            assert!(wide.columns > before.0.columns, "{kind}, vertical {vertical}: {} columns", wide.columns);
            assert_eq!((wide.column_width, wide.column_max_width, wide.gutter), (90.0, 120.0, 10.0));
            assert_eq!(undo_steps(&s), steps + 1);
            s.execute("edit.undo", &json!({})).unwrap();
            assert_eq!((options(&s, id), size(&s, id)), before, "one Undo takes the size and the count back");
            // Narrower than a column: one is left.
            s.execute("transform.set", &json!({side: 60, "ref": 0})).unwrap();
            assert_eq!(options(&s, id).columns, 1);
            assert_eq!(columns(&s, id).1.len(), 1);
        }
    }
}

/// The counts and columns of frames of random sizes, insets and options, against a model that tries every count.
#[test]
fn columns_match_a_model_over_random_frames() {
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut draw = |lo: f64, hi: f64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (lo + (hi - lo) * ((state >> 11) as f64 / (1u64 << 53) as f64)).round()
    };
    let mut s = session();
    let id = frame(&mut s, 300.0, false, json!({}));
    for case in 0..250 {
        let kind = ["fixedNumber", "fixedWidth", "flexibleWidth"][case % 3];
        let (least, gutter) = (draw(20.0, 150.0), draw(0.0, 30.0));
        let most = least + draw(0.0, 200.0);
        let inset = [0.0, draw(0.0, 25.0), 0.0, draw(0.0, 25.0)];
        let given = draw(1.0, 6.0) as u32;
        let set = json!({"columnsKind": kind, "columnWidth": least, "columnMaxWidth": most, "gutter": gutter, "inset": inset, "columns": given});
        let told = s.execute("object.textFrameOptions", &set).unwrap();
        assert_eq!(told["columns"], json!([options(&s, id).columns]), "{set}");
        let width = draw(60.0, 1500.0);
        s.execute("transform.set", &json!({"width": width, "ref": 0})).unwrap();

        let inner = width - inset[1] - inset[3];
        let each = |n: u32| (inner - gutter * f64::from(n - 1)) / f64::from(n);
        let fits = |n: &u32| each(*n) >= least;
        let want = match kind {
            "fixedNumber" => given,
            "fixedWidth" => (1..=216).rev().find(fits).unwrap_or(1),
            _ => {
                let fewest = (1..=216).find(|n| each(*n) <= most).unwrap();
                if fits(&fewest) { fewest } else { (1..fewest).rev().find(fits).unwrap_or(1) }
            }
        };
        let (area, columns) = columns(&s, id);
        assert_eq!((options(&s, id).columns, columns.len()), (want, want as usize), "case {case}: {set} in {width}");
        let wide = if kind == "fixedWidth" { least } else { each(want).max(0.0) };
        assert!(columns.iter().all(|c| (c.width() - wide).abs() < 1e-6), "case {case}: {columns:?}, not {wide} wide");
        assert!(columns.windows(2).all(|w| (w[1].x0 - w[0].x1 - gutter).abs() < 1e-6), "case {case}: the gutter");
        assert!((columns[0].x0 - area.x0).abs() < 1e-6 && (want == 1 || columns[columns.len() - 1].x1 <= area.x1 + 0.011), "case {case}");
    }
}

#[test]
fn scaling_the_text_with_the_frame_keeps_the_columns() {
    for kind in ["fixedWidth", "flexibleWidth"] {
        let mut s = session();
        let set = json!({"columnsKind": kind, "columnWidth": 80, "columnMaxWidth": 130, "gutter": 10, "columns": 3, "inset": 4});
        let id = frame(&mut s, 330.0, false, set);
        let before = options(&s, id);
        assert!(before.columns > 1);
        s.execute("transform.scale", &json!({"sx": 2.0, "sy": 2.0})).unwrap();
        let after = options(&s, id);
        assert_eq!(after.columns, before.columns, "{kind}");
        let k = after.column_width / before.column_width;
        assert!(k > 1.9 && (after.gutter - before.gutter * k).abs() < 1e-6 && (after.column_max_width - before.column_max_width * k).abs() < 1e-6);
    }
}

/// A file's own count stays until the frame is resized or its columns are changed.
#[test]
fn a_count_from_a_file_stays_while_the_frame_keeps_its_size() {
    let mut s = session();
    let id = frame(&mut s, 300.0, false, json!({"columnsKind": "flexibleWidth", "columnWidth": 80, "columnMaxWidth": 120, "gutter": 10}));
    let formula = options(&s, id).columns;
    let doc = std::sync::Arc::make_mut(&mut s.doc_mut().unwrap().doc);
    doc.item_mut(id).unwrap().text_frame_mut().unwrap().options.columns = 7;
    s.execute("transform.move", &json!({"dx": 20, "dy": 5})).unwrap();
    s.execute("object.textFrameOptions", &json!({"balanceColumns": true})).unwrap();
    assert_eq!(options(&s, id).columns, 7);
    s.execute("object.textFrameOptions", &json!({"gutter": 10})).unwrap();
    assert_eq!(options(&s, id).columns, formula);
}

#[test]
fn a_kind_with_a_width_starts_from_the_columns_shown() {
    let mut s = session();
    let id = frame(&mut s, 320.0, false, json!({"columns": 3, "gutter": 10, "inset": 5}));
    let was = (size(&s, id), columns(&s, id).1);
    s.execute("object.textFrameOptions", &json!({"columnsKind": "fixedWidth"})).unwrap();
    let close = |a: &[Rect], b: &[Rect]| a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a.x0 - b.x0).abs() < 1e-6 && (a.x1 - b.x1).abs() < 1e-6);
    assert!((size(&s, id).width() - was.0.width()).abs() < 1e-6 && close(&columns(&s, id).1, &was.1), "nothing moves");
    assert_eq!(options(&s, id).column_max_width, 0.0, "Fixed Width has no maximum to save");
    s.execute("object.textFrameOptions", &json!({"columnsKind": "fixedNumber"})).unwrap();
    s.execute("object.textFrameOptions", &json!({"columnsKind": "flexibleWidth"})).unwrap();
    let o = options(&s, id);
    assert!(o.columns_kind == ColumnsKind::FlexibleWidth && o.column_max_width > o.column_width && o.column_width > 0.0);
}

#[test]
fn a_maximum_below_the_width_is_refused_and_changes_nothing() {
    let mut s = session();
    let id = frame(&mut s, 300.0, false, json!({"columns": 2}));
    let (before, steps) = (s.doc().unwrap().doc.clone(), undo_steps(&s));
    for bad in [
        json!({"columnsKind": "flexibleWidth", "columnWidth": 80, "columnMaxWidth": 60}),
        json!({"columnMaxWidth": -1}),
        json!({"columnMaxWidth": "wide"}),
        json!({"columnRuleType": "wavy"}),
        json!({"columnRuleLength": 3}),
        json!({"columnRuleOverprint": "yes"}),
    ] {
        assert!(s.execute("object.textFrameOptions", &bad).is_err(), "{bad}");
        assert!(std::sync::Arc::ptr_eq(&before, &s.doc().unwrap().doc) && undo_steps(&s) == steps, "{bad}");
    }
    let style = json!({"name": "Narrow", "textFrame": {"columnsKind": "flexibleWidth", "columnWidth": 80, "columnMaxWidth": 60}});
    assert!(s.execute("style.object.create", &style).is_err());
    assert_eq!(options(&s, id).columns, 2);
}

/// The size of each frame gives its count, not the style.
#[test]
fn an_object_style_with_column_widths_counts_per_frame() {
    let mut s = session();
    let style = json!({"name": "Flexible", "textFrame": {"columnsKind": "flexibleWidth", "columnWidth": 80, "columnMaxWidth": 120, "gutter": 10}});
    s.execute("style.object.create", &style).unwrap();
    let (narrow, wide) = (frame(&mut s, 100.0, false, json!({})), frame(&mut s, 450.0, false, json!({})));
    s.execute("style.object.apply", &json!({"name": "Flexible", "ids": [narrow.0, wide.0]})).unwrap();
    assert_eq!(options(&s, narrow).columns, 1);
    assert!(options(&s, wide).columns > 2);
}

/// Only text frames have the options: with other objects selected the menu item is off, and beside a
/// text frame they are passed over.
#[test]
fn text_frame_options_need_a_text_frame_in_the_selection() {
    let mut s = session();
    let shape = s.execute("frame.create", &json!({"rect": [300, 300, 400, 400]})).unwrap()["id"].as_u64().unwrap();
    s.execute("selection.set", &json!({"ids": [shape]})).unwrap();
    let on = |s: &Session| s.commands().into_iter().find(|c| c.id == "object.textFrameOptions").unwrap().enabled;
    assert!(!on(&s));
    assert!(s.execute("object.textFrameOptions", &json!({"columns": 2})).is_err());
    let id = frame(&mut s, 200.0, false, json!({}));
    s.execute("selection.set", &json!({"ids": [shape, id.0]})).unwrap();
    assert!(on(&s));
    s.execute("object.textFrameOptions", &json!({"columns": 2})).unwrap();
    assert_eq!(options(&s, id).columns, 2);
}
