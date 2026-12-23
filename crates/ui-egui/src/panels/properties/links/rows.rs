//! What the Links panel lists, without its view: the rows built from the `links.list` values, sorted, and the lines
//! they make while some groups are open.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, OnceLock};

use craft_behavior::{DisplayOrder, ItemSource, SizeHint};
use craft_ui_widgets::contract::ColumnSort;
use designcraft_doc::{AssetId, ItemId, StoryId};
use serde_json::Value;

use super::LinkKey;
use super::columns::Column;
use super::eps::{self, Drawn};
use crate::i18n::tr;

mod content;
pub(crate) use content::PARTS;
pub(super) use content::groups as content_groups;

/// Below this effective resolution a graphic is flagged as low for print.
pub(super) const LOW_PPI: f64 = 150.0;

/// The state of a link, as the Status column shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum LinkStatus {
    Ok,
    /// Linked and up to date, with the whole file kept in the document (a small image).
    Kept,
    Modified,
    Missing,
    Embedded,
    Checking,
    TooLarge,
    /// Linked content whose parent isn't there.
    MissingParent,
    /// A linked story, up to date with its parent, whose text was edited here.
    TextEdited,
    /// A linked object, up to date with its parent, that was edited here.
    Edited,
}

impl LinkStatus {
    pub(super) fn of(row: &Value) -> Self {
        if row["contentLink"] == true {
            return content::status_of(row);
        }
        match row["status"].as_str() {
            Some("missing") => LinkStatus::Missing,
            Some("modified") => LinkStatus::Modified,
            Some("embedded") => LinkStatus::Embedded,
            Some("checking") => LinkStatus::Checking,
            Some("tooLarge") => LinkStatus::TooLarge,
            _ if row["autoEmbedded"] == true => LinkStatus::Kept,
            _ => LinkStatus::Ok,
        }
    }

    /// The status `links.list` reports for it.
    pub fn id(self) -> &'static str {
        match self {
            LinkStatus::Ok | LinkStatus::Kept | LinkStatus::TextEdited | LinkStatus::Edited => "ok",
            LinkStatus::Modified => "modified",
            LinkStatus::Missing | LinkStatus::MissingParent => "missing",
            LinkStatus::Embedded => "embedded",
            LinkStatus::Checking => "checking",
            LinkStatus::TooLarge => "tooLarge",
        }
    }

    /// The words of the state, in English.
    pub fn words(self) -> &'static str {
        match self {
            LinkStatus::Ok | LinkStatus::Kept => "Up to date",
            LinkStatus::Modified => "Modified",
            LinkStatus::Missing => "Missing",
            LinkStatus::Embedded => "Embedded",
            LinkStatus::Checking => "Checking…",
            LinkStatus::TooLarge => "Too large to check",
            LinkStatus::MissingParent => "Missing Parent",
            LinkStatus::TextEdited => "Text Modified",
            LinkStatus::Edited => "Edited Locally",
        }
    }

    /// The longer text of the icon's tooltip, in English.
    fn tip(self) -> &'static str {
        match self {
            LinkStatus::Kept => "Small image kept in the document; still linked to its file",
            LinkStatus::Modified => "Modified: the file changed after it was placed.",
            LinkStatus::Missing => "Missing: the file isn't at its path.",
            LinkStatus::Embedded => "Embedded: the document holds the graphic.",
            LinkStatus::TextEdited => "Text Modified: the text was edited here since it was last updated.",
            LinkStatus::Edited => "Edited Locally: the object was edited here since it was last updated.",
            LinkStatus::Ok | LinkStatus::Checking | LinkStatus::TooLarge | LinkStatus::MissingParent => self.words(),
        }
    }

    /// How urgent the state is: missing first, a link that is fine last.
    fn rank(self) -> f64 {
        match self {
            LinkStatus::Missing | LinkStatus::MissingParent => 0.0,
            LinkStatus::Modified => 1.0,
            LinkStatus::TooLarge => 2.0,
            LinkStatus::Checking => 3.0,
            LinkStatus::TextEdited | LinkStatus::Edited => 4.0,
            LinkStatus::Ok | LinkStatus::Kept => 5.0,
            LinkStatus::Embedded => 6.0,
        }
    }
}

/// A row of the panel: a graphic with its only placement, the group of a graphic placed more than once, one placement
/// in such a group, or a linked text file. A value the row has none of is an empty text or `None`.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub key: LinkKey,
    /// The graphic, for a placement too; `None` for a linked text file.
    pub asset: Option<AssetId>,
    /// The name shown: the object name of a placement, else the file name.
    pub name: String,
    pub file: String,
    pub path: String,
    /// The folder that tells the row from another one of the same name.
    folder: String,
    /// The status and the text of its tooltip; `None` for a placement in a group, whose group has it.
    pub status: Option<(LinkStatus, String)>,
    /// How an EPS is drawn; `None` for any other graphic, and for a placement in a group.
    pub drawn: Option<Drawn>,
    pub page: String,
    pub page_index: Option<usize>,
    pub layer: String,
    pub kind: String,
    pub color_space: String,
    actual_ppi: Option<(f64, f64)>,
    effective_ppi: Option<(f64, f64)>,
    bytes: Option<u64>,
    modified: Option<i64>,
    /// Where it shows: its placements in page order, or the frames of a linked text file.
    pub uses: Vec<ItemId>,
    /// What a screen reader reads: the name (with the type, for a row that is no file's), the status, the page, the number of placements and how an EPS is drawn.
    pub accessible: String,
    /// The placements of a group in page order, then the links the file itself holds.
    pub children: Vec<Row>,
}

/// What a header sorts a row by.
enum SortValue {
    /// A text, and what tells equal texts apart.
    Text(String, String),
    Number(f64),
}

