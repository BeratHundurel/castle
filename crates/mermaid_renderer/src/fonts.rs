//! Fonts for diagram labels, loaded one at a time as a diagram asks for them.
//!
//! Opening every installed font up front would make the first diagram slower the
//! more fonts a machine has.

use resvg::usvg::{
    self, FontFamily, FontResolver, Options,
    fontdb::{Database, Family, ID, Query, Source, Stretch, Style, Weight},
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, PoisonError},
};

const BUNDLED_FAMILY: &str = "IBM Plex Sans";
const BUNDLED_FACES: [&[u8]; 4] = [
    include_bytes!("../../app/assets/fonts/ibm-plex-sans/IBMPlexSans-Regular.ttf"),
    include_bytes!("../../app/assets/fonts/ibm-plex-sans/IBMPlexSans-Italic.ttf"),
    include_bytes!("../../app/assets/fonts/ibm-plex-sans/IBMPlexSans-Medium.ttf"),
    include_bytes!("../../app/assets/fonts/ibm-plex-sans/IBMPlexSans-Bold.ttf"),
];

/// GPUI's alias for the platform's interface font, which is not a CSS name.
const SYSTEM_UI_ALIAS: &str = ".SystemUIFont";
#[cfg(target_os = "windows")]
const SYSTEM_UI_STACK: &str = "Segoe UI, sans-serif";
#[cfg(not(target_os = "windows"))]
const SYSTEM_UI_STACK: &str = "sans-serif";

pub(crate) static OPTIONS: LazyLock<Options<'static>> =
    LazyLock::new(|| options(Arc::new(FontLibrary::default())));

/// The CSS `font-family` list for an interface font.
pub(crate) fn css_font_stack(family: &str) -> String {
    if family == SYSTEM_UI_ALIAS {
        SYSTEM_UI_STACK.to_string()
    } else if family.to_ascii_lowercase().contains("sans-serif") {
        family.to_string()
    } else {
        format!("{family}, sans-serif")
    }
}

fn options(library: Arc<FontLibrary>) -> Options<'static> {
    let fallback_library = library.clone();
    Options {
        font_family: BUNDLED_FAMILY.to_string(),
        font_resolver: FontResolver {
            select_font: Box::new(move |font, database| library.select(font, database)),
            select_fallback: Box::new(move |character, used, database| {
                fallback_library.select_fallback(character, used, database)
            }),
        },
        ..Options::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct FaceStyle {
    weight: u16,
    stretch: Stretch,
    style: Style,
}

/// A face of an installed font file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct InstalledFace {
    path: PathBuf,
    index: u32,
}

/// Every font loaded so far. Faces are only ever added, so an `ID` handed to
/// one diagram stays valid in the databases of later ones.
#[derive(Default)]
struct FontLibrary(Mutex<LoadedFonts>);

struct LoadedFonts {
    database: Arc<Database>,
    files: HashMap<PathBuf, Vec<ID>>,
    families: HashMap<(String, FaceStyle), Option<ID>>,
    fallbacks: HashMap<(char, FaceStyle), Option<ID>>,
}

impl Default for LoadedFonts {
    fn default() -> Self {
        let mut database = Database::new();
        for face in BUNDLED_FACES {
            database.load_font_source(Source::Binary(Arc::new(face)));
        }
        Self {
            database: Arc::new(database),
            files: HashMap::new(),
            families: HashMap::new(),
            fallbacks: HashMap::new(),
        }
    }
}

impl FontLibrary {
    fn select(&self, font: &usvg::Font, database: &mut Arc<Database>) -> Option<ID> {
        let style = FaceStyle {
            weight: font.weight(),
            stretch: font_stretch(font.stretch()),
            style: match font.style() {
                usvg::FontStyle::Normal => Style::Normal,
                usvg::FontStyle::Italic => Style::Italic,
                usvg::FontStyle::Oblique => Style::Oblique,
            },
        };
        let mut loaded = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let id = font
            .families()
            .iter()
            .find_map(|family| match family {
                FontFamily::Named(name) => loaded.family(name, style),
                _ => loaded.bundled(style),
            })
            .or_else(|| loaded.bundled(style));
        *database = loaded.database.clone();
        id
    }

    fn select_fallback(
        &self,
        character: char,
        used: &[ID],
        database: &mut Arc<Database>,
    ) -> Option<ID> {
        let base = database.face(*used.first()?)?;
        let style = FaceStyle {
            weight: base.weight.0,
            stretch: base.stretch,
            style: base.style,
        };
        let mut loaded = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let id = loaded.fallback(character, style);
        *database = loaded.database.clone();
        id.filter(|id| !used.contains(id))
    }
}

