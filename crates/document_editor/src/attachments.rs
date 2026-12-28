use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::Paste;
use gpui_kit::component::text::{
    MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast::Node,
};
use gpui_kit::{
    App, ClipboardEntry, Context, FontWeight, HighlightStyle, ImageFormat, InteractiveText,
    IntoElement, ObjectFit, ParentElement as _, Styled as _, StyledImage as _, StyledText,
    UnderlineStyle, Window, div, img, relative,
};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write as _},
    ops::Range,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use runtime::AppRuntime;

use super::smart_editing::markdown_link_for_paste;
use super::{DocumentEditorView, DocumentKind};

enum AttachmentImport {
    ClipboardImage {
        bytes: Vec<u8>,
        extension: &'static str,
    },
    File(PathBuf),
}

struct ImportedAttachment {
    alt: String,
    file_name: String,
    is_image: bool,
}

#[derive(Clone)]
struct LocalImagePreview {
    path: PathBuf,
}

#[derive(Clone)]
struct LocalAttachmentLink {
    label: String,
    path: PathBuf,
    source_offset: usize,
}

#[derive(Clone)]
pub(super) struct LocalImagePlugin {
    data_dir: Arc<PathBuf>,
    document_dir: Option<PathBuf>,
}

impl LocalImagePlugin {
    pub(super) fn new(data_dir: Arc<PathBuf>, document_path: Option<&Path>) -> Self {
        Self {
            data_dir,
            document_dir: document_path.and_then(Path::parent).map(Path::to_path_buf),
        }
    }
}

impl MarkdownPlugin for LocalImagePlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "castle-local-attachment"
    }

    fn parse(&self, node: &Node, cx: &MarkdownParseContext<'_>) -> Option<MarkdownNode> {
        let Node::Paragraph(paragraph) = node else {
            return None;
        };
        let [child] = paragraph.children.as_slice() else {
            return None;
        };
        match child {
            Node::Image(image) => {
                let path = resolve_local_image_path(
                    &image.url,
                    self.data_dir.as_path(),
                    self.document_dir.as_deref(),
                )?;

                Some(
                    MarkdownNode::new(self.name(), LocalImagePreview { path })
                        .text(image.alt.clone())
                        .markdown(cx.node_source(node).unwrap_or_default()),
                )
            }
            Node::Link(link) => {
                let [Node::Text(label)] = link.children.as_slice() else {
                    return None;
                };
                let path = resolve_local_attachment_path(&link.url, self.data_dir.as_path())?;
                let source_offset = cx.offset()
                    + node
                        .position()
                        .map(|position| position.start.offset)
                        .unwrap_or_default();

                Some(
                    MarkdownNode::new(
                        self.name(),
                        LocalAttachmentLink {
                            label: label.value.clone(),
                            path,
                            source_offset,
                        },
                    )
                    .text(label.value.clone())
                    .markdown(cx.node_source(node).unwrap_or_default()),
                )
            }
            _ => None,
        }
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(link) = node.data::<LocalAttachmentLink>() {
            let path = link.path.clone();
            let link_color = cx.theme().link;
            let label_length = link.label.len();
            let text = InteractiveText::new(
                ("local-attachment-link", link.source_offset),
                StyledText::new(link.label.clone()).with_highlights([(
                    0..label_length,
                    HighlightStyle {
                        color: Some(link_color),
                        font_weight: Some(FontWeight::MEDIUM),
                        underline: Some(UnderlineStyle {
                            thickness: gpui_kit::px(1.),
                            color: Some(link_color),
                            wavy: false,
                        }),
                        ..Default::default()
                    },
                )]),
            )
            .on_click(
                std::iter::once(0..label_length).collect(),
                move |_, _, cx| {
                    if let Ok(url) = document_export::file_url(&path) {
                        cx.open_url(&url);
                    }
                },
            );

            return div().w_full().child(text).into_any_element();
        }

        let Some(image) = node.data::<LocalImagePreview>() else {
            return div().into_any_element();
        };

        img(image.path.clone())
            .object_fit(ObjectFit::Contain)
            .max_w(relative(1.))
            .into_any_element()
    }
}