impl SortValue {
    fn text(text: &str) -> Option<Self> {
        (!text.is_empty()).then(|| SortValue::Text(text.to_lowercase(), String::new()))
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (SortValue::Text(a, more), SortValue::Text(b, other_more)) => a.cmp(b).then_with(|| more.cmp(other_more)),
            (SortValue::Number(a), SortValue::Number(b)) => a.total_cmp(b),
            (SortValue::Text(..), SortValue::Number(_)) | (SortValue::Number(_), SortValue::Text(..)) => Ordering::Equal,
        }
    }
}

fn lower((x, y): (f64, f64)) -> f64 {
    x.min(y)
}

/// "144", or "144 × 72" when the two directions differ by more than 1.
pub(super) fn ppi_text((x, y): (f64, f64)) -> String {
    if (x - y).abs() > 1.0 { format!("{x:.0} × {y:.0}") } else { format!("{x:.0}") }
}

/// "980 B", "12 KB", "3.4 MB".
pub(super) fn size_text(bytes: u64) -> String {
    use craft_i18n::{FileSize, Format, SizeUnit, Words};
    const STYLE: FileSize = FileSize::DECIMAL.unit_decimals(SizeUnit::Kilo, 0).byte_symbol();
    static FORMAT: OnceLock<Format> = OnceLock::new();
    STYLE.text(bytes, FORMAT.get_or_init(|| Format::from_tag("en-US")), &Words::english())
}

/// `ms` since the epoch in local time, "2026-12-19 14:05".
pub(super) fn time_text(ms: i64) -> String {
    let at = craft_i18n::DateTime::from_unix(ms.div_euclid(1000), craft_i18n::TimeZone::Local);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", at.date.year, at.date.month, at.date.day, at.hour, at.minute)
}

impl Row {
    /// The text of `column`'s cell; the status in words.
    pub fn cell(&self, column: Column, lang: &str) -> String {
        match column {
            Column::Name => self.name.clone(),
            Column::Status => self.status.as_ref().map(|(status, _)| tr(lang, status.words()).to_owned()).unwrap_or_default(),
            Column::Page => self.page.clone(),
            Column::Layer => self.layer.clone(),
            Column::Type => self.kind.clone(),
            Column::ColorSpace => self.color_space.clone(),
            Column::ActualPpi => self.actual_ppi.map(ppi_text).unwrap_or_default(),
            Column::EffectivePpi => self.effective_ppi.map(ppi_text).unwrap_or_default(),
            Column::Size => self.bytes.map(size_text).unwrap_or_default(),
            Column::Modified => self.modified.map(time_text).unwrap_or_default(),
        }
    }

    /// Whether the effective resolution is low for print.
    pub fn low_resolution(&self) -> bool {
        self.effective_ppi.is_some_and(|ppi| lower(ppi) < LOW_PPI)
    }

    /// The number of placements of a group; 0 for any other row.
    pub fn placements(&self) -> usize {
        self.children.iter().filter(|child| matches!(child.key, LinkKey::Item(_))).count()
    }

    /// The text after the name: the folder that tells it apart and how an EPS is drawn. The number of placements is only
    /// in the accessible name: the page cell shows how many more there are.
    pub fn caption(&self) -> String {
        let folder = (!self.folder.is_empty()).then(|| format!("— {}", self.folder));
        folder.into_iter().chain(self.drawn_text()).collect::<Vec<_>>().join(", ")
    }

    fn placements_text(&self, lang: &str) -> Option<String> {
        Some(self.placements()).filter(|n| *n > 0).map(|n| tr(lang, "{n} placements").replace("{n}", &n.to_string()))
    }

    fn drawn_text(&self) -> Option<String> {
        self.drawn.as_ref().map(|drawn| drawn.text.clone())
    }

    /// The row's tooltip: the file name when another name shows, the path and how an EPS is drawn.
    pub fn tip(&self) -> String {
        let file = (self.name != self.file).then_some(self.file.as_str());
        let path = (!self.path.is_empty()).then_some(self.path.as_str());
        file.into_iter().chain(path).chain(self.drawn.as_ref().map(|drawn| drawn.text.as_str())).collect::<Vec<_>>().join("\n")
    }

    /// The name for a screen reader, once the folder is known; also of the rows in it.
    fn describe(&mut self, lang: &str) {
        let name = if self.folder.is_empty() { self.name.clone() } else { format!("{} — {}", self.name, self.folder) };
        let kind = (!self.key.names_file()).then(|| self.kind.clone());
        let status = Some(self.cell(Column::Status, lang)).filter(|words| !words.is_empty());
        let page = match self.page_index {
            Some(_) => Some(tr(lang, "page {page}").replace("{page}", &self.page)),
            None => Some(self.page.clone()).filter(|page| !page.is_empty()),
        };
        let parts = std::iter::once(name).chain(kind).chain(status).chain(page).chain(self.placements_text(lang)).chain(self.drawn_text());
        self.accessible = parts.collect::<Vec<_>>().join(", ");
        for child in &mut self.children {
            child.describe(lang);
        }
    }

    fn sort_value(&self, column: Column) -> Option<SortValue> {
        match column {
            // Rows of the same name are told apart by their folders.
            Column::Name => Some(SortValue::Text(self.name.to_lowercase(), self.path.clone())),
            Column::Status => self.status.as_ref().map(|(status, _)| SortValue::Number(status.rank())),
            Column::Page => self.page_index.map(|page| SortValue::Number(page as f64)),
            Column::Layer => SortValue::text(&self.layer),
            Column::Type => SortValue::text(&self.kind),
            Column::ColorSpace => SortValue::text(&self.color_space),
            Column::ActualPpi => self.actual_ppi.map(|ppi| SortValue::Number(lower(ppi))),
            Column::EffectivePpi => self.effective_ppi.map(|ppi| SortValue::Number(lower(ppi))),
            Column::Size => self.bytes.map(|bytes| SortValue::Number(bytes as f64)),
            Column::Modified => self.modified.map(|ms| SortValue::Number(ms as f64)),
        }
    }
}

