use std::{
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use entity::note;
use gpui_kit::{Entity, Focusable as _, KeyBinding, VisualTestContext, component::Theme};
use migration::{Migrator, MigratorTrait};
use runtime::AppRuntime;
use sea_orm::{ActiveModelTrait as _, ActiveValue::Set, Database};
use settings::AppSettings;
use test_support::fixtures::EDITING;

use crate::{
    DocumentEditorView, EditorMode, SaveState,
    action::{OutlineClose, OutlineNext, OutlineOpen, SaveDocumentFile},
};

const LINK_HEADING: &str = "## Paste a link without leaving the keyboard";
const EXPECTED_HEADINGS: [&str; 12] = [
    "# Smart Editing in Castle",
    "## Start writing immediately",
    LINK_HEADING,
    "## Indent and outdent blocks",
    "## Move lines while drafting",
    "## Markdown structure shortcuts",
    "### Headings",
    "### Tasks",
    "### Footnotes",
    "## Helpful Markdown continuation",
    "## A comfortable writing rhythm",
    "## Quick reference",
];

#[gpui_kit::test]
fn export_menu_remains_available_across_status_and_zen_modes(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    use std::{cell::RefCell, rc::Rc};

    with_editor(
        cx,
        "# Export contract",
        EditorMode::Source,
        |_, _| {},
        |view, cx| {
            let events = Rc::new(RefCell::new(Vec::new()));
            let observed = events.clone();
            let subscription = cx.update(|_, cx| {
                cx.subscribe(view, move |_, event: &crate::DocumentEditorEvent, _| {
                    if let crate::DocumentEditorEvent::Export(action) = event {
                        observed.borrow_mut().push(*action);
                    }
                })
            });
            for (status, zen, width) in [
                (true, false, 1_200.),
                (false, false, 420.),
                (true, true, 1_200.),
                (false, true, 420.),
            ] {
                cx.simulate_resize(gpui_kit::size(gpui_kit::px(width), gpui_kit::px(800.)));
                cx.update(|_, cx| {
                    AppSettings::set_editor_status_line_visible(status, cx);
                    view.update(cx, |view, cx| {
                        view.zen.enabled = zen;
                        view.zen.show_status_bar = status;
                        cx.notify();
                    });
                });
                cx.run_until_parked();
                cx.update(|window, cx| {
                    window.render_frame(cx);
                    assert!(
                        window.find("document-export").visible(),
                        "Export must have exactly one visible button: status={status}, zen={zen}"
                    );
                    window.click("document-export", cx);
                    window
                        .within("dropdown-menu:Name(\"document-export\")")
                        .within("popup-menu")
                        .click(2usize, cx);
                });
                cx.run_until_parked();
            }
            assert_eq!(
                *events.borrow(),
                vec![workspace::DocumentExportAction::Markdown; 4]
            );
            drop(subscription);
        },
    );
}

#[gpui_kit::test]
fn status_line_items_can_be_customized(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::test::TestWindowExt as _;
    use settings::StatusLineItem;

    with_editor(
        cx,
        "# Status line",
        EditorMode::Source,
        |_, _| {},
        |view, cx| {
            cx.update(|_, cx| AppSettings::set_editor_status_line_visible(true, cx));
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.render_frame(cx);
                assert!(window.find("toggle-zen-mode").visible());
                window.click("customize-status-line", cx);
                // Item 0 is the menu label; Export is the tenth item after it.
                window
                    .within("dropdown-menu:Name(\"customize-status-line\")")
                    .within("popup-menu")
                    .click(10usize, cx);
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                assert!(!AppSettings::status_line_item_visible(
                    StatusLineItem::Export,
                    cx
                ));
                window.render_frame(cx);
                assert!(window.try_find("document-export").is_none());
                assert!(window.find("toggle-zen-mode").visible());

                for item in StatusLineItem::ALL {
                    AppSettings::set_status_line_item_visible(item, false, cx);
                }
                window.render_frame(cx);
                assert!(
                    window.find("customize-status-line").visible(),
                    "an empty status line must still offer a way back"
                );
            });
            assert!(cx.debug_bounds("document-save-state").is_none());

            view.update(cx, |view, cx| {
                view.persistence.save_state = SaveState::Error("disk full".into());
                cx.notify();
            });
            draw(cx);
            assert!(cx.debug_bounds("document-save-state").is_some());

            cx.update(|window, cx| {
                AppSettings::reset_status_line_items(cx);
                window.render_frame(cx);
                assert!(window.find("document-export").visible());
            });
        },
    );
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn settle_navigation(cx: &mut VisualTestContext) {
    for _ in 0..4 {
        draw(cx);
        cx.executor()
            .advance_clock(crate::SOURCE_NAVIGATION_LAYOUT_DELAY);
        cx.run_until_parked();
    }
    draw(cx);
}

