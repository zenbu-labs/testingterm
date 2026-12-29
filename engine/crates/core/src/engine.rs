use std::collections::HashMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ghostty_vt::{ffi, ActiveScreen, ColorScheme, KeyEncoder, KittyImageFormat, MouseEncoder, MouseEvent, Terminal};
use serde_json::{json, Value};

use crate::config::{Config, Rgb, Theme};
use crate::dialog::Dialogs;
use crate::events::{ClientId, Event, Sender};
use crate::frames::{Capture, Found, PixelSpec, StoredPixels, Sync};
use crate::input;
use crate::output::{write_png, Recorder, Renderer, Snapshot};
use crate::profile::Profile;
use crate::pty::Pty;
use crate::raster::{Caption, Frame, Image, Overlay, Painter};
use crate::resume::{Host as _, Resume};
use crate::screen::{composition_cells, Composition, Reader, Screen};
use crate::usage;

const DEFAULT_TIMEOUT: u64 = 5_000;
const CAPTION_MS: u64 = 1_200;
const RIPPLE_MS: u64 = 450;
const RESUME_OWNER_CHECK: Duration = Duration::from_millis(250);
const RESUME_OWNER_EXIT: Duration = Duration::from_secs(3);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Checking {
    All,
    Frame,
    Status,
}

enum Condition {
    Text(String),
    Gone(String),
    // The next texts of the client's watch with this id, which is waiting for the pattern shown.
    Watch(u64, String),
    Idle(Duration),
    Stable(Duration),
    Exit,
    Title(String),
    Dialog,
    // A read deferred until what tests can read has changed since `after`, answered then or at the deadline.
    Changed { after: u64, op: String, request: Value },
}

// The screens (or history) a client is matching against its own pattern. They are kept while the client is busy with earlier ones, so a frame followed by another right away is still seen.
struct Watch {
    client: ClientId,
    id: u64,
    scrollback: bool,
    started: Instant,
    deadline: Instant,
    unseen: std::collections::VecDeque<String>,
    last: Option<String>,
    over: bool,
}

// A client that falls further behind than this loses the oldest texts, but never the last one.
const WATCHED_BYTES: usize = 16 * 1024 * 1024;

struct Recording {
    recorder: Recorder,
    file: std::path::PathBuf,
    version: u64,
    // Started with the terminal (record: true, --video, new --record): only closing the terminal stops it.
    launch: bool,
}

fn join_recordings(recordings: Vec<Recording>) -> Vec<Result<Value, String>> {
    recordings.into_iter().map(|r| r.recorder.join().map(|done| json!({ "path": done.path, "durationMs": done.duration_ms, "droppedFrames": done.dropped }))).collect()
}

// Two spellings of one file (through a symlinked folder, say) would have two encoders truncating it.
fn real_file(path: &str, create: bool) -> Result<std::path::PathBuf, String> {
    let path = std::path::Path::new(path);
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(std::path::Path::new("."));
    if create {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
    Ok(path.file_name().map_or(dir.clone(), |name| dir.join(name)))
}

// The last presented frame, besides its cells: the reader's state is not updated while an update is open, so it still has those.
#[derive(Default)]
struct Presented {
    version: u64,
    cursor: Option<Rgb>,
    graphics: Option<u64>,
    images: Vec<Image>,
    composition: Option<(String, Vec<(char, bool)>)>,
}

struct Wait {
    client: ClientId,
    id: Value,
    condition: Condition,
    deadline: Instant,
    started: Instant,
    scrollback: bool,
}

// Input is encoded when its chunk is written, so it sees the terminal modes the program has set by then.
enum Input {
    None,
    Text(String),
    Key(input::Key, String),
    Paste(String),
    // The user pressed the paste shortcut: a kitty paste event under mode 5522, otherwise the clipboard's text.
    PasteClipboard,
    Mouse(Value, Option<Along>),
    Compose(String),
    KeyDown(input::Key, String),
    KeyUp(input::Key, String),
}

// A point in the unit the caller gave. Cells become pixels when the input is sent, at the cell size of that moment.
#[derive(Clone, Copy)]
enum Spot {
    Pixel(f64, f64),
    Cell(f64, f64),
}

struct Along {
    from: Spot,
    to: Spot,
    step: u64,
    steps: u64,
}

type KeyEncoding = fn(&Terminal, &mut KeyEncoder, &input::Key, bool) -> Result<Vec<u8>, String>;

struct Chunk {
    input: Input,
    gap: Duration,
    caption: Option<Caption>,
}

impl Chunk {
    fn new(input: Input, gap: Duration) -> Chunk {
        Chunk { input, gap, caption: None }
    }
}

struct Pending {
    client: ClientId,
    id: Value,
    value: Value,
    op: String,
    started: Instant,
    args: Option<Value>,
}

struct Queued {
    client: ClientId,
    request: u64,
    at: Instant,
    input: Input,
    caption: Option<Caption>,
    first: bool,
    reply: Option<Pending>,
}

#[derive(Default)]
struct Progress {
    written: bool,
    sent: Option<bool>,
    value: Option<Value>,
    error: Option<String>,
}

const MAX_DRAG_STEPS: u64 = 10_000;
const MAX_DRAG_DURATION_MS: f64 = 600_000.0;
const MAX_DELAY_MS: f64 = MAX_DRAG_DURATION_MS;
const MAX_REPEAT: u64 = 1000;
const MOUSE_ACTIONS: [&str; 6] = ["move", "down", "up", "click", "dblclick", "wheel"];

// More output than this held back by the output delay is applied early, oldest first, so a program that prints without end can't use up the memory.
const MAX_DELAYED_BYTES: usize = 64 * 1024 * 1024;

const VISIBLE_REPORT: &[u8] = b"\x1b[?999;1n";
const HIDDEN_REPORT: &[u8] = b"\x1b[?999;2n";

fn visibility_report(visible: bool) -> &'static [u8] {
    if visible { VISIBLE_REPORT } else { HIDDEN_REPORT }
}

const KEY_GAP: Duration = Duration::from_millis(5);
const ESCAPE_GAP: Duration = Duration::from_millis(60);
// From one click's release to the next press of a multi-click: inside every common double-click interval.
const CLICK_GAP: Duration = Duration::from_millis(50);

pub struct Engine {
    pub config: Config,
    theme: Theme,
    terminal: Terminal,
    reader: Reader,
    painter: Painter,
    pty: Pty,
    visible: Arc<AtomicBool>,
    keys: KeyEncoder,
    mouse: MouseEncoder,
    clients: HashMap<ClientId, Box<dyn Write + Send>>,
    waits: Vec<Wait>,
    watches: Vec<Watch>,
    inputs: std::collections::VecDeque<Queued>,
    input_ready: Instant,
    // The earliest the next request's input may follow the last input written.
    quiet_until: Instant,
    requests: u64,
    progress: Progress,
    exited_at: Option<Instant>,
    screen: Option<(u64, Arc<Screen>)>,
    // The input method's uncommitted text (Ghostty's preedit) and its codepoints with their widths.
    composition: Option<(String, Vec<(char, bool)>)>,
    // The type request committing a composition: all its text goes out as committed text, not keys.
    committing: Option<u64>,
    version: u64,
    // Titles drawn in the title bar while an update was open, which is no new version of the screen.
    held_titles: u64,
    hash: u64,
    last_output: Instant,
    output_delay: Duration,
    // Output read from the program but not applied yet, with when it was read. Empty unless there is an output delay.
    delayed: std::collections::VecDeque<(Instant, Vec<u8>)>,
    delayed_bytes: usize,
    last_change: Instant,
    graphics_hash: u64,
    output_done: bool,
    exit: Option<(Option<i32>, Option<String>)>,
    exit_announced: bool,
    recordings: Vec<Recording>,
    renderer: Option<Renderer>,
    wake: Arc<dyn Fn() + Send + std::marker::Sync>,
    profile: Option<Profile>,
    // Time spent in the VT parser on the output batch being written, kept only while profiling.
    parsing: Option<Duration>,
    pointer: Option<(f32, f32)>,
    held: Option<ffi::GhosttyMouseButton>,
    held_keys: input::Held,
    // The button of a click between its press and release, apart from one held by `down` or a drag.
    clicking: Option<ffi::GhosttyMouseButton>,
    ripple: Option<(f32, f32, Instant)>,
    caption: Option<(Caption, Instant)>,
    images: HashMap<(u32, u64), Arc<Vec<u8>>>,
    reports: Vec<Value>,
    filter: Option<crate::filter::Filter>,
    // Answers of the filter to send once `parsed` bytes of its output have been.
    filter_replies: std::collections::VecDeque<crate::filter::Reply>,
    parsed: usize,
    resume: Option<Resume>,
    resume_checked: Instant,
    capture: Option<Capture>,
    scanner: crate::frames::OutputScanner,
    status: crate::status::Status,
    dialogs: Dialogs,
    sync_cuts: Vec<(usize, Sync)>,
    sync_since: Option<Instant>,
    presented: Presented,
    captured: (u64, Vec<StoredPixels>),
    captures: u64,
    pub quit: bool,
    pub shown: u64,
    started: Instant,
    state: (u64, u64),
}

fn hash_screen(screen: &Screen, graphics: u64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for cell in &screen.cells {
        cell.text.hash(&mut hasher);
        cell.fg.map(|c| (c.r, c.g, c.b)).hash(&mut hasher);
        cell.bg.map(|c| (c.r, c.g, c.b)).hash(&mut hasher);
        (cell.bold, cell.italic, cell.inverse, cell.underline).hash(&mut hasher);
    }
    screen.cursor.map(|c| (c.col, c.row, c.visible)).hash(&mut hasher);
    screen.composition.hash(&mut hasher);
    graphics.hash(&mut hasher);
    hasher.finish()
}

fn set_color(terminal: &Terminal, option: ffi::GhosttyTerminalOption, color: Rgb) {
    let value = ffi::GhosttyColorRgb { r: color.r, g: color.g, b: color.b };
    unsafe {
        ffi::ghostty_terminal_set(terminal.raw(), option, (&value as *const ffi::GhosttyColorRgb).cast());
    }
}

// Compiled with JavaScript's syntax and rules, so a test's RegExp matches here exactly when it matches the text it reads.
fn apply_theme(terminal: &mut Terminal, theme: &Theme) -> Option<ColorScheme> {
    let mut palette = ghostty_vt::default_palette();
    for (slot, color) in palette.iter_mut().zip(&theme.palette) {
        *slot = ghostty_vt::RgbColor { r: color.r, g: color.g, b: color.b };
    }
    let _ = terminal.set_default_palette(&palette);
    set_color(terminal, ffi::GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, theme.foreground);
    set_color(terminal, ffi::GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, theme.background);
    set_color(terminal, ffi::GhosttyTerminalOption_GHOSTTY_TERMINAL_OPT_COLOR_CURSOR, theme.cursor);
    terminal.set_color_scheme(Some(if theme.is_dark() { ColorScheme::Dark } else { ColorScheme::Light }))
}

fn param<'a>(request: &'a Value, key: &str) -> Option<&'a Value> {
    request.get(key).filter(|v| !v.is_null())
}

fn text_param(request: &Value, key: &str) -> Option<String> {
    param(request, key).and_then(|v| v.as_str()).map(str::to_string)
}

// The gap after the press and after each of the `steps` moves: move i lands at duration * i / steps, then the release follows.
fn drag_schedule(steps: u64, duration_ms: f64) -> Vec<Duration> {
    let at = |i: u64| Duration::from_micros((duration_ms * 1000.0 * i as f64 / steps as f64).round() as u64);
    (0..=steps).map(|i| if duration_ms == 0.0 || i == steps { KEY_GAP } else { at(i + 1).saturating_sub(at(i)) }).collect()
}

fn fit_grid((width, height): (u32, u32), padding: u32, (cell_width, cell_height): (u32, u32)) -> (u16, u16) {
    let fit = |size: u32, cell: u32| (size.saturating_sub(2 * padding) / cell).clamp(1, u16::MAX as u32) as u16;
    (fit(width, cell_width), fit(height, cell_height))
}

fn bounded(request: &Value, key: &str, default: i64, min: i64, max: i64, name: &str) -> Result<i64, String> {
    match param(request, key) {
        None => Ok(default),
        // fixme: placeholder copy
        Some(v) => v.as_i64().filter(|n| (min..=max).contains(n)).ok_or_else(|| format!("{name} must be a whole number from {min} to {max}, got {v}")),
    }
}

// `[{ mime, data }]` with base64 data, in the order the caller listed them.
fn clipboard_entries(value: &Value) -> Result<ghostty_vt::ClipboardEntries, String> {
    use base64::Engine as _;
    // fixme: placeholder copy
    let bad = || "clipboard data must be a list of { mime, data } with base64 data".to_string();
    let mut entries: ghostty_vt::ClipboardEntries = Vec::new();
    for entry in value.as_array().ok_or_else(bad)? {
        let mime = entry.get("mime").and_then(Value::as_str).ok_or_else(bad)?;
        // fixme: placeholder copy
        if !ghostty_vt::valid_clipboard_mime(mime) {
            return Err(format!("clipboard MIME type {mime:?} can't be empty or contain spaces or control characters"));
        }
        let data = entry.get("data").and_then(Value::as_str).ok_or_else(bad)?;
        let data = base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| bad())?;
        ghostty_vt::upsert_clipboard_entry(&mut entries, mime.to_string(), data);
    }
    Ok(entries)
}

fn unknown_mouse_action(action: &str) -> String {
    // fixme: placeholder copy
    format!("unknown mouse action \"{action}\" (move, down, up, click, dblclick, wheel)")
}

impl Engine {
    pub fn new(config: Config, events: Sender) -> Result<Engine, String> {
        let debug = std::env::var_os("TESTINGTERM_DEBUG").is_some();
        let t0 = Instant::now();
        config.capabilities.validate()?;
        crate::config::font_size(Some(config.font_size), config.font_size)?;
        let output_delay = crate::config::output_delay(Some(config.output_delay), config.output_delay)?;
        let mark = |label: &str| if debug { eprintln!("[engine] {label} {:.2}ms", t0.elapsed().as_secs_f64() * 1000.0) };
        let theme = config.theme.resolve()?;
        let mut painter = Painter::new(config.font_size as f32, config.scale, config.padding);
        painter.blank_kitty_placeholders = config.capabilities.kitty_graphics();
        if config.title_bar {
            painter.add_title_bar();
        }
        let metrics = painter.metrics();
        let cell = (metrics.width, metrics.height);
        mark("fonts");
        // An OSC7577_TOKEN the caller put in env is what the program sees, so reports are checked against it.
        let resume_token = if config.capabilities.program_resume() {
            Some(match config.env.get("OSC7577_TOKEN") {
                Some(token) if crate::resume::valid_token(token) => token.clone(),
                // fixme: placeholder copy
                Some(_) => return Err("OSC7577_TOKEN in env must be 22 to 64 characters of A-Z, a-z, 0-9, - and _".into()),
                // fixme: placeholder copy
                None => crate::resume::new_token().map_err(|e| format!("could not read /dev/urandom for the OSC 7577 token: {e}"))?,
            })
        } else {
            None
        };
        let wake = events.waker();
        let pty = Pty::spawn(&config, cell, events, resume_token.as_deref())?;
        mark("pty");
        let mut terminal = Terminal::new(config.cols, config.rows, config.scrollback).map_err(|e| e.to_string())?;
        terminal.resize(config.cols, config.rows, cell.0, cell.1).map_err(|e| e.to_string())?;
        apply_theme(&mut terminal, &theme);
        let caps = &config.capabilities;
        let policy = ghostty_vt::ClipboardPolicy { read: caps.clipboard_read(), write: caps.clipboard(), kitty: caps.kitty_clipboard() };
        terminal.set_clipboard_policy(policy).map_err(|e| e.to_string())?;
        if let Some(reply) = config.capabilities.xtversion() {
            terminal.set_xtversion(&reply).map_err(|e| e.to_string())?;
        }
        if config.capabilities.kitty_graphics() {
            let _ = terminal.enable_kitty_graphics();
            let _ = terminal.set_kitty_source_forwarding(false);
        }
        if !config.capabilities.graphemes() {
            let _ = terminal.mode_set(2027, false);
        }
        let writer = pty.writer.clone();
        let visible = Arc::new(AtomicBool::new(config.visible));
        let reported = visible.clone();
        terminal
            .set_write_pty_callback(move |bytes| {
                // libghostty answers mode 2033 and CSI ? 998 n as always visible; swap in the state set_visible keeps.
                let bytes = if bytes == VISIBLE_REPORT { visibility_report(reported.load(Ordering::Relaxed)) } else { bytes };
                writer.write(bytes);
            })
            .map_err(|e| e.to_string())?;
        mark("terminal");
        let now = Instant::now();
        let profile = config.profile.as_deref().map(|path| Profile::start(path, pty.program.clone(), false));
        let mut engine = Engine {
            theme,
            terminal,
            reader: Reader::new()?,
            painter,
            keys: {
                let mut keys = KeyEncoder::new().map_err(|e| e.to_string())?;
                keys.set_macos_option_as_alt(true);
                keys
            },
            mouse: MouseEncoder::new().map_err(|e| e.to_string())?,
            pty,
            visible,
            clients: HashMap::new(),
            waits: Vec::new(),
            watches: Vec::new(),
            inputs: std::collections::VecDeque::new(),
            input_ready: now,
            quiet_until: now,
            requests: 0,
            progress: Progress::default(),
            exited_at: None,
            screen: None,
            composition: None,
            committing: None,
            version: 1,
            held_titles: 0,
            state: (0, 0),
            hash: 0,
            last_output: now,
            output_delay,
            delayed: std::collections::VecDeque::new(),
            delayed_bytes: 0,
            last_change: now,
            graphics_hash: 0,
            output_done: false,
            exit: None,
            exit_announced: false,
            recordings: Vec::new(),
            renderer: None,
            wake,
            profile,
            parsing: None,
            pointer: None,
            held: None,
            held_keys: input::Held::default(),
            clicking: None,
            ripple: None,
            caption: None,
            images: HashMap::new(),
            reports: Vec::new(),
            filter: crate::filter::Filter::new(config.capabilities.clone()),
            filter_replies: Default::default(),
            parsed: 0,
            resume: resume_token.map(Resume::new),
            resume_checked: now,
            capture: None,
            scanner: Default::default(),
            status: Default::default(),
            dialogs: Default::default(),
            sync_cuts: Vec::new(),
            sync_since: None,
            presented: Presented::default(),
            captured: (0, Vec::new()),
            captures: 0,
            quit: false,
            shown: 0,
            started: now,
            config,
        };
        engine.presented();
        if let Some(path) = engine.config.record.clone() {
            engine.start_recording(&path, engine.config.fps, true)?;
        }
        Ok(engine)
    }

    fn apply_output(&mut self, bytes: &[u8]) {
        let started = self.profile.is_some().then(Instant::now);
        self.parsing = started.map(|_| Duration::ZERO);
        match &mut self.filter {
            Some(filter) => {
                let mut out = Vec::with_capacity(bytes.len());
                let mut replies = Vec::new();
                filter.process(bytes, &mut out, &mut replies);
                let received = std::mem::take(&mut filter.resume_reports);
                self.filter_replies = replies.into();
                self.parsed = 0;
                self.write_output(&out);
                for (_, reply) in std::mem::take(&mut self.filter_replies) {
                    self.pty.write(&reply);
                }
                if let Some(resume) = &mut self.resume {
                    for received in received {
                        resume.receive(received, &crate::resume::System);
                    }
                }
            }
            None => self.write_output(bytes),
        }
        self.last_output = Instant::now();
        let parse = self.parsing.take();
        if let (Some(profile), Some(started), Some(parse)) = (&mut self.profile, started, parse) {
            profile.output(bytes.len(), started, parse);
        }
    }

    fn apply_delayed(&mut self, due: impl Fn(Instant) -> bool) {
        while self.delayed.front().is_some_and(|(read, _)| due(*read)) {
            self.apply_oldest();
        }
    }

    fn apply_due_output(&mut self, now: Instant) {
        let delay = self.output_delay;
        self.apply_delayed(|read| read + delay <= now);
    }

    // A wait for `quiet` of quiet can't end before output read by the end of its first `quiet` is applied. Later output follows the wait's own rule, so a program that never stops printing doesn't hold it forever.
    fn holds_output_for(&self, wait: &Wait, quiet: Duration) -> bool {
        self.delayed.front().is_some_and(|(read, _)| *read <= wait.started + quiet)
    }

    fn hold_output(&mut self, read: Instant, bytes: Vec<u8>) {
        self.delayed_bytes += bytes.len();
        self.delayed.push_back((read, bytes));
        while self.delayed_bytes > MAX_DELAYED_BYTES {
            self.apply_oldest();
        }
    }

    fn apply_oldest(&mut self) {
        if let Some((_, bytes)) = self.delayed.pop_front() {
            self.delayed_bytes -= bytes.len();
            self.apply_output(&bytes);
        }
    }

    fn set_output_delay(&mut self, request: &Value) -> Result<Value, String> {
        self.output_delay = crate::config::output_delay(param(request, "ms").and_then(|v| v.as_f64()), request.get("ms").unwrap_or(&Value::Null))?;
        self.apply_due_output(Instant::now());
        Ok(json!({}))
    }

    pub fn handle(&mut self, event: Event) {
        // A request must see every output that was due before it, even when the engine is late.
        self.apply_due_output(Instant::now());
        match event {
            Event::Output(_, bytes) if self.output_delay.is_zero() || self.exit.is_some() => self.apply_output(&bytes),
            Event::Output(read, bytes) => self.hold_output(read, bytes),
            Event::OutputEnd => {
                self.apply_delayed(|_| true);
                self.output_done = true;
                if self.exit.is_some() {
                    self.status.drop_running();
                }
                // Nothing can end an open update once the program's output is over, so it is presented now rather than after the timeout.
                if self.updating() {
                    self.end_sync();
                    self.presented();
                }
            }
            Event::Exited(code, signal) => {
                self.pty.writer.close();
                self.apply_delayed(|_| true);
                if let (Some(resume), Some(pid)) = (&mut self.resume, self.pty.pid) {
                    resume.owner_exited(pid as i32);
                }
                self.exited_at = Some(Instant::now());
                if self.output_done {
                    self.status.drop_running();
                }
                if let Some(profile) = &mut self.profile {
                    profile.program_exited();
                }
                self.exit = Some(match signal {
                    Some(signal) => (None, Some(signal_name(&signal))),
                    None => (code, None),
                });
                self.end_dialogs();
            }
            Event::Connected(id, writer) => {
                self.clients.insert(id, writer);
            }
            Event::Disconnected(id) => {
                self.clients.remove(&id);
                self.waits.retain(|w| w.client != id);
                self.watches.retain(|w| w.client != id);
                self.abandon_inputs(|q| q.client == id);
                self.drop_dialogs(id);
                if id == 0 && !self.config.keep_alive {
                    self.quit = true;
                }
            }
            Event::Request(client, line) => self.request(client, &line),
        }
    }

    fn finished(&self) -> bool {
        self.exit.is_some() && self.output_done
    }

    fn send(&mut self, client: ClientId, message: Value) {
        if let Some(writer) = self.clients.get_mut(&client) {
            let mut line = serde_json::to_vec(&message).unwrap_or_default();
            line.push(b'\n');
            if writer.write_all(&line).and_then(|_| writer.flush()).is_err() {
                self.clients.remove(&client);
            }
        }
    }

    fn reply(&mut self, client: ClientId, id: Value, result: Result<Value, String>) {
        let message = match result {
            Ok(Value::Object(mut map)) => {
                map.insert("id".into(), id);
                map.insert("ok".into(), Value::Bool(true));
                Value::Object(map)
            }
            Ok(other) => json!({ "id": id, "ok": true, "value": other }),
            Err(error) => json!({ "id": id, "ok": false, "error": error }),
        };
        self.send(client, message);
    }

    fn fail_with_screen(&mut self, client: ClientId, id: Value, error: String) {
        let text = self.screen().text();
        let exited = self.finished();
        self.send(client, json!({ "id": id, "ok": false, "error": error, "screen": text, "exited": exited }));
    }

    fn request(&mut self, client: ClientId, line: &str) {
        let request: Value = match serde_json::from_str(line) {
            Ok(value) => value,
            Err(error) => {
                // fixme: placeholder copy
                self.reply(client, Value::Null, Err(format!("bad request: {error}")));
                return;
            }
        };
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let op = request.get("op").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let started = Instant::now();
        let result = match op.as_str() {
            "ping" => Ok(json!({})),
            "info" => Ok(self.info()),
            "processes" => Ok(self.processes()),
            "screen" | "scrollback" | "find" | "pixels" | "resume" | "clipboard" | "status" => return self.start_read(client, id, op, request, started),
            "compose" if self.finished() => {
                self.set_composition(&text_param(&request, "text").unwrap_or_default());
                Ok(json!({}))
            }
            "type" | "press" | "paste" | "mouse" | "drag" | "compose" | "keyDown" | "keyUp" => {
                let prepared = match self.exited_error() {
                    Some(error) => Err(error),
                    None => match op.as_str() {
                        "compose" => Ok(Self::compose(&request)),
                        "type" => self.type_text(&request),
                        "press" => self.press(&request),
                        "keyDown" | "keyUp" => Self::hold_key(&request, op == "keyDown"),
                        "paste" => self.paste(&request),
                        "drag" => self.drag(&request),
                        _ => self.mouse_op(&request),
                    },
                };
                let args = self.profile.is_some().then(|| request.clone());
                let pending = Pending { client, id, value: json!({}), op, started, args };
                match prepared {
                    Ok((chunks, value)) => self.enqueue(chunks, Pending { value, ..pending }),
                    Err(error) => self.answer(pending, Err(error), Instant::now()),
                }
                return;
            }
            "scroll" => {
                let lines = param(&request, "lines").and_then(|v| v.as_i64()).unwrap_or(0);
                self.terminal.scroll_viewport_delta(lines as isize);
                self.version += 1;
                self.presented();
                Ok(json!({}))
            }
            "resize" => self.resize(&request),
            "fontSize" => self.set_font_size(&request),
            "focus" => {
                let focused = param(&request, "focused").and_then(|v| v.as_bool()).unwrap_or(true);
                if self.terminal.mode_get(1004).unwrap_or(false) {
                    self.pty.write(if focused { b"\x1b[I" } else { b"\x1b[O" });
                }
                Ok(json!({}))
            }
            "visibility" => self.set_visible(&request),
            "outputDelay" => self.set_output_delay(&request),
            "signal" => self.pty.signal(&text_param(&request, "signal").unwrap_or_else(|| "INT".into())).map(|_| json!({})),
            "wait" => return self.start_wait(client, id, &request),
            "dialog" => return self.dialog_op(client, id, &request),
            "screenshot" => self.screenshot(&request),
            "record" => self.record_op(&request),
            "frames" if text_param(&request, "action").as_deref() == Some("stop") => return self.request_stop(client, id),
            "frames" => self.frames_op(&request),
            "profile" => self.profile_op(&request),
            "theme" => match serde_json::from_value::<crate::config::ThemeSpec>(request.get("theme").cloned().unwrap_or(Value::Null)).map_err(|e| e.to_string()).and_then(|spec| spec.resolve()) {
                Ok(theme) => {
                    let before = apply_theme(&mut self.terminal, &theme);
                    // Mode 2031: tell subscribed programs when the color scheme flips, like a terminal following the OS.
                    if before.is_some_and(|scheme| scheme == ColorScheme::Dark) != theme.is_dark() && self.terminal.mode_get(2031).unwrap_or(false) {
                        self.pty.write(if theme.is_dark() { b"\x1b[?997;1n" } else { b"\x1b[?997;2n" });
                    }
                    self.theme = theme;
                    self.version += 1;
                    self.presented();
                    Ok(json!({ "background": self.theme.background.hex(), "foreground": self.theme.foreground.hex() }))
                }
                Err(error) => Err(error),
            },
            "report" => {
                self.reports.push(request.get("result").cloned().unwrap_or(Value::Null));
                Ok(json!({}))
            }
            "reports" => Ok(json!({ "reports": self.reports })),
            "close" => {
                let summary = self.shutdown(param(&request, "keepVideo").and_then(|v| v.as_bool()) != Some(false));
                self.reply(client, id, Ok(summary));
                self.quit = true;
                return;
            }
            // fixme: placeholder copy
            other => Err(format!("unknown op \"{other}\"")),
        };
        if let Some(profile) = &mut self.profile {
            if !matches!(op.as_str(), "info" | "processes" | "ping" | "reports" | "frames") {
                let args = request.clone();
                profile.span(1, &op, started, Instant::now(), args);
            }
        }
        self.reply(client, id, result);
    }

    // Every read answers with the state version it saw. With `after`, it is answered once the version has moved past that (or at `timeout`), so a test can check each new state instead of polling.
    fn start_read(&mut self, client: ClientId, id: Value, op: String, request: Value, started: Instant) {
        if op == "clipboard" {
            if let Some(text) = text_param(&request, "text") {
                self.terminal.set_clipboard(Some(text.into_bytes()));
            } else if let Some(entries) = param(&request, "data").filter(|v| v.is_array()) {
                match clipboard_entries(entries) {
                    Ok(entries) => self.terminal.set_clipboard_data(Some(entries)),
                    Err(error) => return self.reply(client, id, Err(error)),
                }
            }
        }
        if let Some(after) = param(&request, "after").and_then(|v| v.as_u64()) {
            if self.state_version() == after {
                let timeout = param(&request, "timeout").and_then(|v| v.as_u64()).unwrap_or(DEFAULT_TIMEOUT);
                let condition = Condition::Changed { after, op, request };
                self.waits.push(Wait { client, id, condition, deadline: started + Duration::from_millis(timeout), started, scrollback: false });
                return;
            }
        }
        let result = self.read(&op, &request);
        if let Some(profile) = self.profile.as_mut().filter(|_| matches!(op.as_str(), "scrollback" | "find" | "pixels")) {
            profile.span(1, &op, started, Instant::now(), request);
        }
        self.reply(client, id, result);
    }

