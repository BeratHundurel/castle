use std::ops::Range;

use unicode_normalization::{UnicodeNormalization as _, char::is_combining_mark};
use unicode_script::{Script, UnicodeScript as _};

/// UTF-8 ranges of the longest contiguous query token runs in `text`.
/// Markdown punctuation separates tokens; folding never changes source offsets.
pub fn search_text_highlight_ranges(text: &str, query: &str) -> Vec<Range<usize>> {
    SearchTextQuery::new(query).ranges(text, true)
}

/// Parsed search terms shared by source navigation and rendered-text highlighting.
pub struct SearchTextQuery {
    terms: Vec<String>,
    prefixes: Vec<bool>,
}

#[derive(Default)]
/// Reusable scoring buffers, bounded by the query and the largest visited word.
pub struct SearchTextMatchScratch {
    lengths: Vec<usize>,
    word: String,
}

impl SearchTextQuery {
    pub fn new(query: &str) -> Self {
        let tokens = word_spans(query).collect::<Vec<_>>();
        let multi_term = tokens.len() > 1;
        Self {
            terms: tokens
                .iter()
                .map(|range| fold_search_text(&query[range.clone()]))
                .collect(),
            prefixes: tokens
                .iter()
                .enumerate()
                .map(|(index, range)| {
                    let chars = query[range.clone()].chars().count();
                    !multi_term || chars > 2 || index + 1 == tokens.len() && chars > 1
                })
                .collect(),
        }
    }

    pub fn match_score(&self, text: &str) -> usize {
        self.match_score_with_scratch(text, &mut SearchTextMatchScratch::default())
    }

    pub fn match_score_with_scratch(
        &self,
        text: &str,
        scratch: &mut SearchTextMatchScratch,
    ) -> usize {
        let exact = self.matching_score(text, false, scratch);
        if exact == self.terms.len() {
            exact
        } else {
            exact.max(self.matching_score(text, true, scratch))
        }
    }

    fn matching_score(
        &self,
        text: &str,
        allow_prefix: bool,
        scratch: &mut SearchTextMatchScratch,
    ) -> usize {
        scratch.lengths.resize(self.terms.len(), 0);
        scratch.lengths.fill(0);
        let mut best = 0;
        for span in word_spans(text) {
            scratch.word.clear();
            fold_search_text_into(&text[span], &mut scratch.word);
            for index in (0..self.terms.len()).rev() {
                let matches = scratch.word == self.terms[index]
                    || allow_prefix
                        && self.prefixes[index]
                        && scratch.word.starts_with(&self.terms[index]);
                scratch.lengths[index] = if matches {
                    1 + if index == 0 {
                        0
                    } else {
                        scratch.lengths[index - 1]
                    }
                } else {
                    0
                };
                best = best.max(scratch.lengths[index]);
                if best == self.terms.len() {
                    return best;
                }
            }
        }
        best
    }

    pub fn best_range(&self, text: &str) -> Option<Range<usize>> {
        self.ranges(text, false).into_iter().next()
    }

    fn ranges(&self, text: &str, all: bool) -> Vec<Range<usize>> {
        if self.terms.is_empty() {
            return Vec::new();
        }
        if self.terms.len() == 1 {
            return self.matching_runs(text, true, all).1;
        }
        let (exact_len, exact) = self.matching_runs(text, false, all);
        if exact_len == self.terms.len() {
            return exact;
        }
        let (prefix_len, prefix) = self.matching_runs(text, true, all);
        if prefix_len > exact_len {
            prefix
        } else {
            exact
        }
    }

    fn matching_runs(
        &self,
        text: &str,
        allow_prefix: bool,
        all: bool,
    ) -> (usize, Vec<Range<usize>>) {
        let mut lengths = vec![0; self.terms.len()];
        let mut starts = vec![0; self.terms.len()];
        let mut best_len = 0;
        let mut ranges = Vec::new();
        let mut word = String::new();
        for span in word_spans(text) {
            word.clear();
            fold_search_text_into(&text[span.clone()], &mut word);
            for index in (0..self.terms.len()).rev() {
                let matches = word == self.terms[index]
                    || allow_prefix && self.prefixes[index] && word.starts_with(&self.terms[index]);
                if matches {
                    let preceding = if index == 0 { 0 } else { lengths[index - 1] };
                    lengths[index] = preceding + 1;
                    starts[index] = if preceding == 0 {
                        span.start
                    } else {
                        starts[index - 1]
                    };
                    if lengths[index] > best_len {
                        best_len = lengths[index];
                        ranges.clear();
                    }
                    if lengths[index] == best_len && (all || ranges.is_empty()) {
                        ranges.push(starts[index]..span.end);
                    }
                    if !all && best_len == self.terms.len() {
                        return (best_len, ranges);
                    }
                } else {
                    lengths[index] = 0;
                }
            }
        }
        ranges.sort_by_key(|range| (range.start, range.end));
        ranges.dedup();
        let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
        for range in ranges {
            if let Some(last) = merged.last_mut()
                && range.start <= last.end
            {
                last.end = last.end.max(range.end);
            } else {
                merged.push(range);
            }
        }
        (best_len, merged)
    }
}

pub(super) fn word_spans(text: &str) -> impl Iterator<Item = Range<usize>> + '_ {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let start = loop {
            let (index, ch) = chars.next()?;
            if ch.is_alphanumeric() {
                break index;
            }
        };
        while let Some((_, ch)) = chars.peek() {
            if ch.is_alphanumeric() || is_combining_mark(*ch) {
                chars.next();
            } else {
                break;
            }
        }
        Some(start..chars.peek().map(|(index, _)| *index).unwrap_or(text.len()))
    })
}

pub fn fold_search_text(value: &str) -> String {
    let mut folded = String::with_capacity(value.len());
    fold_search_text_into(value, &mut folded);
    folded
}

fn fold_search_text_into(value: &str, folded: &mut String) {
    if value.is_ascii() {
        folded.extend(value.chars().map(|ch| ch.to_ascii_lowercase()));
        return;
    }
    let mut previous_script = Script::Common;
    for ch in value.chars() {
        let source_is_mark = is_combining_mark(ch);
        let strip_latin_marks = if source_is_mark {
            previous_script == Script::Latin
        } else {
            previous_script = ch.script();
            ch.script() == Script::Latin
        };
        let lowercase_char = casefold::simple_fold_char(ch);
        if strip_latin_marks {
            folded.extend(
                lowercase_char
                    .nfd()
                    .map(casefold::simple_fold_char)
                    .filter(|ch| !is_combining_mark(*ch)),
            );
        } else {
            folded.push(lowercase_char);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SearchTextQuery, search_text_highlight_ranges};

    #[test]
    fn prefix_search_highlights_all_matching_words_including_exact_words() {
        let text = "start starts restart start";
        let selected = search_text_highlight_ranges(text, "start")
            .into_iter()
            .map(|range| &text[range])
            .collect::<Vec<_>>();
        assert_eq!(selected, vec!["start", "starts", "start"]);
        assert_eq!(
            SearchTextQuery::new("a").best_range("alphabet and a"),
            Some(0..8)
        );
    }

    #[test]
    fn exact_phrase_precedes_longer_prefix_matches() {
        let text = "root fixes; root fix; root fixed";
        assert_eq!(
            SearchTextQuery::new("root fix").best_range(text),
            Some(12..20)
        );
    }
}
