//! The PDF a print job sends in its colours, and what the command reports of them.

use designcraft_color::Color;
use designcraft_doc::Document;
use designcraft_pdf::{PdfOptions, Standard};
use serde_json::{Value, json};

use super::super::bitmap;
use super::{ColorMode, ColorPlan, conversion, destination};
use crate::{Result, Session};

impl ColorPlan {
    /// The black text is drawn in with these PDF options, if any: the K ink, or RGB black where the
    /// pages end up RGB or grey, as colours or (`pictures`) as rendered images. K alone shows there as
    /// a dark grey. PDF/X-1a holds no RGB, so pages rendered from it have the text in all four inks,
    /// the darkest it can hold; no press prints them.
    fn text_black(&self, opts: &PdfOptions, pictures: bool) -> Option<Color> {
        let black = match (pictures, opts.standard) {
            (true, Standard::PdfX1a) => Color::cmyk(1.0, 1.0, 1.0, 1.0),
            (true, _) => Color::rgb(0.0, 0.0, 0.0),
            (false, _) if designcraft_pdf::rgb_output(opts) => Color::rgb(0.0, 0.0, 0.0),
            (false, _) => Color::cmyk(0.0, 0.0, 0.0, 1.0),
        };
        self.text_as_black.then_some(black)
    }

    /// The job's PDF for params `p` ([`Self::apply`]'s).
    pub(crate) fn export(&self, s: &Session, p: &Value) -> Result<designcraft_pdf::ExportReport> {
        let doc = &s.doc()?.doc;
        let pictures = self.mode == ColorMode::Gray || bitmap::resolution("file.print", p)?.is_some();
        // A composite device has no spot plates: spots print as process colour.
        let spots_as_process = (self.mode == ColorMode::Cmyk && !doc.inks.all_to_process).then(|| {
            let mut doc = doc.clone();
            std::sync::Arc::make_mut(&mut doc).inks.all_to_process = true;
            doc
        });
        crate::cmd::export::pdf_report_with(s, spots_as_process.as_ref().unwrap_or(doc), &s.cache, p, |opts| {
            opts.text_black = self.text_black(opts, pictures);
        })
    }

    /// The job's colours as `file.print` reports them. `opts` are the job's PDF options; the
    /// conversion and its destination, a profile name, are what the file holds: `none` and null when the
    /// PDF standard leaves the conversion out.
    pub(crate) fn describe(&self, doc: &Document, opts: &PdfOptions) -> Value {
        json!({
            "mode": self.mode.id(),
            "handling": self.handling.id(),
            "destination": destination(doc, opts),
            "conversion": conversion(opts).id(),
            "textAsBlack": self.text_as_black,
        })
    }
}
