//! Device control and spectrum subscriptions over a real socket, with the
//! simulator as the receiver.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_client::{Client, ServerEvent};
use hugin_dev_sim::SimDriver;
use hugin_proto::{
    ClientMsg, Command, DeviceState, MediaHeader, ServerMsg, SpectrumFrame, SpectrumSource,
    StateChange, StreamSpec, SubInfo, Traces,
};
use hugin_types::DeviceArgs;
use std::time::Duration;
use test_engine::{TestEngine, Transport, both};

const CENTER: f64 = 7_100_000.0;
const RATE: f64 = 768_000.0;

fn start_engine(transport: Transport) -> TestEngine {
    TestEngine::start(transport, vec![Box::new(SimDriver)])
}

async fn next_event(client: &mut Client) -> ServerEvent {
    tokio::time::timeout(Duration::from_secs(10), client.recv())
        .await
        .expect("timed out waiting for the engine")
        .expect("protocol error")
        .expect("engine closed the connection")
}

/// Sends a command and returns its result, skipping everything else.
async fn command(client: &mut Client, cmd: Command) -> Result<(), String> {
    client.send(&ClientMsg::Cmd { req: 99, cmd }).await.unwrap();
    loop {
        if let ServerEvent::Msg(ServerMsg::CmdResult { req: 99, result }) = next_event(client).await
        {
            return result;
        }
    }
}

/// The next device state the engine broadcasts.
async fn next_device_state(client: &mut Client) -> Option<DeviceState> {
    loop {
        if let ServerEvent::Msg(ServerMsg::State {
            change: StateChange::Device(device),
            ..
        }) = next_event(client).await
        {
            return device;
        }
    }
}

/// The next spectrum frame of a subscription.
async fn next_frame(client: &mut Client, sub: u32) -> (MediaHeader, SpectrumFrame) {
    loop {
        if let ServerEvent::Media(header, payload) = next_event(client).await
            && header.sub == sub
        {
            return (header, SpectrumFrame::decode(payload).unwrap());
        }
    }
}

async fn subscribe(
    client: &mut Client,
    sub: u32,
    f_lo: f64,
    f_hi: f64,
    bins: u16,
) -> Result<SubInfo, String> {
    let spec = StreamSpec::Spectrum {
        source: SpectrumSource::Wideband,
        f_lo,
        f_hi,
        bins,
        max_fps: 20,
        traces: Traces {
            max: true,
            avg: true,
            min: false,
        },
    };
    client
        .send(&ClientMsg::Subscribe { sub, spec })
        .await
        .unwrap();
    loop {
        if let ServerEvent::Msg(ServerMsg::SubResult { sub: got, result }) =
            next_event(client).await
        {
            assert_eq!(got, sub);
            return result;
        }
    }
}

/// Highest level in dBFS per bin of the max trace over `frames` frames.
async fn peaks(client: &mut Client, sub: u32, frames: usize) -> Vec<Option<f32>> {
    let mut levels: Vec<u8> = Vec::new();
    for _ in 0..frames {
        let (_, frame) = next_frame(client, sub).await;
        levels.resize(frame.bins as usize, 0);
        for (level, &new) in levels.iter_mut().zip(frame.trace(0)) {
            *level = (*level).max(new);
        }
    }
    levels.into_iter().map(SpectrumFrame::dequantize).collect()
}

