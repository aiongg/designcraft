//! What is in the open libraries: lists, in any order and with any filter, thumbnails and sizes.

use std::cmp::Reverse;
use std::ops::RangeInclusive;

use designcraft_doc::time::iso_days;
use serde_json::{Value, json};

use super::super::{bad, bool_or, str_param};
use super::content::{add_thumb, source};
use super::store::{ItemKind, Library, LibraryItem, chosen, picked, picked_one};
use crate::{Result, Session};

const LIST: &str = "library.list";
const DAY_MS: i64 = 86_400_000;

/// An order to list items in. None of them changes the library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LibrarySort {
    /// The order of the file.
    #[default]
    Custom,
    Name,
    Newest,
    Oldest,
    Type,
}

impl LibrarySort {
    pub const ALL: [LibrarySort; 5] = [LibrarySort::Custom, LibrarySort::Name, LibrarySort::Newest, LibrarySort::Oldest, LibrarySort::Type];

    pub fn key(self) -> &'static str {
        match self {
            LibrarySort::Custom => "custom",
            LibrarySort::Name => "name",
            LibrarySort::Newest => "newest",
            LibrarySort::Oldest => "oldest",
            LibrarySort::Type => "type",
        }
    }

    pub fn from_key(key: &str) -> Option<LibrarySort> {
        LibrarySort::ALL.into_iter().find(|sort| sort.key() == key)
    }
}

/// A part of a name as the order of names compares it: digits by their value, letters without their case.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    /// The digits without leading zeros, their count first.
    Number(usize, String),
    Letter(char),
}

fn name_key(name: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut rest = name.trim_start();
    while let Some(first) = rest.chars().next() {
        let digits = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
        let (head, tail) = rest.split_at(if digits > 0 { digits } else { first.len_utf8() });
        if digits > 0 {
            let number = head.trim_start_matches('0');
            parts.push(Part::Number(number.len(), number.to_string()));
        } else {
            parts.extend(first.to_lowercase().map(Part::Letter));
        }
        rest = tail;
    }
    parts
}

/// Sorts `shown`, places in `items`. Items that are equal stay in the order of the file, and those without a date come
/// after the others.
fn sort_places(shown: &mut [usize], items: &[LibraryItem], sort: LibrarySort) {
    let name = |at: usize| items.get(at).map(|item| name_key(&item.name));
    let created = |at: usize| items.get(at).and_then(|item| item.created);
    let kind = |at: usize| items.get(at).map(|item| item.kind);
    match sort {
        LibrarySort::Custom => {}
        LibrarySort::Name => shown.sort_by_cached_key(|at| name(*at)),
        LibrarySort::Newest => shown.sort_by_key(|at| (created(*at).is_none(), Reverse(created(*at)))),
        LibrarySort::Oldest => shown.sort_by_key(|at| (created(*at).is_none(), created(*at))),
        LibrarySort::Type => shown.sort_by_cached_key(|at| (kind(*at), name(*at))),
    }
}

/// What a row of a filter looks at.
#[derive(Clone, Debug, PartialEq)]
enum Test {
    /// Text the name has, in lower case.
    Name(String),
    Description(String),
    Type(ItemKind),
    /// Days since 1970 in the user's time.
    Created(RangeInclusive<i64>),
}

/// A search in a library ("Show Library Subset").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LibraryFilter {
    /// One matching row is enough.
    any: bool,
    /// Each with whether it keeps what it finds or the rest.
    rows: Vec<(bool, Test)>,
    /// Minutes the user's time is ahead of UTC.
    ahead: i64,
}

impl LibraryFilter {
    /// The filter `value`, `{mode?, rows, utcOffset?}`; the error says in English what is wrong with it.
    pub fn read(value: &Value) -> std::result::Result<LibraryFilter, String> {
        let any = match value.get("mode").filter(|v| !v.is_null()).map(Value::as_str) {
            None | Some(Some("all")) => false,
            Some(Some("any")) => true,
            Some(_) => return Err("`mode` must be all or any".into()),
        };
        let ahead = match value.get("utcOffset").filter(|v| !v.is_null()) {
            None => 0,
            Some(ahead) => ahead.as_i64().filter(|m| (-24 * 60..=24 * 60).contains(m)).ok_or("`utcOffset` must be minutes, at most a day")?,
        };
        let rows = value.get("rows").and_then(Value::as_array).ok_or("`rows` must be a list of {category, include?, value}")?;
        let rows = rows.iter().map(row).filter_map(std::result::Result::transpose).collect::<std::result::Result<_, _>>()?;
        Ok(LibraryFilter { any, rows, ahead })
    }

    pub fn matches(&self, item: &LibraryItem) -> bool {
        let mut rows = self.rows.iter().map(|(include, test)| self.finds(test, item) == *include);
        if self.any && !self.rows.is_empty() { rows.any(|hit| hit) } else { rows.all(|hit| hit) }
    }

    fn finds(&self, test: &Test, item: &LibraryItem) -> bool {
        match test {
            Test::Name(text) => item.name.to_lowercase().contains(text),
            Test::Description(text) => item.description.to_lowercase().contains(text),
            Test::Type(kind) => item.kind == *kind,
            Test::Created(days) => {
                item.created.is_some_and(|created| days.contains(&created.saturating_add(self.ahead * 60_000).div_euclid(DAY_MS)))
            }
        }
    }
}

