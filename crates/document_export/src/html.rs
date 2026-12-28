use base64::{Engine as _, prelude::BASE64_STANDARD};
use pulldown_cmark::{CowStr, Event, Tag, TagEnd, html::push_html};

use crate::{
    BoardCard, BoardDocument, EmbeddedBoard, ExportDocument, NoteFormat,
    content::{
        alert_title, code_text, diagram_scale, embedded_board_note, markdown_events, shows_title,
    },
    references::{BOARD_URL, REFERENCE_URL},
    resources::{ExportDiagram, ExportResources, SVG_MIME_TYPE, is_remote},
};

mod table;

use table::fit_table;

/// Roughly how many characters of table text fit across a printed page and card.
const NOTE_TABLE_WIDTH: usize = 84;
const CARD_TABLE_WIDTH: usize = 34;

const STYLES: &str = include_str!("export.css");

pub fn render_html(document: &ExportDocument, resources: &ExportResources) -> String {
    let title = escape_html(document.title());
    let (class, subtitle, body) = match document {
        ExportDocument::Note(note) => (
            "note-document",
            String::new(),
            match note.format {
                NoteFormat::Markdown => markdown_html(&note.body, resources, NOTE_TABLE_WIDTH),
                NoteFormat::PlainText => {
                    format!(
                        "<pre class=\"plain-text\">{}</pre>",
                        escape_html(&note.body)
                    )
                }
            },
        ),
        ExportDocument::Board(board) => (
            "board-document",
            format!(
                "<p class=\"subtitle\">{}</p>",
                escape_html(&board.view_name)
            ),
            board_html(board, resources),
        ),
    };
    let header = if shows_title(document, resources) {
        format!(
            "<header class=\"document-header\"><h1 class=\"document-title\">{title}</h1>{subtitle}</header>"
        )
    } else {
        String::new()
    };

    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{title}</title><style>{STYLES}</style></head><body class=\"{class}\">{header}<main>{body}</main></body></html>"
    )
}

fn markdown_html(markdown: &str, resources: &ExportResources, table_width: usize) -> String {
    let mut events = markdown_events(markdown, resources).peekable();
    let mut output = Vec::new();
    let mut table_start = 0;
    let mut in_reference = false;
    let mut lists = Vec::new();
    while let Some(event) = events.next() {
        match event {
            Event::Start(Tag::List(start)) => {
                lists.push((output.len(), start));
                output.push(Event::Start(Tag::List(start)));
            }
            Event::End(TagEnd::List(is_ordered)) => {
                if let Some((index, Some(next))) = lists.pop()
                    && let Some(indent) = number_indent(next.saturating_sub(1))
                    && let Event::Start(Tag::List(Some(first))) = output[index]
                {
                    output[index] = html(format!(
                        "<ol start=\"{first}\" style=\"padding-left:{indent}em\">\n"
                    ));
                }
                output.push(Event::End(TagEnd::List(is_ordered)));
            }
            Event::Start(Tag::Item) => {
                if let Some((_, Some(next))) = lists.last_mut() {
                    *next += 1;
                }
                // A loose item wraps its marker in a paragraph.
                let paragraph = events.next_if(|next| matches!(next, Event::Start(Tag::Paragraph)));
                match events.peek() {
                    Some(Event::TaskListMarker(_)) => {
                        output.push(html("<li class=\"task-item\">"));
                    }
                    _ => output.push(Event::Start(Tag::Item)),
                }
                output.extend(paragraph);
            }
            Event::TaskListMarker(checked) => output.push(Event::InlineHtml(checkbox(checked))),
            Event::Start(Tag::Link { dest_url, .. }) if dest_url.as_ref() == REFERENCE_URL => {
                in_reference = true;
                output.push(Event::InlineHtml("<span class=\"reference\">".into()));
            }
            Event::Start(Tag::Link {
                dest_url, title, ..
            }) if dest_url.as_ref() == BOARD_URL => {
                events.next_if(|next| matches!(next, Event::End(TagEnd::Link)));
                output.extend(
                    resources
                        .board(&title)
                        .map(|board| html(embedded_board_html(board))),
                );
            }
            Event::End(TagEnd::Link) if in_reference => {
                in_reference = false;
                output.push(Event::InlineHtml("</span>".into()));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let Some(scale) = diagram_scale(&kind) else {
                    output.push(Event::Start(Tag::CodeBlock(kind)));
                    continue;
                };
                let text = code_text(&mut events);
                if let Some(diagram) = resources.diagram(&text) {
                    output.push(html(diagram_html(diagram, scale)));
                } else {
                    output.extend([
                        Event::Start(Tag::CodeBlock(kind)),
                        Event::Text(text.into()),
                        Event::End(TagEnd::CodeBlock),
                    ]);
                }
            }
            Event::Start(Tag::Table(alignments)) => {
                table_start = output.len();
                output.push(Event::Start(Tag::Table(alignments)));
            }
            Event::End(TagEnd::Table) => {
                output.push(Event::End(TagEnd::Table));
                let table = output.split_off(table_start);
                output.extend(fit_table(table, table_width));
            }
            Event::Start(Tag::BlockQuote(Some(kind))) => {
                output.push(Event::Start(Tag::BlockQuote(Some(kind))));
                output.push(html(format!(
                    "<p class=\"alert-title\">{}</p>\n",
                    alert_title(kind)
                )));
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let embedded = resources.image(&dest_url).map(|image| {
                    let data = BASE64_STANDARD.encode(&image.bytes);
                    CowStr::from(format!("data:{};base64,{data}", image.mime_type))
                });
                if embedded.is_some() || is_remote(&dest_url) {
                    output.push(Event::Start(Tag::Image {
                        link_type,
                        dest_url: embedded.unwrap_or(dest_url),
                        title,
                        id,
                    }));
                } else {
                    output.push(Event::InlineHtml(
                        "<span class=\"missing-image\">Image unavailable: ".into(),
                    ));
                    for event in events.by_ref() {
                        match event {
                            Event::End(TagEnd::Image) => break,
                            event => output.push(event),
                        }
                    }
                    output.push(Event::InlineHtml("</span>".into()));
                }
            }
            event => output.push(event),
        }
    }

    let mut body = String::new();
    push_html(&mut body, output.into_iter());
    body
}

