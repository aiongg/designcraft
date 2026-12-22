//! The Swatches panel's list operations: duplicate, sort, move, merge and remove. They work on a
//! [`SwatchList`], which a document and the swatches new documents start with both have.
//! [`Document::delete_swatches`] and [`Document::merge_swatches`] add what only a document has: the
//! objects, styles and inks that name a swatch.

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};

use designcraft_color::swatch::{NONE, resolve, value_name};
use designcraft_color::{Color, ColorType, MixedInk, MixedInkGroup, Swatch, SwatchClass, SwatchMode, SwatchValue, default_swatches};

use crate::mixed_inks::{refresh_mixed_inks, settle_groups};
use crate::{ColorGroup, Document, NewObjectColors, Styles, SwatchSite};

mod groups;

pub use groups::{ColorGroupDeletion, MAX_GROUP_NAME};

/// Swatches and the colour groups that hold some of them. The top level is the swatches in no
/// group, in the order of `swatches`; a group has an order of its own. So has a mixed ink group, which
/// stands in the top level where the first of its swatches is.
pub struct SwatchList<'a> {
    pub swatches: &'a mut Vec<Swatch>,
    pub groups: &'a mut Vec<ColorGroup>,
    pub mixed_groups: &'a mut Vec<MixedInkGroup>,
}

/// What the swatches of a mixed ink group answer to being put elsewhere.
const STAY_IN_GROUP: &str = "a mixed ink group's swatches stay in the group";

/// What [`SwatchList::sort`] sorts by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwatchOrder {
    /// By name without regard to case, numbers in names by their value.
    Name,
    /// By colour model, then by its components; tints and gradients come last.
    Value,
}

/// What takes the place of the deleted swatches that are in use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwatchReplacement {
    /// The swatch of this name.
    Swatch(String),
    /// An unnamed colour, hidden from the Swatches panel, that looks as the swatch did.
    Unnamed,
}

/// What [`Document::delete_swatches`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SwatchDeletion {
    pub deleted: Vec<String>,
    /// The deleted swatches that were in use, and what took their place.
    pub replaced: BTreeMap<String, String>,
    /// The mixed inks that became process colours, having lost their last spot ink.
    pub converted: Vec<String>,
}

/// Checked by [`SwatchList::plan_merge`]: `gone` give way to `into`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwatchMerge {
    pub into: String,
    pub gone: Vec<String>,
}

/// One part of a name, as [`SwatchOrder::Name`] compares it: a number stands where the digits do
/// among the characters.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum NamePart {
    BeforeDigits(char),
    /// Without leading zeros: the longer number is the greater.
    Number(usize, String),
    AfterDigits(char),
}

/// What a name is sorted by; names alike but for case or leading zeros are told apart by their text.
fn name_key(name: &str) -> (Vec<NamePart>, String) {
    let mut parts = Vec::new();
    let mut chars = name.chars().flat_map(char::to_lowercase).peekable();
    while let Some(c) = chars.next() {
        if !c.is_ascii_digit() {
            parts.push(if c < '0' { NamePart::BeforeDigits(c) } else { NamePart::AfterDigits(c) });
            continue;
        }
        let mut digits = String::from(c);
        while let Some(d) = chars.next_if(char::is_ascii_digit) {
            digits.push(d);
        }
        let digits = digits.trim_start_matches('0');
        parts.push(NamePart::Number(digits.len(), digits.to_string()));
    }
    (parts, name.to_string())
}

type NameKey = (Vec<NamePart>, String);

/// What a swatch is sorted by under [`SwatchOrder::Value`].
struct ValueKey {
    /// The colour models in their order, then tints, gradients and what has no colour.
    rank: (u8, Option<SwatchMode>),
    /// The colour's components.
    parts: [f32; 4],
    /// A tint's base, then its percentage.
    base: Option<NameKey>,
    tint: f32,
    name: NameKey,
}

impl ValueKey {
    /// `name` is what the swatch is sorted by among those with its colour.
    fn new(w: &Swatch, name: NameKey) -> Self {
        let mut key = ValueKey { rank: (3, None), parts: [0.0; 4], base: None, tint: 0.0, name };
        if w.mixed.is_some() {
            key.rank = (0, Some(SwatchMode::MixedInk));
            return key;
        }
        match &w.value {
            SwatchValue::Color { color, .. } | SwatchValue::Paper { color } => {
                key.rank = (0, w.mode(&[]));
                key.parts = match *color {
                    Color::Cmyk { c, m, y, k } => [c, m, y, k],
                    Color::Rgb { r, g, b } => [r, g, b, 0.0],
                    Color::Gray { k } => [k, 0.0, 0.0, 0.0],
                    Color::Lab { l, a, b } => [l, a, b, 0.0],
                };
            }
            SwatchValue::Tint { base, tint } => {
                key.rank = (1, None);
                key.base = Some(name_key(base));
                key.tint = *tint;
            }
            SwatchValue::Gradient { .. } => key.rank = (2, None),
            SwatchValue::None | SwatchValue::Registration => {}
        }
        key
    }

