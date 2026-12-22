//! Reference integrity of an IDML package: [`check`] reads any file and says what is wrong with it.
//!
//! It finds structural faults that need no schema: parts that are missing, not listed or not
//! well-formed, ids written twice, references that name no element, chains that lead back to their
//! start, and values outside their range. It is not a schema validator: an element or attribute
//! IDML does not allow in a place is not reported.
//!
//! The file is not trusted. Parts are read as a stream of events within the budgets the importer
//! uses, no tree is built, and what is kept of a part (its ids and the references not resolved
//! yet) has a budget of its own.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

use craft_idml::value::{matrix, nums, percent_decode};
use craft_xml::Event;

/// Problems listed one by one; the rest are only counted.
const MAX_PROBLEMS: usize = 200;
/// Bytes of ids and unresolved references kept while the parts are read.
const MAX_KEPT: usize = 512 << 20;
/// What keeping one id or reference costs besides its text.
const KEPT_ENTRY: usize = 96;
/// Characters of a name or id from the file that a problem repeats.
const MAX_SHOWN: usize = 80;

/// What kind of fault a [`Problem`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProblemKind {
    /// The file is not a ZIP archive, or lacks what makes it an IDML package.
    Package,
    /// `designmap.xml` names a part the package lacks, or is missing itself.
    MissingPart,
    /// The package holds a part `designmap.xml` does not name.
    UnlistedPart,
    /// `designmap.xml` names a part twice, or the archive holds two files of one name.
    DuplicatePart,
    /// A part could not be read to its end: its XML is not well-formed, or it is over a limit.
    UnreadablePart,
    /// Parts give different DOM versions.
    MixedVersions,
    /// Two elements have the same `Self`.
    DuplicateId,
    /// An id with a `%` that starts no escape, or a reference whose escapes differ from its id's.
    EscapedId,
    /// A reference that names no element of the package.
    DanglingReference,
    /// An override on a page that names no item as its copy. A deleted override is written `n`; an
    /// id that is missing is common in files of other applications.
    OverrideWithoutCopy,
    /// Styles based on each other, or text frames threaded in a ring.
    Cycle,
    /// Text with a character XML does not allow.
    IllegalCharacter,
    /// A colour, tint or transform that is malformed or out of range.
    BadValue,
}

impl ProblemKind {
    /// The name automation results use.
    pub fn name(self) -> &'static str {
        match self {
            ProblemKind::Package => "not a package",
            ProblemKind::MissingPart => "missing part",
            ProblemKind::UnlistedPart => "unlisted part",
            ProblemKind::DuplicatePart => "duplicate part",
            ProblemKind::UnreadablePart => "unreadable part",
            ProblemKind::MixedVersions => "mixed versions",
            ProblemKind::DuplicateId => "duplicate id",
            ProblemKind::EscapedId => "escaped id",
            ProblemKind::DanglingReference => "dangling reference",
            ProblemKind::OverrideWithoutCopy => "override without copy",
            ProblemKind::Cycle => "cycle",
            ProblemKind::IllegalCharacter => "illegal character",
            ProblemKind::BadValue => "bad value",
        }
    }
}

/// One fault of a package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// The part it is in; empty for the package as a whole.
    pub part: String,
    /// The element's name; empty when no single element is at fault.
    pub element: String,
    /// The `Self` of the element, or of the nearest element around it that has one.
    pub id: String,
    pub kind: ProblemKind,
    pub message: String,
}

/// What [`check`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    /// The problems, at most [`MAX_PROBLEMS`] of them.
    pub problems: Vec<Problem>,
    /// Problems found past that number.
    pub more: usize,
    /// XML parts read.
    pub parts: usize,
}

