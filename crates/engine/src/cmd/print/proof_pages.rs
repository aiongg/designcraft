//! The pages of a printed proof: pictures of the job's pages as the proof's device shows them.
//!
//! A page is drawn in the colours of the screen and goes through the table the screen's proof goes
//! through. With the document's CMYK numbers preserved it is separated instead, from a PDF whose
//! colours are the device's inks already, and shown through the press.

use std::ops::ControlFlow;
use std::sync::Arc;

use craft_prepress::{Options, Plates, plates_in_bands_with};
use craft_print::raster::raster_grid;
use designcraft_color::cms::{self, Cms, ColorSettings, PressTable, ProofLut};
use designcraft_doc::Document;
use designcraft_pdf::{Mirror, RasterBudget, RasterPdf, RasterRows, RasterSpace};
use designcraft_render::PrintPages;

use super::bitmap::{Bitmaps, LIMITS};
use super::color::ColorMode;
use super::color::proof::PrintProof;
use super::grayscale::page_name;
use super::separation::Film;
use super::separation::plates::{Mixer, filling_dpi, press};
use crate::separations::printing_condition;

/// Draws a job's pages for a proof.
enum Maker {
    /// sRGB through the screen's proof.
    Screen(Arc<ProofLut>),
    /// The device's inks as it shows them.
    Inks(PressTable, Options),
}

/// A page's picture and the resolution it was drawn at.
type Drawn = (RasterRows, f64);

/// The pages of `pdf`, a job's PDF of `doc`, as `proof` shows them. `names` names them for an error,
/// and their data counts towards `budget`.
pub(super) fn convert(
    proof: &PrintProof,
    doc: &Document,
    pdf: &[u8],
    title: &str,
    names: &[String],
    budget: &RasterBudget,
) -> Result<Bitmaps, String> {
    let source = PrintPages::open(pdf).map_err(|e| format!("cannot read print pages: {e}"))?;
    let own = cms::for_document(&doc.color_profiles);
    let maker = if proof.keeps_inks() {
        let device = proof.setup.target.profile().unwrap_or(&own.settings().cmyk).to_owned();
        let device = Cms::new(&ColorSettings { cmyk: device, ..own.settings().clone() }).map_err(|e| e.to_string())?;
        // Without overprint, as the screen shows the page.
        Maker::Inks(own.press_table(&proof.setup), Options { overprint: false, fallback: printing_condition(&device).0 })
    } else {
        Maker::Screen(own.proof_lut(&proof.setup))
    };
    let mut out = RasterPdf::default();
    let mut dpi = Vec::new();
    for (index, points) in source.sizes().into_iter().enumerate() {
        let drawn = match &maker {
            Maker::Screen(table) => from_screen(table, &source, (index, points), proof.dpi, budget),
            Maker::Inks(table, options) => from_inks(table, options, (pdf, index), proof.dpi, budget),
        };
        let added = drawn.and_then(|(rows, used)| {
            dpi.push(used);
            out.page(points, rows, Mirror::default()).map_err(|e| e.to_string())
        });
        added.map_err(|e| format!("page {}: {e}", page_name(names, index)))?;
    }
    Ok(Bitmaps { pdf: out.finish(title).map_err(|e| e.to_string())?, dpi })
}

/// Page `index` of `source`, of `width` × `height` points.
fn from_screen(
    table: &ProofLut,
    source: &PrintPages,
    (index, (width, height)): (usize, (f64, f64)),
    dpi: f64,
    budget: &RasterBudget,
) -> Result<Drawn, String> {
    let grid = raster_grid(width, height, dpi, LIMITS)?;
    let mut pixels = source.render_rgb(index, (grid.width, grid.height)).map_err(|e| e.to_string())?;
    table.apply_rgb(&mut pixels);
    let mut rows = RasterRows::new(grid.width, RasterSpace::Rgb, budget).map_err(|e| e.to_string())?;
    rows.push(&pixels).map_err(|e| e.to_string())?;
    Ok((rows, grid.dpi()))
}

/// Page `index` of `pdf` from its plates.
fn from_inks(table: &PressTable, options: &Options, (pdf, index): (&[u8], usize), dpi: f64, budget: &RasterBudget) -> Result<Drawn, String> {
    let mut page: Option<InkPage> = None;
    let mut taken: Result<(), String> = Ok(());
    plates_in_bands_with(pdf, index, filling_dpi(dpi), options, designcraft_pdf::BLENDING, |band| {
        let plates = &band.plates;
        // The first band says how large the page is and which inks it has.
        taken = match page.take().map_or_else(|| InkPage::new(plates, (pdf, index), options, budget), Ok) {
            Ok(mut started) => {
                let added = started.add(plates, table);
                page = Some(started);
                added
            }
            Err(e) => Err(e),
        };
        if taken.is_ok() { ControlFlow::Continue(()) } else { ControlFlow::Break(()) }
    })
    .map_err(|e| format!("can't be separated: {e}"))?;
    taken?;
    page.map(|page| (page.rows, page.dpi)).ok_or_else(|| "nothing was drawn".into())
}

/// A page being drawn from the bands of its plates.
struct InkPage {
    rows: RasterRows,
    mixer: Mixer,
    dpi: f64,
}

impl InkPage {
    fn new(plates: &Plates, (pdf, index): (&[u8], usize), options: &Options, budget: &RasterBudget) -> Result<Self, String> {
        // The press's own numbers, with spot inks as its CMYK.
        let mixer = Mixer::new(ColorMode::Cmyk, Film::default(), press(pdf, index, options)?, &plates.inks, None)?;
        let rows = RasterRows::new(plates.width, RasterSpace::Rgb, budget).map_err(|e| e.to_string())?;
        Ok(InkPage { rows, mixer, dpi: f64::from(plates.dpi) })
    }

    fn add(&mut self, plates: &Plates, table: &PressTable) -> Result<(), String> {
        self.rows.push(&table.rgb(&self.mixer.mix(plates, &[])?)).map_err(|e| e.to_string())
    }
}