fn with_editor(
    cx: &mut gpui_kit::TestAppContext,
    source: &str,
    mode: EditorMode,
    before_load: impl FnOnce(&Entity<DocumentEditorView>, &mut VisualTestContext),
    test: impl FnOnce(&Entity<DocumentEditorView>, &mut VisualTestContext),
) {
    let runtime = tokio::runtime::Runtime::new().expect("test runtime");
    let _runtime_guard = runtime.enter();
    cx.executor().allow_parking();
    let (db, note_id) = runtime
        .block_on(async {
            let db = Database::connect("sqlite::memory:").await?;
            Migrator::up(&db, None).await?;
            let note = note::ActiveModel {
                title: Set("Navigation contract".into()),
                cached_content: Set(source.into()),
                created_at: Set(1),
                updated_at: Set(1),
                ..Default::default()
            }
            .insert(&db)
            .await?;
            Ok::<_, sea_orm::DbErr>((db, note.id as u32))
        })
        .expect("isolated note database");
    let settings = tempfile::tempdir().expect("isolated settings");
    let mut view = None;
    cx.update(|cx| {
        cx.set_global(Theme::default());
        gpui_kit::init(cx);
        crate::init(cx);
        cx.set_global(AppSettings::load(settings.path()));
        AppSettings::set_markdown_editor_mode(
            match mode {
                EditorMode::Source => "source",
                EditorMode::Split => "split",
                EditorMode::Preview => "preview",
            }
            .into(),
            cx,
        );
        AppSettings::set_document_outline_visible(true, cx);
        AppSettings::set_editor_vim_mode(false, cx);
        AppSettings::set_editor_status_line_visible(false, cx);
        cx.bind_keys([
            KeyBinding::new("down", OutlineNext, Some("DocumentOutline")),
            KeyBinding::new("enter", OutlineOpen, Some("DocumentOutline")),
            KeyBinding::new("escape", OutlineClose, Some("DocumentOutline")),
            KeyBinding::new("ctrl-s", SaveDocumentFile, Some("DocumentEditor")),
        ]);
        cx.set_global(AppRuntime::new(Arc::new(db), settings.path().join("data")));
    });
    let window = cx.add_window(|window, cx| {
        let editor = DocumentEditorView::view(note_id, window, cx);
        view = Some(editor.clone());
        gpui_kit::component::Root::new(editor, window, cx)
    });
    let view = view.expect("editor entity");
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.), gpui_kit::px(800.)));
    before_load(&view, &mut cx);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.read_with(&cx, |view, _| {
            !view.persistence.is_loading && !view.analysis.outline_rows.is_empty()
        }) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "note and analysis did not finish loading"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    draw(&mut cx);
    test(&view, &mut cx);
    cx.run_until_parked();
    cx.quit();
    cx.run_until_parked();
}

