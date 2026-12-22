//! What the engine says about a print job, in the words of the dialog. Only what is shown or read out goes through here: the
//! draft's `status` and what the commands answer keep the engine's text, which names the section at fault.

use super::{PRINT_SECTIONS, plain, summary};
use crate::DesignApp;
use crate::dialogs::{Dialog, parameter_names};
use crate::i18n::tr;

/// The parameters whose row has another key.
const ROWS: [(&str, &str); 24] = [
    ("guides", "guidesOn"),
    ("guides.rulers", "guidesOn"),
    ("guides.baselineGrid", "guidesOn"),
    ("media", "paperSize"),
    ("paper", "paperSize"),
    ("paper.size", "paperSize"),
    ("scale.width", "scaleWidth"),
    ("scale.height", "scaleHeight"),
    ("tile.mode", "tile"),
    ("thumbnails.perSheet", "perSheet"),
    ("marks.crop", "marksCrop"),
    ("marks.bleed", "marksBleed"),
    ("marks.registration", "marksRegistration"),
    ("marks.colorBars", "marksColorBars"),
    ("marks.pageInfo", "marksPageInfo"),
    ("marks.type", "marksType"),
    ("marks.weight", "marksWeight"),
    ("marks.offset", "marksOffset"),
    ("compression", "imageQuality"),
    ("handling", "colorHandling"),
    ("colorManagement.handling", "colorHandling"),
    ("colorManagement.profile", "printerProfile"),
    ("colorManagement.preserveRgb", "preserveRgb"),
    ("colorManagement.preserveCmyk", "preserveCmyk"),
];

/// The names, i18n keys, of the parameters whose row only shows beside some other settings, or that are no row of their own but a
/// group, a choice or a column. They go before the rows, so a parameter has one name whatever shows.
const LABELS: [(&str, &str); 29] = [
    ("printer", "Printer:"),
    // The field stands under the choice Range and shows no caption.
    ("pages", "Range:"),
    ("layouts", "Layouts:"),
    ("separateJobs", "Print each layout separately"),
    ("paper.width", "Width:"),
    ("paper.height", "Height:"),
    ("paper.offset", "Offset:"),
    ("paper.gap", "Gap:"),
    ("paper.transverse", "Transverse"),
    ("scale", "Scale:"),
    ("tile.overlap", "Overlap:"),
    ("tileZeroPoint", "Zero point X:"),
    ("marks", "Marks"),
    ("bleed", "Bleed"),
    ("slug", "Slug"),
    // Its older form.
    ("grayscale", "Composite Gray"),
    ("simulateOverprint", "Simulate Overprint"),
    ("separationsOutput", "Output:"),
    ("plateResolution", "Resolution (dpi):"),
    ("inks", "Inks"),
    ("print", "Print"),
    ("inks.frequency", "Frequency (lpi)"),
    ("inks.angle", "Angle (°)"),
    ("allSpotsToProcess", "Convert All Spots to Process"),
    ("flip", "Flip:"),
    ("negative", "Negative"),
    ("passThrough", "Send PDF as is (the printer decides colors)"),
    ("colorManagement", "Color Management"),
    ("driverOptions", "Printer Options"),
];

/// The names of the parameters in the Print dialog.
pub(super) struct Names {
    lang: String,
    rows: Vec<(String, String)>,
}

impl Names {
    /// Those of the dialog of the draft `d`, in the interface language.
    pub(super) fn of(app: &mut DesignApp, d: &Dialog) -> Self {
        // The Summary has no row that sets a parameter, and shows texts by these names itself.
        let sections = PRINT_SECTIONS.iter().filter(|spec| spec.id != summary::SECTION.id);
        let rows = parameter_names::of_rows(sections.flat_map(|spec| (spec.rows)(app, d)));
        Self { lang: app.ui.language.clone(), rows }
    }

    /// Those of [`LABELS`] only, for a section to use while it makes its rows.
    pub(super) fn without_rows(lang: &str) -> Self {
        Self { lang: lang.to_owned(), rows: Vec::new() }
    }

    /// What the dialog calls `parameter`, or a member of one after a dot; `None` when it has nothing for it.
    pub(super) fn name(&self, parameter: &str) -> Option<String> {
        let label = LABELS.iter().find(|(named, _)| *named == parameter).map(|(_, label)| tr(&self.lang, label));
        let of_row = || {
            let key = ROWS.iter().find(|(named, _)| *named == parameter).map_or(parameter, |(_, key)| *key);
            self.rows.iter().find(|(row, _)| row == key).map(|(_, label)| label.as_str())
        };
        label.or_else(of_row).map(parameter_names::without_colon)
    }

    /// The engine's text `why` by these names ([`parameter_names::in_words`]), without the words that name the command.
    pub(super) fn in_words(&self, why: &str) -> String {
        parameter_names::in_words(plain(why), |parameter| self.name(parameter), str::to_owned)
    }
}

/// [`Names::in_words`] for the draft `d`.
pub(super) fn in_words(app: &mut DesignApp, d: &Dialog, why: &str) -> String {
    // Without a quoted word there is nothing to name, and no need for the rows.
    if plain(why).contains('`') { Names::of(app, d).in_words(why) } else { plain(why).to_owned() }
}
