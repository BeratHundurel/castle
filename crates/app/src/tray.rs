use std::{rc::Rc, time::Duration};

use anyhow::{Context as _, Result};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use gpui_kit::{AnyWindowHandle, App, Context, Global, Task, WeakEntity, Window, WindowBounds};
use raw_window_handle::RawWindowHandle;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuId, MenuItem},
};

use quick_capture::{
    CaptureSavedHandler, QuickCaptureView, QuickCaptureWindow, WindowVisibilityHandler,
};
use settings::AppSettings;
use shell::{AppShell, TrayReleaseState};

#[derive(Clone)]
pub struct MainWindow {
    handle: AnyWindowHandle,
    shell: WeakEntity<AppShell>,
}

impl MainWindow {
    pub fn new(handle: AnyWindowHandle, shell: WeakEntity<AppShell>) -> Self {
        Self { handle, shell }
    }

    pub fn handle(&self) -> AnyWindowHandle {
        self.handle
    }

    pub fn shell(&self) -> WeakEntity<AppShell> {
        self.shell.clone()
    }
}

pub type MainWindowFactory = Rc<dyn Fn(Option<WindowBounds>, &mut App) -> Task<Result<MainWindow>>>;

/// A tray-owned window. Windows open asynchronously, so `Opening` absorbs
/// repeated requests instead of creating a second window.
enum TrayWindow<W> {
    Closed,
    Opening { present: bool },
    Open(W),
}

#[derive(Debug, PartialEq, Eq)]
enum ShowRequest<W> {
    Pending,
    Existing(W),
    Open,
}

impl<W: Clone> TrayWindow<W> {
    fn open(&self) -> Option<&W> {
        match self {
            Self::Open(window) => Some(window),
            Self::Closed | Self::Opening { .. } => None,
        }
    }

    fn request_show(&mut self) -> ShowRequest<W> {
        match self {
            Self::Opening { present } => {
                *present = true;
                ShowRequest::Pending
            }
            Self::Open(window) => ShowRequest::Existing(window.clone()),
            Self::Closed => ShowRequest::Open,
        }
    }

    fn begin_opening(&mut self, present: bool) {
        *self = Self::Opening { present };
    }

    /// Stores the opened window and reports whether a show request arrived
    /// while it was opening.
    fn finish_opening(&mut self, window: Option<W>) -> bool {
        let present = matches!(self, Self::Opening { present: true });
        *self = window.map_or(Self::Closed, Self::Open);
        present
    }
}

struct TrayController {
    main_window: TrayWindow<MainWindow>,
    create_main_window: MainWindowFactory,
    hide_generation: u64,
    last_main_window_bounds: Option<WindowBounds>,
    main_window_visibility: tokio::sync::watch::Sender<bool>,
    hotkey_manager: GlobalHotKeyManager,
    hotkey: Option<HotKey>,
    quick_capture_window: TrayWindow<QuickCaptureWindow>,
    quick_capture_hotkey: Option<HotKey>,
    capture_saved: CaptureSavedHandler,
    _tray_icon: TrayIcon,
    open_menu_id: MenuId,
    quit_menu_id: MenuId,
}

impl Global for TrayController {}

