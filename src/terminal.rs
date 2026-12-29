use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::io::{self, Stdout};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender, TryRecvError, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Context, Result};
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags, MouseButton,
    MouseEventKind, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::adapters::{DiscoveryEngine, DiscoveryRequest};
use crate::aliases::SessionAliases;
use crate::app::{
    hidden_picker_rows_for_height, App, AppAction, ComposerMode, CursorMovement, Overlay,
    SelectionKey, SESSION_PAGE_SIZE,
};
use crate::control::{ControlHub, ControlOutcome, LaunchPresentation, RestorableSession};
use crate::domain::{AgentSession, Capability, Provider, SessionSnapshot};
use crate::hidden::HiddenSessions;
use crate::migration::{MigrationClient, MigrationOutcome, MigrationRegistry, MigrationRequest};
use crate::theme::{ColorScheme, SchemeWatcher, ThemePreference};
use crate::ui;

// Apply a burst of already-buffered terminal input before drawing. Holding an
// arrow key can otherwise enqueue hundreds of repeat events, each of which
// would repaint a frame that the user will never see and can saturate a remote
// terminal or tmux pane.
const MAX_READY_EVENTS_PER_TICK: usize = 256;
// Terminals without bracketed paste (including the legacy Windows console,
// where crossterm cannot enable it) deliver a paste as plain keystrokes, with
// every line break arriving as Enter. A key that arrives within this gap of the
// previous one continues the same burst. Human keystrokes are further apart,
// while a paste split into chunks by ssh or tmux arrives well inside it.
const PASTE_BURST_GAP: Duration = Duration::from_millis(30);
// How long an Enter waits for more input before it counts as a typed submit.
// A pasted line break has the rest of the clipboard right behind it.
const PASTE_ENTER_LOOKAHEAD: Duration = Duration::from_millis(8);
const LAUNCH_DISCOVERY_RETRY_INTERVAL: Duration = Duration::from_millis(250);
/// How long the selection rests on a row before its hidden native client is
/// switched to it. Holding an arrow key moves on well within this.
const NATIVE_PREVIEW_DELAY: Duration = Duration::from_millis(150);
const LAUNCH_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(5);
const REVEAL_DISCOVERY_TIMEOUT: Duration = Duration::from_secs(30);
/// How long an open waits on the dashboard for the hidden native client to
/// draw the session before reporting that it is not ready. Never fall back to
/// a synchronous switch: a slow server would then block dashboard input.
const DEFERRED_OPEN_TIMEOUT: Duration = Duration::from_secs(2);
/// How often the dashboard checks whether a deferred open can go ahead.
const DEFERRED_OPEN_POLL: Duration = Duration::from_millis(5);

/// A session the user just unhid; select its row as soon as a refresh lists it.
struct PendingReveal {
    session_id: String,
    deadline: Instant,
}

/// An open waiting for the hidden native client to draw the session, so it
/// never shows the screen that client painted before. Any key cancels it.
struct PendingOpen {
    session_id: String,
    since: Instant,
    deadline: Instant,
}

#[derive(Debug, PartialEq, Eq)]
enum OpenReadiness {
    Waiting,
    TimedOut,
    Ready,
}

impl PendingOpen {
    fn readiness(&self, ready: Option<bool>, now: Instant) -> OpenReadiness {
        match ready {
            Some(false) if now < self.deadline => OpenReadiness::Waiting,
            Some(false) => OpenReadiness::TimedOut,
            _ => OpenReadiness::Ready,
        }
    }
}
const LAUNCH_ANIMATION_INTERVAL: Duration = Duration::from_millis(120);
const LIVE_SESSION_ANIMATION_INTERVAL: Duration = Duration::from_millis(550);
const LOADING_ANIMATION_INTERVAL: Duration = Duration::from_millis(90);
/// Held frontends publish their screen every 250 ms; checking more often
/// keeps a reply's "working" within one publish of the keypress.
const SCREEN_STATUS_INTERVAL: Duration = Duration::from_millis(100);
/// How long after a held screen stops showing a running turn to refresh, so
/// the provider has written the finished turn that discovery reads.
const SCREEN_IDLE_REFRESH_DELAY: Duration = Duration::from_millis(300);
const LAUNCH_SPINNER: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];

#[derive(Clone, Debug, Eq, PartialEq)]
struct PendingLaunch {
    provider: Provider,
    provider_session_id: String,
    known_session_ids: BTreeSet<String>,
    deadline: Instant,
    /// Where the cursor was when the task was sent. A session that shows up
    /// seconds later takes the cursor only if the user has not moved it.
    selection_at_launch: Option<Option<SelectionKey>>,
}

#[derive(Debug, Eq, PartialEq)]
struct PendingLaunchIntent {
    provider: Provider,
    provider_session_id: String,
    known_session_ids: BTreeSet<String>,
}

#[derive(Debug, Default)]
struct ActionEffect {
    refresh: bool,
    pending_launch: Option<PendingLaunchIntent>,
    completed_visibility: Option<bool>,
    load_models: Option<Provider>,
    hide_session_ids: Vec<String>,
    session_alias: Option<(String, String)>,
}

#[derive(Debug)]
struct LaunchWorkerResult {
    sequence: u64,
    provider: Provider,
    model: Option<String>,
    prompt: String,
    known_session_ids: BTreeSet<String>,
    selection_at_launch: Option<SelectionKey>,
    result: Result<ControlOutcome, String>,
}

#[derive(Debug)]
struct LaunchJob {
    sequence: u64,
    provider: Provider,
    model: Option<String>,
    prompt: String,
    cwd: Option<PathBuf>,
    host: Option<String>,
    known_session_ids: BTreeSet<String>,
    selection_at_launch: Option<SelectionKey>,
}

#[derive(Debug)]
struct MigrationWorkerResult {
    sequence: u64,
    request: MigrationRequest,
    result: Result<MigrationOutcome, String>,
}

pub struct MigrationServices {
    client: MigrationClient,
    registry: MigrationRegistry,
}

impl MigrationServices {
    pub fn new(client: MigrationClient, registry: MigrationRegistry) -> Self {
        Self { client, registry }
    }
}

/// Use the local durable-wake helper, without cancelling or rewriting its brief.
fn save_schedule_visibility(
    app: &App,
    session_id: &str,
    defer: Option<&str>,
) -> anyhow::Result<String> {
    use crate::process::{CommandRequest, CommandRunner, ProcessRunner};
    let session = app
        .snapshot
        .sessions
        .iter()
        .find(|s| s.id == session_id)
        .context("session is no longer visible")?;
    let home = std::env::var_os("HOME").context("HOME is not set")?;
    let script = PathBuf::from(home).join(".claude/scripts/wake-later.py");
    anyhow::ensure!(script.is_file(), "wake-later.py is not installed");
    let mut args = vec![script.to_string_lossy().into_owned()];
    match defer {
        None => args.extend(["keep".into(), session.provider_session_id.clone()]),
        Some("") => args.extend(["defer-session".into(), session.provider_session_id.clone()]),
        Some(value) => {
            let (when, text) = value
                .split_once(char::is_whitespace)
                .context("use /defer +2d <what to check>, or /defer for an existing reminder")?;
            anyhow::ensure!(
                !text.trim().is_empty(),
                "include what the agent should check"
            );
            args.extend([
                "defer".into(),
                session.provider_session_id.clone(),
                session.cwd.to_string_lossy().into_owned(),
                when.into(),
                text.trim().into(),
            ]);
        }
    }
    let output = ProcessRunner.run(&CommandRequest::new("python3", args))?;
    anyhow::ensure!(output.status == 0, "{}", output.stderr_lossy());
    Ok(if defer.is_some() {
        "Deferred until its next reminder."
    } else {
        "Kept in main list. Reminders unchanged."
    }
    .into())
}

/// Persist a pause the screen already shows, then show what the registry
/// actually holds, so a failed save puts the row back where it was.
fn save_pause(
    app: &mut App,
    paused_sessions: &crate::paused::PausedSessions,
    session_id: &str,
    paused: bool,
) {
    let saved = paused_sessions.set(session_id, paused);
    if let Err(error) = &saved {
        app.set_notice(format!("failed to save pause: {error:#}"));
    }
    app.set_paused(paused_sessions.paused());
    if saved.is_err() || !paused {
        app.select_and_reveal_session(session_id);
    }
}

/// Persist a directory pause the screen already shows. A failed save puts
/// the rows back.
fn save_pause_many(
    app: &mut App,
    paused_sessions: &crate::paused::PausedSessions,
    session_ids: &[String],
) {
    let saved = paused_sessions.set_many(session_ids, true);
    if let Err(error) = &saved {
        app.set_notice(format!("failed to save pause: {error:#}"));
    }
    app.set_paused(paused_sessions.paused());
    if saved.is_err() {
        if let Some(first) = session_ids.first() {
            app.select_and_reveal_session(first);
        }
    }
}

/// Persist a manual move the screen already shows, then reload what the
/// registry holds, so a failed save puts the rows back.
fn save_sort_keys(
    app: &mut App,
    paused_sessions: &crate::paused::PausedSessions,
    session_order: &crate::order::SessionOrder,
    paused: bool,
    keys: &[(String, u64)],
) {
    let saved = if paused {
        paused_sessions.set_paused_at(keys)
    } else {
        session_order.set(keys)
    };
    if let Err(error) = saved {
        app.set_notice(format!("failed to save order: {error:#}"));
    }
    let selected = app.selected_session().map(|session| session.id.clone());
    app.set_paused(paused_sessions.paused());
    app.set_sort_keys(session_order.sort_keys());
    if let Some(session_id) = selected {
        app.select_and_reveal_session(&session_id);
    }
}

enum RestorableJob {
    Fresh(
        Box<FreshInventoryRequest>,
        Vec<RestorableSession>,
        Vec<String>,
    ),
    List(
        u64,
        Vec<crate::history_index::HistoryIndex>,
        Box<crate::app::PickerInventorySeed>,
    ),
    Retire(Box<crate::app::PreparedPickerInventory>),
    Fallback(u64, Box<crate::app::PreparedPickerInventory>, Vec<String>),
    RebaseFinal(
        u64,
        Box<crate::app::PreparedPickerInventory>,
        Vec<String>,
        Box<crate::app::PickerInventoryRebase>,
    ),
    Catalog(crate::history_index::HistoryIndex),
}

enum RestorableUpdate {
    #[cfg(test)]
    Initial(u64, Vec<RestorableSession>, Vec<String>),
    Fallback(u64, Vec<RestorableSession>, Vec<String>),
    Prepared(u64, Box<crate::app::PreparedPickerInventory>, Vec<String>),
    Provisional(u64, Box<crate::app::PreparedPickerInventory>),
    RebasedFinal(u64, Box<crate::app::PreparedPickerInventory>, Vec<String>),
    Catalog(Vec<RestorableSession>),
}

// Bound merge CPU independently of the input-poll cadence. Return to the
// outer loop after at most four 64-row chunks, even on a very fast machine.
const INITIAL_CHUNKS_PER_TICK: usize = 4;
const INITIAL_SLICE_BUDGET: Duration = Duration::from_millis(2);

/// One initial inventory belongs to one opening of the picker. Keeping the
/// iterator here makes receiving a 15k-row result constant work on the UI thread.
struct InitialRestorables {
    generation: u64,
    sessions: std::vec::IntoIter<RestorableSession>,
    errors: Vec<String>,
}

#[derive(Default)]
struct PendingRestorables {
    provisional: Option<(u64, Box<crate::app::PreparedPickerInventory>)>,
    rebase: Option<RestorableJob>,
    prepared: Option<(u64, Box<crate::app::PreparedPickerInventory>, Vec<String>)>,
    fallback: Option<(u64, Box<crate::app::PreparedPickerInventory>, Vec<String>)>,
    retired: VecDeque<Box<crate::app::PreparedPickerInventory>>,
    initial: Option<InitialRestorables>,
    catalog: VecDeque<RestorableSession>,
}

impl PendingRestorables {
    fn receive(&mut self, app: &App, update: RestorableUpdate) {
        let replaces_catalog = matches!(&update, RestorableUpdate::Prepared(..));
        match update {
            RestorableUpdate::Provisional(generation, prepared) => {
                if app.overlay != Overlay::HiddenPicker
                    || generation != app.picker_load_generation()
                    || !app.restorable_loading
                    || self.prepared.is_some()
                {
                    self.retired.push_back(prepared);
                } else if let Some((_, old)) = self.provisional.replace((generation, prepared)) {
                    self.retired.push_back(old);
                }
            }
            RestorableUpdate::Prepared(generation, prepared, errors)
            | RestorableUpdate::RebasedFinal(generation, prepared, errors) => {
                crate::perf!(
                    "picker-inventory-received",
                    "generation={} rows={}",
                    generation,
                    prepared.source_len()
                );
                if app.overlay != Overlay::HiddenPicker
                    || generation != app.picker_load_generation()
                    || !app.restorable_loading
                {
                    self.retired.push_back(prepared);
                    return;
                }
                if let Some((_, provisional)) = self.provisional.take() {
                    self.retired.push_back(provisional);
                }
                // Discard only deltas preceding this worker snapshot, never
                // later Catalog messages received in the same UI tick.
                if replaces_catalog {
                    self.catalog.clear();
                }
                if let Some((_, old, _)) = self.prepared.replace((generation, prepared, errors)) {
                    self.retired.push_back(old);
                }
            }
            RestorableUpdate::Fallback(generation, sessions, errors) => {
                if app.overlay == Overlay::HiddenPicker
                    && generation == app.picker_load_generation()
                    && app.restorable_loading
                {
                    // Preserve Catalog messages that followed the original
                    // Prepared update while fallback was materialized off-UI.
                    self.initial = Some(InitialRestorables {
                        generation,
                        sessions: sessions.into_iter(),
                        errors,
                    });
                }
            }
            #[cfg(test)]
            RestorableUpdate::Initial(generation, sessions, errors) => {
                if app.overlay == Overlay::HiddenPicker
                    && generation == app.picker_load_generation()
                    && app.restorable_loading
                {
                    // The serial worker's Initial snapshot includes preceding
                    // catalog notifications. Do not replay older metadata over it.
                    self.catalog.clear();
                    self.initial = Some(InitialRestorables {
                        generation,
                        sessions: sessions.into_iter(),
                        errors,
                    });
                }
            }
            RestorableUpdate::Catalog(sessions) => self.catalog.extend(sessions),
        }
    }

    fn tick(&mut self, app: &mut App) -> bool {
        let started = Instant::now();
        self.tick_with_budget(app, || started.elapsed() < INITIAL_SLICE_BUDGET)
    }

    /// At most 256 initial rows per outer iteration, with a wall budget checked
    /// between 64-row chunks. Drawing/ranking/input still happen once per tick.
    fn tick_with_budget(&mut self, app: &mut App, mut more_time: impl FnMut() -> bool) -> bool {
        if let Some((generation, mut prepared)) = self.provisional.take() {
            let adopted = generation == app.picker_load_generation()
                && app.adopt_provisional_inventory(&mut prepared);
            self.retired.push_back(prepared);
            if adopted {
                return true;
            }
        }
        if let Some((generation, mut prepared, errors)) = self.prepared.take() {
            let current = app.overlay == Overlay::HiddenPicker
                && generation == app.picker_load_generation()
                && app.restorable_loading;
            let adopted = current && app.adopt_picker_inventory(&mut prepared);
            if adopted {
                self.initial = None;
                app.finish_restorable_load(&errors);
            } else if current {
                if let Some(context) = app.take_inventory_rebase() {
                    self.rebase = Some(RestorableJob::RebaseFinal(
                        generation,
                        prepared,
                        errors,
                        Box::new(context),
                    ));
                    return false;
                }
                // Reconstruct raw rows on the worker, not by extracting a
                // 15k B-tree on the UI thread. Input remains live meanwhile.
                self.fallback = Some((generation, prepared, errors));
                return false;
            }
            self.retired.push_back(prepared);
            if adopted {
                return true;
            }
        }
        if app.overlay != Overlay::HiddenPicker {
            self.initial = None;
            self.catalog.clear();
            return false;
        }
        if let Some(initial) = self.initial.as_mut() {
            if initial.generation != app.picker_load_generation() {
                self.initial = None;
                return false;
            }
            let mut changed = false;
            for chunk in 0..INITIAL_CHUNKS_PER_TICK {
                if chunk > 0 && !more_time() {
                    break;
                }
                changed |= app.merge_initial_batch(&mut initial.sessions) > 0;
                if initial.sessions.len() == 0 {
                    let initial = self.initial.take().unwrap();
                    app.finish_restorable_load(&initial.errors);
                    return true;
                }
            }
            return changed;
        }
        // A catalog notification must not overtake the initial first-wins load.
        if app.restorable_loading {
            return false;
        }
        let batch = self.catalog.len().min(64);
        app.merge_catalog_batch(self.catalog.drain(..batch)) > 0
    }

    fn take_fallback_job(&mut self) -> Option<RestorableJob> {
        self.fallback.take().map(|(generation, prepared, errors)| {
            RestorableJob::Fallback(generation, prepared, errors)
        })
    }

    fn input_poll_delay(&self, pending_open: bool, picker_pending: bool) -> Duration {
        // An owned queue is runnable work, not an I/O wait. Poll zero still
        // visits the normal input reader on EVERY bounded outer iteration.
        if self.initial.is_some() || self.prepared.is_some() || self.provisional.is_some() {
            Duration::ZERO
        } else if pending_open {
            DEFERRED_OPEN_POLL
        } else if picker_pending || !self.catalog.is_empty() {
            Duration::from_millis(4)
        } else {
            Duration::from_millis(50)
        }
    }
}

#[derive(Default)]
struct CatalogCache {
    entries: Vec<(
        crate::history_index::HistoryIndex,
        i64,
        BTreeMap<String, RestorableSession>,
    )>,
}

impl CatalogCache {
    fn update(
        &mut self,
        index: &crate::history_index::HistoryIndex,
    ) -> Result<Vec<RestorableSession>> {
        self.refresh(index, true)
    }

    fn refresh(
        &mut self,
        index: &crate::history_index::HistoryIndex,
        deltas: bool,
    ) -> Result<Vec<RestorableSession>> {
        let Some(generation) = index.catalog_generation()? else {
            return Ok(Vec::new());
        };
        let known = self.entries.iter().position(|(old, _, _)| old == index);
        if known.is_some_and(|n| self.entries[n].1 == generation) {
            return Ok(Vec::new());
        }
        let catalog: BTreeMap<_, _> = index
            .file_sessions()?
            .into_iter()
            .map(|s| (s.id.clone(), s))
            .collect();
        let changed = catalog
            .iter()
            .filter(|(id, s)| {
                deltas && known.map_or(true, |n| self.entries[n].2.get(*id) != Some(*s))
            })
            .map(|(_, s)| s.clone())
            .collect();
        if let Some(n) = known {
            self.entries[n] = (index.clone(), generation, catalog);
        } else {
            self.entries.push((index.clone(), generation, catalog));
        }
        Ok(changed)
    }
}

fn cached_inventory(catalogs: &CatalogCache) -> BTreeMap<String, RestorableSession> {
    // Deduplicate borrowed IDs explicitly in catalog precedence order, then
    // bulk-build the sorted map. No duplicate-value collection ambiguity and
    // no growing B-tree entry lookup for every cached row.
    let mut seen = HashSet::new();
    catalogs
        .entries
        .iter()
        .flat_map(|(_, _, rows)| rows.values())
        .filter(|row| seen.insert(row.id.as_str()))
        .map(|row| (row.id.clone(), row.clone()))
        .collect()
}

/// The searched index snapshot can supply useful rows without waiting for
/// unrelated providers. It is provisional: only the fresh union closes EOF.
fn publish_cached_inventory(
    catalogs: &mut CatalogCache,
    generation: u64,
    indices: Vec<crate::history_index::HistoryIndex>,
    seed: crate::app::PickerInventorySeed,
    results: &mpsc::Sender<RestorableUpdate>,
) -> Option<FreshInventoryRequest> {
    let started = Instant::now();
    let mut errors = Vec::new();
    for index in indices {
        if let Err(error) = catalogs.refresh(&index, false) {
            errors.push(error.to_string());
        }
    }
    let cached = cached_inventory(catalogs);
    crate::perf!(
        "picker-inventory-cached-ready",
        "generation={} indices={} cached_rows={}",
        generation,
        catalogs.entries.len(),
        cached.len()
    );
    if !cached.is_empty() {
        let rows = cached.len();
        let prepared = Box::new(seed.clone().prepare(cached.into_values().collect()));
        crate::perf!(
            "picker-inventory-provisional",
            "generation={} rows={} took={:?}",
            generation,
            rows,
            started.elapsed()
        );
        if results
            .send(RestorableUpdate::Provisional(generation, prepared))
            .is_err()
        {
            return None;
        }
    }
    Some(FreshInventoryRequest {
        generation,
        seed,
        errors,
    })
}

struct ActiveCachedOpening {
    generation: u64,
    seed: crate::app::PickerInventorySeed,
    late_errors: Vec<String>,
}

struct FreshInventoryRequest {
    generation: u64,
    seed: crate::app::PickerInventorySeed,
    errors: Vec<String>,
}

#[derive(Default)]
struct FreshInventoryQueue {
    // Latest opening only. Reopening cannot create unbounded provider jobs.
    pending: Option<FreshInventoryRequest>,
    stop: bool,
}

fn publish_final_inventory(
    catalogs: &CatalogCache,
    request: FreshInventoryRequest,
    sessions: Vec<RestorableSession>,
    errors: Vec<String>,
    results: &mpsc::Sender<RestorableUpdate>,
) {
    let FreshInventoryRequest {
        generation,
        seed,
        errors: mut cached_errors,
    } = request;
    cached_errors.extend(errors);
    let mut fresh: BTreeMap<_, _> = sessions.into_iter().map(|s| (s.id.clone(), s)).collect();
    let mut sessions = cached_inventory(catalogs);
    // append is a sorted merge and takes the appended (fresh) metadata on
    // conflicts. Cached-only IDs remain, without 13k growing entry lookups.
    sessions.append(&mut fresh);
    let prepared = Box::new(seed.prepare_final(sessions.into_values().collect()));
    let _ = results.send(RestorableUpdate::Prepared(
        generation,
        prepared,
        cached_errors,
    ));
}

/// Provider inventory and catalog diffs share one off-UI worker. Only changed
/// catalog rows return to the UI, where they are merged in bounded batches.
struct RestorableWorker {
    jobs: Option<mpsc::Sender<RestorableJob>>,
    updates: mpsc::Receiver<RestorableUpdate>,
    worker: Option<thread::JoinHandle<()>>,
    fresh_worker: Option<thread::JoinHandle<()>>,
    fresh_queue: Arc<(Mutex<FreshInventoryQueue>, Condvar)>,
    latest: Arc<AtomicU64>,
}

impl RestorableWorker {
    fn start(control: ControlHub) -> Self {
        Self::start_with_fresh(
            move || control.restorable_sessions(),
            CatalogCache::default(),
        )
    }

    fn start_with_fresh(
        mut fresh: impl FnMut() -> (Vec<RestorableSession>, Vec<String>) + Send + 'static,
        mut catalogs: CatalogCache,
    ) -> Self {
        let (jobs, requests) = mpsc::channel();
        let (results, updates) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let fresh_queue = Arc::new((Mutex::new(FreshInventoryQueue::default()), Condvar::new()));
        let fresh_input = fresh_queue.clone();
        let fresh_output = jobs.clone();
        let fresh_latest = latest.clone();
        let fresh_worker = thread::spawn(move || loop {
            let (lock, ready) = &*fresh_input;
            let mut queue = lock.lock().unwrap();
            while queue.pending.is_none() && !queue.stop {
                queue = ready.wait(queue).unwrap();
            }
            if queue.stop {
                break;
            }
            let request = queue.pending.take().unwrap();
            drop(queue);
            if request.generation != fresh_latest.load(Ordering::SeqCst) {
                continue;
            }
            // Held-provider benchmark hooks belong immediately here, not in
            // input handling or the cached-index inventory worker.
            crate::perf!(
                "picker-inventory-fresh-start",
                "generation={}",
                request.generation
            );
            let started = Instant::now();
            let (sessions, errors) = fresh();
            crate::perf!(
                "picker-inventory-fresh-done",
                "generation={} rows={} errors={} fresh={:?}",
                request.generation,
                sessions.len(),
                errors.len(),
                started.elapsed()
            );
            if request.generation == fresh_latest.load(Ordering::SeqCst)
                && fresh_output
                    .send(RestorableJob::Fresh(Box::new(request), sessions, errors))
                    .is_err()
            {
                break;
            }
        });
        let inventory_fresh_queue = fresh_queue.clone();
        let inventory_latest = latest.clone();
        let worker = thread::spawn(move || {
            let mut active: Option<ActiveCachedOpening> = None;
            while let Ok(job) = requests.recv() {
                match job {
                    RestorableJob::List(generation, indices, seed) => {
                        if generation != inventory_latest.load(Ordering::SeqCst) {
                            continue;
                        }
                        crate::perf!(
                            "picker-inventory-list-start",
                            "generation={} indices={} cached_indices={}",
                            generation,
                            indices.len(),
                            catalogs.entries.len()
                        );
                        active = Some(ActiveCachedOpening {
                            generation,
                            seed: (*seed).clone(),
                            late_errors: Vec::new(),
                        });
                        if let Some(request) = publish_cached_inventory(
                            &mut catalogs,
                            generation,
                            indices,
                            *seed,
                            &results,
                        ) {
                            if generation == inventory_latest.load(Ordering::SeqCst) {
                                let (lock, ready) = &*inventory_fresh_queue;
                                lock.lock().unwrap().pending = Some(request);
                                ready.notify_one();
                            }
                        }
                    }
                    RestorableJob::Fresh(mut request, sessions, errors) => {
                        if request.generation == inventory_latest.load(Ordering::SeqCst) {
                            if let Some(opening) = active
                                .take()
                                .filter(|opening| opening.generation == request.generation)
                            {
                                request.errors.extend(opening.late_errors);
                            }
                            publish_final_inventory(
                                &catalogs, *request, sessions, errors, &results,
                            );
                        }
                    }
                    RestorableJob::Retire(prepared) => drop(prepared),
                    RestorableJob::RebaseFinal(generation, prepared, errors, context) => {
                        let prepared = Box::new((*prepared).rebase_final(*context));
                        let _ = results
                            .send(RestorableUpdate::RebasedFinal(generation, prepared, errors));
                    }
                    RestorableJob::Fallback(generation, prepared, errors) => {
                        let sessions = (*prepared).into_fallback();
                        let _ =
                            results.send(RestorableUpdate::Fallback(generation, sessions, errors));
                    }
                    RestorableJob::Catalog(index) => {
                        if let Some(opening) = active.as_mut().filter(|opening| {
                            opening.generation == inventory_latest.load(Ordering::SeqCst)
                        }) {
                            let known = |catalogs: &CatalogCache| {
                                catalogs
                                    .entries
                                    .iter()
                                    .find(|(old, _, _)| old == &index)
                                    .map(|(_, generation, rows)| (*generation, rows.len()))
                            };
                            let before = known(&catalogs);
                            match catalogs.refresh(&index, false) {
                                Ok(_) => {
                                    let after = known(&catalogs);
                                    crate::perf!(
                                        "picker-inventory-late-catalog",
                                        "generation={} ready={} before={:?} after={:?} path={}",
                                        opening.generation,
                                        index.is_ready(),
                                        before,
                                        after,
                                        index.path().display()
                                    );
                                    if before != after {
                                        // The index may first become available AFTER List
                                        // captured its indices. Publish it while fresh
                                        // providers are still pending, not as a blocked
                                        // Catalog delta. Do not enqueue another fresh job.
                                        let _ = publish_cached_inventory(
                                            &mut catalogs,
                                            opening.generation,
                                            Vec::new(),
                                            opening.seed.clone(),
                                            &results,
                                        );
                                    }
                                }
                                Err(error) => {
                                    opening.late_errors.push(error.to_string());
                                    crate::perf!("restorable-catalog", "failed: {error:#}");
                                }
                            }
                        } else {
                            match catalogs.update(&index) {
                                Ok(changed) if !changed.is_empty() => {
                                    let _ = results.send(RestorableUpdate::Catalog(changed));
                                }
                                Ok(_) => {}
                                Err(error) => {
                                    crate::perf!("restorable-catalog", "failed: {error:#}")
                                }
                            }
                        }
                    }
                }
            }
        });
        Self {
            jobs: Some(jobs),
            updates,
            worker: Some(worker),
            fresh_worker: Some(fresh_worker),
            fresh_queue,
            latest,
        }
    }

    fn send(&self, job: RestorableJob) {
        if let RestorableJob::List(generation, ..) = &job {
            self.latest.store(*generation, Ordering::SeqCst);
        }
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }
}

