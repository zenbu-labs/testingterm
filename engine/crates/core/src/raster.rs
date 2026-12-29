use std::sync::Arc;

use crate::config::Rgb;
use crate::font::{Fonts, Metrics};
use crate::screen::{Composition, CursorShape, Screen};

#[derive(Clone, PartialEq)]
pub struct Image {
    pub pixels: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub source: (u32, u32, u32, u32),
    pub dest: (i32, i32, u32, u32),
    pub clip: Option<(i32, i32, u32, u32)>,
    pub z: i32,
}

#[derive(Clone, PartialEq)]
pub struct Overlay {
    pub pointer: Option<(f32, f32)>,
    pub pressed: bool,
    pub ripple: Option<(f32, f32, f32)>,
    pub caption: Option<Caption>,
    pub dialog: Option<DialogView>,
}

// A file dialog drawn over the terminal: a macOS sheet for osascript, a GTK dialog for zenity and kdialog.
#[derive(Clone, PartialEq)]
pub struct DialogView {
    pub mac: bool,
    pub dark: bool,
    pub title: String,
    pub accept: &'static str,
    pub path: Vec<String>,
    pub places: Vec<(String, bool)>,
    // (name, is a folder, can be chosen)
    pub entries: Arc<Vec<(String, bool, bool)>>,
    pub selected: Vec<usize>,
    // Some(true) while the accept button is pressed, Some(false) for Cancel.
    pub pressed: Option<bool>,
}

#[derive(Clone, PartialEq)]
pub struct Caption {
    label: Vec<(String, usize)>,
    text: Vec<(String, usize)>,
    cut: bool,
}

const CAPTION_MAX_CELLS: usize = 48;
const CAPTION_KEPT_CLUSTERS: usize = 4 * CAPTION_MAX_CELLS;

impl Caption {
    pub fn new(label: &str, text: &str) -> Caption {
        let visible = |c: char| match c {
            '\n' | '\r' => '⏎',
            '\t' => '⇥',
            '\x1b' => '⎋',
            '\x7f' => '␡',
            c if (c as u32) < 0x20 => char::from_u32(0x2400 + c as u32).unwrap_or(c),
            c => c,
        };
        let (text, cut) = clusters(text.chars().map(visible), CAPTION_KEPT_CLUSTERS);
        Caption { label: clusters(label.chars(), usize::MAX).0, text, cut }
    }

    #[cfg(test)]
    pub fn shown(&self) -> String {
        self.label.iter().chain(&self.text).map(|(c, _)| c.as_str()).collect()
    }
}

// The last `keep` grapheme clusters with their width in cells, and whether any were dropped.
fn clusters(text: impl Iterator<Item = char>, keep: usize) -> (Vec<(String, usize)>, bool) {
    let codepoints: Vec<u32> = text.map(|c| c as u32).collect();
    let mut kept = std::collections::VecDeque::new();
    let mut cut = false;
    let mut i = 0;
    while i < codepoints.len() {
        let (consumed, width) = ghostty_vt::unicode_grapheme_width(&codepoints[i..]);
        let consumed = consumed.max(1);
        if kept.len() == keep {
            kept.pop_front();
            cut = true;
        }
        kept.push_back((codepoints[i..i + consumed].iter().filter_map(|c| char::from_u32(*c)).collect(), width as usize));
        i += consumed;
    }
    (kept.into(), cut)
}

fn tail_start<'a>(mut clusters: impl DoubleEndedIterator<Item = &'a (String, usize)> + ExactSizeIterator, room: usize) -> usize {
    let mut used = 0;
    clusters.rposition(|(_, w)| {
        used += w;
        used > room
    }).map_or(0, |i| i + 1)
}

// Like a key-cast overlay, a caption that doesn't fit keeps its latest text and drops its start behind "…".
fn fit_caption(caption: &Caption, max: usize) -> Vec<&(String, usize)> {
    static ELLIPSIS: std::sync::LazyLock<(String, usize)> = std::sync::LazyLock::new(|| ("…".to_string(), 1));
    let width = |c: &[(String, usize)]| c.iter().map(|(_, w)| w).sum::<usize>();
    let (label, text) = (&caption.label, &caption.text);
    let (label_w, last_w) = (width(label), text.last().map_or(0, |(_, w)| *w));
    if !caption.cut && label_w + width(text) <= max {
        label.iter().chain(text).collect()
    } else if label_w + 1 + last_w <= max {
        label.iter().chain([&*ELLIPSIS]).chain(&text[tail_start(text.iter(), max - label_w - 1)..]).collect()
    } else {
        let all: Vec<&(String, usize)> = label.iter().chain(text).collect();
        match tail_start(all.iter().copied(), max.saturating_sub(1)) {
            start if start == all.len() => all[tail_start(all.iter().copied(), max)..].to_vec(),
            start => [&*ELLIPSIS].into_iter().chain(all[start..].iter().copied()).collect(),
        }
    }
}

// Kitty unicode placeholder: marks where an image goes; terminals with kitty graphics draw it blank.
const KITTY_PLACEHOLDER: char = '\u{10EEEE}';

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    // For the space around a frame that is smaller than its video or window.
    pub background: Rgb,
}

impl Frame {
    fn new(width: u32, height: u32, color: Rgb) -> Frame {
        let pixels = [color.r, color.g, color.b, 255].repeat((width * height) as usize);
        Frame { width, height, pixels, background: color }
    }

    fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, color: Rgb, alpha: f32) {
        let x0 = x.max(0) as u32;
        let y0 = y.max(0) as u32;
        let x1 = ((x + w).max(0) as u32).min(self.width);
        let y1 = ((y + h).max(0) as u32).min(self.height);
        for py in y0..y1 {
            for px in x0..x1 {
                self.blend(px, py, color, alpha);
            }
        }
    }

    #[inline]
    fn blend(&mut self, x: u32, y: u32, color: Rgb, alpha: f32) {
        let i = ((y * self.width + x) * 4) as usize;
        let p = &mut self.pixels[i..i + 3];
        if alpha >= 1.0 {
            p[0] = color.r;
            p[1] = color.g;
            p[2] = color.b;
            return;
        }
        let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * alpha) as u8;
        p[0] = mix(p[0], color.r);
        p[1] = mix(p[1], color.g);
        p[2] = mix(p[2], color.b);
    }

    fn mask(&mut self, x: i32, y: i32, width: usize, height: usize, coverage: &[u8], color: Rgb) {
        for gy in 0..height {
            let py = y + gy as i32;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            for gx in 0..width {
                let px = x + gx as i32;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                let a = coverage[gy * width + gx];
                if a > 0 {
                    self.blend(px as u32, py as u32, color, a as f32 / 255.0);
                }
            }
        }
    }

    fn rgba(&mut self, x: i32, y: i32, width: usize, height: usize, rgba: &[u8]) {
        for gy in 0..height {
            let py = y + gy as i32;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            for gx in 0..width {
                let px = x + gx as i32;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
                let i = (gy * width + gx) * 4;
                let alpha = rgba[i + 3];
                if alpha > 0 {
                    self.blend(px as u32, py as u32, Rgb::new(rgba[i], rgba[i + 1], rgba[i + 2]), alpha as f32 / 255.0);
                }
            }
        }
    }

    fn arc(&mut self, cx: f32, cy: f32, radius: f32, quadrant: (f32, f32), thickness: f32, color: Rgb) {
        let r = radius.ceil() as i32 + thickness.ceil() as i32;
        for oy in -r..=r {
            for ox in -r..=r {
                let (dx, dy) = (ox as f32 + 0.5, oy as f32 + 0.5);
                if dx * quadrant.0 < -0.5 || dy * quadrant.1 < -0.5 {
                    continue;
                }
                let (px, py) = (cx as i32 + ox, cy as i32 + oy);
                if px < 0 || py < 0 || px >= self.width as i32 || py >= self.height as i32 {
                    continue;
                }
                let d = (dx * dx + dy * dy).sqrt();
                let coverage = ((thickness / 2.0) - (d - radius).abs() + 0.5).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend(px as u32, py as u32, color, coverage);
                }
            }
        }
    }

    fn image(&mut self, image: &Image) {
        let (sx, sy, sw, sh) = image.source;
        let (dx, dy, dw, dh) = image.dest;
        if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
            return;
        }
        let channels = if image.pixels.len() as u32 >= image.width * image.height * 4 { 4 } else { 3 };
        let (cx, cy, cw, ch) = image.clip.unwrap_or((dx, dy, dw, dh));
        let rows = (cy - dy).max(-dy).max(0)..(cy + ch as i32 - dy).min(self.height as i32 - dy).min(dh as i32);
        let cols = (cx - dx).max(-dx).max(0)..(cx + cw as i32 - dx).min(self.width as i32 - dx).min(dw as i32);
        if rows.is_empty() || cols.is_empty() {
            return;
        }
        let unscaled = (sw, sh) == (dw, dh) && sx + cols.end as u32 <= image.width;
        for oy in rows {
            let py = dy + oy;
            let iy = (sy + (oy as u32 * sh) / dh).min(image.height.saturating_sub(1));
            if unscaled {
                let start = ((iy * image.width + sx + cols.start as u32) * channels) as usize;
                if let Some(row) = image.pixels.get(start..start + cols.len() * channels as usize) {
                    self.image_row((dx + cols.start) as u32, py as u32, row, channels as usize);
                    continue;
                }
            }
            for ox in cols.clone() {
                let px = dx + ox;
                let ix = (sx + (ox as u32 * sw) / dw).min(image.width.saturating_sub(1));
                let i = ((iy * image.width + ix) * channels) as usize;
                let Some(src) = image.pixels.get(i..i + channels as usize) else { continue };
                let alpha = if channels == 4 { src[3] as f32 / 255.0 } else { 1.0 };
                if alpha > 0.0 {
                    self.blend(px as u32, py as u32, Rgb::new(src[0], src[1], src[2]), alpha);
                }
            }
        }
    }

    fn image_row(&mut self, x: u32, y: u32, row: &[u8], channels: usize) {
        let start = ((y * self.width + x) * 4) as usize;
        let target = &mut self.pixels[start..start + row.len() / channels * 4];
        if channels == 3 {
            for (to, from) in target.chunks_exact_mut(4).zip(row.chunks_exact(3)) {
                to[..3].copy_from_slice(from);
            }
        } else if row.chunks_exact(4).fold(255, |alphas, pixel| alphas & pixel[3]) == 255 {
            target.copy_from_slice(row);
        } else {
            for (px, from) in (x..).zip(row.chunks_exact(4)) {
                if from[3] > 0 {
                    self.blend(px, y, Rgb::new(from[0], from[1], from[2]), from[3] as f32 / 255.0);
                }
            }
        }
    }

    fn rounded(&mut self, x: i32, y: i32, w: i32, h: i32, radius: f32, color: Rgb, alpha: f32) {
        let r = radius.min(w as f32 / 2.0).min(h as f32 / 2.0).max(0.0);
        for py in y.max(0)..(y + h).min(self.height as i32) {
            for px in x.max(0)..(x + w).min(self.width as i32) {
                let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
                let (cx, cy) = (fx.clamp(x as f32 + r, (x + w) as f32 - r), fy.clamp(y as f32 + r, (y + h) as f32 - r));
                let coverage = (r - ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() + 0.5).clamp(0.0, 1.0);
                if coverage > 0.0 {
                    self.blend(px as u32, py as u32, color, alpha * coverage);
                }
            }
        }
    }

    fn circle(&mut self, cx: f32, cy: f32, radius: f32, thickness: Option<f32>, color: Rgb, alpha: f32) {
        let r = radius.ceil() as i32 + 1;
        for oy in -r..=r {
            for ox in -r..=r {
                let (px, py) = (cx as i32 + ox, cy as i32 + oy);
                if px < 0 || py < 0 || px >= self.width as i32 || py >= self.height as i32 {
                    continue;
                }
                let d = ((px as f32 + 0.5 - cx).powi(2) + (py as f32 + 0.5 - cy).powi(2)).sqrt();
                let coverage = match thickness {
                    None => (radius - d + 0.5).clamp(0.0, 1.0),
                    Some(t) => ((t / 2.0) - (d - radius).abs() + 0.5).clamp(0.0, 1.0),
                };
                if coverage > 0.0 {
                    self.blend(px as u32, py as u32, color, coverage * alpha);
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    font_px: f32,
    padding: u32,
    scale: f32,
    blank_kitty_placeholders: bool,
    window: Option<(u32, u32)>,
    title_bar: Option<TitleBar>,
}

// Keeps the size it had at launch, so a zoom leaves the bar and the size of every image alone.
#[derive(Clone, Copy, PartialEq)]
struct TitleBar {
    height: u32,
    font_px: f32,
}

pub struct Painter {
    fonts: Option<Fonts>,
    font_px: f32,
    pub padding: u32,
    pub scale: f32,
    pub blank_kitty_placeholders: bool,
    pub window: Option<(u32, u32)>,
    title_bar: Option<TitleBar>,
    // Only used while the grid has another font size than the bar.
    title_fonts: Option<Fonts>,
}

impl Painter {
    pub fn new(font_size: f32, scale: f32, padding: u32) -> Painter {
        Painter { fonts: None, font_px: font_size * scale, padding: (padding as f32 * scale).round() as u32, scale, blank_kitty_placeholders: false, window: None, title_bar: None, title_fonts: None }
    }

    pub fn add_title_bar(&mut self) {
        let height = self.metrics().height + 2 * (5.0 * self.scale).round() as u32;
        self.title_bar = Some(TitleBar { height, font_px: self.font_px });
    }

    pub fn title_bar_height(&self) -> u32 {
        self.title_bar.map_or(0, |bar| bar.height)
    }

    // Where the grid starts, below the title bar and the padding.
    pub fn top(&self) -> u32 {
        self.title_bar_height() + self.padding
    }

    // Lists every field, so a new one doesn't compile until video frames render with it too.
    pub fn style(&self) -> Style {
        let Painter { fonts: _, font_px, padding, scale, blank_kitty_placeholders, window, title_bar, title_fonts: _ } = *self;
        Style { font_px, padding, scale, blank_kitty_placeholders, window, title_bar }
    }

    pub fn with_style(style: Style) -> Painter {
        let Style { font_px, padding, scale, blank_kitty_placeholders, window, title_bar } = style;
        Painter { fonts: None, font_px, padding, scale, blank_kitty_placeholders, window, title_bar, title_fonts: None }
    }

    fn fonts(&mut self) -> &mut Fonts {
        let px = self.font_px;
        self.fonts.get_or_insert_with(|| Fonts::new(px))
    }

    pub fn metrics(&mut self) -> Metrics {
        self.fonts().metrics
    }

    pub fn fonts_at(&self, font_size: f32) -> Fonts {
        Fonts::new(font_size * self.scale)
    }

    pub fn use_fonts(&mut self, fonts: Fonts) {
        self.font_px = fonts.size;
        self.fonts = Some(fonts);
    }

    pub fn size(&mut self, cols: u16, rows: u16) -> (u32, u32) {
        if let Some(window) = self.window {
            return window;
        }
        let m = self.metrics();
        let w = cols as u32 * m.width + 2 * self.padding;
        let h = rows as u32 * m.height + 2 * self.padding + self.title_bar_height();
        (w + w % 2, h + h % 2)
    }

    pub fn render(&mut self, screen: &Screen, images: &[Image], overlay: Option<&Overlay>, show_cursor: bool, title: &str) -> Frame {
        let (width, height) = self.size(screen.cols, screen.rows);
        let (pad, top) = (self.padding as i32, self.top() as i32);
        let m = self.metrics();
        let (cw, ch) = (m.width as i32, m.height as i32);
        let mut frame = Frame::new(width, height, screen.background);
        let layer = |min: i32, max: i32| images.iter().filter(move |i| i.z >= min && i.z < max);
        const BELOW_BG: i32 = i32::MIN / 2;

        for image in layer(i32::MIN, BELOW_BG) {
            frame.image(image);
        }
        let colors = |cell: &crate::screen::Cell| {
            let mut fg = cell.fg.unwrap_or(screen.foreground);
            let mut bg = cell.bg;
            if cell.inverse {
                let swapped = bg.unwrap_or(screen.background);
                bg = Some(fg);
                fg = swapped;
            }
            if cell.faint {
                fg = fg.mix(bg.unwrap_or(screen.background), 0.5);
            }
            (fg, bg)
        };
        // Like Ghostty, the composition's cells are left out entirely (background, text and decorations) and drawn on their own.
        let composition = screen.composition.as_ref().filter(|c| !c.cells.is_empty());
        let composed = |col: u16, row: u16| composition.is_some_and(|c| c.covers(col, row));
        for row in 0..screen.rows {
            for col in 0..screen.cols {
                let cell = screen.cell(col, row);
                if let (_, Some(bg)) = colors(cell) {
                    for half in 0..if cell.wide { 2 } else { 1 } {
                        if !composed(col + half, row) {
                            frame.fill(pad + (col + half) as i32 * cw, top + row as i32 * ch, cw, ch, bg, 1.0);
                        }
                    }
                }
            }
        }
        for image in layer(BELOW_BG, 0) {
            frame.image(image);
        }
        let cursor = screen.cursor.filter(|c| c.visible && show_cursor && composition.is_none());
        let block = cursor.filter(|c| c.shape == CursorShape::Block);
        if let Some(c) = block {
            frame.fill(pad + c.col as i32 * cw, top + c.row as i32 * ch, cw, ch, screen.cursor_color, 1.0);
        }
        let thickness = ((ch as f32) / 16.0).round().max(1.0) as i32;
        for row in 0..screen.rows {
            for col in 0..screen.cols {
                let cell = screen.cell(col, row);
                if cell.spacer || composed(col, row) {
                    continue;
                }
                let (mut fg, bg) = colors(cell);
                if block.is_some_and(|c| c.col == col && c.row == row) {
                    fg = screen.cursor_text.unwrap_or(bg.unwrap_or(screen.background));
                }
                let x = pad + col as i32 * cw;
                let y = top + row as i32 * ch;
                let w = if cell.wide && !composed(col + 1, row) { 2 * cw } else { cw };
                if !cell.invisible {
                    if let Some(c) = cell.text.chars().next().filter(|c| *c != ' ' && !(*c == KITTY_PLACEHOLDER && self.blank_kitty_placeholders)) {
                        let single = cell.text.chars().nth(1).is_none();
                        if !(single && box_drawing(&mut frame, c, x, y, cw, ch, fg)) {
                            let style = cell.bold as u8 | (cell.italic as u8) << 1;
                            let glyph = self.fonts.as_mut().map(|f| f.glyph(&cell.text, style, cell.wide));
                            if let Some(glyph) = glyph {
                                match &glyph.color {
                                    Some(rgba) => frame.rgba(x + glyph.left, y + glyph.top, glyph.width, glyph.height, rgba),
                                    None => frame.mask(x + glyph.left, y + glyph.top, glyph.width, glyph.height, &glyph.coverage, fg),
                                }
                            }
                        }
                    }
                }
                let underline_y = y + m.baseline as i32 + thickness;
                match cell.underline {
                    0 => {}
                    2 => {
                        frame.fill(x, underline_y, w, thickness, fg, 1.0);
                        frame.fill(x, underline_y + 2 * thickness, w, thickness, fg, 1.0);
                    }
                    3 => {
                        let amplitude = (thickness as f32 * 1.5).max(1.5);
                        let period = cw as f32 / 1.0;
                        for px in 0..w {
                            let wave = (px as f32 / period * std::f32::consts::TAU).sin() * amplitude;
                            frame.fill(x + px, underline_y + amplitude.round() as i32 + wave.round() as i32, 1, thickness, fg, 1.0);
                        }
                    }
                    4 => {
                        let mut px = 0;
                        while px < w {
                            frame.fill(x + px, underline_y, thickness, thickness, fg, 1.0);
                            px += thickness * 2;
                        }
                    }
                    5 => {
                        let dash = (cw / 3).max(2);
                        let mut px = 0;
                        while px < w {
                            frame.fill(x + px, underline_y, dash.min(w - px), thickness, fg, 1.0);
                            px += dash * 2;
                        }
                    }
                    _ => frame.fill(x, underline_y, w, thickness, fg, 1.0),
                }
                if cell.overline {
                    frame.fill(x, y, w, thickness, fg, 1.0);
                }
                if cell.strike {
                    frame.fill(x, y + ch / 2, w, thickness, fg, 1.0);
                }
            }
        }
        if let Some(composition) = composition {
            self.composition(&mut frame, composition, screen, thickness);
        }
        if let Some(c) = cursor {
            let (x, y) = (pad + c.col as i32 * cw, top + c.row as i32 * ch);
            let t = (2 * thickness).max(2);
            match c.shape {
                CursorShape::Block => {}
                CursorShape::Bar => frame.fill(x, y, t, ch, screen.cursor_color, 1.0),
                CursorShape::Underline => frame.fill(x, y + ch - t, cw, t, screen.cursor_color, 1.0),
                CursorShape::Hollow => {
                    frame.fill(x, y, cw, t / 2, screen.cursor_color, 1.0);
                    frame.fill(x, y + ch - t / 2, cw, t / 2, screen.cursor_color, 1.0);
                    frame.fill(x, y, t / 2, ch, screen.cursor_color, 1.0);
                    frame.fill(x + cw - t / 2, y, t / 2, ch, screen.cursor_color, 1.0);
                }
            }
        }
        for image in layer(0, i32::MAX) {
            frame.image(image);
        }
        self.title_bar(&mut frame, screen, title);
        if let Some(overlay) = overlay {
            self.overlay(&mut frame, overlay);
        }
        frame
    }

    fn title_bar(&mut self, frame: &mut Frame, screen: &Screen, title: &str) {
        let Some(bar) = self.title_bar else { return };
        let (width, height, pad) = (frame.width as i32, bar.height as i32, self.padding as i32);
        frame.fill(0, 0, width, height, screen.background.mix(screen.foreground, 0.14), 1.0);
        let grid_px = std::mem::replace(&mut self.font_px, bar.font_px);
        let zoomed = grid_px != bar.font_px;
        if zoomed {
            std::mem::swap(&mut self.fonts, &mut self.title_fonts);
        }
        let y = (height - self.metrics().height as i32) / 2;
        self.label(frame, pad, y, width - 2 * pad, title, screen.foreground, false);
        if zoomed {
            std::mem::swap(&mut self.fonts, &mut self.title_fonts);
        }
        self.font_px = grid_px;
    }

    // Ghostty's addPreeditCell: regular glyphs in the default foreground, each cell underlined.
    fn composition(&mut self, frame: &mut Frame, composition: &Composition, screen: &Screen, thickness: i32) {
        let (pad, top) = (self.padding as i32, self.top() as i32);
        let m = self.metrics();
        let (cw, ch) = (m.width as i32, m.height as i32);
        let fg = screen.foreground;
        let y = top + composition.row as i32 * ch;
        let mut col = composition.col;
        for &(c, wide) in &composition.cells {
            let x = pad + col as i32 * cw;
            if !box_drawing(frame, c, x, y, cw, ch, fg) {
                let glyph = self.fonts().glyph(&c.to_string(), 0, wide);
                match &glyph.color {
                    Some(rgba) => frame.rgba(x + glyph.left, y + glyph.top, glyph.width, glyph.height, rgba),
                    None => frame.mask(x + glyph.left, y + glyph.top, glyph.width, glyph.height, &glyph.coverage, fg),
                }
            }
            let underlined = if wide && col + 1 < screen.cols { 2 } else { 1 };
            frame.fill(x, y + m.baseline as i32 + thickness, underlined * cw, thickness, fg, 1.0);
            col += if wide { 2 } else { 1 };
        }
    }

    fn overlay(&mut self, frame: &mut Frame, overlay: &Overlay) {
        let s = self.scale;
        let accent = Rgb::new(0x3b, 0x82, 0xf6);
        if let Some((x, y, progress)) = overlay.ripple {
            frame.circle(x, y, (6.0 + 18.0 * progress) * s, Some(2.0 * s), accent, 1.0 - progress);
        }
        if let Some((x, y)) = overlay.pointer {
            frame.circle(x, y, 7.0 * s, None, Rgb::new(255, 255, 255), 0.9);
            frame.circle(x, y, 7.0 * s, Some(1.5 * s), Rgb::new(20, 20, 24), 0.9);
            if overlay.pressed {
                frame.circle(x, y, 4.0 * s, None, accent, 1.0);
            }
        }
        // The dialog covers the pointer, like a window over the terminal; the caption stays on top.
        if let Some(dialog) = &overlay.dialog {
            self.dialog(frame, dialog);
        }
        if let Some(caption) = &overlay.caption {
            let m = self.metrics();
            let cw = m.width as i32;
            let pad_x = (10.0 * s) as i32;
            let pad_y = (5.0 * s) as i32;
            let margin = (12.0 * s) as i32;
            let room = (frame.width as i32 - 2 * margin - 2 * pad_x).max(0) / cw.max(1);
            let text = fit_caption(caption, CAPTION_MAX_CELLS.min(room as usize));
            let text_w = text.iter().map(|(_, w)| w).sum::<usize>() as i32 * cw;
            if text_w > 0 {
                let box_w = text_w + 2 * pad_x;
                let box_h = m.height as i32 + 2 * pad_y;
                let x = frame.width as i32 - box_w - margin;
                let y = (frame.height as i32 - box_h - margin).max(0);
                frame.fill(x, y, box_w, box_h, Rgb::new(24, 24, 28), 0.88);
                frame.fill(x, y, box_w, (1.0 * s) as i32, Rgb::new(80, 80, 90), 0.9);
                let fonts = self.fonts();
                let mut left = x + pad_x;
                for (cluster, cells) in text.into_iter().filter(|(_, w)| *w > 0) {
                    let glyph = fonts.glyph(cluster, 1, *cells == 2);
                    match &glyph.color {
                        Some(rgba) => frame.rgba(left + glyph.left, y + pad_y + glyph.top, glyph.width, glyph.height, rgba),
                        None => frame.mask(left + glyph.left, y + pad_y + glyph.top, glyph.width, glyph.height, &glyph.coverage, Rgb::new(245, 245, 247)),
                    }
                    left += *cells as i32 * cw;
                }
            }
        }
    }
}

struct Palette {
    window: Rgb,
    bar: Rgb,
    side: Rgb,
    text: Rgb,
    dim: Rgb,
    line: Rgb,
    accent: Rgb,
    button: Rgb,
    hover: Rgb,
}

impl Palette {
    fn of(dialog: &DialogView) -> Palette {
        let rgb = Rgb::new;
        match (dialog.mac, dialog.dark) {
            (true, true) => Palette { window: rgb(40, 40, 42), bar: rgb(40, 40, 42), side: rgb(52, 52, 55), text: rgb(235, 235, 238), dim: rgb(140, 140, 146), line: rgb(64, 64, 68), accent: rgb(10, 132, 255), button: rgb(92, 92, 97), hover: rgb(70, 70, 75) },
            (true, false) => Palette { window: rgb(246, 246, 246), bar: rgb(246, 246, 246), side: rgb(230, 230, 233), text: rgb(28, 28, 30), dim: rgb(128, 128, 134), line: rgb(214, 214, 218), accent: rgb(0, 122, 255), button: rgb(255, 255, 255), hover: rgb(214, 214, 219) },
            (false, true) => Palette { window: rgb(36, 36, 36), bar: rgb(48, 48, 48), side: rgb(42, 42, 42), text: rgb(238, 238, 238), dim: rgb(160, 160, 160), line: rgb(24, 24, 24), accent: rgb(53, 132, 228), button: rgb(72, 72, 72), hover: rgb(62, 62, 62) },
            (false, false) => Palette { window: rgb(250, 250, 250), bar: rgb(235, 235, 235), side: rgb(242, 242, 242), text: rgb(46, 52, 54), dim: rgb(120, 120, 120), line: rgb(214, 214, 214), accent: rgb(53, 132, 228), button: rgb(222, 222, 222), hover: rgb(222, 222, 222) },
        }
    }
}

impl Painter {
    // Draws `text` from (x, y), the top of a cell, cut with "…" to fit `room` pixels. Returns the width drawn.
    fn label(&mut self, frame: &mut Frame, x: i32, y: i32, room: i32, text: &str, color: Rgb, bold: bool) -> i32 {
        let cw = self.metrics().width as i32;
        let (all, _) = clusters(text.chars(), usize::MAX);
        let cells = (room / cw.max(1)).max(0) as usize;
        let total: usize = all.iter().map(|(_, w)| w).sum();
        let mut shown: Vec<(String, usize)> = Vec::new();
        if total <= cells {
            shown = all;
        } else if cells > 0 {
            let mut used = 0;
            for cluster in all {
                if used + cluster.1 > cells - 1 {
                    break;
                }
                used += cluster.1;
                shown.push(cluster);
            }
            shown.push(("…".into(), 1));
        }
        let fonts = self.fonts();
        let mut left = x;
        for (cluster, width) in shown.iter().filter(|(_, w)| *w > 0) {
            let glyph = fonts.glyph(cluster, bold as u8, *width == 2);
            match &glyph.color {
                Some(rgba) => frame.rgba(left + glyph.left, y + glyph.top, glyph.width, glyph.height, rgba),
                None => frame.mask(left + glyph.left, y + glyph.top, glyph.width, glyph.height, &glyph.coverage, color),
            }
            left += *width as i32 * cw;
        }
        left - x
    }

    fn text_width(&mut self, text: &str) -> i32 {
        clusters(text.chars(), usize::MAX).0.iter().map(|(_, w)| *w as i32).sum::<i32>() * self.metrics().width as i32
    }

    fn button(&mut self, frame: &mut Frame, right: i32, y: i32, text: &str, fill: Rgb, color: Rgb, pressed: bool, h: i32) -> i32 {
        let s = self.scale;
        let ch = self.metrics().height as i32;
        let w = self.text_width(text) + (28.0 * s) as i32;
        let fill = if pressed { fill.mix(Rgb::new(0, 0, 0), 0.3) } else { fill };
        frame.rounded(right - w, y, w, h, 6.0 * s, fill, 1.0);
        self.label(frame, right - w + (14.0 * s) as i32, y + (h - ch) / 2, w, text, color, false);
        w
    }

    fn icon(&self, frame: &mut Frame, x: i32, y: i32, size: i32, folder: bool, palette: &Palette) {
        let s = self.scale;
        if folder {
            let blue = Rgb::new(84, 166, 240);
            frame.rounded(x, y + size / 6, size * 2 / 5, size / 4, 2.0 * s, blue.mix(Rgb::new(0, 0, 0), 0.15), 1.0);
            frame.rounded(x, y + size / 4, size, size * 3 / 4, 2.0 * s, blue, 1.0);
        } else {
            frame.rounded(x + size / 8, y, size * 3 / 4, size, 2.0 * s, palette.dim, 1.0);
            frame.rounded(x + size / 8 + (1.0 * s) as i32, y + (1.0 * s) as i32, size * 3 / 4 - (2.0 * s) as i32, size - (2.0 * s) as i32, 1.5 * s, Rgb::new(250, 250, 250), 1.0);
        }
    }

    fn dialog(&mut self, frame: &mut Frame, dialog: &DialogView) {
        let s = self.scale;
        let m = self.metrics();
        let (cw, ch) = (m.width as i32, m.height as i32);
        let p = Palette::of(dialog);
        let below = self.title_bar_height() as i32;
        let (fw, fh) = (frame.width as i32, frame.height as i32 - below);
        let margin = (14.0 * s) as i32;
        let pad = (12.0 * s) as i32;
        let row = ch * 3 / 2;
        frame.fill(0, below, fw, fh, Rgb::new(0, 0, 0), 0.3);
        // Room is kept below it for the caption of the action that answers it.
        let caption_h = ch + (22.0 * s) as i32;
        let (w, h) = ((cw * 76).min(fw - 2 * margin), (row * 17).min(fh - 2 * margin - caption_h));
        let x = (fw - w) / 2;
        // A macOS sheet hangs from the top of the window; a GTK dialog sits in the middle.
        let y = below + if dialog.mac { margin } else { (fh - caption_h - h) / 2 };
        let radius = if dialog.mac { 10.0 } else { 12.0 } * s;
        frame.rounded(x, y + (4.0 * s) as i32, w, h, radius, Rgb::new(0, 0, 0), 0.35);
        frame.rounded(x, y, w, h, radius, p.window, 1.0);
        let side_w = w * 26 / 100;
        let button_h = ch + (10.0 * s) as i32;
        let (top, bottom) = if dialog.mac {
            frame.rounded(x, y, side_w, h, radius, p.side, 1.0);
            frame.fill(x + side_w - radius as i32, y, radius as i32, h, p.side, 1.0);
            let mut top = y + pad;
            if !dialog.title.is_empty() {
                self.label(frame, x + side_w + pad, top, w - side_w - 2 * pad, &dialog.title, p.text, true);
                top += row;
            }
            let search_w = (cw * 18).min((w - side_w) / 3);
            frame.rounded(x + w - pad - search_w, top - (3.0 * s) as i32, search_w, ch + (6.0 * s) as i32, 6.0 * s, p.hover, 1.0);
            self.label(frame, x + w - pad - search_w + pad, top, search_w - 2 * pad, "Search", p.dim, false);
            let arrows = self.label(frame, x + side_w + pad, top, cw * 4, "‹ ›", p.dim, false);
            self.label(frame, x + side_w + pad + arrows + cw, top, w - side_w - search_w - 4 * pad - arrows, dialog.path.last().map_or("/", String::as_str), p.text, true);
            top += row;
            frame.fill(x + side_w, top, w - side_w, s.max(1.0) as i32, p.line, 1.0);
            let bar_top = y + h - button_h - 2 * pad;
            frame.fill(x + side_w, bar_top, w - side_w, s.max(1.0) as i32, p.line, 1.0);
            let by = bar_top + pad;
            let right = x + w - pad;
            let accept = self.button(frame, right, by, dialog.accept, p.accent, Rgb::new(255, 255, 255), dialog.pressed == Some(true), button_h);
            self.button(frame, right - accept - pad, by, "Cancel", p.button, p.text, dialog.pressed == Some(false), button_h);
            (top + pad / 2, bar_top)
        } else {
            let bar_h = button_h + 2 * pad;
            frame.rounded(x, y, w, bar_h + radius as i32, radius, p.bar, 1.0);
            frame.fill(x, y + bar_h, w, radius as i32 + 1, p.window, 1.0);
            frame.fill(x, y + bar_h, w, s.max(1.0) as i32, p.line, 1.0);
            let cancel_w = self.text_width("Cancel") + (28.0 * s) as i32;
            self.button(frame, x + pad + cancel_w, y + pad, "Cancel", p.button, p.text, dialog.pressed == Some(false), button_h);
            let accept_w = self.button(frame, x + w - pad, y + pad, dialog.accept, p.accent, Rgb::new(255, 255, 255), dialog.pressed == Some(true), button_h);
            let title_room = w - 2 * pad - cancel_w.max(accept_w) * 2;
            let title_w = self.text_width(&dialog.title).min(title_room);
            self.label(frame, x + (w - title_w) / 2, y + pad + (button_h - ch) / 2, title_room, &dialog.title, p.text, true);
            frame.fill(x, y + bar_h, side_w, h - bar_h - radius as i32, p.side, 1.0);
            frame.rounded(x, y + h - 2 * radius as i32, side_w, 2 * radius as i32, radius, p.side, 1.0);
            frame.fill(x + side_w / 2, y + h - 2 * radius as i32, side_w / 2, 2 * radius as i32, p.side, 1.0);
            frame.fill(x + side_w, y + bar_h, s.max(1.0) as i32, h - bar_h, p.line, 1.0);
            let mut left = x + side_w + pad;
            let crumb_y = y + bar_h + pad;
            let last = dialog.path.len().saturating_sub(1);
            // The current folder first, then as many of its parents as fit before it.
            let room = x + w - pad - left;
            let mut used = self.text_width(&dialog.path[last]) + pad;
            let mut first = last;
            while first > 0 && used + self.text_width(&dialog.path[first - 1]) + 2 * pad + cw <= room {
                first -= 1;
                used += self.text_width(&dialog.path[first]) + 2 * pad + cw;
            }
            for (i, part) in dialog.path.iter().enumerate().skip(first) {
                let width = self.text_width(part).min(x + w - pad - left - pad);
                if width <= 0 {
                    break;
                }
                if i == last {
                    frame.rounded(left - pad / 2, crumb_y - (4.0 * s) as i32, width + pad, ch + (8.0 * s) as i32, 6.0 * s, p.button, 1.0);
                }
                self.label(frame, left, crumb_y, width, part, if i == last { p.text } else { p.dim }, i == last);
                left += width + pad;
                if i != last {
                    left += self.label(frame, left, crumb_y, cw, "›", p.dim, false) + pad;
                }
            }
            (crumb_y + row, y + h - pad)
        };
        let mut place_y = if dialog.mac { y + pad } else { y + button_h + 3 * pad };
        if dialog.mac {
            self.label(frame, x + pad, place_y, side_w - 2 * pad, "Favorites", p.dim, true);
            place_y += row;
        }
        for (name, current) in &dialog.places {
            if place_y + row > y + h - pad {
                break;
            }
            if *current {
                frame.rounded(x + pad / 2, place_y, side_w - pad, row, 5.0 * s, p.hover, 1.0);
            }
            self.label(frame, x + pad, place_y + (row - ch) / 2, side_w - 2 * pad, name, p.text, false);
            place_y += row;
        }
        let list_x = x + side_w + pad / 2;
        let list_w = w - side_w - pad;
        let rows = ((bottom - top) / row).max(0) as usize;
        let first = dialog.selected.first().copied().unwrap_or(0);
        let skip = if first >= rows { first + 1 - rows } else { 0 };
        for (i, (name, folder, enabled)) in dialog.entries.iter().enumerate().skip(skip).take(rows) {
            let ry = top + (i - skip) as i32 * row;
            let selected = dialog.selected.contains(&i);
            if selected {
                frame.rounded(list_x, ry, list_w, row, if dialog.mac { 5.0 * s } else { 0.0 }, p.accent, 1.0);
            }
            self.icon(frame, list_x + pad / 2, ry + (row - ch) / 2, ch, *folder, &p);
            let color = if selected { Rgb::new(255, 255, 255) } else if *enabled { p.text } else { p.dim };
            self.label(frame, list_x + pad / 2 + ch + pad / 2, ry + (row - ch) / 2, list_w - ch - 2 * pad, name, color, false);
        }
    }
}

fn box_drawing(frame: &mut Frame, c: char, x: i32, y: i32, w: i32, h: i32, color: Rgb) -> bool {
    let code = c as u32;
    if (0x2580..=0x259f).contains(&code) {
        return block_element(frame, code, x, y, w, h, color);
    }
    if !(0x2500..=0x257f).contains(&code) {
        return false;
    }
    if (0x256d..=0x2570).contains(&code) {
        let t = (h / 17).max(1);
        let r = (w.min(h) as f32 / 2.0).floor();
        let (cx, cy) = (x + w / 2 - t / 2, y + h / 2 - t / 2);
        let (fx, fy) = (cx as f32 + t as f32 / 2.0, cy as f32 + t as f32 / 2.0);
        let ri = r as i32;
        match code {
            0x256d => {
                frame.fill(cx, cy + ri, t, y + h - cy - ri, color, 1.0);
                frame.fill(cx + ri, cy, x + w - cx - ri, t, color, 1.0);
                frame.arc(fx + r, fy + r, r, (-1.0, -1.0), t as f32, color);
            }
            0x256e => {
                frame.fill(cx, cy + ri, t, y + h - cy - ri, color, 1.0);
                frame.fill(x, cy, cx - x - ri + t, t, color, 1.0);
                frame.arc(fx - r, fy + r, r, (1.0, -1.0), t as f32, color);
            }
            0x256f => {
                frame.fill(cx, y, t, cy - y - ri + t, color, 1.0);
                frame.fill(x, cy, cx - x - ri + t, t, color, 1.0);
                frame.arc(fx - r, fy - r, r, (1.0, 1.0), t as f32, color);
            }
            _ => {
                frame.fill(cx, y, t, cy - y - ri + t, color, 1.0);
                frame.fill(cx + ri, cy, x + w - cx - ri, t, color, 1.0);
                frame.arc(fx + r, fy - r, r, (-1.0, 1.0), t as f32, color);
            }
        }
        return true;
    }
    const L: u8 = 1;
    const H: u8 = 2;
    const D: u8 = 3;
    let arms: [u8; 4] = match code {
        0x2500 | 0x2504 | 0x2508 | 0x254c => [0, 0, L, L],
        0x2501 | 0x2505 | 0x2509 | 0x254d => [0, 0, H, H],
        0x2502 | 0x2506 | 0x250a | 0x254e => [L, L, 0, 0],
        0x2503 | 0x2507 | 0x250b | 0x254f => [H, H, 0, 0],
        0x250c => [0, L, 0, L],
        0x250f => [0, H, 0, H],
        0x2510 => [0, L, L, 0],
        0x2513 => [0, H, H, 0],
        0x2514 => [L, 0, 0, L],
        0x2517 => [H, 0, 0, H],
        0x2518 => [L, 0, L, 0],
        0x251b => [H, 0, H, 0],
        0x251c => [L, L, 0, L],
        0x2523 => [H, H, 0, H],
        0x2524 => [L, L, L, 0],
        0x252b => [H, H, H, 0],
        0x252c => [0, L, L, L],
        0x2533 => [0, H, H, H],
        0x2534 => [L, 0, L, L],
        0x253b => [H, 0, H, H],
        0x253c => [L, L, L, L],
        0x254b => [H, H, H, H],
        0x2550 => [0, 0, D, D],
        0x2551 => [D, D, 0, 0],
        0x2554 => [0, D, 0, D],
        0x2557 => [0, D, D, 0],
        0x255a => [D, 0, 0, D],
        0x255d => [D, 0, D, 0],
        0x2560 => [D, D, 0, D],
        0x2563 => [D, D, D, 0],
        0x2566 => [0, D, D, D],
        0x2569 => [D, 0, D, D],
        0x256c => [D, D, D, D],
        0x2574 => [0, 0, L, 0],
        0x2575 => [L, 0, 0, 0],
        0x2576 => [0, 0, 0, L],
        0x2577 => [0, L, 0, 0],
        _ => return false,
    };
    let light = (h / 17).max(1);
    let heavy = light * 2;
    let cx = x + w / 2;
    let cy = y + h / 2;
    let [up, down, left, right] = arms;
    let line_v = |frame: &mut Frame, weight: u8, y0: i32, y1: i32| match weight {
        L | H => {
            let t = if weight == L { light } else { heavy };
            frame.fill(cx - t / 2, y0, t, y1 - y0, color, 1.0);
        }
        D => {
            frame.fill(cx - 3 * light / 2, y0, light, y1 - y0, color, 1.0);
            frame.fill(cx + light / 2, y0, light, y1 - y0, color, 1.0);
        }
        _ => {}
    };
    let line_h = |frame: &mut Frame, weight: u8, x0: i32, x1: i32| match weight {
        L | H => {
            let t = if weight == L { light } else { heavy };
            frame.fill(x0, cy - t / 2, x1 - x0, t, color, 1.0);
        }
        D => {
            frame.fill(x0, cy - 3 * light / 2, x1 - x0, light, color, 1.0);
            frame.fill(x0, cy + light / 2, x1 - x0, light, color, 1.0);
        }
        _ => {}
    };
    let width_of = |weight: u8| match weight {
        L => light,
        H => heavy,
        D => 3 * light,
        _ => 0,
    };
    let tv = width_of(up.max(down));
    let th = width_of(left.max(right));
    let (top_of_h, bottom_of_h) = (cy - th / 2, cy - th / 2 + th);
    let (left_of_v, right_of_v) = (cx - tv / 2, cx - tv / 2 + tv);
    line_v(frame, up, y, if th > 0 { bottom_of_h } else { cy });
    line_v(frame, down, if th > 0 { top_of_h } else { cy }, y + h);
    line_h(frame, left, x, if tv > 0 { right_of_v } else { cx });
    line_h(frame, right, if tv > 0 { left_of_v } else { cx }, x + w);
    true
}

fn block_element(frame: &mut Frame, code: u32, x: i32, y: i32, w: i32, h: i32, color: Rgb) -> bool {
    let eighth_h = |n: i32| (h * n + 4) / 8;
    let eighth_w = |n: i32| (w * n + 4) / 8;
    match code {
        0x2580 => frame.fill(x, y, w, h / 2, color, 1.0),
        0x2581..=0x2588 => {
            let n = (code - 0x2580) as i32;
            frame.fill(x, y + h - eighth_h(n), w, eighth_h(n), color, 1.0);
        }
        0x2589..=0x258f => {
            let n = 8 - (code - 0x2588) as i32;
            frame.fill(x, y, eighth_w(n), h, color, 1.0);
        }
        0x2590 => frame.fill(x + w / 2, y, w - w / 2, h, color, 1.0),
        0x2591 => frame.fill(x, y, w, h, color, 0.25),
        0x2592 => frame.fill(x, y, w, h, color, 0.5),
        0x2593 => frame.fill(x, y, w, h, color, 0.75),
        0x2594 => frame.fill(x, y, w, eighth_h(1), color, 1.0),
        0x2595 => frame.fill(x + w - eighth_w(1), y, eighth_w(1), h, color, 1.0),
        0x2596..=0x259f => {
            let quads: [u8; 10] = [0b0010, 0b0001, 0b1000, 0b1011, 0b1001, 0b1110, 0b1101, 0b0100, 0b0110, 0b0111];
            let mask = quads[(code - 0x2596) as usize];
            let (hw, hh) = (w / 2, h / 2);
            if mask & 0b1000 != 0 {
                frame.fill(x, y, hw, hh, color, 1.0);
            }
            if mask & 0b0100 != 0 {
                frame.fill(x + hw, y, w - hw, hh, color, 1.0);
            }
            if mask & 0b0010 != 0 {
                frame.fill(x, y + hh, hw, h - hh, color, 1.0);
            }
            if mask & 0b0001 != 0 {
                frame.fill(x + hw, y + hh, w - hw, h - hh, color, 1.0);
            }
        }
        _ => return false,
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fit(label: &str, text: &str, max: usize) -> String {
        fit_caption(&Caption::new(label, text), max).into_iter().map(|(c, _)| c.as_str()).collect()
    }

    #[test]
    fn a_caption_that_does_not_fit_keeps_its_label_and_the_end_of_its_text() {
        assert_eq!(fit("type ", "hello", 10), "type hello");
        assert_eq!(fit("type ", "hello world", 10), "type …orld");
        assert_eq!(fit("", "ctrl+c Enter ×3", 9), "…Enter ×3");
        assert_eq!(fit("paste ", "1234 chars", 4), "…ars");
        assert_eq!(fit("type ", "abc", 0), "");
    }

    #[test]
    fn a_very_long_caption_keeps_only_its_end_and_always_shows_the_ellipsis() {
        let long = format!("{}{}", "a".repeat(1_000_000), "z".repeat(10));
        assert_eq!(Caption::new("type ", &long).text.len(), CAPTION_KEPT_CLUSTERS);
        assert_eq!(fit("type ", &long, 12), "type …zzzzzz");
        let flags = "🇯🇵".repeat(3 * CAPTION_KEPT_CLUSTERS + 1);
        assert_eq!(fit("", &flags, 9), "…🇯🇵🇯🇵🇯🇵🇯🇵");
    }

    #[test]
    fn control_characters_are_shown_as_symbols() {
        assert_eq!(Caption::new("type ", "a\tb\x1b[A\x03\n\r\x7f").shown(), "type a⇥b⎋[A␃⏎⏎␡");
    }

    #[test]
    fn wide_characters_take_two_cells_when_a_caption_is_fitted() {
        assert_eq!(fit("type ", "日本語のテキスト", 12), "type …キスト");
        assert_eq!(fit("type ", "日本語のテキスト", 11), "type …スト");
        assert_eq!(fit("type ", "git commit -m 確認", 7), "…m 確認");
        assert_eq!(fit("type ", "git commit -m 確認", 3), "…認");
        assert_eq!(fit("type ", "git commit -m 確認", 2), "認");
        assert_eq!(fit("type ", "git commit -m 確認", 8), "type …認");
    }

    #[test]
    fn combining_marks_stay_with_their_letter_when_a_caption_is_fitted() {
        assert_eq!(fit("type ", "cafe\u{301}", 20), "type cafe\u{301}");
        assert_eq!(fit("type ", "a long cafe\u{301}", 9), "type …afe\u{301}");
    }

    #[test]
    fn an_unscaled_image_draws_the_same_pixels_row_by_row_as_one_by_one() {
        let (width, height) = (9u32, 7u32);
        let one_by_one = |image: &Image, channels: usize, frame: &mut Frame| {
            let (sx, sy, sw, sh) = image.source;
            let (dx, dy, _, _) = image.dest;
            let (cx, cy, cw, ch) = image.clip.unwrap_or((dx, dy, sw, sh));
            for (x, y) in (0..sh as i32).flat_map(|y| (0..sw as i32).map(move |x| (x, y))) {
                let (px, py) = (dx + x, dy + y);
                let inside = |p: i32, start: i32, size: u32| p >= start && p < start + size as i32;
                if !(inside(px, 0, frame.width) && inside(py, 0, frame.height) && inside(px, cx, cw) && inside(py, cy, ch)) {
                    continue;
                }
                let (ix, iy) = ((sx + x as u32).min(image.width - 1), (sy + y as u32).min(image.height - 1));
                let i = (iy * image.width + ix) as usize * channels;
                let Some(from) = image.pixels.get(i..i + channels) else { continue };
                let alpha = if channels == 4 { from[3] as f32 / 255.0 } else { 1.0 };
                frame.blend(px as u32, py as u32, Rgb::new(from[0], from[1], from[2]), alpha);
            }
        };
        let whole = (0, 0, width, height);
        let part = (2, 1, 5, 4);
        let past_the_edge = (4, 3, 8, 6);
        for (channels, alpha) in [(3, None), (4, Some(255)), (4, None)] {
            let mut pixels: Vec<u8> = (0..(width * height) as usize * channels).map(|i| (i * 37 % 256) as u8).collect();
            if let Some(alpha) = alpha {
                pixels.chunks_exact_mut(4).for_each(|pixel| pixel[3] = alpha);
            }
            for source in [whole, part, past_the_edge] {
                for at in [(1, 2), (-3, -2), (8, 6), (-20, 0), (0, 40)] {
                    for clip in [None, Some((2, 3, 4, 2)), Some((-5, -5, 8, 9)), Some((30, 30, 2, 2))] {
                        let image = Image { pixels: Arc::new(pixels.clone()), width, height, source, dest: (at.0, at.1, source.2, source.3), clip, z: 0 };
                        let (mut drawn, mut expected) = (Frame::new(12, 10, Rgb::new(200, 100, 50)), Frame::new(12, 10, Rgb::new(200, 100, 50)));
                        drawn.image(&image);
                        one_by_one(&image, channels, &mut expected);
                        assert!(drawn.pixels == expected.pixels, "{channels} channels, alpha {alpha:?}, source {source:?}, at {at:?}, clip {clip:?}");
                    }
                }
            }
        }
    }
}