    fn order(&self, other: &Self) -> Ordering {
        // `+ 0.0` makes -0 and 0 one value.
        let parts = self.parts.iter().zip(&other.parts).map(|(a, b)| (a + 0.0).total_cmp(&(b + 0.0)));
        self.rank
            .cmp(&other.rank)
            .then(parts.fold(Ordering::Equal, Ordering::then))
            .then_with(|| self.base.cmp(&other.base))
            .then((self.tint + 0.0).total_cmp(&(other.tint + 0.0)))
            .then_with(|| self.name.cmp(&other.name))
    }
}

/// `names`, each once, that are among `known`.
fn known_once(names: &[String], known: impl Fn(&str) -> bool) -> Vec<&String> {
    let mut seen = HashSet::new();
    names.iter().filter(|n| known(n) && seen.insert(n.as_str())).collect()
}

/// A spot ink's name: a swatch named as a process ink prints on that process plate.
fn is_spot_ink(w: &Swatch) -> bool {
    matches!(w.value, SwatchValue::Color { color_type: ColorType::Spot, .. }) && !crate::is_process_ink(&w.name)
}

/// The colour `w` shows, as a colour swatch's value of type `color_type`; `None` for a tint of
/// nothing.
fn shown_as_color(w: &Swatch, swatches: &[Swatch], color_type: ColorType) -> Option<SwatchValue> {
    resolve(swatches, &w.name, 1.0).map(|color| SwatchValue::Color { color, color_type })
}

