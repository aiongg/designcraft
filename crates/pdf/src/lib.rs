//! DesignCraft PDF export (print), written with `krilla`.
//!
//! [`export_pdf`] writes one PDF page per document page (or per spread) and mirrors the renderer's
//! walk (`designcraft-render`): layers back to front, parent items first (with page-number markers
//! resolved for each page), then the spread's own items. What goes into the file:
//!
//! - **Boxes:** MediaBox = trim + bleed (+ room for printer's marks), TrimBox = the page, BleedBox =
//!   page + document bleed. Content is clipped to the bleed box.
//! - **Vectors:** fills (solid and gradient swatches), strokes with alignment, dashes, caps, joins
//!   and miter limits, corner options, opacity and blend modes (transparency groups), the simple
//!   drop shadow.
//! - **Colour:** CMYK as DeviceCMYK, RGB as DeviceRGB, Gray as DeviceGray, spot swatches (and their
//!   tints) as `/Separation` with the swatch's own values as the alternate space, `[Registration]`
//!   as `/Separation /All`.
//!   Gradient stops on swatches shade in their inks: one spot with tints of itself or `[Paper]`
//!   as a `/Separation` shading, a spot with process inks or a second spot as `/DeviceN`
//!   (process colorants first; not in PDF/A, which goes to process color with a warning), and in
//!   print a process gradient to `[Paper]` as DeviceCMYK. Plain-color stops keep their own
//!   space; gradients mixing RGB with CMYK or Gray are converted to RGB with an export warning
//!   (into an sRGB Output destination every stop is RGB, without a warning).
//! - **Overprint:** Overprint Fill, Stroke and Gap, overprinting text and 100% [Black] (when
//!   Appearance of Black says so) as `/op` and `/OP` with `/OPM 1`; left out of PDF/A.
//! - **Images:** clipped to their frame; JPEG data is passed through, PNG/GIF/WebP are embedded
//!   losslessly. Compression ([`PdfOptions::compression`], craft-pdf's settings model)
//!   downsamples colour, greyscale and monochrome images (told from their pixels) above a
//!   resolution (pixel width over the widest placement drawn; bicubic, average or subsample, with
//!   colour weighted by alpha) and writes opaque colour and grey ones
//!   as JPEG at the class's quality when its codec is `jpeg` ([`PdfOptions::compress_images`]:
//!   quality 90 for `auto`); a JPEG is re-encoded only when downsampled, cropped
//!   ([`PdfOptions::crop_to_frames`]) or converted (below). CMYK
//!   rasters keep their inks (TIFF, Photoshop, JPEG) and go in as CMYK JPEG when they are opaque
//!   and the colour class's codec is `jpeg`, or `auto` with a JPEG source, else lossless; PDF/A takes them as RGB. PDF/X-4 and PDF/A images are written without interpolation.
//!   In PDF/X-4 an RGB image without a PDF 1.6-compatible profile of its own carries sRGB
//!   (`assets/icc/sRGB-v2-magic.icc`).
//! - **Output colour conversion** ([`PdfOptions::output`]): Convert to Destination turns RGB
//!   colours and rasters into a CMYK destination profile, and working-space CMYK too when the
//!   destination is another profile (by its ICC data, not its name); a CMYK JPEG with a CMYK
//!   profile of its own is converted from that profile unless it is the destination. Preserve
//!   Numbers keeps CMYK numbers. A CMYK destination is the blending space and, in PDF/X only, the output intent. Grey
//!   stays grey; placed PDF and SVG content and images that can't be decoded keep their own
//!   colours, with a warning; PDF/A is left RGB, with a warning for a CMYK destination.
//!   An sRGB destination (with either conversion) writes RGB only, in PDF/A too: RGB colours in
//!   another working space convert into sRGB, or keep their numbers with Preserve Numbers, CMYK colours and
//!   rasters as RGB, spot colours and `[Registration]` as process colours, blending in RGB and no
//!   CMYK profile, except what placed PDF and SVG content brings; PDF/X leaves it out with a warning.
//! - **Text as real text:** the composed glyph runs are emitted with embedded, subsetted fonts and a
//!   Unicode mapping taken from the story text (ligatures, page numbers and inserted hyphens get the
//!   right characters), so text is selectable and searchable.
//! - **Marks:** crop marks, bleed marks and a page-information line, drawn in `[Registration]`.
//! - **Standards:** PDF/A-2b through krilla's validator and PDF/X-4 output intent/identification
//!   with built-in conformance checks. PDF/X-1a:2003 is the PDF/X-4 print file flattened by
//!   craft-prepress (no transparency, only DeviceCMYK, DeviceGray, Separation and DeviceN) and
//!   written by krilla as PDF 1.4 with the PDF/X-1a identification. PDF/X-3:2003 is that file named PDF/X-3. `designcraft-cli validate-pdf` exposes those checks for CI.
//!
//! - **Structure:** tagged PDF, bookmarks, hyperlinks and document layers as optional content groups.
//! - **The last pass** ([`finish`]): page thumbnails, fax and run-length codecs for 1-bit images, a
//!   linearized file, and AES passwords and permissions.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]
#![forbid(unsafe_code)]

