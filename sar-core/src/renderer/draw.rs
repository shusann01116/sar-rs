use crate::{Result, core::sa::Color};
use image::{ImageBuffer, Rgba, Rgba32FImage, RgbaImage};
use imageproc::geometric_transformations::{Interpolation, Projection, warp_into};
use std::sync::mpsc;

use crate::core::{
    result::SARError,
    sa::{SymbolArt, SymbolArtLayer},
};
use rayon::prelude::*;

use super::resource::{self};

/// A trait defining the core rendering capabilities for SymbolArt compositions
pub trait Drawer<S, L>
where
    S: SymbolArt<Layer = L>,
    L: SymbolArtLayer,
{
    fn draw(&self, sa: &S) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>>;
    fn draw_with_scale(&self, sa: &S, scale: f32) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>>;
}

/// A drawer that renders SymbolArt compositions into images
///
/// The `SymbolArtDrawer` is responsible for converting SymbolArt compositions into
/// raster images. It handles the rendering of individual layers, applying transformations,
/// and compositing them into a final image.
///
/// # Examples
///
/// ```rust
/// use sar_core::{SymbolArtDrawer, parse};
/// use sar_core::renderer::draw::Drawer;
///
/// // Parse a SAR file into a SymbolArt instance
/// let bytes = include_bytes!("../../../fixture/sa0a1d081b8a108bb8c9847c4cd83db662.sar");
/// let symbol_art = parse(Vec::from(*bytes)).unwrap();
///
/// // Create a drawer and render the SymbolArt
/// let drawer = SymbolArtDrawer::new();
/// let image = drawer.draw(&symbol_art).unwrap();
/// ```
///
/// # Configuration
///
/// The drawer can be configured with various options:
/// - `with_raise_error`: Controls whether rendering errors should be raised or suppressed
/// - `with_chunk_size`: Controls parallel processing of layers (default: 10)
///
/// # Performance
///
/// The drawer uses parallel processing to render layers efficiently. The chunk size
/// can be adjusted to balance between parallelization overhead and throughput.
///
/// # Error Handling
///
/// By default, the drawer suppresses rendering errors and continues processing.
/// This can be changed using `with_raise_error(true)` to make errors fatal.
///
/// # Resource Management
///
/// The drawer maintains a cache of symbol resources to improve rendering performance.
/// These resources are loaded when the drawer is created and shared across all
/// rendering operations.
pub struct SymbolArtDrawer {
    resource: resource::Resource,
    chunk_size: usize,
    suppress_failure: bool,
}

impl SymbolArtDrawer {
    pub fn new() -> Self {
        let resource = resource::Resource::new().unwrap();

        Self {
            resource,
            chunk_size: 10,
            suppress_failure: true,
        }
    }

    pub fn with_raise_error(mut self, raise_error: bool) -> Self {
        self.suppress_failure = !raise_error;
        self
    }

    pub fn with_chunk_size(mut self, chunk_size: usize) -> Self {
        self.chunk_size = chunk_size;
        self
    }

    fn calc_view_size<S>(sa: &S, scale: f32) -> (u32, u32)
    where
        S: SymbolArt,
    {
        (
            (sa.width() as f32 * scale) as u32,
            (sa.height() as f32 * scale) as u32,
        )
    }

    fn get_projection<L>(&self, layer: &L, scale: f32, view_size: (u32, u32)) -> Result<Projection>
    where
        L: SymbolArtLayer,
    {
        // The outer edges sit half a texel from the first and last centers.
        // The tile gets one transparent texel of padding on each side.
        let edge = self.resource.symbol_pixels as f32 + 0.5;
        let from = [(0.5, 0.5), (edge, 0.5), (edge, edge), (0.5, edge)];
        let to = [
            layer.top_left(),
            layer.top_right(),
            layer.bottom_right(),
            layer.bottom_left(),
        ]
        .map(|position| {
            // SAR geometry is centered at 127.5, and imageproc samples pixel centers
            // at integer positions.
            (
                (f32::from(position.x) - 127.5) * scale + view_size.0 as f32 / 2.0 - 0.5,
                (f32::from(position.y) - 127.5) * scale + view_size.1 as f32 / 2.0 - 0.5,
            )
        });

        let projection =
            imageproc::geometric_transformations::Projection::from_control_points(from, to)
                .ok_or(SARError::ProjectionError(from, to))?;

        Ok(projection)
    }

