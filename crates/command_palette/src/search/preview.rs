use gpui_kit::component::{ActiveTheme, text::TextViewStyle};
use gpui_kit::{Context, HighlightStyle, SharedString, StyledText, px};

use storage::workspace::search::{
    SearchResult, SearchTextMatchScratch, SearchTextQuery, search_text_highlight_ranges,
};

use crate::CommandPaletteView;

pub(super) fn search_result_snippet_source(result: &SearchResult) -> &str {
    if result.snippet.trim().is_empty() {
        "Title match"
    } else {
        &result.snippet
    }
}

pub(super) fn search_result_row_text(result: &SearchResult) -> String {
    let raw_snippet = search_result_snippet_source(result);
    let snippet = search_text_without_markers(raw_snippet, false);
    let title = search_text_without_markers(&result.highlighted_title, false);

    if snippet.trim().is_empty()
        || snippet.trim().eq_ignore_ascii_case("Title match")
        || snippet.trim().eq_ignore_ascii_case(title.trim())
    {
        title
    } else {
        search_result_row_markdown_text(raw_snippet)
    }
}

fn search_result_row_markdown_text(value: &str) -> String {
    let text = search_text_without_markers(value, false);
    let trimmed = text.trim_start();

    if let Some((_, heading)) = markdown_heading(trimmed) {
        heading.to_string()
    } else {
        text
    }
}

pub(super) fn highlighted_exact_search_text(
    value: &str,
    query: &str,
    cx: &mut Context<CommandPaletteView>,
) -> StyledText {
    let text = search_text_without_markers(value, false);
    let ranges: Vec<(std::ops::Range<usize>, HighlightStyle)> =
        search_preview_highlight_ranges(&text, query)
            .into_iter()
            .map(|range| (range, search_highlight_style(cx)))
            .collect();

    StyledText::new(SharedString::from(text)).with_highlights(ranges)
}

fn search_highlight_style(cx: &mut Context<CommandPaletteView>) -> HighlightStyle {
    HighlightStyle {
        color: Some(cx.theme().primary),
        font_weight: Some(gpui_kit::FontWeight::SEMIBOLD),
        background_color: Some(cx.theme().primary.opacity(0.18)),
        ..Default::default()
    }
}

pub(super) fn search_preview_markdown_style() -> TextViewStyle {
    TextViewStyle::default()
        .paragraph_gap(gpui_kit::rems(0.65))
        .heading_font_size(|level, _| match level {
            1 => px(20.),
            2 => px(17.),
            3 => px(15.),
            4 | 5 => px(14.),
            _ => px(13.),
        })
}

#[derive(Clone)]
pub(super) struct SearchPreviewBlock {
    pub(super) markdown: SharedString,
    source_range: std::ops::Range<usize>,
    marker_match: bool,
    pub(super) is_match: bool,
}

#[derive(Clone, Default)]
pub(super) struct SearchPreviewModel {
    pub(super) blocks: Vec<SearchPreviewBlock>,
    pub(super) match_block_index: Option<usize>,
}

#[derive(Default)]
pub(crate) struct SearchPreviewCache {
    source: Option<String>,
    query: String,
    match_range: Option<(usize, usize)>,
    preview_source_offset: Option<usize>,
    allow_unmarked_fallback: bool,
    model: SearchPreviewModel,
}

impl SearchPreviewCache {
    #[cfg(test)]
    pub(super) fn update(&mut self, source: &str, query: &str) -> bool {
        self.update_with_match(source, query, None, None, true)
    }

    pub(super) fn update_result(&mut self, result: &SearchResult, query: &str) -> bool {
        self.update_with_match(
            search_result_preview_source(result),
            query,
            result.match_range,
            result.preview_source_offset,
            false,
        )
    }

    fn update_with_match(
        &mut self,
        source: &str,
        query: &str,
        match_range: Option<(usize, usize)>,
        preview_source_offset: Option<usize>,
        allow_unmarked_fallback: bool,
    ) -> bool {
        let source_changed = self.source.as_deref() != Some(source);
        let match_changed = self.match_range != match_range
            || self.preview_source_offset != preview_source_offset
            || self.allow_unmarked_fallback != allow_unmarked_fallback;
        if !source_changed && self.query == query && !match_changed {
            return false;
        }

        if source_changed {
            self.source = Some(source.to_string());
            self.model = search_preview_model(
                source,
                query,
                match_range,
                preview_source_offset,
                allow_unmarked_fallback,
            );
        } else {
            self.model.match_block_index = select_search_preview_match(
                &mut self.model.blocks,
                source,
                query,
                match_range,
                preview_source_offset,
                allow_unmarked_fallback,
            );
        }
        self.query = query.to_string();
        self.match_range = match_range;
        self.preview_source_offset = preview_source_offset;
        self.allow_unmarked_fallback = allow_unmarked_fallback;
        true
    }