/// One entry of a `links.list` row's `uses`.
pub(super) struct Use {
    /// `None` for the picture of a table cell, which is no object.
    pub(super) id: Option<ItemId>,
    pub(super) name: String,
    pub(super) page: String,
    page_index: Option<usize>,
    layer: String,
    pub(super) ppi: Option<(f64, f64)>,
    /// How large it shows along the image's own axes; 1 is its natural size.
    pub(super) scale: Option<(f64, f64)>,
    pub(super) anchored: bool,
}

pub(super) fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

/// The two numbers of `[x, y]`.
pub(super) fn pair(value: &Value) -> Option<(f64, f64)> {
    match value.as_array().map(Vec::as_slice) {
        Some([x, y]) => x.as_f64().zip(y.as_f64()),
        _ => None,
    }
}

impl Use {
    fn of(value: &Value, lang: &str) -> Self {
        let anchored = value["anchored"] == true;
        let pasteboard = value["pasteboard"] == true;
        let page = match (value["parent"].as_str(), value["page"].as_str()) {
            (Some(parent), _) => parent.to_owned(),
            (None, Some(page)) if !pasteboard => page.to_owned(),
            _ if anchored && value["page"].is_null() => tr(lang, "Overset").to_owned(),
            _ => tr(lang, "PB").to_owned(),
        };
        let layer = match value["anchoredIn"].as_str() {
            Some(words) if anchored && !words.trim().is_empty() => tr(lang, "Anchored in {text}").replace("{text}", words.trim()),
            _ if anchored => tr(lang, "Anchored").to_owned(),
            _ => text(&value["layer"]),
        };
        let ppi = value["ppi"].as_f64().map(|x| (x, value["ppiY"].as_f64().unwrap_or(x)));
        Use {
            id: value["id"].as_u64().map(ItemId),
            name: text(&value["name"]),
            page,
            // The page beside a graphic on the pasteboard isn't its own: it sorts with those on no page.
            page_index: value["pageIndex"].as_u64().filter(|_| !pasteboard).and_then(|page| usize::try_from(page).ok()),
            layer,
            ppi,
            scale: pair(&value["scale"]),
            anchored,
        }
    }
}

/// The key of the row a `links.list` value makes; `None` for a value that names neither a graphic nor a story.
fn key_of(value: &Value) -> Option<LinkKey> {
    if let Some(key) = content::key_of(value) {
        return Some(key);
    }
    let graphic = value["asset"].as_u64().map(|id| LinkKey::Asset(AssetId(id)));
    graphic.or_else(|| value["story"].as_u64().map(|id| LinkKey::Story(StoryId(id))))
}

/// Whether `value` is what the row `key` is made from.
pub(super) fn is_row(value: &Value, key: LinkKey) -> bool {
    key_of(value) == Some(key)
}

/// The links the file of a `links.list` value holds.
fn nested_links(value: &Value) -> &[Value] {
    value["children"].as_array().map(Vec::as_slice).unwrap_or_default()
}

/// Where something stands in a tree: its position among the roots, then in each level under them.
type Path = Vec<usize>;

/// The path of every keyed node under `roots`. A key met more than once, a file listed again inside another one, stands
/// for the least deep node: the graphic the document places itself.
fn paths<'t, T, K: Eq + Hash>(roots: &'t [T], key: impl Fn(&T) -> Option<K>, children: impl Fn(&'t T) -> &'t [T]) -> HashMap<K, Path> {
    let mut found = HashMap::new();
    let mut level: Vec<(Path, &'t T)> = roots.iter().enumerate().map(|(at, node)| (vec![at], node)).collect();
    while !level.is_empty() {
        let mut next = Vec::new();
        for (path, node) in level {
            for (at, child) in children(node).iter().enumerate() {
                let mut below = path.clone();
                below.push(at);
                next.push((below, child));
            }
            if let Some(key) = key(node) {
                found.entry(key).or_insert(path);
            }
        }
        level = next;
    }
    found
}

/// The node at `path` under `roots`.
fn at_path<'t, T>(roots: &'t [T], path: &[usize], children: impl Fn(&'t T) -> &'t [T]) -> Option<&'t T> {
    let (first, rest) = path.split_first()?;
    rest.iter().try_fold(roots.get(*first)?, |node, at| children(node).get(*at))
}

/// The uses of a `links.list` value in page order; what is on no page comes last.
pub(super) fn uses_of(value: &Value, lang: &str) -> Vec<Use> {
    let mut uses: Vec<Use> = value["uses"].as_array().into_iter().flatten().map(|used| Use::of(used, lang)).collect();
    uses.sort_by_key(|used| used.page_index.unwrap_or(usize::MAX));
    uses
}

/// "3", or "1 (+2)" with the uses after the first.
fn page_of(uses: &[Use]) -> String {
    match uses {
        [] => String::new(),
        [only] => only.page.clone(),
        [first, more @ ..] => format!("{} (+{})", first.page, more.len()),
    }
}

