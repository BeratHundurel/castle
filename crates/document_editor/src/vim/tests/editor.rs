use crate::document_state::EditorMode;

use super::super::*;
use entity::note;
use gpui_kit::component::input::{InputEvent, Paste};
use migration::{Migrator, MigratorTrait};
use runtime::AppRuntime;
use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};
use settings::AppSettings;
use std::{cell::Cell, path::PathBuf, rc::Rc, sync::Arc};

use crate::DocumentKind;
use crate::action::{MoveLineDown, ToggleTask};

use test_support::fixtures::REFACTOR as FORMATTED_SEARCH_FIXTURE;

fn with_vim_editor(
    cx: &mut gpui_kit::TestAppContext,
    initial_content: &str,
    test: impl FnOnce(gpui_kit::Entity<DocumentEditorView>, &mut gpui_kit::VisualTestContext),
) {
    with_vim_editor_inner(cx, initial_content, None, None, |view, _, cx| {
        test(view, cx)
    });
}

fn with_vim_editor_navigating_while_loading(
    cx: &mut gpui_kit::TestAppContext,
    initial_content: &str,
    pending_range: std::ops::Range<usize>,
    test: impl FnOnce(gpui_kit::Entity<DocumentEditorView>, &mut gpui_kit::VisualTestContext),
) {
    with_vim_editor_inner(
        cx,
        initial_content,
        Some(pending_range),
        None,
        |view, _, cx| {
            test(view, cx);
        },
    );
}

fn with_vim_editor_search_result(
    cx: &mut gpui_kit::TestAppContext,
    content: &str,
    query: &str,
    test: impl FnOnce(
        gpui_kit::Entity<DocumentEditorView>,
        storage::workspace::search::SearchResult,
        &mut gpui_kit::VisualTestContext,
    ),
) {
    with_vim_editor_inner(cx, content, None, Some(query), |view, search_result, cx| {
        test(
            view,
            search_result.expect("storage search should find the indexed fixture note"),
            cx,
        );
    });
}

fn with_vim_editor_inner(
    cx: &mut gpui_kit::TestAppContext,
    initial_content: &str,
    navigation_during_load: Option<std::ops::Range<usize>>,
    search_query: Option<&str>,
    test: impl FnOnce(
        gpui_kit::Entity<DocumentEditorView>,
        Option<storage::workspace::search::SearchResult>,
        &mut gpui_kit::VisualTestContext,
    ),
) {
    let runtime = tokio::runtime::Runtime::new().expect("Tokio test runtime should start");
    let _runtime_guard = runtime.enter();
    cx.executor().allow_parking();
    let (db, note_id) = runtime
        .block_on(async {
            let db = Database::connect("sqlite::memory:").await?;
            Migrator::up(&db, None).await?;
            let note = note::ActiveModel {
                title: Set("Vim test".into()),
                cached_content: Set(initial_content.into()),
                created_at: Set(1),
                updated_at: Set(1),
                ..Default::default()
            }
            .insert(&db)
            .await?;
            Ok::<_, anyhow::Error>((db, note.id as u32))
        })
        .expect("Vim test database should initialize");
    let search_result = if let Some(query) = search_query {
        let results = runtime
            .block_on(async {
                storage::workspace::search::rebuild_search_index(&db).await?;
                storage::workspace::search::search_workspace(&db, query, 20).await
            })
            .expect("fixture note should be searchable");
        Some(
            results
                .into_iter()
                .find(|result| {
                    result.kind == storage::workspace::search::SearchResultKind::Note
                        && result.open_id == note_id
                })
                .expect("storage search should return the fixture note"),
        )
    } else {
        None
    };
    let settings_dir = tempfile::tempdir().expect("isolated editor settings directory");
    let mut editor_view = None;
    cx.update(|cx| {
        cx.set_global(gpui_kit::component::Theme::default());
        gpui_kit::init(cx);
        crate::init(cx);
        cx.set_global(AppSettings::load(settings_dir.path()));
        AppSettings::set_editor_vim_mode(true, cx);
        AppSettings::set_editor_status_line_visible(false, cx);
        cx.bind_keys(crate::action::vim_key_bindings());
        cx.set_global(AppRuntime::new(Arc::new(db), PathBuf::new()));
    });
    let window = cx.add_window(|window, cx| {
        let view = DocumentEditorView::view(note_id, window, cx);
        editor_view = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let view = editor_view.expect("document editor should exist");
    let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);

    if let Some(range) = navigation_during_load.clone() {
        assert!(view.read_with(&cx, |editor, _| editor.persistence.is_loading));
        cx.update(|window, cx| {
            view.update(cx, |editor, cx| editor.navigate_to_range(range, window, cx));
        });
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        cx.run_until_parked();
        if view.read_with(&cx, |editor, _| !editor.persistence.is_loading) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "editor fixture did not finish loading"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(
        view.read_with(&cx, |editor, _| !editor.persistence.is_loading),
        "Vim test editor should finish loading"
    );
    view.read_with(&cx, |editor, cx| {
        assert!(editor.persistence.load_error.is_none());
        assert_eq!(editor.editor.read(cx).value().as_str(), initial_content);
    });
    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            if navigation_during_load.is_none() {
                editor.replace_content_for_test(initial_content, window, cx);
            }
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
        let _ = window.draw(cx);
    });

    test(view, search_result, &mut cx);
    cx.run_until_parked();
    cx.quit();
    cx.run_until_parked();
}

fn search_navigation_fixture() -> (String, std::ops::Range<usize>) {
    const LINE_COUNT: usize = 240;
    const TARGET_LINE: usize = 120;
    let mut lines = (0..LINE_COUNT)
        .map(|line| format!("Search navigation context line {line}"))
        .collect::<Vec<_>>();
    lines[TARGET_LINE] = "The result we need to find is here".to_string();
    let content = lines.join("\n");
    let start = content
        .find("result we need")
        .expect("search match should be in content");
    let match_range = start..start + "result we need".len();
    (content, match_range)
}

