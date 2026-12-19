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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Alias,
    Posix,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
enum Print {
    // `choose` and `posix` are the UTF-16 ranges osascript names in its errors.
    Osascript { shape: Shape, choose: (usize, usize), posix: Option<(usize, usize)> },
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

pub fn main(tool: Tool) -> ! {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let socket = std::env::var_os(SOCKET_ENV).filter(|s| !s.is_empty());
    let parsed = socket.as_ref().and_then(|_| {
        let args: Option<Vec<String>> = args.iter().map(|a| a.to_str().map(str::to_string)).collect();
        parse(tool, &args?)
    });
    let (Some(socket), Some((request, print))) = (socket, parsed) else { pass_through(tool, &args) };
    let home = std::env::var("HOME").ok();
    let timeout = match &print {
        Print::Zenity { timeout, .. } => timeout.map(std::time::Duration::from_secs),
        _ => None,
    };
    // A terminal that is gone leaves the program to the real tool, as if it had never run under testingterm.
    let Ok(stream) = std::os::unix::net::UnixStream::connect(&socket) else { pass_through(tool, &args) };
    match ask(stream, tool, &request, home.as_deref(), timeout) {
        Ok(paths) => std::process::exit(answer(&print, paths.as_deref(), request.folder, &mut std::io::stdout(), &mut std::io::stderr())),
        // Like zenity when nobody answers before --timeout.
        Err(()) => std::process::exit(["ZENITY_TIMEOUT", "DIALOG_TIMEOUT"].iter().find_map(|v| std::env::var(v).ok()).map_or(5, |v| atoi(&v))),
    }
}

// The paths the test chose, or None when it cancelled or the terminal closed. Err when `timeout` ran out first.
fn ask(mut stream: std::os::unix::net::UnixStream, tool: Tool, request: &Request, home: Option<&str>, timeout: Option<std::time::Duration>) -> Result<Option<Vec<String>>, ()> {
    let _ = stream.set_read_timeout(timeout.filter(|t| !t.is_zero()));
    let message = json!({
        "id": 1, "op": "dialog", "action": "open", "tool": tool.name(), "kind": if request.folder { "folder" } else { "open" },
        "types": request.types, "multiple": request.multiple, "prompt": request.prompt, "location": request.location, "home": home,
    });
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
        if reply.get("id") != Some(&json!(1)) {
            continue;
        }
        if let Some(error) = reply.get("error").and_then(Value::as_str) {
            eprintln!("testingterm: {error}");
        }
        return Ok(reply.get("paths").and_then(Value::as_array).and_then(|paths| paths.iter().map(|p| p.as_str().map(str::to_string)).collect()));
    }
    Ok(None)
}

