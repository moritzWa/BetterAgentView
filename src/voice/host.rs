//! The real `VoiceHost`: the dashboard's latest sessions plus the control hub.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use anyhow::{anyhow, bail, Result};

use super::digest::Info;
use super::tools::{HistoryHit, HistoryQuery, Turn, VoiceHost};
use crate::adapters::DiscoveryRequest;
use crate::control::{ControlHub, RestorableSession};
use crate::domain::{AgentSession, Capability, Provider, Runtime, SessionKind, SessionState};

pub struct DashboardHost {
    control: ControlHub,
    sessions: Mutex<Vec<AgentSession>>,
    paused: crate::paused::PausedSessions,
    hidden: crate::hidden::HiddenSessions,
    /// Sessions closed during this call, gone from the list before the next refresh.
    closed: Mutex<HashSet<String>>,
    /// Sessions found by searching the history, by row id.
    found: Mutex<HashMap<String, RestorableSession>>,
    parents: Mutex<crate::session_tree::ParentLinks>,
    refresher: Mutex<Option<(SyncSender<DiscoveryRequest>, DiscoveryRequest)>>,
}

impl DashboardHost {
    pub fn new(
        control: ControlHub,
        paused: crate::paused::PausedSessions,
        hidden: crate::hidden::HiddenSessions,
    ) -> Arc<Self> {
        Arc::new(Self {
            control,
            sessions: Mutex::default(),
            paused,
            hidden,
            closed: Mutex::default(),
            found: Mutex::default(),
            parents: Mutex::new(
                crate::session_tree::ParentLinks::load_default().unwrap_or_default(),
            ),
            refresher: Mutex::default(),
        })
    }

    /// How a call asks the refresh worker for fresh sessions when the dashboard
    /// itself is busy in a session's own view.
    pub fn set_refresher(&self, sender: SyncSender<DiscoveryRequest>, request: DiscoveryRequest) {
        *self.refresher.lock().unwrap() = Some((sender, request));
    }

    /// The refresh worker and the dashboard call this whenever sessions refresh.
    pub fn publish(&self, sessions: &[AgentSession]) {
        if let Ok(mut view) = self.sessions.lock() {
            *view = sessions.to_vec();
        }
    }

