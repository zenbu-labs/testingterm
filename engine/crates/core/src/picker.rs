// The stand-in for osascript, zenity and kdialog: the engine binary run under one of those names. It answers open-file
// and choose-folder dialogs through the terminal's socket and hands every other call to the real tool.
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

pub const DIR_ENV: &str = "TESTINGTERM_FILE_PICKER";
pub const SOCKET_ENV: &str = "TESTINGTERM_FILE_PICKER_SOCKET";
const TOOLS: [&str; 3] = ["osascript", "zenity", "kdialog"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tool {
    Osascript,
    Zenity,
    Kdialog,
}

impl Tool {
    pub fn name(self) -> &'static str {
        TOOLS[self as usize]
    }

    pub fn from_argv0(argv0: &OsStr) -> Option<Tool> {
        match Path::new(argv0).file_name()?.to_str()? {
            "osascript" => Some(Tool::Osascript),
            "zenity" => Some(Tool::Zenity),
            "kdialog" => Some(Tool::Kdialog),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub folder: bool,
    pub types: Vec<String>,
    pub multiple: bool,
    pub prompt: Option<String>,
    pub location: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Shape {
    Alias,
    Posix,
    // A folder's POSIX path from System Events, which leaves out the "/" at its end.
    Bare,
    Text,
    // Text the script puts together: `start`, then `each` once for every chosen path.
    Built { start: String, each: Vec<Piece> },
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Text(String),
    Posix,
    Bare,
    Hfs,
}

#[derive(Clone, Debug, PartialEq)]
enum Print {
    // `choose` and `posix` are the UTF-16 ranges osascript names in its errors, after the script file's name if it ran one.
    // A compiled script's errors give only the file's name.
    Osascript { shape: Shape, choose: (usize, usize), posix: Option<(usize, usize)>, file: Option<(String, bool)> },
    Zenity { separator: String, timeout: Option<u64> },
    Kdialog { separate: bool, multiple: bool },
}

// Only a folder this user owns, that no other user can write to, goes on the program's PATH.
fn owned(path: &Path, others: u32) -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir() && m.uid() == unsafe { libc::getuid() } && m.mode() & others == 0)
}

fn complete(dir: &Path, exe: &Path) -> bool {
    owned(dir, 0o077) && TOOLS.iter().all(|tool| std::fs::read_link(dir.join(tool)).is_ok_and(|target| target == exe))
}

// The per-version folder of shim links, made once and reused by every terminal. None when it can't be made safely.
pub fn install(base: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let exe = std::env::current_exe().ok()?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    exe.hash(&mut hasher);
    let dir = base.join(format!("file-picker-{:016x}", hasher.finish()));
    // Group write is fine on the sockets folder (a umask of 0002 gives it); the stand-in folder itself is 0700.
    if !owned(base, 0o002) {
        return None;
    }
    if complete(&dir, &exe) {
        return Some(dir);
    }
    let temp = base.join(format!(".file-picker-{}-{:016x}", std::process::id(), hasher.finish()));
    let _ = std::fs::remove_dir_all(&temp);
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(&temp).ok()?;
    for tool in TOOLS {
        std::os::unix::fs::symlink(&exe, temp.join(tool)).ok()?;
    }
    // Another engine may have made it meanwhile; only a stale folder (the engine moved) is replaced.
    if std::fs::rename(&temp, &dir).is_err() && !complete(&dir, &exe) {
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::rename(&temp, &dir);
    }
    let _ = std::fs::remove_dir_all(&temp);
    complete(&dir, &exe).then_some(dir)
}

#[derive(Debug, PartialEq)]
enum Verdict {
    Dialog(Request, Print),
    // A file dialog the stand-in can't answer, which must not reach the desktop. Holds the error after "testingterm: ".
    Unsupported(String),
    Other,
}

pub fn main(tool: Tool) -> ! {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let Some(socket) = std::env::var_os(SOCKET_ENV).filter(|s| !s.is_empty()) else { pass_through(tool, &args, None) };
    let mut stdin = None;
    let verdict = match args.iter().map(|a| a.to_str().map(str::to_string)).collect::<Option<Vec<String>>>() {
        None => Verdict::Other,
        Some(text) => match tool {
            Tool::Osascript => osascript(&text, &mut || {
                use std::io::{IsTerminal, Read};
                if std::io::stdin().is_terminal() {
                    return None;
                }
                let mut bytes = Vec::new();
                let _ = std::io::stdin().read_to_end(&mut bytes);
                let script = String::from_utf8(bytes.clone()).ok();
                stdin = Some(bytes);
                script
            }),
            Tool::Zenity => zenity(&text),
            Tool::Kdialog => kdialog(&text),
        },
    };
    if verdict == Verdict::Other {
        pass_through(tool, &args, stdin);
    }
    // A terminal that is gone leaves the program to the real tool, as if it had never run under testingterm.
    let Ok(stream) = std::os::unix::net::UnixStream::connect(&socket) else { pass_through(tool, &args, stdin) };
    let (request, print) = match verdict {
        Verdict::Dialog(request, print) => (request, print),
        Verdict::Unsupported(error) => {
            let _ = exchange(stream, &json!({ "id": 1, "op": "dialog", "action": "unsupported", "tool": tool.name(), "error": error }), None);
            eprintln!("testingterm: {error}");
            std::process::exit(1)
        }
        Verdict::Other => unreachable!(),
    };
    let home = std::env::var("HOME").ok();
    let timeout = match &print {
        Print::Zenity { timeout, .. } => timeout.map(std::time::Duration::from_secs),
        _ => None,
    };
    match ask(stream, tool, &request, home.as_deref(), timeout) {
        Ok(paths) => std::process::exit(answer(&print, paths.as_deref(), request.folder, &mut std::io::stdout(), &mut std::io::stderr())),
        // Like zenity when nobody answers before --timeout.
        Err(()) => std::process::exit(["ZENITY_TIMEOUT", "DIALOG_TIMEOUT"].iter().find_map(|v| std::env::var(v).ok()).map_or(5, |v| atoi(&v))),
    }
}

// The paths the test chose, or None when it cancelled or the terminal closed. Err when `timeout` ran out first.
fn ask(stream: std::os::unix::net::UnixStream, tool: Tool, request: &Request, home: Option<&str>, timeout: Option<std::time::Duration>) -> Result<Option<Vec<String>>, ()> {
    let message = json!({
        "id": 1, "op": "dialog", "action": "open", "tool": tool.name(), "kind": if request.folder { "folder" } else { "open" },
        "types": request.types, "multiple": request.multiple, "prompt": request.prompt, "location": request.location, "home": home,
    });
    let Some(reply) = exchange(stream, &message, timeout)? else { return Ok(None) };
    if let Some(error) = reply.get("error").and_then(Value::as_str) {
        eprintln!("testingterm: {error}");
    }
    Ok(reply.get("paths").and_then(Value::as_array).and_then(|paths| paths.iter().map(|p| p.as_str().map(str::to_string)).collect()))
}

// Sends one request with id 1 and returns its reply, None when the terminal closed first. Err when `timeout` ran out.
fn exchange(mut stream: std::os::unix::net::UnixStream, message: &Value, timeout: Option<std::time::Duration>) -> Result<Option<Value>, ()> {
    let _ = stream.set_read_timeout(timeout.filter(|t| !t.is_zero()));
    if stream.write_all(format!("{message}\n").as_bytes()).is_err() {
        return Ok(None);
    }
    for line in BufReader::new(stream).lines() {
        let line = match line {
            Ok(line) => line,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Err(()),
            Err(_) => return Ok(None),
        };
        let Ok(reply) = serde_json::from_str::<Value>(&line) else { return Ok(None) };
        if reply.get("id") == Some(&json!(1)) {
            return Ok(Some(reply));
        }
    }
    Ok(None)
}

fn answer(print: &Print, paths: Option<&[String]>, folder: bool, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let code = match (print, paths) {
        (Print::Osascript { choose, file, .. }, None) => {
            let _ = writeln!(err, "{}: execution error: User canceled. (-128)", place(file, *choose));
            1
        }
        (Print::Osascript { shape, posix, file, .. }, Some(paths)) => {
            let real: Vec<String> = paths.iter().map(|p| std::fs::canonicalize(p).map_or(p.clone(), |r| r.to_string_lossy().into_owned())).collect();
            let hfs: Vec<String> = real.iter().map(|p| hfs_path(p, folder)).collect();
            let posix_path = |path: &String| format!("{path}{}", if folder && path != "/" { "/" } else { "" });
            // A list of several has no POSIX path, whatever the script prints after asking for it.
            if let Some(posix) = posix.filter(|_| real.len() > 1) {
                let list = hfs.iter().map(|h| format!("alias \"{h}\"")).collect::<Vec<_>>().join(", ");
                let _ = writeln!(err, "{}: execution error: Can’t get POSIX path of {{{list}}}. (-1728)", place(file, posix));
                return 1;
            }
            match shape {
                Shape::Alias => {
                    let _ = writeln!(out, "{}", hfs.iter().map(|h| format!("alias {h}")).collect::<Vec<_>>().join(", "));
                }
                Shape::Text => {
                    let _ = writeln!(out, "{}", hfs.concat());
                }
                Shape::Posix => {
                    let _ = writeln!(out, "{}", posix_path(&real[0]));
                }
                Shape::Bare => {
                    let _ = writeln!(out, "{}", real[0]);
                }
                Shape::Built { start, each } => {
                    let mut text = start.clone();
                    for (real, hfs) in real.iter().zip(&hfs) {
                        for piece in each {
                            match piece {
                                Piece::Text(piece) => text.push_str(piece),
                                Piece::Posix => text.push_str(&posix_path(real)),
                                Piece::Bare => text.push_str(real),
                                Piece::Hfs => text.push_str(hfs),
                            }
                        }
                    }
                    let _ = writeln!(out, "{text}");
                }
            }
            0
        }
        (Print::Zenity { .. }, None) => {
            let code = |name: &str| std::env::var(name).ok().map(|v| atoi(&v));
            code("ZENITY_CANCEL").or_else(|| code("DIALOG_CANCEL")).unwrap_or(1)
        }
        (Print::Zenity { separator, .. }, Some(paths)) => {
            let _ = writeln!(out, "{}", paths.join(separator));
            0
        }
        (Print::Kdialog { .. }, None) => 1,
        (Print::Kdialog { separate, multiple }, Some(paths)) => {
            let _ = if *multiple && !separate {
                writeln!(out, "{}", paths.iter().map(|p| format!("{p} ")).collect::<String>())
            } else {
                paths.iter().try_for_each(|p| writeln!(out, "{p}"))
            };
            0
        }
    };
    let _ = out.flush();
    code
}

fn place(file: &Option<(String, bool)>, (from, to): (usize, usize)) -> String {
    match file {
        Some((file, true)) => file.clone(),
        Some((file, false)) => format!("{file}:{from}:{to}"),
        None => format!("{from}:{to}"),
    }
}

fn atoi(text: &str) -> i32 {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().map_or(0, |n| (sign * n) as i32)
}

// `stdin` is the script the stand-in already read from its input, handed on to the real tool through a pipe.
fn pass_through(tool: Tool, args: &[OsString], stdin: Option<Vec<u8>>) -> ! {
    let ours = std::env::var_os(DIR_ENV).map(PathBuf::from);
    let exe = std::env::current_exe().ok().and_then(|e| e.canonicalize().ok());
    let path = std::env::var_os("PATH").unwrap_or_default();
    let fixed = (tool == Tool::Osascript).then(|| PathBuf::from("/usr/bin/osascript"));
    // The resolved path is what runs: a bare name from an empty PATH entry would find this stand-in again.
    let real = fixed.into_iter().chain(std::env::split_paths(&path).map(|dir| dir.join(tool.name()))).find_map(|candidate| {
        if candidate.parent().is_some_and(|dir| Some(dir) == ours.as_deref()) {
            return None;
        }
        use std::os::unix::fs::PermissionsExt;
        let resolved = std::path::absolute(&candidate).ok()?.canonicalize().ok()?;
        // Another version's shim would come back here without a terminal to answer it.
        let shim = Some(&resolved) == exe.as_ref() || resolved.file_name().and_then(OsStr::to_str).is_some_and(|n| n.starts_with("testingterm-engine"));
        (!shim && std::fs::metadata(&resolved).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)).then_some(resolved)
    });
    match real {
        Some(real) => {
            if let Some(bytes) = stdin {
                replay(&bytes);
            }
            let error = std::process::Command::new(real).arg0(tool.name()).args(args).exec();
            eprintln!("{}: {error}", tool.name());
            std::process::exit(126)
        }
        None => {
            eprintln!("{}: command not found", tool.name());
            std::process::exit(127)
        }
    }
}