/// The row of a `links.list` value; `None` for a value that names neither a graphic nor a story.
fn row_of(value: &Value, lang: &str) -> Option<Row> {
    let key = key_of(value)?;
    if !key.names_file() {
        return Some(content::row(value, key, lang));
    }
    let asset = match key {
        LinkKey::Asset(asset) => Some(asset),
        _ => None,
    };
    let uses = uses_of(value, lang);
    let file = text(&value["name"]);
    let status = LinkStatus::of(value);
    // Why the path isn't followed explains a missing link. An embedded graphic may keep such a path and follows no file.
    let refused = value["refused"].as_str().filter(|_| status == LinkStatus::Missing);
    let tip = refused.map_or_else(|| tr(lang, status.tip()).to_owned(), str::to_owned);
    // The picture of a table cell is a use but no object: it has no row of its own.
    let group = asset.is_some() && uses.iter().filter(|used| used.id.is_some()).count() > 1;
    let first = uses.first();
    let object = uses.iter().find(|used| used.id.is_some());
    let name = object.filter(|_| !group).map(|used| used.name.as_str()).filter(|name| !name.is_empty()).unwrap_or(&file).to_owned();
    // A group stands on a layer only when all its placements do.
    let layer = first.filter(|first| uses.iter().all(|used| used.layer == first.layer)).map(|used| used.layer.clone()).unwrap_or_default();
    let mut row = Row {
        key,
        asset,
        name,
        path: text(&value["path"]),
        folder: String::new(),
        status: Some((status, tip)),
        drawn: eps::drawn(value, lang),
        page: page_of(&uses),
        page_index: first.and_then(|used| used.page_index),
        layer,
        kind: text(&value["type"]),
        color_space: text(&value["colorSpace"]),
        actual_ppi: pair(&value["actualPpi"]),
        effective_ppi: uses.iter().filter_map(|used| used.ppi).min_by(|a, b| lower(*a).total_cmp(&lower(*b))),
        bytes: value["bytes"].as_u64(),
        modified: value["modifiedAt"].as_i64(),
        uses: uses.iter().filter_map(|used| used.id).collect(),
        accessible: String::new(),
        children: Vec::new(),
        file,
    };
    if group {
        row.children = uses.into_iter().filter_map(|used| placement(&row, used)).collect();
    }
    row.children.extend(nested_links(value).iter().filter_map(|nested| row_of(nested, lang)));
    Some(row)
}

/// The row of one placement in the group of graphic `row`. What belongs to the file stands on the group's row.
fn placement(row: &Row, used: Use) -> Option<Row> {
    let id = used.id?;
    Some(Row {
        key: LinkKey::Item(id),
        asset: row.asset,
        name: if used.name.is_empty() { row.file.clone() } else { used.name },
        file: row.file.clone(),
        path: row.path.clone(),
        folder: String::new(),
        status: None,
        drawn: None,
        page: used.page,
        page_index: used.page_index,
        layer: used.layer,
        kind: String::new(),
        color_space: String::new(),
        actual_ppi: row.actual_ppi,
        effective_ppi: used.ppi,
        bytes: None,
        modified: None,
        uses: vec![id],
        accessible: String::new(),
        children: Vec::new(),
    })
}

/// The last `depth` folders of `path`, "studio-a" or "job/studio-a"; empty for a file name alone.
fn folders(path: &str, depth: usize) -> String {
    let mut parts: Vec<&str> = path.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    parts.pop();
    let from = parts.len().saturating_sub(depth);
    parts.get(from..).unwrap_or_default().join("/")
}

/// Gives the rows that share a name the folders that tell their files apart: the fewest that tell apart as many as whole
/// paths do, since one file can be listed more than once (two pages of a PDF).
fn tell_apart(rows: &mut [Row]) {
    let mut named: HashMap<String, Vec<usize>> = HashMap::new();
    for (at, row) in rows.iter().enumerate() {
        named.entry(row.name.clone()).or_default().push(at);
    }
    for same in named.into_values().filter(|same| same.len() > 1) {
        let paths: Vec<String> = same.iter().filter_map(|at| rows.get(*at)).map(|row| row.path.clone()).collect();
        let deepest = paths.iter().map(|path| path.split(['/', '\\']).count()).max().unwrap_or(1);
        let told_apart = |depth: usize| paths.iter().map(|path| folders(path, depth)).collect::<HashSet<String>>().len();
        let most = told_apart(deepest);
        let depth = (1..=deepest).find(|depth| told_apart(*depth) == most).unwrap_or(1);
        for (at, path) in same.into_iter().zip(&paths) {
            if let Some(row) = rows.get_mut(at) {
                row.folder = folders(path, depth);
            }
        }
    }
}

/// Sorts `rows` by `sort`. A row without a value for the column comes last in both directions, and equal rows keep the
/// document's order; the rows inside a group stay as they are.
fn sort_rows(rows: &mut Vec<Row>, sort: &ColumnSort) {
    let Some(column) = Column::of(&sort.key) else { return };
    let mut valued: Vec<(Option<SortValue>, Row)> = rows.drain(..).map(|row| (row.sort_value(column), row)).collect();
    valued.sort_by(|(a, _), (b, _)| match (a, b) {
        (Some(a), Some(b)) if sort.descending => b.compare(a),
        (Some(a), Some(b)) => a.compare(b),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    });
    rows.extend(valued.into_iter().map(|(_, row)| row));
}

/// A number that differs when what any of `rows` shows, or their order, does: what the list measures its columns by.
fn content_stamp(rows: &[Row], lang: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    for row in rows {
        row.key.hash(&mut hasher);
        // The icon tells states apart that share their words.
        row.status.hash(&mut hasher);
        row.low_resolution().hash(&mut hasher);
        (&row.accessible, row.caption(), row.tip()).hash(&mut hasher);
        Column::ALL.map(|column| row.cell(column, lang)).hash(&mut hasher);
        // Nested, so a row that moves into a group or out of it counts.
        content_stamp(&row.children, lang).hash(&mut hasher);
    }
    hasher.finish()
}