mod color_out;
mod export;
mod finish;
mod flatten;
mod gradient_inks;
pub mod inks;
pub mod joboptions;
mod links;
mod marks;
mod text;

mod default_cmyk;
mod forms;
mod optional_content;
mod pdfx;
mod pdfx1a;
mod pdfx3;
mod profiles;
mod scope;
mod svg_options;
mod text_black;
mod transitions;
mod version;
mod whole_fonts;
pub use craft_pages::imposition::Binding;
pub use export::{
    BlankCheck, BookletConflict, BookletKind, BookletOptions, BookletPart, BookletPlan, BookletSpread, ConflictCode, ConflictLevel, Contents, Face,
    GrayPage, GuideLine, MAX_BOOKLET_PARTS, Mirror, OutputGuidance, Place, PlacedImage, RasterBudget, RasterPdf, RasterRows, RasterSpace,
    Sheet as PageSheet, SheetImage, SpotObject, drawn_children, drawn_graphics, export_booklet, export_contents, export_pdf, export_pdf_with_report,
    export_pdf_with_report_progress, export_pdf_with_report_progress_cancel, gray_pdf, is_monochrome, item_exported, layer_exported, merge_pdfs,
    output_guidance, page_guide_lines, page_sheets, placed_images, plan_booklet, print_color, sheet_areas, sheet_images, sheet_labels, sheet_sizes,
    sheet_spreads, sheets, shown_parent_items, spot_inks, too_new, write_booklet,
};
pub use finish::{Finish, Finished, Protection, Thumbnail, finish};
pub use flatten::{
    BLENDING, PageFlattening, PageRegion, RasterReason, RegionKind, analyze_page, has_overprint, has_transparency, layers_warning, page_layers,
    spots_within, to_pdf13,
};
pub use marks::{mark_warnings, print_margins};
pub use pdfx::{check_pdfx4, first_page_components, has_rgb_groups, make_pdfx4, pdfx_version, unembedded_font_names};
pub use pdfx1a::check_pdfx1a;
pub use pdfx3::check_pdfx3;
pub use profiles::{ProfilePolicy, check_profiles};
pub use scope::{ExportScope, LayerSet, PrintedGuides};
pub use text_black::text_as_black;
pub use transitions::{add_blend_space, add_catalog_entries, add_page_entries, add_transitions, first_page_ref};
pub use version::{mark_pdf13, mark_version};

/// What keeps `pdf` from meeting `standard`, by this crate's checkers. None for PDF/A, which is written only when it is
/// met, and without a standard.
pub fn standard_issues(standard: Standard, pdf: &[u8]) -> Vec<String> {
    let mut issues = match standard {
        Standard::PdfX4 => check_pdfx4(pdf),
        Standard::PdfX1a => check_pdfx1a(pdf),
        Standard::PdfX3 => check_pdfx3(pdf),
        Standard::None | Standard::PdfA2b => Vec::new(),
    };
    // A checker's `warning: …` is no miss of the standard.
    issues.retain(|issue| !issue.starts_with("warning: "));
    issues
}

