use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::{
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
    separator::Separator,
};
use settings::StatusLineItem;

use super::*;

const READING_WORDS_PER_MINUTE: usize = 200;
/// Below this editor width the text details give way to the file name and controls.
const COMPACT_STATUS_LINE_WIDTH: Rems = rems(48.);

impl DocumentEditorView {
    pub(crate) fn render_status_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let compact = self.view_width < COMPACT_STATUS_LINE_WIDTH.to_pixels(window.rem_size());
        let details = if compact {
            Vec::new()
        } else {
            self.status_line_details(cx)
        };
        let has_details = !details.is_empty();
        let kind = self.kind;
        let zen = self.zen.enabled;

        h_flex()
            .id("document-status-bar")
            .debug_selector(|| "document-status-bar".to_string())
            .w_full()
            .h_8()
            .flex_shrink_0()
            .items_center()
            .justify_between()
            .gap_4()
            .pl_3()
            .pr_2()
            .border_t_1()
            .border_color(cx.theme().status_bar_border)
            .bg(cx.theme().tokens.status_bar)
            .text_color(cx.theme().muted_foreground)
            .text_xs()
            .child(self.render_status_line_document(cx))
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .flex_shrink_0()
                    .children(has_details.then(|| {
                        h_flex()
                            .id("document-status-details")
                            .items_center()
                            .gap_3()
                            .children(details)
                    }))
                    .children(has_details.then(status_line_separator))
                    .children(self.render_status_line_controls(cx))
                    .child(
                        Button::new("customize-status-line")
                            .icon(IconName::Settings2)
                            .ghost()
                            .xsmall()
                            .tooltip("Customize status line")
                            .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, cx| {
                                status_line_menu(menu, kind, zen, cx)
                            }),
                    ),
            )
            .context_menu(move |menu, _, cx| status_line_menu(menu, kind, zen, cx))
    }

    fn render_status_line_document(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let show_location = AppSettings::status_line_item_visible(StatusLineItem::FileLocation, cx);
        let show_save_state = save_state_needs_attention(&self.persistence.save_state)
            || AppSettings::status_line_item_visible(StatusLineItem::SaveState, cx);

        h_flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap_3()
            .children(
                (self.vim_is_enabled() && self.mode.shows_source())
                    .then(|| self.render_vim_mode_indicator(cx)),
            )
            .children(show_location.then(|| self.render_file_location(cx)))
            .children(self.is_externally_tracked().then(|| {
                Button::new("manage-note-in-castle")
                    .debug_selector(|| "manage-note-in-castle".to_string())
                    .label("Manage in Castle")
                    .outline()
                    .xsmall()
                    .disabled(!self.can_manage_in_castle())
                    .tooltip("Copy into Castle storage and stop tracking the external file")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.manage_in_castle(cx);
                    }))
            }))
            .children(show_save_state.then(|| self.render_save_state(cx)))
    }

    fn render_file_location(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let path = status_path(self.persistence.current_path.as_deref(), self.kind);
        let tooltip = SharedString::from(path.tooltip);

        h_flex()
            .id("document-file-location")
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .gap_1()
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .children(path.directory.map(|directory| {
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .child(div().max_w(rems(10.)).truncate().child(directory))
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .xsmall()
                            .text_color(cx.theme().muted_foreground.opacity(0.6)),
                    )
            }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(cx.theme().foreground)
                    .child(path.file_name),
            )
    }

    fn status_line_details(&self, cx: &App) -> Vec<SharedString> {
        let stats = self.analysis.stats;
        [
            StatusLineItem::CursorPosition,
            StatusLineItem::Lines,
            StatusLineItem::Words,
            StatusLineItem::Characters,
            StatusLineItem::ReadingTime,
            StatusLineItem::DocumentType,
        ]
        .into_iter()
        .filter(|item| AppSettings::status_line_item_visible(*item, cx))
        .filter_map(|item| match item {
            StatusLineItem::CursorPosition => self.mode.shows_source().then(|| {
                let position = self.editor.read(cx).cursor_position();
                format!("Ln {}, Col {}", position.line + 1, position.character + 1).into()
            }),
            StatusLineItem::Lines => Some(count_label(stats.lines, "line")),
            StatusLineItem::Words => Some(count_label(stats.words, "word")),
            StatusLineItem::Characters => Some(count_label(stats.characters, "char")),
            StatusLineItem::ReadingTime => Some(reading_time_label(stats.words)),
            StatusLineItem::DocumentType => Some(self.kind.label().into()),
            _ => None,
        })
        .collect()
    }

    /// The control groups, each followed by a separator.
    fn render_status_line_controls(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let visible = |item| AppSettings::status_line_item_visible(item, cx);
        let show_view_mode =
            self.kind == DocumentKind::Markdown && visible(StatusLineItem::ViewMode);
        let show_export = visible(StatusLineItem::Export);
        let show_writing_tools = visible(StatusLineItem::WritingTools);
        let show_outline = self.kind.supports_outline() && visible(StatusLineItem::Outline);
        let show_zen_mode = visible(StatusLineItem::ZenMode);

        let mut controls = Vec::new();
        if show_view_mode {
            controls.push(self.render_mode_switcher(cx).into_any_element());
        }
        if show_export {
            controls.push(self.render_export_menu(cx).into_any_element());
        }
        if show_view_mode || show_export {
            controls.push(status_line_separator().into_any_element());
        }
        if show_writing_tools || show_outline || show_zen_mode {
            controls.push(
                h_flex()
                    .items_center()
                    .gap_1()
                    .children(show_writing_tools.then(|| self.render_focus_mode_toggle()))
                    .children(show_writing_tools.then(|| self.render_typewriter_toggle()))
                    .children(show_outline.then(|| self.render_outline_toggle(cx)))
                    .children(show_zen_mode.then(|| self.render_zen_mode_toggle()))
                    .into_any_element(),
            );
            controls.push(status_line_separator().into_any_element());
        }
        controls
    }

    fn render_focus_mode_toggle(&self) -> Button {
        Button::new("toggle-focus-mode")
            .icon(AssetIconName::Focus)
            .ghost()
            .xsmall()
            .selected(self.writing.focus_mode)
            .tooltip(format!("Focus mode ({})", writing_shortcut("M")))
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(ToggleFocusMode), cx);
            })
    }

    fn render_typewriter_toggle(&self) -> Button {
        Button::new("toggle-typewriter-scrolling")
            .icon(AssetIconName::AlignVerticalJustifyCenter)
            .ghost()
            .xsmall()
            .selected(self.writing.typewriter_scrolling)
            .tooltip(format!("Typewriter scrolling ({})", writing_shortcut("W")))
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(ToggleTypewriterScrolling), cx);
            })
    }

    fn render_outline_toggle(&self, cx: &mut Context<Self>) -> Button {
        Button::new("toggle-document-outline")
            .icon(AssetIconName::TableOfContents)
            .ghost()
            .xsmall()
            .selected(self.zen.outline_wanted(self.analysis.outline_visible))
            .tooltip("Toggle outline (Ctrl+Shift+O)")
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_outline(window, cx);
            }))
    }

    fn render_zen_mode_toggle(&self) -> Button {
        Button::new("toggle-zen-mode")
            .icon(IconName::Maximize)
            .ghost()
            .xsmall()
            .selected(self.zen.enabled)
            .tooltip(format!("Zen mode ({})", zen_shortcut_label()))
            .on_click(|_, window, cx| {
                window.dispatch_action(Box::new(ToggleZenMode), cx);
            })
    }

    pub(super) fn render_mode_switcher(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mode = self.mode;

        h_flex()
            .id("document-mode-switcher")
            .items_center()
            .gap_0p5()
            .rounded(cx.theme().radius)
            .bg(cx.theme().muted.opacity(0.5))
            .child(
                Button::new("mode-source")
                    .icon(AssetIconName::PenLine)
                    .ghost()
                    .xsmall()
                    .selected(mode == EditorMode::Source)
                    .tooltip("Write")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_mode(EditorMode::Source, window, cx);
                    })),
            )
            .child(
                Button::new("mode-split")
                    .icon(AssetIconName::Columns2)
                    .ghost()
                    .xsmall()
                    .selected(mode == EditorMode::Split)
                    .tooltip("Side by side")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_mode(EditorMode::Split, window, cx);
                    })),
            )
            .child(
                Button::new("mode-preview")
                    .icon(IconName::Eye)
                    .ghost()
                    .xsmall()
                    .selected(mode == EditorMode::Preview)
                    .tooltip("Read")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.set_mode(EditorMode::Preview, window, cx);
                    })),
            )
    }

    fn render_save_state(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (icon, color, label) = save_state_status(&self.persistence.save_state, cx);
        let label_color = if self.persistence.save_state == SaveState::Saved {
            cx.theme().muted_foreground
        } else {
            color
        };

        h_flex()
            .id("document-save-state")
            .debug_selector(|| "document-save-state".to_string())
            .items_center()
            .gap_1()
            .flex_shrink_0()
            .text_color(label_color)
            .child(Icon::new(icon).xsmall().text_color(color))
            .child(label)
    }
}

