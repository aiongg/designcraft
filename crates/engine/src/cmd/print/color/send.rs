//! The PDF a print job sends in its colours, and what the command reports of them.

use std::sync::Arc;

use designcraft_color::Color;
use designcraft_doc::Document;
use designcraft_pdf::PdfOptions;
use serde_json::{Value, json};

use super::super::{bitmap, paper::SheetKeys};
use super::proof::PrintProof;
use super::{ColorMode, ColorPlan, destination, with_all_spots};
use crate::{Result, Session};

impl ColorPlan {
    /// The black text is drawn in with these PDF options, if any: the K ink, or RGB black where the
    /// pages end up RGB or grey, as colours or (`pictures`) as rendered images. K alone shows there as
    /// a dark grey. Pages made from plates take the K ink always, which prints on one plate and overprints.
    fn text_black(&self, opts: &PdfOptions, pictures: bool) -> Option<Color> {
        let rgb = !self.from_plates && (pictures || designcraft_pdf::rgb_output(opts));
        self.text_as_black.then(|| if rgb { Color::rgb(0.0, 0.0, 0.0) } else { Color::cmyk(0.0, 0.0, 0.0, 1.0) })
    }

    /// `doc` with the inks this job prints. A composite device has no spot plates: spots print as
    /// process colour in Composite CMYK, except where the pages are made from their plates.
    pub(crate) fn document(&self, doc: &Arc<Document>) -> Arc<Document> {
        let composite = self.mode == ColorMode::Cmyk && !self.from_plates;
        with_all_spots(doc, composite || self.all_spots(doc))
    }

    /// The job's PDF of `doc` for params `p` ([`Self::apply`]'s). Guides have no plate to print on.
    pub(crate) fn export(&self, s: &Session, doc: &Arc<Document>, p: &Value) -> Result<designcraft_pdf::ExportReport> {
        let doc = self.document(doc);
        let inks = self.proof.as_ref().filter(|proof| proof.keeps_inks());
        let intent = inks.map(|proof| designcraft_color::cms::for_document(&doc.color_profiles).proof_intent(&proof.setup));
        let pictures = self.mode == ColorMode::Gray || bitmap::resolution("file.print", p)?.is_some();
        // Pages drawn onto sheets leave their form fields behind, so the frames show their text themselves.
        let on_sheets = SheetKeys::parse("file.print", p)?.active();
        crate::cmd::export::pdf_report_with(s, &doc, &s.cache, p, |opts| {
            opts.text_black = self.text_black(opts, pictures);
            opts.form_fields = !on_sheets;
            opts.ink_shadows = self.from_plates;
            opts.conversion_intent = intent;
            if self.mode == ColorMode::Separations {
                opts.guides = Default::default();
            }
        })
    }

    /// The job's colours as `file.print` reports them. `opts` are the job's PDF options; the
    /// conversion and its destination, a profile name, are what the file holds: `none` and null when the
    /// PDF standard leaves the conversion out.
    pub(crate) fn describe(&self, doc: &Document, opts: &PdfOptions) -> Value {
        let (conversion, name) = self.written(opts);
        let mut out = json!({
            "source": "document",
            "mode": self.mode.id(),
            "handling": self.handling.id(),
            "destination": destination(doc, conversion, name),
            "conversion": conversion.id(),
            "textAsBlack": self.text_as_black,
        });
        if let (Some(out), Some(Value::Object(proof))) = (out.as_object_mut(), self.proof.as_ref().map(PrintProof::describe)) {
            out.extend(proof);
        }
        out
    }
}
