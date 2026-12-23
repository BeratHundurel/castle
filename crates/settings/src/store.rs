use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use gpui_kit::component::{Theme, ThemeRegistry, scroll::ScrollbarMode};
use gpui_kit::{App, Global, SharedString, px};
use serde::{Deserialize, Serialize};

use crate::persistence::{SettingsPersistence, SettingsWriteRequest};
use crate::status_line::{StatusLineItem, StatusLineItems};

const SETTINGS_FILE_NAME: &str = "settings.json";
const DEFAULT_THEME_NAME: &str = "Sick";
pub const DEFAULT_FONT_FAMILY: &str = "IBM Plex Sans";
const DEFAULT_FONT_SIZE: f64 = 16.0;
const DEFAULT_RADIUS: f64 = 6.0;
const DEFAULT_SHOW_SIDEBAR: bool = true;
const DEFAULT_SIDEBAR_WIDTH: f64 = 260.0;
const MIN_SIDEBAR_WIDTH: f64 = 200.0;
const MAX_SIDEBAR_WIDTH: f64 = 480.0;
const DEFAULT_SCROLLBAR_SHOW: &str = "scrolling";
pub const DEFAULT_EDITOR_FONT_FAMILY: &str = "IBM Plex Mono";
const DEFAULT_EDITOR_FONT_SIZE: f64 = 13.0;
const DEFAULT_MARKDOWN_PREVIEW_FONT_SIZE: f64 = 16.0;
const DEFAULT_MARKDOWN_EDITOR_MODE: &str = "source";
const DEFAULT_EDITOR_STATUS_LINE_VISIBLE: bool = true;
const DEFAULT_EDITOR_LINE_NUMBERS: bool = false;
const DEFAULT_EDITOR_SOFT_WRAP: bool = true;
const DEFAULT_EDITOR_VIM_MODE: bool = false;
const DEFAULT_EDITOR_FOCUS_MODE: bool = false;
const DEFAULT_EDITOR_TYPEWRITER_SCROLLING: bool = false;
const DEFAULT_DOCUMENT_OUTLINE_VISIBLE: bool = true;
const DEFAULT_START_AT_LOGIN: bool = false;
const DEFAULT_CLOSE_TO_TRAY: bool = true;
pub const DEFAULT_TRAY_SHORTCUT: &str = "Ctrl+Alt+Space";
pub const DEFAULT_QUICK_CAPTURE_SHORTCUT: &str = "Ctrl+Alt+N";
const DEFAULT_AUTO_SAVE_DELAY: f64 = 1.2;
const MIN_AUTO_SAVE_DELAY: f64 = 0.2;
const MAX_AUTO_SAVE_DELAY: f64 = 10.0;
pub const DEFAULT_AUTOMATIC_BACKUPS_ENABLED: bool = true;
pub const DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS: u32 = 7;
const MIN_AUTOMATIC_BACKUP_INTERVAL_DAYS: u32 = 1;
const MAX_AUTOMATIC_BACKUP_INTERVAL_DAYS: u32 = 365;
pub const DEFAULT_AUTOMATIC_BACKUP_RETENTION: u32 = 4;
const MIN_AUTOMATIC_BACKUP_RETENTION: u32 = 1;
const MAX_AUTOMATIC_BACKUP_RETENTION: u32 = 100;
const LEGACY_DEFAULT_AUTOMATIC_BACKUPS_ENABLED: bool = false;
const LEGACY_DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS: u32 = 1;
const LEGACY_DEFAULT_AUTOMATIC_BACKUP_RETENTION: u32 = 10;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum StoredTab {
    Chooser,
    Calendar,
    Trash,
    Cheatsheet,
    Board {
        board_id: u32,
        project_id: Option<u32>,
        title: String,
    },
    Note {
        note_id: u32,
        project_id: Option<u32>,
        title: String,
    },
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TabSession {
    pub tabs: Vec<StoredTab>,
    pub active_tab_index: usize,
    pub active_project_id: Option<u32>,
}

#[derive(Clone)]
pub struct AppSettings {
    path: PathBuf,
    values: StoredSettings,
    persistence: SettingsPersistence,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct StoredSettings {
    theme_name: String,
    font_family: String,
    font_family_customized: bool,
    font_size: f64,
    radius: f64,
    radius_customized: bool,
    show_sidebar: bool,
    sidebar_width: f64,
    scrollbar_show: String,
    editor_font_family: String,
    #[serde(alias = "markdown_font_size")]
    editor_font_size: f64,
    markdown_preview_font_size: f64,
    markdown_editor_mode: String,
    #[serde(alias = "markdown_status_line_visible")]
    editor_status_line_visible: bool,
    editor_status_line_items: StatusLineItems,
    #[serde(alias = "markdown_line_numbers")]
    editor_line_numbers: bool,
    #[serde(alias = "markdown_soft_wrap")]
    editor_soft_wrap: bool,
    editor_vim_mode: bool,
    editor_focus_mode: bool,
    editor_typewriter_scrolling: bool,
    #[serde(alias = "markdown_outline_visible")]
    document_outline_visible: bool,
    start_at_login: bool,
    close_to_tray: bool,
    tray_shortcut: String,
    quick_capture_shortcut: String,
    auto_save_delay: f64,
    automatic_backups_enabled: bool,
    automatic_backup_interval_days: u32,
    automatic_backup_retention: u32,
    #[serde(default = "backup_defaults_migration_pending")]
    automatic_backup_defaults_migration_complete: bool,
    tab_session: TabSession,
}

impl Default for StoredSettings {
    fn default() -> Self {
        Self {
            theme_name: DEFAULT_THEME_NAME.to_string(),
            font_family: DEFAULT_FONT_FAMILY.to_string(),
            font_family_customized: false,
            font_size: DEFAULT_FONT_SIZE,
            radius: DEFAULT_RADIUS,
            radius_customized: false,
            show_sidebar: DEFAULT_SHOW_SIDEBAR,
            sidebar_width: DEFAULT_SIDEBAR_WIDTH,
            scrollbar_show: DEFAULT_SCROLLBAR_SHOW.to_string(),
            editor_font_family: DEFAULT_EDITOR_FONT_FAMILY.to_string(),
            editor_font_size: DEFAULT_EDITOR_FONT_SIZE,
            markdown_preview_font_size: DEFAULT_MARKDOWN_PREVIEW_FONT_SIZE,
            markdown_editor_mode: DEFAULT_MARKDOWN_EDITOR_MODE.to_string(),
            editor_status_line_visible: DEFAULT_EDITOR_STATUS_LINE_VISIBLE,
            editor_status_line_items: StatusLineItems::default(),
            editor_line_numbers: DEFAULT_EDITOR_LINE_NUMBERS,
            editor_soft_wrap: DEFAULT_EDITOR_SOFT_WRAP,
            editor_vim_mode: DEFAULT_EDITOR_VIM_MODE,
            editor_focus_mode: DEFAULT_EDITOR_FOCUS_MODE,
            editor_typewriter_scrolling: DEFAULT_EDITOR_TYPEWRITER_SCROLLING,
            document_outline_visible: DEFAULT_DOCUMENT_OUTLINE_VISIBLE,
            start_at_login: DEFAULT_START_AT_LOGIN,
            close_to_tray: DEFAULT_CLOSE_TO_TRAY,
            tray_shortcut: DEFAULT_TRAY_SHORTCUT.to_string(),
            quick_capture_shortcut: DEFAULT_QUICK_CAPTURE_SHORTCUT.to_string(),
            auto_save_delay: DEFAULT_AUTO_SAVE_DELAY,
            automatic_backups_enabled: DEFAULT_AUTOMATIC_BACKUPS_ENABLED,
            automatic_backup_interval_days: DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS,
            automatic_backup_retention: DEFAULT_AUTOMATIC_BACKUP_RETENTION,
            automatic_backup_defaults_migration_complete: true,
            tab_session: TabSession::default(),
        }
    }
}

impl Global for AppSettings {}

impl AppSettings {
    pub fn load(data_dir: impl AsRef<Path>) -> Self {
        let path = data_dir.as_ref().join(SETTINGS_FILE_NAME);
        let mut needs_backup_defaults_migration_persist = false;
        let mut values = match fs::read_to_string(&path) {
            Ok(contents) => match serde_json::from_str(&contents) {
                Ok(mut values) => {
                    needs_backup_defaults_migration_persist =
                        migrate_legacy_automatic_backup_defaults(&mut values);
                    values
                }
                Err(err) => {
                    eprintln!("Failed to parse settings from {}: {err}", path.display());
                    StoredSettings::default()
                }
            },
            Err(err) if err.kind() == ErrorKind::NotFound => StoredSettings::default(),
            Err(err) => {
                eprintln!("Failed to read settings from {}: {err}", path.display());
                StoredSettings::default()
            }
        };
        values.normalize();

        let settings = Self {
            path,
            values,
            persistence: SettingsPersistence::default(),
        };
        if needs_backup_defaults_migration_persist {
            settings.persist_sync();
        }
        settings
    }

    pub fn apply_to_theme(&self, cx: &mut App) {
        apply_values_to_theme(&self.values, cx);
    }

    pub fn settings_path(cx: &App) -> PathBuf {
        cx.global::<Self>().path.clone()
    }

    pub fn document_json(cx: &App) -> serde_json::Result<String> {
        let mut values = cx.global::<Self>().values.clone();
        values.tab_session = TabSession::default();
        let mut document = serde_json::to_value(values)?;
        if let Some(object) = document.as_object_mut() {
            object.remove("tab_session");
            object.remove("automatic_backups_enabled");
            object.remove("automatic_backup_interval_days");
            object.remove("automatic_backup_retention");
            object.remove("automatic_backup_defaults_migration_complete");
        }
        serde_json::to_string_pretty(&document)
    }

    pub fn apply_document_json(bytes: &[u8], cx: &mut App) -> serde_json::Result<()> {
        let mut values: StoredSettings = serde_json::from_slice(bytes)?;
        values.tab_session = cx.global::<Self>().values.tab_session.clone();
        values.automatic_backups_enabled = cx.global::<Self>().values.automatic_backups_enabled;
        values.automatic_backup_interval_days =
            cx.global::<Self>().values.automatic_backup_interval_days;

        values.automatic_backup_retention = cx.global::<Self>().values.automatic_backup_retention;
        values.automatic_backup_defaults_migration_complete = cx
            .global::<Self>()
            .values
            .automatic_backup_defaults_migration_complete;
        values.normalize();

        let write = {
            let settings = cx.global_mut::<Self>();
            settings.values = values.clone();
            settings.prepare_write()
        };
        Self::schedule_write(write);
        apply_values_to_theme(&values, cx);
        cx.refresh_windows();
        Ok(())
    }

    pub fn export_json(cx: &App) -> serde_json::Result<Vec<u8>> {
        Self::document_json(cx).map(|json| json.into_bytes())
    }

    pub fn import_json(bytes: &[u8], cx: &mut App) -> serde_json::Result<()> {
        let mut values: StoredSettings = serde_json::from_slice(bytes)?;
        values.tab_session = TabSession::default();
        values.automatic_backups_enabled = cx.global::<Self>().values.automatic_backups_enabled;
        values.automatic_backup_interval_days =
            cx.global::<Self>().values.automatic_backup_interval_days;

        values.automatic_backup_retention = cx.global::<Self>().values.automatic_backup_retention;
        values.automatic_backup_defaults_migration_complete = cx
            .global::<Self>()
            .values
            .automatic_backup_defaults_migration_complete;
        values.normalize();

        let write = {
            let settings = cx.global_mut::<Self>();
            settings.values = values.clone();
            settings.prepare_write()
        };
        Self::schedule_write(write);
        apply_values_to_theme(&values, cx);
        Ok(())
    }

    pub fn show_sidebar(cx: &App) -> bool {
        cx.global::<Self>().values.show_sidebar
    }

    pub fn set_show_sidebar(visible: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.show_sidebar = visible;
        });
    }

    pub fn set_first_run_note(&mut self, note_id: u32, title: String) {
        self.values.tab_session = TabSession {
            tabs: vec![StoredTab::Note {
                note_id,
                project_id: None,
                title,
            }],
            active_tab_index: 0,
            active_project_id: None,
        };
        self.persist_sync();
    }

    pub fn sidebar_width(cx: &App) -> gpui_kit::Pixels {
        px(cx.global::<Self>().values.sidebar_width as f32)
    }

    pub fn set_sidebar_width(width: gpui_kit::Pixels, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.sidebar_width = width.as_f32() as f64;
        });
    }

    pub fn set_theme_name(theme_name: SharedString, cx: &mut App) {
        let (values, write) = {
            let settings = cx.global_mut::<Self>();
            settings.values.theme_name = theme_name.to_string();
            (settings.values.clone(), settings.prepare_write())
        };
        Self::schedule_write(write);

        apply_values_to_theme(&values, cx);
    }

    pub fn font_family(cx: &App) -> SharedString {
        let settings = cx.global::<Self>();
        if !settings.values.font_family_customized
            && settings.values.font_family == DEFAULT_FONT_FAMILY
        {
            return Theme::global(cx).font_family.clone();
        }
        settings.values.font_family.as_str().into()
    }

    pub fn set_font_family(font_family: SharedString, cx: &mut App) {
        apply_font_family(font_family.as_ref(), cx);
        Self::update(cx, |settings| {
            settings.values.font_family = font_family.to_string();
            settings.values.font_family_customized = true;
        });
    }

    pub fn set_font_size(font_size: f64, cx: &mut App) {
        apply_font_size(font_size, cx);
        Self::update(cx, |settings| {
            settings.values.font_size = font_size;
        });
    }

    pub fn set_radius(radius: f64, cx: &mut App) {
        apply_radius(radius, cx);
        Self::update(cx, |settings| {
            settings.values.radius = radius;
            settings.values.radius_customized = true;
        });
    }

    pub fn set_scrollbar_show(value: SharedString, cx: &mut App) {
        apply_scrollbar_show(value.as_ref(), cx);
        Self::update(cx, |settings| {
            settings.values.scrollbar_show = value.to_string();
        });
    }

    pub fn editor_font_family(cx: &App) -> SharedString {
        cx.global::<Self>()
            .values
            .editor_font_family
            .as_str()
            .into()
    }

    pub fn set_editor_font_family(font_family: SharedString, cx: &mut App) {
        apply_editor_font_family(font_family.as_ref(), cx);
        Self::update(cx, |settings| {
            settings.values.editor_font_family = font_family.to_string();
        });
    }

    pub fn set_editor_font_size(font_size: f64, cx: &mut App) {
        apply_editor_font_size(font_size, cx);
        Self::update(cx, |settings| {
            settings.values.editor_font_size = font_size;
        });
    }

    pub fn editor_font_size(cx: &App) -> f64 {
        cx.global::<Self>().values.editor_font_size
    }

    pub fn set_markdown_preview_font_size(font_size: f64, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.markdown_preview_font_size = font_size;
        });
        cx.refresh_windows();
    }

    pub fn markdown_preview_font_size(cx: &App) -> f64 {
        cx.global::<Self>().values.markdown_preview_font_size
    }

    pub fn markdown_editor_mode(cx: &App) -> SharedString {
        cx.global::<Self>()
            .values
            .markdown_editor_mode
            .as_str()
            .into()
    }

    pub fn editor_line_numbers(cx: &App) -> bool {
        cx.global::<Self>().values.editor_line_numbers
    }

    pub fn editor_status_line_visible(cx: &App) -> bool {
        cx.global::<Self>().values.editor_status_line_visible
    }

    pub fn status_line_item_visible(item: StatusLineItem, cx: &App) -> bool {
        cx.global::<Self>()
            .values
            .editor_status_line_items
            .is_visible(item)
    }

    pub fn editor_soft_wrap(cx: &App) -> bool {
        cx.global::<Self>().values.editor_soft_wrap
    }

    pub fn editor_vim_mode(cx: &App) -> bool {
        cx.global::<Self>().values.editor_vim_mode
    }

    pub fn editor_focus_mode(cx: &App) -> bool {
        cx.global::<Self>().values.editor_focus_mode
    }

    pub fn editor_typewriter_scrolling(cx: &App) -> bool {
        cx.global::<Self>().values.editor_typewriter_scrolling
    }

    pub fn set_markdown_editor_mode(value: SharedString, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.markdown_editor_mode = value.to_string();
        });
    }

    pub fn set_editor_status_line_visible(visible: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.editor_status_line_visible = visible;
        });
        cx.refresh_windows();
    }

    pub fn set_status_line_item_visible(item: StatusLineItem, visible: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings
                .values
                .editor_status_line_items
                .set_visible(item, visible);
        });
        cx.refresh_windows();
    }

    pub fn reset_status_line_items(cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.editor_status_line_items = StatusLineItems::default();
        });
        cx.refresh_windows();
    }

    pub fn set_editor_line_numbers(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.editor_line_numbers = enabled;
        });
    }

    pub fn set_editor_soft_wrap(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.editor_soft_wrap = enabled;
        });
    }

    pub fn set_editor_vim_mode(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.editor_vim_mode = enabled;
        });
        cx.refresh_windows();
    }

    pub fn set_editor_focus_mode(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.editor_focus_mode = enabled;
        });
    }

    pub fn set_editor_typewriter_scrolling(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.editor_typewriter_scrolling = enabled;
        });
    }

    pub fn document_outline_visible(cx: &App) -> bool {
        cx.global::<Self>().values.document_outline_visible
    }

    pub fn set_document_outline_visible(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.document_outline_visible = enabled;
        });
    }

    pub fn start_at_login(cx: &App) -> bool {
        cx.global::<Self>().values.start_at_login
    }

    pub fn set_start_at_login(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.start_at_login = enabled;
        });
    }

    pub fn close_to_tray(cx: &App) -> bool {
        cx.global::<Self>().values.close_to_tray
    }

    pub fn set_close_to_tray(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.close_to_tray = enabled;
        });
    }

    pub fn automatic_backups_enabled(cx: &App) -> bool {
        cx.global::<Self>().values.automatic_backups_enabled
    }

    pub fn set_automatic_backups_enabled(enabled: bool, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.automatic_backups_enabled = enabled;
        });
    }

    pub fn automatic_backup_interval_days(cx: &App) -> u32 {
        cx.global::<Self>().values.automatic_backup_interval_days
    }

    pub fn set_automatic_backup_interval_days(days: f64, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.automatic_backup_interval_days = normalize_backup_setting(
                days,
                DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS,
                MIN_AUTOMATIC_BACKUP_INTERVAL_DAYS,
                MAX_AUTOMATIC_BACKUP_INTERVAL_DAYS,
            );
        });
    }

    pub fn automatic_backup_retention(cx: &App) -> u32 {
        cx.global::<Self>().values.automatic_backup_retention
    }

    pub fn set_automatic_backup_retention(count: f64, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.automatic_backup_retention = normalize_backup_setting(
                count,
                DEFAULT_AUTOMATIC_BACKUP_RETENTION,
                MIN_AUTOMATIC_BACKUP_RETENTION,
                MAX_AUTOMATIC_BACKUP_RETENTION,
            );
        });
    }

    pub fn tray_shortcut(cx: &App) -> SharedString {
        cx.global::<Self>().values.tray_shortcut.as_str().into()
    }

    pub fn set_tray_shortcut(shortcut: SharedString, cx: &mut App) {
        let shortcut = shortcut.to_string();
        Self::update(cx, |settings| {
            settings.values.tray_shortcut = shortcut.clone();
        });
    }

    pub fn quick_capture_shortcut(cx: &App) -> SharedString {
        cx.global::<Self>()
            .values
            .quick_capture_shortcut
            .as_str()
            .into()
    }

    pub fn set_quick_capture_shortcut(shortcut: SharedString, cx: &mut App) {
        let shortcut = shortcut.to_string();
        Self::update(cx, |settings| {
            settings.values.quick_capture_shortcut = shortcut.clone();
        });
    }

    pub fn auto_save_delay(cx: &App) -> f64 {
        cx.global::<Self>().values.auto_save_delay
    }

    pub fn auto_save_delay_duration(cx: &App) -> std::time::Duration {
        let secs = cx.global::<Self>().values.auto_save_delay;
        if secs.is_finite() && secs > 0.0 {
            std::time::Duration::from_secs_f64(secs.clamp(MIN_AUTO_SAVE_DELAY, MAX_AUTO_SAVE_DELAY))
        } else {
            std::time::Duration::from_secs_f64(DEFAULT_AUTO_SAVE_DELAY)
        }
    }

    pub fn set_auto_save_delay(delay: f64, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.auto_save_delay = if delay.is_finite() {
                delay.clamp(MIN_AUTO_SAVE_DELAY, MAX_AUTO_SAVE_DELAY)
            } else {
                DEFAULT_AUTO_SAVE_DELAY
            };
        });
    }

    pub fn tab_session(cx: &App) -> TabSession {
        cx.global::<Self>().values.tab_session.clone()
    }

    pub fn set_tab_session(tab_session: TabSession, cx: &mut App) {
        Self::update(cx, |settings| {
            settings.values.tab_session = tab_session;
        });
    }

    fn update(cx: &mut App, update: impl FnOnce(&mut Self)) {
        let write = {
            let settings = cx.global_mut::<Self>();
            update(settings);
            settings.prepare_write()
        };
        Self::schedule_write(write);
    }

    fn prepare_write(&self) -> SettingsWriteRequest {
        self.persistence.prepare(&self.path, &self.values)
    }

    fn schedule_write(write: SettingsWriteRequest) {
        SettingsPersistence::schedule(write);
    }

    pub fn flush(cx: &mut App) -> impl Future<Output = ()> + use<> {
        let write = cx.global::<Self>().prepare_write();
        async move {
            SettingsPersistence::write(write).await;
        }
    }

    fn persist_sync(&self) {
        SettingsPersistence::write_sync(&self.path, &self.values);
    }
}

