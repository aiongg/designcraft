//! Mixed inks in a document: the groups that hold some of them, and what happens to them when a spot
//! ink they are made of goes. [`MixedInk::group`] says which group a swatch is in;
//! [`MixedInkGroup::children`] puts a group's swatches in order. A document that breaks this is used
//! as it is until its swatches are next changed.

use std::collections::{BTreeMap, HashMap, HashSet};

use designcraft_color::mixed::{
    GroupInk, GroupPlan, InkPart, InkRef, MixFault, MixedInk, MixedInkGroup, ProcessInk, SeriesFault, check_inks, fold_inks, plan_group,
    process_equivalent, whole_tenths,
};
use designcraft_color::{Color, Swatch, SwatchValue};

use crate::{Document, Styles, SwatchDeletion, SwatchReplacement};

/// What takes the place of a spot ink in the mixed inks that hold it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InkReplacement {
    /// Another ink, with the percentage of the one that goes.
    Ink(InkRef),
    /// The process inks nearest to it.
    Process,
}

/// One change to an ink of a mixed ink group ([`Document::edit_mixed_ink_group`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupInkEdit {
    pub ink: InkRef,
    pub replace_with: Option<InkRef>,
    pub include: Option<bool>,
}

/// The colour of spot swatch `name`.
fn spot_of(by_name: &HashMap<&str, &Swatch>, name: &str) -> Option<Color> {
    let w = by_name.get(name).filter(|w| w.is_spot_color())?;
    if let SwatchValue::Color { color, .. } = w.value { Some(color) } else { None }
}

/// The colours of the spot swatches in `swatches`, by name.
fn spot_colors(swatches: &[Swatch]) -> HashMap<String, Color> {
    let by_name: HashMap<&str, &Swatch> = swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
    by_name.keys().filter_map(|n| Some((n.to_string(), spot_of(&by_name, n)?))).collect()
}

/// Gives every mixed ink the process colour that is nearest to it now.
pub(crate) fn refresh_mixed_inks(swatches: &mut [Swatch]) {
    if swatches.iter().all(|w| w.mixed.is_none()) {
        return;
    }
    let spots = spot_colors(swatches);
    for w in swatches.iter_mut() {
        if let Some(mix) = &w.mixed {
            w.value = Swatch::color("", mix.as_process(&|name| spots.get(name).copied())).value;
        }
    }
}

/// Makes the groups' lists of children hold the swatches that name the group, each once: those in the
/// list in its order, the others after them. A group without swatches goes, and a swatch that names no
/// group stands alone.
pub(crate) fn settle_groups(swatches: &mut [Swatch], groups: &mut Vec<MixedInkGroup>) {
    if groups.is_empty() && swatches.iter().all(|w| w.mixed.as_ref().is_none_or(|m| m.group.is_none())) {
        return;
    }
    let mut members: HashMap<String, Vec<String>> = HashMap::new();
    for w in swatches.iter() {
        if let Some(group) = w.mixed.as_ref().and_then(|m| m.group.as_ref()) {
            members.entry(group.clone()).or_default().push(w.name.clone());
        }
    }
    groups.retain_mut(|g| {
        let Some(own) = members.remove(&g.name) else { return false };
        let mut left: HashSet<&str> = own.iter().map(String::as_str).collect();
        g.children.retain(|n| left.remove(n.as_str()));
        g.children.extend(own.iter().filter(|n| left.contains(n.as_str())).cloned());
        true
    });
    for w in swatches.iter_mut() {
        if let Some(mix) = &mut w.mixed
            && mix.group.as_ref().is_some_and(|g| members.contains_key(g))
        {
            mix.group = None;
        }
    }
}

/// `mix` without spot ink `name`, whose colour is `color`: the process inks nearest to it are laid over
/// the process inks the mix has. The inks that `color` is made of are included from then on.
fn without_spot(mix: &mut MixedInk, name: &str, color: &Color) {
    let of_spot = |p: &InkPart| matches!(&p.ink, InkRef::Spot(n) if n == name);
    let Some(gone) = mix.parts.iter().find(|p| of_spot(p)).cloned() else { return };
    mix.parts.retain(|p| !of_spot(p));
    if !gone.included {
        return;
    }
    let amount = if gone.percent.is_finite() { (gone.percent / 100.0).clamp(0.0, 1.0) } else { 0.0 };
    for (p, full) in ProcessInk::ALL.into_iter().zip(process_equivalent(color)) {
        if full <= 0.0 {
            continue;
        }
        let ink = InkRef::Process(p);
        let under = mix.amounts(1.0).filter(|(i, _)| **i == ink).map(|(_, v)| v).sum::<f32>();
        let [v, ..] = fold_inks([under; 4], [full * amount; 4]);
        let part = InkPart::new(ink, whole_tenths(f64::from(v) * 100.0));
        match mix.parts.iter_mut().find(|q| q.ink == part.ink) {
            Some(q) => *q = part,
            None => mix.parts.push(part),
        }
    }
}

