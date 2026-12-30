use crate::controller::Controller;
use crate::{EngineConfig, EngineHandle};
use hugin_device::Driver;
use hugin_plugin_api::Registry;
use std::thread::{self, JoinHandle};

/// Owns the controller thread. Dropping it shuts the engine down.
#[derive(Debug)]
pub struct Engine {
    handle: EngineHandle,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// `drivers` are the receiver backends clients can open devices with;
    /// `plugins` holds the demodulators channels can use.
    pub fn start(drivers: Vec<Box<dyn Driver>>, plugins: Registry) -> Engine {
        Self::start_with(drivers, plugins, EngineConfig::default())
    }

    /// As `start`, behaving as `config` says.
    pub fn start_with(
        drivers: Vec<Box<dyn Driver>>,
        plugins: Registry,
        config: EngineConfig,
    ) -> Engine {
        let (tx, rx) = crossbeam_channel::unbounded();
        let thread = thread::Builder::new()
            .name("hugin-controller".into())
            .spawn(move || Controller::new(rx, drivers, plugins, config).run())
            .expect("failed to spawn the controller thread");
        Engine {
            handle: EngineHandle::new(tx),
            thread: Some(thread),
        }
    }

    /// Whether the controller thread is still there. It ends only with
    /// the engine, or by failing; after that no client can be served.
    pub fn is_running(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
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
