use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixListener;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::events::{Event, Sender};

static NEXT_CLIENT: AtomicU64 = AtomicU64::new(1);

pub fn stdio(events: Sender) {
    events.send(Event::Connected(0, Box::new(std::io::stdout())));
    std::thread::Builder::new()
        .name("stdin".into())
        .spawn(move || {
            let stdin = std::io::stdin();
            for line in stdin.lock().lines() {
                match line {
                    Ok(line) if !line.trim().is_empty() => events.send(Event::Request(0, line)),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            events.send(Event::Disconnected(0));
        })
        .expect("stdin thread");
}

pub fn listen(path: &str, events: Sender) -> Result<(), String> {
    let _ = std::fs::remove_file(path);
    if let Some(dir) = std::path::Path::new(path).parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let listener = UnixListener::bind(path).map_err(|e| format!("{path}: {e}"))?;
    std::thread::Builder::new()
        .name("listener".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let id = NEXT_CLIENT.fetch_add(1, Ordering::Relaxed);
                let Ok(writer) = stream.try_clone() else { continue };
                events.send(Event::Connected(id, Box::new(writer)));
                let events = events.clone();
                std::thread::spawn(move || {
                    for line in BufReader::new(stream).lines() {
                        match line {
                            Ok(line) if !line.trim().is_empty() => events.send(Event::Request(id, line)),
                            Ok(_) => {}
                            Err(_) => break,
                        }
                    }
                    events.send(Event::Disconnected(id));
                });
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

// The CLI that started this engine waits for this line before it connects, then stops reading. stdout goes to /dev/null so nothing later writes into the closed pipe.
pub fn ready() {
    use std::io::Write;
    use std::os::fd::AsRawFd;
    let _ = std::io::stdout().write_all(b"listening\n").and_then(|_| std::io::stdout().flush());
    if let Ok(null) = std::fs::OpenOptions::new().write(true).open("/dev/null") {
        unsafe { libc::dup2(null.as_raw_fd(), libc::STDOUT_FILENO) };
    }
}
