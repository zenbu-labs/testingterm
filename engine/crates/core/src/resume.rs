use std::collections::{HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde_json::{json, Value};

pub const PREFIX: &[u8] = b"\x1b]7577;";
pub const MAX_REPORT_BYTES: usize = 64 * 1024;
pub const MAX_ARGV: usize = 1024;
pub const TIME_WINDOW: u64 = 60;
const MAX_LOG: usize = 1000;
const IMPLEMENTED: [&str; 7] = ["pid", "time", "mac", "argv", "cwd", "clear", "need"];
const TOKEN_CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub enum Received {
    Whole(Vec<u8>),
    CutOff,
    TooLong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PidStatus {
    Running,
    Gone,
    OtherUser,
}

pub trait Host {
    fn now(&self) -> u64;
    fn pid_status(&self, pid: i32) -> PidStatus;
    fn process_cwd(&self, pid: i32) -> Option<String>;
}

pub struct System;

impl Host for System {
    fn now(&self) -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
    }

    fn pid_status(&self, pid: i32) -> PidStatus {
        if unsafe { libc::kill(pid, 0) } == 0 {
            // kill() succeeds on a process that exited but was not reaped yet.
            return if zombie(pid) { PidStatus::Gone } else { PidStatus::Running };
        }
        match std::io::Error::last_os_error().raw_os_error() {
            Some(libc::EPERM) => PidStatus::OtherUser,
            _ => PidStatus::Gone,
        }
    }

    #[cfg(target_os = "macos")]
    fn process_cwd(&self, pid: i32) -> Option<String> {
        let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
        let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, (&mut info as *mut libc::proc_vnodepathinfo).cast(), size) };
        if read != size {
            return None;
        }
        let path = unsafe { std::ffi::CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast()) };
        path.to_str().ok().filter(|p| p.starts_with('/')).map(str::to_string)
    }

    #[cfg(not(target_os = "macos"))]
    fn process_cwd(&self, pid: i32) -> Option<String> {
        std::fs::read_link(format!("/proc/{pid}/cwd")).ok()?.to_str().map(str::to_string)
    }
}

#[cfg(target_os = "macos")]
fn zombie(pid: i32) -> bool {
    // proc_pidinfo fails for zombies, so read struct kinfo_proc (648 bytes on 64-bit macOS) whose kp_proc.p_stat is at byte 36.
    let mut info = [0u8; 648];
    let mut size = info.len();
    let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_PID, pid];
    let read = unsafe { libc::sysctl(mib.as_mut_ptr(), 4, info.as_mut_ptr().cast(), &mut size, std::ptr::null_mut(), 0) };
    read == 0 && size == info.len() && info[36] as u32 == libc::SZOMB
}

#[cfg(not(target_os = "macos"))]
fn zombie(pid: i32) -> bool {
    let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
        return false;
    };
    stat.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('Z'))
}

pub fn valid_token(token: &str) -> bool {
    (22..=64).contains(&token.len()) && token.bytes().all(|b| TOKEN_CHARS.contains(&b))
}

pub fn new_token() -> Result<String, String> {
    use std::io::Read;
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)).map_err(|e| e.to_string())?;
    // 256 is a multiple of 64, so masking keeps every character equally likely.
    Ok(bytes.iter().map(|b| TOKEN_CHARS[(b & 63) as usize] as char).collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub pid: i32,
    pub time: u64,
    pub argv: Vec<String>,
    pub cwd: Option<String>,
}

impl Record {
    fn json(&self) -> Value {
        json!({ "pid": self.pid, "time": self.time, "argv": self.argv, "cwd": self.cwd })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    Cleared,
    Rejected,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub verdict: Verdict,
    pub reason: Option<String>,
    pub pid: Option<u64>,
    pub time: Option<u64>,
    pub argv: Option<Vec<String>>,
    pub cwd: Option<String>,
}

impl Report {
    fn new() -> Report {
        Report { verdict: Verdict::Ignored, reason: None, pid: None, time: None, argv: None, cwd: None }
    }

