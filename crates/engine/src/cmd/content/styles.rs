//! The styles of linked and collected content on their way into a document: this document's own
//! rules first (Custom Style Mapping), then by name with Map Styles, or as the source has them
//! without it. What a conflict of names does is `style.load`'s to decide ([`load_styles`]).
//!
//! Text looks its paragraph and character styles up, but objects, tables and cells hold what their styles
//! gave them. Content whose style is another one here takes this one's values ([`in_styles_of`]).

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use designcraft_doc::{Document, ItemId, RenamedStyle, StoryId, StyleKind, StyleMapping, Styles};
use serde_json::{Map, Value, json};

use crate::Result;
use crate::cmd::layout::UsedStyles;
use crate::cmd::load_styles::{Asked, Conflict, Conflicts, load_styles, no_style};
use crate::cmd::style::{follow_object_style, refs};
use crate::cmd::table::{Follow, follow_styles};

/// How the styles of one source come in.
pub(super) struct StyleRules {
    /// Map Styles: a style this document has by name stays as it is here.
    pub by_name: bool,
    /// The rules of Custom Style Mapping for the source.
    pub custom: Vec<StyleMapping>,
    /// The names styles of the source came in under before, without Map Styles.
    pub renamed: Vec<RenamedStyle>,
}

/// Content whose styles are in the document it goes to.
pub(super) struct Brought {
    /// The source, its content in the document's styles: their names and what they set.
    pub src: Document,
    /// The names styles came in under, for the next update.
    pub renamed: Vec<RenamedStyle>,
    /// `{mapped, added, renamed}`, each by kind.
    pub report: Value,
    pub warnings: Vec<String>,
}

/// One style of a kind that content names, and the name it takes.
type Retarget = (StyleKind, String, String);

/// Brings the styles that the objects `ids` of `src` use into `dst`. `same` says that both are one
/// document, where only custom rules have something to do.
pub(super) fn bring(dst: &mut Document, src: &Document, ids: &[ItemId], rules: &StyleRules, same: bool) -> Result<Brought> {
    let mut out = Brought { src: src.clone(), renamed: Vec::new(), report: Value::Null, warnings: Vec::new() };
    let (mut mapped, mut added, mut renamed): (Vec<Retarget>, BTreeMap<&str, Vec<String>>, Vec<Retarget>) = Default::default();
    let mut rest: Vec<(StyleKind, String)> = Vec::new();
    // The style each one of the source ends up as.
    let mut names: Vec<Retarget> = Vec::new();
    for (kind, name) in used(src, ids) {
        match custom(dst, &rules.custom, kind, &name) {
            Custom::To(to) => mapped.push((kind, name, to)),
            Custom::Gone(to) => {
                let note = format!("style {to} no longer exists; the rule was skipped");
                if !out.warnings.contains(&note) {
                    out.warnings.push(note);
                }
                rest.push((kind, name));
            }
            Custom::No => rest.push((kind, name)),
        }
    }
    retarget(&mut out.src, &mapped);
    if !same {
        let before = if rules.by_name { Vec::new() } else { remembered(dst, &mut out.src, &rules.renamed) };
        let now =
            |kind: StyleKind, name: &str| before.iter().find(|r| r.kind == kind && r.from == name).map_or_else(|| name.to_string(), |r| r.to.clone());
        let mut asked = Asked::none();
        for kind in StyleKind::ALL {
            let names: Vec<String> = rest.iter().filter(|(k, _)| *k == kind).map(|(_, n)| now(kind, n)).collect();
            mapped.extend(names.iter().filter(|n| rules.by_name && dst.styles.has(kind, n)).map(|n| (kind, n.clone(), n.clone())));
            asked = asked.with(kind, Some(names));
        }
        let conflicts = if rules.by_name { Conflicts::all(Conflict::UseExisting) } else { Conflicts::all(Conflict::AutoRename).with_dependencies() };
        let loaded = load_styles(dst, &out.src, &asked, &conflicts)?;
        for kind in StyleKind::ALL {
            let Some(of_kind) = loaded.get(kind.id()) else { continue };
            let names = of_kind.get("added").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            added.entry(kind.id()).or_default().extend(names.map(str::to_string));
            for (from, to) in of_kind.get("renamed").and_then(Value::as_object).into_iter().flatten() {
                renamed.extend(to.as_str().map(|to| (kind, from.clone(), to.to_string())));
            }
        }
        out.warnings.extend(loaded.get("warnings").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string));
        for (kind, from) in &rest {
            let asked = now(*kind, from);
            let to = renamed.iter().find(|(k, n, _)| k == kind && *n == asked).map_or(asked, |(_, _, to)| to.clone());
            names.push((*kind, from.clone(), to));
        }
        out.renamed = names_kept(before, &renamed);
    } else if rules.by_name {
        // Collected before a style was edited, say.
        names.extend(rest.into_iter().map(|(kind, name)| (kind, name.clone(), name)));
    }
    names.extend(mapped.iter().filter(|(_, from, to)| from != to).cloned());
    out.src = in_styles_of(dst, src, &names);
    let by_kind = |list: &[Retarget]| {
        let mut kinds: Map<String, Value> = Map::new();
        for (kind, from, to) in list {
            kinds.entry(kind.id()).or_insert_with(|| json!({}))[from.as_str()] = json!(to);
        }
        kinds
    };
    added.retain(|_, names| !names.is_empty());
    out.report = json!({"mapped": by_kind(&mapped), "added": added, "renamed": by_kind(&renamed)});
    Ok(out)
}

