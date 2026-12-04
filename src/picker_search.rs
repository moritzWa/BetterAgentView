//! Message-text search for the find-session picker, off the UI thread.
//!
//! The dashboard never waits for SQLite while a key is typed: it asks this
//! worker for the newest query, keeps showing the previous answer, and swaps
//! in the new one when it arrives. The answer comes in two steps: a first
//! one as soon as the newest rows fill the picker, then the same search run
//! to its full depth. The generation counter is the real cancel: a query
//! that is no longer the newest is dropped after the row it is on, and an
//! interrupt only hurries SQLite along.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::history_index::{HistoryIndex, SearchHit, Searcher};

pub type Matches = BTreeMap<String, SearchHit>;

/// Queries run once after the file is read, to fill SQLite's page cache with
/// the trigrams of very common words.
const PRIMING_QUERIES: [&str; 3] = ["the", "ing", "error"];
/// Index files larger than this are not read ahead (the old, unrebuilt one).
const WARM_MAX_BYTES: u64 = 3 << 30;
const WARM_CHUNK: usize = 8 << 20;
const WARM_MAX_TIME: Duration = Duration::from_secs(20);
/// A warm-up is not repeated sooner than this.
const WARM_EVERY: Duration = Duration::from_secs(120);

struct Request {
    generation: u64,
    needle: String,
    indices: Vec<HistoryIndex>,
}

enum Message {
    Search(Request),
    Prime {
        generation: u64,
        indices: Vec<HistoryIndex>,
    },
}

/// An answer to `needle`. A partial one comes first and is replaced by the
/// complete one, which has read every candidate.
pub struct Done {
    pub needle: String,
    pub matches: Matches,
    pub elapsed: Duration,
    pub complete: bool,
}

pub struct PickerSearch {
    requests: Option<Sender<Message>>,
    results: Receiver<Done>,
    latest: Arc<AtomicU64>,
    interrupted: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    warming: Arc<AtomicBool>,
    last_warm: Option<Instant>,
    requested: Option<String>,
    /// The needle whose complete answer has arrived.
    finished: Option<String>,
    worker: Option<JoinHandle<()>>,
}

impl PickerSearch {
    pub fn start() -> Self {
        let (request_tx, request_rx) = channel::<Message>();
        let (done_tx, done_rx) = channel::<Done>();
        let latest = Arc::new(AtomicU64::new(0));
        let interrupted = Arc::new(AtomicBool::new(false));
        let worker = {
            let latest = latest.clone();
            let interrupted = interrupted.clone();
            std::thread::Builder::new()
                .name("picker-search".into())
                .spawn(move || run(request_rx, done_tx, latest, interrupted))
                .ok()
        };
        Self {
            requests: Some(request_tx),
            results: done_rx,
            latest,
            interrupted,
            stop: Arc::new(AtomicBool::new(false)),
            warming: Arc::new(AtomicBool::new(false)),
            last_warm: None,
            requested: None,
            finished: None,
            worker,
        }
    }

    /// Ask for `needle` (once; repeats are ignored). Supersedes any query
    /// still running.
    pub fn request(&mut self, needle: &str, indices: &[HistoryIndex]) {
        if self.requested.as_deref() == Some(needle) {
            return;
        }
        let generation = self.latest.fetch_add(1, Ordering::SeqCst) + 1;
        // Wake a query that is already running so it stops early.
        self.interrupted.store(true, Ordering::SeqCst);
        self.requested = Some(needle.to_owned());
        self.finished = None;
        if let Some(requests) = &self.requests {
            let _ = requests.send(Message::Search(Request {
                generation,
                needle: needle.to_owned(),
                indices: indices.to_vec(),
            }));
        }
    }

    /// Forget what was requested, so the same text can be searched again
    /// (after the index changed).
    pub fn forget(&mut self) {
        self.requested = None;
        self.finished = None;
    }

    pub fn is_pending(&self, completed: Option<&str>) -> bool {
        self.requested.is_some() && self.requested.as_deref() != completed
    }

    /// Whether the requested search has not delivered its complete answer,
    /// so the dashboard keeps polling for it.
    pub fn awaiting_final(&self) -> bool {
        self.requested.is_some() && self.requested != self.finished
    }