impl LoadedFonts {
    fn bundled(&self, style: FaceStyle) -> Option<ID> {
        self.database.query(&Query {
            families: &[Family::Name(BUNDLED_FAMILY)],
            weight: Weight(style.weight),
            stretch: style.stretch,
            style: style.style,
        })
    }

    fn family(&mut self, name: &str, style: FaceStyle) -> Option<ID> {
        if name.eq_ignore_ascii_case(BUNDLED_FAMILY) {
            return self.bundled(style);
        }
        let key = (name.to_string(), style);
        if let Some(id) = self.families.get(&key) {
            return *id;
        }
        let id = installed::family(name, style).and_then(|face| self.load(&face));
        self.families.insert(key, id);
        id
    }

    fn fallback(&mut self, character: char, style: FaceStyle) -> Option<ID> {
        let key = (character, style);
        if let Some(id) = self.fallbacks.get(&key) {
            return *id;
        }
        let id = installed::covering(character, style).and_then(|face| self.load(&face));
        self.fallbacks.insert(key, id);
        id
    }

    fn load(&mut self, face: &InstalledFace) -> Option<ID> {
        if !self.files.contains_key(&face.path) {
            let ids = self.load_file(&face.path);
            self.files.insert(face.path.clone(), ids);
        }
        self.files.get(&face.path)?.iter().copied().find(|id| {
            self.database
                .face(*id)
                .is_some_and(|info| info.index == face.index)
        })
    }

    fn load_file(&mut self, path: &Path) -> Vec<ID> {
        match std::fs::read(path) {
            Ok(data) => Arc::make_mut(&mut self.database)
                .load_font_source(Source::Binary(Arc::new(data)))
                .into_iter()
                .collect(),
            Err(error) => {
                eprintln!("Failed to read font {}: {error}", path.display());
                Vec::new()
            }
        }
    }
}

fn font_stretch(stretch: usvg::FontStretch) -> Stretch {
    match stretch {
        usvg::FontStretch::UltraCondensed => Stretch::UltraCondensed,
        usvg::FontStretch::ExtraCondensed => Stretch::ExtraCondensed,
        usvg::FontStretch::Condensed => Stretch::Condensed,
        usvg::FontStretch::SemiCondensed => Stretch::SemiCondensed,
        usvg::FontStretch::Normal => Stretch::Normal,
        usvg::FontStretch::SemiExpanded => Stretch::SemiExpanded,
        usvg::FontStretch::Expanded => Stretch::Expanded,
        usvg::FontStretch::ExtraExpanded => Stretch::ExtraExpanded,
        usvg::FontStretch::UltraExpanded => Stretch::UltraExpanded,
    }
}

/// Asks DirectWrite, which keeps its own index of the installed fonts.
#[cfg(target_os = "windows")]
mod installed {
    use super::{FaceStyle, InstalledFace};
    use dwrote::{
        Font, FontCollection, FontFallback, FontStretch, FontStyle, FontWeight, TextAnalysisSource,
        TextAnalysisSourceMethods,
    };
    use resvg::usvg::fontdb::Style;
    use std::borrow::Cow;

    const DWRITE_READING_DIRECTION_LEFT_TO_RIGHT: u32 = 0;

    struct Neutral;

    impl TextAnalysisSourceMethods for Neutral {
        fn get_locale_name(&self, _: u32) -> (Cow<'_, str>, u32) {
            (Cow::Borrowed(""), u32::MAX)
        }

        fn get_paragraph_reading_direction(&self) -> u32 {
            DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
        }
    }

    pub(super) fn family(name: &str, style: FaceStyle) -> Option<InstalledFace> {
        let family = FontCollection::system()
            .font_family_by_name(name)
            .ok()
            .flatten()?;
        let font = family
            .first_matching_font(
                FontWeight::from_u32(style.weight.into()),
                FontStretch::from_u32(style.stretch.to_number().into()),
                font_style(style),
            )
            .ok()?;
        installed_face(&font)
    }

    pub(super) fn covering(character: char, style: FaceStyle) -> Option<InstalledFace> {
        let mut units = [0; 2];
        let text = character.encode_utf16(&mut units);
        let length = text.len() as u32;
        let source = TextAnalysisSource::from_text(Box::new(Neutral), Cow::Borrowed(&*text));
        let font = FontFallback::get_system_fallback()?
            .map_characters(
                &source,
                0,
                length,
                &FontCollection::system(),
                None,
                FontWeight::from_u32(style.weight.into()),
                font_style(style),
                FontStretch::from_u32(style.stretch.to_number().into()),
            )
            .mapped_font?;
        installed_face(&font)
    }

