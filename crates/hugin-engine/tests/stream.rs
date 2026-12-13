//! The IQ path from a receiver's sink to the consumers' taps.

use crossbeam_channel::{Receiver, unbounded};
use hugin_dev_sim::{Scene, SimReceiver};
use hugin_device::{IqSink, Receiver as _, SourceEvent};
use hugin_engine::stream::{EngineSink, FanOut, FlowMode, FrameFlags, SourceState};
use num_complex::Complex32;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const BLOCK: usize = 4096;
const CENTER: f64 = 7_100_000.0;
const RATE: f64 = 768_000.0;

struct Rig {
    fan_out: Arc<FanOut>,
    state: Arc<SourceState>,
    sink: EngineSink,
    events: Receiver<SourceEvent>,
}

fn rig(flow: FlowMode) -> Rig {
    let fan_out = FanOut::new(BLOCK);
    let state = Arc::new(SourceState::new(CENTER, RATE));
    let (event_tx, events) = unbounded();
    let sink = EngineSink::new(Arc::clone(&fan_out), Arc::clone(&state), flow, event_tx);
    Rig {
        fan_out,
        state,
        sink,
        events,
    }
}

fn block() -> Vec<Complex32> {
    (0..BLOCK)
        .map(|i| Complex32::new(i as f32, -(i as f32)))
        .collect()
}

#[test]
fn frames_carry_samples_and_tuning() {
    let mut rig = rig(FlowMode::Realtime);
    let tap = rig.fan_out.add_tap(8);

    // 10000 samples do not fill a whole number of blocks.
    let samples: Vec<Complex32> = (0..10_000).map(|i| Complex32::new(i as f32, 0.0)).collect();
    rig.sink.push(&samples, 0);
    // The rest waits for more to fill its block, until the stream ends.
    assert_eq!(tap.receiver().len(), 2);
    rig.sink.event(SourceEvent::EndOfStream);

    let frames: Vec<_> = tap.receiver().try_iter().collect();
    assert_eq!(
        frames.iter().map(|f| f.len()).collect::<Vec<_>>(),
        vec![4096, 4096, 1808]
    );
    assert_eq!(
        frames.iter().map(|f| f.seq).collect::<Vec<_>>(),
        vec![0, 4096, 8192]
    );
    let received: Vec<Complex32> = frames.iter().flat_map(|f| f.samples().to_vec()).collect();
    assert_eq!(received, samples);
    for frame in &frames {
        assert_eq!(
            (frame.center_hz, frame.sample_rate, frame.epoch),
            (CENTER, RATE, 0)
        );
        assert_eq!(frame.flags, FrameFlags::NONE);
    }
    assert_eq!(frames[1].time().as_micros(), 5333);
    assert_eq!(rig.state.delivered_samples(), 10_000);
}

/// The regression test for back-pressure reaching the device: a consumer
/// that stops reading loses its own frames and nobody else's.
#[test]
fn stalled_consumer_only_hurts_itself() {
    let mut rig = rig(FlowMode::Realtime);
    let healthy = rig.fan_out.add_tap(8);
    let stalled = rig.fan_out.add_tap(4);
    let samples = block();

    const BLOCKS: u64 = 1000;
    let mut expected_seq = 0;
    for _ in 0..BLOCKS {
        rig.sink.push(&samples, 0);
        for frame in healthy.receiver().try_iter() {
            assert_eq!(frame.seq, expected_seq);
            assert_eq!(frame.flags, FrameFlags::NONE);
            expected_seq = frame.end_seq();
        }
    }

    assert_eq!(rig.state.lost_samples(), 0, "the device lost samples");
    assert_eq!(expected_seq, BLOCKS * BLOCK as u64);
    assert_eq!(healthy.dropped_samples(), 0);
    assert_eq!(stalled.dropped_samples(), (BLOCKS - 4) * BLOCK as u64);

    // What the stalled consumer does have is the oldest data, intact.
    let kept: Vec<u64> = stalled.receiver().try_iter().map(|f| f.seq).collect();
    assert_eq!(kept, vec![0, 4096, 8192, 12288]);
}

#[test]
fn a_consumer_that_hoards_frames_starves_the_device_until_it_lets_go() {
    let mut rig = rig(FlowMode::Realtime);
    let tap = rig.fan_out.add_tap(2);
    let samples = block();

    // A consumer may hold one frame at a time. This one keeps them all.
    let mut hoard = Vec::new();
    for _ in 0..100 {
        rig.sink.push(&samples, 0);
        hoard.extend(tap.receiver().try_iter());
    }
    let lost = rig.state.lost_samples();
    assert!(lost > 0, "the pool should have run dry");
    assert_eq!(lost + rig.state.delivered_samples(), 100 * BLOCK as u64);

    // Once the frames are released the stream resumes, marked as broken.
    hoard.clear();
    rig.sink.push(&samples, 0);
    let frame = tap.try_recv().unwrap();
    assert_eq!(frame.seq, 100 * BLOCK as u64);
    assert!(frame.flags.contains(FrameFlags::DISCONTINUITY));
    assert_eq!(rig.state.lost_samples(), lost);
}