    fn read(&mut self, op: &str, request: &Value) -> Result<Value, String> {
        let mut value = match op {
            "screen" => Ok(self.screen_json(request)),
            "scrollback" => self.scrollback().map(|text| json!({ "text": text })),
            "find" => self.find(request),
            "pixels" => self.pixels(request),
            "resume" => self.resume_json(),
            "clipboard" => Ok(self.clipboard_json(request)),
            "status" => Ok(self.status.json(param(request, "reports").and_then(|v| v.as_bool()) == Some(true))),
            // fixme: placeholder copy
            other => Err(format!("{other} is not a read")),
        }?;
        value["version"] = json!(self.state_version());
        value["exited"] = json!(self.finished());
        Ok(value)
    }

    // Moves on when anything a test reads changes: the presented frame, the title, the clipboard, the resume record, a status report or the program's exit.
    fn state_version(&mut self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.presented.version.hash(&mut hasher);
        self.terminal.title().hash(&mut hasher);
        self.terminal.clipboard_generation().hash(&mut hasher);
        self.finished().hash(&mut hasher);
        self.resume.as_ref().and_then(Resume::record).hash(&mut hasher);
        self.status.changes().hash(&mut hasher);
        let hash = hasher.finish();
        if hash != self.state.1 {
            self.state = (self.state.0 + 1, hash);
        }
        self.state.0
    }

    // The presented screen: what a real terminal shows. While a synchronized update is open that is the frame from before it opened.
    pub fn screen(&mut self) -> &Screen {
        let presented = self.kept();
        let version = presented.map_or(self.version, |p| p.version);
        if self.screen.as_ref().is_none_or(|(v, _)| *v != version) {
            let (updated, cursor, graphics, composition) = match presented {
                Some(p) => (Ok(()), p.cursor, p.graphics, p.composition.clone()),
                None => (self.reader.update(&self.terminal), self.cursor_color(), self.terminal.kitty_graphics_fingerprint().ok(), self.composition.clone()),
            };
            let mut screen = updated.and_then(|_| self.reader.read(cursor)).unwrap_or_else(|_| Screen {
                cols: self.config.cols,
                rows: self.config.rows,
                cells: vec![Default::default(); self.config.cols as usize * self.config.rows as usize],
                cursor: None,
                background: self.theme.background,
                foreground: self.theme.foreground,
                cursor_color: self.theme.cursor,
                cursor_text: None,
                composition: None,
            });
            if let (Some((text, cells)), Some(cursor)) = (&composition, screen.cursor) {
                screen.composition = Some(Composition::place(text, cells, cursor, screen.cols));
            }
            // A failed read keeps the last graphics hash so it does not look like a change.
            if let Some(graphics) = graphics {
                self.graphics_hash = graphics;
            }
            let hash = hash_screen(&screen, self.graphics_hash);
            if hash != self.hash {
                self.hash = hash;
                self.last_change = Instant::now();
            }
            screen.cursor_text = self.theme.cursor_text;
            self.screen = Some((version, Arc::new(screen)));
        }
        &self.screen.as_ref().unwrap().1
    }

    // The frame reads see, when it is already kept: the one an open update hides behind, or the latest one presented if nothing changed since.
    fn kept(&self) -> Option<&Presented> {
        (self.updating() || self.presented.version == self.version).then_some(&self.presented)
    }

    fn cursor_color(&self) -> Option<Rgb> {
        self.terminal.effective_cursor_color().ok().flatten().map(|c| Rgb::new(c.r, c.g, c.b))
    }

    fn info(&mut self) -> Value {
        let metrics = self.painter.metrics();
        let (width, height) = self.painter.size(self.config.cols, self.config.rows);
        json!({
            "pid": std::process::id(),
            "programPid": self.program_pid(),
            "cols": self.config.cols,
            "rows": self.config.rows,
            "cellWidth": metrics.width,
            "cellHeight": metrics.height,
            "fontSize": self.config.font_size,
            "width": width,
            "height": height,
            "padding": self.painter.padding,
            "titleBarHeight": self.painter.title_bar_height(),
            "scale": self.config.scale,
            "title": self.terminal.title(),
            "exited": self.finished(),
            "exitCode": self.exit.as_ref().and_then(|e| e.0),
            "recordings": self.recordings.iter().map(|r| r.recorder.path.clone()).collect::<Vec<_>>(),
            "profiling": self.profile.as_ref().map(|p| p.path.clone()),
            "uptimeMs": self.started.elapsed().as_millis() as u64,
            "visible": self.visible.load(Ordering::Relaxed),
        })
    }

    fn program_pid(&self) -> Option<u32> {
        self.pty.program.live_pid()
    }

    fn processes(&self) -> Value {
        let Some(root) = self.program_pid() else { return json!({ "processes": [] }) };
        let processes: Vec<Value> = usage::tree(root)
            .into_iter()
            .filter(|(pid, _)| usage::exists(*pid) && !usage::zombie(*pid))
            .map(|(pid, parent)| {
                let ppid = if pid == root { std::process::id() } else { parent };
                json!({ "pid": pid, "ppid": ppid, "name": usage::name(pid) })
            })
            .collect();
        json!({ "processes": processes })
    }

    fn screen_json(&mut self, request: &Value) -> Value {
        let styles = param(request, "styles").and_then(|v| v.as_bool()).unwrap_or(false);
        let alt = self.terminal.active_screen().ok() == Some(ActiveScreen::Alternate);
        let title = self.terminal.title();
        let mouse = self.terminal.mouse_tracking_enabled().unwrap_or(false);
        let paste = self.terminal.mode_get(2004).unwrap_or(false);
        let paste_events = self.config.capabilities.kitty_clipboard() && self.terminal.mode_get(5522).unwrap_or(false);
        let kitty = self.terminal.kitty_keyboard_flags().unwrap_or(0);
        let visibility = self.terminal.mode_get(2033).unwrap_or(false);
        let finished = self.finished();
        let exit = self.exit.clone();
        let screen = self.screen();
        let mut value = json!({
            "text": screen.text(),
            "lines": screen.lines(),
            "cols": screen.cols,
            "rows": screen.rows,
            "cursor": screen.cursor.map(|c| json!({ "col": c.col, "row": c.row, "visible": c.visible })),
            "composition": screen.composition.as_ref().map(|c| json!({ "text": c.text, "col": c.col, "row": c.row, "width": c.width })),
            "title": title,
            "altScreen": alt,
            "mouseTracking": mouse,
            "bracketedPaste": paste,
            "pasteEvents": paste_events,
            "kittyKeyboard": kitty,
            "visibilityReports": visibility,
            "exited": finished,
            "exitCode": if finished { exit.as_ref().and_then(|e| e.0) } else { None },
            "signal": if finished { exit.as_ref().and_then(|e| e.1.clone()) } else { None },
        });
        if styles {
            value["styles"] = screen.styled();
        }
        value
    }

    fn find(&mut self, request: &Value) -> Result<Value, String> {
        let text = text_param(request, "text");
        let Some(text) = text else {
            // fixme: placeholder copy
            return if param(request, "rows").is_some() { Ok(self.rows()) } else { Err("find needs text or rows".into()) };
        };
        let exact = param(request, "exact").and_then(|v| v.as_bool()).unwrap_or(false);
        let metrics = self.painter.metrics();
        let (pad, top) = (self.painter.padding as f64, self.painter.top() as f64);
        let screen = self.screen();
        let mut matches = Vec::new();
        for row in 0..screen.rows {
            let mut line = String::new();
            let mut columns: Vec<(usize, u16)> = Vec::new();
            for col in 0..screen.cols {
                let cell = screen.cell(col, row);
                if cell.spacer {
                    continue;
                }
                columns.push((line.len(), col));
                if cell.text.is_empty() { line.push(' ') } else { line.push_str(&cell.text) }
            }
            let column_at = |byte: usize| columns.iter().rev().find(|(b, _)| *b <= byte).map_or(0, |(_, c)| *c);
            for m in line.match_indices(text.as_str()).map(|(at, text)| at..at + text.len()).filter(|m| !m.is_empty()) {
                if exact && !(line[..m.start].chars().next_back().is_none_or(char::is_whitespace) && line[m.end..].chars().next().is_none_or(char::is_whitespace)) {
                    continue;
                }
                let start = column_at(m.start);
                let last = column_at(m.end - 1);
                let end = last + if screen.cell(last, row).wide { 2 } else { 1 };
                let width = end - start;
                let x = pad + start as f64 * metrics.width as f64;
                let y = top + row as f64 * metrics.height as f64;
                let w = width as f64 * metrics.width as f64;
                let h = metrics.height as f64;
                matches.push(json!({
                    "text": &line[m],
                    "row": row,
                    "col": start,
                    "width": width,
                    "x": x, "y": y, "w": w, "h": h,
                    "center": { "x": x + w / 2.0, "y": y + h / 2.0 },
                }));
            }
        }
        Ok(json!({ "matches": matches }))
    }

    // Each row up to the last cell the program wrote, for clients that match patterns themselves. `cells` has every cell's length in UTF-16 units, column and width, and is left out when they are all 1 and the column is the index.
    fn rows(&mut self) -> Value {
        let metrics = self.painter.metrics();
        let (pad, top) = (self.painter.padding, self.painter.top());
        let screen = self.screen();
        let mut rows = Vec::new();
        for row in 0..screen.rows {
            let Some(end) = (0..screen.cols).rev().find(|col| !screen.cell(*col, row).text.is_empty()) else { continue };
            let mut line = String::new();
            let mut cells = Vec::new();
            for col in 0..=end {
                let cell = screen.cell(col, row);
                if cell.spacer {
                    continue;
                }
                let text = if cell.text.is_empty() { " " } else { &cell.text };
                line.push_str(text);
                cells.push((text.encode_utf16().count(), col, if cell.wide { 2 } else { 1 }));
            }
            let plain = cells.iter().enumerate().all(|(at, cell)| *cell == (1, at as u16, 1));
            rows.push(if plain { json!({ "row": row, "text": line }) } else { json!({ "row": row, "text": line, "cells": cells }) });
        }
        json!({ "rows": rows, "cell": { "width": metrics.width, "height": metrics.height }, "left": pad, "top": top })
    }

    fn scrollback(&mut self) -> Result<String, String> {
        let total = self.terminal.total_rows().map_err(|e| e.to_string())?;
        let cols = self.config.cols;
        if total == 0 {
            return Ok(String::new());
        }
        let text = self.terminal.read_text_screen((0, 0), (cols.saturating_sub(1), total as u32 - 1), false).map_err(|e| e.to_string())?;
        Ok(text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim_end().to_string())
    }

    fn show_caption(&mut self, caption: Caption) {
        self.caption = Some((caption, Instant::now()));
        self.version += 1;
    }

    fn encode_text(&mut self, text: &str) -> Result<Vec<u8>, String> {
        if self.terminal.kitty_keyboard_flags().unwrap_or(0) == 0 {
            return Ok(text.replace('\n', "\r").into_bytes());
        }
        let mut bytes = Vec::new();
        for c in text.chars() {
            bytes.extend(input::encode(&self.terminal, &mut self.keys, &input::char_key(c), false)?);
        }
        Ok(bytes)
    }

    fn exited_error(&self) -> Option<String> {
        if !self.finished() {
            return None;
        }
        let code = self.exit.as_ref().and_then(|e| e.0).map_or_else(|| self.exit.as_ref().and_then(|e| e.1.clone()).unwrap_or_default(), |c| format!("code {c}"));
        // fixme: placeholder copy
        Some(format!("the program has exited ({code}), so there is nothing to send input to"))
    }

    fn enqueue(&mut self, mut chunks: Vec<Chunk>, pending: Pending) {
        let now = Instant::now();
        // A request's own pacing (a type delay) only spaces its chunks; the next request follows its last one after a key gap.
        if let Some(last) = chunks.last_mut() {
            last.gap = KEY_GAP;
        }
        if chunks.is_empty() {
            chunks.push(Chunk::new(Input::None, Duration::ZERO));
        }
        let mut times = Vec::with_capacity(chunks.len());
        let mut at = self.input_ready.max(now);
        for chunk in &chunks {
            times.push(at);
            let Some(next) = at.checked_add(chunk.gap) else {
                // fixme: placeholder copy
                return self.answer(pending, Err("this input would take too long to send".into()), now);
            };
            at = next;
        }
        let count = chunks.len();
        let client = pending.client;
        let request = self.requests;
        self.requests += 1;
        let mut pending = Some(pending);
        for (index, (chunk, at)) in chunks.into_iter().zip(times).enumerate() {
            let reply = if index + 1 == count { pending.take() } else { None };
            self.inputs.push_back(Queued { client, request, at, input: chunk.input, caption: chunk.caption, first: index == 0, reply });
        }
        self.input_ready = at;
        self.flush_inputs(now);
    }

    fn answer(&mut self, pending: Pending, result: Result<Value, String>, now: Instant) {
        self.reply(pending.client, pending.id, result);
        if let (Some(profile), Some(args)) = (&mut self.profile, pending.args) {
            profile.span(1, &pending.op, pending.started, now, args);
        }
    }

    // A request that got any of its input to the program before it exited still succeeds; one that got none fails.
    fn finish(&mut self, pending: Pending, exited: Option<String>, now: Instant) {
        let progress = std::mem::take(&mut self.progress);
        let result = match (progress.error, exited) {
            (Some(error), _) => Err(error),
            (None, Some(error)) if !progress.written => Err(error),
            _ => Ok(match (progress.value, progress.sent) {
                (Some(mut value), Some(sent)) => {
                    value["sent"] = json!(sent);
                    value
                }
                (Some(value), None) => value,
                (None, _) => pending.value.clone(),
            }),
        };
        self.answer(pending, result, now);
    }

    // Each Vec is one write to the pty, as the real terminal queues them (a bracketed paste is its start marker, the text and its end marker).
    fn encode_input(&mut self, input: Input, request: u64) -> Result<(Vec<Vec<u8>>, Option<Value>), String> {
        match input {
            Input::None => Ok((Vec::new(), None)),
            Input::Text(text) => {
                if self.composition.is_some() {
                    self.committing = Some(request);
                    self.set_composition("");
                }
                if self.committing == Some(request) {
                    // A newline still presses Enter, after the text before it is committed.
                    let mut bytes = Vec::new();
                    for (i, part) in text.split('\n').enumerate() {
                        if i > 0 {
                            bytes.extend(self.encode_text("\n")?);
                        }
                        bytes.extend(input::commit(&self.terminal, &mut self.keys, part)?);
                    }
                    return Ok((vec![bytes], None));
                }
                Ok((vec![self.encode_text(&text)?], None))
            }
            Input::Key(key, spec) => {
                self.held_keys.check_free(&key, &spec)?;
                Ok((vec![input::encode(&self.terminal, &mut self.keys, &key.with_mods(self.held_keys.mods()), self.composition.is_some())?], None))
            }
            Input::KeyDown(key, spec) => {
                let events = self.held_keys.down(&key, &spec)?;
                self.encode_keys(&events, input::encode_down)
            }
            Input::KeyUp(key, spec) => {
                let events = self.held_keys.up(&key, &spec)?;
                self.encode_keys(&events, input::encode_up)
            }
            Input::Compose(text) => {
                self.set_composition(&text);
                Ok((Vec::new(), None))
            }
            Input::Paste(text) => {
                let (bytes, bracketed) = self.encode_paste(&text);
                Ok((bytes, Some(json!({ "bracketed": bracketed }))))
            }
            Input::PasteClipboard => {
                if let Some(event) = self.terminal.paste_event().map_err(|e| e.to_string())? {
                    return Ok((vec![event], Some(json!({ "bracketed": false, "event": true }))));
                }
                let text = self.terminal.clipboard().map(|bytes| String::from_utf8_lossy(bytes).into_owned()).unwrap_or_default();
                let (bytes, bracketed) = if text.is_empty() { (Vec::new(), false) } else { self.encode_paste(&text) };
                Ok((bytes, Some(json!({ "bracketed": bracketed, "event": false }))))
            }
            Input::Mouse(request, along) => {
                let (bytes, value) = self.perform_mouse(&request, along.as_ref())?;
                self.progress.sent = Some(self.progress.sent.unwrap_or(false) || !bytes.is_empty());
                Ok((vec![bytes], Some(value)))
            }
        }
    }

    // Each event is its own write, and one the program didn't ask for writes nothing.
    fn encode_keys(&mut self, events: &[input::Key], encode: KeyEncoding) -> Result<(Vec<Vec<u8>>, Option<Value>), String> {
        let composing = self.composition.is_some();
        let mut writes = Vec::new();
        for key in events {
            writes.push(encode(&self.terminal, &mut self.keys, key, composing)?);
        }
        writes.retain(|bytes| !bytes.is_empty());
        Ok((writes, None))
    }

    fn flush_inputs(&mut self, now: Instant) {
        if let Some(error) = self.exited_error().filter(|_| !self.inputs.is_empty()) {
            for queued in std::mem::take(&mut self.inputs) {
                if queued.first {
                    self.progress = Progress::default();
                }
                if let Some(pending) = queued.reply {
                    self.finish(pending, Some(error.clone()), now);
                }
            }
            if self.held.take().is_some() | self.clicking.take().is_some() {
                self.version += 1;
                self.presented();
            }
            return;
        }
        while self.inputs.front().is_some_and(|q| q.at <= now) {
            let queued = self.inputs.pop_front().unwrap();
            if queued.first {
                self.progress = Progress::default();
            }
            if let Some(caption) = queued.caption {
                self.show_caption(caption);
            }
            let (mut reply, request) = (queued.reply, queued.request);
            self.quiet_until = now + KEY_GAP;
            // Input written late keeps its full gap to a click or wheel notch behind it, and to the next request when either is mouse input (a drag's own moves keep their schedule).
            let mouse = matches!(queued.input, Input::Mouse(..));
            if now > queued.at && self.inputs.front().is_some_and(|next| Self::split_mouse_event(&next.input) || (next.request != request && (mouse || matches!(next.input, Input::Mouse(..))))) {
                let late = now - queued.at;
                for next in &mut self.inputs {
                    next.at += late;
                }
                self.input_ready += late;
            } else if now > queued.at && self.inputs.is_empty() {
                self.input_ready = self.input_ready.max(now + KEY_GAP);
            }
            match self.encode_input(queued.input, request) {
                Ok((writes, value)) => {
                    for bytes in &writes {
                        self.pty.write(bytes);
                    }
                    self.progress.written = true;
                    if value.is_some() {
                        self.progress.value = value;
                    }
                    if writes == [b"\x1b"] {
                        self.after_escape(now);
                    }
                }
                Err(error) => {
                    self.progress.error = Some(error);
                    if reply.is_none() {
                        reply = self.drop_inputs(|q| q.request == request, now).pop();
                    }
                }
            }
            if let Some(pending) = reply {
                self.finish(pending, None, now);
            }
        }
    }

    // Unsent input is dropped and the input behind it moves up into the time it held; a drag cut short releases its button where the pointer is.
    fn drop_inputs(&mut self, dropped: impl Fn(&Queued) -> bool, now: Instant) -> Vec<Pending> {
        if !self.inputs.iter().any(&dropped) {
            return Vec::new();
        }
        let front = self.inputs.front().unwrap();
        let (front_at, cut_short) = (front.at, dropped(front) && !front.first);
        if cut_short {
            let cut = self.inputs.iter().take_while(|q| q.request == front.request).find_map(|q| match &q.input {
                Input::Mouse(request, _) => Some((Self::mouse_mods(request), Self::split_mouse_event(&q.input))),
                _ => None,
            });
            if let Some((mods, click)) = cut {
                self.release_held(mods, click, now);
            }
        }
        let mut queued = std::mem::take(&mut self.inputs).into_iter().peekable();
        let mut at = if cut_short { now.max(self.quiet_until) } else { front_at };
        let mut replies = Vec::new();
        while let Some(chunk) = queued.next() {
            let end = queued.peek().map_or(self.input_ready, |q| q.at);
            if !dropped(&chunk) {
                self.inputs.push_back(Queued { at, ..chunk });
                at += end.saturating_duration_since(chunk.at);
            } else if let Some(pending) = chunk.reply {
                replies.push(pending);
            }
        }
        self.input_ready = at;
        replies
    }

    fn abandon_inputs(&mut self, dropped: impl Fn(&Queued) -> bool) {
        let now = Instant::now();
        for pending in self.drop_inputs(dropped, now) {
            // fixme: placeholder copy
            self.answer(pending, Err("the terminal is closed".into()), now);
        }
    }

    // A click cut short releases only the button it pressed; a drag the button it holds.
    fn release_held(&mut self, mods: u16, click: bool, now: Instant) {
        let Some(button) = (if click { self.clicking.take() } else { self.held.take() }) else { return };
        if self.held == Some(button) {
            self.held = None;
        }
        if let Some(pointer) = self.pointer {
            if let Ok(bytes) = self.encode_mouse(ffi::GhosttyMouseAction_GHOSTTY_MOUSE_ACTION_RELEASE, Some(button), mods, pointer) {
                self.pty.write(&bytes);
                self.quiet_until = now + KEY_GAP;
            }
        }
        self.version += 1;
        self.presented();
    }

    // A lone ESC followed too soon by more input reads as alt+key, so whatever comes next waits.
    fn after_escape(&mut self, now: Instant) {
        let target = now + ESCAPE_GAP;
        self.quiet_until = target;
        match self.inputs.front().map(|q| q.at) {
            Some(next) if next < target => {
                let delay = target - next;
                for queued in &mut self.inputs {
                    queued.at += delay;
                }
                self.input_ready += delay;
            }
            Some(_) => {}
            None => self.input_ready = self.input_ready.max(target),
        }
    }

    fn type_text(&mut self, request: &Value) -> Result<(Vec<Chunk>, Value), String> {
        let text = text_param(request, "text").unwrap_or_default();
        let delay = match request.get("delay") {
            None => 0,
            // fixme: placeholder copy
            Some(v) => v.as_u64().filter(|d| *d as f64 <= MAX_DELAY_MS).ok_or_else(|| format!("type delay must be a whole number from 0 to {MAX_DELAY_MS} milliseconds (10 minutes), got {v}"))?,
        };
        let caption = Caption::new("type ", &text);
        let mut chunks = if delay == 0 {
            vec![Chunk::new(Input::Text(text), KEY_GAP)]
        } else {
            text.chars().map(|c| Chunk::new(Input::Text(c.to_string()), Duration::from_millis(delay))).collect()
        };
        if let Some(first) = chunks.first_mut() {
            first.caption = Some(caption);
        }
        Ok((chunks, json!({})))
    }

    // Queued like other input, so a key pressed before it is encoded with the composition that was showing then.
    fn compose(request: &Value) -> (Vec<Chunk>, Value) {
        let text = text_param(request, "text").unwrap_or_default();
        let caption = if text.is_empty() { Caption::new("", "end composition") } else { Caption::new("compose ", &text) };
        (vec![Chunk { input: Input::Compose(text), gap: KEY_GAP, caption: Some(caption) }], json!({}))
    }

    // Like Ghostty's preeditCallback: replaces the uncommitted text, or ends it when empty, and redraws; inside a synchronized update it shows when the update ends, as Ghostty renders nothing until then.
    fn set_composition(&mut self, text: &str) {
        let composition = (!text.is_empty()).then(|| (text.to_string(), composition_cells(text)));
        if composition == self.composition {
            return;
        }
        self.composition = composition;
        self.version += 1;
        self.presented();
    }

    fn press(&mut self, request: &Value) -> Result<(Vec<Chunk>, Value), String> {
        let keys: Vec<String> = match param(request, "keys") {
            Some(Value::Array(list)) => list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            Some(Value::String(key)) => vec![key.clone()],
            // fixme: placeholder copy
            _ => return Err("press needs keys, like \"Enter\" or \"ctrl+c\"".into()),
        };
        let count = bounded(request, "count", 1, 1, MAX_REPEAT as i64, "press count")? as u64;
        let mut chunks = Vec::new();
        for _ in 0..count {
            for key in &keys {
                let parsed = input::parse_key(key)?;
                chunks.push(Chunk::new(Input::Key(parsed, key.clone()), KEY_GAP));
            }
        }
        if let Some(first) = chunks.first_mut() {
            first.caption = Some(Caption::new("", &if count > 1 { format!("{} ×{count}", keys.join(" ")) } else { keys.join(" ") }));
        }
        Ok((chunks, json!({})))
    }

    fn hold_key(request: &Value, down: bool) -> Result<(Vec<Chunk>, Value), String> {
        // fixme: placeholder copy
        let spec = text_param(request, "key").ok_or("keyDown and keyUp need a key, like \"ctrl+c\" or \"shift\"")?;
        let key = input::parse_key(&spec)?;
        // fixme: placeholder copy
        let caption = Some(Caption::new(if down { "hold " } else { "release " }, &spec));
        let input = if down { Input::KeyDown(key, spec) } else { Input::KeyUp(key, spec) };
        Ok((vec![Chunk { input, gap: KEY_GAP, caption }], json!({})))
    }

    fn encode_paste(&self, text: &str) -> (Vec<Vec<u8>>, bool) {
        let bracketed = self.terminal.mode_get(2004).unwrap_or(false);
        let writes = if bracketed {
            vec![b"\x1b[200~".to_vec(), text.replace("\x1b[201~", "").into_bytes(), b"\x1b[201~".to_vec()]
        } else {
            vec![text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()]
        };
        (writes, bracketed)
    }

    fn paste(&mut self, request: &Value) -> Result<(Vec<Chunk>, Value), String> {
        let Some(text) = text_param(request, "text") else {
            let mimes: Vec<&str> = self.terminal.clipboard_data().unwrap_or_default().iter().map(|(mime, _)| mime.as_str()).collect();
            let label = if mimes.is_empty() { "paste (empty clipboard)".to_string() } else { format!("paste {}", mimes.join(", ")) };
            let caption = Some(Caption::new("", &label));
            return Ok((vec![Chunk { input: Input::PasteClipboard, gap: KEY_GAP, caption }], json!({})));
        };
        let caption = Some(Caption::new("", &format!("paste {} chars", text.chars().count())));
        Ok((vec![Chunk { input: Input::Paste(text), gap: KEY_GAP, caption }], json!({})))
    }

    fn clipboard_json(&self, request: &Value) -> Value {
        use base64::Engine as _;
        let text = self.terminal.clipboard().map(|bytes| String::from_utf8_lossy(bytes).into_owned());
        let mut value = json!({ "text": text });
        if param(request, "data").and_then(|v| v.as_bool()) == Some(true) {
            let entries: Vec<Value> = self
                .terminal
                .clipboard_data()
                .unwrap_or_default()
                .iter()
                .map(|(mime, data)| json!({ "mime": mime, "data": base64::engine::general_purpose::STANDARD.encode(data) }))
                .collect();
            value["data"] = json!(entries);
        }
        value
    }

    fn spot(request: &Value, name: &str) -> Result<Spot, String> {
        let x = param(request, "x").and_then(|v| v.as_f64());
        let y = param(request, "y").and_then(|v| v.as_f64());
        let (Some(x), Some(y)) = (x, y) else {
            // fixme: placeholder copy
            return Err(format!("{name} needs x and y"));
        };
        Ok(if param(request, "unit").and_then(|v| v.as_str()) == Some("cell") { Spot::Cell(x, y) } else { Spot::Pixel(x, y) })
    }

    fn place(&mut self, spot: Spot) -> (f64, f64) {
        let metrics = self.painter.metrics();
        let (pad, top) = (self.painter.padding as f64, self.painter.top() as f64);
        match spot {
            Spot::Pixel(x, y) => (x, y),
            Spot::Cell(col, row) => (pad + (col + 0.5) * metrics.width as f64, top + (row + 0.5) * metrics.height as f64),
        }
    }

    fn point(&mut self, request: &Value, name: &str) -> Result<(f32, f32), String> {
        let (x, y) = self.place(Self::spot(request, name)?);
        Ok((x as f32, y as f32))
    }

    fn mouse_button(request: &Value) -> ffi::GhosttyMouseButton {
        match text_param(request, "button").as_deref() {
            Some("right") => ffi::GhosttyMouseButton_GHOSTTY_MOUSE_BUTTON_RIGHT,
            Some("middle") => ffi::GhosttyMouseButton_GHOSTTY_MOUSE_BUTTON_MIDDLE,
            _ => ffi::GhosttyMouseButton_GHOSTTY_MOUSE_BUTTON_LEFT,
        }
    }