    pub(super) fn clear(&mut self) -> bool {
        if self.source.take().is_none() && self.query.is_empty() {
            return false;
        }

        self.query.clear();
        self.match_range = None;
        self.preview_source_offset = None;
        self.allow_unmarked_fallback = false;
        self.model = SearchPreviewModel::default();
        true
    }

    pub(super) fn model(&self) -> &SearchPreviewModel {
        &self.model
    }

    pub(super) fn query(&self) -> &str {
        &self.query
    }

    #[cfg(test)]
    pub(super) fn match_markdown(&self) -> Option<&str> {
        self.model
            .match_block_index
            .and_then(|index| self.model.blocks.get(index))
            .map(|block| block.markdown.as_ref())
    }

    pub(super) fn match_markdown_shared(&self) -> Option<SharedString> {
        self.model
            .match_block_index
            .and_then(|index| self.model.blocks.get(index))
            .map(|block| block.markdown.clone())
    }
}

#[cfg(test)]
pub(super) fn search_preview_blocks(value: &str, query: &str) -> Vec<SearchPreviewBlock> {
    let mut blocks = search_preview_blocks_from_source(value);
    select_search_preview_match(&mut blocks, value, query, None, None, true);
    blocks
}

fn search_preview_model(
    value: &str,
    query: &str,
    match_range: Option<(usize, usize)>,
    preview_source_offset: Option<usize>,
    allow_unmarked_fallback: bool,
) -> SearchPreviewModel {
    let mut blocks = search_preview_blocks_from_source(value);
    let match_block_index = select_search_preview_match(
        &mut blocks,
        value,
        query,
        match_range,
        preview_source_offset,
        allow_unmarked_fallback,
    );

    SearchPreviewModel {
        blocks,
        match_block_index,
    }
}

fn search_preview_blocks_from_source(value: &str) -> Vec<SearchPreviewBlock> {
    split_search_preview_blocks(value)
        .into_iter()
        .filter_map(|(source_range, raw)| {
            let markdown = search_preview_markdown(raw);
            (!markdown.is_empty()).then(|| SearchPreviewBlock {
                marker_match: has_search_marker_match(raw),
                markdown: SharedString::from(markdown),
                source_range,
                is_match: false,
            })
        })
        .collect()
}

fn select_search_preview_match(
    blocks: &mut [SearchPreviewBlock],
    source: &str,
    query: &str,
    match_range: Option<(usize, usize)>,
    preview_source_offset: Option<usize>,
    allow_unmarked_fallback: bool,
) -> Option<usize> {
    for block in blocks.iter_mut() {
        block.is_match = false;
    }

    if let Some((match_start, match_end)) = match_range {
        let preview_source_offset = preview_source_offset?;
        let source_start = match_start.checked_sub(preview_source_offset)?;
        let source_end = match_end.checked_sub(preview_source_offset)?;
        if source_start >= source_end {
            return None;
        }
        let raw_start = preview_byte_offset(source, source_start)?;
        let raw_end = preview_byte_offset(source, source_end)?;
        if raw_start >= raw_end {
            return None;
        }

        let selected = blocks.iter_mut().position(|block| {
            block.source_range.start <= raw_start && raw_start < block.source_range.end
        });
        if let Some(index) = selected
            && let Some(block) = blocks.get_mut(index)
        {
            block.is_match = true;
        }
        return selected;
    }

    if !allow_unmarked_fallback && !blocks.iter().any(|block| block.marker_match) {
        return None;
    }

    let query = SearchTextQuery::new(query);
    let mut scratch = SearchTextMatchScratch::default();

    let mut best: Option<(bool, usize, usize)> = None;

    for (block_index, block) in blocks.iter_mut().enumerate() {
        let overlap = query.match_score_with_scratch(block.markdown.as_ref(), &mut scratch);
        let is_better = match best {
            None => block.marker_match || overlap > 0,
            Some((best_marked, best_overlap, _)) => {
                (block.marker_match, overlap) > (best_marked, best_overlap)
            }
        };
        if is_better {
            best = Some((block.marker_match, overlap, block_index));
        }
    }

    let match_block_index = best.map(|(_, _, index)| index);
    if let Some(index) = match_block_index
        && let Some(block) = blocks.get_mut(index)
    {
        block.is_match = true;
    }

    match_block_index
}

