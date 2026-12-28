use super::*;
use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::input::Escape as InputEscape;
use gpui_kit::{IntoElement, Render, canvas};

const CALENDAR_RAIL_WIDTH: f32 = 336.;

pub struct CalendarPage {
    workspace: Entity<CalendarWorkspace>,
    route: CalendarRoute,
    focus: FocusHandle,
}

impl CalendarPage {
    pub fn new(
        workspace: Entity<CalendarWorkspace>,
        route: CalendarRoute,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
        let focus = cx.focus_handle();
        if route == CalendarRoute::Month {
            workspace.update(cx, |model, _| model.page_focus = Some(focus.clone()));
        }
        Self {
            workspace,
            route,
            focus,
        }
    }

    fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let route = self.route;
        let handled = self
            .workspace
            .update(cx, |model, cx| model.step_back(route, window, cx));
        if !handled {
            cx.propagate();
        }
    }

    /// Day keys apply to the month itself; focused controls keep their own.
    fn move_day(&mut self, days: i64, window: &mut Window, cx: &mut Context<Self>) {
        if self.route == CalendarRoute::Month && self.focus.is_focused(window) {
            self.workspace
                .update(cx, |model, cx| model.move_calendar_day(days, window, cx));
        } else {
            cx.propagate();
        }
    }

    fn open_day(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handled = self.route == CalendarRoute::Month
            && self.focus.is_focused(window)
            && self
                .workspace
                .update(cx, |model, cx| model.open_selected_day(window, cx));
        if !handled {
            cx.propagate();
        }
    }

    pub fn set_route(&mut self, route: CalendarRoute, cx: &mut Context<Self>) {
        self.route = route;
        cx.notify();
    }
}