enum TrayEvent {
    HotKey(GlobalHotKeyEvent),
    Icon(TrayIconEvent),
    Menu(MenuEvent),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayCommand {
    ShowMainWindow,
    ShowQuickCapture,
    Quit,
}

pub fn init(
    create_main_window: MainWindowFactory,
    show_main_window_on_start: bool,
    main_window_visibility: tokio::sync::watch::Sender<bool>,
    cx: &mut App,
) -> Result<()> {
    let menu = Menu::new();
    let open_item = MenuItem::new("Open Castle", true, None);
    let quit_item = MenuItem::new("Quit", true, None);
    menu.append_items(&[&open_item, &quit_item])?;

    let tray_icon = TrayIconBuilder::new()
        .with_tooltip("Castle")
        .with_icon(castle_icon()?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    let hotkey: HotKey = AppSettings::tray_shortcut(cx)
        .as_ref()
        .parse()
        .context("invalid tray shortcut")?;

    let hotkey_manager = GlobalHotKeyManager::new()?;
    let hotkey = match hotkey_manager.register(hotkey) {
        Ok(()) => Some(hotkey),
        Err(err) => {
            eprintln!("Failed to register global shortcut: {err}");
            None
        }
    };

    let quick_capture_hotkey: HotKey = AppSettings::quick_capture_shortcut(cx)
        .as_ref()
        .parse()
        .context("invalid quick capture shortcut")?;

    let quick_capture_hotkey = match hotkey_manager.register(quick_capture_hotkey) {
        Ok(()) => Some(quick_capture_hotkey),
        Err(err) => {
            eprintln!("Failed to register quick capture shortcut: {err}");
            None
        }
    };

    let capture_saved: CaptureSavedHandler = Rc::new(|cx| {
        let main_window = cx
            .global::<TrayController>()
            .main_window
            .open()
            .map(|main_window| (main_window.handle(), main_window.shell()));

        if let Some((window_handle, shell)) = main_window {
            let _ = window_handle.update(cx, |_, window, cx| {
                if let Some(shell) = shell.upgrade() {
                    shell.update(cx, |shell, cx| {
                        shell.refresh_after_quick_capture(window, cx)
                    });
                }
            });
        }
    });

    cx.set_global(TrayController {
        main_window: TrayWindow::Closed,
        create_main_window,
        hide_generation: 0,
        last_main_window_bounds: None,
        main_window_visibility,
        hotkey_manager,
        hotkey,
        quick_capture_window: TrayWindow::Closed,
        quick_capture_hotkey,
        capture_saved,
        _tray_icon: tray_icon,
        open_menu_id: open_item.id().clone(),
        quit_menu_id: quit_item.id().clone(),
    });

    let (event_sender, mut event_receiver) = tokio::sync::mpsc::unbounded_channel();
    install_event_handlers(event_sender);
    cx.spawn(async move |cx| {
        while let Some(event) = event_receiver.recv().await {
            cx.update(|cx| handle_event(event, cx));
        }
    })
    .detach();

    if show_main_window_on_start {
        show_main_window(cx);
    }
    open_quick_capture_window(false, cx);

    Ok(())
}

pub fn update_shortcut(shortcut: &str, cx: &mut App) {
    if !cx.has_global::<TrayController>() {
        return;
    }

    let controller = cx.global_mut::<TrayController>();
    replace_hotkey(
        &controller.hotkey_manager,
        &mut controller.hotkey,
        shortcut,
        "global shortcut",
    );
}

pub fn update_quick_capture_shortcut(shortcut: &str, cx: &mut App) {
    if !cx.has_global::<TrayController>() {
        return;
    }

    let controller = cx.global_mut::<TrayController>();
    replace_hotkey(
        &controller.hotkey_manager,
        &mut controller.quick_capture_hotkey,
        shortcut,
        "quick capture shortcut",
    );
}

fn replace_hotkey(
    hotkey_manager: &GlobalHotKeyManager,
    current_hotkey: &mut Option<HotKey>,
    shortcut: &str,
    label: &str,
) {
    let Ok(new_hotkey) = shortcut.parse::<HotKey>() else {
        return;
    };

    if *current_hotkey == Some(new_hotkey) {
        return;
    }

    let previous_hotkey = *current_hotkey;
    if let Some(hotkey) = previous_hotkey {
        if let Err(err) = hotkey_manager.unregister(hotkey) {
            eprintln!("Failed to unregister {label}: {err}");
            return;
        }
        *current_hotkey = None;
    }

    if let Err(err) = hotkey_manager.register(new_hotkey) {
        eprintln!("Failed to register {label} {shortcut}: {err}");
        if let Some(hotkey) = previous_hotkey {
            if let Err(restore_err) = hotkey_manager.register(hotkey) {
                eprintln!("Failed to restore previous {label}: {restore_err}");
            } else {
                *current_hotkey = Some(hotkey);
            }
        }
        return;
    }

    *current_hotkey = Some(new_hotkey);
}

fn install_event_handlers(sender: tokio::sync::mpsc::UnboundedSender<TrayEvent>) {
    let hotkey_sender = sender.clone();
    GlobalHotKeyEvent::set_event_handler(Some(move |event| {
        let _ = hotkey_sender.send(TrayEvent::HotKey(event));
    }));

    let icon_sender = sender.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        let _ = icon_sender.send(TrayEvent::Icon(event));
    }));

    MenuEvent::set_event_handler(Some(move |event| {
        let _ = sender.send(TrayEvent::Menu(event));
    }));
}

