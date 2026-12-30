use crate::channels::Channels;
use crate::controller_msg::ControllerMsg;
use crate::open_device::OpenDevice;
use crate::running_stream::RunningStream;
use crate::{ClientCounters, EngineConfig, Joined, SpectrumRow, StateEvent};
use crossbeam_channel::{Receiver, select};
use hugin_device::{Converted, Driver, SourceEvent};
use hugin_plugin_api::Registry;
use hugin_proto::{
    Access, ChannelConfig, ClientStats, Command, DemodDesc, EngineState, EngineStats, ServerMsg,
    SpectrumConfig, StateChange, StreamStats,
};
use hugin_types::{ChannelId, ClientId, DeviceArgs, Location, ParamValue};
use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc};
use tracing::{debug, error, info, warn};

/// State changes a connection may fall behind by before it is disconnected.
const EVENT_BACKLOG: usize = 1024;

/// Spectrum rows a connection may fall behind by before it skips some. Rows
/// are megabytes each at large FFT sizes, so this is kept short.
pub(crate) const ROW_BACKLOG: usize = 4;

/// How often a running stream is checked for a receiver that went silent.
const WATCHDOG_PERIOD: Duration = Duration::from_millis(500);

struct ClientEntry {
    name: String,
    access: Access,
    counters: Arc<ClientCounters>,
    direct: mpsc::Sender<ServerMsg>,
}

/// Sole owner of the engine state and of the receiver. Runs on its own
/// thread because device control calls block.
pub(crate) struct Controller {
    started: Instant,
    rx: Receiver<ControllerMsg>,
    drivers: Vec<Box<dyn Driver>>,
    plugins: Registry,
    /// The demodulators on offer, as clients are told of them.
    demods: Vec<DemodDesc>,
    state: EngineState,
    revision: u64,
    next_client: u32,
    clients: HashMap<ClientId, ClientEntry>,
    events: broadcast::Sender<StateEvent>,
    rows: broadcast::Sender<Arc<SpectrumRow>>,
    device: Option<OpenDevice>,
    channels: Channels,
    config: EngineConfig,
    /// Since when the watchdog has seen the running stream go unused.
    unused_since: Option<Instant>,
}

impl Controller {
    pub(crate) fn new(
        rx: Receiver<ControllerMsg>,
        drivers: Vec<Box<dyn Driver>>,
        plugins: Registry,
        config: EngineConfig,
    ) -> Self {
        let (events, _) = broadcast::channel(EVENT_BACKLOG);
        let (rows, _) = broadcast::channel(ROW_BACKLOG);
        // Made once: a demodulator designs its filters to tell its presets.
        let demods = plugins
            .demods()
            .map(|info| DemodDesc {
                id: info.id.into(),
                name: info.name.into(),
                presets: plugins
                    .demod(info.id)
                    .map_or(Vec::new(), |entry| (entry.create)().presets()),
            })
            .collect();
        Controller {
            started: Instant::now(),
            rx,
            drivers,
            plugins,
            demods,
            state: EngineState::default(),
            revision: 0,
            next_client: 1,
            clients: HashMap::new(),
            events,
            rows,
            device: None,
            channels: Channels::default(),
            config,
            unused_since: None,
        }
    }

    pub(crate) fn run(mut self) {
        let watchdog = crossbeam_channel::tick(WATCHDOG_PERIOD);
        loop {
            let source_events = self
                .stream()
                .map(|stream| stream.events.clone())
                .unwrap_or_else(crossbeam_channel::never);

            select! {
                recv(self.rx) -> msg => {
                    let Ok(msg) = msg else { break };
                    if self.on_msg(msg).is_break() {
                        break;
                    }
                }
                recv(source_events) -> event => {
                    // An error means the backend dropped its sink without a word.
                    let event = event
                        .unwrap_or_else(|_| SourceEvent::DeviceGone("the stream ended".into()));
                    self.on_source_event(event);
                }
                recv(watchdog) -> _ => {
                    self.check_stream();
                    self.rest_if_unused();
                }
            }
        }
        // Stop the receiver before the rest of the engine goes away.
        self.stop_stream();
        debug!("controller stopped");
    }

    fn stream(&self) -> Option<&RunningStream> {
        self.device
            .as_ref()
            .and_then(|device| device.stream.as_ref())
    }

