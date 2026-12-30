use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtyPair, PtySize};

use crate::config::Config;
use crate::events::{Event, Sender};
use crate::usage::{self, Reading};

pub type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

#[derive(Default)]
struct Queue {
    chunks: VecDeque<Vec<u8>>,
    // The writer thread holds a chunk it hasn't finished writing.
    busy: bool,
    started: bool,
}

// Writes what the pty takes at once without blocking; a writer thread writes the rest (a clipboard reply can be
// megabytes), so a program that reads its input slowly never stalls the engine. Bytes keep their order either way.
// Each write is cut into `piece`-byte write() calls, like the real terminal's (Ghostty writes 64 bytes at a time), so
// a program reads big input in as many small reads as it would there; 0 writes each one whole.
#[derive(Clone)]
pub struct Writer {
    pub sink: SharedWriter,
    // The pty's fd for the non-blocking first attempt, or -1 to write everything to `sink` (tests capture it).
    fd: Arc<AtomicI32>,
    piece: usize,
    closed: Arc<AtomicBool>,
    queue: Arc<(Mutex<Queue>, Condvar)>,
}

fn pieces(bytes: &[u8], piece: usize) -> std::slice::Chunks<'_, u8> {
    bytes.chunks(if piece == 0 { bytes.len().max(1) } else { piece })
}

// The fd is shared with the pty reader, which only reads after poll says it can, so O_NONBLOCK is set just for this call.
// The pty took part of a piece: the rest of it is its own write, as the real terminal retries it.
fn rest_of_piece(done: usize, piece: usize) -> usize {
    if piece == 0 { 0 } else { (piece - done % piece) % piece }
}

fn write_nonblocking(fd: i32, bytes: &[u8], piece: usize) -> usize {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return 0;
    }
    let mut done = 0;
    'pieces: for piece in pieces(bytes, piece) {
        let mut written = 0;
        while written < piece.len() {
            let n = unsafe { libc::write(fd, piece[written..].as_ptr().cast(), piece.len() - written) };
            if n > 0 {
                written += n as usize;
            } else if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            } else {
                done += written;
                break 'pieces;
            }
        }
        done += written;
    }
    unsafe { libc::fcntl(fd, libc::F_SETFL, flags) };
    done
}

impl Writer {
    pub fn new(sink: Box<dyn Write + Send>, fd: Option<i32>, piece: usize) -> Writer {
        Writer {
            sink: Arc::new(Mutex::new(sink)),
            fd: Arc::new(AtomicI32::new(fd.unwrap_or(-1))),
            piece,
            closed: Arc::new(AtomicBool::new(false)),
            queue: Arc::new((Mutex::new(Queue::default()), Condvar::new())),
        }
    }

    #[cfg(test)]
    pub fn capture(&self, sink: Box<dyn Write + Send>) {
        self.fd.store(-1, Ordering::Relaxed);
        *self.sink.lock().unwrap() = sink;
    }

    // Once the program is gone nothing reads its input, and on Linux the tty would echo it onto the final screen.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
    }

    pub fn write(&self, bytes: &[u8]) {
        if bytes.is_empty() || self.closed.load(Ordering::Relaxed) {
            return;
        }
        let (lock, ready) = &*self.queue;
        let Ok(mut queue) = lock.lock() else { return };
        let mut rest = bytes;
        if !queue.busy && queue.chunks.is_empty() {
            let fd = self.fd.load(Ordering::Relaxed);
            if fd < 0 {
                if let Ok(mut sink) = self.sink.lock() {
                    let _ = self.write_pieces(&mut **sink, bytes);
                }
                return;
            }
            let done = write_nonblocking(fd, bytes, self.piece);
            rest = &bytes[done..];
            if rest.is_empty() {
                return;
            }
            let cut = rest_of_piece(done, self.piece);
            if cut > 0 && cut < rest.len() {
                queue.chunks.push_back(rest[..cut].to_vec());
                rest = &rest[cut..];
            }
        }
        queue.chunks.push_back(rest.to_vec());
        if !queue.started {
            queue.started = true;
            let writer = self.clone();
            if std::thread::Builder::new().name("pty-writer".into()).spawn(move || writer.drain()).is_err() {
                queue.started = false;
                queue.chunks.clear();
                return;
            }
        }
        ready.notify_one();
    }

    fn drain(self) {
        let (lock, ready) = &*self.queue;
        loop {
            let chunk = {
                let Ok(mut queue) = lock.lock() else { return };
                while queue.chunks.is_empty() {
                    queue.busy = false;
                    // Every other copy of the writer is gone (the engine dropped the pty): nothing more can come.
                    if Arc::strong_count(&self.queue) == 1 {
                        return;
                    }
                    queue = match ready.wait_timeout(queue, std::time::Duration::from_secs(1)) {
                        Ok((queue, _)) => queue,
                        Err(_) => return,
                    };
                }
                queue.busy = true;
                queue.chunks.pop_front().unwrap()
            };
            let failed = match self.sink.lock() {
                Ok(mut sink) => self.write_pieces(&mut **sink, &chunk).is_err(),
                Err(_) => true,
            };
            // The pty is gone (the program exited): nothing queued can reach it.
            if failed {
                if let Ok(mut queue) = lock.lock() {
                    queue.chunks.clear();
                }
            }
        }
    }

    fn write_pieces(&self, sink: &mut dyn Write, bytes: &[u8]) -> std::io::Result<()> {
        for piece in pieces(bytes, self.piece) {
            sink.write_all(piece)?;
        }
        sink.flush()
    }
}

