use std::time::Instant;

use serde_json::{json, Value};

pub struct Profile {
    pub path: String,
    started: Instant,
    epoch_ms: f64,
    events: Vec<Value>,
    pid: Option<u32>,
    last_sample: Option<Instant>,
    last_cpu: Option<(Instant, f64)>,
    output_bytes: u64,
}

fn now_epoch_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64() * 1000.0).unwrap_or(0.0)
}

impl Profile {
    pub fn start(path: &str, pid: Option<u32>) -> Profile {
        let mut profile = Profile {
            path: path.to_string(),
            started: Instant::now(),
            epoch_ms: now_epoch_ms(),
            events: Vec::new(),
            pid,
            last_sample: None,
            last_cpu: None,
            output_bytes: 0,
        };
        for (tid, name) in [(1, "actions"), (2, "program output"), (3, "rendering"), (4, "process")] {
            profile.events.push(json!({ "ph": "M", "name": "thread_name", "pid": 1, "tid": tid, "args": { "name": name } }));
        }
        profile.events.push(json!({ "ph": "M", "name": "process_name", "pid": 1, "args": { "name": "testingterm" } }));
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
        self.pid?;
        Some(self.last_sample.map_or(self.started, |t| t + std::time::Duration::from_millis(50)))
    }

    pub fn sample(&mut self, now: Instant) {
        let Some(pid) = self.pid else { return };
        if self.last_sample.is_some_and(|t| now.duration_since(t).as_millis() < 50) {
            return;
        }
        self.last_sample = Some(now);
        let Some((cpu_seconds, rss)) = process_usage(pid) else { return };
        let ts = self.us(now);
        let mut args = json!({ "rss_mb": (rss as f64 / 1_048_576.0 * 10.0).round() / 10.0 });
        if let Some((at, previous)) = self.last_cpu {
            let wall = now.duration_since(at).as_secs_f64();
            if wall > 0.0 {
                args["cpu_percent"] = json!(((cpu_seconds - previous) / wall * 1000.0).round() / 10.0);
            }
        }
        self.last_cpu = Some((now, cpu_seconds));
        self.events.push(json!({ "ph": "C", "name": "program", "pid": 1, "tid": 4, "ts": ts, "args": args }));
    }

    pub fn finish(self, summary: Value) -> Result<String, String> {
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
                    "process": "CPU percent and resident memory of the program, sampled every 50ms."
                }
            }
        });
        if let Some(dir) = std::path::Path::new(&self.path).parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&self.path, serde_json::to_vec(&document).map_err(|e| e.to_string())?).map_err(|e| format!("{}: {e}", self.path))?;
        Ok(self.path)
    }
}

#[cfg(target_os = "macos")]
fn process_usage(pid: u32) -> Option<(f64, u64)> {
    #[repr(C)]
    #[derive(Default)]
    struct TaskInfo {
        virtual_size: u64,
        resident_size: u64,
        total_user: u64,
        total_system: u64,
        threads_user: u64,
        threads_system: u64,
        policy: i32,
        faults: i32,
        pageins: i32,
        cow_faults: i32,
        messages_sent: i32,
        messages_received: i32,
        syscalls_mach: i32,
        syscalls_unix: i32,
        csw: i32,
        threadnum: i32,
        numrunning: i32,
        priority: i32,
    }
    extern "C" {
        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut libc::c_void, size: i32) -> i32;
        fn mach_timebase_info(info: *mut [u32; 2]) -> i32;
    }
    let mut info = TaskInfo::default();
    let size = std::mem::size_of::<TaskInfo>() as i32;
    let read = unsafe { proc_pidinfo(pid as i32, 4, 0, (&mut info as *mut TaskInfo).cast(), size) };
    if read != size {
        return None;
    }
    let mut timebase = [0u32; 2];
    unsafe { mach_timebase_info(&mut timebase) };
    let ratio = if timebase[1] == 0 { 1.0 } else { timebase[0] as f64 / timebase[1] as f64 };
    let nanos = (info.total_user + info.total_system) as f64 * ratio;
    Some((nanos / 1e9, info.resident_size))
}

#[cfg(not(target_os = "macos"))]
fn process_usage(pid: u32) -> Option<(f64, u64)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) } as f64;
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    let rss_pages: u64 = fields.get(21)?.parse().ok()?;
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
    Some(((utime + stime) / ticks.max(1.0), rss_pages * page))
}
