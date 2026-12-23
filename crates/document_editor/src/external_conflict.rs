use std::{
    fs::{read_to_string, write},
    io::ErrorKind,
    time::Duration,
};

use gpui_kit::component::{
    ActiveTheme as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::{DialogClose, DialogDescription, DialogFooter, DialogHeader, DialogTitle},
    h_flex,
    notification::Notification,
    scroll::Scrollbar,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use runtime::AppRuntime;

use super::{DocumentEditorView, SaveState, state::ExternalFileConflict};

const MONITOR_INTERVAL: Duration = Duration::from_secs(1);
const MAX_VISIBLE_DIFF_ROWS: usize = 1_500;
const MAX_VISIBLE_LINE_CHARS: usize = 240;
const DIFF_CONTEXT_LINES: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
enum DiffPresentationRow {
    Content(text_diff::DiffRow),
    Omitted(usize),
}

fn local_content_matches_external(local: &str, external: Option<&str>) -> bool {
    external.is_some_and(|external| external == local)
}

fn diff_rows_with_context(
    rows: &[text_diff::DiffRow],
    context_lines: usize,
) -> Vec<DiffPresentationRow> {
    let mut ranges = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.is_changed())
        .map(|(index, _)| {
            (
                index.saturating_sub(context_lines),
                index
                    .saturating_add(context_lines)
                    .min(rows.len().saturating_sub(1)),
            )
        })
        .collect::<Vec<_>>();
    if ranges.is_empty() {
        return Vec::new();
    }

    ranges.sort_unstable_by_key(|(start, _)| *start);
    let mut merged_ranges: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some((_, previous_end)) = merged_ranges.last_mut()
            && start <= previous_end.saturating_add(1)
        {
            *previous_end = (*previous_end).max(end);
        } else {
            merged_ranges.push((start, end));
        }
    }

    let mut result = Vec::new();
    let mut cursor = 0usize;
    for (start, end) in merged_ranges {
        if cursor < start {
            result.push(DiffPresentationRow::Omitted(start - cursor));
        }
        result.extend(
            rows[cursor.max(start)..=end]
                .iter()
                .cloned()
                .map(DiffPresentationRow::Content),
        );
        cursor = end.saturating_add(1);
    }
    if cursor < rows.len() {
        result.push(DiffPresentationRow::Omitted(rows.len() - cursor));
    }
    result
}

impl DocumentEditorView {
    pub(super) fn start_external_file_monitor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.persistence.external_file_monitor_task.is_some()
            || self.persistence.file_managed_by_app
            || self.persistence.current_path.is_none()
        {
            return;
        }

