//! Answers `opencode db <sql> --format tsv` by reading OpenCode's SQLite file
//! in-process. Starting the OpenCode CLI costs about half a second per query,
//! while the queries themselves take milliseconds, so every refresh paid
//! mostly for process startup. Any command this cannot answer, or any query
//! that fails to open or prepare, still runs the real CLI.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::perf;
use crate::process::{CommandOutput, CommandRequest, CommandRunner};

/// Use the originating session's directory, not shell cwd or artifact location.
#[cfg(target_os = "macos")]
pub(crate) fn artifact_session_directory(program: &str, id: &str) -> Result<PathBuf> {
    let runner = DirectDbRunner::new(Arc::new(crate::process::ProcessRunner), program.to_owned());
    let path = runner
        .path()
        .ok_or_else(|| anyhow!("OpenCode database not found"))?;
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.busy_timeout(Duration::from_secs(1))?;
    for (table, query) in [
        ("session_v2", "SELECT directory FROM session_v2 WHERE id=?1"),
        ("session", "SELECT directory FROM session WHERE id=?1"),
    ] {
        let exists: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |row| row.get(0),
        )?;
        if exists {
            if let Some(directory) = db
                .query_row(query, [id], |row| row.get::<_, String>(0))
                .optional()?
            {
                return Ok(PathBuf::from(directory));
            }
        }
    }
    bail!("originating OpenCode session was not found")
}

pub(super) struct DirectDbRunner {
    inner: Arc<dyn CommandRunner>,
    program: String,
    /// Resolved by the CLI (`db path` on V1, `debug paths db` on V2), so
    /// release channels and `OPENCODE_DB` follow the selected executable.
    path: OnceLock<Option<PathBuf>>,
    cancelled: Arc<AtomicBool>,
}

impl DirectDbRunner {
    pub(super) fn new(inner: Arc<dyn CommandRunner>, program: String) -> Self {
        Self {
            inner,
            program,
            path: OnceLock::new(),
            cancelled: Arc::default(),
        }
    }

    fn path(&self) -> Option<&PathBuf> {
        self.path
            .get_or_init(|| {
                let started = Instant::now();
                let path = self.resolve_path();
                perf!(
                    "opencode-db",
                    "path took={} path={path:?}",
                    crate::perf_log::ms(started.elapsed())
                );
                path
            })
            .as_ref()
    }

    fn resolve_path(&self) -> Option<PathBuf> {
        let key = path_cache_key(&self.program);
        if let Some(key) = &key {
            if let Some(path) = read_cached_path(key) {
                return Some(path);
            }
        }
        let path = self.resolve_path_with_cli();
        if let (Some(key), Some(path)) = (&key, &path) {
            write_cached_path(key, path);
        }
        path
    }

    fn resolve_path_with_cli(&self) -> Option<PathBuf> {
        for args in [vec!["db", "path"], vec!["debug", "paths", "db"]] {
            let mut request = CommandRequest::new(
                self.program.clone(),
                args.into_iter().map(str::to_owned).collect(),
            );
            request.timeout = Duration::from_secs(8);
            let Ok(output) = self.inner.run(&request) else {
                continue;
            };
            if output.status == 0 {
                if let Ok(text) = output.stdout_text() {
                    let path = PathBuf::from(text.trim());
                    if path.is_absolute() && path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
        None
    }

    /// Record listings (one `record` column, which every discovery query is)
    /// read V2 and unmigrated V1 sessions in two passes and append the V1
    /// rows. A V1 pass that fails or runs out of time costs only its own rows,
    /// so stray V1 rows can never empty the list. Other queries, such as
    /// aggregates, read both through the combined views.
    fn query(&self, sql: &str, timeout: Duration) -> Result<Query> {
        let started = Instant::now();
        let first = self.query_with(sql, timeout, Projection::V2Only)?;
        let Answer {
            query: Query::Rows(rows),
            legacy: true,
            ..
        } = first
        else {
            return Ok(first.query);
        };
        if !first.record_listing {
            return Ok(self.query_with(sql, timeout, Projection::Combined)?.query);
        }
        let remaining = timeout.saturating_sub(started.elapsed());
        match self.query_with(sql, remaining, Projection::LegacyOnly) {
            Ok(Answer {
                query: Query::Rows(legacy),
                ..
            }) => {
                if rows.is_empty() {
                    return Ok(Query::Rows(legacy));
                }
                // Both passes print the same header; keep the first.
                let mut out = rows;
                if let Some((_, body)) = legacy.split_once('\n') {
                    out.push_str(body);
                }
                Ok(Query::Rows(out))
            }
            Ok(_) => Ok(Query::Rows(rows)),
            Err(error) => {
                perf!(
                    "opencode-db",
                    "legacy-pass skipped after={} error={error:#}",
                    crate::perf_log::ms(started.elapsed())
                );
                Ok(Query::Rows(rows))
            }
        }
    }

    fn query_with(&self, sql: &str, timeout: Duration, projection: Projection) -> Result<Answer> {
        let path = self
            .path()
            .ok_or_else(|| anyhow!("OpenCode database path is unknown"))?;
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|error| anyhow!("open {}: {error}", path.display()))?;
        db.busy_timeout(Duration::from_secs(2))?;
        self.bound_query(&db, timeout);
        let views = install_views(&db, projection)?;
        let v2 = views.v2;
        // V2's chronological order is seq, not the message ID or wall clock.
        let sql = if v2 {
            let sql = if projection == Projection::V2Only {
                native_metadata_sql(sql)
            } else {
                sql.to_owned()
            };
            sql.replace(
                "ORDER BY m.time_created DESC, m.id DESC",
                "ORDER BY m.sort_seq DESC, m.id DESC",
            )
            .replace(
                "ORDER BY m2.time_created DESC, m2.id DESC",
                "ORDER BY m2.sort_seq DESC, m2.id DESC",
            )
        } else {
            sql.to_owned()
        };
        let mut statement = match db.prepare(&sql) {
            Ok(statement) => statement,
            Err(error) => {
                return Ok(Answer {
                    query: Query::Unsupported(error.to_string()),
                    legacy: views.legacy,
                    record_listing: false,
                })
            }
        };
        let record_listing = statement.column_count() == 1
            && statement.column_name(0).is_ok_and(|name| name == "record");
        Ok(Answer {
            query: Query::Rows(render_tsv(&mut statement)?),
            legacy: views.legacy,
            record_listing,
        })
    }

    fn bound_query(&self, db: &Connection, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let cancelled = self.cancelled.clone();
        db.progress_handler(
            10_000,
            Some(move || cancelled.load(Ordering::SeqCst) || Instant::now() >= deadline),
        );
    }

    /// Keep the existing transcript renderer's V1-shaped input while reading
    /// V2 locally. No server is started by `session export` as a side effect.
    fn export_v2(&self, id: &str, timeout: Duration) -> Result<Option<String>> {
        let Some(path) = self.path() else {
            return Ok(None);
        };
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.busy_timeout(Duration::from_secs(2))?;
        self.bound_query(&db, timeout);
        if !has_table(&db, "session_v2")? {
            return Ok(None);
        }
        if !db.query_row(
            "SELECT EXISTS(SELECT 1 FROM session_v2 WHERE id=?1)",
            [id],
            |r| r.get::<_, bool>(0),
        )? {
            // A V2 executable has no V1 `export` command. Unmigrated history
            // alongside V2 must therefore also be inspectable locally.
            if !has_table(&db, "session")?
                || !db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM main.session WHERE id=?1)",
                    [id],
                    |r| r.get::<_, bool>(0),
                )?
            {
                return Ok(None);
            }
            let mut statement = db.prepare("SELECT json_object('info', json(m.data), 'parts', json((SELECT json_group_array(json(p.data)) FROM main.part p WHERE p.message_id=m.id))) FROM main.message m WHERE m.session_id=?1 ORDER BY m.time_created, m.id")?;
            let records = statement.query_map([id], |row| row.get::<_, String>(0))?;
            let mut messages = Vec::new();
            for record in records {
                messages.push(serde_json::from_str::<serde_json::Value>(&record?)?);
            }
            return Ok(Some(serde_json::json!({"messages":messages}).to_string()));
        }
        let mut statement =
            db.prepare("SELECT type, data FROM session_message WHERE session_id=?1 ORDER BY seq")?;
        let mut rows = statement.query([id])?;
        let mut messages = Vec::new();
        while let Some(row) = rows.next()? {
            let kind: String = row.get(0)?;
            let data: serde_json::Value = serde_json::from_str(&row.get::<_, String>(1)?)?;
            let parts = match kind.as_str() {
                "user" | "synthetic" | "system" => {
                    vec![serde_json::json!({"type":"text", "text":data["text"]})]
                }
                "assistant" => data["content"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|part| part["type"] == "text")
                    .cloned()
                    .collect(),
                _ => continue,
            };
            messages.push(serde_json::json!({"info":{"role":kind}, "parts":parts}));
        }
        Ok(Some(serde_json::json!({"messages":messages}).to_string()))
    }
}

/// Asking the CLI where the database is starts the whole OpenCode runtime,
/// about 0.1 to 0.25 s, on every launch. The answer only changes with the
/// executable or the OpenCode and XDG environment, so it is kept on disk under
/// a key made of both. A cached path that is no longer a file is ignored.
fn path_cache_key(program: &str) -> Option<String> {
    use std::hash::{Hash, Hasher};
    if cfg!(test) {
        return None;
    }
    let executable = if program.contains('/') {
        PathBuf::from(program)
    } else {
        std::env::split_paths(&std::env::var_os("PATH")?)
            .map(|dir| dir.join(program))
            .find(|candidate| candidate.is_file())?
    };
    let metadata = std::fs::metadata(&executable).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    let mut environment = std::env::vars()
        .filter(|(name, _)| {
            name.starts_with("OPENCODE") || name.starts_with("XDG_") || name == "HOME"
        })
        .collect::<Vec<_>>();
    environment.sort();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    environment.hash(&mut hasher);
    Some(format!(
        "{}|{modified}|{}|{:x}",
        executable.display(),
        metadata.len(),
        hasher.finish()
    ))
}

fn path_cache_file() -> Option<PathBuf> {
    let base = match crate::fs_util::xdg_home("XDG_STATE_HOME") {
        Some(state) => PathBuf::from(state),
        None => PathBuf::from(std::env::var_os("HOME")?).join(".local/state"),
    };
    Some(base.join("agentview").join("opencode-db-path.json"))
}

fn read_cached_path(key: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(path_cache_file()?).ok()?;
    let entries: BTreeMap<String, String> = serde_json::from_str(&text).ok()?;
    let path = PathBuf::from(entries.get(key)?);
    (path.is_absolute() && path.is_file()).then_some(path)
}

fn write_cached_path(key: &str, path: &std::path::Path) {
    let Some(file) = path_cache_file() else {
        return;
    };
    let mut entries: BTreeMap<String, String> = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    // Executables are rebuilt often; keep the file from growing without bound.
    if entries.len() > 16 {
        entries.clear();
    }
    entries.insert(key.to_owned(), path.display().to_string());
    let _ = crate::fs_util::write_private_json(&file, &entries);
}

fn has_table(db: &Connection, name: &str) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |row| row.get(0),
    )?)
}

/// One exchange of a session: what the person wrote and how the agent ended
/// its turn. Tool calls, scripts and the narration between them are left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionTurn {
    pub you: String,
    /// The last assistant message of the exchange.
    pub it: String,
    /// Every assistant message of the exchange, oldest first, `it` last. A
    /// detailed answer can be followed by a short status message, such as the
    /// reply to a background-shell notification.
    pub replies: Vec<String>,
}

/// The last `turns` exchanges of a session, oldest first, read straight from
/// OpenCode's database: any session, owned or not, with its full history.
pub(crate) fn recent_turns(
    executable: &str,
    session_id: &str,
    turns: usize,
) -> Result<Vec<SessionTurn>> {
    let (db, _) = open_read_only(executable)?;
    db.busy_timeout(Duration::from_secs(2))?;
    recent_turns_from_db(&db, session_id, turns)
}

fn recent_turns_from_db(
    db: &Connection,
    session_id: &str,
    turns: usize,
) -> Result<Vec<SessionTurn>> {
    read_turns(db, session_id, turns, false)
}

fn read_turns(
    db: &Connection,
    session_id: &str,
    turns: usize,
    completion: bool,
) -> Result<Vec<SessionTurn>> {
    let mut limit = 240_i64;
    loop {
        let (rows, raw) = text_rows_for(db, session_id, limit, completion)?;
        let found = if completion {
            completion_turns(&rows)
        } else {
            turns_from_rows(&rows)
        };
        let exhausted = raw < limit || limit >= 4_000;
        // One more than asked for: the oldest may have lost its question.
        if found.len() > turns || exhausted {
            let skip = found.len().saturating_sub(turns);
            return Ok(found.into_iter().skip(skip).collect());
        }
        limit *= 4;
    }
}

struct TextRow {
    role: String,
    text: String,
}

/// Scope plus the latest exchanges, never reasoning, tool output or compaction.
pub(crate) fn completion_context(executable: &str, session_id: &str) -> Result<String> {
    let (db, _) = open_read_only(executable)?;
    completion_context_from_db(&db, session_id)
}

