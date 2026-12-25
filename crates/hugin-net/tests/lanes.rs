//! The three lanes of a connection, over one stream (as a Unix socket is)
//! and over QUIC, seen from both ends.

use bytes::Bytes;
use hugin_net::{
    ClientConn, FrameReader, Identity, Lanes, Link, NetError, QuicListener, ServerConn, Trust,
};
use hugin_proto::{ClientMsg, Frame, MediaHeader, MediaKind, ServerMsg};
use hugin_types::StreamTime;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
enum Transport {
    Stream,
    Quic,
}

struct Pair {
    client: ClientConn,
    reader: FrameReader,
    lanes: Lanes,
    link: Link,
    /// Keeps the QUIC endpoint alive for the test.
    _listener: Option<QuicListener>,
}

async fn pair(transport: Transport) -> Pair {
    match transport {
        Transport::Stream => {
            let (near, far) = tokio::io::duplex(64 * 1024);
            let server = tokio::spawn(ServerConn::from_stream(far).start());
            let client = ClientConn::over_stream(near).await.unwrap();
            let (reader, lanes, link) = server.await.unwrap().unwrap();
            Pair {
                client,
                reader,
                lanes,
                link,
                _listener: None,
            }
        }
        Transport::Quic => {
            let engine = Identity::generate();
            let listener = QuicListener::bind("127.0.0.1:0".parse().unwrap(), &engine).unwrap();
            let addr = listener.local_addr().to_string();
            let me = Identity::generate();
            let trust = Trust::Pinned(engine.public_key());
            let (connected, accepted) =
                tokio::join!(ClientConn::connect_quic(&addr, &me, trust), async {
                    let (conn, peer) = listener.accept().await.unwrap();
                    assert_eq!(peer.key, me.public_key());
                    conn.start().await.unwrap()
                });
            let (client, key) = connected.unwrap();
            assert_eq!(key, engine.public_key());
            let (reader, lanes, link) = accepted;
            Pair {
                client,
                reader,
                lanes,
                link,
                _listener: Some(listener),
            }
        }
    }
}

fn media(kind: MediaKind, sub: u32, t: u64, len: usize) -> Frame {
    let header = MediaHeader {
        sub,
        t: StreamTime(t),
        flags: 0,
        kind,
        level: 0,
    };
    Frame::Media(header, Bytes::from(vec![t as u8; len]))
}

async fn within<T>(what: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(5), what)
        .await
        .expect("timed out")
}

async fn both(test: impl AsyncFn(Transport)) {
    test(Transport::Stream).await;
    test(Transport::Quic).await;
}

