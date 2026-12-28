use std::sync::mpsc;
use std::sync::Arc;
use std::time::Instant;

pub type ClientId = u64;

pub enum Event {
    // What the program wrote, and when it was read.
    Output(Instant, Vec<u8>),
    OutputEnd,
    Exited(Option<i32>, Option<String>),
    Request(ClientId, String),
    Connected(ClientId, Box<dyn std::io::Write + Send>),
    Disconnected(ClientId),
}

#[derive(Clone)]
pub struct Sender {
    inner: mpsc::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Sender {
    pub fn new(inner: mpsc::Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) -> Sender {
        Sender { inner, wake }
    }

    pub fn waker(&self) -> Arc<dyn Fn() + Send + Sync> {
        self.wake.clone()
    }

    pub fn send(&self, event: Event) {
        if self.inner.send(event).is_ok() {
            (self.wake)();
        }
    }
}
