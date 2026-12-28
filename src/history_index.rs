//! Derived, text-only provider history. Provider storage is always read-only.
//! A transaction on this database elects one writer across dashboard instances;
//! WAL readers keep searching the previous index while it catches up.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};

/// Full-text candidates read per query, newest indexed first. A rare query has
/// fewer, so nothing is dropped; a very common word keeps the most recent
/// documents instead of an arbitrary prefix. (Ordering by bm25 instead costs
/// 300 ms on common words and favors the shortest documents.)
const SEARCH_CANDIDATES: i64 = 3000;
// Full-v2 persistent-reader measurements favor 256 MiB; larger mappings did
// not help the dominant provider and slowed some new-needle reads. SQLite
// may use less (or none) on an unsupported platform. Legacy readers stay as-is.
const READER_MMAP_BYTES: i64 = 256 << 20;

/// Interactive activity shared by the search and migration threads. No provider
/// database is involved. Migration never waits while holding a source read snapshot.
#[derive(Default)]
struct SearchActivity(
    std::sync::Mutex<Option<Instant>>,
    std::sync::atomic::AtomicUsize,
    #[cfg(test)] std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
);

impl SearchActivity {
    fn note(&self) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
    }

    fn wait(&self, cancelled: &AtomicBool, quiet: Duration) -> bool {
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return false;
            }
            let delay = self
                .0
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .map(|last| quiet.saturating_sub(last.elapsed()))
                .unwrap_or_default();
            if delay.is_zero() && self.1.load(Ordering::SeqCst) == 0 {
                return true;
            }
            // Tests observe an actual paused wait iteration, not an assumed
            // scheduling interval. This hook does not exist in app builds.
            #[cfg(test)]
            if let Some(paused) = self.2.lock().unwrap().as_ref() {
                let _ = paused.send(());
            }
            std::thread::sleep(if delay.is_zero() {
                Duration::from_millis(10)
            } else {
                delay.min(Duration::from_millis(10))
            });
        }
    }
}

fn search_activity() -> &'static SearchActivity {
    static ACTIVITY: std::sync::OnceLock<SearchActivity> = std::sync::OnceLock::new();
    ACTIVITY.get_or_init(SearchActivity::default)
}

/// Reserve disk/CPU for searches until two seconds after the last key.
pub fn note_interactive_search() {
    search_activity().note();
}

/// Keep migration paused for the entire scan, even when cold I/O takes longer
/// than the key-idle timeout. Dropping the guard starts the quiet interval.
pub struct InteractiveSearchGuard;
impl Drop for InteractiveSearchGuard {
    fn drop(&mut self) {
        search_activity().note();
        search_activity().1.fetch_sub(1, Ordering::SeqCst);
    }
}
pub fn interactive_search_guard() -> InteractiveSearchGuard {
    search_activity().1.fetch_add(1, Ordering::SeqCst);
    InteractiveSearchGuard
}

fn migration_turn(cancelled: &AtomicBool) -> bool {
    search_activity().wait(cancelled, Duration::from_secs(2))
}

/// Adapt document counts to keep migration work near a 25 ms slice. A single
/// unusually large document or SQLite merge may exceed it; never promise a hard cap.
// FTS5's structure record starts with a four-byte cookie followed by SQLite
// varints for level count and total segment count. Stop incremental optimize
// once one segment remains, independently of total_changes bookkeeping.
fn migration_segment_count(db: &Connection) -> Result<u64> {
    let block: Vec<u8> =
        db.query_row("SELECT block FROM messages_fts_data WHERE id=10", [], |r| {
            r.get(0)
        })?;
    let mut at = 4usize;
    let mut varint = || -> Result<u64> {
        let mut value = 0u64;
        for n in 0..9 {
            let byte = *block.get(at).context("invalid FTS5 structure record")?;
            at += 1;
            if n == 8 {
                return Ok((value << 8) | u64::from(byte));
            }
            value = (value << 7) | u64::from(byte & 0x7f);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        unreachable!()
    };
    let _levels = varint()?;
    varint()
}

fn migration_batch_size(current: i64, elapsed: Duration) -> i64 {
    if elapsed > Duration::from_millis(40) {
        (current / 2).max(1)
    } else if elapsed < Duration::from_millis(10) {
        (current * 2).min(256)
    } else {
        current
    }
}

pub const REFRESH_INTERVAL: Duration = Duration::from_secs(30);

/// Bump when the indexed content changes, so unchanged sessions are reindexed.
/// 2: assistant text and tool calls that OpenCode now stores in `session_part`.
const TOOL_TEXT_VERSION: i64 = 2;

/// A picker text match. `distance` is the span of the tightest cluster of
/// the query words; zero means the query itself, or its compound spelling
/// ("archive licht" for "Archivlicht"), appears as written.
#[derive(Clone, Debug)]
pub struct SearchHit {
    pub snippet: String,
    pub distance: u32,
    /// Some matched word only starts with, or inflects, the query word.
    pub partial: bool,
    pub created_ms: i64,
    /// How many messages of the session matched; a chat that keeps coming
    /// back to the query is likelier the one wanted than a single mention.
    pub mentions: u32,
}

impl SearchHit {
    /// Smaller sorts first: phrase, then tight cluster, then whole words,
    /// then the session that mentions the query most.
    pub fn rank(&self) -> TextRank {
        TextRank::new(self.distance, self.partial).with_mentions(self.mentions)
    }

    /// The rank of the matched text alone, which picks a session's snippet.
    fn text_rank(&self) -> TextRank {
        TextRank::new(self.distance, self.partial)
    }
}

/// Ordering of picker text matches; ties fall to the caller's recency.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct TextRank {
    tier: u8,
    partial: bool,
    distance: u32,
    /// Fewer mentions sort later: 0 is the most mentioned.
    sparse: u8,
}

const MENTION_TIERS: u8 = 6;

impl TextRank {
    pub fn new(distance: u32, partial: bool) -> Self {
        // Spans of a few words apart are as good as each other; only a
        // clearly looser cluster ranks lower, so recency can break ties.
        let tier = match distance {
            0 => 0,
            1..=60 => 1,
            61..=200 => 2,
            201..=1000 => 3,
            _ => 4,
        };
        Self {
            tier,
            partial,
            distance,
            sparse: MENTION_TIERS,
        }
    }

    /// Order equal matches by how many messages matched, in doubling steps
    /// (1, 2-3, 4-7, up to 64 or more) so a few extra mentions do not decide.
    pub fn with_mentions(mut self, mentions: u32) -> Self {
        let tier = mentions.max(1).ilog2().min(u32::from(MENTION_TIERS)) as u8;
        self.sparse = MENTION_TIERS - tier;
        self
    }

    /// The doubling step of the mention count, 0 for a single mention.
    pub fn mention_steps(&self) -> u8 {
        MENTION_TIERS - self.sparse
    }

    /// How far the matched words are from appearing together as written;
    /// 0 is an exact phrase of whole words. Distance counts twice as much as
    /// matching only part of a word.
    pub fn looseness(&self) -> u8 {
        2 * self.tier + u8::from(self.partial)
    }
}

/// What the typo stage looks for: see `HistoryIndex::typo_lookup`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TypoLookup {
    /// Any word of the needle spelled with a typo, in sessions found by that.
    Anywhere,
    /// Sessions were found, all by word start or inflection ("recieve the
    /// messages"): the needle's words with one of them misspelled, adjacent
    /// first and words merely near each other after them, only in sessions
    /// not already found.
    Near,
    /// A session has the needle's words as typed ("arche can now work" in
    /// another session): only the phrase itself with one word misspelled,
    /// never words merely near each other, only in sessions not already
    /// found. A spelled-right phrase is not padded with loose matches.
    Phrase,
    /// The last token is visibly unfinished in a strong existing result.
    /// Keep it a literal word prefix while allowing typos earlier in the phrase.
    Unfinished,
    /// As above, retaining loose matches for typos earlier in the query.
    UnfinishedNear,
}

/// Byte span of a match inside the text `text_hit` was given.
#[derive(Clone, Debug)]
pub(crate) struct TextHit {
    pub start: usize,
    pub end: usize,
    pub distance: u32,
    pub partial: bool,
}

impl TextHit {
    pub fn rank(&self) -> TextRank {
        TextRank::new(self.distance, self.partial)
    }
}

/// Find `needle` in `text`. ASCII case folding keeps the returned offsets
/// valid in the original string.
pub(crate) fn text_hit(text: &str, needle: &str) -> Option<TextHit> {
    let needle = needle.trim().to_ascii_lowercase();
    if needle.chars().count() < 3 {
        return None;
    }
    text_hit_lower(&text.to_ascii_lowercase(), &needle)
}

/// `text_hit` for a text and needle that are already ASCII-lowercase.
pub(crate) fn text_hit_lower(text: &str, needle: &str) -> Option<TextHit> {
    let needle = needle.trim();
    if needle.chars().count() < 3 {
        return None;
    }
    if let Some(hit) = phrase_hit(text, needle) {
        return Some(hit);
    }
    let tokens: Vec<&str> = needle
        .split_whitespace()
        .filter(|token| token.chars().count() >= 3)
        .collect();
    if tokens.len() < 2 {
        return tokens.first().and_then(|token| {
            split_forms(token)
                .iter()
                .find_map(|form| phrase_hit(text, form))
        });
    }
    if let Some(hit) = compound_forms(&tokens)
        .iter()
        .find_map(|form| phrase_hit(text, form))
    {
        return Some(hit);
    }
    // A word matches only if it contains this much of the token: cheap to
    // test, and it spares tokenizing a text that cannot match.
    if tokens.iter().any(|token| !text.contains(word_core(token))) {
        return None;
    }
    let hits: Vec<Vec<(usize, usize, bool)>> =
        tokens.iter().map(|token| word_hits(text, token)).collect();
    if hits.iter().any(|group| group.is_empty()) {
        return None;
    }
    tightest(&hits)
}

/// Query-only data shared by all rows of one history search. The one-off
/// matcher above remains the reference and avoids eager setup for UI labels.
pub(crate) struct PreparedRanker<'a> {
    needle: &'a str,
    phrase: memchr::memmem::Finder<'a>,
    searchable: bool,
    typos: bool,
    phrase_typos: bool,
    near_typos: bool,
    fallback: std::cell::OnceCell<RankFallback<'a>>,
}

struct RankFallback<'a> {
    forms: Vec<memchr::memmem::Finder<'static>>,
    words: Vec<RankWord<'a>>,
    valid_word_cores: bool,
}

struct RankWord<'a> {
    token: &'a str,
    stem: &'a str,
    core: memchr::memmem::Finder<'a>,
}

impl<'a> PreparedRanker<'a> {
    pub(crate) fn new(lowered: &'a str) -> Self {
        let needle = lowered.trim();
        Self {
            needle,
            phrase: memchr::memmem::Finder::new(needle),
            searchable: needle.chars().take(3).count() == 3,
            typos: false,
            phrase_typos: false,
            near_typos: false,
            fallback: std::cell::OnceCell::new(),
        }
    }

    /// Also accept words that are the query's words with a typo.
    pub(crate) fn with_typos(mut self) -> Self {
        self.typos = true;
        self
    }

    /// Accept only the query's words one after another with a typo in one
    /// of them. Used next to a session that has the words as typed.
    pub(crate) fn with_phrase_typos(mut self) -> Self {
        self.typos = true;
        self.phrase_typos = true;
        self
    }

    /// Accept the phrase with a typo, and words just near each other with
    /// one misspelled; the phrase ranks first.
    pub(crate) fn with_near_typos(mut self) -> Self {
        self.typos = true;
        self.near_typos = true;
        self
    }

    fn prepare_fallback(needle: &'a str) -> RankFallback<'a> {
        let tokens: Vec<_> = needle
            .split_whitespace()
            .filter(|token| token.chars().count() >= 3)
            .collect();
        let (forms, words): (_, Vec<_>) = if tokens.len() < 2 {
            (
                tokens
                    .first()
                    .map_or_else(Vec::new, |token| split_forms(token)),
                Vec::new(),
            )
        } else {
            let forms = compound_forms(&tokens);
            let words = tokens
                .into_iter()
                .map(|token| RankWord {
                    token,
                    stem: stem(token),
                    core: memchr::memmem::Finder::new(word_core(token)),
                })
                .collect();
            (forms, words)
        };
        let valid_word_cores = words
            .iter()
            .all(|word| word_core(word.token).chars().all(char::is_alphanumeric));
        RankFallback {
            forms: forms
                .iter()
                .map(|form| memchr::memmem::Finder::new(form).into_owned())
                .collect(),
            words,
            valid_word_cores,
        }
    }

    fn hit(&self, text: &str) -> Option<TextHit> {
        if self.phrase_typos || self.near_typos {
            // Eligible: the phrase with a typo (`Phrase`), and for `Near` the
            // words near each other with one misspelled, as in a search that
            // found nothing. Ranked: the phrase, its words one after another,
            // comes first (it spans fewer bytes).
            return self
                .searchable
                .then(|| {
                    typo_phrase_hit_lower(text, self.needle).or_else(|| {
                        self.near_typos
                            .then(|| typo_hit_lower(text, self.needle))
                            .flatten()
                    })
                })
                .flatten();
        }
        self.exact_hit(text).or_else(|| {
            if self.typos && self.searchable {
                typo_hit_lower(text, self.needle)
            } else {
                None
            }
        })
    }

    fn exact_hit(&self, text: &str) -> Option<TextHit> {
        if !self.searchable {
            return None;
        }
        if let Some(hit) = finder_phrase_hit(text, &self.phrase) {
            return Some(hit);
        }
        let fallback = self
            .fallback
            .get_or_init(|| Self::prepare_fallback(self.needle));
        if let Some(hit) = fallback
            .forms
            .iter()
            .find_map(|form| finder_phrase_hit(text, form))
        {
            return Some(hit);
        }
        if fallback.words.is_empty()
            || !fallback.valid_word_cores
            || fallback
                .words
                .iter()
                .any(|word| word.core.find(text.as_bytes()).is_none())
        {
            return None;
        }
        let hits: Vec<_> = fallback
            .words
            .iter()
            .map(|word| {
                word_hits_from(
                    text,
                    word.token,
                    word.core.find_iter(text.as_bytes()),
                    |found| found.starts_with(word.token) || stems_match(word.stem, found),
                )
            })
            .collect();
        if hits.iter().any(Vec::is_empty) {
            return None;
        }
        tightest(&hits)
    }
}

/// `form` as a substring, preferring an occurrence that is not inside a
/// longer word.
fn phrase_hit(text: &str, form: &str) -> Option<TextHit> {
    phrase_hit_from(
        text,
        form.len(),
        text.match_indices(form).map(|(offset, _)| offset),
    )
}

fn finder_phrase_hit(text: &str, finder: &memchr::memmem::Finder<'_>) -> Option<TextHit> {
    // All needles are nonempty valid UTF-8, so any match in valid UTF-8
    // starts and ends at character boundaries. Both iterators skip overlaps.
    phrase_hit_from(
        text,
        finder.needle().len(),
        finder.find_iter(text.as_bytes()),
    )
}

fn phrase_hit_from(text: &str, len: usize, starts: impl Iterator<Item = usize>) -> Option<TextHit> {
    let mut first = None;
    for start in starts {
        let end = start + len;
        let whole = !text[..start]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
            && !text[end..]
                .chars()
                .next()
                .is_some_and(char::is_alphanumeric);
        let hit = TextHit {
            start,
            end,
            distance: 0,
            partial: !whole,
        };
        if whole {
            return Some(hit);
        }
        first.get_or_insert(hit);
    }
    first
}

/// The words joined the way a compound is spelled, with and without the
/// inflection of the leading words: "archive licht" is "archivlicht".
fn compound_forms(tokens: &[&str]) -> Vec<String> {
    let raw = tokens.concat();
    let mut stemmed = String::new();
    for (index, token) in tokens.iter().enumerate() {
        if index + 1 < tokens.len() {
            stemmed.push_str(inflection_stem(token).unwrap_or(token));
        } else {
            stemmed.push_str(token);
        }
    }
    let mut forms = vec![raw];
    if stemmed != forms[0] {
        forms.push(stemmed);
    }
    forms
}

/// A single long word read as two words: "archivlicht" is "archiv licht".
fn split_forms(token: &str) -> Vec<String> {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() < 8 {
        return Vec::new();
    }
    (4..=chars.len() - 4)
        .map(|at| {
            let left: String = chars[..at].iter().collect();
            let right: String = chars[at..].iter().collect();
            format!("{left} {right}")
        })
        .collect()
}

/// Words of `text` that match `token`, with whether each is exactly the token.
/// Every matching word starts with the token's core (see `word_core`), so only
/// the places the core occurs are looked at, not every word of the text.
fn word_hits(text: &str, token: &str) -> Vec<(usize, usize, bool)> {
    let core = word_core(token);
    if core.chars().any(|ch| !ch.is_alphanumeric()) {
        return Vec::new();
    }
    word_hits_from(
        text,
        token,
        text.match_indices(core).map(|(offset, _)| offset),
        |word| word_matches(token, word),
    )
}

fn word_hits_from(
    text: &str,
    token: &str,
    starts: impl Iterator<Item = usize>,
    matches: impl Fn(&str) -> bool,
) -> Vec<(usize, usize, bool)> {
    let mut hits = Vec::new();
    for start in starts {
        if text[..start]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
        {
            continue;
        }
        let end = text[start..]
            .char_indices()
            .find(|(_, ch)| !ch.is_alphanumeric())
            .map_or(text.len(), |(offset, _)| start + offset);
        let word = &text[start..end];
        if matches(word) {
            hits.push((start, end, word == token));
        }
    }
    hits
}

/// A word matches a query word when it starts with it ("lead" finds
/// "leads", "licht" does not find "ermöglicht") or is a close inflection.
fn word_matches(query: &str, word: &str) -> bool {
    word.starts_with(query) || stems_match(stem(query), word)
}

fn stems_match(query_stem: &str, word: &str) -> bool {
    let word_stem = stem(word);
    if query_stem == word_stem {
        return true;
    }
    let shared: usize = query_stem
        .chars()
        .zip(word_stem.chars())
        .take_while(|(left, right)| left == right)
        .map(|(ch, _)| ch.len_utf8())
        .sum();
    shared >= 5 && is_inflection(&query_stem[shared..]) && is_inflection(&word_stem[shared..])
}

/// The first (at most five) bytes of the token's stem: every word that
/// `word_matches` the token holds them.
fn word_core(token: &str) -> &str {
    let stem = stem(token);
    let mut end = stem.len().min(5);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    &stem[..end]
}

fn stem(word: &str) -> &str {
    for suffix in ["tion", "ing", "ion", "es", "ed", "se", "s", "e", "d"] {
        if let Some(stem) = word.strip_suffix(suffix) {
            if stem.len() >= 5 {
                return stem;
            }
        }
    }
    word
}

fn is_inflection(rest: &str) -> bool {
    matches!(
        rest,
        "" | "e" | "s" | "es" | "ed" | "d" | "ing" | "se" | "ion" | "tion"
    )
}

fn tightest(groups: &[Vec<(usize, usize, bool)>]) -> Option<TextHit> {
    let mut best: Option<TextHit> = None;
    for &(origin_start, origin_end, origin_whole) in &groups[0] {
        let mut span_start = origin_start;
        let mut span_end = origin_end;
        let mut partial = !origin_whole;
        let mut ok = true;
        let origin_mid = origin_start + (origin_end - origin_start) / 2;
        for group in &groups[1..] {
            let Some(&(start, end, whole)) = group.iter().min_by_key(|(start, end, _)| {
                let mid = start + (end - start) / 2;
                mid.abs_diff(origin_mid)
            }) else {
                ok = false;
                break;
            };
            span_start = span_start.min(start);
            span_end = span_end.max(end);
            partial |= !whole;
        }
        if !ok {
            continue;
        }
        let distance = (span_end - span_start) as u32;
        let candidate = TextHit {
            start: span_start,
            end: span_end,
            distance,
            partial,
        };
        if !best
            .as_ref()
            .is_some_and(|hit| candidate.rank() >= hit.rank())
        {
            best = Some(candidate);
        }
    }
    best
}

/// How many edits a query word may be off by and still match a word of the
/// text: none for short words, which would match too much, one up to eight
/// letters, two beyond.
fn typo_budget(token: &str) -> usize {
    if !token.chars().all(char::is_alphanumeric) {
        return 0;
    }
    match token.chars().count() {
        0..=4 => 0,
        5..=8 => 1,
        _ => 2,
    }
}

/// Edit distance counting an insertion, deletion, substitution or swap of two
/// neighbours as one edit, up to `limit`.
fn edit_distance_within(left: &[char], right: &[char], limit: usize) -> bool {
    if left.len().abs_diff(right.len()) > limit {
        return false;
    }
    let mut older: Vec<usize> = Vec::new();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (row, &a) in left.iter().enumerate() {
        let mut current = vec![row + 1];
        for (column, &b) in right.iter().enumerate() {
            let mut cost = usize::from(a != b);
            cost = (previous[column] + cost)
                .min(previous[column + 1] + 1)
                .min(current[column] + 1);
            if row > 0 && column > 0 && a == right[column - 1] && left[row - 1] == b {
                cost = cost.min(older[column - 1] + 1);
            }
            current.push(cost);
        }
        older = std::mem::replace(&mut previous, current);
    }
    previous[right.len()] <= limit
}

/// A word that is the query word with a typo, or starts with it: "arche"
/// for "archie". The first letter is never the typo, which people rarely get
/// wrong and which keeps the candidates few.
fn typo_matches(token: &[char], budget: usize, word: &str) -> bool {
    let mut letters = word.chars();
    if letters.next() != token.first().copied() {
        return false;
    }
    let word: Vec<char> = word.chars().collect();
    (token.len().saturating_sub(budget)..=token.len() + budget)
        .filter(|&length| length <= word.len())
        .any(|length| edit_distance_within(token, &word[..length], budget))
}

/// `text_hit_lower` that also accepts words with a typo. Slower, as it reads
/// every word of `text`, so only a search that found nothing better uses it.
pub(crate) fn typo_hit_lower(text: &str, needle: &str) -> Option<TextHit> {
    typo_hit_lower_with_last(text, needle, false)
}

fn typo_hit_lower_with_last(text: &str, needle: &str, literal_last: bool) -> Option<TextHit> {
    let tokens: Vec<&str> = needle
        .split_whitespace()
        .filter(|token| token.chars().count() >= 3)
        .collect();
    if tokens.is_empty() || tokens.iter().all(|token| typo_budget(token) == 0) {
        return None;
    }
    let letters: Vec<(Vec<char>, usize)> = tokens
        .iter()
        .map(|token| (token.chars().collect(), typo_budget(token)))
        .collect();
    let mut groups: Vec<Vec<(usize, usize, bool)>> = vec![Vec::new(); tokens.len()];
    let mut start = None;
    for (offset, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (ch.is_alphanumeric(), start) {
            (true, None) => start = Some(offset),
            (false, Some(from)) => {
                start = None;
                let word = &text[from..offset];
                for (index, token) in tokens.iter().enumerate() {
                    let (chars, budget) = &letters[index];
                    if word_matches(token, word) {
                        groups[index].push((from, offset, word == *token));
                    } else if !(literal_last && index + 1 == tokens.len())
                        && *budget > 0
                        && typo_matches(chars, *budget, word)
                    {
                        groups[index].push((from, offset, false));
                    }
                }
            }
            _ => {}
        }
    }
    if groups.iter().any(Vec::is_empty) {
        return None;
    }
    let mut hit = tightest(&groups)?;
    hit.partial = true;
    Some(hit)
}

/// Words of a query that a typo can be told from the words around it: at
/// least three of them, one that may be misspelled and two more that give it
/// its context ("arche" in "arche can now work"). Fewer is a word being typed.
const TYPO_PHRASE_MIN_WORDS: usize = 3;

fn phrase_typo_possible(lowered: &str) -> bool {
    let tokens: Vec<&str> = lowered
        .split_whitespace()
        .filter(|token| token.chars().count() >= 3)
        .collect();
    tokens.len() >= TYPO_PHRASE_MIN_WORDS && tokens.iter().any(|token| typo_budget(token) > 0)
}

/// The words of `needle` one after another in `text` (words of fewer than
/// three letters left out of both), at least one of them with a typo and at
/// least two spelled as typed or as a word they start. A phrase the text
/// has spelled right is `text_hit_lower`'s; this finds the same phrase
/// with a typo in it, and never words that only appear near each other.
pub(crate) fn typo_phrase_hit_lower(text: &str, needle: &str) -> Option<TextHit> {
    typo_phrase_hit_lower_with_last(text, needle, false)
}

fn typo_phrase_hit_lower_with_last(
    text: &str,
    needle: &str,
    literal_last: bool,
) -> Option<TextHit> {
    let tokens: Vec<&str> = needle
        .split_whitespace()
        .filter(|token| token.chars().count() >= 3)
        .collect();
    if tokens.len() < TYPO_PHRASE_MIN_WORDS {
        return None;
    }
    let letters: Vec<(Vec<char>, usize)> = tokens
        .iter()
        .map(|token| (token.chars().collect(), typo_budget(token)))
        .collect();
    if letters.iter().all(|(_, budget)| *budget == 0) {
        return None;
    }
    // Words that cannot be misspelled must appear in the text at all.
    if tokens
        .iter()
        .zip(&letters)
        .any(|(token, (_, budget))| *budget == 0 && !text.contains(word_core(token)))
    {
        return None;
    }
    let mut words: Vec<(usize, usize)> = Vec::new();
    let mut start = None;
    for (offset, ch) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        match (ch.is_alphanumeric(), start) {
            (true, None) => start = Some(offset),
            (false, Some(from)) => {
                start = None;
                if text[from..offset].chars().count() >= 3 {
                    words.push((from, offset));
                }
            }
            _ => {}
        }
    }
    'windows: for window in words.windows(tokens.len()) {
        let (mut typos, mut spelled) = (0, 0);
        for (position, ((token, (chars, budget)), &(from, to))) in
            tokens.iter().zip(&letters).zip(window).enumerate()
        {
            let word = &text[from..to];
            if word_matches(token, word) {
                spelled += 1;
            } else if !(literal_last && position + 1 == tokens.len())
                && *budget > 0
                && typo_matches(chars, *budget, word)
            {
                typos += 1;
            } else {
                continue 'windows;
            }
        }
        if typos >= 1 && spelled >= 2 {
            let (start, end) = (window[0].0, window[window.len() - 1].1);
            return Some(TextHit {
                start,
                end,
                distance: (end - start) as u32,
                partial: true,
            });
        }
    }
    None
}

/// `text_hit` for display: the match with a typo when there is no exact one.
pub(crate) fn text_hit_or_typo(text: &str, needle: &str) -> Option<TextHit> {
    text_hit(text, needle).or_else(|| {
        let needle = needle.trim().to_ascii_lowercase();
        typo_hit_lower(&text.to_ascii_lowercase(), &needle)
    })
}

/// Trigram candidates for `needle`: a superset of what `text_hit` accepts, so
/// SQLite narrows the search and Rust decides. Each word is cut to its
/// inflection stem ("archive" is "archiv"), which every spelling of it
/// contains. A compound ("archivlicht") contains every stem too, so the AND
/// finds it. A single long word also matches when written as two.
fn fts_query(needle: &str) -> String {
    let tokens: Vec<&str> = needle
        .split_whitespace()
        .filter(|token| token.chars().count() >= 3)
        .collect();
    if tokens.len() < 2 {
        let mut forms = vec![quote_fts(needle)];
        if let Some(token) = tokens.first() {
            forms.extend(split_forms(token).iter().map(|form| quote_fts(form)));
        }
        return forms.join(" OR ");
    }
    tokens
        .iter()
        .map(|token| quote_fts(inflection_stem(token).unwrap_or(token)))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Trigram candidates for the words of `lowered` including their typos, or
/// none when no word can be misspelled. A word with a typo still shares a
/// trigram with the intended word: each edit spoils at most three, and a word
/// of five letters has only three, so one with its middle letter wrong is the
/// one miss. Words that cannot be misspelled must appear as written.
fn typo_fts_query(lowered: &str) -> Option<String> {
    let mut any = false;
    let mut parts = Vec::new();
    for token in lowered.split_whitespace() {
        let letters: Vec<char> = token.chars().collect();
        if letters.len() < 3 {
            continue;
        }
        // The index keeps no positions, so only single trigrams can be asked.
        let grams: Vec<String> = letters
            .windows(3)
            .map(|gram| quote_fts(&gram.iter().collect::<String>()))
            .collect();
        if typo_budget(token) == 0 {
            parts.push(grams.join(" AND "));
            continue;
        }
        any = true;
        parts.push(format!("({})", grams.join(" OR ")));
    }
    any.then(|| parts.join(" AND "))
}

/// Rows of the first answer: wait for this many candidates...
const PARTIAL_MIN_ROWS: usize = 100;
/// ...and this many distinct sessions (what the picker shows)...
const PARTIAL_SESSIONS: usize = 10;
/// ...but never read more than this many rows before answering...
const PARTIAL_MAX_ROWS: usize = 1000;
/// ...or wait this long once something matched.
const PARTIAL_AFTER: Duration = Duration::from_millis(30);
/// Later early answers come no more often than this.
const PARTIAL_AGAIN: Duration = Duration::from_millis(120);

/// A candidate document as the search read it, kept so a longer needle can
/// be answered from it without asking SQLite again.
#[derive(Clone, Debug)]
pub struct CachedRow {
    pub id: i64,
    pub root: String,
    pub text: String,
    /// `text` ASCII-lowercased, once, for the ranking.
    pub lower: String,
    pub created_ms: i64,
}

#[derive(Debug)]
pub struct Fetched {
    pub rows: Vec<CachedRow>,
    pub continuation: Option<Continuation>,
    /// Nothing was left out: no query reached its limit and `visit` never
    /// stopped it. The rows are then every document the candidate queries match.
    pub complete: bool,
}

/// Progress tied to the committed document generation read in the SAME
/// SQLite snapshot as the rows. Never resume cached rows across a refresh.
#[derive(Clone, Debug)]
pub struct Continuation {
    generation: i64,
    needle: String,
    queries: Vec<QueryProgress>,
}

#[derive(Clone, Debug, Default)]
struct QueryProgress {
    count: i64,
    last_id: Option<i64>,
    exhausted: bool,
}

/// Whether the candidate rows of one needle contain those of another.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Narrowing {
    No,
    /// Every row the new needle's main query matches is among them. Rows that
    /// only match a long word read as two words ("arch ivlicht") may not be.
    Approximate,
    /// Every row the new needle's candidate queries match is among them.
    Exact,
}

/// Whether the rows `old` found (all of them, if the search was complete)
/// hold what `new` is looking for, so `new` can be answered from them.
pub fn narrowing(old: &str, new: &str) -> Narrowing {
    let (old, new) = (
        old.trim().to_ascii_lowercase(),
        new.trim().to_ascii_lowercase(),
    );
    if old.chars().count() < 3 || new.chars().count() < 3 {
        return Narrowing::No;
    }
    let (old_filters, new_filters) = (candidate_filters(&old), candidate_filters(&new));
    let covered = |new_filter: &Filter| {
        old_filters
            .iter()
            .any(|old_filter| filter_implies(new_filter, old_filter))
    };
    if new_filters.iter().all(covered) {
        Narrowing::Exact
    } else if filter_implies(&new_filters[0], &old_filters[0]) {
        Narrowing::Approximate
    } else {
        Narrowing::No
    }
}

/// Every row `a` keeps is kept by `b`: each of `b`'s substrings is inside one
/// of `a`'s.
fn filter_implies(a: &Filter, b: &Filter) -> bool {
    let strings = |filter: &Filter| -> Vec<String> {
        match filter {
            Filter::Like(terms) => terms.clone(),
            Filter::Scan(text) => vec![text.clone()],
        }
    };
    let held = strings(a);
    let inside = |needed: &String| held.iter().any(|text| text.contains(needed.as_str()));
    match b {
        Filter::Like(terms) => terms.iter().all(inside),
        Filter::Scan(text) => inside(text),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IndexFingerprint {
    state: HistoryIndexState,
    newest_document: i64,
    sessions: i64,
    content_generation: i64,
    catalog_generation: i64,
}

/// State observed by the index worker for the same resolved search file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoryIndexState {
    pub path: PathBuf,
    pub ready: bool,
    /// Whether the current index is selected instead of the legacy fallback.
    pub v2: bool,
}

#[derive(Clone, Debug)]
pub struct HistoryIndexUpdate {
    pub index: HistoryIndex,
    pub state: HistoryIndexState,
}

/// A reusable read-only connection to one index file.
pub struct Searcher {
    db: Connection,
    v2: bool,
    interrupt: Arc<rusqlite::InterruptHandle>,
    interrupted: Arc<AtomicBool>,
}

/// Opaque access to metadata in a verified candidate visitor's snapshot.
pub(crate) struct HitSnapshot<'a>(&'a Connection);

impl Searcher {
    #[cfg(test)]
    pub(crate) fn test_leave_read_transaction_open(&self) {
        self.db.execute_batch("BEGIN DEFERRED").unwrap();
    }

    #[cfg(test)]
    pub(crate) fn test_interrupt_every_operation(&self) {
        self.db.progress_handler(1, Some(|| true));
    }

    pub fn is_usable(&self) -> bool {
        self.db.is_autocommit()
    }

    /// Stops whatever statement runs on this connection, from any thread.
    pub fn interrupt_handle(&self) -> Arc<rusqlite::InterruptHandle> {
        self.interrupt.clone()
    }

    /// Whether the file has the v2 schema (trigram, no positions), searched
    /// with `LIKE`, rather than the old one, searched with `MATCH`.
    pub fn is_v2(&self) -> bool {
        self.v2
    }
}

/// Transaction cleanup must not run through the same progress cancellation
/// flag that just stopped its query: that can interrupt ROLLBACK and poison a
/// retained reader. A concurrent native interrupt can still race cleanup;
/// callers verify autocommit and reopen such a reader before its next request.
struct ReadSnapshot<'a> {
    transaction: Option<rusqlite::Transaction<'a>>,
    searcher: &'a Searcher,
}

impl std::ops::Deref for ReadSnapshot<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        self.transaction.as_ref().unwrap()
    }
}

impl Drop for ReadSnapshot<'_> {
    fn drop(&mut self) {
        self.searcher.db.progress_handler(0, None::<fn() -> bool>);
        if let Some(transaction) = self.transaction.take() {
            let _ = transaction.rollback();
        }
        let interrupted = self.searcher.interrupted.clone();
        self.searcher
            .db
            .progress_handler(500, Some(move || interrupted.load(Ordering::Relaxed)));
    }
}

fn is_v2_schema(db: &Connection) -> bool {
    db.query_row(
        "SELECT sql FROM sqlite_master WHERE name='messages_fts'",
        [],
        |row| row.get::<_, String>(0),
    )
    .optional()
    .ok()
    .flatten()
    .is_some_and(|sql| sql.contains("detail"))
}

