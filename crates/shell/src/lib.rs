mod action;
mod action_handlers;
mod board_integration;
mod board_navigation;
mod export;
use board_navigation::{BoardNavigation, StorageCalendarService};
mod home;
mod mcp_setup;
mod render;
mod tabs;
mod workspace;

pub use action::{
    CloseActiveTabAction, CycleNextTab, CyclePrevTab, ExportWorkspaceAction, ImportWorkspaceAction,
    NewBoardAction, NewNoteAction, NewTabAction, OpenCheatsheetAction, OpenSettingsAction,
    ToggleSidebarAction,
};
pub(crate) use action::{CloseAllTabsAction, CloseOtherTabsAction, CloseTabAction};
use gpui_kit::component::{
    ActiveTheme, IconName, Sizable as _, TitleBar, WindowExt as _,
    button::{Button, ButtonVariants as _},
    calendar::CalendarState,
    h_flex,
    input::{
        Escape as InputEscape, InputEvent, InputState, MoveDown as InputMoveDown,
        MoveUp as InputMoveUp,
    },
    menu::ContextMenuExt as _,
    notification::Notification,
    tab::{Tab, TabBar},
    v_flex,
};
use gpui_kit::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement,
    MouseButton, ParentElement, PathPromptOptions, Pixels, Render, ScrollHandle, SharedString,
    Styled, Subscription, Task, Window, div, prelude::FluentBuilder as _, px,
};
use std::{collections::HashMap, rc::Rc, sync::Arc};
use storage::workspace::WorkspaceTitleTarget;

pub use ::workspace::{
    FocusSidebarSearchAction, ImportFileAction, ImportFolderProjectAction, NewProjectAction,
};
use ::workspace::{SidebarEvent, SidebarView};
use board::{BoardTemplatePicker, BoardTemplatePickerEvent, BoardView, BoardViewEvent};
use calendar_ui::{
    CalendarPage, CalendarRoute, CalendarService, CalendarWorkspace, CalendarWorkspaceEvent,
};
pub use calendar_ui::{
    CloseCalendarDetailsAction, OpenCalendarDayAction, SaveCalendarDetailsAction,
    SelectNextCalendarDayAction, SelectNextCalendarWeekAction, SelectPreviousCalendarDayAction,
    SelectPreviousCalendarWeekAction,
};
use command_palette::{CommandPaletteEvent, CommandPaletteView};
use document_editor::{
    DEFAULT_NOTE, DocumentEditorEvent, DocumentEditorView, DocumentKind, SaveState,
    unique_note_path,
};
use settings::{
    AgentAccess, AppSettings, CheatsheetView, SettingsDocumentEvent, SettingsDocumentSaveState,
    SettingsDocumentView, SettingsIntegration, SettingsView, ShortcutReference, StoredTab,
    WorkspaceArchiveActions,
};
use storage::time::unix_timestamp_seconds as now_ts;
use storage::workspace::home::{PlannerTaskGroup, WorkspaceHomeState};
use storage::workspace::trash::{TrashItem, TrashItemKind};

const SIDEBAR_AUTO_COLLAPSE_WIDTH: f32 = 900.;

type UpdateTrayShortcut = Rc<dyn Fn(&str, &mut App)>;
type UpdateQuickCaptureShortcut = Rc<dyn Fn(&str, &mut App)>;
type UpdateStartAtLogin = Rc<dyn Fn(bool) -> Result<(), String>>;
type ShortcutProvider = Rc<dyn Fn(&App) -> Vec<ShortcutReference>>;

#[derive(Clone)]
pub struct ShellIntegration {
    update_tray_shortcut: UpdateTrayShortcut,
    update_quick_capture_shortcut: UpdateQuickCaptureShortcut,
    update_start_at_login: UpdateStartAtLogin,
    shortcuts: ShortcutProvider,
    _agent_access: Arc<dyn AgentAccess>,
    main_window_visibility: tokio::sync::watch::Receiver<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayReleaseState {
    Ready,
    Saving,
    NeedsAttention,
}

impl TrayReleaseState {
    fn with_note_save_state(self, save_state: SaveState) -> Self {
        let next = match save_state {
            SaveState::Saved => Self::Ready,
            SaveState::Dirty | SaveState::Saving => Self::Saving,
            SaveState::Conflict | SaveState::Missing | SaveState::Error(_) => Self::NeedsAttention,
        };
        self.merge(next)
    }

    fn with_settings_save_state(self, save_state: SettingsDocumentSaveState) -> Self {
        let next = match save_state {
            SettingsDocumentSaveState::Saved => Self::Ready,
            SettingsDocumentSaveState::Dirty | SettingsDocumentSaveState::Saving => Self::Saving,
            SettingsDocumentSaveState::Error(_) => Self::NeedsAttention,
        };
        self.merge(next)
    }

    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::NeedsAttention, _) | (_, Self::NeedsAttention) => Self::NeedsAttention,
            (Self::Saving, _) | (_, Self::Saving) => Self::Saving,
            _ => Self::Ready,
        }
    }
}

