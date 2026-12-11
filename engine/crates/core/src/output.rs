use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mp4::{AvcConfig, MediaConfig, Mp4Config, Mp4Sample, Mp4Writer, TrackConfig, TrackType};
use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, RateControlMode, UsageType};
use openh264::formats::{RgbaSliceU8, YUVBuffer};
use openh264::OpenH264API;

use crate::raster::Frame;

pub fn write_png(path: &Path, frame: &Frame) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), frame.width, frame.height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.set_filter(png::FilterType::Sub);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    let rgb: Vec<u8> = frame.pixels.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    writer.write_image_data(&rgb).map_err(|e| e.to_string())
}

struct Pending {
    bytes: Vec<u8>,
    start: u64,
    sync: bool,
}

enum Message {
    Frame(Arc<Vec<u8>>, u64),
    Finish(u64),
}

pub struct Recorder {
    pub path: String,
    sender: Option<SyncSender<Message>>,
    worker: Option<JoinHandle<Result<u64, String>>>,
    started: Instant,
    pub width: u32,
    pub height: u32,
    fps: u32,
    epoch: Instant,
    first_slot: u64,
    last_slot: Option<u64>,
}

impl Recorder {
    // Frames are taken at most once per 1/fps slot counted from `epoch`, so recorders sharing an epoch sample at the same instants and share one render.
    pub fn start(path: &str, width: u32, height: u32, fps: u32, epoch: Instant) -> Result<Recorder, String> {
        let file_path = Path::new(path).to_path_buf();
        if let Some(dir) = file_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let fps = fps.max(1);
        let (sender, receiver) = sync_channel::<Message>(4);
        let worker = std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || encode(file_path, width, height, fps, receiver))
            .map_err(|e| e.to_string())?;
        let started = Instant::now();
        Ok(Recorder {
            path: path.to_string(),
            sender: Some(sender),
            worker: Some(worker),
            started,
            width,
            height,
            fps,
            epoch,
            first_slot: slot(epoch, fps, started),
            last_slot: None,
        })
    }

    pub fn due(&self, now: Instant) -> bool {
        self.last_slot.is_none_or(|last| slot(self.epoch, self.fps, now) > last)
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.last_slot.map(|last| self.epoch + Duration::from_nanos(((last + 1) * 1_000_000_000).div_ceil(self.fps as u64)))
    }

    pub fn push(&mut self, frame: &SharedFrame, now: Instant) {
        let now = now.max(self.started);
        let slot = slot(self.epoch, self.fps, now);
        self.last_slot = Some(slot);
        let pixels = if frame.width == self.width && frame.height == self.height {
            frame.pixels.clone()
        } else {
            Arc::new(fit(frame, self.width, self.height))
        };
        if let Some(sender) = &self.sender {
            let _ = sender.send(Message::Frame(pixels, slot - self.first_slot));
        }
    }

    pub fn finish(mut self, cap: Option<Instant>) -> Result<(String, u64), String> {
        let now = Instant::now();
        let end = cap.map_or(now, |cap| cap.min(now)).max(self.started);
        let end_nanos = end.duration_since(self.epoch).as_nanos() * self.fps as u128;
        let end_frame = end_nanos.div_ceil(1_000_000_000) as u64 - self.first_slot;
        if let Some(sender) = self.sender.take() {
            let _ = sender.send(Message::Finish(end_frame));
        }
        let frames = self.worker.take().map(|w| w.join().map_err(|_| "recorder crashed".to_string())).transpose()?.transpose()?.unwrap_or(end_frame);
        Ok((self.path.clone(), frames * 1000 / self.fps as u64))
    }
}

pub struct SharedFrame {
    pub width: u32,
    pub height: u32,
    pub pixels: Arc<Vec<u8>>,
}

impl From<Frame> for SharedFrame {
    fn from(frame: Frame) -> SharedFrame {
        SharedFrame { width: frame.width, height: frame.height, pixels: Arc::new(frame.pixels) }
    }
}

fn slot(epoch: Instant, fps: u32, at: Instant) -> u64 {
    (at.saturating_duration_since(epoch).as_nanos() * fps as u128 / 1_000_000_000) as u64
}

fn fit(frame: &SharedFrame, width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; (width * height * 4) as usize];
    let bg = &frame.pixels[0..4];
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(bg);
    }
    for y in 0..height.min(frame.height) {
        let n = (width.min(frame.width) * 4) as usize;
        let src = (y * frame.width * 4) as usize;
        let dst = (y * width * 4) as usize;
        out[dst..dst + n].copy_from_slice(&frame.pixels[src..src + n]);
    }
    out
}

fn nal_units(stream: &[u8]) -> Vec<&[u8]> {
    let mut units = Vec::new();
    let mut i = 0;
    let mut start = None;
    while i + 3 <= stream.len() {
        let three = stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 1;
        let four = i + 4 <= stream.len() && stream[i] == 0 && stream[i + 1] == 0 && stream[i + 2] == 0 && stream[i + 3] == 1;
        if three || four {
            if let Some(s) = start {
                units.push(&stream[s..i]);
            }
            i += if four { 4 } else { 3 };
            start = Some(i);
        } else {
            i += 1;
        }
    }
    if let Some(s) = start {
        units.push(&stream[s..]);
    }
    units
}