fn assert_search_match_centered(
    view: &gpui_kit::Entity<DocumentEditorView>,
    match_range: &std::ops::Range<usize>,
    cx: &mut gpui_kit::VisualTestContext,
) {
    cx.run_until_parked();
    cx.executor()
        .advance_clock(crate::SOURCE_NAVIGATION_LAYOUT_DELAY);
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    let (selected_range, match_bounds, source_bounds, line_height) =
        view.read_with(cx, |editor, cx| {
            let input = editor.editor.read(cx);
            (
                input.selected_range(),
                input
                    .range_to_bounds(match_range)
                    .expect("search match should be visible after navigation"),
                editor
                    .analysis
                    .source_bounds
                    .expect("source viewport should be laid out"),
                input
                    .line_height()
                    .expect("editor line height should be known"),
            )
        });
    let match_center = match_bounds.origin.y + match_bounds.size.height / 2.;
    let viewport_center = source_bounds.origin.y + source_bounds.size.height / 2.;

    assert_eq!(&selected_range, match_range);
    assert!(
        (match_center - viewport_center).abs() <= line_height,
        "search match should be centered in the source viewport: match={match_center:?}, viewport={viewport_center:?}"
    );
}

#[gpui_kit::test]
fn source_context_menu_does_not_reenter_input_state(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "Right click this text", |_view, cx| {
        cx.simulate_mouse_down(
            gpui_kit::point(gpui_kit::px(100.), gpui_kit::px(100.)),
            gpui_kit::MouseButton::Right,
            gpui_kit::Modifiers::default(),
        );
    });
}

#[gpui_kit::test]
fn source_scroll_guard_preserves_mouse_caret_and_selection(cx: &mut gpui_kit::TestAppContext) {
    let content = "First line\nClick target here\nLast line";
    let target_start = content
        .find("target")
        .expect("pointer target should exist in source text");
    let target_end = target_start + "target".len();

    with_vim_editor(cx, content, |view, cx| {
        cx.update(|window, cx| {
            AppSettings::set_editor_vim_mode(false, cx);
            view.update(cx, |editor, cx| editor.sync_vim_setting(window, cx));
            let _ = window.draw(cx);
        });

        let (first_character, last_character) = view.read_with(cx, |editor, cx| {
            let editor = editor.editor.read(cx);
            (
                editor
                    .range_to_bounds(&(target_start..target_start + 1))
                    .expect("first target character should be laid out"),
                editor
                    .range_to_bounds(&(target_end - 1..target_end))
                    .expect("last target character should be laid out"),
            )
        });

        let navigation_generation =
            view.read_with(cx, |editor, _| editor.analysis.source_navigation_generation);
        cx.simulate_click(first_character.center(), Default::default());
        assert_ne!(
            view.read_with(cx, |editor, _| editor.analysis.source_navigation_generation),
            navigation_generation,
            "source pointer input should cancel pending search alignment"
        );
        let cursor = view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor());
        assert!(
            (target_start..=target_start + 1).contains(&cursor),
            "clicking source text should place the caret on the clicked character: {cursor}"
        );

        cx.simulate_click(
            last_character.center(),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
        );
        let selection = view.read_with(cx, |editor, cx| editor.editor.read(cx).selected_range());
        assert!(
            selection.start >= target_start && selection.end <= target_end && !selection.is_empty(),
            "shift-clicking source text should extend the selection: {selection:?}"
        );
    });
}

#[gpui_kit::test]
fn disabling_focus_mode_clears_source_decorations(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "First paragraph\n\nSecond paragraph", |view, cx| {
        cx.update(|_, cx| {
            view.update(cx, |editor, cx| editor.apply_focus_mode(true, cx));
        });
        assert!(view.read_with(cx, |editor, cx| {
            !editor.writing.focus_decorations.get_ranges(cx).is_empty()
        }));

        cx.update(|_, cx| {
            view.update(cx, |editor, cx| editor.apply_focus_mode(false, cx));
        });
        assert!(view.read_with(cx, |editor, cx| {
            editor.writing.focus_decorations.get_ranges(cx).is_empty()
        }));
    });
}

#[gpui_kit::test]
fn workspace_search_navigation_selects_the_utf8_match_in_source_mode(
    cx: &mut gpui_kit::TestAppContext,
) {
    let content = "東京 🧭\n\nWhat the user asked for";
    let start = content
        .find("What")
        .expect("search match should be in content");
    let match_range = start..start + "What".len();

    with_vim_editor(cx, content, |view, cx| {
        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.mode = EditorMode::Preview;
                editor.navigate_to_range(match_range.clone(), window, cx);
            });
            let _ = window.draw(cx);
        });

        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).selected_range()),
            match_range
        );
        assert_eq!(
            view.read_with(cx, |editor, _| editor.mode),
            EditorMode::Source
        );

        cx.simulate_keystrokes("i");
        cx.simulate_input("X");
        assert_eq!(
            vim_test_value(&view, cx),
            "東京 🧭\n\nWhatX the user asked for"
        );
    });
}

#[gpui_kit::test]
fn workspace_search_navigation_centers_the_selected_match(cx: &mut gpui_kit::TestAppContext) {
    let (content, match_range) = search_navigation_fixture();

    with_vim_editor(cx, &content, |view, cx| {
        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.navigate_to_range(match_range.clone(), window, cx);
            });
            let _ = window.draw(cx);
        });
        assert_search_match_centered(&view, &match_range, cx);
    });
}

#[gpui_kit::test]
fn workspace_storage_search_result_selects_and_centers_full_formatted_heading_match(
    cx: &mut gpui_kit::TestAppContext,
) {
    const QUERY: &str = "AND PartialEq, Eq WHERE appropriate";
    const EXPECTED_MATCH: &str = "and `PartialEq, Eq` where appropriate";

    with_vim_editor_search_result(cx, FORMATTED_SEARCH_FIXTURE, QUERY, |view, result, cx| {
        let (start, end) = result
            .match_range
            .expect("formatted heading search should return a source range");
        let match_range = start..end;
        assert_eq!(
            &FORMATTED_SEARCH_FIXTURE[match_range.clone()],
            EXPECTED_MATCH,
            "storage must report the entire source phrase, including punctuation and case"
        );

        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.navigate_to_range(match_range.clone(), window, cx);
            });
            let _ = window.draw(cx);
        });
        assert_search_match_centered(&view, &match_range, cx);
    });
}

#[gpui_kit::test]
fn workspace_search_navigation_survives_note_loading(cx: &mut gpui_kit::TestAppContext) {
    let (content, match_range) = search_navigation_fixture();

    with_vim_editor_navigating_while_loading(cx, &content, match_range.clone(), |view, cx| {
        assert_search_match_centered(&view, &match_range, cx);
    });
}