/// The panel's rows in display order, groups with what is in them.
#[derive(Clone, Debug, Default)]
pub(crate) struct Model {
    /// What the rows were made from.
    values: Arc<Vec<Value>>,
    sort: Option<ColumnSort>,
    lang: String,
    pub rows: Vec<Row>,
    /// Where each row is in `rows`.
    row_paths: HashMap<LinkKey, Path>,
    /// Where the value of each graphic and linked text file is in `values`.
    value_paths: HashMap<LinkKey, Path>,
    stamp: u64,
    /// The row of each placement and of each frame of a linked text file, and the group it is in.
    places: HashMap<ItemId, (LinkKey, Option<AssetId>)>,
    /// The row of each linked object, of each frame of a linked story and of the group of each placed page.
    content: HashMap<ItemId, LinkKey>,
}

impl Model {
    /// The rows of the `links.list` values `values`, sorted by `sort` (the document's order without one).
    pub fn new(values: &Arc<Vec<Value>>, sort: Option<&ColumnSort>, lang: &str) -> Self {
        let mut rows: Vec<Row> = values.iter().filter_map(|value| row_of(value, lang)).collect();
        tell_apart(&mut rows);
        for row in &mut rows {
            row.describe(lang);
        }
        if let Some(sort) = sort {
            sort_rows(&mut rows, sort);
        }
        let (mut places, mut content) = (HashMap::new(), HashMap::new());
        for row in &rows {
            let group = match row.key {
                LinkKey::Asset(asset) if row.placements() > 0 => Some(asset),
                _ => None,
            };
            for item in &row.uses {
                if row.key.names_file() {
                    places.insert(*item, (group.map_or(row.key, |_| LinkKey::Item(*item)), group));
                } else {
                    content.insert(*item, row.key);
                }
            }
        }
        Model {
            row_paths: paths(&rows, |row| Some(row.key), |row| row.children.as_slice()),
            value_paths: paths(values.as_slice(), key_of, nested_links),
            stamp: content_stamp(&rows, lang),
            values: Arc::clone(values),
            sort: sort.cloned(),
            lang: lang.to_owned(),
            rows,
            places,
            content,
        }
    }

    /// Whether [`Self::new`] would give the same model. The values are the same only as the same allocation, which this
    /// model keeps: an edit, an undo and another document each come with values of their own.
    pub fn made_from(&self, values: &Arc<Vec<Value>>, sort: Option<&ColumnSort>, lang: &str) -> bool {
        Arc::ptr_eq(&self.values, values) && self.sort.as_ref() == sort && self.lang == lang
    }

    /// The document's links, as `links.list` gives them.
    pub fn values(&self) -> &[Value] {
        &self.values
    }

    /// The `links.list` value the row `key` is made from: a placement's is its graphic's.
    pub fn value(&self, key: LinkKey) -> Option<&Value> {
        let link = match key {
            LinkKey::Item(_) => LinkKey::Asset(self.find(key)?.asset?),
            // The uses of a file listed in a page are those in that page.
            LinkKey::PageAsset(page, _) | LinkKey::PageStory(page, _) => {
                return nested_links(self.value(LinkKey::Page(page))?)
                    .iter()
                    .find(|value| key_of(value).map(|link| content::in_page(link, page)) == Some(key));
            }
            _ => key,
        };
        at_path(self.values(), self.value_paths.get(&link)?, nested_links)
    }

    /// Whether a row has the key `key`, in an open group or a closed one.
    pub fn knows(&self, key: LinkKey) -> bool {
        self.row_paths.contains_key(&key)
    }

    /// The row showing item `item`: a placed graphic, or a frame of a linked text file.
    pub fn row_showing(&self, item: ItemId) -> Option<LinkKey> {
        self.places.get(&item).map(|(key, _)| *key)
    }

    /// The row of the linked object, linked story or placed page that item `item` shows.
    pub fn content_showing(&self, item: ItemId) -> Option<LinkKey> {
        self.content.get(&item).copied()
    }

    /// The group the row `key` is in.
    pub fn group_of(&self, key: LinkKey) -> Option<AssetId> {
        match key {
            LinkKey::Item(item) => self.places.get(&item).and_then(|(_, group)| *group),
            _ => None,
        }
    }

    /// The row that stands for `key`: its own, or the graphic's when the last other placement of its group has gone.
    pub fn current(&self, key: LinkKey) -> Option<LinkKey> {
        match key {
            _ if self.knows(key) => Some(key),
            LinkKey::Item(item) => self.row_showing(item),
            _ => None,
        }
    }

    /// Every row's key from top to bottom, as with all groups open.
    pub fn in_order(&self) -> Vec<LinkKey> {
        let mut keys = Vec::new();
        let mut left: Vec<&Row> = self.rows.iter().rev().collect();
        while let Some(row) = left.pop() {
            keys.push(row.key);
            left.extend(row.children.iter().rev());
        }
        keys
    }

    /// The rows before and after the row `key` in `lines`, the list as it is shown. A row in a closed group stands right
    /// after the row that holds it.
    pub fn beside(&self, lines: &Lines<'_>, key: LinkKey) -> [Option<LinkKey>; 2] {
        let key_at = |at: usize| lines.get(at).map(|line| line.row.key);
        if let Some(at) = lines.index_of(&key) {
            return [at.checked_sub(1).and_then(key_at), key_at(at + 1)];
        }
        let all = self.in_order();
        let Some(at) = all.iter().position(|other| *other == key) else { return [None, None] };
        let shown = |key: &&LinkKey| lines.index_of(key).is_some();
        [all[..at].iter().rev().find(shown).copied(), all[at + 1..].iter().find(shown).copied()]
    }

    pub fn find(&self, key: LinkKey) -> Option<&Row> {
        at_path(&self.rows, self.row_paths.get(&key)?, |row| row.children.as_slice())
    }

    fn count(&self, status: LinkStatus) -> usize {
        self.rows.iter().filter(|row| row.status.as_ref().is_some_and(|(held, _)| *held == status)).count()
    }