fn status_line_menu(
    menu: PopupMenu,
    kind: DocumentKind,
    zen: bool,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let menu = StatusLineItem::ALL
        .into_iter()
        .filter(|item| match item {
            StatusLineItem::ViewMode => kind == DocumentKind::Markdown,
            StatusLineItem::Outline => kind.supports_outline(),
            _ => true,
        })
        .fold(menu.label("Show in Status Line"), |menu, item| {
            let visible = AppSettings::status_line_item_visible(item, cx);
            menu.item(PopupMenuItem::new(item.label()).checked(visible).on_click(
                move |_, _, cx| {
                    AppSettings::set_status_line_item_visible(item, !visible, cx);
                },
            ))
        })
        .separator()
        .item(
            PopupMenuItem::new("Reset to Defaults")
                .on_click(|_, _, cx| AppSettings::reset_status_line_items(cx)),
        );

    // Zen mode has its own status bar toggle in the zen toolbar.
    if zen {
        return menu;
    }
    menu.item(
        PopupMenuItem::new("Hide Status Line")
            .on_click(|_, _, cx| AppSettings::set_editor_status_line_visible(false, cx)),
    )
}

fn status_line_separator() -> impl IntoElement {
    Separator::vertical().h_4()
}

fn save_state_needs_attention(state: &SaveState) -> bool {
    matches!(
        state,
        SaveState::Conflict | SaveState::Missing | SaveState::Error(_)
    )
}

