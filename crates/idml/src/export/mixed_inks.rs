//! Mixed inks and their groups in `Graphic.xml`. A `MixedInk` lists its inks and a percentage for each. A
//! `MixedInkGroup` lists inks alone, and its swatches name it as their `BaseColor`: there is no place for an
//! ink that is off or for the series a group was made with.

use std::collections::{HashMap, HashSet};

use craft_xml::El;
use designcraft_color::mixed::check_inks;
use designcraft_color::{InkPart, InkRef, MixedInk};

use super::{Document, Ex, SwatchValue, escape_id, num};

struct GroupOut<'a> {
    id: String,
    name: &'a str,
    inks: Vec<&'a InkRef>,
    /// Its swatches, in the group's order.
    children: Vec<&'a str>,
}

/// The mixed inks and groups of a document as IDML can hold them.
#[derive(Default)]
pub(crate) struct Mixes<'a> {
    /// Swatch → the inks it prints with.
    inks: HashMap<&'a str, Vec<InkPart>>,
    groups: Vec<GroupOut<'a>>,
    /// Swatch → where its group is in `groups`.
    group_of: HashMap<&'a str, usize>,
    /// Mixed inks and groups that lose something: inks that are off or that the document lacks, the
    /// group's series, or the group itself.
    pub(crate) reduced: usize,
    /// Mixed inks a file broke, written as process colours.
    pub(crate) as_process: usize,
}

/// A row of the Swatches panel.
pub(super) enum Row<'a> {
    /// A mixed ink group, by its place.
    Group(usize),
    Swatch(&'a str),
}

impl<'a> Mixes<'a> {
    pub(crate) fn of(d: &'a Document) -> Self {
        let mut out = Mixes::default();
        if d.mixed_ink_groups.is_empty() && d.swatches.iter().all(|w| w.mixed.is_none()) {
            return out;
        }
        let spots: HashSet<&str> = d.swatches.iter().filter(|w| w.is_spot_color()).map(|w| w.name.as_str()).collect();
        let known = |ink: &InkRef| !ink.is_spot() || spots.contains(ink.name());
        let mut names: HashSet<&str> = d.mixed_ink_groups.iter().map(|g| g.name.as_str()).collect();
        let mut members: HashMap<&str, Vec<&str>> = HashMap::new();
        for w in d.swatches.iter().filter(|w| !w.is_special() && matches!(w.value, SwatchValue::Color { .. })) {
            let Some(mix) = &w.mixed else { continue };
            let parts = mix.parts.iter().filter(|p| p.included && known(&p.ink)).cloned().collect();
            let written = MixedInk::new(parts);
            if written.check(&|_| true).is_err() {
                out.as_process += 1;
                continue;
            }
            let group = mix.group.as_deref().filter(|g| names.contains(g));
            // The group answers for its inks that are off.
            let lost = mix.parts.iter().any(|p| !known(&p.ink) || (group.is_none() && !p.included));
            out.reduced += usize::from(lost);
            if out.inks.insert(&w.name, written.parts).is_none()
                && let Some(group) = group
            {
                members.entry(group).or_default().push(&w.name);
            }
        }
        for g in &d.mixed_ink_groups {
            // Of two groups with one name, the first has the swatches.
            let own = if names.remove(g.name.as_str()) { members.remove(g.name.as_str()) } else { None };
            let inks: Vec<&InkRef> = g.inks.iter().filter(|i| i.included && known(&i.ink)).map(|i| &i.ink).collect();
            let own = own.filter(|_| check_inks(inks.iter().map(|i| (*i, true)), &|_| true).is_ok());
            let series = g.inks.iter().any(|i| i.repeat > 0 || i.increment != 0.0);
            out.reduced += usize::from(own.is_none() || inks.len() < g.inks.len() || series);
            let Some(own) = own else { continue };
            let mut left: HashSet<&str> = own.iter().copied().collect();
            let mut children: Vec<&str> = g.children.iter().map(String::as_str).filter(|n| left.remove(n)).collect();
            children.extend(own.iter().filter(|n| left.contains(*n)));
            out.group_of.extend(children.iter().map(|n| (*n, out.groups.len())));
            out.groups.push(GroupOut { id: format!("MixedInkGroup/{}", escape_id(&g.name)), name: &g.name, inks, children });
        }
        out
    }