fn split_search_preview_blocks(value: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let mut blocks = Vec::new();
    let mut block_start = None;
    let mut block_end = 0;
    let mut in_fence = false;
    let mut offset = 0;

    for raw_line in value.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let line = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
        }

        if line.trim().is_empty() && !in_fence {
            if let Some(start) = block_start.take()
                && let Some(block) = trimmed_search_preview_block(value, start, block_end)
            {
                blocks.push(block);
            }
        } else {
            let line_start = offset;
            block_start.get_or_insert(line_start);
            block_end = line_start + line.len();
        }

        offset += raw_line.len();
    }

    if let Some(start) = block_start
        && let Some(block) = trimmed_search_preview_block(value, start, block_end)
    {
        blocks.push(block);
    }

    blocks
}

fn trimmed_search_preview_block(
    value: &str,
    start: usize,
    end: usize,
) -> Option<(std::ops::Range<usize>, &str)> {
    let block = value.get(start..end)?;
    let trimmed_start = block.len() - block.trim_start().len();
    let trimmed_end = block.trim_end().len();
    if trimmed_start >= trimmed_end {
        return None;
    }

    let range = start + trimmed_start..start + trimmed_end;
    Some((range.clone(), value.get(range)?))
}

fn preview_byte_offset(marked_preview: &str, source_byte_offset: usize) -> Option<usize> {
    let mut source_offset = 0;

    for (preview_offset, ch) in marked_preview.char_indices() {
        if matches!(ch, '\u{1}' | '\u{2}') {
            continue;
        }
        if source_offset == source_byte_offset {
            return Some(preview_offset);
        }

        source_offset += ch.len_utf8();
        if source_offset > source_byte_offset {
            return None;
        }
    }

    (source_offset == source_byte_offset).then_some(marked_preview.len())
}

fn search_preview_markdown(value: &str) -> String {
    let mut markdown = search_text_without_markers(value, true);
    let leading_whitespace = markdown.len() - markdown.trim_start().len();
    if leading_whitespace > 0 {
        markdown.drain(..leading_whitespace);
    }
    let trimmed_len = markdown.trim_end().len();
    markdown.truncate(trimmed_len);
    markdown
}

fn has_search_marker_match(value: &str) -> bool {
    let mut marker_has_text = None;

    for ch in value.chars() {
        match ch {
            '\u{1}' => marker_has_text = Some(false),
            '\u{2}' => {
                if marker_has_text.take() == Some(true) {
                    return true;
                }
            }
            '\r' => {}
            _ => {
                if let Some(has_text) = marker_has_text.as_mut() {
                    *has_text = true;
                }
            }
        }
    }

    marker_has_text == Some(true)
}

pub(super) fn search_preview_highlight_ranges(
    haystack: &str,
    query: &str,
) -> Vec<std::ops::Range<usize>> {
    search_text_highlight_ranges(haystack, query)
}

fn markdown_heading(line: &str) -> Option<(usize, &str)> {
    let level = line.chars().take_while(|ch| *ch == '#').count();
    if (1..=6).contains(&level) && line.as_bytes().get(level) == Some(&b' ') {
        Some((level, line[level + 1..].trim()))
    } else {
        None
    }
}

fn search_text_without_markers(value: &str, preserve_newlines: bool) -> String {
    let mut text = String::with_capacity(value.len());

    for ch in value.chars() {
        match ch {
            '\u{1}' | '\u{2}' => {}
            '\r' => {}
            '\n' if !preserve_newlines => text.push(' '),
            _ => text.push(ch),
        }
    }

    text
}

pub(super) fn search_result_preview_source(result: &SearchResult) -> &str {
    if result.preview.trim().is_empty() {
        search_result_snippet_source(result)
    } else {
        &result.preview
    }
}

#[cfg(test)]
mod tests {
    use super::{SearchPreviewCache, search_preview_blocks, search_preview_highlight_ranges};
    use std::{hint::black_box, time::Instant};
    use test_support as test_alloc;

    fn assert_preview_blocks(value: &str, query: &str, expected: &[(&str, bool)]) {
        let blocks = search_preview_blocks(value, query);

        assert_eq!(blocks.len(), expected.len());
        for (block, (markdown, is_match)) in blocks.iter().zip(expected) {
            assert_eq!(block.markdown.as_ref(), *markdown);
            assert_eq!(block.is_match, *is_match, "block: {markdown}");
        }
    }

    #[test]
    fn blank_lines_split_blocks_and_empty_blocks_are_discarded() {
        assert_preview_blocks(
            "\n\nFirst block.\n\n  \nSecond block.\nStill second.\n\n",
            "missing",
            &[
                ("First block.", false),
                ("Second block.\nStill second.", false),
            ],
        );
    }

    #[test]
    fn fenced_code_blank_lines_remain_in_the_same_block() {
        assert_preview_blocks(
            "Before.\n\n```rust\nfn first() {}\n\nfn second() {}\n```\n\nAfter.",
            "second",
            &[
                ("Before.", false),
                ("```rust\nfn first() {}\n\nfn second() {}\n```", true),
                ("After.", false),
            ],
        );
    }