fn handle_event(event: TrayEvent, cx: &mut App) {
    let command = {
        let controller = cx.global::<TrayController>();
        match &event {
            TrayEvent::HotKey(event) => command_for_hotkey(
                event,
                controller.hotkey.map(|hotkey| hotkey.id()),
                controller.quick_capture_hotkey.map(|hotkey| hotkey.id()),
            ),
            TrayEvent::Icon(event) => command_for_icon(event),
            TrayEvent::Menu(event) => {
                command_for_menu(event, &controller.open_menu_id, &controller.quit_menu_id)
            }
        }
    };

    match command {
        Some(TrayCommand::ShowMainWindow) => show_main_window(cx),
        Some(TrayCommand::ShowQuickCapture) => show_quick_capture(cx),
        Some(TrayCommand::Quit) => cx.quit(),
        None => {}
    }
}

fn command_for_hotkey(
    event: &GlobalHotKeyEvent,
    main_hotkey_id: Option<u32>,
    quick_capture_hotkey_id: Option<u32>,
) -> Option<TrayCommand> {
    if event.state != HotKeyState::Pressed {
        return None;
    }
    if Some(event.id) == main_hotkey_id {
        Some(TrayCommand::ShowMainWindow)
    } else if Some(event.id) == quick_capture_hotkey_id {
        Some(TrayCommand::ShowQuickCapture)
    } else {
        None
    }
}

fn command_for_icon(event: &TrayIconEvent) -> Option<TrayCommand> {
    matches!(
        event,
        TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        }
    )
    .then_some(TrayCommand::ShowMainWindow)
}

fn command_for_menu(
    event: &MenuEvent,
    open_menu_id: &MenuId,
    quit_menu_id: &MenuId,
) -> Option<TrayCommand> {
    if event.id == *open_menu_id {
        Some(TrayCommand::ShowMainWindow)
    } else if event.id == *quit_menu_id {
        Some(TrayCommand::Quit)
    } else {
        None
    }
}

fn install_main_window_close_handler(main_window: &MainWindow, cx: &mut App) -> Result<()> {
    main_window.handle.update(cx, |_, window, cx| {
        window.on_window_should_close(cx, |window, cx| {
            if !AppSettings::close_to_tray(cx) {
                return true;
            }
            hide_window(window, cx);
            false
        });
    })?;
    Ok(())
}

fn show_main_window(cx: &mut App) {
    let existing = match cx.global_mut::<TrayController>().main_window.request_show() {
        ShowRequest::Pending => return,
        ShowRequest::Existing(main_window) => Some(main_window.handle),
        ShowRequest::Open => None,
    };
    if let Some(handle) = existing
        && handle
            .update(cx, |_, window, cx| {
                set_window_visible(window, true);
                cx.activate(true);
                window.activate_window();
            })
            .is_ok()
    {
        let controller = cx.global_mut::<TrayController>();
        controller.hide_generation = controller.hide_generation.saturating_add(1);
        set_main_window_visibility(true, cx);
        return;
    }

    let (create, bounds) = {
        let controller = cx.global::<TrayController>();
        (
            controller.create_main_window.clone(),
            controller.last_main_window_bounds,
        )
    };
    let request = create(bounds, cx);
    cx.global_mut::<TrayController>()
        .main_window
        .begin_opening(true);
    cx.spawn(async move |cx| {
        let main_window = request.await;
        cx.update(|cx| adopt_main_window(main_window, cx));
    })
    .detach();
}

