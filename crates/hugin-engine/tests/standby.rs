//! A receiver that nobody uses is put in standby, and started again when
//! somebody takes its spectrum or a channel's audio.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_client::ServerEvent;
use hugin_proto::{
    AudioCodec, ChannelConfig, ChannelStatus, ClientMsg, Command, EngineState, MediaHeader,
    MediaKind, ServerMsg, SpectrumSource, StateChange, StreamSpec, StreamStatus, Traces,
};
use hugin_types::ChannelId;
use std::time::Duration;
use test_engine::{TestClient, TestEngine, Transport, both};

/// Short, so that the tests are; the engine looks twice a second.
const STANDBY_AFTER: Duration = Duration::from_millis(300);

/// Longer than the engine takes to put an unused receiver in standby.
const LONG_ENOUGH: Duration = Duration::from_millis(1500);

const SPECTRUM: u32 = 1;
const AUDIO: u32 = 2;

/// An engine whose started simulator has one channel, and a client that
/// has asked for nothing.
async fn started(
    transport: Transport,
    standby_after: Option<Duration>,
) -> (TestEngine, TestClient) {
    let engine = TestEngine::resting_after(transport, standby_after);
    let (mut client, _) = engine.connect("idler").await;
    client.start_sim().await;
    let config = ChannelConfig {
        freq_hz: 7_200_000.0,
        demod: "hugin.demod.am".into(),
    };
    client.ok(Command::CreateChannel(config)).await;
    (engine, client)
}

/// Waits until the client is told that the receiver's stream is so.
async fn told(client: &mut TestClient, status: StreamStatus) {
    loop {
        if let ServerMsg::State {
            change: StateChange::Device(Some(device)),
            ..
        } = client.next_msg().await
            && device.stream == status
        {
            return;
        }
    }
}

/// The engine's state as somebody who connects now finds it.
async fn snapshot(engine: &TestEngine) -> EngineState {
    engine.connect("visitor").await.1.snapshot
}

async fn stream_status(engine: &TestEngine) -> StreamStatus {
    snapshot(engine).await.device.expect("a device").stream
}

async fn watch(client: &mut TestClient) {
    let spec = StreamSpec::Spectrum {
        source: SpectrumSource::Wideband,
        f_lo: 6_800_000.0,
        f_hi: 7_400_000.0,
        bins: 512,
        max_fps: 20,
        traces: Traces {
            max: true,
            avg: false,
            min: false,
        },
    };
    let msg = ClientMsg::Subscribe {
        sub: SPECTRUM,
        spec,
    };
    client.send(&msg).await.unwrap();
}

async fn listen(client: &mut TestClient) {
    let spec = StreamSpec::Audio {
        channel: ChannelId(1),
        codec: AudioCodec::Pcm16,
    };
    let msg = ClientMsg::Subscribe { sub: AUDIO, spec };
    client.send(&msg).await.unwrap();
}

/// The header of the next frame of a subscription.
async fn media(client: &mut TestClient, sub: u32) -> MediaHeader {
    loop {
        if let ServerEvent::Media(header, _) = client.next().await
            && header.sub == sub
        {
            return header;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_receiver_nobody_uses_rests_until_its_spectrum_is_asked_for() {
    both(async |transport| {
        // The client stays connected and asks for nothing: that is not use.
        let (engine, mut client) = started(transport, Some(STANDBY_AFTER)).await;
        told(&mut client, StreamStatus::Standby).await;

        let resting = snapshot(&engine).await;
        assert_eq!(resting.device.unwrap().stream, StreamStatus::Standby);
        assert_eq!(resting.channels[0].status, ChannelStatus::Idle);
        assert_eq!(client.stats().await.stream, None);

        watch(&mut client).await;
        told(&mut client, StreamStatus::Streaming).await;
        assert_eq!(media(&mut client, SPECTRUM).await.kind, MediaKind::Spectrum);
        let awake = snapshot(&engine).await;
        assert_eq!(awake.channels[0].status, ChannelStatus::Active);

        // It stays so for as long as the spectrum is taken.
        tokio::time::sleep(LONG_ENOUGH).await;
        assert_eq!(stream_status(&engine).await, StreamStatus::Streaming);

        let msg = ClientMsg::Unsubscribe { sub: SPECTRUM };
        client.send(&msg).await.unwrap();
        told(&mut client, StreamStatus::Standby).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listener_wakes_the_receiver_and_leaving_lets_it_rest() {
    both(async |transport| {
        let (engine, mut client) = started(transport, Some(STANDBY_AFTER)).await;
        told(&mut client, StreamStatus::Standby).await;

        let (mut listener, _) = engine.connect("listener").await;
        listen(&mut listener).await;
        told(&mut client, StreamStatus::Streaming).await;
        // What is heard owes nothing to what was before.
        let first = media(&mut listener, AUDIO).await;
        assert_eq!(first.kind, MediaKind::Audio);
        assert_ne!(first.flags & MediaHeader::FLAG_DISCONTINUITY, 0);

        tokio::time::sleep(LONG_ENOUGH).await;
        assert_eq!(stream_status(&engine).await, StreamStatus::Streaming);

        drop(listener);
        told(&mut client, StreamStatus::Standby).await;
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stopped_receiver_is_not_woken() {
    both(async |transport| {
        let (engine, mut client) = started(transport, Some(STANDBY_AFTER)).await;
        told(&mut client, StreamStatus::Standby).await;

        // Stopped while resting: it is no longer waiting for anybody.
        let changes = client.ok(Command::StopStream).await;
        assert_eq!(changes.device().unwrap().stream, StreamStatus::Stopped);
        watch(&mut client).await;
        listen(&mut client).await;
        tokio::time::sleep(LONG_ENOUGH).await;
        assert_eq!(stream_status(&engine).await, StreamStatus::Stopped);

        // Started again with its spectrum taken, it stays.
        let changes = client.ok(Command::StartStream).await;
        assert_eq!(changes.device().unwrap().stream, StreamStatus::Streaming);
        tokio::time::sleep(LONG_ENOUGH).await;
        assert_eq!(stream_status(&engine).await, StreamStatus::Streaming);
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_engine_told_never_to_rest_keeps_streaming() {
    let (engine, _client) = started(Transport::Unix, None).await;
    tokio::time::sleep(LONG_ENOUGH).await;
    assert_eq!(stream_status(&engine).await, StreamStatus::Streaming);
}