/// Attributes that hold the `Self` of one element: those our importer resolves or our writer (or
/// craft-idml's) fills with an id, and others that hold one in the files of other applications.
const REFERENCES: &[&str] = &[
    // Styles.
    "AppliedParagraphStyle",
    "AppliedCharacterStyle",
    "AppliedObjectStyle",
    "AppliedCellStyle",
    "AppliedTableStyle",
    "AppliedTOCStyle",
    "NextStyle",
    "TitleStyle",
    "FormatStyle",
    "SeparatorStyle",
    "HeaderRegionCellStyle",
    "BodyRegionCellStyle",
    "FooterRegionCellStyle",
    "LeftColumnRegionCellStyle",
    "RightColumnRegionCellStyle",
    "FootnoteTextStyle",
    "FootnoteMarkerStyle",
    "BulletsCharacterStyle",
    "NumberingCharacterStyle",
    "AppliedNumberingList",
    "AnchoredObjectStyle",
    "AnchoredParagraphStyle",
    "AppliedGraphicObjectStyle",
    "AppliedGridObjectStyle",
    "AppliedTextObjectStyle",
    "CrossReferenceStyle",
    "CrossReferenceTopicStyle",
    "EndnoteMarkerStyle",
    "EndnoteTextStyle",
    "EndnoteTitleStyle",
    "SectionHeadingStyle",
    "Level1Style",
    "Level2Style",
    "Level3Style",
    "Level4Style",
    // Swatches; the forms with a prefix are in REFERENCE_ENDINGS.
    "StopColor",
    "BaseColor",
    "SwatchItemRef",
    "SwatchColorGroupReference",
    "EffectColor",
    "HighlightColor",
    "ShadowColor",
    "ParagraphShadingColor",
    "ParagraphBorderColor",
    "RuleAboveColor",
    "RuleBelowColor",
    "UnderlineColor",
    "StrikeThruColor",
    "StrikeThroughColor",
    "RubyFill",
    "RubyStroke",
    // Stroke styles.
    "EndColumnLineStyle",
    "ParagraphBorderType",
    "RuleAboveType",
    "RuleBelowType",
    // Layout.
    "ActiveLayer",
    "ItemLayer",
    "ParentStory",
    "PreviousTextFrame",
    "NextTextFrame",
    "AppliedMaster",
    "PageStart",
    "PrimaryTextFrame",
    "AppliedAlternateLayout",
    "AppliedNamedGrid",
    "AppliedTrapPreset",
    // Links and markers.
    "DestinationPage",
    "SourcePageItem",
    "AppliedFormat",
    "AssociatedTextVariable",
    "ReferencedTopic",
    "MarkupTag",
];

/// Endings of the references written for each edge, rule or region (`TopEdgeStrokeColor`,
/// `StartRowFillColor`, `RuleAboveGapColor`), and their plain forms.
const REFERENCE_ENDINGS: &[&str] = &["FillColor", "StrokeColor", "GapColor", "StrokeType"];

/// Attributes that are references on these elements only; elsewhere the name holds a setting.
const REFERENCES_ON: &[(&str, &str)] = &[("Hyperlink", "Source"), ("Hyperlink", "Destination"), ("TOCStyleEntry", "PageNumberStyle")];

/// Attributes that hold several ids, separated by spaces.
const REFERENCE_LISTS: &[&str] = &[OVERRIDES, "StoryList"];

/// Pairs of ids: an item of the parent page, and the item that overrides it here.
const OVERRIDES: &str = "OverrideList";

/// Condition ids are names, which can hold spaces, so their list is split before each of these.
const CONDITION: &str = "Condition/";

/// What a [`Reference`] calls the copy in an override pair.
const OVERRIDE_COPY: &str = "OverrideList (copy)";

/// The attribute with a list of condition ids.
const CONDITIONS: &str = "AppliedConditions";

pub(crate) fn is_reference(element: &str, attr: &str) -> bool {
    REFERENCES.contains(&attr) || REFERENCE_ENDINGS.iter().any(|end| attr.ends_with(end)) || REFERENCES_ON.contains(&(element, attr))
}

/// Does `value` stand for something other than an element of the package: nothing (`n`), the
/// colour of the text, or a built-in (`$ID/…`), which every reader has?
fn names_no_element(value: &str) -> bool {
    matches!(value, "" | "n" | "Text Color") || value.starts_with("$ID/") || value.contains("/$ID/")
}

/// Checks the package `bytes`. Whatever the bytes are, it answers and does not fail: a file that
/// is no package has one problem saying so.
pub fn check(bytes: &[u8]) -> Checked {
    check_within(bytes, craft_idml::Limits::DEFAULT, MAX_KEPT)
}