#[tokio::test]
async fn control_goes_both_ways_in_order() {
    both(async |transport| {
        let mut pair = pair(transport).await;
        for n in 0..50 {
            pair.client
                .send(&Frame::control(&ClientMsg::Ping(n)).unwrap())
                .await
                .unwrap();
        }
        for n in 0..50 {
            let frame = within(pair.reader.next()).await.unwrap().unwrap();
            assert_eq!(
                frame.decode_control::<ClientMsg>().unwrap(),
                ClientMsg::Ping(n)
            );
        }
        for n in 0..50 {
            pair.lanes
                .control
                .send(Frame::control(&ServerMsg::Pong(n)).unwrap())
                .await
                .unwrap();
        }
        for n in 0..50 {
            let frame = within(pair.client.recv()).await.unwrap().unwrap();
            assert_eq!(
                frame.decode_control::<ServerMsg>().unwrap(),
                ServerMsg::Pong(n),
                "{transport:?}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn media_arrives_whole_on_its_lane() {
    both(async |transport| {
        let mut pair = pair(transport).await;
        let spectrum = media(MediaKind::Spectrum, 1, 10, 3000);
        let audio = media(MediaKind::Audio, 2, 20, 160);
        // Too large for a datagram: PCM, or many channels in one frame.
        let big_audio = media(MediaKind::Audio, 2, 30, 4000);
        pair.lanes.spectrum.send(spectrum.clone()).await.unwrap();
        pair.lanes.audio.send(audio.clone()).await.unwrap();
        pair.lanes.audio.send(big_audio.clone()).await.unwrap();

        let mut got = Vec::new();
        for _ in 0..3 {
            got.push(within(pair.client.recv()).await.unwrap().unwrap());
        }
        for sent in [spectrum, audio, big_audio] {
            assert!(got.contains(&sent), "{transport:?}");
        }
    })
    .await;
}

#[tokio::test]
async fn a_full_media_lane_does_not_hold_up_control_over_quic() {
    let mut pair = pair(Transport::Quic).await;
    // Nobody reads spectrum: the lane fills and says so.
    let frame = media(MediaKind::Spectrum, 1, 1, 60_000);
    let mut refused = false;
    for _ in 0..2000 {
        if pair.lanes.spectrum.try_send(frame.clone()).is_err() {
            refused = true;
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(refused, "the spectrum lane took everything");

    // Control still gets through, both ways.
    pair.client
        .send(&Frame::control(&ClientMsg::Ping(7)).unwrap())
        .await
        .unwrap();
    let frame = within(pair.reader.next()).await.unwrap().unwrap();
    assert_eq!(
        frame.decode_control::<ClientMsg>().unwrap(),
        ClientMsg::Ping(7)
    );
    assert!(pair.link.stats().is_some());
}

#[tokio::test]
async fn an_engine_with_another_key_is_refused() {
    let engine = Identity::generate();
    let listener = QuicListener::bind("127.0.0.1:0".parse().unwrap(), &engine).unwrap();
    let addr = listener.local_addr().to_string();
    let expected = Identity::generate().public_key();
    let accept = tokio::spawn(async move { listener.accept().await.map(|_| ()) });
    let err = within(ClientConn::connect_quic(
        &addr,
        &Identity::generate(),
        Trust::Pinned(expected),
    ))
    .await
    .err()
    .expect("connected to an engine with the wrong key");
    match err {
        NetError::KeyMismatch {
            expected: wanted,
            found,
        } => {
            assert_eq!(wanted, expected.fingerprint());
            assert_eq!(found, engine.public_key().fingerprint());
        }
        other => panic!("{other}"),
    }
    accept.abort();
}

#[tokio::test]
async fn any_key_is_taken_when_none_is_pinned() {
    let engine = Identity::generate();
    let listener = QuicListener::bind("127.0.0.1:0".parse().unwrap(), &engine).unwrap();
    let addr = listener.local_addr().to_string();
    let me = Identity::generate();
    // A connection is one only when both ends have said what they speak.
    let (connected, _started) =
        tokio::join!(ClientConn::connect_quic(&addr, &me, Trust::Any), async {
            listener.accept().await.unwrap().0.start().await.unwrap()
        });
    assert_eq!(connected.unwrap().1, engine.public_key());
}

#[tokio::test]
async fn nobody_listening_is_an_error_in_time() {
    let started = std::time::Instant::now();
    let result = ClientConn::connect_quic("127.0.0.1:9", &Identity::generate(), Trust::Any).await;
    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(7));
}

#[tokio::test]
async fn closing_one_end_ends_the_other() {
    both(async |transport| {
        let mut pair = pair(transport).await;
        drop(pair.lanes);
        assert!(
            matches!(within(pair.client.recv()).await, None | Some(Err(_))),
            "{transport:?}: the client did not see the engine close"
        );

        let mut pair = self::pair(transport).await;
        drop(pair.client);
        assert!(
            matches!(within(pair.reader.next()).await, None | Some(Err(_))),
            "{transport:?}: the engine did not see the client close"
        );
    })
    .await;
}

#[tokio::test]
async fn an_engine_that_shuts_down_tells_its_clients_at_once() {
    let mut pair = pair(Transport::Quic).await;
    let closer = pair._listener.as_ref().unwrap().closer();
    let started = std::time::Instant::now();
    closer.close("engine stopped").await;
    // Told, not left to find out by hearing nothing for eight seconds.
    let end = within(pair.client.recv()).await;
    // And told why, in the engine's words.
    let Some(Err(NetError::Closed(why))) = end else {
        panic!("{:?}", end.map(|end| end.map(|_| ())));
    };
    assert!(why.contains("engine stopped"), "{why}");
    assert!(within(pair.client.recv()).await.is_none());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    drop(pair.lanes);
}

#[tokio::test]
async fn a_handshake_that_hangs_holds_up_nobody() {
    let engine = Identity::generate();
    let listener = QuicListener::bind("127.0.0.1:0".parse().unwrap(), &engine).unwrap();
    let addr = listener.local_addr();
    let accepting = tokio::spawn(async move {
        while let Some((conn, _)) = listener.accept().await {
            tokio::spawn(conn.start());
        }
    });

    // One whose packets reach the engine, but who never hears an answer.
    let one_way = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let deaf_addr = one_way.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        let mut buf = [0u8; 2048];
        while let Ok((len, from)) = one_way.recv_from(&mut buf).await {
            if from != addr {
                let _ = one_way.send_to(&buf[..len], addr).await;
            }
        }
    });
    let deaf = tokio::spawn(async move {
        let me = Identity::generate();
        let _ = ClientConn::connect_quic(&deaf_addr, &me, Trust::Any).await;
    });
    tokio::time::sleep(Duration::from_millis(300)).await;

    let me = Identity::generate();
    let started = std::time::Instant::now();
    let _conn = ClientConn::connect_quic(&addr.to_string(), &me, Trust::Any)
        .await
        .unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "waited {:?} behind another's handshake",
        started.elapsed()
    );
    deaf.abort();
    accepting.abort();
}

#[tokio::test]
async fn every_address_of_a_name_is_tried() {
    // `localhost` is both ::1 and 127.0.0.1; the engine is on one only.
    let engine = Identity::generate();
    let listener = QuicListener::bind("127.0.0.1:0".parse().unwrap(), &engine).unwrap();
    let port = listener.local_addr().port();
    let accepting = tokio::spawn(async move {
        while let Some((conn, _)) = listener.accept().await {
            tokio::spawn(conn.start());
        }
    });
    let me = Identity::generate();
    let (_conn, key) = ClientConn::connect_quic(&format!("localhost:{port}"), &me, Trust::Any)
        .await
        .unwrap();
    assert_eq!(key, engine.public_key());
    accepting.abort();
}

#[tokio::test]
async fn an_address_that_does_not_answer_is_named() {
    let me = Identity::generate();
    let err = ClientConn::connect_quic("127.0.0.1:9", &me, Trust::Any)
        .await
        .err()
        .unwrap();
    assert!(err.to_string().contains("127.0.0.1:9"), "{err}");
}
