use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::frame::FrameBody;
use crate::message::Message;
use crate::version::ProtocolVersion;

const VERSION_FIELD: &str = "v";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodeError {
    Serialization,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodeError {
    InvalidUtf8,
    InvalidJson,
    NotObject,
    MissingVersion,
    InvalidVersion,
    UnsupportedVersion(ProtocolVersion),
    UnknownShape,
}

#[derive(Serialize)]
struct Outgoing<'message> {
    #[serde(rename = "v")]
    version: ProtocolVersion,
    #[serde(flatten)]
    message: &'message Message,
}

pub fn encode(message: &Message) -> Result<FrameBody, EncodeError> {
    let outgoing = Outgoing {
        version: ProtocolVersion::CURRENT,
        message,
    };
    serde_json::to_vec(&outgoing)
        .map(FrameBody::new)
        .map_err(|_failure| EncodeError::Serialization)
}

pub fn decode(body: &FrameBody) -> Result<Message, DecodeError> {
    let text = std::str::from_utf8(body.as_bytes()).map_err(|_failure| DecodeError::InvalidUtf8)?;
    let parsed: Value = serde_json::from_str(text).map_err(|_failure| DecodeError::InvalidJson)?;
    let Value::Object(mut fields) = parsed else {
        return Err(DecodeError::NotObject);
    };
    let raw_version = fields
        .remove(VERSION_FIELD)
        .ok_or(DecodeError::MissingVersion)?;
    let version = ProtocolVersion::deserialize(raw_version)
        .map_err(|_failure| DecodeError::InvalidVersion)?;
    if version != ProtocolVersion::CURRENT {
        return Err(DecodeError::UnsupportedVersion(version));
    }
    let field_count = fields.len();
    let message = Message::deserialize(Value::Object(fields))
        .map_err(|_failure| DecodeError::UnknownShape)?;
    match (shape(&message), field_count) {
        (Shape::KindOnly, KIND_ONLY_FIELDS) | (Shape::CheckedBySerde, _) => Ok(message),
        (Shape::KindOnly, _) => Err(DecodeError::UnknownShape),
    }
}

const KIND_ONLY_FIELDS: usize = 1_usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    KindOnly,
    CheckedBySerde,
}

const fn shape(message: &Message) -> Shape {
    match message {
        Message::Ping | Message::Pong | Message::Draining => Shape::KindOnly,
        Message::Hello { .. }
        | Message::Welcome { .. }
        | Message::Refused { .. }
        | Message::Request { .. }
        | Message::Response { .. }
        | Message::Event { .. }
        | Message::StreamChunk { .. }
        | Message::StreamEnd { .. } => Shape::CheckedBySerde,
    }
}