    /// The newest answer, if any arrived since the last call.
    pub fn poll(&mut self) -> Option<Done> {
        let mut newest = None;
        while let Ok(done) = self.results.try_recv() {
            newest = Some(done);
        }
        if let Some(done) = &newest {
            if done.complete && self.requested.as_deref() == Some(done.needle.as_str()) {
                self.finished = Some(done.needle.clone());
            }
        }
        newest
    }

    /// Read the index files ahead into the OS page cache, then run a few
    /// common queries to fill SQLite's own cache, so the first keystrokes
    /// after a long idle do not wait on the disk. Low priority and bounded;
    /// a search the user types in the meantime is not held up.
    pub fn warm(&mut self, indices: &[HistoryIndex]) {
        if self.warming.load(Ordering::SeqCst)
            || self
                .last_warm
                .is_some_and(|last| last.elapsed() < WARM_EVERY)
        {
            return;
        }
        let paths: Vec<PathBuf> = indices
            .iter()
            .filter(|index| index.uses_v2())
            .map(|index| index.path().to_path_buf())
            .collect();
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
        let spawned = std::thread::Builder::new()
            .name("picker-warm".into())
            .spawn(move || {
                crate::history_index::lower_worker_priority();
                let started = Instant::now();
                let mut bytes = 0u64;
                for path in &paths {
                    bytes += read_ahead(path, &stop, started);
                }
                crate::perf!(
                    "picker-search",
                    "read ahead {} MB in {:?}",
                    bytes >> 20,
                    started.elapsed()
                );
                if let Some(requests) = requests {
                    if !stop.load(Ordering::Relaxed) {
                        let _ = requests.send(Message::Prime {
                            generation: latest.load(Ordering::SeqCst),
                            indices,
                        });
                    }
                }
                warming.store(false, Ordering::SeqCst);
            });
        if spawned.is_err() {
            self.warming.store(false, Ordering::SeqCst);
        }
    }
}

/// Read `path` front to back with plain reads, which the disk serves far
/// faster than SQLite walking the same pages. Returns the bytes read.
fn read_ahead(path: &std::path::Path, stop: &AtomicBool, started: Instant) -> u64 {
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
    while !stop.load(Ordering::Relaxed) && started.elapsed() < WARM_MAX_TIME {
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
        self.interrupted.store(true, Ordering::SeqCst);
        self.requests = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

type Connections = HashMap<PathBuf, Searcher>;

/// The connection to an index's current file, opened on first use.
fn searcher_for<'a>(
    connections: &'a mut Connections,
    index: &HistoryIndex,
    interrupted: &Arc<AtomicBool>,
) -> Option<&'a Searcher> {
    let key = index.path().to_path_buf();
    if !connections.contains_key(&key) {
        match index.open_searcher(interrupted.clone()) {
            Ok(db) => {
                connections.insert(key.clone(), db);
            }
            Err(error) => {
                crate::perf!("history-search", "open failed: {error:#}");
                return None;
            }
        }
    }
    connections.get(&key)
}

fn run(
    requests: Receiver<Message>,
    done: Sender<Done>,
    latest: Arc<AtomicU64>,
    interrupted: Arc<AtomicBool>,
) {
    let mut connections: Connections = HashMap::new();
    let mut deferred_prime = None;
    while let Ok(message) = requests.recv() {
        let mut message = Some(message);
        while let Some(current) = message.take() {
            match current {
                Message::Prime {
                    generation,
                    indices,
                } => prime(
                    &mut connections,
                    &indices,
                    generation,
                    &latest,
                    &interrupted,
                ),
                Message::Search(mut request) => {
                    while let Ok(newer) = requests.try_recv() {
                        match newer {
                            Message::Search(newer) => request = newer,
                            prime => deferred_prime = Some(prime),
                        }
                    }
                    search(&mut connections, request, &done, &latest, &interrupted);
                }
            }
            message = deferred_prime.take();
        }
    }
}

fn prime(
    connections: &mut Connections,
    indices: &[HistoryIndex],
    generation: u64,
    latest: &AtomicU64,
    interrupted: &Arc<AtomicBool>,
) {
    let stale = || generation != latest.load(Ordering::SeqCst);
    if stale() {
        return;
    }
    interrupted.store(false, Ordering::SeqCst);
    let started = Instant::now();
    for index in indices.iter().filter(|index| index.uses_v2()) {
        for needle in PRIMING_QUERIES {
            if stale() {
                return;
            }
            let Some(searcher) = searcher_for(connections, index, interrupted) else {
                break;
            };
            let _ = index.search_on(searcher, needle, &stale);
        }
    }
    crate::perf!("picker-search", "primed in {:?}", started.elapsed());
}

