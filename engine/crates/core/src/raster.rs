use std::sync::Arc;

use crate::config::Rgb;
use crate::font::{Fonts, Metrics};
use crate::screen::{CursorShape, Screen};

#[derive(Clone)]
pub struct Image {
    pub pixels: Arc<Vec<u8>>,
    pub width: u32,
    pub height: u32,
    pub source: (u32, u32, u32, u32),
    pub dest: (i32, i32, u32, u32),
    pub clip: Option<(i32, i32, u32, u32)>,
    pub z: i32,
}

pub struct Overlay {
    pub pointer: Option<(f32, f32)>,
    pub pressed: bool,
    pub ripple: Option<(f32, f32, f32)>,
    pub caption: Option<String>,
}

// Kitty unicode placeholder: marks where an image goes; terminals with kitty graphics draw it blank.
const KITTY_PLACEHOLDER: char = '\u{10EEEE}';

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Frame {
    fn new(width: u32, height: u32, color: Rgb) -> Frame {
        let mut pixels = vec![255u8; (width * height * 4) as usize];
        for px in pixels.chunks_exact_mut(4) {
            px[0] = color.r;
            px[1] = color.g;
            px[2] = color.b;
        }
        Frame { width, height, pixels }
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
        let rows = (cy - dy).max(0)..(cy + ch as i32 - dy).min(dh as i32);
        let cols = (cx - dx).max(0)..(cx + cw as i32 - dx).min(dw as i32);
        for oy in rows {
            let py = dy + oy;
            if py < 0 || py >= self.height as i32 {
                continue;
            }
            let iy = (sy + (oy as u32 * sh) / dh).min(image.height.saturating_sub(1));
            for ox in cols.clone() {
                let px = dx + ox;
                if px < 0 || px >= self.width as i32 {
                    continue;
                }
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
}

pub struct Painter {
    fonts: Option<Fonts>,
    font_px: f32,
    pub padding: u32,
    pub scale: f32,
    pub blank_kitty_placeholders: bool,
    pub window: Option<(u32, u32)>,
}

impl Painter {
    pub fn new(font_size: f32, scale: f32, padding: u32) -> Painter {
        Painter { fonts: None, font_px: font_size * scale, padding: (padding as f32 * scale).round() as u32, scale, blank_kitty_placeholders: false, window: None }
    }

    // Lists every field, so a new one doesn't compile until video frames render with it too.
    pub fn style(&self) -> Style {
        let Painter { fonts: _, font_px, padding, scale, blank_kitty_placeholders, window } = *self;
        Style { font_px, padding, scale, blank_kitty_placeholders, window }
    }

    pub fn with_style(style: Style) -> Painter {
        let Style { font_px, padding, scale, blank_kitty_placeholders, window } = style;
        Painter { fonts: None, font_px, padding, scale, blank_kitty_placeholders, window }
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
        let h = rows as u32 * m.height + 2 * self.padding;
        (w + w % 2, h + h % 2)
    }

    pub fn render(&mut self, screen: &Screen, images: &[Image], overlay: Option<&Overlay>, show_cursor: bool) -> Frame {
        let (width, height) = self.size(screen.cols, screen.rows);
        let pad = self.padding as i32;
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
        for row in 0..screen.rows {
            for col in 0..screen.cols {
                let cell = screen.cell(col, row);
                if let (_, Some(bg)) = colors(cell) {
                    let w = if cell.wide { 2 * cw } else { cw };
                    frame.fill(pad + col as i32 * cw, pad + row as i32 * ch, w, ch, bg, 1.0);
                }
            }
        }
        for image in layer(BELOW_BG, 0) {
            frame.image(image);
        }
        let cursor = screen.cursor.filter(|c| c.visible && show_cursor);
        let block = cursor.filter(|c| c.shape == CursorShape::Block);
        if let Some(c) = block {
            frame.fill(pad + c.col as i32 * cw, pad + c.row as i32 * ch, cw, ch, screen.cursor_color, 1.0);
        }
        let thickness = ((ch as f32) / 16.0).round().max(1.0) as i32;
        for row in 0..screen.rows {
            for col in 0..screen.cols {
                let cell = screen.cell(col, row);
                if cell.spacer {
                    continue;
                }
                let (mut fg, bg) = colors(cell);
                if block.is_some_and(|c| c.col == col && c.row == row) {
                    fg = screen.cursor_text.unwrap_or(bg.unwrap_or(screen.background));
                }
                let x = pad + col as i32 * cw;
                let y = pad + row as i32 * ch;
                let w = if cell.wide { 2 * cw } else { cw };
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
        if let Some(c) = cursor {
            let (x, y) = (pad + c.col as i32 * cw, pad + c.row as i32 * ch);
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
        if let Some(overlay) = overlay {
            self.overlay(&mut frame, overlay);
        }
        frame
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
        if let Some(caption) = &overlay.caption {
            let m = self.metrics();
            let chars: Vec<char> = caption.chars().take(48).collect();
            let text_w = chars.len() as i32 * m.width as i32;
            let pad_x = (10.0 * s) as i32;
            let pad_y = (5.0 * s) as i32;
            let box_w = text_w + 2 * pad_x;
            let box_h = m.height as i32 + 2 * pad_y;
            let x = frame.width as i32 - box_w - (12.0 * s) as i32;
            let y = frame.height as i32 - box_h - (12.0 * s) as i32;
            frame.fill(x, y, box_w, box_h, Rgb::new(24, 24, 28), 0.88);
            frame.fill(x, y, box_w, (1.0 * s) as i32, Rgb::new(80, 80, 90), 0.9);
            let fonts = self.fonts();
            for (i, c) in chars.iter().enumerate() {
                let glyph = fonts.glyph(&c.to_string(), 1, false);
                frame.mask(
                    x + pad_x + i as i32 * m.width as i32 + glyph.left,
                    y + pad_y + glyph.top,
                    glyph.width,
                    glyph.height,
                    &glyph.coverage,
                    Rgb::new(245, 245, 247),
                );
            }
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
