//! Markdown parsing shared by the HTML and PDF renderers.

use pulldown_cmark::{
    Alignment, BlockQuoteKind, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd,
};
use std::{collections::HashMap, rc::Rc};

use crate::{
    EmbeddedBoard, ExportDocument, NoteDocument, NoteFormat,
    references::{BOARD_URL, REFERENCE_URL, label_references},
    resources::ExportResources,
};

/// Parses Markdown with raw HTML downgraded to text, except for the line breaks
/// people write inside table cells, and workspace references replaced by what they show.
pub(crate) fn markdown_events<'a>(
    markdown: &'a str,
    resources: &'a ExportResources,
) -> impl Iterator<Item = Event<'a>> {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_SMART_PUNCTUATION
        | Options::ENABLE_GFM;
    let events = Parser::new_ext(markdown, options).into_offset_iter();
    label_references(events, markdown, resources).map(|event| match event {
        Event::InlineHtml(value) if is_line_break_tag(&value) => Event::HardBreak,
        Event::Html(value) | Event::InlineHtml(value) => Event::Text(value),
        Event::Start(Tag::HtmlBlock) => Event::Start(Tag::Paragraph),
        Event::End(TagEnd::HtmlBlock) => Event::End(TagEnd::Paragraph),
        event => event,
    })
}

fn is_line_break_tag(html: &str) -> bool {
    html.strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .map(|tag| tag.trim_end_matches('/').trim())
        .is_some_and(|tag| tag.eq_ignore_ascii_case("br"))
}

/// How large to draw a fenced Mermaid block, or `None` for other code.
///
/// The fence can name a percentage, as in ` ```mermaid 80 `.
pub(crate) fn diagram_scale(kind: &CodeBlockKind<'_>) -> Option<f32> {
    let CodeBlockKind::Fenced(info) = kind else {
        return None;
    };
    let mut words = info.split_whitespace();
    if words.next() != Some("mermaid") {
        return None;
    }
    let percent = words
        .next()
        .and_then(|word| word.parse::<u16>().ok())
        .unwrap_or(100);
    Some(f32::from(percent.clamp(10, 500)) / 100.0)
}

/// Reads the text of a code block whose start tag was just consumed.
pub(crate) fn code_text<'a>(events: &mut impl Iterator<Item = Event<'a>>) -> String {
    events
        .take_while(|event| !matches!(event, Event::End(TagEnd::CodeBlock)))
        .filter_map(|event| match event {
            Event::Text(text) => Some(text.into_string()),
            _ => None,
        })
        .collect()
}

/// Whether the document needs its own title, or the note already opens with it.
pub(crate) fn shows_title(document: &ExportDocument, resources: &ExportResources) -> bool {
    let ExportDocument::Note(NoteDocument {
        title,
        body,
        format: NoteFormat::Markdown,
    }) = document
    else {
        return true;
    };
    match parse_blocks(body, resources).first() {
        Some(Block::Heading { level: 1, content }) => {
            normalized(&plain_text(content)) != normalized(title)
        }
        _ => true,
    }
}

