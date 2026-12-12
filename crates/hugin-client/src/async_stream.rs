use tokio::io::{AsyncRead, AsyncWrite};

/// A Unix or TCP stream behind one type.
pub trait AsyncStream: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncStream for T {}
