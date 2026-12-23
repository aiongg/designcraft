//! `story.counts`, and `text.select` and `story.replaceRange` in a table cell or a footnote.
use designcraft_doc::{CellAddr, ChangeMark, Condition, INDEX_MARK, ParaFormat, Story, StoryId, Table};
use designcraft_engine::Session;
use serde_json::{Value, json};

fn story_in(rect: [f64; 4], text: &str) -> (Session, StoryId) {
    let mut s = Session::new();
    s.execute("file.new", &json!({})).unwrap();
    let frame = s.execute("frame.create", &json!({"rect": rect, "content": "text", "text": text})).unwrap();
    (s, StoryId(frame["story"].as_u64().unwrap()))
}

fn text(s: &Session, sid: StoryId, cell: Option<CellAddr>) -> String {
    s.doc().unwrap().doc.text_story(sid, cell).unwrap().text.clone()
}

fn chars_and_words(s: &mut Session, params: Value) -> (u64, u64) {
    let r = s.execute("story.counts", &params).unwrap();
    (r["characters"].as_u64().unwrap(), r["words"].as_u64().unwrap())
}

#[test]
fn counts_are_of_the_text_as_it_reads() {
    let (mut s, sid) = story_in([36.0, 36.0, 400.0, 400.0], "Cats\u{2028}sat. 漢字 drop hide\nword");
    let whole = json!({"story": sid.0});
    // Without the line break and the return; each ideograph is a word.
    let (mut chars, mut words) = (4 + 5 + 3 + 5 + 4 + 4, 7);
    assert_eq!(chars_and_words(&mut s, whole.clone()), (chars, words));

    // Markers don't count, nor split a word, and a footnote's text isn't the story's.
    let note = s
        .edit(|d, _| {
            let st = d.story_mut(sid).unwrap();
            st.insert(st.len() - 2, &INDEX_MARK.to_string());
            Ok(st.insert_note(4, "Its own text", ParaFormat::default()).unwrap())
        })
        .unwrap();
    assert_eq!(chars_and_words(&mut s, whole.clone()), (chars, words));
    let note = json!({"table": u64::MAX, "row": note, "col": 0});
    assert_eq!(chars_and_words(&mut s, json!({"story": sid.0, "cell": note})), (12, 3));

    // Deleted and hidden text.
    let find = |s: &Session, what: &str| text(s, sid, None).find(what).unwrap();
    let (drop, hide) = (find(&s, "drop"), find(&s, "hide"));
    s.edit(|d, _| {
        d.conditions.push(Condition { name: "Draft".into(), color: [0, 0, 0], visible: true });
        let st = d.story_mut(sid).unwrap();
        st.format_chars(drop..drop + 5, |f| f.over.change = Some(ChangeMark::Deleted));
        st.format_chars(hide..hide + 4, |f| f.over.conditions = Some(vec!["Draft".into()]));
        Ok(())
    })
    .unwrap();
    (chars, words) = (chars - 5, words - 1);
    assert_eq!(chars_and_words(&mut s, whole.clone()), (chars, words), "without the deleted word");
    s.execute("condition.options", &json!({"name": "Draft", "visible": false})).unwrap();
    (chars, words) = (chars - 4, words - 1);
    assert_eq!(chars_and_words(&mut s, whole.clone()), (chars, words), "without the hidden word");

    // A variable counts as what it shows.
    s.execute("variables.define", &json!({"name": "Motto", "type": "custom", "text": "two words"})).unwrap();
    s.execute("text.select", &json!({"story": sid.0, "anchor": text(&s, sid, None).len()})).unwrap();
    s.execute("text.insert", &json!({"text": " "})).unwrap();
    s.execute("variables.insert", &json!({"name": "Motto"})).unwrap();
    (chars, words) = (chars + 1 + 9, words + 2);
    assert_eq!(chars_and_words(&mut s, whole.clone()), (chars, words));

    // The text of a table's cells counts only as theirs, without the tables nested in it.
    let paragraphs = s.execute("story.counts", &whole).unwrap()["paragraphs"].as_u64().unwrap();
    let table = s
        .edit(|d, _| {
            let (outer_id, inner_id) = (d.alloc(), d.alloc());
            let cell = |text: &str| Story::with_text(StoryId(0), text, ParaFormat::default());
            let mut inner = Table::new(inner_id, 1, 1, 0, 0, 80.0);
            inner.cell_mut(0, 0).unwrap().text = cell("deep");
            let mut outer = Table::new(outer_id, 1, 2, 0, 0, 200.0);
            outer.cell_mut(0, 1).unwrap().text = cell("covered");
            let owner = outer.cell_mut(0, 0).unwrap();
            owner.col_span = 2;
            owner.text = cell("aa\nbb");
            owner.text.insert_table(5, inner);
            let st = d.story_mut(sid).unwrap();
            st.insert_table(st.len(), outer);
            Ok(outer_id)
        })
        .unwrap();
    let r = s.execute("story.counts", &whole).unwrap();
    assert_eq!((r["characters"].as_u64(), r["words"].as_u64()), (Some(chars), Some(words)), "{r}");
    assert!(r["paragraphs"].as_u64().unwrap() <= paragraphs + 2, "the cells' paragraphs aren't the story's: {r}");
    let cell = |col: usize| json!({"story": sid.0, "cell": {"table": table, "row": 0, "col": col}});
    assert_eq!(chars_and_words(&mut s, cell(0)), (4, 2));
    for col in [1, 2] {
        assert!(s.execute("story.counts", &cell(col)).is_err(), "column {col} is no cell of its own");
    }
}

