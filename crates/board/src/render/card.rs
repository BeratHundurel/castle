use super::super::state::BoardSelection;
use super::*;

fn accepts_entry_card_drop(value: &dyn std::any::Any) -> bool {
    value.is::<DragInfo>()
        || value
            .downcast_ref::<WorkspaceDragInfo>()
            .and_then(WorkspaceDragInfo::note_id)
            .is_some()
}

fn accepts_list_header_drop(value: &dyn std::any::Any) -> bool {
    value.is::<CardDragInfo>()
        || value
            .downcast_ref::<WorkspaceDragInfo>()
            .and_then(WorkspaceDragInfo::note_id)
            .is_some()
}

impl BoardView {
    pub(super) fn render_card(
        &self,
        card: &crate::model::BoardListState,
        board_id: u32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();

        let card_id = card.id;
        let card_drag_info =
            CardDragInfo::new(card_id, board_id, card.title.clone(), card.entries.len());

        let cards_are_filterable =
            self.filters.is_active() || self.properties.active_view_config.sort.is_some();

        let mut entries = Vec::new();
        let mut selected_index = None;
        let mut matching_entries = card
            .entries
            .iter()
            .filter(|entry| self.entry_matches_filters(entry))
            .collect::<Vec<_>>();

        if let Some(sort) = self.properties.active_view_config.sort.as_ref() {
            storage::board::projection::sort_entries_for_view(
                &mut matching_entries,
                sort,
                &self.properties.values,
                &self.properties.data.definitions,
            );
        }

        for entry in matching_entries {
            if self.selection
                == Some(BoardSelection::Entry {
                    list_id: card_id,
                    entry_id: entry.id,
                })
            {
                selected_index = Some(entries.len());
            }
            entries.push(
                self.render_entry_card(entry, board_id, card_id, !cards_are_filterable, cx)
                    .into_any_element(),
            );
        }

        let has_matching_cards = !entries.is_empty();
        let entries_scroll_handle = self.list_scroll_handle(card_id);

        v_flex()
            .id(card.id as usize)
            .w_80()
            .min_w_80()
            .h_auto()
            .max_h_3_4()
            .gap_2()
            .p_2()
            .bg(theme.secondary)
            .text_color(theme.secondary_foreground)
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.secondary)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    this.select_list(card_id, cx);
                }),
            )
            .when(
                self.selection == Some(BoardSelection::List(card_id)),
                |this| this.border_color(theme.ring),
            )
            .when(self.revealed_list_id == Some(card_id), |this| {
                this.border_2().border_color(theme.primary).shadow_md()
            })
            .when(!cards_are_filterable, |this| {
                this.drag_over::<DragInfo>(|this, _, _, cx| {
                    this.border_2()
                        .border_color(cx.theme().accent_foreground)
                        .bg(cx.theme().drop_target)
                        .shadow_md()
                })
                .on_drop(cx.listener(move |this, info: &DragInfo, _, cx| {
                    this.move_entry(info, card_id, cx);
                }))
            })
            .drag_over::<CardDragInfo>(|this, _, _, cx| {
                this.border_1()
                    .border_color(cx.theme().primary)
                    .bg(cx.theme().secondary_hover)
                    .shadow_lg()
            })
            .on_drop(cx.listener(move |this, info: &CardDragInfo, _, cx| {
                this.move_card(info, card_id, cx);
            }))
            .child(self.render_card_header(card, card_drag_info, cx))
            .child(list_entries_viewport(
                card_id,
                &entries_scroll_handle,
                selected_index,
                entries,
                cx,
            ))
            .when(cards_are_filterable && !has_matching_cards, |this| {
                this.child(
                    div()
                        .px_1()
                        .py_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("No matching cards"),
                )
            })
            .child(self.render_add_entry_button(card_id, cx))
    }

    pub(super) fn render_card_header(
        &self,
        card: &crate::model::BoardListState,
        card_drag_info: CardDragInfo,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let card_id = card.id;
        let workflow_role = card.workflow_role;
        let (workflow_icon, workflow_color) = match workflow_role {
            storage::board::ListWorkflowRole::Neutral => (IconName::Info, theme.muted_foreground),
            storage::board::ListWorkflowRole::Done => (IconName::CircleCheck, theme.success),
            storage::board::ListWorkflowRole::Cancelled => (IconName::CircleX, theme.danger),
        };

        h_flex()
            .id(format!("card-list-title-{}", card_id))
            .flex_shrink_0()
            .p_1()
            .justify_between()
            .font_weight(FontWeight::MEDIUM)
            .cursor_move()
            .hover(|this| this.text_color(theme.foreground))
            .can_drop(|value, _, _| accepts_list_header_drop(value))
            .drag_over::<WorkspaceDragInfo>(|this, _, _, cx| {
                this.rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().primary)
                    .bg(cx.theme().drop_target)
            })
            .on_drop(cx.listener(move |this, info: &WorkspaceDragInfo, _, cx| {
                if let Some(note_id) = info.note_id() {
                    this.link_note_to_item(
                        storage::workspace::links::WorkspaceItemRef {
                            kind: storage::workspace::links::WorkspaceItemKind::List,
                            id: i64::from(card_id),
                        },
                        note_id,
                        cx,
                    );
                }
            }))
            .on_drag(card_drag_info, |info: &CardDragInfo, position, _, cx| {
                cx.new(|_| info.clone().position(position))
            })
            .child(
                h_flex()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .when_else(
                        self.entry_editing.renaming_list_id == Some(card_id),
                        |this| {
                            this.child(
                                Input::new(&self.entry_editing.rename_list_input)
                                    .bg(theme.secondary)
                                    .focus_bordered(false)
                                    .rounded_none()
                                    .border_0()
                                    .border_b_1()
                                    .border_color(theme.foreground),
                            )
                        },
                        |this| this.child(card.title.clone()),
                    )
                    .when(
                        workflow_role != storage::board::ListWorkflowRole::Neutral,
                        |this| {
                            this.child(
                                h_flex()
                                    .items_center()
                                    .gap_0p5()
                                    .text_xs()
                                    .text_color(workflow_color)
                                    .child(Icon::new(workflow_icon).xsmall())
                                    .child(workflow_role.label()),
                            )
                        },
                    ),
            )
            .child(
                h_flex()
                    .gap_0p5()
                    .child(self.render_related_notes_popover(
                        storage::workspace::links::WorkspaceItemRef {
                            kind: storage::workspace::links::WorkspaceItemKind::List,
                            id: i64::from(card_id),
                        },
                        SharedString::from(format!("list-{card_id}")),
                        cx,
                    ))
                    .child(
                        Button::new(("card-menu", card_id as usize))
                            .icon(IconName::Ellipsis)
                            .ghost()
                            .compact()
                            .tooltip("List actions")
                            .dropdown_menu_with_anchor(
                                Anchor::LeftCenter,
                                move |menu, window, cx| {
                                    let muted = cx.theme().muted_foreground;

                                    menu.submenu(
                                        format!("Workflow role · {}", workflow_role.label()),
                                        window,
                                        cx,
                                        move |menu, _, _| {
                                            storage::board::ListWorkflowRole::ALL.into_iter().fold(
                                                menu,
                                                |menu, role| {
                                                    let current = if role == workflow_role {
                                                        " (current)"
                                                    } else {
                                                        ""
                                                    };
                                                    menu.menu(
                                                        format!("{}{}", role.label(), current),
                                                        Box::new(SetListWorkflowRoleAction {
                                                            list_id: card_id,
                                                            workflow_role: role,
                                                        }),
                                                    )
                                                },
                                            )
                                        },
                                    )
                                    .separator()
                                    .menu_element(Box::new(EditCardAction(card_id)), move |_, _| {
                                        h_flex()
                                            .w_full()
                                            .gap_2()
                                            .items_center()
                                            .justify_between()
                                            .child("Rename list")
                                            .child(
                                                Icon::new(IconName::Replace)
                                                    .xsmall()
                                                    .text_color(muted),
                                            )
                                    })
                                    .menu_element(
                                        Box::new(DuplicateCardAction(card_id)),
                                        move |_, _| {
                                            h_flex()
                                                .w_full()
                                                .gap_2()
                                                .items_center()
                                                .justify_between()
                                                .child("Duplicate list")
                                                .child(
                                                    Icon::new(IconName::Copy)
                                                        .xsmall()
                                                        .text_color(muted),
                                                )
                                        },
                                    )
                                    .menu_element(
                                        Box::new(CopyListInternalLinkAction(card_id)),
                                        move |_, _| {
                                            h_flex()
                                                .w_full()
                                                .gap_2()
                                                .items_center()
                                                .justify_between()
                                                .child("Copy internal link")
                                                .child(
                                                    Icon::new(IconName::Copy)
                                                        .xsmall()
                                                        .text_color(muted),
                                                )
                                        },
                                    )
                                    .menu_element(
                                        Box::new(DeleteCardAction(card_id)),
                                        move |_, _| {
                                            h_flex()
                                                .w_full()
                                                .gap_2()
                                                .items_center()
                                                .justify_between()
                                                .child("Delete list")
                                                .child(
                                                    Icon::new(IconName::Delete)
                                                        .xsmall()
                                                        .text_color(muted),
                                                )
                                        },
                                    )
                                },
                            ),
                    ),
            )
    }

    pub(super) fn render_entry_card(
        &self,
        entry: &BoardCardState,
        board_id: u32,
        card_id: u32,
        drag_enabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let entry_id = entry.id;
        let drag_info = DragInfo::new(entry.id, board_id, card_id, entry.title.clone());
        let show_labels = self
            .properties
            .active_view_config
            .visible_properties
            .contains(&storage::board::properties::PropertyKey::Labels);
        let show_due_date = self
            .properties
            .active_view_config
            .visible_properties
            .contains(&storage::board::properties::PropertyKey::DueDate);
        let compact = self.properties.active_view_config.compact_cards;

        div()
            .id(entry.id as usize)
            .debug_selector(move || format!("board-entry-{entry_id}"))
            .can_drop(|value, _, _| accepts_entry_card_drop(value))
            .drag_over::<WorkspaceDragInfo>(|this, _, _, cx| {
                this.border_2()
                    .border_color(cx.theme().primary)
                    .bg(cx.theme().drop_target)
            })
            .on_drop(cx.listener(move |this, info: &WorkspaceDragInfo, _, cx| {
                if let Some(note_id) = info.note_id() {
                    this.link_note_to_item(
                        storage::workspace::links::WorkspaceItemRef {
                            kind: storage::workspace::links::WorkspaceItemKind::Card,
                            id: i64::from(entry_id),
                        },
                        note_id,
                        cx,
                    );
                }
            }))
            .when_else(
                compact,
                |this| this.px_2().py_1p5(),
                |this| this.px_3().py_2p5(),
            )
            .bg(cx.theme().primary)
            .text_color(cx.theme().primary_foreground)
            .rounded(cx.theme().radius)
            .hover(|this| this.bg(cx.theme().primary_hover))
            .when(
                self.selection
                    == Some(BoardSelection::Entry {
                        list_id: card_id,
                        entry_id,
                    }),
                |this| {
                    this.border_2()
                        .border_color(cx.theme().accent_foreground)
                        .shadow_md()
                },
            )
            .when(drag_enabled, |this| {
                this.drag_over::<DragInfo>(|this, _, _, cx| {
                    this.border_l_4()
                        .border_color(cx.theme().accent_foreground)
                        .bg(cx.theme().primary_hover)
                        .shadow_lg()
                })
                .cursor_move()
            })
            .text_sm()
            .w_full()
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap(if compact { px(4.) } else { px(6.) })
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .whitespace_normal()
                            .line_height(relative(1.3))
                            .font_weight(FontWeight::NORMAL)
                            .child(entry.title.clone()),
                    )
                    .when(show_labels && !entry.labels.is_empty(), |this| {
                        this.child(self.render_card_label_chips(entry, cx))
                    })
                    .child(self.render_card_property_values(entry, cx))
                    .when(
                        (show_due_date && entry.due_on.is_some())
                            || !entry.checklist_items.is_empty()
                            || !entry.attachments.is_empty(),
                        |this| this.child(self.render_card_metadata(entry, show_due_date, cx)),
                    ),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.focus_handle.focus(window, cx);
                this.select_entry(card_id, entry_id, cx);
                this.open_entry_dialog(entry_id, window, cx);
            }))
            .when(drag_enabled, |this| {
                this.on_drag(drag_info, |info: &DragInfo, position, _, cx| {
                    cx.new(|_| info.clone().position(position))
                })
                .on_drop(cx.listener(move |this, info: &DragInfo, _, cx| {
                    this.move_entry_before(info, card_id, entry_id, cx);
                }))
            })
    }

    pub(super) fn render_add_entry_button(
        &self,
        card_id: u32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .id(("add-item", card_id as usize))
            .flex_shrink_0()
            .w_full()
            .rounded(cx.theme().radius)
            .gap_2()
            .p_1()
            .text_color(cx.theme().secondary_foreground)
            .text_sm()
            .hover(|this| {
                this.bg(cx.theme().secondary_hover)
                    .text_color(cx.theme().accent_foreground)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.focus_handle.focus(window, cx);
                    this.select_list(card_id, cx);
                    this.entry_editing.pending_list_id = Some(card_id);
                    this.show_add_entry_dialog(window, cx);
                }),
            )
            .font_weight(FontWeight::MEDIUM)
            .child(IconName::Plus)
            .child("Add a card")
    }

    pub(super) fn render_add_list_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();

        h_flex()
            .id("add-list-button")
            .w_80()
            .min_w_80()
            .gap_2()
            .p_2()
            .bg(theme.info.opacity(0.12))
            .text_color(theme.info)
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .border_1()
            .border_color(theme.info.opacity(0.24))
            .rounded(theme.radius)
            .hover(|this| this.bg(theme.info.opacity(0.18)))
            .drag_over::<CardDragInfo>(|this, _, _, cx| {
                this.bg(cx.theme().secondary_hover)
                    .border_color(cx.theme().primary)
                    .text_color(cx.theme().primary)
            })
            .on_drop(cx.listener(|this, info: &CardDragInfo, _, cx| {
                this.move_card_to_end(info, cx);
            }))
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_adding_list(window, cx);
            }))
            .child(IconName::Plus)
            .child("Add another list")
    }

    pub(super) fn render_empty_board(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();

        v_flex()
            .id("empty-board")
            .size_full()
            .items_center()
            .justify_center()
            .p_6()
            .pb(px(120.))
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(420.))
                    .items_center()
                    .gap_4()
                    .child(
                        div()
                            .size_12()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(theme.radius_lg)
                            .bg(theme.info.opacity(0.12))
                            .text_color(theme.info)
                            .child(Icon::new(IconName::LayoutDashboard).large()),
                    )
                    .child(
                        v_flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Start with a list"),
                            )
                            .child(
                                div()
                                    .max_w(px(340.))
                                    .text_center()
                                    .text_sm()
                                    .line_height(relative(1.45))
                                    .text_color(theme.muted_foreground)
                                    .child("Lists organize cards into the stages of your work."),
                            ),
                    )
                    .child(
                        Button::new("add-first-list")
                            .icon(IconName::Plus)
                            .label("Add your first list")
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.start_adding_list(window, cx);
                            })),
                    ),
            )
    }
}

