use crate::{
    core::{
        result::{Result, SARError},
        sa::{self, Position, SymbolArt, SymbolArtLayer},
        symbol,
    },
    parser::decode,
};

/// Parses a byte array into a Payload structure
pub fn parse(bytes: impl Into<Box<[u8]>>) -> Result<impl SymbolArt + std::fmt::Debug> {
    let body = get_body(bytes.into())?;
    Payload::parse(&body)
}

/// Extracts and decompresses the body of the SAR file
fn get_body(mut bytes: Box<[u8]>) -> Result<Box<[u8]>> {
    let compression = decode::validate_format(&bytes)?;
    let (_, body) = bytes.split_at_mut(4);

    decode::decrypt(body);
    match compression {
        decode::Compression::None => Ok(Box::from(body)),
        decode::Compression::Compressed => decode::decompress(body),
    }
}

/// Represents the main payload of a SAR file containing header, layers, and name information.
#[derive(Debug, Clone, PartialEq)]
pub struct Payload {
    /// The header containing metadata about the SAR file
    header: Header,
    /// Vector of layers that make up the SAR file content
    layers: Vec<Layer>,
    /// Name of the SAR file in UTF-16LE format (up to 13 code units)
    name: Vec<u16>,
}

impl Payload {
    /// Parses a byte slice into a Payload structure
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let header = Header::parse(bytes)?;
        let layers_end = HEADER_SIZE + LAYER_SIZE * usize::from(header.layers);
        let layer_bytes = bytes
            .get(HEADER_SIZE..layers_end)
            .ok_or(SARError::InvalidFileHeader)?;
        let layers = Layers::parse(layer_bytes)?.into();
        let name = Self::parse_name(&bytes[layers_end..]);

        Ok(Self {
            header,
            layers,
            name,
        })
    }

    /// Parses the name field from the byte slice
    fn parse_name(bytes: &[u8]) -> Vec<u16> {
        bytes
            .chunks_exact(2)
            .take(13)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect()
    }
}

const HEADER_SIZE: usize = 8;
const LAYER_SIZE: usize = 16;

impl SymbolArt for Payload {
    type Layer = Layer;

    fn author_id(&self) -> u32 {
        self.header.author_id
    }

    fn height(&self) -> u8 {
        self.header.height
    }

    fn width(&self) -> u8 {
        self.header.width
    }

    fn layers(&self) -> Vec<Layer> {
        self.layers.clone()
    }

    fn name(&self) -> String {
        String::from_utf16_lossy(&self.name)
    }
}

/// Represents the header of a SAR file containing metadata
#[derive(Debug, Clone, PartialEq)]
pub struct Header {
    /// Author ID in big endian format
    pub(super) author_id: u32,
    /// Number of layers in the SAR file
    pub(super) layers: u16,
    /// Height of the SAR file
    pub(super) height: u8,
    /// Width of the SAR file
    pub(super) width: u8,
    /// Sound effect identifier
    pub(super) sound_effect: u8,
}

impl Header {
    /// Parses a byte slice into a Header structure
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        let bytes = bytes
            .get(..HEADER_SIZE)
            .ok_or(SARError::InvalidFileHeader)?;
        let metadata = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let layers = (metadata & 0x1ff) as u16;
        let width = ((metadata >> 9) & 0xff) as u8;
        let height = ((metadata >> 17) & 0x7f) as u8;
        if width == 0 || height == 0 {
            return Err(SARError::InvalidFileHeader);
        }

        Ok(Header {
            author_id: u32::from_be_bytes(bytes[0..4].try_into().unwrap()),
            layers,
            height,
            width,
            sound_effect: bytes[7],
        })
    }
}

/// Represents a collection of layers in a SAR file
pub struct Layers {
    layers: Vec<Layer>,
}

impl Layers {
    /// Parses a byte slice into a Layers structure
    pub(super) fn parse(bytes: &[u8]) -> Result<Self> {
        let layers = bytes
            .chunks_exact(LAYER_SIZE)
            .map(Layer::parse)
            .collect::<Result<Vec<_>>>()?;

        Ok(Self { layers })
    }
}

impl From<Layers> for Vec<Layer> {
    fn from(layers: Layers) -> Self {
        layers.layers
    }
}

/// Represents a single layer in a SAR file
#[derive(Debug, Clone, PartialEq, Copy)]
pub struct Layer {
    /// Top-left position of the layer
    pub(super) top_left: Position,
    /// Bottom-left position of the layer
    pub(super) bottom_left: Position,
    /// Top-right position of the layer
    pub(super) top_right: Position,
    /// Bottom-right position of the layer
    pub(super) bottom_right: Position,
    /// Whether the layer is hidden
    pub(super) is_hidden: bool,
    /// Symbol ID of the layer
    pub(super) symbol_id: u16,
    /// Alpha/transparency value of the layer
    pub(super) alpha: u8,
    /// Red color component
    pub(super) color_r: u8,
    /// Green color component
    pub(super) color_g: u8,
    /// Blue color component
    pub(super) color_b: u8,
}

