//! Length-prefixed binary framing (`[u32 big-endian length][payload bytes]`).
//!
//! Provides pure header encode/decode helpers, synchronous `std::io` framing for
//! subprocess plugins, and optional `tokio::io` async framing behind the `async`
//! feature flag.

use std::io::{Error, ErrorKind, Read, Result as IoResult, Write};

/// Size of the big-endian length prefix header in bytes.
pub const HEADER_LEN: usize = 4;

/// Maximum permitted frame payload length (16 MiB).
pub const MAX_FRAME_LEN: usize = 16 * 1024 * 1024;

/// Errors raised when encoding or decoding a frame header.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FramingError {
    #[error("payload length {len} exceeds maximum frame size {max}")]
    PayloadTooLarge { len: usize, max: usize },
    #[error("incoming frame length {len} exceeds maximum frame size {max}")]
    FrameTooLarge { len: usize, max: usize },
}

/// Encode `payload_len` into a 4-byte big-endian header.
pub fn encode_header(payload_len: usize) -> Result<[u8; HEADER_LEN], FramingError> {
    if payload_len > MAX_FRAME_LEN {
        return Err(FramingError::PayloadTooLarge {
            len: payload_len,
            max: MAX_FRAME_LEN,
        });
    }
    let len_u32 = u32::try_from(payload_len).map_err(|_| FramingError::PayloadTooLarge {
        len: payload_len,
        max: MAX_FRAME_LEN,
    })?;
    Ok(len_u32.to_be_bytes())
}

/// Decode a 4-byte big-endian header into the payload length.
pub fn decode_header(header: [u8; HEADER_LEN]) -> Result<usize, FramingError> {
    let len = u32::from_be_bytes(header) as usize;
    if len > MAX_FRAME_LEN {
        return Err(FramingError::FrameTooLarge {
            len,
            max: MAX_FRAME_LEN,
        });
    }
    Ok(len)
}

/// Encode a full length-prefixed frame (`header || payload`) in memory.
pub fn encode_frame(payload: &[u8]) -> Result<Vec<u8>, FramingError> {
    let header = encode_header(payload.len())?;
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(&header);
    out.extend_from_slice(payload);
    Ok(out)
}

fn invalid_data(err: FramingError) -> Error {
    Error::new(ErrorKind::InvalidData, err)
}

/// Synchronously write one length-prefixed frame and flush the writer.
pub fn write_frame<W: Write>(writer: &mut W, payload: &[u8]) -> IoResult<()> {
    let header = encode_header(payload.len()).map_err(invalid_data)?;
    writer.write_all(&header)?;
    writer.write_all(payload)?;
    writer.flush()
}

/// Synchronously read one length-prefixed frame.
pub fn read_frame<R: Read>(reader: &mut R) -> IoResult<Vec<u8>> {
    let mut header = [0u8; HEADER_LEN];
    reader.read_exact(&mut header)?;
    let len = decode_header(header).map_err(invalid_data)?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf)?;
    Ok(buf)
}

/// Asynchronously write one length-prefixed frame and flush the writer.
#[cfg(feature = "async")]
pub async fn write_frame_async<W: tokio::io::AsyncWriteExt + Unpin>(
    writer: &mut W,
    payload: &[u8],
) -> IoResult<()> {
    let header = encode_header(payload.len()).map_err(invalid_data)?;
    writer.write_all(&header).await?;
    writer.write_all(payload).await?;
    writer.flush().await
}

/// Asynchronously read one length-prefixed frame.
#[cfg(feature = "async")]
pub async fn read_frame_async<R: tokio::io::AsyncReadExt + Unpin>(
    reader: &mut R,
) -> IoResult<Vec<u8>> {
    let mut header = [0u8; HEADER_LEN];
    reader.read_exact(&mut header).await?;
    let len = decode_header(header).map_err(invalid_data)?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn encode_decode_header_roundtrip() {
        for len in [0usize, 1, 42, 4096, MAX_FRAME_LEN] {
            let header = encode_header(len).unwrap();
            assert_eq!(decode_header(header).unwrap(), len);
        }

        let frame = encode_frame(b"braint").unwrap();
        assert_eq!(&frame[..HEADER_LEN], &6u32.to_be_bytes());
        assert_eq!(&frame[HEADER_LEN..], b"braint");
    }

    #[test]
    fn rejects_oversized_payload_and_header() {
        let too_big = MAX_FRAME_LEN + 1;
        assert_eq!(
            encode_header(too_big),
            Err(FramingError::PayloadTooLarge {
                len: too_big,
                max: MAX_FRAME_LEN,
            })
        );

        let oversized_header = (too_big as u32).to_be_bytes();
        assert_eq!(
            decode_header(oversized_header),
            Err(FramingError::FrameTooLarge {
                len: too_big,
                max: MAX_FRAME_LEN,
            })
        );

        let mut cursor = Cursor::new(oversized_header);
        let err = read_frame(&mut cursor).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidData);
    }

    #[test]
    fn sync_roundtrip_and_empty_payload() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"hello").unwrap();
        write_frame(&mut buf, b"").unwrap();

        let mut cursor = Cursor::new(buf);
        assert_eq!(read_frame(&mut cursor).unwrap(), b"hello");
        assert_eq!(read_frame(&mut cursor).unwrap(), b"");
    }

    #[test]
    fn sync_truncated_frame_returns_unexpected_eof() {
        let mut partial = Vec::from(10u32.to_be_bytes());
        partial.extend_from_slice(b"abc");
        let mut cursor = Cursor::new(partial);
        let err = read_frame(&mut cursor).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
    }

    #[cfg(feature = "async")]
    #[tokio::test]
    async fn async_roundtrip_frame() {
        let mut buf = Vec::new();
        write_frame_async(&mut buf, b"hello async").await.unwrap();
        let mut cursor = Cursor::new(buf);
        let read = read_frame_async(&mut cursor).await.unwrap();
        assert_eq!(read, b"hello async");
    }
}