    #[test]
    fn crlf_is_normalized_while_splitting_blocks() {
        assert_preview_blocks(
            "First line.\r\nSecond line.\r\n\r\nThird line.\r\n",
            "third",
            &[("First line.\nSecond line.", false), ("Third line.", true)],
        );
    }

    #[test]
    fn unicode_content_is_preserved_and_can_be_selected_by_markers() {
        assert_preview_blocks(
            "İstanbul and 東京.\n\nSelected \u{1}naïve café\u{2} text.",
            "naïve café",
            &[
                ("İstanbul and 東京.", false),
                ("Selected naïve café text.", true),
            ],
        );
    }

    #[test]
    fn incomplete_opening_marker_selects_the_rest_of_its_block() {
        assert_preview_blocks(
            "Earlier search text.\n\nIncomplete \u{1}selected text.",
            "search",
            &[
                ("Earlier search text.", false),
                ("Incomplete selected text.", true),
            ],
        );
    }

    #[test]
    fn complete_fts_markers_select_the_containing_block() {
        assert_preview_blocks(
            "Unrelated.\n\nComplete \u{1}selected text\u{2} here.",
            "missing",
            &[
                ("Unrelated.", false),
                ("Complete selected text here.", true),
            ],
        );
    }

    #[test]
    fn empty_and_unmatched_closing_markers_do_not_select_a_block() {
        assert_preview_blocks(
            "Empty markers \u{1}\u{2}.\n\nUnmatched closing marker \u{2}.",
            "missing",
            &[
                ("Empty markers .", false),
                ("Unmatched closing marker .", false),
            ],
        );
    }

    #[test]
    fn marked_fts_match_wins_over_an_earlier_query_occurrence() {
        assert_preview_blocks(
            "An earlier search occurrence.\n\nThe selected \u{1}search\u{2} occurrence.",
            "search",
            &[
                ("An earlier search occurrence.", false),
                ("The selected search occurrence.", true),
            ],
        );
    }

    #[test]
    fn exact_query_is_used_when_preview_has_no_fts_markers() {
        assert_preview_blocks(
            "First block.\n\nContains search here.",
            "search",
            &[("First block.", false), ("Contains search here.", true)],
        );
    }

    #[test]
    fn no_query_or_marker_match_leaves_every_block_unselected() {
        assert_preview_blocks(
            "First block.\n\nSecond block.",
            "absent",
            &[("First block.", false), ("Second block.", false)],
        );
    }

    #[test]
    fn heading_and_list_markdown_is_preserved() {
        assert_preview_blocks(
            "## Heading\n- first item\n- selected item\n\n1. Ordered item",
            "selected item",
            &[
                ("## Heading\n- first item\n- selected item", true),
                ("1. Ordered item", false),
            ],
        );
    }

    #[test]
    fn multi_space_query_is_normalized_for_exact_selection() {
        assert_preview_blocks(
            "Unrelated.\n\nA normalized search phrase appears here.",
            "  normalized   search\tphrase  ",
            &[
                ("Unrelated.", false),
                ("A normalized search phrase appears here.", true),
            ],
        );
    }

    #[test]
    fn multi_word_query_selects_block_where_terms_cooccur() {
        assert_preview_blocks(
            "The preface was filler.\n\n## Why the first root fix was still not enough",
            "the root fix was",
            &[
                ("The preface was filler.", false),
                ("## Why the first root fix was still not enough", true),
            ],
        );
    }

    #[test]
    fn marked_multi_word_query_prefers_cooccurrence_over_earlier_marker() {
        assert_preview_blocks(
            "The \u{1}preamble\u{2} \u{1}was\u{2} filler.\n\n## Why \u{1}the\u{2} first \u{1}root\u{2} \u{1}fix\u{2} \u{1}was\u{2} still not enough",
            "the root fix was",
            &[
                ("The preamble was filler.", false),
                ("## Why the first root fix was still not enough", true),
            ],
        );
    }

    #[test]
    fn multi_word_highlight_falls_back_to_longest_term_run() {
        let ranges = search_preview_highlight_ranges(
            "Why the first root fix was still not enough",
            "the root fix was",
        );
        assert_eq!(ranges, vec![14..26]);

        let single = search_preview_highlight_ranges("root and Root", "root");
        assert_eq!(single, vec![0..4, 9..13]);

        let unicode_run = search_preview_highlight_ranges("ſtart οσ elsewhere", "start ΟΣ missing");
        assert_eq!(unicode_run, vec![0..11]);
        assert_eq!(&"ſtart οσ elsewhere"[unicode_run[0].clone()], "ſtart οσ");

        let decomposed = "first cafe\u{301}";
        let decomposed_run = search_preview_highlight_ranges(decomposed, "first café missing");
        assert_eq!(decomposed_run, vec![0..decomposed.len()]);
        assert_eq!(&decomposed[decomposed_run[0].clone()], decomposed);
    }

