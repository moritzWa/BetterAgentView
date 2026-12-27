//! Separates task completion, workstream completion, and human blockers.
//!
//! Providers report an idle session either as completed or as waiting at its
//! prompt, without saying whether the agent's last message asked for anything.
//! When an OpenRouter key is configured, bounded message-only evidence from a
//! discovered idle session is labelled once by a Decisions model. No inspection
//! transcript, reasoning, tool output or system prompt reaches the model.
//! Verdicts are kept on disk so a restarted dashboard shows them at once.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
#[cfg(test)]
use std::time::Duration;
use std::time::SystemTime;

use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::control::ControlHub;
use crate::domain::{AgentSession, Capability, Provider, SessionSnapshot, SessionState};

use crate::completion::{DEFAULT_MODEL, ENDPOINT};
/// Bound background traffic while filling missing or invalidated verdicts.
const MAX_IN_FLIGHT: usize = 4;
/// `raw_state` of a session the model, rather than the provider, judged to be
/// asking. A positive human-blocker verdict keeps priority over independent
/// background work and children, just like a native question or permission.
pub const ASKED_IN_MESSAGE: &str = "asked in last message";
pub const UNFINISHED_TURN: &str = "unfinished last turn";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Verdict {
    NeedsInput,
    Done,
    ProjectDone,
    Unclear,
}

type ReadMessages = dyn Fn(&AgentSession) -> Result<String> + Send + Sync;
/// Bounded message-only evidence, and whether background work is still running.
type Ask = dyn Fn(&str, bool) -> Result<Verdict> + Send + Sync;

#[derive(Clone)]
pub struct TurnClassifier {
    read_messages: Arc<ReadMessages>,
    ask: Arc<Ask>,
    cache: Arc<Mutex<Cache>>,
    store: Option<Arc<PathBuf>>,
    labelled: Arc<AtomicU64>,
}

