use super::{CodexEventStream, ReaderMessage, RunProcess, StreamClosed};
use application::{
    AiEvent, AiEventStream, InformationError, ResetTime, StreamFailure, StreamFailureKind,
};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, mpsc};

fn sleeping_child() -> std::process::Child {
    Command::new("/bin/sleep")
        .arg("30")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0_i32)
        .spawn()
        .expect("sleep")
}

fn stream_for(child: &std::process::Child) -> (mpsc::SyncSender<ReaderMessage>, CodexEventStream) {
    let (tx, rx) = mpsc::sync_channel(1_usize);
    let process: Arc<RunProcess> = RunProcess::new(child.id());
    (
        tx,
        CodexEventStream {
            rx,
            process,
            closed: StreamClosed::No,
        },
    )
}

fn reap(mut child: std::process::Child) {
    match child.kill() {
        Ok(()) | Err(_) => {}
    }
    match child.wait() {
        Ok(_) | Err(_) => {}
    }
}

#[test]
fn a_reader_that_vanishes_without_a_last_message_is_diagnosed_as_disconnected() {
    let child = sleeping_child();
    let mut stream = {
        let (_tx, stream) = stream_for(&child);
        stream
    };
    assert_eq!(
        stream.next_now(),
        Err(InformationError::Unavailable(ResetTime::NotProvided))
    );
    assert_eq!(
        stream.stream_failure(),
        Some(StreamFailure::new(StreamFailureKind::Disconnected))
    );
    assert_eq!(stream.next_now(), Ok(None), "끊긴 뒤에는 더 읽지 않는다");
    reap(child);
}

#[test]
fn a_normal_end_leaves_no_stream_failure() {
    let child = sleeping_child();
    let (tx, mut stream) = stream_for(&child);
    tx.send(ReaderMessage::Event(AiEvent::McpUnavailable))
        .expect("event");
    assert_eq!(stream.next_now(), Ok(Some(AiEvent::McpUnavailable)));
    tx.send(ReaderMessage::End).expect("end");
    assert_eq!(stream.next_now(), Ok(None));
    assert_eq!(stream.stream_failure(), None);
    reap(child);
}
