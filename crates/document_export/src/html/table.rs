use pulldown_cmark::{CowStr, Event, Tag, TagEnd};

/// Words longer than this may break when printed instead of widening their column.
const LONG_WORD: usize = 20;
/// Room reserved for a word that may break.
const BROKEN_WORD: usize = 12;
/// Cells up to this length, such as dates, stay on one line when the table has room.
const SHORT_CELL: usize = 16;
const CELL_PADDING: usize = 4;
const COMPACT_CELL_PADDING: usize = 2;

/// Wraps a table for scrolling on screen and chooses how its cells may wrap so
/// that it fits a page about `page_width` characters wide.
pub(super) fn fit_table(table: Vec<Event<'_>>, page_width: usize) -> Vec<Event<'_>> {
    let cells = measure_cells(&table);
    let keeps_short_cells = table_width(&cells, CELL_PADDING, |cell| {
        if cell.length <= SHORT_CELL {
            cell.length
        } else {
            cell.longest_word
        }
    }) <= page_width;
    let words_width = |padding| table_width(&cells, padding, |cell| cell.longest_word);
    // Compact text is three quarters of the normal size.
    let compact_page_width = page_width * 4 / 3;
    let class = if words_width(CELL_PADDING) <= page_width {
        "table-scroll"
    } else if words_width(COMPACT_CELL_PADDING) <= compact_page_width {
        "table-scroll compact"
    } else {
        "table-scroll compact crowded"
    };

    let mut output = vec![Event::Html(format!("<div class=\"{class}\">").into())];
    let mut cells = cells.into_iter();
    let mut keeps_cell = false;
    let mut in_image = false;
    for event in table {
        match event {
            Event::Start(Tag::TableCell) => {
                output.push(Event::Start(Tag::TableCell));
                keeps_cell = keeps_short_cells
                    && cells
                        .next()
                        .is_some_and(|cell| cell.length <= SHORT_CELL && cell.may_wrap);
                if keeps_cell {
                    output.push(Event::InlineHtml("<span class=\"short-cell\">".into()));
                }
            }
            Event::End(TagEnd::TableCell) => {
                if keeps_cell {
                    output.push(Event::InlineHtml("</span>".into()));
                }
                output.push(Event::End(TagEnd::TableCell));
            }
            Event::Text(text) if !in_image && has_long_word(&text) => {
                for word in text.split_inclusive(char::is_whitespace) {
                    push_word(
                        &mut output,
                        Event::Text(CowStr::from(word.to_owned())),
                        word,
                    );
                }
            }
            Event::Code(code) if !in_image => {
                let word = code.to_string();
                push_word(&mut output, Event::Code(code), &word);
            }
            event => {
                match event {
                    Event::Start(Tag::Image { .. }) => in_image = true,
                    Event::End(TagEnd::Image) => in_image = false,
                    _ => {}
                }
                output.push(event);
            }
        }
    }
    output.push(Event::Html("</div>\n".into()));
    output
}

fn push_word<'a>(output: &mut Vec<Event<'a>>, event: Event<'a>, text: &str) {
    if has_long_word(text) {
        output.push(Event::InlineHtml("<span class=\"long-word\">".into()));
        output.push(event);
        output.push(Event::InlineHtml("</span>".into()));
    } else {
        output.push(event);
    }
}

fn has_long_word(text: &str) -> bool {
    text.split_whitespace()
        .any(|word| word.chars().count() > LONG_WORD)
}

#[derive(Default)]
struct Cell {
    column: usize,
    length: usize,
    longest_word: usize,
    may_wrap: bool,
}

fn measure_cells(table: &[Event<'_>]) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    let mut column = 0;
    let mut in_image = false;
    for event in table {
        match event {
            Event::Start(Tag::TableHead | Tag::TableRow) => column = 0,
            Event::Start(Tag::TableCell) => {
                cells.push(Cell {
                    column,
                    ..Cell::default()
                });
                column += 1;
            }
            Event::Start(Tag::Image { .. }) => in_image = true,
            Event::End(TagEnd::Image) => in_image = false,
            Event::Text(text) | Event::Code(text) if !in_image => {
                if let Some(cell) = cells.last_mut() {
                    cell.length += text.chars().count();
                    cell.may_wrap |= text
                        .contains(|character: char| character.is_whitespace() || character == '-');
                    for word in text.split_whitespace() {
                        let length = match word.chars().count() {
                            length if length > LONG_WORD => BROKEN_WORD,
                            length => length,
                        };
                        cell.longest_word = cell.longest_word.max(length);
                    }
                }
            }
            _ => {}
        }
    }
    cells
}

fn table_width(cells: &[Cell], padding: usize, cell_width: impl Fn(&Cell) -> usize) -> usize {
    let mut columns: Vec<usize> = Vec::new();
    for cell in cells {
        if columns.len() <= cell.column {
            columns.resize(cell.column + 1, 0);
        }
        columns[cell.column] = columns[cell.column].max(cell_width(cell));
    }
    columns.iter().map(|width| width + padding).sum()
}
