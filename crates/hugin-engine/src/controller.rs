use crate::controller_msg::ControllerMsg;
use crate::open_device::OpenDevice;
use crate::running_stream::RunningStream;
use crate::spectrum_worker::SpectrumWorker;
use crate::stream::{EngineSink, FanOut, FlowMode, SourceState};
use crate::{Joined, SpectrumRow, StateEvent};
use crossbeam_channel::{Receiver, select};
use hugin_device::{Driver, SourceEvent};
use hugin_proto::{ClientMsg, Command, EngineState, ServerMsg, StateChange};
use hugin_types::{ClientId, DeviceArgs};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc};
use tracing::{debug, info, warn};

/// State changes a connection may fall behind by before it is disconnected.
const EVENT_BACKLOG: usize = 1024;

/// Spectrum rows a connection may fall behind by before it skips some.
const ROW_BACKLOG: usize = 64;

/// Frames the spectrum thread may have waiting.
const SPECTRUM_QUEUE: usize = 4;

struct ClientEntry {
    name: String,
    direct: mpsc::UnboundedSender<ServerMsg>,
}

/// Sole owner of the engine state and of the receiver. Runs on its own
/// thread because device control calls block.
pub(crate) struct Controller {
    rx: Receiver<ControllerMsg>,
    drivers: Vec<Box<dyn Driver>>,
    state: EngineState,
    revision: u64,
    next_client: u32,
    clients: HashMap<ClientId, ClientEntry>,
    events: broadcast::Sender<StateEvent>,
    rows: broadcast::Sender<Arc<SpectrumRow>>,
    device: Option<OpenDevice>,
}

impl Controller {
    pub(crate) fn new(rx: Receiver<ControllerMsg>, drivers: Vec<Box<dyn Driver>>) -> Self {
        let (events, _) = broadcast::channel(EVENT_BACKLOG);
        let (rows, _) = broadcast::channel(ROW_BACKLOG);
        Controller {
            rx,
            drivers,
            state: EngineState::default(),
            revision: 0,
            next_client: 1,
            clients: HashMap::new(),
            events,
            rows,
            device: None,
        }
    }

    pub(crate) fn run(mut self) {
        loop {
            let source_events = self
                .device
                .as_ref()
                .and_then(|device| device.stream.as_ref())
                .map(|stream| stream.events.clone())
                .unwrap_or_else(crossbeam_channel::never);

            select! {
                recv(self.rx) -> msg => match msg {
                    Ok(ControllerMsg::Shutdown) | Err(_) => break,
                    Ok(msg) => self.on_msg(msg),
                },
                recv(source_events) -> event => {
                    // An error means the backend dropped its sink without a word.
                    let event = event
                        .unwrap_or_else(|_| SourceEvent::DeviceGone("the stream ended".into()));
                    self.on_source_event(event);
                }
            }
        }
        // Stop the receiver before the rest of the engine goes away.
        self.stop_stream();
        debug!("controller stopped");
    }

    fn on_msg(&mut self, msg: ControllerMsg) {
        match msg {
            ControllerMsg::Join {
                name,
                direct,
                reply,
            } => {
                let client_id = ClientId(self.next_client);
                self.next_client += 1;
                let joined = Joined {
                    client_id,
                    revision: self.revision,
                    snapshot: self.state.clone(),
                    events: self.events.subscribe(),
                    rows: self.rows.subscribe(),
                };
                if reply.send(joined).is_ok() {
                    info!(client = %client_id, name, "client joined");
                    self.clients.insert(client_id, ClientEntry { name, direct });
                }
            }
            ControllerMsg::Client { client, msg } => self.on_client_msg(client, msg),
            ControllerMsg::Leave { client } => {
                if let Some(entry) = self.clients.remove(&client) {
                    info!(client = %client, name = entry.name, "client left");
                }
            }
            ControllerMsg::Local { cmd, reply } => {
                let _ = reply.send(self.apply(None, cmd));
            }
            ControllerMsg::Shutdown => {}
        }
    }

    fn on_client_msg(&mut self, client: ClientId, msg: ClientMsg) {
        match msg {
            ClientMsg::Cmd { req, cmd } => {
                let result = self.apply(Some(client), cmd);
                self.send_direct(client, ServerMsg::CmdResult { req, result });
            }
            // Subscriptions are served by the connection itself.
            ClientMsg::Subscribe { .. }
            | ClientMsg::UpdateSub { .. }
            | ClientMsg::Unsubscribe { .. }
            | ClientMsg::Report(_) => {}
            ClientMsg::Ping(value) => self.send_direct(client, ServerMsg::Pong(value)),
        }
    }

    fn on_source_event(&mut self, event: SourceEvent) {
        match &event {
            SourceEvent::EndOfStream => info!("the source reached its end"),
            SourceEvent::DeviceGone(reason) => warn!(reason, "the receiver stopped delivering"),
        }
        self.stop_stream();
        self.commit_device(None);
    }

