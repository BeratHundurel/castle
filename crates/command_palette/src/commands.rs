use gpui_kit::component::{IconName, ThemeRegistry};
use gpui_kit::{Context, SharedString};

use crate::{CommandPaletteView, PaletteCommand, PaletteCommandKind, SearchablePaletteCommand};

const COMMAND_PALETTE_RESULT_LIMIT: usize = 18;

impl CommandPaletteView {
    pub(super) fn command_palette_commands(&self) -> Vec<PaletteCommand> {
        let query = self.query.trim().to_lowercase();
        let explicit_new_command = new_command(&self.query);
        let project_label = self
            .active_project_id
            .and_then(|id| self.project_names.get(&id).cloned())
            .unwrap_or_else(|| "Standalone".into());

        let mut commands = Vec::new();
        if let Some(command) = explicit_new_command.clone() {
            match command {
                NewCommand::Any(title) => {
                    commands.push(new_note_command(
                        self.active_project_id,
                        title.clone(),
                        project_label.clone(),
                    ));
                    commands.push(new_board_command(
                        self.active_project_id,
                        title,
                        project_label.clone(),
                    ));
                }
                NewCommand::Note(title) => commands.push(new_note_command(
                    self.active_project_id,
                    title,
                    project_label.clone(),
                )),
                NewCommand::Board(title) => commands.push(new_board_command(
                    self.active_project_id,
                    title,
                    project_label.clone(),
                )),
            }
        }

        commands.extend([
            PaletteCommand {
                label: "Open calendar".into(),
                subtitle: "Plan tasks and reminders by date".into(),
                icon: IconName::Calendar,
                kind: PaletteCommandKind::OpenCalendar,
            },
            PaletteCommand {
                label: "New tab".into(),
                subtitle: format!("Open an empty chooser tab ({})", shortcut("", "T")).into(),
                icon: IconName::Plus,
                kind: PaletteCommandKind::NewTab,
            },
            PaletteCommand {
                label: "New note".into(),
                subtitle: SharedString::from(format!(
                    "Create in {project_label} ({})",
                    shortcut("", "N")
                )),
                icon: IconName::BookOpen,
                kind: PaletteCommandKind::NewNote {
                    project_id: self.active_project_id,
                    title: "Untitled note".to_string(),
                },
            },
            PaletteCommand {
                label: "New board".into(),
                subtitle: SharedString::from(format!(
                    "Create in {project_label} ({})",
                    shortcut("⇧", "N")
                )),
                icon: IconName::LayoutDashboard,
                kind: PaletteCommandKind::NewBoard {
                    project_id: self.active_project_id,
                    title: "Board".to_string(),
                },
            },
            PaletteCommand {
                label: "Import file".into(),
                subtitle: "Add a Markdown, JSON, or plain text file to Standalone".into(),
                icon: IconName::File,
                kind: PaletteCommandKind::OpenFile,
            },
            PaletteCommand {
                label: "Import workspace".into(),
                subtitle: format!(
                    "Restore or merge a Castle workspace archive ({})",
                    shortcut("⇧", "I")
                )
                .into(),
                icon: IconName::FolderOpen,
                kind: PaletteCommandKind::ImportWorkspace,
            },
            PaletteCommand {
                label: "Export workspace".into(),
                subtitle: format!(
                    "Save notes, boards, links, and settings as a ZIP ({})",
                    shortcut("⇧", "E")
                )
                .into(),
                icon: IconName::Folder,
                kind: PaletteCommandKind::ExportWorkspace,
            },
            PaletteCommand {
                label: "Open settings".into(),
                subtitle: SharedString::from(format!(
                    "Change app preferences ({})",
                    settings_shortcut()
                )),
                icon: IconName::Settings2,
                kind: PaletteCommandKind::OpenSettings,
            },
            PaletteCommand {
                label: "Open settings file".into(),
                subtitle: "Edit settings.json directly".into(),
                icon: IconName::File,
                kind: PaletteCommandKind::OpenSettingsFile,
            },
            PaletteCommand {
                label: "Setup Castle MCP".into(),
                subtitle: "Connect installed Codex and OpenCode clients to Castle".into(),
                icon: IconName::Settings2,
                kind: PaletteCommandKind::SetupMcp,
            },
            PaletteCommand {
                label: "Open cheatsheet".into(),
                subtitle: "Browse keyboard shortcuts (F1)".into(),
                icon: IconName::BookOpen,
                kind: PaletteCommandKind::OpenCheatsheet,
            },
            PaletteCommand {
                label: "Switch theme".into(),
                subtitle: SharedString::from(format!(
                    "Preview available themes ({})",
                    theme_switcher_shortcut()
                )),
                icon: IconName::Palette,
                kind: PaletteCommandKind::SwitchTheme,
            },
            PaletteCommand {
                label: "Close all tabs".into(),
                subtitle: "Return to a new chooser tab (command palette only)".into(),
                icon: IconName::Close,
                kind: PaletteCommandKind::CloseAllTabs,
            },
            PaletteCommand {
                label: "Search workspace".into(),
                subtitle: SharedString::from(format!(
                    "Full-text search ({})",
                    workspace_search_shortcut()
                )),
                icon: IconName::Search,
                kind: PaletteCommandKind::SearchWorkspace,
            },
            PaletteCommand {
                label: "Create card from selection".into(),
                subtitle: format!(
                    "Link the current note to a new card ({})",
                    shortcut("⌥", "K")
                )
                .into(),
                icon: IconName::Plus,
                kind: PaletteCommandKind::CreateCardFromSelection,
            },
            PaletteCommand {
                label: "Insert board view".into(),
                subtitle: format!(
                    "Embed a read-only board projection in this note ({})",
                    shortcut("⌥", "B")
                )
                .into(),
                icon: IconName::LayoutDashboard,
                kind: PaletteCommandKind::InsertBoardView,
            },
        ]);

        if query.is_empty() || explicit_new_command.is_some() {
            let remaining = COMMAND_PALETTE_RESULT_LIMIT.saturating_sub(commands.len());
            commands.extend(
                self.workspace_commands
                    .iter()
                    .take(remaining)
                    .map(|entry| entry.command.clone()),
            );
            return commands
                .into_iter()
                .take(COMMAND_PALETTE_RESULT_LIMIT)
                .collect();
        }

        commands.retain(|command| command_matches(command, &query));
        let remaining = COMMAND_PALETTE_RESULT_LIMIT.saturating_sub(commands.len());
        commands.extend(
            self.workspace_commands
                .iter()
                .filter(|entry| entry.search_text.contains(&query))
                .take(remaining)
                .map(|entry| entry.command.clone()),
        );
        commands.truncate(COMMAND_PALETTE_RESULT_LIMIT);
        commands
    }

