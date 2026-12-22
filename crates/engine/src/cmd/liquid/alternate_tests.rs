//! Create Alternate Layout: what the copied pages, objects and stories are.

use std::sync::Arc;

use designcraft_doc::{
    AnchorPosition, AnchoredObject, CharAttrs, Document, ItemId, Kerning, LayoutText, Page, PageLabel, ParaFormat, Spread, Story, StoryId, StyleKind,
    Table,
};
use serde_json::{Value, json};

use crate::Session;

fn doc(s: &Session) -> &Document {
    &s.doc().unwrap().doc
}

#[track_caller]
fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

/// `pages` single-sided pages of 600 × 800 pt.
fn session(pages: usize) -> Session {
    let mut s = Session::new();
    run(&mut s, "file.new", json!({"pages": pages, "facingPages": false, "width": 600, "height": 800, "margins": 36}));
    s
}

/// A text frame on spread `spread` with `text` → the frame and its story.
fn text(s: &mut Session, spread: usize, rect: [f64; 4], text: &str) -> (u64, StoryId) {
    let r = run(s, "frame.create", json!({"spread": spread, "rect": rect, "content": "text", "text": text, "caret": false}));
    (r["id"].as_u64().unwrap(), StoryId(r["story"].as_u64().unwrap()))
}

/// The copy of story `of`, by its link.
fn copy_of(s: &Session, of: StoryId) -> Story {
    let mut copies = doc(s).stories.values().filter(|st| st.link.is_some_and(|(parent, _)| parent == of));
    let copy = copies.next().unwrap_or_else(|| panic!("no copy of story {}", of.0));
    assert!(copies.next().is_none(), "one copy of story {}", of.0);
    (**copy).clone()
}

fn links(s: &mut Session) -> Vec<Value> {
    run(s, "story.links", json!({})).as_array().unwrap().clone()
}

/// One story over the three pages of "Print", and one frame with a story of its own.
fn threaded() -> (Session, StoryId, StoryId) {
    let mut s = session(3);
    let (first, long) = text(&mut s, 0, [36.0, 36.0, 300.0, 200.0], "A story that runs over three pages");
    let (second, _) = text(&mut s, 1, [36.0, 36.0, 300.0, 300.0], "");
    let (third, _) = text(&mut s, 2, [36.0, 36.0, 300.0, 400.0], "");
    run(&mut s, "text.thread", json!({"from": first, "to": second}));
    run(&mut s, "text.thread", json!({"from": second, "to": third}));
    let (_, short) = text(&mut s, 0, [320.0, 36.0, 500.0, 200.0], "Short");
    (s, long, short)
}

#[test]
fn a_story_over_several_pages_is_one_linked_story_over_the_copies() {
    let (mut s, long, short) = threaded();
    let undo = s.doc().unwrap().history.undo.len();
    let r = run(&mut s, "layout.createAlternate", json!({"name": "Tablet H", "width": 1024, "height": 768}));
    assert_eq!((&r["pages"], &r["linked"]), (&json!(3), &json!(2)), "{r}");
    assert_eq!(links(&mut s).len(), 2, "one pair for each story, not for each page");
    let copy = copy_of(&s, long);
    let d = doc(&s);
    d.check().unwrap();
    let pages: Vec<usize> = copy.frames.iter().map(|f| d.page_of_item(*f).unwrap()).collect();
    assert_eq!(pages, [3, 4, 5], "threaded in the order of the source pages");
    let heights: Vec<f64> = copy.frames.iter().map(|f| d.item(*f).unwrap().bounds().height()).collect();
    assert!(heights.windows(2).all(|w| w[0] < w[1]), "each frame is the copy of its own page's: {heights:?}");
    assert_eq!(copy.text, d.story(long).unwrap().text);
    assert_eq!(copy_of(&s, short).text, "Short");
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1, "one undo step");

    // The copy follows on Update Link only.
    run(&mut s, "story.setText", json!({"story": long.0, "text": "Revised"}));
    assert_eq!(doc(&s).story(copy.id).unwrap().text, copy.text);
    assert_eq!(links(&mut s).iter().filter(|l| l["outOfDate"] == true).count(), 1);
    run(&mut s, "story.updateLink", json!({"story": copy.id.0}));
    assert_eq!(doc(&s).story(copy.id).unwrap().text, "Revised");
    assert_eq!(doc(&s).story(copy.id).unwrap().frames, copy.frames);
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(doc(&s).story(copy.id).unwrap().text, copy.text);
}

