//! Message-text search for the find-session picker, off the UI thread.
//!
//! The dashboard never waits for SQLite while a key is typed: it asks this
//! worker for the newest query, keeps showing the previous answer, and swaps
//! in the new one when it arrives. A query that is no longer the newest is
//! abandoned inside SQLite rather than finished.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use crate::history_index::{HistoryIndex, SearchHit};

pub type Matches = BTreeMap<String, SearchHit>;

struct Request {
    generation: u64,
    needle: String,
    indices: Vec<HistoryIndex>,
}

/// A finished search: `matches` answers exactly `needle`.
pub struct Done {
    pub needle: String,
    pub matches: Matches,
    pub elapsed: std::time::Duration,
}

pub struct PickerSearch {
    requests: Option<Sender<Request>>,
    results: Receiver<Done>,
    latest: Arc<AtomicU64>,
    interrupted: Arc<AtomicBool>,
    requested: Option<String>,
    worker: Option<JoinHandle<()>>,
}

impl PickerSearch {
    pub fn start() -> Self {
        let (request_tx, request_rx) = channel::<Request>();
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
            requested: None,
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
        if let Some(requests) = &self.requests {
            let _ = requests.send(Request {
                generation,
                needle: needle.to_owned(),
                indices: indices.to_vec(),
            });
        }
    }

    /// Forget what was requested, so the same text can be searched again
    /// (after the index changed).
    pub fn forget(&mut self) {
        self.requested = None;
    }

    pub fn is_pending(&self, completed: Option<&str>) -> bool {
        self.requested.is_some() && self.requested.as_deref() != completed
    }

    /// The newest finished search, if any arrived since the last call.
    pub fn poll(&mut self) -> Option<Done> {
        let mut newest = None;
        while let Ok(done) = self.results.try_recv() {
            newest = Some(done);
        }
        newest
    }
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
        self.interrupted.store(true, Ordering::SeqCst);
        self.requests = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn run(
    requests: Receiver<Request>,
    done: Sender<Done>,
    latest: Arc<AtomicU64>,
    interrupted: Arc<AtomicBool>,
) {
    let mut connections: HashMap<PathBuf, rusqlite::Connection> = HashMap::new();
    while let Ok(mut request) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            request = newer;
        }
        if request.generation != latest.load(Ordering::SeqCst) {
            continue;
        }
        interrupted.store(false, Ordering::SeqCst);
        let started = Instant::now();
        let stale = || request.generation != latest.load(Ordering::SeqCst);
        let mut merged = Matches::new();
        let mut abandoned = false;
        for index in &request.indices {
            let key = index.path().to_path_buf();
            if !connections.contains_key(&key) {
                match index.open_searcher(interrupted.clone()) {
                    Ok(db) => {
                        connections.insert(key.clone(), db);
                    }
                    Err(error) => {
                        crate::perf!("history-search", "open failed: {error:#}");
                        continue;
                    }
                }
            }
            let db = &connections[&key];
            match index.search_on(db, &request.needle, &stale) {
                Ok(Some(found)) => merge(&mut merged, found),
                Ok(None) => {
                    abandoned = true;
                    break;
                }
                Err(error) => {
                    crate::perf!("history-search", "failed: {error:#}");
                    connections.remove(&key);
                }
            }
        }
        if abandoned || stale() {
            continue;
        }
        let _ = done.send(Done {
            needle: request.needle,
            matches: merged,
            elapsed: started.elapsed(),
        });
    }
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
