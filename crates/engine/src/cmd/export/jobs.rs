//! What an export's writer tells the job that runs it.
//!
//! A writer calls [`step`] where it can stop: before each page, before each long stage and before
//! it writes. Outside a job the call does nothing, so a command has one implementation for both.
//! Files go through `crate::io::write_file`: a job keeps them aside and puts them in place
//! together once the whole export has succeeded, so a writer needs no cleanup of its own.

use crate::Result;

/// How far an export is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Preparing,
    /// About to write page (or image, or chapter) `number` of `of`, from 1.
    Page {
        number: usize,
        of: usize,
    },
    /// The pages are done; the file is being put together.
    Finishing,
}

/// Reports `step` and returns an error when the export has been cancelled: pass it on with `?`.
pub(crate) fn step(_step: Step) -> Result<()> {
    Ok(())
}

/// What stopped an export, which decides the help its message offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportErrorKind {
    Write,
    Memory,
    Image,
    Font,
    Layout,
    Standard,
    Cancelled,
    Other,
}

/// Notes why the export is about to fail, for the message the user gets: call it just before
/// returning the error. `item` names the image or font at fault. The page is the last one given
/// to [`step`].
pub(crate) fn blame(_kind: ExportErrorKind, _item: Option<&str>) {}
