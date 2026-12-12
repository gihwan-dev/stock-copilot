#[cfg(test)]
mod tests {
    use daemon_protocol::{
        AppVersion, CommandId, ConnectionId, ConnectionToken, HandshakeGate, HandshakeVerdict,
        Message, Negotiation, Payload, ProtocolVersion, RefusalReason, RequestId, ScreenSlot,
        TokenCheck, VersionError, VersionRange, negotiate,
    };

    fn version(raw: u32) -> ProtocolVersion {
        ProtocolVersion::try_new(raw).expect("version")
    }

    fn range(min: u32, max: u32) -> VersionRange {
        VersionRange::try_new(version(min), version(max)).expect("range")
    }

    fn token(fill: u8) -> ConnectionToken {
        ConnectionToken::from_bytes([fill; 32])
    }

    fn hello(versions: VersionRange, presented: ConnectionToken) -> Message {
        Message::Hello {
            versions,
            app_version: AppVersion::try_new("0.5.34").expect("app"),
            token: presented,
        }
    }

    #[test]
    fn negotiation_table_picks_highest_overlap_or_names_the_refusal() {
        use Negotiation::{Agreed, Refused};
        use RefusalReason::{ScreenTooNew, ScreenTooOld};
        let table = [
            ((1, 1), 1, Agreed(version(1))),
            ((1, 2), 1, Agreed(version(1))),
            ((2, 2), 1, Refused(ScreenTooNew)),
            ((2, 5), 1, Refused(ScreenTooNew)),
            ((1, 1), 2, Agreed(version(1))),
            ((1, 2), 2, Agreed(version(2))),
            ((2, 2), 2, Agreed(version(2))),
            ((1, 3), 2, Agreed(version(2))),
            ((3, 3), 2, Refused(ScreenTooNew)),
            ((1, 1), 3, Refused(ScreenTooOld)),
            ((1, 2), 3, Agreed(version(2))),
            ((2, 2), 3, Agreed(version(2))),
            ((2, 3), 3, Agreed(version(3))),
            ((3, 3), 3, Agreed(version(3))),
            ((1, 4), 3, Agreed(version(3))),
            ((3, 9), 3, Agreed(version(3))),
            ((4, 4), 3, Refused(ScreenTooNew)),
            ((1, 1), 5, Refused(ScreenTooOld)),
            ((1, 3), 5, Refused(ScreenTooOld)),
            ((4, 4), 5, Agreed(version(4))),
            ((6, 7), 5, Refused(ScreenTooNew)),
        ];
        for ((min, max), current, expected) in table {
            assert_eq!(
                negotiate(range(min, max), version(current)),
                expected,
                "screen [{min},{max}] daemon {current}"
            );
        }
    }

    #[test]
    fn version_and_range_constructors_reject_zero_and_inverted_ranges() {
        assert_eq!(ProtocolVersion::try_new(0), Err(VersionError::Zero), "zero");
        assert_eq!(
            VersionRange::try_new(version(2), version(1)),
            Err(VersionError::InvertedRange),
            "inverted"
        );
        assert_eq!(ProtocolVersion::CURRENT, version(1), "current is 1");
        assert_eq!(
            version(1).oldest_accepted(),
            version(1),
            "v1 accepts only v1"
        );
        assert_eq!(version(4).oldest_accepted(), version(3), "current-1");
    }

    #[test]
    fn request_before_hello_is_refused() {
        let gate = HandshakeGate::new(token(7), ProtocolVersion::CURRENT);
        for first in [
            Message::Request {
                id: RequestId::new(1),
                command: CommandId::RequestOrderApproval,
                args: Payload::none(),
            },
            Message::Ping,
            Message::Welcome {
                version: version(1),
                app_version: AppVersion::try_new("1").expect("app"),
                connection: ConnectionId::new(1),
            },
        ] {
            assert_eq!(
                gate.judge_first(&first, ScreenSlot::Free),
                HandshakeVerdict::Refused(RefusalReason::BadToken),
                "first frame must be Hello: {first:?}"
            );
        }
    }

    #[test]
    fn wrong_token_is_refused_before_busy_or_version_is_revealed() {
        let gate = HandshakeGate::new(token(7), ProtocolVersion::CURRENT);
        let mut one_bit = [7_u8; 32];
        one_bit[31] ^= 1;
        for presented in [token(8), ConnectionToken::from_bytes(one_bit)] {
            for slot in [ScreenSlot::Free, ScreenSlot::Occupied] {
                assert_eq!(
                    gate.judge_first(&hello(range(5, 6), presented.clone()), slot),
                    HandshakeVerdict::Refused(RefusalReason::BadToken),
                    "bad token wins over busy and version"
                );
            }
        }
    }

    #[test]
    fn right_token_then_busy_then_version_decide_the_verdict() {
        let gate = HandshakeGate::new(token(7), ProtocolVersion::CURRENT);
        assert_eq!(
            gate.judge_first(&hello(range(1, 1), token(7)), ScreenSlot::Occupied),
            HandshakeVerdict::Refused(RefusalReason::Busy),
            "second screen"
        );
        assert_eq!(
            gate.judge_first(&hello(range(2, 3), token(7)), ScreenSlot::Free),
            HandshakeVerdict::Refused(RefusalReason::ScreenTooNew),
            "screen too new"
        );
        let accepted = gate.judge_first(&hello(range(1, 2), token(7)), ScreenSlot::Free);
        assert_eq!(
            accepted,
            HandshakeVerdict::Accepted(version(1)),
            "agreed v1"
        );
        let daemon = AppVersion::try_new("0.6.0").expect("app");
        assert_eq!(
            accepted.reply(daemon.clone(), ConnectionId::new(3)),
            Message::Welcome {
                version: version(1),
                app_version: daemon.clone(),
                connection: ConnectionId::new(3),
            },
            "welcome reply"
        );
        assert_eq!(
            HandshakeVerdict::Refused(RefusalReason::Busy).reply(daemon, ConnectionId::new(4)),
            Message::Refused {
                reason: RefusalReason::Busy
            },
            "refused reply"
        );
        let old_gate = HandshakeGate::new(token(7), version(3));
        assert_eq!(
            old_gate.judge_first(&hello(range(1, 1), token(7)), ScreenSlot::Free),
            HandshakeVerdict::Refused(RefusalReason::ScreenTooOld),
            "screen too old"
        );
    }

    #[test]
    fn token_check_matches_only_identical_tokens() {
        assert_eq!(token(1).check(&token(1)), TokenCheck::Matched, "same");
        assert_eq!(token(1).check(&token(2)), TokenCheck::Rejected, "different");
        assert_eq!(token(1), token(1), "eq is the constant time comparison");
        assert_ne!(token(1), token(2), "ne");
    }
}
