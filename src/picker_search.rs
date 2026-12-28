//! Message-text search for the find-session picker, off the UI thread.
//!
//! The dashboard never waits for SQLite while a key is typed: it asks this
//! worker for the newest query, keeps showing the previous answer, and swaps
//! in the new one when it arrives.
//!
//! A key is answered in three ways, fastest first:
//! 1. from the rows of an earlier answer that cannot have missed anything the
//!    longer needle wants (typing "archiv" then "archivl"): no SQL at all;
//! 2. from SQLite, the newest couple of hundred matching rows, stopping as
//!    soon as they fill the picker;
//! 3. once no key has come for a moment, the full depth, which replaces the
//!    fast answer as a refinement the dashboard applies only when that
//!    cannot move rows under the user's cursor.
//!
//! A new key interrupts whatever is running, through SQLite's interrupt and
//! the generation counter, so typing never queues behind a slow scan.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::history_index::{
    narrowing, CachedRow, Continuation, HistoryIndex, Narrowing, PreparedRanker, SearchHit,
    Searcher, TypoLookup,
};

pub type Matches = BTreeMap<String, SearchHit>;

/// The first SQL answer needs at least this many rows...
const FAST_ROWS: usize = 75;
/// A first page never waits to collect ten distinct sessions in common text.
#[cfg(test)]
const FAST_SESSIONS: usize = 10;
const FAST_MAX_ROWS: i64 = 300;
// Only probe the first few distinct, ranked file roots for a preview. The
// regular FAST answer still hydrates its entire result after the fetch.
const PREVIEW_FILE_PROBES: usize = 4;
/// Rows of the full-depth answer.
const DEEP_ROWS: i64 = 3000;
/// Send the fast answer first, then refine as soon as the request queue is
/// empty. New generations still interrupt full-depth work.
const DEEP_AFTER_IDLE: Duration = Duration::ZERO;
/// A search with a typo in it is looked for once typing has paused this long.
/// An answer with no session at all does not wait: the picker would show
/// "Searching…" meanwhile.
const TYPO_AFTER_IDLE: Duration = Duration::from_millis(150);
/// Earlier answers kept per index, to narrow from.
const CACHE_ENTRIES: usize = 4;

/// Words (and their prefixes) run once after the file is read, to pull the
/// pages typing will touch into SQLite's cache.
const PRIMING_WORDS: usize = 200;
const PRIMING_ROWS: i64 = 1;
const PRIMING_TIME: Duration = Duration::from_secs(3);
const PRIMING_COMMON: [&str; 6] = ["the", "ing", "ion", "ent", "error", "session"];
/// Index files larger than this are not read ahead (the old, unrebuilt one).
const WARM_MAX_BYTES: u64 = 3 << 30;
const WARM_CHUNK: usize = 8 << 20;
const WARM_MAX_TIME: Duration = Duration::from_secs(20);
/// A warm-up is not repeated sooner than this.
const WARM_EVERY: Duration = Duration::from_secs(120);

#[derive(Clone)]
struct Request {
    generation: u64,
    requested_at: Instant,
    retries: u8,
    needle: String,
    indices: Vec<HistoryIndex>,
    /// The index text changed since the last request: earlier rows are stale.
    cache_epoch: u64,
    eligible: Option<Arc<HashSet<String>>>,
}

/// A finished answer that may miss sessions: a typo in the needle, or its
/// words spread over several messages.
struct TypoJob {
    request: Request,
    base: Matches,
    lookup: Option<TypoLookup>,
}

impl TypoJob {
    fn after(request: &Request, base: &Matches) -> Option<Self> {
        let lookup = HistoryIndex::typo_lookup(base, &request.needle);
        (lookup.is_some() || HistoryIndex::spans_messages(&request.needle)).then(|| Self {
            request: request.clone(),
            base: base.clone(),
            lookup,
        })
    }

    fn wait(&self) -> Duration {
        if self.base.is_empty() {
            Duration::ZERO
        } else {
            TYPO_AFTER_IDLE.saturating_sub(self.request.requested_at.elapsed())
        }
    }
}

enum Message {
    Search(Request),
    Prime {
        generation: u64,
        indices: Vec<HistoryIndex>,
    },
}

/// An answer to `needle`.
#[derive(Debug)]
pub struct Done {
    pub generation: u64,
    pub needle: String,
    pub matches: Matches,
    /// Current-query file metadata for actual FAST roots only. Provisional:
    /// neither these rows nor an empty payload close inventory authority.
    pub metadata: Vec<crate::control::RestorableSession>,
    pub elapsed: Duration,
    /// Nothing more will follow for this needle.
    pub complete: bool,
    /// The full-depth answer that follows a fast one. It may rank sessions
    /// the fast answer did not have above ones it did, so the dashboard
    /// applies it only where that cannot move rows under the cursor.
    pub refinement: bool,
    /// A failed provider is never a successful empty complete answer.
    pub error: Option<String>,
}

type Interrupts = Arc<Mutex<Vec<Arc<rusqlite::InterruptHandle>>>>;

struct Inventory {
    key: (u64, crate::work_view::Scope),
    ids: Arc<HashSet<String>>,
}

pub struct PickerSearch {
    requests: Option<Sender<Message>>,
    results: Receiver<Done>,
    latest: Arc<AtomicU64>,
    interrupted: Arc<AtomicBool>,
    interrupts: Interrupts,
    stop: Arc<AtomicBool>,
    warming: Arc<AtomicBool>,
    last_warm: Option<Instant>,
    has_searched: bool,
    requested: Option<String>,
    /// The needle whose complete answer has arrived.
    finished: Option<String>,
    cache_epoch: u64,
    worker: Option<JoinHandle<()>>,
    inventory: Option<Inventory>,
    /// The needle whose empty answer a typo may explain; the worker sends the
    /// typo answer next, so the picker says "Searching…", not "No sessions".
    typo_wait: Option<String>,
}

impl PickerSearch {
    pub fn start() -> Self {
        let (request_tx, request_rx) = channel::<Message>();
        let (done_tx, done_rx) = channel::<Done>();
        let latest = Arc::new(AtomicU64::new(0));
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts: Interrupts = Arc::new(Mutex::new(Vec::new()));
        let worker = {
            let latest = latest.clone();
            let interrupted = interrupted.clone();
            let interrupts = interrupts.clone();
            std::thread::Builder::new()
                .name("picker-search".into())
                .spawn(move || run(request_rx, done_tx, latest, interrupted, interrupts))
                .ok()
        };
        Self {
            requests: Some(request_tx),
            results: done_rx,
            latest,
            interrupted,
            interrupts,
            stop: Arc::new(AtomicBool::new(false)),
            warming: Arc::new(AtomicBool::new(false)),
            last_warm: None,
            has_searched: false,
            requested: None,
            finished: None,
            cache_epoch: 0,
            worker,
            inventory: None,
            typo_wait: None,
        }
    }

    /// Ask for `needle` (once; repeats are ignored). Whatever is running
    /// stops at once.
    pub fn request(&mut self, needle: &str, indices: &[HistoryIndex]) {
        if self.requested.as_deref() == Some(needle) {
            return;
        }
        self.has_searched = true;
        crate::history_index::note_interactive_search();
        let generation = self.latest.fetch_add(1, Ordering::SeqCst) + 1;
        self.interrupt_running();
        self.requested = Some(needle.to_owned());
        self.finished = None;
        self.typo_wait = None;
        if let Some(requests) = &self.requests {
            let _ = requests.send(Message::Search(Request {
                generation,
                requested_at: Instant::now(),
                retries: 0,
                needle: needle.to_owned(),
                indices: indices.to_vec(),
                cache_epoch: self.cache_epoch,
                eligible: self
                    .inventory
                    .as_ref()
                    .map(|inventory| inventory.ids.clone()),
            }));
        }
    }

    /// Snapshot IDs used only to stop/stream the fast stage. Candidate SQL and
    /// cached rows always cover the global per-predicate budget, not this scope.
    /// Appending same-scope IDs cannot invalidate a running or complete answer.
    pub fn set_inventory(
        &mut self,
        key: (u64, crate::work_view::Scope),
        build: impl FnOnce() -> HashSet<String>,
    ) {
        if self.inventory.as_ref().map(|inventory| inventory.key) == Some(key) {
            return;
        }
        let ids = build();
        let append_only = self
            .inventory
            .as_ref()
            .is_some_and(|previous| previous.key.1 == key.1 && previous.ids.is_subset(&ids));
        self.inventory = Some(Inventory {
            key,
            ids: Arc::new(ids),
        });
        if !append_only {
            self.cancel();
        }
    }

    /// Wake a query that is already running, on every connection, so it
    /// ends instead of finishing a scan nobody wants.
    fn interrupt_running(&self) {
        self.interrupted.store(true, Ordering::SeqCst);
        if let Ok(handles) = self.interrupts.lock() {
            for handle in handles.iter() {
                handle.interrupt();
            }
        }
    }

    /// Forget what was requested, so the same text can be searched again
    /// (after the index changed).
    pub fn forget(&mut self) {
        self.cancel();
        self.cache_epoch += 1;
    }

    /// Supersede queued and running answers, including a same-text request.
    pub fn cancel(&mut self) {
        self.latest.fetch_add(1, Ordering::SeqCst);
        self.interrupt_running();
        self.requested = None;
        self.finished = None;
        self.typo_wait = None;
    }

    pub fn accepts(&self, done: &Done) -> bool {
        done.generation == self.latest.load(Ordering::SeqCst)
            && self.requested.as_deref() == Some(done.needle.as_str())
    }

    pub fn generation(&self) -> u64 {
        self.latest.load(Ordering::SeqCst)
    }

    pub fn requested(&self) -> Option<&str> {
        self.requested.as_deref()
    }

    pub fn is_pending(&self, completed: Option<&str>) -> bool {
        self.requested.is_some() && self.requested.as_deref() != completed
    }

    /// Whether the requested search has not delivered its complete answer,
    /// so the dashboard keeps polling for it.
    pub fn awaiting_final(&self) -> bool {
        self.requested.is_some()
            && (self.requested != self.finished || self.typo_wait == self.requested)
    }

    /// The answers that arrived since the last call, oldest first, for the
    /// needle that is still wanted.
    pub fn poll(&mut self) -> Vec<Done> {
        let mut answers = Vec::new();
        while let Ok(done) = self.results.try_recv() {
            if !self.accepts(&done) {
                continue;
            }
            if done.complete || done.error.is_some() {
                self.finished = Some(done.needle.clone());
            }
            if done.complete && done.error.is_none() {
                if self.typo_wait.as_deref() == Some(done.needle.as_str()) {
                    self.typo_wait = None;
                } else if done.matches.is_empty()
                    && (HistoryIndex::needs_typo_rescue(&done.matches, &done.needle)
                        || HistoryIndex::spans_messages(&done.needle))
                {
                    self.typo_wait = Some(done.needle.clone());
                }
            }
            answers.push(done);
        }
        answers
    }

    /// Read the index files ahead into the OS page cache, then run a few
    /// likely searches to fill SQLite's own cache, so the first keystrokes
    /// after a long idle do not wait on the disk. Low priority and bounded;
    /// a key typed in the meantime ends it.
    pub fn warm(&mut self, indices: &[HistoryIndex]) {
        self.warm_paths(
            indices,
            indices
                .iter()
                .filter(|index| index.uses_v2())
                .map(HistoryIndex::path),
        );
    }

