use std::fs::File;
use std::io::BufWriter;
use std::path::Path;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mp4::{AvcConfig, MediaConfig, Mp4Config, Mp4Sample, Mp4Writer, TrackConfig, TrackType};

use crate::h264::H264;
use crate::raster::{Frame, Image, Overlay, Painter, Style};
use crate::screen::{Cell, Screen};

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
    Frame(Arc<Frame>, u64),
    Held(Vec<HeldFrame>),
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
    // Bytes of held frames that are not drawn yet.
    held: AtomicUsize,
    // Nobody wants the video any more, so the encoder can stop early.
    discarded: AtomicBool,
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
            held: AtomicUsize::new(0),
            discarded: AtomicBool::new(false),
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
        if let (true, Message::Frame(_, last)) = (self.started.load(Ordering::Relaxed), &message) {
            let mut skipped = 0;
            queue.retain(|m| match m {
                Message::Frame(_, index) => {
                    skipped += (index < last) as u64;
                    false
                }
                Message::Held(_) | Message::Finish(_) => true,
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
            self.free();
        }
        message
    }

    fn free(&self) {
        // SeqCst pairs with fall_behind's store-then-check, so either the engine sees the encoder free or the encoder sees it waiting.
        self.busy.store(false, Ordering::SeqCst);
        if self.waiting.swap(false, Ordering::SeqCst) {
            (self.wake)();
        }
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
    pub title: String,
    pub style: Style,
}

// A held recorder with this much starts its encoder and from then on takes a frame when the encoder has made room for it.
const HELD_BYTES: usize = 64 * 1024 * 1024;

// A snapshot that shares every row it can with the one before, so a frame costs about as much memory as the rows that changed in it.
#[derive(Clone)]
struct HeldFrame {
    index: u64,
    bytes: usize,
    // Without its cells, which are in `rows`.
    screen: Screen,
    rows: Vec<Arc<[Cell]>>,
    images: Vec<Image>,
    overlay: Option<Overlay>,
    cursor: bool,
    title: String,
    style: Style,
}

impl HeldFrame {
    fn draw(mut self, painter: &mut Option<(Style, Painter)>) -> Frame {
        self.screen.cells = self.rows.iter().flat_map(|row| row.iter().cloned()).collect();
        painter_for(painter, self.style).render(&self.screen, &self.images, self.overlay.as_ref(), self.cursor, &self.title)
    }
}

// The frames of a video that is only drawn and encoded once somebody wants it.
struct Held {
    file: std::path::PathBuf,
    size: (u32, u32),
    frames: Vec<HeldFrame>,
    // The last frame, which the next one shares rows with even when the encoder already has it, and its screen.
    last: Option<(HeldFrame, Arc<Screen>)>,
}

impl Held {
    // Returns how much memory the frame takes.
    fn push(&mut self, index: u64, snapshot: &Snapshot) -> usize {
        let last = self.last.as_ref().map(|(last, _)| last);
        if self.last.as_ref().is_some_and(|(last, screen)| {
            Arc::ptr_eq(screen, &snapshot.screen) && last.overlay == snapshot.overlay && last.images == snapshot.images && last.cursor == snapshot.cursor && last.title == snapshot.title && last.style == snapshot.style
        }) {
            return 0;
        }
        let screen = &*snapshot.screen;
        let before = last.map_or(&[][..], |last| &last.rows);
        let mut bytes = std::mem::size_of::<HeldFrame>() + std::mem::size_of_val(&snapshot.images[..]);
        let rows = screen
            .cells
            .chunks(screen.cols.max(1) as usize)
            .enumerate()
            .map(|(at, row)| {
                bytes += std::mem::size_of::<Arc<[Cell]>>();
                // Scrolled rows are the same ones in another place.
                if let Some(same) = before.get(at).into_iter().chain(before).find(|other| ***other == *row) {
                    return same.clone();
                }
                bytes += std::mem::size_of_val(row) + row.iter().filter(|cell| !cell.text.is_empty()).map(|cell| cell.text.len().max(16)).sum::<usize>();
                Arc::from(row)
            })
            .collect();
        let known = |image: &Image| last.is_some_and(|last| last.images.iter().any(|other| Arc::ptr_eq(&other.pixels, &image.pixels)));
        bytes += snapshot.images.iter().filter(|image| !known(image)).map(|image| image.pixels.len()).sum::<usize>();
        let frame = HeldFrame {
            index,
            bytes,
            screen: Screen { cells: Vec::new(), composition: screen.composition.clone(), ..*screen },
            rows,
            images: snapshot.images.clone(),
            overlay: snapshot.overlay.clone(),
            cursor: snapshot.cursor,
            title: snapshot.title.clone(),
            style: snapshot.style,
        };
        self.last = Some((frame.clone(), snapshot.screen.clone()));
        self.frames.push(frame);
        bytes
    }
}

enum Job {
    // A frame tagged with a profile's id adds its render's start and end to the renderer's times, for that profile.
    Frame(Snapshot, Vec<Target>, Option<u64>),
    Finish(Arc<Mailbox>, u64),
}

// Renders video frames off the engine thread; one render feeds every recorder that wanted that frame.
pub struct Renderer {
    sender: Sender<Job>,
    times: Arc<Mutex<Vec<(u64, Instant, Instant)>>>,
}

impl Renderer {
    pub fn start() -> Result<Renderer, String> {
        let (sender, receiver) = channel::<Job>();
        let times = Arc::new(Mutex::new(Vec::new()));
        let rendered = times.clone();
        // A panic here would leave every recording without frames, so it takes the engine down like a panic on its own thread.
        let run = move || {
            if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| render(receiver, &rendered))).is_err() {
                std::process::abort();
            }
        };
        std::thread::Builder::new().name("video render".into()).spawn(run).map_err(|e| e.to_string())?;
        Ok(Renderer { sender, times })
    }

    pub fn frame(&self, snapshot: Snapshot, targets: Vec<Target>, profile: Option<u64>) {
        let _ = self.sender.send(Job::Frame(snapshot, targets, profile));
    }

    pub fn take_times(&self) -> Vec<(u64, Instant, Instant)> {
        std::mem::take(&mut *self.times.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

fn painter_for(painter: &mut Option<(Style, Painter)>, style: Style) -> &mut Painter {
    if painter.as_ref().is_some_and(|(drawn, _)| *drawn != style) {
        *painter = None;
    }
    &mut painter.get_or_insert_with(|| (style, Painter::with_style(style))).1
}

fn render(receiver: Receiver<Job>, times: &Mutex<Vec<(u64, Instant, Instant)>>) {
    let mut painter: Option<(Style, Painter)> = None;
    for job in receiver {
        let (snapshot, targets, profile) = match job {
            Job::Frame(snapshot, targets, profile) => (snapshot, targets, profile),
            Job::Finish(mailbox, end) => {
                mailbox.put(Message::Finish(end));
                continue;
            }
        };
        let painter = painter_for(&mut painter, snapshot.style);
        let started = Instant::now();
        let frame = painter.render(&snapshot.screen, &snapshot.images, snapshot.overlay.as_ref(), snapshot.cursor, &snapshot.title);
        if let Some(profile) = profile {
            times.lock().unwrap_or_else(|e| e.into_inner()).push((profile, started, Instant::now()));
        }
        let frame = Arc::new(frame);
        for target in targets {
            let message = Message::Frame(frame.clone(), target.index);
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
    // None for a held recorder, which draws its own frames.
    jobs: Option<Sender<Job>>,
    held: Option<Held>,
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
        // H.264 needs even sizes; a headed window can be odd, and `fit` pads its frames.
        let (width, height) = (width + width % 2, height + height % 2);
        let mailbox = Arc::new(Mailbox::new(wake));
        let inbox = mailbox.clone();
        let worker = std::thread::Builder::new()
            .name("recorder".into())
            .spawn(move || encode(Video::new(file_path, width, height, fps)?, || Ok(inbox.take())))
            .map_err(|e| e.to_string())?;
        let started = Instant::now();
        Ok(Recorder {
            path: path.to_string(),
            mailbox,
            jobs: Some(renderer.sender.clone()),
            held: None,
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

    // Keeps the frames in memory and draws and encodes them at `end`, or never when it is discarded.
    pub fn hold(path: &str, width: u32, height: u32, fps: u32, epoch: Instant, wake: Arc<dyn Fn() + Send + Sync>) -> Recorder {
        let fps = fps.max(1);
        let started = Instant::now();
        Recorder {
            path: path.to_string(),
            mailbox: Arc::new(Mailbox::new(wake)),
            jobs: None,
            held: Some(Held { file: Path::new(path).to_path_buf(), size: (width + width % 2, height + height % 2), frames: Vec::new(), last: None }),
            worker: None,
            started,
            fps,
            epoch,
            first_slot: slot(epoch, fps, started),
            last_slot: None,
            end_frame: 0,
            ended: false,
            behind_since: None,
            dropped: 0,
        }
    }

    pub fn holds(&self) -> bool {
        self.held.is_some()
    }

    pub fn due(&self, now: Instant) -> bool {
        self.last_slot.is_none_or(|last| slot(self.epoch, self.fps, now) > last)
    }

    pub fn next_due(&self) -> Option<Instant> {
        self.last_slot.map(|last| self.epoch + Duration::from_nanos(((last + 1) * 1_000_000_000).div_ceil(self.fps as u64)))
    }

    pub fn busy(&self) -> bool {
        match self.held {
            Some(_) => self.mailbox.held.load(Ordering::SeqCst) >= HELD_BYTES,
            None => self.mailbox.busy.load(Ordering::SeqCst),
        }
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

    fn sample(&mut self, now: Instant) -> u64 {
        let slot = slot(self.epoch, self.fps, now.max(self.started));
        if let Some(since) = self.behind_since.take() {
            self.dropped += slot.saturating_sub(since);
        }
        self.last_slot = Some(slot);
        slot - self.first_slot
    }

    pub fn take(&mut self, now: Instant, last: bool) -> Target {
        let index = self.sample(now);
        self.mailbox.busy.store(true, Ordering::SeqCst);
        Target { mailbox: self.mailbox.clone(), index, last }
    }

    pub fn keep(&mut self, now: Instant, snapshot: &Snapshot) {
        let index = self.sample(now);
        let Some(held) = &mut self.held else { return };
        let bytes = held.push(index, snapshot);
        let before = self.mailbox.held.fetch_add(bytes, Ordering::SeqCst);
        if self.worker.is_some() || before + bytes >= HELD_BYTES {
            self.encode_held();
        }
    }

    fn encode_held(&mut self) {
        let Some(held) = &mut self.held else { return };
        if held.frames.is_empty() {
            return;
        }
        self.mailbox.put(Message::Held(std::mem::take(&mut held.frames)));
        if self.worker.is_none() {
            let (file, (width, height), fps, inbox) = (held.file.clone(), held.size, self.fps, self.mailbox.clone());
            self.worker = std::thread::Builder::new().name("recorder".into()).spawn(move || encode_held(Video::new(file, width, height, fps)?, &inbox)).ok();
        }
    }

    // Drops a held video, along with any part of it that is already in the file.
    pub fn discard(mut self) {
        self.ended = true;
        if let Some(worker) = self.worker.take() {
            self.mailbox.discarded.store(true, Ordering::Relaxed);
            self.mailbox.put(Message::Finish(0));
            let _ = worker.join();
        }
        // An earlier run may have kept a video here, which would look like this one's.
        let _ = std::fs::remove_file(&self.path);
    }

    // Queued behind any frame still being rendered for this recorder; `join` waits for the file.
    pub fn end(&mut self, cap: Option<Instant>) {
        let now = Instant::now();
        let end = cap.map_or(now, |cap| cap.min(now)).max(self.started);
        let end_nanos = end.duration_since(self.epoch).as_nanos() * self.fps as u128;
        self.end_frame = end_nanos.div_ceil(1_000_000_000) as u64 - self.first_slot;
        self.ended = true;
        match &self.jobs {
            Some(jobs) => {
                let _ = jobs.send(Job::Finish(self.mailbox.clone(), self.end_frame));
            }
            None => {
                self.encode_held();
                self.mailbox.put(Message::Finish(self.end_frame));
            }
        }
    }

    pub fn join(mut self) -> Result<Finished, String> {
        if !self.ended {
            self.end(None);
        }
        if self.held.is_some() && self.worker.is_none() {
            // fixme: placeholder copy
            return Err("the video could not be encoded".into());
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

fn fit(frame: &Frame, width: u32, height: u32) -> Vec<u8> {
    let mut out = vec![0u8; (width * height * 4) as usize];
    let bg = frame.background;
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(&[bg.r, bg.g, bg.b, 255]);
    }
    for y in 0..height.min(frame.height) {
        let n = (width.min(frame.width) * 4) as usize;
        let src = (y * frame.width * 4) as usize;
        let dst = (y * width * 4) as usize;
        out[dst..dst + n].copy_from_slice(&frame.pixels[src..src + n]);
    }
    out
}

// Averages each `by` x `by` block of pixels into one.
fn shrink(pixels: &[u8], width: u32, height: u32, by: u32) -> Vec<u8> {
    let (width, by) = (width as usize, by as usize);
    let (columns, rows) = (width / by, height as usize / by);
    let mut out = Vec::with_capacity(columns * rows * 4);
    for row in 0..rows {
        for column in 0..columns {
            let mut sum = [0u32; 4];
            for y in row * by..(row + 1) * by {
                let start = (y * width + column * by) * 4;
                for (at, value) in pixels[start..start + by * 4].iter().enumerate() {
                    sum[at % 4] += *value as u32;
                }
            }
            out.extend(sum.map(|value| (value / (by * by) as u32) as u8));
        }
    }
    out
}

struct Video {
    path: std::path::PathBuf,
    width: u32,
    height: u32,
    // A terminal too large for H.264 is drawn this many times smaller.
    shrink: u32,
    fps: u32,
    encoder: H264,
    writer: Option<Mp4Writer<BufWriter<File>>>,
    pending: Option<Pending>,
    sps: Vec<u8>,
    pps: Vec<u8>,
    next_free: u64,
}

impl Video {
    fn new(path: std::path::PathBuf, width: u32, height: u32, fps: u32) -> Result<Video, String> {
        let even = |size: u32, by: u32| size.div_ceil(by).next_multiple_of(2);
        let shrink = (1..).find(|by| crate::h264::fits(even(width, *by), even(height, *by))).unwrap_or(1);
        // openh264 rejects frames under 16 pixels on a side.
        let (width, height) = (even(width, shrink).max(16), even(height, shrink).max(16));
        let encoder = H264::new(width, height, fps)?;
        Ok(Video { path, width, height, shrink, fps, encoder, writer: None, pending: None, sps: Vec::new(), pps: Vec::new(), next_free: 0 })
    }

    fn write(writer: &mut Mp4Writer<BufWriter<File>>, sample: Pending, until: u64) -> Result<(), String> {
        let duration = until.saturating_sub(sample.start).max(1) as u32;
        writer
            .write_sample(1, &Mp4Sample { start_time: sample.start, duration, rendering_offset: 0, is_sync: sample.sync, bytes: sample.bytes.into() })
            .map_err(|e| e.to_string())
    }

    fn add(&mut self, frame: &Frame, index: u64) -> Result<(), String> {
        let (width, height) = (self.width * self.shrink, self.height * self.shrink);
        let fitted;
        let mut pixels = if (frame.width, frame.height) == (width, height) {
            &frame.pixels
        } else {
            fitted = fit(frame, width, height);
            &fitted
        };
        let small;
        if self.shrink > 1 {
            small = shrink(pixels, width, height, self.shrink);
            pixels = &small;
        }
        let mut sample = Vec::new();
        let mut sync = false;
        for unit in self.encoder.encode(pixels)? {
            match unit.first().map(|b| b & 0x1f) {
                Some(7) => self.sps = unit.to_vec(),
                Some(8) => self.pps = unit.to_vec(),
                Some(kind) => {
                    sync |= kind == 5;
                    sample.extend((unit.len() as u32).to_be_bytes());
                    sample.extend_from_slice(unit);
                }
                None => {}
            }
        }
        if sample.is_empty() {
            return Ok(());
        }
        let writer = match &mut self.writer {
            Some(writer) => writer,
            None => {
                let file = File::create(&self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
                let mp4_config = Mp4Config {
                    major_brand: "isom".parse().unwrap(),
                    minor_version: 512,
                    compatible_brands: ["isom", "iso2", "avc1", "mp41"].iter().map(|b| b.parse().unwrap()).collect(),
                    timescale: self.fps,
                };
                let mut created = Mp4Writer::write_start(BufWriter::new(file), &mp4_config).map_err(|e| e.to_string())?;
                created
                    .add_track(&TrackConfig {
                        track_type: TrackType::Video,
                        timescale: self.fps,
                        language: "und".into(),
                        media_conf: MediaConfig::AvcConfig(AvcConfig {
                            width: self.width as u16,
                            height: self.height as u16,
                            seq_param_set: self.sps.clone(),
                            pic_param_set: self.pps.clone(),
                        }),
                    })
                    .map_err(|e| e.to_string())?;
                self.writer.insert(created)
            }
        };
        let start = index.max(self.next_free);
        if let Some(previous) = self.pending.take() {
            Video::write(writer, previous, start)?;
        }
        self.next_free = start + 1;
        self.pending = Some(Pending { bytes: sample, start, sync });
        Ok(())
    }

    fn finish(mut self, mut end: u64) -> Result<u64, String> {
        // fixme: placeholder copy
        let writer = self.writer.as_mut().ok_or("the video got no frames")?;
        if let Some(last) = self.pending.take() {
            end = end.max(last.start + 1);
            Video::write(writer, last, end)?;
        }
        writer.write_end().map_err(|e| e.to_string())?;
        Ok(end)
    }
}

fn encode(mut video: Video, mut next: impl FnMut() -> Result<Message, String>) -> Result<u64, String> {
    loop {
        match next()? {
            Message::Frame(frame, index) => video.add(&frame, index)?,
            Message::Held(_) => unreachable!("held frames are drawn before they are encoded"),
            Message::Finish(end) => return video.finish(end),
        }
    }
}

fn encode_held(video: Video, mailbox: &Mailbox) -> Result<u64, String> {
    std::thread::scope(|scope| {
        // Drawing runs only a few frames ahead of the encoder: a drawn frame is megabytes, a held one kilobytes.
        let (sender, drawn) = sync_channel(2);
        scope.spawn(move || {
            let mut painter = None;
            loop {
                match mailbox.take() {
                    Message::Held(frames) => {
                        for held in frames {
                            if !mailbox.discarded.load(Ordering::Relaxed) {
                                let (index, bytes) = (held.index, held.bytes);
                                let frame = held.draw(&mut painter);
                                if sender.send(Message::Frame(Arc::new(frame), index)).is_err() {
                                    return;
                                }
                                mailbox.held.fetch_sub(bytes, Ordering::SeqCst);
                                mailbox.free();
                            }
                        }
                    }
                    last => {
                        let _ = sender.send(last);
                        return;
                    }
                }
            }
        });
        encode(video, || drawn.recv().map_err(|_| "recorder crashed".to_string()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recorder(dir: &Path, name: &str, fps: u32, epoch: Instant, renderer: &Renderer) -> Recorder {
        Recorder::start(&dir.join(name).to_string_lossy(), 16, 16, fps, epoch, renderer, Arc::new(|| {})).unwrap()
    }

    #[test]
    fn shrinking_averages_each_block() {
        let row = |values: [u8; 4]| values.into_iter().flat_map(|v| [v, 0, 255, 255]).collect::<Vec<u8>>();
        let pixels = [row([0, 100, 10, 10]), row([100, 200, 10, 10])].concat();
        assert_eq!(shrink(&pixels, 4, 2, 2), [100, 0, 255, 255, 10, 0, 255, 255]);
    }

    #[test]
    fn a_long_one_row_terminal_is_padded_to_the_encoders_smallest_size() {
        let path = std::env::temp_dir().join(format!("testingterm-one-row-{}.mp4", std::process::id()));
        let mut video = Video::new(path.clone(), 4800, 26, 30).unwrap();
        assert_eq!((video.width, video.height), (2400, 16));
        let frame = Frame { width: 4800, height: 26, pixels: vec![255; 4800 * 26 * 4], background: Default::default() };
        video.add(&frame, 0).unwrap();
        assert_eq!(video.finish(1), Ok(1));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_smaller_frame_is_filled_with_its_background() {
        let frame = Frame { width: 2, height: 2, pixels: vec![9; 16], background: crate::config::Rgb::new(1, 2, 3) };
        let out = fit(&frame, 3, 3);
        let at = |x: usize, y: usize| &out[(y * 3 + x) * 4..][..4];
        assert_eq!((at(0, 0), at(2, 0), at(2, 2)), (&[9u8; 4][..], &[1u8, 2, 3, 255][..], &[1u8, 2, 3, 255][..]));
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
        let frame = |index| Message::Frame(Arc::new(Frame { width: 1, height: 1, pixels: vec![0; 4], background: Default::default() }), index);
        let index = |message| match message {
            Message::Frame(_, index) => index,
            Message::Held(_) | Message::Finish(_) => unreachable!(),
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

    fn snapshot(lines: &[&str]) -> Snapshot {
        let cell = |text: char| Cell {
            text: text.to_string(),
            fg: None,
            bg: None,
            bold: false,
            italic: false,
            faint: false,
            underline: 0,
            strike: false,
            overline: false,
            inverse: false,
            invisible: false,
            wide: false,
            spacer: false,
            link: false,
        };
        let screen = Screen {
            cols: lines[0].len() as u16,
            rows: lines.len() as u16,
            cells: lines.iter().flat_map(|line| line.chars().map(cell)).collect(),
            cursor: None,
            background: Default::default(),
            foreground: Default::default(),
            cursor_color: Default::default(),
            cursor_text: None,
            composition: None,
        };
        Snapshot { screen: Arc::new(screen), images: Vec::new(), overlay: None, cursor: false, title: String::new(), style: Painter::new(14.0, 1.0, 0).style() }
    }

    fn holding(name: &str) -> (std::path::PathBuf, Recorder) {
        let dir = std::env::temp_dir().join(format!("testingterm-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("held.mp4");
        (dir, Recorder::hold(&file.to_string_lossy(), 64, 64, 10, Instant::now(), Arc::new(|| {})))
    }

    #[test]
    fn held_frames_share_the_rows_that_did_not_change() {
        let (dir, mut recorder) = holding("shared-rows");
        let epoch = recorder.epoch;
        let at = |slot: u64| epoch + Duration::from_millis(100 * slot + 50);
        let times = [at(1), at(2), at(3), at(4)];
        let scrolled = snapshot(&["two", "new"]);
        recorder.keep(times[0], &snapshot(&["one", "two"]));
        let first = recorder.mailbox.held.load(Ordering::SeqCst);
        recorder.keep(times[1], &snapshot(&["one", "two"]));
        assert!(recorder.mailbox.held.load(Ordering::SeqCst) - first < first, "a frame with the same rows is smaller");
        recorder.keep(times[2], &scrolled);
        recorder.keep(times[3], &scrolled);
        let frames = &recorder.held.as_ref().unwrap().frames;
        assert_eq!(frames.len(), 3, "the same screen is not held twice");
        let titled = Snapshot { screen: scrolled.screen.clone(), title: "new".into(), ..snapshot(&["two", "new"]) };
        recorder.keep(at(5), &titled);
        let frames = &recorder.held.as_ref().unwrap().frames;
        assert_eq!(frames.len(), 4, "a new title is a new frame");
        assert!(Arc::ptr_eq(&frames[0].rows[0], &frames[1].rows[0]));
        assert!(Arc::ptr_eq(&frames[1].rows[1], &frames[2].rows[0]), "a scrolled row is shared too");
        recorder.discard();
        assert!(std::fs::read_dir(&dir).unwrap().next().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_held_recorder_past_its_limit_encodes_what_it_has_and_goes_on() {
        let (dir, mut recorder) = holding("held-limit");
        let epoch = recorder.epoch;
        let at = |slot: u64| epoch + Duration::from_millis(100 * slot + 50);
        recorder.keep(at(1), &snapshot(&["a"]));
        assert!(recorder.worker.is_none());
        recorder.mailbox.held.fetch_add(HELD_BYTES, Ordering::SeqCst);
        recorder.keep(at(2), &snapshot(&["b"]));
        assert!(recorder.worker.is_some() && recorder.held.as_ref().unwrap().frames.is_empty());
        assert!(recorder.busy());
        recorder.mailbox.held.fetch_sub(HELD_BYTES, Ordering::SeqCst);
        assert!(!recorder.busy());
        recorder.keep(at(3), &snapshot(&["c"]));
        recorder.end(None);
        let path = recorder.path.clone();
        let done = recorder.join().unwrap();
        assert_eq!(done.dropped, 0);
        let video = mp4::read_mp4(File::open(&path).unwrap()).unwrap();
        assert_eq!(video.sample_count(1).unwrap(), 3);

        let mut again = Recorder::hold(&path, 64, 64, 10, epoch, Arc::new(|| {}));
        again.keep(at(1), &snapshot(&["a"]));
        again.encode_held();
        again.discard();
        assert!(!Path::new(&path).exists(), "a discarded video leaves no file, not even an older one");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_held_video_that_was_never_encoded_is_an_error() {
        let (dir, mut recorder) = holding("never-encoded");
        recorder.end(None);
        assert!(recorder.join().is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