impl Drop for RestorableWorker {
    fn drop(&mut self) {
        let (lock, ready) = &*self.fresh_queue;
        {
            let mut queue = lock.lock().unwrap();
            queue.stop = true;
            queue.pending = None;
        }
        ready.notify_one();
        self.jobs = None;
        if let Some(worker) = self.fresh_worker.take() {
            let _ = worker.join();
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run_dashboard(
    engine: &DiscoveryEngine,
    request: &DiscoveryRequest,
    refresh_interval: Duration,
    control: &ControlHub,
    hidden_sessions: HiddenSessions,
    paused_sessions: crate::paused::PausedSessions,
    session_order: crate::order::SessionOrder,
    last_harness: crate::last_harness::LastHarness,
    last_view: crate::last_view::LastView,
    session_aliases: SessionAliases,
    migrations: MigrationServices,
    theme_preference: ThemePreference,
    color_scheme: ColorScheme,
    mouse_hover: bool,
    ssh_targets: crate::adapters::SshTargetList,
) -> Result<()> {
    let dashboard_started = Instant::now();
    let mut first_draw_logged = false;
    let MigrationServices {
        client: migration_client,
        registry: migration_registry,
    } = migrations;
    let (refresh_tx, refresh_rx) = mpsc::sync_channel(1);
    let (snapshot_tx, snapshot_rx) = mpsc::channel::<(SessionSnapshot, bool)>();
    let (models_tx, models_rx) = mpsc::channel::<ModelLoad>();
    let (launch_tx, launch_rx) = mpsc::channel::<LaunchWorkerResult>();
    let (migration_tx, migration_rx) = mpsc::channel::<MigrationWorkerResult>();
    let restorable_worker = RestorableWorker::start(control.clone());
    let mut restorable_pending = PendingRestorables::default();
    let (history_worker, history_index_rx) = crate::history_index::Worker::start(control.clone());
    let voice_host = control.provider_io_enabled().then(|| {
        crate::voice::host::DashboardHost::new(
            control.clone(),
            paused_sessions.clone(),
            hidden_sessions.clone(),
        )
    });
    if let Some(host) = &voice_host {
        host.set_refresher(
            refresh_tx.clone(),
            discovery_request_for_pending_launch(request, None),
        );
    }
    let worker_voice = voice_host.clone();
    let worker_engine = (*engine).clone();
    let worker_control = control.clone();
    let worker_hidden_sessions = hidden_sessions.clone();
    let worker_session_aliases = session_aliases.clone();
    let turn_classifier = crate::turn_classifier::TurnClassifier::from_env(control);
    let turn_labels = turn_classifier
        .clone()
        .map(|classifier| move || classifier.labelled());
    let _refresh_worker = thread::spawn(move || {
        let mut first_refresh = true;
        while let Ok(worker_request) = refresh_rx.recv() {
            let refresh_started = Instant::now();
            let partial_sender = snapshot_tx.clone();
            let mut snapshot = if first_refresh {
                worker_engine.discover_progressively(
                    &worker_request,
                    |partial, completed, total| {
                        let _span = crate::perf_log::span("partial-callback");
                        // Not enriched: enrichment asks every provider's server
                        // and costs about as much as the whole discovery, and
                        // the complete snapshot that follows is enriched.
                        let mut partial = partial.clone();
                        if !worker_request.include_external {
                            worker_control.retain_owned(&mut partial);
                        }
                        worker_hidden_sessions.filter_snapshot(&mut partial);
                        if let Err(error) = worker_session_aliases.reload() {
                            partial
                                .warnings
                                .push(format!("failed to reload local session names: {error:#}"));
                        }
                        worker_session_aliases.apply_snapshot(&mut partial);
                        if let Some(classifier) = &turn_classifier {
                            classifier.apply(&mut partial);
                        }
                        partial.warnings.push(format!(
                            "loading remaining providers… ({completed}/{total})"
                        ));
                        let _ = partial_sender.send((partial, false));
                    },
                )
            } else {
                worker_engine.discover(&worker_request)
            };
            let enrich_started = Instant::now();
            worker_control.enrich(&mut snapshot);
            crate::perf!(
                "refresh",
                "discover={} enrich={} sessions={}",
                crate::perf_log::ms(refresh_started.elapsed() - enrich_started.elapsed()),
                crate::perf_log::ms(enrich_started.elapsed()),
                snapshot.sessions.len(),
            );
            if !worker_request.include_external {
                worker_control.retain_owned(&mut snapshot);
            }
            worker_hidden_sessions.filter_snapshot(&mut snapshot);
            if let Err(error) = worker_session_aliases.reload() {
                snapshot
                    .warnings
                    .push(format!("failed to reload local session names: {error:#}"));
            }
            worker_session_aliases.apply_snapshot(&mut snapshot);
            if let Some(classifier) = &turn_classifier {
                classifier.apply(&mut snapshot);
            }
            if let Some(host) = &worker_voice {
                host.publish(&snapshot.sessions);
            }
            if snapshot_tx.send((snapshot, true)).is_err() {
                break;
            }
            first_refresh = false;
        }
    });

    let mut initial = SessionSnapshot::default();
    initial.warnings.push("loading provider sessions…".into());
    let mut app = App::with_launch_targets(
        initial,
        request.include_completed,
        control.default_launch_provider(),
        control.launch_targets(),
    );
    app.load_directory_groups()?;
    app.enable_async_picker_search();
    app.start_loading();
    if control.provider_io_enabled() && crate::onboarding::take_first_task().unwrap_or(false) {
        app.start_new_session(None);
        app.paste_input("Describe this folder without changing any files");
    }
    if control.provider_io_enabled() && crate::onboarding::take_tour().unwrap_or(false) {
        let after_tour = app.overlay.clone();
        app.open_tour();
        app.tour_return = after_tour;
    }
    app.set_yolo(control.yolo_enabled(), control.yolo_supported_providers());
    app.set_paused(paused_sessions.paused());
    app.set_sort_keys(session_order.sort_keys());
    if let Err(error) = last_harness.forget_exceptional() {
        crate::perf_log::event("last_harness_cleanup_failed", format_args!("{error:#}"));
    }
    app.do_not_remember = last_harness.policy().clone();
    app.ssh_targets = ssh_targets;
    app.remembered_models = last_harness.models().into_iter().collect();
    app.launch_model = app.remembered_models.get(&app.launch_provider).cloned();
    if let Ok(links) = crate::session_tree::ParentLinks::load_default() {
        app.session_parents_from(links);
    }
    let model_cache = crate::model_catalog::ModelCache::load_default().ok();
    let opencode_models = crate::model_catalog::OpenCodeModelState::load_default().ok();
    if let Some(cache) = &model_cache {
        app.model_cache = cache.all();
        app.model_labels = cache.all_labels();
    }
    if let Some(state) = &opencode_models {
        app.set_opencode_pins(state.pins());
    }
    if app
        .launch_target()
        .is_some_and(|target| target.supports_model)
    {
        schedule_model_load(
            control.clone(),
            app.launch_provider.clone(),
            models_tx.clone(),
        );
    }
    app.set_view_mode(last_view.startup_view());
    if control.provider_io_enabled() {
        if let Ok(opens) = crate::search_opens::SearchOpens::load_default() {
            app.set_search_opens(opens);
        }
    }
    // Until the saved row is found (or the user moves), the cursor is the
    // default first row, which must not overwrite the saved one.
    let mut restore_selection = last_view.session_id();
    let mut saved_selection = restore_selection.clone();
    app.work_roots = crate::work_view::WorkRoots::load_default()?;
    let work_store = crate::work_view::WorkViewStore::load_default()?;
    let work_scope = work_store.read()?;
    app.set_scope(work_scope, None);
    work_store.watch_native(work_scope);
    app.color_scheme = color_scheme;
    crate::theme::set_terminal_scheme(color_scheme);
    let scheme_watcher = SchemeWatcher::spawn(theme_preference);
    // A fixture never reaches a provider, so its usage is the fixture's.
    let fixture_usage = control.fixture_usage();
    let usage_watcher = if fixture_usage.is_some() || !control.provider_io_enabled() {
        None
    } else {
        crate::usage::UsageWatcher::spawn()
    };
    if let Some(usage) = fixture_usage {
        app.usage = usage;
        app.usage_history = control.fixture_usage_history();
    }
    // The queue is local files, so it is read in every mode except a fixture
    // that has not asked for a queue directory of its own.
    let queue_watcher =
        if control.provider_io_enabled() || std::env::var_os("AGENT_BOUNCER_DIR").is_some() {
            crate::queue::QueueWatcher::spawn()
        } else {
            None
        };
    // Cua sandbox disk use, measured on its own low-priority thread. Local
    // files only, so a fixture can opt in with AGENTVIEW_VM_DISK=1.
    let vm_disk_watcher = if control.provider_io_enabled()
        || std::env::var_os("AGENTVIEW_VM_DISK").is_some_and(|value| value == "1")
    {
        crate::vm_disk::VmDiskWatcher::spawn()
    } else {
        None
    };
    let mut vm_disk_noticed: HashSet<String> = HashSet::new();
    let voice = voice_host
        .as_ref()
        .map(|host| crate::voice::VoiceService::new(host.clone()));
    app.voice_hint = voice.is_some() && !crate::voice::config::hint_seen();
    if let Some(voice) = &voice {
        install_voice_hook(voice);
    }
    let mut voice_notice: Option<String> = None;
    let demo_voice = control.fixture_voice();
    let mut demo_call_started: Option<Instant> = None;
    let mut usage_minute = 0;
    let mut last_queue_second = 0;
    let mut terminal = TerminalSession::enter()?;
    terminal.set_mouse(true);
    let initial_size = terminal.terminal.size()?;
    app.set_session_page_size(session_page_size_for_terminal(
        initial_size.height,
        app.usage.len(),
        app.usage_expanded,
    ));
    app.set_hidden_picker_rows(hidden_picker_rows_for_height(initial_size.height));
    let mut last_refresh = Instant::now();
    let mut current_request = request.clone();
    let mut refresh_in_flight = false;
    let mut refresh_after_current = false;
    let mut pending_launch: Option<PendingLaunch> = None;
    let mut pending_launch_retry_at: Option<Instant> = None;
    let mut pending_reveal: Option<PendingReveal> = None;
    let mut hide_history: Vec<HiddenUndo> = Vec::new();
    let mut latest_launch_sequence = 0u64;
    let mut launching_provider: Option<Provider> = None;
    let mut latest_migration_sequence = 0u64;
    let mut migrating_target: Option<Provider> = None;
    let mut migrating_move = false;
    let mut launch_animation_tick = 0usize;
    let mut next_launch_animation = Instant::now();
    let mut next_live_animation = Instant::now() + LIVE_SESSION_ANIMATION_INTERVAL;
    let mut next_loading_animation = Instant::now() + LOADING_ANIMATION_INTERVAL;
    let mut next_screen_status = Instant::now();
    let mut screen_working = std::collections::BTreeSet::<String>::new();
    let mut refresh_after_screen_idle: Option<Instant> = None;
    let running_poll = control
        .provider_io_enabled()
        .then(|| RunningPoll::spawn(control.clone()));
    let mut running_sessions = BTreeMap::<Provider, BTreeSet<String>>::new();
    let mut classifier_labels = turn_labels.as_ref().map_or(0, |labels| labels());
    let mut needs_draw = true;
    let mut picker_warmed = false;
    let mut input_burst = InputBurst::default();
    let mut event_reader = MetaArrowReader::default();
    schedule_refresh(
        &refresh_tx,
        &discovery_request_for_pending_launch(&current_request, pending_launch.as_ref()),
        &mut refresh_in_flight,
    )?;
    let warm_control = control.clone();
    let _warm_worker = thread::spawn(move || warm_control.warm_native_clients());
    let mut preview_candidate: Option<(String, Instant)> = None;
    let mut previewed_row: Option<(String, u64)> = None;
    let mut pending_open: Option<PendingOpen> = None;
    let _focus_registration = crate::session_focus::register().ok();
    watchdog::spawn();

    let mut dashboard_publisher = crate::dashboard_snapshot::Publisher::new();
    let result = 'dashboard: loop {
        watchdog::set_phase(watchdog::Phase::Updates);
        let update = crate::update_check::newer_version();
        if update != app.update_available {
            app.update_available = update;
            if let Ok(size) = terminal.terminal.size() {
                app.set_session_page_size(
                    session_page_size_for_terminal(
                        size.height,
                        app.usage.len(),
                        app.usage_expanded,
                    )
                    .saturating_sub(usize::from(app.update_available.is_some()))
                    .max(1),
                );
            }
            needs_draw = true;
        }
        if let Ok(scope) = work_store.read() {
            if scope != app.scope {
                pending_open = None;
                pending_reveal = None;
                pending_launch = None;
                let native = app.scope_native_return.take();
                let target = app.set_scope(scope, native);
                work_store.watch_native(scope);
                terminal.terminal.draw(|frame| ui::render(frame, &app))?;
                terminal.set_title(&ui::terminal_title(&app));
                if let Some(session_id) = target {
                    dispatch_action(
                        &mut terminal,
                        &mut app,
                        AppAction::Open { session_id },
                        control,
                    );
                }
                needs_draw = true;
                continue;
            }
        }
        loop {
            match snapshot_rx.try_recv() {
                Ok((mut snapshot, complete)) => {
                    if let Some(pending) = pending_launch.as_ref() {
                        if let Some(launched) = snapshot.sessions.iter().find(|session| {
                            session.provider == pending.provider
                                && session.provider_session_id == pending.provider_session_id
                        }) {
                            if launched.state.is_idle() && !current_request.include_completed {
                                current_request.include_completed = true;
                                app.reveal_completed_after_launch();
                            }
                        }
                    }
                    if !current_request.include_completed {
                        snapshot.sessions.retain(|session| !session.state.is_idle());
                    }
                    if !current_request.include_interactive {
                        snapshot.sessions.retain(|session| {
                            session.kind != crate::domain::SessionKind::Interactive
                                || pending_launch.as_ref().is_some_and(|pending| {
                                    session.provider == pending.provider
                                        && session.provider_session_id
                                            == pending.provider_session_id
                                })
                        });
                    }
                    // A refresh whose worker filtered it before a hide was
                    // saved must not bring the hidden row back.
                    hidden_sessions.filter_snapshot(&mut snapshot);
                    crate::adapters::apply_background_screens(&mut snapshot);
                    // A refresh that read a session just before its turn
                    // started must not put the row back to idle.
                    crate::adapters::apply_running_sessions(&mut snapshot, &running_sessions);
                    let changed = snapshot != app.snapshot;
                    crate::perf!(
                        "startup",
                        "snapshot sessions={} complete={complete} since_start={}",
                        snapshot.sessions.len(),
                        crate::perf_log::ms(dashboard_started.elapsed())
                    );
                    app.replace_snapshot(snapshot);
                    if let Some(id) = restore_selection.as_deref() {
                        if app.select_and_reveal_session(id) || complete {
                            restore_selection = None;
                        }
                    }
                    if let Some(session_id) = resolve_pending_reveal(
                        &mut app,
                        &mut pending_reveal,
                        complete,
                        Instant::now(),
                    ) {
                        if let Some(session) = app
                            .session_by_id(&session_id)
                            .filter(|session| control.native_open_ready(session) == Some(false))
                        {
                            control.preview(session);
                            previewed_row =
                                Some((session_id.clone(), control.preview_generation()));
                        }
                        crate::perf!("open-deferred", "session={session_id} from=reveal");
                        pending_open = Some(PendingOpen {
                            session_id,
                            since: Instant::now(),
                            deadline: Instant::now() + DEFERRED_OPEN_TIMEOUT,
                        });
                    }
                    if select_pending_launch(&mut app, pending_launch.as_ref()).is_some() {
                        pending_launch = None;
                        pending_launch_retry_at = None;
                    }
                    if complete {
                        app.finish_loading();
                        refresh_in_flight = false;
                        last_refresh = Instant::now();
                        if let Some(pending) = pending_launch.as_ref() {
                            if Instant::now() < pending.deadline {
                                pending_launch_retry_at =
                                    Some(Instant::now() + LAUNCH_DISCOVERY_RETRY_INTERVAL);
                            } else {
                                app.set_notice(
                                    "task launched, but its provider record is not visible yet; press ctrl+l to retry",
                                );
                                pending_launch = None;
                                pending_launch_retry_at = None;
                            }
                        }
                    }
                    // Relative ages are computed while drawing. A completed
                    // refresh must repaint even if provider bytes are
                    // identical, otherwise the visible age can freeze.
                    needs_draw |= changed || complete;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    break 'dashboard Err(anyhow!("provider refresh worker stopped unexpectedly"));
                }
            }
        }
        loop {
            match models_rx.try_recv() {
                Ok((provider, auth_available, result)) => {
                    app.set_models_auth_available(&provider, auth_available);
                    // Labels with no models came from a failed load; keep the
                    // saved ones rather than blanking every name.
                    let (result, labels) = match result {
                        Ok((models, labels)) => {
                            let labels = (!labels.is_empty()).then_some(labels);
                            (Ok(models), labels)
                        }
                        Err(error) => (Err(error), None),
                    };
                    if let Some(labels) = &labels {
                        app.set_model_labels(provider.clone(), labels.clone());
                    }
                    app.set_available_models(provider.clone(), result);
                    if let (Some(cache), Some(models)) =
                        (&model_cache, app.model_cache.get(&provider))
                    {
                        if let Err(error) =
                            cache.save_with_labels(&provider, models, labels.as_ref())
                        {
                            crate::perf!("models", "failed to cache models: {error:#}");
                        }
                    }
                    remember_model_change(&mut app, &last_harness, opencode_models.as_ref());
                    needs_draw = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        while let Ok(update) = restorable_worker.updates.try_recv() {
            restorable_pending.receive(&app, update);
        }
        needs_draw |= restorable_pending.tick(&mut app);
        if let Some(job) = restorable_pending.rebase.take() {
            restorable_worker.send(job);
        }
        if let Some(job) = restorable_pending.take_fallback_job() {
            restorable_worker.send(job);
        }
        for retired in restorable_pending.retired.drain(..) {
            restorable_worker.send(RestorableJob::Retire(retired));
        }
        while let Ok(update) = history_index_rx.try_recv() {
            if update.index.is_file_index() {
                restorable_worker.send(RestorableJob::Catalog(update.index.clone()));
            }
            app.apply_history_index_update(Some(update));
            needs_draw = true;
        }
        if app.poll_picker_search() {
            needs_draw = true;
        }
        let mut completed_launch_needs_refresh = false;
        loop {
            match launch_rx.try_recv() {
                Ok(completed) => {
                    completed_launch_needs_refresh = true;
                    if completed.sequence == latest_launch_sequence {
                        launching_provider = None;
                        match completed.result {
                            Ok(outcome) => {
                                app.set_notice(outcome.message);
                                pending_launch =
                                    outcome.provider_session_hint.map(|provider_session_id| {
                                        PendingLaunch {
                                            provider: completed.provider,
                                            provider_session_id,
                                            known_session_ids: completed.known_session_ids,
                                            selection_at_launch: Some(
                                                completed.selection_at_launch,
                                            ),
                                            deadline: Instant::now() + LAUNCH_DISCOVERY_TIMEOUT,
                                        }
                                    });
                                pending_launch_retry_at = None;
                            }
                            Err(error)
                                if control.supports_authentication(&completed.provider)
                                    && looks_like_authentication_error(&error) =>
                            {
                                app.require_authentication(
                                    completed.provider,
                                    completed.model,
                                    completed.prompt,
                                    error,
                                );
                            }
                            Err(error) => app.set_notice(format!("launch failed: {error}")),
                        }
                    }
                    needs_draw = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        let mut completed_migration_needs_refresh = false;
        loop {
            match migration_rx.try_recv() {
                Ok(completed) => {
                    if completed.sequence == latest_migration_sequence {
                        migrating_target = None;
                        match completed.result {
                            Ok(outcome) => {
                                let warning_count = outcome.warnings.len();
                                match migration_registry.record(&completed.request, &outcome) {
                                    Ok(_) => {
                                        let alias_result = session_aliases.set_for_id(
                                            &outcome.normalized_id,
                                            &completed.request.name,
                                        );
                                        match alias_result {
                                            Ok(_) if completed.request.is_move()
                                                && outcome.session_id == completed.request.source.provider_session_id => {
                                                app.set_notice(format!(
                                                    "moved {} to {}",
                                                    completed.request.name,
                                                    completed.request.cwd.display(),
                                                ));
                                            }
                                            Ok(_) if completed.request.is_move() => {
                                                let notice = remove_moved_source(
                                                    &mut app,
                                                    control,
                                                    &hidden_sessions,
                                                    &completed.request,
                                                );
                                                app.set_notice(notice);
                                            }
                                            Ok(_) => app.set_notice(format!(
                                                "migrated to {} as {}{}",
                                                completed.request.target.label(),
                                                completed.request.name,
                                                if warning_count == 0 {
                                                    String::new()
                                                } else {
                                                    format!(" · {warning_count} warning{}", if warning_count == 1 { "" } else { "s" })
                                                }
                                            )),
                                            Err(error) => app.set_notice(format!(
                                                "migration succeeded, but its local name could not be saved: {error:#}"
                                            )),
                                        }
                                        pending_launch = Some(PendingLaunch {
                                            provider: completed.request.target,
                                            provider_session_id: outcome.session_id,
                                            known_session_ids: BTreeSet::new(),
                                            selection_at_launch: None,
                                            deadline: Instant::now() + LAUNCH_DISCOVERY_TIMEOUT,
                                        });
                                        pending_launch_retry_at = None;
                                        completed_migration_needs_refresh = true;
                                    }
                                    Err(error) => app.set_notice(format!(
                                        "migration succeeded, but BetterAgentView could not index it: {error:#}"
                                    )),
                                }
                            }
                            Err(error) => app.set_notice(format!("migration failed: {error}")),
                        }
                    }
                    needs_draw = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        if completed_migration_needs_refresh {
            if refresh_in_flight {
                refresh_after_current = true;
            } else {
                schedule_refresh(
                    &refresh_tx,
                    &discovery_request_for_pending_launch(
                        &current_request,
                        pending_launch.as_ref(),
                    ),
                    &mut refresh_in_flight,
                )?;
                last_refresh = Instant::now();
            }
        }
        if completed_launch_needs_refresh {
            if refresh_in_flight {
                refresh_after_current = true;
            } else {
                schedule_refresh(
                    &refresh_tx,
                    &discovery_request_for_pending_launch(
                        &current_request,
                        pending_launch.as_ref(),
                    ),
                    &mut refresh_in_flight,
                )?;
                last_refresh = Instant::now();
            }
        }
        if refresh_after_current && !refresh_in_flight {
            schedule_refresh(
                &refresh_tx,
                &discovery_request_for_pending_launch(&current_request, pending_launch.as_ref()),
                &mut refresh_in_flight,
            )?;
            refresh_after_current = false;
            last_refresh = Instant::now();
        }

        if app.should_quit {
            break Ok(());
        }
        if (launching_provider.is_some() || migrating_target.is_some())
            && Instant::now() >= next_launch_animation
        {
            let provider = launching_provider
                .as_ref()
                .or(migrating_target.as_ref())
                .expect("checked above");
            let spinner = LAUNCH_SPINNER[launch_animation_tick % LAUNCH_SPINNER.len()];
            app.set_notice(if migrating_target.is_none() {
                format!("{spinner} launching {}…", provider.label())
            } else if migrating_move {
                format!("{spinner} moving session…")
            } else {
                format!("{spinner} migrating to {}…", provider.label())
            });
            launch_animation_tick = launch_animation_tick.wrapping_add(1);
            next_launch_animation = Instant::now() + LAUNCH_ANIMATION_INTERVAL;
            needs_draw = true;
        }
        if app.loading_tick().is_some() && Instant::now() >= next_loading_animation {
            needs_draw |= app.advance_loading();
            next_loading_animation = Instant::now() + LOADING_ANIMATION_INTERVAL;
        }
        if Instant::now() >= next_live_animation {
            needs_draw |= app.poll_sections();
            needs_draw |= app.advance_live_animation();
            next_live_animation = Instant::now() + LIVE_SESSION_ANIMATION_INTERVAL;
        }
        watchdog::set_phase(watchdog::Phase::PendingOpen);
        if let Some(session_id) = crate::session_focus::take() {
            app.overlay = Overlay::None;
            app.set_filter("");
            app.directory_filter.clear();
            app.reveal_completed_after_launch();
            current_request.include_completed = true;
            let _ = hidden_sessions.unhide(&session_id);
            if app.select_and_reveal_session(&session_id) {
                pending_open = Some(PendingOpen {
                    session_id,
                    since: Instant::now(),
                    deadline: Instant::now() + DEFERRED_OPEN_TIMEOUT,
                });
            } else {
                pending_reveal = Some(PendingReveal {
                    session_id,
                    deadline: Instant::now() + REVEAL_DISCOVERY_TIMEOUT,
                });
                if refresh_in_flight {
                    refresh_after_current = true;
                } else {
                    schedule_refresh(&refresh_tx, &current_request, &mut refresh_in_flight)?;
                }
            }
            needs_draw = true;
        }
        if let Some(pending) = pending_open.take() {
            match app
                .selected_session()
                .filter(|session| session.id == pending.session_id)
            {
                Some(session)
                    if pending.readiness(control.native_open_ready(session), Instant::now())
                        == OpenReadiness::Waiting =>
                {
                    pending_open = Some(pending);
                }
                Some(session)
                    if pending.readiness(control.native_open_ready(session), Instant::now())
                        == OpenReadiness::TimedOut =>
                {
                    crate::perf!(
                        "open-timeout",
                        "session={} waited={} dashboard=responsive",
                        pending.session_id,
                        crate::perf_log::ms(pending.since.elapsed()),
                    );
                    app.set_notice(
                        "OpenCode is still loading; Enter to retry, or choose another session",
                    );
                    // Allow the preview worker to retry, including after a
                    // failed request, without doing any server IO here.
                    previewed_row = None;
                    needs_draw = true;
                }
                Some(session) => {
                    crate::perf!(
                        "open-dispatch",
                        "session={} waited={} ready={:?}",
                        pending.session_id,
                        crate::perf_log::ms(pending.since.elapsed()),
                        control.native_open_ready(session),
                    );
                    let effect = dispatch_action(
                        &mut terminal,
                        &mut app,
                        AppAction::Open {
                            session_id: pending.session_id,
                        },
                        control,
                    );
                    needs_draw = true;
                    if effect.refresh {
                        if refresh_in_flight {
                            refresh_after_current = true;
                        } else {
                            schedule_refresh(
                                &refresh_tx,
                                &discovery_request_for_pending_launch(
                                    &current_request,
                                    pending_launch.as_ref(),
                                ),
                                &mut refresh_in_flight,
                            )?;
                            last_refresh = Instant::now();
                        }
                    }
                }
                None => crate::perf!(
                    "open-cancelled",
                    "session={} after={} reason=selection-moved",
                    pending.session_id,
                    crate::perf_log::ms(pending.since.elapsed()),
                ),
            }
        }
        watchdog::set_phase(watchdog::Phase::Preview);
        let selected = app.selected_session().map(|session| session.id.as_str());
        if preview_candidate.as_ref().map(|(id, _)| id.as_str()) != selected {
            preview_candidate = selected.map(|id| (id.to_owned(), Instant::now()));
        }
        // An open moves the hidden client, so the row is previewed again.
        if let Some((id, since)) = &preview_candidate {
            let current = Some((id.clone(), control.preview_generation()));
            if previewed_row != current && since.elapsed() >= NATIVE_PREVIEW_DELAY {
                // A preview switches the shared TUI away from its draft.
                needs_draw |= app.sync_drafts();
                if let Some(session) = app.selected_session() {
                    control.preview(session);
                }
                previewed_row = Some((id.clone(), control.preview_generation()));
            }
        }
        if Instant::now() >= next_screen_status {
            if !crate::native_session::detached_session_keys().is_empty() {
                needs_draw |= app.update_snapshot(crate::adapters::apply_background_screens);
            }
            let working = crate::adapters::background_screen_working(&app.snapshot);
            if screen_working.iter().any(|id| !working.contains(id)) {
                refresh_after_screen_idle = Some(Instant::now() + SCREEN_IDLE_REFRESH_DELAY);
            }
            screen_working = working;
            needs_draw |= app.sync_drafts();
            next_screen_status = Instant::now() + SCREEN_STATUS_INTERVAL;
        }
        if let Some(running) = running_poll.as_ref().and_then(RunningPoll::take) {
            needs_draw |= app.update_snapshot(|snapshot| {
                crate::adapters::apply_running_sessions(snapshot, &running)
            });
            if running_changes_need_refresh(&running_sessions, &running, &app.snapshot) {
                refresh_after_screen_idle = Some(Instant::now());
            }
            running_sessions = running;
        }
        // A turn's needs-input verdict lands after the refresh that found the
        // turn idle; show it now rather than at the next periodic refresh.
        if let Some(labels) = turn_labels.as_ref().map(|labels| labels()) {
            if labels != classifier_labels {
                classifier_labels = labels;
                refresh_after_screen_idle.get_or_insert_with(Instant::now);
            }
        }
        if let Some(scheme) = scheme_watcher.as_ref().and_then(SchemeWatcher::take_change) {
            if app.color_scheme != scheme {
                app.color_scheme = scheme;
                crate::theme::set_terminal_scheme(scheme);
                needs_draw = true;
            }
        }
        for update in usage_watcher
            .as_ref()
            .map(crate::usage::UsageWatcher::take_updates)
            .unwrap_or_default()
        {
            let usage = update.usage;
            app.usage_history
                .insert(usage.provider.to_owned(), update.history);
            needs_draw = true;
            match app
                .usage
                .binary_search_by(|known| known.provider.cmp(usage.provider))
            {
                Ok(index) if app.usage[index] == usage => {}
                Ok(index) => {
                    app.usage[index] = usage;
                    needs_draw = true;
                }
                Err(index) => {
                    app.usage.insert(index, usage);
                    needs_draw = true;
                }
            }
        }
        for update in vm_disk_watcher
            .as_ref()
            .map(crate::vm_disk::VmDiskWatcher::take_updates)
            .unwrap_or_default()
        {
            match update {
                crate::vm_disk::Update::Report(report) => {
                    // An urgent warning is said once per run, in the footer.
                    if let Some(warning) = report
                        .warnings
                        .iter()
                        .find(|warning| warning.urgent && !vm_disk_noticed.contains(&warning.key))
                    {
                        vm_disk_noticed.insert(warning.key.clone());
                        app.set_notice(format!("{} · /vms for details", warning.text));
                    }
                    app.set_vm_disk(report);
                }
                crate::vm_disk::Update::Cleaned { title, result } => {
                    app.vm_disk_busy = None;
                    app.set_notice(match result {
                        Ok(freed) => {
                            format!("freed {}: {title}", crate::vm_disk::format_bytes(freed))
                        }
                        Err(error) => format!("cleanup not run: {error}"),
                    });
                }
            }
            needs_draw = true;
        }
        if let Some(queue) = queue_watcher
            .as_ref()
            .and_then(crate::queue::QueueWatcher::take_latest)
        {
            let queue = Some(queue);
            if app.queue != queue {
                app.queue = queue;
                needs_draw = true;
            }
        }
        // Waits and run times count up, so a busy queue redraws every second.
        let queue_second = crate::queue::now_ms() / 1000;
        if app.queue.as_ref().is_some_and(|queue| !queue.is_idle())
            && queue_second != last_queue_second
        {
            last_queue_second = queue_second;
            needs_draw = true;
        }
        let minute = crate::usage::now() / 60;
        if !app.usage.is_empty() && minute != usage_minute {
            usage_minute = minute;
            needs_draw = true;
        }
        if let Some(voice) = &voice {
            crate::voice::set_viewing(app.selected_session().map(|session| session.id.clone()));
            let mut status = voice.status();
            if status.phase == crate::voice::Phase::Idle {
                // How a call ended is said once, in the footer.
                if let Some(notice) = status.notice.take() {
                    if voice_notice.as_ref() != Some(&notice) {
                        app.set_notice(notice.clone());
                        voice_notice = Some(notice);
                        needs_draw = true;
                    }
                }
            } else {
                voice_notice = None;
            }
            if status != app.voice {
                if status.phase != crate::voice::Phase::Idle {
                    app.voice_hint = false;
                }
                app.voice = status;
                needs_draw = true;
            }
        } else if !demo_voice.is_empty() {
            let status = demo_call_status(&demo_voice, demo_call_started);
            if status != app.voice {
                app.voice = status;
                needs_draw = true;
            }
        }
        if restore_selection.is_none() {
            if let Some(session) = app.selected_session() {
                if saved_selection.as_deref() != Some(session.id.as_str()) {
                    saved_selection = Some(session.id.clone());
                    // Best effort: a failed save only loses the resume point.
                    let _ = last_view.save_session(&session.id);
                }
            }
        }
        if needs_draw {
            app.settle_hidden_selection();
            watchdog::set_phase(watchdog::Phase::Draw);
            terminal.terminal.draw(|frame| ui::render(frame, &app))?;
            terminal.set_title(&ui::terminal_title(&app));
            crate::native_session::note_dashboard_drawn();
            needs_draw = false;
            if first_draw_logged && !picker_warmed && app.has_history_indices() {
                picker_warmed = true;
                app.warm_picker_search();
            }
            if !first_draw_logged {
                first_draw_logged = true;
                crate::perf!(
                    "startup",
                    "first-draw since_start={}",
                    crate::perf_log::ms(dashboard_started.elapsed())
                );
            }
        }

        if control.provider_io_enabled() {
            dashboard_publisher.publish(&app);
        }

        let until_refresh = if refresh_in_flight {
            Duration::from_millis(50)
        } else {
            refresh_interval.saturating_sub(last_refresh.elapsed())
        };
        let poll = if app.priority_metadata_pending() {
            Duration::ZERO
        } else {
            restorable_pending.input_poll_delay(pending_open.is_some(), app.picker_search_pending())
        };
        watchdog::set_phase(watchdog::Phase::Wait);
        if event_reader.poll(until_refresh.min(poll))? {
            watchdog::set_phase(watchdog::Phase::Key);
            for event_index in 0..MAX_READY_EVENTS_PER_TICK {
                let mut paste_burst = false;
                let event = match event_reader.read()? {
                    Event::Key(key) => {
                        let more_input = event_reader.poll(InputBurst::lookahead(&key))?;
                        match input_burst.classify(
                            key,
                            Instant::now(),
                            more_input,
                            app.draft_is_dashboard_command(),
                        ) {
                            BurstInput::Key(key) => Event::Key(key),
                            BurstInput::Pasted(character) => {
                                paste_burst = true;
                                Event::Paste(character.to_string())
                            }
                        }
                    }
                    // A click on a row opens it like Enter does, so it takes the
                    // same path as the key.
                    Event::Mouse(mouse) => match dashboard_mouse(&mut app, mouse, mouse_hover) {
                        MouseEffect::Activate => {
                            Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                        }
                        MouseEffect::Redraw => {
                            needs_draw = true;
                            Event::Mouse(mouse)
                        }
                        MouseEffect::None => Event::Mouse(mouse),
                    },
                    other => other,
                };
                match event {
                    // Cmd+V with only an image on the clipboard pastes
                    // nothing, so an empty paste looks for the image.
                    Event::Paste(text) if text.is_empty() => {
                        if app.request_image_paste() == AppAction::PasteImage {
                            paste_clipboard_image(&mut app);
                        }
                        needs_draw = true;
                    }
                    Event::Paste(text) => {
                        if paste_burst {
                            app.paste_input_burst(&text);
                        } else {
                            app.paste_input(&text);
                        }
                        needs_draw = true;
                    }
                    Event::Key(key) => {
                        restore_selection = None;
                        let view_before = app.view_mode;
                        let area = if app.overlay == Overlay::Composer(ComposerMode::NewSession)
                            && matches!(key.code, KeyCode::Up | KeyCode::Down)
                        {
                            terminal.terminal.size().ok()
                        } else {
                            None
                        };
                        let mut action =
                            handle_key_with_reveal(&mut app, key, &mut pending_reveal, area);
                        if app.view_mode != view_before {
                            if let Err(error) = last_view.save(app.view_mode) {
                                app.set_notice(format!("failed to remember view: {error:#}"));
                            }
                        }
                        remember_model_change(&mut app, &last_harness, opencode_models.as_ref());
                        if action == AppAction::Quit && migrating_target.is_some() {
                            app.should_quit = false;
                            app.set_notice(
                                "migration is still running; BetterAgentView will be ready to exit when it finishes",
                            );
                            action = AppAction::None;
                        }
                        // A key release (the kitty protocol reports them) is
                        // not a new keypress and leaves a waiting open alone.
                        let waiting = if key.kind == KeyEventKind::Release {
                            None
                        } else {
                            pending_open.take()
                        };
                        if let AppAction::Open { session_id } = &action {
                            let ready = app
                                .session_by_id(session_id)
                                .map(|session| control.native_open_ready(session));
                            crate::perf!(
                                "open-key",
                                "session={session_id} ready={ready:?} waiting={}",
                                waiting.is_some()
                            );
                            if let Some(session) = app
                                .session_by_id(session_id)
                                .filter(|_| ready == Some(Some(false)))
                            {
                                let previewing =
                                    Some((session_id.clone(), control.preview_generation()));
                                if previewed_row != previewing {
                                    control.preview(session);
                                    previewed_row =
                                        Some((session_id.clone(), control.preview_generation()));
                                }
                                // Pressing Enter again while it waits keeps
                                // the original deadline instead of restarting it.
                                pending_open = Some(match waiting {
                                    Some(waiting) if waiting.session_id == *session_id => waiting,
                                    _ => {
                                        crate::perf!(
                                            "open-deferred",
                                            "session={session_id} from=key"
                                        );
                                        PendingOpen {
                                            session_id: session_id.clone(),
                                            since: Instant::now(),
                                            deadline: Instant::now() + DEFERRED_OPEN_TIMEOUT,
                                        }
                                    }
                                });
                                action = AppAction::None;
                            }
                        } else if let Some(waiting) = waiting {
                            crate::perf!(
                                "open-cancelled",
                                "session={} after={} key={:?}",
                                waiting.session_id,
                                crate::perf_log::ms(waiting.since.elapsed()),
                                key.code,
                            );
                        }
                        let mut effect = match action {
                            AppAction::ScheduleVisibility { session_id, defer } => {
                                match save_schedule_visibility(&app, &session_id, defer.as_deref())
                                {
                                    Ok(message) => app.set_notice(message),
                                    Err(error) => app.set_notice(format!(
                                        "could not change reminder: {error:#}"
                                    )),
                                }
                                ActionEffect {
                                    refresh: true,
                                    ..ActionEffect::default()
                                }
                            }
                            AppAction::SetPaused { session_id, paused } => {
                                save_pause(&mut app, &paused_sessions, &session_id, paused);
                                ActionEffect::default()
                            }
                            AppAction::SetPausedMany { session_ids } => {
                                save_pause_many(&mut app, &paused_sessions, &session_ids);
                                ActionEffect::default()
                            }
                            AppAction::SetSortKeys { paused, keys } => {
                                save_sort_keys(
                                    &mut app,
                                    &paused_sessions,
                                    &session_order,
                                    paused,
                                    &keys,
                                );
                                ActionEffect::default()
                            }
                            AppAction::ToggleVoice => {
                                if let Some(host) = &voice_host {
                                    host.publish(&app.snapshot.sessions);
                                }
                                match &voice {
                                    Some(voice) => toggle_voice(&mut app, voice),
                                    None if !demo_voice.is_empty() => {
                                        demo_call_started = match demo_call_started {
                                            Some(_) => None,
                                            None => Some(Instant::now()),
                                        };
                                    }
                                    None => app
                                        .set_notice("voice mode needs a live provider connection"),
                                }
                                ActionEffect::default()
                            }
                            AppAction::VoiceProvider(provider) => {
                                match &voice {
                                    Some(voice) => match voice.set_provider(provider) {
                                        Ok(()) => {
                                            let key = if crate::voice::config::key_for(provider)
                                                .is_some()
                                            {
                                                ""
                                            } else {
                                                " (it asks for a key on the first call)"
                                            };
                                            app.set_notice(format!(
                                                "voice calls use {} now{key}",
                                                provider.label()
                                            ));
                                        }
                                        Err(error) => app.set_notice(format!("{error:#}")),
                                    },
                                    None => app
                                        .set_notice("voice mode needs a live provider connection"),
                                }
                                ActionEffect::default()
                            }
                            AppAction::VoiceForget => {
                                match &voice {
                                    Some(voice) => {
                                        voice.forget();
                                        app.set_notice("the next voice call starts fresh");
                                    }
                                    None => app
                                        .set_notice("voice mode needs a live provider connection"),
                                }
                                ActionEffect::default()
                            }
                            AppAction::VoiceSpeed(tenths) => {
                                match &voice {
                                    Some(voice) if voice.provider().has_speed() => {
                                        let speed = voice.set_speed(f64::from(tenths) / 10.0);
                                        app.set_notice(format!("voice speed {speed:.1}x"));
                                    }
                                    Some(voice) => app.set_notice(format!(
                                        "{} cannot change speed; /voice grok can",
                                        voice.provider().label()
                                    )),
                                    None => app
                                        .set_notice("voice mode needs a live provider connection"),
                                }
                                ActionEffect::default()
                            }
                            AppAction::SaveVoiceKey { key, provider } => {
                                app.set_notice(format!(
                                    "checking the key with {}…",
                                    provider.label()
                                ));
                                match crate::voice::config::save_key_for(provider, &key) {
                                    Ok(()) => {
                                        if let (Some(host), Some(voice)) = (&voice_host, &voice) {
                                            host.publish(&app.snapshot.sessions);
                                            toggle_voice(&mut app, voice);
                                        }
                                    }
                                    Err(error) => {
                                        app.start_voice_key(provider);
                                        app.set_notice(format!("{error:#}"));
                                    }
                                }
                                ActionEffect::default()
                            }
                            AppAction::VmDiskRescan => {
                                match &vm_disk_watcher {
                                    Some(watcher) => watcher.send(crate::vm_disk::Command::Rescan),
                                    None => app.set_notice("no local Cua sandboxes to measure"),
                                }
                                ActionEffect::default()
                            }
                            AppAction::VmDiskCleanup { id, expected } => {
                                match &vm_disk_watcher {
                                    Some(watcher) => watcher
                                        .send(crate::vm_disk::Command::Cleanup { id, expected }),
                                    None => app.vm_disk_busy = None,
                                }
                                ActionEffect::default()
                            }
                            AppAction::BrowseHidden => {
                                app.open_restore_picker(hidden_sessions.list());
                                restorable_pending = PendingRestorables::default();
                                restorable_worker.send(RestorableJob::List(
                                    app.picker_load_generation(),
                                    app.picker_history_indices(),
                                    Box::new(app.picker_inventory_seed()),
                                ));
                                ActionEffect::default()
                            }
                            AppAction::UndoHide
                                if app.restore_dismissed_draft(
                                    hide_history.last().map(|hide| hide.at),
                                ) =>
                            {
                                ActionEffect::default()
                            }
                            AppAction::UndoHide => {
                                match undo_last_hide(&hidden_sessions, &mut hide_history) {
                                    Ok(Some(ids)) => {
                                        app.set_notice(format!(
                                            "restored {} session{}",
                                            ids.len(),
                                            if ids.len() == 1 { "" } else { "s" }
                                        ));
                                        if let Some(session_id) = ids.last().cloned() {
                                            pending_reveal = Some(PendingReveal {
                                                session_id,
                                                deadline: Instant::now() + REVEAL_DISCOVERY_TIMEOUT,
                                            });
                                        }
                                    }
                                    Ok(None) => app.set_notice("nothing to undo"),
                                    Err(error) => {
                                        app.set_notice(format!("failed to undo hide: {error:#}"))
                                    }
                                }
                                ActionEffect {
                                    refresh: true,
                                    ..ActionEffect::default()
                                }
                            }
                            AppAction::Restore { session, hidden } => {
                                let unhidden = if hidden {
                                    hidden_sessions.unhide(&session.id).map(|_| ())
                                } else {
                                    Ok(())
                                };
                                if matches!(session.provider, Provider::Claude | Provider::Codex) {
                                    match unhidden {
                                        Ok(()) => {
                                            let id = session.id.clone();
                                            app.update_snapshot(|snapshot| {
                                                snapshot.sessions.retain(|row| row.id != id);
                                                snapshot.sessions.push(session.history_row());
                                                true
                                            });
                                            app.select_and_reveal_session(&id);
                                            dispatch_action(
                                                &mut terminal,
                                                &mut app,
                                                AppAction::Open { session_id: id },
                                                control,
                                            )
                                        }
                                        Err(error) => {
                                            app.set_notice(format!(
                                                "failed to restore session: {error:#}"
                                            ));
                                            ActionEffect::default()
                                        }
                                    }
                                } else {
                                    match unhidden.and_then(|()| control.adopt(&session)) {
                                        Ok(()) => {
                                            app.set_notice(format!(
                                                "restoring {}; opening it once discovery lists it",
                                                session.name
                                            ));
                                            pending_reveal = Some(PendingReveal {
                                                session_id: session.id,
                                                deadline: Instant::now() + REVEAL_DISCOVERY_TIMEOUT,
                                            });
                                        }
                                        Err(error) => app.set_notice(format!(
                                            "failed to restore session: {error:#}"
                                        )),
                                    }
                                    ActionEffect {
                                        refresh: true,
                                        ..ActionEffect::default()
                                    }
                                }
                            }
                            AppAction::Unhide { session_id } => {
                                match hidden_sessions.unhide(&session_id) {
                                    Ok(Some(record)) => {
                                        let name = record
                                            .name
                                            .clone()
                                            .unwrap_or_else(|| record.id.clone());
                                        app.set_notice(format!(
                                            "restoring {name}; opening it once discovery lists it"
                                        ));
                                        pending_reveal = Some(PendingReveal {
                                            session_id,
                                            deadline: Instant::now() + REVEAL_DISCOVERY_TIMEOUT,
                                        });
                                    }
                                    Ok(None) => app.set_notice("that session was no longer hidden"),
                                    Err(error) => app.set_notice(format!(
                                        "failed to restore session: {error:#}"
                                    )),
                                }
                                ActionEffect {
                                    refresh: true,
                                    ..ActionEffect::default()
                                }
                            }
                            AppAction::Migrate {
                                session_id,
                                target,
                                name,
                                cwd,
                            } => {
                                if migrating_target.is_some() {
                                    app.set_notice("one session migration is already running");
                                    needs_draw = true;
                                    continue;
                                }
                                let Some(source) = app
                                    .snapshot
                                    .sessions
                                    .iter()
                                    .find(|session| session.id == session_id)
                                    .cloned()
                                else {
                                    app.set_notice(
                                        "the selected session disappeared during refresh",
                                    );
                                    needs_draw = true;
                                    continue;
                                };
                                latest_migration_sequence =
                                    latest_migration_sequence.wrapping_add(1);
                                migrating_target = Some(target.clone());
                                migrating_move = target == source.provider;
                                launch_animation_tick = 0;
                                next_launch_animation = Instant::now();
                                app.set_notice(if migrating_move {
                                    "moving session…".into()
                                } else {
                                    format!("migrating to {}…", target.label())
                                });
                                let cwd = cwd.unwrap_or_else(|| source.cwd.clone());
                                schedule_migration(
                                    migration_client.clone(),
                                    latest_migration_sequence,
                                    MigrationRequest {
                                        source,
                                        target,
                                        name,
                                        cwd,
                                    },
                                    migration_tx.clone(),
                                );
                                ActionEffect::default()
                            }
                            AppAction::Launch { ref cwd, .. }
                                if app.scope != crate::work_view::Scope::All
                                    && !cwd.as_ref().is_some_and(|path| app.scope_allows(path)) =>
                            {
                                app.set_notice(scope_launch_notice(app.scope));
                                ActionEffect::default()
                            }
                            AppAction::Launch {
                                provider,
                                model,
                                prompt,
                                cwd,
                                host,
                            } => {
                                if let Err(error) = last_harness.save(&provider) {
                                    app.set_notice(format!(
                                        "failed to remember harness: {error:#}"
                                    ));
                                }
                                // A remote launch always hands the terminal
                                // to the provider's TUI on that host.
                                let presentation = if host.is_some() {
                                    Ok(LaunchPresentation::Foreground)
                                } else {
                                    control.launch_presentation(&provider)
                                };
                                match presentation {
                                    Ok(LaunchPresentation::Foreground) => {
                                        app.set_notice(format!(
                                            "starting {} native session…",
                                            provider.label()
                                        ));
                                        terminal.terminal.draw(|frame| ui::render(frame, &app))?;
                                        dispatch_foreground_launch(
                                            &mut terminal,
                                            &mut app,
                                            provider,
                                            model,
                                            prompt,
                                            cwd,
                                            host,
                                            control,
                                        )
                                    }
                                    Ok(
                                        LaunchPresentation::Background
                                        | LaunchPresentation::DeferredForeground,
                                    ) => {
                                        let known_session_ids =
                                            provider_session_ids(&app, &provider);
                                        latest_launch_sequence =
                                            latest_launch_sequence.wrapping_add(1);
                                        launching_provider = Some(provider.clone());
                                        launch_animation_tick = 0;
                                        next_launch_animation = Instant::now();
                                        app.set_notice(format!("launching {}…", provider.label()));
                                        schedule_launch(
                                            control.clone(),
                                            LaunchJob {
                                                sequence: latest_launch_sequence,
                                                provider,
                                                model,
                                                prompt,
                                                cwd,
                                                host,
                                                known_session_ids,
                                                selection_at_launch: app.selection.clone(),
                                            },
                                            launch_tx.clone(),
                                        );
                                        ActionEffect::default()
                                    }
                                    Err(error) => {
                                        app.set_notice(format!("launch failed: {error:#}"));
                                        ActionEffect::default()
                                    }
                                }
                            }
                            other => dispatch_action(&mut terminal, &mut app, other, control),
                        };
                        if let Some(include_completed) = effect.completed_visibility {
                            current_request.include_completed = include_completed;
                            app.set_completed_visibility(include_completed);
                            if !include_completed {
                                let mut snapshot = app.snapshot.clone();
                                snapshot.sessions.retain(|session| !session.state.is_idle());
                                app.replace_snapshot(snapshot);
                            }
                        }
                        if let Some(provider) = effect.load_models {
                            if let (Provider::OpenCode, Some(state)) = (&provider, &opencode_models)
                            {
                                app.set_opencode_pins(state.pins());
                            }
                            schedule_model_load(control.clone(), provider, models_tx.clone());
                        }
                        if let Some(intent) = effect.pending_launch {
                            pending_launch = Some(PendingLaunch {
                                provider: intent.provider,
                                provider_session_id: intent.provider_session_id,
                                known_session_ids: intent.known_session_ids,
                                selection_at_launch: None,
                                deadline: Instant::now() + LAUNCH_DISCOVERY_TIMEOUT,
                            });
                            pending_launch_retry_at = None;
                        }
                        if !effect.hide_session_ids.is_empty() {
                            let newly_hidden = effect
                                .hide_session_ids
                                .iter()
                                .filter(|id| !hidden_sessions.contains(id))
                                .cloned()
                                .collect::<Vec<_>>();
                            match hide_sessions_from_app(
                                &mut app,
                                &hidden_sessions,
                                &effect.hide_session_ids,
                            ) {
                                Ok(count) => {
                                    if !newly_hidden.is_empty() {
                                        hide_history.push(HiddenUndo {
                                            at: Instant::now(),
                                            ids: newly_hidden,
                                        });
                                    }
                                    app.set_notice(format!(
                                        "hid {count} session{} locally; provider history was retained · cmd+z to undo · ctrl+g to restore",
                                        if count == 1 { "" } else { "s" }
                                    ))
                                }
                                Err(error) => {
                                    app.set_notice(format!("failed to hide session: {error:#}"))
                                }
                            }
                        }
                        if let Some((session_id, alias)) = effect.session_alias.take() {
                            match update_session_alias_from_app(
                                &mut app,
                                &session_aliases,
                                &session_id,
                                &alias,
                                |session, title| control.rename(session, title),
                            ) {
                                Ok(SessionAliasUpdate::ProviderRenamed) => app.set_notice(format!(
                                    "renamed to {} in OpenCode", alias.trim()
                                )),
                                Ok(SessionAliasUpdate::Set) => app.set_notice(format!(
                                    "renamed locally to {alias}; the provider title was not changed"
                                )),
                                Ok(SessionAliasUpdate::Unchanged) => app.set_notice(format!(
                                    "local name is already {alias}; the provider title was not changed"
                                )),
                                Ok(SessionAliasUpdate::Cleared) => app.set_notice(
                                    "cleared local name; refreshing the latest provider title",
                                ),
                                Ok(SessionAliasUpdate::NotSet) => app.set_notice(
                                    "no local name was set; refreshing the latest provider title",
                                ),
                                Err(error) => app
                                    .set_notice(format!("failed to rename session: {error:#}")),
                            }
                            effect.refresh = true;
                        }
                        needs_draw = true;
                        if effect.refresh {
                            if refresh_in_flight {
                                refresh_after_current = true;
                            } else {
                                schedule_refresh(
                                    &refresh_tx,
                                    &discovery_request_for_pending_launch(
                                        &current_request,
                                        pending_launch.as_ref(),
                                    ),
                                    &mut refresh_in_flight,
                                )?;
                                last_refresh = Instant::now();
                            }
                        }
                    }
                    Event::Mouse(mouse) => {
                        restore_selection = None;
                        if mouse.kind == MouseEventKind::Down(MouseButton::Left) {
                            if let Ok(area) = terminal.terminal.size() {
                                needs_draw |= new_session_mouse(&mut app, area, mouse);
                                if let Some(panel) =
                                    ui::panel_at(&app, area, mouse.column, mouse.row)
                                {
                                    match panel {
                                        ui::Panel::Usage => {
                                            app.usage_expanded = !app.usage_expanded;
                                        }
                                        ui::Panel::Queue => {
                                            app.queue_expanded = !app.queue_expanded;
                                        }
                                    }
                                    app.set_session_page_size(
                                        session_page_size_for_terminal(
                                            area.height,
                                            app.usage.len(),
                                            app.usage_expanded,
                                        )
                                        .saturating_sub(usize::from(app.update_available.is_some()))
                                        .max(1),
                                    );
                                    needs_draw = true;
                                }
                            }
                        }
                        // Voice speed buttons live in the footer.
                        let last_row = terminal
                            .terminal
                            .size()
                            .map_or(0, |size| size.height)
                            .saturating_sub(1);
                        if let (MouseEventKind::Down(MouseButton::Left), Some(voice)) =
                            (mouse.kind, &voice)
                        {
                            if let Some((minus, plus)) = ui::voice_speed_buttons(&app) {
                                if mouse.row == last_row
                                    && (mouse.column == minus || mouse.column == plus)
                                {
                                    let step = crate::voice::config::SPEED_STEP;
                                    let step = if mouse.column == plus { step } else { -step };
                                    voice.set_speed(voice.speed() + step);
                                    needs_draw = true;
                                }
                            }
                        }
                    }
                    Event::Resize(_, height) => {
                        app.reset_draft_view();
                        app.set_session_page_size(session_page_size_for_terminal(
                            height,
                            app.usage.len(),
                            app.usage_expanded,
                        ));
                        app.set_hidden_picker_rows(hidden_picker_rows_for_height(height));
                        needs_draw = true;
                    }
                    _ => {}
                }
                if app.should_quit
                    || event_index + 1 == MAX_READY_EVENTS_PER_TICK
                    || !event_reader.poll(Duration::ZERO)?
                {
                    break;
                }
            }
        }
        if !refresh_in_flight
            && pending_launch_retry_at.is_some_and(|retry_at| Instant::now() >= retry_at)
        {
            schedule_refresh(
                &refresh_tx,
                &discovery_request_for_pending_launch(&current_request, pending_launch.as_ref()),
                &mut refresh_in_flight,
            )?;
            pending_launch_retry_at = None;
            last_refresh = Instant::now();
        }
        // A refresh already in flight may have read the turn before it ended,
        // so this waits for it and then asks again.
        if !refresh_in_flight && refresh_after_screen_idle.is_some_and(|at| Instant::now() >= at) {
            refresh_after_screen_idle = None;
            schedule_refresh(
                &refresh_tx,
                &discovery_request_for_pending_launch(&current_request, pending_launch.as_ref()),
                &mut refresh_in_flight,
            )?;
            last_refresh = Instant::now();
        }
        if !refresh_in_flight && last_refresh.elapsed() >= refresh_interval {
            schedule_refresh(
                &refresh_tx,
                &discovery_request_for_pending_launch(&current_request, pending_launch.as_ref()),
                &mut refresh_in_flight,
            )?;
            last_refresh = Instant::now();
        }
    };

    if let Some(voice) = &voice {
        voice.shutdown();
    }
    engine.cancel();
    drop(history_worker);
    drop(refresh_tx);
    crate::native_session::shutdown_all();
    result
}

/// The footer of a fixture's scripted call: connecting for a moment, then live
/// with the lines whose time has come.
fn demo_call_status(
    script: &[crate::adapters::FixtureVoiceLine],
    started: Option<Instant>,
) -> crate::voice::PanelStatus {
    use crate::voice::{Line, PanelStatus, Phase, Who};
    const CONNECT_MS: u64 = 800;
    let Some(started) = started else {
        return PanelStatus::idle();
    };
    let elapsed = started.elapsed().as_millis() as u64;
    if elapsed < CONNECT_MS {
        return PanelStatus {
            phase: Phase::Connecting,
            ..PanelStatus::idle()
        };
    }
    let lines = script
        .iter()
        .filter(|line| line.at_ms + CONNECT_MS <= elapsed)
        .map(|line| Line {
            who: if line.who == "you" {
                Who::You
            } else {
                Who::Agent
            },
            text: line.text.clone(),
        })
        .collect();
    PanelStatus {
        phase: Phase::Live,
        seconds: (elapsed - CONNECT_MS) / 1000,
        lines,
        ..PanelStatus::idle()
    }
}

/// Lets a provider's own view start and end a call with the voice key, and say
/// how the call is going on its bottom row.
fn voice_session_badge(status: &crate::voice::PanelStatus) -> Option<String> {
    use crate::voice::Phase;
    match status.phase {
        Phase::Idle => None,
        Phase::Connecting => Some("◌ voice connecting".to_owned()),
        Phase::Live => {
            let time = format!("{}:{:02}", status.seconds / 60, status.seconds % 60);
            Some(match status.speed {
                Some(speed) => format!("● voice {time}  −  {speed:.1}x  +"),
                None => format!("● voice {time}"),
            })
        }
    }
}

fn install_voice_hook(voice: &crate::voice::VoiceService) {
    use crate::voice::{Phase, Toggle};
    let toggler = voice.clone();
    let poller = voice.clone();
    let badger = voice.clone();
    let nudger = voice.clone();
    let hushed = voice.clone();
    let living = voice.clone();
    let last = std::sync::Mutex::new((Phase::Idle, None::<String>));
    crate::native_session::set_voice_hook(crate::native_session::VoiceHook {
        toggle: Box::new(move |draft| {
            match toggler.toggle_with(draft.map(|text| crate::voice::Draft { text })) {
                Toggle::Started | Toggle::Ended => None,
                Toggle::NeedKey(provider) => Some(format!(
                    "voice needs a {} key: go back with F7 and press ctrl+k once",
                    provider.label()
                )),
                Toggle::Failed(error) => Some(error),
            }
        }),
        badge: Box::new(move || voice_session_badge(&badger.status())),
        live: Box::new(move || living.is_live()),
        hush: Box::new(move || {
            hushed.pause();
        }),
        nudge: Box::new(move |direction| {
            if nudger.provider().has_speed() {
                nudger.set_speed(
                    nudger.speed() + f64::from(direction) * crate::voice::config::SPEED_STEP,
                );
            }
        }),
        poll: Box::new(move || {
            let status = poller.status();
            let mut last = last.lock().ok()?;
            let now = (status.phase, status.notice.clone());
            if *last == now {
                return None;
            }
            *last = now;
            // Starting, going live and ending are shown by the badge, or by its
            // absence. Only something to act on is said.
            status.notice.filter(|_| !status.quiet)
        }),
    });
}

/// Starts a Voice Mode call or ends the one running, asking for the OpenAI key
/// the first time.
fn toggle_voice(app: &mut App, voice: &crate::voice::VoiceService) {
    use crate::voice::Toggle;
    match voice.toggle() {
        Toggle::Started => app.set_notice("starting voice mode…"),
        Toggle::Ended => app.set_notice("voice call ended"),
        Toggle::NeedKey(provider) => app.start_voice_key(provider),
        Toggle::Failed(error) => app.set_notice(error),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum MouseEffect {
    None,
    Redraw,
    Activate,
}

/// Clicks open rows and the wheel moves selection. A click on a section title
/// folds the section, and a folder header can be dragged onto a title or
/// another folder to move it. Hover is opt-in so crossing the dashboard with
/// the pointer cannot steal keyboard focus.
fn dashboard_mouse(app: &mut App, mouse: crossterm::event::MouseEvent, hover: bool) -> MouseEffect {
    const WHEEL_ROWS: isize = 3;
    if matches!(app.overlay, Overlay::Tour { .. }) {
        return MouseEffect::None;
    }
    let before = app.selection.clone();
    let moved = |app: &App| {
        if app.selection != before {
            MouseEffect::Redraw
        } else {
            MouseEffect::None
        }
    };
    match mouse.kind {
        MouseEventKind::Moved if hover => {
            app.select_list_row(mouse.row);
            moved(app)
        }
        MouseEventKind::Down(MouseButton::Left) => {
            if let Some(section) = app.section_at(mouse.row) {
                app.toggle_section(section);
                MouseEffect::Redraw
            } else if app.begin_group_drag(mouse.row) {
                MouseEffect::Redraw
            } else if app.select_list_row(mouse.row) {
                MouseEffect::Activate
            } else {
                MouseEffect::None
            }
        }
        MouseEventKind::Drag(MouseButton::Left) if app.drag.is_some() => {
            if app.drag_group_to(mouse.row) {
                MouseEffect::Redraw
            } else {
                MouseEffect::None
            }
        }
        MouseEventKind::Up(MouseButton::Left) if app.drag.is_some() => {
            if app.finish_group_drag() {
                MouseEffect::Activate
            } else {
                MouseEffect::Redraw
            }
        }
        MouseEventKind::ScrollUp => {
            app.scroll_selection(-WHEEL_ROWS);
            moved(app)
        }
        MouseEventKind::ScrollDown => {
            app.scroll_selection(WHEEL_ROWS);
            moved(app)
        }
        _ => MouseEffect::None,
    }
}

fn new_session_mouse(
    app: &mut App,
    area: ratatui::layout::Rect,
    mouse: crossterm::event::MouseEvent,
) -> bool {
    if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
        return false;
    }
    let Some(cursor) = ui::new_session_cursor_at(app, area, mouse.column, mouse.row) else {
        return false;
    };
    app.click_input_cursor(cursor);
    true
}

fn session_page_size_for_terminal(height: u16, usage_rows: usize, usage_expanded: bool) -> usize {
    let header_height = crate::ui::header_height(height, usage_rows, usage_expanded);
    let list_height = height.saturating_sub(header_height + 3 + 1);
    // Reserve a heading, a Show-more row, and a little separation so the
    // pagination control does not start just below the viewport.
    usize::from(list_height.saturating_sub(3).max(1)).min(SESSION_PAGE_SIZE)
}

fn discovery_request_for_pending_launch(
    request: &DiscoveryRequest,
    pending: Option<&PendingLaunch>,
) -> DiscoveryRequest {
    let mut request = request.clone();
    if pending.is_some() {
        // A task can finish before the first post-launch refresh, and some
        // providers temporarily classify newly created sessions as
        // interactive. Query both sets while resolving the exact returned ID;
        // the receiving side still applies the user's normal visibility until
        // that exact task is found.
        request.include_completed = true;
        request.include_interactive = true;
    }
    request
}

/// How often the dashboard asks providers which turns run now. A full refresh
/// runs every 15 s, so without this a reply showed as idle for up to that
/// long, and a short turn could start and end unseen.
const RUNNING_POLL_INTERVAL: Duration = Duration::from_secs(1);

type RunningSessions = BTreeMap<Provider, BTreeSet<String>>;

/// Polls the providers that report running turns in one cheap request, off
/// the UI thread. Stops once the dashboard drops it.
struct RunningPoll {
    latest: Arc<Mutex<Option<RunningSessions>>>,
}

impl RunningPoll {
    fn spawn(control: ControlHub) -> Self {
        let latest = Arc::new(Mutex::new(None));
        let slot = Arc::downgrade(&latest);
        let _ = thread::Builder::new()
            .name("running-poll".into())
            .spawn(move || loop {
                let running = control.running_sessions();
                let Some(slot) = slot.upgrade() else {
                    return;
                };
                if let Ok(mut latest) = slot.lock() {
                    *latest = Some(running);
                }
                drop(slot);
                thread::sleep(RUNNING_POLL_INTERVAL);
            });
        Self { latest }
    }

    fn take(&self) -> Option<RunningSessions> {
        self.latest.lock().ok()?.take()
    }
}

/// Whether a change in running turns needs a refresh: a turn ended, which
/// only discovery can classify, or one started in a session the dashboard
/// does not list yet.
fn running_changes_need_refresh(
    before: &RunningSessions,
    after: &RunningSessions,
    snapshot: &SessionSnapshot,
) -> bool {
    let contains = |sessions: &RunningSessions, provider: &Provider, id: &String| {
        sessions.get(provider).is_some_and(|ids| ids.contains(id))
    };
    let ended = before
        .iter()
        .any(|(provider, ids)| ids.iter().any(|id| !contains(after, provider, id)));
    let unlisted = after.iter().any(|(provider, ids)| {
        ids.iter().any(|id| {
            !contains(before, provider, id)
                && !snapshot.sessions.iter().any(|session| {
                    session.provider == *provider && session.provider_session_id == *id
                })
        })
    });
    ended || unlisted
}

fn schedule_refresh(
    sender: &SyncSender<DiscoveryRequest>,
    request: &DiscoveryRequest,
    refresh_in_flight: &mut bool,
) -> Result<()> {
    match sender.try_send(request.clone()) {
        Ok(()) | Err(TrySendError::Full(_)) => {
            *refresh_in_flight = true;
            Ok(())
        }
        Err(TrySendError::Disconnected(_)) => {
            Err(anyhow!("provider refresh worker stopped unexpectedly"))
        }
    }
}

/// Persist a model the user just picked, and put OpenCode picks at the front
/// of OpenCode's own recent list.
fn remember_model_change(
    app: &mut App,
    last_harness: &crate::last_harness::LastHarness,
    opencode_models: Option<&crate::model_catalog::OpenCodeModelState>,
) {
    let Some((provider, model)) = app.take_model_change() else {
        return;
    };
    if let Err(error) = last_harness.save_model(&provider, model.as_deref()) {
        app.set_notice(format!("failed to remember model: {error:#}"));
    }
    if let (Provider::OpenCode, Some(model), Some(state)) = (&provider, &model, opencode_models) {
        if let Err(error) = state.record_recent(model) {
            app.set_notice(format!(
                "failed to update OpenCode recent models: {error:#}"
            ));
        }
        app.set_opencode_pins(state.pins());
    }
}

/// A finished model listing: the harness, whether it offers a login, and its
/// models with display labels.
type ModelLoad = (
    Provider,
    bool,
    Result<(Vec<String>, crate::model_catalog::ModelLabels), String>,
);

fn schedule_model_load(control: ControlHub, provider: Provider, sender: mpsc::Sender<ModelLoad>) {
    let _model_worker = thread::spawn(move || {
        let auth_available = control.supports_authentication(&provider);
        let result = control
            .labeled_models(&provider)
            .map_err(|error| format!("{error:#}"));
        let _ = sender.send((provider, auth_available, result));
    });
}

fn schedule_launch(control: ControlHub, job: LaunchJob, sender: mpsc::Sender<LaunchWorkerResult>) {
    let operation_provider = job.provider.clone();
    let operation_model = job.model.clone();
    let operation_prompt = job.prompt.clone();
    let operation_cwd = job.cwd.clone();
    let operation_host = job.host.clone();
    schedule_launch_job(job, sender, move || {
        control.launch_with(
            operation_provider,
            operation_model,
            operation_prompt,
            operation_cwd,
            operation_host,
        )
    });
}

fn schedule_migration(
    client: MigrationClient,
    sequence: u64,
    request: MigrationRequest,
    sender: mpsc::Sender<MigrationWorkerResult>,
) {
    let _migration_worker = thread::spawn(move || {
        let result = client
            .migrate(&request)
            .map_err(|error| format!("{error:#}"));
        let _ = sender.send(MigrationWorkerResult {
            sequence,
            request,
            result,
        });
    });
}

fn schedule_launch_job(
    job: LaunchJob,
    sender: mpsc::Sender<LaunchWorkerResult>,
    operation: impl FnOnce() -> Result<ControlOutcome> + Send + 'static,
) {
    let _launch_worker = thread::spawn(move || {
        let result = operation().map_err(|error| format!("{error:#}"));
        let _ = sender.send(LaunchWorkerResult {
            sequence: job.sequence,
            provider: job.provider,
            model: job.model,
            prompt: job.prompt,
            known_session_ids: job.known_session_ids,
            selection_at_launch: job.selection_at_launch,
            result,
        });
    });
}

#[allow(clippy::too_many_arguments)]
fn dispatch_foreground_launch<T: DashboardTerminal, C: DashboardControl>(
    terminal: &mut T,
    app: &mut App,
    provider: Provider,
    model: Option<String>,
    prompt: String,
    cwd: Option<PathBuf>,
    host: Option<String>,
    control: &C,
) -> ActionEffect {
    let known_session_ids = provider_session_ids(app, &provider);
    if let Err(error) = terminal.suspend_dashboard() {
        app.set_notice(format!("failed to suspend dashboard: {error:#}"));
        return ActionEffect::default();
    }
    let retry_model = model.clone();
    let retry_prompt = prompt.clone();
    let result = control.launch_foreground_session(provider.clone(), model, prompt, cwd, host);
    let resume = terminal.resume_dashboard();
    match (result, resume) {
        (Ok(outcome), Ok(())) => {
            app.set_notice(outcome.message);
            ActionEffect {
                refresh: true,
                pending_launch: outcome.provider_session_hint.map(|provider_session_id| {
                    PendingLaunchIntent {
                        provider,
                        provider_session_id,
                        known_session_ids,
                    }
                }),
                ..ActionEffect::default()
            }
        }
        (Err(error), Ok(())) => {
            let error = format!("{error:#}");
            if control.supports_authentication(&provider) && looks_like_authentication_error(&error)
            {
                app.require_authentication(provider, retry_model, retry_prompt, error);
            } else {
                app.set_notice(format!("launch failed: {error}"));
            }
            ActionEffect {
                refresh: true,
                ..ActionEffect::default()
            }
        }
        (_, Err(error)) => {
            app.set_notice(format!("failed to restore dashboard: {error:#}"));
            ActionEffect::default()
        }
    }
}

fn provider_session_ids(app: &App, provider: &Provider) -> BTreeSet<String> {
    app.snapshot
        .sessions
        .iter()
        .filter(|session| &session.provider == provider)
        .map(|session| session.id.clone())
        .collect()
}

/// Handle a key and abandon a pending restore jump when the key moved the
/// selection: the user has moved on, and a late refresh must not yank the
/// cursor back to the restored row.
fn handle_key_with_reveal(
    app: &mut App,
    key: KeyEvent,
    pending: &mut Option<PendingReveal>,
    area: Option<ratatui::layout::Rect>,
) -> AppAction {
    let selection_before = app.selection.clone();
    let action = if let Some(area) = area.filter(|_| {
        app.overlay == Overlay::Composer(ComposerMode::NewSession)
            && matches!(key.code, KeyCode::Up | KeyCode::Down)
            && key.kind != KeyEventKind::Release
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER)
    }) {
        ui::move_new_session_vertically(
            app,
            area,
            key.code == KeyCode::Down,
            key.modifiers.contains(KeyModifiers::SHIFT),
        );
        AppAction::None
    } else {
        handle_key(app, key)
    };
    if app.selection != selection_before {
        *pending = None;
    }
    action
}

/// Select a just-unhidden session once a refresh lists it, and return its id
/// so the caller can open it.
///
/// The jump waits while any overlay is open: Peek, Rename, and Confirm act on
/// the selected row, so moving the selection underneath them could send a
/// reply or confirmation to the restored session instead of the one on screen.
/// A row the current filter excludes ends the wait without clearing the
/// user's filter.
fn resolve_pending_reveal(
    app: &mut App,
    pending: &mut Option<PendingReveal>,
    complete: bool,
    now: Instant,
) -> Option<String> {
    let reveal = pending.as_ref()?;
    if app.overlay == Overlay::None && app.select_and_reveal_session(&reveal.session_id) {
        let name = app
            .selected_session()
            .map(|session| session.name.clone())
            .unwrap_or_else(|| reveal.session_id.clone());
        app.set_notice(format!("restored {name}"));
        return pending.take().map(|reveal| reveal.session_id);
    } else if app.snapshot_contains(&reveal.session_id)
        && !app.groups().iter().any(|group| {
            group
                .sessions
                .iter()
                .any(|index| app.snapshot.sessions[*index].id == reveal.session_id)
        })
    {
        app.set_notice("restored; hidden by the current filter");
        *pending = None;
    } else if complete && now >= reveal.deadline && !app.snapshot_contains(&reveal.session_id) {
        app.set_notice("unhidden, but discovery does not list that session right now");
        *pending = None;
    }
    None
}

fn select_pending_launch(app: &mut App, pending: Option<&PendingLaunch>) -> Option<String> {
    let Some(pending) = pending else {
        return None;
    };
    let exact = app.snapshot.sessions.iter().find(|session| {
        session.provider == pending.provider
            && (session.provider_session_id == pending.provider_session_id
                || session
                    .provider_session_id
                    .starts_with(&pending.provider_session_id)
                || pending
                    .provider_session_id
                    .starts_with(&session.provider_session_id))
    });
    let session = exact.or_else(|| {
        let mut newly_discovered = app.snapshot.sessions.iter().filter(|session| {
            session.provider == pending.provider && !pending.known_session_ids.contains(&session.id)
        });
        let candidate = newly_discovered.next()?;
        newly_discovered.next().is_none().then_some(candidate)
    })?;
    let session_id = session.id.clone();
    // The row can take seconds to show up. By then the user has often gone on
    // to another row, and moving the cursor under them would send their next
    // Enter, or the open already waiting on a preview, to the new session.
    let moved = pending
        .selection_at_launch
        .as_ref()
        .is_some_and(|at_launch| *at_launch != app.selection);
    if moved {
        crate::perf!("launch-found", "session={session_id} selection=kept");
        return Some(session_id);
    }
    crate::perf!("launch-found", "session={session_id} selection=moved");
    app.select_and_reveal_session(&session_id)
        .then_some(session_id)
}

fn looks_like_authentication_error(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("not authenticated")
        || error.contains("authentication required")
        || error.contains("sign in")
        || error.contains("login required")
        || error.contains("not logged in")
}

/// Delete the original of a finished move, or hide it when its harness
/// cannot delete, so the session shows only in its new folder.
fn remove_moved_source(
    app: &mut App,
    control: &ControlHub,
    hidden_sessions: &HiddenSessions,
    request: &MigrationRequest,
) -> String {
    let source = &request.source;
    let destination = request.cwd.display();
    if source.capabilities.contains(&Capability::Delete) {
        return match control.delete(source) {
            Ok(_) => format!("moved {} to {destination}", request.name),
            Err(error) => format!(
                "moved {} to {destination}, but the original could not be deleted: {error:#}",
                request.name
            ),
        };
    }
    match hide_sessions_from_app(app, hidden_sessions, std::slice::from_ref(&source.id)) {
        Ok(_) => format!(
            "moved {} to {destination}; {} cannot delete the original, so it is hidden · ctrl+g to restore",
            request.name,
            source.provider.label()
        ),
        Err(error) => format!(
            "moved {} to {destination}, but the original could not be hidden: {error:#}",
            request.name
        ),
    }
}

struct HiddenUndo {
    at: Instant,
    ids: Vec<String>,
}

/// Reveal the sessions of the most recent hide again. Returns their IDs, or
/// None when this dashboard has nothing left to undo.
fn undo_last_hide(
    hidden_sessions: &HiddenSessions,
    history: &mut Vec<HiddenUndo>,
) -> Result<Option<Vec<String>>> {
    let Some(HiddenUndo { at, ids }) = history.pop() else {
        return Ok(None);
    };
    for (index, id) in ids.iter().enumerate() {
        if let Err(error) = hidden_sessions.unhide(id) {
            history.push(HiddenUndo {
                at,
                ids: ids[index..].to_vec(),
            });
            return Err(error);
        }
    }
    Ok(Some(ids))
}

fn hide_sessions_from_app(
    app: &mut App,
    hidden_sessions: &HiddenSessions,
    session_ids: &[String],
) -> Result<usize> {
    let sessions = session_ids
        .iter()
        .map(|id| {
            app.snapshot
                .sessions
                .iter()
                .find(|session| &session.id == id)
                .cloned()
        })
        .collect::<Option<Vec<_>>>()
        .context("a selected session disappeared during refresh")?;
    let count = hidden_sessions.hide_sessions(&sessions)?;
    let mut snapshot = app.snapshot.clone();
    hidden_sessions.filter_snapshot(&mut snapshot);
    app.replace_snapshot(snapshot);
    Ok(count)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SessionAliasUpdate {
    ProviderRenamed,
    Set,
    Unchanged,
    Cleared,
    NotSet,
}

fn update_session_alias_from_app(
    app: &mut App,
    session_aliases: &SessionAliases,
    session_id: &str,
    alias: &str,
    rename_provider: impl FnOnce(&AgentSession, &str) -> Result<()>,
) -> Result<SessionAliasUpdate> {
    let session = app
        .snapshot
        .sessions
        .iter()
        .find(|session| session.id == session_id)
        .cloned()
        .context("the selected session disappeared during refresh")?;
    if alias.trim().is_empty() {
        return Ok(if session_aliases.clear(session_id)?.is_some() {
            SessionAliasUpdate::Cleared
        } else {
            SessionAliasUpdate::NotSet
        });
    }
    if session.provider == Provider::OpenCode && session.runtime == crate::domain::Runtime::Host {
        rename_provider(&session, alias.trim())?;
        session_aliases.clear(session_id)?;
        let mut snapshot = app.snapshot.clone();
        if let Some(row) = snapshot
            .sessions
            .iter_mut()
            .find(|row| row.id == session_id)
        {
            row.name = alias.trim().to_owned();
        }
        app.replace_snapshot(snapshot);
        return Ok(SessionAliasUpdate::ProviderRenamed);
    }
    let changed = session_aliases.set_for_session(&session, alias)?;
    let mut snapshot = app.snapshot.clone();
    session_aliases.apply_snapshot(&mut snapshot);
    app.replace_snapshot(snapshot);
    Ok(if changed {
        SessionAliasUpdate::Set
    } else {
        SessionAliasUpdate::Unchanged
    })
}

/// Tells a pasted burst of keystrokes apart from typing when the terminal has
/// no bracketed paste. Decisions rest on inter-key timing, never on how many
/// characters preceded an Enter, so `a⏎b⏎c` pastes as one draft too.
///
/// A burst is recognised once a key has more input queued right behind it
/// (keystrokes a human types are read one at a time), and it lasts while each
/// key follows the previous one within `PASTE_BURST_GAP`. Its characters then
/// bypass `handle_key` so that a pasted space, `?`, `q`, `y`, or `n` is text,
/// not a dashboard shortcut or an approval.
///
/// If the dashboard stalls while the user types ahead, typed keys queue up and
/// look like a burst: a typed Enter followed by more typing then becomes a
/// newline in the draft rather than a submit. That fails safe, since the user
/// can still press Enter once the dashboard catches up.
#[derive(Debug, Default)]
struct InputBurst {
    last_key_at: Option<Instant>,
    pasting: bool,
    pasted_line_break: bool,
}

/// Rejoins Option+arrow from terminals that send it as ESC plus the plain
/// arrow sequence (macOS Terminal with "Use Option as Meta key"). crossterm
/// reads `ESC ESC [ A` as Esc followed by typed `[A`.
#[derive(Default)]
struct MetaArrowReader {
    pending: VecDeque<Event>,
}

impl MetaArrowReader {
    fn poll(&mut self, timeout: Duration) -> std::io::Result<bool> {
        if !self.pending.is_empty() {
            return Ok(true);
        }
        event::poll(timeout)
    }

    fn read(&mut self) -> std::io::Result<Event> {
        self.read_with(event::read, event::poll)
    }

    fn read_with(
        &mut self,
        mut read: impl FnMut() -> std::io::Result<Event>,
        mut poll: impl FnMut(Duration) -> std::io::Result<bool>,
    ) -> std::io::Result<Event> {
        if let Some(event) = self.pending.pop_front() {
            return Ok(event);
        }
        let first = read()?;
        let plain_char = |event: &Event| match event {
            Event::Key(key) if key.kind == KeyEventKind::Press && plain_key(key) => {
                match key.code {
                    KeyCode::Char(character) => Some(character),
                    _ => None,
                }
            }
            _ => None,
        };
        let is_escape = matches!(
            &first,
            Event::Key(key)
                if key.code == KeyCode::Esc && key.kind == KeyEventKind::Press && plain_key(key)
        );
        if !is_escape || !poll(Duration::ZERO)? {
            return Ok(first);
        }
        let second = read()?;
        if !matches!(plain_char(&second), Some('[' | 'O')) || !poll(Duration::ZERO)? {
            self.pending.push_back(second);
            return Ok(first);
        }
        let third = read()?;
        let arrow = match plain_char(&third) {
            Some('A') => KeyCode::Up,
            Some('B') => KeyCode::Down,
            Some('C') => KeyCode::Right,
            Some('D') => KeyCode::Left,
            _ => {
                self.pending.push_back(second);
                self.pending.push_back(third);
                return Ok(first);
            }
        };
        Ok(Event::Key(KeyEvent::new(arrow, KeyModifiers::ALT)))
    }
}

#[derive(Debug, PartialEq)]
enum BurstInput {
    Key(KeyEvent),
    Pasted(char),
}

impl InputBurst {
    /// How long to wait for more input before classifying `key`. Only a plain
    /// Enter waits, so a chunk boundary right after a pasted line break is not
    /// mistaken for the end of the paste.
    fn lookahead(key: &KeyEvent) -> Duration {
        if key.code == KeyCode::Enter && key.kind != KeyEventKind::Release && plain_key(key) {
            PASTE_ENTER_LOOKAHEAD
        } else {
            Duration::ZERO
        }
    }

    /// `more_input` reports whether another event was ready within
    /// `lookahead(&key)` of reading this key at `now`.
    ///
    /// `draft_is_command` exempts an Enter that would run a known dashboard
    /// command: running one never launches a session, and scripted
    /// `/harness x⏎task` sequences are common.
    fn classify(
        &mut self,
        key: KeyEvent,
        now: Instant,
        more_input: bool,
        draft_is_command: bool,
    ) -> BurstInput {
        if key.kind == KeyEventKind::Release {
            return BurstInput::Key(key);
        }
        let continues = self
            .last_key_at
            .is_some_and(|last| now.saturating_duration_since(last) <= PASTE_BURST_GAP);
        if !continues {
            self.pasting = false;
            self.pasted_line_break = false;
        }
        self.last_key_at = Some(now);
        if !plain_key(&key) {
            return BurstInput::Key(key);
        }
        let character = match key.code {
            KeyCode::Enter => {
                // A single-line paste that ends in Enter still submits, as
                // typing it would; once a paste has shown a line break, its
                // trailing line break is part of the text too.
                if draft_is_command || !(more_input || self.pasted_line_break) {
                    return BurstInput::Key(key);
                }
                self.pasted_line_break = true;
                '\n'
            }
            KeyCode::Tab => '\t',
            KeyCode::Char(character) => character,
            _ => return BurstInput::Key(key),
        };
        if more_input || self.pasting {
            self.pasting = true;
            BurstInput::Pasted(character)
        } else {
            BurstInput::Key(key)
        }
    }
}

fn plain_key(key: &KeyEvent) -> bool {
    !key.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

fn handle_key(app: &mut App, key: KeyEvent) -> AppAction {
    if key.kind == KeyEventKind::Release {
        return AppAction::None;
    }
    if app.overlay == Overlay::Usage {
        app.overlay = Overlay::None;
        return AppAction::None;
    }
    if app.overlay == Overlay::VmDisk {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            app.overlay = Overlay::None;
            return AppAction::None;
        }
        return app.vm_disk_key(key.code);
    }
    if matches!(app.overlay, Overlay::Tour { .. }) {
        match key.code {
            KeyCode::Right | KeyCode::Enter | KeyCode::Char(' ' | 'l' | 'n') => app.tour_step(true),
            KeyCode::Left | KeyCode::Backspace | KeyCode::Char('h' | 'p') => app.tour_step(false),
            KeyCode::Esc | KeyCode::Char('q') => app.close_tour(),
            KeyCode::Char(digit @ '1'..='9') => app.tour_goto(digit as usize - '1' as usize),
            _ => {}
        }
        return AppAction::None;
    }
    let removal_key =
        key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('x');
    if !removal_key {
        app.disarm_removal();
    } else if key.kind == KeyEventKind::Repeat {
        return AppAction::None;
    }
    if matches!(key.code, KeyCode::Char('z' | 'Z'))
        && key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::SUPER)
        && !key.modifiers.contains(KeyModifiers::ALT)
    {
        if key.modifiers.contains(KeyModifiers::SHIFT) {
            app.redo_draft();
            return AppAction::None;
        }
        if app.overlay == Overlay::Composer(ComposerMode::NewSession) {
            app.undo_draft();
            return AppAction::None;
        }
    }
    if key.modifiers.contains(KeyModifiers::CONTROL) {
        return match key.code {
            KeyCode::Char('c') if matches!(app.overlay, Overlay::Composer(_)) => app.escape(),
            KeyCode::Char('s') if app.overlay == Overlay::None => {
                app.toggle_view();
                AppAction::None
            }
            KeyCode::Char('y') if app.overlay == Overlay::Composer(ComposerMode::NewSession) => {
                app.redo_draft();
                AppAction::None
            }
            KeyCode::Char('y')
                if app.overlay == Overlay::None
                    && std::env::var_os("AGENTVIEW_DISABLE_CTRL_Y").is_none() =>
            {
                app.toggle_scheduled();
                AppAction::None
            }
            KeyCode::Char('r') if app.overlay == Overlay::None => {
                app.start_rename();
                AppAction::None
            }
            KeyCode::Char('m') if app.overlay == Overlay::None => {
                app.start_move();
                AppAction::None
            }
            KeyCode::Char('r') if app.overlay == Overlay::ModelPicker => {
                let provider = app.launch_provider.clone();
                app.retry_model_load(&provider);
                AppAction::LoadModels { provider }
            }
            KeyCode::Char('f') if app.overlay == Overlay::None => {
                app.start_filter();
                AppAction::None
            }
            KeyCode::Char('p') | KeyCode::Char('t')
                if matches!(app.overlay, Overlay::None | Overlay::Peek) =>
            {
                app.toggle_pause()
            }
            KeyCode::Char('g')
                if matches!(
                    app.overlay,
                    Overlay::None | Overlay::Composer(ComposerMode::NewSession)
                ) =>
            {
                AppAction::BrowseHidden
            }
            KeyCode::Char('g') if app.overlay == Overlay::HiddenPicker => app.close_hidden_picker(),
            KeyCode::Char('z') if app.overlay == Overlay::None => AppAction::UndoHide,
            KeyCode::Char('o')
                if matches!(
                    app.overlay,
                    Overlay::None | Overlay::Composer(ComposerMode::NewSession)
                ) =>
            {
                app.open_directory_picker();
                AppAction::None
            }
            KeyCode::Char('o') if app.overlay == Overlay::DirectoryPicker => app.escape(),
            KeyCode::Char('l') if app.overlay == Overlay::None => AppAction::Refresh,
            KeyCode::Char('k')
                if matches!(
                    app.overlay,
                    Overlay::None | Overlay::Composer(ComposerMode::NewSession)
                ) =>
            {
                AppAction::ToggleVoice
            }
            KeyCode::Char('b')
                if matches!(
                    app.overlay,
                    Overlay::None | Overlay::Composer(ComposerMode::NewSession)
                ) =>
            {
                app.switch_model_provider()
            }
            KeyCode::Char('x') => match app.overlay.clone() {
                Overlay::Confirm(_) => app.activate(),
                Overlay::None | Overlay::Peek => app.start_confirm(),
                _ => AppAction::None,
            },
            KeyCode::Char('a') if app.overlay == Overlay::None => {
                app.start_archive_confirm();
                AppAction::None
            }
            KeyCode::Char('j') => {
                app.push_input('\n');
                AppAction::None
            }
            KeyCode::Enter if app.draft_accepts_line_breaks() => {
                app.push_input('\n');
                AppAction::None
            }
            KeyCode::Char('a') if app.input_cursor_movable() => {
                app.move_input_cursor(CursorMovement::LineStart);
                AppAction::None
            }
            KeyCode::Char('e') if app.input_cursor_movable() => {
                app.move_input_cursor(CursorMovement::LineEnd);
                AppAction::None
            }
            KeyCode::Char('w') | KeyCode::Backspace => {
                app.delete_previous_word();
                AppAction::None
            }
            KeyCode::Char('u') => {
                app.delete_to_line_start();
                AppAction::None
            }
            KeyCode::Char('d') if app.input_cursor_movable() => {
                app.delete_next_input();
                AppAction::None
            }
            KeyCode::Char('v') => app.request_image_paste(),
            _ => AppAction::None,
        };
    }

    // Ghostty pastes text and copied files itself; it forwards Cmd+V as a key
    // only when the clipboard holds nothing but image data.
    if key.modifiers.contains(KeyModifiers::SUPER) && key.code == KeyCode::Char('v') {
        return app.request_image_paste();
    }
    if key.modifiers.contains(KeyModifiers::SUPER)
        && app.input_cursor_movable()
        && matches!(key.code, KeyCode::Char('a' | 'c' | 'x'))
    {
        match key.code {
            KeyCode::Char('a') => app.select_all_input(),
            KeyCode::Char('c') => {
                if let Some(text) = app.selected_input_text() {
                    copy_to_clipboard(app, &text, "copied");
                }
            }
            _ => {
                if let Some(text) = app.cut_input_selection() {
                    copy_to_clipboard(app, &text, "cut");
                }
            }
        }
        return AppAction::None;
    }
    if key.modifiers.contains(KeyModifiers::SUPER)
        && key.code == KeyCode::Char('k')
        && matches!(
            app.overlay,
            Overlay::None | Overlay::Composer(ComposerMode::NewSession)
        )
    {
        return AppAction::ToggleVoice;
    }
    if key.modifiers.contains(KeyModifiers::SUPER)
        && key.code == KeyCode::Char('g')
        && matches!(app.overlay, Overlay::None | Overlay::Peek)
    {
        return app.toggle_pause();
    }
    if key.modifiers.contains(KeyModifiers::SUPER)
        && key.code == KeyCode::Char('z')
        && app.overlay == Overlay::None
    {
        return AppAction::UndoHide;
    }
    if key.modifiers.contains(KeyModifiers::SUPER) && key.code == KeyCode::Char('p') {
        match app.overlay {
            Overlay::None | Overlay::Composer(ComposerMode::NewSession) => {
                return AppAction::BrowseHidden
            }
            Overlay::HiddenPicker => return app.close_hidden_picker(),
            _ => {}
        }
    }
    if key.modifiers.contains(KeyModifiers::SUPER) && key.code == KeyCode::Char('o') {
        return match app.overlay {
            Overlay::None | Overlay::Composer(ComposerMode::NewSession) => {
                app.open_directory_picker();
                AppAction::None
            }
            Overlay::DirectoryPicker => app.escape(),
            _ => AppAction::None,
        };
    }
    if key.modifiers.contains(KeyModifiers::SUPER)
        && key.code == KeyCode::Char('m')
        && app.overlay == Overlay::None
    {
        app.start_move();
        return AppAction::None;
    }
    if key.modifiers.contains(KeyModifiers::SUPER) && key.code == KeyCode::Backspace {
        app.delete_to_line_start();
        return AppAction::None;
    }
    if key.modifiers.contains(KeyModifiers::ALT) && key.code == KeyCode::Backspace {
        app.delete_previous_word();
        return AppAction::None;
    }
    if key.modifiers.contains(KeyModifiers::ALT)
        && key.code == KeyCode::Delete
        && app.input_cursor_movable()
    {
        app.delete_next_word();
        return AppAction::None;
    }
    if key.modifiers.contains(KeyModifiers::SUPER) && app.overlay == Overlay::None {
        match key.code {
            KeyCode::Up => {
                app.select_across_groups(-1);
                return AppAction::None;
            }
            KeyCode::Down => {
                app.select_across_groups(1);
                return AppAction::None;
            }
            _ => {}
        }
    }
    if key.modifiers.contains(KeyModifiers::ALT) && app.overlay == Overlay::None {
        match key.code {
            KeyCode::Up => return app.move_selected_session(-1),
            KeyCode::Down => return app.move_selected_session(1),
            _ => {}
        }
    }
    if key.code == KeyCode::Enter
        && key
            .modifiers
            .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)
        && app.draft_accepts_line_breaks()
    {
        app.push_input('\n');
        return AppAction::None;
    }
    if key.code == KeyCode::Enter && app.take_backslash_line_break() {
        return AppAction::None;
    }
    if app.input_cursor_movable() {
        let by_word = key.modifiers.contains(KeyModifiers::ALT);
        let by_line = key.modifiers.contains(KeyModifiers::SUPER);
        let movement = match key.code {
            KeyCode::Up if by_line && !app.picker_filter_active() => {
                Some(CursorMovement::TextStart)
            }
            KeyCode::Down if by_line && !app.picker_filter_active() => {
                Some(CursorMovement::TextEnd)
            }
            KeyCode::Left if by_line => Some(CursorMovement::LineStart),
            KeyCode::Right if by_line => Some(CursorMovement::LineEnd),
            KeyCode::Left if by_word => Some(CursorMovement::WordLeft),
            KeyCode::Right if by_word => Some(CursorMovement::WordRight),
            // Terminals without "Option as Meta" arrow sequences send
            // Option+Left/Right as the readline ESC b / ESC f.
            KeyCode::Char('b') if by_word => Some(CursorMovement::WordLeft),
            KeyCode::Char('f') if by_word => Some(CursorMovement::WordRight),
            KeyCode::Left => Some(CursorMovement::Left),
            KeyCode::Right => Some(CursorMovement::Right),
            // A search field is one line, and the picker needs Up/Down to
            // move its selection.
            KeyCode::Up if !app.picker_filter_active() => Some(CursorMovement::Up),
            KeyCode::Down if !app.picker_filter_active() => Some(CursorMovement::Down),
            KeyCode::Home => Some(CursorMovement::LineStart),
            KeyCode::End => Some(CursorMovement::LineEnd),
            _ => None,
        };
        if let Some(movement) = movement {
            if key.modifiers.contains(KeyModifiers::SHIFT) {
                app.extend_input_selection(movement);
            } else {
                app.move_input_cursor(movement);
            }
            return AppAction::None;
        }
        if key.code == KeyCode::Delete {
            app.delete_next_input();
            return AppAction::None;
        }
    }

    // A Cmd shortcut nothing above claimed is not typing.
    if key.modifiers.contains(KeyModifiers::SUPER) && matches!(key.code, KeyCode::Char(_)) {
        return AppAction::None;
    }

    match key.code {
        KeyCode::F(6) if key.modifiers.is_empty() && app.overlay == Overlay::None => {
            app.start_move();
            AppAction::None
        }
        KeyCode::Esc => app.escape(),
        KeyCode::Char('y')
            if app.overlay == Overlay::Peek
                && app
                    .selected_session()
                    .is_some_and(|session| session.capabilities.contains(&Capability::Approve)) =>
        {
            app.resolve_approval(true)
        }
        KeyCode::Char('n')
            if app.overlay == Overlay::Peek
                && app
                    .selected_session()
                    .is_some_and(|session| session.capabilities.contains(&Capability::Decline)) =>
        {
            app.resolve_approval(false)
        }
        KeyCode::Char('?') if app.overlay == Overlay::None || app.overlay == Overlay::Help => {
            app.toggle_help();
            AppAction::None
        }
        KeyCode::Up if app.overlay == Overlay::ModelPicker => {
            app.move_model_selection(-1);
            AppAction::None
        }
        KeyCode::Down if app.overlay == Overlay::ModelPicker => {
            app.move_model_selection(1);
            AppAction::None
        }
        KeyCode::PageUp if app.overlay == Overlay::ModelPicker => {
            app.move_model_page(-1);
            AppAction::None
        }
        KeyCode::PageDown if app.overlay == Overlay::ModelPicker => {
            app.move_model_page(1);
            AppAction::None
        }
        KeyCode::Up | KeyCode::BackTab if app.overlay == Overlay::HiddenPicker => {
            app.move_hidden_selection(-1);
            AppAction::None
        }
        KeyCode::Down | KeyCode::Tab if app.overlay == Overlay::HiddenPicker => {
            app.move_hidden_selection(1);
            AppAction::None
        }
        KeyCode::PageUp if app.overlay == Overlay::HiddenPicker => {
            app.move_hidden_page(-1);
            AppAction::None
        }
        KeyCode::PageDown if app.overlay == Overlay::HiddenPicker => {
            app.move_hidden_page(1);
            AppAction::None
        }
        KeyCode::Up | KeyCode::BackTab if app.overlay == Overlay::DirectoryPicker => {
            app.move_directory_selection(-1);
            AppAction::None
        }
        KeyCode::Down | KeyCode::Tab if app.overlay == Overlay::DirectoryPicker => {
            app.move_directory_selection(1);
            AppAction::None
        }
        KeyCode::PageUp if app.overlay == Overlay::DirectoryPicker => {
            app.move_directory_page(-1);
            AppAction::None
        }
        KeyCode::PageDown if app.overlay == Overlay::DirectoryPicker => {
            app.move_directory_page(1);
            AppAction::None
        }
        KeyCode::Up | KeyCode::Left
            if matches!(app.overlay, Overlay::MigrationTargetPicker { .. }) =>
        {
            app.move_migration_selection(-1);
            AppAction::None
        }
        KeyCode::Down | KeyCode::Right
            if matches!(app.overlay, Overlay::MigrationTargetPicker { .. }) =>
        {
            app.move_migration_selection(1);
            AppAction::None
        }
        KeyCode::PageUp if matches!(app.overlay, Overlay::MigrationTargetPicker { .. }) => {
            app.move_migration_page(-1);
            AppAction::None
        }
        KeyCode::PageDown if matches!(app.overlay, Overlay::MigrationTargetPicker { .. }) => {
            app.move_migration_page(1);
            AppAction::None
        }
        KeyCode::Char('l')
            if app.overlay == Overlay::ModelPicker
                && app.models_error.is_some()
                && app.models_auth_available =>
        {
            app.activate()
        }
        KeyCode::Up | KeyCode::Left if app.overlay == Overlay::HarnessPicker => {
            app.move_harness_selection(-1);
            AppAction::None
        }
        KeyCode::Down | KeyCode::Right if app.overlay == Overlay::HarnessPicker => {
            app.move_harness_selection(1);
            AppAction::None
        }
        KeyCode::Up if app.overlay == Overlay::None => {
            app.select_previous();
            AppAction::None
        }
        KeyCode::Down if app.overlay == Overlay::None => {
            app.select_next();
            AppAction::None
        }
        KeyCode::Right if app.overlay == Overlay::None => app.activate(),
        KeyCode::Left if app.overlay == Overlay::Peek => app.escape(),
        KeyCode::Enter => app.activate(),
        KeyCode::Char(' ') if app.overlay == Overlay::None || app.overlay == Overlay::Peek => {
            app.toggle_peek();
            if app.overlay == Overlay::Peek {
                app.selected_session()
                    .map(|session| AppAction::Inspect {
                        session_id: session.id.clone(),
                    })
                    .unwrap_or(AppAction::None)
            } else {
                AppAction::None
            }
        }
        KeyCode::Backspace if app.overlay != Overlay::HarnessPicker => {
            app.pop_input();
            AppAction::None
        }
        KeyCode::Tab if app.overlay == Overlay::None => {
            app.start_new_session(None);
            AppAction::None
        }
        KeyCode::Tab if app.overlay == Overlay::Composer(crate::app::ComposerMode::NewSession) => {
            app.open_harness_picker();
            AppAction::None
        }
        KeyCode::BackTab
            if app.overlay == Overlay::Composer(crate::app::ComposerMode::NewSession) =>
        {
            app.open_model_picker()
        }
        KeyCode::BackTab if app.overlay == Overlay::None => {
            app.start_new_session(None);
            app.open_model_picker()
        }
        KeyCode::Tab if app.overlay == Overlay::HarnessPicker => {
            app.move_harness_selection(1);
            AppAction::None
        }
        KeyCode::Tab if app.overlay == Overlay::ModelPicker => {
            app.move_model_selection(1);
            AppAction::None
        }
        KeyCode::Tab if matches!(app.overlay, Overlay::MigrationTargetPicker { .. }) => {
            app.move_migration_selection(1);
            AppAction::None
        }
        KeyCode::BackTab if app.overlay == Overlay::HarnessPicker => {
            app.move_harness_selection(-1);
            AppAction::None
        }
        KeyCode::BackTab if app.overlay == Overlay::ModelPicker => {
            app.move_model_selection(-1);
            AppAction::None
        }
        KeyCode::BackTab if matches!(app.overlay, Overlay::MigrationTargetPicker { .. }) => {
            app.move_migration_selection(-1);
            AppAction::None
        }
        KeyCode::Char(digit) if app.overlay == Overlay::HarnessPicker && digit.is_ascii_digit() => {
            if let Some(number) = digit.to_digit(10) {
                app.choose_harness_number(number as usize);
            }
            AppAction::None
        }
        KeyCode::Char('/') if app.overlay == Overlay::None => {
            app.start_new_session(Some('/'));
            AppAction::None
        }
        KeyCode::Char('q') if app.overlay == Overlay::None && app.selection.is_none() => {
            app.should_quit = true;
            AppAction::Quit
        }
        KeyCode::Char(character) if app.overlay == Overlay::None => {
            app.start_new_session(Some(character));
            AppAction::None
        }
        KeyCode::Char(character) => {
            app.push_input(character);
            AppAction::None
        }
        _ => AppAction::None,
    }
}

trait DashboardTerminal {
    fn suspend_dashboard(&mut self) -> Result<()>;
    fn resume_dashboard(&mut self) -> Result<()>;
}

trait DashboardControl {
    fn inspect_session(&self, session: &AgentSession) -> Result<String>;
    fn open_session(&self, session: &AgentSession) -> Result<ControlOutcome>;
    fn launch_session(
        &self,
        provider: Provider,
        model: Option<String>,
        prompt: String,
        cwd: Option<PathBuf>,
        host: Option<String>,
    ) -> Result<ControlOutcome>;
    fn launch_foreground_session(
        &self,
        provider: Provider,
        model: Option<String>,
        prompt: String,
        cwd: Option<PathBuf>,
        host: Option<String>,
    ) -> Result<ControlOutcome> {
        self.launch_session(provider, model, prompt, cwd, host)
    }
    fn authenticate_provider(&self, provider: &Provider) -> Result<ControlOutcome> {
        Err(anyhow!(
            "{} does not expose interactive login",
            provider.label()
        ))
    }
    fn setup_provider(&self, provider: &Provider) -> Result<ControlOutcome> {
        Err(anyhow!("{} setup is unavailable", provider.label()))
    }
    fn setup_launch_option(&self, provider: &Provider, _option: &str) -> Result<ControlOutcome> {
        Err(anyhow!(
            "{} launch-option setup is unavailable",
            provider.label()
        ))
    }
    fn supports_authentication(&self, _provider: &Provider) -> bool {
        false
    }
    fn reply_session(&self, session: &AgentSession, prompt: &str) -> Result<ControlOutcome>;
    fn resolve_session_approval(
        &self,
        session: &AgentSession,
        accept: bool,
    ) -> Result<ControlOutcome>;
    fn respond_session_input(&self, session: &AgentSession, answer: &str)
        -> Result<ControlOutcome>;
    fn interrupt_session(&self, session: &AgentSession) -> Result<ControlOutcome>;
    fn archive_session(&self, session: &AgentSession) -> Result<ControlOutcome>;
    fn delete_session(&self, session: &AgentSession) -> Result<ControlOutcome>;
    fn take_removal_request(&self) -> bool {
        false
    }
}

impl DashboardControl for ControlHub {
    fn inspect_session(&self, session: &AgentSession) -> Result<String> {
        // A fixture row has no provider transcript; its summary is the detail.
        if !self.provider_io_enabled() {
            return Ok(session.summary.clone());
        }
        self.inspect(session)
    }

    fn take_removal_request(&self) -> bool {
        crate::native_session::take_removal_request()
    }

    fn open_session(&self, session: &AgentSession) -> Result<ControlOutcome> {
        self.open(session)
    }

    fn launch_session(
        &self,
        provider: Provider,
        model: Option<String>,
        prompt: String,
        cwd: Option<PathBuf>,
        host: Option<String>,
    ) -> Result<ControlOutcome> {
        self.launch_with(provider, model, prompt, cwd, host)
    }

    fn launch_foreground_session(
        &self,
        provider: Provider,
        model: Option<String>,
        prompt: String,
        cwd: Option<PathBuf>,
        host: Option<String>,
    ) -> Result<ControlOutcome> {
        self.launch_foreground_with(provider, model, prompt, cwd, host)
    }

    fn authenticate_provider(&self, provider: &Provider) -> Result<ControlOutcome> {
        self.authenticate(provider)
    }

    fn setup_provider(&self, provider: &Provider) -> Result<ControlOutcome> {
        self.setup_provider(provider)
    }

    fn setup_launch_option(&self, provider: &Provider, option: &str) -> Result<ControlOutcome> {
        self.setup_launch_option(provider, option)
    }

    fn supports_authentication(&self, provider: &Provider) -> bool {
        self.supports_authentication(provider)
    }

    fn reply_session(&self, session: &AgentSession, prompt: &str) -> Result<ControlOutcome> {
        self.reply(session, prompt)
    }

    fn resolve_session_approval(
        &self,
        session: &AgentSession,
        accept: bool,
    ) -> Result<ControlOutcome> {
        self.resolve_approval(session, accept)
    }

    fn respond_session_input(
        &self,
        session: &AgentSession,
        answer: &str,
    ) -> Result<ControlOutcome> {
        self.respond_input(session, answer)
    }

    fn interrupt_session(&self, session: &AgentSession) -> Result<ControlOutcome> {
        self.interrupt(session)
    }

    fn archive_session(&self, session: &AgentSession) -> Result<ControlOutcome> {
        self.archive(session)
    }

    fn delete_session(&self, session: &AgentSession) -> Result<ControlOutcome> {
        self.delete(session)
    }
}

fn scope_launch_notice(scope: crate::work_view::Scope) -> &'static str {
    match scope {
        crate::work_view::Scope::Personal => "choose a personal folder before starting a session",
        _ => "choose a work folder before starting a session",
    }
}

fn dispatch_action<T: DashboardTerminal, C: DashboardControl>(
    terminal: &mut T,
    app: &mut App,
    action: AppAction,
    control: &C,
) -> ActionEffect {
    match action {
        AppAction::SetCompletedVisibility { include_completed } => ActionEffect {
            refresh: true,
            completed_visibility: Some(include_completed),
            ..ActionEffect::default()
        },
        AppAction::RemoteHostsChanged => ActionEffect {
            refresh: true,
            ..ActionEffect::default()
        },
        AppAction::LoadModels { provider } => ActionEffect {
            load_models: Some(provider),
            ..ActionEffect::default()
        },
        AppAction::PasteImage => {
            paste_clipboard_image(app);
            ActionEffect::default()
        }
        AppAction::Authenticate { provider } => {
            if let Err(error) = terminal.suspend_dashboard() {
                app.set_notice(format!("failed to suspend dashboard: {error:#}"));
                return ActionEffect::default();
            }
            let result = control.authenticate_provider(&provider);
            let resume = terminal.resume_dashboard();
            match (result, resume) {
                (Ok(outcome), Ok(())) => {
                    app.set_notice(outcome.message);
                    app.retry_model_load(&provider);
                    ActionEffect {
                        refresh: true,
                        load_models: Some(provider),
                        ..ActionEffect::default()
                    }
                }
                (Err(error), Ok(())) => {
                    app.set_notice(format!("login failed: {error:#}"));
                    ActionEffect::default()
                }
                (_, Err(error)) => {
                    app.set_notice(format!("failed to restore dashboard: {error:#}"));
                    ActionEffect::default()
                }
            }
        }
        AppAction::CopyOnboarding => {
            match crate::clipboard::copy_text(crate::onboarding::PROMPT) {
                Ok(()) => app.set_notice("Setup prompt copied. Paste it into your coding agent."),
                Err(error) => app.set_notice(format!("{error:#}")),
            }
            ActionEffect::default()
        }
        AppAction::SetupProvider { provider } => {
            if let Err(error) = terminal.suspend_dashboard() {
                app.set_notice(format!("failed to suspend dashboard: {error:#}"));
                return ActionEffect::default();
            }
            let result = control.setup_provider(&provider);
            let resume = terminal.resume_dashboard();
            match (result, resume) {
                (Ok(outcome), Ok(())) => {
                    app.set_notice(outcome.message);
                    ActionEffect {
                        refresh: true,
                        ..ActionEffect::default()
                    }
                }
                (Err(error), Ok(())) => {
                    app.set_notice(format!("setup failed: {error:#}"));
                    ActionEffect::default()
                }
                (_, Err(error)) => {
                    app.set_notice(format!("failed to restore dashboard: {error:#}"));
                    ActionEffect::default()
                }
            }
        }
        AppAction::SetupLaunchOption { provider, option } => {
            if let Err(error) = terminal.suspend_dashboard() {
                app.set_notice(format!("failed to suspend dashboard: {error:#}"));
                return ActionEffect::default();
            }
            let result = control.setup_launch_option(&provider, &option);
            let resume = terminal.resume_dashboard();
            match (result, resume) {
                (Ok(outcome), Ok(())) => {
                    app.set_notice(outcome.message);
                    app.retry_model_load(&provider);
                    ActionEffect {
                        refresh: true,
                        load_models: Some(provider),
                        ..ActionEffect::default()
                    }
                }
                (Err(error), Ok(())) => {
                    app.set_notice(format!("shell setup failed: {error:#}"));
                    ActionEffect::default()
                }
                (_, Err(error)) => {
                    app.set_notice(format!("failed to restore dashboard: {error:#}"));
                    ActionEffect::default()
                }
            }
        }
        AppAction::SetPaused { .. }
        | AppAction::SetPausedMany { .. }
        | AppAction::ScheduleVisibility { .. }
        | AppAction::SetSortKeys { .. }
        | AppAction::ToggleVoice
        | AppAction::SaveVoiceKey { .. }
        | AppAction::VoiceProvider(_)
        | AppAction::VoiceForget
        | AppAction::VoiceSpeed(_) => ActionEffect::default(),
        AppAction::Hide { session_ids } => ActionEffect {
            hide_session_ids: session_ids,
            ..ActionEffect::default()
        },
        AppAction::Rename { session_id, name } => ActionEffect {
            refresh: true,
            session_alias: Some((session_id, name)),
            ..ActionEffect::default()
        },
        AppAction::Migrate { .. } => {
            unreachable!("migration actions are dispatched by the asynchronous worker")
        }
        AppAction::Launch {
            provider,
            model,
            prompt,
            cwd,
            host,
        } => {
            if app.scope != crate::work_view::Scope::All
                && !cwd.as_ref().is_some_and(|path| app.scope_allows(path))
            {
                app.set_notice(scope_launch_notice(app.scope));
                return ActionEffect::default();
            }
            let known_session_ids = provider_session_ids(app, &provider);
            let result = control.launch_session(provider.clone(), model, prompt, cwd, host);
            match result {
                Ok(outcome) => {
                    app.set_notice(outcome.message);
                    ActionEffect {
                        refresh: true,
                        pending_launch: outcome.provider_session_hint.map(|provider_session_id| {
                            PendingLaunchIntent {
                                provider,
                                provider_session_id,
                                known_session_ids,
                            }
                        }),
                        ..ActionEffect::default()
                    }
                }
                Err(error) => {
                    app.set_notice(format!("launch failed: {error:#}"));
                    ActionEffect {
                        refresh: true,
                        ..ActionEffect::default()
                    }
                }
            }
        }
        AppAction::Open { session_id } => {
            let refresh = handle_action_legacy(
                terminal,
                app,
                AppAction::Open {
                    session_id: session_id.clone(),
                },
                control,
            );
            if !control.take_removal_request() || !app.select_and_reveal_session(&session_id) {
                return ActionEffect {
                    refresh,
                    ..ActionEffect::default()
                };
            }
            let removal = app.start_confirm();
            let mut effect = dispatch_action(terminal, app, removal, control);
            effect.refresh |= refresh;
            effect
        }
        other => ActionEffect {
            refresh: handle_action_legacy(terminal, app, other, control),
            ..ActionEffect::default()
        },
    }
}

fn copy_to_clipboard(app: &mut App, text: &str, done: &str) {
    match crate::clipboard::copy_text(text) {
        Ok(()) => app.set_notice(done),
        Err(error) => app.set_notice(format!("{done} failed: {error:#}")),
    }
}

fn paste_clipboard_image(app: &mut App) {
    match crate::clipboard::default_image_dir()
        .and_then(|dir| crate::clipboard::save_clipboard_image(&dir))
    {
        Ok(Some(path)) => app.attach_image(path),
        Ok(None) => app.set_notice("the clipboard has no image"),
        Err(error) => app.set_notice(format!("image paste failed: {error:#}")),
    }
}

#[cfg(test)]
fn handle_action<T: DashboardTerminal, C: DashboardControl>(
    terminal: &mut T,
    app: &mut App,
    action: AppAction,
    control: &C,
) -> bool {
    dispatch_action(terminal, app, action, control).refresh
}

fn handle_action_legacy<T: DashboardTerminal, C: DashboardControl>(
    terminal: &mut T,
    app: &mut App,
    action: AppAction,
    control: &C,
) -> bool {
    match action {
        AppAction::None
        | AppAction::Quit
        | AppAction::SetCompletedVisibility { .. }
        | AppAction::RemoteHostsChanged
        | AppAction::LoadModels { .. }
        | AppAction::Authenticate { .. }
        | AppAction::SetupProvider { .. }
        | AppAction::CopyOnboarding
        | AppAction::SetupLaunchOption { .. }
        | AppAction::Migrate { .. }
        | AppAction::Hide { .. }
        | AppAction::SetPaused { .. }
        | AppAction::SetPausedMany { .. }
        | AppAction::ScheduleVisibility { .. }
        | AppAction::SetSortKeys { .. }
        | AppAction::BrowseHidden
        | AppAction::VmDiskRescan
        | AppAction::VmDiskCleanup { .. }
        | AppAction::UndoHide
        | AppAction::ToggleVoice
        | AppAction::SaveVoiceKey { .. }
        | AppAction::VoiceProvider(_)
        | AppAction::VoiceForget
        | AppAction::VoiceSpeed(_)
        | AppAction::PasteImage
        | AppAction::Unhide { .. }
        | AppAction::Restore { .. } => false,
        AppAction::Refresh => {
            app.set_notice("refreshing provider sessions…");
            true
        }
        AppAction::Inspect { session_id } => {
            let Some(session) = app
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == session_id)
                .cloned()
            else {
                app.set_notice("the selected session disappeared during refresh");
                return false;
            };
            match control.inspect_session(&session) {
                Ok(detail) => app.set_detail(session_id, detail),
                Err(error) => app.set_notice(format!("inspect failed: {error:#}")),
            }
            false
        }
        AppAction::Open { session_id } => {
            let Some(session) = app
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == session_id)
                .cloned()
            else {
                crate::perf!("open-result", "session={session_id} error=disappeared");
                app.set_notice("the selected session disappeared during refresh");
                return false;
            };
            if let Err(error) = terminal.suspend_dashboard() {
                crate::perf!(
                    "open-result",
                    "session={session_id} error=suspend: {error:#}"
                );
                app.set_notice(format!("failed to suspend dashboard: {error:#}"));
                return false;
            }
            let started = Instant::now();
            // A voice call hears which session is in front while it is open.
            if !app.scope_allows(&session.cwd) {
                let _ = terminal.resume_dashboard();
                app.set_notice(match app.scope {
                    crate::work_view::Scope::Personal => {
                        "that session is outside the personal view"
                    }
                    _ => "that session is outside the work view",
                });
                return false;
            }
            if app.work_roots.contains(&session.cwd) {
                app.last_work_session = Some(session.id.clone());
            } else {
                app.last_personal_session = Some(session.id.clone());
            }
            crate::voice::set_viewing(Some(session.id.clone()));
            let result = control.open_session(&session);
            if crate::work_view::native_scope_changed() {
                app.scope_native_return = Some(session.id.clone());
            }
            let resume_result = terminal.resume_dashboard();
            crate::perf!(
                "open-result",
                "session={session_id} in_front={} {}",
                crate::perf_log::ms(started.elapsed()),
                match &result {
                    Ok(outcome) => format!("ok={:?}", outcome.message),
                    Err(error) => format!("error={error:#}"),
                }
            );
            match (result, resume_result) {
                (Ok(outcome), Ok(())) => app.set_notice(outcome.message),
                (Err(error), Ok(())) => {
                    app.set_notice(format!("failed to open session: {error:#}"))
                }
                (_, Err(error)) => {
                    app.set_notice(format!("failed to restore dashboard: {error:#}"))
                }
            }
            true
        }
        AppAction::Launch { .. } => unreachable!("launch actions are dispatched with effects"),
        AppAction::Reply { session_id, prompt } => {
            let Some(session) = app
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == session_id)
                .cloned()
            else {
                app.set_notice("the selected session disappeared during refresh");
                return false;
            };
            match control.reply_session(&session, &prompt) {
                Ok(outcome) => app.set_notice(outcome.message),
                Err(error) => app.set_notice(format!("reply refused: {error:#}")),
            }
            true
        }
        AppAction::ResolveApproval { session_id, accept } => {
            let Some(session) = app
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == session_id)
                .cloned()
            else {
                app.set_notice("the selected session disappeared during refresh");
                return false;
            };
            match control.resolve_session_approval(&session, accept) {
                Ok(outcome) => {
                    app.set_notice(outcome.message);
                    if let Ok(detail) = control.inspect_session(&session) {
                        app.set_detail(session_id, detail);
                    }
                }
                Err(error) => app.set_notice(format!("approval response refused: {error:#}")),
            }
            true
        }
        AppAction::RespondInput { session_id, answer } => {
            let Some(session) = app
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == session_id)
                .cloned()
            else {
                app.set_notice("the selected session disappeared during refresh");
                return false;
            };
            match control.respond_session_input(&session, &answer) {
                Ok(outcome) => {
                    app.set_notice(outcome.message);
                    if let Ok(detail) = control.inspect_session(&session) {
                        app.set_detail(session_id, detail);
                    }
                }
                Err(error) => app.set_notice(format!("input response refused: {error:#}")),
            }
            true
        }
        AppAction::Rename { .. } => unreachable!("rename actions are dispatched with effects"),
        AppAction::Interrupt { session_id } => {
            let Some(session) = app
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == session_id)
                .cloned()
            else {
                app.set_notice("the selected session disappeared during refresh");
                return false;
            };
            match control.interrupt_session(&session) {
                Ok(outcome) => app.set_notice(outcome.message),
                Err(error) => app.set_notice(format!("stop refused: {error:#}")),
            }
            true
        }
        AppAction::Archive { session_id } => {
            let Some(session) = app
                .snapshot
                .sessions
                .iter()
                .find(|session| session.id == session_id)
                .cloned()
            else {
                app.set_notice("the selected session disappeared during refresh");
                return false;
            };
            match control.archive_session(&session) {
                Ok(outcome) => app.set_notice(outcome.message),
                Err(error) => app.set_notice(format!("archive refused: {error:#}")),
            }
            true
        }
        AppAction::Delete { session_ids } => {
            let sessions = session_ids
                .iter()
                .map(|id| {
                    app.snapshot
                        .sessions
                        .iter()
                        .find(|session| &session.id == id)
                        .cloned()
                })
                .collect::<Option<Vec<_>>>();
            let Some(sessions) = sessions else {
                app.set_notice("a selected session disappeared during refresh");
                return false;
            };
            let count = sessions.len();
            for session in sessions {
                if let Err(error) = control.delete_session(&session) {
                    app.set_notice(format!("delete refused for {}: {error:#}", session.name));
                    return true;
                }
            }
            app.set_notice(format!(
                "deleted {count} managed session{}",
                if count == 1 { "" } else { "s" }
            ));
            true
        }
    }
}

struct TerminalSession {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    active: bool,
    // Gates every VT input mode, not only the Kitty keyboard flags: bracketed
    // paste rides on it too, because the legacy Windows console rejects both.
    keyboard_enhancement: bool,
    /// Last tab title written; native sessions overwrite it while they run.
    title: Option<String>,
    /// Whether the dashboard asks the terminal to report mouse events.
    mouse: bool,
}

// XTWINOPS title stack: the shell's own tab title comes back on exit.
// Terminals without a title stack ignore both sequences.
#[cfg(unix)]
const PUSH_TITLE: &str = "\x1b[22;0t";
#[cfg(unix)]
const POP_TITLE: &str = "\x1b[23;0t";

fn use_keyboard_enhancement(windows_legacy_event_api: bool) -> bool {
    // Crossterm's Windows event reader already distinguishes Enter from a
    // control-modified M key. Its legacy WinAPI command backend explicitly
    // rejects the Kitty keyboard-protocol push/pop commands, so those commands
    // are both unnecessary and startup-fatal on native Windows.
    !windows_legacy_event_api
}

impl TerminalSession {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        let keyboard_enhancement = use_keyboard_enhancement(cfg!(windows));
        execute!(stdout, EnterAlternateScreen)?;
        if keyboard_enhancement {
            execute!(
                stdout,
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                ),
                EnableBracketedPaste
            )?;
        }
        execute!(stdout, crossterm::cursor::Hide)?;
        #[cfg(unix)]
        execute!(stdout, crossterm::style::Print(PUSH_TITLE))?;
        let terminal = Terminal::new(CrosstermBackend::new(stdout))?;
        Ok(Self {
            terminal,
            active: true,
            keyboard_enhancement,
            title: None,
            mouse: false,
        })
    }

    /// Starts or stops asking the terminal to report clicks.
    fn set_mouse(&mut self, on: bool) {
        if self.mouse == on {
            return;
        }
        self.mouse = on;
        if self.active {
            let _ = if on {
                execute!(self.terminal.backend_mut(), EnableMouseCapture)
            } else {
                execute!(self.terminal.backend_mut(), DisableMouseCapture)
            };
        }
    }

    fn set_title(&mut self, title: &str) {
        if self.active && self.title.as_deref() != Some(title) {
            let written = execute!(
                self.terminal.backend_mut(),
                crossterm::terminal::SetTitle(title)
            );
            self.title = written.is_ok().then(|| title.to_owned());
        }
    }

    fn suspend(&mut self) -> Result<()> {
        if !self.active {
            return Ok(());
        }
        disable_raw_mode()?;
        if self.mouse {
            execute!(self.terminal.backend_mut(), DisableMouseCapture)?;
        }
        if self.keyboard_enhancement {
            execute!(
                self.terminal.backend_mut(),
                DisableBracketedPaste,
                PopKeyboardEnhancementFlags
            )?;
        }
        execute!(
            self.terminal.backend_mut(),
            LeaveAlternateScreen,
            crossterm::cursor::Show
        )?;
        self.active = false;
        Ok(())
    }

    fn resume(&mut self) -> Result<()> {
        if self.active {
            return Ok(());
        }
        enable_raw_mode()?;
        execute!(self.terminal.backend_mut(), EnterAlternateScreen)?;
        if self.keyboard_enhancement {
            execute!(
                self.terminal.backend_mut(),
                PushKeyboardEnhancementFlags(
                    KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                        | KeyboardEnhancementFlags::REPORT_EVENT_TYPES
                ),
                EnableBracketedPaste
            )?;
        }
        execute!(self.terminal.backend_mut(), crossterm::cursor::Hide)?;
        if self.mouse {
            execute!(self.terminal.backend_mut(), EnableMouseCapture)?;
        }
        self.terminal.clear()?;
        self.active = true;
        self.title = None;
        Ok(())
    }
}

impl DashboardTerminal for TerminalSession {
    fn suspend_dashboard(&mut self) -> Result<()> {
        watchdog::set_phase(watchdog::Phase::Front);
        self.suspend()
    }