/// Room for the longest number of a list, when it needs more than usual.
fn number_indent(last: u64) -> Option<f32> {
    let digits = last.to_string().len();
    (digits > 1).then_some(1.05 + 0.6 * digits as f32)
}

fn html<'a>(value: impl Into<CowStr<'a>>) -> Event<'a> {
    Event::Html(value.into())
}

/// An image keeps the diagram's styles and element ids apart from the page's.
fn diagram_html(diagram: &ExportDiagram, scale: f32) -> String {
    let data = BASE64_STANDARD.encode(&diagram.svg);
    let width = (diagram.width * scale).round();
    format!(
        "<figure class=\"diagram\"><img src=\"data:{SVG_MIME_TYPE};base64,{data}\" alt=\"Mermaid diagram\" width=\"{width}\"></figure>\n"
    )
}

fn embedded_board_html(board: &EmbeddedBoard) -> String {
    let mut output = format!(
        "<section class=\"board-view\"><p class=\"board-view-title\">{}</p>",
        escape_html(&board.title)
    );
    for list in board.lists.iter().filter(|list| !list.cards.is_empty()) {
        output.push_str(&format!(
            "<p class=\"board-view-list\">{}</p><ul class=\"board-view-cards\">",
            escape_html(&list.title)
        ));
        for card in &list.cards {
            output.push_str(&format!("<li>{}", escape_html(&card.title)));
            if !card.details.is_empty() {
                output.push_str(&format!(
                    "<span class=\"card-details\">{}</span>",
                    escape_html(&card.details.join(" · "))
                ));
            }
            output.push_str("</li>");
        }
        output.push_str("</ul>");
    }
    if let Some(note) = embedded_board_note(board) {
        output.push_str(&format!("<p class=\"board-view-note\">{note}</p>"));
    }
    output.push_str("</section>\n");
    output
}

