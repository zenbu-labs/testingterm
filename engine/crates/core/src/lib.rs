pub mod config;
pub mod engine;
pub mod events;
mod font;
mod input;
mod output;
mod profile;
mod pty;
pub mod raster;
mod screen;
mod transport;

use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use config::Config;
use engine::Engine;
use events::Sender;

pub fn connect(config: &Config, events: &Sender) -> Result<(), String> {
    if config.stdio {
        transport::stdio(events.clone());
    }
    if let Some(path) = &config.listen {
        transport::listen(path, events.clone())?;
    }
    Ok(())
}

pub fn headless(config: Config) -> Result<(), String> {
    let (tx, rx) = mpsc::channel();
    let events = Sender::new(tx, Arc::new(|| {}));
    connect(&config, &events)?;
    let mut engine = Engine::new(config, events)?;
    let mut deadline: Option<Instant> = None;
    loop {
        let event = match deadline {
            Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())).ok(),
            None => rx.recv_timeout(Duration::from_secs(3600)).ok(),
        };
        if let Some(event) = event {
            engine.handle(event);
            while let Ok(event) = rx.try_recv() {
                engine.handle(event);
                if engine.quit {
                    break;
                }
            }
        }
        if engine.quit {
            break;
        }
        deadline = engine.tick(Instant::now());
    }
    engine.shutdown();
    Ok(())
}

// fixme: placeholder copy
const HELP: &str = "testingterm-engine: the terminal behind testingterm. Use the testingterm CLI instead.\n\nusage: testingterm-engine --config <json>\n";

pub fn main(run: fn(Config) -> Result<(), String>) {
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