impl Document {
    /// Whether `name` is a spot swatch, which a mixed ink can hold.
    pub fn is_spot_swatch(&self, name: &str) -> bool {
        self.swatch(name).is_some_and(Swatch::is_spot_color)
    }

    pub fn mixed_ink_group(&self, name: &str) -> Option<&MixedInkGroup> {
        self.mixed_ink_groups.iter().find(|g| g.name == name)
    }

    /// The group swatch `name` belongs to.
    pub fn mixed_ink_group_of(&self, name: &str) -> Option<&MixedInkGroup> {
        self.mixed_ink_group(self.swatch(name)?.mixed.as_ref()?.group.as_ref()?)
    }

    /// The swatches of mixed ink group `name` in its order, each once: those that name the group, the ones
    /// its list lacks last.
    pub fn mixed_ink_children(&self, name: &str) -> Vec<String> {
        let by_name: HashMap<&str, &Swatch> = self.swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
        let belongs = |n: &str| by_name.get(n).is_some_and(|w| w.mixed.as_ref().is_some_and(|m| m.group.as_deref() == Some(name)));
        let mut seen = HashSet::new();
        let children = self.mixed_ink_group(name).map_or(&[][..], |g| g.children.as_slice());
        let own = self.swatches.iter().map(|w| &w.name);
        children.iter().chain(own).filter(|n| belongs(n) && seen.insert(n.as_str())).cloned().collect()
    }

    /// The mixed inks that hold spot ink `name`, included or not.
    pub fn mixed_inks_with(&self, name: &str) -> Vec<String> {
        self.swatches.iter().filter(|w| w.mixed.as_ref().is_some_and(|m| m.uses_spot(name))).map(|w| w.name.clone()).collect()
    }

    /// Takes the mixed ink off swatches of a damaged file that are something else: special swatches,
    /// tints and gradients.
    pub fn repair_mixed_inks(&mut self) {
        for w in &mut self.swatches {
            if w.mixed.is_some() && (w.locked || w.is_special() || !matches!(w.value, SwatchValue::Color { .. })) {
                w.mixed = None;
            }
        }
    }

    /// Sets mixed inks right after swatches came in from another document one by one: one that holds a
    /// spot ink this document lacks becomes the process colour it came with, and groups that didn't come
    /// are left.
    pub fn settle_mixed_inks(&mut self) {
        if self.swatches.iter().all(|w| w.mixed.is_none()) {
            return;
        }
        let spots = spot_colors(&self.swatches);
        for w in &mut self.swatches {
            if w.mixed.as_ref().is_some_and(|m| m.spots().any(|n| !spots.contains_key(n))) {
                w.mixed = None;
            }
        }
        self.refresh_gradient_stops();
    }

    /// Turns mixed inks `names` into the process colours nearest to them, which leaves their group. The
    /// others among `names` are skipped. `spot` gives the colour a spot ink prints as. Returns the
    /// swatches converted.
    pub fn convert_mixed_inks(&mut self, names: &[String], spot: &dyn Fn(&str) -> Option<Color>) -> Vec<String> {
        let wanted: HashSet<&str> = names.iter().map(String::as_str).collect();
        let mut done = Vec::new();
        for w in self.swatches.iter_mut().filter(|w| wanted.contains(w.name.as_str())) {
            if let Some(mix) = w.mixed.take() {
                w.value = Swatch::color("", mix.as_process(spot)).value;
                done.push(w.name.clone());
            }
        }
        if !done.is_empty() {
            self.refresh_gradient_stops();
        }
        done
    }

    /// Why the mixed inks among `mixes` can't take `to` for spot ink `gone`: one has that ink already.
    fn check_ink_swap(&self, mixes: &[String], gone: &str, to: &InkRef) -> Result<(), String> {
        let holds = |name: &&String| {
            let mix = self.swatch(name).and_then(|w| w.mixed.as_ref());
            mix.is_some_and(|m| m.uses_spot(gone) && m.parts.iter().any(|p| p.ink == *to))
        };
        match mixes.iter().find(holds) {
            Some(name) => Err(format!("`{name}` already uses `{}`", to.name())),
            None => Ok(()),
        }
    }

