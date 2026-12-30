use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
    }

    // WCAG relative luminance, the same formula Ghostty uses.
    pub fn luminance(self) -> f32 {
        let linear = |c: u8| {
            let c = c as f32 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    pub fn parse(text: &str) -> Option<Rgb> {
        let hex = text.trim().trim_start_matches('#');
        if hex.len() != 6 {
            return None;
        }
        let value = u32::from_str_radix(hex, 16).ok()?;
        Some(Rgb::new((value >> 16) as u8, (value >> 8) as u8, value as u8))
    }

    pub fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    pub fn mix(self, other: Rgb, amount: f32) -> Rgb {
        let blend = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * amount).round() as u8;
        Rgb::new(blend(self.r, other.r), blend(self.g, other.g), blend(self.b, other.b))
    }
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub cursor_text: Option<Rgb>,
    pub palette: Vec<Rgb>,
}

impl Theme {
    pub fn is_dark(&self) -> bool {
        self.background.luminance() < self.foreground.luminance()
    }

    pub fn dark() -> Theme {
        Theme {
            background: Rgb::new(0x0c, 0x0c, 0x0d),
            foreground: Rgb::new(0xe4, 0xe4, 0xe7),
            cursor: Rgb::new(0xe4, 0xe4, 0xe7),
            cursor_text: None,
            palette: [
                "#1d1f21", "#e5534b", "#6bc46d", "#e2c08d", "#539bf5", "#b083f0", "#39c5cf", "#d4d4d8",
                "#5c5f66", "#ff7b72", "#7ee787", "#f2cc60", "#79c0ff", "#d2a8ff", "#56d4dd", "#fafafa",
            ]
            .iter()
            .filter_map(|c| Rgb::parse(c))
            .collect(),
        }
    }