    #[test]
    fn formatted_query_highlights_all_rendered_phrase_tokens() {
        let rendered = "2. Add missing #[derive(Debug)] (and PartialEq, Eq where appropriate)";
        let query = "and `PartialEq, Eq` where appropriate";
        let ranges = search_preview_highlight_ranges(rendered, query);
        assert_eq!(ranges.len(), 1);
        assert_eq!(
            &rendered[ranges[0].clone()],
            "and PartialEq, Eq where appropriate"
        );
    }

    #[test]
    fn single_unicode_query_highlights_case_insensitively_with_utf8_offsets() {
        let text = "İstanbul, café, and 東京";

        let ranges = search_preview_highlight_ranges(text, "CAFÉ");
        assert_eq!(ranges.len(), 1);
        assert_eq!(&text[ranges[0].clone()], "café");

        let city = search_preview_highlight_ranges(text, "İSTANBUL");
        assert_eq!(city.len(), 1);
        assert_eq!(&text[city[0].clone()], "İstanbul");

        let ascii_in_unicode_text = search_preview_highlight_ranges(text, "AND");
        assert_eq!(ascii_in_unicode_text.len(), 1);
        assert_eq!(&text[ascii_in_unicode_text[0].clone()], "and");

        let dotted_city = "İstanbul";
        let ascii_query = search_preview_highlight_ranges(dotted_city, "istanbul");
        assert_eq!(ascii_query.len(), 1);
        assert_eq!(&dotted_city[ascii_query[0].clone()], "İstanbul");

        let unicode_query = search_preview_highlight_ranges("istanbul", "İstanbul");
        assert_eq!(unicode_query, vec![0..8]);

        let decomposed = "cafe\u{301}";
        let decomposed_ranges = search_preview_highlight_ranges(decomposed, "café");
        assert_eq!(decomposed_ranges, vec![0..decomposed.len()]);
        assert_eq!(&decomposed[decomposed_ranges[0].clone()], decomposed);

        assert!(search_preview_highlight_ranges("й", "и").is_empty());
        assert_eq!(search_preview_highlight_ranges("й", "й"), vec![0..2]);

        assert_eq!(search_preview_highlight_ranges("ſ", "S"), vec![0..2]);
        assert_eq!(search_preview_highlight_ranges("µ", "Μ"), vec![0..2]);

        let mut preview = SearchPreviewCache::default();
        assert!(preview.update("## ſ and µ", "S"));
        assert_eq!(preview.model.match_block_index, Some(0));

        let sigma_forms = "ος ΟΣ οσ";
        let sigma_ranges = search_preview_highlight_ranges(sigma_forms, "ΟΣ");
        assert_eq!(sigma_ranges, vec![0..4, 5..9, 10..14]);
        assert_eq!(
            sigma_ranges
                .iter()
                .map(|range| &sigma_forms[range.clone()])
                .collect::<Vec<_>>(),
            vec!["ος", "ΟΣ", "οσ"]
        );
    }

    #[test]
    fn preview_cache_reuses_the_model_until_source_or_query_changes() {
        let source = "Earlier block.\n\nMatched second block.";
        let mut cache = SearchPreviewCache::default();

        assert!(cache.update(source, "second"));
        let model = cache.model();
        assert_eq!(model.match_block_index, Some(1));
        let block_count = model.blocks.len();
        let cached_source_ptr = cache.source.as_ref().map(|source| source.as_ptr());

        let measurement = test_alloc::start_measurement();
        for _ in 0..100 {
            assert!(!cache.update(source, "second"));
            std::hint::black_box(cache.model());
        }
        let allocation = measurement.finish();

        assert_eq!(cache.model().blocks.len(), block_count);
        assert_eq!(allocation.allocated_bytes, 0);
        assert!(cache.update(source, "earlier"));
        assert_eq!(
            cache.source.as_ref().map(|source| source.as_ptr()),
            cached_source_ptr
        );
        assert_eq!(cache.model().match_block_index, Some(0));
        assert!(cache.update("Changed source.", "earlier"));
    }