pub(super) fn list_entries_viewport(
    card_id: u32,
    scroll_handle: &ScrollHandle,
    selected_index: Option<usize>,
    entries: Vec<AnyElement>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_hidden()
        .child(
            v_flex()
                .id(("board-list-entries", card_id as usize))
                .size_full()
                .gap_2()
                .overflow_y_scroll()
                .lock_scroll_axis()
                .track_scroll(scroll_handle)
                .children(entries),
        )
        .child(entries_overflow_fade(
            scroll_handle.clone(),
            selected_index,
            cx.theme().secondary,
        ))
        .when(cx.theme().scrollbar_mode == ScrollbarMode::Always, |this| {
            this.vertical_scrollbar(scroll_handle)
        })
        .into_any_element()
}

/// Hints at entries below the fold. Overflow is read during paint because the
/// scroll geometry is only known once the entries have been laid out.
fn entries_overflow_fade(
    scroll_handle: ScrollHandle,
    selected_index: Option<usize>,
    background: Hsla,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let selected_bottom = selected_index
                .and_then(|index| scroll_handle.bounds_for_item(index))
                .map(|entry| entry.bottom() + scroll_handle.offset().y);
            if shows_overflow_fade(
                scroll_handle.offset().y,
                scroll_handle.max_offset().y,
                bounds,
                selected_bottom,
            ) {
                window.paint_quad(fill(
                    bounds,
                    linear_gradient(
                        180.,
                        linear_color_stop(background.opacity(0.), 0.),
                        linear_color_stop(background, 1.),
                    ),
                ));
            }
        },
    )
    .absolute()
    .bottom_0()
    .left_0()
    .right_0()
    .h_6()
}

