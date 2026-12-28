use printpdf::{
    Actions, BorderArray, Codepoint, Color, FontId, Line as Stroke, LineCapStyle, LineJoinStyle,
    LinePoint, LinkAnnotation, Op, PaintMode, PdfDocument, PdfFontHandle, Point, Polygon,
    PolygonRing, Pt, Rect, Rgb as PdfRgb, TextItem, TextMatrix, WindingOrder, XObjectId,
    XObjectTransform,
};
use std::{collections::HashMap, rc::Rc};

use super::{fonts::Fonts, text::Run};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rgb(pub u32);

impl From<Rgb> for Color {
    fn from(Rgb(value): Rgb) -> Self {
        let channel = |shift: u32| ((value >> shift) & 0xff) as f32 / 255.0;
        Color::Rgb(PdfRgb::new(channel(16), channel(8), channel(0), None))
    }
}

/// Corner radii, clockwise from the top left.
pub(super) type Corners = [f32; 4];

/// A drawing relative to the top left of its strip, with y pointing down.
#[derive(Clone, Debug)]
pub(super) enum Shape {
    Text {
        run: Run,
        baseline: f32,
    },
    Fill {
        width: f32,
        height: f32,
        corners: Corners,
        color: Rgb,
    },
    Stroke {
        /// Offsets from the drawing's origin.
        points: Vec<(f32, f32)>,
        thickness: f32,
        color: Rgb,
    },
    Image {
        index: usize,
        width: f32,
        height: f32,
    },
    Link {
        width: f32,
        height: f32,
        url: Rc<str>,
    },
}

#[derive(Clone, Debug)]
pub(super) struct Draw {
    pub x: f32,
    pub y: f32,
    pub shape: Shape,
}

/// Resources registered with the PDF on first use, so unused fonts are not embedded.
pub(super) struct Painter<'a> {
    pub document: &'a mut PdfDocument,
    pub fonts: &'a Fonts,
    /// Image resource and its width in pixels.
    pub images: &'a [(XObjectId, usize)],
    pub page_height: f32,
    pub font_ids: HashMap<usize, FontId>,
}

impl Painter<'_> {
    pub fn paint(&mut self, draw: &Draw, ops: &mut Vec<Op>) {
        let (x, y) = (draw.x, draw.y);
        match &draw.shape {
            Shape::Text { run, baseline } => self.paint_text(run, x, y + baseline, ops),
            Shape::Fill {
                width,
                height,
                corners,
                color,
            } => {
                ops.push(Op::SetFillColor {
                    col: (*color).into(),
                });
                ops.push(Op::DrawPolygon {
                    polygon: Polygon {
                        rings: vec![PolygonRing {
                            points: self.rounded_rectangle(x, y, *width, *height, *corners),
                        }],
                        mode: PaintMode::Fill,
                        winding_order: WindingOrder::NonZero,
                    },
                });
            }
            Shape::Stroke {
                points,
                thickness,
                color,
            } => {
                ops.extend([
                    Op::SetOutlineColor {
                        col: (*color).into(),
                    },
                    Op::SetOutlineThickness { pt: Pt(*thickness) },
                    Op::SetLineCapStyle {
                        cap: LineCapStyle::Round,
                    },
                    Op::SetLineJoinStyle {
                        join: LineJoinStyle::Round,
                    },
                    Op::DrawLine {
                        line: Stroke {
                            points: points
                                .iter()
                                .map(|(dx, dy)| self.point(x + dx, y + dy, false))
                                .collect(),
                            is_closed: false,
                        },
                    },
                ]);
            }
            Shape::Image {
                index,
                width,
                height,
            } => {
                let (id, pixels) = &self.images[*index];
                ops.push(Op::UseXobject {
                    id: id.clone(),
                    transform: XObjectTransform {
                        translate_x: Some(Pt(x)),
                        translate_y: Some(Pt(self.page_height - y - height)),
                        dpi: Some(*pixels as f32 * 72.0 / width),
                        ..XObjectTransform::default()
                    },
                });
            }
            Shape::Link { width, height, url } => ops.push(Op::LinkAnnotation {
                link: LinkAnnotation::new(
                    Rect {
                        x: Pt(x),
                        y: Pt(self.page_height - y - height),
                        width: Pt(*width),
                        height: Pt(*height),
                        mode: None,
                        winding_order: None,
                    },
                    Actions::uri(url.to_string()),
                    Some(BorderArray::Solid([0.0; 3])),
                    None,
                    None,
                ),
            }),
        }
    }

    fn paint_text(&mut self, run: &Run, x: f32, baseline: f32, ops: &mut Vec<Op>) {
        let font = self
            .font_ids
            .entry(run.font)
            .or_insert_with(|| self.document.add_font(self.fonts.font(run.font)))
            .clone();
        ops.extend([
            Op::SetFillColor {
                col: run.span.color.into(),
            },
            Op::StartTextSection,
            Op::SetFont {
                font: PdfFontHandle::External(font),
                size: Pt(run.span.size),
            },
        ]);
        // Viewers move on by the font's own widths, so other positions are set explicitly.
        let flows = run.glyphs.chunk_by(|left, right| {
            (left.x + left.natural_advance - right.x).abs() < 0.01 && left.y == right.y
        });
        for glyphs in flows {
            let first = &glyphs[0];
            ops.push(Op::SetTextMatrix {
                matrix: TextMatrix::Translate(
                    Pt(x + first.x),
                    Pt(self.page_height - baseline + first.y),
                ),
            });
            let glyphs = glyphs.iter().map(|glyph| Codepoint {
                gid: glyph.id,
                offset: 0.0,
                cid: (!glyph.text.is_empty()).then(|| glyph.text.clone()),
            });
            ops.push(Op::ShowText {
                items: vec![TextItem::GlyphIds(glyphs.collect())],
            });
        }
        ops.push(Op::EndTextSection);
    }

    fn point(&self, x: f32, y: f32, bezier: bool) -> LinePoint {
        LinePoint {
            p: Point {
                x: Pt(x),
                y: Pt(self.page_height - y),
            },
            bezier,
        }
    }

    fn rounded_rectangle(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        corners: Corners,
    ) -> Vec<LinePoint> {
        /// Distance of the control points that makes a cubic curve match a quarter circle.
        const CURVE: f32 = 0.447_7;
        let limit = width.min(height) / 2.0;
        let (right, bottom) = (x + width, y + height);
        // Each corner with the directions of the edges entering and leaving it.
        let sides = [
            (x, y, (0.0, 1.0), (1.0, 0.0)),
            (right, y, (-1.0, 0.0), (0.0, 1.0)),
            (right, bottom, (0.0, -1.0), (-1.0, 0.0)),
            (x, bottom, (1.0, 0.0), (0.0, -1.0)),
        ];
        let mut points = Vec::with_capacity(16);
        for ((corner_x, corner_y, entering, leaving), radius) in sides.into_iter().zip(corners) {
            let radius = radius.min(limit);
            if radius <= 0.0 {
                points.push(self.point(corner_x, corner_y, false));
                continue;
            }
            let along = |(dx, dy): (f32, f32), distance: f32, bezier| {
                self.point(corner_x + dx * distance, corner_y + dy * distance, bezier)
            };
            points.push(along(entering, radius, false));
            points.push(along(entering, radius * CURVE, true));
            points.push(along(leaving, radius * CURVE, true));
            points.push(along(leaving, radius, false));
        }
        points
    }
}