fn migrate_legacy_automatic_backup_defaults(values: &mut StoredSettings) -> bool {
    if values.automatic_backup_defaults_migration_complete {
        return false;
    }

    if values.automatic_backups_enabled != LEGACY_DEFAULT_AUTOMATIC_BACKUPS_ENABLED
        || values.automatic_backup_interval_days != LEGACY_DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS
        || values.automatic_backup_retention != LEGACY_DEFAULT_AUTOMATIC_BACKUP_RETENTION
    {
        values.automatic_backup_defaults_migration_complete = true;
        return true;
    }

    values.automatic_backups_enabled = DEFAULT_AUTOMATIC_BACKUPS_ENABLED;
    values.automatic_backup_interval_days = DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS;
    values.automatic_backup_retention = DEFAULT_AUTOMATIC_BACKUP_RETENTION;
    values.automatic_backup_defaults_migration_complete = true;
    true
}

fn backup_defaults_migration_pending() -> bool {
    false
}

impl StoredSettings {
    fn normalize(&mut self) {
        self.font_family = normalize_font_family(&self.font_family, DEFAULT_FONT_FAMILY);
        self.font_size = self.font_size.clamp(12.0, 20.0);
        self.radius = self.radius.clamp(0.0, 12.0);
        self.editor_status_line_items.normalize();
        self.sidebar_width = self
            .sidebar_width
            .clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH);
        self.editor_font_family =
            normalize_font_family(&self.editor_font_family, DEFAULT_EDITOR_FONT_FAMILY);
        self.editor_font_size = self.editor_font_size.clamp(10.0, 22.0);
        self.markdown_preview_font_size = self.markdown_preview_font_size.clamp(10.0, 22.0);
        self.auto_save_delay = if self.auto_save_delay.is_finite() {
            self.auto_save_delay
                .clamp(MIN_AUTO_SAVE_DELAY, MAX_AUTO_SAVE_DELAY)
        } else {
            DEFAULT_AUTO_SAVE_DELAY
        };
        self.automatic_backup_interval_days = self.automatic_backup_interval_days.clamp(
            MIN_AUTOMATIC_BACKUP_INTERVAL_DAYS,
            MAX_AUTOMATIC_BACKUP_INTERVAL_DAYS,
        );
        self.automatic_backup_retention = self.automatic_backup_retention.clamp(
            MIN_AUTOMATIC_BACKUP_RETENTION,
            MAX_AUTOMATIC_BACKUP_RETENTION,
        );