    #[test]
    fn query_change_reuses_shared_blocks_without_copying_the_preview() {
        const BLOCKS: usize = 512;

        let mut source = String::with_capacity(800 * 1024);
        for block_index in 0..BLOCKS {
            if block_index > 0 {
                source.push_str("\n\n");
            }
            source.push_str("## Project notes\n");
            source.push_str(
                &"Planning details, implementation notes, and follow-up context for the team.\n"
                    .repeat(10),
            );
        }
        let mut cache = SearchPreviewCache::default();
        assert!(cache.update(&source, "planning"));
        let first_block_ptr = cache.model.blocks[0].markdown.as_ptr();

        let measurement = test_alloc::start_measurement();
        assert!(cache.update(&source, "implementation"));
        let allocation = measurement.finish();

        assert_eq!(cache.model.blocks[0].markdown.as_ptr(), first_block_ptr);
        assert!(allocation.allocated_bytes < 4 * 1024);
    }

    #[test]
    fn unicode_rescoring_uses_bounded_scratch_for_many_blocks() {
        const BLOCKS: usize = 512;

        let source = (0..BLOCKS)
            .map(|_| "## İstanbul café notes\nTeam context stays here. ".repeat(12))
            .collect::<Vec<_>>()
            .join("\n\n");
        let mut cache = SearchPreviewCache::default();
        assert!(cache.update(&source, "İstanbul"));
        let first_block_ptr = cache.model.blocks[0].markdown.as_ptr();

        let measurement = test_alloc::start_measurement();
        assert!(cache.update(&source, "CAFÉ"));
        let allocation = measurement.finish();

        assert_eq!(cache.model.blocks[0].markdown.as_ptr(), first_block_ptr);
        assert_eq!(cache.model.match_block_index, Some(0));
        assert!(
            allocation.allocated_bytes < 4 * 1024,
            "query rescoring should allocate bounded matcher scratch, not another folded copy of each block ({} bytes for {} source bytes)",
            allocation.allocated_bytes,
            source.len()
        );
    }

    #[gpui_kit::test]
    fn unicode_highlights_index_rendered_markdown_text(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::AppContext as _;

        let state = cx.update(|cx| {
            cx.new(|cx| {
                gpui_kit::base::TextViewState::markdown("### **Naïve café** and `東京`", cx)
            })
        });
        cx.run_until_parked();

        state.read_with(cx, |state, _| {
            let rendered = state.rendered_text();
            let ranges = search_preview_highlight_ranges(rendered.as_str(), "CAFÉ");

            assert_eq!(ranges.len(), 1);
            assert_eq!(&rendered.as_str()[ranges[0].clone()], "café");
        });
    }

    #[gpui_kit::test]
    fn fixture_heading_highlights_formatted_query_after_gpui_markdown_parse(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::AppContext as _;

        let markdown = test_support::fixtures::REFACTOR;
        let state =
            cx.update(|cx| cx.new(|cx| gpui_kit::base::TextViewState::markdown(markdown, cx)));
        cx.run_until_parked();

        state.read_with(cx, |state, _| {
            let rendered = state.rendered_text();
            let heading = "2. Add missing #[derive(Debug)] (and PartialEq, Eq where appropriate)";
            let start = rendered
                .as_str()
                .find(heading)
                .expect("fixture heading should survive the GPUI Markdown parse");
            let line = &rendered.as_str()[start..start + heading.len()];
            assert!(line.contains("PartialEq, Eq"));

            let ranges =
                search_preview_highlight_ranges(line, "AND `PARTIALEQ, EQ` WHERE APPROPRIATE");
            assert_eq!(ranges.len(), 1);
            assert_eq!(
                &line[ranges[0].clone()],
                "and PartialEq, Eq where appropriate"
            );
        });
    }

    #[tokio::test]
    async fn multi_word_search_selects_cooccurrence_from_storage_preview() {
        use entity::note;
        use migration::{Migrator, MigratorTrait};
        use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};

