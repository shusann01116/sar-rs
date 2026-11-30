use std::collections::HashMap;

use crate::core::result::Result;
use image::{DynamicImage, SubImage, imageops};

use crate::core::symbol::SymbolId;

const SYMBOLS_R: &[u8] = include_bytes!("../../assets/symbols_r.png");
const SYMBOLS_G: &[u8] = include_bytes!("../../assets/symbols_g.png");
const SYMBOLS_B: &[u8] = include_bytes!("../../assets/symbols_b.png");
const SYMBOLS_COLOR: &[u8] = include_bytes!("../../assets/symbols_color.png");

const SYMBOL_PIXELS: u32 = 64;
const SYMBOL_WIDTH_NUM: u32 = 16;

#[derive(Debug, Eq, Hash, PartialEq)]
enum ImageSheet {
    R,
    G,
    B,
    Color,
}

/// A resource manager that handles image sheets for symbol rendering.
///
/// This struct manages multiple image sheets (R, G, B, and Color) that contain
/// symbols used for rendering. Each sheet is stored as a DynamicImage and can be
/// accessed to extract individual symbol images.
pub struct Resource {
    /// A map of image sheets, where each sheet contains a collection of symbols
    sheets: HashMap<ImageSheet, DynamicImage>,
    /// The size of each symbol in pixels (width and height are equal)
    pub symbol_pixels: u32,
}

impl Resource {
    pub fn new() -> Result<Self> {
        let r = image::load_from_memory(SYMBOLS_R)?;
        let g = image::load_from_memory(SYMBOLS_G)?;
        let b = image::load_from_memory(SYMBOLS_B)?;
        let color = image::load_from_memory(SYMBOLS_COLOR)?;

        let mut sheets = HashMap::new();
        sheets.insert(ImageSheet::R, r);
        sheets.insert(ImageSheet::G, g);
        sheets.insert(ImageSheet::B, b);
        sheets.insert(ImageSheet::Color, color);

        Ok(Self {
            sheets,
            symbol_pixels: SYMBOL_PIXELS,
        })
    }

    pub(crate) fn get_image(&self, id: SymbolId) -> Option<Image> {
        let index = ImageIndex::get(id)?;
        let sheet = self.sheets.get(&index.sheet)?;
        let (x, y) = Self::get_coordinates(&index);
        let image = imageops::crop_imm(sheet, x, y, SYMBOL_PIXELS, SYMBOL_PIXELS);
        Some(Image::new_with_sheet(image, index))
    }

    fn get_coordinates(index: &ImageIndex) -> (u32, u32) {
        let x = index.index % SYMBOL_WIDTH_NUM * SYMBOL_PIXELS;
        let y = index.index / SYMBOL_WIDTH_NUM * SYMBOL_PIXELS;
        (x, y)
    }
}

pub(crate) enum Image<'a> {
    R(SubImage<&'a DynamicImage>),
    G(SubImage<&'a DynamicImage>),
    B(SubImage<&'a DynamicImage>),
    Color(SubImage<&'a DynamicImage>),
}

impl<'a> Image<'a> {
    pub(crate) fn inner(&self) -> &SubImage<&'a DynamicImage> {
        match self {
            Image::R(image) => image,
            Image::G(image) => image,
            Image::B(image) => image,
            Image::Color(image) => image,
        }
    }
}

impl std::fmt::Debug for Image<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Image::R(_) => write!(f, "R"),
            Image::G(_) => write!(f, "G"),
            Image::B(_) => write!(f, "B"),
            Image::Color(_) => write!(f, "Color"),
        }
    }
}

impl<'a> Image<'a> {
    fn new_with_sheet(image: SubImage<&'a DynamicImage>, index: ImageIndex) -> Self {
        match index.sheet {
            ImageSheet::R => Self::R(image),
            ImageSheet::G => Self::G(image),
            ImageSheet::B => Self::B(image),
            ImageSheet::Color => Self::Color(image),
        }
    }
}

struct ImageIndex {
    sheet: ImageSheet,
    index: u32,
}

impl ImageIndex {
    fn get(id: SymbolId) -> Option<Self> {
        let id = id.id();
        let (sheet, index) = match id {
            0..=79 => (ImageSheet::R, id),
            240..=301 => (ImageSheet::G, id - 240),
            320..=383 => (ImageSheet::G, id - 320 + 64),
            400..=463 => (ImageSheet::G, id - 400 + 128),
            480..=543 => (ImageSheet::B, id - 480),
            560..=623 => (ImageSheet::B, id - 560 + 64),
            640..=703 => (ImageSheet::B, id - 640 + 128),
            720..=767 => (ImageSheet::Color, id - 720),
            _ => return None,
        };
        Some(Self { sheet, index })
    }
}

#[cfg(test)]
mod test {
    use image::GenericImageView;

    use super::*;

    #[test]
    fn test_atlas_group_boundaries() {
        use ImageSheet::{B, Color, G, R};

        for (id, sheet, tile) in [
            (0, R, 0),
            (79, R, 79),
            (240, G, 0),
            (301, G, 61),
            (320, G, 64),
            (383, G, 127),
            (400, G, 128),
            (463, G, 191),
            (480, B, 0),
            (543, B, 63),
            (560, B, 64),
            (623, B, 127),
            (640, B, 128),
            (641, B, 129),
            (703, B, 191),
            (720, Color, 0),
            (767, Color, 47),
        ] {
            let index = ImageIndex::get(SymbolId::new(id)).unwrap();
            assert_eq!((index.sheet, index.index), (sheet, tile), "ID {id}");
        }
    }

    #[test]
    fn test_atlas_gaps_are_unsupported() {
        for gap in [
            80..240,
            302..320,
            384..400,
            464..480,
            544..560,
            624..640,
            704..720,
            768..1024,
        ] {
            for id in gap {
                assert!(ImageIndex::get(SymbolId::new(id)).is_none(), "ID {id}");
            }
        }
    }

    #[test]
    fn test_mapped_ids_return_full_tiles() {
        let resource = Resource::new().unwrap();
        for id in (0..80)
            .chain(240..302)
            .chain(320..384)
            .chain(400..464)
            .chain(480..544)
            .chain(560..624)
            .chain(640..704)
            .chain(720..768)
        {
            let image = resource.get_image(SymbolId::new(id)).unwrap();
            assert_eq!(
                image.inner().dimensions(),
                (SYMBOL_PIXELS, SYMBOL_PIXELS),
                "ID {id}"
            );
        }
    }
}