/// PDF standard to target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Standard {
    /// Plain PDF 1.7.
    #[default]
    None,
    /// PDF/X-4 (PDF 1.6, trim/bleed boxes, output intent and identification).
    PdfX4,
    /// PDF/X-1a:2003 (PDF 1.4, CMYK and spot only, no transparency): the PDF/X-4 file flattened.
    PdfX1a,
    /// PDF/X-3:2003 (PDF 1.4, no transparency): the PDF/X-1a file, identified as PDF/X-3.
    PdfX3,
    /// PDF/A-2b (archival; validated by krilla).
    PdfA2b,
}

impl Standard {
    /// `none`, `x4` / `pdfx4` / `PDF/X-4`, `x1a` / `pdfx1a` / `PDF/X-1a:2003`, `x3` / `pdfx3` /
    /// `PDF/X-3:2003`, `a2b` / `pdfa2b` / `PDF/A-2b`.
    pub fn parse(s: &str) -> Option<Self> {
        let k: String = s.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
        match k.as_str() {
            "" | "none" => Some(Self::None),
            "x4" | "pdfx4" | "pdfx42008" | "pdfx42010" => Some(Self::PdfX4),
            "x1a" | "pdfx1a" | "pdfx1a2003" => Some(Self::PdfX1a),
            "x3" | "pdfx3" | "pdfx32003" => Some(Self::PdfX3),
            "a2b" | "pdfa2b" => Some(Self::PdfA2b),
            _ => None,
        }
    }

    /// PDF/X: a CMYK output intent, trim boxes, no interpolation.
    pub fn is_pdfx(self) -> bool {
        matches!(self, Self::PdfX4 | Self::PdfX1a | Self::PdfX3)
    }

    /// Files of this standard have no transparency and only inks: craft-prepress flattens them.
    pub fn flattens(self) -> bool {
        matches!(self, Self::PdfX1a | Self::PdfX3)
    }

    /// The standard's name as a warning says it.
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "PDF",
            Self::PdfX4 => "PDF/X-4",
            Self::PdfX1a => "PDF/X-1a",
            Self::PdfX3 => "PDF/X-3",
            Self::PdfA2b => "PDF/A-2b",
        }
    }
}

/// Printer's marks (Export PDF and Print › Marks and Bleed).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marks {
    pub crop: bool,
    pub bleed: bool,
    /// A circle with a cross in the middle of each side.
    pub registration: bool,
    /// Patches of the process inks along the top.
    pub color_bars: bool,
    /// Document title, page name, date — in the slug area under the page.
    pub page_info: bool,
    pub style: MarkStyle,
    /// Line weight in points (0.25 default); drawn at [`Marks::MIN_WEIGHT`] to [`Marks::MAX_WEIGHT`].
    pub weight: f64,
    /// Distance of the marks from the trim edge in points (6 default). Marks never start inside
    /// the bleed.
    pub offset: f64,
}

/// How crop marks are drawn. The other marks are the same in every style.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MarkStyle {
    /// One stroke on each trim line at each corner.
    #[default]
    Default,
    /// Double corner marks: each crop stroke again 3 mm further out, and a stroke across the middle of
    /// each side.
    Japanese,
}

/// The slug area an export includes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Slug {
    #[default]
    Off,
    /// The document's (`DocSettings::slug`).
    Document,
    /// The export's own (top, bottom, inside, outside), in points.
    Own([f64; 4]),
}

impl Marks {
    pub const NONE: Marks = Marks {
        crop: false,
        bleed: false,
        registration: false,
        color_bars: false,
        page_info: false,
        style: MarkStyle::Default,
        weight: 0.25,
        offset: 6.0,
    };
    /// Crop marks, bleed marks and page information, which `marks: true` stands for.
    pub const ALL: Marks = Marks { crop: true, bleed: true, page_info: true, ..Marks::NONE };
    pub const MIN_WEIGHT: f64 = 0.05;
    /// A third of a crop mark's length, so that a registration circle stays in its band.
    pub const MAX_WEIGHT: f64 = 6.0;

