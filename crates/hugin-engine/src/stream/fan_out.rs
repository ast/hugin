use super::{FlowMode, IqFrame, Tap};
use arc_swap::ArcSwap;
use crossbeam_channel::{Sender, TrySendError};
use hugin_buf::SharedBufferPool;
use num_complex::Complex32;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Blocks beyond the worst case that every queue is full and every consumer
/// and the device hold one.
const POOL_MARGIN: usize = 4;

#[derive(Debug, Clone)]
struct TapSender {
    id: u64,
    capacity: usize,
    tx: Sender<Arc<IqFrame>>,
    dropped: Arc<AtomicU64>,
}

/// Distributes frames to every tap and owns the block pool.
///
/// The pool always holds enough blocks for every queue to be full while every
/// consumer and the device hold one more. A consumer that stops reading
/// therefore fills its own queue and loses its own frames, but can never
/// leave the device without a block to write into.
#[derive(Debug)]
pub struct FanOut {
    taps: ArcSwap<Vec<TapSender>>,
    pool: Arc<SharedBufferPool<Complex32>>,
    next_id: AtomicU64,
    /// Number of blocks in the pool. Also serialises changes to `taps`.
    pool_size: Mutex<usize>,
}

impl FanOut {
    /// `block_len` is the capacity of each pooled block in samples.
    pub fn new(block_len: usize) -> Arc<FanOut> {
        let pool_size = 1 + POOL_MARGIN;
        Arc::new(FanOut {
            taps: ArcSwap::from_pointee(Vec::new()),
            pool: SharedBufferPool::new(pool_size, block_len),
            next_id: AtomicU64::new(0),
            pool_size: Mutex::new(pool_size),
        })
    }

    pub fn pool(&self) -> &Arc<SharedBufferPool<Complex32>> {
        &self.pool
    }

    /// Attaches a consumer with a queue of `capacity` frames.
    pub fn add_tap(self: &Arc<Self>, capacity: usize) -> Tap {
        let (tx, rx) = crossbeam_channel::bounded(capacity);
        let dropped = Arc::new(AtomicU64::new(0));
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let sender = TapSender {
            id,
            capacity,
            tx,
            dropped: Arc::clone(&dropped),
        };

        let mut pool_size = self.pool_size.lock().unwrap();
        let mut taps = Vec::clone(&self.taps.load());
        taps.push(sender);
        let needed = 1 + POOL_MARGIN + taps.iter().map(|tap| tap.capacity + 1).sum::<usize>();
        if needed > *pool_size {
            self.pool.grow(needed - *pool_size);
            *pool_size = needed;
        }
        self.taps.store(Arc::new(taps));

        Tap {
            id,
            rx,
            dropped,
            fan_out: Arc::downgrade(self),
        }
    }

    pub(crate) fn remove_tap(&self, id: u64) {
        let _guard = self.pool_size.lock().unwrap();
        let taps: Vec<TapSender> = self
            .taps
            .load()
            .iter()
            .filter(|tap| tap.id != id)
            .cloned()
            .collect();
        self.taps.store(Arc::new(taps));
    }

    /// Ends the stream for every consumer: each `Tap` reports an error once
    /// its queued frames have been taken.
    pub fn close(&self) {
        let _guard = self.pool_size.lock().unwrap();
        self.taps.store(Arc::new(Vec::new()));
    }

    pub fn tap_count(&self) -> usize {
        self.taps.load().len()
    }

    /// Hands a frame to every tap. Called on the device thread; in
    /// `Realtime` mode it never blocks or allocates.
    pub fn send(&self, frame: Arc<IqFrame>, mode: FlowMode) {
        let taps = self.taps.load();
        for tap in taps.iter() {
            match mode {
                FlowMode::Realtime => {
                    if let Err(TrySendError::Full(_)) = tap.tx.try_send(Arc::clone(&frame)) {
                        tap.dropped.fetch_add(frame.len() as u64, Ordering::Relaxed);
                    }
                }
                FlowMode::Lossless => {
                    // An error means the consumer is gone.
                    let _ = tap.tx.send(Arc::clone(&frame));
                }
            }
        }
    }
}