    /// Breaks when the engine is to stop.
    fn on_msg(&mut self, msg: ControllerMsg) -> ControlFlow<()> {
        match msg {
            ControllerMsg::Join {
                name,
                access,
                direct,
                reply,
            } => {
                let client_id = ClientId(self.next_client);
                self.next_client += 1;
                let counters = Arc::new(ClientCounters::default());
                let joined = Joined {
                    counters: Arc::clone(&counters),
                    client_id,
                    revision: self.revision,
                    snapshot: self.state.clone(),
                    demods: self.demods.clone(),
                    events: self.events.subscribe(),
                };
                if reply.send(joined).is_ok() {
                    info!(client = %client_id, name, %access, "client joined");
                    self.clients.insert(
                        client_id,
                        ClientEntry {
                            name,
                            access,
                            counters,
                            direct,
                        },
                    );
                }
            }
            ControllerMsg::Cmd { client, req, cmd } => {
                // The one place a listen-only client's commands are refused.
                let may_command = self
                    .clients
                    .get(&client)
                    .is_some_and(|entry| entry.access == Access::Control);
                let result = if !may_command {
                    Err("this client's key may only listen at this engine".to_string())
                } else {
                    self.apply(Some(client), cmd)
                };
                self.send_direct(client, ServerMsg::CmdResult { req, result });
            }
            ControllerMsg::Stats { client, req } => {
                let stats = Box::new(self.stats());
                self.send_direct(client, ServerMsg::Stats { req, stats });
            }
            ControllerMsg::Leave { client } => {
                if let Some(entry) = self.clients.remove(&client) {
                    info!(client = %client, name = entry.name, "client left");
                }
            }
            ControllerMsg::Local { cmd, reply } => {
                let _ = reply.send(self.apply(None, cmd));
            }
            ControllerMsg::Audio { channel, reply } => {
                let audio = self.channels.audio(channel);
                let listens = audio.is_some();
                if reply.send(audio).is_ok() && listens {
                    self.wake();
                }
            }
            ControllerMsg::Rows { reply } => {
                if reply.send(self.rows.subscribe()).is_ok() {
                    self.wake();
                }
            }
            ControllerMsg::Shutdown => return ControlFlow::Break(()),
        }
        ControlFlow::Continue(())
    }

    /// Notices a receiver that stopped without saying so: one that was
    /// unplugged, or whose backend gave up.
    fn check_stream(&mut self) {
        let Some(device) = self.device.as_mut() else {
            return;
        };
        let Some(stream) = device.stream.as_mut() else {
            return;
        };
        // What the backend reported itself is handled first, by `run`.
        if !stream.events.is_empty() {
            return;
        }
        // The stream's own threads only end with the stream, unless they
        // fail. Without a spectrum nothing is seen, so the stream is given
        // up; a channel is shown as not running.
        if stream.spectrum.is_finished() {
            error!("the spectrum thread stopped by itself");
            let reason = "the engine's spectrum thread failed".to_string();
            self.on_source_event(SourceEvent::DeviceGone(reason));
            return;
        }
        let band = Some(stream.band());
        let gone = stream.stalled(device.receiver.is_streaming());
        for state in self.channels.reap_failed(band) {
            self.commit(None, StateChange::ChannelChanged(state));
        }
        if let Some(reason) = gone {
            self.on_source_event(SourceEvent::DeviceGone(reason));
        }
    }

    fn on_source_event(&mut self, event: SourceEvent) {
        match &event {
            SourceEvent::EndOfStream => info!("the source reached its end"),
            SourceEvent::DeviceGone(reason) => warn!(reason, "the receiver stopped delivering"),
        }
        self.stop_stream();
        if let Some(device) = self.device.as_mut() {
            device.wanted = false;
        }
        self.commit_device(None);
    }

    /// Whether anybody takes what the receiver's stream is made into: the
    /// spectrum, or a channel's audio. Being connected is not enough.
    fn in_use(&self) -> bool {
        self.rows.receiver_count() > 0 || self.channels.listened_to()
    }

    /// Puts a receiver that streams for nobody in standby, once that has
    /// gone on for as long as the engine was told to allow. Asked by the
    /// watchdog, at its own pace.
    fn rest_if_unused(&mut self) {
        let Some(allowed) = self.config.standby_after else {
            return;
        };
        if self.stream().is_none() || self.in_use() {
            self.unused_since = None;
            return;
        }
        let since = *self.unused_since.get_or_insert_with(Instant::now);
        if since.elapsed() < allowed {
            return;
        }
        info!("nobody takes what the receiver delivers: standby");
        self.unused_since = None;
        self.stop_stream();
        self.commit_device(None);
    }

