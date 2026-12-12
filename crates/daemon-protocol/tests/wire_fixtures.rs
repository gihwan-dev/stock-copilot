#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use daemon_protocol::{
        AppVersion, CommandId, ConnectionId, ConnectionToken, DecodeError, ErrorKind, FrameBody,
        Message, Payload, ProtocolVersion, RefusalReason, RequestId, ResponseResult,
        StreamEndReason, StreamId, VersionRange, WireError, WireEvent, decode, encode,
    };
    use serde_json::json;

    fn fixture_dir() -> PathBuf {
        let exe = testkit::test_executable().expect("test executable");
        exe.ancestors()
            .map(|dir| dir.join("fixtures").join("daemon-protocol").join("v1"))
            .find(|dir| dir.is_dir())
            .expect("workspace root with fixtures/daemon-protocol/v1")
    }

    fn fixture_token() -> ConnectionToken {
        let mut bytes = [0_u8; 32];
        for (index, slot) in bytes.iter_mut().enumerate() {
            *slot = u8::try_from(index).expect("index fits u8");
        }
        ConnectionToken::from_bytes(bytes)
    }

    fn app(text: &str) -> AppVersion {
        AppVersion::try_new(text).expect("app version")
    }

    fn handshake_examples() -> Vec<(&'static str, Message)> {
        vec![
            (
                "hello",
                Message::Hello {
                    versions: VersionRange::single(ProtocolVersion::V1),
                    app_version: app("0.5.34"),
                    token: fixture_token(),
                },
            ),
            (
                "welcome",
                Message::Welcome {
                    version: ProtocolVersion::V1,
                    app_version: app("0.5.34"),
                    connection: ConnectionId::new(7_u64),
                },
            ),
            (
                "refused",
                Message::Refused {
                    reason: RefusalReason::ScreenTooOld,
                },
            ),
        ]
    }

    fn traffic_examples() -> Vec<(&'static str, Message)> {
        vec![
            (
                "request",
                Message::Request {
                    id: RequestId::new(42_u64),
                    command: CommandId::GetPortfolio,
                    args: Payload::new(json!({"account": "main", "limit": 20})),
                },
            ),
            (
                "response-ok",
                Message::Response {
                    id: RequestId::new(42_u64),
                    result: ResponseResult::Ok(Payload::new(json!({"holdings": []}))),
                },
            ),
            (
                "response-err",
                Message::Response {
                    id: RequestId::new(43_u64),
                    result: ResponseResult::Err(WireError::new(ErrorKind::UserFixable)),
                },
            ),
            (
                "event",
                Message::Event {
                    event: WireEvent::PriceUpdated,
                    args: Payload::new(json!("005930")),
                },
            ),
            (
                "stream-chunk",
                Message::StreamChunk {
                    stream: StreamId::new(9_u64),
                    chunk: Payload::new(json!({"TextDelta": {"text": "안녕"}})),
                },
            ),
            (
                "stream-end",
                Message::StreamEnd {
                    stream: StreamId::new(9_u64),
                    reason: StreamEndReason::Completed,
                },
            ),
            ("ping", Message::Ping),
            ("pong", Message::Pong),
            ("draining", Message::Draining),
        ]
    }

    fn examples() -> Vec<(&'static str, Message)> {
        let mut all = handshake_examples();
        all.extend(traffic_examples());
        all
    }

    fn read_fixture(name: &str) -> Vec<u8> {
        fs::read(fixture_dir().join(format!("{name}.json"))).expect("fixture file")
    }

    fn body(text: &str) -> FrameBody {
        FrameBody::new(text.as_bytes().to_vec())
    }

    #[test]
    fn every_message_kind_encodes_to_its_v1_fixture_byte_for_byte() {
        let mut names: Vec<&str> = examples().iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        let mut files: Vec<String> = fs::read_dir(fixture_dir())
            .expect("fixture dir")
            .map(|entry| {
                entry
                    .expect("dir entry")
                    .file_name()
                    .to_string_lossy()
                    .trim_end_matches(".json")
                    .to_owned()
            })
            .collect();
        files.sort_unstable();
        assert_eq!(
            files, names,
            "fixture files and message examples match one to one"
        );
        for (name, message) in examples() {
            let mut encoded = encode(&message, ProtocolVersion::V1)
                .expect("encode")
                .as_bytes()
                .to_vec();
            encoded.push(b'\n');
            assert_eq!(
                String::from_utf8(encoded).expect("utf-8"),
                String::from_utf8(read_fixture(name)).expect("utf-8 fixture"),
                "wire shape of {name} is fixed"
            );
        }
    }

    #[test]
    fn every_v1_fixture_decodes_to_its_message() {
        for (name, message) in examples() {
            let raw = read_fixture(name);
            let trimmed = raw.strip_suffix(b"\n").expect("fixture ends with newline");
            assert_eq!(
                decode(&FrameBody::new(trimmed.to_vec()), ProtocolVersion::V1),
                Ok(message),
                "decode {name}"
            );
        }
    }

    #[test]
    fn decode_rejects_bad_utf8_bad_json_and_non_objects() {
        assert_eq!(
            decode(
                &FrameBody::new(vec![b'{', 0xff_u8, b'}']),
                ProtocolVersion::V1
            ),
            Err(DecodeError::InvalidUtf8),
            "invalid utf-8"
        );
        assert_eq!(
            decode(&body("{\"v\":1,\"kind\":"), ProtocolVersion::V1),
            Err(DecodeError::InvalidJson),
            "cut json"
        );
        assert_eq!(
            decode(&body("{\"v\":1,\"kind\":\"Ping\"} {}"), ProtocolVersion::V1),
            Err(DecodeError::InvalidJson),
            "trailing json"
        );
        assert_eq!(
            decode(&body("[1,\"Ping\"]"), ProtocolVersion::V1),
            Err(DecodeError::NotObject),
            "array body"
        );
    }

    #[test]
    fn decode_rejects_missing_invalid_and_other_versions() {
        assert_eq!(
            decode(&body("{\"kind\":\"Ping\"}"), ProtocolVersion::V1),
            Err(DecodeError::MissingVersion),
            "no v"
        );
        for text in [
            "{\"v\":0,\"kind\":\"Ping\"}",
            "{\"v\":\"1\",\"kind\":\"Ping\"}",
            "{\"v\":-1,\"kind\":\"Ping\"}",
            "{\"v\":1.5,\"kind\":\"Ping\"}",
        ] {
            assert_eq!(
                decode(&body(text), ProtocolVersion::V1),
                Err(DecodeError::InvalidVersion),
                "invalid v: {text}"
            );
        }
        let two = ProtocolVersion::try_new(2_u32).expect("v2");
        assert_eq!(
            decode(&body("{\"v\":2,\"kind\":\"Ping\"}"), ProtocolVersion::V1),
            Err(DecodeError::UnsupportedVersion(two)),
            "v2 body is not read leniently"
        );
    }

    #[test]
    fn decode_rejects_unknown_kinds_and_fields() {
        let token = fixture_token().to_hex();
        let cases = [
            "{\"v\":1,\"kind\":\"Shutdown\"}".to_owned(),
            "{\"v\":1}".to_owned(),
            "{\"v\":1,\"kind\":\"Ping\",\"extra\":1}".to_owned(),
            "{\"v\":1,\"kind\":\"Draining\",\"deadline\":5}".to_owned(),
            "{\"v\":1,\"kind\":\"Refused\",\"reason\":\"Busy\",\"detail\":\"x\"}".to_owned(),
            "{\"v\":1,\"kind\":\"Refused\",\"reason\":\"Other\"}".to_owned(),
            "{\"v\":1,\"kind\":\"Request\",\"id\":1,\"command\":\"place_order\",\"args\":null}"
                .to_owned(),
            "{\"v\":1,\"kind\":\"Request\",\"id\":1,\"command\":\"get_portfolio\"}".to_owned(),
            "{\"v\":1,\"kind\":\"Event\",\"event\":\"OrderApproved\",\"args\":null}".to_owned(),
            "{\"v\":1,\"kind\":\"Response\",\"id\":1,\"result\":{\"ok\":1,\"err\":{\"kind\":\"bug\"}}}"
                .to_owned(),
            "{\"v\":1,\"kind\":\"Response\",\"id\":1,\"result\":{\"err\":{\"kind\":\"bug\",\"why\":1}}}"
                .to_owned(),
            "{\"v\":1,\"kind\":\"Response\",\"id\":1,\"result\":{\"err\":{\"kind\":\"fatal\"}}}"
                .to_owned(),
            "{\"v\":1,\"kind\":\"StreamEnd\",\"stream\":1,\"reason\":\"Gone\"}".to_owned(),
            format!(
                "{{\"v\":1,\"kind\":\"Hello\",\"versions\":{{\"min\":1,\"max\":1,\"pref\":1}},\"app_version\":\"1\",\"token\":\"{token}\"}}"
            ),
            format!(
                "{{\"v\":1,\"kind\":\"Hello\",\"versions\":{{\"min\":2,\"max\":1}},\"app_version\":\"1\",\"token\":\"{token}\"}}"
            ),
            format!(
                "{{\"v\":1,\"kind\":\"Hello\",\"versions\":{{\"min\":1,\"max\":1}},\"app_version\":\"\",\"token\":\"{token}\"}}"
            ),
            format!(
                "{{\"v\":1,\"kind\":\"Hello\",\"versions\":{{\"min\":1,\"max\":1}},\"app_version\":\"1\",\"token\":\"{}\"}}",
                token.to_uppercase()
            ),
            "{\"v\":1,\"kind\":\"Hello\",\"versions\":{\"min\":1,\"max\":1},\"app_version\":\"1\",\"token\":\"00\"}"
                .to_owned(),
        ];
        for text in cases {
            assert_eq!(
                decode(&body(&text), ProtocolVersion::V1),
                Err(DecodeError::UnknownShape),
                "rejected: {text}"
            );
        }
    }

    #[test]
    fn misdirected_screen_command_answer_is_a_bug_response() {
        assert_eq!(
            Message::misdirected(RequestId::new(5_u64)),
            Message::Response {
                id: RequestId::new(5_u64),
                result: ResponseResult::Err(WireError::new(ErrorKind::Bug)),
            },
            "daemon refuses screen-only commands as bug"
        );
    }
}
