//! What a print job's inks give to say before it is sent ([`crate::cmd::ink_notes`]).

use std::sync::Arc;

use designcraft_compose::Cache;
use designcraft_doc::Document;
use designcraft_pdf::{OutputGuidance, PdfOptions};
use serde_json::Value;

use super::color::{ColorMode, ColorPlan};
use super::paper::SheetKeys;
use super::selection::{self, JobList, visible_jobs};
use super::separation::{Pages, Separation};
use super::{PageOrder, bitmap};
use crate::cmd::export;
use crate::cmd::ink_notes::{InkNotes, PAPER_NOTE, guidance, spot_warning};
use crate::{Result, Session};

/// What there is to say of the job with params `p` that prints the pages `jobs` of `doc` in `colors`. Nothing of pages
/// that are sent as pictures: there no printer or RIP handles the transparency or the Paper swatch any more.
pub(super) fn of_job(cache: &Cache, doc: &Arc<Document>, p: &Value, colors: &ColorPlan, opts: &PdfOptions, jobs: &JobList) -> Result<OutputGuidance> {
    let pictures = Separation::parse("file.print", p)?.pages != Pages::Composite
        || colors.mode == ColorMode::Gray
        || colors.proof.is_some()
        || bitmap::resolution("file.print", p)?.is_some();
    if pictures {
        return Ok(OutputGuidance::default());
    }
    let pages = jobs.iter().map(|(_, pages)| pages.clone()).collect::<Option<Vec<_>>>().map(|jobs| {
        let mut pages = jobs.concat();
        pages.sort_unstable();
        pages.dedup();
        pages
    });
    guidance(&colors.document(doc), cache, &PdfOptions { pages, ..opts.clone() })
}

/// [`of_job`] as the warnings of the job.
pub(super) fn warnings(found: &OutputGuidance) -> Vec<String> {
    spot_warning(found).into_iter().chain(found.paper.then(|| PAPER_NOTE.to_owned())).collect()
}

/// [`InkNotes`] of `file.print` with `given`, refused where the command refuses these settings.
pub fn print_ink_notes(s: &Session, given: &Value) -> Result<InkNotes> {
    let p = &selection::params(s, given)?;
    let doc = &selection::printed_document(&s.doc()?.doc, p)?;
    let colors = ColorPlan::parse("file.print", p)?;
    let p = &SheetKeys::parse("file.print", p)?.page_params(p);
    let p = &colors.apply(p);
    let opts = export::options_for("file.print", p, doc.page_count())?;
    let order = PageOrder::parse("file.print", p, opts.spreads)?;
    let jobs = visible_jobs(doc, &s.cache, p, &opts, &order)?.list;
    Ok(InkNotes::from(&of_job(&s.cache, doc, p, &colors, &opts, &jobs)?))
}