    fn json(&self) -> Value {
        let verdict = match self.verdict {
            Verdict::Accepted => "accepted",
            Verdict::Cleared => "cleared",
            Verdict::Rejected => "rejected",
            Verdict::Ignored => "ignored",
        };
        let mut value = json!({ "verdict": verdict });
        if let Some(reason) = &self.reason {
            value["reason"] = json!(reason);
        }
        if let Some(pid) = self.pid {
            value["pid"] = json!(pid);
        }
        if let Some(time) = self.time {
            value["time"] = json!(time);
        }
        if let Some(argv) = &self.argv {
            value["argv"] = json!(argv);
        }
        if let Some(cwd) = &self.cwd {
            value["cwd"] = json!(cwd);
        }
        value
    }
}

enum Effect {
    None,
    Accept(Record),
    Clear(i32, u64),
    Reject(Option<i32>),
}

pub struct Resume {
    token: String,
    record: Option<Record>,
    last_accepted: HashMap<i32, u64>,
    reports: VecDeque<Report>,
}

fn is_number(value: &[u8]) -> bool {
    value.first().is_some_and(|b| (b'1'..=b'9').contains(b)) && value.iter().all(u8::is_ascii_digit)
}

fn number(value: &[u8]) -> Option<u64> {
    std::str::from_utf8(value).ok()?.parse().ok()
}

fn shown(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out: String = text.chars().take(48).flat_map(char::escape_debug).collect();
    if text.chars().count() > 48 {
        out.push('…');
    }
    out
}

fn has_control(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}'))
}

