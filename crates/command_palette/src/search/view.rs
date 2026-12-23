use gpui_kit::base::{RangeHighlight, TextViewState};
use gpui_kit::component::{
    ActiveTheme, Icon, IconName, Sizable as _, h_flex, input::Input,
    scroll::ScrollableElement as _, text::TextView, v_flex,
};
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement, IntoElement, MouseButton, ParentElement,
    StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px, relative,
};

use super::preview::{
    SearchPreviewBlock, highlighted_exact_search_text, search_preview_highlight_ranges,
    search_preview_markdown_style, search_result_row_text,
};
use storage::workspace::search::SearchResult;

use crate::CommandPaletteView;

impl CommandPaletteView {
    pub(crate) fn refresh_search_preview(&mut self, cx: &mut Context<Self>) {
        let previous_match = self.search_preview_cache.match_markdown_shared();
        let result_index = self
            .selected_index
            .min(self.search_results.len().saturating_sub(1));
        let Some(result) = self.search_results.get(result_index) else {
            self.search_preview_cache.clear();
            self.discard_search_preview_text();
            self.search_preview_scroll_pending.set(false);
            return;
        };
        let updated = self.search_preview_cache.update_result(result, &self.query);
        if !updated {
            return;
        }

        let current_match = self.search_preview_cache.match_markdown_shared();
        if previous_match.as_deref() != current_match.as_deref() {
            if let Some(markdown) = current_match {
                self.replace_search_preview_text(markdown.as_ref(), cx);
            } else {
                self.discard_search_preview_text();
            }
        } else if let Some(state) = self.search_preview_text.clone() {
            self.refresh_search_preview_highlights(state, cx);
        }
    }

    pub(crate) fn clear_search_preview(&mut self, _cx: &mut Context<Self>) {
        self.search_preview_cache.clear();
        self.discard_search_preview_text();
        self.search_preview_scroll_pending.set(false);
    }

    fn discard_search_preview_text(&mut self) {
        self.search_preview_text_observer = None;
        self.search_preview_text = None;
        self.search_preview_applied_highlights = None;
    }

    fn replace_search_preview_text(&mut self, markdown: &str, cx: &mut Context<Self>) {
        let state = cx.new(|cx| TextViewState::markdown(markdown, cx));
        self.search_preview_text_observer = None;
        self.search_preview_text = Some(state.clone());
        self.search_preview_applied_highlights = None;
        self.search_preview_text_observer = Some(cx.observe(&state, |this, state, cx| {
            this.refresh_search_preview_highlights(state, cx);
        }));
        self.refresh_search_preview_highlights(state, cx);
    }

    pub(crate) fn refresh_search_preview_highlights(
        &mut self,
        state: Entity<TextViewState>,
        cx: &mut Context<Self>,
    ) {
        if !self
            .search_preview_text
            .as_ref()
            .is_some_and(|current| state.entity_id() == current.entity_id())
        {
            return;
        }

        let rendered = state.read_with(cx, |state, _| state.rendered_text());
        let query = self.search_preview_cache.query().to_owned();
        let background = cx.theme().primary.opacity(0.16);
        if self.search_preview_applied_highlights.as_ref().is_some_and(
            |(previous, previous_query, previous_background)| {
                previous == &rendered
                    && previous_query == &query
                    && previous_background == &background
            },
        ) {
            return;
        }

        let ranges = search_preview_highlight_ranges(rendered.as_str(), &query);
        let applied = state.update(cx, |state, cx| {
            if state.rendered_text() != rendered {
                return false;
            }

            state
                .set_range_highlights(
                    ranges
                        .into_iter()
                        .map(|range| RangeHighlight::new(range, background)),
                    cx,
                )
                .is_ok()
        });
        if applied {
            self.search_preview_applied_highlights = Some((rendered, query, background));
        }
    }

    pub(crate) fn render_workspace_search_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = cx.theme().clone();
        let query_is_empty = self.query.trim().is_empty();
        let result_count = if query_is_empty {
            0
        } else {
            self.search_results.len()
        };