    /// The session behind a row id. One started a moment ago is not in the
    /// dashboard's list yet, but its supervisor already knows it.
    fn session(&self, id: &str) -> Result<AgentSession> {
        if let Some(session) = self
            .sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.iter().find(|s| s.id == id).cloned())
        {
            return Ok(session);
        }
        let Some(provider_id) = id.strip_prefix("opencode:host:") else {
            bail!("that session is no longer in the dashboard");
        };
        let found = self
            .found
            .lock()
            .ok()
            .and_then(|found| found.get(id).cloned());
        Ok(AgentSession {
            id: id.to_owned(),
            provider_session_id: provider_id.to_owned(),
            provider: Provider::OpenCode,
            runtime: Runtime::Host,
            kind: SessionKind::Managed,
            name: found
                .as_ref()
                .map_or_else(|| provider_id.to_owned(), |hit| hit.name.clone()),
            cwd: found.map(|hit| hit.cwd).unwrap_or_default(),
            state: SessionState::Working,
            summary: String::new(),
            wake: None,
            raw_state: None,
            pid: None,
            started_at: None,
            updated_at: None,
            pull_requests: None,
            capabilities: BTreeSet::from([
                Capability::Inspect,
                Capability::Reply,
                Capability::Interrupt,
            ]),
        })
    }

    /// Stops the running turn, also of a session another session started.
    fn stop(&self, session: &AgentSession) -> Result<()> {
        match self.control.interrupt(session) {
            Ok(_) => Ok(()),
            Err(error) if format!("{error:#}").contains("not created by this supervisor") => {
                self.control.force_interrupt(session)
            }
            Err(error) => Err(error),
        }
    }

    /// The session to stop. Whether it can be is for the supervisor to say:
    /// it checks that the session is its own and that a turn is running.
    fn stoppable(&self, id: &str) -> Result<AgentSession> {
        let mut session = self.controllable(id)?;
        session.capabilities.insert(Capability::Interrupt);
        Ok(session)
    }

    /// The session to act on. One that is only in the history is brought back
    /// under BetterAgentView's control first, as restoring it from the picker does.
    fn controllable(&self, id: &str) -> Result<AgentSession> {
        let in_dashboard = self
            .sessions
            .lock()
            .ok()
            .is_some_and(|sessions| sessions.iter().any(|s| s.id == id));
        if !in_dashboard {
            let found = self
                .found
                .lock()
                .ok()
                .and_then(|found| found.get(id).cloned());
            if let Some(found) = found {
                self.control.adopt(&found)?;
            }
        }
        self.session(id)
    }

    /// The session to send words to. BetterAgentView writes only to OpenCode
    /// sessions it owns, and a row it lists without owning has no `Reply`.
    /// The developer asking the voice to message that one session is the
    /// consent, so it is adopted here, when asked, and not up front: every
    /// owned session is read on each refresh. The supervisor still decides
    /// whether the reply goes through, for example not while OpenCode waits on
    /// a question or permission prompt.
    /// The messages of one session that match `words`, best or newest first.
    fn search_one_session(
        &self,
        id: &str,
        words: &[String],
        request: &HistoryQuery,
    ) -> Result<(Vec<HistoryHit>, Option<String>)> {
        let indices = self.control.history_search_indices().unwrap_or_default();
        let mut note = None;
        if indices.is_empty() || indices.iter().any(|index| !index.is_ready()) {
            note = Some(
                "the index of conversations is still being built, so matching messages may be missing"
                    .to_owned(),
            );
        }
        let messages = indices
            .iter()
            .find_map(|index| {
                index
                    .matching_messages(id, words, request.recent, request.limit)
                    .ok()
                    .filter(|found| !found.is_empty())
            })
            .unwrap_or_default();
        let (all, _) = self.control.restorable_sessions();
        let (title, cwd, updated_ms) = match all.into_iter().find(|session| session.id == id) {
            Some(session) => (session.name, session.cwd, session.updated_at_ms),
            None => {
                let info = self
                    .infos()
                    .into_iter()
                    .find(|info| info.id == id)
                    .ok_or_else(|| anyhow!("that session is not in the history"))?;
                (info.title, info.cwd, info.updated_ms)
            }
        };
        if messages.is_empty() && note.is_none() {
            note = Some(
                "no message in that session matches those words; try other words, or read_session for the latest messages"
                    .to_owned(),
            );
        }
        Ok((
            vec![HistoryHit {
                id: id.to_owned(),
                title,
                cwd,
                updated_ms,
                snippet: String::new(),
                message: messages.first().cloned(),
                messages,
            }],
            note,
        ))
    }

    fn messageable(&self, id: &str) -> Result<AgentSession> {
        let mut session = self.controllable(id)?;
        if !needs_adoption(&session) {
            return Ok(session);
        }
        self.control.adopt(&RestorableSession {
            id: session.id.clone(),
            provider_session_id: session.provider_session_id.clone(),
            provider: session.provider.clone(),
            name: session.name.clone(),
            cwd: session.cwd.clone(),
            updated_at_ms: millis(session.updated_at),
            transcript: String::new(),
        })?;
        session.capabilities.insert(Capability::Reply);
        self.refresh();
        Ok(session)
    }
}

/// A listed OpenCode row without `Reply` that `messageable` adopts before a send.
fn needs_adoption(session: &AgentSession) -> bool {
    !session.capabilities.contains(&Capability::Reply)
        && session.provider == Provider::OpenCode
        && session.runtime == Runtime::Host
        && !matches!(
            session.raw_state.as_deref(),
            Some("question asked" | "permission requested")
        )
}

/// Whether `send_message` to this row goes through: it has `Reply`, or
/// `messageable` adopts it first. A row not owned by Agent View lacks `Reply`
/// until then, so the capability alone would flag it as unmessageable.
fn can_message(session: &AgentSession) -> bool {
    session.capabilities.contains(&Capability::Reply) || needs_adoption(session)
}

/// Whether the dashboard puts this row in its Scheduled section: scheduled,
/// and no descendant needs the person or is running.
fn scheduled_only(
    session: &AgentSession,
    sessions: &[AgentSession],
    parents: &HashMap<String, String>,
) -> bool {
    if !session.is_scheduled() {
        return false;
    }
    !sessions.iter().any(|child| {
        if child.state != SessionState::NeedsInput && child.state != SessionState::Working {
            return false;
        }
        let mut raw = &child.provider_session_id;
        for _ in 0..64 {
            let Some(parent) = parents.get(raw) else {
                return false;
            };
            if *parent == session.provider_session_id {
                return true;
            }
            raw = parent;
        }
        false
    })
}

/// The provider's reason, in words the voice can say.
fn needs_you_because(session: &AgentSession) -> Option<String> {
    if session.state != SessionState::NeedsInput {
        return None;
    }
    Some(
        match session.raw_state.as_deref() {
            Some(crate::turn_classifier::UNFINISHED_TURN) => {
                "its turn stopped without a completed result; review it or send a message to resume"
            }
            Some("turn failed" | "child turn failed") => {
                "its last turn failed; inspect the native error and existing job results before resuming authorized work; do not automatically retry policy blocks or uncertain writes"
            }
            Some("question asked") => {
                "it asked a question in OpenCode and waits for the answer there"
            }
            Some("permission requested") => "it waits for a permission to be approved in OpenCode",
            _ => "its last reply needs the developer's answer, approval or action",
        }
        .to_owned(),
    )
}