        let task = cx.spawn_in(window, async move |this, window| {
            loop {
                window.background_executor().timer(MONITOR_INTERVAL).await;

                let probe = this
                    .update_in(window, |this, _, _cx| {
                        if this.persistence.file_managed_by_app {
                            return None;
                        }
                        let path = this.persistence.current_path.clone()?;
                        let base = this.persistence.external_file_base_content.clone();
                        if base.is_none() && !this.persistence.external_file_is_missing {
                            return None;
                        }
                        Some((path, base))
                    })
                    .ok()
                    .flatten();
                let Some((path, base)) = probe else {
                    continue;
                };

                let read_path = path.clone();
                let external = window
                    .background_executor()
                    .spawn(async move { read_to_string(read_path) })
                    .await;
                let external = match external {
                    Ok(external) => Some(external),
                    Err(error) if error.kind() == ErrorKind::NotFound => None,
                    Err(_) => continue,
                };
                if external.as_deref() == base.as_deref() {
                    let _ = this
                        .update_in(window, |this, _, cx| {
                            if this.persistence.external_file_conflict.is_some() {
                                this.persistence.external_file_conflict = None;
                                this.persistence.external_file_is_missing = external.is_none();
                                let local = this.editor.read(cx).value();
                                this.persistence.save_state =
                                    if Some(local.as_ref()) == base.as_deref() {
                                        SaveState::Saved
                                    } else {
                                        SaveState::Dirty
                                    };
                                cx.notify();
                            }
                        })
                        .ok();
                    continue;
                }

                let _ = this
                    .update_in(window, |this, _, cx| {
                        let current_base = this.persistence.external_file_base_content.clone();
                        if external.as_deref() == current_base.as_deref() {
                            return false;
                        }
                        let current_local = this.editor.read(cx).value().to_string();
                        if let Some(conflict) = this.persistence.external_file_conflict.as_ref() {
                            if conflict.external.as_deref() == external.as_deref() {
                                return false;
                            }
                            this.set_external_file_conflict(
                                current_base.unwrap_or_default(),
                                current_local,
                                external.clone(),
                                cx,
                            );
                            return false;
                        }
                        this.set_external_file_conflict(
                            current_base.unwrap_or_default(),
                            current_local,
                            external.clone(),
                            cx,
                        );
                        false
                    })
                    .ok();
            }
        });
        self.persistence.external_file_monitor_task = Some(task);
    }

    pub(super) fn render_external_conflict_banner(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        h_flex()
            .id("external-file-conflict-banner")
            .w_full()
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_2()
            .bg(cx.theme().warning.opacity(0.12))
            .border_b_1()
            .border_color(cx.theme().warning.opacity(0.35))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(cx.theme().foreground)
                    .child("The file on disk changed while Castle was open. Review both versions before choosing what to keep."),
            )
            .child(
                Button::new("review-external-file-conflict")
                    .label("Review diff")
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_external_file_conflict(window, cx);
                    })),
            )
    }

    pub(super) fn set_external_file_conflict(
        &mut self,
        base: String,
        local: String,
        external: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if local_content_matches_external(&local, external.as_deref())
            && self.editor.read(cx).value().as_ref() == local.as_str()
        {
            self.clear_matching_external_file_conflict(local, cx);
            return;
        }

        if self.persistence.external_file_base_content.is_none() {
            self.persistence.external_file_base_content = Some(base.clone());
        }
        self.persistence.external_file_is_missing = external.is_none();
        self.persistence.external_file_conflict = Some(ExternalFileConflict {
            base: SharedString::from(base),
            local: SharedString::from(local),
            external: external.map(SharedString::from),
        });
        self.persistence.save_state = SaveState::Conflict;
        cx.notify();
    }

    fn clear_matching_external_file_conflict(&mut self, content: String, cx: &mut Context<Self>) {
        self.invalidate_auto_save();
        self.persistence.external_file_is_missing = false;
        self.persistence.external_file_base_content = Some(content.clone());
        self.persistence.external_file_conflict = None;
        self.persistence.save_state = SaveState::Saved;

        let epoch = self.persistence.auto_save_epoch;
        let app_runtime = cx.global::<AppRuntime>().clone();
        let db = app_runtime.store();
        let note_id = self.note_id;
        cx.spawn(async move |this, cx| {
            let result = app_runtime
                .spawn_tokio(cx.background_executor(), async move {
                    storage::note::documents::accept_external_document_content(
                        &db, note_id, content,
                    )
                    .await
                })
                .await;
            let error = match result {
                Ok(Ok(())) => return,
                Ok(Err(error)) => error.to_string(),
                Err(error) => format!("Could not synchronize the matching external file: {error}"),
            };
            this.update(cx, |this, cx| {
                if this.persistence.auto_save_epoch == epoch {
                    this.persistence.save_state = SaveState::Error(error.into());
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn accept_external_file_content(
        &mut self,
        content: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.persistence.external_file_is_missing = false;
        self.persistence.external_file_base_content = Some(content.clone());
        self.persistence.external_file_conflict = None;
        self.persistence.is_loading = false;
        self.persistence.load_error = None;
        self.invalidate_auto_save();
        self.persistence.save_state = SaveState::Saved;
        self.apply_external_editor_content(&content, window, cx);
        cx.notify();
    }

    fn apply_external_editor_content(
        &mut self,
        content: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.inspector_links.relation_signature =
            storage::workspace::links::workspace_relation_signature(content);
        self.persistence.suppress_editor_events = true;
        self.editor.update(cx, |editor, cx| {
            editor.set_value(content, window, cx);
        });
        self.persistence.suppress_editor_events = false;
        self.reset_vim_command();
        self.schedule_document_analysis(false, cx);
        self.refresh_board_embeds(cx);
    }

    fn open_external_file_conflict(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(conflict) = self.persistence.external_file_conflict.as_mut() {
            conflict.local = self.editor.read(cx).value();
        }
        let Some(conflict) = self.persistence.external_file_conflict.clone() else {
            return;
        };
        let external_content = conflict.external.as_deref().unwrap_or("");
        let disk_missing = conflict.external.is_none();
        let rows = text_diff::diff(&conflict.local, external_content);
        let title = if disk_missing {
            "External file was deleted"
        } else {
            "External file conflict"
        };
        let description = if disk_missing {
            "Castle has a local draft, but the file is missing from disk. Choose whether to restore it or accept the deletion."
        } else {
            "Castle’s draft and the file on disk differ. Changed lines are shown with nearby context."
        };
        if !disk_missing && !rows.iter().any(text_diff::DiffRow::is_changed) {
            self.clear_matching_external_file_conflict(conflict.local.to_string(), cx);
            window.push_notification(
                Notification::info(
                    "Castle and disk already match. The stale conflict was cleared.",
                ),
                cx,
            );
            return;
        }

        let changed_rows = rows.iter().filter(|row| row.is_changed()).count();
        let removed_count = rows
            .iter()
            .filter(|row| row.old.is_some() && row.new.is_none())
            .count();
        let added_count = rows
            .iter()
            .filter(|row| row.old.is_none() && row.new.is_some())
            .count();
        let rows = diff_rows_with_context(&rows, DIFF_CONTEXT_LINES);
        let is_truncated =
            changed_rows > MAX_VISIBLE_DIFF_ROWS || rows.len() > MAX_VISIBLE_DIFF_ROWS;
        let rows = rows
            .into_iter()
            .take(MAX_VISIBLE_DIFF_ROWS)
            .collect::<Vec<_>>();
        let status = &cx.theme().highlight_theme.style.status;
        let removed = status.error_background(cx);
        let added = status.success_background(cx);
        let removed_marker = status.error(cx);
        let added_marker = status.success(cx);
        let editor = cx.entity();
        let diff_scroll = ScrollHandle::new();

        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .w(px(880.))
                .child(
                    DialogHeader::new()
                        .child(DialogTitle::new().child(title))
                        .child(DialogDescription::new().child(description)),
                )
                .child(
                    v_flex()
                        .gap_2()
                        .py_3()
                        .child(
                            h_flex()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(cx.theme().muted_foreground)
                                .child(
                                    h_flex().flex_1().gap_2().child("Castle").child(
                                        div().px_2().py_0p5().rounded_md()
                                            .bg(removed).text_color(removed_marker)
                                            .child(format!("− {} removed", line_count_label(removed_count))),
                                    ),
                                )
                                .child(
                                    h_flex().flex_1().gap_2()
                                        .child(if disk_missing { "On disk · File missing" } else { "On disk" })
                                        .child(
                                            div().px_2().py_0p5().rounded_md()
                                                .bg(added).text_color(added_marker)
                                                .child(format!("+ {} added", line_count_label(added_count))),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .relative()
                                .border_1()
                                .border_color(cx.theme().border)
                                .child(v_flex()
                                .id("external-file-diff-rows")
                                .debug_selector(|| "external-file-diff-viewport".to_string())
                                .max_h(px(420.))
                                .overflow_y_scroll()
                                .track_scroll(&diff_scroll)
                                .children(rows.iter().cloned().enumerate().map(|(index, row)| {
                                    match row {
                                        DiffPresentationRow::Omitted(count) => div()
                                            .id(("external-file-diff-omitted", index))
                                            .w_full()
                                            .flex_none()
                                            .justify_center()
                                            .py_1()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(format!("··· {} unchanged ···", line_count_label(count)))
                                            .into_any_element(),
                                        DiffPresentationRow::Content(row) => {
                                            let old = row.old.as_deref().unwrap_or("");
                                            let new = row.new.as_deref().unwrap_or("");
                                            let old_color = row.old.is_some() && row.new.is_none();
                                            let new_color = row.old.is_none() && row.new.is_some();
                                            h_flex()
                                                .id(("external-file-diff-row", index))
                                                .debug_selector(move || format!("external-file-diff-row-{index}"))
                                                .w_full()
                                                .items_start()
                                                .flex_none()
                                                .text_xs()
                                                .line_height(relative(1.4))
                                                .font_family("monospace")
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .px_2()
                                                        .py_0p5()
                                                        .overflow_hidden()
                                                        .when(old_color, |this| this.bg(removed))
                                                        .child(
                                                            h_flex()
                                                                .gap_1()
                                                                .child(
                                                                    div()
                                                                        .w_3()
                                                                        .flex_none()
                                                                        .when(old_color, |this| {
                                                                            this.text_color(removed_marker)
                                                                                .font_weight(FontWeight::BOLD)
                                                                        })
                                                                        .child(if old_color { "−" } else { " " }),
                                                                )
                                                                .child(div().flex_1().min_w_0().truncate().child(visible_diff_line(old))),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .px_2()
                                                        .py_0p5()
                                                        .overflow_hidden()
                                                        .when(new_color, |this| this.bg(added))
                                                        .child(
                                                            h_flex()
                                                                .gap_1()
                                                                .child(
                                                                    div()
                                                                        .w_3()
                                                                        .flex_none()
                                                                        .when(new_color, |this| {
                                                                            this.text_color(added_marker)
                                                                                .font_weight(FontWeight::BOLD)
                                                                        })
                                                                        .child(if new_color { "+" } else { " " }),
                                                                )
                                                                .child(div().flex_1().min_w_0().truncate().child(visible_diff_line(new))),
                                                        ),
                                                )
                                                .into_any_element()
                                        }
                                    }
                                })))
                                .child(
                                    div().absolute().inset_0()
                                        .debug_selector(|| "external-file-diff-scrollbar".to_string())
                                        .child(Scrollbar::vertical(&diff_scroll)
                                            .id("external-file-diff-scrollbar")),
                                ),
                        )
                        .when(is_truncated, |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Diff preview shortened. The full content will still be merged."),
                            )
                        }),
                )
                .child(
                    DialogFooter::new()
                        .justify_between()
                        .child(
                            div().flex_none().child(DialogClose::new().child(
                                Button::new("cancel-external-file-conflict")
                                    .label("Cancel")
                                    .outline(),
                            )),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("keep-castle-file-content")
                                        .label("Keep Castle")
                                        .outline()
                                        .on_click({
                                            let editor = editor.clone();
                                            let conflict = conflict.clone();
                                            move |_, window, cx| {
                                                window.close_dialog(cx);
                                                editor.update(cx, |this, cx| {
                                                    this.keep_local_external_content(
                                                        conflict.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("merge-external-file-content")
                                        .label("Merge in editor")
                                        .outline()
                                        .on_click({
                                            let editor = editor.clone();
                                            let conflict = conflict.clone();
                                            move |_, window, cx| {
                                                window.close_dialog(cx);
                                                editor.update(cx, |this, cx| {
                                                    this.prepare_external_merge(
                                                        conflict.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        }),
                                )
                                .child(
                                    Button::new("use-external-file-content")
                                        .label(if disk_missing { "Accept deletion" } else { "Use disk" })
                                        .primary()
                                        .on_click({
                                            let editor = editor.clone();
                                            let conflict = conflict.clone();
                                            move |_, window, cx| {
                                                window.close_dialog(cx);
                                                editor.update(cx, |this, cx| {
                                                    this.use_external_file_content(
                                                        conflict.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                });
                                            }
                                        }),
                                ),
                        ),
                )
        });
    }

    fn keep_local_external_content(
        &mut self,
        conflict: ExternalFileConflict,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invalidate_auto_save();
        let Some(path) = self.persistence.current_path.clone() else {
            return;
        };
        let note_id = self.note_id;
        let runtime = cx.global::<AppRuntime>().clone();
        let db = runtime.store();
        let local = conflict.local.to_string();
        let expected_external = conflict.external.as_deref().map(str::to_owned);
        cx.spawn_in(window, async move |this, window| {
            let read_path = path.clone();
            let current = window
                .background_executor()
                .spawn(async move { read_to_string(read_path) })
                .await;
            let current = match current {
                Ok(current) => Some(current),
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => {
                    let message = format!("Could not re-read the external file: {error}");
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            if current != expected_external {
                this.update_in(window, |this, _, cx| {
                    let latest_local = this.editor.read(cx).value().to_string();
                    this.set_external_file_conflict(
                        conflict.base.to_string(),
                        latest_local,
                        current,
                        cx,
                    );
                })
                .ok();
                return;
            }

            let write_content = local.clone();
            let write_path = path.clone();
            let write_result = window
                .background_executor()
                .spawn(async move {
                    write(write_path, write_content).map_err(|error| error.to_string())
                })
                .await;
            if let Err(error) = write_result {
                this.update_in(window, |this, _, cx| {
                    this.persistence.save_state = SaveState::Error(error.into());
                    cx.notify();
                })
                .ok();
                return;
            }

            let file_path = path.to_string_lossy().into_owned();
            let persisted = local.clone();
            let result = runtime
                .spawn_tokio(window.background_executor(), async move {
                    storage::note::documents::persist_document_to_path(
                        &db, note_id, file_path, false, persisted,
                    )
                    .await
                })
                .await;
            match result {
                Ok(Ok(())) => {
                    this.update_in(window, |this, _, cx| {
                        this.persistence.external_file_is_missing = false;
                        this.persistence.external_file_base_content = Some(local.clone());
                        this.persistence.external_file_conflict = None;
                        this.persistence.save_state =
                            this.resolve_save_state(&SharedString::from(local.clone()), cx);
                        cx.emit(super::DocumentEditorEvent::Saved(note_id));
                        cx.notify();
                    })
                    .ok();
                }
                Ok(Err(error)) => {
                    let message = error.to_string();
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                }
                Err(error) => {
                    let message = format!("Could not finish saving the external file: {error}");
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    fn use_external_file_content(
        &mut self,
        conflict: ExternalFileConflict,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invalidate_auto_save();
        let Some(path) = self.persistence.current_path.clone() else {
            return;
        };
        let note_id = self.note_id;
        let runtime = cx.global::<AppRuntime>().clone();
        let db = runtime.store();
        let expected_external = conflict.external.as_deref().map(str::to_owned);

        cx.spawn_in(window, async move |this, window| {
            let read_path = path;
            let current = window
                .background_executor()
                .spawn(async move { read_to_string(read_path) })
                .await;
            let current = match current {
                Ok(current) => Some(current),
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => {
                    let message = format!("Could not re-read the external file: {error}");
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            if current != expected_external {
                this.update_in(window, |this, _, cx| {
                    let latest_local = this.editor.read(cx).value().to_string();
                    this.set_external_file_conflict(
                        conflict.base.to_string(),
                        latest_local,
                        current,
                        cx,
                    );
                })
                .ok();
                return;
            }

            let result = runtime
                .spawn_tokio(window.background_executor(), async move {
                    match current {
                        Some(content) => {
                            storage::note::documents::accept_external_document_content(
                                &db,
                                note_id,
                                content.clone(),
                            )
                            .await?;
                            Ok::<Option<String>, anyhow::Error>(Some(content))
                        }
                        None => {
                            storage::note::documents::accept_external_file_deletion(&db, note_id)
                                .await?;
                            Ok(None)
                        }
                    }
                })
                .await;
            match result {
                Ok(Ok(Some(content))) => {
                    this.update_in(window, |this, window, cx| {
                        this.accept_external_file_content(content, window, cx);
                    })
                    .ok();
                }
                Ok(Ok(None)) => {
                    this.update_in(window, |this, _, cx| {
                        this.persistence.external_file_is_missing = true;
                        this.persistence.external_file_base_content = None;
                        this.persistence.external_file_conflict = None;
                        this.invalidate_auto_save();
                        this.persistence.save_state = SaveState::Missing;
                        cx.notify();
                    })
                    .ok();
                }
                Ok(Err(error)) => {
                    let message = error.to_string();
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                }
                Err(error) => {
                    let message = format!("Could not finish updating the note: {error}");
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    fn prepare_external_merge(
        &mut self,
        conflict: ExternalFileConflict,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invalidate_auto_save();
        let Some(path) = self.persistence.current_path.clone() else {
            return;
        };
        let note_id = self.note_id;
        let runtime = cx.global::<AppRuntime>().clone();
        let db = runtime.store();

        cx.spawn_in(window, async move |this, window| {
            let read_path = path;
            let current = window
                .background_executor()
                .spawn(async move { read_to_string(read_path) })
                .await;
            let current = match current {
                Ok(current) => Some(current),
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => {
                    let message = format!("Could not re-read the external file: {error}");
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                    return;
                }
            };
            if current.as_deref() != conflict.external.as_deref() {
                this.update_in(window, |this, _, cx| {
                    let latest_local = this.editor.read(cx).value().to_string();
                    this.set_external_file_conflict(
                        conflict.base.to_string(),
                        latest_local,
                        current,
                        cx,
                    );
                })
                .ok();
                return;
            }

            let external_content = conflict.external.as_deref().unwrap_or("");
            let file_missing = conflict.external.is_none();
            let merge = text_diff::merge_three_way(
                &conflict.base,
                &conflict.local,
                external_content,
            );
            let merged_for_storage = merge.content.clone();
            let baseline = conflict.external.as_deref().map(str::to_owned);
            let persisted = runtime
                .spawn_tokio(window.background_executor(), async move {
                    if let Some(baseline) = baseline {
                        storage::note::documents::persist_external_file_base(
                            &db,
                            note_id,
                            baseline,
                        )
                        .await?;
                    } else {
                        storage::note::documents::accept_external_file_deletion(&db, note_id)
                            .await?;
                    }
                    storage::note::documents::persist_document_content(
                        &db,
                        note_id,
                        merged_for_storage.clone(),
                        false,
                    )
                    .await?;
                    Ok::<String, anyhow::Error>(merged_for_storage)
                })
                .await;
            match persisted {
                Ok(Ok(content)) => {
                    this.update_in(window, |this, window, cx| {
                        this.persistence.external_file_is_missing = conflict.external.is_none();
                        this.persistence.external_file_base_content =
                            conflict.external.as_deref().map(str::to_owned);
                        this.persistence.external_file_conflict = None;
                        this.persistence.save_state = if file_missing {
                            SaveState::Missing
                        } else {
                            SaveState::Dirty
                        };
                        this.apply_external_editor_content(&content, window, cx);
                        this.schedule_auto_save(cx);
                        if merge.has_conflicts {
                            window.push_notification(
                                Notification::warning(
                                    if file_missing {
                                        "Merge markers were added where both versions changed the same lines. Resolve them, then save to recreate the missing file."
                                    } else {
                                        "Merge markers were added where both versions changed the same lines. Resolve them in the editor; the result will autosave."
                                    },
                                ),
                                cx,
                            );
                        } else if file_missing {
                            window.push_notification(
                                Notification::success(
                                    "The merged draft is in the editor. Save it to recreate the missing file.",
                                ),
                                cx,
                            );
                        } else {
                            window.push_notification(
                                Notification::success(
                                    "The non-overlapping changes were combined and will autosave to disk.",
                                ),
                                cx,
                            );
                        }
                        cx.notify();
                    })
                    .ok();
                }
                Ok(Err(error)) => {
                    let message = error.to_string();
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                }
                Err(error) => {
                    let message = format!("Could not prepare the merged note: {error}");
                    this.update_in(window, |this, _, cx| {
                        this.persistence.save_state = SaveState::Error(message.into());
                        cx.notify();
                    })
                    .ok();
                }
            }
        })
        .detach();
    }
}

fn visible_diff_line(line: &str) -> String {
    let line = line.strip_suffix('\n').unwrap_or(line);
    let line = line.strip_suffix('\r').unwrap_or(line);
    let mut visible = line
        .chars()
        .take(MAX_VISIBLE_LINE_CHARS)
        .collect::<String>();
    if line.chars().count() > MAX_VISIBLE_LINE_CHARS {
        visible.push('…');
    }
    visible
}

fn line_count_label(count: usize) -> String {
    format!("{count} line{}", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
#[path = "tests/external_conflict_scroll.rs"]
mod scroll_tests;

#[cfg(test)]
mod tests {
    use super::{
        DiffPresentationRow, diff_rows_with_context, local_content_matches_external,
        visible_diff_line,
    };

    #[test]
    fn diff_preview_removes_line_endings_without_removing_indentation() {
        assert_eq!(visible_diff_line("  value\n"), "  value");
        assert_eq!(visible_diff_line("  value\r\n"), "  value");
        assert_eq!(visible_diff_line("  value  "), "  value  ");
        assert_eq!(visible_diff_line("\n"), "");
    }

    #[test]
    fn diff_preview_truncates_unicode_after_removing_line_endings() {
        let line = "é".repeat(super::MAX_VISIBLE_LINE_CHARS);
        assert_eq!(visible_diff_line(&format!("{line}\r\n")), line);
        assert_eq!(visible_diff_line(&format!("{line}é\n")), format!("{line}…"));
    }

    #[test]
    fn diff_presentation_brings_changes_forward_and_collapses_unchanged_lines() {
        let rows = text_diff::diff(
            "one\ntwo\nthree\nold value\nfive\nsix\nseven\n",
            "one\ntwo\nthree\nnew value\nfive\nsix\nseven\n",
        );

        let visible = diff_rows_with_context(&rows, 1);

        assert_eq!(visible.first(), Some(&DiffPresentationRow::Omitted(2)));
        assert_eq!(visible.last(), Some(&DiffPresentationRow::Omitted(2)));
        assert!(visible.iter().any(|row| matches!(
            row,
            DiffPresentationRow::Content(row) if row.is_changed()
        )));
    }

    #[test]
    fn diff_presentation_has_no_rows_when_contents_match() {
        let rows = text_diff::diff("same\n", "same\n");

        assert!(diff_rows_with_context(&rows, 2).is_empty());
    }

    #[test]
    fn local_content_matching_disk_is_not_a_conflict() {
        assert!(local_content_matches_external(
            "disk version",
            Some("disk version")
        ));
        assert!(!local_content_matches_external(
            "local version",
            Some("disk version")
        ));
        assert!(!local_content_matches_external("", None));
    }
}
