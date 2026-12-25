//! This window's dealings with the engine: a mirror of the engine's state,
//! the channel this window tunes and listens to, and the commands that
//! change them. No widgets; the window shows what this holds.

use crate::edit::Edit;
use crate::format::{tune_step, volume_gain};
use crate::net::{AUDIO_SUB, SPECTRUM_SUB};
use crate::param_step::stepped;
use crate::passband_edit::edge_change;
use crate::retune;
use crate::spectrum_view::{Edge, SpectrumRequest};
use crate::status::{ReceiverStatus, Status};
use hugin_client::AudioSink;
use hugin_proto::{
    AudioCodec, ChannelConfig, ChannelState, ChannelStatus, ClientMsg, Command, DemodDesc,
    EngineState, ServerMsg, SpectrumConfig, SpectrumSource, StateChange, StreamSpec, Traces,
    Welcome,
};
use hugin_types::{ChannelId, FilterPreset, ParamValue};
use std::cell::{Cell, Ref, RefCell};
use tokio::sync::mpsc;

/// Most spectrum frames per second asked of the engine.
const MAX_FPS: u8 = 25;

/// Looks at the sound card (`Session::check_audio`) for which a dropout
/// stays in the status line.
const DROPOUTS_SHOWN_FOR: u32 = 10;

/// The demodulator used when nothing else was asked for.
const DEFAULT_MODE: &str = "usb";

pub struct Session {
    to_engine: mpsc::UnboundedSender<ClientMsg>,
    /// Where audio is played, if there is a sound card.
    sink: Option<AudioSink>,
    codec: AudioCodec,
    /// Sound was asked for, whether or not there is a sound card.
    audio_wanted: bool,
    /// Mirror of the engine's state.
    state: RefCell<EngineState>,
    demods: RefCell<Vec<DemodDesc>>,
    /// The channel this window tunes and listens to.
    selected: Cell<Option<ChannelId>>,
    /// A channel has been asked for and not yet announced.
    creating: Cell<bool>,
    /// The demodulator a new channel gets.
    mode: RefCell<Option<String>>,
    spectrum_subscribed: Cell<bool>,
    next_req: Cell<u32>,
    /// A problem that stops the program from working; shown until it is
    /// restarted.
    fault: RefCell<String>,
    /// Why the engine is being waited for; empty when it is there.
    waiting: RefCell<String>,
    /// The engine has been connected to before: what follows is a return.
    met: Cell<bool>,
    /// The engine's refusal of the last command, until one succeeds.
    refusal: RefCell<String>,
    /// What was changed in the mirror ahead of the engine's answer, oldest
    /// first: the command's number, the change, and the change that would
    /// undo it.
    pending: RefCell<Vec<(u32, Edit, Option<Edit>)>>,
    /// The engine lets this client listen, but takes no commands from it.
    listen_only: Cell<bool>,
    /// What the sound card last reported as having gone wrong.
    audio_error: RefCell<String>,
    /// Times the sound had broken up when last looked at.
    audio_dropouts: Cell<u64>,
    /// Looks at the sound card since the sound last broke up.
    quiet_checks: Cell<u32>,
}

impl Session {
    pub fn new(
        to_engine: mpsc::UnboundedSender<ClientMsg>,
        sink: Option<AudioSink>,
        codec: AudioCodec,
        audio_wanted: bool,
    ) -> Session {
        Session {
            to_engine,
            sink,
            codec,
            audio_wanted,
            state: RefCell::new(EngineState::default()),
            demods: RefCell::new(Vec::new()),
            selected: Cell::new(None),
            creating: Cell::new(false),
            mode: RefCell::new(None),
            spectrum_subscribed: Cell::new(false),
            next_req: Cell::new(1),
            listen_only: Cell::new(false),
            audio_error: RefCell::new(String::new()),
            audio_dropouts: Cell::new(0),
            quiet_checks: Cell::new(DROPOUTS_SHOWN_FOR),
            fault: RefCell::new(String::new()),
            waiting: RefCell::new(String::new()),
            met: Cell::new(false),
            refusal: RefCell::new(String::new()),
            pending: RefCell::new(Vec::new()),
        }
    }

    pub fn send(&self, cmd: Command) {
        self.send_numbered(cmd);
    }

