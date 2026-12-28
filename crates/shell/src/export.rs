use super::*;
use ::workspace::DocumentExportAction as ExportAction;
use document_editor::EmbeddedBoardViews;
use document_export::{
    EmbeddedBoard, ExportDocument, ExportResources, ExportSource, NoteDocument, NoteFormat,
};
use gpui_kit::component::notification::Notification;
use runtime::AppRuntime;
use std::{
    cell::OnceCell,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(crate) enum ExportTarget {
    Note {
        note_id: u32,
        title: String,
        view: Entity<DocumentEditorView>,
    },
    Board {
        title: String,
        view: Entity<BoardView>,
    },
}

impl ExportTarget {
    fn document(&self, cx: &App) -> Option<ExportDocument> {
        match self {
            Self::Note { title, view, .. } => {
                let view = view.read(cx);
                let body = view.loaded_content(cx)?;
                let format = if view.kind() == DocumentKind::Markdown {
                    NoteFormat::Markdown
                } else {
                    NoteFormat::PlainText
                };
                Some(ExportDocument::Note(NoteDocument {
                    title: title.clone(),
                    body,
                    format,
                }))
            }
            Self::Board { title, view } => view
                .read(cx)
                .export_snapshot(title)
                .map(ExportDocument::Board),
        }
    }

    /// The directory of a note backed by a file, which its relative images start from.
    fn document_dir(&self, cx: &App) -> Option<PathBuf> {
        match self {
            Self::Note { view, .. } => view
                .read(cx)
                .file_path()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
            Self::Board { .. } => None,
        }
    }

    /// `None` while a board embedded in the note is still loading.
    fn source(&self, data_dir: Arc<PathBuf>, cx: &App) -> Option<WorkspaceExportSource> {
        Some(WorkspaceExportSource {
            data_dir,
            document_dir: self.document_dir(cx),
            links: match self {
                Self::Note { view, .. } => view.read(cx).wikilink_resolver(),
                Self::Board { view, .. } => view.read(cx).wikilink_resolver(),
            },
            board_views: match self {
                Self::Note { view, .. } => view.read(cx).embedded_board_views(cx)?,
                Self::Board { .. } => EmbeddedBoardViews::default(),
            },
            diagrams: OnceCell::new(),
        })
    }
}

/// Resolves what a document refers to as Castle shows it in read mode.
struct WorkspaceExportSource {
    data_dir: Arc<PathBuf>,
    document_dir: Option<PathBuf>,
    links: ::workspace::WikiLinkResolver,
    board_views: EmbeddedBoardViews,
    diagrams: OnceCell<document_editor::PrintDiagrams>,
}

impl ExportSource for WorkspaceExportSource {
    fn image_path(&self, source: &str) -> Option<PathBuf> {
        document_editor::resolve_local_image_path(
            source,
            &self.data_dir,
            self.document_dir.as_deref(),
        )
    }

    fn diagram_svg(&self, source: &str) -> Option<String> {
        self.diagrams
            .get_or_init(document_editor::PrintDiagrams::default)
            .svg(source)
            .ok()
    }

    fn reference_label(&self, reference: &str) -> Option<String> {
        Some(self.links.label(reference))
    }

    fn embedded_board(&self, reference: &str) -> Option<EmbeddedBoard> {
        self.board_views
            .get(reference)
            .map(::board::export_embedded_view)
    }
}

impl AppShell {
    pub(super) fn start_document_export(
        &mut self,
        target: ExportTarget,
        action: ExportAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let data_dir = cx.global::<AppRuntime>().data_dir_handle();
        let Some((document, source)) = target.document(cx).zip(target.source(data_dir.clone(), cx))
        else {
            window.push_notification(
                Notification::warning("Wait for the note or board view to finish loading."),
                cx,
            );
            return;
        };

        match action {
            ExportAction::Html
            | ExportAction::Pdf
            | ExportAction::Markdown
            | ExportAction::Csv
            | ExportAction::Json => {
                let Some((extension, format_name)) = action.file_details() else {
                    return;
                };
                let suggested_name =
                    document_export::suggested_filename(document.title(), extension);
                let managed_note_attachment_dir = match &target {
                    ExportTarget::Note { note_id, .. } => Some(
                        data_dir
                            .as_path()
                            .join("attachments")
                            .join(note_id.to_string()),
                    ),
                    ExportTarget::Board { .. } => None,
                };
                let receiver = cx.prompt_for_new_path(data_dir.as_path(), Some(&suggested_name));
                cx.spawn_in(window, async move |this, window| {
                    let Some(destination) = receiver.await.ok().and_then(Result::ok).flatten()
                    else {
                        return;
                    };
                    let destination = document_export::with_extension(destination, extension);
                    let display_path = destination.display().to_string();
                    let result = window
                        .background_executor()
                        .spawn(async move {
                            write_document_export(
                                &destination,
                                action,
                                &document,
                                &source,
                                managed_note_attachment_dir.as_deref(),
                            )
                        })
                        .await;
                    this.update_in(window, |_, window, cx| {
                        let notification = match result {
                            Ok(()) => Notification::success(format!(
                                "Exported {format_name} to {display_path}."
                            )),
                            Err(error) => Notification::error(format!(
                                "Could not export {format_name}: {error}"
                            )),
                        };
                        window.push_notification(notification, cx);
                    })
                    .ok();
                })
                .detach();
            }
            ExportAction::Print => {
                cx.spawn_in(window, async move |this, window| {
                    let result = window
                        .background_executor()
                        .spawn(async move {
                            let resources = ExportResources::load(&document, &source);
                            let html = document_export::render_html(&document, &resources);
                            let path = document_export::write_print_page(&html)?;
                            document_export::file_url(&path)
                        })
                        .await;
                    this.update_in(window, |_, window, cx| match result {
                        Ok(url) => {
                            cx.open_url(&url);
                            window
                                .push_notification(Notification::info("Print dialog opened."), cx);
                        }
                        Err(error) => window.push_notification(
                            Notification::error(format!(
                                "Could not prepare the print document: {error}"
                            )),
                            cx,
                        ),
                    })
                    .ok();
                })
                .detach();
            }
        }
    }
}

fn write_document_export(
    path: &Path,
    action: ExportAction,
    document: &ExportDocument,
    source: &WorkspaceExportSource,
    managed_note_attachment_dir: Option<&Path>,
) -> anyhow::Result<()> {
    match action {
        ExportAction::Html => {
            let resources = ExportResources::load(document, source);
            let html = document_export::render_html(document, &resources);
            document_export::write_html(path, &html)
        }
        ExportAction::Pdf => {
            let resources = ExportResources::load(document, source);
            document_export::write_pdf(path, document, &resources)
        }
        ExportAction::Markdown => match document {
            ExportDocument::Note(note) => match managed_note_attachment_dir {
                Some(attachment_dir) => {
                    document_export::write_markdown_bundle(path, note, attachment_dir)
                }
                None => document_export::write_markdown(path, note),
            },
            ExportDocument::Board(_) => Err(anyhow::anyhow!("Markdown export requires a note")),
        },
        ExportAction::Csv => match document {
            ExportDocument::Board(board) => document_export::write_board_csv(path, board),
            ExportDocument::Note(_) => Err(anyhow::anyhow!("CSV export requires a board")),
        },
        ExportAction::Json => match document {
            ExportDocument::Board(board) => document_export::write_board_json(path, board),
            ExportDocument::Note(_) => Err(anyhow::anyhow!("JSON export requires a board")),
        },
        ExportAction::Print => Err(anyhow::anyhow!("Print does not produce an export file")),
    }
}
