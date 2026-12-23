use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{Context, SharedString, Window};
use runtime::AppRuntime;
use settings::AppSettings;
use storage::workspace::search;

use crate::{
    CommandPaletteEvent, CommandPaletteMode, CommandPaletteView, PaletteCommand, PaletteCommandKind,
};

const WORKSPACE_SEARCH_DEBOUNCE: Duration = Duration::from_millis(80);

impl CommandPaletteView {
    pub fn open_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.mode = CommandPaletteMode::Commands;
        self.reset_query("Type a command", window, cx);
        cx.notify();
    }

    pub fn open_workspace_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.mode = CommandPaletteMode::Search;
        self.search_results.clear();
        self.search_loading = true;
        self.search_error = None;
        self.search_preview_scroll_pending.set(true);
        self.reset_query("Search notes, boards, cards, and entries", window, cx);
        self.ensure_workspace_search_index(cx);
        cx.notify();
    }

    pub fn open_theme_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.mode = CommandPaletteMode::Themes;
        self.query.clear();
        self.clear_search_preview(cx);
        self.cancel_search();
        self.selected_index = self
            .filtered_theme_names(cx)
            .iter()
            .position(|name| name == cx.theme().theme_name())
            .unwrap_or(0);
        self.scroll_handle.scroll_to_item(self.selected_index);
        self.suppress_input_event = true;
        self.input.update(cx, |input, cx| {
            input.set_placeholder("Search themes", window, cx);
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.suppress_input_event = false;
        cx.notify();
    }

    pub fn close(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }

        self.open = false;
        self.mode = CommandPaletteMode::Commands;
        self.query.clear();
        self.cancel_search();
        self.search_results.clear();
        self.search_loading = false;
        self.search_error = None;
        self.selected_index = 0;
        self.clear_search_preview(cx);
        self.scroll_handle.scroll_to_item(0);
        cx.emit(CommandPaletteEvent::Closed);
        cx.notify();
    }

    pub fn execute_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }

        match self.mode {
            CommandPaletteMode::Commands => {
                let commands = self.command_palette_commands();
                if let Some(command) = commands
                    .get(self.selected_index.min(commands.len().saturating_sub(1)))
                    .cloned()
                {
                    self.execute_palette_command(command, window, cx);
                }
            }
            CommandPaletteMode::Themes => {
                let themes = self.filtered_theme_names(cx);
                if let Some(theme_name) = themes
                    .get(self.selected_index.min(themes.len().saturating_sub(1)))
                    .cloned()
                {
                    self.apply_theme(&theme_name, cx);
                    self.close(window, cx);
                }
            }
            CommandPaletteMode::Search => {
                if self.search_loading {
                    return;
                }

                if let Some(result) = self
                    .search_results
                    .get(
                        self.selected_index
                            .min(self.search_results.len().saturating_sub(1)),
                    )
                    .cloned()
                {
                    self.open_search_result(result, window, cx);
                }
            }
        }
    }

    pub fn select_previous(&mut self, cx: &mut Context<Self>) {
        self.move_selection(-1, cx);
    }

    pub fn select_next(&mut self, cx: &mut Context<Self>) {
        self.move_selection(1, cx);
    }

    pub(super) fn execute_palette_command(
        &mut self,
        command: PaletteCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let event = match command.kind {
            PaletteCommandKind::OpenCalendar => CommandPaletteEvent::OpenCalendar,
            PaletteCommandKind::OpenNote {
                note_id,
                project_id,
                title,
            } => CommandPaletteEvent::OpenNote {
                note_id,
                project_id,
                title,
            },
            PaletteCommandKind::OpenBoard {
                board_id,
                project_id,
                title,
            } => CommandPaletteEvent::OpenBoard {
                board_id,
                project_id,
                title,
            },
            PaletteCommandKind::NewNote { project_id, title } => {
                CommandPaletteEvent::NewNote { project_id, title }
            }
            PaletteCommandKind::NewBoard { project_id, title } => {
                CommandPaletteEvent::NewBoard { project_id, title }
            }
            PaletteCommandKind::OpenFile => CommandPaletteEvent::OpenFile,
            PaletteCommandKind::ImportWorkspace => CommandPaletteEvent::ImportWorkspace,
            PaletteCommandKind::ExportWorkspace => CommandPaletteEvent::ExportWorkspace,
            PaletteCommandKind::NewTab => CommandPaletteEvent::NewTab,
            PaletteCommandKind::CloseAllTabs => CommandPaletteEvent::CloseAllTabs,
            PaletteCommandKind::OpenSettings => CommandPaletteEvent::OpenSettings,
            PaletteCommandKind::OpenSettingsFile => CommandPaletteEvent::OpenSettingsFile,
            PaletteCommandKind::SetupMcp => CommandPaletteEvent::SetupMcp,
            PaletteCommandKind::OpenCheatsheet => CommandPaletteEvent::OpenCheatsheet,
            PaletteCommandKind::CreateCardFromSelection => {
                CommandPaletteEvent::CreateCardFromSelection
            }
            PaletteCommandKind::InsertBoardView => CommandPaletteEvent::InsertBoardView,
            PaletteCommandKind::SwitchTheme => {
                self.open_theme_switcher(window, cx);
                return;
            }
            PaletteCommandKind::SearchWorkspace => {
                self.open_workspace_search(window, cx);
                return;
            }
        };

        self.close(window, cx);
        cx.emit(event);
    }

    pub(super) fn run_workspace_search(&mut self, cx: &mut Context<Self>) {
        let query = self.query.trim().to_string();
        self.search_generation = self.search_generation.saturating_add(1);
        let generation = self.search_generation;
        self.search_debounce_task = None;
        if query.is_empty() {
            self.search_loading = false;
            self.search_error = None;
            self.search_results.clear();
            self.search_preview_scroll_pending.set(true);
            self.refresh_search_preview(cx);
            return;
        }

        self.search_loading = true;
        self.search_error = None;
        self.refresh_search_preview(cx);
        if self.search_index_build_task.is_some() {
            return;
        }

        let app_runtime = cx.global::<AppRuntime>().clone();
        self.search_debounce_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(WORKSPACE_SEARCH_DEBOUNCE)
                .await;
            let result = app_runtime
                .spawn_store(cx.background_executor(), move |store| async move {
                    search::search_workspace(&store, &query, 20).await
                })
                .await;

            this.update(cx, |this, cx| {
                if this.mode != CommandPaletteMode::Search || this.search_generation != generation {
                    return;
                }

                this.search_debounce_task = None;
                this.search_loading = false;
                match result {
                    Ok(Ok(results)) => {
                        this.search_results = results;
                        this.search_error = None;
                        this.search_preview_scroll_pending.set(true);
                        this.refresh_search_preview(cx);
                    }
                    Ok(Err(err)) => {
                        this.search_results.clear();
                        this.search_error =
                            Some(SharedString::from(format!("Search failed: {err}")));
                        this.refresh_search_preview(cx);
                    }
                    Err(err) => {
                        this.search_results.clear();
                        this.search_error = Some(SharedString::from(format!(
                            "Workspace search task failed: {err}"
                        )));
                        this.refresh_search_preview(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn ensure_workspace_search_index(&mut self, cx: &mut Context<Self>) -> bool {
        if self.search_index_build_task.is_some() {
            return false;
        }

        let app_runtime = cx.global::<AppRuntime>().clone();
        self.search_index_build_task = Some(cx.spawn(async move |this, cx| {
            let result = app_runtime
                .spawn_store(cx.background_executor(), |store| async move {
                    search::ensure_search_index(&store).await
                })
                .await;

            this.update(cx, |this, cx| {
                this.search_index_build_task = None;
                if !this.open || this.mode != CommandPaletteMode::Search {
                    return;
                }

                match result {
                    Ok(Ok(_)) => {
                        this.search_error = None;
                        this.run_workspace_search(cx);
                    }
                    Ok(Err(err)) => {
                        this.search_loading = false;
                        this.search_results.clear();
                        this.search_error =
                            Some(SharedString::from(format!("Search index failed: {err}")));
                        cx.notify();
                    }
                    Err(err) => {
                        this.search_loading = false;
                        this.search_results.clear();
                        this.search_error = Some(SharedString::from(format!(
                            "Search index task failed: {err}"
                        )));
                        cx.notify();
                    }
                }
            })
            .ok();
        }));
        true
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        if self.mode == CommandPaletteMode::Search && self.search_loading {
            return;
        }

        let len = match self.mode {
            CommandPaletteMode::Commands => self.command_palette_commands().len(),
            CommandPaletteMode::Themes => self.filtered_theme_names(cx).len(),
            CommandPaletteMode::Search => self.search_results.len(),
        };
        if len == 0 {
            self.selected_index = 0;
            cx.notify();
            return;
        }

        let current = self.selected_index.min(len.saturating_sub(1));
        self.selected_index = if delta.is_negative() {
            current.checked_sub(1).unwrap_or(len - 1)
        } else {
            (current + 1) % len
        };
        if self.mode == CommandPaletteMode::Search {
            self.search_preview_scroll_pending.set(true);
            self.refresh_search_preview(cx);
        }
        self.scroll_handle.scroll_to_item(self.selected_index);

        if self.mode == CommandPaletteMode::Themes
            && let Some(theme_name) = self
                .filtered_theme_names(cx)
                .get(self.selected_index)
                .cloned()
        {
            self.apply_theme(&theme_name, cx);
        }
        cx.notify();
    }

    pub(super) fn open_search_result(
        &mut self,
        result: search::SearchResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.search_loading {
            return;
        }

        self.close(window, cx);
        cx.emit(CommandPaletteEvent::OpenSearchResult(result));
    }

    pub(super) fn apply_theme(&mut self, theme_name: &SharedString, cx: &mut Context<Self>) {
        AppSettings::set_theme_name(theme_name.clone(), cx);
        cx.notify();
    }

    fn reset_query(
        &mut self,
        placeholder: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.query.clear();
        self.cancel_search();
        self.selected_index = 0;
        self.scroll_handle.scroll_to_item(0);
        self.suppress_input_event = true;
        self.input.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx);
            input.set_value("", window, cx);
            input.focus(window, cx);
        });
        self.suppress_input_event = false;
        if self.mode == CommandPaletteMode::Search {
            self.refresh_search_preview(cx);
        } else {
            self.clear_search_preview(cx);
        }
    }

    fn cancel_search(&mut self) {
        self.search_generation = self.search_generation.saturating_add(1);
        self.search_debounce_task = None;
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc, time::Duration};

    use entity::{board, card, entry, note};
    use migration::{Migrator, MigratorTrait};
    use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};

    use super::*;

    fn finish_search(
        palette: &gpui_kit::Entity<CommandPaletteView>,
        cx: &mut gpui_kit::VisualTestContext,
    ) {
        for _ in 0..50 {
            cx.executor().advance_clock(WORKSPACE_SEARCH_DEBOUNCE);
            cx.run_until_parked();
            if !palette.read_with(cx, |palette, _| palette.search_loading) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }

        panic!("workspace search should finish");
    }

    fn draw(cx: &mut gpui_kit::VisualTestContext) {
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
    }

    #[gpui_kit::test]
    fn mcp_setup_is_searchable_and_only_emits_when_selected(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            cx.set_global(gpui_kit::component::Theme::default());
            gpui_kit::init(cx);
        });
        let (palette, cx) = cx.add_window_view(CommandPaletteView::new);
        let invocations = Rc::new(std::cell::Cell::new(0));
        cx.update(|_, cx| {
            let invocations = invocations.clone();
            cx.subscribe(&palette, move |_, event: &CommandPaletteEvent, _| {
                if matches!(event, CommandPaletteEvent::SetupMcp) {
                    invocations.set(invocations.get() + 1);
                }
            })
            .detach();
        });
        let command = palette.update(cx, |palette, _| {
            for query in ["mcp", "codex", "opencode"] {
                palette.query = query.into();
                assert!(
                    palette
                        .command_palette_commands()
                        .iter()
                        .any(|command| command.label == "Setup Castle MCP")
                );
            }
            palette
                .command_palette_commands()
                .into_iter()
                .find(|command| command.label == "Setup Castle MCP")
                .expect("setup command")
        });
        assert_eq!(
            invocations.get(),
            0,
            "listing and filtering must never start setup"
        );
        cx.update(|window, cx| {
            palette.update(cx, |palette, cx| {
                palette.execute_palette_command(command, window, cx)
            })
        });
        cx.run_until_parked();
        assert_eq!(invocations.get(), 1);
        assert!(!palette.read_with(cx, |palette, _| palette.open));
    }

    #[gpui_kit::test]
    fn workspace_search_follows_typing_and_only_opens_current_results(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let runtime = tokio::runtime::Runtime::new().expect("Tokio test runtime should start");
        let _runtime_guard = runtime.enter();
        cx.executor().allow_parking();

        let db = runtime
            .block_on(async {
                let db = Database::connect("sqlite::memory:").await?;
                Migrator::up(&db, None).await?;
                note::ActiveModel {
                    title: Set("Search regression note".to_string()),
                    project_id: Set(None),
                    file_path: Set(None),
                    file_managed_by_app: Set(false),
                    cached_content: Set("A searchable needle in the note body".to_string()),
                    file_missing_since: Set(None),
                    created_at: Set(1),
                    updated_at: Set(1),
                    ..Default::default()
                }
                .insert(&db)
                .await?;
                Ok::<_, sea_orm::DbErr>(db)
            })
            .expect("search test database should initialize");
        let app_runtime = AppRuntime::new(Arc::new(db), PathBuf::new());
        let settings_dir = tempfile::tempdir().expect("settings directory should be created");

        let mut palette = None;
        cx.update(|cx| {
            cx.set_global(gpui_kit::component::Theme::default());
            gpui_kit::init(cx);
            cx.set_global(AppSettings::load(settings_dir.path()));
            cx.set_global(app_runtime);
        });
        let window = cx.add_window(|window, cx| {
            let view = CommandPaletteView::view(window, cx);
            palette = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let palette = palette.expect("command palette should exist");
        let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(800.)));

        let opened_results = Rc::new(RefCell::new(Vec::new()));
        cx.update(|_, cx| {
            let opened_results = opened_results.clone();
            cx.subscribe(&palette, move |_, event: &CommandPaletteEvent, _| {
                if let CommandPaletteEvent::OpenSearchResult(result) = event {
                    opened_results.borrow_mut().push(result.clone());
                }
            })
            .detach();
        });

        cx.update(|window, cx| {
            palette.update(cx, |palette, cx| {
                palette.open_workspace_search(window, cx);
                assert!(palette.search_index_build_task.is_some());
                palette.close(window, cx);
                palette.open_workspace_search(window, cx);
                assert!(palette.search_index_build_task.is_some());
            });
        });
        cx.simulate_input("needle");
        palette.read_with(&cx, |palette, _| {
            assert!(palette.search_index_build_task.is_some());
            assert!(palette.search_debounce_task.is_none());
            assert!(palette.search_loading);
        });
        finish_search(&palette, &mut cx);

        draw(&mut cx);
        assert!(cx.debug_bounds("search-result-preview-content").is_some());
        assert!(cx.debug_bounds("search-result-count").is_some());
        palette.read_with(&cx, |palette, _| {
            assert_eq!(palette.query, "needle");
            assert_eq!(palette.search_results.len(), 1);
            assert_eq!(palette.search_results[0].title, "Search regression note");
            assert!(palette.search_error.is_none());
        });

        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("no-match");
        draw(&mut cx);
        palette.read_with(&cx, |palette, _| {
            assert!(palette.search_loading);
            assert_eq!(palette.search_results.len(), 1);
            assert_eq!(palette.search_results[0].title, "Search regression note");
        });
        assert!(cx.debug_bounds("search-loading").is_none());
        assert!(cx.debug_bounds("search-result-preview-content").is_some());
        assert!(cx.debug_bounds("search-result-count").is_some());

        let stale_result = palette.read_with(&cx, |palette, _| palette.search_results[0].clone());
        cx.update(|window, cx| {
            palette.update(cx, |palette, cx| {
                palette.open_search_result(stale_result, window, cx);
            });
        });
        assert!(palette.read_with(&cx, |palette, _| palette.is_open()));
        assert!(opened_results.borrow().is_empty());

        cx.simulate_keystrokes("enter");
        assert!(palette.read_with(&cx, |palette, _| palette.is_open()));
        assert!(opened_results.borrow().is_empty());
        finish_search(&palette, &mut cx);
        draw(&mut cx);
        assert!(cx.debug_bounds("search-no-results").is_some());
        assert!(cx.debug_bounds("search-result-count").is_some());

        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("---");
        finish_search(&palette, &mut cx);
        draw(&mut cx);
        assert!(cx.debug_bounds("search-no-results").is_some());
        assert!(palette.read_with(&cx, |palette, _| palette.search_results.is_empty()));

        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_keystrokes("backspace");
        draw(&mut cx);
        assert!(cx.debug_bounds("search-empty-query").is_some());
        cx.simulate_keystrokes("enter");
        assert!(palette.read_with(&cx, |palette, _| palette.is_open()));
        assert!(opened_results.borrow().is_empty());

        cx.simulate_input("needle");
        finish_search(&palette, &mut cx);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        palette.read_with(&cx, |palette, _| {
            assert!(!palette.is_open());
        });
        let opened_results = opened_results.borrow();
        assert_eq!(opened_results.len(), 1);
        assert_eq!(opened_results[0].title, "Search regression note");
        assert_eq!(opened_results[0].kind, search::SearchResultKind::Note);
    }

    #[gpui_kit::test]
    fn workspace_search_shows_card_description_match_after_open_and_typing(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let runtime = tokio::runtime::Runtime::new().expect("Tokio test runtime should start");
        let _runtime_guard = runtime.enter();
        cx.executor().allow_parking();

        let db = runtime
            .block_on(async {
                let db = Database::connect("sqlite::memory:").await?;
                Migrator::up(&db, None).await?;
                board::ActiveModel {
                    id: Set(7),
                    title: Set("Creative work".to_string()),
                    ..Default::default()
                }
                .insert(&db)
                .await?;
                card::ActiveModel {
                    id: Set(1),
                    title: Set("Ideas".to_string()),
                    board_id: Set(7),
                    position: Set(0),
                    ..Default::default()
                }
                .insert(&db)
                .await?;
                entry::ActiveModel {
                    id: Set(24),
                    title: Set("Drawing Board".to_string()),
                    description: Set(test_support::fixtures::DRAWING_BOARD_DESCRIPTION
                        .trim_end()
                        .to_string()),
                    card_id: Set(1),
                    position: Set(0),
                    due_on: Set(Some("2026-09-30".to_string())),
                    reminder_enabled: Set(true),
                    archived: Set(false),
                    ..Default::default()
                }
                .insert(&db)
                .await?;
                Ok::<_, sea_orm::DbErr>(db)
            })
            .expect("card description test database should initialize");
        let app_runtime = AppRuntime::new(Arc::new(db), PathBuf::new());
        let settings_dir = tempfile::tempdir().expect("settings directory should be created");

        let mut palette = None;
        cx.update(|cx| {
            cx.set_global(gpui_kit::component::Theme::default());
            gpui_kit::init(cx);
            cx.set_global(AppSettings::load(settings_dir.path()));
            cx.set_global(app_runtime);
        });
        let window = cx.add_window(|window, cx| {
            let view = CommandPaletteView::view(window, cx);
            palette = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let palette = palette.expect("command palette should exist");
        let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(800.)));

        cx.update(|window, cx| {
            palette.update(cx, |palette, cx| {
                palette.open_workspace_search(window, cx);
                assert!(palette.search_index_build_task.is_some());
            });
        });
        cx.simulate_input("In the future");
        palette.read_with(&cx, |palette, _| {
            assert_eq!(palette.query, "In the future");
            assert!(palette.search_loading);
        });
        finish_search(&palette, &mut cx);
        draw(&mut cx);
        cx.run_until_parked();

        assert!(cx.debug_bounds("search-no-results").is_none());
        assert!(cx.debug_bounds("search-result-count").is_some());
        assert!(cx.debug_bounds("search-result-preview-content").is_some());
        palette.read_with(&cx, |palette, cx| {
            assert!(palette.is_open());
            assert!(palette.mode == CommandPaletteMode::Search);
            assert_eq!(palette.query, "In the future");
            assert_eq!(palette.selected_index, 0);
            assert!(palette.search_error.is_none());
            assert_eq!(palette.search_results.len(), 1);
            let result = &palette.search_results[0];
            assert_eq!(result.kind, search::SearchResultKind::Entry);
            assert_eq!(result.item_id, 24);
            assert_eq!(result.open_id, 7);
            assert_eq!(result.title, "Drawing Board");
            assert_eq!(
                result.parent_title.as_deref(),
                Some("Creative work / Ideas")
            );

            let preview = palette
                .search_preview_text
                .as_ref()
                .expect("the selected card result should have a visible Markdown preview");
            preview.read_with(cx, |state, _| {
                let rendered = state.rendered_text();
                assert!(rendered.as_str().contains("In the future"));
            });
        });

        cx.run_until_parked();
        cx.quit();
        cx.run_until_parked();
    }
}
