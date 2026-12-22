//! Colour groups: making, naming, copying, dissolving and deleting them, and bringing them in from
//! another document or a file. A swatch is in one group at most and is listed there, special
//! swatches are in none, and group names are unique. A document that breaks this is used as it is:
//! a group is then the first of its name.

use std::collections::{HashMap, HashSet};

use designcraft_color::Swatch;

use super::{SwatchDeletion, SwatchList, SwatchReplacement, known_once};
use crate::{ColorGroup, Document};

/// The longest name a colour group is given, in characters. A longer one is cut.
pub const MAX_GROUP_NAME: usize = 255;

/// What [`Document::delete_color_groups`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColorGroupDeletion {
    pub groups: usize,
    pub swatches: SwatchDeletion,
}

/// `name` as a group may be called: without spaces around it, and cut. `None` when nothing is left.
fn clean(name: &str) -> Option<String> {
    let cut: String = name.trim().chars().take(MAX_GROUP_NAME).collect();
    let cut = cut.trim_end();
    (!cut.is_empty()).then(|| cut.to_string())
}

/// The first of "<base><tag>", "<base><tag> 2", "<base><tag> 3"… that isn't taken, starting with
/// number `from`, and its number. The base gives way when the name would be too long.
fn free_name(taken: impl Fn(&str) -> bool, base: &str, tag: &str, from: usize) -> (usize, String) {
    let named = |i: usize| {
        let end = if i < 2 { tag.to_string() } else { format!("{tag} {i}") };
        let room = MAX_GROUP_NAME.saturating_sub(end.chars().count());
        base.chars().take(room).chain(end.chars()).collect::<String>()
    };
    (from..usize::MAX).map(|i| (i, named(i))).find(|(_, name)| !taken(name)).unwrap_or_else(|| (from, base.to_string()))
}

impl ColorGroup {
    /// The first free "Color Group N": what a group is called when nobody names it.
    pub fn free_name(groups: &[ColorGroup]) -> String {
        let taken: HashSet<&str> = groups.iter().map(|g| g.name.as_str()).collect();
        (1..usize::MAX).map(|i| format!("Color Group {i}")).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
    }
}

