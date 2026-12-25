use crate::channel_entry::ChannelEntry;
use crate::channel_worker::{ChannelCtl, ChannelWorker};
use crate::controller_msg::ControllerMsg;
use crate::open_device::OpenDevice;
use crate::running_stream::RunningStream;
use crate::spectrum_worker::SpectrumWorker;
use crate::stream::{EngineSink, FanOut, FlowMode, SourceState};
use crate::{AudioPacket, ClientCounters, Joined, SpectrumRow, StateEvent};
use crossbeam_channel::{Receiver, select};
use hugin_device::{Converted, Driver, SourceEvent};
use hugin_plugin_api::Registry;
use hugin_proto::{
    Access, ChannelConfig, ClientMsg, ClientStats, Command, DemodDesc, EngineState, EngineStats,
    ServerMsg, StateChange, StreamStats,
};
use hugin_types::{ChannelId, ClientId, DeviceArgs, Location, ParamValue};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, mpsc};
use tracing::{debug, error, info, warn};

/// State changes a connection may fall behind by before it is disconnected.
const EVENT_BACKLOG: usize = 1024;

/// Spectrum rows a connection may fall behind by before it skips some. Rows
/// are megabytes each at large FFT sizes, so this is kept short.
pub(crate) const ROW_BACKLOG: usize = 4;

/// Audio packets (20 ms each) a connection may fall behind by.
const AUDIO_BACKLOG: usize = 32;

/// How much of the stream the spectrum thread may have waiting. One frame
/// too many restarts its window, which then takes a whole FFT length to fill
/// again, so this is generous: it has to cover the longest transform and a
/// thread that is not scheduled for a while.
const SPECTRUM_QUEUE_S: f64 = 0.25;

/// How often a running stream is checked for a receiver that went silent.
const WATCHDOG_PERIOD: Duration = Duration::from_millis(500);

/// A real-time receiver that delivers nothing for this long is taken to be
/// gone.
const STALL_TIMEOUT: Duration = Duration::from_secs(2);

/// Frames a channel thread may have waiting: about 100 ms.
const CHANNEL_QUEUE: usize = 20;

const MAX_CHANNELS: usize = 8;

/// Frames the spectrum thread may have waiting: `SPECTRUM_QUEUE_S` of them.
fn spectrum_queue(sample_rate: f64, block_len: usize) -> usize {
    ((SPECTRUM_QUEUE_S * sample_rate / block_len as f64).ceil() as usize).max(8)
}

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
    state: EngineState,
    revision: u64,
    next_client: u32,
    next_channel: u32,
    clients: HashMap<ClientId, ClientEntry>,
    events: broadcast::Sender<StateEvent>,
    rows: broadcast::Sender<Arc<SpectrumRow>>,
    device: Option<OpenDevice>,
    channels: Vec<ChannelEntry>,
}