fn completion_context_from_db(db: &Connection, session_id: &str) -> Result<String> {
    let v2 = has_table(db, "session_v2")?
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM main.session_v2 WHERE id = ?1)",
            [session_id],
            |row| row.get::<_, bool>(0),
        )?;
    let scope: Option<String> = if v2 {
        db.query_row(
            "SELECT json_extract(data, '$.text') FROM main.session_message
             WHERE session_id = ?1 AND type = 'user' ORDER BY seq LIMIT 1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten()
    } else {
        db.query_row(
            "SELECT group_concat(json_extract(p.data, '$.text'), char(10)) FROM main.part p
             WHERE p.message_id = (SELECT id FROM main.message WHERE session_id = ?1
                AND json_extract(data, '$.role') = 'user' ORDER BY time_created, id LIMIT 1)
             AND json_extract(p.data, '$.type') = 'text'
             AND COALESCE(json_extract(p.data, '$.synthetic'), 0) = 0",
            [session_id],
            |row| row.get(0),
        )
        .optional()?
        .flatten()
    };
    let turns = read_turns(db, session_id, 2, true)?;
    // A tool-only/attachment-only turn still exists even without visible text.
    if turns.is_empty() && text_rows(db, session_id, 1)?.1 == 0 {
        return Err(crate::completion::NoConversation.into());
    }
    // Do not classify a stale reply when the newest user has not been answered.
    if !turns.last().is_some_and(|turn| !turn.it.is_empty()) {
        return Err(crate::completion::MissingFinalReply.into());
    }
    Ok(crate::completion::evidence(
        scope.as_deref().unwrap_or_default(),
        &turns,
    ))
}

/// Text of the newest `limit` messages, one row per message, oldest first,
/// and how many messages that was. Reads the tables themselves: the
/// compatibility views are too slow to plan for a lookup in one session.
fn text_rows(db: &Connection, session_id: &str, limit: i64) -> Result<(Vec<TextRow>, i64)> {
    text_rows_for(db, session_id, limit, false)
}

fn text_rows_for(
    db: &Connection,
    session_id: &str,
    limit: i64,
    completion: bool,
) -> Result<(Vec<TextRow>, i64)> {
    let in_v2 = has_table(db, "session_v2")?
        && db.query_row(
            "SELECT EXISTS(SELECT 1 FROM main.session_v2 WHERE id = ?1)",
            [session_id],
            |row| row.get::<_, bool>(0),
        )?;
    let mut rows: Vec<TextRow> = Vec::new();
    if in_v2 {
        // Older imported V2 stores predate revert metadata.
        let has_revert = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('session_v2') WHERE name = 'revert')",
            [],
            |row| row.get::<_, bool>(0),
        )?;
        let visible = if has_revert {
            "AND seq < COALESCE((SELECT r.seq FROM main.session_message r JOIN main.session_v2 s ON s.id = r.session_id WHERE s.id = ?1 AND r.id = json_extract(s.revert, '$.messageID')), 9007199254740991)"
        } else {
            ""
        };
        // Older V2 databases embed content in the message. Current ones keep
        // the payload in session_part and leave an empty content array behind.
        let split_text = if has_table(db, "session_part")? {
            ", (SELECT group_concat(text, char(10)) FROM (
                SELECT json_extract(p.data, '$.text') AS text
                FROM main.session_part p
                WHERE p.message_id = m.id AND p.type = 'text'
                  AND COALESCE(json_extract(p.data, '$.synthetic'), 0) = 0
                  AND COALESCE(json_extract(p.data, '$.state.phase'), '') != 'commentary'
                ORDER BY p.ordinal
            ))"
        } else {
            ""
        };
        // Marker only: never read the synthetic notification payload. A stop
        // before it is the actual answer to the human, not tool narration.
        // A message from another agent is different: it is a request the
        // session then answers, so it starts an exchange and its text is kept.
        let roles = if completion {
            "'user','assistant','synthetic'"
        } else {
            "'user','assistant'"
        };
        let role = if completion {
            "CASE WHEN type='assistant' AND json_extract(data,'$.finish')='stop' THEN 'final'
                  WHEN type='synthetic' AND json_extract(data,'$.metadata.peerMessage') IS NOT NULL THEN 'user'
                  ELSE type END"
        } else {
            "type"
        };
        let synthetic_text = if completion {
            "CASE WHEN json_extract(data,'$.metadata.peerMessage') IS NOT NULL
                  THEN json_extract(data, '$.text') ELSE '' END"
        } else {
            "''"
        };
        let mut statement = db.prepare(&format!(
            "SELECT {role},
                    CASE type WHEN 'synthetic' THEN {synthetic_text} WHEN 'user' THEN json_extract(data, '$.text')
                    ELSE COALESCE((SELECT group_concat(json_extract(c.value, '$.text'), char(10))
                          FROM json_each(data, '$.content') c
                           WHERE json_extract(c.value, '$.type') = 'text'
                             AND COALESCE(json_extract(c.value, '$.synthetic'), 0) = 0
                             AND COALESCE(json_extract(c.value, '$.state.phase'), '') != 'commentary'){split_text}, '') END
             FROM main.session_message m
              WHERE session_id = ?1 AND type IN ({roles})
                {visible}
              ORDER BY seq DESC LIMIT ?2"
        ))?;
        let mut query = statement.query(rusqlite::params![session_id, limit])?;
        while let Some(row) = query.next()? {
            rows.push(TextRow {
                role: row.get(0)?,
                text: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
            });
        }
    } else if has_table(db, "message")? && has_table(db, "part")? {
        let mut messages = db.prepare(
            "SELECT id, json_extract(data, '$.role') FROM main.message
             WHERE session_id = ?1 ORDER BY time_created DESC, id DESC LIMIT ?2",
        )?;
        let mut parts = db.prepare(
            "SELECT json_extract(data, '$.text') FROM main.part
             WHERE message_id = ?1 AND json_extract(data, '$.type') = 'text'
               AND COALESCE(json_extract(data, '$.synthetic'), 0) = 0
             ORDER BY id",
        )?;
        let mut query = messages.query(rusqlite::params![session_id, limit])?;
        while let Some(row) = query.next()? {
            let id: String = row.get(0)?;
            let role: Option<String> = row.get(1)?;
            let text = parts
                .query_map([&id], |part| part.get::<_, Option<String>>(0))?
                .filter_map(|part| part.ok().flatten())
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            rows.push(TextRow {
                role: role.unwrap_or_default(),
                text,
            });
        }
    }
    let raw = rows.len() as i64;
    rows.reverse();
    Ok((rows, raw))
}

/// Join a human-facing final answer with its latest notification follow-up.
/// Both can contain a real blocker. Reset at every user boundary.
fn completion_turns(rows: &[TextRow]) -> Vec<SessionTurn> {
    let mut turns = turns_from_rows(rows);
    let Some(turn) = turns.last_mut() else {
        return turns;
    };
    let start = rows
        .iter()
        .rposition(|r| r.role == "user")
        .map_or(0, |i| i + 1);
    let exchange = &rows[start..];
    if let Some(wake) = exchange.iter().position(|r| r.role == "synthetic") {
        if let Some(answer) = exchange[..wake]
            .last()
            .filter(|r| r.role == "final" && !r.text.trim().is_empty())
        {
            if exchange[wake + 1..]
                .iter()
                .any(|r| r.role == "final" && !r.text.trim().is_empty())
            {
                turn.it = format!(
                    "Answer to the user: {}
Later assistant follow-up: {}",
                    crate::completion::excerpt(&answer.text, 950),
                    crate::completion::excerpt(&turn.it, 780)
                );
            }
        }
    }
    turns
}

fn turns_from_rows(rows: &[TextRow]) -> Vec<SessionTurn> {
    let mut turns: Vec<SessionTurn> = Vec::new();
    for row in rows {
        let text = row.text.trim();
        if text.is_empty() {
            continue;
        }
        match row.role.as_str() {
            "user" => turns.push(SessionTurn {
                you: text.to_owned(),
                ..SessionTurn::default()
            }),
            "assistant" | "final" => {
                // A bounded read (or imported history) may start after the
                // question. Never discard a reply just because it is missing.
                if turns.is_empty() {
                    turns.push(SessionTurn::default());
                }
                if let Some(turn) = turns.last_mut() {
                    turn.it = text.to_owned();
                    turn.replies.push(text.to_owned());
                }
            }
            _ => {}
        }
    }
    turns
}

/// Shared local read path for callers that previously spawned `opencode db`.
/// The boolean identifies V2-capable stores; the returned connection already
/// has the V1/V2 projections installed. No server is started and the connection
/// cannot write to OpenCode's store. Bound work like the other discovery probes.
pub(crate) fn open_read_only(executable: &str) -> Result<(Connection, bool)> {
    let runner = DirectDbRunner::new(
        Arc::new(crate::process::ProcessRunner),
        executable.to_owned(),
    );
    let path = runner
        .path()
        .ok_or_else(|| anyhow!("OpenCode database path is unknown"))?;
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(100))?;
    runner.bound_query(&db, Duration::from_secs(4));
    let v2 = install_compatibility_views(&db)?;
    Ok((db, v2))
}

/// Top-level sessions that own one of `ids`. A subagent is its own session
/// (`parent_id` set) and is not a dashboard row, so the row the user sees is
/// the root. Empty under unit tests: resolving the database shells out to the
/// developer's live OpenCode.
pub(crate) fn subagent_parents(executable: &str, ids: &BTreeSet<String>) -> BTreeSet<String> {
    if cfg!(test) || ids.is_empty() {
        return BTreeSet::new();
    }
    let Some(db) = open_history(executable) else {
        return BTreeSet::new();
    };
    working_subagent_parents(&db, ids)
}

/// Parents kept working by `ids`, leaving out the memory plugin's
/// housekeeping sessions: the plugin forks one after nearly every turn to save
/// a memory, and that is not work the user is waiting on. Their titles start
/// with `opencode-memory ` (the same prefix as the listing query's `child`).
fn working_subagent_parents(db: &Connection, ids: &BTreeSet<String>) -> BTreeSet<String> {
    let working = ids
        .iter()
        .filter(|id| !is_memory_housekeeping(db, id))
        .cloned()
        .collect();
    ancestor_roots(db, &working)
}

fn is_memory_housekeeping(db: &Connection, id: &str) -> bool {
    ["session_v2", "session"].into_iter().any(|table| {
        db.query_row(
            &format!(
                "SELECT COALESCE(title, '') LIKE 'opencode-memory %' FROM {table} WHERE id=?1"
            ),
            [id],
            |row| row.get::<_, bool>(0),
        )
        .unwrap_or(false)
    })
}

/// `id -> root` for every id in `ids` that is a subagent. The root is the
/// dashboard row. Empty under unit tests, same as [`subagent_parents`].
pub(crate) fn subagent_root_by_id(
    executable: &str,
    ids: &BTreeSet<String>,
) -> BTreeMap<String, String> {
    if cfg!(test) || ids.is_empty() {
        return BTreeMap::new();
    }
    let Some(db) = open_history(executable) else {
        return BTreeMap::new();
    };
    root_by_id(&db, ids)
}

/// Only failures newer than every ancestor's latest turn boundary remain
/// unhandled. Query the owned trees, not the entire transcript or job history.
pub(crate) fn failed_subagent_parents(
    executable: &str,
    ids: &BTreeSet<String>,
    jobs: &serde_json::Value,
) -> BTreeSet<String> {
    if cfg!(test) || ids.is_empty() {
        return BTreeSet::new();
    }
    open_history(executable)
        .and_then(|db| failed_subagent_parents_in(&db, ids, jobs).ok())
        .unwrap_or_default()
}

fn failed_subagent_parents_in(
    db: &Connection,
    ids: &BTreeSet<String>,
    jobs: &serde_json::Value,
) -> Result<BTreeSet<String>> {
    let mut query = db.prepare(
        "WITH RECURSIVE tree(root,id,boundary,path,failed) AS (
          SELECT id,id,MAX(COALESCE(time_busy,0),COALESCE(time_idle,0)),json_array(id),0
          FROM session_v2 WHERE id IN (SELECT value FROM json_each(?1))
            AND COALESCE(title,'') NOT LIKE 'opencode-memory %'
            AND COALESCE(json_type(metadata,'$.report'),'')!='false'
            AND substr(id,1,8)!='ses_aut_'
            AND NOT (COALESCE(json_extract(metadata,'$.codemodeAgent.childID'),'')=id
              AND COALESCE(json_type(metadata,'$.codemodeAgent.structured'),'') IN ('true','false'))
          UNION ALL
          SELECT tree.root,child.id,MAX(tree.boundary,COALESCE(child.time_busy,0),COALESCE(child.time_idle,0)),json_insert(tree.path,'$[#]',child.id),
            (child.idle_outcome='failed' AND child.time_idle>tree.boundary AND child.time_idle>=COALESCE(child.time_busy,0))
            OR (json_extract(?2,'$.'||json_quote(child.id)||'.parent')=child.parent_id
              AND json_extract(?2,'$.'||json_quote(child.id)||'.completed')>tree.boundary
              AND json_extract(?2,'$.'||json_quote(child.id)||'.completed')>=MAX(COALESCE(child.time_busy,0),COALESCE(child.time_idle,0)))
          FROM tree JOIN session_v2 child ON child.parent_id=tree.id
          WHERE NOT EXISTS(SELECT 1 FROM json_each(tree.path) WHERE value=child.id)
            AND child.time_archived IS NULL
            AND COALESCE(child.title,'') NOT LIKE 'opencode-memory %'
            AND COALESCE(json_type(child.metadata,'$.report'),'')!='false'
            AND substr(child.id,1,8)!='ses_aut_'
            AND NOT (COALESCE(json_extract(child.metadata,'$.codemodeAgent.childID'),'')=child.id
              AND COALESCE(json_type(child.metadata,'$.codemodeAgent.structured'),'') IN ('true','false'))
        )
        SELECT DISTINCT root FROM tree WHERE failed",
    )?;
    let rows = query.query_map(
        [serde_json::to_string(ids)?, serde_json::to_string(jobs)?],
        |row| row.get::<_, String>(0),
    )?;
    Ok(rows.collect::<std::result::Result<_, _>>()?)
}

#[cfg(test)]
mod failed_children_tests {
    use super::*;

