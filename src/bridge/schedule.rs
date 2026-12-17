//! Native adapter to the owner's single wake-later backend.
use super::{contract, source, Config};
use anyhow::{bail, Context, Result};
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const HELPER: &str = include_str!("../../scripts/bridge-schedule.py");

#[derive(Debug)]
struct Rejected;
impl std::fmt::Display for Rejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("schedule request rejected")
    }
}
impl std::error::Error for Rejected {}
pub(super) fn terminal(error: &anyhow::Error) -> bool {
    error.downcast_ref::<Rejected>().is_some()
}

fn source_directory(config: &Config, target: &str, active: bool) -> Result<String> {
    let id = target
        .strip_prefix("opencode:host:")
        .filter(|id| id.starts_with("ses_") && id.len() > 4)
        .filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .ok_or(Rejected)?;
    if super::inode(&config.database)? != config.inode {
        bail!("source database replaced");
    }
    let db = source::open(&config.database)?;
    // Never use dashboard/session fallbacks for scheduling a durable message.
    let record: Option<(Option<String>, Option<i64>)> = db
        .query_row(
            "SELECT directory,time_archived FROM session_v2 WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (directory, archived) = record.ok_or(Rejected)?;
    let directory = directory.unwrap_or_default();
    if active
        && (archived.is_some()
            || !Path::new(&directory).is_absolute()
            || !Path::new(&directory).is_dir())
    {
        return Err(Rejected.into());
    }
    Ok(directory)
}

fn invoke(payload: &Value, home: Option<&Path>) -> Result<Value> {
    let mut command = Command::new("python3");
    command.args(["-I", "-B", "-c", HELPER]);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(home) = home {
        command
            .env("HOME", home)
            .env("XDG_STATE_HOME", home.join(".local/state"));
    }
    let input = serde_json::to_vec(payload)?;
    let mut child = command.spawn().context("schedule backend unavailable")?;
    let mut stdin = child.stdin.take().context("schedule input unavailable")?;
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let mut stdout = child.stdout.take().context("schedule output unavailable")?;
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).map(|_| bytes)
    });
    let deadline = Instant::now() + Duration::from_secs(12);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                let _ = reader.join();
                return Err(error.into());
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let _ = writer.join();
            let _ = reader.join();
            bail!("schedule backend timed out");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("schedule input unavailable"))??;
    let output = reader
        .join()
        .map_err(|_| anyhow::anyhow!("schedule output unavailable"))??;
    let value: Value = serde_json::from_slice(&output)?;
    if !status.success() || value.get("error").is_some() {
        // Backend errors can contain local paths/text; do not upload or log them.
        if value["terminal"] == true {
            return Err(Rejected.into());
        }
        bail!("schedule backend unavailable");
    }
    Ok(value)
}

pub(super) fn execute(config: &Config, lease: &contract::VisibilityLease) -> Result<Value> {
    let request = serde_json::to_value(lease)?
        .get("schedule")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or(Rejected)?;
    let active = !matches!(request["kind"].as_str(), Some("cancel" | "keep"));
    let (repo, replay_only) = match source_directory(config, &lease.session_id, active) {
        Ok(repo) => (repo, false),
        // A crash can leave a committed backend receipt before the local ACK.
        // Archiving/removing the checkout afterward must not misreport that
        // committed operation as failed. This fallback can only read a receipt.
        Err(error) if terminal(&error) => (String::new(), true),
        Err(error) => return Err(error),
    };
    invoke(
        &json!({"session_id": lease.session_id, "operation_id": lease.operation_id, "expires_at": lease.expires_at,
                   "repo": repo, "replay_only":replay_only, "schedule": request}),
        None,
    )
}

/// Only wake-later reminder records are read; no other provider inventory.
pub(super) fn schedule_snapshot(payload: &Value) -> Value {
    let mut ids = std::collections::BTreeSet::new();
    if let Some(rows) = payload["owner_view"]["sessions"].as_array() {
        for row in rows {
            if let Some(id) = row["id"].as_str() {
                if id.starts_with("opencode:host:ses_") {
                    ids.insert(id.to_owned());
                }
            }
        }
    }
    // Native statuses are also bounded and cover a connector with no owner_view.
    if payload["owner_view"]["sessions"].as_array().is_none() {
        if let Some(rows) = payload["statuses"].as_array() {
            for row in rows {
                if let Some(id) = row["session_id"].as_str() {
                    ids.insert(if id.starts_with("ses_") {
                        format!("opencode:host:{id}")
                    } else {
                        id.to_owned()
                    });
                }
            }
        }
    }
    invoke(&json!({"action":"summary", "session_ids":ids}), None).unwrap_or_else(|_| {
        json!({"captured_at": super::delivery_now().unwrap_or(0), "available": false,
               "reminders": [], "partial": false, "error": "scheduling backend unavailable"})
    })
}