#[test]
fn without_link_stories_the_copies_are_stories_of_their_own() {
    let (mut s, long, short) = threaded();
    // A source story that is a linked copy itself: its copy isn't linked to that one's parent either.
    let linked = run(&mut s, "story.placeAndLink", json!({"story": short.0, "rect": [320, 300, 500, 400]}));
    let r = run(&mut s, "layout.createAlternate", json!({"name": "Detached", "width": 1024, "height": 768, "linkStories": false}));
    assert_eq!(r["linked"], 0);
    let pairs = links(&mut s);
    assert_eq!(pairs.iter().map(|l| &l["story"]).collect::<Vec<_>>(), [&linked["story"]], "only the link from before");
    let d = doc(&s);
    let copy = d.stories.values().find(|st| st.id != long && st.frames.len() == 3).expect("the copy is threaded over the copied pages").id;
    let before = d.story(copy).unwrap().text.clone();
    run(&mut s, "story.setText", json!({"story": long.0, "text": "Revised"}));
    run(&mut s, "story.updateLink", json!({}));
    assert_eq!(doc(&s).story(copy).unwrap().text, before);
}

#[test]
fn a_linked_source_story_is_the_parent_of_its_copy() {
    let mut s = session(1);
    let (_, original) = text(&mut s, 0, [36.0, 36.0, 200.0, 100.0], "Original");
    let child = run(&mut s, "story.placeAndLink", json!({"story": original.0, "rect": [36, 200, 200, 300]}));
    let child = StoryId(child["story"].as_u64().unwrap());
    let r = run(&mut s, "layout.createAlternate", json!({"name": "Wide", "width": 900, "height": 600}));
    assert_eq!(r["linked"], 2);
    let grandchild = doc(&s).stories.values().find(|st| st.link.is_some_and(|(parent, _)| parent == child));
    assert_eq!(grandchild.map(|st| st.text.as_str()), Some("Original"));
}

/// Where each object of the pages `pages` is: its height, which tells it from the others, and its left edge from its
/// page's.
fn places(d: &Document, pages: std::ops::Range<usize>) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    for sp in &d.spreads {
        for it in &sp.items {
            let at = d.page_of_item(it.id).unwrap();
            if pages.contains(&at) {
                out.push((it.bounds().height().round() as i64, (it.bounds().x0 - d.page(at).unwrap().x).round() as i64));
            }
        }
    }
    out.sort_unstable();
    out
}

/// In a right-to-left spread the left page's width decides where the first page, the right one, is.
#[test]
fn objects_keep_their_place_on_pages_of_different_widths() {
    for binding in ["leftToRight", "rightToLeft"] {
        let mut s = Session::new();
        run(&mut s, "file.new", json!({"pages": 5, "width": 400, "height": 600, "facingPages": true, "binding": binding}));
        for (page, width) in [(1, 300), (2, 350), (3, 500), (4, 250), (5, 450)] {
            run(&mut s, "layout.pageSize", json!({"pages": [page], "width": width}));
        }
        for (k, page) in (0..5).enumerate() {
            let d = doc(&s);
            let (si, x) = (d.page_loc(page).unwrap().0, d.page(page).unwrap().x);
            let left = x + 20.0 + k as f64;
            run(&mut s, "frame.create", json!({"spread": si, "rect": [left, 50, left + 80.0, 100 + 10 * k]}));
            run(&mut s, "guide.add", json!({"spread": si, "page": doc(&s).page_loc(page).unwrap().1, "orientation": "vertical", "position": left}));
        }
        let was = places(doc(&s), 0..5);
        assert_eq!(was.len(), 5);
        run(&mut s, "layout.alternate.duplicate", json!({"layout": 0}));
        let d = doc(&s);
        d.check().unwrap();
        assert_eq!(places(d, 5..10), was, "{binding}");
        let guide = |abs: usize| d.page(abs).map(|p| (p.guides[0].position - p.x).round());
        assert!((0..5).all(|abs| guide(abs) == guide(abs + 5)), "{binding}: a guide keeps its place on its page");
    }
}