const PTY_RETRIES: usize = 5;
const PTY_RETRY_PAUSE: Duration = Duration::from_millis(5);

pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    pub writer: Writer,
    killer: Box<dyn ChildKiller + Send + Sync>,
    pub pid: Option<u32>,
    pub program: Program,
    killed: Arc<AtomicBool>,
}

// The program's pid until the pty-wait thread reaps it; from then on the kernel may give the pid to another process,
// possibly before the engine handles Event::Exited.
#[derive(Clone)]
pub struct Program {
    pid: Option<u32>,
    reaped: Arc<AtomicBool>,
    last: Arc<Mutex<Option<LastReading>>>,
}

// The program's usage read after it exited and before it was reaped, when its counters are final.
#[derive(Clone, Copy)]
pub struct LastReading {
    pub at: Instant,
    pub clock: u64,
    pub reading: Reading,
}

impl Program {
    pub fn new(pid: Option<u32>) -> Program {
        Program { pid, reaped: Arc::new(AtomicBool::new(false)), last: Arc::new(Mutex::new(None)) }
    }

    // Blocks until the program exits, leaving it unreaped so its usage can still be read.
    pub(crate) fn read_at_exit(&self) {
        let Some(pid) = self.pid else { return };
        loop {
            let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
            if unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOWAIT) } == 0 {
                break;
            }
            if std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                return;
            }
        }
        let reading = usage::read(pid, 0);
        let clock = usage::clock();
        *self.last.lock().unwrap() = reading.map(|reading| LastReading { at: Instant::now(), clock, reading });
    }

    pub fn last_reading(&self) -> Option<LastReading> {
        *self.last.lock().unwrap()
    }

    pub fn live_pid(&self) -> Option<u32> {
        self.pid.filter(|_| !self.reaped.load(Ordering::SeqCst))
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn set_reaped(&self) {
        self.reaped.store(true, Ordering::SeqCst);
    }
}

pub fn size(cols: u16, rows: u16, cell: (u32, u32)) -> PtySize {
    PtySize {
        cols,
        rows,
        pixel_width: (cols as u32 * cell.0).min(u16::MAX as u32) as u16,
        pixel_height: (rows as u32 * cell.1).min(u16::MAX as u32) as u16,
    }
}

