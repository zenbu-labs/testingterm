use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use serde_json::{json, Value};

use crate::resume::shown;

// OSC 7501, the Program Status Protocol (https://www.superlogical.com/rex/docs/build/program-status), read the way
// upstream libghostty-vt reads it (src/terminal/osc/parsers/program_status.zig); pixel's `setStatus` writes it.
pub const PREFIX: &[u8] = b"7501;";
// The spec caps the whole sequence at 4096 bytes; like Ghostty, the body is allowed what is left with an `ESC \` end.
pub const MAX_BODY_BYTES: usize = 4096 - b"\x1b]7501;".len() - b"\x1b\\".len();
pub const MAX_RECORDS: usize = 256;
const MAX_LOG: usize = 1000;
const MAX_KEY: usize = 16;
const MAX_APP: usize = 32;
const MAX_TITLE_ENCODED: usize = 256;
const MAX_TITLE: usize = 192;
const MAX_MSG_ENCODED: usize = 2732;
const MAX_MSG: usize = 2048;
const MAX_ID: usize = 128;
const MAX_ID_PART: usize = 32;
const MAX_ID_DEPTH: usize = 8;
const STATES: [&str; 6] = ["idle", "working", "done", "blocked", "error", "clear"];
const KINDS: [&str; 3] = ["permission", "question", "auth"];
pub const QUERY_REPLY: &str = "?:states=idle,working,done,blocked,error:kinds=permission,question,auth";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Terminated,
    CutOff,
    TooLong,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub body: Vec<u8>,
    pub end: End,
    pub bel: bool,
}

