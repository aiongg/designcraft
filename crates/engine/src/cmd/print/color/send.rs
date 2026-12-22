//! The PDF a print job sends in its colours, and what the command reports of them.

use designcraft_color::Color;
use designcraft_doc::Document;
use designcraft_pdf::{ColorConversion, PdfOptions, Standard};
use serde_json::{Value, json};

use super::{ColorMode, ColorPlan, PageColors, Pictures};
use crate::{Result, Session};

impl ColorPlan {
    /// The black text is drawn in with these PDF options, if any: the K ink, or RGB black where the
    /// pages end up RGB or grey, as colours or as pictures. K alone shows there as a dark grey. PDF/X-1a
    /// holds no RGB, so pages rendered from it have the text in all four inks, the darkest it can hold;
    /// no press prints them.
    fn text_black(&self, opts: &PdfOptions) -> Option<Color> {
        let black = match (self.sent.pictures, &self.sent.pages) {
            (Some(_), _) if opts.standard == Standard::PdfX1a => Color::cmyk(1.0, 1.0, 1.0, 1.0),
            (Some(_), _) | (None, PageColors::Srgb) => Color::rgb(0.0, 0.0, 0.0),
            (None, _) => Color::cmyk(0.0, 0.0, 0.0, 1.0),
        };
        self.text_as_black.then_some(black)
    }

    /// The job's PDF for params `p` ([`Self::apply`]'s).
    pub(crate) fn export(&self, s: &Session, p: &Value) -> Result<designcraft_pdf::ExportReport> {
        let doc = &s.doc()?.doc;
        // A composite device has no spot plates: spots print as process colour.
        let spots_as_process = (self.mode == ColorMode::Cmyk && !doc.inks.all_to_process).then(|| {
            let mut doc = doc.clone();
            std::sync::Arc::make_mut(&mut doc).inks.all_to_process = true;
            doc
        });
        crate::cmd::export::pdf_report_with(s, spots_as_process.as_ref().unwrap_or(doc), &s.cache, p, |opts| {
            opts.text_black = self.text_black(opts);
        })
    }

    /// The job's colours as `file.print` reports them: `writtenAs`, what the sent file's colours are
    /// written as, with the profile they are in (`destination`, null for the document's own colours and
    /// for grey) and whether they were converted into it.
    pub(crate) fn describe(&self, doc: &Document) -> Value {
        let written_as = match (self.sent.pictures, &self.sent.pages) {
            (Some(Pictures::Gray), _) => "grayPictures",
            (Some(Pictures::Rgb), _) => "rgbPictures",
            (None, PageColors::Document) => "document",
            (None, PageColors::Srgb) => "srgb",
            (None, PageColors::Cmyk(_)) => "cmyk",
        };
        let destination = self.sent.profile(doc);
        let conversion = match (&destination, self.sent.preserved) {
            (None, _) => ColorConversion::None,
            (Some(_), Some(_)) => ColorConversion::PreserveNumbers,
            (Some(_), None) => ColorConversion::Destination,
        };
        json!({
            "mode": self.mode.id(),
            "handling": self.handling.id(),
            "writtenAs": written_as,
            "destination": destination,
            "conversion": conversion.id(),
            "textAsBlack": self.text_as_black,
        })
    }
}