impl Pty {
    pub fn spawn(config: &Config, cell: (u32, u32), events: Sender, resume_token: Option<&str>) -> Result<Pty, String> {
        let t0 = std::time::Instant::now();
        let debug = std::env::var_os("TESTINGTERM_DEBUG").is_some();
        let mark = |label: &str| if debug { eprintln!("[pty] {label} {:.2}ms", t0.elapsed().as_secs_f64() * 1000.0) };
        let argv = if config.command.is_empty() { vec![default_shell()] } else { config.command.clone() };
        let mut command = CommandBuilder::new(&argv[0]);
        command.args(&argv[1..]);
        let cwd = config.cwd.clone().or_else(|| std::env::current_dir().ok().map(|d| d.to_string_lossy().into_owned()));
        if let Some(cwd) = cwd {
            command.cwd(cwd);
        }
        for (key, value) in config.capabilities.env() {
            match value {
                Some(value) => command.env(key, value),
                None => command.env_remove(key),
            }
        }
        command.env("TERM_PROGRAM", "testingterm");
        // OSC 7577: a terminal must never pass on a token from its own environment.
        match resume_token {
            Some(token) => command.env("OSC7577_TOKEN", token),
            None => command.env_remove("OSC7577_TOKEN"),
        }
        command.env_remove("TERMINFO");
        if std::env::var_os("LANG").is_none() && std::env::var_os("LC_ALL").is_none() {
            command.env("LANG", "en_US.UTF-8");
        }
        for (key, value) in &config.env {
            command.env(key, value);
        }
        // A file dialog the program opens with osascript, zenity or kdialog comes to this terminal instead of the desktop.
        // The program may run in another folder, so a relative socket path is made absolute here, where it was bound.
        if let Some(socket) = config.listen.as_deref().and_then(|s| std::path::absolute(s).ok()) {
            if let Some(dir) = socket.parent().and_then(crate::picker::install) {
                let path = command.get_env("PATH").map_or_else(|| "/usr/bin:/bin:/usr/sbin:/sbin".into(), |p| p.to_os_string());
                if std::env::split_paths(&path).next().as_deref() != Some(dir.as_path()) {
                    command.env("PATH", std::env::join_paths(std::iter::once(dir.clone()).chain(std::env::split_paths(&path))).unwrap_or(path));
                }
                command.env(crate::picker::DIR_ENV, &dir);
                command.env(crate::picker::SOCKET_ENV, &socket);
            }
        }
        let missing = |detail: &str| detail.contains("No viable candidates") || (detail.contains("doesn't exist on the filesystem") && detail.contains("No such file"));
        // fixme: placeholder copy
        let not_found = format!("{}: command not found", argv[0]);
        // Shows why the program did not run, in the terminal, like a shell would.
        let explain = |pair: &PtyPair, message: &str| {
            let mut shell = CommandBuilder::new("/bin/sh");
            shell.args(["-c", "printf '%s\\n' \"$0\"; exit 127", message]);
            if let Some(cwd) = config.cwd.clone() {
                shell.cwd(cwd);
            }
            pair.slave.spawn_command(shell)
        };
        let start = |pair: &PtyPair| match pair.slave.spawn_command(command.clone()) {
            Err(error) if !config.command.is_empty() && missing(&error.to_string()) => explain(pair, &not_found),
            started => started,
        };
        // An io error is a refused terminal or a program that can't run; a failed lookup has an error of its own.
        let open = || native_pty_system().openpty(size(config.cols, config.rows, cell));
        let (pair, child) = spawn_retrying(open, start, |e| e.is::<std::io::Error>()).map_err(|e| e.to_string())?;
        let (pair, child) = child.map(|child| (pair, child)).or_else(|error| {
            let detail = error.to_string();
            if missing(&detail) {
                return Err(not_found.clone());
            }
            // Only what is known to be the program's own fault looks like its exit; a refused terminal must not.
            let interpreter = error.downcast_ref::<std::io::Error>().filter(|e| e.kind() == std::io::ErrorKind::NotFound).and_then(|_| missing_interpreter(&argv[0], command.get_env("PATH"), config.cwd.as_deref()));
            let Some(interpreter) = interpreter.filter(|_| !config.command.is_empty()) else {
                // fixme: placeholder copy
                return Err(format!("could not start {}: {detail}", argv[0]));
            };
            // fixme: placeholder copy
            let message = format!("could not start {}: its interpreter {} does not exist", argv[0], interpreter.escape_debug());
            // On another terminal: macOS shuts this one down when the process that failed to become the program exits.
            match spawn_retrying(open, |pair| explain(pair, &message), |e| e.is::<std::io::Error>()) {
                Ok((pair, Ok(child))) => Ok((pair, child)),
                _ => Err(message),
            }
        })?;
        mark("spawn");
        let slave = pair.slave;
        let pid = child.process_id();
        let killer = child.clone_killer();
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let master_fd = pair.master.as_raw_fd().ok_or("the pty has no file descriptor")?;
        let mut exit_pipe = [0i32; 2];
        if unsafe { libc::pipe(exit_pipe.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let [exit_read, exit_write] = exit_pipe;

        let output = events.clone();
        let killed = Arc::new(AtomicBool::new(false));
        // A program that survives the hangup can go on printing, and nobody takes its output any more.
        let ignored = killed.clone();
        std::thread::Builder::new()
            .name("pty-reader".into())
            .spawn(move || {
                let mut buffer = vec![0u8; 256 * 1024];
                let readable = |fd: i32, timeout: i32| {
                    let mut fds = [libc::pollfd { fd, events: libc::POLLIN, revents: 0 }];
                    unsafe { libc::poll(fds.as_mut_ptr(), 1, timeout) > 0 && fds[0].revents != 0 }
                };
                loop {
                    let mut fds = [
                        libc::pollfd { fd: master_fd, events: libc::POLLIN, revents: 0 },
                        libc::pollfd { fd: exit_read, events: libc::POLLIN, revents: 0 },
                    ];
                    if unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) } < 0 {
                        if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    if fds[0].revents != 0 {
                        match reader.read(&mut buffer) {
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                            Ok(0) | Err(_) => break,
                            Ok(_) if ignored.load(Ordering::Relaxed) => {}
                            Ok(n) => output.send(Event::Output(Instant::now(), buffer[..n].to_vec())),
                        }
                        continue;
                    }
                    if fds[1].revents != 0 {
                        while readable(master_fd, 2) {
                            match reader.read(&mut buffer) {
                                Ok(0) | Err(_) => break,
                                Ok(_) if ignored.load(Ordering::Relaxed) => {}
                            Ok(n) => output.send(Event::Output(Instant::now(), buffer[..n].to_vec())),
                            }
                        }
                        break;
                    }
                }
                drop(slave);
                unsafe { libc::close(exit_read) };
                output.send(Event::OutputEnd);
            })
            .map_err(|e| e.to_string())?;

        let program = Program::new(pid);
        let reaped = program.clone();
        let mut child = child;
        std::thread::Builder::new()
            .name("pty-wait".into())
            .spawn(move || {
                reaped.read_at_exit();
                let status = child.wait();
                reaped.set_reaped();
                let (code, signal) = match status {
                    Ok(status) => (Some(status.exit_code() as i32), status.signal().map(str::to_string)),
                    Err(_) => (None, None),
                };
                events.send(Event::Exited(code, signal));
                unsafe {
                    libc::write(exit_write, [1u8].as_ptr().cast(), 1);
                    libc::close(exit_write);
                }
            })
            .map_err(|e| e.to_string())?;

        Ok(Pty { master: pair.master, writer: Writer::new(writer, Some(master_fd), config.capabilities.write_size()), killer, pid, program, killed })
    }

    pub fn write(&self, bytes: &[u8]) {
        self.writer.write(bytes);
    }

    pub fn resize(&self, cols: u16, rows: u16, cell: (u32, u32)) {
        let _ = self.master.resize(size(cols, rows, cell));
    }

    pub fn signal(&self, name: &str) -> Result<(), String> {
        // fixme: placeholder copy
        let pid = match (self.pid, self.program.live_pid()) {
            (None, _) => return Err("the program has no process id".into()),
            (Some(_), None) => return Err("the program has exited".into()),
            (Some(_), Some(pid)) => pid as i32,
        };
        let signal = match name.trim_start_matches("SIG").to_ascii_uppercase().as_str() {
            "INT" => libc::SIGINT,
            "TERM" => libc::SIGTERM,
            "KILL" => libc::SIGKILL,
            "HUP" => libc::SIGHUP,
            "QUIT" => libc::SIGQUIT,
            "USR1" => libc::SIGUSR1,
            "USR2" => libc::SIGUSR2,
            "STOP" => libc::SIGSTOP,
            "CONT" => libc::SIGCONT,
            "WINCH" => libc::SIGWINCH,
            // fixme: placeholder copy
            other => return Err(format!("unknown signal {other}")),
        };
        if unsafe { libc::kill(pid, signal) } != 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(())
    }

    pub fn kill(&mut self) {
        self.killed.store(true, Ordering::Relaxed);
        if let Some(pid) = self.pid {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGHUP);
            }
        }
        let _ = self.killer.kill();
    }
}

