use crate::{EngineHandle, run_connection};
use hugin_net::{Admission, Grant, QuicListener, ServerConn};
use hugin_proto::Access;
use std::fs::DirBuilder;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::UnixListener;
use tracing::{debug, info, warn};

/// Binds the engine's Unix socket, creating its directory (mode 0700) and
/// replacing a socket file left behind by a dead engine. Fails with
/// `AddrInUse` if a live engine is listening there.
///
/// Must be called from within a tokio runtime.
pub fn bind_unix(path: &Path) -> io::Result<UnixListener> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    if path.exists() {
        if std::os::unix::net::UnixStream::connect(path).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AddrInUse,
                format!("an engine is already listening on {}", path.display()),
            ));
        }
        std::fs::remove_file(path)?;
    }
    UnixListener::bind(path)
}

/// Accepts clients on a Unix socket until the task is cancelled.
pub async fn serve_unix(listener: UnixListener, engine: EngineHandle) {
    loop {
        match listener.accept().await {
            // Whoever can open the socket is the machine's own.
            Ok((stream, _)) => spawn_connection(
                ServerConn::from_stream(stream),
                engine.clone(),
                "unix".to_string(),
                Ok(Grant {
                    name: "local".to_string(),
                    access: Access::Control,
                }),
            ),
            Err(err) => accept_failed(err).await,
        }
    }
}

/// Accepts clients over QUIC until the listener is closed. Each has
/// shown a key of its own, and `admission` says what that key may do
/// here. One it does not let in is told so, with its key, and no more.
pub async fn serve_quic(listener: QuicListener, engine: EngineHandle, admission: Arc<Admission>) {
    while let Some((conn, peer)) = listener.accept().await {
        let (engine, admission) = (engine.clone(), Arc::clone(&admission));
        // The list is a file, and reading it may take its time: not
        // here, where the next client waits.
        tokio::spawn(async move {
            let asked = tokio::task::spawn_blocking(move || admission.admit(&peer.key)).await;
            let admitted =
                asked.unwrap_or_else(|_| Err("this engine could not look you up".into()));
            let key = peer.key.fingerprint();
            match &admitted {
                Ok(grant) => info!(
                    addr = %peer.addr, %key, name = grant.name, access = %grant.access,
                    "client let in"
                ),
                Err(_) => {
                    info!(addr = %peer.addr, %key, "client with a key not on the list refused")
                }
            }
            serve_connection(conn, engine, peer.addr.to_string(), admitted).await;
        });
    }
}

fn spawn_connection(
    conn: ServerConn,
    engine: EngineHandle,
    peer: String,
    admitted: Result<Grant, String>,
) {
    tokio::spawn(serve_connection(conn, engine, peer, admitted));
}

async fn serve_connection(
    conn: ServerConn,
    engine: EngineHandle,
    peer: String,
    admitted: Result<Grant, String>,
) {
    {
        match run_connection(conn, engine, admitted).await {
            Ok(()) => debug!(peer, "connection closed"),
            // A peer that just goes away (including the liveness probe in
            // `bind_unix`) is not worth a warning.
            Err(err) if err.is_disconnect() => debug!(peer, %err, "connection dropped"),
            Err(err) => warn!(peer, %err, "connection ended"),
        }
    }
}

async fn accept_failed(err: io::Error) {
    warn!(%err, "accept failed");
    // Typically out of file descriptors; do not spin.
    tokio::time::sleep(Duration::from_millis(100)).await;
}
