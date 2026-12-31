use super::health::{classify as health_class, progress, Facts};
use super::start::allowed_directory;
use super::*;
use rusqlite::Connection;
use source::{Capture, Message};
use tempfile::tempdir;

#[test]
fn single_session_probes_do_not_touch_catalog_tables_or_filesystem() {
    let db = Connection::open_in_memory().unwrap();
    let absent = Path::new("/this-home-does-not-exist");
    assert!(
        runtime::project_catalog_for_snapshot(Some("one"), &db, absent)
            .unwrap()
            .is_none()
    );
    assert!(runtime::project_catalog_for_snapshot(None, &db, absent).is_err());
}

#[test]
fn runtime_rollback_removes_extensions_newest_first_and_without_owner_view() {
    let mut payload = json!({"available":true,"statuses":[],"owner_view":{},"project_catalog":{}});
    assert!(drop_runtime_extension(&mut payload));
    assert!(payload.get("project_catalog").is_none());
    assert!(payload.get("owner_view").is_some());
    assert!(drop_runtime_extension(&mut payload));
    assert_eq!(payload, json!({"available":true,"statuses":[]}));
    assert!(!drop_runtime_extension(&mut payload));
    let mut catalog_only = json!({"project_catalog":{}});
    assert!(drop_runtime_extension(&mut catalog_only));
    assert!(!drop_runtime_extension(&mut catalog_only));
}

#[test]
fn project_catalog_reads_all_unarchived_metadata_and_canonicalizes_aliases() {
    let home = tempdir().unwrap();
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE session_v2(id TEXT PRIMARY KEY,directory TEXT,time_updated INTEGER,time_archived INTEGER);
        CREATE TABLE session(id TEXT PRIMARY KEY,directory TEXT,time_updated INTEGER,time_archived INTEGER);").unwrap();
    let project = home.path().join("Code/understand");
    let hidden = home.path().join("Code/hidden-only");
    let secret = home.path().join(".ssh");
    for path in [&project, &hidden, &secret] {
        std::fs::create_dir_all(path).unwrap();
    }
    for (id, path, updated, archived) in [
        ("live", &project, 10, None),
        ("paused", &project, 30, None),
        ("scheduled", &project, 20, None),
        ("hidden", &hidden, 40, None),
        ("archived", &hidden, 100, Some(100)),
        ("secret", &secret, 200, None),
    ] {
        db.execute(
            "INSERT INTO session_v2 VALUES (?1,?2,?3,?4)",
            rusqlite::params![id, path.to_str(), updated, archived],
        )
        .unwrap();
    }
    // Legacy rows do not double-count a migrated session.
    db.execute(
        "INSERT INTO session VALUES ('live',?1,500,NULL)",
        [project.to_str()],
    )
    .unwrap();
    db.execute(
        "INSERT INTO session VALUES ('legacy',?1,50,NULL)",
        [hidden.to_str()],
    )
    .unwrap();
    #[cfg(unix)]
    {
        let alias = home.path().join("alias");
        std::os::unix::fs::symlink(&project, &alias).unwrap();
        db.execute(
            "INSERT INTO session_v2 VALUES ('alias',?1,60,NULL)",
            [alias.to_str()],
        )
        .unwrap();
    }
    let catalog = source::project_catalog(&db, home.path()).unwrap();
    assert!(!catalog.partial);
    assert_eq!(catalog.directories.len(), 2);
    let first = &catalog.directories[0];
    assert_eq!(
        first.path,
        project.canonicalize().unwrap().to_string_lossy()
    );
    assert_eq!(first.session_count, if cfg!(unix) { 4 } else { 3 });
    assert_eq!(first.last_used_at, if cfg!(unix) { 60 } else { 30 });
    for alias in ["understand", "Code/understand", "~/Code/understand"] {
        assert!(first.aliases.iter().any(|a| a == alias));
    }
    assert_eq!(catalog.directories[1].session_count, 2);
    assert_eq!(catalog.directories[1].last_used_at, 50);
}

#[test]
fn project_catalog_bounds_metadata_without_silently_claiming_full_coverage() {
    let home = tempdir().unwrap();
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE session_v2(id TEXT,directory TEXT,time_updated INTEGER,time_archived INTEGER);").unwrap();
    let root = home
        .path()
        .join("Code")
        .join("long-project-root-".repeat(10));
    for i in 0..200 {
        let path = root.join(format!("project-{i:03}-{}", "long-name".repeat(8)));
        std::fs::create_dir_all(&path).unwrap();
        db.execute(
            "INSERT INTO session_v2 VALUES (?1,?2,?3,NULL)",
            rusqlite::params![format!("session-{i}"), path.to_str(), i],
        )
        .unwrap();
    }
    let catalog = source::project_catalog(&db, home.path()).unwrap();
    assert!(catalog.partial);
    assert!(!catalog.directories.is_empty());
    assert!(catalog.directories.len() < 200);
    assert!(serde_json::to_vec(&catalog.directories).unwrap().len() <= 80_002);
    assert_eq!(catalog.directories[0].last_used_at, 199);
}

#[test]
fn visibility_delivery_uses_local_registry_and_replays_only_the_receipt() {
    use contract::AckStatus::{Accepted, Failed};
    let temp = tempdir().unwrap();
    let path = temp.path().join("registry").join("hidden-sessions.json");
    let registry = || crate::hidden::HiddenSessions::load(&path);
    let journal = Journal::open(&temp.path().join("journal.sqlite")).unwrap();
    let lease = |operation_id, action, expires_at| {
        let body = json!({"operation_id":operation_id,"session_id":"ses_fixture",
            "message_id":"receipt_fixture","action":action,"expires_at":expires_at});
        journal
            .db
            .execute(
                "INSERT INTO delivery(operation_id,body) VALUES (?1,?2)",
                rusqlite::params![operation_id, body.to_string()],
            )
            .unwrap();
        body
    };
    let later = delivery_now().unwrap() + 60_000;
    let hide = lease("hide_fixture", "hide", later);
    assert_eq!(
        visibility_delivery(&journal, hide, registry).unwrap(),
        Accepted
    );
    assert!(registry().unwrap().contains("ses_fixture"));
    let unhide = lease("unhide_fixture", "unhide", later);
    assert_eq!(
        visibility_delivery(&journal, unhide, registry).unwrap(),
        Accepted
    );
    assert!(!registry().unwrap().contains("ses_fixture"));
    let recorded: String = journal
        .db
        .query_row(
            "SELECT body FROM delivery WHERE operation_id='hide_fixture'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        visibility_delivery(
            &journal,
            serde_json::from_str(&recorded).unwrap(),
            || panic!("replayed registry mutation")
        )
        .unwrap(),
        Accepted
    );
    let expired = lease("expired_fixture", "hide", 1);
    assert_eq!(
        visibility_delivery(&journal, expired, || panic!("applied an expired lease")).unwrap(),
        Failed
    );
    assert!(!registry().unwrap().contains("ses_fixture"));
}

#[test]
fn generated_wire_types_roundtrip_the_same_fixtures_as_the_worker() {
    let fixtures: Value = serde_json::from_str(include_str!(
        "../../bridge/test/fixtures/wire-payloads.json"
    ))
    .unwrap();
    macro_rules! check {
        ($name:ident) => {{
            let value = fixtures[stringify!($name)].clone();
            let typed: contract::$name = serde_json::from_value(value.clone()).unwrap();
            assert_eq!(
                serde_json::to_value(typed).unwrap(),
                value,
                stringify!($name)
            );
        }};
    }
    check!(Message);
    check!(Session);
    check!(Batch);
    check!(ReadContext);
    check!(CursorRequest);
    check!(CheckedRequest);
    check!(EmptyRequest);
    check!(ProbeResult);
    check!(AckRequest);
    check!(StartAckRequest);
    check!(VerifyRequest);
    check!(PairStart);
    check!(PairToken);
    check!(ArtifactUpload);
    assert!(serde_json::from_value::<contract::CursorRequest>(
        json!({"sessions":[],"invented":true})
    )
    .is_err());
}

