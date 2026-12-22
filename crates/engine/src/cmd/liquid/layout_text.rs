//! What sets the text of an alternate layout apart from the text it copies: styles of its own in a style group (Copy Text
//! Styles to New Style Group) and no line fitting (Smart Text Reflow). Making a layout does it, and so does each update
//! of a story of that layout from the one it is linked to.
//!
//! The copy of style "Body" in group "Phone" is named "Phone/Body", and that of "Print/Head" "Phone/Print/Head", so a
//! later update finds the copy of a style by its name.

use std::collections::HashSet;
use std::sync::Arc;

use designcraft_doc::{Document, LayoutText, LineFitting, Story, StoryId, StyleKind, Styles, check_group_path, group_of, leaf_of, path_under};

use crate::Result;
use crate::cmd::load_styles::{para_char_styles, para_refs};
use crate::cmd::style::copies::copy_named;
use crate::cmd::style::refs::char_refs;

/// The kinds of style that text names.
const KINDS: [StyleKind; 2] = [StyleKind::Paragraph, StyleKind::Character];

/// A style by kind and name.
type StyleName = (StyleKind, String);

/// Do to `stories` what `settings` say. → how many styles were copied, and what was taken out of the text. `command` is
/// the one to name in a refusal.
pub(in crate::cmd) fn apply(command: &str, d: &mut Document, stories: &[StoryId], settings: &LayoutText) -> Result<(usize, LineFitting)> {
    let mut copied = 0;
    // Deleting the group turns its styles into others for good.
    if let Some(group) = settings.style_group.as_deref().filter(|g| group_exists(&d.styles, g)) {
        copied = copy_styles(command, d, group, styles_in(d, stories))?;
        restyle(d, stories, group);
    }
    let mut cleared = LineFitting::default();
    if settings.smart_reflow {
        stories.iter().for_each(|sid| cleared += d.clear_line_fitting(*sid));
    }
    Ok((copied, cleared))
}

/// The settings of the layout that holds absolute page `abs`.
pub(in crate::cmd) fn of_page(d: &Document, abs: usize) -> Option<LayoutText> {
    let start = d.sections.iter().filter(|sec| sec.layout.is_some() && sec.start <= abs).max_by_key(|sec| sec.start)?;
    start.layout_text.clone()
}

/// Make a style group named after the new layout `layout` with a copy of every paragraph and character style, but for the
/// built-in ones and those that belong to another layout than `source`. → the group and how many styles are in it.
pub(super) fn new_group(command: &str, d: &mut Document, layout: &str, source: usize) -> Result<(String, usize)> {
    let of_others: Vec<String> =
        d.sections.iter().filter(|sec| sec.start != source).filter_map(|sec| sec.layout_text.as_ref()?.style_group.clone()).collect();
    let group = group_name(d, layout, &of_others);
    let mut styles: Vec<StyleName> = Vec::new();
    for kind in KINDS {
        let names = d.styles.names(kind).into_iter().filter(|name| !of_others.iter().any(|g| in_group(name, g)));
        styles.extend(names.map(|name| (kind, name.to_string())));
    }
    // The group is there even in a document that has no style to copy.
    d.styles_mut().groups.add(StyleKind::Paragraph, &group);
    let copied = copy_styles(command, d, &group, styles)?;
    Ok((group, copied))
}

/// A free name for the style group of layout `layout`: the layout's, as far as a group can have it.
fn group_name(d: &Document, layout: &str, taken: &[String]) -> String {
    let name = layout.replace('/', "-");
    let name: String = name.trim_start_matches(|c: char| c == '[' || c.is_whitespace()).chars().take(240).collect();
    let name = Some(name.trim()).filter(|name| !name.is_empty()).unwrap_or("Alternate");
    let groups: HashSet<String> = KINDS.into_iter().flat_map(|kind| d.styles.groups_of(kind)).chain(taken.iter().cloned()).collect();
    Styles::unique_name(|g| groups.contains(g), name)
}

fn group_exists(st: &Styles, group: &str) -> bool {
    KINDS.into_iter().any(|kind| st.groups.of(kind).iter().any(|g| g == group) || st.names(kind).into_iter().any(|name| in_group(name, group)))
}

/// Whether style `name` is in style group `group` or a group inside it.
fn in_group(name: &str, group: &str) -> bool {
    path_under(name, group).is_some_and(|rest| !rest.is_empty())
}

/// The name the copy of style `name` has in `group`.
fn copy_name(group: &str, name: &str) -> String {
    let copy = format!("{group}/{name}");
    // A name that isn't a path a group can have, or one that nests too deep, goes in as one level.
    let placed = check_group_path(group_of(&copy)).is_ok() && !leaf_of(&copy).is_empty();
    if placed { copy } else { format!("{group}/{}", name.replace('/', "-")) }
}

/// A style group with the names of the document's styles, to look copies up in.
struct Group<'a> {
    path: &'a str,
    paragraph: HashSet<String>,
    character: HashSet<String>,
}

