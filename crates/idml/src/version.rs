//! Writing a package for an older IDML version.
//!
//! [`for_version`] takes a package's parts as they are written for the current version and gives
//! them for an [`ExportVersion`]: every part says that version, what the version doesn't have is
//! left out, and no reference points at something left out. [`features`] is the table it goes by.
//!
//! The table holds what a published document dates. A name it lacks counts as part of
//! the oldest version, so it is always written.
//!
//! ```
//! use craft_idml::{parse_part, part_xml};
//! use designcraft_idml::version::{ExportVersion, designmap_xml_for, for_version};
//!
//! let story = parse_part(br#"<idPkg:Story DOMVersion="16.0"><Story Self="u1"><ParagraphStyleRange ParagraphBorderOn="true"><Content>Text</Content></ParagraphStyleRange></Story></idPkg:Story>"#)?;
//! let (parts, report) = for_version(vec![("Stories/Story_u1.xml", story)], ExportVersion::V12_0);
//! for (name, root) in &parts {
//!     let _bytes = if *name == "designmap.xml" { designmap_xml_for(root, report.written) } else { part_xml(root) };
//! }
//! assert_eq!(report.written, ExportVersion::V12_0);
//! assert_eq!(report.dropped[0].feature.label, "paragraph borders");
//! # Ok::<(), craft_xml::Error>(())
//! ```

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;

use craft_idml::model::GraphicKind;
use craft_idml::{Props, designmap_xml_with_pi};
use craft_xml::{El, Node};

/// An IDML version a package can be written for, oldest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum ExportVersion {
    /// The oldest IDML there is.
    V6_0,
    V8_0,
    V10_0,
    V12_0,
    V14_0,
    /// The current version, [`craft_idml::DOM_VERSION`].
    #[default]
    V16_0,
}

impl ExportVersion {
    /// Every version, oldest first.
    pub const ALL: &'static [ExportVersion] =
        &[ExportVersion::V6_0, ExportVersion::V8_0, ExportVersion::V10_0, ExportVersion::V12_0, ExportVersion::V14_0, ExportVersion::V16_0];

    /// The version as `DOMVersion` spells it (`14.0`).
    pub const fn as_str(self) -> &'static str {
        match self {
            ExportVersion::V6_0 => "6.0",
            ExportVersion::V8_0 => "8.0",
            ExportVersion::V10_0 => "10.0",
            ExportVersion::V12_0 => "12.0",
            ExportVersion::V14_0 => "14.0",
            ExportVersion::V16_0 => "16.0",
        }
    }

    /// The version [`ExportVersion::as_str`] spells `s`; `None` for any other text.
    pub fn parse(s: &str) -> Option<ExportVersion> {
        ExportVersion::ALL.iter().copied().find(|v| v.as_str() == s)
    }
}

impl fmt::Display for ExportVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Names of the format that came with one feature.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Feature {
    /// What the names are for, in English, to name in a message.
    pub label: &'static str,
    /// The oldest [`ExportVersion`] that has the feature. One introduced after 14.0 has
    /// [`ExportVersion::V16_0`]: only the current version is written with it.
    pub since: ExportVersion,
    names: &'static [Name],
    off: Off,
}