// Makes stdin a pipe that holds `bytes`, written by a child process so a script bigger than the pipe's buffer fits.
fn replay(bytes: &[u8]) {
    let mut fds = [0; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return;
    }
    match unsafe { libc::fork() } {
        0 => unsafe {
            libc::close(fds[0]);
            let mut written = 0;
            while written < bytes.len() {
                let n = libc::write(fds[1], bytes[written..].as_ptr().cast(), bytes.len() - written);
                if n <= 0 {
                    break;
                }
                written += n as usize;
            }
            libc::_exit(0)
        },
        -1 => unsafe {
            libc::close(fds[0]);
            libc::close(fds[1]);
        },
        _ => unsafe {
            libc::close(fds[1]);
            libc::dup2(fds[0], 0);
            libc::close(fds[0]);
        },
    }
}

fn boot_volume() -> String {
    std::fs::read_dir("/Volumes")
        .ok()
        .and_then(|entries| entries.flatten().find(|e| std::fs::read_link(e.path()).is_ok_and(|t| t == Path::new("/"))))
        .map_or_else(|| "Macintosh HD".to_string(), |e| e.file_name().to_string_lossy().into_owned())
}

// The classic Mac path osascript prints for an alias: the volume, then each folder, ":" between them.
fn hfs_path(posix: &str, folder: bool) -> String {
    let boot = boot_volume();
    let (volume, rest) = match posix.strip_prefix("/Volumes/").map(|r| r.split_once('/').unwrap_or((r, ""))) {
        Some((name, rest)) if name != boot => (name.to_string(), rest),
        _ => (boot, posix),
    };
    let parts: Vec<String> = rest.split('/').filter(|p| !p.is_empty()).map(|p| p.replace(':', "/")).collect();
    let mut hfs = format!("{volume}:{}", parts.join(":"));
    if folder && !parts.is_empty() {
        hfs.push(':');
    }
    hfs
}

fn posix_from_hfs(hfs: &str) -> Option<String> {
    let (volume, rest) = hfs.split_once(':')?;
    let rest: Vec<String> = rest.split(':').filter(|p| !p.is_empty()).map(|p| p.replace('/', ":")).collect();
    let root = if volume == boot_volume() { String::new() } else { format!("/Volumes/{volume}") };
    Some(format!("{root}/{}", rest.join("/")))
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Punct(char),
    Newline,
}

// AppleScript's tokens with their UTF-16 ranges: words (lowercase), strings, and every other character as Punct.
// None only for an unterminated string, comment or quoted identifier.
fn lex(script: &str) -> Option<Vec<(Token, usize, usize)>> {
    let mut tokens = Vec::new();
    let mut chars = script.chars().peekable();
    let mut at = 0;
    while let Some(c) = chars.next() {
        let start = at;
        at += c.len_utf16();
        match c {
            ' ' | '\t' => {}
            '\n' | '\r' => tokens.push((Token::Newline, start, at)),
            '¬' => {
                while chars.peek().is_some_and(|c| matches!(c, ' ' | '\t')) {
                    at += chars.next()?.len_utf16();
                }
                if chars.peek().is_some_and(|c| matches!(c, '\n' | '\r')) {
                    at += chars.next()?.len_utf16();
                }
            }
            '-' if chars.peek() == Some(&'-') => {
                while chars.peek().is_some_and(|c| !matches!(c, '\n' | '\r')) {
                    at += chars.next()?.len_utf16();
                }
            }
            '#' => {
                while chars.peek().is_some_and(|c| !matches!(c, '\n' | '\r')) {
                    at += chars.next()?.len_utf16();
                }
            }
            // Block comments nest.
            '(' if chars.peek() == Some(&'*') => {
                let mut depth = 0;
                let mut last = c;
                loop {
                    let next = chars.next()?;
                    at += next.len_utf16();
                    match (last, next) {
                        ('(', '*') => depth += 1,
                        ('*', ')') => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                    // A closing ")" can't also start the next "(*".
                    last = if matches!((last, next), ('(', '*') | ('*', ')')) { ' ' } else { next };
                }
            }
            '"' => {
                let mut text = String::new();
                loop {
                    let c = chars.next()?;
                    at += c.len_utf16();
                    match c {
                        '"' => break,
                        '\\' => {
                            let escaped = chars.next()?;
                            at += escaped.len_utf16();
                            text.push(match escaped {
                                'n' => '\n',
                                't' => '\t',
                                'r' => '\r',
                                other => other,
                            });
                        }
                        other => text.push(other),
                    }
                }
                tokens.push((Token::Text(text), start, at));
            }
            // |a name| is an identifier and «event sysostdf» a raw command; neither can be a keyword.
            '|' | '«' => {
                let close = if c == '|' { '|' } else { '»' };
                let mut word = c.to_string();
                loop {
                    let next = chars.next()?;
                    at += next.len_utf16();
                    word.push(next);
                    if next == close {
                        break;
                    }
                }
                tokens.push((Token::Word(if c == '«' { word.to_lowercase() } else { word }), start, at));
            }
            c if c.is_alphanumeric() || c == '_' => {
                let mut word = c.to_lowercase().to_string();
                while let Some(&next) = chars.peek().filter(|c| c.is_alphanumeric() || **c == '_') {
                    chars.next();
                    at += next.len_utf16();
                    word.extend(next.to_lowercase());
                }
                tokens.push((Token::Word(word), start, at));
            }
            c => tokens.push((Token::Punct(c), start, at)),
        }
    }
    Some(tokens)
}

// The file dialog command at `tokens[at]`, also in its raw «event» form.
fn choose_at(tokens: &[(Token, usize, usize)], at: usize) -> Option<&'static str> {
    let word = |i: usize, w: &str| matches!(tokens.get(i), Some((Token::Word(x), ..)) if x == w);
    match &tokens.get(at)?.0 {
        Token::Word(w) if w == "choose" && word(at + 1, "file") && word(at + 2, "name") => Some("choose file name"),
        Token::Word(w) if w == "choose" && word(at + 1, "file") => Some("choose file"),
        Token::Word(w) if w == "choose" && word(at + 1, "folder") => Some("choose folder"),
        Token::Word(w) if w == "nsopenpanel" => Some("NSOpenPanel"),
        Token::Word(w) if w == "nssavepanel" => Some("NSSavePanel"),
        Token::Word(w) if w.starts_with('«') => [("sysonwfl", "choose file name"), ("sysostdf", "choose file"), ("sysostflr", "choose folder")].into_iter().find(|(code, _)| w.contains(code)).map(|(_, name)| name),
        _ => None,
    }
}

fn first_choose(tokens: &[(Token, usize, usize)]) -> Option<&'static str> {
    (0..tokens.len()).find_map(|at| choose_at(tokens, at))
}

// A file dialog in a string the script runs as code (`run script`, `do shell script "osascript ..."`), where the
// real tool would reach the desktop without passing through the stand-in.
fn nested_choose(tokens: &[(Token, usize, usize)]) -> Option<&'static str> {
    tokens.split(|t| t.0 == Token::Newline).find_map(|line| {
        let word = |at: usize, w: &str| matches!(line.get(at), Some((Token::Word(x), ..)) if x == w);
        let verb = (0..line.len()).find(|&at| (word(at, "run") && word(at + 1, "script")) || (word(at, "do") && word(at + 1, "shell") && word(at + 2, "script")))?;
        line[verb..].iter().find_map(|(token, ..)| if let Token::Text(text) = token { mentions_choose(text) } else { None })
    })
}

