use pulldown_cmark::{Event, Tag};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    EmbeddedBoard, ExportDocument, NoteFormat,
    content::{code_text, diagram_scale, markdown_events},
    references::find_references,
    svg,
};

pub(crate) const SVG_MIME_TYPE: &str = "image/svg+xml";

/// Looks up what a document refers to but does not contain.
pub trait ExportSource {
    /// The file behind a local image destination.
    fn image_path(&self, source: &str) -> Option<PathBuf>;
    /// A Mermaid diagram drawn as SVG, or `None` to export its source.
    fn diagram_svg(&self, source: &str) -> Option<String>;
    /// The readable name for the text between `[[` and `]]`, or `None` to leave it as written.
    fn reference_label(&self, reference: &str) -> Option<String>;
    /// The board view that `![[reference]]` shows, or `None` to export its label.
    fn embedded_board(&self, reference: &str) -> Option<EmbeddedBoard>;
}

/// Everything a document refers to, keyed by how its Markdown spells it.
///
/// Exports are single files, so images and diagrams travel inside them.
#[derive(Clone, Debug, Default)]
pub struct ExportResources {
    images: HashMap<String, ExportImage>,
    diagrams: HashMap<String, ExportDiagram>,
    reference_labels: HashMap<String, String>,
    boards: HashMap<String, EmbeddedBoard>,
}

#[derive(Clone, Debug)]
pub(crate) struct ExportImage {
    pub mime_type: &'static str,
    pub bytes: Vec<u8>,
}

#[derive(Clone, Debug)]
pub(crate) struct ExportDiagram {
    pub svg: String,
    pub width: f32,
    pub height: f32,
}

impl ExportResources {
    /// Collects what `document` refers to. Unresolved and unreadable images, and files
    /// that are not images, are left out and exported as their description.
    pub fn load(document: &ExportDocument, source: &impl ExportSource) -> Self {
        let mut resources = Self::default();
        for markdown in markdown_bodies(document) {
            for reference in find_references(markdown) {
                if !resources.reference_labels.contains_key(reference.target)
                    && let Some(label) = source.reference_label(reference.target)
                {
                    resources
                        .reference_labels
                        .insert(reference.target.to_string(), label);
                }
                if reference.is_embed
                    && !resources.boards.contains_key(reference.target)
                    && let Some(board) = source.embedded_board(reference.target)
                {
                    resources.boards.insert(reference.target.to_string(), board);
                }
            }
            resources.load_embedded(markdown, source);
        }
        resources
    }

    fn load_embedded(&mut self, markdown: &str, source: &impl ExportSource) {
        let unresolved = Self::default();
        let mut events = markdown_events(markdown, &unresolved);
        while let Some(event) = events.next() {
            match event {
                Event::Start(Tag::Image { dest_url, .. })
                    if !is_remote(&dest_url) && !self.images.contains_key(dest_url.as_ref()) =>
                {
                    let path = source.image_path(&dest_url);
                    if let Some(image) = path.and_then(|path| read_image(&path)) {
                        self.images.insert(dest_url.into_string(), image);
                    }
                }
                Event::Start(Tag::CodeBlock(kind)) if diagram_scale(&kind).is_some() => {
                    let text = code_text(&mut events);
                    if !self.diagrams.contains_key(&text)
                        && let Some(svg) = source.diagram_svg(&text)
                        && let Some((width, height)) = svg::size(svg.as_bytes())
                    {
                        self.diagrams
                            .insert(text, ExportDiagram { svg, width, height });
                    }
                }
                _ => {}
            }
        }
    }

    pub(crate) fn image(&self, source: &str) -> Option<&ExportImage> {
        self.images.get(source)
    }

    pub(crate) fn diagram(&self, source: &str) -> Option<&ExportDiagram> {
        self.diagrams.get(source)
    }

    pub(crate) fn reference_label(&self, reference: &str) -> Option<&str> {
        self.reference_labels.get(reference).map(String::as_str)
    }

    pub(crate) fn board(&self, reference: &str) -> Option<&EmbeddedBoard> {
        self.boards.get(reference)
    }
}

pub(crate) fn is_remote(source: &str) -> bool {
    ["http://", "https://", "data:image/"]
        .iter()
        .any(|scheme| source.starts_with(scheme))
}

fn markdown_bodies(document: &ExportDocument) -> Vec<&str> {
    match document {
        ExportDocument::Note(note) if note.format == NoteFormat::Markdown => vec![&note.body],
        ExportDocument::Note(_) => Vec::new(),
        ExportDocument::Board(board) => board
            .columns
            .iter()
            .flat_map(|column| &column.cards)
            .map(|card| card.description.as_str())
            .collect(),
    }
}

/// Identifies the file by its content so that a note cannot embed arbitrary files.
fn read_image(path: &Path) -> Option<ExportImage> {
    let bytes = fs::read(path).ok()?;
    let mime_type = match image::guess_format(&bytes) {
        Ok(format) => format.to_mime_type(),
        Err(_) if is_svg(path, &bytes) => SVG_MIME_TYPE,
        Err(_) => return None,
    };
    Some(ExportImage { mime_type, bytes })
}

fn is_svg(path: &Path, bytes: &[u8]) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"))
        && std::str::from_utf8(bytes).is_ok_and(|text| text.contains("<svg"))
}
