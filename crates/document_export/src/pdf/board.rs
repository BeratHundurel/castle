use super::{
    INK, LINE, MUTED, TEXT, WHITE,
    blocks::{BlockLayout, Marker},
    draw::{Draw, Rgb, Shape},
    draw_line,
    flow::{self, Frame, Pages, Position, Strip},
    fonts::Face,
    text::{Span, break_lines, content_widths},
};
use crate::{BoardCard, BoardColumn, BoardDocument, BoardProperty, content::parse_blocks};

const COLUMN_GAP: f32 = 10.0;
const COLUMN_PADDING: f32 = 7.0;
const CARD_PADDING: f32 = 8.0;
const CARD_GAP: f32 = 6.0;
const COLUMN_FILL: Rgb = Rgb(0xf1f3f6);
const COUNT_FILL: Rgb = Rgb(0xe0e4eb);
const SIZE: f32 = 8.5;

/// Places the columns side by side, each flowing over as many pages as it needs.
pub(super) fn place(
    board: &BoardDocument,
    layout: &mut BlockLayout,
    pages: &mut Pages,
    x: f32,
    width: f32,
    start: Position,
) {
    if board.columns.is_empty() {
        return;
    }
    layout.size = SIZE;
    layout.in_card = true;
    let per_row = board.columns_per_row();
    let column_width = (width - COLUMN_GAP * (per_row - 1) as f32) / per_row as f32;

    let mut row_start = start;
    for (row_index, row) in board.columns.chunks(per_row).enumerate() {
        let columns = row
            .iter()
            .map(|column| column_strips(column, layout, column_width))
            .collect::<Vec<_>>();
        if row_index > 0 {
            row_start = next_row_start(pages, row_start, &columns);
        }
        let mut end = row_start;
        for (index, strips) in columns.iter().enumerate() {
            let x = x + index as f32 * (column_width + COLUMN_GAP);
            let position = pages.place(strips, x, row_start);
            if (position.page, position.y) > (end.page, end.y) {
                end = position;
            }
        }
        row_start = Position {
            y: end.y + COLUMN_GAP,
            ..end
        };
    }
}

/// Starts a row on a new page unless every column can show its first card.
fn next_row_start(pages: &Pages, position: Position, columns: &[Vec<Strip>]) -> Position {
    let needed = columns
        .iter()
        .map(|strips| {
            let first_group = strips.iter().position(|strip| !strip.keep_with_next);
            strips[..=first_group.unwrap_or(strips.len() - 1)]
                .iter()
                .map(|strip| strip.height)
                .sum::<f32>()
        })
        .fold(0.0, f32::max);
    if position.y + needed > pages.bottom {
        Position {
            page: position.page + 1,
            y: pages.top,
        }
    } else {
        position
    }
}

fn column_strips(column: &BoardColumn, layout: &mut BlockLayout, width: f32) -> Vec<Strip> {
    let inner = width - 2.0 * COLUMN_PADDING;
    let header = column_header(&column.title, Some(column.cards.len()), layout, inner);
    let continued = column_header(
        &format!("{} (continued)", column.title),
        None,
        layout,
        inner,
    );

    let mut body = Vec::new();
    if column.cards.is_empty() {
        let empty = Span::new("No cards", Face::Regular, SIZE, MUTED);
        body.extend(layout.text(vec![empty], SIZE * 1.5, inner));
    }
    for (index, card) in column.cards.iter().enumerate() {
        if index > 0 {
            body.push(Strip::gap(CARD_GAP));
        }
        body.extend(card_strips(card, layout, inner));
    }
    for strip in &mut body {
        strip.repeat.splice(0..0, continued.iter().cloned());
    }

    let mut strips = header;
    if let Some(last) = body.last_mut() {
        last.keep_with_next = true;
    }
    strips.extend(body);
    strips.push(Strip::space(COLUMN_PADDING));
    flow::shift(&mut strips, COLUMN_PADDING);
    Frame {
        width,
        fill: COLUMN_FILL,
        border: None,
        radius: 7.0,
        // The repeated header brings its own room.
        page_padding: (0.0, 3.0),
    }
    .enclose(&mut strips);
    strips
}