#[test]
fn a_copied_page_keeps_what_is_set_on_it() {
    let mut s = session(3);
    let parent = doc(&s).parents[0].id;
    let on_parent = run(&mut s, "frame.create", json!({"spread": {"kind": "parent", "index": 0}, "rect": [40, 40, 100, 100]}));
    let on_parent = ItemId(on_parent["id"].as_u64().unwrap());
    s.edit(|d, _| {
        let page = |d: &mut Document, k: usize, f: &dyn Fn(&mut Page)| f(&mut Arc::<Spread>::make_mut(&mut d.spreads[k]).pages[0]);
        page(d, 0, &|p| {
            p.color_label = PageLabel::named("Red");
            p.local_margins = true;
            p.margins.top = 99.0;
            p.columns.count = 3;
            p.overridden = vec![on_parent];
        });
        page(d, 1, &|p| {
            (p.show_parent_items, p.view_rotation, p.width, p.height) = (false, 1, 500.0, 700.0);
        });
        Ok(())
    })
    .unwrap();
    run(&mut s, "liquid.pageRule", json!({"rule": "scale", "pages": [2]}));
    run(&mut s, "layout.spreadVisibility", json!({"spreads": [2], "hidden": true}));
    run(&mut s, "layout.alternate.duplicate", json!({"layout": 0}));
    let d = doc(&s);
    for abs in 0..3 {
        let (from, copy) = (d.page(abs).unwrap(), d.page(abs + 3).unwrap());
        assert_ne!(copy.id, from.id);
        assert_eq!(&Page { id: from.id, x: from.x, side: from.side, ..copy.clone() }, from, "page {}", abs + 1);
        assert_eq!(copy.parent, from.parent);
    }
    assert_eq!(d.page(3).unwrap().parent, Some(parent));
    assert_eq!(d.hidden_pages(), [2, 5]);
}

fn created(s: &mut Session, more: Value) -> Value {
    let mut p = json!({"name": "New"});
    p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    run(s, "layout.createAlternate", p)
}

#[test]
fn a_preset_and_an_orientation_give_the_size() {
    for (given, size) in [
        (json!({"preset": "Tablet 1024 × 1366"}), [1024.0, 1366.0]),
        (json!({"preset": "tablet 1024 × 1366", "orientation": "landscape", "width": 5, "height": 5}), [1366.0, 1024.0]),
        (json!({"preset": "Web 1024 × 768", "orientation": "landscape"}), [1024.0, 768.0]),
        (json!({"preset": "Web 1024 × 768", "orientation": "portrait"}), [768.0, 1024.0]),
        (json!({"width": 900, "height": 300, "orientation": "portrait"}), [300.0, 900.0]),
        (json!({"width": 500, "height": 500, "orientation": "landscape"}), [500.0, 500.0]),
        (json!({"width": 20000, "height": 0}), [15552.0, 1.0]),
        (json!({"width": 900, "height": 300, "preset": null, "orientation": null, "rule": null, "from": null}), [900.0, 300.0]),
    ] {
        let mut s = session(1);
        let r = created(&mut s, given.clone());
        assert_eq!(r["size"], json!(size), "{given}");
        let page = doc(&s).page(1).unwrap();
        assert_eq!([page.width, page.height], size, "{given}");
    }
}

