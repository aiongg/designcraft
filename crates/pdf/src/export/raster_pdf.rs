//! A print PDF of page rasters written row by row, for plates and proofs too large to hold whole.
//!
//! [`gray_pdf`](super::gray_pdf) and [`rgb_pdf`](super::rgb_pdf) take a page's pixels at once. A
//! [`RasterRows`] compresses the rows it is given and keeps only the result, so a page needs the
//! memory of the rows at hand, and one of screened dots a bit per pixel.

use std::io::Write as _;

use flate2::Compression;
use flate2::write::ZlibEncoder;

use super::{PdfError, Result};

/// What a raster's samples are, in device colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RasterSpace {
    /// One bit a pixel, 0 black and 1 white, the leftmost pixel in the highest bit; each row starts
    /// a byte.
    Bilevel,
    /// One byte a pixel, 0 black.
    Gray,
    /// Three bytes a pixel.
    Rgb,
    /// Four bytes a pixel, 0 no ink.
    Cmyk,
}

impl RasterSpace {
    fn row_bytes(self, width: u32) -> Option<usize> {
        let width = usize::try_from(width).ok()?;
        match self {
            Self::Bilevel => Some(width.div_ceil(8)),
            Self::Gray => Some(width),
            Self::Rgb => width.checked_mul(3),
            Self::Cmyk => width.checked_mul(4),
        }
    }

    /// The PDF colour space and bits per component.
    fn pdf(self) -> (&'static str, u8) {
        match self {
            Self::Bilevel => ("DeviceGray", 1),
            Self::Gray => ("DeviceGray", 8),
            Self::Rgb => ("DeviceRGB", 8),
            Self::Cmyk => ("DeviceCMYK", 8),
        }
    }
}

/// One page's raster while its rows arrive, from the top.
pub struct RasterRows {
    width: u32,
    row_bytes: usize,
    rows: usize,
    space: RasterSpace,
    data: ZlibEncoder<Vec<u8>>,
}

impl RasterRows {
    pub fn new(width: u32, space: RasterSpace) -> Result<Self> {
        let row_bytes = space.row_bytes(width).filter(|bytes| *bytes > 0).ok_or_else(|| PdfError::Write("a page raster has no width".into()))?;
        Ok(Self { width, row_bytes, rows: 0, space, data: ZlibEncoder::new(Vec::new(), Compression::fast()) })
    }

    /// Adds whole rows.
    pub fn push(&mut self, rows: &[u8]) -> Result<()> {
        if !rows.len().is_multiple_of(self.row_bytes) {
            return Err(PdfError::Write("a page raster's rows are not whole".into()));
        }
        self.data.write_all(rows).map_err(|e| PdfError::Write(e.to_string()))?;
        self.rows += rows.len() / self.row_bytes;
        Ok(())
    }
}

/// How a page's raster is turned over on its page, which keeps its size.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mirror {
    /// Left and right change places.
    pub horizontal: bool,
    /// Top and bottom change places.
    pub vertical: bool,
}

/// The objects before the pages' own: the catalog, the page tree and the document information.
const FIXED_OBJECTS: usize = 3;
/// Each page's objects: the page, its content and its image.
const PAGE_OBJECTS: usize = 3;

/// A PDF whose pages are rasters.
pub struct RasterPdf {
    bytes: Vec<u8>,
    /// The offset of each object, from object 1.
    offsets: Vec<usize>,
    pages: usize,
}

impl Default for RasterPdf {
    fn default() -> Self {
        // The comment's bytes over 127 mark the file as binary (ISO 32000-2 §7.5.2).
        Self { bytes: b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(), offsets: vec![0; FIXED_OBJECTS], pages: 0 }
    }
}

impl RasterPdf {
    /// How many pages it has.
    pub fn pages(&self) -> usize {
        self.pages
    }