fn answer(print: &Print, paths: Option<&[String]>, folder: bool, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let code = match (print, paths) {
        (Print::Osascript { choose: (from, to), .. }, None) => {
            let _ = writeln!(err, "{from}:{to}: execution error: User canceled. (-128)");
            1
        }
        (Print::Osascript { shape, posix, .. }, Some(paths)) => {
            let real: Vec<String> = paths.iter().map(|p| std::fs::canonicalize(p).map_or(p.clone(), |r| r.to_string_lossy().into_owned())).collect();
            let hfs: Vec<String> = real.iter().map(|p| hfs_path(p, folder)).collect();
            match shape {
                Shape::Alias => {
                    let _ = writeln!(out, "{}", hfs.iter().map(|h| format!("alias {h}")).collect::<Vec<_>>().join(", "));
                }
                Shape::Text => {
                    let _ = writeln!(out, "{}", hfs.concat());
                }
                Shape::Posix if real.len() > 1 => {
                    let (from, to) = posix.unwrap_or_default();
                    let list = hfs.iter().map(|h| format!("alias \"{h}\"")).collect::<Vec<_>>().join(", ");
                    let _ = writeln!(err, "{from}:{to}: execution error: Can’t get POSIX path of {{{list}}}. (-1728)");
                    return 1;
                }
                Shape::Posix => {
                    let _ = writeln!(out, "{}{}", real[0], if folder && real[0] != "/" { "/" } else { "" });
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

fn atoi(text: &str) -> i32 {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().map_or(0, |n| (sign * n) as i32)
}

fn pass_through(tool: Tool, args: &[OsString]) -> ! {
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

fn parse(tool: Tool, args: &[String]) -> Option<(Request, Print)> {
    match tool {
        Tool::Osascript => osascript(args),
        Tool::Zenity => zenity(args),
        Tool::Kdialog => kdialog(args),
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

// The tokens of the small part of AppleScript a choose file script uses, with their UTF-16 ranges. None for anything else.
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
            '(' if chars.peek() == Some(&'*') => return None,
            '(' | ')' | '{' | '}' | ',' => tokens.push((Token::Punct(c), start, at)),
            c if c.is_alphanumeric() || c == '_' => {
                let mut word = c.to_lowercase().to_string();
                while let Some(&next) = chars.peek().filter(|c| c.is_alphanumeric() || **c == '_') {
                    chars.next();
                    at += next.len_utf16();
                    word.extend(next.to_lowercase());
                }
                tokens.push((Token::Word(word), start, at));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

struct Script<'a> {
    tokens: &'a [(Token, usize, usize)],
    at: usize,
    request: Option<Request>,
    choose: (usize, usize),
    posix: Option<(usize, usize)>,
    vars: std::collections::HashMap<String, Shape>,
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
            self.posix = Some((start, start + "POSIX path".len()));
            match self.primary()? {
                Shape::Alias => Shape::Posix,
                _ => return None,
            }
        } else {
            match self.peek() {
                Some(Token::Word(name)) => {
                    let value = *self.vars.get(name)?;
                    self.at += 1;
                    value
                }
                _ => return None,
            }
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
            Token::Word(name) => {
                let value = *self.vars.get(name)?;
                self.at += 1;
                Some(value)
            }
            _ => None,
        }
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
            self.vars.insert(name, value);
            return Some(value);
        }
        self.word("return");
        self.expression()
    }
}

fn osascript(args: &[String]) -> Option<(Request, Print)> {
    let mut lines = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "-e" => lines.push(rest.next()?.clone()),
            // Options change what osascript prints (-s) or how it runs (-i, -l), wherever they are.
            _ if lines.is_empty() || arg.starts_with('-') => return None,
            // Arguments after the script go to its `on run` handler, which a choose file script doesn't have.
            _ => break,
        }
    }
    if lines.is_empty() {
        return None;
    }
    let script = lines.join("\n");
    let tokens = lex(&script)?;
    let mut statements: Vec<&[(Token, usize, usize)]> = tokens.split(|t| t.0 == Token::Newline).filter(|line| !line.is_empty()).collect();
    let tell = |line: &[(Token, usize, usize)]| matches!(line, [(Token::Word(t), ..), (Token::Word(a), ..), (Token::Text(_), ..), ..] if t == "tell" && a == "application");
    let opens = |line: &&[(Token, usize, usize)]| tell(line) && line.len() == 3;
    let closes = |line: &&[(Token, usize, usize)]| matches!(line, [(Token::Word(e), ..), (Token::Word(t), ..)] if e == "end" && t == "tell");
    let mut depth = 0;
    for line in &statements {
        depth += opens(line) as i32 - closes(line) as i32;
        if depth < 0 {
            return None;
        }
    }
    if depth != 0 {
        return None;
    }
    statements.retain(|line| !opens(line) && !closes(line) && !matches!(line, [(Token::Word(w), ..)] if w == "activate"));
    let mut parser = Script { tokens: &[], at: 0, request: None, choose: (0, 0), posix: None, vars: Default::default() };
    let mut last = None;
    for line in statements {
        let line = if tell(line) && matches!(line.get(3), Some((Token::Word(to), ..)) if to == "to") { &line[4..] } else { line };
        parser.tokens = line;
        parser.at = 0;
        last = Some(parser.statement()?);
        if !parser.done() {
            return None;
        }
    }
    let shape = last?;
    let request = parser.request?;
    Some((request, Print::Osascript { shape, choose: parser.choose, posix: parser.posix }))
}

// GLib options: `--name value` or `--name=value`.
// Unknown options are None, so the call goes to the real tool.
fn options<'a>(args: &'a [String], valued: &[&'static str], flags: &[&'static str]) -> Option<Vec<(&'static str, Option<String>)>> {
    let mut found = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        let Some(option) = arg.strip_prefix("--").or_else(|| arg.strip_prefix('-').filter(|o| !o.is_empty())) else {
            found.push(("", Some(arg.clone())));
            continue;
        };
        let (name, inline) = match option.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (option, None),
        };
        if valued.contains(&name) {
            let value = match inline {
                Some(value) => value,
                None => rest.next()?.clone(),
            };
            found.push((valued[valued.iter().position(|v| *v == name)?], Some(value)));
        } else if let Some(flag) = flags.iter().find(|f| **f == name).filter(|_| inline.is_none()) {
            found.push((flag, None));
        } else {
            return None;
        }
    }
    Some(found)
}