fn encode(path: std::path::PathBuf, width: u32, height: u32, fps: u32, receiver: std::sync::mpsc::Receiver<Message>) -> Result<u64, String> {
    let config = EncoderConfig::new()
        .usage_type(UsageType::ScreenContentRealTime)
        .rate_control_mode(RateControlMode::Quality)
        .bitrate(BitRate::from_bps((width * height * 6).clamp(2_000_000, 20_000_000)))
        .max_frame_rate(FrameRate::from_hz(fps as f32))
        .skip_frames(false);
    let mut encoder = Encoder::with_api_config(OpenH264API::from_source(), config).map_err(|e| e.to_string())?;
    let mut writer: Option<Mp4Writer<BufWriter<File>>> = None;
    let mut pending: Option<Pending> = None;
    let mut sps = Vec::new();
    let mut pps = Vec::new();
    let mut end = 0;
    let mut next_free = 0u64;
    let write = |writer: &mut Mp4Writer<BufWriter<File>>, sample: Pending, until: u64| -> Result<(), String> {
        let duration = until.saturating_sub(sample.start).max(1) as u32;
        writer
            .write_sample(1, &Mp4Sample { start_time: sample.start, duration, rendering_offset: 0, is_sync: sample.sync, bytes: sample.bytes.into() })
            .map_err(|e| e.to_string())
    };
    for message in receiver {
        let (pixels, index) = match message {
            Message::Frame(pixels, index) => (pixels, index),
            Message::Finish(index) => {
                end = index;
                break;
            }
        };
        let yuv = YUVBuffer::from_rgb_source(RgbaSliceU8::new(&pixels, (width as usize, height as usize)));
        let stream = encoder.encode(&yuv).map_err(|e| e.to_string())?.to_vec();
        let mut sample = Vec::new();
        let mut sync = false;
        for unit in nal_units(&stream) {
            match unit.first().map(|b| b & 0x1f) {
                Some(7) => sps = unit.to_vec(),
                Some(8) => pps = unit.to_vec(),
                Some(kind) => {
                    sync |= kind == 5;
                    sample.extend((unit.len() as u32).to_be_bytes());
                    sample.extend_from_slice(unit);
                }
                None => {}
            }
        }
        if sample.is_empty() {
            continue;
        }
        if writer.is_none() {
            let file = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let mp4_config = Mp4Config {
                major_brand: "isom".parse().unwrap(),
                minor_version: 512,
                compatible_brands: ["isom", "iso2", "avc1", "mp41"].iter().map(|b| b.parse().unwrap()).collect(),
                timescale: fps as u32,
            };
            let mut created = Mp4Writer::write_start(BufWriter::new(file), &mp4_config).map_err(|e| e.to_string())?;
            created
                .add_track(&TrackConfig {
                    track_type: TrackType::Video,
                    timescale: fps as u32,
                    language: "und".into(),
                    media_conf: MediaConfig::AvcConfig(AvcConfig {
                        width: width as u16,
                        height: height as u16,
                        seq_param_set: sps.clone(),
                        pic_param_set: pps.clone(),
                    }),
                })
                .map_err(|e| e.to_string())?;
            writer = Some(created);
        }
        let w = writer.as_mut().unwrap();
        let start = index.max(next_free);
        if let Some(previous) = pending.take() {
            write(w, previous, start)?;
        }
        next_free = start + 1;
        pending = Some(Pending { bytes: sample, start, sync });
    }
    if let Some(w) = writer.as_mut() {
        if let Some(last) = pending.take() {
            end = end.max(last.start + 1);
            write(w, last, end)?;
        }
        w.write_end().map_err(|e| e.to_string())?;
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorders_sharing_an_epoch_are_due_together_and_take_one_frame_per_slot() {
        let epoch = Instant::now();
        let dir = std::env::temp_dir().join(format!("testingterm-slots-{}", std::process::id()));
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
        let mut fast = Recorder::start(&path("60.mp4"), 16, 16, 60, epoch).unwrap();
        let mut slow = Recorder::start(&path("30.mp4"), 16, 16, 30, epoch).unwrap();
        let frame = SharedFrame { width: 16, height: 16, pixels: Arc::new(vec![0; 16 * 16 * 4]) };
        let at = Instant::now();
        fast.push(&frame, at);
        slow.push(&frame, at);
        let (fast_slot, slow_slot) = (slot(epoch, 60, at), slot(epoch, 30, at));
        let fast_next = fast.next_due().unwrap();
        let slow_next = slow.next_due().unwrap();
        assert!(!fast.due(fast_next - Duration::from_nanos(1)));
        assert!(fast.due(fast_next));
        assert_eq!(slot(epoch, 60, fast_next), fast_slot + 1);
        assert_eq!(slot(epoch, 30, slow_next), slow_slot + 1);
        assert_eq!(slot(epoch, 60, slow_next), 2 * (slow_slot + 1));
        assert!(fast.due(slow_next));
        fast.finish(None).unwrap();
        slow.finish(None).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }
}