    #[test]
    fn runtime_job_failure_survives_missing_terminal_publication_but_not_a_new_generation() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE session_v2(id TEXT PRIMARY KEY,parent_id TEXT,title TEXT,time_busy INTEGER,time_idle INTEGER,time_archived INTEGER,idle_outcome TEXT,metadata TEXT);
          INSERT INTO session_v2 VALUES
          ('parent',NULL,'strategy',1797270000000,1797270100000,NULL,'succeeded',NULL),
          ('review','parent','Review',1797270462606,NULL,NULL,NULL,NULL);").unwrap();
        let roots = BTreeSet::from(["parent".to_owned()]);
        // Actual captured Job.Info shape and timing, anonymized identifiers.
        let failed = serde_json::json!({"kind":"subagent","id":"review","sessionID":"parent","childSessionID":"review","status":"error","time":{"started":1797270462602u64,"completed":1797270511615u64},"agent":"General","description":"Review"});
        let mut stale = failed.clone();
        stale["status"] = "running".into();
        stale["time"].as_object_mut().unwrap().remove("completed");
        let errors =
            crate::opencode_supervisor::subagent_job_errors(&serde_json::json!([failed, stale]));
        assert_eq!(
            failed_subagent_parents_in(&db, &roots, &errors).unwrap(),
            roots
        );
        db.execute(
            "UPDATE session_v2 SET time_busy=1797272098305 WHERE id='review'",
            [],
        )
        .unwrap();
        assert!(failed_subagent_parents_in(&db, &roots, &errors)
            .unwrap()
            .is_empty());
        db.execute("UPDATE session_v2 SET time_busy=1797270462606,time_idle=1797272393291,idle_outcome='succeeded' WHERE id='review'", []).unwrap();
        assert!(failed_subagent_parents_in(&db, &roots, &errors)
            .unwrap()
            .is_empty());
        db.execute(
            "UPDATE session_v2 SET time_idle=NULL,idle_outcome=NULL WHERE id='review'",
            [],
        )
        .unwrap();
        for metadata in [
            r#"{"report":false}"#,
            r#"{"codemodeAgent":{"childID":"review","structured":true}}"#,
        ] {
            db.execute(
                "UPDATE session_v2 SET metadata=?1 WHERE id='review'",
                [metadata],
            )
            .unwrap();
            assert!(failed_subagent_parents_in(&db, &roots, &errors)
                .unwrap()
                .is_empty());
        }
        // An inherited parent's marker is not quiet ownership of this child.
        db.execute(
            "UPDATE session_v2 SET metadata=?1 WHERE id='review'",
            [r#"{"codemodeAgent":{"childID":"someone-else","structured":true}}"#],
        )
        .unwrap();
        assert_eq!(
            failed_subagent_parents_in(&db, &roots, &errors).unwrap(),
            roots
        );
        db.execute(
            "UPDATE session_v2 SET time_busy=1797273000000 WHERE id='parent'",
            [],
        )
        .unwrap();
        assert!(failed_subagent_parents_in(&db, &roots, &errors)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn failures_expire_after_an_ancestor_handles_them() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE session_v2(id TEXT PRIMARY KEY,parent_id TEXT,title TEXT,time_busy INTEGER,time_idle INTEGER,time_archived INTEGER,idle_outcome TEXT);
             INSERT INTO session_v2 VALUES
             ('root',NULL,'task',10,20,NULL,'succeeded'),
             ('child','root','review',21,30,NULL,'failed'),
             ('memory','root','opencode-memory update',21,40,NULL,'failed'),
             ('leaf','child','review details',31,50,NULL,'failed');
             ALTER TABLE session_v2 ADD COLUMN metadata TEXT;
             INSERT INTO session_v2 VALUES('ses_aut_review','root','Normal-looking evaluation',21,90,NULL,'failed',NULL);",
        ).unwrap();
        let roots = BTreeSet::from(["root".to_owned()]);
        assert_eq!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({})).unwrap(),
            roots
        );
        db.execute(
            "UPDATE session_v2 SET metadata=?1 WHERE id='child'",
            [r#"{"report":false}"#],
        )
        .unwrap();
        assert!(failed_subagent_parents_in(&db, &roots, &serde_json::json!({})).unwrap().is_empty(),"normal title with report:false hides its failed subtree, memory and automation forks stay quiet too");
        db.execute("UPDATE session_v2 SET metadata=NULL WHERE id='child'", [])
            .unwrap();
        db.execute("UPDATE session_v2 SET time_idle=55 WHERE id='child'", [])
            .unwrap();
        // The child's own failure still needs handling by root.
        assert_eq!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({})).unwrap(),
            roots
        );
        db.execute(
            "UPDATE session_v2 SET idle_outcome='succeeded' WHERE id='child'",
            [],
        )
        .unwrap();
        assert!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({}))
                .unwrap()
                .is_empty()
        );
        db.execute("UPDATE session_v2 SET time_idle=60 WHERE id='leaf'", [])
            .unwrap();
        assert_eq!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({})).unwrap(),
            roots
        );
        db.execute("UPDATE session_v2 SET time_busy=70 WHERE id='root'", [])
            .unwrap();
        assert!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({}))
                .unwrap()
                .is_empty()
        );
        db.execute("UPDATE session_v2 SET time_busy=10 WHERE id='root'", [])
            .unwrap();
        db.execute("UPDATE session_v2 SET time_busy=80 WHERE id='leaf'", [])
            .unwrap();
        // A newer child turn must not reuse its previous idle failure.
        assert!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({}))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn deep_trees_keep_full_recall_and_cycles_terminate() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE session_v2(id TEXT PRIMARY KEY,parent_id TEXT,title TEXT,time_busy INTEGER,time_idle INTEGER,time_archived INTEGER,idle_outcome TEXT);
                          CREATE INDEX parent_idx ON session_v2(parent_id);
                          ALTER TABLE session_v2 ADD COLUMN metadata TEXT;").unwrap();
        for depth in 0..100 {
            db.execute(
                "INSERT INTO session_v2(id,parent_id,title,time_busy,time_idle,time_archived,idle_outcome) VALUES(?1,?2,'review',0,?3,NULL,?4)",
                rusqlite::params![
                    depth.to_string(),
                    (depth > 0).then(|| (depth - 1).to_string()),
                    depth,
                    if depth == 99 { "failed" } else { "succeeded" }
                ],
            )
            .unwrap();
        }
        let roots = BTreeSet::from(["0".to_owned()]);
        assert_eq!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({})).unwrap(),
            roots
        );
        db.execute("UPDATE session_v2 SET parent_id='99' WHERE id='0'", [])
            .unwrap();
        assert_eq!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({})).unwrap(),
            roots
        );
        db.execute("UPDATE session_v2 SET time_archived=100 WHERE id='50'", [])
            .unwrap();
        assert!(
            failed_subagent_parents_in(&db, &roots, &serde_json::json!({}))
                .unwrap()
                .is_empty()
        );
    }
}

/// The V2 server's session rows for `ids`, read from the database the server
/// writes, shaped like `GET /api/session` rows (id, title, time.updated,
/// time.archived, outcome, location). The server lists its whole history in pages of
/// fifty, so asking it for a thousand owned sessions costs a hundred requests
/// on its single thread; the same rows are one indexed query here. `None`
/// when the database or its V2 columns cannot be read, and under unit tests:
/// callers fall back to the server.
pub(crate) fn session_rows(executable: &str, ids: &BTreeSet<&str>) -> Option<serde_json::Value> {
    if cfg!(test) || ids.is_empty() {
        return None;
    }
    let db = open_history(executable)?;
    if !has_table(&db, "session_v2").ok()? {
        return None;
    }
    session_rows_from_db(&db, ids)
}

fn session_rows_from_db(db: &Connection, ids: &BTreeSet<&str>) -> Option<serde_json::Value> {
    let wanted = serde_json::to_string(&ids.iter().collect::<Vec<_>>()).ok()?;
    let mut statement = db
        .prepare(
            "SELECT id, COALESCE(title, ''), time_updated, time_archived, idle_outcome, directory, \
             time_busy, time_idle, parent_id FROM session_v2 WHERE id IN (SELECT value FROM json_each(?1))",
        )
        .ok()?;
    let rows = statement
        .query_map([wanted], |row| {
            let mut time = serde_json::json!({"updated": row.get::<_, i64>(2)?});
            if let Some(archived) = row.get::<_, Option<i64>>(3)? {
                time["archived"] = archived.into();
            }
            if let Some(busy) = row.get::<_, Option<i64>>(6)? {
                time["busy"] = busy.into();
            }
            if let Some(idle) = row.get::<_, Option<i64>>(7)? {
                time["idle"] = idle.into();
            }
            let mut session = serde_json::json!({
                "id": row.get::<_, String>(0)?,
                "title": row.get::<_, String>(1)?,
                "parentID": row.get::<_, Option<String>>(8)?,
                "time": time,
                "location": {"directory": row.get::<_, String>(5)?},
            });
            if let Some(outcome) = row.get::<_, Option<String>>(4)? {
                session["outcome"] = outcome.into();
            }
            Ok(session)
        })
        .ok()?
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()?;
    Some(serde_json::Value::Array(rows))
}

fn open_history(executable: &str) -> Option<Connection> {
    let path = cached_database_path(executable)?;
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    let _ = db.busy_timeout(Duration::from_millis(100));
    Some(db)
}

/// The CLI path lookup costs about half a second. The running-turn poll calls
/// this every second, so the resolved path is kept for the process.
fn cached_database_path(executable: &str) -> Option<PathBuf> {
    static CACHE: OnceLock<Mutex<BTreeMap<String, PathBuf>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(BTreeMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(path) = guard.get(executable) {
            return Some(path.clone());
        }
    }
    let runner = DirectDbRunner::new(
        Arc::new(crate::process::ProcessRunner),
        executable.to_owned(),
    );
    let path = runner.path()?.clone();
    if let Ok(mut guard) = cache.lock() {
        guard.insert(executable.to_owned(), path.clone());
    }
    Some(path)
}

/// Roots of `ids`: the session with no parent at the top of each chain.
/// A running subagent, or a subagent of one, keeps that root working.
fn ancestor_roots(db: &Connection, ids: &BTreeSet<String>) -> BTreeSet<String> {
    root_by_id(db, ids).into_values().collect()
}

fn root_by_id(db: &Connection, ids: &BTreeSet<String>) -> BTreeMap<String, String> {
    let v2 = has_table(db, "session_v2").unwrap_or(false);
    let v1 = has_table(db, "session").unwrap_or(false);
    if !v2 && !v1 {
        return BTreeMap::new();
    }
    let mut roots = BTreeMap::new();
    for id in ids.iter().take(64) {
        if let Some(root) = root_parent(db, id, v2, v1) {
            roots.insert(id.clone(), root);
        }
    }
    roots
}

fn root_parent(db: &Connection, id: &str, v2: bool, v1: bool) -> Option<String> {
    if !plausible_session_id(id) {
        return None;
    }
    let mut current = id.to_owned();
    let mut root = None;
    let mut seen = BTreeSet::from([current.clone()]);
    for _ in 0..8 {
        let Some(parent) = parent_of(db, &current, v2, v1) else {
            break;
        };
        if !seen.insert(parent.clone()) {
            break;
        }
        root = Some(parent.clone());
        current = parent;
    }
    root
}

fn parent_of(db: &Connection, id: &str, v2: bool, v1: bool) -> Option<String> {
    if v2 {
        match lookup_parent(db, "session_v2", id) {
            ParentLookup::Child(parent) => return Some(parent),
            ParentLookup::Top => return None,
            ParentLookup::Missing => {}
        }
    }
    if v1 {
        if let ParentLookup::Child(parent) = lookup_parent(db, "session", id) {
            return Some(parent);
        }
    }
    None
}

enum ParentLookup {
    Missing,
    Top,
    Child(String),
}

fn lookup_parent(db: &Connection, table: &str, id: &str) -> ParentLookup {
    let sql = format!("SELECT parent_id FROM {table} WHERE id=?1");
    match db.query_row(&sql, [id], |row| row.get::<_, Option<String>>(0)) {
        Ok(Some(parent)) if plausible_session_id(&parent) && parent != id => {
            ParentLookup::Child(parent)
        }
        Ok(_) => ParentLookup::Top,
        Err(_) => ParentLookup::Missing,
    }
}

fn plausible_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

/// Which rows the connection-local views expose.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Projection {
    /// V2 sessions and unmigrated V1 ones, in one UNION ALL per view.
    Combined,
    /// Only V2 sessions. Plain views that SQLite flattens into the caller's
    /// query, so correlated latest-message lookups use the indexes.
    V2Only,
    /// Only unmigrated V1 sessions, also as plain flattenable views.
    LegacyOnly,
}

#[derive(Clone, Copy)]
struct Views {
    v2: bool,
    /// Unmigrated V1 sessions exist alongside V2 history.
    legacy: bool,
}

/// Connection-local read projections, never migrations of OpenCode's store.
/// Migrated IDs prefer V2; untouched V1 sessions remain discoverable in the
/// same database. Fork provenance is deliberately not a parent relationship.
pub(crate) fn install_compatibility_views(db: &Connection) -> Result<bool> {
    Ok(install_views(db, Projection::Combined)?.v2)
}

