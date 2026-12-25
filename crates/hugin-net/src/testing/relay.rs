use super::Impairment;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::net::UdpSocket;
use tokio::task::JoinHandle;

/// Stands between clients and an engine's UDP port and treats what
/// passes as its `Impairment` says. Clients connect to `addr()`.
///
/// What is lost and how long each packet waits follow from the seed, so
/// a test meets the same link every time.
pub struct Relay {
    addr: SocketAddr,
    shared: Arc<Shared>,
    task: JoinHandle<()>,
}

struct Shared {
    state: Mutex<(Impairment, fastrand::Rng)>,
    passed: AtomicU64,
    dropped: AtomicU64,
}

impl Shared {
    /// `None` for a packet that is lost, else how long it is held.
    fn fate(&self) -> Option<std::time::Duration> {
        let mut state = self.state.lock().expect("no panic while held");
        let (impairment, rng) = &mut *state;
        if impairment.blackhole || rng.f32() < impairment.loss {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        self.passed.fetch_add(1, Ordering::Relaxed);
        Some(impairment.delay + impairment.jitter.mul_f32(rng.f32()))
    }
}

/// Sends a packet on, now or when its delay is over.
fn forward(socket: &Arc<UdpSocket>, packet: &[u8], to: SocketAddr, shared: &Shared) {
    match shared.fate() {
        None => {}
        Some(delay) if delay.is_zero() => {
            let _ = socket.try_send_to(packet, to);
        }
        Some(delay) => {
            let (socket, packet) = (Arc::clone(socket), packet.to_vec());
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                let _ = socket.send_to(&packet, to).await;
            });
        }
    }
}

impl Relay {
    /// Must be called within a tokio runtime.
    pub async fn start(upstream: SocketAddr, impairment: Impairment, seed: u64) -> Relay {
        let front = Arc::new(
            UdpSocket::bind("127.0.0.1:0")
                .await
                .expect("a UDP port on this machine"),
        );
        let addr = front.local_addr().expect("a bound socket has an address");
        let shared = Arc::new(Shared {
            state: Mutex::new((impairment, fastrand::Rng::with_seed(seed))),
            passed: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
        });

        let task = tokio::spawn({
            let shared = Arc::clone(&shared);
            async move {
                // Each client has a socket of its own towards the engine,
                // so that the engine tells them apart as it would without
                // the relay.
                let mut backs: HashMap<SocketAddr, Arc<UdpSocket>> = HashMap::new();
                let mut packet = vec![0u8; 65536];
                loop {
                    let Ok((len, client)) = front.recv_from(&mut packet).await else {
                        return;
                    };
                    let back = match backs.get(&client) {
                        Some(back) => Arc::clone(back),
                        None => {
                            let Ok(back) = UdpSocket::bind("127.0.0.1:0").await else {
                                continue;
                            };
                            let back = Arc::new(back);
                            backs.insert(client, Arc::clone(&back));
                            tokio::spawn(downstream(
                                Arc::clone(&back),
                                Arc::clone(&front),
                                client,
                                Arc::clone(&shared),
                            ));
                            back
                        }
                    };
                    forward(&back, &packet[..len], upstream, &shared);
                }
            }
        });
        Relay { addr, shared, task }
    }

    /// Where clients connect instead of to the engine.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Changes the link from now on.
    pub fn set(&self, impairment: Impairment) {
        self.shared.state.lock().expect("no panic while held").0 = impairment;
    }

    /// Packets let through and packets lost, so far.
    pub fn counts(&self) -> (u64, u64) {
        (
            self.shared.passed.load(Ordering::Relaxed),
            self.shared.dropped.load(Ordering::Relaxed),
        )
    }
}

/// What the engine sends one client, on its way back.
async fn downstream(
    back: Arc<UdpSocket>,
    front: Arc<UdpSocket>,
    client: SocketAddr,
    shared: Arc<Shared>,
) {
    let mut packet = vec![0u8; 65536];
    while let Ok((len, _)) = back.recv_from(&mut packet).await {
        forward(&front, &packet[..len], client, &shared);
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.task.abort();
    }
}
