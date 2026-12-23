use gpui_kit::component::{WindowExt as _, notification::Notification};
use gpui_kit::{Context, SharedString, Task, Window};
use std::{
    fs::read_to_string,
    fs::{create_dir_all, remove_file, write},
    io::ErrorKind,
    path::PathBuf,
    sync::Arc,
};

use runtime::AppRuntime;

use super::file_paths::{
    suggested_save_as_file_name, suggested_save_as_file_name_with_extension, unique_note_path,
    unique_note_path_with_extension,
};
use super::outline::DocumentOutline;
use super::{DocumentEditorEvent, DocumentEditorView};
use super::{
    DocumentKind,
    document_state::{DocumentStats, SaveState},
};
use settings::AppSettings;

pub(super) fn auto_save_request_is_current(request_epoch: u64, current_epoch: u64) -> bool {
    request_epoch == current_epoch
}

impl DocumentEditorView {
    pub(super) fn invalidate_auto_save(&mut self) {
        self.persistence.auto_save_epoch = self.persistence.auto_save_epoch.saturating_add(1);
        self.persistence.auto_save_task = None;
    }

    pub(super) fn load_note_async(
        note_id: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<()> {
        let app_runtime = cx.global::<AppRuntime>().clone();
        let db = app_runtime.store();

        cx.spawn_in(window, async move |this, window| {
            let query_db = db.clone();
            let (cancel_on_drop, cancelled) = tokio::sync::oneshot::channel::<()>();
            let load = app_runtime.spawn_tokio(window.background_executor(), async move {
                tokio::select! {
                    biased;
                    _ = cancelled => None,
                    result = storage::note::documents::load_document(&query_db, note_id) => Some(result),
                }
            });
            let model = match load.await {
                Ok(Some(Ok(Some(model)))) => model,
                Ok(Some(Ok(None))) => {
                    let message = format!("Note {note_id} was not found.");
                    eprintln!("{message}");
                    this.update_in(window, |this, _, cx| this.fail_load(message, cx))
                        .ok();
                    return;
                }
                Ok(Some(Err(err))) => {
                    let message = format!("Failed to load note {note_id}: {err}");
                    eprintln!("{message}");
                    this.update_in(window, |this, _, cx| this.fail_load(message, cx))
                        .ok();
                    return;
                }
                Ok(None) => return,
                Err(err) => {
                    let message = format!("Failed to load note {note_id}: {err}");
                    eprintln!("{message}");
                    this.update_in(window, |this, _, cx| this.fail_load(message, cx))
                        .ok();
                    return;
                }
            };
            drop(cancel_on_drop);

            let path = model.file_path.as_ref().map(PathBuf::from);
            let cached_content = model.cached_content.clone();
            let external_base_content = model.external_file_base_content.clone();

            let cached_epoch = this
                .update_in(window, |this, window, cx| {
                    this.load_model(
                        model.clone(),
                        cached_content.clone(),
                        false,
                        false,
                        window,
                        cx,
                    );
                    this.persistence.auto_save_epoch
                })
                .ok();

            let Some(path) = path else {
                return;
            };

            match window
                .background_executor()
                .spawn(async move { read_to_string(path) })
                .await
            {
                Ok(content) => {
                    if !model.file_managed_by_app {
                        let seeded_external_base = this
                            .update_in(window, |this, _, cx| {
                                this.persistence.external_file_is_missing = false;
                                let local_content = this.editor.read(cx).value().to_string();
                                if let Some(base_content) = external_base_content.as_deref() {
                                    if content == base_content {
                                        return false;
                                    }
                                    this.set_external_file_conflict(
                                        base_content.to_string(),
                                        local_content,
                                        Some(content.clone()),
                                        cx,
                                    );
                                } else if local_content == content {
                                    this.persistence.external_file_base_content =
                                        Some(content.clone());
                                    return true;
                                } else {
                                    this.set_external_file_conflict(
                                        cached_content.clone(),
                                        local_content,
                                        Some(content.clone()),
                                        cx,
                                    );
                                }
                                false
                            })
                            .ok()
                            .unwrap_or(false);

                        if seeded_external_base {
                            let update_db = db.clone();
                            let seeded_content = content.clone();
                            let _ = app_runtime
                                .spawn_tokio(window.background_executor(), async move {
                                    storage::note::documents::persist_external_file_base(
                                        &update_db,
                                        note_id,
                                        seeded_content,
                                    )
                                    .await
                                })
                                .await;
                        }
                        if model.file_missing_since.is_some() {
                            let update_db = db.clone();
                            let _ = app_runtime
                                .spawn_tokio(window.background_executor(), async move {
                                    storage::note::documents::clear_document_missing(
                                        &update_db,
                                        note_id,
                                    )
                                    .await
                                })
                                .await;
                        }
                        return;
                    }

                    if model.cached_content != content || model.file_missing_since.is_some() {
                        let update_db = db.clone();
                        let update_content = content.clone();
                        let _ = app_runtime.spawn_tokio(window.background_executor(), async move {
                            storage::note::documents::persist_document_content(
                                &update_db,
                                note_id,
                                update_content,
                                true,
                            )
                            .await
                        })
                        .await;
                    }

                    if cached_epoch.is_some()
                        && model.cached_content == content
                        && model.file_missing_since.is_none()
                    {
                        return;
                    }

                    this.update_in(window, |this, window, cx| {
                        if let Some(expected_epoch) = cached_epoch
                            && this.persistence.auto_save_epoch != expected_epoch
                        {
                            return;
                        }

                        this.load_model(model, content, false, false, window, cx);
                    })
                    .ok();
                }
                Err(error) => {
                    if !model.file_managed_by_app
                        && error.kind() == ErrorKind::NotFound
                        && let Some(base_content) = external_base_content.clone()
                        && (model.file_missing_since.is_none()
                            || model.cached_content != base_content)
                    {
                        if model.file_missing_since.is_none() {
                            let update_db = db.clone();
                            let _ = app_runtime
                                .spawn_tokio(window.background_executor(), async move {
                                    storage::note::documents::mark_document_missing(
                                        &update_db,
                                        note_id,
                                    )
                                    .await
                                })
                                .await;
                        }
                        this.update_in(window, |this, _, cx| {
                            let local_content = this.editor.read(cx).value().to_string();
                            this.set_external_file_conflict(
                                base_content,
                                local_content.clone(),
                                None,
                                cx,
                            );
                        })
                        .ok();
                        return;
                    }

                    if model.file_missing_since.is_none() {
                        let update_db = db.clone();
                        let _ = app_runtime.spawn_tokio(window.background_executor(), async move {
                            storage::note::documents::mark_document_missing(&update_db, note_id)
                                .await
                        })
                        .await;
                    }

                    this.update_in(window, |this, window, cx| {
                        if let Some(expected_epoch) = cached_epoch
                            && this.persistence.auto_save_epoch != expected_epoch
                        {
                            return;
                        }

                        if cached_epoch.is_some() {
                            this.mark_file_missing(cx);
                        } else {
                            this.load_model(model, cached_content, true, false, window, cx);
                        }
                    })
                    .ok();
                }
            }
        })
    }

    pub(super) fn load_model(
        &mut self,
        model: storage::note::documents::DocumentRecord,
        content: String,
        missing: bool,
        is_loading: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let external_file_base_content = model.external_file_base_content.clone();
        let has_external_draft = !model.file_managed_by_app
            && external_file_base_content
                .as_deref()
                .is_some_and(|base| model.cached_content != base);
        self.inspector_links.relation_signature =
            storage::workspace::links::workspace_relation_signature(&content);
        self.title = model.title.into();
        self.inspector_links.project_id = model.project_id;
        self.persistence.current_path = model.file_path.map(PathBuf::from);
        let current_path = self.persistence.current_path.clone();
        self.apply_document_kind(current_path.as_deref(), cx);
        self.inspector_links
            .completion_provider
            .update_reference_catalog(
                self.note_id as i64,
                self.inspector_links.project_id,
                self.kind == DocumentKind::Markdown,
                self.inspector_links.workspace_catalog.clone(),
            );
        self.persistence.file_managed_by_app = model.file_managed_by_app;
        self.persistence.external_file_is_missing =
            !model.file_managed_by_app && (model.file_missing_since.is_some() || missing);
        self.persistence.external_file_base_content = external_file_base_content;
        self.persistence.external_file_conflict = None;
        self.persistence.auto_save_epoch = self.persistence.auto_save_epoch.saturating_add(1);
        self.persistence.is_loading = is_loading;
        self.persistence.load_error = None;

        self.persistence.save_state = if missing {
            SaveState::Missing
        } else if has_external_draft {
            SaveState::Dirty
        } else {
            SaveState::Saved
        };

        self.analysis.stats = DocumentStats::from_text("");
        self.analysis.outline = DocumentOutline::None;
        self.analysis.preview_sections = Arc::new(Vec::new());
        self.analysis.outline_selected = None;
        self.rebuild_outline_rows();

        self.persistence.suppress_editor_events = true;
        let pending_navigation_range = self.pending_navigation_range.take();
        self.editor.update(cx, |editor, cx| {
            editor.set_value(content.as_str(), window, cx);
        });
        self.persistence.suppress_editor_events = false;
        self.reset_vim_command();
        self.focus_source_mode(window, cx);
        if let Some(range) = pending_navigation_range {
            self.apply_navigation_range(range, window, cx);
        }
        self.schedule_document_analysis(false, cx);
        self.refresh_board_embeds(cx);
        self.start_external_file_monitor(window, cx);

        cx.notify();
    }

    pub(super) fn fail_load(&mut self, message: String, cx: &mut Context<Self>) {
        let message = SharedString::from(message);
        self.persistence.is_loading = false;
        self.persistence.load_error = Some(message.clone());
        self.persistence.save_state = SaveState::Error(message);
        cx.notify();
    }

    pub(super) fn mark_file_missing(&mut self, cx: &mut Context<Self>) {
        self.persistence.external_file_is_missing = !self.persistence.file_managed_by_app;
        self.persistence.is_loading = false;
        self.persistence.load_error = None;
        self.persistence.save_state = SaveState::Missing;
        cx.notify();
    }

    pub(super) fn update_from_editor(&mut self, cx: &mut Context<Self>) {
        if self.persistence.is_loading {
            return;
        }

        self.analysis.outline_source_highlight = None;
        self.analysis.outline_source_highlight_task = None;
        let old_save_state = self.persistence.save_state.clone();
        if self.persistence.external_file_conflict.is_some() {
            self.persistence.save_state = SaveState::Conflict;
        } else if !matches!(self.persistence.save_state, SaveState::Missing) {
            self.persistence.save_state = SaveState::Dirty;
        }

        if self.persistence.save_state != old_save_state {
            cx.notify();
        }

        self.schedule_document_analysis(true, cx);
        self.schedule_board_embed_refresh(cx);
        self.schedule_auto_save(cx);
    }

    pub(super) fn schedule_auto_save(&mut self, cx: &mut Context<Self>) {
        self.persistence.auto_save_epoch = self.persistence.auto_save_epoch.saturating_add(1);
        let epoch = self.persistence.auto_save_epoch;
        let app_runtime = cx.global::<AppRuntime>().clone();
        let auto_save_delay = AppSettings::auto_save_delay_duration(cx);

        self.persistence.auto_save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(auto_save_delay).await;

            let save_request = this
                .update(cx, |this, cx| {
                    if !auto_save_request_is_current(epoch, this.persistence.auto_save_epoch) {
                        return None;
                    }

                    let note_id = this.note_id;
                    let path = this.persistence.current_path.clone();
                    let is_missing = matches!(this.persistence.save_state, SaveState::Missing);
                    let file_managed_by_app = this.persistence.file_managed_by_app;
                    let external_base = this.persistence.external_file_base_content.clone();
                    let has_conflict = this.persistence.external_file_conflict.is_some();
                    let content = this.editor.read(cx).value();

                    if path.is_some() && !is_missing && !has_conflict {
                        this.persistence.save_state = SaveState::Saving;
                        cx.notify();
                    }

                    Some((
                        note_id,
                        path,
                        is_missing,
                        file_managed_by_app,
                        external_base,
                        has_conflict,
                        content,
                    ))
                })
                .ok()
                .flatten();

            let Some((
                note_id,
                path,
                is_missing,
                file_managed_by_app,
                external_base,
                has_conflict,
                content,
            )) = save_request
            else {
                return;
            };

            let db = this
                .read_with(cx, |_, cx| cx.global::<AppRuntime>().store())
                .ok();
            let Some(db) = db else {
                return;
            };

            let mut external_conflict = None;
            if !file_managed_by_app
                && !is_missing
                && !has_conflict
                && let (Some(path), Some(expected_base)) = (path.as_ref(), external_base.as_ref())
            {
                let read_path = path.clone();
                let current = cx
                    .background_executor()
                    .spawn(async move { read_to_string(read_path) })
                    .await;
                match current {
                    Ok(current) if current == *expected_base => {}
                    Ok(current) => external_conflict = Some(Some(current)),
                    Err(error) if error.kind() == ErrorKind::NotFound => {
                        external_conflict = Some(None);
                    }
                    Err(error) => {
                        let message =
                            format!("Could not re-read the external file before saving: {error}");
                        this.update(cx, |this, cx| {
                            if auto_save_request_is_current(epoch, this.persistence.auto_save_epoch)
                            {
                                this.persistence.save_state = SaveState::Error(message.into());
                                cx.notify();
                            }
                        })
                        .ok();
                        return;
                    }
                }
            }

            if let Some(external) = external_conflict {
                let is_current = this
                    .read_with(cx, |this, _| {
                        auto_save_request_is_current(epoch, this.persistence.auto_save_epoch)
                    })
                    .is_ok_and(|is_current| is_current);
                if !is_current {
                    return;
                }

                let draft = content.to_string();
                let save_db = db.clone();
                let cached = app_runtime
                    .spawn_tokio(cx.background_executor(), async move {
                        storage::note::documents::persist_document_content(
                            &save_db,
                            note_id,
                            draft.clone(),
                            false,
                        )
                        .await
                    })
                    .await;
                match cached {
                    Ok(Ok(())) => {
                        let base = external_base.unwrap_or_default();
                        this.update(cx, |this, cx| {
                            if !auto_save_request_is_current(
                                epoch,
                                this.persistence.auto_save_epoch,
                            ) {
                                return;
                            }
                            this.set_external_file_conflict(
                                base,
                                content.to_string(),
                                external,
                                cx,
                            );
                        })
                        .ok();
                    }
                    Ok(Err(error)) => {
                        let message = error.to_string();
                        this.update(cx, |this, cx| {
                            if auto_save_request_is_current(epoch, this.persistence.auto_save_epoch)
                            {
                                this.persistence.save_state = SaveState::Error(message.into());
                                cx.notify();
                            }
                        })
                        .ok();
                    }
                    Err(error) => {
                        let message = format!("Failed to join autosave task: {error}");
                        this.update(cx, |this, cx| {
                            if auto_save_request_is_current(epoch, this.persistence.auto_save_epoch)
                            {
                                this.persistence.save_state = SaveState::Error(message.into());
                                cx.notify();
                            }
                        })
                        .ok();
                    }
                }
                return;
            }

            let external_file = path.is_some() && !file_managed_by_app;
            let can_write_file = path.is_some()
                && !is_missing
                && !has_conflict
                && (file_managed_by_app || external_base.is_some());
            let result = if can_write_file {
                let path = path.unwrap_or_default();
                let path_string = path.to_string_lossy().into_owned();
                let content_to_write = content.to_string();
                let write_result = cx
                    .background_executor()
                    .spawn(async move {
                        if let Some(parent) = path.parent() {
                            create_dir_all(parent).map_err(|err| err.to_string())?;
                        }
                        write(path, content_to_write).map_err(|err| err.to_string())
                    })
                    .await;

                match write_result {
                    Ok(()) => {
                        let persisted_content = content.to_string();
                        match app_runtime
                            .spawn_tokio(cx.background_executor(), async move {
                                storage::note::documents::persist_document_to_path(
                                    &db,
                                    note_id,
                                    path_string,
                                    file_managed_by_app,
                                    persisted_content,
                                )
                                .await
                            })
                            .await
                        {
                            Ok(Ok(())) => Ok(()),
                            Ok(Err(error)) => Err(error.to_string()),
                            Err(error) => Err(format!("Failed to join autosave task: {error}")),
                        }
                    }
                    Err(error) => Err(error),
                }
            } else {
                let persisted_content = content.to_string();
                match app_runtime
                    .spawn_tokio(cx.background_executor(), async move {
                        storage::note::documents::persist_document_content(
                            &db,
                            note_id,
                            persisted_content,
                            false,
                        )
                        .await
                    })
                    .await
                {
                    Ok(Ok(())) => Ok(()),
                    Ok(Err(error)) => Err(error.to_string()),
                    Err(error) => Err(format!("Failed to join autosave task: {error}")),
                }
            };

            match result {
                Ok(()) => {
                    this.update(cx, |this, cx| {
                        if !auto_save_request_is_current(epoch, this.persistence.auto_save_epoch) {
                            return;
                        }
                        if can_write_file && !file_managed_by_app {
                            this.persistence.external_file_base_content = Some(content.to_string());
                            this.persistence.external_file_is_missing = false;
                        }
                        let workspace_relation_signature =
                            storage::workspace::links::workspace_relation_signature(&content);
                        let workspace_links_changed =
                            this.inspector_links.relation_signature != workspace_relation_signature;
                        this.inspector_links.relation_signature = workspace_relation_signature;
                        if let Some(conflict) = this.persistence.external_file_conflict.as_mut() {
                            conflict.local = this.editor.read(cx).value();
                            this.persistence.save_state = SaveState::Conflict;
                        } else if is_missing {
                            this.persistence.save_state = SaveState::Missing;
                        } else if external_file && external_base.is_none() {
                            this.persistence.save_state = SaveState::Dirty;
                        } else {
                            this.persistence.save_state = this.resolve_save_state(&content, cx);
                        }
                        if this.persistence.save_state == SaveState::Saved {
                            this.refresh_note_links_with_runtime(app_runtime.clone(), cx);
                            cx.emit(DocumentEditorEvent::Saved(this.note_id));
                            if workspace_links_changed {
                                cx.emit(DocumentEditorEvent::WorkspaceLinksChanged);
                            }
                        }
                        cx.notify();
                    })
                    .ok();
                }
                Err(error) => {
                    this.update(cx, |this, cx| {
                        this.persistence.save_state = SaveState::Error(error.into());
                        cx.notify();
                    })
                    .ok();
                }
            }
        }));
    }
    pub fn save(&mut self, cx: &mut Context<Self>) {
        let (path, file_managed_by_app) = self
            .persistence
            .current_path
            .clone()
            .map(|path| (path, self.persistence.file_managed_by_app))
            .unwrap_or_else(|| {
                (
                    unique_note_path(
                        cx.global::<AppRuntime>().data_dir().join("notes"),
                        self.title.as_ref(),
                    ),
                    true,
                )
            });
        self.save_to_path(path, file_managed_by_app, cx);
    }

    pub fn save_as(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let file_name = suggested_save_as_file_name(
            self.persistence.current_path.as_deref(),
            self.title.as_ref(),
        );
        self.prompt_save_as(file_name, window, cx);
    }

    pub fn is_externally_tracked(&self) -> bool {
        self.persistence.current_path.is_some() && !self.persistence.file_managed_by_app
    }

    pub fn can_manage_in_castle(&self) -> bool {
        self.is_externally_tracked()
            && !self.persistence.is_loading
            && self.persistence.external_file_conflict.is_none()
            && !matches!(self.persistence.save_state, SaveState::Saving)
    }

    pub fn manage_in_castle(&mut self, cx: &mut Context<Self>) {
        if !self.can_manage_in_castle() {
            return;
        }

        let path = unique_note_path_with_extension(
            cx.global::<AppRuntime>().data_dir().join("notes"),
            self.title.as_ref(),
            self.kind.extension(),
        );
        self.save_to_path(path, true, cx);
    }

    pub fn change_document_kind(
        &mut self,
        kind: DocumentKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.kind == kind || self.persistence.is_loading {
            return;
        }

        if let Some(current_path) = self.persistence.current_path.clone()
            && self.persistence.file_managed_by_app
        {
            let target_path = current_path.with_extension(kind.extension());
            if target_path.exists() {
                window.push_notification(
                    Notification::error(format!(
                        "Cannot convert this document because {} already exists.",
                        target_path.display()
                    )),
                    cx,
                );
                return;
            }

            self.save_to_path_replacing(target_path, true, Some(current_path), cx);
            return;
        }

        let file_name = suggested_save_as_file_name_with_extension(
            self.persistence.current_path.as_deref(),
            self.title.as_ref(),
            kind.extension(),
        );
        self.prompt_save_as(file_name, window, cx);
    }

    fn prompt_save_as(&mut self, file_name: String, window: &mut Window, cx: &mut Context<Self>) {
        let start_dir = self
            .persistence
            .current_path
            .as_ref()
            .and_then(|path| path.parent().map(|parent| parent.to_path_buf()))
            .unwrap_or_else(|| cx.global::<AppRuntime>().data_dir().join("notes"));

        let receiver = cx.prompt_for_new_path(&start_dir, Some(&file_name));
        let view = cx.entity();

        cx.spawn_in(window, async move |_, window| {
            let path = receiver.await.ok().into_iter().flatten().flatten().next()?;
            window
                .update(|_, cx| {
                    view.update(cx, |this, cx| {
                        this.save_to_path(path, true, cx);
                    });
                })
                .ok()?;

            Some(())
        })
        .detach();
    }

    pub(super) fn save_to_path(
        &mut self,
        path: PathBuf,
        file_managed_by_app: bool,
        cx: &mut Context<Self>,
    ) {
        self.save_to_path_replacing(path, file_managed_by_app, None, cx);
    }

    fn save_to_path_replacing(
        &mut self,
        path: PathBuf,
        file_managed_by_app: bool,
        replaced_path: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if self.persistence.external_file_conflict.is_some() {
            return;
        }

        self.persistence.auto_save_epoch = self.persistence.auto_save_epoch.saturating_add(1);
        self.persistence.save_state = SaveState::Saving;

        let content = self.editor.read(cx).value();
        let note_id = self.note_id;
        let app_runtime = cx.global::<AppRuntime>().clone();
        let db = app_runtime.store();
        let saved_path = path.clone();
        let path_string = path.display().to_string();
        let should_check_external_file =
            !file_managed_by_app && self.persistence.current_path.as_ref() == Some(&path);
        let expected_external_base = self.persistence.external_file_base_content.clone();

        cx.notify();

        cx.spawn(async move |this, cx| {
            let content_to_write = content.to_string();
            if should_check_external_file {
                let check_path = path.clone();
                let current = cx
                    .background_executor()
                    .spawn(async move { read_to_string(check_path) })
                    .await;
                let external = match current {
                    Ok(current) => Some(current),
                    Err(error) if error.kind() == ErrorKind::NotFound => None,
                    Err(error) => {
                        let message =
                            format!("Could not re-read the external file before saving: {error}");
                        this.update(cx, |this, cx| {
                            this.persistence.save_state = SaveState::Error(message.into());
                            cx.notify();
                        })
                        .ok();
                        return;
                    }
                };
                let expected_external = expected_external_base.clone();
                if external.as_deref() != expected_external.as_deref() {
                    this.update(cx, |this, cx| {
                        this.set_external_file_conflict(
                            expected_external.unwrap_or_default(),
                            content.to_string(),
                            external,
                            cx,
                        );
                    })
                    .ok();
                    return;
                }
            }
            let write_path = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(parent) = write_path.parent() {
                        create_dir_all(parent).map_err(|err| err.to_string())?;
                    }
                    write(write_path, content_to_write).map_err(|err| err.to_string())
                })
                .await;

            let result = match result {
                Ok(()) => {
                    let persisted_content = content.clone();
                    match app_runtime
                        .spawn_tokio(cx.background_executor(), async move {
                            storage::note::documents::persist_document_to_path(
                                &db,
                                note_id,
                                path_string,
                                file_managed_by_app,
                                persisted_content.to_string(),
                            )
                            .await
                        })
                        .await
                    {
                        Ok(Ok(_)) => Ok(()),
                        Ok(Err(err)) => Err(err.to_string()),
                        Err(err) => Err(format!("Failed to join note save task: {err}")),
                    }
                }
                Err(err) => Err(err),
            };

            match result {
                Ok(_) => {
                    if let Some(replaced_path) = replaced_path {
                        let replaced_path_display = replaced_path.display().to_string();
                        if let Err(err) = cx
                            .background_executor()
                            .spawn(async move { remove_file(replaced_path) })
                            .await
                        {
                            eprintln!(
                                "Failed to remove replaced document file \
                                 {replaced_path_display}: {err}"
                            );
                        }
                    }

                    this.update(cx, |this, cx| {
                        let path_changed =
                            this.persistence.current_path.as_ref() != Some(&saved_path);
                        this.persistence.current_path = Some(saved_path);
                        this.persistence.file_managed_by_app = file_managed_by_app;
                        this.persistence.external_file_is_missing = false;
                        this.persistence.external_file_base_content =
                            (!file_managed_by_app).then(|| content.to_string());
                        this.persistence.external_file_conflict = None;
                        this.persistence.is_loading = false;
                        let workspace_relation_signature =
                            storage::workspace::links::workspace_relation_signature(&content);
                        let workspace_links_changed =
                            this.inspector_links.relation_signature != workspace_relation_signature;
                        this.inspector_links.relation_signature = workspace_relation_signature;
                        this.persistence.save_state = this.resolve_save_state(&content, cx);
                        if this.persistence.save_state == SaveState::Saved {
                            this.refresh_note_links_with_runtime(app_runtime.clone(), cx);
                            cx.emit(DocumentEditorEvent::Saved(this.note_id));
                            if workspace_links_changed {
                                cx.emit(DocumentEditorEvent::WorkspaceLinksChanged);
                            }
                        }
                        let path = this.persistence.current_path.clone();
                        this.apply_document_kind(path.as_deref(), cx);
                        this.schedule_document_analysis(false, cx);
                        if path_changed {
                            cx.emit(DocumentEditorEvent::PathChanged);
                        }
                    })
                    .ok();
                }
                Err(err) => {
                    this.update(cx, |this, _cx| {
                        this.persistence.save_state = SaveState::Error(err.into());
                    })
                    .ok();
                }
            }
        })
        .detach();
    }

    pub(super) fn resolve_save_state(
        &self,
        saved_content: &SharedString,
        cx: &mut Context<Self>,
    ) -> SaveState {
        if self.persistence.external_file_conflict.is_some() {
            return SaveState::Conflict;
        }
        if !self.persistence.file_managed_by_app
            && self
                .persistence
                .external_file_base_content
                .as_deref()
                .is_some_and(|base| base != saved_content.as_ref())
        {
            return SaveState::Dirty;
        }
        let current = self.editor.read(cx).value();
        if current == *saved_content {
            SaveState::Saved
        } else {
            SaveState::Dirty
        }
    }
}

#[cfg(test)]
mod tests {
    use super::auto_save_request_is_current;

    #[test]
    fn resolving_a_conflict_invalidates_older_auto_save_requests() {
        assert!(!auto_save_request_is_current(4, 5));
        assert!(auto_save_request_is_current(5, 5));
    }
}