impl SwatchList<'_> {
    fn group_at(&self, name: &str) -> Result<usize, String> {
        self.groups.iter().position(|g| g.name == name).ok_or_else(|| format!("no color group `{name}`"))
    }

    fn has_group(&self, name: &str) -> bool {
        self.groups.iter().any(|g| g.name == name)
    }

    /// Lists the unnamed colours among `names`, as every swatch that joins a group is. Whether there
    /// were any.
    pub(super) fn list_all(&mut self, names: &HashSet<&str>) -> bool {
        let mut any = false;
        for w in self.swatches.iter_mut().filter(|w| w.hidden && names.contains(w.name.as_str())) {
            w.hidden = false;
            any = true;
        }
        any
    }

    /// The swatches `names` in display order: the ones in no group, then each group's.
    fn in_display_order(&self, names: &HashSet<&str>) -> Vec<String> {
        let grouped = self.grouped();
        let loose = self.swatches.iter().map(|w| &w.name).filter(|n| !grouped.contains(*n));
        let all: Vec<String> = loose.chain(self.groups.iter().flat_map(|g| &g.swatches)).cloned().collect();
        known_once(&all, |n| names.contains(n)).into_iter().cloned().collect()
    }

    /// Adds colour group `name` (blank or left out: the first free "Color Group N") after the
    /// others, with the swatches `members` in display order. They leave the group they were in, and
    /// an unnamed colour among them becomes a listed swatch. Returns the group's name and how many
    /// swatches it has.
    pub fn new_group(&mut self, name: Option<&str>, members: &[String]) -> Result<(String, usize), String> {
        if let Some(n) = members.iter().find(|n| self.position(n).is_none_or(|i| self.swatches[i].locked)) {
            return Err(format!("`{n}` can't go in a group"));
        }
        if members.iter().any(|n| self.mixed_group_of(n).is_some()) {
            return Err(super::STAY_IN_GROUP.into());
        }
        let name = match name.and_then(clean) {
            Some(name) if self.has_group(&name) => return Err(format!("a group named `{name}` exists")),
            Some(name) => name,
            None => ColorGroup::free_name(self.groups),
        };
        let wanted: HashSet<&str> = members.iter().map(String::as_str).collect();
        let swatches = self.in_display_order(&wanted);
        for g in self.groups.iter_mut() {
            g.swatches.retain(|w| !wanted.contains(w.as_str()));
        }
        self.list_all(&wanted);
        let added = swatches.len();
        self.groups.push(ColorGroup { name: name.clone(), swatches });
        Ok((name, added))
    }

    /// Copies colour group `name` and every swatch in it. The copy, "<name> copy", stands right
    /// after the group, and the copied swatches after the last of the group's. Copied tints and
    /// gradients that were made from swatches of the group are made from the copies. Returns the
    /// copy.
    pub fn duplicate_group(&mut self, name: &str) -> Result<ColorGroup, String> {
        let at = self.group_at(name)?;
        let ordinary = |n: &str| self.position(n).is_some_and(|i| !self.swatches[i].locked);
        let members: Vec<String> = known_once(&self.groups[at].swatches, ordinary).into_iter().cloned().collect();
        let copies = self.copies(&members, false)?;
        let names: HashMap<String, String> = copies.iter().map(|(from, copy)| (from.clone(), copy.name.clone())).collect();
        let mut made: Vec<Swatch> = copies.into_iter().map(|(_, copy)| copy).collect();
        for w in &mut made {
            w.map_references(&mut |v| {
                if let Some(copy) = names.get(v.as_str()) {
                    v.clone_from(copy);
                }
            });
        }
        let (_, copy) = free_name(|n| self.has_group(n), name, " copy", 1);
        let copy = ColorGroup { name: copy, swatches: made.iter().map(|w| w.name.clone()).collect() };
        let after = self.swatches.iter().rposition(|w| names.contains_key(&w.name)).map_or(self.swatches.len(), |i| i + 1);
        self.swatches.splice(after..after, made);
        self.groups.insert(at + 1, copy.clone());
        Ok(copy)
    }

    /// Gives colour group `name` the name `to`. Returns the name it has then: its own when `to` is
    /// the same text.
    pub fn rename_group(&mut self, name: &str, to: &str) -> Result<String, String> {
        let at = self.group_at(name)?;
        if to == name {
            return Ok(to.to_string());
        }
        let to = clean(to).ok_or("the name can't be empty")?;
        if self.groups.iter().enumerate().any(|(i, g)| i != at && g.name == to) {
            return Err(format!("a group named `{to}` exists"));
        }
        self.groups[at].name.clone_from(&to);
        Ok(to)
    }

    /// Dissolves colour group `name`: its swatches go to the end of the top level, in the group's
    /// order. Returns how many.
    pub fn ungroup(&mut self, name: &str) -> Result<usize, String> {
        let at = self.group_at(name)?;
        let group = self.groups.remove(at);
        let elsewhere = self.grouped();
        let place: HashMap<&str, usize> =
            group.swatches.iter().enumerate().rev().filter(|(_, n)| !elsewhere.contains(*n)).map(|(i, n)| (n.as_str(), i)).collect();
        let leaves = |w: &Swatch| !w.locked && place.contains_key(w.name.as_str());
        let (mut leaving, mut list): (Vec<Swatch>, Vec<Swatch>) = std::mem::take(self.swatches).into_iter().partition(leaves);
        leaving.sort_by_key(|w| place.get(w.name.as_str()).copied());
        let count = leaving.len();
        list.append(&mut leaving);
        *self.swatches = list;
        Ok(count)
    }

    /// Adds the colour groups `incoming`, each a name and the names its swatches have in this list,
    /// after the others, and returns the names they got. A group whose name is taken comes in as
    /// "<name> 2" and is never added to the one here. Left out of a group are swatches the list
    /// doesn't have, special ones, those of a mixed ink group, and those already in a group, also in an earlier one of
    /// `incoming`; the group comes in even when that leaves it empty. An unnamed colour that joins
    /// becomes a listed swatch.
    pub fn adopt_groups(&mut self, incoming: impl IntoIterator<Item = (String, Vec<String>)>) -> Vec<String> {
        let mut taken: HashSet<String> = self.groups.iter().map(|g| g.name.clone()).collect();
        let in_mixed = |w: &Swatch| w.mixed.as_ref().is_some_and(|m| m.group.is_some());
        let free: HashSet<&str> = self.swatches.iter().filter(|w| !w.locked && !in_mixed(w)).map(|w| w.name.as_str()).collect();
        let mut grouped = self.grouped();
        // The number to try next for a name, so many groups of one name don't each count from 2.
        let mut next: HashMap<String, usize> = HashMap::new();
        let first = self.groups.len();
        let mut made = Vec::new();
        for (name, members) in incoming {
            let base = clean(&name).unwrap_or_else(|| "Color Group".to_string());
            let from = next.get(&base).copied().unwrap_or(1);
            let (number, name) = free_name(|n| taken.contains(n), &base, "", from);
            next.insert(base, number.saturating_add(1));
            taken.insert(name.clone());
            let swatches = members.into_iter().filter(|n| free.contains(n.as_str()) && grouped.insert(n.clone())).collect();
            self.groups.push(ColorGroup { name: name.clone(), swatches });
            made.push(name);
        }
        let joined: Vec<String> = self.groups[first..].iter().flat_map(|g| g.swatches.iter().cloned()).collect();
        self.list_all(&joined.iter().map(String::as_str).collect());
        made
    }
}

impl Document {
    /// Brings colour group `name` of another document or a file into this one, with the swatches
    /// `members`, named as [`Document::adopt_swatches`] brought them in, and returns the name it
    /// has here. See [`SwatchList::adopt_groups`].
    pub fn adopt_color_group(&mut self, name: &str, members: &[String]) -> String {
        self.swatch_list().adopt_groups([(name.to_string(), members.to_vec())]).pop().unwrap_or_default()
    }

    /// Deletes colour groups `names` with every swatch in them, as [`Document::delete_swatches`]
    /// deletes swatches: refused as a whole when one is in use by anything but the others and there
    /// is no `replacement`.
    pub fn delete_color_groups(&mut self, names: &[String], replacement: Option<&SwatchReplacement>) -> Result<ColorGroupDeletion, String> {
        let list = self.swatch_list();
        let mut at: Vec<usize> = names.iter().map(|n| list.group_at(n)).collect::<Result<_, _>>()?;
        at.sort_unstable();
        at.dedup();
        let members: Vec<String> = at.iter().flat_map(|&i| self.color_groups[i].swatches.iter().cloned()).collect();
        let members: Vec<String> = known_once(&members, |n| self.swatch(n).is_some_and(|w| !w.locked)).into_iter().cloned().collect();
        let swatches = self.delete_swatches(&members, replacement)?;
        for i in at.iter().rev() {
            self.color_groups.remove(*i);
        }
        Ok(ColorGroupDeletion { groups: at.len(), swatches })
    }
}
