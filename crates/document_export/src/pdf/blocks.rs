use anyhow::Result;
use printpdf::RawImage;
use pulldown_cmark::{Alignment, BlockQuoteKind};
use std::{collections::HashMap, rc::Rc};

use super::{
    ACCENT, INK, LINE, MUTED, SURFACE, TEXT, WHITE,
    draw::{Draw, Rgb, Shape},
    draw_line,
    flow::{self, Frame, Strip},
    fonts::{Face, Fonts},
    text::{Line, Span, break_lines, content_widths},
};
use crate::{
    EmbeddedBoard, EmbeddedCard,
    content::{Block, Inline, ListItem, Table, alert_title, embedded_board_note},
    resources::{ExportDiagram, ExportResources, SVG_MIME_TYPE, is_remote},
    svg,
};

const LINE_HEIGHT: f32 = 1.5;
const CHIP: Rgb = Rgb(0xeef0f4);
const QUOTE_BAR: Rgb = Rgb(0xc5ccd8);
const QUOTE_BAR_WIDTH: f32 = 2.25;
const CHECKBOX_BORDER: Rgb = Rgb(0x98a2b3);
const RADIUS: f32 = 5.0;
/// Images keep their size at 96 pixels per inch unless they exceed the text width.
const POINTS_PER_PIXEL: f32 = 0.75;
const MAX_IMAGE_HEIGHT: f32 = 420.0;

pub(super) struct PdfImage {
    pub pixels: RawImage,
    /// Size in pixels at 96 per inch, which drawings exceed to print sharply.
    width: f32,
    height: f32,
}

enum CellPart<'a> {
    Text(&'a [Inline]),
    Image(usize),
}

pub(super) enum Marker {
    Bullet { depth: usize },
    Number(u64),
    Checkbox(bool),
}

/// Turns document blocks into strips. `size` is the body text size.
pub(super) struct BlockLayout<'a> {
    pub fonts: Fonts,
    pub images: Vec<PdfImage>,
    pub size: f32,
    pub resources: &'a ExportResources,
    /// Card titles are small, so headings below them are too.
    pub in_card: bool,
    diagram_height: f32,
    loaded: HashMap<String, Option<usize>>,
    list_depth: usize,
}

impl<'a> BlockLayout<'a> {
    pub fn new(resources: &'a ExportResources, diagram_height: f32) -> Result<Self> {
        Ok(Self {
            fonts: Fonts::new()?,
            images: Vec::new(),
            size: 10.5,
            resources,
            in_card: false,
            diagram_height,
            loaded: HashMap::new(),
            list_depth: 0,
        })
    }

    pub fn blocks(&mut self, blocks: &[Block], width: f32) -> Vec<Strip> {
        let mut strips: Vec<Strip> = Vec::new();
        let mut previous = None;
        for block in blocks {
            if let Some(previous) = previous {
                let gap = Strip::gap(self.gap_between(previous, block));
                strips.push(match previous {
                    Block::Heading { .. } => gap.kept(),
                    _ => gap,
                });
            }
            strips.extend(self.block(block, width));
            previous = Some(block);
        }
        strips
    }

    fn gap_between(&self, previous: &Block, next: &Block) -> f32 {
        let scale = match (previous, next) {
            (_, Block::Heading { level: 1 | 2, .. }) => 1.7,
            (_, Block::Heading { .. }) => 1.4,
            (Block::Heading { .. }, _) => 0.6,
            (_, Block::List { .. }) if self.list_depth > 0 => 0.3,
            (Block::Rule, _) | (_, Block::Rule) => 1.4,
            (Block::Footnote { .. }, Block::Footnote { .. }) => 0.3,
            _ => 0.85,
        };
        self.size * scale
    }