        if !matches!(
            self.scrollbar_show.as_str(),
            "scrolling" | "hover" | "always"
        ) {
            self.scrollbar_show = DEFAULT_SCROLLBAR_SHOW.to_string();
        }

        if !matches!(
            self.markdown_editor_mode.as_str(),
            "source" | "split" | "preview"
        ) {
            self.markdown_editor_mode = DEFAULT_MARKDOWN_EDITOR_MODE.to_string();
        }

        if self
            .tray_shortcut
            .parse::<global_hotkey::hotkey::HotKey>()
            .is_err()
        {
            self.tray_shortcut = DEFAULT_TRAY_SHORTCUT.to_string();
        }

        if self
            .quick_capture_shortcut
            .parse::<global_hotkey::hotkey::HotKey>()
            .is_err()
        {
            self.quick_capture_shortcut = DEFAULT_QUICK_CAPTURE_SHORTCUT.to_string();
        }

        if self.tab_session.tabs.is_empty() {
            self.tab_session.active_tab_index = 0;
        } else {
            self.tab_session.active_tab_index = self
                .tab_session
                .active_tab_index
                .min(self.tab_session.tabs.len() - 1);
        }
    }
}

fn normalize_backup_setting(value: f64, default: u32, min: u32, max: u32) -> u32 {
    if value.is_finite() {
        (value.round() as u32).clamp(min, max)
    } else {
        default
    }
}