#[gpui_kit::test]
fn workspace_search_navigation_retries_when_source_layout_is_missing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (content, match_range) = search_navigation_fixture();

    with_vim_editor(cx, &content, |view, cx| {
        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.analysis.source_bounds = None;
                editor.navigate_to_range(match_range.clone(), window, cx);
            });
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            view.update(cx, |editor, _| editor.analysis.source_bounds = None);
        });
        cx.executor()
            .advance_clock(crate::SOURCE_NAVIGATION_LAYOUT_DELAY);
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        assert_search_match_centered(&view, &match_range, cx);
    });
}

#[gpui_kit::test]
fn workspace_search_navigation_waits_for_fresh_layout_after_preview_resize(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (content, match_range) = search_navigation_fixture();

    with_vim_editor(cx, &content, |view, cx| {
        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.set_mode(EditorMode::Preview, window, cx);
            });
            let _ = window.draw(cx);
        });
        cx.simulate_resize(gpui_kit::size(gpui_kit::px(720.), gpui_kit::px(540.)));
        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.navigate_to_range(match_range.clone(), window, cx);
                assert!(
                    editor.analysis.source_bounds.is_none(),
                    "navigation from Preview should discard stale source geometry"
                );
            });
            let _ = window.draw(cx);
        });

        for _ in 0..4 {
            cx.executor()
                .advance_clock(crate::SOURCE_NAVIGATION_LAYOUT_DELAY);
            cx.run_until_parked();
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
        }

        assert_search_match_centered(&view, &match_range, cx);
    });
}

#[gpui_kit::test]
fn workspace_search_navigation_respects_user_scroll(cx: &mut gpui_kit::TestAppContext) {
    let (content, match_range) = search_navigation_fixture();

    with_vim_editor(cx, &content, |view, cx| {
        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.navigate_to_range(match_range.clone(), window, cx);
            });
            let _ = window.draw(cx);
        });
        cx.run_until_parked();

        let (source_bounds, before_scroll, generation) = view.read_with(cx, |editor, cx| {
            (
                editor
                    .analysis
                    .source_bounds
                    .expect("source viewport should be laid out"),
                editor.editor.read(cx).scroll_offset().y,
                editor.analysis.source_navigation_generation,
            )
        });
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(
                source_bounds.origin.x + source_bounds.size.width / 2.,
                source_bounds.origin.y + source_bounds.size.height / 2.,
            ),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                gpui_kit::px(0.),
                gpui_kit::px(-180.),
            )),
            ..Default::default()
        });
        cx.run_until_parked();

        let (after_scroll, generation_after_scroll) = view.read_with(cx, |editor, cx| {
            (
                editor.editor.read(cx).scroll_offset().y,
                editor.analysis.source_navigation_generation,
            )
        });
        assert_ne!(
            after_scroll, before_scroll,
            "wheel input should scroll the source"
        );
        assert_ne!(generation_after_scroll, generation);

        cx.executor()
            .advance_clock(crate::SOURCE_NAVIGATION_LAYOUT_DELAY);
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let final_scroll =
            view.read_with(cx, |editor, cx| editor.editor.read(cx).scroll_offset().y);

        assert_eq!(
            final_scroll, after_scroll,
            "delayed centering must not undo scrolling"
        );

        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.navigate_to_range(match_range.clone(), window, cx);
            });
            let _ = window.draw(cx);
        });
        cx.run_until_parked();

        let (source_bounds, generation) = view.read_with(cx, |editor, _| {
            (
                editor
                    .analysis
                    .source_bounds
                    .expect("source viewport should be laid out"),
                editor.analysis.source_navigation_generation,
            )
        });
        cx.simulate_event(gpui_kit::ScrollEvent {
            position: gpui_kit::point(
                source_bounds.origin.x + source_bounds.size.width / 2.,
                source_bounds.origin.y + source_bounds.size.height / 2.,
            ),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(
                gpui_kit::px(220.),
                gpui_kit::px(-80.),
            )),
            ..Default::default()
        });

        let (after_diagonal_scroll, diagonal_generation) = view.read_with(cx, |editor, cx| {
            (
                editor.editor.read(cx).scroll_offset().y,
                editor.analysis.source_navigation_generation,
            )
        });
        assert_ne!(
            diagonal_generation, generation,
            "horizontal-dominant wheel input should cancel pending search alignment"
        );

        cx.executor()
            .advance_clock(crate::SOURCE_NAVIGATION_LAYOUT_DELAY);
        cx.run_until_parked();
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let final_diagonal_scroll =
            view.read_with(cx, |editor, cx| editor.editor.read(cx).scroll_offset().y);
        assert_eq!(
            final_diagonal_scroll, after_diagonal_scroll,
            "delayed centering must not move the source after horizontal-dominant wheel input"
        );
    });
}

#[gpui_kit::test]
fn workspace_search_navigation_respects_pointer_input(cx: &mut gpui_kit::TestAppContext) {
    let (content, match_range) = search_navigation_fixture();

    with_vim_editor(cx, &content, |view, cx| {
        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.navigate_to_range(match_range.clone(), window, cx);
            });
            let _ = window.draw(cx);
        });

        let (bounds, generation) = view.read_with(cx, |editor, _| {
            (
                editor
                    .analysis
                    .source_bounds
                    .expect("source viewport should be laid out"),
                editor.analysis.source_navigation_generation,
            )
        });
        cx.simulate_mouse_down(
            gpui_kit::point(
                bounds.origin.x + bounds.size.width - gpui_kit::px(4.),
                bounds.origin.y + bounds.size.height / 2.,
            ),
            gpui_kit::MouseButton::Left,
            Default::default(),
        );
        assert_ne!(
            view.read_with(cx, |editor, _| editor.analysis.source_navigation_generation),
            generation,
            "source pointer input must cancel delayed search centering"
        );
    });
}