    fn block(&mut self, block: &Block, width: f32) -> Vec<Strip> {
        match block {
            Block::Heading { level, content } => self.heading(*level, content, width),
            Block::Paragraph(content) => self.paragraph(content, width),
            Block::Code {
                text,
                diagram_scale,
            } => diagram_scale
                .and_then(|scale| self.diagram(text, scale, width))
                .unwrap_or_else(|| self.code(text, width)),
            Block::Quote { kind, blocks } => self.quote(*kind, blocks, width),
            Block::List { start, items } => self.list(*start, items, width),
            Block::Table(table) => self.table(table, width),
            Block::Rule => vec![rule(width)],
            Block::Footnote { number, blocks } => self.footnote(*number, blocks, width),
            Block::Board(reference) => {
                let board = self.resources.board(reference);
                board.map_or_else(Vec::new, |board| self.embedded_board(board, width))
            }
        }
    }

    /// Lays out wrapped text with a fixed line height.
    pub fn text(&mut self, spans: Vec<Span>, line_height: f32, width: f32) -> Vec<Strip> {
        break_lines(&mut self.fonts, spans, width)
            .iter()
            .map(|line| {
                let x = if line.right_to_left {
                    width - line.width
                } else {
                    0.0
                };
                line_strip(line, x, line_height, self.size)
            })
            .collect()
    }

    pub fn plain_text(&mut self, text: &str, width: f32) -> Vec<Strip> {
        let size = self.size * 0.9;
        let mut strips = Vec::new();
        for line in text.lines() {
            let span = Span::new(line, Face::Mono, size, TEXT);
            strips.extend(self.text(vec![span], size * LINE_HEIGHT, width));
        }
        strips
    }

    fn heading(&mut self, level: u8, content: &[Inline], width: f32) -> Vec<Strip> {
        let (scale, color) = match level {
            _ if self.in_card => (1.04, INK),
            1 => (1.8, INK),
            2 => (1.42, INK),
            3 => (1.18, INK),
            4 => (1.0, INK),
            _ => (0.92, MUTED),
        };
        let size = self.size * scale;
        let spans = self.spans(content, size, color, true);
        let mut strips = self.text(spans, size * 1.3, width);
        for strip in &mut strips {
            strip.keep_with_next = true;
        }
        strips
    }

    fn paragraph(&mut self, content: &[Inline], width: f32) -> Vec<Strip> {
        let mut strips = Vec::new();
        for part in content.split_inclusive(|inline| matches!(inline, Inline::Image { .. })) {
            let (text, image) = match part.split_last() {
                Some((Inline::Image { source, alt }, text)) => (text, Some((source, alt))),
                _ => (part, None),
            };
            if !is_blank(text) {
                if !strips.is_empty() {
                    strips.push(Strip::gap(self.size * 0.5));
                }
                let spans = self.spans(text, self.size, TEXT, false);
                let mut lines = self.text(spans, self.size * LINE_HEIGHT, width);
                flow::avoid_orphans(&mut lines);
                strips.extend(lines);
            }
            if let Some((source, alt)) = image {
                if !strips.is_empty() {
                    strips.push(Strip::gap(self.size * 0.5));
                }
                strips.extend(self.image(source, alt, width));
            }
        }
        strips
    }

    fn spans(&self, content: &[Inline], size: f32, color: Rgb, bold: bool) -> Vec<Span> {
        content
            .iter()
            .map(|inline| match inline {
                Inline::Text { text, style } => {
                    let face = match (style.code, bold || style.bold, style.italic) {
                        (true, _, _) => Face::Mono,
                        (_, true, true) => Face::BoldItalic,
                        (_, true, false) => Face::Bold,
                        (_, false, true) => Face::Italic,
                        (_, false, false) => Face::Regular,
                    };
                    let link = style.link.clone().filter(|url| is_web_link(url));
                    let color = match (&link, style.strikethrough) {
                        (Some(_), _) => ACCENT,
                        (None, _) if style.reference => ACCENT,
                        (None, true) => MUTED,
                        (None, false) if style.bold || style.code => INK,
                        (None, false) => color,
                    };
                    let (size, rise) = match (style.superscript, style.code) {
                        (true, _) => (size * 0.68, size * 0.34),
                        (_, true) => (size * 0.88, 0.0),
                        _ => (size, 0.0),
                    };
                    Span {
                        strikethrough: style.strikethrough,
                        chip: style.code,
                        link,
                        rise,
                        ..Span::new(text, face, size, color)
                    }
                }
                Inline::LineBreak => Span::new("\n", Face::Regular, size, color),
                Inline::Image { alt, .. } => Span::new(alt, Face::Italic, size, MUTED),
            })
            .collect()
    }