impl SwatchList<'_> {
    fn position(&self, name: &str) -> Option<usize> {
        self.swatches.iter().position(|w| w.name == name)
    }

    fn grouped(&self) -> HashSet<String> {
        self.groups.iter().flat_map(|g| g.swatches.iter().cloned()).collect()
    }

    /// The mixed ink group swatch `name` is in.
    fn mixed_group_of(&self, name: &str) -> Option<&str> {
        let group = self.swatches.get(self.position(name)?)?.mixed.as_ref()?.group.as_deref()?;
        self.mixed_groups.iter().any(|g| g.name == group).then_some(group)
    }

    /// Copies of the swatches `names`, each once, by the name they are copied from, under names the
    /// list doesn't have. With `spot`, colour swatches are copied as spot colours. A copy of a
    /// special swatch is an ordinary colour swatch, and one of a mixed ink is in no group.
    fn copies(&self, names: &[String], spot: bool) -> Result<Vec<(String, Swatch)>, String> {
        let mut taken: HashSet<String> = self.swatches.iter().map(|w| w.name.clone()).collect();
        let by_name: HashMap<&str, &Swatch> = self.swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
        let mut copied: HashSet<&str> = HashSet::new();
        let mut copies = Vec::new();
        for name in names {
            if !copied.insert(name) {
                continue;
            }
            let w = by_name.get(name.as_str()).ok_or_else(|| format!("no swatch `{name}`"))?;
            let mut value = match &w.value {
                SwatchValue::None | SwatchValue::Registration => return Err(format!("`{name}` can't be duplicated")),
                SwatchValue::Paper { color } => SwatchValue::Color { color: *color, color_type: ColorType::Process },
                value => value.clone(),
            };
            if let SwatchValue::Color { color_type, .. } = &mut value
                && spot
                && w.mixed.is_none()
            {
                *color_type = ColorType::Spot;
            }
            let copy = Styles::unique_name(|n| taken.contains(n), &format!("{name} copy"));
            taken.insert(copy.clone());
            let mixed = w.mixed.as_ref().map(|m| MixedInk::new(m.parts.clone()));
            let copy = Swatch { name: copy, value, locked: false, named: true, hidden: false, overprint: w.overprint, imported: false, mixed };
            copies.push((name.clone(), copy));
        }
        Ok(copies)
    }

    /// Copies swatches `names`, each copy right after its source and in its colour group, and
    /// returns the copies' names in the order of `names`. With `spot`, colour swatches are copied
    /// as spot colours. A copy of a special swatch is an ordinary colour swatch.
    pub fn duplicate(&mut self, names: &[String], spot: bool) -> Result<Vec<String>, String> {
        let copies = self.copies(names, spot)?;
        let made = copies.iter().map(|(_, copy)| copy.name.clone()).collect();
        let mut copies: HashMap<String, Swatch> = copies.into_iter().collect();
        for g in self.groups.iter_mut() {
            let members = std::mem::take(&mut g.swatches);
            for w in members {
                let copy = copies.get(&w).map(|c| c.name.clone());
                g.swatches.push(w);
                g.swatches.extend(copy);
            }
        }
        for w in std::mem::take(self.swatches) {
            let copy = copies.remove(&w.name);
            self.swatches.push(w);
            self.swatches.extend(copy);
        }
        Ok(made)
    }

    /// Sorts the top level and each colour group among themselves and returns how many swatches
    /// changed place. Special swatches come first, in the order they have, and hidden swatches
    /// keep their places. With `only`, just those swatches move, among the places they hold. A mixed
    /// ink group's swatches are sorted by name among themselves, and the group by its own name.
    pub fn sort(&mut self, by: SwatchOrder, only: Option<&[String]>) -> usize {
        let only: Option<HashSet<&str>> = only.map(|names| names.iter().map(String::as_str).collect());
        let grouped = self.grouped();
        let by_name: HashMap<&str, &Swatch> = self.swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
        let moves = |w: &Swatch| !w.hidden && only.as_ref().is_none_or(|only| !w.locked && only.contains(w.name.as_str()));

        let mut mixed_groups = self.mixed_groups.clone();
        // A mixed ink group's name with each of its swatches, and their order.
        let mut in_mixed: HashMap<&str, NameKey> = HashMap::new();
        let mut moved = 0;
        for (g, own) in mixed_groups.iter_mut().zip(self.mixed_groups.iter()) {
            let slots: Vec<usize> = (0..own.children.len()).filter(|i| by_name.get(own.children[*i].as_str()).is_some_and(|w| moves(w))).collect();
            let mut sorted = slots.clone();
            sorted.sort_by_cached_key(|i| name_key(&own.children[*i]));
            let order: Vec<(usize, usize)> = slots.into_iter().zip(sorted).filter(|(to, from)| to != from).collect();
            for (to, from) in &order {
                g.children[*to].clone_from(&own.children[*from]);
            }
            if only.is_some() {
                moved += order.len();
            }
            let (group, text) = name_key(&own.name);
            for child in &own.children {
                let at = g.children.iter().position(|c| c == child).unwrap_or(0);
                in_mixed.insert(child, (group.clone(), format!("{text}\0{at:06}")));
            }
        }
        let key = |w: &Swatch| in_mixed.get(w.name.as_str()).cloned().unwrap_or_else(|| name_key(&w.name));

        // For each place that takes part, the index of the swatch that comes to it.
        let order = |slots: &[(usize, &Swatch)]| -> Vec<usize> {
            let mut sorted: Vec<(usize, &Swatch)> = slots.to_vec();
            match by {
                SwatchOrder::Name => sorted.sort_by_cached_key(|(_, w)| if w.locked { None } else { Some(key(w)) }),
                SwatchOrder::Value => {
                    let mut keyed: Vec<(Option<ValueKey>, (usize, &Swatch))> =
                        sorted.into_iter().map(|s| ((!s.1.locked).then(|| ValueKey::new(s.1, key(s.1))), s)).collect();
                    keyed.sort_by(|(a, _), (b, _)| match (a, b) {
                        (Some(a), Some(b)) => a.order(b),
                        (a, b) => a.is_some().cmp(&b.is_some()),
                    });
                    sorted = keyed.into_iter().map(|(_, s)| s).collect();
                }
            }
            sorted.into_iter().map(|(i, _)| i).collect()
        };

        let mut groups: Vec<Vec<String>> = Vec::new();
        for g in self.groups.iter() {
            let slots: Vec<(usize, &Swatch)> =
                g.swatches.iter().enumerate().filter_map(|(i, n)| Some((i, *by_name.get(n.as_str())?))).filter(|(_, w)| moves(w)).collect();
            let mut members = g.swatches.clone();
            for ((to, _), from) in slots.iter().zip(order(&slots)) {
                if *to != from {
                    members[*to] = g.swatches[from].clone();
                    moved += 1;
                }
            }
            groups.push(members);
        }
        // Selected swatches of a mixed ink group only change places within it.
        let stays = |w: &Swatch| only.is_some() && in_mixed.contains_key(w.name.as_str());
        let slots: Vec<(usize, &Swatch)> =
            self.swatches.iter().enumerate().filter(|(_, w)| !grouped.contains(&w.name) && moves(w) && !stays(w)).collect();
        let top = order(&slots);
        let places: Vec<(usize, usize)> = slots.iter().zip(top).map(|((to, _), from)| (*to, from)).filter(|(to, from)| to != from).collect();
        moved += places.len();
        let coming: Vec<(usize, Swatch)> = places.iter().map(|&(to, from)| (to, self.swatches[from].clone())).collect();
        for (to, w) in coming {
            self.swatches[to] = w;
        }
        for (g, members) in self.groups.iter_mut().zip(groups) {
            g.swatches = members;
        }
        *self.mixed_groups = mixed_groups;
        moved
    }

    /// Moves swatches `names`, in that order, into colour group `group` (`None`: the top level),
    /// in front of `before` or to the end. An unnamed colour that joins a group becomes a listed
    /// swatch. Returns how many moved: none when the list is then as it was. Nothing moves in front
    /// of a special swatch. A mixed ink group's swatches only move within it, to its end without
    /// `before`, and what goes in front of one of them goes in front of the group.
    ///
    /// Adapted from Skylar Taylor's `swatch.move` (storytold/designcraft#3957).
    pub fn move_to(&mut self, names: &[String], group: Option<&str>, before: Option<&str>) -> Result<usize, String> {
        for n in names {
            match self.position(n).map(|i| &self.swatches[i]) {
                None => return Err(format!("no swatch `{n}`")),
                Some(w) if w.locked => return Err(format!("`{n}` can't be moved")),
                Some(_) => {}
            }
        }
        let names: Vec<String> = known_once(names, |_| true).into_iter().cloned().collect();
        if names.is_empty() {
            return Err("give the swatches to move".into());
        }
        let moving: HashSet<&str> = names.iter().map(String::as_str).collect();
        if let Some(own) = names.iter().find_map(|n| self.mixed_group_of(n)) {
            let own = own.to_string();
            let within = |n: &str| self.mixed_group_of(n) == Some(own.as_str());
            if group.is_some() || !names.iter().all(|n| within(n)) || !before.is_none_or(within) {
                return Err(STAY_IN_GROUP.into());
            }
            return Ok(self.move_in_mixed_group(&own, &names, before));
        }
        let grouped = self.grouped();
        let target = match group {
            Some(g) => Some(self.groups.iter().position(|x| x.name == g).ok_or_else(|| format!("no color group `{g}`"))?),
            None => None,
        };
        // The swatch the moved ones go in front of: `before`, or when that moves too, the next one
        // that stays.
        let place: Vec<&str> = match target {
            Some(g) => self.groups[g].swatches.iter().map(String::as_str).collect(),
            None => self.swatches.iter().filter(|w| !w.hidden && !grouped.contains(&w.name)).map(|w| w.name.as_str()).collect(),
        };
        let anchor: Option<String> = match before {
            None => None,
            Some(b) => {
                let at = place.iter().position(|n| *n == b).ok_or_else(|| format!("no swatch `{b}` there to move before"))?;
                if self.position(b).is_some_and(|i| self.swatches[i].locked) {
                    return Err(format!("nothing can go before `{b}`"));
                }
                let anchor = place[at..].iter().find(|n| !moving.contains(**n)).map(|n| n.to_string());
                let first_of = |g: &str| place.iter().find(|n| self.mixed_group_of(n) == Some(g)).map(|n| n.to_string());
                anchor.map(|n| self.mixed_group_of(&n).and_then(first_of).unwrap_or(n))
            }
        };

        let groups_were = self.groups.clone();
        let order_was: Vec<String> = self.swatches.iter().map(|w| w.name.clone()).collect();
        for g in self.groups.iter_mut() {
            g.swatches.retain(|w| !moving.contains(w.as_str()));
        }
        let mut listed = false;
        match target {
            Some(g) => {
                listed = self.list_all(&moving);
                let members = &mut self.groups[g].swatches;
                let at = anchor.and_then(|a| members.iter().position(|w| *w == a)).unwrap_or(members.len());
                members.splice(at..at, names.iter().cloned());
            }
            None => {
                let (mut moved, mut rest): (Vec<Swatch>, Vec<Swatch>) =
                    std::mem::take(self.swatches).into_iter().partition(|w| moving.contains(w.name.as_str()));
                moved.sort_by_key(|w| names.iter().position(|n| *n == w.name));
                let at = anchor.and_then(|a| rest.iter().position(|w| w.name == a)).unwrap_or(rest.len());
                rest.splice(at..at, moved);
                *self.swatches = rest;
            }
        }
        let same = !listed && *self.groups == groups_were && self.swatches.iter().map(|w| &w.name).eq(&order_was);
        Ok(if same { 0 } else { names.len() })
    }

    /// Puts swatches `names` of mixed ink group `group` in front of `before`, or at its end.
    fn move_in_mixed_group(&mut self, group: &str, names: &[String], before: Option<&str>) -> usize {
        let Some(g) = self.mixed_groups.iter_mut().find(|g| g.name == group) else { return 0 };
        let was = g.children.clone();
        // `before`, or when that moves too, the next one that stays.
        let anchor = before.and_then(|b| was.iter().skip_while(|n| *n != b).find(|n| !names.contains(n)));
        g.children.retain(|n| !names.contains(n));
        let at = anchor.and_then(|a| g.children.iter().position(|n| n == a)).unwrap_or(g.children.len());
        g.children.splice(at..at, names.iter().cloned());
        if g.children == was { 0 } else { names.len() }
    }

    /// Checks a merge of swatches `names` into `into`, or into the first of them.
    pub fn plan_merge(&self, names: &[String], into: Option<&str>) -> Result<SwatchMerge, String> {
        let found = known_once(names, |n| self.position(n).is_some());
        if found.len() < 2 {
            return Err("select two or more swatches".into());
        }
        let swatches: Vec<&Swatch> = found.iter().filter_map(|n| self.position(n)).map(|i| &self.swatches[i]).collect();
        if swatches.iter().any(|w| w.locked) {
            return Err("special swatches can't be merged".into());
        }
        if swatches.iter().any(|w| w.mixed.is_some()) {
            return Err("mixed inks can't be merged".into());
        }
        let gradients = swatches.iter().filter(|w| w.kind().class() == SwatchClass::Gradient).count();
        if gradients != 0 && gradients != swatches.len() {
            return Err("can't merge a gradient with a colour".into());
        }
        let into = match into {
            Some(n) if found.iter().any(|f| *f == n) => n.to_string(),
            Some(_) => return Err("`into` must be one of the swatches".into()),
            None => found[0].clone(),
        };
        let gone = found.into_iter().filter(|n| **n != into).cloned().collect();
        Ok(SwatchMerge { into, gone })
    }

    /// Merges the swatches as `merge` says: tints and gradient stops made from the ones that go
    /// follow the one that stays, which keeps its look, place and group. A tint of a swatch that
    /// goes, merged into a tint, becomes a tint of that one's base.
    pub fn merge(&mut self, merge: &SwatchMerge) {
        let gone: HashSet<&str> = merge.gone.iter().map(String::as_str).collect();
        let Some(at) = self.position(&merge.into) else { return };
        // A tint that stays while a swatch it is made from goes would be a tint of itself.
        let mut w = &self.swatches[at];
        for _ in 0..=designcraft_color::swatch::MAX_TINT_DEPTH {
            let SwatchValue::Tint { base, .. } = &w.value else { break };
            if gone.contains(base.as_str()) {
                let stays = &self.swatches[at];
                let color_type = stays.color_type(self.swatches).unwrap_or_default();
                let overprint = designcraft_color::swatch::overprints_by_default(self.swatches, &merge.into);
                if let Some(value) = shown_as_color(stays, self.swatches, color_type) {
                    self.swatches[at].value = value;
                    self.swatches[at].overprint = overprint;
                }
                break;
            }
            let Some(i) = self.position(base) else { break };
            w = &self.swatches[i];
        }
        let of_tint = match &self.swatches[at].value {
            SwatchValue::Tint { base, tint } => Some((base.clone(), *tint)),
            _ => None,
        };
        for w in self.swatches.iter_mut().filter(|w| w.name != merge.into) {
            if let (SwatchValue::Tint { base, tint }, Some((to, of))) = (&mut w.value, &of_tint)
                && gone.contains(base.as_str())
            {
                base.clone_from(to);
                *tint *= of;
            }
            w.map_references(&mut |v| {
                if gone.contains(v.as_str()) {
                    v.clone_from(&merge.into);
                }
            });
        }
        self.remove(&merge.gone);
    }

    /// Takes swatches `names` out of the list and its colour groups. A gradient stop that named
    /// one keeps its colour, and a tint of one becomes a colour of its own.
    pub fn remove(&mut self, names: &[String]) {
        self.replace(names, &BTreeMap::new(), Vec::new());
    }

    /// [`SwatchList::remove`], with the swatches `new` in their stead: a tint based on a key of `to`
    /// is then based on its value. The swatches that go, `new` and the bases change as one, so a new
    /// swatch may have the name of one that goes.
    fn replace(&mut self, names: &[String], to: &BTreeMap<String, String>, new: Vec<Swatch>) {
        let gone: HashSet<&str> = names.iter().map(String::as_str).collect();
        let orphans: Vec<(usize, SwatchValue)> = self
            .swatches
            .iter()
            .enumerate()
            .filter(|(_, w)| !gone.contains(w.name.as_str()))
            .filter(|(_, w)| matches!(&w.value, SwatchValue::Tint { base, .. } if gone.contains(base.as_str()) && !to.contains_key(base)))
            .filter_map(|(i, w)| Some((i, shown_as_color(w, self.swatches, ColorType::Process)?)))
            .collect();
        for (i, value) in orphans {
            self.swatches[i].value = value;
        }
        for w in self.swatches.iter_mut() {
            let SwatchValue::Gradient { gradient } = &mut w.value else { continue };
            for stop in gradient.stops.iter_mut().filter(|s| s.swatch.as_deref().is_some_and(|n| gone.contains(n))) {
                stop.swatch = None;
            }
        }
        self.swatches.retain(|w| !gone.contains(w.name.as_str()));
        for g in self.groups.iter_mut() {
            g.swatches.retain(|w| !gone.contains(w.as_str()));
        }
        for w in self.swatches.iter_mut() {
            if let SwatchValue::Tint { base, .. } = &mut w.value
                && let Some(to) = to.get(base)
            {
                base.clone_from(to);
            }
        }
        self.swatches.extend(new);
        settle_groups(self.swatches, self.mixed_groups);
        refresh_gradient_stops(self.swatches);
    }
}