fn set_vim_test_content(
    view: &gpui_kit::Entity<DocumentEditorView>,
    content: &str,
    position: Position,
    cx: &mut gpui_kit::VisualTestContext,
) {
    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test(content, window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(position, window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
}

fn vim_test_value(
    view: &gpui_kit::Entity<DocumentEditorView>,
    cx: &gpui_kit::VisualTestContext,
) -> String {
    view.read_with(cx, |editor, cx| editor.editor.read(cx).value().to_string())
}

#[gpui_kit::test]
fn smart_pairing_respects_vim_mode_and_skips_existing_closers(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "", |view, cx| {
        cx.simulate_keystrokes("shift-9->(");
        assert_eq!(vim_test_value(&view, cx), "");

        cx.update(|window, cx| {
            AppSettings::set_editor_vim_mode(false, cx);
            view.update(cx, |editor, cx| {
                editor.sync_vim_setting(window, cx);
                editor.kind = DocumentKind::Markdown;
                editor.mode = EditorMode::Source;
                editor.replace_content_for_test("", window, cx);
                editor.reset_vim_command();
                editor.focus_source_mode(window, cx);
            });
            let _ = window.draw(cx);
        });

        cx.simulate_keystrokes("shift-9->(");
        assert_eq!(vim_test_value(&view, cx), "()");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            1
        );

        cx.simulate_keystrokes("shift-0->)");
        assert_eq!(vim_test_value(&view, cx), "()");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            2
        );

        set_vim_test_content(&view, "", Position::new(0, 0), cx);
        cx.simulate_keystrokes("[");
        assert_eq!(vim_test_value(&view, cx), "[]");

        set_vim_test_content(&view, "", Position::new(0, 0), cx);
        cx.simulate_keystrokes("shift-[->{");
        assert_eq!(vim_test_value(&view, cx), "{}");

        set_vim_test_content(&view, "", Position::new(0, 0), cx);
        cx.simulate_keystrokes("ctrl-alt-8->[");
        assert_eq!(vim_test_value(&view, cx), "[]");

        set_vim_test_content(&view, "", Position::new(0, 0), cx);
        cx.simulate_keystrokes("ctrl-alt-7->{");
        assert_eq!(vim_test_value(&view, cx), "{}");
    });
}

#[gpui_kit::test]
fn smart_link_paste_wraps_selected_markdown_text(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "Read this", |view, cx| {
        cx.update(|window, cx| {
            AppSettings::set_editor_vim_mode(false, cx);
            view.update(cx, |editor, cx| {
                editor.sync_vim_setting(window, cx);
                editor.kind = DocumentKind::Markdown;
                editor.mode = EditorMode::Source;
                editor.replace_content_for_test("Read this", window, cx);
                editor.select_source_range(0..9, window, cx);
                editor.focus_source_mode(window, cx);
            });
            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                "https://example.com/read-this".to_string(),
            ));
            let _ = window.draw(cx);
        });

        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.on_action_paste(&Paste, window, cx);
            });
        });

        assert_eq!(
            vim_test_value(&view, cx),
            "[Read this](https://example.com/read-this)"
        );
    });
}

#[gpui_kit::test]
fn line_move_action_updates_text_and_cursor_in_source_mode(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "", |view, cx| {
        cx.update(|window, cx| {
            AppSettings::set_editor_vim_mode(false, cx);
            view.update(cx, |editor, cx| {
                editor.sync_vim_setting(window, cx);
                editor.kind = DocumentKind::Markdown;
                editor.mode = EditorMode::Source;
                editor.replace_content_for_test("one\ntwo\nthree", window, cx);
                editor.editor.update(cx, |input, cx| {
                    input.set_cursor_position(Position::new(1, 1), window, cx);
                });
                editor.focus_source_mode(window, cx);
            });
            let _ = window.draw(cx);
        });

        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.on_action_move_line_down(&MoveLineDown, window, cx);
            });
        });

        assert_eq!(vim_test_value(&view, cx), "one\nthree\ntwo");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            "one\nthree\n".len() + 1
        );
    });
}

#[gpui_kit::test]
fn task_toggle_action_updates_the_current_markdown_task(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "", |view, cx| {
        cx.update(|window, cx| {
            AppSettings::set_editor_vim_mode(false, cx);
            view.update(cx, |editor, cx| {
                editor.sync_vim_setting(window, cx);
                editor.kind = DocumentKind::Markdown;
                editor.mode = EditorMode::Source;
                editor.replace_content_for_test("- [ ] Draft conclusion", window, cx);
                editor.editor.update(cx, |input, cx| {
                    input.set_cursor_position(Position::new(0, 5), window, cx);
                });
                editor.focus_source_mode(window, cx);
            });
            let _ = window.draw(cx);
        });

        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.on_action_toggle_task(&ToggleTask, window, cx);
            });
        });
        assert_eq!(vim_test_value(&view, cx), "- [x] Draft conclusion");

        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.on_action_toggle_task(&ToggleTask, window, cx);
            });
        });
        assert_eq!(vim_test_value(&view, cx), "- [ ] Draft conclusion");
    });
}

#[gpui_kit::test]
fn counted_linewise_yank_and_paste_execute_through_the_keymap(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "one two\nthree four\nfive", |view, cx| {
        cx.simulate_keystrokes("2 y y");

        assert_eq!(vim_test_value(&view, cx), "one two\nthree four\nfive");
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
            Some("one two\nthree four\n".to_string())
        );

        cx.simulate_keystrokes("shift-g p");

        assert_eq!(
            vim_test_value(&view, cx),
            "one two\nthree four\nfive\none two\nthree four"
        );
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            "one two\nthree four\nfive\n".len()
        );
    });
}

#[gpui_kit::test]
fn insert_line_start_open_line_and_direct_changes_round_trip(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "  alpha\nbeta", |view, cx| {
        cx.simulate_keystrokes("shift-i");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape");
        assert_eq!(vim_test_value(&view, cx), "  Xalpha\nbeta");

        set_vim_test_content(&view, "alpha beta\ngamma", Position::new(0, 0), cx);
        cx.simulate_keystrokes("shift-d");
        assert_eq!(vim_test_value(&view, cx), "\ngamma");
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
            Some("alpha beta".to_string())
        );

        set_vim_test_content(&view, "alpha beta\ngamma", Position::new(0, 0), cx);
        cx.simulate_keystrokes("shift-c");
        assert_eq!(
            view.read_with(cx, |editor, _| editor.vim_mode()),
            VimMode::Insert
        );
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape");
        assert_eq!(vim_test_value(&view, cx), "X\ngamma");

        set_vim_test_content(&view, "alpha\ngamma", Position::new(0, 0), cx);
        cx.simulate_keystrokes("o");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape");
        assert_eq!(vim_test_value(&view, cx), "alpha\nX\ngamma");
    });
}

#[gpui_kit::test]
fn visual_paste_replaces_the_inclusive_selection(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "abcd", |view, cx| {
        cx.update(|_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(
                "X".to_string(),
                VIM_CLIPBOARD_CHARACTERWISE.to_string(),
            ));
        });

        cx.simulate_keystrokes("v l p");

        assert_eq!(vim_test_value(&view, cx), "Xcd");
        assert_eq!(
            view.read_with(cx, |editor, _| editor.vim_mode()),
            VimMode::Normal
        );
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            0
        );
    });
}