/// What rows a candidate query keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Filter {
    /// `LIKE '%term%'` for each term, narrowed by the trigram index.
    Like(Vec<String>),
    /// Only wildcards and short stretches are left: nothing for the index to
    /// narrow, so documents are read newest first and checked for this text.
    Scan(String),
}

/// The filter for rows containing `text`. LIKE has two wildcards, so the
/// literal stretches between them stand in for the text: containing every
/// stretch of at least three characters is a superset of containing the text.
fn contains_filter(text: &str) -> Filter {
    let mut terms: Vec<String> = Vec::new();
    for run in text
        .split(['%', '_'])
        .filter(|run| run.chars().count() >= 3)
    {
        if !terms.iter().any(|term| term == run) {
            terms.push(run.to_owned());
        }
    }
    if terms.is_empty() {
        return Filter::Scan(text.to_owned());
    }
    terms.sort_by_key(|term| std::cmp::Reverse(term.chars().count()));
    Filter::Like(terms)
}

/// A single long word spelled as two words has at most this many splits
/// before it is covered by two looser filters instead of one per split.
const MAX_SPLIT_FILTERS: usize = 8;

/// Candidate filters for the ASCII-lowercase needle: every row `text_hit_lower`
/// can accept passes at least one. SQLite's LIKE ignores ASCII case the same
/// way the ranking does. Words under three characters never reach SQL, as a
/// two-character term makes SQLite read the whole index; the ranking still
/// sees them.
///
/// Several words: each word's inflection stem ("archive" is "archiv"), which
/// every spelling of it and the joined compound ("archivlicht") contain.
/// One long word also matches written as two ("archiv licht"): one filter
/// for the word, one for each split. Otherwise the needle itself.
fn candidate_filters(lowered: &str) -> Vec<Filter> {
    let trimmed = lowered.trim();
    let tokens: Vec<&str> = trimmed
        .split_whitespace()
        .filter(|token| token.chars().count() >= 3)
        .collect();
    match tokens.as_slice() {
        [token] if !split_forms(token).is_empty() => {
            let mut filters = vec![contains_filter(trimmed)];
            let forms = split_forms(token);
            if forms.len() <= MAX_SPLIT_FILTERS {
                filters.extend(forms.iter().map(|form| contains_filter(form)));
            } else {
                // Every split keeps the first four and the last four
                // characters, and either the first half or the second.
                let chars: Vec<char> = token.chars().collect();
                let half = chars.len() / 2;
                let part = |range: std::ops::Range<usize>| chars[range].iter().collect::<String>();
                let ends = (part(0..4), part(chars.len() - 4..chars.len()));
                for pair in [
                    [ends.0.clone(), part(half..chars.len())],
                    [part(0..half), ends.1.clone()],
                ] {
                    let mut terms = Vec::new();
                    for piece in &pair {
                        if let Filter::Like(found) = contains_filter(piece) {
                            terms.extend(found);
                        }
                    }
                    filters.push(if terms.is_empty() {
                        Filter::Scan(token.to_string())
                    } else {
                        Filter::Like(terms)
                    });
                }
            }
            filters.dedup();
            filters
        }
        [] | [_] => vec![contains_filter(trimmed)],
        tokens => {
            let mut terms: Vec<String> = Vec::new();
            for token in tokens {
                if let Filter::Like(found) =
                    contains_filter(inflection_stem(token).unwrap_or(token))
                {
                    for term in found {
                        if !terms.contains(&term) {
                            terms.push(term);
                        }
                    }
                }
            }
            if terms.is_empty() {
                return vec![Filter::Scan(trimmed.to_owned())];
            }
            terms.sort_by_key(|term| std::cmp::Reverse(term.chars().count()));
            vec![Filter::Like(terms)]
        }
    }
}

/// Remove only equivalent work: a longer required substring implies a shorter
/// one in the SAME conjunction. Do not drop a narrower OR alternative merely
/// because it implies a broader one: their newest-3000 cutoffs can differ.
fn query_filters(lowered: &str) -> Vec<Filter> {
    let mut result = Vec::new();
    for filter in candidate_filters(lowered) {
        let filter = match filter {
            Filter::Like(terms) => Filter::Like(
                terms
                    .iter()
                    .enumerate()
                    .filter(|(n, term)| {
                        !terms.iter().enumerate().any(|(other, stronger)| {
                            other != *n
                                && stronger.contains(term.as_str())
                                && (stronger.len() > term.len() || other < *n)
                        })
                    })
                    .map(|(_, term)| term.clone())
                    .collect(),
            ),
            other => other,
        };
        if !result.contains(&filter) {
            result.push(filter);
        }
    }
    result
}

/// The candidate queries and their parameters (the row limit is the last one).
fn candidate_queries(
    v2: bool,
    needle: &str,
    lowered: &str,
    limit: i64,
) -> Vec<(String, Vec<rusqlite::types::Value>)> {
    use rusqlite::types::Value;
    if !v2 {
        return vec![(
            "SELECT d.id, d.root, substr(d.text, 1, 20000), COALESCE(d.created_ms, 0)
             FROM messages_fts JOIN documents d ON d.id = messages_fts.rowid
             WHERE messages_fts MATCH ?1
             ORDER BY messages_fts.rowid DESC
             LIMIT ?2"
                .to_owned(),
            vec![Value::Text(fts_query(needle)), Value::Integer(limit)],
        )];
    }
    query_filters(lowered)
        .into_iter()
        .map(|filter| match filter {
            Filter::Scan(text) => (
                "SELECT d.id, d.root, substr(d.text, 1, 20000), COALESCE(d.created_ms, 0)
                 FROM documents d WHERE instr(lower(d.text), ?1) > 0
                 ORDER BY d.id DESC LIMIT ?2"
                    .to_owned(),
                vec![Value::Text(text), Value::Integer(limit)],
            ),
            Filter::Like(terms) => {
                // LIKE already materializes the external-content text on f.
                // Reuse that cursor rather than decode d.text a second time.
                let conditions: Vec<String> = (1..=terms.len())
                    .map(|n| format!("f.text LIKE ?{n}"))
                    .collect();
                let mut values: Vec<Value> = terms
                    .iter()
                    .map(|term| Value::Text(format!("%{term}%")))
                    .collect();
                values.push(Value::Integer(limit));
                (
                    format!(
                        "SELECT d.id, d.root, substr(f.text, 1, 20000), COALESCE(d.created_ms, 0)
                         FROM messages_fts f JOIN documents d ON d.id = f.rowid
                         WHERE {}
                         ORDER BY f.rowid DESC
                         LIMIT ?{}",
                        conditions.join(" AND "),
                        terms.len() + 1
                    ),
                    values,
                )
            }
        })
        .collect()
}

/// Only our exact default tokenizer/content layout has a proven MATCH
/// superset. Unknown schemas retain the original SQL LIKE query.
fn native_like_schema(db: &Connection) -> rusqlite::Result<bool> {
    let schema: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_master WHERE name='messages_fts'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let normalize = |sql: &str| {
        let mut quoted = false;
        let compact: String = sql
            .chars()
            .filter_map(|c| {
                if c == '\'' {
                    quoted = !quoted;
                }
                if !quoted && c.is_ascii_whitespace() {
                    None
                } else {
                    Some(if quoted { c } else { c.to_ascii_lowercase() })
                }
            })
            .collect();
        compact
            .replacen("createvirtualtableifnotexists", "createvirtualtable", 1)
            .trim_end_matches(';')
            .to_owned()
    };
    Ok(
        schema.is_some_and(|sql| normalize(&sql) == normalize(FTS_TABLE))
            && db.query_row("SELECT 'a' LIKE 'A'", [], |r| r.get::<_, bool>(0))?,
    )
}

struct NativeLikeQuery {
    sql: String,
    values: Vec<rusqlite::types::Value>,
    patterns: Vec<std::ffi::CString>,
}

/// Postings are only a superset. Verify full TEXT before the per-predicate
/// accepted-row cap and global deduplication. Other predicates keep old SQL.
fn native_like_query(
    db: &Connection,
    needle: &str,
    sql: &str,
    values: &[rusqlite::types::Value],
    last_id: Option<i64>,
) -> Option<NativeLikeQuery> {
    if needle.contains('\0') || !sql.contains("FROM messages_fts f") {
        return None;
    }
    // SAFETY: -1 reads this live connection's setting, with no column borrow.
    let max_pattern = unsafe {
        rusqlite::ffi::sqlite3_limit(
            db.handle(),
            rusqlite::ffi::SQLITE_LIMIT_LIKE_PATTERN_LENGTH,
            -1,
        )
    } as usize;
    let mut patterns = Vec::new();
    let mut grams = BTreeSet::new();
    for value in values.iter().take(values.len().checked_sub(1)?) {
        let rusqlite::types::Value::Text(pattern) = value else {
            return None;
        };
        if pattern.len() > max_pattern || pattern.contains('\0') {
            return None;
        }
        let term = pattern.strip_prefix('%')?.strip_suffix('%')?;
        // No byte windows across Unicode or tokenizer punctuation assumptions.
        if term.len() < 3 || !term.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        for gram in term.as_bytes().windows(3) {
            grams.insert(quote_fts(std::str::from_utf8(gram).ok()?));
            // Bound MATCH expression complexity, not recall: larger predicates
            // retain the original SQL query and its complete candidate budget.
            if grams.len() > 64 {
                return None;
            }
        }
        patterns.push(std::ffi::CString::new(pattern.as_bytes()).ok()?);
    }
    if grams.is_empty() {
        return None;
    }
    let mut sql = "SELECT d.id,d.root,d.text,COALESCE(d.created_ms,0)
        FROM messages_fts JOIN documents d ON d.id=messages_fts.rowid
        WHERE messages_fts MATCH ?1 "
        .to_owned();
    let mut values = vec![rusqlite::types::Value::Text(
        grams.into_iter().collect::<Vec<_>>().join(" AND "),
    )];
    if let Some(id) = last_id {
        sql.push_str("AND messages_fts.rowid < ?2 ");
        values.push(id.into());
    }
    sql.push_str("ORDER BY messages_fts.rowid DESC");
    Some(NativeLikeQuery {
        sql,
        values,
        patterns,
    })
}

fn native_like_accept(
    db: &Connection,
    row: &rusqlite::Row<'_>,
    patterns: &[std::ffi::CString],
) -> rusqlite::Result<bool> {
    let value = row.get_ref(2)?;
    let rusqlite::types::ValueRef::Text(bytes) = value else {
        // A TEXT-affinity column can still hold BLOBs. Let SQLite apply its
        // compile-time LIKE/BLOB policy without ever passing a blob to C as a
        // NUL-terminated string. Accepted BLOBs retain the projection type error.
        let value = rusqlite::types::Value::from(value);
        for pattern in patterns {
            let accepted: bool = db.query_row(
                "SELECT COALESCE(?1 LIKE ?2,0)",
                params![value, pattern.to_str().expect("UTF-8 pattern")],
                |r| r.get(0),
            )?;
            if !accepted {
                return Ok(false);
            }
        }
        return Ok(true);
    };
    // SAFETY: rusqlite 0.31 get_ref(TEXT) borrows sqlite3_column_text, whose
    // allocation includes a NUL even for empty TEXT. The slice excludes it.
    // No step/reset or column conversion occurs during these synchronous
    // reads; strlike retains neither pointer. CString owns each pattern's
    // terminator. Escape 0 preserves SQL LIKE's default literal backslash.
    Ok(patterns.iter().all(|pattern| unsafe {
        rusqlite::ffi::sqlite3_strlike(pattern.as_ptr(), bytes.as_ptr().cast(), 0) == 0
    }))
}

/// SQLite substr(TEXT,1,20000): count characters, stop at NUL, and mirror
/// SQLITE_SKIP_UTF8 even for malformed input. Validate only the output prefix.
fn sqlite_prefix(bytes: &[u8]) -> &[u8] {
    if bytes.len() <= 20_000 && std::str::from_utf8(bytes).is_ok() {
        return &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())];
    }
    let first = &bytes[..bytes.len().min(20_000)];
    if first.is_ascii() {
        return &first[..first.iter().position(|&b| b == 0).unwrap_or(first.len())];
    }
    let (mut position, mut count) = (0, 0);
    while position < bytes.len() && bytes[position] != 0 && count < 20_000 {
        let lead = bytes[position];
        position += 1;
        if lead >= 0xc0 {
            while position < bytes.len() && bytes[position] & 0xc0 == 0x80 {
                position += 1;
            }
        }
        count += 1;
    }
    &bytes[..position]
}

fn candidate_text<'a>(row: &'a rusqlite::Row<'_>, native: bool) -> rusqlite::Result<&'a str> {
    if !native {
        return Ok(row.get_ref(2)?.as_str()?);
    }
    let value = row.get_ref(2)?;
    let rusqlite::types::ValueRef::Text(bytes) = value else {
        return Err(rusqlite::Error::InvalidColumnType(
            2,
            "text".into(),
            value.data_type(),
        ));
    };
    std::str::from_utf8(sqlite_prefix(bytes)).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(2, rusqlite::types::Type::Text, Box::new(error))
    })
}

fn inflection_stem(token: &str) -> Option<&str> {
    for suffix in ["tion", "ing", "ion", "es", "ed", "se", "s", "e", "d"] {
        if let Some(stem) = token.strip_suffix(suffix) {
            if stem.len() >= 5 {
                return Some(stem);
            }
        }
    }
    None
}

/// Words in nearly every session: they tell none apart and cost the most to read.
const FILLER_WORDS: [&str; 32] = [
    "about", "all", "and", "any", "are", "but", "can", "did", "does", "for", "from", "has", "have",
    "how", "into", "its", "not", "our", "out", "some", "than", "that", "the", "then", "there",
    "this", "was", "what", "when", "why", "with", "you",
];

/// The distinct words of an ASCII-lowercase needle that can be looked up.
fn session_words_of(lowered: &str) -> Vec<&str> {
    let mut words: Vec<&str> = lowered
        .split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| word.chars().count() >= 3 && !FILLER_WORDS.contains(word))
        .collect();
    words.sort_unstable();
    words.dedup();
    words
}

fn quote_fts(token: &str) -> String {
    format!("\"{}\"", token.replace('"', "\"\""))
}

fn window(text: &str, start: usize, end: usize) -> String {
    let pad = 180;
    let mut from = start.saturating_sub(pad);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (end + pad).min(text.len());
    while to < text.len() && !text.is_char_boundary(to) {
        to += 1;
    }
    text[from..to].to_string()
}

#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MessageExcerpt {
    pub id: String,
    pub role: String,
    pub created_at_ms: Option<u64>,
    pub text: String,
}

#[derive(Clone, Debug, serde::Serialize, PartialEq, Eq)]
pub struct MessageMatch {
    /// May be a subagent; the enclosing search result still restores its root.
    pub source_session_id: String,
    pub before: Vec<MessageExcerpt>,
    pub matched: MessageExcerpt,
    pub after: Vec<MessageExcerpt>,
}

// CROSS JOIN fixes the outer side at the document INTEGER PRIMARY KEY;
// catalog.source is its primary key even on legacy file indices.
const FILE_HIT_METADATA_SQL: &str = "SELECT c.name,c.cwd,c.updated_ms
    FROM documents d CROSS JOIN file_catalog c ON c.source=d.source
    WHERE d.id=?1 AND d.root=?2 AND c.id=?3";

