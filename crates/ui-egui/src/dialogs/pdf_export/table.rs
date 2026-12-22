//! The presets the open Export PDF dialog lists, as `preset.*` and the document keep them. The
//! dialog carries them, so its model reads a preset without the session.

use std::sync::{Arc, LazyLock};

use designcraft_doc::presets::same_name;
use designcraft_doc::{OutputParams, PdfExportOutput};
use designcraft_engine::cmd::{DEFAULT_PDF_PRESET, unusable_pdf_settings};
use designcraft_engine::presets::{PresetKind, Source, kind};
use serde_json::Value;

use crate::DesignApp;

/// The row of the settings stored with the document.
pub(crate) const DOCUMENT_SETTINGS: &str = "Current Document Settings";

/// One preset.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    pub name: String,
    /// `Document` is the one row of the document's stored settings.
    pub source: Source,
    pub settings: OutputParams,
    /// What the preset is for: a built-in's sentence in English, or the user's text.
    pub description: Option<String>,
    /// The settings that can't be used here.
    pub unusable: Vec<String>,
}

/// The presets, in list order.
#[derive(Clone, Debug)]
pub(crate) struct Table {
    rows: Arc<Vec<Row>>,
    /// The presets and the document they were read from.
    read: Option<Read>,
}

/// The session's presets revision, and the active document's uid, identity and revision.
type Read = (u64, Option<(u64, u64, u64)>);

static BUILT_IN: LazyLock<Arc<Vec<Row>>> = LazyLock::new(|| {
    let row = |(name, PdfExportOutput(settings)): (String, PdfExportOutput)| {
        let description = <PdfExportOutput as PresetKind>::description(&name).map(str::to_owned);
        Row { name, source: Source::BuiltIn, settings, description, unusable: Vec::new() }
    };
    Arc::new(PdfExportOutput::builtins().into_iter().map(row).collect())
});

/// The built-in presets.
impl Default for Table {
    fn default() -> Self {
        Self { rows: Arc::clone(&BUILT_IN), read: None }
    }
}

impl Table {
    /// The presets as they are now.
    fn read(app: &DesignApp, read: Read) -> Table {
        let mut rows = Vec::new();
        let stored = app.session.active().and_then(|st| st.doc.settings.output.pdf_export.clone());
        if let Some(PdfExportOutput(settings)) = stored {
            let unusable = unusable_pdf_settings(&app.session, &settings);
            rows.push(Row { name: DOCUMENT_SETTINGS.into(), source: Source::Document, settings, description: None, unusable });
        }
        let listed = kind(PdfExportOutput::ID).map(|k| k.list(&app.session, true)).unwrap_or_default();
        for preset in listed.into_iter().filter(|l| !l.overridden) {
            let Some(Value::Object(settings)) = preset.settings else { continue };
            let settings = OutputParams(settings);
            let unusable = unusable_pdf_settings(&app.session, &settings);
            rows.push(Row { name: preset.name, source: preset.source, settings, description: preset.description, unusable });
        }
        // The user's `[Default]` stands where the built-in one does.
        if let Some(at) = rows.iter().position(|row| row.source == Source::User && same_name(&row.name, DEFAULT_PDF_PRESET)) {
            let own = rows.remove(at);
            let first = rows.iter().position(|row| row.source != Source::Document).unwrap_or(rows.len());
            rows.insert(first, own);
        }
        Table { rows: Arc::new(rows), read: Some(read) }
    }

    /// The presets as they are now, when they changed since this table was read.
    pub(super) fn changed(&self, app: &DesignApp) -> Option<Table> {
        let now = (app.session.presets_revision, app.session.active().map(|st| (st.uid, st.identity_epoch, st.revision)));
        (self.read != Some(now)).then(|| Table::read(app, now))
    }

    pub(crate) fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The preset `name`, in any case.
    pub(crate) fn get(&self, name: &str) -> Option<&Row> {
        self.rows.iter().find(|row| same_name(&row.name, name.trim()))
    }

    /// Where a preset `gone` from this table went: the one the user made or renamed since `before`
    /// that has its settings.
    pub(super) fn renamed(&self, before: &Table, gone: &Row) -> Option<&Row> {
        self.rows.iter().find(|row| row.source == Source::User && row.settings == gone.settings && before.get(&row.name).is_none())
    }
}