fn normalize_font_family(font_family: &str, default: &str) -> String {
    let font_family = font_family.trim();
    match font_family {
        "" => default.to_string(),
        "IBM Flex Mono" if default == DEFAULT_FONT_FAMILY => DEFAULT_FONT_FAMILY.to_string(),
        "IBM Plex Mono" if default == DEFAULT_FONT_FAMILY => DEFAULT_FONT_FAMILY.to_string(),
        "IBM Flex Mono" => DEFAULT_EDITOR_FONT_FAMILY.to_string(),
        _ => font_family.to_string(),
    }
}

fn apply_values_to_theme(values: &StoredSettings, cx: &mut App) {
    let theme_name = SharedString::from(values.theme_name.as_str());
    let theme_config = ThemeRegistry::global(cx).themes().get(&theme_name).cloned();
    let theme_font_family = theme_config
        .as_ref()
        .and_then(|theme_config| theme_config.font_family.as_ref());

    let set_font_family = values.font_family_customized
        || values.font_family != DEFAULT_FONT_FAMILY
        || theme_font_family.is_none();

    let theme_radius = theme_config
        .as_ref()
        .and_then(|theme_config| theme_config.radius);

    let set_radius =
        values.radius_customized || values.radius != DEFAULT_RADIUS || theme_radius.is_none();

    Theme::update(cx, |theme| {
        if let Some(theme_config) = &theme_config {
            theme.apply_config(theme_config);
        }
        if set_font_family {
            theme.font_family = SharedString::from(values.font_family.as_str());
        }
        // Keep focus on the control's existing 1px border; the kit's outer ring
        // is too prominent for Castle's compact surfaces.
        theme.focus_ring = false;
        theme.font_size = px(values.font_size as f32);
        if set_radius {
            let radius = px(values.radius as f32);
            theme.radius = radius;
            theme.radius_lg = if radius > px(0.) {
                radius + px(2.)
            } else {
                px(0.)
            };
        }
        theme.scrollbar_mode = scrollbar_show_from_key(&values.scrollbar_show);
        theme.mono_font_family = SharedString::from(values.editor_font_family.as_str());
        theme.mono_font_size = px(values.editor_font_size as f32);
    });
}

