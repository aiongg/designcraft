use serde_json::{Map, Value as Json, json};

use super::*;

fn flag(jo: &JobOptions, key: &str) -> Option<bool> {
    if let Some(Value::Bool(on)) = jo.get(key) { Some(*on) } else { None }
}

fn number(jo: &JobOptions, key: &str) -> Option<f64> {
    if let Some(Value::Num(n)) = jo.get(key) { Some(*n) } else { None }
}

fn string(s: &str) -> Value {
    Value::Str(s.to_owned())
}

fn name(s: &str) -> Value {
    Value::Name(s.to_owned())
}

#[test]
fn parses_every_value_kind() {
    let text =
        "<< /A true /B 1.50000 /C /Foo /D (a \\050b\\051 (c) \\\\) /E [ 1 /X (s) ] /F << /G 2 >> /H { pop (}) { } % }\n } >> setdistillerparams";
    let jo = parse(text).unwrap();
    assert_eq!(jo.get("A"), Some(&Value::Bool(true)));
    assert_eq!(jo.get("B"), Some(&Value::Num(1.5)));
    assert_eq!(jo.get("C"), Some(&name("Foo")));
    assert_eq!(jo.get("D"), Some(&string("a (b) (c) \\")));
    assert_eq!(jo.get("E"), Some(&Value::Array(vec![Value::Num(1.0), name("X"), string("s")])));
    assert_eq!(jo.get("F"), Some(&Value::Dict([("G".to_owned(), Value::Num(2.0))].into())));
    assert_eq!(jo.get("H"), Some(&Value::Code));
}

/// The file's own settings come first, then the design applications' blocks by name, wherever they
/// are; another application's block may mean something else by the same key.
#[test]
fn settings_come_from_the_blocks_of_a_layout_export() {
    let jo = parse(
        "<< /K 1 /OtherNamespaces [ << /Namespace [ (Adobe) (GoLive) (8.0) ] /K 2 /Bleed 2 /Web 2 >>
           << /Namespace [ (Adobe) (InDesign) (4.0) ] /K 3 /Bleed 3 /Slug 3 >>
           << /Namespace [ (Adobe) (CreativeSuite) (2.0) ] /Bleed 4 >> << /Nameless 5 >> ] >>",
    )
    .unwrap();
    let read = ["K", "Bleed", "Slug", "Nameless", "Web"].map(|key| number(&jo, key));
    assert_eq!(read, [Some(1.0), Some(4.0), Some(3.0), Some(5.0), None]);
}

#[test]
fn comments_header_bom_and_crlf_are_skipped() {
    let jo = parse("\u{feff}%!PS-Adobe-3.0 Resource-ProcSet\r\n% a comment\r\n<<\r\n  /A true % trailing\r\n>> setdistillerparams\r\n").unwrap();
    assert_eq!(flag(&jo, "A"), Some(true));
}

#[test]
fn only_the_first_dict_is_read() {
    let jo = parse("<< /A 1 >> setdistillerparams << /A 2 /B 3 >> setpagedevice").unwrap();
    assert_eq!(number(&jo, "A"), Some(1.0));
    assert_eq!(number(&jo, "B"), None);
}

#[test]
fn text_with_no_settings_block_is_refused() {
    assert_eq!(parse("").unwrap_err(), JobOptionsError::NoDict);
    assert_eq!(parse("hello world").unwrap_err(), JobOptionsError::NoDict);
}

#[test]
fn cut_off_or_malformed_input_is_an_error_not_a_panic() {
    for text in ["<< /A { pop", "<< /A { (} >>", "<< /A } >>", "<< /A [ 1 2", "<< /A (open", "<< /A", "<< 5 >>", "<< /A ] >>", "<< /A >> >>", "<<"] {
        assert!(matches!(parse(text), Err(JobOptionsError::Malformed(_))), "{text:?}");
    }
}

#[test]
fn deep_nesting_is_refused() {
    let text = format!("<< /A {} >>", "[".repeat(200));
    assert!(matches!(parse(&text), Err(JobOptionsError::Malformed(_))));
}

