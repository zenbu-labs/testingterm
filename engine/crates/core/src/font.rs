use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use ab_glyph::{Font, FontArc, GlyphId, PxScale, ScaleFont};
use unicode_normalization::UnicodeNormalization;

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
    ("/System/Library/Fonts/Apple Color Emoji.ttc", 0),
];
#[cfg(not(target_os = "macos"))]
const FALLBACKS: &[(&str, u32)] = &[
    ("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 0),
    ("/usr/share/fonts/TTF/DejaVuSansMono.ttf", 0),
    ("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", 0),
    ("/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf", 0),
    ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
    ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0),
    ("/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf", 0),
    ("/usr/share/fonts/noto/NotoColorEmoji.ttf", 0),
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
    pub color: Option<Vec<u8>>,
}

impl Glyph {
    fn empty() -> Glyph {
        Glyph { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new(), color: None }
    }
}

pub struct Fonts {
    faces: [FontArc; 4],
    fallbacks: Vec<Option<FontArc>>,
    loaded: usize,
    pub size: f32,
    pub metrics: Metrics,
    cache: HashMap<(String, u8, bool), Glyph>,
}

fn file(path: &str) -> Option<&'static [u8]> {
    static FILES: OnceLock<Mutex<HashMap<String, Option<&'static [u8]>>>> = OnceLock::new();
    let mut files = FILES.get_or_init(Default::default).lock().ok()?;
    *files.entry(path.to_string()).or_insert_with(|| std::fs::read(path).ok().map(|bytes| &*Box::leak(bytes.into_boxed_slice())))
}

fn system_font(path: &str, index: u32) -> Option<FontArc> {
    ab_glyph::FontRef::try_from_slice_and_index(file(path)?, index).ok().map(FontArc::new)
}