/// The fade yields to a selected entry ending inside it, so that keyboard
/// navigation never dims the selection it just revealed.
fn shows_overflow_fade(
    offset: Pixels,
    max_offset: Pixels,
    fade: Bounds<Pixels>,
    selected_bottom: Option<Pixels>,
) -> bool {
    let has_entries_below = max_offset + offset > px(1.);
    let covers_selection = selected_bottom
        .is_some_and(|bottom| bottom > fade.top() && bottom <= fade.bottom() + px(1.));
    has_entries_below && !covers_selection
}

#[cfg(test)]
mod tests {
    use super::{accepts_entry_card_drop, accepts_list_header_drop, shows_overflow_fade};
    use gpui_kit::component::IconName;
    use gpui_kit::{Bounds, point, px, size};
    use workspace::{WorkspaceDragInfo, WorkspaceDragKind};

    fn workspace_drag(kind: WorkspaceDragKind) -> WorkspaceDragInfo {
        WorkspaceDragInfo::new(
            kind,
            "Workspace item",
            "Item",
            "From workspace",
            IconName::File,
        )
    }

    #[test]
    fn overflow_fade_shows_only_with_entries_below_and_never_over_the_selection() {
        let fade = Bounds::new(point(px(0.), px(376.)), size(px(300.), px(24.)));

        assert!(!shows_overflow_fade(px(0.), px(0.), fade, None));
        assert!(shows_overflow_fade(px(0.), px(200.), fade, None));
        assert!(shows_overflow_fade(px(-100.), px(200.), fade, None));
        assert!(!shows_overflow_fade(px(-200.), px(200.), fade, None));
        assert!(!shows_overflow_fade(px(0.), px(200.), fade, Some(px(400.))));
        assert!(shows_overflow_fade(px(0.), px(200.), fade, Some(px(300.))));
        assert!(shows_overflow_fade(px(0.), px(200.), fade, Some(px(450.))));
    }

    #[test]
    fn board_drop_targets_accept_notes_but_not_other_workspace_items() {
        let note = workspace_drag(WorkspaceDragKind::Note {
            id: 42,
            project_id: None,
        });
        let board = workspace_drag(WorkspaceDragKind::Board {
            id: 7,
            project_id: None,
        });
        let project = workspace_drag(WorkspaceDragKind::Project {
            id: 3,
            source_index: 0,
        });

        assert!(accepts_entry_card_drop(&note));
        assert!(accepts_list_header_drop(&note));
        assert!(!accepts_entry_card_drop(&board));
        assert!(!accepts_list_header_drop(&board));
        assert!(!accepts_entry_card_drop(&project));
        assert!(!accepts_list_header_drop(&project));
    }
}