/// Two pages of 600 × 800 pt: an Object-based one with a frame pinned left and right, and a Scale one with a frame.
fn with_rules() -> (Session, [ItemId; 2]) {
    let mut s = session(2);
    let ids = [0, 1].map(|spread| {
        let r = run(&mut s, "frame.create", json!({"spread": spread, "rect": [100, 100, 300, 200]}));
        ItemId(r["id"].as_u64().unwrap())
    });
    run(&mut s, "liquid.object", json!({"ids": [ids[0].0], "pinLeft": true, "pinRight": true, "resizeWidth": true, "resizeHeight": false}));
    run(&mut s, "liquid.pageRule", json!({"rule": "objectBased", "pages": [1]}));
    run(&mut s, "liquid.pageRule", json!({"rule": "scale", "pages": [2]}));
    (s, ids)
}

fn rules(s: &Session) -> Vec<Value> {
    doc(s).pages().map(|(_, _, p)| json!(p.liquid)).collect()
}

#[test]
fn the_copies_keep_their_rules_or_take_the_one_chosen() {
    let (mut s, ids) = with_rules();
    let before = doc(&s).clone();
    let only = |s: &Session, spread: usize| doc(s).spreads[spread].items.iter().next().unwrap().bounds();
    for rule in [json!({}), json!({"rule": "preserve"})] {
        let mut p = json!({"width": 1200, "height": 800});
        p.as_object_mut().unwrap().extend(rule.as_object().unwrap().clone());
        let r = created(&mut s, p);
        assert_eq!(rules(&s), ["objectBased", "scale", "objectBased", "scale"]);
        let (pinned, scaled) = (only(&s, 2), only(&s, 3));
        // 100 pt from the left edge and 300 from the right one of a page twice as wide.
        assert!((pinned.x0 - 100.0).abs() < 1e-6 && (pinned.x1 - 900.0).abs() < 1e-6, "{pinned:?}");
        assert!((scaled.width() - 200.0).abs() < 1e-6, "scaled by 1: {scaled:?}");
        assert_eq!(r["adapted"]["pages"], 2, "{r}");
        run(&mut s, "edit.undo", json!({}));
        assert_eq!(doc(&s), &before);
    }
    created(&mut s, json!({"width": 300, "height": 800, "rule": "scale"}));
    assert_eq!(rules(&s), ["objectBased", "scale", "scale", "scale"], "the source keeps its own");
    for spread in [2, 3] {
        let b = only(&s, spread);
        // Half the size about the centres (300, 400) and (150, 400).
        assert!((b.width() - 100.0).abs() < 1e-6 && (b.x0 - 50.0).abs() < 1e-6 && (b.y0 - 250.0).abs() < 1e-6, "{b:?}");
    }
    for id in ids {
        assert_eq!(doc(&s).item(id), before.item(id));
    }
}

#[test]
fn alternate_list_reads_the_layouts_back() {
    let (mut s, _, _) = threaded();
    run(&mut s, "liquid.pageRule", json!({"rule": "scale", "pages": [2]}));
    created(&mut s, json!({"name": "Wide", "width": 900, "height": 600, "rule": "off"}));
    created(&mut s, json!({"name": "Free", "preset": "Mobile 390 × 844", "linkStories": false}));
    let row = |name: &str, first: usize, size: [f64; 2], rule: &str, linked: usize| {
        json!({"name": name, "firstPage": first, "pages": 3, "width": size[0], "height": size[1], "rule": rule, "linkedStories": linked})
    };
    assert_eq!(
        run(&mut s, "layout.alternate.list", json!({})),
        json!([
            row("Layout 1", 1, [600.0, 800.0], "mixed", 0),
            row("Wide", 4, [900.0, 600.0], "off", 2),
            row("Free", 7, [390.0, 844.0], "mixed", 0),
        ])
    );
}

