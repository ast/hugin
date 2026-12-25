//! Channels and their audio over a real socket, with the simulator as the
//! receiver: every demodulator must produce the tones the simulated signals
//! carry.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_client::{Client, ServerEvent};
use hugin_dev_sim::SimDriver;
use hugin_proto::{
    AudioCodec, ChannelConfig, ChannelState, ChannelStatus, ClientMsg, Command, MediaHeader,
    MediaKind, ServerMsg, StateChange, StreamSpec, SubInfo,
};
use hugin_types::{ChannelId, DeviceArgs, ParamValue};
use std::f64::consts::TAU;
use std::time::Duration;
use test_engine::{TestEngine, Transport, both};

const RATE: f64 = 48_000.0;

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

/// Sends a command and returns its result together with the channel states
/// broadcast before the result arrived.
async fn command(client: &mut Client, cmd: Command) -> (Result<(), String>, Vec<ChannelState>) {
    client.send(&ClientMsg::Cmd { req: 99, cmd }).await.unwrap();
    // The result and the state changes travel separately; a ping marks the
    // point by which both have arrived.
    client.send(&ClientMsg::Ping(4242)).await.unwrap();
    let (mut result, mut channels) = (None, Vec::new());
    loop {
        match next_event(client).await {
            ServerEvent::Msg(ServerMsg::CmdResult { req: 99, result: r }) => result = Some(r),
            ServerEvent::Msg(ServerMsg::State {
                change: StateChange::ChannelAdded(state) | StateChange::ChannelChanged(state),
                ..
            }) => channels.push(state),
            ServerEvent::Msg(ServerMsg::Pong(4242)) => {
                // The pong can overtake the result, which comes through the
                // controller.
                if let Some(result) = result {
                    return (result, channels);
                }
                client.send(&ClientMsg::Ping(4242)).await.unwrap();
            }
            _ => {}
        }
    }
}

async fn ok(client: &mut Client, cmd: Command) -> Vec<ChannelState> {
    let (result, channels) = command(client, cmd).await;
    result.expect("command refused");
    channels
}

async fn start_sim(client: &mut Client) {
    ok(client, Command::OpenDevice(DeviceArgs::new("sim"))).await;
    ok(client, Command::StartStream).await;
}

async fn create_channel(client: &mut Client, freq_hz: f64, demod: &str) -> ChannelState {
    let config = ChannelConfig {
        freq_hz,
        demod: format!("hugin.demod.{demod}"),
    };
    ok(client, Command::CreateChannel(config))
        .await
        .pop()
        .expect("no channel state broadcast")
}

async fn subscribe(
    client: &mut Client,
    sub: u32,
    channel: ChannelId,
    codec: AudioCodec,
) -> Result<SubInfo, String> {
    client
        .send(&ClientMsg::Subscribe {
            sub,
            spec: StreamSpec::Audio { channel, codec },
        })
        .await
        .unwrap();
    loop {
        if let ServerEvent::Msg(ServerMsg::SubResult { sub: got, result }) =
            next_event(client).await
            && got == sub
        {
            return result;
        }
    }
}

/// The next `packets` audio frames of a subscription.
async fn frames(client: &mut Client, sub: u32, packets: usize) -> Vec<(MediaHeader, Vec<u8>)> {
    let mut out = Vec::new();
    while out.len() < packets {
        if let ServerEvent::Media(header, payload) = next_event(client).await
            && header.sub == sub
        {
            assert_eq!(header.kind, MediaKind::Audio);
            out.push((header, payload.to_vec()));
        }
    }
    out
}

fn decode_pcm(frames: &[(MediaHeader, Vec<u8>)]) -> Vec<f32> {
    frames
        .iter()
        .flat_map(|(_, payload)| {
            assert_eq!(payload.len(), 1920, "20 ms of 16-bit mono at 48 kHz");
            payload
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| i16::from_le_bytes(*b) as f32 / 32768.0)
        })
        .collect()
}

/// Settled PCM audio of a channel: the first 0.4 s, while filters and gain
/// control settle, are thrown away.
async fn listen(client: &mut Client, channel: ChannelId) -> Vec<f32> {
    let sub = 100 + channel.0;
    subscribe(client, sub, channel, AudioCodec::Pcm16)
        .await
        .unwrap();
    let audio = decode_pcm(&frames(client, sub, 40).await);
    client.send(&ClientMsg::Unsubscribe { sub }).await.unwrap();
    audio[audio.len() - 19_200..].to_vec()
}

