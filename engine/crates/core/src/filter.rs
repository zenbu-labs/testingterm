use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    Truecolor,
    Ansi256,
    Ansi16,
    Ansi8,
    None,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    pub term: Option<String>,
    pub colors: Option<serde_json::Value>,
    pub mouse: Option<bool>,
    pub bracketed_paste: Option<bool>,
    pub focus_events: Option<bool>,
    pub synchronized_output: Option<bool>,
    pub alternate_screen: Option<bool>,
    pub kitty_keyboard: Option<bool>,
    pub kitty_graphics: Option<bool>,
    pub clipboard: Option<bool>,
    pub clipboard_read: Option<bool>,
    pub hyperlinks: Option<bool>,
    pub title: Option<bool>,
    pub graphemes: Option<bool>,
}

impl Capabilities {
    pub fn colors(&self) -> Colors {
        match &self.colors {
            Some(serde_json::Value::Number(n)) => match n.as_u64() {
                Some(256) => Colors::Ansi256,
                Some(16) => Colors::Ansi16,
                Some(8) => Colors::Ansi8,
                Some(0) | Some(1) | Some(2) => Colors::None,
                _ => Colors::Truecolor,
            },
            Some(serde_json::Value::String(s)) => match s.as_str() {
                "256" => Colors::Ansi256,
                "16" => Colors::Ansi16,
                "8" => Colors::Ansi8,
                "none" | "0" | "mono" => Colors::None,
                _ => Colors::Truecolor,
            },
            _ => Colors::Truecolor,
        }
    }

    fn on(flag: Option<bool>) -> bool {
        flag.unwrap_or(true)
    }

    pub fn restricted(&self) -> bool {
        self.colors() != Colors::Truecolor
            || [
                self.mouse,
                self.bracketed_paste,
                self.focus_events,
                self.synchronized_output,
                self.alternate_screen,
                self.kitty_keyboard,
                self.kitty_graphics,
                self.clipboard,
                self.hyperlinks,
                self.title,
                self.graphemes,
            ]
            .iter()
            .any(|f| *f == Some(false))
    }

    fn mode_allowed(&self, mode: u32) -> bool {
        match mode {
            9 | 1000 | 1001 | 1002 | 1003 | 1005 | 1006 | 1007 | 1015 | 1016 => Self::on(self.mouse),
            2004 => Self::on(self.bracketed_paste),
            1004 => Self::on(self.focus_events),
            2026 => Self::on(self.synchronized_output),
            47 | 1047 | 1049 => Self::on(self.alternate_screen),
            2027 => Self::on(self.graphemes),
            _ => true,
        }
    }

    pub fn graphemes(&self) -> bool {
        Self::on(self.graphemes)
    }

    pub fn kitty_graphics(&self) -> bool {
        Self::on(self.kitty_graphics)
    }

    pub fn clipboard_read(&self) -> bool {
        self.clipboard_read == Some(true)
    }

    pub fn env(&self) -> Vec<(String, Option<String>)> {
        let colors = self.colors();
        let term = self.term.clone().unwrap_or_else(|| {
            match colors {
                Colors::None => "dumb",
                Colors::Ansi16 | Colors::Ansi8 => "xterm",
                _ => "xterm-256color",
            }
            .to_string()
        });
        vec![
            ("TERM".into(), Some(term)),
            ("COLORTERM".into(), (colors == Colors::Truecolor).then(|| "truecolor".to_string())),
        ]
    }
}

enum State {
    Ground,
    Escape,
    Csi,
    Osc,
    String { keep: bool, decided: bool },
}

pub struct Filter {
    caps: Capabilities,
    colors: Colors,
    state: State,
    sequence: Vec<u8>,
    after_escape: bool,
}

const PALETTE16: [(u8, u8, u8); 16] = [
    (0, 0, 0), (205, 0, 0), (0, 205, 0), (205, 205, 0), (0, 0, 238), (205, 0, 205), (0, 205, 205), (229, 229, 229),
    (127, 127, 127), (255, 0, 0), (0, 255, 0), (255, 255, 0), (92, 92, 255), (255, 0, 255), (0, 255, 255), (255, 255, 255),
];

fn index_rgb(index: u16) -> (u8, u8, u8) {
    match index {
        0..=15 => PALETTE16[index as usize],
        16..=231 => {
            let i = index - 16;
            let level = |v: u16| if v == 0 { 0 } else { (55 + v * 40) as u8 };
            (level(i / 36), level((i / 6) % 6), level(i % 6))
        }
        _ => {
            let v = (8 + (index.min(255) - 232) * 10) as u8;
            (v, v, v)
        }
    }
}