    /// Takes the spot inks `gone`, by name and with their colours, out of the mixed inks that `among`
    /// picks and out of the mixed ink groups. A mixed ink left without a spot ink, or with one ink,
    /// becomes a process colour, and one of a group takes the whole group with it. Returns the swatches
    /// that did.
    ///
    /// The caller has checked that no mixed ink holds the replacement already.
    pub(crate) fn replace_mixed_spots(
        &mut self,
        gone: &BTreeMap<String, Color>,
        to: &InkReplacement,
        among: &dyn Fn(&str) -> bool,
    ) -> Vec<String> {
        let mut colors = spot_colors(&self.swatches);
        colors.extend(gone.iter().map(|(n, c)| (n.clone(), *c)));
        let mut changed: HashSet<String> = HashSet::new();
        for w in self.swatches.iter_mut().filter(|w| among(&w.name)) {
            let Some(mix) = &mut w.mixed else { continue };
            for (name, color) in gone {
                if !mix.uses_spot(name) {
                    continue;
                }
                changed.insert(w.name.clone());
                match to {
                    InkReplacement::Process => without_spot(mix, name, color),
                    InkReplacement::Ink(to) => {
                        mix.parts.iter_mut().filter(|p| matches!(&p.ink, InkRef::Spot(n) if n == name)).for_each(|p| p.ink.clone_from(to));
                    }
                }
            }
        }
        if changed.is_empty() {
            return Vec::new();
        }
        let mut lost: HashSet<String> = HashSet::new();
        for group in &mut self.mixed_ink_groups {
            let was = group.inks.len();
            for name in gone.keys() {
                match to {
                    InkReplacement::Process => group.inks.retain(|i| !matches!(&i.ink, InkRef::Spot(n) if n == name)),
                    InkReplacement::Ink(to) => {
                        group.inks.iter_mut().filter(|i| matches!(&i.ink, InkRef::Spot(n) if n == name)).for_each(|i| i.ink.clone_from(to));
                    }
                }
            }
            if group.inks.len() < was
                && let Some(mix) = self
                    .swatches
                    .iter()
                    .filter(|w| changed.contains(&w.name))
                    .filter_map(|w| w.mixed.as_ref())
                    .find(|m| m.group.as_ref() == Some(&group.name))
            {
                // The process inks the spot ink was folded into are the group's too.
                for part in &mix.parts {
                    match group.inks.iter_mut().find(|i| i.ink == part.ink) {
                        Some(ink) => ink.included = part.included,
                        None => group.inks.push(GroupInk {
                            ink: part.ink.clone(),
                            included: part.included,
                            initial: part.percent,
                            repeat: 0,
                            increment: 0.0,
                        }),
                    }
                }
            }
        }
        let mut convert: Vec<String> = Vec::new();
        for w in &self.swatches {
            let Some(mix) = w.mixed.as_ref().filter(|_| changed.contains(&w.name)) else { continue };
            // Only which inks there are counts here, not how many or whether a file held them soundly.
            let broken = matches!(check_inks(mix.parts.iter().map(|p| (&p.ink, p.included)), &|_| true), Err(MixFault::TooFew | MixFault::NoSpot));
            if broken {
                convert.push(w.name.clone());
                lost.extend(mix.group.clone());
            }
        }
        for w in &self.swatches {
            if let Some(group) = w.mixed.as_ref().and_then(|m| m.group.as_ref())
                && lost.contains(group)
                && !convert.contains(&w.name)
            {
                convert.push(w.name.clone());
            }
        }
        self.convert_mixed_inks(&convert, &|name| colors.get(name).copied())
    }

    /// Takes spot swatch `name` out of the mixed inks that hold it, before it stops being a spot ink:
    /// they take the process inks nearest to it. Returns the mixed inks that became process colours
    /// ([`Document::replace_mixed_spots`]).
    pub fn take_out_of_mixed_inks(&mut self, name: &str) -> Vec<String> {
        let Some(color) = spot_colors(&self.swatches).remove(name) else { return Vec::new() };
        self.replace_mixed_spots(&BTreeMap::from([(name.to_string(), color)]), &InkReplacement::Process, &|_| true)
    }

