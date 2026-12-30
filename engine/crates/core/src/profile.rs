use std::collections::HashMap;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::pty::Program;
use crate::usage::{self, Reading, Totals, Tracker};

const MAX_PROCESS_SERIES: usize = 32;
const INTERVAL: Duration = Duration::from_millis(50);
static PROFILES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

pub struct Profile {
    pub path: String,
    // Tags the video frames rendered for this profile, so a frame still rendering when it stops never lands in the next.
    pub id: u64,
    started: Instant,
    epoch_ms: f64,
    events: Vec<Value>,
    program: Program,
    exited_at: Option<u64>,
    root_started: Option<u64>,
    cpus: f64,
    tracks: HashMap<(u32, u64), Track>,
    last_sample: Option<Instant>,
    measured: Option<u64>,
    tracker: Tracker,
    // CPU a periodic sample read beyond what the CPUs could do in its interval, counted in the next reading instead.
    carried: u64,
    tree_rss: u64,
    program_rss: u64,
    stats: Stats,
    output_bytes: u64,
    terminal: Engine,
    stopped: Option<Instant>,
}

// The engine process: the terminal's own CPU and memory, apart from the program's.
struct Engine {
    pid: u32,
    previous: Option<(u64, Totals)>,
    carried: u64,
    stats: Stats,
    batches: u64,
    output: Duration,
    parse: Duration,
}

struct Track {
    name: String,
    carried: u64,
}

// What a reading read (the CPU used since the last reading plus what was carried), how much of it counts now, and how
// much is carried into the next reading.
#[derive(Clone, Copy)]
struct Split {
    read: u64,
    counted: u64,
    carried: u64,
}

impl Split {
    // A process's own CPU is split in the same proportions as the tree's, so the process tracks never add up to more
    // than the program track.
    fn share(&self, read: u64) -> (u64, u64) {
        if self.counted == self.read {
            return (read, 0);
        }
        let part = |n: u64| (read as u128 * n as u128 / self.read as u128).min(n as u128) as u64;
        (part(self.counted), part(self.carried))
    }
}