#[test]
fn bad_parameters_are_refused_before_anything_changes() {
    let mut s = session(1);
    let before = doc(&s).clone();
    let long = "x".repeat(101);
    for (given, says) in [
        (json!({"name": ""}), "a layout name has 1 to 100 characters"),
        (json!({"name": long}), "a layout name has 1 to 100 characters"),
        (json!({"name": 7}), "a layout name has 1 to 100 characters"),
        (json!({"width": null}), "`width` is a number"),
        (json!({"height": "tall"}), "`height` is a number"),
        (json!({"preset": "Nope"}), "no preset `Nope`"),
        (json!({"orientation": "sideways"}), "`orientation`: portrait|landscape"),
        (json!({"orientation": 1}), "`orientation`: portrait|landscape"),
        (json!({"rule": "stretch"}), "`rule`: preserve|off|scale"),
        (json!({"from": "Nope"}), "no layout"),
        (json!({"from": 7}), "no layout"),
        (json!({"linkStories": "yes"}), "`linkStories`: true or false"),
        (json!({"copyTextStyles": "no"}), "`copyTextStyles`: true or false"),
        (json!({"smartTextReflow": 1}), "`smartTextReflow`: true or false"),
    ] {
        let mut p = json!({"name": "New", "width": 300, "height": 200, "fromName": "Renamed"});
        p.as_object_mut().unwrap().extend(given.as_object().unwrap().clone());
        let e = s.execute("layout.createAlternate", &p).unwrap_err().to_string();
        assert!(e.contains(says), "{given}: {e}");
        assert_eq!(doc(&s), &before, "{given}");
        assert!(s.doc().unwrap().history.undo.is_empty(), "{given}");
    }
}

/// A story with two forced line breaks (one next to a space), a discretionary hyphen, a pair kerned by hand and bold
/// text; the same in a footnote, a table cell and an anchored frame.
fn fitted(s: &mut Session) -> StoryId {
    let (_, sid) = text(s, 0, [36.0, 36.0, 300.0, 400.0], "One\u{2028}two \u{2028}three dis\u{AD}play bold AV");
    let (note, _) = text(s, 0, [320.0, 36.0, 500.0, 100.0], "");
    s.edit(|d, _| {
        let anchored = d.take_item(ItemId(note))?;
        let shown = anchored.text_frame().unwrap().story;
        d.story_mut(shown).unwrap().insert(0, "In\u{2028}side");
        let st = d.story_mut(sid).unwrap();
        for (what, over) in [
            ("bold", CharAttrs { font_style: Some("Bold".into()), ..Default::default() }),
            ("A", CharAttrs { kerning: Some(Kerning::Manual(-80.0)), ..Default::default() }),
        ] {
            let at = st.text.find(what).unwrap();
            st.format_chars(at..at + what.len(), |f| f.over = over.clone());
        }
        st.insert_note(3, "A no\u{AD}te", ParaFormat::default()).unwrap();
        st.insert_object(0, AnchoredObject::new((*anchored).clone(), AnchorPosition::default()));
        let mut table = Table::new(1, 1, 1, 0, 0, 100.0);
        table.cells[0].text.insert(0, "Ce\u{2028}ll");
        st.insert_table(st.len(), table);
        Ok(())
    })
    .unwrap();
    doc(s).check().unwrap();
    sid
}

/// The text of story `sid` with that of its notes, cells and anchored frames, sorted.
fn all_text(d: &Document, sid: StoryId) -> Vec<String> {
    let st = d.story(sid).unwrap();
    let mut out = Vec::new();
    st.for_each_text(&mut |t| out.push(designcraft_doc::without_markers(&t.text).collect::<String>().trim_end().to_string()));
    for o in &st.objects {
        out.extend(all_text(d, o.item.text_frame().unwrap().story));
    }
    out.sort();
    out
}

