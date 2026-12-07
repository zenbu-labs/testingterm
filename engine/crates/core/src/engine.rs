use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ghostty_vt::{ffi, ActiveScreen, ColorScheme, KeyEncoder, KittyImageFormat, MouseEncoder, MouseEvent, Terminal};
use serde_json::{json, Value};

use crate::config::{Config, Rgb, Theme};
use crate::events::{ClientId, Event, Sender};
use crate::input;
use crate::output::{write_png, Recorder};
use crate::profile::Profile;
use crate::pty::Pty;
use crate::raster::{Frame, Image, Overlay, Painter};
use crate::resume::{Host as _, Resume};
use crate::screen::{Reader, Screen};

const DEFAULT_TIMEOUT: u64 = 5_000;
const CAPTION_MS: u64 = 1_200;
const RIPPLE_MS: u64 = 450;
const RESUME_OWNER_CHECK: Duration = Duration::from_millis(250);
const RESUME_OWNER_EXIT: Duration = Duration::from_secs(3);

enum Condition {
    Text(String),
    Gone(String),
    Regex(regex_lite::Regex),
    Idle(Duration),
    Stable(Duration),
    Exit,
    Title(String),
    Sent,
}

struct Wait {
    client: ClientId,
    id: Value,
    condition: Condition,
    deadline: Instant,
    started: Instant,
    scrollback: bool,
}

struct Queued {
    at: Instant,
    bytes: Vec<u8>,
    reply: Option<(ClientId, Value, Value)>,
}

const KEY_GAP: Duration = Duration::from_millis(5);
const ESCAPE_GAP: Duration = Duration::from_millis(60);

pub struct Engine {
    pub config: Config,
    theme: Theme,
    terminal: Terminal,
    reader: Reader,
    painter: Painter,
    pty: Pty,
    keys: KeyEncoder,
    mouse: MouseEncoder,
    clients: HashMap<ClientId, Box<dyn Write + Send>>,
    waits: Vec<Wait>,
    inputs: std::collections::VecDeque<Queued>,
    input_ready: Instant,
    exited_at: Option<Instant>,
    screen: Option<(u64, Screen)>,
    version: u64,
    hash: u64,
    last_output: Instant,
    last_change: Instant,
    graphics_hash: u64,
    output_done: bool,
    exit: Option<(Option<i32>, Option<String>)>,
    exit_announced: bool,
    recorder: Option<Recorder>,
    recorded: u64,
    profile: Option<Profile>,
    pointer: Option<(f32, f32)>,
    held: Option<ffi::GhosttyMouseButton>,
    ripple: Option<(f32, f32, Instant)>,
    caption: Option<(String, Instant)>,
    images: HashMap<(u32, u64), Arc<Vec<u8>>>,
    reports: Vec<Value>,
    filter: Option<crate::filter::Filter>,
    resume: Option<Resume>,
    resume_checked: Instant,
    pub quit: bool,
    pub shown: u64,
    started: Instant,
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
    graphics.hash(&mut hasher);
    hasher.finish()
}

fn set_color(terminal: &Terminal, option: ffi::GhosttyTerminalOption, color: Rgb) {
    let value = ffi::GhosttyColorRgb { r: color.r, g: color.g, b: color.b };
    unsafe {
        ffi::ghostty_terminal_set(terminal.raw(), option, (&value as *const ffi::GhosttyColorRgb).cast());
    }
}

fn pattern(source: String, flags: &str) -> Result<regex_lite::Regex, String> {
    let inline: String = flags.chars().filter(|c| matches!(c, 'i' | 'm' | 's')).collect();
    let source = if inline.is_empty() { source } else { format!("(?{inline}){source}") };
    regex_lite::Regex::new(&source).map_err(|e| format!("bad regex: {e}"))
}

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

