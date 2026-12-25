//! The engine and a client with a bad link between them: packets lost,
//! and nothing getting through at all.

#[path = "support/test_engine.rs"]
mod test_engine;

use hugin_client::{Client, Reconnect, ServerEvent};
use hugin_dev_sim::SimDriver;
use hugin_net::testing::{Impairment, Relay};
use hugin_proto::{
    AudioCodec, ChannelConfig, ClientMsg, Command, Endpoint, MediaKind, ServerMsg, StreamSpec,
};
use hugin_types::{ChannelId, DeviceArgs};
use std::time::{Duration, Instant};
use test_engine::{TestEngine, Transport};

/// An engine with the simulator running and one AM channel, and a relay
/// in front of it.
struct Impaired {
    engine: TestEngine,
    relay: Relay,
    channel: ChannelId,
}

impl Impaired {
    async fn start(impairment: Impairment) -> Impaired {
        let engine = TestEngine::start(Transport::Quic, vec![Box::new(SimDriver)]);
        let handle = engine.engine.handle();
        let config = ChannelConfig {
            freq_hz: 7_180_000.0,
            demod: "hugin.demod.am".into(),
        };
        for cmd in [
            Command::OpenDevice(DeviceArgs::new("sim")),
            Command::StartStream,
            Command::CreateChannel(config),
        ] {
            handle.command(cmd).await.unwrap().unwrap();
        }
        // Looked up over a good link.
        let (_, welcome) = engine.connect("setup").await;
        let channel = welcome.snapshot.channels[0].id;

        let Endpoint::Quic(addr) = &engine.endpoint else {
            unreachable!()
        };
        let relay = Relay::start(addr.parse().unwrap(), impairment, 7).await;
        Impaired {
            engine,
            relay,
            channel,
        }
    }

    /// Where a client connects to have the bad link.
    fn endpoint(&self) -> Endpoint {
        Endpoint::Quic(self.relay.addr().to_string())
    }

    /// Connects as a client that means to stay does: on a bad link a
    /// handshake may be lost altogether, and is then made again.
    async fn connect(&self, name: &str) -> Client {
        Reconnect::new(self.endpoint(), name, self.engine.net.clone())
            .connect(|_, _| {})
            .await
            .unwrap()
            .0
    }

    /// The names of the clients the engine has, asked over a good link.
    async fn clients(&self) -> Vec<String> {
        let (mut observer, _) = self.engine.connect("observer").await;
        observer.send(&ClientMsg::Stats { req: 1 }).await.unwrap();
        loop {
            if let Some(ServerEvent::Msg(ServerMsg::Stats { stats, .. })) =
                observer.recv().await.unwrap()
            {
                return stats
                    .clients
                    .into_iter()
                    .map(|client| client.name)
                    .collect();
            }
        }
    }
}

const OPUS: AudioCodec = AudioCodec::Opus { bitrate: 24_000 };

