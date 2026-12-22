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
/// Parts that can't be read before the others are left alone.
const MAX_UNREADABLE: usize = 100;
/// Bytes of ids and unresolved references kept while the parts are read.
const MAX_KEPT: usize = 512 << 20;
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
/// craft-idml's) fills with an id, and others that were seen to hold one in sample files of other
/// applications.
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
const REFERENCE_LISTS: &[&str] = &["OverrideList", "StoryList"];

/// What the id of a condition starts with.
const CONDITION: &str = "Condition/";

/// The attribute with a list of condition ids.
const CONDITIONS: &str = "AppliedConditions";

pub(crate) fn is_reference(element: &str, attr: &str) -> bool {
    REFERENCES.contains(&attr) || REFERENCE_ENDINGS.iter().any(|end| attr.ends_with(end)) || REFERENCES_ON.contains(&(element, attr))
}

/// The ids in the value of an `AppliedConditions`. They are separated by a space, and a condition's
/// id is its name, which can hold spaces too: the list is split before each word that starts an id.
/// A name that holds such a word unescaped can't be told from two ids ([`condition_list`]).
pub(crate) fn condition_ids(value: &str) -> impl Iterator<Item = &str> {
    let starts = value.match_indices(CONDITION).map(|(at, _)| at).filter(move |&at| at > 0 && value[..at].ends_with(char::is_whitespace));
    let ends = starts.clone().chain([value.len()]);
    std::iter::once(0).chain(starts).zip(ends).map(move |(start, end)| {
        let id = &value[start..end];
        // The separator is no part of the id before it; further spaces are.
        if end == value.len() { id } else { id.strip_suffix(char::is_whitespace).unwrap_or(id) }
    })
}

/// The value of an `AppliedConditions` for the conditions `names`. An id with a word in it that would
/// start another id is escaped once more, which keeps it whole for [`condition_ids`].
pub(crate) fn condition_list<'n>(names: impl Iterator<Item = &'n String>) -> String {
    let ids = names.map(|name| {
        let id = format!("{CONDITION}{}", craft_idml::value::escape_id(name));
        if condition_ids(&id).count() == 1 {
            return id;
        }
        let mut out = String::new();
        for c in id.chars() {
            if c == '%' || c.is_whitespace() {
                c.encode_utf8(&mut [0; 4]).bytes().for_each(|byte| out.push_str(&format!("%{byte:02x}")));
            } else {
                out.push(c);
            }
        }
        out
    });
    ids.collect::<Vec<_>>().join(" ")
}

/// What `known` has for `id`, one of [`condition_ids`]: as it is written, without the spaces around
/// it, or with its escapes read once, since the list can hold an id escaped once more.
pub(crate) fn condition_of<T>(id: &str, known: impl Fn(&str) -> Option<T>) -> Option<T> {
    known(id).or_else(|| known(id.trim())).or_else(|| known(&percent_decode(id.trim())))
}

