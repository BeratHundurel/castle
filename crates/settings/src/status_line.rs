use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// An optional part of the document editor status line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusLineItem {
    FileLocation,
    SaveState,
    CursorPosition,
    Lines,
    Words,
    Characters,
    ReadingTime,
    DocumentType,
    ViewMode,
    Export,
    WritingTools,
    Outline,
    ZenMode,
}

impl StatusLineItem {
    /// Every item, in the order the status line shows them.
    pub const ALL: [Self; 13] = [
        Self::FileLocation,
        Self::SaveState,
        Self::CursorPosition,
        Self::Lines,
        Self::Words,
        Self::Characters,
        Self::ReadingTime,
        Self::DocumentType,
        Self::ViewMode,
        Self::Export,
        Self::WritingTools,
        Self::Outline,
        Self::ZenMode,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FileLocation => "File Location",
            Self::SaveState => "Save State",
            Self::CursorPosition => "Cursor Position",
            Self::Lines => "Line Count",
            Self::Words => "Word Count",
            Self::Characters => "Character Count",
            Self::ReadingTime => "Reading Time",
            Self::DocumentType => "Document Type",
            Self::ViewMode => "View Mode",
            Self::Export => "Export",
            Self::WritingTools => "Focus and Typewriter",
            Self::Outline => "Outline Toggle",
            Self::ZenMode => "Zen Mode",
        }
    }

    pub(crate) fn description(self) -> &'static str {
        match self {
            Self::FileLocation => "Folder and file name of the open document.",
            Self::SaveState => "Whether changes are saved. Save problems always appear.",
            Self::CursorPosition => "Line and column of the cursor while writing.",
            Self::Lines => "Number of lines in the document.",
            Self::Words => "Number of words in the document.",
            Self::Characters => "Number of characters in the document.",
            Self::ReadingTime => "Estimated reading time at 200 words per minute.",
            Self::DocumentType => "Format of the document, such as Markdown or JSON.",
            Self::ViewMode => "Write, side by side, and read buttons for Markdown notes.",
            Self::Export => "Export and print menu.",
            Self::WritingTools => "Focus mode and typewriter scrolling buttons.",
            Self::Outline => "Button that shows or hides the document outline.",
            Self::ZenMode => "Button that enters or leaves zen mode.",
        }
    }

    pub fn default_visible(self) -> bool {
        !matches!(self, Self::CursorPosition | Self::ReadingTime)
    }

    fn key(self) -> &'static str {
        match self {
            Self::FileLocation => "file_location",
            Self::SaveState => "save_state",
            Self::CursorPosition => "cursor_position",
            Self::Lines => "lines",
            Self::Words => "words",
            Self::Characters => "characters",
            Self::ReadingTime => "reading_time",
            Self::DocumentType => "document_type",
            Self::ViewMode => "view_mode",
            Self::Export => "export",
            Self::WritingTools => "writing_tools",
            Self::Outline => "outline",
            Self::ZenMode => "zen_mode",
        }
    }
}

/// Item visibility keyed by name, so a settings file with unknown or missing
/// items still loads.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct StatusLineItems(BTreeMap<String, bool>);

impl Default for StatusLineItems {
    fn default() -> Self {
        Self(
            StatusLineItem::ALL
                .into_iter()
                .map(|item| (item.key().to_string(), item.default_visible()))
                .collect(),
        )
    }
}

impl StatusLineItems {
    pub(crate) fn is_visible(&self, item: StatusLineItem) -> bool {
        self.0
            .get(item.key())
            .copied()
            .unwrap_or_else(|| item.default_visible())
    }

    pub(crate) fn set_visible(&mut self, item: StatusLineItem, visible: bool) {
        self.0.insert(item.key().to_string(), visible);
    }

    /// Adds missing items and drops unknown ones.
    pub(crate) fn normalize(&mut self) {
        let mut normalized = Self::default();
        for item in StatusLineItem::ALL {
            normalized.set_visible(item, self.is_visible(item));
        }
        *self = normalized;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_keeps_choices_fills_defaults_and_drops_unknown_items() {
        let mut items: StatusLineItems =
            serde_json::from_str(r#"{"words":false,"reading_time":true,"weather":true}"#)
                .expect("status line items should deserialize");
        items.normalize();

        assert!(!items.is_visible(StatusLineItem::Words));
        assert!(items.is_visible(StatusLineItem::ReadingTime));
        assert!(items.is_visible(StatusLineItem::Export));
        assert!(!items.is_visible(StatusLineItem::CursorPosition));
        assert_eq!(items.0.len(), StatusLineItem::ALL.len());
        assert!(!items.0.contains_key("weather"));
    }
}