/// An inline drawing prints reliably, unlike a disabled native checkbox.
fn checkbox(checked: bool) -> CowStr<'static> {
    if checked {
        "<svg class=\"check\" role=\"img\" aria-label=\"Done\" viewBox=\"0 0 16 16\"><rect x=\".5\" y=\".5\" width=\"15\" height=\"15\" rx=\"3.5\" fill=\"#2f5fd0\"/><path d=\"M4.2 8.3l2.6 2.6 5-5.6\" fill=\"none\" stroke=\"#fff\" stroke-width=\"1.8\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/></svg>".into()
    } else {
        "<svg class=\"check\" role=\"img\" aria-label=\"Not done\" viewBox=\"0 0 16 16\"><rect x=\".75\" y=\".75\" width=\"14.5\" height=\"14.5\" rx=\"3.25\" fill=\"#fff\" stroke=\"#98a2b3\" stroke-width=\"1.5\"/></svg>".into()
    }
}

fn board_html(board: &BoardDocument, resources: &ExportResources) -> String {
    let mut output = String::from("<div class=\"board-columns\">");
    // Printed boards wrap into rows that can start on different pages.
    let per_row = board.columns_per_row();
    for (index, column) in board.columns.iter().enumerate() {
        if index % per_row == 0 {
            if index > 0 {
                output.push_str("</div>");
            }
            output.push_str(&format!(
                "<div class=\"board-row\" style=\"--columns:{per_row}\">"
            ));
        }
        output.push_str(&format!(
            "<section class=\"board-column\"><header class=\"column-header\"><h2>{}</h2><span class=\"card-count\">{}</span></header>",
            escape_html(&column.title),
            column.cards.len()
        ));
        if column.cards.is_empty() {
            output.push_str("<p class=\"empty-column\">No cards</p>");
        }
        for card in &column.cards {
            push_card(&mut output, card, resources);
        }
        output.push_str("</section>");
    }
    if !board.columns.is_empty() {
        output.push_str("</div>");
    }
    output.push_str("</div>");
    output
}

/// Whether a card is likely to fill most of a printed page. Browsers move a whole row of
/// columns to the next page when they may not split such a card.
fn is_tall(card: &BoardCard) -> bool {
    const LINES: usize = 25;
    const LINE_CHARACTERS: usize = 40;
    const IMAGE_LINES: usize = 12;
    let text = card
        .description
        .lines()
        .map(|line| 1 + line.chars().count() / LINE_CHARACTERS)
        .sum::<usize>();
    let images =
        card.description.matches("![").count() + card.description.matches("```mermaid").count();
    text + images * IMAGE_LINES + card.checklist.len() + card.properties.len() > LINES
}

fn push_card(output: &mut String, card: &BoardCard, resources: &ExportResources) {
    let class = if is_tall(card) {
        "board-card tall-card"
    } else {
        "board-card"
    };
    output.push_str(&format!(
        "<article class=\"{class}\"><h3>{}</h3>",
        escape_html(&card.title)
    ));
    if !card.properties.is_empty() {
        output.push_str("<dl class=\"card-properties\">");
        for property in &card.properties {
            output.push_str(&format!(
                "<dt>{}</dt><dd>{}</dd>",
                escape_html(&property.name),
                escape_html(&property.value)
            ));
        }
        output.push_str("</dl>");
    }
    if !card.description.trim().is_empty() {
        output.push_str(&format!(
            "<div class=\"card-description\">{}</div>",
            markdown_html(&card.description, resources, CARD_TABLE_WIDTH)
        ));
    }
    if !card.checklist.is_empty() {
        output.push_str("<ul class=\"checklist\">");
        for item in &card.checklist {
            output.push_str(&format!(
                "<li class=\"task-item\">{}{}</li>",
                checkbox(item.checked),
                escape_html(&item.title)
            ));
        }
        output.push_str("</ul>");
    }
    if !card.attachments.is_empty() {
        output.push_str(&format!(
            "<p class=\"card-attachments\"><span>Attachments</span> {}</p>",
            escape_html(&card.attachments.join(", "))
        ));
    }
    output.push_str("</article>");
}

fn escape_html(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        escaped.push_str(match character {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&#39;",
            _ => {
                escaped.push(character);
                continue;
            }
        });
    }
    escaped
}