fn apply_font_family(font_family: &str, cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.font_family = SharedString::from(font_family)
    });
}

fn apply_font_size(font_size: f64, cx: &mut App) {
    Theme::update(cx, |theme| theme.font_size = px(font_size as f32));
}

fn apply_radius(radius: f64, cx: &mut App) {
    let radius = px(radius as f32);
    Theme::update(cx, |theme| {
        theme.radius = radius;
        theme.radius_lg = if radius > px(0.) {
            radius + px(2.)
        } else {
            px(0.)
        };
    });
}

fn apply_scrollbar_show(value: &str, cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.scrollbar_mode = scrollbar_show_from_key(value)
    });
}

fn apply_editor_font_family(font_family: &str, cx: &mut App) {
    Theme::update(cx, |theme| {
        theme.mono_font_family = SharedString::from(font_family)
    });
}

fn apply_editor_font_size(font_size: f64, cx: &mut App) {
    Theme::update(cx, |theme| theme.mono_font_size = px(font_size as f32));
}

pub fn scrollbar_show_key(show: ScrollbarMode) -> SharedString {
    match show {
        ScrollbarMode::Scrolling => "scrolling".into(),
        ScrollbarMode::Hover => "hover".into(),
        ScrollbarMode::Always => "always".into(),
    }
}