/// A property here is an attribute or a child of `<Properties>`, as in [`Props`]; its owner is the
/// element it is on, or `None` for any element.
#[derive(Debug, PartialEq, Eq)]
enum Name {
    Element(&'static str),
    Property(Option<&'static str>, &'static str),
    /// Every property whose name starts so.
    Family(Option<&'static str>, &'static str),
}

/// When an element that has names of a feature doesn't use it.
#[derive(Debug, PartialEq, Eq)]
enum Off {
    Never,
    /// It states at least one of these properties, and each one it states has this value.
    Stated(&'static [(&'static str, &'static str)]),
    /// It doesn't state this count, or states none.
    NoneOf(&'static str),
    /// What it states of its corners fits in one shape and one radius ([`shared_corner`]).
    CornersAlike,
    /// It isn't a cell that shows a graphic, and doesn't state that it clips one: a text cell or
    /// a cell style can hold the options of a graphic cell without being one.
    NotGraphicCell,
}

impl Off {
    fn holds(&self, el: &El) -> bool {
        match self {
            Off::Never => false,
            Off::Stated(values) => states_only(el, values),
            Off::NoneOf(count) => el.num(count).is_none_or(|n| n <= 0.0),
            Off::CornersAlike => shared_corner(el).is_some_and(|corner| corner.whole),
            Off::NotGraphicCell => el.boolean("ClipContentToGraphicCell") != Some(true) && !is_graphic_cell(el),
        }
    }
}

/// Does `el` state at least one of these properties, and each one it states with this value?
fn states_only(el: &El, values: &[(&str, &str)]) -> bool {
    let mut stated = values.iter().filter_map(|(key, value)| el.value(key).map(|v| v == *value)).peekable();
    stated.peek().is_some() && stated.all(|same| same)
}

/// The shape and the radius of each corner.
const CORNERS: [(&str, &str); 4] = [
    ("TopLeftCornerOption", "TopLeftCornerRadius"),
    ("TopRightCornerOption", "TopRightCornerRadius"),
    ("BottomLeftCornerOption", "BottomLeftCornerRadius"),
    ("BottomRightCornerOption", "BottomRightCornerRadius"),
];

/// What the older properties, one shape and one radius for all corners, can say of an element's.
struct SharedCorner {
    option: Option<String>,
    radius: Option<String>,
    /// They say all that the element does.
    whole: bool,
}

/// The older properties for the four corners of `el`: when it states the same shape for all of
/// them, that shape, with their radius; when it states no shape but one radius for all, that. Of
/// different radii the first is taken. A radius stated for some corners only is left out, since the
/// others have the style's; so is any other mixture, since the style can give the rest.
fn shared_corner(el: &El) -> Option<SharedCorner> {
    let options = CORNERS.map(|(option, _)| el.value(option));
    let radii = CORNERS.map(|(_, radius)| el.num(radius));
    let one_shape = options.iter().all(|o| *o == options[0]);
    let one_radius = radii.iter().all(|r| *r == radii[0]);
    if !one_shape || (options[0].is_none() && !(one_radius && radii[0].is_some())) {
        return None;
    }
    let radius = if radii.iter().all(Option::is_some) { radii[0].map(craft_idml::value::num) } else { None };
    let [option, ..] = options;
    // A corner without a shape has no radius to lose.
    let whole = one_radius || option.as_deref() == Some("None");
    Some(SharedCorner { option, radius, whole })
}

/// Is `el` a cell with a graphic in it? No attribute this crate knows marks a graphic cell, so a
/// text cell with a graphic anchored in its text counts too. A graphic in a nested table doesn't.
fn is_graphic_cell(el: &El) -> bool {
    if el.local() != "Cell" {
        return false;
    }
    let mut open = vec![el];
    while let Some(el) = open.pop() {
        for child in el.elements().filter(|e| e.local() != "Table") {
            if GraphicKind::of(child.local()).is_some() {
                return true;
            }
            open.push(child);
        }
    }
    false
}

impl Feature {
    fn has_element(&self, element: &str) -> bool {
        self.names.iter().any(|n| matches!(n, Name::Element(e) if *e == element))
    }

    fn has_property(&self, owner: &str, property: &str) -> bool {
        self.names.iter().any(|n| match n {
            Name::Element(_) => false,
            Name::Property(on, name) => on.is_none_or(|on| on == owner) && *name == property,
            Name::Family(on, prefix) => on.is_none_or(|on| on == owner) && property.starts_with(prefix),
        })
    }

    fn may_be_on(&self, owner: &str) -> bool {
        self.names.iter().any(|n| match n {
            Name::Element(_) => false,
            Name::Property(on, _) | Name::Family(on, _) => on.is_none_or(|on| on == owner),
        })
    }
}

// Each entry's comment names its source: the public InDesign help (unless it says otherwise, the
// November 2019 edition of the PDF manual), other documents of the vendor, or the "InDesign New
// Features Guide" by James Wamser, a third-party compilation of the vendor's new-features
// documents, which also gives the releases their version numbers. An entry that rests on that
// compilation alone says "guide only". A release between two listed versions gives the next one.
//
// Date a new entry the same way; leave out a name no source dates: it is written for 6.0 too. The
// names known to be in doubt are these; others may be, since not every name has been looked up:
// - `KeepRuleAboveInFrame`, a row's `MaximumHeight` and `ClipContentToTextCell`: they exist by 7.0,
//   and no source says whether they are older.
// - A cell's `TextTopInset`, `TextLeftInset`, `TextBottomInset` and `TextRightInset`, and `AutoFit`
//   in `FrameFittingOption`.
// - An object style's `EnableStrokeAndCornerOptions`; a link's `AssetURL` and `AssetID`; a font's
//   `TypekitID`; a language's `HyphenationVendor` and `SpellingVendor`.
// - The right-to-left names: `TableDirection`, `ParagraphDirection`, `StoryDirection`,
//   `CharacterDirection`, `DigitsType`, `Kashidas`, `ParagraphKashidaWidth`, `DiacriticPosition`,
//   `XOffsetDiacritic`, `YOffsetDiacritic`.
// - A page's `GeometricBounds` and `ItemTransform`: pages of different sizes came with 7.0, but a
//   page without its bounds is not safe to write.
static FEATURES: &[Feature] = &[
    // CS5 "What's New" and the CS5 user manual: 7.0, for this and the next.
    Feature {
        label: "paragraphs that span or split columns",
        since: ExportVersion::V8_0,
        names: &[
            Name::Property(None, "SpanColumnType"),
            Name::Property(None, "SpanSplitColumnCount"),
            Name::Property(None, "SpanColumnMinSpaceBefore"),
            Name::Property(None, "SpanColumnMinSpaceAfter"),
            Name::Property(None, "SplitColumnInsideGutter"),
            Name::Property(None, "SplitColumnOutsideGutter"),
        ],
        off: Off::Stated(&[("SpanColumnType", "SingleColumn")]),
    },
    Feature {
        label: "options for each corner",
        since: ExportVersion::V8_0,
        names: &[
            Name::Property(None, "TopLeftCornerOption"),
            Name::Property(None, "TopLeftCornerRadius"),
            Name::Property(None, "TopRightCornerOption"),
            Name::Property(None, "TopRightCornerRadius"),
            Name::Property(None, "BottomLeftCornerOption"),
            Name::Property(None, "BottomLeftCornerRadius"),
            Name::Property(None, "BottomRightCornerOption"),
            Name::Property(None, "BottomRightCornerRadius"),
        ],
        off: Off::CornersAlike,
    },
    // Guide only, 7.0, for this and the next.
    Feature {
        label: "balanced columns",
        since: ExportVersion::V8_0,
        names: &[Name::Property(Some("TextFramePreference"), "VerticalBalanceColumns")],
        off: Off::Stated(&[("VerticalBalanceColumns", "false")]),
    },
    Feature {
        label: "keep with previous",
        since: ExportVersion::V8_0,
        names: &[Name::Property(None, "KeepWithPrevious")],
        off: Off::Stated(&[("KeepWithPrevious", "false")]),
    },
    // CS5 "What's New": 7.0. A change with text in it raises the version instead of being left out.
    Feature {
        label: "tracked changes",
        since: ExportVersion::V8_0,
        names: &[Name::Element("Change"), Name::Property(Some("Story"), "TrackChanges")],
        off: Off::Stated(&[("TrackChanges", "false")]),
    },
    // The CS5 user manual: 7.5, for this and the next.
    Feature { label: "object export options", since: ExportVersion::V8_0, names: &[Name::Element("ObjectExportOption")], off: Off::Never },
    Feature {
        label: "EPUB splits at a paragraph style",
        since: ExportVersion::V8_0,
        names: &[Name::Property(Some("ParagraphStyle"), "SplitDocument")],
        off: Off::Stated(&[("SplitDocument", "false")]),
    },
    // "Map styles to export tags": CS5.5 and later.
    Feature { label: "export tags of styles", since: ExportVersion::V8_0, names: &[Name::Element("StyleExportTagMap")], off: Off::Never },
    // "New Document options": CS6 and later.
    Feature {
        label: "primary text frame",
        since: ExportVersion::V8_0,
        names: &[Name::Property(Some("DocumentPreference"), "CreatePrimaryTextFrame")],
        off: Off::Stated(&[("CreatePrimaryTextFrame", "false")]),
    },
    // "Text Frame fitting options": CS6 and later, for both this and the next.
    Feature {
        label: "flexible column width",
        since: ExportVersion::V8_0,
        names: &[Name::Property(Some("TextFramePreference"), "UseFlexibleColumnWidth")],
        off: Off::Stated(&[("UseFlexibleColumnWidth", "false")]),
    },
    Feature {
        label: "text frame auto-sizing",
        since: ExportVersion::V8_0,
        names: &[
            Name::Family(Some("TextFramePreference"), "AutoSizing"),
            Name::Property(Some("TextFramePreference"), "UseMinimumHeightForAutoSizing"),
            Name::Property(Some("TextFramePreference"), "MinimumHeightForAutoSizing"),
            Name::Property(Some("TextFramePreference"), "UseMinimumWidthForAutoSizing"),
            Name::Property(Some("TextFramePreference"), "MinimumWidthForAutoSizing"),
            Name::Property(Some("TextFramePreference"), "UseNoLineBreaksForAutoSizing"),
        ],
        off: Off::Stated(&[("AutoSizingType", "Off")]),
    },
    // "Liquid layouts and Alternate layouts": CS6 and later, for this and the next two.
    Feature {
        label: "liquid page rules",
        since: ExportVersion::V8_0,
        names: &[Name::Property(Some("Page"), "LayoutRule")],
        off: Off::Stated(&[("LayoutRule", "Off")]),
    },
    Feature {
        label: "liquid guides",
        since: ExportVersion::V8_0,
        names: &[Name::Property(Some("Guide"), "GuideType")],
        off: Off::Stated(&[("GuideType", "Ruler")]),
    },
    Feature {
        label: "alternate layouts",
        since: ExportVersion::V8_0,
        names: &[Name::Property(Some("Section"), "AlternateLayout"), Name::Property(Some("Section"), "AlternateLayoutLength")],
        off: Off::Never,
    },
    // Guide only, 10.0. The root group lists every swatch, so it says nothing of groups in use.
    Feature {
        label: "colour groups",
        since: ExportVersion::V10_0,
        names: &[Name::Element("ColorGroup"), Name::Element("ColorGroupSwatch")],
        off: Off::Stated(&[("IsRootColorGroup", "true")]),
    },
    // The CC 2015 manual: 11.0, for this and the next.
    Feature {
        label: "paragraph shading",
        since: ExportVersion::V12_0,
        names: &[Name::Family(None, "ParagraphShading")],
        off: Off::Stated(&[("ParagraphShadingOn", "false")]),
    },
    Feature {
        label: "graphic cells",
        since: ExportVersion::V12_0,
        names: &[
            Name::Property(None, "ClipContentToGraphicCell"),
            Name::Property(None, "GraphicTopInset"),
            Name::Property(None, "GraphicLeftInset"),
            Name::Property(None, "GraphicBottomInset"),
            Name::Property(None, "GraphicRightInset"),
        ],
        off: Off::NotGraphicCell,
    },
    // "Make all footnotes span across columns": on in new documents of CC 2017, off in documents
    // of earlier versions.
    Feature {
        label: "footnotes that span columns",
        since: ExportVersion::V12_0,
        names: &[Name::Property(Some("FootnoteOption"), "EnableStraddling")],
        off: Off::Stated(&[("EnableStraddling", "false")]),
    },
    // "What's New in InDesign" (and, for this one, the October 2017 release announcement): new in
    // the October 2017 release, 13.0, for this and the next. `EndnoteRange` is the only name of
    // endnotes this crate knows; other elements and settings of theirs would be written as they are.
    Feature { label: "endnotes", since: ExportVersion::V14_0, names: &[Name::Element("EndnoteRange")], off: Off::Never },
    Feature {
        label: "paragraph borders",
        since: ExportVersion::V14_0,
        names: &[Name::Family(None, "ParagraphBorder")],
        off: Off::Stated(&[("ParagraphBorderOn", "false")]),
    },
    // "What's New in InDesign": new in the March 2018 release.
    Feature {
        label: "merged paragraph borders and shading",
        since: ExportVersion::V14_0,
        names: &[Name::Property(None, "MergeConsecutiveParaBorders")],
        off: Off::Stated(&[("MergeConsecutiveParaBorders", "false")]),
    },
    // Guide only, 14.0.
    Feature {
        label: "spacing between paragraphs of one style",
        since: ExportVersion::V14_0,
        names: &[Name::Property(None, "SameParaStyleSpacing")],
        off: Off::Stated(&[("SameParaStyleSpacing", "Nothing")]),
    },
    // "What's new in InDesign": the November 2019 release (15.0), for this and the next.
    Feature { label: "SVG graphics", since: ExportVersion::V16_0, names: &[Name::Element("SVG")], off: Off::Never },
    Feature {
        label: "column rules",
        since: ExportVersion::V16_0,
        names: &[Name::Family(Some("TextFramePreference"), "ColumnRule")],
        off: Off::Stated(&[("ColumnRuleOverride", "false")]),
    },
    // Release notes, version 21.5: header columns and captions in the table setup.
    Feature {
        label: "table header columns",
        since: ExportVersion::V16_0,
        names: &[Name::Property(Some("Table"), "NumHeaderColumns"), Name::Property(Some("Table"), "HeaderColumnsPosition")],
        off: Off::NoneOf("NumHeaderColumns"),
    },
    Feature {
        label: "table captions",
        since: ExportVersion::V16_0,
        names: &[Name::Property(Some("Table"), "CaptionParagraphCount"), Name::Property(Some("Table"), "CaptionPosition")],
        off: Off::NoneOf("CaptionParagraphCount"),
    },
];

/// The features introduced after the oldest version, oldest first.
pub fn features() -> &'static [Feature] {
    FEATURES
}

/// The oldest version that has the element `name` (without a prefix).
pub fn element_since(name: &str) -> ExportVersion {
    FEATURES.iter().find(|f| f.has_element(name)).map_or(ExportVersion::V6_0, |f| f.since)
}

/// The oldest version that has `property` on the element `owner`, written as an attribute or as a
/// child of `<Properties>`.
pub fn property_since(owner: &str, property: &str) -> ExportVersion {
    FEATURES.iter().find(|f| f.has_property(owner, property)).map_or(ExportVersion::V6_0, |f| f.since)
}

/// What [`for_version`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct VersionReport {
    /// The version asked for.
    pub target: ExportVersion,
    /// The version the parts are for: `target`, or later when something in [`raised`] needs it.
    ///
    /// [`raised`]: VersionReport::raised
    pub written: ExportVersion,
    /// What was left out, one entry per feature in the order of [`features`].
    pub dropped: Vec<Dropped>,
    /// References removed, from elements that stay, because what they pointed at was left out.
    pub references: usize,
    /// Elements left out because the reference they stand for was removed: a hyperlink whose
    /// source or destination went. How many of each element.
    pub orphaned: BTreeMap<String, usize>,
    /// What could not be left out of `target` without losing story content, so raised the version.
    pub raised: Vec<Raised>,
}

/// A feature that was left out.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Dropped {
    pub feature: &'static Feature,
    /// The names of the elements and properties left out.
    pub names: BTreeSet<String>,
    /// Elements left out, and elements that lost a property. An element left out inside another of
    /// the same feature is part of that one: a colour group and its swatches are one.
    pub count: usize,
    /// Those of `count` that used the feature. Writers state many properties with the value that
    /// turns the feature off; leaving those out loses nothing. An element that states only part of
    /// a setting, such as a border's colour without whether there is a border, counts as using it:
    /// the rest can come from a style. Corners that one shape and one radius describe don't count.
    pub used: usize,
}

