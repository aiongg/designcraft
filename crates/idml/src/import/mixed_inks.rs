//! Mixed inks and their groups. A `MixedInk` lists its inks and a percentage for each. A
//! `MixedInkGroup` lists inks alone, and its swatches name it as their `BaseColor`.

use craft_idml::model::{Swatch as SwatchEl, SwatchKind as Kind, Values};
use craft_idml::value::percent_decode;
use designcraft_color::mixed::{MAX_PARTS, check_inks, whole_tenths};
use designcraft_color::{GroupInk, InkPart, InkRef, MixedInk, MixedInkGroup, ProcessInk};

use super::swatches::{UniqueNames, process_ink_name};
use super::{Color, Document, HashMap, Importer, Swatch, SwatchValue, unescape_id};

/// The mixed inks of a file.
#[derive(Default)]
pub(super) struct MixedInks {
    /// Those the Swatches panel lists, by `Self`, in the file's order.
    pub(super) listed: Vec<(String, Swatch)>,
    /// `Self` of each, listed or not → the process colour nearest to it.
    pub(super) colors: HashMap<String, Color>,
}

/// What the import couldn't keep of the file's mixed inks.
#[derive(Default)]
pub(super) struct MixedInkFaults {
    /// Mixed inks that came in as process colours.
    as_process: usize,
    /// Mixed inks that came in outside their group.
    outside: usize,
    /// The groups the file has.
    groups: usize,
}

/// The inks a file's mixed inks can name.
struct Inks {
    /// `Self` of an `Ink` → its name.
    names: HashMap<String, String>,
    /// Name of a spot swatch → its `Self` and colour.
    spots: HashMap<String, (String, Color)>,
}

impl Inks {
    fn new(top: &[craft_xml::El], colors: &[(String, Swatch)]) -> Self {
        let mut names = HashMap::new();
        for ink in craft_idml::model::inks(top) {
            if let (Some(id), Some(name)) = (ink.values.self_id(), ink.name()) {
                names.insert(id.to_string(), name.to_string());
            }
        }
        let mut spots = HashMap::new();
        for (id, w) in colors.iter().filter(|(_, w)| w.is_spot_color()) {
            if let SwatchValue::Color { color, .. } = &w.value {
                spots.entry(w.name.clone()).or_insert_with(|| (id.clone(), *color));
            }
        }
        Inks { names, spots }
    }

    /// The ink an entry of an `InkList` names: the `Self` of an `Ink`, its spaces written `%20`.
    fn ink(&self, entry: &str) -> Option<InkRef> {
        let id = entry.replace("%20", " ");
        let listed = self.names.get(&id).or_else(|| self.names.get(&percent_decode(entry)));
        let name = listed.cloned().or_else(|| id.strip_prefix("Ink/").map(unescape_id))?;
        if let Some(process) = process_ink_name(&name, &|n| self.spots.contains_key(n)) {
            return ProcessInk::named(process).map(InkRef::Process);
        }
        self.spots.contains_key(&name).then_some(InkRef::Spot(name))
    }

    /// The inks of an `InkList`, `None` for one that isn't there. One more than a mixed ink can have is
    /// enough to refuse it.
    fn list(&self, values: &Values) -> Vec<Option<InkRef>> {
        let list = values.prop("InkList").unwrap_or_default();
        // Not at every white space: an ink's name can hold a wide or no-break space as it is.
        list.split([' ', '\t', '\n', '\r']).filter(|e| !e.is_empty()).take(MAX_PARTS + 1).map(|e| self.ink(e)).collect()
    }

    /// What can be read of a mixed ink, and whether that is all of it.
    fn mix(&self, values: &Values) -> (MixedInk, bool) {
        let inks = self.list(values);
        let percents = values.prop("InkPercentages").unwrap_or_default();
        let percents: Vec<f64> = percents.split_whitespace().take(MAX_PARTS + 1).map(|p| p.parse().unwrap_or(f64::NAN)).collect();
        let whole = inks.len() == percents.len() && inks.iter().all(Option::is_some);
        let part = |(ink, percent): (Option<InkRef>, f64)| Some(InkPart::new(ink?, whole_tenths(percent) + 0.0));
        let mix = MixedInk::new(inks.into_iter().zip(percents).filter_map(part).collect());
        let sound = whole && mix.check(&|_| true).is_ok();
        (mix, sound)
    }

    fn spot(&self, name: &str) -> Option<Color> {
        self.spots.get(name).map(|(_, color)| *color)
    }

    /// Puts the `Self` of a spot swatch in place of its name, which can still change
    /// ([`Importer::name_mixed_inks`]).
    fn by_id(&self, name: &mut String) {
        if let Some((id, _)) = self.spots.get(name.as_str()) {
            name.clone_from(id);
        }
    }
}

/// A swatch's parts as `group` lists its inks, one the swatch lacks at 0%; `None` when the swatch has an
/// ink that isn't the group's.
fn parts_of_group(parts: &[InkPart], group: &MixedInkGroup) -> Option<Vec<InkPart>> {
    if parts.iter().any(|p| group.inks.iter().all(|i| i.ink != p.ink)) {
        return None;
    }
    let percent = |ink: &InkRef| parts.iter().find(|p| p.ink == *ink).map_or(0.0, |p| p.percent);
    Some(group.inks.iter().map(|i| InkPart::new(i.ink.clone(), percent(&i.ink))).collect())
}

fn given_name(values: &Values) -> Option<&str> {
    values.name().filter(|n| !n.trim().is_empty() && *n != "$ID/")
}

