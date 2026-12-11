use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mp4::{AvcConfig, MediaConfig, Mp4Config, Mp4Sample, Mp4Writer, TrackConfig, TrackType};
use openh264::encoder::{BitRate, Encoder, EncoderConfig, FrameRate, RateControlMode, UsageType};
use openh264::formats::{RgbaSliceU8, YUVBuffer};
use openh264::OpenH264API;

use crate::raster::{Frame, Image, Overlay, Painter, Style};
use crate::screen::Screen;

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
    let mut rgb = vec![0u8; frame.pixels.len() / 4 * 3];
    for (to, from) in rgb.chunks_exact_mut(3).zip(frame.pixels.chunks_exact(4)) {
        to.copy_from_slice(&from[..3]);
    }
    writer.write_image_data(&rgb).map_err(|e| e.to_string())
}

struct Pending {
    bytes: Vec<u8>,
    start: u64,
    sync: bool,
}

enum Message {
    Frame(Arc<Vec<u8>>, u32, u32, u64),
    Finish(u64),
}

// Frames waiting for one recorder's encoder. `busy` is set when the engine hands the recorder a frame and cleared when the encoder starts on it, so a slow encoder makes the engine skip frames instead of waiting.
struct Mailbox {
    queue: Mutex<VecDeque<Message>>,
    ready: Condvar,
    busy: AtomicBool,
    // The engine skipped a frame while busy and waits to be woken for the next one.
    waiting: AtomicBool,
    started: AtomicBool,
    replaced: AtomicU64,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Mailbox {
    fn new(wake: Arc<dyn Fn() + Send + Sync>) -> Mailbox {
        Mailbox {
            queue: Mutex::new(VecDeque::new()),
            ready: Condvar::new(),
            busy: AtomicBool::new(false),
            waiting: AtomicBool::new(false),
            started: AtomicBool::new(false),
            replaced: AtomicU64::new(0),
            wake,
        }
    }

    fn put(&self, message: Message) {
        self.queue.lock().unwrap().push_back(message);
        self.ready.notify_one();
    }

    // The last frame replaces one still waiting for the encoder, so finishing waits for one encode instead of two.
    // The first frame is kept: the video starts with it.
    fn put_last(&self, message: Message) {
        let mut queue = self.queue.lock().unwrap();
        if let (true, Message::Frame(_, _, _, last)) = (self.started.load(Ordering::Relaxed), &message) {
            let mut skipped = 0;
            queue.retain(|m| match m {
                Message::Frame(_, _, _, index) => {
                    skipped += (index < last) as u64;
                    false
                }
                Message::Finish(_) => true,
            });
            self.replaced.fetch_add(skipped, Ordering::Relaxed);
        }
        queue.push_back(message);
        self.ready.notify_one();
    }

    fn take(&self) -> Message {
        let mut queue = self.queue.lock().unwrap();
        let message = loop {
            match queue.pop_front() {
                Some(message) => break message,
                None => queue = self.ready.wait(queue).unwrap(),
            }
        };
        if matches!(message, Message::Frame(..)) {
            self.started.store(true, Ordering::Relaxed);
            drop(queue);
            // SeqCst pairs with fall_behind's store-then-check, so either the engine sees the encoder free or the encoder sees it waiting.
            self.busy.store(false, Ordering::SeqCst);
            if self.waiting.swap(false, Ordering::SeqCst) {
                (self.wake)();
            }
        }
        message
    }
}

pub struct Target {
    mailbox: Arc<Mailbox>,
    index: u64,
    last: bool,
}

pub struct Snapshot {
    pub screen: Arc<Screen>,
    pub images: Vec<Image>,
    pub overlay: Option<Overlay>,
    pub cursor: bool,
    pub style: Style,
}

enum Job {
    Frame(Snapshot, Vec<Target>),
    Finish(Arc<Mailbox>, u64),
}

// Renders video frames off the engine thread; one render feeds every recorder that wanted that frame.
pub struct Renderer {
    sender: Sender<Job>,
}

impl Renderer {
    pub fn start() -> Result<Renderer, String> {
        let (sender, receiver) = channel::<Job>();
        // A panic here would leave every recording without frames, so it takes the engine down like a panic on its own thread.
        let run = move || {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(receiver))).is_err() {
                std::process::abort();
            }
        };
        std::thread::Builder::new().name("video render".into()).spawn(run).map_err(|e| e.to_string())?;
        Ok(Renderer { sender })
    }

    pub fn frame(&self, snapshot: Snapshot, targets: Vec<Target>) {
        let _ = self.sender.send(Job::Frame(snapshot, targets));
    }
}