#[test]
fn typed_responses_accept_the_previous_server_and_reject_missing_queue_envelopes() {
    let fixtures: Value = serde_json::from_str(include_str!(
        "../../bridge/test/fixtures/previous-responses.json"
    ))
    .unwrap();
    macro_rules! check {
        ($name:ident) => {{
            let mut value = fixtures[stringify!($name)].clone();
            value["future_metadata"] = json!(42);
            let _: contract::$name = serde_json::from_value(value).unwrap();
        }};
    }
    check!(OkResponse);
    check!(PairStartResponse);
    check!(PairTokenResponse);
    check!(BatchResponse);
    check!(CursorsResponse);
    check!(VerifyResponse);
    check!(PollResponse);
    check!(LeaseResponse);
    check!(MessageLease);
    check!(StartLeaseResponse);
    check!(ReceiptResponse);
    check!(StartReceiptResponse);
    check!(ArtifactResponse);
    assert!(serde_json::from_value::<contract::LeaseResponse>(json!({})).is_err());
    assert!(serde_json::from_value::<contract::StartLeaseResponse>(json!({})).is_err());
    assert!(serde_json::from_value::<contract::PollResponse>(
        json!({"pending":"false","generation":0,"active_until":0})
    )
    .is_err());
}

#[test]
fn runtime_alert_is_deduplicated_across_restarts_and_clears_on_recovery() {
    let dir = tempdir().unwrap();
    let alert = contract::RuntimeAlert {
        incident: 123,
        stale_for_ms: 120_000,
    };
    assert!(runtime_alert_changed(dir.path(), Some(&alert)).unwrap());
    assert!(!runtime_alert_changed(dir.path(), Some(&alert)).unwrap());
    assert!(!runtime_alert_changed(dir.path(), None).unwrap());
    assert!(!runtime_alert_changed(dir.path(), None).unwrap());
    assert!(runtime_alert_changed(
        dir.path(),
        Some(&contract::RuntimeAlert {
            incident: 456,
            ..alert
        })
    )
    .unwrap());
}

#[test]
fn an_unknown_source_event_reconciles_visible_text_instead_of_stalling_sync() {
    let mut db = fixture();
    db.execute_batch(
        "INSERT INTO event VALUES('s',2,'message.part.updated.1','{\"text\":\"PRIVATE_EVENT\"}');
         INSERT INTO session_message VALUES('msg_b','s','assistant',2,2,2,'{\"content\":[{\"type\":\"text\",\"text\":\"Visible after unknown event\"}]}');
         UPDATE event_sequence SET seq=2;",
    )
    .unwrap();
    let capture = source::capture(&mut db, "s", Some(1)).unwrap().unwrap();
    assert!(capture
        .messages
        .iter()
        .any(|m| m.text == "Visible after unknown event"));
    assert!(!serde_json::to_string(&capture.messages)
        .unwrap()
        .contains("PRIVATE_EVENT"));
}

#[test]
fn truncated_emoji_escape_does_not_block_projection() {
    let raw = r#"{"text":"a \ud83d\n b \ude00 c \ud83d\ude00 \\ud83d"}"#;
    assert!(serde_json::from_str::<Value>(raw).is_err());
    let value = source::parse_json(raw).unwrap();
    assert_eq!(value["text"], "a \u{fffd}\n b \u{fffd} c \u{1F600} \\ud83d");
}