fn absolute(path: &str) -> String {
    match std::env::current_dir() {
        Ok(cwd) if !path.starts_with('/') => cwd.join(path).to_string_lossy().into_owned(),
        _ => path.to_string(),
    }
}

fn zenity(args: &[String]) -> Option<(Request, Print)> {
    let valued = ["filename", "separator", "file-filter", "title", "width", "height", "timeout", "ok-label", "cancel-label", "app-id", "attach", "icon-name", "window-icon"];
    let flags = ["file-selection", "multiple", "directory", "confirm-overwrite", "modal"];
    let mut request = Request { folder: false, types: Vec::new(), multiple: false, prompt: None, location: None };
    let mut separator = "|".to_string();
    let mut timeout = None;
    let mut selecting = false;
    for (name, value) in options(args, &valued, &flags)? {
        match (name, value) {
            ("file-selection", _) => selecting = true,
            ("multiple", _) => request.multiple = true,
            ("directory", _) => request.folder = true,
            ("separator", Some(value)) => separator = value,
            ("timeout", Some(value)) => timeout = Some(value.parse().ok()?),
            ("title", value) => request.prompt = value,
            ("filename", Some(value)) if value.contains('/') => {
                request.location = Some(absolute(if value.ends_with('/') { &value } else { value.rsplit_once('/').map_or("/", |(dir, _)| if dir.is_empty() { "/" } else { dir }) }));
            }
            ("file-filter", Some(value)) => {
                let patterns = value.split_once('|').map_or(value.as_str(), |(_, patterns)| patterns);
                request.types.extend(patterns.split(' ').filter(|p| !p.is_empty()).map(str::to_string));
            }
            ("", _) => return None,
            _ => {}
        }
    }
    selecting.then_some((request, Print::Zenity { separator, timeout }))
}

