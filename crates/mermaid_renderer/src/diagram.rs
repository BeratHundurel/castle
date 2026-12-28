use anyhow::{Context as _, Result};
use gpui_kit::{RenderImage, SMOOTH_SVG_SCALE_FACTOR, swap_rgba_pa_to_bgra};
use image::{Frame, RgbaImage};
use resvg::{
    tiny_skia::{Pixmap, Transform},
    usvg::Tree,
};
use std::sync::Arc;

use crate::fonts;

/// The longest side of an image, which keeps it within GPU texture limits.
const MAX_IMAGE_SIDE: f32 = 8192.0;

/// A laid-out diagram that can be drawn at any scale.
///
/// Castle draws it rather than GPUI, whose SVG renderer opens every installed
/// font before the first label.
pub struct Diagram(Tree);

impl Diagram {
    pub(crate) fn from_svg(svg: &str) -> Result<Self> {
        Ok(Self(Tree::from_str(svg, &fonts::OPTIONS)?))
    }

    /// Draws the diagram at `scale` times its natural size, with
    /// [`SMOOTH_SVG_SCALE_FACTOR`] pixels per unit.
    pub fn rasterize(&self, scale: f32) -> Result<Arc<RenderImage>> {
        let natural = self.0.size();
        let scale = (scale * SMOOTH_SVG_SCALE_FACTOR)
            .min(MAX_IMAGE_SIDE / natural.width())
            .min(MAX_IMAGE_SIDE / natural.height());
        let mut pixmap = Pixmap::new(
            (natural.width() * scale) as u32,
            (natural.height() * scale) as u32,
        )
        .context("the diagram is too small to draw")?;
        let transform = Transform::from_scale(
            pixmap.width() as f32 / natural.width(),
            pixmap.height() as f32 / natural.height(),
        );
        resvg::render(&self.0, transform, &mut pixmap.as_mut());

        let (width, height) = (pixmap.width(), pixmap.height());
        let mut pixels = pixmap.take();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            swap_rgba_pa_to_bgra(pixel);
        }
        let image = RgbaImage::from_raw(width, height, pixels)
            .context("the diagram's pixels do not match its size")?;
        Ok(Arc::new(RenderImage::new(vec![Frame::new(image)])))
    }
}
