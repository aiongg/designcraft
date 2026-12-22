//! Page number markers: a paragraph that runs through frames on different pages against a small
//! model of it, and numbers that follow frames anchored in text.

use super::*;
use crate::page_markers::PageNames;

/// A word of the paragraph: letters, or a page number marker.
#[derive(Clone, Copy, Debug)]
enum Word {
    Letters(usize),
    Marker(char),
}

/// A frame of the model: characters to a line, lines, and what the markers show in it.
#[derive(Clone, Debug)]
struct Page {
    columns: usize,
    lines: usize,
    names: PageNames,
}

/// The lines of words of the given lengths, a space between them: (frame, first word) of each.
fn model_lines(lengths: &[usize], pages: &[Page]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut frame, mut line, mut word) = (0, 0, 0);
    while word < lengths.len() {
        if line == pages[frame].lines {
            (frame, line) = (frame + 1, 0);
        }
        out.push((frame, word));
        let mut used = lengths[word];
        word += 1;
        while word < lengths.len() && used + 1 + lengths[word] <= pages[frame].columns {
            used += 1 + lengths[word];
            word += 1;
        }
        line += 1;
    }
    out
}

/// The frame each marker is in.
fn marker_frames(words: &[Word], lines: &[(usize, usize)]) -> Vec<usize> {
    let frame_of = |word: usize| lines.iter().rev().find(|(_, first)| *first <= word).unwrap().0;
    words.iter().enumerate().filter(|(_, w)| matches!(w, Word::Marker(_))).map(|(i, _)| frame_of(i)).collect()
}

/// The lines when the markers, in order, are as long as `length` gives them.
fn lines_with(words: &[Word], pages: &[Page], mut length: impl FnMut(usize, char) -> usize) -> Vec<(usize, usize)> {
    let mut marker = 0;
    let lengths: Vec<usize> = words
        .iter()
        .map(|w| match w {
            Word::Letters(n) => *n,
            Word::Marker(c) => {
                marker += 1;
                length(marker - 1, *c)
            }
        })
        .collect();
    model_lines(&lengths, pages)
}

/// Every way to put `markers` markers in `frames` frames in reading order.
fn assignments(markers: usize, frames: usize) -> Vec<Vec<usize>> {
    (0..markers).fold(vec![Vec::new()], |all, _| {
        all.into_iter()
            .flat_map(|a| (a.last().copied().unwrap_or(0)..frames).map(move |f| a.iter().copied().chain([f]).collect::<Vec<_>>()))
            .collect()
    })
}

/// Small numbers from a fixed seed.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self, from: usize, to: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        from + (self.0 >> 33) as usize % (to - from + 1)
    }
}

fn case(n: &mut Numbers) -> (Vec<Word>, Vec<Page>) {
    let count = n.next(2, 4);
    let pages = (0..count)
        .map(|i| {
            // One digit per frame, so that a name tells which frame it is of.
            let mut name = || Some((i + 1).to_string().repeat(n.next(1, 5)));
            let names = PageNames { current: name(), next: name(), previous: name() };
            // The last frame holds whatever is left.
            Page { columns: n.next(6, 14), lines: if i + 1 == count { 60 } else { n.next(1, 3) }, names }
        })
        .collect();
    let mut markers = 0;
    let words = (0..n.next(3, 14))
        .map(|_| {
            if markers < 5 && n.next(0, 2) == 0 {
                markers += 1;
                Word::Marker([story::PAGE_NUMBER, story::NEXT_PAGE_NUMBER, story::PREV_PAGE_NUMBER][n.next(0, 2)])
            } else {
                Word::Letters(n.next(1, 6))
            }
        })
        .collect();
    (words, pages)
}