    /// Adds a page of `points` filled by `raster`.
    pub fn page(&mut self, (width, height): (f64, f64), raster: RasterRows, mirror: Mirror) -> Result<()> {
        let RasterRows { width: columns, rows, space, data, .. } = raster;
        if rows == 0 {
            return Err(PdfError::Write("a page raster has no rows".into()));
        }
        if ![width, height].iter().all(|side| side.is_finite() && *side > 0.0) {
            return Err(PdfError::Write("a raster page has no size".into()));
        }
        let data = data.finish().map_err(|e| PdfError::Write(e.to_string()))?;
        let page = self.offsets.len() + 1;
        self.object(
            page,
            &format!(
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 {} {}]/Contents {} 0 R/Resources<</XObject<</I {} 0 R>>>>>>",
                number(width),
                number(height),
                page + 1,
                page + 2
            ),
        );
        // An image fills the unit square; a negative side turns it over in place.
        let side = |length: f64, over: bool| if over { (number(-length), number(length)) } else { (number(length), number(0.0)) };
        let ((a, e), (d, f)) = (side(width, mirror.horizontal), side(height, mirror.vertical));
        self.stream(page + 1, "", format!("q {a} 0 0 {d} {e} {f} cm /I Do Q").as_bytes());
        let (color, bits) = space.pdf();
        let image =
            format!("/Type/XObject/Subtype/Image/Width {columns}/Height {rows}/ColorSpace/{color}/BitsPerComponent {bits}/Filter/FlateDecode");
        self.stream(page + 2, &image, &data);
        self.pages += 1;
        Ok(())
    }

    /// The finished file, titled `title`.
    pub fn finish(mut self, title: &str) -> Result<Vec<u8>> {
        if self.pages == 0 {
            return Err(PdfError::NoPages);
        }
        self.object(1, "<</Type/Catalog/Pages 2 0 R>>");
        let kids: Vec<String> = (0..self.pages).map(|page| format!("{} 0 R", FIXED_OBJECTS + page * PAGE_OBJECTS + 1)).collect();
        self.object(2, &format!("<</Type/Pages/Count {}/Kids[{}]>>", self.pages, kids.join(" ")));
        let title: String = title.encode_utf16().map(|unit| format!("{unit:04X}")).collect();
        self.object(3, &format!("<</Title<FEFF{title}>/Creator(DesignCraft)/Producer(DesignCraft)>>"));
        let start = self.bytes.len();
        let mut end = format!("xref\n0 {}\n0000000000 65535 f \n", self.offsets.len() + 1);
        for offset in &self.offsets {
            end.push_str(&format!("{offset:010} 00000 n \n"));
        }
        end.push_str(&format!("trailer\n<</Size {}/Root 1 0 R/Info 3 0 R>>\nstartxref\n{start}\n%%EOF\n", self.offsets.len() + 1));
        self.bytes.extend_from_slice(end.as_bytes());
        Ok(self.bytes)
    }

    /// Notes that object `id` starts here. A page's objects are written in order, after the fixed ones.
    fn begin(&mut self, id: usize) {
        let at = self.bytes.len();
        match self.offsets.get_mut(id.saturating_sub(1)) {
            Some(offset) => *offset = at,
            None => self.offsets.push(at),
        }
    }

    fn object(&mut self, id: usize, body: &str) {
        self.begin(id);
        self.bytes.extend_from_slice(format!("{id} 0 obj\n{body}\nendobj\n").as_bytes());
    }

    fn stream(&mut self, id: usize, entries: &str, data: &[u8]) {
        self.begin(id);
        self.bytes.extend_from_slice(format!("{id} 0 obj\n<<{entries}/Length {}>>\nstream\n", data.len()).as_bytes());
        self.bytes.extend_from_slice(data);
        self.bytes.extend_from_slice(b"\nendstream\nendobj\n");
    }
}

/// `value` as a PDF number, which has no exponent.
fn number(value: f64) -> String {
    let text = format!("{value:.4}");
    let short = text.trim_end_matches('0').trim_end_matches('.');
    if short == "-0" { "0".into() } else { short.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Page `index` of `pdf` drawn four pixels a point, and a point's grey on it.
    fn drawn(pdf: &[u8], index: usize) -> impl Fn(f32, f32) -> u8 {
        let doc = craft_pdf::open_slice(pdf, None).unwrap();
        let page = doc.pages().get(index).unwrap();
        let options = craft_pdf::raster::Options { scale: [4.0, 4.0], background: [255; 4], ..Default::default() };
        let picture = craft_pdf::raster::render(page, &craft_pdf::raster::RenderCache::new(), &Default::default(), &options).unwrap();
        let (bytes, width) = (picture.bytes().to_vec(), (page.render_dimensions().0 * 4.0) as usize);
        move |x, y| bytes[((y * 4.0) as usize * width + (x * 4.0) as usize) * 4]
    }

    /// A page 40 × 20 pt whose raster is black in its top left quarter, in every way it can be turned
    /// and in both kinds of grey, its rows given in uneven parts.
    #[test]
    fn a_raster_fills_its_page_and_turns_over_in_place() {
        let mut pdf = RasterPdf::default();
        let mut expected = Vec::new();
        for (horizontal, vertical) in [(false, false), (true, false), (false, true), (true, true)] {
            let mut gray = RasterRows::new(8, RasterSpace::Gray).unwrap();
            gray.push(&[0, 0, 0, 0, 255, 255, 255, 255]).unwrap();
            gray.push(&[[0, 0, 0, 0, 255, 255, 255, 255], [255; 8], [255; 8]].concat()).unwrap();
            let mut bits = RasterRows::new(8, RasterSpace::Bilevel).unwrap();
            bits.push(&[0x0F, 0x0F, 0xFF]).unwrap();
            bits.push(&[0xFF]).unwrap();
            for raster in [gray, bits] {
                pdf.page((40.0, 20.0), raster, Mirror { horizontal, vertical }).unwrap();
                expected.push((if horizontal { 30.0 } else { 10.0 }, if vertical { 15.0 } else { 5.0 }));
            }
        }
        assert_eq!(pdf.pages(), 8);
        let pdf = pdf.finish("Pläte (1)").unwrap();
        for (index, black) in expected.into_iter().enumerate() {
            let grey = drawn(&pdf, index);
            for at in [(10.0, 5.0), (30.0, 5.0), (10.0, 15.0), (30.0, 15.0)] {
                assert_eq!(grey(at.0, at.1) < 128, at == black, "page {index} at {at:?}");
            }
        }
    }

    #[test]
    fn rows_that_are_not_whole_and_pages_without_any_are_refused() {
        assert!(RasterRows::new(0, RasterSpace::Gray).is_err());
        assert!(RasterRows::new(4, RasterSpace::Cmyk).unwrap().push(&[0; 15]).is_err());
        let mut pdf = RasterPdf::default();
        assert!(pdf.page((10.0, 10.0), RasterRows::new(4, RasterSpace::Rgb).unwrap(), Mirror::default()).is_err());
        assert_eq!(pdf.finish("Empty"), Err(PdfError::NoPages));
    }
}