    pub fn any(&self) -> bool {
        self.crop || self.bleed || self.registration || self.color_bars || self.page_info
    }
}

impl Default for Marks {
    fn default() -> Self {
        Self::NONE
    }
}

pub use craft_pdf::settings::{
    Changes, ColorConversion, Compatibility, CompressionSettings, DOCUMENT_CMYK, Downsample, ImageCodec, ImageCompression, JpegQuality, MonoCodec,
    MonoCompression, OutputSettings, Printing, SecuritySettings,
};

/// The JPEG quality (1–100) an Image Quality choice is written at.
pub fn jpeg_quality(q: JpegQuality) -> u8 {
    match q {
        JpegQuality::Maximum => 95,
        JpegQuality::High => 80,
        JpegQuality::Medium => 60,
        JpegQuality::Low => 40,
        JpegQuality::Minimum => 20,
    }
}

/// The codecs of monochrome images: Flate, and the three [`finish`] turns it into.
pub const MONO_CODECS: [MonoCodec; 4] = [MonoCodec::Zip, MonoCodec::CcittG3, MonoCodec::CcittG4, MonoCodec::RunLength];

/// The codecs this writer produces, by class: colour and greyscale images as JPEG or Flate
/// (`auto`, `zip`, `jpeg`), monochrome images as one of [`MONO_CODECS`]. Anything else is refused, naming
/// the setting and the values it takes.
pub fn check_compression(c: &CompressionSettings) -> Result<()> {
    const IMAGE_CODECS: [ImageCodec; 3] = [ImageCodec::Auto, ImageCodec::Zip, ImageCodec::Jpeg];
    for (class, codec) in [("color", c.color.compression), ("gray", c.gray.compression)] {
        if !IMAGE_CODECS.contains(&codec) {
            return Err(PdfError::Unsupported(format!("compression.{class}.compression `{}` can't be written: use auto, zip or jpeg", codec.id())));
        }
    }
    if !MONO_CODECS.contains(&c.mono.compression) {
        let ids = MONO_CODECS.map(MonoCodec::id).join(", ");
        return Err(PdfError::Unsupported(format!("compression.mono.compression `{}` can't be written: use one of {ids}", c.mono.compression.id())));
    }
    Ok(())
}

/// Refuse resolutions outside craft-pdf's range for Compression, naming the setting
/// (`compression.color.ppi must be …`).
pub fn check_compression_values(c: &CompressionSettings) -> Result<()> {
    craft_pdf::settings::PdfSettings { compression: c.clone(), ..Default::default() }.check_values().map_err(|e| PdfError::Unsupported(e.message))
}

/// The longest output condition, identifier and registry name, in characters.
const MAX_CONDITION_TEXT: usize = 100;

/// Refuse Output settings this export doesn't honour, naming the setting. It converts colours
/// (`conversion`, `destination`, a CMYK profile or sRGB) and writes in PDF/X the output intent (`outputIntent`,
/// `outputCondition`, `outputConditionId`, `registry`: up to 100 characters each, without control
/// characters; whether the profile is one a PDF/X file takes is checked when exporting). It
/// writes no trapping key, and takes the profiles to include from [`PdfOptions::profiles`].
pub fn check_output(o: &OutputSettings) -> Result<()> {
    if let Some(policy) = o.profiles {
        return Err(PdfError::Unsupported(format!("output.profiles `{}`: the policy is `PdfOptions::profiles`", policy.id())));
    }
    for (key, v) in [("outputCondition", &o.output_condition), ("outputConditionId", &o.output_condition_id), ("registry", &o.registry)] {
        if v.chars().any(char::is_control) {
            return Err(PdfError::Unsupported(format!("output.{key} can't have line breaks or other control characters")));
        }
        if v.trim().chars().count() > MAX_CONDITION_TEXT {
            return Err(PdfError::Unsupported(format!("output.{key} can have up to {MAX_CONDITION_TEXT} characters")));
        }
    }
    if o.trapped {
        return Err(PdfError::Unsupported("output.trapped can't be honoured: this export doesn't trap, so it doesn't mark the file trapped".into()));
    }
    Ok(())
}