/// A feature whose elements hold story content, so the version was raised to one that has it.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Raised {
    pub feature: &'static Feature,
    /// Elements that hold story content.
    pub count: usize,
}

/// `parts`, written for the current version, as parts for `target`. `N` is whatever the caller
/// knows a part by, such as its name in the package.
///
/// - The root of every IDML part gets the version as its `DOMVersion`, one that has none included.
///   A part that isn't IDML (`META-INF/container.xml`) comes back unchanged.
/// - An element newer than the version is left out with its contents, and so is a newer property,
///   as an attribute or in `<Properties>`.
/// - Four corners of the same shape are written as `CornerOption` and `CornerRadius`, which have no
///   corner of their own and which [`craft_idml::model`] reads for a corner without options. Of
///   different radii one is kept, and the element counts as [`Dropped::used`].
/// - A newer element that holds story content, or a frame that shows a story, is kept: the version
///   is raised to the oldest that has it, and [`VersionReport::raised`] says so. Story content is
///   text, and also the tables and anchored objects among it. It is never left out.
/// - Typed text outside stories, such as an object's alternative text, goes with the feature it
///   belongs to. [`Dropped::used`] says how many elements used a feature that was left out: warn
///   about those.
/// - A reference to an element left out is removed, in whichever part it is; a list of references
///   keeps the others. In an `OverrideList` the pair of a parent item left out goes, and a local
///   copy left out becomes `n`, which is how the format says there is none.
/// - An element that means nothing without the reference, such as a hyperlink without its source,
///   goes with it, and so do the references to that element, until none is left
///   ([`VersionReport::orphaned`]).
///
/// Parts for the current version, asked for or raised to, come back unchanged. Write the
/// designmap with [`designmap_xml_for`], whose processing instruction names the version too.
pub fn for_version<N>(mut parts: Vec<(N, El)>, target: ExportVersion) -> (Vec<(N, El)>, VersionReport) {
    let raised = content_holders(&parts, target);
    let written = raised.iter().map(|r| r.feature.since).fold(target, ExportVersion::max);
    let mut report = VersionReport { target, written, dropped: Vec::new(), references: 0, orphaned: BTreeMap::new(), raised };
    if written == ExportVersion::default() {
        return (parts, report);
    }
    let mut dropped: Vec<Dropped> =
        FEATURES.iter().filter(|f| f.since > written).map(|feature| Dropped { feature, names: BTreeSet::new(), count: 0, used: 0 }).collect();
    let mut gone = HashSet::new();
    for (_, root) in &mut parts {
        if is_idml_part(root) {
            root.set_attr("DOMVersion", written);
            drop_newer(root, &mut dropped, &mut gone);
        }
    }
    dropped.retain(|d| d.count > 0);
    report.dropped = dropped;
    if !gone.is_empty() {
        let ids = Ids::new(gone, &parts);
        for (_, root) in parts.iter_mut().filter(|(_, root)| is_idml_part(root)) {
            ids.unlink(root, &mut report);
        }
    }
    (parts, report)
}