/// `src` with its content in the styles of `dst`: each style of `names` is the one of its new name there, for text by its
/// name, for objects, tables and cells in what they hold too, as when a style is edited. Their own formatting stays: an
/// attribute with another value than their style gave it, and a paragraph style that no object or cell style set.
fn in_styles_of(dst: &Document, src: &Document, names: &[Retarget]) -> Document {
    let names: Vec<&Retarget> = names.iter().filter(|(kind, _, to)| dst.styles.has(*kind, to)).collect();
    let mut d = src.clone();
    if names.is_empty() || (same_definitions(&src.styles, &dst.styles) && names.iter().all(|(_, from, to)| from == to)) {
        return d;
    }
    part_hidden_swatches(&mut d, dst);
    // Two styles can end up as one, and a new name can be the old name of another, so meanwhile each has a name of its
    // own. No style is named with a control character.
    let between = |i: usize| format!("\u{1}{i}");
    for (i, (kind, from, _)) in names.iter().enumerate() {
        refs::walk(&mut d, *kind, from, &mut |_, r| *r = Some(between(i)));
        copy_style(d.styles_mut(), *kind, from, between(i));
    }
    let before = Arc::clone(&d.styles);
    let mut after = (*dst.styles).clone();
    // What isn't in `dst`, which nothing here needs to follow.
    keep_missing(&mut after, &src.styles);
    let lasting = after.clone();
    for (i, (kind, _, to)) in names.iter().enumerate() {
        copy_style(&mut after, *kind, to, between(i));
    }
    set_definitions(d.styles_mut(), after);
    follow_styles(&mut d, &before, Follow { keep_own_paragraphs: true, ..Follow::default() });
    for i in names.iter().enumerate().filter(|(_, (kind, ..))| *kind == StyleKind::Object).map(|(i, _)| i) {
        let Some((old, mut new)) = before.object_style(&between(i)).zip(d.styles.object_style(&between(i)).cloned()) else { continue };
        if old.paragraph_style.is_none() {
            new.paragraph_style = None;
        }
        follow_object_style(&mut d, &before, old, &new);
    }
    for (i, (kind, _, to)) in names.iter().enumerate() {
        refs::walk(&mut d, *kind, &between(i), &mut |_, r| *r = Some(to.clone()));
    }
    set_definitions(d.styles_mut(), lasting);
    d
}

