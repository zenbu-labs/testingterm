use std::time::{Duration, Instant};

use serde_json::Value;

use crate::status::{self, End, Received};

// What the scanner finds besides sync sequences, each at the offset just past the byte that ended it.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Status(Received),
    // OSC 133 ; A: a shell prompt starts.
    Prompt,
    // RIS (ESC c): a full reset.
    Reset,
}

const PROMPT: &[u8] = b"133;A";

// Ghostty's termio thread ends a synchronized update the program never closed after this long (sync_reset_ms).
pub const SYNC_TIMEOUT: Duration = Duration::from_millis(1000);
pub const DEFAULT_MAX_FRAMES: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sync {
    Begin,
    End,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Ground,
    Escape,
    Csi,
    // The start of an OSC, while it can still be "7501;" or "133;A".
    Osc,
    Status,
    // After "133;A": `fresh` right after the A, where only `;` or the end may follow.
    Prompt { fresh: bool },
    String,
}

// Ghostty drops a CSI with this many parameters or more (Parser.zig MAX_PARAMS).
const MAX_PARAMS: usize = 24;

// Finds where `CSI ? 2026 h` and `CSI ? 2026 l` end and takes the bodies of OSC 7501 status reports, across chunk boundaries.
// Parameters are parsed like Ghostty's parser: saturating u16 numbers, an empty one is 0, a trailing empty one is dropped.
#[derive(Default)]
pub struct OutputScanner {
    state: State,
    params: Vec<u16>,
    value: u16,
    digits: u8,
    fresh: bool,
    private: bool,
    invalid: bool,
    head: Vec<u8>,
    status: Vec<u8>,
    status_too_long: bool,
}

// Ghostty's OSC state drops these C0 bytes instead of adding them to the string.
fn dropped_in_osc(byte: u8) -> bool {
    matches!(byte, 0x00..=0x06 | 0x08..=0x17 | 0x19 | 0x1c..=0x1f)
}

