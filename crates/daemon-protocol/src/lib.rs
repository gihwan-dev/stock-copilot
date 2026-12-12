mod command;
mod event;
mod frame;
mod handshake;
mod message;
mod token;
mod version;
mod wire;

pub use command::{CommandId, CommandScope};
pub use event::WireEvent;
pub use frame::{
    DEFAULT_MAX_FRAME_BYTES, FrameBody, FrameError, FrameLimit, FrameLimitError,
    LENGTH_PREFIX_BYTES, MessageError, read_frame, read_message, write_frame, write_message,
};
pub use handshake::{HandshakeGate, HandshakeVerdict, ScreenSlot};
pub use message::{
    AppVersion, AppVersionError, ConnectionId, ErrorKind, Message, Payload, RefusalReason,
    RequestId, ResponseResult, StreamEndReason, StreamId, WireError,
};
pub use token::{ConnectionToken, TOKEN_BYTES, TokenCheck, TokenFormatError};
pub use version::{Negotiation, ProtocolVersion, VersionError, VersionRange, negotiate};
pub use wire::{DecodeError, EncodeError, decode, decode_opening, decode_reply, encode};