    fn mouse_mods(request: &Value) -> u16 {
        let mut mods = 0u16;
        if let Some(Value::Array(list)) = param(request, "mods") {
            for m in list.iter().filter_map(|v| v.as_str()) {
                mods |= match m {
                    "shift" => ffi::GHOSTTY_MODS_SHIFT,
                    "ctrl" | "control" => ffi::GHOSTTY_MODS_CTRL,
                    "alt" | "option" => ffi::GHOSTTY_MODS_ALT,
                    "cmd" | "super" => ffi::GHOSTTY_MODS_SUPER,
                    _ => 0,
                } as u16;
            }
        }
        mods
    }

    fn encode_mouse(&mut self, kind: ffi::GhosttyMouseAction, button: Option<ffi::GhosttyMouseButton>, mods: u16, (x, y): (f32, f32)) -> Result<Vec<u8>, String> {
        let metrics = self.painter.metrics();
        let (pad, top) = (self.painter.padding as f32, self.painter.top() as f32);
        self.mouse.set_from_terminal(&self.terminal);
        self.mouse.set_size(self.config.cols as u32 * metrics.width, self.config.rows as u32 * metrics.height, metrics.width, metrics.height);
        let mut event = MouseEvent::new().map_err(|e| e.to_string())?;
        event.set_action(kind);
        match button {
            Some(b) => event.set_button(b),
            None => event.clear_button(),
        }
        event.set_mods(mods | self.held_keys.mods());
        event.set_position(x - pad, y - top);
        self.mouse.encode(&event).map_err(|e| e.to_string())
    }

    // A point past the grid goes to its nearest edge cell, as in a real terminal where the pointer can't leave the window.
    fn on_grid(&mut self, (x, y): (f32, f32)) -> (f32, f32) {
        let metrics = self.painter.metrics();
        let (pad, top) = (self.painter.padding as f32, self.painter.top() as f32);
        let (right, bottom) = ((self.config.cols as u32 * metrics.width) as f32 - 1.0, (self.config.rows as u32 * metrics.height) as f32 - 1.0);
        (pad + (x - pad).clamp(0.0, right.max(0.0)), top + (y - top).clamp(0.0, bottom.max(0.0)))
    }

    fn check_mouse_options(request: &Value) -> Result<(), String> {
        if let Some(button) = param(request, "button").filter(|b| !matches!(b.as_str(), Some("left" | "right" | "middle"))) {
            // fixme: placeholder copy
            return Err(format!("unknown mouse button {button} (left, right, middle)"));
        }
        match param(request, "mods") {
            None => {}
            Some(Value::Array(list)) if list.iter().all(|m| matches!(m.as_str(), Some("shift" | "ctrl" | "control" | "alt" | "option" | "cmd" | "super"))) => {}
            // fixme: placeholder copy
            Some(mods) => return Err(format!("unknown mouse modifiers {mods} (a list of shift, ctrl, alt, cmd)")),
        }
        Ok(())
    }

    fn split_mouse_event(input: &Input) -> bool {
        matches!(input, Input::Mouse(request, None) if matches!(request["action"].as_str(), Some("press" | "release" | "wheel")))
    }

    fn mouse_op(&mut self, request: &Value) -> Result<(Vec<Chunk>, Value), String> {
        Self::spot(request, "mouse")?;
        let action = text_param(request, "action").unwrap_or_else(|| "click".into());
        if !MOUSE_ACTIONS.contains(&action.as_str()) {
            return Err(unknown_mouse_action(&action));
        }
        Self::check_mouse_options(request)?;
        let count = bounded(request, "count", 1, 1, MAX_REPEAT as i64, "click count")?;
        let delta = bounded(request, "deltaY", 3, -(MAX_REPEAT as i64), MAX_REPEAT as i64, "wheel deltaY")?;
        // Like a real terminal, every mouse event is its own write, so a program reads each one as it would a person's.
        let event = |action: &str, extra: Value, gap| {
            let mut event = request.clone();
            event["action"] = json!(action);
            if let (Value::Object(event), Value::Object(extra)) = (&mut event, extra) {
                event.extend(extra);
            }
            Chunk::new(Input::Mouse(event, None), gap)
        };
        let chunks = match action.as_str() {
            "click" | "dblclick" => {
                let clicks = if action == "dblclick" { 2 } else { count };
                (0..clicks).flat_map(|_| [event("press", json!({}), KEY_GAP), event("release", json!({}), CLICK_GAP)]).collect()
            }
            "wheel" if delta.abs() > 1 => (0..delta.abs()).map(|_| event("wheel", json!({ "deltaY": delta.signum() }), KEY_GAP)).collect(),
            _ => vec![Chunk::new(Input::Mouse(request.clone(), None), KEY_GAP)],
        };
        Ok((chunks, json!({})))
    }

    fn perform_mouse(&mut self, request: &Value, along: Option<&Along>) -> Result<(Vec<u8>, Value), String> {
        let action = text_param(request, "action").unwrap_or_default();
        let target = match along {
            Some(&Along { from, to, step, steps }) => {
                let ((x0, y0), (x1, y1)) = (self.place(from), self.place(to));
                // Multiplying before dividing keeps a move that falls on a cell boundary exactly on it, so it reports the cell it starts.
                let at = |a: f64, b: f64| (a + (b - a) * step as f64 / steps as f64) as f32;
                (at(x0, x1), at(y0, y1))
            }
            None => self.point(request, "mouse")?,
        };
        let (x, y) = self.on_grid(target);
        let button = Self::mouse_button(request);
        let mods = Self::mouse_mods(request);
        self.pointer = Some((x, y));
        self.version += 1;
        let mut bytes = Vec::new();
        let mut emit = |engine: &mut Engine, kind: ffi::GhosttyMouseAction, button: Option<ffi::GhosttyMouseButton>| -> Result<(), String> {
            bytes.extend(engine.encode_mouse(kind, button, mods, (x, y))?);
            Ok(())
        };
        let press = ffi::GhosttyMouseAction_GHOSTTY_MOUSE_ACTION_PRESS;
        let release = ffi::GhosttyMouseAction_GHOSTTY_MOUSE_ACTION_RELEASE;
        let motion = ffi::GhosttyMouseAction_GHOSTTY_MOUSE_ACTION_MOTION;
        match action.as_str() {
            "move" => emit(self, motion, self.held)?,
            "down" => {
                emit(self, press, Some(button))?;
                self.held = Some(button);
            }
            "up" => {
                self.held = None;
                emit(self, release, Some(button))?;
            }
            "press" => {
                emit(self, press, Some(button))?;
                self.clicking = Some(button);
                self.ripple = Some((x, y, Instant::now()));
            }
            "release" => {
                let released = emit(self, release, Some(button));
                self.clicking = None;
                if self.held == Some(button) {
                    self.held = None;
                }
                released?;
            }
            "wheel" => {
                let delta = bounded(request, "deltaY", 3, -(MAX_REPEAT as i64), MAX_REPEAT as i64, "wheel deltaY")?;
                let tracking = self.terminal.mouse_tracking_enabled().unwrap_or(false);
                let alt = self.terminal.active_screen().ok() == Some(ActiveScreen::Alternate);
                if tracking {
                    let wheel = if delta < 0 { ffi::GhosttyMouseButton_GHOSTTY_MOUSE_BUTTON_FOUR } else { ffi::GhosttyMouseButton_GHOSTTY_MOUSE_BUTTON_FIVE };
                    for _ in 0..delta.unsigned_abs() {
                        emit(self, press, Some(wheel))?;
                    }
                } else if alt {
                    let key = input::parse_key(if delta < 0 { "Up" } else { "Down" })?;
                    for _ in 0..delta.unsigned_abs() {
                        bytes.extend(input::encode(&self.terminal, &mut self.keys, &key, false)?);
                    }
                } else {
                    self.terminal.scroll_viewport_delta(delta as isize);
                }
            }
            other => return Err(unknown_mouse_action(other)),
        }
        let sent = !bytes.is_empty();
        let metrics = self.painter.metrics();
        let (pad, top) = (self.painter.padding as f32, self.painter.top() as f32);
        let (col, row) = (((x - pad) / metrics.width as f32) as u32, ((y - top) / metrics.height as f32) as u32);
        let value = json!({ "sent": sent, "col": col, "row": row, "mouseTracking": self.terminal.mouse_tracking_enabled().unwrap_or(false) });
        self.presented();
        Ok((bytes, value))
    }

    fn drag(&mut self, request: &Value) -> Result<(Vec<Chunk>, Value), String> {
        let steps = match request.get("steps") {
            None => 5,
            // fixme: placeholder copy
            Some(v) => v.as_u64().filter(|s| (1..=MAX_DRAG_STEPS).contains(s)).ok_or_else(|| format!("drag steps must be a whole number from 1 to {MAX_DRAG_STEPS}, got {v}"))?,
        };
        let duration = match request.get("duration") {
            None => 0.0,
            // fixme: placeholder copy
            Some(v) => v.as_f64().filter(|d| (0.0..=MAX_DRAG_DURATION_MS).contains(d)).ok_or_else(|| format!("drag duration must be from 0 to {MAX_DRAG_DURATION_MS} milliseconds (10 minutes), got {v}"))?,
        };
        let (Some(from), Some(to)) = (param(request, "from"), param(request, "to")) else {
            // fixme: placeholder copy
            return Err("drag needs from and to points".into());
        };
        let (from, to) = (Self::spot(from, "drag from")?, Self::spot(to, "drag to")?);
        Self::check_mouse_options(request)?;
        let (button, mods) = (param(request, "button").cloned(), param(request, "mods").cloned());
        let schedule = drag_schedule(steps, duration);
        let event = |action: &str, step: u64, gap| Chunk::new(Input::Mouse(json!({ "action": action, "button": button, "mods": mods }), Some(Along { from, to, step, steps })), gap);
        let mut chunks = vec![event("down", 0, schedule[0])];
        for (step, gap) in (1..=steps).zip(&schedule[1..]) {
            chunks.push(event("move", step, *gap));
        }
        chunks.push(event("up", steps, KEY_GAP));
        Ok((chunks, json!({})))
    }

    fn resize(&mut self, request: &Value) -> Result<Value, String> {
        let cols = param(request, "cols").and_then(|v| v.as_u64()).unwrap_or(self.config.cols as u64) as u16;
        let rows = param(request, "rows").and_then(|v| v.as_u64()).unwrap_or(self.config.rows as u64) as u16;
        let metrics = self.painter.metrics();
        self.terminal.resize(cols, rows, metrics.width, metrics.height).map_err(|e| e.to_string())?;
        self.painter.window = None;
        self.resized(cols, rows);
        Ok(json!({ "cols": cols, "rows": rows }))
    }

    // After the emulator took the new grid: tell the program and present it.
    fn resized(&mut self, cols: u16, rows: u16) {
        let metrics = self.painter.metrics();
        self.pty.resize(cols, rows, (metrics.width, metrics.height));
        self.config.cols = cols;
        self.config.rows = rows;
        self.pointer = self.pointer.map(|p| self.on_grid(p));
        self.ripple = self.ripple.map(|(x, y, at)| {
            let (x, y) = self.on_grid((x, y));
            (x, y, at)
        });
        self.end_sync();
        self.version += 1;
        self.presented();
    }

    // A zoom keeps the window's pixel size and fits as many of the new cells as it can; the leftover is margin.
    fn set_visible(&mut self, request: &Value) -> Result<Value, String> {
        // fixme: placeholder copy
        let visible = param(request, "visible").and_then(|v| v.as_bool()).ok_or("visibility needs visible: true or false")?;
        if self.visible.swap(visible, Ordering::Relaxed) != visible && self.terminal.mode_get(2033).unwrap_or(false) {
            self.pty.write(visibility_report(visible));
        }
        Ok(json!({}))
    }

    fn set_font_size(&mut self, request: &Value) -> Result<Value, String> {
        let points = crate::config::font_size(param(request, "points").and_then(|v| v.as_f64()), request.get("points").unwrap_or(&Value::Null))?;
        let before = self.painter.metrics();
        let window = self.painter.size(self.config.cols, self.config.rows);
        let fonts = self.painter.fonts_at(points as f32);
        let metrics = fonts.metrics;
        let (cols, rows) = fit_grid((window.0, window.1 - self.painter.title_bar_height()), self.painter.padding, (metrics.width, metrics.height));
        let changed = (metrics.width, metrics.height) != (before.width, before.height) || (cols, rows) != (self.config.cols, self.config.rows);
        if changed {
            self.terminal.resize(cols, rows, metrics.width, metrics.height).map_err(|e| e.to_string())?;
        }
        self.painter.use_fonts(fonts);
        self.painter.window = Some(window);
        self.config.font_size = points;
        if changed {
            self.resized(cols, rows);
        } else {
            self.version += 1;
            self.presented();
        }
        Ok(json!({ "cols": cols, "rows": rows, "cellWidth": metrics.width, "cellHeight": metrics.height }))
    }

    // Ghostty ends a synchronized update on resize and when it times out (resetSynchronizedOutput).
    fn end_sync(&mut self) {
        if self.sync_since.take().is_some() || self.updating() {
            let _ = self.terminal.mode_set(2026, false);
            self.version += 1;
        }
    }

    // A new frame is on screen (output outside an update, an update ending, or a change the test made). The reader keeps it, so an update that opens next hides behind it.
    fn presented(&mut self) {
        if self.updating() {
            return;
        }
        let _ = self.reader.update(&self.terminal);
        self.presented = Presented {
            version: self.version,
            cursor: self.cursor_color(),
            graphics: self.terminal.kitty_graphics_fingerprint().ok(),
            images: self.images(),
            composition: self.composition.clone(),
        };
        if self.capture.as_ref().is_some_and(Capture::active) {
            self.capture_frame();
            self.settle_stop();
        }
        self.check_waits(Instant::now(), Checking::Frame);
    }

    fn start_wait(&mut self, client: ClientId, id: Value, request: &Value) {
        let timeout = param(request, "timeout").and_then(|v| v.as_u64()).unwrap_or(DEFAULT_TIMEOUT);
        if let Some(watch) = param(request, "watch").and_then(|v| v.as_u64()) {
            return self.watch(client, id, watch, Duration::from_millis(timeout), request);
        }
        let ms = |key: &str| param(request, key).and_then(|v| v.as_u64()).map(Duration::from_millis);
        let condition = if let Some(text) = text_param(request, "text") {
            Condition::Text(text)
        } else if let Some(text) = text_param(request, "gone") {
            Condition::Gone(text)
        } else if let Some(idle) = ms("idle") {
            Condition::Idle(idle)
        } else if let Some(stable) = ms("stable") {
            Condition::Stable(stable)
        } else if param(request, "exit").is_some() {
            Condition::Exit
        } else if let Some(title) = text_param(request, "title") {
            Condition::Title(title)
        } else {
            // fixme: placeholder copy
            return self.reply(client, id, Err("wait has no condition this engine knows".into()));
        };
        let now = Instant::now();
        let scrollback = param(request, "scrollback").and_then(|v| v.as_bool()).unwrap_or(false);
        self.waits.push(Wait { client, id, condition, deadline: now + Duration::from_millis(timeout), started: now, scrollback });
        self.check_waits(now, Checking::All);
    }

    // The first request starts the watch and its timeout, each one after it asks for the texts since, and `end` says that one matched.
    fn watch(&mut self, client: ClientId, id: Value, watch: u64, timeout: Duration, request: &Value) {
        let now = Instant::now();
        let shown = text_param(request, "shown").unwrap_or_default();
        let known = self.watches.iter().position(|w| w.client == client && w.id == watch);
        if param(request, "end").and_then(|v| v.as_bool()) == Some(true) {
            let started = known.map_or(now, |at| self.watches.remove(at).started);
            if let Some(profile) = &mut self.profile {
                profile.span(1, &format!("wait for {shown}"), started, now, json!({}));
            }
            return self.reply(client, id, Ok(json!({})));
        }
        let at = known.unwrap_or_else(|| {
            let scrollback = param(request, "scrollback").and_then(|v| v.as_bool()).unwrap_or(false);
            self.watches.push(Watch { client, id: watch, scrollback, started: now, deadline: now + timeout, unseen: Default::default(), last: None, over: false });
            self.watches.len() - 1
        });
        let Watch { started, deadline, .. } = self.watches[at];
        self.waits.push(Wait { client, id, condition: Condition::Watch(watch, shown), deadline, started, scrollback: false });
        self.check_waits(now, Checking::All);
    }

    fn fill_watches(&mut self, now: Instant, checking: Checking) {
        let holding = self.updating();
        let wanted = |w: &Watch| match checking {
            Checking::All => !w.over && !(w.scrollback && holding),
            Checking::Frame => !w.over && !w.scrollback,
            Checking::Status => false,
        };
        if !self.watches.iter().any(wanted) {
            return;
        }
        let text = self.watches.iter().any(|w| wanted(w) && !w.scrollback).then(|| self.screen().text());
        let history = if self.watches.iter().any(|w| wanted(w) && w.scrollback) { self.scrollback().ok() } else { None };
        for watch in self.watches.iter_mut().filter(|w| wanted(w)) {
            // Like any wait, one that is checked late still counts what is on the screen then, but only once.
            watch.over = now >= watch.deadline;
            let Some(current) = (if watch.scrollback { &history } else { &text }) else { continue };
            if watch.last.as_ref() == Some(current) {
                continue;
            }
            // History that only grew still has everything the last text had.
            if watch.scrollback && watch.unseen.back().is_some_and(|unseen| current.starts_with(unseen.as_str())) {
                watch.unseen.pop_back();
            }
            watch.unseen.push_back(current.clone());
            while watch.unseen.len() > 1 && watch.unseen.iter().map(String::len).sum::<usize>() > WATCHED_BYTES {
                watch.unseen.pop_front();
            }
            watch.last = Some(current.clone());
        }
    }

    fn describe(condition: &Condition) -> String {
        match condition {
            Condition::Text(t) => format!("text {t:?}"),
            Condition::Gone(t) => format!("text {t:?} to disappear"),
            Condition::Watch(_, shown) => shown.clone(),
            Condition::Idle(d) => format!("{}ms without output", d.as_millis()),
            Condition::Stable(d) => format!("the screen to stay unchanged for {}ms", d.as_millis()),
            Condition::Exit => "the program to exit".into(),
            Condition::Title(t) => format!("title {t:?}"),
            // fixme: placeholder copy
            Condition::Dialog => "a file dialog to open".into(),
            // fixme: placeholder copy
            Condition::Changed { .. } => "a change".into(),
        }
    }

    // `Frame` checks only the waits that look at frames, right as one is presented, so a frame followed by another in the same batch of output is still seen.
    // `Status` checks only held status reads, right after a report in the middle of a batch.
    fn check_waits(&mut self, now: Instant, checking: Checking) {
        self.fill_watches(now, checking);
        let presenting = checking != Checking::All;
        // Pixels reads render the frame, so they wait for the tick rather than slow down output.
        let checked = |w: &Wait| match (checking, &w.condition) {
            (Checking::All, _) => true,
            (Checking::Status, Condition::Changed { op, .. }) => op == "status",
            (Checking::Status, _) => false,
            (Checking::Frame, Condition::Text(_) | Condition::Gone(_)) => !w.scrollback,
            (Checking::Frame, Condition::Watch(..)) => true,
            (Checking::Frame, Condition::Changed { op, .. }) => op != "pixels" && op != "scrollback",
            (Checking::Frame, _) => false,
        };
        if !self.waits.iter().any(checked) {
            return;
        }
        let needs_screen = self.waits.iter().filter(|w| checked(w)).any(|w| !matches!(w.condition, Condition::Idle(_) | Condition::Exit | Condition::Dialog | Condition::Watch(..) | Condition::Changed { .. }));
        let state = self.waits.iter().any(|w| matches!(w.condition, Condition::Changed { .. })).then(|| self.state_version());
        let text = if needs_screen { Some(self.screen().text()) } else { None };
        // The history can't be read as it was before an open update, so scrollback waits check again once it is presented.
        let holding = self.updating();
        let needs_history = !holding && self.waits.iter().filter(|w| checked(w)).any(|w| w.scrollback);
        let history = if needs_history { self.scrollback().ok() } else { None };
        let title = self.terminal.title();
        let finished = self.finished();
        let exit = self.exit.clone();
        let waits = std::mem::take(&mut self.waits);
        for wait in waits {
            if !checked(&wait) {
                self.waits.push(wait);
                continue;
            }
            if let Condition::Changed { after, op, request } = &wait.condition {
                let history_held = op == "scrollback" && holding;
                if state != Some(*after) && !history_held {
                    let result = self.read(op, request);
                    self.reply(wait.client, wait.id, result);
                } else if !presenting && now >= wait.deadline {
                    // Nothing new to read: the caller already has this state.
                    self.reply(wait.client, wait.id, Ok(json!({ "version": after, "exited": finished })));
                } else {
                    self.waits.push(wait);
                }
                continue;
            }
            let haystack = if wait.scrollback { history.as_deref() } else { text.as_deref() }.unwrap_or("");
            let mut found: Option<Value> = None;
            match &wait.condition {
                Condition::Text(_) | Condition::Gone(_) if wait.scrollback && holding => {}
                Condition::Text(t) => {
                    if haystack.contains(t.as_str()) {
                        found = Some(json!({}));
                    }
                }
                Condition::Gone(t) => {
                    if !haystack.contains(t.as_str()) {
                        found = Some(json!({}));
                    }
                }
                Condition::Watch(id, _) => {
                    let watch = self.watches.iter_mut().find(|w| w.client == wait.client && w.id == *id);
                    if let Some(watch) = watch.filter(|w| !w.unseen.is_empty()) {
                        let texts = std::mem::take(&mut watch.unseen);
                        self.reply(wait.client, wait.id, Ok(json!({ "texts": texts })));
                        continue;
                    }
                }
                Condition::Idle(d) | Condition::Stable(d) if self.holds_output_for(&wait, *d) => {}
                Condition::Idle(d) => {
                    if now.duration_since(self.last_output) >= *d && now.duration_since(wait.started) >= *d.min(&Duration::from_millis(0)) {
                        found = Some(json!({}));
                    }
                }
                // An open update is a change on its way, so the screen is not stable yet.
                Condition::Stable(_) if holding => {}
                Condition::Stable(d) => {
                    let since = self.last_change.max(wait.started.checked_sub(*d).unwrap_or(wait.started));
                    if now.duration_since(since) >= *d {
                        found = Some(json!({}));
                    }
                }
                Condition::Exit => {
                    if finished {
                        found = Some(json!({ "exitCode": exit.as_ref().and_then(|e| e.0), "signal": exit.as_ref().and_then(|e| e.1.clone()) }));
                    }
                }
                Condition::Title(t) => {
                    if title.contains(t.as_str()) {
                        found = Some(json!({ "title": title }));
                    }
                }
                Condition::Dialog => match self.dialogs.next() {
                    Some(Ok(dialog)) => found = Some(json!({ "dialog": dialog })),
                    Some(Err(error)) => {
                        self.fail_with_screen(wait.client, wait.id, error);
                        continue;
                    }
                    None => {}
                },
                Condition::Changed { .. } => {}
            }
            let elapsed = now.duration_since(wait.started).as_millis() as u64;
            if let Some(mut value) = found {
                value["elapsedMs"] = json!(elapsed);
                if let Some(profile) = &mut self.profile {
                    profile.span(1, &format!("wait for {}", Self::describe(&wait.condition)), wait.started, now, json!({}));
                }
                self.reply(wait.client, wait.id, Ok(value));
                continue;
            }
            let gives_up_on_exit = finished && matches!(wait.condition, Condition::Text(_) | Condition::Gone(_) | Condition::Watch(..) | Condition::Title(_) | Condition::Dialog);
            if !presenting && (now >= wait.deadline || gives_up_on_exit) {
                let reason = if gives_up_on_exit {
                    let code = exit.as_ref().and_then(|e| e.0).map_or("unknown".into(), |c| c.to_string());
                    // fixme: placeholder copy
                    format!("the program exited (code {code}) while waiting for {}", Self::describe(&wait.condition))
                } else {
                    // fixme: placeholder copy
                    format!("timed out after {elapsed}ms waiting for {}", Self::describe(&wait.condition))
                };
                if let Condition::Watch(id, _) = wait.condition {
                    self.watches.retain(|w| w.client != wait.client || w.id != id);
                }
                self.fail_with_screen(wait.client, wait.id, reason);
                continue;
            }
            self.waits.push(wait);
        }
    }

    fn images(&mut self) -> Vec<Image> {
        if !self.terminal.kitty_graphics_may_have_placements().unwrap_or(false) {
            return Vec::new();
        }
        let cache = &self.images;
        let mut loading = std::collections::HashSet::new();
        let Ok(mut placements) = self.terminal.kitty_image_placements_with_data_filter(|d| {
            let key = (d.image_id, d.data_fingerprint);
            !cache.contains_key(&key) && loading.insert(key)
        }) else {
            return Vec::new();
        };
        // Only one placement per new image carries its data, so decode those before drawing any.
        for p in &mut placements {
            let key = (p.image_id, p.data_fingerprint);
            if loading.contains(&key) && !self.images.contains_key(&key) {
                let data = std::mem::take(&mut p.data);
                let data = match p.format {
                    KittyImageFormat::Png => decode_png(&data).unwrap_or_default(),
                    _ => data,
                };
                self.images.insert(key, Arc::new(data));
            }
        }
        let metrics = self.painter.metrics();
        let (pad, top) = (self.painter.padding as i32, self.painter.top() as i32);
        let mut images = Vec::new();
        let mut used = std::collections::HashSet::new();
        for p in placements {
            let key = (p.image_id, p.data_fingerprint);
            used.insert(key);
            let pixels = self.images.get(&key).cloned().unwrap_or_default();
            let r = p.render;
            images.push(Image {
                pixels,
                width: p.image_width,
                height: p.image_height,
                source: (r.source_x, r.source_y, r.source_width, r.source_height),
                dest: (
                    pad + r.viewport_col * metrics.width as i32 + p.x_offset as i32,
                    top + r.viewport_row * metrics.height as i32 + p.y_offset as i32,
                    r.pixel_width,
                    r.pixel_height,
                ),
                clip: p.clip.map(|c| {
                    let (cw, ch) = (metrics.width as i32, metrics.height as i32);
                    (pad + c.viewport_col * cw, top + c.viewport_row * ch, c.cols * metrics.width, c.rows * metrics.height)
                }),
                z: p.z,
            });
        }
        self.images.retain(|k, _| used.contains(k));
        images
    }

    fn overlay(&self, now: Instant) -> Option<Overlay> {
        if !self.config.overlay {
            return None;
        }
        Some(Overlay {
            pointer: self.pointer,
            pressed: self.held.is_some() || self.clicking.is_some(),
            ripple: self.ripple.and_then(|(x, y, at)| {
                let t = now.duration_since(at).as_millis() as f32 / RIPPLE_MS as f32;
                (t < 1.0).then_some((x, y, t))
            }),
            caption: self.caption.as_ref().filter(|(_, at)| now.duration_since(*at).as_millis() < CAPTION_MS as u128).map(|(c, _)| c.clone()),
            dialog: self.dialogs.shown().map(|d| d.view(now, self.theme.is_dark())),
        })
    }

    fn animating(&self, now: Instant) -> bool {
        self.ripple.is_some_and(|(_, _, at)| now.duration_since(at).as_millis() < RIPPLE_MS as u128 + 50)
            || self.caption.as_ref().is_some_and(|(_, at)| now.duration_since(*at).as_millis() < CAPTION_MS as u128 + 50)
    }

    pub fn render(&mut self, overlay: bool, cursor: bool) -> Frame {
        let snapshot = self.snapshot(overlay, cursor);
        self.painter.render(&snapshot.screen, &snapshot.images, snapshot.overlay.as_ref(), snapshot.cursor, &snapshot.title)
    }

    fn snapshot(&mut self, overlay: bool, cursor: bool) -> Snapshot {
        let images = match self.kept() {
            Some(presented) => presented.images.clone(),
            None => self.images(),
        };
        let overlay = if overlay { self.overlay(Instant::now()) } else { None };
        self.screen();
        let screen = self.screen.as_ref().unwrap().1.clone();
        // Like in a real terminal, a new title shows at once, even while an update holds back the grid.
        let title = if self.config.title_bar { self.terminal.title() } else { String::new() };
        Snapshot { screen, images, overlay, cursor, title, style: self.painter.style() }
    }

    fn screenshot(&mut self, request: &Value) -> Result<Value, String> {
        // fixme: placeholder copy
        let path = text_param(request, "path").ok_or("screenshot needs a path")?;
        let cursor = param(request, "cursor").and_then(|v| v.as_bool()).unwrap_or(self.config.cursor);
        let started = Instant::now();
        let frame = self.render(false, cursor);
        let rendered = started.elapsed();
        write_png(std::path::Path::new(&path), &frame)?;
        if let Some(profile) = &mut self.profile {
            profile.span(3, "screenshot", started, Instant::now(), json!({ "path": path }));
        }
        Ok(json!({
            "path": path,
            "width": frame.width,
            "height": frame.height,
            "renderMs": rendered.as_secs_f64() * 1000.0,
            "totalMs": started.elapsed().as_secs_f64() * 1000.0,
        }))
    }

    fn pixels(&mut self, request: &Value) -> Result<Value, String> {
        let cursor = param(request, "cursor").and_then(|v| v.as_bool()).unwrap_or(self.config.cursor);
        let region = parse_region(param(request, "region"))?;
        let started = Instant::now();
        let (x, y, w, h, rgba) = self.render_region(region, cursor, false)?;
        if let Some(profile) = &mut self.profile {
            profile.span(3, "pixels", started, Instant::now(), json!({ "x": x, "y": y, "width": w, "height": h }));
        }
        Ok(pixels_json(x, y, w, h, &rgba))
    }