#[test]
fn smart_text_reflow_takes_line_fitting_out_of_the_copy_only() {
    let mut s = session(1);
    let sid = fitted(&mut s);
    let source = doc(&s).story(sid).unwrap().clone();
    let r = created(&mut s, json!({"width": 400, "height": 700}));
    assert_eq!(r["reflowed"], json!({"lineBreaks": 0, "hyphens": 0, "kerning": 0}));
    assert_eq!(all_text(doc(&s), copy_of(&s, sid).id), all_text(doc(&s), sid), "off: the text is the source's");
    run(&mut s, "edit.undo", json!({}));

    let r = created(&mut s, json!({"width": 400, "height": 700, "smartTextReflow": true}));
    assert_eq!(r["reflowed"], json!({"lineBreaks": 4, "hyphens": 2, "kerning": 1}), "{r}");
    let copy = copy_of(&s, sid);
    assert_eq!(all_text(doc(&s), copy.id), ["A note", "Ce ll", "In side", "One two three display bold AV"]);
    let bold = copy.text.find("bold").unwrap();
    assert_eq!(copy.char_format_of(bold).over.font_style.as_deref(), Some("Bold"));
    assert!(copy.chars.iter().all(|r| r.format.over.kerning.is_none()));
    let d = doc(&s);
    d.check().unwrap();
    assert_eq!(d.story(sid), Some(&source), "the source keeps its line breaks, hyphens and kerning");
}

/// Styles "Body", "Head" (based on Body, next style Body) and "Heads/Sub" (based on Head, with "Emph" as a nested and a drop
/// cap style), the character style "Emph", and a text in all of them and in a built-in style, with a footnote, a table
/// cell and an anchored frame in Body.
fn styled(s: &mut Session) -> StoryId {
    run(s, "style.character.create", json!({"name": "Emph", "chars": {"fontStyle": "Italic"}}));
    run(s, "style.paragraph.create", json!({"name": "Body", "chars": {"size": 10}, "shortcut": "Cmd+Alt+1"}));
    run(s, "style.paragraph.create", json!({"name": "Head", "basedOn": "Body", "nextStyle": "Body", "chars": {"size": 20}}));
    run(s, "style.paragraph.create", json!({"name": "Heads/Sub", "basedOn": "Head", "para": {"dropCapStyle": "Emph"}}));
    let sid = fitted(s);
    s.edit(|d, _| {
        let anchored = d.story(sid).unwrap().objects[0].item.text_frame().unwrap().story;
        d.story_mut(anchored).unwrap().paras[0].style = "Body".into();
        let st = d.story_mut(sid).unwrap();
        st.insert(0, "Head\nSub\nBuilt in\n");
        for (para, style) in ["Head", "Heads/Sub", "[Basic Paragraph]", "Body"].into_iter().enumerate() {
            st.paras[para].style = style.into();
        }
        st.paras[3].para.number_char_style = Some("Emph".into());
        let at = st.text.find("bold").unwrap();
        st.format_chars(at..at + 4, |f| f.style = "Emph".into());
        Arc::make_mut(&mut st.notes[0]).text.paras[0].style = "Body".into();
        for table in st.tables.values_mut() {
            Arc::make_mut(table).cells[0].text.paras[0].style = "Body".into();
        }
        Ok(())
    })
    .unwrap();
    sid
}

/// The paragraph and character styles of story `sid`, with its notes, cells and anchored frames, each once.
fn styles_of(d: &Document, sid: StoryId) -> Vec<String> {
    let st = d.story(sid).unwrap();
    let mut out = Vec::new();
    st.for_each_text(&mut |t| {
        out.extend(t.paras.iter().map(|p| p.style.clone()));
        out.extend(t.paras.iter().filter_map(|p| p.para.number_char_style.clone()));
        out.extend(t.chars.iter().map(|r| r.format.style.clone()));
    });
    for o in &st.objects {
        out.extend(styles_of(d, o.item.text_frame().unwrap().story));
    }
    out.sort();
    out.dedup();
    out
}