pub(crate) fn check_within(bytes: &[u8], limits: craft_idml::Limits, max_kept: usize) -> Checked {
    let mut found = Checked::default();
    let zip_limits = craft_zip::Limits { max_entries: limits.max_entries as u64, max_total_bytes: limits.max_total_bytes };
    let mut zip = match craft_zip::Archive::open(bytes, zip_limits) {
        Ok(zip) => zip,
        Err(e) => {
            found.add(ProblemKind::Package, "", "", "", format!("the file can't be opened as a ZIP archive: {e}"));
            return found;
        }
    };
    if !craft_idml::is_idml(bytes) {
        found.add(ProblemKind::Package, "mimetype", "", "", "the package does not start with an uncompressed IDML `mimetype` file".into());
    }
    if zip.has_duplicate_names() {
        found.add(ProblemKind::DuplicatePart, "", "", "", "the archive holds two files of the same name".into());
    }

    // The designmap first: its ids are the ones the other parts refer to most.
    let mut names: Vec<String> = zip.names().filter(|n| n.to_ascii_lowercase().ends_with(".xml")).map(|n| n.into_owned()).collect();
    names.sort_by_key(|n| n != DESIGNMAP);
    if names.first().is_none_or(|n| n != DESIGNMAP) {
        found.add(ProblemKind::MissingPart, DESIGNMAP, "", "", "the package has no designmap.xml".into());
    }

    let mut scan = Scan { found, parts: names, max_kept, xml: limits.xml, ..Scan::default() };
    for part in 0..scan.parts.len() {
        let name = scan.parts[part].clone();
        match zip.read(&name, limits.max_part_bytes) {
            Ok(Some(data)) => scan.part(part, &data),
            Ok(None) => {}
            Err(e) => scan.unreadable(part, e.to_string()),
        }
    }
    scan.compare_part_lists();
    scan.resolve();
    scan.cycles();
    scan.found.parts = scan.parts.len();
    scan.found
}

const DESIGNMAP: &str = "designmap.xml";

impl Checked {
    fn add(&mut self, kind: ProblemKind, part: &str, element: &str, id: &str, message: String) {
        if self.problems.len() >= MAX_PROBLEMS {
            self.more += 1;
            return;
        }
        self.problems.push(Problem { part: shown(part), element: shown(element), id: shown(id), kind, message });
    }
}

/// `s` as a problem repeats it: a file chooses its names, so only so much of one.
fn shown(s: &str) -> String {
    match s.char_indices().nth(MAX_SHOWN) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s.to_string(),
    }
}

/// A reference no id read so far answers.
struct Reference {
    /// The place among the references, so problems come in the order of the file.
    order: usize,
    part: usize,
    element: String,
    id: String,
    attr: String,
    /// How many times the same id is referred to.
    count: usize,
}

/// Chains that must end: an element's id → the id it leads to.
#[derive(Default)]
struct Chains {
    based_on: BTreeMap<String, String>,
    next_frame: BTreeMap<String, String>,
}

#[derive(Default)]
struct Scan {
    found: Checked,
    /// The XML parts, the designmap first.
    parts: Vec<String>,
    xml: craft_xml::Limits,
    /// Every `Self`, and whether its repetition has been reported.
    ids: HashMap<String, bool>,
    references: HashMap<String, Reference>,
    chains: Chains,
    /// The parts the designmap includes, percent-decoded, and whether one was listed twice.
    listed: BTreeMap<String, usize>,
    /// The first DOM version, and whether another one has been reported.
    version: Option<(String, bool)>,
    /// The ids are not all known, so a reference that finds none proves nothing.
    incomplete: bool,
    kept: usize,
    max_kept: usize,
}

/// An element being read.
struct Open {
    name: String,
    /// Its `Self`, or that of the nearest element around it with one.
    id: Rc<str>,
    /// The text of a `<Properties>` child that holds a reference.
    reference: Option<String>,
    /// An illegal character has been reported in it.
    reported: bool,
}

impl Scan {
    fn add(&mut self, kind: ProblemKind, part: usize, element: &str, id: &str, message: String) {
        let name = self.parts.get(part).map_or("", String::as_str);
        self.found.add(kind, name, element, id, message);
    }

