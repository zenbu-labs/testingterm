use std::time::{Duration, Instant};

use serde_json::Value;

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
    String,
}

// Ghostty drops a CSI with this many parameters or more (Parser.zig MAX_PARAMS).
const MAX_PARAMS: usize = 24;

// Finds where `CSI ? 2026 h` and `CSI ? 2026 l` end, across chunk boundaries, skipping OSC/DCS/APC payloads.
// Parameters are parsed like Ghostty's parser: saturating u16 numbers, an empty one is 0, a trailing empty one is dropped.
#[derive(Default)]
pub struct SyncScanner {
    state: State,
    params: Vec<u16>,
    value: u16,
    digits: u8,
    fresh: bool,
    private: bool,
    invalid: bool,
}

impl SyncScanner {
    pub fn scan(&mut self, bytes: &[u8], out: &mut Vec<(usize, Sync)>) {
        for (index, &byte) in bytes.iter().enumerate() {
            match self.state {
                State::Ground => {
                    if byte == 0x1b {
                        self.state = State::Escape;
                    }
                }
                State::Escape => {
                    self.state = match byte {
                        0x1b => State::Escape,
                        b'[' => {
                            self.params.clear();
                            self.value = 0;
                            self.digits = 0;
                            self.fresh = true;
                            self.private = false;
                            self.invalid = false;
                            State::Csi
                        }
                        b']' | b'P' | b'_' | b'^' | b'X' => State::String,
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
                State::String => match byte {
                    0x1b => self.state = State::Escape,
                    0x07 | 0x18 | 0x1a => self.state = State::Ground,
                    _ => {}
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
    pub scanner: SyncScanner,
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
        let mut scanner = SyncScanner::default();
        chunks
            .iter()
            .map(|chunk| {
                let mut out = Vec::new();
                scanner.scan(chunk, &mut out);
                out
            })
            .collect()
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