    fn apply(&mut self, origin: Option<ClientId>, cmd: Command) -> Result<(), String> {
        match cmd {
            Command::OpenDevice(args) => self.open_device(origin, &args),
            Command::CloseDevice => {
                self.stop_stream();
                if self.device.take().is_some() {
                    self.commit_device(origin);
                }
                Ok(())
            }
            Command::StartStream => {
                self.start_stream()?;
                self.commit_device(origin);
                Ok(())
            }
            Command::StopStream => {
                self.device_mut()?;
                self.stop_stream();
                self.commit_device(origin);
                Ok(())
            }
            Command::SetCenter(hz) => {
                let device = self.device_mut()?;
                let tuned = device
                    .receiver
                    .set_center(hz)
                    .map_err(|err| err.to_string())?;
                if let Some(stream) = &device.stream {
                    stream.state.retune(tuned);
                }
                self.commit_device(origin);
                Ok(())
            }
            Command::SetSampleRate(hz) => {
                // The whole stream depends on the rate, so it is rebuilt.
                let was_streaming = self.device_mut()?.stream.is_some();
                self.stop_stream();
                let result = self.device_mut()?.receiver.set_sample_rate(hz).map(|_| ());
                if was_streaming {
                    self.start_stream()?;
                }
                self.commit_device(origin);
                result.map_err(|err| err.to_string())
            }
            Command::SetDeviceParam { id, value } => {
                let device = self.device_mut()?;
                device
                    .receiver
                    .set_param(&id, &value)
                    .map_err(|err| err.to_string())?;
                self.commit_device(origin);
                Ok(())
            }
            Command::SetSpectrum(config) => {
                config.validate()?;
                self.commit(origin, StateChange::Spectrum(config));
                // A running spectrum thread is replaced by one with the new
                // settings; the stream itself is undisturbed.
                if let Some(stream) = self.device.as_mut().and_then(|d| d.stream.as_mut()) {
                    let tap = stream.fan_out.add_tap(SPECTRUM_QUEUE);
                    stream.spectrum = SpectrumWorker::spawn(tap, config, self.rows.clone());
                }
                Ok(())
            }
            other => Err(format!("command not implemented yet: {other:?}")),
        }
    }

    fn device_mut(&mut self) -> Result<&mut OpenDevice, String> {
        self.device
            .as_mut()
            .ok_or_else(|| "no device is open".to_string())
    }

    fn open_device(&mut self, origin: Option<ClientId>, args: &DeviceArgs) -> Result<(), String> {
        let index = self
            .drivers
            .iter()
            .position(|driver| driver.name() == args.driver)
            .ok_or_else(|| format!("unknown driver '{}'", args.driver))?;

        // The current device goes first: hardware backends cannot have the
        // same device open twice.
        let had_device = self.device.is_some();
        self.stop_stream();
        self.device = None;

        let driver = &self.drivers[index];
        let opened = driver.open(args);
        let info = driver.enumerate().ok().and_then(|devices| {
            devices.into_iter().find(|info| {
                args.get("serial")
                    .is_none_or(|serial| info.serial.as_deref() == Some(serial))
            })
        });

        let receiver = match opened {
            Ok(receiver) => receiver,
            Err(err) => {
                if had_device {
                    self.commit_device(origin);
                }
                return Err(err.to_string());
            }
        };
        self.device = Some(OpenDevice {
            driver: args.driver.clone(),
            label: info
                .as_ref()
                .map_or_else(|| args.driver.clone(), |info| info.label.clone()),
            serial: info.and_then(|info| info.serial),
            receiver,
            stream: None,
        });
        info!(driver = args.driver, "device opened");
        self.commit_device(origin);
        Ok(())
    }

    /// Starts streaming. Does nothing if the stream is already running.
    fn start_stream(&mut self) -> Result<(), String> {
        let spectrum_config = self.state.spectrum;
        let rows = self.rows.clone();
        let device = self.device_mut()?;
        if device.stream.is_some() {
            return Ok(());
        }

        let rate = device.receiver.sample_rate();
        // Blocks of 3 to 6 ms: short enough for prompt retunes, long enough
        // to keep the per-block overhead negligible.
        let block_len = ((rate / 200.0) as usize)
            .next_power_of_two()
            .clamp(4096, 1 << 16);
        let flow = if device.receiver.capabilities().realtime {
            FlowMode::Realtime
        } else {
            FlowMode::Lossless
        };

        let fan_out = FanOut::new(block_len);
        let state = Arc::new(SourceState::new(device.receiver.center(), rate));
        let (event_tx, events) = crossbeam_channel::unbounded();
        let spectrum =
            SpectrumWorker::spawn(fan_out.add_tap(SPECTRUM_QUEUE), spectrum_config, rows);
        let sink = EngineSink::new(Arc::clone(&fan_out), Arc::clone(&state), flow, event_tx);

        device
            .receiver
            .start(Box::new(sink))
            .map_err(|err| err.to_string())?;
        device.stream = Some(RunningStream {
            fan_out,
            state,
            events,
            spectrum,
        });
        info!(rate, block_len, ?flow, "stream started");
        Ok(())
    }

    /// Stops streaming, if a stream is running.
    fn stop_stream(&mut self) {
        let Some(device) = self.device.as_mut() else {
            return;
        };
        let Some(stream) = device.stream.take() else {
            return;
        };
        // The backend first, so that nothing is written once the consumers
        // go away. A source that ended by itself reports that it is not
        // streaming, which is fine.
        let _ = device.receiver.stop();
        stream.fan_out.close();
        info!(
            delivered = stream.state.delivered_samples(),
            lost = stream.state.lost_samples(),
            "stream stopped"
        );
        drop(stream.spectrum);
    }

    /// Broadcasts the device as it now is.
    fn commit_device(&mut self, origin: Option<ClientId>) {
        let device = self.device.as_ref().map(OpenDevice::state);
        self.commit(origin, StateChange::Device(device));
    }

    /// Applies a change to the state and broadcasts it to every client.
    fn commit(&mut self, origin: Option<ClientId>, change: StateChange) {
        self.revision += 1;
        change.clone().apply(&mut self.state);
        // An error only means that no client is connected.
        let _ = self.events.send(StateEvent {
            rev: self.revision,
            origin,
            change,
        });
    }

    fn send_direct(&self, client: ClientId, msg: ServerMsg) {
        if let Some(entry) = self.clients.get(&client) {
            // An error means the connection is closing; its Leave follows.
            let _ = entry.direct.send(msg);
        }
    }
}