    fn image(&mut self, source: &str, alt: &str, width: f32) -> Vec<Strip> {
        let Some(index) = self.load_image(source) else {
            let label = if is_remote(source) {
                "Image"
            } else {
                "Image unavailable"
            };
            let separator = if alt.is_empty() { "" } else { ": " };
            let mut span = Span::new(
                format!("{label}{separator}{alt}"),
                Face::Italic,
                self.size * 0.92,
                MUTED,
            );
            if is_web_link(source) {
                span.link = Some(Rc::from(source));
                span.color = ACCENT;
            }
            return self.text(vec![span], self.size * LINE_HEIGHT, width);
        };
        let (width, height) = self.image_size(index, width);
        vec![image_strip(index, 0.0, width, height)]
    }

    fn image_size(&self, index: usize, available_width: f32) -> (f32, f32) {
        let image = &self.images[index];
        let width = image.width * POINTS_PER_PIXEL;
        let height = image.height * POINTS_PER_PIXEL;
        let scale = (available_width / width)
            .min(MAX_IMAGE_HEIGHT / height)
            .min(1.0);
        (width * scale, height * scale)
    }

    /// `None` when the diagram could not be drawn.
    fn diagram(&mut self, source: &str, scale: f32, width: f32) -> Option<Vec<Strip>> {
        let resources = self.resources;
        let diagram = resources.diagram(source)?;
        let index = self.load_diagram(source, diagram)?;
        let natural_width = diagram.width * POINTS_PER_PIXEL;
        let natural_height = diagram.height * POINTS_PER_PIXEL;
        let scale = (width / natural_width)
            .min(self.diagram_height / natural_height)
            .min(scale);
        let drawn_width = natural_width * scale;
        let x = (width - drawn_width) / 2.0;
        Some(vec![image_strip(
            index,
            x,
            drawn_width,
            natural_height * scale,
        )])
    }

    fn load_diagram(&mut self, source: &str, diagram: &ExportDiagram) -> Option<usize> {
        // Image destinations are single-line, unlike the fences this key imitates.
        let key = format!("mermaid\n{source}");
        if let Some(index) = self.loaded.get(&key) {
            return *index;
        }
        let image = self.draw_svg(diagram.svg.as_bytes());
        self.store(key, image)
    }

    fn load_image(&mut self, source: &str) -> Option<usize> {
        if let Some(index) = self.loaded.get(source) {
            return *index;
        }
        let image = self.resources.image(source).and_then(|image| {
            if image.mime_type == SVG_MIME_TYPE {
                return self.draw_svg(&image.bytes);
            }
            let pixels = RawImage::decode_from_bytes(&image.bytes, &mut Vec::new()).ok()?;
            (pixels.width > 0 && pixels.height > 0).then_some(PdfImage {
                width: pixels.width as f32,
                height: pixels.height as f32,
                pixels,
            })
        });
        self.store(source.to_string(), image)
    }

    fn draw_svg(&mut self, svg: &[u8]) -> Option<PdfImage> {
        let (width, height) = svg::size(svg)?;
        let pixels = svg::rasterize(svg, self.fonts.database())?;
        Some(PdfImage {
            pixels,
            width,
            height,
        })
    }

    fn store(&mut self, key: String, image: Option<PdfImage>) -> Option<usize> {
        let index = image.map(|image| {
            self.images.push(image);
            self.images.len() - 1
        });
        self.loaded.insert(key, index);
        index
    }

    fn code(&mut self, text: &str, width: f32) -> Vec<Strip> {
        let size = self.size * 0.84;
        let padding = self.size * 0.85;
        let mut lines = Vec::new();
        for line in text.trim_end_matches('\n').split('\n') {
            let span = Span::new(line.trim_end_matches('\r'), Face::Mono, size, INK);
            lines.extend(self.text(vec![span], size * 1.55, width - 2.0 * padding));
        }
        flow::shift(&mut lines, padding);
        self.boxed(lines, width, padding * 0.8, SURFACE)
    }