async fn open_and_start(client: &mut Client, device: &str) {
    let args: DeviceArgs = device.parse().unwrap();
    command(client, Command::OpenDevice(args)).await.unwrap();
    command(client, Command::StartStream).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn device_lifecycle_is_broadcast() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut controller, _) = engine.connect("controller").await;
        let (mut watcher, _) = engine.connect("watcher").await;

        assert_eq!(
            command(&mut controller, Command::StartStream).await,
            Err("no device is open".into())
        );
        let unknown = command(
            &mut controller,
            Command::OpenDevice(DeviceArgs::new("nonesuch")),
        )
        .await;
        assert!(unknown.unwrap_err().contains("unknown driver"));

        command(&mut controller, Command::OpenDevice(DeviceArgs::new("sim")))
            .await
            .unwrap();
        let opened = next_device_state(&mut watcher).await.expect("a device");
        assert_eq!(opened.driver, "sim");
        assert_eq!(
            (opened.center_hz, opened.sample_rate, opened.streaming),
            (CENTER, RATE, false)
        );
        assert!(opened.sample_rates.contains(&192_000.0));
        assert_eq!(opened.params[0].0.id, "noise");

        command(&mut controller, Command::StartStream)
            .await
            .unwrap();
        assert!(next_device_state(&mut watcher).await.unwrap().streaming);

        // The device reports the frequency it actually tuned to.
        command(&mut controller, Command::SetCenter(-1.0))
            .await
            .unwrap();
        assert_eq!(
            next_device_state(&mut watcher).await.unwrap().center_hz,
            0.0
        );

        // Changing the rate restarts the stream behind the scenes.
        command(&mut controller, Command::SetSampleRate(192_000.0))
            .await
            .unwrap();
        let retimed = next_device_state(&mut watcher).await.unwrap();
        assert_eq!((retimed.sample_rate, retimed.streaming), (192_000.0, true));
        // A rate it does not have is refused with the stream left alone: the
        // next thing the watcher hears of is the stop.
        assert!(
            command(&mut controller, Command::SetSampleRate(1.0))
                .await
                .is_err()
        );

        command(&mut controller, Command::StopStream).await.unwrap();
        let stopped = next_device_state(&mut watcher).await.unwrap();
        assert_eq!((stopped.sample_rate, stopped.streaming), (192_000.0, false));

        command(&mut controller, Command::CloseDevice)
            .await
            .unwrap();
        assert_eq!(next_device_state(&mut watcher).await, None);

        // A late joiner sees the same.
        let (_late, welcome) = engine.connect("late").await;
        assert_eq!(welcome.snapshot.device, None);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn spectrum_shows_the_simulated_band() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("viewer").await;
        open_and_start(&mut client, "sim").await;

        // The whole band at 1 kHz per bin, plus 100 kHz beyond each edge.
        let (f_lo, f_hi) = (
            CENTER - RATE / 2.0 - 100_000.0,
            CENTER + RATE / 2.0 + 100_000.0,
        );
        let info = subscribe(&mut client, 1, f_lo, f_hi, 968).await.unwrap();
        assert_eq!(
            info,
            SubInfo::Spectrum {
                f_lo,
                f_hi,
                bins: 968
            }
        );

        let (header, frame) = next_frame(&mut client, 1).await;
        assert_eq!((frame.f_lo, frame.f_hi, frame.bins), (f_lo, f_hi, 968));
        assert_eq!(
            frame.traces,
            Traces {
                max: true,
                avg: true,
                min: false
            }
        );
        assert_eq!(frame.dur_us, 50_000);
        assert_ne!(
            header.flags & MediaHeader::FLAG_DISCONTINUITY,
            0,
            "the first frame starts the stream"
        );

        // Rows follow each other without gaps on the sample clock.
        let (second, _) = next_frame(&mut client, 1).await;
        assert_eq!(second.t.as_micros() - header.t.as_micros(), 50_000);
        assert_eq!(second.flags & MediaHeader::FLAG_DISCONTINUITY, 0);

        let levels = peaks(&mut client, 1, 6).await;
        let bin = |freq: f64| ((freq - f_lo) / 1000.0) as usize;

        // Beyond the receiver's passband there is no data.
        assert_eq!(levels[bin(6_650_000.0)], None);
        assert_eq!(levels[bin(7_550_000.0)], None);

        // AM carrier of the -30 dBFS station: 1/1.8 of the envelope peak, less
        // the Hann window's 1.76 dB.
        let am = levels[bin(7_200_000.0)].unwrap();
        assert!((-39.0..=-35.5).contains(&am), "AM carrier at {am} dBFS");
        // Its sidebands are 1 kHz away, 8 dB down.
        let sideband = levels[bin(7_201_000.0)].unwrap();
        assert!(
            (am - sideband - 7.96).abs() < 1.5,
            "sideband at {sideband} dBFS"
        );

        let carrier = levels[bin(7_050_000.0)].unwrap();
        assert!(
            (-64.0..=-61.0).contains(&carrier),
            "carrier at {carrier} dBFS"
        );
        // Morse elements are shorter than the third of a second each FFT spans,
        // so the keyed signal reads lower than its -40 dBFS key-down level.
        let cw = levels[bin(7_030_000.0)].unwrap();
        assert!((-52.0..=-41.0).contains(&cw), "CW at {cw} dBFS");

        // Between the signals there is only the noise floor.
        let quiet = levels[bin(7_250_000.0)].unwrap();
        assert!(quiet < -130.0, "noise floor at {quiet} dBFS");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn zoom_and_retune() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("viewer").await;
        open_and_start(&mut client, "sim").await;

        // 10 kHz around the AM station at 100 Hz per bin.
        subscribe(&mut client, 5, 7_195_000.0, 7_205_000.0, 100)
            .await
            .unwrap();
        let levels = peaks(&mut client, 5, 4).await;
        let carrier = levels[50].unwrap();
        assert!(
            (-39.0..=-35.5).contains(&carrier),
            "carrier at {carrier} dBFS"
        );
        assert!((carrier - levels[40].unwrap() - 7.96).abs() < 1.5);
        assert!((carrier - levels[60].unwrap() - 7.96).abs() < 1.5);
        assert!(levels[25].unwrap() < -120.0);

        // Retuning does not move signals on an absolute frequency axis, and the
        // first frame afterwards is marked.
        command(&mut client, Command::SetCenter(CENTER + 150_000.0))
            .await
            .unwrap();
        loop {
            let (header, _) = next_frame(&mut client, 5).await;
            if header.flags & MediaHeader::FLAG_DISCONTINUITY != 0 {
                break;
            }
        }
        let levels = peaks(&mut client, 5, 4).await;
        let carrier = levels[50].unwrap();
        assert!(
            (-39.0..=-35.5).contains(&carrier),
            "carrier at {carrier} dBFS after the retune"
        );

        // Panning replaces the subscription in place.
        let spec = StreamSpec::Spectrum {
            source: SpectrumSource::Wideband,
            f_lo: 7_295_000.0,
            f_hi: 7_305_000.0,
            bins: 100,
            max_fps: 20,
            traces: Traces::MAX,
        };
        client
            .send(&ClientMsg::UpdateSub { sub: 5, spec })
            .await
            .unwrap();
        let frame = loop {
            let (_, frame) = next_frame(&mut client, 5).await;
            if frame.f_lo == 7_295_000.0 {
                break frame;
            }
        };
        assert_eq!(frame.traces, Traces::MAX);
        // The second AM station: -35 dBFS peak, 50 % modulation.
        let second = SpectrumFrame::dequantize(frame.trace(0)[50]).unwrap();
        assert!(
            (-42.5..=-39.0).contains(&second),
            "second station at {second} dBFS"
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_subscriptions_are_refused() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("viewer").await;

        assert!(
            subscribe(&mut client, 1, 7_200_000.0, 7_100_000.0, 100)
                .await
                .is_err()
        );
        assert!(
            subscribe(&mut client, 1, 7_100_000.0, 7_200_000.0, 0)
                .await
                .is_err()
        );
        assert!(
            subscribe(&mut client, 1, f64::NAN, 7_200_000.0, 100)
                .await
                .is_err()
        );
        // Numbers, but so far apart that the width of the range is not one.
        assert!(
            subscribe(&mut client, 1, -1e308, 1e308, 4096)
                .await
                .is_err()
        );

        let audio = StreamSpec::Audio {
            channel: hugin_types::ChannelId(1),
            codec: hugin_proto::AudioCodec::Pcm16,
        };
        client
            .send(&ClientMsg::Subscribe {
                sub: 2,
                spec: audio,
            })
            .await
            .unwrap();
        match next_event(&mut client).await {
            ServerEvent::Msg(ServerMsg::SubResult {
                sub: 2,
                result: Err(_),
            }) => {}
            other => panic!("expected a refusal, got {other:?}"),
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn frames_stop_with_the_stream_and_after_unsubscribe() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("viewer").await;
        open_and_start(&mut client, "sim").await;
        subscribe(&mut client, 1, CENTER - 10_000.0, CENTER + 10_000.0, 100)
            .await
            .unwrap();
        next_frame(&mut client, 1).await;

        client
            .send(&ClientMsg::Unsubscribe { sub: 1 })
            .await
            .unwrap();
        // A ping comes back after anything sent before the unsubscribe took
        // effect; after it, nothing more may arrive.
        client.send(&ClientMsg::Ping(1)).await.unwrap();
        loop {
            if let ServerEvent::Msg(ServerMsg::Pong(1)) = next_event(&mut client).await {
                break;
            }
        }
        let silence = tokio::time::timeout(Duration::from_millis(300), client.recv()).await;
        assert!(silence.is_err(), "got {silence:?} after unsubscribing");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bounded_source_ends_the_stream() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("viewer").await;
        subscribe(&mut client, 1, CENTER - 100_000.0, CENTER + 100_000.0, 200)
            .await
            .unwrap();

        // Half a second of signal, delivered as fast as the engine takes it.
        let args: DeviceArgs = "sim,samples=384000,realtime=false".parse().unwrap();
        command(&mut client, Command::OpenDevice(args))
            .await
            .unwrap();
        client
            .send(&ClientMsg::Cmd {
                req: 1,
                cmd: Command::StartStream,
            })
            .await
            .unwrap();

        let mut frames = 0;
        let mut saw_start = false;
        loop {
            match next_event(&mut client).await {
                ServerEvent::Media(..) => frames += 1,
                ServerEvent::Msg(ServerMsg::State {
                    origin,
                    change: StateChange::Device(Some(device)),
                    ..
                }) => {
                    if device.streaming {
                        saw_start = true;
                    } else if saw_start {
                        // The engine stopped the stream by itself.
                        assert_eq!(origin, None);
                        break;
                    }
                }
                _ => {}
            }
        }
        // Rows are counted out in samples, not time: the first is complete after
        // one FFT length (262144 samples), then one follows every 38400 samples.
        // 384000 samples hold exactly four.
        assert_eq!(frames, 4);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn min_and_max_bracket_what_is_in_a_column() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, welcome) = engine.connect("viewer").await;
        assert_eq!(welcome.snapshot.spectrum.fft_size, 262_144);
        open_and_start(&mut client, "sim").await;

        // 1 kHz columns: about 340 FFT bins each.
        let (f_lo, f_hi) = (7_150_000.0, 7_250_000.0);
        let spec = StreamSpec::Spectrum {
            source: SpectrumSource::Wideband,
            f_lo,
            f_hi,
            bins: 100,
            max_fps: 20,
            traces: Traces {
                max: true,
                avg: true,
                min: true,
            },
        };
        client
            .send(&ClientMsg::Subscribe { sub: 3, spec })
            .await
            .unwrap();
        let (_, frame) = next_frame(&mut client, 3).await;
        let trace = |index: usize| -> Vec<f32> {
            frame
                .trace(index)
                .iter()
                .map(|&v| SpectrumFrame::dequantize(v).unwrap())
                .collect()
        };
        let (max, avg, min) = (trace(0), trace(1), trace(2));

        for column in 0..100 {
            assert!(
                min[column] <= avg[column] && avg[column] <= max[column],
                "column {column}"
            );
        }
        // The column holding the AM carrier: its peak is the carrier, its
        // minimum the noise between the carrier and its sidebands.
        assert!((-39.0..=-35.5).contains(&max[50]), "max {}", max[50]);
        assert!(min[50] < -120.0, "min {}", min[50]);
        // A column of noise only: the 340 bins spread over tens of dB.
        assert!(
            max[25] < -130.0 && max[25] - min[25] > 10.0,
            "noise from {} to {}",
            min[25],
            max[25]
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fft_size_and_row_rate_can_be_changed_while_streaming() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, welcome) = engine.connect("viewer").await;
        open_and_start(&mut client, "sim").await;
        subscribe(&mut client, 1, CENTER - 5_000.0, CENTER + 5_000.0, 100)
            .await
            .unwrap();
        assert_eq!(next_frame(&mut client, 1).await.1.dur_us, 50_000);

        // A short FFT at 50 rows per second: rows are 15360 samples, 20 ms,
        // apart. The subscription takes at most 20 frames per second, so each
        // frame merges three rows.
        let config = hugin_proto::SpectrumConfig {
            fft_size: 4096,
            rows_per_s: 50.0,
            ..welcome.snapshot.spectrum
        };
        command(&mut client, Command::SetSpectrum(config))
            .await
            .unwrap();
        let mut seen = Vec::new();
        let first = loop {
            let (header, frame) = next_frame(&mut client, 1).await;
            if frame.dur_us == 60_000 {
                break header;
            }
            seen.push(frame.dur_us);
            assert!(seen.len() < 50, "no 60 ms frames; saw {seen:?}");
        };
        let (second, _) = next_frame(&mut client, 1).await;
        assert_eq!(second.t.as_micros() - first.t.as_micros(), 60_000);
    })
    .await;
}