#[test]
fn copied_text_styles_make_a_group_that_only_the_new_layout_uses() {
    let mut s = session(1);
    let sid = styled(&mut s);
    let source = doc(&s).story(sid).unwrap().clone();
    let undo = s.doc().unwrap().history.undo.len();
    let r = created(&mut s, json!({"name": "Phone V", "width": 390, "height": 844, "copyTextStyles": true}));
    assert_eq!(r["copiedStyles"], 4, "{r}");
    assert_eq!(s.doc().unwrap().history.undo.len(), undo + 1);
    let copy = copy_of(&s, sid).id;
    let d = doc(&s);
    d.check().unwrap();
    assert_eq!(styles_of(d, copy), ["Phone V/Body", "Phone V/Emph", "Phone V/Head", "Phone V/Heads/Sub", "[Basic Paragraph]", "[None]"]);
    assert_eq!(d.story(sid), Some(&source));
    let head = d.styles.para("Phone V/Head").unwrap();
    assert_eq!((head.based_on.as_deref(), head.next_style.as_deref()), (Some("Phone V/Body"), Some("Phone V/Body")));
    let sub = d.styles.para("Phone V/Heads/Sub").unwrap();
    assert_eq!((sub.based_on.as_deref(), sub.para.drop_cap_style.as_deref()), (Some("Phone V/Head"), Some("Phone V/Emph")));
    assert!(d.styles.para("Phone V/Body").unwrap().shortcut.is_empty(), "a chord belongs to one style");
    assert_eq!(d.styles.para("Head").unwrap().based_on.as_deref(), Some("Body"));

    // Neither side's styles change the other's text.
    let size = |s: &Session, name: &str| doc(s).styles.resolve_para_style(name).1.size;
    run(&mut s, "style.paragraph.edit", json!({"name": "Phone V/Head", "chars": {"size": 30}}));
    run(&mut s, "style.paragraph.edit", json!({"name": "Body", "chars": {"size": 11}}));
    assert_eq!([size(&s, "Head"), size(&s, "Phone V/Head"), size(&s, "Body"), size(&s, "Phone V/Body")], [20.0, 30.0, 11.0, 10.0]);

    // Another layout doesn't copy the styles that belong to the first one.
    let r = created(&mut s, json!({"name": "Phone V", "width": 844, "height": 390, "copyTextStyles": true, "linkStories": false}));
    assert_eq!((&r["layout"], &r["copiedStyles"]), (&json!("Phone V 2"), &json!(4)));
    assert!(doc(&s).styles.has(StyleKind::Paragraph, "Phone V 2/Heads/Sub"));
    assert!(doc(&s).sections.last().unwrap().layout_text.is_none(), "nothing to update without links");
    run(&mut s, "edit.undo", json!({}));
    assert!(!doc(&s).styles.groups_of(StyleKind::Paragraph).contains(&"Phone V 2".to_string()));
}