const TABLES: &str = "
    CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL);
    CREATE TABLE IF NOT EXISTS sessions (id TEXT PRIMARY KEY, updated TEXT NOT NULL, root TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS documents (id INTEGER PRIMARY KEY, source TEXT NOT NULL, root TEXT NOT NULL, text TEXT NOT NULL, message_id TEXT, created_ms INTEGER, role TEXT);";

/// Schema version 2: a trigram index without positions or sizes, a third of
/// the size of the old one. Queries use `LIKE`, which the index narrows and
/// the table text verifies; nothing here supports `MATCH` on a phrase or bm25.
const FTS_TABLE: &str = "
    CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(text, content='documents', content_rowid='id', tokenize='trigram', detail='none', columnsize=0);";

const TRIGGERS: &str = "
    CREATE TRIGGER IF NOT EXISTS documents_ai AFTER INSERT ON documents BEGIN
      INSERT INTO messages_fts(rowid, text) VALUES (new.id, new.text);
    END;
    CREATE TRIGGER IF NOT EXISTS documents_ad AFTER DELETE ON documents BEGIN
      INSERT INTO messages_fts(messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
    END;
    CREATE TRIGGER IF NOT EXISTS documents_generation_ai AFTER INSERT ON documents BEGIN
      INSERT INTO meta(key,value) VALUES('content_generation',1)
        ON CONFLICT(key) DO UPDATE SET value=value+1;
    END;
    CREATE TRIGGER IF NOT EXISTS documents_generation_ad AFTER DELETE ON documents BEGIN
      INSERT INTO meta(key,value) VALUES('content_generation',1)
        ON CONFLICT(key) DO UPDATE SET value=value+1;
    END;
    CREATE TRIGGER IF NOT EXISTS documents_generation_au AFTER UPDATE ON documents BEGIN
      INSERT INTO meta(key,value) VALUES('content_generation',1)
        ON CONFLICT(key) DO UPDATE SET value=value+1;
    END;";

const INDEXES: &str = "
    CREATE INDEX IF NOT EXISTS documents_source ON documents(source);
    CREATE INDEX IF NOT EXISTS documents_message ON documents(source,message_id,id);
    CREATE INDEX IF NOT EXISTS documents_root ON documents(root);";

/// Sessions changed in one refresh that count as a large import, after which
/// the index is merged into one segment.
const LARGE_IMPORT_SESSIONS: usize = 300;

/// Dropping the dashboard stops the timer and interrupts an in-flight scan,
/// including early error returns from terminal setup or event handling.
pub struct Worker {
    cancelled: Arc<AtomicBool>,
    stop: std::sync::mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start(
        control: crate::control::ControlHub,
    ) -> (Self, std::sync::mpsc::Receiver<HistoryIndexUpdate>) {
        let (sender, receiver) = std::sync::mpsc::channel();
        let (stop, stopped) = std::sync::mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = cancelled.clone();
        let thread = std::thread::spawn(move || {
            lower_worker_priority();
            let indices = match control.history_search_indices() {
                Ok(indices) if !indices.is_empty() => indices,
                Ok(_) => return,
                Err(error) => {
                    crate::perf!("history-index", "initialization failed: {error:#}");
                    return;
                }
            };
            // What each dashboard was last told. The dashboard rebuilds its
            // picker rows when it hears about an index, so a refresh that
            // changed nothing is not announced.
            let mut announced: Vec<Option<IndexFingerprint>> = Vec::new();
            for index in &indices {
                let fingerprint = index.fingerprint();
                if sender.send(index.update_from(&fingerprint)).is_err() {
                    return;
                }
                announced.push(Some(fingerprint));
            }
            // First paint and startup searches get the disk before a legacy
            // rebuild begins. Direct refresh callers/tests are not delayed.
            if indices
                .iter()
                .any(|index| !index.path.exists() && index.legacy_file().is_some())
                && stopped.recv_timeout(Duration::from_secs(60))
                    != Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            {
                return;
            }
            loop {
                if worker_cancelled.load(Ordering::Relaxed) {
                    break;
                }
                let mut next_refresh = None;
                for (position, index) in indices.iter().enumerate() {
                    if worker_cancelled.load(Ordering::Relaxed) {
                        break;
                    }
                    let refreshed = index.refresh(worker_cancelled.clone());
                    if let Err(error) = &refreshed {
                        crate::perf!("history-index", "refresh failed: {error:#}");
                    } else {
                        let due = Instant::now() + index.next_refresh_in();
                        next_refresh =
                            Some(next_refresh.map_or(due, |known: Instant| known.min(due)));
                    }
                    let now = index.fingerprint();
                    if announced[position].as_ref() != Some(&now) {
                        if sender.send(index.update_from(&now)).is_err() {
                            return;
                        }
                        announced[position] = Some(now);
                    }
                }
                let delay = next_refresh
                    .map(|due| due.saturating_duration_since(Instant::now()))
                    .unwrap_or(REFRESH_INTERVAL)
                    .max(Duration::from_secs(5));
                if stopped.recv_timeout(delay) != Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    break;
                }
            }
        });
        (
            Self {
                cancelled,
                stop,
                thread: Some(thread),
            },
            receiver,
        )
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
        let _ = self.stop.send(());
        // An index rebuild or merge is a single uninterruptible SQLite step.
        // Leave it behind rather than hang the exit; its unfinished file is
        // a `.tmp` that the next start deletes.
        if let Some(thread) = self.thread.take() {
            let deadline = Instant::now() + Duration::from_secs(2);
            while !thread.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HistoryIndex {
    source: PathBuf,
    /// The current (v2) index file. Refreshes only ever write here.
    path: PathBuf,
    /// The previous schema's file, searched until `path` has been built from it.
    legacy: Option<PathBuf>,
    provider: Option<crate::file_history::FileProvider>,
}

impl HistoryIndex {
    /// The file searches read: the v2 index once it exists, until then the
    /// previous schema's file, which keeps answering while v2 is built.
    pub fn path(&self) -> &Path {
        self.resolve_search_file().0
    }

    fn resolve_search_file(&self) -> (&Path, bool) {
        match &self.legacy {
            Some(_) if self.path.exists() => (&self.path, true),
            Some(legacy) if legacy.exists() => (legacy, false),
            Some(_) => (&self.path, false),
            None => (&self.path, true),
        }
    }

    fn update_from(&self, fingerprint: &IndexFingerprint) -> HistoryIndexUpdate {
        HistoryIndexUpdate {
            index: self.clone(),
            state: fingerprint.state.clone(),
        }
    }

    /// Convenience for direct callers without an index worker. Performs I/O.
    pub(crate) fn observe_update(self) -> HistoryIndexUpdate {
        let (path, v2) = self.resolve_search_file();
        let state = HistoryIndexState {
            path: path.to_path_buf(),
            v2,
            ready: read_only(path).ok().is_some_and(|db| index_is_ready(&db)),
        };
        HistoryIndexUpdate { index: self, state }
    }

    /// An index over a v2 file, for benchmarks and tests.
    #[cfg(test)]
    pub(crate) fn for_test_file(path: PathBuf) -> Self {
        Self {
            source: path.clone(),
            path,
            legacy: None,
            provider: None,
        }
    }

    /// Whether searches read the v2 file (as opposed to the old one, while
    /// v2 is being built).
    pub fn is_file_index(&self) -> bool {
        self.provider.is_some()
    }

    /// Cheap summary of what searches would see: the file they read, whether
    /// it is ready, and its newest document and session count. A refresh
    /// that changed nothing leaves it as it was.
    pub fn fingerprint(&self) -> IndexFingerprint {
        let (path, v2) = self.resolve_search_file();
        let (ready, newest_document, sessions, content_generation, catalog_generation) =
            read_only(path)
                .ok()
                .and_then(|db| {
                    let db = db.unchecked_transaction().ok()?;
                    let ready = index_is_ready(&db);
                    let newest: i64 = db
                        .query_row("SELECT COALESCE(max(id),0) FROM documents", [], |r| {
                            r.get(0)
                        })
                        .unwrap_or(0);
                    let sessions: i64 = db
                        .query_row("SELECT count(*) FROM sessions", [], |r| r.get(0))
                        .unwrap_or(0);
                    let generation: i64 = db
                        .query_row(
                            "SELECT value FROM meta WHERE key='content_generation'",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    let catalog_generation = db
                        .query_row(
                            "SELECT value FROM meta WHERE key='catalog_generation'",
                            [],
                            |r| r.get(0),
                        )
                        .unwrap_or(0);
                    Some((ready, newest, sessions, generation, catalog_generation))
                })
                .unwrap_or((false, 0, 0, 0, 0));
        IndexFingerprint {
            state: HistoryIndexState {
                path: path.to_path_buf(),
                ready,
                v2,
            },
            newest_document,
            sessions,
            content_generation,
            catalog_generation,
        }
    }

    pub fn uses_v2(&self) -> bool {
        self.legacy.is_none() || self.path.exists()
    }

    /// Whether the index file left over from the previous schema may be
    /// deleted: v2 exists, so nothing searches it any more.
    pub fn legacy_file(&self) -> Option<&Path> {
        self.legacy.as_deref().filter(|legacy| legacy.exists())
    }

    fn next_refresh_in(&self) -> Duration {
        let last = read_only(self.path()).ok().and_then(|db| {
            db.query_row("SELECT value FROM meta WHERE key='refreshed'", [], |r| {
                r.get::<_, u64>(0)
            })
            .ok()
        });
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        match last {
            Some(last) => REFRESH_INTERVAL
                .saturating_sub(Duration::from_secs(now.saturating_sub(last)))
                .max(Duration::from_secs(5)),
            // Another instance may still be doing the initial build.
            None => Duration::from_secs(30),
        }
    }

    pub fn is_ready(&self) -> bool {
        read_only(self.path())
            .ok()
            .is_some_and(|db| index_is_ready(&db))
    }

    pub fn for_source(source: PathBuf) -> Result<Self> {
        // Stable across processes and Rust versions, unlike DefaultHasher.
        let hash = source
            .to_string_lossy()
            .bytes()
            .fold(0xcbf29ce484222325u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
        let state = crate::adapters::default_opencode_ownership_path()?;
        let path = state.with_file_name(format!("history-search-v2-{hash:016x}.db"));
        let legacy = state.with_file_name(format!("history-search-{hash:016x}.db"));
        Ok(Self {
            source,
            path,
            legacy: Some(legacy),
            provider: None,
        })
    }

    pub fn for_files(provider: crate::file_history::FileProvider, home: PathBuf) -> Result<Self> {
        let mut index = Self::for_source(home)?;
        let prefixed = |path: &Path| -> Result<PathBuf> {
            let name = path
                .file_name()
                .context("index has no file name")?
                .to_string_lossy();
            Ok(path.with_file_name(format!("{}-{name}", provider.key())))
        };
        index.legacy = index.legacy.as_deref().map(prefixed).transpose()?;
        index.path = prefixed(&index.path)?;
        index.provider = Some(provider);
        Ok(index)
    }

    /// Read by the catalog worker, never on the UI thread. Old catalogs have
    /// generation zero until their next source refresh installs the triggers.
    pub fn catalog_generation(&self) -> Result<Option<i64>> {
        if !self.is_file_index() || !self.is_ready() {
            return Ok(None);
        }
        let db = read_only(self.path())?;
        Ok(Some(
            db.query_row(
                "SELECT value FROM meta WHERE key='catalog_generation'",
                [],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0),
        ))
    }

    pub fn file_sessions(&self) -> Result<Vec<crate::control::RestorableSession>> {
        let Some(provider) = self.provider else {
            return Ok(Vec::new());
        };
        if !self.is_ready() {
            return Ok(Vec::new());
        }
        let db = read_only(self.path())?;
        let mut q = db.prepare("SELECT id, name, cwd, max(updated_ms) FROM file_catalog GROUP BY id ORDER BY max(updated_ms) DESC")?;
        let rows = q.query_map([], |r| {
            let id: String = r.get(0)?;
            Ok(crate::control::RestorableSession {
                id: format!("{}:host:{id}", provider.key()),
                provider_session_id: id,
                provider: provider.provider(),
                name: r.get(1)?,
                cwd: PathBuf::from(r.get::<_, String>(2)?),
                updated_at_ms: r.get(3)?,
                transcript: String::new(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Hydrate only matched file roots, using document and catalog primary-key
    /// probes on the retained read-only connection. A document is a locator,
    /// not authority: both its current root and the catalog ID must still match.
    /// In particular, never scan the unindexed file_catalog.id column.
    pub fn file_hit_sessions_on(
        &self,
        searcher: &Searcher,
        hits: &[(&str, i64)],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<crate::control::RestorableSession>>> {
        if cancelled() {
            return Ok(None);
        }
        if self.provider.is_none() || hits.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let snapshot = ReadSnapshot {
            transaction: Some(searcher.db.unchecked_transaction()?),
            searcher,
        };
        self.file_hit_sessions_in(&HitSnapshot(&snapshot), hits, cancelled)
    }

    pub(crate) fn file_hit_sessions_in(
        &self,
        snapshot: &HitSnapshot<'_>,
        hits: &[(&str, i64)],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<Vec<crate::control::RestorableSession>>> {
        if cancelled() {
            return Ok(None);
        }
        let Some(provider) = self.provider else {
            return Ok(Some(Vec::new()));
        };
        let snapshot = snapshot.0;
        let ready: bool = snapshot.query_row(
            "SELECT EXISTS(SELECT 1 FROM meta WHERE key='refreshed') AND EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='file_catalog')",
            [],
            |r| r.get(0),
        )?;
        if !ready {
            return Ok(Some(Vec::new()));
        }
        let prefix = format!("{}:host:", provider.key());
        let mut query = snapshot.prepare_cached(FILE_HIT_METADATA_SQL)?;
        let mut sessions = Vec::with_capacity(hits.len());
        let mut seen = std::collections::HashSet::with_capacity(hits.len());
        for &(root, document) in hits {
            if cancelled() {
                return Ok(None);
            }
            let Some(id) = root.strip_prefix(&prefix) else {
                continue;
            };
            if !seen.insert(root) {
                continue;
            }
            let session = query
                .query_row(params![document, root, id], |r| {
                    Ok(crate::control::RestorableSession {
                        id: root.to_owned(),
                        provider_session_id: id.to_owned(),
                        provider: provider.provider(),
                        name: r.get(0)?,
                        cwd: PathBuf::from(r.get::<_, String>(1)?),
                        updated_at_ms: r.get(2)?,
                        transcript: String::new(),
                    })
                })
                .optional()?;
            sessions.extend(session);
        }
        if cancelled() {
            return Ok(None);
        }
        Ok(Some(sessions))
    }

    /// Case-insensitive text match. One word is a substring, so "lead" still
    /// finds "leads". Several words match when each word, or a close
    /// inflection of it, starts a word in the text, or when they appear
    /// joined ("archive licht" finds "Archivlicht"). The hit is the
    /// tightest cluster, not the exact phrase: "archie response" finds
    /// "Never respond in a thread Archie". Hits carry a rank; the caller
    /// orders them.
    pub fn search(&self, needle: &str) -> Result<BTreeMap<String, SearchHit>> {
        if needle.trim().chars().count() < 3 || !self.path().exists() {
            return Ok(BTreeMap::new());
        }
        let searcher = self.open_searcher(Arc::new(AtomicBool::new(false)))?;
        Ok(self
            .search_on(&searcher, needle, &|| false)?
            .unwrap_or_default())
    }

    /// Open a read-only connection a long-lived searcher can reuse across
    /// queries, so only the first query pays for opening the file and the
    /// page cache stays warm. SQLite polls `interrupted` while it runs and
    /// abandons the query once it is true; that is only a hint, callers
    /// still check their own generation.
    pub fn open_searcher(&self, interrupted: Arc<AtomicBool>) -> Result<Searcher> {
        let db = read_only(self.path())?;
        db.busy_timeout(Duration::from_millis(50))?;
        db.execute_batch("PRAGMA cache_size=-131072; PRAGMA query_only=1;")?;
        let v2 = is_v2_schema(&db);
        if v2 {
            db.pragma_update(None, "mmap_size", READER_MMAP_BYTES)?;
        }
        let progress = interrupted.clone();
        db.progress_handler(500, Some(move || progress.load(Ordering::Relaxed)));
        let interrupt = Arc::new(db.get_interrupt_handle());
        Ok(Searcher {
            db,
            v2,
            interrupt,
            interrupted,
        })
    }

    /// `search` on a connection the caller keeps. `cancelled` is polled
    /// inside SQLite and between rows; `None` means the search was abandoned.
    pub fn search_on(
        &self,
        searcher: &Searcher,
        needle: &str,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Result<Option<BTreeMap<String, SearchHit>>> {
        self.search_progressive(searcher, needle, cancelled, &mut |_| {})
    }

    /// `search_on` that also reports a first answer as soon as the newest
    /// rows have filled the picker (about ten sessions, or a hundred to a
    /// thousand rows, or a few dozen milliseconds), while the rest of the
    /// candidates are still being ranked. The returned map is the final one.
    pub fn search_progressive(
        &self,
        searcher: &Searcher,
        needle: &str,
        cancelled: &(dyn Fn() -> bool + Sync),
        on_partial: &mut dyn FnMut(&BTreeMap<String, SearchHit>),
    ) -> Result<Option<BTreeMap<String, SearchHit>>> {
        if needle.trim().chars().count() < 3 {
            return Ok(Some(BTreeMap::new()));
        }
        let started = Instant::now();
        let lowered = needle.trim().to_ascii_lowercase();
        let mut best: BTreeMap<String, SearchHit> = BTreeMap::new();
        let mut scanned = 0usize;
        let mut partial_sent = false;
        let mut last_partial = (Instant::now(), 0usize);
        let fetched =
            self.fetch_rows(searcher, needle, SEARCH_CANDIDATES, cancelled, &mut |row| {
                scanned += 1;
                self.rank_row(&mut best, row, &lowered);
                let due = if partial_sent {
                    // The complete answer can take a while on a common word:
                    // show what was found since, now and then.
                    best.len() > last_partial.1 && last_partial.0.elapsed() >= PARTIAL_AGAIN
                } else {
                    (scanned >= PARTIAL_MIN_ROWS
                        && (best.len() >= PARTIAL_SESSIONS || scanned >= PARTIAL_MAX_ROWS))
                        || (!best.is_empty() && started.elapsed() >= PARTIAL_AFTER)
                };
                if due {
                    partial_sent = true;
                    last_partial = (Instant::now(), best.len());
                    on_partial(&best);
                }
                false
            })?;
        if fetched.is_none() {
            return Ok(None);
        }
        crate::perf!(
            "history-search",
            "{:?} {:?}: {} candidates, {} sessions{}",
            needle,
            started.elapsed(),
            scanned,
            best.len(),
            if searcher.v2 { "" } else { " (legacy index)" }
        );
        Ok(Some(best))
    }

    /// Read up to `limit` of the newest candidate documents for `needle`
    /// (per candidate query), showing each to `visit` as it arrives; `visit`
    /// returns true to stop reading. `None` means `cancelled` or an interrupt
    /// ended it. The rows come back so a longer needle can be answered from
    /// them without asking SQLite again.
    pub fn fetch_rows(
        &self,
        searcher: &Searcher,
        needle: &str,
        limit: i64,
        cancelled: &(dyn Fn() -> bool + Sync),
        visit: &mut dyn FnMut(&CachedRow) -> bool,
    ) -> Result<Option<Fetched>> {
        self.fetch_rows_resuming(searcher, needle, limit, cancelled, visit, None)
    }

    pub(crate) fn fetch_rows_with_snapshot(
        &self,
        searcher: &Searcher,
        needle: &str,
        limit: i64,
        cancelled: &(dyn Fn() -> bool + Sync),
        visit: &mut dyn FnMut(&CachedRow, &HitSnapshot<'_>) -> bool,
    ) -> Result<Option<Fetched>> {
        self.fetch_rows_mode(
            searcher,
            needle,
            (limit, usize::MAX),
            cancelled,
            visit,
            None,
        )
    }

    /// Continue a fast prefix only if the current read snapshot has the same
    /// committed content generation. Per-predicate counts/cursors preserve
    /// every alternative's original newest-3000 semantics.
    pub fn fetch_rows_resuming(
        &self,
        searcher: &Searcher,
        needle: &str,
        limit: i64,
        cancelled: &(dyn Fn() -> bool + Sync),
        visit: &mut dyn FnMut(&CachedRow) -> bool,
        prefix: Option<(Vec<CachedRow>, Continuation)>,
    ) -> Result<Option<Fetched>> {
        self.fetch_rows_mode(
            searcher,
            needle,
            (limit, usize::MAX),
            cancelled,
            &mut |row, _| visit(row),
            prefix,
        )
    }

    /// Visit the same full candidate depth while retaining only the already
    /// owned fast prefix. Remaining rows reuse scratch buffers rather than
    /// allocating/storing two 20k-character Strings for every deep candidate.
    pub fn scan_rows_resuming(
        &self,
        searcher: &Searcher,
        needle: &str,
        limit: i64,
        cancelled: &(dyn Fn() -> bool + Sync),
        visit: &mut dyn FnMut(&CachedRow) -> bool,
        prefix: Option<(Vec<CachedRow>, Continuation)>,
    ) -> Result<Option<Fetched>> {
        let keep = prefix.as_ref().map_or(0, |(rows, _)| rows.len());
        self.fetch_rows_mode(
            searcher,
            needle,
            (limit, keep),
            cancelled,
            &mut |row, _| visit(row),
            prefix,
        )
    }

    fn fetch_rows_mode(
        &self,
        searcher: &Searcher,
        needle: &str,
        limits: (i64, usize),
        cancelled: &(dyn Fn() -> bool + Sync),
        visit: &mut dyn FnMut(&CachedRow, &HitSnapshot<'_>) -> bool,
        prefix: Option<(Vec<CachedRow>, Continuation)>,
    ) -> Result<Option<Fetched>> {
        let (limit, retained_rows) = limits;
        let lowered = needle.trim().to_ascii_lowercase();
        let queries = candidate_queries(searcher.v2, needle, &lowered, limit);
        // Establish a coherent read snapshot before checking its token. The
        // transaction ends here, never across typing-idle or another request.
        let snapshot = ReadSnapshot {
            transaction: Some(searcher.db.unchecked_transaction()?),
            searcher,
        };
        let generation: Option<i64> = if searcher.v2 {
            snapshot
                .query_row(
                    "SELECT value FROM meta WHERE key='content_generation'",
                    [],
                    |r| r.get(0),
                )
                .optional()?
        } else {
            None
        };
        let mut initial_continuation = None;
        let (mut rows, mut progress) = match prefix {
            Some((rows, continuation))
                if generation == Some(continuation.generation)
                    && continuation.needle == lowered
                    && continuation.queries.len() == queries.len()
                    && continuation.queries.iter().all(|p| p.count <= limit) =>
            {
                initial_continuation = Some(continuation.clone());
                (rows, continuation.queries)
            }
            _ => (Vec::new(), vec![QueryProgress::default(); queries.len()]),
        };
        let hit_snapshot = HitSnapshot(&snapshot);
        let mut seen: std::collections::HashSet<i64> = rows.iter().map(|r| r.id).collect();
        for row in &rows {
            if cancelled() {
                return Ok(None);
            }
            if visit(row, &hit_snapshot) {
                return Ok(Some(Fetched {
                    rows,
                    complete: false,
                    continuation: None,
                }));
            }
        }
        let native_schema = searcher.v2 && native_like_schema(&snapshot)?;
        let mut all_retained = true;
        let mut scratch = CachedRow {
            id: 0,
            root: String::new(),
            text: String::new(),
            lower: String::new(),
            created_ms: 0,
        };
        'queries: for (position, (mut sql, mut values)) in queries.into_iter().enumerate() {
            let cursor = &mut progress[position];
            if cursor.exhausted || cursor.count >= limit {
                continue;
            }
            let remaining = limit - cursor.count;
            *values.last_mut().unwrap() = rusqlite::types::Value::Integer(remaining);
            let native = native_schema
                .then(|| native_like_query(&snapshot, needle, &sql, &values, cursor.last_id))
                .flatten();
            if let Some(plan) = &native {
                sql.clone_from(&plan.sql);
                values.clone_from(&plan.values);
            } else if let Some(last_id) = cursor.last_id {
                let order = sql.find("ORDER BY").expect("candidate row order");
                let column = if sql.contains("FROM messages_fts f") {
                    "f.rowid"
                } else {
                    "d.id"
                };
                sql.insert_str(order, &format!("AND {column} < ?{} ", values.len() + 1));
                values.push(rusqlite::types::Value::Integer(last_id));
            }
            let mut statement = snapshot.prepare_cached(&sql)?;
            let mut found = statement.query(rusqlite::params_from_iter(values))?;
            let mut count = 0i64;
            loop {
                if cancelled() {
                    return Ok(None);
                }
                if count >= remaining {
                    break;
                }
                let row = match found.next() {
                    Err(rusqlite::Error::SqliteFailure(error, _))
                        if error.code == rusqlite::ErrorCode::OperationInterrupted =>
                    {
                        return Ok(None)
                    }
                    row => row?,
                };
                let Some(row) = row else {
                    cursor.exhausted = count < remaining;
                    break;
                };
                let id: i64 = row.get(0)?;
                cursor.last_id = Some(id);
                if let Some(plan) = &native {
                    if !native_like_accept(&snapshot, row, &plan.patterns)? {
                        continue;
                    }
                }
                count += 1;
                cursor.count += 1;
                if !seen.insert(id) {
                    continue;
                }
                let stop = if rows.len() < retained_rows {
                    let text = candidate_text(row, native.is_some())?.to_owned();
                    let cached = CachedRow {
                        id,
                        root: row.get(1)?,
                        lower: text.to_ascii_lowercase(),
                        text,
                        created_ms: row.get(3)?,
                    };
                    let stop = visit(&cached, &hit_snapshot);
                    rows.push(cached);
                    stop
                } else {
                    all_retained = false;
                    scratch.id = id;
                    scratch.created_ms = row.get(3)?;
                    scratch.root.clear();
                    scratch.root.push_str(row.get_ref(1)?.as_str()?);
                    let text = candidate_text(row, native.is_some())?;
                    scratch.text.clear();
                    scratch.text.push_str(text);
                    scratch.lower.clear();
                    scratch.lower.push_str(text);
                    scratch.lower.make_ascii_lowercase();
                    visit(&scratch, &hit_snapshot)
                };
                if stop {
                    break 'queries;
                }
            }
        }
        let complete = all_retained && progress.iter().all(|p| p.exhausted);
        // If the fast stage already entered another alternative, its rows
        // would precede newly read rows of the first alternative. Reordering
        // those ties can change snippets, so restart unless all alternatives
        // were exhausted (a complete set can be replayed without new rows).
        let continuation = generation
            .filter(|_| complete || progress.iter().skip(1).all(|p| p.count == 0))
            .map(|generation| Continuation {
                generation,
                needle: lowered,
                queries: progress,
            });
        let continuation = if all_retained {
            continuation
        } else {
            initial_continuation
        };
        Ok(Some(Fetched {
            rows,
            complete,
            continuation,
        }))
    }

    /// What a typo in `needle` is looked for as, given the sessions `found`
    /// spelled as typed, or none when a typo is not the likelier reason.
    /// Nothing found at all: any of its words may be the typo. Something
    /// found, perhaps the very phrase typed ("arche can now work" written
    /// out in another session): only the phrase with one of its words
    /// misspelled is added to what was found, never changing it, so a phrase
    /// spelled right is not padded with loose matches. Found only by word
    /// start ("recieve the messages"): the phrase with a typo, then words
    /// near each other, are added below it. A word still being typed ("slack thr") has no phrase around it, so
    /// it asks for nothing, however many sessions it matches.
    pub fn typo_lookup(found: &BTreeMap<String, SearchHit>, needle: &str) -> Option<TypoLookup> {
        let lowered = needle.trim().to_ascii_lowercase();
        typo_fts_query(&lowered)?;
        let last = lowered.split_whitespace().last().unwrap_or("");
        let unfinished = !needle.ends_with(char::is_whitespace)
            && found.values().any(|hit| {
                hit.distance <= 60
                    && hit
                        .snippet
                        .to_ascii_lowercase()
                        .split(|c: char| !c.is_alphanumeric())
                        .any(|word| {
                            word.strip_prefix(last)
                                .is_some_and(|suffix| !suffix.is_empty() && !is_inflection(suffix))
                        })
            });
        if found.is_empty() {
            Some(TypoLookup::Anywhere)
        } else if !phrase_typo_possible(&lowered) {
            None
        } else if unfinished {
            if found
                .values()
                .any(|hit| !hit.partial || hit.snippet.to_ascii_lowercase().contains(&lowered))
            {
                Some(TypoLookup::Unfinished)
            } else {
                Some(TypoLookup::UnfinishedNear)
            }
        } else if found
            .values()
            .any(|hit| !hit.partial || hit.snippet.to_ascii_lowercase().contains(&lowered))
        {
            // The words as typed are in a session, whole or as far as the last
            // one was typed ("archie can now wor" in "archie can now work").
            Some(TypoLookup::Phrase)
        } else {
            Some(TypoLookup::Near)
        }
    }

    pub fn needs_typo_rescue(found: &BTreeMap<String, SearchHit>, needle: &str) -> bool {
        Self::typo_lookup(found, needle).is_some()
    }

    /// Add to `best` the sessions whose words are `needle`'s words with a
    /// typo ("arche" for "archie"), keeping a session's better hit. Reads up
    /// to `limit` of the newest candidate documents. `false` means
    /// `cancelled` or an interrupt ended it. It reads far more than an exact
    /// search does, so only the picker's idle stage calls it, never a search
    /// that blocks a key or a caller.
    pub fn typo_rescue(
        &self,
        searcher: &Searcher,
        needle: &str,
        lookup: TypoLookup,
        limit: i64,
        cancelled: &(dyn Fn() -> bool + Sync),
        best: &mut BTreeMap<String, SearchHit>,
    ) -> Result<bool> {
        let lowered = needle.trim().to_ascii_lowercase();
        let Some(query) = typo_fts_query(&lowered) else {
            return Ok(true);
        };
        let ranker = match lookup {
            TypoLookup::Anywhere => PreparedRanker::new(&lowered).with_typos(),
            TypoLookup::Near => PreparedRanker::new(&lowered).with_near_typos(),
            TypoLookup::Phrase => PreparedRanker::new(&lowered).with_phrase_typos(),
            TypoLookup::Unfinished => PreparedRanker::new(&lowered).with_typos(),
            TypoLookup::UnfinishedNear => PreparedRanker::new(&lowered).with_typos(),
        };
        let mut found = BTreeMap::new();
        let mut statement = searcher.db.prepare_cached(
            "SELECT d.id, d.root, substr(d.text, 1, 20000), COALESCE(d.created_ms, 0)
             FROM messages_fts JOIN documents d ON d.id = messages_fts.rowid
             WHERE messages_fts MATCH ?1
             ORDER BY messages_fts.rowid DESC
             LIMIT ?2",
        )?;
        let mut rows = statement.query(params![query, limit])?;
        loop {
            if cancelled() {
                return Ok(false);
            }
            let row = match rows.next() {
                Err(rusqlite::Error::SqliteFailure(error, _))
                    if error.code == rusqlite::ErrorCode::OperationInterrupted =>
                {
                    return Ok(false)
                }
                row => row?,
            };
            let Some(row) = row else { break };
            let text: String = row.get(2)?;
            let cached = CachedRow {
                id: row.get(0)?,
                root: row.get(1)?,
                lower: text.to_ascii_lowercase(),
                text,
                created_ms: row.get(3)?,
            };
            if lookup == TypoLookup::Unfinished {
                if let Some(hit) = typo_phrase_hit_lower_with_last(&cached.lower, &lowered, true) {
                    self.keep_ranked_hit(&mut found, &cached, hit);
                }
            } else if lookup == TypoLookup::UnfinishedNear {
                if let Some(hit) = typo_phrase_hit_lower_with_last(&cached.lower, &lowered, true)
                    .or_else(|| typo_hit_lower_with_last(&cached.lower, &lowered, true))
                {
                    self.keep_ranked_hit(&mut found, &cached, hit);
                }
            } else {
                self.rank_prepared_row(&mut found, &cached, &ranker);
            }
        }
        for (id, hit) in found {
            let better = match lookup {
                TypoLookup::Near
                | TypoLookup::Phrase
                | TypoLookup::Unfinished
                | TypoLookup::UnfinishedNear => !best.contains_key(&id),
                TypoLookup::Anywhere => best
                    .get(&id)
                    .map_or(true, |previous| hit.rank() < previous.rank()),
            };
            if better {
                best.insert(id, hit);
            }
        }
        Ok(true)
    }

    /// Whether `needle` has several words, which one session may hold in
    /// different messages.
    pub fn spans_messages(needle: &str) -> bool {
        session_words_of(&needle.to_ascii_lowercase()).len() >= 2
    }

    /// Add to `best` the sessions that hold every word of `needle` without
    /// any one message holding them all. The user must have typed all but one
    /// of the words, or nearly every long agent session would match. It reads
    /// every row each word matches, so only the picker's idle stage calls it.
    /// `false` means `cancelled` or an interrupt ended it.
    pub fn session_words(
        &self,
        searcher: &Searcher,
        needle: &str,
        cancelled: &(dyn Fn() -> bool + Sync),
        best: &mut BTreeMap<String, SearchHit>,
    ) -> Result<bool> {
        struct Found {
            typed: usize,
            /// The user's messages holding the word they used least.
            said: u32,
            snippet: String,
            created_ms: i64,
        }
        let lowered = needle.trim().to_ascii_lowercase();
        let mut words = session_words_of(&lowered);
        if words.len() < 2 || !searcher.v2 {
            return Ok(true);
        }
        // The longest word is likely the rarest and narrows the others most.
        words.sort_by_key(|word| std::cmp::Reverse(word.len()));
        let mut sessions: Option<BTreeMap<String, Found>> = None;
        let mut statement = searcher.db.prepare_cached(
            "SELECT d.root, d.role = 'user', COALESCE(d.created_ms, 0), substr(f.text, 1, 20000)
             FROM messages_fts f JOIN documents d ON d.id = f.rowid
             WHERE f.text LIKE ?1
             ORDER BY f.rowid DESC",
        )?;
        for (position, word) in words.iter().enumerate() {
            // "categorize" also asks for "categorization".
            let stem = inflection_stem(word).unwrap_or(word);
            let mut matched: BTreeMap<String, (bool, String, i64)> = BTreeMap::new();
            let mut said: BTreeMap<String, u32> = BTreeMap::new();
            let mut rows = statement.query(params![format!("%{stem}%")])?;
            let mut read = 0_usize;
            loop {
                read += 1;
                if read % 256 == 0 && cancelled() {
                    return Ok(false);
                }
                let row = match rows.next() {
                    Err(rusqlite::Error::SqliteFailure(error, _))
                        if error.code == rusqlite::ErrorCode::OperationInterrupted =>
                    {
                        return Ok(false)
                    }
                    row => row?,
                };
                let Some(row) = row else { break };
                let root: String = row.get(0)?;
                if sessions
                    .as_ref()
                    .is_some_and(|sessions| !sessions.contains_key(&root))
                {
                    continue;
                }
                let typed: Option<bool> = row.get(1)?;
                let typed = typed.unwrap_or(false);
                if typed {
                    *said.entry(root.clone()).or_default() += 1;
                }
                if matched.get(&root).is_some_and(|(seen, ..)| *seen || !typed) {
                    continue;
                }
                let text: String = row.get(3)?;
                let lower = text.to_ascii_lowercase();
                let Some(&(start, end, _)) = word_hits_from(
                    &lower,
                    word,
                    lower.match_indices(stem).map(|(at, _)| at),
                    |other| other.starts_with(stem) || word_matches(word, other),
                )
                .first() else {
                    continue;
                };
                matched.insert(root, (typed, window(&text, start, end), row.get(2)?));
            }
            let mut previous = sessions.take().unwrap_or_default();
            sessions = Some(
                matched
                    .into_iter()
                    .filter_map(|(root, (typed, snippet, created_ms))| {
                        let mut found = if position == 0 {
                            Found {
                                typed: 0,
                                said: u32::MAX,
                                snippet,
                                created_ms,
                            }
                        } else {
                            previous.remove(&root)?
                        };
                        found.typed += usize::from(typed);
                        if typed {
                            found.said = found.said.min(said.get(&root).copied().unwrap_or(1));
                        }
                        // Words the user never typed may miss only once.
                        (found.typed + 1 >= position + 1).then_some((root, found))
                    })
                    .collect(),
            );
            if sessions.as_ref().is_some_and(BTreeMap::is_empty) {
                break;
            }
        }
        for (root, found) in sessions.unwrap_or_default() {
            if found.typed == 0 {
                continue;
            }
            let id = if self.provider.is_some() {
                root
            } else {
                format!("opencode:host:{root}")
            };
            let all_typed = found.typed == words.len();
            best.entry(id).or_insert(SearchHit {
                snippet: found.snippet,
                // Words the user typed in separate messages rank like words
                // far apart in one; with one never typed, below all of those.
                distance: if all_typed { 201 } else { 2000 },
                partial: !all_typed,
                created_ms: found.created_ms,
                mentions: found.said,
            });
        }
        Ok(true)
    }

    /// Rank `row` for the ASCII-lowercase `lowered` needle into `best`, which
    /// keeps the best hit per session.
    pub fn rank_row(&self, best: &mut BTreeMap<String, SearchHit>, row: &CachedRow, lowered: &str) {
        let Some(hit) = text_hit_lower(&row.lower, lowered) else {
            return;
        };
        self.keep_ranked_hit(best, row, hit);
    }

    pub(crate) fn rank_prepared_row(
        &self,
        best: &mut BTreeMap<String, SearchHit>,
        row: &CachedRow,
        ranker: &PreparedRanker<'_>,
    ) {
        if let Some(hit) = ranker.hit(&row.lower) {
            self.keep_ranked_hit(best, row, hit);
        }
    }

    fn keep_ranked_hit(
        &self,
        best: &mut BTreeMap<String, SearchHit>,
        row: &CachedRow,
        hit: TextHit,
    ) {
        let rank = hit.rank();
        let id = if self.provider.is_some() {
            row.root.clone()
        } else {
            format!("opencode:host:{}", row.root)
        };
        let mentions = best.get(&id).map_or(0, |previous| previous.mentions) + 1;
        let replace = match best.get(&id) {
            None => true,
            Some(previous) => {
                rank < previous.text_rank()
                    || (rank == previous.text_rank() && row.created_ms > previous.created_ms)
            }
        };
        if replace {
            best.insert(
                id,
                SearchHit {
                    snippet: window(&row.text, hit.start, hit.end),
                    distance: hit.distance,
                    partial: hit.partial,
                    created_ms: row.created_ms,
                    mentions,
                },
            );
        } else if let Some(previous) = best.get_mut(&id) {
            previous.mentions = mentions;
        }
    }

    /// Frequent words of the newest documents, for warming the index with
    /// the searches that are likely to be typed.
    pub fn priming_words(&self, searcher: &Searcher, count: usize) -> Vec<String> {
        let Ok(mut statement) = searcher
            .db
            .prepare("SELECT substr(text, 1, 600) FROM documents ORDER BY id DESC LIMIT 300")
        else {
            return Vec::new();
        };
        let Ok(rows) = statement.query_map([], |row| row.get::<_, String>(0)) else {
            return Vec::new();
        };
        let mut counts: BTreeMap<String, usize> = BTreeMap::new();
        for text in rows.flatten() {
            for word in text
                .split(|c: char| !c.is_alphanumeric())
                .filter(|word| word.chars().count() >= 4 && word.is_ascii())
            {
                *counts.entry(word.to_ascii_lowercase()).or_default() += 1;
            }
        }
        let mut words: Vec<(usize, String)> = counts
            .into_iter()
            .map(|(word, seen)| (seen, word))
            .collect();
        words.sort_by(|left, right| right.cmp(left));
        words
            .into_iter()
            .take(count)
            .map(|(_, word)| word)
            .collect()
    }

    /// One actual matching message and its adjacent messages, from the same
    /// read-only WAL snapshot as the match. No provider history is scanned here.
    pub fn matching_message(
        &self,
        session: &str,
        words: &[String],
    ) -> Result<Option<MessageMatch>> {
        Ok(self
            .matching_messages(session, words, false, 1)?
            .into_iter()
            .next())
    }

    /// Up to `limit` distinct matching messages of one session, each with its
    /// adjacent messages. Best first, or newest first when `recent`. A message
    /// matching more words comes before one matching fewer, even with recent.
    pub fn matching_messages(
        &self,
        session: &str,
        words: &[String],
        recent: bool,
        limit: usize,
    ) -> Result<Vec<MessageMatch>> {
        if self.provider.is_some() || !self.path().exists() || limit == 0 {
            return Ok(Vec::new());
        }
        let kept: Vec<&String> = words
            .iter()
            .filter(|word| word.chars().count() >= 3)
            .collect();
        if kept.is_empty() {
            return Ok(Vec::new());
        }
        let mut db = read_only(self.path())?;
        db.busy_timeout(Duration::from_millis(50))?;
        let v2 = is_v2_schema(&db);
        if !v2 {
            // Legacy FTS folds Unicode, but SQLite lower() only folds ASCII.
            // Rank just the MATCH candidates with the same Rust lowercase
            // semantics as v2, without changing the database or scanning it.
            db.create_scalar_function(
                "history_unicode_lower",
                1,
                rusqlite::functions::FunctionFlags::SQLITE_UTF8
                    | rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
                |context| Ok(context.get::<String>(0)?.to_lowercase()),
            )?;
        }
        let tx = db.transaction()?;
        let root = session.strip_prefix("opencode:host:").unwrap_or(session);
        type Row = MessageLookupRow;
        let rows: Vec<Row> = if v2 {
            unicode_session_messages(
                &tx,
                root,
                &kept,
                &words.join(" ").to_lowercase(),
                recent,
                limit,
            )?
        } else {
            // Keep legacy MATCH/bm25 behavior while a v2 file is building.
            let order = if recent {
                "d.created_ms DESC, d.id DESC"
            } else {
                "CASE WHEN instr(history_unicode_lower(d.text),?3)>0 THEN 0 ELSE 1 END,
                 bm25(messages_fts),d.created_ms DESC,d.id DESC"
            };
            let quoted: Vec<String> = kept.iter().map(|word| quote_fts(word)).collect();
            let coverage = kept
                .iter()
                .enumerate()
                .map(|(i, _)| format!("(instr(history_unicode_lower(d.text),?{})>0)", i + 6))
                .collect::<Vec<_>>()
                .join("+");
            let sql = format!(
                "SELECT d.id,d.source,d.message_id,d.role,d.created_ms,d.text
                FROM messages_fts JOIN documents d ON d.id=messages_fts.rowid
                WHERE messages_fts MATCH ?5 AND d.root=?2 AND d.message_id IS NOT NULL
                ORDER BY ({coverage}) DESC, {order} LIMIT ?4"
            );
            let queries = [quoted.join(" AND "), quoted.join(" OR ")];
            let phrase = words.join(" ").to_lowercase();
            let mut rows: Vec<Row> = Vec::new();
            // Messages with every word first; the looser match only fills the rest.
            for (pass, query) in queries.iter().enumerate() {
                if rows.len() >= limit || (pass == 1 && kept.len() == 1) {
                    break;
                }
                let mut statement = tx.prepare(&sql)?;
                let mut values: Vec<rusqlite::types::Value> = vec![
                    rusqlite::types::Value::Null,
                    root.to_owned().into(),
                    phrase.clone().into(),
                    ((limit * 4 + 8) as i64).into(),
                ];
                values.push(query.clone().into());
                values.extend(
                    kept.iter()
                        .map(|word| rusqlite::types::Value::from(word.to_lowercase())),
                );
                let found = statement.query_map(rusqlite::params_from_iter(values), |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<u64>>(4)?,
                        row.get::<_, String>(5)?,
                    ))
                })?;
                for row in found {
                    let row = row?;
                    if rows.iter().all(|seen| seen.2 != row.2) {
                        rows.push(row);
                    }
                }
            }
            rows.truncate(limit);
            rows
        };
        let around = |source: &str,
                      message: &str,
                      anchor: i64,
                      before: bool|
         -> Result<Vec<MessageExcerpt>> {
            let (operator, order) = if before { ("<", "DESC") } else { (">", "ASC") };
            let sql = format!(
                "SELECT message_id,role,created_ms FROM documents
                WHERE source=?1 AND message_id!=?2 AND id {operator} ?3 AND message_id IS NOT NULL
                GROUP BY message_id ORDER BY min(id) {order} LIMIT 1"
            );
            let neighbor = tx
                .query_row(&sql, params![source, message, anchor], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<u64>>(2)?,
                    ))
                })
                .optional()?;
            let Some((id, role, created_at_ms)) = neighbor else {
                return Ok(Vec::new());
            };
            let mut statement = tx.prepare("SELECT substr(text,1,600) FROM documents WHERE source=?1 AND message_id=?2 ORDER BY id LIMIT 4")?;
            let parts = statement
                .query_map(params![source, id], |row| row.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(vec![MessageExcerpt {
                id,
                role,
                created_at_ms,
                text: parts.join("\n").chars().take(600).collect(),
            }])
        };
        rows.into_iter()
            .map(|(anchor, source, message, role, created_at_ms, text)| {
                Ok(MessageMatch {
                    before: around(&source, &message, anchor, true)?,
                    matched: MessageExcerpt {
                        id: message.clone(),
                        role,
                        created_at_ms,
                        text: match_excerpt(&text, words),
                    },
                    after: around(&source, &message, anchor, false)?,
                    source_session_id: source,
                })
            })
            .collect()
    }

    /// `false` means another instance refreshed recently (or owns the writer).
    /// The timestamp and source-session versions commit with the index, so a
    /// cancelled/interrupted refresh cannot incorrectly mark stale data fresh.
    pub fn refresh(&self, cancelled: Arc<AtomicBool>) -> Result<bool> {
        if cancelled.load(Ordering::Relaxed) {
            return Ok(false);
        }
        std::fs::create_dir_all(self.path.parent().context("history index has no parent")?)?;
        // All providers share this lease. Two dashboards must not start a
        // Claude and a Codex backfill at the same time on the same computer.
        let lease = self.path.with_file_name("history-refresh-lock.db");
        let mut lease_options = std::fs::OpenOptions::new();
        lease_options.create(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            lease_options.mode(0o600);
        }
        lease_options.open(&lease)?;
        let mut coordinator = Connection::open(lease)?;
        coordinator.busy_timeout(Duration::ZERO)?;
        let _writer = match coordinator
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        {
            Ok(tx) => tx,
            Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {
                return Ok(false)
            }
            Err(error) => return Err(error.into()),
        };
        if let Some(legacy) = self.legacy.as_deref().filter(|_| !self.path.exists()) {
            if legacy.exists() {
                // Searches keep using the old file until v2 is complete.
                match self.migrate(legacy, &cancelled) {
                    Ok(finished) => return Ok(finished),
                    Err(error) if cancelled.load(Ordering::Relaxed) => {
                        crate::perf!("history-index", "migration cancelled: {error:#}");
                        return Ok(false);
                    }
                    Err(error) if legacy_is_corrupt(legacy, &error) => crate::perf!(
                        "history-index",
                        "legacy index is corrupt, indexing from scratch: {error:#}"
                    ),
                    Err(error) => {
                        // A failed destination build is not evidence that the
                        // old index is unusable. Creating the final path here
                        // would hide the legacy index even if refresh failed.
                        return Err(error.context(
                            "history index migration failed; keeping the legacy index for retry",
                        ));
                    }
                }
            }
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        options.open(&self.path)?;
        let mut db = Connection::open(&self.path)?;
        db.busy_timeout(Duration::from_millis(50))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA cache_size=-2048;")?;
        let tx = match db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
            Ok(tx) => tx,
            Err(error) if error.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {
                return Ok(false);
            }
            Err(error) => return Err(error.into()),
        };
        tx.execute_batch(TABLES)?;
        tx.execute_batch(FTS_TABLE)?;
        tx.execute_batch(TRIGGERS)?;
        tx.execute_batch("CREATE INDEX IF NOT EXISTS documents_source ON documents(source);")?;
        let columns = tx
            .prepare("PRAGMA table_info(documents)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if !columns.iter().any(|column| column == "message_id") {
            // Upgrade only this derived cache. Provider storage stays read-only.
            // WAL readers retain the old index until the complete rebuild commits.
            tx.execute_batch(
                "ALTER TABLE documents ADD COLUMN message_id TEXT;
                ALTER TABLE documents ADD COLUMN created_ms INTEGER;
                ALTER TABLE documents ADD COLUMN role TEXT;
                DELETE FROM documents; DELETE FROM sessions;
                DELETE FROM meta WHERE key='refreshed';",
            )?;
        }
        tx.execute_batch(
            "CREATE INDEX IF NOT EXISTS documents_message ON documents(source,message_id,id);
            CREATE INDEX IF NOT EXISTS documents_root ON documents(root);",
        )?;
        if self.provider.is_none() {
            let version: Option<i64> = tx
                .query_row(
                    "SELECT value FROM meta WHERE key='tool_text_version'",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if version != Some(TOOL_TEXT_VERSION) {
                // Reindex unchanged sessions too, one at a time, newest first.
                // The old documents keep answering searches until each session
                // is replaced, and every finished session stays committed even
                // if the dashboard exits before the whole pass is done.
                tx.execute_batch(&format!(
                    "UPDATE sessions SET updated='';
                    DELETE FROM meta WHERE key='refreshed';
                    INSERT OR REPLACE INTO meta VALUES ('tool_text_version',{TOOL_TEXT_VERSION});"
                ))?;
            }
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
        let last: i64 = tx
            .query_row("SELECT value FROM meta WHERE key='refreshed'", [], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or(0);
        if now >= last && now - last < REFRESH_INTERVAL.as_secs() as i64 {
            // Persist schema upgrades (including generation triggers) even if
            // another instance refreshed recently. Older writers to this v2
            // file then participate in the same generation protocol.
            tx.commit()?;
            return Ok(false);
        }
        let stop = cancelled.clone();
        tx.progress_handler(1000, Some(move || stop.load(Ordering::Relaxed)));
        if let Some(provider) = self.provider {
            let changed = self.refresh_files(&tx, provider, &cancelled)?;
            let finished = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
            tx.execute(
                "INSERT OR REPLACE INTO meta VALUES ('refreshed', ?1)",
                [finished],
            )?;
            tx.commit()?;
            maintain_fts(&db, changed >= LARGE_IMPORT_SESSIONS);
            return Ok(true);
        }
        // The setup above is committed. From here every session is its own
        // transaction, so a long backfill is never lost to a restart.
        tx.commit()?;
        let source = read_only(&self.source)?;
        source.busy_timeout(Duration::from_millis(100))?;
        let stop = cancelled.clone();
        source.progress_handler(1000, Some(move || stop.load(Ordering::Relaxed)));
        let v2 = crate::adapters::opencode_db::install_compatibility_views(&source)?;
        // Newer OpenCode keeps assistant text and tool calls in session_part.
        // The compatibility view only reads the message's own content array.
        let has_session_part: bool = v2
            && source.query_row(
                "SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type='table' AND name='session_part')",
                [],
                |r| r.get(0),
            )?;
        let versions = {
            let mut q = db.prepare("SELECT id, updated, root FROM sessions")?;
            let rows = q.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
                ))
            })?;
            rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()?
        };
        // Metadata is tiny. Parts use part_session_idx rather than scanning
        // every part in history each time a single session changes.
        let mut sessions = {
            // Session timestamps alone miss streaming edits. Current OpenCode
            // keeps one cheap event-sequence counter per session. Older builds
            // without it can compare part metadata without extracting JSON.
            let has_sequences: bool = source.query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='event_sequence')",
                [],
                |r| r.get(0),
            )?;
            let legacy_query = if has_sequences {
                "SELECT s.id, CAST(s.time_updated AS TEXT)||':'||COALESCE(CAST(e.seq AS TEXT),'0'),
                        COALESCE(s.parent_id,s.id), s.time_updated
                 FROM session s LEFT JOIN event_sequence e ON e.aggregate_id=s.id
                 ORDER BY s.time_updated DESC"
            } else {
                "SELECT s.id, CAST(s.time_updated AS TEXT)||':'||
                        COALESCE((SELECT CAST(max(time_updated) AS TEXT) FROM part WHERE session_id=s.id),'0')||':'||
                        (SELECT count(*) FROM part WHERE session_id=s.id), COALESCE(s.parent_id,s.id),
                        s.time_updated
                 FROM session s ORDER BY s.time_updated DESC"
            };
            let query = if v2 {
                // Streaming mutates an existing message without touching the
                // session timestamp or allocating a new message seq. Read raw
                // message metadata, not the JSON-expanded part view. Include
                // the durable event counter when available, plus a generation
                // tag so migration invalidates an already-indexed V1 session.
                let event_counter = if has_sequences {
                    "COALESCE((SELECT seq FROM event_sequence WHERE aggregate_id=s.id),0)"
                } else {
                    "0"
                };
                let part_version = if has_session_part {
                    "||':'||(SELECT count(*)||'.'||COALESCE(max(time_updated),0) FROM main.session_part WHERE session_id=s.id)"
                } else {
                    ""
                };
                let mut query = format!(
                    "SELECT s.id, 'v2:'||s.time_updated||':'||{event_counter}||':'||
                            COALESCE((SELECT max(time_updated) FROM main.session_message WHERE session_id=s.id),0)||':'||
                            (SELECT count(*) FROM main.session_message WHERE session_id=s.id)||':'||
                            COALESCE((SELECT max(seq) FROM main.session_message WHERE session_id=s.id),0){part_version},
                            COALESCE(s.parent_id,s.id), s.time_updated
                     FROM main.session_v2 s"
                );
                let has_legacy: bool = source.query_row(
                    "SELECT EXISTS(SELECT 1 FROM main.sqlite_master WHERE type='table' AND name='session')",
                    [], |r| r.get(0),
                )?;
                if has_legacy {
                    let legacy_query = legacy_query
                        .trim_end_matches("ORDER BY s.time_updated DESC")
                        .replace("FROM session s", "FROM main.session s");
                    query.push_str(&format!(
                        " UNION ALL SELECT * FROM ({legacy_query}) legacy
                          WHERE NOT EXISTS(SELECT 1 FROM main.session_v2 WHERE id=legacy.id)"
                    ));
                }
                query
            } else {
                legacy_query.to_owned()
            };
            let mut q = source.prepare(&query)?;
            let rows = q.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })?;
            let mut rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            // Newest first, so what Moritz is looking for is searchable early.
            rows.sort_by_key(|row| std::cmp::Reverse(row.3));
            rows
        };
        // A nested subagent must restore the actual top-level conversation,
        // not an intermediate child that has no row in the restore picker.
        let ancestry: BTreeMap<_, _> = sessions
            .iter()
            .map(|(id, _, parent, _)| (id.clone(), parent.clone()))
            .collect();
        for (id, _, root, _) in &mut sessions {
            let mut seen = BTreeSet::new();
            while let Some(parent) = ancestry.get(root) {
                if parent == root {
                    break;
                }
                if !seen.insert(root.clone()) {
                    *root = id.clone();
                    break;
                }
                *root = parent.clone();
            }
        }
        {
            let live: BTreeSet<_> = sessions.iter().map(|s| s.0.as_str()).collect();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            for id in versions.keys().filter(|id| !live.contains(id.as_str())) {
                tx.execute("DELETE FROM documents WHERE source=?1", [id])?;
                tx.execute("DELETE FROM sessions WHERE id=?1", [id])?;
            }
            tx.commit()?;
        }
        let mut changed = 0;
        for (id, updated, root, _) in sessions {
            if cancelled.load(Ordering::Relaxed) {
                bail!("history indexing cancelled");
            }
            if versions.get(&id) == Some(&(updated.clone(), root.clone())) {
                continue;
            }
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let indexed = index_session(&tx, &source, &id, &root, has_session_part, &cancelled);
            match indexed {
                Ok(()) => {
                    tx.execute(
                        "INSERT OR REPLACE INTO sessions VALUES (?1, ?2, ?3)",
                        params![id, updated, root],
                    )?;
                    tx.commit()?;
                }
                Err(error) => {
                    drop(tx);
                    if cancelled.load(Ordering::Relaxed) {
                        return Err(error);
                    }
                    // One unreadable session must not stop every other one
                    // from being searchable. Its earlier documents stay, and
                    // it is tried again when it next changes.
                    crate::perf!("history-index", "skipped session {id}: {error:#}");
                    db.execute(
                        "INSERT OR REPLACE INTO sessions VALUES (?1, ?2, ?3)",
                        params![id, updated, root],
                    )?;
                }
            }
            changed += 1;
            if changed % 25 == 0 {
                maintain_fts(&db, false);
            }
            // Yield between sessions rather than competing continuously with
            // interactive work, especially during the one-time backfill.
            std::thread::sleep(Duration::from_millis(5));
        }
        let finished = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() as i64;
        db.execute(
            "INSERT OR REPLACE INTO meta VALUES ('refreshed', ?1)",
            [finished],
        )?;
        maintain_fts(&db, changed >= LARGE_IMPORT_SESSIONS);
        crate::perf!("history-index", "updated_sessions={changed}");
        Ok(true)
    }

    fn refresh_files(
        &self,
        tx: &rusqlite::Transaction<'_>,
        provider: crate::file_history::FileProvider,
        cancelled: &AtomicBool,
    ) -> Result<usize> {
        let mut changed = 0;
        tx.execute_batch(FILE_CATALOG)?;
        let versions = {
            let mut q = tx.prepare("SELECT id, updated FROM sessions")?;
            let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()?
        };
        let files = provider.files(&self.source)?;
        let live: BTreeSet<_> = files
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        for source in versions.keys().filter(|source| !live.contains(*source)) {
            tx.execute("DELETE FROM documents WHERE source=?1", [source])?;
            tx.execute("DELETE FROM sessions WHERE id=?1", [source])?;
            tx.execute("DELETE FROM file_catalog WHERE source=?1", [source])?;
        }
        for path in files {
            if cancelled.load(Ordering::Relaxed) {
                bail!("history indexing cancelled");
            }
            let metadata = std::fs::metadata(&path)?;
            let modified = metadata.modified()?.duration_since(UNIX_EPOCH)?;
            let version = format!("{}:{}", metadata.len(), modified.as_nanos());
            let source = path.to_string_lossy().into_owned();
            if versions.get(&source) == Some(&version) {
                continue;
            }
            changed += 1;
            tx.execute("DELETE FROM documents WHERE source=?1", [&source])?;
            tx.execute("DELETE FROM file_catalog WHERE source=?1", [&source])?;
            let session = crate::file_history::read_session(
                &path,
                metadata.len(),
                provider,
                cancelled,
                |id, text| {
                    tx.execute(
                        "INSERT INTO documents(source, root, text) VALUES (?1, ?2, ?3)",
                        params![source, id, text],
                    )?;
                    Ok(())
                },
            )?;
            let root = match session {
                Some(session) => {
                    tx.execute(
                        "INSERT INTO file_catalog VALUES (?1,?2,?3,?4,?5)",
                        params![
                            source,
                            session.id,
                            session.name,
                            session.cwd.to_string_lossy(),
                            modified.as_millis() as u64
                        ],
                    )?;
                    format!("{}:host:{}", provider.key(), session.id)
                }
                None => {
                    tx.execute("DELETE FROM documents WHERE source=?1", [&source])?;
                    String::new()
                }
            };
            tx.execute(
                "INSERT OR REPLACE INTO sessions VALUES (?1,?2,?3)",
                params![source, version, root],
            )?;
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(changed)
    }

    /// Build the v2 index next to the old one and move it into place. The old
    /// file is only read, and keeps answering searches until the rename. The
    /// caller holds the cross-instance writer lease, so no other process is
    /// building: a `.tmp` file found here is the leftover of one that died.
    /// `Ok(false)` means cancelled; nothing is left behind.
    fn migrate(&self, legacy: &Path, cancelled: &Arc<AtomicBool>) -> Result<bool> {
        let tmp = sidecar(&self.path, ".tmp");
        remove_database(&tmp);
        let started = Instant::now();
        let built = self.build_from_legacy(legacy, &tmp, cancelled);
        match built {
            Ok(true) => {
                if self.path.exists() {
                    remove_database(&tmp);
                    return Ok(false);
                }
                std::fs::rename(&tmp, &self.path)?;
                let old_bytes: u64 = ["", "-wal", "-shm"]
                    .iter()
                    .filter_map(|suffix| std::fs::metadata(sidecar(legacy, suffix)).ok())
                    .map(|meta| meta.len())
                    .sum();
                let new_bytes = std::fs::metadata(&self.path).map_or(0, |meta| meta.len());
                crate::perf!(
                    "history-index",
                    "migrated to v2 in {:?}: {} MB (the old index {} is {} MB and can be deleted)",
                    started.elapsed(),
                    new_bytes / 1_000_000,
                    legacy.display(),
                    old_bytes / 1_000_000
                );
                Ok(true)
            }
            Ok(false) => {
                remove_database(&tmp);
                Ok(false)
            }
            Err(error) => {
                remove_database(&tmp);
                Err(error)
            }
        }
    }

    fn build_from_legacy(
        &self,
        legacy: &Path,
        tmp: &Path,
        cancelled: &Arc<AtomicBool>,
    ) -> Result<bool> {
        lower_worker_priority();
        #[cfg(target_os = "linux")]
        unsafe {
            libc::setpriority(
                libc::PRIO_PROCESS,
                libc::syscall(libc::SYS_gettid) as u32,
                19,
            );
        }
        if !migration_turn(cancelled) {
            return Ok(false);
        }
        let phase = |name: &str, since: Instant| {
            crate::perf!("history-index", "migration {name}: {:?}", since.elapsed());
        };
        let db = Connection::open_with_flags(
            tmp,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_URI
                | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        // This file is not live until the rename, so a crash only loses it.
        db.execute_batch(
            "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF; PRAGMA cache_size=-65536;",
        )?;
        let stop = cancelled.clone();
        // Also yield inside SQLite VM work such as creating secondary indexes.
        // The picker uses another connection to the old file.
        db.progress_handler(1000, Some(move || !migration_turn(&stop)));
        db.execute_batch(TABLES)?;
        let uri = format!("file:{}?mode=ro", encode_uri_path(legacy));
        db.execute("ATTACH DATABASE ?1 AS old", [uri])?;
        let columns: Vec<String> = db
            .prepare("PRAGMA old.table_info(documents)")?
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<rusqlite::Result<_>>()?;
        let step = Instant::now();
        // A cache from before message ids is rebuilt from scratch anyway.
        if columns.iter().any(|column| column == "message_id") {
            let mut last: Option<i64> = None;
            let mut batch = 64i64;
            loop {
                if !migration_turn(cancelled) {
                    return Ok(false);
                }
                let started = Instant::now();
                let changed = db.execute(
                    "INSERT INTO main.documents(id,source,root,text,message_id,created_ms,role)
                     SELECT id,source,root,text,message_id,created_ms,role FROM old.documents
                     WHERE id>=COALESCE(?1,-9223372036854775808) AND (?1 IS NULL OR id!=?1) ORDER BY id LIMIT ?2",
                    params![last, batch],
                )?;
                if changed == 0 {
                    break;
                }
                last = db.query_row("SELECT max(id) FROM main.documents", [], |row| row.get(0))?;
                batch = migration_batch_size(batch, started.elapsed());
                std::thread::yield_now();
            }
            if !migration_turn(cancelled) {
                return Ok(false);
            }
            db.execute_batch(
                "INSERT INTO main.sessions SELECT id,updated,root FROM old.sessions;
                 INSERT OR REPLACE INTO main.meta SELECT key,value FROM old.meta;",
            )?;
            let catalog: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM old.sqlite_master WHERE type='table' AND name='file_catalog')",
                [],
                |row| row.get(0),
            )?;
            if catalog {
                db.execute_batch(FILE_CATALOG)?;
                db.execute_batch("INSERT INTO main.file_catalog SELECT source,id,name,cwd,updated_ms FROM old.file_catalog;
                    DELETE FROM main.meta WHERE key='catalog_generation';
                    INSERT OR REPLACE INTO main.meta SELECT key,value FROM old.meta WHERE key='catalog_generation';")?;
            }
        }
        phase("copied documents", step);
        db.execute_batch("DETACH DATABASE old;")?;
        if cancelled.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let step = Instant::now();
        db.execute_batch(FTS_TABLE)?;
        db.execute_batch(
            "INSERT INTO messages_fts(messages_fts, rank) VALUES('usermerge', 8);
            INSERT INTO messages_fts(messages_fts, rank) VALUES('automerge', 0);
            INSERT INTO messages_fts(messages_fts, rank) VALUES('crisismerge', 1000000);",
        )?;
        // Avoid a monolithic rebuild: commit ordered id-range inserts, giving
        // searches the disk between each slice. The unpublished .tmp remains
        // disposable on cancellation/crash, as before.
        let mut last: Option<i64> = None;
        let mut batch = 32i64;
        loop {
            if !migration_turn(cancelled) {
                return Ok(false);
            }
            let started = Instant::now();
            let upper: Option<i64> = db.query_row(
                "SELECT max(id) FROM (SELECT id FROM documents WHERE id>=COALESCE(?1,-9223372036854775808) AND (?1 IS NULL OR id!=?1) ORDER BY id LIMIT ?2)",
                params![last, batch], |row| row.get(0),
            )?;
            let Some(upper) = upper else {
                break;
            };
            db.execute(
                "INSERT INTO messages_fts(rowid,text) SELECT id,text FROM documents
                 WHERE id>=COALESCE(?1,-9223372036854775808) AND (?1 IS NULL OR id!=?1) AND id<=?2 ORDER BY id",
                params![last, upper],
            )?;
            // Adapt document count to insertion cost, not to the separate
            // merge/pause cost, which does not shrink with document count.
            batch = migration_batch_size(batch, started.elapsed());
            if !migration_turn(cancelled) {
                return Ok(false);
            }
            db.execute(
                "INSERT INTO messages_fts(messages_fts, rank) VALUES('merge', 64)",
                [],
            )?;
            last = Some(upper);
            std::thread::yield_now();
        }
        phase("built the text index", step);
        if cancelled.load(Ordering::Relaxed) {
            return Ok(false);
        }
        let step = Instant::now();
        for sql in INDEXES.split(';').filter(|sql| !sql.trim().is_empty()) {
            if !migration_turn(cancelled) {
                return Ok(false);
            }
            db.execute_batch(sql)?;
        }
        db.execute_batch(TRIGGERS)?;
        db.execute(
            "INSERT INTO meta(key,value) VALUES('content_generation',1)
            ON CONFLICT(key) DO UPDATE SET value=value+1",
            [],
        )?;
        // Merge in groups while building (not each tiny segment into the
        // entire existing index). Only consolidate the remaining levels now.
        db.execute(
            "INSERT INTO messages_fts(messages_fts, rank) VALUES('usermerge', 2)",
            [],
        )?;
        // A negative first step gathers remaining levels into one incremental
        // optimize operation; subsequent positive steps resume it, not restart it.
        if !migration_turn(cancelled) {
            return Ok(false);
        }
        db.execute(
            "INSERT INTO messages_fts(messages_fts, rank) VALUES('merge', -64)",
            [],
        )?;
        // Incremental merge slices instead of one uninterruptible optimize.
        while migration_segment_count(&db)? > 1 {
            if !migration_turn(cancelled) {
                return Ok(false);
            }
            let before: i64 = db.query_row("SELECT total_changes()", [], |r| r.get(0))?;
            db.execute(
                "INSERT INTO messages_fts(messages_fts, rank) VALUES('merge', 64)",
                [],
            )?;
            let after: i64 = db.query_row("SELECT total_changes()", [], |r| r.get(0))?;
            if after - before < 2 {
                break;
            }
            std::thread::yield_now();
        }
        db.execute_batch("INSERT INTO messages_fts(messages_fts, rank) VALUES('automerge', 4); INSERT INTO messages_fts(messages_fts, rank) VALUES('crisismerge', 16);
            INSERT INTO messages_fts(messages_fts, rank) VALUES('usermerge', 4);")?;
        phase("merged", step);
        db.execute_batch("PRAGMA journal_mode=WAL;")?;
        drop(db);
        Ok(!cancelled.load(Ordering::Relaxed))
    }
}

/// Keep the text index at a few segments: a little merging after each batch of
/// changes, and a full merge once a large import has finished. Segments pile
/// up otherwise (the old index had 25 and was nine times the size of its text).
/// Bounded: this runs on the refresh thread, which holds the write lock.
fn maintain_fts(db: &Connection, optimize: bool) {
    let started = Instant::now();
    let total_changes =
        |db: &Connection| db.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0));
    for _ in 0..4 {
        if started.elapsed() > Duration::from_millis(40) {
            break;
        }
        let Ok(before) = total_changes(db) else {
            return;
        };
        if db
            .execute(
                "INSERT INTO messages_fts(messages_fts, rank) VALUES('merge', 200)",
                [],
            )
            .is_err()
        {
            return;
        }
        if total_changes(db).is_ok_and(|after| after - before < 2) {
            break;
        }
    }
    if optimize {
        let step = Instant::now();
        let _ = db.execute(
            "INSERT INTO messages_fts(messages_fts) VALUES('optimize')",
            [],
        );
        crate::perf!(
            "history-index",
            "optimized the text index in {:?}",
            step.elapsed()
        );
    }
}

const FILE_CATALOG: &str = "CREATE TABLE IF NOT EXISTS file_catalog (source TEXT PRIMARY KEY, id TEXT NOT NULL, name TEXT NOT NULL, cwd TEXT NOT NULL, updated_ms INTEGER NOT NULL);
    CREATE TRIGGER IF NOT EXISTS catalog_ai AFTER INSERT ON file_catalog BEGIN
      INSERT INTO meta(key,value) VALUES('catalog_generation',1) ON CONFLICT(key) DO UPDATE SET value=value+1;
    END;
    CREATE TRIGGER IF NOT EXISTS catalog_ad AFTER DELETE ON file_catalog BEGIN
      INSERT INTO meta(key,value) VALUES('catalog_generation',1) ON CONFLICT(key) DO UPDATE SET value=value+1;
    END;
    CREATE TRIGGER IF NOT EXISTS catalog_au AFTER UPDATE ON file_catalog BEGIN
      INSERT INTO meta(key,value) VALUES('catalog_generation',1) ON CONFLICT(key) DO UPDATE SET value=value+1;
    END;";

/// `path` with `suffix` appended to the file name.
fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn remove_database(path: &Path) {
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let _ = std::fs::remove_file(sidecar(path, suffix));
    }
}

/// Preserve the existing rebuild fallback only when read-only access confirms
/// that the corruption error came from the legacy file, not the destination.
fn legacy_is_corrupt(path: &Path, migration_error: &anyhow::Error) -> bool {
    let is_corruption = |error: &rusqlite::Error| {
        matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
        )
    };
    if !migration_error
        .downcast_ref::<rusqlite::Error>()
        .is_some_and(is_corruption)
    {
        return false;
    }
    let probe = read_only(path).and_then(|db| {
        db.query_row("SELECT count(*) FROM sqlite_master", [], |row| {
            row.get::<_, i64>(0)
        })
        .map_err(Into::into)
    });
    probe
        .err()
        .and_then(|error| error.downcast::<rusqlite::Error>().ok())
        .is_some_and(|error| is_corruption(&error))
}

/// A file path for a `file:` URI.
fn encode_uri_path(path: &Path) -> String {
    let mut out = String::new();
    for byte in path.to_string_lossy().bytes() {
        match byte {
            b'%' | b'?' | b'#' | b' ' | 0x80..=0xFF => out.push_str(&format!("%{byte:02X}")),
            _ => out.push(byte as char),
        }
    }
    out
}

/// Replaces one session's documents. The caller owns the transaction, so a
/// failure or cancellation leaves the session's earlier documents untouched.
fn index_session(
    tx: &rusqlite::Transaction<'_>,
    source: &Connection,
    id: &str,
    root: &str,
    has_session_part: bool,
    cancelled: &AtomicBool,
) -> Result<()> {
    fn copy_parts(
        tx: &rusqlite::Transaction<'_>,
        statement: &mut rusqlite::Statement<'_>,
        id: &str,
        root: &str,
        cancelled: &AtomicBool,
    ) -> Result<()> {
        let mut rows = statement.query([id])?;
        while let Some(row) = rows.next()? {
            if cancelled.load(Ordering::Relaxed) {
                bail!("history indexing cancelled");
            }
            let data: String = row.get(0)?;
            let Ok(part) = serde_json::from_str::<serde_json::Value>(&data) else {
                continue;
            };
            let text = searchable_part_text(&part);
            if text.trim().is_empty() {
                continue;
            }
            let message: Option<String> = row.get(1)?;
            let created: Option<u64> = row.get(2)?;
            let role: String = row.get(3)?;
            tx.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?2,?3,?4,?5,?6)",
                params![id, root, text, message, created, role],
            )?;
        }
        Ok(())
    }
    tx.execute("DELETE FROM documents WHERE source=?1", [id])?;
    // Keep each read snapshot short, so a backfill does not pin the
    // OpenCode WAL for its entire duration. The earlier metadata
    // version is conservative if this session changes during a scan.
    let query = "SELECT p.data,p.message_id,COALESCE(m.time_created,p.time_created),
        COALESCE(json_extract(m.data,'$.role'),'unknown')
        FROM part p LEFT JOIN message m ON m.id=p.message_id
        WHERE p.session_id=?1 AND json_extract(p.data,'$.type') IN ('text','tool')
        AND json_extract(p.data,'$.synthetic') IS NOT 1
        ORDER BY COALESCE(m.time_created,p.time_created),p.message_id,p.id";
    // Older minimal stores may not have message records. Their text is
    // still searchable; mark role unknown rather than inventing metadata.
    let mut q = source.prepare(query).or_else(|_| {
        source.prepare(
            "SELECT data,id,time_created,'unknown' FROM part
         WHERE session_id=?1 AND json_extract(data,'$.type') IN ('text','tool')
         AND json_extract(data,'$.synthetic') IS NOT 1
          ORDER BY time_created,id",
        )
    })?;
    copy_parts(tx, &mut q, id, root, cancelled)?;
    if has_session_part {
        let mut q = source.prepare(
            "SELECT p.data,p.message_id,m.time_created,'assistant'
             FROM main.session_part p JOIN main.session_message m ON m.id=p.message_id
             WHERE p.session_id=?1 AND p.type IN ('text','tool')
             AND COALESCE(json_array_length(m.data,'$.content'),0)=0
             ORDER BY m.time_created,p.message_id,p.ordinal",
        )?;
        copy_parts(tx, &mut q, id, root, cancelled)?;
    }
    Ok(())
}

/// Characters of a tool call's arguments, and of its result, that are indexed.
/// Tool results are most of OpenCode's history (page dumps, file reads). The
/// start of each says what the call was about, at a fraction of the index size.
const TOOL_TEXT_LIMIT: usize = 1500;

fn clip(text: &str, limit: usize) -> String {
    match text.char_indices().nth(limit) {
        Some((end, _)) => text[..end].to_owned(),
        None => text.to_owned(),
    }
}

/// Include the actual tool arguments (including Code Mode source) and textual
/// results, not opaque images, provider metadata, reasoning or injected context.
fn searchable_part_text(part: &serde_json::Value) -> String {
    use serde_json::Value;
    fn input_text(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) => out.push(text.clone()),
            Value::Array(values) => values.iter().for_each(|v| input_text(v, out)),
            Value::Object(values) => {
                for (key, value) in values {
                    out.push(key.clone());
                    input_text(value, out);
                }
            }
            Value::Null => {}
            value => out.push(value.to_string()),
        }
    }
    if part["synthetic"] == true {
        return String::new();
    }
    match part["type"].as_str() {
        Some("text") => part["text"].as_str().unwrap_or_default().to_owned(),
        Some("tool") => {
            let mut texts = Vec::new();
            if let Some(name) = part["tool"].as_str().or_else(|| part["name"].as_str()) {
                texts.push(name.to_owned());
            }
            let state = &part["state"];
            let mut input = Vec::new();
            input_text(&state["input"], &mut input);
            texts.push(clip(&input.join("\n"), TOOL_TEXT_LIMIT));
            // V1 uses output; V2 uses typed content blocks.
            let mut output = Vec::new();
            for field in ["output", "error"] {
                if let Some(text) = state[field].as_str() {
                    output.push(text.to_owned());
                }
            }
            if let Some(content) = state["content"].as_array() {
                for block in content {
                    if block["type"] == "text" {
                        if let Some(text) = block["text"].as_str() {
                            output.push(text.to_owned());
                        }
                    }
                }
            }
            texts.push(clip(&output.join("\n"), TOOL_TEXT_LIMIT));
            texts.join("\n")
        }
        _ => String::new(),
    }
}