#[test]
fn lost_samples_leave_a_marked_gap() {
    let mut rig = rig(FlowMode::Realtime);
    let tap = rig.fan_out.add_tap(8);
    let samples = block();

    rig.sink.push(&samples, 0);
    rig.sink.push(&samples, 100);
    rig.sink.push(&samples, 0);

    let frames: Vec<_> = tap.receiver().try_iter().collect();
    assert_eq!(frames[0].end_seq(), 4096);
    assert_eq!(frames[1].seq, 4196);
    assert!(frames[1].flags.contains(FrameFlags::DISCONTINUITY));
    assert_eq!(frames[2].seq, frames[1].end_seq());
    assert_eq!(frames[2].flags, FrameFlags::NONE);
    assert_eq!(rig.state.lost_samples(), 100);
}

#[test]
fn retune_starts_a_new_epoch() {
    let mut rig = rig(FlowMode::Realtime);
    let tap = rig.fan_out.add_tap(8);
    let samples = block();

    rig.sink.push(&samples, 0);
    rig.state.retune(7_200_000.0);
    rig.sink.push(&samples, 0);
    rig.sink.push(&samples, 0);

    let frames: Vec<_> = tap.receiver().try_iter().collect();
    assert_eq!((frames[0].epoch, frames[0].center_hz), (0, CENTER));
    assert_eq!((frames[1].epoch, frames[1].center_hz), (1, 7_200_000.0));
    assert!(frames[1].flags.contains(FrameFlags::DISCONTINUITY));
    assert_eq!(frames[2].flags, FrameFlags::NONE);
    // The sample count runs on across a retune.
    assert_eq!(frames[1].seq, 4096);
}

#[test]
fn dropping_a_tap_detaches_it() {
    let mut rig = rig(FlowMode::Realtime);
    let first = rig.fan_out.add_tap(2);
    let second = rig.fan_out.add_tap(2);
    assert_eq!(rig.fan_out.tap_count(), 2);
    drop(first);
    assert_eq!(rig.fan_out.tap_count(), 1);

    rig.sink.push(&block(), 0);
    assert_eq!(second.try_recv().unwrap().seq, 0);

    rig.fan_out.close();
    assert!(second.recv().is_err());
}

#[test]
fn source_events_reach_the_engine() {
    let mut rig = rig(FlowMode::Realtime);
    rig.sink.event(SourceEvent::DeviceGone("unplugged".into()));
    assert_eq!(
        rig.events.try_recv(),
        Ok(SourceEvent::DeviceGone("unplugged".into()))
    );
}

/// In lossless mode a bounded source reaches every consumer complete and in
/// order, however slow the consumers are.
#[test]
fn lossless_mode_conserves_every_sample() {
    const SAMPLES: u64 = 1_000_000;
    let rig = rig(FlowMode::Lossless);

    let consumer = |capacity: usize, delay: Duration| {
        let tap = rig.fan_out.add_tap(capacity);
        thread::spawn(move || {
            let (mut next_seq, mut checksum) = (0u64, 0f64);
            while let Ok(frame) = tap.recv() {
                assert_eq!(frame.seq, next_seq, "gap in a lossless stream");
                assert_eq!(frame.flags, FrameFlags::NONE);
                next_seq = frame.end_seq();
                checksum += frame
                    .samples()
                    .iter()
                    .map(|x| x.norm_sqr() as f64)
                    .sum::<f64>();
                thread::sleep(delay);
            }
            (next_seq, checksum, tap.dropped_samples())
        })
    };
    let fast = consumer(4, Duration::ZERO);
    let slow = consumer(2, Duration::from_micros(300));

    let mut receiver = SimReceiver::new(Scene::forty_metres())
        .with_realtime(false)
        .with_limit(SAMPLES);
    receiver.start(Box::new(rig.sink)).unwrap();

    let event = rig
        .events
        .recv_timeout(Duration::from_secs(60))
        .expect("the source never ended");
    assert_eq!(event, SourceEvent::EndOfStream);
    rig.fan_out.close();

    let (fast_total, fast_sum, fast_dropped) = fast.join().unwrap();
    let (slow_total, slow_sum, slow_dropped) = slow.join().unwrap();
    assert_eq!((fast_total, slow_total), (SAMPLES, SAMPLES));
    assert_eq!((fast_dropped, slow_dropped), (0, 0));
    assert_eq!(fast_sum, slow_sum);
    assert!(fast_sum > 0.0);
    assert_eq!(rig.state.lost_samples(), 0);
    assert_eq!(rig.state.delivered_samples(), SAMPLES);
}
