//! Type on a path drawn as a level of its own.

use super::*;
use designcraft_doc::{Item, ItemId, PathSide, PathType, SpreadRef, Story, StoryId, Stroke, TextFrame};
use designcraft_geom::{Point, shapes};

/// Type aligned to the top of its path's stroke stands there with an effect on the text alone too,
/// though that level is drawn without the stroke.
#[test]
fn type_with_a_shadow_stays_on_the_side_of_the_stroke() {
    let rows = |shadow: bool| {
        let mut d = designcraft_doc::Document::new(&NewDocument::default());
        let lid = d.default_layer();
        let (id, sid) = (ItemId(d.alloc()), StoryId(d.alloc()));
        let line = shapes::line(Point::new(100.0, 300.0), Point::new(400.0, 300.0));
        let mut it = Item::new(id, lid, designcraft_doc::Shape::GraphicLine, line);
        // White on white: only the letters show.
        it.stroke = Stroke { swatch: designcraft_color::swatch::PAPER.into(), weight: 40.0, ..Default::default() };
        let mut tf = TextFrame { story: sid, options: Default::default() };
        tf.options.path = Some(PathType { to_path: PathSide::Top, ..Default::default() });
        it.content = designcraft_doc::Content::Text(tf);
        let cast = &mut it.levels.text.effects.drop_shadow;
        (cast.on, cast.distance, cast.size) = (shadow, 0.0, 0.0);
        let mut st = Story::with_text(sid, "HHHHHH", ParaFormat::default());
        st.frames = vec![id];
        d.stories.insert(sid, Arc::new(st));
        d.insert_item(SpreadRef::Doc(0), it, None).unwrap();
        let mut r = Renderer::new();
        r.threads = 0;
        let img = r.render_page(&d, &Cache::new(), 0, 1.0, false, &RenderOptions::default()).unwrap();
        (0..img.height).filter(|&y| (0..img.width).any(|x| img.pixel(x, y)[0] < 100)).collect::<Vec<u32>>()
    };
    let top = rows(false);
    assert!(top.len() > 4 && top.iter().all(|y| *y < 282), "{top:?} is not above the stroke");
    // The shadow lies right behind the letters: it only darkens the rows at their edges.
    let with_shadow = rows(true);
    assert!(
        with_shadow[0].abs_diff(top[0]) <= 1 && with_shadow[with_shadow.len() - 1].abs_diff(top[top.len() - 1]) <= 1,
        "{with_shadow:?}, not {top:?}"
    );
}