    fn resume_dashboard(&mut self) -> Result<()> {
        let resumed = self.resume();
        watchdog::set_phase(watchdog::Phase::Dispatch);
        resumed
    }
}

/// Logs when the dashboard loop stops turning, and in which phase, so a
/// dashboard that ignores keys leaves a trace before it is restarted. Time
/// spent with a native session in front is not a stall.
mod watchdog {
    use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
    use std::time::{Duration, Instant};

    const STALL_AFTER: Duration = Duration::from_millis(1500);

    #[derive(Clone, Copy)]
    #[repr(u8)]
    pub enum Phase {
        Wait = 0,
        Updates = 1,
        PendingOpen = 2,
        Preview = 3,
        Draw = 4,
        Key = 5,
        Dispatch = 6,
        Front = 7,
    }

    const NAMES: [&str; 8] = [
        "wait",
        "updates",
        "pending-open",
        "preview",
        "draw",
        "key",
        "dispatch",
        "front",
    ];

    static PHASE: AtomicU8 = AtomicU8::new(Phase::Wait as u8);
    static TICK_MS: AtomicU64 = AtomicU64::new(0);

    fn epoch() -> Instant {
        static EPOCH: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *EPOCH.get_or_init(Instant::now)
    }

    fn now_ms() -> u64 {
        epoch().elapsed().as_millis() as u64
    }

