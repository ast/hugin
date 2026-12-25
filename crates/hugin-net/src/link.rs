use crate::LinkStats;
use std::sync::Arc;
use tokio::sync::Notify;

/// A handle on a connection for asking how it is doing and for ending
/// it, apart from what is sent over it.
#[derive(Debug, Clone)]
pub struct Link {
    quic: Option<quinn::Connection>,
    /// Told when this end closes the connection: what writes to a
    /// stream stops, whatever it was waiting for.
    ended: Arc<Notify>,
}

impl Link {
    /// A stream on this machine: there is nothing to measure.
    pub(crate) fn local() -> Link {
        Link {
            quic: None,
            ended: Arc::new(Notify::new()),
        }
    }

    pub(crate) fn quic(connection: quinn::Connection) -> Link {
        Link {
            ended: Arc::new(Notify::new()),
            quic: Some(connection),
        }
    }

    /// `None` for a connection on this machine.
    pub fn stats(&self) -> Option<LinkStats> {
        let path = self.quic.as_ref()?.stats().path;
        Some(LinkStats {
            rtt: path.rtt,
            sent_packets: path.sent_packets,
            lost_packets: path.lost_packets,
            congestion_window: path.cwnd,
        })
    }

    /// Why the connection ended, in words for the user, once it has.
    /// `None` while it is up, and for a connection on this machine, where
    /// the stream's own end says all there is to say.
    pub fn close_reason(&self) -> Option<String> {
        use quinn::ConnectionError::{ApplicationClosed, LocallyClosed, TimedOut};
        Some(match self.quic.as_ref()?.close_reason()? {
            ApplicationClosed(close) => {
                let said = String::from_utf8_lossy(&close.reason);
                if said.is_empty() {
                    "the other end closed the connection".to_string()
                } else {
                    said.into_owned()
                }
            }
            TimedOut => format!(
                "nothing heard from the other end for {} seconds",
                crate::IDLE_TIMEOUT.as_secs()
            ),
            LocallyClosed => "closed from this end".to_string(),
            other => other.to_string(),
        })
    }

    /// Ends the connection at once, telling the other end why.
    pub fn close(&self, reason: &str) {
        if let Some(connection) = &self.quic {
            connection.close(CLOSED_BY_US, reason.as_bytes());
        }
        self.ended.notify_one();
    }

    pub(crate) fn ended(&self) -> Arc<Notify> {
        Arc::clone(&self.ended)
    }
}

/// The application's close code: an ordinary end.
pub(crate) const CLOSED_BY_US: quinn::VarInt = quinn::VarInt::from_u32(0);
/// A lane could not be written.
pub(crate) const CLOSED_BROKEN: quinn::VarInt = quinn::VarInt::from_u32(1);
