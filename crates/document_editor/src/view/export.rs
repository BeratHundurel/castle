use super::*;

impl DocumentEditorView {
    pub(super) fn render_mode_export_controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .id("document-export-controls")
            .items_center()
            .gap_2()
            .flex_shrink_0()
            .children((self.kind == DocumentKind::Markdown).then(|| self.render_mode_switcher(cx)))
            .child(self.render_export_menu(cx))
    }

    pub(super) fn render_export_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        workspace::document_export_menu(
            "document-export",
            workspace::DocumentExportKind::Note {
                markdown: self.kind == DocumentKind::Markdown,
            },
            gpui_kit::component::Size::XSmall,
            move |action, _, cx| {
                if let Some(view) = view.upgrade() {
                    view.update(cx, |_, cx| {
                        cx.emit(super::super::DocumentEditorEvent::Export(action));
                    });
                }
            },
        )
    }
}
