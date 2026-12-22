//! `file.pdfSummary`: the settings of an export in words, by category, with a warning where a
//! setting has no effect or stops the export.

use designcraft_pdf::{ColorConversion, Compatibility, Standard};

use super::pdf_options::PdfJob;
use super::pdf_rules::{PdfState, asked, unavailable};
use super::{Result, Session, Value, bad, json, str_param};

const ID: &str = "file.pdfSummary";

const CATEGORIES: [&str; 7] = ["Standard and Compatibility", "General", "Compression", "Marks and Bleeds", "Output", "Advanced", "Security"];

/// A setting: its category (by position in [`CATEGORIES`]), label, key (dotted inside an object) and
/// the words for the value the command takes when the key is left out.
struct Row(usize, &'static str, &'static str, &'static str);

const ROWS: &[Row] = &[
    Row(0, "Standard", "standard", "None"),
    Row(0, "Compatibility", "compatibility", ""),
    Row(1, "Pages", "pages", "All"),
    Row(1, "Spreads", "spreads", "Off"),
    Row(1, "Create Separate PDF Files", "separateFiles", "Off"),
    Row(1, "Suffix", "fileSuffix", "Page Number"),
    Row(1, "View", "view", "Default"),
    Row(1, "Layout", "pageLayout", "Default"),
    Row(1, "Open in Full Screen Mode", "fullScreen", "Off"),
    Row(1, "Embed Page Thumbnails", "thumbnails", "Off"),
    Row(1, "Optimize for Fast Web View", "fastWebView", "Off"),
    Row(1, "Create PDF Layers", "createLayers", "Off"),
    Row(1, "Export Layers", "exportLayers", "Visible and Printable Layers"),
    Row(1, "Bookmarks", "bookmarks", "On"),
    Row(1, "Hyperlinks", "hyperlinks", "On"),
    Row(1, "Visible Guides and Grids", "guides", "Off"),
    Row(1, "Non-Printing Objects", "includeNonPrinting", "Off"),
    Row(1, "Include Hidden Spreads", "includeHiddenSpreads", "Off"),
    Row(1, "Video and Sound", "media", "Off"),
    Row(1, "Tagged PDF", "tagged", "Off"),
    Row(2, "Color Images: Downsampling", "compression.color.downsample", "None"),
    Row(2, "Color Images: Resolution (ppi)", "compression.color.ppi", "300"),
    Row(2, "Color Images: For images above (ppi)", "compression.color.abovePpi", ""),
    Row(2, "Color Images: Compression", "compression.color.compression", "Automatic"),
    Row(2, "Color Images: Image Quality", "compression.color.quality", "Maximum"),
    Row(2, "Grayscale Images: Downsampling", "compression.gray.downsample", "None"),
    Row(2, "Grayscale Images: Resolution (ppi)", "compression.gray.ppi", "300"),
    Row(2, "Grayscale Images: For images above (ppi)", "compression.gray.abovePpi", ""),
    Row(2, "Grayscale Images: Compression", "compression.gray.compression", "Automatic"),
    Row(2, "Grayscale Images: Image Quality", "compression.gray.quality", "Maximum"),
    Row(2, "Monochrome Images: Downsampling", "compression.mono.downsample", "None"),
    Row(2, "Monochrome Images: Resolution (ppi)", "compression.mono.ppi", "1200"),
    Row(2, "Monochrome Images: For images above (ppi)", "compression.mono.abovePpi", ""),
    Row(2, "Monochrome Images: Compression", "compression.mono.compression", "ZIP"),
    Row(2, "Compress Text and Line Art", "compression.compressText", "On"),
    Row(2, "Crop Image Data to Frames", "compression.cropToFrames", "Off"),
    Row(3, "Crop Marks", "marks.crop", "Off"),
    Row(3, "Bleed Marks", "marks.bleed", "Off"),
    Row(3, "Page Information", "marks.pageInfo", "Off"),
    Row(3, "Weight", "marks.weight", "0.25"),
    Row(3, "Offset", "marks.offset", "6"),
    Row(3, "Include document bleed", "bleed", "Off"),
    Row(4, "Color Conversion", "output.conversion", "No Color Conversion"),
    Row(4, "Destination", "output.destination", "Document CMYK"),
    Row(4, "Profile Inclusion Policy", "output.profiles", "Default"),
    Row(4, "Output Intent Profile Name", "output.outputIntent", "Default"),
    Row(4, "Output Condition Name", "output.outputCondition", "None"),
    Row(4, "Output Condition Identifier", "output.outputConditionId", "None"),
    Row(4, "Registry Name", "output.registry", "None"),
    Row(5, "Subset fonts below (% of characters used)", "fontSubsetPercent", "100"),
    Row(5, "Transparency Flattener", "flatten", "None"),
    Row(5, "Ignore Spread Overrides", "ignoreSpreadOverrides", "Off"),
    Row(6, "Printing Allowed", "security.printing", "High Resolution"),
    Row(6, "Changes Allowed", "security.changes", "Any Except Extracting Pages"),
    Row(6, "Copying of text, images and other content", "security.copy", "On"),
    Row(6, "Text access for screen readers", "security.screenReader", "On"),
    Row(6, "Plaintext metadata", "security.plaintextMetadata", "On"),
];

/// The words for the ids a key takes; an id that isn't here is said as it is.
const WORDS: &[(&str, &str, &str)] = &[
    ("fileSuffix", "pageNumber", "Page Number"),
    ("view", "fitPage", "Fit Page"),
    ("view", "fitWidth", "Fit Width"),
    ("view", "actual", "Actual Size"),
    ("pageLayout", "single", "Single Page"),
    ("pageLayout", "continuous", "Continuous"),
    ("pageLayout", "twoUp", "Two-Up (Facing)"),
    ("pageLayout", "twoUpCover", "Two-Up (Cover Page)"),
    ("pageLayout", "twoUpContinuous", "Two-Up Continuous"),
    ("exportLayers", "all", "All Layers"),
    ("exportLayers", "visible", "Visible Layers"),
    ("exportLayers", "visibleAndPrintable", "Visible and Printable Layers"),
    ("downsample", "none", "None"),
    ("downsample", "average", "Average"),
    ("downsample", "bicubic", "Bicubic"),
    ("downsample", "subsample", "Subsampling"),
    ("compression", "auto", "Automatic"),
    ("compression", "jpeg", "JPEG"),
    ("compression", "zip", "ZIP"),
    ("compression", "ccittG3", "CCITT Group 3"),
    ("compression", "ccittG4", "CCITT Group 4"),
    ("compression", "runLength", "Run Length"),
    ("quality", "maximum", "Maximum"),
    ("quality", "high", "High"),
    ("quality", "medium", "Medium"),
    ("quality", "low", "Low"),
    ("quality", "minimum", "Minimum"),
    ("conversion", "none", "No Color Conversion"),
    ("conversion", "destination", "Convert to Destination"),
    ("conversion", "preserveNumbers", "Convert to Destination (Preserve Numbers)"),
    ("profiles", "none", "Don't Include Profiles"),
    ("profiles", "all", "Include All Profiles"),
    ("profiles", "rgbAndTaggedCmyk", "Include All RGB and Tagged Source CMYK Profiles"),
    ("profiles", "taggedSource", "Include Tagged Source Profiles"),
    ("profiles", "destination", "Include Destination Profile"),
    ("flatten", "high", "High Resolution"),
    ("flatten", "medium", "Medium Resolution"),
    ("flatten", "low", "Low Resolution"),
    ("printing", "none", "None"),
    ("printing", "low", "Low Resolution (150 dpi)"),
    ("printing", "high", "High Resolution"),
    ("changes", "none", "None"),
    ("changes", "pages", "Inserting, Deleting, and Rotating Pages"),
    ("changes", "forms", "Filling in Form Fields and Signing"),
    ("changes", "comments", "Commenting, Filling in Form Fields, and Signing"),
    ("changes", "any", "Any Except Extracting Pages"),
];

/// The value at `key`, a dotted path of `p`; `marks: true` is every mark.
fn at<'a>(p: &'a Value, key: &str) -> Option<&'a Value> {
    let mut v = p;
    for step in key.split('.') {
        if let (Value::Bool(_), "crop" | "bleed" | "pageInfo") = (v, step) {
            return Some(v);
        }
        v = v.get(step)?;
    }
    (!v.is_null()).then_some(v)
}

