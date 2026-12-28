use printpdf::{RawImage, RawImageData, RawImageFormat};
use resvg::{
    tiny_skia::{Color, Pixmap, Transform},
    usvg::{ImageHrefResolver, Options, Tree, fontdb},
};
use std::sync::Arc;

/// Pixels per SVG unit that print at 300 dots per inch.
const PRINT_SCALE: f32 = 300.0 / 96.0;
const MAX_PIXELS: f32 = 3200.0;

/// The drawing's size in pixels at 96 per inch.
pub(crate) fn size(svg: &[u8]) -> Option<(f32, f32)> {
    let size = Tree::from_data(svg, &options()).ok()?.size();
    Some((size.width(), size.height()))
}

/// Draws an SVG on white, sharp enough to print.
pub(crate) fn rasterize(svg: &[u8], fonts: Arc<fontdb::Database>) -> Option<RawImage> {
    let tree = Tree::from_data(
        svg,
        &Options {
            fontdb: fonts,
            ..options()
        },
    )
    .ok()?;
    let size = tree.size();
    let scale = PRINT_SCALE
        .min(MAX_PIXELS / size.width())
        .min(MAX_PIXELS / size.height());
    let mut pixels = Pixmap::new(
        (size.width() * scale).ceil() as u32,
        (size.height() * scale).ceil() as u32,
    )?;
    pixels.fill(Color::WHITE);
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    Some(RawImage {
        width: pixels.width() as usize,
        height: pixels.height() as usize,
        data_format: RawImageFormat::RGB8,
        pixels: RawImageData::U8(
            pixels
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|[red, green, blue, _]| [*red, *green, *blue])
                .collect(),
        ),
        tag: Vec::new(),
    })
}

fn options() -> Options<'static> {
    Options {
        image_href_resolver: ImageHrefResolver {
            // A drawing in a note must not pull other local files into the export.
            resolve_string: Box::new(|_, _| None),
            ..ImageHrefResolver::default()
        },
        ..Options::default()
    }
}
