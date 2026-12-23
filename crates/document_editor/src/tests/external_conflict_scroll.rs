use super::DocumentEditorView;
use entity::note;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px};
use migration::{Migrator, MigratorTrait};
use runtime::AppRuntime;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};
use settings::AppSettings;
use std::{sync::Arc, time::Duration};

#[gpui_kit::test]
fn external_conflict_diff_scrolls_to_last_row(cx: &mut TestAppContext) {
    exercise_diff_scroll(cx, 80);
}

#[gpui_kit::test]
fn short_external_conflict_diff_does_not_scroll(cx: &mut TestAppContext) {
    exercise_diff_scroll(cx, 1);
}

fn exercise_diff_scroll(cx: &mut TestAppContext, disk_lines: usize) {
    let runtime = tokio::runtime::Runtime::new().expect("test runtime should start");
    let _runtime_guard = runtime.enter();
    cx.executor().allow_parking();
    let directory = tempfile::tempdir().expect("isolated settings should initialize");
    let (db, note_id) = runtime
        .block_on(async {
            let db = Database::connect("sqlite::memory:").await?;
            Migrator::up(&db, None).await?;
            let note = note::ActiveModel {
                title: Set("Conflict scroll regression".into()),
                project_id: Set(None),
                file_managed_by_app: Set(true),
                cached_content: Set("local".into()),
                created_at: Set(1),
                updated_at: Set(1),
                ..Default::default()
            }
            .insert(&db)
            .await?;
            Ok::<_, anyhow::Error>((db, note.id as u32))
        })
        .expect("isolated note should initialize");
    let mut editor_view = None;
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_global(AppSettings::load(directory.path()));
        cx.set_global(AppRuntime::new(
            Arc::new(db),
            directory.path().to_path_buf(),
        ));
    });
    let window = cx.add_window(|window, cx| {
        let editor = DocumentEditorView::view(note_id, window, cx);
        editor_view = Some(editor.clone());
        gpui_kit::component::Root::new(editor, window, cx)
    });
    let editor = editor_view.expect("editor should exist");
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    for _ in 0..100 {
        cx.run_until_parked();
        if editor.read_with(&cx, |editor, _| !editor.persistence.is_loading) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!editor.read_with(&cx, |editor, _| editor.persistence.is_loading));
    let disk = (0..disk_lines)
        .map(|index| format!("disk line {index}\n"))
        .collect::<String>();
    cx.update(|window, cx| {
        editor.update(cx, |editor, cx| {
            let local = editor.editor.read(cx).value().to_string();
            editor.set_external_file_conflict("base".into(), local, Some(disk), cx);
            editor.open_external_file_conflict(window, cx);
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let viewport = cx
        .debug_bounds("external-file-diff-viewport")
        .expect("diff viewport should render");
    let scrollbar = cx
        .debug_bounds("external-file-diff-scrollbar")
        .expect("diff scrollbar overlay should render");
    let first = cx
        .debug_bounds("external-file-diff-row-0")
        .expect("first diff row should render");
    let last_selector = if disk_lines == 80 {
        "external-file-diff-row-80"
    } else {
        "external-file-diff-row-1"
    };
    let last = cx
        .debug_bounds(last_selector)
        .expect("last disk diff row should render");
    assert!(viewport.size.height <= px(420.));
    assert!(
        first.size.height >= px(16.),
        "rows must retain readable height"
    );
    assert!(
        first.size.height <= px(24.),
        "one source line must not render an extra blank line: {first:?}"
    );
    if disk_lines > 1 {
        assert!(
            last.bottom() > viewport.bottom(),
            "long diff must overflow viewport"
        );
    } else {
        assert!(
            last.bottom() <= viewport.bottom(),
            "short diff should fit its viewport"
        );
    }
    cx.simulate_event(ScrollEvent {
        position: viewport.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let scrolled_last = cx
        .debug_bounds(last_selector)
        .expect("last row should retain identity after scrolling");
    let scrolled_viewport = cx
        .debug_bounds("external-file-diff-viewport")
        .expect("viewport should remain");
    assert_eq!(scrolled_viewport.size, viewport.size);
    assert_eq!(
        cx.debug_bounds("external-file-diff-scrollbar")
            .expect("diff scrollbar overlay should remain")
            .origin
            - scrolled_viewport.origin,
        scrollbar.origin - viewport.origin,
        "scrollbar must stay anchored to the viewport when scrolled to the bottom"
    );
    if disk_lines > 1 {
        assert!(
            scrolled_last.top() < last.top(),
            "wheel must move diff content"
        );
        assert!(scrolled_last.top() >= scrolled_viewport.top());
        assert!(
            scrolled_last.bottom() <= scrolled_viewport.bottom(),
            "last {scrolled_last:?}, viewport {scrolled_viewport:?}"
        );
        cx.simulate_event(ScrollEvent {
            position: scrolled_viewport.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(10_000.))),
            ..Default::default()
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let restored_first = cx
            .debug_bounds("external-file-diff-row-0")
            .expect("first row should remain");
        assert_eq!(restored_first.size, first.size);
        assert_eq!(
            restored_first.top()
                - cx.debug_bounds("external-file-diff-viewport")
                    .expect("viewport should remain")
                    .top(),
            first.top() - viewport.top()
        );
        let track_position = point(viewport.right() - px(5.), viewport.bottom() - px(10.));
        cx.simulate_mouse_down(
            track_position,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.simulate_mouse_up(
            track_position,
            gpui_kit::MouseButton::Left,
            gpui_kit::Modifiers::default(),
        );
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let clicked_last = cx
            .debug_bounds(last_selector)
            .expect("last row should remain");
        assert!(
            clicked_last.top() < last.top(),
            "scrollbar track must receive clicks above the diff row backgrounds"
        );
    } else {
        assert_eq!(
            scrolled_last.top() - scrolled_viewport.top(),
            last.top() - viewport.top(),
            "wheel should leave short diff in place"
        );
    }
    cx.update(|window, cx| window.close_dialog(cx));
    cx.run_until_parked();
    cx.update(|_, cx| cx.quit());
    cx.run_until_parked();
}