#[test]
fn a_file_over_the_size_limit_is_refused() {
    assert_eq!(parse(&" ".repeat(MAX_BYTES + 1)).unwrap_err(), JobOptionsError::TooLarge);
}

/// A closing sign that closes nothing is malformed wherever a key or a value can be; in the text before the settings
/// it is passed over.
#[test]
fn stray_closing_signs_are_malformed() {
    for sign in [")", "}", ">", "]"] {
        for text in [format!("<< /A {sign} >>"), format!("<< {sign} /A 1 >>"), format!("<< /A 1 {sign} >>"), format!("<< /A << /B {sign} >> >>")] {
            assert!(matches!(parse(&text), Err(JobOptionsError::Malformed(_))), "{text}");
        }
        assert_eq!(number(&parse(&format!("{sign} setup << /A 1 >>")).unwrap(), "A"), Some(1.0));
    }
    for (open, close) in [("[", ")"), ("[", "}"), ("[", ">")] {
        assert!(matches!(parse(&format!("<< /A {open} 1 {close} >>")), Err(JobOptionsError::Malformed(_))), "{open}{close}");
    }
}

#[test]
fn bare_words_that_look_like_numbers_but_are_not_stay_names() {
    let jo = parse("<< /A inf /B nan /C -3 >>").unwrap();
    assert_eq!((jo.get("A"), jo.get("B")), (Some(&name("inf")), Some(&name("nan"))));
    assert_eq!(number(&jo, "C"), Some(-3.0));
}

/// Text in brackets or hex is UTF-16 after a byte order mark, and a line can go on after `\`.
#[test]
fn strings_are_decoded() {
    let jo = parse("<< /A <FEFF0627 0628> /B <fEFF\n00410042> /C (Hi) /D (\\376\\377\\000H\\000i) /E (a\\\r\nb\\\nc) /F true >>").unwrap();
    let read = ["A", "B", "C", "D", "E"].map(|key| jo.get(key).cloned());
    assert_eq!(read, ["اب", "AB", "Hi", "Hi", "abc"].map(|text| Some(string(text))));
    assert_eq!(flag(&jo, "F"), Some(true), "the key after the strings is still read");
}

#[test]
fn a_cut_off_hex_string_is_malformed() {
    assert!(matches!(parse("<< /A <FEFF00"), Err(JobOptionsError::Malformed(_))));
}

#[test]
fn utf16_files_are_read_with_or_without_the_byte_order_mark() {
    let text = "<< /AddCropMarks true >>";
    let le: Vec<u8> = [0xFF, 0xFE].into_iter().chain(text.encode_utf16().flat_map(u16::to_le_bytes)).collect();
    let be: Vec<u8> = [0xFE, 0xFF].into_iter().chain(text.encode_utf16().flat_map(u16::to_be_bytes)).collect();
    for bytes in [le, be, text.as_bytes().to_vec()] {
        assert_eq!(flag(&parse_bytes(&bytes).unwrap(), "AddCropMarks"), Some(true));
    }
}

/// Each string has an encoding of its own: Latin-1 where it isn't UTF-8, and UTF-16 also as raw bytes in brackets.
#[test]
fn names_in_other_encodings_are_read() {
    for (bytes, expected) in [
        (&b"<< /DestinationProfileName (Papier couch\xE9) >>"[..], "Papier couché"),
        (&b"<< /DestinationProfileName (\xFE\xFF\x00H\x00\xE9) >>"[..], "Hé"),
        (&b"<< /B (\xC3\xA9) /DestinationProfileName <636F756368E9> /A (\xE9) >>"[..], "couché"),
        ("<< /B (\\351) /DestinationProfileName (couché) >>".as_bytes(), "couché"),
    ] {
        assert_eq!(parse_bytes(bytes).unwrap().get("DestinationProfileName"), Some(&string(expected)));
    }
}