    pub(super) fn filtered_theme_names(&self, cx: &mut Context<Self>) -> Vec<SharedString> {
        let query = self.query.trim().to_lowercase();
        ThemeRegistry::global(cx)
            .sorted_themes()
            .iter()
            .map(|theme| theme.name.clone())
            .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
            .collect()
    }
}

fn command_matches(command: &PaletteCommand, query: &str) -> bool {
    command.label.to_lowercase().contains(query) || command.subtitle.to_lowercase().contains(query)
}

fn workspace_search_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd+Shift+F"
    } else {
        "Ctrl+Shift+F"
    }
}

fn shortcut(modifiers: &str, key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{modifiers}{key}")
    } else if modifiers.is_empty() {
        format!("Ctrl+{key}")
    } else {
        format!(
            "Ctrl+{}{}",
            modifiers.replace('⇧', "Shift+").replace('⌥', "Alt+"),
            key
        )
    }
}

fn settings_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd+,"
    } else {
        "Ctrl+,"
    }
}

fn theme_switcher_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd+Alt+T"
    } else {
        "Ctrl+Alt+T"
    }
}

pub(super) fn searchable_command(command: PaletteCommand) -> SearchablePaletteCommand {
    let search_text = search_text(&command);
    SearchablePaletteCommand {
        command,
        search_text,
    }
}

pub(super) fn search_text(command: &PaletteCommand) -> String {
    format!(
        "{} {}",
        command.label.to_lowercase(),
        command.subtitle.to_lowercase()
    )
}

#[derive(Clone)]
enum NewCommand {
    Any(String),
    Note(String),
    Board(String),
}

fn new_command(query: &str) -> Option<NewCommand> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return None;
    }

    let lower = trimmed.to_lowercase();
    let (title, kind): (&str, fn(String) -> NewCommand) = if lower.starts_with("new:") {
        (trimmed.get(4..)?, NewCommand::Any)
    } else if lower.starts_with("new note:") {
        (trimmed.get(9..)?, NewCommand::Note)
    } else if lower.starts_with("new board:") {
        (trimmed.get(10..)?, NewCommand::Board)
    } else {
        return None;
    };

    let title = title.trim();
    (!title.is_empty()).then(|| kind(title.to_string()))
}

fn new_note_command(
    project_id: Option<u32>,
    title: String,
    project_label: SharedString,
) -> PaletteCommand {
    PaletteCommand {
        label: SharedString::from(format!("New note: {title}")),
        subtitle: SharedString::from(format!("Create in {project_label} ({})", shortcut("", "N"))),
        icon: IconName::BookOpen,
        kind: PaletteCommandKind::NewNote { project_id, title },
    }
}

fn new_board_command(
    project_id: Option<u32>,
    title: String,
    project_label: SharedString,
) -> PaletteCommand {
    PaletteCommand {
        label: SharedString::from(format!("New board: {title}")),
        subtitle: SharedString::from(format!(
            "Create in {project_label} ({})",
            shortcut("⇧", "N")
        )),
        icon: IconName::LayoutDashboard,
        kind: PaletteCommandKind::NewBoard { project_id, title },
    }
}
