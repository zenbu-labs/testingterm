pub mod config;
mod dialog;
pub mod engine;
pub mod events;
pub mod filter;
mod font;
mod frames;
mod h264;
mod input;
mod output;
pub mod picker;
mod profile;
mod pty;
pub mod resume;
mod status;
pub mod raster;
mod screen;
pub mod themes;
mod transport;
mod usage;

use std::sync::mpsc;
use std::time::Instant;

use config::Config;
use engine::Engine;
use events::Sender;

pub fn connect(config: &Config, events: &Sender) -> Result<(), String> {
    if config.stdio {
        transport::stdio(events.clone());
    }
    if let Some(path) = &config.listen {
        transport::listen(path, events.clone())?;
        if !config.stdio {
            transport::ready();
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod waiter {
    use std::sync::Arc;
    use std::time::Instant;

    extern "C" {
        fn pthread_set_qos_class_self_np(qos: u32, relative_priority: i32) -> i32;
    }

    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;

    fn event(ident: usize, filter: i16, flags: u16, fflags: u32, data: isize) -> libc::kevent {
        libc::kevent { ident, filter, flags, fflags, data, udata: std::ptr::null_mut() }
    }

    pub struct Waiter {
        queue: i32,
    }

    impl Waiter {
        pub fn new() -> Waiter {
            unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
            let queue = unsafe { libc::kqueue() };
            let user = event(1, libc::EVFILT_USER, libc::EV_ADD | libc::EV_CLEAR, 0, 0);
            unsafe { libc::kevent(queue, &user, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
            Waiter { queue }
        }

        pub fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
            let queue = self.queue;
            Arc::new(move || {
                let trigger = event(1, libc::EVFILT_USER, 0, libc::NOTE_TRIGGER, 0);
                unsafe { libc::kevent(queue, &trigger, 1, std::ptr::null_mut(), 0, std::ptr::null()) };
            })
        }

        pub fn wait(&self, deadline: Option<Instant>) {
            let mut changes = Vec::new();
            if let Some(at) = deadline {
                let micros = at.saturating_duration_since(Instant::now()).as_micros().min(isize::MAX as u128) as isize;
                changes.push(event(2, libc::EVFILT_TIMER, libc::EV_ADD | libc::EV_ONESHOT, libc::NOTE_USECONDS | libc::NOTE_CRITICAL, micros));
            }
            let mut out = [event(0, 0, 0, 0, 0); 2];
            unsafe { libc::kevent(self.queue, changes.as_ptr(), changes.len() as i32, out.as_mut_ptr(), 2, std::ptr::null()) };
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod waiter {
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Instant;

    pub struct Waiter {
        flag: Arc<(Mutex<bool>, Condvar)>,
    }

    impl Waiter {
        pub fn new() -> Waiter {
            Waiter { flag: Arc::new((Mutex::new(false), Condvar::new())) }
        }

        pub fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
            let flag = self.flag.clone();
            Arc::new(move || {
                *flag.0.lock().unwrap() = true;
                flag.1.notify_one();
            })
        }

        pub fn wait(&self, deadline: Option<Instant>) {
            let mut woken = self.flag.0.lock().unwrap();
            while !*woken {
                match deadline {
                    Some(at) => {
                        let left = at.saturating_duration_since(Instant::now());
                        if left.is_zero() {
                            break;
                        }
                        woken = self.flag.1.wait_timeout(woken, left).unwrap().0;
                    }
                    None => woken = self.flag.1.wait(woken).unwrap(),
                }
            }
            *woken = false;
        }
    }
}

pub fn headless(config: Config) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let waiter = waiter::Waiter::new();
    let events = Sender::new(tx, waiter.waker());
    connect(&config, &events)?;
    let mut engine = Engine::new(config, events)?;
    loop {
        while let Ok(event) = rx.try_recv() {
            engine.handle(event);
            if engine.quit {
                break;
            }
        }
        if engine.quit {
            break;
        }
        let deadline = engine.tick(Instant::now());
        waiter.wait(deadline);
    }
    engine.shutdown(true);
    Ok(())
}

// fixme: placeholder copy
const HELP: &str = "testingterm-engine: the terminal behind testingterm. Use the testingterm CLI instead.\n\nusage: testingterm-engine --config <json>\n";

pub fn main(run: fn(Config) -> Result<(), String>) {
    if let Some(tool) = std::env::args_os().next().as_deref().and_then(picker::Tool::from_argv0) {
        picker::main(tool);
    }
    let mut args = std::env::args().skip(1);
    let mut config_text = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => config_text = args.next(),
            "--version" => {
                println!("{}", env!("CARGO_PKG_VERSION"));
                return;
            }
            _ => {
                eprint!("{HELP}");
                std::process::exit(2);
            }
        }
    }
    let config: Config = match config_text.as_deref().map(serde_json::from_str).transpose() {
        Ok(config) => config.unwrap_or_default(),
        Err(error) => {
            // fixme: placeholder copy
            eprintln!("testingterm-engine: bad --config: {error}");
            std::process::exit(2);
        }
    };
    let result = run(config);
    if let Err(error) = result {
        // fixme: placeholder copy
        eprintln!("testingterm-engine: {error}");
        std::process::exit(1);
    }
}

