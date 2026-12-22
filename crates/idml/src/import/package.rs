use super::{IdmlError, Result};

/// An IDML package reader backed by the shared bounded package implementation.
pub(super) struct Package<'a> {
    inner: craft_idml::Package<'a>,
}

impl<'a> Package<'a> {
    pub(super) fn open(bytes: &'a [u8]) -> Result<Self> {
        craft_idml::Package::open(bytes).map(|inner| Package { inner }).map_err(|e| IdmlError::NotIdml(e.to_string()))
    }

    /// Reads the designmap, XML parts, included resources and metadata with the shared parser ([`model`]).
    pub(super) fn document(&mut self) -> Result<craft_idml::model::ModelDocument> {
        self.inner.document().map(model).map_err(|e| match e {
            craft_idml::Error::TooLarge { part, limit } => IdmlError::Part { part, msg: format!("larger than the {limit}-byte package read limit") },
            craft_idml::Error::Part { part, msg } => IdmlError::Part { part, msg },
            other => IdmlError::NotIdml(other.to_string()),
        })
    }
}

/// The typed nodes of a document that was read. What is nested too deeply to walk is left out first, with a warning.
pub(super) fn model(mut read: craft_idml::Document) -> craft_idml::model::ModelDocument {
    read.warnings.extend(super::nesting::limit(&mut read.top));
    craft_idml::model::ModelDocument::from_package(read)
}

#[cfg(test)]
pub(crate) use craft_idml::value::percent_decode;
pub(crate) use craft_idml::value::uri_to_path;
