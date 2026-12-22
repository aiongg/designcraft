//! Parts for an older IDML version: what goes, what the references to it become, what raises it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use craft_idml::{El, Local, designmap_xml, parse_part};
use designcraft_idml::version::{ExportVersion, designmap_xml_for, for_version};

const DESIGNMAP: &str = r#"<Document DOMVersion="16.0" Self="d" StoryList="u1 udrop1 u2">
	<idPkg:Spread src="Spreads/Spread_us.xml" />
	<Section Self="usec" Name="udrop1" AlternateLayout="A4 V" AlternateLayoutLength="1" />
	<Hyperlink Self="uh" Source="uh1"><Properties><Destination type="object">uh2</Destination></Properties></Hyperlink>
	<HyperlinkPageItemSource Self="uh1" SourcePageItem="udrop1" />
	<HyperlinkPageDestination Self="uh2" DestinationPage="up" />
	<Other Self="uo" Link="uh" Items="Style/With space udrop2 uframe"><Properties><Item type="object">udrop2</Item><Name type="string">udrop2</Name></Properties></Other>
</Document>"#;

// The picture is newer than 14.0, and so are column rules; the page rule is newer than 6.0. The
// SVG in the SVG and the link in it go with it. `Other` has a page's attribute, which on it is
// not the page's.
const SPREAD: &str = r#"<idPkg:Spread>
	<Spread Self="us">
		<Page Self="up" LayoutRule="Scale" OverrideList="um1 uframe um2 udrop1 udrop1 uframe" />
		<Other Self="Style/With space" LayoutRule="Scale" />
		<Rectangle Self="uframe"><SVG Self="udrop1"><SVG Self="udrop3" /><Link Self="udrop2" /></SVG></Rectangle>
		<TextFrame Self="ut" ParentStory="u1"><TextFramePreference TextColumnCount="2" ColumnRuleOverride="true"><Properties><ColumnRuleStrokeColor type="object">Color/Black</ColumnRuleStrokeColor></Properties></TextFramePreference></TextFrame>
		<TextFrame Self="uv" ParentStory="u1"><TextFramePreference TextColumnCount="1" ColumnRuleOverride="false" /></TextFrame>
	</Spread>
</idPkg:Spread>"#;

const STORY: &str = r#"<idPkg:Story DOMVersion="16.0"><Story Self="u1"><ParagraphStyleRange ParagraphBorderOn="true"><CharacterStyleRange><Content>About udrop1, </Content><Br /><Content>and more</Content></CharacterStyleRange></ParagraphStyleRange></Story></idPkg:Story>"#;

const ENDNOTES: &str = r#"<idPkg:Story DOMVersion="16.0"><Story Self="u2"><EndnoteRange Self="ue"><ParagraphStyleRange><Content>A note</Content></ParagraphStyleRange></EndnoteRange></Story></idPkg:Story>"#;

const CONTAINER: &str = r#"<container version="1.0"><rootfiles /></container>"#;