#[gpui_kit::test]
fn explicit_line_counts_distinguish_g_from_bare_g_in_motions_and_operators(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_vim_editor(cx, "first\nmiddle\nlast", |view, cx| {
        cx.simulate_keystrokes("shift-g");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            "first\nmiddle\n".len()
        );

        cx.simulate_keystrokes("1 shift-g");

        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            0
        );

        cx.simulate_keystrokes("2 shift-g");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            "first\n".len()
        );

        set_vim_test_content(&view, "first\nmiddle\nlast", Position::new(1, 0), cx);
        cx.simulate_keystrokes("d 1 shift-g");
        assert_eq!(vim_test_value(&view, cx), "last");
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
            Some("first\nmiddle\n".to_string())
        );
    });
}

#[gpui_kit::test]
fn invalid_operator_sequences_consume_the_key_and_clear_counts(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "abc", |view, cx| {
        cx.update(|_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(
                "X".to_string(),
                VIM_CLIPBOARD_CHARACTERWISE.to_string(),
            ));
        });

        cx.simulate_keystrokes("d p");

        assert_eq!(vim_test_value(&view, cx), "abc");
        assert_eq!(
            view.read_with(cx, |editor, _| editor.vim_state.state.command_text()),
            ""
        );
        cx.simulate_keystrokes("x");
        assert_eq!(vim_test_value(&view, cx), "bc");

        set_vim_test_content(&view, "abc", Position::new(0, 0), cx);
        cx.simulate_keystrokes("2 d p x");
        assert_eq!(vim_test_value(&view, cx), "bc");

        set_vim_test_content(&view, "abc", Position::new(0, 0), cx);
        cx.simulate_keystrokes("d x");
        assert_eq!(vim_test_value(&view, cx), "abc");
        cx.simulate_keystrokes("x");
        assert_eq!(vim_test_value(&view, cx), "bc");
    });
}

#[gpui_kit::test]
fn open_line_preserves_crlf_above_below_and_at_the_final_line(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "one\r\ntwo", |view, cx| {
        cx.simulate_keystrokes("o");
        assert_eq!(vim_test_value(&view, cx), "one\r\n\r\ntwo");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape");
        assert_eq!(vim_test_value(&view, cx), "one\r\nX\r\ntwo");

        set_vim_test_content(&view, "one\r\ntwo", Position::new(1, 0), cx);
        cx.simulate_keystrokes("shift-o");
        assert_eq!(vim_test_value(&view, cx), "one\r\n\r\ntwo");
        cx.simulate_input("Y");
        cx.simulate_keystrokes("escape");
        assert_eq!(vim_test_value(&view, cx), "one\r\nY\r\ntwo");

        set_vim_test_content(&view, "one\r\ntwo", Position::new(1, 0), cx);
        cx.simulate_keystrokes("o");
        assert_eq!(vim_test_value(&view, cx), "one\r\ntwo\r\n");
        cx.simulate_input("Z");
        cx.simulate_keystrokes("escape");
        assert_eq!(vim_test_value(&view, cx), "one\r\ntwo\r\nZ");

        set_vim_test_content(&view, "one\r\ntwo", Position::new(0, 0), cx);
        cx.simulate_keystrokes("shift-o");
        assert_eq!(vim_test_value(&view, cx), "\r\none\r\ntwo");
        cx.simulate_input("A");
        cx.simulate_keystrokes("escape");
        assert_eq!(vim_test_value(&view, cx), "A\r\none\r\ntwo");
    });
}

#[gpui_kit::test]
fn character_find_repeats_reverses_and_composes_with_operators(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "", |view, cx| {
        set_vim_test_content(&view, "a-b-a-b tail", Position::new(0, 0), cx);
        cx.simulate_keystrokes("f b");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            2
        );
        cx.simulate_keystrokes(";");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            6
        );
        cx.simulate_keystrokes(",");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            2
        );

        cx.simulate_keystrokes("f z");
        cx.simulate_keystrokes(";");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            6,
            "a failed find must preserve the previous successful find"
        );

        set_vim_test_content(&view, "abXcdXef", Position::new(0, 0), cx);
        cx.simulate_keystrokes("d t shift-x->X");
        assert_eq!(vim_test_value(&view, cx), "XcdXef");
        set_vim_test_content(&view, "abXcdXef", Position::new(0, 0), cx);
        cx.simulate_keystrokes("d 2 f shift-x->X");
        assert_eq!(vim_test_value(&view, cx), "ef");

        set_vim_test_content(&view, "(a)b", Position::new(0, 0), cx);
        cx.simulate_keystrokes("f shift-0->)");
        assert_eq!(
            view.read_with(cx, |editor, cx| editor.editor.read(cx).cursor()),
            2
        );
    });
}

#[gpui_kit::test]
fn replace_character_handles_counts_unicode_crlf_visual_ranges_and_failure(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_vim_editor(cx, "", |view, cx| {
        set_vim_test_content(&view, "a中bc", Position::new(0, 0), cx);
        cx.simulate_keystrokes("2 r x");
        assert_eq!(vim_test_value(&view, cx), "xxbc");
        assert_eq!(
            cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
            Some("a中".to_string())
        );

        set_vim_test_content(&view, "abc", Position::new(0, 1), cx);
        cx.simulate_keystrokes("r λ");
        assert_eq!(vim_test_value(&view, cx), "aλc");

        set_vim_test_content(&view, "ab\r\ncd", Position::new(0, 1), cx);
        cx.simulate_keystrokes("r enter");
        assert_eq!(vim_test_value(&view, cx), "a\r\n\r\ncd");

        set_vim_test_content(&view, "abcd\r\nef", Position::new(0, 0), cx);
        cx.simulate_keystrokes("v 2 l r z");
        assert_eq!(vim_test_value(&view, cx), "zzzd\r\nef");

        set_vim_test_content(&view, "ab", Position::new(0, 1), cx);
        cx.simulate_keystrokes("2 r x");
        assert_eq!(vim_test_value(&view, cx), "ab", "r must fail atomically");
    });
}