fn install_views(db: &Connection, projection: Projection) -> Result<Views> {
    if !has_table(db, "session_v2")? {
        return Ok(Views {
            v2: false,
            legacy: false,
        });
    }
    // Unmigrated sessions are listed once in a connection-local table, and
    // legacy views select only their rows through the session_id indexes.
    let legacy = has_table(db, "session")? && {
        db.execute_batch(
            "CREATE TEMP TABLE legacy_session(id TEXT PRIMARY KEY);
             INSERT INTO temp.legacy_session
             SELECT id FROM main.session WHERE id NOT IN (SELECT id FROM main.session_v2);",
        )?;
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM temp.legacy_session)",
            [],
            |row| row.get::<_, bool>(0),
        )?
    };
    let views = Views { v2: true, legacy };
    let legacy_session_sql = "SELECT id, title, project_id, directory, parent_id, time_created, time_updated, time_archived FROM main.session WHERE id IN temp.legacy_session";
    let legacy_message_sql = "SELECT id, session_id, time_created, time_updated, data, time_created AS sort_seq FROM main.message WHERE session_id IN temp.legacy_session";
    let legacy_part_sql = "SELECT id, message_id, session_id, time_created, time_updated, data FROM main.part WHERE session_id IN temp.legacy_session";
    if projection == Projection::LegacyOnly {
        let empty = |columns: &str| format!("SELECT {columns} WHERE 0");
        let message = if legacy && has_table(db, "message")? {
            legacy_message_sql.to_owned()
        } else {
            empty("NULL AS id, NULL AS session_id, NULL AS time_created, NULL AS time_updated, NULL AS data, NULL AS sort_seq")
        };
        let part = if legacy && has_table(db, "part")? {
            legacy_part_sql.to_owned()
        } else {
            empty("NULL AS id, NULL AS message_id, NULL AS session_id, NULL AS time_created, NULL AS time_updated, NULL AS data")
        };
        let session = if legacy {
            legacy_session_sql.to_owned()
        } else {
            empty("NULL AS id, NULL AS title, NULL AS project_id, NULL AS directory, NULL AS parent_id, NULL AS time_created, NULL AS time_updated, NULL AS time_archived")
        };
        db.execute_batch(&format!(
            "CREATE TEMP VIEW session AS {session};
             CREATE TEMP VIEW message AS {message};
             CREATE TEMP VIEW part AS {part};"
        ))?;
        return Ok(views);
    }
    // Any UNION ALL branch, even an empty one, stops SQLite from flattening
    // the view, and every correlated lookup then scans all of V2's history
    // (a 75 ms listing became a minute). Branches only for Combined.
    let union = projection == Projection::Combined && legacy;
    let legacy_session = if union {
        format!("UNION ALL {legacy_session_sql}")
    } else {
        String::new()
    };
    let legacy_message = if union && has_table(db, "message")? {
        format!("UNION ALL {legacy_message_sql}")
    } else {
        String::new()
    };
    let legacy_part = if union && has_table(db, "part")? {
        format!("UNION ALL {legacy_part_sql}")
    } else {
        String::new()
    };
    db.execute_batch(&format!(
        r#"
        CREATE TEMP VIEW session AS
        SELECT id, COALESCE(title, 'New session') AS title, project_id, directory,
               parent_id, time_created, time_updated, time_archived FROM main.session_v2
        {legacy_session};
        CREATE TEMP VIEW message AS
        SELECT id, session_id, time_created, time_updated,
               json_set(data, '$.role', CASE type WHEN 'idle' THEN 'assistant'
                        WHEN 'shell' THEN 'assistant' WHEN 'compaction' THEN 'assistant'
                         WHEN 'synthetic' THEN 'user' ELSE type END,
                         '$.synthetic', CASE WHEN type='synthetic' THEN 1
                             ELSE COALESCE(json_extract(data, '$.synthetic'), 0) END,
                        '$.midTurn', CASE WHEN type='assistant' THEN 1 ELSE 0 END,
                        '$.time.completed', CASE WHEN type='idle' THEN time_created
                        WHEN type IN ('shell','compaction') AND json_extract(data,'$.status') NOT IN ('running','pending') THEN time_updated
                        ELSE json_extract(data, '$.time.completed') END) AS data,
               seq AS sort_seq
        FROM main.session_message
        WHERE type IN ('user', 'synthetic', 'assistant', 'idle', 'shell', 'compaction')
        {legacy_message};
        CREATE TEMP VIEW part AS
        SELECT m.id || ':' || c.key AS id, m.id AS message_id, m.session_id,
               m.time_created, m.time_updated,
               CASE WHEN json_extract(c.value, '$.type')='tool'
                    THEN json_set(c.value, '$.tool', json_extract(c.value, '$.name'))
                    ELSE c.value END AS data
        FROM main.session_message m, json_each(m.data, '$.content') c
        WHERE m.type='assistant'
        UNION ALL
        SELECT id || ':text', id, session_id, time_created, time_updated,
               json_object('type', 'text', 'text', json_extract(data, '$.text'),
                           'synthetic', json(CASE WHEN type IN ('synthetic','system') THEN 'true' ELSE 'false' END))
        FROM main.session_message WHERE type IN ('user', 'synthetic', 'system')
        {legacy_part};
    "#
    ))?;
    Ok(views)
}

struct Answer {
    query: Query,
    legacy: bool,
    record_listing: bool,
}

enum Query {
    Rows(String),
    /// SQL this SQLite build rejects; the OpenCode CLI may still accept it.
    Unsupported(String),
}

/// Rows the way `opencode db --format tsv` prints them: a header of column
/// names, tab-separated values, NULL as empty, and nothing at all for no rows.
fn render_tsv(statement: &mut rusqlite::Statement<'_>) -> Result<String> {
    let columns = statement.column_count();
    let header = statement.column_names().join("\t");
    let mut rows = statement.query([])?;
    let mut out = String::new();
    while let Some(row) = rows.next()? {
        if out.is_empty() {
            out.push_str(&header);
            out.push('\n');
        }
        for index in 0..columns {
            if index > 0 {
                out.push('\t');
            }
            match row.get_ref(index)? {
                ValueRef::Null => {}
                ValueRef::Integer(value) => out.push_str(&value.to_string()),
                ValueRef::Real(value) => out.push_str(&value.to_string()),
                ValueRef::Text(text) | ValueRef::Blob(text) => {
                    out.push_str(&String::from_utf8_lossy(text))
                }
            }
        }
        out.push('\n');
    }
    Ok(out)
}

/// The SQL of a `db <sql> --format tsv` request for this OpenCode program.
fn tsv_query<'a>(program: &str, request: &'a CommandRequest) -> Option<&'a str> {
    match request.args.as_slice() {
        [db, sql, format, tsv]
            if request.program == program && db == "db" && format == "--format" && tsv == "tsv" =>
        {
            Some(sql)
        }
        _ => None,
    }
}

impl CommandRunner for DirectDbRunner {
    fn run(&self, request: &CommandRequest) -> Result<CommandOutput> {
        if request.program == self.program {
            if request.args == ["db", "path"] {
                if self.cancelled.load(Ordering::SeqCst) {
                    bail!("command cancelled because the dashboard exited");
                }
                if let Some(path) = self.path() {
                    return Ok(CommandOutput {
                        status: 0,
                        stdout: format!("{}\n", path.display()).into_bytes(),
                        stderr: Vec::new(),
                    });
                }
            }
            if let [command, id] = request.args.as_slice() {
                if command == "export" {
                    if self.cancelled.load(Ordering::SeqCst) {
                        bail!("command cancelled because the dashboard exited");
                    }
                    if let Some(stdout) = self.export_v2(id, request.timeout)? {
                        return Ok(CommandOutput {
                            status: 0,
                            stdout: stdout.into_bytes(),
                            stderr: Vec::new(),
                        });
                    }
                }
            }
        }
        let Some(sql) = tsv_query(&self.program, request) else {
            return self.inner.run(request);
        };
        if self.cancelled.load(Ordering::SeqCst) {
            bail!("command cancelled because the dashboard exited");
        }
        let started = Instant::now();
        let fallback = match self.query(sql, request.timeout) {
            Ok(Query::Rows(stdout)) => {
                perf!(
                    "opencode-db",
                    "direct took={} bytes={}",
                    crate::perf_log::ms(started.elapsed()),
                    stdout.len()
                );
                return Ok(CommandOutput {
                    status: 0,
                    stdout: stdout.into_bytes(),
                    stderr: Vec::new(),
                });
            }
            Ok(Query::Unsupported(reason)) => reason,
            Err(error)
                if error
                    .downcast_ref::<rusqlite::Error>()
                    .is_some_and(interrupted) =>
            {
                return Err(error.context("OpenCode database query timed out"));
            }
            Err(error) => format!("{error:#}"),
        };
        let output = self.inner.run(request);
        perf!(
            "opencode-db",
            "cli took={} reason={fallback}",
            crate::perf_log::ms(started.elapsed())
        );
        output
    }

    fn run_until_stdout_line(&self, request: &CommandRequest) -> Result<CommandOutput> {
        if tsv_query(&self.program, request).is_some() {
            return self.run(request);
        }
        self.inner.run_until_stdout_line(request)
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.inner.cancel();
    }
}

fn interrupted(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(rusqlite::ErrorCode::OperationInterrupted)
}

/// The compatibility message view rebuilds JSON to expose V1's role fields.
/// Testing that derived role while walking backwards to the latest user reads
/// every intervening assistant/tool payload. V2 already stores the role in an
/// indexed column: use it for these exact metadata subqueries, retaining
/// synthetic filtering and sequence order. Never rewrite mixed/legacy queries.
fn native_metadata_sql(sql: &str) -> String {
    native_last_and_child_sql(&native_user_created_sql(sql))
}

fn native_user_created_sql(sql: &str) -> String {
    const VIEW: &str = "(SELECT m.time_created FROM message m WHERE m.session_id = s.id AND json_extract(m.data, '$.role') = 'user' AND COALESCE(json_extract(m.data, '$.synthetic'), 0) = 0 ORDER BY m.time_created DESC, m.id DESC LIMIT 1)";
    const NATIVE: &str = "(SELECT m.time_created FROM main.session_message m WHERE m.session_id = s.id AND m.type = 'user' AND COALESCE(json_extract(m.data, '$.synthetic'), 0) = 0 ORDER BY m.seq DESC, m.id DESC LIMIT 1)";
    sql.replace(VIEW, NATIVE).replace(
        &VIEW.replace("ORDER BY m.time_created DESC", "ORDER BY m.sort_seq DESC"),
        NATIVE,
    )
}

