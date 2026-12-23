use super::*;
use ::workspace::DocumentExportAction as ExportAction;
use document_export::{ExportDocument, NoteDocument, NoteFormat};
use gpui_kit::component::notification::Notification;
use runtime::AppRuntime;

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
}

impl AppShell {
    pub(super) fn start_document_export(
        &mut self,
        target: ExportTarget,
        action: ExportAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = target.document(cx) else {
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
                let data_dir = cx.global::<AppRuntime>().data_dir_handle();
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
                            let html = document_export::render_html(&document);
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
    path: &std::path::Path,
    action: ExportAction,
    document: &ExportDocument,
    managed_note_attachment_dir: Option<&std::path::Path>,
) -> anyhow::Result<()> {
    match action {
        ExportAction::Html => {
            let html = document_export::render_html(document);
            document_export::write_html(path, &html)
        }
        ExportAction::Pdf => document_export::write_pdf(path, document),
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