const INTERIOR: &str = include_str!("../../tests/fixtures/joboptions/provider-interior.joboptions");
const COVER: &str = include_str!("../../tests/fixtures/joboptions/provider-cover.joboptions");
const TEMPLATE: &str = include_str!("../../tests/fixtures/joboptions/template-x3.joboptions");

fn preset(text: &str) -> Imported {
    to_preset(&parse(text).unwrap())
}

/// The value at `path` (`marks.weight`) of the imported options.
fn at(p: &Imported, path: &str) -> Option<Json> {
    let mut steps = path.split('.');
    let mut v = p.params.0.get(steps.next()?)?;
    for step in steps {
        v = v.get(step)?;
    }
    Some(v.clone())
}

#[track_caller]
fn check(text: &str, options: &[(&str, Json)], notes: &[&str]) {
    let p = preset(text);
    for (path, value) in options {
        let expected = if value.is_null() { None } else { Some(value.clone()) };
        assert_eq!(at(&p, path), expected, "{path} of {text}: {p:?}");
    }
    let about: Vec<&str> = p.notes.iter().filter_map(|n| n.split(':').next()).collect();
    assert_eq!(about, notes, "{text}: {:?}", p.notes);
}

/// The files of a printer and of a template: what they ask for is in the preset, what can't be done
/// is in the notes, and the two files of one printer differ only where the files do.
#[test]
fn whole_files_become_presets() {
    let options = [
        ("standard", json!("none")),
        ("compatibility", json!("1.3")),
        ("flatten", json!("high")),
        ("compression.color", json!({"downsample": "bicubic", "ppi": 300.0, "abovePpi": 450.0, "compression": "jpeg"})),
        ("output", json!({"conversion": "none"})),
        ("bleed", json!(true)),
        ("marks", json!({"crop": false, "bleed": false, "pageInfo": false, "weight": 0.25, "offset": 6.0})),
        ("tagged", json!(false)),
        ("fastWebView", json!(true)),
        ("fontSubsetPercent", json!(100.0)),
    ];
    check(INTERIOR, &options, &["PDFXOutputIntentProfile", "DefaultRenderingIntent"]);
    check(COVER, &options, &["PDFXOutputIntentProfile"]);
    let x3 = [
        ("standard", json!("x3")),
        ("compatibility", json!("1.3")),
        ("output", json!({"conversion": "none", "profiles": "all", "outputIntent": "U.S. Web Coated (SWOP) v2"})),
        ("compression.color.abovePpi", json!(300.0)),
    ];
    check(TEMPLATE, &x3, &["CheckCompliance"]);
}