/// Refuse passwords a file of PDF version `version` without a standard can't carry.
pub fn check_security(s: &SecuritySettings, version: Compatibility) -> Result<()> {
    s.check(craft_pdf::settings::Standard::None, version).map_err(|e| PdfError::Unsupported(e.message))
}

/// Whether Output converts into sRGB: the destination [`designcraft_color::cms::SRGB`] with
/// either conversion. Preserve Numbers keeps the numbers of RGB colours, Convert to Destination
/// converts those of another RGB working space; CMYK becomes RGB either way.
pub fn srgb_destination(o: &OutputSettings) -> bool {
    o.conversion != ColorConversion::None && o.destination.trim() == designcraft_color::cms::SRGB
}

/// Whether an export writes RGB only, with no CMYK and no CMYK profile: PDF/A, and an Output
/// conversion into sRGB outside PDF/X (whose output is CMYK).
pub fn rgb_output(opts: &PdfOptions) -> bool {
    opts.standard == Standard::PdfA2b || (srgb_destination(&opts.output) && !opts.standard.is_pdfx())
}

/// The longest side of a PDF page, in points (200 in).
pub const MAX_PAGE_SIDE: f64 = 14_400.0;

/// An output page with its name(s) and its full size in points, bleed and marks included.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetSize {
    pub label: String,
    pub width: f64,
    pub height: f64,
}

impl SheetSize {
    /// Whether the page is larger than a PDF page can be.
    pub fn oversized(&self) -> bool {
        // Unit conversions leave a page of exactly 200 in a hair over.
        self.width.max(self.height) > MAX_PAGE_SIDE + 0.01
    }
}