    fn unreadable(&mut self, part: usize, why: String) {
        // Parts of the container hold no ids.
        self.incomplete |= !self.in_container(part);
        self.add(ProblemKind::UnreadablePart, part, "", "", shown(&why));
    }

    fn in_container(&self, part: usize) -> bool {
        self.parts.get(part).is_some_and(|n| n.starts_with("META-INF/"))
    }

    fn part(&mut self, part: usize, data: &[u8]) {
        let text = craft_xml::to_utf8(data);
        let options = craft_xml::Options {
            strict: true,
            limits: self.xml,
            // A reference to a character XML does not allow (`&#1;`) is one of these too.
            unknown_entity: craft_xml::UnknownEntity::Error,
            ..craft_xml::Options::default()
        };
        let mut events = options.events(&text);
        let mut open: Vec<Open> = Vec::new();
        let mut rooted = false;
        loop {
            match events.next() {
                Ok(Some(event)) => {
                    rooted |= matches!(event, Event::Start { .. });
                    if !self.in_container(part) {
                        self.event(part, event, &mut open);
                    }
                }
                Ok(None) if !rooted => return self.unreadable(part, "it holds no XML element".into()),
                Ok(None) => return,
                Err(e) => return self.unreadable(part, e.to_string()),
            }
        }
    }

    fn event(&mut self, part: usize, event: Event, open: &mut Vec<Open>) {
        match event {
            Event::Start { name, attrs } => self.start(part, name, attrs, open),
            Event::End { .. } => {
                let Some(el) = open.pop() else { return };
                let Some(value) = el.reference else { return };
                if el.name == "BasedOn" {
                    self.chain(&el.id, value.trim(), |c| &mut c.based_on);
                }
                self.refer(part, &el.name, &el.id, &el.name, value.trim());
            }
            Event::Text(text) | Event::CData(text) => {
                let Some(el) = open.last_mut() else { return };
                if let Some(value) = &mut el.reference {
                    value.push_str(&text);
                }
                if !el.reported && text.chars().any(|c| !craft_xml::is_xml_char(c)) {
                    el.reported = true;
                    let (name, id) = (el.name.clone(), Rc::clone(&el.id));
                    self.add(ProblemKind::IllegalCharacter, part, &name, &id, "the text holds a character XML does not allow".into());
                }
            }
            Event::Pi { .. } | Event::Comment(_) => {}
        }
    }

    fn start(&mut self, part: usize, name: String, attrs: Vec<(String, String)>, open: &mut Vec<Open>) {
        let get = |key: &str| attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        if open.is_empty()
            && let Some(version) = get("DOMVersion")
        {
            self.dom_version(part, &name, version);
        }
        if part == 0 && open.len() == 1 && name.starts_with("idPkg:") && self.parts.first().is_some_and(|n| n == DESIGNMAP) {
            self.include(&name, get("src"));
        }
        let own = get("Self");
        let id: Rc<str> = own.map(Rc::from).or_else(|| open.last().map(|o| Rc::clone(&o.id))).unwrap_or_else(|| Rc::from(""));
        if let Some(own) = own {
            self.define(part, &name, own);
        }
        for (key, value) in &attrs {
            if REFERENCE_LISTS.contains(&key.as_str()) {
                // The second of each pair is the copy, in a list that has pairs.
                let pairs = key == OVERRIDES && value.split_whitespace().count() % 2 == 0;
                for (i, one) in value.split_whitespace().enumerate() {
                    self.refer(part, &name, &id, if pairs && i % 2 == 1 { OVERRIDE_COPY } else { key }, one);
                }
            } else if key == CONDITIONS {
                self.conditions(part, &name, &id, value);
            } else if is_reference(&name, key) {
                self.refer(part, &name, &id, key, value);
            }
        }
        if let (Some(own), Some(next)) = (own, get("NextTextFrame")) {
            self.chain(own, next, |c| &mut c.next_frame);
        }
        if let Some(message) = bad_value(&name, &get) {
            self.add(ProblemKind::BadValue, part, &name, &id, message);
        }
        let reported = attrs.iter().any(|(_, v)| v.chars().any(|c| !craft_xml::is_xml_char(c)));
        if reported {
            self.add(ProblemKind::IllegalCharacter, part, &name, &id, "an attribute holds a character XML does not allow".into());
        }
        // `<Properties><BasedOn type="object">` holds a reference; other types hold a value.
        let reference = (open.last().is_some_and(|o| o.name == "Properties") && get("type") == Some("object")).then(String::new);
        open.push(Open { name, id, reference, reported });
    }

