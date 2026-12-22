//! The print summary's lines about how images are compressed and downsampled (`compression`).

use designcraft_pdf::{Downsample, ImageCodec, ImageCompression, JpegQuality, MonoCompression};
use serde_json::Value;

use super::summary::{Line, SummaryCx};
use crate::Result;
use crate::cmd::export;

/// What the dialog's menus read when colour and grey images are set apart, or in a way the menus don't offer.
const CUSTOM: &str = "Custom";

/// The lines of the job's `compression`, none when it has none.
pub(super) fn lines(cx: &SummaryCx<'_>) -> Vec<Line> {
    if cx.params.get("compression").is_none_or(Value::is_null) {
        return Vec::new();
    }
    let (color, gray, mono) = (&cx.opts.compression.color, &cx.opts.compression.gray, &cx.opts.compression.mono);
    let same = |of: fn(&ImageCompression) -> String| Some(of(color)).filter(|text| *text == of(gray)).unwrap_or_else(|| CUSTOM.to_owned());
    let mut lines = vec![
        Line::new("imageQuality", "Image quality", same(quality)),
        Line::new("downsample", "Downsample images", same(|class| downsampling(class.downsample, class.ppi, class.above_ppi))),
    ];
    if *mono != MonoCompression::default() {
        lines.push(Line::new("monochromeImages", "Monochrome images", downsampling(mono.downsample, mono.ppi, mono.above_ppi)));
    }
    lines
}

fn quality(class: &ImageCompression) -> String {
    match (class.compression, class.quality) {
        (ImageCodec::Jpeg, quality) => quality.label(),
        (ImageCodec::Auto, JpegQuality::Maximum) => "Unset",
        _ => CUSTOM,
    }
    .to_owned()
}

fn downsampling(method: Downsample, ppi: f64, above: f64) -> String {
    match method {
        Downsample::None => "Don't Downsample".to_owned(),
        method => format!("{} to {ppi} ppi, above {above} ppi", method.label()),
    }
}

/// Refuses the `compression` in `p` that `file.print` would refuse, for the Print dialog.
pub fn check_print_compression(p: &Value) -> Result<()> {
    export::options_for("file.print", p, 1).map(drop)
}
