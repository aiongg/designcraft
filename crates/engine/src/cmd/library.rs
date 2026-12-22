//! Object libraries: files of reusable objects, each a snippet (items with their stories, styles, swatches and images).
//! Several are open at once: `store` has the model, `format` the file.

pub(super) mod commands;
mod content;
mod edit;
mod files;
mod format;
mod place;
mod query;
mod store;

pub use content::THUMB_SIDE;
pub use query::{LibraryFilter, LibrarySort};
pub use store::{ItemKind, Libraries, Library, LibraryItem, MAX_DESCRIPTION, MAX_ITEMS, MAX_NAME};

#[cfg(test)]
mod library_tests;