fn millis(time: Option<std::time::SystemTime>) -> u64 {
    time.and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

struct ContentHits {
    needle: String,
    phrase: bool,
    rows: HashMap<String, String>,
}

impl ContentHits {
    fn matches_word(&self, word: &str, id: &str) -> bool {
        !self.phrase && self.needle == word && self.rows.contains_key(id)
    }
}

impl VoiceHost for DashboardHost {
    fn infos(&self) -> Vec<Info> {
        let Ok(sessions) = self.sessions.lock() else {
            return Vec::new();
        };
        let paused = self.paused.paused();
        let parents = {
            let mut links = self.parents.lock().unwrap();
            links.reload_if_changed();
            links.links().clone()
        };
        let holds = crate::holds::default_holds_dir();
        let closed = self
            .closed
            .lock()
            .map(|closed| closed.clone())
            .unwrap_or_default();
        sessions
            .iter()
            .filter(|session| {
                session.provider == Provider::OpenCode
                    && session.runtime == Runtime::Host
                    && !closed.contains(&session.id)
            })
            .map(|session| {
                let facts = crate::last_message::facts_for(&session.id).unwrap_or_default();
                let subagents = sessions
                    .iter()
                    .filter(|child| {
                        child.state == SessionState::Working
                            && parents.get(&child.provider_session_id)
                                == Some(&session.provider_session_id)
                    })
                    .count();
                Info {
                    id: session.id.clone(),
                    title: session.name.clone(),
                    cwd: session.cwd.clone(),
                    state: session.state,
                    updated_ms: millis(session.updated_at),
                    last_user_ms: facts.last_user_ms,
                    tail: facts.tail,
                    doing: holds.as_deref().and_then(|root| {
                        crate::holds::live_hold(root, "opencode", &session.provider_session_id)
                    }),
                    subagents,
                    paused: paused.contains_key(&session.id),
                    scheduled: scheduled_only(session, &sessions, &parents),
                    top_level: !parents.contains_key(&session.provider_session_id),
                    can_message: can_message(session),
                    why: needs_you_because(session),
                }
            })
            .collect()
    }

    fn running_shells(&self, id: &str) -> Result<Vec<crate::opencode_supervisor::ShellSummary>> {
        self.control.running_shells(&self.session(id)?)
    }

    fn recent_turns(&self, id: &str, turns: usize) -> Result<Vec<Turn>> {
        let session = self.session(id)?;
        Ok(self
            .control
            .recent_turns(&session, turns)?
            .into_iter()
            .map(|turn| Turn {
                you: turn.you,
                it: turn.it,
                replies: turn.replies,
            })
            .collect())
    }

    fn search_history(&self, request: &HistoryQuery) -> Result<(Vec<HistoryHit>, Option<String>)> {
        let words = search_words(&request.query);
        if words.is_empty() {
            bail!("query needs words to look for");
        }
        if let Some(id) = &request.session {
            return self.search_one_session(id, &words, request);
        }
        let limit = request.limit;
        let (all, errors) = self.control.restorable_sessions();
        let sessions: Vec<RestorableSession> = all
            .into_iter()
            .filter(|session| session.provider == Provider::OpenCode)
            .collect();
        if sessions.is_empty() && !errors.is_empty() {
            bail!("the history could not be read: {}", errors.join("; "));
        }
        let indices = self.control.history_search_indices().unwrap_or_default();
        let mut note = None;
        if indices.is_empty() || indices.iter().any(|index| !index.is_ready()) {
            note = Some(
                "the index of conversations is still being built, so only titles and folders were searched"
                    .to_owned(),
            );
        }
        // Whole phrase first, then each word: the index matches literal text.
        let mut needles: Vec<(String, bool)> = Vec::new();
        if words.len() > 1 {
            needles.push((words.join(" "), true));
        }
        needles.extend(
            words
                .iter()
                .filter(|word| word.chars().count() >= 3)
                .map(|w| (w.clone(), false)),
        );
        let mut content = Vec::new();
        // Reuse each read-only connection and its page cache across query
        // words. Longer spoken queries must not reopen the index per word.
        let searchers: Vec<_> = indices
            .iter()
            .map(|index| index.open_searcher(Arc::new(std::sync::atomic::AtomicBool::new(false))))
            .collect();
        for (needle, phrase) in &needles {
            let mut found = HashMap::new();
            for (index, searcher) in indices.iter().zip(&searchers) {
                let Ok(searcher) = searcher else { continue };
                if let Ok(Some(rows)) = index.search_on(searcher, needle, &|| false) {
                    found.extend(rows.into_iter().map(|(id, hit)| (id, hit.snippet)));
                }
            }
            content.push(ContentHits {
                needle: needle.clone(),
                phrase: *phrase,
                rows: found,
            });
        }
        let mut scored: Vec<(usize, usize, &RestorableSession, String)> = Vec::new();
        let titles: HashMap<String, String> = self
            .infos()
            .into_iter()
            .map(|info| (info.id, info.title))
            .collect();
        for session in &sessions {
            let title = format!(
                "{} {}",
                session.name,
                titles.get(&session.id).map_or("", String::as_str)
            )
            .to_lowercase();
            let folder = session.cwd.to_string_lossy().to_lowercase();
            let mut words_hit = 0;
            let mut score = 0;
            for word in &words {
                let in_title = title.contains(word.as_str());
                let in_folder = folder.contains(word.as_str());
                let in_text = content
                    .iter()
                    .any(|hit| hit.matches_word(word, &session.id));
                if in_title || in_folder || in_text {
                    words_hit += 1;
                }
                score +=
                    usize::from(in_title) * 3 + usize::from(in_folder) + usize::from(in_text) * 2;
            }
            if content
                .iter()
                .any(|hit| hit.phrase && hit.rows.contains_key(&session.id))
            {
                score += 4;
            }
            let needed = words.len().div_ceil(2);
            if words_hit == 0 || (words.len() > 1 && words_hit < needed) {
                continue;
            }
            let snippet = content
                .iter()
                .filter_map(|hit| hit.rows.get(&session.id))
                .next()
                .cloned()
                .unwrap_or_default();
            scored.push((words_hit, score, session, snippet));
        }
        if request.recent {
            // Keep precise matches ahead of newer chats containing fewer words.
            scored.sort_by_key(|hit| std::cmp::Reverse((hit.0, hit.2.updated_at_ms, hit.1)));
        } else {
            scored
                .sort_by(|a, b| (b.0, b.1, b.2.updated_at_ms).cmp(&(a.0, a.1, a.2.updated_at_ms)));
        }
        scored.truncate(limit);
        let mut cache = self.found.lock().unwrap();
        let hits = scored
            .into_iter()
            .map(|(_, _, session, snippet)| {
                let message = indices
                    .iter()
                    .find_map(|index| index.matching_message(&session.id, &words).ok().flatten());
                if !snippet.is_empty() && message.is_none() {
                    note.get_or_insert_with(|| {
                        "Some matching-message context is unavailable until the index refreshes."
                            .to_owned()
                    });
                }
                cache.insert(session.id.clone(), session.clone());
                HistoryHit {
                    id: session.id.clone(),
                    title: titles
                        .get(&session.id)
                        .cloned()
                        .unwrap_or_else(|| session.name.clone()),
                    cwd: session.cwd.clone(),
                    updated_ms: session.updated_at_ms,
                    snippet,
                    message,
                    messages: Vec::new(),
                }
            })
            .collect();
        Ok((hits, note))
    }

    fn send_draft(&self, id: &str, text: &str) -> Result<()> {
        self.send(id, text)?;
        // The message went in as a new one; the draft it came from is emptied.
        crate::native_session::request_input(crate::native_session::InputRequest::ClearDraft);
        Ok(())
    }

    fn close(&self, id: &str) -> Result<String> {
        let session = self.stoppable(id)?;
        let working = self
            .sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.iter().find(|s| s.id == id).map(|s| s.state))
            == Some(SessionState::Working);
        let mut done = Vec::new();
        // Whatever the dashboard's list says, ask the server: a session that
        // was hidden before may still be running.
        match self.stop(&session) {
            Ok(()) => done.push("stopped it"),
            // Busy with a background wait or its own helpers, not with a turn.
            Err(error) if format!("{error:#}").contains("not currently working") => {
                done.push("it was between turns, so there was nothing to stop")
            }
            Err(error) if working => bail!(
                "it is still working and could not be stopped, so it was left in BetterAgentView: {error:#}"
            ),
            Err(_) => {}
        }
        self.hidden.hide_session(&session)?;
        if let Ok(mut closed) = self.closed.lock() {
            closed.insert(id.to_owned());
        }
        self.refresh();
        done.push(
            "removed it from BetterAgentView (its history is kept and search_history still finds it)",
        );
        Ok(done.join(" and "))
    }

    fn send(&self, id: &str, text: &str) -> Result<()> {
        let session = self.messageable(id)?;
        self.control.reply(&session, text).map(|_| ())
    }

    fn interrupt(&self, id: &str) -> Result<()> {
        let session = self.stoppable(id)?;
        self.stop(&session)
    }

    fn edit_last(&self, id: &str, text: &str) -> Result<()> {
        let session = self.messageable(id)?;
        self.control.edit_last_message(&session, text).map(|_| ())
    }

    fn refresh(&self) {
        if let Some((sender, request)) = self.refresher.lock().unwrap().as_ref() {
            let _ = sender.try_send(request.clone());
        }
    }

    fn pause_speech(&self, id: &str) {
        let session = self
            .sessions
            .lock()
            .ok()
            .and_then(|sessions| sessions.iter().find(|s| s.id == id).cloned());
        if let Some(session) = session {
            self.control.pause_speech(&session);
        }
    }

    fn start(&self, cwd: &Path, task: &str) -> Result<String> {
        let outcome = self.control.launch_with(
            Provider::OpenCode,
            None,
            task.to_owned(),
            Some(cwd.to_owned()),
            None,
        )?;
        match outcome.provider_session_hint {
            Some(id) => Ok(format!("opencode:host:{id}")),
            None => bail!("OpenCode started the session but did not say which one it is"),
        }
    }
}