impl<'r> Importer<'r> {
    /// Reads the mixed inks and their groups among `swatches`. `colors` are the file's listed colours.
    /// Their spot inks go by `Self` until [`Importer::name_mixed_inks`].
    pub(super) fn read_mixed_inks(&mut self, top: &[craft_xml::El], swatches: &[SwatchEl], colors: &[(String, Swatch)]) -> MixedInks {
        let mut read = MixedInks::default();
        if !swatches.iter().any(|e| matches!(e.kind, Kind::MixedInk | Kind::MixedInkGroup)) {
            return read;
        }
        let inks = Inks::new(top, colors);
        let groups = self.read_mixed_ink_groups(swatches, &inks);
        for e in swatches.iter().filter(|e| e.kind == Kind::MixedInk) {
            let Some(id) = e.values.self_id() else { continue };
            let listed_as = given_name(&e.values).filter(|_| e.values.visible());
            let (mut mix, sound) = inks.mix(&e.values);
            let own = if sound { None } else { Self::color_of(e) };
            let color = own.map_or_else(|| mix.as_process(&|name| inks.spot(name)), |(color, _)| color);
            read.colors.insert(id.to_string(), color);
            if !sound {
                self.mixed_ink_faults.as_process += 1;
                match listed_as {
                    Some(name) => {
                        self.swatch_names.insert(id.to_string(), name.to_string());
                        read.listed.push((id.to_string(), Swatch::color(name, color)));
                    }
                    None => {
                        self.hidden_colors.insert(id.to_string(), color);
                    }
                }
                continue;
            }
            let Some(name) = listed_as else {
                // It becomes a swatch when something uses it, and is then in no group.
                let name = mix.parts_name();
                mix.map_spots(&mut |n| inks.by_id(n));
                self.hidden_swatches.insert(id.to_string(), Swatch { mixed: Some(mix), named: false, ..Swatch::color(&name, color) });
                continue;
            };
            if let Some(group) = e.base_color().and_then(|b| groups.get(b)).and_then(|i| self.mixed_ink_groups.get(*i)) {
                match parts_of_group(&mix.parts, group) {
                    Some(parts) => mix = MixedInk { parts, group: Some(group.name.clone()) },
                    None => self.mixed_ink_faults.outside += 1,
                }
            }
            mix.map_spots(&mut |n| inks.by_id(n));
            self.swatch_names.insert(id.to_string(), name.to_string());
            read.listed.push((id.to_string(), Swatch { mixed: Some(mix), ..Swatch::color(name, color) }));
        }
        for group in &mut self.mixed_ink_groups {
            group.map_spots(&mut |n| inks.by_id(n));
        }
        read
    }

    /// Reads the groups whose inks make a mixed ink. Returns where each is, by `Self`.
    fn read_mixed_ink_groups(&mut self, swatches: &[SwatchEl], inks: &Inks) -> HashMap<String, usize> {
        let mut names = UniqueNames::default();
        let mut at = HashMap::new();
        for e in swatches.iter().filter(|e| e.kind == Kind::MixedInkGroup) {
            self.mixed_ink_faults.groups += 1;
            let Some(id) = e.values.self_id() else { continue };
            let Some(own) = inks.list(&e.values).into_iter().collect::<Option<Vec<InkRef>>>() else { continue };
            if check_inks(own.iter().map(|i| (i, true)), &|_| true).is_err() {
                continue;
            }
            at.entry(id.to_string()).or_insert(self.mixed_ink_groups.len());
            let name = names.take(given_name(&e.values).unwrap_or("Mixed Ink Group").to_string());
            let own = own.into_iter().map(|ink| GroupInk { ink, included: true, initial: 0.0, repeat: 0, increment: 0.0 });
            self.mixed_ink_groups.push(MixedInkGroup { name, inks: own.collect(), children: Vec::new() });
        }
        at
    }

    /// Gives the spot inks of mixed inks the names their swatches got.
    pub(super) fn name_mixed_inks(&mut self) {
        let names = &self.swatch_names;
        let mut name = |id: &mut String| {
            if let Some(name) = names.get(id.as_str()) {
                id.clone_from(name);
            }
        };
        for mix in self.swatches.iter_mut().chain(self.hidden_swatches.values_mut()).filter_map(|w| w.mixed.as_mut()) {
            mix.map_spots(&mut name);
        }
        for group in &mut self.mixed_ink_groups {
            group.map_spots(&mut name);
        }
    }

    /// Puts the swatches in their mixed ink groups, once the document has every swatch, and reports what
    /// didn't come in. A group's series isn't in the file: each ink starts with the first swatch's
    /// percentage.
    pub(super) fn settle_mixed_inks(&mut self, d: &mut Document) {
        if d.swatches.iter().any(|w| w.mixed.is_some()) {
            d.settle_mixed_inks();
        } else {
            d.mixed_ink_groups.clear();
        }
        let by_name: HashMap<&str, &Swatch> = d.swatches.iter().rev().map(|w| (w.name.as_str(), w)).collect();
        for group in &mut d.mixed_ink_groups {
            let first = group.children.first().and_then(|n| by_name.get(n.as_str())).and_then(|w| w.mixed.as_ref());
            for ink in &mut group.inks {
                if let Some(part) = first.and_then(|m| m.parts.iter().find(|p| p.ink == ink.ink)) {
                    ink.initial = part.percent;
                }
            }
        }
        let faults = std::mem::take(&mut self.mixed_ink_faults);
        if faults.as_process > 0 {
            self.warnings.push(format!("{} mixed ink(s) can't be read as they are and came in as process colours", faults.as_process));
        }
        if faults.outside > 0 {
            self.warnings.push(format!("{} mixed ink(s) have an ink their mixed ink group lacks and came in outside it", faults.outside));
        }
        let left_out = faults.groups.saturating_sub(d.mixed_ink_groups.len());
        if left_out > 0 {
            self.warnings.push(format!("{left_out} mixed ink group(s) without swatches or without usable inks were left out"));
        }
    }
}