    pub fn set_phase(phase: Phase) {
        PHASE.store(phase as u8, Ordering::Relaxed);
        TICK_MS.store(now_ms(), Ordering::Relaxed);
    }

    /// Watch the loop while the perf log is on.
    pub fn spawn() {
        if !crate::perf_log::enabled() {
            return;
        }
        set_phase(Phase::Wait);
        let _ = std::thread::Builder::new()
            .name("dashboard-watchdog".into())
            .spawn(|| {
                let mut stalled_since: Option<u64> = None;
                loop {
                    std::thread::sleep(Duration::from_millis(250));
                    let tick = TICK_MS.load(Ordering::Relaxed);
                    let phase = PHASE.load(Ordering::Relaxed);
                    let stuck = phase != Phase::Front as u8
                        && now_ms().saturating_sub(tick) >= STALL_AFTER.as_millis() as u64;
                    match (stalled_since, stuck) {
                        (None, true) => {
                            stalled_since = Some(tick);
                            crate::perf!(
                                "dashboard-stall",
                                "phase={} for={}ms",
                                NAMES[phase as usize],
                                now_ms() - tick
                            );
                        }
                        (Some(since), false) if tick != since => {
                            crate::perf!(
                                "dashboard-stall-end",
                                "stalled={}ms",
                                tick.saturating_sub(since)
                            );
                            stalled_since = None;
                        }
                        _ => {}
                    }
                }
            });
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        #[cfg(unix)]
        let _ = execute!(
            self.terminal.backend_mut(),
            crossterm::style::Print(POP_TITLE)
        );
        if !self.active {
            return;
        }
        let _ = disable_raw_mode();
        if self.mouse {
            let _ = execute!(self.terminal.backend_mut(), DisableMouseCapture);
        }
        if self.keyboard_enhancement {
            let _ = execute!(
                self.terminal.backend_mut(),
                DisableBracketedPaste,
                PopKeyboardEnhancementFlags
            );
        }
        let _ = execute!(
            self.terminal.backend_mut(),
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        let _ = self.terminal.show_cursor();
        // Leave the main screen's keyboard mode empty too: a provider shown earlier may have left
        // its own push there. The key that quit agentview is often released a moment later, and
        // the terminal still reports it in the kitty encoding until it has handled the pop. The
        // shell would print that report (";1:3u"), so wait it out and drop what is queued.
        #[cfg(unix)]
        if self.keyboard_enhancement {
            let _ = io::Write::write_all(self.terminal.backend_mut(), b"\x1b[<99u");
            let _ = io::Write::flush(self.terminal.backend_mut());
            thread::sleep(Duration::from_millis(50));
            unsafe { libc::tcflush(libc::STDIN_FILENO, libc::TCIFLUSH) };
        }
    }
}

#[cfg(test)]
mod tests {
    fn queued_session(n: usize) -> super::RestorableSession {
        use super::*;
        RestorableSession {
            id: format!("opencode:host:s{n:04}"),
            provider_session_id: format!("s{n:04}"),
            provider: Provider::OpenCode,
            name: format!("Session {n:04}"),
            cwd: "/work".into(),
            updated_at_ms: n as u64,
            transcript: String::new(),
        }
    }