    fn embedded_board(&mut self, board: &EmbeddedBoard, width: f32) -> Vec<Strip> {
        let size = self.size;
        let padding = size * 0.95;
        let inner = width - 2.0 * padding;
        let title = Span::new(&board.title, Face::Bold, size, INK);
        let title = self.text(vec![title], size * LINE_HEIGHT, inner);
        let mut strips = title.into_iter().map(Strip::kept).collect::<Vec<_>>();
        let lists = board.lists.iter().filter(|list| !list.cards.is_empty());
        for (index, list) in lists.enumerate() {
            let gap = Strip::gap(size * 0.75);
            strips.push(if index == 0 { gap.kept() } else { gap });
            strips.extend(self.embedded_list_title(&list.title, inner));
            let continued = self.embedded_list_title(&format!("{} (continued)", list.title), inner);
            for (index, card) in list.cards.iter().enumerate() {
                if index > 0 {
                    strips.push(Strip::gap(size * 0.4));
                }
                let mut card = self.embedded_card(card, inner);
                if index > 0 {
                    card[0].repeat = continued.clone();
                }
                strips.extend(card);
            }
        }
        if let Some(note) = embedded_board_note(board) {
            let note = Span::new(note, Face::Regular, size * 0.85, MUTED);
            if let Some(last) = strips.last_mut() {
                last.keep_with_next = true;
            }
            strips.push(Strip::gap(size * 0.5).kept());
            strips.extend(self.text(vec![note], size * 1.3, inner));
        }
        flow::shift(&mut strips, padding);
        self.boxed(strips, width, padding * 0.8, SURFACE)
    }

    fn embedded_list_title(&mut self, title: &str, width: f32) -> Vec<Strip> {
        let size = self.size * 0.82;
        let title = Span::new(title, Face::Bold, size, MUTED);
        let mut strips = self.text(vec![title], size * LINE_HEIGHT, width);
        strips.push(Strip::space(size * 0.35));
        strips.into_iter().map(Strip::kept).collect()
    }

    fn embedded_card(&mut self, card: &EmbeddedCard, width: f32) -> Vec<Strip> {
        let size = self.size * 0.92;
        let padding = size * 0.75;
        let title = Span::new(&card.title, Face::Regular, size, TEXT);
        let mut strips = vec![Strip::space(padding * 0.6)];
        strips.extend(self.text(vec![title], size * 1.45, width - 2.0 * padding));
        if !card.details.is_empty() {
            let size = size * 0.88;
            let details = Span::new(card.details.join(" · "), Face::Regular, size, MUTED);
            strips.extend(self.text(vec![details], size * 1.45, width - 2.0 * padding));
        }
        strips.push(Strip::space(padding * 0.6));
        flow::keep_together(&mut strips);
        flow::shift(&mut strips, padding);
        Frame {
            width,
            fill: WHITE,
            border: Some(LINE),
            radius: RADIUS * 0.8,
            page_padding: (padding * 0.6, padding * 0.6),
        }
        .enclose(&mut strips);
        strips
    }

    /// Pads `strips` and draws a bordered box around them.
    fn boxed(&self, content: Vec<Strip>, width: f32, padding: f32, fill: Rgb) -> Vec<Strip> {
        let mut strips = vec![Strip::space(padding)];
        strips.extend(content);
        strips.push(Strip::space(padding));
        let count = strips.len();
        for index in [0, 1, count - 3, count - 2] {
            strips[index].keep_with_next = true;
        }
        Frame {
            width,
            fill,
            border: Some(LINE),
            radius: RADIUS,
            page_padding: (padding, 5.0),
        }
        .enclose(&mut strips);
        strips
    }