type MessageLookupRow = (i64, String, String, String, Option<u64>, String);

/// FTS trigram MATCH folds Unicode; SQLite LIKE folds only ASCII. For v2,
/// scan just this root's indexed documents and Unicode-fold in Rust. The root
/// index bounds the scan to one conversation, and only the best limit distinct
/// messages are retained. Picker ranking deliberately keeps its ASCII semantics.
fn unicode_session_messages(
    db: &Connection,
    root: &str,
    words: &[&String],
    phrase: &str,
    recent: bool,
    limit: usize,
) -> Result<Vec<MessageLookupRow>> {
    let words: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
    let mut statement = db.prepare(
        "SELECT id,source,message_id,role,created_ms,text
        FROM documents INDEXED BY documents_root WHERE root=?1 AND message_id IS NOT NULL",
    )?;
    let mut rows = statement.query([root])?;
    type Rank = (
        std::cmp::Reverse<usize>,
        bool,
        std::cmp::Reverse<u64>,
        std::cmp::Reverse<i64>,
    );
    let mut best: Vec<(Rank, MessageLookupRow)> = Vec::new();
    while let Some(row) = rows.next()? {
        let text: String = row.get(5)?;
        let lower = text.to_lowercase();
        let found = words
            .iter()
            .filter(|word| lower.contains(word.as_str()))
            .count();
        if found == 0 {
            continue;
        }
        let id: i64 = row.get(0)?;
        let created: Option<u64> = row.get(4)?;
        let rank = (
            std::cmp::Reverse(found),
            !recent && !lower.contains(phrase),
            std::cmp::Reverse(created.unwrap_or(0)),
            std::cmp::Reverse(id),
        );
        let message: String = row.get(2)?;
        if let Some(position) = best.iter().position(|(_, old)| old.2 == message) {
            if best[position].0 <= rank {
                continue;
            }
            best.remove(position);
        }
        if best.len() == limit && best.last().is_some_and(|(worst, _)| *worst <= rank) {
            continue;
        }
        best.push((rank, (id, row.get(1)?, message, row.get(3)?, created, text)));
        best.sort_by_key(|(rank, _)| *rank);
        best.truncate(limit);
    }
    Ok(best.into_iter().map(|(_, row)| row).collect())
}

fn match_excerpt(text: &str, words: &[String]) -> String {
    let lower = text.to_lowercase();
    let at = words
        .iter()
        .filter_map(|word| lower.find(&word.to_lowercase()))
        .min()
        .unwrap_or(0);
    let start = lower[..at].chars().count().saturating_sub(250);
    let excerpt: String = text.chars().skip(start).take(1200).collect();
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        excerpt,
        if text.chars().count() > start + 1200 {
            "…"
        } else {
            ""
        }
    )
}

fn index_is_ready(db: &Connection) -> bool {
    db.query_row("SELECT value FROM meta WHERE key='refreshed'", [], |r| {
        r.get::<_, i64>(0)
    })
    .is_ok()
}

fn read_only(path: &Path) -> Result<Connection> {
    Ok(Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?)
}