impl Controller {
    pub(crate) fn new(
        rx: Receiver<ControllerMsg>,
        drivers: Vec<Box<dyn Driver>>,
        plugins: Registry,
    ) -> Self {
        let (events, _) = broadcast::channel(EVENT_BACKLOG);
        let (rows, _) = broadcast::channel(ROW_BACKLOG);
        Controller {
            started: Instant::now(),
            rx,
            drivers,
            plugins,
            state: EngineState::default(),
            revision: 0,
            next_client: 1,
            next_channel: 1,
            clients: HashMap::new(),
            events,
            rows,
            device: None,
            channels: Vec::new(),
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
                recv(watchdog) -> _ => self.check_stream(),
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

    fn on_msg(&mut self, msg: ControllerMsg) {
        match msg {
            ControllerMsg::Join {
                name,
                access,
                direct,
                reply,
            } => {
                let client_id = ClientId(self.next_client);
                self.next_client += 1;
                let demods = self.demod_descs();
                let counters = Arc::new(ClientCounters::default());
                let joined = Joined {
                    counters: Arc::clone(&counters),
                    client_id,
                    revision: self.revision,
                    snapshot: self.state.clone(),
                    demods,
                    events: self.events.subscribe(),
                    rows: self.rows.subscribe(),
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
            ControllerMsg::Client { client, msg } => self.on_client_msg(client, msg),
            ControllerMsg::Leave { client } => {
                if let Some(entry) = self.clients.remove(&client) {
                    info!(client = %client, name = entry.name, "client left");
                }
            }
            ControllerMsg::Local { cmd, reply } => {
                let _ = reply.send(self.apply(None, cmd));
            }
            ControllerMsg::Audio { channel, reply } => {
                let audio = self
                    .channels
                    .iter()
                    .find(|entry| entry.id == channel)
                    .map(|entry| entry.audio.subscribe());
                let _ = reply.send(audio);
            }
            ControllerMsg::Shutdown => {}
        }
    }

    fn on_client_msg(&mut self, client: ClientId, msg: ClientMsg) {
        match msg {
            ClientMsg::Cmd { req, cmd } => {
                // Here, where every client's command passes, and nowhere
                // else: one that may only listen changes nothing.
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
            // Subscriptions and pings are served by the connection itself.
            ClientMsg::Subscribe { .. }
            | ClientMsg::UpdateSub { .. }
            | ClientMsg::Unsubscribe { .. }
            | ClientMsg::Ping(_) => {}
            ClientMsg::Stats { req } => {
                let stats = Box::new(self.stats());
                self.send_direct(client, ServerMsg::Stats { req, stats });
            }
        }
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
        for index in 0..self.channels.len() {
            let entry = &mut self.channels[index];
            if entry
                .worker
                .as_ref()
                .is_some_and(ChannelWorker::is_finished)
            {
                error!(channel = %entry.id, "the channel's thread stopped by itself");
                entry.worker = None;
                self.commit_channel(None, index);
            }
        }
        let Some(device) = self.device.as_mut() else {
            return;
        };
        let Some(stream) = device.stream.as_mut() else {
            return;
        };
        let seen = stream.state.delivered_samples() + stream.state.lost_samples();
        let reason = if !device.receiver.is_streaming() {
            Some("the receiver stopped streaming".to_string())
        } else if seen != stream.seen_samples || stream.flow != FlowMode::Realtime {
            stream.seen_samples = seen;
            stream.seen_at = Instant::now();
            None
        } else if stream.seen_at.elapsed() >= STALL_TIMEOUT {
            Some(format!(
                "no samples for {} s",
                stream.seen_at.elapsed().as_secs()
            ))
        } else {
            None
        };
        if let Some(reason) = reason {
            self.on_source_event(SourceEvent::DeviceGone(reason));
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
                // Whatever happened, clients are told how things now stand.
                self.commit_device(origin);
                set.map_err(|err| err.to_string())?;
                restarted
            }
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
            Command::SetSpectrum(config) => {
                config.validate()?;
                self.commit(origin, StateChange::Spectrum(config));
                // A running spectrum thread is replaced by one with the new
                // settings; the stream itself is undisturbed.
                if let Some(stream) = self.device.as_mut().and_then(|d| d.stream.as_mut()) {
                    let queue = spectrum_queue(
                        stream.state.sample_rate(),
                        stream.fan_out.pool().buffer_len(),
                    );
                    let tap = stream.fan_out.add_tap(queue);
                    stream.spectrum = SpectrumWorker::spawn(tap, config, self.rows.clone());
                }
                Ok(())
            }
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
                let index = self.channel_index(id)?;
                self.channels.remove(index);
                self.commit(origin, StateChange::ChannelRemoved(id));
                Ok(())
            }
            Command::SetChannelFreq(id, hz) => {
                if !hz.is_finite() {
                    return Err(format!("invalid channel frequency {hz} Hz"));
                }
                let index = self.channel_index(id)?;
                let entry = &mut self.channels[index];
                entry.freq_hz = hz;
                if let Some(worker) = &entry.worker {
                    worker.send(ChannelCtl::Freq(hz));
                }
                self.commit_channel(origin, index);
                Ok(())
            }
            Command::SetChannelDemod(id, demod_id) => {
                let index = self.channel_index(id)?;
                let registered = self
                    .plugins
                    .demod(&demod_id)
                    .ok_or_else(|| format!("unknown demodulator '{demod_id}'"))?;
                let entry = &mut self.channels[index];
                // The mode it already has: nothing to start afresh.
                if entry.demod_id == demod_id {
                    return Ok(());
                }
                entry.demod = (registered.create)();
                entry.demod_id = demod_id;
                entry.channel_rate = registered.info.channel_rate;
                self.push_demod(index);
                self.commit_channel(origin, index);
                Ok(())
            }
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
            workers.extend(self.channels.iter().filter_map(|entry| {
                let worker = entry.worker.as_ref()?;
                Some(worker.meter().stats(format!("channel {}", entry.id)))
            }));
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

    /// The demodulators on offer, as clients are told of them.
    fn demod_descs(&self) -> Vec<DemodDesc> {
        self.plugins
            .demods()
            .map(|info| DemodDesc {
                id: info.id.into(),
                name: info.name.into(),
                presets: self
                    .plugins
                    .demod(info.id)
                    .map_or(Vec::new(), |entry| (entry.create)().presets()),
            })
            .collect()
    }

    fn device_mut(&mut self) -> Result<&mut OpenDevice, String> {
        self.device
            .as_mut()
            .ok_or_else(|| "no device is open".to_string())
    }

    fn channel_index(&self, id: ChannelId) -> Result<usize, String> {
        self.channels
            .iter()
            .position(|entry| entry.id == id)
            .ok_or_else(|| format!("there is no channel {id}"))
    }

    fn create_channel(
        &mut self,
        origin: Option<ClientId>,
        config: ChannelConfig,
    ) -> Result<(), String> {
        if self.channels.len() >= MAX_CHANNELS {
            return Err(format!("at most {MAX_CHANNELS} channels"));
        }
        if !config.freq_hz.is_finite() {
            return Err(format!("invalid channel frequency {} Hz", config.freq_hz));
        }
        let registered = self
            .plugins
            .demod(&config.demod)
            .ok_or_else(|| format!("unknown demodulator '{}'", config.demod))?;
        let (audio, _) = broadcast::channel::<Arc<AudioPacket>>(AUDIO_BACKLOG);

        let id = ChannelId(self.next_channel);
        self.next_channel += 1;
        self.channels.push(ChannelEntry {
            id,
            freq_hz: config.freq_hz,
            demod_id: config.demod,
            demod: (registered.create)(),
            channel_rate: registered.info.channel_rate,
            audio,
            worker: None,
        });
        let index = self.channels.len() - 1;
        self.start_worker(index);
        let state = self.channels[index].state(self.band());
        self.commit(origin, StateChange::ChannelAdded(state));
        Ok(())
    }

    fn set_channel_param(
        &mut self,
        origin: Option<ClientId>,
        channel: ChannelId,
        id: &str,
        value: &ParamValue,
    ) -> Result<(), String> {
        let index = self.channel_index(channel)?;
        let entry = &mut self.channels[index];
        let accepted = entry
            .demod
            .set_param(id, value)
            .map_err(|err| err.to_string())?;
        // The running demodulator makes the same change, without a break
        // in what is heard.
        if let Some(worker) = &entry.worker {
            worker.send(ChannelCtl::Param {
                id: id.to_string(),
                value: accepted,
            });
        }
        self.commit_channel(origin, index);
        Ok(())
    }

    /// Hands a running channel a copy of its demodulator, after a change of
    /// mode.
    fn push_demod(&self, index: usize) {
        let entry = &self.channels[index];
        if let Some(worker) = &entry.worker {
            worker.send(ChannelCtl::Demod {
                demod: entry.demod.clone_box(),
                channel_rate: entry.channel_rate,
            });
        }
    }

    /// Starts a channel's thread, if the receiver is streaming.
    fn start_worker(&mut self, index: usize) {
        let Some(stream) = self
            .device
            .as_ref()
            .and_then(|device| device.stream.as_ref())
        else {
            return;
        };
        let entry = &mut self.channels[index];
        if entry.channel_rate as f64 > stream.state.sample_rate() {
            warn!(channel = %entry.id, "the receiver's sample rate is too low for this channel");
            return;
        }
        entry.worker = Some(ChannelWorker::spawn(
            stream.fan_out.add_tap(CHANNEL_QUEUE),
            entry.freq_hz,
            entry.demod.clone_box(),
            entry.channel_rate,
            entry.audio.clone(),
        ));
    }

    /// Centre frequency and sample rate of the running stream.
    fn band(&self) -> Option<(f64, f64)> {
        self.stream()
            .map(|stream| (stream.state.center_hz(), stream.state.sample_rate()))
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
        let spectrum = SpectrumWorker::spawn(
            fan_out.add_tap(spectrum_queue(rate, block_len)),
            spectrum_config,
            rows,
        );
        let sink = EngineSink::new(Arc::clone(&fan_out), Arc::clone(&state), flow, event_tx);

        // Everything that consumes is in place before the first sample.
        device.stream = Some(RunningStream {
            fan_out,
            state,
            events,
            spectrum,
            flow,
            seen_samples: 0,
            seen_at: Instant::now(),
        });
        for index in 0..self.channels.len() {
            self.start_worker(index);
        }

        let device = self.device.as_mut().expect("checked above");
        if let Err(err) = device.receiver.start(Box::new(sink)) {
            self.stop_stream();
            return Err(err.to_string());
        }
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
        for entry in &mut self.channels {
            entry.worker = None;
        }
        // The stream is closed, so this ends when the queue is empty: what
        // the receiver delivered is shown to the last sample.
        stream.spectrum.finish();
    }

    /// Broadcasts the device as it now is, and every channel whose status
    /// changed with it.
    fn commit_device(&mut self, origin: Option<ClientId>) {
        let device = self.device.as_ref().map(OpenDevice::state);
        self.commit(origin, StateChange::Device(device));
        for index in 0..self.channels.len() {
            let state = self.channels[index].state(self.band());
            if self.state.channels.get(index) != Some(&state) {
                self.commit(origin, StateChange::ChannelChanged(state));
            }
        }
    }

    fn commit_channel(&mut self, origin: Option<ClientId>, index: usize) {
        let state = self.channels[index].state(self.band());
        self.commit(origin, StateChange::ChannelChanged(state));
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