impl Engine {
    pub fn new(config: Config, events: Sender) -> Result<Engine, String> {
        let debug = std::env::var_os("TESTINGTERM_DEBUG").is_some();
        let t0 = Instant::now();
        config.capabilities.validate()?;
        let mark = |label: &str| if debug { eprintln!("[engine] {label} {:.2}ms", t0.elapsed().as_secs_f64() * 1000.0) };
        let theme = config.theme.resolve()?;
        let mut painter = Painter::new(config.font_size, config.scale, config.padding);
        painter.blank_kitty_placeholders = config.capabilities.kitty_graphics();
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
        let pty = Pty::spawn(&config, cell, events, resume_token.as_deref())?;
        mark("pty");
        let mut terminal = Terminal::new(config.cols, config.rows, config.scrollback).map_err(|e| e.to_string())?;
        terminal.resize(config.cols, config.rows, cell.0, cell.1).map_err(|e| e.to_string())?;
        apply_theme(&mut terminal, &theme);
        if config.capabilities.clipboard_read() {
            terminal.enable_clipboard_reads().map_err(|e| e.to_string())?;
        }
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
        terminal
            .set_write_pty_callback(move |bytes| {
                if let Ok(mut w) = writer.lock() {
                    let _ = w.write_all(bytes);
                    let _ = w.flush();
                }
            })
            .map_err(|e| e.to_string())?;
        mark("terminal");
        let now = Instant::now();
        let profile = config.profile.as_deref().map(|path| Profile::start(path, pty.pid));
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
            clients: HashMap::new(),
            waits: Vec::new(),
            inputs: std::collections::VecDeque::new(),
            input_ready: now,
            exited_at: None,
            screen: None,
            version: 1,
            hash: 0,
            last_output: now,
            last_change: now,
            graphics_hash: 0,
            output_done: false,
            exit: None,
            exit_announced: false,
            recorder: None,
            recorded: 0,
            profile,
            pointer: None,
            held: None,
            ripple: None,
            caption: None,
            images: HashMap::new(),
            reports: Vec::new(),
            filter: crate::filter::Filter::new(config.capabilities.clone()),
            resume: resume_token.map(Resume::new),
            resume_checked: now,
            quit: false,
            shown: 0,
            started: now,
            config,
        };
        if let Some(path) = engine.config.record.clone() {
            engine.start_recording(&path, engine.config.fps)?;
        }
        Ok(engine)
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Output(bytes) => {
                match &mut self.filter {
                    Some(filter) => {
                        let mut out = Vec::with_capacity(bytes.len());
                        let mut replies = Vec::new();
                        filter.process(&bytes, &mut out, &mut replies);
                        self.terminal.write(&out);
                        self.pty.write(&replies);
                        if let Some(resume) = &mut self.resume {
                            for received in filter.resume_reports.drain(..) {
                                resume.receive(received, &crate::resume::System);
                            }
                        }
                    }
                    None => self.terminal.write(&bytes),
                }
                self.last_output = Instant::now();
                self.version += 1;
                if let Some(profile) = &mut self.profile {
                    profile.output(bytes.len());
                }
            }
            Event::OutputEnd => self.output_done = true,
            Event::Exited(code, signal) => {
                if let (Some(resume), Some(pid)) = (&mut self.resume, self.pty.pid) {
                    resume.owner_exited(pid as i32);
                }
                self.exited_at = Some(Instant::now());
                self.exit = Some(match signal {
                    Some(signal) => (None, Some(signal_name(&signal))),
                    None => (code, None),
                });
            }
            Event::Connected(id, writer) => {
                self.clients.insert(id, writer);
            }
            Event::Disconnected(id) => {
                self.clients.remove(&id);
                self.waits.retain(|w| w.client != id);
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
        self.send(client, json!({ "id": id, "ok": false, "error": error, "screen": text }));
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
            "screen" => Ok(self.screen_json(&request)),
            "scrollback" => self.scrollback().map(|text| json!({ "text": text })),
            "find" => self.find(&request),
            "type" | "press" | "paste" | "mouse" => {
                let prepared = match self.exited_error() {
                    Some(error) => Err(error),
                    None => match op.as_str() {
                        "type" => self.type_text(&request),
                        "press" => self.press(&request),
                        "paste" => self.paste(&request),
                        _ => self.mouse_op(&request),
                    },
                };
                match prepared {
                    Ok((chunks, value)) => self.enqueue(chunks, (client, id, value)),
                    Err(error) => self.reply(client, id, Err(error)),
                }
                if let Some(profile) = &mut self.profile {
                    profile.span(1, &op, started, Instant::now(), request.clone());
                }
                return;
            }
            "scroll" => {
                let lines = param(&request, "lines").and_then(|v| v.as_i64()).unwrap_or(0);
                self.terminal.scroll_viewport_delta(lines as isize);
                self.version += 1;
                Ok(json!({}))
            }
            "resize" => self.resize(&request),
            "focus" => {
                let focused = param(&request, "focused").and_then(|v| v.as_bool()).unwrap_or(true);
                if self.terminal.mode_get(1004).unwrap_or(false) {
                    self.pty.write(if focused { b"\x1b[I" } else { b"\x1b[O" });
                }
                Ok(json!({}))
            }
            "signal" => self.pty.signal(&text_param(&request, "signal").unwrap_or_else(|| "INT".into())).map(|_| json!({})),
            "wait" => return self.start_wait(client, id, &request),
            "screenshot" => self.screenshot(&request),
            "pixels" => self.pixels(&request),
            "clipboard" => {
                if let Some(text) = text_param(&request, "text") {
                    self.terminal.set_clipboard(Some(text.into_bytes()));
                }
                Ok(json!({ "text": self.terminal.clipboard().map(|bytes| String::from_utf8_lossy(bytes).into_owned()) }))
            }
            "resume" => self.resume_json(),
            "record" => self.record_op(&request),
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
                let summary = self.shutdown();
                self.reply(client, id, Ok(summary));
                self.quit = true;
                return;
            }
            // fixme: placeholder copy
            other => Err(format!("unknown op \"{other}\"")),
        };
        if let Some(profile) = &mut self.profile {
            if !matches!(op.as_str(), "screen" | "info" | "ping" | "reports" | "clipboard" | "resume") {
                let args = request.clone();
                profile.span(1, &op, started, Instant::now(), args);
            }
        }
        self.reply(client, id, result);
    }

    pub fn screen(&mut self) -> &Screen {
        let stale = self.screen.as_ref().is_none_or(|(v, _)| *v != self.version);
        if stale {
            let cursor = self.terminal.effective_cursor_color().ok().flatten().map(|c| Rgb::new(c.r, c.g, c.b));
            let screen = self.reader.read(&self.terminal, cursor).unwrap_or_else(|_| Screen {
                cols: self.config.cols,
                rows: self.config.rows,
                cells: vec![Default::default(); self.config.cols as usize * self.config.rows as usize],
                cursor: None,
                background: self.theme.background,
                foreground: self.theme.foreground,
                cursor_color: self.theme.cursor,
                cursor_text: None,
            });
            // A failed read keeps the last graphics hash so it does not look like a change.
            if let Ok(graphics) = self.terminal.kitty_graphics_fingerprint() {
                self.graphics_hash = graphics;
            }
            let hash = hash_screen(&screen, self.graphics_hash);
            if hash != self.hash {
                self.hash = hash;
                self.last_change = Instant::now();
            }
            let mut screen = screen;
            screen.cursor_text = self.theme.cursor_text;
            self.screen = Some((self.version, screen));
        }
        &self.screen.as_ref().unwrap().1
    }

    fn info(&mut self) -> Value {
        let metrics = self.painter.metrics();
        let (width, height) = self.painter.size(self.config.cols, self.config.rows);
        json!({
            "pid": std::process::id(),
            "programPid": self.pty.pid,
            "cols": self.config.cols,
            "rows": self.config.rows,
            "cellWidth": metrics.width,
            "cellHeight": metrics.height,
            "width": width,
            "height": height,
            "padding": self.painter.padding,
            "scale": self.config.scale,
            "title": self.terminal.title(),
            "exited": self.finished(),
            "exitCode": self.exit.as_ref().and_then(|e| e.0),
            "recording": self.recorder.as_ref().map(|r| r.path.clone()),
            "profiling": self.profile.as_ref().map(|p| p.path.clone()),
            "uptimeMs": self.started.elapsed().as_millis() as u64,
        })
    }

    fn screen_json(&mut self, request: &Value) -> Value {
        let styles = param(request, "styles").and_then(|v| v.as_bool()).unwrap_or(false);
        let alt = self.terminal.active_screen().ok() == Some(ActiveScreen::Alternate);
        let title = self.terminal.title();
        let mouse = self.terminal.mouse_tracking_enabled().unwrap_or(false);
        let paste = self.terminal.mode_get(2004).unwrap_or(false);
        let kitty = self.terminal.kitty_keyboard_flags().unwrap_or(0);
        let finished = self.finished();
        let exit = self.exit.clone();
        let version = self.version;
        let screen = self.screen();
        let mut value = json!({
            "text": screen.text(),
            "lines": screen.lines(),
            "cols": screen.cols,
            "rows": screen.rows,
            "cursor": screen.cursor.map(|c| json!({ "col": c.col, "row": c.row, "visible": c.visible })),
            "title": title,
            "altScreen": alt,
            "mouseTracking": mouse,
            "bracketedPaste": paste,
            "kittyKeyboard": kitty,
            "exited": finished,
            "exitCode": if finished { exit.as_ref().and_then(|e| e.0) } else { None },
            "signal": if finished { exit.as_ref().and_then(|e| e.1.clone()) } else { None },
            "version": version,
        });
        if styles {
            value["styles"] = screen.styled();
        }
        value
    }

    fn find(&mut self, request: &Value) -> Result<Value, String> {
        let regex = match (text_param(request, "regex"), text_param(request, "text")) {
            (Some(source), _) => self::pattern(source, &text_param(request, "flags").unwrap_or_default())?,
            (None, Some(text)) => regex_lite::Regex::new(&regex_lite::escape(&text)).map_err(|e| e.to_string())?,
            // fixme: placeholder copy
            (None, None) => return Err("find needs text or regex".into()),
        };
        let metrics = self.painter.metrics();
        let pad = self.painter.padding as f64;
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
            for m in regex.find_iter(&line) {
                if m.as_str().is_empty() {
                    continue;
                }
                let start = column_at(m.start());
                let last = column_at(m.end() - 1);
                let end = last + if screen.cell(last, row).wide { 2 } else { 1 };
                let width = end - start;
                let x = pad + start as f64 * metrics.width as f64;
                let y = pad + row as f64 * metrics.height as f64;
                let w = width as f64 * metrics.width as f64;
                let h = metrics.height as f64;
                matches.push(json!({
                    "text": m.as_str(),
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

    fn scrollback(&mut self) -> Result<String, String> {
        let total = self.terminal.total_rows().map_err(|e| e.to_string())?;
        let cols = self.config.cols;
        if total == 0 {
            return Ok(String::new());
        }
        let text = self.terminal.read_text_screen((0, 0), (cols.saturating_sub(1), total as u32 - 1), false).map_err(|e| e.to_string())?;
        Ok(text.lines().map(str::trim_end).collect::<Vec<_>>().join("\n").trim_end().to_string())
    }

    fn show_caption(&mut self, caption: String) {
        self.caption = Some((caption, Instant::now()));
        self.version += 1;
    }

    fn encode_text(&mut self, text: &str) -> Result<Vec<u8>, String> {
        if self.terminal.kitty_keyboard_flags().unwrap_or(0) == 0 {
            return Ok(text.replace('\n', "\r").into_bytes());
        }
        let mut bytes = Vec::new();
        for c in text.chars() {
            bytes.extend(input::encode(&self.terminal, &mut self.keys, &input::char_key(c))?);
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

    fn enqueue(&mut self, chunks: Vec<(Vec<u8>, Duration)>, reply: (ClientId, Value, Value)) {
        let now = Instant::now();
        let mut at = self.input_ready.max(now);
        let count = chunks.len();
        for (index, (bytes, gap)) in chunks.into_iter().enumerate() {
            let last = index + 1 == count;
            self.inputs.push_back(Queued { at, bytes, reply: None });
            if last {
                self.inputs.back_mut().unwrap().reply = Some(reply.clone());
            }
            at += gap;
        }
        if count == 0 {
            self.inputs.push_back(Queued { at, bytes: Vec::new(), reply: Some(reply) });
        }
        self.input_ready = at;
        self.flush_inputs(now);
    }

    fn flush_inputs(&mut self, now: Instant) {
        while self.inputs.front().is_some_and(|q| q.at <= now) {
            let queued = self.inputs.pop_front().unwrap();
            self.pty.write(&queued.bytes);
            if let Some((client, id, value)) = queued.reply {
                self.reply(client, id, Ok(value));
            }
        }
    }

    fn type_text(&mut self, request: &Value) -> Result<(Vec<(Vec<u8>, Duration)>, Value), String> {
        let text = text_param(request, "text").unwrap_or_default();
        let delay = param(request, "delay").and_then(|v| v.as_u64()).unwrap_or(0);
        let display: String = text.chars().map(|c| if c == '\n' { '⏎' } else { c }).collect();
        self.show_caption(format!("type {display}"));
        if delay == 0 {
            return Ok((vec![(self.encode_text(&text)?, KEY_GAP)], json!({})));
        }
        let mut chunks = Vec::new();
        for c in text.chars() {
            chunks.push((self.encode_text(&c.to_string())?, Duration::from_millis(delay)));
        }
        Ok((chunks, json!({})))
    }

    fn press(&mut self, request: &Value) -> Result<(Vec<(Vec<u8>, Duration)>, Value), String> {
        let keys: Vec<String> = match param(request, "keys") {
            Some(Value::Array(list)) => list.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
            Some(Value::String(key)) => vec![key.clone()],
            // fixme: placeholder copy
            _ => return Err("press needs keys, like \"Enter\" or \"ctrl+c\"".into()),
        };
        let count = param(request, "count").and_then(|v| v.as_u64()).unwrap_or(1).max(1);
        let mut chunks = Vec::new();
        for _ in 0..count {
            for key in &keys {
                let parsed = input::parse_key(key)?;
                let bytes = input::encode(&self.terminal, &mut self.keys, &parsed)?;
                let gap = if bytes == b"\x1b" { ESCAPE_GAP } else { KEY_GAP };
                chunks.push((bytes, gap));
            }
        }
        let label = if count > 1 { format!("{} ×{count}", keys.join(" ")) } else { keys.join(" ") };
        self.show_caption(label);
        Ok((chunks, json!({})))
    }

    fn paste(&mut self, request: &Value) -> Result<(Vec<(Vec<u8>, Duration)>, Value), String> {
        let text = text_param(request, "text").unwrap_or_default();
        let bracketed = self.terminal.mode_get(2004).unwrap_or(false);
        let mut bytes = Vec::new();
        if bracketed {
            bytes.extend(b"\x1b[200~");
            bytes.extend(text.replace("\x1b[201~", "").as_bytes());
            bytes.extend(b"\x1b[201~");
        } else {
            bytes.extend(text.replace("\r\n", "\r").replace('\n', "\r").as_bytes());
        }
        self.show_caption(format!("paste {} chars", text.chars().count()));
        Ok((vec![(bytes, KEY_GAP)], json!({ "bracketed": bracketed })))
    }

    fn point(&mut self, request: &Value) -> Result<(f32, f32), String> {
        let x = param(request, "x").and_then(|v| v.as_f64());
        let y = param(request, "y").and_then(|v| v.as_f64());
        let (Some(x), Some(y)) = (x, y) else {
            // fixme: placeholder copy
            return Err("mouse needs x and y".into());
        };
        let metrics = self.painter.metrics();
        let pad = self.painter.padding as f64;
        if param(request, "unit").and_then(|v| v.as_str()) == Some("cell") {
            return Ok(((pad + (x + 0.5) * metrics.width as f64) as f32, (pad + (y + 0.5) * metrics.height as f64) as f32));
        }
        Ok((x as f32, y as f32))
    }

    fn mouse_op(&mut self, request: &Value) -> Result<(Vec<(Vec<u8>, Duration)>, Value), String> {
        let action = text_param(request, "action").unwrap_or_else(|| "click".into());
        let (x, y) = self.point(request)?;
        let button = match text_param(request, "button").as_deref() {
            Some("right") => ffi::GhosttyMouseButton_GHOSTTY_MOUSE_BUTTON_RIGHT,
            Some("middle") => ffi::GhosttyMouseButton_GHOSTTY_MOUSE_BUTTON_MIDDLE,
            _ => ffi::GhosttyMouseButton_GHOSTTY_MOUSE_BUTTON_LEFT,
        };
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
        self.pointer = Some((x, y));
        self.version += 1;
        let metrics = self.painter.metrics();
        let pad = self.painter.padding as f32;
        let grid = (self.config.cols as u32 * metrics.width, self.config.rows as u32 * metrics.height);
        let mut bytes = Vec::new();
        let mut emit = |engine: &mut Engine, kind: ffi::GhosttyMouseAction, button: Option<ffi::GhosttyMouseButton>| -> Result<(), String> {
            engine.mouse.set_from_terminal(&engine.terminal);
            engine.mouse.set_size(grid.0, grid.1, metrics.width, metrics.height);
            let mut event = MouseEvent::new().map_err(|e| e.to_string())?;
            event.set_action(kind);
            match button {
                Some(b) => event.set_button(b),
                None => event.clear_button(),
            }
            event.set_mods(mods);
            event.set_position((x - pad).max(0.0), (y - pad).max(0.0));
            bytes.extend(engine.mouse.encode(&event).map_err(|e| e.to_string())?);
            Ok(())
        };
        let press = ffi::GhosttyMouseAction_GHOSTTY_MOUSE_ACTION_PRESS;
        let release = ffi::GhosttyMouseAction_GHOSTTY_MOUSE_ACTION_RELEASE;
        let motion = ffi::GhosttyMouseAction_GHOSTTY_MOUSE_ACTION_MOTION;
        match action.as_str() {
            "move" => emit(self, motion, self.held)?,
            "down" => {
                self.held = Some(button);
                emit(self, press, Some(button))?;
            }
            "up" => {
                self.held = None;
                emit(self, release, Some(button))?;
            }
            "click" | "dblclick" => {
                let clicks = if action == "dblclick" { 2 } else { param(request, "count").and_then(|v| v.as_u64()).unwrap_or(1) };
                for _ in 0..clicks {
                    emit(self, press, Some(button))?;
                    emit(self, release, Some(button))?;
                }
                self.ripple = Some((x, y, Instant::now()));
            }
            "wheel" => {
                let delta = param(request, "deltaY").and_then(|v| v.as_i64()).unwrap_or(3);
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
                        bytes.extend(input::encode(&self.terminal, &mut self.keys, &key)?);
                    }
                } else {
                    self.terminal.scroll_viewport_delta(delta as isize);
                }
            }
            // fixme: placeholder copy
            other => return Err(format!("unknown mouse action \"{other}\" (move, down, up, click, dblclick, wheel)")),
        }
        let sent = !bytes.is_empty();
        let metrics = self.painter.metrics();
        let col = ((x - pad).max(0.0) / metrics.width as f32) as u32;
        let row = ((y - pad).max(0.0) / metrics.height as f32) as u32;
        let value = json!({ "sent": sent, "col": col, "row": row, "mouseTracking": self.terminal.mouse_tracking_enabled().unwrap_or(false) });
        Ok((vec![(bytes, KEY_GAP)], value))
    }

    fn resize(&mut self, request: &Value) -> Result<Value, String> {
        let cols = param(request, "cols").and_then(|v| v.as_u64()).unwrap_or(self.config.cols as u64) as u16;
        let rows = param(request, "rows").and_then(|v| v.as_u64()).unwrap_or(self.config.rows as u64) as u16;
        let metrics = self.painter.metrics();
        self.terminal.resize(cols, rows, metrics.width, metrics.height).map_err(|e| e.to_string())?;
        self.pty.resize(cols, rows, (metrics.width, metrics.height));
        self.config.cols = cols;
        self.config.rows = rows;
        self.version += 1;
        Ok(json!({ "cols": cols, "rows": rows }))
    }

    fn start_wait(&mut self, client: ClientId, id: Value, request: &Value) {
        let timeout = param(request, "timeout").and_then(|v| v.as_u64()).unwrap_or(DEFAULT_TIMEOUT);
        let ms = |key: &str| param(request, key).and_then(|v| v.as_u64()).map(Duration::from_millis);
        let condition = if let Some(text) = text_param(request, "text") {
            Condition::Text(text)
        } else if let Some(text) = text_param(request, "gone") {
            Condition::Gone(text)
        } else if let Some(pattern) = text_param(request, "regex") {
            match self::pattern(pattern, &text_param(request, "flags").unwrap_or_default()) {
                Ok(regex) => Condition::Regex(regex),
                Err(error) => return self.reply(client, id, Err(error)),
            }
        } else if let Some(idle) = ms("idle") {
            Condition::Idle(idle)
        } else if let Some(stable) = ms("stable") {
            Condition::Stable(stable)
        } else if param(request, "exit").is_some() {
            Condition::Exit
        } else if let Some(title) = text_param(request, "title") {
            Condition::Title(title)
        } else {
            Condition::Sent
        };
        let now = Instant::now();
        let scrollback = param(request, "scrollback").and_then(|v| v.as_bool()).unwrap_or(false);
        self.waits.push(Wait { client, id, condition, deadline: now + Duration::from_millis(timeout), started: now, scrollback });
        self.check_waits(now);
    }

    fn describe(condition: &Condition) -> String {
        match condition {
            Condition::Text(t) => format!("text {t:?}"),
            Condition::Gone(t) => format!("text {t:?} to disappear"),
            Condition::Regex(r) => format!("/{}/", r.as_str()),
            Condition::Idle(d) => format!("{}ms without output", d.as_millis()),
            Condition::Stable(d) => format!("the screen to stay unchanged for {}ms", d.as_millis()),
            Condition::Exit => "the program to exit".into(),
            Condition::Title(t) => format!("title {t:?}"),
            Condition::Sent => "nothing".into(),
        }
    }

    fn check_waits(&mut self, now: Instant) {
        if self.waits.is_empty() {
            return;
        }
        let needs_screen = self.waits.iter().any(|w| !matches!(w.condition, Condition::Idle(_) | Condition::Exit | Condition::Sent));
        let text = if needs_screen { Some(self.screen().text()) } else { None };
        let needs_history = self.waits.iter().any(|w| w.scrollback);
        let history = if needs_history { self.scrollback().ok() } else { None };
        let title = self.terminal.title();
        let finished = self.finished();
        let exit = self.exit.clone();
        let waits = std::mem::take(&mut self.waits);
        for wait in waits {
            let haystack = if wait.scrollback { history.as_deref() } else { text.as_deref() }.unwrap_or("");
            let mut found: Option<Value> = None;
            match &wait.condition {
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
                Condition::Regex(r) => {
                    if let Some(m) = r.find(haystack) {
                        found = Some(json!({ "match": m.as_str() }));
                    }
                }
                Condition::Idle(d) => {
                    if now.duration_since(self.last_output) >= *d && now.duration_since(wait.started) >= *d.min(&Duration::from_millis(0)) {
                        found = Some(json!({}));
                    }
                }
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
                Condition::Sent => found = Some(json!({})),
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
            let gives_up_on_exit = finished && matches!(wait.condition, Condition::Text(_) | Condition::Regex(_) | Condition::Title(_));
            if now >= wait.deadline || gives_up_on_exit {
                let reason = if gives_up_on_exit {
                    let code = exit.as_ref().and_then(|e| e.0).map_or("unknown".into(), |c| c.to_string());
                    // fixme: placeholder copy
                    format!("the program exited (code {code}) while waiting for {}", Self::describe(&wait.condition))
                } else {
                    // fixme: placeholder copy
                    format!("timed out after {elapsed}ms waiting for {}", Self::describe(&wait.condition))
                };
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
        let pad = self.painter.padding as i32;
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
                    pad + r.viewport_row * metrics.height as i32 + p.y_offset as i32,
                    r.pixel_width,
                    r.pixel_height,
                ),
                clip: p.clip.map(|c| {
                    let (cw, ch) = (metrics.width as i32, metrics.height as i32);
                    (pad + c.viewport_col * cw, pad + c.viewport_row * ch, c.cols * metrics.width, c.rows * metrics.height)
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
            pressed: self.held.is_some(),
            ripple: self.ripple.and_then(|(x, y, at)| {
                let t = now.duration_since(at).as_millis() as f32 / RIPPLE_MS as f32;
                (t < 1.0).then_some((x, y, t))
            }),
            caption: self.caption.as_ref().filter(|(_, at)| now.duration_since(*at).as_millis() < CAPTION_MS as u128).map(|(c, _)| c.clone()),
        })
    }

    fn animating(&self, now: Instant) -> bool {
        self.ripple.is_some_and(|(_, _, at)| now.duration_since(at).as_millis() < RIPPLE_MS as u128 + 50)
            || self.caption.as_ref().is_some_and(|(_, at)| now.duration_since(*at).as_millis() < CAPTION_MS as u128 + 50)
    }

    pub fn render(&mut self, overlay: bool, cursor: bool) -> Frame {
        let images = self.images();
        let now = Instant::now();
        let overlay = if overlay { self.overlay(now) } else { None };
        self.screen();
        let screen = &self.screen.as_ref().unwrap().1;
        self.painter.render(screen, &images, overlay.as_ref(), cursor)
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
        use base64::Engine as _;
        let cursor = param(request, "cursor").and_then(|v| v.as_bool()).unwrap_or(self.config.cursor);
        let started = Instant::now();
        let frame = self.render(false, cursor);
        let (x, y, w, h) = match param(request, "region") {
            None => (0, 0, frame.width, frame.height),
            Some(region) => {
                let side = |key: &str| region.get(key).and_then(|v| v.as_u64()).and_then(|v| u32::try_from(v).ok());
                let (Some(x), Some(y), Some(w), Some(h)) = (side("x"), side("y"), side("w"), side("h")) else {
                    // fixme: placeholder copy
                    return Err("region needs whole, non-negative pixel numbers x, y, w and h".into());
                };
                if w == 0 || h == 0 || x as u64 + w as u64 > frame.width as u64 || y as u64 + h as u64 > frame.height as u64 {
                    // fixme: placeholder copy
                    return Err(format!("region {x},{y} {w}x{h} is not inside the {}x{} frame", frame.width, frame.height));
                }
                (x, y, w, h)
            }
        };
        let rgba = if (w, h) == (frame.width, frame.height) {
            frame.pixels
        } else {
            let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
            for row in y..y + h {
                let start = (row as usize * frame.width as usize + x as usize) * 4;
                rgba.extend_from_slice(&frame.pixels[start..start + w as usize * 4]);
            }
            rgba
        };
        if let Some(profile) = &mut self.profile {
            profile.span(3, "pixels", started, Instant::now(), json!({ "x": x, "y": y, "width": w, "height": h }));
        }
        Ok(json!({
            "x": x,
            "y": y,
            "width": w,
            "height": h,
            "rgba": base64::engine::general_purpose::STANDARD.encode(rgba),
        }))
    }

    fn start_recording(&mut self, path: &str, fps: u32) -> Result<(), String> {
        if self.recorder.is_some() {
            // fixme: placeholder copy
            return Err(format!("already recording to {}; stop that recording first", self.recorder.as_ref().unwrap().path));
        }
        let (width, height) = self.painter.size(self.config.cols, self.config.rows);
        self.recorder = Some(Recorder::start(path, width, height, fps.clamp(1, 60))?);
        self.recorded = 0;
        Ok(())
    }

    fn stop_recording(&mut self) -> Result<Value, String> {
        // fixme: placeholder copy
        let recorder = self.recorder.take().ok_or("not recording")?;
        let mut recorder = recorder;
        let cap = self.exited_at.map(|at| at + Duration::from_millis(1000));
        let now = Instant::now();
        let at = cap.map_or(now, |cap| cap.min(now));
        if recorder.last_push.is_none_or(|last| at > last) {
            let frame = self.render(true, self.config.cursor);
            recorder.push(&frame, at);
        }
        let (path, duration) = recorder.finish(cap)?;
        Ok(json!({ "path": path, "durationMs": duration }))
    }

    fn record_op(&mut self, request: &Value) -> Result<Value, String> {
        match text_param(request, "action").as_deref() {
            Some("start") => {
                // fixme: placeholder copy
                let path = text_param(request, "path").ok_or("record start needs a path")?;
                let fps = param(request, "fps").and_then(|v| v.as_u64()).unwrap_or(self.config.fps as u64) as u32;
                self.start_recording(&path, fps)?;
                Ok(json!({ "path": path }))
            }
            Some("stop") => self.stop_recording(),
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
                self.profile = Some(Profile::start(&path, self.pty.pid));
                Ok(json!({ "path": path }))
            }
            Some("stop") => {
                // fixme: placeholder copy
                let profile = self.profile.take().ok_or("not profiling")?;
                let path = profile.finish(json!({ "cols": self.config.cols, "rows": self.config.rows }))?;
                Ok(json!({ "path": path }))
            }
            // fixme: placeholder copy
            _ => Err("profile needs action start or stop".into()),
        }
    }

    fn resume_json(&mut self) -> Result<Value, String> {
        // fixme: placeholder copy
        let resume = self.resume.as_mut().ok_or("program resume is off; turn on the programResume capability (testingterm new --enable program-resume)")?;
        resume.check_owner(&crate::resume::System);
        Ok(resume.json())
    }

    pub fn shutdown(&mut self) -> Value {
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
        if self.recorder.is_some() {
            if let Ok(video) = self.stop_recording() {
                summary["video"] = video["path"].clone();
            }
        }
        if let Some(profile) = self.profile.take() {
            if let Ok(path) = profile.finish(json!({})) {
                summary["profile"] = json!(path);
            }
        }
        self.pty.kill();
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
        self.flush_inputs(now);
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
        self.check_waits(now);
        if let Some(profile) = &mut self.profile {
            profile.sample(now);
        }
        let animating = self.animating(now);
        if self.recorder.as_ref().is_some_and(|r| r.due(now)) && (self.recorded != self.version || animating) {
            let started = Instant::now();
            let frame = self.render(true, self.config.cursor);
            if let Some(recorder) = &mut self.recorder {
                recorder.push(&frame, now);
            }
            self.recorded = self.version;
            if let Some(profile) = &mut self.profile {
                profile.span(3, "video frame", started, Instant::now(), json!({}));
            }
        }
        let mut next: Vec<Instant> = Vec::new();
        for wait in &self.waits {
            next.push(wait.deadline);
            match wait.condition {
                Condition::Idle(d) => next.push(self.last_output + d),
                Condition::Stable(d) => next.push(self.last_change + d),
                _ => {}
            }
        }
        if let Some(queued) = self.inputs.front() {
            next.push(queued.at);
        }
        if self.resume.as_ref().is_some_and(Resume::has_record) {
            next.push(self.resume_checked + RESUME_OWNER_CHECK);
        }
        if let Some(recorder) = &self.recorder {
            if self.recorded != self.version || animating {
                next.push(recorder.next_due().unwrap_or(now));
            }
        }
        if animating {
            next.push(now + Duration::from_millis(16));
        }
        if let Some(profile) = &self.profile {
            if let Some(at) = profile.next_sample() {
                next.push(at);
            }
        }
        next.into_iter().min().map(|t| t.max(now + Duration::from_micros(500)))
    }

    pub fn wants_redraw(&self, now: Instant) -> bool {
        self.shown != self.version || self.animating(now)
    }

    pub fn version(&self) -> u64 {
        self.version
    }
}

fn signal_name(text: &str) -> String {
    let number = text.rsplit(|c: char| !c.is_ascii_digit()).find(|part| !part.is_empty()).and_then(|n| n.parse::<i32>().ok());
    let name = match number {
        Some(1) => "SIGHUP",
        Some(2) => "SIGINT",
        Some(3) => "SIGQUIT",
        Some(6) => "SIGABRT",
        Some(9) => "SIGKILL",
        Some(11) => "SIGSEGV",
        Some(13) => "SIGPIPE",
        Some(15) => "SIGTERM",
        _ => return text.to_string(),
    };
    name.to_string()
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