    fn quote(&mut self, kind: Option<BlockQuoteKind>, blocks: &[Block], width: f32) -> Vec<Strip> {
        let indent = self.size * 1.3;
        let Some(kind) = kind else {
            let mut strips = self.blocks(blocks, width - indent);
            flow::shift(&mut strips, indent);
            Frame::bar(QUOTE_BAR_WIDTH, QUOTE_BAR).enclose(&mut strips);
            return strips;
        };

        let color = match kind {
            BlockQuoteKind::Note => ACCENT,
            BlockQuoteKind::Tip => Rgb(0x1a7f4b),
            BlockQuoteKind::Important => Rgb(0x7a4fd0),
            BlockQuoteKind::Warning => Rgb(0xa86400),
            BlockQuoteKind::Caution => Rgb(0xc2362e),
        };
        let title = Span::new(alert_title(kind), Face::Bold, self.size * 0.92, color);
        let padding = self.size * 0.7;
        let mut strips = vec![Strip::space(padding).kept()];
        strips.extend(self.text(vec![title], self.size * LINE_HEIGHT, width));
        strips.push(Strip::gap(self.size * 0.2));
        flow::keep_together(&mut strips);
        if let Some(gap) = strips.last_mut() {
            gap.keep_with_next = true;
        }
        strips.extend(self.blocks(blocks, width - 2.0 * indent));
        if let Some(last) = strips.last_mut() {
            last.keep_with_next = true;
        }
        strips.push(Strip::space(padding));
        flow::shift(&mut strips, indent);
        Frame {
            page_padding: (padding, padding),
            ..Frame::bar(QUOTE_BAR_WIDTH, color)
        }
        .enclose(&mut strips);
        Frame::bar(width, SURFACE).enclose(&mut strips);
        strips
    }