fn words(key: &str, v: &Value) -> String {
    let name = key.rsplit('.').next().unwrap_or(key);
    match v {
        Value::Bool(on) => if *on {
            "On"
        } else if name == "flatten" {
            "None"
        } else {
            "Off"
        }
        .into(),
        Value::String(id) if id.trim().is_empty() => String::new(),
        Value::String(id) => WORDS.iter().find(|w| w.0 == name && w.1 == id).map_or_else(|| id.clone(), |w| w.2.to_owned()),
        Value::Number(n) => n.as_f64().map_or_else(|| n.to_string(), |n| n.to_string()),
        Value::Array(a) => a.iter().map(|v| words(key, v)).collect::<Vec<_>>().join(", "),
        Value::Object(_) => if name == "flatten" { "Custom" } else { "On" }.into(),
        Value::Null => String::new(),
    }
}

/// One category's lines.
struct Lines {
    name: &'static str,
    lines: Vec<Value>,
}

/// The summary of the export `p` asks for: a value the command doesn't know is refused, a combination
/// it refuses is a warning.
pub(super) fn summary(s: &mut Session, p: &Value) -> Result<Value> {
    let p = &super::settings::effective_params(s, ID, designcraft_doc::OutputKind::PdfExport, p)?;
    let job = PdfJob::parse(ID, p)?;
    let standard = match str_param(p, "standard") {
        Some(name) => Standard::parse(name).ok_or_else(|| bad(ID, format!("unknown standard `{name}`")))?,
        None => Standard::None,
    };
    let version = match str_param(p, "compatibility") {
        Some(v) => Compatibility::from_id(v).ok_or_else(|| bad(ID, format!("unknown compatibility `{v}`")))?,
        None => standard.default_version(),
    };
    let conversion = match at(p, "output.conversion").and_then(Value::as_str) {
        Some(c) => ColorConversion::from_id(c).ok_or_else(|| bad(ID, format!("unknown conversion `{c}`")))?,
        None => ColorConversion::None,
    };
    let tagged = p.get("tagged").and_then(Value::as_bool).unwrap_or(false);
    let ruled_out: Vec<_> = unavailable(&PdfState { standard, version, conversion, tagged }).into_iter().filter(|rule| asked(p, rule)).collect();

    let mut out: Vec<Lines> = CATEGORIES.iter().map(|name| Lines { name, lines: Vec::new() }).collect();
    let mut count = 0usize;
    let mut add = |category: usize, label: &str, value: String, default: &str, warning: Option<String>| {
        count = count.saturating_add(usize::from(warning.is_some()));
        if let Some(c) = out.get_mut(category) {
            c.lines.push(json!({"label": label, "value": value, "changed": value != default, "warning": warning}));
        }
    };
    for Row(category, label, key, default) in ROWS {
        let mut default = (*default).to_owned();
        let mut value = at(p, key).map(|v| words(key, v)).filter(|v| !v.is_empty());
        match *key {
            "standard" => value = Some(if standard == Standard::None { "None" } else { standard.label() }.into()),
            "compatibility" => {
                default = format!("PDF {}", standard.default_version().id());
                value = Some(format!("PDF {}", version.id()));
            }
            // These have no transparency: without a preset they are flattened with this one.
            "flatten" if standard.flattens() || version == Compatibility::Pdf13 => {
                default = "High Resolution".to_owned();
                value = value.filter(|v| v != "None");
            }
            // Without a threshold of its own a class is downsampled above 1.5 times its resolution.
            _ if key.ends_with(".abovePpi") => {
                let class = key.trim_end_matches(".abovePpi");
                let ppi = at(p, &format!("{class}.ppi")).and_then(Value::as_f64).unwrap_or(if class.ends_with("mono") { 1200.0 } else { 300.0 });
                default = (ppi * 1.5).to_string();
            }
            _ => {}
        }
        let warning = match *key {
            "compatibility" => standard.check_version(version).err(),
            _ => ruled_out.iter().find(|r| r.key == *key).map(|r| r.reason.clone()),
        };
        add(*category, label, value.unwrap_or_else(|| default.clone()), &default, warning);
    }
    let security = &job.security;
    let blocked = ruled_out.iter().find(|r| r.key == "security").map(|r| r.reason.clone());
    let both = !security.open_password.is_empty() && security.open_password == security.permissions_password;
    let blocked = blocked.or_else(|| both.then(|| "The open and permissions passwords must differ.".to_owned()));
    for (label, password) in [("Open password", &security.open_password), ("Permissions password", &security.permissions_password)] {
        let set = !password.is_empty();
        add(6, label, if set { "set" } else { "none" }.into(), "none", blocked.clone().filter(|_| set));
    }
    for warning in job.warnings() {
        add(6, "Protection", "not applied".into(), "", Some(warning));
    }

    let text = text(&out);
    if let Some(path) = str_param(p, "path") {
        super::formats::write_file(path, text.as_bytes())?;
    }
    let categories: Vec<Value> = out.into_iter().map(|c| json!({"name": c.name, "lines": c.lines})).collect();
    Ok(json!({"categories": categories, "warnings": count, "text": text}))
}