    fn render_symbol(
        canvas: &mut Rgba32FImage,
        warped: &mut Rgba32FImage,
        symbol: &RgbaImage,
        projection: &Projection,
        tint: Color,
        full_color: bool,
    ) {
        if warped.is_empty() {
            return;
        }
        let tint = [tint.r, tint.g, tint.b, tint.a].map(|channel| f32::from(channel) / 255.0);
        let mut padded = Rgba32FImage::new(symbol.width() + 2, symbol.height() + 2);
        for (x, y, pixel) in symbol.enumerate_pixels() {
            let [r, g, b] = if full_color {
                [pixel[0], pixel[1], pixel[2]].map(|channel| f32::from(channel) / 255.0)
            } else {
                [1.0; 3]
            };
            // Filter premultiplied texels so hidden RGB cannot darken a soft edge.
            let alpha = f32::from(pixel[3]) / 255.0 * tint[3];
            padded.put_pixel(
                x + 1,
                y + 1,
                Rgba([
                    r * tint[0] * alpha,
                    g * tint[1] * alpha,
                    b * tint[2] * alpha,
                    alpha,
                ]),
            );
        }
        warp_into(
            &padded,
            projection,
            Interpolation::Bilinear,
            Rgba([0.0; 4]),
            warped,
        );
        Self::composite(canvas, warped);
    }

    fn composite(base: &mut Rgba32FImage, overlay: &Rgba32FImage) {
        for (dest, src) in base.pixels_mut().zip(overlay.pixels()) {
            if src[3] > 0.0 {
                let remaining = 1.0 - src[3];
                for channel in 0..4 {
                    dest[channel] = src[channel] + dest[channel] * remaining;
                }
            }
        }
    }

    fn straight_rgba(pixel: Rgba<f32>) -> Rgba<u8> {
        let [r, g, b, alpha] = pixel.0;
        let opacity = (alpha * 255.0).round() as u8;
        if opacity == 0 {
            return Rgba([0; 4]);
        }
        let [r, g, b] = [r, g, b].map(|channel| (channel * 255.0 / alpha).round() as u8);
        Rgba([r, g, b, opacity])
    }
}

impl Default for SymbolArtDrawer {
    fn default() -> Self {
        Self::new()
    }
}