    fn list(&mut self, start: Option<u64>, items: &[ListItem], width: f32) -> Vec<Strip> {
        let last_number = start.map(|start| start + items.len() as u64);
        let digits = last_number.map_or(1, |number| number.to_string().len());
        let indent = self.size * (1.5 + 0.55 * (digits - 1) as f32);
        let mut strips = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                strips.push(Strip::gap(self.size * 0.3));
            }
            let marker = match (item.checked, start) {
                (Some(checked), _) => Marker::Checkbox(checked),
                (None, Some(start)) => Marker::Number(start + index as u64),
                (None, None) => Marker::Bullet {
                    depth: self.list_depth,
                },
            };
            self.list_depth += 1;
            let mut content = self.blocks(&item.blocks, width - indent);
            self.list_depth -= 1;
            if content.is_empty() {
                content.push(Strip::space(self.size * LINE_HEIGHT));
            }
            flow::shift(&mut content, indent);
            self.mark(&mut content[0], &marker, indent);
            strips.extend(content);
        }
        strips
    }

    /// Draws a list marker in the `indent` left of the strip's text.
    pub fn mark(&mut self, strip: &mut Strip, marker: &Marker, indent: f32) {
        let size = self.size;
        let baseline = strip
            .baseline
            .unwrap_or_else(|| baseline(size * LINE_HEIGHT, size));
        // Halfway up the lowercase letters.
        let middle = baseline - size * 0.27;
        match marker {
            Marker::Number(number) => {
                let span = Span::new(format!("{number}."), Face::Regular, size, MUTED);
                for line in break_lines(&mut self.fonts, vec![span], f32::MAX) {
                    let x = indent - size * 0.5 - line.width;
                    draw_line(&line, x, baseline, &mut strip.draws);
                }
            }
            Marker::Bullet { depth } => {
                let diameter = size * 0.36;
                let x = indent - size * 0.5 - diameter - size * 0.1;
                let mut circle = |inset: f32, color| {
                    let diameter = diameter - 2.0 * inset;
                    strip.draws.push(Draw {
                        x: x + inset,
                        y: middle - diameter / 2.0,
                        shape: Shape::Fill {
                            width: diameter,
                            height: diameter,
                            corners: [diameter / 2.0; 4],
                            color,
                        },
                    });
                };
                circle(0.0, MUTED);
                if depth % 2 == 1 {
                    circle(size * 0.075, WHITE);
                }
            }
            Marker::Checkbox(checked) => {
                let side = size * 0.98;
                let x = indent - size * 0.42 - side;
                let y = baseline - size * 0.35 - side / 2.0;
                strip.draws.extend(checkbox(x, y, side, *checked));
            }
        }
    }

    fn footnote(&mut self, number: usize, blocks: &[Block], width: f32) -> Vec<Strip> {
        let body_size = self.size;
        self.size *= 0.86;
        let indent = self.size * 1.6;
        let mut strips = self.blocks(blocks, width - indent);
        flow::shift(&mut strips, indent);
        if let Some(first) = strips.first_mut() {
            self.mark(first, &Marker::Number(number as u64), indent);
        }
        self.size = body_size;
        strips
    }

    fn table(&mut self, table: &Table, width: f32) -> Vec<Strip> {
        let columns = table.rows.iter().map(Vec::len).max().unwrap_or(0);
        if columns == 0 {
            return Vec::new();
        }
        // Wide tables shrink before their words have to break.
        let mut size = self.size * 0.93;
        let smallest = self.size * 0.68;
        let (padding, minimums, maximums) = loop {
            let padding = size * 0.75;
            let (minimums, maximums) = self.column_widths(table, columns, size, padding);
            if minimums.iter().sum::<f32>() <= width || size <= smallest {
                break (padding, minimums, maximums);
            }
            size = (size * 0.94).max(smallest);
        };
        let widths = distribute_width(&minimums, &maximums, width);

        let frame = Frame {
            width,
            fill: WHITE,
            border: Some(LINE),
            radius: RADIUS,
            page_padding: (0.0, 0.0),
        };
        let mut strips = Vec::new();
        let mut header = Vec::new();
        for (index, row) in table.rows.iter().enumerate() {
            let is_header = index == 0;
            let mut row = self.table_row(row, &table.alignments, &widths, size, padding, is_header);
            if !is_header && index + 1 < table.rows.len() {
                add_row_separator(&mut row, width);
            }
            if is_header {
                let header_frame = Frame {
                    fill: SURFACE,
                    ..frame
                };
                if table.rows.len() > 1 {
                    header_frame.enclose_top(&mut row);
                } else {
                    header_frame.enclose(&mut row);
                }
                header = row.clone();
                if let Some(last) = row.last_mut() {
                    last.keep_with_next = table.rows.len() > 1;
                }
            } else {
                for strip in &mut row {
                    strip.repeat = header.clone();
                }
            }
            strips.extend(row);
        }
        frame.enclose(&mut strips);
        strips
    }

    fn column_widths(
        &mut self,
        table: &Table,
        columns: usize,
        size: f32,
        padding: f32,
    ) -> (Vec<f32>, Vec<f32>) {
        let mut minimums = vec![2.0 * padding; columns];
        let mut maximums = minimums.clone();
        for (row_index, row) in table.rows.iter().enumerate() {
            for (column, cell) in row.iter().enumerate() {
                let (mut min, mut max) = (0.0_f32, 0.0_f32);
                for part in self.cell_parts(cell) {
                    let (part_min, part_max) = match part {
                        CellPart::Image(index) => {
                            let width = self.images[index].width * POINTS_PER_PIXEL;
                            (width.min(size * 6.0), width)
                        }
                        CellPart::Text(text) => {
                            let spans = self.spans(text, size, TEXT, row_index == 0);
                            content_widths(&mut self.fonts, spans)
                        }
                    };
                    min = min.max(part_min);
                    max = max.max(part_max);
                }
                minimums[column] = minimums[column].max(min + 2.0 * padding);
                maximums[column] = maximums[column].max(max + 2.0 * padding);
            }
        }
        (minimums, maximums)
    }

    /// Splits a cell at the images it can show. Other images stay in the text as their names.
    fn cell_parts<'c>(&mut self, cell: &'c [Inline]) -> Vec<CellPart<'c>> {
        let mut parts = Vec::new();
        let mut start = 0;
        for (index, inline) in cell.iter().enumerate() {
            let Inline::Image { source, .. } = inline else {
                continue;
            };
            let Some(image) = self.load_image(source) else {
                continue;
            };
            parts.push(CellPart::Text(&cell[start..index]));
            parts.push(CellPart::Image(image));
            start = index + 1;
        }
        parts.push(CellPart::Text(&cell[start..]));
        if parts.len() > 1 {
            parts.retain(|part| !matches!(part, CellPart::Text(text) if is_blank(text)));
        }
        parts
    }

    /// One strip per text line, or a single strip for a cell with images.
    fn table_cell(
        &mut self,
        cell: &[Inline],
        alignment: Alignment,
        width: f32,
        size: f32,
        is_header: bool,
    ) -> Vec<Strip> {
        let color = if is_header { INK } else { TEXT };
        let offset = |free: f32, right_to_left: bool| match alignment {
            Alignment::Right => free,
            Alignment::Center => free / 2.0,
            Alignment::None if right_to_left => free,
            _ => 0.0,
        };
        let mut has_image = false;
        let mut strips = Vec::new();
        for part in self.cell_parts(cell) {
            match part {
                CellPart::Image(index) => {
                    has_image = true;
                    let (image_width, height) = self.image_size(index, width);
                    let x = offset(width - image_width, false);
                    strips.push(image_strip(index, x, image_width, height));
                }
                CellPart::Text(text) => {
                    let spans = self.spans(text, size, color, is_header);
                    // Rounding in the measured width must not wrap a cell that fits exactly.
                    for line in break_lines(&mut self.fonts, spans, width + 0.1) {
                        let x = offset(width - line.width, line.right_to_left);
                        strips.push(line_strip(&line, x, size * 1.42, size));
                    }
                }
            }
        }
        if has_image {
            strips = vec![flow::stack(strips)];
        }
        strips
    }

    /// One strip per text line, so rows taller than a page can still continue.
    fn table_row(
        &mut self,
        row: &[Vec<Inline>],
        alignments: &[Alignment],
        widths: &[f32],
        size: f32,
        padding: f32,
        is_header: bool,
    ) -> Vec<Strip> {
        let mut lines = vec![Strip::space(size * 1.42)];
        let mut x = 0.0;
        for (column, width) in widths.iter().enumerate() {
            let cell = row.get(column).map(Vec::as_slice).unwrap_or_default();
            let alignment = alignments.get(column).copied().unwrap_or(Alignment::None);
            let cell = self.table_cell(cell, alignment, width - 2.0 * padding, size, is_header);
            for (index, mut strip) in cell.into_iter().enumerate() {
                strip.shift(x + padding);
                if index == lines.len() {
                    lines.push(Strip::default());
                }
                let line = &mut lines[index];
                line.height = line.height.max(strip.height);
                line.draws.extend(strip.draws);
            }
            x += width;
        }
        let mut strips = vec![Strip::space(size * 0.5)];
        strips.extend(lines);
        strips.push(Strip::space(size * 0.5));
        flow::keep_together(&mut strips);
        strips
    }
}

