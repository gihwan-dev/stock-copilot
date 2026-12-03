use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

const WAIT_SLICE: Duration = Duration::from_millis(5);
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const BASE64_TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

#[derive(Debug, Clone)]
pub enum WsUpgradeReply {
    Accept,
    Reject {
        status: u16,
        reason: &'static str,
        body: String,
    },
}

#[derive(Debug, Clone)]
pub enum FakeWsStep {
    ExpectText,
    SendText(String),
    SendPing(Vec<u8>),
    ExpectPong(Vec<u8>),
    SendClose(Option<u16>),
    AbruptClose,
    WaitClientClose,
    ServeUntilClientClose {
        ack_json: Option<String>,
        push_frames: Vec<String>,
        expected_pings: usize,
    },
}

#[derive(Debug, Clone)]
pub struct FakeWsSessionPlan {
    pub upgrade: WsUpgradeReply,
    pub steps: Vec<FakeWsStep>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PriorState {
    Closed,
    Open,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WsRecordedConnection {
    pub path: String,
    pub authorization: Option<String>,
    pub prior_closed_at_accept: bool,
    pub received_texts: Vec<String>,
    pub received_pongs: Vec<Vec<u8>>,
    pub client_closed: bool,
}

#[derive(Debug)]
pub struct FakeWsServer {
    port: u16,
    active: Arc<AtomicUsize>,
    max_concurrent: Arc<AtomicUsize>,
    accepted: Arc<AtomicUsize>,
    task: JoinHandle<io::Result<Vec<WsRecordedConnection>>>,
}

fn push_base64_char(output: &mut String, index: usize) {
    if let Some(byte) = BASE64_TABLE.get(index) {
        output.push(char::from(*byte));
    }
}

fn base64_encode(input: &[u8]) -> String {
    let (chunks, remainder) = input.as_chunks::<3>();
    let mut output = String::with_capacity(input.len().saturating_mul(2));
    for chunk in chunks {
        let [first, second, third] = *chunk;
        let packed =
            (usize::from(first) << 16_u32) | (usize::from(second) << 8_u32) | usize::from(third);
        push_base64_char(&mut output, (packed >> 18_u32) & 0x3F);
        push_base64_char(&mut output, (packed >> 12_u32) & 0x3F);
        push_base64_char(&mut output, (packed >> 6_u32) & 0x3F);
        push_base64_char(&mut output, packed & 0x3F);
    }
    match remainder {
        [only] => {
            let packed = usize::from(*only) << 16_u32;
            push_base64_char(&mut output, (packed >> 18_u32) & 0x3F);
            push_base64_char(&mut output, (packed >> 12_u32) & 0x3F);
            output.push('=');
            output.push('=');
        }
        [first, second] => {
            let packed = (usize::from(*first) << 16_u32) | (usize::from(*second) << 8_u32);
            push_base64_char(&mut output, (packed >> 18_u32) & 0x3F);
            push_base64_char(&mut output, (packed >> 12_u32) & 0x3F);
            push_base64_char(&mut output, (packed >> 6_u32) & 0x3F);
            output.push('=');
        }
        _ => {}
    }
    output
}

fn word_at(words: &[u32; 80], index: usize) -> u32 {
    words.get(index).copied().unwrap_or(0)
}

fn sha1_compress(state: &mut [u32; 5], block: &[u8; 64]) {
    let mut words = [0_u32; 80];
    let (word_chunks, _rest) = block.as_chunks::<4>();
    for (slot, chunk) in words.iter_mut().take(16).zip(word_chunks.iter()) {
        *slot = u32::from_be_bytes(*chunk);
    }
    for index in 16_usize..80_usize {
        let mixed = word_at(&words, index.saturating_sub(3))
            ^ word_at(&words, index.saturating_sub(8))
            ^ word_at(&words, index.saturating_sub(14))
            ^ word_at(&words, index.saturating_sub(16));
        if let Some(slot) = words.get_mut(index) {
            *slot = mixed.rotate_left(1);
        }
    }
    let [mut reg_a, mut reg_b, mut reg_c, mut reg_d, mut reg_e] = *state;
    for (step, word) in words.iter().enumerate() {
        let (func, constant) = match step {
            0..=19 => ((reg_b & reg_c) | ((!reg_b) & reg_d), 0x5A82_7999_u32),
            20..=39 => (reg_b ^ reg_c ^ reg_d, 0x6ED9_EBA1_u32),
            40..=59 => (
                (reg_b & reg_c) | (reg_b & reg_d) | (reg_c & reg_d),
                0x8F1B_BCDC_u32,
            ),
            _ => (reg_b ^ reg_c ^ reg_d, 0xCA62_C1D6_u32),
        };
        let next_a = reg_a
            .rotate_left(5)
            .wrapping_add(func)
            .wrapping_add(reg_e)
            .wrapping_add(constant)
            .wrapping_add(*word);
        reg_e = reg_d;
        reg_d = reg_c;
        reg_c = reg_b.rotate_left(30);
        reg_b = reg_a;
        reg_a = next_a;
    }
    *state = [
        state[0].wrapping_add(reg_a),
        state[1].wrapping_add(reg_b),
        state[2].wrapping_add(reg_c),
        state[3].wrapping_add(reg_d),
        state[4].wrapping_add(reg_e),
    ];
}

fn sha1_digest(data: &[u8]) -> [u8; 20] {
    let mut state: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let (blocks, remainder) = data.as_chunks::<64>();
    for block in blocks {
        sha1_compress(&mut state, block);
    }
    let mut tail = [0_u8; 128];
    for (slot, byte) in tail.iter_mut().zip(remainder.iter()) {
        *slot = *byte;
    }
    if let Some(marker) = tail.get_mut(remainder.len()) {
        *marker = 0x80;
    }
    let total_len = if remainder.len() < 56 {
        64_usize
    } else {
        128_usize
    };
    let mut bit_len = 0_u64;
    for _byte in data {
        bit_len = bit_len.wrapping_add(8);
    }
    let len_bytes = bit_len.to_be_bytes();
    let len_offset = total_len.saturating_sub(8);
    for (offset, byte) in len_bytes.iter().enumerate() {
        if let Some(slot) = tail.get_mut(len_offset.saturating_add(offset)) {
            *slot = *byte;
        }
    }
    let (tail_blocks, _tail_rest) = tail.get(..total_len).unwrap_or(&[]).as_chunks::<64>();
    for block in tail_blocks {
        sha1_compress(&mut state, block);
    }
    let mut output = [0_u8; 20];
    let (out_chunks, _out_rest) = output.as_chunks_mut::<4>();
    for (slot, word) in out_chunks.iter_mut().zip(state.iter()) {
        *slot = word.to_be_bytes();
    }
    output
}

fn accept_key(ws_key: &str) -> String {
    let mut material = Vec::with_capacity(ws_key.len().saturating_add(WS_GUID.len()));
    material.extend_from_slice(ws_key.as_bytes());
    material.extend_from_slice(WS_GUID.as_bytes());
    base64_encode(&sha1_digest(&material))
}

struct ParsedUpgrade {
    path: String,
    authorization: Option<String>,
    ws_key: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WirePhase {
    Handshake,
    Frames,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PeerEnd {
    Pending,
    Reached,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pull {
    Progressed,
    Idle,
}

type ProbeReply = Sender<PriorState>;

#[derive(Debug)]
struct Wire {
    stream: TcpStream,
    inbox: Vec<u8>,
    phase: WirePhase,
    peer_end: PeerEnd,
    closure: PriorState,
    probes: Receiver<ProbeReply>,
}

impl Wire {
    const fn new(stream: TcpStream, probes: Receiver<ProbeReply>) -> Self {
        Self {
            stream,
            inbox: Vec::new(),
            phase: WirePhase::Handshake,
            peer_end: PeerEnd::Pending,
            closure: PriorState::Open,
            probes,
        }
    }

    fn consume(&mut self, count: usize) -> io::Result<Vec<u8>> {
        let taken = self
            .inbox
            .get(..count)
            .ok_or(io::ErrorKind::InvalidData)?
            .to_vec();
        let rest = self
            .inbox
            .get(count..)
            .ok_or(io::ErrorKind::InvalidData)?
            .to_vec();
        self.inbox = rest;
        Ok(taken)
    }
}

fn pull_once(wire: &mut Wire) -> io::Result<Pull> {
    let mut chunk = [0_u8; 4096];
    match wire.stream.read(&mut chunk) {
        Ok(0) => {
            wire.peer_end = PeerEnd::Reached;
            Ok(Pull::Idle)
        }
        Ok(count) => {
            wire.inbox
                .extend_from_slice(chunk.get(..count).ok_or(io::ErrorKind::InvalidData)?);
            Ok(Pull::Progressed)
        }
        Err(error)
            if error.kind() == io::ErrorKind::WouldBlock
                || error.kind() == io::ErrorKind::TimedOut
                || error.kind() == io::ErrorKind::Interrupted =>
        {
            Ok(Pull::Idle)
        }
        Err(error) if error.kind() == io::ErrorKind::ConnectionReset => {
            wire.peer_end = PeerEnd::Reached;
            Ok(Pull::Idle)
        }
        Err(error) => Err(error),
    }
}

fn pull_available(wire: &mut Wire) -> io::Result<()> {
    while wire.peer_end == PeerEnd::Pending {
        if pull_once(wire)? == Pull::Idle {
            break;
        }
    }
    Ok(())
}

fn inbox_holds_close(inbox: &[u8]) -> PriorState {
    let mut rest = inbox;
    loop {
        match decode_client_frame(rest) {
            Ok(Some((ClientFrame::Close, _consumed))) => return PriorState::Closed,
            Ok(Some((_frame, consumed))) => match rest.get(consumed..) {
                Some(next) => rest = next,
                None => return PriorState::Open,
            },
            Ok(None) | Err(_) => return PriorState::Open,
        }
    }
}

fn judge_prior(wire: &mut Wire) -> io::Result<PriorState> {
    if wire.closure == PriorState::Closed {
        return Ok(PriorState::Closed);
    }
    wire.stream.set_nonblocking(true)?;
    let pulled = pull_available(wire);
    wire.stream.set_nonblocking(false)?;
    pulled?;
    if wire.peer_end == PeerEnd::Reached {
        return Ok(PriorState::Closed);
    }
    match wire.phase {
        WirePhase::Handshake => Ok(PriorState::Open),
        WirePhase::Frames => Ok(inbox_holds_close(&wire.inbox)),
    }
}

fn answer_probes(wire: &mut Wire) -> io::Result<()> {
    while let Ok(reply) = wire.probes.try_recv() {
        let verdict = judge_prior(wire)?;
        let _delivered = reply.send(verdict);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IdleBudget(usize);

impl IdleBudget {
    const fn full() -> Self {
        Self(2000)
    }

    fn spend(&mut self) -> io::Result<()> {
        match self.0.checked_sub(1) {
            Some(left) => {
                self.0 = left;
                Ok(())
            }
            None => Err(io::Error::from(io::ErrorKind::TimedOut)),
        }
    }
}

fn await_input(wire: &mut Wire, budget: &mut IdleBudget) -> io::Result<()> {
    answer_probes(wire)?;
    match pull_once(wire)? {
        Pull::Progressed => Ok(()),
        Pull::Idle => budget.spend(),
    }
}

fn head_end(inbox: &[u8]) -> Option<usize> {
    let marker: &[u8] = b"\r\n\r\n";
    (0..inbox.len())
        .find(|start| inbox.get(*start..start.saturating_add(marker.len())) == Some(marker))
        .map(|start| start.saturating_add(marker.len()))
}

fn parse_upgrade_head(raw: &[u8]) -> ParsedUpgrade {
    let text = String::from_utf8_lossy(raw);
    let mut lines = text.lines();
    let start_line = lines.next().unwrap_or("");
    let path = start_line
        .split_whitespace()
        .nth(1)
        .unwrap_or("")
        .to_owned();
    let mut authorization = None;
    let mut ws_key = None;
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("authorization") {
                authorization = Some(value.trim().to_owned());
            } else if key.eq_ignore_ascii_case("sec-websocket-key") {
                ws_key = Some(value.trim().to_owned());
            }
        }
    }
    ParsedUpgrade {
        path,
        authorization,
        ws_key,
    }
}

fn read_upgrade_head(wire: &mut Wire) -> io::Result<ParsedUpgrade> {
    let mut budget = IdleBudget::full();
    loop {
        if let Some(end) = head_end(&wire.inbox) {
            let head = wire.consume(end)?;
            wire.phase = WirePhase::Frames;
            return Ok(parse_upgrade_head(&head));
        }
        if wire.peer_end == PeerEnd::Reached {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
        }
        await_input(wire, &mut budget)?;
    }
}

fn encode_server_frame(opcode: u8, payload: &[u8]) -> io::Result<Vec<u8>> {
    let mut frame = Vec::with_capacity(payload.len().saturating_add(10));
    frame.push(0x80_u8 | (opcode & 0x0F_u8));
    if let Ok(short_len) = u8::try_from(payload.len())
        && short_len <= 125_u8
    {
        frame.push(short_len);
    } else if let Ok(medium_len) = u16::try_from(payload.len()) {
        frame.push(126_u8);
        frame.extend_from_slice(&medium_len.to_be_bytes());
    } else {
        let wide_len = u64::try_from(payload.len()).map_err(|_error| io::ErrorKind::InvalidData)?;
        frame.push(127_u8);
        frame.extend_from_slice(&wide_len.to_be_bytes());
    }
    frame.extend_from_slice(payload);
    Ok(frame)
}

fn write_raw(wire: &mut Wire, bytes: &[u8]) -> io::Result<()> {
    wire.stream.write_all(bytes)?;
    wire.stream.flush()
}

fn write_server_frame(wire: &mut Wire, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let frame = encode_server_frame(opcode, payload)?;
    write_raw(wire, &frame)
}

enum ClientFrame {
    Text(String),
    Pong(Vec<u8>),
    Close,
    Eof,
}

fn frame_length(len_tag: u8, rest: &[u8]) -> io::Result<Option<(usize, &[u8])>> {
    match len_tag {
        0..=125 => Ok(Some((usize::from(len_tag), rest))),
        126 => Ok(rest
            .split_first_chunk::<2>()
            .map(|(ext, tail)| (usize::from(u16::from_be_bytes(*ext)), tail))),
        127 => match rest.split_first_chunk::<8>() {
            Some((ext, tail)) => {
                let wide = usize::try_from(u64::from_be_bytes(*ext))
                    .map_err(|_error| io::Error::from(io::ErrorKind::InvalidData))?;
                Ok(Some((wide, tail)))
            }
            None => Ok(None),
        },
        _ => Err(io::Error::from(io::ErrorKind::InvalidData)),
    }
}

fn decode_client_frame(buf: &[u8]) -> io::Result<Option<(ClientFrame, usize)>> {
    let Some((header, after_header)) = buf.split_first_chunk::<2>() else {
        return Ok(None);
    };
    let [first_byte, second_byte] = *header;
    let opcode = first_byte & 0x0F_u8;
    if (second_byte & 0x80_u8) == 0_u8 {
        return Err(io::Error::from(io::ErrorKind::InvalidData));
    }
    let Some((length, after_length)) = frame_length(second_byte & 0x7F_u8, after_header)? else {
        return Ok(None);
    };
    let Some((mask, body)) = after_length.split_first_chunk::<4>() else {
        return Ok(None);
    };
    let Some(masked) = body.get(..length) else {
        return Ok(None);
    };
    let consumed = buf.len().saturating_sub(body.len()).saturating_add(length);
    let mut payload = masked.to_vec();
    for (index, byte) in payload.iter_mut().enumerate() {
        let mask_byte = mask.get(index & 3_usize).copied().unwrap_or(0);
        *byte ^= mask_byte;
    }
    let frame = match opcode {
        0x1 => {
            let text = String::from_utf8(payload)
                .map_err(|_error| io::Error::from(io::ErrorKind::InvalidData))?;
            ClientFrame::Text(text)
        }
        0x8 => ClientFrame::Close,
        0xA => ClientFrame::Pong(payload),
        _ => return Err(io::Error::from(io::ErrorKind::InvalidData)),
    };
    Ok(Some((frame, consumed)))
}

fn take_client_frame(wire: &mut Wire) -> io::Result<Option<ClientFrame>> {
    if let Some((frame, consumed)) = decode_client_frame(&wire.inbox)? {
        let _frame_bytes = wire.consume(consumed)?;
        match frame {
            ClientFrame::Close => wire.closure = PriorState::Closed,
            ClientFrame::Text(_) | ClientFrame::Pong(_) | ClientFrame::Eof => {}
        }
        return Ok(Some(frame));
    }
    if wire.peer_end == PeerEnd::Reached {
        wire.closure = PriorState::Closed;
        if wire.inbox.len() < 2 {
            return Ok(Some(ClientFrame::Eof));
        }
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof));
    }
    Ok(None)
}

fn read_client_frame(wire: &mut Wire) -> io::Result<ClientFrame> {
    let mut budget = IdleBudget::full();
    loop {
        if let Some(frame) = take_client_frame(wire)? {
            return Ok(frame);
        }
        await_input(wire, &mut budget)?;
    }
}

fn close_by_server(wire: &mut Wire, final_bytes: &[u8]) -> io::Result<()> {
    wire.closure = PriorState::Closed;
    write_raw(wire, final_bytes)
}

fn bump_max(max_concurrent: &AtomicUsize, current: usize) {
    let mut observed = max_concurrent.load(Ordering::SeqCst);
    while current > observed {
        match max_concurrent.compare_exchange(observed, current, Ordering::SeqCst, Ordering::SeqCst)
        {
            Ok(_) => break,
            Err(actual) => observed = actual,
        }
    }
}

#[derive(PartialEq, Eq)]
enum PushState {
    Pending,
    Sent,
}

fn send_ack_and_pushes(
    wire: &mut Wire,
    ack_json: Option<&str>,
    push_frames: &[String],
    push_state: &mut PushState,
) -> io::Result<()> {
    if let Some(ack) = ack_json {
        write_server_frame(wire, 0x1, ack.as_bytes())?;
    }
    if *push_state == PushState::Pending {
        *push_state = PushState::Sent;
        for frame in push_frames {
            write_server_frame(wire, 0x1, frame.as_bytes())?;
        }
    }
    Ok(())
}

fn run_serve_loop(
    wire: &mut Wire,
    ack_json: Option<&str>,
    push_frames: &[String],
    expected_pings: usize,
    record: &mut WsRecordedConnection,
) -> io::Result<()> {
    let mut push_state = PushState::Pending;
    let mut ping_count = 0_usize;
    loop {
        match read_client_frame(wire)? {
            ClientFrame::Text(text) => {
                record.received_texts.push(text.clone());
                if text == "PING" {
                    ping_count = ping_count.saturating_add(1);
                    write_server_frame(wire, 0x1, br#"{"type":"pong"}"#)?;
                } else {
                    send_ack_and_pushes(wire, ack_json, push_frames, &mut push_state)?;
                }
                if expected_pings > 0 && ping_count >= expected_pings {
                    return Ok(());
                }
            }
            ClientFrame::Pong(payload) => record.received_pongs.push(payload),
            ClientFrame::Close | ClientFrame::Eof => {
                record.client_closed = true;
                return Ok(());
            }
        }
    }
}

fn expect_pong_step(
    wire: &mut Wire,
    expected: &[u8],
    record: &mut WsRecordedConnection,
) -> io::Result<()> {
    loop {
        match read_client_frame(wire)? {
            ClientFrame::Pong(payload) => {
                let matched = payload == expected;
                record.received_pongs.push(payload);
                if !matched {
                    return Err(io::Error::from(io::ErrorKind::InvalidData));
                }
                return Ok(());
            }
            ClientFrame::Text(text) => record.received_texts.push(text),
            ClientFrame::Close | ClientFrame::Eof => {
                record.client_closed = true;
                return Ok(());
            }
        }
    }
}

fn wait_client_close_step(wire: &mut Wire, record: &mut WsRecordedConnection) -> io::Result<()> {
    loop {
        match read_client_frame(wire)? {
            ClientFrame::Close | ClientFrame::Eof => {
                record.client_closed = true;
                return Ok(());
            }
            ClientFrame::Text(text) => {
                let is_ping = text == "PING";
                record.received_texts.push(text);
                if is_ping {
                    let _pong = write_server_frame(wire, 0x1, br#"{"type":"pong"}"#);
                }
            }
            ClientFrame::Pong(payload) => record.received_pongs.push(payload),
        }
    }
}

fn execute_steps(
    wire: &mut Wire,
    steps: &[FakeWsStep],
    record: &mut WsRecordedConnection,
) -> io::Result<()> {
    for step in steps {
        match step {
            FakeWsStep::ExpectText => match read_client_frame(wire)? {
                ClientFrame::Text(text) => record.received_texts.push(text),
                ClientFrame::Close | ClientFrame::Eof => {
                    record.client_closed = true;
                    break;
                }
                ClientFrame::Pong(payload) => record.received_pongs.push(payload),
            },
            FakeWsStep::SendText(text) => write_server_frame(wire, 0x1, text.as_bytes())?,
            FakeWsStep::SendPing(payload) => write_server_frame(wire, 0x9, payload)?,
            FakeWsStep::ExpectPong(expected) => expect_pong_step(wire, expected, record)?,
            FakeWsStep::SendClose(code) => {
                let payload = code.map_or_else(Vec::new, |val| val.to_be_bytes().to_vec());
                close_by_server(wire, &encode_server_frame(0x8, &payload)?)?;
                break;
            }
            FakeWsStep::AbruptClose => {
                wire.closure = PriorState::Closed;
                let _shutdown = wire.stream.shutdown(std::net::Shutdown::Both);
                break;
            }
            FakeWsStep::WaitClientClose => wait_client_close_step(wire, record)?,
            FakeWsStep::ServeUntilClientClose {
                ack_json,
                push_frames,
                expected_pings,
            } => run_serve_loop(
                wire,
                ack_json.as_deref(),
                push_frames,
                *expected_pings,
                record,
            )?,
        }
    }
    Ok(())
}

fn serve_session(
    wire: &mut Wire,
    plan: FakeWsSessionPlan,
    prior: PriorState,
) -> io::Result<WsRecordedConnection> {
    wire.stream.set_read_timeout(Some(WAIT_SLICE))?;
    wire.stream
        .set_write_timeout(Some(Duration::from_secs(5)))?;
    let parsed = read_upgrade_head(wire)?;
    let mut record = WsRecordedConnection {
        path: parsed.path,
        authorization: parsed.authorization,
        prior_closed_at_accept: prior == PriorState::Closed,
        received_texts: Vec::new(),
        received_pongs: Vec::new(),
        client_closed: false,
    };
    match plan.upgrade {
        WsUpgradeReply::Accept => {
            let ws_key = parsed
                .ws_key
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidData))?;
            let reply = format!(
                "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
                accept_key(&ws_key)
            );
            write_raw(wire, reply.as_bytes())?;
            execute_steps(wire, &plan.steps, &mut record)?;
        }
        WsUpgradeReply::Reject {
            status,
            reason,
            body,
        } => {
            let reply = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            close_by_server(wire, reply.as_bytes())?;
        }
    }
    Ok(record)
}

fn run_session(
    mut wire: Wire,
    plan: FakeWsSessionPlan,
    active: &AtomicUsize,
    max_concurrent: &AtomicUsize,
    prior: PriorState,
) -> io::Result<WsRecordedConnection> {
    let now_active = active.fetch_add(1, Ordering::SeqCst).saturating_add(1);
    bump_max(max_concurrent, now_active);
    let outcome = serve_session(&mut wire, plan, prior);
    active.fetch_sub(1, Ordering::SeqCst);
    outcome
}

fn spawn_session(
    wire: Wire,
    plan: FakeWsSessionPlan,
    active: Arc<AtomicUsize>,
    max_concurrent: Arc<AtomicUsize>,
    prior: PriorState,
) -> JoinHandle<io::Result<WsRecordedConnection>> {
    thread::spawn(move || run_session(wire, plan, &active, &max_concurrent, prior))
}

fn prior_state(probes: &[Sender<ProbeReply>]) -> PriorState {
    for probe in probes {
        let (reply_tx, reply_rx) = mpsc::channel();
        if probe.send(reply_tx).is_err() {
            continue;
        }
        match reply_rx.recv_timeout(Duration::from_secs(30)) {
            Ok(PriorState::Closed) | Err(RecvTimeoutError::Disconnected) => {}
            Ok(PriorState::Open) | Err(RecvTimeoutError::Timeout) => return PriorState::Open,
        }
    }
    PriorState::Closed
}

fn run_accept_loop(
    listener: &TcpListener,
    plans: Vec<FakeWsSessionPlan>,
    active: &Arc<AtomicUsize>,
    max_concurrent: &Arc<AtomicUsize>,
    accepted: &Arc<AtomicUsize>,
) -> io::Result<Vec<WsRecordedConnection>> {
    let mut workers = Vec::with_capacity(plans.len());
    let mut probes = Vec::with_capacity(plans.len());
    for plan in plans {
        let (stream, _) = listener.accept()?;
        accepted.fetch_add(1, Ordering::SeqCst);
        let prior = prior_state(&probes);
        let (probe_tx, probe_rx) = mpsc::channel();
        probes.push(probe_tx);
        workers.push(spawn_session(
            Wire::new(stream, probe_rx),
            plan,
            Arc::clone(active),
            Arc::clone(max_concurrent),
            prior,
        ));
    }
    let mut records = Vec::with_capacity(workers.len());
    for worker in workers {
        let record = worker
            .join()
            .map_err(|_error| io::Error::from(io::ErrorKind::Other))??;
        records.push(record);
    }
    Ok(records)
}

impl FakeWsServer {
    pub fn start(plans: Vec<FakeWsSessionPlan>) -> io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        let active = Arc::new(AtomicUsize::new(0));
        let max_concurrent = Arc::new(AtomicUsize::new(0));
        let accepted = Arc::new(AtomicUsize::new(0));
        let active_clone = Arc::clone(&active);
        let max_clone = Arc::clone(&max_concurrent);
        let accepted_clone = Arc::clone(&accepted);
        let task = thread::spawn(move || {
            run_accept_loop(&listener, plans, &active_clone, &max_clone, &accepted_clone)
        });
        Ok(Self {
            port,
            active,
            max_concurrent,
            accepted,
            task,
        })
    }

    #[must_use]
    pub const fn port(&self) -> u16 {
        self.port
    }

    #[must_use]
    pub fn active_connections(&self) -> usize {
        self.active.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn max_concurrent_connections(&self) -> usize {
        self.max_concurrent.load(Ordering::SeqCst)
    }

    #[must_use]
    pub fn accepted_connections(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }

    pub fn finish(self) -> io::Result<Vec<WsRecordedConnection>> {
        self.task
            .join()
            .map_err(|_error| io::Error::from(io::ErrorKind::Other))?
    }
}
