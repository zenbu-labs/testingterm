use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Rgb {
        Rgb { r, g, b }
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
    pub palette: Vec<Rgb>,
}

impl Theme {
    pub fn dark() -> Theme {
        Theme {
            background: Rgb::new(0x0c, 0x0c, 0x0d),
            foreground: Rgb::new(0xe4, 0xe4, 0xe7),
            cursor: Rgb::new(0xe4, 0xe4, 0xe7),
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
        #[serde(default)]
        palette: Option<Vec<String>>,
    },
}

impl ThemeSpec {
    pub fn resolve(&self) -> Theme {
        let base = |name: Option<&str>| if name == Some("light") { Theme::light() } else { Theme::dark() };
        match self {
            ThemeSpec::Named(name) => base(Some(name)),
            ThemeSpec::Custom { base: name, background, foreground, cursor, palette } => {
                let mut theme = base(name.as_deref());
                let pick = |value: &Option<String>, fallback: Rgb| value.as_deref().and_then(Rgb::parse).unwrap_or(fallback);
                theme.background = pick(background, theme.background);
                theme.foreground = pick(foreground, theme.foreground);
                theme.cursor = pick(cursor, theme.foreground);
                if let Some(colors) = palette {
                    for (slot, color) in theme.palette.iter_mut().zip(colors) {
                        if let Some(rgb) = Rgb::parse(color) {
                            *slot = rgb;
                        }
                    }
                }
                theme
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
    pub font_size: f32,
    pub scale: f32,
    pub padding: u32,
    pub theme: ThemeSpec,
    pub headed: bool,
    pub stdio: bool,
    pub listen: Option<String>,
    pub record: Option<String>,
    pub fps: u32,
    pub overlay: bool,
    pub profile: Option<String>,
    pub scrollback: usize,
    pub keep_alive: bool,
    pub cursor: bool,
    pub title: Option<String>,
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
            fps: 30,
            overlay: true,
            profile: None,
            scrollback: 10_000_000,
            keep_alive: false,
            cursor: true,
            title: None,
        }
    }
}