fn decode(value: &[u8], what: &str) -> Result<String, String> {
    let engine = if value.contains(&b'=') { &base64::engine::general_purpose::STANDARD } else { &base64::engine::general_purpose::STANDARD_NO_PAD };
    // fixme: placeholder copy
    let bytes = engine.decode(value).map_err(|_| format!("{what} is not valid base64: {}", shown(value)))?;
    // fixme: placeholder copy
    let text = String::from_utf8(bytes).map_err(|_| format!("{what} is not valid UTF-8"))?;
    if has_control(&text) {
        // fixme: placeholder copy
        return Err(format!("{what} contains a control character: {}", shown(text.as_bytes())));
    }
    Ok(text)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl Resume {
    pub fn new(token: String) -> Resume {
        Resume { token, record: None, last_accepted: HashMap::new(), reports: VecDeque::new() }
    }

    pub fn has_record(&self) -> bool {
        self.record.is_some()
    }

    pub fn record(&self) -> Option<&Record> {
        self.record.as_ref()
    }

    pub fn reports(&self) -> &VecDeque<Report> {
        &self.reports
    }

    pub fn json(&self) -> Value {
        json!({
            "record": self.record.as_ref().map(Record::json),
            "reports": self.reports.iter().map(Report::json).collect::<Vec<_>>(),
        })
    }

    pub fn owner_exited(&mut self, pid: i32) {
        if self.record.as_ref().is_some_and(|r| r.pid == pid) {
            self.record = None;
        }
    }

    pub fn check_owner(&mut self, host: &dyn Host) {
        if self.record.as_ref().is_some_and(|r| host.pid_status(r.pid) != PidStatus::Running) {
            self.record = None;
        }
    }

    pub fn receive(&mut self, received: Received, host: &dyn Host) {
        let (report, effect) = match received {
            Received::Whole(body) => self.evaluate(&body, host),
            // fixme: placeholder copy
            Received::CutOff => (Report { reason: Some("the report was cut off before its end".into()), ..Report::new() }, Effect::None),
            // fixme: placeholder copy
            Received::TooLong => (Report { reason: Some(format!("the report is longer than {MAX_REPORT_BYTES} bytes")), ..Report::new() }, Effect::None),
        };
        match effect {
            Effect::None => {}
            Effect::Accept(record) => {
                self.last_accepted.insert(record.pid, record.time);
                self.record = Some(record);
            }
            Effect::Clear(pid, time) => {
                self.last_accepted.insert(pid, time);
                self.owner_exited(pid);
            }
            Effect::Reject(owner) => {
                if let Some(pid) = owner {
                    self.owner_exited(pid);
                }
            }
        }
        if self.reports.len() == MAX_LOG {
            self.reports.pop_front();
        }
        self.reports.push_back(report);
    }

    fn evaluate(&self, body: &[u8], host: &dyn Host) -> (Report, Effect) {
        let mut report = Report::new();
        let ignore = |mut report: Report, reason: String| {
            report.verdict = Verdict::Ignored;
            report.reason = Some(reason);
            (report, Effect::None)
        };
        if body == b"?" {
            // fixme: placeholder copy
            return ignore(report, "a body of ? is reserved".into());
        }
        let Some((signed, mac)) = split_mac(body) else {
            let named = body.starts_with(b"mac=") || body.windows(5).any(|w| w == b":mac=");
            // fixme: placeholder copy
            return ignore(report, if named { "the mac is not the last key, or is not 64 lowercase hex characters".into() } else { "there is no mac".into() });
        };
        let mut hashed = Vec::with_capacity(signed.len() + 1 + self.token.len());
        hashed.extend_from_slice(signed);
        hashed.push(b':');
        hashed.extend_from_slice(self.token.as_bytes());
        if !same(hex(&sha256(&hashed)).as_bytes(), mac) {
            // fixme: placeholder copy
            return ignore(report, "mac does not match".into());
        }

        let parts: Vec<&[u8]> = signed.split(|b| *b == b':').collect();
        let values = |key: &[u8]| -> Vec<&[u8]> {
            parts.iter().filter_map(|part| part.strip_prefix(key).and_then(|rest| rest.strip_prefix(b"="))).collect()
        };
        let times = values(b"time");
        if times.is_empty() {
            // fixme: placeholder copy
            return ignore(report, "there is no time".into());
        }
        let now = host.now();
        let mut time = 0;
        for value in &times {
            if !is_number(value) {
                // fixme: placeholder copy
                return ignore(report, format!("time is not a number of seconds: {}", shown(value)));
            }
            let Some(parsed) = number(value) else {
                // fixme: placeholder copy
                return ignore(report, "time is too large".into());
            };
            if parsed.abs_diff(now) > TIME_WINDOW {
                report.time = Some(parsed);
                // fixme: placeholder copy
                return ignore(report, format!("time is {}s from the terminal's clock", parsed.abs_diff(now)));
            }
            time = parsed;
        }
        report.time = Some(time);
        let pids = values(b"pid");
        let pid = match pids.as_slice() {
            [value] if is_number(value) => number(value),
            _ => None,
        };
        report.pid = pid;
        let owner = pid.and_then(|p| i32::try_from(p).ok());
        if let Some(owner) = owner.filter(|o| self.last_accepted.get(o).is_some_and(|last| time < *last)) {
            // fixme: placeholder copy
            return ignore(report, format!("time is earlier than the last accepted report for pid {owner}"));
        }

        match self.check(&parts, &mut report, host) {
            Err(reason) => {
                report.verdict = Verdict::Rejected;
                report.reason = Some(reason);
                (report, Effect::Reject(owner))
            }
            Ok(clear) => {
                let owner = owner.expect("checked");
                if clear {
                    report.verdict = Verdict::Cleared;
                    (report, Effect::Clear(owner, time))
                } else {
                    report.verdict = Verdict::Accepted;
                    let argv = report.argv.clone().unwrap_or_default();
                    let cwd = report.cwd.clone().or_else(|| host.process_cwd(owner));
                    (report, Effect::Accept(Record { pid: owner, time, argv, cwd }))
                }
            }
        }
    }

    fn check(&self, parts: &[&[u8]], report: &mut Report, host: &dyn Host) -> Result<bool, String> {
        let mut pairs: HashMap<&str, &[u8]> = HashMap::new();
        for part in parts {
            let at = part.iter().position(|b| *b == b'=');
            let (key, value) = match at {
                Some(at) => (&part[..at], &part[at + 1..]),
                // fixme: placeholder copy
                None => return Err(format!("malformed pair: {}", shown(part))),
            };
            let key_ok = !key.is_empty() && key.iter().all(u8::is_ascii_lowercase);
            let value_ok = value.iter().all(|b| b.is_ascii_alphanumeric() || b"_.,+/=-".contains(b));
            if !key_ok || !value_ok {
                // fixme: placeholder copy
                return Err(format!("malformed pair: {}", shown(part)));
            }
            let key = std::str::from_utf8(key).expect("ascii");
            if pairs.insert(key, value).is_some() {
                // fixme: placeholder copy
                return Err(format!("key {key} repeats"));
            }
        }
        // fixme: placeholder copy
        let pid = pairs.get("pid").ok_or("there is no pid")?;
        if !is_number(pid) {
            // fixme: placeholder copy
            return Err(format!("pid is not a process id: {}", shown(pid)));
        }
        let owner = report.pid.and_then(|p| i32::try_from(p).ok());
        let Some(owner) = owner else {
            // fixme: placeholder copy
            return Err("pid is too large".into());
        };
        if let Some(need) = pairs.get("need") {
            let names: Vec<&[u8]> = need.split(|b| *b == b',').collect();
            if names.iter().any(|n| n.is_empty() || !n.iter().all(u8::is_ascii_lowercase)) {
                // fixme: placeholder copy
                return Err(format!("need is not a list of key names: {}", shown(need)));
            }
            if let Some(missing) = names.iter().find(|n| !IMPLEMENTED.contains(&std::str::from_utf8(n).unwrap_or_default())) {
                // fixme: placeholder copy
                return Err(format!("need names a key this terminal does not implement: {}", shown(missing)));
            }
        }
        let clear = match pairs.get("clear").copied() {
            Some(b"1") => true,
            // fixme: placeholder copy
            Some(value) => return Err(format!("clear must be 1, not {}", shown(value))),
            None => false,
        };
        match (pairs.get("argv"), clear) {
            // fixme: placeholder copy
            (Some(_), true) => return Err("a report has exactly one of argv and clear".into()),
            // fixme: placeholder copy
            (None, false) => return Err("a report needs argv or clear".into()),
            _ => {}
        }
        if let Some(argv) = pairs.get("argv") {
            let elements: Vec<&[u8]> = argv.split(|b| *b == b',').collect();
            if elements.len() > MAX_ARGV {
                // fixme: placeholder copy
                return Err(format!("argv has {} elements, more than the {MAX_ARGV} this terminal accepts", elements.len()));
            }
            let decoded = elements.iter().enumerate().map(|(i, e)| decode(e, &format!("argv[{i}]"))).collect::<Result<Vec<_>, _>>()?;
            report.argv = Some(decoded.clone());
            let first = &decoded[0];
            if first.is_empty() {
                // fixme: placeholder copy
                return Err("argv[0] is empty".into());
            }
            if !first.starts_with('/') && first.contains('/') {
                // fixme: placeholder copy
                return Err(format!("argv[0] is a relative path: {first}"));
            }
            if first.starts_with('-') {
                // fixme: placeholder copy
                return Err(format!("argv[0] is a command name that starts with -: {first}"));
            }
        }
        if let Some(cwd) = pairs.get("cwd") {
            let cwd = decode(cwd, "cwd")?;
            if !cwd.starts_with('/') {
                // fixme: placeholder copy
                return Err(format!("cwd is a relative path: {cwd}"));
            }
            report.cwd = Some(cwd);
        }
        // A program often clears right before it exits, so its report can arrive after the pid is gone.
        if clear {
            return Ok(true);
        }
        match host.pid_status(owner) {
            PidStatus::Running => Ok(false),
            // fixme: placeholder copy
            PidStatus::Gone => Err(format!("pid {owner} is not running")),
            // fixme: placeholder copy
            PidStatus::OtherUser => Err(format!("pid {owner} belongs to another user")),
        }
    }
}

fn split_mac(body: &[u8]) -> Option<(&[u8], &[u8])> {
    let at = body.len().checked_sub(64 + 5)?;
    let (signed, rest) = body.split_at(at);
    let mac = rest.strip_prefix(b":mac=")?;
    mac.iter().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')).then_some((signed, mac))
}

const K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub fn sha256(data: &[u8]) -> [u8; 32] {
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks_exact(64) {
        let mut w = [0u32; 64];
        for (i, word) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(value);
        }
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const TOKEN: &str = "dummy-token-replace-me";
    const T: u64 = 1795543200;
    const NVIM: &str = "pid=74877:time=1795543200:argv=bnZpbQ==,LVM=,L2hvbWUvdXNlci8ubG9jYWwvc3RhdGUvbnZpbS9zZXNzaW9ucy84ZjJjMWQudmlt:mac=9dbb99bfb856749a87563839d7ce9062818d78cf25909db93f309e0cd3b1909b";
    const CLEAR: &str = "pid=74877:time=1795543200:clear=1:mac=c30603369f98fef581a4098be889175b0c74f0641e49f8b25f4326cb38f97c93";
    const LAZYGIT: &str = "pid=74877:time=1795543200:argv=bGF6eWdpdA==:cwd=L2hvbWUvdXNlci9zcmMvcHJvamVjdA==:mac=35cb909805c380336efd3689a125acc774a9dec8422a1d21492ebec06ca758e1";
    const WRAP: &str = "pid=90412:time=1795543200:argv=cmVzdW1lLXdyYXA=,c3No,ZGV2Ym94:mac=e76149d0ba54a83570ffab0583867dacdfa23928ba9d18604f0badea88b62b65";

    struct Fake {
        now: Cell<u64>,
        status: Cell<PidStatus>,
    }

    impl Host for Fake {
        fn now(&self) -> u64 {
            self.now.get()
        }
        fn pid_status(&self, _: i32) -> PidStatus {
            self.status.get()
        }
        fn process_cwd(&self, pid: i32) -> Option<String> {
            Some(format!("/proc-cwd/{pid}"))
        }
    }

    fn host() -> Fake {
        Fake { now: Cell::new(T), status: Cell::new(PidStatus::Running) }
    }

    fn signed(keys: &str) -> String {
        format!("{keys}:mac={}", hex(&sha256(format!("{keys}:{TOKEN}").as_bytes())))
    }

    fn send(resume: &mut Resume, host: &Fake, body: &str) -> Report {
        resume.receive(Received::Whole(body.as_bytes().to_vec()), host);
        resume.reports().back().unwrap().clone()
    }

    fn verdict(body: &str) -> (Verdict, Option<String>) {
        let report = send(&mut Resume::new(TOKEN.into()), &host(), body);
        (report.verdict, report.reason)
    }

    #[test]
    fn sha256_matches_standard_vectors() {
        assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(hex(&sha256(&[b'a'; 1000])), "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3");
    }

    #[test]
    fn the_spec_examples_have_the_right_macs() {
        assert_eq!(signed("pid=74877:time=1795543200:clear=1"), CLEAR);
        for body in [NVIM, CLEAR, LAZYGIT, WRAP] {
            let (keys, _) = body.rsplit_once(":mac=").unwrap();
            assert_eq!(signed(keys), body);
        }
    }

    #[test]
    fn a_zombie_is_gone() {
        let mut child = std::process::Command::new("/bin/sh").args(["-c", "exit 0"]).spawn().unwrap();
        let pid = child.id() as i32;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while System.pid_status(pid) == PidStatus::Running && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "not reaped yet, so kill(pid, 0) still succeeds");
        assert_eq!(System.pid_status(pid), PidStatus::Gone);
        child.wait().unwrap();
        assert_eq!(System.pid_status(pid), PidStatus::Gone);
        assert_eq!(System.pid_status(std::process::id() as i32), PidStatus::Running);
    }

    #[test]
    fn tokens_are_32_fresh_characters() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| TOKEN_CHARS.contains(&c)));
        assert_ne!(a, b);
        assert!(valid_token(&a) && valid_token(TOKEN));
        assert!(!valid_token("") && !valid_token(&"a".repeat(21)) && !valid_token(&"a".repeat(65)) && !valid_token("has space but long enough ok"));
    }

    #[test]
    fn accepts_the_spec_examples() {
        let host = host();
        let mut resume = Resume::new(TOKEN.into());
        let report = send(&mut resume, &host, NVIM);
        assert_eq!(report.verdict, Verdict::Accepted);
        assert_eq!(report.argv.as_deref(), Some(&["nvim".to_string(), "-S".into(), "/home/user/.local/state/nvim/sessions/8f2c1d.vim".into()][..]));
        assert_eq!(report.cwd, None);
        assert_eq!(resume.record(), Some(&Record { pid: 74877, time: T, argv: report.argv.clone().unwrap(), cwd: Some("/proc-cwd/74877".into()) }));

        let report = send(&mut resume, &host, CLEAR);
        assert_eq!(report.verdict, Verdict::Cleared);
        assert_eq!(resume.record(), None);

        let report = send(&mut resume, &host, LAZYGIT);
        assert_eq!(report.verdict, Verdict::Accepted);
        assert_eq!(resume.record().unwrap().argv, vec!["lazygit"]);
        assert_eq!(resume.record().unwrap().cwd.as_deref(), Some("/home/user/src/project"));

        let report = send(&mut resume, &host, WRAP);
        assert_eq!(report.verdict, Verdict::Accepted);
        assert_eq!(resume.record().unwrap(), &Record { pid: 90412, time: T, argv: vec!["resume-wrap".into(), "ssh".into(), "devbox".into()], cwd: Some("/proc-cwd/90412".into()) });
        assert_eq!(resume.json()["reports"].as_array().unwrap().len(), 4);
    }

    #[test]
    fn the_invalid_reports_table() {
        let zeros = "0".repeat(64);
        let ignored = [
            (format!("pid=74877:time={T}:argv=bnZpbQ==:mac={zeros}"), "mac does not match"),
            (format!("pid=74877:time={T}:argv=bnZpbQ=="), "there is no mac"),
            (format!("mac={}:pid=74877:time={T}:argv=bnZpbQ==", hex(&sha256(format!("pid=74877:time={T}:argv=bnZpbQ==:{TOKEN}").as_bytes()))), "the mac is not the last key, or is not 64 lowercase hex characters"),
            (signed("pid=74877:time=1000000000:argv=bnZpbQ=="), "time is 795543200s from the terminal's clock"),
            (signed("pid=74877:argv=bnZpbQ=="), "there is no time"),
        ];
        for (body, reason) in ignored {
            assert_eq!(verdict(&body), (Verdict::Ignored, Some(reason.to_string())), "{body}");
        }
        let rejected = [
            (signed(&format!("pid=74877:time={T}:argv=Li9ydW4uc2g=")), "argv[0] is a relative path: ./run.sh"),
            (signed(&format!("pid=74877:time={T}:argv=bnZpbQ==:clear=1")), "a report has exactly one of argv and clear"),
            (signed(&format!("pid=74877:time={T}:argv=bnZpbQ==:cwd=cHJvamVjdA==")), "cwd is a relative path: project"),
            (signed(&format!("pid=74877:time={T}:argv=bnZpbQ==:need=later")), "need names a key this terminal does not implement: later"),
        ];
        for (body, reason) in rejected {
            assert_eq!(verdict(&body), (Verdict::Rejected, Some(reason.to_string())), "{body}");
        }
    }

    #[test]
    fn strict_parsing_rejects() {
        let cases = [
            (format!("pid=74877:time={T}:argv=bnZpbQ==:oops"), "malformed pair: oops"),
            (format!("pid=74877:time={T}:argv=bnZpbQ==:Key=x"), "malformed pair: Key=x"),
            (format!("pid=74877:time={T}:argv=bnZp;bQ=="), "malformed pair: argv=bnZp;bQ=="),
            (format!("pid=74877:time={T}:argv=bnZpbQ==:argv=bnZpbQ=="), "key argv repeats"),
            (format!("pid=74877:time={T}:time={T}:argv=bnZpbQ=="), "key time repeats"),
            (format!("time={T}:argv=bnZpbQ=="), "there is no pid"),
            (format!("pid=0123:time={T}:argv=bnZpbQ=="), "pid is not a process id: 0123"),
            (format!("pid=99999999999999999999999:time={T}:argv=bnZpbQ=="), "pid is too large"),
            (format!("pid=74877:time={T}"), "a report needs argv or clear"),
            (format!("pid=74877:time={T}:clear=2"), "clear must be 1, not 2"),
            (format!("pid=74877:time={T}:argv="), "argv[0] is empty"),
            (format!("pid=74877:time={T}:argv=,bnZpbQ=="), "argv[0] is empty"),
            (format!("pid=74877:time={T}:argv=LXJt"), "argv[0] is a command name that starts with -: -rm"),
            (format!("pid=74877:time={T}:argv=bnZpbQ="), "argv[0] is not valid base64: bnZpbQ="),
            (format!("pid=74877:time={T}:argv=bnZpbQ==="), "argv[0] is not valid base64: bnZpbQ==="),
            (format!("pid=74877:time={T}:argv=bnZp_bQ"), "argv[0] is not valid base64: bnZp_bQ"),
            (format!("pid=74877:time={T}:argv=bnZpbQ==,/w=="), "argv[1] is not valid UTF-8"),
            (format!("pid=74877:time={T}:argv=bnZpbQ==,YQpi"), "argv[1] contains a control character: a\\nb"),
            (format!("pid=74877:time={T}:argv=bnZpbQ==,wp8="), "argv[1] contains a control character: \\u{9f}"),
            (format!("pid=74877:time={T}:argv=bnZpbQ==:need=argv,"), "need is not a list of key names: argv,"),
        ];
        for (keys, reason) in cases {
            assert_eq!(verdict(&signed(&keys)), (Verdict::Rejected, Some(reason.to_string())), "{keys}");
        }
    }

    #[test]
    fn optional_padding_empty_arguments_unknown_keys_and_need() {
        let host = host();
        let mut resume = Resume::new(TOKEN.into());
        let report = send(&mut resume, &host, &signed(&format!("pid=74877:time={T}:argv=bnZpbQ,,LVM=:future=x.y_z:need=cwd,argv")));
        assert_eq!(report.verdict, Verdict::Accepted, "{report:?}");
        assert_eq!(report.argv.unwrap(), vec!["nvim", "", "-S"]);
    }

    #[test]
    fn limits_are_generous() {
        let host = host();
        let argv = vec!["YQ"; MAX_ARGV].join(",");
        assert_eq!(send(&mut Resume::new(TOKEN.into()), &host, &signed(&format!("pid=1:time={T}:argv={argv}"))).verdict, Verdict::Accepted);
        let report = send(&mut Resume::new(TOKEN.into()), &host, &signed(&format!("pid=1:time={T}:argv={argv},YQ")));
        assert_eq!(report.reason.as_deref(), Some("argv has 1025 elements, more than the 1024 this terminal accepts"));
    }

    #[test]
    fn pid_must_be_a_running_process_of_this_user() {
        let host = host();
        let mut resume = Resume::new(TOKEN.into());
        send(&mut resume, &host, NVIM);
        host.status.set(PidStatus::OtherUser);
        let report = send(&mut resume, &host, &signed(&format!("pid=74877:time={T}:argv=bmV3")));
        assert_eq!((report.verdict, report.reason.as_deref()), (Verdict::Rejected, Some("pid 74877 belongs to another user")));
        assert_eq!(resume.record(), None);
        host.status.set(PidStatus::Gone);
        let report = send(&mut resume, &host, &signed(&format!("pid=5:time={T}:argv=bmV3")));
        assert_eq!(report.reason.as_deref(), Some("pid 5 is not running"));
    }

    #[test]
    fn a_clear_from_an_owner_that_already_exited_still_clears() {
        let host = host();
        let mut resume = Resume::new(TOKEN.into());
        send(&mut resume, &host, NVIM);
        host.status.set(PidStatus::Gone);
        let report = send(&mut resume, &host, CLEAR);
        assert_eq!((report.verdict, report.reason), (Verdict::Cleared, None));
        assert_eq!(resume.record(), None);
    }

    #[test]
    fn time_window_and_ordering() {
        let host = host();
        let mut resume = Resume::new(TOKEN.into());
        host.now.set(T + 60);
        assert_eq!(send(&mut resume, &host, NVIM).verdict, Verdict::Accepted);
        host.now.set(T - 61);
        let report = send(&mut resume, &host, LAZYGIT);
        assert_eq!((report.verdict, report.reason.as_deref()), (Verdict::Ignored, Some("time is 61s from the terminal's clock")));
        host.now.set(T);
        assert_eq!(send(&mut resume, &host, &signed(&format!("pid=74877:time={}:argv=bGF0ZXI=", T + 5))).verdict, Verdict::Accepted);
        let report = send(&mut resume, &host, LAZYGIT);
        assert_eq!((report.verdict, report.reason.as_deref()), (Verdict::Ignored, Some("time is earlier than the last accepted report for pid 74877")));
        assert_eq!(resume.record().unwrap().argv, vec!["later"]);
        assert_eq!(send(&mut resume, &host, WRAP).verdict, Verdict::Accepted, "the ordering rule is per pid");
        let report = send(&mut resume, &host, &signed("pid=74877:time=99999999999999999999999:argv=bnZpbQ=="));
        assert_eq!((report.verdict, report.reason.as_deref()), (Verdict::Ignored, Some("time is too large")));
    }

    #[test]
    fn records_are_last_write_wins_and_cleared_by_their_owner() {
        let host = host();
        let mut resume = Resume::new(TOKEN.into());
        send(&mut resume, &host, NVIM);
        send(&mut resume, &host, WRAP);
        assert_eq!(resume.record().unwrap().pid, 90412);
        assert_eq!(send(&mut resume, &host, CLEAR).verdict, Verdict::Cleared);
        assert_eq!(resume.record().unwrap().pid, 90412, "a clear only removes its own pid's record");
        let report = send(&mut resume, &host, &signed(&format!("pid=74877:time={T}:argv=Li9ydW4uc2g=")));
        assert_eq!(report.verdict, Verdict::Rejected);
        assert_eq!(resume.record().unwrap().pid, 90412, "a rejection only removes its own pid's record");
        send(&mut resume, &host, &signed(&format!("pid=90412:time={T}:argv=Li9ydW4uc2g=")));
        assert_eq!(resume.record(), None);

        send(&mut resume, &host, WRAP);
        send(&mut resume, &host, &signed(&format!("pid=99999999999:time={T}:argv=Li9ydW4uc2g=")));
        assert!(resume.has_record(), "a pid too large to represent has no owner");
        send(&mut resume, &host, &format!("{}:mac={}", "pid=90412:time=1:clear=1", "0".repeat(64)));
        assert!(resume.has_record(), "ignored reports change nothing");
        resume.receive(Received::CutOff, &host);
        resume.receive(Received::TooLong, &host);
        assert!(resume.has_record());
        let reasons: Vec<_> = resume.reports().iter().rev().take(2).map(|r| r.reason.clone().unwrap()).collect();
        assert_eq!(reasons, vec![format!("the report is longer than {MAX_REPORT_BYTES} bytes"), "the report was cut off before its end".to_string()]);
        assert_eq!(verdict("?"), (Verdict::Ignored, Some("a body of ? is reserved".into())));

        resume.owner_exited(1);
        assert!(resume.has_record());
        host.status.set(PidStatus::Gone);
        resume.check_owner(&host);
        assert!(!resume.has_record());
    }

    #[test]
    fn the_log_keeps_the_last_reports() {
        let host = host();
        let mut resume = Resume::new(TOKEN.into());
        for _ in 0..MAX_LOG + 5 {
            resume.receive(Received::CutOff, &host);
        }
        assert_eq!(resume.reports().len(), MAX_LOG);
    }
}