/// Resolves a Markdown image destination to a local file, or `None` for remote images
/// and paths that leave their base directory.
pub fn resolve_local_image_path(
    url: &str,
    data_dir: &Path,
    document_dir: Option<&Path>,
) -> Option<PathBuf> {
    let path = PathBuf::from(url);
    if path.is_absolute() {
        return Some(path);
    }

    let components = path.components().collect::<Vec<_>>();
    if components.is_empty()
        || components
            .iter()
            .any(|component| !matches!(component, Component::CurDir | Component::Normal(_)))
    {
        return None;
    }

    let first = components.iter().find_map(|component| match component {
        Component::Normal(value) => Some(*value),
        Component::CurDir => None,
        _ => None,
    })?;
    let base_dir = if first == std::ffi::OsStr::new("attachments") {
        data_dir
    } else {
        document_dir?
    };

    Some(base_dir.join(path))
}

fn resolve_local_attachment_path(url: &str, data_dir: &Path) -> Option<PathBuf> {
    let path = PathBuf::from(url);
    if path.is_absolute() {
        return None;
    }

    let components = path.components().collect::<Vec<_>>();
    if components.len() < 3
        || components
            .iter()
            .any(|component| !matches!(component, Component::CurDir | Component::Normal(_)))
    {
        return None;
    }

    let first = components.iter().find_map(|component| match component {
        Component::Normal(value) => Some(*value),
        Component::CurDir => None,
        _ => None,
    })?;
    (first == std::ffi::OsStr::new("attachments")).then(|| data_dir.join(path))
}

impl DocumentEditorView {
    pub(super) fn on_action_paste(
        &mut self,
        _: &Paste,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.kind != DocumentKind::Markdown {
            return;
        }
        let Some(clipboard) = cx.read_from_clipboard() else {
            return;
        };
        let clipboard_text = clipboard.text();
        let note_id = self.note_id;

        let imports = clipboard
            .entries()
            .iter()
            .flat_map(|entry| match entry {
                ClipboardEntry::Image(image) => vec![AttachmentImport::ClipboardImage {
                    bytes: image.bytes.clone(),
                    extension: image.format.extension(),
                }],
                ClipboardEntry::ExternalPaths(paths) => paths
                    .paths()
                    .iter()
                    .cloned()
                    .map(AttachmentImport::File)
                    .collect(),
                ClipboardEntry::String(_) => Vec::new(),
            })
            .collect::<Vec<_>>();

        if imports.is_empty() {
            let selected = self.editor.read(cx).selected_value().to_string();
            if let Some(target) = clipboard_text.as_deref()
                && let Some(replacement) = markdown_link_for_paste(&selected, target)
            {
                cx.stop_propagation();
                self.editor.update(cx, |editor, cx| {
                    editor.replace(replacement, window, cx);
                    editor.focus(window, cx);
                });
            }
            return;
        }

        cx.stop_propagation();

        let attachment_dir = cx
            .global::<AppRuntime>()
            .data_dir()
            .join("attachments")
            .join(self.note_id.to_string());

        cx.spawn_in(window, async move |this, window| {
            let results = window
                .background_executor()
                .spawn(async move { import_attachments(imports, &attachment_dir) })
                .await;

            this.update_in(window, |this, window, cx| {
                let mut imported = Vec::new();
                let mut errors = Vec::new();

                for result in results {
                    match result {
                        Ok(attachment) => imported.push(attachment),
                        Err(error) => errors.push(error),
                    }
                }

                if imported.is_empty() {
                    if let Some(error) = errors.into_iter().next() {
                        this.persistence.save_state = super::SaveState::Error(error.into());
                        cx.notify();
                    }
                    return;
                }

                for error in errors {
                    eprintln!("{error}");
                }

                let markdown = imported
                    .iter()
                    .map(|attachment| markdown_attachment(attachment, note_id))
                    .collect::<Vec<_>>()
                    .join("\n\n");

                this.editor.update(cx, |editor, cx| {
                    let selected_range = editor.selected_range();
                    let current_text = editor.text().to_string();
                    let insertion =
                        markdown_for_insertion(&markdown, &current_text, selected_range);
                    editor.replace(insertion, window, cx);
                    editor.focus(window, cx);
                });
            })
            .ok();
        })
        .detach();
    }
}