    /// Whether a link's status is still being looked up.
    pub fn checking(&self) -> bool {
        self.count(LinkStatus::Checking) > 0
    }

    /// The line under the list: "3 links, 1 modified, 1 missing", without the parts that are zero.
    pub fn summary(&self, lang: &str) -> String {
        let part = |one: &'static str, many: &'static str, n: usize| match n {
            0 => None,
            1 => Some(tr(lang, one).replace("{n}", "1")),
            n => Some(tr(lang, many).replace("{n}", &n.to_string())),
        };
        let parts = [
            part("{n} link", "{n} links", self.rows.len()),
            part("{n} modified", "{n} modified", self.count(LinkStatus::Modified)),
            part("{n} missing", "{n} missing", self.count(LinkStatus::Missing) + self.count(LinkStatus::MissingParent)),
        ];
        let parts: Vec<String> = parts.into_iter().flatten().collect();
        if parts.is_empty() { tr(lang, "No placed graphics.").to_owned() } else { parts.join(", ") }
    }

    /// The lines shown while the groups `open` are open, each `height` points high.
    pub fn lines(&self, open: &HashSet<LinkKey>, height: f32) -> Lines<'_> {
        let mut lines = Lines { lines: Vec::new(), index: HashMap::new(), height, revision: 0 };
        lines.push(&self.rows, 0, open);
        let mut hasher = DefaultHasher::new();
        (self.stamp, height.to_bits()).hash(&mut hasher);
        for line in &lines.lines {
            (line.row.key, line.depth, line.open).hash(&mut hasher);
        }
        lines.revision = hasher.finish();
        lines
    }
}

/// A line of the list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line<'m> {
    pub row: &'m Row,
    pub depth: usize,
    pub open: bool,
}

/// What the columns are measured from beside the rows. The widths the user gave them aren't in it: a column is measured
/// at its content's width whatever width it was given, and dragging an edge would measure every row in each pass.
#[derive(Hash)]
pub(crate) struct Setup<'a> {
    /// A thumbnail stands before each name.
    pub thumbnails: bool,
    /// The columns shown, in order: only they are measured.
    pub columns: Vec<&'static str>,
    /// The column sorted by, whose header holds a mark, and whether it is descending.
    pub sort: Option<(&'static str, bool)>,
    /// The language of the headers.
    pub lang: &'a str,
}

/// The lines of the list in display order.
#[derive(Clone, Debug)]
pub(crate) struct Lines<'m> {
    lines: Vec<Line<'m>>,
    index: HashMap<LinkKey, usize>,
    height: f32,
    revision: u64,
}

impl<'m> Lines<'m> {
    fn push(&mut self, rows: &'m [Row], depth: usize, open: &HashSet<LinkKey>) {
        for row in rows {
            // The list tells its rows apart by key: a file listed again inside another one shows where it is met first.
            if self.index.contains_key(&row.key) {
                continue;
            }
            let shown = !row.children.is_empty() && open.contains(&row.key);
            self.index.insert(row.key, self.lines.len());
            self.lines.push(Line { row, depth, open: shown });
            if shown {
                self.push(&row.children, depth + 1, open);
            }
        }
    }

    /// The lines as the list shows them, from `setup`.
    pub fn shown_in(mut self, setup: &Setup<'_>) -> Self {
        let mut hasher = DefaultHasher::new();
        (self.revision, setup).hash(&mut hasher);
        self.revision = hasher.finish();
        self
    }

    pub fn get(&self, at: usize) -> Option<&Line<'m>> {
        self.lines.get(at)
    }
}

impl DisplayOrder<LinkKey> for Lines<'_> {
    fn len(&self) -> usize {
        self.lines.len()
    }

    fn key(&self, at: usize) -> LinkKey {
        // The list asks only for positions below `len`; id 0 is no graphic's.
        self.lines.get(at).map_or(LinkKey::Asset(AssetId(0)), |line| line.row.key)
    }

    fn index_of(&self, key: &LinkKey) -> Option<usize> {
        self.index.get(key).copied()
    }

    fn depth(&self, at: usize) -> usize {
        self.lines.get(at).map_or(0, |line| line.depth)
    }

    fn has_children(&self, at: usize) -> bool {
        self.lines.get(at).is_some_and(|line| !line.row.children.is_empty())
    }

    fn open(&self, at: usize) -> bool {
        self.lines.get(at).is_some_and(|line| line.open)
    }

    fn text(&self, at: usize) -> Option<Cow<'_, str>> {
        self.lines.get(at).map(|line| Cow::Borrowed(line.row.name.as_str()))
    }

    /// Everything the rows and headers are measured from: the list keeps its columns' widths while this stays.
    fn revision(&self) -> Option<u64> {
        Some(self.revision)
    }
}