fn same_definitions(a: &Styles, b: &Styles) -> bool {
    a.paragraph == b.paragraph && a.character == b.character && a.object == b.object && a.cell == b.cell && a.table == b.table
}

/// Gives `styles` the styles of every kind of `of`; its other settings stay.
fn set_definitions(styles: &mut Styles, of: Styles) {
    let Styles { paragraph, character, object, cell, table, groups, .. } = of;
    (styles.paragraph, styles.character, styles.object, styles.cell, styles.table, styles.groups) =
        (paragraph, character, object, cell, table, groups);
}

/// Adds the styles of `from` whose names `styles` doesn't have.
fn keep_missing(styles: &mut Styles, from: &Styles) {
    macro_rules! keep {
        ($($list:ident),*) => {$(
            for style in &from.$list {
                if !styles.$list.iter().any(|s| s.name == style.name) {
                    styles.$list.push(style.clone());
                }
            }
        )*};
    }
    keep!(paragraph, character, object, cell, table);
}

/// Gives each hidden swatch of `d` (a colour nobody named) that is another colour in `dst` a name neither has: under the
/// old name, what `d` takes from the styles of `dst` would be painted with the colour of `d`.
fn part_hidden_swatches(d: &mut Document, dst: &Document) {
    let other = |w: &&designcraft_color::Swatch| w.hidden && dst.swatch(&w.name).is_some_and(|there| there.value != w.value);
    let names: Vec<String> = d.swatches.iter().filter(other).map(|w| w.name.clone()).collect();
    for name in names {
        let taken = |n: &String| d.swatch(n).is_some() || dst.swatch(n).is_some();
        let Some(free) = (2..).map(|n| format!("{name} {n}")).find(|n| !taken(n)) else { continue };
        d.rename_swatch_refs(&name, &free);
        d.swatches.iter_mut().filter(|w| w.name == name).for_each(|w| w.name.clone_from(&free));
    }
}

/// The styles of `src` the objects `ids` and their text use, by kind; what stands for no style is
/// left out.
fn used(src: &Document, ids: &[ItemId]) -> Vec<(StyleKind, String)> {
    let mut names = UsedStyles::default();
    let mut stories: Vec<StoryId> = Vec::new();
    for it in ids.iter().filter_map(|id| src.item(*id)) {
        names.item(it, &mut stories);
    }
    let mut seen = HashSet::new();
    while let Some(id) = stories.pop() {
        if seen.insert(id)
            && let Some(st) = src.story(id)
        {
            names.story(st, &mut stories, 0);
        }
    }
    let UsedStyles { paragraph, character, object, table, cell, .. } = names;
    let mut out: Vec<(StyleKind, String)> = Vec::new();
    let sorted = |set: HashSet<String>| set.into_iter().collect::<std::collections::BTreeSet<String>>();
    for (kind, set) in [
        (StyleKind::Paragraph, paragraph),
        (StyleKind::Character, character),
        (StyleKind::Object, sorted(object)),
        (StyleKind::Cell, sorted(cell)),
        (StyleKind::Table, sorted(table)),
    ] {
        out.extend(set.into_iter().filter(|n| n != no_style(kind) && src.styles.has(kind, n)).map(|n| (kind, n)));
    }
    out
}

/// What the custom rules say of one style.
pub(super) enum Custom {
    To(String),
    /// The style a rule names isn't in the document any more.
    Gone(String),
    No,
}

