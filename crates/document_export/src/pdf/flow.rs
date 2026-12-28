//! Pagination of horizontal strips.
//!
//! Layout reduces every block to strips that never split. Strips name the frames around
//! them, and placement draws one box per frame and page behind the strips it holds.

use std::rc::Rc;

use super::draw::{Draw, Rgb, Shape};

#[derive(Clone, Debug, Default)]
pub(super) struct Strip {
    pub height: f32,
    pub draws: Vec<Draw>,
    /// Stays on the same page as the next strip when the group fits on one page.
    pub keep_with_next: bool,
    /// Spacing that disappears at the top of a page.
    pub is_gap: bool,
    /// Text baseline that list markers align with.
    pub baseline: Option<f32>,
    /// Header strips repeated when a page starts with this strip.
    pub repeat: Vec<Strip>,
    /// Frames around the strip, outermost first.
    pub frames: Vec<FramePart>,
}

#[derive(Clone, Debug)]
pub(super) struct FramePart {
    frame: Rc<Frame>,
    x: f32,
    rounded_top: bool,
    rounded_bottom: bool,
}

impl Strip {
    pub fn space(height: f32) -> Self {
        Self {
            height,
            ..Self::default()
        }
    }

    pub fn gap(height: f32) -> Self {
        Self {
            is_gap: true,
            ..Self::space(height)
        }
    }

    pub fn kept(mut self) -> Self {
        self.keep_with_next = true;
        self
    }

    pub fn shift(&mut self, dx: f32) {
        for draw in &mut self.draws {
            draw.x += dx;
        }
        for part in &mut self.frames {
            part.x += dx;
        }
        for strip in &mut self.repeat {
            strip.shift(dx);
        }
    }
}

pub(super) fn shift(strips: &mut [Strip], dx: f32) {
    for strip in strips {
        strip.shift(dx);
    }
}

/// Joins strips that lie below each other into one that never splits.
pub(super) fn stack(strips: Vec<Strip>) -> Strip {
    let mut stacked = Strip::default();
    for strip in strips {
        stacked
            .draws
            .extend(strip.draws.into_iter().map(|draw| Draw {
                y: draw.y + stacked.height,
                ..draw
            }));
        stacked.height += strip.height;
    }
    stacked
}

/// Keeps the strips on one page when they fit.
pub(super) fn keep_together(strips: &mut [Strip]) {
    if let Some((_, rest)) = strips.split_last_mut() {
        for strip in rest {
            strip.keep_with_next = true;
        }
    }
}

/// Avoids leaving a single line of a block alone on a page.
pub(super) fn avoid_orphans(strips: &mut [Strip]) {
    let count = strips.len();
    if count > 1 {
        strips[0].keep_with_next = true;
        strips[count - 2].keep_with_next = true;
    }
}

/// A box behind a group of strips, starting at their left edge.
#[derive(Clone, Copy, Debug)]
pub(super) struct Frame {
    pub width: f32,
    pub fill: Rgb,
    pub border: Option<Rgb>,
    pub radius: f32,
    /// Room above and below the strips where a page break cuts the box.
    pub page_padding: (f32, f32),
}

impl Frame {
    pub const BORDER: f32 = 0.75;

    pub fn bar(width: f32, color: Rgb) -> Self {
        Self {
            width,
            fill: color,
            border: None,
            radius: 0.0,
            page_padding: (0.0, 0.0),
        }
    }

    /// Puts all `strips` in one box, outside any frames they already have.
    pub fn enclose(self, strips: &mut [Strip]) {
        self.wrap(strips, true);
    }

    /// Like [`Self::enclose`], for the top part of a larger box.
    pub fn enclose_top(self, strips: &mut [Strip]) {
        self.wrap(strips, false);
    }

    fn wrap(self, strips: &mut [Strip], round_bottom: bool) {
        let frame = Rc::new(self);
        let part = |rounded_top, rounded_bottom| FramePart {
            frame: frame.clone(),
            x: 0.0,
            rounded_top,
            rounded_bottom,
        };
        let count = strips.len();
        for (index, strip) in strips.iter_mut().enumerate() {
            if index > 0 && self.page_padding.0 > 0.0 {
                strip.repeat.insert(0, Strip::space(self.page_padding.0));
            }
            for (index, header) in strip.repeat.iter_mut().enumerate() {
                header.frames.insert(0, part(index == 0, false));
            }
            let is_last = index + 1 == count;
            strip
                .frames
                .insert(0, part(index == 0, is_last && round_bottom));
        }
    }