impl Focusable for CalendarPage {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for CalendarPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let workspace = self.workspace.downgrade();
        let route = self.route;
        let content = self
            .workspace
            .update(cx, |model, cx| model.render_page(route, cx));
        div()
            .id("calendar-page")
            .debug_selector(move || format!("calendar-page-{route:?}"))
            .track_focus(&self.focus)
            .key_context("CalendarPage")
            .on_action(
                cx.listener(|this, _: &CloseCalendarDetailsAction, window, cx| {
                    this.step_back(window, cx);
                }),
            )
            // Inputs bind Escape themselves; handle it here before the shell does.
            .on_action(cx.listener(|this, _: &InputEscape, window, cx| this.step_back(window, cx)))
            .on_action(
                cx.listener(|this, _: &SaveCalendarDetailsAction, window, cx| {
                    this.workspace
                        .update(cx, |model, cx| model.save_open_details(window, cx));
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectPreviousCalendarDayAction, window, cx| {
                    this.move_day(-1, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectNextCalendarDayAction, window, cx| {
                    this.move_day(1, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectPreviousCalendarWeekAction, window, cx| {
                    this.move_day(-7, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectNextCalendarWeekAction, window, cx| {
                    this.move_day(7, window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &OpenCalendarDayAction, window, cx| {
                    this.open_day(window, cx)
                }),
            )
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(content)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        workspace
                            .update(cx, |model, cx| {
                                let narrow = bounds.size.width < px(1120.);
                                let was_narrow = model.route_narrow(route);
                                if was_narrow != narrow {
                                    if !was_narrow
                                        && narrow
                                        && route == CalendarRoute::Month
                                        && (model.state.selected_entry_id.is_some()
                                            || model.state.selected_reminder_id.is_some()
                                            || model.state.new_reminder_date.is_some()
                                            || model.state.selected_date.is_some())
                                    {
                                        cx.defer_in(window, |_, _, cx| {
                                            cx.emit(CalendarWorkspaceEvent::Navigate(
                                                CalendarRoute::Item,
                                            ))
                                        });
                                    }
                                    model.set_route_narrow(route, narrow);
                                    cx.notify();
                                }
                            })
                            .ok();
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
    }
}

impl CalendarWorkspace {
    fn render_page(&self, route: CalendarRoute, cx: &mut Context<Self>) -> AnyElement {
        let body = match route {
            CalendarRoute::Month => self.render_month(cx),
            CalendarRoute::Item => self.render_inspector(true, cx),
            CalendarRoute::Recurring => self.render_recurring(cx),
        };
        v_flex()
            .size_full()
            .min_w_0()
            .min_h_0()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(self.render_header(route, cx))
            .when_some(self.state.error.clone(), |this, error| {
                this.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .child(error),
                )
            })
            .child(body)
            .into_any_element()
    }

    fn render_header(&self, route: CalendarRoute, cx: &mut Context<Self>) -> AnyElement {
        let title = match route {
            CalendarRoute::Month => "Calendar",
            CalendarRoute::Item
                if self.state.selected_reminder_id.is_some()
                    || self.state.new_reminder_date.is_some() =>
            {
                "Reminder details"
            }
            CalendarRoute::Item
                if self.state.selected_entry_id.is_none() && self.state.selected_date.is_some() =>
            {
                "Day agenda"
            }
            CalendarRoute::Item => "Item details",
            CalendarRoute::Recurring => "Recurring tasks",
        };
        h_flex()
            .id("calendar-header")
            .debug_selector(|| "calendar-header".into())
            .h(px(52.))
            .flex_shrink_0()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(self.is_board_calendar(), |this| {
                this.child(
                    Button::new("calendar-back")
                        .label("Board")
                        .child(IconName::ChevronRight)
                        .ghost()
                        .small()
                        .on_click(
                            cx.listener(|_, _, _, cx| cx.emit(CalendarWorkspaceEvent::Board)),
                        ),
                )
            })
            .when(
                route == CalendarRoute::Item && self.route_narrow(CalendarRoute::Item),
                |this| {
                    this.child(
                        Button::new("calendar-back-to-month")
                            .label("Calendar")
                            .child(IconName::ChevronLeft)
                            .ghost()
                            .small()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(CalendarWorkspaceEvent::Navigate(CalendarRoute::Month));
                            })),
                    )
                },
            )
            .when(route == CalendarRoute::Recurring, |this| {
                this.child(
                    Button::new("back-to-calendar-from-recurring")
                        .label("Calendar")
                        .child(IconName::ChevronRight)
                        .ghost()
                        .small()
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.emit(CalendarWorkspaceEvent::Navigate(CalendarRoute::Month));
                        })),
                )
            })
            .child(
                div()
                    .debug_selector(|| "calendar-page-title".into())
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(div().flex_1())
            .when(route == CalendarRoute::Month, |this| {
                this.child(
                    h_flex()
                        .gap_1()
                        .px_1()
                        .py_0p5()
                        .bg(cx.theme().secondary)
                        .rounded(cx.theme().radius)
                        .child(
                            Button::new("calendar-previous-month")
                                .icon(IconName::ChevronLeft)
                                .ghost()
                                .small()
                                .tooltip("Previous month")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.shift_calendar_month(-1, window, cx)
                                })),
                        )
                        .child(
                            div()
                                .debug_selector(|| "calendar-month-label".into())
                                .text_center()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(self.state.month.format("%B %Y").to_string()),
                        )
                        .child(
                            Button::new("calendar-next-month")
                                .icon(IconName::ChevronRight)
                                .ghost()
                                .small()
                                .tooltip("Next month")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.shift_calendar_month(1, window, cx)
                                })),
                        ),
                )
                .child(
                    Button::new("calendar-today")
                        .label("Today")
                        .primary()
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| {
                            let today = Local::now().date_naive();
                            this.select_calendar_day(today, window, cx);
                        })),
                )
                .when(self.is_board_calendar(), |this| {
                    this.child(
                        Button::new("calendar-recurring")
                            .label("Recurring tasks")
                            .icon(AssetIconName::Repeat)
                            .ghost()
                            .small()
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(CalendarWorkspaceEvent::Navigate(CalendarRoute::Recurring));
                            })),
                    )
                })
            })
            .when(
                route == CalendarRoute::Recurring && !self.state.recurrence_form_open,
                |this| {
                    this.child(
                        Button::new("calendar-new-recurrence")
                            .debug_selector(|| "calendar-new-recurrence".into())
                            .label("New recurring task")
                            .small()
                            .primary()
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_recurrence_form(window, cx);
                            })),
                    )
                },
            )
            .into_any_element()
    }

    fn render_month(&self, cx: &mut Context<Self>) -> AnyElement {
        let grid = self.render_calendar_grid(self.state.month, cx);
        h_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(
                div()
                    .debug_selector(|| "calendar-month-scroll-owner".into())
                    .flex_1()
                    .h_full()
                    .min_h_0()
                    .min_w_0()
                    .relative()
                    .child(
                        v_flex()
                            .id("calendar-month-scroll")
                            .size_full()
                            .overflow_y_scroll()
                            .lock_scroll_axis()
                            .track_scroll(&self.state.month_scroll)
                            .child(v_flex().flex_none().w_full().min_h_full().p_4().child(grid)),
                    )
                    .vertical_scrollbar(&self.state.month_scroll),
            )
            .when(!self.route_narrow(CalendarRoute::Month), |this| {
                if self.state.selected_entry_id.is_some()
                    || self.state.selected_reminder_id.is_some()
                    || self.state.new_reminder_date.is_some()
                    || self.state.selected_date.is_some()
                {
                    this.child(self.render_inspector(false, cx))
                } else {
                    this.child(self.render_calendar_up_next(cx))
                }
            })
            .into_any_element()
    }

    fn render_calendar_up_next(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let mut entries = self.state.entries.iter().collect::<Vec<_>>();
        entries.sort_by(|left, right| {
            left.due_on
                .cmp(&right.due_on)
                .then_with(|| left.title.cmp(&right.title))
        });
        let rows = entries.iter().copied().map(|entry| {
            let entry_id = entry.entry_id;
            let status = calendar_entry_lifecycle(entry);
            let status_color = match status {
                EntryLifecycleState::Open => theme.primary,
                EntryLifecycleState::Completed => theme.success,
                EntryLifecycleState::Cancelled => theme.danger,
            };
            Button::new(("calendar-agenda-entry", entry_id as u64))
                .accessibility_label(format!("Open {} due {}", entry.title, entry.due_on))
                .ghost()
                .w_full()
                .h_auto()
                .px_0()
                .py_3()
                .rounded(gpui_kit::component::button::ButtonRounded::None)
                .border_b_1()
                .border_color(theme.border.opacity(0.56))
                .child(
                    v_flex()
                        .debug_selector(move || format!("calendar-agenda-row-{entry_id}"))
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .debug_selector(move || format!("calendar-agenda-title-{entry_id}"))
                                .w_full()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(entry.title.clone()),
                        )
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .gap_2()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(entry.due_on.clone())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(entry.list_title.clone()),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(status_color)
                                        .child(calendar_entry_lifecycle_label(status)),
                                ),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_calendar_entry(entry_id, window, cx);
                }))
                .into_any_element()
        });
        let reminder_rows = self.state.reminders.iter().map(|reminder| {
            let reminder_id = reminder.id;
            Button::new(("calendar-agenda-reminder", reminder_id as u64))
                .accessibility_label(format!("Open {} on {}", reminder.title, reminder.date))
                .ghost()
                .w_full()
                .h_auto()
                .px_0()
                .py_3()
                .rounded(gpui_kit::component::button::ButtonRounded::None)
                .border_b_1()
                .border_color(theme.border.opacity(0.56))
                .child(
                    v_flex()
                        .debug_selector(move || format!("calendar-agenda-reminder-{reminder_id}"))
                        .w_full()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.warning)
                                .child(reminder.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(reminder.date.clone()),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_calendar_reminder(reminder_id, window, cx);
                }))
                .into_any_element()
        });
        let scheduled_count = entries.len() + self.state.reminders.len();
        let scheduled_rows = rows.chain(reminder_rows);
        v_flex()
            .debug_selector(|| "calendar-up-next".into())
            .w(px(CALENDAR_RAIL_WIDTH))
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .border_l_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .p_4()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Upcoming"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} scheduled item{}",
                                scheduled_count,
                                if scheduled_count == 1 { "" } else { "s" }
                            )),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .px_4()
                    .children(scheduled_rows.take(5))
                    .overflow_y_scrollbar()
                    .id("calendar-up-next-scroll"),
            )
            .when(scheduled_count > 5, |this| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .px_4()
                        .py_2()
                        .border_t_1()
                        .border_color(theme.border.opacity(0.56))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "+{} more · select a day for its full agenda",
                            scheduled_count - 5
                        )),
                )
            })
            .when(scheduled_count == 0, |this| {
                this.child(
                    v_flex()
                        .debug_selector(|| "calendar-upcoming-empty-guidance".into())
                        .flex_shrink_0()
                        .gap_2()
                        .p_4()
                        .border_t_1()
                        .border_color(theme.border.opacity(0.72))
                        .bg(theme.muted.opacity(0.16))
                        .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(
                            if self.is_board_calendar() {
                                "Bring work into the calendar"
                            } else {
                                "Add a reminder to any day"
                            },
                        ))
                        .child(div().text_xs().text_color(theme.muted_foreground).child(
                            if self.is_board_calendar() {
                                "Set a due date on the board, or make a task return automatically."
                            } else {
                                "Select a day to see its agenda or add a personal reminder."
                            },
                        ))
                        .when(self.is_board_calendar(), |this| {
                            this.child(
                                Button::new("calendar-empty-open-recurring")
                                    .label("Set up recurring work")
                                    .outline()
                                    .small()
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(CalendarWorkspaceEvent::Navigate(
                                            CalendarRoute::Recurring,
                                        ));
                                    })),
                            )
                        }),
                )
            })
            .into_any_element()
    }

    fn render_inspector(&self, full: bool, cx: &mut Context<Self>) -> AnyElement {
        let content = if let Some(entry) = self.selected_calendar_entry() {
            Some(self.render_calendar_entry_details(entry, cx))
        } else if let Some(reminder_id) = self.state.selected_reminder_id {
            self.state
                .reminders
                .iter()
                .find(|reminder| reminder.id == reminder_id)
                .map(|reminder| self.render_calendar_reminder_details(Some(reminder), cx))
        } else if self.state.new_reminder_date.is_some() {
            Some(self.render_calendar_reminder_details(None, cx))
        } else {
            self.state
                .selected_date
                .map(|date| self.render_calendar_day_agenda(date, cx))
        };

        div()
            .debug_selector(|| "calendar-sidebar-scroll-owner".into())
            .h_full()
            .min_h_0()
            .flex_shrink_0()
            .when(full, |this| this.flex_1().w_full())
            .when(!full, |this| {
                this.w(px(CALENDAR_RAIL_WIDTH))
                    .border_l_1()
                    .border_color(cx.theme().border)
            })
            .child(
                div()
                    .id("calendar-detail-content")
                    .debug_selector(|| "calendar-detail-content".into())
                    .size_full()
                    .p_4()
                    .children(content)
                    .overflow_y_scrollbar()
                    .id("calendar-sidebar-scroll"),
            )
            .into_any_element()
    }

    fn render_calendar_day_agenda(&self, date: NaiveDate, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let date_string = date.format("%Y-%m-%d").to_string();
        let mut entries = self
            .state
            .entries
            .iter()
            .filter(|entry| entry.due_on == date_string)
            .collect::<Vec<_>>();
        entries.sort_by(|left, right| {
            let rank = |entry: &CalendarEntryRecord| match calendar_entry_lifecycle(entry) {
                EntryLifecycleState::Open => 0,
                EntryLifecycleState::Completed => 1,
                EntryLifecycleState::Cancelled => 2,
            };
            rank(left)
                .cmp(&rank(right))
                .then_with(|| left.title.cmp(&right.title))
        });
        let reminders = self
            .state
            .reminders
            .iter()
            .filter(|reminder| reminder.date == date_string)
            .collect::<Vec<_>>();
        let item_count = entries.len() + reminders.len();
        let has_unscheduled_items =
            self.is_board_calendar() && !self.unscheduled_entry_options().is_empty();
        let has_board_items = self.lists.iter().any(|list| !list.entries.is_empty());
        let has_selected_schedule_item = self
            .state
            .schedule_item_select
            .read(cx)
            .selected_value()
            .is_some();
        let schedule_item_saving = self.state.scheduling_item;
        let task_rows = entries.into_iter().map(|entry| {
            let entry_id = entry.entry_id;
            let status = calendar_entry_lifecycle(entry);
            let status_label = calendar_entry_lifecycle_label(status);
            let status_color = match status {
                EntryLifecycleState::Open => theme.primary,
                EntryLifecycleState::Completed => theme.success,
                EntryLifecycleState::Cancelled => theme.danger,
            };
            Button::new(("calendar-day-entry", entry_id as u64))
                .accessibility_label(format!("Open {} in {}", entry.title, entry.list_title))
                .ghost()
                .w_full()
                .h_auto()
                .px_2()
                .py_2()
                .child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_center()
                        .gap_2()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .items_start()
                                .gap_1()
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(entry.title.clone()),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .truncate()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(format!(
                                            "{} · {}",
                                            entry.board_title, entry.list_title
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_xs()
                                .text_color(status_color)
                                .child(status_label),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_calendar_entry(entry_id, window, cx);
                }))
                .into_any_element()
        });
        let reminder_rows = reminders.into_iter().map(|reminder| {
            let reminder_id = reminder.id;
            Button::new(("calendar-day-reminder", reminder_id as u64))
                .accessibility_label(format!("Open reminder {}", reminder.title))
                .ghost()
                .w_full()
                .h_auto()
                .px_2()
                .py_2()
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap_1()
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.warning)
                                .child(reminder.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("Reminder"),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_calendar_reminder(reminder_id, window, cx);
                }))
                .into_any_element()
        });
        v_flex()
            .debug_selector(|| "calendar-day-agenda".into())
            .w_full()
            .h_full()
            .min_h_0()
            .gap_3()
            .child(
                v_flex()
                    .flex_shrink_0()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(date.format("%A, %B %-d").to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{item_count} scheduled item{}",
                                if item_count == 1 { "" } else { "s" }
                            )),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .child(
                                Button::new("calendar-day-add-reminder")
                                    .icon(IconName::Plus)
                                    .label("Add reminder")
                                    .outline()
                                    .small()
                                    .flex_1()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.create_calendar_reminder(
                                            date_string.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .when(self.is_board_calendar(), |this| {
                                this.child(
                                    Button::new("calendar-day-schedule-item")
                                        .icon(IconName::Plus)
                                        .label("Schedule item")
                                        .outline()
                                        .small()
                                        .flex_1()
                                        .disabled(schedule_item_saving)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.toggle_schedule_item_form(window, cx);
                                        })),
                                )
                            }),
                    ),
            )
            .when(
                self.is_board_calendar() && self.state.schedule_item_form_open,
                |this| {
                    this.child(
                        v_flex()
                            .id("calendar-day-schedule-item-form")
                            .debug_selector(|| "calendar-day-schedule-item-form".into())
                            .gap_2()
                            .p_3()
                            .rounded_md()
                            .border_1()
                            .border_color(theme.border.opacity(0.72))
                            .bg(theme.muted.opacity(0.12))
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(theme.muted_foreground)
                                    .child("Unscheduled board item"),
                            )
                            .child(
                                Select::new(&self.state.schedule_item_select)
                                    .id("calendar-day-schedule-item-picker")
                                    .placeholder(if has_unscheduled_items {
                                        "Choose an item"
                                    } else {
                                        "No unscheduled items"
                                    })
                                    .accessibility_label("Unscheduled board item")
                                    .search_placeholder("Search items by title or list")
                                    .menu_max_h(px(240.))
                                    .disabled(schedule_item_saving || !has_unscheduled_items)
                                    .w_full(),
                            )
                            .when(!has_unscheduled_items, |this| {
                                this.child(
                                    div().text_xs().text_color(theme.muted_foreground).child(
                                        if has_board_items {
                                            "All current board items already have a date."
                                        } else {
                                            "There are no items on this board yet."
                                        },
                                    ),
                                )
                            })
                            .when_some(self.state.schedule_item_error.clone(), |this, error| {
                                this.child(
                                    div()
                                        .debug_selector(|| {
                                            "calendar-day-schedule-item-error".into()
                                        })
                                        .text_xs()
                                        .text_color(theme.danger)
                                        .child(error),
                                )
                            })
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("calendar-day-schedule-item-confirm")
                                            .label("Schedule for this day")
                                            .primary()
                                            .small()
                                            .flex_1()
                                            .disabled(
                                                !has_selected_schedule_item || schedule_item_saving,
                                            )
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.schedule_selected_item(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("calendar-day-schedule-item-cancel")
                                            .label("Cancel")
                                            .ghost()
                                            .small()
                                            .disabled(schedule_item_saving)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.toggle_schedule_item_form(window, cx);
                                            })),
                                    ),
                            ),
                    )
                },
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_1()
                    .children(task_rows.chain(reminder_rows))
                    .when(item_count == 0, |this| {
                        this.child(
                            div()
                                .pt_2()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("Nothing planned for this day."),
                        )
                    })
                    .overflow_y_scrollbar()
                    .id("calendar-day-agenda-scroll"),
            )
            .into_any_element()
    }

    fn render_recurring(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let rows = self.state.recurring.iter().map(|recurring| {
            let entry_id = recurring.entry_id;
            h_flex()
                .id(("recurring-task", entry_id as u64))
                .gap_3()
                .p_3()
                .rounded_md()
                .border_1()
                .border_color(theme.border.opacity(0.72))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(self.calendar_entry_label(entry_id)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(recurrence_description(recurring)),
                        ),
                )
                .child(
                    Button::new(("delete-recurrence", entry_id as u64))
                        .label("Stop repeating")
                        .ghost()
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_recurring_task(entry_id, window, cx)
                        })),
                )
                .into_any_element()
        });
        let task_count = self.state.recurring.len();
        let task_rows = v_flex()
            .debug_selector(|| "recurring-task-list".into())
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Active schedules"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{task_count} schedule{}",
                                if task_count == 1 { "" } else { "s" }
                            )),
                    ),
            )
            .children(rows)
            .when(self.state.recurring.is_empty(), |this| {
                this.child(
                    v_flex()
                        .id("recurring-empty-state")
                        .debug_selector(|| "recurring-empty-state".into())
                        .gap_3()
                        .p_6()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border.opacity(0.72))
                        .bg(theme.muted.opacity(0.16))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child("No recurring schedules"),
                        )
                        .child(
                            div()
                                .debug_selector(|| "recurring-empty-description".into())
                                .max_w(px(560.))
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("Create a schedule when a board item should return automatically."),
                        )
                        .when(!self.state.recurrence_form_open, |this| {
                            this.child(
                                Button::new("recurring-empty-new-task")
                                    .debug_selector(|| "recurring-empty-new-task".into())
                                    .label("New recurring task")
                                    .outline()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_recurrence_form(window, cx);
                                    })),
                            )
                        }),
                )
            });
        let page_content = if self.state.recurrence_form_open {
            let form = v_flex()
                .debug_selector(|| "recurring-form-column".into())
                .w_full()
                .max_w(px(440.))
                .flex_shrink_0()
                .gap_3()
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("New recurring task"),
                        )
                        .child(div().text_sm().text_color(theme.muted_foreground).child(
                            "Choose the item, cadence, and when Castle creates its next copy.",
                        )),
                )
                .child(self.render_calendar_recurrence_form(cx))
                .into_any_element();
            if self.route_narrow(CalendarRoute::Recurring) {
                v_flex()
                    .gap_6()
                    .child(form)
                    .child(task_rows)
                    .into_any_element()
            } else {
                h_flex()
                    .items_start()
                    .gap_6()
                    .child(div().flex_1().min_w_0().child(task_rows))
                    .child(form)
                    .into_any_element()
            }
        } else {
            v_flex()
                .gap_6()
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Build a reliable rhythm"),
                        )
                        .child(
                            div()
                                .max_w(px(680.))
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("Schedules create the next occurrence automatically, either on time or after the current item is completed."),
                        ),
                )
                .child(task_rows)
                .into_any_element()
        };
        div()
            .flex_1()
            .min_h_0()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(1120.))
                    .mx_auto()
                    .p_6()
                    .child(page_content),
            )
            .overflow_y_scrollbar()
            .id("recurring-scroll")
            .into_any_element()
    }

    pub(super) fn render_draft_status(
        &self,
        dirty: bool,
        saving: bool,
        discard: fn(&mut Self, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_flex()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(if dirty {
                        "Unsaved changes"
                    } else {
                        "All changes saved"
                    }),
            )
            .when(dirty, |this| {
                this.child(
                    Button::new("calendar-discard")
                        .label("Discard")
                        .ghost()
                        .small()
                        .disabled(saving)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            discard(this, window, cx);
                        })),
                )
            })
            .into_any_element()
    }
}

fn recurrence_description(task: &RecurringTaskRecord) -> String {
    let unit = match task.rule.frequency {
        RecurrenceFrequency::Daily => "day",
        RecurrenceFrequency::Weekly => "week",
        RecurrenceFrequency::Monthly => "month",
    };
    let interval = task.rule.interval;
    let mut rule = if interval == 1 {
        format!("Every {unit}")
    } else {
        format!("Every {interval} {unit}s")
    };
    if !task.rule.weekdays.is_empty() {
        rule.push_str(&format!(
            " on {}",
            task.rule
                .weekdays
                .iter()
                .map(|day| format!("{day:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(day) = task.rule.day_of_month {
        rule.push_str(&format!(" on day {day}"));
    }
    let mode = match task.generation_mode {
        GenerationMode::OnSchedule => "on schedule",
        GenerationMode::OnCompletion => "after completion",
    };
    format!("{rule} · {mode} · next {}", task.next_on)
}
