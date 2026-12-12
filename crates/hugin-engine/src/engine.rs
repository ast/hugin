use crate::EngineHandle;
use crate::controller::Controller;
use hugin_device::Driver;
use std::thread::{self, JoinHandle};

/// Owns the controller thread. Dropping it shuts the engine down.
#[derive(Debug)]
pub struct Engine {
    handle: EngineHandle,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// `drivers` are the receiver backends clients can open devices with.
    pub fn start(drivers: Vec<Box<dyn Driver>>) -> Engine {
        let (tx, rx) = crossbeam_channel::unbounded();
        let thread = thread::Builder::new()
            .name("hugin-controller".into())
            .spawn(move || Controller::new(rx, drivers).run())
            .expect("failed to spawn the controller thread");
        Engine {
            handle: EngineHandle::new(tx),
            thread: Some(thread),
        }
    }

    pub fn handle(&self) -> EngineHandle {
        self.handle.clone()
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.handle.shutdown();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