    #[test]
    fn bulk_cached_union_keeps_first_catalog_and_final_merge_prefers_fresh_metadata() {
        use super::*;
        let index = crate::history_index::tests::fixture().1;
        let mut first = queued_session(10);
        first.name = "First catalog authority".into();
        let mut duplicate = first.clone();
        duplicate.name = "Later catalog loses".into();
        let only = queued_session(11);
        let catalogs = CatalogCache {
            entries: vec![
                (
                    index.clone(),
                    0,
                    BTreeMap::from([(first.id.clone(), first.clone())]),
                ),
                (
                    index,
                    0,
                    BTreeMap::from([
                        (duplicate.id.clone(), duplicate),
                        (only.id.clone(), only.clone()),
                    ]),
                ),
            ],
        };
        let cached = cached_inventory(&catalogs);
        assert_eq!(cached.len(), 2);
        assert_eq!(cached[&first.id], first);
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let request = FreshInventoryRequest {
            generation: app.picker_load_generation(),
            seed: app.picker_inventory_seed(),
            errors: Vec::new(),
        };
        let mut fresh = queued_session(10);
        fresh.name = "Fresh provider wins".into();
        let (results, updates) = mpsc::channel();
        publish_final_inventory(
            &catalogs,
            request,
            vec![fresh.clone(), queued_session(1)],
            Vec::new(),
            &results,
        );
        let mut pending = PendingRestorables::default();
        pending.receive(&app, updates.recv().unwrap());
        assert!(pending.tick(&mut app));
        assert_eq!(app.restorable[&fresh.id], fresh);
        assert_eq!(app.restorable[&only.id], only);
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "opencode:host:s0001",
                "opencode:host:s0010",
                "opencode:host:s0011"
            ]
        );
    }