// Where the script doesn't lex, a plain search stands in, since the real osascript could still show a dialog.
fn mentions_choose(script: &str) -> Option<&'static str> {
    let flat = script.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let found = |needles: &[&str]| needles.iter().filter_map(|n| flat.find(n)).min();
    [
        ("choose file name", found(&["choose file name", "sysonwfl", "choosefilename"])),
        ("choose file", found(&["choose file", "sysostdf", "choosefile"])),
        ("choose folder", found(&["choose folder", "sysostflr", "choosefolder"])),
        ("NSOpenPanel", found(&["nsopenpanel"])),
        ("NSSavePanel", found(&["nssavepanel"])),
    ]
        .into_iter()
        .filter_map(|(name, at)| Some((at?, name)))
        .min_by_key(|(at, name)| (*at, std::cmp::Reverse(name.len())))
        .map(|(_, name)| name)
}

// The script text from UTF-16 offset `from` to `to`, on one line and cut short, for an error message.
fn excerpt(script: &str, from: usize, to: usize) -> String {
    let mut at = 0;
    let mut text = String::new();
    for c in script.chars() {
        if at >= from && at < to {
            text.push(if c == '¬' { ' ' } else { c });
        }
        at += c.len_utf16();
    }
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match text.char_indices().nth(80) {
        Some((cut, _)) => format!("{}…", &text[..cut]),
        None => text,
    }
}

// Not `tab`, which is a class of its own in a `tell` block for Terminal or Safari.
const CONSTANTS: [(&str, &str); 3] = [("linefeed", "\n"), ("return", "\r"), ("space", " ")];

// Names osascript refuses as variables.
const CLASSES: [&str; 34] = [
    "alias", "application", "boolean", "character", "class", "data", "date", "document", "documents", "every", "file", "files", "first", "integer", "it", "item", "items", "last", "line", "list", "me", "my", "number", "paragraph", "real",
    "record", "script", "string", "tab", "text", "true", "url", "window", "word",
];
// Names osascript takes after `repeat with` but refuses to `set`.
const PROPERTIES: [&str; 11] = ["contents", "folder", "id", "index", "kind", "length", "name", "path", "rest", "size", "version"];

// Whether a loop can't go through the files as `name`. AppleScript changes `result` after every line, and a new
// value for a constant would only count from the line that sets it.
fn reserved(name: &str) -> bool {
    name == "result" || CLASSES.contains(&name) || CONSTANTS.iter().any(|(constant, _)| *constant == name)
}

struct Script<'a> {
    tokens: &'a [(Token, usize, usize)],
    at: usize,
    request: Option<Request>,
    choose: (usize, usize),
    posix: Option<(usize, usize)>,
    vars: std::collections::HashMap<String, Shape>,
    repeat: Option<Repeat>,
    told: Told,
}

// Who the line's `POSIX path of` goes to.
#[derive(Clone, Copy, PartialEq)]
enum Told {
    // AppleScript itself, or an application that leaves it to AppleScript.
    Script,
    SystemEvents,
    // `tell me` inside a block for System Events, where osascript can't get a POSIX path.
    ScriptInSystemEvents,
}

// The `repeat with <name> in <chosen>` the script is in. `vars` has only what the lines inside it can use.
struct Repeat {
    outside: std::collections::HashMap<String, Shape>,
    // The text each turn adds to: its name and what one turn adds.
    built: Option<(String, Vec<Piece>)>,
    // Names from outside that a turn reads, which it then can't change.
    read: Vec<String>,
    // Whether the last line added to `built`, which makes that text the loop's result.
    adding: bool,
}

impl Script<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at).map(|t| &t.0)
    }

    fn word(&mut self, word: &str) -> bool {
        let matched = matches!(self.peek(), Some(Token::Word(w)) if w == word);
        self.at += matched as usize;
        matched
    }

    fn words(&mut self, words: &[&str]) -> bool {
        let start = self.at;
        if words.iter().all(|w| self.word(w)) {
            return true;
        }
        self.at = start;
        false
    }

    fn punct(&mut self, c: char) -> bool {
        let matched = self.peek() == Some(&Token::Punct(c));
        self.at += matched as usize;
        matched
    }

    fn text(&mut self) -> Option<String> {
        match self.peek() {
            Some(Token::Text(text)) => {
                let text = text.clone();
                self.at += 1;
                Some(text)
            }
            _ => None,
        }
    }

    fn done(&self) -> bool {
        self.at == self.tokens.len()
    }

    fn expression(&mut self) -> Option<Shape> {
        let start = self.tokens.get(self.at)?.1;
        let mut value = if self.punct('(') {
            let inner = self.expression()?;
            self.punct(')').then_some(inner)?
        } else if self.word("choose") {
            self.choose(start)?
        } else if self.words(&["posix", "path", "of"]) {
            if self.repeat.is_none() {
                self.posix.get_or_insert((start, start + "POSIX path".len()));
            }
            match self.primary()? {
                Shape::Alias if self.told == Told::ScriptInSystemEvents => return None,
                Shape::Alias if self.told == Told::SystemEvents && self.request.as_ref().is_some_and(|r| r.folder) => Shape::Bare,
                Shape::Alias => Shape::Posix,
                _ => return None,
            }
        } else {
            self.variable().or_else(|| self.constant())?
        };
        if self.word("as") {
            if !(self.word("text") || self.word("string")) {
                return None;
            }
            if value == Shape::Alias {
                value = Shape::Text;
            }
        }
        Some(value)
    }

    // What `POSIX path of` applies to: a parenthesized expression or a variable, not a bare command.
    fn primary(&mut self) -> Option<Shape> {
        match self.peek()? {
            Token::Punct('(') => {
                self.at += 1;
                let inner = self.expression()?;
                self.punct(')').then_some(inner)
            }
            _ => self.variable(),
        }
    }

    fn variable(&mut self) -> Option<Shape> {
        let Some(Token::Word(name)) = self.peek().cloned() else { return None };
        let value = self.vars.get(&name)?.clone();
        self.at += 1;
        if let Some(repeat) = &mut self.repeat {
            repeat.read.push(name);
        }
        Some(value)
    }

    fn constant(&mut self) -> Option<Shape> {
        let start = match self.text() {
            Some(text) => text,
            None => {
                let (name, text) = CONSTANTS.into_iter().find(|(name, _)| self.word(name))?;
                // The script gave the name another value, one a line in this loop can't use.
                if self.repeat.as_ref().is_some_and(|r| r.outside.contains_key(name)) {
                    return None;
                }
                text.to_string()
            }
        };
        Some(Shape::Built { start, each: Vec::new() })
    }

    // `<text> & <text> & ...`, where a text can be a path of the item this turn is about.
    fn joined(&mut self) -> Option<Vec<Piece>> {
        let mut pieces = Vec::new();
        loop {
            let start = self.at;
            if self.punct('(') {
                if let Some(inner) = self.joined().filter(|_| self.punct(')') && !matches!(self.peek(), Some(Token::Word(w)) if w == "as")) {
                    pieces.extend(inner);
                    if self.punct('&') {
                        continue;
                    }
                    return Some(pieces);
                }
                self.at = start;
            }
            match self.expression()? {
                Shape::Alias => return None,
                Shape::Posix => pieces.push(Piece::Posix),
                Shape::Bare => pieces.push(Piece::Bare),
                Shape::Text => pieces.push(Piece::Hfs),
                Shape::Built { start, each } => {
                    pieces.push(Piece::Text(start));
                    pieces.extend(each);
                }
            }
            if !self.punct('&') {
                return Some(pieces);
            }
        }
    }

    // `repeat with <name> in <the chosen files>`
    fn repeat(&mut self) -> Option<()> {
        if self.repeat.is_some() || !self.words(&["repeat", "with"]) {
            return None;
        }
        let Some(Token::Word(name)) = self.peek().cloned() else { return None };
        self.at += 1;
        if reserved(&name) || self.vars.contains_key("result") || self.vars.contains_key(&name) || !self.word("in") || self.expression()? != Shape::Alias || !self.request.as_ref()?.multiple {
            return None;
        }
        let texts = self.vars.iter().filter(|(_, value)| matches!(value, Shape::Built { each, .. } if each.is_empty()));
        let mut inside: std::collections::HashMap<_, _> = texts.map(|(name, value)| (name.clone(), value.clone())).collect();
        inside.insert(name, Shape::Alias);
        self.repeat = Some(Repeat { outside: std::mem::replace(&mut self.vars, inside), built: None, read: Vec::new(), adding: false });
        Some(())
    }

    // A line inside `repeat`: `set <text> to <text> & ...` adds to it, any other `set` names something for this turn.
    fn turn(&mut self) -> Option<()> {
        self.repeat.as_mut()?.adding = false;
        if self.word("activate") && first_choose(self.tokens).is_none() {
            self.at = self.tokens.len();
            return Some(());
        }
        if !self.word("set") {
            return None;
        }
        let Some(Token::Word(name)) = self.peek().cloned() else { return None };
        self.at += 1;
        if reserved(&name) || PROPERTIES.contains(&name.as_str()) || !self.word("to") {
            return None;
        }
        let start = self.at;
        let grouped = self.punct('(');
        let adds = self.word(&name) && self.punct('&');
        if !adds {
            self.at = start;
        }
        let pieces = self.joined()?;
        if adds && grouped && !self.punct(')') {
            return None;
        }
        let repeat = self.repeat.as_mut()?;
        if !adds {
            if repeat.outside.contains_key(&name) || self.vars.get(&name) == Some(&Shape::Alias) {
                return None;
            }
            self.vars.insert(name, Shape::Built { start: String::new(), each: pieces });
            return Some(());
        }
        repeat.adding = true;
        match &mut repeat.built {
            Some((built, each)) if *built == name => each.extend(pieces),
            None if matches!(repeat.outside.get(&name), Some(Shape::Built { each, .. }) if each.is_empty()) => {
                repeat.built = Some((name.clone(), pieces));
                self.vars.remove(&name);
            }
            _ => return None,
        }
        (!repeat.read.contains(&name)).then_some(())
    }

    // None when the script isn't one to follow, Some(None) when the loop's result is something else than the text it built.
    fn end_repeat(&mut self) -> Option<Option<Shape>> {
        let repeat = self.repeat.take()?;
        self.vars = repeat.outside;
        let (name, added) = repeat.built?;
        let built = self.vars.get_mut(&name)?;
        if let Shape::Built { each, .. } = built {
            *each = added;
        }
        Some(repeat.adding.then(|| built.clone()))
    }

    fn choose(&mut self, start: usize) -> Option<Shape> {
        if self.request.is_some() {
            return None;
        }
        let folder = if self.word("file") {
            false
        } else if self.word("folder") {
            true
        } else {
            return None;
        };
        let mut request = Request { folder, types: Vec::new(), multiple: false, prompt: None, location: None };
        let mut end = self.tokens[self.at - 1].2;
        loop {
            if self.done() || matches!(self.peek(), Some(Token::Punct(')') | Token::Newline)) || matches!(self.peek(), Some(Token::Word(w)) if w == "as") {
                break;
            }
            if self.words(&["with", "prompt"]) {
                request.prompt = Some(self.text()?);
            } else if !folder && self.words(&["of", "type"]) {
                request.types = match self.text() {
                    Some(one) => vec![one],
                    None => self.list()?,
                };
            } else if self.words(&["default", "location"]) {
                request.location = Some(self.location()?);
            } else if self.word("with") || self.word("without") {
                let on = matches!(&self.tokens[self.at - 1].0, Token::Word(w) if w == "with");
                loop {
                    self.flag(&mut request, on)?;
                    if !(self.punct(',') || self.word("and")) {
                        break;
                    }
                }
            } else {
                let multiple = self.words(&["multiple", "selections", "allowed"]);
                if !multiple && !(self.word("invisibles") || self.words(&["showing", "package", "contents"])) {
                    return None;
                }
                let on = if self.word("true") {
                    true
                } else if self.word("false") {
                    false
                } else {
                    return None;
                };
                request.multiple = if multiple { on } else { request.multiple };
            }
            end = self.tokens[self.at - 1].2;
        }
        self.choose = (start, end);
        self.request = Some(request);
        Some(Shape::Alias)
    }

    fn flag(&mut self, request: &mut Request, on: bool) -> Option<()> {
        if self.words(&["multiple", "selections", "allowed"]) {
            request.multiple = on;
        } else if !(self.word("invisibles") || self.words(&["showing", "package", "contents"])) {
            return None;
        }
        Some(())
    }

    fn list(&mut self) -> Option<Vec<String>> {
        if !self.punct('{') {
            return None;
        }
        let mut items = Vec::new();
        if self.punct('}') {
            return Some(items);
        }
        loop {
            items.push(self.text()?);
            if self.punct('}') {
                return Some(items);
            }
            if !self.punct(',') {
                return None;
            }
        }
    }

    fn location(&mut self) -> Option<String> {
        if self.punct('(') {
            let inner = self.location()?;
            return self.punct(')').then_some(inner);
        }
        if let Some(text) = self.text() {
            return if text.starts_with('/') { Some(text) } else { posix_from_hfs(&text) };
        }
        if self.words(&["posix", "file"]) {
            return self.text();
        }
        if self.word("alias") || self.word("file") {
            return posix_from_hfs(&self.text()?);
        }
        if self.words(&["path", "to"]) {
            let home = std::env::var("HOME").ok()?;
            let folder = if self.word("desktop") {
                self.word("folder");
                format!("{home}/Desktop")
            } else if self.words(&["home", "folder"]) {
                home
            } else if self.words(&["applications", "folder"]) {
                "/Applications".to_string()
            } else {
                let name = ["documents", "downloads", "pictures", "music", "movies"].into_iter().find(|name| self.words(&[name, "folder"]))?;
                format!("{home}/{}{}", name[..1].to_uppercase(), &name[1..])
            };
            self.words(&["from", "user", "domain"]);
            return Some(folder);
        }
        None
    }

    // One line: `set <name> to <expression>`, or an expression, maybe after `return`.
    fn statement(&mut self) -> Option<Shape> {
        if self.word("set") {
            let Some(Token::Word(name)) = self.peek().cloned() else { return None };
            self.at += 1;
            if !self.word("to") {
                return None;
            }
            let value = self.expression()?;
            self.vars.insert(name, value.clone());
            return Some(value);
        }
        self.word("return");
        self.expression()
    }
}

