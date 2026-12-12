#[cfg(test)]
mod tests {
    use std::future::Future;

    use daemon_protocol::{
        AppVersion, CommandId, ConnectionId, ConnectionToken, DecodeError, FrameBody, FrameLimit,
        HandshakeGate, HandshakeVerdict, Message, Payload, ProtocolVersion, RefusalReason,
        RequestId, ScreenSlot, VersionRange, decode, decode_opening, decode_reply, encode,
        read_frame, write_frame,
    };

    fn block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    fn version(raw: u32) -> ProtocolVersion {
        ProtocolVersion::try_new(raw).expect("version")
    }

    fn range(min: u32, max: u32) -> VersionRange {
        VersionRange::try_new(version(min), version(max)).expect("range")
    }

    fn token() -> ConnectionToken {
        ConnectionToken::from_bytes([9; 32])
    }

    fn app(text: &str) -> AppVersion {
        AppVersion::try_new(text).expect("app")
    }

    fn over_the_wire(message: &Message, envelope: ProtocolVersion) -> FrameBody {
        let body = encode(message, envelope).expect("encode");
        let mut wire: Vec<u8> = Vec::new();
        block_on(write_frame(&mut wire, &body, FrameLimit::default_limit())).expect("write");
        let mut incoming = wire.as_slice();
        block_on(read_frame(&mut incoming, FrameLimit::default_limit())).expect("read")
    }

    fn handshake(screen: VersionRange, daemon_current: ProtocolVersion) -> Message {
        let hello = Message::Hello {
            versions: screen,
            app_version: app("0.6.0"),
            token: token(),
        };
        let at_daemon = over_the_wire(&hello, screen.max());
        let opening = decode_opening(&at_daemon, daemon_current).expect("daemon reads any Hello");
        let verdict =
            HandshakeGate::new(token(), daemon_current).judge_first(&opening, ScreenSlot::Free);
        let reply = verdict.reply(app("0.5.34"), ConnectionId::new(1));
        let at_screen = over_the_wire(&reply, verdict.reply_version(daemon_current));
        decode_reply(&at_screen, screen).expect("screen reads the reply")
    }

    #[test]
    fn v2_screen_on_v1_daemon_is_told_screen_too_new_on_the_wire() {
        assert_eq!(
            handshake(range(2, 2), version(1)),
            Message::Refused {
                reason: RefusalReason::ScreenTooNew
            },
            "v2 Hello reaches the v1 gate and the v1 Refused reaches the v2 screen"
        );
        assert_eq!(
            handshake(range(2, 3), version(1)),
            Message::Refused {
                reason: RefusalReason::ScreenTooNew
            },
            "range [2,3] too"
        );
    }

    #[test]
    fn v1_screen_on_v2_daemon_agrees_v1_and_then_talks_v1() {
        assert_eq!(
            handshake(range(1, 1), version(2)),
            Message::Welcome {
                version: version(1),
                app_version: app("0.5.34"),
                connection: ConnectionId::new(1),
            },
            "daemon [1,2] agrees v1"
        );
        let request = Message::Request {
            id: RequestId::new(5),
            command: CommandId::GetPortfolio,
            args: Payload::none(),
        };
        let body = over_the_wire(&request, version(1));
        assert_eq!(decode(&body, version(1)), Ok(request), "agreed v1 frames");
        assert_eq!(
            decode(&body, version(2)),
            Err(DecodeError::UnsupportedVersion(version(1))),
            "after agreement the envelope must be the agreed version"
        );
    }

    #[test]
    fn v1_screen_on_v3_daemon_is_told_screen_too_old() {
        assert_eq!(
            handshake(range(1, 1), version(3)),
            Message::Refused {
                reason: RefusalReason::ScreenTooOld
            },
            "daemon [2,3]"
        );
    }

    #[test]
    fn opening_is_lenient_only_for_hello() {
        let hello = Message::Hello {
            versions: range(2, 2),
            app_version: app("1"),
            token: token(),
        };
        let v2_hello = encode(&hello, version(2)).expect("encode");
        assert_eq!(
            decode(&v2_hello, version(1)),
            Err(DecodeError::UnsupportedVersion(version(2))),
            "strict decode keeps rejecting other envelopes"
        );
        assert_eq!(
            decode_opening(&v2_hello, version(1)),
            Ok(hello),
            "opening accepts Hello of any version"
        );
        let ping_v2 = encode(&Message::Ping, version(2)).expect("encode");
        assert_eq!(
            decode_opening(&ping_v2, version(1)),
            Err(DecodeError::UnsupportedVersion(version(2))),
            "non-Hello opening must use the daemon version"
        );
        let ping_v1 = encode(&Message::Ping, version(1)).expect("encode");
        assert_eq!(
            decode_opening(&ping_v1, version(1)),
            Ok(Message::Ping),
            "non-Hello opening reaches the gate, which refuses it"
        );
    }

    #[test]
    fn reply_accepts_refused_of_any_version_and_welcome_only_inside_the_offer() {
        let refused = Message::Refused {
            reason: RefusalReason::Busy,
        };
        assert_eq!(
            decode_reply(&encode(&refused, version(7)).expect("e"), range(1, 2)),
            Ok(refused),
            "Refused envelope is free"
        );
        let welcome = |agreed: u32| Message::Welcome {
            version: version(agreed),
            app_version: app("1"),
            connection: ConnectionId::new(2),
        };
        for (agreed, envelope, offer, expected) in [
            (2, 2, range(1, 2), Ok(welcome(2))),
            (1, 1, range(1, 2), Ok(welcome(1))),
            (
                3,
                3,
                range(1, 2),
                Err(DecodeError::UnsupportedVersion(version(3))),
            ),
            (
                1,
                1,
                range(2, 3),
                Err(DecodeError::UnsupportedVersion(version(1))),
            ),
            (
                2,
                1,
                range(1, 2),
                Err(DecodeError::UnsupportedVersion(version(1))),
            ),
            (
                1,
                2,
                range(1, 2),
                Err(DecodeError::UnsupportedVersion(version(2))),
            ),
        ] {
            let body = encode(&welcome(agreed), version(envelope)).expect("encode");
            assert_eq!(
                decode_reply(&body, offer),
                expected,
                "welcome {agreed} in envelope {envelope}"
            );
        }
        let ping = encode(&Message::Ping, version(1)).expect("encode");
        assert_eq!(
            decode_reply(&ping, range(1, 1)),
            Err(DecodeError::UnexpectedKind),
            "only Welcome or Refused answer a Hello"
        );
    }

    #[test]
    fn reply_version_is_the_agreed_one_or_the_daemon_current() {
        assert_eq!(
            HandshakeVerdict::Accepted(version(1)).reply_version(version(2)),
            version(1),
            "welcome uses the agreed version"
        );
        assert_eq!(
            HandshakeVerdict::Refused(RefusalReason::BadToken).reply_version(version(2)),
            version(2),
            "refusal uses the daemon version"
        );
    }
}
