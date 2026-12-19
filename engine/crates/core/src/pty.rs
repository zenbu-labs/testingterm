use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};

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
#[derive(Clone)]
pub struct Writer {
    pub sink: SharedWriter,
    // The pty's fd for the non-blocking first attempt, or -1 to write everything to `sink` (tests capture it).
    fd: Arc<AtomicI32>,
    queue: Arc<(Mutex<Queue>, Condvar)>,
}

// The fd is shared with the pty reader, which only reads after poll says it can, so O_NONBLOCK is set just for this call.
fn write_nonblocking(fd: i32, bytes: &[u8]) -> usize {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return 0;
    }
    let mut done = 0;
    while done < bytes.len() {
        let n = unsafe { libc::write(fd, bytes[done..].as_ptr().cast(), bytes.len() - done) };
        if n > 0 {
            done += n as usize;
        } else if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
            continue;
        } else {
            break;
        }
    }
    unsafe { libc::fcntl(fd, libc::F_SETFL, flags) };
    done
}

impl Writer {
    pub fn new(sink: Box<dyn Write + Send>, fd: Option<i32>) -> Writer {
        Writer {
            sink: Arc::new(Mutex::new(sink)),
            fd: Arc::new(AtomicI32::new(fd.unwrap_or(-1))),
            queue: Arc::new((Mutex::new(Queue::default()), Condvar::new())),
        }
    }

    #[cfg(test)]
    pub fn capture(&self, sink: Box<dyn Write + Send>) {
        self.fd.store(-1, Ordering::Relaxed);
        *self.sink.lock().unwrap() = sink;
    }

    pub fn write(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let (lock, ready) = &*self.queue;
        let Ok(mut queue) = lock.lock() else { return };
        let mut rest = bytes;
        if !queue.busy && queue.chunks.is_empty() {
            let fd = self.fd.load(Ordering::Relaxed);
            if fd < 0 {
                if let Ok(mut sink) = self.sink.lock() {
                    let _ = sink.write_all(bytes);
                    let _ = sink.flush();
                }
                return;
            }
            rest = &bytes[write_nonblocking(fd, bytes)..];
            if rest.is_empty() {
                return;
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
                Ok(mut sink) => sink.write_all(&chunk).and_then(|_| sink.flush()).is_err(),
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
}

pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    pub writer: Writer,
    killer: Box<dyn ChildKiller + Send + Sync>,
    pub pid: Option<u32>,
    pub program: Program,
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
        let pair = native_pty_system().openpty(size(config.cols, config.rows, cell)).map_err(|e| e.to_string())?;
        mark("openpty");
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
        let child = match pair.slave.spawn_command(command) {
            Ok(child) => Ok(child),
            Err(error) if !config.command.is_empty() && (error.to_string().contains("No viable candidates") || error.to_string().contains("No such file")) => {
                let mut fallback = CommandBuilder::new("/bin/sh");
                // fixme: placeholder copy
                fallback.args(["-c", "printf '%s: command not found\\n' \"$0\"; exit 127", argv[0].as_str()]);
                if let Some(cwd) = config.cwd.clone() {
                    fallback.cwd(cwd);
                }
                pair.slave.spawn_command(fallback)
            }
            Err(error) => Err(error),
        }
        .map_err(|e| {
            let detail = e.to_string();
            if detail.contains("No viable candidates") || detail.contains("No such file") {
                // fixme: placeholder copy
                format!("{}: command not found", argv[0])
            } else {
                // fixme: placeholder copy
                format!("could not start {}: {detail}", argv[0])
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
                            Ok(n) => output.send(Event::Output(buffer[..n].to_vec())),
                        }
                        continue;
                    }
                    if fds[1].revents != 0 {
                        while readable(master_fd, 2) {
                            match reader.read(&mut buffer) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => output.send(Event::Output(buffer[..n].to_vec())),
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

        Ok(Pty { master: pair.master, writer: Writer::new(writer, Some(master_fd)), killer, pid, program })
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
        if let Some(pid) = self.pid {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGHUP);
            }
        }
        let _ = self.killer.kill();
    }
}

fn default_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/sh".into())
}
