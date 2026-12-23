use std::rc::Rc;

use gpui_kit::component::{
    Sizable as _, Size,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use gpui_kit::{App, ElementId, IntoElement, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocumentExportAction {
    Html,
    Pdf,
    Markdown,
    Csv,
    Json,
    Print,
}

impl DocumentExportAction {
    pub fn file_details(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Html => Some(("html", "HTML")),
            Self::Pdf => Some(("pdf", "PDF")),
            Self::Markdown => Some(("md", "Markdown")),
            Self::Csv => Some(("csv", "CSV")),
            Self::Json => Some(("json", "JSON")),
            Self::Print => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Html => "Export as HTML…",
            Self::Pdf => "Save as PDF…",
            Self::Markdown => "Export as Markdown…",
            Self::Csv => "Export board as CSV…",
            Self::Json => "Export board as JSON…",
            Self::Print => "Print…",
        }
    }
}

#[derive(Clone, Copy)]
pub enum DocumentExportKind {
    Note { markdown: bool },
    Board,
}

impl DocumentExportKind {
    fn actions(self) -> Vec<DocumentExportAction> {
        use DocumentExportAction::*;
        match self {
            Self::Note { markdown: true } => vec![Html, Pdf, Markdown, Print],
            Self::Note { markdown: false } => vec![Html, Pdf, Print],
            Self::Board => vec![Html, Pdf, Csv, Json, Print],
        }
    }
}

pub fn document_export_menu(
    id: impl Into<ElementId>,
    kind: DocumentExportKind,
    size: Size,
    on_export: impl Fn(DocumentExportAction, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_export = Rc::new(on_export);
    Button::new(id)
        .label("Export")
        .ghost()
        .with_size(size)
        .dropdown_caret(true)
        .tooltip(match kind {
            DocumentExportKind::Board => "Export or print this board",
            DocumentExportKind::Note { .. } => "Export or print this note",
        })
        .dropdown_menu(move |mut menu, _, _| {
            for action in kind.actions() {
                let on_export = on_export.clone();
                menu = menu.item(
                    PopupMenuItem::new(action.label())
                        .on_click(move |_, window, cx| on_export(action, window, cx)),
                );
            }
            menu
        })
}

#[cfg(test)]
mod tests {
    use super::{DocumentExportAction::*, *};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Context, Render, TestAppContext, div, prelude::*};

    struct Menus {
        selected: Option<(&'static str, DocumentExportAction)>,
    }

    impl Render for Menus {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let note = cx.entity().downgrade();
            let board = note.clone();
            div()
                .size_full()
                .child(document_export_menu(
                    "note-export",
                    DocumentExportKind::Note { markdown: true },
                    Size::XSmall,
                    move |action, _, cx| {
                        if let Some(view) = note.upgrade() {
                            view.update(cx, |view, _| view.selected = Some(("note", action)));
                        }
                    },
                ))
                .child(document_export_menu(
                    "board-export",
                    DocumentExportKind::Board,
                    Size::Small,
                    move |action, _, cx| {
                        if let Some(view) = board.upgrade() {
                            view.update(cx, |view, _| view.selected = Some(("board", action)));
                        }
                    },
                ))
        }
    }

    #[gpui_kit::test]
    fn menus_dispatch_to_their_origin(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let mut menus = None;
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|_| Menus { selected: None });
            menus = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let menus = menus.expect("menus view should be created");
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.click("note-export", cx);
            window
                .within("dropdown-menu:Name(\"note-export\")")
                .within("popup-menu")
                .click(2usize, cx);
            assert_eq!(menus.read(cx).selected, Some(("note", Markdown)));
            window.render_frame(cx);
            window.click("board-export", cx);
            window
                .within("dropdown-menu:Name(\"board-export\")")
                .within("popup-menu")
                .click(3usize, cx);
            assert_eq!(menus.read(cx).selected, Some(("board", Json)));
        })
        .expect("export menus should dispatch");
    }

    #[test]
    fn formats_match_each_document_kind() {
        assert_eq!(
            DocumentExportKind::Board.actions(),
            [Html, Pdf, Csv, Json, Print]
        );
        assert_eq!(
            DocumentExportKind::Note { markdown: true }.actions(),
            [Html, Pdf, Markdown, Print]
        );
        assert_eq!(
            DocumentExportKind::Note { markdown: false }.actions(),
            [Html, Pdf, Print]
        );
    }
}
