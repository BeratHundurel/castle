//! Draws documents straight to PDF pages.
//!
//! `printpdf` can also lay out HTML, but that engine misplaces table headers and
//! backgrounds, repeats list text, and ignores font weights and checkboxes.

mod blocks;
mod board;
mod draw;
mod flow;
mod fonts;
mod text;

use anyhow::Result;
use printpdf::{ImageOptimizationOptions, Mm, Op, PdfDocument, PdfPage, PdfSaveOptions, Pt};
use std::collections::HashMap;

use crate::{
    ExportDocument, NoteFormat,
    content::{parse_blocks, shows_title},
    resources::ExportResources,
};
use blocks::BlockLayout;
use draw::{Draw, Painter, Rgb, Shape};
use flow::{Pages, Strip};
use fonts::Face;
use text::{Line, Span};

const INK: Rgb = Rgb(0x1b1f27);
const TEXT: Rgb = Rgb(0x2c323d);
const MUTED: Rgb = Rgb(0x667085);
const LINE: Rgb = Rgb(0xdfe3ea);
const SURFACE: Rgb = Rgb(0xf6f7f9);
const ACCENT: Rgb = Rgb(0x2f5fd0);
const WHITE: Rgb = Rgb(0xffffff);

const POINTS_PER_MM: f32 = 72.0 / 25.4;
const FOOTER_SIZE: f32 = 8.0;

/// Page geometry in points.
struct Sheet {
    width: f32,
    height: f32,
    side: f32,
    top: f32,
    bottom: f32,
}

impl Sheet {
    const NOTE: Self = Self {
        width: 210.0 * POINTS_PER_MM,
        height: 297.0 * POINTS_PER_MM,
        side: 20.0 * POINTS_PER_MM,
        top: 20.0 * POINTS_PER_MM,
        bottom: 20.0 * POINTS_PER_MM,
    };
    const BOARD: Self = Self {
        width: 297.0 * POINTS_PER_MM,
        height: 210.0 * POINTS_PER_MM,
        side: 12.0 * POINTS_PER_MM,
        top: 12.0 * POINTS_PER_MM,
        bottom: 15.0 * POINTS_PER_MM,
    };

    fn for_document(document: &ExportDocument) -> Self {
        match document {
            ExportDocument::Note(_) => Self::NOTE,
            ExportDocument::Board(_) => Self::BOARD,
        }
    }

    /// Leaves room for the heading or card around a diagram.
    fn diagram_height(&self) -> f32 {
        (self.height - self.top - self.bottom) * 0.75
    }

    fn content_width(&self) -> f32 {
        self.width - 2.0 * self.side
    }
}

pub(crate) fn render_pdf(
    document: &ExportDocument,
    resources: &ExportResources,
) -> Result<Vec<u8>> {
    let sheet = Sheet::for_document(document);
    let mut layout = BlockLayout::new(resources, sheet.diagram_height())?;
    let mut pages = lay_out(document, &sheet, &mut layout);
    add_footers(&mut pages, document.title(), &sheet, &mut layout);

    let mut pdf = PdfDocument::new(document.title());
    let images = layout
        .images
        .iter()
        .map(|image| (pdf.add_image(&image.pixels), image.pixels.width))
        .collect::<Vec<_>>();
    let mut painter = Painter {
        document: &mut pdf,
        fonts: &layout.fonts,
        images: &images,
        page_height: sheet.height,
        font_ids: HashMap::new(),
    };
    let pages = pages
        .pages
        .iter()
        .map(|draws| {
            let mut ops: Vec<Op> = Vec::new();
            for draw in draws {
                painter.paint(draw, &mut ops);
            }
            PdfPage::new(Mm::from(Pt(sheet.width)), Mm::from(Pt(sheet.height)), ops)
        })
        .collect();
    pdf.with_pages(pages);
    Ok(pdf.save(
        &PdfSaveOptions {
            image_optimization: Some(ImageOptimizationOptions {
                quality: Some(0.92),
                // The default shrinks every image to two megabytes of pixels, which blurs text.
                max_image_size: None,
                ..ImageOptimizationOptions::default()
            }),
            ..PdfSaveOptions::default()
        },
        &mut Vec::new(),
    ))
}

fn lay_out(document: &ExportDocument, sheet: &Sheet, layout: &mut BlockLayout) -> Pages {
    let width = sheet.content_width();
    let mut pages = Pages::new(sheet.top, sheet.height - sheet.bottom);
    let mut position = pages.start();
    match document {
        ExportDocument::Note(note) => {
            if shows_title(document, layout.resources) {
                let title = title(layout, &note.title, None, 24.0, width);
                position = pages.place(&title, sheet.side, position);
            }
            let body = match note.format {
                NoteFormat::Markdown => {
                    let blocks = parse_blocks(&note.body, layout.resources);
                    layout.blocks(&blocks, width)
                }
                NoteFormat::PlainText => layout.plain_text(&note.body, width),
            };
            pages.place(&body, sheet.side, position);
        }
        ExportDocument::Board(board) => {
            let title = title(layout, &board.title, Some(&board.view_name), 20.0, width);
            position = pages.place(&title, sheet.side, position);
            board::place(board, layout, &mut pages, sheet.side, width, position);
        }
    }
    pages
}