/// The row `value`; `None` for a search for no text, which finds everything.
fn row(value: &Value) -> std::result::Result<Option<(bool, Test)>, String> {
    let include = match value.get("include").filter(|v| !v.is_null()) {
        None => true,
        Some(include) => include.as_bool().ok_or("`include` must be true or false")?,
    };
    let text = value.get("value").and_then(Value::as_str).ok_or("`value` must be text")?;
    let test = match value.get("category").and_then(Value::as_str) {
        Some("name" | "description") if text.is_empty() => return Ok(None),
        Some("name") => Test::Name(text.to_lowercase()),
        Some("description") => Test::Description(text.to_lowercase()),
        Some("type") => Test::Type(ItemKind::from_key(text).ok_or("a type is geometry, image, text, grouped, page or mixed")?),
        Some("created") => Test::Created(days(text)?),
        _ => return Err("`category` must be name, created, type or description".into()),
    };
    Ok(Some((include, test)))
}

/// The days `text` names: `YYYY-MM-DD`, or two of them with `to` between.
fn days(text: &str) -> std::result::Result<RangeInclusive<i64>, String> {
    let (from, to) = text.split_once(" to ").unwrap_or((text, text));
    match (iso_days(from.trim()), iso_days(to.trim())) {
        (Some(from), Some(to)) if from <= to => Ok(from..=to),
        (Some(_), Some(_)) => Err("the first date must not be after the second".into()),
        _ => Err("a date is written YYYY-MM-DD, a range YYYY-MM-DD to YYYY-MM-DD".into()),
    }
}

impl Library {
    /// Where the items that match all of `filters` are in [`Library::items`], in the order `sort` gives.
    pub fn shown(&self, filters: &[LibraryFilter], sort: LibrarySort) -> Vec<usize> {
        let items = self.items.iter().enumerate();
        let mut shown: Vec<usize> = items.filter(|(_, item)| filters.iter().all(|filter| filter.matches(item))).map(|(at, _)| at).collect();
        sort_places(&mut shown, &self.items, sort);
        shown
    }
}

fn row_of(at: usize, item: &LibraryItem, thumbs: bool) -> Value {
    let mut row = json!({
        "index": at,
        "id": item.id,
        "name": item.name,
        "description": item.description,
        "type": item.kind.key(),
        "created": item.created,
        "modified": item.modified,
        "objects": item.objects,
        "xml": item.xml,
        "bytes": item.snippet.len() / 4 * 3,
    });
    if let Some(problem) = &item.problem {
        row["problem"] = json!(problem);
    }
    if thumbs && let Some(thumb) = &item.thumb {
        row["thumb"] = json!(&**thumb);
    }
    row
}

pub(super) fn list(s: &mut Session, p: &Value) -> Result<Value> {
    let library = chosen(s, p, "library", LIST)?;
    let sort = match p.get("sort").filter(|v| !v.is_null()) {
        None => LibrarySort::Custom,
        Some(_) => str_param(p, "sort")
            .and_then(LibrarySort::from_key)
            .ok_or_else(|| bad(LIST, "`sort` must be custom, name, newest, oldest or type"))?,
    };
    let filters = match p.get("filter").filter(|v| !v.is_null()) {
        None => Vec::new(),
        Some(Value::Array(filters)) => filters.iter().map(LibraryFilter::read).collect::<std::result::Result<_, _>>().map_err(|e| bad(LIST, e))?,
        Some(filter) => vec![LibraryFilter::read(filter).map_err(|e| bad(LIST, e))?],
    };
    let thumbs = bool_or(p, "thumbs", false);
    let shown = library.shown(&filters, sort);
    Ok(shown.into_iter().filter_map(|at| library.items.get(at).map(|item| row_of(at, item, thumbs))).collect())
}

pub(super) fn libraries(s: &mut Session, _: &Value) -> Result<Value> {
    let front = s.libraries.front().map(|library| library.handle);
    let rows = s.libraries.iter().map(|library| {
        json!({
            "library": library.handle,
            "name": library.name(),
            "path": library.path,
            "id": library.id,
            "items": library.items.len(),
            "readOnly": library.read_only,
            "unsaved": library.unsaved,
            "active": front == Some(library.handle),
            "revision": library.revision,
        })
    });
    Ok(rows.collect())
}

/// `library.thumbnail`: the picture of an item, drawn now when it has none yet.
pub(super) fn thumbnail(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.thumbnail";
    let library = chosen(s, p, "library", ID)?;
    let (handle, at) = (library.handle, picked_one(library, p, ID)?);
    let item = s.libraries.get_mut(handle).and_then(|library| library.items.get_mut(at));
    let item = item.ok_or_else(|| bad(ID, format!("no item {at}")))?;
    add_thumb(item);
    Ok(json!({"png": item.thumb.as_deref()}))
}

/// `library.bounds`: what the named items cover together, each where it was when it was added.
pub(super) fn bounds(s: &mut Session, p: &Value) -> Result<Value> {
    const ID: &str = "library.bounds";
    let library = chosen(s, p, "library", ID)?;
    let items = picked(library, p, ID)?.into_iter().filter_map(|at| library.items.get(at));
    let boxes = items.map(|item| source(item, ID).map(|source| source.bounds())).collect::<Result<Vec<_>>>()?;
    let all = super::place::union(boxes.into_iter()).ok_or_else(|| bad(ID, "no items"))?;
    Ok(json!({"x": all.x0, "y": all.y0, "width": all.width(), "height": all.height()}))
}
