use super::*;
use document_export::{ExportDocument, NoteDocument, NoteFormat};
use gpui_kit::AnyElement;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
    notification::Notification,
};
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

#[derive(Clone, Copy)]
enum ExportAction {
    Html,
    Pdf,
    Markdown,
    Csv,
    Json,
    Print,
}

impl ExportAction {
    fn file_details(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Html => Some(("html", "HTML")),
            Self::Pdf => Some(("pdf", "PDF")),
            Self::Markdown => Some(("md", "Markdown")),
            Self::Csv => Some(("csv", "CSV")),
            Self::Json => Some(("json", "JSON")),
            Self::Print => None,
        }
    }
}

impl ExportTarget {
    fn supports_markdown_export(&self, cx: &App) -> bool {
        matches!(self, Self::Note { view, .. } if view.read(cx).kind() == DocumentKind::Markdown)
    }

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
    fn active_export_target(&self, cx: &App) -> Option<ExportTarget> {
        let tab = self.tabs.open_tabs.get(self.tabs.active_tab_index)?;
        match &tab.kind {
            OpenTabKind::Note { note_id, view, .. } => Some(ExportTarget::Note {
                note_id: *note_id,
                title: tab.title.to_string(),
                view: view.clone(),
            }),
            OpenTabKind::Board {
                view, navigation, ..
            } if navigation.read(cx).is_board(cx) => Some(ExportTarget::Board {
                title: tab.title.to_string(),
                view: view.clone(),
            }),
            _ => None,
        }
    }

    pub(super) fn render_document_export_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(target) = self.active_export_target(cx) else {
            return div().into_any_element();
        };
        let shell = cx.entity().downgrade();
        let html_shell = shell.clone();
        let pdf_shell = shell.clone();
        let markdown_shell = shell.clone();
        let csv_shell = shell.clone();
        let json_shell = shell.clone();
        let print_shell = shell;
        let html_target = target.clone();
        let pdf_target = target.clone();
        let markdown_target = target.clone();
        let csv_target = target.clone();
        let json_target = target.clone();
        let markdown_export = target.supports_markdown_export(cx);
        let board_export = matches!(&target, ExportTarget::Board { .. });

        Button::new("title-document-export")
            .label("Export")
            .ghost()
            .xsmall()
            .dropdown_caret(true)
            .tooltip(
                "Export or print this note or board view. Markdown exports bundle note attachments. Board CSV and JSON use active filters and visible properties and list attachment filenames. Export a workspace archive to include attachment files.",
            )
            .dropdown_menu(move |menu, _, _| {
                let html_shell = html_shell.clone();
                let pdf_shell = pdf_shell.clone();
                let markdown_shell = markdown_shell.clone();
                let csv_shell = csv_shell.clone();
                let json_shell = json_shell.clone();
                let print_shell = print_shell.clone();
                let html_target = html_target.clone();
                let pdf_target = pdf_target.clone();
                let markdown_target = markdown_target.clone();
                let csv_target = csv_target.clone();
                let json_target = json_target.clone();
                let print_target = target.clone();
                let menu = menu
                    .item(
                        PopupMenuItem::new("Export as HTML…").on_click(move |_, window, cx| {
                            if let Some(shell) = html_shell.upgrade() {
                                shell.update(cx, |this, cx| {
                                    this.start_document_export(
                                        html_target.clone(),
                                        ExportAction::Html,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }),
                    )
                    .item(
                        PopupMenuItem::new("Save as PDF…").on_click(move |_, window, cx| {
                            if let Some(shell) = pdf_shell.upgrade() {
                                shell.update(cx, |this, cx| {
                                    this.start_document_export(
                                        pdf_target.clone(),
                                        ExportAction::Pdf,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        }),
                    );
                let menu = if markdown_export {
                    menu.item(PopupMenuItem::new("Export as Markdown…").on_click(
                        move |_, window, cx| {
                            if let Some(shell) = markdown_shell.upgrade() {
                                shell.update(cx, |this, cx| {
                                    this.start_document_export(
                                        markdown_target.clone(),
                                        ExportAction::Markdown,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        },
                    ))
                } else {
                    menu
                };
                let menu = if board_export {
                    menu.item(PopupMenuItem::new("Export board as CSV…").on_click(
                        move |_, window, cx| {
                            if let Some(shell) = csv_shell.upgrade() {
                                shell.update(cx, |this, cx| {
                                    this.start_document_export(
                                        csv_target.clone(),
                                        ExportAction::Csv,
                                        window,
                                        cx,
                                    );
                                });
                            }
                        },
                    ))
                    .item(
                        PopupMenuItem::new("Export board as JSON…").on_click(
                            move |_, window, cx| {
                                if let Some(shell) = json_shell.upgrade() {
                                    shell.update(cx, |this, cx| {
                                        this.start_document_export(
                                            json_target.clone(),
                                            ExportAction::Json,
                                            window,
                                            cx,
                                        );
                                    });
                                }
                            },
                        ),
                    )
                } else {
                    menu
                };
                menu.item(PopupMenuItem::new("Print…").on_click(move |_, window, cx| {
                    if let Some(shell) = print_shell.upgrade() {
                        shell.update(cx, |this, cx| {
                            this.start_document_export(
                                print_target.clone(),
                                ExportAction::Print,
                                window,
                                cx,
                            );
                        });
                    }
                }))
            })
            .into_any_element()
    }

    fn start_document_export(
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