#[test]
fn a_selection_is_counted_by_itself_and_a_caret_counts_the_story() {
    let body = "Öne two.\nThree four five.\nSix.";
    let (mut s, sid) = story_in([36.0, 36.0, 400.0, 400.0], body);
    let at = |what: &str| body.find(what).unwrap();
    let caret = |s: &mut Session, a: usize, b: usize| {
        s.execute("text.select", &json!({"story": sid.0, "anchor": a, "focus": b})).unwrap();
        s.execute("story.counts", &json!({})).unwrap()
    };

    let story = caret(&mut s, at("two"), at("two"));
    assert_eq!(story, json!({"characters": 28, "words": 6, "lines": 3, "paragraphs": 3, "oversetCharacters": 0, "position": 5, "scope": "story"}));
    let (a, b) = (at("four"), at("\nSix"));
    let selected = caret(&mut s, a, b);
    assert_eq!(
        selected,
        json!({"characters": 10, "words": 2, "lines": 1, "paragraphs": 1, "oversetCharacters": 0, "position": 25, "scope": "selection"})
    );
    // The same range by its offsets, the other way round.
    assert_eq!(s.execute("story.counts", &json!({"story": sid.0, "from": b, "to": a})).unwrap(), selected);
    // A paragraph taken with its return doesn't touch the next one.
    let first = caret(&mut s, 0, at("Three"));
    assert_eq!((&first["paragraphs"], &first["lines"]), (&json!(1), &json!(1)));
    // Offsets inside a character and past the end.
    let inside = s.execute("story.counts", &json!({"from": 1, "to": 1})).unwrap();
    assert_eq!((&inside["position"], &inside["scope"]), (&json!(1), &json!("story")));
    let past = s.execute("story.counts", &json!({"from": 0, "to": u64::MAX})).unwrap();
    assert_eq!((&past["characters"], &past["scope"]), (&story["characters"], &json!("selection")));

    let unknown = s.execute("story.counts", &json!({"story": 999_999})).unwrap_err().to_string();
    assert!(unknown.contains("no story"), "{unknown}");
    s.execute("story.setText", &json!({"story": sid.0, "text": ""})).unwrap();
    let empty = s.execute("story.counts", &json!({"story": sid.0})).unwrap();
    assert_eq!((&empty["characters"], &empty["words"], &empty["paragraphs"]), (&json!(0), &json!(0), &json!(1)));
}

#[test]
fn overset_text_has_no_lines_and_is_counted_apart() {
    let body = "One two.\nThree four five.\nSix.";
    let (mut s, sid) = story_in([36.0, 36.0, 400.0, 60.0], body);
    let from = s.execute("story.get", &json!({"story": sid.0})).unwrap()["overset"].as_u64().unwrap() as usize;
    let r = s.execute("story.counts", &json!({"story": sid.0})).unwrap();
    let past = body[from..].chars().filter(|c| *c != '\n').count();
    assert!(past > 0 && r["oversetCharacters"] == json!(past), "{r}");
    assert!(r["lines"].as_u64() < r["paragraphs"].as_u64(), "{r}");
    // Only the part of a selection past the frame.
    let r = s.execute("story.counts", &json!({"story": sid.0, "from": 0, "to": from})).unwrap();
    assert_eq!(r["oversetCharacters"], json!(0), "{r}");
}