fn title(
    layout: &mut BlockLayout,
    title: &str,
    subtitle: Option<&str>,
    size: f32,
    width: f32,
) -> Vec<Strip> {
    let title = Span::new(title, Face::Bold, size, INK);
    let mut strips = layout.text(vec![title], size * 1.25, width);
    if let Some(subtitle) = subtitle {
        let subtitle = Span::new(subtitle, Face::Regular, 10.0, MUTED);
        strips.push(Strip::space(2.0));
        strips.extend(layout.text(vec![subtitle], 15.0, width));
    }
    strips.push(Strip::space(10.0));
    strips.push(blocks::rule(width));
    strips.push(Strip::space(16.0));
    flow::keep_together(&mut strips);
    strips
}

fn add_footers(pages: &mut Pages, title: &str, sheet: &Sheet, layout: &mut BlockLayout) {
    let count = pages.pages.len();
    let baseline = sheet.height - sheet.bottom / 2.0;
    let width = sheet.content_width();
    for (index, draws) in pages.pages.iter_mut().enumerate() {
        let number = format!("{} / {count}", index + 1);
        let number = footer_line(layout, &number, width);
        draw_line(
            &number,
            sheet.width - sheet.side - number.width,
            baseline,
            draws,
        );
        if index > 0 {
            let title = footer_line(layout, title, width - number.width - 24.0);
            draw_line(&title, sheet.side, baseline, draws);
        }
    }
}

/// The first line of `text`, which cuts long titles at a word boundary.
fn footer_line(layout: &mut BlockLayout, text: &str, width: f32) -> Line {
    let span = Span::new(text, Face::Regular, FOOTER_SIZE, MUTED);
    text::break_lines(&mut layout.fonts, vec![span], width)
        .into_iter()
        .next()
        .unwrap_or_default()
}

fn draw_line(line: &Line, x: f32, baseline: f32, draws: &mut Vec<Draw>) {
    draws.extend(line.runs.iter().map(|run| Draw {
        x: x + run.x,
        y: 0.0,
        shape: Shape::Text {
            run: run.clone(),
            baseline: baseline - run.span.rise,
        },
    }));
}

/// Reads back where the layout put things, for tests.
#[cfg(test)]
pub(crate) mod layout_probe {
    use super::*;

    pub(crate) struct PageProbe {
        pub width: f32,
        pub height: f32,
        pub texts: Vec<TextProbe>,
        pub strokes: usize,
        pub images: usize,
        /// Top and bottom of filled shapes.
        pub fills: Vec<(f32, f32)>,
    }

    pub(crate) struct TextProbe {
        pub text: String,
        pub x: f32,
        pub right: f32,
        pub baseline: f32,
        pub font: usize,
    }

    impl PageProbe {
        pub fn joined(&self) -> String {
            let texts = self.texts.iter().map(|text| text.text.as_str());
            texts.collect::<Vec<_>>().join(" ")
        }
    }

    pub(crate) fn probe(
        document: &ExportDocument,
        resources: &ExportResources,
    ) -> Result<Vec<PageProbe>> {
        let sheet = Sheet::for_document(document);
        let mut layout = BlockLayout::new(resources, sheet.diagram_height())?;
        let pages = lay_out(document, &sheet, &mut layout);
        Ok(pages
            .pages
            .iter()
            .map(|draws| PageProbe {
                width: sheet.width - sheet.side,
                height: sheet.height - sheet.bottom,
                texts: draws
                    .iter()
                    .filter_map(|draw| match &draw.shape {
                        Shape::Text { run, baseline } => Some(TextProbe {
                            text: run.glyphs.iter().map(|glyph| glyph.text.as_str()).collect(),
                            x: draw.x,
                            right: draw.x + run.width - 0.2,
                            baseline: draw.y + baseline,
                            font: run.font,
                        }),
                        _ => None,
                    })
                    .collect(),
                strokes: count(draws, |shape| matches!(shape, Shape::Stroke { .. })),
                images: count(draws, |shape| matches!(shape, Shape::Image { .. })),
                fills: draws
                    .iter()
                    .filter_map(|draw| match &draw.shape {
                        Shape::Fill { height, .. } => Some((draw.y, draw.y + height)),
                        _ => None,
                    })
                    .collect(),
            })
            .collect())
    }

    fn count(draws: &[Draw], matches: impl Fn(&Shape) -> bool) -> usize {
        draws.iter().filter(|draw| matches(&draw.shape)).count()
    }
}
