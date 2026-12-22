//! Export PDF › Output › Profile Inclusion Policy (`output.profiles`): which ICC profiles an export
//! writes.
//!
//! Images carry profiles of their own (`/ICCBased` image spaces). The profile of every other colour
//! of a model is written once and named by `/DefaultRGB` and `/DefaultCMYK` in each resource scope
//! ([`crate::default_cmyk`]): device colours then mean that profile, transparency groups that blend
//! in the device space included.
//!
//! | Policy | Colours and images without a profile | CMYK images with one |
//! |---|---|---|
//! | unset | CMYK: the document's or the destination's profile, in CMYK print output or when used | a JPEG's |
//! | `none` | device colours | a JPEG's |
//! | `taggedSource` | device colours | every one's |
//! | `rgbAndTaggedCmyk` | RGB: the document's profile | every one's |
//! | `all` | the document's RGB and CMYK profiles | every one's |
//! | `destination` | the destination's profile, on its model | the destination's, when numbers are preserved |
//!
//! RGB and grey images keep a profile of their own, and placed PDFs the colour spaces they bring.
//! PDF/X-1a (device colours) and PDF/A (its own rules) write the same whatever is asked. PDF/X-4
//! lets RGB in only when it is characterized, so RGB always carries a profile there.

use std::borrow::Cow;
use std::sync::Arc;

use designcraft_color::cms::Cms;

use crate::default_cmyk::{Attached, Defaults, Model, Reuse, apply_defaults, profile_stream, uses_device};
use crate::export::{SRGB_ICC, icc_for_pdf17};
use crate::{ColorConversion, OutputSettings, PdfError, PdfOptions, Result, Standard};

/// A profile inclusion policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Policy {
    None,
    All,
    RgbAndTaggedCmyk,
    TaggedSource,
    Destination,
}

impl Policy {
    /// By id, so that a value craft-pdf adds under the name of one of these has its rules here.
    fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "none" => Self::None,
            "all" => Self::All,
            "rgbAndTaggedCmyk" => Self::RgbAndTaggedCmyk,
            "taggedSource" => Self::TaggedSource,
            "destination" => Self::Destination,
            _ => return None,
        })
    }

    /// The policy that decides what `opts` writes: `None` when `output.profiles` is unset, or the
    /// standard writes the same profiles whatever is asked.
    fn in_effect(opts: &PdfOptions) -> Option<Self> {
        if !matches!(opts.standard, Standard::None | Standard::PdfX4) {
            return None;
        }
        opts.output.profiles.and_then(|p| Self::parse(p.id()))
    }

    /// Whether CMYK images keep a profile of their own whatever their format.
    fn tags_cmyk(self) -> bool {
        matches!(self, Self::All | Self::RgbAndTaggedCmyk | Self::TaggedSource)
    }

    /// Whether RGB and CMYK colours without a profile take the document's.
    fn documents(self) -> (bool, bool) {
        match self {
            Self::All => (true, true),
            Self::RgbAndTaggedCmyk => (true, false),
            Self::None | Self::TaggedSource | Self::Destination => (false, false),
        }
    }
}

/// Refuse a policy that doesn't go with the conversion: `destination` needs one, the others but
/// `none` have no colour left in its source space.
pub(crate) fn check(o: &OutputSettings) -> Result<()> {
    let Some(asked) = o.profiles else { return Ok(()) };
    let id = asked.id();
    let converts = o.conversion != ColorConversion::None;
    let why = match Policy::parse(id) {
        Some(Policy::All | Policy::RgbAndTaggedCmyk | Policy::TaggedSource) if converts => "needs conversion none",
        Some(Policy::Destination) if !converts => "needs a conversion",
        Some(_) => return Ok(()),
        None => "can't be written: use none, all, taggedSource or destination",
    };
    Err(PdfError::Unsupported(format!("`output.profiles` `{id}` {why}")))
}

/// The warning for a policy the standard leaves no room for.
pub(crate) fn overridden(opts: &PdfOptions) -> Option<String> {
    let asked = opts.output.profiles?;
    let why = match opts.standard {
        Standard::PdfX1a | Standard::PdfX3 => "its colours are device colours",
        Standard::PdfA2b => "its profiles follow the standard",
        _ => return None,
    };
    (Policy::parse(asked.id()) != Some(Policy::None))
        .then(|| format!("{}: `output.profiles` `{}` was left out ({why})", opts.standard.label(), asked.id()))
}

/// Whether the export converts colours into a CMYK destination.
fn converts_to_cmyk(opts: &PdfOptions) -> bool {
    opts.output.conversion != ColorConversion::None && !crate::srgb_destination(&opts.output)
}

/// Whether a CMYK TIFF or Photoshop file is tagged with the profile it carries, as a CMYK JPEG is.
pub(crate) fn tags_cmyk_images(opts: &PdfOptions) -> bool {
    Policy::in_effect(opts).is_some_and(Policy::tags_cmyk)
}

/// Whether an RGB image without a profile of its own is left untagged in a document whose RGB
/// profile isn't sRGB. Not when it is converted, which reads it with that profile.
pub(crate) fn untags_document_rgb(opts: &PdfOptions) -> bool {
    opts.standard == Standard::None && !converts_to_cmyk(opts) && matches!(Policy::in_effect(opts), Some(Policy::None | Policy::TaggedSource))
}

