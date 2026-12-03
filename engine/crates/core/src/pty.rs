use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};

use crate::config::Config;
use crate::events::{Event, Sender};

pub type SharedWriter = Arc<Mutex<Box<dyn Write + Send>>>;

pub struct Pty {
    master: Box<dyn MasterPty + Send>,
    pub writer: SharedWriter,
    killer: Box<dyn ChildKiller + Send + Sync>,
    pub pid: Option<u32>,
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
    pub fn spawn(config: &Config, cell: (u32, u32), events: Sender) -> Result<Pty, String> {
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
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "testingterm");
        command.env_remove("TERMINFO");
        if std::env::var_os("LANG").is_none() && std::env::var_os("LC_ALL").is_none() {
            command.env("LANG", "en_US.UTF-8");
        }
        for (key, value) in &config.env {
            command.env(key, value);
        }
        let child = pair.slave.spawn_command(command).map_err(|e| format!("could not start {}: {e}", argv[0]))?;
        mark("spawn");
        drop(pair.slave);
        let pid = child.process_id();
        let killer = child.clone_killer();
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;

        let output = events.clone();
        std::thread::Builder::new()
            .name("pty-reader".into())
            .spawn(move || {
                let mut buffer = vec![0u8; 256 * 1024];
                loop {
                    match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => output.send(Event::Output(buffer[..n].to_vec())),
                    }
                }
                output.send(Event::OutputEnd);
            })
            .map_err(|e| e.to_string())?;

        let mut child = child;
        std::thread::Builder::new()
            .name("pty-wait".into())
            .spawn(move || {
                let status = child.wait();
                let (code, signal) = match status {
                    Ok(status) => (Some(status.exit_code() as i32), status.signal().map(str::to_string)),
                    Err(_) => (None, None),
                };
                events.send(Event::Exited(code, signal));
            })
            .map_err(|e| e.to_string())?;

        Ok(Pty { master: pair.master, writer: Arc::new(Mutex::new(writer)), killer, pid })
    }

    pub fn write(&self, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Ok(mut writer) = self.writer.lock() {
            let _ = writer.write_all(bytes);
            let _ = writer.flush();
        }
    }

    pub fn resize(&self, cols: u16, rows: u16, cell: (u32, u32)) {
        let _ = self.master.resize(size(cols, rows, cell));
    }

    pub fn signal(&self, name: &str) -> Result<(), String> {
        let pid = self.pid.ok_or("the program has no process id")? as i32;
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
