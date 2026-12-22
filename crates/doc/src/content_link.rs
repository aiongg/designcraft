//! Linked content: an object or a story that is a copy of another (its parent), in the same document
//! or in another one, and can be updated when the parent changes. The copy (the child) holds the
//! link; the parent knows nothing of its children.

use serde::{Deserialize, Serialize};

use crate::{ItemId, StoryId, StyleKind};

/// Another DesignCraft document a link names: by its [`crate::Document::link_id`], with the file it
/// was in when the link was made.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DocRef {
    pub id: String,
    /// The file's name (its title when it was never saved), for people.
    pub name: String,
    /// The file, absolute. `None`: the document was never saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The second place to look for the file: in a file, its path from the folder of the document
    /// that holds the link; in memory, the absolute path that gave when the document was opened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_relative: Option<String>,
}

/// The object a link copies, by its id in its document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkedObject {
    /// An object with its content.
    Item(ItemId),
    /// A story: its text alone.
    Story(StoryId),
}

/// What a child is a copy of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentParent {
    /// `None`: the document the child is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc: Option<DocRef>,
    pub object: LinkedObject,
    /// The parent's name when the link was made, shown when the parent is gone.
    #[serde(default)]
    pub label: String,
}

/// The parts of a linked object that a local edit changes and an update replaces separately.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinkPart {
    Appearance,
    SizeShape,
    Interactivity,
    FrameContent,
    Others,
}

impl LinkPart {
    pub const ALL: [LinkPart; 5] =
        [LinkPart::Appearance, LinkPart::SizeShape, LinkPart::Interactivity, LinkPart::FrameContent, LinkPart::Others];

    /// The part's key in [`Preserve`], [`PartStamps`] and command results.
    pub fn id(self) -> &'static str {
        match self {
            LinkPart::Appearance => "appearance",
            LinkPart::SizeShape => "sizeShape",
            LinkPart::Interactivity => "interactivity",
            LinkPart::FrameContent => "frameContent",
            LinkPart::Others => "others",
        }
    }
}

/// One stamp for each [`LinkPart`]; empty where none was taken yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PartStamps {
    pub appearance: String,
    pub size_shape: String,
    pub interactivity: String,
    pub frame_content: String,
    pub others: String,
}

impl PartStamps {
    pub fn of(&self, part: LinkPart) -> &String {
        match part {
            LinkPart::Appearance => &self.appearance,
            LinkPart::SizeShape => &self.size_shape,
            LinkPart::Interactivity => &self.interactivity,
            LinkPart::FrameContent => &self.frame_content,
            LinkPart::Others => &self.others,
        }
    }

    pub fn of_mut(&mut self, part: LinkPart) -> &mut String {
        match part {
            LinkPart::Appearance => &mut self.appearance,
            LinkPart::SizeShape => &mut self.size_shape,
            LinkPart::Interactivity => &mut self.interactivity,
            LinkPart::FrameContent => &mut self.frame_content,
            LinkPart::Others => &mut self.others,
        }
    }
}

/// The parts of the child an update leaves as they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preserve {
    pub appearance: bool,
    pub size_shape: bool,
    pub interactivity: bool,
    pub frame_content: bool,
    pub others: bool,
}

impl Preserve {
    pub fn keeps(&self, part: LinkPart) -> bool {
        match part {
            LinkPart::Appearance => self.appearance,
            LinkPart::SizeShape => self.size_shape,
            LinkPart::Interactivity => self.interactivity,
            LinkPart::FrameContent => self.frame_content,
            LinkPart::Others => self.others,
        }
    }
}

/// Link Options: how one link updates.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LinkOptions {
    /// Saving the document updates the link first.
    pub update_on_save: bool,
    /// The user is asked before an update replaces local edits.
    pub warn_on_overwrite: bool,
    pub preserve: Preserve,
    /// Forced line breaks become spaces in the child.
    pub remove_forced_line_breaks: bool,
    /// The document's [`StyleMapping`]s for the parent's document apply.
    pub custom_style_mapping: bool,
    /// Styles are matched by name. Off: a style this document defines differently comes in as a
    /// renamed copy, so that the content keeps its look.
    pub map_styles: bool,
}

impl Default for LinkOptions {
    fn default() -> Self {
        LinkOptions {
            update_on_save: false,
            warn_on_overwrite: true,
            preserve: Preserve::default(),
            remove_forced_line_breaks: false,
            custom_style_mapping: false,
            map_styles: true,
        }
    }
}

/// The name a style of the parent's document came in under, for a link that keeps source
/// formatting: the next update uses it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenamedStyle {
    pub kind: StyleKind,
    pub from: String,
    pub to: String,
}

/// The link of a child to its parent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentLink {
    pub parent: ContentParent,
    /// The stamp of the parent's content when it was copied; empty when it wasn't known, which
    /// reads as changed.
    #[serde(default)]
    pub parent_stamp: String,
    /// The stamps of the child as the latest update left it: a part with another stamp now was
    /// edited here. A story uses [`PartStamps::frame_content`] alone.
    #[serde(default)]
    pub child_stamps: PartStamps,
    /// When the content was last taken from the parent (seconds since 1970).
    #[serde(default)]
    pub updated_at: i64,
    #[serde(default)]
    pub options: LinkOptions,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub renamed_styles: Vec<RenamedStyle>,
}

/// The document's own rules for the styles of content linked from one document.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StyleMapping {
    /// The source's [`crate::Document::link_id`]; empty for content of this document.
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub source_name: String,
    pub kind: StyleKind,
    #[serde(default)]
    pub rules: Vec<StyleRule>,
}

/// One rule: the source's style (or every style of its group) `from` takes this document's `to`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StyleRule {
    pub from: String,
    pub to: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub group: bool,
}

/// The page of a layout document (DesignCraft, IDML, INDD) that a placed group of objects shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlacedPage {
    /// The file's name.
    pub name: String,
    /// The file, absolute.
    pub path: String,
    /// As [`DocRef::path_relative`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_relative: Option<String>,
    /// The page's position in the file, from 0.
    pub page: u32,
}

impl crate::Story {
    /// Does the story follow another one ([`crate::Story::link`], [`crate::Story::content_link`])?
    pub fn is_linked(&self) -> bool {
        self.link.is_some() || self.content_link.is_some()
    }
}
