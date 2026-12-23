//! Shared Markdown documents embedded at compile time for deterministic tests.

/// Mixed formatting, identifiers, punctuation, and long phrases.
pub const REFACTOR: &str = include_str!("../assets/markdown/refactor.md");

/// Editing examples with twelve outline headings.
pub const EDITING: &str = include_str!("../assets/markdown/editing.md");

/// Long sections with repeated terms.
pub const THE_BUG: &str = include_str!("../assets/markdown/the-bug.md");

/// Workspace references and repeated phrase fragments.
pub const BOARD_REFERENCES: &str = include_str!("../assets/markdown/board-references.md");

/// Markdown content from the Drawing Board card description.
pub const DRAWING_BOARD_DESCRIPTION: &str =
    include_str!("../assets/markdown/drawing-board-description.md");
