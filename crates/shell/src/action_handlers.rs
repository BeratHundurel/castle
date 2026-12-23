use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Pixels, Window, px};

use gpui_kit::Focusable as _;
use settings::{AppSettings, CheatsheetView, SettingsDocumentView};
use workspace::{
    FocusSidebarSearchAction, ImportFileAction, ImportFolderProjectAction, NewProjectAction,
};

use super::AppShell;

impl AppShell {
    pub(crate) fn on_new_tab_action(
        &mut self,
        _: &super::NewTabAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_close_command_palette_action(window, cx);
        self.new_tab(window, cx);
    }

    pub(crate) fn on_close_active_tab_action(
        &mut self,
        _: &super::CloseActiveTabAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.on_close_command_palette_action(window, cx);
        let active_tab_index = self.tabs.active_tab_index;
        self.close_tab(active_tab_index, window, cx);
    }

    pub(crate) fn on_new_note_action(
        &mut self,
        _: &super::NewNoteAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_close_command_palette_action(window, cx);
        self.create_note(self.workspace.active_project_id, window, cx);
    }

    pub(crate) fn on_new_board_action(
        &mut self,
        _: &super::NewBoardAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_close_command_palette_action(window, cx);
        self.create_board(self.workspace.active_project_id, window, cx);
    }