fn render(receiver: Receiver<Job>) {
    let mut painter: Option<(Style, Painter)> = None;
    for job in receiver {
        let (snapshot, targets) = match job {
            Job::Frame(snapshot, targets) => (snapshot, targets),
            Job::Finish(mailbox, end) => {
                mailbox.put(Message::Finish(end));
                continue;
            }
        };
        let painter = match &mut painter {
            Some((style, painter)) if *style == snapshot.style => painter,
            slot => &mut slot.insert((snapshot.style, Painter::with_style(snapshot.style))).1,
        };
        let frame = painter.render(&snapshot.screen, &snapshot.images, snapshot.overlay.as_ref(), snapshot.cursor);
        let pixels = Arc::new(frame.pixels);
        for target in targets {
            let message = Message::Frame(pixels.clone(), frame.width, frame.height, target.index);
            if target.last {
                target.mailbox.put_last(message);
            } else {
                target.mailbox.put(message);
            }
        }
    }
}

pub struct Recorder {
    pub path: String,
    mailbox: Arc<Mailbox>,
    jobs: Sender<Job>,
    worker: Option<JoinHandle<Result<u64, String>>>,
    started: Instant,
    fps: u32,
    epoch: Instant,
    first_slot: u64,
    last_slot: Option<u64>,
    end_frame: u64,
    ended: bool,
    behind_since: Option<u64>,
    dropped: u64,
}

impl Recorder {
    // Frames are taken at most once per 1/fps slot counted from `epoch`, so recorders sharing an epoch sample at the same instants and share one render.
    pub fn start(path: &str, width: u32, height: u32, fps: u32, epoch: Instant, renderer: &Renderer, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Recorder, String> {
        let file_path = Path::new(path).to_path_buf();
        if let Some(dir) = file_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let fps = fps.max(1);
        let mailbox = Arc::new(Mailbox::new(wake));
        let inbox = mailbox.clone();
        let worker = std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || encode(file_path, width, height, fps, &inbox))
            .map_err(|e| e.to_string())?;
        let started = Instant::now();
        Ok(Recorder {
            path: path.to_string(),
            mailbox,
            jobs: renderer.sender.clone(),
            worker: Some(worker),
            started,
            fps,
            epoch,
            first_slot: slot(epoch, fps, started),
            last_slot: None,
            end_frame: 0,
            ended: false,
            behind_since: None,
            dropped: 0,
        })
    }

    pub fn due(&self, now: Instant) -> bool {
        self.last_slot.is_none_or(|last| slot(self.epoch, self.fps, now) > last)
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.last_slot.map(|last| self.epoch + Duration::from_nanos(((last + 1) * 1_000_000_000).div_ceil(self.fps as u64)))
    }

    pub fn busy(&self) -> bool {
        self.mailbox.busy.load(Ordering::SeqCst)
    }

    pub fn behind(&self) -> bool {
        self.behind_since.is_some()
    }

    // Asks the encoder to wake the engine when it takes its frame. Returns false if it already has, so a frame can be taken now.
    pub fn wake_when_free(&self) -> bool {
        self.mailbox.waiting.store(true, Ordering::SeqCst);
        let busy = self.busy();
        if !busy {
            self.mailbox.waiting.store(false, Ordering::SeqCst);
        }
        busy
    }

    // The screen changed while the encoder was busy; the video keeps showing the previous frame from the next slot until the encoder is free.
    pub fn fall_behind(&mut self, now: Instant) {
        let next = self.last_slot.map_or(0, |last| last + 1);
        self.behind_since.get_or_insert(slot(self.epoch, self.fps, now.max(self.started)).max(next));
    }

    pub fn take(&mut self, now: Instant, last: bool) -> Target {
        let slot = slot(self.epoch, self.fps, now.max(self.started));
        if let Some(since) = self.behind_since.take() {
            self.dropped += slot.saturating_sub(since);
        }
        self.last_slot = Some(slot);
        self.mailbox.busy.store(true, Ordering::SeqCst);
        Target { mailbox: self.mailbox.clone(), index: slot - self.first_slot, last }
    }

    // Queued behind any frame still being rendered for this recorder; `join` waits for the file.
    pub fn end(&mut self, cap: Option<Instant>) {
        let now = Instant::now();
        let end = cap.map_or(now, |cap| cap.min(now)).max(self.started);
        let end_nanos = end.duration_since(self.epoch).as_nanos() * self.fps as u128;
        self.end_frame = end_nanos.div_ceil(1_000_000_000) as u64 - self.first_slot;
        self.ended = true;
        let _ = self.jobs.send(Job::Finish(self.mailbox.clone(), self.end_frame));
    }

    pub fn join(mut self) -> Result<Finished, String> {
        if !self.ended {
            self.end(None);
        }
        let frames = self.worker.take().map(|w| w.join().map_err(|_| "recorder crashed".to_string())).transpose()?.transpose()?.unwrap_or(self.end_frame);
        let dropped = self.dropped + self.mailbox.replaced.load(Ordering::Relaxed);
        Ok(Finished { path: self.path.clone(), duration_ms: frames * 1000 / self.fps as u64, dropped })
    }
}

// A recorder dropped without `end` still finishes its file, like closing the old frame channel did.
impl Drop for Recorder {
    fn drop(&mut self) {
        if !self.ended {
            self.end(None);
        }
    }
}