fn assert_heading_destination(
    view: &Entity<DocumentEditorView>,
    source: &str,
    heading: &str,
    cx: &mut VisualTestContext,
) {
    settle_navigation(cx);
    let offset = source.find(heading).expect("fixture target");
    let heading_bounds = view.read_with(cx, |view, cx| {
        let input = view.editor.read(cx);
        assert_eq!(
            input.value().as_str(),
            source,
            "navigation must not modify source"
        );
        assert_eq!(
            input.cursor(),
            offset,
            "navigation must land on the actual heading"
        );
        assert_eq!(input.selected_range(), offset..offset);
        let highlight = view
            .analysis
            .outline_source_highlight
            .expect("outline navigation feedback");
        assert_eq!(highlight.source_offset, offset);
        input
            .range_to_bounds(&(offset..offset + heading.len()))
            .expect("heading geometry")
    });
    let feedback = cx
        .debug_bounds("document-outline-navigation-highlight")
        .expect("visible heading feedback");
    assert!(
        (feedback.top() - heading_bounds.top()).abs() <= gpui_kit::px(1.),
        "feedback must cover the heading rather than adjacent prose"
    );
    let viewport = view.read_with(cx, |view, _| {
        view.analysis.source_bounds.expect("source viewport")
    });
    assert!(
        heading_bounds.top() >= viewport.top() && heading_bounds.bottom() <= viewport.bottom(),
        "heading must be immediately visible"
    );
}

#[gpui_kit::test]
fn editing_outline_pointer_targets_the_real_crlf_heading(cx: &mut gpui_kit::TestAppContext) {
    let source = EDITING.replace("\r\n", "\n").replace('\n', "\r\n");
    with_editor(
        cx,
        &source,
        EditorMode::Source,
        |_, _| {},
        |view, cx| {
            let row = cx
                .debug_bounds("document-outline-item-2")
                .expect("rendered link heading row");
            cx.simulate_click(row.center(), Default::default());
            assert_heading_destination(view, &source, LINK_HEADING, cx);
        },
    );
}

#[gpui_kit::test]
fn editing_outline_keyboard_targets_heading_and_escape_restores_source_focus(
    cx: &mut gpui_kit::TestAppContext,
) {
    let source = EDITING.replace("\r\n", "\n");
    with_editor(
        cx,
        &source,
        EditorMode::Source,
        |_, _| {},
        |view, cx| {
            cx.update(|window, cx| {
                let focus = view.read(cx).analysis.outline_focus_handle.clone();
                focus.focus(window, cx)
            });
            cx.simulate_keystrokes("down down enter");
            assert_heading_destination(view, &source, LINK_HEADING, cx);
            cx.simulate_keystrokes("escape");
            assert!(
                cx.update(|window, cx| view
                    .read(cx)
                    .editor
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window)),
                "Escape must return keyboard input to source"
            );
        },
    );
}

#[gpui_kit::test]
fn editing_outline_pointer_targets_heading_after_utf8_crlf_content(
    cx: &mut gpui_kit::TestAppContext,
) {
    let source = EDITING.replace("\r\n", "\n").replace('\n', "\r\n");
    with_editor(
        cx,
        &source,
        EditorMode::Source,
        |_, _| {},
        |view, cx| {
            let row = cx
                .debug_bounds("document-outline-item-11")
                .expect("rendered final heading row");
            cx.simulate_click(row.center(), Default::default());
            assert_heading_destination(view, &source, "## Quick reference", cx);
        },
    );
}

#[gpui_kit::test]
fn editing_outline_pointer_keeps_split_source_navigation_visible(
    cx: &mut gpui_kit::TestAppContext,
) {
    let source = EDITING.replace("\r\n", "\n");
    with_editor(
        cx,
        &source,
        EditorMode::Split,
        |_, _| {},
        |view, cx| {
            let row = cx
                .debug_bounds("document-outline-item-2")
                .expect("rendered split heading row");
            cx.simulate_click(row.center(), Default::default());
            assert_heading_destination(view, &source, LINK_HEADING, cx);
            view.read_with(cx, |view, _| {
                assert_eq!(view.mode, EditorMode::Split);
                assert!(
                    view.analysis.preview_bounds.is_some(),
                    "split navigation should retain the rendered preview"
                );
            });
        },
    );
}