/// Give gradient stops that name a color swatch that swatch's current color. Stops whose swatch is
/// gone or isn't a color keep the color they have. Whatever changes what a swatch resolves to ends
/// with this: a stop is drawn in the color it holds. Mixed inks get their process color anew too.
pub(crate) fn refresh_gradient_stops(swatches: &mut [Swatch]) {
    refresh_mixed_inks(swatches);
    let by_name: HashMap<&str, &Swatch> = swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
    // The color of a swatch that isn't a gradient, from it, the bases of a tint and the spot inks of a
    // mixed ink alone.
    let color = |name: &str| {
        let mut w = *by_name.get(name)?;
        if matches!(w.value, SwatchValue::Gradient { .. }) {
            return None;
        }
        let mut chain = vec![w.clone()];
        while let SwatchValue::Tint { base, .. } = &w.value
            && chain.len() <= usize::from(designcraft_color::swatch::MAX_TINT_DEPTH)
        {
            w = *by_name.get(base.as_str())?;
            chain.push(w.clone());
        }
        if let Some(mix) = &w.mixed {
            chain.extend(mix.spots().filter_map(|n| by_name.get(n)).map(|w| (*w).clone()));
        }
        resolve(&chain, name, 1.0)
    };
    let mut fresh: Vec<(usize, usize, Color)> = Vec::new();
    for (wi, w) in swatches.iter().enumerate() {
        let SwatchValue::Gradient { gradient } = &w.value else { continue };
        for (si, stop) in gradient.stops.iter().enumerate() {
            if let Some(c) = stop.swatch.as_deref().and_then(&color)
                && c != stop.color
            {
                fresh.push((wi, si, c));
            }
        }
    }
    for (wi, si, c) in fresh {
        if let Some(SwatchValue::Gradient { gradient }) = swatches.get_mut(wi).map(|w| &mut w.value)
            && let Some(stop) = gradient.stops.get_mut(si)
        {
            stop.color = c;
        }
    }
}