impl ItemSource<LinkKey> for Lines<'_> {
    fn size_hint(&self, _at: usize) -> SizeHint {
        SizeHint::Height(self.height)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::panels::properties::links::columns::next_sort;

    fn asset(id: u64) -> LinkKey {
        LinkKey::Asset(AssetId(id))
    }

    fn keys(lines: &Lines<'_>) -> Vec<LinkKey> {
        (0..lines.len()).map(|at| lines.key(at)).collect()
    }

    /// One graphic placed three times (on page 3 first in the document's order), two files of one name in different
    /// folders, one file that holds links of its own, and a linked text file.
    fn values() -> Vec<Value> {
        vec![
            json!({"asset": 1, "name": "a.png", "path": "/job/a.png", "status": "modified", "type": "PNG", "actualPpi": [300, 300], "uses": [
                {"id": 11, "name": "", "page": "3", "pageIndex": 2, "layer": "Art", "ppi": 144.0, "ppiY": 72.0},
                {"id": 12, "name": "Logo", "page": "1", "pageIndex": 0, "layer": "Art", "ppi": 300.0},
                {"id": 13, "page": null, "pageIndex": null, "anchored": true, "anchoredIn": "Once upon", "ppi": 200.0}]}),
            json!({"asset": 2, "name": "photo.png", "path": "/job/studio-a/photo.png", "status": "ok", "bytes": 12_000,
                "uses": [{"id": 21, "name": "", "page": "2", "pageIndex": 1, "ppi": 150.0}]}),
            json!({"asset": 3, "name": "photo.png", "path": "C:\\job\\studio-b\\photo.png", "status": "missing",
                "uses": [{"id": 31, "page": "4", "pageIndex": 3}]}),
            json!({"asset": 4, "name": "spread.pdf", "path": null, "status": "embedded", "bytes": 980,
                "uses": [{"id": 41, "name": "Cover", "page": "2", "pageIndex": 1}],
                "children": [{"asset": 5, "name": "inside.png", "status": "missing", "uses": []}]}),
            json!({"story": 6, "name": "text.txt", "path": "/job/text.txt", "status": "ok", "type": "Text", "uses": [{"id": 61, "page": "2", "pageIndex": 1}]}),
            json!({"name": "neither a graphic nor a story"}),
        ]
    }

    #[test]
    fn placements_group_under_their_graphic_and_same_named_files_say_their_folder() {
        let model = Model::new(&Arc::new(values()), None, "");
        let closed = model.lines(&HashSet::new(), 34.0);
        assert_eq!(keys(&closed), [asset(1), asset(2), asset(3), asset(4), LinkKey::Story(StoryId(6))]);
        assert!(closed.has_children(0) && !closed.open(0) && !closed.has_children(1));

        let open = HashSet::from([asset(1), asset(4)]);
        let lines = model.lines(&open, 34.0);
        let item = |id| LinkKey::Item(ItemId(id));
        // The placements in page order, the one in overset text last; the file's own link under it.
        let shown = [asset(1), item(12), item(11), item(13), asset(2), asset(3), asset(4), asset(5), LinkKey::Story(StoryId(6))];
        assert_eq!(keys(&lines), shown);
        assert!([1, 2, 3, 7].into_iter().all(|at| lines.depth(at) == 1));
        assert!(shown.iter().enumerate().all(|(at, key)| lines.index_of(key) == Some(at)));

        let row = |key| model.find(key).unwrap();
        let group = row(asset(1));
        assert_eq!((group.name.as_str(), group.placements()), ("a.png", 3));
        assert_eq!(group.cell(Column::Page, ""), "1 (+2)");
        assert_eq!(group.cell(Column::EffectivePpi, ""), "144 × 72", "the lowest of its placements");
        assert!(group.low_resolution() && !row(item(12)).low_resolution());
        assert!(group.accessible.starts_with("a.png, Modified, page 1 (+2)"));
        assert_eq!((row(item(12)).name.as_str(), row(item(11)).name.as_str()), ("Logo", "a.png"));
        assert!(row(item(12)).status.is_none() && row(item(12)).tip().contains("a.png"));
        assert_eq!(row(item(13)).page, "Overset");
        assert!(row(item(13)).layer.contains("Once upon"));

        assert!(row(asset(2)).caption().contains("studio-a") && row(asset(3)).caption().contains("studio-b"));
        assert!(row(asset(3)).accessible.contains("Missing"));
        assert_eq!(row(asset(3)).tip(), row(asset(3)).path, "the file name shows already");
        assert_eq!(row(asset(4)).name, "Cover");
        assert_eq!((row(asset(2)).cell(Column::Size, ""), row(asset(4)).cell(Column::Size, "")), ("12 KB".into(), "980 B".into()));
        assert_eq!(model.summary(""), "5 links, 1 modified, 1 missing");
        assert_eq!(Model::default().summary(""), "No placed graphics.");

        assert_eq!((model.row_showing(ItemId(12)), model.group_of(item(12))), (Some(item(12)), Some(AssetId(1))));
        assert_eq!(model.row_showing(ItemId(21)), Some(asset(2)));
        assert_eq!(model.current(item(21)), Some(asset(2)), "a placement left alone is its graphic's row");
    }

    /// The picture of a table cell is a use without an object.
    #[test]
    fn a_picture_in_a_table_cell_counts_on_its_graphics_row_and_gets_no_row() {
        let cell = |page: u64| json!({"id": null, "page": page.to_string(), "pageIndex": page - 1, "ppi": 72.0});
        let placed = |id: u64, page: u64| json!({"id": id, "page": page.to_string(), "pageIndex": page - 1, "ppi": 300.0});
        let model = Model::new(
            &Arc::new(vec![
                json!({"asset": 1, "name": "one.png", "status": "ok", "uses": [placed(11, 3), cell(1)]}),
                json!({"asset": 2, "name": "two.png", "status": "ok", "uses": [placed(21, 4), cell(2), placed(22, 1)]}),
            ]),
            None,
            "",
        );
        let row = |id: u64| model.find(asset(id)).unwrap();
        assert!(row(1).children.is_empty(), "one object is no group");
        assert_eq!((row(1).page.as_str(), row(1).page_index), ("1 (+1)", Some(0)), "the cell's page is the first");
        assert!(row(1).low_resolution());
        assert_eq!(row(2).children.iter().map(|child| child.key).collect::<Vec<_>>(), [LinkKey::Item(ItemId(22)), LinkKey::Item(ItemId(21))]);
        assert_eq!(row(2).page, "1 (+2)");
    }

    /// The list keeps its columns' widths while the revision stays, so whatever changes a row must change it, and an edit
    /// that changes none must not.
    #[test]
    fn the_lines_have_another_revision_when_what_they_show_changes_and_only_then() {
        const SHOWN: [&str; 2] = ["name", "status"];
        let revision =
            |values: Vec<Value>, sort: Option<&ColumnSort>, open: &[u64], height: f32, thumbnails: bool, columns: &[&'static str], lang: &str| {
                let open: HashSet<LinkKey> = open.iter().copied().map(asset).collect();
                let sort_mark = sort.and_then(|sort| Some((Column::of(&sort.key)?.id(), sort.descending)));
                let setup = Setup { thumbnails, columns: columns.to_vec(), sort: sort_mark, lang };
                Model::new(&Arc::new(values), sort, lang).lines(&open, height).shown_in(&setup).revision()
            };
        let edited = |at: usize, key: &str, value: Value| {
            let mut values = values();
            values[at][key] = value;
            values
        };
        let listed = |values: Vec<Value>| revision(values, None, &[], 34.0, true, &SHOWN, "");
        let sorted = |values: Vec<Value>, sort: Option<ColumnSort>| revision(values, sort.as_ref(), &[], 34.0, true, &SHOWN, "");
        let mut layer = values();
        layer[0]["uses"][1]["layer"] = json!("Photos");
        let by_name = Some(next_sort(None, &Column::Name.key()));
        let seen = [
            listed(values()),
            listed(edited(1, "status", json!("modified"))),
            // Both say "Up to date": only one has an icon.
            listed(edited(1, "autoEmbedded", json!(true))),
            listed(edited(1, "colorSpace", json!("CMYK"))),
            listed(layer),
            sorted(values(), by_name.clone()),
            revision(values(), None, &[1], 34.0, true, &SHOWN, ""),
            revision(values(), None, &[4], 34.0, true, &SHOWN, ""),
            revision(values(), None, &[], 34.0, true, &SHOWN, "ru"),
            revision(values(), None, &[], 22.0, true, &SHOWN, ""),
            revision(values(), None, &[], 34.0, false, &SHOWN, ""),
            revision(values(), None, &[], 34.0, true, &["name", "status", "layer"], ""),
            revision(values(), None, &[], 34.0, true, &["status", "name"], ""),
        ];
        assert_eq!(seen.iter().collect::<HashSet<_>>().len(), seen.len(), "{seen:?}");
        assert_eq!(listed(values()), seen[0], "the same links listed again");
        // Only Link Info shows it.
        assert_eq!(listed(edited(1, "createdAt", json!(1))), seen[0]);

        // One link has one order: only the header's mark tells the sorts apart.
        let one = || values().into_iter().take(1).collect::<Vec<Value>>();
        let marks = [None, by_name.clone(), Some(next_sort(by_name.as_ref(), &Column::Name.key()))].map(|sort| sorted(one(), sort));
        assert_eq!(marks.iter().collect::<HashSet<_>>().len(), marks.len(), "{marks:?}");
    }

    #[test]
    fn every_header_sorts_up_then_down_and_rows_without_a_value_stay_last_both_ways() {
        let value = |id: u64, name: &str, status: &str, more: Value| {
            let mut row = json!({"asset": id, "name": name, "path": format!("/{name}"), "status": status});
            row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            row
        };
        let used =
            |page: u64, layer: &str, ppi: f64| json!([{"id": 100 + page, "page": page.to_string(), "pageIndex": page, "layer": layer, "ppi": ppi}]);
        let values = Arc::new(vec![
            value(
                1,
                "b.png",
                "ok",
                json!({"type": "PNG", "colorSpace": "RGB", "actualPpi": [72, 72], "bytes": 500, "modifiedAt": 5_000, "uses": used(2, "Text", 300.0)}),
            ),
            value(2, "D.pdf", "missing", json!({"uses": [{"id": 200, "page": null, "pageIndex": null}]})),
            value(
                3,
                "a.jpg",
                "modified",
                json!({"type": "JPEG", "colorSpace": "CMYK", "actualPpi": [300, 300], "bytes": 9_000, "modifiedAt": 9_000, "uses": used(10, "Art", 72.0)}),
            ),
            value(
                4,
                "c.png",
                "ok",
                json!({"type": "PNG", "colorSpace": "RGB", "actualPpi": [72, 72], "bytes": 500, "modifiedAt": 5_000, "uses": used(2, "Text", 300.0)}),
            ),
        ]);
        let order = |sort: Option<&ColumnSort>| keys(&Model::new(&values, sort, "").lines(&HashSet::new(), 22.0));
        let ids = |ids: [u64; 4]| ids.map(asset).to_vec();
        assert_eq!(order(None), ids([1, 2, 3, 4]), "the document's order until a header is pressed");
        for column in Column::ALL {
            // Rows 1 and 4 are equal in every column but the name and keep the document's order; row 2 has only a name
            // and a status.
            let (ascending, descending) = match column {
                Column::Name => ([3, 1, 4, 2], [2, 4, 1, 3]),
                Column::Status => ([2, 3, 1, 4], [1, 4, 3, 2]),
                Column::Page | Column::ActualPpi | Column::Size | Column::Modified => ([1, 4, 3, 2], [3, 1, 4, 2]),
                Column::Layer | Column::Type | Column::ColorSpace | Column::EffectivePpi => ([3, 1, 4, 2], [1, 4, 3, 2]),
            };
            let once = next_sort(None, &column.key());
            assert_eq!(order(Some(&once)), ids(ascending), "{column:?}, first press");
            let twice = next_sort(Some(&once), &column.key());
            assert_eq!(order(Some(&twice)), ids(descending), "{column:?}, second press");
            let thrice = next_sort(Some(&twice), &column.key());
            assert_eq!(order(Some(&thrice)), ids(ascending), "{column:?}, third press");
        }
    }
}