/// The mapping, a row per setting: what the file says, the options it gives, the settings noted.
#[test]
fn each_setting_becomes_an_option_or_a_note() {
    let no = Json::Null;
    let rows: &[(&str, &[(&str, Json)], &[&str])] = &[
        // Standards: the list decides, the flags only without one.
        ("/PDFX1aCheck true", &[("standard", json!("x1a")), ("flatten", json!("high"))], &[]),
        ("/CheckCompliance [ /PDFX1a:2001 ]", &[("standard", json!("x1a"))], &["CheckCompliance"]),
        ("/CheckCompliance [ /PDFX3:2003 ] /PDFX1aCheck true", &[("standard", json!("x3"))], &["PDFX1aCheck"]),
        ("/CheckCompliance [ /None ] /PDFX3Check false", &[("standard", json!("none"))], &[]),
        ("/CheckCompliance [ /PDFX4:2008 ]", &[("standard", json!("x4")), ("flatten", json!(false))], &[]),
        ("/CheckCompliance [ (PDF/A-1b:2005 \\050CMYK\\051) ]", &[("standard", json!("a2b"))], &["CheckCompliance"]),
        ("/CheckCompliance [ /PDFX4 /PDFA2B:2011 ]", &[("standard", json!("x4"))], &["CheckCompliance"]),
        ("/CheckCompliance [ /PDFVT1 ]", &[("standard", json!("none"))], &["CheckCompliance"]),
        // Versions: the nearest there is, and one of the standard's. PDF 1.3 has no transparency.
        ("/CompatibilityLevel 1.6", &[("compatibility", json!("1.6")), ("flatten", json!(false))], &[]),
        ("/CompatibilityLevel 1.2", &[("compatibility", json!("1.3")), ("flatten", json!("high"))], &["CompatibilityLevel"]),
        ("/CompatibilityLevel 1.3", &[("compatibility", json!("1.3")), ("flatten", json!("high"))], &[]),
        ("/CompatibilityLevel 9.9", &[("compatibility", json!("1.7"))], &["CompatibilityLevel"]),
        ("/CompatibilityLevel 1.3 /PDFX3Check true", &[("compatibility", json!("1.3"))], &[]),
        ("/CompatibilityLevel 1.7 /PDFX1aCheck true", &[("compatibility", json!("1.4"))], &["CompatibilityLevel"]),
        // Images.
        (
            "/DownsampleColorImages false /ColorImageResolution 200 /ColorImageDownsampleThreshold 2",
            &[("compression.color", json!({"downsample": "none", "ppi": 200.0, "abovePpi": 400.0}))],
            &[],
        ),
        // Whether to downsample is left out: the documented default is yes.
        (
            "/ColorImageDownsampleType /Average /ColorImageResolution 150",
            &[("compression.color", json!({"downsample": "average", "ppi": 150.0, "abovePpi": 225.0}))],
            &[],
        ),
        ("/GrayImageDownsampleThreshold 2", &[("compression", no.clone())], &["GrayImageDownsampleThreshold"]),
        (
            "/DownsampleMonoImages true /MonoImageDownsampleType /Subsample /MonoImageResolution 1200 /MonoImageDownsampleThreshold 3",
            &[("compression.mono", json!({"downsample": "subsample", "ppi": 1200.0, "abovePpi": 2400.0}))],
            &["MonoImageDownsampleThreshold"],
        ),
        (
            "/AutoFilterGrayImages true /GrayImageFilter /FlateEncode /GrayImageDict << /QFactor 2.4 >> /GrayACSImageDict << /QFactor 0.76 >>",
            &[("compression.gray", json!({"compression": "auto", "quality": "medium"}))],
            &[],
        ),
        (
            "/AutoFilterColorImages false /ColorImageFilter /DCTEncode /ColorImageDict << /QFactor 0.2 >>",
            &[("compression.color", json!({"compression": "jpeg", "quality": "maximum"}))],
            &["ColorImageDict"],
        ),
        ("/ColorImageFilter /JPXEncode", &[("compression.color", json!({"compression": "zip"}))], &["ColorImageFilter"]),
        ("/EncodeColorImages false /ColorImageFilter /DCTEncode", &[("compression.color", json!({"compression": "zip"}))], &["EncodeColorImages"]),
        ("/MonoImageFilter /CCITTFaxEncode /MonoImageDict << /K -1 >>", &[("compression.mono", json!({"compression": "ccittG4"}))], &[]),
        ("/MonoImageFilter /RunLengthEncode", &[("compression.mono", json!({"compression": "runLength"}))], &[]),
        ("/CompressPages false /CropImagesToFrames true", &[("compression", json!({"compressText": false, "cropToFrames": true}))], &[]),
        // Colours: the strategy counts where it contradicts the design applications' key.
        ("/ColorConversionStrategy /CMYK", &[("output", json!({"conversion": "preserveNumbers"}))], &[]),
        ("/ColorConversionStrategy /sRGB /ConvertColors /NoConversion", &[("output.conversion", json!("destination"))], &[]),
        ("/ColorConversionStrategy /LeaveColorUnchanged /ConvertColors /ConvertToCMYK", &[("output.conversion", json!("none"))], &["ConvertColors"]),
        (
            "/ConvertColors /ConvertToCMYK /DestinationProfileSelector /WorkingCMYK",
            &[("output", json!({"conversion": "destination"}))],
            &["DestinationProfileSelector"],
        ),
        ("/ConvertColors /ConvertToCMYK /DestinationProfileSelector /DocumentCMYK", &[("output", json!({"conversion": "destination"}))], &[]),
        (
            "/ConvertColors /ConvertToCMYK /UntaggedCMYKHandling /UseDocumentProfile /IncludeProfiles true /DestinationProfileSelector /UseName /DestinationProfileName (Press Hall 7)",
            &[("output", json!({"conversion": "destination", "destination": "Press Hall 7", "profiles": "destination"}))],
            &[],
        ),
        (
            "/ConvertColors /ConvertToCMYK /UntaggedCMYKHandling /LeaveUntagged /DestinationProfileName (sRGB IEC61966-2.1)",
            &[("output", json!({"conversion": "preserveNumbers"}))],
            &["DestinationProfileName"],
        ),
        ("/ConvertColors /NoConversion /IncludeProfiles false", &[("output", json!({"conversion": "none", "profiles": "none"}))], &[]),
        (
            "/ConvertColors /NoConversion /IncludeProfiles true /UntaggedCMYKHandling /LeaveUntagged /UntaggedRGBHandling /LeaveUntagged",
            &[("output.profiles", json!("taggedSource"))],
            &[],
        ),
        (
            "/ConvertColors /NoConversion /IncludeProfiles true /UntaggedCMYKHandling /LeaveUntagged /UntaggedRGBHandling /UseDocumentProfile",
            &[("output.profiles", json!("rgbAndTaggedCmyk"))],
            &[],
        ),
        // The output intent of PDF/X, and its texts.
        ("/PDFXOutputIntentProfile (Press Hall 7)", &[("output", no.clone())], &["PDFXOutputIntentProfile"]),
        ("/PDFXOutputIntentProfile (None)", &[("output", no.clone())], &[]),
        ("/PDFX1aCheck true /PDFXOutputIntentProfileSelector /WorkingCMYK", &[("output", no.clone())], &["PDFXOutputIntentProfileSelector"]),
        (
            "/PDFX1aCheck true /PDFXOutputConditionIdentifier (CGATS TR 001) /PDFXRegistryName (http://www.color.org)",
            &[("output", json!({"outputConditionId": "CGATS TR 001", "registry": "http://www.color.org"}))],
            &[],
        ),
        // Flattener presets, for a version or standard without transparency.
        ("/CompatibilityLevel 1.4 /FlattenerPreset << /PresetSelector /LowResolution >>", &[("flatten", json!(false))], &[]),
        ("/PDFX1aCheck true /FlattenerPreset << /PresetSelector /LowResolution >>", &[("flatten", json!("low"))], &[]),
        ("/PDFX1aCheck true /FlattenerPreset << /PresetSelector /UseName /PresetName (Client) >>", &[("flatten", json!("Client"))], &[]),
        ("/FlattenerPreset << /PresetSelector /LowResolution >>", &[("flatten", no.clone())], &["FlattenerPreset"]),
        // One setting in two blocks.
        (
            "/AddCropMarks true /AddPageInfo true /OtherNamespaces [ << /Namespace [ (Adobe) (CreativeSuite) (2.0) ] /AddCropMarks false /AddPageInfo true >> ]",
            &[("marks", json!({"crop": true, "pageInfo": true}))],
            &["AddCropMarks"],
        ),
        // The rest.
        ("/IncludeLayers true", &[("createLayers", json!(true))], &[]),
        ("/IncludeLayers true /CompatibilityLevel 1.4", &[("createLayers", json!(false))], &["IncludeLayers"]),
        ("/MarksWeight 0.5 /MarksOffset 99", &[("marks", json!({"weight": 0.5}))], &["MarksOffset"]),
        ("/UseDocumentBleed false /BleedOffset [ 0 0 0 0 ]", &[("bleed", json!(false))], &[]),
        ("/UseDocumentBleed false /BleedOffset [ 9 9 9 9 ]", &[("bleed", json!(true))], &["BleedOffset"]),
        ("/SubsetFonts false /MaxSubsetPct 100", &[("fontSubsetPercent", json!(0.0))], &[]),
        ("/SubsetFonts true /MaxSubsetPct 35", &[("fontSubsetPercent", json!(35.0))], &[]),
        ("/EmbedAllFonts false /NeverEmbed [ true /Arial ]", &[], &["EmbedAllFonts", "NeverEmbed"]),
        ("/AlwaysEmbed [ true ]", &[], &[]),
        ("/AddRegMarks true /AddColorBars false /PreserveOPIComments true", &[], &["AddRegMarks", "PreserveOPIComments"]),
        ("/DefaultRenderingIntent /Perceptual /PDFXTrapped /True", &[], &["DefaultRenderingIntent", "PDFXTrapped"]),
    ];
    for (settings, options, notes) in rows {
        check(&format!("<< {settings} >>"), options, notes);
    }
}