        div()
            .id("workspace-search-overlay")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .flex()
            .items_start()
            .justify_center()
            .pt_8()
            .bg(theme.overlay.opacity(0.78))
            .key_context("CommandPalette")
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close(window, cx);
                }),
            )
            .child(
                v_flex()
                    .id("workspace-search-panel")
                    .w(relative(0.94))
                    .max_w(px(996.))
                    .h(relative(0.72))
                    .max_h(px(720.))
                    .overflow_hidden()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.border.opacity(0.72))
                    .bg(theme.popover)
                    .shadow_lg()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        h_flex()
                            .items_center()
                            .gap_3()
                            .px_4()
                            .py_2()
                            .border_b_1()
                            .border_color(theme.border)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_2()
                                    .text_sm()
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(theme.primary)
                                    .child("find")
                                    .child(div().text_color(theme.muted_foreground).child(">")),
                            )
                            .child(
                                Input::new(&self.input)
                                    .flex_1()
                                    .border_0()
                                    .rounded_none()
                                    .bg(theme.popover),
                            ),
                    )
                    .child(self.render_search_results(cx))
                    .child(
                        h_flex()
                            .items_center()
                            .justify_between()
                            .px_4()
                            .py_2()
                            .border_t_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(
                                h_flex()
                                    .items_center()
                                    .gap_3()
                                    .child(search_footer_hint(IconName::ChevronsUpDown, "move"))
                                    .child(search_footer_hint(IconName::ArrowRight, "open"))
                                    .child(search_footer_hint(IconName::Close, "close")),
                            )
                            .child(
                                div()
                                    .debug_selector(|| "search-result-count".into())
                                    .child(format!("{result_count} results")),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(crate) fn render_search_results(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = cx.theme().clone();
        let query_is_empty = self.query.trim().is_empty();
        let result_count = self.search_results.len();

        let container = v_flex()
            .id("search-palette-results")
            .relative()
            .flex_1()
            .min_h_0()
            .gap_1()
            .p_2()
            .pr_4()
            .overflow_y_scroll()
            .track_scroll(&self.scroll_handle);

        if let Some(error) = self.search_error.clone() {
            return container
                .child(
                    div()
                        .px_3()
                        .py_6()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(error),
                )
                .into_any_element();
        }

        if query_is_empty {
            return h_flex()
                .items_stretch()
                .flex_1()
                .min_h_0()
                .overflow_hidden()
                .child(
                    div()
                        .debug_selector(|| "search-empty-query".into())
                        .w(relative(0.38))
                        .h_full()
                        .min_w_0()
                        .min_h_0()
                        .px_8()
                        .py_8()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("type to search your workspace"),
                )
                .child(
                    div()
                        .w(relative(0.62))
                        .h_full()
                        .min_w_0()
                        .min_h_0()
                        .border_l_1()
                        .border_color(theme.border)
                        .px_8()
                        .py_8()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("no match"),
                )
                .into_any_element();
        }

        if self.search_loading && result_count == 0 {
            return container.into_any_element();
        }

        if result_count == 0 {
            return container
                .child(
                    div()
                        .debug_selector(|| "search-no-results".into())
                        .px_3()
                        .py_6()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("No results found"),
                )
                .into_any_element();
        }

        let results = container.children(self.search_results.iter().enumerate().map(
            |(index, result)| {
                self.render_search_result_row(index, result, index == self.selected_index, cx)
            },
        ));

        let selected_result = self
            .search_results
            .get(self.selected_index.min(result_count.saturating_sub(1)));

        h_flex()
            .items_stretch()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                v_flex()
                    .w(relative(0.38))
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(results)
                    .vertical_scrollbar(&self.scroll_handle),
            )
            .child(
                div()
                    .w(relative(0.62))
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .border_l_1()
                    .border_color(theme.border)
                    .child(self.render_search_preview(selected_result, cx)),
            )
            .into_any_element()
    }

    fn render_search_preview(
        &self,
        result: Option<&SearchResult>,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = cx.theme().clone();
        let Some(result) = result else {
            return div().size_full().into_any_element();
        };

        let preview_model = self.search_preview_cache.model();
        let match_block_index = preview_model.match_block_index.unwrap_or(0);

        if self.search_preview_scroll_pending.replace(false) {
            self.search_preview_scroll_handle
                .scroll_to_item(match_block_index);
        }

        v_flex()
            .size_full()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .px_4()
                    .py_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .text_ellipsis()
                            .overflow_hidden()
                            .child(
                                result
                                    .parent_title
                                    .as_ref()
                                    .map(|parent| format!("{parent} / {}", result.title))
                                    .unwrap_or_else(|| result.title.clone()),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .id("search-result-preview-content")
                    .debug_selector(|| "search-result-preview-content".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.search_preview_scroll_handle)
                    .p_4()
                    .gap_2()
                    .text_size(px(13.))
                    .line_height(relative(1.55))
                    .text_color(theme.popover_foreground)
                    .children(preview_model.blocks.iter().enumerate().map(
                        |(block_index, block)| {
                            self.render_search_preview_block(result, block_index, block, cx)
                        },
                    )),
            )
            .vertical_scrollbar(&self.search_preview_scroll_handle)
            .into_any_element()
    }

    fn render_search_preview_block(
        &self,
        result: &SearchResult,
        block_index: usize,
        block: &SearchPreviewBlock,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = cx.theme().clone();

        if block.is_match {
            let text_view = if let Some(state) = self.search_preview_text.as_ref() {
                TextView::new(state)
            } else {
                TextView::markdown(
                    format!(
                        "search-result-preview-markdown-{}-{}",
                        result.item_id, block_index
                    ),
                    block.markdown.clone(),
                )
            };

            return v_flex()
                .id(("search-result-preview-match", block_index))
                .w_full()
                .min_w_0()
                .gap_1()
                .px_3()
                .py_2()
                .rounded(theme.radius)
                .bg(theme.accent.opacity(0.55))
                .border_1()
                .border_color(theme.primary.opacity(0.16))
                .child(
                    text_view
                        .style(search_preview_markdown_style())
                        .scrollable(false)
                        .selectable(true),
                )
                .into_any_element();
        }

        TextView::markdown(
            format!(
                "search-result-preview-markdown-{}-{}",
                result.item_id, block_index
            ),
            block.markdown.clone(),
        )
        .style(search_preview_markdown_style())
        .scrollable(false)
        .selectable(true)
        .into_any_element()
    }

    fn render_search_result_row(
        &self,
        index: usize,
        result: &SearchResult,
        is_selected: bool,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = cx.theme().clone();
        let row_text = search_result_row_text(result);
        let label = highlighted_exact_search_text(&row_text, &self.query, cx);
        let breadcrumb = result.parent_title.clone();
        let result_kind = result.kind.clone();
        let result_item_id = result.item_id;

        h_flex()
            .id(("search-result-row", index))
            .flex_none()
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .rounded(theme.radius)
            .border_1()
            .text_color(theme.popover_foreground)
            .border_color(if is_selected {
                theme.primary.opacity(0.18)
            } else {
                theme.border.opacity(0.)
            })
            .bg(if is_selected {
                theme.accent.opacity(0.68)
            } else {
                theme.popover.opacity(0.)
            })
            .when(!self.search_loading, |this| {
                this.hover(|this| this.bg(theme.accent.opacity(0.5)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(result) = this
                            .search_results
                            .iter()
                            .find(|result| {
                                result.item_id == result_item_id && result.kind == result_kind
                            })
                            .cloned()
                        {
                            this.open_search_result(result, window, cx);
                        }
                    }))
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .text_sm()
                    .font_weight(if is_selected {
                        gpui_kit::FontWeight::SEMIBOLD
                    } else {
                        gpui_kit::FontWeight::NORMAL
                    })
                    .line_height(relative(1.35))
                    .text_ellipsis()
                    .overflow_hidden()
                    .child(div().text_ellipsis().overflow_hidden().child(label))
                    .when_some(breadcrumb, |this, breadcrumb| {
                        this.child(
                            div()
                                .text_xs()
                                .font_weight(gpui_kit::FontWeight::NORMAL)
                                .text_color(theme.muted_foreground)
                                .text_ellipsis()
                                .overflow_hidden()
                                .child(breadcrumb),
                        )
                    }),
            )
            .into_any_element()
    }
}