impl OutputScanner {
    pub fn scan(&mut self, bytes: &[u8], out: &mut Vec<(usize, Sync)>, found: &mut Vec<(usize, Found)>) {
        for (index, &byte) in bytes.iter().enumerate() {
            match self.state {
                State::Ground => {
                    if byte == 0x1b {
                        self.state = State::Escape;
                    }
                }
                State::Escape => {
                    self.state = match byte {
                        // Ghostty runs other C0 controls inside an escape sequence and ignores DEL, staying in it.
                        0x00..=0x17 | 0x19 | 0x1b..=0x1f | 0x7f => State::Escape,
                        b'[' => {
                            self.params.clear();
                            self.value = 0;
                            self.digits = 0;
                            self.fresh = true;
                            self.private = false;
                            self.invalid = false;
                            State::Csi
                        }
                        b']' => {
                            self.head.clear();
                            State::Osc
                        }
                        b'P' | b'_' | b'^' | b'X' => State::String,
                        b'c' => {
                            found.push((index + 1, Found::Reset));
                            State::Ground
                        }
                        _ => State::Ground,
                    }
                }
                State::Csi => match byte {
                    0x1b => self.state = State::Escape,
                    0x18 | 0x1a => self.state = State::Ground,
                    b'?' if self.fresh => {
                        self.fresh = false;
                        self.private = true;
                    }
                    b'0'..=b'9' => {
                        self.fresh = false;
                        self.value = self.value.saturating_mul(10).saturating_add((byte - b'0') as u16);
                        // Ghostty's param_acc_idx is a u8 that wraps, so a parameter of 256 digits counts as empty and is dropped there too.
                        self.digits = self.digits.wrapping_add(1);
                    }
                    b';' => {
                        self.fresh = false;
                        if self.params.len() < MAX_PARAMS {
                            self.params.push(self.value);
                        }
                        (self.value, self.digits) = (0, 0);
                    }
                    // Colons, a second prefix byte and intermediates all make Ghostty ignore a mode change.
                    0x20..=0x3f => {
                        self.fresh = false;
                        self.invalid = true;
                    }
                    0x40..=0x7e => {
                        let complete = self.params.len() < MAX_PARAMS;
                        if complete && self.digits > 0 {
                            self.params.push(self.value);
                        }
                        if self.private && !self.invalid && complete && matches!(byte, b'h' | b'l') && self.params.contains(&2026) {
                            out.push((index + 1, if byte == b'h' { Sync::Begin } else { Sync::End }));
                        }
                        self.state = State::Ground;
                    }
                    _ => {}
                },
                State::Osc | State::Prompt { .. } | State::String if dropped_in_osc(byte) => {}
                State::Osc if !matches!(byte, 0x07 | 0x18 | 0x1a | 0x1b) => {
                    self.head.push(byte);
                    self.state = if self.head == status::PREFIX {
                        self.status.clear();
                        self.status_too_long = false;
                        State::Status
                    } else if self.head == PROMPT {
                        State::Prompt { fresh: true }
                    } else if status::PREFIX.starts_with(&self.head) || PROMPT.starts_with(&self.head) {
                        State::Osc
                    } else {
                        State::String
                    };
                }
                // Ghostty ends an OSC at BEL or at any ESC (the start of ST or of the next sequence); CAN and SUB abandon it.
                State::Prompt { fresh } if !matches!(byte, 0x07 | 0x18 | 0x1a | 0x1b) => {
                    self.state = if !fresh || byte == b';' { State::Prompt { fresh: false } } else { State::String };
                }
                State::Prompt { .. } if matches!(byte, 0x07 | 0x1b) => {
                    found.push((index + 1, Found::Prompt));
                    self.state = if byte == 0x1b { State::Escape } else { State::Ground };
                }
                State::Osc | State::Prompt { .. } | State::String => match byte {
                    0x1b => self.state = State::Escape,
                    0x07 | 0x18 | 0x1a => self.state = State::Ground,
                    _ => {}
                },
                State::Status => match byte {
                    0x07 | 0x1b | 0x18 | 0x1a => {
                        let end = match byte {
                            0x18 | 0x1a => End::CutOff,
                            _ if self.status_too_long => End::TooLong,
                            _ => End::Terminated,
                        };
                        found.push((index + 1, Found::Status(Received { body: std::mem::take(&mut self.status), end, bel: byte == 0x07 })));
                        self.state = if byte == 0x1b { State::Escape } else { State::Ground };
                    }
                    _ if dropped_in_osc(byte) => {}
                    _ if self.status.len() < status::MAX_BODY_BYTES => self.status.push(byte),
                    _ => self.status_too_long = true,
                },
            }
        }
    }
}

pub struct PixelSpec {
    pub region: Option<(u32, u32, u32, u32)>,
    pub cursor: bool,
}

pub struct StoredPixels {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
}

impl StoredPixels {
    pub fn encode(x: u32, y: u32, width: u32, height: u32, rgba: &[u8]) -> Result<StoredPixels, String> {
        let mut png = Vec::new();
        if width == 0 || height == 0 {
            return Ok(StoredPixels { x, y, width, height, png });
        }
        let mut encoder = png::Encoder::new(&mut png, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder.set_filter(png::FilterType::Sub);
        encoder.write_header().and_then(|mut writer| writer.write_image_data(rgba)).map_err(|e| e.to_string())?;
        Ok(StoredPixels { x, y, width, height, png })
    }

    pub fn decode(&self) -> Result<Vec<u8>, String> {
        if self.png.is_empty() {
            return Ok(Vec::new());
        }
        let mut reader = png::Decoder::new(std::io::Cursor::new(&self.png)).read_info().map_err(|e| e.to_string())?;
        let mut rgba = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut rgba).map_err(|e| e.to_string())?;
        rgba.truncate(info.buffer_size());
        Ok(rgba)
    }
}

pub struct Capture {
    pub id: u64,
    pub started: Instant,
    pub max: usize,
    pub frames: Vec<Value>,
    pub pixels: Option<PixelSpec>,
    pub stored: Vec<StoredPixels>,
    pub last_hash: Option<u64>,
    pub stopping: Option<(crate::events::ClientId, Value)>,
    pub failed: Option<String>,
}

impl Capture {
    pub fn active(&self) -> bool {
        self.failed.is_none()
    }

