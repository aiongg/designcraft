//! What the Swatches panel says about spot colours: which ones a placed graphic defines, and how each is mixed and
//! prints.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use designcraft_color::{ColorType, Swatch};
use designcraft_doc::{Document, InkManager};
use designcraft_engine::cmd::{Formula, formula};

use crate::i18n::tr;

/// The placed swatches of a document and the formulas of its spot swatches and their tints. Both walk the document, so
/// they are kept from revision to revision while what they are made from stays, and a formula is made when its row is
/// first drawn.
#[derive(Default)]
pub(super) struct Spots {
    placed: BTreeSet<String>,
    formulas: HashMap<String, OnceLock<Option<Formula>>>,
    /// What the formulas are made from, besides `placed`.
    swatches: Vec<Swatch>,
    inks: InkManager,
    /// The colour settings the formulas are converted through.
    colors: u64,
}

impl Spots {
    /// Those of `doc` under the colour settings `colors`: `last` when nothing they say changed.
    pub(super) fn of(doc: &Document, colors: u64, last: Option<&Arc<Spots>>) -> Arc<Spots> {
        let placed = doc.placed_spot_swatches();
        if let Some(last) = last
            && last.colors == colors
            && last.placed == placed
            && last.inks == doc.inks
            && last.swatches == doc.swatches
        {
            return last.clone();
        }
        let mut by_name: HashMap<&str, &Swatch> = HashMap::new();
        for w in &doc.swatches {
            by_name.entry(w.name.as_str()).or_insert(w);
        }
        let find = |name: &str| by_name.get(name).copied();
        let spot = |w: &&Swatch| w.color_type_with(&find) == Some(ColorType::Spot);
        let formulas = doc.swatches.iter().filter(spot).map(|w| (w.name.clone(), OnceLock::new())).collect();
        Arc::new(Spots { placed, formulas, swatches: doc.swatches.clone(), inks: doc.inks.clone(), colors })
    }

    /// The swatches a placed graphic defines.
    pub(super) fn placed(&self) -> &BTreeSet<String> {
        &self.placed
    }

    /// The formula of swatch `name` of `doc`, the document these are of; `None` unless it is a spot colour or a tint of
    /// one.
    pub(super) fn formula(&self, doc: &Document, name: &str) -> Option<&Formula> {
        self.formulas.get(name)?.get_or_init(|| formula(doc, name)).as_ref()
    }
}

/// What a spot colour's tooltip says under its name, a line each: how it is mixed (a tint: its part of what it is made
/// from), then whether it prints as process, is a varnish and comes from a placed graphic. Nothing for a process colour.
pub(super) fn formula_lines(lang: &str, f: &Formula) -> Vec<String> {
    if !f.spot {
        return Vec::new();
    }
    let [c, m, y, k] = f.cmyk_percent(1.0);
    let mix = format!("C={c} M={m} Y={y} K={k}");
    let mixed = if f.tint < 1.0 {
        tr(lang, "Spot, {percent}% of {formula}").replace("{percent}", &format!("{:.0}", f.tint * 100.0)).replace("{formula}", &mix)
    } else {
        tr(lang, "Spot, {formula}").replace("{formula}", &mix)
    };
    let facts = [(f.prints_as_process, "Prints as process"), (f.varnish, "Varnish"), (f.placed, "From a placed graphic")];
    std::iter::once(mixed).chain(facts.into_iter().filter(|(on, _)| *on).map(|(_, fact)| tr(lang, fact).to_owned())).collect()
}