fn parts(xml: &[&'static str]) -> Vec<(usize, El)> {
    xml.iter().map(|x| parse_part(x.as_bytes()).unwrap()).enumerate().collect()
}

fn text(part: &El) -> String {
    part.find_all(Local("Content")).map(El::deep_text).collect::<Vec<_>>().join("|")
}

#[test]
fn the_current_version_changes_nothing() {
    assert_eq!(ExportVersion::default().as_str(), craft_idml::DOM_VERSION);
    let package = parts(&[DESIGNMAP, SPREAD, STORY, ENDNOTES, CONTAINER]);
    let (same, report) = for_version(package.clone(), ExportVersion::default());
    assert_eq!(same, package);
    assert!(report.dropped.is_empty() && report.raised.is_empty() && report.references == 0, "{report:?}");
    assert_eq!(designmap_xml_for(&package[0].1, ExportVersion::default()), designmap_xml(&package[0].1));
    let (none, report) = for_version(Vec::<(usize, El)>::new(), ExportVersion::V6_0);
    assert!(none.is_empty() && report.written == ExportVersion::V6_0, "{report:?}");
}

#[test]
fn an_older_version_lacks_what_is_newer_and_every_reference_to_it() {
    let (older, report) = for_version(parts(&[DESIGNMAP, SPREAD, STORY, CONTAINER]), ExportVersion::V6_0);
    assert_eq!(report.written, ExportVersion::V6_0);
    let [(_, designmap), (_, spread), (_, story), (_, container)] = &older[..] else { panic!("{} parts", older.len()) };
    for part in [designmap, spread, story] {
        assert_eq!(part.attr("DOMVersion"), Some("6.0"), "{}", part.name);
    }
    assert_eq!(container, &parse_part(CONTAINER.as_bytes()).unwrap());

    assert!(!spread.to_xml().contains("udrop"), "{}", spread.to_xml());
    assert_eq!(spread.find(Local("Page")).unwrap().attr("OverrideList"), Some("um1 uframe um2 n"), "the pairs stay pairs");
    assert_eq!(designmap.attr("StoryList"), Some("u1 u2"));
    assert!(designmap.find(Local("HyperlinkPageItemSource")).is_none(), "the source of a link from the picture");
    assert!(designmap.find(Local("Hyperlink")).is_none(), "the link from that source");
    assert!(designmap.find(Local("HyperlinkPageDestination")).is_some());
    let other = designmap.find(Local("Other")).unwrap();
    assert_eq!((other.attr("Link"), other.attr("Items")), (None, Some("Style/With space uframe")));
    assert!(other.find(Local("Item")).is_none());
    assert_eq!(other.find(Local("Name")).unwrap().text(), "udrop2", "a string is not a reference");
    let section = designmap.find(Local("Section")).unwrap();
    assert_eq!((section.attr("Name"), section.attr("AlternateLayout")), (Some("udrop1"), None));

    assert!(!spread.find(Local("Page")).unwrap().has_attr("LayoutRule"));
    assert!(spread.find(Local("Other")).unwrap().has_attr("LayoutRule"), "only a page has page rules");
    let columns: Vec<_> = spread.find_all(Local("TextFramePreference")).map(El::to_xml).collect();
    assert_eq!(columns, [r#"<TextFramePreference TextColumnCount="2"/>"#, r#"<TextFramePreference TextColumnCount="1"/>"#]);
    assert_eq!(text(story), text(&parse_part(STORY.as_bytes()).unwrap()));

    let dropped = |name: &str| report.dropped.iter().find(|d| d.names.contains(name)).map(|d| (d.count, d.used));
    assert_eq!(dropped("SVG"), Some((1, 1)), "the picture, with the one in it");
    assert_eq!(dropped("ColumnRuleOverride"), Some((2, 1)), "one of the two frames has a rule");
    assert_eq!(dropped("ParagraphBorderOn"), Some((1, 1)));
    assert_eq!(report.orphaned.iter().map(|(name, n)| (name.as_str(), *n)).collect::<Vec<_>>(), [("Hyperlink", 1), ("HyperlinkPageItemSource", 1)]);
    assert_eq!(report.references, 6);
}

#[test]
fn an_element_that_holds_story_content_raises_the_version() {
    let (older, report) = for_version(parts(&[DESIGNMAP, SPREAD, ENDNOTES]), ExportVersion::V8_0);
    assert_eq!((report.target, report.written), (ExportVersion::V8_0, ExportVersion::V14_0));
    assert_eq!(report.raised.iter().map(|r| (r.feature.since, r.count)).collect::<Vec<_>>(), [(ExportVersion::V14_0, 1)]);
    assert!(older.iter().all(|(_, part)| part.attr("DOMVersion") == Some("14.0")));
    assert_eq!(text(&older[2].1), "A note");
    assert!(older[1].1.find(Local("SVG")).is_none(), "what 14.0 lacks still goes");
    assert!(older[1].1.find(Local("Page")).unwrap().has_attr("LayoutRule"), "what 14.0 has stays");
}

#[test]
fn a_tracked_change_keeps_its_text_by_raising_the_version() {
    let story = r#"<idPkg:Story DOMVersion="16.0"><Story Self="u1" TrackChanges="false"><ParagraphStyleRange><CharacterStyleRange><Change Self="uc1" ChangeType="InsertedText"><Content>new</Content></Change><Change Self="uc2" ChangeType="DeletedText"><Content>old</Content></Change></CharacterStyleRange></ParagraphStyleRange></Story></idPkg:Story>"#;
    let (older, report) = for_version(parts(&[story]), ExportVersion::V6_0);
    assert_eq!(report.written, ExportVersion::V8_0);
    assert_eq!(report.raised.iter().map(|r| r.count).collect::<Vec<_>>(), [2]);
    assert_eq!(text(&older[0].1), "new|old");
}

#[test]
fn corners_that_agree_are_written_as_one() {
    let spread = r#"<idPkg:Spread DOMVersion="16.0"><Spread Self="us">
        <Rectangle Self="ur1" TopLeftCornerOption="None" TopRightCornerOption="None" BottomLeftCornerOption="None" BottomRightCornerOption="None" TopLeftCornerRadius="12" />
        <Rectangle Self="ur2" TopLeftCornerOption="None" TopRightCornerOption="None" BottomLeftCornerOption="None" BottomRightCornerOption="BevelCorner" />
        <Rectangle Self="ur3" TopLeftCornerOption="BevelCorner" TopRightCornerOption="BevelCorner" BottomLeftCornerOption="BevelCorner" BottomRightCornerOption="BevelCorner" TopLeftCornerRadius="12" TopRightCornerRadius="12" BottomLeftCornerRadius="12" BottomRightCornerRadius="12" />
        <Rectangle Self="ur4" TopLeftCornerOption="BevelCorner" TopRightCornerOption="BevelCorner" BottomLeftCornerOption="BevelCorner" BottomRightCornerOption="BevelCorner" TopLeftCornerRadius="12" TopRightCornerRadius="12" BottomLeftCornerRadius="12" BottomRightCornerRadius="4" />
        <Rectangle Self="ur5" CornerOption="RoundedCorner" TopLeftCornerOption="None" />
        <Rectangle Self="ur6" TopLeftCornerRadius="7" TopRightCornerRadius="7" BottomLeftCornerRadius="7" BottomRightCornerRadius="7"><Properties><CornerRadius type="unit">3</CornerRadius><Label /></Properties></Rectangle>
        <Rectangle Self="ur7" TopLeftCornerOption="BevelCorner" TopRightCornerOption="BevelCorner" BottomLeftCornerOption="BevelCorner" BottomRightCornerOption="BevelCorner" BottomLeftCornerRadius="7" />
    </Spread></idPkg:Spread>"#;
    let (older, report) = for_version(parts(&[spread]), ExportVersion::V6_0);
    let corners: Vec<_> = older[0].1.find_all(Local("Rectangle")).map(|r| (r.attr("CornerOption"), r.attr("CornerRadius"))).collect();
    let bevel = Some("BevelCorner");
    let expected = [
        (Some("None"), None),
        (None, None),
        (bevel, Some("12")),
        // One radius of several, and none where the style gives the others.
        (bevel, Some("12")),
        (Some("RoundedCorner"), None),
        (None, Some("7")),
        (bevel, None),
    ];
    assert_eq!(corners, expected);
    assert!(older[0].1.find(Local("CornerRadius")).is_none(), "one radius, in one spelling");
    assert!(!older[0].1.to_xml().contains("LeftCorner"), "{}", older[0].1.to_xml());
    assert_eq!(
        report.dropped.iter().map(|d| (d.count, d.used)).collect::<Vec<_>>(),
        [(7, 4)],
        "all but the first, the third and the sixth lose something"
    );
}

#[test]
fn a_table_uses_header_columns_and_a_caption_when_it_has_some() {
    let story = r#"<idPkg:Story DOMVersion="16.0"><Story Self="u1">
        <Table Self="ut1" HeaderColumnsPosition="Right" CaptionPosition="AfterTable" />
        <Table Self="ut2" NumHeaderColumns="0" HeaderColumnsPosition="Right" CaptionParagraphCount="0" CaptionPosition="AfterTable" />
        <Table Self="ut3" NumHeaderColumns="2" CaptionParagraphCount="1" />
    </Story></idPkg:Story>"#;
    let (_, report) = for_version(parts(&[story]), ExportVersion::V14_0);
    assert_eq!(report.dropped.iter().map(|d| (d.count, d.used)).collect::<Vec<_>>(), [(3, 1), (3, 1)]);
}

#[test]
fn colour_groups_go_with_their_members_and_the_references_to_both() {
    let graphic = r#"<idPkg:Graphic DOMVersion="16.0">
        <Color Self="Color/Red" SwatchColorGroupReference="um1" />
        <ColorGroup Self="ColorGroup/[Root Color Group]" IsRootColorGroup="true"><ColorGroupSwatch Self="um0" SwatchItemRef="Color/Red" /></ColorGroup>
        <ColorGroup Self="ColorGroup/Warm tones" IsRootColorGroup="false"><ColorGroupSwatch Self="um1" SwatchItemRef="Color/Red" /></ColorGroup>
        <Other Items="ColorGroup/Warm tones Color/Red" />
    </idPkg:Graphic>"#;
    let (older, report) = for_version(parts(&[graphic]), ExportVersion::V8_0);
    let older = &older[0].1;
    assert_eq!(older.elements().map(El::to_xml).collect::<Vec<_>>(), [r#"<Color Self="Color/Red"/>"#, r#"<Other Items="Color/Red"/>"#]);
    assert_eq!(report.dropped.iter().map(|d| (d.count, d.used)).collect::<Vec<_>>(), [(2, 1)], "the root group is always there");
    assert_eq!(report.references, 2);
}

#[test]
fn the_options_of_a_graphic_cell_are_in_use_only_in_one() {
    let story = r#"<idPkg:Story DOMVersion="16.0"><Story Self="u1"><Table Self="ut">
        <Cell Self="uc1" GraphicTopInset="4" /><Cell Self="uc2" GraphicTopInset="4" ClipContentToGraphicCell="false"><Table Self="un"><Cell Self="uc3"><Rectangle Self="ur1"><Image Self="ui1" /></Rectangle></Cell></Table></Cell>
        <Cell Self="uc4" GraphicTopInset="4" ClipContentToGraphicCell="false"><ParagraphStyleRange><CharacterStyleRange><Rectangle Self="ur2"><Image Self="ui2" /></Rectangle></CharacterStyleRange></ParagraphStyleRange></Cell>
    </Table></Story></idPkg:Story>"#;
    let (older, report) = for_version(parts(&[story]), ExportVersion::V10_0);
    assert!(!older[0].1.to_xml().contains("Graphic"), "{}", older[0].1.to_xml());
    assert_eq!(report.dropped.iter().map(|d| (d.count, d.used)).collect::<Vec<_>>(), [(3, 1)]);
}

#[test]
fn a_newer_element_goes_only_without_story_content() {
    let v = [
        (r#"<Change Self="uc"><Rectangle Self="ur"><Image Self="ui" /></Rectangle></Change>"#, ExportVersion::V8_0),
        (r#"<Change Self="uc"><Table Self="ut"><Cell Self="ue" /></Table></Change>"#, ExportVersion::V8_0),
        (r#"<Change Self="uc"><Properties><Label /></Properties></Change>"#, ExportVersion::V6_0),
        (r#"<SVG Self="uc"><TextFrame Self="ut" ParentStory="u1" /></SVG>"#, ExportVersion::V16_0),
        (r#"<SVG Self="uc"><TextFrame Self="ut" ParentStory="n" /></SVG>"#, ExportVersion::V6_0),
    ];
    for (inner, version) in v {
        let part = parse_part(format!(r#"<idPkg:Story DOMVersion="16.0"><Story Self="u1">{inner}</Story></idPkg:Story>"#).as_bytes()).unwrap();
        let (older, report) = for_version(vec![((), part)], ExportVersion::V6_0);
        assert_eq!(report.written, version, "{inner}");
        assert_eq!(older[0].1.find_all(Local("Story")).any(|s| s.elements().next().is_some()), version > ExportVersion::V6_0, "{inner}");
    }
    let (root, report) = for_version(parts(&[r#"<Change DOMVersion="16.0" />"#]), ExportVersion::V6_0);
    assert_eq!((report.written, root[0].1.attr("DOMVersion")), (ExportVersion::V8_0, Some("8.0")), "a part's root stays");
}

#[test]
fn an_id_is_gone_only_when_no_element_has_it() {
    let pictures = r#"<idPkg:Spread DOMVersion="16.0"><SVG Self="uboth" /><SVG Self="uone" /></idPkg:Spread>"#;
    let rest = r#"<idPkg:Spread DOMVersion="16.0"><Rectangle Self="uboth" /><Other Item="uboth" AppliedConditions="Condition/Not here uone Condition/B" RubyString="uone" /></idPkg:Spread>"#;
    let (older, report) = for_version(parts(&[pictures, rest]), ExportVersion::V14_0);
    let other = older[1].1.find(Local("Other")).unwrap();
    assert_eq!((other.attr("Item"), other.attr("AppliedConditions")), (Some("uboth"), Some("Condition/Not here Condition/B")));
    assert_eq!(other.attr("RubyString"), Some("uone"), "typed text is no reference");
    assert_eq!(report.references, 1);
}