impl<S, L> Drawer<S, L> for SymbolArtDrawer
where
    S: SymbolArt<Layer = L>,
    L: SymbolArtLayer + Sync,
{
    fn draw(&self, sa: &S) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>> {
        self.draw_with_scale(sa, 1.0)
    }

    fn draw_with_scale(&self, sa: &S, scale: f32) -> Result<ImageBuffer<Rgba<u8>, Vec<u8>>> {
        let view_size = Self::calc_view_size(sa, scale);
        let (width, height) = view_size;
        let mut canvas = Rgba32FImage::new(width, height);

        let (tx, rx) = mpsc::channel();
        let mut overlays = sa
            .layers()
            .par_chunks(self.chunk_size)
            .rev()
            .enumerate()
            .filter_map(|(i, chunk)| {
                let tx = tx.clone();
                let mut canvas = Rgba32FImage::new(width, height);
                let mut warped = Rgba32FImage::new(width, height);
                for layer in chunk.iter().rev() {
                    if layer.is_hidden() {
                        continue;
                    }

                    let image = match self.resource.get_image(layer.symbol().id()) {
                        Some(image) => image,
                        None => {
                            if self.suppress_failure {
                                continue;
                            }

                            tx.send(SARError::SymbolNotFound(layer.symbol().id()))
                                .unwrap();
                            return None;
                        }
                    };

                    let projection = match self.get_projection(layer, scale, view_size) {
                        Ok(projection) => projection,
                        Err(e) => {
                            if self.suppress_failure {
                                continue;
                            }

                            tx.send(e).unwrap();
                            return None;
                        }
                    };

                    SymbolArtDrawer::render_symbol(
                        &mut canvas,
                        &mut warped,
                        &image.inner().to_image(),
                        &projection,
                        layer.color(),
                        matches!(image, resource::Image::Color(_)),
                    );
                }

                Some((i, canvas))
            })
            .collect::<Vec<_>>();

        drop(tx);
        if let Ok(e) = rx.recv() {
            return Err(e);
        }

        overlays.sort_by_key(|(i, _)| *i);
        for (_, overlay) in overlays {
            SymbolArtDrawer::composite(&mut canvas, &overlay);
        }

        Ok(RgbaImage::from_fn(width, height, |x, y| {
            SymbolArtDrawer::straight_rgba(*canvas.get_pixel(x, y))
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parse, test::RAW_FILE};

    fn project_tile(
        tile: &RgbaImage,
        projection: Projection,
        tint: Color,
        full_color: bool,
    ) -> RgbaImage {
        let mut canvas = Rgba32FImage::new(5, 5);
        let mut warped = Rgba32FImage::new(5, 5);
        SymbolArtDrawer::render_symbol(
            &mut canvas,
            &mut warped,
            tile,
            &projection,
            tint,
            full_color,
        );
        RgbaImage::from_fn(5, 5, |x, y| {
            SymbolArtDrawer::straight_rgba(*canvas.get_pixel(x, y))
        })
    }

    #[test]
    fn draws_fixture_with_antialiased_edges_at_both_scales() {
        let sa = parse(RAW_FILE.to_vec()).unwrap();
        let drawer = SymbolArtDrawer::new().with_raise_error(true);
        let image = drawer.draw(&sa).unwrap();
        let scaled = drawer.draw_with_scale(&sa, 2.0).unwrap();
        assert_eq!(
            image.dimensions(),
            (u32::from(sa.width()), u32::from(sa.height()))
        );
        assert_eq!(scaled.dimensions(), (image.width() * 2, image.height() * 2));
        for output in [image, scaled] {
            assert_eq!(
                output.get_pixel(output.width() / 2, output.height() / 2)[3],
                255
            );
            assert!(
                output
                    .pixels()
                    .filter(|pixel| (1..255).contains(&pixel[3]))
                    .count()
                    > 1
            );
        }
    }

    #[test]
    fn projects_layer_corners_around_the_sar_center_at_both_scales() {
        let sa = parse(RAW_FILE.to_vec()).unwrap();
        let layer = &sa.layers()[0];
        let drawer = SymbolArtDrawer::new();
        for (scale, size) in [(1.0, (192, 96)), (2.0, (384, 192))] {
            let projection = drawer.get_projection(layer, scale, size).unwrap();
            let (x, y) = projection * (0.5, 0.5);
            // The first pixel center is at SAR coordinate (32, 80) at native size.
            // At 2x it is a quarter of a SAR coordinate farther outward.
            let correction = if scale == 1.0 { 0.0 } else { 0.5 };
            let position = layer.top_left();
            assert!((x - ((f32::from(position.x) - 32.0) * scale + correction)).abs() < 0.001);
            assert!((y - ((f32::from(position.y) - 80.0) * scale + correction)).abs() < 0.001);
        }
    }

    #[test]
    fn draws_an_empty_view_at_a_subpixel_scale() {
        let sa = parse(RAW_FILE.to_vec()).unwrap();
        let drawer = SymbolArtDrawer::new();
        let image = drawer.draw_with_scale(&sa, 0.005).unwrap();
        assert_eq!(image.dimensions(), (0, 0));
    }

    #[test]
    fn composites_translucent_layers_in_order() {
        let mut canvas = Rgba32FImage::from_pixel(1, 1, Rgba([0.0, 0.0, 0.5, 0.5]));
        let overlay = Rgba32FImage::from_pixel(1, 1, Rgba([0.5, 0.0, 0.0, 0.5]));
        SymbolArtDrawer::composite(&mut canvas, &overlay);
        let pixel = SymbolArtDrawer::straight_rgba(*canvas.get_pixel(0, 0));
        assert_eq!(pixel, Rgba([170, 0, 85, 191]));
    }

    #[test]
    fn multiplies_mask_coverage_by_layer_opacity() {
        let tile = RgbaImage::from_pixel(1, 1, Rgba([255, 0, 0, 128]));
        let tint = Color::new(128, 42, 96, 210);
        let image = project_tile(&tile, Projection::translate(0.0, 0.0), tint, false);
        assert_eq!(*image.get_pixel(1, 1), Rgba([42, 96, 210, 64]));
    }

    #[test]
    fn applies_tint_and_opacity_to_colored_tiles() {
        let tile = RgbaImage::from_pixel(1, 1, Rgba([200, 128, 64, 128]));
        let tint = Color::new(128, 128, 255, 64);
        let image = project_tile(&tile, Projection::translate(0.0, 0.0), tint, true);
        assert_eq!(*image.get_pixel(1, 1), Rgba([100, 128, 16, 64]));
    }

    #[test]
    fn zero_opacity_draws_nothing() {
        let tile = RgbaImage::from_pixel(1, 1, Rgba([255, 255, 255, 255]));
        let tint = Color::new(0, 255, 255, 255);
        for full_color in [true, false] {
            let image = project_tile(&tile, Projection::translate(0.0, 0.0), tint, full_color);
            assert!(image.pixels().all(|pixel| *pixel == Rgba([0; 4])));
        }
    }

    #[test]
    fn bilinear_filter_ignores_rgb_of_transparent_neighbors() {
        let mut tile = RgbaImage::from_pixel(2, 1, Rgba([0, 255, 0, 0]));
        tile.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
        let tint = Color::new(255, 255, 255, 255);
        let image = project_tile(&tile, Projection::translate(-0.5, 0.0), tint, true);
        assert_eq!(*image.get_pixel(1, 1), Rgba([255, 0, 0, 128]));
    }

    #[test]
    fn bilinear_filter_keeps_partial_coverage_at_the_outer_tile_edge() {
        let tile = RgbaImage::from_pixel(1, 1, Rgba([255, 0, 0, 255]));
        let tint = Color::new(255, 255, 255, 255);
        let image = project_tile(&tile, Projection::scale(2.0, 2.0), tint, true);
        assert_eq!(*image.get_pixel(0, 2), Rgba([0; 4]));
        assert_eq!(*image.get_pixel(1, 2), Rgba([255, 0, 0, 128]));
        assert_eq!(*image.get_pixel(2, 2), Rgba([255, 0, 0, 255]));
        assert_eq!(*image.get_pixel(3, 2), Rgba([255, 0, 0, 128]));
    }
}