    /// Counts `text` towards what is kept; false when there is no room for it.
    fn keep(&mut self, text: usize) -> bool {
        let cost = text.saturating_add(KEPT_ENTRY);
        if self.max_kept.saturating_sub(self.kept) < cost {
            if !self.incomplete {
                self.found.add(
                    ProblemKind::UnreadablePart,
                    "",
                    "",
                    "",
                    "the package has more ids and references than can be checked; not all of them were".into(),
                );
            }
            self.incomplete = true;
            return false;
        }
        self.kept += cost;
        true
    }

    fn dom_version(&mut self, part: usize, element: &str, version: &str) {
        match &mut self.version {
            None => self.version = Some((version.to_string(), false)),
            Some((first, reported)) if first != version && !*reported => {
                *reported = true;
                let message = format!("the part is for DOM version {}, others are for {}", shown(version), shown(first));
                self.add(ProblemKind::MixedVersions, part, element, "", message);
            }
            Some(_) => {}
        }
    }

    fn include(&mut self, element: &str, src: Option<&str>) {
        let Some(src) = src else {
            self.add(ProblemKind::MissingPart, 0, element, "", "the element names no part (`src`)".into());
            return;
        };
        let times = self.listed.entry(percent_decode(src)).or_insert(0);
        *times += 1;
        if *times == 2 {
            self.add(ProblemKind::DuplicatePart, 0, element, "", format!("{} is listed more than once", shown(src)));
        }
    }

    fn define(&mut self, part: usize, element: &str, id: &str) {
        if let Some(reported) = self.ids.get_mut(id) {
            // Tagged text has its element twice: in the structure, and in the story around the text.
            if !*reported && element != "XMLElement" {
                *reported = true;
                self.add(ProblemKind::DuplicateId, part, element, id, "another element has the same Self".into());
            }
            return;
        }
        if bad_escape(id) {
            self.add(ProblemKind::EscapedId, part, element, id, "the id holds a % that is not followed by two hexadecimal digits".into());
        }
        if self.keep(id.len()) {
            self.ids.insert(id.to_string(), false);
        }
    }

    fn refer(&mut self, part: usize, element: &str, id: &str, attr: &str, value: &str) {
        if names_no_element(value) || self.ids.contains_key(value) {
            return;
        }
        if let Some(r) = self.references.get_mut(value) {
            r.count += 1;
            return;
        }
        if self.keep(value.len()) {
            let order = self.references.len();
            let r = Reference { order, part, element: shown(element), id: shown(id), attr: shown(attr), count: 1 };
            self.references.insert(value.to_string(), r);
        }
    }

    fn conditions(&mut self, part: usize, element: &str, id: &str, value: &str) {
        let mut start = 0;
        for (at, _) in value.match_indices(CONDITION) {
            // Only where a word starts: a condition's name can hold the text too.
            if at > start && value[..at].ends_with(' ') {
                self.refer(part, element, id, CONDITIONS, value[start..at].trim());
                start = at;
            }
        }
        self.refer(part, element, id, CONDITIONS, value[start..].trim());
    }

    fn chain(&mut self, from: &str, to: &str, which: fn(&mut Chains) -> &mut BTreeMap<String, String>) {
        if !from.is_empty() && !names_no_element(to) && self.keep(from.len().saturating_add(to.len())) {
            which(&mut self.chains).entry(from.to_string()).or_insert_with(|| to.to_string());
        }
    }