fn add_row_separator(row: &mut [Strip], width: f32) {
    if let Some(last) = row.last_mut() {
        let y = last.height - Frame::BORDER;
        last.draws.push(Draw {
            x: 0.0,
            y,
            shape: Shape::Fill {
                width,
                height: Frame::BORDER,
                corners: [0.0; 4],
                color: LINE,
            },
        });
    }
}

/// Splits `width` between columns so that columns with more text get more room, but
/// not in full proportion, which would squeeze the others.
fn distribute_width(minimums: &[f32], maximums: &[f32], width: f32) -> Vec<f32> {
    let maximum = maximums.iter().sum::<f32>();
    if maximum <= width {
        let scale = width / maximum;
        return maximums.iter().map(|column| column * scale).collect();
    }
    if minimums.iter().sum::<f32>() > width {
        // Not even the longest words fit, so the widest columns break theirs.
        return share_width(minimums, &vec![0.0; minimums.len()], width);
    }
    share_width(maximums, minimums, width)
}

/// Shares `total` by the square root of the wanted `widths`, never giving a column more
/// than it wants or less than its floor.
fn share_width(widths: &[f32], floors: &[f32], total: f32) -> Vec<f32> {
    let shares = |factor: f32| {
        widths
            .iter()
            .zip(floors)
            .map(move |(width, floor)| (width.sqrt() * factor).min(*width).max(*floor))
    };
    let (mut low, mut high) = (0.0, total);
    for _ in 0..32 {
        let middle = (low + high) / 2.0;
        if shares(middle).sum::<f32>() > total {
            high = middle;
        } else {
            low = middle;
        }
    }
    shares(low).collect()
}