impl<'a> Group<'a> {
    fn new(st: &Styles, path: &'a str) -> Group<'a> {
        let names = |kind| st.names(kind).into_iter().map(str::to_string).collect();
        Group { path, paragraph: names(StyleKind::Paragraph), character: names(StyleKind::Character) }
    }

    fn has(&self, kind: StyleKind, name: &str) -> bool {
        if kind == StyleKind::Paragraph { self.paragraph.contains(name) } else { self.character.contains(name) }
    }

    /// The copy of style `name`; `None` for a built-in style, one of the group itself and one that has no copy.
    fn copy_of(&self, kind: StyleKind, name: &str) -> Option<String> {
        if kind.is_builtin(name) || in_group(name, self.path) {
            return None;
        }
        Some(copy_name(self.path, name)).filter(|copy| self.has(kind, copy))
    }

    fn point_at_copy(&self, kind: StyleKind, name: &mut String) -> bool {
        let copy = self.copy_of(kind, name);
        let found = copy.is_some();
        if let Some(copy) = copy {
            *name = copy;
        }
        found
    }

    fn point_all_at_copies<'n>(&self, kind: StyleKind, names: impl IntoIterator<Item = &'n mut String>) -> bool {
        let mut found = false;
        for name in names {
            found |= self.point_at_copy(kind, name);
        }
        found
    }
}

/// The paragraph and character styles the text of `stories` names.
fn styles_in(d: &Document, stories: &[StoryId]) -> Vec<StyleName> {
    let mut found: HashSet<StyleName> = HashSet::new();
    for st in stories.iter().filter_map(|sid| d.story(*sid)) {
        st.for_each_text(&mut |t| {
            for p in &t.paras {
                found.insert((StyleKind::Paragraph, p.style.clone()));
                found.extend(para_char_styles(&p.para).map(|name| (StyleKind::Character, name.clone())));
            }
            found.extend(t.chars.iter().map(|run| (StyleKind::Character, run.format.style.clone())));
        });
    }
    found.into_iter().collect()
}

/// Copy the styles `wanted`, and the ones they name, into `group` where they have no copy there yet. What the new copies
/// name are the copies in the group. → how many were copied.
fn copy_styles(command: &str, d: &mut Document, group: &str, wanted: Vec<StyleName>) -> Result<usize> {
    let before = Group::new(&d.styles, group);
    let mut todo = wanted;
    let mut chosen: HashSet<StyleName> = HashSet::new();
    while let Some((kind, name)) = todo.pop() {
        let copied = kind.is_builtin(&name) || in_group(&name, group) || before.copy_of(kind, &name).is_some();
        if copied || !before.has(kind, &name) || !chosen.insert((kind, name.clone())) {
            continue;
        }
        todo.extend(named_by(&d.styles, kind, &name));
    }
    let mut made = 0;
    for kind in KINDS {
        // In the order of the style list. Two names can come to the same one level; the first has the copy then.
        let mut names = HashSet::new();
        let copies: Vec<(String, String)> = d
            .styles
            .names(kind)
            .into_iter()
            .filter(|name| chosen.contains(&(kind, name.to_string())))
            .map(|name| (name.to_string(), copy_name(group, name)))
            .filter(|(_, copy)| names.insert(copy.clone()))
            .collect();
        if copies.is_empty() {
            continue;
        }
        d.styles_mut().groups.add(kind, group);
        copy_named(command, d, kind, copies)?;
        made += names.len();
        chosen.extend(names.into_iter().map(|copy| (kind, copy)));
    }
    if made > 0 {
        point_copies_at_copies(d, group, &chosen);
    }
    Ok(made)
}

/// The paragraph and character styles that style `name` names.
fn named_by(st: &Styles, kind: StyleKind, name: &str) -> Vec<StyleName> {
    match kind {
        StyleKind::Paragraph => st.para(name).map(para_refs).unwrap_or_default(),
        StyleKind::Character => st.char_style(name).and_then(|s| s.based_on.clone()).map(|base| (kind, base)).into_iter().collect(),
        StyleKind::Object | StyleKind::Cell | StyleKind::Table => Vec::new(),
    }
}

/// The styles of `group` among `new` name the copies in it: as the base, the next style, and in the nested, line, GREP,
/// drop cap, bullet and number settings.
fn point_copies_at_copies(d: &mut Document, group: &str, new: &HashSet<StyleName>) {
    let copies = Group::new(&d.styles, group);
    let is_new = |kind: StyleKind, name: &String| in_group(name, group) && new.contains(&(kind, name.clone()));
    let st = d.styles_mut();
    for s in st.paragraph.iter_mut().filter(|s| is_new(StyleKind::Paragraph, &s.name)) {
        copies.point_all_at_copies(StyleKind::Paragraph, s.based_on.iter_mut().chain(&mut s.next_style));
        copies.point_all_at_copies(StyleKind::Character, char_refs(&mut s.para));
    }
    for s in st.character.iter_mut().filter(|s| is_new(StyleKind::Character, &s.name)) {
        copies.point_all_at_copies(StyleKind::Character, &mut s.based_on);
    }
}

/// The text of `stories`, with their table cells, footnotes and endnotes, uses the styles' copies in `group`. Local
/// formatting stays.
fn restyle(d: &mut Document, stories: &[StoryId], group: &str) {
    let copies = Group::new(&d.styles, group);
    let mut visit = |t: &mut Story| {
        let mut changed = false;
        for p in &mut t.paras {
            changed |= copies.point_at_copy(StyleKind::Paragraph, &mut p.style);
            changed |= copies.point_all_at_copies(StyleKind::Character, char_refs(&mut p.para));
        }
        changed |= copies.point_all_at_copies(StyleKind::Character, t.chars.iter_mut().map(|run| &mut run.format.style));
        if changed {
            t.rev = t.rev.wrapping_add(1);
        }
    };
    for sid in stories {
        let Some(st) = d.story_mut(*sid) else { continue };
        st.for_each_text_mut(&mut visit);
        // `for_each_text_mut` leaves endnotes to its callers.
        for note in &mut st.endnotes {
            Arc::make_mut(note).text.for_each_text_mut(&mut visit);
        }
    }
}