// Bit masks for layer data
const LAYER_IS_HIDDEN: u32 = 0b10000000000000000000000000000000;
const MASK_SYMBOL_ID: u32 = 0b01111111111000000000000000000000;
const MASK_ALPHA: u32 = 0b00000000000111000000000000000000;
const MASK_COLOR_R: u32 = 0b00000000000000000000000000111111;
const MASK_COLOR_G: u32 = 0b00000000000000000000111111000000;
const MASK_COLOR_B: u32 = 0b00000000000000111111000000000000;

impl Layer {
    /// Parses a byte slice into a Layer structure
    fn parse(bytes: &[u8]) -> Result<Self> {
        let top_left = Position::parse(&bytes[0..2])?;
        let bottom_left = Position::parse(&bytes[2..4])?;
        let top_right = Position::parse(&bytes[4..6])?;
        let bottom_right = Position::parse(&bytes[6..8])?;

        let layer_data = u32::from_le_bytes(bytes[8..12].try_into().unwrap());

        Ok(Self {
            top_left,
            bottom_left,
            top_right,
            bottom_right,
            is_hidden: Self::extract_is_hidden(layer_data),
            symbol_id: Self::extract_symbol_id(layer_data),
            alpha: Self::extract_alpha(layer_data),
            color_r: Self::extract_color_r(layer_data),
            color_g: Self::extract_color_g(layer_data),
            color_b: Self::extract_color_b(layer_data),
        })
    }

    /// Extracts the hidden flag from the layer data
    fn extract_is_hidden(layer_data: u32) -> bool {
        (layer_data & LAYER_IS_HIDDEN) != 0
    }

    /// Extracts the symbol ID from the layer data
    fn extract_symbol_id(layer_data: u32) -> u16 {
        ((layer_data & MASK_SYMBOL_ID) >> 21) as u16
    }

    /// Extracts the alpha value from the layer data
    fn extract_alpha(layer_data: u32) -> u8 {
        ((layer_data & MASK_ALPHA) >> 18) as u8
    }

    /// Extracts the red color component from the layer data
    fn extract_color_r(layer_data: u32) -> u8 {
        (layer_data & MASK_COLOR_R) as u8
    }

    /// Extracts the green color component from the layer data
    fn extract_color_g(layer_data: u32) -> u8 {
        ((layer_data & MASK_COLOR_G) >> 6) as u8
    }

    /// Extracts the blue color component from the layer data
    fn extract_color_b(layer_data: u32) -> u8 {
        ((layer_data & MASK_COLOR_B) >> 12) as u8
    }
}

// SAR's 6-bit RGB and 3-bit opacity palettes, as decoded by PSO2 SymbolArt ThumbnailHandler.
const RGB: [u8; 64] = [
    0, 1, 3, 4, 5, 7, 8, 10, 12, 14, 16, 18, 20, 22, 24, 27, 29, 32, 35, 38, 41, 44, 47, 50, 53,
    56, 60, 63, 67, 71, 75, 79, 83, 87, 91, 95, 100, 104, 109, 114, 118, 123, 128, 133, 138, 144,
    149, 155, 160, 166, 171, 177, 183, 189, 195, 202, 208, 214, 221, 227, 234, 241, 248, 255,
];
const ALPHA: [u8; 8] = [10, 27, 50, 79, 114, 155, 202, 255];

impl SymbolArtLayer for Layer {
    fn top_left(&self) -> Position {
        self.top_left
    }

    fn bottom_left(&self) -> Position {
        self.bottom_left
    }

    fn top_right(&self) -> Position {
        self.top_right
    }

    fn bottom_right(&self) -> Position {
        self.bottom_right
    }

    fn symbol(&self) -> symbol::Symbol {
        symbol::Symbol::new(self.symbol_id.into())
    }

    fn color(&self) -> sa::Color {
        sa::Color::new(
            ALPHA[usize::from(self.alpha)],
            RGB[usize::from(self.color_r)],
            RGB[usize::from(self.color_g)],
            RGB[usize::from(self.color_b)],
        )
    }

    fn is_hidden(&self) -> bool {
        self.is_hidden
    }
}

