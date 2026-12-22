//! Tab stop alignment, the indents by the position of their markers, and the default tab stops of an open document.

use std::sync::Arc;

use designcraft_doc::{ItemId, StoryId};
use designcraft_engine::Session;
use designcraft_engine::cmd::tabs::{Indents, Marker};
use serde_json::{Value, json};

const WORDS: &str = "One two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen";

/// A document with the caret in `text` in a frame 300 pt wide, the frame's id and its story.
fn session(text: &str) -> (Session, ItemId, StoryId) {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let f = s.execute("frame.create", &json!({"rect": [72, 72, 372, 400], "content": "text", "text": text})).unwrap();
    s.execute("text.select", &json!({"story": f["story"], "anchor": 0, "focus": 0})).unwrap();
    (s, ItemId(f["id"].as_u64().unwrap()), StoryId(f["story"].as_u64().unwrap()))
}

fn get(s: &mut Session) -> Value {
    s.execute("type.tabs.get", &json!({})).unwrap()
}

fn indents(s: &mut Session) -> Indents {
    let v = get(s);
    let number = |key: &str| v[key].as_f64().unwrap();
    Indents::new(number("leftIndent"), number("firstLineIndent"), number("rightIndent"), number("width"), v["direction"] == "rtl")
}

fn undo_steps(s: &Session) -> usize {
    s.doc().unwrap().history.undo.len()
}

/// Each call moves the stop on to another alignment, until it is what it was, with the character it aligns on; one undo
/// step each. An index with no stop changes nothing.
#[test]
fn cycling_a_stop_goes_through_every_alignment_and_back() {
    let (mut s, _, _) = session("a\tb");
    s.execute("type.tabs.add", &json!({"position": 72, "align": "char", "alignOn": ":", "leader": "."})).unwrap();
    let (first, before) = (get(&mut s)["tabs"][0].clone(), undo_steps(&s));
    let seen: Vec<Value> = (0..4)
        .map(|_| {
            s.execute("type.tabs.cycle", &json!({"index": 0})).unwrap();
            get(&mut s)["tabs"][0].clone()
        })
        .collect();
    let aligns: std::collections::BTreeSet<&str> = seen.iter().map(|stop| stop["align"].as_str().unwrap()).collect();
    assert_eq!((aligns.len(), &seen[3]), (4, &first), "{seen:?}");
    assert_eq!(undo_steps(&s), before + 4);
    let doc = s.doc().unwrap().doc.clone();
    let refused = s.execute("type.tabs.cycle", &json!({"index": 9})).unwrap_err().to_string();
    assert!(refused.contains("tab stop index out of range"), "{refused}");
    assert!(Arc::ptr_eq(&doc, &s.doc().unwrap().doc) && undo_steps(&s) == before + 4);
}

/// `type.tabs.indent` puts a marker where it is asked for and the text follows it: the lines of the page start at the
/// first-line marker and the marker of the indent below it, on the right in a right-to-left paragraph. A position the
/// marker can't have takes the nearest it can.
#[test]
fn an_indent_marker_goes_where_the_lines_start() {
    for rtl in [false, true] {
        let (mut s, _, story) = session(WORDS);
        if rtl {
            s.execute("type.para", &json!({"attrs": {"direction": "rightToLeft", "align": "right"}})).unwrap();
        }
        s.execute("type.para", &json!({"attrs": {"leftIndent": 40, "rightIndent": 30, "firstLineIndent": -12}})).unwrap();
        for marker in Marker::ALL {
            for position in [100.0, 0.0, 5000.0] {
                let old = indents(&mut s);
                assert_eq!(old.rtl, rtl);
                let steps = undo_steps(&s);
                let answer = s.execute("type.tabs.indent", &json!({"marker": marker.name(), "position": position})).unwrap();
                assert_eq!(undo_steps(&s), steps + 1);
                let new = indents(&mut s);
                assert_eq!(answer[marker.attr()], get(&mut s)[marker.attr()]);
                let what = format!("rtl {rtl}, {marker:?} to {position}: {old:?}, then {new:?}");
                // Only the marker's own indent changes, so the first line goes along with the marker below it.
                for other in Marker::ALL.into_iter().filter(|m| *m != marker) {
                    let same = |i: Indents| match other {
                        Marker::First => i.first_line,
                        Marker::Left => i.left,
                        Marker::Right => i.right,
                    };
                    assert_eq!(same(old), same(new), "{what}");
                }
                if old.clamp(marker, position) == position {
                    assert!((new.position(marker) - position).abs() < 1e-6, "{what}");
                }
                assert!(new.position(Marker::First) >= -1e-6 && new.start() >= 0.0 && new.end() >= 0.0, "{what}");
                assert!(new.start() + new.end() <= new.width + 1e-6, "{what}");
                // Room for words on every line: compare with the page.
                if new.width - new.end() - new.start().max(new.position(Marker::First)) > 60.0 {
                    let cs = s.cache.get(&s.doc().unwrap().doc, story, None);
                    let column = cs.frames[0].columns[0];
                    let starts: Vec<f64> = cs.frames[0]
                        .lines
                        .iter()
                        .map(|l| {
                            let shown = l.glyphs.iter().filter(|g| g.visible && g.adv > 0.0);
                            if rtl {
                                shown.map(|g| column.x1 - g.x - g.adv).fold(f64::INFINITY, f64::min)
                            } else {
                                shown.map(|g| g.x - column.x0).fold(f64::INFINITY, f64::min)
                            }
                        })
                        .collect();
                    assert!((starts[0] - new.position(Marker::First)).abs() < 0.01, "{what}: {starts:?}");
                    assert!((starts[1] - new.start()).abs() < 0.01, "{what}: {starts:?}");
                }
                s.execute("edit.undo", &json!({})).unwrap();
            }
        }
        for bad in [json!({"marker": "last", "position": 1}), json!({"marker": "left"}), json!({"marker": "left", "position": "NaN"})] {
            assert!(s.execute("type.tabs.indent", &bad).is_err(), "{bad}");
        }
    }
}

