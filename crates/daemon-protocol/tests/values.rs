#[cfg(test)]
mod tests {
    use daemon_protocol::{
        AppVersion, AppVersionError, ConnectionId, DEFAULT_MAX_FRAME_BYTES, ErrorKind, FrameBody,
        FrameLimit, Payload, ProtocolVersion, RequestId, StreamId, TokenFormatError, VersionError,
        WireError,
    };
    use serde_json::{Value, json};

    #[test]
    fn app_version_accepts_1_to_64_safe_characters() {
        let longest = "1".repeat(64);
        assert_eq!(
            AppVersion::try_new(&longest).map(|version| version.as_str().to_owned()),
            Ok(longest.clone()),
            "64 bytes allowed"
        );
        assert_eq!(
            AppVersion::try_new("0.5.34-beta+7").map(|version| version.as_str().to_owned()),
            Ok("0.5.34-beta+7".to_owned()),
            "dots, dash and plus"
        );
        assert_eq!(
            AppVersion::try_new(&format!("{longest}1")),
            Err(AppVersionError::TooLong),
            "65 bytes"
        );
        assert_eq!(
            AppVersion::try_new(""),
            Err(AppVersionError::Empty),
            "empty"
        );
        for bad in ["1 0", "1_0", "1/0", "버전", "1\n"] {
            assert_eq!(
                AppVersion::try_new(bad),
                Err(AppVersionError::InvalidCharacter),
                "bad char in {bad:?}"
            );
        }
    }

    #[test]
    fn ids_and_payload_expose_what_they_hold() {
        assert_eq!(RequestId::new(41).as_u64(), 41, "request id");
        assert_eq!(StreamId::new(42).as_u64(), 42, "stream id");
        assert_eq!(ConnectionId::new(43).as_u64(), 43, "connection id");
        assert_eq!(
            ProtocolVersion::try_new(44).map(ProtocolVersion::as_u32),
            Ok(44),
            "version"
        );
        assert_eq!(
            Payload::new(json!({"a": "b"})).as_value(),
            &json!({"a": "b"}),
            "payload"
        );
        assert_eq!(Payload::none().as_value(), &Value::Null, "empty payload");
        assert_eq!(
            WireError::new(ErrorKind::NoData).kind(),
            ErrorKind::NoData,
            "error kind"
        );
        assert_eq!(
            FrameBody::new(b"ab".to_vec()).as_bytes(),
            b"ab",
            "frame body"
        );
    }

    #[test]
    fn frame_limit_accepts_exactly_one_mebibyte() {
        assert_eq!(
            FrameLimit::try_new(DEFAULT_MAX_FRAME_BYTES).map(FrameLimit::as_u32),
            Ok(DEFAULT_MAX_FRAME_BYTES),
            "cap itself is allowed"
        );
    }

    #[test]
    fn error_texts_name_the_violated_rule() {
        let texts = [
            (
                VersionError::Zero.to_string(),
                "protocol version starts at 1",
            ),
            (
                VersionError::InvertedRange.to_string(),
                "protocol version range min exceeds max",
            ),
            (
                TokenFormatError::WrongLength.to_string(),
                "connection token must be 64 hex characters",
            ),
            (
                TokenFormatError::NotLowercaseHex.to_string(),
                "connection token must be lowercase hex",
            ),
            (AppVersionError::Empty.to_string(), "app version is empty"),
            (
                AppVersionError::TooLong.to_string(),
                "app version is longer than 64 bytes",
            ),
            (
                AppVersionError::InvalidCharacter.to_string(),
                "app version has a character outside [0-9A-Za-z.+-]",
            ),
        ];
        for (actual, expected) in texts {
            assert_eq!(actual, expected, "display text");
        }
    }
}
