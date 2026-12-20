//! Text rendering for text pictures and message windows. fontdb finds the game
//! font (game folders first, then the system), fontdue rasterizes glyphs.

use std::path::{Path, PathBuf};

use fontdue::{Font, FontSettings};
use tiny_skia::Pixmap;

/// Wolf's default text size in pixels.
pub const DEFAULT_SIZE: f32 = 24.0;

/// System families tried when the game font is missing or lacks a glyph; the
/// CJK ones first because Wolf games are mostly Japanese.
const FALLBACK_FAMILIES: &[&str] = &[
    "Yu Gothic",
    "MS Gothic",
    "Meiryo",
    "Noto Sans CJK JP",
    "Noto Sans JP",
    "Droid Sans Fallback",
    "Noto Sans",
    "Arial",
    "DejaVu Sans",
    "Roboto",
];

/// How a piece of text starts out; `\f[n]`, `\c[n]` and `\E` change it inline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub color: [u8; 4],
    pub outline: bool,
}

impl Default for TextStyle {
    fn default() -> TextStyle {
        TextStyle { size: DEFAULT_SIZE, color: [255, 255, 255, 255], outline: false }
    }
}

/// Loaded faces: the game font (if found) and one fallback for missing glyphs.
pub struct Fonts {
    faces: Vec<Font>,
    primary_family: Option<String>,
    primary_path: Option<PathBuf>,
}

impl Fonts {
    /// No faces: every [`Fonts::render`] returns `None`.
    pub fn empty() -> Fonts {
        Fonts { faces: Vec::new(), primary_family: None, primary_path: None }
    }

    /// Looks `family` up in the font files of `dirs` (the game folder), then in
    /// the system fonts; adds a CJK-capable system face as glyph fallback.
    pub fn load(dirs: &[&Path], family: &str) -> Fonts {
        let mut db = fontdb::Database::new();
        for dir in dirs {
            db.load_fonts_dir(dir);
        }
        let mut fonts = Fonts::empty();
        let mut found = !family.is_empty() && fonts.push(&db, family);
        db.load_system_fonts();
        if !found && !family.is_empty() {
            found = fonts.push(&db, family);
        }
        if !found {
            tracing::warn!(family, "game font not found, using a system font");
        }
        for name in FALLBACK_FAMILIES {
            if fonts.push(&db, name) {
                break;
            }
        }
        if fonts.faces.is_empty()
            && let Some(id) = db.faces().next().map(|f| f.id)
        {
            fonts.push_id(&db, id);
        }
        if fonts.faces.is_empty() {
            tracing::warn!("no font available, text will not be drawn");
        }
        fonts
    }

    /// True when no face could be loaded.
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Family name of the first face, the one text is drawn with.
    pub fn primary_family(&self) -> Option<&str> {
        self.primary_family.as_deref()
    }

    /// File the first face came from.
    pub fn primary_path(&self) -> Option<&Path> {
        self.primary_path.as_deref()
    }

    fn push(&mut self, db: &fontdb::Database, family: &str) -> bool {
        let query = fontdb::Query { families: &[fontdb::Family::Name(family)], ..Default::default() };
        match db.query(&query) {
            Some(id) => self.push_id(db, id),
            None => false,
        }
    }

    fn push_id(&mut self, db: &fontdb::Database, id: fontdb::ID) -> bool {
        let font = db
            .with_face_data(id, |data, index| {
                Font::from_bytes(data, FontSettings { collection_index: index, ..Default::default() }).ok()
            })
            .flatten();
        let Some(font) = font else { return false };
        if self.faces.is_empty()
            && let Some(info) = db.face(id)
        {
            self.primary_family = info.families.first().map(|(name, _)| name.clone());
            self.primary_path = match &info.source {
                fontdb::Source::File(path) => Some(path.clone()),
                _ => None,
            };
        }
        self.faces.push(font);
        true
    }