    /// What `replacement` puts in place of the deleted swatches in mixed inks, checked: a spot swatch
    /// that stays, or a process ink. `mixes` are the mixed inks that stay.
    pub(crate) fn mixed_replacement(
        &self,
        replacement: Option<&SwatchReplacement>,
        gone: &BTreeMap<String, Color>,
        mixes: &[String],
    ) -> Result<InkReplacement, String> {
        let Some(SwatchReplacement::Swatch(to)) = replacement else { return Ok(InkReplacement::Process) };
        let ink = match self.swatch(to) {
            Some(w) if w.is_spot_color() => InkRef::Spot(to.clone()),
            Some(_) => return Err("a mixed ink's replacement must be a spot swatch or a process ink".into()),
            None => ProcessInk::named(to).map(InkRef::Process).ok_or_else(|| format!("no swatch `{to}` to replace with"))?,
        };
        for name in gone.keys() {
            self.check_ink_swap(mixes, name, &ink)?;
        }
        // Two inks of one mixed ink would both become `ink`.
        let twice = |n: &&String| self.swatch(n).and_then(|w| w.mixed.as_ref()).is_some_and(|m| m.spots().filter(|s| gone.contains_key(*s)).count() > 1);
        if let Some(name) = mixes.iter().find(twice) {
            return Err(format!("`{name}` would use `{}` twice", ink.name()));
        }
        Ok(InkReplacement::Ink(ink))
    }

    /// Adds mixed ink group `name` and the swatches its series make, after the others. Returns their
    /// names and whether a percentage was limited to 100.
    pub fn add_mixed_ink_group(&mut self, name: &str, inks: Vec<GroupInk>, cap: bool) -> Result<(Vec<String>, bool), String> {
        let (GroupPlan { mixes, capped }, names) = self.plan_mixed_ink_group(name, &inks, cap)?;
        for (n, parts) in names.iter().zip(mixes) {
            let mixed = Some(MixedInk { parts, group: Some(name.to_string()) });
            self.swatches.push(Swatch { mixed, ..Swatch::color(n, Color::WHITE) });
        }
        self.mixed_ink_groups.push(MixedInkGroup { name: name.to_string(), inks, children: names.clone() });
        self.refresh_gradient_stops();
        Ok((names, capped))
    }

    /// What [`Document::add_mixed_ink_group`] would add, checked: the inks of each swatch, and their
    /// names.
    pub fn plan_mixed_ink_group(&self, name: &str, inks: &[GroupInk], cap: bool) -> Result<(GroupPlan, Vec<String>), String> {
        if name.trim().is_empty() {
            return Err("a mixed ink group needs a name".into());
        }
        if self.mixed_ink_group(name).is_some() {
            return Err(format!("a mixed ink group named `{name}` exists"));
        }
        let plan = plan_group(inks, cap, &|n| self.is_spot_swatch(n)).map_err(|e: SeriesFault| e.to_string())?;
        let mut taken: HashSet<String> = self.swatches.iter().map(|w| w.name.clone()).collect();
        let names = (1..=plan.mixes.len())
            .map(|n| {
                let name = Styles::unique_name(|n| taken.contains(n), &MixedInkGroup::child_name(name, n));
                taken.insert(name.clone());
                name
            })
            .collect();
        Ok((plan, names))
    }

    /// The first "<group> Swatch <n>" that no swatch has, for a swatch added to `group`.
    pub fn next_child_name(&self, group: &str) -> String {
        let taken: HashSet<&str> = self.swatches.iter().map(|w| w.name.as_str()).collect();
        let first = self.mixed_ink_children(group).len() + 1;
        (first..usize::MAX).map(|n| MixedInkGroup::child_name(group, n)).find(|n| !taken.contains(n.as_str())).unwrap_or_default()
    }

    /// The inks of a swatch of `group` with the percentages `given`: those given take theirs, the
    /// others `rest`'s, or none. An ink the group doesn't include can't be given.
    pub fn parts_in_group(&self, group: &MixedInkGroup, given: &[InkPart], rest: Option<&MixedInk>) -> Result<Vec<InkPart>, String> {
        let included = |ink: &InkRef| group.inks.iter().any(|i| i.included && i.ink == *ink);
        if let Some(p) = given.iter().find(|p| !included(&p.ink)) {
            return Err(format!("`{}` isn't an ink of this group", p.ink.name()));
        }
        let mut seen = HashSet::new();
        if let Some(p) = given.iter().find(|p| !seen.insert(&p.ink)) {
            return Err(MixFault::Twice(p.ink.name().to_string()).to_string());
        }
        if given.iter().any(|p| !(0.0..=100.0).contains(&p.percent)) {
            return Err(MixFault::Percent.to_string());
        }
        let percent = |ink: &InkRef| {
            let own = rest.into_iter().flat_map(|m| &m.parts);
            given.iter().chain(own).find(|p| p.ink == *ink).map_or(0.0, |p| p.percent)
        };
        Ok(group.inks.iter().map(|i| InkPart { ink: i.ink.clone(), percent: percent(&i.ink), included: i.included }).collect())
    }