#[cfg(test)]
mod tray_release_tests {
    use super::*;

    #[test]
    fn errors_block_release_even_when_other_editors_are_still_saving() {
        assert_eq!(
            TrayReleaseState::Saving.with_note_save_state(SaveState::Error("disk full".into())),
            TrayReleaseState::NeedsAttention
        );
        assert_eq!(
            TrayReleaseState::NeedsAttention
                .with_settings_save_state(SettingsDocumentSaveState::Saved),
            TrayReleaseState::NeedsAttention
        );
        assert_eq!(
            TrayReleaseState::Ready.with_note_save_state(SaveState::Missing),
            TrayReleaseState::NeedsAttention
        );
    }
}

impl ShellIntegration {
    pub fn new(
        update_tray_shortcut: impl Fn(&str, &mut App) + 'static,
        update_quick_capture_shortcut: impl Fn(&str, &mut App) + 'static,
        update_start_at_login: impl Fn(bool) -> Result<(), String> + 'static,
        shortcuts: impl Fn(&App) -> Vec<ShortcutReference> + 'static,
        main_window_visibility: tokio::sync::watch::Receiver<bool>,
        agent_access: Arc<dyn AgentAccess>,
    ) -> Self {
        Self {
            update_tray_shortcut: Rc::new(update_tray_shortcut),
            update_quick_capture_shortcut: Rc::new(update_quick_capture_shortcut),
            update_start_at_login: Rc::new(update_start_at_login),
            shortcuts: Rc::new(shortcuts),
            _agent_access: agent_access,
            main_window_visibility,
        }
    }
}

#[cfg(test)]
struct TestAgentAccess;

#[cfg(test)]
impl AgentAccess for TestAgentAccess {
    fn status(&self) -> Result<settings::AgentAccessAvailability, String> {
        Ok(settings::AgentAccessAvailability::ServerUnavailable)
    }

    fn set_enabled(&self, _enabled: bool) -> Result<settings::AgentAccessAvailability, String> {
        Ok(settings::AgentAccessAvailability::ServerUnavailable)
    }
}

#[cfg(test)]
fn test_shell_integration() -> ShellIntegration {
    let (_visibility_sender, main_window_visibility) = tokio::sync::watch::channel(true);
    ShellIntegration::new(
        |_, _| {},
        |_, _| {},
        |_| Ok(()),
        |_| Vec::new(),
        main_window_visibility,
        Arc::new(TestAgentAccess),
    )
}

struct OpenTab {
    id: u64,
    title: SharedString,
    kind: OpenTabKind,
}

enum OpenTabKind {
    Restored(StoredTab),
    Chooser,
    Calendar {
        workspace: Entity<CalendarWorkspace>,
        view: Entity<CalendarPage>,
    },
    Trash,
    Board {
        board_id: u32,
        project_id: Option<u32>,
        view: Entity<BoardView>,
        navigation: Entity<BoardNavigation>,
    },
    Note {
        note_id: u32,
        project_id: Option<u32>,
        view: Entity<DocumentEditorView>,
    },
    Settings {
        view: Entity<SettingsDocumentView>,
    },
    Cheatsheet {
        view: Entity<CheatsheetView>,
    },
}

struct PendingWorkspaceTitleSave {
    generation: u64,
    title: String,
}

struct PendingBoardOpen {
    board_id: u32,
    view: Entity<BoardView>,
    tab_id: u64,
    replaced_chooser_id: Option<u64>,
}

#[derive(Clone)]
pub(crate) struct ProjectChoice {
    pub(crate) id: u32,
    pub(crate) name: SharedString,
}

#[derive(Clone)]
pub(crate) struct BoardChoice {
    pub(crate) id: u32,
    pub(crate) title: SharedString,
    pub(crate) project_id: Option<u32>,
    pub(crate) project_name: Option<SharedString>,
}

#[derive(Clone)]
pub(crate) struct NoteChoice {
    pub(crate) id: u32,
    pub(crate) title: SharedString,
    pub(crate) project_id: Option<u32>,
    pub(crate) project_name: Option<SharedString>,
}

struct TabsState {
    open_tabs: Vec<OpenTab>,
    note_views: HashMap<u32, Entity<DocumentEditorView>>,
    active_tab_index: usize,
    next_tab_id: u64,
    tab_scroll_handle: ScrollHandle,
}

#[derive(Clone)]
enum LoadPhase {
    Initial,
    Loading {
        had_content: bool,
    },
    Ready,
    Failed {
        message: SharedString,
        had_content: bool,
    },
}

impl LoadPhase {
    fn is_loading(&self) -> bool {
        matches!(self, Self::Loading { .. })
    }

