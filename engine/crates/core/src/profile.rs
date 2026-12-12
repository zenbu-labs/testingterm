use std::collections::HashMap;
use std::time::Instant;

use serde_json::{json, Value};

use crate::pty::Program;
use crate::usage::{self, Reading, Totals, Tracker};

const MAX_PROCESS_SERIES: usize = 32;
const INTERVAL: std::time::Duration = std::time::Duration::from_millis(50);

pub struct Profile {
    pub path: String,
    started: Instant,
    epoch_ms: f64,
    events: Vec<Value>,
    program: Program,
    exited_at: Option<u64>,
    root_started: Option<u64>,
    cpus: f64,
    tracks: HashMap<(u32, u64), String>,
    last_sample: Option<Instant>,
    measured: Option<u64>,
    tracker: Tracker,
    stats: Stats,
    output_bytes: u64,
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
            stats: Stats::default(),
            output_bytes: 0,
        };
        for (tid, name) in [(1, "actions"), (2, "program output"), (3, "rendering"), (4, "process")] {
            profile.events.push(json!({ "ph": "M", "name": "thread_name", "pid": 1, "tid": tid, "args": { "name": name } }));
        }
        profile.events.push(json!({ "ph": "M", "name": "process_name", "pid": 1, "args": { "name": "testingterm" } }));
        if exited {
            profile.program_exited();
        } else {
            profile.measure(Instant::now());
        }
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

    pub fn instant(&mut self, tid: u32, name: &str, args: Value) {
        let ts = self.us(Instant::now());
        self.events.push(json!({ "ph": "i", "s": "t", "name": name, "pid": 1, "tid": tid, "ts": ts, "args": args }));
    }

    pub fn output(&mut self, bytes: usize) {
        self.output_bytes += bytes as u64;
        let ts = self.us(Instant::now());
        self.events.push(json!({ "ph": "i", "s": "t", "name": "output", "pid": 1, "tid": 2, "ts": ts, "args": { "bytes": bytes } }));
        self.events.push(json!({ "ph": "C", "name": "output bytes", "pid": 1, "ts": ts, "args": { "total": self.output_bytes } }));
    }

    pub fn next_sample(&self) -> Option<Instant> {
        if !self.program.has_pid() || self.exited_at.is_some() {
            return None;
        }
        Some(self.last_sample.map_or(self.started, |t| t + INTERVAL))
    }

    // The time between the last reading and the exit isn't averaged in; from the exit on, the program uses nothing.
    pub fn program_exited(&mut self) {
        if !self.program.has_pid() || self.exited_at.is_some() {
            return;
        }
        self.exited_at = Some(usage::clock());
        let ts = self.us(Instant::now());
        self.events.push(json!({ "ph": "C", "name": "program", "pid": 1, "tid": 4, "ts": ts, "args": { "rss_mb": 0.0, "cpu_percent": 0.0 } }));
    }

    pub fn sample(&mut self, now: Instant) {
        if self.last_sample.is_none_or(|t| now.duration_since(t) >= INTERVAL) {
            self.measure(now);
        }
    }

    fn measure(&mut self, now: Instant) {
        let Some(pid) = self.program.live_pid() else { return };
        if self.exited_at.is_some() {
            return;
        }
        self.last_sample = Some(now);
        let clock = usage::clock();
        let readings: Vec<Reading> = usage::tree(pid).into_iter().filter_map(|(pid, parent)| usage::read(pid, parent)).collect();
        // Nothing readable, or the pid was reused before the exit reached us: skip rather than record the gap as idle.
        let Some(root) = readings.first().filter(|r| r.pid == pid).map(|r| r.started) else { return };
        if *self.root_started.get_or_insert(root) != root {
            return;
        }
        let wall = self.measured.map(|at| clock.saturating_sub(at) as f64 / 1e9).filter(|wall| *wall > 0.0);
        self.measured = Some(clock);
        let usage = self.tracker.advance(clock, &readings, |r| usage::read(r.pid, r.parent).is_some_and(|now| now.started == r.started)).zip(wall);
        let possible = |wall: f64| (self.cpus * wall * 1e9) as u64;
        let clamp = |mut used: Totals, wall: f64| {
            used.cpu_ns = used.cpu_ns.min(possible(wall));
            (used, wall)
        };
        let total = usage.as_ref().map(|(usage, wall)| clamp(usage.tree, *wall));
        let rss: u64 = readings.iter().map(|r| r.rss).sum();
        self.stats.samples += 1;
        self.stats.rss_sum += rss;
        self.stats.rss_max = self.stats.rss_max.max(rss);
        if let Some((used, wall)) = total {
            self.stats.used = self.stats.used.add(used);
            self.stats.wall += wall;
            self.stats.rss_seconds += rss as f64 * wall;
        }
        let ts = self.us(now);
        self.events.push(json!({ "ph": "C", "name": "program", "pid": 1, "tid": 4, "ts": ts, "args": counter_args(rss, total) }));
        self.tracks.retain(|(pid, started), _| readings.iter().any(|r| r.pid == *pid && r.started == *started));
        // Processes that already have a track keep it before new ones get one, so the set doesn't flicker at the cap.
        let mut shown: Vec<usize> = (0..readings.len()).filter(|i| self.tracks.contains_key(&(readings[*i].pid, readings[*i].started))).collect();
        for (index, reading) in readings.iter().enumerate() {
            if shown.len() >= MAX_PROCESS_SERIES {
                break;
            }
            if let std::collections::hash_map::Entry::Vacant(slot) = self.tracks.entry((reading.pid, reading.started)) {
                // Named once per process, so one that execs keeps its track.
                slot.insert(format!("{} (pid {})", usage::name(reading.pid), reading.pid));
                shown.push(index);
            }
        }
        shown.sort_unstable();
        for index in shown {
            let reading = &readings[index];
            let name = self.tracks[&(reading.pid, reading.started)].clone();
            let args = counter_args(reading.rss, usage.as_ref().map(|(usage, wall)| clamp(usage.own[index], *wall)));
            self.events.push(json!({ "ph": "C", "name": name, "pid": 1, "tid": 4, "ts": ts, "args": args }));
        }
    }

    fn program_summary(&self) -> Option<Value> {
        let stats = &self.stats;
        if stats.samples == 0 {
            return None;
        }
        let rss = if stats.wall > 0.0 { stats.rss_seconds / stats.wall } else { stats.rss_sum as f64 / stats.samples as f64 };
        let mut summary = json!({
            "samples": stats.samples,
            "rss_mb": megabytes(rss),
            "max_rss_mb": megabytes(stats.rss_max as f64),
        });
        if stats.wall > 0.0 {
            add_rates(&mut summary, stats.used, stats.wall);
        }
        Some(summary)
    }

    pub fn finish(mut self, mut summary: Value) -> Result<(String, Value), String> {
        // Without a reading at the stop, whatever ran since the last periodic sample would be missing from the totals.
        self.measure(Instant::now());
        if let Some(exited) = self.exited_at {
            self.stats.wall += usage::clock().saturating_sub(exited) as f64 / 1e9;
        }
        if let Some(program) = self.program_summary() {
            summary["program"] = program;
        }
        let document = json!({
            "traceEvents": self.events,
            "displayTimeUnit": "ms",
            "metadata": {
                "generator": "testingterm",
                "startEpochMs": self.epoch_ms,
                "durationMs": self.started.elapsed().as_secs_f64() * 1000.0,
                "summary": summary,
                // fixme: placeholder copy
                "glossary": {
                    "file": "A testingterm profile in Chrome trace event format; open it at https://ui.perfetto.dev or chrome://tracing. ts and dur are microseconds since the profile started.",
                    "actions": "Input sent to the program (keys, typing, mouse) and waits, with how long each wait took.",
                    "program output": "Each chunk of bytes the program wrote to the terminal.",
                    "rendering": "Screenshots and video frames testingterm rendered, with render time.",
                    "process": "The program track sums the program's whole process tree (the process testingterm started and all its descendants), read every 50ms and when the profile starts and stops: cpu_percent, rss_mb, including children reaped between samples, and on macOS interrupt_wakeups_per_s, pkg_idle_wakeups_per_s and, on Apple silicon, energy_mw (milliwatts). Tracks named like \"node (pid 123)\" show each process's own usage, without the children it reaped, for up to 32 processes."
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
        assert_eq!(profile.next_sample(), None);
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
}