/// Does `value` stand for something other than an element of the package: nothing (`n`), the
/// colour of the text, a name alone (`$ID/…`), or a built-in that every reader has? Other ids with
/// `$ID/` in them are ids like any other.
fn names_no_element(value: &str) -> bool {
    use crate::names;
    if matches!(value, "" | "n" | "Text Color") || value.starts_with("$ID/") {
        return true;
    }
    let Some((kind, name)) = value.split_once('/').filter(|(_, name)| name.starts_with("$ID/")) else { return false };
    let built_in = match kind {
        "ParagraphStyle" => names::PARA_BUILTINS,
        "CharacterStyle" => names::CHAR_BUILTINS,
        "ObjectStyle" => names::OBJECT_BUILTINS,
        "CellStyle" => names::CELL_BUILTINS,
        "TableStyle" => names::TABLE_BUILTINS,
        "StrokeStyle" => return name.strip_prefix("$ID/").is_some_and(|name| crate::export::STROKE_STYLES.contains(&name)),
        "TOCStyle" => return name == "$ID/DefaultTOCStyleName",
        "NumberingList" => return name == "$ID/[Default]",
        _ => return false,
    };
    built_in.iter().any(|(_, known)| *known == name)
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
    // One stream can stand for many parts then, each read in full.
    if zip.has_overlapping_files().unwrap_or(false) {
        found.add(ProblemKind::Package, "", "", "", "files of the archive share their data; it was not read".into());
        return found;
    }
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
    let mut failed = 0;
    for part in 0..scan.parts.len() {
        let name = scan.parts[part].clone();
        match zip.read(&name, limits.max_part_bytes) {
            Ok(Some(data)) => scan.part(part, &data),
            Ok(None) => {}
            Err(e) => {
                // The archive charges only what it read to the end; this may have been read almost as far.
                let read = zip.declared_size(&name).filter(|size| *size <= limits.max_part_bytes).unwrap_or(0);
                let budget = zip.budget_mut();
                let _ = budget.charge(read.min(budget.remaining()));
                scan.unreadable(part, e.to_string());
                failed += 1;
                if failed >= MAX_UNREADABLE && part + 1 < scan.parts.len() {
                    scan.incomplete = true;
                    let left = scan.parts.len() - part - 1;
                    scan.found.add(ProblemKind::UnreadablePart, "", "", "", format!("too many parts can't be read; {left} were not tried"));
                    break;
                }
            }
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

/// Where references are: an attribute, or a property. The ids in it share one.
struct Place {
    part: usize,
    element: String,
    id: String,
    attr: String,
}

/// A [`Place`] being read, which is kept once a reference in it is.
struct Here<'a> {
    part: usize,
    element: &'a str,
    id: &'a str,
    attr: &'a str,
    kept: Option<Rc<Place>>,
}

impl<'a> Here<'a> {
    fn new(part: usize, element: &'a str, id: &'a str, attr: &'a str) -> Here<'a> {
        Here { part, element, id, attr, kept: None }
    }
}

/// A reference no id read so far answers.
struct Reference {
    /// The place among the references, so problems come in the order of the file.
    order: usize,
    place: Rc<Place>,
    /// How many times the same id is referred to.
    count: usize,
}

/// What an allocation takes besides what it holds.
const ALLOCATION: usize = 32;

/// What one entry of a hash table takes, besides text it points to. A table that has just doubled
/// has 16 places for 7 entries, and while it does, the 8 old ones are there too.
const fn entry<T>() -> usize {
    size_of::<T>() * 7 / 2 + ALLOCATION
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
    /// The designmap was read to its end, and every part it includes is in `listed`.
    all_listed: bool,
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
                Ok(None) => {
                    // An include there was no room for has made the scan incomplete.
                    self.all_listed |= part == 0 && !self.incomplete;
                    return;
                }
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
                self.refer(&mut Here::new(part, &el.name, &el.id, &el.name), value.trim());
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
            let mut here = Here::new(part, &name, &id, key);
            if REFERENCE_LISTS.contains(&key.as_str()) {
                value.split_whitespace().for_each(|one| self.refer(&mut here, one));
            } else if key == CONDITIONS {
                condition_ids(value).filter(|one| !one.trim().is_empty()).for_each(|one| self.refer(&mut here, one));
            } else if is_reference(&name, key) {
                self.refer(&mut here, value);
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
        // `<Properties><BasedOn type="object">` holds a reference; other types hold a value. So does
        // a field of a list's records, as those of the nested, GREP and line styles.
        let in_properties = open.last().is_some_and(|o| matches!(o.name.as_str(), "Properties" | "ListItem"));
        let reference = (in_properties && get("type") == Some("object")).then(String::new);
        open.push(Open { name, id, reference, reported });
    }

    /// Counts `cost` bytes towards what is kept; false when there is no room for them.
    fn keep(&mut self, cost: usize) -> bool {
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
        let src_decoded = percent_decode(src);
        if !self.listed.contains_key(&src_decoded) && !self.keep(entry::<(String, usize)>().saturating_add(src_decoded.len())) {
            return;
        }
        let times = self.listed.entry(src_decoded).or_insert(0);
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
        if self.keep(entry::<(String, bool)>().saturating_add(id.len())) {
            self.ids.insert(id.to_string(), false);
        }
    }

    fn refer(&mut self, here: &mut Here, value: &str) {
        if names_no_element(value) || self.ids.contains_key(value) {
            return;
        }
        if let Some(r) = self.references.get_mut(value) {
            r.count += 1;
            return;
        }
        if !self.keep(entry::<(String, Reference)>().saturating_add(value.len())) {
            return;
        }
        if here.kept.is_none() {
            let place = Place { part: here.part, element: shown(here.element), id: shown(here.id), attr: shown(here.attr) };
            let text = place.element.len() + place.id.len() + place.attr.len();
            if !self.keep(size_of::<Place>() + 4 * ALLOCATION + text) {
                return;
            }
            here.kept = Some(Rc::new(place));
        }
        if let Some(place) = &here.kept {
            let r = Reference { order: self.references.len(), place: Rc::clone(place), count: 1 };
            self.references.insert(value.to_string(), r);
        }
    }

    fn chain(&mut self, from: &str, to: &str, which: fn(&mut Chains) -> &mut BTreeMap<String, String>) {
        // The walk over the chains keeps two sets of them.
        const COST: usize = entry::<(String, String)>() + 2 * entry::<&str>();
        if !from.is_empty() && !names_no_element(to) && self.keep(COST.saturating_add(from.len()).saturating_add(to.len())) {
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
        // What a designmap that breaks off would have listed after that isn't known.
        if !self.all_listed {
            return;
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
        let mut references = std::mem::take(&mut self.references);
        references.retain(|value, r| {
            !self.ids.contains_key(value)
                && !(r.place.attr == CONDITIONS && condition_of(value, |id| self.ids.contains_key(id).then_some(())).is_some())
        });
        // Only the first ones are listed; the ids are not copied to look at the rest.
        let mut first: BTreeMap<usize, (&String, &Reference)> = BTreeMap::new();
        for (value, r) in &references {
            first.insert(r.order, (value, r));
            if first.len() > MAX_PROBLEMS {
                first.pop_last();
            }
        }
        let mut decoded: HashMap<String, bool> = first.values().map(|(value, _)| (percent_decode(value), false)).collect();
        if !decoded.is_empty() {
            for id in self.ids.keys() {
                if let Some(found) = decoded.get_mut(&percent_decode(id)) {
                    *found = true;
                }
            }
        }
        for (value, r) in first.values() {
            let times = if r.count > 1 { format!(" ({} times)", r.count) } else { String::new() };
            let (kind, why) = if decoded.get(&percent_decode(value)) == Some(&true) {
                (ProblemKind::EscapedId, "is written with other escapes than the id it means")
            } else {
                (ProblemKind::DanglingReference, "names no element of the package")
            };
            let place = &r.place;
            self.add(kind, place.part, &place.element, &place.id, format!("{} {}{times}: it {why}", place.attr, shown(value)));
        }
        self.found.more += references.len() - first.len();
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