#[derive(Default)]
struct Cache {
    /// Session ID to the turn it was labelled for and the label.
    verdicts: BTreeMap<String, Labelled>,
    in_flight: BTreeSet<String>,
    /// A turn whose request failed is not retried until the turn changes.
    failed: BTreeMap<String, u64>,
    last_error: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
struct Labelled {
    turn: u64,
    verdict: Verdict,
    labelled_at_ms: u64,
}

impl TurnClassifier {
    pub fn new(
        read_messages: impl Fn(&AgentSession) -> Result<String> + Send + Sync + 'static,
        ask: impl Fn(&str, bool) -> Result<Verdict> + Send + Sync + 'static,
    ) -> Self {
        Self {
            read_messages: Arc::new(read_messages),
            ask: Arc::new(ask),
            cache: Arc::new(Mutex::new(Cache::default())),
            store: None,
            labelled: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Keep verdicts in `path`, starting from the ones already there.
    pub fn with_store(mut self, path: PathBuf) -> Self {
        if let Ok(mut cache) = self.cache.lock() {
            cache.verdicts = read_store(&path);
        }
        self.store = Some(Arc::new(path));
        self
    }

    /// A classifier backed by OpenRouter, or `None` when no key is configured,
    /// provider I/O is disabled, or `AGENTVIEW_TURN_CLASSIFIER=off`.
    pub fn from_env(control: &ControlHub) -> Option<Self> {
        if !control.provider_io_enabled()
            || std::env::var("AGENTVIEW_TURN_CLASSIFIER").is_ok_and(|value| value == "off")
        {
            return None;
        }
        let key = openrouter_api_key()?;
        let model = std::env::var("AGENTVIEW_TURN_CLASSIFIER_MODEL")
            .ok()
            .filter(|model| !model.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_MODEL.into());
        let control = control.clone();
        let classifier = Self::new(
            move |session| control.completion_context(session),
            move |tail, held| ask_openrouter(&key, &model, tail, held),
        );
        Some(match default_store_path() {
            Some(path) => classifier.with_store(path),
            None => classifier,
        })
    }

    /// How many turns have been labelled so far, so the dashboard can show a
    /// new verdict without waiting for its next periodic refresh.
    pub fn labelled(&self) -> u64 {
        self.labelled.load(Ordering::Relaxed)
    }

    /// Apply cached verdicts to idle sessions and start labelling new turns in
    /// the background; their verdicts land on a later refresh.
    pub fn apply(&self, snapshot: &mut SessionSnapshot) {
        let now = SystemTime::now();
        let Ok(mut cache) = self.cache.lock() else {
            return;
        };
        let mut pending = Vec::new();
        for session in &mut snapshot.sessions {
            if !eligible(session, now) {
                continue;
            }
            let is_held = held(session);
            let turn = turn_hash(session, is_held);
            match cache.verdicts.get(&session.id) {
                Some(labelled) if labelled.turn == turn => {
                    apply_verdict(session, labelled.verdict);
                }
                _ if cache.in_flight.contains(&session.id)
                    || cache.failed.get(&session.id) == Some(&turn) => {}
                _ if cache.in_flight.len() + pending.len() < MAX_IN_FLIGHT => {
                    pending.push((session.clone(), turn, is_held));
                }
                _ => {}
            }
        }
        if let Some(error) = &cache.last_error {
            snapshot
                .warnings
                .push(format!("completion classifier: {error}"));
        }
        for (session, _, _) in &pending {
            cache.in_flight.insert(session.id.clone());
        }
        drop(cache);
        protect_project_done(snapshot);

        for (session, turn, is_held) in pending {
            let classifier = self.clone();
            thread::spawn(move || {
                let result = (classifier.read_messages)(&session)
                    .and_then(|messages| (classifier.ask)(&messages, is_held))
                    .or_else(|error| {
                        if error
                            .downcast_ref::<crate::completion::MissingFinalReply>()
                            .is_some()
                        {
                            Ok(Verdict::Unclear)
                        } else {
                            Err(error)
                        }
                    })
                    .map(|verdict| Labelled {
                        turn,
                        verdict,
                        labelled_at_ms: now_ms(),
                    });
                if let (Ok(labelled), Some(path)) = (&result, &classifier.store) {
                    let _ = record_in_store(path, &session.id, *labelled);
                }
                let Ok(mut cache) = classifier.cache.lock() else {
                    return;
                };
                cache.in_flight.remove(&session.id);
                match result {
                    Ok(labelled) => {
                        cache.failed.remove(&session.id);
                        cache.last_error = None;
                        cache.verdicts.insert(session.id, labelled);
                        classifier.labelled.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(error) => {
                        // A newly created session (including the live bridge
                        // probe) is not an unanswered request. Leave its native
                        // idle/held state intact and retry only when it changes.
                        if error
                            .downcast_ref::<crate::completion::NoConversation>()
                            .is_none()
                        {
                            cache.last_error = Some(format!("{error:#}"));
                        }
                        cache.failed.insert(session.id, turn);
                    }
                }
            });
        }
    }

    #[cfg(test)]
    fn wait_for_idle(&self) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while !self.cache.lock().unwrap().in_flight.is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "classifier never settled"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// An idle session shown as Working only because background work (a shell,
/// a script, a monitor, a wake-later) is attached to it. Live work outranks
/// anything its last message says: the session proceeds without the user, and
/// a question in its prose is judged once the work ends and the turn is idle.
/// Only a native question or permission prompt, which never reaches the model,
/// shows Needs input while work is running.
fn held(session: &AgentSession) -> bool {
    session.in_background()
        || (session.state == SessionState::Scheduled
            && session
                .raw_state
                .as_deref()
                .is_some_and(|raw| raw.starts_with("background: ") || raw == "background work"))
}

/// Idle sessions whose provider cannot tell a finished turn from a question.
/// Permission and question prompts are already known to need input.
fn eligible(session: &AgentSession, _now: SystemTime) -> bool {
    let idle = match session.state {
        SessionState::Completed | SessionState::TaskDone | SessionState::ProjectDone => true,
        SessionState::NeedsInput => session.raw_state.as_deref() == Some("waiting at prompt"),
        _ => false,
    };
    idle && session.provider != Provider::Terminal
        && ((session.provider == Provider::OpenCode
            && session.capabilities.contains(&Capability::Inspect))
            || crate::last_message::get(&session.id).is_some()
            || crate::last_message::completion_for(&session.id).is_some())
        && !session.summary.trim().is_empty()
}

/// Reuse the dashboard's exact cached turn judgements without starting another
/// model request (or spending money) from the independent mobile daemon.
pub fn apply_saved(snapshot: &mut SessionSnapshot) -> BTreeSet<String> {
    if std::env::var("AGENTVIEW_TURN_CLASSIFIER").as_deref() == Ok("off") {
        return BTreeSet::new();
    }
    let Some(path) = default_store_path() else {
        return BTreeSet::new();
    };
    apply_saved_at(snapshot, &path)
}

fn apply_saved_at(snapshot: &mut SessionSnapshot, path: &Path) -> BTreeSet<String> {
    let verdicts = read_store(path);
    let now = SystemTime::now();
    let mut assessed = BTreeSet::new();
    for session in &mut snapshot.sessions {
        if !eligible(session, now) {
            continue;
        }
        if let Some(labelled) = verdicts
            .get(&session.id)
            .filter(|label| label.turn == turn_hash(session, held(session)))
        {
            apply_verdict(session, labelled.verdict);
            assessed.insert(session.id.clone());
        }
    }
    protect_project_done(snapshot);
    assessed
}

/// A parent's prose cannot finish live work or attention in its descendants.
fn protect_project_done(snapshot: &mut SessionSnapshot) {
    let Ok(parents) = crate::session_tree::ParentLinks::load_default() else {
        return;
    };
    protect_project_done_with_links(snapshot, parents.links());
}

fn protect_project_done_with_links(
    snapshot: &mut SessionSnapshot,
    parents: &std::collections::HashMap<String, String>,
) {
    let mut blocked = BTreeSet::new();
    for child in &snapshot.sessions {
        if !matches!(
            child.state,
            SessionState::Working
                | SessionState::NeedsInput
                | SessionState::ReadyForReview
                | SessionState::Scheduled
        ) {
            continue;
        }
        let Some(mut id) = crate::session_tree::raw_opencode_id(&child.id) else {
            continue;
        };
        for _ in 0..64 {
            let Some(parent) = parents.get(id) else {
                break;
            };
            if !blocked.insert(parent.clone()) {
                break;
            }
            id = parent;
        }
    }
    for session in &mut snapshot.sessions {
        if session.state == SessionState::ProjectDone
            && crate::session_tree::raw_opencode_id(&session.id)
                .is_some_and(|id| blocked.contains(id))
        {
            session.state = SessionState::TaskDone;
        }
    }
}

fn apply_verdict(session: &mut AgentSession, verdict: Verdict) {
    let is_held = held(session);
    if session.state.is_idle() {
        match verdict {
            Verdict::NeedsInput => session.raw_state = Some(ASKED_IN_MESSAGE.into()),
            Verdict::Unclear => session.raw_state = Some(UNFINISHED_TURN.into()),
            _ => {}
        }
    }
    session.state = match (verdict, is_held) {
        (_, true) if session.is_scheduled() => SessionState::Scheduled,
        (_, true) => SessionState::Working,
        (Verdict::NeedsInput, false) => SessionState::NeedsInput,
        (Verdict::ProjectDone, false) if session.wake.is_none() => SessionState::ProjectDone,
        (Verdict::ProjectDone | Verdict::Done, false) => SessionState::TaskDone,
        (Verdict::Unclear, false) => SessionState::NeedsInput,
    };
}

/// Some summaries stay the thread's first prompt or title across turns, so the
/// latest reply identifies the turn too, and when no reply is known the time
/// of the last activity does. A verdict given while background work ran is
/// kept apart: it was asked with a different prompt. FNV-1a, because stored
/// verdicts must match across builds and `DefaultHasher` is free to change
/// between Rust releases.
fn turn_hash(session: &AgentSession, held: bool) -> u64 {
    turn_hash_with_policy(session, held, include_bytes!("completion-questions.json"))
}

fn turn_hash_with_policy(session: &AgentSession, held: bool, policy: &[u8]) -> u64 {
    let reply = crate::last_message::get(&session.id).unwrap_or_default();
    let facts = crate::last_message::facts_for(&session.id).unwrap_or_default();
    let messages = crate::last_message::completion_for(&session.id).unwrap_or_default();
    let activity = match session.updated_at {
        Some(at) => at
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis() as u64),
        _ => 0,
    };
    session
        .summary
        .bytes()
        .filter(|_| reply.is_empty() && facts.tail.is_empty())
        .chain([0])
        .chain(reply.bytes())
        .chain(facts.tail.bytes())
        .chain(messages.bytes())
        .chain(facts.last_user_ms.to_le_bytes())
        .chain(activity.to_le_bytes())
        // Older builds persisted Unclear for empty sessions. Do not replay
        // those false attention verdicts, even from a still-running dashboard.
        .chain(b"message-only-completion-v4-empty-session".iter().copied())
        .chain(policy.iter().copied())
        .chain(
            b"ordered-latest-exchange-v3-uncertain-review"
                .iter()
                .copied(),
        )
        .chain(
            std::env::var("AGENTVIEW_TURN_CLASSIFIER_MODEL")
                .unwrap_or_else(|_| DEFAULT_MODEL.into())
                .bytes(),
        )
        .chain([u8::from(session.wake.is_some())])
        .chain([1].into_iter().filter(|_| held))
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn default_store_path() -> Option<PathBuf> {
    let state_home = crate::fs_util::xdg_home("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
        })?;
    Some(state_home.join("agentview/turn-verdicts.json"))
}

/// Exact-turn verdicts remain useful after a session leaves the new-request window.
fn read_store(path: &Path) -> BTreeMap<String, Labelled> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<BTreeMap<String, Labelled>>(&bytes).ok())
        .unwrap_or_default()
}

/// Merge one verdict into the file, which other dashboards may be writing too.
fn record_in_store(path: &Path, session_id: &str, labelled: Labelled) -> Result<()> {
    static WRITING: Mutex<()> = Mutex::new(());
    let _writing = WRITING.lock();
    let mut verdicts = read_store(path);
    verdicts.insert(session_id.to_owned(), labelled);
    crate::fs_util::write_private_json(path, &verdicts)
}

fn openrouter_api_key() -> Option<String> {
    let config_home = crate::fs_util::xdg_home("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    // An app-specific key wins over unrelated credentials inherited by a terminal.
    config_home
        .and_then(|root| std::fs::read_to_string(root.join("agentview/openrouter-api-key")).ok())
        .or_else(|| std::env::var("OPENROUTER_API_KEY").ok())
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
}

fn ask_openrouter(key: &str, model: &str, messages: &str, held: bool) -> Result<Verdict> {
    let verdict = ask_decisions_once(key, model, messages, held)?;
    Ok(crate::completion::review_unclear(verdict, held, || {
        let latest = crate::completion::latest_only(messages)?;
        ask_decisions_once(key, model, &latest, false)
    }))
}

fn ask_decisions_once(key: &str, model: &str, messages: &str, held: bool) -> Result<Verdict> {
    let body = crate::completion::request(model, messages, held)?;
    // The key travels on stdin so it never appears in the process list.
    let config = format!(
        "url = \"{ENDPOINT}\"\nheader = \"Authorization: Bearer {}\"\nheader = \"Content-Type: application/json\"\nheader = \"X-Title: agentview\"\ndata-binary = \"{}\"\n",
        curl_quote(key),
        curl_quote(&body.to_string()),
    );
    let mut child = Command::new("curl")
        .args([
            "--silent",
            "--show-error",
            "--max-time",
            "20",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to start curl")?;
    child
        .stdin
        .take()
        .context("curl stdin was unavailable")?
        .write_all(config.as_bytes())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!(
            "OpenRouter request failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    crate::completion::parse(&output.stdout)
}

fn curl_quote(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::domain::{Runtime, SessionKind};

    #[test]
    fn project_completion_never_overrides_holds_wakes_or_native_blockers() {
        for state in [SessionState::Working, SessionState::Scheduled] {
            let mut session = idle("pending", state, "background: shell: test", "Finished");
            apply_verdict(&mut session, Verdict::ProjectDone);
            assert_eq!(session.state, state);
        }
        let mut session = idle("wake", SessionState::Completed, "idle", "Finished");
        session.wake = Some(crate::holds::Wake {
            label: "tomorrow".into(),
            text: "check deploy".into(),
            due_ms: u64::MAX,
            deferred_at_ms: None,
        });
        apply_verdict(&mut session, Verdict::ProjectDone);
        assert_eq!(session.state, SessionState::TaskDone);
        for raw in [
            "permission requested",
            "question asked",
            "turn failed",
            "turn interrupted",
        ] {
            assert!(!eligible(
                &idle("blocked", SessionState::NeedsInput, raw, "Finished"),
                SystemTime::now()
            ));
        }
    }

    #[test]
    fn required_human_action_without_a_question_mark_needs_input_once_the_hold_ends() {
        let mut idle_session = idle(
            "approval",
            SessionState::Completed,
            "idle",
            "I need your approval to deploy.",
        );
        apply_verdict(&mut idle_session, Verdict::NeedsInput);
        assert_eq!(idle_session.state, SessionState::NeedsInput);

        let mut held = idle(
            "approval",
            SessionState::Working,
            "background: CI",
            "I need your approval to deploy.",
        );
        apply_verdict(&mut held, Verdict::NeedsInput);
        assert_eq!(held.state, SessionState::Working);
    }

    #[test]
    fn an_approval_verdict_is_a_hard_blocker_only_while_no_work_is_running() {
        for (state, raw, want) in [
            (
                SessionState::Completed,
                "managed_server",
                SessionState::NeedsInput,
            ),
            (
                SessionState::Working,
                "background: CI",
                SessionState::Working,
            ),
        ] {
            let mut session = idle(
                "approval-order",
                state,
                raw,
                "I need your approval to deploy.",
            );
            apply_verdict(&mut session, Verdict::NeedsInput);
            assert_eq!(session.state, want);
            assert!(
                !session.soft_attention(),
                "{state:?}: {:?}",
                session.raw_state
            );
        }
    }

    #[test]
    fn descendants_with_work_or_attention_prevent_project_done() {
        for state in [
            SessionState::Working,
            SessionState::NeedsInput,
            SessionState::ReadyForReview,
            SessionState::Scheduled,
        ] {
            let mut snapshot = snapshot(vec![
                idle(
                    "opencode:host:parent",
                    SessionState::ProjectDone,
                    "idle",
                    "Finished",
                ),
                idle("opencode:host:child", state, "busy", "Still open"),
            ]);
            protect_project_done_with_links(
                &mut snapshot,
                &std::collections::HashMap::from([("child".into(), "parent".into())]),
            );
            assert_eq!(snapshot.sessions[0].state, SessionState::TaskDone);
        }
    }

    #[test]
    fn saved_completion_is_invalidated_by_new_user_activity_even_if_reply_is_unchanged() {
        let session = idle(
            "completion-reopen",
            SessionState::Completed,
            "idle",
            "All done",
        );
        crate::last_message::remember_facts(&session.id, 1, "All done");
        let before = turn_hash(&session, false);
        crate::last_message::remember_facts(&session.id, 2, "All done");
        assert_ne!(before, turn_hash(&session, false));
    }

    #[test]
    fn changing_the_display_summary_does_not_spend_another_request_for_the_same_message() {
        let mut session = idle(
            "completion-title",
            SessionState::Completed,
            "idle",
            "old title",
        );
        crate::last_message::remember(&session.id, "Task finished.");
        let before = turn_hash(&session, false);
        session.summary = "new title".into();
        assert_eq!(before, turn_hash(&session, false));
    }

    #[test]
    #[ignore = "explicit live Decisions probe: real message-only history, no writes to provider data"]
    fn live_completion_reads_actual_messages_and_applies_the_expected_verdict() {
        let executable = std::env::var("AGENTVIEW_COMPLETION_PROBE_BIN")
            .unwrap_or_else(|_| "opencode-dev".into());
        let id = std::env::var("AGENTVIEW_COMPLETION_PROBE_SESSION")
            .expect("set a known completed session ID");
        let evidence = crate::adapters::opencode_db::completion_context(&executable, &id).unwrap();
        if let Ok(path) = std::env::var("AGENTVIEW_COMPLETION_PROBE_OUTPUT") {
            std::fs::write(path, &evidence).unwrap();
        }
        assert!(evidence.chars().count() < 4300);
        let verdict = ask_openrouter(
            &openrouter_api_key().expect("OpenRouter key"),
            DEFAULT_MODEL,
            &evidence,
            false,
        )
        .unwrap();
        let expected = match std::env::var("AGENTVIEW_COMPLETION_PROBE_EXPECTED")
            .expect("set expected verdict for this real session")
            .as_str()
        {
            "project_done" => Verdict::ProjectDone,
            "task_done" => Verdict::Done,
            "needs_input" => Verdict::NeedsInput,
            "unclear" => Verdict::Unclear,
            _ => panic!("unknown expected verdict"),
        };
        assert_eq!(verdict, expected);
        let mut session = idle("probe", SessionState::Completed, "idle", "probe");
        apply_verdict(&mut session, verdict);
        assert_eq!(
            session.state,
            match expected {
                Verdict::ProjectDone => SessionState::ProjectDone,
                Verdict::Done => SessionState::TaskDone,
                Verdict::NeedsInput => SessionState::NeedsInput,
                Verdict::Unclear => SessionState::NeedsInput,
            }
        );
    }

    #[test]
    fn unresolved_verdicts_need_attention_only_when_no_live_followup_is_running() {
        for state in [SessionState::Working, SessionState::Scheduled] {
            let mut session = idle(
                "held-unfinished",
                state,
                "background: shell: running",
                "In progress",
            );
            apply_verdict(&mut session, Verdict::Unclear);
            assert_eq!(session.state, state);
            assert_eq!(
                session.raw_state.as_deref(),
                Some("background: shell: running")
            );
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved.json");
        let session = idle(
            "stopped-unfinished",
            SessionState::Completed,
            "idle",
            "Partial result",
        );
        record_in_store(
            &path,
            &session.id,
            Labelled {
                turn: turn_hash(&session, false),
                verdict: Verdict::Unclear,
                labelled_at_ms: now_ms(),
            },
        )
        .unwrap();
        let mut view = snapshot(vec![session]);
        apply_saved_at(&mut view, &path);
        assert_eq!(view.sessions[0].state, SessionState::NeedsInput);
        assert_eq!(view.sessions[0].raw_state.as_deref(), Some(UNFINISHED_TURN));
    }

    #[test]
    fn empty_probe_stays_idle_after_background_shell_stops() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("saved.json");
        let reads = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&reads);
        let classifier = TurnClassifier::new(
            move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                Err(crate::completion::NoConversation.into())
            },
            |_, _| panic!("empty sessions must not invoke a model"),
        )
        .with_store(path.clone());
        let mut probe = idle(
            "empty-probe",
            SessionState::Completed,
            "persisted",
            "Bridge release probe",
        );
        for (state, raw) in [
            (SessionState::Completed, "persisted"),
            (SessionState::Working, "background: shell: sleep 180"),
            (SessionState::Completed, "persisted"),
        ] {
            probe.state = state;
            probe.raw_state = Some(raw.into());
            let mut view = snapshot(vec![probe.clone()]);
            classifier.apply(&mut view);
            classifier.wait_for_idle();
            classifier.apply(&mut view);
            assert_eq!(view.sessions[0].state, state);
            assert!(view.warnings.is_empty());
            assert!(apply_saved_at(&mut view, &path).is_empty());
            assert_eq!(view.sessions[0].state, state);
        }
        assert_eq!(reads.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_missing_final_reply_needs_attention_without_a_model_call() {
        let classifier = TurnClassifier::new(
            |_| Err(crate::completion::MissingFinalReply.into()),
            |_, _| panic!("there is no reply to classify"),
        );
        let mut view = snapshot(vec![idle(
            "missing-reply",
            SessionState::Completed,
            "idle",
            "Unanswered task",
        )]);
        classifier.apply(&mut view);
        classifier.wait_for_idle();
        classifier.apply(&mut view);
        assert_eq!(view.sessions[0].state, SessionState::NeedsInput);
        assert_eq!(view.sessions[0].raw_state.as_deref(), Some(UNFINISHED_TURN));
        assert!(view.warnings.is_empty());
    }

    #[test]
    fn database_or_network_errors_are_not_mistaken_for_an_unfinished_reply() {
        let classifier = TurnClassifier::new(
            |_| bail!("database unavailable"),
            |_, _| panic!("no safe evidence"),
        );
        let session = idle(
            "read-error",
            SessionState::Completed,
            "idle",
            "Unknown result",
        );
        classifier.apply(&mut snapshot(vec![session.clone()]));
        classifier.wait_for_idle();
        let mut view = snapshot(vec![session]);
        classifier.apply(&mut view);
        assert_eq!(view.sessions[0].state, SessionState::Completed);
        assert!(view
            .warnings
            .iter()
            .any(|warning| warning.contains("database unavailable")));
    }

    #[test]
    fn changed_classifier_instructions_invalidate_a_cached_verdict() {
        let session = idle(
            "policy-change",
            SessionState::Completed,
            "idle",
            "Delivered result",
        );
        let old = turn_hash_with_policy(&session, false, b"old completion policy");
        let current = turn_hash(&session, false);
        assert_ne!(old, current);
        assert_eq!(current, turn_hash(&session, false));
    }

    #[test]
    fn old_idle_sessions_are_assessed_once_without_needing_a_manual_backfill() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let classifier = TurnClassifier::new(
            |_| Ok("message evidence".into()),
            move |_, _| {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(Verdict::Done)
            },
        );
        let mut session = idle("older-visible", SessionState::Completed, "idle", "Finished");
        session.updated_at = Some(SystemTime::now() - Duration::from_secs(60 * 24 * 3600));
        let mut view = snapshot(vec![session]);
        classifier.apply(&mut view);
        classifier.wait_for_idle();
        classifier.apply(&mut view);
        assert_eq!(view.sessions[0].state, SessionState::TaskDone);
        classifier.apply(&mut view);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn unresolved_turns_need_attention_and_old_completion_survives_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("verdicts.json");
        let mut session = idle("old-project", SessionState::Completed, "idle", "All done");
        apply_verdict(&mut session, Verdict::Unclear);
        assert_eq!(session.state, SessionState::NeedsInput);
        assert_eq!(session.raw_state.as_deref(), Some(UNFINISHED_TURN));
        session.state = SessionState::Completed;
        session.raw_state = Some("idle".into());
        session.updated_at = Some(SystemTime::now() - Duration::from_secs(172_800));
        record_in_store(
            &path,
            &session.id,
            Labelled {
                turn: turn_hash(&session, false),
                verdict: Verdict::ProjectDone,
                labelled_at_ms: now_ms() - 172_800_000,
            },
        )
        .unwrap();
        let mut snapshot = snapshot(vec![session]);
        apply_saved_at(&mut snapshot, &path);
        assert_eq!(snapshot.sessions[0].state, SessionState::ProjectDone);
    }

    fn idle(id: &str, state: SessionState, raw_state: &str, summary: &str) -> AgentSession {
        // Snapshots of unchanged test turns share their activity timestamp.
        // Tests exercising a new activity time set updated_at explicitly.
        static ACTIVITY: std::sync::OnceLock<SystemTime> = std::sync::OnceLock::new();
        AgentSession {
            id: id.into(),
            provider_session_id: id.into(),
            provider: Provider::OpenCode,
            runtime: Runtime::Host,
            kind: SessionKind::Background,
            name: id.into(),
            cwd: "/work".into(),
            state,
            summary: summary.into(),
            wake: None,
            raw_state: Some(raw_state.into()),
            pid: None,
            started_at: None,
            updated_at: Some(*ACTIVITY.get_or_init(SystemTime::now)),
            pull_requests: None,
            capabilities: BTreeSet::from([Capability::Inspect]),
        }
    }

    fn snapshot(sessions: Vec<AgentSession>) -> SessionSnapshot {
        SessionSnapshot {
            sessions,
            warnings: Vec::new(),
        }
    }

    #[test]
    fn mobile_reuses_only_saved_verdicts_for_the_exact_current_turn() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("verdicts.json");
        let session = idle(
            "mobile-saved-turn",
            SessionState::Completed,
            "idle",
            "Which option should I implement?",
        );
        record_in_store(
            &path,
            &session.id,
            Labelled {
                turn: turn_hash(&session, false),
                verdict: Verdict::NeedsInput,
                labelled_at_ms: now_ms(),
            },
        )
        .unwrap();
        let mut current = snapshot(vec![session.clone()]);
        assert!(apply_saved_at(&mut current, &path).contains(&session.id));
        assert_eq!(current.sessions[0].state, SessionState::NeedsInput);
        assert_eq!(
            current.sessions[0].raw_state.as_deref(),
            Some(ASKED_IN_MESSAGE)
        );
        let mut changed = session;
        changed.summary = "Implemented and tested.".into();
        let mut stale = snapshot(vec![changed]);
        assert!(apply_saved_at(&mut stale, &path).is_empty());
        assert_eq!(stale.sessions[0].state, SessionState::Completed);
    }

    #[test]
    fn live_background_work_outranks_a_question_in_the_last_message() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let classifier = TurnClassifier::new(
            |session| Ok(session.summary.clone()),
            move |tail, _held| {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(if tail.ends_with('?') {
                    Verdict::NeedsInput
                } else {
                    Verdict::Done
                })
            },
        );
        let sessions = vec![
            idle(
                "ask",
                SessionState::Working,
                "background: shell: next dev",
                "Which one?",
            ),
            idle(
                "watch",
                SessionState::Working,
                "background: wake-later Mon 09:00",
                "Nothing needs you.",
            ),
            idle("running", SessionState::Working, "busy", "Which one?"),
        ];
        classifier.apply(&mut snapshot(sessions.clone()));
        classifier.wait_for_idle();

        let mut next = snapshot(sessions);
        classifier.apply(&mut next);
        let states = next.sessions.iter().map(|s| s.state).collect::<Vec<_>>();
        assert_eq!(states, [SessionState::Working; 3]);
        assert_eq!(asked.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_held_session_is_never_needs_input_from_prose_whatever_the_verdict() {
        for verdict in [
            Verdict::NeedsInput,
            Verdict::Unclear,
            Verdict::Done,
            Verdict::ProjectDone,
        ] {
            for (state, raw, want) in [
                (
                    SessionState::Working,
                    "background: shell: build",
                    SessionState::Working,
                ),
                (
                    SessionState::Working,
                    "background: Code Mode script job_1",
                    SessionState::Working,
                ),
                (
                    SessionState::Working,
                    "background work",
                    SessionState::Working,
                ),
                (
                    SessionState::Scheduled,
                    "background: wake-later Mon: check",
                    SessionState::Scheduled,
                ),
            ] {
                let mut session = idle("held", state, raw, "Should I upload it? Say yes or no.");
                apply_verdict(&mut session, verdict);
                assert_eq!(session.state, want, "{verdict:?} on {raw}");
                assert_eq!(session.raw_state.as_deref(), Some(raw));
            }
        }
    }

    #[test]
    fn idle_turns_are_split_by_the_model_and_asked_once() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let classifier = TurnClassifier::new(
            |session| Ok(session.summary.clone()),
            move |tail, _held| {
                counter.fetch_add(1, Ordering::SeqCst);
                Ok(if tail.ends_with('?') {
                    Verdict::NeedsInput
                } else {
                    Verdict::Done
                })
            },
        );
        let sessions = vec![
            idle(
                "ask",
                SessionState::Completed,
                "managed_server",
                "Which one?",
            ),
            idle(
                "held",
                SessionState::NeedsInput,
                "waiting at prompt",
                "All tests pass.",
            ),
            idle(
                "perm",
                SessionState::NeedsInput,
                "permission requested",
                "Run rm?",
            ),
        ];

        let mut first = snapshot(sessions.clone());
        classifier.apply(&mut first);
        assert_eq!(first.sessions[0].state, SessionState::Completed);
        classifier.wait_for_idle();

        for _ in 0..2 {
            let mut next = snapshot(sessions.clone());
            classifier.apply(&mut next);
            let states = next.sessions.iter().map(|s| s.state).collect::<Vec<_>>();
            assert_eq!(
                states,
                [
                    SessionState::NeedsInput,
                    SessionState::TaskDone,
                    SessionState::NeedsInput,
                ]
            );
        }
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_new_turn_is_labelled_again_and_failures_are_not_retried() {
        // Repeated snapshots describe the same turn, even across a wall-clock
        // second boundary on a slow runner. Activity time is part of its hash.
        let updated_at = SystemTime::now();
        let turn = |summary| {
            let mut session = idle("one", SessionState::Completed, "", summary);
            session.updated_at = Some(updated_at);
            snapshot(vec![session])
        };
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let classifier = TurnClassifier::new(
            |session| Ok(session.summary.clone()),
            move |tail, _held| {
                counter.fetch_add(1, Ordering::SeqCst);
                if tail == "boom" {
                    bail!("no key")
                }
                Ok(Verdict::NeedsInput)
            },
        );
        for summary in ["boom", "boom", "Ready?", "Ready?"] {
            let mut next = turn(summary);
            classifier.apply(&mut next);
            classifier.wait_for_idle();
        }
        let mut last = turn("Ready?");
        classifier.apply(&mut last);
        assert_eq!(last.sessions[0].state, SessionState::NeedsInput);
        assert!(last.warnings.is_empty());
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_session_titled_summary_is_labelled_again_when_it_has_a_new_turn() {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&asked);
        let classifier = TurnClassifier::new(
            |session| Ok(session.summary.clone()),
            move |_, _| {
                // The first turn asked a question, the second one did not.
                Ok(if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                    Verdict::NeedsInput
                } else {
                    Verdict::Done
                })
            },
        );
        let now = SystemTime::now();
        let turn = |secs_ago: u64| {
            let mut session = idle("one", SessionState::Completed, "", "linkedin-outreach");
            session.updated_at = Some(now - Duration::from_secs(secs_ago));
            snapshot(vec![session])
        };
        classifier.apply(&mut turn(2_000));
        classifier.wait_for_idle();
        classifier.apply(&mut turn(1_000));
        classifier.wait_for_idle();
        let mut shown = turn(1_000);
        classifier.apply(&mut shown);
        assert_eq!(shown.sessions[0].state, SessionState::TaskDone);
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_held_turn_is_not_asked_and_is_judged_once_the_hold_ends() {
        let now = SystemTime::now();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&asked);
        let classifier = TurnClassifier::new(
            |session| Ok(session.summary.clone()),
            move |_, held| {
                log.lock().unwrap().push(held);
                Ok(if held {
                    Verdict::Done
                } else {
                    Verdict::NeedsInput
                })
            },
        );
        let turn = |state: SessionState, raw: &str| {
            let mut session = idle("one", state, raw, "Say so if you want me to stop.");
            session.updated_at = Some(now - Duration::from_secs(1_000));
            snapshot(vec![session])
        };
        // The turn ended before the background shell was registered.
        classifier.apply(&mut turn(SessionState::Completed, "idle"));
        classifier.wait_for_idle();
        let mut shown = turn(SessionState::Completed, "idle");
        classifier.apply(&mut shown);
        assert_eq!(shown.sessions[0].state, SessionState::NeedsInput);

        let held = || turn(SessionState::Working, "background: shell: python3 judge.py");
        classifier.apply(&mut held());
        classifier.wait_for_idle();
        let mut shown = held();
        classifier.apply(&mut shown);
        assert_eq!(shown.sessions[0].state, SessionState::Working);
        assert_eq!(*asked.lock().unwrap(), [false]);

        let mut ended = turn(SessionState::Completed, "idle");
        classifier.apply(&mut ended);
        assert_eq!(ended.sessions[0].state, SessionState::NeedsInput);
    }

    #[test]
    fn watched_verification_preserves_work_and_real_completion_after_the_hold_ends() {
        // Model outputs are injected: this tests state/cache integration, not
        // whether a live model follows the attention instructions.
        for (verdict, completed_state) in [
            (Verdict::Unclear, SessionState::NeedsInput),
            (Verdict::Done, SessionState::TaskDone),
            (Verdict::ProjectDone, SessionState::ProjectDone),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("verdicts.json");
            let classifier = TurnClassifier::new(
                |session| Ok(session.summary.clone()),
                move |_, _| Ok(verdict),
            )
            .with_store(path.clone());
            let mut session = idle(
                &format!("watched-verification-{verdict:?}"),
                SessionState::Working,
                "background: shell: verify-deploy",
                "The fix is deployed; watching verification and continuing automatically.",
            );
            let mut view = snapshot(vec![session.clone()]);
            classifier.apply(&mut view);
            classifier.wait_for_idle();
            classifier.apply(&mut view);
            assert_eq!(view.sessions[0].state, SessionState::Working);
            assert_eq!(view.sessions[0].raw_state, session.raw_state);

            // The mobile reader must preserve the same watcher priority.
            let mut saved = snapshot(vec![session.clone()]);
            assert!(apply_saved_at(&mut saved, &path).is_empty());
            assert_eq!(saved.sessions[0].state, SessionState::Working);

            // Ending the hold invalidates its verdict, then genuine delivered
            // task/project results regain their respective review states.
            session.state = SessionState::Completed;
            session.raw_state = Some("idle".into());
            let mut ended = snapshot(vec![session]);
            assert!(apply_saved_at(&mut ended, &path).is_empty());
            classifier.apply(&mut ended);
            classifier.wait_for_idle();
            classifier.apply(&mut ended);
            assert_eq!(ended.sessions[0].state, completed_state);
        }
    }

    #[test]
    fn an_automatic_followup_stays_background() {
        let classifier = TurnClassifier::new(
            |session| Ok(session.summary.clone()),
            |_, _| Ok(Verdict::Done),
        );
        let session = idle(
            "poll",
            SessionState::Working,
            "background: shell: poll.sh",
            "Two Ramp expenses were missing receipts…",
        );
        crate::last_message::remember_facts(
            &session.id,
            1,
            "I'm checking Ramp every few minutes and will submit the receipts as soon as they appear.",
        );
        let mut shown = snapshot(vec![session]);
        classifier.apply(&mut shown);
        classifier.wait_for_idle();
        classifier.apply(&mut shown);
        assert_eq!(shown.sessions[0].state, SessionState::Working);
        assert_eq!(
            shown.sessions[0].raw_state.as_deref(),
            Some("background: shell: poll.sh")
        );
    }

    #[test]
    fn a_restarted_dashboard_reuses_stored_verdicts() {
        let dir = std::env::temp_dir().join(format!("av-verdicts-{}", std::process::id()));
        let path = dir.join("turn-verdicts.json");
        let _ = std::fs::remove_dir_all(&dir);
        let asked = Arc::new(AtomicUsize::new(0));
        let classifier_asking = |asked: &Arc<AtomicUsize>| {
            let counter = Arc::clone(asked);
            TurnClassifier::new(
                |session| Ok(session.summary.clone()),
                move |_, _| {
                    counter.fetch_add(1, Ordering::SeqCst);
                    Ok(Verdict::NeedsInput)
                },
            )
            .with_store(path.clone())
        };
        let session = || snapshot(vec![idle("one", SessionState::Completed, "", "Which?")]);

        let first = classifier_asking(&asked);
        first.apply(&mut session());
        first.wait_for_idle();

        let restarted = classifier_asking(&asked);
        let mut shown = session();
        restarted.apply(&mut shown);
        assert_eq!(shown.sessions[0].state, SessionState::NeedsInput);
        restarted.wait_for_idle();
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_recorded_last_message_is_labelled_without_transcript_access() {
        let classifier = TurnClassifier::new(
            |session| crate::last_message::get(&session.id).context("no cached reply"),
            |tail, _held| {
                Ok(if tail.ends_with("Which branch?") {
                    Verdict::NeedsInput
                } else {
                    Verdict::Done
                })
            },
        );
        let mut session = idle(
            "codex:host:no-inspect",
            SessionState::Completed,
            "idle",
            "I looked",
        );
        session.capabilities.clear();
        crate::last_message::remember(&session.id, "I looked at both. Which branch?");
        let next = || snapshot(vec![session.clone()]);
        classifier.apply(&mut next());
        classifier.wait_for_idle();
        let mut shown = next();
        classifier.apply(&mut shown);
        assert_eq!(shown.sessions[0].state, SessionState::NeedsInput);
        assert!(shown.warnings.is_empty());
    }

    #[test]
    fn curl_config_values_are_escaped() {
        assert_eq!(curl_quote(r#"{"a":"b\nc"}"#), r#"{\"a\":\"b\\nc\"}"#);
    }
}