fn kdialog(args: &[String]) -> Option<(Request, Print)> {
    let valued = ["title", "attach", "embed", "geometry", "icon"];
    let flags = ["getopenfilename", "getexistingdirectory", "multiple", "separate-output"];
    let mut request = Request { folder: false, types: Vec::new(), multiple: false, prompt: None, location: None };
    let mut modes = 0;
    let mut separate = false;
    let mut positional = Vec::new();
    for (name, value) in options(args, &valued, &flags)? {
        match (name, value) {
            ("getopenfilename", _) => modes += 1,
            ("getexistingdirectory", _) => {
                modes += 1;
                request.folder = true;
            }
            ("multiple", _) => request.multiple = true,
            ("separate-output", _) => separate = true,
            ("title", value) => request.prompt = value.filter(|t| !t.is_empty()),
            ("", Some(value)) => positional.push(value),
            _ => {}
        }
    }
    if modes != 1 || positional.len() > if request.folder { 1 } else { 2 } {
        return None;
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
    Some((request.clone(), Print::Kdialog { separate, multiple: request.multiple }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn osa(lines: &[&str]) -> Option<(Request, Print)> {
        let mut argv = Vec::new();
        for line in lines {
            argv.push("-e");
            argv.push(line);
        }
        osascript(&args(&argv))
    }

    fn shape(parsed: &Option<(Request, Print)>) -> Shape {
        match parsed {
            Some((_, Print::Osascript { shape, .. })) => *shape,
            other => panic!("not an osascript dialog: {other:?}"),
        }
    }

    #[test]
    fn osascript_recognizes_choose_file_and_folder_scripts() {
        // The real osascript says 15:114 when this dialog is cancelled.
        let (request, print) = osa(&[r#"POSIX path of (choose file with prompt "Pick a font" of type {"public.font"} default location "/private/tmp/ttdlg")"#]).unwrap();
        assert_eq!(request, Request { folder: false, types: vec!["public.font".into()], multiple: false, prompt: Some("Pick a font".into()), location: Some("/private/tmp/ttdlg".into()) });
        assert_eq!(print, Print::Osascript { shape: Shape::Posix, choose: (15, 114), posix: Some((0, 10)) });
        assert_eq!(shape(&osa(&["choose file"])), Shape::Alias);
        assert_eq!(shape(&osa(&["choose file as text"])), Shape::Text);
        assert_eq!(shape(&osa(&["return POSIX path of (choose folder)"])), Shape::Posix);
        let (request, _) = osa(&["choose folder with prompt \"Where?\" with invisibles and multiple selections allowed"]).unwrap();
        assert!(request.folder && request.multiple);
        assert!(osa(&["choose file multiple selections allowed true"]).unwrap().0.multiple);
        assert!(!osa(&["choose file without multiple selections allowed"]).unwrap().0.multiple);
        assert_eq!(osa(&["choose file of type \"ttf\""]).unwrap().0.types, vec!["ttf"]);
        assert_eq!(osa(&["choose file of type {\"public.font\", \"ttf\"}"]).unwrap().0.types, vec!["public.font", "ttf"]);
    }

    #[test]
    fn osascript_follows_variables_tell_blocks_and_several_e_arguments() {
        let (_, print) = osa(&["set theFile to choose file with prompt \"x\"", "POSIX path of theFile"]).unwrap();
        assert_eq!(print, Print::Osascript { shape: Shape::Posix, choose: (15, 42), posix: Some((43, 53)) });
        assert_eq!(shape(&osa(&["set f to choose file"])), Shape::Alias);
        assert_eq!(shape(&osa(&["tell application \"System Events\"", "activate", "set f to (choose file)", "end tell", "return POSIX path of f"])), Shape::Posix);
        assert_eq!(shape(&osa(&["tell application \"System Events\" to POSIX path of (choose file)"])), Shape::Posix);
        assert_eq!(shape(&osa(&["-- pick one", "choose file ¬", "  with prompt \"a\""])), Shape::Alias);
    }

    #[test]
    fn osascript_default_locations() {
        let home = std::env::var("HOME").unwrap();
        let location = |script: &str| osa(&[script]).unwrap().0.location;
        assert_eq!(location("choose file default location (path to desktop)"), Some(format!("{home}/Desktop")));
        assert_eq!(location("choose file default location path to downloads folder from user domain"), Some(format!("{home}/Downloads")));
        assert_eq!(location("choose file default location POSIX file \"/tmp\""), Some("/tmp".into()));
        assert_eq!(location(&format!("choose file default location alias \"{}:Users:\"", boot_volume())), Some("/Users".into()));
    }

    #[test]
    fn osascript_passes_everything_else_through() {
        for script in [
            "display notification \"hi\"",
            "choose from list {\"a\", \"b\"}",
            "choose file name",
            "choose color",
            "display dialog \"x\"",
            "choose file with prompt \"a\" & \"b\"",
            "set f to choose file\ndisplay dialog (POSIX path of f)",
            "choose file\nchoose folder",
            "POSIX path of choose file",
            "(* c *) choose file",
            "tell application \"Finder\" to get name of every file",
            "do shell script \"ls\"",
            "choose file default location (path to startup disk)",
            "POSIX path of f",
            "",
        ] {
            assert_eq!(osa(&[script]), None, "{script}");
        }
        assert_eq!(osascript(&args(&["script.scpt"])), None);
        assert_eq!(osascript(&args(&["-l", "JavaScript", "-e", "Application.currentApplication()"])), None);
        assert_eq!(osascript(&args(&["-s", "o", "-e", "choose file"])), None);
        assert_eq!(osascript(&args(&["-e", "choose file", "-s", "s"])), None);
        assert!(osascript(&args(&["-e", "choose file", "an argument"])).is_some());
        assert_eq!(osascript(&args(&[])), None);
        assert_eq!(osascript(&args(&["-e"])), None);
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
        let osa = |shape| Print::Osascript { shape, choose: (15, 26), posix: Some((0, 10)) };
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
        let (request, print) = zenity(&args(&["--file-selection", "--title=Pick a font", "--file-filter", "Fonts | *.ttf *.otf", "--file-filter=*.woff", "--multiple", "--separator", ":", "--filename", "/tmp/fonts/a.ttf"])).unwrap();
        assert_eq!(request, Request { folder: false, types: vec!["*.ttf".into(), "*.otf".into(), "*.woff".into()], multiple: true, prompt: Some("Pick a font".into()), location: Some("/tmp/fonts".into()) });
        assert_eq!(printed(&print, Some(&["/a", "/b"]), false), (0, "/a:/b\n".into(), String::new()));
        let (request, print) = zenity(&args(&["--file-selection", "--directory", "--filename=/srv/"])).unwrap();
        assert!(request.folder && request.location.as_deref() == Some("/srv/"));
        assert_eq!(printed(&print, Some(&["/srv/x"]), true), (0, "/srv/x\n".into(), String::new()));
        assert_eq!(printed(&print, None, true), (1, String::new(), String::new()));
        assert_eq!(zenity(&args(&["--file-selection", "--filename", "a.ttf"])).unwrap().0.location, None);
        assert_eq!(zenity(&args(&["--file-selection", "--timeout=3"])).unwrap().1, Print::Zenity { separator: "|".into(), timeout: Some(3) });
        assert_eq!(zenity(&args(&["--file-selection", "--timeout=soon"])), None);
        for passed in [&["--info", "--text=hi"][..], &["--file-selection", "--save"], &["--question"], &["--file-selection", "--bogus"], &["--file-selection", "extra"], &[]] {
            assert_eq!(zenity(&args(passed)), None, "{passed:?}");
        }
    }

    #[test]
    fn kdialog_open_and_directory() {
        let (request, print) = kdialog(&args(&["--getopenfilename", "/tmp", "*.ttf *.otf|Fonts", "--title", "Pick", "--multiple", "--separate-output"])).unwrap();
        assert_eq!(request, Request { folder: false, types: vec!["*.ttf".into(), "*.otf".into()], multiple: true, prompt: Some("Pick".into()), location: Some("/tmp".into()) });
        assert_eq!(printed(&print, Some(&["/a", "/b"]), false).1, "/a\n/b\n");
        let (_, print) = kdialog(&args(&["--getopenfilename", "--multiple"])).unwrap();
        assert_eq!(printed(&print, Some(&["/a", "/b"]), false).1, "/a /b \n");
        assert_eq!(printed(&print, Some(&["/a"]), false).1, "/a \n");
        let (_, print) = kdialog(&args(&["-getopenfilename", "-title=Pick"])).unwrap();
        assert_eq!(printed(&print, Some(&["/a"]), false).1, "/a\n");
        assert_eq!(kdialog(&args(&["--getopenfilename", ".", "font/ttf font/otf"])).unwrap().0.types, vec!["font/ttf", "font/otf"]);
        let (request, print) = kdialog(&args(&["--getexistingdirectory", "/tmp/nowhere/x"])).unwrap();
        assert!(request.folder && request.location.as_deref() == Some("/tmp/nowhere"));
        assert_eq!(printed(&print, None, true), (1, String::new(), String::new()));
        for passed in [&["--msgbox", "hi"][..], &["--getsavefilename", "/tmp"], &["--getopenurl"], &["--getopenfilename", "--getexistingdirectory"], &["--getopenfilename", "a", "b", "c"], &[]] {
            assert_eq!(kdialog(&args(passed)), None, "{passed:?}");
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