fn osascript(args: &[String], stdin: &mut dyn FnMut() -> Option<String>) -> Verdict {
    let mut lines = Vec::new();
    let mut language = None;
    let mut options = Vec::new();
    let mut at = 0;
    // getopt: options come first, flags can be grouped and a value can be attached (-ss, -eSCRIPT).
    while let Some(arg) = args.get(at) {
        at += 1;
        if arg == "--" {
            break;
        }
        let Some(flags) = arg.strip_prefix('-').filter(|f| !f.is_empty()) else {
            at -= 1;
            break;
        };
        let mut flags = flags.chars();
        while let Some(flag) = flags.next() {
            match flag {
                'i' => options.push("osascript -i".to_string()),
                'e' | 'l' | 's' => {
                    let attached: String = flags.by_ref().collect();
                    let value = match (attached.is_empty(), args.get(at)) {
                        (false, _) => attached,
                        (true, Some(next)) => {
                            at += 1;
                            next.clone()
                        }
                        (true, None) => return Verdict::Other,
                    };
                    match flag {
                        'e' => lines.push(value),
                        'l' => language = Some(value.to_lowercase()),
                        _ => options.push(format!("osascript -s {value}")),
                    }
                }
                // osascript refuses it without running anything.
                _ => return Verdict::Other,
            }
        }
    }
    // Arguments after an -e script go to its `on run` handler, which a choose file script doesn't have.
    let (script, file) = if !lines.is_empty() {
        (lines.join("\n"), None)
    } else if options.iter().any(|o| o == "osascript -i") {
        // Interactive: the script is typed line by line at a prompt.
        return Verdict::Other;
    } else {
        match args.get(at).map(String::as_str) {
            None | Some("-") => match stdin() {
                Some(script) => (script, None),
                None => return Verdict::Other,
            },
            Some(path) => match script_file(path) {
                Some((script, compiled)) => (script, Some((path.to_string(), compiled))),
                None => return Verdict::Other,
            },
        }
    };
    // fixme: placeholder copy
    let javascript = |name| Verdict::Unsupported(format!("unsupported {name} script: osascript -l JavaScript"));
    match language.as_deref() {
        None | Some("applescript") => {}
        Some("javascript") => return jxa_choose(&script).map_or(Verdict::Other, javascript),
        _ => return Verdict::Other,
    }
    let tokens = lex(&script);
    let found = tokens.as_deref().map_or_else(|| mentions_choose(&script), |tokens| first_choose(tokens).or_else(|| nested_choose(tokens)));
    let Some(kind) = found else {
        // A compiled script keeps its language, so one compiled from JavaScript runs as JavaScript without -l.
        return match file {
            Some((_, true)) => jxa_choose(&script).map_or(Verdict::Other, javascript),
            _ => Verdict::Other,
        };
    };
    // fixme: placeholder copy
    let unsupported = |part: &str| Verdict::Unsupported(format!("unsupported {kind} script: {part}"));
    if let Some(option) = options.first() {
        return unsupported(option);
    }
    let Some(tokens) = tokens else {
        // fixme: placeholder copy
        return unsupported("an unterminated string or comment");
    };
    match applescript(&script, &tokens) {
        Ok((request, shape, choose, posix)) => Verdict::Dialog(request, Print::Osascript { shape, choose, posix, file }),
        Err(part) => unsupported(&part),
    }
}

// The script's source and whether it was compiled, which osadecompile turns back into text without running it.
fn script_file(path: &str) -> Option<(String, bool)> {
    let bytes = std::fs::read(path).ok();
    // AppleScript's and JavaScript's compiled formats.
    let compiled = bytes.as_ref().is_none_or(|b| b.starts_with(b"FasdUAS") || b.starts_with(b"JsOsaDAS"));
    if let Some(text) = bytes.as_ref().filter(|_| !compiled).and_then(|b| std::str::from_utf8(b).ok()) {
        return Some((text.strip_prefix('\u{feff}').unwrap_or(text).to_string(), false));
    }
    let output = std::process::Command::new("/usr/bin/osadecompile").arg(path).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
    // It also reads text in other encodings, like Mac Roman; osascript reports a text file's errors with offsets.
    if let Some(output) = output.ok().filter(|o| o.status.success()) {
        return Some((String::from_utf8_lossy(&output.stdout).into_owned(), compiled));
    }
    // Without osadecompile (Linux), text in another encoding still has its file dialog words to find.
    let bytes = bytes?;
    let utf16 = |unit: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].chunks_exact(2).map(|c| unit([c[0], c[1]])).collect::<Vec<_>>());
    Some((
        match bytes.get(..2) {
            Some([0xff, 0xfe]) => utf16(u16::from_le_bytes),
            Some([0xfe, 0xff]) => utf16(u16::from_be_bytes),
            _ => String::from_utf8_lossy(&bytes).into_owned(),
        },
        false,
    ))
}

const JXA_DIALOGS: [&str; 5] = ["chooseFile", "chooseFolder", "chooseFileName", "NSOpenPanel", "NSSavePanel"];

// The first JavaScript for Automation file dialog the script names anywhere, comments and strings included
// (`app["chooseFile"]()`): telling a call from a mention would need a JavaScript parser, and a miss reaches the desktop.
fn jxa_choose(script: &str) -> Option<&'static str> {
    let at = |name: &str| script.match_indices(name).map(|(at, _)| at).find(|&at| !script[at + name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '_'));
    JXA_DIALOGS.into_iter().filter_map(|name| Some((at(name)?, name))).min_by_key(|(at, name)| (*at, std::cmp::Reverse(name.len()))).map(|(_, name)| name)
}