    /// Sends a command and returns the number its answer will carry.
    fn send_numbered(&self, cmd: Command) -> u32 {
        let req = self.next_req.get();
        self.next_req.set(req.wrapping_add(1));
        let _ = self.to_engine.send(ClientMsg::Cmd { req, cmd });
        req
    }

    /// Makes a change in the mirror of the engine's state at once and
    /// sends the command that makes it in the engine. What is shown must
    /// never lag behind what the user just did, or the lag is taken for
    /// the state to show; a held key steps on from here. Should the engine
    /// refuse, the change is undone.
    fn edit(&self, edit: Edit, cmd: Command) {
        let undo = {
            let mut state = self.state.borrow_mut();
            let undo = edit.current(&state);
            edit.apply(&mut state);
            undo
        };
        let req = self.send_numbered(cmd);
        self.pending.borrow_mut().push((req, edit, undo));
    }

    /// Takes in the engine's answer to a command.
    fn settle(&self, req: u32, refused: bool) {
        let mut pending = self.pending.borrow_mut();
        let Some(index) = pending.iter().position(|(pending, _, _)| *pending == req) else {
            return;
        };
        let (_, edit, undo) = pending.remove(index);
        if !refused {
            return;
        }
        // A later change of the same thing is still shown, and would now
        // be undone to what the engine has.
        match pending
            .iter_mut()
            .find(|(_, later, _)| later.same_target(&edit))
        {
            Some((_, _, later_undo)) => *later_undo = undo,
            None => {
                if let Some(undo) = undo {
                    undo.apply(&mut self.state.borrow_mut());
                }
            }
        }
    }