fn reminder_pages(snapshot: &Value) -> Result<Vec<Value>> {
    let rows = snapshot["reminders"]
        .as_array()
        .context("reminders unavailable")?;
    let capture = super::hash(&json!(rows));
    let captured_at = snapshot["captured_at"]
        .as_i64()
        .context("capture time unavailable")?;
    let mut groups: Vec<Vec<Value>> = Vec::new();
    let mut group = Vec::new();
    for row in rows {
        group.push(row.clone());
        let candidate = json!({"capture_id":capture,"captured_at":captured_at,"page":groups.len(),
            "complete":false,"reminders":group});
        if group.len() > 100 || serde_json::to_vec(&candidate)?.len() > 90_000 {
            let last = group.pop().unwrap();
            if group.is_empty() {
                bail!("reminder exceeds page budget");
            }
            groups.push(std::mem::take(&mut group));
            group.push(last);
        }
    }
    if !group.is_empty() || groups.is_empty() {
        groups.push(group);
    }
    if groups.len() > 100_001 {
        bail!("reminder capture exceeds page index budget");
    }
    let count = groups.len();
    let mut pages = Vec::with_capacity(count);
    for (page, reminders) in groups.into_iter().enumerate() {
        let value = json!({"capture_id":capture,"captured_at":captured_at,"page":page,
            "complete":page + 1 == count,"reminders":reminders});
        if serde_json::to_vec(&value)?.len() > 90_000 {
            bail!("reminder exceeds page budget");
        }
        pages.push(value);
    }
    Ok(pages)
}