    pub fn light() -> Theme {
        Theme {
            background: Rgb::new(0xfb, 0xfb, 0xfa),
            foreground: Rgb::new(0x1f, 0x23, 0x28),
            cursor: Rgb::new(0x1f, 0x23, 0x28),
            cursor_text: None,
            palette: [
                "#24292f", "#cf222e", "#116329", "#7d4e00", "#0969da", "#8250df", "#1b7c83", "#6e7781",
                "#57606a", "#a40e26", "#1a7f37", "#633c01", "#218bff", "#a475f9", "#3192aa", "#8c959f",
            ]
            .iter()
            .filter_map(|c| Rgb::parse(c))
            .collect(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ThemeSpec {
    Named(String),
    Custom {
        #[serde(default)]
        base: Option<String>,
        #[serde(default)]
        background: Option<String>,
        #[serde(default)]
        foreground: Option<String>,
        #[serde(default)]
        cursor: Option<String>,
        #[serde(default, rename = "cursorText")]
        cursor_text: Option<String>,
        #[serde(default)]
        palette: Option<serde_json::Value>,
    },
}

impl ThemeSpec {
    pub fn resolve(&self) -> Result<Theme, String> {
        match self {
            ThemeSpec::Named(name) => crate::themes::find(name),
            ThemeSpec::Custom { base, background, foreground, cursor, cursor_text, palette } => {
                let mut theme = crate::themes::find(base.as_deref().unwrap_or("dark"))?;
                let color = |value: &Option<String>, what: &str| -> Result<Option<Rgb>, String> {
                    // fixme: placeholder copy
                    value.as_deref().map(|v| Rgb::parse(v).ok_or_else(|| format!("theme {what} must look like #rrggbb, got {v:?}"))).transpose()
                };
                if let Some(c) = color(background, "background")? {
                    theme.background = c;
                }
                if let Some(c) = color(foreground, "foreground")? {
                    theme.foreground = c;
                }
                if let Some(c) = color(cursor, "cursor")? {
                    theme.cursor = c;
                }
                if let Some(c) = color(cursor_text, "cursorText")? {
                    theme.cursor_text = Some(c);
                }
                let mut set = |index: usize, value: &serde_json::Value| -> Result<(), String> {
                    let text = value.as_str().unwrap_or_default();
                    // fixme: placeholder copy
                    let rgb = Rgb::parse(text).ok_or_else(|| format!("palette color {index} must look like #rrggbb, got {value}"))?;
                    if theme.palette.len() <= index {
                        let defaults = ghostty_vt::default_palette();
                        while theme.palette.len() <= index {
                            let c = defaults[theme.palette.len()];
                            theme.palette.push(Rgb::new(c.r, c.g, c.b));
                        }
                    }
                    theme.palette[index] = rgb;
                    Ok(())
                };
                match palette {
                    Some(serde_json::Value::Array(list)) => {
                        for (i, value) in list.iter().enumerate() {
                            set(i, value)?;
                        }
                    }
                    Some(serde_json::Value::Object(map)) => {
                        for (key, value) in map {
                            // fixme: placeholder copy
                            let index = key.parse::<usize>().ok().filter(|i| *i < 256).ok_or_else(|| format!("palette index must be 0-255, got {key}"))?;
                            set(index, value)?;
                        }
                    }
                    _ => {}
                }
                Ok(theme)
            }
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub command: Vec<String>,
    pub cwd: Option<String>,
    pub env: BTreeMap<String, String>,
    pub cols: u16,
    pub rows: u16,
    pub font_size: f64,
    pub scale: f32,
    pub padding: u32,
    pub theme: ThemeSpec,
    pub headed: bool,
    pub stdio: bool,
    pub listen: Option<String>,
    pub record: Option<String>,
    // The video at `record` may never be wanted: hold its frames, and encode them only if the terminal closes with it kept.
    pub hold_video: bool,
    pub fps: u32,
    pub overlay: bool,
    pub title_bar: bool,
    pub profile: Option<String>,
    pub scrollback: usize,
    pub keep_alive: bool,
    pub cursor: bool,
    pub title: Option<String>,
    pub visible: bool,
    pub output_delay: f64,
    pub capabilities: crate::filter::Capabilities,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            command: Vec::new(),
            cwd: None,
            env: BTreeMap::new(),
            cols: 100,
            rows: 30,
            font_size: 13.0,
            scale: 2.0,
            padding: 8,
            theme: ThemeSpec::Named("dark".into()),
            headed: false,
            stdio: false,
            listen: None,
            record: None,
            hold_video: false,
            fps: 30,
            overlay: true,
            title_bar: false,
            profile: None,
            scrollback: 10_000_000,
            keep_alive: false,
            cursor: true,
            title: None,
            visible: true,
            output_delay: 0.0,
            capabilities: Default::default(),
        }
    }
}

pub const MIN_FONT_SIZE: f64 = 4.0;
pub const MAX_FONT_SIZE: f64 = 96.0;

pub fn font_size(points: Option<f64>, shown: impl std::fmt::Display) -> Result<f64, String> {
    // fixme: placeholder copy
    points.filter(|p| p.is_finite() && (MIN_FONT_SIZE..=MAX_FONT_SIZE).contains(p)).ok_or_else(|| format!("font size must be a number of points from {MIN_FONT_SIZE} to {MAX_FONT_SIZE}, got {shown}"))
}

pub const MAX_OUTPUT_DELAY_MS: f64 = 600_000.0;

pub fn output_delay(ms: Option<f64>, shown: impl std::fmt::Display) -> Result<std::time::Duration, String> {
    // fixme: placeholder copy
    let ms = ms.filter(|ms| (0.0..=MAX_OUTPUT_DELAY_MS).contains(ms)).ok_or_else(|| format!("output delay must be from 0 to {MAX_OUTPUT_DELAY_MS} milliseconds (10 minutes), got {shown}"))?;
    Ok(std::time::Duration::from_secs_f64(ms / 1000.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_means_a_background_darker_than_the_foreground() {
        let theme = |background: Rgb, foreground: Rgb| Theme { background, foreground, ..Theme::dark() };
        assert!(Theme::dark().is_dark());
        assert!(!theme(Rgb::new(250, 250, 250), Rgb::new(20, 20, 20)).is_dark());
        assert!(!theme(Rgb::new(0, 0, 255), Rgb::new(60, 60, 60)).is_dark());
        assert!(theme(Rgb::new(60, 60, 60), Rgb::new(0, 0, 255)).is_dark());
    }
}