fn normalized(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// What an embedded board says below its cards.
pub(crate) fn embedded_board_note(board: &EmbeddedBoard) -> Option<String> {
    match board.omitted_cards {
        0 if board.lists.iter().all(|list| list.cards.is_empty()) => {
            Some("No cards match this view.".to_string())
        }
        0 => None,
        1 => Some("1 more card on the board.".to_string()),
        count => Some(format!("{count} more cards on the board.")),
    }
}

pub(crate) fn alert_title(kind: BlockQuoteKind) -> &'static str {
    match kind {
        BlockQuoteKind::Note => "Note",
        BlockQuoteKind::Tip => "Tip",
        BlockQuoteKind::Important => "Important",
        BlockQuoteKind::Warning => "Warning",
        BlockQuoteKind::Caution => "Caution",
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub code: bool,
    pub superscript: bool,
    pub link: Option<Rc<str>>,
    /// Names another workspace item.
    pub reference: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Inline {
    Text { text: String, style: InlineStyle },
    LineBreak,
    Image { source: String, alt: String },
}

pub(crate) fn plain_text(content: &[Inline]) -> String {
    content
        .iter()
        .map(|inline| match inline {
            Inline::Text { text, .. } => text.as_str(),
            Inline::LineBreak => " ",
            Inline::Image { alt, .. } => alt.as_str(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Block {
    Heading {
        level: u8,
        content: Vec<Inline>,
    },
    Paragraph(Vec<Inline>),
    Code {
        text: String,
        /// Set for Mermaid blocks.
        diagram_scale: Option<f32>,
    },
    Quote {
        kind: Option<BlockQuoteKind>,
        blocks: Vec<Block>,
    },
    List {
        start: Option<u64>,
        items: Vec<ListItem>,
    },
    Table(Table),
    Rule,
    Footnote {
        number: usize,
        blocks: Vec<Block>,
    },
    /// An embedded board, named by its reference.
    Board(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ListItem {
    pub checked: Option<bool>,
    pub blocks: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Table {
    pub alignments: Vec<Alignment>,
    /// The first row is the header.
    pub rows: Vec<Vec<Vec<Inline>>>,
}

pub(crate) fn parse_blocks(markdown: &str, resources: &ExportResources) -> Vec<Block> {
    BlockParser {
        events: markdown_events(markdown, resources),
        style: InlineStyle::default(),
        task: None,
        footnotes: HashMap::new(),
    }
    .blocks()
}

struct BlockParser<'a, I: Iterator<Item = Event<'a>>> {
    events: I,
    style: InlineStyle,
    task: Option<bool>,
    footnotes: HashMap<String, usize>,
}

impl<'a, I: Iterator<Item = Event<'a>>> BlockParser<'a, I> {
    /// Reads blocks up to the end tag of the enclosing container, which it consumes.
    fn blocks(&mut self) -> Vec<Block> {
        let mut blocks = Vec::new();
        // Tight list items hold inline content without a surrounding paragraph.
        let mut loose = Vec::new();
        while let Some(event) = self.events.next() {
            let block = match event {
                Event::Start(Tag::Paragraph) => {
                    let content = self.inlines();
                    (!content.is_empty()).then_some(Block::Paragraph(content))
                }
                Event::Start(Tag::Heading { level, .. }) => Some(Block::Heading {
                    level: heading_level(level),
                    content: self.inlines(),
                }),
                Event::Start(Tag::CodeBlock(kind)) => Some(self.code_block(kind)),
                Event::Start(Tag::BlockQuote(kind)) => Some(Block::Quote {
                    kind,
                    blocks: self.blocks(),
                }),
                Event::Start(Tag::List(start)) => Some(Block::List {
                    start,
                    items: self.list_items(),
                }),
                Event::Start(Tag::Table(alignments)) => Some(self.table(alignments)),
                Event::Start(Tag::FootnoteDefinition(label)) => {
                    let number = self.footnote_number(&label);
                    Some(Block::Footnote {
                        number,
                        blocks: self.blocks(),
                    })
                }
                Event::Start(Tag::Link {
                    dest_url, title, ..
                }) if dest_url.as_ref() == BOARD_URL => Some(Block::Board(title.into_string())),
                Event::Rule => Some(Block::Rule),
                Event::End(end) if !is_inline_end(end) => break,
                event => {
                    self.inline(event, &mut loose);
                    continue;
                }
            };
            flush_paragraph(&mut loose, &mut blocks);
            blocks.extend(block);
        }
        flush_paragraph(&mut loose, &mut blocks);
        blocks
    }

    fn inlines(&mut self) -> Vec<Inline> {
        let mut content = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::End(end) if !is_inline_end(end) => break,
                event => self.inline(event, &mut content),
            }
        }
        content
    }

    fn inline(&mut self, event: Event<'a>, content: &mut Vec<Inline>) {
        match event {
            Event::Start(Tag::Strong) => self.style.bold = true,
            Event::End(TagEnd::Strong) => self.style.bold = false,
            Event::Start(Tag::Emphasis) => self.style.italic = true,
            Event::End(TagEnd::Emphasis) => self.style.italic = false,
            Event::Start(Tag::Strikethrough) => self.style.strikethrough = true,
            Event::End(TagEnd::Strikethrough) => self.style.strikethrough = false,
            Event::Start(Tag::Link { dest_url, .. }) if dest_url.as_ref() == REFERENCE_URL => {
                self.style.reference = true;
            }
            Event::End(TagEnd::Link) if self.style.reference => self.style.reference = false,
            Event::Start(Tag::Link { dest_url, .. }) => {
                self.style.link = Some(Rc::from(dest_url.as_ref()));
            }
            Event::End(TagEnd::Link) => self.style.link = None,
            Event::Start(Tag::Image { dest_url, .. }) => {
                let alt = self.image_alt();
                content.push(Inline::Image {
                    source: dest_url.into_string(),
                    alt,
                });
            }
            Event::Text(text) => self.push_text(&text, self.style.clone(), content),
            Event::Code(text) => {
                let style = InlineStyle {
                    code: true,
                    ..self.style.clone()
                };
                self.push_text(&text, style, content);
            }
            Event::SoftBreak => self.push_text(" ", self.style.clone(), content),
            Event::HardBreak => content.push(Inline::LineBreak),
            Event::TaskListMarker(checked) => self.task = Some(checked),
            Event::FootnoteReference(label) => {
                let style = InlineStyle {
                    superscript: true,
                    ..self.style.clone()
                };
                let number = self.footnote_number(&label).to_string();
                self.push_text(&number, style, content);
            }
            _ => {}
        }
    }

    fn push_text(&self, text: &str, style: InlineStyle, content: &mut Vec<Inline>) {
        let starts_line = matches!(
            content.last(),
            Some(Inline::LineBreak | Inline::Image { .. })
        );
        let text = if starts_line && !style.code {
            text.trim_start()
        } else {
            text
        };
        if text.is_empty() {
            return;
        }
        if let Some(Inline::Text {
            text: previous,
            style: previous_style,
        }) = content.last_mut()
            && *previous_style == style
        {
            previous.push_str(text);
        } else {
            content.push(Inline::Text {
                text: text.to_string(),
                style,
            });
        }
    }

    fn image_alt(&mut self) -> String {
        let mut alt = String::new();
        for event in self.events.by_ref() {
            match event {
                Event::End(TagEnd::Image) => break,
                Event::Text(text) | Event::Code(text) => alt.push_str(&text),
                Event::SoftBreak | Event::HardBreak => alt.push(' '),
                _ => {}
            }
        }
        alt
    }

    fn code_block(&mut self, kind: CodeBlockKind<'a>) -> Block {
        Block::Code {
            diagram_scale: diagram_scale(&kind),
            text: code_text(&mut self.events),
        }
    }

    fn list_items(&mut self) -> Vec<ListItem> {
        let mut items = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::Item) => {
                    let outer_task = self.task.take();
                    let blocks = self.blocks();
                    items.push(ListItem {
                        checked: std::mem::replace(&mut self.task, outer_task),
                        blocks,
                    });
                }
                Event::End(TagEnd::List(_)) => break,
                _ => {}
            }
        }
        items
    }

    fn table(&mut self, alignments: Vec<Alignment>) -> Block {
        let mut rows = Vec::new();
        while let Some(event) = self.events.next() {
            match event {
                Event::Start(Tag::TableHead | Tag::TableRow) => rows.push(Vec::new()),
                Event::Start(Tag::TableCell) => {
                    let cell = self.inlines();
                    if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        Block::Table(Table { alignments, rows })
    }

    fn footnote_number(&mut self, label: &str) -> usize {
        let next = self.footnotes.len() + 1;
        *self.footnotes.entry(label.to_string()).or_insert(next)
    }
}

fn flush_paragraph(content: &mut Vec<Inline>, blocks: &mut Vec<Block>) {
    if !content.is_empty() {
        blocks.push(Block::Paragraph(std::mem::take(content)));
    }
}

fn is_inline_end(end: TagEnd) -> bool {
    matches!(
        end,
        TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough | TagEnd::Link | TagEnd::Image
    )
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}