/// Thread-only scheduling priority; never lowers the dashboard/UI process.
pub fn lower_worker_priority() {
    #[cfg(target_os = "macos")]
    unsafe {
        libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_BACKGROUND, 0);
    }
    #[cfg(target_os = "linux")]
    unsafe {
        libc::setpriority(
            libc::PRIO_PROCESS,
            libc::syscall(libc::SYS_gettid) as u32,
            10,
        );
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn file_fixture(
        provider: crate::file_history::FileProvider,
    ) -> (tempfile::TempDir, HistoryIndex) {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let index = HistoryIndex {
            source: home,
            path: dir.path().join("catalog.db"),
            legacy: None,
            provider: Some(provider),
        };
        (dir, index)
    }

    pub fn fixture() -> (tempfile::TempDir, HistoryIndex) {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.db");
        let db = Connection::open(&source).unwrap();
        db.execute_batch(
            "CREATE TABLE session(id TEXT PRIMARY KEY, parent_id TEXT, time_updated INTEGER);
             CREATE TABLE part(id TEXT PRIMARY KEY, session_id TEXT, time_created INTEGER, data TEXT, time_updated INTEGER DEFAULT 1);
             CREATE TABLE event_sequence(aggregate_id TEXT PRIMARY KEY, seq INTEGER);
             INSERT INTO event_sequence VALUES ('ses_chat', 1), ('child', 1);
             CREATE INDEX part_session_idx ON part(session_id);
             INSERT INTO session VALUES ('ses_chat', NULL, 1), ('child', 'ses_chat', 1);
             INSERT INTO part(id, session_id, time_created, data) VALUES ('p1', 'ses_chat', 1, '{\"type\":\"text\",\"text\":\"retry the flaky Upload test, understand-leads and 100% literal\"}');
             INSERT INTO part(id, session_id, time_created, data) VALUES ('p2', 'ses_chat', 2, '{\"type\":\"tool\",\"text\":\"toolnoise\"}');
             INSERT INTO part(id, session_id, time_created, data) VALUES ('p3', 'ses_chat', 3, '{\"type\":\"text\",\"text\":\"syntheticnoise\",\"synthetic\":true}');
             INSERT INTO part(id, session_id, time_created, data) VALUES ('p4', 'child', 4, '{\"type\":\"text\",\"text\":\"child conversation\"}');",
        ).unwrap();
        let index = HistoryIndex {
            source,
            path: dir.path().join("index.db"),
            legacy: None,
            provider: None,
        };
        (dir, index)
    }

    fn refresh(index: &HistoryIndex) -> bool {
        index.refresh(Arc::new(AtomicBool::new(false))).unwrap()
    }

    fn make_due(index: &HistoryIndex) {
        Connection::open(&index.path)
            .unwrap()
            .execute("UPDATE meta SET value=0 WHERE key='refreshed'", [])
            .unwrap();
    }

    fn v2_fixture(mixed: bool, sequences: bool) -> (tempfile::TempDir, HistoryIndex) {
        let (dir, index) = fixture();
        let db = Connection::open(&index.source).unwrap();
        if mixed {
            // The minimal V1 test schema above omits columns used by discovery.
            db.execute_batch(
                "ALTER TABLE session ADD COLUMN title TEXT;
                ALTER TABLE session ADD COLUMN project_id TEXT;
                ALTER TABLE session ADD COLUMN directory TEXT;
                ALTER TABLE session ADD COLUMN time_created INTEGER;
                ALTER TABLE session ADD COLUMN time_archived INTEGER;
                ALTER TABLE part ADD COLUMN message_id TEXT;",
            )
            .unwrap();
        } else {
            db.execute_batch("DROP TABLE session; DROP TABLE part;")
                .unwrap();
        }
        if !sequences {
            db.execute_batch("DROP TABLE event_sequence;").unwrap();
        }
        db.execute_batch(r#"
            CREATE TABLE session_v2(id TEXT PRIMARY KEY, title TEXT, project_id TEXT,
                directory TEXT, parent_id TEXT, fork_session_id TEXT,
                time_created INTEGER, time_updated INTEGER, time_archived INTEGER);
            CREATE TABLE session_message(id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                seq INTEGER, time_created INTEGER, time_updated INTEGER, data TEXT);
            CREATE UNIQUE INDEX session_message_session_seq_idx ON session_message(session_id, seq);
            INSERT INTO session_v2 VALUES
                ('ses_v2', 'V2 title', 'p', '/work', NULL, NULL, 10, 20, NULL),
                ('child_v2', NULL, 'p', '/work', 'ses_v2', NULL, 11, 20, NULL),
                ('grandchild_v2', NULL, 'p', '/work', 'child_v2', NULL, 12, 20, NULL),
                ('fork_v2', NULL, 'p', '/work', NULL, 'ses_v2', 13, 20, NULL);
            INSERT INTO session_message VALUES
                ('u', 'ses_v2', 'user', 1, 10, 10, '{"text":"V2 lighthouse request: 100% literal"}'),
                ('a', 'ses_v2', 'assistant', 2, 11, 11,
                 '{"content":[{"type":"text","text":"streaming first draft"},{"type":"reasoning","text":"reasoningnoise"},{"type":"tool","name":"read","text":"toolnoise","state":{"status":"completed","content":[{"type":"text","text":"tooloutputnoise"}]}}]}'),
                ('synthetic', 'ses_v2', 'synthetic', 3, 12, 12, '{"text":"syntheticnoise"}'),
                ('system', 'ses_v2', 'system', 4, 13, 13, '{"text":"systemnoise"}'),
                ('compaction', 'ses_v2', 'compaction', 5, 14, 14, '{"summary":"compactionnoise","status":"completed"}'),
                ('nested', 'grandchild_v2', 'user', 1, 12, 12, '{"text":"nested child conversation"}'),
                ('forked', 'fork_v2', 'user', 1, 13, 13, '{"text":"independent fork conversation"}');
        "#).unwrap();
        if sequences {
            db.execute_batch(
                "INSERT INTO event_sequence VALUES ('ses_v2',5),('grandchild_v2',1),('fork_v2',1);",
            )
            .unwrap();
        }
        (dir, index)
    }

    #[test]
    fn tool_calls_find_slack_sends_results_and_nested_subagents() {
        let (_dir, index) = v2_fixture(false, false);
        let source = Connection::open(&index.source).unwrap();
        let data = serde_json::json!({"content":[{
            "type":"tool", "name":"execute", "state":{
                "status":"completed",
                "input":{"code":"return await tools.slack.slack_send_message({message:'settings link: https://github.com/organizations/arcainc/settings/installations\\nArca Archie → Configure → Repository access → add science-website alongside arca → Save. No need to enable all repos.'});"},
                "content":[
                    {"type":"text","text":"https://arca-technologies.slack.com/archives/C123/p1795462567710839"},
                    {"type":"image","data":"imagepayloadnoise"}
                ],
                "metadata":{"internal":"metadatanoise"}
            }
        }]});
        source
            .execute(
                "INSERT INTO session_message VALUES('send','grandchild_v2','assistant',2,30,30,?1)",
                [data.to_string()],
            )
            .unwrap();
        assert!(refresh(&index));
        for query in [
            "Arca Archie",
            "science-website",
            "No need to enable all repos",
            "github.com/organizations/arcainc/settings/installations",
            "slack_send_message",
            "p1795462567710839",
        ] {
            let found = index.search(query).unwrap();
            assert!(found.contains_key("opencode:host:ses_v2"), "{query}");
            assert_eq!(found.len(), 1);
        }
        for query in ["imagepayloadnoise", "metadatanoise"] {
            assert!(index.search(query).unwrap().is_empty(), "{query}");
        }
        let found = index
            .matching_message("opencode:host:ses_v2", &["science-website".into()])
            .unwrap()
            .unwrap();
        assert_eq!(found.source_session_id, "grandchild_v2");
        assert_eq!(found.matched.id, "send");
        assert_eq!(found.matched.role, "assistant");
        assert_eq!(found.matched.created_at_ms, Some(30));
        assert!(found.matched.text.contains("science-website"));

        // A result arriving later must replace the running tool's indexed text.
        source.execute("UPDATE session_message SET data=?1,time_updated=31 WHERE id='send'", [r#"{"content":[{"type":"tool","name":"execute","state":{"status":"error","input":{"code":"revised tool arguments"},"error":"permission denied by workspace"}}]}"#]).unwrap();
        make_due(&index);
        assert!(refresh(&index));
        assert!(index.search("science-website").unwrap().is_empty());
        assert!(index
            .search("permission denied")
            .unwrap()
            .contains_key("opencode:host:ses_v2"));
    }

    #[test]
    fn old_conversation_only_cache_reindexes_unchanged_sessions_immediately() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        let source = Connection::open(&index.source).unwrap();
        source.execute("UPDATE part SET data=?1 WHERE id='p2'", [r#"{"type":"tool","tool":"slack_send_message","state":{"input":{"message":"Arca Archie repository access"},"output":"message sent successfully"}}"#]).unwrap();
        // Model the previous build: same source versions, fresh cache, no tool text.
        Connection::open(&index.path)
            .unwrap()
            .execute("DELETE FROM meta WHERE key='tool_text_version'", [])
            .unwrap();
        assert!(refresh(&index), "upgrade bypasses the freshness throttle");
        for query in [
            "Arca Archie",
            "message sent successfully",
            "slack_send_message",
        ] {
            assert!(
                index
                    .search(query)
                    .unwrap()
                    .contains_key("opencode:host:ses_chat"),
                "{query}"
            );
        }
        assert!(!refresh(&index), "subsequent refreshes remain incremental");
    }

    #[test]
    fn matching_messages_keep_ids_timestamps_and_adjacent_exchanges() {
        let (_dir, index) = v2_fixture(false, false);
        let source = Connection::open(&index.source).unwrap();
        let text = format!(
            "{} Latent working memory is the shared KV cache. {}",
            "intro ".repeat(200),
            "ending ".repeat(400)
        );
        source
            .execute(
                "UPDATE session_message SET data=?1 WHERE id='a'",
                [serde_json::json!({"content":[{"type":"text","text":text}]}).to_string()],
            )
            .unwrap();
        source
            .execute(
                "INSERT INTO session_message VALUES('followup','ses_v2','user',6,30,30,?1)",
                [r#"{"text":"How does it compare with Interlat?"}"#],
            )
            .unwrap();
        source.execute("INSERT INTO session_message VALUES('speed','ses_v2','assistant',7,40,40,?1)", [r#"{"content":[{"type":"text","text":"Grok audio.output.speed accepts 0.7 to 1.5."}]}"#]).unwrap();
        assert!(refresh(&index));
        let found = index
            .matching_message("opencode:host:ses_v2", &["latent working memory".into()])
            .unwrap()
            .unwrap();
        assert_eq!(found.source_session_id, "ses_v2");
        assert_eq!(found.matched.id, "a");
        assert_eq!(found.matched.role, "assistant");
        assert_eq!(found.matched.created_at_ms, Some(11));
        assert!(found
            .matched
            .text
            .contains("Latent working memory is the shared KV cache"));
        assert!(found.matched.text.chars().count() <= 1202);
        assert_eq!(found.before[0].id, "u");
        assert_eq!(found.after[0].id, "followup");
        let speed = index
            .matching_message("opencode:host:ses_v2", &["0.7".into(), "1.5".into()])
            .unwrap()
            .unwrap();
        assert_eq!(speed.matched.id, "speed");
        assert_eq!(speed.matched.created_at_ms, Some(40));
        assert!(speed.matched.text.contains("0.7 to 1.5"));
        assert!(index
            .matching_message("opencode:host:fork_v2", &["latent working memory".into()])
            .unwrap()
            .is_none());
    }

    #[test]
    fn partial_message_matches_rank_by_coverage_before_recency() {
        let (_dir, index) = v2_fixture(false, false);
        let source = Connection::open(&index.source).unwrap();
        for (id, seq, time, text) in [
            (
                "support",
                10,
                50,
                "Google support recommended recreating the user.",
            ),
            ("password", 11, 60, "Google rejected the password."),
            ("retry", 12, 70, "Google retry failed again."),
        ] {
            source
                .execute(
                    "INSERT INTO session_message VALUES(?1,'ses_v2','assistant',?2,?3,?3,?4)",
                    rusqlite::params![
                        id,
                        seq,
                        time,
                        serde_json::json!({"content":[{"type":"text","text":text}]}).to_string()
                    ],
                )
                .unwrap();
        }
        assert!(refresh(&index));
        // No message contains the entire spoken query. Its closest older
        // passage must still beat newer messages sharing only "Google".
        let words = [
            "google".into(),
            "support".into(),
            "recommended".into(),
            "verification".into(),
        ];
        for recent in [false, true] {
            let found = index
                .matching_messages("opencode:host:ses_v2", &words, recent, 1)
                .unwrap();
            assert_eq!(found[0].matched.id, "support");
        }
    }

    #[test]
    fn one_sessions_messages_come_back_newest_first_or_best_first() {
        let (_dir, index) = v2_fixture(false, false);
        let source = Connection::open(&index.source).unwrap();
        for (id, seq, time, role, text) in [
            ("p1", 10, 50, "assistant", "Pricing is flat for now."),
            ("p2", 11, 55, "user", "Show the pricing tiers."),
            ("p3", 12, 60, "assistant", "Pricing again, nothing else."),
            ("p4", 13, 70, "assistant", "Unrelated closing note."),
        ] {
            let data = if role == "user" {
                serde_json::json!({"text": text})
            } else {
                serde_json::json!({"content":[{"type":"text","text":text}]})
            };
            source
                .execute(
                    "INSERT INTO session_message VALUES(?1,'ses_v2',?2,?3,?4,?4,?5)",
                    rusqlite::params![id, role, seq, time, data.to_string()],
                )
                .unwrap();
        }
        assert!(refresh(&index));
        let session = "opencode:host:ses_v2";
        let ids = |found: Vec<MessageMatch>| {
            found
                .into_iter()
                .map(|found| found.matched.id)
                .collect::<Vec<_>>()
        };
        let recent = index
            .matching_messages(session, &["pricing".into()], true, 3)
            .unwrap();
        assert_eq!(ids(recent), ["p3", "p2", "p1"]);
        let limited = index
            .matching_messages(session, &["pricing".into()], true, 1)
            .unwrap();
        assert_eq!(ids(limited), ["p3"]);
        // The message holding both words outranks newer ones holding one.
        let best = index
            .matching_messages(session, &["pricing".into(), "tiers".into()], false, 2)
            .unwrap();
        assert_eq!(best[0].matched.id, "p2");
        assert_eq!(best.len(), 2, "looser matches fill the remaining room");
        let newest_with_both = index
            .matching_messages(session, &["pricing".into(), "tiers".into()], true, 1)
            .unwrap();
        assert_eq!(ids(newest_with_both), ["p2"]);
        assert!(index
            .matching_messages(session, &["pricing".into()], true, 0)
            .unwrap()
            .is_empty());
        assert!(index
            .matching_messages("opencode:host:fork_v2", &["pricing".into()], true, 3)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn words_spread_over_messages_find_the_session_the_user_typed_them_in() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        let db = Connection::open(index.path()).unwrap();
        for (root, role, text) in [
            (
                "typed",
                "user",
                "please categorise: the categorization is lost",
            ),
            ("typed", "user", "it says distracting again"),
            ("half", "user", "fix the categorization"),
            ("half", "assistant", "that page counts as distracting"),
            ("agent", "assistant", "categorization notes"),
            ("agent", "assistant", "distracting notes"),
            ("one", "user", "categorization only"),
        ] {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,?2,'m',1,?3)",
                params![root, text, role],
            )
            .unwrap();
        }
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let mut found = BTreeMap::new();
        assert!(index
            .session_words(&searcher, "categorize distracting", &|| false, &mut found)
            .unwrap());
        assert_eq!(
            found.keys().collect::<Vec<_>>(),
            ["opencode:host:half", "opencode:host:typed"]
        );
        assert!(found["opencode:host:typed"].rank() < found["opencode:host:half"].rank());
    }

    #[test]
    fn search_finds_nearby_word_forms_ahead_of_a_distant_mention() {
        let (_dir, index) = fixture();
        let db = Connection::open(&index.source).unwrap();
        db.execute_batch(
            "INSERT INTO session VALUES ('ses_gate', NULL, 2), ('ses_far', NULL, 3), ('ses_no', NULL, 4);
             INSERT INTO part(id, session_id, time_created, data) VALUES
               ('pg', 'ses_gate', 1, '{\"type\":\"text\",\"text\":\"Never respond in a thread Archie has not joined.\"}'),
               ('pf', 'ses_far', 1, '{\"type\":\"text\",\"text\":\"archie is mentioned up front. filler filler filler filler filler and only later a response header.\"}'),
               ('pn', 'ses_no', 1, '{\"type\":\"text\",\"text\":\"Archie is responsible for the nightly snapshot.\"}');",
        )
        .unwrap();
        assert!(refresh(&index));
        let found = index.search("archie response").unwrap();
        let near = found
            .get("opencode:host:ses_gate")
            .expect("nearby respond/Archie");
        let far = found.get("opencode:host:ses_far").expect("distant mention");
        assert!(
            near.distance < far.distance,
            "near {} far {}",
            near.distance,
            far.distance
        );
        let snippet = near.snippet.to_ascii_lowercase();
        assert!(snippet.contains("respond"), "{snippet}");
        assert!(snippet.contains("archie"), "{snippet}");
        assert!(
            !found.contains_key("opencode:host:ses_no"),
            "responsible is not a form of response"
        );
    }

    #[test]
    fn typo_matching_accepts_one_edit_in_longer_words_and_never_the_first_letter() {
        let token = |word: &str| word.chars().collect::<Vec<char>>();
        assert!(typo_matches(&token("arche"), 1, "archie"));
        assert!(typo_matches(&token("archie"), 1, "arhcie"));
        assert!(typo_matches(&token("archie"), 1, "archies"));
        assert!(typo_matches(&token("kubernetes"), 2, "kubernets"));
        assert!(!typo_matches(&token("arche"), 1, "orchestra"));
        assert!(!typo_matches(&token("archie"), 1, "xrchie"));
        assert!(!typo_matches(&token("slack"), 1, "snooze"));
        assert_eq!(typo_budget("slak"), 0);
        assert_eq!(typo_budget("arche"), 1);
        assert_eq!(typo_budget("kubernetes"), 2);
        assert_eq!(typo_budget("a-b-c-d-e"), 0);
        let hit = typo_hit_lower("archie can now work on both repos", "arche can now work")
            .expect("typo in one word");
        assert_eq!((hit.start, hit.end), (0, 19));
        assert!(hit.partial);
        assert!(typo_hit_lower("archie can now work", "arche can now wrok").is_none());
        assert!(typo_hit_lower("archie can now work", "can now work").is_none());
    }

    #[test]
    fn typo_search_finds_the_session_with_the_intended_word_first() {
        let (_dir, index) = fixture();
        let db = Connection::open(&index.source).unwrap();
        db.execute_batch(
            "INSERT INTO session VALUES ('ses_archie', NULL, 2), ('ses_type', NULL, 3), ('ses_other', NULL, 4);
             INSERT INTO part(id, session_id, time_created, data) VALUES
               ('pa', 'ses_archie', 1, '{\"type\":\"text\",\"text\":\"Archie can now work on both repos in one Slack thread.\"}'),
               ('pt', 'ses_type', 9, '{\"type\":\"text\",\"text\":\"The archetype can fit now; the team will work on it later.\"}'),
               ('po', 'ses_other', 9, '{\"type\":\"text\",\"text\":\"Nothing about it, only a recipe for soup.\"}');",
        )
        .unwrap();
        assert!(refresh(&index));
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let with_typos = |needle: &str| {
            let mut found = index.search(needle).unwrap();
            if let Some(lookup) = HistoryIndex::typo_lookup(&found, needle) {
                assert!(index
                    .typo_rescue(&searcher, needle, lookup, 3000, &|| false, &mut found)
                    .unwrap());
            }
            found
        };
        let found = with_typos("arche can now work");
        let archie = found
            .get("opencode:host:ses_archie")
            .expect("Archie is one letter from arche");
        assert!(archie.snippet.contains("Archie can now work"), "{archie:?}");
        let mut ranked: Vec<_> = found.iter().collect();
        ranked.sort_by_key(|(_, hit)| (hit.rank(), std::cmp::Reverse(hit.created_ms)));
        assert_eq!(ranked[0].0, "opencode:host:ses_archie", "{ranked:?}");
        assert!(!found.contains_key("opencode:host:ses_other"));
        // A phrase spelled right may look for its typos, and finds none: the
        // sessions it found are left as they were.
        let exact = index.search("archie can now work").unwrap();
        assert_eq!(
            HistoryIndex::typo_lookup(&exact, "archie can now work"),
            Some(TypoLookup::Phrase)
        );
        assert_eq!(
            with_typos("archie can now work").keys().collect::<Vec<_>>(),
            vec!["opencode:host:ses_archie"]
        );
        // The exact search alone never reads for typos.
        assert!(!index
            .search("arche can now work")
            .unwrap()
            .contains_key("opencode:host:ses_archie"));
        // One word alone, with the typo in the middle of a long word.
        let single = with_typos("recpie");
        assert!(single.contains_key("opencode:host:ses_other"), "{single:?}");
    }

    #[test]
    fn a_typo_in_a_phrase_needs_the_words_one_after_another() {
        let hit = |text: &str, needle: &str| typo_phrase_hit_lower(text, needle);
        let found = hit("archie can now work on both repos", "arche can now work")
            .expect("the phrase with one word misspelled");
        assert_eq!((found.start, found.end), (0, 19));
        assert!(found.partial);
        // Words of two letters are left out of both sides.
        assert!(hit("an archie can now of work", "arche can now work").is_some());
        assert!(hit("a recipe to receive the message", "recieve the message").is_some());
        // The words only near each other are not the phrase.
        assert!(hit(
            "the archetype can fit now and work waits",
            "arche can now work"
        )
        .is_none());
        assert!(hit("archie can work now", "arche can now work").is_none());
        // Spelled right is the exact search's, not a typo.
        assert!(hit("archie can now work", "archie can now work").is_none());
        // Two words are a word being typed and its neighbour, not a phrase.
        assert!(hit("archie can now work", "arche can").is_none());
        // A typo in the words around it, which cannot be misspelled, is none.
        assert!(hit("archie can now wrok", "arche can now work").is_none());
    }

    #[test]
    fn a_phrase_written_out_in_another_session_still_finds_its_typo() {
        let (_dir, index) = fixture();
        let db = Connection::open(&index.source).unwrap();
        db.execute_batch(
            "INSERT INTO session VALUES ('ses_literal', NULL, 5), ('ses_archie', NULL, 2), ('ses_type', NULL, 3), ('ses_other', NULL, 4), ('ses_loose', NULL, 6);
             INSERT INTO part(id, session_id, time_created, data) VALUES
               ('pl', 'ses_literal', 9, '{\"type\":\"text\",\"text\":\"Type arche can now work to see the new typo search.\"}'),
               ('pa', 'ses_archie', 1, '{\"type\":\"text\",\"text\":\"Archie can now work on both repos in one Slack thread.\"}'),
               ('pt', 'ses_type', 9, '{\"type\":\"text\",\"text\":\"The archetype can fit now; the team will work on it later.\"}'),
               ('po', 'ses_other', 9, '{\"type\":\"text\",\"text\":\"Nothing about it, only a recipe for soup.\"}'),
               ('pq', 'ses_loose', 8, '{\"type\":\"text\",\"text\":\"Archie said we can start it now and then the work goes on without a break.\"}');",
        )
        .unwrap();
        assert!(refresh(&index));
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let needle = "arche can now work";
        let before = index.search(needle).unwrap();
        let literal = before
            .get("opencode:host:ses_literal")
            .expect("the phrase typed is in another session");
        assert!(!literal.partial, "{literal:?}");
        assert!(!before.contains_key("opencode:host:ses_archie"));
        assert_eq!(
            HistoryIndex::typo_lookup(&before, needle),
            Some(TypoLookup::Phrase)
        );
        let mut after = before.clone();
        assert!(index
            .typo_rescue(
                &searcher,
                needle,
                TypoLookup::Phrase,
                3000,
                &|| false,
                &mut after
            )
            .unwrap());
        assert!(after.contains_key("opencode:host:ses_archie"), "{after:?}");
        assert!(!after.contains_key("opencode:host:ses_other"));
        for (id, hit) in &before {
            let kept = &after[id];
            assert_eq!(
                (kept.distance, kept.partial, kept.created_ms, &kept.snippet),
                (hit.distance, hit.partial, hit.created_ms, &hit.snippet),
                "{id} is not touched by the typo lookup"
            );
        }
        let mut ranked: Vec<_> = after.iter().collect();
        ranked.sort_by_key(|(_, hit)| (hit.rank(), std::cmp::Reverse(hit.created_ms)));
        assert_eq!(ranked[0].0, "opencode:host:ses_literal", "{ranked:?}");
        assert_eq!(ranked[1].0, "opencode:host:ses_archie", "{ranked:?}");
        // A session has the words as typed, so words only near each other with
        // the typo are not added: a spelled-right phrase is not padded.
        assert!(!after.contains_key("opencode:host:ses_loose"), "{after:?}");
    }

    #[test]
    fn sessions_found_only_by_word_start_also_get_the_loose_typo_matches_below_the_phrase() {
        let (_dir, index) = fixture();
        let db = Connection::open(&index.source).unwrap();
        db.execute_batch(
            "INSERT INTO session VALUES ('ses_start', NULL, 5), ('ses_adjacent', NULL, 2), ('ses_near', NULL, 3), ('ses_other', NULL, 4);
             INSERT INTO part(id, session_id, time_created, data) VALUES
               ('pa', 'ses_start', 9, '{\"type\":\"text\",\"text\":\"We recieve all the messages as they come.\"}'),
               ('pb', 'ses_adjacent', 1, '{\"type\":\"text\",\"text\":\"Nothing can receive the message before it is sent.\"}'),
               ('pc', 'ses_near', 8, '{\"type\":\"text\",\"text\":\"To receive and read the whole message later, ask.\"}'),
               ('po', 'ses_other', 9, '{\"type\":\"text\",\"text\":\"Nothing about it, only a recipe for soup.\"}');",
        )
        .unwrap();
        assert!(refresh(&index));
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let needle = "recieve the message";
        let before = index.search(needle).unwrap();
        assert!(before.values().all(|hit| hit.partial), "{before:?}");
        assert_eq!(
            HistoryIndex::typo_lookup(&before, needle),
            Some(TypoLookup::Near)
        );
        let mut after = before.clone();
        assert!(index
            .typo_rescue(
                &searcher,
                needle,
                TypoLookup::Near,
                3000,
                &|| false,
                &mut after
            )
            .unwrap());
        let mut ranked: Vec<_> = after.iter().collect();
        ranked.sort_by_key(|(_, hit)| (hit.rank(), std::cmp::Reverse(hit.created_ms)));
        let position = |id: &str| ranked.iter().position(|(found, _)| found.as_str() == id);
        let adjacent = position("opencode:host:ses_adjacent").expect("the phrase with a typo");
        let near = position("opencode:host:ses_near").expect("words near each other, not dropped");
        assert!(adjacent < near, "{ranked:?}");
        assert!(position("opencode:host:ses_other").is_none());
        for (id, hit) in &before {
            assert_eq!(after[id].distance, hit.distance, "{id} is left as it was");
        }
    }

    #[test]
    fn the_typo_lookup_also_serves_the_old_index_until_its_migration_ends() {
        let (dir, mut index) = fixture();
        let legacy = dir.path().join("old.db");
        legacy_file(
            &legacy,
            &[
                ("s_literal", "Type arche can now work to see it", 9),
                ("s_archie", "Archie can now work on both repos", 1),
                ("s_other", "Nothing about it, only a recipe", 4),
            ],
        );
        index.legacy = Some(legacy);
        index.path = dir.path().join("v2.db");
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        assert!(!searcher.is_v2());
        let needle = "arche can now work";
        let mut found = index
            .search_on(&searcher, needle, &|| false)
            .unwrap()
            .unwrap();
        assert!(found.contains_key("opencode:host:s_literal"), "{found:?}");
        let lookup = HistoryIndex::typo_lookup(&found, needle).expect("a phrase to look into");
        assert!(index
            .typo_rescue(&searcher, needle, lookup, 3000, &|| false, &mut found)
            .unwrap());
        assert!(found.contains_key("opencode:host:s_archie"), "{found:?}");
        assert!(!found.contains_key("opencode:host:s_other"));
    }

    #[test]
    fn an_unfinished_last_word_is_literal_but_an_earlier_typo_is_still_eligible() {
        let found = BTreeMap::from([(
            "s".into(),
            SearchHit {
                snippet: "OpenCode AgentView picker".into(),
                distance: 25,
                partial: true,
                created_ms: 0,
                mentions: 1,
            },
        )]);
        assert_eq!(
            HistoryIndex::typo_lookup(&found, "opencode agentview picke"),
            Some(TypoLookup::Unfinished)
        );
        assert!(typo_phrase_hit_lower_with_last(
            "opencode agentview picks",
            "opencode agentview picke",
            true
        )
        .is_none());
        assert!(typo_phrase_hit_lower_with_last(
            "opencode agentview picker",
            "opencdoe agentview picke",
            true
        )
        .is_some());
        assert!(
            typo_phrase_hit_lower_with_last("archie can now work", "arche can now wor", true)
                .is_some()
        );
        let earlier_typo = BTreeMap::from([(
            "s".into(),
            SearchHit {
                snippet: "opencdoe supports agentview and its picker".into(),
                distance: 40,
                partial: true,
                created_ms: 0,
                mentions: 1,
            },
        )]);
        assert_eq!(
            HistoryIndex::typo_lookup(&earlier_typo, "opencdoe agentview picke"),
            Some(TypoLookup::UnfinishedNear)
        );
        assert!(typo_hit_lower_with_last(
            "opencode supports agentview and its picker",
            "opencdoe agentview picke",
            true
        )
        .is_some());
    }

    #[test]
    fn a_word_being_typed_has_no_phrase_to_find_a_typo_in() {
        let hit = |n: u32| SearchHit {
            snippet: String::new(),
            distance: n,
            partial: true,
            created_ms: 0,
            mentions: 1,
        };
        let some: BTreeMap<String, SearchHit> =
            (0..500).map(|n| (format!("s{n}"), hit(n))).collect();
        let none = BTreeMap::new();
        // However many sessions it matches, a prefix of an ordinary query asks
        // for nothing: no cap on the number of sessions is involved.
        for needle in [
            "slack thr",
            "session workt",
            "session worktree",
            "opencode agentview",
            "slack",
        ] {
            assert_eq!(HistoryIndex::typo_lookup(&some, needle), None, "{needle}");
        }
        assert_eq!(
            HistoryIndex::typo_lookup(&some, "opencode agentview sessi"),
            Some(TypoLookup::Near)
        );
        let mut spelled = some.clone();
        spelled.get_mut("s1").unwrap().partial = false;
        assert_eq!(
            HistoryIndex::typo_lookup(&spelled, "opencode agentview sessi"),
            Some(TypoLookup::Phrase)
        );
        // A hit by word start whose text holds the words as typed, the last one
        // still being typed, is the same: the phrase exists, nothing is padded.
        let mut typing = some.clone();
        typing.get_mut("s2").unwrap().snippet =
            "…we opened OpenCode AgentView Sessions in the picker…".into();
        assert_eq!(
            HistoryIndex::typo_lookup(&typing, "opencode agentview sessi"),
            Some(TypoLookup::Unfinished)
        );
        // With nothing found, any word may be the typo, as before.
        assert_eq!(
            HistoryIndex::typo_lookup(&none, "slack thr"),
            Some(TypoLookup::Anywhere)
        );
        assert_eq!(HistoryIndex::typo_lookup(&none, "abc"), None);
    }

    #[test]
    fn a_session_that_keeps_mentioning_the_query_outranks_a_single_newer_mention() {
        let (_dir, index) = fixture();
        let db = Connection::open(&index.source).unwrap();
        let mut sql = String::from(
            "INSERT INTO session VALUES ('ses_many', NULL, 2), ('ses_once', NULL, 3);
             INSERT INTO part(id, session_id, time_created, data) VALUES
               ('po', 'ses_once', 9, '{\"type\":\"text\",\"text\":\"Zebulon asked about the invoice.\"}')",
        );
        for n in 0..5 {
            sql.push_str(&format!(
                ",('pm{n}', 'ses_many', {n}, '{{\"type\":\"text\",\"text\":\"Zebulon wants change {n} on the board.\"}}')"
            ));
        }
        db.execute_batch(&sql).unwrap();
        assert!(refresh(&index));
        let found = index.search("zebulon").unwrap();
        let many = found.get("opencode:host:ses_many").unwrap();
        let once = found.get("opencode:host:ses_once").unwrap();
        assert_eq!((many.mentions, once.mentions), (5, 1));
        assert!(
            many.created_ms < once.created_ms,
            "the single mention is the newer one"
        );
        assert!(many.rank() < once.rank());
        assert!(TextRank::new(0, false).with_mentions(3) < TextRank::new(0, false));
        assert_eq!(
            TextRank::new(0, false).with_mentions(8),
            TextRank::new(0, false).with_mentions(15)
        );
        assert!(TextRank::new(0, true).with_mentions(50) > TextRank::new(0, false));
    }

    #[test]
    fn multi_word_search_matches_word_starts_and_compounds_not_word_insides() {
        let (_dir, index) = fixture();
        let db = Connection::open(&index.source).unwrap();
        db.execute_batch(
            "INSERT INTO session VALUES ('ses_junk', NULL, 9), ('ses_compound', NULL, 2), ('ses_spaced', NULL, 3), ('ses_old', NULL, 1);
             INSERT INTO part(id, session_id, time_created, data) VALUES
               ('pj', 'ses_junk', 1, '{\"type\":\"text\",\"text\":\"Das Archiv Pflichtfeld ist kostenpflichtig und ermöglicht öffentliches Lesen.\"}'),
               ('pc', 'ses_compound', 1, '{\"type\":\"text\",\"text\":\"Plan for Archivlicht, the library digitization project.\"}'),
               ('ps', 'ses_spaced', 1, '{\"type\":\"text\",\"text\":\"The archiv licht project needs a logo.\"}'),
               ('po', 'ses_old', 1, '{\"type\":\"text\",\"text\":\"Das Archiv bei Tageslicht.\"}');",
        )
        .unwrap();
        assert!(refresh(&index));
        let found = index.search("archive licht").unwrap();
        assert!(
            !found.contains_key("opencode:host:ses_junk"),
            "licht inside ermöglicht is not a word start: {found:?}"
        );
        assert!(
            !found.contains_key("opencode:host:ses_old"),
            "licht at the end of Tageslicht is not a word start: {found:?}"
        );
        let compound = found
            .get("opencode:host:ses_compound")
            .expect("Archivlicht is the compound of archive licht");
        assert_eq!(compound.distance, 0);
        assert!(compound.snippet.contains("Archivlicht"));
        assert!(found["opencode:host:ses_spaced"].distance < 20);
        let reverse = index.search("archivlicht").unwrap();
        assert!(reverse.contains_key("opencode:host:ses_compound"));
        assert!(
            reverse.contains_key("opencode:host:ses_spaced"),
            "{reverse:?}"
        );
    }

    #[test]
    fn text_hit_prefers_word_starts_and_reads_compounds_both_ways() {
        assert!(text_hit("ermöglicht das archiv", "archive licht").is_none());
        assert!(text_hit("kostenpflichtig archiv", "archiv licht").is_none());
        let hit = text_hit("see archivlicht now", "archive licht").unwrap();
        assert_eq!(hit.distance, 0);
        assert_eq!(&"see archivlicht now"[hit.start..hit.end], "archivlicht");
        let hit = text_hit("see archiv licht now", "archivlicht").unwrap();
        assert_eq!(hit.distance, 0);
        let hit = text_hit("licht und dann archiv", "archiv licht").unwrap();
        assert!(hit.distance > 0);
        let word = text_hit("two leads here", "lead").unwrap();
        let exact = text_hit("one lead here", "lead").unwrap();
        assert!(word.partial && !exact.partial);
    }

    #[test]
    fn old_text_only_index_is_upgraded_even_when_it_was_just_refreshed() {
        let (_dir, index) = fixture();
        let db = Connection::open(&index.path).unwrap();
        db.execute_batch("CREATE TABLE meta(key TEXT PRIMARY KEY,value INTEGER NOT NULL);
            CREATE TABLE sessions(id TEXT PRIMARY KEY,updated TEXT NOT NULL,root TEXT NOT NULL);
            CREATE TABLE documents(id INTEGER PRIMARY KEY,source TEXT NOT NULL,root TEXT NOT NULL,text TEXT NOT NULL);
            CREATE VIRTUAL TABLE messages_fts USING fts5(text,content='documents',content_rowid='id',tokenize='trigram');").unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        db.execute("INSERT INTO meta VALUES('refreshed',?1)", [now])
            .unwrap();
        drop(db);
        assert!(
            refresh(&index),
            "metadata upgrade must not wait for freshness timeout"
        );
        assert!(index
            .search("Upload")
            .unwrap()
            .contains_key("opencode:host:ses_chat"));
        let found = index
            .matching_message("opencode:host:ses_chat", &["upload".into()])
            .unwrap()
            .unwrap();
        assert_eq!(found.matched.created_at_ms, Some(1));
    }

    #[test]
    fn v2_only_restore_search_indexes_conversation_text_and_nested_children() {
        let (_dir, index) = v2_fixture(false, false);
        assert!(refresh(&index));
        for text in [
            "lighthouse",
            "100%",
            "first draft",
            "nested child conversation",
        ] {
            let found = index.search(text).unwrap();
            assert_eq!(found.len(), 1, "{text}");
            assert!(found.contains_key("opencode:host:ses_v2"), "{text}");
        }
        let found = index.search("independent fork conversation").unwrap();
        assert!(found.contains_key("opencode:host:fork_v2"));
        for text in [
            "toolnoise",
            "reasoningnoise",
            "syntheticnoise",
            "systemnoise",
            "compactionnoise",
        ] {
            assert!(index.search(text).unwrap().is_empty(), "{text}");
        }
        assert!(index
            .search("tooloutputnoise")
            .unwrap()
            .contains_key("opencode:host:ses_v2"));
        let source = Connection::open(&index.source).unwrap();
        let added: i64 = source.query_row("SELECT count(*) FROM sqlite_master WHERE name IN ('documents','messages_fts','meta','sessions','session','part') OR type IN ('trigger','view')", [], |r| r.get(0)).unwrap();
        assert_eq!(added, 0, "compatibility objects must stay connection-local");
    }

    #[test]
    fn mixed_v1_v2_streaming_refresh_is_incremental_even_with_a_static_event_counter() {
        for sequences in [false, true] {
            let (_dir, index) = v2_fixture(true, sequences);
            assert!(refresh(&index));
            assert!(index
                .search("upload")
                .unwrap()
                .contains_key("opencode:host:ses_chat"));
            let source = Connection::open(&index.source).unwrap();
            // Same message ID, seq and session timestamp: streaming only bumps
            // the raw message's update timestamp. Durable seq may stay put.
            source
                .execute(
                    "UPDATE session_message SET data=?1, time_updated=21 WHERE id='a'",
                    [r#"{"content":[{"type":"text","text":"streamed replacement"}]}"#],
                )
                .unwrap();
            // An unchanged session must not have its JSON parsed again.
            source
                .execute(
                    "UPDATE session_message SET data='not json' WHERE id='forked'",
                    [],
                )
                .unwrap();
            make_due(&index);
            assert!(refresh(&index));
            assert!(index.search("first draft").unwrap().is_empty());
            assert!(index
                .search("streamed replacement")
                .unwrap()
                .contains_key("opencode:host:ses_v2"));
            assert!(index
                .search("independent fork")
                .unwrap()
                .contains_key("opencode:host:fork_v2"));
            assert!(index
                .search("upload")
                .unwrap()
                .contains_key("opencode:host:ses_chat"));
            // New messages and reverted/deleted messages also invalidate.
            source.execute_batch("INSERT INTO session_message VALUES ('new','ses_v2','user',6,22,22,'{\"text\":\"appended request\"}');").unwrap();
            make_due(&index);
            assert!(refresh(&index));
            assert_eq!(index.search("appended request").unwrap().len(), 1);
            source
                .execute("DELETE FROM session_message WHERE id='new'", [])
                .unwrap();
            source
                .execute("DELETE FROM session_v2 WHERE id='grandchild_v2'", [])
                .unwrap();
            make_due(&index);
            assert!(refresh(&index));
            assert!(index.search("appended request").unwrap().is_empty());
            assert!(index.search("nested child").unwrap().is_empty());
        }
    }

    #[test]
    fn migrating_an_indexed_v1_id_to_v2_replaces_its_old_documents() {
        let (_dir, index) = v2_fixture(true, true);
        assert!(refresh(&index));
        let source = Connection::open(&index.source).unwrap();
        source.execute_batch("INSERT INTO session_v2 VALUES ('ses_chat','Migrated','p','/work',NULL,NULL,1,1,NULL);
            INSERT INTO session_message VALUES ('migrated','ses_chat','user',1,1,1,'{\"text\":\"migrated replacement\"}');").unwrap();
        make_due(&index);
        assert!(refresh(&index));
        assert!(index.search("upload").unwrap().is_empty());
        assert!(index
            .search("migrated replacement")
            .unwrap()
            .contains_key("opencode:host:ses_chat"));
        // Legacy child history continues to belong to the migrated root.
        assert!(index
            .search("child conversation")
            .unwrap()
            .contains_key("opencode:host:ses_chat"));
    }

    #[test]
    fn indexes_literal_substrings_and_children_but_not_stray_tool_text_or_synthetic_text() {
        let (_dir, index) = fixture();
        assert!(!index.is_ready());
        assert!(refresh(&index));
        for query in [
            "upload",
            "leads",
            "understand-leads",
            "100%",
            "child conversation",
        ] {
            let found = index.search(query).unwrap();
            assert_eq!(found.len(), 1, "query={query}");
            assert!(found.contains_key("opencode:host:ses_chat"));
        }
        for query in ["toolnoise", "syntheticnoise", "ab", "\" OR *"] {
            assert!(index.search(query).unwrap().is_empty(), "query={query}");
        }
        assert!(index.is_ready());
    }

    #[test]
    fn refresh_is_incremental_persistent_and_shared_between_instances() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        let another = index.clone();
        assert!(!refresh(&another));
        let db = Connection::open(&index.source).unwrap();
        db.execute(
            "UPDATE part SET data=?1 WHERE id='p1'",
            [r#"{"type":"text","text":"replacement content"}"#],
        )
        .unwrap();
        db.execute(
            "UPDATE event_sequence SET seq=2 WHERE aggregate_id='ses_chat'",
            [],
        )
        .unwrap();
        assert!(
            !refresh(&another),
            "ten minute interval applies across instances"
        );
        make_due(&index);
        assert!(refresh(&another));
        assert!(index.search("upload").unwrap().is_empty());
        assert_eq!(index.search("replacement").unwrap().len(), 1);
        // If an unchanged session were reparsed, malformed JSON would fail.
        db.execute("UPDATE part SET data='not json' WHERE id='p4'", [])
            .unwrap();
        make_due(&index);
        assert!(refresh(&index));
        assert_eq!(index.search("child conversation").unwrap().len(), 1);
        db.execute("DELETE FROM session WHERE id='child'", [])
            .unwrap();
        make_due(&index);
        assert!(refresh(&index));
        assert!(index.search("child conversation").unwrap().is_empty());
    }

    #[test]
    fn another_writer_does_not_block_search_or_start_duplicate_work() {
        let (_dir, index) = fixture();
        refresh(&index);
        make_due(&index);
        let mut db = Connection::open(&index.path).unwrap();
        let _tx = db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        assert!(!refresh(&index));
        assert_eq!(index.search("upload").unwrap().len(), 1);
    }

    #[test]
    fn provider_backfills_share_one_cross_instance_writer_lease() {
        let (_dir, index) = fixture();
        refresh(&index);
        make_due(&index);
        let mut lease =
            Connection::open(index.path.with_file_name("history-refresh-lock.db")).unwrap();
        let _writer = lease
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let other = HistoryIndex {
            source: index.source.clone(),
            path: index.path.with_file_name("claude-index.db"),
            legacy: None,
            provider: Some(crate::file_history::FileProvider::Claude),
        };
        assert!(!refresh(&index));
        assert!(!refresh(&other));
        assert!(
            !other.path.exists(),
            "another provider must not start a parallel backfill"
        );
        assert_eq!(index.search("upload").unwrap().len(), 1);
    }

    #[test]
    fn older_opencode_without_event_sequences_tracks_part_edits() {
        let (_dir, index) = fixture();
        let source = Connection::open(&index.source).unwrap();
        source.execute("DROP TABLE event_sequence", []).unwrap();
        refresh(&index);
        source
            .execute(
                "UPDATE part SET data=?1, time_updated=2 WHERE id='p1'",
                [r#"{"type":"text","text":"streamed replacement"}"#],
            )
            .unwrap();
        make_due(&index);
        refresh(&index);
        assert!(index.search("upload").unwrap().is_empty());
        assert_eq!(index.search("streamed replacement").unwrap().len(), 1);
    }

    #[test]
    fn cancellation_preserves_the_previous_index() {
        let (_dir, index) = fixture();
        refresh(&index);
        make_due(&index);
        assert!(!index.refresh(Arc::new(AtomicBool::new(true))).unwrap());
        assert_eq!(index.search("upload").unwrap().len(), 1);
    }

    #[test]
    fn a_broken_session_is_skipped_and_never_modifies_the_source_schema() {
        let (_dir, index) = fixture();
        refresh(&index);
        make_due(&index);
        let source = Connection::open(&index.source).unwrap();
        source
            .execute("UPDATE part SET data='broken json' WHERE id='p1'", [])
            .unwrap();
        source
            .execute("UPDATE session SET time_updated=2 WHERE id='ses_chat'", [])
            .unwrap();
        source
            .execute("UPDATE session SET time_updated=3 WHERE id='child'", [])
            .unwrap();
        source
            .execute(
                "UPDATE part SET data='{\"type\":\"text\",\"text\":\"child changed afterwards\"}' WHERE id='p4'",
                [],
            )
            .unwrap();
        assert!(index.refresh(Arc::new(AtomicBool::new(false))).unwrap());
        assert_eq!(index.search("upload").unwrap().len(), 1);
        assert!(index
            .search("child changed afterwards")
            .unwrap()
            .contains_key("opencode:host:ses_chat"));
        let schema_count: i64 = source.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name IN ('documents','messages_fts','meta','sessions') OR type='trigger'",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(schema_count, 0);
    }

    #[test]
    fn opencode_part_table_text_and_tool_calls_are_searchable() {
        let (_dir, index) = v2_fixture(false, false);
        let source = Connection::open(&index.source).unwrap();
        source
            .execute_batch(
                r#"CREATE TABLE session_part(message_id TEXT, session_id TEXT, ordinal INTEGER,
                    type TEXT, call_id TEXT, time_created INTEGER, time_updated INTEGER, data TEXT);
                CREATE INDEX session_part_session_message_idx ON session_part(session_id, message_id, ordinal);
                INSERT INTO session_message VALUES
                    ('split', 'ses_v2', 'assistant', 8, 50, 50, '{"content":[]}');
                INSERT INTO session_part VALUES
                    ('split','ses_v2',0,'reasoning',NULL,50,50,'{"type":"reasoning","text":"reasoningsplitnoise"}'),
                    ('split','ses_v2',1,'text',NULL,50,50,'{"type":"text","text":"David proposes a seventy thirty commission split"}'),
                    ('split','ses_v2',2,'tool',NULL,50,50,'{"type":"tool","name":"execute","state":{"status":"completed","input":{"code":"Vorschlag fuer die Testphase"},"content":[{"type":"text","text":"sent to the friend"}]}}');"#,
            )
            .unwrap();
        assert!(refresh(&index));
        for query in [
            "commission split",
            "Vorschlag fuer die Testphase",
            "sent to the friend",
        ] {
            assert!(
                index
                    .search(query)
                    .unwrap()
                    .contains_key("opencode:host:ses_v2"),
                "{query}"
            );
        }
        assert!(index.search("reasoningsplitnoise").unwrap().is_empty());
        // New parts arriving later are noticed even though no message changed.
        source
            .execute(
                "INSERT INTO session_part VALUES('split','ses_v2',3,'text',NULL,60,60,'{\"type\":\"text\",\"text\":\"a late streamed paragraph\"}')",
                [],
            )
            .unwrap();
        make_due(&index);
        assert!(refresh(&index));
        assert!(index
            .search("late streamed paragraph")
            .unwrap()
            .contains_key("opencode:host:ses_v2"));
    }

    pub(crate) fn file_hit_fixture() -> (tempfile::TempDir, HistoryIndex) {
        let (dir, mut index) = fixture();
        refresh(&index);
        index.provider = Some(crate::file_history::FileProvider::Codex);
        let db = Connection::open(index.path()).unwrap();
        db.execute_batch(FILE_CATALOG).unwrap();
        for (document, source, id, name) in [
            (9101, "/aliases/one ' ü.jsonl", "ü:one", "First ü title"),
            (9102, "/aliases/two.jsonl", "two", "Second title"),
            (9103, "/aliases/other.jsonl", "ü:one", "Another alias"),
        ] {
            db.execute(
                "INSERT INTO file_catalog VALUES(?1,?2,?3,?4,?5)",
                params![source, id, name, "/work/空 白", document],
            )
            .unwrap();
            db.execute(
                "INSERT INTO documents(id,source,root,text) VALUES(?1,?2,?3,'hydration beacon')",
                params![document, source, format!("codex:host:{id}")],
            )
            .unwrap();
        }
        (dir, index)
    }

    #[test]
    fn file_hit_metadata_uses_only_primary_key_probes_and_validates_alias_roots() {
        let (_dir, index) = file_hit_fixture();
        let reader = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let rows = index
            .file_hit_sessions_on(
                &reader,
                &[
                    ("codex:host:ü:one", 9101),
                    ("codex:host:ü:one", 9103),
                    ("codex:host:two", 9102),
                    ("codex:host:wrong", 9102),
                    ("claude:host:two", 9102),
                    ("codex:host:missing", 99999),
                ],
                &|| false,
            )
            .unwrap()
            .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "First ü title");
        assert_eq!(rows[0].id, "codex:host:ü:one");
        assert_eq!(rows[0].provider_session_id, "ü:one");
        assert_eq!(rows[0].cwd, PathBuf::from("/work/空 白"));
        let mut plan = reader
            .db
            .prepare(&format!("EXPLAIN QUERY PLAN {FILE_HIT_METADATA_SQL}"))
            .unwrap();
        let details: Vec<String> = plan
            .query_map(params![9101, "codex:host:ü:one", "ü:one"], |r| r.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            details
                .iter()
                .any(|s| s.contains("SEARCH d USING INTEGER PRIMARY KEY")),
            "{details:?}"
        );
        assert!(
            details
                .iter()
                .any(|s| s.contains("SEARCH c USING INDEX sqlite_autoindex_file_catalog")),
            "{details:?}"
        );
        assert!(!details.iter().any(|s| s.contains("SCAN")), "{details:?}");
        assert!(reader.is_usable());
        assert!(
            reader.db.execute("DELETE FROM file_catalog", []).is_err(),
            "lookup reader must remain read-only"
        );
        Connection::open(index.path())
            .unwrap()
            .execute(
                "UPDATE file_catalog SET id='different-root' WHERE source=?1",
                ["/aliases/one ' ü.jsonl"],
            )
            .unwrap();
        assert!(
            index
                .file_hit_sessions_on(&reader, &[("codex:host:ü:one", 9101)], &|| false)
                .unwrap()
                .unwrap()
                .is_empty(),
            "document locator must not authorize a catalog row whose root changed"
        );
    }

    #[test]
    fn file_hit_metadata_snapshot_cancellation_and_unready_fallback_preserve_reader() {
        use std::sync::atomic::AtomicUsize;
        let (_dir, index) = file_hit_fixture();
        let reader = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let hits = [("codex:host:ü:one", 9101), ("codex:host:two", 9102)];
        let calls = AtomicUsize::new(0);
        let rows = index
            .file_hit_sessions_on(&reader, &hits, &|| {
                if calls.fetch_add(1, Ordering::SeqCst) == 2 {
                    Connection::open(index.path())
                        .unwrap()
                        .execute(
                            "UPDATE file_catalog SET name='New title' WHERE id='two'",
                            [],
                        )
                        .unwrap();
                }
                false
            })
            .unwrap()
            .unwrap();
        assert_eq!(
            rows[1].name, "Second title",
            "one coherent metadata snapshot"
        );
        assert_eq!(
            index
                .file_hit_sessions_on(&reader, &hits, &|| false)
                .unwrap()
                .unwrap()[1]
                .name,
            "New title"
        );
        let calls = AtomicUsize::new(0);
        assert!(index
            .file_hit_sessions_on(&reader, &hits, &|| calls.fetch_add(1, Ordering::SeqCst)
                >= 2)
            .unwrap()
            .is_none());
        assert!(reader.is_usable());
        assert_eq!(
            index
                .file_hit_sessions_on(&reader, &hits, &|| false)
                .unwrap()
                .unwrap()
                .len(),
            2
        );
        let calls = AtomicUsize::new(0);
        assert!(index
            .file_hit_sessions_on(&reader, &hits, &|| {
                if calls.fetch_add(1, Ordering::SeqCst) == 1 {
                    reader.test_interrupt_every_operation();
                }
                false
            })
            .is_err());
        assert!(
            reader.is_usable(),
            "interrupted metadata snapshot must roll back"
        );
        assert_eq!(
            index
                .file_hit_sessions_on(&reader, &hits, &|| false)
                .unwrap()
                .unwrap()
                .len(),
            2
        );
        let db = Connection::open(index.path()).unwrap();
        db.execute("DELETE FROM meta WHERE key='refreshed'", [])
            .unwrap();
        assert!(index
            .file_hit_sessions_on(&reader, &hits, &|| false)
            .unwrap()
            .unwrap()
            .is_empty());
        db.execute("INSERT INTO meta VALUES('refreshed',1)", [])
            .unwrap();
        db.execute_batch("DROP TABLE file_catalog").unwrap();
        assert!(index
            .file_hit_sessions_on(&reader, &hits, &|| false)
            .unwrap()
            .unwrap()
            .is_empty());
        assert!(reader.is_usable());
        let mut native = index.clone();
        native.provider = None;
        assert!(native
            .file_hit_sessions_on(&reader, &hits, &|| false)
            .unwrap()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn file_history_index_updates_appends_rewrites_deletes_and_resume_metadata() {
        use crate::file_history::FileProvider;
        use std::io::Write;
        for provider in [FileProvider::Claude, FileProvider::Codex] {
            let dir = tempfile::tempdir().unwrap();
            let home = dir.path().join("provider");
            let file = home.join(if provider == FileProvider::Claude {
                "projects/project/session-a.jsonl"
            } else {
                "sessions/2026/10/15/rollout-a.jsonl"
            });
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            let initial = if provider == FileProvider::Claude {
                "{\"type\":\"user\",\"cwd\":\"/work/project\",\"message\":{\"content\":\"First lighthouse request\"}}\n"
            } else {
                "{\"type\":\"session_meta\",\"payload\":{\"id\":\"session-a\",\"cwd\":\"/work/project\"}}\n{\"type\":\"event_msg\",\"payload\":{\"type\":\"user_message\",\"message\":\"First lighthouse request\"}}\n"
            };
            let cwd = dir.path().join("project");
            let json_cwd = serde_json::to_string(&cwd).unwrap();
            let initial = initial.replace("/work/project", &json_cwd[1..json_cwd.len() - 1]);
            std::fs::write(&file, &initial).unwrap();
            let index = HistoryIndex {
                source: home,
                path: dir.path().join("index.db"),
                legacy: None,
                provider: Some(provider),
            };
            refresh(&index);
            let id = format!("{}:host:session-a", provider.key());
            assert!(index.search("lighthouse").unwrap().contains_key(&id));
            let saved = index.file_sessions().unwrap();
            assert_eq!(saved.len(), 1);
            assert_eq!(saved[0].provider, provider.provider());
            assert_eq!(saved[0].provider_session_id, "session-a");
            assert_eq!(saved[0].cwd, cwd);
            let appended = if provider == FileProvider::Claude {
                "{\"type\":\"assistant\",\"message\":{\"content\":\"meridian response\"}}\n"
            } else {
                "{\"type\":\"event_msg\",\"payload\":{\"type\":\"agent_message\",\"message\":\"meridian response\"}}\n"
            };
            std::fs::OpenOptions::new()
                .append(true)
                .open(&file)
                .unwrap()
                .write_all(appended.as_bytes())
                .unwrap();
            make_due(&index);
            refresh(&index);
            assert!(index.search("meridian").unwrap().contains_key(&id));
            std::fs::write(&file, initial.replace("lighthouse", "northstar")).unwrap();
            make_due(&index);
            refresh(&index);
            assert!(index.search("meridian").unwrap().is_empty());
            assert!(index.search("lighthouse").unwrap().is_empty());
            assert!(index.search("northstar").unwrap().contains_key(&id));
            // A second reader can immediately use the persisted results.
            assert_eq!(index.clone().file_sessions().unwrap().len(), 1);
            std::fs::remove_file(&file).unwrap();
            make_due(&index);
            refresh(&index);
            assert!(index.search("northstar").unwrap().is_empty());
            assert!(index.file_sessions().unwrap().is_empty());
        }
    }

    /// Documents added straight to a v2 index (after `refresh` made it).
    fn add_documents(index: &HistoryIndex, docs: &[(&str, &str, i64)]) {
        let db = Connection::open(index.path()).unwrap();
        for (root, text, created) in docs {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,?2,'m',?3,'user')",
                params![root, text, created],
            )
            .unwrap();
        }
    }

    fn matched(index: &HistoryIndex, needle: &str) -> Vec<String> {
        index.search(needle).unwrap().into_keys().collect()
    }

    const LEGACY_SCHEMA: &str = "
        CREATE TABLE meta (key TEXT PRIMARY KEY, value INTEGER NOT NULL);
        CREATE TABLE sessions (id TEXT PRIMARY KEY, updated TEXT NOT NULL, root TEXT NOT NULL);
        CREATE TABLE documents (id INTEGER PRIMARY KEY, source TEXT NOT NULL, root TEXT NOT NULL, text TEXT NOT NULL, message_id TEXT, created_ms INTEGER, role TEXT);
        CREATE INDEX documents_source ON documents(source);
        CREATE VIRTUAL TABLE messages_fts USING fts5(text, content='documents', content_rowid='id', tokenize='trigram');
        CREATE TRIGGER documents_ai AFTER INSERT ON documents BEGIN
          INSERT INTO messages_fts(rowid, text) VALUES (new.id, new.text);
        END;
        CREATE TRIGGER documents_ad AFTER DELETE ON documents BEGIN
          INSERT INTO messages_fts(messages_fts, rowid, text) VALUES ('delete', old.id, old.text);
        END;";

    /// An index file as the previous version wrote it, for the fixture's
    /// source sessions plus extra documents.
    fn legacy_file(path: &Path, extra: &[(&str, &str, i64)]) {
        let db = Connection::open(path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
        db.execute_batch(LEGACY_SCHEMA).unwrap();
        db.execute_batch(
            "INSERT INTO meta VALUES ('refreshed', 1), ('tool_text_version', 2);
             INSERT INTO sessions VALUES ('ses_chat','1:1','ses_chat'), ('child','1:1','ses_chat');
             INSERT INTO documents(id,source,root,text,message_id,created_ms,role) VALUES
               (5,'ses_chat','ses_chat','retry the flaky Upload test, understand-leads and 100% literal','p1',1,'user'),
               (900,'child','ses_chat','child conversation','p4',4,'user');",
        )
        .unwrap();
        for (n, (root, text, created)) in extra.iter().enumerate() {
            db.execute("INSERT INTO sessions VALUES (?1,'0',?1)", [root])
                .unwrap();
            db.execute(
                "INSERT INTO documents(id,source,root,text,message_id,created_ms,role) VALUES (?1,?2,?2,?3,'m',?4,'user')",
                params![1000 + 7 * n as i64, root, text, created],
            )
            .unwrap();
        }
    }

    const MIGRATION_DOCS: &[(&str, &str, i64)] = &[
        (
            "s_licht",
            "Das Archivlicht Projekt: Bibliothek digitalisieren",
            10,
        ),
        (
            "s_split",
            "the archiv licht scans arrived, archive licht too",
            20,
        ),
        ("s_word", "Archivlicht und archive Archivlicht", 30),
        (
            "s_upper",
            "ARCHIVLICHT IN CAPITALS and ÖFFENTLICHES Wohl",
            31,
        ),
        ("s_umlaut", "öffentliches Interesse an Öffentliches", 32),
        (
            "s_lead",
            "the leads came in, lead generation, misleading",
            40,
        ),
        (
            "s_flaky",
            "flaky test in the upload step; test was flaky",
            41,
        ),
        (
            "s_percent",
            "cost 100% of budget, 50_000 rows, a_b_c, snake_case",
            42,
        ),
        ("s_quote", "He said \"hello\" and it's fine; don't", 43),
        (
            "s_open",
            "opencode a thing; open code later; opencode agentview",
            44,
        ),
        ("s_market", "we go to market, then go home to market", 45),
        (
            "s_long",
            "the very-long-identifier-name-with-parts and very long identifier name with parts",
            46,
        ),
        (
            "s_resp",
            "Never respond in a thread Archie; responding is Archie's job",
            47,
        ),
    ];

    const MIGRATION_NEEDLES: &[&str] = &[
        "archivlicht",
        "archiv licht",
        "archive licht",
        "archiv lich",
        "lead",
        "flaky test",
        "upload",
        "opencode a",
        "opencode",
        "go to market",
        "a b c",
        "öffentliches",
        "Öffentliches",
        "100%",
        "50_000",
        "a_b_c",
        "snake_case",
        "\"hello\"",
        "it's",
        "very-long-identifier-name-with-parts",
        "very long identifier name with parts",
        "verylongidentifiernamewithparts",
        "respond archie",
        "%%%",
        "zzz nothing",
    ];

    /// Segments of the text index, from the structure record: a 4-byte
    /// cookie, then varints for the levels and for the segments.
    fn fts_segments(db: &Connection) -> u64 {
        let block: Vec<u8> = db
            .query_row("SELECT block FROM messages_fts_data WHERE id=10", [], |r| {
                r.get(0)
            })
            .unwrap();
        let mut at = 4;
        let mut varint = || {
            let mut value = 0u64;
            loop {
                let byte = block[at];
                at += 1;
                value = (value << 7) | u64::from(byte & 0x7f);
                if byte & 0x80 == 0 {
                    return value;
                }
            }
        };
        let _levels = varint();
        varint()
    }

    #[test]
    fn interrupted_fetch_releases_read_snapshot_before_the_next_request() {
        let (_dir, index) = fixture();
        refresh(&index);
        add_documents(
            &index,
            &[
                ("one", "common first", 1),
                ("two", "common second", 2),
                ("three", "common third", 3),
            ],
        );
        let interrupted = Arc::new(AtomicBool::new(false));
        let searcher = index.open_searcher(interrupted.clone()).unwrap();
        let progress = interrupted.clone();
        searcher
            .db
            .progress_handler(1, Some(move || progress.load(Ordering::SeqCst)));
        let answer = index
            .fetch_rows(&searcher, "common", 3000, &|| false, &mut |_| {
                // Signal cancellation only after the read snapshot and a real
                // statement have started. Keep it set through transaction Drop.
                interrupted.store(true, Ordering::SeqCst);
                false
            })
            .unwrap();
        assert!(answer.is_none());
        interrupted.store(false, Ordering::SeqCst);
        assert!(
            searcher.db.is_autocommit(),
            "cancellation must not leave a read transaction on the retained connection"
        );
        let answer = index
            .fetch_rows(&searcher, "common", 3000, &|| false, &mut |_| false)
            .unwrap()
            .unwrap();
        assert_eq!(answer.rows.len(), 3);
    }

    #[test]
    fn mapped_readers_observe_wal_commits_and_keep_transaction_snapshots() {
        for requested in [0_i64, 256 * 1024 * 1024] {
            let (_dir, index) = fixture();
            refresh(&index);
            let mut writer = Connection::open(index.path()).unwrap();
            writer.execute("INSERT INTO documents(source,root,text) VALUES('mapped','mapped','mapped original')",[]).unwrap();
            writer
                .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
                .unwrap();
            let searcher = index
                .open_searcher(Arc::new(AtomicBool::new(false)))
                .unwrap();
            searcher
                .db
                .pragma_update(None, "mmap_size", requested)
                .unwrap();
            let effective: i64 = searcher
                .db
                .pragma_query_value(None, "mmap_size", |r| r.get(0))
                .unwrap();
            assert!(effective >= 0 && effective <= requested);
            eprintln!("mapped WAL reader requested={requested} effective={effective}");
            let snapshot = searcher.db.unchecked_transaction().unwrap();
            let before: String = snapshot
                .query_row(
                    "SELECT text FROM documents WHERE source='mapped'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            let tx = writer.transaction().unwrap();
            tx.execute("DELETE FROM documents WHERE source='mapped'", [])
                .unwrap();
            tx.execute("INSERT INTO documents(source,root,text) VALUES('mapped','mapped','mapped changed')",[]).unwrap();
            tx.commit().unwrap();
            assert_eq!(
                snapshot
                    .query_row(
                        "SELECT text FROM documents WHERE source='mapped'",
                        [],
                        |r| r.get::<_, String>(0)
                    )
                    .unwrap(),
                before
            );
            snapshot.rollback().unwrap();
            let found = index
                .search_on(&searcher, "changed", &|| false)
                .unwrap()
                .unwrap();
            assert!(found.contains_key("opencode:host:mapped"));
            let error = searcher
                .db
                .execute("DELETE FROM documents", [])
                .unwrap_err();
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::ReadOnly)
            );
        }
    }

    #[test]
    fn deep_stream_reuses_buffers_and_preserves_all_rows_and_snippets() {
        let (_dir, index) = fixture();
        refresh(&index);
        let db = Connection::open(index.path()).unwrap();
        db.execute("DELETE FROM documents", []).unwrap();
        let payload = format!("LEAD {} Ö mixedCASE tail", "word ".repeat(1000));
        for n in 0..400 {
            db.execute(
                "INSERT INTO documents(source,root,text,created_ms) VALUES(?1,?1,?2,?3)",
                params![format!("r{n}"), payload, n],
            )
            .unwrap();
        }
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let owned = index
            .fetch_rows(&searcher, "lead", 3000, &|| false, &mut |_| false)
            .unwrap()
            .unwrap();
        let mut visited = Vec::new();
        let mut allocations = BTreeSet::new();
        let mut best = BTreeMap::new();
        let streamed = index
            .scan_rows_resuming(
                &searcher,
                "lead",
                3000,
                &|| false,
                &mut |row| {
                    visited.push((
                        row.id,
                        row.root.clone(),
                        row.text.clone(),
                        row.lower.clone(),
                        row.created_ms,
                    ));
                    allocations.insert((row.text.as_ptr() as usize, row.lower.as_ptr() as usize));
                    index.rank_row(&mut best, row, "lead");
                    false
                },
                None,
            )
            .unwrap()
            .unwrap();
        assert!(
            streamed.rows.is_empty(),
            "an unseeded deep scan retains no document payloads"
        );
        assert_eq!(
            allocations.len(),
            1,
            "equal-size rows reuse one original/lower buffer pair"
        );
        assert_eq!(
            visited,
            owned
                .rows
                .iter()
                .map(|row| (
                    row.id,
                    row.root.clone(),
                    row.text.clone(),
                    row.lower.clone(),
                    row.created_ms
                ))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            format!("{best:?}"),
            format!("{:?}", rank_all(&index, &owned.rows, "lead"))
        );
        assert_eq!(
            best.len(),
            400,
            "every candidate, not only a cached prefix, was ranked"
        );
    }

    #[test]
    fn bounded_streaming_prefix_keeps_exact_resume_token_and_generation_safety() {
        let (_dir, index) = fixture();
        refresh(&index);
        let db = Connection::open(index.path()).unwrap();
        db.execute("DELETE FROM documents", []).unwrap();
        for n in 0..400 {
            db.execute(
                "INSERT INTO documents(source,root,text) VALUES(?1,?1,'lead before')",
                [format!("r{n}")],
            )
            .unwrap();
        }
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let mut count = 0;
        let prefix = index
            .fetch_rows(&searcher, "lead", 300, &|| false, &mut |_| {
                count += 1;
                count == 75
            })
            .unwrap()
            .unwrap();
        let original: Vec<_> = prefix.rows.iter().map(|r| r.id).collect();
        let mut ranked = BTreeMap::new();
        let fetched = index
            .scan_rows_resuming(
                &searcher,
                "lead",
                3000,
                &|| false,
                &mut |r| {
                    index.rank_row(&mut ranked, r, "lead");
                    false
                },
                Some((prefix.rows, prefix.continuation.unwrap())),
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            fetched.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
            original
        );
        assert_eq!(ranked.len(), 400);
        assert!(
            !fetched.complete,
            "retained rows alone must never claim complete coverage"
        );
        assert!(
            fetched.continuation.is_some(),
            "the original fast-prefix cursor, not the scanned 3000 cursor, stays reusable"
        );
        let mut reranked = BTreeMap::new();
        let fetched = index
            .scan_rows_resuming(
                &searcher,
                "lead",
                3000,
                &|| false,
                &mut |r| {
                    index.rank_row(&mut reranked, r, "lead");
                    false
                },
                Some((fetched.rows, fetched.continuation.unwrap())),
            )
            .unwrap()
            .unwrap();
        assert_eq!(format!("{ranked:?}"), format!("{reranked:?}"));
        db.execute(
            "UPDATE documents SET text='lead after' WHERE source LIKE 'r%'",
            [],
        )
        .unwrap();
        let mut seen = 0;
        let fetched = index
            .scan_rows_resuming(
                &searcher,
                "lead",
                3000,
                &|| false,
                &mut |r| {
                    seen += 1;
                    assert_eq!(r.text, "lead after");
                    false
                },
                Some((fetched.rows, fetched.continuation.unwrap())),
            )
            .unwrap()
            .unwrap();
        assert_eq!(seen, 400);
        assert_eq!(fetched.rows.len(), 75);
        assert!(
            fetched.continuation.is_none(),
            "an invalidated prefix cannot supply the new snapshot's cursor"
        );
    }

    #[test]
    fn partial_resume_preserves_per_query_limits_order_and_owned_prefix_rows() {
        let (_dir, index) = fixture();
        refresh(&index);
        let db = Connection::open(index.path()).unwrap();
        for n in 0..150 {
            let text = match n % 3 {
                0 => "archivlicht lead error",
                1 => "archiv licht lead the",
                _ => "archi vlicht error the",
            };
            db.execute(
                "INSERT INTO documents(source,root,text,created_ms) VALUES(?1,?1,?2,?3)",
                params![format!("r{n}"), text, n],
            )
            .unwrap();
        }
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let describe = |rows: &[CachedRow]| {
            rows.iter()
                .map(|r| {
                    (
                        r.id,
                        r.root.clone(),
                        r.text.clone(),
                        r.lower.clone(),
                        r.created_ms,
                    )
                })
                .collect::<Vec<_>>()
        };
        for needle in [
            "lead",
            "archiv lic",
            "archivlicht",
            "archi vlicht",
            "error",
            "the",
        ] {
            let mut count = 0;
            let prefix = index
                .fetch_rows(&searcher, needle, 13, &|| false, &mut |_| {
                    count += 1;
                    count == 7
                })
                .unwrap()
                .unwrap();
            assert_eq!(prefix.rows.len(), 7);
            let allocation = prefix.rows[0].text.as_ptr();
            let resumed = index
                .fetch_rows_resuming(
                    &searcher,
                    needle,
                    41,
                    &|| false,
                    &mut |_| false,
                    Some((prefix.rows, prefix.continuation.unwrap())),
                )
                .unwrap()
                .unwrap();
            assert_eq!(
                resumed.rows[0].text.as_ptr(),
                allocation,
                "prefix allocations must be moved, not reread or cloned"
            );
            let fresh = index
                .fetch_rows(&searcher, needle, 41, &|| false, &mut |_| false)
                .unwrap()
                .unwrap();
            assert_eq!(describe(&resumed.rows), describe(&fresh.rows), "{needle}");
            assert_eq!(resumed.complete, fresh.complete);
            assert_eq!(
                format!("{:?}", rank_all(&index, &resumed.rows, needle)),
                format!("{:?}", rank_all(&index, &fresh.rows, needle))
            );
        }
    }

    #[test]
    fn partial_resume_restarts_on_same_ids_new_generation_or_changed_needle() {
        let (_dir, index) = fixture();
        refresh(&index);
        let db = Connection::open(index.path()).unwrap();
        for n in 0..60 {
            db.execute(
                "INSERT INTO documents(source,root,text) VALUES(?1,?1,'lead before')",
                [format!("r{n}")],
            )
            .unwrap();
        }
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let mut count = 0;
        let prefix = index
            .fetch_rows(&searcher, "lead", 13, &|| false, &mut |_| {
                count += 1;
                count == 7
            })
            .unwrap()
            .unwrap();
        let ids: Vec<_> = prefix.rows.iter().map(|r| r.id).collect();
        db.execute(
            "UPDATE documents SET text='lead changed' WHERE source LIKE 'r%'",
            [],
        )
        .unwrap();
        let resumed = index
            .fetch_rows_resuming(
                &searcher,
                "lead",
                41,
                &|| false,
                &mut |_| false,
                Some((prefix.rows, prefix.continuation.unwrap())),
            )
            .unwrap()
            .unwrap();
        assert_eq!(
            resumed
                .rows
                .iter()
                .take(7)
                .map(|r| r.id)
                .collect::<Vec<_>>(),
            ids
        );
        assert!(resumed.rows.iter().all(|r| r.text == "lead changed"));
        let mut count = 0;
        let prefix = index
            .fetch_rows(&searcher, "lead", 13, &|| false, &mut |_| {
                count += 1;
                count == 7
            })
            .unwrap()
            .unwrap();
        let resumed = index
            .fetch_rows_resuming(
                &searcher,
                "upload",
                41,
                &|| false,
                &mut |_| false,
                Some((prefix.rows, prefix.continuation.unwrap())),
            )
            .unwrap()
            .unwrap();
        assert!(resumed
            .rows
            .iter()
            .all(|r| r.text.to_ascii_lowercase().contains("upload")));
    }

    #[test]
    fn generated_compound_patterns_resume_at_exact_original_depths() {
        let (_dir, index) = fixture();
        refresh(&index);
        let db = Connection::open(index.path()).unwrap();
        let atoms = [
            "arch",
            "archivlicht",
            "lead",
            "error",
            "the",
            "100%",
            "snake_case",
        ];
        for a in atoms {
            for b in atoms {
                for n in 0..3 {
                    let text = format!("{a} {b} {a}{b} {n}");
                    db.execute(
                        "INSERT INTO documents(source,root,text) VALUES(?1,?1,?2)",
                        params![text, text],
                    )
                    .unwrap();
                }
            }
        }
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        for a in atoms {
            for b in atoms {
                for needle in [format!("{a} {b}"), format!("{a}{b}"), format!("{a}%{b}")] {
                    let mut count = 0;
                    let prefix = index
                        .fetch_rows(&searcher, &needle, 5, &|| false, &mut |_| {
                            count += 1;
                            count == 3
                        })
                        .unwrap()
                        .unwrap();
                    let seed = prefix.continuation.map(|c| (prefix.rows, c));
                    let resumed = index
                        .fetch_rows_resuming(
                            &searcher,
                            &needle,
                            17,
                            &|| false,
                            &mut |_| false,
                            seed,
                        )
                        .unwrap()
                        .unwrap();
                    let fresh = index
                        .fetch_rows(&searcher, &needle, 17, &|| false, &mut |_| false)
                        .unwrap()
                        .unwrap();
                    assert_eq!(
                        resumed.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
                        fresh.rows.iter().map(|r| r.id).collect::<Vec<_>>(),
                        "{needle}"
                    );
                    assert_eq!(
                        format!("{:?}", rank_all(&index, &resumed.rows, &needle)),
                        format!("{:?}", rank_all(&index, &fresh.rows, &needle)),
                        "{needle}"
                    );
                }
            }
        }
    }

    #[test]
    fn redundant_predicates_are_removed_without_dropping_limited_alternatives() {
        assert_eq!(
            query_filters("archiv archivlicht"),
            vec![Filter::Like(vec!["archivlicht".into()])]
        );
        let raw = candidate_filters("abcdefghijklmnopqrstuvwx");
        let reduced = query_filters("abcdefghijklmnopqrstuvwx");
        assert_eq!(
            raw.len(),
            reduced.len(),
            "substring implication across OR alternatives does not preserve per-query depth"
        );
        let atoms = [
            "arch",
            "archivlicht",
            "light",
            "lead",
            "leadleadlead",
            "error",
            "the",
            "100%",
            "snake_case",
        ];
        let (_dir, index) = fixture();
        refresh(&index);
        let db = Connection::open(index.path()).unwrap();
        for a in atoms {
            for b in atoms {
                let text = format!("{a} {b} {a}{b}");
                db.execute(
                    "INSERT INTO documents(source,root,text) VALUES(?1,?1,?2)",
                    params![text, text],
                )
                .unwrap();
            }
        }
        let rows = |filters: Vec<Filter>, limit: usize| {
            let mut ids = BTreeSet::new();
            for filter in filters {
                let terms = match filter {
                    Filter::Like(terms) => terms,
                    Filter::Scan(text) => vec![text],
                };
                let sql = format!(
                    "SELECT id FROM documents WHERE {} ORDER BY id DESC LIMIT {limit}",
                    (1..=terms.len())
                        .map(|n| format!("instr(lower(text),?{n})>0"))
                        .collect::<Vec<_>>()
                        .join(" AND ")
                );
                let mut statement = db.prepare(&sql).unwrap();
                ids.extend(
                    statement
                        .query_map(rusqlite::params_from_iter(terms), |r| r.get::<_, i64>(0))
                        .unwrap()
                        .collect::<rusqlite::Result<Vec<_>>>()
                        .unwrap(),
                );
            }
            ids
        };
        // Deterministic generated patterns include repeated/subsumed terms,
        // compound alternatives and wildcard stretches. Tiny limits catch the
        // unsafe 'drop narrow alternatives' optimization as well as full depth.
        for a in atoms {
            for b in atoms {
                for pattern in [format!("{a} {b}"), format!("{a}{b}"), format!("{a}%{b}")] {
                    for limit in [2, 7, 3000] {
                        assert_eq!(
                            rows(candidate_filters(&pattern), limit),
                            rows(query_filters(&pattern), limit),
                            "{pattern:?}, limit={limit}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn candidate_filters_keep_every_literal_stretch_and_drop_short_words() {
        let like = |terms: &[&str]| Filter::Like(terms.iter().map(|t| t.to_string()).collect());
        assert_eq!(candidate_filters("kepler"), vec![like(&["kepler"])]);
        // A needle with short words is still one phrase for the index.
        assert_eq!(
            candidate_filters("go to market"),
            vec![like(&["go to market"])]
        );
        assert_eq!(candidate_filters("a b c"), vec![like(&["a b c"])]);
        // Words under three characters are not index terms in a multi-word needle.
        assert_eq!(
            candidate_filters("ab archivlicht cd")[0],
            like(&["ab archivlicht cd"])
        );
        assert_eq!(
            candidate_filters("archive licht"),
            vec![like(&["archiv", "licht"])]
        );
        // LIKE wildcards split the text; each long stretch must be present.
        assert_eq!(
            candidate_filters("100% literal"),
            vec![like(&["literal", "100"])]
        );
        assert_eq!(
            candidate_filters("100%literal")[0],
            like(&["literal", "100"])
        );
        assert_eq!(
            candidate_filters("a_b_c"),
            vec![Filter::Scan("a_b_c".into())]
        );
        assert_eq!(candidate_filters("50_000"), vec![like(&["000"])]);
        assert_eq!(
            candidate_filters("5_0_00"),
            vec![Filter::Scan("5_0_00".into())]
        );
        assert_eq!(candidate_filters("%%%"), vec![Filter::Scan("%%%".into())]);
        // One long word is also looked for written as two.
        assert_eq!(
            candidate_filters("archivlicht"),
            vec![
                like(&["archivlicht"]),
                like(&["arch ivlicht"]),
                like(&["archi vlicht"]),
                like(&["archiv licht"]),
                like(&["archivl icht"]),
            ]
        );
    }

    #[test]
    fn a_very_long_word_is_covered_by_two_looser_filters_not_dozens_of_splits() {
        let filters = candidate_filters("abcdefghijklmnopqrstuvwx");
        assert_eq!(filters.len(), 3);
        assert_eq!(
            filters[0],
            Filter::Like(vec!["abcdefghijklmnopqrstuvwx".into()])
        );
    }

    #[test]
    fn v2_search_is_exact_for_wildcards_quotes_and_non_ascii_needles() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        add_documents(&index, MIGRATION_DOCS);
        let db = Connection::open(index.path()).unwrap();
        let sql: String = db
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name='messages_fts'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            sql.contains("detail='none'") && sql.contains("columnsize=0"),
            "{sql}"
        );
        let roots = |needle: &str| {
            matched(&index, needle)
                .into_iter()
                .map(|id| id.trim_start_matches("opencode:host:").to_owned())
                .collect::<Vec<_>>()
        };
        // % and _ in the needle are literal characters, not wildcards.
        assert_eq!(roots("100%"), ["s_percent", "ses_chat"]);
        assert_eq!(roots("100% of"), ["s_percent"]);
        assert_eq!(roots("50_000"), ["s_percent"]);
        assert_eq!(roots("snake_case"), ["s_percent"]);
        assert_eq!(roots("a_b_c"), ["s_percent"]);
        assert!(roots("50x000").is_empty(), "_ must not match any character");
        assert!(roots("budget%rows").is_empty(), "% must not match any run");
        assert!(roots("%%%").is_empty());
        // Quotes bind as parameters.
        assert_eq!(roots("\"hello\""), ["s_quote"]);
        assert_eq!(roots("it's"), ["s_quote"]);
        assert_eq!(roots("he said \"hello\" and it's"), ["s_quote"]);
        assert!(roots("'; DROP TABLE documents; --").is_empty());
        // ASCII case is folded on both sides; other characters match as typed.
        assert!(roots("archivlicht").contains(&"s_upper".to_owned()));
        assert!(roots("ARCHIVLICHT").contains(&"s_licht".to_owned()));
        // Ö is not ASCII, so it is not folded to ö; the letters after it are.
        assert_eq!(roots("Öffentliches"), ["s_umlaut", "s_upper"]);
        assert_eq!(roots("ÖFFENTLICHES"), ["s_umlaut", "s_upper"]);
        assert_eq!(roots("öffentliches"), ["s_umlaut"]);
        assert_eq!(roots("interesse an Öffentliches"), ["s_umlaut"]);
        // One word as two, and two as one.
        let compounds = roots("archiv licht");
        for expected in ["s_licht", "s_split", "s_word", "s_upper"] {
            assert!(compounds.contains(&expected.to_owned()), "{compounds:?}");
        }
        assert!(roots("archivlicht").contains(&"s_split".to_owned()));
        // The very long identifier works whether typed joined or split.
        assert_eq!(
            roots("verylongidentifiernamewithparts"),
            Vec::<String>::new()
        );
        assert_eq!(roots("very-long-identifier-name-with-parts"), ["s_long"]);
        assert_eq!(roots("very long identifier name with parts"), ["s_long"]);
    }

    #[test]
    fn native_prefix_matches_sqlite_text_substr_bytes_and_errors() {
        let db = Connection::open_in_memory().unwrap();
        let examples = vec![
            vec![],
            b"lead hello".to_vec(),
            b"lead\0after".to_vec(),
            "é汉🙂".repeat(10001).into_bytes(),
            [vec![b'a'; 19999], "🙂tail".as_bytes().to_vec()].concat(),
            ["é".repeat(20000).into_bytes(), vec![0xff, 0x80]].concat(),
            [vec![b'a'; 20000], vec![0xff]].concat(),
            vec![0xff, b'a'],
            vec![b'a', 0, 0xff],
            vec![0xc0, 0x80, 0x80, b'x'],
            vec![0x80, 0x80, b'a'],
        ];
        for bytes in examples {
            let expected: Vec<u8> = db
                .query_row(
                    "SELECT CAST(substr(CAST(?1 AS TEXT),1,20000) AS BLOB)",
                    [&bytes],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(sqlite_prefix(&bytes), expected);
            let result = db.query_row("SELECT 0,'root',CAST(?1 AS TEXT),0", [&bytes], |row| {
                candidate_text(row, true).map(str::to_owned)
            });
            assert_eq!(result.is_ok(), std::str::from_utf8(&expected).is_ok());
            if let Ok(text) = result {
                assert_eq!(text.as_bytes(), expected);
            }
        }
        assert!(db
            .query_row("SELECT 0,'r',x'616263',0", [], |r| candidate_text(r, true)
                .map(str::to_owned))
            .is_err());
    }

    #[test]
    fn native_nontext_like_matches_sqlites_blob_policy() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(TABLES).unwrap();
        db.execute_batch(FTS_TABLE).unwrap();
        let patterns = vec![std::ffi::CString::new("%lead%").unwrap()];
        for bytes in [
            b"lead".as_slice(),
            b"lea x ead".as_slice(),
            b"LEAD\0tail".as_slice(),
        ] {
            let expected: bool = db
                .query_row("SELECT ?1 LIKE '%lead%'", [bytes], |r| r.get(0))
                .unwrap();
            let actual = db
                .query_row("SELECT 1,'r',?1,0", [bytes], |r| {
                    native_like_accept(&db, r, &patterns)
                })
                .unwrap();
            assert_eq!(actual, expected);
            db.execute("DELETE FROM documents", []).unwrap();
            db.execute(
                "INSERT INTO documents(source,root,text) VALUES('r','r',?1)",
                [bytes],
            )
            .unwrap();
            db.execute(
                "INSERT INTO messages_fts(messages_fts) VALUES('rebuild')",
                [],
            )
            .unwrap();
            let (sql, args) = candidate_queries(true, "lead", "lead", 3000).remove(0);
            let oracle = db
                .prepare(&sql)
                .unwrap()
                .query_map(rusqlite::params_from_iter(args), |r| r.get::<_, String>(2))
                .unwrap()
                .collect::<rusqlite::Result<Vec<_>>>();
            if expected {
                assert!(oracle.is_err());
                assert!(db
                    .query_row("SELECT 1,'r',?1,0", [bytes], |r| candidate_text(r, true)
                        .map(str::to_owned))
                    .is_err());
            } else {
                assert!(oracle.unwrap().is_empty());
            }
        }
    }

    #[test]
    fn native_like_guards_preserve_sql_fallbacks_and_pattern_limit_errors() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(TABLES).unwrap();
        db.execute_batch(FTS_TABLE).unwrap();
        assert!(native_like_schema(&db).unwrap());
        for needle in ["lead", "archiv lic"] {
            let (sql, args) = candidate_queries(true, needle, needle, 3000).remove(0);
            assert!(native_like_query(&db, needle, &sql, &args, None).is_some());
        }
        for needle in [
            "错误测试",
            "über",
            "ab",
            "foo-bar",
            "foo\\bar",
            "a\0lead",
            "lea\0d",
        ] {
            for (sql, args) in candidate_queries(true, needle, needle, 3000) {
                assert!(
                    native_like_query(&db, needle, &sql, &args, None).is_none(),
                    "{needle:?}"
                );
            }
        }
        let (sql, args) = candidate_queries(true, "lead", "lead", 3000).remove(0);
        // SAFETY: isolated connection; limit is restored before another operation.
        let old = unsafe {
            rusqlite::ffi::sqlite3_limit(
                db.handle(),
                rusqlite::ffi::SQLITE_LIMIT_LIKE_PATTERN_LENGTH,
                5,
            )
        };
        assert!(native_like_query(&db, "lead", &sql, &args, None).is_none());
        db.execute(
            "INSERT INTO documents(source,root,text) VALUES('r','r','lead')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO messages_fts(messages_fts) VALUES('rebuild')",
            [],
        )
        .unwrap();
        let error = db
            .prepare(&sql)
            .unwrap()
            .query_map(rusqlite::params_from_iter(args), |r| r.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>();
        assert!(
            error.is_err(),
            "fallback must retain SQL LIKE's pattern-length error"
        );
        unsafe {
            rusqlite::ffi::sqlite3_limit(
                db.handle(),
                rusqlite::ffi::SQLITE_LIMIT_LIKE_PATTERN_LENGTH,
                old,
            );
        }
        db.execute_batch("PRAGMA case_sensitive_like=ON").unwrap();
        assert!(!native_like_schema(&db).unwrap());
        db.execute_batch("PRAGMA case_sensitive_like=OFF; DROP TABLE messages_fts;
            CREATE VIRTUAL TABLE messages_fts USING fts5(text,content='documents',content_rowid='id',tokenize='trigram case_sensitive 1',detail='none',columnsize=0);").unwrap();
        assert!(!native_like_schema(&db).unwrap());
    }

    /// Compare the runtime with the immutable old SQL, including every row's
    /// metadata/prefix/order. Each OR predicate counts duplicates independently.
    #[test]
    fn native_runtime_preserves_full_text_caps_or_order_resume_and_cleanup() {
        let (_dir, index) = fixture();
        refresh(&index);
        let db = Connection::open(index.path()).unwrap();
        db.execute("DELETE FROM documents", []).unwrap();
        let tx = db.unchecked_transaction().unwrap();
        for id in 1..=3011 {
            let text = match id {
                3011 => "Key lea x ead".to_owned(), // Unicode-folded postings only
                3010 => "lea x ead".to_owned(),     // postings match, LIKE rejects
                3009 => "LEAD\0suffix".to_owned(),
                3008 => "🙂".repeat(20001) + " lead archiv lic",
                _ => "lead archiv licht archive light key é汉🙂".to_owned(),
            };
            tx.execute(
                "INSERT INTO documents(id,source,root,text,created_ms) VALUES(?1,?2,?2,?3,?1)",
                params![id, format!("r{id}"), text],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        assert_eq!(db.query_row("SELECT count(*) FROM messages_fts WHERE messages_fts MATCH '\"key\"' AND rowid=3011",[],|r|r.get::<_,i64>(0)).unwrap(),1,
            "fixture must exercise a Unicode-folded posting rejected by ASCII LIKE");
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        assert!(native_like_schema(&searcher.db).unwrap());
        for needle in [
            "key",
            "lead",
            "archiv lic",
            "archivlicht",
            "é汉🙂",
            "lea%",
            "lead\0tail",
            "a lead",
        ] {
            let mut expected = Vec::new();
            let mut seen = BTreeSet::new();
            for (sql, args) in candidate_queries(true, needle, &needle.to_ascii_lowercase(), 3000) {
                let mut statement = db.prepare(&sql).unwrap();
                let mut rows = statement.query(rusqlite::params_from_iter(args)).unwrap();
                while let Some(row) = rows.next().unwrap() {
                    let id: i64 = row.get(0).unwrap();
                    if seen.insert(id) {
                        expected.push((
                            id,
                            row.get::<_, String>(1).unwrap(),
                            row.get::<_, String>(2).unwrap(),
                            row.get::<_, i64>(3).unwrap(),
                        ));
                    }
                }
            }
            let actual = index
                .fetch_rows(&searcher, needle, 3000, &|| false, &mut |_| false)
                .unwrap()
                .unwrap();
            let tuples = |rows: &[CachedRow]| {
                rows.iter()
                    .map(|r| (r.id, r.root.clone(), r.text.clone(), r.created_ms))
                    .collect::<Vec<_>>()
            };
            assert_eq!(tuples(&actual.rows), expected, "{needle:?}");
            let mut visits = 0;
            let prefix = index
                .fetch_rows(&searcher, needle, 300, &|| false, &mut |_| {
                    visits += 1;
                    visits == 75
                })
                .unwrap()
                .unwrap();
            if let Some(token) = prefix.continuation {
                let resumed = index
                    .fetch_rows_resuming(
                        &searcher,
                        needle,
                        3000,
                        &|| false,
                        &mut |_| false,
                        Some((prefix.rows, token)),
                    )
                    .unwrap()
                    .unwrap();
                assert_eq!(tuples(&resumed.rows), expected, "resume {needle:?}");
            }
        }
        // Deterministic cancellation between posting steps, including the top
        // rejected posting. No sleep or scheduler-sensitive latency assertion.
        let checks = std::sync::atomic::AtomicUsize::new(0);
        let cancelled = index
            .fetch_rows(
                &searcher,
                "lead",
                3000,
                &|| checks.fetch_add(1, Ordering::Relaxed) >= 2,
                &mut |_| false,
            )
            .unwrap();
        assert!(cancelled.is_none());
        assert!(searcher.is_usable());
        assert_eq!(
            index
                .fetch_rows(&searcher, "lead", 3000, &|| false, &mut |_| false)
                .unwrap()
                .unwrap()
                .rows
                .len(),
            3000
        );
        // Invalid selected TEXT must error and still release the snapshot.
        db.execute("INSERT INTO documents(source,root,text) VALUES('bad','bad',CAST(x'6c656164ff' AS TEXT))",[]).unwrap();
        assert!(index
            .fetch_rows(&searcher, "lead", 3000, &|| false, &mut |_| false)
            .is_err());
        assert!(searcher.is_usable());
        db.execute("DELETE FROM documents WHERE source='bad'", [])
            .unwrap();
        assert!(index
            .fetch_rows(&searcher, "lead", 3000, &|| false, &mut |_| false)
            .unwrap()
            .is_some());
    }

    #[test]
    fn fts_cursor_projection_preserves_the_document_prefix_including_nuls() {
        let (_dir, index) = fixture();
        refresh(&index);
        add_documents(
            &index,
            &[
                ("nuls", "lead before\0lead after", 9),
                ("unicode", "Öffentliches lead", 10),
            ],
        );
        let db = Connection::open(index.path()).unwrap();
        let long = format!("lead{}beyond", "Ö".repeat(20001));
        db.execute(
            "INSERT INTO documents(source,root,text) VALUES('long','long',?1)",
            [&long],
        )
        .unwrap();
        let expected: Vec<(i64,String)> = db.prepare("SELECT id,substr(text,1,20000) FROM documents WHERE instr(lower(text),'lead')>0 ORDER BY id DESC")
            .unwrap().query_map([], |r| Ok((r.get(0)?,r.get(1)?))).unwrap().collect::<rusqlite::Result<_>>().unwrap();
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let fetched = index
            .fetch_rows(&searcher, "lead", 3000, &|| false, &mut |_| false)
            .unwrap()
            .unwrap();
        assert_eq!(
            fetched
                .rows
                .iter()
                .map(|r| (r.id, r.text.clone()))
                .collect::<Vec<_>>(),
            expected
        );
    }

    #[test]
    fn v2_search_stops_at_the_candidate_limit_with_the_newest_rows() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        let db = Connection::open(index.path()).unwrap();
        for n in 0..(SEARCH_CANDIDATES + 40) {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,'common marker text',NULL,?2,'user')",
                params![format!("r{n:05}"), n],
            )
            .unwrap();
        }
        let found = index.search("common marker").unwrap();
        assert_eq!(found.len(), SEARCH_CANDIDATES as usize);
        assert!(
            found.contains_key("opencode:host:r03039"),
            "newest included"
        );
        assert!(
            !found.contains_key("opencode:host:r00039"),
            "oldest left out"
        );
    }

    #[test]
    fn search_answers_early_with_a_subset_and_then_completely() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        let db = Connection::open(index.path()).unwrap();
        for n in 0..400 {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,'common marker text',NULL,?2,'user')",
                params![format!("r{n:05}"), n],
            )
            .unwrap();
        }
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        assert!(searcher.is_v2());
        let mut partials: Vec<BTreeMap<String, SearchHit>> = Vec::new();
        let finished = index
            .search_progressive(&searcher, "common marker", &|| false, &mut |first| {
                partials.push(first.clone())
            })
            .unwrap()
            .unwrap();
        assert_eq!(partials.len(), 1, "one early answer");
        assert_eq!(
            partials[0].len(),
            PARTIAL_MIN_ROWS,
            "the newest rows, as many as asked for first"
        );
        assert_eq!(finished.len(), 400);
        assert!(partials[0].keys().all(|id| finished.contains_key(id)));
        assert!(partials[0].contains_key("opencode:host:r00399"));
        // A search abandoned by its caller returns nothing.
        let cancelled = index
            .search_on(&searcher, "common marker", &|| true)
            .unwrap();
        assert!(cancelled.is_none());
        // Few rows: the whole answer needs no early one.
        let mut early = 0;
        index
            .search_progressive(&searcher, "flaky Upload", &|| false, &mut |_| early += 1)
            .unwrap();
        assert_eq!(early, 0);
    }

    #[test]
    fn short_needles_keep_full_recall() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        let db = Connection::open(index.path()).unwrap();
        for n in 0..1500 {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,'the common marker',NULL,?2,'user')",
                params![format!("r{n:05}"), n],
            )
            .unwrap();
        }
        // Newer rows than 800 are not all that is read: the oldest is there.
        let found = index.search("the").unwrap();
        assert_eq!(
            found.len(),
            1501,
            "1500 added and the fixture's own session"
        );
        assert!(found.contains_key("opencode:host:r00000"));
    }

    fn rows_for(index: &HistoryIndex, searcher: &Searcher, needle: &str) -> Fetched {
        index
            .fetch_rows(searcher, needle, SEARCH_CANDIDATES, &|| false, &mut |_| {
                false
            })
            .unwrap()
            .unwrap()
    }

    fn rank_all(
        index: &HistoryIndex,
        rows: &[CachedRow],
        needle: &str,
    ) -> BTreeMap<String, SearchHit> {
        let lowered = needle.trim().to_ascii_lowercase();
        let mut best = BTreeMap::new();
        for row in rows {
            index.rank_row(&mut best, row, &lowered);
        }
        best
    }

    #[test]
    fn prepared_ranker_matches_reference_spans_and_ordered_session_winners() {
        let long = format!("{}Archivlicht", "é".repeat(10_100));
        let texts = [
            "",
            "x",
            "aaaaaa aaa aaaa; ääää äää",
            "Archiv license archiv lic",
            "Archivlicht versus archive Licht",
            "An archiv near a licensor; archived licenses",
            "archive with lic and archi",
            "[öffentlich] öffentlichlich Licht",
            "éclair Straße 光熱量",
            "a-b x_1 100%",
            "lead leading; session sessions; conversations",
            "hello\0archiv lic",
            "extraordinarycompound extraordinary compound",
            "same lead from the first row",
            "same lead from the second row",
            long.as_str(),
        ];
        let explicit = [
            "",
            "  ",
            "a",
            "éß",
            "aaa",
            "äää",
            "光熱量",
            " ARCHIV LIC ",
            "archive licht",
            "archivlicht",
            "extraordinarycompound",
            "extraordinary compound",
            "no arch iv",
            "archiv	lic",
            "archive a lic",
            "öffentlich licht",
            "Éclair Straße",
            "a-b x_1",
            "100%",
            "lead",
            "leading sessions",
            "abc\0def",
            "lic archiv",
        ];
        let prefix_source = "archiv licht";
        let needles = explicit
            .into_iter()
            .chain((1..=prefix_source.len()).map(|n| &prefix_source[..n]));
        let (_dir, file) = file_fixture(crate::file_history::FileProvider::Codex);
        let (_dir_native, native) = fixture();
        let sig = |map: BTreeMap<String, SearchHit>| {
            map.into_iter()
                .map(|(id, hit)| {
                    (
                        id,
                        hit.rank(),
                        hit.distance,
                        hit.partial,
                        hit.created_ms,
                        hit.snippet,
                    )
                })
                .collect::<Vec<_>>()
        };
        for needle in needles {
            let lowered = needle.to_ascii_lowercase();
            let ranker = PreparedRanker::new(&lowered);
            let span = |hit: TextHit| (hit.start, hit.end, hit.distance, hit.partial, hit.rank());
            for text in texts {
                let lower_text = text.to_ascii_lowercase();
                assert_eq!(
                    ranker.hit(&lower_text).map(span),
                    text_hit_lower(&lower_text, &lowered).map(span),
                    "needle {needle:?}, text prefix {:?}",
                    text.chars().take(100).collect::<String>()
                );
            }
            for index in [&file, &native] {
                let mut actual = BTreeMap::new();
                let mut expected = BTreeMap::new();
                for (n, text) in texts.into_iter().enumerate() {
                    let row = CachedRow {
                        id: n as i64,
                        root: format!("root{}", n / 2),
                        text: text.to_owned(),
                        lower: text.to_ascii_lowercase(),
                        created_ms: if n % 4 == 1 {
                            n as i64
                        } else {
                            (n / 2 * 2) as i64
                        },
                    };
                    index.rank_row(&mut expected, &row, &lowered);
                    index.rank_prepared_row(&mut actual, &row, &ranker);
                }
                assert_eq!(sig(actual), sig(expected), "needle {needle:?}");
            }
        }
    }

    /// The original: every word of the text, tested in turn.
    fn word_hits_scan(text: &str, token: &str) -> Vec<(usize, usize, bool)> {
        let mut hits = Vec::new();
        let mut word_start: Option<usize> = None;
        for (index, ch) in text
            .char_indices()
            .chain(std::iter::once((text.len(), ' ')))
        {
            if ch.is_alphanumeric() {
                word_start.get_or_insert(index);
            } else if let Some(start) = word_start.take() {
                let word = &text[start..index];
                if word_matches(token, word) {
                    hits.push((start, index, word == token));
                }
            }
        }
        hits
    }

    #[test]
    fn word_hits_finds_the_same_words_as_testing_every_word() {
        let alphabet: Vec<&str> = vec![
            "lead",
            "leads",
            "leading",
            "archiv",
            "archive",
            "archivlicht",
            "licht",
            "ermöglicht",
            "ÖFFENTLICH",
            "open",
            "opencode",
            "code",
            "x",
            "a-b",
            "can't",
            "tion",
            "station",
            "session",
            "sessions",
            "error",
            "errors",
            "1234",
            "über",
        ];
        let separators = [" ", "  ", ", ", "-", "\n", "_", ".", "/", "'"];
        let tokens = [
            "lead",
            "leads",
            "lea",
            "archive",
            "archivlicht",
            "licht",
            "öffentlich",
            "open",
            "code",
            "a-b",
            "can't",
            "sessions",
            "session",
            "error",
            "station",
            "tion",
            "1234",
            "über",
            "xyz",
            "archiv",
            "leading",
        ];
        let mut seed = 0x2545F4914F6CDD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..4000 {
            let mut text = String::new();
            for _ in 0..(next() % 14) {
                text.push_str(alphabet[(next() as usize) % alphabet.len()]);
                text.push_str(separators[(next() as usize) % separators.len()]);
            }
            let text = text.to_ascii_lowercase();
            for token in tokens {
                assert_eq!(
                    word_hits(&text, token),
                    word_hits_scan(&text, token),
                    "token {token:?} in {text:?}"
                );
            }
        }
    }

    #[test]
    fn narrowing_names_what_a_longer_needle_can_reuse() {
        use Narrowing::*;
        let cases = [
            ("lead", "lead", Exact),
            ("lea", "lead", Exact),
            ("lead", "lea", No),
            ("archiv", "archivl", Exact),
            ("archiv", "archiv licht", Exact),
            ("archiv", "archiv li", Exact),
            ("archiv li", "archiv lic", No),
            // The stem of "archive" is "archiv": the new needle finds
            // Archivlicht, which "archive" alone never read.
            ("archive", "archive licht", No),
            ("opencode", "opencode a", Exact),
            ("error", "erro", No),
            ("ab", "abc", No),
            ("abc", "ab", No),
            ("kepler", "agentview", No),
            // A long word is also looked for written as two: rows that only
            // match as "arch ivlicht" were not read for "archivl".
            ("archivl", "archivlicht", Approximate),
            ("archivlicht", "archivlichtx", Approximate),
        ];
        for (old, new, want) in cases {
            assert_eq!(narrowing(old, new), want, "{old:?} -> {new:?}");
        }
        assert_eq!(
            narrowing(" Lea ", "LEAD"),
            Exact,
            "case and padding do not matter"
        );
    }

    #[test]
    fn answering_from_kept_rows_matches_sqlite_for_every_extension_that_claims_to() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        add_documents(&index, MIGRATION_DOCS);
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        // Needles typed one character at a time and a few that grow by a word.
        let mut words: Vec<String> = Vec::new();
        for (_, text, _) in MIGRATION_DOCS {
            for word in text.split(|c: char| !c.is_alphanumeric()) {
                if word.chars().count() >= 3 && !words.contains(&word.to_ascii_lowercase()) {
                    words.push(word.to_ascii_lowercase());
                }
            }
        }
        let mut needles: Vec<String> = Vec::new();
        for word in &words {
            let chars: Vec<char> = word.chars().collect();
            for length in 3..=chars.len() {
                needles.push(chars[..length].iter().collect());
            }
        }
        for pair in words.windows(2) {
            needles.push(format!("{} {}", pair[0], pair[1]));
            let head: String = pair[1].chars().take(3).collect();
            needles.push(format!("{} {}", pair[0], head));
        }
        needles.sort();
        needles.dedup();
        let mut compared = 0;
        let mut exact = 0;
        for old in &needles {
            let kept = rows_for(&index, &searcher, old);
            assert!(kept.complete, "the fixture is small");
            for new in &needles {
                let class = narrowing(old, new);
                if class == Narrowing::No {
                    continue;
                }
                let narrowed = rank_all(&index, &kept.rows, new);
                let sqlite = rank_all(&index, &rows_for(&index, &searcher, new).rows, new);
                compared += 1;
                if class == Narrowing::Exact {
                    exact += 1;
                    let describe = |m: &BTreeMap<String, SearchHit>| format!("{m:?}");
                    assert_eq!(describe(&narrowed), describe(&sqlite), "{old:?} -> {new:?}");
                } else {
                    assert!(
                        narrowed.keys().all(|id| sqlite.contains_key(id)),
                        "{old:?} -> {new:?} found more than SQLite"
                    );
                }
            }
        }
        assert!(
            compared > 100 && exact > 100,
            "{compared} pairs, {exact} exact"
        );
    }

    fn ranking_3000_rows() -> Vec<CachedRow> {
        let rows: Vec<CachedRow> = (0..3000)
            .map(|n| {
                let text = format!(
                    "message {n} about the archive of projects, error handling and session worktree notes {}",
                    "filler words to give the text some length ".repeat(20)
                );
                CachedRow {
                    id: n,
                    root: format!("r{n}"),
                    lower: text.to_ascii_lowercase(),
                    text,
                    created_ms: n,
                }
            })
            .collect();
        rows
    }

    const RANKING_3000_NEEDLES: [&str; 5] = [
        "archiv licht",
        "session worktree",
        "error handling",
        "opencode agentview",
        "lead",
    ];

    #[test]
    fn ranking_3000_rows_preserves_exact_phrase_maps_snippets_and_order() {
        let (_dir, index) = fixture();
        let rows = ranking_3000_rows();
        for needle in RANKING_3000_NEEDLES {
            let found = rank_all(&index, &rows, needle);
            // Independent oracle: only these two literal phrases occur in
            // this corpus. Every row must retain its exact snippet and time.
            let expected: BTreeMap<String, (u32, bool, i64, String)> = rows
                .iter()
                .filter_map(|row| {
                    if !matches!(needle, "session worktree" | "error handling") {
                        return None;
                    }
                    let start = row.text.find(needle).unwrap();
                    let snippet = row.text[start.saturating_sub(180)
                        ..(start + needle.len() + 180).min(row.text.len())]
                        .to_owned();
                    Some((
                        format!("opencode:host:{}", row.root),
                        (0, false, row.created_ms, snippet),
                    ))
                })
                .collect();
            let actual: BTreeMap<_, _> = found
                .iter()
                .map(|(id, hit)| {
                    (
                        id.clone(),
                        (
                            hit.distance,
                            hit.partial,
                            hit.created_ms,
                            hit.snippet.clone(),
                        ),
                    )
                })
                .collect();
            assert_eq!(actual, expected, "full rank/payload oracle for {needle:?}");
            let mut order: Vec<_> = found.iter().collect();
            order.sort_by_key(|(id, hit)| (hit.rank(), std::cmp::Reverse(hit.created_ms), *id));
            let expected_order: Vec<_> = if expected.is_empty() {
                Vec::new()
            } else {
                rows.iter()
                    .rev()
                    .map(|row| format!("opencode:host:{}", row.root))
                    .collect()
            };
            assert_eq!(
                order
                    .into_iter()
                    .map(|(id, _)| id.clone())
                    .collect::<Vec<_>>(),
                expected_order,
                "order oracle for {needle:?}"
            );
        }
    }

    #[test]
    #[ignore = "explicit timing benchmark; run alone in a controlled Cua performance job"]
    fn two_word_ranking_of_3000_kept_rows_is_cheap() {
        let (_dir, index) = fixture();
        let rows = ranking_3000_rows();
        for needle in RANKING_3000_NEEDLES {
            let started = Instant::now();
            let found = rank_all(&index, &rows, needle);
            let took = started.elapsed();
            eprintln!("{needle:?}: {} sessions in {took:?}", found.len());
            let limit = if cfg!(debug_assertions) {
                Duration::from_millis(150)
            } else {
                Duration::from_millis(5)
            };
            assert!(took < limit, "{needle:?} took {took:?}");
        }
    }

    #[test]
    fn interrupting_the_connection_ends_a_running_statement_at_once() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        for via_progress_flag in [false, true] {
            let flag = Arc::new(AtomicBool::new(false));
            let searcher = index.open_searcher(flag.clone()).unwrap();
            searcher
                .db
                .pragma_update(None, "mmap_size", 256_i64 * 1024 * 1024)
                .unwrap();
            let handle = searcher.interrupt_handle();
            let (running_tx, running_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let fallback = Arc::new(AtomicBool::new(false));
            let worker = {
                let stop = flag.clone();
                let fallback = fallback.clone();
                std::thread::spawn(move || {
                    let mut announced = false;
                    let mut polls = 0usize;
                    searcher.db.progress_handler(
                        500,
                        Some(move || {
                            if !announced {
                                announced = true;
                                running_tx.send(()).unwrap();
                                release_rx.recv_timeout(Duration::from_secs(30)).unwrap();
                            }
                            // A work-count backstop bounds a broken cancellation
                            // implementation, without turning a slow CI host into
                            // a failed latency benchmark.
                            polls += 1;
                            if polls > 10_000 {
                                fallback.store(true, Ordering::SeqCst);
                                return true;
                            }
                            stop.load(Ordering::SeqCst)
                        }),
                    );
                    let outcome = searcher.db.query_row(
                        "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM c WHERE x < 2000000000) SELECT count(*) FROM c",
                        [], |row| row.get::<_, i64>(0),
                    );
                    searcher.db.progress_handler(0, None::<fn() -> bool>);
                    let reused: i64 = searcher
                        .db
                        .query_row("SELECT 42", [], |r| r.get(0))
                        .unwrap();
                    (outcome, reused)
                })
            };
            // The callback runs inside sqlite3_step. Cancellation cannot race
            // ahead of the statement starting, regardless of host scheduling.
            running_rx.recv_timeout(Duration::from_secs(30)).unwrap();
            if via_progress_flag {
                flag.store(true, Ordering::SeqCst);
            } else {
                handle.interrupt();
            }
            release_tx.send(()).unwrap();
            let (outcome, reused) = worker.join().unwrap();
            assert_eq!(
                outcome.unwrap_err().sqlite_error_code(),
                Some(rusqlite::ErrorCode::OperationInterrupted)
            );
            assert!(
                !fallback.load(Ordering::SeqCst),
                "the requested cancellation, not the safety backstop, ended the statement"
            );
            assert_eq!(reused, 42, "the connection remains usable");
        }
        // Real interrupt latency is measured in the ignored real-data worker
        // benchmark and Cua. This unit test verifies the cancellation sequence.
    }

    #[test]
    fn typing_a_search_with_the_worker_ends_at_the_old_indexs_answer_even_for_short_words() {
        let (dir, mut index) = fixture();
        let legacy = dir.path().join("old.db");
        legacy_file(&legacy, MIGRATION_DOCS);
        {
            // A short word in far more sessions than any early cut would keep.
            let db = Connection::open(&legacy).unwrap();
            for n in 0..1200 {
                db.execute(
                    "INSERT INTO documents(id,source,root,text,message_id,created_ms,role) VALUES (?1,?2,?2,'lead item and the rest',NULL,?3,'user')",
                    params![5000 + n, format!("lead{n:04}"), 100 + n],
                )
                .unwrap();
            }
        }
        index.legacy = Some(legacy.clone());
        index.path = dir.path().join("v2.db");
        let old_searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let old_answers: Vec<String> = MIGRATION_NEEDLES
            .iter()
            .chain(["lea", "lead", "the", "err", "arch"].iter())
            .map(|needle| {
                format!(
                    "{:?}",
                    index
                        .search_on(&old_searcher, needle, &|| false)
                        .unwrap()
                        .unwrap()
                )
            })
            .collect();
        assert!(refresh(&index));
        let mut search = crate::picker_search::PickerSearch::start();
        for (needle, old) in MIGRATION_NEEDLES
            .iter()
            .chain(["lea", "lead", "the", "err", "arch"].iter())
            .zip(&old_answers)
        {
            // Type it a character at a time, pausing at the end.
            let chars: Vec<char> = needle.chars().collect();
            for length in 1..=chars.len() {
                let typed: String = chars[..length].iter().collect();
                if typed.trim().chars().count() >= 3 {
                    search.request(&typed, std::slice::from_ref(&index));
                }
            }
            let deadline = Instant::now() + Duration::from_secs(30);
            let done = loop {
                let answers = search.poll();
                for answer in &answers {
                    assert!(
                        answer.error.is_none(),
                        "provider failed for {needle:?}: {:?}",
                        answer.error
                    );
                }
                if let Some(done) = answers.into_iter().find(|done| done.complete) {
                    break done;
                }
                assert!(
                    Instant::now() < deadline,
                    "no explicit complete answer for {needle:?}"
                );
                std::thread::sleep(Duration::from_millis(1));
            };
            assert_eq!(&format!("{:?}", done.matches), old, "needle {needle:?}");
        }
        assert_eq!(
            index.search("lead").unwrap().len(),
            1200 + 2,
            "plus two older sessions with the word"
        );
    }

    #[test]
    fn worker_update_keeps_readiness_with_its_resolved_legacy_or_current_file() {
        let (dir, index) = fixture();
        let legacy = dir.path().join("worker-legacy.db");
        legacy_file(&legacy, &[]);
        let index = HistoryIndex {
            path: dir.path().join("worker-current.db"),
            legacy: Some(legacy.clone()),
            ..index
        };
        let fingerprint = index.fingerprint();
        let db = Connection::open(&index.path).unwrap();
        let previous = index.update_from(&fingerprint);
        assert_eq!(previous.state.path, legacy);
        assert!(previous.state.ready && !previous.state.v2);

        let current = index.fingerprint();
        assert_ne!(current, fingerprint);
        assert_eq!(current.state.path, index.path);
        assert!(current.state.v2 && !current.state.ready);
        drop(db);
    }

    #[test]
    fn fingerprint_detects_reused_ids_and_only_committed_changes() {
        let (_dir, index) = fixture();
        let source = Connection::open(&index.source).unwrap();
        source
            .execute("DELETE FROM session WHERE id='child'", [])
            .unwrap();
        refresh(&index);
        let before = index.fingerprint();
        let ids = |db: &Connection| {
            db.query_row("SELECT count(*), max(id) FROM documents", [], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
            })
            .unwrap()
        };
        let mut db = Connection::open(index.path()).unwrap();
        let original_ids = ids(&db);
        source
            .execute(
                "UPDATE part SET data=?1 WHERE id='p1'",
                [r#"{"type":"text","text":"replacement text"}"#],
            )
            .unwrap();
        source
            .execute(
                "UPDATE event_sequence SET seq=2 WHERE aggregate_id='ses_chat'",
                [],
            )
            .unwrap();
        make_due(&index);
        assert!(refresh(&index));
        assert_eq!(ids(&db), original_ids, "SQLite reused the IDs");
        let committed = index.fingerprint();
        assert_ne!(
            committed, before,
            "changed text must notify the worker's readers"
        );
        let tx = db.transaction().unwrap();
        tx.execute("UPDATE documents SET text='uncommitted'", [])
            .unwrap();
        assert_eq!(
            index.fingerprint(),
            committed,
            "uncommitted changes stay invisible"
        );
        tx.rollback().unwrap();
        assert_eq!(index.fingerprint(), committed);
    }

    #[test]
    fn legacy_unicode_partial_coverage_and_phrase_survive_migration_fallback() {
        for migrating in [false, true] {
            let (dir, mut index) = fixture();
            let legacy = dir.path().join("legacy.db");
            {
                let db = Connection::open(&legacy).unwrap();
                db.execute_batch(LEGACY_SCHEMA).unwrap();
                db.execute_batch(
                    "INSERT INTO meta VALUES ('refreshed',1);
                    INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES
                    ('mixed','mixed','pricing support','ascii',30,'user'),
                    ('mixed','mixed','PRICING ÖFFENTLICHES ÜBERWEISUNG','unicode',10,'assistant'),
                    ('other','other','pricing support öffentliches überweisung','other-root',40,'user'),
                    ('phrase','phrase','ÖFFENTLICHES PRICING','exact',10,'user'),
                    ('phrase','phrase','PRICING ÖFFENTLICHES','reversed',20,'assistant');",
                )
                .unwrap();
            }
            if migrating {
                index.legacy = Some(legacy.clone());
                index.path = dir.path().join("building-v2.db");
                // An unpublished migration file must not replace legacy reads.
                let building = Connection::open(sidecar(&index.path, ".tmp")).unwrap();
                building.execute_batch(LEGACY_SCHEMA).unwrap();
                assert!(!index.uses_v2());
            } else {
                index.path = legacy.clone();
            }
            assert_eq!(index.path(), legacy);
            let before = std::fs::read(&legacy).unwrap();
            for query in [
                "pricing support öffentliches überweisung",
                "PRICING SUPPORT ÖFFENTLICHES ÜBERWEISUNG",
            ] {
                let words = query
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                for recent in [false, true] {
                    let found = index.matching_messages("mixed", &words, recent, 1).unwrap();
                    assert_eq!(found.len(), 1);
                    assert_eq!(
                        found[0].matched.id, "unicode",
                        "migrating={migrating} recent={recent} query={query}"
                    );
                }
            }
            // Equal coverage: best mode honors a capitalized Unicode phrase,
            // whereas recent mode still chooses the newest matching message.
            for query in ["öffentliches pricing", "ÖFFENTLICHES PRICING"] {
                let words = query
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                for (recent, expected) in [(false, "exact"), (true, "reversed")] {
                    let found = index
                        .matching_messages("phrase", &words, recent, 1)
                        .unwrap();
                    assert_eq!(
                        found[0].matched.id, expected,
                        "migrating={migrating} recent={recent} query={query}"
                    );
                }
            }
            assert_eq!(std::fs::read(&legacy).unwrap(), before, "read-only lookup");
        }
    }

    #[test]
    fn unicode_message_lookup_matches_both_schemas_without_global_scanning() {
        for legacy in [true, false] {
            let (dir, mut index) = fixture();
            if legacy {
                index.path = dir.path().join("legacy.db");
                Connection::open(index.path())
                    .unwrap()
                    .execute_batch(LEGACY_SCHEMA)
                    .unwrap();
            } else {
                refresh(&index);
            }
            let db = Connection::open(index.path()).unwrap();
            db.execute_batch(
                "CREATE INDEX IF NOT EXISTS documents_root ON documents(root);
                INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES
                ('unicode','unicode','Öffentliches pricing','exact',1,'user'),
                ('unicode','unicode','pricing with öffentliches notes','recent',2,'assistant'),
                ('elsewhere','elsewhere','öffentliches pricing','other-session',3,'user');",
            )
            .unwrap();
            for words in [vec!["öffentliches".into()], vec!["ÖFFENTLICHES".into()]] {
                let found = index
                    .matching_messages("opencode:host:unicode", &words, false, 8)
                    .unwrap();
                assert_eq!(found.len(), 2, "legacy={legacy}");
                assert!(found.iter().all(|m| m.source_session_id == "unicode"));
            }
            let phrase = vec!["öffentliches".into(), "pricing".into()];
            let best = index
                .matching_messages("unicode", &phrase, false, 8)
                .unwrap();
            assert_eq!(best[0].matched.id, "exact", "phrase first; legacy={legacy}");
            let newest = index
                .matching_messages("unicode", &phrase, true, 8)
                .unwrap();
            assert_eq!(
                newest[0].matched.id, "recent",
                "recent first; legacy={legacy}"
            );
        }
    }

    #[test]
    fn catalog_generation_notifies_metadata_only_commits_but_not_rollbacks() {
        let (_dir, index) = file_fixture(crate::file_history::FileProvider::Claude);
        refresh(&index);
        let mut db = Connection::open(index.path()).unwrap();
        db.execute(
            "INSERT INTO file_catalog VALUES('one','one','Old name','/work',1)",
            [],
        )
        .unwrap();
        let before = index.fingerprint();
        let tx = db.transaction().unwrap();
        tx.execute("UPDATE file_catalog SET name='Rolled back'", [])
            .unwrap();
        assert_eq!(index.fingerprint(), before);
        tx.rollback().unwrap();
        assert_eq!(index.fingerprint(), before);
        db.execute("UPDATE file_catalog SET name='New name'", [])
            .unwrap();
        let after = index.fingerprint();
        assert_eq!(before.content_generation, after.content_generation);
        assert_ne!(
            before, after,
            "metadata-only updates must reach the catalog worker"
        );
        assert_eq!(after.catalog_generation, before.catalog_generation + 1);
    }

    #[test]
    fn generation_protocol_upgrades_a_recent_index_and_migrates_the_counter() {
        let (dir, index) = fixture();
        refresh(&index);
        let db = Connection::open(index.path()).unwrap();
        db.execute_batch(
            "DROP TRIGGER documents_generation_ai; DROP TRIGGER documents_generation_ad;
            DROP TRIGGER documents_generation_au; DELETE FROM meta WHERE key='content_generation';",
        )
        .unwrap();
        assert!(
            !refresh(&index),
            "a recent timestamp still avoids parsing provider history"
        );
        add_documents(&index, &[("upgrade", "new text", 9)]);
        assert!(
            index.fingerprint().content_generation > 0,
            "upgrade committed even though no refresh was due"
        );
        let legacy = dir.path().join("old-counter.db");
        legacy_file(&legacy, &[]);
        Connection::open(&legacy)
            .unwrap()
            .execute("INSERT INTO meta VALUES('content_generation',999)", [])
            .unwrap();
        let migrated = HistoryIndex {
            path: dir.path().join("new-counter.db"),
            legacy: Some(legacy),
            ..index
        };
        assert!(refresh(&migrated));
        assert_eq!(migrated.fingerprint().content_generation, 1000);
    }

    #[test]
    fn the_fingerprint_changes_only_when_searches_would_see_something_new() {
        let (_dir, index) = fixture();
        let empty = index.fingerprint();
        assert!(!empty.state.ready);
        assert!(refresh(&index));
        let first = index.fingerprint();
        assert!(first.state.ready && first != empty);
        // A refresh that finds nothing new announces nothing.
        make_due(&index);
        assert!(refresh(&index));
        assert_eq!(index.fingerprint(), first);
        add_documents(&index, &[("ses_new", "something new", 9)]);
        assert_ne!(index.fingerprint(), first);
    }

    #[test]
    fn migration_copy_seeks_to_each_batch_instead_of_rescanning_history() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(TABLES).unwrap();
        let mut stmt = db
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM documents
            WHERE id>=COALESCE(?1,-9223372036854775808) AND (?1 IS NULL OR id!=?1)
            ORDER BY id LIMIT ?2",
            )
            .unwrap();
        let plan: Vec<String> = stmt
            .query_map(params![500i64, 64i64], |r| r.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter()
                .any(|line| line.contains("SEARCH") && line.contains("INTEGER PRIMARY KEY")),
            "{plan:?}"
        );
    }

    #[test]
    fn migration_yields_to_search_and_resumes_after_quiet() {
        // Build the fixture before starting the activity interval. Slow disk
        // or fixture setup on Windows must not consume an assumed pause TTL.
        let (_dir, index) = fixture();
        refresh(&index);
        let gate = Arc::new(SearchActivity::default());
        let cancelled = Arc::new(AtomicBool::new(false));
        let (paused_tx, paused_rx) = std::sync::mpsc::channel();
        let (finished_tx, finished_rx) = std::sync::mpsc::channel();
        *gate.2.lock().unwrap() = Some(paused_tx);
        // Model an in-flight search, which must keep migration paused even
        // after the most recent key's quiet interval would have expired.
        gate.1.store(1, Ordering::SeqCst);
        gate.note();
        let worker = {
            let (gate, cancelled) = (gate.clone(), cancelled.clone());
            std::thread::spawn(move || {
                let admitted = gate.wait(&cancelled, Duration::from_secs(2));
                finished_tx.send(admitted).unwrap();
            })
        };
        paused_rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert_eq!(
            finished_rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty)
        );
        assert!(!index.search("upload").unwrap().is_empty());
        assert_eq!(
            finished_rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Empty),
            "migration stays paused throughout the search"
        );
        // Explicitly advance the test's last-key timestamp past quiet, then
        // release the in-flight search. No sleep assumes the worker ran.
        *gate.0.lock().unwrap() = Some(Instant::now() - Duration::from_secs(3));
        gate.1.store(0, Ordering::SeqCst);
        assert!(
            finished_rx.recv_timeout(Duration::from_secs(30)).unwrap(),
            "migration resumes after quiet"
        );
        worker.join().unwrap();
        assert_eq!(migration_batch_size(64, Duration::from_millis(80)), 32);
        assert_eq!(migration_batch_size(64, Duration::from_millis(5)), 128);
    }

    #[test]
    fn migration_builds_v2_from_the_old_index_with_identical_results() {
        let (dir, mut index) = fixture();
        let legacy = dir.path().join("old.db");
        legacy_file(&legacy, MIGRATION_DOCS);
        index.legacy = Some(legacy.clone());
        index.path = dir.path().join("v2.db");
        // Until v2 exists, searches read the old file.
        assert_eq!(index.path(), legacy);
        assert!(!index.uses_v2());
        let old_searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        assert!(!old_searcher.is_v2());
        let old_answers: Vec<_> = MIGRATION_NEEDLES
            .iter()
            .map(|needle| {
                format!(
                    "{:?}",
                    index.search_on(&old_searcher, needle, &|| false).unwrap()
                )
            })
            .collect();
        let old_documents: Vec<(i64, String, String)> = Connection::open(&legacy)
            .unwrap()
            .prepare("SELECT id, root, text FROM documents ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let old_bytes = std::fs::read(&legacy).unwrap();
        // A leftover of a build that died is thrown away.
        std::fs::write(sidecar(&index.path, ".tmp"), b"half a database").unwrap();

        assert!(refresh(&index), "the migration finished");

        assert!(index.path.exists() && index.uses_v2());
        assert!(!sidecar(&index.path, ".tmp").exists());
        assert_eq!(index.path(), index.path.as_path());
        assert!(
            index.legacy_file().is_some(),
            "the old file is left for the user to delete"
        );
        assert_eq!(
            std::fs::read(&legacy).unwrap(),
            old_bytes,
            "the old file is never written"
        );
        let new_documents: Vec<(i64, String, String)> = Connection::open(index.path())
            .unwrap()
            .prepare("SELECT id, root, text FROM documents ORDER BY id")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            new_documents, old_documents,
            "same documents under the same ids"
        );
        let db = Connection::open(index.path()).unwrap();
        let mode: String = db
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        assert_eq!(mode, "wal");
        assert_eq!(fts_segments(&db), 1, "optimized");
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        assert!(searcher.is_v2());
        for (needle, old) in MIGRATION_NEEDLES.iter().zip(&old_answers) {
            let new = format!(
                "{:?}",
                index.search_on(&searcher, needle, &|| false).unwrap()
            );
            assert_eq!(&new, old, "needle {needle:?}");
        }
        // The incremental refresh resumes from the copied sessions: nothing
        // is reindexed, so a source that no longer parses is not read.
        Connection::open(&index.source)
            .unwrap()
            .execute("UPDATE part SET data='not json' WHERE id='p1'", [])
            .unwrap();
        make_due(&index);
        assert!(refresh(&index));
        assert_eq!(index.search("child conversation").unwrap().len(), 1);
        assert_eq!(index.search("flaky Upload").unwrap().len(), 1);
        // Sessions the source does not have are dropped, as before.
        assert!(index.search("archivlicht").unwrap().is_empty());
        // And the index keeps taking changes: new text is searchable at once.
        Connection::open(&index.source)
            .unwrap()
            .execute(
                "INSERT INTO part(id, session_id, time_created, data) VALUES ('p9','child',9,'{\"type\":\"text\",\"text\":\"freshly typed words\"}')",
                [],
            )
            .unwrap();
        Connection::open(&index.source)
            .unwrap()
            .execute(
                "UPDATE event_sequence SET seq=2 WHERE aggregate_id='child'",
                [],
            )
            .unwrap();
        make_due(&index);
        assert!(refresh(&index));
        assert_eq!(index.search("freshly typed").unwrap().len(), 1);
    }

    #[test]
    fn migration_that_cannot_read_the_old_file_indexes_from_scratch() {
        let (dir, mut index) = fixture();
        let legacy = dir.path().join("old.db");
        std::fs::write(&legacy, b"this is not a database").unwrap();
        index.legacy = Some(legacy);
        index.path = dir.path().join("v2.db");
        assert!(refresh(&index));
        assert!(!sidecar(&index.path, ".tmp").exists());
        assert_eq!(index.search("flaky Upload").unwrap().len(), 1);
    }

    #[test]
    fn failed_migration_keeps_searchable_legacy_until_a_retry_publishes_v2() {
        let (dir, mut index) = fixture();
        let legacy = dir.path().join("old.db");
        legacy_file(&legacy, MIGRATION_DOCS);
        index.legacy = Some(legacy.clone());
        index.path = dir.path().join("v2.db");
        let tmp = sidecar(&index.path, ".tmp");
        let answer = || format!("{:?}", index.search("archivlicht").unwrap());
        let expected = answer();
        assert_eq!(index.search("archivlicht").unwrap().len(), 4);

        // Fault the disposable legacy fixture's metadata copy after its
        // documents have been copied into .tmp. History remains searchable.
        let legacy_writer = Connection::open(&legacy).unwrap();
        legacy_writer
            .execute_batch("ALTER TABLE sessions RENAME TO held_sessions")
            .unwrap();
        let legacy_bytes = std::fs::read(&legacy).unwrap();
        let err = index.refresh(Arc::new(AtomicBool::new(false))).unwrap_err();
        assert!(format!("{err:#}").contains("old.sessions"), "{err:#}");
        for suffix in ["", "-wal", "-shm", "-journal"] {
            assert!(!sidecar(&index.path, suffix).exists());
            assert!(!sidecar(&tmp, suffix).exists());
        }
        assert_eq!(std::fs::read(&legacy).unwrap(), legacy_bytes);
        assert!(!index.uses_v2());
        assert_eq!(index.path(), legacy);
        assert_eq!(answer(), expected);

        legacy_writer
            .execute_batch("ALTER TABLE held_sessions RENAME TO sessions")
            .unwrap();
        drop(legacy_writer);
        assert!(refresh(&index));
        assert!(index.uses_v2());
        assert_eq!(index.path(), index.path.as_path());
        assert!(!tmp.exists());
        assert_eq!(answer(), expected);
    }

    #[test]
    fn a_cancelled_migration_leaves_the_old_index_and_no_partial_file() {
        let (dir, mut index) = fixture();
        let legacy = dir.path().join("old.db");
        legacy_file(&legacy, MIGRATION_DOCS);
        index.legacy = Some(legacy.clone());
        index.path = dir.path().join("v2.db");
        let cancelled = Arc::new(AtomicBool::new(true));
        assert!(!index.refresh(cancelled.clone()).unwrap());
        assert!(!index.path.exists());
        assert!(!sidecar(&index.path, ".tmp").exists());
        // Cancelled partway through the build, not before it.
        let tmp = sidecar(&index.path, ".tmp");
        let result = index.build_from_legacy(&legacy, &tmp, &cancelled);
        remove_database(&tmp);
        assert!(matches!(result, Err(_) | Ok(false)));
        assert!(!index.path.exists());
        assert_eq!(index.path(), legacy);
        assert_eq!(index.search("archivlicht").unwrap().len(), 4);
    }

    #[test]
    fn another_dashboards_migration_lease_stops_a_second_build() {
        let (dir, mut index) = fixture();
        let legacy = dir.path().join("old.db");
        legacy_file(&legacy, MIGRATION_DOCS);
        index.legacy = Some(legacy.clone());
        index.path = dir.path().join("v2.db");
        let mut lease =
            Connection::open(index.path.with_file_name("history-refresh-lock.db")).unwrap();
        let _writer = lease
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        assert!(!refresh(&index));
        assert!(!index.path.exists() && !sidecar(&index.path, ".tmp").exists());
        assert_eq!(index.search("archivlicht").unwrap().len(), 4);
    }

    #[test]
    fn file_history_indices_migrate_too() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("claude-history-search-0123.db");
        {
            let db = Connection::open(&legacy).unwrap();
            db.execute_batch(LEGACY_SCHEMA).unwrap();
            db.execute_batch(
                "CREATE TABLE file_catalog (source TEXT PRIMARY KEY, id TEXT NOT NULL, name TEXT NOT NULL, cwd TEXT NOT NULL, updated_ms INTEGER NOT NULL);
                 INSERT INTO file_catalog VALUES ('/h/a.jsonl','abc','A name','/work',5);
                 INSERT INTO sessions VALUES ('/h/a.jsonl','10:20','claude:host:abc');
                 INSERT INTO documents(id,source,root,text) VALUES (3,'/h/a.jsonl','claude:host:abc','file based transcript text');
                 INSERT INTO meta VALUES ('refreshed', 1);",
            )
            .unwrap();
        }
        let index = HistoryIndex {
            source: dir.path().join("home"),
            path: dir.path().join("claude-history-search-v2-0123.db"),
            legacy: Some(legacy),
            provider: Some(crate::file_history::FileProvider::Claude),
        };
        assert_eq!(index.file_sessions().unwrap().len(), 1);
        std::fs::create_dir_all(&index.source).unwrap();
        assert!(refresh(&index));
        assert!(index.uses_v2());
        let sessions = index.file_sessions().unwrap();
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].id, "claude:host:abc");
        assert!(index
            .search("transcript text")
            .unwrap()
            .contains_key("claude:host:abc"));
    }

    #[test]
    fn maintenance_merges_the_many_small_segments_a_busy_index_collects() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        let db = Connection::open(index.path()).unwrap();
        db.execute_batch(
            "INSERT INTO messages_fts(messages_fts, rank) VALUES('automerge', 0);
             INSERT INTO messages_fts(messages_fts, rank) VALUES('crisismerge', 1000);",
        )
        .unwrap();
        for n in 0..120 {
            db.execute(
                "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,?2,NULL,?3,'user')",
                params![format!("r{n}"), format!("segment filler number {n} marker"), n],
            )
            .unwrap();
        }
        let before = fts_segments(&db);
        assert!(before > 60, "{before}");
        let started = Instant::now();
        maintain_fts(&db, false);
        let step = started.elapsed();
        let merged = fts_segments(&db);
        assert!(merged < before, "{merged} < {before}");
        assert!(step < Duration::from_millis(500), "{step:?}");
        maintain_fts(&db, true);
        assert_eq!(fts_segments(&db), 1);
        assert_eq!(index.search("filler number 7 marker").unwrap().len(), 120);
        assert_eq!(index.search("filler number 7 marker").unwrap().len(), 120);
    }

    #[test]
    fn matching_messages_reads_literal_words_from_the_v2_index() {
        let (_dir, index) = fixture();
        assert!(refresh(&index));
        let db = Connection::open(index.path()).unwrap();
        db.execute(
            "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES ('ses_x','ses_x','budget 100% done in snake_case','mx',5,'user')",
            [],
        )
        .unwrap();
        let hit = |words: &[&str]| {
            index
                .matching_messages(
                    "opencode:host:ses_x",
                    &words.iter().map(|w| w.to_string()).collect::<Vec<_>>(),
                    false,
                    3,
                )
                .unwrap()
                .len()
        };
        assert_eq!(hit(&["100%", "snake_case"]), 1);
        assert_eq!(hit(&["100%", "zzzz"]), 1, "any word fills the rest");
        assert_eq!(hit(&["10_%"]), 0, "wildcards are literal");
        assert_eq!(hit(&["Snake_Case"]), 1);
    }

    #[test]
    #[ignore = "real-data picker benchmark on a COPY of an old-schema index; set AGENTVIEW_PICKER_BENCH_OLD_DB"]
    fn real_picker_index_benchmark() {
        let old = PathBuf::from(std::env::var_os("AGENTVIEW_PICKER_BENCH_OLD_DB").unwrap());
        assert!(
            !old.to_string_lossy().contains("/.local/state/agentview"),
            "benchmark a copy, never the live index"
        );
        let dir = tempfile::tempdir().unwrap();
        let index = HistoryIndex {
            source: dir.path().join("no-source.db"),
            path: dir.path().join("v2.db"),
            legacy: Some(old.clone()),
            provider: None,
        };
        let queries = [
            "lea",
            "lead",
            "err",
            "error",
            "the",
            "arch",
            "archiv",
            "archivlicht",
            "archiv licht",
            "kepler",
            "session",
            "opencode agentview",
        ];
        let time = |label: &str, index: &HistoryIndex, searcher: &Searcher| {
            for needle in queries {
                let mut line = format!("{label:>7} {needle:<20}");
                for round in 0..3 {
                    let started = Instant::now();
                    let mut first = None;
                    let found = index
                        .search_progressive(searcher, needle, &|| false, &mut |_| {
                            first = Some(started.elapsed());
                        })
                        .unwrap()
                        .unwrap();
                    let total = started.elapsed();
                    line.push_str(&format!(
                        " | r{round} stage1 {:>7.2?} final {:>8.2?} ({} sessions)",
                        first.unwrap_or(total),
                        total,
                        found.len()
                    ));
                }
                println!("{line}");
            }
        };
        let flag = Arc::new(AtomicBool::new(false));
        let searcher = index.open_searcher(flag.clone()).unwrap();
        assert!(
            !searcher.is_v2(),
            "the benchmark input must be an old-schema index"
        );
        let old_bytes = std::fs::metadata(&old).unwrap().len();
        println!("old index: {} MB", old_bytes / 1_000_000);
        time("old", &index, &searcher);
        drop(searcher);
        let started = Instant::now();
        let finished = index.refresh(flag.clone()).unwrap();
        println!(
            "migration: {:?}, finished={finished}, v2 index {} MB",
            started.elapsed(),
            std::fs::metadata(&index.path).map_or(0, |meta| meta.len() / 1_000_000)
        );
        assert!(finished && index.uses_v2());
        let searcher = index.open_searcher(flag).unwrap();
        time("v2", &index, &searcher);
        let started = Instant::now();
        let db = Connection::open(index.path()).unwrap();
        let before = fts_segments(&db);
        maintain_fts(&db, false);
        println!(
            "merge step {:?}: segments {before} -> {}",
            started.elapsed(),
            fts_segments(&db)
        );
    }

    #[test]
    #[ignore = "real v2 index COPY: what the typo lookup adds for each needle; set AGENTVIEW_PICKER_BENCH_V2_DB and AGENTVIEW_PICKER_BENCH_EXTRA (comma separated)"]
    fn real_typo_lookup_added_sessions() {
        let path = PathBuf::from(std::env::var_os("AGENTVIEW_PICKER_BENCH_V2_DB").unwrap());
        assert!(
            !path.to_string_lossy().contains("/.local/state/agentview"),
            "use a copy, never the live index"
        );
        let index = HistoryIndex::for_test_file(path);
        let searcher = index
            .open_searcher(Arc::new(AtomicBool::new(false)))
            .unwrap();
        let needles = std::env::var("AGENTVIEW_PICKER_BENCH_EXTRA").unwrap_or_default();
        for needle in needles.split(',').filter(|needle| !needle.is_empty()) {
            let found = index
                .search_on(&searcher, needle, &|| false)
                .unwrap()
                .unwrap();
            let lookup = HistoryIndex::typo_lookup(&found, needle);
            let mut after = found.clone();
            if let Some(lookup) = lookup {
                assert!(index
                    .typo_rescue(&searcher, needle, lookup, 3000, &|| false, &mut after)
                    .unwrap());
            }
            println!(
                "{needle:?}: exact {} -> {} sessions, {lookup:?}",
                found.len(),
                after.len()
            );
            for (id, hit) in after.iter().filter(|(id, _)| !found.contains_key(*id)) {
                println!(
                    "    + {id} d={} {:?}",
                    hit.distance,
                    hit.snippet
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(140)
                        .collect::<String>()
                );
            }
        }
    }

    #[test]
    #[ignore = "real old-schema index: the typo lookup before, during and after its migration; set AGENTVIEW_PICKER_BENCH_OLD_DB to a COPY"]
    fn real_legacy_typo_lookup_before_during_and_after_migration() {
        let old = PathBuf::from(std::env::var_os("AGENTVIEW_PICKER_BENCH_OLD_DB").unwrap());
        assert!(
            !old.to_string_lossy().contains("/.local/state/agentview"),
            "use a copy, never the live index"
        );
        let dir = tempfile::tempdir().unwrap();
        let index = HistoryIndex {
            source: dir.path().join("no-source.db"),
            path: dir.path().join("v2.db"),
            legacy: Some(old),
            provider: None,
        };
        let needles = [
            "archivlicht",
            "archivlicth",
            "archiv licth",
            "opencode agentview picker",
            "slack thread review",
            "recieve the message",
            "kubernets",
            "session worktree",
            "slack thr",
            "slak thread",
        ];
        let answer = |searcher: &Searcher, needle: &str| {
            let started = Instant::now();
            let mut found = index
                .search_on(searcher, needle, &|| false)
                .unwrap()
                .unwrap();
            let exact = found.len();
            let lookup = HistoryIndex::typo_lookup(&found, needle);
            if let Some(lookup) = lookup {
                assert!(index
                    .typo_rescue(searcher, needle, lookup, 3000, &|| false, &mut found)
                    .unwrap());
            }
            (
                found.into_keys().collect::<BTreeSet<_>>(),
                exact,
                lookup,
                started.elapsed(),
            )
        };
        let flag = Arc::new(AtomicBool::new(false));
        let searcher = index.open_searcher(flag.clone()).unwrap();
        assert!(!searcher.is_v2(), "the input must be an old-schema index");
        let mut before = Vec::new();
        for needle in needles {
            let (ids, exact, lookup, took) = answer(&searcher, needle);
            println!(
                "legacy  {needle:<26} exact {exact:>4} -> {:>4} sessions, lookup {lookup:?}, {took:.2?}",
                ids.len()
            );
            before.push(ids);
        }
        let migrator = {
            let index = index.clone();
            let flag = flag.clone();
            std::thread::spawn(move || index.refresh(flag).unwrap())
        };
        let (mut rounds, mut slowest) = (0, Duration::ZERO);
        while !migrator.is_finished() {
            for (needle, expected) in needles.iter().zip(&before) {
                let (ids, _, _, took) = answer(&searcher, needle);
                assert_eq!(
                    &ids, expected,
                    "{needle}: the old index keeps answering the same during migration"
                );
                slowest = slowest.max(took);
            }
            rounds += 1;
        }
        println!("during migration: {rounds} rounds of every needle, slowest answer {slowest:.2?}");
        assert!(migrator.join().unwrap() && index.uses_v2());
        drop(searcher);
        let searcher = index.open_searcher(flag).unwrap();
        assert!(searcher.is_v2());
        for (needle, expected) in needles.iter().zip(&before) {
            let (ids, exact, lookup, took) = answer(&searcher, needle);
            println!(
                "v2      {needle:<26} exact {exact:>4} -> {:>4} sessions, lookup {lookup:?}, {took:.2?}",
                ids.len()
            );
            assert_eq!(&ids, expected, "{needle}: v2 answers as the old index did");
        }
    }

    #[test]
    #[ignore = "read-only real history benchmark into a temp index; set AGENTVIEW_INDEX_SOURCE and AGENTVIEW_INDEX_SECONDS"]
    fn real_history_backfill_throughput() {
        lower_worker_priority();
        let source = PathBuf::from(std::env::var_os("AGENTVIEW_INDEX_SOURCE").unwrap());
        let seconds: u64 = std::env::var("AGENTVIEW_INDEX_SECONDS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(60);
        let dir = tempfile::tempdir().unwrap();
        let index = HistoryIndex {
            source,
            path: dir.path().join("index.db"),
            legacy: None,
            provider: None,
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = cancelled.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(seconds));
            stop.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        let result = index.refresh(cancelled);
        let db = Connection::open(&index.path).unwrap();
        let (sessions, documents, chars): (i64, i64, i64) = (
            db.query_row("SELECT count(*) FROM sessions WHERE updated!=''", [], |r| {
                r.get(0)
            })
            .unwrap(),
            db.query_row("SELECT count(*) FROM documents", [], |r| r.get(0))
                .unwrap(),
            db.query_row(
                "SELECT COALESCE(sum(length(text)),0) FROM documents",
                [],
                |r| r.get(0),
            )
            .unwrap(),
        );
        let size = std::fs::metadata(&index.path).unwrap().len()
            + std::fs::metadata(index.path.with_extension("db-wal"))
                .map(|m| m.len())
                .unwrap_or(0);
        println!(
            "after {:?}: result_ok={} sessions={sessions} documents={documents} text_chars={chars} index_bytes={size}",
            start.elapsed(),
            result.is_ok()
        );
        for query in ["Testphase", "brokerage", "Taurat"] {
            println!("{query}: {:?}", index.search(query).map(|m| m.len()));
        }
    }

    #[test]
    #[ignore = "read-only search timing on an existing index; set AGENTVIEW_INDEX_DB"]
    fn real_history_search_timing() {
        let path = PathBuf::from(std::env::var_os("AGENTVIEW_INDEX_DB").unwrap());
        let index = HistoryIndex {
            source: path.clone(),
            path,
            legacy: None,
            provider: None,
        };
        for query in [
            "archive licht",
            "archive lich",
            "archivlicht",
            "lead",
            "the",
            "error",
            "flaky test",
        ]
        .into_iter()
        .map(String::from)
        .chain(
            std::env::var("AGENTVIEW_EXTRA_QUERIES")
                .unwrap_or_default()
                .split(',')
                .filter(|query| !query.is_empty())
                .map(String::from),
        ) {
            let query = query.as_str();
            for round in 0..2 {
                let start = Instant::now();
                let found = index.search(query).unwrap();
                let mut top: Vec<_> = found.iter().collect();
                top.sort_by_key(|(_, hit)| (hit.rank(), std::cmp::Reverse(hit.created_ms)));
                println!(
                    "{query:?} round {round}: {:?}, {} sessions, first {:?}",
                    start.elapsed(),
                    found.len(),
                    top.iter()
                        .take(4)
                        .map(|(_, hit)| (
                            hit.distance,
                            hit.partial,
                            hit.snippet
                                .chars()
                                .filter(|c| !c.is_control())
                                .take(90)
                                .collect::<String>()
                        ))
                        .collect::<Vec<_>>()
                );
            }
        }
    }

    #[test]
    #[ignore = "read-only real history benchmark; set AGENTVIEW_INDEX_SOURCE"]
    fn real_history_index_benchmark() {
        lower_worker_priority();
        let source = PathBuf::from(std::env::var_os("AGENTVIEW_INDEX_SOURCE").unwrap());
        let index = HistoryIndex::for_source(source).unwrap();
        if index.is_ready() {
            make_due(&index);
        }
        let start = std::time::Instant::now();
        let changed = refresh(&index);
        println!(
            "refresh: {:?}, changed={changed}, index={}",
            start.elapsed(),
            index.path.display()
        );
        for query in ["lead", "understand", "flaky test", "upload", "opencode"] {
            let start = std::time::Instant::now();
            let matches = index.search(query).unwrap();
            println!(
                "{query:?}: {:?}, {} sessions",
                start.elapsed(),
                matches.len()
            );
        }
        let start = std::time::Instant::now();
        assert!(!refresh(&index));
        println!("unchanged refresh: {:?}", start.elapsed());
    }
}
