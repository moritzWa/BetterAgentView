//! Recorded quota observations, never token-derived estimates. All disk work
//! belongs to UsageWatcher, not the dashboard event loop or renderer.
use std::path::Path;
use std::time::Duration;

use anyhow::{bail, Result};
use rusqlite::{params, Connection};

use crate::usage::Usage;

const DAY: u64 = 86_400;
const RETENTION: u64 = 30 * DAY;
const SPAN: u64 = 7 * DAY;
const MAX_ROWS: usize = 100_000;
const POLL: u64 = 300;

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Sample {
    pub at: u64,
    pub window: String,
    pub percent: f64,
    pub resets_at: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Deserialize)]
pub struct History {
    /// Only the last seven days are sent to the UI. Disk retains 30 days.
    pub samples: Vec<Sample>,
    #[serde(default)]
    pub persisted: bool,
}

impl History {
    pub(crate) fn capture(
        &mut self,
        store: Option<&mut Store>,
        account: &str,
        usage: &Usage,
        at: u64,
    ) {
        self.observe(usage, at);
        self.persisted = false;
        if let Some(store) = store {
            match store.record(account, usage, at) {
                Ok(samples) => {
                    self.samples = samples;
                    self.persisted = true;
                }
                Err(error) => {
                    crate::perf_log::event("usage_history_error", format_args!("{error}"))
                }
            }
        }
    }

    pub fn observe(&mut self, usage: &Usage, at: u64) {
        self.samples
            .retain(|sample| sample.at >= at.saturating_sub(SPAN) && sample.at <= at);
        for window in &usage.windows {
            if !matches!(window.label, "5h" | "week") || !window.percent.is_finite() {
                continue;
            }
            self.samples
                .retain(|sample| !(sample.window == window.label && sample.at / POLL == at / POLL));
            self.samples.push(Sample {
                at,
                window: window.label.to_owned(),
                percent: window.percent,
                resets_at: window.resets_at,
            });
        }
        self.samples.sort_by_key(|sample| sample.at);
    }

    /// Fixed seven-day axis, 0..100% vertical scale. Empty cells are genuinely
    /// unobserved. A reset/decrease uses a separator, never a connecting line.
    /// Multiple observations in a cell retain the highest observed quota.
    pub fn sparkline(&self, window: &str, now: u64, width: usize) -> String {
        if width == 0 {
            return String::new();
        }
        let start = now.saturating_sub(SPAN);
        let mut cells = vec![None::<f64>; width];
        let mut resets = vec![false; width];
        let mut previous: Option<&Sample> = None;
        for sample in self
            .samples
            .iter()
            .filter(|s| s.window == window && s.at >= start && s.at <= now)
        {
            let slot = ((SPAN - now.saturating_sub(sample.at)) as u128 * width as u128
                / SPAN as u128)
                .min((width - 1) as u128) as usize;
            if let Some(prior) = previous {
                // The live API can round the same reset a second either way.
                // Do not draw a false reset for that timestamp jitter.
                let reset_changed = match (sample.resets_at, prior.resets_at) {
                    (Some(current), Some(previous)) => current.abs_diff(previous) > 60,
                    (current, previous) => current != previous,
                };
                if reset_changed || sample.percent < prior.percent {
                    resets[slot] = true;
                }
            }
            cells[slot] =
                Some(cells[slot].map_or(sample.percent, |value| value.max(sample.percent)));
            previous = Some(sample);
        }
        let bars = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
        cells
            .into_iter()
            .zip(resets)
            .map(|(value, reset)| {
                if reset {
                    '│'
                } else if let Some(value) = value {
                    bars[(value.clamp(0.0, 100.0) / 100.0 * 7.0).round() as usize]
                } else {
                    ' '
                }
            })
            .collect()
    }

    pub fn count(&self, window: &str) -> usize {
        self.samples.iter().filter(|s| s.window == window).count()
    }