fn import_attachments(
    imports: Vec<AttachmentImport>,
    attachment_dir: &Path,
) -> Vec<Result<ImportedAttachment, String>> {
    if let Err(error) = fs::create_dir_all(attachment_dir) {
        return vec![Err(format!(
            "Failed to create attachment directory {}: {error}",
            attachment_dir.display()
        ))];
    }

    imports
        .into_iter()
        .map(|import| import_attachment(import, attachment_dir))
        .collect()
}

fn import_attachment(
    import: AttachmentImport,
    attachment_dir: &Path,
) -> Result<ImportedAttachment, String> {
    match import {
        AttachmentImport::ClipboardImage { bytes, extension } => {
            let path = write_unique_attachment(
                attachment_dir,
                "pasted-image",
                Some(extension),
                move |file| file.write_all(&bytes),
            )
            .map_err(|error| format!("Failed to save pasted image: {error}"))?;
            let file_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("pasted-image")
                .to_string();
            Ok(ImportedAttachment {
                alt: "Pasted image".to_string(),
                file_name,
                is_image: true,
            })
        }
        AttachmentImport::File(source) => {
            let extension = normalized_attachment_extension(&source)?;
            let stem = source
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(sanitize_file_stem)
                .filter(|stem| !stem.is_empty())
                .unwrap_or_else(|| "attachment".to_string());
            let mut source_file = File::open(&source).map_err(|error| {
                format!("Failed to open attachment {}: {error}", source.display())
            })?;
            let path =
                write_unique_attachment(attachment_dir, &stem, extension.as_deref(), move |file| {
                    io::copy(&mut source_file, file).map(|_| ())
                })
                .map_err(|error| {
                    format!("Failed to copy attachment {}: {error}", source.display())
                })?;
            let file_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| "The attachment file name is not valid Unicode".to_string())?
                .to_string();

            Ok(ImportedAttachment {
                alt: source
                    .file_stem()
                    .and_then(|stem| stem.to_str())
                    .unwrap_or("Attachment")
                    .to_string(),
                file_name,
                is_image: normalized_image_extension(&source).is_some(),
            })
        }
    }
}

fn write_unique_attachment<F>(
    directory: &Path,
    stem: &str,
    extension: Option<&str>,
    writer: F,
) -> io::Result<PathBuf>
where
    F: FnOnce(&mut File) -> io::Result<()>,
{
    let mut writer = Some(writer);
    let mut suffix = 1usize;

    loop {
        let file_name = if suffix == 1 {
            attachment_file_name(stem, extension)
        } else {
            attachment_file_name(&format!("{stem}-{suffix}"), extension)
        };
        let path = directory.join(file_name);

        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                let Some(writer) = writer.take() else {
                    return Err(io::Error::other("attachment writer was already used"));
                };
                if let Err(error) = writer(&mut file) {
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                suffix = suffix.saturating_add(1);
            }
            Err(error) => return Err(error),
        }
    }
}

fn attachment_file_name(stem: &str, extension: Option<&str>) -> String {
    match extension {
        Some(extension) => format!("{stem}.{extension}"),
        None => stem.to_string(),
    }
}

fn normalized_attachment_extension(path: &Path) -> Result<Option<String>, String> {
    if let Some(extension) = normalized_image_extension(path) {
        return Ok(Some(extension.to_string()));
    }
    let Some(extension) = path.extension() else {
        return Ok(None);
    };
    let extension = extension.to_string_lossy();
    if extension.is_empty() {
        return Ok(None);
    }
    if extension.len() > 64 {
        return Err(format!(
            "File extension is too long to attach safely: {}",
            path.display()
        ));
    }

    let mut sanitized = String::with_capacity(extension.len());
    let mut previous_was_separator = false;
    for character in extension.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_' | '+') {
            sanitized.push(character.to_ascii_lowercase());
            previous_was_separator = false;
        } else if !previous_was_separator {
            sanitized.push('-');
            previous_was_separator = true;
        }
    }
    if !extension.chars().any(char::is_alphanumeric) {
        return Err(format!(
            "File extension cannot be preserved safely: {}",
            path.display()
        ));
    }
    Ok(Some(sanitized))
}