fn count_label(count: usize, unit: &str) -> SharedString {
    let suffix = if count == 1 { "" } else { "s" };
    format!("{} {unit}{suffix}", grouped_digits(count)).into()
}

fn reading_time_label(words: usize) -> SharedString {
    let minutes = words.div_ceil(READING_WORDS_PER_MINUTE).max(1);
    format!("{} min read", grouped_digits(minutes)).into()
}

fn grouped_digits(value: usize) -> String {
    let digits = value.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

fn writing_shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("Cmd+Option+{key}")
    } else {
        format!("Ctrl+Alt+{key}")
    }
}

fn zen_shortcut_label() -> String {
    if cfg!(target_os = "macos") {
        "Cmd+Alt+Z".to_string()
    } else {
        "Ctrl+Alt+Z".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::{SaveState, count_label, reading_time_label, save_state_needs_attention};

    #[test]
    fn counts_are_grouped_and_pluralized() {
        assert_eq!(count_label(0, "word").as_ref(), "0 words");
        assert_eq!(count_label(1, "word").as_ref(), "1 word");
        assert_eq!(count_label(999, "char").as_ref(), "999 chars");
        assert_eq!(count_label(3_837, "char").as_ref(), "3,837 chars");
        assert_eq!(count_label(1_234_567, "line").as_ref(), "1,234,567 lines");
    }

    #[test]
    fn reading_time_rounds_up_from_one_minute() {
        assert_eq!(reading_time_label(0).as_ref(), "1 min read");
        assert_eq!(reading_time_label(200).as_ref(), "1 min read");
        assert_eq!(reading_time_label(201).as_ref(), "2 min read");
    }

    #[test]
    fn only_save_problems_override_a_hidden_save_state() {
        assert!(!save_state_needs_attention(&SaveState::Saved));
        assert!(!save_state_needs_attention(&SaveState::Dirty));
        assert!(!save_state_needs_attention(&SaveState::Saving));
        assert!(save_state_needs_attention(&SaveState::Conflict));
        assert!(save_state_needs_attention(&SaveState::Missing));
        assert!(save_state_needs_attention(&SaveState::Error("disk".into())));
    }
}