#[tokio::test(flavor = "multi_thread")]
async fn audio_keeps_coming_and_control_is_whole_at_five_percent_loss() {
    let link = Impaired::start(Impairment::loss(0.05)).await;
    let mut client = link.connect("listener").await;
    let spec = StreamSpec::Audio {
        channel: link.channel,
        codec: OPUS,
    };
    client
        .send(&ClientMsg::Subscribe { sub: 1, spec })
        .await
        .unwrap();

    let listen_for = Duration::from_secs(6);
    let started = Instant::now();
    let (mut packets, mut pings, mut pongs) = (0u32, 0u64, 0u64);
    let mut next_ping = started;
    while started.elapsed() < listen_for + Duration::from_secs(1) {
        if started.elapsed() < listen_for && Instant::now() >= next_ping {
            client.send(&ClientMsg::Ping(pings)).await.unwrap();
            pings += 1;
            next_ping += Duration::from_millis(100);
        }
        let event = tokio::time::timeout(Duration::from_millis(20), client.recv()).await;
        match event {
            Err(_) => {}
            Ok(Ok(Some(ServerEvent::Media(header, _)))) if header.kind == MediaKind::Audio => {
                packets += 1;
            }
            // In order, every one: control is not what a bad link costs.
            Ok(Ok(Some(ServerEvent::Msg(ServerMsg::Pong(value))))) => {
                assert_eq!(value, pongs);
                pongs += 1;
            }
            Ok(Ok(Some(_))) => {}
            Ok(other) => panic!("the connection ended: {:?}", other.map(|_| ())),
        }
    }
    let (_, dropped) = link.relay.counts();
    assert!(dropped > 0, "the link lost nothing");
    assert_eq!(pongs, pings);
    // Fifty packets a second; what is lost is lost, and no more than that.
    let expected = listen_for.as_secs() as u32 * 50;
    assert!(
        packets >= expected * 85 / 100 && packets <= expected * 115 / 100,
        "{packets} audio packets of about {expected}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn every_command_is_answered_at_twenty_percent_loss() {
    let link = Impaired::start(Impairment::loss(0.2)).await;
    let mut client = link.connect("commander").await;
    for n in 0..40u32 {
        let freq_hz = 7_100_000.0 + f64::from(n) * 1000.0;
        let cmd = Command::SetChannelFreq(link.channel, freq_hz);
        client.send(&ClientMsg::Cmd { req: n, cmd }).await.unwrap();
    }
    let mut answered = 0;
    let answers = tokio::time::timeout(Duration::from_secs(20), async {
        while answered < 40 {
            if let Some(ServerEvent::Msg(ServerMsg::CmdResult { req, result })) =
                client.recv().await.unwrap()
            {
                assert_eq!(req, answered);
                result.unwrap();
                answered += 1;
            }
        }
    })
    .await;
    assert!(answers.is_ok(), "{answered} of 40 commands answered");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_gone_silent_is_noticed_at_both_ends() {
    let link = Impaired::start(Impairment::NONE).await;
    let mut client = link.connect("cut-off").await;
    assert!(link.clients().await.contains(&"cut-off".to_string()));

    link.relay.set(Impairment::BLACKHOLE);
    let cut = Instant::now();
    let end = tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            match client.recv().await {
                Ok(Some(_)) => {}
                Ok(None) => return "closed without a word".to_string(),
                Err(err) => return err.to_string(),
            }
        }
    })
    .await
    .expect("the client never noticed");
    assert!(end.contains("nothing heard"), "{end}");
    assert!(
        cut.elapsed() >= Duration::from_secs(6),
        "gave up after {:?}",
        cut.elapsed()
    );

    // The engine has let go of it too, by then or within a moment.
    let gone = tokio::time::timeout(Duration::from_secs(4), async {
        while link.clients().await.contains(&"cut-off".to_string()) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await;
    assert!(gone.is_ok(), "the engine still has the client");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_comes_back_when_the_link_does() {
    let link = Impaired::start(Impairment::NONE).await;
    let mut reconnect = Reconnect::new(link.endpoint(), "returning", link.engine.net.clone());
    let (mut client, _) = reconnect.connect(|_, _| {}).await.unwrap();

    link.relay.set(Impairment::BLACKHOLE);
    let cut = Instant::now();
    while let Ok(Some(_)) = client.recv().await {}
    drop(client);

    // A quarter of a minute without a link in all: long enough for the
    // loss to be noticed and for a first attempt to return to fail.
    let mut waits = 0;
    let mended = async {
        tokio::time::sleep(Duration::from_secs(15).saturating_sub(cut.elapsed())).await;
        link.relay.set(Impairment::NONE);
        Instant::now()
    };
    let (back, mended) = tokio::join!(reconnect.connect(|_, _| waits += 1), mended);
    let (mut client, _) = back.unwrap();
    assert!(waits >= 1);
    assert!(
        mended.elapsed() < Duration::from_secs(12),
        "{:?}",
        mended.elapsed()
    );
    client.send(&ClientMsg::Ping(1)).await.unwrap();
    loop {
        if let Some(ServerEvent::Msg(ServerMsg::Pong(1))) = client.recv().await.unwrap() {
            break;
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn lost_audio_packets_leave_no_hole_in_what_is_played() {
    use hugin_client::{AudioDecoder, AudioTimeline};
    use hugin_proto::MediaHeader;

    let link = Impaired::start(Impairment::loss(0.05)).await;
    let mut client = link.connect("listener").await;
    let spec = StreamSpec::Audio {
        channel: link.channel,
        codec: OPUS,
    };
    client
        .send(&ClientMsg::Subscribe { sub: 1, spec })
        .await
        .unwrap();

    let mut decoder = AudioDecoder::new(OPUS).unwrap();
    let mut timeline = AudioTimeline::new();
    let mut played: Vec<f32> = Vec::new();
    let (mut first, mut last) = (None, 0u64);
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(6) {
        let Ok(event) = tokio::time::timeout(Duration::from_millis(200), client.recv()).await
        else {
            continue;
        };
        if let Some(ServerEvent::Media(header, payload)) = event.unwrap()
            && header.kind == MediaKind::Audio
        {
            let hole = header.flags & MediaHeader::FLAG_DISCONTINUITY != 0;
            // Only the stream's own start is a new beginning here.
            assert_eq!(hole, first.is_none(), "the engine itself dropped audio");
            first.get_or_insert(header.t.as_micros());
            last = last.max(header.t.as_micros());
            timeline.push(header.t, hole, &payload, &mut decoder, &mut played);
        }
    }
    assert!(
        timeline.concealed() >= 5,
        "only {} packets were lost",
        timeline.concealed()
    );

    // As much sound as the time from the first packet to the last, to
    // the sample: nothing shortened by what was lost.
    let span_us = last - first.unwrap() + 20_000;
    assert_eq!(played.len() as u64, span_us * 48 / 1000);
    // And what was lost is not silence, where the station was there all
    // along. Only where several packets in a row are gone does the
    // decoder let the sound die away, and that is rare at this loss.
    let rms =
        |block: &[f32]| (block.iter().map(|x| x * x).sum::<f32>() / block.len() as f32).sqrt();
    let heard = &played[4800..];
    let overall = rms(heard);
    assert!(overall > 0.01, "nothing was heard: {overall}");
    let silent = heard
        .as_chunks::<960>()
        .0
        .iter()
        .filter(|block| rms(&block[..]) < overall * 0.05)
        .count() as u64;
    assert!(
        silent * 2 <= timeline.concealed(),
        "{silent} silent stretches for {} lost packets",
        timeline.concealed()
    );
}