    /// The border box and the box inside it.
    fn draws(&self, x: f32, y: f32, height: f32, rounded_top: bool) -> Vec<Draw> {
        let fill = |inset: f32, color| {
            let radius = if rounded_top {
                self.radius - inset
            } else {
                0.0
            };
            Draw {
                x: x + inset,
                y: y + inset,
                shape: Shape::Fill {
                    width: self.width - 2.0 * inset,
                    height: height - 2.0 * inset,
                    corners: [radius, radius, 0.0, 0.0],
                    color,
                },
            }
        };
        match self.border {
            Some(color) => vec![fill(0.0, color), fill(Self::BORDER, self.fill)],
            None => vec![fill(0.0, self.fill)],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Position {
    pub page: usize,
    pub y: f32,
}

pub(super) struct Pages {
    pub top: f32,
    pub bottom: f32,
    /// Absolute drawings per page.
    pub pages: Vec<Vec<Draw>>,
    /// Frames of the previously placed strip, which the next one may extend.
    open: Vec<OpenFrame>,
}

struct OpenFrame {
    frame: Rc<Frame>,
    page: usize,
    bottom: f32,
    /// The frame's boxes in the page's drawings.
    draws: std::ops::Range<usize>,
}

impl Pages {
    pub fn new(top: f32, bottom: f32) -> Self {
        Self {
            top,
            bottom,
            pages: vec![Vec::new()],
            open: Vec::new(),
        }
    }

    pub fn start(&self) -> Position {
        Position {
            page: 0,
            y: self.top,
        }
    }

    /// Places `strips` below `position` and returns where they end.
    pub fn place(&mut self, strips: &[Strip], x: f32, position: Position) -> Position {
        let mut position = position;
        let mut index = 0;
        while index < strips.len() {
            let group = strips[index..]
                .iter()
                .position(|strip| !strip.keep_with_next)
                .map_or(strips.len(), |offset| index + offset + 1);
            let group = &strips[index..group];
            index += group.len();

            let height = group.iter().map(|strip| strip.height).sum::<f32>();
            let repeated = group[0].repeat.iter().map(|strip| strip.height);
            if height + repeated.sum::<f32>() <= self.bottom - self.top {
                self.place_group(group, x, &mut position);
            } else {
                for strip in group {
                    self.place_group(std::slice::from_ref(strip), x, &mut position);
                }
            }
        }
        position
    }

    fn place_group(&mut self, group: &[Strip], x: f32, position: &mut Position) {
        let height = group.iter().map(|strip| strip.height).sum::<f32>();
        if position.y > self.top && position.y + height > self.bottom {
            if group.iter().all(|strip| strip.is_gap) {
                // The next strip starts the page, so that it can repeat its header.
                position.y = self.bottom;
                return;
            }
            let first = group.iter().find(|strip| !strip.is_gap);
            if let Some(strip) = first {
                self.pad_cut_frames(strip, position.page);
            }
            position.page += 1;
            position.y = self.top;
            for strip in first.into_iter().flat_map(|strip| &strip.repeat) {
                self.draw(strip, x, position);
            }
        }
        for strip in group {
            if strip.is_gap && position.y <= self.top {
                continue;
            }
            self.draw(strip, x, position);
        }
    }

    /// Leaves room below the last strip of boxes that `next` continues on another page.
    fn pad_cut_frames(&mut self, next: &Strip, page: usize) {
        let mut padding = 0.0;
        for part in next.frames.iter().rev() {
            let cut = self
                .open
                .iter()
                .find(|open| open.page == page && Rc::ptr_eq(&open.frame, &part.frame));
            let Some(cut) = cut else {
                continue;
            };
            padding += part.frame.page_padding.1;
            for draw in &mut self.pages[page][cut.draws.clone()] {
                if let Shape::Fill { height, .. } = &mut draw.shape {
                    *height += padding;
                }
            }
        }
    }

    fn draw(&mut self, strip: &Strip, x: f32, position: &mut Position) {
        if self.pages.len() <= position.page {
            self.pages.resize_with(position.page + 1, Vec::new);
        }
        self.extend_frames(strip, x, *position);
        self.pages[position.page].extend(strip.draws.iter().map(|draw| Draw {
            x: draw.x + x,
            y: draw.y + position.y,
            shape: draw.shape.clone(),
        }));
        position.y += strip.height;
    }

    fn extend_frames(&mut self, strip: &Strip, x: f32, position: Position) {
        let page = &mut self.pages[position.page];
        let mut previous = std::mem::take(&mut self.open);
        for part in &strip.frames {
            let continued = previous.iter().position(|open| {
                Rc::ptr_eq(&open.frame, &part.frame)
                    && open.page == position.page
                    && (open.bottom - position.y).abs() < 0.01
            });
            let draws = if let Some(index) = continued {
                let draws = previous.swap_remove(index).draws;
                for draw in &mut page[draws.clone()] {
                    if let Shape::Fill { height, .. } = &mut draw.shape {
                        *height += strip.height;
                    }
                }
                draws
            } else {
                let start = page.len();
                page.extend(part.frame.draws(
                    x + part.x,
                    position.y,
                    strip.height,
                    part.rounded_top,
                ));
                start..page.len()
            };
            if part.rounded_bottom {
                for (index, draw) in page[draws.clone()].iter_mut().enumerate() {
                    if let Shape::Fill { corners, .. } = &mut draw.shape {
                        let radius = part.frame.radius - Frame::BORDER * index as f32;
                        corners[2] = radius;
                        corners[3] = radius;
                    }
                }
            }
            self.open.push(OpenFrame {
                frame: part.frame.clone(),
                page: position.page,
                bottom: position.y + strip.height,
                draws,
            });
        }
    }
}