/// In a table cell the ruler is as wide as the cell's text, so the right marker counts from the cell's edge.
#[test]
fn a_table_cells_ruler_is_as_wide_as_its_text() {
    let (mut s, id, story) = session("");
    let table = s.execute("table.insert", &json!({"rows": 1, "cols": 3})).unwrap()["table"].clone();
    let frame = s.doc().unwrap().doc.item(id).unwrap().inner_bounds().width();
    s.execute("text.select", &json!({"story": story.0, "cell": {"table": table, "row": 0, "col": 1}, "anchor": 0, "focus": 0})).unwrap();
    let old = indents(&mut s);
    assert!(old.width < frame / 3.0, "{old:?}");
    s.execute("type.tabs.indent", &json!({"marker": "right", "position": old.width - 10.0})).unwrap();
    assert!((indents(&mut s).right - 10.0).abs() < 1e-6);
    let column = get(&mut s)["column"].clone();
    assert!(column[0].as_f64().unwrap() > old.width, "the second cell is right of the first: {column}");
}

/// Another ruler unit moves the default tab stops of an open document with the current rules, and refits an auto-size
/// frame around them, in one undo step. In a document with earlier rules nothing is composed again.
#[test]
fn a_new_ruler_unit_moves_default_tabs_under_the_current_rules_only() {
    let (mut s, id, story) = session("A\tB");
    s.execute("object.textFrameOptions", &json!({"ids": [id.0], "autoSize": "heightAndWidth", "autoSizeReference": "topLeft"})).unwrap();
    let composed = |s: &Session| s.cache.get(&s.doc().unwrap().doc, story, None);
    let state = |s: &mut Session| {
        let b = composed(s).frames[0].lines[0].glyphs.iter().rfind(|g| g.visible).unwrap().x;
        let interval = get(s)["defaultInterval"].as_f64().unwrap();
        [b, interval, s.doc().unwrap().doc.item(id).unwrap().inner_bounds().width()]
    };
    let picas = state(&mut s);
    let steps = undo_steps(&s);
    s.execute("document.preferences", &json!({"horizontalUnits": "millimeters"})).unwrap();
    let metric = state(&mut s);
    assert!(metric.iter().zip(&picas).all(|(new, old)| new < old), "tab, interval, frame width: {picas:?}, then {metric:?}");
    assert_eq!(undo_steps(&s), steps + 1);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(state(&mut s), picas);

    s.execute("doc.setCompositionRevision", &json!({"revision": 1, "allowDowngrade": true})).unwrap();
    let old = (state(&mut s), composed(&s));
    s.execute("document.preferences", &json!({"horizontalUnits": "millimeters"})).unwrap();
    assert_eq!(state(&mut s), old.0);
    assert!(Arc::ptr_eq(&composed(&s), &old.1), "the composition is kept");
}
