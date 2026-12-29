use serde::Deserialize;

use crate::resume::{Received, MAX_REPORT_BYTES, PREFIX};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Colors {
    Truecolor,
    Ansi256,
    Ansi16,
    Ansi8,
    None,
}

// An answer the filter gives itself, and how much of its output comes before it.
pub type Reply = (usize, Vec<u8>);

// Ghostty's pty writes go out in 64-byte pieces (`buf: [64]u8` in src/termio/Exec.zig).
pub const GHOSTTY_WRITE_SIZE: usize = 64;

// libghostty formats `ESC P > | reply ESC \` plus a NUL into a 288-byte buffer and sends nothing if it doesn't fit.
pub const MAX_XTVERSION_BYTES: usize = 288 - 4 - 2 - 1;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    pub term: Option<String>,
    pub xtversion: Option<String>,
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
    pub kitty_clipboard: Option<bool>,
    pub program_resume: Option<bool>,
    pub program_status: Option<bool>,
    pub hyperlinks: Option<bool>,
    pub title: Option<bool>,
    pub graphemes: Option<bool>,
    pub write_size: Option<usize>,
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
            || self.xtversion.as_deref() == Some("")
            || [
                self.mouse,
                self.bracketed_paste,
                self.focus_events,
                self.synchronized_output,
                self.alternate_screen,
                self.kitty_keyboard,
                self.kitty_graphics,
                self.clipboard,
                self.kitty_clipboard,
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
            5522 => Self::on(self.kitty_clipboard),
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

    pub fn clipboard(&self) -> bool {
        Self::on(self.clipboard)
    }

    pub fn kitty_clipboard(&self) -> bool {
        Self::on(self.kitty_clipboard)
    }

    pub fn program_status(&self) -> bool {
        Self::on(self.program_status)
    }

    pub fn write_size(&self) -> usize {
        self.write_size.unwrap_or(GHOSTTY_WRITE_SIZE)
    }

    pub fn program_resume(&self) -> bool {
        self.program_resume == Some(true)
    }

    // libghostty answers XTVERSION with "libghostty" when no reply is set, so None means the filter drops the query.
    pub fn xtversion(&self) -> Option<String> {
        match self.xtversion.as_deref() {
            None => Some(format!("ghostty {}", ghostty_vt::LIBGHOSTTY_VT_VERSION)),
            Some("") => None,
            Some(reply) => Some(reply.to_string()),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        let Some(reply) = self.xtversion.as_deref() else { return Ok(()) };
        if reply.len() > MAX_XTVERSION_BYTES {
            // fixme: placeholder copy
            return Err(format!("capabilities.xtversion is {} bytes; the most libghostty can send is {MAX_XTVERSION_BYTES}", reply.len()));
        }
        if let Some(c) = reply.chars().find(|c| c.is_control()) {
            // fixme: placeholder copy
            return Err(format!("capabilities.xtversion can't contain control characters (found U+{:04X}); they would break the DCS reply", c as u32));
        }
        Ok(())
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
    // The rest of an OSC too long to hold whose kind is turned off: dropped up to its end.
    OscDiscard,
    String { keep: bool, decided: bool },
}

pub struct Filter {
    caps: Capabilities,
    colors: Colors,
    state: State,
    sequence: Vec<u8>,
    after_escape: bool,
    resume: bool,
    resume_overflow: bool,
    pub resume_reports: Vec<Received>,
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
        let resume = caps.program_resume();
        if !caps.restricted() && !resume {
            return None;
        }
        let colors = caps.colors();
        Some(Filter { caps, colors, state: State::Ground, sequence: Vec::new(), after_escape: false, resume, resume_overflow: false, resume_reports: Vec::new() })
    }

    pub fn process(&mut self, input: &[u8], out: &mut Vec<u8>, replies: &mut Vec<Reply>) {
        for &byte in input {
            self.step(byte, out, replies);
        }
    }

    fn in_resume_report(&self) -> bool {
        self.resume && self.sequence.starts_with(PREFIX)
    }

    fn step(&mut self, byte: u8, out: &mut Vec<u8>, replies: &mut Vec<Reply>) {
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
                // ESC ESC: the first one is abandoned and the second starts the sequence again.
                if byte == 0x1b {
                    return;
                }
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
                // CAN, SUB, or an ESC that starts another sequence cuts an OSC off, like in the emulator's own parser.
                if !ends && (byte == 0x18 || byte == 0x1a || self.after_escape) {
                    let escaped = self.after_escape;
                    let mut sequence = std::mem::take(&mut self.sequence);
                    if escaped {
                        sequence.pop();
                    }
                    if self.resume && sequence.starts_with(PREFIX) {
                        self.resume_reports.push(if self.resume_overflow { Received::TooLong } else { Received::CutOff });
                    } else if self.osc_allowed(&[sequence.as_slice(), b"\x07"].concat()) {
                        out.extend_from_slice(&sequence);
                        if !escaped {
                            out.push(byte);
                        }
                    }
                    self.resume_overflow = false;
                    self.after_escape = false;
                    self.state = State::Ground;
                    if escaped {
                        self.step(0x1b, out, replies);
                        self.step(byte, out, replies);
                    }
                    return;
                }
                self.after_escape = byte == 0x1b;
                self.sequence.push(byte);
                if ends {
                    let sequence = std::mem::take(&mut self.sequence);
                    if self.resume && sequence.starts_with(PREFIX) {
                        let terminator = if byte == 0x07 { 1 } else { 2 };
                        let whole = !self.resume_overflow && sequence.len() <= MAX_REPORT_BYTES;
                        self.resume_reports.push(if whole { Received::Whole(sequence[PREFIX.len()..sequence.len() - terminator].to_vec()) } else { Received::TooLong });
                        self.resume_overflow = false;
                    } else if self.osc_allowed(&sequence) {
                        out.extend_from_slice(&sequence);
                    }
                    self.after_escape = false;
                    self.state = State::Ground;
                } else if self.sequence.len() > MAX_REPORT_BYTES && self.in_resume_report() {
                    self.resume_overflow = true;
                    self.sequence.truncate(PREFIX.len());
                } else if self.sequence.len() > 8 * 1024 * 1024 {
                    if self.osc_kind_allowed(&self.sequence[2..]) {
                        self.after_escape = false;
                        out.append(&mut self.sequence);
                        self.state = State::Ground;
                    } else {
                        // after_escape carries over: the byte that crossed the limit may be the ESC of the terminator.
                        self.sequence.clear();
                        self.state = State::OscDiscard;
                    }
                }
            }
            State::OscDiscard => {
                let escaped = self.after_escape;
                self.after_escape = byte == 0x1b;
                if byte == 0x07 || byte == 0x18 || byte == 0x1a || (escaped && byte == b'\\') {
                    self.after_escape = false;
                    self.state = State::Ground;
                } else if escaped && byte != 0x1b {
                    self.after_escape = false;
                    self.state = State::Ground;
                    self.step(0x1b, out, replies);
                    self.step(byte, out, replies);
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

    // Whether OSCs of this number pass at all, from the start of the body (`52;c;...`).
    fn osc_kind_allowed(&self, body: &[u8]) -> bool {
        let number: String = body.iter().take_while(|b| b.is_ascii_digit()).map(|b| *b as char).collect();
        match number.as_str() {
            "52" => Capabilities::on(self.caps.clipboard),
            "5522" => self.caps.kitty_clipboard(),
            "8" => Capabilities::on(self.caps.hyperlinks),
            "0" | "1" | "2" => Capabilities::on(self.caps.title),
            "7577" => false,
            _ => true,
        }
    }

    fn osc_allowed(&self, sequence: &[u8]) -> bool {
        let body = &sequence[2..];
        if body.starts_with(b"52;") {
            let end = sequence.len() - if sequence.ends_with(b"\x07") { 1 } else { 2 };
            let payload = body[..end - 2].splitn(3, |b| *b == b';').nth(2).unwrap_or_default();
            if payload == b"?" {
                return self.caps.clipboard_read();
            }
        }
        self.osc_kind_allowed(body)
    }

    fn csi(&mut self, sequence: &[u8], out: &mut Vec<u8>, replies: &mut Vec<Reply>) {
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
                Ok(mode) if !self.caps.mode_allowed(mode) => replies.push((out.len(), format!("\x1b[?{mode};0$y").into_bytes())),
                _ => out.extend_from_slice(sequence),
            },
            (Some(b'>' | b'<' | b'=' | b'?'), b"", b'u') if !Capabilities::on(self.caps.kitty_keyboard) => {}
            (Some(b'>'), b"", b'q') if self.caps.xtversion.as_deref() == Some("") => {}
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

#[cfg(test)]
mod tests {
    use super::*;

    fn resume_filter() -> Filter {
        Filter::new(Capabilities { program_resume: Some(true), ..Default::default() }).unwrap()
    }

    fn run(filter: &mut Filter, chunks: &[&[u8]]) -> Vec<u8> {
        let mut out = Vec::new();
        for chunk in chunks {
            filter.process(chunk, &mut out, &mut Vec::new());
        }
        out
    }

    fn bodies(filter: &mut Filter) -> Vec<String> {
        std::mem::take(&mut filter.resume_reports)
            .into_iter()
            .map(|r| match r {
                Received::Whole(body) => String::from_utf8(body).unwrap(),
                Received::CutOff => "<cut off>".into(),
                Received::TooLong => "<too long>".into(),
            })
            .collect()
    }

    #[test]
    fn only_program_resume_or_restrictions_need_a_filter() {
        assert!(Filter::new(Capabilities::default()).is_none());
        assert!(Filter::new(Capabilities { program_resume: Some(false), ..Default::default() }).is_none());
        assert!(Filter::new(Capabilities { program_resume: Some(true), ..Default::default() }).is_some());
    }

    #[test]
    fn an_empty_xtversion_drops_the_query() {
        assert!(Filter::new(Capabilities { xtversion: Some("XTerm(398)".into()), ..Default::default() }).is_none());
        let mut filter = Filter::new(Capabilities { xtversion: Some(String::new()), ..Default::default() }).unwrap();
        assert_eq!(run(&mut filter, &[b"a\x1b[>q\x1b[>0qb\x1b[c\x1b[>c\x1b[>4;2m\x1b[2 q"]), b"ab\x1b[c\x1b[>c\x1b[>4;2m\x1b[2 q");
    }

    #[test]
    fn xtversion_must_fit_libghostty_and_have_no_controls() {
        let check = |reply: &str| Capabilities { xtversion: Some(reply.into()), ..Default::default() }.validate();
        assert!(check("").is_ok());
        assert!(check(&"x".repeat(281)).is_ok());
        assert!(check(&"x".repeat(282)).unwrap_err().contains("282 bytes; the most libghostty can send is 281"));
        for bad in ["a\x1b\\", "a\x07", "a\x7f", "a\u{9c}"] {
            assert!(check(bad).unwrap_err().contains("control characters"));
        }
    }

    #[test]
    fn takes_resume_reports_out_of_the_output() {
        let mut filter = resume_filter();
        let out = run(&mut filter, &[b"a\x1b]757", b"7;pid=1:x\x07b\x1b[1;31mc\x1b]7577;two\x1b", b"\\d\x1b]0;title\x07"]);
        assert_eq!(out, b"ab\x1b[1;31mcd\x1b]0;title\x07");
        assert_eq!(bodies(&mut filter), vec!["pid=1:x", "two"]);
    }

    #[test]
    fn cut_off_and_oversized_reports_are_marked() {
        let mut filter = resume_filter();
        let out = run(&mut filter, &[b"\x1b]7577;pid=1\x1b[2Jx\x1b]7577;y\x18z"]);
        assert_eq!(out, b"\x1b[2Jxz");
        assert_eq!(bodies(&mut filter), vec!["<cut off>", "<cut off>"]);
        let big = vec![b'a'; MAX_REPORT_BYTES];
        let out = run(&mut filter, &[b"\x1b]7577;", &big, b"\x07after"]);
        assert_eq!(out, b"after");
        assert_eq!(bodies(&mut filter), vec!["<too long>"]);
        let fits = vec![b'a'; MAX_REPORT_BYTES - PREFIX.len() - 2];
        run(&mut filter, &[b"\x1b]7577;", &fits, b"\x1b\\"]);
        assert_eq!(bodies(&mut filter)[0].len(), fits.len());
    }

    #[test]
    fn any_osc_ends_where_another_sequence_or_cancel_cuts_it_off() {
        let mut filter = Filter::new(Capabilities { mouse: Some(false), ..Default::default() }).unwrap();
        assert_eq!(run(&mut filter, &[b"\x1b]0;title", b"\x1b[2Jhello"]), b"\x1b]0;title\x1b[2Jhello");
        assert_eq!(run(&mut filter, &[b"\x1b]2;x\x18after"]), b"\x1b]2;x\x18after");
        let mut untitled = Filter::new(Capabilities { title: Some(false), ..Default::default() }).unwrap();
        assert_eq!(run(&mut untitled, &[b"\x1b]0;title\x1b[2Jhello\x1b]2;y\x1aend"]), b"\x1b[2Jhelloend");
    }

    #[test]
    fn a_second_escape_restarts_the_sequence() {
        let mut untitled = Filter::new(Capabilities { title: Some(false), ..Default::default() }).unwrap();
        assert_eq!(run(&mut untitled, &[b"a\x1b\x1b]0;title\x07b\x1b", b"\x1b[2Jc"]), b"ab\x1b[2Jc");
        let mut filter = resume_filter();
        assert_eq!(run(&mut filter, &[b"\x1b]0;a\x1b\x1b]7577;pid=1\x07z"]), b"\x1b]0;az");
        assert_eq!(bodies(&mut filter), vec!["pid=1"]);
    }

    #[test]
    fn an_oversized_report_that_is_cut_off_is_too_long() {
        let mut filter = resume_filter();
        let big = vec![b'a'; MAX_REPORT_BYTES + 10];
        assert_eq!(run(&mut filter, &[b"\x1b]7577;", &big, b"\x18x"]), b"x");
        assert_eq!(bodies(&mut filter), vec!["<too long>"]);
    }

    #[test]
    fn without_kitty_clipboard_osc_5522_and_mode_5522_are_ignored() {
        let mut filter = Filter::new(Capabilities { kitty_clipboard: Some(false), ..Default::default() }).unwrap();
        let mut replies = Vec::new();
        let mut out = Vec::new();
        filter.process(b"a\x1b]5522;type=read;Lg==\x1b\\b\x1b[?2004;5522h\x1b[?5522$p", &mut out, &mut replies);
        assert_eq!(out, b"ab\x1b[?2004h");
        assert_eq!(replies, [(out.len(), b"\x1b[?5522;0$y".to_vec())]);
    }

    #[test]
    fn an_oversized_osc_of_a_disabled_kind_is_dropped_to_its_end() {
        let big = vec![b'A'; 8 * 1024 * 1024 + 10];
        let mut filter = Filter::new(Capabilities { kitty_clipboard: Some(false), ..Default::default() }).unwrap();
        assert_eq!(run(&mut filter, &[b"a\x1b]5522;type=read;", &big, b"\x1b\\b"]), b"ab");
        assert_eq!(run(&mut filter, &[b"\x1b]5522;", &big, b"\x07c\x1b]5522;", &big, b"\x1b[2Jd"]), b"c\x1b[2Jd");
        let to_limit = vec![b'A'; 8 * 1024 * 1024 - b"\x1b]5522;".len()];
        assert_eq!(run(&mut filter, &[b"\x1b]5522;", &to_limit, b"\x1b\\after"]), b"after", "the limit falls on the terminator's ESC");
        let mut kept = Filter::new(Capabilities { mouse: Some(false), ..Default::default() }).unwrap();
        assert_eq!(run(&mut kept, &[b"\x1b]5522;", &big, b"\x07"]).len(), 7 + big.len() + 1);
    }

    #[test]
    fn without_program_resume_reports_are_dropped() {
        let mut filter = Filter::new(Capabilities { mouse: Some(false), ..Default::default() }).unwrap();
        assert_eq!(run(&mut filter, &[b"a\x1b]7577;pid=1:mac=0\x07b"]), b"ab");
        assert!(filter.resume_reports.is_empty());
    }
}
