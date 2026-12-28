use anyhow::{Result, anyhow};
use harfrust::{Direction, FontRef, ShapeOptions, ShaperData, UnicodeBuffer};
use printpdf::ParsedFont;
use std::{collections::HashMap, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Face {
    Regular,
    Italic,
    Bold,
    BoldItalic,
    Mono,
}

/// In the order of [`Face`].
const BUNDLED_FACES: [&[u8]; 5] = [
    include_bytes!("../../../app/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../../app/assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
    include_bytes!("../../../app/assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBold.ttf"),
    include_bytes!("../../../app/assets/fonts/ibm-plex-sans/IBMPlexSans-SemiBoldItalic.ttf"),
    include_bytes!("../../../app/assets/fonts/ibm-plex-mono/IBMPlexMono-Regular.ttf"),
];

/// Installed fonts to search, in order, for characters the bundled faces lack.
const FALLBACK_FAMILIES: &[&str] = &[
    "Segoe UI",
    "Segoe UI Symbol",
    "Segoe UI Emoji",
    "Microsoft YaHei",
    "Yu Gothic",
    "Malgun Gothic",
    "Nirmala UI",
    "Leelawadee UI",
    "Arial Unicode MS",
    "Apple Symbols",
    "Hiragino Sans",
    "PingFang SC",
    "Apple SD Gothic Neo",
    "Noto Sans",
    "Noto Sans Symbols",
    "Noto Sans Symbols 2",
    "Noto Sans CJK SC",
    "Noto Emoji",
    "DejaVu Sans",
];

#[derive(Clone, Copy, Debug)]
pub(super) struct Glyph {
    pub font: usize,
    pub id: u16,
    /// Advance width relative to the font size.
    pub advance: f32,
}

/// A glyph placed by its font's shaping rules, measured relative to the font size.
#[derive(Clone, Copy, Debug)]
pub(super) struct ShapedGlyph {
    pub id: u16,
    /// Byte offset of the first character the glyph stands for.
    pub cluster: usize,
    pub advance: f32,
    pub dx: f32,
    /// Distance above the baseline.
    pub dy: f32,
}

pub(super) struct Fonts {
    fonts: Vec<ParsedFont>,
    glyphs: HashMap<(Face, char), Glyph>,
    /// Installed and bundled fonts, read when first needed.
    database: Option<Arc<fontdb::Database>>,
    /// Index into `fonts` for each fallback family tried so far.
    fallbacks: Vec<Option<usize>>,
    /// Where to find the installed fonts, which follow the bundled ones in `fonts`.
    installed: Vec<fontdb::ID>,
    shapers: HashMap<usize, ShaperData>,
}

impl Fonts {
    pub fn new() -> Result<Self> {
        let fonts = BUNDLED_FACES
            .into_iter()
            .map(|bytes| {
                ParsedFont::from_bytes(bytes, 0, &mut Vec::new())
                    .ok_or_else(|| anyhow!("could not read a bundled font"))
            })
            .collect::<Result<_>>()?;
        Ok(Self {
            fonts,
            glyphs: HashMap::new(),
            database: None,
            fallbacks: Vec::new(),
            installed: Vec::new(),
            shapers: HashMap::new(),
        })
    }

    pub fn font(&self, index: usize) -> &ParsedFont {
        &self.fonts[index]
    }

    pub fn glyph(&mut self, face: Face, character: char) -> Glyph {
        if let Some(glyph) = self.glyphs.get(&(face, character)) {
            return *glyph;
        }
        let primary = face as usize;
        let glyph = self
            .glyph_in(primary, character)
            .or_else(|| self.glyph_in(Face::Regular as usize, character))
            .or_else(|| self.fallback_glyph(character))
            .unwrap_or_else(|| self.sized_glyph(primary, 0));
        self.glyphs.insert((face, character), glyph);
        glyph
    }

    /// The advance width the font itself gives a glyph.
    pub fn natural_advance(&self, font: usize, id: u16) -> f32 {
        self.sized_glyph(font, id).advance
    }

    /// Joins and orders the letters of scripts that need it. The glyphs run from left to right.
    pub fn shape(&mut self, font: usize, text: &str, right_to_left: bool) -> Vec<ShapedGlyph> {
        let shapers = &mut self.shapers;
        let mut shape = |bytes: &[u8], index: u32| {
            let font_ref = FontRef::from_index(bytes, index).ok()?;
            let data = shapers
                .entry(font)
                .or_insert_with(|| ShaperData::new(&font_ref));
            let shaper = data.shaper(&font_ref).build();
            let mut buffer = UnicodeBuffer::new();
            buffer.push_str(text);
            buffer.set_direction(if right_to_left {
                Direction::RightToLeft
            } else {
                Direction::LeftToRight
            });
            buffer.guess_segment_properties();
            let scale = shaper.units_per_em().max(1) as f32;
            let shaped = shaper.shape(buffer, ShapeOptions::new());
            let glyphs = shaped.glyph_infos().iter().zip(shaped.glyph_positions());
            Some(
                glyphs
                    .map(|(info, position)| ShapedGlyph {
                        id: info.glyph_id as u16,
                        cluster: info.cluster as usize,
                        advance: position.x_advance as f32 / scale,
                        dx: position.x_offset as f32 / scale,
                        dy: position.y_offset as f32 / scale,
                    })
                    .collect(),
            )
        };
        let shaped = match BUNDLED_FACES.get(font) {
            Some(bytes) => shape(bytes, 0),
            None => self.database.as_ref().and_then(|database| {
                database.with_face_data(self.installed[font - BUNDLED_FACES.len()], shape)?
            }),
        };
        shaped.unwrap_or_default()
    }

    fn glyph_in(&self, font: usize, character: char) -> Option<Glyph> {
        let id = self.fonts[font].lookup_glyph_index(character as u32)?;
        (id != 0).then(|| self.sized_glyph(font, id))
    }

    fn sized_glyph(&self, font: usize, id: u16) -> Glyph {
        let parsed = &self.fonts[font];
        let units_per_em = f32::from(parsed.font_metrics.units_per_em.max(1));
        Glyph {
            font,
            id,
            advance: f32::from(parsed.get_horizontal_advance(id)) / units_per_em,
        }
    }

    fn fallback_glyph(&mut self, character: char) -> Option<Glyph> {
        for (index, family) in FALLBACK_FAMILIES.iter().enumerate() {
            if index == self.fallbacks.len() {
                let font = self.load_system_font(family);
                self.fallbacks.push(font);
            }
            if let Some(font) = self.fallbacks[index]
                && let Some(glyph) = self.glyph_in(font, character)
            {
                return Some(glyph);
            }
        }
        None
    }

    pub fn database(&mut self) -> Arc<fontdb::Database> {
        self.database
            .get_or_insert_with(|| {
                let mut database = fontdb::Database::new();
                database.load_system_fonts();
                for face in BUNDLED_FACES {
                    database.load_font_data(face.to_vec());
                }
                database.set_sans_serif_family("IBM Plex Sans");
                Arc::new(database)
            })
            .clone()
    }

    fn load_system_font(&mut self, family: &str) -> Option<usize> {
        let database = self.database();
        let id = database.query(&fontdb::Query {
            families: &[fontdb::Family::Name(family)],
            ..fontdb::Query::default()
        })?;
        let font = database.with_face_data(id, |bytes, index| {
            ParsedFont::from_bytes(bytes, index as usize, &mut Vec::new())
        })??;
        self.fonts.push(font);
        self.installed.push(id);
        Some(self.fonts.len() - 1)
    }
}
