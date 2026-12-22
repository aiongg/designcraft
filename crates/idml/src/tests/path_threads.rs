//! Threads that run through type on a path.

use super::*;
use designcraft_doc::StoryId;

const NS: &str = r#"xmlns:idPkg="http://ns.adobe.com/AdobeInDesign/idml/1.0/packaging""#;

/// A frame whose text goes on along a line and from there into a second frame, in a file that calls the
/// line `on_path` and keeps its objects in another order than the thread. The story has a table.
fn threaded(on_path: &str) -> Document {
    let shape = |open: bool, points: &[(f64, f64)]| {
        let points: String = points.iter().map(|(x, y)| format!(r#"<PathPointType Anchor="{x} {y}"/>"#)).collect();
        format!(
            r#"<Properties><PathGeometry><GeometryPathType PathOpen="{open}"><PathPointArray>{points}</PathPointArray></GeometryPathType></PathGeometry></Properties>"#
        )
    };
    let frame = |y: f64| shape(false, &[(0.0, y), (0.0, y + 80.0), (200.0, y + 80.0), (200.0, y)]);
    let spread = format!(
        r#"<idPkg:Spread {NS}><Spread Self="sp"><Page Self="p" GeometricBounds="0 0 400 400" ItemTransform="1 0 0 1 0 0"/>
<TextFrame Self="last" ParentStory="s" PreviousTextFrame="{on_path}" NextTextFrame="n">{}</TextFrame>
<GraphicLine Self="line">{}<TextPath Self="linetp" ParentStory="s" PreviousTextFrame="first" NextTextFrame="last" StartBracket="0" EndBracket="200"/></GraphicLine>
<TextFrame Self="first" ParentStory="s" PreviousTextFrame="n" NextTextFrame="{on_path}">{}</TextFrame></Spread></idPkg:Spread>"#,
        frame(200.0),
        shape(true, &[(0.0, 150.0), (200.0, 150.0)]),
        frame(0.0)
    );
    let story = format!(
        r#"<idPkg:Story {NS}><Story Self="s"><ParagraphStyleRange><CharacterStyleRange><Content>Before</Content><Br/><Table Self="tb"><Row Self="r0" Name="0"/><Column Self="c0" Name="0"/><Cell Self="ce" Name="0:0"/></Table></CharacterStyleRange></ParagraphStyleRange></Story></idPkg:Story>"#
    );
    let designmap =
        format!(r#"<Document {NS} Self="d"><idPkg:Story src="Stories/Story_s.xml"/><idPkg:Spread src="Spreads/Spread_sp.xml"/></Document>"#);
    import_idml(&zip_files(&[("designmap.xml", &designmap), ("Spreads/Spread_sp.xml", &spread), ("Stories/Story_s.xml", &story)])).unwrap()
}

/// Whether each frame of the thread is on a path, and how high it stands, in the thread's order.
fn thread_of(d: &Document) -> Vec<(bool, i64)> {
    let sid: StoryId = d.spreads[0].items.iter().find_map(|it| it.text_frame()).unwrap().story;
    let place = |it: &designcraft_doc::Item| (it.text_frame().unwrap().options.path.is_some(), it.bounds().y0.round() as i64);
    d.story(sid).unwrap().frames.iter().map(|id| place(d.item(*id).unwrap())).collect()
}

/// The neighbours of type on a path may name the object or its `TextPath`; the thread keeps its order
/// either way, through an export too, and the story its table, which a frame off the path can hold.
#[test]
fn a_thread_through_type_on_a_path_keeps_its_order_and_its_table() {
    for name in ["line", "linetp"] {
        let d = threaded(name);
        let thread = thread_of(&d);
        assert_eq!(thread.iter().map(|(on_path, _)| *on_path).collect::<Vec<_>>(), [false, true, false], "named {name}: {thread:?}");
        assert!(thread.is_sorted_by_key(|(_, y)| *y), "named {name}: {thread:?}");
        assert!(d.stories.values().any(|st| !st.tables.is_empty()), "named {name}: the table is gone");
        assert_eq!(thread_of(&import_idml(&export_idml(&d)).unwrap()), thread, "named {name}, through an export");
    }
}
