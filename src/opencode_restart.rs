//! Planned V2 restarts are owned by OpenCode's managed-service protocol.
//! BAV supplies visibility policy, never guesses which jobs died or replays tools.

use super::handoff::{new_input_id, read_private, write_private};
use super::*;
use std::process::Stdio;

pub(super) const PENDING: &str = "restart-safe.json";
const SCOPE: &str = "restart-scope.json";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    version: u32,
    id: String,
    sessions: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pending {
    source: ServerRecord,
    scope: Scope,
    awaiting_input: Vec<String>,
}

impl OpenCodeSupervisor {
    pub(super) fn restart_v2_locked(
        &self,
        previous: Option<ServerRecord>,
    ) -> Result<OpenCodeRestartReport> {
        let service_file = service_file_env()
            .context("safe V2 restart requires an explicit managed service registration")?;
        let service_file = PathBuf::from(service_file);
        self.restart_v2_service(previous, &service_file)
    }

    fn restart_v2_service(
        &self,
        previous: Option<ServerRecord>,
        service_file: &Path,
    ) -> Result<OpenCodeRestartReport> {
        let pending_path = self.state_dir.join(PENDING);
        let saved: Option<Pending> = read_private(&pending_path)?;
        let pending = match saved {
            Some(pending) => pending,
            None => {
                let source = previous.context("no live V2 service to restart")?;
                require_safe_cli(&source.executable)?;
                let (sessions, awaiting_input) = self.restart_scope(&source)?;
                let pending = Pending {
                    source,
                    scope: Scope {
                        version: 1,
                        id: new_input_id()?,
                        sessions,
                    },
                    awaiting_input,
                };
                // The snapshot and source identity precede any shutdown. A
                // supervisor crash must not select a new set or restart ID.
                write_private(&pending_path, &pending)?;
                pending
            }
        };
        let scope_path = self.state_dir.join(SCOPE);
        write_private(&scope_path, &pending.scope)?;
        // A successful replacement can outlive its CLI or supervisor. Adopt
        // that successor instead of restarting it and injecting another wake.
        let successor = self.restarted_v2_record(&pending.source, service_file)?;
        let record = match successor {
            Some(record) => record,
            None => {
                require_safe_cli(&pending.source.executable)?;
                let output = safe_command(&pending.source, service_file, &scope_path)
                    .stdin(Stdio::null())
                    .output()
                    .context("could not run safe OpenCode service restart")?;
                if !output.status.success() {
                    bail!(
                        "safe OpenCode restart refused or failed; recovery remains pending: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    );
                }
                self.restarted_v2_record(&pending.source, service_file)?
                    .context(
                    "safe restart did not register a healthy replacement; recovery remains pending",
                )?
            }
        };
        save_record(&self.record_path, &record)?;
        // No supervisor prompts: native recovery owns durable result delivery
        // and one idempotent reconciliation notice for the scoped lost jobs.
        fs::remove_file(&pending_path)?;
        fs::remove_file(&scope_path)?;
        Ok(OpenCodeRestartReport {
            previous_pid: Some(pending.source.pid),
            pid: record.pid,
            port: record.port,
            same_port: record.port == pending.source.port,
            awaiting_input: pending.awaiting_input,
            ..Default::default()
        })
    }

    fn restarted_v2_record(
        &self,
        source: &ServerRecord,
        file: &Path,
    ) -> Result<Option<ServerRecord>> {
        let Some(info) = read_private::<Value>(file)? else {
            return Ok(None);
        };
        let pid = info["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .filter(|pid| *pid != 0)
            .context("invalid V2 service PID")?;
        if pid == source.pid && verify_server(source)? {
            return Ok(None);
        }
        if verify_server(source)? {
            bail!("refusing to adopt a replacement while the original service still runs");
        }
        let url = url::Url::parse(
            info["url"]
                .as_str()
                .context("V2 registration omitted URL")?,
        )?;
        if url.scheme() != "http"
            || !matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
            || url.port() != Some(source.port)
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || info["password"].as_str() != Some(source.password.as_str())
        {
            bail!("replacement changed the authenticated loopback endpoint");
        }
        let record = ServerRecord {
            pid,
            process_start_token: process_start_token(pid)?,
            process_cmdline: process_cmdline(pid)?,
            created_at_ms: now_millis(),
            ..source.clone()
        };
        if !verify_server(&record)? {
            bail!("replacement process identity is not live")
        }
        self.verify_http_endpoint(&record)?;
        Ok(Some(record))
    }

    fn restart_scope(&self, record: &ServerRecord) -> Result<(Vec<String>, Vec<String>)> {
        let statuses = self.request_json(record, "GET", "/session/status", None)?;
        let running = running_session_ids(&statuses)
            .into_iter()
            .collect::<BTreeSet<_>>();
        let jobs = self.request_json(record, "GET", "/experimental/job", None)?;
        let owners = running_job_owners(&jobs);
        let hidden = crate::hidden::HiddenSessions::load_default()?;
        let paused = crate::paused::PausedSessions::load_default()?.paused();
        let roots = crate::hidden::temporary_roots();
        let mut sessions = Vec::new();
        let mut blocked = Vec::new();
        for id in running.union(&owners) {
            let hidden_id = format!("opencode:host:{id}");
            if hidden.contains(&hidden_id) {
                continue;
            }
            let session = self.request_json(
                record,
                "GET",
                &format!("/session/{}", url_path_segment(id)),
                None,
            )?;
            if !eligible(
                &session,
                running.contains(id),
                owners.contains(id),
                false,
                false,
            ) {
                continue;
            }
            if !self.include_temporary
                && session
                    .pointer("/location/directory")
                    .and_then(Value::as_str)
                    .is_some_and(|cwd| crate::hidden::is_under_any(Path::new(cwd), &roots))
                && !paused.contains_key(&hidden_id)
            {
                continue;
            }
            let mut awaiting = false;
            for resource in ["form", "permission"] {
                let requests = self.request_json(
                    record,
                    "GET",
                    &format!("/session/{}/{resource}", url_path_segment(id)),
                    None,
                )?;
                awaiting |= !request_session_ids(&requests).is_empty();
            }
            if awaiting {
                blocked.push(id.clone());
                continue;
            }
            sessions.push(id.clone());
        }
        Ok((sessions, blocked))
    }
}

fn running_job_owners(jobs: &Value) -> BTreeSet<String> {
    jobs.as_array()
        .into_iter()
        .flatten()
        .filter(|job| job["status"] == "running")
        .filter(|job| {
            job["kind"] != "shell" || !job["command"].as_str().is_some_and(is_service_shell)
        })
        .filter_map(|job| job["sessionID"].as_str().map(str::to_owned))
        .collect()
}

fn eligible(session: &Value, running: bool, jobs: bool, hidden: bool, blocked: bool) -> bool {
    !hidden && !blocked && (running || jobs)
        && session.get("parentID").and_then(Value::as_str).is_none()
        && session.pointer("/time/archived").map_or(true, Value::is_null)
        // Succeeded is the previous provider turn, not proof that a session
        // waiting on a real background job is done. Explicit interruption is.
        && (running || session["outcome"] != "interrupted")
}

fn require_safe_cli(executable: &str) -> Result<()> {
    let output = Command::new(executable)
        .args(["service", "restart", "--help"])
        .stdin(Stdio::null())
        .output()
        .context("could not inspect safe restart support")?;
    let help = String::from_utf8_lossy(&output.stdout);
    if !output.status.success()
        || [
            "--safe",
            "--recovery-scope",
            "--service-file",
            "--expected-pid",
        ]
        .iter()
        .any(|flag| !help.contains(flag))
    {
        bail!("OpenCode lacks the safe restart contract; original service was not stopped. Install a compatible build before restarting");
    }
    Ok(())
}

fn safe_command(source: &ServerRecord, service_file: &Path, scope: &Path) -> Command {
    let mut command = Command::new(&source.executable);
    command
        .args(["service", "restart", "--safe", "--service-file"])
        .arg(service_file)
        .arg("--recovery-scope")
        .arg(scope)
        .arg("--expected-pid")
        .arg(source.pid.to_string());
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(executable: String, pid: u32, port: u16) -> ServerRecord {
        ServerRecord {
            api: ApiVersion::V2,
            version: 1,
            pid,
            process_start_token: process_start_token(pid).unwrap_or_else(|_| "dead".into()),
            process_cmdline: process_cmdline(pid).unwrap_or_else(|_| b"dead".to_vec()),
            executable,
            port,
            username: "opencode".into(),
            password: "fixture-secret".into(),
            created_at_ms: 1,
            sessions: BTreeMap::new(),
        }
    }

    fn pending(source: ServerRecord) -> Pending {
        Pending {
            source,
            scope: Scope {
                version: 1,
                id: "fixture-restart".into(),
                sessions: vec!["ses_idle".into()],
            },
            awaiting_input: vec![],
        }
    }

    #[cfg(unix)]
    #[test]
    fn failed_handoff_keeps_original_process_and_exact_durable_snapshot_on_retry() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("refuse-handoff");
        fs::write(&executable, "#!/bin/sh\nif [ \"$3\" = --help ]; then echo --safe --recovery-scope --service-file --expected-pid; exit 0; fi\necho 'handoff refused' >&2\nexit 42\n").unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        let source = record(
            executable.to_string_lossy().into(),
            std::process::id(),
            4321,
        );
        let supervisor =
            OpenCodeSupervisor::with_state_dir(&source.executable, dir.path().join("state"))
                .unwrap();
        let service_file = dir.path().join("service.json");
        write_private(&service_file, &json!({"pid":source.pid})).unwrap();
        write_private(
            &supervisor.state_dir.join(PENDING),
            &pending(source.clone()),
        )
        .unwrap();
        for _ in 0..2 {
            let error = supervisor
                .restart_v2_service(Some(source.clone()), &service_file)
                .unwrap_err();
            assert!(error.to_string().contains("handoff refused"));
            assert!(verify_server(&source).unwrap());
            let saved = read_private::<Pending>(&supervisor.state_dir.join(PENDING))
                .unwrap()
                .unwrap();
            assert_eq!(saved.scope.id, "fixture-restart");
            assert_eq!(saved.scope.sessions, ["ses_idle"]);
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn retry_adopts_successor_without_another_restart_or_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let source = record(
            "/does-not-exist-no-second-cli-call".into(),
            2_147_483_647,
            port,
        );
        let supervisor =
            OpenCodeSupervisor::with_state_dir(&source.executable, dir.path().join("state"))
                .unwrap();
        let service_file = dir.path().join("service.json");
        write_private(
            &service_file,
            &json!({"pid":std::process::id(),
            "url":format!("http://127.0.0.1:{port}/"),"password":source.password}),
        )
        .unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut bytes = [0; 4096];
                let n = stream.read(&mut bytes).unwrap();
                let request = String::from_utf8_lossy(&bytes[..n]);
                assert!(request.starts_with("GET /api/info "), "{request}");
                let body = json!({"pid":std::process::id()}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
        });
        for _ in 0..2 {
            // Simulate a torn-down supervisor after CLI success but before
            // clearing its pending record, including after adoption was saved.
            write_private(
                &supervisor.state_dir.join(PENDING),
                &pending(source.clone()),
            )
            .unwrap();
            let report = supervisor.restart_v2_service(None, &service_file).unwrap();
            assert_eq!(report.pid, std::process::id());
            assert!(report.resumed.is_empty());
            assert!(!supervisor.state_dir.join(PENDING).exists());
        }
        server.join().unwrap();
    }

    #[test]
    fn restart_scope_excludes_hidden_archived_done_stopped_and_blocked() {
        let session = json!({"id":"ses_live","time":{},"outcome":"succeeded"});
        assert!(eligible(&session, false, true, false, false));
        assert!(eligible(&session, true, false, false, false));
        assert!(!eligible(&session, false, false, false, false));
        assert!(!eligible(&session, false, true, true, false));
        assert!(!eligible(&session, true, true, false, true));
        assert!(!eligible(
            &json!({"time":{"archived":10}}),
            true,
            true,
            false,
            false
        ));
        assert!(!eligible(
            &json!({"outcome":"interrupted"}),
            false,
            true,
            false,
            false
        ));
        assert!(!eligible(
            &json!({"parentID":"ses_parent"}),
            true,
            true,
            false,
            false
        ));
    }

    #[test]
    fn running_jobs_include_idle_shell_and_script_owners_once_not_completed_results() {
        assert_eq!(
            running_job_owners(&json!([
                {"sessionID":"ses_idle","kind":"shell","status":"running"},
                {"sessionID":"ses_idle","kind":"codemode","status":"running"},
                {"sessionID":"ses_done","status":"completed"},
                {"sessionID":"ses_cancelled","status":"cancelled"},
                {"sessionID":"ses_service","kind":"shell","status":"running",
                    "command":"AGENTVIEW_SHELL_PURPOSE=service npm run dev"},
                {"status":"running"}
            ])),
            BTreeSet::from(["ses_idle".into()])
        );
    }

    #[cfg(unix)]
    #[test]
    fn old_cli_is_rejected_without_invoking_restart() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("old-opencode");
        fs::write(
            &executable,
            "#!/bin/sh\n[ \"$3\" = --help ] || exit 99\nprintf 'restart the service\\n'\n",
        )
        .unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(require_safe_cli(executable.to_str().unwrap())
            .unwrap_err()
            .to_string()
            .contains("original service was not stopped"));
    }
}