/// Passwords and permissions never come along: not their values, and not in a note. What the preset
/// has no option for, a script included, is named; what asks for nothing isn't.
#[test]
fn what_is_not_imported_is_named_and_no_password_is() {
    let p = preset(
        "<< /OpenPassword (tiger) /Permissions << /Password (tiger) >> /AntiAliasColorImages false /DetectCurves 0.1
           /BeginPage { (tiger) run } /TransferFunctionInfo /Apply /OtherNamespaces [ << /Namespace [ (Adobe) (GoLive) (8.0) ] /ExpandPage true >> ] >>",
    );
    let notes = p.notes.join("\n");
    assert!(p.params.0.is_empty() && !format!("{p:?}").contains("tiger"), "{p:?}");
    for named in ["passwords", "DetectCurves", "BeginPage", "TransferFunctionInfo", "GoLive"] {
        assert!(notes.contains(named), "{named}: {notes}");
    }
    assert!(!notes.contains("AntiAliasColorImages") && !notes.contains("ExpandPage"), "{notes}");
}

/// The settings [`to_preset`] reads, each with a value it takes.
const SETTINGS: &[(&str, &str)] = &[
    ("CheckCompliance", "[ /PDFX3:2003 ]"),
    ("PDFX1aCheck", "false"),
    ("PDFX3Check", "true"),
    ("CompatibilityLevel", "1.4"),
    ("DownsampleColorImages", "true"),
    ("ColorImageDownsampleType", "/Average"),
    ("ColorImageResolution", "300"),
    ("ColorImageDownsampleThreshold", "1.5"),
    ("EncodeColorImages", "true"),
    ("AutoFilterColorImages", "true"),
    ("ColorImageFilter", "/DCTEncode"),
    ("ColorImageAutoFilterStrategy", "/JPEG"),
    ("ColorACSImageDict", "<< /QFactor 0.4 >>"),
    ("DownsampleMonoImages", "true"),
    ("MonoImageResolution", "1200"),
    ("MonoImageFilter", "/CCITTFaxEncode"),
    ("MonoImageDict", "<< /K -1 >>"),
    ("CompressPages", "true"),
    ("CropImagesToFrames", "true"),
    ("ColorConversionStrategy", "/CMYK"),
    ("ConvertColors", "/ConvertToCMYK"),
    ("UntaggedCMYKHandling", "/LeaveUntagged"),
    ("UntaggedRGBHandling", "/UseDocumentProfile"),
    ("IncludeProfiles", "true"),
    ("DestinationProfileSelector", "/UseName"),
    ("DestinationProfileName", "(Press Hall 7)"),
    ("PDFXOutputIntentProfileSelector", "/UseName"),
    ("PDFXOutputIntentProfile", "(Press Hall 7)"),
    ("PDFXOutputCondition", "(Hall 7)"),
    ("PDFXOutputConditionIdentifier", "(H7)"),
    ("PDFXRegistryName", "(http://www.color.org)"),
    ("FlattenerPreset", "<< /PresetSelector /MediumResolution >>"),
    ("Optimize", "true"),
    ("GenerateStructure", "true"),
    ("IncludeLayers", "true"),
    ("ExportLayers", "/ExportVisiblePrintableLayers"),
    ("AddCropMarks", "true"),
    ("MarksWeight", "0.25"),
    ("MarksOffset", "6"),
    ("PageMarksFile", "/RomanDefault"),
    ("BleedOffset", "[ 0 0 0 0 ]"),
    ("UseDocumentBleed", "true"),
    ("SubsetFonts", "true"),
    ("MaxSubsetPct", "100"),
    ("EmbedAllFonts", "true"),
    ("AlwaysEmbed", "[ true ]"),
    ("NeverEmbed", "[ true ]"),
    ("AddRegMarks", "false"),
    ("DefaultRenderingIntent", "/Default"),
    ("SimulateOverprint", "/Legacy"),
    ("PDFXTrapped", "/False"),
];