    pub fn state(&self) -> Ref<'_, EngineState> {
        self.state.borrow()
    }

    pub fn demods(&self) -> Ref<'_, Vec<DemodDesc>> {
        self.demods.borrow()
    }

    pub fn selected(&self) -> Option<ChannelId> {
        self.selected.get()
    }

    /// The channel this window tunes and listens to.
    pub fn channel(&self) -> Option<ChannelState> {
        let selected = self.selected.get()?;
        self.state
            .borrow()
            .channels
            .iter()
            .find(|channel| channel.id == selected)
            .cloned()
    }

    /// Centre frequency and sample rate of the receiver, in Hz.
    pub fn band(&self) -> Option<(f64, f64)> {
        self.state
            .borrow()
            .device
            .as_ref()
            .map(|device| (device.center_hz, device.sample_rate))
    }

    /// Distance between the bins of the engine's FFT, in Hz.
    pub fn bin_hz(&self) -> Option<f64> {
        let state = self.state.borrow();
        state
            .device
            .as_ref()
            .map(|device| device.sample_rate / state.spectrum.fft_size as f64)
    }

    /// The demodulator of the channel, or the one a new channel would get.
    pub fn mode(&self) -> Option<String> {
        self.channel()
            .map(|channel| channel.demod)
            .or_else(|| self.mode.borrow().clone())
    }

    /// Uses the demodulator `demod` from now on.
    pub fn set_mode(&self, demod: String) {
        if let Some(id) = self.selected.get() {
            self.edit(
                Edit::ChannelDemod(id, demod.clone()),
                Command::SetChannelDemod(id, demod.clone()),
            );
        }
        *self.mode.borrow_mut() = Some(demod);
    }

    /// The filter presets of the mode in use.
    pub fn presets(&self) -> Vec<FilterPreset> {
        let Some(mode) = self.mode() else {
            return Vec::new();
        };
        self.demods
            .borrow()
            .iter()
            .find(|demod| demod.id == mode)
            .map_or(Vec::new(), |demod| demod.presets.clone())
    }

    /// Which of the mode's filter presets the channel's settings are, if
    /// any.
    pub fn active_preset(&self) -> Option<usize> {
        let channel = self.channel()?;
        self.presets().iter().position(|preset| {
            preset.matches(
                channel
                    .params
                    .iter()
                    .map(|(desc, value)| (desc.id.as_str(), value)),
            )
        })
    }

    /// The id of the demodulator called `name`: an id, the end of one
    /// (`usb` for `hugin.demod.usb`), or a name as menus show it.
    pub fn resolve_mode(&self, name: &str) -> Option<String> {
        let demods = self.demods.borrow();
        demods
            .iter()
            .find(|demod| demod.id == name)
            .or_else(|| {
                demods.iter().find(|demod| {
                    demod.name.eq_ignore_ascii_case(name)
                        || demod
                            .id
                            .rsplit('.')
                            .next()
                            .is_some_and(|last| last.eq_ignore_ascii_case(name))
                })
            })
            .map(|demod| demod.id.clone())
    }

    /// Uses the demodulator `steps` places on in the engine's list, going
    /// round at the ends.
    pub fn cycle_mode(&self, steps: i32) {
        let next = {
            let demods = self.demods.borrow();
            let current = self.mode();
            let index = demods
                .iter()
                .position(|demod| Some(&demod.id) == current.as_ref());
            cycled(index, demods.len(), steps).map(|index| demods[index].id.clone())
        };
        if let Some(next) = next {
            self.set_mode(next);
        }
    }

    /// The index of the mode's preset called `label`, however it is typed:
    /// `2.4k` finds `2.4 k`.
    pub fn preset_called(&self, label: &str) -> Option<usize> {
        let plain = |text: &str| text.replace(' ', "").to_lowercase();
        self.presets()
            .iter()
            .position(|preset| plain(&preset.label) == plain(label))
    }

    /// Uses the preset `steps` places wider (or narrower, if negative) than
    /// the one in use. From a filter that is no preset, the one the mode
    /// starts with.
    pub fn step_preset(&self, steps: i32) {
        let Some(channel) = self.channel() else {
            return;
        };
        let presets = self.presets();
        let starts_with = presets.iter().position(|preset| {
            preset.matches(
                channel
                    .params
                    .iter()
                    .map(|(desc, _)| (desc.id.as_str(), &desc.default)),
            )
        });
        if let Some(index) = stepped_preset(self.active_preset(), starts_with, presets.len(), steps)
        {
            self.use_preset(index);
        }
    }

    /// Steps a setting of the channel's demodulator by `steps` of its own
    /// steps, within its range.
    pub fn step_channel_param(&self, id: &str, steps: i32) {
        let next = self.channel().and_then(|channel| {
            let (desc, current) = channel.params.iter().find(|(desc, _)| desc.id == id)?;
            stepped(desc, current, steps)
        });
        if let Some(value) = next {
            self.set_channel_param(id.to_string(), value);
        }
    }

    /// Sets a setting of the receiver.
    pub fn set_device_param(&self, id: String, value: ParamValue) {
        self.edit(
            Edit::DeviceParam(id.clone(), value.clone()),
            Command::SetDeviceParam { id, value },
        );
    }

    /// Steps a setting of the receiver by `steps` of its own steps.
    pub fn step_device_param(&self, id: &str, steps: i32) {
        let next = {
            let state = self.state.borrow();
            state.device.as_ref().and_then(|device| {
                let (desc, current) = device.params.iter().find(|(desc, _)| desc.id == id)?;
                stepped(desc, current, steps)
            })
        };
        if let Some(value) = next {
            self.set_device_param(id.to_string(), value);
        }
    }

    /// Whether the receiver is streaming.
    pub fn streaming(&self) -> bool {
        self.state
            .borrow()
            .device
            .as_ref()
            .is_some_and(|device| device.streaming)
    }

    /// Sets the channel's filter as the preset with this index says.
    pub fn use_preset(&self, index: usize) {
        if let Some(preset) = self.presets().get(index) {
            for (id, value) in &preset.values {
                self.set_channel_param(id.clone(), value.clone());
            }
        }
    }

    /// Moves an edge of the channel's passband to `freq_hz`, as near as its
    /// demodulator's settings allow.
    pub fn move_passband_edge(&self, edge: Edge, freq_hz: f64) {
        let change = self
            .channel()
            .and_then(|channel| edge_change(&channel, edge, freq_hz));
        // Setting it is shown at once, which also keeps a drag from sending
        // the same change again and again.
        if let Some((id, value)) = change {
            self.set_channel_param(id, value);
        }
    }

    /// Sets a parameter of the channel's demodulator.
    pub fn set_channel_param(&self, id: String, value: ParamValue) {
        if let Some(channel) = self.selected.get() {
            self.edit(
                Edit::ChannelParam(channel, id.clone(), value.clone()),
                Command::SetChannelParam { channel, id, value },
            );
        }
    }

    /// Changes how the engine computes the spectrum.
    pub fn set_spectrum(&self, change: impl FnOnce(&mut SpectrumConfig)) {
        let mut spectrum = self.state.borrow().spectrum;
        change(&mut spectrum);
        // Shown at once, as with tuning, unless it is plainly not allowed.
        if spectrum.validate().is_ok() {
            self.edit(Edit::Spectrum(spectrum), Command::SetSpectrum(spectrum));
        } else {
            self.send(Command::SetSpectrum(spectrum));
        }
    }

    pub fn set_volume(&self, position: f64) {
        if let Some(sink) = &self.sink {
            sink.set_volume(volume_gain(position));
        }
    }

    pub fn set_fault(&self, fault: String) {
        *self.fault.borrow_mut() = fault;
    }

    /// The engine is not there and is being tried again; `why` says what
    /// is known. Nothing the engine was asked for holds any longer: the
    /// next connection begins from its own snapshot.
    pub fn waiting(&self, why: String) {
        *self.waiting.borrow_mut() = why;
        self.spectrum_subscribed.set(false);
        self.creating.set(false);
        self.pending.borrow_mut().clear();
        self.refusal.borrow_mut().clear();
    }

    /// The connection to the engine ended, and it is being tried again.
    pub fn lost(&self, reason: String) {
        self.waiting(format!("Lost the engine: {reason}"));
    }

    /// Asks the engine for the spectrum the display wants.
    pub fn subscribe_spectrum(&self, request: SpectrumRequest) {
        let spec = StreamSpec::Spectrum {
            source: SpectrumSource::Wideband,
            f_lo: request.f_lo,
            f_hi: request.f_hi,
            bins: request.bins,
            max_fps: MAX_FPS,
            // The peak of everything in each column, so that a narrow
            // signal is never lost between pixels.
            traces: Traces::MAX,
        };
        let msg = if self.spectrum_subscribed.replace(true) {
            ClientMsg::UpdateSub {
                sub: SPECTRUM_SUB,
                spec,
            }
        } else {
            ClientMsg::Subscribe {
                sub: SPECTRUM_SUB,
                spec,
            }
        };
        let _ = self.to_engine.send(msg);
    }

    /// Tunes to a frequency the user asked for, wherever it is. If the
    /// receiver does not reach it, the receiver is moved first, by the
    /// rule in `retune`. Returns whether the receiver was moved.
    pub fn tune_anywhere(&self, freq_hz: f64) -> bool {
        let new_center = {
            let state = self.state.borrow();
            state.device.as_ref().and_then(|device| {
                retune::center_for(
                    freq_hz,
                    device.center_hz,
                    device.sample_rate,
                    &device.freq_ranges,
                )
            })
        };
        if let Some(center_hz) = new_center {
            self.send(Command::SetCenter(center_hz));
        }
        self.tune(freq_hz);
        new_center.is_some()
    }

    /// The frequency `steps` steps of `step_hz` from the channel's, on
    /// multiples of the step.
    pub fn stepped(&self, steps: i32, step_hz: f64) -> Option<f64> {
        self.channel()
            .map(|channel| tune_step(channel.freq_hz, steps, step_hz))
    }

    /// Moves the channel to `freq_hz`, creating it on first use.
    fn tune(&self, freq_hz: f64) {
        match self.selected.get() {
            Some(id) => {
                self.edit(
                    Edit::ChannelFreq(id, freq_hz),
                    Command::SetChannelFreq(id, freq_hz),
                );
            }
            None => {
                let Some(demod) = self.mode.borrow().clone() else {
                    return;
                };
                if !self.creating.replace(true) {
                    self.send(Command::CreateChannel(ChannelConfig { freq_hz, demod }));
                }
            }
        }
    }

    /// Makes `id` the channel this window tunes and listens to.
    fn select(&self, id: ChannelId) {
        self.selected.set(Some(id));
        self.creating.set(false);
        if self.sink.is_some() {
            let spec = StreamSpec::Audio {
                channel: id,
                codec: self.codec,
            };
            let _ = self.to_engine.send(ClientMsg::Subscribe {
                sub: AUDIO_SUB,
                spec,
            });
        }
    }

    /// Brings the selection in line with the channels that exist.
    fn reconcile_selection(&self) {
        let (exists, first) = {
            let state = self.state.borrow();
            let exists = self
                .selected
                .get()
                .is_some_and(|id| state.channels.iter().any(|c| c.id == id));
            (exists, state.channels.first().map(|channel| channel.id))
        };
        if exists {
            return;
        }
        if self.selected.take().is_some() {
            let _ = self
                .to_engine
                .send(ClientMsg::Unsubscribe { sub: AUDIO_SUB });
        }
        if let Some(id) = first {
            self.select(id);
        }
    }

    /// Takes in the engine's greeting. `mode` and `tune` are what the
    /// command line asked for: a demodulator by name and a frequency in Hz.
    ///
    /// When the engine comes back after having been lost, the window goes
    /// on with the channel and the mode it had; the command line is not
    /// carried out a second time.
    pub fn connected(&self, welcome: Welcome, mode: Option<&str>, tune: Option<f64>) {
        let returning = self.met.replace(true);
        self.waiting.borrow_mut().clear();
        self.listen_only
            .set(welcome.access == hugin_proto::Access::Listen);
        *self.state.borrow_mut() = welcome.snapshot;
        *self.demods.borrow_mut() = welcome.demods;

        if returning {
            // The channel listened to, if the engine still has it, is
            // listened to again: subscriptions ended with the connection.
            match self.channel().map(|channel| channel.id) {
                Some(id) => self.select(id),
                None => {
                    self.selected.set(None);
                    self.reconcile_selection();
                }
            }
            return;
        }

        let chosen = {
            let demods = self.demods.borrow();
            let wanted = mode.unwrap_or(DEFAULT_MODE);
            demods
                .iter()
                .find(|demod| demod.name.eq_ignore_ascii_case(wanted))
                .or(demods.first())
                .map(|demod| demod.id.clone())
        };
        *self.mode.borrow_mut() = chosen.clone();

        self.reconcile_selection();
        if let Some(freq) = tune {
            if let (Some(id), Some(demod), Some(_)) = (self.selected.get(), chosen, mode) {
                self.send(Command::SetChannelDemod(id, demod));
            }
            self.tune(freq);
        }
    }

    /// Takes in a message from the engine. Returns whether it changed how
    /// the engine computes the spectrum.
    pub fn handle(&self, msg: ServerMsg) -> bool {
        match msg {
            ServerMsg::State { change, .. } => {
                let about_spectrum = matches!(change, StateChange::Spectrum(_));
                let about_channels = !matches!(
                    change,
                    StateChange::Device(_) | StateChange::Spectrum(_) | StateChange::Location(_)
                );
                {
                    let mut state = self.state.borrow_mut();
                    change.apply(&mut state);
                    // The engine may be reporting an earlier change of
                    // something changed again since: what the user did
                    // last stays on show until the engine has answered it.
                    for (_, edit, _) in self.pending.borrow().iter() {
                        edit.apply(&mut state);
                    }
                }
                if about_channels {
                    self.reconcile_selection();
                }
                about_spectrum
            }
            ServerMsg::CmdResult { req, result } => {
                self.settle(req, result.is_err());
                if result.is_err() {
                    self.creating.set(false);
                }
                *self.refusal.borrow_mut() = result.err().unwrap_or_default();
                false
            }
            ServerMsg::SubResult {
                result: Err(reason),
                ..
            } => {
                *self.refusal.borrow_mut() = reason;
                false
            }
            _ => false,
        }
    }

    /// Looks at how the sound card is doing; to be called now and then.
    /// Returns whether the status line has something else to tell than
    /// before.
    pub fn check_audio(&self) -> bool {
        let Some(sink) = &self.sink else {
            return false;
        };
        let error = sink.error().unwrap_or_default();
        let (underruns, cuts) = sink.glitches();
        let dropouts = underruns + cuts;

        let mut changed = *self.audio_error.borrow() != error;
        self.audio_error.replace(error);
        if self.audio_dropouts.replace(dropouts) != dropouts {
            self.quiet_checks.set(0);
            changed = true;
        } else if self.quiet_checks.get() < DROPOUTS_SHOWN_FOR {
            self.quiet_checks.set(self.quiet_checks.get() + 1);
            // The last look that still shows them is followed by one
            // that takes them away.
            changed |= self.quiet_checks.get() == DROPOUTS_SHOWN_FOR;
        }
        changed
    }

    /// What the status line has to tell.
    pub fn status(&self) -> Status {
        let state = self.state.borrow();
        Status {
            fault: self.fault.borrow().clone(),
            waiting: self.waiting.borrow().clone(),
            refusal: self.refusal.borrow().clone(),
            receiver: state.device.as_ref().map(|device| ReceiverStatus {
                label: device.label.clone(),
                center_hz: device.center_hz,
                sample_rate: device.sample_rate,
                streaming: device.streaming,
            }),
            // Known to the window, which has the band plan.
            band: String::new(),
            out_of_band: self
                .channel()
                .is_some_and(|channel| channel.status == ChannelStatus::OutOfBand),
            listen_only: self.listen_only.get(),
            no_audio_output: self.audio_wanted && self.sink.is_none(),
            audio_error: self.audio_error.borrow().clone(),
            audio_dropouts: if self.quiet_checks.get() < DROPOUTS_SHOWN_FOR {
                self.audio_dropouts.get()
            } else {
                0
            },
            // Known to the window too, which fetches.
            activity: String::new(),
            data_problem: String::new(),
        }
    }
}