// macOS sometimes refuses a pty ("Device not configured") while other programs' ptys are closing, and grants the next one.
fn open_retrying<T, E>(mut open: impl FnMut() -> Result<T, E>) -> Result<T, E> {
    for _ in 0..PTY_RETRIES {
        if let Ok(pair) = open() {
            return Ok(pair);
        }
        std::thread::sleep(PTY_RETRY_PAUSE);
    }
    open()
}

// The new terminal can also be refused while the program starts, so a failed start is tried again on another one. The program never ran in that case.
fn spawn_retrying<P, C, E>(mut open: impl FnMut() -> Result<P, E>, mut spawn: impl FnMut(&P) -> Result<C, E>, again: impl Fn(&E) -> bool) -> Result<(P, Result<C, E>), E> {
    let mut pair = open_retrying(&mut open)?;
    let mut child = spawn(&pair);
    for _ in 0..PTY_RETRIES {
        if !child.as_ref().is_err_and(&again) {
            break;
        }
        std::thread::sleep(PTY_RETRY_PAUSE);
        // The refused terminal is still open here, so the next one is a different device.
        let Ok(next) = open_retrying(&mut open) else { break };
        pair = next;
        child = spawn(&pair);
    }
    Ok((pair, child))
}

// The interpreter in a script's first line, if that is what does not exist. Windows line endings make it end in "\r".
fn missing_interpreter(program: &str, path: Option<&std::ffi::OsStr>, cwd: Option<&str>) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;
    let cwd = std::path::Path::new(cwd.unwrap_or(""));
    let runs = |file: &std::path::PathBuf| file.is_file() && std::ffi::CString::new(file.as_os_str().as_bytes()).is_ok_and(|file| unsafe { libc::access(file.as_ptr(), libc::X_OK) } == 0);
    // The same lookup as portable-pty's.
    let direct = ["/", "./", "../"].iter().any(|start| program.starts_with(start));
    let file = if direct { Some(cwd.join(program)).filter(runs)? } else { std::env::split_paths(path?).map(|dir| cwd.join(dir).join(program)).find(runs)? };
    let mut start = Vec::new();
    std::fs::File::open(file).ok()?.take(512).read_to_end(&mut start).ok()?;
    let line = start.strip_prefix(b"#!")?.split(|byte| *byte == b'\n').next()?;
    let interpreter = String::from_utf8_lossy(line).trim_start_matches([' ', '\t']).split([' ', '\t']).next()?.to_string();
    let absent = std::fs::metadata(cwd.join(&interpreter)).is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound);
    (!interpreter.is_empty() && absent).then_some(interpreter)
}

