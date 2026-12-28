use std::{ops::Range, rc::Rc};
use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_script::{Script, UnicodeScript};

use super::{
    draw::Rgb,
    fonts::{Face, Fonts},
};

const TAB: &str = "    ";
/// Room on both sides of an inline code chip, relative to the text size.
const CHIP_PADDING: f32 = 0.2;

#[derive(Clone, Debug)]
pub(super) struct Span {
    pub text: String,
    pub face: Face,
    pub size: f32,
    pub color: Rgb,
    pub strikethrough: bool,
    /// Draws the rounded chip behind inline code.
    pub chip: bool,
    pub link: Option<Rc<str>>,
    /// Baseline shift for superscripts.
    pub rise: f32,
}

impl Span {
    pub fn new(text: impl Into<String>, face: Face, size: f32, color: Rgb) -> Self {
        Self {
            text: text.into(),
            face,
            size,
            color,
            strikethrough: false,
            chip: false,
            link: None,
            rise: 0.0,
        }
    }
}

/// Consecutive glyphs that share a span and a font.
#[derive(Clone, Debug)]
pub(super) struct Run {
    pub x: f32,
    pub width: f32,
    pub font: usize,
    pub glyphs: Vec<RunGlyph>,
    pub span: Rc<Span>,
    /// Room inside the chip before and after the glyphs.
    pub padding: (f32, f32),
}

#[derive(Clone, Debug)]
pub(super) struct RunGlyph {
    pub id: u16,
    /// The characters the glyph stands for, empty for additional glyphs of a cluster.
    pub text: String,
    /// Position from the start of the run, with y pointing up.
    pub x: f32,
    pub y: f32,
    /// How far the font itself moves on after the glyph.
    pub natural_advance: f32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct Line {
    pub runs: Vec<Run>,
    pub width: f32,
    /// Belongs to a paragraph that reads from right to left.
    pub right_to_left: bool,
}

/// A character. The first one of a cluster holds the glyphs of all of them.
struct Placed {
    character: char,
    byte: usize,
    font: Option<usize>,
    /// Glyphs positioned from the start of the cluster.
    glyphs: Vec<RunGlyph>,
    /// Width of the glyphs plus any padding.
    advance: f32,
    /// Padding before and after the glyphs.
    padding: (f32, f32),
    span: usize,
}

struct Text {
    spans: Vec<Rc<Span>>,
    placed: Vec<Placed>,
    segments: Vec<Segment>,
    source: String,
    /// The Unicode bidirectional levels of text that has right-to-left parts.
    levels: Option<Levels>,
}

struct Levels {
    /// One per byte.
    bytes: Vec<Level>,
    paragraphs: Vec<(Range<usize>, Level)>,
}

/// Text between two break opportunities.
struct Segment {
    range: Range<usize>,
    ends_line: bool,
}

/// Breaks `spans` into lines no wider than `width`. Always returns at least one line.
pub(super) fn break_lines(fonts: &mut Fonts, spans: Vec<Span>, width: f32) -> Vec<Line> {
    let text = Text::new(fonts, spans);
    let mut lines = Vec::new();
    let mut line = 0..0;
    let mut line_width = 0.0;
    for segment in &text.segments {
        let visible = text.trimmed_width(segment.range.clone());
        if !line.is_empty() && line_width + visible > width {
            lines.push(text.line(line.clone()));
            line = segment.range.start..segment.range.start;
            line_width = 0.0;
        }
        for index in segment.range.clone() {
            let placed = &text.placed[index];
            // Only a segment wider than the whole line can overflow here.
            if visible > width
                && !line.is_empty()
                && !placed.character.is_whitespace()
                && line_width + placed.advance > width
            {
                lines.push(text.line(line.clone()));
                line = index..index;
                line_width = 0.0;
            }
            line.end = index + 1;
            line_width += placed.advance;
        }
        if segment.ends_line {
            lines.push(text.line(line.clone()));
            line = segment.range.end..segment.range.end;
            line_width = 0.0;
        }
    }
    if !line.is_empty() || lines.is_empty() {
        lines.push(text.line(line));
    }
    lines
}

/// The narrowest width that avoids breaking inside words, and the unwrapped width.
pub(super) fn content_widths(fonts: &mut Fonts, spans: Vec<Span>) -> (f32, f32) {
    let text = Text::new(fonts, spans);
    let mut min = 0.0_f32;
    let mut max = 0.0_f32;
    let mut line = 0.0;
    for segment in &text.segments {
        let visible = text.trimmed_width(segment.range.clone());
        min = min.max(visible);
        max = max.max(line + visible);
        line += text.width(segment.range.clone());
        if segment.ends_line {
            line = 0.0;
        }
    }
    (min, max)
}

impl Text {
    fn new(fonts: &mut Fonts, spans: Vec<Span>) -> Self {
        let mut source = String::new();
        let mut placed = Vec::new();
        for (span_index, span) in spans.iter().enumerate() {
            for character in span.text.replace('\t', TAB).chars() {
                let glyph = is_drawn(character).then(|| fonts.glyph(span.face, character));
                let advance = glyph.map_or(0.0, |glyph| glyph.advance * span.size);
                let glyphs = glyph.map(|glyph| RunGlyph {
                    id: glyph.id,
                    text: character.to_string(),
                    x: 0.0,
                    y: 0.0,
                    natural_advance: advance,
                });
                placed.push(Placed {
                    character,
                    byte: source.len(),
                    font: glyph.map(|glyph| glyph.font),
                    glyphs: glyphs.into_iter().collect(),
                    advance,
                    padding: (0.0, 0.0),
                    span: span_index,
                });
                source.push(character);
            }
        }
        // Code always reads from left to right, even when it quotes other scripts.
        let is_code = spans.iter().all(|span| span.face == Face::Mono);
        let levels = Levels::new(&source, is_code.then(Level::ltr));
        shape_complex_scripts(fonts, &spans, &source, levels.as_ref(), &mut placed);
        for chars in placed.chunk_by_mut(|left, right| left.span == right.span) {
            let span = &spans[chars[0].span];
            if span.chip {
                let padding = CHIP_PADDING * span.size;
                chars[0].padding.0 = padding;
                chars[0].advance += padding;
                let last = chars.len() - 1;
                chars[last].padding.1 = padding;
                chars[last].advance += padding;
            }
        }

        let mut segments = Vec::new();
        let mut boundaries = linebreaks(&source).peekable();
        let mut start = 0;
        for (index, (byte, character)) in source.char_indices().enumerate() {
            let end = byte + character.len_utf8();
            if let Some((_, opportunity)) = boundaries.next_if(|(offset, _)| *offset == end) {
                // The end of the text is always reported as mandatory.
                let ends_line = opportunity == BreakOpportunity::Mandatory && end < source.len();
                segments.push(Segment {
                    range: start..index + 1,
                    ends_line,
                });
                start = index + 1;
            }
        }
        drop(boundaries);
        Self {
            spans: spans.into_iter().map(Rc::new).collect(),
            placed,
            segments,
            source,
            levels,
        }
    }