/// Level in dB of the tone at `freq`, where 0 dB is a full-scale cosine.
fn level_db(audio: &[f32], freq: f64) -> f64 {
    let n = audio.len();
    let (mut re, mut im, mut window_sum) = (0.0, 0.0, 0.0);
    for (i, &x) in audio.iter().enumerate() {
        let a = TAU * i as f64 / (n - 1) as f64;
        let w = 0.35875 - 0.48829 * a.cos() + 0.14128 * (2.0 * a).cos() - 0.01168 * (3.0 * a).cos();
        let phase = TAU * (freq / RATE * i as f64).fract();
        re += x as f64 * w * phase.cos();
        im -= x as f64 * w * phase.sin();
        window_sum += w;
    }
    20.0 * (2.0 * (re * re + im * im).sqrt() / window_sum)
        .max(1e-12)
        .log10()
}

#[tokio::test(flavor = "multi_thread")]
async fn am_station_gives_its_tone() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, welcome) = engine.connect("listener").await;
        let names: Vec<&str> = welcome
            .demods
            .iter()
            .map(|demod| demod.name.as_str())
            .collect();
        assert_eq!(names, ["AM", "USB", "LSB", "CW"]);
        start_sim(&mut client).await;

        // The simulated broadcast station: 1 kHz at 80 % modulation.
        let channel = create_channel(&mut client, 7_200_000.0, "am").await;
        assert_eq!(channel.status, ChannelStatus::Active);
        assert_eq!(channel.passband, (-4000.0, 4000.0));

        let audio = listen(&mut client, channel.id).await;
        let tone = level_db(&audio, 1000.0);
        // Gain control brings the envelope to -10 dBFS.
        assert!((-14.0..=-8.0).contains(&tone), "1 kHz tone at {tone:.1} dB");
        for other in [400.0, 700.0, 1900.0, 3000.0] {
            assert!(
                level_db(&audio, other) < tone - 50.0,
                "{other} Hz at {:.1} dB",
                level_db(&audio, other)
            );
        }

        // Moving the channel to the other station changes the tone.
        let moved = ok(
            &mut client,
            Command::SetChannelFreq(channel.id, 7_300_000.0),
        )
        .await;
        assert_eq!(moved[0].freq_hz, 7_300_000.0);
        let audio = listen(&mut client, channel.id).await;
        assert!(level_db(&audio, 400.0) > -16.0);
        assert!(level_db(&audio, 1000.0) < -60.0);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sidebands_give_their_two_tones_only_on_the_right_side() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("listener").await;
        start_sim(&mut client).await;

        let usb = create_channel(&mut client, 7_180_000.0, "usb").await;
        let lsb = create_channel(&mut client, 7_120_000.0, "lsb").await;
        assert_eq!(usb.passband, (150.0, 2850.0));
        assert_eq!(lsb.passband, (-2850.0, -150.0));

        // Two channels run at once.
        for channel in [usb.id, lsb.id] {
            let audio = listen(&mut client, channel).await;
            let (low, high) = (level_db(&audio, 700.0), level_db(&audio, 1900.0));
            assert!(
                low > -20.0 && high > -20.0,
                "tones at {low:.1} and {high:.1} dB"
            );
            assert!((low - high).abs() < 0.5);
            assert!(level_db(&audio, 1000.0) < low - 50.0);
        }

        // On the wrong sideband the signal is 60 dB or more down in the filter.
        // Gain control, finding nothing else, turns up by most of its 80 dB
        // range, so what remains of the tone is audible but far below the level
        // of a wanted signal.
        let changed = ok(
            &mut client,
            Command::SetChannelDemod(usb.id, "hugin.demod.lsb".into()),
        )
        .await;
        assert_eq!(
            (changed[0].demod.as_str(), changed[0].passband),
            ("hugin.demod.lsb", (-2850.0, -150.0))
        );
        let audio = listen(&mut client, usb.id).await;
        let residue = level_db(&audio, 700.0);
        assert!(
            residue < -40.0,
            "700 Hz at {residue:.1} dB on the wrong sideband"
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn morse_is_heard_at_the_chosen_pitch() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("listener").await;
        start_sim(&mut client).await;

        let channel = create_channel(&mut client, 7_030_000.0, "cw").await;
        assert_eq!(
            channel
                .params
                .iter()
                .map(|(desc, _)| desc.id.as_str())
                .collect::<Vec<_>>(),
            ["bandwidth", "shape", "pitch"]
        );

        // The key is down for most of "CQ", so the tone dominates the average.
        let audio = listen(&mut client, channel.id).await;
        assert!(
            level_db(&audio, 700.0) > -25.0,
            "700 Hz at {:.1} dB",
            level_db(&audio, 700.0)
        );
        assert!(level_db(&audio, 500.0) < -45.0);

        let pitch = Command::SetChannelParam {
            channel: channel.id,
            id: "pitch".into(),
            value: ParamValue::Float(500.0),
        };
        let changed = ok(&mut client, pitch).await;
        assert_eq!(changed[0].params[2].1, ParamValue::Float(500.0));
        let audio = listen(&mut client, channel.id).await;
        assert!(
            level_db(&audio, 500.0) > -25.0,
            "500 Hz at {:.1} dB",
            level_db(&audio, 500.0)
        );
        assert!(level_db(&audio, 700.0) < -45.0);

        let bad = Command::SetChannelParam {
            channel: channel.id,
            id: "volume".into(),
            value: ParamValue::Int(1),
        };
        assert!(
            command(&mut client, bad)
                .await
                .0
                .unwrap_err()
                .contains("unknown parameter")
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn opus_carries_the_same_audio_in_a_fraction_of_the_bytes() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("listener").await;
        start_sim(&mut client).await;
        let channel = create_channel(&mut client, 7_200_000.0, "am").await;

        let info = subscribe(
            &mut client,
            1,
            channel.id,
            AudioCodec::Opus { bitrate: 32_000 },
        )
        .await;
        assert_eq!(
            info,
            Ok(SubInfo::Audio {
                sample_rate: 48_000,
                channels: 1
            })
        );
        let frames = frames(&mut client, 1, 40).await;

        // Packets are 20 ms apart on the sample clock.
        for pair in frames.windows(2) {
            assert_eq!(pair[1].0.t.as_micros() - pair[0].0.t.as_micros(), 20_000);
        }

        let bytes: usize = frames.iter().map(|(_, payload)| payload.len()).sum();
        let bitrate = bytes as f64 * 8.0 / (frames.len() as f64 * 0.02);
        assert!(
            (20_000.0..40_000.0).contains(&bitrate),
            "{bitrate:.0} bit/s"
        );

        let mut decoder = opus::Decoder::new(48_000, opus::Channels::Mono).unwrap();
        let mut audio = Vec::new();
        for (_, payload) in &frames {
            let mut pcm = [0f32; 960];
            assert_eq!(decoder.decode_float(payload, &mut pcm, false).unwrap(), 960);
            audio.extend_from_slice(&pcm);
        }
        let settled = &audio[audio.len() - 19_200..];
        let tone = level_db(settled, 1000.0);
        assert!((-14.0..=-8.0).contains(&tone), "1 kHz tone at {tone:.1} dB");
        assert!(level_db(settled, 1900.0) < tone - 40.0);

        assert!(
            subscribe(
                &mut client,
                2,
                channel.id,
                AudioCodec::Opus { bitrate: 100 }
            )
            .await
            .is_err()
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn channel_status_follows_the_stream() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("listener").await;

        // A channel can exist before any receiver does.
        let channel = create_channel(&mut client, 7_200_000.0, "am").await;
        assert_eq!(channel.status, ChannelStatus::Idle);
        assert_eq!(channel.id, ChannelId(1));

        ok(&mut client, Command::OpenDevice(DeviceArgs::new("sim"))).await;
        let started = ok(&mut client, Command::StartStream).await;
        assert_eq!(started[0].status, ChannelStatus::Active);

        // It produces audio from the start of the stream, marked as a new start.
        subscribe(&mut client, 1, channel.id, AudioCodec::Pcm16)
            .await
            .unwrap();
        let first = frames(&mut client, 1, 3).await;
        assert_eq!(first[1].0.flags & MediaHeader::FLAG_DISCONTINUITY, 0);

        // Tuning the receiver away leaves the channel outside its passband, and
        // the audio stops.
        let away = ok(&mut client, Command::SetCenter(14_000_000.0)).await;
        assert_eq!(away[0].status, ChannelStatus::OutOfBand);
        tokio::time::sleep(Duration::from_millis(300)).await;
        while tokio::time::timeout(Duration::from_millis(1), client.recv())
            .await
            .is_ok()
        {}
        let silence =
            tokio::time::timeout(Duration::from_millis(300), frames(&mut client, 1, 1)).await;
        assert!(
            silence.is_err(),
            "audio from a channel outside the passband"
        );

        // Back in band it resumes, marked as a new start.
        let back = ok(&mut client, Command::SetCenter(7_100_000.0)).await;
        assert_eq!(back[0].status, ChannelStatus::Active);
        let resumed = frames(&mut client, 1, 1).await;
        assert_ne!(resumed[0].0.flags & MediaHeader::FLAG_DISCONTINUITY, 0);

        let stopped = ok(&mut client, Command::StopStream).await;
        assert_eq!(stopped[0].status, ChannelStatus::Idle);

        // A late joiner sees the channel.
        let (_late, welcome) = engine.connect("late").await;
        assert_eq!(welcome.snapshot.channels.len(), 1);
        assert_eq!(welcome.snapshot.channels[0].status, ChannelStatus::Idle);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn bad_channel_requests_are_refused() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("listener").await;

        let unknown = ChannelConfig {
            freq_hz: 7e6,
            demod: "hugin.demod.psk".into(),
        };
        assert!(
            command(&mut client, Command::CreateChannel(unknown))
                .await
                .0
                .unwrap_err()
                .contains("unknown demodulator")
        );
        let nan = ChannelConfig {
            freq_hz: f64::NAN,
            demod: "hugin.demod.am".into(),
        };
        assert!(
            command(&mut client, Command::CreateChannel(nan))
                .await
                .0
                .is_err()
        );
        assert!(
            command(&mut client, Command::RemoveChannel(ChannelId(7)))
                .await
                .0
                .is_err()
        );
        assert!(
            command(&mut client, Command::SetChannelFreq(ChannelId(7), 7e6))
                .await
                .0
                .is_err()
        );
        assert!(
            subscribe(&mut client, 1, ChannelId(7), AudioCodec::Pcm16)
                .await
                .is_err()
        );

        for _ in 0..8 {
            create_channel(&mut client, 7_100_000.0, "usb").await;
        }
        let ninth = ChannelConfig {
            freq_hz: 7e6,
            demod: "hugin.demod.am".into(),
        };
        assert!(
            command(&mut client, Command::CreateChannel(ninth))
                .await
                .0
                .unwrap_err()
                .contains("at most 8")
        );
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn choosing_the_mode_it_has_leaves_a_channel_as_it_is() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("listener").await;
        start_sim(&mut client).await;
        let channel = create_channel(&mut client, 7_200_000.0, "am").await;
        let narrowed = ok(
            &mut client,
            Command::SetChannelParam {
                channel: channel.id,
                id: "bandwidth".into(),
                value: ParamValue::Float(5000.0),
            },
        )
        .await;
        assert_ne!(narrowed[0].params, channel.params);

        // Nothing changes, so nothing is broadcast, and the setting stays.
        let same = Command::SetChannelDemod(channel.id, "hugin.demod.am".into());
        assert!(ok(&mut client, same).await.is_empty());
        let (_late, welcome) = engine.connect("late").await;
        assert_eq!(welcome.snapshot.channels[0].params, narrowed[0].params);

        // Another mode does start afresh.
        let other = Command::SetChannelDemod(channel.id, "hugin.demod.usb".into());
        assert_eq!(ok(&mut client, other).await[0].demod, "hugin.demod.usb");
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sample_rate_the_receiver_lacks_leaves_the_stream_running() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("listener").await;
        start_sim(&mut client).await;
        let channel = create_channel(&mut client, 7_200_000.0, "am").await;
        subscribe(&mut client, 1, channel.id, AudioCodec::Pcm16)
            .await
            .unwrap();
        frames(&mut client, 1, 3).await;

        let (result, changed) = command(&mut client, Command::SetSampleRate(123_456.0)).await;
        assert!(result.unwrap_err().contains("no sample rate"));
        assert!(changed.is_empty());
        // The audio goes on without a new start.
        let after = frames(&mut client, 1, 5).await;
        for (header, _) in &after {
            assert_eq!(header.flags & MediaHeader::FLAG_DISCONTINUITY, 0);
        }

        // A rate it has restarts the stream at that rate.
        ok(&mut client, Command::SetSampleRate(384_000.0)).await;
        let (_late, welcome) = engine.connect("late").await;
        let device = welcome.snapshot.device.unwrap();
        assert_eq!((device.sample_rate, device.streaming), (384_000.0, true));
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_channel_ends_its_audio() {
    both(async |transport| {
        let engine = start_engine(transport);
        let (mut client, _) = engine.connect("listener").await;
        start_sim(&mut client).await;
        let channel = create_channel(&mut client, 7_200_000.0, "am").await;
        subscribe(&mut client, 1, channel.id, AudioCodec::Pcm16)
            .await
            .unwrap();
        frames(&mut client, 1, 2).await;

        client
            .send(&ClientMsg::Cmd {
                req: 1,
                cmd: Command::RemoveChannel(channel.id),
            })
            .await
            .unwrap();
        loop {
            if let ServerEvent::Msg(ServerMsg::State {
                change: StateChange::ChannelRemoved(id),
                ..
            }) = next_event(&mut client).await
            {
                assert_eq!(id, channel.id);
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        while tokio::time::timeout(Duration::from_millis(1), client.recv())
            .await
            .is_ok()
        {}
        let silence =
            tokio::time::timeout(Duration::from_millis(300), frames(&mut client, 1, 1)).await;
        assert!(silence.is_err(), "audio from a removed channel");

        let (_late, welcome) = engine.connect("late").await;
        assert!(welcome.snapshot.channels.is_empty());
    })
    .await;
}

/// Largest step between neighbouring samples.
fn steepest(audio: &[f32]) -> f32 {
    audio.windows(2).fold(0.0, |steepest, pair| {
        steepest.max((pair[1] - pair[0]).abs())
    })
}

fn rms_db(audio: &[f32]) -> f64 {
    let power: f64 = audio.iter().map(|&x| (x as f64).powi(2)).sum::<f64>() / audio.len() as f64;
    10.0 * power.max(1e-12).log10()
}

/// Listens to a steady signal while a filter setting that keeps the signal
/// inside the passband is changed, and checks that nothing is heard of the
/// change: no gap, no click and no change of level.
async fn change_while_listening(
    transport: Transport,
    freq_hz: f64,
    demod: &str,
    changes: &[(&str, ParamValue)],
) {
    let engine = start_engine(transport);
    let (mut client, _) = engine.connect("listener").await;
    start_sim(&mut client).await;
    let channel = create_channel(&mut client, freq_hz, demod).await;
    subscribe(&mut client, 7, channel.id, AudioCodec::Pcm16)
        .await
        .unwrap();

    // Let filters and gain control settle, then take a second as reference.
    frames(&mut client, 7, 25).await;
    let before = frames(&mut client, 7, 50).await;
    let mut during = Vec::new();
    for (id, value) in changes {
        let cmd = Command::SetChannelParam {
            channel: channel.id,
            id: id.to_string(),
            value: value.clone(),
        };
        client.send(&ClientMsg::Cmd { req: 5, cmd }).await.unwrap();
        // No waiting for the answer: not a packet may be missed here.
        during.extend(frames(&mut client, 7, 10).await);
    }
    during.extend(frames(&mut client, 7, 20).await);

    for (header, _) in before.iter().chain(&during) {
        assert_eq!(
            header.flags & MediaHeader::FLAG_DISCONTINUITY,
            0,
            "the audio was interrupted"
        );
    }
    // Packets follow each other without a gap.
    let mut joined = before.clone();
    joined.extend(during.iter().cloned());
    for pair in joined.windows(2) {
        assert_eq!(pair[1].0.t.0 - pair[0].0.t.0, 20_000);
    }

    let (before, during) = (decode_pcm(&before), decode_pcm(&during));
    // A click is a step far steeper than anything in the signal itself.
    let usual = steepest(&before);
    let seam = steepest(&[before[before.len() - 1], during[0]]);
    let worst = steepest(&during).max(seam);
    assert!(
        worst < usual * 1.5,
        "a step of {worst} where the signal's steepest is {usual}"
    );
    let reference = rms_db(&before);
    for (index, packet) in during.chunks(960).enumerate() {
        let level = rms_db(packet);
        assert!(
            (level - reference).abs() < 1.0,
            "packet {index} at {level:.1} dB, {reference:.1} dB before the change"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_the_am_filter_is_not_heard() {
    both(async |transport| {
        // The 1 kHz tone of the station passes every one of these.
        change_while_listening(
            transport,
            7_200_000.0,
            "am",
            &[
                ("bandwidth", ParamValue::Float(5000.0)),
                ("bandwidth", ParamValue::Float(10_000.0)),
                ("bandwidth", ParamValue::Float(3000.0)),
            ],
        )
        .await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changing_the_sideband_filter_is_not_heard() {
    both(async |transport| {
        // The two tones, 700 and 1900 Hz, pass every one of these.
        change_while_listening(
            transport,
            7_180_000.0,
            "usb",
            &[
                ("high_cut", ParamValue::Float(2400.0)),
                ("low_cut", ParamValue::Float(400.0)),
                ("high_cut", ParamValue::Float(3500.0)),
                ("low_cut", ParamValue::Float(100.0)),
            ],
        )
        .await;
    })
    .await;
}
