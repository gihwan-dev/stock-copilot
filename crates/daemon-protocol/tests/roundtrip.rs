#[cfg(test)]
mod tests {
    use daemon_protocol::{
        AppVersion, CommandId, ConnectionId, ConnectionToken, ErrorKind, Message, Payload,
        ProtocolVersion, RefusalReason, RequestId, ResponseResult, StreamEndReason, StreamId,
        VersionRange, WireError, WireEvent, decode, encode,
    };
    use proptest::prelude::{Just, Strategy, any, prop, prop_oneof};
    use proptest::test_runner::Config;
    use proptest::{prop_assert_eq, proptest};
    use serde_json::{Map, Value};

    fn json_value() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            any::<u64>().prop_map(Value::from),
            ".{0,12}".prop_map(Value::String),
        ];
        leaf.prop_recursive(3, 24, 4, |inner| {
            prop_oneof![
                prop::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
                prop::collection::btree_map(".{0,6}", inner, 0..4)
                    .prop_map(|entries| Value::Object(entries.into_iter().collect::<Map<_, _>>())),
            ]
        })
    }

    fn payload() -> impl Strategy<Value = Payload> {
        json_value().prop_map(Payload::new)
    }

    fn version() -> impl Strategy<Value = ProtocolVersion> {
        (1_u32..=u32::MAX).prop_map(|raw| ProtocolVersion::try_new(raw).expect("non-zero"))
    }

    fn range() -> impl Strategy<Value = VersionRange> {
        (version(), version()).prop_map(|(left, right)| {
            VersionRange::try_new(left.min(right), left.max(right)).expect("ordered")
        })
    }

    fn app_version() -> impl Strategy<Value = AppVersion> {
        "[0-9A-Za-z.+-]{1,64}".prop_map(|text| AppVersion::try_new(&text).expect("valid"))
    }

    fn token() -> impl Strategy<Value = ConnectionToken> {
        any::<[u8; 32]>().prop_map(ConnectionToken::from_bytes)
    }

    fn command() -> impl Strategy<Value = CommandId> {
        prop::sample::select(CommandId::ALL.to_vec())
    }

    fn event() -> impl Strategy<Value = WireEvent> {
        prop::sample::select(WireEvent::ALL.to_vec())
    }

    fn refusal() -> impl Strategy<Value = RefusalReason> {
        prop::sample::select(vec![
            RefusalReason::ScreenTooOld,
            RefusalReason::ScreenTooNew,
            RefusalReason::BadToken,
            RefusalReason::Busy,
        ])
    }

    fn error_kind() -> impl Strategy<Value = ErrorKind> {
        prop::sample::select(vec![
            ErrorKind::UserFixable,
            ErrorKind::Retryable,
            ErrorKind::Bug,
            ErrorKind::NoData,
        ])
    }

    fn end_reason() -> impl Strategy<Value = StreamEndReason> {
        prop::sample::select(vec![
            StreamEndReason::Completed,
            StreamEndReason::Cancelled,
            StreamEndReason::Interrupted,
            StreamEndReason::Failed,
        ])
    }

    fn response_result() -> impl Strategy<Value = ResponseResult> {
        prop_oneof![
            payload().prop_map(ResponseResult::Ok),
            error_kind().prop_map(|kind| ResponseResult::Err(WireError::new(kind))),
        ]
    }

    fn message() -> impl Strategy<Value = Message> {
        prop_oneof![
            (range(), app_version(), token()).prop_map(|(versions, app_version, token)| {
                Message::Hello {
                    versions,
                    app_version,
                    token,
                }
            }),
            (version(), app_version(), any::<u64>()).prop_map(|(version, app_version, id)| {
                Message::Welcome {
                    version,
                    app_version,
                    connection: ConnectionId::new(id),
                }
            }),
            refusal().prop_map(|reason| Message::Refused { reason }),
            (any::<u64>(), command(), payload()).prop_map(|(id, command, args)| {
                Message::Request {
                    id: RequestId::new(id),
                    command,
                    args,
                }
            }),
            (any::<u64>(), response_result()).prop_map(|(id, result)| Message::Response {
                id: RequestId::new(id),
                result,
            }),
            (event(), payload()).prop_map(|(event, args)| Message::Event { event, args }),
            (any::<u64>(), payload()).prop_map(|(id, chunk)| Message::StreamChunk {
                stream: StreamId::new(id),
                chunk,
            }),
            (any::<u64>(), end_reason()).prop_map(|(id, reason)| Message::StreamEnd {
                stream: StreamId::new(id),
                reason,
            }),
            Just(Message::Ping),
            Just(Message::Pong),
            Just(Message::Draining),
        ]
    }

    proptest! {
        #![proptest_config(Config::with_cases(testkit::property_cases()))]

        #[test]
        fn every_message_survives_encode_then_decode(original in message()) {
            let body = encode(&original, ProtocolVersion::V1).expect("encode");
            let decoded = decode(&body, ProtocolVersion::V1).expect("decode");
            prop_assert_eq!(&decoded, &original, "round trip");
            let again = encode(&decoded, ProtocolVersion::V1).expect("encode again");
            prop_assert_eq!(again, body, "stable bytes");
        }
    }
}