/// Each marker shows the name of the frame its line is in, however the names' widths move the
/// lines, and the lays that takes are bounded. Where the lines can be broken for the names they
/// show, they are; where they can't (a name that fits in the frame before only as the next
/// frame's, #3699), they are broken for the widest names.
#[test]
fn page_numbers_settle_in_every_paragraph_that_crosses_pages() {
    let para = ParaAttrs { composer: Some(Composer::SingleLine), hyphenate: Some(false), align: Some(Align::Left), ..Default::default() };
    let set = |text: &str| {
        let (mut d, sid, _) = doc_with(text, Rect::new(0.0, 0.0, 1000.0, 100.0), para.clone());
        d.story_mut(sid).unwrap().format_chars(0..text.len(), |f| {
            f.over.font_family = Some("JetBrains Mono".into());
            f.over.size = Some(10.0);
            f.over.leading = Some(designcraft_doc::Leading::Points(12.0));
        });
        (d, sid)
    };
    let (d, sid) = set("x");
    let cell = compose_story(&d, sid, &ComposeOptions::default()).frames[0].lines[0].glyphs[0].adv;
    let mut n = Numbers(1);
    let (mut settled, mut widened) = (0, 0);
    for k in 0..4000 {
        let (words, pages) = case(&mut n);
        let texts: Vec<String> = words
            .iter()
            .map(|w| match w {
                Word::Letters(n) => "x".repeat(*n),
                Word::Marker(c) => c.to_string(),
            })
            .collect();
        let text = texts.join(" ");
        let starts: Vec<usize> = (0..texts.len()).map(|i| texts[..i].iter().map(|t| t.len() + 1).sum()).collect();
        let (d, sid) = set(&text);
        let first = frame_specs(&d, sid).remove(0);
        let specs: Vec<FrameSpec> = pages
            .iter()
            .enumerate()
            .map(|(i, page)| FrameSpec {
                id: ItemId((1 << 40) + i as u64),
                area: Rect::new(0.0, 0.0, page.columns as f64 * cell + 0.1, page.lines as f64 * 12.0),
                page_name: page.names.current.clone(),
                next_page_name: page.names.next.clone(),
                prev_page_name: page.names.previous.clone(),
                ..first.clone()
            })
            .collect();
        let story = d.story(sid).unwrap();
        let what = || format!("case {k}: {words:?} in {pages:?}");
        reuse::SHAPED.with(|n| n.set(0));
        let cs = compose(&d, story, &specs, &ComposeOptions::default());
        let lays = reuse::SHAPED.with(std::cell::Cell::get);
        // One for each frame entered, again after each of two returns; then two at most.
        assert!(lays <= 3 * pages.len() + 5, "{lays} lays, {}", what());
        assert!(!cs.is_overset(), "{}", what());
        let again = compose(&d, story, &specs, &ComposeOptions::default());
        assert!(format!("{cs:?}") == format!("{again:?}"), "another compose differs, {}", what());

        // Every marker shows its frame's name.
        let mut shown: std::collections::BTreeMap<usize, (usize, String)> = Default::default();
        for (fi, frame) in cs.frames.iter().enumerate() {
            for g in frame.lines.iter().flat_map(|l| &l.glyphs) {
                if let Some(t) = &g.generated_text {
                    shown.entry(g.byte).or_insert((fi, String::new())).1.push_str(t);
                }
            }
        }
        let markers: Vec<(usize, char)> =
            words.iter().zip(&starts).filter_map(|(w, at)| if let Word::Marker(c) = w { Some((*at, *c)) } else { None }).collect();
        assert_eq!(shown.keys().copied().collect::<Vec<_>>(), markers.iter().map(|m| m.0).collect::<Vec<_>>(), "{}", what());
        for (at, c) in &markers {
            let (fi, text) = &shown[at];
            assert_eq!(text, pages[*fi].names.shown(*c), "the marker at {at}, {}", what());
        }

        // The lines are where the model has them.
        let lines: Vec<(usize, usize)> = cs
            .frames
            .iter()
            .enumerate()
            .flat_map(|(fi, f)| f.lines.iter().map(move |l| (fi, l.range.start)))
            .map(|(fi, at)| (fi, starts.iter().position(|s| *s == at).unwrap_or_else(|| panic!("a line starts at {at}, {}", what()))))
            .collect();
        let name_in = |frame: usize, c: char| pages[frame].names.shown(c).len();
        let frames = marker_frames(&words, &lines);
        if lines == lines_with(&words, &pages, |m, c| name_in(frames[m], c)) {
            settled += 1;
            continue;
        }
        widened += 1;
        for a in assignments(markers.len(), pages.len()) {
            let with = lines_with(&words, &pages, |m, c| name_in(a[m], c));
            assert_ne!(marker_frames(&words, &with), a, "lines broken for the names they show were possible, {}", what());
        }
        let widest = |last: usize| lines_with(&words, &pages, |_, c| (0..=last).map(|f| name_in(f, c)).max().unwrap());
        assert!((0..pages.len()).any(|last| lines == widest(last)), "neither the names' widths nor the widest names', {}", what());
    }
    assert!(settled > 1000 && widened > 20, "{settled} settled, {widened} widened");
}