fn adopt_main_window(main_window: Result<MainWindow>, cx: &mut App) {
    let main_window = match main_window {
        Ok(main_window) => main_window,
        Err(error) => {
            eprintln!("Failed to open Castle window: {error}");
            cx.global_mut::<TrayController>()
                .main_window
                .finish_opening(None);
            set_main_window_visibility(false, cx);
            return;
        }
    };
    if let Err(error) = install_main_window_close_handler(&main_window, cx) {
        eprintln!("Failed to install Castle window close handler: {error}");
    }
    let handle = main_window.handle;
    {
        let controller = cx.global_mut::<TrayController>();
        controller.main_window.finish_opening(Some(main_window));
        controller.hide_generation = controller.hide_generation.saturating_add(1);
    }
    match handle.update(cx, |_, window, cx| {
        cx.activate(true);
        window.activate_window();
    }) {
        Ok(()) => set_main_window_visibility(true, cx),
        Err(err) => eprintln!("Failed to restore Castle window: {err}"),
    }
}

fn show_quick_capture(cx: &mut App) {
    let existing = match cx
        .global_mut::<TrayController>()
        .quick_capture_window
        .request_show()
    {
        ShowRequest::Pending => return,
        ShowRequest::Existing(window) => Some(window),
        ShowRequest::Open => None,
    };
    if let Some(window) = existing {
        match window.update(cx, present_quick_capture) {
            Ok(()) => return,
            Err(err) => eprintln!("Failed to show quick capture window: {err}"),
        }
    }
    open_quick_capture_window(true, cx);
}

fn open_quick_capture_window(present: bool, cx: &mut App) {
    let capture_saved = cx.global::<TrayController>().capture_saved.clone();
    let set_window_visible: WindowVisibilityHandler = Rc::new(set_window_visible);
    let request = quick_capture::open_window(capture_saved, set_window_visible, cx);
    cx.global_mut::<TrayController>()
        .quick_capture_window
        .begin_opening(present);
    cx.spawn(async move |cx| {
        let window = request.await;
        cx.update(|cx| adopt_quick_capture_window(window, cx));
    })
    .detach();
}

fn adopt_quick_capture_window(window: Result<QuickCaptureWindow>, cx: &mut App) {
    let slot = &mut cx.global_mut::<TrayController>().quick_capture_window;
    let window = match window {
        Ok(window) => window,
        Err(err) => {
            eprintln!("Failed to open quick capture window: {err}");
            slot.finish_opening(None);
            return;
        }
    };
    let present = slot.finish_opening(Some(window.clone()));
    if present && let Err(err) = window.update(cx, present_quick_capture) {
        eprintln!("Failed to present quick capture window: {err}");
    }
}

fn present_quick_capture(
    view: &mut QuickCaptureView,
    window: &mut Window,
    cx: &mut Context<QuickCaptureView>,
) {
    set_window_visible(window, true);
    view.present(window, cx);
}

fn hide_window(window: &mut Window, cx: &mut App) {
    let bounds = window.window_bounds();
    set_main_window_visibility(false, cx);
    set_window_visible(window, false);
    cx.hide();

    let state = cx
        .global::<TrayController>()
        .main_window
        .open()
        .and_then(|main_window| main_window.shell.upgrade())
        .map(|shell| shell.read(cx).tray_release_state(cx))
        .unwrap_or(TrayReleaseState::Ready);

    let (generation, handle) = {
        let controller = cx.global_mut::<TrayController>();
        controller.hide_generation = controller.hide_generation.saturating_add(1);
        controller.last_main_window_bounds = Some(bounds);
        let handle = controller
            .main_window
            .open()
            .map(|main_window| main_window.handle);
        (controller.hide_generation, handle)
    };

    match state {
        TrayReleaseState::Ready => {
            window.remove_window();
            cx.global_mut::<TrayController>().main_window = TrayWindow::Closed;
        }
        TrayReleaseState::Saving => {
            if let Some(handle) = handle {
                schedule_release_when_saved(handle, generation, cx);
            }
        }
        TrayReleaseState::NeedsAttention => {
            eprintln!("Castle kept the hidden window alive because an editor needs attention");
        }
    }
}

