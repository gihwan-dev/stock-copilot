use std::io;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::message::Message;
use crate::version::ProtocolVersion;
use crate::wire::{DecodeError, EncodeError, decode, encode};

pub const LENGTH_PREFIX_BYTES: usize = 4_usize;
pub const DEFAULT_MAX_FRAME_BYTES: u32 = 1_048_576_u32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameLimit(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameLimitError {
    OutOfRange,
}

impl FrameLimit {
    pub const fn try_new(max_body_bytes: u32) -> Result<Self, FrameLimitError> {
        if max_body_bytes == 0_u32 || max_body_bytes > DEFAULT_MAX_FRAME_BYTES {
            return Err(FrameLimitError::OutOfRange);
        }
        Ok(Self(max_body_bytes))
    }

    #[must_use]
    pub const fn default_limit() -> Self {
        Self(DEFAULT_MAX_FRAME_BYTES)
    }

    #[must_use]
    pub const fn as_u32(self) -> u32 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameBody(Vec<u8>);

impl FrameBody {
    #[must_use]
    pub const fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    Closed,
    Truncated,
    Empty,
    TooLarge,
    Io(io::ErrorKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageError {
    Frame(FrameError),
    Decode(DecodeError),
    Encode(EncodeError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fill {
    Complete,
    Nothing,
    Partial,
}

async fn fill<R: AsyncRead + Unpin>(reader: &mut R, buffer: &mut [u8]) -> Result<Fill, FrameError> {
    let mut filled = 0_usize;
    while let Some(rest) = buffer.get_mut(filled..) {
        if rest.is_empty() {
            break;
        }
        let read = reader
            .read(rest)
            .await
            .map_err(|failure| FrameError::Io(failure.kind()))?;
        if read == 0_usize {
            return Ok(if filled == 0_usize {
                Fill::Nothing
            } else {
                Fill::Partial
            });
        }
        filled = filled.saturating_add(read);
    }
    Ok(Fill::Complete)
}

fn checked_length(body_len: usize, limit: FrameLimit) -> Result<u32, FrameError> {
    if body_len == 0_usize {
        return Err(FrameError::Empty);
    }
    let length = u32::try_from(body_len).map_err(|_overflow| FrameError::TooLarge)?;
    if length > limit.as_u32() {
        return Err(FrameError::TooLarge);
    }
    Ok(length)
}

pub async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    limit: FrameLimit,
) -> Result<FrameBody, FrameError> {
    let mut prefix = [0_u8; LENGTH_PREFIX_BYTES];
    match fill(reader, &mut prefix).await? {
        Fill::Complete => {}
        Fill::Nothing => return Err(FrameError::Closed),
        Fill::Partial => return Err(FrameError::Truncated),
    }
    let length = u32::from_be_bytes(prefix);
    let body_len = usize::try_from(length).map_err(|_overflow| FrameError::TooLarge)?;
    checked_length(body_len, limit)?;
    let mut body = vec![0_u8; body_len];
    match fill(reader, &mut body).await? {
        Fill::Complete => Ok(FrameBody(body)),
        Fill::Nothing | Fill::Partial => Err(FrameError::Truncated),
    }
}

pub async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    body: &FrameBody,
    limit: FrameLimit,
) -> Result<(), FrameError> {
    let length = checked_length(body.as_bytes().len(), limit)?;
    let io_failure = |failure: io::Error| FrameError::Io(failure.kind());
    writer
        .write_all(&length.to_be_bytes())
        .await
        .map_err(io_failure)?;
    writer
        .write_all(body.as_bytes())
        .await
        .map_err(io_failure)?;
    writer.flush().await.map_err(io_failure)
}

pub async fn read_message<R: AsyncRead + Unpin>(
    reader: &mut R,
    limit: FrameLimit,
    expected: ProtocolVersion,
) -> Result<Message, MessageError> {
    let body = read_frame(reader, limit)
        .await
        .map_err(MessageError::Frame)?;
    decode(&body, expected).map_err(MessageError::Decode)
}

pub async fn write_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &Message,
    version: ProtocolVersion,
    limit: FrameLimit,
) -> Result<(), MessageError> {
    let body = encode(message, version).map_err(MessageError::Encode)?;
    write_frame(writer, &body, limit)
        .await
        .map_err(MessageError::Frame)
}