fn publish_pages(
    dir: &Path,
    snapshot: &Value,
    mut send: impl FnMut(&Value) -> Result<()>,
) -> Result<()> {
    if snapshot["available"] != true {
        return Ok(());
    }
    let mut pages = reminder_pages(snapshot)?;
    let stamp = dir.join("reminders-upload.json");
    let saved: Value = std::fs::read(&stamp)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(Value::Null);
    let same = saved["capture_id"] == pages[0]["capture_id"];
    let heartbeat = same && saved["complete"] == true;
    let mut next = if heartbeat {
        pages.len() - 1
    } else if same {
        saved["next_page"].as_u64().unwrap_or(0) as usize
    } else {
        0
    };
    if !heartbeat && same {
        if let Some(at) = saved["captured_at"].as_i64() {
            for page in &mut pages {
                page["captured_at"] = json!(at);
            }
        }
    }
    if next >= pages.len() {
        next = 0;
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut reset = false;
    while next < pages.len() {
        if let Err(error) = send(&pages[next]) {
            // Cloud state may have been lost after a local completion stamp,
            // or a staged upload ACK may have been lost. Restart exactly once.
            if !reset
                && next > 0
                && matches!(
                    error.to_string().as_str(),
                    "bridge HTTP 409 reminder_page_gap" | "bridge HTTP 409 reminder_page_conflict"
                )
            {
                reset = true;
                next = 0;
                continue;
            }
            return Err(error);
        }
        let complete = next + 1 == pages.len();
        crate::fs_util::write_private_json(
            &stamp,
            &json!({
                "capture_id":pages[next]["capture_id"],"captured_at":pages[next]["captured_at"],
                "next_page":next + 1,"complete":complete
            }),
        )?;
        next += 1;
        if !complete && Instant::now() >= deadline {
            break;
        }
    }
    Ok(())
}

static PUBLISHING: AtomicBool = AtomicBool::new(false);

pub(super) fn wait_optional() {
    let deadline = Instant::now() + Duration::from_secs(45);
    while PUBLISHING.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// At most one optional metadata worker. Never holds the core runtime lock or
/// propagates metadata failures as a failed runtime publication.
pub(super) fn publish_optional(dir: &Path, config: &Config, credential: &str) {
    if PUBLISHING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    let dir = dir.to_path_buf();
    let config = config.clone();
    let credential = credential.to_owned();
    let spawned = std::thread::Builder::new()
        .name("bridge-reminders".into())
        .spawn(move || {
            struct Finished;
            impl Drop for Finished {
                fn drop(&mut self) {
                    PUBLISHING.store(false, Ordering::Release);
                }
            }
            let _finished = Finished;
            let result = (|| -> Result<()> {
                let Some(_lock) = super::try_local_lock(&dir.join("reminders-publish.lock"))?
                else {
                    return Ok(());
                };
                let snapshot = invoke(&json!({"action":"snapshot_all"}), None)?;
                publish_pages(&dir, &snapshot, |page| {
                    super::http::request::<contract::OkResponse>(
                        &config.endpoint,
                        contract::ROUTE_REMINDER_PAGE,
                        Some(&credential),
                        Some(page),
                        10,
                    )
                    .map(|_| ())
                })
            })();
            if result.is_err() {
                eprintln!("bridge reminders metadata unavailable");
            }
        });
    if spawned.is_err() {
        PUBLISHING.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn page_fixture(count: usize) -> Value {
        json!({"available":true,"captured_at":1234,"reminders":(0..count).map(|i| json!({
            "reminder_id":format!("wl_{i}"),"session_id":"opencode:host:ses_native",
            "due_at":"2099-01-01T00:00:00+00:00","text":"\u{1}".repeat(10000),
            "text_truncated":true,"status":"pending","deferred":true,"deferred_at_ms":123
        })).collect::<Vec<_>>()})
    }

    #[test]
    fn reminder_pages_are_uncapped_stable_and_within_wire_byte_budgets() {
        let snapshot = page_fixture(1102);
        let pages = reminder_pages(&snapshot).unwrap();
        assert_eq!(
            pages
                .iter()
                .map(|p| p["reminders"].as_array().unwrap().len())
                .sum::<usize>(),
            1102
        );
        assert!(pages
            .iter()
            .all(|p| serde_json::to_vec(p).unwrap().len() <= 90_000));
        assert!(pages
            .iter()
            .all(|p| p["reminders"].as_array().unwrap().len() <= 100));
        assert_eq!(pages.last().unwrap()["complete"], true);
        let mut later = snapshot.clone();
        later["captured_at"] = json!(9999);
        assert_eq!(
            pages[0]["capture_id"],
            reminder_pages(&later).unwrap()[0]["capture_id"]
        );
        let empty =
            reminder_pages(&json!({"available":true,"captured_at":0,"reminders":[]})).unwrap();
        assert_eq!(empty.len(), 1);
        assert_eq!(empty[0]["complete"], true);
    }

    #[test]
    fn reminder_page_upload_resumes_then_heartbeats_and_recovers_lost_cloud_stage() {
        let temp = tempdir().unwrap();
        let mut snapshot = page_fixture(3);
        let mut sent = Vec::new();
        assert!(publish_pages(temp.path(), &snapshot, |page| {
            sent.push(page["page"].as_u64().unwrap());
            if sent.len() == 2 {
                bail!("fixture network outage");
            }
            Ok(())
        })
        .is_err());
        assert_eq!(sent, vec![0, 1]);
        snapshot["captured_at"] = json!(4321);
        sent.clear();
        publish_pages(temp.path(), &snapshot, |page| {
            assert_eq!(page["captured_at"], 1234);
            sent.push(page["page"].as_u64().unwrap());
            Ok(())
        })
        .unwrap();
        assert_eq!(sent, vec![1, 2]);
        sent.clear();
        publish_pages(temp.path(), &snapshot, |page| {
            assert_eq!(page["captured_at"], 4321);
            sent.push(page["page"].as_u64().unwrap());
            Ok(())
        })
        .unwrap();
        assert_eq!(sent, vec![2]);
        sent.clear();
        publish_pages(temp.path(), &snapshot, |page| {
            sent.push(page["page"].as_u64().unwrap());
            if sent.len() == 1 {
                bail!("bridge HTTP 409 reminder_page_gap");
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(sent, vec![2, 0, 1, 2]);
    }

    #[test]
    fn schedule_transient_failures_do_not_ack_or_persist_terminal_outcome() {
        let temp = tempdir().unwrap();
        let journal = super::super::Journal::open(&temp.path().join("journal.sqlite")).unwrap();
        let body = json!({"session_id":"opencode:host:ses_native","operation_id":"test_retry",
            "message_id":"test_message","expires_at":9999999999999i64,"action":"schedule",
            "schedule":{"kind":"keep"}});
        journal
            .db
            .execute(
                "INSERT INTO delivery(operation_id,body) VALUES ('test_retry',?1)",
                [body.to_string()],
            )
            .unwrap();
        assert!(
            super::super::schedule_delivery_with(&journal, body.clone(), |_| {
                bail!("fixture backend lock or post-commit sync failure")
            })
            .is_err()
        );
        let recorded: String = journal
            .db
            .query_row("SELECT body FROM delivery", [], |row| row.get(0))
            .unwrap();
        assert!(serde_json::from_str::<Value>(&recorded)
            .unwrap()
            .get("registry_outcome")
            .is_none());
        assert_eq!(
            super::super::schedule_delivery_with(&journal, body.clone(), |_| {
                Ok(json!({"replayed":true}))
            })
            .unwrap(),
            contract::AckStatus::Accepted
        );
        assert_eq!(
            super::super::schedule_delivery_with(&journal, body, |_| { Err(Rejected.into()) })
                .unwrap(),
            contract::AckStatus::Failed
        );
    }

    #[cfg(unix)]
    #[test]
    fn schedule_helper_uses_isolated_home_and_replays_after_keep() {
        let temp = tempdir().unwrap();
        let scripts = temp.path().join(".claude/scripts");
        std::fs::create_dir_all(&scripts).unwrap();
        std::fs::write(scripts.join("wake-later.py"), r#"
import datetime
import pathlib
STATE = pathlib.Path.home() / ".local/state/wake-later"
STORE = STATE / "reminders.json"
def now():
    return datetime.datetime.now(datetime.timezone.utc)
def sync_holds(rows):
    for row in rows:
        assert all(k in row for k in ("id","session","repo","due","text","status","created","attempts"))
    (STATE / "synced").write_text(str(len(rows)))
"#).unwrap();
        let snooze = json!({"session_id":"opencode:host:ses_native","operation_id":"create",
            "repo":temp.path(), "schedule":{"kind":"snooze","duration_seconds":3600,"text":"Fixture only"}});
        let first = invoke(&snooze, Some(temp.path())).unwrap();
        assert_eq!(first["deferred"], true);
        let keep = json!({"session_id":"opencode:host:ses_native","operation_id":"keep",
            "repo":temp.path(), "schedule":{"kind":"keep"}});
        invoke(&keep, Some(temp.path())).unwrap();
        let replay = invoke(&snooze, Some(temp.path())).unwrap();
        assert_eq!(replay["replayed"], true);
        let snapshot = invoke(&json!({"action":"snapshot"}), Some(temp.path())).unwrap();
        assert_eq!(snapshot["reminders"].as_array().unwrap().len(), 1);
        assert_eq!(snapshot["reminders"][0]["deferred"], false);
        assert_eq!(snapshot["reminders"][0]["due_at"], first["due_at"]);
        assert!(temp.path().join(".local/state/wake-later/synced").exists());
    }

    #[test]
    fn schedule_source_requires_exact_live_session_in_paired_database() {
        let temp = tempdir().unwrap();
        let database = temp.path().join("source.sqlite");
        let db = rusqlite::Connection::open(&database).unwrap();
        db.execute_batch("CREATE TABLE session_v2(id TEXT, directory TEXT, time_archived INTEGER);
            CREATE TABLE session_message(id TEXT); CREATE TABLE event_sequence(id TEXT); CREATE TABLE event(id TEXT);").unwrap();
        db.execute(
            "INSERT INTO session_v2 VALUES ('ses_native',?1,NULL)",
            [temp.path().to_str().unwrap()],
        )
        .unwrap();
        let config = Config {
            version: 1,
            endpoint: String::new(),
            device_id: String::new(),
            database_epoch: String::new(),
            database: database.clone(),
            opencode_bin: String::new(),
            keychain_service: String::new(),
            inode: super::super::inode(&database).unwrap(),
            supervisor_state: None,
        };
        assert_eq!(
            source_directory(&config, "opencode:host:ses_native", true).unwrap(),
            temp.path().to_str().unwrap()
        );
        for target in [
            "ses_native",
            "opencode:remote:ses_native",
            "claude:host:ses_native",
            "opencode:host:ses_missing",
            "opencode:host:ses_native/extra",
        ] {
            assert!(source_directory(&config, target, true).is_err(), "{target}");
        }
        db.execute("UPDATE session_v2 SET time_archived=1", [])
            .unwrap();
        assert!(source_directory(&config, "opencode:host:ses_native", true).is_err());
        assert!(source_directory(&config, "opencode:host:ses_native", false).is_ok());
        db.execute(
            "UPDATE session_v2 SET time_archived=NULL,directory='/nonexistent-bridge-directory'",
            [],
        )
        .unwrap();
        assert!(source_directory(&config, "opencode:host:ses_native", true).is_err());
        assert!(source_directory(&config, "opencode:host:ses_native", false).is_ok());
    }
}