#[test]
fn editing_outline_and_split_sync_agree_with_all_independent_heading_destinations() {
    for source in [
        EDITING.replace("\r\n", "\n"),
        EDITING.replace("\r\n", "\n").replace('\n', "\r\n"),
    ] {
        let outline = crate::outline::DocumentOutline::Markdown(
            crate::outline::MarkdownOutline::parse(&source),
        );
        let rows = outline.rows();
        assert_eq!(
            rows.len(),
            EXPECTED_HEADINGS.len(),
            "code examples must not create outline entries"
        );
        for (index, (row, expected)) in rows.iter().zip(EXPECTED_HEADINGS).enumerate() {
            let start = source.find(expected).expect("independent fixture heading");
            let line = source[..start].lines().count();
            assert_eq!(row.title, expected.trim_start_matches('#').trim());
            assert_eq!(row.source_offset, start);
            assert_eq!(row.source_line, line);
            assert_eq!(row.preview_section_index, Some(index));
            assert_eq!(
                crate::split_sync::source_line_for_preview_section(index, &outline),
                Some(line)
            );
            assert_eq!(
                crate::split_sync::preview_section_for_source_line(line, &outline),
                Some(index)
            );
            let end = EXPECTED_HEADINGS
                .get(index + 1)
                .map(|heading| source.find(heading).expect("next heading"))
                .unwrap_or(source.len());
            let expected_section = source[start..end].replace("\r\n", "\n");
            assert_eq!(
                outline.markdown_sections()[index].as_ref(),
                expected_section
                    .strip_suffix('\n')
                    .unwrap_or(&expected_section)
            );
        }
    }
}

fn range_of(source: &str, text: &str) -> Range<usize> {
    let start = source.find(text).expect("fixture match");
    start..start + text.len()
}

fn long_navigation_source() -> String {
    format!(
        "# Navigation\n{}\nFirst café target\n{}\nLatest 東京 target\n{}",
        "Context paragraph\n".repeat(60),
        "Context paragraph\n".repeat(70),
        "Context paragraph\n".repeat(70)
    )
}

fn assert_selected_visible(
    view: &Entity<DocumentEditorView>,
    expected: Range<usize>,
    cx: &mut VisualTestContext,
) {
    settle_navigation(cx);
    view.read_with(cx, |view, cx| {
        let input = view.editor.read(cx);
        assert_eq!(input.selected_range(), expected);
        let target = input.range_to_bounds(&expected).expect("match geometry");
        let viewport = view.analysis.source_bounds.expect("source viewport");
        assert!(
            target.top() >= viewport.top() && target.bottom() <= viewport.bottom(),
            "latest target must be visible: target={target:?}, viewport={viewport:?}"
        );
    });
}

#[gpui_kit::test]
fn latest_navigation_during_note_loading_wins(cx: &mut gpui_kit::TestAppContext) {
    let source = long_navigation_source();
    let first = range_of(&source, "First café target");
    let latest = range_of(&source, "Latest 東京 target");
    with_editor(
        cx,
        &source,
        EditorMode::Preview,
        |view, cx| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    assert!(view.persistence.is_loading);
                    view.navigate_to_range(first, window, cx);
                    view.navigate_to_range(latest.clone(), window, cx);
                })
            });
        },
        |view, cx| {
            assert_eq!(view.read_with(cx, |view, _| view.mode), EditorMode::Source);
            assert_selected_visible(view, latest.clone(), cx);
        },
    );
}

#[gpui_kit::test]
fn rapid_search_navigation_keeps_the_latest_selection_after_layout_and_resize(
    cx: &mut gpui_kit::TestAppContext,
) {
    let source = long_navigation_source();
    let first = range_of(&source, "First café target");
    let latest = range_of(&source, "Latest 東京 target");
    with_editor(
        cx,
        &source,
        EditorMode::Source,
        |_, _| {},
        |view, cx| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.navigate_to_range(first, window, cx);
                    view.navigate_to_range(latest.clone(), window, cx);
                })
            });
            cx.simulate_resize(gpui_kit::size(gpui_kit::px(720.), gpui_kit::px(540.)));
            assert_selected_visible(view, latest.clone(), cx);
            let saved_scroll = view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset());
            cx.executor().advance_clock(Duration::from_secs(2));
            cx.run_until_parked();
            draw(cx);
            assert_eq!(
                view.read_with(cx, |view, cx| view.editor.read(cx).selected_range()),
                latest
            );
            assert_eq!(
                view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset()),
                saved_scroll,
                "stale layout retries must not revive the first navigation"
            );
        },
    );
}

