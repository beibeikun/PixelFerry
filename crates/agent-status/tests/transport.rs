#![cfg(windows)]
use pixelferry_agent_status::{transport, windows, Message, Source};
use std::{
    fs::OpenOptions,
    io::Write,
    thread,
    time::{Duration, Instant},
};
#[test]
fn bounded_pipe_accepts_full_snapshot_while_a_partial_client_stalls() {
    let dir = tempfile::tempdir().unwrap();
    let name = transport::pipe_name(dir.path());
    let mut server = transport::Server::new(&name).unwrap();
    server.poll();
    let mut stalled = OpenOptions::new().write(true).open(&name).unwrap();
    stalled.write_all(&[20, 0]).unwrap();
    let pid = std::process::id();
    let started = windows::birth(pid).unwrap();
    assert!(windows::alive(pid, started));
    assert!(!windows::alive(pid, started - 3000));
    let message = Message {
        version: 1,
        source: Source::Dsh,
        instance: "pipe-test".into(),
        pid,
        started,
        sequence: 1,
        timestamp: pixelferry_agent_status::now(),
        sessions: vec![],
    };
    let writer = thread::spawn(move || transport::send(&name, &message).unwrap());
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut received = vec![];
    while Instant::now() < deadline && received.is_empty() {
        received.extend(server.poll());
        thread::sleep(Duration::from_millis(5));
    }
    writer.join().unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].instance, "pipe-test");
}