/// Update Link, also after saving, keeps the layout's styles and reflow, for the text of an anchored frame too.
#[test]
fn update_link_keeps_the_styles_and_the_reflow_of_the_layout() {
    let mut s = session(1);
    let sid = styled(&mut s);
    created(&mut s, json!({"name": "Phone V", "width": 390, "height": 844, "copyTextStyles": true, "smartTextReflow": true}));
    let settings = LayoutText { style_group: Some("Phone V".into()), smart_reflow: true };
    assert_eq!(doc(&s).sections.last().unwrap().layout_text, Some(settings));
    run(&mut s, "style.paragraph.edit", json!({"name": "Phone V/Head", "chars": {"size": 30}}));

    let bytes = run(&mut s, "file.serialize", json!({}));
    let mut s = Session::new();
    run(&mut s, "file.openBytes", json!({"name": "phone.designcraft", "base64": bytes["base64"]}));
    // A style made since, based on another one made since; the group's Head was changed by hand.
    run(&mut s, "style.paragraph.create", json!({"name": "Quote", "basedOn": "Body"}));
    run(&mut s, "style.paragraph.create", json!({"name": "Long Quote", "basedOn": "Quote"}));
    s.edit(|d, _| {
        let st = d.story_mut(sid).unwrap();
        st.insert(0, "Quo\u{AD}te\n");
        st.paras[0].style = "Long Quote".into();
        Ok(())
    })
    .unwrap();
    let copy = copy_of(&s, sid);
    let source = doc(&s).story(sid).unwrap().clone();
    let anchored = source.objects[0].item.text_frame().unwrap().story;
    let stories = doc(&s).stories.len();
    assert_eq!(run(&mut s, "story.updateLink", json!({}))["updated"], 1);
    let d = doc(&s);
    d.check().unwrap();
    let new = d.story(copy.id).unwrap();
    assert_eq!(new.frames, copy.frames);
    assert!(new.text.starts_with("Quote\nHead\n") && !new.text.contains(['\u{AD}', '\u{2028}']), "{:?}", new.text);
    assert_eq!(all_text(d, copy.id)[..3], ["A note", "Ce ll", "In side"]);
    let used = styles_of(d, copy.id);
    assert!(used.iter().all(|name| name.starts_with("Phone V/") || name.starts_with('[')), "{used:?}");
    let quote = d.styles.para("Phone V/Long Quote").expect("a style without a copy got one");
    assert_eq!(quote.based_on.as_deref(), Some("Phone V/Quote"));
    assert_eq!(d.styles.para("Phone V/Quote").unwrap().based_on.as_deref(), Some("Phone V/Body"));
    assert_eq!(d.styles.para("Phone V/Head").unwrap().chars.size, Some(30.0), "a copy that is there stays as it is");
    // The source keeps its text, and the anchored frame of the copy shows a linked story of its own.
    assert_eq!(d.story(sid), Some(&source));
    assert_eq!(all_text(d, anchored), ["In\u{2028}side"]);
    assert_eq!(copy_of(&s, anchored).frames.len(), 1);
    assert_eq!(doc(&s).stories.len(), stories, "the text the anchored frame showed before is gone");
}

#[test]
fn the_style_group_follows_a_rename_and_is_not_made_again_once_deleted() {
    let mut s = session(1);
    let sid = styled(&mut s);
    created(&mut s, json!({"name": "Phone/[V", "width": 390, "height": 844, "copyTextStyles": true}));
    let group = |s: &Session| doc(s).sections.last().unwrap().layout_text.clone().unwrap().style_group.unwrap();
    assert_eq!(group(&s), "Phone-[V", "a group name has no `/`");
    run(&mut s, "style.group.rename", json!({"kind": "paragraph", "group": "Phone-[V", "to": "Small"}));
    assert_eq!(group(&s), "Small");
    let copy = copy_of(&s, sid).id;
    run(&mut s, "story.updateLink", json!({"story": copy.0}));
    assert!(styles_of(doc(&s), copy).contains(&"Small/Head".to_string()));

    s.edit(|d, _| {
        let st = d.styles_mut();
        st.paragraph.retain(|p| !p.name.starts_with("Small/"));
        st.character.retain(|c| !c.name.starts_with("Small/"));
        st.groups.remove_tree(StyleKind::Paragraph, "Small");
        st.groups.remove_tree(StyleKind::Character, "Small");
        Ok(())
    })
    .unwrap();
    run(&mut s, "story.updateLink", json!({"story": copy.0}));
    assert!(styles_of(doc(&s), copy).contains(&"Head".to_string()));
    assert!(doc(&s).styles.para("Small/Head").is_none());
}

#[test]
fn a_layout_from_before_the_text_options_updates_its_text_as_it_is() {
    let mut s = session(1);
    let sid = styled(&mut s);
    created(&mut s, json!({"width": 390, "height": 844}));
    let section = serde_json::to_value(doc(&s).sections.last().unwrap()).unwrap();
    assert_eq!(section.get("layoutText"), None, "not written when nothing is set");
    let copy = copy_of(&s, sid).id;
    run(&mut s, "story.updateLink", json!({"story": copy.0}));
    assert_eq!(all_text(doc(&s), copy), all_text(doc(&s), sid));
    assert_eq!(styles_of(doc(&s), copy), styles_of(doc(&s), sid));
    doc(&s).check().unwrap();
}