fn schedule_release_when_saved(handle: AnyWindowHandle, generation: u64, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut delay = Duration::from_millis(100);
        loop {
            cx.background_executor().timer(delay).await;
            let done = cx.update(|cx| try_release_hidden_window(handle, generation, cx));
            if done {
                break;
            }
            delay = delay.saturating_mul(2).min(Duration::from_secs(5));
        }
    })
    .detach();
}

fn try_release_hidden_window(handle: AnyWindowHandle, generation: u64, cx: &mut App) -> bool {
    let controller = cx.global::<TrayController>();
    if controller.hide_generation != generation {
        return true;
    }

    let state = controller
        .main_window
        .open()
        .and_then(|main_window| main_window.shell.upgrade())
        .map(|shell| shell.read(cx).tray_release_state(cx))
        .unwrap_or(TrayReleaseState::Ready);

    match state {
        TrayReleaseState::Ready => {
            if let Err(error) = handle.update(cx, |_, window, _| window.remove_window()) {
                eprintln!("Failed to release hidden Castle window: {error}");
            }
            cx.global_mut::<TrayController>().main_window = TrayWindow::Closed;
            true
        }
        TrayReleaseState::Saving => false,
        TrayReleaseState::NeedsAttention => {
            eprintln!("Castle kept the hidden window alive because an editor needs attention");
            true
        }
    }
}

fn set_main_window_visibility(visible: bool, cx: &mut App) {
    let sender = &cx.global::<TrayController>().main_window_visibility;
    publish_main_window_visibility(sender, visible);
}

fn publish_main_window_visibility(sender: &tokio::sync::watch::Sender<bool>, visible: bool) {
    sender.send_if_modified(|current| {
        if *current == visible {
            return false;
        }
        *current = visible;
        true
    });
}

