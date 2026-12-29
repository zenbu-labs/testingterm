use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use testingterm_core::config::Config;
use testingterm_core::engine::Engine;
use testingterm_core::events::{Event, Sender};

struct App {
    engine: Engine,
    rx: Receiver<Event>,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    last_draw: Instant,
    title: String,
}

impl App {
    fn pump(&mut self, event_loop: &ActiveEventLoop) {
        while let Ok(event) = self.rx.try_recv() {
            self.engine.handle(event);
            if self.engine.quit {
                break;
            }
        }
        if self.engine.quit {
            event_loop.exit();
            return;
        }
        let now = Instant::now();
        let mut deadline = self.engine.tick(now);
        if self.engine.wants_redraw(now) {
            let due = self.last_draw + Duration::from_millis(16);
            if now >= due {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            } else {
                deadline = Some(deadline.map_or(due, |d| d.min(due)));
            }
        }
        event_loop.set_control_flow(match deadline {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        });
    }

    fn draw(&mut self) {
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else { return };
        let frame = self.engine.render(true, self.engine.config.cursor);
        self.engine.shown = self.engine.version();
        self.last_draw = Instant::now();
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else { return };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buffer) = surface.buffer_mut() else { return };
        let (bw, bh) = (size.width as usize, size.height as usize);
        let fit = (bw as f32 / frame.width as f32).min(bh as f32 / frame.height as f32);
        let (dw, dh) = ((frame.width as f32 * fit) as usize, (frame.height as f32 * fit) as usize);
        let (ox, oy) = ((bw - dw.min(bw)) / 2, (bh - dh.min(bh)) / 2);
        let bg = &frame.pixels[0..3];
        let fill = (bg[0] as u32) << 16 | (bg[1] as u32) << 8 | bg[2] as u32;
        for y in 0..bh {
            for x in 0..bw {
                let inside = x >= ox && y >= oy && x < ox + dw && y < oy + dh;
                buffer[y * bw + x] = if inside {
                    let sx = (((x - ox) as f32 / fit) as usize).min(frame.width as usize - 1);
                    let sy = (((y - oy) as f32 / fit) as usize).min(frame.height as usize - 1);
                    let i = (sy * frame.width as usize + sx) * 4;
                    let p = &frame.pixels[i..i + 3];
                    (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32
                } else {
                    fill
                };
            }
        }
        let _ = buffer.present();
    }
}

impl ApplicationHandler<()> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let frame = self.engine.render(true, true);
        let attributes = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(LogicalSize::new(frame.width as f64 / self.engine.config.scale.max(1.0) as f64, frame.height as f64 / self.engine.config.scale.max(1.0) as f64));
        let Ok(window) = event_loop.create_window(attributes) else {
            event_loop.exit();
            return;
        };
        let window = Rc::new(window);
        let Ok(context) = softbuffer::Context::new(window.clone()) else { return };
        let Ok(surface) = softbuffer::Surface::new(&context, window.clone()) else { return };
        window.focus_window();
        self.surface = Some(surface);
        self.window = Some(window);
        self.pump(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _: ()) {
        self.pump(event_loop);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.pump(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                self.engine.shutdown(true);
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => self.draw(),
            WindowEvent::Resized(_) => {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            _ => {}
        }
    }
}

pub fn run(config: Config) -> Result<(), String> {
    let event_loop = EventLoop::<()>::with_user_event().build().map_err(|e| e.to_string())?;
    let proxy = Mutex::new(event_loop.create_proxy());
    let (tx, rx) = mpsc::channel();
    let events = Sender::new(
        tx,
        Arc::new(move || {
            if let Ok(proxy) = proxy.lock() {
                let _ = proxy.send_event(());
            }
        }),
    );
    testingterm_core::connect(&config, &events)?;
    // fixme: placeholder copy
    let title = config.title.clone().unwrap_or_else(|| format!("testingterm — {}", config.command.join(" ")));
    let engine = Engine::new(config, events)?;
    let mut app = App { engine, rx, window: None, surface: None, last_draw: Instant::now(), title };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.engine.shutdown(true);
    Ok(())
}
