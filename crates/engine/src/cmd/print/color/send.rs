//! The PDF a print job sends in its colours, and what the job says about them.

use designcraft_color::{Color, cms};
use designcraft_doc::Document;
use designcraft_pdf::{ColorConversion, DOCUMENT_CMYK, PdfOptions};
use serde_json::{Value, json};

use super::{ColorMode, ColorPlan, DOUBLE_CONVERSION, Handling};
use crate::{Result, Session};

/// The job warning for grey pages.
const GRAY_PAGES: &str = "Composite Gray prints each page as an image, placed graphics included.";

impl ColorPlan {
    /// What the user should know about this job's colours before the pages are made.
    pub(crate) fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.converts_twice() {
            out.push(DOUBLE_CONVERSION.to_string());
        }
        if self.mode == ColorMode::Gray {
            out.push(GRAY_PAGES.to_string());
        }
        out
    }

    /// Whether DesignCraft converts the colours, so a printer that manages colour would convert
    /// them again.
    fn converts_twice(&self) -> bool {
        self.handling == Handling::App && self.mode != ColorMode::Unchanged
    }

    /// The black text is drawn in with these PDF options, if any: the K ink, or RGB black where the
    /// pages end up RGB or grey, as K alone shows there as a dark grey.
    fn text_black(&self, opts: &PdfOptions) -> Option<Color> {
        let rgb = self.mode == ColorMode::Gray || designcraft_pdf::rgb_output(opts);
        self.text_as_black.then(|| if rgb { Color::rgb(0.0, 0.0, 0.0) } else { Color::cmyk(0.0, 0.0, 0.0, 1.0) })
    }

    /// The job's PDF for params `p` ([`Self::apply`]'s).
    pub(crate) fn export(&self, s: &Session, p: &Value) -> Result<designcraft_pdf::ExportReport> {
        let doc = &s.doc()?.doc;
        // A composite device has no spot plates: spots print as process colour.
        let spots_as_process = (self.mode == ColorMode::Cmyk && !doc.inks.all_to_process).then(|| {
            let mut doc = doc.clone();
            std::sync::Arc::make_mut(&mut doc.inks).all_to_process = true;
            doc
        });
        crate::cmd::export::pdf_report_with(s, spots_as_process.as_ref().unwrap_or(doc), &s.cache, p, |opts| opts.text_black = self.text_black(opts))
    }

    /// The job's colours as `file.print` reports them. `opts` are the job's PDF options; the
    /// destination is a profile name, null without a conversion.
    pub(crate) fn describe(&self, doc: &Document, opts: &PdfOptions) -> Value {
        let destination = match opts.output.destination.trim() {
            _ if opts.output.conversion == ColorConversion::None => None,
            "" | DOCUMENT_CMYK => Some(cms::for_document(&doc.color_profiles).settings().cmyk.clone()),
            name => Some(name.to_string()),
        };
        json!({
            "mode": self.mode.id(),
            "handling": self.handling.id(),
            "destination": destination,
            "conversion": opts.output.conversion.id(),
            "textAsBlack": self.text_as_black,
        })
    }
}