    pub fn fail(&mut self, error: String) {
        self.failed = Some(error);
        self.frames = Vec::new();
        self.stored = Vec::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan(chunks: &[&[u8]]) -> Vec<Vec<(usize, Sync)>> {
        let mut scanner = OutputScanner::default();
        chunks
            .iter()
            .map(|chunk| {
                let mut out = Vec::new();
                scanner.scan(chunk, &mut out, &mut Vec::new());
                out
            })
            .collect()
    }

    fn statuses(chunks: &[&[u8]]) -> Vec<(String, End)> {
        let mut scanner = OutputScanner::default();
        let mut reports = Vec::new();
        for chunk in chunks {
            scanner.scan(chunk, &mut Vec::new(), &mut reports);
        }
        reports
            .into_iter()
            .filter_map(|(_, found)| match found {
                Found::Status(r) => Some((String::from_utf8(r.body).unwrap(), r.end)),
                _ => None,
            })
            .collect()
    }

    fn found(chunk: &[u8]) -> Vec<(usize, Found)> {
        let mut out = Vec::new();
        OutputScanner::default().scan(chunk, &mut Vec::new(), &mut out);
        out
    }

    #[test]
    fn finds_prompts_resets_and_which_terminator_a_query_used() {
        let at = |chunk: &[u8]| found(chunk).into_iter().map(|(at, f)| (at, matches!(f, Found::Prompt), matches!(f, Found::Reset))).collect::<Vec<_>>();
        assert_eq!(at(b"\x1b]133;A\x07x\x1b]133;A;cl=m\x1b\\"), [(8, true, false), (22, true, false)]);
        assert_eq!(at(b"\x1b]133;B\x07\x1b]133;AB\x07\x1b]133;A\x18\x1b]1133;A\x07\x1bP133;A\x1b\\"), []);
        assert_eq!(at(b"a\x1bcb\x1b[c\x1b\nc"), [(3, false, true), (10, false, true)]);
        assert_eq!(at(b"\x1b\x7fc"), [(3, false, true)]);
        let query = |chunk: &[u8]| match found(chunk).remove(0).1 {
            Found::Status(r) => (r.is_query(), r.bel),
            other => panic!("{other:?}"),
        };
        assert_eq!(query(b"\x1b]7501;?\x07"), (true, true));
        assert_eq!(query(b"\x1b]7501;?\x1b\\"), (true, false));
    }

    #[test]
    fn takes_status_reports_with_either_terminator_across_chunks() {
        let found = statuses(&[b"a\x1b]7501;state=blocked:app=pixelcode:kind=permission:msg=UnVuIGxzPw==\x1b\\b\x1b]75", b"01;state=wor", b"king\x07\x1b]0;7501;state=done\x07"]);
        assert_eq!(found, [("state=blocked:app=pixelcode:kind=permission:msg=UnVuIGxzPw==".into(), End::Terminated), ("state=working".into(), End::Terminated)]);
        assert_eq!(statuses(&[b"\x1b]7501;state=done\x1b[2J"]), [("state=done".into(), End::Terminated)], "any ESC ends an OSC in Ghostty");
        assert_eq!(statuses(&[b"\x1b]7501;state=wor\x18king\x07", b"\x1b]7501;x\x1a"]), [("state=wor".into(), End::CutOff), ("x".into(), End::CutOff)]);
        assert_eq!(statuses(&[b"\x1b]7501;state=\x01wor\x7fking\x07"]), [("state=wor\x7fking".into(), End::Terminated)], "Ghostty drops C0 bytes inside an OSC");
        assert_eq!(statuses(&[b"\x1b]75\x0201;state=idle\x07"]), [("state=idle".into(), End::Terminated)]);
        assert_eq!(statuses(&[b"\x1b]75011;state=idle\x07\x1b]7502;x\x07\x1b]7501\x07\x1bP7501;x\x1b\\\x1b_7501;\x1b\\7501;\x07"]), []);
    }

    #[test]
    fn a_status_report_longer_than_the_limit_is_kept_cut() {
        let big = vec![b'a'; crate::status::MAX_BODY_BYTES + 10];
        let found = statuses(&[b"\x1b]7501;", &big, b"\x07\x1b]7501;state=idle\x07"]);
        assert_eq!(found[0].0.len(), crate::status::MAX_BODY_BYTES);
        assert_eq!(found[0].1, End::TooLong);
        assert_eq!(found[1], ("state=idle".into(), End::Terminated));
        let fits = vec![b'a'; crate::status::MAX_BODY_BYTES];
        assert_eq!(statuses(&[b"\x1b]7501;", &fits, b"\x1b\\"])[0].1, End::Terminated);
    }

    #[test]
    fn a_status_report_ending_in_esc_still_finds_the_sync_sequence_after_it() {
        let mut scanner = OutputScanner::default();
        let (mut cuts, mut reports) = (Vec::new(), Vec::new());
        scanner.scan(b"\x1b]7501;state=idle\x1b[?2026h", &mut cuts, &mut reports);
        assert_eq!(cuts, vec![(25, Sync::Begin)]);
        assert!(matches!(reports.as_slice(), [(18, Found::Status(Received { end: End::Terminated, .. }))]));
    }

    #[test]
    fn finds_where_each_sync_sequence_ends() {
        let chunk = b"a\x1b[?2026hb\x1b[?2026lc\x1b[?25;2026h";
        assert_eq!(scan(&[chunk]), vec![vec![(9, Sync::Begin), (18, Sync::End), (30, Sync::Begin)]]);
    }

    #[test]
    fn a_sequence_split_across_chunks_ends_in_the_later_chunk() {
        assert_eq!(scan(&[b"x\x1b[?20", b"26lyz"]), vec![vec![], vec![(3, Sync::End)]]);
    }

    #[test]
    fn ignores_other_modes_and_sync_text_inside_strings() {
        let chunk = b"\x1b[?2025l\x1b[2026l\x1b[?12026l\x1b]0;\x1b[?2026l";
        let found = scan(&[chunk]);
        assert_eq!(found[0].len(), 1, "an ESC inside an OSC ends it, so the sequence after it counts");
        assert_eq!(scan(&[b"\x1b]2;title [?2026l\x07"]), vec![vec![]]);
        assert_eq!(scan(&[b"\x1bP+q\x1b\\\x1b[?2026h"]), vec![vec![(14, Sync::Begin)]]);
    }

    #[test]
    fn parses_mode_numbers_like_ghostty() {
        let ends = |chunk: &[u8]| scan(&[chunk]).remove(0).into_iter().map(|(_, sync)| sync).collect::<Vec<_>>();
        assert_eq!(ends(b"\x1b[?02026l"), [Sync::End]);
        assert_eq!(ends(b"\x1b[?25;02026h"), [Sync::Begin]);
        assert_eq!(ends(b"\x1b[?;2026;h"), [Sync::Begin]);
        assert_eq!(ends(b"\x1b[?2026:1h\x1b[??2026h\x1b[?2026$h\x1b[?99999h\x1b[?20260h"), []);
        let crowded = format!("\x1b[?{}2026h", "1;".repeat(MAX_PARAMS));
        assert_eq!(ends(crowded.as_bytes()), []);
        let fits = format!("\x1b[?{}2026h", "1;".repeat(MAX_PARAMS - 1));
        assert_eq!(ends(fits.as_bytes()), [Sync::Begin]);
        let zeros = format!("\x1b[?{}2026l", "0".repeat(300));
        assert_eq!(ends(zeros.as_bytes()), [Sync::End]);
        assert_eq!(ends(format!("\x1b[?{}2026l", "0".repeat(251)).as_bytes()), [Sync::End]);
        assert_eq!(ends(format!("\x1b[?{}2026l", "0".repeat(252)).as_bytes()), [], "256 digits wrap Ghostty's u8 digit count to 0");
        let semicolons = format!("\x1b[?2026{}h", ";".repeat(MAX_PARAMS - 1));
        assert_eq!(ends(semicolons.as_bytes()), [Sync::Begin]);
        assert_eq!(ends(format!("\x1b[?2026{}h", ";".repeat(MAX_PARAMS)).as_bytes()), []);
    }

    #[test]
    fn stored_pixels_round_trip() {
        let rgba: Vec<u8> = (0..4 * 3 * 2).map(|i| (i * 7) as u8).collect();
        let stored = StoredPixels::encode(1, 2, 3, 2, &rgba).unwrap();
        assert_eq!(stored.decode().unwrap(), rgba);
    }
}
