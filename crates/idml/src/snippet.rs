//! Object snippets (`.idms`): page items, with what they use, as a single XML document.

mod container;

pub use container::{MAX_SNIPPET_BYTES, MAX_SNIPPET_DEPTH, Snippet, is_snippet, read_snippet, snippet_xml};