    pub fn latest(&self, window: &str) -> Option<u64> {
        self.samples
            .iter()
            .filter(|s| s.window == window)
            .map(|s| s.at)
            .max()
    }
}

pub(crate) struct Store {
    connection: Connection,
}

impl Store {
    pub fn open_default() -> Result<Self> {
        let base = crate::fs_util::xdg_home("XDG_STATE_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|home| std::path::PathBuf::from(home).join(".local/state"))
            })
            .ok_or_else(|| anyhow::anyhow!("no state directory"))?;
        Self::open(&base.join("agentview/quota-history"))
    }

    fn open(directory: &Path) -> Result<Self> {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(directory)?;
        let metadata = std::fs::symlink_metadata(directory)?;
        if !metadata.is_dir() {
            bail!("history directory is not a directory");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                bail!("history directory is not private");
            }
        }
        let path = directory.join("observations.db");
        // Precreate with owner-only permissions. SQLite journals inherit the
        // database mode and remain inside the private directory.
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(_) => (),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(error) => return Err(error.into()),
        }
        let metadata = std::fs::symlink_metadata(&path)?;
        if !metadata.is_file() {
            bail!("history is not a regular file");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o077 != 0 {
                bail!("history file is not private");
            }
        }
        let connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_millis(100))?;
        connection.execute_batch(
            "PRAGMA journal_mode=DELETE;
            PRAGMA synchronous=NORMAL;
            PRAGMA max_page_count=4096;
            CREATE TABLE IF NOT EXISTS observations (
                account TEXT NOT NULL,
                window TEXT NOT NULL,
                bucket INTEGER NOT NULL,
                at INTEGER NOT NULL,
                percent REAL NOT NULL,
                resets_at INTEGER,
                PRIMARY KEY (account, window, bucket)
            );
            CREATE INDEX IF NOT EXISTS observations_time ON observations(at);",
        )?;
        Ok(Self { connection })
    }

    pub fn record(&mut self, account: &str, usage: &Usage, at: u64) -> Result<Vec<Sample>> {
        // A transaction serializes dashboard writers. Sampling the same
        // account twice in one poll bucket replaces rather than duplicates it.
        let transaction = self.connection.transaction()?;
        transaction.execute(
            "DELETE FROM observations WHERE at < ?1",
            [at.saturating_sub(RETENTION)],
        )?;
        for window in &usage.windows {
            if !matches!(window.label, "5h" | "week") || !window.percent.is_finite() {
                continue;
            }
            transaction.execute(
                "INSERT INTO observations (account, window, bucket, at, percent, resets_at)
                VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                ON CONFLICT(account, window, bucket) DO UPDATE SET
                    at=excluded.at, percent=excluded.percent, resets_at=excluded.resets_at
                WHERE excluded.at >= observations.at",
                params![
                    account,
                    window.label,
                    at / POLL,
                    at,
                    window.percent,
                    window.resets_at
                ],
            )?;
        }
        transaction.execute(
            "DELETE FROM observations WHERE rowid IN
            (SELECT rowid FROM observations ORDER BY at DESC LIMIT -1 OFFSET ?1)",
            [MAX_ROWS],
        )?;
        transaction.commit()?;
        let mut statement = self.connection.prepare(
            "SELECT at, window, percent, resets_at FROM observations
            WHERE account=?1 AND at>=?2 AND at<=?3 ORDER BY at",
        )?;
        let rows = statement.query_map(params![account, at.saturating_sub(SPAN), at], |row| {
            Ok(Sample {
                at: row.get(0)?,
                window: row.get(1)?,
                percent: row.get(2)?,
                resets_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Window;

    fn usage(percent: f64) -> Usage {
        Usage {
            provider: "claude",
            login_command: None,
            windows: vec![
                Window {
                    label: "5h",
                    percent,
                    resets_at: Some(200_000),
                },
                Window {
                    label: "week",
                    percent: percent / 2.0,
                    resets_at: Some(700_000),
                },
            ],
        }
    }

    #[test]
    fn quota_history_survives_restart_and_records_unchanged_observations() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("private");
        {
            let mut store = Store::open(&path).unwrap();
            assert_eq!(
                store
                    .record("account-a", &usage(20.0), 100_000)
                    .unwrap()
                    .len(),
                2
            );
        }
        let mut store = Store::open(&path).unwrap();
        let samples = store.record("account-a", &usage(20.0), 100_300).unwrap();
        assert_eq!(samples.len(), 4);
        assert!(samples.iter().any(|s| s.at == 100_000 && s.percent == 20.0));
        // A second dashboard's same-bucket poll is not a duplicate sample.
        assert_eq!(
            store
                .record("account-a", &usage(21.0), 100_301)
                .unwrap()
                .len(),
            4
        );
        // A delayed older poll must not overwrite a newer sample.
        let samples = store.record("account-a", &usage(5.0), 100_300).unwrap();
        let latest: f64 = store.connection.query_row(
            "SELECT percent FROM observations WHERE account='account-a' AND window='5h' ORDER BY at DESC LIMIT 1",
            [], |row| row.get(0)).unwrap();
        assert_eq!(latest, 21.0);
        assert_eq!(samples.len(), 2); // Future samples are not sent to this older reader.
    }

    #[test]
    fn quota_history_accounts_are_separate_even_with_same_display_label() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("private")).unwrap();
        store.record("profile-a", &usage(20.0), 100_000).unwrap();
        let samples = store.record("profile-b", &usage(80.0), 100_300).unwrap();
        assert_eq!(samples.len(), 2);
        assert_eq!(samples[0].percent, 80.0);
        let samples = store.record("profile-a", &usage(21.0), 100_600).unwrap();
        assert_eq!(samples.len(), 4);
        assert!(!samples.iter().any(|s| s.percent == 80.0));
    }

    #[test]
    fn quota_history_prunes_retention_and_bounds_ui_payload() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("private")).unwrap();
        store.record("a", &usage(20.0), 100_000).unwrap();
        store.record("a", &usage(30.0), 100_000 + 8 * DAY).unwrap();
        let count: i64 = store
            .connection
            .query_row("SELECT count(*) FROM observations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 4); // Old samples remain durable, but not in the 7d UI payload.
        let samples = store
            .record("a", &usage(40.0), 100_000 + RETENTION + 1)
            .unwrap();
        assert_eq!(samples.len(), 2);
        let count: i64 = store
            .connection
            .query_row("SELECT count(*) FROM observations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 4); // The earliest pair was expired.
    }

    #[test]
    fn quota_history_has_global_row_and_file_size_limits() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("private")).unwrap();
        store
            .connection
            .execute_batch(&format!(
                "WITH RECURSIVE n(x) AS (
            SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x < {})
            INSERT INTO observations SELECT 'a', '5h', x, x, 20, 200000 FROM n;",
                MAX_ROWS + 2
            ))
            .unwrap();
        store
            .record("b", &usage(40.0), MAX_ROWS as u64 + 300)
            .unwrap();
        let count: usize = store
            .connection
            .query_row("SELECT count(*) FROM observations", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, MAX_ROWS);
        let max_pages: u64 = store
            .connection
            .query_row("PRAGMA max_page_count", [], |r| r.get(0))
            .unwrap();
        assert_eq!(max_pages, 4096);
    }

    #[test]
    fn quota_history_storage_errors_preserve_live_samples() {
        let directory = tempfile::tempdir().unwrap();
        let mut store = Store::open(&directory.path().join("private")).unwrap();
        store
            .connection
            .execute_batch("PRAGMA query_only=ON")
            .unwrap();
        let mut history = History::default();
        history.capture(Some(&mut store), "a", &usage(45.0), 100_000);
        assert!(!history.persisted);
        assert_eq!(history.samples.len(), 2);
        assert_eq!(history.samples[0].percent, 45.0);
        history.capture(None, "a", &usage(60.0), 100_300);
        assert_eq!(history.samples.len(), 4);
    }

    #[test]
    fn quota_history_rejects_corrupt_storage_without_touching_usage() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("private");
        drop(Store::open(&path).unwrap());
        std::fs::write(path.join("observations.db"), b"broken database").unwrap();
        assert!(Store::open(&path).is_err());
        let mut history = History::default();
        history.capture(None, "a", &usage(30.0), 100_000);
        assert_eq!(history.samples.len(), 2);
    }

    #[cfg(unix)]
    #[test]
    fn quota_history_permissions_are_private_and_symlinks_rejected() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("private");
        let mut store = Store::open(&path).unwrap();
        store.record("a", &usage(10.0), 100_000).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(path.join("observations.db"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        store
            .connection
            .execute_batch("BEGIN IMMEDIATE; UPDATE observations SET percent=11;")
            .unwrap();
        assert_eq!(
            std::fs::metadata(path.join("observations.db-journal"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        store.connection.execute_batch("ROLLBACK").unwrap();
        drop(store);
        let link = directory.path().join("link");
        symlink(&path, &link).unwrap();
        assert!(Store::open(&link).is_err());
        let other = directory.path().join("other");
        std::fs::create_dir(&other).unwrap();
        std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o700)).unwrap();
        symlink(path.join("observations.db"), other.join("observations.db")).unwrap();
        assert!(Store::open(&other).is_err());
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(Store::open(&path).is_err());
    }

    #[test]
    fn quota_history_sparkline_keeps_gaps_resets_and_fixed_scale() {
        let now = 1_000_000;
        let start = now - SPAN;
        let sample = |offset, percent, resets_at| Sample {
            at: start + offset,
            window: "5h".into(),
            percent,
            resets_at,
        };
        let history = History {
            persisted: true,
            samples: vec![
                sample(0, 0.0, Some(150_000)),
                sample(7 * 3600, 100.0, Some(150_000)),
                sample(14 * 3600, 5.0, Some(168_000)),
                sample(SPAN, 50.0, Some(220_000)),
            ],
        };
        let chars: Vec<_> = history.sparkline("5h", now, 24).chars().collect();
        assert_eq!(chars.len(), 24);
        assert_eq!(chars[0], '▁');
        assert_eq!(chars[1], '█');
        assert_eq!(chars[2], '│');
        assert!(chars[3..23].iter().all(|c| *c == ' '));
        assert_eq!(chars[23], '│');
        assert_eq!(history.sparkline("week", now, 8), "        ");
        assert_eq!(history.sparkline("5h", now, 0), "");
    }

    #[test]
    fn quota_history_reset_timestamp_jitter_does_not_invent_a_reset() {
        let mut history = History::default();
        let mut current = usage(100.0);
        history.observe(&current, 100_000);
        current.windows[0].resets_at = Some(199_999);
        history.observe(&current, 100_300);
        assert!(!history.sparkline("5h", 100_300, 24).contains('│'));
        current.windows[0].resets_at = Some(218_000);
        history.observe(&current, 100_600);
        assert!(history.sparkline("5h", 100_600, 24).contains('│'));
    }

    #[test]
    fn quota_history_has_no_synthetic_backfill_and_keeps_spikes() {
        let mut history = History::default();
        history.observe(&usage(100.0), 100_000);
        history.observe(&usage(100.0), 100_300);
        let rendered = history.sparkline("5h", 100_300, 24);
        assert_eq!(rendered.chars().filter(|c| *c != ' ').count(), 1);
        assert!(rendered.ends_with('█'));
        let mut invalid = usage(f64::NAN);
        invalid.windows.push(Window {
            label: "month",
            percent: 10.0,
            resets_at: None,
        });
        history.observe(&invalid, 100_600);
        assert_eq!(history.samples.len(), 4);
        history.observe(&usage(10.0), 100_600 + SPAN + 1);
        assert_eq!(history.samples.len(), 2);
    }
}