    fn width(&self, range: Range<usize>) -> f32 {
        self.placed[range].iter().map(|placed| placed.advance).sum()
    }

    fn trimmed(&self, range: Range<usize>) -> Range<usize> {
        let trailing = self.placed[range.clone()]
            .iter()
            .rev()
            .take_while(|placed| placed.character.is_whitespace())
            .count();
        range.start..range.end - trailing
    }

    fn trimmed_width(&self, range: Range<usize>) -> f32 {
        self.width(self.trimmed(range))
    }

    /// Character indices in the order they are drawn, from left to right.
    fn visual_order(&self, range: Range<usize>) -> (Vec<usize>, bool) {
        let byte = |index: usize| {
            self.placed
                .get(index)
                .map_or(self.source.len(), |placed| placed.byte)
        };
        let paragraph = self.levels.as_ref().and_then(|levels| {
            let start = byte(range.start);
            levels
                .paragraphs
                .iter()
                .find(|(paragraph, _)| paragraph.contains(&start))
                .map(|(_, level)| level.is_rtl())
        });
        let (Some(levels), Some(right_to_left)) = (&self.levels, paragraph) else {
            return (range.collect(), false);
        };
        let line = range
            .clone()
            .map(|index| levels.bytes[byte(index)])
            .collect::<Vec<_>>();
        let order = BidiInfo::reorder_visual(&line);
        let order = order.into_iter().map(|index| range.start + index);
        (order.collect(), right_to_left)
    }