/// A small fixed sequence of pseudo-random numbers, the same on every run.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(self.0 >> 33).unwrap() % n
    }
}

/// Every option an import gives is one the export takes, whatever the file says, apart from names
/// of profiles. The exported types' own checks are the measure, not the mapping's rules.
fn assert_exportable(params: &Map<String, Json>, text: &str) {
    let standard = params.get("standard").map_or(Some(crate::Standard::None), |s| crate::Standard::parse(s.as_str().unwrap())).unwrap();
    if let Some(version) = params.get("compatibility") {
        let version = crate::Compatibility::from_id(version.as_str().unwrap()).unwrap();
        standard.check_version(version).unwrap_or_else(|e| panic!("{e}: {text}"));
    }
    if let Some(compression) = params.get("compression") {
        let mut compression = compression.clone();
        compression.as_object_mut().unwrap().remove("cropToFrames");
        let compression: crate::CompressionSettings = serde_json::from_value(compression).unwrap_or_else(|e| panic!("{e}: {text}"));
        crate::check_compression(&compression).and_then(|()| crate::check_compression_values(&compression)).unwrap_or_else(|e| panic!("{e}: {text}"));
    }
    if let Some(output) = params.get("output") {
        let mut output = output.clone();
        let policy = output.as_object_mut().unwrap().remove("profiles").map(|id| crate::ProfilePolicy::from_id(id.as_str().unwrap()).unwrap());
        let output: crate::OutputSettings = serde_json::from_value(output).unwrap_or_else(|e| panic!("{e}: {text}"));
        crate::check_output(&output).and_then(|()| crate::check_profiles(policy, output.conversion)).unwrap_or_else(|e| panic!("{e}: {text}"));
    }
    if let Some(marks) = params.get("marks") {
        for (key, limit) in [("weight", 2.0), ("offset", 72.0)] {
            assert!(marks.get(key).is_none_or(|v| (0.0..=limit).contains(&v.as_f64().unwrap())), "{key}: {text}");
        }
    }
}