    pub(crate) fn on_focus_sidebar_search_action(
        &mut self,
        _: &FocusSidebarSearchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_close_command_palette_action(window, cx);
        if self.sidebar.read(cx).is_collapsed() {
            self.set_sidebar_visible(true, cx);
        }
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.focus_search(window, cx));
    }

    pub(crate) fn on_new_project_action(
        &mut self,
        _: &NewProjectAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_close_command_palette_action(window, cx);
        if self.sidebar.read(cx).is_collapsed() {
            self.set_sidebar_visible(true, cx);
        }
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.start_adding_project(window, cx));
    }

    pub(crate) fn on_import_file_action(
        &mut self,
        _: &ImportFileAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_close_command_palette_action(window, cx);
        self.import_file(window, cx);
    }

    pub(crate) fn on_import_folder_project_action(
        &mut self,
        _: &ImportFolderProjectAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.on_close_command_palette_action(window, cx);
        if self.sidebar.read(cx).is_collapsed() {
            self.set_sidebar_visible(true, cx);
        }
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.add_folder_project(window, cx));
    }

    pub(crate) fn on_command_palette_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.command_palette.update(cx, |palette, cx| {
            palette.set_active_project(self.workspace.active_project_id);
            palette.open_commands(window, cx);
        });
        self.refresh_workspace(cx);
    }

    pub(crate) fn open_workspace_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_palette
            .update(cx, |palette, cx| palette.open_workspace_search(window, cx));
    }

    pub(crate) fn open_theme_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_palette
            .update(cx, |palette, cx| palette.open_theme_switcher(window, cx));
    }

    pub(crate) fn on_close_command_palette_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.command_palette
            .update(cx, |palette, cx| palette.close(window, cx));
    }

    pub(crate) fn select_prev_command_palette_item(&mut self, cx: &mut Context<Self>) {
        self.command_palette
            .update(cx, |palette, cx| palette.select_previous(cx));
    }

    pub(crate) fn select_next_command_palette_item(&mut self, cx: &mut Context<Self>) {
        self.command_palette
            .update(cx, |palette, cx| palette.select_next(cx));
    }

    pub(crate) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_view
            .update(cx, |settings, cx| settings.open(window, cx));
    }

    pub(crate) fn open_settings_document(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self
            .tabs
            .open_tabs
            .iter()
            .position(|tab| matches!(&tab.kind, super::OpenTabKind::Settings { .. }))
        {
            self.activate_tab(index, window, cx);
            return;
        }

        let view = SettingsDocumentView::view(window, cx);
        Self::observe_settings_document(&view, window, cx);
        self.replace_or_push_active(
            super::OpenTabKind::Settings { view },
            "Settings".into(),
            window,
            cx,
        );
    }

    pub(crate) fn open_cheatsheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.on_close_command_palette_action(window, cx);
        if let Some(index) = self.tabs.open_tabs.iter().position(|tab| {
            matches!(
                &tab.kind,
                super::OpenTabKind::Cheatsheet { .. }
                    | super::OpenTabKind::Restored(settings::StoredTab::Cheatsheet)
            )
        }) {
            self.activate_tab(index, window, cx);
            return;
        }

        self.cancel_pending_board_open();
        let view = CheatsheetView::view((self.shortcuts)(cx), window, cx);
        self.replace_or_push_active(
            super::OpenTabKind::Cheatsheet { view: view.clone() },
            "Cheatsheet".into(),
            window,
            cx,
        );
        view.focus_handle(cx).focus(window, cx);
    }

    pub(crate) fn open_board_template_picker(
        &mut self,
        project_id: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project_name = project_id.and_then(|project_id| {
            self.workspace
                .projects
                .iter()
                .find(|project| project.id == project_id)
                .map(|project| project.name.clone())
        });
        self.board_template_picker.update(cx, |picker, cx| {
            picker.open(project_id, project_name, window, cx);
        });
    }

    pub(super) fn on_toggle_sidebar_action(&mut self, _: &Window, cx: &mut Context<Self>) {
        let visible = self.sidebar.read(cx).is_collapsed();
        self.set_sidebar_visible(visible, cx);
    }

    pub(crate) fn set_sidebar_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_collapsed(!visible, cx));
        AppSettings::set_show_sidebar(visible, cx);
        cx.notify();
    }

    pub(super) fn sync_sidebar_with_window_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        let window_is_narrow = width <= px(super::SIDEBAR_AUTO_COLLAPSE_WIDTH);
        if window_is_narrow == self.window_is_narrow {
            return;
        }

        self.window_is_narrow = window_is_narrow;
        let visible = !window_is_narrow && AppSettings::show_sidebar(cx);
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_collapsed(!visible, cx));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        AppShell, CycleNextTab, OpenCheatsheetAction, OpenTabKind, test_shell_integration,
    };
    use command_palette::CommandPaletteAction;
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{Focusable as _, KeyBinding, TestAppContext, VisualTestContext};
    use settings::{AppSettings, StoredTab};

    fn tab_into_settings_sidebar(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let sidebar = gpui_kit::ElementId::from("settings-sidebar");
            assert!(
                gpui_kit::base::test_support::snapshots(window)
                    .iter()
                    .any(|snapshot| {
                        snapshot.focused() == Some(true)
                            && snapshot.role() == Some(gpui_kit::Role::Tree)
                            && snapshot.path().contains(&sidebar)
                    }),
                "Tab from Settings Search should reach the section navigation"
            );
            assert!(
                gpui_kit::base::active_focus_trap(window, cx)
                    .is_some_and(|trap| trap.contains_focused(window, cx))
            );
        });
    }

    #[gpui_kit::test]
    fn cheatsheet_shortcut_and_palette_share_a_persistent_regular_tab(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Runtime::new().expect("test runtime");
        let _guard = runtime.enter();
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().expect("isolated workspace");
        let store = runtime
            .block_on(storage::Store::connect(
                storage::StoreOptions::new("sqlite::memory:").connection_pool(1, 1),
            ))
            .expect("test store");
        let mut shell = None;
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.bind_keys(document_editor::action::vim_key_bindings());
            cx.set_global(AppSettings::load(directory.path()));
            cx.set_global(runtime::AppRuntime::new(
                store,
                directory.path().to_path_buf(),
            ));
            cx.bind_keys([
                KeyBinding::new("f1", OpenCheatsheetAction, Some("AppShell")),
                KeyBinding::new("ctrl-p", CommandPaletteAction, Some("AppShell")),
                KeyBinding::new("ctrl-tab", CycleNextTab, Some("AppShell")),
            ]);
        });
        let window = cx.add_window(|window, cx| {
            let view = AppShell::view(window, test_shell_integration(), cx);
            view.focus_handle(cx).focus(window, cx);
            shell = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let shell = shell.expect("shell exists");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_keystrokes("f1");
        let cheatsheet = shell.read_with(&cx, |shell, cx| {
            assert_eq!(shell.tabs.open_tabs.len(), 1);
            let OpenTabKind::Cheatsheet { view } = &shell.tabs.open_tabs[0].kind else {
                panic!("F1 should open the cheatsheet in place of the empty Home tab");
            };
            assert_eq!(
                AppSettings::tab_session(cx).tabs,
                vec![StoredTab::Cheatsheet]
            );
            view.clone()
        });
        cx.update(|window, cx| {
            assert!(cheatsheet.focus_handle(cx).is_focused(window));
            assert!(!window.has_active_dialog(cx));
            shell.update(cx, |shell, cx| shell.new_tab(window, cx));
        });
        cx.simulate_keystrokes("ctrl-p");
        cx.simulate_input("cheatsheet");
        cx.simulate_keystrokes("enter");
        shell.read_with(&cx, |shell, cx| {
            assert!(!shell.command_palette.read(cx).is_open());
            assert_eq!(shell.tabs.open_tabs.len(), 2);
            assert_eq!(shell.tabs.active_tab_index, 0);
            let OpenTabKind::Cheatsheet { view } = &shell.tabs.open_tabs[0].kind else {
                panic!("the palette should activate the existing cheatsheet tab");
            };
            assert_eq!(view.entity_id(), cheatsheet.entity_id());
        });
        cx.update(|window, cx| assert!(cheatsheet.focus_handle(cx).is_focused(window)));
        cx.simulate_keystrokes("ctrl-tab");
        shell.read_with(&cx, |shell, _| assert_eq!(shell.tabs.active_tab_index, 1));
        cx.simulate_keystrokes("ctrl-p f1");
        shell.read_with(&cx, |shell, cx| {
            assert!(!shell.command_palette.read(cx).is_open())
        });
        cx.update(|window, cx| {
            assert!(cheatsheet.focus_handle(cx).is_focused(window));
            let restored = AppShell::view(window, test_shell_integration(), cx);
            assert!(matches!(
                restored.read(cx).tabs.open_tabs[0].kind,
                OpenTabKind::Cheatsheet { .. }
            ));
            assert_eq!(restored.read(cx).tabs.active_tab_index, 0);
            shell.update(cx, |shell, cx| shell.close_tab(0, window, cx));
            assert_eq!(shell.read(cx).tabs.open_tabs.len(), 1);
            assert!(matches!(
                shell.read(cx).tabs.open_tabs[0].kind,
                OpenTabKind::Chooser
            ));
            assert_eq!(AppSettings::tab_session(cx).tabs, vec![StoredTab::Chooser]);
        });
    }

    #[gpui_kit::test]
    fn settings_tab_focus_stays_in_dialog_and_escape_restores_editor(cx: &mut TestAppContext) {
        let runtime = tokio::runtime::Runtime::new().expect("test runtime");
        let _guard = runtime.enter();
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().expect("isolated workspace");
        let store = runtime
            .block_on(storage::Store::connect(
                storage::StoreOptions::new("sqlite::memory:").connection_pool(1, 1),
            ))
            .expect("test store");
        let note = runtime
            .block_on(store.create_note(storage::workspace::api::CreateNoteInput {
                title: "Escape focus test".into(),
                content: "Editor focus is restored after Settings closes.".into(),
                project_id: None,
            }))
            .expect("test note");
        let mut shell_entity = None;
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_global(AppSettings::load(directory.path()));
            AppSettings::set_show_sidebar(true, cx);
            AppSettings::set_start_at_login(true, cx);
            AppSettings::set_editor_vim_mode(true, cx);
            cx.set_global(runtime::AppRuntime::new(
                store,
                directory.path().to_path_buf(),
            ));
        });
        let window = cx.add_window(|window, cx| {
            let shell = AppShell::view(window, test_shell_integration(), cx);
            shell_entity = Some(shell.clone());
            shell.update(cx, |shell, cx| {
                shell.open_note_tab(note.id as u32, None, note.title.clone().into(), window, cx);
            });
            gpui_kit::component::Root::new(shell, window, cx)
        });
        let shell = shell_entity.expect("shell exists");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(1100.), gpui_kit::px(760.)));
        cx.run_until_parked();

        let editor = shell.read_with(&cx, |shell, _| {
            let Some(tab) = shell.tabs.open_tabs.iter().find(|tab| {
                matches!(
                    &tab.kind,
                    OpenTabKind::Note { note_id, .. } if *note_id == note.id as u32
                )
            }) else {
                panic!("the test note should be open in an editor tab");
            };
            let OpenTabKind::Note { view, .. } = &tab.kind else {
                unreachable!();
            };
            view.clone()
        });
        let settings = shell.read_with(&cx, |shell, _| shell.settings_view.clone());

        cx.update(|window, cx| {
            editor.focus_handle(cx).focus(window, cx);
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("i");
        cx.run_until_parked();
        let editor_focus_handle = cx.update(|window, cx| {
            let handle = editor.focus_handle(cx);
            assert!(handle.is_focused(window));
            handle
        });

        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_settings(window, cx));
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("dialog-layer").is_some());
        cx.update(|window, cx| {
            assert!(
                window.simulate_next_frame(cx) > 0,
                "the Settings focus request should run after Kit mounts its dialog host"
            );
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();

        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            let trap = gpui_kit::base::active_focus_trap(window, cx)
                .expect("Settings should install the Kit dialog focus trap");
            assert!(
                trap.contains_focused(window, cx),
                "opening Settings should move focus into the modal"
            );
            assert!(!editor.focus_handle(cx).is_focused(window));
        });

        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let input = window
                .focused_input(cx)
                .expect("Tab from the Settings focus scope should reach its Search input");
            assert!(input.value(cx).is_empty());
            assert!(
                gpui_kit::base::active_focus_trap(window, cx)
                    .is_some_and(|trap| trap.contains_focused(window, cx))
            );
        });

        cx.simulate_input("Start");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let input = window
                .focused_input(cx)
                .expect("the Settings Search input should retain focus while typing");
            assert_eq!(input.value(cx), "Start");
        });

        tab_into_settings_sidebar(&mut cx);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, _cx| {
            let reset = window
                .try_find("reset")
                .expect("the changed startup preference should expose Reset All");
            assert!(reset.visible());
            assert_eq!(reset.focused(), Some(true));
        });

        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let switch = window
                .try_find("settings-start-at-login")
                .expect("the filtered Start Castle at Login setting should render its switch");
            assert!(switch.visible());
            assert_eq!(switch.checked(), Some(true));
            assert_eq!(switch.focused(), Some(true));
            assert!(
                gpui_kit::base::active_focus_trap(window, cx)
                    .is_some_and(|trap| trap.contains_focused(window, cx))
            );
        });

        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.press("space", cx);
        });
        cx.run_until_parked();
        assert!(!cx.update(|_, cx| AppSettings::start_at_login(cx)));
        cx.update(|window, cx| {
            assert_eq!(
                window
                    .try_find("settings-start-at-login")
                    .and_then(|switch| switch.checked()),
                Some(false),
                "Space should toggle Start Castle at Login from on to off"
            );
            assert!(
                window.try_find("reset").is_none(),
                "Reset All should disappear when the startup preference returns to its default"
            );
            assert_eq!(
                window
                    .try_find("settings-start-at-login")
                    .and_then(|switch| switch.focused()),
                Some(true),
                "toggling the switch off should retain focus on that switch"
            );
            assert!(
                gpui_kit::base::active_focus_trap(window, cx)
                    .is_some_and(|trap| trap.contains_focused(window, cx))
            );
        });

        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            assert!(
                gpui_kit::base::active_focus_trap(window, cx)
                    .is_some_and(|trap| trap.contains_focused(window, cx)),
                "Tab after Space removes the focused Reset All button must stay within Settings"
            );
            assert!(!editor.focus_handle(cx).is_focused(window));
        });

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(
                !window.has_active_dialog(cx),
                "Escape from within Settings should close its active dialog"
            );
            assert!(
                editor.focus_handle(cx).is_focused(window),
                "closing Settings should restore focus to the editor that opened it"
            );
        });
        editor.read_with(&cx, |editor, cx| {
            assert_eq!(
                editor.loaded_content(cx).as_deref(),
                Some("Editor focus is restored after Settings closes."),
                "Settings keyboard handling should not alter the note contents"
            );
        });
        settings.read_with(&cx, |settings, _| {
            assert!(
                !settings.is_dialog_open(),
                "the Settings view state should match the closed modal"
            );
        });

        cx.update(|window, cx| {
            window.dispatch_action(
                Box::new(document_editor::action::VimKeyAction(
                    document_editor::action::VimKey::Insert,
                )),
                cx,
            );
        });
        cx.run_until_parked();
        editor.read_with(&cx, |editor, cx| {
            assert_eq!(
                editor.loaded_content(cx).as_deref(),
                Some("Editor focus is restored after Settings closes."),
                "the fallback phase should begin in Vim Insert mode"
            );
        });
        cx.simulate_input("x");
        cx.run_until_parked();
        editor.read_with(&cx, |editor, cx| {
            let content = editor
                .loaded_content(cx)
                .expect("editor contents are loaded");
            assert_eq!(
                content.chars().count(),
                "Editor focus is restored after Settings closes."
                    .chars()
                    .count()
                    + 1,
                "a text input should insert before Settings reopens"
            );
        });
        cx.simulate_keystrokes("backspace");
        cx.run_until_parked();
        editor.read_with(&cx, |editor, cx| {
            assert_eq!(
                editor.loaded_content(cx).as_deref(),
                Some("Editor focus is restored after Settings closes.")
            );
        });

        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_settings(window, cx));
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            editor_focus_handle.focus(window, cx);
            window.draw(cx).clear(cx);
            assert!(
                editor_focus_handle.is_focused(window),
                "the fallback phase should force focus back into the editor while Settings remains open"
            );
            assert!(gpui_kit::base::active_focus_trap(window, cx).is_none());
        });

        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert!(
                editor.focus_handle(cx).contains_focused(window, cx),
                "the fallback close should restore focus into the editor"
            );
        });
        editor.read_with(&cx, |editor, cx| {
            assert_eq!(
                editor.loaded_content(cx).as_deref(),
                Some("Editor focus is restored after Settings closes."),
                "captured Escape should not apply Vim's Insert-to-Normal transition"
            );
        });
        cx.simulate_input("x");
        cx.run_until_parked();
        editor.read_with(&cx, |editor, cx| {
            let content = editor
                .loaded_content(cx)
                .expect("editor contents are loaded");
            assert_eq!(
                content.chars().count(),
                "Editor focus is restored after Settings closes."
                    .chars()
                    .count()
                    + 1
            );
        });
        cx.simulate_keystrokes("backspace");
        cx.run_until_parked();
        editor.read_with(&cx, |editor, cx| {
            assert_eq!(
                editor.loaded_content(cx).as_deref(),
                Some("Editor focus is restored after Settings closes.")
            );
        });

        cx.update(|_, cx| AppSettings::set_start_at_login(true, cx));
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_settings(window, cx));
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Start");
        cx.run_until_parked();
        tab_into_settings_sidebar(&mut cx);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, _cx| {
            let reset = window
                .try_find("reset")
                .expect("the startup preference should expose Reset All before immediate Escape");
            assert_eq!(reset.focused(), Some(true));
        });
        cx.update(|window, cx| window.press("space", cx));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(
                !window.has_active_dialog(cx),
                "Escape immediately after Reset All removes its focused button should close Settings"
            );
            assert!(
                editor.focus_handle(cx).contains_focused(window, cx),
                "immediate Escape after Reset All should restore focus to the editor"
            );
        });

        cx.update(|_, cx| AppSettings::set_start_at_login(true, cx));
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| shell.open_settings(window, cx));
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a");
        cx.simulate_input("Start");
        cx.run_until_parked();
        tab_into_settings_sidebar(&mut cx);
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert_eq!(
                window.try_find("reset").and_then(|reset| reset.focused()),
                Some(true)
            );
            window.press("space", cx);
        });
        cx.run_until_parked();
        assert!(!cx.update(|_, cx| AppSettings::start_at_login(cx)));
        cx.update(|window, cx| {
            assert!(window.try_find("reset").is_none());
            assert!(
                gpui_kit::base::active_focus_trap(window, cx)
                    .is_some_and(|trap| trap.contains_focused(window, cx)),
                "resetting the startup preference must keep focus inside Settings"
            );
        });
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(
                gpui_kit::base::active_focus_trap(window, cx)
                    .is_some_and(|trap| trap.contains_focused(window, cx)),
                "Tab after Reset All disappears must stay inside Settings"
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(
                window.has_active_dialog(cx),
                "Escape in a non-empty Settings search should clear the query first"
            );
            let input = window
                .focused_input(cx)
                .expect("clearing the Settings search should keep focus in it");
            assert!(input.value(cx).is_empty());
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| assert!(!window.has_active_dialog(cx)));

        cx.update(|window, cx| {
            editor_focus_handle.focus(window, cx);
            shell.update(cx, |shell, cx| shell.open_settings(window, cx));
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(window.has_active_dialog(cx));
            assert!(settings.read(cx).is_dialog_open());
            assert!(
                window.simulate_next_frame(cx) > 0,
                "the Settings footer should be mounted before clicking its transition action"
            );
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("settings-open-file").is_some(),
            "the Open settings file action should be visible before clicking it"
        );
        cx.update(|window, cx| window.click("settings-open-file", cx));
        cx.run_until_parked();
        cx.update(|window, cx| {
            assert!(
                !window.has_active_dialog(cx),
                "the Settings-owned Open settings file action should close its dialog"
            );
            assert!(
                !settings.read(cx).is_dialog_open(),
                "the Settings view should clear its owner state before opening the next action"
            );
        });
        editor.read_with(&cx, |editor, cx| {
            assert_eq!(
                editor.loaded_content(cx).as_deref(),
                Some("Editor focus is restored after Settings closes."),
                "the Settings transition should leave the note contents unchanged"
            );
        });
    }
}