fn balanced(tokens: &[(Token, usize, usize)]) -> bool {
    let mut depth = 0;
    for (token, ..) in tokens {
        depth += match token {
            Token::Punct('(' | '{') => 1,
            Token::Punct(')' | '}') => -1,
            _ => 0,
        };
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

type Answered = (Request, Shape, (usize, usize), Option<(usize, usize)>);

// The dialog an AppleScript asks for and what it prints, or the part of the script the stand-in can't follow.
// `activate` doesn't change what the dialog returns, nor does a tell block, except that System Events has its own POSIX paths.
fn applescript(script: &str, tokens: &[(Token, usize, usize)]) -> Result<Answered, String> {
    let span = |line: &[(Token, usize, usize)]| excerpt(script, line[0].1, line[line.len() - 1].2);
    let is = |line: &[(Token, usize, usize)], at: usize, word: &str| matches!(line.get(at), Some((Token::Word(w), ..)) if w == word);
    let plain = |part: &[(Token, usize, usize)]| balanced(part) && first_choose(part).is_none();
    // Who answers inside a `tell`, given who does around it.
    let told_by = |around: Told, tell: &[(Token, usize, usize)]| {
        let skipped = tell[1..].iter().take_while(|(token, ..)| *token == Token::Punct('(') || matches!(token, Token::Word(w) if w == "the")).count();
        let target = &tell[1 + skipped..];
        let named = |at: usize, names: &[&str]| matches!(target.get(at), Some((Token::Text(text), ..)) if names.iter().any(|name| text.rsplit('/').next().is_some_and(|text| text.eq_ignore_ascii_case(name))));
        if is(target, 0, "me") || is(target, 0, "current") {
            return if around == Told::Script { Told::Script } else { Told::ScriptInSystemEvents };
        }
        if is(target, 0, "application") || is(target, 0, "app") {
            let system_events = named(1, &["System Events", "System Events.app"]) || (is(target, 1, "id") && named(2, &["com.apple.systemevents"]));
            return if system_events { Told::SystemEvents } else { Told::Script };
        }
        // An object of the application around it, like `process "Dock"`.
        around
    };
    let mut open: Vec<&[(Token, usize, usize)]> = Vec::new();
    let mut statements = Vec::new();
    for line in tokens.split(|t| t.0 == Token::Newline).filter(|line| !line.is_empty()) {
        let told = open.iter().filter(|line| is(line, 0, "tell")).fold(Told::Script, |around, line| told_by(around, line));
        let looping = open.iter().any(|line| is(line, 0, "repeat"));
        if is(line, 0, "tell") {
            let mut depth = 0;
            let to = line.iter().enumerate().skip(1).find_map(|(at, (token, ..))| {
                match token {
                    Token::Punct('(' | '{') => depth += 1,
                    Token::Punct(')' | '}') => depth -= 1,
                    Token::Word(w) if w == "to" && depth == 0 => return Some(at),
                    _ => {}
                }
                None
            });
            let target = &line[1..to.unwrap_or(line.len())];
            if target.is_empty() || !plain(target) {
                return Err(span(line));
            }
            match to.map(|to| &line[to + 1..]) {
                None => open.push(line),
                Some([]) => return Err(span(line)),
                Some(rest) if is(rest, 0, "repeat") || is(rest, 0, "end") => return Err(span(line)),
                Some(rest) if is(rest, 0, "activate") && plain(&rest[1..]) && !looping => {}
                Some(rest) => statements.push((rest, told_by(told, line))),
            }
        } else if is(line, 0, "repeat") {
            open.push(line);
            statements.push((line, told));
        } else if is(line, 0, "end") && (line.len() == 1 || (line.len() == 2 && (is(line, 1, "tell") || is(line, 1, "repeat")))) {
            let Some(opened) = open.pop().filter(|opened| line.len() == 1 || opened[0].0 == line[1].0) else { return Err(span(line)) };
            if is(opened, 0, "repeat") {
                statements.push((line, told));
            }
        } else if !(is(line, 0, "activate") && plain(&line[1..])) || looping {
            statements.push((line, told));
        }
    }
    if let Some(line) = open.last() {
        // fixme: placeholder copy
        return Err(format!("{} (no end {})", span(line), if is(line, 0, "tell") { "tell" } else { "repeat" }));
    }
    let mut parser = Script { tokens: &[], at: 0, request: None, choose: (0, 0), posix: None, vars: Default::default(), repeat: None, told: Told::Script };
    let mut last = None;
    let mut repeated = None;
    for (line, told) in statements {
        parser.told = told;
        parser.tokens = line;
        parser.at = 0;
        if is(line, 0, "repeat") {
            repeated = Some(line);
            parser.repeat().filter(|_| parser.done()).ok_or_else(|| span(line))?;
        } else if is(line, 0, "end") {
            last = parser.end_repeat().ok_or_else(|| span(repeated.unwrap_or(line)))?;
        } else if parser.repeat.is_some() {
            parser.turn().filter(|_| parser.done()).ok_or_else(|| span(line))?;
        } else {
            last = Some(parser.statement().filter(|_| parser.done()).ok_or_else(|| span(line))?);
        }
    }
    match (parser.request, last) {
        (Some(request), Some(shape)) => Ok((request, shape, parser.choose, parser.posix)),
        _ => Err(excerpt(script, 0, usize::MAX)),
    }
}

enum Arg {
    Option(&'static str, Option<String>),
    Positional(String),
    // An option the stand-in doesn't know, or a valued one with no value, as written.
    Unknown(String),
}

// GLib options: `--name value` or `--name=value`.
fn options(args: &[String], valued: &[&'static str], flags: &[&'static str]) -> Vec<Arg> {
    let mut found = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let Some(option) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-').filter(|o| !o.is_empty())) else {
            found.push(Arg::Positional(arg.clone()));
            continue;
        };
        let (name, inline) = match option.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (option, None),
        };
        if let Some(valued) = valued.iter().find(|v| **v == name) {
            match inline.or_else(|| rest.next().cloned()) {
                Some(value) => found.push(Arg::Option(valued, Some(value))),
                None => found.push(Arg::Unknown(arg.clone())),
            }
        } else if let Some(flag) = flags.iter().find(|f| **f == name).filter(|_| inline.is_none()) {
            found.push(Arg::Option(flag, None));
        } else {
            found.push(Arg::Unknown(arg.clone()));
        }
    }
    found
}

fn absolute(path: &str) -> String {
    match std::env::current_dir() {
        Ok(cwd) if !path.starts_with('/') => cwd.join(path).to_string_lossy().into_owned(),
        _ => path.to_string(),
    }
}

fn zenity(args: &[String]) -> Verdict {
    let valued = ["filename", "separator", "file-filter", "title", "width", "height", "timeout", "ok-label", "cancel-label", "app-id", "attach", "icon-name", "window-icon"];
    // --confirm-overwrite does nothing without --save, which is refused.
    let flags = ["file-selection", "multiple", "directory", "confirm-overwrite", "modal"];
    let parsed = options(args, &valued, &flags);
    if !parsed.iter().any(|arg| matches!(arg, Arg::Option("file-selection", _))) {
        return Verdict::Other;
    }
    // fixme: placeholder copy
    let unsupported = |what: &str, part: &str| Verdict::Unsupported(format!("unsupported zenity --file-selection {what}: {part}"));
    let mut request = Request { folder: false, types: Vec::new(), multiple: false, prompt: None, location: None };
    let mut separator = "|".to_string();
    let mut timeout = None;
    for arg in parsed {
        let (name, value) = match arg {
            Arg::Option(name, value) => (name, value),
            Arg::Unknown(option) => return unsupported("option", &option),
            Arg::Positional(argument) => return unsupported("argument", &argument),
        };
        match (name, value) {
            ("multiple", _) => request.multiple = true,
            ("directory", _) => request.folder = true,
            ("separator", Some(value)) => separator = value,
            ("timeout", Some(value)) => match value.parse() {
                Ok(seconds) => timeout = Some(seconds),
                Err(_) => return unsupported("option", &format!("--timeout={value}")),
            },
            ("title", value) => request.prompt = value,
            ("filename", Some(value)) if value.contains('/') => {
                request.location = Some(absolute(if value.ends_with('/') { &value } else { value.rsplit_once('/').map_or("/", |(dir, _)| if dir.is_empty() { "/" } else { dir }) }));
            }
            ("file-filter", Some(value)) => {
                let patterns = value.split_once('|').map_or(value.as_str(), |(_, patterns)| patterns);
                request.types.extend(patterns.split(' ').filter(|p| !p.is_empty()).map(str::to_string));
            }
            _ => {}
        }
    }
    Verdict::Dialog(request, Print::Zenity { separator, timeout })
}