/// The words of a spoken search worth looking for.
fn search_words(query: &str) -> Vec<String> {
    const SKIP: [&str; 14] = [
        "the",
        "a",
        "an",
        "of",
        "to",
        "in",
        "on",
        "for",
        "about",
        "that",
        "session",
        "chat",
        "conversation",
        "find",
    ];
    let mut words: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        let word: String = word
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase();
        if word.chars().count() >= 2 && !SKIP.contains(&word.as_str()) && !words.contains(&word) {
            words.push(word);
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// An OpenCode controller that replies only to sessions adopted first, as
    /// the real one does for sessions its supervisor does not own.
    struct OwnedOnly {
        adopted: Mutex<Vec<String>>,
        replies: Mutex<Vec<String>>,
        adopt_fails: bool,
        history: Vec<RestorableSession>,
        index: Option<crate::history_index::HistoryIndex>,
    }

    impl crate::control::ProviderController for OwnedOnly {
        fn provider(&self) -> Provider {
            Provider::OpenCode
        }

        fn restorable_sessions(&self) -> Result<Vec<RestorableSession>> {
            Ok(self.history.clone())
        }

        fn history_search_index(&self) -> Result<Option<crate::history_index::HistoryIndex>> {
            Ok(self.index.clone())
        }

        fn adopt(&self, session: &RestorableSession) -> Result<()> {
            if self.adopt_fails {
                bail!("OpenCode supervisor has no live owned server");
            }
            self.adopted
                .lock()
                .unwrap()
                .push(session.provider_session_id.clone());
            Ok(())
        }

        fn reply(
            &self,
            session: &AgentSession,
            prompt: &str,
        ) -> Result<crate::control::ControlOutcome> {
            if !self
                .adopted
                .lock()
                .unwrap()
                .contains(&session.provider_session_id)
            {
                bail!("refusing to control an OpenCode session not created by this supervisor");
            }
            self.replies.lock().unwrap().push(prompt.to_owned());
            Ok(crate::control::ControlOutcome {
                message: "sent".into(),
                provider_session_hint: None,
            })
        }
    }

    fn external_row(id: &str, state: SessionState, raw_state: Option<&str>) -> AgentSession {
        AgentSession {
            id: format!("opencode:host:{id}"),
            provider_session_id: id.into(),
            provider: Provider::OpenCode,
            runtime: Runtime::Host,
            kind: SessionKind::Interactive,
            name: "ads research".into(),
            cwd: "/work".into(),
            state,
            summary: String::new(),
            wake: None,
            raw_state: raw_state.map(str::to_owned),
            pid: None,
            started_at: None,
            updated_at: None,
            pull_requests: None,
            capabilities: BTreeSet::from([Capability::Inspect]),
        }
    }

    fn host_with(controller: Arc<OwnedOnly>, rows: &[AgentSession]) -> Arc<DashboardHost> {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "agentview-voice-host-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let mut control = ControlHub::new(crate::control::ControlHubConfig {
            claude_enabled: false,
            codex_enabled: false,
            claude_bin: String::new(),
            codex_bin: String::new(),
            docker_bin: String::new(),
            ssh_bin: String::new(),
            launch_provider: Provider::OpenCode,
            launch_cwd: dir.clone(),
            provider_io_enabled: true,
            yolo: false,
        })
        .unwrap();
        control.register_controller(controller).unwrap();
        let host = DashboardHost::new(
            control,
            crate::paused::PausedSessions::load(dir.join("paused.json")).unwrap(),
            crate::hidden::HiddenSessions::load(dir.join("hidden.json")).unwrap(),
        );
        host.publish(rows);
        host
    }

    fn controller(adopt_fails: bool) -> Arc<OwnedOnly> {
        Arc::new(OwnedOnly {
            adopted: Mutex::default(),
            replies: Mutex::default(),
            adopt_fails,
            history: Vec::new(),
            index: None,
        })
    }

    fn history_session(id: &str, title: &str, updated_at_ms: u64) -> RestorableSession {
        RestorableSession {
            id: format!("opencode:host:{id}"),
            provider_session_id: id.into(),
            provider: Provider::OpenCode,
            name: title.into(),
            cwd: "/work".into(),
            updated_at_ms,
            transcript: String::new(),
        }
    }

    #[test]
    fn recent_history_search_keeps_precise_titles_ahead_of_newer_partial_matches() {
        let query =
            "Google Workspace support contacted response hello verification account recovery";
        let mut fake = controller(false);
        Arc::get_mut(&mut fake).unwrap().history = vec![
            history_session(
                "ses_partial_newest",
                "Google Workspace support contacted response hello",
                400,
            ),
            history_session("ses_precise", query, 1),
            history_session(
                "ses_partial_middle",
                "Google Workspace support contacted response hello",
                300,
            ),
            history_session(
                "ses_partial_oldest",
                "Google Workspace support contacted response hello",
                200,
            ),
        ];
        let host = host_with(fake, &[]);
        let (hits, _) = host
            .search_history(&HistoryQuery {
                query: query.into(),
                session: None,
                recent: true,
                limit: 3,
            })
            .unwrap();
        assert_eq!(
            hits.iter().map(|hit| hit.id.as_str()).collect::<Vec<_>>(),
            [
                "opencode:host:ses_precise",
                "opencode:host:ses_partial_newest",
                "opencode:host:ses_partial_middle"
            ]
        );
    }

    #[test]
    fn history_search_uses_the_seventh_and_later_query_words() {
        let mut fake = controller(false);
        Arc::get_mut(&mut fake).unwrap().history = vec![
            history_session(
                "ses_common",
                "Google Workspace support contacted response hello",
                300,
            ),
            history_session(
                "ses_verification",
                "Google Workspace support contacted response hello verification",
                200,
            ),
            history_session(
                "ses_recovery",
                "Google Workspace support contacted response hello verification recovery",
                1,
            ),
        ];
        let host = host_with(fake, &[]);
        for (query, expected) in [
            (
                "Google Workspace support contacted response hello verification",
                "opencode:host:ses_verification",
            ),
            (
                "Google Workspace support contacted response hello verification recovery",
                "opencode:host:ses_recovery",
            ),
        ] {
            let (hits, _) = host
                .search_history(&HistoryQuery {
                    query: query.into(),
                    session: None,
                    recent: true,
                    limit: 1,
                })
                .unwrap();
            assert_eq!(hits.len(), 1, "{query}");
            assert_eq!(hits[0].id, expected, "{query}");
        }
    }

    /// Run only against a disposable, read-only copy of a real history index.
    /// Optional BAV_VOICE_INVENTORY is a JSON array of objects with id, name,
    /// cwd and updated_at_ms, allowing source metadata without committing it.
    #[test]
    #[ignore = "requires BAV_VOICE_INDEX, BAV_VOICE_SESSION and BAV_VOICE_QUERY"]
    fn real_index_voice_search_harness() {
        use std::hash::{Hash, Hasher};
        fn digest(value: &str) -> u64 {
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            value.hash(&mut hash);
            hash.finish()
        }
        let path = PathBuf::from(std::env::var_os("BAV_VOICE_INDEX").expect("BAV_VOICE_INDEX"));
        let query = std::env::var("BAV_VOICE_QUERY").expect("BAV_VOICE_QUERY");
        let session = std::env::var("BAV_VOICE_SESSION").expect("BAV_VOICE_SESSION");
        let session = if session.starts_with("opencode:host:") {
            session
        } else {
            format!("opencode:host:{session}")
        };
        let db = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let history = if let Some(inventory) = std::env::var_os("BAV_VOICE_INVENTORY") {
            let rows: serde_json::Value =
                serde_json::from_slice(&std::fs::read(inventory).unwrap()).unwrap();
            rows.as_array()
                .expect("inventory array")
                .iter()
                .map(|row| {
                    let id = row["id"].as_str().expect("inventory id");
                    let id = id.strip_prefix("opencode:host:").unwrap_or(id);
                    let mut session = history_session(
                        id,
                        row["name"].as_str().expect("inventory name"),
                        row["updated_at_ms"]
                            .as_u64()
                            .expect("inventory updated_at_ms"),
                    );
                    session.cwd = row["cwd"].as_str().expect("inventory cwd").into();
                    session
                })
                .collect::<Vec<_>>()
        } else {
            // OpenCode's index stores source IDs and their conversation roots,
            // not titles or folders. Preserve inventory and timestamps; use
            // neutral metadata so this fallback measures content search only.
            let mut statement = db
                .prepare("SELECT root, max(CAST(updated AS INTEGER)) FROM sessions GROUP BY root")
                .unwrap();
            let rows = statement
                .query_map([], |row| {
                    let id: String = row.get(0)?;
                    let updated: u64 = row.get(1)?;
                    let id = id.strip_prefix("opencode:host:").unwrap_or(&id);
                    Ok(history_session(id, "History session", updated))
                })
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            rows
        };
        assert!(
            history.iter().any(|row| row.id == session),
            "target missing from inventory"
        );
        let index = crate::history_index::HistoryIndex::for_test_file(path);
        assert!(index.is_ready(), "index is not ready");
        let tool_args = std::env::var("BAV_VOICE_TOOL_ARGS").ok().map(|args| {
            let args: serde_json::Value =
                serde_json::from_str(&args).expect("BAV_VOICE_TOOL_ARGS must be JSON");
            assert!(args.is_object(), "BAV_VOICE_TOOL_ARGS must be an object");
            args
        });
        let selected = tool_args.as_ref().map(|_| {
            let selected = history.iter().find(|row| row.id == session).unwrap();
            let mut row =
                external_row(&selected.provider_session_id, SessionState::Completed, None);
            row.name = selected.name.clone();
            row.cwd = selected.cwd.clone();
            row
        });
        let mut fake = controller(false);
        let fixture = Arc::get_mut(&mut fake).unwrap();
        fixture.history = history;
        fixture.index = Some(index);
        let host = host_with(fake, &[]);
        if let Some(selected) = selected {
            host.publish(&[selected]);
        }
        let tools = super::super::tools::Tools::with_clock(host.clone(), Arc::new(|| 0));
        tools.set_viewing(Some(session.clone()));
        if let Some(args) = tool_args {
            // Register the real selected row's s1 handle and title before
            // accepting model-provided session selectors. Only the read-only
            // search tool is dispatched; arguments never select a tool name.
            let _ = tools.notes();
            let result = tools.run("search_history", &args);
            println!("VOICE_TOOL_RESULT {result}");
            return;
        }
        for iteration in 0..5 {
            for scoped in [false, true] {
                let request = HistoryQuery {
                    query: query.clone(),
                    session: scoped.then(|| session.clone()),
                    recent: true,
                    limit: 5,
                };
                let started = std::time::Instant::now();
                let (hits, note) = host.search_history(&request).unwrap();
                let elapsed = started.elapsed();
                let summary: Vec<_> = hits
                    .iter()
                    .map(|hit| {
                        let passage =
                            serde_json::to_string(&(&hit.snippet, &hit.message, &hit.messages))
                                .unwrap();
                        (
                            &hit.id,
                            hit.messages
                                .iter()
                                .map(|message| &message.matched.id)
                                .collect::<Vec<_>>(),
                            digest(&passage),
                        )
                    })
                    .collect();
                eprintln!("host iteration={iteration} scoped={scoped} elapsed_us={} hits={summary:?} note={} target_rank={:?}",
                    elapsed.as_micros(), note.is_some(), hits.iter().position(|hit| hit.id == session));
                let mut args = serde_json::json!({
                    "query": query, "sort": "recent", "limit": 5,
                });
                if scoped {
                    args["session"] = serde_json::json!("this");
                }
                let started = std::time::Instant::now();
                let result = tools.run("search_history", &args);
                let elapsed = started.elapsed();
                assert!(result.get("error").is_none(), "Tools search failed");
                let count = result["sessions"].as_array().expect("Tools sessions").len();
                assert_eq!(count, hits.len());
                eprintln!("tools iteration={iteration} scoped={scoped} elapsed_us={} hits={count} result_hash={:016x}",
                    elapsed.as_micros(), digest(&result.to_string()));
            }
        }
    }

    #[test]
    fn a_scheduled_session_is_put_away_unless_a_descendant_needs_attention() {
        let parent = external_row("ses_parent", SessionState::Scheduled, None);
        let child = external_row("ses_child", SessionState::Scheduled, None);
        let mut grandchild = external_row("ses_grand", SessionState::Completed, None);
        let links = HashMap::from([
            ("ses_child".to_owned(), "ses_parent".to_owned()),
            ("ses_grand".to_owned(), "ses_child".to_owned()),
        ]);
        let mut rows = vec![parent.clone(), child.clone(), grandchild.clone()];
        assert!(scheduled_only(&parent, &rows, &links));
        assert!(!scheduled_only(&grandchild, &rows, &links));
        for state in [SessionState::Working, SessionState::NeedsInput] {
            grandchild.state = state;
            rows[2] = grandchild.clone();
            assert!(!scheduled_only(&parent, &rows, &links), "{state:?}");
            assert!(!scheduled_only(&child, &rows, &links), "{state:?}");
        }
    }

    #[test]
    fn sending_to_a_listed_session_agent_view_does_not_own_adopts_it_first() {
        for state in [SessionState::NeedsInput, SessionState::Working] {
            let fake = controller(false);
            let host = host_with(fake.clone(), &[external_row("ses_a", state, None)]);
            host.send("opencode:host:ses_a", "yes, go ahead").unwrap();
            assert_eq!(*fake.adopted.lock().unwrap(), ["ses_a"]);
            assert_eq!(*fake.replies.lock().unwrap(), ["yes, go ahead"]);
        }
    }

    #[test]
    fn sessions_the_voice_does_not_message_are_not_adopted() {
        let fake = controller(false);
        let host = host_with(
            fake.clone(),
            &[
                external_row("ses_a", SessionState::Completed, None),
                external_row("ses_b", SessionState::Completed, None),
            ],
        );
        host.send("opencode:host:ses_a", "hi").unwrap();
        assert_eq!(*fake.adopted.lock().unwrap(), ["ses_a"]);
    }

    #[test]
    fn a_session_waiting_on_an_opencode_prompt_is_not_adopted() {
        let fake = controller(false);
        let host = host_with(
            fake.clone(),
            &[external_row(
                "ses_a",
                SessionState::NeedsInput,
                Some("question asked"),
            )],
        );
        let error = host.send("opencode:host:ses_a", "yes").unwrap_err();
        assert!(format!("{error:#}").contains("reply authority was not granted"));
        assert!(fake.adopted.lock().unwrap().is_empty());
    }

    #[test]
    fn rows_that_a_send_would_adopt_are_not_flagged_unmessageable() {
        for state in [
            SessionState::NeedsInput,
            SessionState::Working,
            SessionState::Completed,
        ] {
            let host = host_with(controller(false), &[external_row("ses_a", state, None)]);
            assert!(host.infos()[0].can_message, "{state:?}");
        }
        let blocked = host_with(
            controller(false),
            &[external_row(
                "ses_a",
                SessionState::NeedsInput,
                Some("question asked"),
            )],
        );
        assert!(!blocked.infos()[0].can_message);
    }

    #[test]
    fn a_failed_adoption_reports_its_own_error() {
        let host = host_with(
            controller(true),
            &[external_row("ses_a", SessionState::Completed, None)],
        );
        let error = host.send("opencode:host:ses_a", "yes").unwrap_err();
        assert!(format!("{error:#}").contains("no live owned server"));
    }

    #[test]
    fn one_query_word_hit_does_not_count_for_other_words_or_sessions() {
        let hit = ContentHits {
            needle: "speed".into(),
            phrase: false,
            rows: HashMap::from([("voice".into(), "speed 0.7 to 1.5".into())]),
        };
        assert!(hit.matches_word("speed", "voice"));
        assert!(!hit.matches_word("range", "voice"));
        assert!(!hit.matches_word("speed", "unrelated"));
        let phrase = ContentHits {
            phrase: true,
            ..hit
        };
        assert!(!phrase.matches_word("speed", "voice"));
    }

    #[test]
    fn spoken_searches_keep_the_words_that_name_something() {
        assert_eq!(
            search_words("Find the session about library digitization pilot"),
            ["library", "digitization", "pilot"]
        );
        assert_eq!(search_words("the a of"), Vec::<String>::new());
        assert_eq!(search_words("pilot, pilot!"), ["pilot"]);
    }

    #[test]
    fn failed_turn_guidance_does_not_prescribe_blind_continuation() {
        for raw in ["turn failed", "child turn failed"] {
            let row = external_row("ses_failed", SessionState::NeedsInput, Some(raw));
            let why = needs_you_because(&row).unwrap();
            assert!(why.contains("inspect the native error and existing job results"));
            assert!(why.contains("authorized work"));
            assert!(why.contains("do not automatically retry policy blocks or uncertain writes"));
            assert!(!why.contains("\"continue\""));
            assert!(!why.contains("developer's answer"));
        }
    }
}