/// Whether CMYK images leave out their own profile: their preserved numbers are the destination's.
pub(crate) fn untags_cmyk(opts: &PdfOptions) -> bool {
    Policy::in_effect(opts) == Some(Policy::Destination) && opts.output.conversion == ColorConversion::PreserveNumbers && converts_to_cmyk(opts)
}

/// The document's RGB profile, as a PDF takes it.
fn document_rgb(cms: &Cms) -> Result<Cow<'static, [u8]>> {
    if cms.rgb_is_srgb() {
        return Ok(Cow::Borrowed(SRGB_ICC));
    }
    let name = &cms.settings().rgb;
    let profile = designcraft_color::cms::profile_icc(name)
        .ok_or_else(|| PdfError::Write(format!("Output: the document's RGB profile `{name}` is unavailable")))?;
    Ok(Cow::Owned(icc_for_pdf17(Arc::new(profile.to_bytes().to_vec())).to_vec()))
}

/// Whether a colour of `bytes` carries [`SRGB_ICC`], which untagged RGB images get in PDF/X-4.
fn carries_srgb(bytes: &[u8]) -> bool {
    craft_pdf::syntax::Pdf::new(bytes.to_vec()).is_ok_and(|pdf| profile_stream(&pdf, SRGB_ICC, 3).is_some())
}

/// Attaches the profiles of the colours that carry none of their own. `print_icc` is the CMYK
/// profile written for print output, `document` the document's colour context and `written` the
/// one its CMYK colours are written for: the Output destination's, else the document's.
pub(crate) fn attach(
    bytes: Vec<u8>,
    print_icc: Option<&[u8]>,
    document: &Cms,
    written: &Cms,
    opts: &PdfOptions,
    warnings: &mut Vec<String>,
) -> Result<Vec<u8>> {
    let Some(policy) = Policy::in_effect(opts) else {
        return crate::default_cmyk::attach(bytes, print_icc, document, opts.standard, warnings);
    };
    let x4 = opts.standard == Standard::PdfX4;
    let into_srgb = crate::rgb_output(opts);
    let (rgb, cmyk) = policy.documents();

    let cmyk = match policy {
        Policy::Destination if !into_srgb => Some(written),
        _ => cmyk.then_some(document),
    };
    let cmyk = match cmyk {
        Some(cms) if uses_device(&bytes, Model::Cmyk)? => {
            let (_, icc, replaced) = crate::pdfx::print_settings_and_profile_with(cms, false)?;
            if let Some(warning) = replaced.filter(|w| !warnings.contains(w)) {
                warnings.push(warning);
            }
            Some(icc)
        }
        _ => None,
    };

    let device_rgb = uses_device(&bytes, Model::Rgb)?;
    let to_srgb = policy == Policy::Destination && into_srgb;
    if x4 && !rgb && (device_rgb || (policy != Policy::Destination && carries_srgb(&bytes))) {
        warnings.push(
            "PDF/X-4: RGB colours without a profile of their own were given one, whatever `output.profiles` says: PDF/X needs them characterized"
                .into(),
        );
    }
    if device_rgb && to_srgb && !document.rgb_is_srgb() {
        warnings.push(format!(
            "Output: the document's RGB colours keep their `{}` numbers, and `output.profiles` `destination` describes them as sRGB, so they may look different",
            document.settings().rgb
        ));
    }
    let rgb = if device_rgb && to_srgb {
        Some(Cow::Borrowed(SRGB_ICC))
    } else if device_rgb && (rgb || x4) {
        Some(document_rgb(document)?)
    } else {
        None
    };

    let same = |icc| Attached { icc, reuse: Reuse::Same };
    apply_defaults(&bytes, &Defaults { cmyk: cmyk.as_deref().map(same), rgb: rgb.as_deref().map(same), rgb_in_masks: x4 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProfileInclusion;

    /// Every policy goes with some conversion and is refused, by its name, with the others.
    #[test]
    fn a_policy_is_refused_with_a_conversion_it_does_not_go_with() {
        let output = |conversion, profiles| OutputSettings { conversion, profiles: Some(profiles), ..Default::default() };
        for conversion in [ColorConversion::Destination, ColorConversion::PreserveNumbers] {
            for source in [ProfileInclusion::All, ProfileInclusion::TaggedSource] {
                assert!(check(&output(ColorConversion::None, source)).is_ok());
                let refused = check(&output(conversion, source)).unwrap_err().to_string();
                assert!(refused.contains(source.id()) && refused.contains("needs conversion none"), "{refused}");
            }
            assert!(check(&output(conversion, ProfileInclusion::Destination)).is_ok());
            assert!(check(&output(conversion, ProfileInclusion::None)).is_ok());
        }
        assert!(check(&output(ColorConversion::None, ProfileInclusion::None)).is_ok());
        let refused = check(&output(ColorConversion::None, ProfileInclusion::Destination)).unwrap_err().to_string();
        assert!(refused.contains("destination") && refused.contains("needs a conversion"), "{refused}");
    }

    /// RGB and Tagged CMYK lies between Tagged Source and All: the document's profile on RGB, CMYK
    /// only where an image brings one.
    #[test]
    fn rgb_and_tagged_cmyk_takes_the_documents_rgb_only() {
        let policy = Policy::parse("rgbAndTaggedCmyk").unwrap();
        assert_eq!(policy.documents(), (true, false));
        assert!(policy.tags_cmyk());
    }
}