fn distance(a: (u8, u8, u8), b: (u8, u8, u8)) -> u32 {
    let d = |x: u8, y: u8| (x as i32 - y as i32).pow(2) as u32;
    d(a.0, b.0) * 3 + d(a.1, b.1) * 4 + d(a.2, b.2) * 2
}

fn nearest(rgb: (u8, u8, u8), range: std::ops::Range<u16>) -> u16 {
    range.min_by_key(|i| distance(rgb, index_rgb(*i))).unwrap_or(7)
}

impl Filter {
    pub fn new(caps: Capabilities) -> Option<Filter> {
        if !caps.restricted() {
            return None;
        }
        let colors = caps.colors();
        Some(Filter { caps, colors, state: State::Ground, sequence: Vec::new(), after_escape: false })
    }

    pub fn process(&mut self, input: &[u8], out: &mut Vec<u8>, replies: &mut Vec<u8>) {
        for &byte in input {
            match self.state {
                State::Ground => {
                    if byte == 0x1b {
                        self.sequence.clear();
                        self.sequence.push(byte);
                        self.state = State::Escape;
                    } else {
                        out.push(byte);
                    }
                }
                State::Escape => {
                    self.sequence.push(byte);
                    self.state = match byte {
                        b'[' => State::Csi,
                        b']' => State::Osc,
                        b'_' | b'P' | b'^' => State::String { keep: true, decided: false },
                        _ => {
                            out.extend_from_slice(&self.sequence);
                            State::Ground
                        }
                    };
                }
                State::Csi => {
                    self.sequence.push(byte);
                    if (0x40..=0x7e).contains(&byte) {
                        let sequence = std::mem::take(&mut self.sequence);
                        self.csi(&sequence, out, replies);
                        self.state = State::Ground;
                    } else if self.sequence.len() > 4096 {
                        out.append(&mut self.sequence);
                        self.state = State::Ground;
                    }
                }
                State::Osc => {
                    let ends = byte == 0x07 || (self.after_escape && byte == b'\\');
                    self.after_escape = byte == 0x1b;
                    self.sequence.push(byte);
                    if ends {
                        let sequence = std::mem::take(&mut self.sequence);
                        if self.osc_allowed(&sequence) {
                            out.extend_from_slice(&sequence);
                        }
                        self.after_escape = false;
                        self.state = State::Ground;
                    } else if self.sequence.len() > 8 * 1024 * 1024 {
                        out.append(&mut self.sequence);
                        self.state = State::Ground;
                    }
                }
                State::String { keep, decided } => {
                    let mut keep = keep;
                    if !decided {
                        keep = !(self.sequence[1] == b'_' && byte == b'G' && !self.caps.kitty_graphics());
                        if keep {
                            out.extend_from_slice(&self.sequence);
                        }
                        self.sequence.clear();
                    }
                    if keep {
                        out.push(byte);
                    }
                    let ends = self.after_escape && byte == b'\\';
                    self.after_escape = byte == 0x1b;
                    self.state = if ends {
                        self.after_escape = false;
                        State::Ground
                    } else {
                        State::String { keep, decided: true }
                    };
                }
            }
        }
    }

    fn osc_allowed(&self, sequence: &[u8]) -> bool {
        let body = &sequence[2..];
        let number: String = body.iter().take_while(|b| b.is_ascii_digit()).map(|b| *b as char).collect();
        match number.as_str() {
            "52" => {
                let end = sequence.len() - if sequence.ends_with(b"\x07") { 1 } else { 2 };
                let payload = body[..end - 2].splitn(3, |b| *b == b';').nth(2).unwrap_or_default();
                if payload == b"?" { self.caps.clipboard_read() } else { Capabilities::on(self.caps.clipboard) }
            }
            "8" => Capabilities::on(self.caps.hyperlinks),
            "0" | "1" | "2" => Capabilities::on(self.caps.title),
            _ => true,
        }
    }

