//! `text.insertBreak`: what each kind puts in the text, and where a break that moves text on is refused.

use designcraft_engine::Session;
use designcraft_engine::cmd::text::{BREAKS, FOOTNOTE_NOT_SPLIT, NO_BREAK_HERE};
use serde_json::{Value, json};

fn framed(text: &str) -> (Session, u64) {
    let mut s = Session::new();
    s.execute("file.new", &json!({"pages": 1})).unwrap();
    let frame = s.execute("frame.create", &json!({"rect": [72, 72, 400, 400], "content": "text", "text": text})).unwrap();
    (s, frame["story"].as_u64().unwrap())
}

fn select(s: &mut Session, story: u64, cell: Value, anchor: usize, focus: usize) {
    let mut p = json!({"story": story, "anchor": anchor, "focus": focus});
    if !cell.is_null() {
        p["cell"] = cell;
    }
    s.execute("text.select", &p).unwrap();
}

/// The text the caret is in and the caret's place in it.
fn at_caret(s: &Session) -> (String, usize) {
    let st = s.doc().unwrap();
    let t = st.selection.text.unwrap();
    (st.doc.text_story(t.story, t.cell).unwrap().text.clone(), t.focus)
}

#[test]
fn each_kind_replaces_the_selection_in_one_undo_step() {
    for (kind, ch, _) in BREAKS {
        let (mut s, story) = framed("alpha beta gamma");
        select(&mut s, story, Value::Null, 6, 10);
        let r = s.execute("text.insertBreak", &json!({"kind": kind})).unwrap();
        // A break that moves the text after it on ends its paragraph too.
        let put = if designcraft_doc::is_break_char(ch) { format!("{ch}\n") } else { ch.to_string() };
        assert_eq!(at_caret(&s), (format!("alpha {put} gamma"), 6 + put.len()), "{kind}");
        assert_eq!(r["offset"], 6, "{kind}: {r}");
        s.execute("edit.undo", &json!({})).unwrap();
        assert_eq!(at_caret(&s).0, "alpha beta gamma", "{kind}");
    }
    let (mut s, story) = framed("alpha");
    select(&mut s, story, Value::Null, 2, 2);
    assert!(s.execute("text.insertBreak", &json!({"kind": "sideways"})).unwrap_err().to_string().contains("unknown break kind"));
}

/// Sessions with the caret where text doesn't flow from frame to frame.
fn places_without_flow() -> [(&'static str, Session); 4] {
    let (mut footnote, story) = framed("Body text");
    select(&mut footnote, story, Value::Null, 4, 4);
    footnote.execute("footnote.insert", &json!({})).unwrap();
    footnote.execute("text.insert", &json!({"text": "A source."})).unwrap();

    let (mut path, _) = framed("");
    let line = path.execute("line.create", &json!({"a": [72, 500], "b": [500, 500]})).unwrap()["id"].clone();
    path.execute("type.onPath", &json!({"id": line, "text": "Along"})).unwrap();

    let (mut header, story) = framed("");
    select(&mut header, story, Value::Null, 0, 0);
    let table = header.execute("table.insert", &json!({"rows": 2, "cols": 1, "headerRows": 1})).unwrap()["table"].clone();
    select(&mut header, story, json!({"table": table, "row": 0, "col": 0}), 0, 0);

    let (mut nested, story) = framed("");
    select(&mut nested, story, Value::Null, 0, 0);
    nested.execute("table.insert", &json!({"rows": 2, "cols": 1})).unwrap();
    let inner = nested.execute("table.insert", &json!({"rows": 2, "cols": 1})).unwrap()["table"].clone();
    select(&mut nested, story, json!({"table": inner, "row": 1, "col": 0}), 0, 0);

    [("footnote", footnote), ("path", path), ("header row", header), ("nested table", nested)]
}

#[test]
fn breaks_that_move_text_on_are_refused_where_text_does_not_flow() {
    for (place, mut s) in places_without_flow() {
        let before = at_caret(&s);
        // A footnote takes the column break: see below.
        for (kind, ch, _) in BREAKS.into_iter().filter(|(kind, ..)| (place, *kind) != ("footnote", "column")) {
            let done = s.execute("text.insertBreak", &json!({"kind": kind}));
            if designcraft_doc::is_break_char(ch) {
                assert_eq!(done.unwrap_err().to_string(), NO_BREAK_HERE, "{kind} in a {place}");
                assert_eq!(at_caret(&s), before, "{kind} in a {place}");
            }
        }
        // The other three went in, in the menu's order.
        let typed: String = BREAKS.iter().map(|(_, ch, _)| *ch).filter(|ch| !designcraft_doc::is_break_char(*ch)).collect();
        assert!(at_caret(&s).0.contains(&typed), "{place}: {:?}", at_caret(&s).0);
    }
}

/// A column break in a footnote says where the footnote splits. Footnotes stay whole, which the result says.
#[test]
fn a_footnote_takes_a_column_break_and_says_that_it_does_not_split() {
    let (mut s, story) = framed("Body text");
    select(&mut s, story, Value::Null, 4, 4);
    s.execute("footnote.insert", &json!({"text": "A source."})).unwrap();
    let r = s.execute("text.insertBreak", &json!({"kind": "column"})).unwrap();
    assert_eq!(r["notApplied"][0]["reason"], FOOTNOTE_NOT_SPLIT, "{r}");
    assert!(at_caret(&s).0.contains("\u{E002}\n"), "{:?}", at_caret(&s).0);
}

/// The endnote frame's text is made from the endnotes after each edit, so no break would stay in it.
#[test]
fn the_endnote_frame_takes_no_break() {
    let (mut s, story) = framed("Body text");
    select(&mut s, story, Value::Null, 4, 4);
    s.execute("endnote.insert", &json!({"text": "A source."})).unwrap();
    let notes = s.doc().unwrap().doc.endnote_story.unwrap();
    select(&mut s, notes.0, Value::Null, 0, 0);
    for (kind, ..) in BREAKS {
        assert_eq!(s.execute("text.insertBreak", &json!({"kind": kind})).unwrap_err().to_string(), NO_BREAK_HERE, "{kind}");
    }
}

/// In a body row of a table in a story's text the row moves on instead, as when the character is typed.
#[test]
fn a_break_in_a_body_row_sets_its_start_row() {
    let (mut s, story) = framed("");
    select(&mut s, story, Value::Null, 0, 0);
    let table = s.execute("table.insert", &json!({"rows": 2, "cols": 1})).unwrap()["table"].clone();
    select(&mut s, story, json!({"table": table, "row": 1, "col": 0}), 0, 0);
    let r = s.execute("text.insertBreak", &json!({"kind": "frame"})).unwrap();
    assert_eq!(r["startRow"], "nextFrame", "{r}");
    assert_eq!(at_caret(&s).0, "");
}
