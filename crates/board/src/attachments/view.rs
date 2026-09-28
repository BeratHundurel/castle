use super::*;
use std::path::Path;

impl BoardView {
    pub(crate) fn render_entry_attachments(
        &self,
        selected_entry: Option<(&str, &BoardCardState)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let attachments = selected_entry
            .map(|(_, entry)| entry.attachments.clone())
            .unwrap_or_default();
        let can_attach = selected_entry
            .map(|(_, entry)| entry.id <= i32::MAX as u32)
            .unwrap_or(false);
        v_flex()
            .gap_3()
            .pt_3()
            .border_t_1()
            .border_color(cx.theme().border.opacity(0.48))
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(cx.theme().muted_foreground)
                            .child(Icon::new(IconName::Folder).xsmall())
                            .child(format!("Attachments · {}", attachments.len())),
                    )
                    .child(
                        Button::new("add-card-attachments")
                            .icon(IconName::Plus)
                            .label("Attach")
                            .ghost()
                            .small()
                            .disabled(!can_attach)
                            .tooltip(if can_attach {
                                "Choose one or more files"
                            } else {
                                "Wait for this new card to finish saving"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_attachments(window, cx);
                            })),
                    ),
            )
            .when_else(
                attachments.is_empty(),
                |this| {
                    this.child(
                        div()
                            .min_h(px(52.))
                            .flex()
                            .items_center()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child("Add files or visual references to this card."),
                    )
                },
                |this| {
                    this.child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_start()
                            .gap_3()
                            .flex_wrap()
                            .children(attachments.into_iter().map(|attachment| {
                                let attachment_id = attachment.id;
                                let preview_path = self
                                    .entry_editing
                                    .attachment_preview_paths
                                    .get(&attachment_id)
                                    .cloned();
                                let is_image =
                                    is_previewable_image(Path::new(attachment.file_name.as_ref()));
                                let preview_is_pending = is_image && preview_path.is_none();
                                let preview_background = cx.theme().muted.opacity(0.18);
                                let preview_foreground = cx.theme().muted_foreground;
                                v_flex()
                                    .w(px(252.))
                                    .overflow_hidden()
                                    .rounded(cx.theme().radius)
                                    .border_1()
                                    .border_color(cx.theme().border.opacity(0.6))
                                    .bg(cx.theme().background)
                                    .child(
                                        div()
                                            .relative()
                                            .w_full()
                                            .h(px(150.))
                                            .overflow_hidden()
                                            .bg(preview_background)
                                            .when(is_image, |this| {
                                                this.when_some(preview_path, |this, path| {
                                                    this.child(
                                                        img(path)
                                                            .id((
                                                                "card-attachment-preview",
                                                                attachment_id as usize,
                                                            ))
                                                            .size_full()
                                                            .object_fit(ObjectFit::Cover)
                                                            .with_loading(move || {
                                                                attachment_preview_loading(
                                                                    preview_foreground,
                                                                )
                                                            })
                                                            .with_fallback(move || {
                                                                attachment_preview_unavailable(
                                                                    preview_foreground,
                                                                )
                                                            }),
                                                    )
                                                })
                                                .when(preview_is_pending, |this| {
                                                    this.child(attachment_preview_loading(
                                                        preview_foreground,
                                                    ))
                                                })
                                            })
                                            .when(!is_image, |this| {
                                                this.child(
                                                    v_flex()
                                                        .size_full()
                                                        .items_center()
                                                        .justify_center()
                                                        .gap_2()
                                                        .text_xs()
                                                        .text_color(preview_foreground)
                                                        .child(Icon::new(IconName::File))
                                                        .child("File attachment"),
                                                )
                                            })
                                            .child(
                                                Button::new((
                                                    "delete-card-attachment",
                                                    attachment_id as usize,
                                                ))
                                                .icon(IconName::Delete)
                                                .ghost()
                                                .xsmall()
                                                .absolute()
                                                .top_2()
                                                .right_2()
                                                .bg(cx.theme().popover.opacity(0.9))
                                                .tooltip("Remove attachment")
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.delete_attachment(
                                                            attachment_id,
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                )),
                                            ),
                                    )
                                    .child(
                                        Button::new((
                                            "open-card-attachment",
                                            attachment_id as usize,
                                        ))
                                        .icon(IconName::File)
                                        .label(attachment.file_name.clone())
                                        .ghost()
                                        .small()
                                        .tooltip("Open attachment")
                                        .on_click(
                                            cx.listener(move |this, _, window, cx| {
                                                this.open_attachment(attachment_id, window, cx);
                                            }),
                                        ),
                                    )
                            })),
                    )
                },
            )
    }
}

fn attachment_preview_loading(color: Hsla) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .text_xs()
        .text_color(color)
        .child(Spinner::new().small().color(color))
        .child("Loading preview")
        .into_any_element()
}

fn attachment_preview_unavailable(color: Hsla) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .text_xs()
        .text_color(color)
        .child(Icon::new(IconName::TriangleAlert).small())
        .child("Preview unavailable")
        .into_any_element()
}
