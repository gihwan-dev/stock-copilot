#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::future::Future;
    use std::io;
    use std::pin::Pin;
    use std::task::{Context, Poll};

    use daemon_protocol::{
        DEFAULT_MAX_FRAME_BYTES, DecodeError, FrameBody, FrameError, FrameLimit, FrameLimitError,
        Message, MessageError, ProtocolVersion, read_frame, read_message, write_frame,
        write_message,
    };
    use tokio::io::{AsyncRead, ReadBuf};

    fn block_on<F: Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("runtime")
            .block_on(future)
    }

    #[derive(Debug)]
    struct Chunked {
        chunks: VecDeque<Vec<u8>>,
        delivered: usize,
    }

    impl Chunked {
        fn new(chunks: Vec<Vec<u8>>) -> Self {
            Self {
                chunks: chunks.into(),
                delivered: 0,
            }
        }
    }

    impl AsyncRead for Chunked {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let this = self.get_mut();
            let Some(chunk) = this.chunks.pop_front() else {
                return Poll::Ready(Ok(()));
            };
            let take = chunk.len().min(buf.remaining());
            buf.put_slice(&chunk[..take]);
            this.delivered = this.delivered.saturating_add(take);
            if take < chunk.len() {
                this.chunks.push_front(chunk[take..].to_vec());
            }
            Poll::Ready(Ok(()))
        }
    }

    #[derive(Debug)]
    struct Failing;

    impl AsyncRead for Failing {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Ready(Err(io::Error::from(io::ErrorKind::ConnectionReset)))
        }
    }

    fn framed(body: &[u8]) -> Vec<u8> {
        let mut bytes = u32::try_from(body.len())
            .expect("len")
            .to_be_bytes()
            .to_vec();
        bytes.extend_from_slice(body);
        bytes
    }

    const PING: &[u8] = b"{\"v\":1,\"kind\":\"Ping\"}";

    #[test]
    fn length_and_body_arriving_in_pieces_still_make_one_frame() {
        let whole = framed(PING);
        let pieces: Vec<Vec<u8>> = whole.iter().map(|byte| vec![*byte]).collect();
        let mut reader = Chunked::new(pieces);
        let frame = block_on(read_frame(&mut reader, FrameLimit::default_limit()));
        assert_eq!(frame, Ok(FrameBody::new(PING.to_vec())), "byte by byte");

        let mut split = Chunked::new(vec![
            whole[..2].to_vec(),
            whole[2..7].to_vec(),
            whole[7..].to_vec(),
        ]);
        let message = block_on(read_message(
            &mut split,
            FrameLimit::default_limit(),
            ProtocolVersion::V1,
        ));
        assert_eq!(message, Ok(Message::Ping), "split inside prefix and body");
    }

    #[test]
    fn two_frames_back_to_back_are_read_in_order() {
        let mut bytes = framed(PING);
        bytes.extend(framed(b"{\"v\":1,\"kind\":\"Pong\"}"));
        let mut reader = bytes.as_slice();
        let limit = FrameLimit::default_limit();
        assert_eq!(
            block_on(read_message(&mut reader, limit, ProtocolVersion::V1)),
            Ok(Message::Ping),
            "first"
        );
        assert_eq!(
            block_on(read_message(&mut reader, limit, ProtocolVersion::V1)),
            Ok(Message::Pong),
            "second"
        );
        assert_eq!(
            block_on(read_message(&mut reader, limit, ProtocolVersion::V1)),
            Err(MessageError::Frame(FrameError::Closed)),
            "clean close between frames"
        );
    }

    #[test]
    fn oversized_length_is_refused_before_reading_the_body() {
        let over = DEFAULT_MAX_FRAME_BYTES + 1;
        let mut bytes = over.to_be_bytes().to_vec();
        bytes.extend(vec![b' '; 64]);
        let mut reader = Chunked::new(vec![bytes]);
        let result = block_on(read_frame(&mut reader, FrameLimit::default_limit()));
        assert_eq!(result, Err(FrameError::TooLarge), "over 1 MiB");
        assert_eq!(reader.delivered, 4, "only the length prefix was consumed");

        let small = FrameLimit::try_new(4).expect("limit");
        let mut five = framed(b"12345");
        five.extend(b"tail");
        let mut slice = five.as_slice();
        assert_eq!(
            block_on(read_frame(&mut slice, small)),
            Err(FrameError::TooLarge),
            "configured limit"
        );
        assert_eq!(slice, b"12345tail", "body left unread");
    }

    #[test]
    fn exact_limit_is_accepted() {
        let limit = FrameLimit::try_new(5).expect("limit");
        let bytes = framed(b"12345");
        let mut slice = bytes.as_slice();
        assert_eq!(
            block_on(read_frame(&mut slice, limit)),
            Ok(FrameBody::new(b"12345".to_vec())),
            "length equal to limit"
        );
    }

    #[test]
    fn zero_length_is_an_error() {
        let bytes = [0_u8, 0, 0, 0, b'x'];
        let mut slice = bytes.as_slice();
        assert_eq!(
            block_on(read_frame(&mut slice, FrameLimit::default_limit())),
            Err(FrameError::Empty),
            "length 0"
        );
    }

    #[test]
    fn connection_cut_inside_prefix_or_body_is_truncation() {
        let whole = framed(PING);
        let mut in_prefix = &whole[..3];
        assert_eq!(
            block_on(read_frame(&mut in_prefix, FrameLimit::default_limit())),
            Err(FrameError::Truncated),
            "cut in prefix"
        );
        let mut at_body_start = &whole[..4];
        assert_eq!(
            block_on(read_frame(&mut at_body_start, FrameLimit::default_limit())),
            Err(FrameError::Truncated),
            "cut before body"
        );
        let mut in_body = &whole[..whole.len() - 1];
        assert_eq!(
            block_on(read_frame(&mut in_body, FrameLimit::default_limit())),
            Err(FrameError::Truncated),
            "cut in body"
        );
        let mut empty: &[u8] = &[];
        assert_eq!(
            block_on(read_frame(&mut empty, FrameLimit::default_limit())),
            Err(FrameError::Closed),
            "nothing sent"
        );
    }

    #[test]
    fn io_failure_is_reported_with_its_kind() {
        assert_eq!(
            block_on(read_frame(&mut Failing, FrameLimit::default_limit())),
            Err(FrameError::Io(io::ErrorKind::ConnectionReset)),
            "io error kind"
        );
    }

    #[test]
    fn bad_utf8_bad_json_and_unknown_kind_surface_as_decode_errors() {
        let limit = FrameLimit::default_limit();
        let cases: [(&[u8], DecodeError); 3] = [
            (&[0xc3_u8, 0x28_u8], DecodeError::InvalidUtf8),
            (b"{\"v\":1,", DecodeError::InvalidJson),
            (b"{\"v\":1,\"kind\":\"Nope\"}", DecodeError::UnknownShape),
        ];
        for (body, expected) in cases {
            let bytes = framed(body);
            let mut slice = bytes.as_slice();
            assert_eq!(
                block_on(read_message(&mut slice, limit, ProtocolVersion::V1)),
                Err(MessageError::Decode(expected)),
                "decode error {expected:?}"
            );
        }
    }

    #[test]
    fn writer_emits_big_endian_length_and_refuses_empty_or_oversized_bodies() {
        let mut out: Vec<u8> = Vec::new();
        block_on(write_message(
            &mut out,
            &Message::Ping,
            ProtocolVersion::V1,
            FrameLimit::default_limit(),
        ))
        .expect("write");
        assert_eq!(out, framed(PING), "length prefix then body");

        let mut sink: Vec<u8> = Vec::new();
        assert_eq!(
            block_on(write_frame(
                &mut sink,
                &FrameBody::new(Vec::new()),
                FrameLimit::default_limit()
            )),
            Err(FrameError::Empty),
            "empty body"
        );
        let small = FrameLimit::try_new(4).expect("limit");
        assert_eq!(
            block_on(write_frame(
                &mut sink,
                &FrameBody::new(b"12345".to_vec()),
                small
            )),
            Err(FrameError::TooLarge),
            "oversized body"
        );
        assert_eq!(
            block_on(write_message(
                &mut sink,
                &Message::Ping,
                ProtocolVersion::V1,
                small
            )),
            Err(MessageError::Frame(FrameError::TooLarge)),
            "oversized message"
        );
        assert!(sink.is_empty(), "nothing written on refusal");
    }

    #[test]
    fn frame_limit_accepts_one_byte_to_one_mebibyte() {
        assert_eq!(
            FrameLimit::try_new(0),
            Err(FrameLimitError::OutOfRange),
            "zero"
        );
        assert_eq!(
            FrameLimit::try_new(DEFAULT_MAX_FRAME_BYTES + 1),
            Err(FrameLimitError::OutOfRange),
            "over cap"
        );
        assert_eq!(
            FrameLimit::try_new(1).map(FrameLimit::as_u32),
            Ok(1),
            "one byte"
        );
        assert_eq!(
            FrameLimit::default_limit().as_u32(),
            1_048_576,
            "default 1 MiB"
        );
    }
}
