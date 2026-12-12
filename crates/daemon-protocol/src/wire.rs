use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::frame::FrameBody;
use crate::message::Message;
use crate::version::{ProtocolVersion, VersionRange};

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
    UnexpectedKind,
}

#[derive(Serialize)]
struct Outgoing<'message> {
    #[serde(rename = "v")]
    version: ProtocolVersion,
    #[serde(flatten)]
    message: &'message Message,
}

pub fn encode(message: &Message, version: ProtocolVersion) -> Result<FrameBody, EncodeError> {
    let outgoing = Outgoing { version, message };
    serde_json::to_vec(&outgoing)
        .map(FrameBody::new)
        .map_err(|_failure| EncodeError::Serialization)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Acceptance {
    Exactly(ProtocolVersion),
    Opening(ProtocolVersion),
    Reply(VersionRange),
}

pub fn decode(body: &FrameBody, expected: ProtocolVersion) -> Result<Message, DecodeError> {
    decode_with(body, Acceptance::Exactly(expected))
}

pub fn decode_opening(
    body: &FrameBody,
    daemon_current: ProtocolVersion,
) -> Result<Message, DecodeError> {
    decode_with(body, Acceptance::Opening(daemon_current))
}

pub fn decode_reply(body: &FrameBody, offered: VersionRange) -> Result<Message, DecodeError> {
    decode_with(body, Acceptance::Reply(offered))
}

fn accepts(
    acceptance: Acceptance,
    envelope: ProtocolVersion,
    message: &Message,
) -> Result<(), DecodeError> {
    let fits = match (acceptance, message) {
        (Acceptance::Opening(_), Message::Hello { .. })
        | (Acceptance::Reply(_), Message::Refused { .. }) => Fit::Yes,
        (Acceptance::Reply(offered), Message::Welcome { version, .. }) => {
            if offered.min() <= envelope && envelope <= offered.max() && *version == envelope {
                Fit::Yes
            } else {
                Fit::No
            }
        }
        (Acceptance::Reply(_), _other) => return Err(DecodeError::UnexpectedKind),
        (Acceptance::Exactly(expected) | Acceptance::Opening(expected), _other) => {
            if envelope == expected {
                Fit::Yes
            } else {
                Fit::No
            }
        }
    };
    match fits {
        Fit::Yes => Ok(()),
        Fit::No => Err(DecodeError::UnsupportedVersion(envelope)),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    Yes,
    No,
}

fn decode_with(body: &FrameBody, acceptance: Acceptance) -> Result<Message, DecodeError> {
    let text = std::str::from_utf8(body.as_bytes()).map_err(|_failure| DecodeError::InvalidUtf8)?;
    let parsed: Value = serde_json::from_str(text).map_err(|_failure| DecodeError::InvalidJson)?;
    let Value::Object(mut fields) = parsed else {
        return Err(DecodeError::NotObject);
    };
    let raw_version = fields
        .remove(VERSION_FIELD)
        .ok_or(DecodeError::MissingVersion)?;
    let envelope = ProtocolVersion::deserialize(raw_version)
        .map_err(|_failure| DecodeError::InvalidVersion)?;
    let field_count = fields.len();
    let message = Message::deserialize(Value::Object(fields))
        .map_err(|_failure| DecodeError::UnknownShape)?;
    match (shape(&message), field_count) {
        (Shape::KindOnly, KIND_ONLY_FIELDS) | (Shape::CheckedBySerde, _) => {}
        (Shape::KindOnly, _) => return Err(DecodeError::UnknownShape),
    }
    accepts(acceptance, envelope, &message)?;
    Ok(message)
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