fn emoji_like(text: &str) -> bool {
    text.chars().any(|c| matches!(c as u32, 0xfe0f | 0x200d | 0x1f1e6..=0x1f1ff | 0x1f3fb..=0x1f3ff | 0x20e3))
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
            fallbacks: Vec::new(),
            loaded: 0,
            size,
            metrics,
            cache: HashMap::new(),
        }
    }

    fn find(&mut self, c: char, style: u8) -> Option<(FontArc, GlyphId)> {
        let primary = &self.faces[style as usize & 3];
        match primary.glyph_id(c) {
            GlyphId(0) => {}
            id => return Some((primary.clone(), id)),
        }
        let mut index = 0;
        loop {
            if index == self.fallbacks.len() {
                if self.loaded == FALLBACKS.len() {
                    return None;
                }
                let (path, collection) = FALLBACKS[self.loaded];
                self.loaded += 1;
                self.fallbacks.push(system_font(path, collection));
            }
            if let Some(font) = &self.fallbacks[index] {
                match font.glyph_id(c) {
                    GlyphId(0) => {}
                    id => return Some((font.clone(), id)),
                }
            }
            index += 1;
        }
    }

    pub fn glyph(&mut self, text: &str, style: u8, wide: bool) -> &Glyph {
        let key = (text.to_string(), style, wide);
        if !self.cache.contains_key(&key) {
            let glyph = self.rasterize(text, style, wide);
            self.cache.insert(key.clone(), glyph);
        }
        &self.cache[&key]
    }

    fn shape_emoji(&self, text: &str) -> Option<(FontArc, GlyphId)> {
        let (path, index) = FALLBACKS.iter().find(|(path, _)| path.contains("Emoji"))?;
        let bytes = file(path)?;
        let face = rustybuzz::Face::from_slice(bytes, *index)?;
        let mut buffer = rustybuzz::UnicodeBuffer::new();
        buffer.push_str(text);
        let shaped = rustybuzz::shape(&face, &[], buffer);
        let infos = shaped.glyph_infos();
        let positions = shaped.glyph_positions();
        let visible: Vec<u32> = infos.iter().zip(positions).filter(|(_, p)| p.x_advance > 0).map(|(i, _)| i.glyph_id).collect();
        let glyph = match visible.as_slice() {
            [one] => *one,
            _ => return None,
        };
        if glyph == 0 {
            return None;
        }
        Some((system_font(path, *index)?, GlyphId(glyph as u16)))
    }

    fn rasterize(&mut self, text: &str, style: u8, wide: bool) -> Glyph {
        if emoji_like(text) {
            let cell_width = self.metrics.width as f32 * if wide { 2.0 } else { 1.0 };
            if let Some((font, id)) = self.shape_emoji(text) {
                if let Some(glyph) = self.color_glyph(&font, id, cell_width) {
                    return glyph;
                }
            }
        }
        let composed: Vec<char> = text.nfc().filter(|c| *c != '\u{fe0f}' && *c != '\u{200d}').collect();
        let Some(&base) = composed.first() else { return Glyph::empty() };
        let Some((font, id)) = self.find(base, style) else { return self.missing(wide) };
        let cell_width = self.metrics.width as f32 * if wide { 2.0 } else { 1.0 };
        if let Some(glyph) = self.color_glyph(&font, id, cell_width) {
            return glyph;
        }
        let mut scale = scale_for(&font, self.size);
        let advance = font.as_scaled(scale).h_advance(id);
        if advance > cell_width * 1.05 && advance > 0.0 {
            let shrink = cell_width / advance;
            scale = PxScale { x: scale.x * shrink, y: scale.y * shrink };
        }
        let base_advance = font.as_scaled(scale).h_advance(id);
        let offset_x = ((cell_width - base_advance) / 2.0).max(0.0);
        let mut parts = vec![(font.clone(), id.with_scale_and_position(scale, ab_glyph::point(offset_x, self.metrics.baseline)))];
        for &mark in &composed[1..] {
            if let Some((mark_font, mark_id)) = self.find(mark, style) {
                let mark_scale = scale_for(&mark_font, self.size);
                let mark_advance = mark_font.as_scaled(mark_scale).h_advance(mark_id);
                let x = if mark_advance <= 0.5 { offset_x + base_advance } else { offset_x };
                parts.push((mark_font, mark_id.with_scale_and_position(mark_scale, ab_glyph::point(x, self.metrics.baseline))));
            }
        }
        let outlines: Vec<_> = parts.into_iter().filter_map(|(font, glyph)| font.outline_glyph(glyph)).collect();
        if outlines.is_empty() {
            return Glyph::empty();
        }
        let min_x = outlines.iter().map(|o| o.px_bounds().min.x.floor() as i32).min().unwrap();
        let min_y = outlines.iter().map(|o| o.px_bounds().min.y.floor() as i32).min().unwrap();
        let max_x = outlines.iter().map(|o| o.px_bounds().max.x.ceil() as i32).max().unwrap();
        let max_y = outlines.iter().map(|o| o.px_bounds().max.y.ceil() as i32).max().unwrap();
        let width = (max_x - min_x).max(0) as usize;
        let height = (max_y - min_y).max(0) as usize;
        let mut coverage = vec![0u8; width * height];
        for outline in &outlines {
            let bounds = outline.px_bounds();
            let dx = bounds.min.x.floor() as i32 - min_x;
            let dy = bounds.min.y.floor() as i32 - min_y;
            outline.draw(|x, y, value| {
                let (px, py) = (x as i32 + dx, y as i32 + dy);
                if px >= 0 && py >= 0 && (px as usize) < width && (py as usize) < height {
                    let slot = &mut coverage[py as usize * width + px as usize];
                    *slot = (*slot).max((value.clamp(0.0, 1.0) * 255.0).round() as u8);
                }
            });
        }
        Glyph { width, height, left: min_x, top: min_y, coverage, color: None }
    }

    fn color_glyph(&self, font: &FontArc, id: GlyphId, cell_width: f32) -> Option<Glyph> {
        let image = font.glyph_raster_image2(id, (self.metrics.height as f32 * 1.2) as u16)?;
        if !matches!(image.format, ab_glyph::GlyphImageFormat::Png) {
            return None;
        }
        let mut decoder = png::Decoder::new(std::io::Cursor::new(image.data));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().ok()?;
        let mut buffer = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buffer).ok()?;
        let channels = match info.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            _ => return None,
        };
        let target_h = self.metrics.height as f32 * 0.92;
        let ratio = (target_h / info.height as f32).min(cell_width / info.width as f32);
        let w = ((info.width as f32 * ratio).round() as usize).max(1);
        let h = ((info.height as f32 * ratio).round() as usize).max(1);
        let mut color = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let sx = ((x as f32 + 0.5) / ratio) as usize;
                let sy = ((y as f32 + 0.5) / ratio) as usize;
                let i = (sy.min(info.height as usize - 1) * info.width as usize + sx.min(info.width as usize - 1)) * channels;
                let o = (y * w + x) * 4;
                color[o..o + 3].copy_from_slice(&buffer[i..i + 3]);
                color[o + 3] = if channels == 4 { buffer[i + 3] } else { 255 };
            }
        }
        let left = ((cell_width - w as f32) / 2.0).round() as i32;
        let top = ((self.metrics.height as f32 - h as f32) / 2.0).round() as i32;
        Some(Glyph { width: w, height: h, left, top, coverage: Vec::new(), color: Some(color) })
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
        Glyph { width: w, height: h, left: inset as i32, top: (inset * 2) as i32, coverage, color: None }
    }
}