/// The lines a preset list shows for the settings `m`: what tells one preset from another.
pub(super) fn brief(m: &serde_json::Map<String, Value>) -> Vec<(&'static str, String)> {
    let p = Value::Object(m.clone());
    let said = |key: &str| {
        let default = ROWS.iter().find(|r| r.2 == key).map_or("", |r| r.3);
        at(&p, key).map(|v| words(key, v)).filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_owned())
    };
    let standard = str_param(&p, "standard").and_then(Standard::parse).unwrap_or_default();
    let version = str_param(&p, "compatibility").map_or_else(|| standard.default_version().id().to_owned(), str::to_owned);
    let images: Vec<String> = [("color", "Color"), ("gray", "Grayscale"), ("mono", "Monochrome")]
        .into_iter()
        .filter(|(class, _)| at(&p, &format!("compression.{class}.downsample")).and_then(Value::as_str).is_some_and(|d| d != "none"))
        .map(|(class, label)| format!("{label} {} ppi", said(&format!("compression.{class}.ppi"))))
        .collect();
    let marks: Vec<&str> = [("crop", "Crop Marks"), ("bleed", "Bleed Marks"), ("pageInfo", "Page Information")]
        .into_iter()
        .filter(|(mark, _)| at(&p, &format!("marks.{mark}")) == Some(&Value::Bool(true)))
        .map(|(_, label)| label)
        .collect();
    let or_none = |list: String| if list.is_empty() { "None".to_owned() } else { list };
    vec![
        ("Standard", if standard == Standard::None { "None" } else { standard.label() }.to_owned()),
        ("Compatibility", format!("PDF {version}")),
        ("Downsampling", or_none(images.join(", "))),
        ("Marks", or_none(marks.join(", "))),
        ("Color Conversion", said("output.conversion")),
        ("Transparency Flattener", said("flatten")),
    ]
}

/// The summary as plain text: a heading per category, a line per setting.
fn text(categories: &[Lines]) -> String {
    let mut out = String::new();
    for c in categories {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(c.name);
        out.push('\n');
        for line in &c.lines {
            let part = |key: &str| line.get(key).and_then(Value::as_str).unwrap_or_default();
            out.push_str(&format!("    {}: {}\n", part("label"), part("value")));
            if !part("warning").is_empty() {
                out.push_str(&format!("        Warning: {}\n", part("warning")));
            }
        }
    }
    out
}