    fn has_content(&self) -> bool {
        matches!(
            self,
            Self::Ready
                | Self::Loading { had_content: true }
                | Self::Failed {
                    had_content: true,
                    ..
                }
        )
    }

    fn error(&self) -> Option<SharedString> {
        match self {
            Self::Failed { message, .. } => Some(message.clone()),
            _ => None,
        }
    }
}

pub(crate) struct WorkspaceState {
    pub(crate) projects: Vec<ProjectChoice>,
    pub(crate) boards: Vec<BoardChoice>,
    pub(crate) notes: Vec<NoteChoice>,
    pub(crate) active_project_id: Option<u32>,
    refreshing: bool,
    refresh_pending: bool,
    pending_title_saves: HashMap<WorkspaceTitleTarget, PendingWorkspaceTitleSave>,
    pending_board_open: Option<PendingBoardOpen>,
    title_save_lock: Arc<tokio::sync::Mutex<()>>,
}

struct HomeState {
    data: WorkspaceHomeState,
    phase: LoadPhase,
    refresh_pending: bool,
    planner_calendars: HashMap<u32, PlannerCalendarPicker>,
    open_planner_date_picker: Option<u32>,
    rescheduling: bool,
    loading_more_group: Option<PlannerTaskGroup>,
    planner_load_generation: u64,
    planner_action_error: Option<SharedString>,
}

struct PlannerCalendarPicker {
    state: Entity<CalendarState>,
    _subscriptions: Vec<Subscription>,
}

struct TrashState {
    items: Vec<TrashItem>,
    phase: LoadPhase,
    refresh_pending: bool,
    search_input: Entity<InputState>,
    query: String,
    kind_filter: Option<TrashItemKind>,
}

struct ExternalChangeState {
    task: Option<Task<()>>,
    revision: Option<i64>,
    board_revision: Option<i64>,
    note_revision: Option<i64>,
    link_revision: Option<i64>,
}

pub struct AppShell {
    pub(crate) focus_handle: FocusHandle,
    sidebar: Entity<SidebarView>,
    settings_view: Entity<SettingsView>,
    agent_access: Arc<dyn AgentAccess>,
    mcp_setup_task: Option<Task<()>>,
    shortcuts: ShortcutProvider,
    title_input: Entity<InputState>,
    command_palette: Entity<CommandPaletteView>,
    tabs: TabsState,
    pub(crate) workspace: WorkspaceState,
    suppress_title_event: bool,
    board_template_picker: Entity<BoardTemplatePicker>,
    window_is_narrow: bool,
    home: HomeState,
    trash: TrashState,
    external_changes: ExternalChangeState,
    last_card_destination: Option<i64>,
    record_opened_task: Option<Task<()>>,
    update_tray_shortcut: UpdateTrayShortcut,
    update_quick_capture_shortcut: UpdateQuickCaptureShortcut,
    update_start_at_login: UpdateStartAtLogin,
    workspace_archive_busy: bool,
    automatic_backup_task: Option<Task<()>>,
    _app_quit_subscription: Option<Subscription>,
}