fn search(
    connections: &mut Connections,
    request: Request,
    done: &Sender<Done>,
    latest: &AtomicU64,
    interrupted: &Arc<AtomicBool>,
) {
    if request.generation != latest.load(Ordering::SeqCst) {
        return;
    }
    interrupted.store(false, Ordering::SeqCst);
    // A newer keystroke may have set the interrupt just before it was cleared.
    if request.generation != latest.load(Ordering::SeqCst) {
        return;
    }
    let started = Instant::now();
    let stale = || request.generation != latest.load(Ordering::SeqCst);
    // Files an index no longer reads (the old one, once v2 exists) are closed.
    let current: Vec<PathBuf> = request
        .indices
        .iter()
        .map(|index| index.path().to_path_buf())
        .collect();
    connections.retain(|path, _| current.contains(path));
    let mut merged = Matches::new();
    for index in &request.indices {
        let Some(searcher) = searcher_for(connections, index, interrupted) else {
            continue;
        };
        let before = merged.clone();
        let result = index.search_progressive(searcher, &request.needle, &stale, &mut |first| {
            if stale() {
                return;
            }
            let mut answer = before.clone();
            merge(&mut answer, first.clone());
            let _ = done.send(Done {
                needle: request.needle.clone(),
                matches: answer,
                elapsed: started.elapsed(),
                complete: false,
            });
        });
        match result {
            Ok(Some(found)) => merge(&mut merged, found),
            Ok(None) => return,
            Err(error) => {
                crate::perf!("history-search", "failed: {error:#}");
                connections.remove(&index.path().to_path_buf());
            }
        }
    }
    if stale() {
        return;
    }
    let _ = done.send(Done {
        needle: request.needle,
        matches: merged,
        elapsed: started.elapsed(),
        complete: true,
    });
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

    fn wait_for_final(search: &mut PickerSearch) -> Vec<Done> {
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if let Some(done) = search.poll() {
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

    #[test]
    fn a_first_answer_arrives_before_the_complete_one_and_is_a_subset_of_it() {
        let (_dir, index) = index_with_documents(600);
        let mut search = PickerSearch::start();
        search.request("common marker", &[index]);
        assert!(search.awaiting_final());
        let seen = wait_for_final(&mut search);
        let last = seen.last().unwrap();
        assert!(last.complete && last.needle == "common marker");
        assert_eq!(last.matches.len(), 600);
        assert!(!search.awaiting_final());
        assert!(!search.is_pending(Some("common marker")));
        // Polling returns the newest answer, so the early one may be skipped
        // when the UI was slow; when seen it is smaller and in the final.
        for early in seen.iter().filter(|done| !done.complete) {
            assert!(early.matches.len() < last.matches.len());
            assert!(early.matches.keys().all(|id| last.matches.contains_key(id)));
        }
    }

    #[test]
    fn only_the_newest_request_is_answered() {
        let (_dir, index) = index_with_documents(50);
        let mut search = PickerSearch::start();
        search.request("common marker", std::slice::from_ref(&index));
        search.request("flaky Upload", std::slice::from_ref(&index));
        let seen = wait_for_final(&mut search);
        let last = seen.last().unwrap();
        assert_eq!(last.needle, "flaky Upload");
        assert_eq!(last.matches.len(), 1);
        assert!(seen.iter().all(|done| done.needle == "flaky Upload"));
    }

    #[test]
    fn warming_reads_the_file_then_primes_and_does_not_block_a_search() {
        let (_dir, index) = index_with_documents(200);
        let mut search = PickerSearch::start();
        search.warm(std::slice::from_ref(&index));
        search.request("common marker", std::slice::from_ref(&index));
        let seen = wait_for_final(&mut search);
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

    #[test]
    fn read_ahead_counts_the_bytes_and_stops_when_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, vec![7u8; 3 << 20]).unwrap();
        let stop = AtomicBool::new(false);
        assert_eq!(read_ahead(&path, &stop, Instant::now()), 3 << 20);
        stop.store(true, Ordering::Relaxed);
        assert_eq!(read_ahead(&path, &stop, Instant::now()), 0);
        assert_eq!(
            read_ahead(&dir.path().join("missing"), &stop, Instant::now()),
            0
        );
    }
}