fn normalized_image_extension(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?;
    match extension.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png.extension()),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg.extension()),
        "webp" => Some(ImageFormat::Webp.extension()),
        "gif" => Some(ImageFormat::Gif.extension()),
        "svg" => Some(ImageFormat::Svg.extension()),
        "bmp" => Some(ImageFormat::Bmp.extension()),
        "tif" | "tiff" => Some(ImageFormat::Tiff.extension()),
        "ico" => Some(ImageFormat::Ico.extension()),
        "pnm" | "pbm" | "pgm" | "ppm" => Some(ImageFormat::Pnm.extension()),
        _ => None,
    }
}

fn sanitize_file_stem(stem: &str) -> String {
    let mut sanitized = String::with_capacity(stem.len());
    let mut previous_was_separator = false;

    for character in stem.chars() {
        if character.is_alphanumeric() || matches!(character, '-' | '_') {
            sanitized.push(character);
            previous_was_separator = false;
        } else if !previous_was_separator {
            sanitized.push('-');
            previous_was_separator = true;
        }
    }

    sanitized.trim_matches('-').to_string()
}

fn markdown_attachment(attachment: &ImportedAttachment, note_id: u32) -> String {
    let path = format!("attachments/{note_id}/{}", attachment.file_name);
    if attachment.is_image {
        let alt = attachment
            .alt
            .replace('\\', "\\\\")
            .replace('[', "\\[")
            .replace(']', "\\]");
        format!("![{alt}](<{path}>)")
    } else {
        let label = attachment
            .file_name
            .replace('\\', "\\\\")
            .replace('[', "\\[")
            .replace(']', "\\]");
        format!("[{label}](<{path}>)")
    }
}