/// Export options.
#[derive(Clone, Debug)]
pub struct PdfOptions {
    /// 0-based absolute page indices to export, in order; `None` = all pages.
    pub pages: Option<Vec<usize>>,
    /// One PDF page per spread (spreads containing any chosen page) instead of per page.
    pub spreads: bool,
    /// Include the bleed around each page: the document bleed (`DocSettings::bleed`), or
    /// `bleed_override`.
    pub bleed: bool,
    /// Bleed amounts (top, bottom, inside, outside) in points used instead of the document's
    /// (Marks and Bleeds › Use Document Bleed Settings off). Only with `bleed`.
    pub bleed_override: Option<[f64; 4]>,
    /// Include Slug Area: what lies in the slug prints, and each page's media box takes it in.
    pub slug: Slug,
    pub marks: Marks,
    pub standard: Standard,
    /// The PDF version asked for; `None` is the standard's. Read [`Self::version`]. At PDF 1.3,
    /// except for a standard that flattens ([`Standard::flattens`]), the writer writes the file with
    /// the PDF 1.4 settings, and the caller then calls [`to_pdf13`].
    pub compatibility: Option<Compatibility>,
    /// Write colour and greyscale images whose class's codec is `auto` as JPEG quality 90 when
    /// they have no transparency. A JPEG is passed through unchanged unless it is downsampled,
    /// cropped or converted; a CMYK raster (placed, or converted into the Output destination) is never made
    /// JPEG by this alone.
    pub compress_images: bool,
    /// Compression: downsampling and codec per image class ([`check_compression`] lists the
    /// codecs this writer produces). Its `compress_text` is not read here: [`Self::compress`]
    /// carries it.
    pub compression: CompressionSettings,
    /// Compression of placed images when it differs from [`Self::compression`], which the
    /// pictures an exporter made itself ([`designcraft_doc::AssetRole::Rendered`]) keep to:
    /// Print's Send Data.
    pub placed_compression: Option<CompressionSettings>,
    /// Draw every placed graphic as its crossed frame
    /// ([`designcraft_doc::Document::with_placeholder_graphics`]).
    pub placeholder_graphics: bool,
    /// Embed a font with all its glyphs when at least this share (0–100 %) of them is used; at 100 none is.
    /// Otherwise, and for the fonts [`ExportReport::subset_fallbacks`] names, only those used.
    pub font_subset_percent: f64,
    /// Output: colour conversion to a CMYK destination or to sRGB, craft-pdf's settings model
    /// ([`check_output`] lists what this export honours).
    pub output: OutputSettings,
    /// Profile Inclusion Policy; `None` writes the CMYK profile print output needs and leaves images theirs.
    pub profiles: Option<ProfilePolicy>,
    /// The layers and objects to draw.
    pub scope: ExportScope,
    /// The guides to draw over each page, under the marks.
    pub guides: PrintedGuides,
    /// Text As Black: the black that text is drawn in instead of its own colour (see
    /// [`text_as_black`] for the text this leaves alone), written as it is, without the Output
    /// conversion. `None` keeps the text's colours.
    pub text_black: Option<designcraft_color::Color>,
    /// Soft drop shadows are drawn in the inks of their own colour, not as RGB images of the objects:
    /// for a PDF that plates are made from. PDF/X-1a always does.
    pub ink_shadows: bool,
    /// The intent every colour and image converts with into an Output destination, except an image
    /// with an intent of its own; `None` takes the document's intents.
    pub conversion_intent: Option<designcraft_color::cms::Intent>,
    /// Flate-compress content streams.
    pub compress: bool,
    /// Title for the metadata; `None` = the document title.
    pub title: Option<String>,
    pub author: Option<String>,
    /// Creation date as Unix seconds (UTC). `None` takes `SOURCE_DATE_EPOCH` when it names a date
    /// a PDF can hold, else the clock (native) / omitted (wasm).
    pub created: Option<i64>,
    /// Tagged PDF: stories become paragraphs in reading order, graphics figures with their alt
    /// text, parent-page items and printer's marks artifacts.
    pub tagged: bool,
    /// Interactive PDF: placed video and sound are embedded and play in Screen annotations.
    pub media: bool,
    /// Write the bookmarks as the file's outline.
    pub bookmarks: bool,
    /// Write hyperlinks as link annotations; without them the text and frames are drawn all the same.
    pub hyperlinks: bool,
    /// Create PDF Layers: each of these layers is an optional content group (top layer first), and what
    /// is drawn on it is inside the group. `None` writes the layers as plain page content. Which layers
    /// are drawn at all is the document's own choice (visible and printable).
    pub layers: Option<std::sync::Arc<Vec<LayerGroup>>>,
    /// Visible Guides and Grids: hairlines drawn over the pages they cross, as artifacts.
    pub layout_guides: std::sync::Arc<Vec<LayoutGuideLine>>,
    /// A font with at most this many glyphs is embedded whole, whatever [`Self::font_subset_percent`] says.
    pub font_subset_threshold: u32,
    /// Crop Image Data to Frames: leave out the pixels of a placed image that no frame shows.
    pub crop_to_frames: bool,
    /// Cut a page larger than [`MAX_PAGE_SIDE`], with its bleed and marks, to that size from its top
    /// left corner. Without it such a page is written at its size ([`sheet_sizes`] tells).
    pub crop_oversized: bool,
    /// Write form fields (true by default). Off, a field's frame is drawn as any other frame, for pages that are drawn into
    /// another PDF, which doesn't take their fields.
    pub form_fields: bool,
    /// PDF/X-1a and PDF/X-3: the resolution (pixels per inch) of the pictures the flattener makes on pages
    /// without settings in [`Self::flatten`].
    pub flatten_dpi: f32,
    /// The settings each spread (its index in the document) is flattened with; the others keep
    /// their transparency, except in PDF/X-1a and PDF/X-3. For CMYK print output ([`print_color`]), whose pages
    /// this writer flattens itself.
    pub flatten: std::collections::BTreeMap<usize, designcraft_doc::FlattenerSettings>,
    /// Where flattening mixes spot inks with other inks, they become process colour.
    pub spot_overlaps_to_process: bool,
    /// Soft drop shadows drawn as their shadow color through a coverage mask, by item id (spread
    /// items only). Items without one draw the simple offset silhouette.
    pub shadows: std::sync::Arc<std::collections::HashMap<designcraft_doc::ItemId, ShadowMask>>,
}