    /// Use paths already resolved by the index worker, without probing the UI filesystem.
    pub(crate) fn warm_paths<'a>(
        &mut self,
        indices: &[HistoryIndex],
        paths: impl Iterator<Item = &'a Path>,
    ) {
        if self.has_searched
            || self.warming.load(Ordering::SeqCst)
            || self
                .last_warm
                .is_some_and(|last| last.elapsed() < WARM_EVERY)
        {
            return;
        }
        let paths: Vec<PathBuf> = paths.map(Path::to_path_buf).collect();
        if paths.is_empty() {
            return;
        }
        self.last_warm = Some(Instant::now());
        self.warming.store(true, Ordering::SeqCst);
        let stop = self.stop.clone();
        let warming = self.warming.clone();
        let requests = self.requests.clone();
        let indices = indices.to_vec();
        let latest = self.latest.clone();
        // Capture BEFORE any read. A query arriving during read-ahead must
        // cancel this work, never relabel it as warming for the newer query.
        let generation = latest.load(Ordering::SeqCst);
        let spawned = std::thread::Builder::new()
            .name("picker-warm".into())
            .spawn(move || {
                crate::history_index::lower_worker_priority();
                let started = Instant::now();
                let mut bytes = 0u64;
                let cancelled = || warm_cancelled(&stop, &latest, generation);
                for path in &paths {
                    if cancelled() {
                        break;
                    }
                    bytes += read_ahead(path, &cancelled, started);
                }
                crate::perf!(
                    "picker-search",
                    "read ahead {} MB in {:?}",
                    bytes >> 20,
                    started.elapsed()
                );
                if let Some(requests) = requests {
                    queue_prime_if_current(&requests, generation, indices, &stop, &latest);
                }
                warming.store(false, Ordering::SeqCst);
            });
        if spawned.is_err() {
            self.warming.store(false, Ordering::SeqCst);
        }
    }
}

fn queue_prime_if_current(
    requests: &Sender<Message>,
    generation: u64,
    indices: Vec<HistoryIndex>,
    stop: &AtomicBool,
    latest: &AtomicU64,
) {
    if !warm_cancelled(stop, latest, generation) {
        let _ = requests.send(Message::Prime {
            generation,
            indices,
        });
    }
}

fn warm_cancelled(stop: &AtomicBool, latest: &AtomicU64, generation: u64) -> bool {
    stop.load(Ordering::SeqCst) || generation != latest.load(Ordering::SeqCst)
}

/// Read at most one chunk between cancellation checks. A foreground request
/// permanently invalidates the generation captured before warming started.
fn read_ahead(path: &std::path::Path, cancelled: &dyn Fn() -> bool, started: Instant) -> u64 {
    if cancelled() {
        return 0;
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return 0;
    };
    if file
        .metadata()
        .map_or(true, |meta| meta.len() > WARM_MAX_BYTES)
    {
        return 0;
    }
    let mut buffer = vec![0u8; WARM_CHUNK];
    let mut total = 0u64;
    while !cancelled() && started.elapsed() < WARM_MAX_TIME {
        match file.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(read) => total += read as u64,
        }
    }
    total
}

impl std::fmt::Debug for PickerSearch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PickerSearch")
            .field("requested", &self.requested)
            .finish()
    }
}

impl Drop for PickerSearch {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.interrupt_running();
        self.requests = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

/// Rows an answer was ranked from, to narrow later answers from.
struct CacheEntry {
    /// ASCII-lowercase, trimmed.
    needle: String,
    rows: Arc<Vec<CachedRow>>,
    /// `rows` hold every document the needle's candidate queries match.
    complete: bool,
    continuation: Option<Continuation>,
}

struct IndexState {
    searcher: Searcher,
    caches: Vec<CacheEntry>,
    #[cfg(test)]
    before_answer: Option<(Sender<()>, Receiver<()>)>,
}

type States = HashMap<PathBuf, IndexState>;

/// An index's answer, and whether reading deeper cannot add to it.
struct IndexAnswer {
    matches: Matches,
    exact: bool,
    metadata: Vec<crate::control::RestorableSession>,
}

enum ProviderEvent {
    Preview(IndexAnswer),
    Finished(anyhow::Result<Option<IndexAnswer>>),
}

/// Registry ownership follows live states, never historical connections. Only
/// the coordinator mutates States; rebuilding under this mutex cannot remove a
/// replacement reader because some stale handle is later dropped.
fn sync_interrupts(states: &States, interrupts: &Interrupts) {
    if let Ok(mut handles) = interrupts.lock() {
        *handles = states
            .values()
            .map(|state| state.searcher.interrupt_handle())
            .collect();
    }
}

fn clear_states(states: &mut States, interrupts: &Interrupts) {
    states.clear();
    sync_interrupts(states, interrupts);
}

/// The connection to an index's current file, opened on first use.
fn state_for<'a>(
    states: &'a mut States,
    index: &HistoryIndex,
    interrupted: &Arc<AtomicBool>,
    interrupts: &Interrupts,
) -> anyhow::Result<&'a mut IndexState> {
    let key = index.path().to_path_buf();
    if states
        .get(&key)
        .is_some_and(|state| !state.searcher.is_usable())
    {
        states.remove(&key);
        sync_interrupts(states, interrupts);
    }
    if !states.contains_key(&key) {
        match index.open_searcher(interrupted.clone()) {
            Ok(searcher) => {
                states.insert(
                    key.clone(),
                    IndexState {
                        searcher,
                        caches: Vec::new(),
                        #[cfg(test)]
                        before_answer: None,
                    },
                );
                sync_interrupts(states, interrupts);
            }
            Err(error) => {
                crate::perf!("history-search", "open failed: {error:#}");
                return Err(error);
            }
        }
    }
    Ok(states.get_mut(&key).unwrap())
}

fn rank_rows(
    index: &HistoryIndex,
    rows: &[CachedRow],
    ranker: &PreparedRanker<'_>,
    stale: &dyn Fn() -> bool,
) -> Option<(Matches, BTreeMap<String, i64>)> {
    let mut best = Matches::new();
    let mut locators = BTreeMap::new();
    for (position, row) in rows.iter().enumerate() {
        if position % 256 == 255 && stale() {
            return None;
        }
        rank_fast_row(index, &mut best, &mut locators, row, ranker);
    }
    Some((best, locators))
}

fn rank_fast_row(
    index: &HistoryIndex,
    best: &mut Matches,
    locators: &mut BTreeMap<String, i64>,
    row: &CachedRow,
    ranker: &PreparedRanker<'_>,
) -> bool {
    let previous = best.len();
    index.rank_prepared_row(best, row, ranker);
    let added = best.len() > previous;
    if added && index.is_file_index() {
        // Capture the primary-key locator during the existing rank pass.
        // No second candidate/corpus walk to hydrate this query's hit roots.
        locators.insert(row.root.clone(), row.id);
    }
    added
}

fn remember(state: &mut IndexState, entry: CacheEntry) {
    state.caches.retain(|known| known.needle != entry.needle);
    state.caches.push(entry);
    if state.caches.len() > CACHE_ENTRIES {
        state.caches.remove(0);
    }
}

fn fast_metadata(
    index: &HistoryIndex,
    searcher: &Searcher,
    matches: &Matches,
    locators: &BTreeMap<String, i64>,
    stale: &(dyn Fn() -> bool + Sync),
) -> Option<Vec<crate::control::RestorableSession>> {
    if stale() {
        return None;
    }
    if !index.is_file_index() || matches.is_empty() {
        return Some(Vec::new());
    }
    let started = Instant::now();
    let hits: Vec<_> = locators
        .iter()
        .map(|(root, document)| (root.as_str(), *document))
        .collect();
    let metadata = match index.file_hit_sessions_on(searcher, &hits, stale) {
        Ok(Some(metadata)) => metadata,
        Ok(None) => return None,
        Err(error) => {
            if stale() {
                return None;
            }
            // Search recall/completion is independent of optional catalog
            // readiness. Existing hidden/fresh inventory remains the fallback.
            crate::perf!("picker-hit-metadata", "unavailable: {error:#}");
            Vec::new()
        }
    };
    crate::perf!(
        "picker-hit-metadata",
        "hits={} probes={} hydrated={} took={:?}",
        matches.len(),
        hits.len(),
        metadata.len(),
        started.elapsed()
    );
    Some(metadata)
}

/// The first answer for one index: from rows already read when they can
/// answer it, else from the newest rows SQLite has.
#[cfg(test)]
fn fast_answer(
    index: &HistoryIndex,
    state: &mut IndexState,
    needle: &str,
    stale: &(dyn Fn() -> bool + Sync),
) -> Result<Option<IndexAnswer>, anyhow::Error> {
    fast_eligible_answer(index, state, needle, stale, None, None)
}

fn has_eligible(matches: &Matches, eligible: Option<&HashSet<String>>) -> bool {
    matches
        .keys()
        .any(|id| eligible.map_or(true, |ids| ids.contains(id)))
}

fn fast_eligible_answer(
    index: &HistoryIndex,
    state: &mut IndexState,
    needle: &str,
    stale: &(dyn Fn() -> bool + Sync),
    eligible: Option<&HashSet<String>>,
    mut preview: Option<&mut dyn FnMut(IndexAnswer)>,
) -> Result<Option<IndexAnswer>, anyhow::Error> {
    let lowered = needle.trim().to_ascii_lowercase();
    let ranker = PreparedRanker::new(&lowered);
    if state.searcher.is_v2() {
        // The smallest set of rows that holds the answer, exactly if possible.
        let best = state
            .caches
            .iter()
            .filter_map(|entry| match narrowing(&entry.needle, &lowered) {
                Narrowing::No => None,
                class => Some((class, entry)),
            })
            .min_by_key(|(class, entry)| (std::cmp::Reverse(*class), entry.rows.len()));
        if let Some((class, entry)) = best {
            let (rows, complete) = (entry.rows.clone(), entry.complete);
            let Some((matches, locators)) = rank_rows(index, &rows, &ranker, stale) else {
                return Ok(None);
            };
            let exact = class == Narrowing::Exact && complete;
            if exact || has_eligible(&matches, eligible) {
                let Some(metadata) =
                    fast_metadata(index, &state.searcher, &matches, &locators, stale)
                else {
                    return Ok(None);
                };
                remember(
                    state,
                    CacheEntry {
                        needle: lowered.clone(),
                        rows,
                        complete: exact,
                        continuation: None,
                    },
                );
                return Ok(Some(IndexAnswer {
                    matches,
                    exact,
                    metadata,
                }));
            }
        }
    }
    let mut best = Matches::new();
    let mut locators = BTreeMap::new();
    let limit = FAST_MAX_ROWS;
    let mut seen = 0usize;
    let mut file_probes = 0;
    let fetched = index.fetch_rows_with_snapshot(
        &state.searcher,
        needle,
        limit,
        stale,
        &mut |row, snapshot| {
            seen += 1;
            let added = rank_fast_row(index, &mut best, &mut locators, row, &ranker);
            if added && seen < FAST_ROWS && preview.is_some() && !stale() {
                let id = if index.is_file_index() {
                    std::borrow::Cow::Borrowed(row.root.as_str())
                } else {
                    std::borrow::Cow::Owned(format!("opencode:host:{}", row.root))
                };
                let known = eligible.map_or(true, |ids| ids.contains(id.as_ref()));
                let metadata =
                    if !known && index.is_file_index() && file_probes < PREVIEW_FILE_PROBES {
                        file_probes += 1;
                        match index.file_hit_sessions_in(snapshot, &[(id.as_ref(), row.id)], stale)
                        {
                            Ok(Some(rows)) => rows,
                            Ok(None) => Vec::new(),
                            // Catalog readiness/shape is optional. Skip further
                            // speculative probes, but keep scanning for known IDs.
                            Err(_) => {
                                file_probes = PREVIEW_FILE_PROBES;
                                Vec::new()
                            }
                        }
                    } else {
                        Vec::new()
                    };
                if (known || !metadata.is_empty()) && !stale() {
                    if let Some(emit) = preview.take() {
                        let hit = best[id.as_ref()].clone();
                        emit(IndexAnswer {
                            matches: Matches::from([(id.into_owned(), hit)]),
                            exact: false,
                            metadata,
                        });
                    }
                }
            }
            seen >= FAST_ROWS && has_eligible(&best, eligible)
        },
    )?;
    let Some(fetched) = fetched else {
        return Ok(None);
    };
    let Some(metadata) = fast_metadata(index, &state.searcher, &best, &locators, stale) else {
        return Ok(None);
    };
    if state.searcher.is_v2() {
        remember(
            state,
            CacheEntry {
                needle: lowered,
                rows: Arc::new(fetched.rows),
                complete: fetched.complete,
                continuation: fetched.continuation,
            },
        );
    }
    // Both schemas get an early answer; final coverage always uses DEEP_ROWS.
    let exact = fetched.complete;
    Ok(Some(IndexAnswer {
        matches: best,
        exact,
        metadata,
    }))
}

