use crate::LinkStats;

/// A handle on a connection for asking how it is doing and for ending
/// it, apart from what is sent over it.
#[derive(Debug, Clone)]
pub struct Link {
    quic: Option<quinn::Connection>,
}

impl Link {
    /// A stream on this machine: there is nothing to measure.
    pub(crate) fn local() -> Link {
        Link { quic: None }
    }

    pub(crate) fn quic(connection: quinn::Connection) -> Link {
        Link {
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

    /// Ends the connection at once, telling the other end why.
    pub fn close(&self, reason: &str) {
        if let Some(connection) = &self.quic {
            connection.close(CLOSED_BY_US, reason.as_bytes());
        }
    }
}

/// The application's close code: an ordinary end.
pub(crate) const CLOSED_BY_US: quinn::VarInt = quinn::VarInt::from_u32(0);
/// A lane could not be written.
pub(crate) const CLOSED_BROKEN: quinn::VarInt = quinn::VarInt::from_u32(1);