/// Each setting in turn with a value of another type, out of its range or not a number: the setting
/// is named or asks for nothing, every other setting is imported as if it weren't there, and the
/// result is one the export takes. Then random mixes of good and bad values.
#[test]
fn a_bad_value_costs_only_its_own_setting() {
    const BAD: &[&str] = &[
        "1e999",
        "-1e999",
        "nan",
        "inf",
        "-1",
        "1e9",
        "0",
        "99999999999999999999",
        "true",
        "/Sideways",
        "()",
        "(\u{1}\u{202e}x)",
        "[ ]",
        "[ 1 2 3 ]",
        "[ (a) << >> ]",
        "[ -5 1e999 0 0 ]",
        "<< >>",
        "<< /QFactor -1 /K (x) /PresetSelector 7 >>",
        "<< /QFactor (x) >>",
        "{ quit }",
        "<FEFF>",
    ];
    let file = |settings: &[(&str, &str)]| format!("<< {} >>", settings.iter().map(|(k, v)| format!("/{k} {v}")).collect::<Vec<_>>().join(" "));
    let long = format!("({})", "x".repeat(5000));
    for (i, (key, _)) in SETTINGS.iter().enumerate() {
        for bad in BAD.iter().copied().chain([long.as_str()]) {
            let mut settings = SETTINGS.to_vec();
            settings[i].1 = bad;
            let text = file(&settings);
            let p = preset(&text);
            assert_exportable(&p.params.0, &text);
            assert!(p.notes.iter().all(|n| n.chars().count() < 400 && !n.contains(char::is_control)), "{key} {bad}: {:?}", p.notes);

            // Without an effect it is named, unless it asks for nothing or the file isn't using it.
            let alone = preset(&file(&[(key, bad)]));
            let unused = ["ColorACSImageDict", "FlattenerPreset"].contains(key);
            let nothing = ["0", "()", "[ ]", "<FEFF>", "true"].contains(&bad) || bad.contains("<<") || bad.starts_with('(');
            if alone.params.0.is_empty() && !unused && !nothing {
                assert!(alone.notes.iter().any(|n| n.contains(key)), "{key} {bad} goes unmentioned: {:?}", alone.notes);
            }
            // One of the wrong type or out of range is the same as none.
            let refused =
                |n: &String| n.starts_with(&format!("{key}: ")) && [": not ", " is not from ", " is not known"].iter().any(|why| n.contains(why));
            if alone.notes.iter().any(refused) {
                settings.remove(i);
                assert_eq!(p.params, preset(&file(&settings)).params, "{key} {bad} changes another setting");
            }
        }
    }
    let mut dice = Dice(7);
    for _ in 0..2000 {
        let mut settings: Vec<(&str, &str)> = Vec::new();
        for _ in 0..dice.below(30) {
            let (key, good) = SETTINGS[dice.below(SETTINGS.len())];
            settings.push((key, if dice.below(3) == 0 { BAD[dice.below(BAD.len())] } else { good }));
        }
        let text = file(&settings);
        assert_exportable(&preset(&text).params.0, &text);
    }
}