/// A document layer written as an optional content group ([`PdfOptions::layers`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerGroup {
    pub layer: designcraft_doc::LayerId,
    pub name: String,
    /// Whether the group is on when the file opens.
    pub visible: bool,
}

/// One guide or grid line of a spread, in spread coordinates ([`PdfOptions::layout_guides`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutGuideLine {
    pub spread: usize,
    pub from: designcraft_geom::Point,
    pub to: designcraft_geom::Point,
    /// The line's colour on screen.
    pub rgb: [u8; 3],
}

impl PdfOptions {
    /// The compression an image of an asset with `role` takes.
    pub(crate) fn compression_of(&self, role: designcraft_doc::AssetRole) -> &CompressionSettings {
        match role {
            designcraft_doc::AssetRole::Rendered => &self.compression,
            _ => self.placed_compression.as_ref().unwrap_or(&self.compression),
        }
    }
}

/// A soft drop shadow's coverage over `rect` (spread coordinates): `width` × `height` greys,
/// 255 = the shadow color at full strength. Its opacity is in the coverage.
#[derive(Clone, Debug, PartialEq)]
pub struct ShadowMask {
    pub rect: designcraft_geom::Rect,
    pub width: u32,
    pub height: u32,
    pub coverage: std::sync::Arc<Vec<u8>>,
}

impl PdfOptions {
    /// The bleed around each page (top, bottom, inside, outside): `bleed_override`, else the
    /// document's; none without `bleed`. Negative or non-finite amounts count as 0.
    pub fn bleed_amounts(&self, doc: &designcraft_doc::Document) -> [f64; 4] {
        if !self.bleed {
            return [0.0; 4];
        }
        self.bleed_override.unwrap_or(doc.settings.bleed).map(non_negative)
    }

    /// The slug area (top, bottom, inside, outside) each page includes; `None` when it is left out.
    /// Negative or non-finite amounts count as 0.
    pub fn slug_amounts(&self, doc: &designcraft_doc::Document) -> Option<[f64; 4]> {
        match self.slug {
            Slug::Off => None,
            Slug::Document => Some(doc.settings.slug.map(non_negative)),
            Slug::Own(amounts) => Some(amounts.map(non_negative)),
        }
    }
}

/// An amount in points as a box edge can take it: negative or non-finite is 0.
fn non_negative(v: f64) -> f64 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            pages: None,
            spreads: false,
            bleed: false,
            bleed_override: None,
            slug: Slug::Off,
            marks: Marks::NONE,
            standard: Standard::None,
            compatibility: None,
            compress_images: false,
            compression: CompressionSettings::default(),
            placed_compression: None,
            placeholder_graphics: false,
            font_subset_percent: 100.0,
            output: OutputSettings::default(),
            profiles: None,
            scope: ExportScope::default(),
            guides: PrintedGuides::default(),
            text_black: None,
            conversion_intent: None,
            ink_shadows: false,
            compress: true,
            title: None,
            author: None,
            created: None,
            tagged: false,
            media: false,
            bookmarks: true,
            hyperlinks: true,
            layers: None,
            layout_guides: Default::default(),
            font_subset_threshold: 0,
            crop_to_frames: false,
            crop_oversized: false,
            form_fields: true,
            flatten_dpi: 300.0,
            flatten: Default::default(),
            spot_overlaps_to_process: false,
            shadows: Default::default(),
        }
    }
}