fn kdialog(args: &[String]) -> Verdict {
    let valued = ["title", "attach", "embed", "geometry", "icon"];
    let modes = ["getopenfilename", "getexistingdirectory", "getsavefilename", "getsaveurl", "getopenurl", "getexistingdirectoryurl"];
    let flags = [&modes[..], &["multiple", "separate-output"]].concat();
    let parsed = options(args, &valued, &flags);
    if !parsed.iter().any(|arg| matches!(arg, Arg::Option(name, _) if modes.contains(name))) {
        return Verdict::Other;
    }
    // fixme: placeholder copy
    let unsupported = |what: &str, part: &str| Verdict::Unsupported(format!("unsupported kdialog {what}: {part}"));
    let mut request = Request { folder: false, types: Vec::new(), multiple: false, prompt: None, location: None };
    let mut mode = None;
    let mut separate = false;
    let mut positional = Vec::new();
    for arg in parsed {
        match arg {
            Arg::Option(name @ ("getopenfilename" | "getexistingdirectory"), _) if mode.is_none() => {
                mode = Some(name);
                request.folder = name == "getexistingdirectory";
            }
            Arg::Option(name, _) if modes.contains(&name) => return unsupported("option", &format!("--{name}")),
            Arg::Option("multiple", _) => request.multiple = true,
            Arg::Option("separate-output", _) => separate = true,
            Arg::Option("title", value) => request.prompt = value.filter(|t| !t.is_empty()),
            Arg::Option(..) => {}
            Arg::Positional(value) => positional.push(value),
            Arg::Unknown(option) => return unsupported("option", &option),
        }
    }
    if let Some(extra) = positional.get(if request.folder { 1 } else { 2 }) {
        return unsupported("argument", extra);
    }
    request.multiple &= !request.folder;
    if let Some(start) = positional.first().map(|s| s.strip_prefix("file://").unwrap_or(s)).filter(|s| !s.is_empty() && !s.starts_with(':')) {
        let start = absolute(start);
        let dir = if Path::new(&start).is_dir() { start } else { Path::new(&start).parent().map_or("/".into(), |p| p.to_string_lossy().into_owned()) };
        request.location = Some(dir);
    }
    if let Some(filter) = positional.get(1) {
        request.types = if filter.contains('*') {
            filter.split(|c: char| c == '|' || c == '\n' || c.is_whitespace()).map(|t| t.trim_matches(|c| c == '(' || c == ')')).filter(|t| t.contains('*')).map(str::to_string).collect()
        } else {
            filter.split_whitespace().map(str::to_string).collect()
        };
    }
    let multiple = request.multiple;
    Verdict::Dialog(request, Print::Kdialog { separate, multiple })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn run(argv: &[&str], stdin: Option<&str>) -> Verdict {
        osascript(&args(argv), &mut || stdin.map(str::to_string))
    }

    fn osa(lines: &[&str]) -> Verdict {
        let argv: Vec<&str> = lines.iter().flat_map(|line| ["-e", line]).collect();
        run(&argv, None)
    }

    fn dialog(verdict: Verdict) -> (Request, Print) {
        match verdict {
            Verdict::Dialog(request, print) => (request, print),
            other => panic!("not answered: {other:?}"),
        }
    }

    fn shape(verdict: Verdict) -> Shape {
        match dialog(verdict).1 {
            Print::Osascript { shape, .. } => shape,
            other => panic!("not an osascript dialog: {other:?}"),
        }
    }

    fn unsupported(verdict: Verdict) -> String {
        match verdict {
            Verdict::Unsupported(error) => error,
            other => panic!("not refused: {other:?}"),
        }
    }

    #[test]
    fn osascript_recognizes_choose_file_and_folder_scripts() {
        // The real osascript says 15:114 when this dialog is cancelled.
        let (request, print) = dialog(osa(&[r#"POSIX path of (choose file with prompt "Pick a font" of type {"public.font"} default location "/private/tmp/ttdlg")"#]));
        assert_eq!(request, Request { folder: false, types: vec!["public.font".into()], multiple: false, prompt: Some("Pick a font".into()), location: Some("/private/tmp/ttdlg".into()) });
        assert_eq!(print, Print::Osascript { shape: Shape::Posix, choose: (15, 114), posix: Some((0, 10)), file: None });
        assert_eq!(shape(osa(&["choose file"])), Shape::Alias);
        assert_eq!(shape(osa(&["choose file as text"])), Shape::Text);
        assert_eq!(shape(osa(&["return POSIX path of (choose folder)"])), Shape::Posix);
        let (request, _) = dialog(osa(&["choose folder with prompt \"Where?\" with invisibles and multiple selections allowed"]));
        assert!(request.folder && request.multiple);
        assert!(dialog(osa(&["choose file multiple selections allowed true"])).0.multiple);
        assert!(!dialog(osa(&["choose file without multiple selections allowed"])).0.multiple);
        assert_eq!(dialog(osa(&["choose file of type \"ttf\""])).0.types, vec!["ttf"]);
        assert_eq!(dialog(osa(&["choose file of type {\"public.font\", \"ttf\"}"])).0.types, vec!["public.font", "ttf"]);
        assert_eq!(shape(osa(&["(* pick (* one *) *) choose file"])), Shape::Alias);
        assert!(osa(&["choose file", "an argument"]) != Verdict::Other);
        assert_eq!(shape(run(&["-e", "choose file", "an argument", "-s", "s"], None)), Shape::Alias);
        assert_eq!(shape(run(&["-l", "AppleScript", "-echoose file"], None)), Shape::Alias);
    }

    #[test]
    fn osascript_follows_variables_and_several_e_arguments() {
        let (_, print) = dialog(osa(&["set theFile to choose file with prompt \"x\"", "POSIX path of theFile"]));
        assert_eq!(print, Print::Osascript { shape: Shape::Posix, choose: (15, 42), posix: Some((43, 53)), file: None });
        assert_eq!(shape(osa(&["set f to choose file"])), Shape::Alias);
        assert_eq!(shape(osa(&["-- pick one", "choose file ¬", "  with prompt \"a\""])), Shape::Alias);
    }

    #[test]
    fn osascript_answers_dialogs_in_any_tell_block() {
        // The script from issue #103.
        let script = "tell application (path to frontmost application as text)\n  set picked to choose file of type {\"public.font\"}\nend tell\nreturn POSIX path of picked";
        let (request, print) = dialog(osa(&[script]));
        assert_eq!(request.types, vec!["public.font"]);
        assert_eq!(print, Print::Osascript { shape: Shape::Posix, choose: (73, 108), posix: Some((125, 135)), file: None });
        for target in [
            "application \"System Events\"",
            "application (path to frontmost application as text)",
            "application (path to frontmost application)",
            "(path to frontmost application)",
            "application id \"com.apple.Terminal\"",
            "app \"Finder\"",
            "application \"Finder\" of machine \"eppc://x\"",
        ] {
            assert_eq!(shape(osa(&[&format!("tell {target}"), "activate", "set f to (choose file)", "end tell", "return POSIX path of f"])), Shape::Posix, "{target}");
            assert_eq!(shape(osa(&[&format!("tell {target} to POSIX path of (choose file)")])), Shape::Posix, "{target}");
            assert_eq!(shape(osa(&[&format!("tell {target} to activate"), "choose folder"])), Shape::Alias, "{target}");
        }
        assert_eq!(shape(osa(&["tell application \"A\"", "tell application \"B\"", "choose file", "end", "end tell"])), Shape::Alias);
        assert_eq!(shape(osa(&["activate", "activate application \"Terminal\"", "choose file"])), Shape::Alias);
    }

    #[test]
    fn osascript_puts_the_paths_of_several_chosen_files_together_in_a_repeat() {
        let choose = "set picked to choose file with multiple selections allowed";
        let hfs = |path: &str| hfs_path(path, false);
        // Each output is what osascript printed for the same script with a list of two aliases in `picked`.
        for (lines, out) in [
            (&["set out to \"\"", "repeat with f in picked", "set out to out & POSIX path of f & linefeed", "end repeat", "return out"][..], "/no/a\n/no/b\n\n".to_string()),
            (&["set out to \"\"", "repeat with f in picked", "set out to out & POSIX path of f & linefeed", "end repeat"], "/no/a\n/no/b\n\n".into()),
            (&["set Out to \"\"", "repeat with f in picked", "set out to out & (POSIX path of f) & return", "end", "out"], "/no/a\r/no/b\r\n".into()),
            (&["set out to \"x:\"", "repeat with f in picked", "set p to POSIX path of f", "set out to out & p & \"\\n\\t\" & space", "end repeat", "return out as text"], "x:/no/a\n\t /no/b\n\t \n".into()),
            (&["set out to \"\"", "repeat with f in picked", "set out to out & linefeed & (f as text)", "end repeat", "return (out)"], format!("\n{}\n{}\n", hfs("/no/a"), hfs("/no/b"))),
            (&["set nl to linefeed", "set out to \"\"", "repeat with f in picked", "set out to out & (POSIX path of f & nl)", "end repeat", "return out"], "/no/a\n/no/b\n\n".into()),
            (&["tell application \"Finder\"", "set out to \"\"", "repeat with f in picked", "tell me to activate", "set out to out & POSIX path of f", "set out to out & \",\"", "end repeat", "end tell", "return out"], "/no/a,/no/b,\n".into()),
            (&["set out to \"\"", "repeat with f in picked", "set p to (POSIX path of f) as text", "set out to out & p & linefeed", "end repeat", "return out"], "/no/a\n/no/b\n\n".into()),
            (&["set out to \"\"", "repeat with f in picked", "set out to (out & POSIX path of f & linefeed)", "end repeat", "return out"], "/no/a\n/no/b\n\n".into()),
            (&["set space to \"_\"", "set out to \"\"", "repeat with f in picked", "set out to out & (POSIX path of f) & space", "activate", "end repeat", "return out"], "/no/a_/no/b_\n".into()),
        ] {
            let (request, print) = dialog(osa(&[&[choose], lines].concat()));
            assert!(request.multiple);
            assert_eq!(printed(&print, Some(&["/no/a", "/no/b"]), false), (0, out, String::new()), "{lines:?}");
        }
        let (_, print) = dialog(osa(&["set out to \"\"", "repeat with d in (choose folder with multiple selections allowed)", "set out to out & POSIX path of d & linefeed", "end repeat", "return out"]));
        assert_eq!(printed(&print, Some(&["/no/dir", "/"]), true).1, "/no/dir/\n/\n\n");
        for (lines, refused) in [
            (&["set out to \"\"", "repeat with f in picked", "set out to POSIX path of f & out", "end repeat", "return out"][..], "set out to POSIX path of f & out"),
            (&["set out to \"\"", "repeat with f in picked", "set out to out & POSIX path of picked", "end repeat", "return out"], "set out to out & POSIX path of picked"),
            (&["set out to \"\"", "repeat with f in picked", "set seen to out", "set out to out & seen", "end repeat", "return out"], "set out to out & seen"),
            (&["set out to \"\"", "repeat with f in picked", "set out to out & f", "end repeat", "return out"], "set out to out & f"),
            (&["set out to \"\"", "repeat with f in picked", "return POSIX path of f", "end repeat"], "return POSIX path of f"),
            (&["set out to {}", "repeat with f in picked", "end repeat"], "set out to {}"),
            (&["repeat with f in picked", "set p to POSIX path of f", "end repeat", "return p"], "repeat with f in picked"),
            (&["repeat with i from 1 to count of picked", "end repeat"], "repeat with i from 1 to count of picked"),
            (&["set out to \"\"", "repeat with f in picked", "set out to out & POSIX path of f"], "repeat with f in picked (no end repeat)"),
            (&["repeat with f in picked", "end tell"], "end tell"),
            (&["set space to picked", "set out to \"\"", "repeat with f in picked", "set out to out & space", "end repeat", "return out"], "set out to out & space"),
            (&["repeat with file in picked"], "repeat with file in picked (no end repeat)"),
            (&["repeat with file in picked", "end repeat"], "repeat with file in picked"),
            (&["repeat with f in picked", "set name to POSIX path of f", "end repeat"], "set name to POSIX path of f"),
            (&["repeat with f in picked", "activate (choose file)", "end repeat"], "activate (choose file)"),
            (&["set result to \"\"", "repeat with f in picked", "set result to result & POSIX path of f", "end repeat", "return result"], "repeat with f in picked"),
            (&["set out to \"\"", "repeat with f in picked", "set out to out & POSIX path of f & space", "set space to \"_\"", "end repeat", "return out"], "set space to \"_\""),
            (&["set out to \"\"", "tell me to repeat with f in picked", "set out to out & POSIX path of f"], "tell me to repeat with f in picked"),
        ] {
            assert_eq!(unsupported(osa(&[&[choose], lines].concat())), format!("unsupported choose file script: {refused}"));
        }
        assert_eq!(shape(osa(&["set space to choose file", "return space"])), Shape::Alias);
        let (_, print) = dialog(osa(&[choose, "set out to \"\"", "repeat with f in picked", "set out to out & POSIX path of f", "end repeat", "set p to POSIX path of picked", "return out"]));
        assert_eq!(printed(&print, Some(&["/no/a"]), false), (0, "/no/a\n".into(), String::new()));
        let (code, out, err) = printed(&print, Some(&["/no/a", "/no/b"]), false);
        assert!(code == 1 && out.is_empty() && err.contains("Can’t get POSIX path of {alias"), "{err}");
        for last in ["set p to \"x\"", "activate", "tell application \"Finder\" to activate"] {
            assert!(unsupported(osa(&[choose, "set out to \"\"", "repeat with f in picked", "set out to out & POSIX path of f", last, "end repeat"])).starts_with("unsupported choose file script: set picked"), "{last}");
        }
        assert_eq!(unsupported(osa(&["set picked to choose file", "set out to \"\"", "repeat with f in picked", "set out to out & POSIX path of f", "end repeat"])), "unsupported choose file script: repeat with f in picked");
    }

    #[test]
    fn osascript_prints_a_folder_without_its_last_slash_when_system_events_is_asked() {
        let out = |lines: &[&str]| printed(&dialog(osa(lines)).1, Some(&["/no/dir"]), true).1;
        for target in ["application \"System Events\"", "app \"system events\"", "(application \"System Events\")", "the application \"System Events\"", "application \"/System/Library/CoreServices/System Events.app\"", "application id \"com.apple.systemevents\""] {
            assert_eq!(out(&[&format!("tell {target}"), "return POSIX path of (choose folder)", "end tell"]), "/no/dir\n", "{target}");
            assert_eq!(out(&[&format!("tell {target} to POSIX path of (choose folder)")]), "/no/dir\n", "{target}");
        }
        assert_eq!(out(&["tell application \"Finder\" to POSIX path of (choose folder)"]), "/no/dir/\n");
        assert_eq!(out(&["tell application \"System Events\"", "set f to choose folder", "end tell", "return POSIX path of f"]), "/no/dir/\n");
        assert_eq!(out(&["tell application \"System Events\"", "tell process \"Dock\"", "return POSIX path of (choose folder)", "end tell", "end tell"]), "/no/dir\n");
        assert_eq!(out(&["tell application \"System Events\"", "tell first process to return POSIX path of (choose folder)", "end tell"]), "/no/dir\n");
        assert_eq!(out(&["tell application \"System Events\"", "tell application \"Finder\"", "return POSIX path of (choose folder)", "end tell", "end tell"]), "/no/dir/\n");
        assert_eq!(out(&["tell me to return POSIX path of (choose folder)"]), "/no/dir/\n");
        for me in ["me", "current application"] {
            assert_eq!(unsupported(osa(&["tell application \"System Events\"", &format!("tell {me}"), "return POSIX path of (choose folder)", "end tell", "end tell"])), "unsupported choose folder script: return POSIX path of (choose folder)");
        }
        assert_eq!(out(&["tell application \"System Events\"", "set out to \"\"", "repeat with f in (choose folder with multiple selections allowed)", "set out to out & POSIX path of f & \",\"", "end repeat", "end tell", "return out"]), "/no/dir,\n");
    }

    #[test]
    fn osascript_refuses_dialogs_it_cant_answer() {
        for (lines, error) in [
            (&["choose file name"][..], "unsupported choose file name script: choose file name"),
            (&["set f to choose file name with prompt \"Save as\""], "unsupported choose file name script: set f to choose file name with prompt \"Save as\""),
            (&["try", "set f to choose file", "on error", "return \"\"", "end try"], "unsupported choose file script: try"),
            (&["choose file with prompt \"a\" & \"b\""], "unsupported choose file script: choose file with prompt \"a\" & \"b\""),
            (&["set f to choose file", "display dialog (POSIX path of f)"], "unsupported choose file script: display dialog (POSIX path of f)"),
            (&["choose file", "choose folder"], "unsupported choose file script: choose folder"),
            (&["POSIX path of choose file"], "unsupported choose file script: POSIX path of choose file"),
            (&["tell application \"Finder\"", "choose file"], "unsupported choose file script: tell application \"Finder\" (no end tell)"),
            (&["tell application (path to frontmost application", "choose file", "end tell"], "unsupported choose file script: tell application (path to frontmost application"),
            (&["choose file", "end tell"], "unsupported choose file script: end tell"),
            (&["tell (choose folder) to choose file"], "unsupported choose folder script: tell (choose folder) to choose file"),
            (&["choose file default location (path to startup disk)"], "unsupported choose file script: choose file default location (path to startup disk)"),
            (&["set f to «event sysostdf»"], "unsupported choose file script: set f to «event sysostdf»"),
            (&["choose folder with prompt \"unterminated"], "unsupported choose folder script: an unterminated string or comment"),
            (&["if true then", "choose file", "end if"], "unsupported choose file script: if true then"),
        ] {
            assert_eq!(unsupported(osa(lines)), error, "{lines:?}");
        }
        assert_eq!(unsupported(run(&["-s", "o", "-e", "choose file"], None)), "unsupported choose file script: osascript -s o");
        assert_eq!(unsupported(run(&["-ss", "-e", "choose file"], None)), "unsupported choose file script: osascript -s s");
        assert_eq!(unsupported(run(&["-i", "-e", "choose file"], None)), "unsupported choose file script: osascript -i");
        let jxa = "var app = Application.currentApplication(); app.includeStandardAdditions = true; app.chooseFile({ withPrompt: 'chooseFolder' })";
        assert_eq!(unsupported(run(&["-l", "JavaScript", "-e", jxa], None)), "unsupported chooseFile script: osascript -l JavaScript");
        assert_eq!(unsupported(run(&["-l", "JavaScript", "-e", "const app = Application.currentApplication()\napp['chooseFolder']()"], None)), "unsupported chooseFolder script: osascript -l JavaScript");
        assert_eq!(unsupported(run(&["-l", "JavaScript", "-e", "ObjC.import('AppKit'); $.NSOpenPanel.openPanel.runModal"], None)), "unsupported NSOpenPanel script: osascript -l JavaScript");
        assert_eq!(unsupported(osa(&["use framework \"AppKit\"", "set panel to current application's NSOpenPanel's openPanel()"])), "unsupported NSOpenPanel script: use framework \"AppKit\"");
        assert_eq!(unsupported(osa(&["run script \"choose file\""])), "unsupported choose file script: run script \"choose file\"");
        assert_eq!(unsupported(osa(&["do shell script \"osascript -l JavaScript -e 'Application.currentApplication().chooseFileName()'\""])).split(':').next(), Some("unsupported choose file name script"));
        let long = format!("choose file with prompt \"{}\" & \"!\"", "a".repeat(100));
        assert!(unsupported(osa(&[&long])).ends_with("aaa…"));
    }

    #[test]
    fn osascript_passes_everything_without_a_file_dialog_through() {
        for script in [
            "display notification \"hi\"",
            "choose from list {\"a\", \"b\"}",
            "choose color",
            "display dialog \"choose file\"",
            "-- choose file",
            "(* choose folder *) beep",
            "set |choose file| to 1",
            "set label to \"choose file\"",
            "do shell script \"ls\" & \"choose\"",
            "do shell script \"say done\"\ndisplay notification \"Use choose file to add fonts\"",
            "tell application \"Finder\" to get name of every file",
            "do shell script \"ls\"",
            "POSIX path of f",
            "",
        ] {
            assert_eq!(osa(&[script]), Verdict::Other, "{script}");
        }
        assert_eq!(run(&["-l", "JavaScript", "-e", "Application('Finder').name() // chooseFiles"], None), Verdict::Other);
        assert_eq!(unsupported(run(&["-l", "JavaScript", "-e", "var s = x.replace(/\"/g, ''); app.chooseFile()"], None)), "unsupported chooseFile script: osascript -l JavaScript");
        assert_eq!(run(&["-l", "Python", "-e", "choose file"], None), Verdict::Other);
        assert_eq!(run(&["-x", "-e", "choose file"], None), Verdict::Other);
        assert_eq!(run(&["-i"], Some("choose file")), Verdict::Other);
        assert_eq!(run(&[], None), Verdict::Other);
        assert_eq!(run(&["-e"], None), Verdict::Other);
        assert_eq!(run(&["/nonexistent/script.applescript"], None), Verdict::Other);
    }

    #[test]
    fn osascript_reads_scripts_from_files_and_standard_input() {
        let script = "tell application (path to frontmost application)\nreturn POSIX path of (choose file)\nend tell\n";
        let (_, print) = dialog(run(&[], Some(script)));
        assert_eq!(print, Print::Osascript { shape: Shape::Posix, choose: (71, 82), posix: Some((56, 66)), file: None });
        assert_eq!(shape(run(&["-"], Some(script))), Shape::Posix);
        assert_eq!(unsupported(run(&[], Some("choose file name"))), "unsupported choose file name script: choose file name");
        let dir = std::env::temp_dir().join(format!("tt-picker-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let utf16 = dir.join("utf16.applescript").to_string_lossy().into_owned();
        std::fs::write(&utf16, [&[0xff, 0xfe][..], &"choose folder".encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>()].concat()).unwrap();
        assert!(dialog(run(&[&utf16], None)).0.folder);
        let roman = dir.join("roman.applescript").to_string_lossy().into_owned();
        std::fs::write(&roman, b"choose file \xc2\nwith prompt \"x\"").unwrap();
        // osadecompile reads Mac Roman; without it the dialog is still found, and refused.
        match run(&[&roman], None) {
            Verdict::Dialog(request, _) => assert_eq!(request.prompt.as_deref(), Some("x")),
            other => assert!(!Path::new("/usr/bin/osadecompile").exists() && matches!(other, Verdict::Unsupported(_)), "{other:?}"),
        }
        let bom = dir.join("bom.applescript").to_string_lossy().into_owned();
        std::fs::write(&bom, "\u{feff}choose file").unwrap();
        assert_eq!(dialog(run(&[&bom], None)).1, Print::Osascript { shape: Shape::Alias, choose: (0, 11), posix: None, file: Some((bom.clone(), false)) });
        let file = dir.join("pick.applescript").to_string_lossy().into_owned();
        std::fs::write(&file, script).unwrap();
        assert_eq!(dialog(run(&[&file, "an argument"], None)).1, Print::Osascript { shape: Shape::Posix, choose: (71, 82), posix: Some((56, 66)), file: Some((file.clone(), false)) });
        let (code, _, err) = printed(&dialog(run(&[&file], None)).1, None, false);
        assert_eq!((code, err), (1, format!("{file}:71:82: execution error: User canceled. (-128)\n")));
        if Path::new("/usr/bin/osacompile").exists() {
            let compiled = dir.join("pick.scpt").to_string_lossy().into_owned();
            assert!(std::process::Command::new("/usr/bin/osacompile").args(["-o", &compiled, &file]).status().unwrap().success());
            let (_, print) = dialog(run(&[&compiled], None));
            assert_eq!(printed(&print, None, false).2, format!("{compiled}: execution error: User canceled. (-128)\n"));
            std::fs::write(&file, "choose file name").unwrap();
            assert!(std::process::Command::new("/usr/bin/osacompile").args(["-o", &compiled, &file]).status().unwrap().success());
            assert_eq!(unsupported(run(&[&compiled], None)), "unsupported choose file name script: choose file name");
            std::fs::write(&file, "const app = Application.currentApplication()\napp.includeStandardAdditions = true\napp.chooseFile()").unwrap();
            assert!(std::process::Command::new("/usr/bin/osacompile").args(["-l", "JavaScript", "-o", &compiled, &file]).status().unwrap().success());
            assert_eq!(unsupported(run(&[&compiled], None)), "unsupported chooseFile script: osascript -l JavaScript");
            std::fs::write(&file, "display dialog \"hi\"").unwrap();
            assert!(std::process::Command::new("/usr/bin/osacompile").args(["-o", &compiled, &file]).status().unwrap().success());
            assert_eq!(run(&[&compiled], None), Verdict::Other);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn osascript_default_locations() {
        let home = std::env::var("HOME").unwrap();
        let location = |script: &str| dialog(osa(&[script])).0.location;
        assert_eq!(location("choose file default location (path to desktop)"), Some(format!("{home}/Desktop")));
        assert_eq!(location("choose file default location path to downloads folder from user domain"), Some(format!("{home}/Downloads")));
        assert_eq!(location("choose file default location POSIX file \"/tmp\""), Some("/tmp".into()));
        assert_eq!(location(&format!("choose file default location alias \"{}:Users:\"", boot_volume())), Some("/Users".into()));
    }

    fn printed(print: &Print, paths: Option<&[&str]>, folder: bool) -> (i32, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let paths: Option<Vec<String>> = paths.map(|p| p.iter().map(|s| s.to_string()).collect());
        let code = answer(print, paths.as_deref(), folder, &mut out, &mut err);
        (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    #[test]
    fn osascript_prints_what_the_real_one_prints() {
        let dir = std::env::temp_dir().join(format!("tt-picker-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("a b.txt"), "").unwrap();
        std::fs::write(dir.join("c.ttf"), "").unwrap();
        let real = dir.canonicalize().unwrap().to_string_lossy().into_owned();
        let (a, c, sub) = (format!("{real}/a b.txt"), format!("{real}/c.ttf"), format!("{real}/sub"));
        let hfs = |p: &str| hfs_path(p, false);
        let osa = |shape: Shape| Print::Osascript { posix: (shape == Shape::Posix).then_some((0, 10)), shape, choose: (15, 26), file: None };
        assert_eq!(printed(&osa(Shape::Posix), Some(&[&a]), false), (0, format!("{a}\n"), String::new()));
        assert_eq!(printed(&osa(Shape::Posix), Some(&[&sub]), true), (0, format!("{sub}/\n"), String::new()));
        assert_eq!(printed(&osa(Shape::Alias), Some(&[&a, &c]), false).1, format!("alias {}, alias {}\n", hfs(&a), hfs(&c)));
        assert_eq!(printed(&osa(Shape::Alias), Some(&[&sub]), true).1, format!("alias {}:\n", hfs(&sub)));
        assert_eq!(printed(&osa(Shape::Text), Some(&[&a]), false).1, format!("{}\n", hfs(&a)));
        assert_eq!(printed(&osa(Shape::Posix), None, false), (1, String::new(), "15:26: execution error: User canceled. (-128)\n".into()));
        let (code, out, err) = printed(&osa(Shape::Posix), Some(&[&a, &c]), false);
        assert_eq!((code, out), (1, String::new()));
        assert_eq!(err, format!("0:10: execution error: Can’t get POSIX path of {{alias \"{}\", alias \"{}\"}}. (-1728)\n", hfs(&a), hfs(&c)));
        assert!(hfs("/").ends_with(':'));
        assert_eq!(hfs_path("/Volumes/Backup/x:y/z", true), "Backup:x/y:z:");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zenity_file_selection() {
        let (request, print) = dialog(zenity(&args(&["--file-selection", "--title=Pick a font", "--file-filter", "Fonts | *.ttf *.otf", "--file-filter=*.woff", "--multiple", "--separator", ":", "--filename", "/tmp/fonts/a.ttf"])));
        assert_eq!(request, Request { folder: false, types: vec!["*.ttf".into(), "*.otf".into(), "*.woff".into()], multiple: true, prompt: Some("Pick a font".into()), location: Some("/tmp/fonts".into()) });
        assert_eq!(printed(&print, Some(&["/a", "/b"]), false), (0, "/a:/b\n".into(), String::new()));
        let (request, print) = dialog(zenity(&args(&["--file-selection", "--directory", "--filename=/srv/"])));
        assert!(request.folder && request.location.as_deref() == Some("/srv/"));
        assert_eq!(printed(&print, Some(&["/srv/x"]), true), (0, "/srv/x\n".into(), String::new()));
        assert_eq!(printed(&print, None, true), (1, String::new(), String::new()));
        assert_eq!(dialog(zenity(&args(&["--file-selection", "--filename", "a.ttf"]))).0.location, None);
        assert!(matches!(zenity(&args(&["--file-selection", "--confirm-overwrite"])), Verdict::Dialog(..)));
        assert_eq!(dialog(zenity(&args(&["--file-selection", "--timeout=3"]))).1, Print::Zenity { separator: "|".into(), timeout: Some(3) });
        for (refused, error) in [
            (&["--file-selection", "--save"][..], "unsupported zenity --file-selection option: --save"),
            (&["--file-selection", "--confirm-overwrite", "--save"], "unsupported zenity --file-selection option: --save"),
            (&["--save", "--file-selection", "--bogus=1"], "unsupported zenity --file-selection option: --save"),
            (&["--file-selection", "--timeout=soon"], "unsupported zenity --file-selection option: --timeout=soon"),
            (&["--file-selection", "--title"], "unsupported zenity --file-selection option: --title"),
            (&["--file-selection", "extra"], "unsupported zenity --file-selection argument: extra"),
        ] {
            assert_eq!(unsupported(zenity(&args(refused))), error, "{refused:?}");
        }
        for passed in [&["--info", "--text=hi"][..], &["--question"], &["--entry", "--bogus"], &[]] {
            assert_eq!(zenity(&args(passed)), Verdict::Other, "{passed:?}");
        }
    }

    #[test]
    fn kdialog_open_and_directory() {
        let (request, print) = dialog(kdialog(&args(&["--getopenfilename", "/tmp", "*.ttf *.otf|Fonts", "--title", "Pick", "--multiple", "--separate-output"])));
        assert_eq!(request, Request { folder: false, types: vec!["*.ttf".into(), "*.otf".into()], multiple: true, prompt: Some("Pick".into()), location: Some("/tmp".into()) });
        assert_eq!(printed(&print, Some(&["/a", "/b"]), false).1, "/a\n/b\n");
        let (_, print) = dialog(kdialog(&args(&["--getopenfilename", "--multiple"])));
        assert_eq!(printed(&print, Some(&["/a", "/b"]), false).1, "/a /b \n");
        assert_eq!(printed(&print, Some(&["/a"]), false).1, "/a \n");
        let (_, print) = dialog(kdialog(&args(&["-getopenfilename", "-title=Pick"])));
        assert_eq!(printed(&print, Some(&["/a"]), false).1, "/a\n");
        assert_eq!(dialog(kdialog(&args(&["--getopenfilename", ".", "font/ttf font/otf"]))).0.types, vec!["font/ttf", "font/otf"]);
        let (request, print) = dialog(kdialog(&args(&["--getexistingdirectory", "/tmp/nowhere/x"])));
        assert!(request.folder && request.location.as_deref() == Some("/tmp/nowhere"));
        assert_eq!(printed(&print, None, true), (1, String::new(), String::new()));
        for (refused, error) in [
            (&["--getsavefilename", "/tmp"][..], "unsupported kdialog option: --getsavefilename"),
            (&["--getsaveurl"], "unsupported kdialog option: --getsaveurl"),
            (&["--getopenurl"], "unsupported kdialog option: --getopenurl"),
            (&["--getexistingdirectoryurl"], "unsupported kdialog option: --getexistingdirectoryurl"),
            (&["--getopenfilename", "--getexistingdirectory"], "unsupported kdialog option: --getexistingdirectory"),
            (&["--getopenfilename", "--bogus"], "unsupported kdialog option: --bogus"),
            (&["--getopenfilename", "a", "b", "c"], "unsupported kdialog argument: c"),
            (&["--getexistingdirectory", "a", "b"], "unsupported kdialog argument: b"),
        ] {
            assert_eq!(unsupported(kdialog(&args(refused))), error, "{refused:?}");
        }
        for passed in [&["--msgbox", "hi"][..], &["--yesno", "sure?", "--bogus"], &[]] {
            assert_eq!(kdialog(&args(passed)), Verdict::Other, "{passed:?}");
        }
    }

    #[test]
    fn zenity_cancel_honors_its_exit_code_variables() {
        assert_eq!(atoi("3"), 3);
        assert_eq!(atoi(" -2x"), -2);
        assert_eq!(atoi("x"), 0);
    }

    #[test]
    fn tools_are_known_by_the_name_they_run_as() {
        assert_eq!(Tool::from_argv0(OsStr::new("/tmp/x/osascript")), Some(Tool::Osascript));
        assert_eq!(Tool::from_argv0(OsStr::new("zenity")), Some(Tool::Zenity));
        assert_eq!(Tool::from_argv0(OsStr::new("testingterm-engine")), None);
        assert_eq!(Tool::Kdialog.name(), "kdialog");
    }
}