#[cfg(target_os = "windows")]
pub fn set_window_visible(window: &Window, visible: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, ShowWindow};

    let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let command = if visible { SW_SHOW } else { SW_HIDE };
    unsafe {
        ShowWindow(handle.hwnd.get() as *mut _, command);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_window_visible(_window: &Window, _visible: bool) {}

fn castle_icon() -> Result<Icon> {
    let image = image::load_from_memory(include_bytes!("../assets/icon/castle-tray.png"))
        .context("failed to decode Castle tray icon")?
        .into_rgba8();

    let (width, height) = image.dimensions();

    Icon::from_rgba(image.into_raw(), width, height).context("invalid tray icon")
}

#[cfg(test)]
mod tests {
    use super::*;
    use tray_icon::TrayIconId;

    fn icon_click(button: MouseButton, button_state: MouseButtonState) -> TrayIconEvent {
        TrayIconEvent::Click {
            id: TrayIconId::new("test-tray"),
            position: Default::default(),
            rect: Default::default(),
            button,
            button_state,
        }
    }

    #[test]
    fn bundled_tray_icon_decodes() {
        if let Err(err) = super::castle_icon() {
            panic!("bundled tray icon should be valid: {err}");
        }
    }

    #[test]
    fn hotkey_commands_require_a_matching_pressed_event() {
        let main = GlobalHotKeyEvent {
            id: 11,
            state: HotKeyState::Pressed,
        };
        let quick_capture = GlobalHotKeyEvent {
            id: 22,
            state: HotKeyState::Pressed,
        };
        let released = GlobalHotKeyEvent {
            id: 11,
            state: HotKeyState::Released,
        };
        let unrelated = GlobalHotKeyEvent {
            id: 33,
            state: HotKeyState::Pressed,
        };

        assert_eq!(
            command_for_hotkey(&main, Some(11), Some(22)),
            Some(TrayCommand::ShowMainWindow)
        );
        assert_eq!(
            command_for_hotkey(&quick_capture, Some(11), Some(22)),
            Some(TrayCommand::ShowQuickCapture)
        );
        assert_eq!(command_for_hotkey(&released, Some(11), Some(22)), None);
        assert_eq!(command_for_hotkey(&unrelated, Some(11), Some(22)), None);
    }

    #[test]
    fn only_a_completed_left_click_opens_the_main_window() {
        assert_eq!(
            command_for_icon(&icon_click(MouseButton::Left, MouseButtonState::Up)),
            Some(TrayCommand::ShowMainWindow)
        );
        assert_eq!(
            command_for_icon(&icon_click(MouseButton::Left, MouseButtonState::Down)),
            None
        );
        assert_eq!(
            command_for_icon(&icon_click(MouseButton::Right, MouseButtonState::Up)),
            None
        );
    }

    #[test]
    fn menu_commands_ignore_items_not_owned_by_castle() {
        let open_menu_id = MenuId::new("open");
        let quit_menu_id = MenuId::new("quit");

        assert_eq!(
            command_for_menu(
                &MenuEvent {
                    id: open_menu_id.clone(),
                },
                &open_menu_id,
                &quit_menu_id,
            ),
            Some(TrayCommand::ShowMainWindow)
        );
        assert_eq!(
            command_for_menu(
                &MenuEvent {
                    id: quit_menu_id.clone(),
                },
                &open_menu_id,
                &quit_menu_id,
            ),
            Some(TrayCommand::Quit)
        );
        assert_eq!(
            command_for_menu(
                &MenuEvent {
                    id: MenuId::new("other"),
                },
                &open_menu_id,
                &quit_menu_id,
            ),
            None
        );
    }

    #[test]
    fn visibility_signal_only_notifies_on_real_transitions() {
        let (sender, mut receiver) = tokio::sync::watch::channel(true);

        publish_main_window_visibility(&sender, true);
        assert!(receiver.has_changed().is_ok_and(|changed| !changed));

        publish_main_window_visibility(&sender, false);
        assert!(receiver.has_changed().is_ok_and(|changed| changed));
        assert!(!*receiver.borrow_and_update());

        publish_main_window_visibility(&sender, false);
        assert!(receiver.has_changed().is_ok_and(|changed| !changed));

        publish_main_window_visibility(&sender, true);
        assert!(receiver.has_changed().is_ok_and(|changed| changed));
        assert!(*receiver.borrow_and_update());
    }

    #[test]
    fn show_requests_while_opening_wait_for_the_pending_window() {
        let mut slot = TrayWindow::<u32>::Closed;
        assert_eq!(slot.request_show(), ShowRequest::Open);

        slot.begin_opening(false);
        assert_eq!(slot.request_show(), ShowRequest::Pending);
        assert_eq!(slot.request_show(), ShowRequest::Pending);
        assert!(
            slot.finish_opening(Some(7)),
            "a show request during opening presents the window once it opens"
        );
        assert_eq!(slot.request_show(), ShowRequest::Existing(7));
    }

    #[test]
    fn prewarmed_window_stays_hidden_and_failed_opening_can_retry() {
        let mut slot = TrayWindow::<u32>::Closed;
        slot.begin_opening(false);
        assert!(!slot.finish_opening(Some(3)));
        assert_eq!(slot.open(), Some(&3));

        slot.begin_opening(true);
        assert!(slot.finish_opening(None));
        assert_eq!(slot.open(), None);
        assert_eq!(slot.request_show(), ShowRequest::Open);
    }
}
