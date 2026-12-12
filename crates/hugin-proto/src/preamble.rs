use crate::{MAGIC, PROTO_VERSION, ProtoError};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// Sends this side's magic and protocol version. This layout never changes.
pub async fn write_preamble<W: AsyncWrite + Unpin>(w: &mut W) -> Result<(), ProtoError> {
    let mut buf = [0u8; 6];
    buf[..4].copy_from_slice(&MAGIC);
    buf[4..].copy_from_slice(&PROTO_VERSION.to_le_bytes());
    w.write_all(&buf).await?;
    w.flush().await?;
    Ok(())
}

/// Reads the peer's preamble and checks that it speaks our protocol version.
pub async fn read_preamble<R: AsyncRead + Unpin>(r: &mut R) -> Result<(), ProtoError> {
    let mut buf = [0u8; 6];
    r.read_exact(&mut buf).await?;
    let magic = [buf[0], buf[1], buf[2], buf[3]];
    if magic != MAGIC {
        return Err(ProtoError::BadMagic(magic));
    }
    let theirs = u16::from_le_bytes([buf[4], buf[5]]);
    if theirs != PROTO_VERSION {
        return Err(ProtoError::VersionMismatch {
            ours: PROTO_VERSION,
            theirs,
        });
    }
    Ok(())
}

/// Both sides send first and then read, so each learns the other's version
/// even when they differ.
pub async fn exchange_preamble<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
) -> Result<(), ProtoError> {
    write_preamble(stream).await?;
    read_preamble(stream).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn matching_versions() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let (ra, rb) = tokio::join!(exchange_preamble(&mut a), exchange_preamble(&mut b));
        ra.unwrap();
        rb.unwrap();
    }

    #[tokio::test]
    async fn version_mismatch_is_reported() {
        let (mut a, mut b) = tokio::io::duplex(64);
        let mut other = [0u8; 6];
        other[..4].copy_from_slice(&MAGIC);
        other[4..].copy_from_slice(&(PROTO_VERSION + 1).to_le_bytes());
        b.write_all(&other).await.unwrap();

        match exchange_preamble(&mut a).await {
            Err(ProtoError::VersionMismatch { ours, theirs }) => {
                assert_eq!(ours, PROTO_VERSION);
                assert_eq!(theirs, PROTO_VERSION + 1);
            }
            other => panic!("expected a version mismatch, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn bad_magic_is_reported() {
        let (mut a, mut b) = tokio::io::duplex(64);
        b.write_all(b"GET / ").await.unwrap();
        assert!(matches!(
            exchange_preamble(&mut a).await,
            Err(ProtoError::BadMagic(_))
        ));
    }
}
