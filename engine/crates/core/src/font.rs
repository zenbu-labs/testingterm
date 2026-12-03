use std::collections::HashMap;

use ab_glyph::{Font, FontArc, GlyphId, PxScale, ScaleFont};

static REGULAR: &[u8] = include_bytes!("../../../fonts/JetBrainsMono-Regular.ttf");
static BOLD: &[u8] = include_bytes!("../../../fonts/JetBrainsMono-Bold.ttf");
static ITALIC: &[u8] = include_bytes!("../../../fonts/JetBrainsMono-Italic.ttf");
static BOLD_ITALIC: &[u8] = include_bytes!("../../../fonts/JetBrainsMono-BoldItalic.ttf");

#[cfg(target_os = "macos")]
const FALLBACKS: &[(&str, u32)] = &[
    ("/System/Library/Fonts/Menlo.ttc", 0),
    ("/System/Library/Fonts/Apple Symbols.ttf", 0),
    ("/System/Library/Fonts/Supplemental/Arial Unicode.ttf", 0),
    ("/System/Library/Fonts/Hiragino Sans GB.ttc", 0),
];
#[cfg(not(target_os = "macos"))]
const FALLBACKS: &[(&str, u32)] = &[
    ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 0),
    ("/usr/share/fonts/TTF/DejaVuSansMono.ttf", 0),
    ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
    ("/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf", 0),
    ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
    ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0),
];

#[derive(Debug, Clone, Copy)]
pub struct Metrics {
    pub width: u32,
    pub height: u32,
    pub baseline: f32,
}

pub struct Glyph {
    pub width: usize,
    pub height: usize,
    pub left: i32,
    pub top: i32,
    pub coverage: Vec<u8>,
}

pub struct Fonts {
    faces: [FontArc; 4],
    fallbacks: Option<Vec<FontArc>>,
    size: f32,
    pub metrics: Metrics,
    cache: HashMap<(char, u8, bool), Glyph>,
}

fn face(bytes: &'static [u8]) -> FontArc {
    FontArc::try_from_slice(bytes).expect("bundled font")
}

fn scale_for(font: &FontArc, size: f32) -> PxScale {
    let units = font.units_per_em().unwrap_or(1000.0);
    PxScale::from(size * font.height_unscaled() / units)
}

impl Fonts {
    pub fn new(size: f32) -> Fonts {
        let regular = face(REGULAR);
        let scaled = regular.as_scaled(scale_for(&regular, size));
        let advance = scaled.h_advance(regular.glyph_id('M'));
        let height = (scaled.ascent() - scaled.descent() + scaled.line_gap()).round().max(1.0);
        let metrics = Metrics {
            width: advance.round().max(1.0) as u32,
            height: height as u32,
            baseline: (scaled.ascent() + scaled.line_gap() / 2.0).round(),
        };
        Fonts {
            faces: [regular, face(BOLD), face(ITALIC), face(BOLD_ITALIC)],
            fallbacks: None,
            size,
            metrics,
            cache: HashMap::new(),
        }
    }

    fn fallbacks(&mut self) -> &[FontArc] {
        self.fallbacks.get_or_insert_with(|| {
            FALLBACKS
                .iter()
                .filter_map(|(path, index)| {
                    let bytes = std::fs::read(path).ok()?;
                    ab_glyph::FontVec::try_from_vec_and_index(bytes, *index).ok().map(FontArc::new)
                })
                .collect()
        })
    }

    pub fn glyph(&mut self, c: char, style: u8, wide: bool) -> &Glyph {
        if !self.cache.contains_key(&(c, style, wide)) {
            let glyph = self.rasterize(c, style, wide);
            self.cache.insert((c, style, wide), glyph);
        }
        &self.cache[&(c, style, wide)]
    }

    fn rasterize(&mut self, c: char, style: u8, wide: bool) -> Glyph {
        let primary = self.faces[style as usize & 3].clone();
        let found: Option<(FontArc, GlyphId)> = match primary.glyph_id(c) {
            GlyphId(0) => self.fallbacks().iter().find_map(|f| match f.glyph_id(c) {
                GlyphId(0) => None,
                id => Some((f.clone(), id)),
            }),
            id => Some((primary.clone(), id)),
        };
        let Some((font, id)) = found else {
            return self.missing(wide);
        };
        let mut scale = scale_for(&font, self.size);
        let cell_width = self.metrics.width as f32 * if wide { 2.0 } else { 1.0 };
        let advance = font.as_scaled(scale).h_advance(id);
        if advance > cell_width * 1.05 && advance > 0.0 {
            let shrink = cell_width / advance;
            scale = PxScale { x: scale.x * shrink, y: scale.y * shrink };
        }
        let scaled = font.as_scaled(scale);
        let offset_x = ((cell_width - scaled.h_advance(id)) / 2.0).max(0.0);
        let glyph = id.with_scale_and_position(scale, ab_glyph::point(offset_x, self.metrics.baseline));
        let Some(outline) = font.outline_glyph(glyph) else {
            return Glyph { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new() };
        };
        let bounds = outline.px_bounds();
        let width = bounds.width().ceil() as usize;
        let height = bounds.height().ceil() as usize;
        let mut coverage = vec![0u8; width * height];
        outline.draw(|x, y, value| {
            let index = y as usize * width + x as usize;
            if index < coverage.len() {
                coverage[index] = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        Glyph { width, height, left: bounds.min.x.floor() as i32, top: bounds.min.y.floor() as i32, coverage }
    }

    fn missing(&self, wide: bool) -> Glyph {
        let width = (self.metrics.width * if wide { 2 } else { 1 }) as usize;
        let height = self.metrics.height as usize;
        let inset = (width / 6).max(1);
        let (w, h) = (width.saturating_sub(2 * inset).max(1), height.saturating_sub(4 * inset).max(1));
        let mut coverage = vec![0u8; w * h];
        for y in 0..h {
            for x in 0..w {
                if x == 0 || y == 0 || x == w - 1 || y == h - 1 {
                    coverage[y * w + x] = 160;
                }
            }
        }
        Glyph { width: w, height: h, left: inset as i32, top: (inset * 2) as i32, coverage }
    }
}
