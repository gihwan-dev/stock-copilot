use crate::message::{AppVersion, ConnectionId, Message, RefusalReason};
use crate::token::{ConnectionToken, TokenCheck};
use crate::version::{Negotiation, ProtocolVersion, negotiate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenSlot {
    Free,
    Occupied,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeVerdict {
    Accepted(ProtocolVersion),
    Refused(RefusalReason),
}

impl HandshakeVerdict {
    #[must_use]
    pub const fn reply_version(self, daemon_current: ProtocolVersion) -> ProtocolVersion {
        match self {
            Self::Accepted(version) => version,
            Self::Refused(_) => daemon_current,
        }
    }

    #[must_use]
    pub fn reply(self, daemon_app_version: AppVersion, connection: ConnectionId) -> Message {
        match self {
            Self::Accepted(version) => Message::Welcome {
                version,
                app_version: daemon_app_version,
                connection,
            },
            Self::Refused(reason) => Message::Refused { reason },
        }
    }
}

#[derive(Debug, Clone)]
pub struct HandshakeGate {
    expected: ConnectionToken,
    current: ProtocolVersion,
}

impl HandshakeGate {
    #[must_use]
    pub const fn new(expected: ConnectionToken, current: ProtocolVersion) -> Self {
        Self { expected, current }
    }

    #[must_use]
    pub fn judge_first(&self, first: &Message, slot: ScreenSlot) -> HandshakeVerdict {
        let Message::Hello {
            versions, token, ..
        } = first
        else {
            return HandshakeVerdict::Refused(RefusalReason::BadToken);
        };
        match self.expected.check(token) {
            TokenCheck::Matched => {}
            TokenCheck::Rejected => return HandshakeVerdict::Refused(RefusalReason::BadToken),
        }
        match slot {
            ScreenSlot::Free => {}
            ScreenSlot::Occupied => return HandshakeVerdict::Refused(RefusalReason::Busy),
        }
        match negotiate(*versions, self.current) {
            Negotiation::Agreed(version) => HandshakeVerdict::Accepted(version),
            Negotiation::Refused(reason) => HandshakeVerdict::Refused(reason),
        }
    }
}