/// The place `steps` on from `index` among `len`, going round at the ends.
/// From nowhere, the first.
fn cycled(index: Option<usize>, len: usize, steps: i32) -> Option<usize> {
    if len == 0 {
        return None;
    }
    Some(match index {
        Some(index) => (index as i64 + steps as i64).rem_euclid(len as i64) as usize,
        None => 0,
    })
}

/// The preset to go to from the one in use (`active`), `steps` places up
/// the list of `len` presets, which has the narrowest first. Stops at the
/// ends. From no preset, the one the mode starts with, or else the first.
/// `None` if that is where things are already.
fn stepped_preset(
    active: Option<usize>,
    starts_with: Option<usize>,
    len: usize,
    steps: i32,
) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(active) = active else {
        return Some(starts_with.unwrap_or(0));
    };
    let next = (active as i64 + steps as i64).clamp(0, len as i64 - 1) as usize;
    (next != active).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_go_round() {
        assert_eq!(cycled(Some(3), 4, 1), Some(0));
        assert_eq!(cycled(Some(0), 4, -1), Some(3));
        assert_eq!(cycled(Some(1), 4, 1), Some(2));
        assert_eq!(cycled(None, 4, -1), Some(0));
        assert_eq!(cycled(None, 0, 1), None);
    }

    #[test]
    fn presets_stop_at_the_ends() {
        assert_eq!(stepped_preset(Some(2), Some(2), 5, 1), Some(3));
        assert_eq!(stepped_preset(Some(2), Some(2), 5, -1), Some(1));
        assert_eq!(stepped_preset(Some(4), Some(2), 5, 1), None);
        assert_eq!(stepped_preset(Some(0), Some(2), 5, -1), None);
        // From a filter of one's own, back to where the mode starts.
        assert_eq!(stepped_preset(None, Some(2), 5, 1), Some(2));
        assert_eq!(stepped_preset(None, None, 5, -1), Some(0));
        assert_eq!(stepped_preset(None, None, 0, 1), None);
    }

    use hugin_proto::{ChannelState, ChannelStatus, StateChange};
    use hugin_types::ChannelId;

    const ID: ChannelId = ChannelId(1);

    /// A session with one channel at 7.1 MHz, and where its messages to
    /// the engine end up.
    fn session() -> (Session, mpsc::UnboundedReceiver<ClientMsg>) {
        let (to_engine, sent) = mpsc::unbounded_channel();
        let session = Session::new(to_engine, None, AudioCodec::Pcm16, false);
        session
            .state
            .borrow_mut()
            .channels
            .push(channel_at(7_100_000.0));
        session.selected.set(Some(ID));
        (session, sent)
    }

    fn channel_at(freq_hz: f64) -> ChannelState {
        ChannelState {
            id: ID,
            freq_hz,
            demod: "hugin.demod.usb".into(),
            passband: (150.0, 2850.0),
            status: ChannelStatus::Active,
            params: Vec::new(),
        }
    }

    fn sent_req(sent: &mut mpsc::UnboundedReceiver<ClientMsg>) -> u32 {
        match sent.try_recv().unwrap() {
            ClientMsg::Cmd { req, .. } => req,
            other => panic!("sent {other:?}"),
        }
    }

    fn answer(session: &Session, req: u32, result: Result<(), String>) {
        session.handle(ServerMsg::CmdResult { req, result });
    }

    fn echo(session: &Session, freq_hz: f64) {
        session.handle(ServerMsg::State {
            rev: 1,
            origin: None,
            change: StateChange::ChannelChanged(channel_at(freq_hz)),
        });
    }

    fn freq(session: &Session) -> f64 {
        session.channel().unwrap().freq_hz
    }

    #[test]
    fn a_refused_change_is_undone() {
        let (session, mut sent) = session();
        session.tune(7_200_000.0);
        assert_eq!(freq(&session), 7_200_000.0);
        answer(&session, sent_req(&mut sent), Err("no".into()));
        assert_eq!(freq(&session), 7_100_000.0);
    }

    #[test]
    fn a_later_change_outlives_the_refusal_of_an_earlier_one() {
        let (session, mut sent) = session();
        session.tune(7_200_000.0);
        session.tune(7_300_000.0);
        let (first, second) = (sent_req(&mut sent), sent_req(&mut sent));
        answer(&session, first, Err("no".into()));
        assert_eq!(freq(&session), 7_300_000.0);
        // And is itself undone to what the engine has, not to the refused.
        answer(&session, second, Err("no".into()));
        assert_eq!(freq(&session), 7_100_000.0);
    }

    #[test]
    fn the_report_of_an_earlier_change_does_not_move_a_later_one() {
        let (session, mut sent) = session();
        session.tune(7_200_000.0);
        session.tune(7_300_000.0);
        let (first, second) = (sent_req(&mut sent), sent_req(&mut sent));
        // As during a drag: the engine is still reporting the first.
        echo(&session, 7_200_000.0);
        assert_eq!(freq(&session), 7_300_000.0);
        answer(&session, first, Ok(()));
        echo(&session, 7_300_000.0);
        answer(&session, second, Ok(()));
        assert_eq!(freq(&session), 7_300_000.0);
        // With nothing of its own outstanding, the engine's word is taken.
        echo(&session, 7_050_000.0);
        assert_eq!(freq(&session), 7_050_000.0);
    }

    fn welcome_with(channel: ChannelState) -> Welcome {
        let mut snapshot = EngineState::default();
        snapshot.channels.push(channel);
        Welcome {
            client_id: hugin_types::ClientId(1),
            engine_version: String::new(),
            revision: 0,
            snapshot,
            demods: Vec::new(),
            access: hugin_proto::Access::Control,
        }
    }

    #[test]
    fn an_engine_that_comes_back_is_taken_up_where_it_was_left() {
        let (session, mut sent) = session();
        session.connected(welcome_with(channel_at(7_100_000.0)), None, None);
        session.subscribe_spectrum(SpectrumRequest {
            f_lo: 7.0e6,
            f_hi: 7.2e6,
            bins: 100,
        });
        assert!(matches!(sent.try_recv(), Ok(ClientMsg::Subscribe { .. })));
        session.tune(7_150_000.0);
        let _ = sent_req(&mut sent);

        session.lost("timed out".into());
        assert_eq!(session.status().waiting, "Lost the engine: timed out");
        assert!(session.status().fault.is_empty());

        // The engine is back, where another client has moved the channel
        // meanwhile. What the command line once asked for is not done
        // again, and what waited for an answer is forgotten.
        session.connected(
            welcome_with(channel_at(7_180_000.0)),
            Some("am"),
            Some(7_000_000.0),
        );
        assert_eq!(session.status().waiting, "");
        assert_eq!(freq(&session), 7_180_000.0);
        assert!(sent.try_recv().is_err(), "something was sent on return");
        answer(&session, 1, Err("too late".into()));
        assert_eq!(freq(&session), 7_180_000.0);
        // The spectrum is asked for anew, not as a change to one the
        // engine no longer knows.
        session.subscribe_spectrum(SpectrumRequest {
            f_lo: 7.0e6,
            f_hi: 7.2e6,
            bins: 100,
        });
        assert!(matches!(sent.try_recv(), Ok(ClientMsg::Subscribe { .. })));
    }
}