/// The rule for style `name`: one for the style itself, else one for the innermost of its groups.
pub(super) fn custom(dst: &Document, mappings: &[StyleMapping], kind: StyleKind, name: &str) -> Custom {
    let rules = || mappings.iter().filter(|m| m.kind == kind).flat_map(|m| &m.rules);
    let own = rules().find(|r| !r.group && r.from == name).map(|r| r.to.clone());
    let in_group = || {
        let inside = rules().filter(|r| r.group).filter_map(|r| {
            let rest = name.strip_prefix(r.from.as_str())?.strip_prefix('/')?;
            Some((r.from.len(), if r.to.is_empty() { rest.to_string() } else { format!("{}/{rest}", r.to) }))
        });
        inside.max_by_key(|(len, _)| *len).map(|(_, to)| to)
    };
    match own.or_else(in_group) {
        Some(to) if dst.styles.has(kind, &to) => Custom::To(to),
        Some(to) => Custom::Gone(to),
        None => Custom::No,
    }
}

/// Gives the styles of `src` that came into `dst` under another name before that name again, with
/// everything in `src` that names them, so that one that hasn't changed since is the same style in
/// both. → the ones that are there still.
fn remembered(dst: &Document, src: &mut Document, renamed: &[RenamedStyle]) -> Vec<RenamedStyle> {
    let there = |r: &&RenamedStyle| dst.styles.has(r.kind, &r.to) && src.styles.has(r.kind, &r.from) && !src.styles.has(r.kind, &r.to);
    let there: Vec<RenamedStyle> = renamed.iter().filter(there).cloned().collect();
    for r in &there {
        copy_style(src.styles_mut(), r.kind, &r.from, r.to.clone());
    }
    let names: Vec<Retarget> = there.iter().map(|r| (r.kind, r.from.clone(), r.to.clone())).collect();
    retarget(src, &names);
    there
}

/// Adds a copy of the style `from` named `to`.
fn copy_style(styles: &mut Styles, kind: StyleKind, from: &str, to: String) {
    macro_rules! copy_in {
        ($list:expr) => {
            if let Some(mut style) = $list.iter().find(|s| s.name == from).cloned() {
                style.name = to;
                $list.push(style);
            }
        };
    }
    match kind {
        StyleKind::Paragraph => copy_in!(styles.paragraph),
        StyleKind::Character => copy_in!(styles.character),
        StyleKind::Object => copy_in!(styles.object),
        StyleKind::Cell => copy_in!(styles.cell),
        StyleKind::Table => copy_in!(styles.table),
    }
}

/// Points every use of the styles `names` lists in `d` at their new names, all at once: a new name
/// may be the old name of another.
fn retarget(d: &mut Document, names: &[Retarget]) {
    let names: Vec<&Retarget> = names.iter().filter(|(_, from, to)| from != to).collect();
    // No style is named with a control character.
    let between = |i: usize| format!("\u{1}{i}");
    for (i, (kind, from, _)) in names.iter().enumerate() {
        refs::walk(d, *kind, from, &mut |_, r| *r = Some(between(i)));
    }
    for (i, (kind, _, to)) in names.iter().enumerate() {
        refs::walk(d, *kind, &between(i), &mut |_, r| *r = Some(to.clone()));
    }
}

/// The renames to remember: those from before that still hold, and the new ones by the name the
/// source gives the style.
fn names_kept(before: Vec<RenamedStyle>, renamed: &[Retarget]) -> Vec<RenamedStyle> {
    let mut out: Vec<RenamedStyle> = Vec::new();
    for mut r in before {
        if let Some((_, _, to)) = renamed.iter().find(|(kind, from, _)| *kind == r.kind && *from == r.to) {
            r.to.clone_from(to);
        }
        out.push(r);
    }
    for (kind, from, to) in renamed {
        if !out.iter().any(|r| r.kind == *kind && r.to == *to) {
            out.push(RenamedStyle { kind: *kind, from: from.clone(), to: to.clone() });
        }
    }
    out
}

/// The custom rules of `dst` for content of the document `source` (`None`: `dst` itself).
pub(super) fn custom_rules(dst: &Arc<Document>, source: Option<&str>) -> Vec<StyleMapping> {
    dst.style_mappings.iter().filter(|m| m.source == source.unwrap_or_default()).cloned().collect()
}