    fn line(&self, range: Range<usize>) -> Line {
        let (order, right_to_left) = self.visual_order(self.trimmed(range));
        let mut runs: Vec<Run> = Vec::new();
        let mut x = 0.0;
        let mut previous_span = None;
        for placed in order.into_iter().map(|index| &self.placed[index]) {
            let Some(font) = placed.font else {
                continue;
            };
            let (before, after) = placed.padding;
            let width = placed.advance - before - after;
            let continues = previous_span == Some(placed.span)
                && runs.last().is_some_and(|run| run.font == font);
            if !continues {
                runs.push(Run {
                    x: x + before,
                    width: 0.0,
                    font,
                    glyphs: Vec::new(),
                    span: self.spans[placed.span].clone(),
                    padding: (before, 0.0),
                });
            }
            if let Some(run) = runs.last_mut() {
                run.glyphs
                    .extend(placed.glyphs.iter().map(|glyph| RunGlyph {
                        x: run.width + glyph.x,
                        ..glyph.clone()
                    }));
                run.width += width;
                run.padding.1 = after;
            }
            previous_span = Some(placed.span);
            x += placed.advance;
        }
        Line {
            runs,
            width: x,
            right_to_left,
        }
    }
}

impl Levels {
    /// `None` when all text reads from left to right.
    fn new(source: &str, base: Option<Level>) -> Option<Self> {
        let has_right_to_left = source
            .chars()
            .any(|character| matches!(bidi_class(character), BidiClass::R | BidiClass::AL));
        has_right_to_left.then(|| {
            let info = BidiInfo::new(source, base);
            Self {
                paragraphs: info
                    .paragraphs
                    .iter()
                    .map(|paragraph| (paragraph.range.clone(), paragraph.level))
                    .collect(),
                bytes: info.levels,
            }
        })
    }
}

/// Replaces the glyphs of text whose letters join, reorder, or read from right to left.
fn shape_complex_scripts(
    fonts: &mut Fonts,
    spans: &[Span],
    source: &str,
    levels: Option<&Levels>,
    placed: &mut [Placed],
) {
    let is_right_to_left =
        |placed: &Placed| levels.is_some_and(|levels| levels.bytes[placed.byte].is_rtl());
    let mut start = 0;
    while start < placed.len() {
        let first = &placed[start];
        let right_to_left = is_right_to_left(first);
        let script = first.character.script();
        let Some(font) = first
            .font
            .filter(|_| right_to_left || needs_shaping(script))
        else {
            start += 1;
            continue;
        };
        let length = placed[start..]
            .iter()
            .take_while(|placed| {
                let same_script = matches!(
                    (script, placed.character.script()),
                    (Script::Common, _) | (_, Script::Common | Script::Inherited)
                ) || script == placed.character.script();
                same_script
                    && placed.span == first.span
                    && placed.font.is_none_or(|other| other == font)
                    && !placed.character.is_control()
                    && is_right_to_left(placed) == right_to_left
            })
            .count();
        let end = start + length;
        let offset = first.byte;
        let end_byte = placed.get(end).map_or(source.len(), |placed| placed.byte);
        let shaped = fonts.shape(font, &source[offset..end_byte], right_to_left);
        let size = spans[first.span].size;
        if !shaped.is_empty() {
            for placed in &mut placed[start..end] {
                placed.font = None;
                placed.glyphs.clear();
                placed.advance = 0.0;
            }
        }
        for cluster in shaped.chunk_by(|left, right| left.cluster == right.cluster) {
            let byte = offset + cluster[0].cluster;
            let next = shaped
                .iter()
                .map(|glyph| offset + glyph.cluster)
                .filter(|next| *next > byte)
                .min()
                .unwrap_or(end_byte);
            let Some(placed) = placed[start..end]
                .iter_mut()
                .find(|placed| placed.byte == byte)
            else {
                continue;
            };
            placed.font = Some(font);
            for glyph in cluster {
                let text = if placed.glyphs.is_empty() {
                    source[byte..next].to_string()
                } else {
                    String::new()
                };
                placed.glyphs.push(RunGlyph {
                    id: glyph.id,
                    text,
                    x: placed.advance + glyph.dx * size,
                    y: glyph.dy * size,
                    natural_advance: fonts.natural_advance(font, glyph.id) * size,
                });
                placed.advance += glyph.advance * size;
            }
        }
        start = end;
    }
}

/// Whether letters of the script change with their neighbors.
fn needs_shaping(script: Script) -> bool {
    !matches!(
        script,
        Script::Common
            | Script::Inherited
            | Script::Unknown
            | Script::Latin
            | Script::Greek
            | Script::Cyrillic
            | Script::Armenian
            | Script::Georgian
            | Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Bopomofo
            | Script::Hangul
    )
}

fn is_drawn(character: char) -> bool {
    !character.is_control()
        && !matches!(
            character,
            // A keycap frame needs shaping by an emoji font to enclose its digit.
            '\u{20e3}'
                | '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'
                | '\u{2066}'..='\u{2069}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}'
        )
}