    fn font_style(style: FaceStyle) -> FontStyle {
        match style.style {
            Style::Normal => FontStyle::Normal,
            Style::Italic => FontStyle::Italic,
            Style::Oblique => FontStyle::Oblique,
        }
    }

    fn installed_face(font: &Font) -> Option<InstalledFace> {
        let face = font.create_font_face();
        let path = face.files().ok()?.first()?.font_file_path().ok()?;
        Some(InstalledFace {
            path,
            index: face.get_index(),
        })
    }
}

/// Scans the installed fonts, but only once a diagram needs one that Castle
/// does not bundle.
#[cfg(not(target_os = "windows"))]
mod installed {
    use super::{FaceStyle, InstalledFace};
    use resvg::usvg::fontdb::{Database, Family, ID, Query, Source, Weight};
    use std::sync::LazyLock;

    static INSTALLED: LazyLock<Database> = LazyLock::new(|| {
        let mut database = Database::new();
        database.load_system_fonts();
        database
    });

    pub(super) fn family(name: &str, style: FaceStyle) -> Option<InstalledFace> {
        let id = INSTALLED.query(&Query {
            families: &[Family::Name(name)],
            weight: Weight(style.weight),
            stretch: style.stretch,
            style: style.style,
        })?;
        installed_face(id)
    }

    pub(super) fn covering(character: char, style: FaceStyle) -> Option<InstalledFace> {
        let covers = |id: ID| {
            INSTALLED
                .with_face_data(id, |data, index| {
                    ttf_parser::Face::parse(data, index)
                        .is_ok_and(|face| face.glyph_index(character).is_some())
                })
                .unwrap_or(false)
        };
        let (matching, other): (Vec<_>, Vec<_>) = INSTALLED
            .faces()
            .partition(|face| face.style == style.style && face.weight.0 == style.weight);
        let face = matching
            .into_iter()
            .chain(other)
            .find(|face| covers(face.id))?;
        installed_face(face.id)
    }

    fn installed_face(id: ID) -> Option<InstalledFace> {
        let (source, index) = INSTALLED.face_source(id)?;
        match source {
            Source::File(path) | Source::SharedFile(path, _) => Some(InstalledFace { path, index }),
            Source::Binary(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use resvg::usvg::{Node, Tree};

    /// Lays out `label` and returns whether it has glyphs to draw, along with
    /// every font file that was opened for it.
    fn lay_out(label: &str, family: &str) -> (bool, Vec<PathBuf>) {
        let library = Arc::new(FontLibrary::default());
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="40"><text y="20" font-family="{family}" font-weight="500">{label}</text></svg>"#
        );
        let tree = Tree::from_str(&svg, &options(library.clone())).expect("label should parse");
        let drawn = tree.root().children().iter().any(
            |node| matches!(node, Node::Text(text) if !text.flattened().children().is_empty()),
        );
        let loaded = library.0.lock().unwrap_or_else(PoisonError::into_inner);
        (drawn, loaded.files.keys().cloned().collect())
    }

    #[test]
    fn bundled_labels_open_no_installed_fonts() {
        for family in ["IBM Plex Sans, sans-serif", "sans-serif"] {
            let (drawn, files) = lay_out("Castle Türkçe", family);
            assert!(drawn, "{family}");
            assert!(files.is_empty(), "{family}: {files:?}");
        }
    }

    #[test]
    fn unknown_families_use_the_bundled_font() {
        let (drawn, files) = lay_out("Castle", "No Such Castle Font");
        assert!(drawn);
        assert!(files.is_empty(), "{files:?}");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn installed_families_open_only_their_own_file() {
        for family in ["Segoe UI", ".SystemUIFont"] {
            let (drawn, files) = lay_out("Castle", &css_font_stack(family));
            assert!(drawn, "{family}");
            assert_eq!(files.len(), 1, "{family}: {files:?}");
        }
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn missing_characters_open_only_the_font_that_covers_them() {
        for label in ["漢字", "✅ 🚀"] {
            let (drawn, files) = lay_out(label, "IBM Plex Sans");
            assert!(drawn, "{label}");
            assert_eq!(files.len(), 1, "{label}: {files:?}");
        }
    }
}