/// Bytes plus non-fatal warnings (features approximated or dropped).
#[derive(Clone, Debug)]
pub struct ExportReport {
    pub bytes: Vec<u8>,
    pub pages: usize,
    pub warnings: Vec<String>,
    /// What keeps the file from meeting its standard, without the standard's name; each is a
    /// warning too.
    pub standard_issues: Vec<String>,
    /// The placed files that weren't found, each with its warning in `warnings`.
    pub not_found: Vec<(designcraft_doc::AssetId, String)>,
    /// What flattening did to each PDF page ([`PdfOptions::flatten`]); empty when none was asked for.
    pub flattened: Vec<PageFlattening>,
    /// The fonts [`PdfOptions::font_subset_percent`] asked to embed whole that kept their subset:
    /// their licence, their format or a glyph they hold doesn't allow it.
    pub subset_fallbacks: Vec<String>,
}

/// Where an export is, reported to the callback of [`export_pdf_with_report_progress`].
///
/// `phase` is a short name for a status line: `preparing` (parsing placed files and fonts),
/// `flattening`, `rasterizing` (the engine's own steps, when it reports them), `pages` (writing
/// the sheets) or `finishing` (serializing the file). `done` of `total` pages is meaningful
/// during `pages`; the other phases set both to 0. `page` names the sheet being written then
/// (pages: `1`; a spread: `1–2`), and is empty in the other phases.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExportProgress {
    pub phase: &'static str,
    pub done: usize,
    pub total: usize,
    pub page: String,
}

impl ExportProgress {
    /// A phase that is not measured in pages.
    pub fn phase(phase: &'static str) -> Self {
        Self { phase, done: 0, total: 0, page: String::new() }
    }

    /// A page of `total` written (`done` pages are already written).
    pub fn page(done: usize, total: usize) -> Self {
        Self { phase: "pages", done, total, page: String::new() }
    }

    /// A page of `total` written, naming the sheet (`page`) as the document does.
    pub fn page_labeled(done: usize, total: usize, page: &str) -> Self {
        Self { phase: "pages", done, total, page: page.to_string() }
    }

    /// The fraction written, 0.0–1.0 (0.0 for a phase that is not measured in pages).
    pub fn fraction(&self) -> f32 {
        if self.total == 0 { 0.0 } else { (self.done as f32 / self.total as f32).clamp(0.0, 1.0) }
    }
}

/// What made an export fail ([`PdfError::Failed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// A placed image or PDF.
    Image,
    Font,
    Memory,
    /// A page the file can't hold.
    Layout,
    Standard,
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum PdfError {
    #[error("nothing to export (no pages selected)")]
    NoPages,
    #[error("page {0} does not exist")]
    BadPage(usize),
    #[error("PDF writer error: {0}")]
    Write(String),
    /// [`Self::Write`] whose cause is known: `item` names the image, placed PDF or font at fault.
    #[error("PDF writer error: {message}")]
    Failed { on: Failure, item: Option<String>, message: String },
    /// A setting this writer can't honour.
    #[error("{0}")]
    Unsupported(String),
    #[error("export cancelled")]
    Cancelled,
    /// A page side past the longest a PDF page has, 14,400 pt.
    #[error("the page with its bleed, slug and marks is larger than 200 in")]
    PageTooLarge,
}

pub type Result<T> = std::result::Result<T, PdfError>;

impl From<craft_pdf::write::WriteError> for PdfError {
    fn from(error: craft_pdf::write::WriteError) -> Self {
        let message = error.to_string();
        match export::failure_kind(&error) {
            Some(on) => Self::Failed { on, item: None, message },
            None => Self::Write(message),
        }
    }
}

#[cfg(test)]
mod para_rule_tests;
#[cfg(test)]
mod print_tests;
#[cfg(test)]
mod rtl_tests;
#[cfg(test)]
mod send_data_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod x1a_tests;

// Run the same public API/output contracts with the unit-only colliding cache hasher as well
// as the production RandomState used by the integration-test executable.
#[cfg(test)]
extern crate self as designcraft_pdf;
#[cfg(test)]
#[path = "../tests/support/image_content_cache_contract.rs"]
mod image_content_cache_collision_exports;
#[cfg(test)]
#[path = "../tests/support/image_fixtures.rs"]
mod image_fixtures;