    #[test]
    fn metadata_first_cached_rows_render_while_fresh_provider_is_held_and_errors_wait_for_eof() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let generation = app.picker_load_generation();
        let seed = app.picker_inventory_seed();
        let (entered, fresh_started) = mpsc::channel();
        let (release, held) = mpsc::channel();
        let index = crate::history_index::tests::fixture().1;
        let cached = queued_session(10);
        let catalogs = CatalogCache {
            entries: vec![(index, 0, BTreeMap::from([(cached.id.clone(), cached)]))],
        };
        let worker = RestorableWorker::start_with_fresh(
            move || {
                entered.send(()).unwrap();
                held.recv().unwrap();
                let mut renamed = queued_session(10);
                renamed.name = "Fresh authoritative title".into();
                (
                    vec![queued_session(1), renamed],
                    vec!["fresh provider failed".into()],
                )
            },
            catalogs,
        );
        worker.send(RestorableJob::List(generation, Vec::new(), Box::new(seed)));
        let mut pending = PendingRestorables::default();
        let provisional = worker.updates.recv().unwrap();
        assert!(matches!(&provisional, RestorableUpdate::Provisional(_, _)));
        fresh_started.recv().unwrap(); // Fresh callback is now held, not just queued.
        pending.receive(&app, provisional);
        assert!(pending.tick(&mut app));
        assert!(app.restorable_loading);
        assert_eq!(app.hidden_choices()[0].id, "opencode:host:s0010");
        assert!(app.notice.is_none());
        assert!(
            matches!(worker.updates.try_recv(), Err(TryRecvError::Empty)),
            "no fake final update while fresh provider is blocked"
        );
        release.send(()).unwrap();
        pending.receive(&app, worker.updates.recv().unwrap());
        assert!(pending.tick(&mut app));
        assert!(!app.restorable_loading);
        assert_eq!(
            app.restorable["opencode:host:s0010"].name,
            "Fresh authoritative title"
        );
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec!["opencode:host:s0001", "opencode:host:s0010"]
        );
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("fresh provider failed"));
        drop(worker);
    }

    #[test]
    fn metadata_first_reopening_gets_cached_rows_before_old_fresh_provider_is_released() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let first_generation = app.picker_load_generation();
        let (entered, started) = mpsc::channel();
        let (release, held) = mpsc::channel();
        let index = crate::history_index::tests::fixture().1;
        let cached = queued_session(10);
        let catalogs = CatalogCache {
            entries: vec![(index, 0, BTreeMap::from([(cached.id.clone(), cached)]))],
        };
        let mut calls = 0;
        let worker = RestorableWorker::start_with_fresh(
            move || {
                let call = calls;
                calls += 1;
                entered.send(call).unwrap();
                if call == 0 {
                    held.recv().unwrap();
                }
                (vec![queued_session(100 + call)], Vec::new())
            },
            catalogs,
        );
        worker.send(RestorableJob::List(
            first_generation,
            Vec::new(),
            Box::new(app.picker_inventory_seed()),
        ));
        let mut pending = PendingRestorables::default();
        pending.receive(&app, worker.updates.recv().unwrap());
        assert!(pending.tick(&mut app));
        assert_eq!(
            started.recv().unwrap(),
            0,
            "first fresh callback is actually blocked"
        );
        app.close_hidden_picker();
        app.open_restore_picker(Vec::new());
        let reopened_generation = app.picker_load_generation();
        worker.send(RestorableJob::List(
            reopened_generation,
            Vec::new(),
            Box::new(app.picker_inventory_seed()),
        ));
        // Timeout is a deadlock guard, not a latency acceptance assertion.
        let update = worker
            .updates
            .recv_timeout(Duration::from_secs(5))
            .expect("cached second opening must not wait for first fresh provider");
        assert!(
            matches!(&update, RestorableUpdate::Provisional(generation, _) if *generation == reopened_generation)
        );
        pending = PendingRestorables::default();
        pending.receive(&app, update);
        assert!(pending.tick(&mut app));
        assert_eq!(app.hidden_choices()[0].id, "opencode:host:s0010");
        assert!(app.restorable_loading);
        release.send(()).unwrap();
        assert_eq!(started.recv().unwrap(), 1);
        let update = worker.updates.recv().unwrap();
        assert!(
            matches!(&update, RestorableUpdate::Prepared(generation, _, _) if *generation == reopened_generation)
        );
        pending.receive(&app, update);
        assert!(pending.tick(&mut app));
        assert!(!app.restorable_loading);
        assert!(
            !app.restorable.contains_key("opencode:host:s0100"),
            "old fresh response was discarded off-UI"
        );
        assert!(app.restorable.contains_key("opencode:host:s0101"));
        drop(worker);
    }

    #[test]
    fn metadata_first_late_file_catalogs_publish_while_initial_list_had_no_indices() {
        use super::*;
        use crate::file_history::FileProvider;
        let (_claude_dir, claude) = crate::history_index::tests::file_fixture(FileProvider::Claude);
        let (_codex_dir, codex) = crate::history_index::tests::file_fixture(FileProvider::Codex);
        for (index, count) in [(&claude, 6), (&codex, 130)] {
            index
                .refresh(Arc::new(std::sync::atomic::AtomicBool::new(false)))
                .unwrap();
            let db = rusqlite::Connection::open(index.path()).unwrap();
            for n in 0..count {
                db.execute(
                    "INSERT INTO file_catalog VALUES(?1,?1,?2,'/work',99)",
                    rusqlite::params![format!("new{n:03}"), format!("Cached title {n}")],
                )
                .unwrap();
            }
        }
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let generation = app.picker_load_generation();
        let (entered, started) = mpsc::channel();
        let (release, held) = mpsc::channel();
        let worker = RestorableWorker::start_with_fresh(
            move || {
                entered.send(()).unwrap();
                held.recv().unwrap();
                (
                    vec![queued_session(999)],
                    vec!["fresh provider error".into()],
                )
            },
            CatalogCache::default(),
        );
        worker.send(RestorableJob::List(
            generation,
            Vec::new(),
            Box::new(app.picker_inventory_seed()),
        ));
        started.recv().unwrap();
        assert!(matches!(
            worker.updates.try_recv(),
            Err(TryRecvError::Empty)
        ));
        let mut pending = PendingRestorables::default();
        for (index, total) in [(claude, 6), (codex, 136)] {
            worker.send(RestorableJob::Catalog(index));
            let update = worker
                .updates
                .recv_timeout(Duration::from_secs(5))
                .expect("late catalog must publish while fresh provider is held");
            assert!(
                matches!(&update, RestorableUpdate::Provisional(generation_, _) if *generation_ == generation)
            );
            pending.receive(&app, update);
            assert!(pending.tick(&mut app));
            assert!(app.restorable_loading);
            assert_eq!(app.restorable.len(), total);
            assert!(app.notice.is_none());
        }
        assert!(app.restorable.contains_key("codex:host:new129"));
        assert!(
            matches!(started.try_recv(), Err(TryRecvError::Empty)),
            "late catalogs must not start duplicate fresh listings"
        );
        release.send(()).unwrap();
        pending.receive(&app, worker.updates.recv().unwrap());
        assert!(pending.tick(&mut app));
        assert!(!app.restorable_loading);
        assert_eq!(app.restorable.len(), 137);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("fresh provider error"));
        drop(worker);
    }

    #[test]
    fn metadata_first_pending_final_rebases_after_live_mutation_without_premature_eof() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let generation = app.picker_load_generation();
        let seed = app.picker_inventory_seed();
        let mut pending = PendingRestorables::default();
        pending.receive(
            &app,
            RestorableUpdate::Provisional(
                generation,
                Box::new(seed.clone().prepare(vec![queued_session(10)])),
            ),
        );
        assert!(pending.tick(&mut app));
        let mut fresh = queued_session(10);
        fresh.name = "Fresh title".into();
        pending.receive(
            &app,
            RestorableUpdate::Prepared(
                generation,
                Box::new(seed.prepare_final(vec![fresh, queued_session(1)])),
                vec!["fresh error".into()],
            ),
        );
        let newer = queued_session(5);
        app.merge_catalog_batch(vec![newer].into_iter());
        pending.receive(&app, RestorableUpdate::Catalog(vec![queued_session(20)]));
        assert!(!pending.tick(&mut app));
        assert!(pending.initial.is_none(), "never route final authority through Initial first-wins hydration after provisional adoption");
        assert!(app.restorable_loading);
        assert!(app.notice.is_none());
        let RestorableJob::RebaseFinal(generation, prepared, errors, context) =
            pending.rebase.take().unwrap()
        else {
            panic!("expected final rebase");
        };
        let prepared = thread::spawn(move || Box::new((*prepared).rebase_final(*context)))
            .join()
            .unwrap();
        let mut later = queued_session(10);
        later.name = "Catalog after original final".into();
        pending.receive(&app, RestorableUpdate::Catalog(vec![later]));
        pending.receive(
            &app,
            RestorableUpdate::RebasedFinal(generation, prepared, errors),
        );
        assert_eq!(
            pending.catalog.len(),
            2,
            "rebased result does not cover later queued Catalog messages"
        );
        assert!(pending.tick(&mut app));
        assert!(!app.restorable_loading);
        assert!(pending.tick(&mut app));
        assert_eq!(
            app.restorable["opencode:host:s0010"].name,
            "Catalog after original final"
        );
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "opencode:host:s0001",
                "opencode:host:s0005",
                "opencode:host:s0010",
                "opencode:host:s0020"
            ]
        );
        assert!(app.notice.as_deref().unwrap().contains("fresh error"));
    }

    #[test]
    fn prepared_inventory_adopts_at_once_preserves_later_catalog_and_retires_off_ui() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let prepared = app
            .picker_inventory_seed()
            .prepare((0..1025).map(queued_session).collect());
        let mut pending = PendingRestorables::default();
        pending.receive(&app, RestorableUpdate::Catalog(vec![queued_session(2000)]));
        pending.receive(
            &app,
            RestorableUpdate::Prepared(
                app.picker_load_generation(),
                Box::new(prepared),
                vec!["partial provider failure".into()],
            ),
        );
        pending.receive(&app, RestorableUpdate::Catalog(vec![queued_session(2001)]));
        assert!(pending.tick_with_budget(&mut app, || false));
        assert_eq!(app.picker_candidate_count(), 1025);
        assert!(!app.restorable_loading);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("partial provider failure"));
        assert!(pending.initial.is_none());
        assert_eq!(pending.retired.len(), 1);
        assert_eq!(pending.catalog.len(), 1);
        assert!(pending.tick(&mut app));
        assert!(app.restorable.contains_key("opencode:host:s2001"));
        assert!(!app.restorable.contains_key("opencode:host:s2000"));
    }

    #[test]
    fn superseded_prepared_seed_uses_bounded_fallback_and_keeps_newer_catalog() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let prepared = app
            .picker_inventory_seed()
            .prepare((0..1025).map(queued_session).collect());
        let mut newer = queued_session(0);
        newer.name = "Newer catalog name".into();
        app.merge_catalog_batch(vec![newer].into_iter());
        let mut pending = PendingRestorables::default();
        pending.receive(
            &app,
            RestorableUpdate::Prepared(
                app.picker_load_generation(),
                Box::new(prepared),
                Vec::new(),
            ),
        );
        pending.receive(&app, RestorableUpdate::Catalog(vec![queued_session(2001)]));
        assert!(!pending.tick_with_budget(&mut app, || false));
        assert!(
            pending.initial.is_none(),
            "no UI extraction of the prepared B-tree"
        );
        let RestorableJob::Fallback(generation, prepared, errors) =
            pending.take_fallback_job().unwrap()
        else {
            panic!("expected worker fallback job");
        };
        let sessions = std::thread::spawn(move || (*prepared).into_fallback())
            .join()
            .unwrap();
        pending.receive(
            &app,
            RestorableUpdate::Fallback(generation, sessions, errors),
        );
        assert!(pending.tick_with_budget(&mut app, || false));
        assert!(app.picker_candidate_count() <= 65);
        assert!(app.restorable_loading);
        assert_eq!(pending.catalog.len(), 1);
        assert_eq!(
            app.restorable["opencode:host:s0000"].name,
            "Newer catalog name"
        );
        while pending.initial.is_some() {
            pending.tick_with_budget(&mut app, || true);
        }
        assert!(pending.tick(&mut app));
        assert!(app.restorable.contains_key("opencode:host:s2001"));
        assert_eq!(app.picker_candidate_count(), 1026);
        let stale = app
            .picker_inventory_seed()
            .prepare(vec![queued_session(3000)]);
        let old_generation = app.picker_load_generation();
        app.open_restore_picker(Vec::new());
        pending.receive(
            &app,
            RestorableUpdate::Prepared(old_generation, Box::new(stale), Vec::new()),
        );
        assert!(pending.prepared.is_none());
        assert_eq!(pending.retired.len(), 1);
        assert!(!pending.tick(&mut app));
        assert_eq!(app.picker_candidate_count(), 0);
    }

    #[test]
    fn materialized_fallback_is_generation_guarded_and_never_overwrites_typed_input() {
        use super::*;
        for reopen in [false, true] {
            let mut app = App::new(SessionSnapshot::default());
            app.open_restore_picker(Vec::new());
            let prepared = app
                .picker_inventory_seed()
                .prepare((0..130).map(queued_session).collect());
            // Real inventory mutation rejects the prepared seed.
            app.merge_catalog_batch(vec![queued_session(999)].into_iter());
            let mut pending = PendingRestorables::default();
            pending.receive(
                &app,
                RestorableUpdate::Prepared(
                    app.picker_load_generation(),
                    Box::new(prepared),
                    vec!["provider error".into()],
                ),
            );
            assert!(!pending.tick(&mut app));
            let RestorableJob::Fallback(generation, prepared, errors) =
                pending.take_fallback_job().unwrap()
            else {
                panic!("expected worker fallback job");
            };
            if reopen {
                app.open_restore_picker(Vec::new());
            }
            app.hidden_filter = "typed while preparing".into();
            app.scope = crate::work_view::Scope::Work;
            let sessions = std::thread::spawn(move || (*prepared).into_fallback())
                .join()
                .unwrap();
            pending.receive(
                &app,
                RestorableUpdate::Fallback(generation, sessions, errors),
            );
            assert_eq!(app.hidden_filter, "typed while preparing");
            assert_eq!(app.scope, crate::work_view::Scope::Work);
            if reopen {
                assert!(pending.initial.is_none());
                assert_eq!(app.picker_candidate_count(), 0);
                assert!(app.restorable_loading);
            } else {
                while pending.initial.is_some() {
                    pending.tick(&mut app);
                }
                assert!(!app.restorable_loading);
                assert_eq!(
                    app.restorable.len(),
                    131,
                    "scope filters presentation, not stored metadata"
                );
                assert!(app.notice.as_deref().unwrap().contains("provider error"));
            }
        }
    }

    #[test]
    fn prepared_empty_inventory_finalizes_only_on_adoption() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let mut pending = PendingRestorables::default();
        pending.receive(
            &app,
            RestorableUpdate::Prepared(
                app.picker_load_generation(),
                Box::new(app.picker_inventory_seed().prepare(Vec::new())),
                Vec::new(),
            ),
        );
        assert!(app.restorable_loading);
        assert_eq!(app.overlay, Overlay::HiddenPicker);
        assert!(pending.tick(&mut app));
        assert!(!app.restorable_loading);
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("no hidden or older sessions to restore")
        );
    }

    #[test]
    fn initial_slice_caps_rows_checks_budget_and_returns_for_input_without_poll_delay() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let mut pending = PendingRestorables::default();
        pending.receive(
            &app,
            RestorableUpdate::Initial(
                app.picker_load_generation(),
                (0..1025).map(queued_session).collect(),
                Vec::new(),
            ),
        );
        assert_eq!(pending.input_poll_delay(false, true), Duration::ZERO);
        assert_eq!(pending.input_poll_delay(true, true), Duration::ZERO);
        let computed = app.picker_choices_computed();
        let mut checks = 0;
        assert!(pending.tick_with_budget(&mut app, || {
            checks += 1;
            true
        }));
        assert_eq!(checks, INITIAL_CHUNKS_PER_TICK - 1);
        assert_eq!(app.picker_candidate_count(), 256);
        assert_eq!(
            app.picker_choices_computed(),
            computed,
            "no per-chunk full ranking/draw"
        );
        app.settle_hidden_selection();
        // Work returns to the normal caller/input path while inventory remains.
        app.push_input('S');
        app.move_hidden_selection(5);
        let mut checks = 0;
        assert!(pending.tick_with_budget(&mut app, || {
            checks += 1;
            false
        }));
        assert_eq!(
            checks, 1,
            "expired wall budget is checked at the first chunk boundary"
        );
        assert_eq!(
            app.picker_candidate_count(),
            320,
            "one chunk always makes progress"
        );
        app.settle_hidden_selection();
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            "opencode:host:s0005"
        );
        while pending.initial.is_some() {
            let before = app.picker_candidate_count();
            assert!(pending.tick_with_budget(&mut app, || true));
            assert!(app.picker_candidate_count() - before <= 256);
            app.settle_hidden_selection();
            assert_eq!(
                app.hidden_choice_at(app.hidden_selection).unwrap().id,
                "opencode:host:s0005"
            );
        }
        assert_eq!(app.picker_candidate_count(), 1025);
        assert!(!app.restorable_loading);
        assert_eq!(
            pending.input_poll_delay(false, false),
            Duration::from_millis(50)
        );
        pending.receive(&app, RestorableUpdate::Catalog(vec![queued_session(1026)]));
        assert_eq!(
            pending.input_poll_delay(false, false),
            Duration::from_millis(4)
        );
    }

    #[test]
    fn initial_inventory_is_bounded_per_tick_and_accepts_navigation_during_load() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let mut pending = PendingRestorables::default();
        pending.receive(
            &app,
            RestorableUpdate::Initial(
                app.picker_load_generation(),
                (0..193).map(queued_session).collect(),
                vec!["one provider failed".into()],
            ),
        );
        for tick in 0..4 {
            assert!(pending.tick_with_budget(&mut app, || false));
            app.settle_hidden_selection();
            assert_eq!(app.picker_candidate_count(), ((tick + 1) * 64).min(193));
            if tick == 0 {
                assert!(app.restorable_loading);
                assert!(app.notice.is_none());
                app.push_input('S');
                app.move_hidden_selection(5);
            }
            assert_eq!(app.overlay, Overlay::HiddenPicker);
            if tick > 0 {
                assert_eq!(
                    app.hidden_choice_at(app.hidden_selection).unwrap().id,
                    "opencode:host:s0005"
                );
            }
            assert_eq!(app.restorable_loading, tick < 3);
        }
        assert_eq!(
            app.notice.as_deref(),
            Some("could not list every saved session: one provider failed")
        );
        assert!(pending.initial.is_none());
        assert!(!pending.tick_with_budget(&mut app, || false));
        let ids: Vec<_> = app.hidden_choices().iter().map(|r| r.id.clone()).collect();
        assert_eq!(
            ids,
            (0..193).map(|n| queued_session(n).id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_late_initial_id_is_not_reported_as_a_complete_empty_search() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        app.hidden_filter = "Session 0192".into();
        let mut pending = PendingRestorables::default();
        pending.receive(
            &app,
            RestorableUpdate::Initial(
                app.picker_load_generation(),
                (0..193).map(queued_session).collect(),
                Vec::new(),
            ),
        );
        for _ in 0..3 {
            pending.tick_with_budget(&mut app, || false);
            app.settle_hidden_selection();
            assert_eq!(app.hidden_choice_count(), 0);
            assert!(
                app.picker_search_pending(),
                "inventory EOF, not SQL completion, determines readiness"
            );
            assert!(app.restorable_loading);
            assert_eq!(app.overlay, Overlay::HiddenPicker);
        }
        pending.tick_with_budget(&mut app, || false);
        app.settle_hidden_selection();
        assert!(!app.picker_search_pending());
        assert!(!app.restorable_loading);
        assert_eq!(app.hidden_choice_count(), 1);
        assert_eq!(app.hidden_choice_at(0).unwrap().id, "opencode:host:s0192");
    }

    #[test]
    fn initial_results_are_generation_scoped_and_empty_state_is_final_only() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        let mut pending = PendingRestorables::default();
        app.open_restore_picker(Vec::new());
        let old_generation = app.picker_load_generation();
        pending.receive(
            &app,
            RestorableUpdate::Initial(
                old_generation,
                (0..130).map(queued_session).collect(),
                Vec::new(),
            ),
        );
        pending.tick_with_budget(&mut app, || false);
        assert!(app.restorable_loading);
        app.close_hidden_picker();
        pending.tick_with_budget(&mut app, || false);
        app.open_restore_picker(Vec::new());
        pending.receive(
            &app,
            RestorableUpdate::Initial(
                old_generation,
                vec![queued_session(999)],
                vec!["stale error".into()],
            ),
        );
        assert!(!pending.tick_with_budget(&mut app, || false));
        assert!(app.restorable_loading);
        assert_eq!(app.picker_candidate_count(), 0);
        assert_eq!(app.overlay, Overlay::HiddenPicker);
        let current = app.picker_load_generation();
        pending.receive(
            &app,
            RestorableUpdate::Initial(current, (0..130).map(queued_session).collect(), Vec::new()),
        );
        for _ in 0..3 {
            pending.tick_with_budget(&mut app, || false);
        }
        assert_eq!(
            app.picker_candidate_count(),
            130,
            "reopening reloads the whole inventory, not just a dropped suffix"
        );
        assert!(!app.restorable_loading);
        assert!(app.notice.is_none());
        app.close_hidden_picker();
        app.open_restore_picker(Vec::new());
        pending.receive(
            &app,
            RestorableUpdate::Initial(app.picker_load_generation(), Vec::new(), Vec::new()),
        );
        assert_eq!(app.overlay, Overlay::HiddenPicker);
        assert!(pending.tick_with_budget(&mut app, || false));
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("no hidden or older sessions to restore")
        );
        app.open_restore_picker(Vec::new());
        pending.receive(
            &app,
            RestorableUpdate::Initial(
                app.picker_load_generation(),
                Vec::new(),
                vec!["provider failure".into()],
            ),
        );
        pending.tick_with_budget(&mut app, || false);
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("could not list every saved session: provider failure")
        );
    }

    #[test]
    fn initial_supersedes_older_catalog_metadata_but_not_later_notifications() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let mut pending = PendingRestorables::default();
        let mut old = queued_session(0);
        old.name = "Old catalog".into();
        pending.receive(&app, RestorableUpdate::Catalog(vec![old]));
        pending.receive(
            &app,
            RestorableUpdate::Initial(
                app.picker_load_generation(),
                vec![queued_session(0)],
                Vec::new(),
            ),
        );
        pending.tick_with_budget(&mut app, || false);
        pending.tick_with_budget(&mut app, || false);
        assert_eq!(
            app.hidden_choice_at(0).unwrap().name.as_deref(),
            Some("Session 0000")
        );
        let mut new = queued_session(0);
        new.name = "Later catalog".into();
        pending.receive(&app, RestorableUpdate::Catalog(vec![new]));
        pending.tick_with_budget(&mut app, || false);
        assert_eq!(
            app.hidden_choice_at(0).unwrap().name.as_deref(),
            Some("Later catalog")
        );
    }

    #[test]
    fn catalog_updates_follow_initial_and_share_its_tick_budget() {
        use super::*;
        let mut app = App::new(SessionSnapshot::default());
        app.open_restore_picker(Vec::new());
        let mut pending = PendingRestorables::default();
        pending.receive(
            &app,
            RestorableUpdate::Initial(
                app.picker_load_generation(),
                (0..65).map(queued_session).collect(),
                Vec::new(),
            ),
        );
        let mut renamed = queued_session(0);
        renamed.name = "Renamed after initial".into();
        pending.receive(&app, RestorableUpdate::Catalog(vec![renamed]));
        pending.tick_with_budget(&mut app, || false);
        assert_eq!(app.picker_candidate_count(), 64);
        assert_eq!(
            app.hidden_choice_at(0).unwrap().name.as_deref(),
            Some("Session 0000")
        );
        pending.tick_with_budget(&mut app, || false);
        assert_eq!(app.picker_candidate_count(), 65);
        assert_eq!(
            app.hidden_choice_at(0).unwrap().name.as_deref(),
            Some("Session 0000")
        );
        pending.tick_with_budget(&mut app, || false);
        assert_eq!(
            app.hidden_choice_at(0).unwrap().name.as_deref(),
            Some("Renamed after initial")
        );
    }

    #[test]
    fn catalog_readiness_adds_new_sessions_to_the_open_picker_in_bounded_batches() {
        use super::*;
        use crate::file_history::FileProvider;
        for provider in [FileProvider::Claude, FileProvider::Codex] {
            let (_dir, index) = crate::history_index::tests::file_fixture(provider);
            let mut app = App::new(SessionSnapshot::default());
            app.open_restore_picker(vec![crate::hidden::HiddenSessionRecord {
                id: "keep-selected".into(),
                provider: Some(Provider::Claude),
                name: Some("Keep selected".into()),
                hidden_at_ms: 0,
            }]);
            app.add_restorable_sessions(Vec::new(), &[]);
            app.set_history_index(Some(index.clone()));
            let _ = app.hidden_choices();
            let mut catalogs = CatalogCache::default();
            assert!(catalogs.update(&index).unwrap().is_empty());
            index
                .refresh(Arc::new(std::sync::atomic::AtomicBool::new(false)))
                .unwrap();
            let db = rusqlite::Connection::open(index.path()).unwrap();
            for n in 0..130 {
                db.execute(
                    "INSERT INTO file_catalog VALUES(?1,?1,?2,'/work',99)",
                    rusqlite::params![format!("new{n}"), format!("New session {n}")],
                )
                .unwrap();
            }
            app.set_history_index(Some(index.clone()));
            let merges = app.picker_row_merges();
            let computed = app.picker_choices_computed();
            let worker_index = index.clone();
            let (mut catalogs, changed) = thread::spawn(move || {
                let changed = catalogs.update(&worker_index).unwrap();
                (catalogs, changed)
            })
            .join()
            .unwrap();
            let mut pending: VecDeque<_> = changed.into();
            assert_eq!(pending.len(), 130);
            let mut total = 0;
            while !pending.is_empty() {
                let batch = pending.len().min(64);
                total += app.merge_catalog_batch(pending.drain(..batch));
                assert_eq!(
                    app.picker_choices_computed(),
                    computed,
                    "UI merge must not rebuild/order the inventory"
                );
            }
            assert_eq!(total, 130);
            assert_eq!(app.picker_row_merges(), merges);
            app.settle_hidden_selection();
            assert_eq!(
                app.hidden_choices()[app.hidden_selection].id,
                "keep-selected"
            );
            assert!(app
                .hidden_choices()
                .iter()
                .any(|r| r.id.ends_with(":new129")));
            assert_eq!(app.overlay, Overlay::HiddenPicker);
            db.execute(
                "UPDATE file_catalog SET name='Renamed',cwd='/new' WHERE id='new129'",
                [],
            )
            .unwrap();
            let changed = catalogs.update(&index).unwrap();
            assert_eq!(changed.len(), 1);
            assert_eq!(app.merge_catalog_batch(changed.into_iter()), 1);
            app.settle_hidden_selection();
            assert_eq!(
                app.hidden_choices()[app.hidden_selection].id,
                "keep-selected"
            );
            let renamed = app
                .hidden_choices()
                .into_iter()
                .find(|r| r.id.ends_with(":new129"))
                .unwrap();
            assert_eq!(renamed.name.as_deref(), Some("Renamed"));
            assert_eq!(
                app.picker_cwd(&renamed.id),
                Some(std::path::Path::new("/new"))
            );
            db.execute_batch("DROP TABLE file_catalog").unwrap();
            assert!(catalogs.update(&index).unwrap().is_empty());
        }
    }

    #[test]
    fn scripted_demo_call_connects_then_reveals_lines_by_time() {
        use crate::adapters::FixtureVoiceLine;
        use crate::voice::{Phase, Who};
        use std::time::{Duration, Instant};
        let script = vec![
            FixtureVoiceLine {
                at_ms: 0,
                who: "you".into(),
                text: "hello".into(),
            },
            FixtureVoiceLine {
                at_ms: 5000,
                who: "agent".into(),
                text: "hi".into(),
            },
        ];
        assert_eq!(super::demo_call_status(&script, None).phase, Phase::Idle);
        let now = Instant::now();
        assert_eq!(
            super::demo_call_status(&script, Some(now)).phase,
            Phase::Connecting
        );
        let live = super::demo_call_status(&script, Some(now - Duration::from_millis(2000)));
        assert_eq!(live.phase, Phase::Live);
        assert_eq!(live.lines.len(), 1);
        assert_eq!(live.lines[0].who, Who::You);
        let later = super::demo_call_status(&script, Some(now - Duration::from_millis(7000)));
        assert_eq!(later.lines.len(), 2);
        assert_eq!(later.lines[1].who, Who::Agent);
        assert_eq!(later.seconds, 6);
    }

    #[test]
    fn parked_voice_has_no_opencode_badge_but_live_voice_keeps_speed_controls() {
        let mut status = crate::voice::PanelStatus::idle();
        status.paused_for = Some(60);
        assert!(super::voice_session_badge(&status).is_none());
        status.phase = crate::voice::Phase::Live;
        status.seconds = 65;
        status.speed = Some(1.2);
        assert_eq!(
            super::voice_session_badge(&status).as_deref(),
            Some("● voice 1:05  −  1.2x  +")
        );
    }

    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::Mutex;

    use crossterm::event::KeyEventKind;

    use crate::app::{ComposerMode, SelectionKey};
    use crate::domain::{
        AgentSession, Capability, LaunchTarget, Provider, Runtime, SessionKind, SessionSnapshot,
        SessionState,
    };

    use super::*;

    #[test]
    fn an_unready_open_times_out_without_dispatching_a_blocking_switch() {
        let since = Instant::now();
        let pending = PendingOpen {
            session_id: "slow-server".into(),
            since,
            deadline: since + DEFERRED_OPEN_TIMEOUT,
        };
        assert_eq!(
            pending.readiness(Some(false), since),
            OpenReadiness::Waiting
        );
        assert_eq!(
            pending.readiness(Some(false), pending.deadline),
            OpenReadiness::TimedOut
        );
        // The recording had an 8-second HTTP timeout. Even after that long,
        // an unready preview must never become permission to switch in front.
        assert_eq!(
            pending.readiness(Some(false), since + Duration::from_secs(13)),
            OpenReadiness::TimedOut
        );
        assert_eq!(
            pending.readiness(Some(true), pending.deadline),
            OpenReadiness::Ready
        );
        // Providers without a preview still use the ordinary open path.
        assert_eq!(pending.readiness(None, since), OpenReadiness::Ready);
    }

    #[test]
    fn a_pause_that_fails_to_save_is_taken_back_off_the_screen() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("agentview/pinned-sessions.json");
        let registry = crate::paused::PausedSessions::load(path.clone()).unwrap();
        let mut app = app();
        app.selection = Some(SelectionKey::Session("worker".into()));
        let AppAction::SetPaused { session_id, paused } = app.toggle_pause() else {
            panic!("expected a pause action");
        };
        assert_eq!(app.groups()[0].label, "Paused");

        // A directory where the registry file belongs makes the save fail.
        std::fs::create_dir(&path).unwrap();
        save_pause(&mut app, &registry, &session_id, paused);

        assert!(app.groups().iter().all(|group| group.label != "Paused"));
        assert_eq!(app.selection, Some(SelectionKey::Session("worker".into())));
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("failed to save pause"));
    }

    #[test]
    fn a_turn_ending_or_starting_off_the_list_asks_for_a_refresh() {
        let snapshot = app().snapshot;
        let running = |ids: &[&str]| {
            BTreeMap::from([(
                Provider::Claude,
                ids.iter().map(|id| id.to_string()).collect::<BTreeSet<_>>(),
            )])
        };
        // A listed session starting is shown by the poll itself.
        assert!(!running_changes_need_refresh(
            &running(&[]),
            &running(&["worker"]),
            &snapshot
        ));
        assert!(!running_changes_need_refresh(
            &running(&["worker"]),
            &running(&["worker"]),
            &snapshot
        ));
        assert!(running_changes_need_refresh(
            &running(&["worker"]),
            &running(&[]),
            &snapshot
        ));
        assert!(running_changes_need_refresh(
            &running(&["worker"]),
            &RunningSessions::new(),
            &snapshot
        ));
        assert!(running_changes_need_refresh(
            &running(&[]),
            &running(&["new"]),
            &snapshot
        ));
    }

    #[test]
    fn keyboard_enhancement_is_omitted_for_the_legacy_windows_event_api() {
        assert!(!use_keyboard_enhancement(true));
        assert!(use_keyboard_enhancement(false));
    }

    #[test]
    fn terminal_height_keeps_the_show_more_control_in_view() {
        assert_eq!(session_page_size_for_terminal(8, 2, true), 1);
        assert_eq!(session_page_size_for_terminal(18, 2, true), 7);
        assert_eq!(session_page_size_for_terminal(28, 2, true), 17);
        assert_eq!(session_page_size_for_terminal(34, 2, true), 23);
        assert_eq!(
            session_page_size_for_terminal(36, 2, true),
            SESSION_PAGE_SIZE
        );
        assert_eq!(
            session_page_size_for_terminal(u16::MAX, 2, true),
            SESSION_PAGE_SIZE
        );
        assert_eq!(
            session_page_size_for_terminal(28, 2, true),
            session_page_size_for_terminal(28, 3, true) + 1
        );
    }

    fn app() -> App {
        App::new(SessionSnapshot {
            sessions: vec![AgentSession {
                id: "worker".into(),
                provider_session_id: "worker".into(),
                provider: Provider::Claude,
                runtime: Runtime::Host,
                kind: SessionKind::Background,
                name: "worker".into(),
                cwd: PathBuf::from("/work"),
                state: SessionState::Working,
                summary: "working".into(),
                wake: None,
                raw_state: None,
                pid: None,
                started_at: None,
                updated_at: None,
                pull_requests: None,
                capabilities: BTreeSet::from([Capability::Inspect]),
            }],
            warnings: vec![],
        })
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    fn control_key(character: char) -> KeyEvent {
        KeyEvent {
            code: KeyCode::Char(character),
            modifiers: KeyModifiers::CONTROL,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    fn modified_key(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent {
            code,
            modifiers,
            kind: KeyEventKind::Press,
            state: crossterm::event::KeyEventState::NONE,
        }
    }

    #[test]
    fn section_titles_fold_and_folder_headers_drag_between_sections() {
        use ratatui::{backend::TestBackend, Terminal};

        let directory = tempfile::tempdir().unwrap();
        let template = app().snapshot.sessions[0].clone();
        let mut app = App::new(SessionSnapshot {
            sessions: ["alpha", "beta", "gamma"]
                .iter()
                .map(|name| AgentSession {
                    id: (*name).into(),
                    provider_session_id: (*name).into(),
                    name: (*name).into(),
                    cwd: directory.path().join(name),
                    ..template.clone()
                })
                .collect(),
            warnings: vec![],
        });
        app.set_view_mode(crate::app::ViewMode::Directory);
        let config = directory.path().join("sections.json");
        std::fs::write(
            &config,
            serde_json::to_vec(&serde_json::json!({"sections": [
                {"name": "Projects", "directories": [directory.path().join("alpha")]},
                {"name": "Software", "directories": [directory.path().join("beta")]},
            ]}))
            .unwrap(),
        )
        .unwrap();
        app.use_sections_file(config.clone());

        let mut terminal = Terminal::new(TestBackend::new(120, 30)).unwrap();
        let mut screen = |app: &App| -> Vec<String> {
            terminal.draw(|frame| ui::render(frame, app)).unwrap();
            let buffer = terminal.backend().buffer();
            (0..buffer.area.height)
                .map(|y| {
                    (0..buffer.area.width)
                        .map(|x| buffer.get(x, y).symbol().to_owned())
                        .collect::<String>()
                })
                .collect()
        };
        let row_of = |lines: &[String], needle: &str| {
            lines
                .iter()
                .position(|line| line.contains(needle))
                .unwrap_or_else(|| panic!("no {needle:?} in {lines:#?}")) as u16
        };
        let mouse = |kind, row| crossterm::event::MouseEvent {
            kind,
            column: 4,
            row,
            modifiers: KeyModifiers::NONE,
        };
        let left = MouseButton::Left;

        let lines = screen(&app);
        let projects = row_of(&lines, " Projects ");
        let alpha_path = format!("{}alpha", std::path::MAIN_SEPARATOR);
        let beta_path = format!("{}beta", std::path::MAIN_SEPARATOR);
        let gamma_path = format!("{}gamma", std::path::MAIN_SEPARATOR);
        assert!(
            lines[usize::from(projects) + 1].contains(&alpha_path),
            "no blank line under a title"
        );
        let software = row_of(&lines, " Software ");
        let mentions = |lines: &[String]| lines.iter().filter(|line| line.contains("beta")).count();
        assert_eq!(
            mentions(&lines),
            2,
            "folder header and its session: {lines:#?}"
        );
        assert_eq!(
            dashboard_mouse(&mut app, mouse(MouseEventKind::Down(left), software), false),
            MouseEffect::Redraw
        );
        let lines = screen(&app);
        assert!(
            lines[usize::from(software)].contains(" ▸ Software 1 "),
            "{lines:#?}"
        );
        assert_eq!(mentions(&lines), 0, "{lines:#?}");
        assert!(
            !app.selectable_keys().contains(&SelectionKey::Group(format!(
                "cwd:{}",
                directory.path().join("beta").display()
            )))
        );
        dashboard_mouse(&mut app, mouse(MouseEventKind::Down(left), software), false);
        let lines = screen(&app);
        assert!(
            lines.iter().any(|line| line.contains(&beta_path)),
            "{lines:#?}"
        );

        // A press and release on a folder header still folds the folder.
        let beta = row_of(&lines, &beta_path);
        assert_eq!(
            dashboard_mouse(&mut app, mouse(MouseEventKind::Down(left), beta), false),
            MouseEffect::Redraw
        );
        assert_eq!(
            dashboard_mouse(&mut app, mouse(MouseEventKind::Up(left), beta), false),
            MouseEffect::Activate
        );
        assert!(app.drag.is_none());

        // Dragging the unlisted folder onto a title moves it to the end of that section.
        let lines = screen(&app);
        let gamma = row_of(&lines, &gamma_path);
        let projects = row_of(&lines, " Projects ");
        dashboard_mouse(&mut app, mouse(MouseEventKind::Down(left), gamma), false);
        assert_eq!(
            dashboard_mouse(&mut app, mouse(MouseEventKind::Drag(left), projects), false),
            MouseEffect::Redraw
        );
        screen(&app);
        assert_eq!(
            dashboard_mouse(&mut app, mouse(MouseEventKind::Up(left), projects), false),
            MouseEffect::Redraw
        );
        let saved = crate::sections::Sections::parse(&std::fs::read(&config).unwrap()).unwrap();
        assert_eq!(
            saved.sections[0].directories,
            vec![
                directory.path().join("alpha"),
                directory.path().join("gamma")
            ]
        );
        let lines = screen(&app);
        assert!(
            !lines.iter().any(|line| line.contains(" Other ")),
            "{lines:#?}"
        );
        assert!(app.notice.as_deref().unwrap().contains("Projects"));

        // Dropping on another folder puts the dragged one just before it.
        let lines = screen(&app);
        let (alpha, beta) = (row_of(&lines, &alpha_path), row_of(&lines, &beta_path));
        dashboard_mouse(&mut app, mouse(MouseEventKind::Down(left), beta), false);
        dashboard_mouse(&mut app, mouse(MouseEventKind::Drag(left), alpha), false);
        dashboard_mouse(&mut app, mouse(MouseEventKind::Up(left), alpha), false);
        let saved = crate::sections::Sections::parse(&std::fs::read(&config).unwrap()).unwrap();
        assert_eq!(
            saved.sections[0].directories,
            vec![
                directory.path().join("beta"),
                directory.path().join("alpha"),
                directory.path().join("gamma")
            ]
        );
        assert!(saved.sections[1].directories.is_empty());
    }

    #[test]
    fn pointer_motion_preserves_keyboard_selection_unless_hover_is_enabled() {
        let mut app = app();
        let original = app.selection.clone();
        let group = SelectionKey::Group("test-directory".into());
        app.set_list_view(0, vec![(4, group.clone())], vec![]);
        let mouse = crossterm::event::MouseEvent {
            kind: MouseEventKind::Moved,
            column: 2,
            row: 4,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(dashboard_mouse(&mut app, mouse, false), MouseEffect::None);
        assert_eq!(app.selection, original);
        assert_eq!(dashboard_mouse(&mut app, mouse, true), MouseEffect::Redraw);
        assert_eq!(app.selection, Some(group));
    }

    #[test]
    fn click_opens_the_clicked_row_without_hover_focus() {
        let mut app = app();
        let group = SelectionKey::Group("test-directory".into());
        app.set_list_view(0, vec![(4, group.clone())], vec![]);
        let click = crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 2,
            row: 4,
            modifiers: KeyModifiers::NONE,
        };
        assert_eq!(
            dashboard_mouse(&mut app, click, false),
            MouseEffect::Activate
        );
        assert_eq!(app.selection, Some(group));
        let outside = crossterm::event::MouseEvent { row: 20, ..click };
        assert_eq!(dashboard_mouse(&mut app, outside, false), MouseEffect::None);
    }

    #[test]
    fn printable_j_starts_a_task_instead_of_moving_the_list() {
        let mut app = app();
        assert_eq!(app.selection, Some(SelectionKey::Session("worker".into())));

        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('j'))),
            AppAction::None
        );
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "j");
    }

    #[test]
    fn new_session_click_places_the_cursor_and_clears_the_selection() {
        use ratatui::{backend::TestBackend, layout::Rect, Terminal};

        let mut app = app();
        app.start_new_session(None);
        app.input = "first line\n\n界\tlast".into();
        app.extend_input_selection(CursorMovement::LineStart);
        assert!(app.input_selection().is_some());

        let area = Rect::new(0, 0, 40, 24);
        let mut terminal = Terminal::new(TestBackend::new(area.width, area.height)).unwrap();
        terminal.draw(|frame| ui::render(frame, &app)).unwrap();
        let (_, last_row) = terminal.get_cursor().unwrap();
        let click = crossterm::event::MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 6, // two cells for 界, four for the tab
            row: last_row,
            modifiers: KeyModifiers::NONE,
        };
        assert!(!new_session_mouse(
            &mut app,
            area,
            crossterm::event::MouseEvent {
                row: last_row + 1, // bottom border
                ..click
            }
        ));
        assert!(app.input_selection().is_some());
        assert!(new_session_mouse(&mut app, area, click));
        assert!(app.input_selection().is_none());
        handle_key(
            &mut app,
            KeyEvent::new(KeyCode::Char('!'), KeyModifiers::NONE),
        );
        assert_eq!(app.input, "first line\n\n界\t!last");
        assert!(new_session_mouse(
            &mut app,
            area,
            crossterm::event::MouseEvent {
                column: 30,
                row: last_row - 1, // blank line
                ..click
            }
        ));
        assert_eq!(app.input_cursor(), "first line\n".len());
        assert!(new_session_mouse(
            &mut app,
            area,
            crossterm::event::MouseEvent {
                column: 6, // after the prompt and four letters on the first row
                row: last_row - 2,
                ..click
            }
        ));
        assert_eq!(app.input_cursor(), "firs".len());
    }

    #[test]
    fn new_session_arrows_follow_wrapped_rows_and_keep_the_visual_column() {
        let mut app = app();
        app.start_new_session(None);
        app.input = "a".repeat(29) + "012345678901\nx\nabcdefghijk";
        app.click_input_cursor(52); // column eight on the last line

        let navigate = |app: &mut App, code, mods| {
            assert_eq!(
                handle_key_with_reveal(
                    app,
                    modified_key(code, mods),
                    &mut None,
                    Some(ratatui::layout::Rect::new(0, 0, 32, 24))
                ),
                AppAction::None
            );
        };
        let none = KeyModifiers::NONE;
        navigate(&mut app, KeyCode::Up, none);
        assert_eq!(app.input_cursor(), 43); // end of x, shorter than column eight
        navigate(&mut app, KeyCode::Up, none);
        assert_eq!(app.input_cursor(), 37); // back to column eight on the continuation
        navigate(&mut app, KeyCode::Up, KeyModifiers::SHIFT);
        assert_eq!(app.input_cursor(), 6); // two terminal cells are the prompt prefix
        assert_eq!(app.input_selection(), Some(6..37));
        navigate(&mut app, KeyCode::Down, KeyModifiers::SHIFT);
        assert_eq!(app.input_cursor(), 37);
        assert_eq!(app.input_selection(), None);
    }

    #[test]
    fn composer_undo_redo_treat_paste_as_one_edit_and_restore_the_selection() {
        let mut app = app();
        app.start_new_session(None);
        app.paste_input("before after");
        app.extend_input_selection(CursorMovement::WordLeft);
        let selection = app.input_selection();
        let pasted = "replacement\nwith three\nlines";
        app.paste_input(pasted);
        assert!(app.input.contains("[Pasted ~3 lines]"));
        handle_key(
            &mut app,
            modified_key(KeyCode::Char('z'), KeyModifiers::SUPER),
        );
        assert_eq!(app.input, "before after");
        assert_eq!(app.input_selection(), selection);
        handle_key(
            &mut app,
            modified_key(
                KeyCode::Char('Z'),
                KeyModifiers::SUPER | KeyModifiers::SHIFT,
            ),
        );
        let AppAction::Launch { prompt, .. } = handle_key(&mut app, key(KeyCode::Enter)) else {
            panic!("draft should launch");
        };
        assert_eq!(prompt, format!("before {pasted}"));
        app.start_new_session(None);
        handle_key(&mut app, control_key('z'));
        assert!(app.input.is_empty());
    }

    #[test]
    fn undo_escape_restores_draft_cursor_history_and_launch_target() {
        let mut app = app();
        app.start_new_session(None);
        app.launch_directory_override =
            Some(crate::app::LaunchDirectory::Local("/original".into()));
        app.paste_input("draft");
        app.attach_image("proof.png".into());
        app.click_input_cursor(2);
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(app.input, "");
        assert_eq!(handle_key(&mut app, control_key('z')), AppAction::UndoHide);
        assert!(
            !app.restore_dismissed_draft(Some(Instant::now())),
            "a newer hide wins"
        );
        app.launch_directory_override = Some(crate::app::LaunchDirectory::Local("/other".into()));
        assert!(app.restore_dismissed_draft(None));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "draft[Image #1] ");
        assert_eq!(app.input_cursor(), 2);
        assert_eq!(
            app.launch_directory(),
            Some(crate::app::LaunchDirectory::Local("/original".into()))
        );
        handle_key(&mut app, control_key('y')); // redo the Esc
        assert_eq!(app.overlay, Overlay::None);
        assert!(app.restore_dismissed_draft(None));
        handle_key(&mut app, control_key('z')); // undo the attachment
        assert_eq!(app.input, "draft");
        handle_key(&mut app, control_key('y'));
        let AppAction::Launch { prompt, .. } = handle_key(&mut app, key(KeyCode::Enter)) else {
            panic!("draft should launch");
        };
        assert_eq!(prompt, "draftproof.png");
    }

    #[test]
    fn typing_and_legacy_paste_undo_in_separate_groups() {
        let mut app = app();
        app.start_new_session(Some('a'));
        app.push_input('b');
        app.paste_input_burst("1");
        app.paste_input_burst("2");
        handle_key(&mut app, control_key('z'));
        assert_eq!(app.input, "ab");
        handle_key(&mut app, control_key('z'));
        assert!(app.input.is_empty());
        handle_key(&mut app, control_key('y'));
        app.push_input('c');
        handle_key(&mut app, control_key('y'));
        assert_eq!(app.input, "abc");
    }

    #[test]
    fn question_mark_is_text_inside_the_composer() {
        let mut app = app();
        app.start_new_session(Some('w'));

        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('?'))),
            AppAction::None
        );
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "w?");
    }

    #[test]
    fn question_mark_toggles_help_from_the_list() {
        let mut app = app();

        handle_key(&mut app, key(KeyCode::Char('?')));
        assert_eq!(app.overlay, Overlay::Help);
        handle_key(&mut app, key(KeyCode::Char('?')));
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn control_a_opens_archive_confirmation_only_with_authority() {
        let mut app = app();
        app.snapshot.sessions[0].state = SessionState::Completed;
        app.snapshot.sessions[0]
            .capabilities
            .insert(Capability::Archive);

        assert_eq!(handle_key(&mut app, control_key('a')), AppAction::None);
        assert_eq!(
            app.overlay,
            Overlay::Confirm(crate::app::ConfirmTarget::Archive {
                id: "worker".into()
            })
        );
    }

    #[test]
    fn denial_key_is_active_only_for_an_exact_pending_request() {
        let mut app = app();
        app.snapshot.sessions[0].state = SessionState::NeedsInput;
        app.snapshot.sessions[0]
            .capabilities
            .insert(Capability::Decline);
        app.toggle_peek();

        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('n'))),
            AppAction::ResolveApproval {
                session_id: "worker".into(),
                accept: false,
            }
        );
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('y'))),
            AppAction::None
        );
    }

    #[test]
    fn key_release_events_are_ignored() {
        let mut app = app();
        let mut released = key(KeyCode::Esc);
        released.kind = KeyEventKind::Release;

        assert_eq!(handle_key(&mut app, released), AppAction::None);
        assert!(!app.should_quit);
    }

    #[test]
    fn navigation_keys_wrap_only_from_the_list() {
        let mut app = app();
        let initial = app.selection.clone();
        handle_key(&mut app, key(KeyCode::Up));
        assert_ne!(app.selection, initial);
        let mut repeated_down = key(KeyCode::Down);
        repeated_down.kind = KeyEventKind::Repeat;
        handle_key(&mut app, repeated_down);
        assert_eq!(app.selection, initial);

        app.start_new_session(None);
        let selected = app.selection.clone();
        handle_key(&mut app, key(KeyCode::Up));
        handle_key(&mut app, key(KeyCode::Down));
        assert_eq!(app.selection, selected);
    }

    #[test]
    fn control_s_toggles_views_only_from_the_list() {
        let mut app = app();
        handle_key(&mut app, control_key('s'));
        assert_eq!(app.view_mode, crate::app::ViewMode::Directory);
        app.start_new_session(None);
        handle_key(&mut app, control_key('s'));
        assert_eq!(app.view_mode, crate::app::ViewMode::Directory);
    }

    #[test]
    fn control_p_pauses_the_selected_session_and_super_g_does_the_same() {
        let mut app = app();
        assert_eq!(
            handle_key(&mut app, control_key('p')),
            AppAction::SetPaused {
                session_id: "worker".into(),
                paused: true,
            }
        );
        assert_eq!(app.groups()[0].label, "Paused");
        app.selection = Some(SelectionKey::Session("worker".into()));
        assert_eq!(
            handle_key(
                &mut app,
                modified_key(KeyCode::Char('g'), KeyModifiers::SUPER)
            ),
            AppAction::SetPaused {
                session_id: "worker".into(),
                paused: false,
            }
        );
        assert_eq!(
            handle_key(&mut app, control_key('t')),
            AppAction::SetPaused {
                session_id: "worker".into(),
                paused: true,
            }
        );
        app.start_new_session(None);
        assert_eq!(handle_key(&mut app, control_key('p')), AppAction::None);
    }

    #[test]
    fn control_g_opens_the_hidden_picker_from_the_list_and_toggles_it_closed() {
        let mut app = app();
        assert_eq!(
            handle_key(&mut app, control_key('g')),
            AppAction::BrowseHidden
        );
        assert_eq!(
            handle_key(
                &mut app,
                modified_key(KeyCode::Char('p'), KeyModifiers::SUPER)
            ),
            AppAction::BrowseHidden,
            "cmd+p opens the picker like ctrl+g"
        );
        app.open_hidden_picker(vec![crate::hidden::HiddenSessionRecord {
            id: "cursor:host:abc".into(),
            provider: Some(Provider::Cursor),
            name: Some("Agent Comparison".into()),
            hidden_at_ms: 1,
        }]);
        assert_eq!(app.overlay, Overlay::HiddenPicker);
        handle_key(&mut app, key(KeyCode::Char('q')));
        assert_eq!(
            app.hidden_filter, "q",
            "typing searches instead of quitting"
        );
        handle_key(&mut app, key(KeyCode::Backspace));
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Enter)),
            AppAction::Unhide {
                session_id: "cursor:host:abc".into()
            }
        );
        app.open_hidden_picker(vec![crate::hidden::HiddenSessionRecord {
            id: "x".into(),
            provider: None,
            name: None,
            hidden_at_ms: 1,
        }]);
        assert_eq!(handle_key(&mut app, control_key('g')), AppAction::None);
        assert_eq!(app.overlay, Overlay::None);
        app.start_new_session(None);
        assert_eq!(
            handle_key(&mut app, control_key('g')),
            AppAction::BrowseHidden
        );
    }

    #[test]
    fn control_o_opens_the_folder_picker_and_typing_searches_it() {
        let mut app = app();
        handle_key(&mut app, control_key('o'));
        assert_eq!(app.overlay, Overlay::DirectoryPicker);
        handle_key(&mut app, key(KeyCode::Char('q')));
        assert_eq!(app.directory_filter, "q");
        assert!(app.input.is_empty());
        handle_key(&mut app, control_key('o'));
        assert_eq!(app.overlay, Overlay::None);

        app.start_new_session(None);
        handle_key(&mut app, key(KeyCode::Char('x')));
        handle_key(&mut app, control_key('o'));
        assert_eq!(app.overlay, Overlay::DirectoryPicker);
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "x");
    }

    #[test]
    fn picker_search_fields_edit_like_the_composer() {
        let word_select = KeyModifiers::ALT | KeyModifiers::SHIFT;
        let mut app = app();
        handle_key(&mut app, control_key('o'));
        assert_eq!(app.overlay, Overlay::DirectoryPicker);
        for character in "foo bar".chars() {
            handle_key(&mut app, key(KeyCode::Char(character)));
        }
        handle_key(&mut app, modified_key(KeyCode::Left, KeyModifiers::ALT));
        handle_key(&mut app, key(KeyCode::Char('X')));
        assert_eq!(app.directory_filter, "foo Xbar");
        handle_key(&mut app, key(KeyCode::Left));
        handle_key(&mut app, key(KeyCode::Delete));
        assert_eq!(app.directory_filter, "foo bar");
        handle_key(&mut app, control_key('e'));
        handle_key(&mut app, modified_key(KeyCode::Left, word_select));
        assert_eq!(app.input_selection(), Some(4..7));
        handle_key(&mut app, key(KeyCode::Char('z')));
        assert_eq!(app.directory_filter, "foo z");
        handle_key(&mut app, control_key('a'));
        handle_key(&mut app, key(KeyCode::Char('>')));
        assert_eq!(app.directory_filter, ">foo z");
        handle_key(&mut app, key(KeyCode::Right));
        handle_key(
            &mut app,
            modified_key(KeyCode::Backspace, KeyModifiers::ALT),
        );
        assert_eq!(app.directory_filter, "oo z");
        assert!(app.input.is_empty());

        handle_key(&mut app, key(KeyCode::Esc));
        app.open_hidden_picker(vec![crate::hidden::HiddenSessionRecord {
            id: "cursor:host:abc".into(),
            provider: Some(Provider::Cursor),
            name: Some("Agent Comparison".into()),
            hidden_at_ms: 1,
        }]);
        handle_key(&mut app, key(KeyCode::Char('a')));
        handle_key(&mut app, key(KeyCode::Char('c')));
        handle_key(&mut app, key(KeyCode::Left));
        handle_key(&mut app, key(KeyCode::Char('b')));
        assert_eq!(app.hidden_filter, "abc");
        handle_key(&mut app, modified_key(KeyCode::Left, KeyModifiers::SUPER));
        handle_key(&mut app, key(KeyCode::Down));
        assert_eq!(
            app.input_cursor(),
            0,
            "Down moves the selection, not the cursor"
        );
    }

    #[test]
    fn super_v_asks_for_the_clipboard_image_instead_of_typing_v() {
        let mut app = app();
        app.start_new_session(None);
        handle_key(&mut app, key(KeyCode::Char('x')));

        assert_eq!(
            handle_key(
                &mut app,
                modified_key(KeyCode::Char('v'), KeyModifiers::SUPER)
            ),
            AppAction::PasteImage
        );
        assert_eq!(app.input, "x");
    }

    #[test]
    fn unclaimed_super_shortcuts_do_not_type_their_letter() {
        let mut app = app();
        app.start_new_session(None);
        handle_key(&mut app, key(KeyCode::Char('h')));
        for letter in ['x', 'c', 'u', 'w'] {
            handle_key(
                &mut app,
                modified_key(KeyCode::Char(letter), KeyModifiers::SUPER),
            );
        }
        assert_eq!(app.input, "h");

        let mut dashboard = self::app();
        handle_key(
            &mut dashboard,
            modified_key(KeyCode::Char('c'), KeyModifiers::SUPER),
        );
        assert_eq!(dashboard.overlay, Overlay::None);
    }

    #[test]
    fn super_a_selects_the_draft_and_typing_replaces_it() {
        let mut app = app();
        app.start_new_session(None);
        for letter in "hello world".chars() {
            handle_key(&mut app, key(KeyCode::Char(letter)));
        }
        handle_key(
            &mut app,
            modified_key(KeyCode::Char('a'), KeyModifiers::SUPER),
        );
        assert_eq!(app.input_selection(), Some(0..11));
        assert_eq!(app.selected_input_text().as_deref(), Some("hello world"));
        handle_key(&mut app, key(KeyCode::Char('z')));
        assert_eq!(app.input, "z");
    }

    #[test]
    fn cut_removes_the_selection_and_undo_restores_it() {
        let mut app = app();
        app.start_new_session(None);
        for letter in "one two".chars() {
            handle_key(&mut app, key(KeyCode::Char(letter)));
        }
        app.select_all_input();
        assert_eq!(app.cut_input_selection().as_deref(), Some("one two"));
        assert_eq!(app.input, "");
        handle_key(
            &mut app,
            modified_key(KeyCode::Char('z'), KeyModifiers::SUPER),
        );
        assert_eq!(app.input, "one two");
    }

    #[test]
    fn super_up_and_down_jump_to_the_draft_ends() {
        let mut app = app();
        app.start_new_session(None);
        app.paste_input("first\nsecond\nthird");
        handle_key(&mut app, modified_key(KeyCode::Up, KeyModifiers::SUPER));
        assert_eq!(app.input_cursor(), 0);
        handle_key(&mut app, modified_key(KeyCode::Down, KeyModifiers::SUPER));
        assert_eq!(app.input_cursor(), app.input.len());
        handle_key(
            &mut app,
            modified_key(KeyCode::Up, KeyModifiers::SUPER | KeyModifiers::SHIFT),
        );
        assert_eq!(app.input_selection(), Some(0..app.input.len()));
    }

    #[test]
    fn option_delete_and_control_d_delete_forward() {
        let mut app = app();
        app.start_new_session(None);
        app.paste_input("alpha beta gamma");
        handle_key(&mut app, modified_key(KeyCode::Home, KeyModifiers::NONE));
        handle_key(&mut app, modified_key(KeyCode::Delete, KeyModifiers::ALT));
        assert_eq!(app.input, " beta gamma");
        handle_key(
            &mut app,
            modified_key(KeyCode::Char('d'), KeyModifiers::CONTROL),
        );
        assert_eq!(app.input, "beta gamma");
    }

    #[test]
    fn super_o_toggles_the_folder_picker_like_control_o() {
        let super_o = || modified_key(KeyCode::Char('o'), KeyModifiers::SUPER);
        let mut app = app();
        handle_key(&mut app, super_o());
        assert_eq!(app.overlay, Overlay::DirectoryPicker);
        handle_key(&mut app, super_o());
        assert_eq!(app.overlay, Overlay::None);

        app.start_new_session(None);
        handle_key(&mut app, key(KeyCode::Char('x')));
        handle_key(&mut app, super_o());
        assert_eq!(app.overlay, Overlay::DirectoryPicker);
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.input, "x");
    }

    fn app_with_rows(ids: &[&str]) -> App {
        let template = app().snapshot.sessions[0].clone();
        App::new(SessionSnapshot {
            sessions: ids
                .iter()
                .map(|id| AgentSession {
                    id: (*id).into(),
                    provider_session_id: (*id).into(),
                    name: (*id).into(),
                    ..template.clone()
                })
                .collect(),
            warnings: vec![],
        })
    }

    fn pending(session_id: &str, deadline: Instant) -> Option<PendingReveal> {
        Some(PendingReveal {
            session_id: session_id.into(),
            deadline,
        })
    }

    #[test]
    fn a_pending_restore_selects_its_row_once_the_list_is_free() {
        let mut app = app_with_rows(&["alpha", "restored"]);
        app.selection = Some(SelectionKey::Session("alpha".into()));
        let later = Instant::now() + Duration::from_secs(30);
        let mut reveal = pending("restored", later);

        // Peek on "alpha": a reply typed there must stay on "alpha".
        app.toggle_peek();
        assert_eq!(app.overlay, Overlay::Peek);
        resolve_pending_reveal(&mut app, &mut reveal, true, Instant::now());
        assert_eq!(app.selection, Some(SelectionKey::Session("alpha".into())));
        assert_eq!(app.overlay, Overlay::Peek);
        assert!(
            reveal.is_some(),
            "the restore waits for the overlay to close"
        );

        app.escape();
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            resolve_pending_reveal(&mut app, &mut reveal, true, Instant::now()).as_deref(),
            Some("restored"),
            "the restored session is handed back to be opened"
        );
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("restored".into()))
        );
        assert_eq!(app.notice.as_deref(), Some("restored restored"));
        assert!(reveal.is_none());
    }

    #[test]
    fn moving_the_selection_abandons_a_pending_restore() {
        let mut app = app_with_rows(&["alpha", "beta"]);
        app.selection = Some(SelectionKey::Session("alpha".into()));
        let mut reveal = pending("restored", Instant::now() + Duration::from_secs(30));

        // A key that leaves the selection alone keeps the restore pending.
        handle_key_with_reveal(&mut app, control_key('l'), &mut reveal, None);
        assert!(reveal.is_some());

        handle_key_with_reveal(&mut app, key(KeyCode::Down), &mut reveal, None);
        assert_eq!(app.selection, Some(SelectionKey::Session("beta".into())));
        assert!(reveal.is_none());
    }

    #[test]
    fn a_restored_row_hidden_by_the_filter_reports_the_filter_not_discovery() {
        let mut app = app_with_rows(&["alpha", "restored"]);
        app.set_filter("alpha");
        app.selection = Some(SelectionKey::Session("alpha".into()));
        let mut reveal = pending("restored", Instant::now() + Duration::from_secs(30));

        resolve_pending_reveal(&mut app, &mut reveal, false, Instant::now());
        assert!(reveal.is_none());
        assert_eq!(
            app.notice.as_deref(),
            Some("restored; hidden by the current filter")
        );
        assert_eq!(app.filter, "alpha", "the user's filter is kept");
        assert_eq!(app.selection, Some(SelectionKey::Session("alpha".into())));
    }

    #[test]
    fn an_unlisted_restore_waits_for_the_deadline_on_a_complete_refresh() {
        let mut app = app_with_rows(&["alpha"]);
        let now = Instant::now();
        let mut reveal = pending("restored", now + Duration::from_secs(30));

        resolve_pending_reveal(&mut app, &mut reveal, true, now);
        assert!(reveal.is_some());
        resolve_pending_reveal(&mut app, &mut reveal, false, now + Duration::from_secs(31));
        assert!(reveal.is_some(), "partial refreshes never time out");
        resolve_pending_reveal(&mut app, &mut reveal, true, now + Duration::from_secs(31));
        assert!(reveal.is_none());
        assert_eq!(
            app.notice.as_deref(),
            Some("unhidden, but discovery does not list that session right now")
        );
    }

    #[test]
    fn control_l_requests_refresh_only_from_the_list() {
        let mut app = app();
        assert_eq!(handle_key(&mut app, control_key('l')), AppAction::Refresh);
        app.start_new_session(None);
        assert_eq!(handle_key(&mut app, control_key('l')), AppAction::None);
    }

    #[test]
    fn control_r_starts_rename_only_from_the_list() {
        let mut app = app();
        handle_key(&mut app, control_key('r'));
        assert_eq!(
            app.overlay,
            Overlay::Composer(ComposerMode::Rename {
                session_id: "worker".into()
            })
        );
        assert_eq!(app.input, "");

        app.overlay = Overlay::Help;
        app.input.clear();
        handle_key(&mut app, control_key('r'));
        assert_eq!(app.overlay, Overlay::Help);
        assert!(app.input.is_empty());
    }

    #[test]
    fn usage_command_opens_a_popup_that_any_key_closes() {
        let mut app = app();
        app.usage = vec![crate::usage::Usage {
            provider: "claude",
            login_command: None,
            windows: vec![crate::usage::Window {
                label: "week",
                percent: 4.0,
                resets_at: None,
            }],
        }];
        for character in "/usage".chars() {
            handle_key(&mut app, key(KeyCode::Char(character)));
        }
        handle_key(&mut app, key(KeyCode::Enter));
        assert_eq!(app.overlay, Overlay::Usage);

        assert_eq!(handle_key(&mut app, key(KeyCode::Esc)), AppAction::None);
        assert_eq!(app.overlay, Overlay::None);
        assert!(!app.should_quit);
    }

    #[test]
    fn vms_command_opens_the_view_and_cleanup_needs_review_then_y() {
        let mut app = app();
        for character in "/vms".chars() {
            handle_key(&mut app, key(KeyCode::Char(character)));
        }
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Enter)),
            AppAction::VmDiskRescan
        );
        assert_eq!(app.overlay, Overlay::VmDisk);
        let report = std::sync::Arc::new(crate::vm_disk::sample_report());
        app.set_vm_disk(report.clone());

        // Enter on a sandbox row does nothing destructive.
        assert_eq!(handle_key(&mut app, key(KeyCode::Enter)), AppAction::None);
        assert!(!app.vm_disk_confirm);
        // Tab jumps to the cleanups; Enter only shows the exact paths.
        handle_key(&mut app, key(KeyCode::Tab));
        assert_eq!(app.vm_disk_cursor, 3);
        assert_eq!(handle_key(&mut app, key(KeyCode::Enter)), AppAction::None);
        assert!(app.vm_disk_confirm);
        // Any key but y cancels.
        assert_eq!(handle_key(&mut app, key(KeyCode::Enter)), AppAction::None);
        assert!(!app.vm_disk_confirm);
        assert_eq!(app.overlay, Overlay::VmDisk);
        handle_key(&mut app, key(KeyCode::Enter));
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('y'))),
            AppAction::VmDiskCleanup {
                id: "rotated-logs".into(),
                expected: report.cleanup[0].clone(),
            }
        );
        assert!(app.vm_disk_busy.is_some());
        // While it runs, Enter cannot start another.
        handle_key(&mut app, key(KeyCode::Enter));
        assert!(!app.vm_disk_confirm);
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('r'))),
            AppAction::VmDiskRescan
        );
        assert_eq!(handle_key(&mut app, key(KeyCode::Esc)), AppAction::None);
        assert_eq!(app.overlay, Overlay::None);
        assert!(!app.should_quit);
    }

    #[test]
    fn tour_keys_step_skip_and_never_reach_the_dashboard() {
        let last = crate::tour::SLIDES.len() - 1;
        let mut app = app();
        app.snapshot.sessions[0].state = SessionState::Completed;
        app.open_tour();
        assert_eq!(app.overlay, Overlay::Tour { slide: 0 });

        assert_eq!(handle_key(&mut app, key(KeyCode::Right)), AppAction::None);
        assert_eq!(app.overlay, Overlay::Tour { slide: 1 });
        handle_key(&mut app, key(KeyCode::Left));
        handle_key(&mut app, key(KeyCode::Left));
        assert_eq!(
            app.overlay,
            Overlay::Tour { slide: 0 },
            "no wrap past the first slide"
        );
        handle_key(&mut app, key(KeyCode::Char('3')));
        assert_eq!(app.overlay, Overlay::Tour { slide: 2 });
        handle_key(&mut app, key(KeyCode::Char('9')));
        assert_eq!(app.overlay, Overlay::Tour { slide: 2 });

        // Enter, typing and quit keys must not open a session, start a draft or quit.
        for code in [
            KeyCode::Down,
            KeyCode::Char('x'),
            KeyCode::Tab,
            KeyCode::Char('?'),
        ] {
            assert_eq!(handle_key(&mut app, key(code)), AppAction::None);
            assert_eq!(app.overlay, Overlay::Tour { slide: 2 });
        }
        assert!(app.input.is_empty());
        app.paste_input("hello");
        assert!(app.input.is_empty());
        assert!(!app.should_quit);

        app.tour_goto(last);
        assert_eq!(handle_key(&mut app, key(KeyCode::Enter)), AppAction::None);
        assert_eq!(
            app.overlay,
            Overlay::None,
            "Enter on the last slide finishes"
        );

        app.open_tour();
        assert_eq!(handle_key(&mut app, key(KeyCode::Esc)), AppAction::None);
        assert_eq!(app.overlay, Overlay::None);
        assert!(!app.should_quit);
    }

    #[test]
    fn closing_the_tour_returns_to_the_first_task_draft() {
        let mut app = app();
        app.start_new_session(None);
        app.paste_input("Describe this folder without changing any files");
        let after_tour = app.overlay.clone();
        app.open_tour();
        app.tour_return = after_tour.clone();
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.overlay, after_tour);
        assert_eq!(app.input, "Describe this folder without changing any files");
    }

    #[test]
    fn tour_command_opens_the_tour_from_the_composer() {
        let mut app = app();
        app.start_new_session(None);
        app.input = "/tour".into();
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.overlay, Overlay::Tour { slide: 0 });
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn f6_and_legacy_move_aliases_open_the_picker_without_replacing_enter() {
        for shortcut in [
            key(KeyCode::F(6)),
            control_key('m'),
            modified_key(KeyCode::Char('m'), KeyModifiers::SUPER),
        ] {
            let mut dashboard = app();
            dashboard.snapshot.sessions[0].state = SessionState::Completed;
            assert_eq!(handle_key(&mut dashboard, shortcut), AppAction::None);
            assert_eq!(dashboard.overlay, Overlay::DirectoryPicker);
            assert_eq!(dashboard.moving_session.as_deref(), Some("worker"));
            handle_key(&mut dashboard, key(KeyCode::Esc));
            assert_eq!(dashboard.overlay, Overlay::None);
            assert_eq!(dashboard.moving_session, None);
        }

        let mut normal_enter = app();
        assert_eq!(
            handle_key(&mut normal_enter, key(KeyCode::Enter)),
            AppAction::Open {
                session_id: "worker".into()
            }
        );

        for shortcut in [
            key(KeyCode::F(6)),
            modified_key(KeyCode::F(6), KeyModifiers::SHIFT),
        ] {
            let mut composer = app();
            composer.start_new_session(None);
            let overlay = composer.overlay.clone();
            handle_key(&mut composer, shortcut);
            assert_eq!(composer.overlay, overlay);
            assert!(composer.moving_session.is_none());
        }
        let mut dashboard = app();
        handle_key(
            &mut dashboard,
            modified_key(KeyCode::F(6), KeyModifiers::SHIFT),
        );
        assert_eq!(dashboard.overlay, Overlay::None);
        assert!(dashboard.moving_session.is_none());
    }

    #[test]
    fn migrate_command_opens_the_two_step_migration_flow() {
        let mut dashboard = app();
        dashboard.start_new_session(None);
        dashboard.input = "/migrate".into();
        assert_eq!(
            handle_key(&mut dashboard, key(KeyCode::Enter)),
            AppAction::None
        );
        assert_eq!(
            dashboard.overlay,
            Overlay::MigrationTargetPicker {
                session_id: "worker".into()
            }
        );
        handle_key(&mut dashboard, key(KeyCode::Down));
        assert_eq!(dashboard.migration_selection, 1);
        handle_key(&mut dashboard, key(KeyCode::PageDown));
        assert_eq!(dashboard.migration_selection, 11);
        handle_key(&mut dashboard, key(KeyCode::Enter));
        assert!(matches!(
            dashboard.overlay,
            Overlay::Composer(ComposerMode::MigrationName { .. })
        ));
        dashboard.input = "worker port".into();
        assert_eq!(
            handle_key(&mut dashboard, key(KeyCode::Enter)),
            AppAction::Migrate {
                session_id: "worker".into(),
                target: Provider::Grok,
                name: "worker port".into(),
                cwd: None,
            }
        );
    }

    #[test]
    fn control_x_stops_active_then_deletes_after_the_row_becomes_idle() {
        let mut dashboard = app();
        dashboard.snapshot.sessions[0]
            .capabilities
            .insert(Capability::Interrupt);

        assert_eq!(
            handle_key(&mut dashboard, control_key('x')),
            AppAction::Interrupt {
                session_id: "worker".into()
            }
        );
        assert_eq!(dashboard.overlay, Overlay::None);

        dashboard.snapshot.sessions[0].state = SessionState::Completed;
        dashboard.snapshot.sessions[0]
            .capabilities
            .insert(Capability::Delete);
        assert_eq!(
            handle_key(&mut dashboard, control_key('x')),
            AppAction::Interrupt {
                session_id: "worker".into()
            }
        );
        dashboard.snapshot.sessions[0]
            .capabilities
            .remove(&Capability::Interrupt);
        assert_eq!(
            handle_key(&mut dashboard, control_key('x')),
            AppAction::Delete {
                session_ids: vec!["worker".into()]
            }
        );

        let mut locally_removed = app();
        locally_removed.snapshot.sessions[0].state = SessionState::Completed;
        assert_eq!(
            handle_key(&mut locally_removed, control_key('x')),
            AppAction::None
        );
        handle_key(&mut locally_removed, key(KeyCode::Down));
        handle_key(&mut locally_removed, key(KeyCode::Up));
        assert_eq!(
            handle_key(&mut locally_removed, control_key('x')),
            AppAction::None
        );
        let mut held = control_key('x');
        held.kind = KeyEventKind::Repeat;
        assert_eq!(handle_key(&mut locally_removed, held), AppAction::None);
        assert_eq!(
            handle_key(&mut locally_removed, control_key('x')),
            AppAction::Hide {
                session_ids: vec!["worker".into()]
            }
        );

        dashboard.start_new_session(None);
        handle_key(&mut dashboard, control_key('x'));
        assert_eq!(
            dashboard.overlay,
            Overlay::Composer(ComposerMode::NewSession)
        );
    }

    #[test]
    fn control_x_stops_the_same_exact_session_from_peek() {
        let mut app = app();
        app.snapshot.sessions[0]
            .capabilities
            .insert(Capability::Interrupt);
        app.toggle_peek();

        assert_eq!(
            handle_key(&mut app, control_key('x')),
            AppAction::Interrupt {
                session_id: "worker".into()
            }
        );
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn control_a_refuses_active_and_unowned_completed_sessions() {
        let mut app = app();
        handle_key(&mut app, control_key('a'));
        assert!(app.notice.as_deref().unwrap().contains("must be idle"));

        app.snapshot.sessions[0].state = SessionState::Completed;
        app.notice = None;
        handle_key(&mut app, control_key('a'));
        assert!(app.notice.as_deref().unwrap().contains("Archive authority"));
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn control_j_inserts_newline_only_into_a_writable_input() {
        let mut app = app();
        handle_key(&mut app, control_key('j'));
        assert!(app.input.is_empty());
        app.start_new_session(Some('a'));
        handle_key(&mut app, control_key('j'));
        handle_key(&mut app, key(KeyCode::Char('b')));
        assert_eq!(app.input, "a\nb");
    }

    #[test]
    fn control_c_clears_and_closes_input_without_quitting() {
        let mut app = app();
        app.start_new_session(Some('a'));
        handle_key(&mut app, control_key('j'));
        handle_key(&mut app, key(KeyCode::Char('b')));

        assert_eq!(handle_key(&mut app, control_key('c')), AppAction::None);
        assert!(app.input.is_empty());
        assert_eq!(app.overlay, Overlay::None);
        assert!(!app.should_quit);

        assert_eq!(handle_key(&mut app, control_key('c')), AppAction::None);
        assert!(!app.should_quit);
    }

    #[test]
    fn escape_closes_overlay_then_quits_the_dashboard() {
        let mut app = app();
        app.start_new_session(Some('a'));
        assert_eq!(handle_key(&mut app, key(KeyCode::Esc)), AppAction::None);
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(handle_key(&mut app, key(KeyCode::Esc)), AppAction::Quit);
        assert!(app.should_quit);
    }

    #[test]
    fn approval_keys_preempt_text_only_for_their_exact_capabilities() {
        let mut app = app();
        app.snapshot.sessions[0].state = SessionState::NeedsInput;
        app.snapshot.sessions[0]
            .capabilities
            .extend([Capability::Approve, Capability::Decline]);
        app.toggle_peek();

        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('y'))),
            AppAction::ResolveApproval {
                session_id: "worker".into(),
                accept: true
            }
        );
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('n'))),
            AppAction::ResolveApproval {
                session_id: "worker".into(),
                accept: false
            }
        );
        assert!(app.input.is_empty());
    }

    /// Raw keystrokes as a terminal without bracketed paste delivers them,
    /// each with the millisecond at which it becomes readable. `\r` is Enter
    /// and `\t` is Tab.
    fn keystrokes(text: &str, start_ms: u64, step_ms: u64) -> Vec<(KeyEvent, u64)> {
        text.chars()
            .enumerate()
            .map(|(index, character)| {
                let code = match character {
                    '\r' => KeyCode::Enter,
                    '\t' => KeyCode::Tab,
                    other => KeyCode::Char(other),
                };
                (key(code), start_ms + index as u64 * step_ms)
            })
            .collect()
    }

    /// Replay timed keystrokes through the same classify-then-dispatch steps
    /// as the dashboard loop. A key sees more input when the next keystroke is
    /// readable within its lookahead; processing itself takes no time.
    fn replay(app: &mut App, events: &[(KeyEvent, u64)]) -> Vec<AppAction> {
        let origin = Instant::now();
        let mut burst = InputBurst::default();
        let mut actions = Vec::new();
        for (index, (key, at)) in events.iter().enumerate() {
            let lookahead = InputBurst::lookahead(key).as_millis() as u64;
            let more_input = events
                .get(index + 1)
                .is_some_and(|(_, next_at)| *next_at <= at + lookahead);
            let now = origin + Duration::from_millis(*at);
            match burst.classify(*key, now, more_input, app.draft_is_dashboard_command()) {
                BurstInput::Pasted(character) => app.paste_input(&character.to_string()),
                BurstInput::Key(key) => {
                    let action = handle_key(app, key);
                    if action != AppAction::None {
                        actions.push(action);
                    }
                }
            }
        }
        actions
    }

    fn launches(actions: &[AppAction]) -> usize {
        actions
            .iter()
            .filter(|action| matches!(action, AppAction::Launch { .. }))
            .count()
    }

    #[test]
    fn a_pasted_burst_with_trailing_newline_is_one_draft_not_three_launches() {
        let mut app = app();

        let actions = replay(
            &mut app,
            &keystrokes("first line\rsecond line\rthird line\r", 0, 0),
        );

        assert_eq!(actions, vec![]);
        assert_eq!(
            app.overlay,
            Overlay::Composer(crate::app::ComposerMode::NewSession)
        );
        assert_eq!(app.input, "first line\nsecond line\nthird line\n");
    }

    #[test]
    fn short_pasted_lines_are_one_draft_regardless_of_their_length() {
        let mut app = app();

        let actions = replay(&mut app, &keystrokes("a\rb\rc\rd", 0, 0));

        assert_eq!(actions, vec![]);
        assert_eq!(app.input, "a\nb\nc\nd");
    }

    #[test]
    fn a_paste_split_into_chunks_does_not_submit_at_a_chunk_boundary() {
        // ssh and tmux can hand a paste over in pieces a few milliseconds
        // apart, so the input queue drains in the middle of the paste.
        for (first, second) in [
            ("first line\r", "second line"),
            ("first line", "\rsecond line"),
        ] {
            let mut chunked = app();
            let mut events = keystrokes(first, 0, 0);
            events.extend(keystrokes(second, 5, 0));

            let actions = replay(&mut chunked, &events);

            assert_eq!(actions, vec![], "{first:?} | {second:?}");
            assert_eq!(chunked.input, "first line\nsecond line");
        }
    }

    #[test]
    fn typed_enter_submits_at_human_speed_and_after_a_settled_paste() {
        let mut typed = app();
        let actions = replay(&mut typed, &keystrokes("ship\r", 0, 90));
        assert_eq!(
            actions,
            vec![AppAction::Launch {
                provider: Provider::Claude,
                model: None,
                prompt: "ship".into(),
                cwd: None,
                host: None,
            }]
        );

        // Key rollover can bring a typed Enter within the burst gap of the
        // last character; with nothing behind it, it still submits.
        let mut events = keystrokes("ship", 0, 90);
        events.push((key(KeyCode::Enter), 3 * 90 + 12));
        assert_eq!(launches(&replay(&mut app(), &events)), 1);

        // A scripted single line that ends in Enter still submits.
        assert_eq!(
            launches(&replay(&mut app(), &keystrokes("ship\r", 0, 0))),
            1
        );

        // Enter typed after a multi-line paste settles submits the draft.
        let mut events = keystrokes("one\rtwo\r", 0, 0);
        events.push((key(KeyCode::Enter), 200));
        assert_eq!(
            replay(&mut app(), &events),
            vec![AppAction::Launch {
                provider: Provider::Claude,
                model: None,
                prompt: "one\ntwo".into(),
                cwd: None,
                host: None,
            }]
        );
    }

    #[test]
    fn a_pasted_first_line_that_starts_with_a_slash_is_still_a_paste() {
        let mut app = app();

        let actions = replay(
            &mut app,
            &keystrokes("/Users/me/notes.txt\rsecond line\rthird", 0, 0),
        );

        assert_eq!(actions, vec![]);
        assert_eq!(app.input, "/Users/me/notes.txt\nsecond line\nthird");
    }

    #[test]
    fn a_slash_command_followed_by_a_task_in_one_burst_runs_the_command() {
        let app = app();
        let mut app = App::with_launch_targets(
            app.snapshot.clone(),
            true,
            Provider::Claude,
            vec![
                LaunchTarget {
                    provider: Provider::Claude,
                    supports_model: true,
                },
                LaunchTarget {
                    provider: Provider::Codex,
                    supports_model: true,
                },
            ],
        );

        let actions = replay(&mut app, &keystrokes("/harness codex\rnext task", 0, 0));

        assert_eq!(actions, vec![]);
        assert_eq!(app.launch_provider, Provider::Codex);
        assert_eq!(app.input, "next task");
    }

    #[test]
    fn pasted_characters_never_trigger_dashboard_or_peek_shortcuts() {
        let mut dashboard = app();
        let actions = replay(&mut dashboard, &keystrokes(" ?q\tdone", 0, 0));
        assert_eq!(actions, vec![]);
        assert!(!dashboard.should_quit);
        assert_eq!(
            dashboard.overlay,
            Overlay::Composer(crate::app::ComposerMode::NewSession)
        );
        assert_eq!(dashboard.input, " ?q\tdone");

        let mut peek = app();
        peek.snapshot.sessions[0].state = SessionState::NeedsInput;
        peek.snapshot.sessions[0]
            .capabilities
            .extend([Capability::Approve, Capability::Decline]);
        peek.toggle_peek();
        let actions = replay(&mut peek, &keystrokes("yes\rno\r", 0, 0));
        assert_eq!(actions, vec![]);
        assert_eq!(peek.overlay, Overlay::Peek);

        // The same keys typed one at a time keep their shortcuts.
        assert_eq!(
            replay(&mut peek, &keystrokes("y", 0, 0)),
            vec![AppAction::ResolveApproval {
                session_id: "worker".into(),
                accept: true
            }]
        );
    }

    #[test]
    fn a_pasted_line_break_in_the_model_picker_becomes_a_space() {
        let mut app = app();
        app.start_new_session(None);
        app.open_model_picker();

        let actions = replay(&mut app, &keystrokes("sonnet\ropus", 0, 0));

        assert_eq!(actions, vec![]);
        assert_eq!(app.overlay, Overlay::ModelPicker);
        assert_eq!(app.model_filter, "sonnet opus");
    }

    #[test]
    fn a_burst_ends_after_a_gap_and_modified_keys_pass_through() {
        let origin = Instant::now();
        let at = |ms| origin + Duration::from_millis(ms);
        let mut burst = InputBurst::default();
        assert_eq!(
            burst.classify(key(KeyCode::Char('a')), at(0), true, false),
            BurstInput::Pasted('a')
        );
        assert_eq!(
            burst.classify(key(KeyCode::Char('b')), at(20), false, false),
            BurstInput::Pasted('b')
        );
        assert_eq!(
            burst.classify(key(KeyCode::Char('c')), at(100), false, false),
            BurstInput::Key(key(KeyCode::Char('c')))
        );

        let mut burst = InputBurst::default();
        for (index, event) in [
            control_key('j'),
            modified_key(KeyCode::Enter, KeyModifiers::ALT),
            KeyEvent {
                kind: KeyEventKind::Release,
                ..key(KeyCode::Char('x'))
            },
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                burst.classify(event, at(index as u64), true, false),
                BurstInput::Key(event)
            );
        }

        assert_eq!(
            InputBurst::lookahead(&key(KeyCode::Enter)),
            PASTE_ENTER_LOOKAHEAD
        );
        assert_eq!(
            InputBurst::lookahead(&key(KeyCode::Char('a'))),
            Duration::ZERO
        );
    }

    #[test]
    fn enter_activates_composer_group_and_session_paths() {
        let mut app = app();
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Enter)),
            AppAction::Open {
                session_id: "worker".into()
            }
        );

        app.selection = Some(SelectionKey::Group("state:Working".into()));
        assert_eq!(handle_key(&mut app, key(KeyCode::Enter)), AppAction::None);
        assert!(app.collapsed.contains("state:Working"));

        app.selection = Some(SelectionKey::Session("worker".into()));
        app.start_new_session(None);
        app.input = "ship".into();
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Enter)),
            AppAction::Launch {
                provider: Provider::Claude,
                model: None,
                prompt: "ship".into(),
                cwd: None,
                host: None,
            }
        );
    }

    #[test]
    fn right_opens_the_selected_session_and_left_returns_from_peek() {
        let mut claude = app();
        assert_eq!(
            handle_key(&mut claude, key(KeyCode::Right)),
            AppAction::Open {
                session_id: "worker".into()
            }
        );
        assert_eq!(claude.overlay, Overlay::None);

        let mut managed = app();
        managed.snapshot.sessions[0].provider = Provider::Codex;
        managed.snapshot.sessions[0]
            .capabilities
            .insert(Capability::Reply);
        assert_eq!(
            handle_key(&mut managed, key(KeyCode::Right)),
            AppAction::Open {
                session_id: "worker".into()
            }
        );
        assert_eq!(managed.overlay, Overlay::None);

        handle_key(&mut managed, key(KeyCode::Char(' ')));
        assert_eq!(managed.overlay, Overlay::Peek);
        assert_eq!(
            handle_key(&mut managed, key(KeyCode::Left)),
            AppAction::None
        );
        assert_eq!(managed.overlay, Overlay::None);
    }

    #[test]
    fn space_opens_and_closes_peek_with_one_inspection_action() {
        let mut app = app();
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char(' '))),
            AppAction::Inspect {
                session_id: "worker".into()
            }
        );
        assert_eq!(app.overlay, Overlay::Peek);
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char(' '))),
            AppAction::None
        );
        assert_eq!(app.overlay, Overlay::None);

        app.snapshot.sessions[0].capabilities.clear();
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char(' '))),
            AppAction::None
        );
        assert_eq!(app.overlay, Overlay::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("inspection was not granted"));
    }

    #[test]
    fn tab_slash_backspace_and_q_follow_overlay_context() {
        let mut empty = App::new(SessionSnapshot::default());
        assert_eq!(
            handle_key(&mut empty, key(KeyCode::Char('q'))),
            AppAction::Quit
        );

        let mut app = app();
        handle_key(&mut app, key(KeyCode::Tab));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        handle_key(&mut app, key(KeyCode::Char('/')));
        assert_eq!(app.input, "/");
        handle_key(&mut app, key(KeyCode::Backspace));
        assert!(app.input.is_empty());
        handle_key(&mut app, key(KeyCode::Tab));
        assert_eq!(app.overlay, Overlay::HarnessPicker);
        handle_key(&mut app, key(KeyCode::Backspace));
        assert!(app.input.is_empty());
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));

        app.escape();
        handle_key(&mut app, key(KeyCode::Char('/')));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "/");
        app.escape();
        handle_key(&mut app, control_key('f'));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::Filter));
        app.escape();
        handle_key(&mut app, key(KeyCode::Char('q')));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "q");
    }

    #[test]
    fn macos_and_shell_deletion_shortcuts_edit_the_active_field() {
        let mut app = app();
        app.start_rename();
        app.input = "greeting message content".into();

        handle_key(
            &mut app,
            modified_key(KeyCode::Backspace, KeyModifiers::ALT),
        );
        assert_eq!(app.input, "greeting message ");
        handle_key(&mut app, control_key('w'));
        assert_eq!(app.input, "greeting ");
        handle_key(
            &mut app,
            modified_key(KeyCode::Backspace, KeyModifiers::SUPER),
        );
        assert!(app.input.is_empty());

        app.start_new_session(None);
        app.input = "first line\nsecond line".into();
        handle_key(&mut app, control_key('u'));
        assert_eq!(app.input, "first line\n");
    }

    #[test]
    fn composer_modified_enter_adds_lines_like_opencode_and_plain_enter_submits() {
        let mut app = app();
        app.start_new_session(Some('a'));
        handle_key(&mut app, modified_key(KeyCode::Enter, KeyModifiers::SHIFT));
        handle_key(&mut app, key(KeyCode::Char('b')));
        handle_key(&mut app, modified_key(KeyCode::Enter, KeyModifiers::ALT));
        handle_key(&mut app, key(KeyCode::Char('c')));
        handle_key(
            &mut app,
            modified_key(KeyCode::Enter, KeyModifiers::CONTROL),
        );
        handle_key(&mut app, key(KeyCode::Char('d')));
        assert_eq!(app.input, "a\nb\nc\nd");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));

        assert!(matches!(
            handle_key(&mut app, key(KeyCode::Enter)),
            AppAction::Launch { ref prompt, .. } if prompt == "a\nb\nc\nd"
        ));
    }

    #[test]
    fn backslash_then_enter_adds_a_line_wherever_the_cursor_is() {
        let mut app = app();
        app.start_new_session(None);
        app.input = "hello world".into();
        handle_key(&mut app, key(KeyCode::Home));
        handle_key(&mut app, key(KeyCode::Char('\\')));
        assert_eq!(handle_key(&mut app, key(KeyCode::Enter)), AppAction::None);
        assert_eq!(app.input, "\nhello world");
        assert_eq!(app.input_cursor(), 1);

        handle_key(&mut app, key(KeyCode::End));
        handle_key(&mut app, key(KeyCode::Char('\\')));
        assert_eq!(handle_key(&mut app, key(KeyCode::Enter)), AppAction::None);
        assert_eq!(app.input, "\nhello world\n");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));

        app.input = "a\\b".into();
        assert!(matches!(
            handle_key(&mut app, key(KeyCode::Enter)),
            AppAction::Launch { ref prompt, .. } if prompt == "a\\b"
        ));
    }

    #[test]
    fn a_karabiner_backslash_return_burst_adds_a_line_instead_of_launching() {
        let mut app = app();
        app.start_new_session(Some('a'));
        let mut burst = InputBurst::default();
        let start = Instant::now();
        for (offset, key, more_input) in [
            (0, key(KeyCode::Char('\\')), true),
            (1, key(KeyCode::Enter), false),
        ] {
            match burst.classify(
                key,
                start + Duration::from_millis(offset),
                more_input,
                false,
            ) {
                BurstInput::Pasted(character) => app.paste_input(&character.to_string()),
                BurstInput::Key(key) => {
                    assert_eq!(handle_key(&mut app, key), AppAction::None);
                }
            }
        }
        assert_eq!(app.input, "a\n");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
    }

    #[test]
    fn composer_cursor_moves_and_edits_in_the_middle_of_the_draft() {
        let mut app = app();
        app.start_new_session(None);
        app.input = "first line\nsecond".into();
        handle_key(&mut app, key(KeyCode::Up));
        assert_eq!(app.input_cursor(), 6);
        handle_key(&mut app, key(KeyCode::Char('X')));
        assert_eq!(app.input, "first Xline\nsecond");
        handle_key(&mut app, key(KeyCode::Backspace));
        handle_key(&mut app, key(KeyCode::Home));
        handle_key(&mut app, key(KeyCode::Delete));
        assert_eq!(app.input, "irst line\nsecond");
        handle_key(&mut app, modified_key(KeyCode::Right, KeyModifiers::ALT));
        handle_key(&mut app, modified_key(KeyCode::Enter, KeyModifiers::SHIFT));
        assert_eq!(app.input, "irst\n line\nsecond");
        handle_key(&mut app, control_key('w'));
        assert_eq!(app.input, " line\nsecond");
        handle_key(&mut app, key(KeyCode::Down));
        handle_key(&mut app, key(KeyCode::End));
        handle_key(&mut app, key(KeyCode::Char('!')));
        assert_eq!(app.input, " line\nsecond!");

        app.escape();
        assert_eq!(app.input_cursor(), app.input.len());
    }

    #[test]
    fn composer_jumps_words_on_readline_alt_b_and_alt_f() {
        let mut app = app();
        app.start_new_session(None);
        app.input = "one two three".into();
        handle_key(
            &mut app,
            modified_key(KeyCode::Char('b'), KeyModifiers::ALT),
        );
        assert_eq!(app.input_cursor(), 8);
        handle_key(
            &mut app,
            modified_key(KeyCode::Char('b'), KeyModifiers::ALT),
        );
        assert_eq!(app.input_cursor(), 4);
        handle_key(
            &mut app,
            modified_key(KeyCode::Char('f'), KeyModifiers::ALT),
        );
        assert_eq!(app.input_cursor(), 7);
        assert_eq!(app.input, "one two three");
    }

    #[test]
    fn shift_option_arrows_select_words_and_typing_replaces_them() {
        let word_select = KeyModifiers::ALT | KeyModifiers::SHIFT;
        let mut app = app();
        app.start_new_session(None);
        app.input = "one two three".into();
        handle_key(&mut app, modified_key(KeyCode::Left, word_select));
        assert_eq!(app.input_selection(), Some(8..13));
        handle_key(&mut app, modified_key(KeyCode::Left, word_select));
        assert_eq!(app.input_selection(), Some(4..13));
        handle_key(&mut app, modified_key(KeyCode::Right, word_select));
        assert_eq!(app.input_selection(), Some(7..13));
        handle_key(&mut app, key(KeyCode::Char('X')));
        assert_eq!(app.input, "one twoX");
        assert_eq!(app.input_selection(), None);

        handle_key(&mut app, modified_key(KeyCode::Left, KeyModifiers::SHIFT));
        handle_key(&mut app, modified_key(KeyCode::Left, KeyModifiers::SHIFT));
        assert_eq!(app.input_selection(), Some(6..8));
        handle_key(&mut app, key(KeyCode::Right));
        assert_eq!((app.input_selection(), app.input_cursor()), (None, 8));

        handle_key(
            &mut app,
            modified_key(KeyCode::Left, KeyModifiers::SUPER | KeyModifiers::SHIFT),
        );
        assert_eq!(app.input_selection(), Some(0..8));
        handle_key(&mut app, key(KeyCode::Left));
        assert_eq!((app.input_selection(), app.input_cursor()), (None, 0));

        handle_key(&mut app, modified_key(KeyCode::Right, word_select));
        handle_key(&mut app, key(KeyCode::Backspace));
        assert_eq!(app.input, " twoX");
        assert_eq!(app.input_cursor(), 0);
    }

    #[test]
    fn shift_tab_opens_the_model_picker_from_the_session_list() {
        let targets = vec![
            LaunchTarget {
                provider: Provider::Claude,
                supports_model: true,
            },
            LaunchTarget {
                provider: Provider::Codex,
                supports_model: true,
            },
        ];
        let mut app =
            App::with_launch_targets(SessionSnapshot::default(), false, Provider::Claude, targets);
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            handle_key(&mut app, key(KeyCode::BackTab)),
            AppAction::LoadModels {
                provider: Provider::Claude
            }
        );
        assert_eq!(app.overlay, Overlay::ModelPicker);
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
    }

    #[test]
    fn harness_picker_keys_preview_cancel_and_select_without_editing_the_draft() {
        let mut app = App::with_launch_targets(
            SessionSnapshot::default(),
            false,
            Provider::Claude,
            vec![
                LaunchTarget {
                    provider: Provider::Claude,
                    supports_model: true,
                },
                LaunchTarget {
                    provider: Provider::Codex,
                    supports_model: true,
                },
                LaunchTarget {
                    provider: Provider::Pi,
                    supports_model: false,
                },
            ],
        );
        app.start_new_session(Some('x'));
        handle_key(&mut app, key(KeyCode::Tab));
        assert_eq!(app.overlay, Overlay::HarnessPicker);
        handle_key(&mut app, key(KeyCode::Right));
        assert_eq!(app.harness_selection, 1);
        handle_key(&mut app, key(KeyCode::BackTab));
        assert_eq!(app.harness_selection, 0);
        handle_key(&mut app, key(KeyCode::Char('z')));
        assert_eq!(app.input, "x");
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.launch_provider, Provider::Claude);

        handle_key(&mut app, key(KeyCode::Tab));
        handle_key(&mut app, key(KeyCode::Char('3')));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.launch_provider, Provider::Pi);
        assert_eq!(app.input, "x");
    }

    #[test]
    fn model_picker_keys_filter_page_select_and_cancel_without_editing_the_draft() {
        let mut app = App::with_launch_targets(
            SessionSnapshot::default(),
            false,
            Provider::Pi,
            vec![LaunchTarget {
                provider: Provider::Pi,
                supports_model: true,
            }],
        );
        app.start_new_session(Some('x'));
        assert_eq!(
            handle_key(&mut app, key(KeyCode::BackTab)),
            AppAction::LoadModels {
                provider: Provider::Pi
            }
        );
        app.set_available_models(
            Provider::Pi,
            Ok((0..25)
                .map(|index| format!("provider/model-{index:02}"))
                .collect()),
        );

        handle_key(&mut app, key(KeyCode::Down));
        assert_eq!(app.model_selection, 1);
        handle_key(&mut app, key(KeyCode::PageDown));
        assert_eq!(app.model_selection, 11);
        handle_key(&mut app, key(KeyCode::PageUp));
        assert_eq!(app.model_selection, 1);
        handle_key(&mut app, key(KeyCode::Tab));
        assert_eq!(app.model_selection, 2);
        handle_key(&mut app, key(KeyCode::BackTab));
        assert_eq!(app.model_selection, 1);
        handle_key(&mut app, key(KeyCode::Char('2')));
        assert_eq!(app.model_filter, "2");
        handle_key(&mut app, key(KeyCode::Backspace));
        assert!(app.model_filter.is_empty());
        assert_eq!(app.input, "x");
        handle_key(&mut app, key(KeyCode::Esc));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "x");
    }

    #[test]
    fn model_picker_error_has_a_direct_retry_key() {
        let mut app = App::new(SessionSnapshot::default());
        app.require_authentication(
            Provider::Antigravity,
            None,
            "keep the task".into(),
            "agy models timed out".into(),
        );

        assert_eq!(
            handle_key(&mut app, control_key('r')),
            AppAction::LoadModels {
                provider: Provider::Antigravity
            }
        );
        assert!(app.models_loading);
        assert!(app.models_error.is_none());
        assert_eq!(app.input, "keep the task");
    }

    #[derive(Default)]
    struct FakeTerminal {
        calls: Vec<&'static str>,
        suspend_error: bool,
        resume_error: bool,
    }

    impl DashboardTerminal for FakeTerminal {
        fn suspend_dashboard(&mut self) -> Result<()> {
            self.calls.push("suspend");
            if self.suspend_error {
                anyhow::bail!("synthetic suspend failure");
            }
            Ok(())
        }

        fn resume_dashboard(&mut self) -> Result<()> {
            self.calls.push("resume");
            if self.resume_error {
                anyhow::bail!("synthetic resume failure");
            }
            Ok(())
        }
    }

    #[derive(Default)]
    struct FakeControl {
        calls: Mutex<Vec<String>>,
        fail_on: Option<&'static str>,
        launch_hint: Option<&'static str>,
        removal_requested: std::sync::atomic::AtomicBool,
    }

    impl FakeControl {
        fn invoke(&self, operation: &'static str, detail: String) -> Result<ControlOutcome> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("{operation}:{detail}"));
            if self.fail_on == Some(operation) {
                anyhow::bail!("synthetic {operation} failure");
            }
            Ok(ControlOutcome {
                message: format!("{operation} ok"),
                provider_session_hint: None,
            })
        }
    }

    impl DashboardControl for FakeControl {
        fn inspect_session(&self, session: &AgentSession) -> Result<String> {
            self.invoke("inspect", session.id.clone())?;
            Ok(format!("detail for {}", session.id))
        }

        fn open_session(&self, session: &AgentSession) -> Result<ControlOutcome> {
            self.invoke("open", session.id.clone())
        }

        fn launch_session(
            &self,
            _provider: Provider,
            _model: Option<String>,
            prompt: String,
            _cwd: Option<PathBuf>,
            _host: Option<String>,
        ) -> Result<ControlOutcome> {
            let mut outcome = self.invoke("launch", prompt)?;
            outcome.provider_session_hint = self.launch_hint.map(str::to_owned);
            Ok(outcome)
        }

        fn authenticate_provider(&self, provider: &Provider) -> Result<ControlOutcome> {
            self.invoke("authenticate", provider.label().into())
        }

        fn setup_provider(&self, provider: &Provider) -> Result<ControlOutcome> {
            self.invoke("setup", provider.label().into())
        }

        fn setup_launch_option(&self, provider: &Provider, option: &str) -> Result<ControlOutcome> {
            self.invoke("setup-option", format!("{}:{option}", provider.label()))
        }

        fn reply_session(&self, session: &AgentSession, prompt: &str) -> Result<ControlOutcome> {
            self.invoke("reply", format!("{}:{prompt}", session.id))
        }

        fn resolve_session_approval(
            &self,
            session: &AgentSession,
            accept: bool,
        ) -> Result<ControlOutcome> {
            self.invoke("approval", format!("{}:{accept}", session.id))
        }

        fn respond_session_input(
            &self,
            session: &AgentSession,
            answer: &str,
        ) -> Result<ControlOutcome> {
            self.invoke("input", format!("{}:{answer}", session.id))
        }

        fn interrupt_session(&self, session: &AgentSession) -> Result<ControlOutcome> {
            self.invoke("interrupt", session.id.clone())
        }

        fn archive_session(&self, session: &AgentSession) -> Result<ControlOutcome> {
            self.invoke("archive", session.id.clone())
        }

        fn delete_session(&self, session: &AgentSession) -> Result<ControlOutcome> {
            self.invoke("delete", session.id.clone())
        }

        fn take_removal_request(&self) -> bool {
            self.removal_requested
                .swap(false, std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[test]
    fn removal_key_inside_a_native_session_arms_removal_on_its_row() {
        let mut app = app();
        let mut terminal = FakeTerminal::default();
        let control = FakeControl::default();

        dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::Open {
                session_id: "worker".into(),
            },
            &control,
        );
        assert_eq!(app.pending_removal_verb(), None);

        control
            .removal_requested
            .store(true, std::sync::atomic::Ordering::SeqCst);
        dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::Open {
                session_id: "worker".into(),
            },
            &control,
        );
        assert_eq!(app.pending_removal_verb(), Some("hide"));
        assert_eq!(
            control.calls.lock().unwrap().as_slice(),
            ["open:worker", "open:worker"]
        );
        assert_eq!(
            handle_key(
                &mut app,
                KeyEvent {
                    modifiers: KeyModifiers::CONTROL,
                    ..key(KeyCode::Char('x'))
                }
            ),
            AppAction::Hide {
                session_ids: vec!["worker".into()]
            }
        );
    }

    #[test]
    fn removal_key_inside_a_running_native_session_interrupts_it() {
        let mut app = app();
        app.snapshot.sessions[0]
            .capabilities
            .insert(Capability::Interrupt);
        let mut terminal = FakeTerminal::default();
        let control = FakeControl::default();
        control
            .removal_requested
            .store(true, std::sync::atomic::Ordering::SeqCst);

        dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::Open {
                session_id: "worker".into(),
            },
            &control,
        );

        assert_eq!(
            control.calls.lock().unwrap().as_slice(),
            ["open:worker", "interrupt:worker"]
        );
    }

    #[test]
    fn action_dispatch_handles_noop_quit_and_local_rename_without_provider_calls() {
        let mut app = app();
        let mut terminal = FakeTerminal::default();
        let control = FakeControl::default();

        assert!(!handle_action(
            &mut terminal,
            &mut app,
            AppAction::None,
            &control
        ));
        assert!(handle_action(
            &mut terminal,
            &mut app,
            AppAction::Refresh,
            &control
        ));
        assert_eq!(app.notice.as_deref(), Some("refreshing provider sessions…"));
        assert!(!handle_action(
            &mut terminal,
            &mut app,
            AppAction::Quit,
            &control
        ));
        let effect = dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::Rename {
                session_id: "worker".into(),
                name: "new".into(),
            },
            &control,
        );
        assert!(effect.refresh);
        assert_eq!(effect.session_alias, Some(("worker".into(), "new".into())));
        assert!(control.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn local_rename_updates_the_row_without_touching_provider_control() {
        let directory = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
                .unwrap();
        }
        let aliases = SessionAliases::load(directory.path().join("aliases.json")).unwrap();
        let mut app = app();

        assert_eq!(
            update_session_alias_from_app(
                &mut app,
                &aliases,
                "worker",
                "dashboard label",
                |_, _| panic!("local rename must not call provider")
            )
            .unwrap(),
            SessionAliasUpdate::Set
        );
        assert_eq!(app.snapshot.sessions[0].name, "dashboard label");
        assert_eq!(
            aliases.list()[0].provider_name_at_creation.as_deref(),
            Some("worker")
        );
        assert_eq!(
            update_session_alias_from_app(&mut app, &aliases, "worker", "", |_, _| panic!(
                "clearing must not call provider"
            ))
            .unwrap(),
            SessionAliasUpdate::Cleared
        );
        assert!(aliases.list().is_empty());
    }

    #[test]
    fn opencode_rename_updates_provider_and_removes_old_alias_only_on_success() {
        let directory = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
                .unwrap();
        }
        let aliases = SessionAliases::load(directory.path().join("aliases.json")).unwrap();
        let mut app = app();
        app.snapshot.sessions[0].provider = Provider::OpenCode;
        let session = app.snapshot.sessions[0].clone();
        aliases.set_for_session(&session, "old alias").unwrap();
        assert!(update_session_alias_from_app(
            &mut app,
            &aliases,
            "worker",
            "new title",
            |_, _| { anyhow::bail!("server unavailable") }
        )
        .is_err());
        assert_eq!(app.snapshot.sessions[0].name, session.name);
        assert_eq!(aliases.list()[0].alias, "old alias");
        assert_eq!(
            update_session_alias_from_app(
                &mut app,
                &aliases,
                "worker",
                " new title ",
                |target, title| {
                    assert_eq!(target.provider_session_id, session.provider_session_id);
                    assert_eq!(title, "new title");
                    Ok(())
                }
            )
            .unwrap(),
            SessionAliasUpdate::ProviderRenamed
        );
        assert_eq!(app.snapshot.sessions[0].name, "new title");
        assert!(aliases.list().is_empty());
    }

    #[test]
    fn authentication_handoff_restores_the_dashboard_and_reloads_models() {
        let mut app = app();
        app.open_model_picker();
        app.set_available_models(Provider::Claude, Err("authentication required".into()));
        app.set_models_auth_available(&Provider::Claude, true);
        let mut terminal = FakeTerminal::default();
        let control = FakeControl::default();

        let effect = dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::Authenticate {
                provider: Provider::Claude,
            },
            &control,
        );

        assert_eq!(terminal.calls, vec!["suspend", "resume"]);
        assert_eq!(effect.load_models, Some(Provider::Claude));
        assert!(app.models_loading);
        assert!(app.models_error.is_none());
        assert_eq!(
            control.calls.lock().unwrap().as_slice(),
            ["authenticate:Claude"]
        );

        let effect = dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::SetupProvider {
                provider: Provider::GitHubCopilot,
            },
            &control,
        );
        assert!(effect.refresh);
        assert_eq!(
            terminal.calls,
            vec!["suspend", "resume", "suspend", "resume"]
        );
        assert_eq!(
            control.calls.lock().unwrap().as_slice(),
            ["authenticate:Claude", "setup:GitHub Copilot"]
        );

        let effect = dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::SetupLaunchOption {
                provider: Provider::Terminal,
                option: "install-shell:fish".into(),
            },
            &control,
        );
        assert!(effect.refresh);
        assert_eq!(effect.load_models, Some(Provider::Terminal));
        assert_eq!(
            terminal.calls,
            vec!["suspend", "resume", "suspend", "resume", "suspend", "resume"]
        );
        assert_eq!(
            control.calls.lock().unwrap().as_slice(),
            [
                "authenticate:Claude",
                "setup:GitHub Copilot",
                "setup-option:Terminal:install-shell:fish"
            ]
        );
    }

    #[test]
    fn action_dispatch_routes_every_non_open_operation_and_refreshes_mutations() {
        let mut app = app();
        let mut terminal = FakeTerminal::default();
        let control = FakeControl::default();

        assert!(!handle_action(
            &mut terminal,
            &mut app,
            AppAction::Inspect {
                session_id: "worker".into()
            },
            &control
        ));
        assert_eq!(app.selected_detail(), Some("detail for worker"));

        let actions = vec![
            AppAction::Launch {
                provider: Provider::Claude,
                model: None,
                prompt: "build".into(),
                cwd: None,
                host: None,
            },
            AppAction::Reply {
                session_id: "worker".into(),
                prompt: "continue".into(),
            },
            AppAction::ResolveApproval {
                session_id: "worker".into(),
                accept: true,
            },
            AppAction::RespondInput {
                session_id: "worker".into(),
                answer: "choice".into(),
            },
            AppAction::Interrupt {
                session_id: "worker".into(),
            },
            AppAction::Archive {
                session_id: "worker".into(),
            },
            AppAction::Delete {
                session_ids: vec!["worker".into()],
            },
        ];
        for action in actions {
            assert!(handle_action(&mut terminal, &mut app, action, &control));
        }

        assert_eq!(
            *control.calls.lock().unwrap(),
            vec![
                "inspect:worker",
                "launch:build",
                "reply:worker:continue",
                "approval:worker:true",
                "inspect:worker",
                "input:worker:choice",
                "inspect:worker",
                "interrupt:worker",
                "archive:worker",
                "delete:worker",
            ]
        );
        assert_eq!(app.notice.as_deref(), Some("deleted 1 managed session"));
    }

    #[test]
    fn launch_effect_carries_exact_provider_hint_for_post_launch_selection() {
        let mut app = app();
        let mut terminal = FakeTerminal::default();
        let control = FakeControl {
            launch_hint: Some("provider-id"),
            ..FakeControl::default()
        };

        let effect = dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::Launch {
                provider: Provider::Pi,
                model: Some("openai/gpt-5".into()),
                prompt: "build".into(),
                cwd: None,
                host: None,
            },
            &control,
        );

        assert!(effect.refresh);
        let pending = effect.pending_launch.expect("launch hint");
        assert_eq!(pending.provider, Provider::Pi);
        assert_eq!(pending.provider_session_id, "provider-id");
        assert_eq!(*control.calls.lock().unwrap(), vec!["launch:build"]);
    }

    fn read_split(bytes: &[Event]) -> Vec<Event> {
        let mut source: VecDeque<Event> = bytes.iter().cloned().collect();
        let mut reader = MetaArrowReader::default();
        let mut events = Vec::new();
        while !source.is_empty() || !reader.pending.is_empty() {
            let remaining = std::cell::RefCell::new(&mut source);
            events.push(
                reader
                    .read_with(
                        || Ok(remaining.borrow_mut().pop_front().unwrap()),
                        |_| Ok(!remaining.borrow().is_empty()),
                    )
                    .unwrap(),
            );
        }
        events
    }

    #[test]
    fn meta_prefixed_arrows_become_option_arrows() {
        let char_key = |character| Event::Key(key(KeyCode::Char(character)));
        let escape = Event::Key(key(KeyCode::Esc));
        assert_eq!(
            read_split(&[escape.clone(), char_key('['), char_key('A')]),
            [Event::Key(modified_key(KeyCode::Up, KeyModifiers::ALT))]
        );
        assert_eq!(
            read_split(&[escape.clone(), char_key('O'), char_key('B')]),
            [Event::Key(modified_key(KeyCode::Down, KeyModifiers::ALT))]
        );
        assert_eq!(
            read_split(&[escape.clone(), char_key('['), char_key('x')]),
            [escape.clone(), char_key('['), char_key('x')]
        );
        assert_eq!(
            read_split(&[escape.clone(), char_key('q')]),
            [escape.clone(), char_key('q')]
        );
        assert_eq!(read_split(&[escape.clone()]), [escape]);
    }

    #[test]
    fn option_arrows_move_the_selected_session_on_the_dashboard() {
        let mut app = app();
        let mut second = app.snapshot.sessions[0].clone();
        second.id = "second".into();
        second.name = "second".into();
        second.started_at = Some(std::time::SystemTime::UNIX_EPOCH);
        app.snapshot.sessions.push(second);
        app.replace_snapshot(app.snapshot.clone());
        app.set_view_mode(crate::app::ViewMode::Directory);
        app.selection = Some(SelectionKey::Session("second".into()));

        assert!(matches!(
            handle_key(&mut app, modified_key(KeyCode::Down, KeyModifiers::ALT)),
            AppAction::SetSortKeys { paused: false, .. }
        ));
        assert!(matches!(
            handle_key(&mut app, modified_key(KeyCode::Up, KeyModifiers::ALT)),
            AppAction::SetSortKeys { paused: false, .. }
        ));
        assert_eq!(app.selection, Some(SelectionKey::Session("second".into())));
    }

    #[test]
    fn slow_launch_job_does_not_block_keyboard_state_changes() {
        let (sender, receiver) = mpsc::channel();
        schedule_launch_job(
            LaunchJob {
                sequence: 7,
                provider: Provider::Pi,
                model: None,
                prompt: "build".into(),
                cwd: None,
                host: None,
                known_session_ids: BTreeSet::from(["pi:host:old".into()]),
                selection_at_launch: None,
            },
            sender,
            || {
                thread::sleep(Duration::from_millis(100));
                Ok(ControlOutcome {
                    message: "launched".into(),
                    provider_session_hint: Some("pi-id".into()),
                })
            },
        );

        assert!(receiver.recv_timeout(Duration::from_millis(10)).is_err());
        let mut app = app();
        assert_eq!(
            handle_key(&mut app, key(KeyCode::Char('x'))),
            AppAction::None
        );
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "x");

        let completed = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
        assert_eq!(completed.sequence, 7);
        assert_eq!(completed.provider, Provider::Pi);
        assert_eq!(completed.prompt, "build");
        assert_eq!(
            completed.known_session_ids,
            BTreeSet::from(["pi:host:old".into()])
        );
        assert_eq!(
            completed.result.unwrap().provider_session_hint.as_deref(),
            Some("pi-id")
        );
    }

    #[test]
    fn pending_launch_selection_requires_both_provider_and_provider_session_id() {
        let mut app = app();
        let mut claude = app.snapshot.sessions[0].clone();
        claude.provider = Provider::Claude;
        claude.provider_session_id = "same".into();
        let mut pi = claude.clone();
        pi.id = "pi:host:same".into();
        pi.provider = Provider::Pi;
        app.replace_snapshot(SessionSnapshot {
            sessions: vec![claude, pi],
            warnings: Vec::new(),
        });
        let pending = PendingLaunch {
            provider: Provider::Pi,
            provider_session_id: "same".into(),
            known_session_ids: BTreeSet::new(),
            deadline: Instant::now() + Duration::from_secs(1),
            selection_at_launch: None,
        };

        assert!(select_pending_launch(&mut app, Some(&pending)).is_some());
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("pi:host:same".into()))
        );
        let missing = PendingLaunch {
            provider: Provider::Codex,
            ..pending
        };
        assert!(select_pending_launch(&mut app, Some(&missing)).is_none());
    }

    #[test]
    fn pending_launch_selects_the_only_new_provider_row_when_native_id_changes() {
        let mut app = app();
        let mut old = app.snapshot.sessions[0].clone();
        old.id = "muse:host:old".into();
        old.provider_session_id = "old".into();
        old.provider = Provider::MuseCode;
        let mut launched = old.clone();
        launched.id = "muse:host:final".into();
        launched.provider_session_id = "final".into();
        app.replace_snapshot(SessionSnapshot {
            sessions: vec![old, launched],
            warnings: Vec::new(),
        });
        let pending = PendingLaunch {
            provider: Provider::MuseCode,
            provider_session_id: "provisional".into(),
            known_session_ids: BTreeSet::from(["muse:host:old".into()]),
            deadline: Instant::now() + Duration::from_secs(1),
            selection_at_launch: None,
        };

        assert_eq!(
            select_pending_launch(&mut app, Some(&pending)).as_deref(),
            Some("muse:host:final")
        );
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("muse:host:final".into()))
        );

        let mut second = app.snapshot.sessions[1].clone();
        second.id = "muse:host:another".into();
        second.provider_session_id = "another".into();
        app.snapshot.sessions.push(second);
        app.replace_snapshot(app.snapshot.clone());
        assert!(select_pending_launch(&mut app, Some(&pending)).is_none());
    }

    #[test]
    fn a_launched_row_does_not_take_the_cursor_after_the_user_moved_it() {
        let mut app = app();
        let mut launched = app.snapshot.sessions[0].clone();
        launched.id = "pi:host:new".into();
        launched.provider_session_id = "new".into();
        launched.provider = Provider::Pi;
        let mut sessions = app.snapshot.sessions.clone();
        sessions.push(launched);
        app.replace_snapshot(SessionSnapshot {
            sessions,
            warnings: Vec::new(),
        });
        let at_launch = Some(SelectionKey::Session("elsewhere".into()));
        let pending = PendingLaunch {
            provider: Provider::Pi,
            provider_session_id: "new".into(),
            known_session_ids: BTreeSet::new(),
            deadline: Instant::now() + Duration::from_secs(1),
            selection_at_launch: Some(at_launch),
        };
        let moved_to = Some(SelectionKey::Session(app.snapshot.sessions[0].id.clone()));
        app.selection = moved_to.clone();

        assert_eq!(
            select_pending_launch(&mut app, Some(&pending)).as_deref(),
            Some("pi:host:new"),
            "the launch is resolved"
        );
        assert_eq!(
            app.selection, moved_to,
            "the cursor stays where the user put it"
        );

        app.selection = Some(SelectionKey::Session("elsewhere".into()));
        select_pending_launch(&mut app, Some(&pending));
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("pi:host:new".into()))
        );
    }

    #[test]
    fn pending_launch_refresh_temporarily_queries_hidden_result_classes() {
        let request = DiscoveryRequest::default();
        let pending = PendingLaunch {
            provider: Provider::Codex,
            provider_session_id: "exact".into(),
            known_session_ids: BTreeSet::new(),
            deadline: Instant::now() + Duration::from_secs(1),
            selection_at_launch: None,
        };

        let regular = discovery_request_for_pending_launch(&request, None);
        let resolving = discovery_request_for_pending_launch(&request, Some(&pending));

        assert!(!regular.include_completed);
        assert!(!regular.include_interactive);
        assert!(resolving.include_completed);
        assert!(resolving.include_interactive);
        assert_eq!(resolving.include_external, request.include_external);
    }

    #[test]
    fn completed_and_model_actions_are_returned_as_nonblocking_loop_effects() {
        let mut app = app();
        let mut terminal = FakeTerminal::default();
        let control = FakeControl::default();
        let completed = dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::SetCompletedVisibility {
                include_completed: true,
            },
            &control,
        );
        assert!(completed.refresh);
        assert_eq!(completed.completed_visibility, Some(true));

        let models = dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::LoadModels {
                provider: Provider::OpenCode,
            },
            &control,
        );
        assert!(!models.refresh);
        assert_eq!(models.load_models, Some(Provider::OpenCode));
        assert!(control.calls.lock().unwrap().is_empty());

        let hide = dispatch_action(
            &mut terminal,
            &mut app,
            AppAction::Hide {
                session_ids: vec!["worker".into()],
            },
            &control,
        );
        assert_eq!(hide.hide_session_ids, vec!["worker"]);
        assert!(!hide.refresh);
    }

    #[test]
    fn local_hide_is_persisted_and_removes_the_row_without_provider_calls() {
        let directory = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
                .unwrap();
        }
        let hidden = HiddenSessions::load(directory.path().join("hidden.json")).unwrap();
        let mut app = app();

        assert_eq!(
            hide_sessions_from_app(&mut app, &hidden, &["worker".into()]).unwrap(),
            1
        );
        assert!(app.snapshot.sessions.is_empty());
        assert!(hidden.contains("worker"));
        assert!(HiddenSessions::load(directory.path().join("hidden.json"))
            .unwrap()
            .contains("worker"));
    }

    #[test]
    fn undo_hide_reveals_the_last_hide_and_then_has_nothing_left() {
        let directory = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
                .unwrap();
        }
        let hidden = HiddenSessions::load(directory.path().join("hidden.json")).unwrap();
        let mut app = app();
        hide_sessions_from_app(&mut app, &hidden, &["worker".into()]).unwrap();
        let mut history = vec![HiddenUndo {
            at: Instant::now(),
            ids: vec!["worker".to_string()],
        }];

        assert_eq!(
            undo_last_hide(&hidden, &mut history).unwrap(),
            Some(vec!["worker".to_string()])
        );
        assert!(!hidden.contains("worker"));
        assert_eq!(undo_last_hide(&hidden, &mut history).unwrap(), None);
    }

    #[test]
    fn cmd_z_and_ctrl_z_undo_a_hide_only_on_the_list() {
        let mut dashboard = app();
        assert_eq!(
            handle_key(&mut dashboard, control_key('z')),
            AppAction::UndoHide
        );
        assert_eq!(
            handle_key(
                &mut dashboard,
                modified_key(KeyCode::Char('z'), KeyModifiers::SUPER)
            ),
            AppAction::UndoHide
        );
        dashboard.start_filter();
        assert_eq!(
            handle_key(&mut dashboard, control_key('z')),
            AppAction::None
        );
    }

    #[test]
    fn refresh_queue_carries_the_latest_discovery_request() {
        let (sender, receiver) = mpsc::sync_channel(1);
        let mut in_flight = false;
        let mut request = DiscoveryRequest {
            include_completed: false,
            include_interactive: false,
            cwd: None,
            ..DiscoveryRequest::default()
        };
        schedule_refresh(&sender, &request, &mut in_flight).unwrap();
        assert!(!receiver.recv().unwrap().include_completed);

        in_flight = false;
        request.include_completed = true;
        schedule_refresh(&sender, &request, &mut in_flight).unwrap();
        assert!(receiver.recv().unwrap().include_completed);
        assert!(in_flight);
    }

    #[test]
    fn action_dispatch_rejects_every_stale_session_id_without_side_effects() {
        let actions = vec![
            AppAction::Inspect {
                session_id: "gone".into(),
            },
            AppAction::Open {
                session_id: "gone".into(),
            },
            AppAction::Reply {
                session_id: "gone".into(),
                prompt: "x".into(),
            },
            AppAction::ResolveApproval {
                session_id: "gone".into(),
                accept: false,
            },
            AppAction::RespondInput {
                session_id: "gone".into(),
                answer: "x".into(),
            },
            AppAction::Interrupt {
                session_id: "gone".into(),
            },
            AppAction::Archive {
                session_id: "gone".into(),
            },
            AppAction::Delete {
                session_ids: vec!["worker".into(), "gone".into()],
            },
        ];
        for action in actions {
            let mut app = app();
            let mut terminal = FakeTerminal::default();
            let control = FakeControl::default();
            assert!(!handle_action(&mut terminal, &mut app, action, &control));
            assert!(app
                .notice
                .as_deref()
                .unwrap()
                .contains("disappeared during refresh"));
            assert!(terminal.calls.is_empty());
            assert!(control.calls.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn provider_refusals_are_reported_for_every_mutating_action() {
        let cases = vec![
            (
                "launch",
                AppAction::Launch {
                    provider: Provider::Claude,
                    model: None,
                    prompt: "x".into(),
                    cwd: None,
                    host: None,
                },
                "launch failed",
            ),
            (
                "reply",
                AppAction::Reply {
                    session_id: "worker".into(),
                    prompt: "x".into(),
                },
                "reply refused",
            ),
            (
                "approval",
                AppAction::ResolveApproval {
                    session_id: "worker".into(),
                    accept: false,
                },
                "approval response refused",
            ),
            (
                "input",
                AppAction::RespondInput {
                    session_id: "worker".into(),
                    answer: "x".into(),
                },
                "input response refused",
            ),
            (
                "interrupt",
                AppAction::Interrupt {
                    session_id: "worker".into(),
                },
                "stop refused",
            ),
            (
                "archive",
                AppAction::Archive {
                    session_id: "worker".into(),
                },
                "archive refused",
            ),
        ];
        for (operation, action, expected) in cases {
            let mut app = app();
            let mut terminal = FakeTerminal::default();
            let control = FakeControl {
                calls: Mutex::default(),
                fail_on: Some(operation),
                launch_hint: None,
                ..FakeControl::default()
            };
            assert!(handle_action(&mut terminal, &mut app, action, &control));
            assert!(app.notice.as_deref().unwrap().contains(expected));
        }
    }

    #[test]
    fn inspect_failure_is_non_refreshing_and_does_not_replace_detail() {
        let mut app = app();
        app.set_detail("worker".into(), "old detail".into());
        let mut terminal = FakeTerminal::default();
        let control = FakeControl {
            calls: Mutex::default(),
            fail_on: Some("inspect"),
            launch_hint: None,
            ..FakeControl::default()
        };

        assert!(!handle_action(
            &mut terminal,
            &mut app,
            AppAction::Inspect {
                session_id: "worker".into()
            },
            &control
        ));
        assert_eq!(app.selected_detail(), Some("old detail"));
        assert!(app.notice.as_deref().unwrap().contains("inspect failed"));
    }

    #[test]
    fn open_suspends_and_always_attempts_resume_before_reporting_outcome() {
        let action = AppAction::Open {
            session_id: "worker".into(),
        };
        let mut first_app = app();
        let mut terminal = FakeTerminal::default();
        let control = FakeControl::default();
        assert!(handle_action(
            &mut terminal,
            &mut first_app,
            action.clone(),
            &control
        ));
        assert_eq!(terminal.calls, vec!["suspend", "resume"]);
        assert_eq!(first_app.notice.as_deref(), Some("open ok"));

        let mut failed_open_app = app();
        let mut terminal = FakeTerminal::default();
        let control = FakeControl {
            calls: Mutex::default(),
            fail_on: Some("open"),
            launch_hint: None,
            ..FakeControl::default()
        };
        assert!(handle_action(
            &mut terminal,
            &mut failed_open_app,
            action.clone(),
            &control
        ));
        assert_eq!(terminal.calls, vec!["suspend", "resume"]);
        assert!(failed_open_app
            .notice
            .as_deref()
            .unwrap()
            .contains("failed to open session"));

        let mut failed_suspend_app = app();
        let mut terminal = FakeTerminal {
            suspend_error: true,
            ..FakeTerminal::default()
        };
        let control = FakeControl::default();
        assert!(!handle_action(
            &mut terminal,
            &mut failed_suspend_app,
            action.clone(),
            &control
        ));
        assert_eq!(terminal.calls, vec!["suspend"]);
        assert!(control.calls.lock().unwrap().is_empty());
        assert!(failed_suspend_app
            .notice
            .as_deref()
            .unwrap()
            .contains("failed to suspend"));

        let mut failed_resume_app = app();
        let mut terminal = FakeTerminal {
            resume_error: true,
            ..FakeTerminal::default()
        };
        let control = FakeControl::default();
        assert!(handle_action(
            &mut terminal,
            &mut failed_resume_app,
            action,
            &control
        ));
        assert!(failed_resume_app
            .notice
            .as_deref()
            .unwrap()
            .contains("failed to restore"));
    }

    #[test]
    fn bulk_delete_stops_on_first_refusal_and_reports_exact_session() {
        let mut second = app().snapshot.sessions.remove(0);
        second.id = "second".into();
        second.name = "second-name".into();
        let mut app = app();
        app.snapshot.sessions.push(second);
        let mut terminal = FakeTerminal::default();
        let control = FakeControl {
            calls: Mutex::default(),
            fail_on: Some("delete"),
            launch_hint: None,
            ..FakeControl::default()
        };

        assert!(handle_action(
            &mut terminal,
            &mut app,
            AppAction::Delete {
                session_ids: vec!["worker".into(), "second".into()]
            },
            &control
        ));
        assert!(app.notice.as_deref().unwrap().contains("worker"));
        assert_eq!(*control.calls.lock().unwrap(), vec!["delete:worker"]);
    }
}