/// Whole files, cut at every byte and with bytes changed, dropped and doubled: an answer each time,
/// and when it is a preset, one the export takes.
#[test]
fn a_damaged_file_is_refused_or_still_exportable() {
    let try_bytes = |bytes: &[u8]| {
        if let Ok(jo) = parse_bytes(bytes) {
            assert_exportable(&to_preset(&jo).params.0, &String::from_utf8_lossy(bytes));
        }
    };
    let mut dice = Dice(11);
    for file in [INTERIOR, TEMPLATE] {
        let bytes = file.as_bytes();
        let end = file.find(">> setdistillerparams").unwrap();
        for cut in 0..bytes.len() {
            assert!(cut > end || parse_bytes(&bytes[..cut]).is_err(), "cut at {cut}");
            try_bytes(&bytes[..cut]);
        }
        for _ in 0..3000 {
            let mut bytes = bytes.to_vec();
            for _ in 0..=dice.below(4) {
                let at = dice.below(bytes.len());
                match dice.below(3) {
                    0 => bytes[at] = b"<>[](){}/%\\ 0\xff\n"[dice.below(15)],
                    1 => {
                        bytes.remove(at);
                    }
                    _ => {
                        let twice = bytes[at];
                        bytes.insert(at, twice);
                    }
                }
            }
            try_bytes(&bytes);
        }
    }
    // Large inputs that would be slow, or deep, if a step took more than its share.
    for unit in ["<", "(", "{", "[", "<<", "/A ", ")", ">", "{(", "\\", "%", "<</A"] {
        for start in ["", "<< /A "] {
            let text = format!("{start}{}", unit.repeat(990_000 / unit.len()));
            assert!(parse(&text).is_err(), "{start}{unit}…");
        }
    }
    let blocks = format!("<< /OtherNamespaces [ {} ] >>", "<< /B 1 >> ".repeat(80_000));
    assert!(preset(&blocks).notes.len() < 5);
}