fn scrollbar_show_from_key(value: &str) -> ScrollbarMode {
    match value {
        "hover" => ScrollbarMode::Hover,
        "always" => ScrollbarMode::Always,
        _ => ScrollbarMode::Scrolling,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui_kit::test]
    fn applying_settings_updates_resizable_handle_colors(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            ThemeRegistry::global_mut(cx)
                .load_themes_from_str(include_str!("../../../themes/gruvbox.json"))
                .expect("Gruvbox theme should load");

            let directory = tempfile::tempdir().expect("settings directory should be created");
            let mut settings = AppSettings::load(directory.path());
            settings.values.theme_name = "Gruvbox Dark".to_string();

            settings.apply_to_theme(cx);

            assert_eq!(
                gpui_kit::base::Theme::global(cx)
                    .resizable
                    .handle
                    .expect("handle should be set"),
                Theme::global(cx).border
            );
            assert_eq!(
                gpui_kit::base::Theme::global(cx)
                    .resizable
                    .active_handle
                    .expect("active handle should be set"),
                Theme::global(cx).drag_border
            );
            assert!(!Theme::global(cx).focus_ring);
        });
    }

    #[test]
    fn settings_without_a_tab_session_remain_compatible() {
        let settings: StoredSettings = serde_json::from_str(r#"{"theme_name":"Sick"}"#)
            .expect("legacy settings should deserialize");

        assert_eq!(settings.tab_session, TabSession::default());
        assert_eq!(
            settings.markdown_preview_font_size,
            DEFAULT_MARKDOWN_PREVIEW_FONT_SIZE
        );
        assert_eq!(settings.sidebar_width, DEFAULT_SIDEBAR_WIDTH);
        assert!(settings.editor_status_line_visible);
        assert!(!settings.editor_vim_mode);
        assert!(!settings.editor_focus_mode);
        assert!(!settings.editor_typewriter_scrolling);
        assert!(!settings.start_at_login);
        assert!(settings.close_to_tray);
        assert_eq!(settings.tray_shortcut, DEFAULT_TRAY_SHORTCUT);
        assert_eq!(
            settings.quick_capture_shortcut,
            DEFAULT_QUICK_CAPTURE_SHORTCUT
        );
        assert_eq!(settings.auto_save_delay, DEFAULT_AUTO_SAVE_DELAY);
    }

    #[test]
    fn automatic_backups_default_to_weekly_and_preserve_saved_opt_out() {
        let defaults = StoredSettings::default();
        assert!(defaults.automatic_backups_enabled);
        assert!(defaults.automatic_backup_defaults_migration_complete);
        assert_eq!(
            defaults.automatic_backup_interval_days,
            DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS
        );
        assert_eq!(
            defaults.automatic_backup_retention,
            DEFAULT_AUTOMATIC_BACKUP_RETENTION
        );

        let legacy: StoredSettings = serde_json::from_str(r#"{"theme_name":"Sick"}"#)
            .expect("legacy settings should use the current backup defaults");
        assert!(legacy.automatic_backups_enabled);
        assert_eq!(legacy.automatic_backup_interval_days, 7);
        assert_eq!(legacy.automatic_backup_retention, 4);

        let opted_out: StoredSettings =
            serde_json::from_str(r#"{"automatic_backups_enabled":false}"#)
                .expect("saved backup opt-out should deserialize");
        assert!(!opted_out.automatic_backups_enabled);
        assert_eq!(
            opted_out.automatic_backup_interval_days,
            DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS
        );
        assert_eq!(
            opted_out.automatic_backup_retention,
            DEFAULT_AUTOMATIC_BACKUP_RETENTION
        );
    }

    #[test]
    fn new_opt_out_with_legacy_interval_and_retention_survives_restart() {
        let directory = tempfile::tempdir().expect("settings directory should be created");
        let mut settings = AppSettings::load(directory.path());
        assert!(settings.values.automatic_backup_defaults_migration_complete);

        settings.values.automatic_backups_enabled = false;
        settings.values.automatic_backup_interval_days = 1;
        settings.values.automatic_backup_retention = 10;
        settings.persist_sync();

        let restored = AppSettings::load(directory.path());
        assert!(!restored.values.automatic_backups_enabled);
        assert_eq!(restored.values.automatic_backup_interval_days, 1);
        assert_eq!(restored.values.automatic_backup_retention, 10);
        assert!(restored.values.automatic_backup_defaults_migration_complete);
    }

    #[test]
    fn loading_legacy_automatic_backup_defaults_migrates_and_persists_new_defaults() {
        let directory = tempfile::tempdir().expect("settings directory should be created");
        let settings_path = directory.path().join(SETTINGS_FILE_NAME);
        std::fs::write(
            &settings_path,
            r#"{
                "automatic_backups_enabled": false,
                "automatic_backup_interval_days": 1,
                "automatic_backup_retention": 10
            }"#,
        )
        .expect("legacy settings should be written");

        let settings = AppSettings::load(directory.path());
        assert!(settings.values.automatic_backups_enabled);
        assert_eq!(
            settings.values.automatic_backup_interval_days,
            DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS
        );
        assert_eq!(
            settings.values.automatic_backup_retention,
            DEFAULT_AUTOMATIC_BACKUP_RETENTION
        );
        assert!(settings.values.automatic_backup_defaults_migration_complete);

        let persisted: StoredSettings = serde_json::from_slice(
            &std::fs::read(&settings_path).expect("migrated settings should be persisted"),
        )
        .expect("migrated settings should remain valid JSON");
        assert!(persisted.automatic_backups_enabled);
        assert_eq!(
            persisted.automatic_backup_interval_days,
            DEFAULT_AUTOMATIC_BACKUP_INTERVAL_DAYS
        );
        assert_eq!(
            persisted.automatic_backup_retention,
            DEFAULT_AUTOMATIC_BACKUP_RETENTION
        );
        assert!(persisted.automatic_backup_defaults_migration_complete);

        let custom_directory =
            tempfile::tempdir().expect("custom settings directory should be created");
        let custom_settings_path = custom_directory.path().join(SETTINGS_FILE_NAME);
        std::fs::write(
            &custom_settings_path,
            r#"{
                "automatic_backups_enabled": false,
                "automatic_backup_interval_days": 30,
                "automatic_backup_retention": 6
            }"#,
        )
        .expect("custom settings should be written");

        let custom_settings = AppSettings::load(custom_directory.path());
        assert!(!custom_settings.values.automatic_backups_enabled);
        assert_eq!(custom_settings.values.automatic_backup_interval_days, 30);
        assert_eq!(custom_settings.values.automatic_backup_retention, 6);
        assert!(
            custom_settings
                .values
                .automatic_backup_defaults_migration_complete
        );

        let persisted_custom: StoredSettings = serde_json::from_slice(
            &std::fs::read(&custom_settings_path)
                .expect("old custom settings should persist the migration marker"),
        )
        .expect("custom settings should remain valid JSON");
        assert!(!persisted_custom.automatic_backups_enabled);
        assert_eq!(persisted_custom.automatic_backup_interval_days, 30);
        assert_eq!(persisted_custom.automatic_backup_retention, 6);
        assert!(persisted_custom.automatic_backup_defaults_migration_complete);
    }

    #[test]
    fn auto_save_delay_round_trips() {
        let settings: StoredSettings = serde_json::from_str(r#"{"auto_save_delay":2.5}"#)
            .expect("auto-save delay should deserialize");

        assert_eq!(settings.auto_save_delay, 2.5);

        let serialized = serde_json::to_value(settings).expect("settings should serialize");
        assert_eq!(
            serialized.get("auto_save_delay"),
            Some(&serde_json::json!(2.5))
        );
    }

    #[test]
    fn auto_save_delay_is_normalized_to_bounds() {
        let mut settings = StoredSettings {
            auto_save_delay: 100.0,
            ..StoredSettings::default()
        };

        settings.normalize();
        assert_eq!(settings.auto_save_delay, MAX_AUTO_SAVE_DELAY);

        settings.auto_save_delay = 0.01;
        settings.normalize();
        assert_eq!(settings.auto_save_delay, MIN_AUTO_SAVE_DELAY);

        settings.auto_save_delay = f64::NAN;
        settings.normalize();
        assert_eq!(settings.auto_save_delay, DEFAULT_AUTO_SAVE_DELAY);
    }

    #[gpui_kit::test]
    fn auto_save_delay_duration_follows_the_configured_setting(cx: &mut gpui_kit::TestAppContext) {
        let runtime = tokio::runtime::Runtime::new().expect("Tokio test runtime should start");
        let _runtime_guard = runtime.enter();
        cx.update(|cx| {
            let directory = tempfile::tempdir().expect("settings directory should be created");
            cx.set_global(AppSettings::load(directory.path()));
            assert_eq!(
                AppSettings::auto_save_delay_duration(cx),
                std::time::Duration::from_secs_f64(DEFAULT_AUTO_SAVE_DELAY)
            );

            AppSettings::set_auto_save_delay(5.0, cx);
            assert_eq!(AppSettings::auto_save_delay(cx), 5.0);
            assert_eq!(
                AppSettings::auto_save_delay_duration(cx),
                std::time::Duration::from_secs(5)
            );

            AppSettings::set_auto_save_delay(100.0, cx);
            assert_eq!(AppSettings::auto_save_delay(cx), MAX_AUTO_SAVE_DELAY);
        });
    }

    #[test]
    fn removed_format_on_auto_save_setting_is_ignored() {
        let settings: StoredSettings = serde_json::from_str(r#"{"format_on_auto_save":true}"#)
            .expect("legacy settings should still deserialize");
        let serialized = serde_json::to_value(settings).expect("settings should serialize");

        assert!(serialized.get("format_on_auto_save").is_none());
    }

    #[test]
    fn start_at_login_round_trips() {
        let settings: StoredSettings = serde_json::from_str(r#"{"start_at_login":true}"#)
            .expect("startup setting should deserialize");

        assert!(settings.start_at_login);

        let serialized = serde_json::to_value(settings).expect("settings should serialize");
        assert_eq!(
            serialized.get("start_at_login"),
            Some(&serde_json::json!(true))
        );
    }

    #[test]
    fn legacy_markdown_editor_settings_deserialize_into_document_settings() {
        let settings: StoredSettings = serde_json::from_str(
            r#"{
                "markdown_font_size": 17.0,
                "markdown_status_line_visible": false,
                "markdown_line_numbers": true,
                "markdown_soft_wrap": false,
                "markdown_outline_visible": false
            }"#,
        )
        .expect("legacy editor settings should deserialize");

        assert_eq!(settings.editor_font_size, 17.0);
        assert!(!settings.editor_status_line_visible);
        assert!(settings.editor_line_numbers);
        assert!(!settings.editor_soft_wrap);
        assert!(!settings.document_outline_visible);

        let serialized = serde_json::to_string(&settings).expect("settings should serialize");
        assert!(serialized.contains("\"editor_font_size\""));
        assert!(!serialized.contains("\"markdown_font_size\""));
    }

    #[test]
    fn tab_session_round_trips_and_normalizes_the_active_index() {
        let mut settings = StoredSettings {
            tab_session: TabSession {
                tabs: vec![
                    StoredTab::Board {
                        board_id: 12,
                        project_id: Some(3),
                        title: "Roadmap".to_string(),
                    },
                    StoredTab::Note {
                        note_id: 27,
                        project_id: None,
                        title: "Scratchpad".to_string(),
                    },
                    StoredTab::Cheatsheet,
                ],
                active_tab_index: 9,
                active_project_id: Some(3),
            },
            ..StoredSettings::default()
        };

        settings.normalize();
        let serialized = serde_json::to_string(&settings).expect("settings should serialize");
        let restored: StoredSettings =
            serde_json::from_str(&serialized).expect("settings should deserialize");

        assert_eq!(restored.tab_session.active_tab_index, 2);
        assert_eq!(restored.tab_session, settings.tab_session);
    }

    #[gpui_kit::test]
    fn settings_document_excludes_the_tab_session(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            let directory = tempfile::tempdir().expect("settings directory should be created");
            let mut settings = AppSettings::load(directory.path());
            settings.values.tab_session = TabSession {
                tabs: vec![StoredTab::Trash],
                active_tab_index: 0,
                active_project_id: None,
            };
            cx.set_global(settings);

            let document = AppSettings::document_json(cx).expect("settings should serialize");
            assert!(!document.contains("tab_session"));
            assert!(!document.contains("automatic_backup_defaults_migration_complete"));
            assert!(document.contains("theme_name"));
        });
    }

    #[test]
    fn first_run_note_replaces_stale_tabs_and_persists() {
        let directory = tempfile::tempdir().expect("settings directory should be created");
        let mut settings = AppSettings::load(directory.path());
        settings.values.tab_session = TabSession {
            tabs: vec![StoredTab::Board {
                board_id: 99,
                project_id: Some(7),
                title: "Old board".to_string(),
            }],
            active_tab_index: 0,
            active_project_id: Some(7),
        };

        settings.set_first_run_note(42, "docs.md".to_string());

        let restored = AppSettings::load(directory.path());
        assert_eq!(
            restored.values.tab_session,
            TabSession {
                tabs: vec![StoredTab::Note {
                    note_id: 42,
                    project_id: None,
                    title: "docs.md".to_string(),
                }],
                active_tab_index: 0,
                active_project_id: None,
            }
        );
    }

    #[gpui_kit::test]
    fn settings_writes_leave_foreground_free_and_latest_snapshot_wins(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let runtime = tokio::runtime::Runtime::new().expect("Tokio test runtime should start");
        let _runtime_guard = runtime.enter();
        cx.executor().allow_parking();
        let directory = tempfile::tempdir().expect("settings directory should be created");
        let settings = AppSettings::load(directory.path());
        let settings_path = directory.path().join(SETTINGS_FILE_NAME);
        let write_gate = settings.persistence.write_gate.clone();
        let held_write = runtime.block_on(write_gate.lock_owned());

        cx.update(|cx| cx.set_global(settings));
        for active_tab_index in 0..40 {
            cx.update(|cx| {
                AppSettings::set_tab_session(
                    TabSession {
                        tabs: vec![StoredTab::Note {
                            note_id: 42,
                            project_id: None,
                            title: format!("Note {active_tab_index}"),
                        }],
                        active_tab_index,
                        active_project_id: None,
                    },
                    cx,
                );
            });
        }

        assert!(
            !settings_path.exists(),
            "a blocked settings writer must not block or write on GPUI's foreground executor"
        );
        drop(held_write);
        let flush = cx.update(AppSettings::flush);
        runtime.block_on(flush);

        let restored = AppSettings::load(directory.path());
        assert_eq!(
            restored.values.tab_session.tabs,
            vec![StoredTab::Note {
                note_id: 42,
                project_id: None,
                title: "Note 39".to_string(),
            }]
        );
    }

    #[test]
    fn invalid_tray_shortcut_is_reset_to_default() {
        let mut settings = StoredSettings {
            tray_shortcut: "Ctrl+not-a-key".to_string(),
            ..StoredSettings::default()
        };

        settings.normalize();

        assert_eq!(settings.tray_shortcut, DEFAULT_TRAY_SHORTCUT);
    }

    #[test]
    fn invalid_quick_capture_shortcut_is_reset_to_default() {
        let mut settings = StoredSettings {
            quick_capture_shortcut: "Ctrl+not-a-key".to_string(),
            ..StoredSettings::default()
        };

        settings.normalize();

        assert_eq!(
            settings.quick_capture_shortcut,
            DEFAULT_QUICK_CAPTURE_SHORTCUT
        );
    }

    #[test]
    fn split_editor_mode_is_preserved_by_normalization() {
        let mut settings = StoredSettings {
            markdown_editor_mode: "split".to_string(),
            ..StoredSettings::default()
        };

        settings.normalize();

        assert_eq!(settings.markdown_editor_mode, "split");
    }

    #[test]
    fn sidebar_width_is_normalized_to_resizable_bounds() {
        let mut settings = StoredSettings {
            sidebar_width: 900.0,
            ..StoredSettings::default()
        };

        settings.normalize();
        assert_eq!(settings.sidebar_width, MAX_SIDEBAR_WIDTH);

        settings.sidebar_width = 100.0;
        settings.normalize();
        assert_eq!(settings.sidebar_width, MIN_SIDEBAR_WIDTH);
    }
}
