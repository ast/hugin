use crate::audio_sub::AudioSub;
use crate::connection::control;
use crate::spectrum_sub::SpectrumSub;
use crate::sub::Sub;
use crate::{ClientCounters, ConnError, EngineGone, EngineHandle, SpectrumRow};
use hugin_net::Lanes;
use hugin_proto::{ServerMsg, StreamSpec, SubInfo};
use std::collections::HashMap;
use std::future;
use std::sync::Arc;
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::mpsc::error::TrySendError;

/// Subscriptions one client may hold.
const MAX_SUBSCRIPTIONS: usize = 32;

/// A client's subscriptions, by the id the client chose.
#[derive(Default)]
pub(crate) struct Subscriptions {
    subs: HashMap<u32, Sub>,
    /// The engine's spectrum rows, held only while one of the
    /// subscriptions is to the spectrum: the engine works out no rows
    /// that nobody takes.
    rows: Option<broadcast::Receiver<Arc<SpectrumRow>>>,
}

impl Subscriptions {
    pub(crate) fn remove(&mut self, sub: u32) {
        self.subs.remove(&sub);
        self.let_rows_go();
    }

    /// The next row of the engine's spectrum. Never comes while no
    /// subscription is to the spectrum.
    pub(crate) async fn next_row(&mut self) -> Result<Arc<SpectrumRow>, RecvError> {
        match &mut self.rows {
            Some(rows) => rows.recv().await,
            None => future::pending().await,
        }
    }

    /// Stops taking rows if no subscription is to the spectrum any more.
    fn let_rows_go(&mut self) {
        if !self
            .subs
            .values()
            .any(|sub| matches!(sub, Sub::Spectrum(_)))
        {
            self.rows = None;
        }
    }

    /// Creates a subscription, or replaces the one of this id. One that
    /// is refused leaves what was there.
    pub(crate) async fn set(
        &mut self,
        sub: u32,
        spec: &StreamSpec,
        engine: &EngineHandle,
        lanes: &Lanes,
        counters: &Arc<ClientCounters>,
    ) -> Result<Result<SubInfo, String>, EngineGone> {
        if !self.subs.contains_key(&sub) && self.subs.len() >= MAX_SUBSCRIPTIONS {
            return Ok(Err(format!("at most {MAX_SUBSCRIPTIONS} subscriptions")));
        }
        let made = match spec {
            StreamSpec::Spectrum { .. } => {
                SpectrumSub::new(spec).map(|(new, info)| (Sub::Spectrum(Box::new(new)), info))
            }
            StreamSpec::Audio { channel, codec } => match engine.audio(*channel).await? {
                None => Err(format!("there is no channel {channel}")),
                Some(packets) => {
                    let (frames, counters) = (lanes.audio.clone(), Arc::clone(counters));
                    AudioSub::start(sub, *codec, packets, frames, counters)
                        .map(|(task, info)| (Sub::Audio { _task: task }, info))
                }
            },
        };
        let (new, info) = match made {
            Ok(made) => made,
            Err(reason) => return Ok(Err(reason)),
        };
        if matches!(new, Sub::Spectrum(_)) && self.rows.is_none() {
            self.rows = Some(engine.rows().await?);
        }
        self.subs.insert(sub, new);
        self.let_rows_go();
        Ok(Ok(info))
    }

    /// Reduces a row of the engine's spectrum for every subscription to
    /// it, and puts the frames that are due in their lane. The lane is not
    /// waited for: a client that is not taking rows as fast as they come
    /// has them skipped and counted, and is told before the next frame
    /// that gets through.
    pub(crate) fn on_row(
        &mut self,
        row: &SpectrumRow,
        lanes: &Lanes,
        counters: &ClientCounters,
    ) -> Result<(), ConnError> {
        for (&id, sub) in &mut self.subs {
            let Sub::Spectrum(spectrum) = sub else {
                continue;
            };
            let Some((frame, rows)) = spectrum.on_row(id, row) else {
                continue;
            };
            if lanes.spectrum.capacity() > 0
                && let Some(missed) = spectrum.take_untold()
            {
                control(lanes, &gap(id, missed))?;
            }
            match lanes.spectrum.try_send(frame) {
                Ok(()) => {}
                Err(TrySendError::Full(_)) => {
                    counters.add_spectrum_rows(rows);
                    spectrum.skipped(rows);
                }
                Err(TrySendError::Closed(_)) => return Err(ConnError::Closed),
            }
        }
        Ok(())
    }

    /// Rows passed the connection by before it got to look. That only
    /// costs the client some waterfall lines: each subscription to the
    /// spectrum is told, and they are counted.
    pub(crate) fn on_rows_lost(
        &mut self,
        rows: u64,
        lanes: &Lanes,
        counters: &ClientCounters,
    ) -> Result<(), ConnError> {
        for (&id, sub) in &self.subs {
            if let Sub::Spectrum(_) = sub {
                counters.add_spectrum_rows(rows);
                control(lanes, &gap(id, rows))?;
            }
        }
        Ok(())
    }
}

fn gap(sub: u32, missed: u64) -> ServerMsg {
    ServerMsg::Gap {
        sub,
        missed: missed.min(u32::MAX as u64) as u32,
    }
}