fn image_strip(index: usize, x: f32, width: f32, height: f32) -> Strip {
    Strip {
        draws: vec![Draw {
            x,
            y: 0.0,
            shape: Shape::Image {
                index,
                width,
                height,
            },
        }],
        ..Strip::space(height)
    }
}

pub(super) fn rule(width: f32) -> Strip {
    Strip {
        draws: vec![Draw {
            x: 0.0,
            y: 0.0,
            shape: Shape::Fill {
                width,
                height: Frame::BORDER,
                corners: [0.0; 4],
                color: LINE,
            },
        }],
        ..Strip::space(Frame::BORDER)
    }
}

fn checkbox(x: f32, y: f32, side: f32, checked: bool) -> Vec<Draw> {
    let square = |inset: f32, color| Draw {
        x: x + inset,
        y: y + inset,
        shape: Shape::Fill {
            width: side - 2.0 * inset,
            height: side - 2.0 * inset,
            corners: [side * 0.22 - inset / 2.0; 4],
            color,
        },
    };
    if !checked {
        return vec![square(0.0, CHECKBOX_BORDER), square(side * 0.09, WHITE)];
    }
    vec![
        square(0.0, ACCENT),
        Draw {
            x,
            y,
            shape: Shape::Stroke {
                points: vec![
                    (side * 0.26, side * 0.52),
                    (side * 0.43, side * 0.69),
                    (side * 0.74, side * 0.33),
                ],
                thickness: side * 0.12,
                color: WHITE,
            },
        },
    ]
}

fn baseline(line_height: f32, size: f32) -> f32 {
    line_height / 2.0 + size * 0.35
}

fn line_strip(line: &Line, x: f32, line_height: f32, size: f32) -> Strip {
    let size = line
        .runs
        .iter()
        .filter(|run| run.span.rise == 0.0)
        .map(|run| run.span.size)
        .reduce(f32::max)
        .unwrap_or(size);
    let baseline = baseline(line_height, size);
    let mut draws = Vec::new();
    for run in &line.runs {
        let x = x + run.x;
        let size = run.span.size;
        if run.span.chip {
            draws.push(Draw {
                x: x - run.padding.0,
                y: baseline - size * 0.96,
                shape: Shape::Fill {
                    width: run.width + run.padding.0 + run.padding.1,
                    height: size * 1.3,
                    corners: [size * 0.25; 4],
                    color: CHIP,
                },
            });
        }
        let mut underline = |y: f32, color| {
            draws.push(Draw {
                x,
                y: baseline + y,
                shape: Shape::Fill {
                    width: run.width,
                    height: size * 0.055,
                    corners: [0.0; 4],
                    color,
                },
            });
        };
        if run.span.strikethrough {
            underline(-size * 0.28, run.span.color);
        }
        if let Some(url) = &run.span.link {
            underline(size * 0.14, run.span.color);
            draws.push(Draw {
                x,
                y: baseline - size,
                shape: Shape::Link {
                    width: run.width,
                    height: size * 1.3,
                    url: url.clone(),
                },
            });
        }
    }
    draw_line(line, x, baseline, &mut draws);
    Strip {
        draws,
        baseline: Some(baseline),
        ..Strip::space(line_height)
    }
}

fn is_blank(content: &[Inline]) -> bool {
    content.iter().all(|inline| match inline {
        Inline::Text { text, .. } => text.trim().is_empty(),
        Inline::LineBreak => true,
        Inline::Image { .. } => false,
    })
}

fn is_web_link(url: &str) -> bool {
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|scheme| url.starts_with(scheme))
}