/// A list of swatches for new documents made sound: the four special swatches lead it in their
/// usual order (a missing or wrongly defined one as it comes with the application), each name is
/// there once, hidden swatches, tints of nothing and gradients without two stops are left out, a
/// gradient stop that names no swatch of the list is a plain colour, and a mixed ink is in no group and
/// a process colour when its inks don't make one.
pub fn repaired_swatches(list: Vec<Swatch>) -> Vec<Swatch> {
    let sound = |c: &Color| c.to_rgb_uncalibrated().iter().all(|v| v.is_finite());
    let mut out: Vec<Swatch> = default_swatches().into_iter().filter(|w| w.locked).collect();
    let mut seen: HashSet<String> = out.iter().map(|w| w.name.clone()).collect();
    for mut w in list {
        if let Some(own) = out.iter_mut().find(|o| o.locked && o.name == w.name) {
            // Of the special swatches only [Paper] has a colour to edit.
            if let (SwatchValue::Paper { color: own }, SwatchValue::Paper { color }) = (&mut own.value, &w.value)
                && sound(color)
            {
                *own = *color;
            }
            continue;
        }
        let kept = match &w.value {
            SwatchValue::None | SwatchValue::Paper { .. } | SwatchValue::Registration => false,
            SwatchValue::Color { color, .. } => sound(color),
            SwatchValue::Tint { tint, .. } => (0.0..=1.0).contains(tint),
            SwatchValue::Gradient { gradient } => {
                gradient.stops.len() >= 2
                    && gradient.stops.iter().all(|s| sound(&s.color) && [s.offset, s.opacity, s.midpoint].iter().all(|v| v.is_finite()))
            }
        };
        if w.hidden || w.name.is_empty() || !kept || !seen.insert(w.name.clone()) {
            continue;
        }
        w.locked = false;
        w.imported = false;
        out.push(w);
    }
    // Dropping one tint can leave another without its base; `resolve` follows the whole chain.
    let tints_of_nothing: HashSet<String> =
        out.iter().filter(|w| matches!(w.value, SwatchValue::Tint { .. }) && resolve(&out, &w.name, 1.0).is_none()).map(|w| w.name.clone()).collect();
    out.retain(|w| !tints_of_nothing.contains(&w.name));
    let names: HashSet<String> = out.iter().map(|w| w.name.clone()).collect();
    for w in &mut out {
        if let SwatchValue::Gradient { gradient } = &mut w.value {
            for stop in &mut gradient.stops {
                stop.swatch = stop.swatch.take().filter(|n| names.contains(n));
            }
        }
    }
    let spots: HashSet<String> = out.iter().filter(|w| w.is_spot_color()).map(|w| w.name.clone()).collect();
    for w in &mut out {
        if let Some(mix) = &mut w.mixed {
            mix.group = None;
            if mix.check(&|n| spots.contains(n)).is_err() {
                w.mixed = None;
            }
        }
    }
    refresh_gradient_stops(&mut out);
    out
}