#[test]
fn replace_range_edits_a_footnotes_text_in_one_step() {
    let (mut s, sid) = story_in([36.0, 36.0, 400.0, 400.0], "Body text");
    s.execute("text.select", &json!({"story": sid.0, "anchor": 4})).unwrap();
    let id = s.execute("footnote.insert", &json!({"text": "The note"})).unwrap()["id"].as_u64().unwrap();
    let note = CellAddr::footnote(id);
    let body = text(&s, sid, None);
    let caret = |s: &Session| s.doc().unwrap().selection.text.unwrap();
    let before = caret(&s);
    assert_eq!(before.cell, Some(note), "the caret is in the footnote");

    let edit = |id: u64| json!({"story": sid.0, "cell": {"table": u64::MAX, "row": id, "col": 0}, "start": 0, "end": 3, "text": "First"});
    s.execute("story.replaceRange", &edit(id)).unwrap();
    assert_eq!(text(&s, sid, Some(note)), "First note");
    assert_eq!(text(&s, sid, None), body, "the body is unchanged");
    assert_eq!((caret(&s).cell, caret(&s).focus), (Some(note), before.focus + 2), "the caret keeps its character");
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(text(&s, sid, Some(note)), "The note");

    let err = s.execute("story.replaceRange", &edit(id + 1000)).unwrap_err().to_string();
    assert!(err.contains("no such footnote"), "{err}");
}

/// Text put in right after hidden text is hidden too, unless the command asks for visible text.
#[test]
fn replace_range_puts_visible_text_beside_hidden_text() {
    let (mut s, sid) = story_in([36.0, 36.0, 400.0, 400.0], "one two");
    s.edit(|d, _| {
        d.conditions.push(Condition { name: "Draft".into(), color: [0, 0, 0], visible: false });
        d.story_mut(sid).unwrap().format_chars(0..3, |f| f.over.conditions = Some(vec!["Draft".into()]));
        Ok(())
    })
    .unwrap();
    let hidden = |s: &Session| {
        let doc = &s.doc().unwrap().doc;
        doc.hidden_ranges(doc.story(sid).unwrap()).iter().map(|r| (r.start, r.end)).collect::<Vec<_>>()
    };
    s.execute("story.replaceRange", &json!({"story": sid.0, "start": 3, "end": 3, "text": "X", "visible": true})).unwrap();
    assert_eq!(hidden(&s), [(0, 3)]);
    s.execute("story.replaceRange", &json!({"story": sid.0, "start": 3, "end": 3, "text": "Y"})).unwrap();
    assert_eq!(hidden(&s), [(0, 4)]);
}

#[test]
fn text_select_takes_a_cell_or_a_footnote() {
    let (mut s, sid) = story_in([36.0, 36.0, 400.0, 400.0], "Body text");
    let (table, note) = s
        .edit(|d, _| {
            let id = d.alloc();
            let mut table = Table::new(id, 1, 2, 0, 0, 200.0);
            table.cell_mut(0, 1).unwrap().text = Story::with_text(StoryId(0), "Çell", ParaFormat::default());
            let st = d.story_mut(sid).unwrap();
            let note = st.insert_note(4, "The note", ParaFormat::default()).unwrap();
            st.insert_table(st.len(), table);
            Ok((id, note))
        })
        .unwrap();
    let select = |cell: CellAddr, focus: usize| json!({"story": sid.0, "cell": cell, "anchor": 1, "focus": focus});
    let selected = |s: &Session| s.doc().unwrap().selection.text.map(|t| (t.cell, t.anchor, t.focus)).unwrap();

    // Offsets are held to the cell's text and its characters, not the story's.
    let cell = CellAddr { table, row: 0, col: 1 };
    s.execute("text.select", &select(cell, 100)).unwrap();
    assert_eq!(selected(&s), (Some(cell), 0, "Çell".len()));

    let note = CellAddr::footnote(note);
    s.execute("text.select", &select(note, 3)).unwrap();
    assert_eq!(selected(&s), (Some(note), 1, 3));
    let err = s.execute("text.select", &select(CellAddr { row: note.row + 1000, ..note }, 3)).unwrap_err().to_string();
    assert!(err.contains("text.select") && err.contains("no such footnote"), "{err}");
    assert_eq!(selected(&s), (Some(note), 1, 3), "a refusal leaves the selection");
}