pub struct Finished {
    pub path: String,
    pub duration_ms: u64,
    pub dropped: u64,
}

fn slot(epoch: Instant, fps: u32, at: Instant) -> u64 {
    (at.saturating_duration_since(epoch).as_nanos() * fps as u128 / 1_000_000_000) as u64
}

fn fit(pixels: &[u8], frame_width: u32, frame_height: u32, width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; (width * height * 4) as usize];
    let bg = &pixels[0..4];
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(bg);
    }
    for y in 0..height.min(frame_height) {
        let n = (width.min(frame_width) * 4) as usize;
        let src = (y * frame_width * 4) as usize;
        let dst = (y * width * 4) as usize;
        out[dst..dst + n].copy_from_slice(&pixels[src..src + n]);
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

fn encode(path: std::path::PathBuf, width: u32, height: u32, fps: u32, mailbox: &Mailbox) -> Result<u64, String> {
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
    let mut end;
    let mut next_free = 0u64;
    let write = |writer: &mut Mp4Writer<BufWriter<File>>, sample: Pending, until: u64| -> Result<(), String> {
        let duration = until.saturating_sub(sample.start).max(1) as u32;
        writer
            .write_sample(1, &Mp4Sample { start_time: sample.start, duration, rendering_offset: 0, is_sync: sample.sync, bytes: sample.bytes.into() })
            .map_err(|e| e.to_string())
    };
    loop {
        let (pixels, index) = match mailbox.take() {
            Message::Frame(pixels, w, h, index) if (w, h) == (width, height) => (pixels, index),
            Message::Frame(pixels, w, h, index) => (Arc::new(fit(&pixels, w, h, width, height)), index),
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
    } else {
        // fixme: placeholder copy
        return Err("the video got no frames".into());
    }
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder(dir: &Path, name: &str, fps: u32, epoch: Instant, renderer: &Renderer) -> Recorder {
        Recorder::start(&dir.join(name).to_string_lossy(), 16, 16, fps, epoch, renderer, Arc::new(|| {})).unwrap()
    }

    #[test]
    fn recorders_sharing_an_epoch_are_due_together_and_take_one_frame_per_slot() {
        let epoch = Instant::now();
        let dir = std::env::temp_dir().join(format!("testingterm-slots-{}", std::process::id()));
        let renderer = Renderer::start().unwrap();
        let mut fast = recorder(&dir, "60.mp4", 60, epoch, &renderer);
        let mut slow = recorder(&dir, "30.mp4", 30, epoch, &renderer);
        let at = Instant::now();
        fast.take(at, false);
        slow.take(at, false);
        let (fast_slot, slow_slot) = (slot(epoch, 60, at), slot(epoch, 30, at));
        let fast_next = fast.next_due().unwrap();
        let slow_next = slow.next_due().unwrap();
        assert!(!fast.due(fast_next - Duration::from_nanos(1)));
        assert!(fast.due(fast_next));
        assert_eq!(slot(epoch, 60, fast_next), fast_slot + 1);
        assert_eq!(slot(epoch, 30, slow_next), slow_slot + 1);
        assert_eq!(slot(epoch, 60, slow_next), 2 * (slow_slot + 1));
        assert!(fast.due(slow_next));
        drop((fast, slow));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn slots_missed_while_the_encoder_is_busy_count_as_dropped() {
        let epoch = Instant::now();
        let dir = std::env::temp_dir().join(format!("testingterm-dropped-{}", std::process::id()));
        let renderer = Renderer::start().unwrap();
        let mut recorder = recorder(&dir, "busy.mp4", 10, epoch, &renderer);
        let at = |slot: u64| epoch + Duration::from_millis(100 * slot + 50);
        let held = recorder.take(at(1), false);
        assert!(recorder.busy());
        recorder.fall_behind(at(1));
        recorder.fall_behind(at(3));
        held.mailbox.busy.store(false, Ordering::Release);
        recorder.take(at(5), false);
        assert_eq!(recorder.dropped, 3, "slots 2, 3 and 4 kept the frame from slot 1");
        drop(recorder);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_last_frame_replaces_a_waiting_one_but_never_the_first() {
        let mailbox = Mailbox::new(Arc::new(|| {}));
        let frame = |index| Message::Frame(Arc::new(vec![0; 4]), 1, 1, index);
        let index = |message| match message {
            Message::Frame(_, _, _, index) => index,
            Message::Finish(_) => unreachable!(),
        };
        mailbox.put(frame(0));
        mailbox.put(frame(1));
        assert_eq!(index(mailbox.take()), 0);
        mailbox.put_last(frame(2));
        assert_eq!(mailbox.replaced.load(Ordering::Relaxed), 1);
        assert_eq!(index(mailbox.take()), 2);

        let fresh = Mailbox::new(Arc::new(|| {}));
        fresh.put(frame(0));
        fresh.put_last(frame(2));
        assert_eq!(fresh.replaced.load(Ordering::Relaxed), 0);
        assert_eq!([index(fresh.take()), index(fresh.take())], [0, 2]);
    }
}