    /// Compares the parts the designmap lists with those the package holds.
    fn compare_part_lists(&mut self) {
        if self.parts.first().is_none_or(|n| n != DESIGNMAP) {
            return;
        }
        let held: HashSet<String> = self.parts.iter().map(|n| percent_decode(n)).collect();
        let missing: Vec<String> = self.listed.keys().filter(|n| !held.contains(*n)).cloned().collect();
        for name in missing {
            self.found.add(ProblemKind::MissingPart, &name, "", "", "the part is listed in designmap.xml but missing from the package".into());
        }
        for (part, name) in self.parts.clone().iter().enumerate().skip(1) {
            if !self.in_container(part) && !self.listed.contains_key(&percent_decode(name)) {
                self.add(ProblemKind::UnlistedPart, part, "", "", "the part is in the package but not listed in designmap.xml".into());
            }
        }
    }

    /// Reports the references that name no element.
    fn resolve(&mut self) {
        if self.incomplete {
            return;
        }
        let mut open: Vec<(String, Reference)> =
            std::mem::take(&mut self.references).into_iter().filter(|(v, _)| !self.ids.contains_key(v)).collect();
        if open.is_empty() {
            return;
        }
        open.sort_unstable_by_key(|(_, r)| r.order);
        let decoded: HashSet<String> = self.ids.keys().map(|id| percent_decode(id)).collect();
        for (value, r) in open {
            let times = if r.count > 1 { format!(" ({} times)", r.count) } else { String::new() };
            // A condition's id can be escaped once more in the list.
            if r.attr == CONDITIONS && self.ids.contains_key(&percent_decode(&value)) {
                continue;
            }
            let (kind, why) = if r.attr == OVERRIDE_COPY {
                (ProblemKind::OverrideWithoutCopy, "names no element of the package")
            } else if decoded.contains(&percent_decode(&value)) {
                (ProblemKind::EscapedId, "is written with other escapes than the id it means")
            } else {
                (ProblemKind::DanglingReference, "names no element of the package")
            };
            self.add(kind, r.part, &r.element, &r.id, format!("{} {}{times}: it {why}", r.attr, shown(&value)));
        }
    }

    /// Reports each chain that leads back to its start, once.
    fn cycles(&mut self) {
        let chains = std::mem::take(&mut self.chains);
        for (edges, what) in [
            (&chains.based_on, "the style is based on itself, directly or through other styles"),
            (&chains.next_frame, "the text thread leads from this frame back to it"),
        ] {
            let mut done: HashSet<&str> = HashSet::new();
            for start in edges.keys() {
                let mut path: HashSet<&str> = HashSet::new();
                let mut at = start.as_str();
                while !done.contains(at) {
                    if !path.insert(at) {
                        self.found.add(ProblemKind::Cycle, "", "", at, what.into());
                        break;
                    }
                    match edges.get(at) {
                        Some(next) => at = next,
                        None => break,
                    }
                }
                done.extend(path);
            }
        }
    }
}

/// Does `id` hold a `%` that no two hexadecimal digits follow?
fn bad_escape(id: &str) -> bool {
    let b = id.as_bytes();
    let hex = |i: usize| b.get(i).is_some_and(u8::is_ascii_hexdigit);
    (0..b.len()).any(|i| b[i] == b'%' && !(hex(i + 1) && hex(i + 2)))
}

/// What is wrong with the colour, tint or transform `element` holds.
fn bad_value<'a>(element: &str, get: &impl Fn(&str) -> Option<&'a str>) -> Option<String> {
    if let Some(m) = get("ItemTransform")
        && matrix(m).is_none()
    {
        return Some("ItemTransform is not six numbers".into());
    }
    match element {
        "Color" => {
            let space = get("Space")?;
            let ranges: &[(f64, f64)] = match space {
                "CMYK" => &[(0.0, 100.0); 4],
                "RGB" => &[(0.0, 255.0); 3],
                "LAB" => &[(0.0, 100.0), (-128.0, 128.0), (-128.0, 128.0)],
                _ => return None,
            };
            let values = nums(get("ColorValue").unwrap_or_default());
            let within = values.len() == ranges.len() && values.iter().zip(ranges).all(|(v, (low, high))| (*low..=*high).contains(v));
            (!within).then(|| format!("ColorValue is not {} numbers in the range of {space}", ranges.len()))
        }
        "Tint" => {
            let tint = get("TintValue")?;
            let within = tint.trim().parse::<f64>().is_ok_and(|v| (0.0..=100.0).contains(&v));
            (!within).then(|| "TintValue is not a number from 0 to 100".into())
        }
        _ => None,
    }
}
