use pulldown_cmark::{CowStr, Event, LinkType, Tag, TagEnd};
use std::ops::Range;

use crate::resources::ExportResources;

/// Destination that marks a workspace reference. The exported file has nothing to open
/// for it, so the renderers style it without linking.
pub(crate) const REFERENCE_URL: &str = "castle:reference";

/// Destination that marks an embedded board. The link stands where a block would, and its
/// title is the reference to look the board up by.
pub(crate) const BOARD_URL: &str = "castle:board";

/// A `[[target]]` or `![[target]]` in Markdown source.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reference<'a> {
    pub range: Range<usize>,
    /// The text between the brackets.
    pub target: &'a str,
    pub is_embed: bool,
    /// Text that belongs in front of the label.
    prefix: &'static str,
}

pub(crate) fn find_references(markdown: &str) -> Vec<Reference<'_>> {
    let mut references = Vec::new();
    let mut offset = 0;
    for line in markdown.split_inclusive('\n') {
        let mut position = 0;
        while let Some(start) = find_unescaped(line, "[[", position) {
            let content = start + 2;
            let Some(end) = find_unescaped(line, "]]", content) else {
                break;
            };
            position = end + 2;
            let target = &line[content..end];
            if target.trim().is_empty() {
                continue;
            }
            let is_embed = line[..start].ends_with('!') && !is_escaped(line, start - 1);
            let start = if is_embed { start - 1 } else { start };
            let fills_line = line[..start].trim().is_empty() && line[position..].trim().is_empty();
            references.push(Reference {
                range: offset + start..offset + position,
                target,
                is_embed,
                prefix: if is_embed && !fills_line { "!" } else { "" },
            });
        }
        offset += line.len();
    }
    references
}

fn find_unescaped(line: &str, needle: &str, from: usize) -> Option<usize> {
    line[from..]
        .match_indices(needle)
        .map(|(index, _)| from + index)
        .find(|index| !is_escaped(line, *index))
}

fn is_escaped(line: &str, index: usize) -> bool {
    let slashes = line[..index]
        .bytes()
        .rev()
        .take_while(|byte| *byte == b'\\');
    slashes.count() % 2 == 1
}

/// Replaces the text events of labelled references outside code with one link to
/// [`REFERENCE_URL`], and paragraphs that only embed a known board with one to [`BOARD_URL`].
pub(crate) fn label_references<'a>(
    events: impl Iterator<Item = (Event<'a>, Range<usize>)>,
    markdown: &'a str,
    resources: &'a ExportResources,
) -> impl Iterator<Item = Event<'a>> {
    let mut references = find_references(markdown)
        .into_iter()
        .filter_map(|reference| Some((resources.reference_label(reference.target)?, reference)))
        .peekable();
    let mut in_code = false;
    let mut is_labelled = false;
    let mut in_board = false;
    events.flat_map(move |(event, range)| {
        if in_board {
            in_board = !matches!(event, Event::End(TagEnd::Paragraph));
            return [
                (!in_board).then_some(Event::End(TagEnd::Link)),
                None,
                None,
                None,
            ]
            .into_iter()
            .flatten();
        }
        match event {
            Event::Start(Tag::CodeBlock(_)) => in_code = true,
            Event::End(TagEnd::CodeBlock) => in_code = false,
            _ => {}
        }
        while references
            .next_if(|(_, reference)| reference.range.end <= range.start)
            .is_some()
        {
            is_labelled = false;
        }
        if matches!(event, Event::Start(Tag::Paragraph))
            && let Some((_, reference)) = references.peek()
            && reference.is_embed
            && markdown[range.clone()].trim() == &markdown[reference.range.clone()]
            && resources.board(reference.target).is_some()
        {
            in_board = true;
            return [
                Some(link_start(BOARD_URL, reference.target)),
                None,
                None,
                None,
            ]
            .into_iter()
            .flatten();
        }
        let Some((label, reference)) = references.peek().filter(|(_, reference)| {
            !in_code
                && is_inline(&event)
                && reference.range.start <= range.start
                && range.end <= reference.range.end
        }) else {
            return [Some(event), None, None, None].into_iter().flatten();
        };
        if std::mem::replace(&mut is_labelled, true) {
            return [None, None, None, None].into_iter().flatten();
        }
        [
            (!reference.prefix.is_empty()).then(|| Event::Text(reference.prefix.into())),
            Some(link_start(REFERENCE_URL, "")),
            Some(Event::Text((*label).into())),
            Some(Event::End(TagEnd::Link)),
        ]
        .into_iter()
        .flatten()
    })
}

fn link_start<'a>(url: &'static str, title: &'a str) -> Event<'a> {
    Event::Start(Tag::Link {
        link_type: LinkType::Inline,
        dest_url: url.into(),
        title: title.into(),
        id: CowStr::Borrowed(""),
    })
}

/// Block events can share their range with a reference that is their only content.
fn is_inline(event: &Event<'_>) -> bool {
    matches!(
        event,
        Event::Text(_)
            | Event::Code(_)
            | Event::FootnoteReference(_)
            | Event::Start(Tag::Emphasis | Tag::Strong | Tag::Strikethrough | Tag::Link { .. })
            | Event::End(TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link)
    )
}