impl AppShell {
    pub fn view(window: &mut Window, integration: ShellIntegration, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self::new(window, integration, cx))
    }

    pub fn refresh_after_quick_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_workspace(cx);
        self.load_home(window, cx);
    }

    pub fn tray_release_state(&self, cx: &App) -> TrayReleaseState {
        let mut state =
            if self.workspace.pending_title_saves.is_empty() && !self.workspace_archive_busy {
                TrayReleaseState::Ready
            } else {
                TrayReleaseState::Saving
            };

        for view in self.tabs.note_views.values() {
            state = state.with_note_save_state(view.read(cx).save_state());
        }
        for tab in &self.tabs.open_tabs {
            if let OpenTabKind::Settings { view } = &tab.kind {
                state = state.with_settings_save_state(view.read(cx).save_state());
            }
        }
        state
    }

    fn observe_document_editor(
        view: &Entity<DocumentEditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(
            view,
            window,
            |this, export_view, event: &DocumentEditorEvent, window, cx| {
                match event {
                DocumentEditorEvent::Export(action) => {
                    if let Some(tab) = this.tabs.open_tabs.iter().find(|tab| {
                        matches!(&tab.kind, OpenTabKind::Note { view, .. } if view == export_view)
                    }) && let OpenTabKind::Note { note_id, .. } = &tab.kind {
                        let target = export::ExportTarget::Note {
                            note_id: *note_id,
                            title: tab.title.to_string(),
                            view: export_view.clone(),
                        };
                        this.start_document_export(target, *action, window, cx);
                    }
                }
                DocumentEditorEvent::PathChanged => this.refresh_workspace(cx),
                DocumentEditorEvent::Saved(note_id) => {
                    if !this.tabs.open_tabs.iter().any(|tab| {
                        matches!(
                            &tab.kind,
                            OpenTabKind::Note {
                                note_id: open_note_id,
                                ..
                            } if *open_note_id == *note_id
                        )
                    }) {
                        this.tabs.note_views.remove(note_id);
                    }
                }
                DocumentEditorEvent::WorkspaceLinksChanged => {
                    let boards = this
                        .tabs
                        .open_tabs
                        .iter()
                        .filter_map(|tab| match &tab.kind {
                            OpenTabKind::Board { board_id, view, .. } => {
                                Some((*board_id, view.clone()))
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>();
                    for (board_id, view) in boards {
                        view.update(cx, |board, cx| board.reload_board(board_id, cx));
                    }
                }
                DocumentEditorEvent::OpenNote {
                    note_id,
                    source_offset,
                } => {
                    if let Some(note) = this.workspace.notes.iter().find(|note| note.id == *note_id)
                    {
                        let project_id = note.project_id;
                        let title = note.title.clone();
                        this.open_note_tab(*note_id, project_id, title, window, cx);
                        if let Some(offset) = source_offset
                            && let Some(view) = this.tabs.note_views.get(note_id)
                        {
                            view.update(cx, |editor, cx| {
                                editor.navigate_to_offset(*offset, window, cx)
                            });
                        }
                    }
                }
                DocumentEditorEvent::OpenWorkspaceTarget(target) => {
                    this.open_workspace_target(*target, window, cx);
                }
                DocumentEditorEvent::CreateCardFromSelection { note_id, title } => {
                    this.open_create_card_from_selection_picker(
                        *note_id,
                        title.clone(),
                        window,
                        cx,
                    );
                }
                DocumentEditorEvent::InsertBoardView { note_id } => {
                    this.open_insert_board_view_picker(*note_id, window, cx);
                }
            }
            },
        )
        .detach();
    }

    fn observe_settings_document(
        view: &Entity<SettingsDocumentView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(
            view,
            window,
            |this, view, event: &SettingsDocumentEvent, window, cx| {
                if matches!(event, SettingsDocumentEvent::StateChanged) {
                    cx.notify();
                }
                if matches!(event, SettingsDocumentEvent::Applied)
                    && matches!(view.read(cx).save_state(), SettingsDocumentSaveState::Saved)
                {
                    let update_tray_shortcut = this.update_tray_shortcut.clone();
                    let update_quick_capture_shortcut = this.update_quick_capture_shortcut.clone();
                    update_tray_shortcut(AppSettings::tray_shortcut(cx).as_ref(), cx);
                    update_quick_capture_shortcut(
                        AppSettings::quick_capture_shortcut(cx).as_ref(),
                        cx,
                    );
                    if let Err(error) =
                        (this.update_start_at_login)(AppSettings::start_at_login(cx))
                    {
                        window.push_notification(
                            Notification::error(format!(
                                "Could not update startup setting: {error}"
                            )),
                            cx,
                        );
                    }
                    let show_sidebar = AppSettings::show_sidebar(cx);
                    this.sidebar.update(cx, |sidebar, cx| {
                        sidebar.set_width(AppSettings::sidebar_width(cx), cx);
                    });
                    this.set_sidebar_visible(show_sidebar, cx);
                    cx.notify();
                }
            },
        )
        .detach();
    }

    fn observe_board_view(view: &Entity<BoardView>, window: &mut Window, cx: &mut Context<Self>) {
        cx.subscribe_in(
            view,
            window,
            |this, loaded_view, event: &BoardViewEvent, window, cx| {
                match event {
                BoardViewEvent::Export(action) => {
                    if let Some(tab) = this.tabs.open_tabs.iter().find(|tab| {
                        matches!(&tab.kind, OpenTabKind::Board { view, .. } if view == loaded_view)
                    }) {
                        let target = export::ExportTarget::Board {
                            title: tab.title.to_string(),
                            view: loaded_view.clone(),
                        };
                        this.start_document_export(target, *action, window, cx);
                    }
                }
                BoardViewEvent::Navigate(_) => {}
                BoardViewEvent::LoadFinished(board_id) => {
                    loaded_view.update(cx, |board, cx| {
                        board.apply_pending_reveal(window, cx);
                    });
                    let is_current =
                        this.workspace
                            .pending_board_open
                            .as_ref()
                            .is_some_and(|pending| {
                                pending.board_id == *board_id
                                    && pending.view.entity_id() == loaded_view.entity_id()
                            });
                    if is_current {
                        this.finish_pending_board_open(window, cx);
                    }
                }
                BoardViewEvent::OpenNote(note_id) => {
                    this.open_workspace_target(
                        ::workspace::WorkspaceNavigationTarget::Note {
                            note_id: *note_id,
                            source_range: None,
                        },
                        window,
                        cx,
                    );
                }
                BoardViewEvent::OpenWorkspaceTarget(target) => {
                    this.open_workspace_target(*target, window, cx);
                }
                BoardViewEvent::NavigationUnavailable(message) => {
                    window.push_notification(Notification::warning(message.clone()), cx);
                }
                BoardViewEvent::DataCommitted {
                    board_id,
                    links_changed,
                } => {
                    for view in this.tabs.note_views.values() {
                        view.update(cx, |note, cx| {
                            note.refresh_board_embeds_for(i64::from(*board_id), cx)
                        });
                    }
                    if *links_changed {
                        for view in this.tabs.note_views.values() {
                            view.update(cx, |note, cx| note.refresh_note_links(cx));
                        }
                        for tab in &this.tabs.open_tabs {
                            let OpenTabKind::Board {
                                board_id: open_board_id,
                                view,
                                ..
                            } = &tab.kind
                            else {
                                continue;
                            };
                            if view.entity_id() != loaded_view.entity_id() {
                                view.update(cx, |board, cx| board.reload_board(*open_board_id, cx));
                            }
                        }
                    }
                    this.load_home_if_active(window, cx);
                }
                BoardViewEvent::CreateLinkedNote {
                    item,
                    project_id,
                    title,
                } => {
                    this.create_linked_note(*project_id, title.clone(), *item, window, cx);
                }
            }
            },
        )
        .detach();
    }

    fn observe_command_palette(
        view: &Entity<CommandPaletteView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.subscribe_in(
            view,
            window,
            |this, _, event: &CommandPaletteEvent, window, cx| match event {
                CommandPaletteEvent::Closed => this.focus_active_tab(window, cx),
                CommandPaletteEvent::OpenCalendar => this.open_workspace_calendar(window, cx),
                CommandPaletteEvent::OpenNote {
                    note_id,
                    project_id,
                    title,
                } => this.open_note_tab(*note_id, *project_id, title.clone(), window, cx),
                CommandPaletteEvent::OpenBoard {
                    board_id,
                    project_id,
                    title,
                } => {
                    this.open_board_tab(*board_id, *project_id, title.clone(), window, cx);
                }
                CommandPaletteEvent::NewNote { project_id, title } => {
                    this.create_note_with_title(*project_id, title.clone(), window, cx)
                }
                CommandPaletteEvent::NewBoard { project_id, title } => {
                    this.create_board_with_title(*project_id, title.clone(), window, cx)
                }
                CommandPaletteEvent::OpenFile => this.import_file(window, cx),
                CommandPaletteEvent::ImportWorkspace => this.import_workspace(window, cx),
                CommandPaletteEvent::ExportWorkspace => this.export_workspace(window, cx),
                CommandPaletteEvent::NewTab => this.new_tab(window, cx),
                CommandPaletteEvent::CloseAllTabs => this.close_all_tabs(window, cx),
                CommandPaletteEvent::OpenSettings => this.open_settings(window, cx),
                CommandPaletteEvent::OpenSettingsFile => this.open_settings_document(window, cx),
                CommandPaletteEvent::SetupMcp => this.setup_mcp(window, cx),
                CommandPaletteEvent::OpenCheatsheet => this.open_cheatsheet(window, cx),
                CommandPaletteEvent::CreateCardFromSelection => {
                    if let Some(note_view) = this.active_note_view() {
                        note_view.update(cx, |editor, cx| editor.create_card_from_selection(cx));
                    } else {
                        window.push_notification(Notification::warning("Open a note first."), cx);
                    }
                }
                CommandPaletteEvent::InsertBoardView => {
                    if let Some(note_view) = this.active_note_view() {
                        note_view.update(cx, |editor, cx| editor.request_insert_board_view(cx));
                    } else {
                        window.push_notification(Notification::warning("Open a note first."), cx);
                    }
                }
                CommandPaletteEvent::OpenSearchResult(result) => {
                    let target = match result.kind {
                        storage::workspace::search::SearchResultKind::Note => {
                            ::workspace::WorkspaceNavigationTarget::Note {
                                note_id: result.open_id,
                                source_range: result.match_range,
                            }
                        }
                        storage::workspace::search::SearchResultKind::Board => {
                            ::workspace::WorkspaceNavigationTarget::board(result.open_id)
                        }
                        storage::workspace::search::SearchResultKind::Card => {
                            ::workspace::WorkspaceNavigationTarget::list(
                                result.open_id,
                                result.item_id,
                            )
                        }
                        storage::workspace::search::SearchResultKind::Entry => {
                            ::workspace::WorkspaceNavigationTarget::card(
                                result.open_id,
                                result.item_id,
                            )
                        }
                    };
                    this.open_workspace_target(target, window, cx);
                }
            },
        )
        .detach();
    }

    fn new(window: &mut Window, integration: ShellIntegration, cx: &mut Context<Self>) -> Self {
        let main_window_visibility = integration.main_window_visibility.clone();
        let tab_session = AppSettings::tab_session(cx);
        let sidebar = SidebarView::view(window, cx);
        let mut open_tabs = Vec::with_capacity(tab_session.tabs.len().max(1));
        let note_views = HashMap::new();
        let mut next_tab_id = 1_u64;
        for stored_tab in tab_session.tabs {
            let title = match &stored_tab {
                StoredTab::Chooser => SharedString::from("Home"),
                StoredTab::Calendar => SharedString::from("Calendar"),
                StoredTab::Trash => SharedString::from("Trash"),
                StoredTab::Cheatsheet => SharedString::from("Cheatsheet"),
                StoredTab::Board { title, .. } | StoredTab::Note { title, .. } => {
                    SharedString::from(title.clone())
                }
            };
            open_tabs.push(OpenTab {
                id: next_tab_id,
                title,
                kind: OpenTabKind::Restored(stored_tab),
            });
            next_tab_id = next_tab_id.saturating_add(1);
        }
        if open_tabs.is_empty() {
            open_tabs.push(OpenTab {
                id: next_tab_id,
                title: "Home".into(),
                kind: OpenTabKind::Chooser,
            });
            next_tab_id = next_tab_id.saturating_add(1);
        }
        let active_tab_index = tab_session.active_tab_index.min(open_tabs.len() - 1);
        let active_title = open_tabs[active_tab_index].title.to_string();
        let tab_scroll_handle = ScrollHandle::new();
        tab_scroll_handle.scroll_to_item(active_tab_index);
        let title_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Home")
                .default_value(active_title)
        });

        let command_palette = CommandPaletteView::view(window, cx);
        Self::observe_command_palette(&command_palette, window, cx);
        let trash_search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search Trash..."));

        cx.subscribe_in(
            &title_input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if !matches!(event, InputEvent::Change) || this.suppress_title_event {
                    return;
                }

                let title = input.read(cx).text().to_string();
                this.rename_active_tab(title, window, cx);
            },
        )
        .detach();

        cx.subscribe(
            &trash_search_input,
            |this, input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.trash.query = input.read(cx).text().to_string();
                    cx.notify();
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &sidebar,
            window,
            |this, _, event: &SidebarEvent, window, cx| match event {
                SidebarEvent::OpenHome => this.open_home(window, cx),
                SidebarEvent::OpenTrash => this.open_trash(window, cx),
                SidebarEvent::OpenThemeSwitcher => this.open_theme_switcher(window, cx),
                SidebarEvent::ImportFile => this.import_file(window, cx),
                SidebarEvent::WidthChanged => cx.notify(),
                SidebarEvent::WorkspaceChanged => {
                    this.load_home(window, cx);
                    this.load_trash(cx);
                    this.refresh_workspace(cx);
                }
                SidebarEvent::OpenBoard {
                    board_id,
                    project_id,
                    title,
                } => {
                    this.workspace.active_project_id = *project_id;
                    this.open_board_tab(*board_id, *project_id, title.clone(), window, cx);
                }
                SidebarEvent::OpenNote {
                    note_id,
                    project_id,
                    title,
                } => {
                    this.workspace.active_project_id = *project_id;
                    this.open_note_tab(*note_id, *project_id, title.clone(), window, cx);
                }
                SidebarEvent::ActivateProject { project_id } => {
                    this.activate_project(*project_id, window, cx);
                }
                SidebarEvent::BoardRenamed { board_id, title } => {
                    let mut renamed_active = false;
                    for (i, tab) in this.tabs.open_tabs.iter_mut().enumerate() {
                        match &mut tab.kind {
                            OpenTabKind::Board { board_id: id, .. } if *id == *board_id => {}
                            OpenTabKind::Restored(StoredTab::Board {
                                board_id: id,
                                title: stored_title,
                                ..
                            }) if *id == *board_id => *stored_title = title.to_string(),
                            _ => continue,
                        }
                        tab.title = title.clone();
                        renamed_active = i == this.tabs.active_tab_index;
                        break;
                    }
                    if renamed_active {
                        this.sync_title_input(window, cx);
                    }
                    if let Some(board) = this
                        .workspace
                        .boards
                        .iter_mut()
                        .find(|board| board.id == *board_id)
                    {
                        board.title = title.clone();
                    }
                    this.command_palette.update(cx, |palette, cx| {
                        palette.rename_board(*board_id, title.clone(), cx)
                    });
                    this.persist_tab_session(cx);
                    cx.notify();
                }
                SidebarEvent::NoteRenamed { note_id, title } => {
                    let mut renamed_active = false;
                    for (i, tab) in this.tabs.open_tabs.iter_mut().enumerate() {
                        match &mut tab.kind {
                            OpenTabKind::Note {
                                note_id: id, view, ..
                            } if *id == *note_id => {
                                let view = view.clone();
                                view.update(cx, |note, cx| note.apply_title(title, cx));
                            }
                            OpenTabKind::Restored(StoredTab::Note {
                                note_id: id,
                                title: stored_title,
                                ..
                            }) if *id == *note_id => *stored_title = title.to_string(),
                            _ => continue,
                        }
                        tab.title = title.clone();
                        renamed_active = i == this.tabs.active_tab_index;
                        break;
                    }
                    if renamed_active {
                        this.sync_title_input(window, cx);
                    }
                    if let Some(note) = this
                        .workspace
                        .notes
                        .iter_mut()
                        .find(|note| note.id == *note_id)
                    {
                        note.title = title.clone();
                    }
                    this.command_palette.update(cx, |palette, cx| {
                        palette.rename_note(*note_id, title.clone(), cx)
                    });
                    this.persist_tab_session(cx);
                    cx.notify();
                }
                SidebarEvent::NotePathChanged { note_id, file_path } => {
                    if let Some(view) = this.tabs.open_tabs.iter().find_map(|tab| match &tab.kind {
                        OpenTabKind::Note {
                            note_id: open_note_id,
                            view,
                            ..
                        } if open_note_id == note_id => Some(view.clone()),
                        _ => None,
                    }) {
                        view.update(cx, |note, cx| {
                            note.apply_file_path(file_path.clone(), cx);
                        });
                    }
                }
                SidebarEvent::BoardDeleted { board_id } => {
                    if let Some(index) =
                        this.tabs.open_tabs.iter().position(|tab| match &tab.kind {
                            OpenTabKind::Board { board_id: id, .. }
                            | OpenTabKind::Restored(StoredTab::Board { board_id: id, .. }) => {
                                *id == *board_id
                            }
                            _ => false,
                        })
                    {
                        this.close_tab(index, window, cx);
                    }
                }
                SidebarEvent::NoteDeleted { note_id } => {
                    if let Some(index) =
                        this.tabs.open_tabs.iter().position(|tab| match &tab.kind {
                            OpenTabKind::Note { note_id: id, .. }
                            | OpenTabKind::Restored(StoredTab::Note { note_id: id, .. }) => {
                                *id == *note_id
                            }
                            _ => false,
                        })
                    {
                        this.close_tab(index, window, cx);
                    }
                }
                SidebarEvent::ProjectRenamed { project_id, name } => {
                    for project in &mut this.workspace.projects {
                        if project.id == *project_id {
                            project.name = name.clone();
                        }
                    }

                    for board in &mut this.workspace.boards {
                        if board.project_id == Some(*project_id) {
                            board.project_name = Some(name.clone());
                        }
                    }

                    for note in &mut this.workspace.notes {
                        if note.project_id == Some(*project_id) {
                            note.project_name = Some(name.clone());
                        }
                    }

                    this.command_palette.update(cx, |palette, cx| {
                        palette.rename_project(*project_id, name.clone(), cx)
                    });
                    cx.notify();
                }
                SidebarEvent::ProjectDeleted { project_id } => {
                    this.close_project_tabs(*project_id, window, cx);
                    if this.workspace.active_project_id == Some(*project_id) {
                        this.workspace.active_project_id = None;
                    }
                    this.persist_tab_session(cx);
                }
                SidebarEvent::ProjectsReordered => {
                    this.refresh_workspace(cx);
                }
            },
        )
        .detach();

        let update_tray_shortcut = integration.update_tray_shortcut.clone();
        let update_quick_capture_shortcut = integration.update_quick_capture_shortcut.clone();
        let update_start_at_login = integration.update_start_at_login.clone();
        let sidebar_for_visibility = sidebar.clone();
        let shell_for_sidebar = cx.entity().downgrade();
        let settings_open_file = cx.entity().downgrade();
        let settings_update_tray_shortcut = update_tray_shortcut.clone();
        let settings_update_quick_capture_shortcut = update_quick_capture_shortcut.clone();
        let settings_update_start_at_login = update_start_at_login.clone();
        let shortcuts = integration.shortcuts.clone();
        let agent_access = integration._agent_access.clone();
        let settings_import_workspace = cx.entity().downgrade();
        let settings_export_workspace = cx.entity().downgrade();
        let settings_backup_scheduler = cx.entity().downgrade();
        let settings_restore_backup = cx.entity().downgrade();
        let settings_view = cx.new(|_| {
            SettingsView::new(
                SettingsIntegration::new(
                    move |cx| !sidebar_for_visibility.read(cx).is_collapsed(),
                    move |visible, cx| {
                        if let Some(shell) = shell_for_sidebar.upgrade() {
                            shell.update(cx, |shell, cx| {
                                shell.set_sidebar_visible(visible, cx);
                            });
                        }
                    },
                    move |shortcut, cx| settings_update_tray_shortcut(shortcut, cx),
                    move |shortcut, cx| settings_update_quick_capture_shortcut(shortcut, cx),
                    move |cx| shortcuts(cx),
                    WorkspaceArchiveActions::new(
                        move |window, cx| {
                            if let Some(shell) = settings_import_workspace.upgrade() {
                                shell.update(cx, |shell, cx| {
                                    shell.import_workspace(window, cx);
                                });
                            }
                        },
                        move |window, cx| {
                            if let Some(shell) = settings_export_workspace.upgrade() {
                                shell.update(cx, |shell, cx| {
                                    shell.export_workspace(window, cx);
                                });
                            }
                        },
                    )
                    .with_automatic_backups(
                        move |enabled, cx| {
                            if let Some(shell) = settings_backup_scheduler.upgrade() {
                                shell.update(cx, |shell, cx| {
                                    shell.sync_automatic_backup_scheduler(enabled, cx);
                                });
                            }
                        },
                        move |window, cx| {
                            if let Some(shell) = settings_restore_backup.upgrade() {
                                shell.update(cx, |shell, cx| {
                                    shell.open_automatic_backups(window, cx);
                                });
                            }
                        },
                    ),
                    agent_access,
                )
                .with_start_at_login(move |enabled| settings_update_start_at_login(enabled))
                .with_open_settings_file(move |window, cx| {
                    if let Some(shell) = settings_open_file.upgrade() {
                        shell.update(cx, |shell, cx| {
                            shell.open_settings_document(window, cx);
                        });
                    }
                }),
            )
        });
        let board_template_picker = BoardTemplatePicker::view(cx);
        cx.subscribe_in(
            &board_template_picker,
            window,
            |this, _, event: &BoardTemplatePickerEvent, window, cx| match event {
                BoardTemplatePickerEvent::BoardCreated {
                    board_id,
                    project_id,
                    title,
                } => {
                    this.open_board_tab(*board_id, *project_id, title.clone(), window, cx);
                    this.refresh_workspace(cx);
                }
            },
        )
        .detach();

        let mut this = Self {
            focus_handle: cx.focus_handle(),
            sidebar,
            settings_view: settings_view.clone(),
            agent_access: integration._agent_access,
            mcp_setup_task: None,
            shortcuts: integration.shortcuts,
            title_input,
            command_palette,
            tabs: TabsState {
                open_tabs,
                note_views,
                active_tab_index,
                next_tab_id,
                tab_scroll_handle,
            },
            workspace: WorkspaceState {
                projects: vec![],
                boards: vec![],
                notes: vec![],
                active_project_id: tab_session.active_project_id,
                refreshing: false,
                refresh_pending: false,
                pending_title_saves: HashMap::new(),
                pending_board_open: None,
                title_save_lock: Arc::new(tokio::sync::Mutex::new(())),
            },
            suppress_title_event: false,
            board_template_picker,
            window_is_narrow: false,
            home: HomeState {
                data: WorkspaceHomeState::default(),
                phase: LoadPhase::Initial,
                refresh_pending: false,
                planner_calendars: HashMap::new(),
                open_planner_date_picker: None,
                rescheduling: false,
                loading_more_group: None,
                planner_load_generation: 0,
                planner_action_error: None,
            },
            trash: TrashState {
                items: Vec::new(),
                phase: LoadPhase::Initial,
                refresh_pending: false,
                search_input: trash_search_input,
                query: String::new(),
                kind_filter: None,
            },
            external_changes: ExternalChangeState {
                task: None,
                revision: None,
                board_revision: None,
                note_revision: None,
                link_revision: None,
            },
            last_card_destination: None,
            record_opened_task: None,
            update_tray_shortcut,
            update_quick_capture_shortcut,
            update_start_at_login,
            workspace_archive_busy: false,
            automatic_backup_task: None,
            _app_quit_subscription: None,
        };

        this.sync_automatic_backup_scheduler(AppSettings::automatic_backups_enabled(cx), cx);
        this.materialize_restored_tab(active_tab_index, window, cx);
        settings_view.update(cx, |settings, cx| settings.refresh_agent_access(cx));
        let show_sidebar = AppSettings::show_sidebar(cx);
        this.sidebar.update(cx, |sidebar, cx| {
            sidebar.set_collapsed(!show_sidebar, cx);
        });
        this.sync_sidebar_with_window_width(window.bounds().size.width, cx);
        cx.observe_window_bounds(window, |this, window, cx| {
            this.sync_sidebar_with_window_width(window.bounds().size.width, cx);
        })
        .detach();
        this._app_quit_subscription =
            Some(cx.on_app_quit(|this, cx| this.flush_pending_workspace_title_saves(cx)));
        this.start_external_change_watcher(window, main_window_visibility, cx);
        this.start_note_link_reindex(cx);
        this.refresh_workspace(cx);
        this.sync_sidebar_active(cx);
        match this
            .tabs
            .open_tabs
            .get(active_tab_index)
            .map(|tab| &tab.kind)
        {
            Some(OpenTabKind::Chooser) => this.load_home(window, cx),
            Some(OpenTabKind::Trash) => this.load_trash(cx),
            _ => {}
        }
        this
    }
}