/// `designmap.xml` as bytes for `version`: [`craft_idml::designmap_xml`] with the version in its
/// `<?aid …?>` instruction.
pub fn designmap_xml_for(root: &El, version: ExportVersion) -> Vec<u8> {
    let pi = format!("<?aid style=\"50\" type=\"document\" readerVersion=\"6.0\" featureSet=\"257\" product=\"{version}(1)\" ?>");
    designmap_xml_with_pi(root, &pi)
}

fn is_idml_part(root: &El) -> bool {
    root.prefix() == "idPkg" || root.name == "Document" || root.has_attr("DOMVersion")
}

/// `el` and everything in it.
fn with_descendants(el: &El) -> impl Iterator<Item = &El> {
    std::iter::once(el).chain(el.descendants())
}

/// An element whose children are being looked at.
struct Open<'a> {
    el: &'a El,
    children: std::slice::Iter<'a, Node>,
    /// Is there story content in what was looked at so far?
    holds: bool,
}

impl<'a> Open<'a> {
    fn new(el: &'a El) -> Open<'a> {
        Open { el, children: el.children.iter(), holds: is_content(el) }
    }
}

/// The features newer than `target` that can't be left out. A part's root can't be left out
/// either, whatever it holds.
fn content_holders<N>(parts: &[(N, El)], target: ExportVersion) -> Vec<Raised> {
    let mut raised: Vec<Raised> = FEATURES.iter().filter(|f| f.since > target).map(|feature| Raised { feature, count: 0 }).collect();
    if raised.is_empty() {
        return raised;
    }
    // From the bottom up, so that what an element holds is known when its children are done.
    let mut open: Vec<Open<'_>> = Vec::new();
    for (_, root) in parts.iter().filter(|(_, root)| is_idml_part(root)) {
        open.push(Open::new(root));
        while let Some(top) = open.last_mut() {
            match top.children.next() {
                Some(Node::El(child)) => open.push(Open::new(child)),
                Some(_) => {}
                None => {
                    let Some(done) = open.pop() else { break };
                    if (done.holds || open.is_empty())
                        && let Some(r) = raised.iter_mut().find(|r| r.feature.has_element(done.el.local()))
                    {
                        r.count += 1;
                    }
                    if let Some(parent) = open.last_mut() {
                        parent.holds |= done.holds;
                    }
                }
            }
        }
    }
    raised.retain(|r| r.count > 0);
    raised
}

/// Is `el` itself story content, or a wrapper with some in it, or a frame that shows a story?
/// Whatever a wrapper holds besides its properties is content: text, a table, an anchored object.
fn is_content(el: &El) -> bool {
    match el.local() {
        "Change" | "EndnoteRange" => el.elements().any(|e| e.local() != "Properties"),
        "Content" => !el.children.is_empty(),
        "Br" | "TextVariableInstance" => true,
        _ => el.attr("ParentStory").is_some_and(|story| story != "n"),
    }
}

fn holds_content(el: &El) -> bool {
    with_descendants(el).any(is_content)
}

/// Takes what `dropped` lists out of `root`, and puts the `Self` of each element taken into `gone`.
fn drop_newer(root: &mut El, dropped: &mut [Dropped], gone: &mut HashSet<String>) {
    let mut open = vec![root];
    while let Some(el) = open.pop() {
        el.children.retain(|n| {
            let Node::El(child) = n else { return true };
            if !dropped.iter().any(|d| d.feature.has_element(child.local())) {
                return true;
            }
            // Each element with the features it is inside an element of.
            let mut inner: Vec<(&El, Vec<&'static str>)> = vec![(child, Vec::new())];
            while let Some((e, mut inside)) = inner.pop() {
                gone.extend(e.attr("Self").map(str::to_string));
                if let Some(d) = dropped.iter_mut().find(|d| d.feature.has_element(e.local())) {
                    d.names.insert(e.local().to_string());
                    if !inside.contains(&d.feature.label) {
                        d.count += 1;
                        d.used += usize::from(!d.feature.off.holds(e));
                        inside.push(d.feature.label);
                    }
                }
                inner.extend(e.elements().map(|c| (c, inside.clone())));
            }
            false
        });
        for d in dropped.iter_mut() {
            drop_properties(el, d);
        }
        open.extend(el.elements_mut());
    }
}

/// Takes the properties of one feature off `el`, in both spellings.
fn drop_properties(el: &mut El, dropped: &mut Dropped) {
    let feature = dropped.feature;
    if !feature.may_be_on(el.local()) {
        return;
    }
    let off = feature.off.holds(el);
    let corner = if feature.off == Off::CornersAlike { shared_corner(el) } else { None };
    let El { name, attrs, children } = el;
    let owner = name.rsplit_once(':').map_or(name.as_str(), |(_, local)| local);
    let mut names = Vec::new();
    attrs.retain(|(key, _)| keep_property(feature, owner, key, &mut names));
    let in_attrs = names.len();
    for n in children.iter_mut() {
        if let Node::El(props) = n
            && props.local() == "Properties"
        {
            props.children.retain(|p| match p {
                Node::El(p) => keep_property(feature, owner, p.local(), &mut names),
                _ => true,
            });
        }
    }
    if names.len() > in_attrs {
        children.retain(|n| !matches!(n, Node::El(p) if p.local() == "Properties" && p.elements().next().is_none()));
    }
    if !names.is_empty() {
        dropped.names.extend(names);
        dropped.count += 1;
        dropped.used += usize::from(!off);
    }
    if let Some(corner) = corner {
        for (key, value) in [("CornerOption", corner.option), ("CornerRadius", corner.radius)] {
            let Some(value) = value else { continue };
            // In place of one in the other spelling.
            for node in &mut el.children {
                if let Node::El(props) = node
                    && props.local() == "Properties"
                {
                    props.children.retain(|p| !matches!(p, Node::El(p) if p.local() == key));
                }
            }
            el.set_attr(key, value);
        }
    }
}

/// Is `key` not one of the feature's properties? One that is goes into `names`.
fn keep_property(feature: &Feature, owner: &str, key: &str, names: &mut Vec<String>) -> bool {
    let keep = !feature.has_property(owner, key);
    if !keep {
        names.push(key.to_string());
    }
    keep
}

/// Attributes of this crate's model and of DesignCraft's export that hold text a user typed or a
/// name from outside the package (a font, a file, an ink), or an element's own id: equal to an id
/// only by chance.
const NOT_REFERENCES: &[&str] = &[
    // Names, labels and the element's own id.
    "Self",
    "Name",
    "NamePrefix",
    "BaseName",
    "Key",
    "Value",
    "AlternateLayout",
    "SortOrder",
    "AppliedPathName",
    "ContourPathName",
    "ExportTag",
    "ExportClass",
    "ExportAttributes",
    // Text shown on a page or in a list.
    "Marker",
    "Prefix",
    "Suffix",
    "Separator",
    "SeparatorText",
    "SectionPrefix",
    "StoryTitle",
    "Title",
    "CustomAltText",
    "CustomText",
    "CustomTypeString",
    "ResultText",
    "TextBefore",
    "TextAfter",
    "Contents",
    "RubyString",
    "Leader",
    "AlignmentCharacter",
    "BulletsTextAfter",
    "NumberingExpression",
    "KentenCustomCharacter",
    "Format",
    // Characters and patterns.
    "CustomCharacters",
    "Delimiter",
    "GrepExpression",
    "SingleQuotes",
    "DoubleQuotes",
    "CantBeginLineChars",
    "CantEndLineChars",
    "HangingPunctuationChars",
    "CantBeSeparatedChars",
    // Fonts, inks, languages and files.
    "FontFamily",
    "FontStyle",
    "FontStyleName",
    "FontStyleNameNative",
    "FullName",
    "FullNameNative",
    "PostScriptName",
    "PlatformName",
    "BulletsFontStyle",
    "KentenFontStyle",
    "RubyFontStyle",
    "AliasInkName",
    "PrimaryLanguageName",
    "SublanguageName",
    "DestinationURL",
    "LinkResourceURI",
    "AssetURL",
    "AssetID",
];

/// Attributes that are lists of ids, even when the package lacks some of them. Any other value is
/// a list only if every id in it is known.
const ID_LISTS: &[&str] = &["StoryList", "OverrideList", "AppliedConditions"];

/// Most words an id in a list may have: ids hold style and condition names, spaces included.
const MAX_ID_WORDS: usize = 64;

/// Elements that stand for a reference, with the reference: without it they mean nothing.
const NEEDED: &[(&str, &str)] = &[
    // `hyperlink_el` writes both ends, and DesignCraft's import (`read_hyperlinks`) skips a link
    // without one of them, and a source or a destination that leads nowhere.
    ("Hyperlink", "Source"),
    ("Hyperlink", "Destination"),
    ("HyperlinkPageItemSource", "SourcePageItem"),
];

/// The references `el` means nothing without, in either spelling.
fn needed(el: &El) -> impl Iterator<Item = String> {
    NEEDED.iter().filter(move |(element, _)| *element == el.local()).filter_map(move |(_, key)| el.value(key))
}

/// The ids of a package some elements were left out of.
struct Ids {
    gone: HashSet<String>,
    /// The ids still there, and `n`, the reference to nothing.
    kept: HashSet<String>,
    /// Words of the id with the most.
    longest: usize,
    /// The lengths in bytes that ids have.
    lengths: BTreeSet<usize>,
    /// The first words of the ids.
    starts: HashSet<String>,
}

impl Ids {
    /// `gone`, less the ids an element still has, plus those of the elements that go because
    /// nothing is left of a reference they need.
    fn new<N>(mut gone: HashSet<String>, parts: &[(N, El)]) -> Ids {
        // How many elements have an id, and `n`, which none can take away.
        let mut copies = HashMap::from([("n".to_string(), 1_usize)]);
        let mut waiting: HashMap<String, Vec<&El>> = HashMap::new();
        for (_, root) in parts.iter().filter(|(_, root)| is_idml_part(root)) {
            for el in with_descendants(root) {
                if let Some(id) = el.attr("Self") {
                    *copies.entry(id.to_string()).or_default() += 1;
                }
                if !std::ptr::eq(el, root) {
                    needed(el).for_each(|id| waiting.entry(id).or_default().push(el));
                }
            }
        }
        gone.retain(|id| !copies.contains_key(id));
        let mut next: Vec<String> = gone.iter().cloned().collect();
        let mut out: HashSet<*const El> = HashSet::new();
        while let Some(id) = next.pop() {
            for el in waiting.remove(&id).unwrap_or_default().into_iter().filter(|el| !holds_content(el)) {
                for e in with_descendants(el).filter(|e| out.insert(std::ptr::from_ref(*e))) {
                    let Some(own) = e.attr("Self") else { continue };
                    let left = copies.get(own).map_or(0, |n| n.saturating_sub(1));
                    if left > 0 {
                        copies.insert(own.to_string(), left);
                    } else if copies.remove(own).is_some() {
                        gone.insert(own.to_string());
                        next.push(own.to_string());
                    }
                }
            }
        }
        let kept: HashSet<String> = copies.into_keys().collect();
        let longest = gone.iter().chain(&kept).map(|id| id.split(' ').count()).max().unwrap_or(1).min(MAX_ID_WORDS);
        let lengths = gone.iter().chain(&kept).map(String::len).collect();
        let starts = gone.iter().chain(&kept).filter_map(|id| id.split(' ').next()).map(str::to_string).collect();
        Ids { gone, kept, longest, lengths, starts }
    }

    /// Does `el` go because a reference it needs is gone? One that holds story content stays.
    fn orphans(&self, el: &El) -> bool {
        needed(el).any(|id| self.gone.contains(&id)) && !holds_content(el)
    }

    /// Removes the references in `root` to ids that are gone, and the elements that need them.
    fn unlink(&self, root: &mut El, report: &mut VersionReport) {
        let mut open = vec![root];
        while let Some(el) = open.pop() {
            el.attrs.retain_mut(|(key, value)| {
                let Some((left, removed)) = self.without_gone(key, value) else { return true };
                report.references += removed;
                let keep = left.is_some();
                *value = left.unwrap_or_default();
                keep
            });
            el.children.retain(|n| {
                let Node::El(e) = n else { return true };
                if self.orphans(e) {
                    *report.orphaned.entry(e.local().to_string()).or_default() += 1;
                    return false;
                }
                let gone = e.attr("type") == Some("object") && self.gone.contains(e.text().trim());
                report.references += usize::from(gone);
                !gone
            });
            open.extend(el.elements_mut());
        }
    }

    /// The attribute `key="value"` without the ids that are gone (`None`: without the attribute),
    /// and how many those are; `None` when it has none.
    fn without_gone(&self, key: &str, value: &str) -> Option<(Option<String>, usize)> {
        if NOT_REFERENCES.contains(&key) {
            return None;
        }
        let list = ID_LISTS.contains(&key);
        if !list && self.gone.contains(value) {
            return Some((None, 1));
        }
        if !list && self.kept.contains(value) {
            return None;
        }
        let ids = self.split(value, list)?;
        let mut left = Vec::with_capacity(ids.len());
        let mut removed = 0;
        if key == "OverrideList" && ids.len().is_multiple_of(2) {
            for pair in ids.chunks(2) {
                let [parent, copy] = pair else { continue };
                if self.gone.contains(*parent) {
                    removed += 1 + usize::from(self.gone.contains(*copy));
                } else if self.gone.contains(*copy) {
                    removed += 1;
                    left.extend([*parent, "n"]);
                } else {
                    left.extend([*parent, *copy]);
                }
            }
        } else {
            left.extend(ids.iter().copied().filter(|id| !self.gone.contains(*id)));
            removed = ids.len() - left.len();
        }
        (removed > 0).then(|| ((list || !left.is_empty()).then(|| left.join(" ")), removed))
    }

    /// The ids `value` lists, the longest known id first where names have spaces. An unknown word
    /// is an id of its own in a `list`; anywhere else it means the value isn't a list.
    ///
    /// Only a stretch that starts and is as long as some id is looked up, so that a value of many
    /// words costs little when an id has many too.
    fn split<'v>(&self, value: &'v str, list: bool) -> Option<Vec<&'v str>> {
        let known = |id: &str| self.gone.contains(id) || self.kept.contains(id);
        let most = self.lengths.last().copied().unwrap_or(0);
        let mut ids = Vec::new();
        let mut rest = value.trim();
        while !rest.is_empty() {
            let word = rest.find(' ').unwrap_or(rest.len());
            let known_end = rest.get(..word).filter(|word| self.starts.contains(*word)).and_then(|_| {
                let ends = rest.match_indices(' ').map(|(i, _)| i).chain([rest.len()]).take(self.longest).take_while(|end| *end <= most);
                ends.filter(|end| self.lengths.contains(end) && rest.get(..*end).is_some_and(known)).last()
            });
            let end = match known_end {
                Some(end) => end,
                None if list => word,
                None => return None,
            };
            let (id, after) = rest.split_at(end);
            ids.push(id);
            rest = after.trim_start();
        }
        Some(ids)
    }
}