#[gpui_kit::test]
fn dot_repeats_normal_operator_find_and_visual_changes(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "", |view, cx| {
        set_vim_test_content(&view, "one two", Position::new(0, 0), cx);
        cx.simulate_keystrokes("x");
        cx.simulate_keystrokes("w .");
        assert_eq!(vim_test_value(&view, cx), "ne wo");
        cx.simulate_keystrokes("u");
        assert_eq!(vim_test_value(&view, cx), "ne two");

        set_vim_test_content(&view, "one\ntwo\nthree\n", Position::new(0, 0), cx);
        cx.simulate_keystrokes("d d .");
        assert_eq!(vim_test_value(&view, cx), "three\n");

        set_vim_test_content(&view, "aXbXcX", Position::new(0, 0), cx);
        cx.simulate_keystrokes("d f shift-x->X .");
        assert_eq!(vim_test_value(&view, cx), "cX");

        set_vim_test_content(&view, "abcdef", Position::new(0, 0), cx);
        cx.simulate_keystrokes("v l d l .");
        assert_eq!(vim_test_value(&view, cx), "cf");
    });
}

#[gpui_kit::test]
fn dot_replays_insert_change_open_line_unicode_and_replacement(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "", |view, cx| {
        set_vim_test_content(&view, "one two", Position::new(0, 0), cx);
        cx.simulate_keystrokes("3 i");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape");
        assert_eq!(vim_test_value(&view, cx), "XXXone two");

        set_vim_test_content(&view, "one two", Position::new(0, 0), cx);
        cx.simulate_keystrokes("i");
        cx.simulate_input("λ");
        cx.simulate_keystrokes("escape w .");
        assert_eq!(vim_test_value(&view, cx), "λone λtwo");

        set_vim_test_content(&view, "one two three", Position::new(0, 0), cx);
        cx.simulate_keystrokes("c w");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape w .");
        assert_eq!(vim_test_value(&view, cx), "Xtwo X");

        set_vim_test_content(&view, "one\r\ntwo", Position::new(0, 0), cx);
        cx.simulate_keystrokes("o");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape shift-g .");
        assert_eq!(vim_test_value(&view, cx), "one\r\nX\r\ntwo\r\nX");

        set_vim_test_content(&view, "abcd", Position::new(0, 0), cx);
        cx.simulate_keystrokes("r x l .");
        assert_eq!(vim_test_value(&view, cx), "xxcd");
    });
}

#[gpui_kit::test]
fn dot_count_overrides_the_original_count_and_failed_commands_do_not_replace_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_vim_editor(cx, "", |view, cx| {
        set_vim_test_content(&view, "abcdefghij", Position::new(0, 0), cx);
        cx.simulate_keystrokes("2 x l 3 .");
        assert_eq!(vim_test_value(&view, cx), "cghij");

        set_vim_test_content(&view, "abcdef", Position::new(0, 0), cx);
        cx.simulate_keystrokes("x d p .");
        assert_eq!(vim_test_value(&view, cx), "cdef");
    });
}

#[gpui_kit::test]
fn dot_repeats_text_objects_line_changes_paste_and_join(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "", |view, cx| {
        set_vim_test_content(&view, "say \"one\" then \"two\"", Position::new(0, 6), cx);
        cx.simulate_keystrokes("d i shift-'->\" w w .");
        assert_eq!(vim_test_value(&view, cx), "say \"\" then \"\"");

        set_vim_test_content(&view, "one tail\nnext tail", Position::new(0, 4), cx);
        cx.simulate_keystrokes("shift-c");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape j 0 w .");
        assert_eq!(vim_test_value(&view, cx), "one X\nnext X");

        set_vim_test_content(&view, "a\n  b\nc\n  d", Position::new(0, 0), cx);
        cx.simulate_keystrokes("shift-j j .");
        assert_eq!(vim_test_value(&view, cx), "a b\nc d");

        set_vim_test_content(&view, "one two", Position::new(0, 0), cx);
        cx.simulate_keystrokes("y w shift-4->$ p .");
        assert_eq!(vim_test_value(&view, cx), "one twoone one ");
    });
}

#[gpui_kit::test]
fn dot_captures_insert_backspace_markdown_continuation_and_insert_counts(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_vim_editor(cx, "", |view, cx| {
        set_vim_test_content(&view, "one two", Position::new(0, 0), cx);
        cx.simulate_keystrokes("i");
        cx.simulate_input("abc");
        cx.simulate_keystrokes("backspace escape w .");
        assert_eq!(vim_test_value(&view, cx), "abone abtwo");

        set_vim_test_content(&view, "one two", Position::new(0, 0), cx);
        cx.simulate_keystrokes("i");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape w 3 .");
        assert_eq!(vim_test_value(&view, cx), "Xone XXXtwo");

        cx.update(|window, cx| {
            view.update(cx, |editor, cx| {
                editor.kind = crate::DocumentKind::Markdown;
                editor.replace_content_for_test("- one\n- two", window, cx);
                editor.editor.update(cx, |input, cx| {
                    input.set_cursor_position(Position::new(0, 5), window, cx);
                });
                editor.reset_vim_command();
                editor.focus_source_mode(window, cx);
            });
        });
        cx.simulate_keystrokes("shift-a enter");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape shift-g .");
        assert_eq!(vim_test_value(&view, cx), "- one\n- X\n- two\n- X");

        set_vim_test_content(&view, "one", Position::new(0, 0), cx);
        cx.simulate_keystrokes("o");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape 2 .");
        assert_eq!(vim_test_value(&view, cx), "one\nX\nX\nX");
    });
}

#[gpui_kit::test]
fn visual_line_dot_is_one_modal_undo_step_and_redoes_as_one_step(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_vim_editor(cx, "one\ntwo\nthree\nfour\n", |view, cx| {
        cx.simulate_keystrokes("shift-v j d .");
        assert_eq!(vim_test_value(&view, cx), "");
        cx.simulate_keystrokes("u");
        assert_eq!(vim_test_value(&view, cx), "three\nfour\n");
        cx.simulate_keystrokes("ctrl-r");
        assert_eq!(vim_test_value(&view, cx), "");
    });
}

#[gpui_kit::test]
fn compound_dot_replay_emits_one_editor_change(cx: &mut gpui_kit::TestAppContext) {
    with_vim_editor(cx, "one two", |view, cx| {
        let changes = Rc::new(Cell::new(0));
        cx.update(|_, cx| {
            let input = view.read(cx).editor.clone();
            let changes = changes.clone();
            cx.subscribe(&input, move |_, event: &InputEvent, _| {
                if matches!(event, InputEvent::Change) {
                    changes.set(changes.get() + 1);
                }
            })
            .detach();
        });

        cx.simulate_keystrokes("c i w");
        cx.simulate_input("X");
        cx.simulate_keystrokes("escape");
        changes.set(0);

        cx.simulate_keystrokes("w .");
        assert_eq!(vim_test_value(&view, cx), "X X");
        assert_eq!(changes.get(), 1);
    });
}