    /// Whether swatch `name` is written as a `MixedInk`.
    pub(super) fn writes(&self, name: &str) -> bool {
        self.inks.contains_key(name)
    }

    pub(super) fn group_id(&self, at: usize) -> Option<&str> {
        self.groups.get(at).map(|g| g.id.as_str())
    }

    /// The document's swatches in order, a group and all its swatches where the first of them is.
    pub(super) fn rows(&self, d: &'a Document) -> Vec<Row<'a>> {
        let mut rows = Vec::with_capacity(d.swatches.len() + self.groups.len());
        let mut done = HashSet::new();
        for w in &d.swatches {
            let Some(&at) = self.group_of.get(w.name.as_str()) else {
                rows.push(Row::Swatch(&w.name));
                continue;
            };
            if done.insert(at)
                && let Some(group) = self.groups.get(at)
            {
                rows.push(Row::Group(at));
                rows.extend(group.children.iter().copied().map(Row::Swatch));
            }
        }
        rows
    }
}

/// An ink's name as an `Ink` gives it.
fn ink_name(ink: &InkRef) -> String {
    match ink {
        InkRef::Process(p) => format!("$ID/Process {}", p.name()),
        InkRef::Spot(name) => escape_id(name),
    }
}

impl<'a> Ex<'a> {
    /// The groups, then the mixed inks, for `Graphic.xml`.
    pub(super) fn mixed_ink_els(&self) -> Vec<El> {
        let (mut groups, mut swatches) = (Vec::new(), Vec::new());
        for row in self.mixes.rows(self.d) {
            match row {
                Row::Group(at) => {
                    if let Some(g) = self.mixes.groups.get(at) {
                        let el = El::new("MixedInkGroup").with_attr("Self", &g.id).with_attr("Model", "Mixedinkmodel");
                        groups.push(self.with_inks(el, &g.inks, g.name));
                    }
                }
                Row::Swatch(name) => {
                    let Some(parts) = self.mixes.inks.get(name) else { continue };
                    let percent = |p: &InkPart| num((f64::from(p.percent) * 10.0).round() / 10.0);
                    let group = self.mixes.group_of.get(name).and_then(|at| self.mixes.group_id(*at));
                    let el = El::new("MixedInk")
                        .with_attr("Self", self.sw(name))
                        .with_attr("Model", "Mixedinkmodel")
                        .with_attr("Space", "MixedInk")
                        .with_attr("InkPercentages", parts.iter().map(percent).collect::<Vec<_>>().join(" "))
                        .with_attr("BaseColor", group.unwrap_or("n"));
                    let inks: Vec<&InkRef> = parts.iter().map(|p| &p.ink).collect();
                    swatches.push(self.with_inks(el, &inks, name));
                }
            }
        }
        groups.append(&mut swatches);
        groups
    }

    /// `el` with the lists of its inks and what every swatch element has. A list's entries are separated by
    /// spaces, so those in an entry are written `%20`.
    fn with_inks(&self, el: El, inks: &[&InkRef], name: &str) -> El {
        let list = |entries: Vec<String>| entries.iter().map(|e| e.replace(' ', "%20")).collect::<Vec<_>>().join(" ");
        let spots = || inks.iter().filter(|i| i.is_spot());
        el.with_attr("InkList", list(inks.iter().map(|i| format!("Ink/{}", ink_name(i))).collect()))
            .with_attr("InkNameList", list(inks.iter().map(|i| ink_name(i)).collect()))
            .with_attr("MixedInkSpotColorNameList", list(spots().map(|i| ink_name(i)).collect()))
            .with_attr("MixedInkSpotColorList", list(spots().map(|i| self.sw(i.name())).collect()))
            .with_attr("Name", name)
            .with_attr("ColorEditable", "true")
            .with_attr("ColorRemovable", "true")
            .with_attr("Visible", "true")
            .with_attr("SwatchCreatorID", "7937")
    }
}