fn column_header(
    title: &str,
    count: Option<usize>,
    layout: &mut BlockLayout,
    width: f32,
) -> Vec<Strip> {
    let badge = count.map(|count| {
        let count = Span::new(count.to_string(), Face::Regular, 7.5, MUTED);
        break_lines(&mut layout.fonts, vec![count], width).remove(0)
    });
    let badge_width = badge.as_ref().map_or(0.0, |badge| badge.width + 9.0);
    let title = Span::new(title, Face::Bold, 9.5, INK);
    let line_height = 14.0;
    let mut lines = layout.text(vec![title], line_height, width - badge_width - 6.0);
    if let (Some(badge), Some(line)) = (badge, lines.first_mut()) {
        let x = width - badge_width;
        line.draws.push(Draw {
            x,
            y: 1.0,
            shape: Shape::Fill {
                width: badge_width,
                height: 12.0,
                corners: [6.0; 4],
                color: COUNT_FILL,
            },
        });
        draw_line(&badge, x + 4.5, 9.6, &mut line.draws);
    }
    let mut strips = vec![Strip::space(COLUMN_PADDING)];
    strips.extend(lines);
    strips.push(Strip::space(5.0));
    strips.into_iter().map(Strip::kept).collect()
}

fn card_strips(card: &BoardCard, layout: &mut BlockLayout, width: f32) -> Vec<Strip> {
    let inner = width - 2.0 * CARD_PADDING;
    let title = Span::new(&card.title, Face::Bold, 9.0, INK);
    let mut sections = vec![layout.text(vec![title], 12.5, inner)];
    if !card.properties.is_empty() {
        sections.push(properties(&card.properties, layout, inner));
    }
    if !card.description.trim().is_empty() {
        let blocks = parse_blocks(&card.description, layout.resources);
        sections.push(layout.blocks(&blocks, inner));
    }
    if !card.checklist.is_empty() {
        let indent = SIZE * 1.5;
        let mut checklist = Vec::new();
        for (index, item) in card.checklist.iter().enumerate() {
            if index > 0 {
                checklist.push(Strip::gap(2.0));
            }
            let title = Span::new(&item.title, Face::Regular, SIZE, TEXT);
            let mut lines = layout.text(vec![title], SIZE * 1.4, inner - indent);
            flow::shift(&mut lines, indent);
            layout.mark(&mut lines[0], &Marker::Checkbox(item.checked), indent);
            checklist.extend(lines);
        }
        sections.push(checklist);
    }
    if !card.attachments.is_empty() {
        sections.push(properties(
            &[BoardProperty {
                name: "Attachments".to_string(),
                value: card.attachments.join(", "),
            }],
            layout,
            inner,
        ));
    }

    let mut strips = vec![Strip::space(CARD_PADDING * 0.85)];
    for (index, section) in sections.into_iter().enumerate() {
        if index > 0 {
            strips.push(Strip::gap(5.5));
        }
        strips.extend(section);
    }
    strips.push(Strip::space(CARD_PADDING * 0.85));
    flow::keep_together(&mut strips);
    if let Some(last) = strips.last_mut() {
        last.keep_with_next = false;
    }
    flow::shift(&mut strips, CARD_PADDING);
    Frame {
        width,
        fill: WHITE,
        border: Some(LINE),
        radius: 5.0,
        page_padding: (CARD_PADDING * 0.85, 4.0),
    }
    .enclose(&mut strips);
    strips
}

/// Name and value pairs in two aligned columns.
fn properties(properties: &[BoardProperty], layout: &mut BlockLayout, width: f32) -> Vec<Strip> {
    let size = SIZE * 0.94;
    let line_height = size * 1.45;
    let name =
        |property: &BoardProperty| vec![Span::new(&property.name, Face::Regular, size, MUTED)];
    let name_width = properties
        .iter()
        .map(|property| content_widths(&mut layout.fonts, name(property)).1)
        .fold(0.0, f32::max)
        .min(width * 0.45)
        + 0.1;
    let value_x = name_width + 8.0;

    let mut strips = Vec::new();
    for property in properties {
        let mut names = layout.text(name(property), line_height, name_width);
        let value = Span::new(&property.value, Face::Regular, size, TEXT);
        let mut values = layout.text(vec![value], line_height, width - value_x);
        flow::shift(&mut values, value_x);
        if names.len() < values.len() {
            names.resize_with(values.len(), || Strip::space(line_height));
        }
        for (row, value) in names.iter_mut().zip(values) {
            row.draws.extend(value.draws);
        }
        strips.extend(names);
    }
    strips
}