    /// Starts a receiver that is in standby: somebody has come for what
    /// it delivers. One that does not start is stopped for good, and
    /// clients are told so.
    fn wake(&mut self) {
        let resting = self
            .device
            .as_ref()
            .is_some_and(|device| device.wanted && device.stream.is_none());
        if !resting {
            return;
        }
        info!("somebody takes what the receiver delivers: out of standby");
        if let Err(reason) = self.start_stream() {
            warn!(reason, "the receiver did not start again");
            if let Some(device) = self.device.as_mut() {
                device.wanted = false;
            }
        }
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
                self.device_mut()?.wanted = true;
                self.commit_device(origin);
                Ok(())
            }
            Command::StopStream => {
                self.device_mut()?.wanted = false;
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
            Command::SetSampleRate(hz) => self.set_sample_rate(origin, hz),
            Command::SetDeviceParam { id, value } => {
                let device = self.device_mut()?;
                device
                    .receiver
                    .set_param(&id, &value)
                    .map_err(|err| err.to_string())?;
                // A setting may move the tuner, as a converter's does.
                if let Some(stream) = &device.stream {
                    let center = device.receiver.center();
                    if stream.state.center_hz() != center {
                        stream.state.retune(center);
                    }
                }
                self.commit_device(origin);
                Ok(())
            }
            Command::SetSpectrum(config) => self.set_spectrum(origin, config),
            Command::SetLocation(location) => {
                if let Some(place) = location
                    && Location::new(place.lat_deg, place.lon_deg).is_none()
                {
                    return Err(format!(
                        "{}, {} is not a place on Earth",
                        place.lat_deg, place.lon_deg
                    ));
                }
                self.commit(origin, StateChange::Location(location));
                Ok(())
            }
            Command::CreateChannel(config) => self.create_channel(origin, config),
            Command::RemoveChannel(id) => {
                self.channels.remove(id)?;
                self.commit(origin, StateChange::ChannelRemoved(id));
                Ok(())
            }
            Command::SetChannelFreq(id, hz) => {
                if !hz.is_finite() {
                    return Err(format!("invalid channel frequency {hz} Hz"));
                }
                let band = self.band();
                let entry = self.channels.get_mut(id)?;
                entry.set_freq(hz);
                let state = entry.state(band);
                self.commit(origin, StateChange::ChannelChanged(state));
                Ok(())
            }
            Command::SetChannelDemod(id, demod) => self.set_channel_demod(origin, id, &demod),
            Command::SetChannelParam { channel, id, value } => {
                self.set_channel_param(origin, channel, &id, &value)
            }
        }
    }

    /// The engine's health in numbers, as of now.
    fn stats(&self) -> EngineStats {
        let mut clients: Vec<ClientStats> = self
            .clients
            .iter()
            .map(|(&id, entry)| ClientStats {
                id,
                name: entry.name.clone(),
                spectrum_rows_missed: entry.counters.spectrum_rows_missed(),
                audio_packets_missed: entry.counters.audio_packets_missed(),
            })
            .collect();
        clients.sort_by_key(|client| client.id);

        let stream = self.stream().map(|stream| {
            let mut workers = vec![stream.spectrum.meter().stats("spectrum".into())];
            workers.extend(self.channels.worker_stats());
            StreamStats {
                sample_rate: stream.state.sample_rate(),
                delivered_samples: stream.state.delivered_samples(),
                lost_samples: stream.state.lost_samples(),
                workers,
            }
        });
        EngineStats {
            uptime_us: self.started.elapsed().as_micros() as u64,
            clients,
            stream,
        }
    }

    fn device_mut(&mut self) -> Result<&mut OpenDevice, String> {
        self.device
            .as_mut()
            .ok_or_else(|| "no device is open".to_string())
    }

    fn set_sample_rate(&mut self, origin: Option<ClientId>, hz: f64) -> Result<(), String> {
        // Refused before the stream is touched, if it can be told.
        let device = self.device_mut()?;
        if !device.receiver.capabilities().sample_rates.contains(&hz) {
            return Err(format!("the receiver has no sample rate {hz} Hz"));
        }
        if device.receiver.sample_rate() == hz {
            return Ok(());
        }
        // The whole stream depends on the rate, so it is rebuilt.
        let was_streaming = device.stream.is_some();
        self.stop_stream();
        let set = self.device_mut()?.receiver.set_sample_rate(hz);
        let restarted = if was_streaming {
            self.start_stream()
        } else {
            Ok(())
        };
        if restarted.is_err() {
            // Not standby: nothing would start it but being asked anew.
            self.device_mut()?.wanted = false;
        }
        // Whatever happened, clients are told how things now stand.
        self.commit_device(origin);
        set.map_err(|err| err.to_string())?;
        restarted
    }

    fn set_spectrum(
        &mut self,
        origin: Option<ClientId>,
        config: SpectrumConfig,
    ) -> Result<(), String> {
        config.validate()?;
        self.commit(origin, StateChange::Spectrum(config));
        if let Some(stream) = self.device.as_mut().and_then(|d| d.stream.as_mut()) {
            stream.set_spectrum(config, self.rows.clone());
        }
        Ok(())
    }

    fn create_channel(
        &mut self,
        origin: Option<ClientId>,
        config: ChannelConfig,
    ) -> Result<(), String> {
        if !config.freq_hz.is_finite() {
            return Err(format!("invalid channel frequency {} Hz", config.freq_hz));
        }
        let demod = self
            .plugins
            .demod(&config.demod)
            .ok_or_else(|| format!("unknown demodulator '{}'", config.demod))?;
        let stream = self.device.as_ref().and_then(|d| d.stream.as_ref());
        let band = stream.map(RunningStream::band);
        let state = self
            .channels
            .create(config.freq_hz, demod, stream)?
            .state(band);
        self.commit(origin, StateChange::ChannelAdded(state));
        Ok(())
    }

    /// Gives a channel another mode. Whether it can run is asked anew:
    /// the other mode may want a rate the receiver's cannot carry.
    fn set_channel_demod(
        &mut self,
        origin: Option<ClientId>,
        id: ChannelId,
        demod: &str,
    ) -> Result<(), String> {
        let stream = self.device.as_ref().and_then(|d| d.stream.as_ref());
        let band = stream.map(RunningStream::band);
        let entry = self.channels.get_mut(id)?;
        let demod = self
            .plugins
            .demod(demod)
            .ok_or_else(|| format!("unknown demodulator '{demod}'"))?;
        // The mode it already has: nothing to start afresh.
        if entry.set_demod(demod, stream) {
            let state = entry.state(band);
            self.commit(origin, StateChange::ChannelChanged(state));
        }
        Ok(())
    }

    fn set_channel_param(
        &mut self,
        origin: Option<ClientId>,
        channel: ChannelId,
        id: &str,
        value: &ParamValue,
    ) -> Result<(), String> {
        let band = self.band();
        let entry = self.channels.get_mut(channel)?;
        entry.set_param(id, value)?;
        let state = entry.state(band);
        self.commit(origin, StateChange::ChannelChanged(state));
        Ok(())
    }

    /// Centre frequency and sample rate of the running stream.
    fn band(&self) -> Option<(f64, f64)> {
        self.stream().map(RunningStream::band)
    }

    fn open_device(&mut self, origin: Option<ClientId>, args: &DeviceArgs) -> Result<(), String> {
        let index = self
            .drivers
            .iter()
            .position(|driver| driver.name() == args.driver)
            .ok_or_else(|| format!("unknown driver '{}'", args.driver))?;
        // What is the converter's is not the driver's to see.
        let (driver_args, lo_hz) = Converted::split_args(args).map_err(|err| err.to_string())?;

        // The current device goes first: hardware backends cannot have the
        // same device open twice.
        let had_device = self.device.is_some();
        self.stop_stream();
        self.device = None;

        let driver = &self.drivers[index];
        let opened = driver.open(&driver_args).and_then(|receiver| match lo_hz {
            Some(lo_hz) => {
                Ok(Box::new(Converted::new(receiver, lo_hz)?) as Box<dyn hugin_device::Receiver>)
            }
            None => Ok(receiver),
        });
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
            wanted: false,
            stream: None,
        });
        info!(driver = args.driver, "device opened");
        self.commit_device(origin);
        Ok(())
    }

    /// Starts streaming. Does nothing if the stream is already running.
    fn start_stream(&mut self) -> Result<(), String> {
        let device = self
            .device
            .as_mut()
            .ok_or_else(|| "no device is open".to_string())?;
        if device.stream.is_some() {
            return Ok(());
        }
        let (stream, sink) = RunningStream::new(
            device.receiver.center(),
            device.receiver.sample_rate(),
            device.receiver.capabilities().realtime,
            self.state.spectrum,
            self.rows.clone(),
        );
        info!(
            rate = stream.state.sample_rate(),
            block_len = stream.fan_out.pool().buffer_len(),
            flow = ?stream.flow,
            "stream starting"
        );
        // Everything that consumes is in place before the first sample.
        self.channels.start_workers(&stream);
        device.stream = Some(stream);
        if let Err(err) = device.receiver.start(Box::new(sink)) {
            self.stop_stream();
            return Err(err.to_string());
        }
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
        self.channels.stop_workers();
        // The stream is closed, so this ends when the queue is empty: what
        // the receiver delivered is shown to the last sample.
        stream.spectrum.finish();
    }

    /// Broadcasts the device as it now is, and every channel whose status
    /// changed with it.
    fn commit_device(&mut self, origin: Option<ClientId>) {
        let device = self.device.as_ref().map(OpenDevice::state);
        self.commit(origin, StateChange::Device(device));
        // `state.channels` mirrors `channels`, in the same order.
        for (index, state) in self.channels.states(self.band()).into_iter().enumerate() {
            if self.state.channels.get(index) != Some(&state) {
                self.commit(origin, StateChange::ChannelChanged(state));
            }
        }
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
            // It is never full: a connection passes on no more questions
            // than there is room for answers to (`DIRECT_QUEUE`), and
            // the controller waits for nobody.
            let _ = entry.direct.try_send(msg);
        }
    }
}
