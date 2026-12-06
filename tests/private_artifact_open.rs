#![cfg(target_os = "macos")]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

#[test]
fn wrapper_classifies_origin_not_artifact_path_and_defers_private_opens() {
    let fixture = tempfile::tempdir().unwrap();
    let work = fixture.path().join("work");
    let private = fixture.path().join("private");
    fs::create_dir(&work).unwrap();
    fs::create_dir(&private).unwrap();
    let config = fixture.path().join("config");
    let state = fixture.path().join("state");
    fs::create_dir_all(config.join("agentview")).unwrap();
    fs::write(
        config.join("agentview/work-roots.json"),
        serde_json::json!({"roots": [&work]}).to_string(),
    )
    .unwrap();
    let db_path = fixture.path().join("history.db");
    let db = rusqlite::Connection::open(&db_path).unwrap();
    db.execute_batch("CREATE TABLE session_v2 (id TEXT PRIMARY KEY, directory TEXT NOT NULL);")
        .unwrap();
    for (id, directory) in [("ses_work", &work), ("ses_private", &private)] {
        db.execute(
            "INSERT INTO session_v2 VALUES (?1, ?2)",
            [id, directory.to_str().unwrap()],
        )
        .unwrap();
    }
    let opencode = fixture.path().join("opencode");
    fs::write(
        &opencode,
        r#"#!/bin/sh
[ "$1 $2 $3" = 'debug paths db' ] || exit 2
echo "$FIXTURE_DB"
"#,
    )
    .unwrap();
    fs::set_permissions(&opencode, fs::Permissions::from_mode(0o700)).unwrap();

    let cli = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_betteragentview"));
        command
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_STATE_HOME", &state)
            .env("XDG_CACHE_HOME", fixture.path().join("cache"))
            .env("FIXTURE_DB", &db_path)
            .args(["--opencode-bin", opencode.to_str().unwrap()]);
        command
    };
    assert!(cli()
        .args(["view", "work"])
        .output()
        .unwrap()
        .status
        .success());
    // A shared output folder need not be under either project's directory.
    let artifact = fixture.path().join("example #1.html");
    fs::write(&artifact, "synthetic").unwrap();
    let open = |session, target: &str| {
        cli()
            .env("OPENCODE_SESSION_ID", session)
            .args(["open-artifact", "--", target])
            .output()
            .unwrap()
    };
    let route = |session, target| {
        let output = open(session, target);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let registry = state.join("agentview/private-artifacts.json");
    let artifact = artifact.to_str().unwrap();
    let app = "http://127.0.0.1:8765/dashboard?view=cards#next";
    assert_eq!(route("ses_work", artifact), "work");
    assert_eq!(route("ses_work", app), "work");
    assert!(!registry.exists());
    assert!(!open("ses_unknown", artifact).status.success());
    assert!(!open("ses_private", "https://localhost.example/")
        .status
        .success());
    assert!(!registry.exists());
    assert_eq!(route("ses_private", artifact), "private");
    assert_eq!(route("ses_private", app), "private");
    let entries: serde_json::Value = serde_json::from_slice(&fs::read(registry).unwrap()).unwrap();
    assert_eq!(entries[0]["session"], "ses_private");
    assert!(entries[0]["tab"].is_null());
    assert!(entries[0]["url"]
        .as_str()
        .unwrap()
        .ends_with("example%20%231.html"));
    assert_eq!(entries[1]["url"], app);
    assert!(entries[1]["tab"].is_null());
}