    fn render_region(&mut self, region: Option<(u32, u32, u32, u32)>, cursor: bool, clip: bool) -> Result<(u32, u32, u32, u32, Vec<u8>), String> {
        let frame = self.render(false, cursor);
        let Some((mut x, mut y, mut w, mut h)) = region else {
            return Ok((0, 0, frame.width, frame.height, frame.pixels));
        };
        if clip {
            (x, y) = (x.min(frame.width), y.min(frame.height));
            (w, h) = (w.min(frame.width - x), h.min(frame.height - y));
            if w == 0 || h == 0 {
                (w, h) = (0, 0);
            }
        }
        if x as u64 + w as u64 > frame.width as u64 || y as u64 + h as u64 > frame.height as u64 {
            // fixme: placeholder copy
            return Err(format!("region {x},{y} {w}x{h} is not inside the {}x{} frame", frame.width, frame.height));
        }
        if (w, h) == (frame.width, frame.height) {
            return Ok((x, y, w, h, frame.pixels));
        }
        let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
        for row in y..y + h {
            let start = (row as usize * frame.width as usize + x as usize) * 4;
            rgba.extend_from_slice(&frame.pixels[start..start + w as usize * 4]);
        }
        Ok((x, y, w, h, rgba))
    }

    // Splits the batch at each mode 2026 begin and end, so the screen is presented as it was when an update opened and as it is when one closes.
    fn write_output(&mut self, bytes: &[u8]) {
        let mut cuts = std::mem::take(&mut self.sync_cuts);
        cuts.clear();
        let mut found = Vec::new();
        self.scanner.scan(bytes, &mut cuts, &mut found);
        let time = if found.is_empty() { 0 } else { crate::status::now_ms() };
        let mut found = found.into_iter().peekable();
        let mut start = 0;
        for &(end, sync) in &cuts {
            self.write_chunk(bytes, start..end, Some(sync), &mut found, time);
            start = end;
        }
        if start < bytes.len() {
            self.write_chunk(bytes, start..bytes.len(), None, &mut found, time);
        }
        self.sync_cuts = cuts;
    }

    // Output inside an update changes nothing anyone sees, so only output outside one counts as a new version.
    // Status reports, prompts and resets are taken in where they end in the output, and held status reads answered after each, so a read sees the first state after its version even when one batch holds several.
    fn write_chunk(&mut self, bytes: &[u8], range: std::ops::Range<usize>, sync: Option<Sync>, found: &mut std::iter::Peekable<std::vec::IntoIter<(usize, Found)>>, time: u64) {
        let title = self.config.title_bar.then(|| self.terminal.title());
        let mut start = range.start;
        while let Some((at, found)) = found.next_if(|(at, _)| *at <= range.end) {
            self.parse(&bytes[start..at]);
            start = at;
            let changes = self.status.changes();
            match found {
                Found::Status(received) if received.is_query() => {
                    if self.config.capabilities.program_status() {
                        let end: &[u8] = if received.bel { b"\x07" } else { b"\x1b\\" };
                        self.pty.write(&[b"\x1b]7501;", crate::status::QUERY_REPLY.as_bytes(), end].concat());
                    }
                    continue;
                }
                Found::Status(received) => self.status.receive(received, time),
                Found::Prompt => self.status.drop_running(),
                Found::Reset => self.status.reset(),
            }
            if self.status.changes() != changes {
                self.check_waits(Instant::now(), Checking::Status);
            }
        }
        self.parse(&bytes[start..range.end]);
        if self.updating() {
            if title.is_some_and(|title| title != self.terminal.title()) {
                self.held_titles += 1;
            }
            if sync == Some(Sync::Begin) || self.sync_since.is_none() {
                self.sync_since = Some(Instant::now());
            }
        } else {
            self.version += 1;
            self.sync_since = None;
            self.presented();
        }
    }

    // The terminal answers questions while it parses, so the filter's answers are sent in between to keep the order they were asked in.
    fn parse(&mut self, bytes: &[u8]) {
        let end = self.parsed + bytes.len();
        let mut rest = bytes;
        while self.filter_replies.front().is_some_and(|(at, _)| *at < end) {
            let Some((at, reply)) = self.filter_replies.pop_front() else { break };
            let (before, after) = rest.split_at(at - self.parsed);
            self.feed(before);
            self.pty.write(&reply);
            (self.parsed, rest) = (at, after);
        }
        self.feed(rest);
        self.parsed = end;
    }

    fn feed(&mut self, bytes: &[u8]) {
        match &mut self.parsing {
            Some(total) => {
                let started = Instant::now();
                self.terminal.write(bytes);
                *total += started.elapsed();
            }
            None => self.terminal.write(bytes),
        }
    }

    fn updating(&self) -> bool {
        self.terminal.mode_get(2026).unwrap_or(false)
    }

    fn frame_fingerprint(&mut self) -> u64 {
        use std::hash::{Hash, Hasher};
        self.screen();
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        self.screen.as_ref().unwrap().1.hash(&mut hasher);
        self.graphics_hash.hash(&mut hasher);
        let metrics = self.painter.metrics();
        (metrics.width, metrics.height, self.config.font_size.to_bits()).hash(&mut hasher);
        hasher.finish()
    }

    fn capture_frame(&mut self) {
        let hash = self.frame_fingerprint();
        let Some(capture) = self.capture.as_mut() else { return };
        if !capture.active() || capture.last_hash == Some(hash) {
            return;
        }
        capture.last_hash = Some(hash);
        if capture.frames.len() >= capture.max {
            let max = capture.max;
            // fixme: placeholder copy
            capture.fail(format!("the terminal presented more than {max} frames, so the capture stopped; pass a higher maxFrames (testingterm frames start --max <n>) or capture a shorter action"));
            return;
        }
        let at = capture.started.elapsed().as_secs_f64() * 1000.0;
        let spec = capture.pixels.as_ref().map(|p| (p.region, p.cursor));
        let screen = self.screen_json(&json!({}));
        let stored = spec.map(|(region, cursor)| self.render_region(region, cursor, true).and_then(|(x, y, w, h, rgba)| StoredPixels::encode(x, y, w, h, &rgba)));
        let capture = self.capture.as_mut().unwrap();
        match stored {
            Some(Err(error)) => capture.fail(error),
            Some(Ok(pixels)) => {
                capture.stored.push(pixels);
                capture.frames.push(json!({ "at": at, "screen": screen }));
            }
            None => capture.frames.push(json!({ "at": at, "screen": screen })),
        }
    }

    fn start_capture(&mut self, request: &Value) -> Result<Value, String> {
        if self.capture.is_some() {
            // fixme: placeholder copy
            return Err("already capturing frames on this terminal; stop that capture first".into());
        }
        let max = match param(request, "maxFrames") {
            None => crate::frames::DEFAULT_MAX_FRAMES,
            // fixme: placeholder copy
            Some(value) => value.as_u64().filter(|n| *n > 0).ok_or("maxFrames must be a whole number above 0")? as usize,
        };
        let pixels = match param(request, "pixels") {
            None | Some(Value::Bool(false)) => None,
            Some(Value::Bool(true)) => Some(PixelSpec { region: None, cursor: self.config.cursor }),
            Some(options) => {
                let region = parse_region(param(options, "region"))?;
                let cursor = param(options, "cursor").and_then(|v| v.as_bool()).unwrap_or(self.config.cursor);
                if let Some((x, y, w, h)) = region {
                    let (width, height) = self.painter.size(self.config.cols, self.config.rows);
                    if x as u64 + w as u64 > width as u64 || y as u64 + h as u64 > height as u64 {
                        // fixme: placeholder copy
                        return Err(format!("region {x},{y} {w}x{h} is not inside the {width}x{height} frame"));
                    }
                }
                Some(PixelSpec { region, cursor })
            }
        };
        let baseline = Some(self.frame_fingerprint());
        self.captures += 1;
        self.captured = (self.captures, Vec::new());
        let now = Instant::now();
        self.capture = Some(Capture {
            id: self.captures,
            started: now,
            max,
            frames: Vec::new(),
            pixels,
            stored: Vec::new(),
            last_hash: baseline,
            stopping: None,
            failed: None,
        });
        Ok(json!({ "capture": self.captures }))
    }

    fn request_stop(&mut self, client: ClientId, id: Value) {
        let open = self.updating();
        match self.capture.as_mut() {
            // fixme: placeholder copy
            Some(capture) if capture.stopping.is_some() => self.reply(client, id, Err("this frames capture is already stopping".into())),
            // A synchronized update that is still open has not been presented yet; its frame comes when it ends or times out.
            Some(capture) if capture.active() && open => {
                self.sync_since.get_or_insert_with(Instant::now);
                capture.stopping = Some((client, id));
            }
            _ => {
                let result = self.stop_capture();
                self.reply(client, id, result);
            }
        }
    }

    fn settle_stop(&mut self) {
        let updating = self.updating();
        let Some(capture) = self.capture.as_mut().filter(|c| c.stopping.is_some()) else { return };
        if capture.active() && updating {
            return;
        }
        let (client, id) = capture.stopping.take().unwrap();
        let result = self.stop_capture();
        self.reply(client, id, result);
    }

    fn stop_capture(&mut self) -> Result<Value, String> {
        // fixme: placeholder copy
        let capture = self.capture.take().ok_or("not capturing frames")?;
        if let Some(error) = capture.failed {
            return Err(error);
        }
        self.captured = (capture.id, capture.stored);
        Ok(json!({ "capture": capture.id, "frames": capture.frames }))
    }

    fn captured_pixels(&mut self, request: &Value) -> Result<Value, String> {
        let capture = param(request, "capture").and_then(|v| v.as_u64()).unwrap_or(self.captured.0);
        let index = param(request, "index").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
        if capture != self.captured.0 || self.capture.as_ref().is_some_and(|c| c.id == capture) {
            // fixme: placeholder copy
            return Err("these frames' pixels are gone: a newer frames capture started on this terminal".into());
        }
        let Some(stored) = self.captured.1.get(index) else {
            // fixme: placeholder copy
            return Err(if self.captured.1.is_empty() { "this capture has no pixels; capture with pixels on to read them".into() } else { format!("there is no frame {index}; the capture has {} frames", self.captured.1.len()) });
        };
        let rgba = stored.decode()?;
        Ok(pixels_json(stored.x, stored.y, stored.width, stored.height, &rgba))
    }

    fn frames_op(&mut self, request: &Value) -> Result<Value, String> {
        match text_param(request, "action").as_deref() {
            Some("start") => self.start_capture(request),
            Some("pixels") => self.captured_pixels(request),
            // fixme: placeholder copy
            _ => Err("frames needs action start, stop or pixels".into()),
        }
    }

    fn start_recording(&mut self, path: &str, fps: u32, launch: bool) -> Result<(), String> {
        let file = real_file(path, true)?;
        if self.recordings.iter().any(|r| r.file == file) {
            // fixme: placeholder copy
            return Err(format!("already recording to {path}"));
        }
        let (width, height) = self.painter.size(self.config.cols, self.config.rows);
        let fps = fps.clamp(1, 60);
        let recorder = if launch && self.config.hold_video {
            Recorder::hold(path, width, height, fps, self.started, self.wake.clone())
        } else {
            let renderer = match &self.renderer {
                Some(renderer) => renderer,
                None => self.renderer.insert(Renderer::start()?),
            };
            Recorder::start(path, width, height, fps, self.started, renderer, self.wake.clone())?
        };
        self.recordings.push(Recording { recorder, file, version: 0, launch });
        Ok(())
    }

    fn stop_recording(&mut self, path: Option<&str>) -> Result<Value, String> {
        let index = match path {
            Some(path) => {
                let file = real_file(path, false).ok();
                let index = self.recordings.iter().position(|r| Some(&r.file) == file.as_ref() || r.recorder.path == path).ok_or_else(|| {
                    // fixme: placeholder copy
                    format!("not recording to {path}")
                })?;
                if self.recordings[index].launch {
                    // fixme: placeholder copy
                    return Err(format!("{path} is the video recorded from launch; it stops when the terminal closes"));
                }
                index
            }
            None => self.recordings.iter().rposition(|r| !r.launch).ok_or_else(|| {
                // fixme: placeholder copy
                if self.recordings.is_empty() { "not recording".to_string() } else { "no recording to stop: the video recorded from launch stops when the terminal closes".to_string() }
            })?,
        };
        let mut recordings = vec![self.recordings.remove(index)];
        self.end_recordings(&mut recordings);
        join_recordings(recordings).remove(0)
    }

    // Gives each recording's frames of this moment their targets; a held one keeps the snapshot itself.
    fn record_frame(&mut self, recordings: &mut [&mut Recording], at: Instant, last: bool) {
        let snapshot = self.snapshot(true, self.config.cursor);
        let mut targets = Vec::new();
        for recording in recordings {
            if recording.recorder.holds() {
                recording.recorder.keep(at, &snapshot);
            } else {
                targets.push(recording.recorder.take(at, last));
            }
        }
        if let Some(renderer) = self.renderer.as_ref().filter(|_| !targets.is_empty()) {
            renderer.frame(snapshot, targets, self.profile.as_ref().map(|p| p.id));
        }
    }

    // Takes each recording's last frame. The files are complete after `join_recordings`.
    fn end_recordings(&mut self, recordings: &mut [Recording]) {
        let cap = self.exited_at.map(|at| at + Duration::from_millis(1000));
        let now = Instant::now();
        let at = cap.map_or(now, |cap| cap.min(now));
        let version = self.version();
        // A second frame in the last slot makes the video a frame longer, so it is only taken when the screen changed in it.
        let mut changed: Vec<_> = recordings.iter_mut().filter(|r| r.recorder.due(at) || r.version != version).collect();
        if !changed.is_empty() {
            self.record_frame(&mut changed, at, true);
        }
        for recording in recordings {
            recording.recorder.end(cap);
        }
    }

    fn record_op(&mut self, request: &Value) -> Result<Value, String> {
        match text_param(request, "action").as_deref() {
            Some("start") => {
                // fixme: placeholder copy
                let path = text_param(request, "path").ok_or("record start needs a path")?;
                let fps = param(request, "fps").and_then(|v| v.as_u64()).unwrap_or(self.config.fps as u64) as u32;
                self.start_recording(&path, fps, false)?;
                Ok(json!({ "path": path }))
            }
            Some("stop") => self.stop_recording(text_param(request, "path").as_deref()),
            // fixme: placeholder copy
            _ => Err("record needs action start or stop".into()),
        }
    }

    fn profile_op(&mut self, request: &Value) -> Result<Value, String> {
        match text_param(request, "action").as_deref() {
            Some("start") => {
                if let Some(profile) = &self.profile {
                    // fixme: placeholder copy
                    return Err(format!("already profiling to {}; stop that profile first", profile.path));
                }
                // fixme: placeholder copy
                let path = text_param(request, "path").ok_or("profile start needs a path")?;
                self.profile = Some(Profile::start(&path, self.pty.program.clone(), self.exited_at.is_some()));
                Ok(json!({ "path": path }))
            }
            Some("stop") => {
                self.take_render_times();
                // fixme: placeholder copy
                let profile = self.profile.take().ok_or("not profiling")?;
                let (path, summary) = profile.finish(json!({ "cols": self.config.cols, "rows": self.config.rows }))?;
                Ok(json!({ "path": path, "summary": summary }))
            }
            // fixme: placeholder copy
            _ => Err("profile needs action start or stop".into()),
        }
    }

    fn dialog_op(&mut self, client: ClientId, id: Value, request: &Value) {
        let now = Instant::now();
        let result = match text_param(request, "action").as_deref() {
            // A program's leftover background job can't open a dialog nobody will cancel at the exit.
            Some("open") if self.exit.is_some() => Ok(json!({ "cancelled": true })),
            Some("open") => match self.dialogs.open((client, id.clone()), request) {
                Ok(()) => {
                    self.version += 1;
                    if let Some(profile) = &mut self.profile {
                        profile.instant(1, "file dialog", request.clone());
                    }
                    return self.check_waits(now, Checking::All);
                }
                Err(error) => Err(error),
            },
            Some("unsupported") => {
                // fixme: placeholder copy
                let error = text_param(request, "error").unwrap_or_else(|| "unsupported file dialog".into());
                if let Some(profile) = &mut self.profile {
                    profile.instant(1, "file dialog", request.clone());
                }
                self.dialogs.refuse(error);
                self.reply(client, id, Ok(json!({})));
                return self.check_waits(now, Checking::All);
            }
            Some("wait") => {
                let timeout = param(request, "timeout").and_then(|v| v.as_u64()).unwrap_or(DEFAULT_TIMEOUT);
                self.waits.push(Wait { client, id, condition: Condition::Dialog, deadline: now + Duration::from_millis(timeout), started: now, scrollback: false });
                return self.check_waits(now, Checking::All);
            }
            Some(action @ ("choose" | "cancel")) => match self.answer_dialog(client, id.clone(), request, action == "choose", now) {
                Ok(()) => return,
                Err(error) => Err(error),
            },
            // fixme: placeholder copy
            _ => Err("dialog needs action wait, choose or cancel".into()),
        };
        self.reply(client, id, result);
    }

    // Plays out in videos and the headed window; with nobody watching the dialog closes at once.
    fn answer_dialog(&mut self, client: ClientId, id: Value, request: &Value, choose: bool, now: Instant) -> Result<(), String> {
        let index = match param(request, "dialog").and_then(|v| v.as_u64()) {
            // fixme: placeholder copy
            Some(wanted) => self.dialogs.list.iter().position(|d| d.id == wanted).ok_or_else(|| format!("file dialog {wanted} is closed"))?,
            // fixme: placeholder copy
            None => match self.dialogs.take_refusal() {
                Some(error) => return Err(error),
                // fixme: placeholder copy
                None => self.dialogs.list.iter().position(|d| d.answer.is_none()).ok_or("no file dialog is open")?,
            },
        };
        let paths = choose.then(|| crate::dialog::strings(request.get("paths")));
        let dialog = &mut self.dialogs.list[index];
        if dialog.answer.is_some() {
            // fixme: placeholder copy
            return Err(format!("file dialog {} is already being answered", dialog.id));
        }
        if let Some(paths) = &paths {
            dialog.check(paths)?;
        }
        let caption = match &paths {
            Some(paths) => Caption::new("choose ", &paths.iter().map(|p| std::path::Path::new(p).file_name().map_or(p.clone(), |n| n.to_string_lossy().into_owned())).collect::<Vec<_>>().join(", ")),
            None => Caption::new("", "cancel file dialog"),
        };
        dialog.start(paths, (client, id), now);
        self.show_caption(caption);
        self.version += 1;
        if !(self.config.overlay && (self.config.headed || !self.recordings.is_empty())) {
            self.close_dialog(index);
        }
        Ok(())
    }

    fn close_dialog(&mut self, index: usize) {
        let Some(dialog) = self.dialogs.list.remove(index) else { return };
        let paths = dialog.answer.as_ref().and_then(|a| a.paths.clone());
        let (shim, request) = dialog.shim;
        self.reply(shim, request, Ok(match paths {
            Some(paths) => json!({ "paths": paths }),
            None => json!({ "cancelled": true }),
        }));
        if let Some((client, id)) = dialog.answer.and_then(|a| a.by) {
            self.reply(client, id, Ok(json!({})));
        }
        self.version += 1;
    }

    fn advance_dialogs(&mut self, now: Instant) {
        let mut index = 0;
        while index < self.dialogs.list.len() {
            let dialog = &mut self.dialogs.list[index];
            match dialog.step(now) {
                3 => {
                    self.close_dialog(index);
                    continue;
                }
                step if step != dialog.drawn_step => {
                    dialog.drawn_step = step;
                    self.version += 1;
                }
                _ => {}
            }
            index += 1;
        }
    }

    // The program exited or the terminal is closing: dialogs being answered get their answer now, the rest are cancelled.
    fn end_dialogs(&mut self) {
        while !self.dialogs.list.is_empty() {
            self.close_dialog(0);
        }
    }

    fn drop_dialogs(&mut self, client: ClientId) {
        while let Some(index) = self.dialogs.list.iter().position(|d| d.shim.0 == client) {
            let dialog = self.dialogs.list.remove(index).unwrap();
            if let Some((by, id)) = dialog.answer.and_then(|a| a.by) {
                // fixme: placeholder copy
                self.reply(by, id, Err("the file dialog closed before it was answered: the program that opened it went away".into()));
            }
            self.version += 1;
        }
    }

    fn resume_json(&mut self) -> Result<Value, String> {
        // fixme: placeholder copy
        let resume = self.resume.as_mut().ok_or("program resume is off; turn on the programResume capability (testingterm new --enable program-resume)")?;
        resume.check_owner(&crate::resume::System);
        Ok(resume.json())
    }

    // `keep_video` is whether a held video is wanted. Other videos are always kept.
    pub fn shutdown(&mut self, keep_video: bool) -> Value {
        self.apply_delayed(|_| true);
        self.abandon_inputs(|_| true);
        self.end_dialogs();
        let mut summary = json!({});
        if let Ok(resume) = self.resume_json() {
            summary["resume"] = resume;
        }
        // The hangup only reaches the pty's session, so an owner outside it is not waited for. The leader must still be alive to ask.
        let session = |pid: i32| unsafe { libc::getsid(pid) };
        let owner = self
            .resume
            .as_ref()
            .and_then(Resume::record)
            .map(|record| record.pid)
            .filter(|pid| self.pty.pid.is_some_and(|leader| session(leader as i32) > 0 && session(leader as i32) == session(*pid)));
        // Stopped first, so its last reading doesn't take in the program's time while the videos flush, but written after
        // them, so it has the render times of their last frames.
        if let Some(profile) = &mut self.profile {
            profile.stop();
        }
        let mut clips = Vec::new();
        let (unwanted, mut recordings): (Vec<_>, Vec<_>) = std::mem::take(&mut self.recordings).into_iter().partition(|r| !keep_video && r.recorder.holds());
        self.end_recordings(&mut recordings);
        // The program doesn't run on while a held video is encoded, which can take seconds.
        self.pty.kill();
        for recording in unwanted {
            recording.recorder.discard();
        }
        let launched: Vec<bool> = recordings.iter().map(|r| r.launch).collect();
        for (launch, finished) in launched.into_iter().zip(join_recordings(recordings)) {
            if let Ok(video) = finished {
                if launch {
                    summary["video"] = video["path"].clone();
                } else {
                    clips.push(video["path"].clone());
                }
            }
        }
        if !clips.is_empty() {
            summary["recordings"] = json!(clips);
        }
        self.take_render_times();
        if let Some(profile) = self.profile.take() {
            if let Ok((path, _)) = profile.finish(json!({})) {
                summary["profile"] = json!(path);
            }
        }
        // A program may save its state on SIGHUP; whatever resumes it must not start until it is done.
        if let Some(pid) = owner {
            let deadline = Instant::now() + RESUME_OWNER_EXIT;
            while crate::resume::System.pid_status(pid) == crate::resume::PidStatus::Running && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        summary
    }

    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        self.apply_due_output(now);
        self.flush_inputs(now);
        self.advance_dialogs(now);
        if let Some(resume) = self.resume.as_mut().filter(|r| r.has_record()) {
            if now >= self.resume_checked + RESUME_OWNER_CHECK {
                resume.check_owner(&crate::resume::System);
                self.resume_checked = now;
            }
        }
        if self.finished() && !self.exit_announced {
            self.exit_announced = true;
            let (code, signal) = self.exit.clone().unwrap_or((None, None));
            if let Some(profile) = &mut self.profile {
                profile.instant(2, "exit", json!({ "exitCode": code, "signal": signal }));
            }
            let ids: Vec<ClientId> = self.clients.keys().copied().collect();
            for id in ids {
                self.send(id, json!({ "event": "exit", "exitCode": code, "signal": signal }));
            }
        }
        if self.sync_since.is_some_and(|at| at + crate::frames::SYNC_TIMEOUT <= now) {
            self.end_sync();
            self.presented();
        }
        self.check_waits(now, Checking::All);
        self.take_render_times();
        if let Some(profile) = &mut self.profile {
            profile.sample(now);
        }
        let animating = self.animating(now);
        let version = self.version();
        let mut due = Vec::new();
        for (index, recording) in self.recordings.iter_mut().enumerate() {
            let recorder = &mut recording.recorder;
            if recording.version == version && !animating && !recorder.behind() {
                continue;
            }
            if recorder.busy() && recorder.wake_when_free() {
                recorder.fall_behind(now);
            } else if recorder.due(now) {
                due.push(index);
            }
        }
        if !due.is_empty() {
            let started = Instant::now();
            let mut recordings = std::mem::take(&mut self.recordings);
            let mut changed: Vec<_> = recordings.iter_mut().enumerate().filter(|(index, _)| due.contains(index)).map(|(_, recording)| recording).collect();
            for recording in &mut changed {
                recording.version = version;
            }
            self.record_frame(&mut changed, now, false);
            self.recordings = recordings;
            if let Some(profile) = &mut self.profile {
                profile.span(3, "video snapshot", started, Instant::now(), json!({}));
            }
        }
        let mut next: Vec<Instant> = Vec::new();
        for wait in &self.waits {
            next.push(wait.deadline);
            match wait.condition {
                Condition::Idle(d) | Condition::Stable(d) if self.holds_output_for(wait, d) => {}
                Condition::Idle(d) => next.push(self.last_output + d),
                Condition::Stable(d) => next.push(self.last_change + d),
                _ => {}
            }
        }
        if let Some((read, _)) = self.delayed.front() {
            next.push(*read + self.output_delay);
        }
        if let Some(queued) = self.inputs.front() {
            next.push(queued.at);
        }
        next.extend(self.dialogs.list.iter().filter_map(|d| d.next_step()));
        if let Some(at) = self.sync_since {
            next.push(at + crate::frames::SYNC_TIMEOUT);
        }
        if self.resume.as_ref().is_some_and(Resume::has_record) {
            next.push(self.resume_checked + RESUME_OWNER_CHECK);
        }
        // A busy recorder wakes the engine when its encoder takes the frame it has.
        for recording in self.recordings.iter().filter(|r| !r.recorder.busy()) {
            if recording.version != self.version() || animating || recording.recorder.behind() {
                next.push(recording.recorder.next_due().unwrap_or(now));
            }
        }
        if animating {
            next.push(now + Duration::from_millis(16));
        }
        if let Some(profile) = &self.profile {
            next.push(profile.next_sample());
        }
        next.into_iter().min().map(|t| t.max(now + Duration::from_micros(500)))
    }

    fn take_render_times(&mut self) {
        let Some(renderer) = &self.renderer else { return };
        let times = renderer.take_times();
        if let Some(profile) = &mut self.profile {
            for (id, started, ended) in times {
                profile.video_frame(id, started, ended);
            }
        }
    }

    pub fn wants_redraw(&self, now: Instant) -> bool {
        self.shown != self.version() || self.animating(now)
    }

    // Moves on whenever there is something new to draw.
    pub fn version(&self) -> u64 {
        self.version + self.held_titles
    }
}

fn parse_region(region: Option<&Value>) -> Result<Option<(u32, u32, u32, u32)>, String> {
    let Some(region) = region else { return Ok(None) };
    let side = |key: &str| region.get(key).and_then(|v| v.as_u64()).and_then(|v| u32::try_from(v).ok());
    match (side("x"), side("y"), side("w"), side("h")) {
        (Some(x), Some(y), Some(w), Some(h)) if w > 0 && h > 0 => Ok(Some((x, y, w, h))),
        // fixme: placeholder copy
        (Some(x), Some(y), Some(w), Some(h)) => Err(format!("region {x},{y} {w}x{h} is empty; w and h must be above 0")),
        // fixme: placeholder copy
        _ => Err("region needs whole, non-negative pixel numbers x, y, w and h".into()),
    }
}

fn pixels_json(x: u32, y: u32, width: u32, height: u32, rgba: &[u8]) -> Value {
    use base64::Engine as _;
    json!({ "x": x, "y": y, "width": width, "height": height, "rgba": base64::engine::general_purpose::STANDARD.encode(rgba) })
}

const SIGNALS: [(i32, &str); 29] = [
    (libc::SIGHUP, "SIGHUP"),
    (libc::SIGINT, "SIGINT"),
    (libc::SIGQUIT, "SIGQUIT"),
    (libc::SIGILL, "SIGILL"),
    (libc::SIGTRAP, "SIGTRAP"),
    (libc::SIGABRT, "SIGABRT"),
    (libc::SIGBUS, "SIGBUS"),
    (libc::SIGFPE, "SIGFPE"),
    (libc::SIGKILL, "SIGKILL"),
    (libc::SIGUSR1, "SIGUSR1"),
    (libc::SIGSEGV, "SIGSEGV"),
    (libc::SIGUSR2, "SIGUSR2"),
    (libc::SIGPIPE, "SIGPIPE"),
    (libc::SIGALRM, "SIGALRM"),
    (libc::SIGTERM, "SIGTERM"),
    (libc::SIGCHLD, "SIGCHLD"),
    (libc::SIGCONT, "SIGCONT"),
    (libc::SIGSTOP, "SIGSTOP"),
    (libc::SIGTSTP, "SIGTSTP"),
    (libc::SIGTTIN, "SIGTTIN"),
    (libc::SIGTTOU, "SIGTTOU"),
    (libc::SIGURG, "SIGURG"),
    (libc::SIGXCPU, "SIGXCPU"),
    (libc::SIGXFSZ, "SIGXFSZ"),
    (libc::SIGVTALRM, "SIGVTALRM"),
    (libc::SIGPROF, "SIGPROF"),
    (libc::SIGWINCH, "SIGWINCH"),
    (libc::SIGIO, "SIGIO"),
    (libc::SIGSYS, "SIGSYS"),
];

