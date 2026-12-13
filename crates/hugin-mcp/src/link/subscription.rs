use super::media::Media;
use super::request::Request;
use hugin_proto::SubInfo;
use tokio::sync::mpsc;

/// A stream of media frames from the engine. Dropping it ends the
/// subscription.
pub struct Subscription {
    pub(super) sub: u32,
    pub info: SubInfo,
    pub(super) media: mpsc::UnboundedReceiver<Media>,
    pub(super) requests: mpsc::UnboundedSender<Request>,
}

impl Subscription {
    /// The next frame, or `None` once the connection is gone.
    pub async fn next(&mut self) -> Option<Media> {
        self.media.recv().await
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let _ = self.requests.send(Request::Unsubscribe { sub: self.sub });
    }
}