fn markdown_for_insertion(markdown: &str, text: &str, range: Range<usize>) -> String {
    let before = &text[..range.start];
    let after = &text[range.end..];
    let prefix = if before.is_empty() || before.ends_with("\n\n") {
        ""
    } else if before.ends_with('\n') {
        "\n"
    } else {
        "\n\n"
    };
    let suffix = if after.is_empty() || after.starts_with("\n\n") {
        ""
    } else if after.starts_with('\n') {
        "\n"
    } else {
        "\n\n"
    };

    format!("{prefix}{markdown}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::{
        AttachmentImport, ImportedAttachment, import_attachments, markdown_attachment,
        markdown_for_insertion, normalized_attachment_extension, normalized_image_extension,
        resolve_local_attachment_path, resolve_local_image_path, sanitize_file_stem,
        write_unique_attachment,
    };
    use std::{
        fs,
        io::Write as _,
        path::Path,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn recognizes_supported_image_extensions_case_insensitively() {
        assert_eq!(
            normalized_image_extension(Path::new("photo.JPEG")),
            Some("jpg")
        );
        assert_eq!(
            normalized_image_extension(Path::new("diagram.svg")),
            Some("svg")
        );
        assert_eq!(normalized_image_extension(Path::new("notes.txt")), None);
        assert_eq!(
            normalized_attachment_extension(Path::new("notes.PDF")),
            Ok(Some("pdf".to_string()))
        );
        assert_eq!(
            normalized_attachment_extension(Path::new("source.C++")),
            Ok(Some("c++".to_string()))
        );
        assert_eq!(
            normalized_attachment_extension(Path::new("README")),
            Ok(None)
        );
        assert!(
            normalized_attachment_extension(Path::new("source.???"))
                .is_err_and(|error| error.contains("extension"))
        );
        let long_extension = format!("source.{}", "x".repeat(65));
        assert!(
            normalized_attachment_extension(Path::new(&long_extension))
                .is_err_and(|error| error.contains("too long"))
        );
    }

    #[test]
    fn sanitizes_attachment_file_names() {
        assert_eq!(
            sanitize_file_stem("A screenshot (final)"),
            "A-screenshot-final"
        );
        assert_eq!(sanitize_file_stem("  board   view  "), "board-view");
    }

    #[test]
    fn creates_archive_rewritable_markdown_for_attachments()
    -> Result<(), Box<dyn std::error::Error>> {
        let image = ImportedAttachment {
            alt: "Board [today]".to_string(),
            file_name: "board.png".to_string(),
            is_image: true,
        };

        assert_eq!(
            markdown_attachment(&image, 20),
            r"![Board \[today\]](<attachments/20/board.png>)"
        );

        let data_dir = tempfile::tempdir()?;
        let resolved = resolve_local_attachment_path("attachments/20/board.pdf", data_dir.path())
            .ok_or("local attachment should resolve")?;
        assert_eq!(resolved, data_dir.path().join("attachments/20/board.pdf"));
        assert!(document_export::file_url(&resolved)?.starts_with("file://"));
        assert_eq!(
            resolve_local_attachment_path("attachments/../outside.pdf", data_dir.path()),
            None
        );
        Ok(())
    }

    #[test]
    fn imports_non_image_files_and_creates_markdown_links() -> Result<(), Box<dyn std::error::Error>>
    {
        let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let root = std::env::temp_dir().join(format!(
            "castle-attachment-test-{}-{unique}",
            std::process::id()
        ));
        let source_dir = root.join("source");
        let attachment_dir = root.join("attachments");
        fs::create_dir_all(&source_dir)?;
        let source = source_dir.join("Design [final].PDF");
        fs::write(&source, b"portable design file")?;

        let results = import_attachments(vec![AttachmentImport::File(source)], &attachment_dir);
        let attachment = results.into_iter().next().ok_or("no attachment result")??;

        assert!(!attachment.is_image);
        assert_eq!(attachment.file_name, "Design-final.pdf");
        assert_eq!(
            fs::read(attachment_dir.join(&attachment.file_name))?,
            b"portable design file"
        );
        assert_eq!(
            markdown_attachment(&attachment, 20),
            "[Design-final.pdf](<attachments/20/Design-final.pdf>)"
        );

        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn separates_inserted_images_from_surrounding_markdown() {
        assert_eq!(
            markdown_for_insertion("![Image](<image.png>)", "beforeafter", 6..6),
            "\n\n![Image](<image.png>)\n\n"
        );
        assert_eq!(
            markdown_for_insertion("![Image](<image.png>)", "before\n\nafter", 8..8),
            "![Image](<image.png>)\n\n"
        );
    }

    #[test]
    fn keeps_existing_attachments_when_names_collide() -> Result<(), Box<dyn std::error::Error>> {
        let unique = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let directory = std::env::temp_dir().join(format!(
            "castle-attachment-test-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&directory)?;

        let first = write_unique_attachment(&directory, "image", Some("png"), |file| {
            file.write_all(b"first")
        })?;
        let second = write_unique_attachment(&directory, "image", Some("png"), |file| {
            file.write_all(b"second")
        })?;

        assert_eq!(first.file_name(), Some(std::ffi::OsStr::new("image.png")));
        assert_eq!(
            second.file_name(),
            Some(std::ffi::OsStr::new("image-2.png"))
        );
        assert_eq!(fs::read(first)?, b"first");
        assert_eq!(fs::read(second)?, b"second");

        fs::remove_dir_all(directory)?;
        Ok(())
    }

    #[test]
    fn resolves_castle_and_document_relative_image_paths() {
        let data_dir = std::env::temp_dir().join("castle-data");
        let document_dir = data_dir.join("notes");

        assert_eq!(
            resolve_local_image_path("attachments/20/image.png", &data_dir, Some(&document_dir)),
            Some(data_dir.join("attachments/20/image.png"))
        );
        assert_eq!(
            resolve_local_image_path("images/diagram.png", &data_dir, Some(&document_dir)),
            Some(document_dir.join("images/diagram.png"))
        );
        assert_eq!(
            resolve_local_image_path("../private.png", &data_dir, Some(&document_dir)),
            None
        );
    }
}