    /// Changes the inks of mixed ink group `name` in all its swatches, which keep their percentages, and
    /// its name to `to`.
    pub fn edit_mixed_ink_group(&mut self, name: &str, to: Option<&str>, edits: &[GroupInkEdit]) -> Result<(), String> {
        let mut group = self.mixed_ink_group(name).cloned().ok_or_else(|| format!("no mixed ink group `{name}`"))?;
        if let Some(to) = to.filter(|to| *to != name) {
            if to.trim().is_empty() {
                return Err("a mixed ink group needs a name".into());
            }
            if self.mixed_ink_group(to).is_some() {
                return Err(format!("a mixed ink group named `{to}` exists"));
            }
            group.name = to.to_string();
        }
        let mut renamed: Vec<(InkRef, InkRef)> = Vec::new();
        let mut at_ink = HashSet::new();
        for e in edits {
            let at = self
                .mixed_ink_group(name)
                .and_then(|g| g.inks.iter().position(|i| i.ink == e.ink))
                .ok_or_else(|| format!("`{}` isn't an ink of this group", e.ink.name()))?;
            if !at_ink.insert(at) {
                return Err(MixFault::Twice(e.ink.name().to_string()).to_string());
            }
            let Some(ink) = group.inks.get_mut(at) else { continue };
            if let Some(on) = e.include {
                ink.included = on;
            }
            if let Some(new) = e.replace_with.as_ref().filter(|new| **new != e.ink) {
                if let InkRef::Spot(n) = new
                    && !self.is_spot_swatch(n)
                {
                    return Err(MixFault::NotSpot(n.clone()).to_string());
                }
                ink.ink.clone_from(new);
                renamed.push((e.ink.clone(), new.clone()));
            }
        }
        // Checked on the outcome, so that one call can swap two inks.
        let mut seen = HashSet::new();
        if let Some(i) = group.inks.iter().find(|i| !seen.insert(&i.ink)) {
            return Err(format!("`{}` is already in the group", i.ink.name()));
        }
        // An ink whose spot swatch a damaged file lacks doesn't stand in the way of an edit.
        if check_inks(group.inks.iter().map(|i| (&i.ink, i.included)), &|_| true).is_err_and(|e| e != MixFault::TooMany) {
            return Err("a mixed ink group needs two inks, one of them a spot ink".into());
        }
        for w in &mut self.swatches {
            let Some(mix) = w.mixed.as_mut().filter(|m| m.group.as_deref() == Some(name)) else { continue };
            for part in &mut mix.parts {
                if let Some((_, new)) = renamed.iter().find(|(old, _)| *old == part.ink) {
                    part.ink.clone_from(new);
                }
                if let Some(ink) = group.inks.iter().find(|i| i.ink == part.ink) {
                    part.included = ink.included;
                }
            }
            mix.group = Some(group.name.clone());
        }
        if let Some(g) = self.mixed_ink_groups.iter_mut().find(|g| g.name == name) {
            *g = group;
        }
        self.refresh_gradient_stops();
        Ok(())
    }

    /// Deletes the swatches `names` and those of the mixed ink groups `groups`, as
    /// [`Document::delete_swatches`] does. An unknown group is refused.
    pub fn delete_swatches_and_groups(
        &mut self,
        names: &[String],
        groups: &[String],
        replacement: Option<&SwatchReplacement>,
    ) -> Result<SwatchDeletion, String> {
        let mut all = names.to_vec();
        for group in groups {
            if self.mixed_ink_group(group).is_none() {
                return Err(format!("no mixed ink group `{group}`"));
            }
            all.extend(self.mixed_ink_children(group));
        }
        let done = self.delete_swatches(&all, replacement)?;
        // One that a damaged file gives no swatches is not deleted with them.
        self.mixed_ink_groups.retain(|g| !groups.contains(&g.name));
        Ok(done)
    }
}