/// Exact discovery-only replacements. Call only for a V2-only projection.
fn native_last_and_child_sql(sql: &str) -> String {
    const LAST: &str = "(SELECT json_object('role', json_extract(m.data, '$.role'), 'created', m.time_created, 'completed', json_extract(m.data, '$.time.completed'), 'midTurn', json_extract(m.data, '$.midTurn'), 'question', EXISTS (SELECT 1 FROM part p WHERE p.message_id = m.id AND json_extract(p.data, '$.tool') = 'question' AND json_extract(p.data, '$.state.status') IN ('pending', 'running'))) FROM message m WHERE m.session_id = s.id ORDER BY m.time_created DESC, m.id DESC LIMIT 1)";
    const CHILD: &str = "(SELECT MAX(m.time_created) FROM session c JOIN message m ON m.id = (SELECT m2.id FROM message m2 WHERE m2.session_id = c.id ORDER BY m2.time_created DESC, m2.id DESC LIMIT 1) WHERE c.parent_id = s.id AND COALESCE(c.title, '') NOT LIKE 'opencode-memory %' AND (json_extract(m.data, '$.role') = 'user' OR json_extract(m.data, '$.time.completed') IS NULL))";
    const TYPES: &str = "('user', 'synthetic', 'assistant', 'idle', 'shell', 'compaction')";
    // An absent shell/compaction status must fall through, not count as done.
    const COMPLETED: &str = "CASE WHEN m.type='idle' THEN m.time_created WHEN m.type IN ('shell','compaction') AND json_extract(m.data,'$.status') NOT IN ('running','pending') THEN m.time_updated ELSE json_extract(m.data, '$.time.completed') END";
    let last = format!("(SELECT json_object('role', CASE m.type WHEN 'idle' THEN 'assistant' WHEN 'shell' THEN 'assistant' WHEN 'compaction' THEN 'assistant' WHEN 'synthetic' THEN 'user' ELSE m.type END, 'created', m.time_created, 'completed', {COMPLETED}, 'midTurn', CASE WHEN m.type='assistant' THEN 1 ELSE 0 END, 'question', EXISTS (SELECT 1 FROM json_each(m.data, '$.content') c WHERE m.type='assistant' AND CASE WHEN json_extract(c.value, '$.type')='tool' THEN json_extract(c.value, '$.name') ELSE json_extract(c.value, '$.tool') END = 'question' AND json_extract(c.value, '$.state.status') IN ('pending', 'running'))) FROM main.session_message m WHERE m.session_id = s.id AND m.type IN {TYPES} ORDER BY m.seq DESC, m.id DESC LIMIT 1)");
    let child = format!("(SELECT MAX(m.time_created) FROM session c JOIN main.session_message m ON m.id = (SELECT m2.id FROM main.session_message m2 WHERE m2.session_id = c.id AND m2.type IN {TYPES} ORDER BY m2.seq DESC, m2.id DESC LIMIT 1) WHERE c.parent_id = s.id AND COALESCE(c.title, '') NOT LIKE 'opencode-memory %' AND (m.type IN ('user','synthetic') OR ({COMPLETED}) IS NULL))");
    let mut sql = sql.to_owned();
    for (view, native) in [(LAST, last.as_str()), (CHILD, child.as_str())] {
        sql = sql.replace(view, native).replace(
            &view
                .replace("ORDER BY m.time_created DESC", "ORDER BY m.sort_seq DESC")
                .replace("ORDER BY m2.time_created DESC", "ORDER BY m2.sort_seq DESC"),
            native,
        );
    }
    sql
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    #[ignore = "read-only profile of an explicitly supplied full isolated SQLite snapshot"]
    fn profile_discovery_snapshot_queries() {
        let path = PathBuf::from(
            std::env::var_os("AGENTVIEW_DISCOVERY_SNAPSHOT").expect("set isolated snapshot path"),
        );
        let runner = DirectDbRunner::new(Arc::new(Recording::default()), "isolated-profile".into());
        runner.path.set(Some(path.clone())).unwrap();
        eprintln!("bundled sqlite={}", rusqlite::version());
        let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        install_views(&db, Projection::V2Only).unwrap();
        let ids = db
            .prepare(
                "SELECT id FROM main.session_v2 WHERE parent_id IS NULL ORDER BY time_updated DESC",
            )
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        let mut queries = vec![(
            "keys".to_owned(),
            super::super::opencode_records::KEY_SQL.to_owned(),
        )];
        for (n, chunk) in ids.chunks(300).enumerate() {
            let quoted = chunk
                .iter()
                .map(|id| format!("'{}'", id.replace('\'', "''")))
                .collect::<Vec<_>>()
                .join(",");
            queries.push((
                format!("chunk-{n}"),
                format!(
                    "{} AND s.id IN ({quoted})",
                    super::super::opencode::GLOBAL_SESSION_ROWS
                ),
            ));
        }
        queries.push((
            "full".into(),
            super::super::opencode::global_session_query(ids.len().saturating_add(1), false),
        ));
        for (name, sql) in queries {
            let sql = sql
                .replace(
                    "ORDER BY m.time_created DESC, m.id DESC",
                    "ORDER BY m.sort_seq DESC, m.id DESC",
                )
                .replace(
                    "ORDER BY m2.time_created DESC, m2.id DESC",
                    "ORDER BY m2.sort_seq DESC, m2.id DESC",
                );
            let plan = db
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map([], |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            if name == "chunk-0" {
                eprintln!("PLAN {name}: {plan:?}");
            }
            let started = Instant::now();
            match runner.query_with(&sql, Duration::from_secs(8), Projection::V2Only) {
                Ok(Answer {
                    query: Query::Rows(rows),
                    ..
                }) => eprintln!(
                    "PROFILE {name} rows={} elapsed_ms={}",
                    rows.lines().count().saturating_sub(1),
                    started.elapsed().as_millis()
                ),
                Ok(_) => panic!("unsupported profile query {name}"),
                Err(error) => eprintln!(
                    "PROFILE {name} ERROR {error:#} elapsed_ms={}",
                    started.elapsed().as_millis()
                ),
            }
            if name == "full" {
                let reference = |user_only: bool| {
                    let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                        .unwrap();
                    runner.bound_query(&db, Duration::from_secs(60));
                    install_views(&db, Projection::V2Only).unwrap();
                    let sql = if user_only {
                        native_user_created_sql(&sql)
                    } else {
                        sql.clone()
                    };
                    let mut statement = db.prepare(&sql).unwrap();
                    render_tsv(&mut statement).unwrap()
                };
                let candidate = || match runner
                    .query_with(&sql, Duration::from_secs(8), Projection::V2Only)
                    .unwrap()
                    .query
                {
                    Query::Rows(rows) => rows,
                    _ => panic!("unsupported native listing"),
                };
                let expected = reference(false);
                assert_eq!(reference(true), expected);
                assert_eq!(candidate(), expected);
                assert_eq!(
                    expected.lines().count() - 1,
                    ids.len(),
                    "full root-session recall"
                );
                let mut old = Vec::new();
                let mut new = Vec::new();
                let mut previous = Vec::new();
                for pass in 0..20 {
                    let mut measure = |variant: usize| {
                        let start = Instant::now();
                        let rows = match variant {
                            0 => reference(false),
                            1 => reference(true),
                            _ => candidate(),
                        };
                        let elapsed = start.elapsed().as_secs_f64() * 1000.0;
                        assert_eq!(rows, expected, "metadata equivalence on pass {pass}");
                        match variant {
                            0 => old.push(elapsed),
                            1 => previous.push(elapsed),
                            _ => new.push(elapsed),
                        }
                    };
                    for offset in 0..3 {
                        measure((pass + offset) % 3);
                    }
                }
                for (label, mut samples) in
                    [("reference", old), ("user-only", previous), ("native", new)]
                {
                    samples.sort_by(f64::total_cmp);
                    eprintln!(
                        "COMPARE {label} n={} p50_ms={:.3} p95_ms={:.3} max_ms={:.3} roots={}",
                        samples.len(),
                        samples[samples.len() / 2],
                        samples[samples.len() * 95 / 100],
                        samples[samples.len() - 1],
                        ids.len()
                    );
                }
            }
        }
    }

    #[derive(Default)]
    struct Recording {
        db: PathBuf,
        requests: Mutex<Vec<Vec<String>>>,
    }

    impl CommandRunner for Recording {
        fn run(&self, request: &CommandRequest) -> Result<CommandOutput> {
            self.requests.lock().unwrap().push(request.args.clone());
            let stdout = match request.args.first().map(String::as_str) {
                Some("db") if request.args.get(1).is_some_and(|arg| arg == "path") => {
                    format!("{}\n", self.db.display())
                }
                _ => "from-cli\n".into(),
            };
            Ok(CommandOutput {
                status: 0,
                stdout: stdout.into_bytes(),
                stderr: Vec::new(),
            })
        }
    }

    fn db_request(sql: &str) -> CommandRequest {
        CommandRequest::new(
            "opencode",
            vec!["db".into(), sql.into(), "--format".into(), "tsv".into()],
        )
    }

    fn fixture() -> (tempfile::TempDir, Arc<Recording>, DirectDbRunner) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("opencode.db");
        let connection = Connection::open(&db).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE session (id TEXT, title TEXT, n INTEGER, r REAL);
                 INSERT INTO session VALUES ('a', 'tab\there', 1, 1.5), ('b', NULL, 2, NULL);",
            )
            .unwrap();
        let inner = Arc::new(Recording {
            db,
            ..Default::default()
        });
        let runner = DirectDbRunner::new(inner.clone(), "opencode".into());
        (dir, inner, runner)
    }

    #[test]
    fn answers_tsv_queries_like_the_cli() {
        let (_dir, inner, runner) = fixture();
        let output = runner
            .run(&db_request(
                "SELECT id, title, n, r FROM session ORDER BY id",
            ))
            .unwrap();
        assert_eq!(
            output.stdout_text().unwrap(),
            "id\ttitle\tn\tr\na\ttab\there\t1\t1.5\nb\t\t2\t\n"
        );
        let empty = runner
            .run(&db_request("SELECT id FROM session WHERE 0"))
            .unwrap();
        assert_eq!(empty.stdout_text().unwrap(), "");
        assert_eq!(
            *inner.requests.lock().unwrap(),
            vec![vec!["db".to_owned(), "path".to_owned()]]
        );
    }

    #[test]
    fn reads_without_writing() {
        let (_dir, inner, runner) = fixture();
        let output = runner.run(&db_request("DELETE FROM session")).unwrap();
        assert_eq!(output.stdout_text().unwrap(), "from-cli\n");
        let left = runner
            .run(&db_request("SELECT count(*) AS n FROM session"))
            .unwrap();
        assert_eq!(left.stdout_text().unwrap(), "n\n2\n");
        assert_eq!(inner.requests.lock().unwrap().len(), 2);
    }

    #[test]
    fn falls_back_to_the_cli() {
        let (_dir, _inner, runner) = fixture();
        let unknown_table = runner.run(&db_request("SELECT * FROM nope")).unwrap();
        assert_eq!(unknown_table.stdout_text().unwrap(), "from-cli\n");
        let other = CommandRequest::new("opencode", vec!["models".into()]);
        assert_eq!(
            runner.run(&other).unwrap().stdout_text().unwrap(),
            "from-cli\n"
        );
        let json = CommandRequest::new(
            "opencode",
            vec![
                "db".into(),
                "SELECT 1".into(),
                "--format".into(),
                "json".into(),
            ],
        );
        assert_eq!(
            runner.run(&json).unwrap().stdout_text().unwrap(),
            "from-cli\n"
        );
    }

    #[test]
    fn unknown_path_uses_the_cli() {
        let inner = Arc::new(Recording {
            db: PathBuf::from("/nonexistent/opencode.db"),
            ..Default::default()
        });
        let runner = DirectDbRunner::new(inner.clone(), "opencode".into());
        for _ in 0..2 {
            let output = runner.run(&db_request("SELECT 1")).unwrap();
            assert_eq!(output.stdout_text().unwrap(), "from-cli\n");
        }
        let requests = inner.requests.lock().unwrap();
        assert_eq!(requests.iter().filter(|args| args[1] == "path").count(), 1);
    }

    #[test]
    fn managed_session_rows_preserve_parentage_without_treating_forks_as_children() {
        let (_dir, inner, _runner) = v2_fixture(false);
        let db = Connection::open(&inner.db).unwrap();
        db.execute_batch(
            "ALTER TABLE session_v2 ADD COLUMN idle_outcome TEXT;
            ALTER TABLE session_v2 ADD COLUMN time_busy INTEGER;
            ALTER TABLE session_v2 ADD COLUMN time_idle INTEGER;",
        )
        .unwrap();
        let rows = session_rows_from_db(&db, &BTreeSet::from(["root", "child", "fork"])).unwrap();
        let rows = rows.as_array().unwrap();
        let parent = |id| rows.iter().find(|row| row["id"] == id).unwrap()["parentID"].clone();
        assert_eq!(parent("child"), serde_json::json!("root"));
        assert!(parent("root").is_null());
        assert!(parent("fork").is_null());
    }

    fn v2_fixture(mixed: bool) -> (tempfile::TempDir, Arc<Recording>, DirectDbRunner) {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("channel-override.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, title TEXT, project_id TEXT,
                directory TEXT, parent_id TEXT, fork_session_id TEXT,
                time_created INTEGER, time_updated INTEGER, time_archived INTEGER);
            CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES
                ('root', 'Tabs\tand title', 'p', '/work', NULL, NULL, 10000, 15000, NULL),
                ('child', NULL, 'p', '/work', 'root', NULL, 11000, 15000, NULL),
                ('fork', 'Fork', 'p', '/work', NULL, 'root', 12000, 15000, NULL);
            INSERT INTO session_message VALUES
                ('u', 'root', 'user', 1, 10000, 10000, '{"text":"first\nquestion","time":{"created":10000}}'),
                ('a', 'root', 'assistant', 2, 11000, 11000,
                 '{"content":[{"type":"reasoning","text":"private reasoning"},{"type":"text","text":"answer"},{"type":"tool","name":"question","state":{"status":"running"}}],"time":{"created":11000}}'),
                ('cu', 'child', 'user', 1, 12000, 12000, '{"text":"child prompt"}');
        "#).unwrap();
        if mixed {
            conn.execute_batch(r#"
                CREATE TABLE session(id TEXT PRIMARY KEY, title TEXT, project_id TEXT, directory TEXT,
                    parent_id TEXT, time_created INTEGER, time_updated INTEGER, time_archived INTEGER);
                CREATE TABLE message(id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
                CREATE TABLE part(id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
                INSERT INTO session VALUES ('legacy', 'V1 history', 'p', '/old', NULL, 100, 200, NULL),
                    ('root', 'Stale migrated title', 'p', '/old', NULL, 1, 2, NULL);
                INSERT INTO message VALUES ('lm', 'legacy', 100, 200, '{"role":"assistant","time":{"completed":200}}'),
                    ('stale', 'root', 999999, 999999, '{"role":"user"}');
                INSERT INTO part VALUES ('lp', 'lm', 'legacy', 100, 200, '{"type":"text","text":"legacy answer"}');
            "#).unwrap();
        }
        let inner = Arc::new(Recording {
            db,
            ..Default::default()
        });
        let runner = DirectDbRunner::new(inner.clone(), "opencode".into());
        (dir, inner, runner)
    }

    #[test]
    fn latest_user_metadata_uses_typed_index_without_scanning_assistant_payloads() {
        let (_dir, inner, runner) = v2_fixture(true);
        let db = Connection::open(&inner.db).unwrap();
        db.execute_batch(
            "CREATE INDEX message_type_seq ON session_message(session_id,type,seq);
            CREATE INDEX message_seq ON session_message(session_id,seq);
            BEGIN;",
        )
        .unwrap();
        for seq in 3..503 {
            db.execute("INSERT INTO session_message VALUES(?1,'root','assistant',?2,?2,?2,?3)",
                rusqlite::params![format!("tool-{seq}"),seq,r#"{"content":[{"type":"tool","name":"read","state":{"status":"completed","output":"not metadata"}}]}"#]).unwrap();
        }
        db.execute_batch(
            r#"INSERT INTO session_message VALUES
            ('synthetic','root','synthetic',503,990000,990000,'{"text":"do not count"}'),
            ('flagged','root','user',504,990001,990001,'{"text":"do not count","synthetic":1}');
            COMMIT;"#,
        )
        .unwrap();
        install_views(&db, Projection::V2Only).unwrap();
        let reference = super::super::opencode::global_session_query(5001, false)
            .replace(
                "ORDER BY m.time_created DESC, m.id DESC",
                "ORDER BY m.sort_seq DESC, m.id DESC",
            )
            .replace(
                "ORDER BY m2.time_created DESC, m2.id DESC",
                "ORDER BY m2.sort_seq DESC, m2.id DESC",
            );
        let native = native_metadata_sql(&reference);
        let mut old = db.prepare(&reference).unwrap();
        let expected = render_tsv(&mut old).unwrap();
        let old_steps = old.get_status(rusqlite::StatementStatus::VmStep);
        let mut previous = db.prepare(&native_user_created_sql(&reference)).unwrap();
        assert_eq!(render_tsv(&mut previous).unwrap(), expected);
        let previous_steps = previous.get_status(rusqlite::StatementStatus::VmStep);
        // Isolate latest/child rewrites from the already shipped user rewrite.
        let mut metadata = db.prepare(&native_last_and_child_sql(&reference)).unwrap();
        assert_eq!(render_tsv(&mut metadata).unwrap(), expected);
        let metadata_steps = metadata.get_status(rusqlite::StatementStatus::VmStep);
        assert!(
            metadata_steps < old_steps,
            "metadata={metadata_steps} compatibility={old_steps}"
        );
        let mut new = db.prepare(&native).unwrap();
        let actual = render_tsv(&mut new).unwrap();
        let new_steps = new.get_status(rusqlite::StatementStatus::VmStep);
        assert!(
            new_steps < previous_steps,
            "native={new_steps} previous={previous_steps}"
        );
        eprintln!("METADATA VM steps: compatibility={old_steps} user-only={previous_steps} latest-and-child={metadata_steps} all-native={new_steps}");
        assert_eq!(actual, expected);
        assert!(
            new_steps * 2 < old_steps,
            "native={new_steps} compatibility={old_steps}"
        );
        let plan = db
            .prepare(&format!("EXPLAIN QUERY PLAN {native}"))
            .unwrap()
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
            .join("\n");
        assert!(
            plan.contains("message_type_seq (session_id=? AND type=?)"),
            "{plan}"
        );
        assert!(plan.contains("message_seq (session_id=?)"), "{plan}");
        assert!(
            !plan
                .lines()
                .any(|line| line == "SCAN m" || line.starts_with("SCAN m ")),
            "{plan}"
        );
        let records = record_ids(
            &runner,
            &super::super::opencode::global_session_query(5001, false),
        );
        assert!(records.contains(&"legacy".to_owned()));
        assert!(records.contains(&"root".to_owned()));
        assert!(records.contains(&"fork".to_owned()));
    }

    #[test]
    fn native_latest_and_child_metadata_matches_compatibility_matrix() {
        let (_dir, inner, _runner) = v2_fixture(false);
        let db = Connection::open(&inner.db).unwrap();
        db.execute_batch("CREATE INDEX message_seq ON session_message(session_id,seq);
            INSERT INTO session_message VALUES ('latest','root','assistant',20,9000,9500,'{}');
            INSERT INTO session_message VALUES ('child-latest','child','assistant',20,9200,9600,'{}');
            INSERT INTO session_message VALUES ('ignored-system','root','system',21,99999,99999,'{}');
            INSERT INTO session_message VALUES ('ignored-child-system','child','system',21,99999,99999,'{}');").unwrap();
        install_views(&db, Projection::V2Only).unwrap();
        let original = format!(
            "{} AND s.id='root'",
            super::super::opencode::GLOBAL_SESSION_ROWS
        );
        let reference = original
            .replace("ORDER BY m.time_created DESC", "ORDER BY m.sort_seq DESC")
            .replace("ORDER BY m2.time_created DESC", "ORDER BY m2.sort_seq DESC");
        let native = native_metadata_sql(&original);
        assert_eq!(native, native_metadata_sql(&reference));
        assert!(!native.contains("FROM message"));
        assert!(!native.contains("FROM part"));
        for kind in [
            "user",
            "synthetic",
            "assistant",
            "idle",
            "shell",
            "compaction",
            "system",
        ] {
            for status in [None, Some("running"), Some("pending"), Some("completed")] {
                for completed in [None, Some(9300)] {
                    for content in [
                        serde_json::json!([]),
                        serde_json::json!([{"type":"tool","name":"question","state":{"status":"running"}}]),
                        serde_json::json!([{"type":"tool","name":"question","state":{"status":"pending"}}]),
                        serde_json::json!([{"type":"tool","name":"question","state":{"status":"completed"}}]),
                        serde_json::json!([{"type":"tool","tool":"question","name":"read","state":{"status":"running"}}]),
                        serde_json::json!([{"type":"text","tool":"question","state":{"status":"running"}}]),
                        serde_json::json!([{"type":"tool","tool":"question","state":{"status":"running"}}]),
                        serde_json::json!([{"type":"tool","name":"question"}]),
                    ] {
                        let data = serde_json::json!({"status":status,"time":{"completed":completed},"content":content,"role":"wrong","midTurn":99});
                        db.execute("UPDATE session_message SET type=?1,data=?2 WHERE id IN ('latest','child-latest')", rusqlite::params![kind, data.to_string()]).unwrap();
                        let expected = render_tsv(&mut db.prepare(&reference).unwrap()).unwrap();
                        let actual = render_tsv(&mut db.prepare(&native).unwrap()).unwrap();
                        assert_eq!(actual, expected, "kind={kind} data={data}");
                    }
                }
            }
        }
        // Same sequence ties use IDs, never creation time. Memory children do
        // not contribute, and a missing latest message stays NULL.
        db.execute_batch(
            "UPDATE session_v2 SET title='opencode-memory excluded' WHERE id='child';
            INSERT INTO session_message VALUES ('zz','root','synthetic',20,1,1,'{}');
            DELETE FROM session_message WHERE session_id='fork';",
        )
        .unwrap();
        assert_eq!(
            render_tsv(&mut db.prepare(&reference).unwrap()).unwrap(),
            render_tsv(&mut db.prepare(&native).unwrap()).unwrap()
        );
    }

    #[test]
    fn native_user_metadata_preserves_exact_results_for_all_message_kinds() {
        for kind in [
            "user",
            "synthetic",
            "assistant",
            "idle",
            "shell",
            "compaction",
            "system",
        ] {
            let (_dir, inner, runner) = v2_fixture(false);
            let db = Connection::open(&inner.db).unwrap();
            db.execute("INSERT INTO session_message VALUES('latest','root',?1,20,9000,9500,?2)",
                rusqlite::params![kind,r#"{"text":"latest","content":[{"type":"tool","name":"question","state":{"status":"pending"}}],"status":"running","time":{"completed":9400}}"#]).unwrap();
            install_views(&db, Projection::V2Only).unwrap();
            for oldest_first in [false, true] {
                let original = super::super::opencode::global_session_query(5001, oldest_first);
                let reference = original
                    .replace(
                        "ORDER BY m.time_created DESC, m.id DESC",
                        "ORDER BY m.sort_seq DESC, m.id DESC",
                    )
                    .replace(
                        "ORDER BY m2.time_created DESC, m2.id DESC",
                        "ORDER BY m2.sort_seq DESC, m2.id DESC",
                    );
                let expected = render_tsv(&mut db.prepare(&reference).unwrap()).unwrap();
                let out = runner.run(&db_request(&original)).unwrap();
                assert_eq!(
                    out.stdout_text().unwrap(),
                    expected,
                    "{kind} oldest_first={oldest_first}"
                );
            }
        }
        assert_eq!(
            native_metadata_sql("SELECT count(*) FROM session"),
            "SELECT count(*) FROM session"
        );
    }

    #[test]
    fn v2_discovery_preserves_hierarchy_titles_and_unmigrated_v1_history() {
        for mixed in [false, true] {
            let (_dir, inner, runner) = v2_fixture(mixed);
            let out = runner.run(&db_request("SELECT json_object('id',id,'title',title,'parent',parent_id,'directory',directory) AS record FROM session ORDER BY id")).unwrap();
            let mut records = out
                .stdout_text()
                .unwrap()
                .lines()
                .skip(1)
                .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .collect::<Vec<_>>();
            // Unmigrated V1 records are appended after the V2 ones.
            records.sort_by_key(|record| record["id"].as_str().unwrap().to_owned());
            assert_eq!(records.len(), if mixed { 4 } else { 3 });
            assert_eq!(records[0]["parent"], "root");
            assert_eq!(records[0]["title"], "New session");
            assert!(
                records[1]["parent"].is_null(),
                "fork source must not become a parent"
            );
            assert_eq!(records.last().unwrap()["directory"], "/work");
            assert_eq!(records.last().unwrap()["title"], "Tabs\\tand title");
            if mixed {
                let old = runner
                    .run(&db_request(
                        "SELECT data FROM part WHERE session_id='legacy'",
                    ))
                    .unwrap();
                assert!(old.stdout_text().unwrap().contains("legacy answer"));
            }
            assert_eq!(
                inner.requests.lock().unwrap().len(),
                1,
                "all queries answered locally"
            );
            // Views must never be persisted in OpenCode's own store.
            let db = Connection::open(&inner.db).unwrap();
            assert!(!has_table(&db, "part").unwrap() || mixed);
            assert_eq!(
                db.query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='view'",
                    [],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
                0
            );
        }
    }

    fn last(runner: &DirectDbRunner, id: &str) -> super::super::opencode_live::LastMessage {
        let query = format!("SELECT json_object('role',json_extract(m.data,'$.role'),'created',m.time_created,'completed',json_extract(m.data,'$.time.completed'),'question',EXISTS(SELECT 1 FROM part p WHERE p.message_id=m.id AND json_extract(p.data,'$.tool')='question' AND json_extract(p.data,'$.state.status') IN ('pending','running'))) AS record FROM message m WHERE m.session_id='{id}' ORDER BY m.time_created DESC, m.id DESC LIMIT 1");
        let out = runner.run(&db_request(&query)).unwrap();
        serde_json::from_str(out.stdout_text().unwrap().lines().nth(1).unwrap()).unwrap()
    }

    #[test]
    fn v2_embedded_question_idle_and_sequence_order_drive_live_state() {
        use super::super::opencode_live::held_state;
        use crate::domain::SessionState;
        let (_dir, inner, runner) = v2_fixture(true);
        let current = last(&runner, "root");
        assert_eq!(
            held_state(Some(&current), None, 10000),
            (SessionState::NeedsInput, "question asked")
        );
        let db = Connection::open(&inner.db).unwrap();
        // An idle marker wins by seq even if its clock or ID sorts earlier.
        db.execute_batch("INSERT INTO session_message VALUES ('0idle','root','idle',3,10500,15000,'{\"outcome\":\"failed\"}');").unwrap();
        let idle = last(&runner, "root");
        assert_eq!(idle.completed, Some(10500));
        assert_eq!(
            held_state(Some(&idle), None, 10000).0,
            SessionState::NeedsInput
        );
        let child = runner.run(&db_request("SELECT MAX(m.time_created) AS child FROM session c JOIN message m ON m.id=(SELECT m2.id FROM message m2 WHERE m2.session_id=c.id ORDER BY m2.time_created DESC, m2.id DESC LIMIT 1) WHERE c.parent_id='root' AND (json_extract(m.data,'$.role')='user' OR json_extract(m.data,'$.time.completed') IS NULL)")).unwrap();
        assert_eq!(child.stdout_text().unwrap(), "child\n12000\n");
        assert_eq!(
            held_state(Some(&idle), Some(12000), 10000).0,
            SessionState::Working
        );
        let legacy = last(&runner, "legacy");
        assert_eq!(legacy.completed, Some(200));
    }

    #[test]
    fn v2_transcript_uses_text_without_reasoning_or_tool_output() {
        let (_dir, inner, runner) = v2_fixture(false);
        let out = runner
            .run(&CommandRequest::new(
                "opencode",
                vec!["export".into(), "root".into()],
            ))
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["messages"][0]["parts"][0]["text"], "first\nquestion");
        assert_eq!(value["messages"][1]["info"]["role"], "assistant");
        assert_eq!(value["messages"][1]["parts"][0]["text"], "answer");
        assert_eq!(value["messages"][1]["parts"].as_array().unwrap().len(), 1);
        assert_eq!(inner.requests.lock().unwrap().len(), 1);
    }

    #[test]
    fn memory_housekeeping_children_do_not_count_as_background_work() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, title TEXT, project_id TEXT,
                directory TEXT, parent_id TEXT, fork_session_id TEXT,
                time_created INTEGER, time_updated INTEGER, time_archived INTEGER);
            CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES
              ('a', 'A', 'p', '/work', NULL, NULL, 1, 2, NULL),
              ('a_mem', 'opencode-memory extraction', 'p', '/work', 'a', NULL, 3, 4, NULL),
              ('b', 'B', 'p', '/work', NULL, NULL, 1, 2, NULL),
              ('b_mem', 'opencode-memory recall selector', 'p', '/work', 'b', NULL, 3, 4, NULL),
              ('b_task', 'Research', 'p', '/work', 'b', NULL, 5, 6, NULL);
            INSERT INTO session_message VALUES
              ('a1', 'a', 'idle', 1, 2, 2, '{}'),
              ('am1', 'a_mem', 'assistant', 1, 4, 4, '{"content":[]}'),
              ('b1', 'b', 'idle', 1, 2, 2, '{}'),
              ('bm1', 'b_mem', 'assistant', 1, 4, 4, '{"content":[]}'),
              ('bt1', 'b_task', 'assistant', 1, 6, 6, '{"content":[]}');
            "#,
        )
        .unwrap();
        install_compatibility_views(&conn).unwrap();
        let child = |id: &str| -> Option<u64> {
            let sql = format!(
                "{} AND s.id = '{id}'",
                super::super::opencode::GLOBAL_SESSION_ROWS
            );
            let record: String = conn.query_row(&sql, [], |row| row.get(0)).unwrap();
            serde_json::from_str::<serde_json::Value>(&record).unwrap()["child"].as_u64()
        };
        assert_eq!(child("a"), None);
        assert_eq!(child("b"), Some(6));
    }

    #[test]
    fn a_v2_step_with_no_closing_idle_message_is_an_interrupted_turn() {
        use super::super::opencode_live::{is_interrupted, LastMessage};
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, title TEXT, project_id TEXT,
                directory TEXT, parent_id TEXT, fork_session_id TEXT,
                time_created INTEGER, time_updated INTEGER, time_archived INTEGER);
            CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES
              ('ended', 'E', 'p', '/work', NULL, NULL, 1, 2, NULL),
              ('step', 'S', 'p', '/work', NULL, NULL, 1, 2, NULL),
              ('open', 'O', 'p', '/work', NULL, NULL, 1, 2, NULL),
              ('asked', 'A', 'p', '/work', NULL, NULL, 1, 2, NULL);
            INSERT INTO session_message VALUES
              ('e1', 'ended', 'assistant', 1, 2, 2, '{"time":{"completed":2},"content":[]}'),
              ('e2', 'ended', 'idle', 2, 3, 3, '{}'),
              ('s1', 'step', 'assistant', 1, 2, 2, '{"time":{"completed":2},"content":[]}'),
              ('o1', 'open', 'assistant', 1, 2, 2, '{"time":{},"content":[]}'),
              ('a1', 'asked', 'assistant', 1, 2, 2,
               '{"time":{},"content":[{"type":"tool","name":"question","state":{"status":"running"}}]}');
            "#,
        )
        .unwrap();
        install_compatibility_views(&conn).unwrap();
        let last = |id: &str| -> LastMessage {
            let sql = format!(
                "{} AND s.id = '{id}'",
                super::super::opencode::GLOBAL_SESSION_ROWS
            );
            let record: String = conn.query_row(&sql, [], |row| row.get(0)).unwrap();
            serde_json::from_value(
                serde_json::from_str::<serde_json::Value>(&record).unwrap()["last"].clone(),
            )
            .unwrap()
        };
        assert!(!is_interrupted(Some(&last("ended"))));
        assert!(is_interrupted(Some(&last("step"))));
        assert!(is_interrupted(Some(&last("open"))));
        assert_eq!(last("asked").question, 1);
        assert!(is_interrupted(Some(&last("asked"))));
    }

    #[test]
    fn shell_notifications_do_not_count_as_new_user_messages_or_clear_a_defer() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, title TEXT, project_id TEXT,
                directory TEXT, parent_id TEXT, time_created INTEGER,
                time_updated INTEGER, time_archived INTEGER);
            CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES ('s', 'Certification', 'p', '/work', NULL, 1, 300, NULL);
            INSERT INTO session_message VALUES
                ('u', 's', 'user', 1, 100, 100, '{"text":"publish it"}'),
                ('a', 's', 'idle', 2, 200, 200, '{}'),
                ('n', 's', 'synthetic', 3, 300, 300, '{"text":"background shell exited"}');
        "#,
        )
        .unwrap();
        install_compatibility_views(&conn).unwrap();
        let read = || {
            let raw: String = conn
                .query_row(super::super::opencode::GLOBAL_SESSION_ROWS, [], |row| {
                    row.get(0)
                })
                .unwrap();
            serde_json::from_str::<serde_json::Value>(&raw).unwrap()
        };
        let row = read();
        assert_eq!(row["userCreated"], 100);
        assert_eq!(
            row["last"]["created"], 300,
            "notifications still count as session activity"
        );
        conn.execute_batch(
            r#"INSERT INTO session_message VALUES
            ('u2', 's', 'user', 4, 400, 400, '{"text":"continue brainstorming"}');"#,
        )
        .unwrap();
        assert_eq!(
            read()["userCreated"],
            400,
            "a real message still clears an older defer"
        );
    }

    #[test]
    fn turns_pair_what_was_asked_with_how_the_agent_ended_without_tool_noise() {
        let dir = tempfile::tempdir().unwrap();
        let conn = Connection::open(dir.path().join("t.db")).unwrap();
        conn.execute_batch(
            r#"
            PRAGMA journal_mode=WAL;
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, title TEXT, project_id TEXT,
                directory TEXT, parent_id TEXT, fork_session_id TEXT,
                time_created INTEGER, time_updated INTEGER, time_archived INTEGER);
            CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES ('s', 'T', 'p', '/work', NULL, NULL, 1, 2, NULL);
            INSERT INTO session_message VALUES
              ('u1', 's', 'user', 1, 1, 1, '{"text":"first ask"}'),
              ('a1', 's', 'assistant', 2, 2, 2,
               '{"content":[{"type":"text","text":"narration one"},{"type":"tool","name":"read","state":{"status":"completed"}}]}'),
              ('a2', 's', 'assistant', 3, 3, 3,
               '{"content":[{"type":"reasoning","text":"private"},{"type":"tool","name":"shell","state":{"status":"completed"}}]}'),
              ('a3', 's', 'assistant', 4, 4, 4,
               '{"content":[{"type":"text","text":"first result"}]}'),
              ('sy', 's', 'synthetic', 5, 5, 5, '{"text":"[background shell] exited"}'),
              ('u2', 's', 'user', 6, 6, 6, '{"text":"go"}'),
              ('b1', 's', 'assistant', 7, 7, 7,
               '{"content":[{"type":"text","text":"part A"},{"type":"tool","name":"x","state":{}},{"type":"text","text":"part B"}]}');
            "#,
        )
        .unwrap();
        install_compatibility_views(&conn).unwrap();
        let (rows, raw) = text_rows(&conn, "s", 100).unwrap();
        assert_eq!(raw, 6);
        let turns = turns_from_rows(&rows);
        assert_eq!(
            turns,
            vec![
                SessionTurn {
                    you: "first ask".into(),
                    it: "first result".into(),
                    replies: vec!["narration one".into(), "first result".into()],
                },
                SessionTurn {
                    you: "go".into(),
                    it: "part A\npart B".into(),
                    replies: vec!["part A\npart B".into()],
                },
            ]
        );
        // A window that starts mid-turn does not invent a question.
        let (rows, raw) = text_rows(&conn, "s", 3).unwrap();
        assert_eq!(raw, 3);
        let turns = turns_from_rows(&rows);
        assert_eq!(turns.len(), 2);
        assert_eq!(turns[0].you, "");
        assert_eq!(turns[0].it, "first result");
        assert_eq!(turns[1].you, "go");

        // A later committed reply must be visible even if a previous read saw
        // the user message without a response. Sequence, not wall clock or ID,
        // determines which reply is newest.
        conn.execute_batch(
            r#"
            INSERT INTO session_message VALUES
              ('u3', 's', 'user', 8, 8, 8, '{"text":"restore the good/bad ideas wording"}');
        "#,
        )
        .unwrap();
        let reader =
            Connection::open_with_flags(dir.path().join("t.db"), OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let (rows, _) = text_rows(&reader, "s", 100).unwrap();
        assert_eq!(turns_from_rows(&rows).last().unwrap().it, "");
        conn.execute_batch(r#"
            INSERT INTO session_message VALUES
              ('a0', 's', 'assistant', 9, 1, 1, '{"content":[{"type":"text","text":"Updated to: Jensen Huang line"}]}');
        "#).unwrap();
        let (rows, _) = text_rows(&reader, "s", 100).unwrap();
        assert_eq!(
            turns_from_rows(&rows).last().unwrap(),
            &SessionTurn {
                you: "restore the good/bad ideas wording".into(),
                it: "Updated to: Jensen Huang line".into(),
                replies: vec!["Updated to: Jensen Huang line".into()],
            }
        );
        let (rows, _) = text_rows(&reader, "s", 1).unwrap();
        assert_eq!(
            turns_from_rows(&rows),
            vec![SessionTurn {
                you: String::new(),
                it: "Updated to: Jensen Huang line".into(),
                replies: vec!["Updated to: Jensen Huang line".into()],
            }],
            "even a window without the original question must expose the latest reply"
        );
    }

    #[test]
    fn v2_split_parts_restore_the_full_reply_after_a_preview_only_read() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, revert TEXT);
            CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT, seq INTEGER, data TEXT);
            CREATE TABLE session_part(message_id TEXT, ordinal INTEGER, type TEXT, data TEXT, PRIMARY KEY(message_id, ordinal));
            INSERT INTO session_v2 VALUES ('s', NULL);
            INSERT INTO session_message VALUES
                ('u', 's', 'user', 1, '{"text":"give me the full answer"}'),
                ('a', 's', 'assistant', 2, '{"content":[]}'),
                ('b', 's', 'assistant', 3, '{"content":[{"type":"text","text":"inline reply"}]}');
            INSERT INTO session_part VALUES
                ('a', 5, 'text', '{"text":"This is prompt-only."}'),
                ('a', 1, 'reasoning', '{"text":"private"}'),
                ('a', 2, 'tool', '{"text":"tool output"}'),
                ('a', 3, 'text', '{"text":"progress","state":{"phase":"commentary"}}'),
                ('a', 4, 'text', '{"text":"synthetic","synthetic":true}'),
                ('b', 0, 'text', '{"text":"do not duplicate inline content"}');
            "#,
        ).unwrap();
        let beginning = format!(
            "Two edits to one paragraph. {}",
            "Full inventory. ".repeat(280)
        );
        db.execute(
            "INSERT INTO session_part VALUES ('a', 0, 'text', ?1)",
            [serde_json::json!({"text": beginning}).to_string()],
        )
        .unwrap();
        let turns = recent_turns_from_db(&db, "s", 1).unwrap();
        assert_eq!(turns[0].you, "give me the full answer");
        assert_eq!(
            turns[0].replies,
            [
                format!("{beginning}\nThis is prompt-only."),
                "inline reply".to_owned()
            ]
        );
        db.execute_batch(r#"UPDATE session_v2 SET revert = '{"messageID":"b"}'"#)
            .unwrap();
        let turns = recent_turns_from_db(&db, "s", 1).unwrap();
        assert_eq!(turns[0].it, format!("{beginning}\nThis is prompt-only."));
    }

    #[test]
    fn turns_are_read_from_a_v1_store_too() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE message(id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
            CREATE TABLE part(id TEXT, message_id TEXT, session_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO message VALUES ('m1','s',1,1,'{"role":"user"}'),('m2','s',2,2,'{"role":"assistant"}'),
                                       ('m3','s',3,3,'{"role":"assistant"}'),('x','other',4,4,'{"role":"user"}');
            INSERT INTO part VALUES ('p1','m1','s',1,1,'{"type":"text","text":"ask"}'),
                ('p2','m2','s',2,2,'{"type":"tool","tool":"read"}'),
                ('p3','m3','s',3,3,'{"type":"text","text":"result"}'),
                ('p4','x','other',4,4,'{"type":"text","text":"not mine"}');
            "#,
        )
        .unwrap();
        let (rows, raw) = text_rows(&conn, "s", 50).unwrap();
        assert_eq!(raw, 3);
        assert_eq!(
            turns_from_rows(&rows),
            vec![SessionTurn {
                you: "ask".into(),
                it: "result".into(),
                replies: vec!["result".into()],
            }]
        );
    }

    #[test]
    fn empty_completion_context_is_not_an_unanswered_request() {
        for v2 in [false, true] {
            let db = Connection::open_in_memory().unwrap();
            if v2 {
                db.execute_batch(r#"
                    CREATE TABLE session_v2(id TEXT PRIMARY KEY, revert TEXT);
                    CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, data TEXT);
                    INSERT INTO session_v2 VALUES ('s', NULL);
                "#).unwrap();
            } else {
                db.execute_batch(
                    r#"
                    CREATE TABLE message(id TEXT, session_id TEXT, time_created INTEGER, data TEXT);
                    CREATE TABLE part(id TEXT, message_id TEXT, data TEXT);
                "#,
                )
                .unwrap();
            }
            assert!(completion_context_from_db(&db, "s")
                .unwrap_err()
                .is::<crate::completion::NoConversation>());
            if v2 {
                db.execute_batch(
                    r#"INSERT INTO session_message VALUES ('blank','s','user',0,'{"text":""}');"#,
                )
                .unwrap();
            } else {
                db.execute_batch(
                    r#"INSERT INTO message VALUES ('blank','s',0,'{"role":"user"}');"#,
                )
                .unwrap();
            }
            assert!(completion_context_from_db(&db, "s")
                .unwrap_err()
                .is::<crate::completion::MissingFinalReply>());
            if v2 {
                db.execute_batch(r#"INSERT INTO session_message VALUES ('u','s','user',1,'{"text":"Do the task"}');"#).unwrap();
            } else {
                db.execute_batch(
                    r#"
                    INSERT INTO message VALUES ('u','s',1,'{"role":"user"}');
                    INSERT INTO part VALUES ('p','u','{"type":"text","text":"Do the task"}');
                "#,
                )
                .unwrap();
            }
            assert!(completion_context_from_db(&db, "s")
                .unwrap_err()
                .is::<crate::completion::MissingFinalReply>());
        }
    }

    #[test]
    fn completion_evidence_reads_only_real_messages_and_respects_reverts() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, revert TEXT);
            CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES ('s', NULL);
            INSERT INTO session_message VALUES
              ('u1','s','user',1,'{"text":"Finish the workstream"}'),
              ('a1','s','assistant',2,'{"content":[{"type":"reasoning","text":"PRIVATE THINKING"},{"type":"tool","text":"SECRET TOOL LOG"},{"type":"text","text":"NARRATION","state":{"phase":"commentary"}}]}'),
              ('a2','s','assistant',3,'{"content":[{"type":"text","text":"The task is finished"}]}'),
              ('sy','s','synthetic',4,'{"text":"SYSTEM INJECTION"}'),
              ('u2','s','user',5,'{"text":"What remains?"}'),
              ('a3','s','assistant',6,'{"content":[{"type":"text","text":"The entire project is finished","state":{"phase":"final_answer"}},{"type":"text","text":"SYNTHETIC TEXT","synthetic":true}]}');
        "#).unwrap();
        let evidence = completion_context_from_db(&db, "s").unwrap();
        assert!(evidence.contains("Finish the workstream"));
        assert!(evidence.contains("entire project is finished"));
        for noise in [
            "PRIVATE THINKING",
            "SECRET TOOL LOG",
            "NARRATION",
            "SYSTEM INJECTION",
            "SYNTHETIC TEXT",
        ] {
            assert!(!evidence.contains(noise), "leaked {noise}");
        }
        db.execute_batch(r#"UPDATE session_v2 SET revert = '{"messageID":"u2"}'"#)
            .unwrap();
        let evidence = completion_context_from_db(&db, "s").unwrap();
        assert!(!evidence.contains("entire project"));
        assert!(!evidence.contains("What remains"));
        db.execute_batch(
            r#"UPDATE session_v2 SET revert = NULL;
            INSERT INTO session_message VALUES ('u3','s','user',7,'{"text":"New task"}');"#,
        )
        .unwrap();
        assert!(
            completion_context_from_db(&db, "s").is_err(),
            "must not reuse a stale final reply"
        );
    }

    /// "inbox reply": the last human request was answered hours ago, then
    /// another agent asked something else and the session answered that. The
    /// peer message starts the latest exchange, so the reply is judged against
    /// it and not against the older human request. Notifications stay blank.
    #[test]
    fn a_message_from_another_agent_starts_the_latest_exchange() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, revert TEXT);
            CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES ('s', NULL);
            INSERT INTO session_message VALUES
              ('u1','s','user',1,'{"text":"Verify the warm-up send logs"}'),
              ('a1','s','assistant',2,'{"finish":"stop","content":[{"type":"text","text":"All seven inboxes are sending."}]}'),
              ('n1','s','synthetic',3,'{"metadata":{"source":"codemode"},"text":"NOTIFICATION PAYLOAD"}'),
              ('p1','s','synthetic',4,'{"metadata":{"peerMessage":{"version":2}},"text":"[from another agent, not the user: outreach] Route the Anthropic registration question"}'),
              ('a2','s','assistant',5,'{"finish":"stop","content":[{"type":"text","text":"Routed it to the deal owner."}]}');
            "#,
        )
        .unwrap();
        let evidence = completion_context_from_db(&db, "s").unwrap();
        assert!(evidence.contains("Route the Anthropic registration question"));
        assert!(evidence.contains("Routed it to the deal owner."));
        assert!(evidence.contains("All seven inboxes are sending."));
        assert!(!evidence.contains("NOTIFICATION PAYLOAD"));
        let turns = read_turns(&db, "s", 2, true).unwrap();
        assert_eq!(turns.len(), 2);
        assert!(turns[1]
            .you
            .contains("Route the Anthropic registration question"));
        assert_eq!(turns[1].it, "Routed it to the deal owner.");

        db.execute_batch(
            "INSERT INTO session_message VALUES
             ('p2','s','synthetic',6,'{\"metadata\":{\"peerMessage\":{}},\"text\":\"Another question\"}');",
        )
        .unwrap();
        assert!(completion_context_from_db(&db, "s")
            .unwrap_err()
            .is::<crate::completion::MissingFinalReply>());
    }

    /// The Instagram ad session: a detailed answer, then a shell notification
    /// (stored as a synthetic message) and a short reply to it. Both belong to
    /// the exchange, in order.
    #[test]
    fn a_detailed_answer_survives_a_short_reply_to_a_later_notification() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY);
            CREATE TABLE session_message(id TEXT, session_id TEXT, type TEXT, seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
            INSERT INTO session_v2 VALUES ('s');
            INSERT INTO session_message VALUES
              ('u', 's', 'user', 1, 1, 1, '{"text":"can we reward all six boxes?"}'),
              ('a1', 's', 'assistant', 2, 2, 2, '{"content":[{"type":"text","text":"Next I am checking whether Meta can reward matches."}]}'),
              ('a2', 's', 'assistant', 3, 3, 3, '{"content":[{"type":"text","text":"Done. Meta cannot reward people who match more boxes."}]}'),
              ('sy', 's', 'synthetic', 4, 4, 4, '{"text":"<shell state=\"completed\">"}'),
              ('a3', 's', 'assistant', 5, 5, 5, '{"content":[{"type":"text","text":"That notification is just the browser closing."}]}'),
              ('i', 's', 'idle', 6, 6, 6, '{}');
            "#,
        )
        .unwrap();
        let (rows, _) = text_rows(&conn, "s", 100).unwrap();
        let turns = turns_from_rows(&rows);
        assert_eq!(turns.len(), 1);
        assert_eq!(
            turns[0].it,
            "That notification is just the browser closing."
        );
        assert_eq!(
            turns[0].replies,
            vec![
                "Next I am checking whether Meta can reward matches.",
                "Done. Meta cannot reward people who match more boxes.",
                "That notification is just the browser closing.",
            ]
        );
    }

    #[test]
    fn v1_transcript_export_still_uses_its_cli() {
        let (_dir, inner, runner) = fixture();
        let request = CommandRequest::new("opencode", vec!["export".into(), "a".into()]);
        assert_eq!(
            runner.run(&request).unwrap().stdout_text().unwrap(),
            "from-cli\n"
        );
        assert_eq!(
            inner.requests.lock().unwrap().last().unwrap(),
            &request.args
        );
    }

    #[test]
    fn unmigrated_v1_transcript_in_a_v2_store_is_inspectable_locally() {
        let (_dir, inner, runner) = v2_fixture(true);
        let out = runner
            .run(&CommandRequest::new(
                "opencode",
                vec!["export".into(), "legacy".into()],
            ))
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(value["messages"][0]["info"]["role"], "assistant");
        assert_eq!(value["messages"][0]["parts"][0]["text"], "legacy answer");
        assert_eq!(inner.requests.lock().unwrap().len(), 1);
    }

    #[test]
    fn v2_shells_and_compaction_preserve_running_and_terminal_status() {
        use super::super::opencode_live::held_state;
        use crate::domain::SessionState;
        let (_dir, inner, runner) = v2_fixture(false);
        let db = Connection::open(&inner.db).unwrap();
        for kind in ["shell", "compaction"] {
            db.execute("INSERT OR REPLACE INTO session_message VALUES ('activity','fork',?1,1,15000,16000,'{\"status\":\"running\"}')", [kind]).unwrap();
            assert_eq!(
                held_state(Some(&last(&runner, "fork")), None, 10000).0,
                SessionState::Working
            );
            db.execute(
                "UPDATE session_message SET data=?1 WHERE id='activity'",
                [if kind == "shell" {
                    "{\"status\":\"exited\"}"
                } else {
                    "{\"status\":\"completed\"}"
                }],
            )
            .unwrap();
            assert_eq!(
                held_state(Some(&last(&runner, "fork")), None, 10000).0,
                SessionState::NeedsInput
            );
        }
    }

    #[test]
    fn v2_path_contract_is_tried_when_v1_db_command_is_absent() {
        struct V2Path {
            path: PathBuf,
            calls: Mutex<Vec<Vec<String>>>,
        }
        impl CommandRunner for V2Path {
            fn run(&self, request: &CommandRequest) -> Result<CommandOutput> {
                self.calls.lock().unwrap().push(request.args.clone());
                let ok = request.args == ["debug", "paths", "db"];
                Ok(CommandOutput {
                    status: if ok { 0 } else { 1 },
                    stdout: if ok {
                        format!("{}\n", self.path.display()).into_bytes()
                    } else {
                        Vec::new()
                    },
                    stderr: Vec::new(),
                })
            }
        }
        let (_dir, fixture, _) = v2_fixture(false);
        let inner = Arc::new(V2Path {
            path: fixture.db.clone(),
            calls: Mutex::default(),
        });
        let runner = DirectDbRunner::new(inner.clone(), "opencode-v2".into());
        let path = runner
            .run(&CommandRequest::new(
                "opencode-v2",
                vec!["db".into(), "path".into()],
            ))
            .unwrap();
        assert_eq!(
            path.stdout_text().unwrap().trim(),
            fixture.db.to_str().unwrap()
        );
        assert_eq!(
            *inner.calls.lock().unwrap(),
            vec![vec!["db", "path"], vec!["debug", "paths", "db"]]
        );
        assert!(runner
            .query("SELECT id FROM session", Duration::from_secs(1))
            .is_ok());
        assert_eq!(inner.calls.lock().unwrap().len(), 2);
    }

    #[test]
    fn a_running_subagent_resolves_to_its_top_level_session() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE session_v2(id TEXT PRIMARY KEY, parent_id TEXT);
             INSERT INTO session_v2 VALUES
                ('root', NULL),
                ('child', 'root'),
                ('grandchild', 'child'),
                ('other', NULL);",
        )
        .unwrap();
        let ids = ["child", "other", "grandchild", "missing", "weird id"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        let roots: std::collections::BTreeSet<String> =
            ["root"].into_iter().map(str::to_owned).collect();
        assert_eq!(ancestor_roots(&db, &ids), roots);
        let by_id = root_by_id(&db, &ids);
        assert_eq!(by_id.get("child").map(String::as_str), Some("root"));
        assert_eq!(by_id.get("grandchild").map(String::as_str), Some("root"));
        assert!(!by_id.contains_key("other"));
        assert!(!by_id.contains_key("missing"));
    }

    #[test]
    fn running_memory_housekeeping_does_not_keep_its_parent_working() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE session_v2(id TEXT PRIMARY KEY, title TEXT, parent_id TEXT);
             INSERT INTO session_v2 VALUES
                ('a', 'A', NULL),
                ('a_mem', 'opencode-memory extraction', 'a'),
                ('b', 'B', NULL),
                ('b_mem', 'opencode-memory recall selector', 'b'),
                ('b_task', 'Research', 'b');",
        )
        .unwrap();
        let ids = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<BTreeSet<_>>();
        assert_eq!(working_subagent_parents(&db, &ids(&["a_mem"])), ids(&[]));
        assert_eq!(
            working_subagent_parents(&db, &ids(&["a_mem", "b_mem", "b_task"])),
            ids(&["b"])
        );
    }

    #[test]
    fn a_v1_subagent_resolves_through_the_session_table() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE session(id TEXT PRIMARY KEY, parent_id TEXT);
             CREATE TABLE session_v2(id TEXT PRIMARY KEY, parent_id TEXT);
             INSERT INTO session_v2 VALUES ('root', NULL);
             INSERT INTO session VALUES ('root', NULL), ('child', 'root');",
        )
        .unwrap();
        let ids = ["child"].into_iter().map(str::to_owned).collect();
        let roots: std::collections::BTreeSet<String> =
            ["root"].into_iter().map(str::to_owned).collect();
        assert_eq!(ancestor_roots(&db, &ids), roots);
    }

    /// A V2 history with a few stray V1 rows, the shape a V1 test run
    /// sharing the store leaves behind.
    fn large_mixed_store(broken_legacy: bool) -> (tempfile::TempDir, DirectDbRunner) {
        let (dir, inner, _) = v2_fixture(true);
        let db = Connection::open(&inner.db).unwrap();
        db.execute_batch(
            "CREATE INDEX sm_seq ON session_message(session_id, seq);
             CREATE INDEX m_session ON message(session_id, time_created, id);
             CREATE INDEX p_message ON part(message_id, id);
             CREATE INDEX p_session ON part(session_id);
             BEGIN;",
        )
        .unwrap();
        for session in 0..50 {
            db.execute(
                "INSERT INTO session_v2 VALUES (?1, 'bulk', 'p', '/bulk', NULL, NULL, ?2, ?2, NULL)",
                rusqlite::params![format!("bulk{session}"), 20_000 + session],
            )
            .unwrap();
            for seq in 0..40 {
                db.execute(
                    "INSERT INTO session_message VALUES (?1, ?2, 'assistant', ?3, ?3, ?3, '{\"content\":[{\"type\":\"text\",\"text\":\"padding padding padding\"}]}')",
                    rusqlite::params![format!("bulk{session}-{seq}"), format!("bulk{session}"), seq],
                )
                .unwrap();
            }
        }
        db.execute_batch("COMMIT;").unwrap();
        if broken_legacy {
            // A V1 schema this build cannot project: the legacy pass fails.
            db.execute_batch("DROP TABLE message; CREATE TABLE message(id TEXT, session_id TEXT);")
                .unwrap();
        }
        let runner = DirectDbRunner::new(inner.clone(), "opencode".into());
        (dir, runner)
    }

    fn listing(runner: &DirectDbRunner, timeout: Duration) -> Result<Vec<String>> {
        let mut request = db_request(&format!(
            "{} ORDER BY s.time_updated DESC LIMIT 2000",
            super::super::opencode::GLOBAL_SESSION_ROWS
        ));
        request.timeout = timeout;
        let out = runner.run(&request)?;
        Ok(out
            .stdout_text()?
            .lines()
            .skip(1)
            .map(|line| {
                serde_json::from_str::<serde_json::Value>(line).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect())
    }

    fn record_ids(runner: &DirectDbRunner, sql: &str) -> Vec<String> {
        let out = runner.run(&db_request(sql)).unwrap();
        out.stdout_text()
            .unwrap()
            .lines()
            .skip(1)
            .map(|line| {
                serde_json::from_str::<serde_json::Value>(line).unwrap()["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    #[test]
    fn choosing_the_window_first_lists_the_same_sessions_as_sorting_every_row() {
        let (_dir, runner) = large_mixed_store(false);
        for (limit, oldest_first) in [(10, false), (1000, true)] {
            let plain = format!(
                "{} ORDER BY s.time_updated {} LIMIT {limit}",
                super::super::opencode::GLOBAL_SESSION_ROWS,
                if oldest_first { "ASC" } else { "DESC" },
            );
            let windowed = super::super::opencode::global_session_query(limit, oldest_first);
            assert_ne!(plain, windowed);
            assert_eq!(
                record_ids(&runner, &windowed),
                record_ids(&runner, &plain),
                "limit {limit} oldest_first {oldest_first}"
            );
        }
    }

    #[test]
    fn stray_v1_rows_are_listed_once_after_v2() {
        let (_dir, runner) = large_mixed_store(false);
        let ids = listing(&runner, Duration::from_secs(3)).unwrap();
        // 50 bulk + root + fork from V2, and the unmigrated V1 session.
        assert_eq!(ids.len(), 53);
        assert_eq!(ids.last().unwrap(), "legacy");
        assert_eq!(ids.iter().filter(|id| *id == "root").count(), 1);
    }

    /// The listing's correlated latest-message lookups must stay index
    /// searches. A V1 UNION ALL branch turns each into a scan of all of V2's
    /// history, which took the real 27 GB store from 75 ms to over a minute.
    #[test]
    fn split_passes_use_flattened_indexed_views() {
        let (dir, _runner) = large_mixed_store(false);
        let sql = format!(
            "EXPLAIN QUERY PLAN {} ORDER BY s.time_updated DESC LIMIT 100",
            super::super::opencode::GLOBAL_SESSION_ROWS
        );
        let plan = |projection| {
            let db = Connection::open_with_flags(
                dir.path().join("channel-override.db"),
                OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .unwrap();
            assert!(install_views(&db, projection).unwrap().legacy);
            let mut statement = db.prepare(&sql).unwrap();
            let rows = statement
                .query_map([], |row| row.get::<_, String>(3))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>()
                .unwrap();
            rows.join("\n")
        };
        let combined = plan(Projection::Combined);
        assert!(combined.contains("SCAN main.session_message"), "{combined}");
        for projection in [Projection::V2Only, Projection::LegacyOnly] {
            let plan = plan(projection);
            assert!(!plan.contains("SCAN main.session_message"), "{plan}");
            assert!(!plan.contains("SCAN main.message"), "{plan}");
        }
    }

    #[test]
    fn a_failing_v1_pass_still_lists_every_v2_session() {
        let (_dir, runner) = large_mixed_store(true);
        let ids = listing(&runner, Duration::from_secs(3)).unwrap();
        assert_eq!(ids.len(), 52);
        assert!(!ids.contains(&"legacy".to_owned()));
    }
}
