use super::*;

/// The three page number markers are one special character in IDML; the range it is in says
/// which page it shows.
#[test]
fn next_and_previous_page_numbers_round_trip() {
    let mut d = Document::new(&NewDocument::default());
    let lid = d.default_layer();
    let (current, next, previous) = (st::PAGE_NUMBER, st::NEXT_PAGE_NUMBER, st::PREV_PAGE_NUMBER);
    let text = format!("on {next}, from {previous}{next}\nthis {current} {next}\n{previous}");
    let (_, sid) = d.add_text_frame(SpreadRef::Doc(0), Rect::new(40.0, 40.0, 300.0, 200.0), lid, &text, ParaFormat::default()).unwrap();
    // A format running across a marker stays on both sides of it.
    d.story_mut(sid).unwrap().format_chars(1..text.len(), |f| f.over.size = Some(20.0));
    let bytes = export_idml(&d);
    let xml = zip_text(&bytes, "Stories/");
    assert_eq!(xml.matches("<?ACE 18?>").count(), 6, "{xml}");
    assert_eq!((xml.matches("\"NextPageNumber\"").count(), xml.matches("\"PreviousPageNumber\"").count()), (3, 2), "{xml}");
    let back = import_idml(&bytes).unwrap();
    let story = back.stories.values().next().unwrap();
    assert_eq!(story.text, text);
    let shown = story.text.char_indices().filter(|(_, c)| *c != '\n');
    let sizes: Vec<Option<f64>> = shown.map(|(i, c)| story.char_format_at(i + c.len_utf8()).over.size).collect();
    assert_ne!(sizes[0], Some(20.0));
    assert!(sizes.iter().skip(1).all(|s| *s == Some(20.0)), "{sizes:?}");
}