#[gpui_kit::test]
fn cancelled_and_failed_character_arguments_preserve_the_last_change(
    cx: &mut gpui_kit::TestAppContext,
) {
    with_vim_editor(cx, "abcdef", |view, cx| {
        cx.simulate_keystrokes("x f escape l .");
        assert_eq!(vim_test_value(&view, cx), "bdef");

        set_vim_test_content(&view, "abc", Position::new(0, 0), cx);
        cx.simulate_keystrokes("x 9 r z .");
        assert_eq!(vim_test_value(&view, cx), "c");
    });
}

#[gpui_kit::test]
fn modal_focus_edits_history_clipboard_search_and_live_settings(cx: &mut gpui_kit::TestAppContext) {
    let runtime = tokio::runtime::Runtime::new().expect("Tokio test runtime should start");
    let _runtime_guard = runtime.enter();
    cx.executor().allow_parking();
    let (db, note_id) = runtime
        .block_on(async {
            let db = Database::connect("sqlite::memory:").await?;
            Migrator::up(&db, None).await?;
            let note = note::ActiveModel {
                title: Set("Vim test".into()),
                cached_content: Set("alpha beta".into()),
                created_at: Set(1),
                updated_at: Set(1),
                ..Default::default()
            }
            .insert(&db)
            .await?;
            Ok::<_, anyhow::Error>((db, note.id as u32))
        })
        .expect("Vim test database should initialize");
    let settings_dir = std::env::temp_dir().join(format!(
        "castle-vim-mode-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock should be after the Unix epoch")
            .as_nanos()
    ));
    let mut editor_view = None;
    cx.update(|cx| {
        cx.set_global(gpui_kit::component::Theme::default());
        gpui_kit::init(cx);
        cx.set_global(AppSettings::load(settings_dir));
        AppSettings::set_editor_vim_mode(true, cx);
        AppSettings::set_editor_status_line_visible(false, cx);
        cx.bind_keys(crate::action::vim_key_bindings());
        cx.set_global(AppRuntime::new(Arc::new(db), PathBuf::new()));
    });
    let window = cx.add_window(|window, cx| {
        let view = DocumentEditorView::view(note_id, window, cx);
        editor_view = Some(view.clone());
        gpui_kit::component::Root::new(view, window, cx)
    });
    let view = editor_view.expect("document editor should exist");
    let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);

    for _ in 0..100 {
        cx.run_until_parked();
        if view.read_with(&cx, |editor, _| !editor.persistence.is_loading) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }

    let changes = Rc::new(Cell::new(0));
    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("alpha beta", window, cx);
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
            let input = editor.editor.clone();
            let changes = changes.clone();
            cx.subscribe(&input, move |_, _, event: &InputEvent, _| {
                if matches!(event, InputEvent::Change) {
                    changes.set(changes.get() + 1);
                }
            })
            .detach();
        });
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });

    assert!(cx.debug_bounds("vim-mode-overlay").is_some());
    assert!(cx.update(|window, cx| view.read(cx).focus_handle.is_focused(window)));
    assert!(!cx.update(|window, cx| view.read(cx).editor.focus_handle(cx).is_focused(window)));

    cx.simulate_input("q");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "alpha beta"
    );
    assert_eq!(changes.get(), 0);

    cx.simulate_keystrokes("l y w");
    assert_eq!(changes.get(), 0);
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("lpha ".to_string())
    );

    cx.simulate_keystrokes("x");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "apha beta"
    );
    assert_eq!(changes.get(), 1);

    cx.simulate_keystrokes("u");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "alpha beta"
    );
    assert_eq!(changes.get(), 2);

    cx.simulate_keystrokes("ctrl-r");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "apha beta"
    );
    cx.simulate_keystrokes("u");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "alpha beta"
    );

    cx.simulate_keystrokes("i");
    assert!(cx.update(|window, cx| view.read(cx).editor.focus_handle(cx).is_focused(window)));
    cx.simulate_input("Z");
    cx.simulate_keystrokes("escape");
    assert_eq!(
        view.read_with(&cx, |editor, _| editor.vim_mode()),
        VimMode::Normal
    );
    assert!(cx.update(|window, cx| view.read(cx).focus_handle.is_focused(window)));
    let after_insert = view.read_with(&cx, |editor, cx| editor.editor.read(cx).value().to_string());
    cx.simulate_input("q");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        after_insert
    );

    cx.simulate_keystrokes("ctrl-f");
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    let search_focus = cx.update(|window, cx| {
        let editor = view.read(cx);
        (
            editor.focus_handle.is_focused(window),
            editor.editor.focus_handle(cx).is_focused(window),
            editor.vim_state.search_active,
        )
    });
    assert!(
        search_focus.0,
        "unexpected search-close focus state: {search_focus:?}"
    );

    cx.update(|window, cx| {
        AppSettings::set_editor_vim_mode(false, cx);
        view.update(cx, |editor, cx| editor.sync_vim_setting(window, cx));
    });
    assert!(!view.read_with(&cx, |editor, _| editor.vim_is_enabled()));
    assert!(cx.update(|window, cx| view.read(cx).editor.focus_handle(cx).is_focused(window)));
    cx.simulate_input("!");
    assert_ne!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        after_insert
    );

    cx.update(|window, cx| {
        AppSettings::set_editor_vim_mode(true, cx);
        view.update(cx, |editor, cx| editor.sync_vim_setting(window, cx));
    });
    assert_eq!(
        view.read_with(&cx, |editor, _| editor.vim_mode()),
        VimMode::Normal
    );
    assert!(cx.update(|window, cx| view.read(cx).focus_handle.is_focused(window)));

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.kind = crate::DocumentKind::Markdown;
            editor.mode = EditorMode::Source;
            editor.replace_content_for_test("- item", window, cx);
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    cx.simulate_keystrokes("shift-a enter");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "- item\n- "
    );
    assert_eq!(
        view.read_with(&cx, |editor, _| editor.vim_mode()),
        VimMode::Insert
    );
    cx.simulate_keystrokes("escape v l");
    assert_eq!(
        view.read_with(&cx, |editor, _| editor.vim_mode()),
        VimMode::Visual
    );
    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.set_mode(EditorMode::Preview, window, cx);
        });
    });
    assert_eq!(
        view.read_with(&cx, |editor, _| editor.vim_mode()),
        VimMode::Normal
    );
    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.set_mode(EditorMode::Source, window, cx);
        });
    });
    assert!(cx.update(|window, cx| view.read(cx).focus_handle.is_focused(window)));

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("Further testing showed", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 0), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
        let _ = window.draw(cx);
    });
    cx.simulate_keystrokes("v");
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    cx.simulate_keystrokes("i w");
    cx.update(|window, cx| {
        let _ = window.draw(cx);
    });
    view.read_with(&cx, |editor, cx| {
        let range = editor
            .vim_visual_range(cx)
            .expect("viw should leave a Visual selection");
        assert_eq!(range, 0.."Further".len());
        let input = editor.editor.read(cx);
        let source_bounds = editor
            .analysis
            .source_bounds
            .expect("source bounds should be available after drawing");
        let selection = crate::view::vim_selection_bounds(input, range, source_bounds);
        let cursor = crate::view::vim_cursor_bounds(input, input.cursor())
            .expect("Visual cursor should have bounds");
        assert_eq!(selection.len(), 1);
        assert!(selection[0].size.width > cursor.size.width * 4.);
        assert_eq!(selection[0].size.height, cursor.size.height);
    });
    cx.simulate_keystrokes("y");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("Further".to_string())
    );
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "Further testing showed"
    );

    cx.simulate_keystrokes("w d i w");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "Further  showed"
    );

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("one.two  three", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 0), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_motion = changes.get();
    cx.simulate_keystrokes("shift-w shift-e 2 shift-b");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).cursor()),
        0
    );
    assert_eq!(changes.get(), before_motion);

    let before_delete_word = changes.get();
    cx.simulate_keystrokes("d shift-w");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "three"
    );
    assert_eq!(changes.get(), before_delete_word + 1);

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("a中b", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 2), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_delete_previous = changes.get();
    cx.simulate_keystrokes("shift-x");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "ab"
    );
    assert_eq!(changes.get(), before_delete_previous + 1);

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("a中bc", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 0), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_substitute = changes.get();
    cx.simulate_keystrokes("2 s");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "bc"
    );
    assert_eq!(changes.get(), before_substitute + 1);
    assert_eq!(
        view.read_with(&cx, |editor, _| editor.vim_mode()),
        VimMode::Insert
    );
    cx.simulate_input("Z");
    cx.simulate_keystrokes("escape");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "Zbc"
    );

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("  one\r\nnext", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 3), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_substitute_line = changes.get();
    cx.simulate_keystrokes("shift-s");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "  \r\nnext"
    );
    assert_eq!(changes.get(), before_substitute_line + 1);
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).cursor()),
        2
    );
    cx.simulate_input("X");
    cx.simulate_keystrokes("escape");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "  X\r\nnext"
    );

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("one\ntwo", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 0), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_yank_line = changes.get();
    cx.simulate_keystrokes("shift-y");
    assert_eq!(changes.get(), before_yank_line);
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("one\n".to_string())
    );

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("one  \r\n\t two \r\n中", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 0), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_join = changes.get();
    cx.simulate_keystrokes("3 shift-j");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "one two 中"
    );
    assert_eq!(changes.get(), before_join + 1);

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test(
                "zero\none \"Further testing\" tail\nthree",
                window,
                cx,
            );
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(1, 8), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_quote_selection = changes.get();
    cx.simulate_keystrokes("v i shift-'->\"");
    assert_eq!(
        view.read_with(&cx, |editor, _| editor.vim_mode()),
        VimMode::Visual
    );
    view.read_with(&cx, |editor, cx| {
        let range = editor
            .vim_visual_range(cx)
            .expect("vi double quote should select its contents");
        assert_eq!(
            editor.editor.read(cx).text().slice(range).to_string(),
            "Further testing"
        );
    });
    assert_eq!(changes.get(), before_quote_selection);
    cx.simulate_keystrokes("y");
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("Further testing".to_string())
    );

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("(\"I will testign some braces\")", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 10), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_parenthesis_selection = changes.get();
    cx.simulate_keystrokes("v i shift-9->(");
    view.read_with(&cx, |editor, cx| {
        let range = editor
            .vim_visual_range(cx)
            .expect("vi parenthesis should select its contents");
        assert_eq!(
            editor.editor.read(cx).text().slice(range).to_string(),
            "\"I will testign some braces\""
        );
    });
    assert_eq!(changes.get(), before_parenthesis_selection);
    cx.simulate_keystrokes("escape");

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("  alpha", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 4), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_symbol_motions = changes.get();
    cx.simulate_keystrokes("shift-6->^ shift-4->$");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).cursor()),
        6
    );
    assert_eq!(changes.get(), before_symbol_motions);

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("say \"naïve 中\" now", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 7), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_delete_quote = changes.get();
    cx.simulate_keystrokes("d i shift-'->\"");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "say \"\" now"
    );
    assert_eq!(changes.get(), before_delete_quote + 1);
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("naïve 中".to_string())
    );

    cx.update(|window, cx| {
        view.update(cx, |editor, cx| {
            editor.replace_content_for_test("one\r\n two\r\nthree", window, cx);
            editor.editor.update(cx, |input, cx| {
                input.set_cursor_position(Position::new(0, 1), window, cx);
            });
            editor.reset_vim_command();
            editor.focus_source_mode(window, cx);
        });
    });
    let before_visual_line = changes.get();
    cx.simulate_keystrokes("shift-v j");
    assert_eq!(
        view.read_with(&cx, |editor, _| editor.vim_mode()),
        VimMode::VisualLine
    );
    view.read_with(&cx, |editor, cx| {
        let range = editor
            .vim_visual_range(cx)
            .expect("Vj should select two complete lines");
        assert_eq!(
            editor.editor.read(cx).text().slice(range).to_string(),
            "one\r\n two\r\n"
        );
    });
    assert_eq!(changes.get(), before_visual_line);
    cx.simulate_keystrokes("d");
    assert_eq!(
        view.read_with(&cx, |editor, cx| editor.editor.read(cx).value()),
        "three"
    );
    assert_eq!(changes.get(), before_visual_line + 1);
    assert_eq!(
        cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("one\r\n two\r\n".to_string())
    );
}