impl Received {
    pub fn is_query(&self) -> bool {
        self.end == End::Terminated && self.body == b"?"
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Record {
    pub id: Option<String>,
    pub state: String,
    pub kind: Option<String>,
    pub progress: Option<u8>,
    pub app: Option<String>,
    pub title: Option<String>,
    pub msg: Option<String>,
}

impl Record {
    fn json(&self) -> Value {
        json!({ "id": self.id, "state": self.state, "kind": self.kind, "progress": self.progress, "app": self.app, "title": self.title, "msg": self.msg })
    }

    fn within(&self, id: &str) -> bool {
        self.id.as_deref().is_some_and(|own| own == id || own.strip_prefix(id).is_some_and(|rest| rest.starts_with('/')))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Accepted,
    Cleared,
    Ignored,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub at: u64,
    pub verdict: Verdict,
    pub reason: Option<String>,
    pub body: String,
    pub record: Option<Record>,
}

impl Report {
    fn json(&self) -> Value {
        let verdict = match self.verdict {
            Verdict::Accepted => "accepted",
            Verdict::Cleared => "cleared",
            Verdict::Ignored => "ignored",
        };
        let mut value = json!({ "at": self.at, "verdict": verdict, "body": self.body });
        if let Some(reason) = &self.reason {
            value["reason"] = json!(reason);
        }
        if let Some(record) = &self.record {
            value["record"] = record.json();
        }
        value
    }
}

#[derive(Default)]
pub struct Status {
    // Each record with the change count when it was last reported, for evicting the least recently updated.
    records: Vec<(Record, u64)>,
    reports: VecDeque<Report>,
    changes: u64,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn name_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_.+-".contains(&b)
}

fn is_name(value: &[u8]) -> bool {
    !value.is_empty() && value.iter().all(|b| name_byte(*b))
}

fn trim(bytes: &[u8]) -> &[u8] {
    let space = |b: &u8| b" \t\n\r\x0b\x0c".contains(b);
    let start = bytes.iter().position(|b| !space(b)).unwrap_or(bytes.len());
    let end = bytes.iter().rposition(|b| !space(b)).map_or(start, |i| i + 1);
    &bytes[start..end]
}

// Every value of `key`, trimmed, from pairs that have an `=`.
fn values<'a>(body: &'a [u8], key: &'a str) -> impl Iterator<Item = &'a [u8]> + 'a {
    body.split(|b| *b == b':').filter_map(move |pair| {
        let at = pair.iter().position(|b| *b == b'=')?;
        (trim(&pair[..at]) == key.as_bytes()).then(|| trim(&pair[at + 1..]))
    })
}

// The value that counts: the last one made only of bytes a value may hold.
fn last(body: &[u8], key: &str) -> Option<String> {
    values(body, key).filter(|v| v.iter().all(|b| name_byte(*b) || b",/=".contains(b))).last().map(|v| String::from_utf8_lossy(v).into_owned())
}

fn check_id(id: &[u8]) -> Result<(), String> {
    if id.len() > MAX_ID {
        // fixme: placeholder copy
        return Err(format!("id is {} bytes, more than {MAX_ID}", id.len()));
    }
    let parts: Vec<&[u8]> = id.split(|b| *b == b'/').collect();
    if parts.len() > MAX_ID_DEPTH {
        // fixme: placeholder copy
        return Err(format!("id has {} parts, more than {MAX_ID_DEPTH}", parts.len()));
    }
    if let Some(part) = parts.iter().find(|p| p.len() > MAX_ID_PART) {
        // fixme: placeholder copy
        return Err(format!("id part {} is {} bytes, more than {MAX_ID_PART}", shown(part), part.len()));
    }
    if !parts.iter().all(|p| is_name(p)) {
        // fixme: placeholder copy
        return Err(format!("id is not names of A-Z, a-z, 0-9, _, ., + and - joined by single slashes: {}", shown(id)));
    }
    Ok(())
}

fn decode(encoded: &[u8], key: &str, max: usize) -> Result<String, String> {
    let engine = if encoded.ends_with(b"=") { &base64::engine::general_purpose::STANDARD } else { &base64::engine::general_purpose::STANDARD_NO_PAD };
    // fixme: placeholder copy
    let bytes = engine.decode(encoded).map_err(|_| format!("{key} is not base64: {}", shown(encoded)))?;
    if bytes.len() > max {
        // fixme: placeholder copy
        return Err(format!("{key} is {} bytes decoded, more than {max}", bytes.len()));
    }
    // fixme: placeholder copy
    let text = String::from_utf8(bytes).map_err(|_| format!("{key} is not UTF-8"))?;
    if let Some(c) = text.chars().find(|c| c.is_control()) {
        // fixme: placeholder copy
        return Err(format!("{key} contains a control character: {}", c.escape_debug()));
    }
    Ok(text)
}

// A malformed pair, an unknown key or a value for a key its state doesn't take is skipped; a broken limit, a bad id or
// bad text throws out the whole report, and so does a missing or unknown state.
fn parse(body: &[u8]) -> Result<Record, String> {
    for pair in body.split(|b| *b == b':') {
        if let Some(at) = pair.iter().position(|b| *b == b'=') {
            let key = trim(&pair[..at]);
            if key.len() > MAX_KEY {
                // fixme: placeholder copy
                return Err(format!("key {} is {} bytes, more than {MAX_KEY}", shown(key), key.len()));
            }
        }
    }
    for id in values(body, "id") {
        check_id(id)?;
    }
    for (key, max) in [("app", MAX_APP), ("title", MAX_TITLE_ENCODED), ("msg", MAX_MSG_ENCODED)] {
        if let Some(value) = values(body, key).find(|v| v.len() > max) {
            // fixme: placeholder copy
            return Err(format!("{key} is {} bytes, more than {max}", value.len()));
        }
    }
    let title = last(body, "title").map(|v| decode(v.as_bytes(), "title", MAX_TITLE)).transpose()?;
    let msg = last(body, "msg").map(|v| decode(v.as_bytes(), "msg", MAX_MSG)).transpose()?;
    let Some(state) = last(body, "state") else {
        return Err(match values(body, "state").last() {
            // fixme: placeholder copy
            Some(raw) => format!("unknown state: {}", shown(raw)),
            // fixme: placeholder copy
            None => "there is no state".into(),
        });
    };
    let Some(state) = STATES.iter().find(|s| **s == state) else {
        // fixme: placeholder copy
        return Err(format!("unknown state: {}", shown(state.as_bytes())));
    };
    let working = matches!(*state, "working" | "blocked");
    let progress = |v: String| {
        let mut n: u16 = 0;
        for b in v.bytes() {
            n = n * 10 + (b as char).to_digit(10)? as u16;
            if n > 100 {
                return None;
            }
        }
        (!v.is_empty()).then_some(n as u8)
    };
    Ok(Record {
        id: last(body, "id"),
        state: state.to_string(),
        kind: last(body, "kind").filter(|k| *state == "blocked" && KINDS.contains(&k.as_str())),
        progress: last(body, "progress").filter(|_| working).and_then(progress),
        app: last(body, "app").filter(|a| is_name(a.as_bytes())),
        title: title.filter(|t| !t.is_empty()),
        msg: msg.filter(|m| !m.is_empty()),
    })
}

impl Status {
    #[cfg(test)]
    pub fn records(&self) -> Vec<Record> {
        self.records.iter().map(|(r, _)| r.clone()).collect()
    }

    #[cfg(test)]
    pub fn reports(&self) -> &VecDeque<Report> {
        &self.reports
    }

    // Moves with every report and every record the terminal drops, so a read held for a change wakes on each.
    pub fn changes(&self) -> u64 {
        self.changes
    }

    // A record without an app shows its nearest ancestor's.
    fn shown_app(&self, record: &Record) -> Option<String> {
        let mut id = record.id.as_deref();
        loop {
            let found = self.records.iter().find(|(r, _)| r.id.as_deref() == id).and_then(|(r, _)| r.app.clone());
            if found.is_some() || id.is_none() {
                return found;
            }
            id = id.and_then(|i| i.rsplit_once('/').map(|(parent, _)| parent));
        }
    }

    pub fn json(&self, reports: bool) -> Value {
        let mut ordered: Vec<&Record> = self.records.iter().map(|(r, _)| r).collect();
        ordered.sort_by_key(|r| r.id.is_some());
        let records: Vec<Value> = ordered.into_iter().map(|r| Record { app: self.shown_app(r), ..r.clone() }.json()).collect();
        let mut value = json!({ "records": records, "last": self.reports.back().map(Report::json) });
        if reports {
            value["reports"] = json!(self.reports.iter().map(Report::json).collect::<Vec<_>>());
        }
        value
    }

    // The spec drops working and blocked records when the program exits or a new shell prompt starts.
    pub fn drop_running(&mut self) {
        let before = self.records.len();
        self.records.retain(|(r, _)| !matches!(r.state.as_str(), "working" | "blocked"));
        if self.records.len() != before {
            self.changes += 1;
        }
    }

    pub fn reset(&mut self) {
        if !self.records.is_empty() {
            self.records.clear();
            self.changes += 1;
        }
    }

    pub fn receive(&mut self, received: Received, at: u64) {
        let body = String::from_utf8_lossy(&received.body).into_owned();
        let mut report = Report { at, verdict: Verdict::Ignored, reason: None, body, record: None };
        let parsed = match received.end {
            End::Terminated => parse(&received.body),
            // fixme: placeholder copy
            End::CutOff => Err("the report was cut off before its end".into()),
            // fixme: placeholder copy
            End::TooLong => Err(format!("the report is longer than {MAX_BODY_BYTES} bytes")),
        };
        self.changes += 1;
        match parsed {
            Err(reason) => report.reason = Some(reason),
            Ok(record) if record.state == "clear" => {
                report.verdict = Verdict::Cleared;
                match record.id.as_deref() {
                    None => self.records.clear(),
                    Some(id) => self.records.retain(|(r, _)| !r.within(id)),
                }
                report.record = Some(record);
            }
            Ok(record) => {
                report.verdict = Verdict::Accepted;
                report.record = Some(record.clone());
                match self.records.iter().position(|(r, _)| r.id == record.id) {
                    Some(at) => self.records[at] = (record, self.changes),
                    None => {
                        if self.records.len() == MAX_RECORDS {
                            let oldest = self.records.iter().enumerate().min_by_key(|(_, (_, updated))| *updated).map_or(0, |(i, _)| i);
                            self.records.remove(oldest);
                        }
                        self.records.push((record, self.changes));
                    }
                }
            }
        }
        if self.reports.len() == MAX_LOG {
            self.reports.pop_front();
        }
        self.reports.push_back(report);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send(status: &mut Status, body: &str) -> Report {
        status.receive(Received { body: body.as_bytes().to_vec(), end: End::Terminated, bel: false }, 7);
        status.reports().back().unwrap().clone()
    }

    fn parsed(body: &str) -> Record {
        let report = send(&mut Status::default(), body);
        assert_ne!(report.verdict, Verdict::Ignored, "{body}: {:?}", report.reason);
        report.record.unwrap()
    }

    fn reason(body: &str) -> String {
        let report = send(&mut Status::default(), body);
        assert_eq!(report.verdict, Verdict::Ignored, "{body}");
        report.reason.unwrap()
    }

    fn record(id: Option<&str>, state: &str) -> Record {
        Record { id: id.map(str::to_string), state: state.into(), ..Record::default() }
    }

    // What pixel's encoder test expects it to write (program_status_reports_encode_text_and_drop_bad_fields in
    // pixel/engine/crates/pixel-terminal/src/terminal.rs), without the ESC ] and ST around it.
    #[test]
    fn reads_what_pixel_writes() {
        let mut status = Status::default();
        let report = send(&mut status, "state=blocked:app=pixelcode:kind=permission:msg=UnVuIGxzPw==");
        assert_eq!(report.verdict, Verdict::Accepted);
        let blocked = Record { state: "blocked".into(), app: Some("pixelcode".into()), kind: Some("permission".into()), msg: Some("Run ls?".into()), ..Record::default() };
        assert_eq!(report.record.as_ref(), Some(&blocked));
        assert_eq!(send(&mut status, "state=working:id=job/1:progress=100").verdict, Verdict::Accepted);
        assert_eq!(status.records(), [blocked, Record { progress: Some(100), ..record(Some("job/1"), "working") }]);
        // pixel's shutdown writes a bare clear, which removes every record.
        assert_eq!(send(&mut status, "state=clear").verdict, Verdict::Cleared);
        assert!(status.records().is_empty());
        assert_eq!(reason("state=busy"), "unknown state: busy");
    }

    // The vectors below are upstream Ghostty's parser tests (src/terminal/osc/parsers/program_status.zig).
    #[test]
    fn ghostty_all_keys_and_minimal_reports() {
        assert_eq!(parsed("state=idle"), record(None, "idle"));
        let all = parsed("state=blocked:kind=permission:progress=42:id=tf/plan:app=terraform:title=UGxhbg==:msg=QXBwbHkgMyB0byBhZGQsIDEgdG8gY2hhbmdlLCAwIHRvIGRlc3Ryb3k/");
        assert_eq!(
            all,
            Record { id: Some("tf/plan".into()), state: "blocked".into(), kind: Some("permission".into()), progress: Some(42), app: Some("terraform".into()), title: Some("Plan".into()), msg: Some("Apply 3 to add, 1 to change, 0 to destroy?".into()) }
        );
        assert_eq!(parsed("state=done:msg=UGxhbg").msg.as_deref(), Some("Plan"), "padding is optional");
        assert_eq!(parsed(" state = working :\tapp=cargo\t").app.as_deref(), Some("cargo"));
        let last = parsed("state=idle:app=a:state=done:app=b");
        assert_eq!((last.state.as_str(), last.app.as_deref()), ("done", Some("b")), "the last value wins");
        let skipped = parsed("garbage:=x:Bad=1:app=b@d:future=yes:state=working:app=ok:::");
        assert_eq!((skipped.state.as_str(), skipped.app.as_deref()), ("working", Some("ok")), "malformed pairs and unknown keys are skipped");
        assert_eq!(parsed("state=done:msg=:title="), record(None, "done"), "empty text is absent");
        assert_eq!(parsed("state=done:msg=5a6J5YWo").msg.as_deref(), Some("安全"));
        assert_eq!(parsed("state=idle:app=a/b").app, None);
    }

    #[test]
    fn ghostty_kind_and_progress_only_apply_to_some_states() {
        let working = parsed("state=working:kind=auth:progress=10");
        assert_eq!((working.kind, working.progress), (None, Some(10)));
        let done = parsed("state=done:kind=auth:progress=10");
        assert_eq!((done.kind, done.progress), (None, None));
        assert_eq!(parsed("state=blocked:kind=dance").kind, None);
        for (value, expected) in [("0", Some(0)), ("100", Some(100)), ("101", None), ("256", None), ("99999999999999999999", None), ("-1", None), ("+1", None), ("4.5", None), ("1_0", None), ("007", Some(7)), ("", None)] {
            assert_eq!(parsed(&format!("state=working:progress={value}")).progress, expected, "{value}");
        }
    }

    #[test]
    fn ghostty_ids() {
        let segment = "a".repeat(MAX_ID_PART);
        for id in ["a", "build/test", "A-Z_0.9+", segment.as_str(), "a/b/c/d/e/f/g/h"] {
            assert_eq!(parsed(&format!("state=clear:id={id}")).id.as_deref(), Some(id));
        }
        let longs = format!("{}/", "a".repeat(31)).repeat(4);
        let invalid = ["", "/", "a/", "/a", "a//b", "a,b", "a=b", "a@b", "a b", "a%20b", &format!("{segment}a"), "a/b/c/d/e/f/g/h/i", &format!("{longs}a")];
        for id in invalid {
            assert_eq!(send(&mut Status::default(), &format!("state=clear:id={id}")).verdict, Verdict::Ignored, "{id:?}");
            assert_eq!(send(&mut Status::default(), &format!("state=clear:id={id}:id=a")).verdict, Verdict::Ignored, "an invalid id is never replaced by a later valid one: {id:?}");
        }
        assert_eq!(reason("state=idle:id=a b"), "id is not names of A-Z, a-z, 0-9, _, ., + and - joined by single slashes: a b");
        assert_eq!(reason("state=idle:id=a/b/c/d/e/f/g/h/i"), "id has 9 parts, more than 8");
    }

    #[test]
    fn ghostty_discarded_reports() {
        let b64 = |text: &str| base64::engine::general_purpose::STANDARD.encode(text);
        assert_eq!(reason(&format!("state=idle:app=@{}", "a".repeat(MAX_APP))), "app is 33 bytes, more than 32", "limits apply to values with disallowed bytes");
        for (body, expected) in [
            ("state=done:msg=a", "msg is not base64: a"),
            ("state=done:msg=QQ=", "msg is not base64: QQ="),
            ("state=done:title=a", "title is not base64: a"),
            ("state=done:msg=YQpi", "msg contains a control character: \\n"),
            ("state=done:msg=wps=", "msg contains a control character: \\u{9b}"),
            ("state=done:msg=/w==", "msg is not UTF-8"),
            ("", "there is no state"),
            ("app=cargo", "there is no state"),
            ("state=sleeping", "unknown state: sleeping"),
            ("state=", "unknown state: "),
            ("state=IDLE", "unknown state: IDLE"),
            ("state=wörking", "unknown state: wörking"),
        ] {
            assert_eq!(reason(body), expected, "{body}");
        }
        assert_eq!(parsed(&format!("state=idle:{}=1", "a".repeat(MAX_KEY))).state, "idle");
        assert_eq!(reason(&format!("state=idle:{}=1", "a".repeat(MAX_KEY + 1))), "key aaaaaaaaaaaaaaaaa is 17 bytes, more than 16");
        assert_eq!(reason(&format!("state=idle:app={}:app=ok", "a".repeat(MAX_APP + 1))), "app is 33 bytes, more than 32");
        let title = "QUFB".repeat(MAX_TITLE_ENCODED / 4);
        assert_eq!(parsed(&format!("state=idle:title={title}")).title.unwrap().len(), MAX_TITLE);
        assert_eq!(reason(&format!("state=idle:title={title}QUFB")), "title is 260 bytes, more than 256");
        let main = "QUFB".repeat(MAX_MSG / 3);
        assert_eq!(parsed(&format!("state=idle:msg={main}QUE")).msg.unwrap().len(), MAX_MSG);
        assert_eq!(reason(&format!("state=idle:msg={main}QUFB")), "msg is 2049 bytes decoded, more than 2048");
        assert_eq!(reason(&format!("state=idle:title={}", b64(&"é".repeat(97)))), "title is 260 bytes, more than 256", "past 192 decoded bytes the encoded limit breaks first");
        assert_eq!(MAX_BODY_BYTES, 4087);
    }

    #[test]
    fn clear_removes_a_record_and_everything_beneath_it() {
        let mut status = Status::default();
        for id in ["deploy", "deploy/us-east", "deploy/us-east/db", "deployer", "build"] {
            send(&mut status, &format!("state=working:id={id}"));
        }
        send(&mut status, "state=idle");
        assert_eq!(send(&mut status, "state=clear:id=deploy").verdict, Verdict::Cleared);
        let ids = |status: &Status| status.records().into_iter().map(|r| r.id).collect::<Vec<_>>();
        assert_eq!(ids(&status), [Some("deployer".to_string()), Some("build".into()), None]);
        assert_eq!(send(&mut status, "state=clear:id=never").verdict, Verdict::Cleared);
        send(&mut status, "state=clear:app=x");
        assert!(status.records().is_empty(), "a clear without an id removes every record");
    }

    #[test]
    fn records_are_replaced_whole_root_first_and_inherit_app() {
        let mut status = Status::default();
        send(&mut status, "state=working:id=agents/a");
        send(&mut status, "state=working:app=pixelcode");
        send(&mut status, "state=done:id=agents/a:title=aGk");
        let json = status.json(false);
        assert_eq!(json["records"][0]["id"], Value::Null, "root first");
        assert_eq!(json["records"][1], json!({ "id": "agents/a", "state": "done", "kind": null, "progress": null, "app": "pixelcode", "title": "hi", "msg": null }), "app comes from the nearest ancestor");
        send(&mut status, "state=blocked:kind=question");
        assert_eq!(status.records()[1], Record { kind: Some("question".into()), ..record(None, "blocked") }, "a report replaces the whole record: app is gone");
        assert_eq!(status.json(false)["records"][1]["app"], Value::Null);
    }

    #[test]
    fn exits_prompts_and_resets_drop_records() {
        let mut status = Status::default();
        for state in ["idle", "working", "done", "blocked", "error"] {
            send(&mut status, &format!("state={state}:id={state}"));
        }
        let changes = status.changes();
        status.drop_running();
        assert_eq!(status.records().into_iter().map(|r| r.state).collect::<Vec<_>>(), ["idle", "done", "error"]);
        assert_eq!(status.changes(), changes + 1);
        status.drop_running();
        assert_eq!(status.changes(), changes + 1, "nothing dropped, nothing changed");
        status.reset();
        assert!(status.records().is_empty());
    }

    #[test]
    fn cut_off_and_too_long_reports() {
        let mut status = Status::default();
        status.receive(Received { body: b"state=wor".to_vec(), end: End::CutOff, bel: true }, 1);
        status.receive(Received { body: b"state=working:msg=".to_vec(), end: End::TooLong, bel: false }, 2);
        let reasons: Vec<_> = status.reports().iter().map(|r| (r.at, r.body.clone(), r.reason.clone().unwrap())).collect();
        assert_eq!(reasons, vec![(1, "state=wor".into(), "the report was cut off before its end".into()), (2, "state=working:msg=".into(), "the report is longer than 4087 bytes".into())]);
        assert!(status.records().is_empty());
        assert!(Received { body: b"?".to_vec(), end: End::Terminated, bel: true }.is_query());
        assert!(!Received { body: b"?".to_vec(), end: End::CutOff, bel: true }.is_query());
    }

    #[test]
    fn the_least_recently_updated_record_makes_room_and_the_log_is_bounded() {
        let mut status = Status::default();
        for i in 0..MAX_RECORDS {
            send(&mut status, &format!("state=working:id={i}"));
        }
        send(&mut status, "state=done:id=0");
        assert_eq!(send(&mut status, "state=working:id=more").verdict, Verdict::Accepted);
        let ids: Vec<_> = status.records().into_iter().map(|r| r.id.unwrap()).collect();
        assert_eq!(ids.len(), MAX_RECORDS);
        assert!(ids.contains(&"0".to_string()) && !ids.contains(&"1".to_string()) && ids.contains(&"more".to_string()));
        for _ in 0..MAX_LOG {
            send(&mut status, "state=nope");
        }
        assert_eq!(status.reports().len(), MAX_LOG);
        let json = status.json(false);
        assert!(json.get("reports").is_none());
        assert_eq!(json["last"]["reason"], "unknown state: nope");
        assert_eq!(status.json(true)["reports"].as_array().unwrap().len(), MAX_LOG);
    }
}