impl Position {
    /// Parses a byte slice into a Position structure
    fn parse(bytes: &[u8]) -> Result<Self> {
        Ok(Self {
            x: bytes[0],
            y: bytes[1],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test::{RAW_FILE, RAW_FILE_UNCOMPRESSED, RAW_FILE_WITH_ENGLISH_NAME};

    fn expected_layers_and_title(body: &[u8]) -> (usize, String) {
        let layer_count = usize::from(body[4]) + usize::from(body[5] & 1) * 256;
        let title = body[8 + layer_count * 16..]
            .chunks_exact(2)
            .take(13)
            .map(|pair| u16::from(pair[0]) | (u16::from(pair[1]) << 8))
            .collect::<Vec<_>>();
        (layer_count, String::from_utf16_lossy(&title))
    }

    fn expected_fixture_title(bytes: &[u8]) -> String {
        let body = get_body(Box::from(bytes)).unwrap();
        expected_layers_and_title(&body).1
    }

    #[test]
    fn test_get_body() {
        let bytes = Box::from(RAW_FILE);
        let body = get_body(bytes).unwrap();
        assert_eq!(body.len(), 1682);
    }

    #[test]
    fn test_parse() {
        let art = parse(RAW_FILE).unwrap();
        assert_eq!(art.author_id(), 881302016);
        assert_eq!((art.width(), art.height()), (192, 96));
        assert_eq!(art.layers().len(), 104);
        assert_eq!(art.name(), expected_fixture_title(RAW_FILE));
    }

    #[test]
    fn test_parse_uncompressed() {
        let art = parse(RAW_FILE_UNCOMPRESSED).unwrap();
        assert_eq!(art.name(), expected_fixture_title(RAW_FILE_UNCOMPRESSED));
    }

    #[test]
    fn test_parse_english_name() {
        let art = parse(RAW_FILE_WITH_ENGLISH_NAME).unwrap();
        assert_eq!(
            art.name(),
            expected_fixture_title(RAW_FILE_WITH_ENGLISH_NAME)
        );
    }

    #[test]
    fn test_parse_team_flag() {
        let bytes = include_bytes!("../../../fixture/sa0244c3fdfd1afd17fd54d80eee690154.sar");
        let art = parse(bytes.as_slice()).unwrap();
        assert_eq!((art.width(), art.height()), (32, 32));
        assert_eq!(art.layers().len(), 21);
        assert_eq!(art.name(), expected_fixture_title(bytes));
    }

    #[test]
    fn test_long_name_is_not_a_layer() {
        let bytes = include_bytes!("../../../fixture/sa005c2a2b46e647bafb3edb7effda6d5c.sar");
        let art = parse(bytes.as_slice()).unwrap();
        assert_eq!(art.layers().len(), 224);
        assert_eq!(art.name(), expected_fixture_title(bytes));
    }

    #[test]
    fn test_parse_nine_bit_layer_count() {
        let header = [0, 0, 0, 0, 1, 0x81, 0xc1, 0];
        let layer_count = 257;
        let title = format!("作品{layer_count}🚀");
        let mut body = header.to_vec();
        body.resize(8 + layer_count * 16, 0);
        body.extend(title.encode_utf16().flat_map(u16::to_le_bytes));

        let art = Payload::parse(&body).unwrap();
        assert_eq!((art.width(), art.height()), (192, 96));
        assert_eq!(art.layers().len(), layer_count);
        assert_eq!(art.name(), title);
    }

    #[test]
    fn test_truncated_headers_and_layer_records() {
        for length in 0..12 {
            assert!(matches!(
                parse(&RAW_FILE_UNCOMPRESSED[..length]),
                Err(SARError::InvalidFileHeader)
            ));
        }
        assert!(matches!(parse(&RAW_FILE[..4]), Err(SARError::IoError(_))));

        let mut body = [0; 8 + 15];
        body[4..7].copy_from_slice(&[1, 0x80, 0xc1]);
        assert!(matches!(
            Payload::parse(&body),
            Err(SARError::InvalidFileHeader)
        ));
    }

    #[test]
    fn test_parse_rejects_zero_dimensions() {
        for dimensions in [[0, 0xc0], [0x80, 0x01]] {
            let mut body = [0; 8];
            body[5..7].copy_from_slice(&dimensions);
            assert!(matches!(
                Payload::parse(&body),
                Err(SARError::InvalidFileHeader)
            ));
        }
    }

    #[test]
    fn test_layer_palette() {
        let mut record = [0; 16];
        for (alpha_index, expected_alpha) in
            [10, 27, 50, 79, 114, 155, 202, 255].into_iter().enumerate()
        {
            let properties = 32u32 | (63 << 6) | ((alpha_index as u32) << 18);
            record[8..12].copy_from_slice(&properties.to_le_bytes());
            let color: image::Rgba<u8> = Layer::parse(&record).unwrap().color().into();
            assert_eq!(color.0, [83, 255, 0, expected_alpha]);
        }
    }

    #[test]
    fn test_parse_fixture_corpus() {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixture");
        let mut checked = 0;
        for entry in std::fs::read_dir(fixtures).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("sar") {
                continue;
            }

            let body = get_body(std::fs::read(&path).unwrap().into_boxed_slice()).unwrap();
            let art = Payload::parse(&body).unwrap_or_else(|error| {
                panic!("{}: {error}", path.display());
            });
            let (layer_count, title) = expected_layers_and_title(&body);
            let width = (body[5] >> 1) | ((body[6] & 1) << 7);
            let height = body[6] >> 1;

            assert_eq!((art.width(), art.height()), (width, height), "{path:?}");
            assert_eq!(art.layers().len(), layer_count, "{path:?}");
            assert_eq!(art.name(), title, "{path:?}");
            checked += 1;
        }

        assert!(checked >= 1000, "checked {checked} fixture files");
    }
}
