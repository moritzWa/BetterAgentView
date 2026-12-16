//! Read-only HTTP replay of a captured native message envelope. The fixture
//! stays outside git; no provider requests or mutation endpoints are used.
use super::*;

#[test]
#[ignore = "set AGENTVIEW_FAILURE_REPLAY to a minimized native API envelope"]
fn real_failure_http_replay() {
    use std::io::{Read, Write};
    let path = std::env::var("AGENTVIEW_FAILURE_REPLAY").unwrap();
    let body = fs::read(path).unwrap();
    let _: Value = serde_json::from_slice(&body).unwrap();
    let expect_failure = std::env::var("AGENTVIEW_EXPECT_FAILURE").as_deref() == Ok("1");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    const SAMPLES: usize = 200;
    let server = std::thread::spawn(move || {
        for _ in 0..SAMPLES {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(
                request.starts_with("GET /api/session/replay/message "),
                "replay must never write"
            );
            assert!(request.contains("Content-Length: 0\r\n"));
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    let directory = tempfile::tempdir().unwrap();
    let supervisor =
        OpenCodeSupervisor::with_state_dir("unused-opencode", directory.path().join("state"))
            .unwrap();
    let record = ServerRecord {
        api: ApiVersion::V2,
        version: 1,
        pid: std::process::id(),
        process_start_token: String::new(),
        process_cmdline: vec![],
        executable: "unused-opencode".into(),
        port,
        username: "replay".into(),
        password: "disposable-local-only".into(),
        created_at_ms: 0,
        sessions: Default::default(),
    };
    let mut times = Vec::new();
    for _ in 0..SAMPLES {
        let start = Instant::now();
        let messages = supervisor
            .request_json(&record, "GET", "/session/replay/message", None)
            .unwrap();
        let transcript = render_messages(&messages).unwrap();
        let summary = latest_assistant_summary(&messages).unwrap();
        let tail = latest_assistant_tail(&messages).unwrap();
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(
            transcript.contains("misalignment_policy_violation"),
            expect_failure
        );
        assert_eq!(
            summary.contains("misalignment_policy_violation"),
            expect_failure
        );
        assert_eq!(
            tail.contains("misalignment_policy_violation"),
            expect_failure
        );
    }
    server.join().unwrap();
    times.sort_by(f64::total_cmp);
    println!("read-only HTTP + normalization + transcript + summary + tail: n={SAMPLES} p50={:.3}ms p95={:.3}ms max={:.3}ms failure_visible={expect_failure}; GETs={SAMPLES} writes=0", times[99], times[189], times[199]);
}