/// The full-depth answer for one index.
fn deep_answer(
    index: &HistoryIndex,
    state: &mut IndexState,
    needle: &str,
    stale: &(dyn Fn() -> bool + Sync),
) -> Result<Option<IndexAnswer>, anyhow::Error> {
    let lowered = needle.trim().to_ascii_lowercase();
    let ranker = PreparedRanker::new(&lowered);
    let prefix = state
        .caches
        .iter()
        .position(|entry| entry.needle == lowered && entry.continuation.is_some())
        .map(|position| {
            let entry = state.caches.remove(position);
            let rows = Arc::try_unwrap(entry.rows).unwrap_or_else(|shared| shared.as_ref().clone());
            (rows, entry.continuation.unwrap())
        });
    let mut best = Matches::new();
    let fetched = index.scan_rows_resuming(
        &state.searcher,
        needle,
        DEEP_ROWS,
        stale,
        &mut |row| {
            index.rank_prepared_row(&mut best, row, &ranker);
            false
        },
        prefix,
    )?;
    let Some(fetched) = fetched else {
        return Ok(None);
    };
    if state.searcher.is_v2() && !fetched.rows.is_empty() {
        remember(
            state,
            CacheEntry {
                needle: lowered,
                rows: Arc::new(fetched.rows),
                complete: fetched.complete,
                continuation: fetched.continuation,
            },
        );
    }
    Ok(Some(IndexAnswer {
        matches: best,
        exact: true,
        metadata: Vec::new(),
    }))
}

fn run(
    requests: Receiver<Message>,
    done: Sender<Done>,
    latest: Arc<AtomicU64>,
    interrupted: Arc<AtomicBool>,
    interrupts: Interrupts,
) {
    run_with_prime(requests, done, latest, interrupted, interrupts, prime);
}