        let db = Database::connect("sqlite::memory:")
            .await
            .expect("search chain test database should connect");
        Migrator::up(&db, None)
            .await
            .expect("search chain test database should migrate");
        let filler = "The preliminary note was just filler text. ".repeat(160);
        note::ActiveModel {
            title: Set("The Bug".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(format!(
                "{filler}\n\n## Why the first root fix was still not enough\n\nThe first repair attempt was incomplete."
            )),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await
        .expect("search chain test note should insert");
        storage::workspace::search::rebuild_search_index(&db)
            .await
            .expect("search chain test index should build");
        let results = storage::workspace::search::search_workspace(&db, "the root fix was", 10)
            .await
            .expect("search chain test search should run");
        assert_eq!(results.len(), 1);

        let blocks = search_preview_blocks(&results[0].preview, "the root fix was");
        let selected = blocks
            .iter()
            .find(|block| block.is_match)
            .expect("search chain should select a block");
        assert!(
            selected.markdown.contains("first root fix"),
            "selected block should be the co-occurrence, got: {}",
            selected.markdown
        );
        let line = selected
            .markdown
            .lines()
            .find(|line| line.contains("root fix"))
            .expect("selected block should contain the term run");
        let ranges = search_preview_highlight_ranges(line, "the root fix was");
        assert_eq!(ranges.len(), 1);
        assert_eq!(&line[ranges[0].clone()], "root fix was");
    }

    #[tokio::test]
    async fn search_preview_follows_the_storage_match_range_across_utf8_crlf_excerpt() {
        use entity::note;
        use migration::{Migrator, MigratorTrait};
        use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};

        let db = Database::connect("sqlite::memory:")
            .await
            .expect("search alignment test database should connect");
        Migrator::up(&db, None)
            .await
            .expect("search alignment test database should migrate");

        let body = format!(
            "Başlangıç 東京 🧭\r\n\r\n{}\r\n\r\n## What a great start to be here; the references use the shortest unique breadcrumb.\r\n\r\n{}## What the selected section covers\r\n\r\nUse /board at the start of a line. The matching details follow.",
            "preface context ".repeat(21),
            "background context ".repeat(55),
        );
        note::ActiveModel {
            title: Set("Readable Board References Showcase".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set(body.clone()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await
        .expect("search alignment test note should insert");
        storage::workspace::search::rebuild_search_index(&db)
            .await
            .expect("search alignment test index should build");

        let result = storage::workspace::search::search_workspace(&db, "What the", 10)
            .await
            .expect("search alignment test query should run")
            .into_iter()
            .next()
            .expect("the note should match the query");
        let match_start = body
            .rfind("What the selected section")
            .expect("the selected co-occurrence should be in the body");
        assert_eq!(
            result.match_range,
            Some((match_start, match_start + "What the".len()))
        );
        let preview_source_offset = result
            .preview_source_offset
            .expect("body matches should include the preview's source byte offset");
        assert!(preview_source_offset > "Başlangıç 東京 🧭".len());
        assert!(body.is_char_boundary(preview_source_offset));

        let heuristic_blocks = search_preview_blocks(&result.preview, "What the");
        let heuristic_match = heuristic_blocks
            .iter()
            .find(|block| block.is_match)
            .expect("the fallback preview matcher should find a matching block");
        assert!(heuristic_match.marker_match);
        assert!(
            heuristic_match
                .markdown
                .contains("What the selected section")
        );

        let mut cache = SearchPreviewCache::default();
        assert!(cache.update_result(&result, "What the"));
        let selected = cache
            .match_markdown()
            .expect("the preview should select the block at the storage match range");
        assert!(selected.contains("What the selected section"));
        assert!(!selected.contains("What a great start"));

        let phrase = "What a great start to be here";
        let phrase_result = storage::workspace::search::search_workspace(&db, phrase, 10)
            .await
            .expect("exact phrase search should run")
            .into_iter()
            .next()
            .expect("the note should contain the exact phrase");
        let phrase_start = body.find(phrase).expect("phrase should be in the body");
        assert_eq!(
            phrase_result.match_range,
            Some((phrase_start, phrase_start + phrase.len())),
            "the later word 'start' must not displace the exact phrase"
        );

        assert!(cache.update_result(&phrase_result, phrase));
        let selected = cache
            .match_markdown()
            .expect("the exact phrase should select a preview block");
        let ranges = search_preview_highlight_ranges(selected, phrase);
        assert_eq!(ranges.len(), 1);
        assert_eq!(
            selected[ranges[0].clone()].to_lowercase(),
            phrase.to_lowercase()
        );
    }

    #[tokio::test]
    async fn title_only_search_does_not_highlight_substrings_in_the_body_preview() {
        use entity::note;
        use migration::{Migrator, MigratorTrait};
        use sea_orm::{ActiveModelTrait, ActiveValue::Set, Database};

        let db = Database::connect("sqlite::memory:")
            .await
            .expect("title-only search test database should connect");
        Migrator::up(&db, None)
            .await
            .expect("title-only search test database should migrate");
        note::ActiveModel {
            title: Set("What the".to_string()),
            project_id: Set(None),
            file_path: Set(None),
            file_managed_by_app: Set(false),
            cached_content: Set("somewhat together".to_string()),
            file_missing_since: Set(None),
            created_at: Set(1),
            updated_at: Set(1),
            ..Default::default()
        }
        .insert(&db)
        .await
        .expect("title-only search note should insert");
        storage::workspace::search::rebuild_search_index(&db)
            .await
            .expect("title-only search index should build");

        let result = storage::workspace::search::search_workspace(&db, "what the", 10)
            .await
            .expect("title-only search should run")
            .into_iter()
            .next()
            .expect("title should match the query");
        assert_eq!(result.match_range, None);
        let mut cache = SearchPreviewCache::default();
        assert!(cache.update_result(&result, "what the"));
        assert!(
            cache.match_markdown().is_none(),
            "body substrings that did not match FTS must not appear as a selected result"
        );
    }

    #[test]
    fn non_note_result_without_a_source_range_selects_its_marked_body_block() {
        use storage::workspace::search::{SearchResult, SearchResultKind};

        let result = SearchResult {
            kind: SearchResultKind::Board,
            item_id: 1,
            open_id: 1,
            project_id: None,
            match_range: None,
            preview_source_offset: None,
            title: "Board".to_string(),
            parent_title: None,
            highlighted_title: "Board".to_string(),
            snippet: "\u{1}needle\u{2}".to_string(),
            preview: "Unrelated block\n\nThe \u{1}needle\u{2} belongs here".to_string(),
        };
        let mut cache = SearchPreviewCache::default();
        assert!(cache.update_result(&result, "needle"));
        assert_eq!(cache.match_markdown(), Some("The needle belongs here"));
    }

    #[test]
    fn unavailable_storage_range_does_not_select_a_different_preview_block() {
        let source = "## \u{1}what\u{2} the first block matches\n\n## \u{1}what\u{2} the second block matches";
        let mut cache = SearchPreviewCache::default();

        assert!(cache.update_with_match(source, "what the", Some((3, 100)), Some(0), false));

        assert_eq!(cache.model.match_block_index, None);
        assert!(cache.model.blocks.iter().all(|block| !block.is_match));
    }

    #[test]
    fn changing_the_result_range_rescores_an_unchanged_preview() {
        let source = "## What the first result says\n\n## What the second result says";
        let first_start = source.find("What").expect("first match should exist");
        let second_start = source.rfind("What").expect("second match should exist");
        let mut cache = SearchPreviewCache::default();

        assert!(cache.update_with_match(
            source,
            "What",
            Some((first_start, first_start + 4)),
            Some(0),
            false,
        ));
        assert_eq!(cache.model.match_block_index, Some(0));

        assert!(cache.update_with_match(
            source,
            "What",
            Some((second_start, second_start + 4)),
            Some(0),
            false,
        ));
        assert_eq!(cache.model.match_block_index, Some(1));
    }

    #[test]
    fn preview_byte_offsets_ignore_a_clipped_fts_marker() {
        let excerpt_starting_inside_a_marked_word = "efix\u{2} context";

        assert_eq!(
            super::preview_byte_offset(excerpt_starting_inside_a_marked_word, 4),
            Some(5)
        );
    }

    #[test]
    fn large_preview_allocation_budget() {
        const BLOCKS: usize = 512;
        const REPEATED_LINES: usize = 10;

        let mut preview = String::with_capacity(800 * 1024);
        for block_index in 0..BLOCKS {
            if block_index > 0 {
                preview.push_str("\n\n");
            }
            preview.push_str("## Project notes\n");
            for _ in 0..REPEATED_LINES {
                preview.push_str(
                    "- Planning details, implementation notes, and follow-up context for the team.\n",
                );
            }
            if block_index == BLOCKS - 2 {
                preview.push_str("The selected \u{1}allocation target\u{2} is in this block.\n");
            }
            preview.push_str("Closing context for this preview block.");
        }

        let started = Instant::now();
        let measurement = test_alloc::start_measurement();
        let blocks = search_preview_blocks(black_box(&preview), black_box("allocation target"));
        black_box(&blocks);
        let allocation = measurement.finish();
        let elapsed = started.elapsed();

        assert_eq!(blocks.len(), BLOCKS);
        assert!(blocks[BLOCKS - 2].is_match);
        assert_eq!(blocks.iter().filter(|block| block.is_match).count(), 1);
        // The initial model owns sanitized GPUI SharedStrings. Converting the temporary
        // cleaned Strings currently costs about 2.07× input allocation here; query-only
        // updates have a separate <4 KiB allocation guard above.
        let allocation_budget = preview.len() * 22 / 10;
        assert!(
            allocation.allocated_bytes < allocation_budget,
            "allocated_bytes={} input_bytes={}",
            allocation.allocated_bytes,
            preview.len()
        );
        assert!(allocation.peak_growth_bytes < allocation_budget);
        assert!(allocation.retained_growth_bytes < allocation_budget);
        eprintln!(
            "search_preview input_bytes={} blocks={BLOCKS} elapsed_micros={} allocated_bytes={} peak_heap_growth_bytes={} retained_heap_growth_bytes={}",
            preview.len(),
            elapsed.as_micros(),
            allocation.allocated_bytes,
            allocation.peak_growth_bytes,
            allocation.retained_growth_bytes
        );
    }
}