impl Document {
    pub fn swatch_list(&mut self) -> SwatchList<'_> {
        SwatchList { swatches: &mut self.swatches, groups: &mut self.color_groups, mixed_groups: &mut self.mixed_ink_groups }
    }

    /// Points what names the swatches `to`'s keys, outside the swatch list and the Ink Manager, at
    /// its values.
    fn repoint(&mut self, to: &BTreeMap<String, String>) {
        self.map_swatch_refs_at(&mut |site, v| {
            if !matches!(site, SwatchSite::Swatch | SwatchSite::ColorGroup | SwatchSite::MixedInkGroup | SwatchSite::Ink)
                && let Some(new) = to.get(v.as_str())
            {
                v.clone_from(new);
            }
        });
    }

    /// Whether swatch `name` is a spot ink flagged as varnish ([`crate::InkSettings::varnish`]).
    pub fn is_varnish(&self, name: &str) -> bool {
        self.inks.settings(name).is_some_and(|s| s.varnish) && self.swatch(name).is_some_and(is_spot_ink)
    }

    /// The settings of ink `name`, the defaults when it has none, with the varnish flag only where it counts
    /// ([`Document::is_varnish`]).
    pub fn ink_settings(&self, name: &str) -> crate::InkSettings {
        let stored = self.inks.settings(name).cloned().unwrap_or_else(|| crate::InkSettings::named(name));
        crate::InkSettings { varnish: self.is_varnish(name), ..stored }
    }

    /// Takes the inks of the swatches `gone` out of the Ink Manager; an ink printed on one of
    /// their plates prints on the plate `to` names, or on its own.
    fn drop_inks(&mut self, gone: &HashSet<&str>, to: impl Fn(&str) -> Option<String>) {
        let spots: HashSet<String> =
            self.swatches.iter().filter(|w| gone.contains(w.name.as_str()) && is_spot_ink(w)).map(|w| w.name.clone()).collect();
        self.inks.inks.retain(|s| !spots.contains(&s.name));
        self.inks.to_process.retain(|n| !gone.contains(n.as_str()));
        let aliases = std::mem::take(&mut self.inks.aliases);
        self.inks.aliases = aliases
            .into_iter()
            .filter(|(ink, _)| !gone.contains(ink.as_str()))
            .filter_map(|(ink, plate)| {
                let plate = if gone.contains(plate.as_str()) && !crate::is_process_ink(&plate) { to(&plate)? } else { plate };
                (ink != plate).then_some((ink, plate))
            })
            .collect();
    }

    /// Deletes swatches `names`; unknown names are skipped. What uses one that is in use, not
    /// counting the other swatches deleted with it, takes `replacement`, and without one the whole
    /// call is refused. A gradient stop keeps the colour it shows. Text nested deeper than
    /// [`Document::map_swatch_refs`] reaches keeps the deleted name, so the caller refuses it first.
    ///
    /// A mixed ink holds a deleted spot ink's replacement in its place, with the same percentage: a spot
    /// swatch, or a process ink by name when nothing but mixed inks uses the spot. With
    /// [`SwatchReplacement::Unnamed`] it holds the process inks nearest to the spot. One that is left
    /// without a spot ink becomes a process colour.
    pub fn delete_swatches(&mut self, names: &[String], replacement: Option<&SwatchReplacement>) -> Result<SwatchDeletion, String> {
        let names: Vec<String> = known_once(names, |n| self.swatch(n).is_some()).into_iter().cloned().collect();
        let gone: HashSet<&str> = names.iter().map(String::as_str).collect();
        if self.swatches.iter().any(|w| w.locked && gone.contains(w.name.as_str())) {
            return Err("special swatches can't be deleted".into());
        }
        if names.is_empty() {
            return Ok(SwatchDeletion::default());
        }
        let mut uses = self.swatch_usages(&names);
        for u in &mut uses {
            u.tint_bases.retain(|n| !gone.contains(n.as_str()));
            u.mixes.retain(|n| !gone.contains(n.as_str()));
        }
        if let Some(u) = uses.iter().find(|u| u.placed) {
            return Err(format!("`{}` is used by a placed graphic; remove the graphic first.", u.name));
        }
        if let Some(u) = uses.iter().find(|u| u.in_use())
            && replacement.is_none()
        {
            return Err(format!("`{}` is in use; give replaceWith or unnamed", u.name));
        }
        let used: Vec<&str> = uses.iter().filter(|u| u.is_named()).map(|u| u.name.as_str()).collect();
        let mixes: Vec<String> = uses.iter().flat_map(|u| u.mixes.iter().cloned()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
        let spots: BTreeMap<String, Color> = self
            .swatches
            .iter()
            .filter(|w| gone.contains(w.name.as_str()) && w.is_spot_color())
            .filter_map(|w| Some((w.name.clone(), resolve(std::slice::from_ref(w), &w.name, 1.0)?)))
            .collect();
        let for_mixes = if mixes.is_empty() { crate::InkReplacement::Process } else { self.mixed_replacement(replacement, &spots, &mixes)? };
        // A process ink is no swatch: it can replace a spot ink in mixed inks alone.
        let only_mixes = !mixes.is_empty() && used.is_empty();
        if let Some(SwatchReplacement::Swatch(to)) = replacement
            && !(only_mixes && self.swatch(to).is_none())
        {
            let w = self.swatch(to).filter(|w| !gone.contains(w.name.as_str())).ok_or_else(|| format!("no swatch `{to}` to replace with"))?;
            if uses.iter().any(|u| !u.tint_bases.is_empty()) && !w.is_base_color() {
                return Err("a tint's replacement must be a colour swatch".into());
            }
        }

        // Before the unnamed mixed inks are made: they are to hold no deleted ink either.
        let kept: HashSet<&str> = if replacement == Some(&SwatchReplacement::Unnamed) { used.iter().copied().collect() } else { HashSet::new() };
        let converted = self.replace_mixed_spots(&spots, &for_mixes, &|n| !gone.contains(n) || kept.contains(n));

        let mut new = Vec::new();
        let mut replaced: BTreeMap<String, String> = BTreeMap::new();
        for name in used {
            let to = match replacement {
                Some(SwatchReplacement::Swatch(to)) => to.clone(),
                _ => self.unnamed_like(name, &gone, &mut new),
            };
            replaced.insert(name.to_string(), to);
        }
        // New objects are drawn with a deleted swatch's replacement; one nothing else used gives
        // way to the colours a new document has.
        let factory = NewObjectColors::default();
        let own = &mut self.settings.new_object;
        for (slot, factory) in [(&mut own.fill, factory.fill), (&mut own.stroke, factory.stroke), (&mut own.gap_swatch, factory.gap_swatch)] {
            if gone.contains(slot.as_str()) && !replaced.contains_key(slot.as_str()) {
                *slot = match replacement {
                    Some(SwatchReplacement::Swatch(to)) if self.swatches.iter().any(|w| w.name == *to) => to.clone(),
                    _ => factory,
                };
            }
        }
        let spot = |n: &str| self.swatch(n).is_some_and(is_spot_ink);
        let plates: BTreeMap<String, String> = match replacement {
            Some(SwatchReplacement::Swatch(to)) if spot(to) => names.iter().map(|n| (n.clone(), to.clone())).collect(),
            _ => BTreeMap::new(),
        };
        self.drop_inks(&gone, |n| plates.get(n).cloned());
        if !replaced.is_empty() {
            self.repoint(&replaced);
        }
        for w in &mut new {
            // A stop of a kept gradient that named a deleted swatch.
            if let SwatchValue::Gradient { gradient } = &mut w.value {
                gradient.stops.iter_mut().filter(|s| s.swatch.as_deref().is_some_and(|n| gone.contains(n))).for_each(|s| s.swatch = None);
            }
        }
        self.swatch_list().replace(&names, &replaced, new);
        let converted = converted.into_iter().filter(|n| self.swatch(n).is_some()).collect();
        Ok(SwatchDeletion { deleted: names, replaced, converted })
    }

    /// The name of the unnamed colour that looks as swatch `name` does: a hidden swatch the
    /// document has, or one added to `new`. A spot colour becomes the process colour it is shown
    /// as, a tint the colour it resolves to. A mixed ink stays one, in no group.
    fn unnamed_like(&self, name: &str, gone: &HashSet<&str>, new: &mut Vec<Swatch>) -> String {
        let Some(w) = self.swatch(name) else { return NONE.into() };
        let mixed = w.mixed.as_ref().map(|m| MixedInk::new(m.parts.clone()));
        let (value, base) = match (&mixed, &w.value) {
            (Some(mix), value) => (value.clone(), mix.parts_name()),
            (None, SwatchValue::Gradient { .. }) => (w.value.clone(), "New Gradient Swatch".to_string()),
            _ => match shown_as_color(w, &self.swatches, ColorType::Process) {
                Some(SwatchValue::Color { color, color_type }) => (SwatchValue::Color { color, color_type }, value_name(color)),
                _ => return NONE.into(),
            },
        };
        let kept = || self.swatches.iter().filter(move |w| !gone.contains(w.name.as_str()));
        let made = Swatch { name: String::new(), value, locked: false, named: false, hidden: true, overprint: false, imported: false, mixed };
        if let Some(same) = kept().filter(|w| w.hidden).chain(new.iter()).find(|w| w.same_definition(&made)) {
            return same.name.clone();
        }
        let name = Styles::unique_name(|n| kept().chain(new.iter()).any(|w| w.name == n), &base);
        new.push(Swatch { name: name.clone(), ..made });
        name
    }

    /// Merges swatches `names` into `into`, or into the first of them: everything that names one
    /// of the others names the one that stays. The Ink Manager's settings of a merged spot ink
    /// pass to the one that stays when it is a spot ink without any, but not that it is a varnish:
    /// the ink that stays is still the ink it was. A mixed ink that holds a merged spot ink holds the one
    /// that stays when that is a spot ink, else the process inks nearest to it.
    pub fn merge_swatches(&mut self, names: &[String], into: Option<&str>) -> Result<SwatchMerge, String> {
        let merge = self.swatch_list().plan_merge(names, into)?;
        let gone: HashSet<&str> = merge.gone.iter().map(String::as_str).collect();
        let spots: BTreeMap<String, Color> = self
            .swatches
            .iter()
            .filter(|w| gone.contains(w.name.as_str()) && w.is_spot_color())
            .filter_map(|w| Some((w.name.clone(), resolve(std::slice::from_ref(w), &w.name, 1.0)?)))
            .collect();
        let mixes: Vec<String> = spots.keys().flat_map(|n| self.mixed_inks_with(n)).collect();
        if !mixes.is_empty() {
            let into = SwatchReplacement::Swatch(merge.into.clone());
            let to = if self.is_spot_swatch(&merge.into) { &into } else { &SwatchReplacement::Unnamed };
            let to = self.mixed_replacement(Some(to), &spots, &mixes)?;
            self.replace_mixed_spots(&spots, &to, &|_| true);
        }
        let stays_spot = self.swatch(&merge.into).is_some_and(is_spot_ink);
        let settings = merge
            .gone
            .iter()
            .filter(|n| stays_spot && self.inks.settings(&merge.into).is_none() && self.swatch(n).is_some_and(is_spot_ink))
            .find_map(|n| self.inks.settings(n).cloned());
        self.drop_inks(&gone, |_| stays_spot.then(|| merge.into.clone()));
        if let Some(settings) = settings {
            self.inks.set(&merge.into, |s| *s = crate::InkSettings { name: merge.into.clone(), varnish: false, ..settings });
        }
        self.repoint(&merge.gone.iter().map(|n| (n.clone(), merge.into.clone())).collect());
        self.swatch_list().merge(&merge);
        Ok(merge)
    }
}