fn search_footer_hint(icon: IconName, label: &'static str) -> gpui_kit::AnyElement {
    h_flex()
        .items_center()
        .gap_1()
        .child(Icon::new(icon).xsmall())
        .child(label)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::Theme;
    use storage::workspace::search::{SearchResult, SearchResultKind};

    use super::*;

    fn search_result(preview: String, match_text: &str) -> SearchResult {
        let match_start = preview
            .find(match_text)
            .expect("preview fixture should contain its match");
        SearchResult {
            kind: SearchResultKind::Note,
            item_id: 1,
            open_id: 1,
            project_id: None,
            match_range: Some((match_start, match_start + match_text.len())),
            preview_source_offset: Some(0),
            title: "Preview lifecycle".to_string(),
            parent_title: None,
            highlighted_title: "Preview lifecycle".to_string(),
            snippet: String::new(),
            preview,
        }
    }

    fn preview_state(palette: &CommandPaletteView) -> &Entity<TextViewState> {
        palette
            .search_preview_text
            .as_ref()
            .expect("selected preview should retain its TextView state")
    }

    #[gpui_kit::test]
    fn sqlite_preview_preserves_independent_formatted_phrase_expectations_across_sessions(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use entity::note;
        use migration::{Migrator, MigratorTrait};
        use sea_orm::{ActiveModelTrait as _, ActiveValue::Set, Database};

        const CASES: [(&str, &str, &str, &str); 3] = [
            (
                "### Café **bright** `code` and [guide](https://example.com)",
                "cafe bright code and guide",
                "Café **bright** `code` and [guide",
                "Café bright code and guide",
            ),
            (
                "> Start with **mixed** `CASE`.",
                "START with MIXED case",
                "Start with **mixed** `CASE",
                "Start with mixed CASE",
            ),
            (
                "| Label | Detail |\n| --- | --- |\n| Café | Mixed `Case` value |\n",
                "mixed case value",
                "Mixed `Case` value",
                "Mixed Case value",
            ),
        ];
        let runtime = tokio::runtime::Runtime::new().expect("preview matrix runtime");
        let _runtime_guard = runtime.enter();
        cx.executor().allow_parking();
        let db = runtime
            .block_on(async {
                let db = Database::connect("sqlite::memory:").await?;
                Migrator::up(&db, None).await?;
                for (index, (source, _, _, _)) in CASES.iter().enumerate() {
                    note::ActiveModel {
                        title: Set(format!("Formatting case {index}")),
                        cached_content: Set((*source).into()),
                        created_at: Set(1),
                        updated_at: Set(1),
                        ..Default::default()
                    }
                    .insert(&db)
                    .await?;
                }
                Ok::<_, sea_orm::DbErr>(db)
            })
            .expect("preview matrix database");
        let mut palette = None;
        cx.update(|cx| {
            cx.set_global(Theme::default());
            gpui_kit::init(cx);
        });
        let window = cx.add_window(|window, cx| {
            let view = CommandPaletteView::view(window, cx);
            palette = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let palette = palette.expect("preview palette");
        let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);

        for (index, (source, query, expected_source, expected_rendered)) in CASES.iter().enumerate()
        {
            for query in [query.to_string(), query.to_uppercase()] {
                let result = runtime
                    .block_on(storage::workspace::search::search_workspace(
                        &db, &query, 20,
                    ))
                    .expect("formatted phrase search")
                    .into_iter()
                    .find(|result| result.title == format!("Formatting case {index}"))
                    .expect("expected fixture identity");
                let (start, end) = result.match_range.expect("source match");
                assert_eq!(&source[start..end], *expected_source, "query {query}");
                let weak = cx.update(|window, cx| {
                    let weak = palette.update(cx, |palette, cx| {
                        palette.open = true;
                        palette.mode = crate::CommandPaletteMode::Search;
                        palette.query = query.clone();
                        palette.search_results = vec![result];
                        palette.refresh_search_preview(cx);
                        cx.notify();
                        preview_state(palette).downgrade()
                    });
                    window.draw(cx).clear(cx);
                    weak
                });
                cx.run_until_parked();
                palette.read_with(&cx, |palette, cx| {
                    let rendered =
                        preview_state(palette).read_with(cx, |state, _| state.rendered_text());
                    let ranges = search_preview_highlight_ranges(rendered.as_str(), &query);
                    assert_eq!(ranges.len(), 1, "one complete phrase for query {query}");
                    assert_eq!(&rendered.as_str()[ranges[0].clone()], *expected_rendered);
                    let (applied, applied_query, _) = palette
                        .search_preview_applied_highlights
                        .as_ref()
                        .expect("highlights applied through production observer");
                    assert_eq!(applied, &rendered);
                    assert_eq!(applied_query, &query);
                });
                cx.update(|window, cx| {
                    palette.update(cx, |palette, cx| palette.close(window, cx));
                    window.draw(cx).clear(cx);
                });
                cx.run_until_parked();
                assert!(
                    weak.upgrade().is_none(),
                    "closed session must release parsed preview for {query}"
                );
            }
        }
        cx.quit();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn sqlite_formatted_query_applies_complete_highlight_to_rendered_palette_preview(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.executor().allow_parking();

        use entity::note;
        use migration::{Migrator, MigratorTrait};
        use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};

        const QUERIES: [&str; 2] = [
            "and `PartialEq, Eq` where appropriate",
            "AND `PARTIALEQ, EQ` WHERE APPROPRIATE",
        ];
        let markdown = test_support::fixtures::REFACTOR;
        let runtime = tokio::runtime::Runtime::new().expect("SQLite test runtime should start");
        let _runtime_guard = runtime.enter();
        let results = runtime
            .block_on(async {
                let db = Database::connect("sqlite::memory:").await?;
                Migrator::up(&db, None).await?;
                note::ActiveModel {
                    title: Set("Refactor fixture".to_string()),
                    cached_content: Set(markdown.to_string()),
                    created_at: Set(1),
                    updated_at: Set(1),
                    ..Default::default()
                }
                .insert(&db)
                .await?;
                storage::workspace::search::rebuild_search_index(&db).await?;

                let mut results = Vec::new();
                for query in QUERIES {
                    let result = storage::workspace::search::search_workspace(&db, query, 20)
                        .await?
                        .into_iter()
                        .next()
                        .expect("formatted query should match the Markdown fixture");
                    results.push(result);
                }
                Ok::<_, sea_orm::DbErr>(results)
            })
            .expect("SQLite search fixture should initialize");

        let mut palette_entity = None;
        cx.update(|cx| {
            cx.set_global(Theme::default());
            gpui_kit::init(cx);
        });
        let window = cx.add_window(|window, cx| {
            let view = CommandPaletteView::view(window, cx);
            palette_entity = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let palette_entity = palette_entity.expect("command palette should exist");
        let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);

        for (query, result) in QUERIES.into_iter().zip(results) {
            cx.update(|window, cx| {
                palette_entity.update(cx, |palette, cx| {
                    palette.open = true;
                    palette.mode = crate::CommandPaletteMode::Search;
                    palette.query = query.to_string();
                    palette.selected_index = 0;
                    palette.search_results = vec![result];
                    palette.refresh_search_preview(cx);
                    cx.notify();
                });
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();

            palette_entity.read_with(&cx, |palette, cx| {
                let expected = "and PartialEq, Eq where appropriate";
                let state = preview_state(palette);
                let rendered = state.read_with(cx, |state, _| state.rendered_text());
                assert!(rendered.as_str().contains("PartialEq, Eq"));
                assert!(
                    palette
                        .search_preview_cache
                        .match_markdown()
                        .is_some_and(|markdown| markdown.contains("PartialEq, Eq"))
                );

                let ranges = search_preview_highlight_ranges(rendered.as_str(), query);
                assert_eq!(ranges.len(), 1);
                assert_eq!(&rendered.as_str()[ranges[0].clone()], expected);

                let (applied_text, applied_query, _) = palette
                    .search_preview_applied_highlights
                    .as_ref()
                    .expect("parsed preview should have applied range highlights");
                assert_eq!(applied_text, &rendered);
                assert_eq!(applied_query, query);
            });
        }

        cx.run_until_parked();
        cx.quit();
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn pending_preview_parse_tracks_replacement_and_latest_query(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.executor().allow_parking();

        let mut palette_entity = None;
        cx.update(|cx| {
            cx.set_global(Theme::default());
            gpui_kit::init(cx);
        });
        let window = cx.add_window(|window, cx| {
            let view = CommandPaletteView::view(window, cx);
            palette_entity = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let palette_entity = palette_entity.expect("command palette should exist");
        let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);

        let old_preview = format!("oldneedle and latestneedle {}", "filler ".repeat(900));
        let current_preview = format!("latestneedle {}", "filler ".repeat(900));
        assert!(old_preview.len() > 4 * 1024);
        assert!(current_preview.len() > 4 * 1024);

        let mut old_state_id = None;
        let mut current_state_id = None;
        cx.update(|_, cx| {
            palette_entity.update(cx, |palette, cx| {
                palette.query = "oldneedle".to_string();
                palette.search_results = vec![search_result(old_preview, "oldneedle")];
                palette.refresh_search_preview(cx);
                let old_state = preview_state(palette);
                old_state_id = Some(old_state.entity_id());
                old_state.read_with(cx, |state, _| {
                    assert!(state.rendered_text().is_empty());
                });

                palette.query = "latestneedle".to_string();
                palette.refresh_search_preview(cx);
                let old_state = preview_state(palette);
                assert_eq!(
                    old_state.entity_id(),
                    old_state_id.expect("first preview state should exist")
                );

                palette.search_results = vec![search_result(current_preview, "latestneedle")];
                palette.refresh_search_preview(cx);
                let current_state = preview_state(palette);
                current_state_id = Some(current_state.entity_id());
                assert_ne!(current_state_id, old_state_id);
                current_state.read_with(cx, |state, _| {
                    assert!(state.rendered_text().is_empty());
                });
            });
        });

        cx.run_until_parked();
        let applied_before_idle = palette_entity.read_with(&cx, |palette, cx| {
            let state = preview_state(palette);
            let rendered = state.read_with(cx, |state, _| state.rendered_text());
            assert_eq!(
                state.entity_id(),
                current_state_id.expect("replacement preview state should exist")
            );
            assert!(rendered.as_str().contains("latestneedle"));
            assert!(!rendered.as_str().contains("oldneedle"));
            assert_eq!(
                search_preview_highlight_ranges(rendered.as_str(), "latestneedle").len(),
                1
            );

            let (applied_text, applied_query, _) = palette
                .search_preview_applied_highlights
                .as_ref()
                .expect("parsed preview should have current highlights");
            assert_eq!(applied_text, &rendered);
            assert_eq!(applied_query, "latestneedle");
            (applied_text.clone(), applied_query.clone())
        });

        cx.run_until_parked();
        palette_entity.read_with(&cx, |palette, _| {
            let (applied_text, applied_query, _) = palette
                .search_preview_applied_highlights
                .as_ref()
                .expect("highlight observer should remain settled");
            assert_eq!(applied_text, &applied_before_idle.0);
            assert_eq!(applied_query, &applied_before_idle.1);
        });
    }

    #[gpui_kit::test]
    fn rendered_search_preview_tracks_selected_block_and_close_releases_state(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.executor().allow_parking();

        let mut palette_entity = None;
        cx.update(|cx| {
            cx.set_global(Theme::default());
            gpui_kit::init(cx);
        });
        let window = cx.add_window(|window, cx| {
            let view = CommandPaletteView::view(window, cx);
            palette_entity = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let palette_entity = palette_entity.expect("command palette should exist");
        let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let preview = format!(
            "What the great start to be here.\n\nWhat the selected section covers {}",
            "pending markdown ".repeat(900)
        );
        let mut preview_weak = None;

        cx.update(|window, cx| {
            palette_entity.update(cx, |palette, cx| {
                palette.open = true;
                palette.mode = crate::CommandPaletteMode::Search;
                palette.query = "What the".to_string();
                let selected_start = preview
                    .rfind("What the selected section")
                    .expect("later matching block should be present");
                let mut result = search_result(preview, "What the");
                result.match_range = Some((selected_start, selected_start + "What the".len()));
                result.preview_source_offset = Some(0);
                palette.search_results = vec![result];
                palette.refresh_search_preview(cx);

                let state = preview_state(palette);
                state.read_with(cx, |state, _| {
                    assert!(state.rendered_text().is_empty());
                });
                preview_weak = Some(state.downgrade());
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();

        palette_entity.read_with(&cx, |palette, cx| {
            let rendered = preview_state(palette).read_with(cx, |state, _| state.rendered_text());
            assert!(rendered.as_str().contains("What the selected section"));
            assert!(
                !rendered
                    .as_str()
                    .contains("What the great start to be here")
            );
            let ranges = search_preview_highlight_ranges(rendered.as_str(), "What the");
            assert_eq!(ranges.len(), 1);
            assert_eq!(&rendered.as_str()[ranges[0].clone()], "What the");
            assert!(palette.search_preview_applied_highlights.is_some());
        });
        let weak_state = preview_weak
            .as_ref()
            .expect("preview state weak handle should exist");
        assert!(weak_state.upgrade().is_some());

        cx.update(|window, cx| {
            palette_entity.update(cx, |palette, cx| palette.close(window, cx));
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();

        let preview_weak = preview_weak.expect("preview state weak handle should exist");
        assert!(
            preview_weak.upgrade().is_none(),
            "closing the palette should release its retained Markdown state"
        );
        palette_entity.read_with(&cx, |palette, _| {
            assert!(palette.search_preview_text.is_none());
            assert!(palette.search_preview_text_observer.is_none());
            assert!(palette.search_preview_applied_highlights.is_none());
            assert!(palette.search_preview_cache.match_markdown().is_none());
        });
    }

    #[gpui_kit::test]
    fn open_search_preview_reapplies_highlights_after_theme_change(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.executor().allow_parking();

        let mut palette_entity = None;
        cx.update(|cx| {
            cx.set_global(Theme::default());
            gpui_kit::init(cx);
        });
        let window = cx.add_window(|window, cx| {
            let view = CommandPaletteView::view(window, cx);
            palette_entity = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let palette_entity = palette_entity.expect("command palette should exist");
        let mut cx = gpui_kit::VisualTestContext::from_window(window.into(), cx);

        cx.update(|window, cx| {
            palette_entity.update(cx, |palette, cx| {
                palette.open = true;
                palette.mode = crate::CommandPaletteMode::Search;
                palette.query = "needle".to_string();
                palette.search_results = vec![search_result(
                    "# needle\n\nPreview context".into(),
                    "needle",
                )];
                palette.refresh_search_preview(cx);
                cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();

        let initial_background = palette_entity.read_with(&cx, |palette, _| {
            assert!(palette.open);
            assert!(palette.mode == crate::CommandPaletteMode::Search);
            let (rendered, query, background) = palette
                .search_preview_applied_highlights
                .as_ref()
                .expect("parsed preview should have search highlights");
            assert_eq!(query, "needle");
            assert!(rendered.as_str().contains("needle"));
            assert_eq!(
                search_preview_highlight_ranges(rendered.as_str(), query).len(),
                1
            );
            *background
        });

        let changed_primary = gpui_kit::hsla(0.58, 0.7, 0.47, 1.0);
        cx.update(|_, cx| {
            Theme::update(cx, |theme| theme.primary = changed_primary);
        });
        cx.run_until_parked();

        let changed_background = palette_entity.read_with(&cx, |palette, _| {
            assert!(palette.open);
            assert!(palette.mode == crate::CommandPaletteMode::Search);
            let (rendered, query, background) = palette
                .search_preview_applied_highlights
                .as_ref()
                .expect("theme change should reapply preview highlights");
            assert_eq!(query, "needle");
            assert!(rendered.as_str().contains("needle"));
            *background
        });

        assert_ne!(initial_background, changed_background);
        assert_eq!(changed_background, changed_primary.opacity(0.16));
    }
}