#[test]
fn nul_and_oversized_text_are_made_to_fit_instead_of_stalling_the_session() {
    let nul = source::project("m", "user", 1, 1, 1, &json!({"text":"a\u{0}b"}).to_string())
        .unwrap()
        .unwrap();
    assert_eq!(nul.text, "a\u{fffd}b");
    let huge = "é𝄞x".repeat(400_000);
    let big = source::project("m", "user", 1, 1, 1, &json!({"text":huge}).to_string())
        .unwrap()
        .unwrap();
    assert!(serde_json::to_vec(&big).unwrap().len() < 850_000);
    assert!(big.text.ends_with("too large to sync]"));
    let fine = source::project(
        "m",
        "user",
        1,
        1,
        1,
        &json!({"text":"x".repeat(700_000)}).to_string(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(fine.text.len(), 700_000);
}

#[test]
fn upload_failures_are_classified_by_whether_the_cloud_may_have_committed() {
    let e = |m: &str| anyhow::anyhow!("{m}");
    for code in ["400", "409", "413", "422"] {
        assert_eq!(
            classify(&e(&format!("bridge HTTP {code}"))),
            Some(Fault::Definite)
        );
    }
    for code in ["500", "502", "503", "524"] {
        assert_eq!(
            classify(&e(&format!("bridge HTTP {code}"))),
            Some(Fault::Ambiguous)
        );
    }
    assert_eq!(
        classify(&e("invalid sync acknowledgement")),
        Some(Fault::Ambiguous)
    );
    for pass_level in [
        "bridge HTTP 401",
        "bridge HTTP 429",
        "bridge HTTP 404",
        "bridge network request failed",
    ] {
        assert_eq!(classify(&e(pass_level)), None);
    }
    assert_eq!(error_kind("bridge network request failed"), "network");
    assert_eq!(
        classify(&e("bridge HTTP 409 cursor_gap")),
        Some(Fault::Definite)
    );
    assert!(needs_replace(&e("bridge HTTP 409 cursor_gap")));
    assert!(needs_replace(&e(
        "bridge HTTP 409 baseline_already_committed"
    )));
    assert!(!needs_replace(&e("bridge HTTP 409 session_deleted")));
}

#[test]
fn retry_backoff_is_short_first_and_capped() {
    assert_eq!(retry_after(1), 5);
    assert!(retry_after(2) > retry_after(1) && retry_after(4) > retry_after(3));
    assert_eq!(retry_after(6), 300);
    assert_eq!(retry_after(500), 300);
}

fn queue(journal: &Journal, session: &str, tag: i64) {
    journal
        .db
        .execute(
            "INSERT INTO pending(body,native) VALUES (?1,1)",
            [json!({"session_id":session,"tag":tag}).to_string()],
        )
        .unwrap();
}

fn count(journal: &Journal, table: &str) -> i64 {
    journal
        .db
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn discarding_drops_only_that_sessions_batches() {
    let dir = tempdir().unwrap();
    let mut journal = Journal::open(&dir.path().join("j.sqlite")).unwrap();
    for (tag, sid) in [(1, "bad"), (2, "good"), (3, "bad")] {
        queue(&journal, sid, tag);
    }
    journal.discard_pending("bad").unwrap();
    assert_eq!(journal.pending().unwrap().unwrap()["session_id"], "good");
    assert_eq!(count(&journal, "pending"), 1);
}

#[test]
fn held_batches_keep_their_exact_bytes_and_order_and_unblock_other_sessions() {
    let dir = tempdir().unwrap();
    let mut journal = Journal::open(&dir.path().join("j.sqlite")).unwrap();
    for (tag, sid) in [(1, "a"), (2, "b"), (3, "a"), (4, "b")] {
        queue(&journal, sid, tag);
    }
    let original: Vec<String> = journal
        .db
        .prepare("SELECT body FROM pending WHERE json_extract(body,'$.session_id')='a' ORDER BY n")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    journal.hold_pending("a").unwrap();
    assert!(journal.has_held("a").unwrap() && !journal.has_held("b").unwrap());
    assert_eq!(journal.held_sessions().unwrap(), vec!["a".to_string()]);
    assert_eq!(count(&journal, "pending"), 2);
    while journal.pending().unwrap().is_some() {
        journal.discard_pending("b").unwrap();
    }
    assert_eq!(count(&journal, "pending"), 0);
    journal.restore_held("a").unwrap();
    assert!(!journal.has_held("a").unwrap());
    let restored: Vec<String> = journal
        .db
        .prepare("SELECT body FROM pending ORDER BY n")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    assert_eq!(
        restored, original,
        "a held batch must be retried byte for byte, in order"
    );
}

#[test]
fn held_batches_survive_a_restart() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("j.sqlite");
    {
        let mut journal = Journal::open(&path).unwrap();
        queue(&journal, "s", 1);
        journal.hold_pending("s").unwrap();
    }
    let journal = Journal::open(&path).unwrap();
    assert!(journal.has_held("s").unwrap());
    assert_eq!(count(&journal, "pending"), 0);
}

#[test]
fn queued_context_allows_new_turns_but_blocks_rewritten_history() {
    let mut db = fixture();
    let mut capture = source::capture(&mut db, "s", None).unwrap().unwrap();
    let guard = json!({"version":1,"anchor_order":1,"anchor_bytes":7,"prefix_hash":"c7831bf2b8c6c012e0c622a9ae47915d64e9b2a3ef0fa579eb2680a5a74104b3","visible_before":null});
    assert!(context::matches(&capture, &guard));
    capture.messages[0].text.push_str(" streaming suffix");
    assert!(context::matches(&capture, &guard));
    capture.messages.push(Message {
        id: "new_reply".into(),
        role: "assistant".into(),
        order: 2,
        created_at: 2,
        updated_at: 2,
        text: "Progress after the phone read".into(),
    });
    capture.messages.push(Message {
        id: "new_user".into(),
        role: "user".into(),
        order: 3,
        created_at: 3,
        updated_at: 3,
        text: "Another appended turn".into(),
    });
    assert!(context::matches(&capture, &guard));
    capture.messages[0].text = "Edited old input".into();
    assert!(!context::matches(&capture, &guard));
    capture.messages[0].text = "Visible".into();
    capture.state["visible_before"] = json!(2);
    assert!(!context::matches(&capture, &guard));
}

#[test]
fn runtime_projection_includes_requested_directory_but_never_chat_or_tool_payloads() {
    use crate::domain::{AgentSession, Provider, Runtime, SessionKind, SessionState};
    let mut session = AgentSession {
        id: "opencode:host:ses_x".into(),
        provider_session_id: "ses_x".into(),
        provider: Provider::OpenCode,
        runtime: Runtime::Host,
        kind: SessionKind::Managed,
        name: "PRIVATE_TITLE".into(),
        cwd: PathBuf::from("PRIVATE_PATH"),
        state: SessionState::NeedsInput,
        summary: "PRIVATE_TOOL_OUTPUT".into(),
        raw_state: Some("permission requested".into()),
        wake: None,
        pid: None,
        started_at: None,
        updated_at: None,
        pull_requests: None,
        capabilities: Default::default(),
    };
    let status = serde_json::to_value(runtime::project(&session)).unwrap();
    let contract: Value = serde_json::from_str(include_str!(
        "../../bridge/test/fixtures/runtime-status.json"
    ))
    .unwrap();
    assert_eq!(
        status, contract,
        "update the shared Worker contract when changing the producer"
    );
    assert_eq!(status["status"], "needs_you");
    assert_eq!(status["reason"], "approval");
    assert_eq!(status["can_message"], false);
    assert_eq!(status["directory"], "PRIVATE_PATH");
    assert!(!status.to_string().contains("PRIVATE_TOOL_OUTPUT"));
    assert!(!status.to_string().contains("PRIVATE_TITLE"));
    for raw in [
        "turn failed",
        "child turn failed",
        crate::domain::TURN_DIED_RAW_STATE,
    ] {
        session.raw_state = Some(raw.into());
        let failed = runtime::project(&session);
        assert_eq!(failed.reason, Some(contract::Reason::Failed), "{raw}");
        assert_eq!(failed.health, contract::Health::Failed, "{raw}");
        assert!(failed.can_message, "manual continuation remains available");
    }
    session.state = SessionState::Working;
    session.raw_state = None;
    assert_eq!(
        serde_json::to_value(runtime::project(&session)).unwrap()["status"],
        "working"
    );
}

#[test]
#[ignore = "read-only inspection of the paired Mac's native session classifier; no uploads or model calls"]
fn real_runtime_snapshot_audit_without_upload() {
    let config = load(&state_dir().unwrap()).unwrap();
    let start = std::time::Instant::now();
    let snapshot = serde_json::to_value(runtime::snapshot(&config).unwrap()).unwrap();
    let mut counts = std::collections::BTreeMap::new();
    let targets = std::env::var("AGENTVIEW_RUNTIME_AUDIT_SESSIONS").unwrap_or_default();
    for status in snapshot["statuses"].as_array().unwrap() {
        *counts
            .entry(status["status"].as_str().unwrap())
            .or_insert(0usize) += 1;
        if targets
            .split(',')
            .any(|id| Some(id) == status["session_id"].as_str())
        {
            eprintln!("Native target status: {status}");
        }
    }
    if let Some(path) = std::env::var_os("AGENTVIEW_RUNTIME_AUDIT_OUTPUT") {
        crate::fs_util::write_private_json(std::path::Path::new(&path), &snapshot).unwrap();
    }
    eprintln!("Native runtime audit: available={}, partial={}, truncated={}, states={counts:?}, elapsed_ms={}",snapshot["available"],snapshot["partial"],snapshot["truncated"],start.elapsed().as_millis());
    assert_eq!(snapshot["available"], true);
    assert_eq!(snapshot["partial"], false);
}

#[test]
fn login_daemon_has_interactive_resources_for_synchronous_voice_reads() {
    let xml = login_plist(
        "test.bridge",
        "<string>/test/betteragentview</string>",
        "",
        "/test/daemon.log",
    );
    assert!(xml.contains("<key>ProcessType</key><string>Interactive</string>"));
    assert!(!xml.contains("<key>Nice</key>"));
    assert!(!xml.contains("<key>LowPriorityIO</key>"));
    assert!(xml.contains("<key>KeepAlive</key><true/>"));
    assert!(xml.contains("<key>ThrottleInterval</key><integer>15</integer>"));
}

#[test]
fn login_daemon_retains_shared_v2_discovery_but_not_secrets_or_isolated_profiles() {
    let dir = tempdir().unwrap();
    let service = dir.path().join("runtime/service.json");
    let state = dir.path().join("state");
    let shared = login_environment(false, Some(&service), Some(&state));
    assert_eq!(
        shared.get("AGENTVIEW_OPENCODE_API").map(String::as_str),
        Some("v2")
    );
    assert_eq!(
        shared
            .get("AGENTVIEW_OPENCODE_SERVICE_FILE")
            .map(String::as_str),
        service.to_str()
    );
    assert_eq!(
        shared.get("XDG_STATE_HOME").map(String::as_str),
        state.to_str()
    );
    assert_eq!(
        shared.len(),
        3,
        "only nonsecret discovery settings are persisted"
    );
    let isolated = login_environment(true, Some(&service), Some(&state));
    assert_eq!(isolated.len(), 1);
    assert!(!isolated.contains_key("AGENTVIEW_OPENCODE_SERVICE_FILE"));
    assert_eq!(
        login_environment(false, Some(Path::new("relative/service.json")), None).len(),
        1
    );
}

fn fixture() -> Connection {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE session_v2(id TEXT PRIMARY KEY,title TEXT,directory TEXT,time_archived INTEGER,revert TEXT);
      CREATE TABLE session_message(id TEXT PRIMARY KEY,session_id TEXT,type TEXT,seq INTEGER,time_created INTEGER,time_updated INTEGER,data TEXT);
      CREATE TABLE event_sequence(aggregate_id TEXT PRIMARY KEY,seq INTEGER);
      CREATE TABLE event(aggregate_id TEXT,seq INTEGER,type TEXT,data TEXT);
      INSERT INTO session_v2 VALUES('s','Fixture','/fixture',NULL,NULL);
      INSERT INTO event_sequence VALUES('s',1);
      INSERT INTO event VALUES('s',0,'session.created.1','{}'),('s',1,'session.inbox.delivered.1','{\"inboxID\":\"msg_a\"}');
      INSERT INTO session_message VALUES('msg_a','s','user',1,1,1,'{\"text\":\"Visible\",\"files\":[\"PRIVATE_ATTACHMENT\"]}');").unwrap();
    db
}
fn ack(body: &Value) -> Value {
    let complete = body
        .get("complete")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    json!({"batch_id":body["batch_id"],"session_id":body["session_id"],"committed":complete,"through":if complete{body["through"].clone()}else{Value::Null},"next_chunk":if complete{Value::Null}else{json!(body["chunk"].as_i64().unwrap()+1)}})
}
fn drain(journal: &mut Journal) {
    while let Some(body) = journal.pending().unwrap() {
        journal.ack(&ack(&body)).unwrap();
    }
}

#[test]
fn text_projection_never_serializes_tools_reasoning_or_metadata() {
    let raw = json!({"content":[{"type":"text","text":"Hello","native":"SECRET"},{"type":"tool","state":{"output":"SECRET"}},{"type":"reasoning","text":"SECRET"}],"metadata":"SECRET"});
    let projected = source::project("msg_x", "assistant", 2, 1, 2, &raw.to_string())
        .unwrap()
        .unwrap();
    assert_eq!(projected.text, "Hello");
    assert!(!serde_json::to_string(&projected)
        .unwrap()
        .contains("SECRET"));
    assert!(source::project("x", "system", 1, 1, 1, "{}")
        .unwrap()
        .is_none());
    assert!(source::project(
        "x",
        "assistant",
        1,
        1,
        1,
        r#"{"content":[{"type":"future","text":"secret"}]}"#
    )
    .is_err());
}

#[test]
fn a_newest_tool_only_assistant_message_does_not_displace_real_text_replies() {
    let mut db = fixture();
    db.execute_batch("INSERT INTO session_message VALUES
      ('real_a','s','assistant',2,2,2,'{\"content\":[{\"type\":\"text\",\"text\":\"First actual reply\"}]}'),
      ('user_b','s','user',3,3,3,'{\"text\":\"Second request\"}'),
      ('real_b','s','assistant',4,4,4,'{\"content\":[{\"type\":\"text\",\"text\":\"Second actual reply\"},{\"type\":\"tool\",\"state\":{\"output\":\"PRIVATE_TOOL_RESULT\"}}]}'),
      ('tool_only','s','assistant',5,5,5,'{\"content\":[{\"type\":\"tool\",\"state\":{\"output\":\"PRIVATE_TOOL_RESULT\"}},{\"type\":\"reasoning\",\"text\":\"PRIVATE_REASONING\"}]}');
      UPDATE event_sequence SET seq=5;").unwrap();
    let capture = source::capture(&mut db, "s", None).unwrap().unwrap();
    let replies = capture
        .messages
        .iter()
        .filter(|m| m.role == "assistant")
        .collect::<Vec<_>>();
    assert_eq!(
        replies.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
        vec!["First actual reply", "Second actual reply"]
    );
    assert!(!capture.ids.contains("tool_only"));
    assert!(!serde_json::to_string(&capture.messages)
        .unwrap()
        .contains("PRIVATE"));
}

#[test]
fn source_captures_consistent_watermark_and_revert_boundary_then_detects_edits() {
    let mut db = fixture();
    let first = source::capture(&mut db, "s", None).unwrap().unwrap();
    assert_eq!(first.through, 1);
    assert_eq!(first.messages[0].text, "Visible");
    db.execute_batch("UPDATE session_message SET data='{\"text\":\"Edited\"}',time_updated=2 WHERE id='msg_a';
      INSERT INTO event VALUES('s',2,'session.message.content.updated.1','{\"messageID\":\"msg_a\"}');UPDATE event_sequence SET seq=2;
      UPDATE session_v2 SET revert='{\"messageID\":\"msg_a\"}';").unwrap();
    let edit = source::capture(&mut db, "s", Some(1)).unwrap().unwrap();
    assert_eq!(edit.messages[0].text, "Edited");
    assert_eq!(edit.state["visible_before"], 1);
    db.execute("UPDATE event_sequence SET seq=4", []).unwrap();
    let reconciled = source::capture(&mut db, "s", Some(2)).unwrap().unwrap();
    assert_eq!(reconciled.through, 4);
    assert_eq!(reconciled.messages[0].text, "Edited");
    db.execute("UPDATE event_sequence SET seq=1", []).unwrap();
    assert!(source::capture(&mut db, "s", Some(2)).is_err());
}

#[test]
fn a_replace_uploads_the_whole_projection_and_does_not_move_the_pointer_until_confirmed() {
    let dir = tempdir().unwrap();
    let mut db = fixture();
    let mut journal = Journal::open(&dir.path().join("j.sqlite")).unwrap();
    journal
        .stage(
            "s",
            source::capture(&mut db, "s", None).unwrap().unwrap(),
            true,
        )
        .unwrap();
    drain(&mut journal);
    assert_eq!(journal.checkpoint("s").unwrap().unwrap().cursor, 1);
    journal
        .stage_replace(
            "s",
            source::capture(&mut db, "s", None).unwrap().unwrap(),
            true,
        )
        .unwrap();
    let body = journal.pending().unwrap().unwrap();
    assert_eq!(body["kind"], "replace");
    assert_eq!(body["from"], 0);
    assert_eq!(body["delete_ids"].as_array().unwrap().len(), 0);
    assert!(body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["text"] == "Visible"));
    // The old pointer stays until the cloud confirms the replacement.
    assert_eq!(journal.checkpoint("s").unwrap().unwrap().cursor, 1);
    assert!(journal.cached("s").unwrap().is_empty());
    drain(&mut journal);
    assert_eq!(journal.checkpoint("s").unwrap().unwrap().cursor, 1);
    assert_eq!(journal.cached("s").unwrap().len(), 1);
}

#[test]
fn projection_text_matches_the_cloud_byte_for_byte() {
    let text = source::projection_text(
        &json!({"title":"T","archived":false,"deleted":false,"visible_before":null}),
        &[Message {
            id: "m1".into(),
            role: "user".into(),
            order: 1,
            created_at: 1,
            updated_at: 1,
            text: "hi".into(),
        }],
    );
    assert_eq!(
        text,
        "archived=false\ndeleted=false\ntitle=T\nvisible_before=\nm1\t1\tuser\thi"
    );
}

#[cfg(unix)]
#[test]
fn a_busy_lock_is_skipped_quietly_and_failures_name_their_stage() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("x.lock");
    let held = local_lock(&path).unwrap();
    assert!(try_local_lock(&path).unwrap().is_none());
    drop(held);
    assert!(try_local_lock(&path).unwrap().is_some());
    let error =
        anyhow::anyhow!("OpenCode database query timed out").context("runtime snapshot: discover");
    let chain = format!("{error:#}");
    assert_eq!(error_kind(&chain), "timeout");
    assert_eq!(runtime_stage(&chain), Some("discover"));
    assert_eq!(runtime_stage("something else"), None);
    assert_eq!(error_kind("database is locked"), "source_locked");
    assert_eq!(error_kind("bridge network request failed"), "network");
    assert_eq!(error_kind("bridge operation already running"), "busy");
    assert_eq!(
        error_kind("bridge HTTP 400 invalid_runtime_snapshot"),
        "protocol"
    );
    assert_eq!(
        http_failure("bridge HTTP 400 invalid_runtime_snapshot"),
        Some(" http=400 code=invalid_runtime_snapshot".into())
    );
    assert_eq!(
        http_failure("private path: bridge HTTP 400 invalid_runtime_snapshot"),
        None
    );
    assert_eq!(
        http_failure("bridge HTTP 400 /private/path"),
        Some(" http=400".into())
    );
}

#[test]
fn cursor_inventory_is_bounded_even_above_the_cloud_limit() {
    let pointers = (0..4973)
        .map(|i| (format!("ses_{i}"), i))
        .collect::<Vec<_>>();
    let chunks = pointers.chunks(CURSOR_BATCH_SIZE).collect::<Vec<_>>();
    assert_eq!(chunks.len(), 5);
    assert!(chunks.iter().all(|chunk| chunk.len() <= 1000));
    assert_eq!(
        chunks.into_iter().flatten().cloned().collect::<Vec<_>>(),
        pointers
    );
}

#[test]
fn fresh_history_does_not_hide_a_missing_or_stale_runtime_snapshot() {
    let dir = tempdir().unwrap();
    let database = dir.path().join("source.sqlite");
    std::fs::write(&database, b"").unwrap();
    let config = Config {
        version: 1,
        endpoint: "https://example.test".into(),
        device_id: "device".into(),
        database_epoch: "epoch".into(),
        inode: inode(&database).unwrap(),
        database,
        opencode_bin: "opencode".into(),
        keychain_service: "unused-test-service".into(),
        supervisor_state: None,
    };
    crate::fs_util::write_private_json(&dir.path().join("config.json"), &config).unwrap();
    let health = Health {
        last_pass_at: now_secs(),
        ..Health::default()
    };
    crate::fs_util::write_private_json(&dir.path().join("sync-health.json"), &health).unwrap();
    let missing = status(dir.path()).unwrap();
    assert_eq!(missing["stale"], false);
    assert_eq!(missing["runtime_stale"], true);
    assert_eq!(missing["runtime_age_seconds"], Value::Null);
    let stamp = dir.path().join("runtime-checked.json");
    std::fs::write(&stamp, b"{}").unwrap();
    assert_eq!(status(dir.path()).unwrap()["runtime_stale"], false);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(&stamp)
        .unwrap();
    file.set_times(
        std::fs::FileTimes::new()
            .set_modified(std::time::SystemTime::now() - Duration::from_secs(7200)),
    )
    .unwrap();
    let stale = status(dir.path()).unwrap();
    assert_eq!(stale["stale"], false);
    assert_eq!(stale["runtime_stale"], true);
    assert!(stale["runtime_age_seconds"].as_u64().unwrap() >= 7200);
}

#[test]
fn a_transport_failure_reports_its_curl_code_and_stays_a_network_error() {
    let chain = "bridge network request failed (curl 28)";
    assert_eq!(curl_code(chain), Some(28));
    assert_eq!(error_kind(chain), "network");
    assert_eq!(curl_code("bridge HTTP 503"), None);
}

#[test]
fn a_repeated_outage_prints_once_then_summarizes_and_reports_recovery() {
    let mut outages = std::collections::BTreeMap::new();
    assert_eq!(
        outage_failed(&mut outages, "sync", "network", 1000),
        Some((0, 0))
    );
    for second in [1010, 1100, 1299] {
        assert_eq!(outage_failed(&mut outages, "sync", "network", second), None);
    }
    // A different channel is tracked on its own.
    assert_eq!(
        outage_failed(&mut outages, "delivery", "network", 1050),
        Some((0, 0))
    );
    // A new kind prints at once, a repeat prints after five minutes.
    assert_eq!(
        outage_failed(&mut outages, "sync", "timeout", 1300),
        Some((300, 3))
    );
    assert_eq!(outage_failed(&mut outages, "sync", "timeout", 1400), None);
    assert_eq!(
        outage_failed(&mut outages, "sync", "timeout", 1600),
        Some((600, 1))
    );
    assert_eq!(outage_recovered(&mut outages, "sync", 1700), Some(700));
    assert_eq!(outage_recovered(&mut outages, "sync", 1701), None);
}

#[test]
fn a_wall_clock_that_outran_the_monotonic_clock_means_the_mac_slept() {
    let secs = Duration::from_secs;
    assert!(!slept_between(secs(5), secs(5)));
    assert!(!slept_between(secs(34), secs(5)));
    assert!(slept_between(secs(3000), secs(5)));
}

#[test]
fn the_projection_hash_ignores_the_cursor_and_notices_any_text_change() {
    let state = json!({"title":"T","archived":false,"deleted":false,"visible_before":null});
    let message = |text: &str| Message {
        id: "m1".into(),
        role: "user".into(),
        order: 1,
        created_at: 1,
        updated_at: 1,
        text: text.into(),
    };
    let same = source::projection_text(&state, &[message("hi")]);
    assert_eq!(same, source::projection_text(&state, &[message("hi")]));
    assert_ne!(same, source::projection_text(&state, &[message("hi!")]));
    let mut archived = state.clone();
    archived["archived"] = json!(true);
    assert_ne!(same, source::projection_text(&archived, &[message("hi")]));
}

#[test]
fn journal_retries_exact_batch_and_never_advances_cloud_cursor_without_ack() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("journal.sqlite");
    let mut db = fixture();
    let mut journal = Journal::open(&path).unwrap();
    journal
        .stage(
            "s",
            source::capture(&mut db, "s", None).unwrap().unwrap(),
            true,
        )
        .unwrap();
    let first = journal.pending().unwrap().unwrap();
    assert!(journal.checkpoint("s").unwrap().is_none());
    drop(journal);
    let mut journal = Journal::open(&path).unwrap();
    assert_eq!(journal.pending().unwrap().unwrap(), first);
    let mut bad = ack(&first);
    bad["through"] = json!(999);
    assert!(journal.ack(&bad).is_err());
    assert!(journal.pending().unwrap().is_some());
    drain(&mut journal);
    assert_eq!(journal.checkpoint("s").unwrap().unwrap().cursor, 1);
    assert_eq!(journal.cached("s").unwrap().len(), 1);
}

#[test]
fn invisible_events_do_not_upload_or_advance_cloud_ack_and_large_changes_chunk() {
    let dir = tempdir().unwrap();
    let mut journal = Journal::open(&dir.path().join("j.sqlite")).unwrap();
    let mut db = fixture();
    journal
        .stage(
            "s",
            source::capture(&mut db, "s", None).unwrap().unwrap(),
            true,
        )
        .unwrap();
    drain(&mut journal);
    let mut same = source::capture(&mut db, "s", None).unwrap().unwrap();
    same.through = 5;
    same.messages[0].updated_at = 999;
    assert!(!journal.stage("s", same, true).unwrap());
    assert!(journal.pending().unwrap().is_none());
    let checkpoint = journal.checkpoint("s").unwrap().unwrap();
    assert_eq!(checkpoint.cursor, 1);
    assert_eq!(checkpoint.observed, 5);
    let messages = (0..900)
        .map(|i| Message {
            id: format!("msg_{i}"),
            role: "assistant".into(),
            order: i,
            created_at: 1,
            updated_at: 1,
            text: "text".into(),
        })
        .collect::<Vec<_>>();
    let capture = Capture {
        through: 10,
        state: json!({"title":"Fixture","archived":false,"deleted":false,"visible_before":null}),
        ids: messages.iter().map(|m| m.id.clone()).collect(),
        messages,
        cwd: "/fixture".into(),
    };
    journal.stage("s", capture, true).unwrap();
    let body = journal.pending().unwrap().unwrap();
    assert_eq!(body["from"], 1);
    assert_eq!(body["complete"], false);
    journal.ack(&ack(&body)).unwrap();
    assert_eq!(journal.checkpoint("s").unwrap().unwrap().cursor, 1);
    drain(&mut journal);
    assert_eq!(journal.checkpoint("s").unwrap().unwrap().cursor, 10);
    assert_eq!(journal.cached("s").unwrap().len(), 900);
}

#[test]
fn journal_refuses_an_opencode_database_without_modifying_it() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("source.sqlite");
    let db = Connection::open(&path).unwrap();
    db.execute("CREATE TABLE session_v2(id TEXT)", []).unwrap();
    drop(db);
    assert!(Journal::open(&path).is_err());
    let db = Connection::open(&path).unwrap();
    let n: i64 = db
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
}