    /// Draws `text` on a transparent pixmap just big enough for it. `None` when
    /// there is no font or nothing to draw.
    pub fn render(&self, text: &str, style: TextStyle) -> Option<Pixmap> {
        let primary = self.faces.first()?;
        let lines = parse(text, style);
        let pad = if lines.iter().flatten().any(|g| g.outline) { 1 } else { 0 };
        let mut layout = Vec::new();
        let (mut width, mut top) = (0f32, 0f32);
        for line in &lines {
            let size = line.iter().map(|g| g.size).fold(style.size, f32::max);
            let (ascent, height) = match primary.horizontal_line_metrics(size) {
                Some(m) => (m.ascent, m.new_line_size),
                None => (size, size * 1.2),
            };
            let mut x = 0f32;
            for glyph in line {
                let font = self.face_for(glyph.ch);
                layout.push((glyph, font, x, top + ascent));
                x += font.metrics(glyph.ch, glyph.size).advance_width;
            }
            width = width.max(x);
            top += height;
        }
        let mut pixmap = Pixmap::new(width.ceil() as u32 + pad * 2, top.ceil() as u32 + pad * 2)?;
        if width <= 0.0 {
            return None;
        }
        let (w, h) = (pixmap.width() as i32, pixmap.height() as i32);
        let data = pixmap.data_mut();
        for outline_pass in [true, false] {
            for &(glyph, font, x, baseline) in &layout {
                if outline_pass && !glyph.outline {
                    continue;
                }
                let (metrics, coverage) = font.rasterize(glyph.ch, glyph.size);
                let left = (x.round() as i32) + metrics.xmin + pad as i32;
                let top = (baseline.round() as i32) - metrics.height as i32 - metrics.ymin + pad as i32;
                let offsets: &[(i32, i32)] = if outline_pass {
                    &[(-1, -1), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)]
                } else {
                    &[(0, 0)]
                };
                let color = if outline_pass { [0, 0, 0, glyph.color[3]] } else { glyph.color };
                for &(dx, dy) in offsets {
                    for (i, &cov) in coverage.iter().enumerate() {
                        let px = left + dx + (i % metrics.width.max(1)) as i32;
                        let py = top + dy + (i / metrics.width.max(1)) as i32;
                        if cov > 0 && (0..w).contains(&px) && (0..h).contains(&py) {
                            blend(data, ((py * w + px) * 4) as usize, color, cov);
                        }
                    }
                }
            }
        }
        Some(pixmap)
    }

    /// The first face that has a glyph for `ch`, else the primary one.
    fn face_for(&self, ch: char) -> &Font {
        self.faces.iter().find(|f| f.lookup_glyph_index(ch) != 0).unwrap_or(&self.faces[0])
    }
}

/// Source-over of a straight-alpha color with `coverage` onto premultiplied RGBA.
fn blend(data: &mut [u8], i: usize, color: [u8; 4], coverage: u8) {
    let a = u32::from(color[3]) * u32::from(coverage) / 255;
    let inv = 255 - a;
    for k in 0..3 {
        data[i + k] = ((u32::from(color[k]) * a + u32::from(data[i + k]) * inv) / 255) as u8;
    }
    data[i + 3] = (a + u32::from(data[i + 3]) * inv / 255) as u8;
}

/// One character with the style in force where it appears.
struct Glyph {
    ch: char,
    size: f32,
    color: [u8; 4],
    outline: bool,
}

/// Wolf's text colors for `\c[n]`; numbers outside the table draw white.
const PALETTE: [[u8; 3]; 20] = [
    [255, 255, 255],
    [0, 0, 0],
    [255, 64, 64],
    [64, 255, 64],
    [96, 128, 255],
    [255, 255, 64],
    [255, 64, 255],
    [64, 255, 255],
    [160, 160, 160],
    [96, 96, 96],
    [255, 160, 64],
    [255, 160, 192],
    [160, 96, 255],
    [160, 255, 160],
    [160, 224, 255],
    [255, 224, 160],
    [128, 0, 0],
    [0, 128, 0],
    [0, 0, 128],
    [128, 128, 0],
];

