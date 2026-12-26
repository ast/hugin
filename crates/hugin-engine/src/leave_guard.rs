use crate::EngineHandle;
use hugin_types::ClientId;

/// Tells the controller that the client is gone, however the connection ends.
pub(crate) struct LeaveGuard {
    pub(crate) engine: EngineHandle,
    pub(crate) client: ClientId,
}

impl Drop for LeaveGuard {
    fn drop(&mut self) {
        self.engine.leave(self.client);
    }
}