fn default_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;

    #[test]
    fn a_write_bigger_than_the_pty_takes_keeps_its_bytes_and_order_in_pieces() {
        let mut fds = [0; 2];
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let mut read = unsafe { std::fs::File::from_raw_fd(fds[0]) };
        let sink = unsafe { std::fs::File::from_raw_fd(fds[1]) };
        let writer = Writer::new(Box::new(sink), Some(fds[1]), 64);
        let first: Vec<u8> = (0..1_000_037u32).map(|i| (i % 251) as u8).collect();
        writer.write(&first);
        writer.write(b"after");
        let mut got = vec![0; first.len() + 5];
        read.read_exact(&mut got).unwrap();
        assert!(got[..first.len()] == first[..]);
        assert_eq!(&got[first.len()..], b"after");
    }

    #[test]
    fn writes_are_cut_into_pieces_and_a_piece_the_pty_took_part_of_is_finished_on_its_own() {
        #[derive(Clone, Default)]
        struct Sizes(Arc<Mutex<Vec<usize>>>);
        impl Write for Sizes {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().push(bytes.len());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let sizes = Sizes::default();
        let writer = Writer::new(Box::new(sizes.clone()), None, 64);
        writer.write(&[b'x'; 150]);
        assert_eq!(*sizes.0.lock().unwrap(), vec![64, 64, 22]);
        assert_eq!((rest_of_piece(100, 64), rest_of_piece(128, 64), rest_of_piece(0, 64), rest_of_piece(100, 0)), (28, 0, 0, 0));
    }

    #[test]
    fn opening_a_pty_is_tried_again_and_still_fails_when_it_never_works() {
        let mut opened = 0;
        let mut open_at = |attempt: usize| {
            opened = 0;
            let result = open_retrying(|| {
                opened += 1;
                if opened == attempt { Ok(opened) } else { Err(opened) }
            });
            (result, opened)
        };
        assert_eq!(open_at(1), (Ok(1), 1));
        assert_eq!(open_at(2), (Ok(2), 2));
        assert_eq!(open_at(usize::MAX), (Err(PTY_RETRIES + 1), PTY_RETRIES + 1), "the last error is reported");
    }

    #[test]
    fn a_failed_start_is_tried_again_on_a_new_terminal_unless_the_program_is_missing() {
        let start = |fails: usize, error: &'static str| {
            let (mut opened, mut started) = (0, 0);
            let open = || {
                opened += 1;
                Ok(opened)
            };
            let spawn = |terminal: &usize| {
                started += 1;
                if started > fails { Ok(*terminal) } else { Err(error) }
            };
            let result = spawn_retrying(open, spawn, |e| *e == "io").unwrap();
            (result, started)
        };
        assert_eq!(start(0, "io"), ((1, Ok(1)), 1));
        assert_eq!(start(2, "io"), ((3, Ok(3)), 3), "each try gets its own terminal");
        assert_eq!(start(1, "missing"), ((1, Err("missing")), 1));
        assert_eq!(start(usize::MAX, "io"), ((PTY_RETRIES + 1, Err("io")), PTY_RETRIES + 1));
        let mut opened = 0;
        let only_one = || {
            opened += 1;
            if opened == 1 { Ok(1) } else { Err("no terminal") }
        };
        assert_eq!(spawn_retrying(only_one, |_| Err::<(), _>("io"), |e| *e == "io"), Ok((1, Err("io"))), "without another terminal the first error is reported");
    }
}