fn strsignal(number: i32) -> Option<String> {
    let text = unsafe { libc::strsignal(number) };
    (!text.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(text) }.to_string_lossy().into_owned())
}

// portable-pty reports a signal as this libc's strsignal() text ("Interrupt" on glibc, "Interrupt: 2" on macOS), or "Signal 2".
fn signal_name(text: &str) -> String {
    let described = SIGNALS.iter().find(|(number, _)| strsignal(*number).as_deref() == Some(text));
    let numbered = || {
        let number = text.strip_prefix("Signal ")?.trim().parse::<i32>().ok()?;
        SIGNALS.iter().find(|(n, _)| *n == number)
    };
    described.or_else(numbered).map_or_else(|| text.to_string(), |(_, name)| name.to_string())
}

fn decode_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer).ok()?;
    buffer.truncate(info.buffer_size());
    match info.color_type {
        png::ColorType::Rgba => Some(buffer),
        png::ColorType::Rgb => Some(buffer.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine() -> Engine {
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(rx);
        let config = Config { command: vec!["/bin/sleep".into(), "30".into()], cols: 20, rows: 3, ..Config::default() };
        Engine::new(config, Sender::new(tx, Arc::new(|| {}))).unwrap()
    }

    fn output(engine: &mut Engine, bytes: &str) {
        engine.handle(Event::Output(Instant::now(), bytes.as_bytes().to_vec()));
    }

    #[test]
    fn questions_about_disabled_modes_are_answered_in_the_order_they_were_asked() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(rx);
        let capabilities = crate::filter::Capabilities { bracketed_paste: Some(false), ..Default::default() };
        let config = Config { command: vec!["/bin/sleep".into(), "30".into()], cols: 20, rows: 3, capabilities, ..Config::default() };
        let mut engine = Engine::new(config, Sender::new(tx, Arc::new(|| {}))).unwrap();
        let sent = Sent::to_program(&engine);
        output(&mut engine, "\x1b[?2004$p\x1b[c");
        assert_eq!(sent.take(), "\x1b[?2004;0$y\x1b[?62;22c");
        output(&mut engine, "a\x1b[c\x1b[?2004$pb\x1b[?2026h\x1b[6n\x1b[?2004$p\x1b[?2026l\x1b[6n\x1b[?2004$p");
        assert_eq!(sent.take(), "\x1b[?62;22c\x1b[?2004;0$y\x1b[1;3R\x1b[?2004;0$y\x1b[1;3R\x1b[?2004;0$y");
        output(&mut engine, "\x1b[?2004$p\x1b]7501;?\x07\x1b[?2004$p\x1b[c");
        assert_eq!(sent.take(), format!("\x1b[?2004;0$y\x1b]7501;{QUERY}\x07\x1b[?2004;0$y\x1b[?62;22c"));
    }

    fn titled(cols: u16, rows: u16) -> Engine {
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(rx);
        let config = Config { command: vec!["/bin/sleep".into(), "30".into()], cols, rows, title_bar: true, ..Config::default() };
        Engine::new(config, Sender::new(tx, Arc::new(|| {}))).unwrap()
    }

    // The rows of the title bar, and the rows below it.
    fn split_bar(engine: &mut Engine) -> (Vec<u8>, Vec<u8>) {
        let bar = engine.painter.title_bar_height();
        let frame = engine.render(false, true);
        let (above, below) = frame.pixels.split_at((bar * frame.width * 4) as usize);
        (above.to_vec(), below.to_vec())
    }

    #[test]
    fn a_title_bar_sits_above_an_unchanged_picture_and_follows_the_title() {
        let (mut plain, mut engine) = (engine(), titled(20, 3));
        plain.resize(&json!({ "cols": 20, "rows": 3 })).unwrap();
        for engine in [&mut plain, &mut engine] {
            output(engine, "\x1b[41mred\x1b[0m\r\n\x1b[4munder\x1b[0m");
        }
        let (empty, below) = split_bar(&mut engine);
        assert!(below == plain.render(false, true).pixels, "the picture under the bar is the one without a bar");
        assert!(empty.chunks(4).all(|p| p == &empty[..4]), "no title, empty bar");

        output(&mut engine, "\x1b]2;one\x07");
        let (one, still) = split_bar(&mut engine);
        assert!(one != empty && still == below);
        output(&mut engine, "\x1b[?2026hhidden");
        engine.shown = engine.version();
        assert!(!engine.wants_redraw(Instant::now()));
        output(&mut engine, "\x1b]2;two\x07");
        assert!(engine.wants_redraw(Instant::now()), "the window and videos draw it too");
        let (two, held) = split_bar(&mut engine);
        assert!(two != one && held == below, "a title set in an open update shows at once");
        output(&mut engine, "\x1b[?2026l");
        assert!(split_bar(&mut engine).0 == two);
        let _ = split_bar(&mut engine);
        let changed = engine.last_change;
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, "\x1b]2;three\x07");
        assert!(texts(&mut engine).is_empty(), "frames() counts the same frames with and without the bar");
        let _ = split_bar(&mut engine);
        assert_eq!(engine.last_change, changed, "a title that keeps changing doesn't keep a stable wait waiting");
        output(&mut engine, &format!("\x1b]2;{}\x07", "long ".repeat(50)));
        let (long, _) = split_bar(&mut engine);
        let width = engine.render(false, true).width as usize * 4;
        let edge = engine.painter.padding as usize * 4;
        assert!(long.chunks(width).all(|row| row[width - edge..].chunks(4).all(|p| p == &empty[..4])), "a long title is cut before the edge");
    }

    #[test]
    fn a_title_bar_moves_clicks_and_matches_down_and_survives_a_zoom() {
        let mut engine = titled(20, 6);
        output(&mut engine, "\x1b[?1000h\x1b[?1006h\x1b]2;title\x07\r\n\r\n  here");
        let (bar, pad) = (engine.painter.title_bar_height(), engine.painter.padding);
        let cell = engine.painter.metrics();
        assert!(bar > 0);
        let found = engine.find(&json!({ "text": "here" })).unwrap()["matches"][0].clone();
        assert_eq!(found["y"].as_f64(), Some((bar + pad + 2 * cell.height) as f64));
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        act(&mut engine, json!({ "id": 1, "op": "mouse", "action": "click", "x": found["center"]["x"], "y": found["center"]["y"] }));
        assert_eq!(sent.take(), "\x1b[<0;5;3M\x1b[<0;5;3m");
        act(&mut engine, json!({ "id": 2, "op": "mouse", "action": "click", "x": 2, "y": 2, "unit": "cell" }));
        assert_eq!(sent.take(), "\x1b[<0;3;3M\x1b[<0;3;3m");

        let (before, _) = split_bar(&mut engine);
        let size = engine.painter.size(20, 6);
        engine.set_font_size(&json!({ "points": 9 })).unwrap();
        let (cols, rows) = (engine.config.cols, engine.config.rows);
        assert_eq!(engine.painter.size(cols, rows), size);
        assert!(bar + 2 * pad + rows as u32 * engine.painter.metrics().height <= size.1, "every row fits under the bar");
        assert!(split_bar(&mut engine).0 == before, "the bar keeps its own font size");
    }

    fn texts(engine: &mut Engine) -> Vec<String> {
        let stopped = engine.stop_capture().unwrap();
        stopped["frames"].as_array().unwrap().iter().map(|f| f["screen"]["text"].as_str().unwrap().to_string()).collect()
    }

    const BSU: &str = "\x1b[?2026h";
    const ESU: &str = "\x1b[?2026l";

    #[test]
    fn a_chunk_with_several_sync_blocks_gives_a_frame_per_block_end() {
        let mut engine = engine();
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, &format!("{BSU}\x1b[Hone{ESU}{BSU}\x1b[Htwo{ESU}{BSU}\x1b[Hsix"));
        output(&mut engine, &format!("\x1b[Hsix{ESU}"));
        assert_eq!(texts(&mut engine), ["one", "two", "six"]);
    }

    #[test]
    fn a_block_spanning_chunks_gives_one_frame_at_its_end() {
        let mut engine = engine();
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, &format!("{BSU}\x1b[Ha"));
        output(&mut engine, "b");
        output(&mut engine, "c\x1b[?20");
        output(&mut engine, "26l");
        assert_eq!(texts(&mut engine), ["abc"]);
    }

    #[test]
    fn batches_outside_sync_are_frames_and_identical_frames_are_dropped() {
        let mut engine = engine();
        output(&mut engine, "start");
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, "\x1b[H\x1b[2Kstart");
        output(&mut engine, "\x1b[H\x1b[2Kx");
        output(&mut engine, "\x1b[H\x1b[2Kx");
        output(&mut engine, &format!("{BSU}\x1b[H\x1b[2Kx{ESU}"));
        output(&mut engine, "\x1b[H\x1b[2Ky");
        output(&mut engine, "\x1b[1m\x1b[H\x1b[2Ky");
        assert_eq!(texts(&mut engine), ["x", "y", "y"]);
    }

    #[test]
    fn a_sync_block_left_open_ends_after_the_timeout() {
        let mut engine = engine();
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, &format!("{BSU}stuck"));
        engine.tick(Instant::now());
        assert!(engine.capture.as_ref().unwrap().frames.is_empty());
        engine.tick(Instant::now() + crate::frames::SYNC_TIMEOUT);
        output(&mut engine, "!");
        assert_eq!(texts(&mut engine), ["stuck", "stuck!"]);
    }

    #[test]
    fn nothing_is_captured_without_a_capture() {
        let mut engine = engine();
        output(&mut engine, &format!("{BSU}one{ESU}"));
        assert!(engine.capture.is_none());
        assert!(engine.stop_capture().is_err());
        engine.start_capture(&json!({})).unwrap();
        assert!(texts(&mut engine).is_empty());
    }

    #[test]
    fn max_frames_stops_the_capture_with_an_error() {
        let mut engine = engine();
        engine.start_capture(&json!({ "maxFrames": 2 })).unwrap();
        for text in ["a", "b", "c"] {
            output(&mut engine, &format!("\x1b[H{text}"));
        }
        assert!(engine.stop_capture().unwrap_err().contains("more than 2 frames"));
    }

    #[test]
    fn pixels_are_kept_per_frame_until_the_next_capture() {
        let mut engine = engine();
        engine.start_capture(&json!({ "pixels": { "region": { "x": 0, "y": 0, "w": 4, "h": 2 } } })).unwrap();
        output(&mut engine, "a");
        output(&mut engine, "b");
        let stopped = engine.stop_capture().unwrap();
        let capture = stopped["capture"].clone();
        let first = engine.captured_pixels(&json!({ "capture": capture, "index": 1 })).unwrap();
        assert_eq!((first["width"].as_u64(), first["height"].as_u64()), (Some(4), Some(2)));
        assert!(engine.captured_pixels(&json!({ "capture": capture, "index": 2 })).is_err());
        engine.start_capture(&json!({})).unwrap();
        assert!(engine.captured_pixels(&json!({ "capture": capture, "index": 0 })).unwrap_err().contains("newer"));
    }

    #[derive(Clone, Default)]
    struct Replies(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Replies {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Replies {
        fn connect(engine: &mut Engine) -> Replies {
            let replies = Replies::default();
            engine.handle(Event::Connected(7, Box::new(replies.clone())));
            replies
        }

        fn take(&self) -> Vec<Value> {
            let bytes = std::mem::take(&mut *self.0.lock().unwrap());
            String::from_utf8(bytes).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
        }
    }

    fn frame_texts(reply: &Value) -> Vec<String> {
        reply["frames"].as_array().unwrap().iter().map(|f| f["screen"]["text"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn changes_only_the_renderer_sees_are_frames() {
        let mut engine = engine();
        output(&mut engine, "same");
        engine.start_capture(&json!({})).unwrap();
        for change in ["\x1b]11;#ff0000\x07", "\x1b]11;#0c0c0d\x07", "\x1b[2m\x1b[H\x1b[2Ksame\x1b[0m", "\x1b[6 q", "\x1b[?25l", "\x1b]4;1;#123456\x07"] {
            output(&mut engine, change);
        }
        engine.resize(&json!({ "cols": 30, "rows": 3 })).unwrap();
        let stopped = engine.stop_capture().unwrap();
        let frames = stopped["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 6, "background, background back, faint, bar cursor, hidden cursor, resize: {frames:?}");
        assert_eq!(frames[5]["screen"]["cols"], 30);
    }

    #[test]
    fn a_stop_during_an_open_update_waits_for_its_frame() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, &format!("{BSU}\x1b[Hdone"));
        engine.request(7, r#"{"id":1,"op":"frames","action":"stop"}"#);
        assert!(replies.take().is_empty());
        output(&mut engine, &format!("!{ESU}after"));
        let reply = replies.take();
        assert_eq!(frame_texts(&reply[0]), ["done!"]);
        assert!(engine.capture.is_none());

        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, &format!("{BSU}\x1b[Hstuck"));
        engine.request(7, r#"{"id":2,"op":"frames","action":"stop"}"#);
        engine.tick(Instant::now());
        assert!(replies.take().is_empty());
        engine.tick(Instant::now() + crate::frames::SYNC_TIMEOUT);
        assert_eq!(frame_texts(&replies.take()[0]), ["stuckafter"]);
    }

    #[test]
    fn a_capture_started_mid_update_always_records_the_first_frame() {
        let mut engine = engine();
        output(&mut engine, &format!("{BSU}\x1b[Hsame"));
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, ESU);
        assert_eq!(texts(&mut engine), ["same"]);
    }

    #[test]
    fn mode_numbers_with_leading_zeros_end_an_update() {
        let mut engine = engine();
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, "\x1b[?02026h\x1b[Hone\x1b[?25;02026l\x1b[?2026h\x1b[Htwo\x1b[?0002026l");
        assert_eq!(texts(&mut engine), ["one", "two"]);
    }

    #[test]
    fn a_resize_ends_an_open_update_and_presents_it_once() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, &format!("{BSU}\x1b[Hhalf"));
        engine.request(7, r#"{"id":1,"op":"frames","action":"stop"}"#);
        engine.resize(&json!({ "cols": 30, "rows": 3 })).unwrap();
        assert_eq!(frame_texts(&replies.take()[0]), ["half"]);

        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, &format!("{BSU}\x1b[Hmore"));
        engine.resize(&json!({ "cols": 20, "rows": 3 })).unwrap();
        assert!(!engine.terminal.mode_get(2026).unwrap());
        output(&mut engine, ESU);
        assert_eq!(texts(&mut engine), ["more"]);
    }

    #[test]
    fn the_sync_timeout_applies_without_a_capture() {
        let mut engine = engine();
        output(&mut engine, &format!("{BSU}stuck"));
        assert!(engine.terminal.mode_get(2026).unwrap());
        let deadline = engine.tick(Instant::now()).unwrap();
        assert!(deadline > Instant::now() + crate::frames::SYNC_TIMEOUT / 2);
        engine.tick(Instant::now() + crate::frames::SYNC_TIMEOUT);
        assert!(!engine.terminal.mode_get(2026).unwrap());
        assert!(engine.sync_since.is_none());
    }

    #[test]
    fn theme_and_scroll_changes_are_frames() {
        let mut engine = engine();
        output(&mut engine, "1\r\n2\r\n3\r\n4\r\n5");
        let replies = Replies::connect(&mut engine);
        engine.start_capture(&json!({})).unwrap();
        engine.request(7, r#"{"id":1,"op":"theme","theme":"light"}"#);
        engine.request(7, r#"{"id":2,"op":"scroll","lines":-2}"#);
        engine.request(7, r#"{"id":3,"op":"scroll","lines":0}"#);
        replies.take();
        let stopped = engine.stop_capture().unwrap();
        let frames = stopped["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 2, "{frames:?}");
        assert_eq!(frames[0]["screen"]["text"], "3\n4\n5");
        assert_eq!(frames[1]["screen"]["text"], "1\n2\n3");
    }

    #[test]
    fn a_capture_started_inside_a_split_end_sequence_still_gets_the_frame() {
        let mut engine = engine();
        output(&mut engine, &format!("{BSU}\x1b[Hab\x1b[?20"));
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, "26l");
        assert_eq!(texts(&mut engine), ["ab"]);
    }

    #[test]
    fn test_driven_changes_during_an_open_update_wait_for_its_end() {
        let mut engine = engine();
        output(&mut engine, "1\r\n2\r\n3\r\n4");
        let replies = Replies::connect(&mut engine);
        engine.start_capture(&json!({})).unwrap();
        output(&mut engine, &format!("{BSU}\x1b[H\x1b[2Khalf"));
        engine.request(7, r#"{"id":1,"op":"theme","theme":"light"}"#);
        engine.request(7, r#"{"id":2,"op":"scroll","lines":-1}"#);
        engine.request(7, r#"{"id":3,"op":"scroll","lines":1}"#);
        assert!(engine.capture.as_ref().unwrap().frames.is_empty());
        output(&mut engine, &format!("\x1b[H\x1b[2Kwhole{ESU}"));
        replies.take();
        assert_eq!(texts(&mut engine), ["whole\n3\n4"]);
    }

    #[test]
    fn each_begin_restarts_the_sync_timer_without_a_capture() {
        let mut engine = engine();
        output(&mut engine, &format!("{BSU}a"));
        let old = Instant::now() - Duration::from_millis(900);
        engine.sync_since = Some(old);
        output(&mut engine, "b");
        assert_eq!(engine.sync_since, Some(old));
        output(&mut engine, &format!("{ESU}{BSU}c"));
        assert!(engine.sync_since.unwrap() > old + Duration::from_millis(800));
        engine.tick(Instant::now() + Duration::from_millis(200));
        assert!(engine.terminal.mode_get(2026).unwrap());
    }

    #[test]
    fn reads_see_the_frame_from_before_an_open_update_until_it_ends() {
        let mut engine = engine();
        output(&mut engine, "\x1b[Hold");
        let pixels = engine.render(false, false).pixels;
        output(&mut engine, &format!("{BSU}\x1b[H\x1b[2Knew"));
        assert_eq!(engine.screen().text(), "old");
        assert_eq!(engine.render(false, false).pixels, pixels, "screenshots and video frames show the old frame too");
        let version = engine.version();
        output(&mut engine, "\x1b[2;1Hrest");
        assert_eq!(engine.version(), version, "video and the headed window have nothing new to draw");
        output(&mut engine, ESU);
        assert_eq!(engine.screen().text(), "new\nrest");
        assert_ne!(engine.render(false, false).pixels, pixels);
        output(&mut engine, &format!("\x1b[H\x1b[2Kmore{BSU}\x1b[H\x1b[2Khidden"));
        assert_eq!(engine.screen().text(), "new\nrest", "output just before the begin, in the same batch, was never presented");
        engine.tick(Instant::now() + crate::frames::SYNC_TIMEOUT);
        assert_eq!(engine.screen().text(), "hidden\nrest");
    }

    #[test]
    fn an_update_opened_by_the_first_output_shows_the_blank_screen() {
        let mut engine = engine();
        output(&mut engine, &format!("{BSU}hidden"));
        let screen = engine.screen();
        assert_eq!((screen.text().as_str(), screen.cols, screen.rows), ("", 20, 3));
    }

    #[test]
    fn waits_resolve_when_an_update_ends_or_times_out() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        output(&mut engine, &format!("{BSU}\x1b[Hdone"));
        engine.request(7, r#"{"id":1,"op":"wait","text":"done"}"#);
        engine.request(7, r#"{"id":2,"op":"wait","text":"done","scrollback":true}"#);
        engine.request(7, r#"{"id":3,"op":"wait","gone":"never","scrollback":true}"#);
        engine.tick(Instant::now());
        assert!(replies.take().is_empty());
        engine.tick(Instant::now() + crate::frames::SYNC_TIMEOUT);
        let ids: Vec<_> = replies.take().iter().map(|r| (r["id"].clone(), r["ok"].clone())).collect();
        assert_eq!(ids, [(json!(1), json!(true)), (json!(2), json!(true)), (json!(3), json!(true))]);
    }

    #[test]
    fn an_update_open_when_the_output_ends_is_presented_before_waits_give_up() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        output(&mut engine, &format!("{BSU}\x1b[Hdone"));
        let waits = [(1, r#""text":"done""#), (2, r#""watch":1,"shown":"/d.ne/""#), (3, r#""text":"done","scrollback":true"#)];
        for (id, wait) in &waits[..2] {
            engine.request(7, &format!(r#"{{"id":{id},"op":"wait",{wait}}}"#));
        }
        assert_eq!(replies.take()[0]["texts"], json!([""]), "a watch starts with the screen as it is");
        engine.request(7, &format!(r#"{{"id":2,"op":"wait",{}}}"#, waits[1].1));
        engine.handle(Event::Exited(Some(0), None));
        engine.handle(Event::OutputEnd);
        let (id, wait) = waits[2];
        engine.request(7, &format!(r#"{{"id":{id},"op":"wait",{wait}}}"#));
        engine.tick(Instant::now());
        let results: Vec<_> = replies.take().iter().filter(|r| r.get("id").is_some()).map(|r| (r["id"].clone(), r["ok"].clone())).collect();
        assert_eq!(results, [(json!(1), json!(true)), (json!(2), json!(true)), (json!(3), json!(true))]);
    }

    #[test]
    fn a_read_after_a_version_waits_for_anything_a_test_reads_to_change() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        output(&mut engine, "one");
        engine.request(7, r#"{"id":1,"op":"screen"}"#);
        let version = replies.take()[0]["version"].as_u64().unwrap();
        let read = |id: u64, op: &str| format!(r#"{{"id":{id},"op":"{op}","after":{version},"timeout":1000}}"#);
        engine.request(7, &read(2, "screen"));
        engine.request(7, &read(3, "find").replace(r#""after""#, r#""text":"two","after""#));
        engine.request(7, &read(4, "clipboard"));
        engine.tick(Instant::now());
        assert!(replies.take().is_empty(), "nothing changed, so the reads wait");
        output(&mut engine, &format!("{BSU}\x1b[Htwo"));
        engine.tick(Instant::now());
        assert!(replies.take().is_empty(), "an open update shows nothing new");
        output(&mut engine, ESU);
        engine.tick(Instant::now());
        let answers = replies.take();
        assert_eq!(answers.iter().map(|r| r["id"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 3, 4]);
        assert_eq!(answers[0]["text"], "two");
        assert_eq!(answers[1]["matches"][0]["col"], 0);
        assert!(answers.iter().all(|r| r["version"].as_u64().unwrap() > version));
        let version = answers[0]["version"].as_u64().unwrap();
        engine.request(7, &format!(r#"{{"id":5,"op":"screen","after":{version}}}"#));
        output(&mut engine, &format!("{BSU}\x1b]2;titled\x07"));
        assert!(replies.take().is_empty());
        engine.tick(Instant::now());
        let answers = replies.take();
        assert_eq!((answers[0]["id"].as_u64(), &answers[0]["title"]), (Some(5), &json!("titled")), "a title change wakes a read while the frame is held");
        output(&mut engine, ESU);
        engine.request(7, r#"{"id":9,"op":"screen"}"#);
        let version = replies.take()[0]["version"].as_u64().unwrap();
        engine.request(7, &format!(r#"{{"id":6,"op":"clipboard","after":{version}}}"#));
        engine.handle(Event::Request(7, r#"{"id":7,"op":"clipboard","text":"copied"}"#.into()));
        engine.tick(Instant::now());
        let answers = replies.take();
        assert_eq!(answers.iter().map(|r| r["id"].as_u64().unwrap()).collect::<Vec<_>>(), [7, 6]);
        assert_eq!(answers[1]["text"], "copied", "a clipboard change wakes a read without a new frame");
        let version = answers[1]["version"].as_u64().unwrap();
        engine.request(7, &format!(r#"{{"id":8,"op":"screen","after":{version},"timeout":50}}"#));
        engine.tick(Instant::now());
        assert!(replies.take().is_empty());
        engine.tick(Instant::now() + Duration::from_millis(60));
        let answers = replies.take();
        assert_eq!((answers[0]["id"].as_u64(), answers[0]["version"].as_u64()), (Some(8), Some(version)), "at the timeout the read answers with the same version");
    }

    #[test]
    fn status_reports_wake_held_reads_and_the_exit_drops_working_records() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        output(&mut engine, &format!("{BSU}\x1b]7501;state=working:progress=40\x1b\\"));
        engine.request(7, r#"{"id":1,"op":"status"}"#);
        let answer = replies.take().remove(0);
        assert_eq!(answer["records"], json!([{ "id": null, "state": "working", "kind": null, "progress": 40, "app": null, "title": null, "msg": null }]), "an open update doesn't hold status back");
        assert!(answer.get("reports").is_none());
        let version = answer["version"].as_u64().unwrap();
        engine.request(7, &format!(r#"{{"id":2,"op":"status","after":{version}}}"#));
        engine.request(7, &format!(r#"{{"id":3,"op":"screen","after":{version}}}"#));
        engine.tick(Instant::now());
        assert!(replies.take().is_empty());
        output(&mut engine, "\x1b]7501;state=working:progress=40\x07");
        engine.tick(Instant::now());
        let answers = replies.take();
        assert_eq!(answers.iter().map(|r| r["id"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 3], "a report that changes no record still wakes reads");
        output(&mut engine, &format!("\x1b]7501;state=done:id=build\x07\x1b]7501;state=bogus\x07{ESU}"));
        engine.handle(Event::Exited(Some(0), None));
        engine.handle(Event::OutputEnd);
        engine.request(7, r#"{"id":4,"op":"status","reports":true}"#);
        let answer = replies.take().remove(0);
        assert_eq!(answer["records"], json!([{ "id": "build", "state": "done", "kind": null, "progress": null, "app": null, "title": null, "msg": null }]), "the exit drops working records and keeps done ones");
        assert_eq!(answer["exited"], true);
        assert_eq!(answer["last"]["reason"], "unknown state: bogus");
        let verdicts: Vec<_> = answer["reports"].as_array().unwrap().iter().map(|r| r["verdict"].as_str().unwrap()).collect();
        assert_eq!(verdicts, ["accepted", "accepted", "accepted", "ignored"]);
        assert!(answer["reports"][0]["at"].as_u64().unwrap() > 1_700_000_000_000);
    }

    #[test]
    fn a_held_status_read_sees_the_first_of_several_reports_in_one_batch() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"status"}"#);
        let version = replies.take()[0]["version"].as_u64().unwrap();
        engine.request(7, &format!(r#"{{"id":2,"op":"status","after":{version}}}"#));
        output(&mut engine, &format!("{BSU}\x1b]7501;state=working\x07one{ESU}{BSU}\x1b]7501;state=done\x07two{ESU}\x1b]7501;state=error\x07"));
        let answers = replies.take();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0]["records"][0]["state"], "working");
        let version = answers[0]["version"].as_u64().unwrap();
        engine.request(7, &format!(r#"{{"id":3,"op":"status","after":{version}}}"#));
        assert_eq!(replies.take()[0]["records"][0]["state"], "error", "a read after that version gets the latest state at once");
    }

    #[test]
    fn reads_and_waits_see_each_frame_of_a_batch_that_presents_several() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        output(&mut engine, "start");
        engine.request(7, r#"{"id":1,"op":"screen"}"#);
        let version = replies.take()[0]["version"].as_u64().unwrap();
        engine.request(7, &format!(r#"{{"id":2,"op":"screen","after":{version}}}"#));
        engine.request(7, r#"{"id":3,"op":"wait","text":"Ready"}"#);
        output(&mut engine, &format!("{BSU}\x1b[H\x1b[2KReady{ESU}{BSU}\x1b[H\x1b[2KRunning{ESU}"));
        engine.tick(Instant::now());
        let answers = replies.take();
        assert_eq!(answers.iter().map(|r| r["id"].as_u64().unwrap()).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(answers[0]["text"], "Ready", "the read is answered with the first frame after its version, not the last of the batch");
        assert_eq!(engine.screen().text(), "Running");
    }

    #[test]
    fn a_stable_wait_does_not_resolve_while_an_update_is_open() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        output(&mut engine, "old");
        engine.screen();
        engine.last_change = Instant::now() - Duration::from_secs(1);
        output(&mut engine, &format!("{BSU}\x1b[Hnew"));
        engine.request(7, r#"{"id":1,"op":"wait","stable":100}"#);
        assert!(replies.take().is_empty());
        output(&mut engine, ESU);
        engine.tick(Instant::now() + Duration::from_millis(150));
        assert_eq!(replies.take()[0]["ok"], json!(true));
    }

    #[test]
    fn a_held_frame_keeps_the_cursor_color_it_was_presented_with() {
        let mut engine = engine();
        output(&mut engine, "\x1b]12;#ff0000\x07");
        let red = engine.screen().cursor_color;
        output(&mut engine, &format!("\x1b]12;#00ff00\x07{BSU}x"));
        assert_eq!(engine.screen().cursor_color, red);
        output(&mut engine, ESU);
        assert_ne!(engine.screen().cursor_color, red);
    }

    #[test]
    fn a_pixel_region_is_clipped_to_a_smaller_frame() {
        let mut engine = engine();
        let (width, height) = engine.painter.size(20, 3);
        engine.start_capture(&json!({ "pixels": { "region": { "x": 0, "y": 0, "w": width, "h": height } } })).unwrap();
        output(&mut engine, "a");
        engine.resize(&json!({ "cols": 10, "rows": 3 })).unwrap();
        let capture = engine.stop_capture().unwrap()["capture"].clone();
        let small = engine.captured_pixels(&json!({ "capture": capture, "index": 1 })).unwrap();
        assert_eq!((small["width"].as_u64(), small["height"].as_u64()), (Some(engine.painter.size(10, 3).0 as u64), Some(height as u64)));

        engine.resize(&json!({ "cols": 20, "rows": 3 })).unwrap();
        engine.start_capture(&json!({ "pixels": { "region": { "x": width - 4, "y": 0, "w": 4, "h": 4 } } })).unwrap();
        engine.resize(&json!({ "cols": 10, "rows": 3 })).unwrap();
        let capture = engine.stop_capture().unwrap()["capture"].clone();
        let empty = engine.captured_pixels(&json!({ "capture": capture, "index": 0 })).unwrap();
        assert_eq!((empty["width"].as_u64(), empty["height"].as_u64(), empty["rgba"].as_str()), (Some(0), Some(0), Some("")));
    }

    #[test]
    fn a_zoom_fits_the_grid_to_the_window_with_at_least_one_cell() {
        assert_eq!(fit_grid((176, 64), 4, (8, 16)), (21, 3));
        assert_eq!(fit_grid((182, 70), 4, (8, 16)), (21, 3));
        assert_eq!(fit_grid((20, 20), 4, (40, 80)), (1, 1));
        assert_eq!(fit_grid((4, 4), 4, (8, 16)), (1, 1));
    }

    #[test]
    fn a_font_size_change_keeps_the_window_and_recomputes_the_grid() {
        let mut engine = engine();
        let window = engine.painter.size(20, 3);
        let before = engine.painter.metrics();
        engine.start_capture(&json!({ "pixels": true })).unwrap();
        let zoomed = engine.set_font_size(&json!({ "points": 9 })).unwrap();
        let (cols, rows) = (zoomed["cols"].as_u64().unwrap(), zoomed["rows"].as_u64().unwrap());
        assert!(cols > 20 && rows > 3, "{zoomed}");
        assert!(zoomed["cellWidth"].as_u64().unwrap() < before.width as u64);
        assert_eq!((engine.config.cols as u64, engine.config.rows as u64), (cols, rows));
        assert_eq!(engine.painter.size(engine.config.cols, engine.config.rows), window);
        let frame = engine.render(false, false);
        assert_eq!((frame.width, frame.height), window);
        let capture = engine.stop_capture().unwrap();
        assert_eq!(frame_texts(&capture).len(), 1);
        let pixels = engine.captured_pixels(&json!({ "index": 0 })).unwrap();
        assert_eq!((pixels["width"].as_u64().unwrap(), pixels["height"].as_u64().unwrap()), (window.0 as u64, window.1 as u64));

        let version = engine.version;
        let same = engine.set_font_size(&json!({ "points": 9.01 })).unwrap();
        assert_eq!((same["cols"].as_u64(), same["rows"].as_u64()), (Some(cols), Some(rows)));
        assert!(engine.version == version + 1, "an unchanged cell size is not a resize");

        engine.resize(&json!({ "cols": 10, "rows": 2 })).unwrap();
        let metrics = engine.painter.metrics();
        assert_eq!(engine.painter.size(10, 2), (10 * metrics.width + 2 * engine.painter.padding, 2 * metrics.height + 2 * engine.painter.padding));
        for bad in [json!(3.9), json!(97), json!("12"), Value::Null] {
            assert!(engine.set_font_size(&json!({ "points": bad })).is_err());
        }
    }

    #[test]
    fn a_zoom_that_keeps_the_grid_is_still_a_frame() {
        let mut engine = engine();
        engine.resize(&json!({ "cols": 1, "rows": 1 })).unwrap();
        let before = engine.painter.metrics();
        engine.start_capture(&json!({ "pixels": true })).unwrap();
        let zoomed = engine.set_font_size(&json!({ "points": 12 })).unwrap();
        assert_eq!((zoomed["cols"].as_u64(), zoomed["rows"].as_u64()), (Some(1), Some(1)));
        assert_ne!((zoomed["cellWidth"].as_u64(), zoomed["cellHeight"].as_u64()), (Some(before.width as u64), Some(before.height as u64)));
        engine.set_font_size(&json!({ "points": 12.01 })).unwrap();
        assert_eq!(frame_texts(&engine.stop_capture().unwrap()).len(), 2);
    }

    #[test]
    fn a_click_in_the_zoom_margin_lands_on_the_last_cell() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let zoomed = engine.set_font_size(&json!({ "points": 9 })).unwrap();
        let (cols, rows) = (zoomed["cols"].as_u64().unwrap(), zoomed["rows"].as_u64().unwrap());
        let (width, height) = engine.painter.size(engine.config.cols, engine.config.rows);
        let sent = Sent::to_program(&engine);
        let replies = Replies::connect(&mut engine);
        engine.request(7, &json!({ "id": 1, "op": "mouse", "action": "click", "x": width - 1, "y": height - 1 }).to_string());
        engine.tick(Instant::now() + Duration::from_millis(100));
        let value = &id_replies(&replies)[0];
        assert_eq!((value["col"].as_u64(), value["row"].as_u64()), (Some(cols - 1), Some(rows - 1)));
        assert_eq!(sent.take(), format!("\x1b[<0;{cols};{rows}M\x1b[<0;{cols};{rows}m"));
    }

    #[test]
    fn the_font_size_is_checked_at_launch_and_reported_as_given() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(rx);
        let config = Config { command: vec!["/bin/sleep".into(), "30".into()], font_size: 200.0, ..Config::default() };
        let error = Engine::new(config, Sender::new(tx, Arc::new(|| {}))).err().unwrap();
        assert!(error.contains("4 to 96"), "{error}");
        let mut engine = engine();
        engine.set_font_size(&json!({ "points": 13.1 })).unwrap();
        assert_eq!(engine.info()["fontSize"], json!(13.1));
    }

    #[derive(Clone, Default)]
    struct Sent(Arc<std::sync::Mutex<Vec<u8>>>, Arc<std::sync::Mutex<Vec<usize>>>);

    impl Write for Sent {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            self.1.lock().unwrap().push(bytes.len());
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl Sent {
        fn to_program(engine: &Engine) -> Sent {
            let sent = Sent::default();
            engine.pty.writer.capture(Box::new(sent.clone()));
            sent
        }

        fn take(&self) -> String {
            String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap()
        }
    }

    #[test]
    fn the_status_query_is_answered_with_its_own_terminator_only_with_program_status_on() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        output(&mut engine, "\x1b]7501;?\x07\x1b]7501;?\x1b\\\x1b]7501;?\x18");
        assert_eq!(sent.take(), format!("\x1b]7501;{QUERY}\x07\x1b]7501;{QUERY}\x1b\\"), "a cut off query gets nothing");
        let reports = engine.status.json(true)["reports"].clone();
        assert_eq!(reports.as_array().unwrap().len(), 1, "queries are not reports; only the cut off one is logged, as cut off");
        assert_eq!(reports[0]["reason"], "the report was cut off before its end");
        engine.config.capabilities.program_status = Some(false);
        output(&mut engine, "\x1b]7501;?\x07\x1b]7501;state=idle\x07");
        assert_eq!(sent.take(), "");
        assert_eq!(engine.status.json(false)["records"][0]["state"], "idle", "reports are kept either way");
    }

    #[test]
    fn a_shell_prompt_drops_running_records_and_a_full_reset_drops_all() {
        let mut engine = engine();
        output(&mut engine, "\x1b]7501;state=working:id=a\x07\x1b]7501;state=error:id=b\x07\x1b]133;A\x07");
        assert_eq!(engine.status.json(false)["records"].as_array().unwrap().len(), 1);
        output(&mut engine, "\x1bc");
        assert_eq!(engine.status.json(false)["records"], json!([]));
    }

    const QUERY: &str = crate::status::QUERY_REPLY;
    const VISIBLE: &str = "\x1b[?999;1n";
    const HIDDEN: &str = "\x1b[?999;2n";

    #[test]
    fn visibility_reports_follow_set_visible_and_only_go_out_on_a_change_with_mode_2033_on() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        let set = |engine: &mut Engine, visible: bool| engine.set_visible(&json!({ "visible": visible })).unwrap();

        set(&mut engine, false);
        assert_eq!(sent.take(), "", "mode 2033 is off");
        assert_eq!(engine.info()["visible"], json!(false));
        output(&mut engine, "\x1b[?998n");
        assert_eq!(sent.take(), HIDDEN);
        assert_eq!(engine.screen_json(&json!({}))["visibilityReports"], json!(false));

        output(&mut engine, "\x1b[?2033h");
        assert_eq!(sent.take(), HIDDEN);
        assert_eq!(engine.screen_json(&json!({}))["visibilityReports"], json!(true));
        set(&mut engine, false);
        assert_eq!(sent.take(), "", "the state did not change");
        set(&mut engine, true);
        assert_eq!(sent.take(), VISIBLE);
        set(&mut engine, true);
        assert_eq!(sent.take(), "");
        set(&mut engine, false);
        assert_eq!(sent.take(), HIDDEN);
        output(&mut engine, "\x1b[?2033h\x1b[?998n");
        assert_eq!(sent.take(), format!("{HIDDEN}{HIDDEN}"));

        output(&mut engine, "\x1b[?2033l");
        set(&mut engine, true);
        assert_eq!(sent.take(), "", "mode 2033 was turned off");
        assert_eq!(engine.info()["visible"], json!(true));
        output(&mut engine, "\x1b[?998n");
        assert_eq!(sent.take(), VISIBLE);

        for bad in [json!("false"), json!(0), Value::Null] {
            assert!(engine.set_visible(&json!({ "visible": bad })).is_err());
        }
    }

    #[test]
    fn a_terminal_launched_hidden_reports_hidden_when_the_program_enables_reports() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::mem::forget(rx);
        let config = Config { command: vec!["/bin/sleep".into(), "30".into()], visible: false, ..Config::default() };
        let mut engine = Engine::new(config, Sender::new(tx, Arc::new(|| {}))).unwrap();
        let sent = Sent::to_program(&engine);
        assert_eq!(engine.info()["visible"], json!(false));
        output(&mut engine, "\x1b[?2033h");
        assert_eq!(sent.take(), HIDDEN);
        engine.set_visible(&json!({ "visible": true })).unwrap();
        assert_eq!(sent.take(), VISIBLE);
    }

    fn ms(durations: impl IntoIterator<Item = Duration>) -> Vec<f64> {
        durations.into_iter().map(|d| (d.as_secs_f64() * 1000.0 * 100.0).round() / 100.0).collect()
    }

    #[test]
    fn a_drag_spreads_its_moves_over_the_duration_and_replies_after_the_release() {
        assert_eq!(ms(drag_schedule(4, 100.0)), [25.0, 25.0, 25.0, 25.0, 5.0]);
        assert_eq!(ms(drag_schedule(3, 0.0)), [5.0, 5.0, 5.0, 5.0]);
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":0,"y":0,"unit":"cell"},"to":{"x":8,"y":2,"unit":"cell"},"steps":4,"duration":100}"#);
        let (from, to) = (engine.point(&json!({ "x": 0, "y": 0, "unit": "cell" }), "from").unwrap(), engine.point(&json!({ "x": 8, "y": 2, "unit": "cell" }), "to").unwrap());
        assert_eq!((engine.pointer, engine.held.is_some()), (Some(from), true));
        let first = engine.inputs.front().unwrap().at;
        assert_eq!(ms(engine.inputs.iter().map(|q| q.at - first)), [0.0, 25.0, 50.0, 75.0, 80.0]);
        engine.tick(first + Duration::from_millis(50));
        assert!(replies.take().is_empty());
        assert_eq!(engine.inputs.len(), 2);
        assert!(engine.pointer.unwrap().0 > from.0 && engine.pointer.unwrap().0 < to.0);
        engine.tick(first + Duration::from_millis(80));
        let reply = replies.take();
        assert_eq!((reply[0]["id"].as_u64(), reply[0]["ok"].as_bool()), (Some(1), Some(true)));
        assert_eq!((engine.pointer, engine.held), (Some(to), None));
    }

    #[test]
    fn a_drag_with_bad_steps_duration_or_points_is_an_error() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        let bad = [r#""steps":0"#, r#""steps":2.5"#, r#""steps":10001"#, r#""steps":1e10"#, r#""duration":-1"#, r#""duration":"fast""#, r#""duration":600001"#, r#""duration":1e300"#];
        for (id, extra) in bad.iter().enumerate() {
            engine.request(7, &format!(r#"{{"id":{id},"op":"drag","from":{{"x":1,"y":1}},"to":{{"x":5,"y":5}},{extra}}}"#));
        }
        engine.request(7, r#"{"id":99,"op":"drag","from":{"x":1,"y":1}}"#);
        let errors: Vec<String> = replies.take().iter().map(|r| r["error"].as_str().unwrap().to_string()).collect();
        assert_eq!(errors.len(), 9);
        assert!(errors[..4].iter().all(|e| e.contains("steps must be a whole number from 1 to 10000")), "{errors:?}");
        assert!(errors[4..8].iter().all(|e| e.contains("duration must be from 0 to 600000")), "{errors:?}");
        assert!(errors[8].contains("from and to"), "{errors:?}");
        assert!(engine.inputs.is_empty());
    }

    #[test]
    fn the_longest_drag_is_scheduled_and_input_too_far_out_is_an_error() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":1,"y":1},"to":{"x":5,"y":5},"steps":10000,"duration":600000}"#);
        assert_eq!(engine.inputs.len(), 10001);
        engine.inputs.clear();
        engine.input_ready = Instant::now();
        let pending = Pending { client: 7, id: json!(2), value: json!({}), op: "type".into(), started: Instant::now(), args: None };
        engine.enqueue(vec![Chunk::new(Input::Text("a".into()), Duration::MAX), Chunk::new(Input::Text("b".into()), Duration::MAX)], pending);
        let reply = replies.take();
        assert!(reply[0]["error"].as_str().unwrap().contains("too long"), "{reply:?}");
        assert!(engine.inputs.is_empty());
    }

    #[test]
    fn queued_input_options_are_bounded() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        let bad = [
            (r#"{"op":"type","text":"ab","delay":600001}"#, "type delay must be a whole number from 0 to 600000"),
            (r#"{"op":"type","text":"ab","delay":null}"#, "type delay"),
            (r#"{"op":"press","keys":["a"],"count":1001}"#, "press count must be a whole number from 1 to 1000"),
            (r#"{"op":"mouse","action":"click","x":1,"y":1,"count":1001}"#, "click count must be a whole number from 1 to 1000"),
            (r#"{"op":"mouse","action":"click","x":1,"y":1,"count":0}"#, "click count"),
            (r#"{"op":"mouse","action":"wheel","x":1,"y":1,"deltaY":-1001}"#, "wheel deltaY must be a whole number from -1000 to 1000"),
            (r#"{"op":"mouse","action":"wheel","x":1,"y":1,"deltaY":1.5}"#, "wheel deltaY"),
            (r#"{"op":"mouse","action":"click","x":1,"y":1,"button":"thumb"}"#, "unknown mouse button \"thumb\""),
            (r#"{"op":"mouse","action":"click","x":1,"y":1,"mods":["hyper"]}"#, "unknown mouse modifiers"),
            (r#"{"op":"drag","from":{"x":1,"y":1},"to":{"x":5,"y":5},"mods":"shift"}"#, "unknown mouse modifiers"),
        ];
        for (request, _) in bad {
            engine.request(7, request);
        }
        let errors: Vec<String> = replies.take().iter().map(|r| r["error"].as_str().unwrap_or("").to_string()).collect();
        for ((request, expected), error) in bad.iter().zip(&errors) {
            assert!(error.contains(expected), "{request}: {error}");
        }
        assert_eq!(errors.len(), bad.len());
        assert!(engine.inputs.is_empty());
    }

    #[test]
    fn a_type_delay_goes_between_characters_and_not_after_the_last_one() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        let before = Instant::now();
        engine.request(7, r#"{"id":1,"op":"type","text":"a","delay":600000}"#);
        assert_eq!(sent.take(), "a");
        assert!(engine.input_ready >= before + KEY_GAP && engine.input_ready <= Instant::now() + KEY_GAP);
        engine.input_ready = Instant::now();
        engine.request(7, r#"{"id":2,"op":"type","text":"abc","delay":100}"#);
        let first = engine.input_ready - KEY_GAP - Duration::from_millis(200);
        assert_eq!(ms(engine.inputs.iter().map(|q| q.at - first)), [100.0, 200.0]);
        engine.request(8, r#"{"id":1,"op":"press","keys":["d"]}"#);
        assert_eq!(ms([engine.inputs.back().unwrap().at - first]), [205.0]);
        engine.tick(first + Duration::from_millis(205));
        assert_eq!(sent.take(), "abcd");
        engine.input_ready = Instant::now();
        engine.request(7, r#"{"id":3,"op":"type","text":"ef","delay":2}"#);
        assert_eq!(engine.input_ready - engine.inputs.back().unwrap().at, KEY_GAP, "a delay shorter than the key gap still ends on the key gap");
    }

    #[test]
    fn a_bare_escape_typed_last_with_a_delay_holds_the_next_input_for_the_escape_gap_only() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        engine.request(7, r#"{"id":1,"op":"type","text":"a\u001b","delay":1000}"#);
        let escape = engine.inputs.front().unwrap().at;
        engine.tick(escape);
        assert_eq!(sent.take(), "a\x1b");
        engine.request(8, r#"{"id":1,"op":"press","keys":["x"]}"#);
        let next = engine.inputs.front().unwrap().at;
        assert!(next >= escape + ESCAPE_GAP && next < escape + Duration::from_millis(500), "{:?}", next - escape);
    }

    #[test]
    fn input_after_a_bare_escape_waits_and_unambiguous_escapes_do_not() {
        let mut engine = engine();
        let before = Instant::now();
        engine.request(7, r#"{"id":1,"op":"type","text":"\u001ba","delay":1}"#);
        assert!(engine.inputs.front().unwrap().at >= before + ESCAPE_GAP);
        assert!(engine.input_ready >= before + ESCAPE_GAP);
        engine.inputs.clear();
        engine.input_ready = Instant::now();
        engine.request(7, r#"{"id":2,"op":"press","keys":["Escape"]}"#);
        assert!(engine.input_ready >= before + ESCAPE_GAP);
        engine.input_ready = Instant::now();
        output(&mut engine, "\x1b[>1u");
        engine.request(7, r#"{"id":3,"op":"press","keys":["Escape","a"]}"#);
        assert!(engine.inputs.front().unwrap().at <= Instant::now() + KEY_GAP);
    }

    #[test]
    fn a_chunk_that_fails_to_encode_drops_the_rest_of_its_request() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        let event = |action: &str, gap| Chunk::new(Input::Mouse(json!({ "action": action, "x": 1, "y": 1 }), None), gap);
        let pending = Pending { client: 7, id: json!(1), value: json!({}), op: "drag".into(), started: Instant::now(), args: None };
        let second = Duration::from_secs(1);
        engine.enqueue(vec![event("down", second), event("bogus", second), Chunk::new(Input::Text("x".into()), second), event("up", KEY_GAP)], pending);
        engine.request(7, r#"{"id":2,"op":"type","text":"later"}"#);
        assert!(engine.held.is_some() && id_replies(&replies).is_empty());
        let failed = Instant::now() + Duration::from_millis(1100);
        engine.tick(failed);
        let reply = id_replies(&replies);
        assert_eq!(reply.len(), 1);
        assert!(reply[0]["error"].as_str().unwrap().contains("\"bogus\""), "{reply:?}");
        assert_eq!(engine.inputs.len(), 1, "only the later type is left");
        assert_eq!(engine.inputs.front().unwrap().at, failed + KEY_GAP, "and it moves up into the time the dropped chunks held");
        assert!(engine.held.is_none());
    }

    fn exit(engine: &mut Engine) {
        engine.handle(Event::Exited(Some(3), None));
        engine.handle(Event::OutputEnd);
        engine.tick(Instant::now());
    }

    fn id_replies(replies: &Replies) -> Vec<Value> {
        replies.take().into_iter().filter(|r| r.get("id").is_some()).collect()
    }

    #[test]
    fn on_exit_queued_input_is_dropped_and_only_requests_that_sent_nothing_fail() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":1,"y":1},"to":{"x":50,"y":20},"steps":4,"duration":1000}"#);
        engine.request(7, r#"{"id":2,"op":"type","text":"abc","delay":100}"#);
        assert!(engine.held.is_some());
        exit(&mut engine);
        let replies_now = id_replies(&replies);
        assert_eq!(replies_now.len(), 2);
        assert_eq!((replies_now[0]["id"].as_u64(), replies_now[0]["ok"].as_bool()), (Some(1), Some(true)));
        assert_eq!((replies_now[1]["id"].as_u64(), replies_now[1]["ok"].as_bool()), (Some(2), Some(false)));
        assert!(replies_now[1]["error"].as_str().unwrap().contains("has exited (code 3)"));
        assert!(engine.inputs.is_empty());
        assert!(engine.held.is_none());
        engine.request(7, r#"{"id":3,"op":"drag","from":{"x":1,"y":1},"to":{"x":50,"y":20}}"#);
        assert!(id_replies(&replies)[0]["error"].as_str().unwrap().contains("has exited"));
    }

    #[test]
    fn a_mouse_request_behind_a_drag_changes_the_pointer_when_it_is_written() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":10,"y":10},"to":{"x":50,"y":20},"steps":2,"duration":100}"#);
        engine.request(7, r#"{"id":2,"op":"mouse","action":"click","x":200,"y":30}"#);
        let pad = engine.painter.padding as f32;
        assert_eq!(engine.pointer, Some((pad, pad)), "a drag from the margin starts on the nearest cell");
        assert!(engine.held.is_some());
        while let Some(at) = engine.inputs.front().map(|q| q.at) {
            engine.tick(at.max(Instant::now() + Duration::from_millis(200)));
        }
        let reply = id_replies(&replies);
        assert_eq!(reply.len(), 2);
        assert_eq!((reply[1]["ok"].as_bool(), reply[1]["sent"].as_bool(), reply[1]["mouseTracking"].as_bool()), (Some(true), Some(false), Some(false)));
        assert_eq!((engine.pointer, engine.held), (Some((200.0, 30.0)), None));
    }

    #[test]
    fn a_cell_drag_lands_on_its_cells_when_the_font_size_changes_mid_drag() {
        let mut engine = engine();
        engine.resize(&json!({ "cols": 40, "rows": 10 })).unwrap();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":0,"y":0,"unit":"cell"},"to":{"x":5,"y":1,"unit":"cell"},"steps":4,"duration":100}"#);
        assert_eq!(sent.take(), "\x1b[<0;1;1M");
        let zoomed = engine.set_font_size(&json!({ "points": 30 })).unwrap();
        assert!(zoomed["cols"].as_u64().unwrap() > 5 && zoomed["rows"].as_u64().unwrap() > 1, "{zoomed}");
        engine.tick(Instant::now() + Duration::from_millis(200));
        assert_eq!(sent.take(), "\x1b[<32;2;1M\x1b[<32;4;2M\x1b[<32;5;2M\x1b[<32;6;2M\x1b[<0;6;2m");
        let reply = id_replies(&replies);
        assert_eq!((reply[0]["col"].as_u64(), reply[0]["row"].as_u64()), (Some(5), Some(1)));
    }

    #[test]
    fn a_pixel_point_stays_put_when_the_font_size_changes_mid_drag() {
        let mut engine = engine();
        engine.resize(&json!({ "cols": 40, "rows": 10 })).unwrap();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let replies = Replies::connect(&mut engine);
        let (x, y) = engine.point(&json!({ "x": 10, "y": 3, "unit": "cell" }), "to").unwrap();
        engine.request(7, &json!({ "id": 1, "op": "drag", "from": { "x": 0, "y": 0, "unit": "cell" }, "to": { "x": x, "y": y }, "steps": 4, "duration": 100 }).to_string());
        engine.set_font_size(&json!({ "points": 30 })).unwrap();
        engine.tick(Instant::now() + Duration::from_millis(200));
        let reply = id_replies(&replies);
        let (_, there) = engine.perform_mouse(&json!({ "action": "move", "x": x, "y": y }), None).unwrap();
        assert_ne!((there["col"].as_u64(), there["row"].as_u64()), (Some(10), Some(3)));
        assert_eq!((reply[0]["col"].as_u64(), reply[0]["row"].as_u64()), (there["col"].as_u64(), there["row"].as_u64()));
    }

    #[test]
    fn a_drag_move_on_a_cell_boundary_reports_the_cell_it_starts() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":1,"y":0,"unit":"cell"},"to":{"x":4,"y":0,"unit":"cell"},"steps":6}"#);
        engine.tick(Instant::now() + Duration::from_millis(100));
        assert_eq!(sent.take(), "\x1b[<0;2;1M\x1b[<32;3;1M\x1b[<32;3;1M\x1b[<32;4;1M\x1b[<32;4;1M\x1b[<32;5;1M\x1b[<32;5;1M\x1b[<0;5;1m");
    }

    #[test]
    fn everything_sent_to_the_program_goes_out_in_the_write_size_pieces() {
        for (write_size, expected) in [(None, vec![6, 64, 64, 64, 8, 6, 4]), (Some(0), vec![6, 200, 6, 4]), (Some(100), vec![6, 100, 100, 6, 4])] {
            let (tx, rx) = std::sync::mpsc::channel();
            std::mem::forget(rx);
            let mut config = Config { command: vec!["/bin/sleep".into(), "30".into()], cols: 20, rows: 3, ..Config::default() };
            config.capabilities.write_size = write_size;
            let mut engine = Engine::new(config, Sender::new(tx, Arc::new(|| {}))).unwrap();
            let sent = Sent::to_program(&engine);
            output(&mut engine, "\x1b[?2004h");
            engine.request(7, &json!({ "id": 1, "op": "paste", "text": "x".repeat(200) }).to_string());
            while let Some(at) = engine.inputs.front().map(|q| q.at) {
                engine.tick(at.max(Instant::now()));
            }
            output(&mut engine, "\x1b[5n");
            assert_eq!(sent.take(), format!("\x1b[200~{}\x1b[201~\x1b[0n", "x".repeat(200)), "{write_size:?}");
            assert_eq!(*sent.1.lock().unwrap(), expected, "{write_size:?}");
        }
    }

    #[test]
    fn queued_input_is_encoded_and_captioned_when_it_is_written() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":1,"y":1},"to":{"x":50,"y":20},"steps":2,"duration":100}"#);
        engine.request(7, r#"{"id":2,"op":"paste","text":"hi"}"#);
        assert!(engine.caption.is_none());
        output(&mut engine, "\x1b[?2004h");
        while let Some(at) = engine.inputs.front().map(|q| q.at) {
            engine.tick(at.max(Instant::now() + Duration::from_millis(200)));
        }
        let reply = id_replies(&replies);
        assert_eq!((reply[1]["id"].as_u64(), reply[1]["bracketed"].as_bool()), (Some(2), Some(true)));
        assert_eq!(engine.caption.as_ref().map(|(c, _)| c.shown()).as_deref(), Some("paste 2 chars"));
    }

    #[test]
    fn a_queued_request_is_profiled_until_its_last_chunk_is_written() {
        let mut engine = engine();
        let path = std::env::temp_dir().join(format!("testingterm-drag-profile-{}.json", std::process::id()));
        engine.request(7, &json!({ "id": 0, "op": "profile", "action": "start", "path": path }).to_string());
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":1,"y":1},"to":{"x":50,"y":20},"steps":4,"duration":400}"#);
        engine.tick(Instant::now() + Duration::from_millis(500));
        engine.request(7, r#"{"id":2,"op":"profile","action":"stop"}"#);
        let trace: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        let drag = trace["traceEvents"].as_array().unwrap().iter().find(|e| e["name"] == "drag").unwrap().clone();
        assert!(drag["dur"].as_f64().unwrap() >= 400_000.0, "{drag}");
    }

    #[test]
    fn drag_point_errors_say_which_point() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":1},"to":{"x":5,"y":5}}"#);
        engine.request(7, r#"{"id":2,"op":"drag","from":{"x":1,"y":1},"to":{"y":5}}"#);
        engine.request(7, r#"{"id":3,"op":"drag","from":{"x":1,"y":1},"to":{"x":5,"y":5},"steps":null}"#);
        engine.request(7, r#"{"id":4,"op":"drag","from":{"x":1,"y":1},"to":{"x":5,"y":5},"duration":null}"#);
        let errors: Vec<String> = id_replies(&replies).iter().map(|r| r["error"].as_str().unwrap().to_string()).collect();
        assert_eq!(errors[0], "drag from needs x and y");
        assert_eq!(errors[1], "drag to needs x and y");
        assert!(errors[2].contains("steps") && errors[2].contains("null"), "{errors:?}");
        assert!(errors[3].contains("duration") && errors[3].contains("null"), "{errors:?}");
    }

    #[test]
    fn exit_signals_are_reported_by_their_sig_name() {
        for (number, name) in SIGNALS {
            assert_eq!(signal_name(&strsignal(number).unwrap()), name, "signal {number}");
            assert_eq!(signal_name(&format!("Signal {number}")), name);
        }
        assert_eq!(signal_name("Signal 200"), "Signal 200");
        #[cfg(target_os = "linux")]
        for (glibc, name) in [("Hangup", "SIGHUP"), ("Interrupt", "SIGINT"), ("Quit", "SIGQUIT"), ("Aborted", "SIGABRT"), ("Killed", "SIGKILL"), ("Segmentation fault", "SIGSEGV"), ("Broken pipe", "SIGPIPE"), ("Terminated", "SIGTERM")] {
            assert_eq!(signal_name(glibc), name);
        }
        #[cfg(target_os = "macos")]
        assert_eq!(signal_name("Interrupt: 2"), "SIGINT");
    }

    #[test]
    fn a_disconnected_clients_queued_input_is_dropped_its_drag_released_and_later_input_moves_up() {
        let mut engine = engine();
        engine.resize(&json!({ "cols": 40, "rows": 10 })).unwrap();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        let other = Replies::default();
        engine.handle(Event::Connected(8, Box::new(other.clone())));
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":0,"y":0,"unit":"cell"},"to":{"x":30,"y":0,"unit":"cell"},"steps":10000,"duration":600000}"#);
        engine.request(7, r#"{"id":2,"op":"type","text":"never","delay":100}"#);
        let start = engine.inputs.front().unwrap().at;
        engine.tick(start + Duration::from_secs(25));
        engine.request(8, r#"{"id":1,"op":"press","keys":["x"]}"#);
        assert!(engine.inputs.back().unwrap().at > start + Duration::from_secs(600));
        assert!(sent.take().ends_with("\x1b[<32;2;1M"));
        engine.handle(Event::Disconnected(7));
        assert_eq!(sent.take(), "\x1b[<0;2;1m", "released where the pointer is");
        assert!(engine.held.is_none());
        assert_eq!(engine.inputs.len(), 1);
        engine.tick(start + Duration::from_secs(25) + KEY_GAP);
        assert_eq!(sent.take(), "x");
        assert_eq!(id_replies(&other)[0]["ok"].as_bool(), Some(true));
        assert!(engine.inputs.is_empty());
    }

    #[test]
    fn a_disconnect_keeps_other_clients_input_and_its_pace() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        hold_inputs(&mut engine);
        engine.request(8, r#"{"id":1,"op":"type","text":"abc","delay":100}"#);
        engine.request(7, r#"{"id":1,"op":"type","text":"dropped","delay":100}"#);
        engine.request(8, r#"{"id":2,"op":"type","text":"d"}"#);
        tick_next(&mut engine);
        let next = engine.inputs.front().unwrap().at;
        engine.handle(Event::Disconnected(7));
        assert_eq!(ms(engine.inputs.iter().map(|q| q.at - next)), [0.0, 100.0, 105.0]);
        engine.tick(next + Duration::from_millis(105));
        assert_eq!(sent.take(), "abcd");
    }

    #[test]
    fn a_disconnect_right_after_a_bare_escape_still_holds_back_the_next_input() {
        let mut engine = engine();
        let before = Instant::now();
        engine.request(7, r#"{"id":1,"op":"type","text":"\u001bab","delay":1000}"#);
        engine.request(8, r#"{"id":1,"op":"type","text":"x"}"#);
        engine.handle(Event::Disconnected(7));
        let next = engine.inputs.front().unwrap().at;
        assert!(next >= before + ESCAPE_GAP && next < before + Duration::from_millis(500));
    }

    #[test]
    fn closing_mid_drag_releases_the_button() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":0,"y":0,"unit":"cell"},"to":{"x":10,"y":2,"unit":"cell"},"steps":4,"duration":60000}"#);
        assert_eq!(sent.take(), "\x1b[<0;1;1M");
        engine.shutdown(true);
        assert_eq!(sent.take(), "\x1b[<0;1;1m");
        assert!(engine.inputs.is_empty() && engine.held.is_none());
    }

    fn caption_frame(engine: &mut Engine, request: Value) -> Frame {
        engine.request(7, &request.to_string());
        engine.tick(Instant::now() + Duration::from_millis(20));
        engine.render(true, false)
    }

    fn changed_columns(a: &Frame, b: &Frame) -> Vec<u32> {
        (0..a.width).filter(|x| (0..a.height).any(|y| {
            let i = ((y * a.width + x) * 4) as usize;
            a.pixels[i..i + 3] != b.pixels[i..i + 3]
        })).collect()
    }

    fn assert_caption_inside(engine: &mut Engine, request: Value) -> (Frame, u32) {
        let with = caption_frame(engine, request.clone());
        let changed = changed_columns(&with, &engine.render(false, false));
        assert!(!changed.is_empty(), "{request}: no caption was drawn");
        let (left, right) = (changed[0], *changed.last().unwrap());
        assert!(left > 0 && right < with.width - 1, "{request}: caption spans x {left}..={right} of a {} px wide frame", with.width);
        (with, right)
    }

    fn dialog_engine() -> (Engine, Replies, Replies, std::path::PathBuf) {
        let mut engine = engine();
        engine.resized(60, 20);
        let (shim, test) = (Replies::default(), Replies::default());
        engine.handle(Event::Connected(7, Box::new(shim.clone())));
        engine.handle(Event::Connected(8, Box::new(test.clone())));
        let dir = std::env::temp_dir().join(format!("tt-engine-dialog-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Zork.ttf"), "").unwrap();
        (engine, shim, test, dir)
    }

    fn open_dialog(engine: &mut Engine, dir: &std::path::Path, tool: &str) {
        engine.request(7, &json!({ "id": 1, "op": "dialog", "action": "open", "tool": tool, "kind": "open", "types": ["public.font"], "multiple": false, "prompt": "Add a font", "location": dir, "home": dir }).to_string());
    }

    fn differs(a: &Frame, b: &Frame) -> bool {
        a.pixels != b.pixels
    }

    #[test]
    fn a_file_dialog_is_drawn_only_with_the_overlay_and_never_in_screenshots() {
        let (mut engine, _shim, _test, dir) = dialog_engine();
        let before = engine.render(false, false);
        for tool in ["osascript", "zenity"] {
            open_dialog(&mut engine, &dir, tool);
            assert!(differs(&engine.render(true, false), &before), "{tool}: no dialog drawn");
            assert!(!differs(&engine.render(false, false), &before), "{tool}: the dialog leaked into a screenshot");
            engine.request(8, &json!({ "id": 2, "op": "dialog", "action": "cancel" }).to_string());
        }
        engine.caption = None;
        assert!(!differs(&engine.render(true, false), &engine.render(false, false)), "a cancelled dialog is still drawn");
        engine.config.overlay = false;
        open_dialog(&mut engine, &dir, "osascript");
        assert!(!differs(&engine.render(true, false), &before), "overlay: false still drew the dialog");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wait_sees_the_oldest_dialog_and_choose_answers_it_at_once_when_nobody_watches() {
        let (mut engine, shim, test, dir) = dialog_engine();
        engine.request(8, &json!({ "id": 1, "op": "dialog", "action": "wait", "timeout": 1000 }).to_string());
        assert!(test.take().is_empty());
        open_dialog(&mut engine, &dir, "osascript");
        open_dialog(&mut engine, &dir, "zenity");
        let waited = test.take();
        assert_eq!((waited[0]["dialog"]["id"].clone(), waited[0]["dialog"]["tool"].clone(), waited[0]["dialog"]["prompt"].clone()), (json!(1), json!("osascript"), json!("Add a font")));
        let zork = dir.join("Zork.ttf").to_string_lossy().into_owned();
        engine.request(8, &json!({ "id": 2, "op": "dialog", "action": "choose", "dialog": 1, "paths": [zork.clone(), zork.clone()] }).to_string());
        assert!(test.take()[0]["error"].as_str().unwrap().contains("takes one path"));
        engine.request(8, &json!({ "id": 3, "op": "dialog", "action": "choose", "dialog": 1, "paths": [zork] }).to_string());
        assert_eq!(shim.take(), vec![json!({ "id": 1, "ok": true, "paths": [dir.join("Zork.ttf")] })]);
        assert_eq!(test.take(), vec![json!({ "id": 3, "ok": true })]);
        engine.request(8, &json!({ "id": 4, "op": "dialog", "action": "wait" }).to_string());
        assert_eq!(test.take()[0]["dialog"]["id"], json!(2));
        engine.request(8, &json!({ "id": 5, "op": "dialog", "action": "choose", "dialog": 1, "paths": [] }).to_string());
        assert_eq!(test.take()[0]["error"], json!("file dialog 1 is closed"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refused_dialog_fails_the_wait_that_would_have_seen_it_in_order() {
        let (mut engine, shim, test, dir) = dialog_engine();
        let refuse = |engine: &mut Engine, error: &str| engine.request(9, &json!({ "id": 1, "op": "dialog", "action": "unsupported", "tool": "osascript", "error": error }).to_string());
        let wait = |engine: &mut Engine, id: u64| engine.request(8, &json!({ "id": id, "op": "dialog", "action": "wait", "timeout": 1000 }).to_string());
        engine.handle(Event::Connected(9, Box::new(Replies::default())));
        wait(&mut engine, 1);
        refuse(&mut engine, "unsupported choose file name script: choose file name");
        let failed = test.take();
        assert_eq!((failed[0]["ok"].clone(), failed[0]["error"].clone()), (json!(false), json!("unsupported choose file name script: choose file name")));
        open_dialog(&mut engine, &dir, "osascript");
        refuse(&mut engine, "unsupported kdialog option: --getsavefilename");
        wait(&mut engine, 2);
        assert_eq!(test.take()[0]["dialog"]["id"], json!(2), "the open dialog is older than the second refusal");
        engine.request(8, &json!({ "id": 3, "op": "dialog", "action": "cancel" }).to_string());
        assert_eq!(shim.take(), vec![json!({ "id": 1, "ok": true, "cancelled": true })]);
        test.take();
        wait(&mut engine, 4);
        assert_eq!(test.take()[0]["error"], json!("unsupported kdialog option: --getsavefilename"));
        wait(&mut engine, 5);
        assert!(test.take().is_empty(), "a refusal is reported once");
        refuse(&mut engine, "unsupported kdialog option: --getsaveurl");
        assert_eq!(test.take()[0]["error"], json!("unsupported kdialog option: --getsaveurl"), "a waiting wait sees a new refusal");
        refuse(&mut engine, "unsupported zenity --file-selection option: --save");
        open_dialog(&mut engine, &dir, "zenity");
        engine.request(8, &json!({ "id": 6, "op": "dialog", "action": "cancel" }).to_string());
        assert_eq!(test.take().last().unwrap()["error"], json!("unsupported zenity --file-selection option: --save"), "choose and cancel see an older refusal first");
        engine.request(8, &json!({ "id": 7, "op": "dialog", "action": "cancel" }).to_string());
        assert_eq!(shim.take().last().unwrap()["cancelled"], json!(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_watched_choose_plays_out_before_anyone_gets_the_answer() {
        let (mut engine, shim, test, dir) = dialog_engine();
        engine.config.headed = true;
        open_dialog(&mut engine, &dir, "kdialog");
        let shown = engine.render(true, false);
        let zork = dir.join("Zork.ttf").to_string_lossy().into_owned();
        let started = Instant::now();
        engine.request(8, &json!({ "id": 1, "op": "dialog", "action": "choose", "dialog": 1, "paths": [zork] }).to_string());
        engine.request(8, &json!({ "id": 2, "op": "dialog", "action": "cancel", "dialog": 1 }).to_string());
        assert!(test.take()[0]["error"].as_str().unwrap().contains("already being answered"));
        let version = engine.version();
        assert!(engine.tick(started + Duration::from_millis(300)).is_some());
        assert!(engine.version() > version, "highlighting the row is a new frame");
        assert!(differs(&engine.render(true, false), &shown));
        assert!(shim.take().is_empty() && test.take().is_empty());
        engine.tick(started + Duration::from_millis(800));
        assert_eq!(shim.take()[0]["paths"], json!([dir.join("Zork.ttf")]));
        assert_eq!(test.take(), vec![json!({ "id": 1, "ok": true })]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_programs_exit_cancels_open_dialogs_and_a_vanished_stand_in_fails_its_answer() {
        let (mut engine, shim, test, dir) = dialog_engine();
        engine.config.headed = true;
        open_dialog(&mut engine, &dir, "osascript");
        engine.request(8, &json!({ "id": 1, "op": "dialog", "action": "cancel" }).to_string());
        engine.handle(Event::Disconnected(7));
        assert!(test.take()[0]["error"].as_str().unwrap().contains("went away"));
        assert!(engine.dialogs.list.is_empty());
        let shim = { engine.handle(Event::Connected(7, Box::new(shim.clone()))); shim };
        open_dialog(&mut engine, &dir, "osascript");
        engine.handle(Event::Exited(Some(0), None));
        assert_eq!(shim.take(), vec![json!({ "id": 1, "ok": true, "cancelled": true })]);
        open_dialog(&mut engine, &dir, "zenity");
        assert_eq!(shim.take(), vec![json!({ "id": 1, "ok": true, "cancelled": true })], "a dialog opened after the exit is cancelled at once");
        assert!(engine.dialogs.list.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_long_caption_stays_inside_the_frame_and_ends_with_the_latest_text() {
        let mut engine = engine();
        Replies::connect(&mut engine);
        let typed = |end: &str| json!({ "id": 1, "op": "type", "text": format!("git commit -m \"Keep long captions inside the frame of the video\" {end}") });
        let (first, right) = assert_caption_inside(&mut engine, typed("END1"));
        let (second, _) = assert_caption_inside(&mut engine, typed("END2"));
        let cw = engine.painter.metrics().width;
        let last_cell = right + 1 - (10.0 * engine.painter.scale) as u32 - cw;
        let changed = changed_columns(&first, &second);
        assert!(!changed.is_empty() && changed[0] >= last_cell && *changed.last().unwrap() <= right, "the last character typed should be the caption's last cell, x {last_cell}..={right}; changed {changed:?}");
        engine.set_font_size(&json!({ "points": 40 })).unwrap();
        assert_caption_inside(&mut engine, typed("END1"));
        engine.resize(&json!({ "cols": 8, "rows": 3 })).unwrap();
        assert_caption_inside(&mut engine, typed("END1"));
        assert_caption_inside(&mut engine, json!({ "id": 2, "op": "press", "keys": ["ctrl+shift+alt+PageDown", "ctrl+shift+alt+PageUp"], "count": 12 }));
        assert_caption_inside(&mut engine, json!({ "id": 3, "op": "paste", "text": "x".repeat(123_456_789 / 1000) }));
    }

    // The centre of the overlay pointer as drawn, from a frame with the overlay against one without (and no click ripple).
    fn pointer_box(engine: &mut Engine) -> (f32, f32) {
        engine.ripple = None;
        let (with, without) = (engine.render(true, false), engine.render(false, false));
        let changed: Vec<(u32, u32)> = (0..with.height).flat_map(|y| (0..with.width).map(move |x| (x, y))).filter(|(x, y)| {
            let i = ((y * with.width + x) * 4) as usize;
            with.pixels[i..i + 3] != without.pixels[i..i + 3]
        }).collect();
        assert!(!changed.is_empty(), "no pointer was drawn");
        let (xs, ys): (Vec<u32>, Vec<u32>) = changed.into_iter().unzip();
        let mid = |v: &[u32]| (*v.iter().min().unwrap() + *v.iter().max().unwrap()) as f32 / 2.0;
        (mid(&xs), mid(&ys))
    }

    fn cell_of(engine: &mut Engine, (x, y): (f32, f32)) -> (u32, u32) {
        let (metrics, pad) = (engine.painter.metrics(), engine.painter.padding as f32);
        (((x - pad) / metrics.width as f32).floor() as u32, ((y - pad) / metrics.height as f32).floor() as u32)
    }

    #[test]
    fn the_pointer_is_drawn_on_the_edge_cell_a_mouse_request_past_the_grid_goes_to() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1003h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"click","x":60,"y":1,"unit":"cell"}"#);
        engine.tick(Instant::now() + Duration::from_millis(600));
        assert_eq!(sent.take(), "\x1b[<0;20;2M\x1b[<0;20;2m");
        let reply = id_replies(&replies);
        assert_eq!((reply[0]["col"].as_u64(), reply[0]["row"].as_u64()), (Some(19), Some(1)));
        let drawn = pointer_box(&mut engine);
        assert_eq!(cell_of(&mut engine, drawn), (19, 1), "pointer drawn at {drawn:?}");

        engine.request(7, r#"{"id":2,"op":"mouse","action":"move","x":-5,"y":-500}"#);
        engine.tick(Instant::now() + Duration::from_millis(1200));
        assert_eq!(sent.take(), "\x1b[<35;1;1M");
        let drawn = pointer_box(&mut engine);
        assert_eq!(cell_of(&mut engine, drawn), (0, 0), "pointer drawn at {drawn:?}");
    }

    #[test]
    fn a_drag_past_the_grid_moves_the_pointer_along_the_edge_with_the_input() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":10,"y":1,"unit":"cell"},"to":{"x":50,"y":9,"unit":"cell"},"steps":4,"duration":400}"#);
        let first = engine.inputs.front().unwrap().at;
        engine.tick(first + Duration::from_millis(300));
        assert!(sent.take().ends_with("\x1b[<32;20;3M"), "the third move goes to the bottom-right cell");
        let drawn = pointer_box(&mut engine);
        assert_eq!(cell_of(&mut engine, drawn), (19, 2), "pointer drawn at {drawn:?}");
        engine.tick(first + Duration::from_millis(600));
        assert_eq!(sent.take(), "\x1b[<0;20;3m", "the last move stays in the same edge cell, so only the release is reported");
        let pointer = engine.pointer.unwrap();
        assert_eq!(cell_of(&mut engine, pointer), (19, 2));
    }

    #[test]
    fn the_pointer_moves_onto_the_grid_when_the_grid_shrinks_under_it() {
        let mut engine = engine();
        engine.resize(&json!({ "cols": 40, "rows": 10 })).unwrap();
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"click","x":39,"y":9,"unit":"cell"}"#);
        engine.tick(Instant::now() + Duration::from_millis(600));
        engine.resize(&json!({ "cols": 10, "rows": 5 })).unwrap();
        let drawn = pointer_box(&mut engine);
        assert_eq!(cell_of(&mut engine, drawn), (9, 4), "pointer drawn at {drawn:?}");
        engine.set_font_size(&json!({ "points": 40 })).unwrap();
        let (cols, rows) = (engine.config.cols as u32, engine.config.rows as u32);
        let drawn = pointer_box(&mut engine);
        assert_eq!(cell_of(&mut engine, drawn), (cols - 1, rows - 1), "pointer drawn at {drawn:?}");
    }

    #[test]
    fn a_drag_cut_short_after_the_grid_shrinks_releases_on_the_new_edge() {
        let mut engine = engine();
        engine.resize(&json!({ "cols": 40, "rows": 10 })).unwrap();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"drag","from":{"x":30,"y":0,"unit":"cell"},"to":{"x":39,"y":0,"unit":"cell"},"steps":100,"duration":10000}"#);
        engine.tick(engine.inputs.front().unwrap().at + Duration::from_millis(50));
        engine.resize(&json!({ "cols": 10, "rows": 5 })).unwrap();
        sent.take();
        engine.handle(Event::Disconnected(7));
        assert_eq!(sent.take(), "\x1b[<0;10;1m");
        let pointer = engine.pointer.unwrap();
        assert_eq!(cell_of(&mut engine, pointer), (9, 0));
    }

    #[test]
    fn every_mouse_event_of_a_multi_click_is_its_own_write_with_the_click_gap_between_clicks() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"click","x":2,"y":1,"unit":"cell","count":3}"#);
        let start = Instant::now();
        assert_eq!(sent.take(), "\x1b[<0;3;2M", "the first press goes out on its own");
        let at: Vec<Instant> = engine.inputs.iter().map(|q| q.at).collect();
        let first = at[0] - KEY_GAP;
        assert!(first <= start);
        assert_eq!(ms(at.iter().map(|t| *t - first)), [5.0, 55.0, 60.0, 110.0, 115.0]);
        for (index, at) in at.into_iter().enumerate() {
            assert!(id_replies(&replies).is_empty(), "the reply waits for the last release");
            engine.tick(at);
            assert_eq!(sent.take(), if index % 2 == 0 { "\x1b[<0;3;2m" } else { "\x1b[<0;3;2M" }, "write {index}");
        }
        let reply = id_replies(&replies);
        assert_eq!((reply[0]["ok"].as_bool(), reply[0]["sent"].as_bool(), reply[0]["col"].as_u64(), reply[0]["row"].as_u64()), (Some(true), Some(true), Some(2), Some(1)));
        assert!(engine.held.is_none());
        engine.request(7, r#"{"id":2,"op":"press","keys":["x"]}"#);
        assert_eq!(engine.inputs.front().unwrap().at - engine.quiet_until, Duration::ZERO, "the next input follows the last release after a key gap");
    }

    #[test]
    fn a_double_click_and_a_single_click_send_press_and_release_a_key_gap_apart() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"dblclick","x":0,"y":0,"unit":"cell","button":"right","mods":["ctrl"]}"#);
        let first = engine.inputs.front().unwrap().at - KEY_GAP;
        assert_eq!(ms(engine.inputs.iter().map(|q| q.at - first)), [5.0, 55.0, 60.0]);
        engine.tick(first + Duration::from_millis(60));
        assert_eq!(sent.take(), "\x1b[<18;1;1M\x1b[<18;1;1m", "an engine busy past the second press still writes the clicks apart");
        assert_eq!(ms(engine.inputs.iter().map(|q| q.at - first)), [110.0, 115.0]);
        engine.tick(first + Duration::from_millis(110));
        assert_eq!(sent.take(), "\x1b[<18;1;1M");
        engine.tick(first + Duration::from_millis(115));
        assert_eq!(sent.take(), "\x1b[<18;1;1m");
        engine.request(7, r#"{"id":2,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell"}"#);
        assert_eq!(engine.inputs.len(), 2);
        let release = engine.inputs.back().unwrap().at;
        assert_eq!(release - engine.inputs.front().unwrap().at, KEY_GAP);
    }

    #[test]
    fn every_click_of_a_sequence_draws_its_own_ripple() {
        let mut engine = engine();
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"click","x":2,"y":1,"unit":"cell","count":2}"#);
        let first = engine.ripple.unwrap().2;
        engine.ripple = None;
        let second = engine.inputs[1].at;
        engine.tick(engine.inputs[0].at);
        assert!(engine.ripple.is_none(), "a release draws no ripple");
        engine.tick(second);
        assert!(engine.ripple.unwrap().2 > first);
    }

    // Input goes out only when a test ticks to it, however long the test itself takes.
    fn hold_inputs(engine: &mut Engine) {
        engine.input_ready = Instant::now() + Duration::from_secs(60);
    }

    fn tick_next(engine: &mut Engine) {
        engine.tick(engine.inputs.front().unwrap().at);
    }

    #[test]
    fn a_client_that_leaves_mid_click_gets_its_button_released_and_its_other_clicks_dropped() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        let other = Replies::default();
        engine.handle(Event::Connected(8, Box::new(other.clone())));
        hold_inputs(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"click","x":4,"y":0,"unit":"cell","count":2,"mods":["shift"]}"#);
        engine.request(8, r#"{"id":1,"op":"press","keys":["x"]}"#);
        tick_next(&mut engine);
        assert_eq!(sent.take(), "\x1b[<4;5;1M");
        assert!(engine.clicking.is_some());
        engine.handle(Event::Disconnected(7));
        assert_eq!(sent.take(), "\x1b[<4;5;1m", "released with the click's modifiers");
        assert!(engine.clicking.is_none());
        assert_eq!(engine.inputs.len(), 1);
        engine.tick(engine.inputs.front().unwrap().at);
        assert_eq!(sent.take(), "x");
        assert_eq!(id_replies(&other)[0]["ok"].as_bool(), Some(true));

        engine.handle(Event::Connected(7, Box::new(Replies::default())));
        engine.request(7, r#"{"id":2,"op":"mouse","action":"click","x":4,"y":0,"unit":"cell","count":2}"#);
        let mut first_click = sent.take();
        while !first_click.ends_with('m') {
            let at = engine.inputs.front().unwrap().at;
            engine.tick(at);
            first_click += &sent.take();
        }
        assert_eq!(first_click, "\x1b[<0;5;1M\x1b[<0;5;1m");
        engine.handle(Event::Disconnected(7));
        assert_eq!(sent.take(), "", "between clicks nothing is held, so nothing is released");
        assert!(engine.inputs.is_empty());
    }

    #[test]
    fn every_wheel_notch_is_its_own_write() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        let replies = Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"wheel","x":0,"y":0,"unit":"cell","deltaY":-3}"#);
        assert_eq!(sent.take(), "\x1b[<64;1;1M");
        let first = engine.inputs.front().unwrap().at - KEY_GAP;
        assert_eq!(ms(engine.inputs.iter().map(|q| q.at - first)), [5.0, 10.0]);
        engine.tick(first + KEY_GAP);
        assert_eq!(sent.take(), "\x1b[<64;1;1M");
        engine.tick(first + KEY_GAP * 2);
        assert_eq!(sent.take(), "\x1b[<64;1;1M");
        assert_eq!(id_replies(&replies)[0]["sent"].as_bool(), Some(true));
        engine.request(7, r#"{"id":2,"op":"mouse","action":"wheel","x":0,"y":0,"unit":"cell","deltaY":0}"#);
        engine.tick(Instant::now() + Duration::from_millis(50));
        assert_eq!(id_replies(&replies)[0]["sent"].as_bool(), Some(false));
    }

    #[test]
    fn a_click_with_another_button_leaves_a_held_button_held() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"down","x":0,"y":0,"unit":"cell"}"#);
        engine.request(7, r#"{"id":2,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell","button":"right"}"#);
        engine.request(7, r#"{"id":3,"op":"mouse","action":"move","x":1,"y":0,"unit":"cell"}"#);
        while let Some(at) = engine.inputs.front().map(|q| q.at) {
            engine.tick(at);
        }
        assert_eq!(sent.take(), "\x1b[<0;1;1M\x1b[<2;1;1M\x1b[<2;1;1m\x1b[<32;2;1M", "the move still reports the left button held");
        assert!(engine.held.is_some() && engine.clicking.is_none());
    }

    #[test]
    fn a_mouse_event_written_a_little_late_still_waits_its_full_gap() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell","count":2}"#);
        let first = engine.inputs.front().unwrap().at - KEY_GAP;
        engine.tick(first + Duration::from_millis(45));
        assert_eq!(sent.take(), "\x1b[<0;1;1M\x1b[<0;1;1m");
        assert_eq!(ms(engine.inputs.iter().map(|q| q.at - first)), [95.0, 100.0]);
        engine.tick(first + Duration::from_millis(95));
        engine.tick(first + Duration::from_millis(100));
        assert_eq!(sent.take(), "\x1b[<0;1;1M\x1b[<0;1;1m");
        engine.request(7, r#"{"id":2,"op":"mouse","action":"wheel","x":0,"y":0,"unit":"cell","deltaY":3}"#);
        let last = engine.inputs.back().unwrap().at;
        engine.tick(last + Duration::from_millis(20));
        assert_eq!(sent.take(), "\x1b[<65;1;1M", "one notch per write even when they are all overdue");
        engine.tick(engine.inputs.front().unwrap().at);
        engine.tick(engine.inputs.front().unwrap().at);
        assert_eq!(sent.take(), "\x1b[<65;1;1M\x1b[<65;1;1M");
        assert!(engine.inputs.is_empty());
    }

    #[test]
    fn a_double_click_cut_short_between_clicks_leaves_a_held_button_held() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"down","x":0,"y":0,"unit":"cell"}"#);
        engine.handle(Event::Connected(8, Box::new(Replies::default())));
        engine.request(8, r#"{"id":1,"op":"mouse","action":"click","x":4,"y":4,"unit":"cell","button":"right","count":2}"#);
        let mut first_click = sent.take();
        while !first_click.ends_with('m') {
            let at = engine.inputs.front().unwrap().at;
            engine.tick(at);
            first_click += &sent.take();
        }
        engine.handle(Event::Disconnected(8));
        assert_eq!(sent.take(), "");
        assert!(engine.held.is_some() && engine.inputs.is_empty());
    }

    #[test]
    fn a_click_with_the_held_button_releases_it() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"down","x":0,"y":0,"unit":"cell"}"#);
        engine.request(7, r#"{"id":2,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell"}"#);
        engine.request(7, r#"{"id":3,"op":"mouse","action":"move","x":1,"y":0,"unit":"cell"}"#);
        while let Some(at) = engine.inputs.front().map(|q| q.at) {
            engine.tick(at);
        }
        assert_eq!(sent.take(), "\x1b[<0;1;1M\x1b[<0;1;1M\x1b[<0;1;1m", "a move with no button held is not reported under mode 1002");
        assert!(engine.held.is_none());
    }

    #[test]
    fn a_click_with_the_held_button_cut_short_after_its_press_leaves_nothing_held() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1002h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"down","x":0,"y":0,"unit":"cell"}"#);
        engine.handle(Event::Connected(8, Box::new(Replies::default())));
        engine.request(8, r#"{"id":1,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell","count":2}"#);
        while engine.clicking.is_none() {
            let at = engine.inputs.front().unwrap().at;
            engine.tick(at);
        }
        sent.take();
        engine.handle(Event::Disconnected(8));
        assert_eq!(sent.take(), "\x1b[<0;1;1m");
        assert!(engine.held.is_none() && engine.clicking.is_none());
    }

    #[test]
    fn a_late_write_keeps_the_gap_before_the_next_requests_click() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        hold_inputs(&mut engine);
        engine.request(7, r#"{"id":1,"op":"press","keys":["a","b"]}"#);
        engine.request(7, r#"{"id":2,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell"}"#);
        tick_next(&mut engine);
        assert_eq!(sent.take(), "a");
        let now = engine.inputs.back().unwrap().at + Duration::from_millis(30);
        engine.tick(now);
        assert_eq!(sent.take(), "b", "the click's press waits a key gap after the late b");
        assert_eq!(engine.inputs.front().unwrap().at, now + KEY_GAP);
    }

    #[test]
    fn after_a_late_last_write_the_next_request_still_waits_a_key_gap() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        hold_inputs(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell"}"#);
        tick_next(&mut engine);
        let late = engine.inputs.front().unwrap().at + Duration::from_millis(20);
        engine.tick(late);
        sent.take();
        engine.request(7, r#"{"id":2,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell"}"#);
        assert_eq!(sent.take(), "", "the next press is not written right behind the late release");
        assert_eq!(engine.inputs.front().unwrap().at, late + KEY_GAP);
    }

    #[test]
    fn a_key_behind_a_late_click_waits_a_key_gap() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        Replies::connect(&mut engine);
        hold_inputs(&mut engine);
        engine.request(7, r#"{"id":1,"op":"mouse","action":"click","x":0,"y":0,"unit":"cell"}"#);
        engine.request(7, r#"{"id":2,"op":"press","keys":["x"]}"#);
        tick_next(&mut engine);
        sent.take();
        let late = engine.inputs.back().unwrap().at + Duration::from_millis(20);
        engine.tick(late);
        assert_eq!(sent.take(), "\x1b[<0;1;1m");
        assert_eq!(engine.inputs.front().unwrap().at, late + KEY_GAP);
    }

    fn compose(engine: &mut Engine, text: &str) {
        act(engine, json!({ "id": 1, "op": "compose", "text": text }));
    }

    fn act(engine: &mut Engine, request: Value) {
        engine.request(7, &request.to_string());
        while let Some(at) = engine.inputs.front().map(|q| q.at) {
            engine.tick(at);
        }
    }

    #[test]
    fn keys_pressed_while_composing_send_nothing_paste_passes_through_and_type_commits() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        compose(&mut engine, "にほんご");
        act(&mut engine, json!({ "id": 2, "op": "press", "keys": ["Enter", "a", "shift+B", "ctrl+c", "alt+x", "Backspace", "Up"] }));
        assert_eq!(sent.take(), "", "Ghostty's encoder sends nothing for keys an input method holds");
        act(&mut engine, json!({ "id": 3, "op": "paste", "text": "p" }));
        assert_eq!(sent.take(), "p");
        assert!(engine.composition.is_some(), "a paste leaves the composition up");
        act(&mut engine, json!({ "id": 4, "op": "type", "text": "日本語" }));
        assert_eq!(sent.take(), "日本語");
        assert!(engine.composition.is_none(), "typing commits");
        act(&mut engine, json!({ "id": 5, "op": "press", "keys": ["Enter"] }));
        assert_eq!(sent.take(), "\r");
        compose(&mut engine, "か");
        compose(&mut engine, "");
        act(&mut engine, json!({ "id": 6, "op": "press", "keys": ["Enter"] }));
        assert_eq!(sent.take(), "\r", "an empty composition ends it and sends nothing");
    }

    #[test]
    fn a_held_key_sends_its_press_and_its_release_apart_each_with_the_modes_of_that_moment() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        output(&mut engine, "\x1b[>27u");
        act(&mut engine, json!({ "id": 1, "op": "keyDown", "key": "ctrl+c" }));
        assert_eq!(sent.take(), "\x1b[57442;5u\x1b[99;5u");
        act(&mut engine, json!({ "id": 2, "op": "keyUp", "key": "ctrl+c" }));
        assert_eq!(sent.take(), "\x1b[99;5:3u\x1b[57442;1:3u");
        act(&mut engine, json!({ "id": 3, "op": "keyDown", "key": "ctrl+c" }));
        sent.take();
        act(&mut engine, json!({ "id": 4, "op": "keyUp", "key": "ctrl" }));
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "c" }));
        assert_eq!(sent.take(), "\x1b[57442;1:3u\x1b[99;1:3u", "released the other way round, c no longer carries ctrl");
        act(&mut engine, json!({ "id": 6, "op": "keyDown", "key": "ctrl+c" }));
        sent.take();
        output(&mut engine, "\x1b[<u");
        act(&mut engine, json!({ "id": 7, "op": "keyUp", "key": "ctrl+c" }));
        assert_eq!(sent.take(), "", "the program turned event reporting off before the release");
        act(&mut engine, json!({ "id": 8, "op": "keyDown", "key": "ctrl+c" }));
        assert_eq!(sent.take(), "\x03");
        act(&mut engine, json!({ "id": 9, "op": "keyUp", "key": "ctrl+c" }));
        assert_eq!(sent.take(), "");
    }

    #[test]
    fn held_modifiers_apply_to_presses_and_the_mouse_but_not_to_typed_text() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?1000h\x1b[?1006h");
        let sent = Sent::to_program(&engine);
        act(&mut engine, json!({ "id": 1, "op": "keyDown", "key": "shift" }));
        act(&mut engine, json!({ "id": 2, "op": "press", "keys": ["a", "1", "/", "Tab"] }));
        assert_eq!(sent.take(), "A!?\x1b[Z");
        act(&mut engine, json!({ "id": 3, "op": "type", "text": "a" }));
        assert_eq!(sent.take(), "a");
        act(&mut engine, json!({ "id": 4, "op": "mouse", "action": "down", "x": 0, "y": 0, "unit": "cell" }));
        assert_eq!(sent.take(), "\x1b[<4;1;1M");
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "shift" }));
        act(&mut engine, json!({ "id": 6, "op": "press", "keys": ["a"] }));
        assert_eq!(sent.take(), "a");
    }

    #[test]
    fn chords_share_held_modifiers_and_holding_or_releasing_twice_fails() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        let replies = Replies::connect(&mut engine);
        output(&mut engine, "\x1b[>27u");
        act(&mut engine, json!({ "id": 1, "op": "keyDown", "key": "ctrl" }));
        act(&mut engine, json!({ "id": 2, "op": "keyDown", "key": "ctrl+shift+a" }));
        assert_eq!(sent.take(), "\x1b[57442;5u\x1b[57441;6u\x1b[97;6u");
        replies.take();
        act(&mut engine, json!({ "id": 3, "op": "keyDown", "key": "a" }));
        assert!(replies.take()[0].to_string().contains("already held down"));
        act(&mut engine, json!({ "id": 4, "op": "keyUp", "key": "alt+a" }));
        assert!(replies.take()[0].to_string().contains("not held down"));
        assert_eq!(sent.take(), "", "a refused release releases nothing");
        act(&mut engine, json!({ "id": 5, "op": "press", "keys": ["a"] }));
        assert!(replies.take()[0].to_string().contains("already held down"));
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "ctrl+A" }));
        assert_eq!(sent.take(), "\x1b[97;6:3u\x1b[57441;5:3u", "ctrl was held on its own, so it stays down");
        act(&mut engine, json!({ "id": 5, "op": "keyDown", "key": "ctrl+b" }));
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "ctrl" }));
        assert_eq!(sent.take(), "\x1b[98;5u\x1b[57442;1:3u");
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "b" }));
        assert_eq!(sent.take(), "\x1b[98;1:3u");
        for key in ["ctrl+a", "ctrl+b"] {
            act(&mut engine, json!({ "id": 5, "op": "keyDown", "key": key }));
        }
        sent.take();
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "ctrl+b" }));
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "ctrl+a" }));
        assert_eq!(sent.take(), "\x1b[98;5:3u\x1b[97;5:3u\x1b[57442;1:3u", "ctrl comes up with the last chord that needs it");
        for (op, key) in [("keyDown", "ctrl+a"), ("keyUp", "ctrl"), ("keyDown", "ctrl+b"), ("keyUp", "ctrl+b")] {
            act(&mut engine, json!({ "id": 5, "op": op, "key": key }));
        }
        assert!(sent.take().ends_with("\x1b[98;5:3u\x1b[57442;1:3u"), "a no longer needs the ctrl released before");
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "a" }));
        assert_eq!(sent.take(), "\x1b[97;1:3u");
        act(&mut engine, json!({ "id": 5, "op": "keyDown", "key": "ctrl+shift" }));
        sent.take();
        act(&mut engine, json!({ "id": 5, "op": "keyUp", "key": "shift+ctrl" }));
        assert_eq!(sent.take(), "\x1b[57442;2:3u\x1b[57441;1:3u", "a chord of only modifiers releases them all, in either spelling");
        act(&mut engine, json!({ "id": 6, "op": "keyDown", "key": "é" }));
        act(&mut engine, json!({ "id": 7, "op": "keyUp", "key": "é" }));
        assert_eq!(sent.take(), "\x1b[233;;233u\x1b[233;1:3u");
    }

    fn delay_output(engine: &mut Engine, ms: u64) {
        engine.request(7, &json!({ "id": 1, "op": "outputDelay", "ms": ms }).to_string());
    }

    #[test]
    fn delayed_output_is_applied_later_in_order_with_its_replies_while_input_uses_the_modes_applied_so_far() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        output(&mut engine, "\x1b[>27u");
        delay_output(&mut engine, 60_000);
        output(&mut engine, "\x1b[<uone");
        output(&mut engine, " two\x1b[5n");
        assert_eq!(engine.screen_json(&json!({}))["text"], "");
        let next = engine.tick(Instant::now()).unwrap();
        assert!(next > Instant::now() + Duration::from_secs(50), "the engine sleeps until the output is due");
        act(&mut engine, json!({ "id": 2, "op": "press", "keys": ["a"] }));
        assert_eq!(sent.take(), "\x1b[97;;97u\x1b[97;1:3u", "the program turned key events off, but the terminal hasn't got to it");
        engine.tick(Instant::now() + Duration::from_secs(60));
        assert_eq!(engine.screen_json(&json!({}))["text"], "one two");
        assert_eq!(sent.take(), "\x1b[0n");
        act(&mut engine, json!({ "id": 3, "op": "press", "keys": ["a"] }));
        assert_eq!(sent.take(), "a");
    }

    #[test]
    fn a_new_output_delay_applies_to_output_already_held_and_zero_catches_up() {
        let mut engine = engine();
        delay_output(&mut engine, 60_000);
        output(&mut engine, "one");
        delay_output(&mut engine, 30_000);
        output(&mut engine, " two");
        engine.tick(Instant::now() + Duration::from_secs(30));
        assert_eq!(engine.screen_json(&json!({}))["text"], "one two");
        engine.handle(Event::Output(Instant::now() - Duration::from_secs(40), b"!".to_vec()));
        engine.tick(Instant::now());
        assert_eq!(engine.screen_json(&json!({}))["text"], "one two!", "the delay counts from when the output was read, not from when a busy engine got to it");
        output(&mut engine, " three");
        delay_output(&mut engine, 0);
        output(&mut engine, " four");
        assert_eq!(engine.screen_json(&json!({}))["text"], "one two! three four");
        let replies = Replies::connect(&mut engine);
        for bad in [json!(-1), json!(600_001), json!("5"), Value::Null] {
            engine.request(7, &json!({ "id": 2, "op": "outputDelay", "ms": bad }).to_string());
            assert!(replies.take()[0]["error"].as_str().unwrap().contains("output delay must be from 0 to 600000"));
        }
    }

    #[test]
    fn output_held_back_is_applied_when_the_program_exits_and_quiet_waits_wait_for_it() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        delay_output(&mut engine, 60_000);
        let sent = Sent::to_program(&engine);
        output(&mut engine, "last\x1b[c");
        replies.take();
        engine.request(7, r#"{"id":2,"op":"wait","idle":1,"timeout":60000}"#);
        engine.request(7, r#"{"id":3,"op":"wait","stable":1,"timeout":60000}"#);
        engine.tick(Instant::now() + Duration::from_secs(1));
        assert!(replies.take().is_empty());
        engine.handle(Event::Exited(Some(0), None));
        assert_eq!(engine.screen_json(&json!({}))["text"], "last");
        assert_eq!(sent.take(), "", "nobody is left to read the reply to its query");
        output(&mut engine, " words");
        engine.handle(Event::OutputEnd);
        assert_eq!(engine.screen_json(&json!({}))["text"], "last words");
        engine.tick(Instant::now() + Duration::from_secs(1));
        assert_eq!(replies.take().iter().filter(|r| r["ok"] == json!(true)).count(), 2);
    }

    #[test]
    fn a_program_that_prints_more_often_than_the_delay_still_goes_quiet() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        delay_output(&mut engine, 60_000);
        output(&mut engine, "before");
        replies.take();
        engine.request(7, r#"{"id":2,"op":"wait","idle":1000,"timeout":600000}"#);
        output(&mut engine, " soon");
        engine.handle(Event::Output(Instant::now() + Duration::from_secs(3), b" after".to_vec()));
        let later = Instant::now() + Duration::from_secs(5);
        engine.tick(later);
        assert!(replies.take().is_empty(), "output from before the wait is still held back");
        engine.apply_oldest();
        engine.tick(Instant::now() + Duration::from_secs(5));
        assert!(replies.take().is_empty(), "so is output from its first second");
        engine.apply_oldest();
        assert!(!engine.delayed.is_empty());
        engine.tick(Instant::now() + Duration::from_secs(5));
        assert_eq!(replies.take()[0]["ok"], json!(true), "later output is not waited for");
    }

    #[test]
    fn output_held_back_is_applied_on_close_and_early_past_the_limit() {
        let mut engine = engine();
        delay_output(&mut engine, 60_000);
        output(&mut engine, "first");
        engine.handle(Event::Output(Instant::now(), vec![0; MAX_DELAYED_BYTES]));
        assert_eq!(engine.screen_json(&json!({}))["text"], "first", "the oldest output makes room");
        output(&mut engine, " last");
        engine.shutdown(true);
        assert_eq!(engine.screen_json(&json!({}))["text"], "first last");
    }

    #[test]
    fn a_watch_hands_over_every_screen_until_it_ends_or_runs_out() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        let next = r#"{"id":1,"op":"wait","watch":4,"shown":"/x/","timeout":60000}"#;
        engine.request(7, next);
        assert_eq!(replies.take()[0]["texts"], json!([""]));
        output(&mut engine, &format!("{BSU}\x1b[Hone{ESU}{BSU}\x1b[Htwo{ESU}{BSU}\x1b[Hred{ESU}"));
        engine.request(7, next);
        assert_eq!(replies.take()[0]["texts"], json!(["one", "two", "red"]), "screens shown while the client was busy are kept");
        engine.request(7, next);
        engine.tick(Instant::now());
        assert!(replies.take().is_empty(), "an unchanged screen is not sent again");
        output(&mut engine, "\x1b[Hsix");
        engine.tick(Instant::now());
        assert_eq!(replies.take()[0]["texts"], json!(["six"]));
        engine.request(7, r#"{"id":2,"op":"wait","watch":4,"shown":"/x/","end":true}"#);
        assert_eq!(replies.take()[0]["ok"], json!(true));
        assert!(engine.watches.is_empty());
        engine.request(7, r#"{"id":2,"op":"wait","regex":"x"}"#);
        assert!(replies.take()[0]["error"].is_string(), "a condition from another version doesn't pass");
        let late = r#"{"id":3,"op":"wait","watch":5,"shown":"/x/","timeout":0}"#;
        engine.request(7, late);
        assert_eq!(replies.take()[0]["texts"], json!(["six"]), "what is there already counts, even without time to wait");
        output(&mut engine, "\x1b[Hten");
        engine.request(7, late);
        assert!(replies.take()[0]["error"].as_str().unwrap().contains("waiting for /x/"), "a screen that keeps changing doesn't keep the watch alive");
        assert!(engine.watches.is_empty());
    }

    #[test]
    fn a_watch_on_the_history_keeps_text_that_was_cleared_before_the_client_asked() {
        let mut engine = engine();
        let replies = Replies::connect(&mut engine);
        let next = r#"{"id":1,"op":"wait","watch":1,"shown":"/x/","scrollback":true,"timeout":60000}"#;
        engine.request(7, next);
        replies.take();
        for text in ["one", " two", "\x1b[2J\x1b[3J\x1b[Hthree"] {
            output(&mut engine, text);
            engine.tick(Instant::now());
        }
        engine.request(7, next);
        let texts = replies.take()[0]["texts"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().trim().to_string()).collect::<Vec<_>>();
        assert!(texts.contains(&"one two".into()) && !texts.contains(&"one".into()), "{texts:?}");
        assert!(texts.last().unwrap().ends_with("three"), "{texts:?}");
    }

    #[test]
    fn a_watch_that_falls_far_behind_keeps_the_newest_texts() {
        let mut engine = engine();
        output(&mut engine, "last");
        let text = "x".repeat(WATCHED_BYTES / 2 - 1);
        let now = Instant::now();
        engine.watches.push(Watch { client: 7, id: 1, scrollback: false, started: now, deadline: now + Duration::from_secs(60), unseen: ["first".to_string(), text.clone(), text.clone()].into(), last: None, over: false });
        engine.fill_watches(now, Checking::All);
        assert_eq!(engine.watches[0].unseen.iter().map(String::len).collect::<Vec<_>>(), [text.len(), 4]);
    }

    #[test]
    fn rows_end_at_the_last_cell_written_and_map_text_to_columns() {
        let mut engine = engine();
        output(&mut engine, "Name: \r\n\r\n\u{1f680} Caf\u{e9}");
        let rows = engine.find(&json!({ "rows": true })).unwrap()["rows"].clone();
        assert_eq!(rows[0], json!({ "row": 0, "text": "Name: " }));
        assert_eq!(rows[1], json!({ "row": 2, "text": "\u{1f680} Caf\u{e9}", "cells": [[2, 0, 2], [1, 2, 1], [1, 3, 1], [1, 4, 1], [1, 5, 1], [1, 6, 1]] }));
    }

    #[test]
    fn while_composing_only_a_plain_modifier_is_encoded_and_only_in_kitty_report_all_mode() {
        let mut engine = engine();
        let shift = input::Key { key: ffi::GhosttyKey_GHOSTTY_KEY_SHIFT_LEFT, mods: ffi::GHOSTTY_MODS_SHIFT as u16, text: None, unshifted: 0 };
        let letter = input::parse_key("a").unwrap();
        let encode = |engine: &mut Engine, key: &input::Key, composing| input::encode(&engine.terminal, &mut engine.keys, key, composing).unwrap();
        assert_eq!(encode(&mut engine, &shift, true), b"");
        output(&mut engine, "\x1b[>9u");
        assert_eq!(encode(&mut engine, &shift, true), b"\x1b[57441;2u");
        assert_eq!(encode(&mut engine, &letter, true), b"");
        assert_eq!(encode(&mut engine, &letter, false), b"\x1b[97u");
    }

    #[test]
    fn the_composition_sits_at_the_cursor_even_hidden_shifts_left_at_the_edge_and_is_never_screen_text() {
        let mut engine = engine();
        output(&mut engine, "> ");
        let version = engine.state_version();
        compose(&mut engine, "にほんご");
        assert_ne!(engine.state_version(), version, "held reads see a composition change");
        let screen = engine.screen_json(&json!({}));
        assert_eq!(screen["composition"], json!({ "text": "にほんご", "col": 2, "row": 0, "width": 8 }));
        assert_eq!(screen["text"], ">");
        assert_eq!(engine.find(&json!({ "text": "に" })).unwrap()["matches"], json!([]));
        output(&mut engine, "\x1b[?25l\x1b[3;5H");
        assert_eq!(engine.screen_json(&json!({}))["composition"], json!({ "text": "にほんご", "col": 4, "row": 2, "width": 8 }));
        output(&mut engine, "\x1b[1;19H");
        assert_eq!(engine.screen_json(&json!({}))["composition"], json!({ "text": "んご", "col": 16, "row": 0, "width": 4 }), "like Ghostty, what doesn't fit after the cursor drops its start");
        compose(&mut engine, "abcdefghijklmnopqrstuvwxyz");
        assert_eq!(engine.screen_json(&json!({}))["composition"], json!({ "text": "xyz", "col": 17, "row": 0, "width": 3 }));
        output(&mut engine, "\x1b[1;1H");
        assert_eq!(engine.screen_json(&json!({}))["composition"], json!({ "text": "fghijklmnopqrstuvwxy", "col": 0, "row": 0, "width": 20 }), "Ghostty's range() keeps one codepoint too many for a row and the last falls off the grid");
        compose(&mut engine, "");
        assert_eq!(engine.screen_json(&json!({}))["composition"], Value::Null);
    }

    fn changed_cells(engine: &mut Engine, a: &Frame, b: &Frame) -> Vec<(u32, u32)> {
        let m = engine.painter.metrics();
        let pad = engine.painter.padding;
        let mut cells: Vec<(u32, u32)> = Vec::new();
        for y in 0..a.height {
            for x in 0..a.width {
                let i = ((y * a.width + x) * 4) as usize;
                if a.pixels[i..i + 3] != b.pixels[i..i + 3] {
                    let cell = ((x.saturating_sub(pad)) / m.width, (y.saturating_sub(pad)) / m.height);
                    if !cells.contains(&cell) {
                        cells.push(cell);
                    }
                }
            }
        }
        cells.sort();
        cells
    }

    fn pixel(engine: &mut Engine, frame: &Frame, col: u32, row: u32, dx: u32, dy: u32) -> [u8; 3] {
        let m = engine.painter.metrics();
        let pad = engine.painter.padding;
        let (x, y) = (pad + col * m.width + dx, pad + row * m.height + dy);
        let i = ((y * frame.width + x) * 4) as usize;
        [frame.pixels[i], frame.pixels[i + 1], frame.pixels[i + 2]]
    }

    #[test]
    fn the_composition_is_drawn_underlined_at_the_cursor_in_place_of_the_cells_and_the_cursor() {
        let mut engine = engine();
        output(&mut engine, "\x1b[41mXYZ\x1b[0m\x1b[1;2H");
        let before = engine.render(false, true);
        compose(&mut engine, "日");
        let after = engine.render(false, true);
        assert_eq!(changed_cells(&mut engine, &before, &after), [(1, 0), (2, 0)], "only the two cells it covers change");
        let background = engine.theme.background;
        let foreground = engine.theme.foreground;
        assert_eq!(pixel(&mut engine, &after, 1, 0, 0, 0), [background.r, background.g, background.b], "the red cell beneath is left out");
        let red = pixel(&mut engine, &after, 0, 0, 0, 0);
        assert_ne!(red, [background.r, background.g, background.b], "the cell before it keeps its background");
        let m = engine.painter.metrics();
        let thickness = ((m.height as f32) / 16.0).round().max(1.0) as u32;
        let underline = m.baseline as u32 + thickness;
        for col in [1, 2] {
            assert_eq!(pixel(&mut engine, &after, col, 0, m.width / 2, underline), [foreground.r, foreground.g, foreground.b], "cell {col} is underlined");
        }
        engine.config.overlay = false;
        assert_eq!(engine.render(true, true).pixels, after.pixels, "it is terminal output, not part of the overlay");
        assert_eq!(engine.render(false, false).pixels, after.pixels, "the cursor is not drawn while composing");
    }

    #[test]
    fn the_composition_is_drawn_at_a_hidden_cursor_and_shifted_left_at_the_right_edge() {
        let mut engine = engine();
        output(&mut engine, "\x1b[?25l\x1b[2;5H");
        let before = engine.render(false, true);
        compose(&mut engine, "ab");
        let after = engine.render(false, true);
        assert_eq!(changed_cells(&mut engine, &before, &after), [(4, 1), (5, 1)]);
        compose(&mut engine, "");
        output(&mut engine, "\x1b[?25h\x1b[1;20H");
        let before = engine.render(false, false);
        compose(&mut engine, "日本");
        let after = engine.render(false, false);
        assert_eq!(changed_cells(&mut engine, &before, &after), [(18, 0), (19, 0)], "only 本 fits after the cursor, shifted one cell left");
    }

    #[test]
    fn a_composition_set_inside_a_synchronized_update_shows_with_the_frame_that_ends_it() {
        let mut engine = engine();
        output(&mut engine, "> ");
        output(&mut engine, &format!("{BSU}\x1b[2J\x1b[Hhalf"));
        let version = engine.state_version();
        compose(&mut engine, "か");
        assert_eq!(engine.screen_json(&json!({}))["composition"], Value::Null, "Ghostty renders nothing while an update is open");
        assert_eq!(engine.screen_json(&json!({}))["text"], ">");
        assert_eq!(engine.state_version(), version);
        output(&mut engine, &format!("done{ESU}"));
        let screen = engine.screen_json(&json!({}));
        assert_eq!(screen["text"], "halfdone");
        assert_eq!(screen["composition"], json!({ "text": "か", "col": 8, "row": 0, "width": 2 }));
    }

    #[test]
    fn a_commit_goes_out_as_plain_text_even_in_kitty_report_all_mode_and_even_typed_with_a_delay() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        output(&mut engine, "\x1b[>9u");
        compose(&mut engine, "にほんご");
        act(&mut engine, json!({ "id": 2, "op": "type", "text": "日本語", "delay": 10 }));
        assert_eq!(sent.take(), "日本語", "like Ghostty's committedTextAction: text with no key");
        compose(&mut engine, "か");
        act(&mut engine, json!({ "id": 4, "op": "type", "text": "日\n" }));
        assert_eq!(sent.take(), "日\x1b[13u", "a newline in a commit still presses Enter");
        act(&mut engine, json!({ "id": 3, "op": "type", "text": "a" }));
        assert_eq!(sent.take(), "\x1b[97u", "typing after the commit is keys again");
        output(&mut engine, "\x1b[<u");
        compose(&mut engine, "か");
        act(&mut engine, json!({ "id": 5, "op": "type", "text": "日\n本" }));
        assert_eq!(sent.take(), "日\r本");
    }

    #[test]
    fn type_with_no_text_ends_a_composition_and_sends_nothing() {
        let mut engine = engine();
        let sent = Sent::to_program(&engine);
        compose(&mut engine, "か");
        act(&mut engine, json!({ "id": 2, "op": "type", "text": "" }));
        assert!(engine.composition.is_none());
        assert_eq!(sent.take(), "");
    }

    #[test]
    fn a_composition_follows_resizes_hides_while_scrolled_back_and_stays_after_the_program_exits() {
        let mut engine = engine();
        output(&mut engine, "1\r\n2\r\n3\r\n4\r\n5\r\n\x1b[3;19H");
        compose(&mut engine, "ab");
        assert_eq!(engine.screen_json(&json!({}))["composition"], json!({ "text": "ab", "col": 18, "row": 2, "width": 2 }));
        engine.resize(&json!({ "cols": 10, "rows": 3 })).unwrap();
        let composition = engine.screen_json(&json!({}))["composition"].clone();
        assert!(composition["col"].as_u64().unwrap() + composition["width"].as_u64().unwrap() <= 10, "{composition}");
        engine.request(7, r#"{"id":3,"op":"scroll","lines":-2}"#);
        assert_eq!(engine.screen_json(&json!({}))["composition"], Value::Null, "the cursor is out of view, so Ghostty draws no composition");
        engine.render(false, true);
        engine.request(7, r#"{"id":4,"op":"scroll","lines":2}"#);
        assert!(engine.screen_json(&json!({}))["composition"].is_object());
        (engine.exit, engine.output_done) = (Some((Some(0), None)), true);
        engine.request(7, r#"{"id":5,"op":"compose","text":"c"}"#);
        assert_eq!(engine.screen_json(&json!({}))["composition"]["text"], "c", "the terminal still draws it after the program exits");
    }

    #[test]
    fn images_above_text_cover_the_composition_and_images_below_text_do_not() {
        let mut engine = engine();
        let red = |z: i32| format!("\x1b_Ga=T,f=24,s=1,v=1,c=2,r=1,C=1,q=2,z={z};/wAA\x1b\\");
        compose(&mut engine, "ab");
        let m = engine.painter.metrics();
        let thickness = ((m.height as f32) / 16.0).round().max(1.0) as u32;
        let underline = m.baseline as u32 + thickness;
        let fg = engine.theme.foreground;
        output(&mut engine, &red(1));
        let frame = engine.render(false, false);
        assert_eq!(pixel(&mut engine, &frame, 0, 0, m.width / 2, underline), [255, 0, 0], "an image above text covers it");
        output(&mut engine, &format!("\x1b_Ga=d,q=2\x1b\\{}", red(-1)));
        let frame = engine.render(false, false);
        assert_eq!(pixel(&mut engine, &frame, 0, 0, m.width / 2, underline), [fg.r, fg.g, fg.b], "an image below text does not");
        assert_eq!(pixel(&mut engine, &frame, 0, 0, 1, 1), [255, 0, 0], "the image is drawn");
    }
}