/// A number set in the width of a wider one starts where that width does, and what follows it
/// stays where the wider one would leave it.
#[test]
fn a_number_in_a_wider_ones_place_keeps_the_text_around_it() {
    let text = format!("a {} b", story::PAGE_NUMBER);
    let (d, sid, _) = doc_with(&text, Rect::new(0.0, 0.0, 400.0, 100.0), ParaAttrs::default());
    let set = |name: &str, reserved: &[&str]| {
        let mut sub = SubstCtx { page_names: PageNames::same(Some(name.into())), ..Default::default() };
        sub.reserved_names = reserved.iter().map(|n| PageNames::same(Some((*n).into()))).collect();
        let (pp, chars) = d.styles.resolve_para(&d.story(sid).unwrap().paras[0]);
        let mut table = StyleTable { styles: &mut Vec::new(), missing: &mut HashMap::new() };
        let env = shape::TypeEnv { auto_leading: pp.auto_leading, adv: d.settings.advanced_type, glyph_fallback: true, unjoined: false };
        let input = shape::ShapeInput {
            db: &FontDb::global().scoped(d.font_scope),
            styles: &d.styles,
            story: d.story(sid).unwrap(),
            range: 0..text.len(),
            para_chars: &chars,
            auto_leading: env,
            sub: &sub,
            nested: &[],
            grep: &[],
            lines: &[],
            drop_cap: (0, ""),
        };
        let glyphs = shape::shape_para(input, &mut table).glyphs;
        page_markers::with_names(&glyphs, &PageNames::same(Some(name.into()))).unwrap_or(glyphs)
    };
    // Each glyph with where it starts.
    let placed = |glyphs: Vec<Glyph>| {
        let mut end = 0.0;
        let mut out: Vec<(char, f64)> = Vec::new();
        for g in &glyphs {
            out.push((g.rendered_char, end));
            end += g.adv;
        }
        out
    };
    let (narrow, wide) = (placed(set("iv", &["iv", "xviii"])), placed(set("xviii", &[])));
    assert_eq!(narrow.iter().map(|g| g.0).collect::<String>(), "a iv b");
    let start = |line: &[(char, f64)], c: char| line.iter().find(|g| g.0 == c).unwrap().1;
    assert!((start(&narrow, 'i') - start(&wide, 'x')).abs() < 1e-9, "starts at the same place: {narrow:?} {wide:?}");
    assert!((start(&narrow, 'b') - start(&wide, 'b')).abs() < 1e-9, "and leaves the rest where it was: {narrow:?} {wide:?}");
}

/// The next page of a thread whose next frame is anchored in other text is the page that text
/// puts the frame on, and follows it.
#[test]
fn a_next_page_number_follows_a_frame_anchored_in_text() {
    let _ = FontDb::global().families();
    let mut d = Document::new(&NewDocument { pages: 3, facing_pages: false, ..Default::default() });
    let lid = d.default_layer();
    let mut add = |page: usize, rect: Rect, text: &str| d.add_text_frame(SpreadRef::Doc(page), rect, lid, text, ParaFormat::default()).unwrap();
    let (first, _) = add(0, Rect::new(72.0, 72.0, 200.0, 172.0), "The thread");
    let (second, _) = add(0, Rect::new(0.0, 0.0, 40.0, 40.0), "");
    let (_, jump) = add(0, Rect::new(72.0, 172.0, 200.0, 192.0), &story::NEXT_PAGE_NUMBER.to_string());
    let (host_frame, host) = add(1, Rect::new(72.0, 72.0, 300.0, 300.0), "");
    d.thread(first, second).unwrap();
    let item = d.item(second).unwrap().clone();
    d.spread_mut(SpreadRef::Doc(0)).unwrap().items.retain(|i| i.id != second);
    d.story_mut(host).unwrap().insert_object(0, designcraft_doc::AnchoredObject::new(item, Default::default()));
    let cache = Cache::new();
    let shown = |d: &Document| line_texts(&cache.get(d, jump, None)).concat();
    assert_eq!(shown(&d), "2");
    let frame = d.item(host_frame).unwrap().clone();
    d.spread_mut(SpreadRef::Doc(1)).unwrap().items.retain(|i| i.id != host_frame);
    d.insert_item(SpreadRef::Doc(2), frame, None).unwrap();
    assert_eq!(shown(&d), "3");
}