impl Split {
    fn new(read: u64, point: Point, wall: f64, cpus: f64) -> Split {
        let possible = |seconds: f64| (cpus * seconds * 1e9) as u64;
        let counted = if point == Point::Sample { read.min(possible(wall)) } else { read };
        // Ticks overshoot by far less than this. More only builds up when the process can use more CPUs than `cpus` says,
        // and carrying all of that would pile it into one huge last reading.
        Split { read, counted, carried: (read - counted).min(possible(INTERVAL.as_secs_f64())) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Point {
    // Capped at what the CPUs could do in the interval, since Linux counts CPU in 10ms ticks; the rest is carried into
    // the next reading. The stop and the exit aren't capped, so they take everything still carried.
    Sample,
    Stop,
    // Read after the program exited, when its memory is gone (Linux reads 0): the interval up to it held what the last
    // reading saw.
    Exit,
}

#[derive(Default)]
struct Stats {
    samples: u64,
    rss_sum: u64,
    rss_seconds: f64,
    rss_max: u64,
    wall: f64,
    used: Totals,
}

impl Stats {
    fn add(&mut self, rss: u64, used: Option<(Totals, f64)>) {
        self.samples += 1;
        self.rss_sum += rss;
        self.rss_max = self.rss_max.max(rss);
        if let Some((used, wall)) = used {
            self.used = self.used.add(used);
            self.wall += wall;
            self.rss_seconds += rss as f64 * wall;
        }
    }

    fn summary(&self) -> Option<Value> {
        if self.samples == 0 {
            return None;
        }
        let rss = if self.wall > 0.0 { self.rss_seconds / self.wall } else { self.rss_sum as f64 / self.samples as f64 };
        let mut summary = json!({
            "samples": self.samples,
            "rss_mb": megabytes(rss),
            "max_rss_mb": megabytes(self.rss_max as f64),
        });
        if self.wall > 0.0 {
            add_rates(&mut summary, self.used, self.wall);
        }
        Some(summary)
    }
}

fn round(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

fn megabytes(bytes: f64) -> f64 {
    round(bytes / 1_048_576.0, 1)
}

fn add_rates(args: &mut Value, used: Totals, wall: f64) {
    args["cpu_percent"] = json!(round(used.cpu_ns as f64 / 1e9 / wall * 100.0, 1));
    if let Some(wakeups) = used.interrupt_wakeups {
        args["interrupt_wakeups_per_s"] = json!(round(wakeups as f64 / wall, 1));
    }
    if let Some(wakeups) = used.pkg_idle_wakeups {
        args["pkg_idle_wakeups_per_s"] = json!(round(wakeups as f64 / wall, 1));
    }
    if let Some(energy) = used.energy_nj {
        args["energy_mw"] = json!(round(energy as f64 / 1e6 / wall, 2));
    }
}

fn counter_args(rss: u64, rates: Option<(Totals, f64)>) -> Value {
    let mut args = json!({ "rss_mb": megabytes(rss as f64) });
    if let Some((used, wall)) = rates {
        add_rates(&mut args, used, wall);
    }
    args
}

fn now_epoch_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

impl Profile {
    pub fn start(path: &str, program: Program, exited: bool) -> Profile {
        let mut profile = Profile {
            path: path.to_string(),
            id: PROFILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            started: Instant::now(),
            epoch_ms: now_epoch_ms(),
            events: Vec::new(),
            program,
            exited_at: None,
            root_started: None,
            cpus: std::thread::available_parallelism().map_or(1, |n| n.get()) as f64,
            tracks: HashMap::new(),
            last_sample: None,
            measured: None,
            tracker: Tracker::default(),
            carried: 0,
            tree_rss: 0,
            program_rss: 0,
            stats: Stats::default(),
            output_bytes: 0,
            terminal: Engine { pid: std::process::id(), previous: None, carried: 0, stats: Stats::default(), batches: 0, output: Duration::ZERO, parse: Duration::ZERO },
            stopped: None,
        };
        for (tid, name) in [(1, "actions"), (2, "program output"), (3, "rendering"), (4, "process"), (5, "video rendering")] {
            profile.events.push(json!({ "ph": "M", "name": "thread_name", "pid": 1, "tid": tid, "args": { "name": name } }));
        }
        profile.events.push(json!({ "ph": "M", "name": "process_name", "pid": 1, "args": { "name": "testingterm" } }));
        if exited {
            profile.mark_exited(None);
        }
        profile.measure(Instant::now(), Point::Sample);
        profile
    }

    fn us(&self, at: Instant) -> f64 {
        at.duration_since(self.started).as_secs_f64() * 1_000_000.0
    }

    pub fn span(&mut self, tid: u32, name: &str, start: Instant, end: Instant, args: Value) {
        let ts = self.us(start);
        let dur = self.us(end) - ts;
        self.events.push(json!({ "ph": "X", "name": name, "pid": 1, "tid": tid, "ts": ts, "dur": dur, "args": args }));
    }

    pub fn video_frame(&mut self, id: u64, start: Instant, end: Instant) {
        if id == self.id {
            self.span(5, "video frame", start, end, json!({}));
        }
    }

    pub fn instant(&mut self, tid: u32, name: &str, args: Value) {
        let ts = self.us(Instant::now());
        self.events.push(json!({ "ph": "i", "s": "t", "name": name, "pid": 1, "tid": tid, "ts": ts, "args": args }));
    }

    // `parse` is the part of the batch spent in libghostty's VT parser, which also decodes and stores kitty images.
    pub fn output(&mut self, bytes: usize, started: Instant, parse: Duration) {
        let end = Instant::now();
        self.output_bytes += bytes as u64;
        self.terminal.batches += 1;
        self.terminal.output += end.saturating_duration_since(started);
        self.terminal.parse += parse;
        let parse_ms = round(parse.as_secs_f64() * 1000.0, 3);
        self.span(2, "output", started, end, json!({ "bytes": bytes, "parse_ms": parse_ms }));
        let ts = self.us(end);
        self.events.push(json!({ "ph": "C", "name": "output bytes", "pid": 1, "ts": ts, "args": { "total": self.output_bytes } }));
    }

    pub fn next_sample(&self) -> Instant {
        self.last_sample.map_or(self.started, |t| t + INTERVAL)
    }

    // From the exit on, the program uses nothing. Without an exit reading (unreadable, or the program exited before the
    // profile's first reading), whatever it did after the last reading is left out.
    pub fn program_exited(&mut self) {
        if self.program.pid().is_none() || self.exited_at.is_some() {
            return;
        }
        // A reading at or before the last sample adds nothing; one from before the profile started isn't the profile's.
        let last = self.program.last_reading().filter(|last| self.measured.is_some_and(|at| last.clock > at));
        if let Some(last) = last {
            self.record(last.at, last.clock, &[last.reading], Point::Exit);
        }
        self.mark_exited(last.map(|last| (last.at, last.clock)));
    }

    fn mark_exited(&mut self, at: Option<(Instant, u64)>) {
        if self.program.pid().is_none() || self.exited_at.is_some() {
            return;
        }
        let (at, clock) = at.unwrap_or_else(|| (Instant::now(), usage::clock()));
        self.exited_at = Some(clock);
        let ts = self.us(at);
        let idle = json!({ "rss_mb": 0.0, "cpu_percent": 0.0 });
        self.events.push(json!({ "ph": "C", "name": "program", "pid": 1, "tid": 4, "ts": ts, "args": idle.clone() }));
        // No more readings come, so every process track ends idle too rather than holding its last value.
        for track in self.tracks.values() {
            self.events.push(json!({ "ph": "C", "name": track.name, "pid": 1, "tid": 4, "ts": ts, "args": idle.clone() }));
        }
    }

    pub fn sample(&mut self, now: Instant) {
        if self.last_sample.is_none_or(|t| now.duration_since(t) >= INTERVAL) {
            self.measure(now, Point::Sample);
        }
    }

    fn measure(&mut self, now: Instant, point: Point) {
        self.last_sample = Some(now);
        self.measure_terminal(now, point);
        self.measure_program(now, point);
    }

    fn measure_terminal(&mut self, now: Instant, point: Point) {
        let clock = usage::clock();
        if let Some(reading) = usage::read(self.terminal.pid, 0) {
            self.record_terminal(now, clock, &reading, point);
        }
    }

    fn record_terminal(&mut self, now: Instant, clock: u64, reading: &Reading, point: Point) {
        let terminal = &mut self.terminal;
        // Only its own usage: the engine reaps the program, so its reaped counters hold the program's.
        let used = terminal.previous.map(|(at, before)| (reading.own.since(before), clock.saturating_sub(at) as f64 / 1e9)).filter(|(_, wall)| *wall > 0.0);
        terminal.previous = Some((clock, reading.own));
        let total = used.map(|(used, wall)| {
            let split = Split::new(used.cpu_ns + terminal.carried, point, wall, self.cpus);
            terminal.carried = split.carried;
            (Totals { cpu_ns: split.counted, ..used }, wall)
        });
        terminal.stats.add(reading.rss, total);
        let ts = self.us(now);
        self.events.push(json!({ "ph": "C", "name": "terminal", "pid": 1, "tid": 4, "ts": ts, "args": counter_args(reading.rss, total) }));
    }

    fn measure_program(&mut self, now: Instant, point: Point) {
        if self.exited_at.is_some() {
            return;
        }
        // Once the exit reading is taken, it is the program's last point, even before the engine handles the exit.
        if self.program.last_reading().is_some() {
            return self.program_exited();
        }
        let Some(pid) = self.program.live_pid() else { return };
        let clock = usage::clock();
        let readings: Vec<Reading> = usage::tree(pid).into_iter().filter_map(|(pid, parent)| usage::read(pid, parent)).collect();
        self.record(now, clock, &readings, point);
    }

    fn record(&mut self, now: Instant, clock: u64, readings: &[Reading], point: Point) {
        let Some(pid) = self.program.pid() else { return };
        // Nothing readable, or the pid was reused before the exit reached us: skip rather than record the gap as idle.
        let Some(root) = readings.first().filter(|r| r.pid == pid).map(|r| r.started) else { return };
        if *self.root_started.get_or_insert(root) != root {
            return;
        }
        let wall = self.measured.map(|at| clock.saturating_sub(at) as f64 / 1e9).filter(|wall| *wall > 0.0);
        self.measured = Some(clock);
        let usage = self.tracker.advance(clock, readings, |r| usage::read(r.pid, r.parent).is_some_and(|now| now.started == r.started)).zip(wall);
        let split = usage.as_ref().map(|(usage, wall)| Split::new(usage.tree.cpu_ns + self.carried, point, *wall, self.cpus));
        self.carried = split.map_or(self.carried, |split| split.carried);
        let total = usage.as_ref().zip(split).map(|((usage, wall), split)| (Totals { cpu_ns: split.counted, ..usage.tree }, *wall));
        let (tree_rss, program_rss) = (self.tree_rss, self.program_rss);
        let own_rss = |reading: &Reading| if point == Point::Exit { program_rss } else { reading.rss };
        let rss: u64 = if point == Point::Exit { tree_rss } else { readings.iter().map(|r| r.rss).sum() };
        (self.tree_rss, self.program_rss) = (rss, own_rss(&readings[0]));
        self.stats.add(rss, total);
        let ts = self.us(now);
        self.events.push(json!({ "ph": "C", "name": "program", "pid": 1, "tid": 4, "ts": ts, "args": counter_args(rss, total) }));
        // The exit reading has only the program; the other tracks stay so the exit can end them.
        if point != Point::Exit {
            self.tracks.retain(|(pid, started), _| readings.iter().any(|r| r.pid == *pid && r.started == *started));
        }
        // Processes that already have a track keep it before new ones get one, so the set doesn't flicker at the cap.
        let mut shown: Vec<usize> = (0..readings.len()).filter(|i| self.tracks.contains_key(&(readings[*i].pid, readings[*i].started))).collect();
        for (index, reading) in readings.iter().enumerate() {
            if shown.len() >= MAX_PROCESS_SERIES {
                break;
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = self.tracks.entry((reading.pid, reading.started)) {
                // Named once per process, so one that execs keeps its track.
                slot.insert(Track { name: format!("{} (pid {})", usage::name(reading.pid), reading.pid), carried: 0 });
                shown.push(index);
            }
        }
        shown.sort_unstable();
        for index in shown {
            let reading = &readings[index];
            let track = self.tracks.get_mut(&(reading.pid, reading.started)).unwrap();
            let used = usage.as_ref().zip(split).map(|((usage, wall), split)| {
                let (counted, carried) = split.share(usage.own[index].cpu_ns + track.carried);
                track.carried = carried;
                (Totals { cpu_ns: counted, ..usage.own[index] }, *wall)
            });
            let args = counter_args(own_rss(reading), used);
            self.events.push(json!({ "ph": "C", "name": track.name, "pid": 1, "tid": 4, "ts": ts, "args": args }));
        }
    }

    // Takes the last readings; spans can still be added until finish() writes the profile.
    pub fn stop(&mut self) {
        if self.stopped.is_some() {
            return;
        }
        // Without a reading at the stop, whatever ran since the last periodic sample would be missing from the totals.
        self.measure(Instant::now(), Point::Stop);
        if let Some(exited) = self.exited_at {
            self.stats.wall += usage::clock().saturating_sub(exited) as f64 / 1e9;
        }
        self.stopped = Some(Instant::now());
    }

    pub fn finish(mut self, mut summary: Value) -> Result<(String, Value), String> {
        self.stop();
        if let Some(program) = self.stats.summary() {
            summary["program"] = program;
        }
        if let Some(mut terminal) = self.terminal.stats.summary() {
            let ms = |d: Duration| round(d.as_secs_f64() * 1000.0, 1);
            terminal["output_batches"] = json!(self.terminal.batches);
            terminal["output_ms"] = json!(ms(self.terminal.output));
            terminal["parse_ms"] = json!(ms(self.terminal.parse));
            summary["terminal"] = terminal;
        }
        // A close renders the videos' last frames after the stop; the profile lasts until they end.
        let last = self.events.iter().filter_map(|e| Some(e["ts"].as_f64()? + e["dur"].as_f64().unwrap_or(0.0))).fold(0.0, f64::max) / 1000.0;
        let duration = last.max(self.stopped.unwrap_or_else(Instant::now).duration_since(self.started).as_secs_f64() * 1000.0);
        let document = json!({
            "traceEvents": self.events,
            "displayTimeUnit": "ms",
            "metadata": {
                "generator": "testingterm",
                "startEpochMs": self.epoch_ms,
                "durationMs": duration,
                "summary": summary,
                // fixme: placeholder copy
                "glossary": {
                    "file": "A testingterm profile in Chrome trace event format; open it at https://ui.perfetto.dev or chrome://tracing. ts and dur are microseconds since the profile started.",
                    "actions": "Input sent to the program (keys, typing, mouse) and waits, with how long each wait took.",
                    "program output": "Each chunk of bytes the program wrote, as an output span lasting as long as the terminal took to take it in: parse_ms is the time in the VT parser (libghostty), which also decodes and stores kitty graphics images; the rest is testingterm's own work on it: updating its copy of the screen, checking waits, answering queries.",
                    "rendering": "Screenshots and pixel reads, with the time to render them, and the screen snapshots handed to the video renderer. Nothing renders unless a screenshot, pixel read or recording asks for it (a headed window also draws, untimed, on the terminal track).",
                    "video rendering": "Each video frame testingterm rendered while a recording ran, on the video render thread.",
                    "process": "The program track sums the program's whole process tree (the process testingterm started and all its descendants), read every 50ms, when the profile starts and stops, and when the program exits: cpu_percent, rss_mb, including children reaped between samples, and on macOS interrupt_wakeups_per_s, pkg_idle_wakeups_per_s and, on Apple silicon, energy_mw (milliwatts). Tracks named like \"node (pid 123)\" show each process's own usage, without the children it reaped, for up to 32 processes. The terminal track is the terminal itself: this terminal's testingterm-engine process, its own usage only (not the program it reaps), read at the same moments: parsing the program's output, testingterm's screen reads, and any screenshots, recording and video encoding."
                }
            }
        });
        if let Some(dir) = std::path::Path::new(&self.path).parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&self.path, serde_json::to_vec(&document).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", self.path))?;
        Ok((self.path, document["metadata"]["summary"].clone()))
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn program_events(profile: &Profile) -> Vec<Value> {
        profile.events.iter().filter(|e| e["name"] == "program").map(|e| e["args"].clone()).collect()
    }

    #[test]
    fn after_the_exit_one_zero_sample_is_written_and_the_time_counts_as_idle() {
        let mut profile = Profile::start("/dev/null", Program::new(Some(std::process::id())), false);
        let start = Instant::now();
        std::thread::sleep(Duration::from_millis(60));
        profile.sample(start + Duration::from_millis(60));
        let busy = profile.stats.wall;
        assert!(busy > 0.0);
        profile.program_exited();
        std::thread::sleep(Duration::from_millis(100));
        profile.sample(start + Duration::from_millis(200));
        let program = program_events(&profile);
        assert_eq!(program.len(), 3);
        assert!(program[1]["rss_mb"].as_f64().unwrap() > 0.0);
        assert_eq!((program[2]["rss_mb"].as_f64(), program[2]["cpu_percent"].as_f64()), (Some(0.0), Some(0.0)));
        let (_, summary) = profile.finish(json!({})).unwrap();
        let program = &summary["program"];
        assert_eq!(program["samples"], 2);
        assert!(program["rss_mb"].as_f64().unwrap() < program["max_rss_mb"].as_f64().unwrap(), "{program}");
    }

    #[test]
    fn the_profile_reads_the_tree_when_it_starts_and_when_it_stops() {
        let profile = Profile::start("/dev/null", Program::new(Some(std::process::id())), false);
        assert_eq!(profile.stats.samples, 1);
        let cpu = || usage::read(std::process::id(), 0).unwrap().own.cpu_ns;
        let begin = cpu();
        while cpu() - begin < 40_000_000 {}
        let (_, summary) = profile.finish(json!({})).unwrap();
        let program = &summary["program"];
        assert_eq!(program["samples"], 2);
        assert!(program["cpu_percent"].as_f64().unwrap() > 10.0, "{program}");
    }

    // A shell that spins its CPU, the CPU it used before the profile started, and a profile of it.
    fn spinner() -> (u32, u64, Program, Profile) {
        // Not sh: on macOS it replaces itself with bash, and its memory reads as 0 for a moment.
        let child = std::process::Command::new("bash").args(["-c", "i=0; while [ $i -lt 100000 ]; do i=$((i+1)); done"]).spawn().unwrap();
        // Started once the shell has loaded, so the first reading shows its memory.
        let deadline = Instant::now() + Duration::from_secs(5);
        while usage::read(child.id(), 0).is_none_or(|r| r.rss < 256 * 1024) && Instant::now() < deadline {}
        let program = Program::new(Some(child.id()));
        let before = usage::read(child.id(), 0).unwrap().own.cpu_ns;
        let profile = Profile::start("/dev/null", program.clone(), false);
        (child.id(), before, program, profile)
    }

    #[test]
    fn a_program_that_exits_between_samples_is_counted_up_to_its_exit() {
        let (pid, before, program, mut profile) = spinner();
        program.read_at_exit();
        profile.program_exited();
        let mut status = 0;
        let mut rusage: libc::rusage = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { libc::wait4(pid as i32, &mut status, 0, &mut rusage) }, pid as i32);
        let nanos = |t: libc::timeval| t.tv_sec as u64 * 1_000_000_000 + t.tv_usec as u64 * 1_000;
        let truth = nanos(rusage.ru_utime) + nanos(rusage.ru_stime) - before;
        let counted = profile.stats.used.cpu_ns;
        // Linux counts CPU in 10ms ticks; wait4 doesn't.
        let slack = if cfg!(target_os = "linux") { 12_000_000 } else { 2_000_000 };
        assert!(truth > 20_000_000, "the child only used {truth}ns");
        assert!(counted + slack >= truth && counted <= truth + slack, "counted {counted}ns, wait4 says {truth}ns");
        assert_eq!(profile.stats.samples, 2);
        let program = program_events(&profile);
        assert!(program[0]["rss_mb"].as_f64().unwrap() > 0.0);
        assert_eq!(program[1]["rss_mb"], program[0]["rss_mb"], "the interval up to the exit holds the last sample's memory");
        assert_eq!(program[2]["rss_mb"], 0.0);
    }

    #[test]
    fn a_profile_stopped_before_the_exit_is_handled_ends_at_the_exit_reading() {
        let (pid, _, program, profile) = spinner();
        program.read_at_exit();
        let (_, summary) = profile.finish(json!({})).unwrap();
        unsafe { libc::waitpid(pid as i32, std::ptr::null_mut(), 0) };
        let program = &summary["program"];
        assert_eq!(program["samples"], 2);
        assert!(program["cpu_percent"].as_f64().unwrap() > 10.0 && program["rss_mb"].as_f64().unwrap() > 0.0, "{program}");
    }

    #[test]
    fn a_sample_after_the_exit_reading_ends_the_program_there() {
        let (pid, _, program, mut profile) = spinner();
        program.read_at_exit();
        // Not reaped yet, so the program could still be read, but the exit reading is final.
        profile.sample(Instant::now() + Duration::from_millis(60));
        unsafe { libc::waitpid(pid as i32, std::ptr::null_mut(), 0) };
        assert_eq!(profile.stats.samples, 2);
        let tracks: Vec<&Value> = profile.events.iter().filter(|e| e["ph"] == "C" && e["name"] != "program" && e["name"] != "terminal").collect();
        assert_eq!(tracks.last().unwrap()["args"], json!({ "rss_mb": 0.0, "cpu_percent": 0.0 }));
    }

    #[test]
    fn the_exit_ends_every_process_track() {
        let pid = i32::MAX as u32;
        let process = |pid: u32, parent: u32| Reading { pid, parent, started: 1, rss: 1 << 20, ..Reading::default() };
        let mut profile = Profile::start("/dev/null", Program::new(Some(pid)), false);
        profile.record(Instant::now(), 1_000_000_000, &[process(pid, 0), process(pid - 1, pid)], Point::Sample);
        profile.record(Instant::now(), 1_010_000_000, &[process(pid, 0)], Point::Exit);
        profile.mark_exited(None);
        let last = |name: &str| profile.events.iter().rfind(|e| e["ph"] == "C" && e["name"].as_str().is_some_and(|n| n.ends_with(name))).unwrap()["args"].clone();
        for name in [format!("(pid {pid})"), format!("(pid {})", pid - 1)] {
            assert_eq!(last(&name), json!({ "rss_mb": 0.0, "cpu_percent": 0.0 }), "{name}");
        }
    }

    #[test]
    fn cpu_a_sample_could_not_have_used_counts_in_the_next_reading() {
        let pid = i32::MAX as u32;
        let ms = |n: u64| n * 1_000_000;
        let process = |pid: u32, cpu: u64| Reading { pid, started: 1, rss: 1 << 20, own: Totals { cpu_ns: ms(cpu), ..Totals::default() }, ..Reading::default() };
        // Two busy workers on two CPUs, read as Linux does in 10ms ticks: each reads up to 60ms in 50ms, so together they
        // cross what the CPUs could do while neither does alone.
        let tree = |cpu: u64| [process(pid, cpu), Reading { parent: pid, ..process(pid - 1, cpu) }];
        for last in [Point::Sample, Point::Stop, Point::Exit] {
            let mut profile = Profile::start("/dev/null", Program::new(Some(pid)), false);
            profile.cpus = 2.0;
            let at = Instant::now();
            for (step, cpu) in [0, 60, 120, 170, 230].into_iter().enumerate() {
                let step = step as u64;
                profile.record(at + Duration::from_millis(50 * step), ms(1_000 + 50 * step), &tree(cpu), Point::Sample);
            }
            // At the exit the child is gone and the program has reaped it.
            let exit = [Reading { reaped: Totals { cpu_ns: ms(250), ..Totals::default() }, ..process(pid, 250) }];
            let before_exit = tree(250);
            profile.record(at + Duration::from_millis(220), ms(1_220), if last == Point::Exit { &exit } else { &before_exit }, last);
            let percents = |name: &str| profile.events.iter().filter(|e| e["name"] == name).filter_map(|e| e["args"]["cpu_percent"].as_f64()).collect::<Vec<f64>>();
            let (program, worker) = (percents("program"), percents(&format!("? (pid {pid})")));
            assert_eq!((&program[..4], &worker[..4]), (&[200.0; 4][..], &[100.0; 4][..]));
            // The last 20ms read 40ms and takes the 60ms carried, unless it is a periodic sample too.
            let expected = if last == Point::Sample { (200.0, 100.0, ms(440)) } else { (500.0, 250.0, ms(500)) };
            assert_eq!((program[4], worker[4], profile.stats.used.cpu_ns), expected, "{last:?}");
        }
    }

    #[test]
    fn at_most_one_interval_of_every_cpu_is_carried() {
        let pid = i32::MAX as u32;
        let ms = |n: u64| n * 1_000_000;
        let root = |cpu: u64| [Reading { pid, started: 1, rss: 1 << 20, own: Totals { cpu_ns: ms(cpu), ..Totals::default() }, ..Reading::default() }];
        let mut profile = Profile::start("/dev/null", Program::new(Some(pid)), false);
        // The program uses two CPUs where the profile thinks there is one, so every sample reads twice what it can count.
        profile.cpus = 1.0;
        let at = Instant::now();
        for step in 0..=10 {
            profile.record(at + Duration::from_millis(50 * step), ms(1_000 + 50 * step), &root(100 * step), Point::Sample);
        }
        assert_eq!((profile.stats.used.cpu_ns, profile.carried), (ms(500), ms(50)));
        profile.record(at + Duration::from_millis(510), ms(1_510), &root(1_020), Point::Stop);
        assert_eq!(profile.stats.used.cpu_ns, ms(570));
    }

    #[test]
    fn a_reaped_program_is_never_sampled_even_before_its_exit_is_handled() {
        let program = Program::new(Some(std::process::id()));
        program.set_reaped();
        let mut profile = Profile::start("/dev/null", program.clone(), false);
        assert_eq!(program.live_pid(), None);
        profile.sample(Instant::now());
        assert_eq!((profile.stats.samples, profile.measured), (0, None));
    }

    #[test]
    fn unreadable_or_reused_program_pids_skip_the_sample() {
        let mut profile = Profile::start("/dev/null", Program::new(Some(i32::MAX as u32)), false);
        profile.sample(Instant::now());
        assert_eq!((profile.stats.samples, profile.measured), (0, None));

        let mut profile = Profile::start("/dev/null", Program::new(Some(std::process::id())), false);
        let measured = profile.measured;
        profile.root_started = Some(1);
        profile.sample(Instant::now() + Duration::from_millis(60));
        assert_eq!((profile.stats.samples, profile.measured), (1, measured));
        assert_eq!(program_events(&profile).len(), 1);
    }

    fn terminal_events(profile: &Profile) -> Vec<Value> {
        profile.events.iter().filter(|e| e["name"] == "terminal").map(|e| e["args"].clone()).collect()
    }

    #[test]
    fn the_terminal_is_read_with_the_program_and_after_it_exits() {
        let mut profile = Profile::start("/dev/null", Program::new(Some(i32::MAX as u32)), false);
        let start = Instant::now();
        let cpu = || usage::read(std::process::id(), 0).unwrap().own.cpu_ns;
        let begin = cpu();
        while cpu() - begin < 40_000_000 {}
        profile.sample(start + Duration::from_millis(60));
        profile.mark_exited(None);
        assert_eq!(profile.next_sample(), start + Duration::from_millis(110));
        profile.sample(start + Duration::from_millis(120));
        let terminal = terminal_events(&profile);
        assert_eq!(terminal.len(), 3);
        assert!(terminal[0]["rss_mb"].as_f64().unwrap() > 0.0 && terminal[0].get("cpu_percent").is_none(), "{}", terminal[0]);
        assert!(terminal[1]["cpu_percent"].as_f64().unwrap() > 10.0, "{}", terminal[1]);
        let (_, summary) = profile.finish(json!({})).unwrap();
        let terminal = &summary["terminal"];
        assert_eq!(terminal["samples"], 4);
        assert!(terminal["cpu_percent"].as_f64().unwrap() > 0.0 && terminal["max_rss_mb"].as_f64().unwrap() > 0.0, "{terminal}");
        assert_eq!((&terminal["output_batches"], &terminal["output_ms"], &terminal["parse_ms"]), (&json!(0), &json!(0.0), &json!(0.0)));
        assert!(summary.get("program").is_none());
    }

    #[test]
    fn terminal_cpu_a_sample_could_not_have_used_counts_in_the_next_reading() {
        let ms = |n: u64| n * 1_000_000;
        let engine = |cpu: u64| Reading { pid: 1, started: 1, rss: 1 << 20, own: Totals { cpu_ns: ms(cpu), ..Totals::default() }, reaped: Totals { cpu_ns: ms(10 * cpu), ..Totals::default() }, ..Reading::default() };
        let mut profile = Profile::start("/dev/null", Program::new(None), false);
        profile.terminal = Engine { pid: 1, previous: None, carried: 0, stats: Stats::default(), batches: 0, output: Duration::ZERO, parse: Duration::ZERO };
        profile.cpus = 1.0;
        let at = Instant::now();
        // Two busy threads on what the profile thinks is one CPU; what the engine reaped (the program) never counts.
        for step in 0..=4 {
            profile.record_terminal(at + Duration::from_millis(50 * step), ms(1_000 + 50 * step), &engine(100 * step), Point::Sample);
        }
        assert_eq!((profile.terminal.stats.used.cpu_ns, profile.terminal.carried), (ms(200), ms(50)));
        let percents: Vec<f64> = terminal_events(&profile).iter().filter_map(|e| e["cpu_percent"].as_f64()).collect();
        assert_eq!(percents, [100.0; 4]);
        profile.record_terminal(at + Duration::from_millis(210), ms(1_210), &engine(420), Point::Stop);
        assert_eq!(profile.terminal.stats.used.cpu_ns, ms(270));
    }

    #[test]
    fn output_batches_are_spans_with_their_parse_time() {
        let mut profile = Profile::start("/dev/null", Program::new(None), false);
        let started = Instant::now();
        std::thread::sleep(Duration::from_millis(5));
        profile.output(10, started, Duration::from_micros(1_500));
        profile.output(5, Instant::now(), Duration::from_micros(500));
        let spans: Vec<&Value> = profile.events.iter().filter(|e| e["name"] == "output").collect();
        assert_eq!(spans.len(), 2);
        assert_eq!((&spans[0]["ph"], &spans[0]["tid"], &spans[0]["args"]), (&json!("X"), &json!(2), &json!({ "bytes": 10, "parse_ms": 1.5 })));
        assert!(spans[0]["dur"].as_f64().unwrap() >= 5_000.0);
        let (_, summary) = profile.finish(json!({})).unwrap();
        let terminal = &summary["terminal"];
        assert_eq!((&terminal["output_batches"], &terminal["parse_ms"]), (&json!(2), &json!(2.0)));
        assert!(terminal["output_ms"].as_f64().unwrap() >= 5.0, "{terminal}");
    }

    #[test]
    fn video_frames_timed_for_another_profile_are_left_out() {
        let earlier = Profile::start("/dev/null", Program::new(None), false);
        let mut profile = Profile::start("/dev/null", Program::new(None), false);
        profile.video_frame(earlier.id, Instant::now(), Instant::now());
        profile.video_frame(profile.id, Instant::now(), Instant::now());
        let frames: Vec<&Value> = profile.events.iter().filter(|e| e["name"] == "video frame").collect();
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0]["tid"], 5);
    }
}