/// Splits `text` into lines of styled glyphs. Real newlines and `\n` break
/// lines; `\f[n]` sets the size, `\c[n]` the color, `\E` turns the outline on;
/// `\\` is a backslash; any other escape (with its `[..]` argument) is dropped.
fn parse(text: &str, mut style: TextStyle) -> Vec<Vec<Glyph>> {
    let mut lines = vec![Vec::new()];
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\n' {
            lines.push(Vec::new());
            continue;
        }
        if ch == '\r' {
            continue;
        }
        if ch != '\\' {
            let line = lines.last_mut().expect("lines starts non-empty");
            line.push(Glyph { ch, size: style.size, color: style.color, outline: style.outline });
            continue;
        }
        let rest: String = chars.clone().collect();
        let name: String = rest.chars().take_while(|c| c.is_ascii_lowercase()).collect();
        if !name.is_empty() && rest[name.len()..].starts_with('[') {
            let arg: String = rest[name.len() + 1..].chars().take_while(|&c| c != ']').collect();
            let consumed = name.len() + 1 + arg.len() + usize::from(rest[name.len() + 1 + arg.len()..].starts_with(']'));
            for _ in 0..rest[..consumed].chars().count() {
                chars.next();
            }
            let value = arg.trim().parse::<i64>().ok();
            match (name.as_str(), value) {
                ("f", Some(n)) if n > 0 => style.size = n as f32,
                ("c", Some(n)) => {
                    let [r, g, b] = usize::try_from(n).ok().and_then(|n| PALETTE.get(n)).copied().unwrap_or([255; 3]);
                    style.color = [r, g, b, style.color[3]];
                }
                _ => tracing::debug!(escape = %name, arg = %arg, "text escape not drawn"),
            }
            continue;
        }
        match chars.next() {
            Some('n') => lines.push(Vec::new()),
            Some('E') => style.outline = true,
            Some('\\') => {
                let line = lines.last_mut().expect("lines starts non-empty");
                line.push(Glyph { ch: '\\', size: style.size, color: style.color, outline: style.outline });
            }
            other => tracing::debug!(escape = ?other, "text escape not drawn"),
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> Option<Fonts> {
        let fonts = Fonts::load(&[], "");
        if fonts.is_empty() {
            eprintln!("no system font found, skipping");
            return None;
        }
        Some(fonts)
    }

    #[test]
    fn longer_text_is_wider() {
        let Some(fonts) = system() else { return };
        let a = fonts.render("A", TextStyle::default()).expect("A");
        let ab = fonts.render("AB", TextStyle::default()).expect("AB");
        assert!(ab.width() > a.width());
    }

    #[test]
    fn size_escape_makes_text_taller() {
        let Some(fonts) = system() else { return };
        let normal = fonts.render("A", TextStyle::default()).expect("normal");
        let big = fonts.render("\\f[40]A", TextStyle::default()).expect("big");
        assert!(big.height() > normal.height());
    }

    #[test]
    fn newline_doubles_height() {
        let Some(fonts) = system() else { return };
        let one = fonts.render("A", TextStyle::default()).expect("one");
        for text in ["A\nA", "A\\nA"] {
            let two = fonts.render(text, TextStyle::default()).expect("two");
            assert!(two.height() + 1 >= one.height() * 2, "{text:?}: {} vs {}", two.height(), one.height());
            assert_eq!(two.width(), one.width());
        }
    }

    #[test]
    fn text_draws_color_and_outline() {
        let Some(fonts) = system() else { return };
        let red = fonts.render("\\c[2]I", TextStyle::default()).expect("red");
        let px = red.pixels().iter().max_by_key(|p| p.alpha()).expect("pixel");
        assert!(px.red() > px.green(), "{px:?}");
        let outlined = fonts.render("\\EI", TextStyle::default()).expect("outlined");
        assert_eq!(outlined.width(), red.width() + 2);
    }

    #[test]
    fn unknown_escapes_are_not_drawn() {
        let Some(fonts) = system() else { return };
        let plain = fonts.render("AB", TextStyle::default()).expect("plain");
        let escaped = fonts.render("A\\ax[3]\\.B", TextStyle::default()).expect("escaped");
        assert_eq!(escaped.width(), plain.width());
    }

    #[test]
    fn empty_fonts_or_text_draw_nothing() {
        assert!(Fonts::empty().render("A", TextStyle::default()).is_none());
        let Some(fonts) = system() else { return };
        assert!(fonts.render("", TextStyle::default()).is_none());
    }

    #[test]
    fn reference_game_font_loads_from_game_folder() {
        let Ok(root) = std::env::var("WOLF_TEST_EXTRACTED") else { return };
        let fonts = Fonts::load(&[Path::new(&root)], "黒薔薇シンデレラ");
        let path = fonts.primary_path().expect("font file");
        assert!(path.ends_with("kurobara-cinderella.ttf"), "{path:?}");
        assert!(fonts.render("タイトル", TextStyle::default()).is_some());
    }
}