    fn csi(&mut self, sequence: &[u8], out: &mut Vec<u8>, replies: &mut Vec<u8>) {
        let body = &sequence[2..sequence.len() - 1];
        let last = *sequence.last().unwrap();
        let prefix = body.first().copied().filter(|b| matches!(b, b'?' | b'>' | b'<' | b'='));
        let params_end = body.iter().position(|b| (0x20..=0x2f).contains(b)).unwrap_or(body.len());
        let intermediates = &body[params_end..];
        let params = std::str::from_utf8(&body[prefix.map_or(0, |_| 1)..params_end]).unwrap_or("");
        match (prefix, intermediates, last) {
            (Some(b'?'), b"", b'h' | b'l') => {
                let kept: Vec<&str> = params.split(';').filter(|p| p.parse::<u32>().map_or(true, |m| self.caps.mode_allowed(m))).collect();
                if !kept.is_empty() {
                    out.extend_from_slice(format!("\x1b[?{}{}", kept.join(";"), last as char).as_bytes());
                }
            }
            (Some(b'?'), b"$", b'p') => match params.parse::<u32>() {
                Ok(mode) if !self.caps.mode_allowed(mode) => replies.extend_from_slice(format!("\x1b[?{mode};0$y").as_bytes()),
                _ => out.extend_from_slice(sequence),
            },
            (Some(b'>' | b'<' | b'=' | b'?'), b"", b'u') if !Capabilities::on(self.caps.kitty_keyboard) => {}
            (None, b"", b'm') if self.colors != Colors::Truecolor => out.extend_from_slice(&self.sgr(params)),
            _ => out.extend_from_slice(sequence),
        }
    }

    fn sgr(&self, params: &str) -> Vec<u8> {
        let tokens: Vec<&str> = if params.is_empty() { vec!["0"] } else { params.split(';').collect() };
        let mut output: Vec<String> = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            let token = tokens[i];
            if token.contains(':') {
                let parts: Vec<&str> = token.split(':').collect();
                let base = parts[0];
                if matches!(base, "38" | "48" | "58") {
                    let numbers: Vec<u16> = parts[1..].iter().filter_map(|p| p.parse().ok()).collect();
                    let color = match numbers.first() {
                        Some(2) if numbers.len() >= 4 => Some(Err((numbers[numbers.len() - 3] as u8, numbers[numbers.len() - 2] as u8, numbers[numbers.len() - 1] as u8))),
                        Some(5) if numbers.len() >= 2 => Some(Ok(numbers[1])),
                        _ => None,
                    };
                    if let Some(color) = color {
                        output.extend(self.color(base, color));
                    }
                } else {
                    output.push(token.to_string());
                }
                i += 1;
                continue;
            }
            match token {
                "38" | "48" | "58" => {
                    let kind = tokens.get(i + 1).copied();
                    if kind == Some("2") && i + 4 < tokens.len() {
                        let rgb = (tokens[i + 2].parse().unwrap_or(0), tokens[i + 3].parse().unwrap_or(0), tokens[i + 4].parse().unwrap_or(0));
                        output.extend(self.color(token, Err(rgb)));
                        i += 5;
                    } else if kind == Some("5") && i + 2 < tokens.len() {
                        output.extend(self.color(token, Ok(tokens[i + 2].parse().unwrap_or(7))));
                        i += 3;
                    } else {
                        i += 1;
                    }
                }
                code => {
                    let n: u16 = code.parse().unwrap_or(0);
                    let is_color = matches!(n, 30..=37 | 39 | 40..=47 | 49 | 59 | 90..=97 | 100..=107);
                    if !is_color {
                        output.push(code.to_string());
                    } else if self.colors == Colors::None {
                    } else if self.colors == Colors::Ansi8 && matches!(n, 90..=97 | 100..=107) {
                        output.push((n - 60).to_string());
                    } else {
                        output.push(code.to_string());
                    }
                    i += 1;
                }
            }
        }
        if output.is_empty() {
            return Vec::new();
        }
        format!("\x1b[{}m", output.join(";")).into_bytes()
    }

    fn color(&self, base: &str, color: Result<u16, (u8, u8, u8)>) -> Vec<String> {
        if base == "58" && self.colors != Colors::Truecolor && self.colors != Colors::Ansi256 {
            return Vec::new();
        }
        match self.colors {
            Colors::Truecolor => Vec::new(),
            Colors::None => Vec::new(),
            Colors::Ansi256 => {
                let index = match color {
                    Ok(index) => index,
                    Err(rgb) => nearest(rgb, 16..256),
                };
                vec![base.to_string(), "5".into(), index.to_string()]
            }
            Colors::Ansi16 | Colors::Ansi8 => {
                let rgb = match color {
                    Ok(index) if index < 16 => index_rgb(index),
                    Ok(index) => index_rgb(index),
                    Err(rgb) => rgb,
                };
                let limit = if self.colors == Colors::Ansi8 { 8 } else { 16 };
                let index = match color {
                    Ok(index) if index < limit => index,
                    _ => nearest(rgb, 0..limit),
                };
                let code = match (base, index) {
                    ("38", 0..=7) => 30 + index,
                    ("38", _) => 90 + index - 8,
                    (_, 0..=7) => 40 + index,
                    _ => 100 + index - 8,
                };
                vec![code.to_string()]
            }
        }
    }
}