fn run_with_prime(
    requests: Receiver<Message>,
    done: Sender<Done>,
    latest: Arc<AtomicU64>,
    interrupted: Arc<AtomicBool>,
    interrupts: Interrupts,
    mut prime_task: impl FnMut(
        &mut States,
        &[HistoryIndex],
        u64,
        &AtomicU64,
        &Arc<AtomicBool>,
        &Interrupts,
    ),
) {
    let mut states: States = HashMap::new();
    let mut applied_epoch = 0;
    // Priming is startup-only best effort, never foreground work. Even an
    // exact fast answer must not cause a queued old warmup to steal its I/O.
    let mut foreground_started = false;
    // A request whose fast answer was sent. Queued keys take priority over
    // its cancelable full-depth refinement.
    let mut deferred: Option<Request> = None;
    // The answer a typo may explain, looked into once nothing else is wanted.
    let mut typo: Option<TypoJob> = None;
    loop {
        let message = if deferred.is_none() && typo.is_some() {
            let remaining = typo.as_ref().map_or(Duration::ZERO, TypoJob::wait);
            match requests.recv_timeout(remaining) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else if deferred.is_some() {
            // Idle is measured since the input, not since the slowest
            // provider finished its fast answer. Retrieval already consumed
            // some of the same idle interval; do not add it a second time.
            let remaining = deferred.as_ref().map_or(DEEP_AFTER_IDLE, |request| {
                refinement_wait(request.requested_at, Instant::now())
            });
            match requests.recv_timeout(remaining) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match requests.recv() {
                Ok(message) => Some(message),
                Err(_) => return,
            }
        };
        let Some(message) = message else {
            if let Some(job) = deferred.is_none().then(|| typo.take()).flatten() {
                typo_stage(&mut states, &job, &done, &latest, &interrupted, &interrupts);
                continue;
            }
            if let Some(request) = deferred.take() {
                if let Err(error) = deep(
                    &mut states,
                    &request,
                    &done,
                    &latest,
                    &interrupted,
                    &interrupts,
                    &mut typo,
                ) {
                    clear_states(&mut states, &interrupts);
                    deferred = retry_or_fail(request, error, &done, &latest);
                    continue;
                }
                // Pull rolling trigram pages of the last typed text into the
                // same worker connection. Never delay a new key for priming.
                for index in &request.indices {
                    if request.generation != latest.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Some(state) = states.get(&index.path().to_path_buf()) {
                        if !state.searcher.is_v2() {
                            continue;
                        }
                        for trigram in rolling_trigrams(&request.needle) {
                            let stale = || request.generation != latest.load(Ordering::SeqCst);
                            if stale() {
                                break;
                            }
                            let _ =
                                index.fetch_rows(&state.searcher, &trigram, 1, &stale, &mut |_| {
                                    false
                                });
                        }
                    }
                }
            }
            continue;
        };
        let mut message = Some(message);
        while let Some(current) = message.take() {
            match current {
                Message::Prime {
                    generation,
                    indices,
                } => {
                    // Hints never outrank a message already waiting, even if
                    // a caller supplied the same generation for both.
                    if let Ok(next) = requests.try_recv() {
                        message = Some(next);
                        continue;
                    }
                    if !foreground_started && deferred.is_none() {
                        prime_task(
                            &mut states,
                            &indices,
                            generation,
                            &latest,
                            &interrupted,
                            &interrupts,
                        );
                    }
                }
                Message::Search(mut request) => {
                    foreground_started = true;
                    typo = None;
                    let mut other = None;
                    while let Ok(newer) = requests.try_recv() {
                        match newer {
                            Message::Search(newer) => {
                                request = newer;
                            }
                            prime => other = Some(prime),
                        }
                    }
                    deferred = fast(
                        &mut states,
                        request,
                        &mut applied_epoch,
                        &done,
                        &latest,
                        &interrupted,
                        &interrupts,
                        &mut typo,
                    );
                    message = other;
                }
            }
        }
    }
}

fn refinement_wait(requested_at: Instant, now: Instant) -> Duration {
    DEEP_AFTER_IDLE.saturating_sub(now.saturating_duration_since(requested_at))
}

fn rolling_trigrams(text: &str) -> Vec<String> {
    text.split_whitespace()
        .flat_map(|word| {
            let chars: Vec<char> = word.chars().collect();
            chars
                .windows(3)
                .map(|part| part.iter().collect())
                .collect::<Vec<String>>()
        })
        .collect()
}

fn prime(
    states: &mut States,
    indices: &[HistoryIndex],
    generation: u64,
    latest: &AtomicU64,
    interrupted: &Arc<AtomicBool>,
    interrupts: &Interrupts,
) {
    prime_with_boundary(
        states,
        indices,
        generation,
        latest,
        interrupted,
        interrupts,
        || {},
    );
}

fn prime_with_boundary(
    states: &mut States,
    indices: &[HistoryIndex],
    generation: u64,
    latest: &AtomicU64,
    interrupted: &Arc<AtomicBool>,
    interrupts: &Interrupts,
    mut boundary: impl FnMut(),
) {
    let started = Instant::now();
    let stale = || generation != latest.load(Ordering::SeqCst) || started.elapsed() > PRIMING_TIME;
    if stale() {
        return;
    }
    interrupted.store(false, Ordering::SeqCst);
    // A request can race the clearing of the old interrupt flag.
    if stale() {
        return;
    }
    let current: Vec<_> = indices
        .iter()
        .map(|index| index.path().to_path_buf())
        .collect();
    states.retain(|path, _| current.contains(path));
    sync_interrupts(states, interrupts);
    for index in indices.iter().filter(|index| index.uses_v2()) {
        if stale() {
            return;
        }
        let Ok(state) = state_for(states, index, interrupted, interrupts) else {
            continue;
        };
        let mut needles: Vec<String> = PRIMING_COMMON.iter().map(|word| word.to_string()).collect();
        for entry in &state.caches {
            needles.extend(rolling_trigrams(&entry.needle));
        }
        if stale() {
            return;
        }
        for word in index.priming_words(&state.searcher, PRIMING_WORDS) {
            if stale() {
                return;
            }
            // The prefixes a typist passes through, three characters on.
            let longest = word.chars().count().min(8);
            for length in 3..=longest {
                needles.push(word.chars().take(length).collect());
            }
        }
        needles.sort_by(|left, right| {
            left.chars()
                .count()
                .cmp(&right.chars().count())
                .then_with(|| left.cmp(right))
        });
        needles.dedup();
        for needle in needles {
            if stale() {
                return;
            }
            let _ = index.fetch_rows(&state.searcher, &needle, PRIMING_ROWS, &stale, &mut |_| {
                false
            });
            boundary();
        }
    }
    crate::perf!("picker-search", "primed in {:?}", started.elapsed());
}

/// Each provider retains its connection/cache across requests, but independent
/// providers may read concurrently. Previews never enter the final fold, which
/// uses only finished providers in the original provider order.
fn index_answers(
    states: &mut States,
    request: &Request,
    latest: &AtomicU64,
    interrupted: &Arc<AtomicBool>,
    interrupts: &Interrupts,
    deep: bool,
    mut arrived: impl FnMut(usize, &IndexAnswer, bool),
) -> anyhow::Result<Option<Vec<IndexAnswer>>> {
    for index in &request.indices {
        state_for(states, index, interrupted, interrupts)?;
    }
    let ordered = std::thread::scope(|scope| {
        let (tx, rx) = channel();
        for (path, state) in states.iter_mut() {
            let Some((position, index)) = request
                .indices
                .iter()
                .enumerate()
                .find(|(_, index)| index.path() == path)
            else {
                continue;
            };
            let tx = tx.clone();
            scope.spawn(move || {
                let stale = || request.generation != latest.load(Ordering::SeqCst);
                #[cfg(test)]
                if let Some((entered, release)) = &state.before_answer {
                    entered.send(()).unwrap();
                    release.recv_timeout(Duration::from_secs(30)).unwrap();
                }
                let started = Instant::now();
                let result = if deep {
                    deep_answer(index, state, &request.needle, &stale)
                } else {
                    let mut preview = |answer| {
                        let _ = tx.send((position, ProviderEvent::Preview(answer)));
                    };
                    fast_eligible_answer(
                        index,
                        state,
                        &request.needle,
                        &stale,
                        request.eligible.as_deref(),
                        (request.retries == 0).then_some(&mut preview as &mut dyn FnMut(_)),
                    )
                };
                crate::perf!(
                    "picker-provider",
                    "{:?} {:?} {} in {:?}",
                    index.path(),
                    request.needle,
                    if deep { "deep" } else { "fast" },
                    started.elapsed()
                );
                let _ = tx.send((position, ProviderEvent::Finished(result)));
            });
        }
        drop(tx);
        let mut answers = Vec::new();
        let mut cancelled = false;
        let mut failure = None;
        for (position, event) in rx {
            match event {
                ProviderEvent::Preview(answer) => arrived(position, &answer, true),
                ProviderEvent::Finished(Ok(Some(answer))) => {
                    arrived(position, &answer, false);
                    answers.push((position, answer));
                }
                ProviderEvent::Finished(Ok(None)) => cancelled = true,
                ProviderEvent::Finished(Err(error)) => {
                    failure = Some(error);
                }
            }
        }
        if let Some(error) = failure {
            Err(error)
        } else if cancelled {
            Ok(None)
        } else {
            Ok(Some(answers))
        }
    })?;
    let Some(mut ordered) = ordered else {
        return Ok(None);
    };
    if request.generation != latest.load(Ordering::SeqCst) {
        return Ok(None);
    }
    anyhow::ensure!(
        ordered.len() == request.indices.len(),
        "history index changed before every provider was read"
    );
    ordered.sort_by_key(|(position, _)| *position);
    Ok(Some(
        ordered.into_iter().map(|(_, answer)| answer).collect(),
    ))
}

fn retry_or_fail(
    mut request: Request,
    error: anyhow::Error,
    done: &Sender<Done>,
    latest: &AtomicU64,
) -> Option<Request> {
    if request.generation != latest.load(Ordering::SeqCst) {
        return None;
    }
    crate::perf!(
        "history-search",
        "provider failed for {:?}: {error:#}",
        request.needle
    );
    if request.retries < 2 {
        request.retries += 1;
        return Some(request);
    }
    let _ = done.send(Done {
        generation: request.generation,
        needle: request.needle,
        matches: Matches::new(),
        metadata: Vec::new(),
        elapsed: request.requested_at.elapsed(),
        complete: false,
        refinement: false,
        error: Some(format!("History search failed: {error:#}")),
    });
    None
}

/// Answer `request` as fast as possible. Returns the request again when a
/// fuller answer should follow once typing pauses.
#[allow(clippy::too_many_arguments)] // Coordinates the worker state and its cancellation channels.
fn fast(
    states: &mut States,
    request: Request,
    applied_epoch: &mut u64,
    done: &Sender<Done>,
    latest: &AtomicU64,
    interrupted: &Arc<AtomicBool>,
    interrupts: &Interrupts,
    typo: &mut Option<TypoJob>,
) -> Option<Request> {
    if request.generation != latest.load(Ordering::SeqCst) {
        return None;
    }
    let _interactive = crate::history_index::interactive_search_guard();
    interrupted.store(false, Ordering::SeqCst);
    // A newer key may have set the interrupt just before it was cleared.
    if request.generation != latest.load(Ordering::SeqCst) {
        return None;
    }
    let started = Instant::now();
    let stale = || request.generation != latest.load(Ordering::SeqCst);
    // Files an index no longer reads (the old one, once v2 exists) are closed.
    let current: Vec<PathBuf> = request
        .indices
        .iter()
        .map(|index| index.path().to_path_buf())
        .collect();
    states.retain(|path, _| current.contains(path));
    sync_interrupts(states, interrupts);
    if request.cache_epoch > *applied_epoch {
        for state in states.values_mut() {
            state.caches.clear();
        }
        *applied_epoch = request.cache_epoch;
    }
    let mut partial = Matches::new();
    let mut partial_metadata = BTreeMap::new();
    let mut previews = BTreeMap::<usize, (Matches, Vec<crate::control::RestorableSession>)>::new();
    let answers = match index_answers(
        states,
        &request,
        latest,
        interrupted,
        interrupts,
        false,
        |position, answer, preview| {
            if stale() {
                return;
            }
            if preview {
                previews.insert(position, (answer.matches.clone(), answer.metadata.clone()));
                crate::perf!(
                    "picker-provider-preview",
                    "generation={} needle={:?} provider_position={} in {:?}",
                    request.generation,
                    request.needle,
                    position,
                    started.elapsed()
                );
            } else {
                previews.remove(&position);
                merge(&mut partial, answer.matches.clone());
                partial_metadata.insert(position, answer.metadata.clone());
            }
            if !previews.is_empty()
                || has_eligible(&partial, request.eligible.as_deref())
                || partial_metadata.values().any(|rows| !rows.is_empty())
            {
                let mut visible = partial.clone();
                // A Done replaces the displayed map, so active previews from
                // other providers must remain until their own FAST result.
                for (matches, _) in previews.values() {
                    merge(&mut visible, matches.clone());
                }
                let metadata = (0..request.indices.len()).flat_map(|position| {
                    partial_metadata
                        .get(&position)
                        .or_else(|| previews.get(&position).map(|(_, rows)| rows))
                        .into_iter()
                        .flatten()
                        .cloned()
                });
                let _ = done.send(Done {
                    generation: request.generation,
                    needle: request.needle.clone(),
                    matches: visible,
                    metadata: merge_metadata(metadata),
                    elapsed: started.elapsed(),
                    complete: false,
                    refinement: false,
                    error: None,
                });
            }
        },
    ) {
        Ok(Some(answers)) => answers,
        outcome => {
            clear_states(states, interrupts);
            let error = outcome
                .err()
                .unwrap_or_else(|| anyhow::anyhow!("provider search interrupted"));
            return retry_or_fail(request, error, done, latest);
        }
    };
    let mut merged = Matches::new();
    let mut metadata = Vec::new();
    let mut exact = true;
    for answer in answers {
        exact &= answer.exact;
        merge(&mut merged, answer.matches);
        metadata.extend(answer.metadata);
    }
    if stale() {
        return None;
    }
    crate::perf!(
        "picker-search",
        "{:?} fast answer in {:?}: {} sessions{}",
        request.needle,
        started.elapsed(),
        merged.len(),
        if exact { "" } else { ", deeper to follow" }
    );
    if exact {
        *typo = TypoJob::after(&request, &merged);
    }
    let _ = done.send(Done {
        generation: request.generation,
        needle: request.needle.clone(),
        matches: merged,
        metadata: merge_metadata(metadata),
        elapsed: started.elapsed(),
        complete: exact,
        refinement: false,
        error: None,
    });
    (!exact).then_some(request)
}

/// The full-depth answer, after the fast one.
fn deep(
    states: &mut States,
    request: &Request,
    done: &Sender<Done>,
    latest: &AtomicU64,
    interrupted: &Arc<AtomicBool>,
    interrupts: &Interrupts,
    typo: &mut Option<TypoJob>,
) -> anyhow::Result<()> {
    if request.generation != latest.load(Ordering::SeqCst) {
        return Ok(());
    }
    let _interactive = crate::history_index::interactive_search_guard();
    interrupted.store(false, Ordering::SeqCst);
    if request.generation != latest.load(Ordering::SeqCst) {
        return Ok(());
    }
    let started = Instant::now();
    let stale = || request.generation != latest.load(Ordering::SeqCst);
    let Some(answers) = index_answers(
        states,
        request,
        latest,
        interrupted,
        interrupts,
        true,
        |_, _, _| {},
    )?
    else {
        anyhow::ensure!(
            request.generation != latest.load(Ordering::SeqCst),
            "provider search interrupted"
        );
        return Ok(());
    };
    let mut merged = Matches::new();
    for answer in answers {
        merge(&mut merged, answer.matches);
    }
    if stale() {
        return Ok(());
    }
    crate::perf!(
        "picker-search",
        "{:?} full answer in {:?}: {} sessions",
        request.needle,
        started.elapsed(),
        merged.len()
    );
    *typo = TypoJob::after(request, &merged);
    let _ = done.send(Done {
        generation: request.generation,
        needle: request.needle.clone(),
        matches: merged,
        metadata: Vec::new(),
        elapsed: started.elapsed(),
        complete: true,
        refinement: true,
        error: None,
    });
    Ok(())
}

/// The words of the needle with a typo, looked for after the exact answer
/// and the full-depth one, which it never delays. Sends the answer again
/// with the sessions found, and always once when the answer had none, so the
/// picker that waited for it stops waiting.
fn typo_stage(
    states: &mut States,
    job: &TypoJob,
    done: &Sender<Done>,
    latest: &AtomicU64,
    interrupted: &Arc<AtomicBool>,
    interrupts: &Interrupts,
) {
    let request = &job.request;
    if request.generation != latest.load(Ordering::SeqCst) {
        return;
    }
    let _interactive = crate::history_index::interactive_search_guard();
    interrupted.store(false, Ordering::SeqCst);
    let stale = || request.generation != latest.load(Ordering::SeqCst);
    if stale() {
        return;
    }
    let started = Instant::now();
    let mut merged = job.base.clone();
    let mut changed = false;
    let outcome = (|| -> anyhow::Result<bool> {
        for index in &request.indices {
            state_for(states, index, interrupted, interrupts)?;
        }
        for index in &request.indices {
            let Some(state) = states.get(&index.path().to_path_buf()) else {
                continue;
            };
            if let Some(lookup) = job.lookup {
                let mut found = Matches::new();
                if !index.typo_rescue(
                    &state.searcher,
                    &request.needle,
                    lookup,
                    DEEP_ROWS,
                    &stale,
                    &mut found,
                )? {
                    return Ok(false);
                }
                for (id, hit) in found {
                    let better = match lookup {
                        TypoLookup::Near
                        | TypoLookup::Phrase
                        | TypoLookup::Unfinished
                        | TypoLookup::UnfinishedNear => !merged.contains_key(&id),
                        TypoLookup::Anywhere => merged
                            .get(&id)
                            .map_or(true, |previous| hit.rank() < previous.rank()),
                    };
                    if better {
                        merged.insert(id, hit);
                        changed = true;
                    }
                }
            }
        }
        // After every typo lookup: these only fill in sessions still missing.
        for index in &request.indices {
            let Some(state) = states.get(&index.path().to_path_buf()) else {
                continue;
            };
            let before = merged.len();
            if !index.session_words(&state.searcher, &request.needle, &stale, &mut merged)? {
                return Ok(false);
            }
            changed |= merged.len() != before;
        }
        Ok(true)
    })();
    if stale() {
        return;
    }
    match outcome {
        Ok(false) => return,
        Ok(true) => {}
        Err(error) => crate::perf!("picker-typo", "{:?} failed: {error:#}", request.needle),
    }
    crate::perf!(
        "picker-typo",
        "{:?} in {:?}: {} sessions",
        request.needle,
        started.elapsed(),
        merged.len()
    );
    if changed || job.base.is_empty() {
        let _ = done.send(Done {
            generation: request.generation,
            needle: request.needle.clone(),
            matches: merged,
            metadata: Vec::new(),
            elapsed: request.requested_at.elapsed(),
            complete: true,
            refinement: true,
            error: None,
        });
    }
}

fn merge_metadata(
    rows: impl IntoIterator<Item = crate::control::RestorableSession>,
) -> Vec<crate::control::RestorableSession> {
    let mut seen = HashSet::new();
    rows.into_iter()
        .filter(|row| seen.insert(row.id.clone()))
        .collect()
}

/// Keep the best hit per session across indices.
pub fn merge(into: &mut Matches, found: Matches) {
    for (id, hit) in found {
        match into.get(&id) {
            Some(previous) if previous.rank() <= hit.rank() => {}
            _ => {
                into.insert(id, hit);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    impl PickerSearch {
        /// Pretend `needle` was asked for, without sending it.
        pub(crate) fn pretend_requested(&mut self, needle: &str) {
            self.requested = Some(needle.to_owned());
        }
    }

    #[test]
    fn intra_provider_preview_precedes_same_provider_finish_and_cancels() {
        let (_dir, index) = crate::history_index::tests::file_hit_fixture();
        for cancel in [false, true] {
            let (preview_tx, preview_rx) = channel();
            let (release_tx, release_rx) = channel();
            let (finished_tx, finished_rx) = channel();
            let latest = AtomicU64::new(1);
            std::thread::scope(|scope| {
                let latest = &latest;
                let index = &index;
                scope.spawn(move || {
                    let mut states = States::new();
                    let interrupt = Arc::new(AtomicBool::new(false));
                    let registry = Arc::new(Mutex::new(Vec::new()));
                    let state = state_for(&mut states, index, &interrupt, &registry).unwrap();
                    let result = fast_eligible_answer(
                        index,
                        state,
                        "hydration",
                        &|| latest.load(Ordering::SeqCst) != 1,
                        Some(&HashSet::new()),
                        Some(&mut |answer| {
                            preview_tx.send(answer).unwrap();
                            release_rx.recv_timeout(Duration::from_secs(30)).unwrap();
                        }),
                    )
                    .unwrap();
                    assert!(
                        state.searcher.is_usable(),
                        "preview must not leave a reader transaction behind"
                    );
                    finished_tx.send(result).unwrap();
                });
                let first = preview_rx.recv_timeout(Duration::from_secs(30)).unwrap();
                assert!(!first.exact);
                assert_eq!(first.matches.len(), 1);
                assert_eq!(first.metadata.len(), 1);
                assert!(first.matches.contains_key(&first.metadata[0].id));
                assert!(matches!(
                    finished_rx.try_recv(),
                    Err(std::sync::mpsc::TryRecvError::Empty)
                ));
                if cancel {
                    latest.store(2, Ordering::SeqCst);
                }
                release_tx.send(()).unwrap();
                let result = finished_rx.recv_timeout(Duration::from_secs(30)).unwrap();
                if cancel {
                    assert!(result.is_none());
                } else {
                    let result = result.unwrap();
                    assert!(result.exact);
                    let expected = index.search("hydration").unwrap();
                    assert_eq!(ids(&result.matches), ids(&expected));
                    for (id, hit) in expected {
                        let got = &result.matches[&id];
                        assert_eq!(
                            (got.rank(), got.created_ms, &got.snippet),
                            (hit.rank(), hit.created_ms, &hit.snippet)
                        );
                    }
                }
                assert!(
                    preview_rx.try_recv().is_err(),
                    "at most one preview per provider"
                );
            });
        }
    }

    #[test]
    fn fast_hit_metadata_streams_without_global_inventory_and_preserves_full_matches() {
        let (_dir, index) = crate::history_index::tests::file_hit_fixture();
        let mut states = States::new();
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let latest = AtomicU64::new(7);
        let request = Request {
            generation: 7,
            retries: 0,
            requested_at: Instant::now(),
            needle: "hydration".into(),
            indices: vec![index.clone()],
            cache_epoch: 0,
            eligible: Some(Arc::new(HashSet::new())),
        };
        let (tx, rx) = channel();
        let mut epoch = 0;
        let _ = fast(
            &mut states,
            request,
            &mut epoch,
            &tx,
            &latest,
            &interrupted,
            &interrupts,
            &mut None,
        );
        let answers: Vec<_> = rx.try_iter().collect();
        assert_eq!(
            answers.len(),
            3,
            "expected one preview, one finished provider, and the aggregate FAST answer"
        );
        assert_eq!(answers[0].metadata.len(), 1);
        assert!(!answers[0].complete);
        assert_eq!(answers[1].metadata.len(), 2);
        for answer in &answers {
            assert_eq!(answer.generation, 7);
            assert_eq!(answer.needle, "hydration");
            assert!(!answer.metadata.is_empty());
            assert!(answer
                .metadata
                .iter()
                .all(|row| answer.matches.contains_key(&row.id)));
        }
        let last = answers.last().unwrap();
        assert_eq!(ids(&last.matches), ids(&index.search("hydration").unwrap()));
        assert!(last.complete);
        // A cached narrowing uses the same retained reader and still hydrates
        // only current roots, rather than depending on the global catalog.
        let state = states.get_mut(index.path()).unwrap();
        let narrowed =
            fast_eligible_answer(&index, state, "hydration beacon", &|| false, None, None)
                .unwrap()
                .unwrap();
        assert_eq!(narrowed.metadata.len(), 2);
        assert_eq!(
            ids(&narrowed.matches),
            ids(&index.search("hydration beacon").unwrap())
        );
        assert!(state.searcher.is_usable());
    }

    #[test]
    fn fast_hit_metadata_missing_catalog_does_not_change_search_completion_or_recall() {
        let (_dir, index) = crate::history_index::tests::file_hit_fixture();
        rusqlite::Connection::open(index.path())
            .unwrap()
            .execute_batch("DROP TABLE file_catalog")
            .unwrap();
        let interrupted = Arc::new(AtomicBool::new(false));
        let mut state = IndexState {
            searcher: index.open_searcher(interrupted).unwrap(),
            caches: Vec::new(),
            before_answer: None,
        };
        let answer = fast_eligible_answer(
            &index,
            &mut state,
            "hydration",
            &|| false,
            Some(&HashSet::new()),
            Some(&mut |_| panic!("no eligible or hydrated rows to preview")),
        )
        .unwrap()
        .unwrap();
        assert!(answer.metadata.is_empty());
        assert!(answer.exact);
        assert_eq!(answer.matches.len(), 2);
        assert!(state.searcher.is_usable());
        rusqlite::Connection::open(index.path()).unwrap().execute_batch(
            "CREATE TABLE file_catalog(source TEXT PRIMARY KEY,id TEXT,name TEXT,unavailable_cwd TEXT,updated_ms INTEGER)"
        ).unwrap();
        let answer = fast_answer(&index, &mut state, "hydration beacon", &|| false)
            .unwrap()
            .unwrap();
        assert!(
            answer.metadata.is_empty(),
            "optional metadata schema failure must retain existing inventory fallback"
        );
        assert!(answer.exact);
        assert_eq!(answer.matches.len(), 2);
        assert!(state.searcher.is_usable());
    }

    fn index_with_documents(count: usize) -> (tempfile::TempDir, HistoryIndex) {
        let (dir, index) = crate::history_index::tests::fixture();
        assert!(index.refresh(Arc::new(AtomicBool::new(false))).unwrap());
        let db = rusqlite::Connection::open(index.path()).unwrap();
        for n in 0..count {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,'common marker text',NULL,?2,'user')",
                rusqlite::params![format!("r{n:05}"), n as i64],
            )
            .unwrap();
        }
        (dir, index)
    }

    /// Every answer for the needle up to and including the complete one.
    fn wait_for_complete(search: &mut PickerSearch) -> Vec<Done> {
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            for done in search.poll() {
                let complete = done.complete;
                seen.push(done);
                if complete {
                    return seen;
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("no complete answer");
    }

    fn ids(matches: &Matches) -> Vec<String> {
        matches.keys().cloned().collect()
    }

    #[test]
    fn interrupt_registry_stays_bounded_across_cancel_discard_and_replacement() {
        let (_a, first) = index_with_documents(50);
        let (_b, second) = index_with_documents(75);
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let mut states = States::new();
        for _ in 0..100 {
            let old = state_for(&mut states, &first, &interrupted, &interrupts)
                .unwrap()
                .searcher
                .interrupt_handle();
            state_for(&mut states, &second, &interrupted, &interrupts).unwrap();
            assert_eq!(interrupts.lock().unwrap().len(), 2);
            interrupted.store(true, Ordering::SeqCst);
            for handle in interrupts.lock().unwrap().iter() {
                handle.interrupt();
            }
            clear_states(&mut states, &interrupts);
            assert!(interrupts.lock().unwrap().is_empty());
            interrupted.store(false, Ordering::SeqCst);
            let replacement = state_for(&mut states, &first, &interrupted, &interrupts)
                .unwrap()
                .searcher
                .interrupt_handle();
            assert!(!Arc::ptr_eq(&old, &replacement));
            drop(old); // a late stale registration/handle cannot remove its replacement
            assert!(Arc::ptr_eq(&interrupts.lock().unwrap()[0], &replacement));
            state_for(&mut states, &second, &interrupted, &interrupts).unwrap();
            state_for(&mut states, &first, &interrupted, &interrupts)
                .unwrap()
                .searcher
                .test_leave_read_transaction_open();
            let next = state_for(&mut states, &first, &interrupted, &interrupts)
                .unwrap()
                .searcher
                .interrupt_handle();
            let handles = interrupts.lock().unwrap();
            assert_eq!(handles.len(), states.len());
            assert_eq!(handles.len(), 2);
            assert!(handles.iter().any(|handle| Arc::ptr_eq(handle, &next)));
            assert!(!handles
                .iter()
                .any(|handle| Arc::ptr_eq(handle, &replacement)));
        }
    }

    #[test]
    fn an_unfinished_read_transaction_is_reopened_before_the_next_provider_request() {
        let (_dir, index) = index_with_documents(50);
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let mut states = States::new();
        let state = state_for(&mut states, &index, &interrupted, &interrupts).unwrap();
        state.searcher.test_leave_read_transaction_open();
        assert!(!state.searcher.is_usable());
        let state = state_for(&mut states, &index, &interrupted, &interrupts).unwrap();
        assert!(state.searcher.is_usable());
        let answer = fast_answer(&index, state, "common", &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(answer.matches.len(), 50);
    }

    #[test]
    fn provider_query_start_interrupt_propagates_instead_of_completing_empty() {
        let (_dir, index) = index_with_documents(50);
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let mut states = States::new();
        let state = state_for(&mut states, &index, &interrupted, &interrupts).unwrap();
        // Fault the next SQLite start/prepare deterministically while this
        // generation stays current. It must not be mistaken for no matches.
        state.searcher.test_interrupt_every_operation();
        let request = Request {
            generation: 1,
            requested_at: Instant::now(),
            retries: 0,
            needle: "common".into(),
            indices: vec![index],
            cache_epoch: 0,
            eligible: None,
        };
        let result = index_answers(
            &mut states,
            &request,
            &AtomicU64::new(1),
            &interrupted,
            &interrupts,
            false,
            |_, _, _| panic!("failed provider cannot answer"),
        );
        assert!(result.is_err(),"an interrupted start/prepare is a provider error, not an empty successful provider set");
    }

    #[test]
    fn failed_provider_open_is_retried_then_reported_without_false_completion() {
        let (_dir, index) = crate::history_index::tests::fixture(); // index file does not yet exist
        let mut search = PickerSearch::start();
        search.request("common", &[index]);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let answers = search.poll();
            assert!(
                answers.iter().all(|answer| !answer.complete),
                "an unavailable provider is not a successful empty answer"
            );
            if let Some(error) = answers.iter().find_map(|answer| answer.error.as_ref()) {
                assert!(error.contains("History search failed"));
                assert!(
                    !search.awaiting_final(),
                    "a visible terminal error must not leave the picker spinning"
                );
                break;
            }
            assert!(
                Instant::now() < deadline,
                "no explicit provider failure after bounded retries"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn refinement_idle_includes_time_already_spent_fetching_fast_answers() {
        let input = Instant::now();
        assert_eq!(refinement_wait(input, input), DEEP_AFTER_IDLE);
        assert_eq!(
            refinement_wait(input, input + Duration::from_millis(10)),
            DEEP_AFTER_IDLE.saturating_sub(Duration::from_millis(10))
        );
        assert_eq!(
            refinement_wait(input, input + DEEP_AFTER_IDLE),
            Duration::ZERO
        );
        assert_eq!(
            refinement_wait(input, input + Duration::from_secs(1)),
            Duration::ZERO
        );
    }

    #[test]
    fn a_fast_answer_comes_first_and_the_full_depth_follows() {
        let (_dir, index) = index_with_documents(600);
        let mut search = PickerSearch::start();
        search.request("common marker", std::slice::from_ref(&index));
        assert!(search.awaiting_final());
        let seen = wait_for_complete(&mut search);
        assert_eq!(seen.len(), 4, "preview, provider FAST, combined FAST, deep");
        let (preview, fast, full) = (&seen[0], &seen[1], seen.last().unwrap());
        assert!(!preview.refinement && !preview.complete);
        assert_eq!(preview.matches.len(), 1);
        assert!(!fast.refinement && !fast.complete);
        assert!(fast.matches.len() >= FAST_SESSIONS && fast.matches.len() < 600);
        assert!(preview
            .matches
            .keys()
            .all(|id| fast.matches.contains_key(id)));
        assert!(full.refinement && full.complete && full.matches.len() == 600);
        assert!(fast.matches.keys().all(|id| full.matches.contains_key(id)));
        let expected = index.search("common marker").unwrap();
        for (id, hit) in expected {
            let got = &full.matches[&id];
            assert_eq!(
                (got.rank(), got.created_ms, &got.snippet),
                (hit.rank(), hit.created_ms, &hit.snippet)
            );
        }
        assert!(!search.awaiting_final());
    }

    #[test]
    fn typing_on_narrows_from_rows_already_read_and_ends_where_sql_does() {
        let (_dir, index) = index_with_documents(300);
        let db = rusqlite::Connection::open(index.path()).unwrap();
        for (n, text) in [
            "Das Archivlicht Projekt: Bibliothek digitalisieren",
            "the archiv licht scans arrived",
            "Archivlicht und archive Archivlicht",
            "leads and lead generation, misleading",
            "arch ivlicht written oddly",
        ]
        .iter()
        .enumerate()
        {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,?2,NULL,?3,'user')",
                rusqlite::params![format!("s{n}"), text, 1000 + n as i64],
            )
            .unwrap();
        }
        let mut search = PickerSearch::start();
        for typed in [
            "arc",
            "arch",
            "archi",
            "archiv",
            "archivl",
            "archivli",
            "archivlic",
            "archivlich",
            "archivlicht",
            "archivlich",
            "archiv",
            "archiv l",
            "archiv li",
            "archiv lic",
            "archiv licht",
            "lea",
            "lead",
            "leads",
            "lead gen",
            "common",
            "common m",
            "common marker",
            "common marker te",
        ] {
            search.request(typed, std::slice::from_ref(&index));
            let seen = wait_for_complete(&mut search);
            let last = seen.last().unwrap();
            let expected = index.search(typed).unwrap();
            assert_eq!(ids(&last.matches), ids(&expected), "needle {typed:?}");
            for (id, hit) in &expected {
                let got = &last.matches[id];
                assert_eq!(
                    (got.distance, got.partial, got.created_ms, &got.snippet),
                    (hit.distance, hit.partial, hit.created_ms, &hit.snippet),
                    "needle {typed:?} session {id}"
                );
            }
        }
    }

    #[test]
    fn cancelling_the_request_after_forget_does_not_lose_invalidation() {
        let (_dir, index) = index_with_documents(50);
        let mut search = PickerSearch::start();
        let (tx, rx) = channel();
        search.requests = Some(tx);
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let mut states = States::new();
        let state = state_for(&mut states, &index, &interrupted, &interrupts).unwrap();
        assert_eq!(
            fast_answer(&index, state, "common", &|| false)
                .unwrap()
                .unwrap()
                .matches
                .len(),
            50
        );
        rusqlite::Connection::open(index.path())
            .unwrap()
            .execute("DELETE FROM documents WHERE text='common marker text'", [])
            .unwrap();
        search.forget();
        search.request("common", std::slice::from_ref(&index));
        let a = match rx.recv().unwrap() {
            Message::Search(request) => request,
            _ => unreachable!(),
        };
        search.cancel();
        search.request("common marker", std::slice::from_ref(&index));
        let b = match rx.recv().unwrap() {
            Message::Search(request) => request,
            _ => unreachable!(),
        };
        let (done, answers) = channel();
        let mut epoch = 0;
        assert!(fast(
            &mut states,
            a,
            &mut epoch,
            &done,
            &search.latest,
            &interrupted,
            &interrupts,
            &mut None,
        )
        .is_none());
        fast(
            &mut states,
            b,
            &mut epoch,
            &done,
            &search.latest,
            &interrupted,
            &interrupts,
            &mut None,
        );
        let answer = answers.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(
            answer.matches.is_empty(),
            "pre-refresh rows must not survive a superseded invalidation request"
        );
    }

    #[test]
    fn appending_inventory_keeps_a_blocked_full_query_and_its_complete_map() {
        let (_dir, index) = index_with_documents(600);
        let mut search = PickerSearch::start();
        // Replace only the transport, then join the now-disconnected empty
        // worker. The real deep/provider path below has an explicit barrier.
        let (tx, rx) = channel();
        search.requests = Some(tx);
        search.worker.take().unwrap().join().unwrap();
        let (done, answers) = channel();
        search.results = answers;
        let old = "opencode:host:r00599".to_owned();
        let added = "opencode:host:r00000".to_owned();
        let later = "opencode:host:r00001".to_owned();
        search.set_inventory((1, crate::work_view::Scope::All), || {
            HashSet::from([old.clone()])
        });
        search.request("common marker", std::slice::from_ref(&index));
        let request = match rx.recv().unwrap() {
            Message::Search(request) => request,
            _ => unreachable!(),
        };
        let generation = search.generation();
        let mut states = States::new();
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        state_for(&mut states, &index, &search.interrupted, &search.interrupts)
            .unwrap()
            .before_answer = Some((entered_tx, release_rx));
        let latest = search.latest.clone();
        let interrupted = search.interrupted.clone();
        let interrupts = search.interrupts.clone();
        let worker = std::thread::spawn(move || {
            deep(
                &mut states,
                &request,
                &done,
                &latest,
                &interrupted,
                &interrupts,
                &mut None,
            )
            .unwrap();
            assert!(states.values().all(|state| state.searcher.is_usable()));
        });
        entered_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        search.set_inventory((2, crate::work_view::Scope::All), || {
            HashSet::from([old.clone(), added.clone()])
        });
        search.request("common marker", std::slice::from_ref(&index));
        assert_eq!(search.generation(), generation);
        assert_eq!(search.requested(), Some("common marker"));
        assert!(!search.interrupted.load(Ordering::SeqCst));
        assert!(matches!(
            rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        ));
        release_tx.send(()).unwrap();
        worker.join().unwrap();
        let results = search.poll();
        let full = results.last().unwrap();
        assert!(full.complete && full.refinement);
        assert_eq!(
            ids(&full.matches),
            ids(&index.search("common marker").unwrap())
        );
        assert!(
            full.matches.contains_key(&added),
            "new IDs were never filtered out of the global query"
        );
        assert!(!search.awaiting_final());
        search.set_inventory((3, crate::work_view::Scope::All), || {
            HashSet::from([old.clone(), added.clone(), later.clone()])
        });
        search.request("common marker", std::slice::from_ref(&index));
        assert_eq!(search.generation(), generation);
        assert!(!search.awaiting_final());
        assert!(search.accepts(full));
        let projected: HashSet<_> = full
            .matches
            .keys()
            .filter(|id| search.inventory.as_ref().unwrap().ids.contains(*id))
            .cloned()
            .collect();
        assert_eq!(
            projected,
            HashSet::from([old.clone(), added.clone(), later.clone()])
        );
        // Removal and scope flips must still fence an otherwise exact map.
        search.set_inventory((4, crate::work_view::Scope::All), || {
            HashSet::from([old.clone()])
        });
        assert!(search.generation() > generation);
        assert!(!search.accepts(full));
        assert!(search.interrupted.load(Ordering::SeqCst));
        search.request("common marker", std::slice::from_ref(&index));
        let before_scope = search.generation();
        search.set_inventory((5, crate::work_view::Scope::Work), || {
            HashSet::from([old.clone()])
        });
        assert!(search.generation() > before_scope);
        assert_eq!(search.requested(), None);
        search.request("common marker", std::slice::from_ref(&index));
        let before_needle = search.generation();
        search.request("common", std::slice::from_ref(&index));
        assert!(search.generation() > before_needle);
        let before_epoch = search.generation();
        let epoch = search.cache_epoch;
        search.forget();
        search.set_inventory((6, crate::work_view::Scope::Work), || {
            HashSet::from([old, added, later])
        });
        assert!(search.generation() > before_epoch);
        assert!(search.cache_epoch > epoch);
        assert_eq!(
            search.requested(),
            None,
            "growth cannot revive an invalidated index answer"
        );
    }

    #[test]
    fn complete_fast_cache_is_global_not_the_old_eligible_projection() {
        let (_dir, index) = index_with_documents(50);
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let mut states = States::new();
        let state = state_for(&mut states, &index, &interrupted, &interrupts).unwrap();
        let old = HashSet::from(["opencode:host:r00049".to_owned()]);
        let first =
            fast_eligible_answer(&index, state, "common marker", &|| false, Some(&old), None)
                .unwrap()
                .unwrap();
        assert!(first.exact);
        assert!(first.matches.contains_key("opencode:host:r00000"));
        let grown = HashSet::from([
            "opencode:host:r00049".to_owned(),
            "opencode:host:r00000".to_owned(),
        ]);
        let replay = fast_eligible_answer(
            &index,
            state,
            "common marker",
            &|| false,
            Some(&grown),
            None,
        )
        .unwrap()
        .unwrap();
        assert!(replay.exact);
        assert_eq!(
            ids(&replay.matches),
            ids(&index.search("common marker").unwrap())
        );
    }

    #[test]
    fn providers_stream_independently_and_final_fold_keeps_provider_order() {
        let (_a, first) = index_with_documents(50);
        let (_b, second) = index_with_documents(75);
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let mut states = States::new();
        let (entered_tx, entered_rx) = channel();
        let (release_tx, release_rx) = channel();
        state_for(&mut states, &first, &interrupted, &interrupts)
            .unwrap()
            .before_answer = Some((entered_tx, release_rx));
        let (arrived_tx, arrived_rx) = channel();
        let worker = std::thread::spawn(move || {
            let request = Request {
                generation: 1,
                requested_at: Instant::now(),
                retries: 0,
                needle: "common".into(),
                indices: vec![first, second],
                cache_epoch: 0,
                eligible: None,
            };
            let latest = AtomicU64::new(1);
            index_answers(
                &mut states,
                &request,
                &latest,
                &interrupted,
                &interrupts,
                false,
                |_, answer, preview| {
                    if !preview {
                        arrived_tx.send(answer.matches.len()).unwrap();
                    }
                },
            )
            .unwrap()
            .unwrap()
        });
        entered_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(
            arrived_rx.recv_timeout(Duration::from_secs(30)).unwrap(),
            75,
            "second provider must stream while the first is still blocked"
        );
        release_tx.send(()).unwrap();
        let final_answers = worker.join().unwrap();
        assert_eq!(final_answers[0].matches.len(), 50);
        assert_eq!(final_answers[1].matches.len(), 75);
    }

    #[test]
    fn a_typo_is_answered_after_the_exact_answer_without_delaying_or_changing_it() {
        let (_dir, index) = index_with_documents(5);
        let db = rusqlite::Connection::open(index.path()).unwrap();
        for (root, text, created) in [
            (
                "ses_archie",
                "Archie can now work on both repos in one thread",
                1,
            ),
            ("ses_type", "The archetype can fit now and work waits", 9),
        ] {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,?2,NULL,?3,'user')",
                rusqlite::params![root, text, created],
            )
            .unwrap();
        }
        let mut search = PickerSearch::start();
        search.request("arche can now work", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        let exact = seen.last().unwrap();
        assert!(
            !exact.matches.contains_key("opencode:host:ses_archie"),
            "the exact answer holds only what was typed: {:?}",
            ids(&exact.matches)
        );
        assert!(exact.matches.contains_key("opencode:host:ses_type"));
        assert!(
            !search.awaiting_final(),
            "an answer with sessions in it is not held back for the typo stage"
        );
        let mut typo = None;
        let deadline = Instant::now() + Duration::from_secs(30);
        while typo.is_none() && Instant::now() < deadline {
            typo = search.poll().into_iter().next();
            std::thread::sleep(Duration::from_millis(2));
        }
        let typo = typo.expect("the typo answer follows");
        assert!(typo.refinement && typo.complete);
        let mut ranked: Vec<_> = typo.matches.iter().collect();
        ranked.sort_by_key(|(_, hit)| (hit.rank(), std::cmp::Reverse(hit.created_ms)));
        assert_eq!(ranked[0].0, "opencode:host:ses_archie", "{ranked:?}");
        assert!(typo.matches.contains_key("opencode:host:ses_type"));

        // A needle spelled right sends nothing more once it is answered.
        search.request("archie can now work", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        assert_eq!(
            ids(&seen.last().unwrap().matches),
            vec!["opencode:host:ses_archie"]
        );
        std::thread::sleep(TYPO_AFTER_IDLE + Duration::from_millis(300));
        assert!(search.poll().is_empty());
    }

    #[test]
    fn a_typo_is_found_next_to_a_session_that_has_the_phrase_as_typed() {
        let (_dir, index) = index_with_documents(5);
        let db = rusqlite::Connection::open(index.path()).unwrap();
        for (root, text, created) in [
            (
                "ses_literal",
                "Type arche can now work to try the typo search",
                9,
            ),
            (
                "ses_archie",
                "Archie can now work on both repos in one thread",
                1,
            ),
            ("ses_type", "The archetype can fit now and work waits", 5),
        ] {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,?2,NULL,?3,'user')",
                rusqlite::params![root, text, created],
            )
            .unwrap();
        }
        let mut search = PickerSearch::start();
        search.request("arche can now work", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        let exact = seen.last().unwrap();
        let literal = &exact.matches["opencode:host:ses_literal"];
        assert!(!literal.partial, "{literal:?}");
        assert!(!exact.matches.contains_key("opencode:host:ses_archie"));
        assert!(!search.awaiting_final());
        let mut typo = None;
        let deadline = Instant::now() + Duration::from_secs(30);
        while typo.is_none() && Instant::now() < deadline {
            typo = search.poll().into_iter().next();
            std::thread::sleep(Duration::from_millis(2));
        }
        let typo = typo.expect("the typo answer follows an exact one that has sessions");
        assert!(typo.refinement && typo.complete);
        assert!(typo.matches.contains_key("opencode:host:ses_archie"));
        for (id, before) in &exact.matches {
            let after = &typo.matches[id];
            assert_eq!(
                (before.distance, before.partial, &before.snippet),
                (after.distance, after.partial, &after.snippet),
                "{id} keeps its place"
            );
        }
    }

    #[test]
    fn a_word_being_typed_sends_no_second_answer_however_many_sessions_match() {
        let (_dir, index) = index_with_documents(120);
        let db = rusqlite::Connection::open(index.path()).unwrap();
        for n in 0..60 {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,?2,NULL,?3,'user')",
                rusqlite::params![format!("ses_thr{n}"), format!("a slack thread {n} about threads"), n],
            )
            .unwrap();
        }
        let mut search = PickerSearch::start();
        for needle in ["slack thr", "slack threa"] {
            search.request(needle, std::slice::from_ref(&index));
            let seen = wait_for_complete(&mut search);
            assert!(!seen.last().unwrap().matches.is_empty(), "{needle}");
            assert!(!search.awaiting_final(), "{needle}");
            std::thread::sleep(TYPO_AFTER_IDLE + Duration::from_millis(400));
            assert!(search.poll().is_empty(), "{needle}: no late change");
        }
    }

    #[test]
    fn an_empty_answer_waits_for_the_typo_stage_and_then_ends() {
        let mut search = PickerSearch::start();
        let (tx, rx) = channel();
        search.results = rx;
        let answer = |generation: u64, needle: &str| Done {
            generation,
            needle: needle.into(),
            matches: Matches::new(),
            metadata: Vec::new(),
            elapsed: Duration::ZERO,
            complete: true,
            refinement: false,
            error: None,
        };
        search.request("qzxvwk", &[]);
        tx.send(answer(search.generation(), "qzxvwk")).unwrap();
        assert_eq!(search.poll().len(), 1);
        assert!(
            search.awaiting_final(),
            "no sessions yet: the picker says Searching…, not No sessions match"
        );
        let mut typo = answer(search.generation(), "qzxvwk");
        typo.refinement = true;
        tx.send(typo).unwrap();
        assert_eq!(search.poll().len(), 1);
        assert!(!search.awaiting_final());
        // A word too short to be misspelled has no typo stage to wait for,
        // and a new key forgets a wait that was never answered.
        search.request("qzx", &[]);
        tx.send(answer(search.generation(), "qzx")).unwrap();
        search.poll();
        assert!(!search.awaiting_final());
        search.request("qzxvwk", &[]);
        tx.send(answer(search.generation(), "qzxvwk")).unwrap();
        search.poll();
        assert!(search.awaiting_final());
        search.request("qzxvw", &[]);
        assert!(search.typo_wait.is_none());
    }

    #[test]
    fn an_empty_answer_is_followed_by_a_typo_answer_from_the_worker() {
        let (_dir, index) = index_with_documents(5);
        let mut search = PickerSearch::start();
        search.request("qzxvwk", std::slice::from_ref(&index));
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut seen = Vec::new();
        while Instant::now() < deadline {
            seen.extend(search.poll());
            if seen.iter().filter(|done| done.complete).count() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let complete: Vec<_> = seen.iter().filter(|done| done.complete).collect();
        assert_eq!(complete.len(), 2, "the exact answer, then the typo answer");
        assert!(!complete[0].refinement && complete[1].refinement);
        assert!(complete.iter().all(|done| done.matches.is_empty()));
        assert!(!search.awaiting_final());
    }

    #[test]
    fn a_newer_key_drops_the_typo_stage_of_the_older_one() {
        let (_dir, index) = index_with_documents(5);
        let db = rusqlite::Connection::open(index.path()).unwrap();
        db.execute(
            "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES ('ses_archie','ses_archie','Archie can now work',NULL,1,'user')",
            [],
        )
        .unwrap();
        let mut search = PickerSearch::start();
        search.request("arche can now work", std::slice::from_ref(&index));
        wait_for_complete(&mut search);
        search.request("common", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        assert!(seen.iter().all(|done| done.needle == "common"));
        std::thread::sleep(TYPO_AFTER_IDLE + Duration::from_millis(300));
        assert!(search.poll().iter().all(|done| done.needle == "common"));
    }
    #[test]
    fn deep_reuses_complete_fast_rows_only_in_the_current_snapshot() {
        let (_dir, index) = index_with_documents(50);
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let mut states = States::new();
        let state = state_for(&mut states, &index, &interrupted, &interrupts).unwrap();
        let fast = fast_answer(&index, state, "common", &|| false)
            .unwrap()
            .unwrap();
        assert!(fast.exact);
        let unchanged = deep_answer(&index, state, "common", &|| false)
            .unwrap()
            .unwrap();
        assert_eq!(ids(&unchanged.matches), ids(&fast.matches));
        rusqlite::Connection::open(index.path())
            .unwrap()
            .execute("DELETE FROM documents WHERE root LIKE 'r%'", [])
            .unwrap();
        let deep = deep_answer(&index, state, "common", &|| false)
            .unwrap()
            .unwrap();
        assert!(deep.matches.is_empty(),"a committed refresh invalidates even a complete fast prefix before its notification arrives");
    }

    #[test]
    fn no_eligible_narrowed_rows_runs_fresh_sql_in_the_fast_stage() {
        let (_dir, index) = index_with_documents(600);
        let interrupted = Arc::new(AtomicBool::new(false));
        let interrupts = Arc::new(Mutex::new(Vec::new()));
        let mut states = States::new();
        let state = state_for(&mut states, &index, &interrupted, &interrupts).unwrap();
        let fetched = index
            .fetch_rows(&state.searcher, "common", 1, &|| false, &mut |_| false)
            .unwrap()
            .unwrap();
        state.caches.push(CacheEntry {
            needle: "common".into(),
            rows: Arc::new(fetched.rows),
            complete: false,
            continuation: None,
        });
        // The only eligible document is older than the deliberately sparse cached prefix.
        let root: String = rusqlite::Connection::open(index.path()).unwrap()
            .query_row("SELECT root FROM documents WHERE text='common marker text' ORDER BY id DESC LIMIT 1 OFFSET 50", [], |r| r.get(0)).unwrap();
        let eligible = HashSet::from([format!("opencode:host:{root}")]);
        let answer = fast_eligible_answer(
            &index,
            state,
            "common marker",
            &|| false,
            Some(&eligible),
            None,
        )
        .unwrap()
        .unwrap();
        assert!(
            has_eligible(&answer.matches, Some(&eligible)),
            "fresh SQL must run now, not after the deep idle timeout"
        );
        assert!(state.caches.last().unwrap().rows.len() >= FAST_ROWS);
    }

    #[test]
    fn a_longer_needle_is_answered_without_asking_sqlite_again() {
        let (_dir, index) = index_with_documents(50);
        let mut search = PickerSearch::start();
        search.request("common", std::slice::from_ref(&index));
        wait_for_complete(&mut search);
        // The file is gone from under the worker's connection: only rows it
        // already holds can answer now.
        let db = rusqlite::Connection::open(index.path()).unwrap();
        db.execute("DELETE FROM documents WHERE root LIKE 'r%'", [])
            .unwrap();
        drop(db);
        search.request("common marker", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        assert_eq!(
            seen.last().unwrap().matches.len(),
            50,
            "answered from the kept rows"
        );
        // After the index changed, the kept rows are dropped.
        search.forget();
        search.request("common marker", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        assert!(seen.last().unwrap().matches.is_empty());
    }

    #[test]
    fn only_the_newest_request_is_answered() {
        let (_dir, index) = index_with_documents(50);
        let mut search = PickerSearch::start();
        search.request("common marker", std::slice::from_ref(&index));
        search.request("flaky Upload", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        let last = seen.last().unwrap();
        assert_eq!(last.needle, "flaky Upload");
        assert_eq!(last.matches.len(), 1);
        assert!(seen.iter().all(|done| done.needle == "flaky Upload"));
    }

    #[test]
    fn a_new_key_ends_a_slow_scan_at_once() {
        let (_dir, index) = index_with_documents(20);
        {
            // Many documents and a needle only a full scan can answer.
            let db = rusqlite::Connection::open(index.path()).unwrap();
            db.execute_batch(
                "DROP TRIGGER documents_ai;
                 WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < 60000)
                 INSERT INTO documents(source,root,text,message_id,created_ms,role)
                   SELECT 'bulk'||x, 'bulk'||x, hex(zeroblob(1000))||x, NULL, x, 'user' FROM n;",
            )
            .unwrap();
        }
        let slow = "q_z_x";
        let alone = {
            let mut quiet = PickerSearch::start();
            let started = Instant::now();
            quiet.request(slow, std::slice::from_ref(&index));
            wait_for_complete(&mut quiet);
            started.elapsed()
        };
        let mut search = PickerSearch::start();
        search.request(slow, std::slice::from_ref(&index));
        std::thread::sleep(Duration::from_millis(30));
        let started = Instant::now();
        search.request("common marker", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        let waited = started.elapsed();
        assert_eq!(seen.last().unwrap().needle, "common marker");
        eprintln!("slow scan alone {alone:?}; new key answered after {waited:?}");
        assert!(
            alone > Duration::from_millis(40),
            "the scan must be slow enough to matter: {alone:?}"
        );
        assert!(waited < alone / 2, "{waited:?} vs {alone:?}");
    }

    #[test]
    fn queued_priming_never_outranks_fast_or_deferred_full_answers() {
        let (_dir, index) = index_with_documents(600);
        for prime_first in [false, true] {
            let (tx, rx) = channel();
            let (done, answers) = channel();
            let prime = Message::Prime {
                generation: 1,
                indices: vec![index.clone()],
            };
            let request = Message::Search(Request {
                generation: 1,
                requested_at: Instant::now(),
                retries: 0,
                needle: "common marker".into(),
                indices: vec![index.clone()],
                cache_epoch: 0,
                eligible: None,
            });
            if prime_first {
                tx.send(prime).unwrap();
                tx.send(request).unwrap();
            } else {
                tx.send(request).unwrap();
                tx.send(prime).unwrap();
            }
            let worker = std::thread::spawn(move || {
                run_with_prime(
                    rx,
                    done,
                    Arc::new(AtomicU64::new(1)),
                    Arc::new(AtomicBool::new(false)),
                    Arc::new(Mutex::new(Vec::new())),
                    |_, _, _, _, _, _| {
                        panic!("speculative priming ran ahead of foreground completion")
                    },
                )
            });
            let first = answers.recv_timeout(Duration::from_secs(30)).unwrap();
            assert!(!first.refinement && !first.complete);
            loop {
                let answer = answers.recv_timeout(Duration::from_secs(30)).unwrap();
                if answer.complete {
                    assert!(answer.refinement);
                    assert_eq!(answer.matches.len(), 600);
                    break;
                }
            }
            drop(tx);
            worker.join().unwrap();
        }
    }

    #[test]
    fn an_active_prime_yields_to_a_real_request_at_its_next_work_boundary() {
        let (_dir, index) = index_with_documents(600);
        let mut search = PickerSearch::start();
        let (tx, rx) = channel();
        search.requests = Some(tx.clone());
        search.worker.take().unwrap().join().unwrap();
        let (done, answers) = channel();
        search.results = answers;
        let (entered, waiting) = channel();
        let (release, resume) = channel();
        let boundaries = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = boundaries.clone();
        let latest = search.latest.clone();
        let interrupted = search.interrupted.clone();
        let interrupts = search.interrupts.clone();
        tx.send(Message::Prime {
            generation: search.generation(),
            indices: vec![index.clone()],
        })
        .unwrap();
        let worker = std::thread::spawn(move || {
            run_with_prime(
                rx,
                done,
                latest,
                interrupted,
                interrupts,
                |states, indices, generation, latest, interrupted, interrupts| {
                    prime_with_boundary(
                        states,
                        indices,
                        generation,
                        latest,
                        interrupted,
                        interrupts,
                        || {
                            assert_eq!(
                                seen.fetch_add(1, Ordering::SeqCst),
                                0,
                                "stale priming crossed another work boundary"
                            );
                            entered.send(()).unwrap();
                            resume.recv_timeout(Duration::from_secs(30)).unwrap();
                        },
                    );
                },
            )
        });
        waiting.recv_timeout(Duration::from_secs(30)).unwrap();
        search.request("common marker", std::slice::from_ref(&index));
        assert!(search.interrupted.load(Ordering::SeqCst));
        release.send(()).unwrap();
        let answers = wait_for_complete(&mut search);
        assert_eq!(answers.last().unwrap().matches.len(), 600);
        assert_eq!(boundaries.load(Ordering::SeqCst), 1);
        search.requests.take();
        drop(tx);
        worker.join().unwrap();
        search.cancel();
        search.warm(&[index]);
        assert_eq!(
            search.last_warm, None,
            "a later cancel cannot restart speculative I/O after foreground use"
        );
    }

    #[test]
    fn read_ahead_cancels_at_chunk_boundary_and_cannot_relabel_an_old_warmup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large-index");
        std::fs::File::create(&path)
            .unwrap()
            .set_len((WARM_CHUNK * 3) as u64)
            .unwrap();
        let stop = AtomicBool::new(false);
        let latest = AtomicU64::new(7);
        let captured = latest.load(Ordering::SeqCst);
        let checks = std::sync::atomic::AtomicUsize::new(0);
        let bytes = read_ahead(
            &path,
            &|| {
                // Before open, before first chunk, then at the next read boundary.
                if checks.fetch_add(1, Ordering::SeqCst) == 2 {
                    latest.fetch_add(1, Ordering::SeqCst);
                }
                warm_cancelled(&stop, &latest, captured)
            },
            Instant::now(),
        );
        assert_eq!(bytes, WARM_CHUNK as u64);
        let (tx, rx) = channel();
        queue_prime_if_current(&tx, captured, Vec::new(), &stop, &latest);
        assert!(
            matches!(rx.try_recv(), Err(std::sync::mpsc::TryRecvError::Empty)),
            "read-ahead must not stamp itself with the later requested generation"
        );
        queue_prime_if_current(&tx, 8, Vec::new(), &stop, &latest);
        assert!(matches!(
            rx.recv().unwrap(),
            Message::Prime { generation: 8, .. }
        ));
    }

    #[test]
    fn warming_yields_to_search_and_is_not_restarted_after_foreground_work() {
        let (_dir, index) = index_with_documents(200);
        let mut search = PickerSearch::start();
        search.warm(std::slice::from_ref(&index));
        search.request("common marker", std::slice::from_ref(&index));
        let seen = wait_for_complete(&mut search);
        assert_eq!(seen.last().unwrap().matches.len(), 200);
        let deadline = Instant::now() + Duration::from_secs(10);
        while search.warming.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(!search.warming.load(Ordering::SeqCst));
        // Repeated asks within the interval are ignored.
        let first = search.last_warm;
        search.warm(&[index]);
        assert_eq!(search.last_warm, first);
    }

    fn percentile(values: &mut [Duration], percent: usize) -> Duration {
        values.sort();
        values[((values.len() - 1) * percent) / 100]
    }

    #[test]
    #[ignore = "real-data typing benchmark on a v2 index file; set AGENTVIEW_PICKER_BENCH_V2_DB"]
    fn real_typing_benchmark() {
        let path =
            std::path::PathBuf::from(std::env::var_os("AGENTVIEW_PICKER_BENCH_V2_DB").unwrap());
        assert!(
            !path.to_string_lossy().contains("/.local/state/agentview"),
            "benchmark a copy, never the live index"
        );
        let index = HistoryIndex::for_test_file(path);
        let mut search = PickerSearch::start();
        let extra = std::env::var("AGENTVIEW_PICKER_BENCH_EXTRA").unwrap_or_default();
        let sequences: Vec<&str> = [
            "archivlicht",
            "opencode agentview",
            "kepler",
            "lead",
            "error",
            "session worktree",
        ]
        .into_iter()
        .chain(extra.split(',').filter(|query| !query.is_empty()))
        .collect();
        let report = |label: &str, values: &mut Vec<Duration>| {
            if values.is_empty() {
                return;
            }
            println!(
                "{label:<46} n={:<3} p50 {:>9.2?} p95 {:>9.2?} max {:>9.2?}",
                values.len(),
                percentile(values, 50),
                percentile(values, 95),
                percentile(values, 100)
            );
        };
        for pass in [
            "first pass (SQLite cache cold, OS cache warm)",
            "second pass (warm)",
        ] {
            println!("== {pass}");
            let mut baseline_all = Vec::new();
            let mut first_slow = Vec::new();
            let mut first_isolated = Vec::new();
            let mut deep_isolated = Vec::new();
            for typed in &sequences {
                // Baseline: what each key cost when every key ran its SQL.
                let baseline = index
                    .open_searcher(Arc::new(AtomicBool::new(false)))
                    .unwrap();
                let chars: Vec<char> = typed.chars().collect();
                let mut per_key = Vec::new();
                for length in 3..=chars.len() {
                    let needle: String = chars[..length].iter().collect();
                    if needle.ends_with(' ') {
                        continue;
                    }
                    let started = Instant::now();
                    let _ = index.search_on(&baseline, &needle, &|| false).unwrap();
                    per_key.push(started.elapsed());
                }
                baseline_all.extend(per_key.iter().copied());
                // Isolated: wait for each key's complete answer before the next.
                let mut line = Vec::new();
                for length in 3..=chars.len() {
                    let needle: String = chars[..length].iter().collect();
                    if needle.ends_with(' ') {
                        continue;
                    }
                    let started = Instant::now();
                    search.request(&needle, std::slice::from_ref(&index));
                    let mut first = None;
                    let deadline = Instant::now() + Duration::from_secs(30);
                    while Instant::now() < deadline {
                        let answers = search.poll();
                        if first.is_none() && !answers.is_empty() {
                            first = Some(started.elapsed());
                        }
                        if answers.iter().any(|done| done.complete) {
                            break;
                        }
                        std::thread::sleep(Duration::from_micros(200));
                    }
                    first_isolated.push(first.unwrap_or(started.elapsed()));
                    deep_isolated.push(started.elapsed());
                    line.push(format!(
                        "{}:{:.1?}/{:.1?}",
                        length,
                        first.unwrap_or_default(),
                        started.elapsed()
                    ));
                }
                println!("  isolated {typed:?}: {}", line.join(" "));
                // Slow typing: 80 ms between keys, the full depth never gets its pause.
                search.request("zzz", &[]);
                std::thread::sleep(Duration::from_millis(150));
                search.poll();
                for length in 3..=chars.len() {
                    let needle: String = chars[..length].iter().collect();
                    if needle.ends_with(' ') {
                        continue;
                    }
                    let started = Instant::now();
                    search.request(&needle, std::slice::from_ref(&index));
                    let mut first = None;
                    while started.elapsed() < Duration::from_millis(80) {
                        if first.is_none() && !search.poll().is_empty() {
                            first = Some(started.elapsed());
                        }
                        std::thread::sleep(Duration::from_micros(200));
                    }
                    first_slow.push(first.unwrap_or(Duration::from_millis(80)));
                }
                std::thread::sleep(Duration::from_millis(500));
                search.poll();
            }
            report(
                "every key runs full SQL (before), key to answer",
                &mut baseline_all,
            );
            report("isolated typing: key to first answer", &mut first_isolated);
            report(
                "isolated typing: key to complete answer",
                &mut deep_isolated,
            );
            report("typing every 80 ms: key to first answer", &mut first_slow);
        }
    }

    #[test]
    #[ignore = "real-data typo timing on a v2 index file; set AGENTVIEW_PICKER_BENCH_V2_DB"]
    fn real_typo_answer_timing() {
        let path =
            std::path::PathBuf::from(std::env::var_os("AGENTVIEW_PICKER_BENCH_V2_DB").unwrap());
        assert!(
            !path.to_string_lossy().contains("/.local/state/agentview"),
            "benchmark a copy, never the live index"
        );
        let index = HistoryIndex::for_test_file(path);
        let mut search = PickerSearch::start();
        let needles = std::env::var("AGENTVIEW_PICKER_BENCH_EXTRA").unwrap_or_default();
        for needle in needles.split(',').filter(|needle| !needle.is_empty()) {
            for round in ["cold", "warm", "warm"] {
                let started = Instant::now();
                search.request(needle, std::slice::from_ref(&index));
                let (mut complete, mut typo, mut sessions) = (None, None, 0);
                let mut last = Matches::new();
                let deadline = Instant::now() + Duration::from_secs(10);
                while Instant::now() < deadline && typo.is_none() {
                    for done in search.poll() {
                        sessions = done.matches.len();
                        last = done.matches.clone();
                        if done.complete && complete.is_none() {
                            complete = Some(started.elapsed());
                        } else if done.complete {
                            typo = Some((started.elapsed(), done.matches.len()));
                        }
                    }
                    if complete.is_some()
                        && !search.awaiting_final()
                        && started.elapsed() > Duration::from_secs(2)
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_micros(500));
                }
                println!(
                    "{needle:<24} {round}: exact answer {:>9.2?} ({} sessions), typo answer {}",
                    complete.unwrap_or_default(),
                    sessions,
                    typo.map_or("none".to_owned(), |(at, n)| format!(
                        "{at:.2?} ({n} sessions)"
                    )),
                );
                if round == "cold" {
                    let mut ranked: Vec<_> = last.iter().collect();
                    ranked.sort_by_key(|(_, hit)| (hit.rank(), std::cmp::Reverse(hit.created_ms)));
                    for (id, hit) in ranked.into_iter().take(3) {
                        println!(
                            "    {id} d={} partial={} {:?}",
                            hit.distance,
                            hit.partial,
                            hit.snippet
                                .chars()
                                .filter(|c| !c.is_control())
                                .take(110)
                                .collect::<String>()
                        );
                    }
                }
                search.cancel();
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }

    #[test]
    fn poll_discards_a_queued_same_text_answer_from_an_old_generation() {
        let (_dir, index) = crate::history_index::tests::file_hit_fixture();
        let metadata = index.file_sessions().unwrap();
        let mut search = PickerSearch::start();
        let (tx, rx) = channel();
        search.results = rx;
        search.request("archiv", &[]);
        let old = search.generation();
        search.cancel();
        search.request("archiv", &[]);
        let current = search.generation();
        for generation in [old, current] {
            tx.send(Done {
                generation,
                needle: "archiv".into(),
                matches: Matches::new(),
                metadata: metadata.clone(),
                elapsed: Duration::ZERO,
                complete: true,
                refinement: false,
                error: None,
            })
            .unwrap();
        }
        let answers = search.poll();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].generation, current);
        assert_eq!(answers[0].metadata, metadata);
    }

    #[test]
    fn same_text_in_a_new_generation_rejects_queued_old_answers() {
        let mut search = PickerSearch::start();
        search.request("archive", &[]);
        let old = Done {
            generation: search.generation(),
            needle: "archive".into(),
            matches: Matches::new(),
            metadata: Vec::new(),
            elapsed: Duration::ZERO,
            complete: true,
            refinement: false,
            error: None,
        };
        assert!(search.accepts(&old));
        search.request("kepler", &[]);
        search.request("archive", &[]);
        assert!(
            !search.accepts(&old),
            "A -> B -> A is not the original request"
        );
        let current = Done {
            generation: search.generation(),
            ..old
        };
        assert!(search.accepts(&current));
        search.forget();
        search.request("archive", &[]);
        assert!(
            !search.accepts(&current),
            "index refresh invalidates same-text answers"
        );
        search.cancel();
        assert!(!search.awaiting_final());
    }

    #[test]
    fn read_ahead_counts_the_bytes_and_stops_when_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, vec![7u8; 3 << 20]).unwrap();
        let stop = AtomicBool::new(false);
        assert_eq!(
            read_ahead(&path, &|| stop.load(Ordering::Relaxed), Instant::now()),
            3 << 20
        );
        stop.store(true, Ordering::Relaxed);
        assert_eq!(
            read_ahead(&path, &|| stop.load(Ordering::Relaxed), Instant::now()),
            0
        );
        assert_eq!(
            read_ahead(
                &dir.path().join("missing"),
                &|| stop.load(Ordering::Relaxed),
                Instant::now()
            ),
            0
        );
    }
}
