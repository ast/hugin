use hugin_proto::WorkerStats;
use nix::time::{ClockId, clock_gettime};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// What a DSP thread costs, kept by the thread and read by the controller.
/// Plain counters, so the thread never waits for anyone who reads them.
#[derive(Debug)]
pub(crate) struct WorkerMeter {
    /// Samples the thread's queue had no room for.
    dropped: Arc<AtomicU64>,
    busy_ns: AtomicU64,
    cpu_ns: AtomicU64,
}

/// Times a piece of work from its creation until it is dropped.
pub(crate) struct WorkSpan<'a> {
    meter: &'a WorkerMeter,
    started: Instant,
}

impl WorkerMeter {
    /// `dropped` is the counter of the thread's queue.
    pub(crate) fn new(dropped: Arc<AtomicU64>) -> Arc<WorkerMeter> {
        Arc::new(WorkerMeter {
            dropped,
            busy_ns: AtomicU64::new(0),
            cpu_ns: AtomicU64::new(0),
        })
    }

    /// Starts timing a piece of work on the calling thread, which must be
    /// the thread this meter belongs to.
    pub(crate) fn work(&self) -> WorkSpan<'_> {
        WorkSpan {
            meter: self,
            started: Instant::now(),
        }
    }

    pub(crate) fn stats(&self, name: String) -> WorkerStats {
        WorkerStats {
            name,
            dropped_samples: self.dropped.load(Ordering::Relaxed),
            busy_ns: self.busy_ns.load(Ordering::Relaxed),
            cpu_ns: self.cpu_ns.load(Ordering::Relaxed),
        }
    }
}

impl Drop for WorkSpan<'_> {
    fn drop(&mut self) {
        let elapsed = self.started.elapsed().as_nanos() as u64;
        self.meter.busy_ns.fetch_add(elapsed, Ordering::Relaxed);
        // The processor time of the whole life of this thread so far.
        if let Ok(used) = clock_gettime(ClockId::CLOCK_THREAD_CPUTIME_ID) {
            let nanos = used.tv_sec() as u64 * 1_000_000_000 + used.tv_nsec() as u64;
            self.meter.cpu_ns.store(nanos, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_is_timed() {
        let dropped = Arc::new(AtomicU64::new(7));
        let meter = WorkerMeter::new(dropped);
        assert_eq!(meter.stats("idle".into()).busy_ns, 0);
        {
            let _span = meter.work();
            // Something the processor has to do.
            let mut sum = 0u64;
            for i in 0..2_000_000u64 {
                sum = sum.wrapping_add(std::hint::black_box(i));
            }
            std::hint::black_box(sum);
        }
        let stats = meter.stats("busy".into());
        assert_eq!(stats.name, "busy");
        assert_eq!(stats.dropped_samples, 7);
        assert!(stats.busy_ns > 0);
        assert!(stats.cpu_ns > 0);
    }
}