#[gpui_kit::test]
fn typing_after_search_navigation_cancels_delayed_selection_and_scroll(
    cx: &mut gpui_kit::TestAppContext,
) {
    let source = long_navigation_source();
    let target = range_of(&source, "First café target");
    with_editor(
        cx,
        &source,
        EditorMode::Source,
        |_, _| {},
        |view, cx| {
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.navigate_to_range(target.clone(), window, cx);
                })
            });
            draw(cx);
            cx.simulate_keystrokes("right");
            cx.simulate_input("X");
            let (selection, scroll, value) = view.read_with(cx, |view, cx| {
                let input = view.editor.read(cx);
                (
                    input.selected_range(),
                    input.scroll_offset(),
                    input.value().to_string(),
                )
            });
            let mut expected = source.clone();
            expected.insert(target.end, 'X');
            assert_eq!(value, expected, "typing should act on the user's caret");
            assert_eq!(selection, target.end + 1..target.end + 1);

            settle_navigation(cx);
            assert_eq!(
                view.read_with(cx, |view, cx| view.editor.read(cx).selected_range()),
                selection
            );
            assert_eq!(
                view.read_with(cx, |view, cx| view.editor.read(cx).scroll_offset()),
                scroll,
                "layout retries must not take back control after typing"
            );
            assert_eq!(
                view.read_with(cx, |view, cx| view.editor.read(cx).value().to_string()),
                expected
            );
        },
    );
}

#[gpui_kit::test]
fn saving_through_editor_refreshes_search_without_restarting_or_forcing_a_rebuild(
    cx: &mut gpui_kit::TestAppContext,
) {
    const BEFORE: &str = "# Saved note\n\nOriginal café phrase\n";
    const AFTER: &str = "# Saved note\n\nUpdated 東京 phrase\n";
    with_editor(
        cx,
        BEFORE,
        EditorMode::Source,
        |_, _| {},
        |view, cx| {
            let store = cx.update(|_, cx| cx.global::<AppRuntime>().store());
            let handle = tokio::runtime::Handle::current();
            let before = handle
                .block_on(storage::workspace::search::search_workspace(
                    &store,
                    "Original café phrase",
                    20,
                ))
                .expect("initial search");
            assert_eq!(before.len(), 1);
            assert_eq!(
                before[0].open_id,
                view.read_with(cx, |view, _| view.note_id)
            );

            cx.update(|window, cx| view.update(cx, |view, cx| view.focus_source_mode(window, cx)));
            cx.simulate_keystrokes("ctrl-a");
            cx.simulate_input(AFTER);
            assert_eq!(
                view.read_with(cx, |view, cx| view.editor.read(cx).value().to_string()),
                AFTER
            );
            assert_eq!(
                view.read_with(cx, |view, _| view.persistence.save_state.clone()),
                crate::SaveState::Dirty
            );
            cx.simulate_keystrokes("ctrl-s");
            let deadline = Instant::now() + Duration::from_secs(5);
            loop {
                cx.run_until_parked();
                if view.read_with(cx, |view, _| {
                    view.persistence.save_state == crate::SaveState::Saved
                }) {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "explicit save did not complete: {:?}",
                    view.read_with(cx, |view, _| view.persistence.save_state.clone())
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert!(
                handle
                    .block_on(storage::workspace::search::search_workspace(
                        &store,
                        "Original café phrase",
                        20
                    ))
                    .expect("old phrase query")
                    .is_empty()
            );
            let after = handle
                .block_on(storage::workspace::search::search_workspace(
                    &store,
                    "Updated 東京 phrase",
                    20,
                ))
                .expect("new phrase query");
            assert_eq!(after.len(), 1);
            assert_eq!(after[0].open_id, view.read_with(cx, |view, _| view.note_id));
            let range = after[0].match_range.expect("saved source range");
            assert_eq!(&AFTER[range.0..range.1], "Updated 東京 phrase");
        },
    );
}