#[test]
fn credential_wrapper_cannot_read_or_write_subscription_items() {
    assert!(
        crate::usage::save_bridge_credential("Claude Code-credentials", &"x".repeat(43)).is_none()
    );
    assert!(crate::usage::read_bridge_credential("Claude Code-credentials").is_none());
    assert!(crate::usage::save_bridge_credential(
        "agentview-bridge-00000000000000000000000000000000",
        "bad\nsecret"
    )
    .is_none());
}

#[test]
fn split_parts_allow_only_text_and_resolve_revert_against_nontext_rows() {
    let mut db = fixture();
    db.execute_batch("CREATE TABLE session_part(message_id TEXT,ordinal INTEGER,type TEXT,data TEXT);
      INSERT INTO session_message VALUES('msg_split','s','assistant',2,2,2,'{}');
      INSERT INTO session_part VALUES('msg_split',0,'reasoning','{\"text\":\"PRIVATE_REASONING\"}'),('msg_split',1,'tool','{\"text\":\"PRIVATE_TOOL\"}'),('msg_split',2,'text','{\"text\":\"Split visible reply\"}');
      INSERT INTO session_message VALUES('msg_boundary','s','assistant',3,3,3,'{\"content\":[{\"type\":\"tool\",\"text\":\"PRIVATE\"}]}');
      UPDATE session_v2 SET revert='{\"messageID\":\"msg_boundary\"}';").unwrap();
    let capture = source::capture(&mut db, "s", None).unwrap().unwrap();
    assert_eq!(capture.messages.len(), 2);
    assert_eq!(capture.messages[1].text, "Split visible reply");
    assert_eq!(capture.state["visible_before"], 3);
    assert!(!serde_json::to_string(&capture.messages)
        .unwrap()
        .contains("PRIVATE"));
}

#[test]
fn legacy_sessions_are_included_once_with_text_only_and_edited_parts() {
    let mut db = fixture();
    db.execute_batch("CREATE TABLE session(id TEXT,title TEXT,directory TEXT,time_archived INTEGER,revert TEXT,time_updated INTEGER);
      CREATE TABLE message(id TEXT,session_id TEXT,time_created INTEGER,time_updated INTEGER,data TEXT);
      CREATE TABLE part(id TEXT,message_id TEXT,session_id TEXT,time_updated INTEGER,data TEXT);
      INSERT INTO session VALUES('legacy','Legacy','/fixture',NULL,NULL,10),('s','Duplicate','/fixture',NULL,NULL,10);
      INSERT INTO message VALUES('msg_old','legacy',1,1,'{\"role\":\"user\"}'),('msg_reply','legacy',2,2,'{\"role\":\"assistant\"}');
      INSERT INTO part VALUES('part1','msg_old','legacy',10,'{\"type\":\"text\",\"text\":\"Old user text\"}'),('part2','msg_reply','legacy',10,'{\"type\":\"reasoning\",\"text\":\"PRIVATE\"}'),('part3','msg_reply','legacy',10,'{\"type\":\"text\",\"text\":\"Legacy reply\"}'),('part4','msg_reply','legacy',10,'{\"type\":\"text\",\"text\":\"PRIVATE\",\"synthetic\":true}');").unwrap();
    assert_eq!(source::sessions(&db).unwrap(), vec!["s", "legacy"]);
    let capture = source::capture(&mut db, "legacy", None).unwrap().unwrap();
    assert_eq!(capture.through, 10);
    assert_eq!(capture.messages.len(), 2);
    assert_eq!(capture.messages[1].text, "Legacy reply");
    db.execute("UPDATE part SET data='{\"type\":\"text\",\"text\":\"Edited legacy reply\"}',time_updated=11 WHERE id='part3'",[]).unwrap();
    assert_eq!(
        source::capture(&mut db, "legacy", Some(10))
            .unwrap()
            .unwrap()
            .messages[1]
            .text,
        "Edited legacy reply"
    );
    db.execute(
        "UPDATE part SET data='{\"type\":\"text\",\"text\":\"\"}',time_updated=12 WHERE id='part3'",
        [],
    )
    .unwrap();
    let emptied = source::capture(&mut db, "legacy", Some(11))
        .unwrap()
        .unwrap();
    assert!(!emptied.ids.contains("msg_reply"));
    db.execute(
        "UPDATE session SET revert='{\"messageID\":\"msg_reply\"}' WHERE id='legacy'",
        [],
    )
    .unwrap();
    assert_eq!(
        source::capture(&mut db, "legacy", None)
            .unwrap()
            .unwrap()
            .state["visible_before"],
        1
    );
}

#[test]
#[ignore = "set AGENTVIEW_BRIDGE_SOURCE for a read-only full source projection audit; never uploads"]
fn real_source_projection_audit_without_upload() {
    let path = std::env::var("AGENTVIEW_BRIDGE_SOURCE").expect("set AGENTVIEW_BRIDGE_SOURCE");
    let mut db = source::open(Path::new(&path)).unwrap();
    let ids = source::sessions(&db).unwrap();
    let mut messages = 0usize;
    let mut bytes = 0usize;
    let mut largest = 0usize;
    for id in &ids {
        let capture = source::capture(&mut db, id, None)
            .unwrap_or_else(|error| panic!("source projection failed for {id}: {error}"));
        if let Some(capture) = capture {
            messages += capture.messages.len();
            bytes += capture.messages.iter().map(|m| m.text.len()).sum::<usize>();
            for message in capture.messages {
                largest = largest.max(serde_json::to_vec(&message).unwrap().len());
            }
        }
    }
    eprintln!("Read-only source audit: {} sessions, {messages} visible messages, {bytes} UTF-8 text bytes, largest encoded message {largest} bytes. No upload.",ids.len());
    assert!(
        largest <= 850_000,
        "a source message needs transport fragmentation before upload"
    );
}

#[test]
fn large_visible_paste_is_not_silently_dropped_or_truncated() {
    let text = "visible text ".repeat(57_000);
    let message = source::project(
        "long-message",
        "user",
        1,
        1,
        1,
        &json!({"text":text}).to_string(),
    )
    .unwrap()
    .unwrap();
    assert!(message.text.len() > 500_000);
    let dir = tempdir().unwrap();
    let mut journal = Journal::open(&dir.path().join("j.sqlite")).unwrap();
    journal.stage("s",Capture{through:1,state:json!({"title":"Large paste","archived":false,"deleted":false,"visible_before":null}),ids:[message.id.clone()].into_iter().collect(),messages:vec![message.clone()],cwd:"/fixture".into()},true).unwrap();
    assert_eq!(
        journal.pending().unwrap().unwrap()["messages"][0]["text"],
        message.text
    );
}

#[test]
fn health_treats_a_long_tool_as_running_and_silence_as_unknown() {
    let now = 1_700_000_000_000;
    let open = Facts {
        turn_started_at: Some(now - 3_600_000),
        last_progress_at: Some(now - 3_600_000),
        in_flight: Some("tool"),
    };
    assert_eq!(health_class("working", None, Some(&open), now), "running");
    assert_eq!(
        health_class("needs_you", Some("failed"), None, now),
        "failed"
    );
    assert_eq!(health_class("done", None, None, now), "idle");
    assert_eq!(health_class("working", None, None, now), "unknown");
    let quiet = Facts {
        turn_started_at: Some(now - 20 * 60_000),
        last_progress_at: Some(now - 11 * 60_000),
        in_flight: None,
    };
    assert_eq!(
        health_class("working", None, Some(&quiet), now),
        "potentially_stalled"
    );
    let recent = Facts {
        turn_started_at: Some(now - 30_000),
        last_progress_at: None,
        in_flight: None,
    };
    assert_eq!(health_class("working", None, Some(&recent), now), "running");
}

#[test]
fn progress_reads_an_open_tool_without_copying_message_text() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("source.sqlite");
    let db = Connection::open(path).unwrap();
    db.execute_batch(
        "CREATE TABLE session_v2(id TEXT, parent_id TEXT);
         CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
         INSERT INTO session_v2 VALUES('parent', NULL), ('child', 'parent');
         INSERT INTO session_message VALUES('u','parent','user',1,1700000000000,1700000000000,'{\"text\":\"PRIVATE\"}');
         INSERT INTO session_message VALUES('a','child','assistant',2,1700000001000,1700000002000,'{\"time\":{},\"content\":[{\"type\":\"tool\",\"name\":\"bash\",\"state\":{\"status\":\"running\"}}]}');",
    )
    .unwrap();
    let found = progress(&db, &["parent".into()], 1_700_000_030_000).unwrap();
    let row = &found["parent"];
    assert_eq!(row.health, "running");
    assert_eq!(row.in_flight, Some("tool"));
    assert!(!format!("{row:?}").contains("PRIVATE"));
}

#[test]
fn a_tool_left_open_in_an_earlier_turn_is_not_in_flight_now() {
    let dir = tempdir().unwrap();
    let db = Connection::open(dir.path().join("source.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE session_v2(id TEXT, parent_id TEXT);
         CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
         INSERT INTO session_v2 VALUES('s', NULL);
         INSERT INTO session_message VALUES('u1','s','user',1,1700000000000,1700000000000,'{}');
         INSERT INTO session_message VALUES('a1','s','assistant',2,1700000001000,1700000002000,'{\"time\":{},\"content\":[{\"type\":\"tool\",\"name\":\"bash\",\"state\":{\"status\":\"running\"}}]}');
         INSERT INTO session_message VALUES('u2','s','user',3,1700000100000,1700000100000,'{}');
         INSERT INTO session_message VALUES('a2','s','assistant',4,1700000101000,1700000102000,'{\"time\":{\"completed\":1},\"content\":[{\"type\":\"text\"}]}');",
    )
    .unwrap();
    let found = progress(&db, &["s".into()], 1_700_000_130_000).unwrap();
    assert_eq!(found["s"].in_flight, None);
    // The same tool in the current turn still counts.
    db.execute("UPDATE session_message SET seq=5 WHERE id='a1'", [])
        .unwrap();
    let found = progress(&db, &["s".into()], 1_700_000_130_000).unwrap();
    assert_eq!(found["s"].in_flight, Some("tool"));
}

#[test]
fn progress_comes_from_the_newest_messages_of_a_long_session() {
    let dir = tempdir().unwrap();
    let db = Connection::open(dir.path().join("source.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE session_v2(id TEXT, parent_id TEXT);
         CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
         INSERT INTO session_v2 VALUES('s', NULL);
         INSERT INTO session_message VALUES('u','s','user',1,1700000000000,1700000000000,'{}');",
    )
    .unwrap();
    for n in 2..=120i64 {
        db.execute(
            "INSERT INTO session_message VALUES(?1,'s','assistant',?2,?3,?3,'{\"time\":{\"completed\":1},\"content\":[]}')",
            rusqlite::params![format!("a{n}"), n, 1_700_000_000_000i64 + n * 1000],
        )
        .unwrap();
    }
    // A tool opened early in a long turn is not what this turn is doing now.
    db.execute(
        "UPDATE session_message SET data='{\"time\":{},\"content\":[{\"type\":\"tool\",\"name\":\"bash\",\"state\":{\"status\":\"running\"}}]}' WHERE id='a5'",
        [],
    )
    .unwrap();
    let found = progress(&db, &["s".into()], 1_700_000_000_000 + 121_000).unwrap();
    assert_eq!(found["s"].last_progress_at, Some(1_700_000_120_000));
    assert_eq!(found["s"].in_flight, None);
    assert_eq!(found["s"].health, "running");
}

#[test]
fn a_start_directory_must_be_a_real_folder_under_home() {
    let home = tempdir().unwrap();
    let project = home.path().join("Code/agentview");
    std::fs::create_dir_all(&project).unwrap();
    assert_eq!(
        allowed_directory(&project, home.path()).unwrap(),
        project.canonicalize().unwrap()
    );
    assert_eq!(
        allowed_directory(home.path(), home.path()).unwrap_err(),
        "not_allowed"
    );
    let ssh = home.path().join(".ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    assert_eq!(
        allowed_directory(&ssh, home.path()).unwrap_err(),
        "not_allowed"
    );
    #[cfg(unix)]
    {
        let outside = tempdir().unwrap();
        let link = home.path().join("Code/escape");
        std::os::unix::fs::symlink(outside.path(), &link).unwrap();
        assert_eq!(
            allowed_directory(&link, home.path()).unwrap_err(),
            "not_allowed"
        );
    }
    assert_eq!(
        allowed_directory(std::path::Path::new("relative"), home.path()).unwrap_err(),
        "not_a_directory"
    );
}

#[test]
fn a_start_claim_is_not_launched_twice() {
    let dir = tempdir().unwrap();
    let journal = Journal::open(&dir.path().join("j.sqlite")).unwrap();
    assert_eq!(
        super::start::claim(&journal.db, "op1", "{}").unwrap(),
        super::start::Claim::Launch
    );
    assert_eq!(
        super::start::claim(&journal.db, "op1", "{}").unwrap(),
        super::start::Claim::Uncertain
    );
    super::start::record(&journal.db, "op1", "ses_real", true).unwrap();
    assert_eq!(
        super::start::claim(&journal.db, "op1", "{}").unwrap(),
        super::start::Claim::Resume {
            session_id: "ses_real".into(),
            prompt_accepted: true
        }
    );
}

#[test]
fn history_syncs_on_demand_and_once_a_day() {
    let secs = Duration::from_secs;
    let day = 24 * 3600;
    // Idle: once after a start, then daily.
    assert!(sync_due(false, None, None));
    assert!(!sync_due(false, Some(secs(900)), None));
    assert!(!sync_due(false, Some(secs(day - 1)), None));
    assert!(sync_due(false, Some(secs(day)), None));
    // A phone read syncs at once, however recent the backfill.
    assert!(sync_due(true, Some(secs(1)), None));
    // A refusing database is retried hourly while idle and every 15 s in use.
    assert!(!sync_due(false, None, Some(secs(3599))));
    assert!(sync_due(false, None, Some(secs(3600))));
    assert!(!sync_due(true, None, Some(secs(14))));
    assert!(sync_due(true, None, Some(secs(15))));
    // Active reads need a check at least every few seconds to stay under the
    // five-second history window the Worker accepts.
    assert!(ACTIVE_SYNC_PAUSE < Duration::from_secs(5) / 2 + Duration::from_millis(1));
    // The Worker alerts when an idle Mac publishes no status for 20 minutes.
    assert!(IDLE_PUBLISH_INTERVAL < secs(20 * 60));
}

/// Not part of the normal run. Times the runtime snapshot against the paired Mac's
/// real OpenCode state; it reads only and uploads nothing:
///   AGENTVIEW_PERF_LOG=/tmp/runtime-spans.log AGENTVIEW_BRIDGE_STATE=~/.local/state/agentview/bridge \
///     cargo test --release profile_real_runtime_snapshot -- --ignored --nocapture
#[test]
#[ignore = "profiles the real paired Mac; reads only"]
fn profile_real_runtime_snapshot() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("AGENTVIEW_BRIDGE_STATE").expect("set AGENTVIEW_BRIDGE_STATE"),
    );
    let config = load(&dir).unwrap();
    for round in 0..3 {
        let started = std::time::Instant::now();
        let snapshot = runtime::snapshot(&config).unwrap();
        let bytes = serde_json::to_vec(&snapshot).unwrap().len();
        eprintln!(
            "round {round}: {} ms, {} statuses, {bytes} bytes, partial={}, truncated={}",
            started.elapsed().as_millis(),
            snapshot.statuses.len(),
            snapshot.partial,
            snapshot.truncated
        );
    }
}

#[test]
fn bulk_scan_skips_only_native_sessions_whose_watermark_is_unchanged() {
    let dir = tempdir().unwrap();
    let db = Connection::open(dir.path().join("source.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE session_v2(id TEXT);
         CREATE TABLE event_sequence(aggregate_id TEXT, seq INTEGER);
         INSERT INTO session_v2 VALUES('same'),('moved'),('held'),('no_events'),('was_v1');
         INSERT INTO event_sequence VALUES('same',7),('moved',9),('held',3),('was_v1',2);",
    )
    .unwrap();
    let marks = vec![
        ("same".to_string(), 7, true),
        ("moved".to_string(), 8, true),
        ("held".to_string(), 3, true),
        ("no_events".to_string(), 0, true),
        ("was_v1".to_string(), 2, false),
        ("deleted_from_source".to_string(), 4, true),
    ];
    let held = BTreeSet::from(["held".to_string()]);
    let unchanged = source::unchanged_native(&db, &marks, &held).unwrap();
    // A session with no events yet has watermark 0, as `watermark` reports it.
    assert_eq!(
        unchanged.into_iter().collect::<Vec<_>>(),
        vec!["no_events".to_string(), "same".to_string()]
    );
}

/// Not part of the normal run. For every session that is working or needs the
/// owner, plus the newest finished ones, compares the one-session probe with the
/// whole snapshot's row and prints how long each takes. Sessions change while it
/// runs, so a difference only counts if it survives a second snapshot. Reads only.
///   AGENTVIEW_BRIDGE_STATE=~/.local/state/agentview/bridge cargo test --release \
///     probe_status_matches -- --ignored --nocapture
#[test]
#[ignore = "profiles the real paired Mac; reads only"]
fn probe_status_matches_the_snapshot_row_on_the_real_store() {
    let dir = std::path::PathBuf::from(std::env::var_os("AGENTVIEW_BRIDGE_STATE").unwrap());
    let config = load(&dir).unwrap();
    let mut snapshot_ms = Vec::new();
    let mut snapshot = None;
    for _ in 0..3 {
        let started = std::time::Instant::now();
        snapshot = Some(runtime::snapshot(&config).unwrap());
        snapshot_ms.push(started.elapsed().as_millis());
    }
    let snapshot = snapshot.unwrap();
    println!(
        "snapshot ms (cold, then warm): {snapshot_ms:?}, {} statuses",
        snapshot.statuses.len()
    );
    let mut chosen: Vec<_> = snapshot
        .statuses
        .iter()
        .filter(|s| s.top_level && s.status != contract::Status::Done)
        .take(20)
        .collect();
    let busy = chosen.len();
    chosen.extend(
        snapshot
            .statuses
            .iter()
            .filter(|s| s.top_level && s.status == contract::Status::Done)
            .take(10),
    );
    let same = |p: &contract::RuntimeStatus, row: &contract::RuntimeStatus| {
        p.status == row.status
            && p.reason == row.reason
            && p.can_message == row.can_message
            && p.last_user_message_id == row.last_user_message_id
            && p.directory == row.directory
            && p.top_level == row.top_level
            && p.attention_assessed == row.attention_assessed
            && p.completion == row.completion
            && p.health == row.health
    };
    let (mut total_ms, mut worst_ms, mut first_round) = (0u128, 0u128, Vec::new());
    for row in &chosen {
        let started = std::time::Instant::now();
        let probed = runtime::session_status(&config, &row.session_id).unwrap();
        let ms = started.elapsed().as_millis();
        total_ms += ms;
        worst_ms = worst_ms.max(ms);
        if !probed.as_ref().is_some_and(|p| same(p, row)) {
            first_round.push((row.session_id.clone(), probed, (*row).clone()));
        }
    }
    println!(
        "{} sessions ({busy} not done): probe avg {} ms, worst {worst_ms} ms; {} differ from the first snapshot",
        chosen.len(),
        total_ms / chosen.len().max(1) as u128,
        first_round.len()
    );
    let again = runtime::snapshot(&config).unwrap();
    let mut persistent = 0;
    for (id, first, row) in &first_round {
        let now_probe = runtime::session_status(&config, id).unwrap();
        let now_row = again.statuses.iter().find(|s| &s.session_id == id);
        let ok = matches!((&now_probe, now_row), (Some(p), Some(r)) if same(p, r));
        if !ok {
            persistent += 1;
        }
        println!(
            "{id}: first snapshot {:?}/{:?}, first probe {:?}, now snapshot {:?}, now probe {:?} -> {}",
            row.status,
            row.health,
            first.as_ref().map(|p| (&p.status, &p.health)),
            now_row.map(|r| (&r.status, &r.health)),
            now_probe.as_ref().map(|p| (&p.status, &p.health)),
            if ok { "agrees now" } else { "STILL DIFFERS" }
        );
    }
    assert_eq!(
        persistent, 0,
        "probe and snapshot disagree on a stable session"
    );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn owner_runtime_ignores_repeated_fresh_desktop_snapshots() {
    use std::os::unix::fs::PermissionsExt;
    // Isolate HOME and XDG for every registry and for the synthetic supervisor.
    const CHILD: &str = "AGENTVIEW_TEST_OWNER_RUNTIME_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let home = tempdir().unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "bridge::tests::owner_runtime_ignores_repeated_fresh_desktop_snapshots",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("HOME", home.path())
            .env("XDG_STATE_HOME", home.path().join("state"))
            .env("XDG_CONFIG_HOME", home.path().join("config"))
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "{}{}",
            String::from_utf8_lossy(&child.stdout),
            String::from_utf8_lossy(&child.stderr)
        );
        assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"));
        return;
    }
    let home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let state = home.join("state/agentview");
    let desktop = state.join("dashboard-snapshots");
    let supervisor = state.join("opencode");
    std::fs::create_dir_all(&desktop).unwrap();
    std::fs::create_dir(&supervisor).unwrap();
    std::fs::set_permissions(&state, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::set_permissions(&supervisor, std::fs::Permissions::from_mode(0o700)).unwrap();
    std::fs::write(state.join("work-view.json"), r#"{"work_only":true}"#).unwrap();
    std::fs::write(
        desktop.join("list-preferences"),
        r#"["never-match-private",false]"#,
    )
    .unwrap();
    let registry = crate::hidden::HiddenSessions::load_default().unwrap();
    registry.hide_id("opencode:host:ses_hidden_canary").unwrap();
    let db = home.join("source.sqlite");
    fixture()
        .execute("VACUUM INTO ?1", [db.to_str().unwrap()])
        .unwrap();
    let executable = home.join("fake-opencode");
    let private = PathBuf::from("/Users/fixture/private-project");
    let paired_db = Connection::open(&db).unwrap();
    for (id, archived) in [
        ("ses_private", None),
        ("ses_hidden_canary", None),
        ("ses_archived_canary", Some(1)),
    ] {
        paired_db
            .execute(
                "INSERT INTO session_v2 VALUES(?1,?1,?2,?3,NULL)",
                rusqlite::params![id, private.to_str(), archived],
            )
            .unwrap();
    }
    drop(paired_db);
    let rows = ["ses_private", "ses_hidden_canary", "ses_archived_canary", "ses_unpaired_canary"].map(|id| {
        json!({"id":id,"title":id,"updated":123,"created":1,"projectId":"global","directory":private}).to_string()
    });
    std::fs::write(
        &executable,
        format!(
            "#!/bin/sh\n[ \"$1\" = db ] || exit 1\ncat <<'ROWS'\nrecord\n{}\nROWS\n",
            rows.join("\n")
        ),
    )
    .unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o700)).unwrap();
    let config = Config {
        version: 1,
        endpoint: "https://unused.invalid".into(),
        device_id: "test".into(),
        database_epoch: "test".into(),
        database: db,
        opencode_bin: executable.to_string_lossy().into_owned(),
        keychain_service: "unused".into(),
        inode: 0,
        supervisor_state: None,
    };
    let mut legacy: Value =
        serde_json::from_str(include_str!("../../bridge/test/fixtures/dashboard.json")).unwrap();
    for n in 0..3 {
        legacy["captured_at"] = json!(crate::dashboard_snapshot::now_ms());
        legacy["terminal_title"] = json!(format!("desktop-only-canary-{n}"));
        std::fs::write(desktop.join("12345.json"), legacy.to_string()).unwrap();
        assert_eq!(
            crate::dashboard_snapshot::latest().unwrap().terminal_title,
            format!("desktop-only-canary-{n}")
        );
        let snapshot = runtime::snapshot(&config).unwrap();
        assert!(snapshot.dashboard.is_none());
        assert!(snapshot.snapshot_trace.is_none());
        if n == 0 {
            assert!(
                snapshot.owner_view.is_none(),
                "no desktop fallback before native source is available"
            );
            crate::opencode_supervisor::start_test_server(&supervisor, &[], |path| {
                if path.starts_with("/global/health") {
                    json!({"healthy":true})
                } else {
                    json!([])
                }
            })
            .unwrap();
            continue;
        }
        let view = snapshot.owner_view.unwrap();
        assert_eq!(view.scope, contract::OwnerScope::PairedOwner);
        assert_eq!(view.version, 1);
        assert_eq!(
            view.sessions.len(),
            1,
            "hidden, archived, and unpaired rows stay out"
        );
        assert_eq!(view.sessions[0].session_id, "ses_private");
        assert_eq!(view.sessions[0].directory, private.to_string_lossy());
        let encoded = serde_json::to_string(&view).unwrap();
        for desktop_field in [
            "terminal_title",
            "dashboard_id",
            "never-match-private",
            "desktop-only-canary",
        ] {
            assert!(!encoded.contains(desktop_field));
        }
    }
}
