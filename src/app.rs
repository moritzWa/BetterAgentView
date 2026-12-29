use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::control::RestorableSession;
use crate::domain::{
    AgentSession, Capability, LaunchTarget, Provider, SessionSnapshot, SessionState,
};
use crate::hidden::HiddenSessionRecord;
use crate::last_harness::ModelMemoryPolicy;
use crate::theme::ColorScheme;
use crate::work_view::Scope;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewMode {
    Status,
    Directory,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SelectionKey {
    Group(String),
    Session(String),
    ShowMore(String),
}

/// What the last draw of the session list left behind.
#[derive(Debug, Default)]
pub struct ListView {
    /// First line of the list in view, counted from the top of the whole list.
    pub scroll: usize,
    /// Screen row and selection of every selectable row in view.
    pub rows: Vec<(u16, SelectionKey)>,
    /// Screen row and section index of every section title in view.
    pub headings: Vec<(u16, usize)>,
}

/// Where a dragged folder lands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropTarget {
    /// The end of a section, or Other for `Sections::OTHER`.
    Section(usize),
    /// Just before another folder, in that folder's section.
    Before(String),
}

/// A folder header held down with the mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupDrag {
    pub source: String,
    pub moved: bool,
    pub target: Option<DropTarget>,
}

pub const SESSION_PAGE_SIZE: usize = 25;
pub const MODEL_PICKER_PAGE_SIZE: usize = 10;
pub const MIGRATION_PICKER_PAGE_SIZE: usize = 10;
pub const HIDDEN_PICKER_PAGE_SIZE: usize = 10;

/// A full-depth search answer that could reorder the visible rows is shown
/// once the user has not typed or moved for this long.
const REFINEMENT_IDLE: Duration = Duration::from_millis(60);
/// A result that shows its matching text takes a name line and a text line,
/// so a name-only list shows twice as many rows to keep the popup the same height.
const HIDDEN_PICKER_LINES_PER_TEXT_RESULT: usize = 2;
const HIDDEN_PICKER_MAX_LINES: usize =
    HIDDEN_PICKER_PAGE_SIZE * HIDDEN_PICKER_LINES_PER_TEXT_RESULT;
pub(crate) const PAUSED_GROUP_KEY: &str = "paused";
pub const SCHEDULED_GROUP_KEY: &str = "scheduled";

/// Lines the hidden-session picker can fill in a terminal of `height` rows.
/// Rendering and PageUp/PageDown share it so a page is what fits.
pub fn hidden_picker_rows_for_height(height: u16) -> usize {
    HIDDEN_PICKER_MAX_LINES
        .min(usize::from(height.saturating_sub(7).max(1)))
        .max(1)
}
const MAX_SESSION_NAME_BYTES: usize = 240;
/// Slash commands the new-task composer runs instead of launching a session.
/// Keep in sync with `App::submit_new_session`.
const DASHBOARD_COMMANDS: &[&str] = &[
    "/help",
    "/harness",
    "/provider",
    "/model",
    "/shell",
    "/login",
    "/setup",
    "/onboarding",
    "/tour",
    "/cd",
    "/completed",
    "/scheduled",
    "/defer",
    "/keep",
    "/remote",
    "/filter",
    "/migrate",
    "/usage",
    "/vms",
    "/voice",
];

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Overlay {
    None,
    Help,
    Tour {
        slide: usize,
    },
    Usage,
    /// Host disk used by local Cua sandboxes, with safe cleanup.
    VmDisk,
    Peek,
    HarnessPicker,
    ModelPicker,
    HiddenPicker,
    DirectoryPicker,
    MigrationTargetPicker {
        session_id: String,
    },
    Composer(ComposerMode),
    Confirm(ConfirmTarget),
}

/// Where the next new session starts: a local folder, or a folder on a
/// watched SSH host, which launches the harness there over SSH.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LaunchDirectory {
    Local(PathBuf),
    Remote { host: String, path: PathBuf },
}

/// One folder offered by the folder picker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DirectoryChoice {
    pub label: String,
    pub path: PathBuf,
    /// `None` for a local folder; the SSH host name otherwise.
    pub host: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CursorMovement {
    Left,
    Right,
    WordLeft,
    WordRight,
    Up,
    Down,
    LineStart,
    LineEnd,
    TextStart,
    TextEnd,
}

/// Where `movement` takes a cursor at byte `cursor` of `input`.
fn moved_cursor(input: &str, cursor: usize, movement: CursorMovement) -> usize {
    let line_start = input[..cursor].rfind('\n').map_or(0, |index| index + 1);
    let line_end = input[cursor..]
        .find('\n')
        .map_or(input.len(), |index| cursor + index);
    match movement {
        CursorMovement::Left => input[..cursor]
            .char_indices()
            .next_back()
            .map_or(0, |(index, _)| index),
        CursorMovement::Right => input[cursor..]
            .chars()
            .next()
            .map_or(cursor, |character| cursor + character.len_utf8()),
        CursorMovement::WordLeft => previous_word_boundary(input, cursor),
        CursorMovement::WordRight => {
            let rest = &input[cursor..];
            let skipped = rest.len() - rest.trim_start().len();
            let word = rest[skipped..]
                .find(char::is_whitespace)
                .unwrap_or(rest.len() - skipped);
            cursor + skipped + word
        }
        CursorMovement::LineStart => line_start,
        CursorMovement::LineEnd => line_end,
        CursorMovement::TextStart => 0,
        CursorMovement::TextEnd => input.len(),
        CursorMovement::Up | CursorMovement::Down => {
            let column = input[line_start..cursor].chars().count();
            let (start, end) = if movement == CursorMovement::Up {
                if line_start == 0 {
                    return 0;
                }
                let end = line_start - 1;
                (input[..end].rfind('\n').map_or(0, |index| index + 1), end)
            } else {
                if line_end == input.len() {
                    return line_end;
                }
                let start = line_end + 1;
                let end = input[start..]
                    .find('\n')
                    .map_or(input.len(), |index| start + index);
                (start, end)
            };
            input[start..end]
                .char_indices()
                .nth(column)
                .map_or(end, |(index, _)| start + index)
        }
    }
}

/// Start of the shell-style word before `end`, skipping whitespace first.
fn previous_word_boundary(text: &str, end: usize) -> usize {
    let mut boundary = end;
    while let Some((index, character)) = text[..boundary].char_indices().next_back() {
        if !character.is_whitespace() {
            break;
        }
        boundary = index;
    }
    while let Some((index, character)) = text[..boundary].char_indices().next_back() {
        if character.is_whitespace() {
            break;
        }
        boundary = index;
    }
    boundary
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ComposerMode {
    NewSession,
    Rename {
        session_id: String,
    },
    MigrationName {
        session_id: String,
        target: Provider,
    },
    Filter,
    /// An OpenAI API key for Voice Mode, shown masked.
    VoiceKey(crate::voice::config::Provider),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfirmTarget {
    Archive { id: String },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppAction {
    None,
    Quit,
    Refresh,
    /// Start Voice Mode, or end the call in progress.
    ToggleVoice,
    /// Save the OpenAI key typed into the Voice Mode prompt, then start a call.
    SaveVoiceKey {
        key: String,
        provider: crate::voice::config::Provider,
    },
    /// `/voice grok` or `/voice openai`: whose voice calls use from now on.
    VoiceProvider(crate::voice::config::Provider),
    /// `/voice new`: the next call starts fresh instead of continuing a paused one.
    VoiceForget,
    /// `/voice speed 1.2`, in tenths: how fast Grok talks.
    VoiceSpeed(u32),
    SetCompletedVisibility {
        include_completed: bool,
    },
    /// `/remote add` or `/remote remove` changed the watched SSH hosts; the
    /// next refresh discovers the new set.
    RemoteHostsChanged,
    LoadModels {
        provider: Provider,
    },
    Authenticate {
        provider: Provider,
    },
    SetupProvider {
        provider: Provider,
    },
    CopyOnboarding,
    SetupLaunchOption {
        provider: Provider,
        option: String,
    },
    Open {
        session_id: String,
    },
    Inspect {
        session_id: String,
    },
    Launch {
        provider: Provider,
        model: Option<String>,
        prompt: String,
        /// Directory picked in the directory view; `None` uses the launch cwd.
        cwd: Option<PathBuf>,
        /// When set, the session starts on that SSH host and `cwd` is a path
        /// there.
        host: Option<String>,
    },
    Reply {
        session_id: String,
        prompt: String,
    },
    ResolveApproval {
        session_id: String,
        accept: bool,
    },
    RespondInput {
        session_id: String,
        answer: String,
    },
    Rename {
        session_id: String,
        name: String,
    },
    Migrate {
        session_id: String,
        target: Provider,
        name: String,
        /// Folder of the imported session; `None` keeps the source folder.
        cwd: Option<PathBuf>,
    },
    Interrupt {
        session_id: String,
    },
    Archive {
        session_id: String,
    },
    Delete {
        session_ids: Vec<String>,
    },
    Hide {
        session_ids: Vec<String>,
    },
    /// Remember or forget a local pause. The row order is already updated.
    SetPaused {
        session_id: String,
        paused: bool,
    },
    /// Remember local pauses for every session of a directory. The rows are
    /// already moved.
    SetPausedMany {
        session_ids: Vec<String>,
    },
    /// Schedule an explicit defer, reuse an existing wake, or keep visible.
    ScheduleVisibility {
        session_id: String,
        /// None keeps visible; Some("") defers to an existing wake.
        defer: Option<String>,
    },
    /// Remember swapped sort keys after a manual move. The row order is
    /// already updated. Paused rows store theirs as pause times.
    SetSortKeys {
        paused: bool,
        keys: Vec<(String, u64)>,
    },
    /// Read an image from the system clipboard into the draft.
    PasteImage,
    /// Load the locally hidden registry into the restore picker.
    BrowseHidden,
    /// Measure Cua sandbox disk usage now instead of at the next interval.
    VmDiskRescan,
    /// Run a cleanup the user reviewed and confirmed; the watcher rechecks it
    /// against a fresh scan first.
    VmDiskCleanup {
        id: String,
        expected: crate::vm_disk::CleanupCandidate,
    },
    /// Bring back the sessions the last hide removed from the list.
    UndoHide,
    /// Remove one ID from the local hidden registry and reveal its row.
    Unhide {
        session_id: String,
    },
    /// Bring a persisted provider session back into the list, un-hiding it
    /// first when `hidden` is set, and reveal its row.
    Restore {
        session: RestorableSession,
        hidden: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Group {
    pub key: String,
    pub label: String,
    pub sessions: Vec<usize>,
    /// Tree depth of each row in `sessions` (a child sits under its parent).
    /// Empty means every row is at the top level.
    pub depths: Vec<usize>,
}

const DRAFT_UNDO_LIMIT: usize = 100;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DraftEditKind {
    Typing,
    PasteBurst,
    Single,
}

#[derive(Debug)]
struct DraftState {
    text: String,
    cursor: Option<usize>,
    anchor: Option<usize>,
    trailing: bool,
    top_row: usize,
    pasted: PastedParts,
}

#[derive(Debug, Default)]
struct DraftEditor {
    goal_column: Option<usize>,
    trailing: bool,
    top_row: usize,
    undo: VecDeque<DraftState>,
    redo: Vec<DraftState>,
    run: Option<(DraftEditKind, Instant)>,
    redo_escape: bool,
}

#[derive(Debug)]
struct DismissedDraft {
    at: Instant,
    state: DraftState,
    editor: DraftEditor,
    provider: Provider,
    model: Option<String>,
    model_picked: bool,
    directory: Option<LaunchDirectory>,
}

#[derive(Debug)]
struct WorkReturn {
    view_mode: ViewMode,
    selection: Option<SelectionKey>,
    filter: String,
    overlay: Overlay,
    input: String,
    input_cursor: Option<usize>,
    input_anchor: Option<usize>,
    pasted: PastedParts,
    draft_editor: DraftEditor,
    dismissed_draft: Option<DismissedDraft>,
    native_session: Option<String>,
    launch_directory: Option<LaunchDirectory>,
    /// The draft targeted a work folder and stayed on screen; it is not saved
    /// here and not restored on the way back.
    draft_kept: bool,
}

/// Query-independent opening view. Rows and immutable scope maps share ownership;
/// derived position keys are rebuilt on the inventory worker. No live App or
/// search worker crosses threads. Epochs reject superseded seeds.
#[derive(Clone)]
pub(crate) struct PickerInventorySeed {
    generation: u64,
    candidates_epoch: u64,
    snapshot_epoch: u64,
    open: Vec<Arc<HiddenSessionRecord>>,
    hidden: Vec<Arc<HiddenSessionRecord>>,
    hidden_ids: Arc<BTreeSet<String>>,
    snapshot_cwds: Arc<HashMap<String, PathBuf>>,
    restorable: BTreeMap<String, RestorableSession>,
    transcripts: BTreeMap<String, String>,
    positions: BTreeMap<String, (bool, usize)>,
    positions_pending: bool,
}

pub(crate) struct PreparedPickerInventory {
    seed: PickerInventorySeed,
    labels: Option<(u64, Vec<String>)>,
    retired_text: Option<TextRankCache>,
    retired_choices: Option<ChoicesCache>,
    /// Accepted rows are owned by seed.restorable, not cloned just in case
    /// the seed loses a race. Only rejected/duplicate originals stay separate.
    fallback: Vec<InitialInventoryRow>,
    origin: Option<Box<PickerInventorySeed>>,
}

#[derive(Debug)]
struct PriorityPickerView {
    generation: u64,
    needle: String,
    ids: HashSet<String>,
}

#[derive(Debug)]
struct PriorityPickerMetadata {
    generation: u64,
    load_generation: u64,
    needle: String,
    rows: VecDeque<RestorableSession>,
}

#[derive(Debug)]
struct ProvisionalInventory {
    generation: u64,
    base_candidates_epoch: u64,
    base_snapshot_epoch: u64,
    adopted_epoch: u64,
    /// Only accepted live Catalog mutations after provisional adoption. A
    /// rejected Final is rebased from its original seed, never cached rows.
    mutations: BTreeMap<String, RestorableSession>,
}

pub(crate) struct PickerInventoryRebase {
    generation: u64,
    candidates_epoch: u64,
    snapshot_epoch: u64,
    snapshot_cwds: Arc<HashMap<String, PathBuf>>,
    mutations: BTreeMap<String, RestorableSession>,
}

enum InitialInventoryRow {
    Stored(String),
    Original(Box<RestorableSession>),
}

impl PreparedPickerInventory {
    pub(crate) fn rebase_final(mut self, context: PickerInventoryRebase) -> Self {
        let mut origin = self.origin.take().expect("Final retains its opening seed");
        let mut rows = BTreeMap::new();
        for row in self.into_fallback() {
            rows.entry(row.id.clone()).or_insert(row);
        }
        origin.generation = context.generation;
        origin.candidates_epoch = context.candidates_epoch;
        origin.snapshot_epoch = context.snapshot_epoch;
        origin.snapshot_cwds = context.snapshot_cwds;
        origin.ensure_positions();
        let mut base_updates = Vec::new();
        for (_, row) in context.mutations {
            if origin.positions.contains_key(&row.id) {
                base_updates.push(row);
            } else {
                rows.insert(row.id.clone(), row);
            }
        }
        // New journal IDs join the same sorted fresh/index-only union, never
        // a special prefix that changes the canonical Initial ordering.
        origin.apply_catalog_updates(base_updates);
        (*origin).prepare_final(rows.into_values().collect())
    }

    pub(crate) fn source_len(&self) -> usize {
        self.fallback.len()
    }

    /// Runs on the inventory worker after a rejected seed. Reconstruct the
    /// exact original input order, including skipped and duplicate rows.
    pub(crate) fn into_fallback(mut self) -> Vec<RestorableSession> {
        self.fallback
            .into_iter()
            .map(|row| match row {
                InitialInventoryRow::Stored(id) => self
                    .seed
                    .restorable
                    .remove(&id)
                    .expect("accepted Initial row is owned by its prepared inventory"),
                InitialInventoryRow::Original(row) => *row,
            })
            .collect()
    }
}

impl PickerInventorySeed {
    // Worker-only preparation: preserve the same last-physical-row precedence
    // as show_restore_picker without copying a second tree on the input path.
    fn ensure_positions(&mut self) {
        if self.positions_pending {
            self.positions = self
                .open
                .iter()
                .enumerate()
                .map(|(n, row)| (row.id.clone(), (true, n)))
                .chain(
                    self.hidden
                        .iter()
                        .enumerate()
                        .map(|(n, row)| (row.id.clone(), (false, n))),
                )
                .collect();
            self.positions_pending = false;
        }
    }

    pub(crate) fn prepare_final(self, sessions: Vec<RestorableSession>) -> PreparedPickerInventory {
        let origin = Box::new(self.clone());
        let mut prepared = self.prepare(sessions);
        prepared.origin = Some(origin);
        prepared
    }

    fn apply_catalog_updates(&mut self, updates: Vec<RestorableSession>) {
        self.ensure_positions();
        for mut session in updates {
            let position = self.positions.get(&session.id).copied();
            if session.transcript.is_empty() {
                if let Some(old) = self.restorable.get_mut(&session.id) {
                    session.transcript = std::mem::take(&mut old.transcript);
                }
            } else {
                self.transcripts
                    .insert(session.id.clone(), session.transcript.to_ascii_lowercase());
            }
            if let Some((open, position)) = position {
                let row = Arc::make_mut(if open {
                    &mut self.open[position]
                } else {
                    &mut self.hidden[position]
                });
                row.name = Some(session.name.clone());
                row.provider = Some(session.provider.clone());
                row.hidden_at_ms = session.updated_at_ms;
            } else {
                self.positions
                    .insert(session.id.clone(), (false, self.hidden.len()));
                self.hidden.push(Arc::new(HiddenSessionRecord {
                    id: session.id.clone(),
                    name: Some(session.name.clone()),
                    provider: Some(session.provider.clone()),
                    hidden_at_ms: session.updated_at_ms,
                }));
            }
            self.restorable.insert(session.id.clone(), session);
        }
    }

    pub(crate) fn prepare(mut self, sessions: Vec<RestorableSession>) -> PreparedPickerInventory {
        let started = Instant::now();
        self.ensure_positions();
        let mut labels = Vec::with_capacity(self.open.len() + self.hidden.len() + sessions.len());
        // Existing rows need no provider-catalog lookup. An open row's cwd
        // comes from the snapshot until provider metadata supersedes it.
        labels.extend(self.open.iter().map(|record| {
            let cwd = self
                .restorable
                .get(&record.id)
                .map(|s| s.cwd.as_path())
                .or_else(|| self.snapshot_cwds.get(&record.id).map(PathBuf::as_path));
            picker_label_haystack(record, cwd)
        }));
        labels.extend(self.hidden.iter().map(|record| {
            picker_label_haystack(
                record,
                self.restorable.get(&record.id).map(|s| s.cwd.as_path()),
            )
        }));
        let base_labels = started.elapsed();
        let first_occurrences: Vec<bool> = {
            let mut seen: HashSet<&str> = self.restorable.keys().map(String::as_str).collect();
            sessions
                .iter()
                .map(|row| seen.insert(row.id.as_str()))
                .collect()
        };
        self.hidden.reserve(sessions.len());
        let mut new_positions = Vec::with_capacity(sessions.len());
        let mut new_rows = Vec::with_capacity(sessions.len());
        let mut fallback = Vec::with_capacity(sessions.len());
        for (session, first) in sessions.into_iter().zip(first_occurrences) {
            if !first {
                fallback.push(InitialInventoryRow::Original(Box::new(session)));
                continue;
            }
            let position = self.positions.get(&session.id).copied();
            if position.is_none()
                && !self.hidden_ids.contains(&session.id)
                && self.snapshot_cwds.contains_key(&session.id)
            {
                fallback.push(InitialInventoryRow::Original(Box::new(session)));
                continue;
            }
            if !session.transcript.is_empty() {
                self.transcripts
                    .insert(session.id.clone(), session.transcript.to_ascii_lowercase());
            }
            match position {
                Some((open, position)) => {
                    let physical = if open {
                        position
                    } else {
                        self.open.len() + position
                    };
                    let rows = if open {
                        &mut self.open
                    } else {
                        &mut self.hidden
                    };
                    let record = Arc::make_mut(&mut rows[position]);
                    record.name = Some(session.name.clone());
                    record.provider = Some(session.provider.clone());
                    labels[physical] = picker_label_haystack(record, Some(&session.cwd));
                }
                None => {
                    new_positions.push((session.id.clone(), (false, self.hidden.len())));
                    let record = HiddenSessionRecord {
                        id: session.id.clone(),
                        provider: Some(session.provider.clone()),
                        name: Some(session.name.clone()),
                        hidden_at_ms: session.updated_at_ms,
                    };
                    // Metadata and physical position are already in hand. Do
                    // not walk both B-trees again to rebuild all 15k labels.
                    labels.push(picker_label_haystack(&record, Some(&session.cwd)));
                    self.hidden.push(Arc::new(record));
                }
            }
            fallback.push(InitialInventoryRow::Stored(session.id.clone()));
            new_rows.push((session.id.clone(), session));
        }
        // Bulk-build balanced trees from unique owned rows. Candidate vectors
        // retain input order; no growing-tree lookup/insert per appended ID.
        let bulk_started = Instant::now();
        self.positions
            .append(&mut new_positions.into_iter().collect());
        self.restorable.append(&mut new_rows.into_iter().collect());
        let bulk_maps = bulk_started.elapsed();
        crate::perf!(
            "picker-inventory-prepare",
            "rows={} took={:?} base_labels={:?} merge_and_labels={:?} bulk_maps={:?}",
            self.open.len() + self.hidden.len(),
            started.elapsed(),
            base_labels,
            started.elapsed().saturating_sub(base_labels),
            bulk_maps
        );
        PreparedPickerInventory {
            seed: self,
            labels: Some((0, labels)),
            retired_text: None,
            retired_choices: None,
            fallback,
            origin: None,
        }
    }
}

/// Whether `needle` (lowercase) occurs in `name` at the start of a word.
fn name_has_word_start(name: &str, needle: &str) -> bool {
    name.match_indices(needle).any(|(at, _)| {
        name[..at]
            .chars()
            .next_back()
            .map_or(true, |before| !before.is_alphanumeric())
    })
}

/// The words of a query typed with punctuation ("chat-quality"), when it has
/// more than one.
fn query_words(needle: &str) -> Vec<&str> {
    let words: Vec<&str> = needle
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    if words.len() < 2 {
        Vec::new()
    } else {
        words
    }
}

/// Whether every query word starts a word of `name`, so a title "chat
/// quality alerts" answers the query "chat-quality".
fn name_has_every_word_start(name: &str, words: &[&str]) -> bool {
    !words.is_empty() && words.iter().all(|word| name_has_word_start(name, word))
}

fn picker_label_haystack(record: &HiddenSessionRecord, cwd: Option<&Path>) -> String {
    let cwd = cwd.map(Path::to_string_lossy);
    let capacity = record.name.as_ref().map_or(0, String::len)
        + record
            .provider
            .as_ref()
            .map_or(0, |provider| provider.label().len())
        + record.id.len()
        + cwd.as_ref().map_or(0, |cwd| cwd.len())
        + 3;
    let mut joined = String::with_capacity(capacity);
    if let Some(name) = &record.name {
        joined.push_str(name);
    }
    joined.push('\0');
    if let Some(provider) = &record.provider {
        joined.push_str(provider.label());
    }
    joined.push('\0');
    joined.push_str(&record.id);
    joined.push('\0');
    if let Some(cwd) = cwd {
        joined.push_str(&cwd);
    }
    joined.make_ascii_lowercase();
    joined
}

#[derive(Debug)]
pub struct App {
    pub update_available: Option<String>,
    /// The subscription table is open. Closed, the header shows one total row.
    pub usage_expanded: bool,
    /// The heavy-job list is open. Closed, the panel is a single summary line.
    pub queue_expanded: bool,
    pub scope: crate::work_view::Scope,
    pub work_roots: crate::work_view::WorkRoots,
    directory_groups: crate::directory_groups::DirectoryGroups,
    sections: crate::sections::Sections,
    section_headings: HashMap<String, String>,
    /// Section index of every folder group, `Sections::OTHER` when unlisted.
    group_sections: HashMap<String, usize>,
    collapsed_sections: BTreeSet<String>,
    pub drag: Option<GroupDrag>,
    sections_path: Option<PathBuf>,
    sections_bytes: Option<Vec<u8>>,
    sections_checked: Option<Instant>,
    sections_read_error: Option<String>,
    work_return: Option<WorkReturn>,
    pub scope_native_return: Option<String>,
    pub last_work_session: Option<String>,
    pub last_personal_session: Option<String>,
    pub snapshot: SessionSnapshot,
    pub includes_completed: bool,
    pub view_mode: ViewMode,
    /// Unsent text in held provider frontends, by row.
    pub drafts: BTreeMap<String, crate::drafts::Draft>,
    pub selection: Option<SelectionKey>,
    pub overlay: Overlay,
    pub input: String,
    /// Byte offset of the composer cursor in `input`; `None` is the end.
    input_cursor: Option<usize>,
    /// Byte offset where a Shift+movement selection started; the selection
    /// runs from here to the cursor.
    input_anchor: Option<usize>,
    /// Cursor and selection start in the model, session and folder search
    /// fields, whichever is open; same meaning as the composer's.
    picker_cursor: Option<usize>,
    picker_anchor: Option<usize>,
    /// Images and long text pasted into the draft, shown there as tokens.
    pasted: PastedParts,
    draft_editor: DraftEditor,
    dismissed_draft: Option<DismissedDraft>,
    pub filter: String,
    pub launch_targets: Vec<LaunchTarget>,
    pub launch_provider: Provider,
    pub launch_model: Option<String>,
    launch_model_picked: bool,
    /// Model last chosen per harness, restored when that harness is picked
    /// again and saved across restarts (`last-harness.json`).
    pub remembered_models: BTreeMap<Provider, String>,
    /// Models that apply to one new session and are never remembered.
    pub do_not_remember: ModelMemoryPolicy,
    /// Ctrl+B is waiting for the model catalog before it switches providers.
    pending_provider_switch: bool,
    /// Directory chosen with `/cd` or the folder picker for the next new
    /// session. It wins over the directory view selection and is cleared once
    /// a session launches there. A remote choice starts the session on that
    /// SSH host.
    pub launch_directory_override: Option<LaunchDirectory>,
    pub directory_candidates: Vec<PathBuf>,
    /// Folders known on watched SSH hosts, offered by the folder picker next
    /// to the local ones. Cleared for the move picker, which stays local.
    pub remote_directory_candidates: Vec<(String, PathBuf)>,
    pub directory_filter: String,
    pub directory_selection: usize,
    /// Escape returns to the new-task draft when the picker was opened from it.
    directory_picker_from_composer: bool,
    /// Session the directory picker moves instead of starting a new one.
    pub moving_session: Option<String>,
    /// Escape returns to the new-task draft when the restore picker was
    /// opened from it.
    hidden_picker_from_composer: bool,
    pub yolo: bool,
    pub yolo_supported_providers: BTreeSet<Provider>,
    pub harness_selection: usize,
    pub available_models: Vec<String>,
    pub model_filter: String,
    pub model_selection: usize,
    pub migration_targets: Vec<Provider>,
    pub migration_selection: usize,
    pub paused: BTreeMap<String, u64>,
    pub sort_keys: BTreeMap<String, u64>,
    pub hidden_candidates: Vec<Arc<HiddenSessionRecord>>,
    pub hidden_filter: String,
    pub hidden_selection: usize,
    hidden_picker_rows: usize,
    /// Persisted sessions the restore picker offers besides hidden ones,
    /// keyed by row ID.
    pub restorable: BTreeMap<String, RestorableSession>,
    /// ASCII-lowercased `RestorableSession::transcript` by row ID. ASCII
    /// lowercasing keeps byte offsets, so a match maps back onto the original.
    transcripts_lower: BTreeMap<String, String>,
    hidden_ids: Arc<BTreeSet<String>>,
    /// Sessions the list already shows. The picker offers them only when
    /// their message text matches, and choosing one selects its row.
    open_candidates: Vec<Arc<HiddenSessionRecord>>,
    /// Opens from the picker; when set, the default view ranks by them.
    search_opens: Option<crate::search_opens::SearchOpens>,
    /// The time the picker ranks against, fixed while it is open.
    picker_now_ms: u64,
    pub restorable_loading: bool,
    /// Whether the picker still waits for the message text it searches.
    pub restorable_text_loading: bool,
    history_indices: Vec<crate::history_index::HistoryIndex>,
    history_index_ready: bool,
    indexed_matches: RefCell<Option<(String, BTreeMap<String, crate::history_index::SearchHit>)>>,
    /// Runs the picker's message-text search off the UI thread when set.
    picker_search: RefCell<Option<crate::picker_search::PickerSearch>>,
    /// Picker text ranks for the current filter, so one keystroke ranks each row once.
    text_rank_cache: RefCell<Option<TextRankCache>>,
    /// Bumped wherever something the picker's rows depend on changes, so
    /// `hidden_choices` computes its order once per change, not per call.
    picker_epoch: Cell<u64>,
    /// Bumped only when the picker's candidate rows or their labels change,
    /// not when a search answer arrives.
    candidates_epoch: Cell<u64>,
    /// A full-depth search answer held back until it is safe to show.
    deferred_refinement: Option<crate::picker_search::Done>,
    /// A current answer whose matching IDs have not reached the inventory yet.
    /// Keep its full map, but never replace the displayed query with empty rows.
    unprojected_answer: Option<(u64, bool, crate::picker_search::Done)>,
    refinement_check: Option<((u64, u64, usize, usize), bool)>,
    picker_answer_generation: Option<u64>,
    /// When the user last typed or moved in the picker.
    picker_last_input: Cell<Instant>,
    label_haystacks: RefCell<Option<(u64, Vec<String>)>>,
    /// Readiness and schema of each of `history_indices`, to tell a refresh
    /// that only added text from one that changes what the picker can do.
    history_states: Vec<crate::history_index::HistoryIndexState>,
    /// Row merges done by `add_restorable_sessions`, for tests.
    restorable_merges: Cell<u64>,
    catalog_positions: BTreeMap<String, (bool, usize)>,
    catalog_selected_id: Option<String>,
    picker_load_generation: u64,
    picker_snapshot_epoch: u64,
    picker_snapshot_cwds: Arc<HashMap<String, PathBuf>>,
    provisional_inventory: Option<ProvisionalInventory>,
    priority_metadata: Option<PriorityPickerMetadata>,
    priority_view: Option<PriorityPickerView>,
    opening_catalog_mutations: BTreeMap<String, RestorableSession>,
    /// Typing leaves the clamp of the selection to the next draw or action,
    /// so a burst of keys does not order thousands of rows per key.
    hidden_selection_dirty: bool,
    /// The user moved the picker cursor since the query last changed.
    hidden_selection_moved: bool,
    choices_cache: RefCell<Option<ChoicesCache>>,
    choices_computed: Cell<u64>,
    pub models_loading: bool,
    pub models_provider: Option<Provider>,
    pub models_error: Option<String>,
    pub models_auth_available: bool,
    /// Last model list per harness, shown at once while a fresh one loads.
    pub model_cache: BTreeMap<Provider, Vec<String>>,
    /// Display names per harness, keyed by model id (OpenCode only so far).
    pub model_labels: BTreeMap<Provider, crate::model_catalog::ModelLabels>,
    /// OpenCode's favorite and recent models, pinned above the catalog.
    pub opencode_pins: crate::model_catalog::OpenCodePins,
    pub collapsed: BTreeSet<String>,
    /// Paused or Scheduled groups a jump to one of their rows opened. They
    /// fold shut again once the selection leaves them.
    revealed_shelves: BTreeSet<String>,
    visible_limits: BTreeMap<String, usize>,
    session_page_size: usize,
    /// Where the session list was last drawn: its scroll position, which keeps
    /// the viewport still until the selection reaches an edge, and the rows on
    /// screen, which mouse clicks map back to a selection.
    list_view: RefCell<ListView>,
    group_cache: Vec<Group>,
    /// Bare OpenCode child id -> bare parent id, from the spawned-session links.
    session_parents: HashMap<String, String>,
    /// Where the links come from; re-read when the file changes.
    pub parent_links: crate::session_tree::ParentLinks,
    session_indices: HashMap<String, usize>,
    session_counts: BTreeMap<SessionState, usize>,
    provider_labels: Vec<String>,
    live_animation_visible: bool,
    /// Set from startup until the first complete discovery lands; the value
    /// is the frame counter of the placeholder rows.
    loading_tick: Option<usize>,
    #[cfg(test)]
    group_cache_rebuilds: usize,
    pub notice: Option<String>,
    pending_removal: Option<SelectionKey>,
    pub details: BTreeMap<String, String>,
    pub refreshed_at: SystemTime,
    pub should_quit: bool,
    pub color_scheme: ColorScheme,
    /// Latest subscription usage, sorted by provider.
    pub usage: Vec<crate::usage::Usage>,
    pub usage_history: BTreeMap<String, crate::usage_history::History>,
    /// The agent-bouncer queue, when that tool is installed.
    pub queue: Option<crate::queue::Queue>,
    /// Latest Cua sandbox disk measurement, from the background watcher.
    pub vm_disk: Option<Arc<crate::vm_disk::Report>>,
    /// Selected row in the VM disk view: sandboxes first, then cleanups.
    pub vm_disk_cursor: usize,
    /// The selected cleanup's exact paths are shown and await y.
    pub vm_disk_confirm: bool,
    /// A cleanup the watcher is running.
    pub vm_disk_busy: Option<String>,
    /// The Voice Mode call, for the status bar.
    pub voice: crate::voice::PanelStatus,
    /// Show the Voice Mode shortcut in the footer: nobody has used it yet.
    pub voice_hint: bool,
    /// Where closing the tour returns to.
    pub tour_return: Overlay,
    /// Watched SSH hosts, shared with the discovery source so `/remote` takes
    /// effect on the next refresh. Empty and frozen until the dashboard
    /// installs the real list.
    pub ssh_targets: crate::adapters::SshTargetList,
}

impl App {
    pub fn new(snapshot: SessionSnapshot) -> Self {
        Self::with_completed_visibility(snapshot, true)
    }

    pub fn with_completed_visibility(snapshot: SessionSnapshot, includes_completed: bool) -> Self {
        Self::with_launch_targets(
            snapshot,
            includes_completed,
            Provider::Claude,
            vec![LaunchTarget {
                provider: Provider::Claude,
                supports_model: true,
            }],
        )
    }

    pub fn with_launch_targets(
        snapshot: SessionSnapshot,
        includes_completed: bool,
        default_provider: Provider,
        launch_targets: Vec<LaunchTarget>,
    ) -> Self {
        let launch_provider = launch_targets
            .iter()
            .find(|target| target.provider == default_provider)
            .map(|target| target.provider.clone())
            .or_else(|| launch_targets.first().map(|target| target.provider.clone()))
            .unwrap_or(default_provider);
        let harness_selection = launch_targets
            .iter()
            .position(|target| target.provider == launch_provider)
            .unwrap_or(0);
        let mut app = Self {
            update_available: None,
            usage_expanded: false,
            queue_expanded: false,
            scope: crate::work_view::Scope::All,
            work_roots: Default::default(),
            directory_groups: Default::default(),
            sections: Default::default(),
            section_headings: Default::default(),
            group_sections: Default::default(),
            collapsed_sections: Default::default(),
            drag: None,
            sections_path: None,
            sections_bytes: None,
            sections_checked: None,
            sections_read_error: None,
            work_return: None,
            scope_native_return: None,
            last_work_session: None,
            last_personal_session: None,
            snapshot,
            includes_completed,
            view_mode: ViewMode::Status,
            drafts: BTreeMap::new(),
            selection: None,
            overlay: Overlay::None,
            input: String::new(),
            input_cursor: None,
            input_anchor: None,
            picker_cursor: None,
            picker_anchor: None,
            pasted: PastedParts::default(),
            draft_editor: DraftEditor::default(),
            dismissed_draft: None,
            filter: String::new(),
            launch_targets,
            launch_provider,
            launch_model: None,
            launch_model_picked: false,
            remembered_models: BTreeMap::new(),
            do_not_remember: ModelMemoryPolicy::default(),
            pending_provider_switch: false,
            launch_directory_override: None,
            directory_candidates: Vec::new(),
            remote_directory_candidates: Vec::new(),
            directory_filter: String::new(),
            directory_selection: 0,
            directory_picker_from_composer: false,
            moving_session: None,
            hidden_picker_from_composer: false,
            yolo: false,
            yolo_supported_providers: BTreeSet::new(),
            harness_selection,
            available_models: Vec::new(),
            model_filter: String::new(),
            model_selection: 0,
            migration_targets: Vec::new(),
            migration_selection: 0,
            paused: BTreeMap::new(),
            sort_keys: BTreeMap::new(),
            hidden_candidates: Vec::new(),
            restorable: BTreeMap::new(),
            transcripts_lower: BTreeMap::new(),
            hidden_ids: Arc::new(BTreeSet::new()),
            open_candidates: Vec::new(),
            search_opens: None,
            picker_now_ms: 0,
            restorable_loading: false,
            restorable_text_loading: false,
            history_indices: Vec::new(),
            history_index_ready: false,
            indexed_matches: RefCell::new(None),
            picker_search: RefCell::new(None),
            text_rank_cache: RefCell::new(None),
            picker_epoch: Cell::new(0),
            candidates_epoch: Cell::new(0),
            deferred_refinement: None,
            unprojected_answer: None,
            refinement_check: None,
            picker_answer_generation: None,
            picker_last_input: Cell::new(Instant::now()),
            label_haystacks: RefCell::new(None),
            history_states: Vec::new(),
            restorable_merges: Cell::new(0),
            catalog_positions: BTreeMap::new(),
            catalog_selected_id: None,
            picker_load_generation: 0,
            picker_snapshot_epoch: 0,
            picker_snapshot_cwds: Arc::new(HashMap::new()),
            provisional_inventory: None,
            priority_metadata: None,
            priority_view: None,
            opening_catalog_mutations: BTreeMap::new(),
            hidden_selection_dirty: false,
            hidden_selection_moved: false,
            choices_cache: RefCell::new(None),
            choices_computed: Cell::new(0),
            hidden_filter: String::new(),
            hidden_selection: 0,
            hidden_picker_rows: HIDDEN_PICKER_PAGE_SIZE,
            models_loading: false,
            models_provider: None,
            models_error: None,
            models_auth_available: false,
            model_cache: BTreeMap::new(),
            model_labels: BTreeMap::new(),
            opencode_pins: Default::default(),
            collapsed: BTreeSet::from([
                PAUSED_GROUP_KEY.to_owned(),
                SCHEDULED_GROUP_KEY.to_owned(),
            ]),
            revealed_shelves: BTreeSet::new(),
            visible_limits: BTreeMap::new(),
            session_page_size: SESSION_PAGE_SIZE,
            list_view: RefCell::new(ListView::default()),
            group_cache: Vec::new(),
            session_parents: HashMap::new(),
            parent_links: Default::default(),
            session_indices: HashMap::new(),
            session_counts: BTreeMap::new(),
            provider_labels: Vec::new(),
            live_animation_visible: true,
            loading_tick: None,
            #[cfg(test)]
            group_cache_rebuilds: 0,
            notice: None,
            pending_removal: None,
            details: BTreeMap::new(),
            refreshed_at: SystemTime::now(),
            should_quit: false,
            color_scheme: ColorScheme::Dark,
            usage: Vec::new(),
            usage_history: BTreeMap::new(),
            queue: None,
            vm_disk: None,
            vm_disk_cursor: 0,
            vm_disk_confirm: false,
            vm_disk_busy: None,
            voice: crate::voice::PanelStatus::idle(),
            voice_hint: false,
            tour_return: Overlay::None,
            ssh_targets: crate::adapters::SshTargetList::disabled(),
        };
        app.rebuild_snapshot_cache();
        app.reconcile_selection();
        app
    }

    pub fn set_yolo(&mut self, enabled: bool, supported_providers: BTreeSet<Provider>) {
        self.yolo = enabled;
        self.yolo_supported_providers = supported_providers;
    }

    pub fn replace_snapshot(&mut self, snapshot: SessionSnapshot) {
        let previous_keys = self.ordered_keys();
        if self.parent_links.reload_if_changed() {
            self.session_parents = self.parent_links.links().clone();
        }
        self.snapshot = snapshot;
        self.refreshed_at = SystemTime::now();
        self.snapshot_changed(&previous_keys);
    }

    /// Edit the current snapshot in place, between refreshes. `update`
    /// returns whether it changed anything.
    pub fn update_snapshot(&mut self, update: impl FnOnce(&mut SessionSnapshot) -> bool) -> bool {
        let previous_keys = self.ordered_keys();
        if !update(&mut self.snapshot) {
            return false;
        }
        self.snapshot_changed(&previous_keys);
        true
    }

    pub fn sync_drafts(&mut self) -> bool {
        crate::drafts::sync(&self.snapshot.sessions, &mut self.drafts)
    }

    fn snapshot_changed(&mut self, previous_keys: &[SelectionKey]) {
        self.rebuild_snapshot_cache();
        let previous_selection = self.selection.clone();
        self.reconcile_selection_near(previous_keys);
        let selection_bound_overlay = matches!(
            self.overlay,
            Overlay::Peek
                | Overlay::MigrationTargetPicker { .. }
                | Overlay::Composer(ComposerMode::Rename { .. })
                | Overlay::Composer(ComposerMode::MigrationName { .. })
                | Overlay::Confirm(_)
        );
        if self.selection != previous_selection {
            self.pending_removal = None;
            if selection_bound_overlay {
                self.overlay = Overlay::None;
                self.clear_input();
            }
        }
    }

    pub fn groups(&self) -> &[Group] {
        &self.group_cache
    }

    pub fn selectable_keys(&self) -> Vec<SelectionKey> {
        let mut keys = Vec::new();
        for group in self.groups() {
            if self.section_collapsed(group) {
                continue;
            }
            keys.push(SelectionKey::Group(group.key.clone()));
            if !self.collapsed.contains(&group.key) {
                let visible = self.visible_session_count(group);
                keys.extend(
                    group.sessions.iter().take(visible).map(|index| {
                        SelectionKey::Session(self.snapshot.sessions[*index].id.clone())
                    }),
                );
                if visible < group.sessions.len() {
                    keys.push(SelectionKey::ShowMore(group.key.clone()));
                }
            }
        }
        keys
    }

    /// Every row in list order, including sessions beyond a group's current
    /// page. Used to find the row that slides up into view after a removal,
    /// which the paged `selectable_keys` would skip.
    fn ordered_keys(&self) -> Vec<SelectionKey> {
        let mut keys = Vec::new();
        for group in self.groups() {
            if self.section_collapsed(group) {
                continue;
            }
            keys.push(SelectionKey::Group(group.key.clone()));
            keys.extend(
                group
                    .sessions
                    .iter()
                    .map(|index| SelectionKey::Session(self.snapshot.sessions[*index].id.clone())),
            );
            if self.visible_session_count(group) < group.sessions.len() {
                keys.push(SelectionKey::ShowMore(group.key.clone()));
            }
        }
        keys
    }

    pub fn visible_session_count(&self, group: &Group) -> usize {
        self.visible_limits
            .get(&group.key)
            .copied()
            .unwrap_or(self.session_page_size)
            .min(group.sessions.len())
    }

    pub fn session_page_size(&self) -> usize {
        self.session_page_size
    }

    pub fn set_session_page_size(&mut self, page_size: usize) {
        let page_size = page_size.clamp(1, SESSION_PAGE_SIZE);
        if self.session_page_size == page_size {
            return;
        }
        self.session_page_size = page_size;
        self.visible_limits.clear();
        self.reconcile_selection();
    }

    pub fn hidden_session_count(&self, group: &Group) -> usize {
        group
            .sessions
            .len()
            .saturating_sub(self.visible_session_count(group))
    }

    pub fn session_count(&self, state: SessionState) -> usize {
        self.session_counts.get(&state).copied().unwrap_or(0)
    }

    /// Advance the low-frequency live-session marker. The snapshot and group
    /// indexes remain untouched, so animation never rebuilds a large queue.
    pub fn advance_live_animation(&mut self) -> bool {
        if self.session_count(SessionState::Working) == 0 {
            let changed = !self.live_animation_visible;
            self.live_animation_visible = true;
            return changed;
        }
        self.live_animation_visible = !self.live_animation_visible;
        true
    }

    pub fn live_animation_visible(&self) -> bool {
        self.live_animation_visible
    }

    /// The list is still being discovered for the first time: show
    /// placeholder rows instead of an empty list.
    pub fn start_loading(&mut self) {
        self.loading_tick = Some(0);
    }

    pub fn finish_loading(&mut self) -> bool {
        self.loading_tick.take().is_some()
    }

    pub fn loading_tick(&self) -> Option<usize> {
        self.loading_tick
    }

    pub fn advance_loading(&mut self) -> bool {
        match &mut self.loading_tick {
            Some(tick) => {
                *tick = tick.wrapping_add(1);
                true
            }
            None => false,
        }
    }

    pub fn provider_labels(&self) -> &[String] {
        &self.provider_labels
    }

    pub fn select_next(&mut self) {
        self.move_selection(1);
    }

    pub fn select_previous(&mut self) {
        self.move_selection(-1);
    }

    fn move_selection(&mut self, delta: isize) {
        let keys = self.selectable_keys();
        if keys.is_empty() {
            self.selection = None;
            return;
        }
        let current = self
            .selection
            .as_ref()
            .and_then(|selected| keys.iter().position(|key| key == selected));
        let next = match current {
            Some(index) => (index as isize + delta).rem_euclid(keys.len() as isize) as usize,
            None if delta < 0 => keys.len() - 1,
            None => 0,
        };
        self.selection = Some(keys[next].clone());
        self.notice = None;
        self.refold_revealed_shelves();
    }

    /// Close Paused or Scheduled again when a jump opened it and the
    /// selection has moved on, so it does not stay open by accident.
    fn refold_revealed_shelves(&mut self) {
        if self.revealed_shelves.is_empty() {
            return;
        }
        let groups = self.groups();
        let selected_index = match &self.selection {
            Some(SelectionKey::Session(id)) => self.session_indices.get(id).copied(),
            _ => None,
        };
        let keep_open: BTreeSet<String> =
            self.revealed_shelves
                .iter()
                .filter(|key| {
                    groups.iter().any(|group| {
                        group.key == **key
                            && match &self.selection {
                                Some(SelectionKey::Group(selected))
                                | Some(SelectionKey::ShowMore(selected)) => selected == *key,
                                Some(SelectionKey::Session(_)) => selected_index
                                    .is_some_and(|index| group.sessions.contains(&index)),
                                None => false,
                            }
                    })
                })
                .cloned()
                .collect();
        for key in std::mem::take(&mut self.revealed_shelves) {
            if !keep_open.contains(&key) {
                self.collapsed.insert(key);
            }
        }
        self.revealed_shelves = keep_open;
    }

    pub fn list_scroll(&self) -> usize {
        self.list_view.borrow().scroll
    }

    pub fn set_list_view(
        &self,
        scroll: usize,
        rows: Vec<(u16, SelectionKey)>,
        headings: Vec<(u16, usize)>,
    ) {
        *self.list_view.borrow_mut() = ListView {
            scroll,
            rows,
            headings,
        };
    }

    /// The section whose title is drawn on screen row `row`, if any.
    pub fn section_at(&self, row: u16) -> Option<usize> {
        self.list_view
            .borrow()
            .headings
            .iter()
            .find(|(screen_row, _)| *screen_row == row)
            .map(|(_, section)| *section)
    }

    /// Whether the folder's section is folded shut under its title.
    pub fn section_collapsed(&self, group: &Group) -> bool {
        self.group_sections.get(&group.key).is_some_and(|section| {
            self.collapsed_sections
                .contains(self.sections.name(*section))
        })
    }

    pub fn section_index(&self, group: &Group) -> Option<usize> {
        self.group_sections.get(&group.key).copied()
    }

    /// Sessions under a section's title, counted when it is folded shut.
    pub fn section_session_count(&self, section: usize) -> usize {
        self.groups()
            .iter()
            .filter(|group| self.group_sections.get(&group.key) == Some(&section))
            .map(|group| group.sessions.len())
            .sum()
    }

    pub fn toggle_section(&mut self, section: usize) {
        if !matches!(self.overlay, Overlay::None) || self.view_mode != ViewMode::Directory {
            return;
        }
        let previous = self.selectable_keys();
        let name = self.sections.name(section).to_owned();
        if !self.collapsed_sections.remove(&name) {
            self.collapsed_sections.insert(name);
        }
        self.notice = None;
        self.reconcile_selection_near(&previous);
    }

    /// Where a drop on screen row `row` would put a dragged folder.
    pub fn drop_target_at(&self, row: u16) -> Option<DropTarget> {
        if let Some(section) = self.section_at(row) {
            return Some(DropTarget::Section(section));
        }
        let group_key = match self.list_row_at(row)? {
            SelectionKey::Group(key) | SelectionKey::ShowMore(key) => key,
            SelectionKey::Session(id) => {
                let index = *self.session_indices.get(&id)?;
                self.groups()
                    .iter()
                    .find(|group| group.sessions.contains(&index))?
                    .key
                    .clone()
            }
        };
        self.group_sections
            .contains_key(&group_key)
            .then_some(DropTarget::Before(group_key))
    }

    /// Starts dragging the folder header on screen row `row`. Only listed
    /// folders in the directory view can be dragged, and only when sections
    /// are configured.
    pub fn begin_group_drag(&mut self, row: u16) -> bool {
        if !matches!(self.overlay, Overlay::None)
            || self.view_mode != ViewMode::Directory
            || self.sections.sections.is_empty()
        {
            return false;
        }
        let Some(SelectionKey::Group(key)) = self.list_row_at(row) else {
            return false;
        };
        if !self.group_sections.contains_key(&key) {
            return false;
        }
        self.select_list_row(row);
        self.drag = Some(GroupDrag {
            source: key,
            moved: false,
            target: None,
        });
        true
    }

    pub fn drag_group_to(&mut self, row: u16) -> bool {
        let target = self.drop_target_at(row);
        let Some(drag) = self.drag.as_mut() else {
            return false;
        };
        if drag.moved && drag.target == target {
            return false;
        }
        drag.moved = true;
        drag.target = target;
        true
    }

    /// Ends a drag. Returns whether the mouse never left the header, which
    /// makes it a click.
    pub fn finish_group_drag(&mut self) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let Some(target) = drag.target.filter(|_| drag.moved) else {
            return !drag.moved;
        };
        self.drop_group(&drag.source, target);
        false
    }

    pub fn cancel_group_drag(&mut self) {
        self.drag = None;
    }

    fn drop_group(&mut self, source: &str, target: DropTarget) {
        let Some(path) = source.strip_prefix("cwd:").map(PathBuf::from) else {
            return;
        };
        let (section, before) = match &target {
            DropTarget::Section(section) => (*section, None),
            DropTarget::Before(key) => {
                let Some(section) = self.group_sections.get(key).copied() else {
                    return;
                };
                if key == source {
                    return;
                }
                (section, key.strip_prefix("cwd:").map(PathBuf::from))
            }
        };
        let Some(moved) = self.sections.moved(&path, section, before.as_deref()) else {
            return;
        };
        if moved == self.sections {
            return;
        }
        let Some(config) = self.sections_path.clone() else {
            return self.set_notice("sections config: no config location");
        };
        if self.sections_read_error.is_some() {
            return self.set_notice("fix sections.json before moving folders");
        }
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let bytes = moved.to_json(home.as_deref());
        if let Err(error) = crate::fs_util::write_private_bytes(&config, &bytes) {
            return self.set_notice(format!("failed to save sections: {error:#}"));
        }
        self.sections_bytes = Some(bytes);
        let name = self.sections.name(section).to_owned();
        self.collapsed_sections.remove(&name);
        self.set_sections(moved);
        self.selection = Some(SelectionKey::Group(source.to_owned()));
        self.set_notice(format!(
            "moved {} to {name}",
            self.directory_group_label(&path)
        ));
    }

    /// The list row drawn on screen row `row`, if any.
    pub fn list_row_at(&self, row: u16) -> Option<SelectionKey> {
        self.list_view
            .borrow()
            .rows
            .iter()
            .find(|(screen_row, _)| *screen_row == row)
            .map(|(_, key)| key.clone())
    }

    /// Moves the selection to the row on screen row `row`. Returns whether it
    /// is a row at all, and so whether a click there should open it. Does
    /// nothing while an overlay owns the screen.
    pub fn select_list_row(&mut self, row: u16) -> bool {
        if !matches!(self.overlay, Overlay::None) {
            return false;
        }
        let Some(key) = self.list_row_at(row) else {
            return false;
        };
        if self.selection.as_ref() != Some(&key) {
            self.selection = Some(key);
            self.notice = None;
            self.pending_removal = None;
        }
        true
    }

    /// Moves the selection one row without wrapping, as the mouse wheel does.
    pub fn scroll_selection(&mut self, delta: isize) {
        if !matches!(self.overlay, Overlay::None) {
            return;
        }
        let keys = self.selectable_keys();
        let current = self
            .selection
            .as_ref()
            .and_then(|selected| keys.iter().position(|key| key == selected));
        let next = match current {
            Some(index) => index
                .saturating_add_signed(delta)
                .min(keys.len().saturating_sub(1)),
            None if delta < 0 => keys.len().saturating_sub(1),
            None => 0,
        };
        if let Some(key) = keys.get(next) {
            if self.selection.as_ref() != Some(key) {
                self.selection = Some(key.clone());
                self.notice = None;
                self.pending_removal = None;
            }
        }
    }

    /// Jump one folder up or down, keeping the row's position inside it: the
    /// third session of a folder lands on the third session of the next one,
    /// clamped to its last row when it is shorter. A folder with nothing under
    /// its header, collapsed or empty, lands on the header. Wraps like the
    /// arrows.
    pub fn select_across_groups(&mut self, delta: isize) {
        let keys = self.selectable_keys();
        let headers: Vec<usize> = keys
            .iter()
            .enumerate()
            .filter(|(_, key)| matches!(key, SelectionKey::Group(_)))
            .map(|(index, _)| index)
            .collect();
        if headers.is_empty() {
            return;
        }
        let current = self
            .selection
            .as_ref()
            .and_then(|selected| keys.iter().position(|key| key == selected));
        // Without a selection, step onto the first or last folder's header.
        let (group, offset) = match current {
            Some(index) => {
                let group = headers
                    .iter()
                    .rposition(|header| *header <= index)
                    .unwrap_or(0);
                (group as isize, index - headers[group])
            }
            None if delta < 0 => (headers.len() as isize, 0),
            None => (-1, 0),
        };
        let target = (group + delta).rem_euclid(headers.len() as isize) as usize;
        let start = headers[target];
        let end = headers.get(target + 1).copied().unwrap_or(keys.len());
        let row = start + offset.min(end - start - 1);
        self.selection = Some(keys[row].clone());
        self.notice = None;
        self.refold_revealed_shelves();
    }

    pub fn selected_session(&self) -> Option<&AgentSession> {
        let SelectionKey::Session(id) = self.selection.as_ref()? else {
            return None;
        };
        let index = *self.session_indices.get(id)?;
        self.snapshot
            .sessions
            .get(index)
            .filter(|session| &session.id == id)
    }

    pub fn session_by_id(&self, session_id: &str) -> Option<&AgentSession> {
        let index = *self.session_indices.get(session_id)?;
        self.snapshot
            .sessions
            .get(index)
            .filter(|session| session.id == session_id)
    }

    /// Whether the latest snapshot contains `session_id`, even when the
    /// current filter keeps it out of every group.
    pub fn snapshot_contains(&self, session_id: &str) -> bool {
        self.session_indices.contains_key(session_id)
    }

    pub fn select_and_reveal_session(&mut self, session_id: &str) -> bool {
        let Some(index) = self.session_indices.get(session_id).copied() else {
            return false;
        };
        let Some((group_key, position, group_len)) = self.groups().iter().find_map(|group| {
            group
                .sessions
                .iter()
                .position(|candidate| *candidate == index)
                .map(|position| (group.key.clone(), position, group.sessions.len()))
        }) else {
            return false;
        };
        if let Some(section) = self.group_sections.get(&group_key) {
            let name = self.sections.name(*section).to_owned();
            self.collapsed_sections.remove(&name);
        }
        if self.collapsed.remove(&group_key)
            && (group_key == PAUSED_GROUP_KEY || group_key == SCHEDULED_GROUP_KEY)
        {
            self.revealed_shelves.insert(group_key.clone());
        }
        let required = position.saturating_add(1).min(group_len);
        let current = self
            .visible_limits
            .get(&group_key)
            .copied()
            .unwrap_or(self.session_page_size);
        if required > current {
            self.visible_limits.insert(group_key, required);
        }
        self.selection = Some(SelectionKey::Session(session_id.to_owned()));
        true
    }

    pub fn selected_group(&self) -> Option<Group> {
        let SelectionKey::Group(key) = self.selection.as_ref()? else {
            return None;
        };
        self.groups()
            .iter()
            .find(|group| &group.key == key)
            .cloned()
    }

    /// The project directory selected in the directory view, which the header
    /// shows and new sessions start in. A selection on a watched SSH host
    /// starts the next session there.
    pub fn launch_directory(&self) -> Option<LaunchDirectory> {
        if let Some(directory) = &self.launch_directory_override {
            let allowed = match directory {
                LaunchDirectory::Local(path) => self.scope_allows(path),
                LaunchDirectory::Remote { .. } => self.scope != Scope::Work,
            };
            if allowed {
                return Some(directory.clone());
            }
        }
        if self.scope != Scope::All {
            return self
                .selected_session()
                .or_else(|| {
                    self.selected_group().and_then(|group| {
                        group
                            .sessions
                            .first()
                            .map(|index| &self.snapshot.sessions[*index])
                    })
                })
                .filter(|s| self.scope_allows(&s.cwd))
                .or_else(|| {
                    self.snapshot
                        .sessions
                        .iter()
                        .find(|s| self.scope_allows(&s.cwd))
                })
                .map(|s| {
                    LaunchDirectory::Local(if self.view_mode == ViewMode::Directory {
                        project_group_path(&s.cwd)
                    } else {
                        s.cwd.clone()
                    })
                });
        }
        if self.view_mode != ViewMode::Directory {
            return None;
        }
        let session = self.selected_session().cloned().or_else(|| {
            self.selected_group().and_then(|group| {
                group
                    .sessions
                    .first()
                    .map(|index| self.snapshot.sessions[*index].clone())
            })
        })?;
        let path = project_group_path(&session.cwd);
        Some(match &session.runtime {
            crate::domain::Runtime::Ssh { host } => LaunchDirectory::Remote {
                host: host.clone(),
                path,
            },
            _ => LaunchDirectory::Local(path),
        })
    }

    pub fn activate(&mut self) -> AppAction {
        match self.overlay.clone() {
            Overlay::Help | Overlay::Usage => {
                self.overlay = Overlay::None;
                AppAction::None
            }
            Overlay::VmDisk => self.vm_disk_key(crossterm::event::KeyCode::Enter),
            Overlay::Tour { .. } => {
                self.tour_step(true);
                AppAction::None
            }
            Overlay::Peek if self.input.trim().is_empty() => self.request_open(),
            Overlay::Peek => {
                let Some(session) = self.selected_session() else {
                    return AppAction::None;
                };
                if session.capabilities.contains(&Capability::Respond) {
                    let action = AppAction::RespondInput {
                        session_id: session.id.clone(),
                        answer: self.submitted_input(),
                    };
                    self.clear_input();
                    return action;
                }
                if !session.capabilities.contains(&Capability::Reply) {
                    let name = session.name.clone();
                    self.set_notice(format!(
                        "{name} is read-only; reply authority was not granted"
                    ));
                    self.clear_input();
                    return AppAction::None;
                }
                let action = AppAction::Reply {
                    session_id: session.id.clone(),
                    prompt: self.submitted_input(),
                };
                self.clear_input();
                action
            }
            Overlay::HarnessPicker => {
                self.confirm_harness_selection();
                AppAction::None
            }
            Overlay::ModelPicker => {
                if self.models_error.is_some()
                    && self.models_auth_available
                    && !self.has_valid_custom_model_input()
                {
                    AppAction::Authenticate {
                        provider: self.launch_provider.clone(),
                    }
                } else {
                    self.confirm_model_selection()
                }
            }
            Overlay::MigrationTargetPicker { .. } => {
                self.confirm_migration_target();
                AppAction::None
            }
            Overlay::HiddenPicker => self.confirm_hidden_selection(),
            Overlay::DirectoryPicker => self.confirm_directory_selection(),
            Overlay::Composer(mode) => self.submit_composer(mode),
            Overlay::Confirm(target) => self.confirm(target),
            Overlay::None => match self.selection.clone() {
                Some(SelectionKey::Group(key)) => {
                    self.revealed_shelves.remove(&key);
                    if !self.collapsed.remove(&key) {
                        self.collapsed.insert(key);
                    }
                    AppAction::None
                }
                Some(SelectionKey::Session(_)) => self.request_open(),
                Some(SelectionKey::ShowMore(key)) => {
                    self.show_more(&key);
                    AppAction::None
                }
                None => AppAction::None,
            },
        }
    }

    pub fn escape(&mut self) -> AppAction {
        match self.overlay.clone() {
            Overlay::Tour { .. } => {
                self.close_tour();
                AppAction::None
            }
            Overlay::None => {
                self.should_quit = true;
                AppAction::Quit
            }
            Overlay::HarnessPicker => {
                self.overlay = Overlay::Composer(ComposerMode::NewSession);
                self.notice = None;
                AppAction::None
            }
            Overlay::Composer(ComposerMode::NewSession) => {
                self.dismiss_new_session();
                AppAction::None
            }
            Overlay::ModelPicker => {
                self.overlay = Overlay::Composer(ComposerMode::NewSession);
                self.model_filter.clear();
                self.notice = None;
                AppAction::None
            }
            Overlay::Composer(ComposerMode::MigrationName { session_id, .. }) => {
                self.overlay = Overlay::MigrationTargetPicker { session_id };
                self.clear_input();
                self.notice = None;
                AppAction::None
            }
            Overlay::MigrationTargetPicker { .. } => {
                self.overlay = Overlay::None;
                self.clear_input();
                self.notice = None;
                AppAction::None
            }
            Overlay::HiddenPicker => {
                if !self.hidden_filter.is_empty() {
                    self.hidden_filter.clear();
                    self.reconcile_hidden_selection();
                    return AppAction::None;
                }
                self.close_hidden_picker()
            }
            Overlay::DirectoryPicker => {
                self.close_directory_picker();
                AppAction::None
            }
            _ => {
                self.overlay = Overlay::None;
                self.clear_input();
                AppAction::None
            }
        }
    }

    /// Close find-session. Ctrl+G uses this so a typed query does not take a
    /// second key; Escape clears the query first.
    pub fn close_hidden_picker(&mut self) -> AppAction {
        if let Some(search) = self.picker_search.borrow_mut().as_mut() {
            search.cancel();
        }
        self.overlay = if self.hidden_picker_from_composer {
            Overlay::Composer(ComposerMode::NewSession)
        } else {
            Overlay::None
        };
        self.hidden_filter.clear();
        self.hidden_candidates.clear();
        self.open_candidates.clear();
        self.restorable.clear();
        self.transcripts_lower.clear();
        self.text_rank_cache.replace(None);
        self.touch_candidates();
        self.deferred_refinement = None;
        self.unprojected_answer = None;
        self.provisional_inventory = None;
        self.priority_metadata = None;
        self.priority_view = None;
        self.opening_catalog_mutations.clear();
        self.restorable_loading = false;
        self.restorable_text_loading = false;
        self.notice = None;
        AppAction::None
    }

    /// Open the slide tour from the dashboard.
    pub fn open_tour(&mut self) {
        self.notice = None;
        self.tour_return = Overlay::None;
        self.overlay = Overlay::Tour { slide: 0 };
    }

    /// Move to another slide; stepping past the last one closes the tour.
    pub fn tour_step(&mut self, forward: bool) {
        let Overlay::Tour { slide } = self.overlay else {
            return;
        };
        let last = crate::tour::SLIDES.len() - 1;
        if forward && slide >= last {
            self.close_tour();
        } else {
            self.overlay = Overlay::Tour {
                slide: if forward {
                    slide + 1
                } else {
                    slide.saturating_sub(1)
                },
            };
        }
    }

    pub fn tour_goto(&mut self, slide: usize) {
        if matches!(self.overlay, Overlay::Tour { .. }) && slide < crate::tour::SLIDES.len() {
            self.overlay = Overlay::Tour { slide };
        }
    }

    pub fn close_tour(&mut self) {
        if matches!(self.overlay, Overlay::Tour { .. }) {
            self.overlay = std::mem::replace(&mut self.tour_return, Overlay::None);
        }
    }

    pub fn toggle_help(&mut self) {
        self.notice = None;
        self.overlay = if self.overlay == Overlay::Help {
            Overlay::None
        } else {
            Overlay::Help
        };
    }

    pub fn toggle_view(&mut self) {
        self.notice = None;
        self.set_view_mode(match self.view_mode {
            ViewMode::Status => ViewMode::Directory,
            ViewMode::Directory => ViewMode::Status,
        });
    }

    pub fn set_view_mode(&mut self, view_mode: ViewMode) {
        self.view_mode = view_mode;
        // Paused and Scheduled exist in both views; keep them as they were.
        // Every other group is keyed per view and starts open.
        self.collapsed
            .retain(|key| key == PAUSED_GROUP_KEY || key == SCHEDULED_GROUP_KEY);
        self.revealed_shelves.clear();
        self.visible_limits.clear();
        self.rebuild_group_cache();
        self.reconcile_selection();
    }

    pub fn toggle_peek(&mut self) {
        let Some(session) = self.selected_session() else {
            return;
        };
        if !session.capabilities.contains(&Capability::Inspect) {
            let name = session.name.clone();
            self.set_notice(format!(
                "{name} is observe/open-only; transcript inspection was not granted"
            ));
            return;
        }
        self.overlay = if self.overlay == Overlay::Peek {
            self.clear_input();
            Overlay::None
        } else {
            Overlay::Peek
        };
        self.notice = None;
    }

    pub fn start_new_session(&mut self, first_character: Option<char>) {
        if self.overlay != Overlay::Composer(ComposerMode::NewSession) {
            self.drop_exceptional_model();
            self.launch_model_picked = false;
        }
        self.notice = None;
        self.clear_input();
        self.draft_editor = DraftEditor::default();
        self.dismissed_draft = None;
        self.overlay = Overlay::Composer(ComposerMode::NewSession);
        if let Some(character) = first_character {
            self.push_input(character);
        }
    }

    fn draft_state(&self) -> DraftState {
        DraftState {
            text: self.input.clone(),
            cursor: self.input_cursor,
            anchor: self.input_anchor,
            trailing: self.draft_editor.trailing,
            top_row: self.draft_editor.top_row,
            pasted: self.pasted.clone(),
        }
    }

    fn restore_draft_state(&mut self, state: DraftState) {
        self.input = state.text;
        self.input_cursor = state.cursor;
        self.input_anchor = state.anchor;
        self.pasted = state.pasted;
        self.stop_draft_motion();
        self.draft_editor.trailing = state.trailing;
        self.draft_editor.top_row = state.top_row;
    }

    fn edit_draft(&mut self, kind: DraftEditKind, edit: impl FnOnce(&mut Self)) {
        if self.overlay != Overlay::Composer(ComposerMode::NewSession) {
            edit(self);
            return;
        }
        let now = Instant::now();
        let gap = match kind {
            DraftEditKind::Typing => Duration::from_millis(750),
            DraftEditKind::PasteBurst => Duration::from_millis(30),
            DraftEditKind::Single => Duration::ZERO,
        };
        let grouped = kind != DraftEditKind::Single
            && self
                .draft_editor
                .run
                .is_some_and(|(previous, at)| previous == kind && now.duration_since(at) <= gap);
        let before = (!grouped).then(|| self.draft_state());
        edit(self);
        self.stop_draft_motion();
        if let Some(before) = before {
            if before.text == self.input
                && before.cursor == self.input_cursor
                && before.anchor == self.input_anchor
            {
                return;
            }
            if self.draft_editor.undo.len() == DRAFT_UNDO_LIMIT {
                self.draft_editor.undo.pop_front();
            }
            self.draft_editor.undo.push_back(before);
        }
        self.draft_editor.redo.clear();
        self.draft_editor.redo_escape = false;
        self.draft_editor.run = Some((kind, now));
    }

    fn dismiss_new_session(&mut self) {
        if !self.input.is_empty() {
            self.draft_editor.run = None;
            self.draft_editor.redo_escape = false;
            self.dismissed_draft = Some(DismissedDraft {
                at: Instant::now(),
                state: self.draft_state(),
                editor: std::mem::take(&mut self.draft_editor),
                provider: self.launch_provider.clone(),
                model: self.launch_model.clone(),
                model_picked: self.launch_model_picked,
                directory: self.launch_directory(),
            });
            self.set_notice("draft closed · cmd+z to restore");
        } else {
            self.draft_editor = DraftEditor::default();
        }
        self.drop_exceptional_model();
        self.overlay = Overlay::None;
        self.clear_input();
    }

    /// Undo the last Esc only if no newer dashboard hide takes precedence.
    pub(crate) fn restore_dismissed_draft(&mut self, last_hide: Option<Instant>) -> bool {
        if self.overlay != Overlay::None
            || self
                .dismissed_draft
                .as_ref()
                .is_some_and(|draft| last_hide.is_some_and(|at| at >= draft.at))
        {
            return false;
        }
        let Some(draft) = self.dismissed_draft.take() else {
            return false;
        };
        self.overlay = Overlay::Composer(ComposerMode::NewSession);
        self.launch_provider = draft.provider;
        self.launch_model = draft.model;
        self.launch_model_picked = draft.model_picked;
        self.launch_directory_override = draft.directory;
        self.draft_editor = draft.editor;
        self.restore_draft_state(draft.state);
        self.draft_editor.redo_escape = true;
        self.notice = None;
        true
    }

    pub(crate) fn undo_draft(&mut self) {
        if self.overlay != Overlay::Composer(ComposerMode::NewSession) {
            return;
        }
        if let Some(state) = self.draft_editor.undo.pop_back() {
            let current = self.draft_state();
            self.draft_editor.redo.push(current);
            self.draft_editor.redo_escape = false;
            self.restore_draft_state(state);
        }
    }

    pub(crate) fn redo_draft(&mut self) {
        if self.overlay != Overlay::Composer(ComposerMode::NewSession) {
            return;
        }
        if self.draft_editor.redo_escape {
            self.dismiss_new_session();
        } else if let Some(state) = self.draft_editor.redo.pop() {
            let current = self.draft_state();
            self.draft_editor.undo.push_back(current);
            self.restore_draft_state(state);
        }
    }

    pub fn open_harness_picker(&mut self) {
        if self.launch_targets.is_empty() {
            self.set_notice("no launch-capable harness is configured");
            return;
        }
        self.harness_selection = self
            .launch_targets
            .iter()
            .position(|target| target.provider == self.launch_provider)
            .unwrap_or(0);
        self.notice = None;
        self.overlay = Overlay::HarnessPicker;
    }

    pub fn move_harness_selection(&mut self, delta: isize) {
        if self.launch_targets.is_empty() {
            return;
        }
        self.harness_selection = (self.harness_selection as isize + delta)
            .rem_euclid(self.launch_targets.len() as isize)
            as usize;
    }

    pub fn choose_harness_number(&mut self, number: usize) {
        let Some(index) = number.checked_sub(1) else {
            return;
        };
        if index < self.launch_targets.len() {
            self.harness_selection = index;
            self.confirm_harness_selection();
        }
    }

    pub fn confirm_harness_selection(&mut self) {
        let Some(target) = self.launch_targets.get(self.harness_selection) else {
            self.overlay = Overlay::Composer(ComposerMode::NewSession);
            return;
        };
        if self.launch_provider != target.provider {
            self.launch_provider = target.provider.clone();
            self.launch_model = self.remembered_models.get(&target.provider).cloned();
            self.launch_model_picked = false;
        }
        self.notice = None;
        self.overlay = Overlay::Composer(ComposerMode::NewSession);
    }

    pub fn launch_target(&self) -> Option<&LaunchTarget> {
        self.launch_targets
            .iter()
            .find(|target| target.provider == self.launch_provider)
    }

    pub fn open_model_picker(&mut self) -> AppAction {
        if !self
            .launch_target()
            .is_some_and(|target| target.supports_model)
        {
            self.set_notice(format!(
                "{} does not expose model selection",
                self.launch_provider.label()
            ));
            return AppAction::None;
        }
        if self.models_provider.as_ref() != Some(&self.launch_provider)
            || self.available_models.is_empty()
        {
            self.available_models = self
                .model_cache
                .get(&self.launch_provider)
                .cloned()
                .unwrap_or_default();
        }
        self.model_filter.clear();
        self.model_selection = self
            .model_choices()
            .iter()
            .position(|choice| *choice == self.launch_model.as_deref())
            .unwrap_or(0);
        self.models_loading = true;
        self.models_provider = Some(self.launch_provider.clone());
        self.models_error = None;
        self.models_auth_available = false;
        self.notice = None;
        self.overlay = Overlay::ModelPicker;
        AppAction::LoadModels {
            provider: self.launch_provider.clone(),
        }
    }

    /// Ctrl+B: keep the model and switch who serves it, for harnesses whose
    /// models are `provider/model` (OpenCode: `anthropic/claude-opus-5-5` ⇄
    /// `cursor/claude-opus-5-5`). Cycles through every provider in the
    /// catalog that offers the same model id, loading the catalog first when
    /// it is not here yet.
    pub fn switch_model_provider(&mut self) -> AppAction {
        if self.launch_provider == Provider::Terminal
            || !self
                .launch_target()
                .is_some_and(|target| target.supports_model)
        {
            self.set_notice(format!(
                "{} has no model provider to switch",
                self.launch_provider.label()
            ));
            return AppAction::None;
        }
        let Some(model) = self.launch_model.clone() else {
            if self.overlay == Overlay::None {
                self.start_new_session(None);
            }
            let action = self.open_model_picker();
            self.set_notice("pick a model first; ctrl+b then switches who serves it");
            return action;
        };
        let Some((_, id)) = model.split_once('/') else {
            self.set_notice(format!("{model} names no provider to switch"));
            return AppAction::None;
        };
        if self.models_provider.as_ref() == Some(&self.launch_provider)
            && !self.models_loading
            && !self.available_models.is_empty()
        {
            self.apply_provider_switch();
            return AppAction::None;
        }
        let id = id.to_owned();
        self.pending_provider_switch = true;
        self.models_provider = Some(self.launch_provider.clone());
        self.models_loading = true;
        self.models_error = None;
        self.available_models.clear();
        self.set_notice(format!("looking up who serves {id}…"));
        AppAction::LoadModels {
            provider: self.launch_provider.clone(),
        }
    }

    fn apply_provider_switch(&mut self) {
        let Some(model) = self.launch_model.clone() else {
            return;
        };
        let Some((current, id)) = model.split_once('/') else {
            return;
        };
        let mut providers: Vec<&str> = Vec::new();
        for (provider, other) in self
            .available_models
            .iter()
            .filter_map(|candidate| candidate.split_once('/'))
        {
            if other == id && !providers.contains(&provider) {
                providers.push(provider);
            }
        }
        if providers.len() < 2 {
            self.set_notice(format!("no other provider serves {id}"));
            return;
        }
        let next = providers
            .iter()
            .position(|provider| *provider == current)
            .map_or(0, |index| (index + 1) % providers.len());
        let switched = format!("{}/{id}", providers[next]);
        self.set_notice(format!(
            "new {} sessions use {switched}",
            self.launch_provider.label()
        ));
        self.launch_model = Some(switched);
        self.launch_model_picked = true;
    }

    /// An exceptional choice lives until the composer it was made in launches
    /// or is cancelled; after that the remembered model (or the default) is back.
    fn drop_exceptional_model(&mut self) {
        if self.launch_model_is_exceptional() {
            self.launch_model = self.remembered_models.get(&self.launch_provider).cloned();
        }
    }

    fn note_exceptional_model(&mut self) {
        if let Some(model) = self.launch_model.clone() {
            if self.launch_model_is_exceptional() {
                self.set_notice(format!("{model} is used for the next session only"));
            }
        }
    }

    /// The chosen model is used for one session only and is not remembered.
    pub fn launch_model_is_exceptional(&self) -> bool {
        self.launch_model
            .as_deref()
            .is_some_and(|model| self.do_not_remember.is_exceptional(model))
    }

    /// The model change since the last call, for the caller to persist.
    pub fn take_model_change(&mut self) -> Option<(Provider, Option<String>)> {
        if self.launch_model_is_exceptional() {
            return None;
        }
        let provider = self.launch_provider.clone();
        if self.remembered_models.get(&provider) == self.launch_model.as_ref() {
            return None;
        }
        match &self.launch_model {
            Some(model) => self
                .remembered_models
                .insert(provider.clone(), model.clone()),
            None => self.remembered_models.remove(&provider),
        };
        Some((provider, self.launch_model.clone()))
    }

    pub fn set_available_models(
        &mut self,
        provider: Provider,
        result: Result<Vec<String>, String>,
    ) {
        let result = result.map(|models| {
            let mut seen = BTreeSet::new();
            models
                .into_iter()
                .filter(|model| valid_model_name(model))
                .filter(|model| seen.insert(model.clone()))
                .collect::<Vec<_>>()
        });
        if let Ok(models) = &result {
            if !models.is_empty() {
                self.model_cache.insert(provider.clone(), models.clone());
            }
        }
        if self.models_provider.as_ref() != Some(&provider) {
            return;
        }
        self.models_loading = false;
        let switching = std::mem::take(&mut self.pending_provider_switch);
        if let (true, Err(error)) = (switching, &result) {
            if self.overlay != Overlay::ModelPicker {
                self.available_models.clear();
                self.models_error = Some(error.clone());
                self.set_notice(format!("cannot switch providers: {error}"));
                return;
            }
        }
        let result_ok = result.is_ok();
        self.apply_model_result(result);
        if switching && result_ok {
            self.apply_provider_switch();
        }
    }

    fn apply_model_result(&mut self, result: Result<Vec<String>, String>) {
        match result {
            Ok(models) => {
                // A refresh replacing the cached list keeps the row the user
                // already moved to.
                let selected = if self.available_models.is_empty() {
                    self.launch_model.clone()
                } else {
                    self.model_choices()
                        .get(self.model_selection)
                        .copied()
                        .flatten()
                        .map(ToOwned::to_owned)
                };
                self.available_models = models;
                self.model_selection = self
                    .model_choices()
                    .iter()
                    .position(|choice| *choice == selected.as_deref())
                    .unwrap_or(0);
                self.reconcile_model_selection();
                self.models_error = None;
                self.notice = None;
            }
            Err(error) if !self.models_auth_available && !self.available_models.is_empty() => {
                self.set_notice(format!("showing saved models; refresh failed: {error}"));
            }
            Err(error) => {
                self.available_models.clear();
                self.model_selection = 0;
                self.models_error = Some(error);
                // The picker renders a bounded, wrapped recovery message. A
                // duplicate one-line notice would be clipped and would hide
                // its contextual retry/setup keys.
                self.notice = None;
            }
        }
    }

    /// Replace OpenCode's pinned models, keeping the selected row on the same
    /// model.
    pub fn set_opencode_pins(&mut self, pins: crate::model_catalog::OpenCodePins) {
        if self.opencode_pins == pins {
            return;
        }
        self.keeping_model_selection(|app| app.opencode_pins = pins);
    }

    /// Replace a harness's display labels, keeping the selected row on the
    /// same model (labels decide the order of the list).
    pub fn set_model_labels(
        &mut self,
        provider: Provider,
        labels: crate::model_catalog::ModelLabels,
    ) {
        if self.model_labels.get(&provider) == Some(&labels) {
            return;
        }
        self.keeping_model_selection(|app| {
            app.model_labels.insert(provider, labels);
        });
    }

    fn keeping_model_selection(&mut self, change: impl FnOnce(&mut Self)) {
        let selected = self
            .model_choices()
            .get(self.model_selection)
            .copied()
            .map(|choice| choice.map(ToOwned::to_owned));
        change(self);
        if let Some(selected) = selected {
            self.model_selection = self
                .model_choices()
                .iter()
                .position(|choice| *choice == selected.as_deref())
                .unwrap_or(0);
        }
        self.reconcile_model_selection();
    }

    pub fn set_models_auth_available(&mut self, provider: &Provider, available: bool) {
        if self.models_provider.as_ref() == Some(provider) {
            self.models_auth_available = available;
        }
    }

    pub fn retry_model_load(&mut self, provider: &Provider) {
        if self.models_provider.as_ref() == Some(provider) {
            self.models_loading = true;
            self.models_error = None;
            self.available_models.clear();
            self.model_selection = 0;
        }
    }

    /// Preserve an attempted task and turn an authentication failure into an
    /// explicit modal action. A plain dashboard notice is not actionable:
    /// Enter would otherwise open whichever session row remained selected.
    pub fn require_authentication(
        &mut self,
        provider: Provider,
        model: Option<String>,
        prompt: String,
        error: String,
    ) {
        self.launch_provider = provider.clone();
        self.launch_model = model;
        self.launch_model_picked = true;
        self.set_input(prompt);
        self.model_filter.clear();
        self.available_models.clear();
        self.model_selection = 0;
        self.models_loading = false;
        self.models_provider = Some(provider);
        self.models_error = Some(error);
        self.models_auth_available = true;
        self.notice = None;
        self.overlay = Overlay::ModelPicker;
    }

    pub fn model_choices(&self) -> Vec<Option<&str>> {
        self.grouped_model_choices()
            .into_iter()
            .map(|(_, choice)| choice)
            .collect()
    }

    /// How a model reads in the picker: its name and the provider serving
    /// it, as OpenCode's own picker shows them ("Claude Opus 5.5",
    /// "Anthropic"). Without a label OpenCode ids split at the slash and
    /// other harnesses show the id with no provider.
    pub fn model_display<'a>(&'a self, model: &'a str) -> (&'a str, &'a str) {
        if let Some(label) = self
            .model_labels
            .get(&self.launch_provider)
            .and_then(|labels| labels.get(model))
        {
            return (&label.name, &label.provider);
        }
        if self.launch_provider == Provider::OpenCode {
            if let Some((provider, id)) = model.split_once('/') {
                return (id, provider);
            }
        }
        (model, "")
    }

    fn model_release(&self, model: &str) -> &str {
        self.model_labels
            .get(&self.launch_provider)
            .and_then(|labels| labels.get(model))
            .map_or("", |label| label.release.as_str())
    }

    /// Each choice with the heading it sits under. OpenCode's list matches
    /// its own picker: "Favorites", then recents grouped by provider
    /// ("Recent · Anthropic") and sorted by name, then every other model
    /// under its provider, newest first. Other harnesses group by the id's
    /// provider prefix in catalog order. The default entry's heading is
    /// empty. Pins are left out while filtering so a search lists each match
    /// once.
    pub fn grouped_model_choices(&self) -> Vec<(String, Option<&str>)> {
        let needle = self.model_filter.trim().to_lowercase();
        let mut choices = Vec::new();
        if self.models_error.is_none() && (needle.is_empty() || "default".contains(&needle)) {
            choices.push((String::new(), None));
        }
        if self.launch_provider != Provider::OpenCode {
            choices.extend(
                self.available_models
                    .iter()
                    .filter(|model| model.to_lowercase().contains(&needle))
                    .map(|model| {
                        let provider = model.split('/').next().unwrap_or("");
                        (provider.to_owned(), Some(model.as_str()))
                    }),
            );
            return choices;
        }
        let pins = &self.opencode_pins;
        let available = |model: &&String| self.available_models.contains(model);
        let mut pinned: Vec<&str> = Vec::new();
        if needle.is_empty() {
            for model in pins.favorite.iter().filter(available) {
                choices.push(("Favorites".to_owned(), Some(model.as_str())));
                pinned.push(model);
            }
            let mut recents = pins
                .recent
                .iter()
                .filter(available)
                .filter(|model| !pins.favorite.contains(model))
                .map(|model| (self.model_display(model), model.as_str()))
                .collect::<Vec<_>>();
            recents.sort_by(
                |((title, provider), _), ((other_title, other_provider), _)| {
                    provider.cmp(other_provider).then(title.cmp(other_title))
                },
            );
            for ((_, provider), model) in recents {
                choices.push((format!("Recent · {provider}"), Some(model)));
                pinned.push(model);
            }
        }
        let mut rest = self
            .available_models
            .iter()
            .map(String::as_str)
            .filter(|model| !pinned.contains(model))
            .filter(|model| {
                let (title, provider) = self.model_display(model);
                needle.is_empty()
                    || model.to_lowercase().contains(&needle)
                    || title.to_lowercase().contains(&needle)
                    || provider.to_lowercase().contains(&needle)
            })
            .collect::<Vec<_>>();
        // OpenCode's order: its own provider first, then providers by name,
        // then newest release, then name.
        rest.sort_by(|left, right| {
            let (left_title, left_provider) = self.model_display(left);
            let (right_title, right_provider) = self.model_display(right);
            let left_id = left.split('/').next().unwrap_or("");
            let right_id = right.split('/').next().unwrap_or("");
            (left_id != "opencode")
                .cmp(&(right_id != "opencode"))
                .then(left_provider.cmp(right_provider))
                .then(left_id.cmp(right_id))
                .then(self.model_release(right).cmp(self.model_release(left)))
                .then(left_title.cmp(right_title))
        });
        choices.extend(
            rest.into_iter()
                .map(|model| (self.model_display(model).1.to_owned(), Some(model))),
        );
        choices
    }

    pub fn has_valid_custom_model_input(&self) -> bool {
        // Antigravity validates every --model value against the same catalog
        // that just failed. Treating filter text as an exact ID in that state
        // turns a recovery Enter into another guaranteed launch failure.
        (self.models_error.is_some() && self.launch_provider != Provider::Antigravity
            || self.launch_provider == Provider::QwenCode
                && self.models_error.is_none()
                && self.available_models.is_empty())
            && valid_model_name(&self.model_filter)
    }

    pub fn move_model_selection(&mut self, delta: isize) {
        let len = self.model_choices().len();
        if len == 0 {
            self.model_selection = 0;
            return;
        }
        self.model_selection =
            (self.model_selection as isize + delta).rem_euclid(len as isize) as usize;
    }

    pub fn move_model_page(&mut self, delta: isize) {
        let len = self.model_choices().len();
        if len == 0 {
            self.model_selection = 0;
            return;
        }
        self.model_selection = (self.model_selection as isize
            + delta * MODEL_PICKER_PAGE_SIZE as isize)
            .clamp(0, len.saturating_sub(1) as isize) as usize;
    }

    pub fn confirm_model_selection(&mut self) -> AppAction {
        if self.has_valid_custom_model_input() {
            self.launch_model = Some(self.model_filter.clone());
            self.launch_model_picked = true;
            self.model_filter.clear();
            self.notice = None;
            self.note_exceptional_model();
            self.overlay = Overlay::Composer(ComposerMode::NewSession);
            return AppAction::None;
        }
        let selection = self
            .model_choices()
            .get(self.model_selection)
            .copied()
            .flatten()
            .map(ToOwned::to_owned);
        if self.model_choices().is_empty() {
            return AppAction::None;
        }
        if self.launch_provider == Provider::Terminal {
            if let Some(option) = selection
                .as_deref()
                .filter(|value| crate::adapters::is_shell_install_choice(value))
            {
                self.model_filter.clear();
                self.notice = None;
                return AppAction::SetupLaunchOption {
                    provider: Provider::Terminal,
                    option: option.to_owned(),
                };
            }
        }
        self.launch_model = selection;
        self.launch_model_picked = self.launch_model.is_some();
        self.model_filter.clear();
        self.notice = None;
        self.note_exceptional_model();
        self.overlay = Overlay::Composer(ComposerMode::NewSession);
        AppAction::None
    }

    pub fn set_completed_visibility(&mut self, include_completed: bool) {
        self.includes_completed = include_completed;
        self.visible_limits.clear();
        self.notice = Some(if include_completed {
            "showing completed sessions".into()
        } else {
            "completed sessions hidden".into()
        });
        self.reconcile_selection();
    }

    pub fn reveal_completed_after_launch(&mut self) {
        self.includes_completed = true;
        self.visible_limits.clear();
        self.notice =
            Some("task finished before the first refresh; showing completed sessions".into());
        self.reconcile_selection();
    }

    pub fn start_filter(&mut self) {
        self.notice = None;
        self.set_input(self.filter.clone());
        self.overlay = Overlay::Composer(ComposerMode::Filter);
    }

    /// Replace the session filter and rebuild the grouping cache once. The
    /// cache keeps subsequent draws and arrow-key navigation independent of
    /// the full provider-history size.
    pub fn set_filter(&mut self, filter: impl Into<String>) {
        self.filter = filter.into();
        self.visible_limits.clear();
        self.rebuild_group_cache();
        self.reconcile_selection();
    }

    pub fn start_rename(&mut self) {
        let Some(session) = self.selected_session() else {
            return;
        };
        let session_id = session.id.clone();
        self.notice = None;
        self.clear_input();
        self.overlay = Overlay::Composer(ComposerMode::Rename { session_id });
    }

    /// Ask for the API key Voice Mode needs from this provider.
    pub fn start_voice_key(&mut self, provider: crate::voice::config::Provider) {
        use crate::voice::config::Provider as Voice;
        self.clear_input();
        self.set_notice(match provider {
            Voice::OpenAi => {
                "Voice Mode needs an OpenAI API key with GPT-Live access: paste it, enter to save"
            }
            Voice::Xai => "Voice Mode with Grok needs an xAI API key: paste it, enter to save",
        });
        self.overlay = Overlay::Composer(ComposerMode::VoiceKey(provider));
    }

    /// Parent links between sessions, child to parent by provider session id.
    pub fn session_parent_links(&self) -> &HashMap<String, String> {
        &self.session_parents
    }

    pub fn start_migration(&mut self) {
        let Some(session) = self.selected_session() else {
            self.set_notice("select a session to migrate");
            return;
        };
        if crate::migration::provider_format(&session.provider).is_none() {
            let provider = session.provider.label().to_owned();
            self.set_notice(format!("{provider} sessions cannot be migrated"));
            return;
        }
        if session.runtime != crate::domain::Runtime::Host {
            self.set_notice("session migration currently supports host sessions only");
            return;
        }
        let session_id = session.id.clone();
        self.migration_targets = crate::migration::migration_targets(&session.provider);
        self.migration_selection = 0;
        self.clear_input();
        self.notice = None;
        self.overlay = Overlay::MigrationTargetPicker { session_id };
    }

    pub fn move_migration_selection(&mut self, delta: isize) {
        if self.migration_targets.is_empty() {
            return;
        }
        self.migration_selection = (self.migration_selection as isize + delta)
            .rem_euclid(self.migration_targets.len() as isize)
            as usize;
    }

    pub fn move_migration_page(&mut self, delta: isize) {
        if self.migration_targets.is_empty() {
            return;
        }
        self.migration_selection = (self.migration_selection as isize
            + delta * MIGRATION_PICKER_PAGE_SIZE as isize)
            .clamp(0, self.migration_targets.len().saturating_sub(1) as isize)
            as usize;
    }

    pub fn confirm_migration_target(&mut self) {
        let Overlay::MigrationTargetPicker { session_id } = self.overlay.clone() else {
            return;
        };
        let Some(target) = self
            .migration_targets
            .get(self.migration_selection)
            .cloned()
        else {
            return;
        };
        let Some(session) = self
            .snapshot
            .sessions
            .iter()
            .find(|session| session.id == session_id)
        else {
            self.overlay = Overlay::None;
            self.set_notice("the selected session disappeared during refresh");
            return;
        };
        self.set_input(default_migration_name(&session.name, target.label()));
        self.notice = None;
        self.overlay = Overlay::Composer(ComposerMode::MigrationName { session_id, target });
    }

    /// Ctrl+X on a row. Stop runs on the first press and arms the row, so the
    /// press after it reaches idle removes it. Delete and hide need a second
    /// press on the same row; any other key disarms via `disarm_removal`.
    pub fn start_confirm(&mut self) -> AppAction {
        let Some(selection) = self.selection.clone() else {
            return AppAction::None;
        };
        let action = match self.removal_action() {
            Ok(AppAction::None) => return AppAction::None,
            Ok(action) => action,
            Err(notice) => {
                self.pending_removal = None;
                self.set_notice(notice);
                return AppAction::None;
            }
        };
        self.notice = None;
        if matches!(action, AppAction::Interrupt { .. }) {
            self.pending_removal = Some(selection);
        } else if self.pending_removal.as_ref() != Some(&selection) {
            self.pending_removal = Some(selection);
            return AppAction::None;
        } else {
            self.pending_removal = None;
        }
        self.overlay = Overlay::None;
        action
    }

    pub fn disarm_removal(&mut self) {
        self.pending_removal = None;
    }

    /// The verb a second Ctrl+X would perform on the selected row, when armed.
    pub fn pending_removal_verb(&self) -> Option<&'static str> {
        if self.pending_removal.is_none() || self.pending_removal != self.selection {
            return None;
        }
        let group = matches!(self.selection, Some(SelectionKey::Group(_)));
        match self.removal_action().ok()? {
            AppAction::Delete { .. } if group => Some("delete all"),
            AppAction::Delete { .. } => Some("delete"),
            AppAction::Hide { .. } => Some("hide"),
            _ => None,
        }
    }

    fn removal_action(&self) -> Result<AppAction, &'static str> {
        if let Some(session) = self.selected_session() {
            let id = session.id.clone();
            return Ok(if session.can_interrupt() {
                AppAction::Interrupt { session_id: id }
            } else if !is_active_session_state(session.state)
                && session.capabilities.contains(&Capability::Delete)
            {
                AppAction::Delete {
                    session_ids: vec![id],
                }
            } else {
                AppAction::Hide {
                    session_ids: vec![id],
                }
            });
        }
        let Some(group) = self.selected_group() else {
            return Ok(AppAction::None);
        };
        let sessions = group
            .sessions
            .iter()
            .map(|index| &self.snapshot.sessions[*index]);
        if sessions
            .clone()
            .any(|session| is_active_session_state(session.state))
        {
            return Err("bulk stop is unavailable; select one running session");
        }
        let undeletable = sessions
            .clone()
            .filter(|session| !session.capabilities.contains(&Capability::Delete))
            .map(|session| session.id.clone())
            .collect::<Vec<_>>();
        Ok(if undeletable.is_empty() {
            AppAction::Delete {
                session_ids: sessions.map(|session| session.id.clone()).collect(),
            }
        } else {
            AppAction::Hide {
                session_ids: undeletable,
            }
        })
    }

    pub fn start_archive_confirm(&mut self) {
        let Some(session) = self.selected_session() else {
            return;
        };
        if is_active_session_state(session.state) {
            let name = session.name.clone();
            self.set_notice(format!("{name} must be idle before it can be archived"));
            return;
        }
        if !session.capabilities.contains(&Capability::Archive) {
            let name = session.name.clone();
            self.set_notice(format!(
                "{name} is observe-only; Archive authority was not granted"
            ));
            return;
        }
        self.overlay = Overlay::Confirm(ConfirmTarget::Archive {
            id: session.id.clone(),
        });
        self.notice = None;
    }

    pub fn resolve_approval(&mut self, accept: bool) -> AppAction {
        if self.overlay != Overlay::Peek {
            return AppAction::None;
        }
        let Some(session) = self.selected_session() else {
            return AppAction::None;
        };
        let required = if accept {
            Capability::Approve
        } else {
            Capability::Decline
        };
        if !session.capabilities.contains(&required) {
            return AppAction::None;
        }
        AppAction::ResolveApproval {
            session_id: session.id.clone(),
            accept,
        }
    }

    pub fn push_input(&mut self, character: char) {
        let kind = if character.is_control() || self.input_selection().is_some() {
            DraftEditKind::Single
        } else {
            DraftEditKind::Typing
        };
        self.edit_draft(kind, |app| app.push_input_inner(character));
    }

    fn push_input_inner(&mut self, character: char) {
        let picker_filter = self.picker_filter_active();
        if picker_filter && matches!(character, '\n' | '\r') {
            // Search fields are single-line; ctrl+j must not insert a newline
            // that renders as an invisible, unmatchable filter character.
            return;
        }
        if picker_filter {
            // The filters are cleared from many places; an empty field has
            // no cursor or selection to keep.
            if self.picker_filter_text().is_empty() {
                self.picker_cursor = None;
                self.picker_anchor = None;
            }
            self.delete_input_selection();
            let cursor = self.input_cursor();
            self.active_text_field().insert(cursor, character);
            self.place_input_cursor(cursor + character.len_utf8());
            self.reconcile_picker_selection();
            return;
        }
        let peek_is_writable = self.overlay == Overlay::Peek
            && self.selected_session().is_some_and(|session| {
                session.capabilities.contains(&Capability::Reply)
                    || session.capabilities.contains(&Capability::Respond)
            });
        if peek_is_writable || matches!(self.overlay, Overlay::Composer(_)) {
            self.delete_input_selection();
            let cursor = self.input_cursor();
            self.input.insert(cursor, character);
            if self.input_cursor.is_some() {
                self.input_cursor = Some(cursor + character.len_utf8());
            }
        }
    }

    fn clear_input(&mut self) {
        self.input.clear();
        self.input_cursor = None;
        self.input_anchor = None;
        self.pasted.clear();
        self.reset_draft_view();
    }

    /// Ctrl+V: open the composer if needed and ask for the clipboard image.
    pub fn request_image_paste(&mut self) -> AppAction {
        if self.overlay == Overlay::None {
            self.start_new_session(None);
        }
        if self.draft_accepts_pasted_parts() {
            AppAction::PasteImage
        } else {
            AppAction::None
        }
    }

    /// The new-task composer and a reply: drafts that are expanded on submit.
    fn draft_accepts_pasted_parts(&self) -> bool {
        self.overlay == Overlay::Composer(ComposerMode::NewSession)
            || (self.overlay == Overlay::Peek
                && self
                    .selected_session()
                    .is_some_and(|session| session.capabilities.contains(&Capability::Reply)))
    }

    /// Insert an `[Image #N]` token for a saved clipboard image.
    pub fn attach_image(&mut self, path: PathBuf) {
        if !self.draft_accepts_pasted_parts() {
            return;
        }
        self.edit_draft(DraftEditKind::Single, |app| {
            app.pasted.images.push(path);
            let token = format!("{} ", image_token(app.pasted.images.len()));
            app.insert_input_text(&token);
        });
    }

    fn insert_input_text(&mut self, text: &str) {
        for character in text.chars() {
            self.push_input_inner(character);
        }
    }

    fn submitted_input(&self) -> String {
        self.pasted.expand(self.input.trim())
    }

    fn set_input(&mut self, text: String) {
        self.input = text;
        self.input_cursor = None;
        self.input_anchor = None;
        self.pasted.clear();
        self.reset_draft_view();
    }

    /// Where typing lands in `input`. Only composers have a movable cursor;
    /// peek replies and anything else always edit at the end.
    pub fn input_cursor(&self) -> usize {
        let (text, cursor) = if self.picker_filter_active() {
            (self.picker_filter_text(), self.picker_cursor)
        } else if matches!(self.overlay, Overlay::Composer(_)) {
            (self.input.as_str(), self.input_cursor)
        } else {
            (self.input.as_str(), None)
        };
        match cursor {
            Some(cursor) if text.is_char_boundary(cursor) => cursor,
            _ => text.len(),
        }
    }

    /// Whether the model, session or folder search field has the keyboard.
    pub fn picker_filter_active(&self) -> bool {
        matches!(
            self.overlay,
            Overlay::ModelPicker | Overlay::HiddenPicker | Overlay::DirectoryPicker
        )
    }

    /// The text of the open search field.
    pub fn picker_filter_text(&self) -> &str {
        match self.overlay {
            Overlay::ModelPicker => &self.model_filter,
            Overlay::HiddenPicker => &self.hidden_filter,
            Overlay::DirectoryPicker => &self.directory_filter,
            _ => &self.input,
        }
    }

    pub(crate) fn click_input_cursor(&mut self, cursor: usize) {
        self.stop_draft_motion();
        self.set_input_anchor(None);
        self.place_input_cursor(cursor);
    }

    pub(crate) fn draft_goal_column(&self) -> Option<usize> {
        self.draft_editor.goal_column
    }

    pub(crate) fn draft_cursor_trailing(&self) -> bool {
        self.draft_editor.trailing
    }

    pub(crate) fn draft_top_row(&self) -> usize {
        self.draft_editor.top_row
    }

    pub(crate) fn reset_draft_view(&mut self) {
        self.draft_editor.top_row = 0;
        self.stop_draft_motion();
    }

    fn stop_draft_motion(&mut self) {
        self.draft_editor.goal_column = None;
        self.draft_editor.trailing = false;
        self.draft_editor.run = None;
    }

    pub(crate) fn place_vertical_draft_cursor(
        &mut self,
        offset: usize,
        column: usize,
        trailing: bool,
        top_row: usize,
        extend: bool,
    ) {
        self.draft_editor.run = None;
        self.draft_editor.goal_column = Some(column);
        self.draft_editor.trailing = trailing;
        self.draft_editor.top_row = top_row;
        if !extend {
            self.set_input_anchor(None);
        } else if self.input_selection().is_none() {
            self.set_input_anchor(Some(self.input_cursor()));
        }
        self.place_input_cursor(offset);
    }

    fn place_input_cursor(&mut self, cursor: usize) {
        let inside = (cursor < self.picker_filter_text().len()).then_some(cursor);
        if self.picker_filter_active() {
            self.picker_cursor = inside;
        } else {
            self.input_cursor = inside;
        }
    }

    /// Byte range of the Shift-selected part of the composer draft or search
    /// field.
    pub fn input_selection(&self) -> Option<Range<usize>> {
        let text = self.picker_filter_text();
        let anchor = if self.picker_filter_active() {
            self.picker_anchor
        } else {
            self.input_anchor
        }
        .filter(|anchor| {
            self.input_cursor_movable() && *anchor <= text.len() && text.is_char_boundary(*anchor)
        })?;
        let cursor = self.input_cursor();
        (anchor != cursor).then(|| anchor.min(cursor)..anchor.max(cursor))
    }

    fn set_input_anchor(&mut self, anchor: Option<usize>) {
        if self.picker_filter_active() {
            self.picker_anchor = anchor;
        } else {
            self.input_anchor = anchor;
        }
    }

    /// Remove the selected text, leaving the cursor where it started.
    fn delete_input_selection(&mut self) -> bool {
        let selection = self.input_selection();
        self.set_input_anchor(None);
        let Some(range) = selection else {
            return false;
        };
        self.active_text_field().replace_range(range.clone(), "");
        self.place_input_cursor(range.start);
        true
    }

    /// Whether Shift/Alt/Ctrl+Enter add a line instead of submitting: true in
    /// the new-task composer and while writing a peek reply.
    pub fn draft_accepts_line_breaks(&self) -> bool {
        self.overlay == Overlay::Composer(ComposerMode::NewSession)
            || (self.overlay == Overlay::Peek && !self.input.is_empty())
    }

    /// Turns a `\` right before the cursor into a line break, as Claude Code
    /// does on Enter. Terminals such as Hyper report Shift+Enter as a plain
    /// Enter, so a `\` followed by Return is the only newline they can send.
    pub fn take_backslash_line_break(&mut self) -> bool {
        if !self.draft_accepts_line_breaks()
            || self.input_selection().is_some()
            || !self.input[..self.input_cursor()].ends_with('\\')
        {
            return false;
        }
        self.edit_draft(DraftEditKind::Single, |app| {
            app.pop_input_inner();
            app.push_input_inner('\n');
        });
        true
    }

    /// Whether arrow and Home/End keys move the cursor in the draft or search
    /// field instead of acting on the dashboard.
    pub fn input_cursor_movable(&self) -> bool {
        matches!(self.overlay, Overlay::Composer(_)) || self.picker_filter_active()
    }

    /// Move the cursor and drop any selection. Left/Right with a selection
    /// land on its start/end, as in macOS text fields.
    pub fn move_input_cursor(&mut self, movement: CursorMovement) {
        self.stop_draft_motion();
        if let Some(range) = self.input_selection() {
            match movement {
                CursorMovement::Left => {
                    self.set_input_anchor(None);
                    self.place_input_cursor(range.start);
                    return;
                }
                CursorMovement::Right => {
                    self.set_input_anchor(None);
                    self.place_input_cursor(range.end);
                    return;
                }
                _ => {}
            }
        }
        self.set_input_anchor(None);
        self.step_input_cursor(movement);
    }

    /// Shift+movement: grow or shrink the selection from where it started.
    pub fn extend_input_selection(&mut self, movement: CursorMovement) {
        self.stop_draft_motion();
        if !self.input_cursor_movable() {
            return;
        }
        if self.input_selection().is_none() {
            self.set_input_anchor(Some(self.input_cursor()));
        }
        self.step_input_cursor(movement);
    }

    fn step_input_cursor(&mut self, movement: CursorMovement) {
        if !self.input_cursor_movable() {
            return;
        }
        let target = moved_cursor(self.picker_filter_text(), self.input_cursor(), movement);
        self.place_input_cursor(target);
    }

    /// Cmd+A: select the whole draft or search field.
    pub fn select_all_input(&mut self) {
        self.stop_draft_motion();
        if !self.input_cursor_movable() || self.picker_filter_text().is_empty() {
            return;
        }
        self.set_input_anchor(Some(0));
        self.place_input_cursor(self.picker_filter_text().len());
    }

    /// The selected text as the clipboard should get it: pasted-text tokens
    /// stand for their content, as they do on submit.
    pub fn selected_input_text(&self) -> Option<String> {
        let range = self.input_selection()?;
        let selected = &self.picker_filter_text()[range];
        Some(if self.picker_filter_active() {
            selected.to_owned()
        } else {
            self.pasted.expand(selected)
        })
    }

    /// Cmd+X: remove the selection and return what it held.
    pub fn cut_input_selection(&mut self) -> Option<String> {
        let selected = self.selected_input_text()?;
        self.edit_draft(DraftEditKind::Single, |app| {
            app.delete_input_selection();
            app.reconcile_picker_selection();
        });
        Some(selected)
    }

    /// Option+Delete: delete the word after the cursor.
    pub fn delete_next_word(&mut self) {
        self.edit_draft(DraftEditKind::Single, |app| {
            if !app.input_cursor_movable() {
                return;
            }
            if !app.delete_input_selection() {
                let cursor = app.input_cursor();
                let field = app.active_text_field();
                let boundary = moved_cursor(field, cursor, CursorMovement::WordRight);
                field.replace_range(cursor..boundary, "");
                app.place_input_cursor(cursor);
            }
            app.reconcile_picker_selection();
        });
    }

    /// Delete the character after the cursor (the Delete key).
    pub fn delete_next_input(&mut self) {
        self.edit_draft(DraftEditKind::Single, App::delete_next_input_inner);
    }

    fn delete_next_input_inner(&mut self) {
        if !self.input_cursor_movable() {
            return;
        }
        if !self.delete_input_selection() {
            let cursor = self.input_cursor();
            let field = self.active_text_field();
            if cursor < field.len() {
                field.remove(cursor);
                self.place_input_cursor(cursor);
            }
        }
        self.reconcile_picker_selection();
    }

    /// Insert pasted text as text. A paste never submits, so a clipboard with
    /// many lines becomes one multi-line draft instead of one launch per line.
    /// A long paste into a task or reply shows as `[Pasted ~N lines]`, as in
    /// OpenCode, and is expanded on submit.
    pub fn paste_input(&mut self, text: &str) {
        self.paste_input_as(text, DraftEditKind::Single);
    }

    pub(crate) fn paste_input_burst(&mut self, text: &str) {
        self.paste_input_as(text, DraftEditKind::PasteBurst);
    }

    fn paste_input_as(&mut self, text: &str, kind: DraftEditKind) {
        if matches!(self.overlay, Overlay::Tour { .. }) {
            return;
        }
        let text = normalize_pasted_text(text);
        if text.is_empty() {
            return;
        }
        if self.overlay == Overlay::None {
            self.start_new_session(None);
        }
        self.edit_draft(kind, |app| app.paste_input_inner(text));
    }

    fn paste_input_inner(&mut self, text: String) {
        self.delete_input_selection();
        let lines = text.matches('\n').count() + 1;
        if self.draft_accepts_pasted_parts()
            && (lines >= PASTE_SUMMARY_LINES || text.chars().count() > PASTE_SUMMARY_CHARS)
        {
            let token = self.pasted.add_text(text, lines, &self.input);
            self.insert_input_text(&token);
            return;
        }
        let single_line = self.input_is_single_line();
        for character in text.chars() {
            if single_line && matches!(character, '\n' | '\t') {
                self.push_input_inner(' ');
            } else {
                self.push_input_inner(character);
            }
        }
    }

    /// The model filter, session filter, local rename, and migration name are
    /// one-line fields: a line break or tab can never match or be accepted
    /// there, so a paste turns them into spaces.
    fn input_is_single_line(&self) -> bool {
        matches!(
            self.overlay,
            Overlay::ModelPicker
                | Overlay::Composer(
                    ComposerMode::Filter
                        | ComposerMode::Rename { .. }
                        | ComposerMode::MigrationName { .. }
                        | ComposerMode::VoiceKey(_)
                )
        )
    }

    /// Whether Enter would run a dashboard slash command rather than launch
    /// the draft. Only the command names `submit_new_session` handles count,
    /// so a pasted first line such as an absolute path is still a paste.
    pub fn draft_is_dashboard_command(&self) -> bool {
        if self.overlay != Overlay::Composer(ComposerMode::NewSession) {
            return false;
        }
        let command = self
            .input
            .trim()
            .split(char::is_whitespace)
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        DASHBOARD_COMMANDS.contains(&command.as_str())
    }

    /// Commands the new-task draft could still become, while it is a bare
    /// `/word` with no argument yet.
    pub fn command_suggestions(&self) -> Vec<&'static str> {
        if self.overlay != Overlay::Composer(ComposerMode::NewSession)
            || !self.input.starts_with('/')
            || self.input.contains(char::is_whitespace)
        {
            return Vec::new();
        }
        let typed = self.input.to_ascii_lowercase();
        DASHBOARD_COMMANDS
            .iter()
            .copied()
            .filter(|command| command.starts_with(typed.as_str()))
            .collect()
    }

    pub fn pop_input(&mut self) {
        self.edit_draft(DraftEditKind::Single, App::pop_input_inner);
    }

    fn pop_input_inner(&mut self) {
        if self.picker_filter_active() {
            if !self.delete_input_selection() {
                let cursor = self.input_cursor();
                let field = self.active_text_field();
                if let Some((index, _)) = field[..cursor].char_indices().next_back() {
                    field.remove(index);
                    self.place_input_cursor(index);
                }
            }
            self.reconcile_picker_selection();
        } else if !self.delete_input_selection() {
            let cursor = self.input_cursor();
            if let Some(start) = self.pasted_token_before(cursor) {
                let token = self.input[start..cursor].to_owned();
                self.pasted
                    .texts
                    .retain(|(text_token, _)| *text_token != token);
                self.input.replace_range(start..cursor, "");
                if self.input_cursor.is_some() {
                    self.place_input_cursor(start);
                }
            } else if let Some((index, _)) = self.input[..cursor].char_indices().next_back() {
                self.input.remove(index);
                if self.input_cursor.is_some() {
                    self.place_input_cursor(index);
                }
            }
        }
    }

    /// Start of a pasted image or text token ending at `cursor`, so
    /// Backspace removes a paste in one press.
    fn pasted_token_before(&self, cursor: usize) -> Option<usize> {
        let before = &self.input[..cursor];
        self.pasted
            .tokens()
            .find_map(|token| before.strip_suffix(token.as_str()).map(str::len))
    }

    fn active_text_field(&mut self) -> &mut String {
        match self.overlay {
            Overlay::ModelPicker => &mut self.model_filter,
            Overlay::HiddenPicker => &mut self.hidden_filter,
            Overlay::DirectoryPicker => &mut self.directory_filter,
            _ => &mut self.input,
        }
    }

    fn reconcile_picker_selection(&mut self) {
        match self.overlay {
            Overlay::ModelPicker => self.reconcile_model_selection(),
            Overlay::HiddenPicker => {
                // The search request goes out now; ordering the rows waits
                // for the draw.
                self.note_picker_input();
                let _ = self.picker_needle();
                self.hidden_selection = 0;
                self.hidden_selection_moved = false;
                self.catalog_selected_id = None;
                self.hidden_selection_dirty = true;
            }
            Overlay::DirectoryPicker => self.directory_selection = 0,
            _ => {}
        }
    }

    /// Delete the previous shell-style word in the active text field.
    ///
    /// Terminals report Option+Backspace as Alt+Backspace on macOS. Ctrl+W is
    /// kept as the portable equivalent. Work on Unicode scalar boundaries so
    /// slicing can never split a UTF-8 code point.
    pub fn delete_previous_word(&mut self) {
        self.edit_draft(DraftEditKind::Single, App::delete_previous_word_inner);
    }

    fn delete_previous_word_inner(&mut self) {
        if self.delete_input_selection() {
            self.reconcile_picker_selection();
            return;
        }
        let cursor = self.input_cursor();
        let input = self.active_text_field();
        let boundary = previous_word_boundary(input, cursor);
        input.replace_range(boundary..cursor, "");
        self.after_text_field_delete(boundary);
    }

    /// Delete from the cursor to the beginning of its line. Cmd+Backspace and
    /// Ctrl+U use this path.
    pub fn delete_to_line_start(&mut self) {
        self.edit_draft(DraftEditKind::Single, App::delete_to_line_start_inner);
    }

    fn delete_to_line_start_inner(&mut self) {
        if self.delete_input_selection() {
            self.reconcile_picker_selection();
            return;
        }
        let cursor = self.input_cursor();
        let input = self.active_text_field();
        let boundary = input[..cursor].rfind('\n').map_or(0, |index| index + 1);
        input.replace_range(boundary..cursor, "");
        self.after_text_field_delete(boundary);
    }

    fn after_text_field_delete(&mut self, cursor: usize) {
        if self.picker_filter_active() || self.input_cursor.is_some() {
            self.place_input_cursor(cursor);
        }
        self.reconcile_picker_selection();
    }

    pub fn set_paused(&mut self, paused: BTreeMap<String, u64>) {
        self.paused = paused;
        self.rebuild_group_cache();
    }

    pub fn set_sort_keys(&mut self, sort_keys: BTreeMap<String, u64>) {
        self.sort_keys = sort_keys;
        self.rebuild_group_cache();
    }

    fn directory_sort_key(&self, session: &AgentSession) -> u64 {
        self.sort_keys.get(&session.id).copied().unwrap_or_else(|| {
            session
                .started_at
                .and_then(|started| started.duration_since(SystemTime::UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_millis() as u64)
        })
    }

    /// Swap the selected session with its neighbour in the same group.
    /// `delta` is -1 for up and 1 for down. Persistence is the caller's job.
    pub fn move_selected_session(&mut self, delta: isize) -> AppAction {
        let Some(session) = self.selected_session() else {
            self.set_notice("select a session to move");
            return AppAction::None;
        };
        let session_id = session.id.clone();
        let Some(index) = self.session_indices.get(&session_id).copied() else {
            return AppAction::None;
        };
        let Some(group) = self
            .groups()
            .iter()
            .find(|group| group.sessions.contains(&index))
        else {
            return AppAction::None;
        };
        let paused = group.key == PAUSED_GROUP_KEY;
        if !paused && self.view_mode != ViewMode::Directory {
            self.set_notice(
                "reorder sessions in the directory view (ctrl+s) or in the Paused group",
            );
            return AppAction::None;
        }
        let position = group
            .sessions
            .iter()
            .position(|candidate| *candidate == index)
            .expect("group contains the selected session");
        let Some(target_position) = position
            .checked_add_signed(delta)
            .filter(|target| *target < group.sessions.len())
        else {
            self.set_notice(if delta < 0 {
                "already at the top of its group"
            } else {
                "already at the bottom of its group"
            });
            return AppAction::None;
        };
        let rows = group.sessions.clone();
        let ids: Vec<String> = rows
            .iter()
            .map(|row| self.snapshot.sessions[*row].id.clone())
            .collect();
        let before: Vec<u64> = rows
            .iter()
            .zip(&ids)
            .map(|(row, id)| {
                if paused {
                    self.paused.get(id).copied().unwrap_or(0)
                } else {
                    self.directory_sort_key(&self.snapshot.sessions[*row])
                }
            })
            .collect();
        // Groups sort by descending key with ties in row order. Make keys
        // strictly descending first, so swapping two always moves the rows.
        let mut after = before.clone();
        for index in (0..after.len().saturating_sub(1)).rev() {
            if after[index] <= after[index + 1] {
                after[index] = after[index + 1] + 1;
            }
        }
        after.swap(position, target_position);
        let keys: Vec<(String, u64)> = ids
            .into_iter()
            .zip(before.into_iter().zip(after))
            .filter(|(id, (old, new))| old != new || *id == session_id)
            .map(|(id, (_, new))| (id, new))
            .collect();
        let target = if paused {
            &mut self.paused
        } else {
            &mut self.sort_keys
        };
        for (id, key) in &keys {
            target.insert(id.clone(), *key);
        }
        self.rebuild_group_cache();
        self.select_and_reveal_session(&session_id);
        self.notice = None;
        AppAction::SetSortKeys { paused, keys }
    }

    /// Pause or unpause the selected session and move it into or out of the
    /// bottom Paused group. Persistence is the caller's job.
    pub fn toggle_pause(&mut self) -> AppAction {
        if let Some(group) = self.selected_group() {
            return self.pause_directory(&group);
        }
        let Some(session) = self.selected_session() else {
            self.set_notice("select a session to pause");
            return AppAction::None;
        };
        let session_id = session.id.clone();
        let name = session.name.clone();
        let previous_keys = self.ordered_keys();
        let paused = if self.paused.contains_key(&session_id) {
            self.paused.remove(&session_id);
            false
        } else {
            let paused_at = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;
            self.paused.insert(session_id.clone(), paused_at);
            true
        };
        self.rebuild_group_cache();
        if paused {
            // A paused row is put away: leave the Paused group as it is and
            // move on to the row that slides into its place.
            self.reconcile_selection_near(&previous_keys);
        } else {
            // The row moved groups; keep it selected and on screen even when
            // its new group is collapsed or paged.
            self.select_and_reveal_session(&session_id);
        }
        self.set_notice(if paused {
            format!("paused {name}")
        } else {
            format!("unpaused {name}")
        });
        AppAction::SetPaused { session_id, paused }
    }

    /// Pause every session of the selected directory header. Unpausing is per
    /// session, from the Paused group.
    fn pause_directory(&mut self, group: &Group) -> AppAction {
        if !group.key.starts_with("cwd:") {
            self.set_notice("select a session or a directory to pause");
            return AppAction::None;
        }
        let session_ids: Vec<String> = group
            .sessions
            .iter()
            .map(|index| self.snapshot.sessions[*index].id.clone())
            .collect();
        if session_ids.is_empty() {
            return AppAction::None;
        }
        let previous_keys = self.ordered_keys();
        let paused_at = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        for session_id in &session_ids {
            self.paused.insert(session_id.clone(), paused_at);
        }
        self.rebuild_group_cache();
        self.reconcile_selection_near(&previous_keys);
        let count = session_ids.len();
        self.set_notice(format!(
            "paused {} ({count} session{})",
            group.label,
            if count == 1 { "" } else { "s" }
        ));
        AppAction::SetPausedMany { session_ids }
    }

    pub fn set_notice(&mut self, notice: impl Into<String>) {
        self.notice = Some(notice.into());
    }

    pub fn set_detail(&mut self, session_id: String, detail: String) {
        self.details.insert(session_id, detail);
    }

    pub fn selected_detail(&self) -> Option<&str> {
        let session = self.selected_session()?;
        self.details.get(&session.id).map(String::as_str)
    }

    pub fn filtered(&self, session: &AgentSession) -> bool {
        if !self.scope_allows(&session.cwd) {
            return false;
        }
        if self.filter.is_empty() {
            return true;
        }
        let needle = self.filter.to_ascii_lowercase();
        matches_filter(session, &needle)
    }

    pub fn scope_allows(&self, cwd: &Path) -> bool {
        self.scope == Scope::All || self.scope.allows(self.work_roots.contains(cwd))
    }

    /// Whether the draft being typed belongs in `scope`, so switching to that
    /// view should leave it in place. A draft with no folder follows the highlighted session.
    fn draft_targets_scope(&self, scope: Scope) -> bool {
        let writing = match &self.overlay {
            Overlay::Composer(ComposerMode::NewSession) | Overlay::Peek => true,
            Overlay::None => {
                !self.input.is_empty()
                    || !self.pasted.images.is_empty()
                    || !self.pasted.texts.is_empty()
            }
            _ => false,
        };
        if !writing {
            return false;
        }
        let in_scope = |path: &Path| scope.allows(self.work_roots.contains(path));
        if matches!(self.overlay, Overlay::Peek) {
            return self.selected_session().is_some_and(|s| in_scope(&s.cwd));
        }
        match self.launch_directory() {
            Some(LaunchDirectory::Local(path)) => in_scope(&path),
            Some(LaunchDirectory::Remote { .. }) => scope == Scope::Personal,
            None => self.selected_session().map_or(true, |s| in_scope(&s.cwd)),
        }
    }

    /// Change display scope without changing discovery or provider state.
    /// Reopen a native session only if the switch interrupted one.
    pub fn set_scope(&mut self, scope: Scope, native: Option<String>) -> Option<String> {
        if self.scope == scope {
            return None;
        }
        if self.scope != Scope::All && scope != Scope::All {
            self.set_scope(Scope::All, None);
        }
        let was_native = native.is_some();
        let enabled = scope != Scope::All;
        if enabled {
            let keep = self.draft_targets_scope(scope);
            if keep {
                if let Some(directory @ LaunchDirectory::Local(_)) = self.launch_directory() {
                    if matches!(self.overlay, Overlay::Composer(ComposerMode::NewSession)) {
                        self.launch_directory_override = Some(directory);
                    }
                }
            }
            self.work_return = Some(WorkReturn {
                view_mode: self.view_mode,
                selection: self.selection.clone(),
                filter: self.filter.clone(),
                overlay: if keep {
                    Overlay::None
                } else {
                    self.overlay.clone()
                },
                input: if keep {
                    String::new()
                } else {
                    self.input.clone()
                },
                input_cursor: if keep { None } else { self.input_cursor },
                input_anchor: if keep { None } else { self.input_anchor },
                pasted: if keep {
                    Default::default()
                } else {
                    std::mem::take(&mut self.pasted)
                },
                draft_editor: if keep {
                    Default::default()
                } else {
                    std::mem::take(&mut self.draft_editor)
                },
                dismissed_draft: self.dismissed_draft.take(),
                native_session: native.clone(),
                launch_directory: if keep {
                    None
                } else {
                    self.launch_directory_override.take()
                },
                draft_kept: keep,
            });
            self.filter.clear();
            if !keep {
                self.overlay = Overlay::None;
                self.input.clear();
                self.input_cursor = None;
                self.input_anchor = None;
                self.pasted = Default::default();
            }
        }
        self.scope = scope;
        self.touch_picker();
        self.notice = None;
        self.pending_removal = None;
        self.rebuild_group_cache();
        let target = if enabled {
            let last = match scope {
                Scope::Work => self.last_work_session.clone(),
                _ => self.last_personal_session.clone(),
            };
            native
                .filter(|id| {
                    self.session_by_id(id)
                        .is_some_and(|s| self.scope_allows(&s.cwd))
                })
                .or_else(|| {
                    last.filter(|id| {
                        self.session_by_id(id)
                            .is_some_and(|s| self.scope_allows(&s.cwd))
                    })
                })
                .or_else(|| {
                    self.snapshot
                        .sessions
                        .iter()
                        .find(|s| self.scope_allows(&s.cwd))
                        .map(|s| s.id.clone())
                })
                .filter(|_| was_native)
        } else if let Some(saved) = self.work_return.take() {
            self.view_mode = saved.view_mode;
            self.filter = saved.filter;
            self.dismissed_draft = saved.dismissed_draft;
            if !saved.draft_kept {
                self.selection = saved.selection;
                self.overlay = saved.overlay;
                self.input = saved.input;
                self.input_cursor = saved.input_cursor;
                self.input_anchor = saved.input_anchor;
                self.pasted = saved.pasted;
                self.draft_editor = saved.draft_editor;
                self.launch_directory_override = saved.launch_directory;
            }
            self.rebuild_group_cache();
            saved.native_session
        } else {
            None
        };
        if let Some(id) = &target {
            self.select_and_reveal_session(id);
        }
        self.reconcile_selection();
        target.filter(|id| self.session_by_id(id).is_some())
    }

    fn status_groups(&self) -> Vec<Group> {
        let needle = self.filter.to_ascii_lowercase();
        let mut paused = Vec::new();
        let mut scheduled = Vec::new();
        let mut background = Vec::new();
        let mut grouped: BTreeMap<SessionState, Vec<usize>> = BTreeMap::new();
        for (index, session) in self.snapshot.sessions.iter().enumerate() {
            if !self.scope_allows(&session.cwd)
                || !(needle.is_empty() || matches_filter(session, &needle))
            {
                continue;
            }
            if self.paused.contains_key(&session.id) {
                paused.push(index);
            } else if self.scheduled_only(index) {
                scheduled.push(index);
            } else if session.in_background() {
                background.push(index);
            } else {
                grouped.entry(session.state).or_default().push(index);
            }
        }
        let mut groups = Vec::new();
        let section = |key: String, label: &str, sessions: Vec<usize>| {
            (!sessions.is_empty()).then(|| {
                let (sessions, depths) = self.arrange_tree(sessions);
                Group {
                    key,
                    label: label.into(),
                    sessions,
                    depths,
                }
            })
        };
        for state in SessionState::DISPLAY_ORDER {
            let sessions = grouped.remove(&state).unwrap_or_default();
            groups.extend(section(
                format!("state:{state:?}"),
                state.heading(),
                sessions,
            ));
            if state == SessionState::Working {
                groups.extend(section(
                    "state:Background".into(),
                    "Background",
                    std::mem::take(&mut background),
                ));
            }
        }
        if let Some(group) = self.paused_group(paused) {
            groups.push(group);
        }
        if let Some(group) = self.scheduled_group(scheduled) {
            groups.push(group);
        }
        groups
    }

    fn scheduled_only(&self, index: usize) -> bool {
        let session = &self.snapshot.sessions[index];
        if !session.is_scheduled() {
            return false;
        }
        // A reminder must not put away a parent whose children need attention.
        !self.snapshot.sessions.iter().any(|child| {
            let Some(mut raw) = crate::session_tree::raw_opencode_id(&child.id) else {
                return false;
            };
            let active = child.state == SessionState::NeedsInput
                || (child.state == SessionState::Working && !child.is_scheduled());
            if !active {
                return false;
            }
            for _ in 0..64 {
                let Some(parent) = self.session_parents.get(raw) else {
                    break;
                };
                if Some(parent.as_str()) == crate::session_tree::raw_opencode_id(&session.id) {
                    return true;
                }
                raw = parent;
            }
            false
        })
    }

    fn scheduled_group(&self, mut sessions: Vec<usize>) -> Option<Group> {
        if sessions.is_empty() {
            return None;
        }
        sessions.sort_by_key(|index| {
            let session = &self.snapshot.sessions[*index];
            (project_group_path(&session.cwd), session.name.clone())
        });
        Some(Group {
            key: SCHEDULED_GROUP_KEY.into(),
            label: "Scheduled".into(),
            sessions,
            depths: Vec::new(),
        })
    }

    pub fn toggle_scheduled(&mut self) {
        self.revealed_shelves.remove(SCHEDULED_GROUP_KEY);
        if !self.collapsed.remove(SCHEDULED_GROUP_KEY) {
            self.collapsed.insert(SCHEDULED_GROUP_KEY.into());
        }
        if self
            .groups()
            .iter()
            .any(|group| group.key == SCHEDULED_GROUP_KEY)
        {
            self.selection = Some(SelectionKey::Group(SCHEDULED_GROUP_KEY.into()));
        }
    }

    /// Replace the spawned-session links. Returns whether anything changed.
    pub fn set_session_parents(&mut self, links: HashMap<String, String>) -> bool {
        if self.session_parents == links {
            return false;
        }
        self.session_parents = links;
        self.rebuild_group_cache();
        true
    }

    /// Start following a links file; its current contents apply at once.
    pub fn session_parents_from(&mut self, links: crate::session_tree::ParentLinks) {
        self.parent_links = links;
        self.set_session_parents(self.parent_links.links().clone());
    }

    /// Order one group so a spawned session sits under the session that
    /// started it. A child is only indented under a parent that is in the same
    /// group and the same folder; otherwise it stays a normal row.
    fn arrange_tree(&self, sessions: Vec<usize>) -> (Vec<usize>, Vec<usize>) {
        if self.session_parents.is_empty() {
            return (sessions, Vec::new());
        }
        let by_raw_id: HashMap<&str, usize> = sessions
            .iter()
            .filter_map(|index| {
                let raw = crate::session_tree::raw_opencode_id(&self.snapshot.sessions[*index].id)?;
                Some((raw, *index))
            })
            .collect();
        let parent_of = |index: usize| {
            let session = &self.snapshot.sessions[index];
            let raw = crate::session_tree::raw_opencode_id(&session.id)?;
            let parent = *by_raw_id.get(self.session_parents.get(raw)?.as_str())?;
            (self.directory_group_path(&self.snapshot.sessions[parent])
                == self.directory_group_path(session))
            .then_some(parent)
        };
        if !sessions.iter().any(|index| parent_of(*index).is_some()) {
            return (sessions, Vec::new());
        }
        crate::session_tree::arrange(&sessions, parent_of)
    }

    fn paused_group(&self, mut sessions: Vec<usize>) -> Option<Group> {
        if sessions.is_empty() {
            return None;
        }
        sessions.sort_by(|left, right| {
            let left_at = self
                .paused
                .get(&self.snapshot.sessions[*left].id)
                .copied()
                .unwrap_or(0);
            let right_at = self
                .paused
                .get(&self.snapshot.sessions[*right].id)
                .copied()
                .unwrap_or(0);
            right_at.cmp(&left_at).then(left.cmp(right))
        });
        Some(Group {
            key: PAUSED_GROUP_KEY.into(),
            label: "Paused".into(),
            sessions,
            depths: Vec::new(),
        })
    }

    pub fn load_directory_groups(&mut self) -> anyhow::Result<()> {
        self.directory_groups = crate::directory_groups::DirectoryGroups::load_default()?;
        self.sections_path = crate::sections::Sections::default_path();
        self.reload_sections();
        self.rebuild_group_cache();
        Ok(())
    }

    /// Check a small local settings file at most once a second, never per key.
    pub fn poll_sections(&mut self) -> bool {
        if self
            .sections_checked
            .is_some_and(|at| at.elapsed() < Duration::from_secs(1))
        {
            return false;
        }
        self.sections_checked = Some(Instant::now());
        let path = crate::sections::Sections::default_path();
        let changed = path != self.sections_path;
        self.sections_path = path;
        self.reload_sections_inner(changed)
    }

    fn reload_sections(&mut self) -> bool {
        self.reload_sections_inner(false)
    }

    fn reload_sections_inner(&mut self, force: bool) -> bool {
        let Some(path) = &self.sections_path else {
            return false;
        };
        let bytes = match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => {
                let message = format!("sections config: {error}");
                if self.sections_read_error.as_ref() == Some(&message) {
                    return false;
                }
                self.sections_read_error = Some(message.clone());
                self.set_notice(message);
                return true;
            }
        };
        let recovered = self.sections_read_error.take().is_some();
        if !force && !recovered && self.sections_bytes == bytes {
            return false;
        }
        self.sections_bytes = bytes.clone();
        let parsed = match bytes {
            None => Ok(crate::sections::Sections::default()),
            Some(bytes) => crate::sections::Sections::parse(&bytes),
        };
        match parsed {
            Ok(sections) => self.set_sections(sections),
            Err(error) => self.set_notice(format!("sections config: {error:#}")),
        }
        true
    }

    pub(crate) fn set_sections(&mut self, sections: crate::sections::Sections) {
        if self
            .notice
            .as_ref()
            .is_some_and(|notice| notice.starts_with("sections config:"))
        {
            self.notice = None;
        }
        self.sections = sections;
        self.rebuild_group_cache();
        self.reconcile_selection();
    }

    #[cfg(test)]
    pub(crate) fn use_sections_file(&mut self, path: PathBuf) {
        self.sections_path = Some(path);
        self.reload_sections();
    }

    pub(crate) fn section_heading(&self, group: &Group) -> Option<&str> {
        self.section_headings.get(&group.key).map(String::as_str)
    }

    pub(crate) fn directory_group_path(&self, session: &AgentSession) -> PathBuf {
        if matches!(session.runtime, crate::domain::Runtime::Host) {
            if let Some(path) = self.directory_groups.path(&session.cwd) {
                return path.to_path_buf();
            }
        }
        project_group_path(&session.cwd)
    }

    pub(crate) fn directory_group_label(&self, path: &Path) -> String {
        self.directory_groups
            .label(path)
            .map_or_else(|| abbreviate_home(path), str::to_owned)
    }

    pub(crate) fn directory_groups(&self) -> Vec<Group> {
        let needle = self.filter.to_ascii_lowercase();
        let mut paused = Vec::new();
        let mut scheduled = Vec::new();
        let mut groups: BTreeMap<PathBuf, Vec<usize>> = BTreeMap::new();
        for (index, session) in self.snapshot.sessions.iter().enumerate() {
            if !self.scope_allows(&session.cwd)
                || !(needle.is_empty() || matches_filter(session, &needle))
            {
                continue;
            }
            if self.paused.contains_key(&session.id) {
                paused.push(index);
            } else if self.scheduled_only(index) {
                scheduled.push(index);
            } else {
                groups
                    .entry(self.directory_group_path(session))
                    .or_default()
                    .push(index);
            }
        }
        let mut paths: Vec<_> = groups.into_iter().collect();
        if !self.sections.sections.is_empty() {
            paths.sort_by_cached_key(|(path, _)| {
                self.sections.placement(path).unwrap_or((usize::MAX, 0))
            });
        }
        let mut ordered: Vec<_> = paths
            .into_iter()
            .map(|(path, mut sessions)| {
                // Keep rows still while sessions change state, so replying to one
                // does not move it (and the cursor) elsewhere in its directory.
                sessions.sort_by(|left, right| {
                    let left = &self.snapshot.sessions[*left];
                    let right = &self.snapshot.sessions[*right];
                    self.directory_sort_key(right)
                        .cmp(&self.directory_sort_key(left))
                        .then_with(|| left.id.cmp(&right.id))
                });
                let (sessions, depths) = self.arrange_tree(sessions);
                Group {
                    key: format!("cwd:{}", path.display()),
                    label: self.directory_group_label(&path),
                    sessions,
                    depths,
                }
            })
            .collect();
        if let Some(group) = self.paused_group(paused) {
            ordered.push(group);
        }
        if let Some(group) = self.scheduled_group(scheduled) {
            ordered.push(group);
        }
        ordered
    }

    fn rebuild_snapshot_cache(&mut self) {
        self.session_counts.clear();
        let mut provider_labels = BTreeSet::new();
        for session in &self.snapshot.sessions {
            *self.session_counts.entry(session.state).or_default() += 1;
            provider_labels.insert(session.provider.label().to_owned());
        }
        self.provider_labels = provider_labels.into_iter().collect();
        let mut snapshot_cwds = HashMap::with_capacity(self.snapshot.sessions.len());
        self.session_indices.clear();
        for (index, session) in self.snapshot.sessions.iter().enumerate() {
            self.session_indices.insert(session.id.clone(), index);
            snapshot_cwds.insert(session.id.clone(), session.cwd.clone());
        }
        // Picker preparation depends on membership and cwd, not busy status,
        // activity timestamps or discovery order. Exact maps avoid hash-based
        // compatibility guesses and let equivalent startup refreshes adopt.
        if snapshot_cwds != *self.picker_snapshot_cwds {
            self.picker_snapshot_epoch += 1;
            self.picker_snapshot_cwds = Arc::new(snapshot_cwds);
        }
        self.rebuild_group_cache();
    }

    fn rebuild_group_cache(&mut self) {
        self.group_cache = match self.view_mode {
            ViewMode::Status => self.status_groups(),
            ViewMode::Directory => self.directory_groups(),
        };
        self.section_headings.clear();
        self.group_sections.clear();
        if self.view_mode == ViewMode::Directory && !self.sections.sections.is_empty() {
            let mut previous = None;
            for group in &self.group_cache {
                let Some(path) = group.key.strip_prefix("cwd:") else {
                    continue;
                };
                let section = self
                    .sections
                    .placement(Path::new(path))
                    .map(|(index, _)| index)
                    .unwrap_or(crate::sections::Sections::OTHER);
                self.group_sections.insert(group.key.clone(), section);
                if previous != Some(section) {
                    self.section_headings
                        .insert(group.key.clone(), self.sections.name(section).to_owned());
                }
                previous = Some(section);
            }
        }
        #[cfg(test)]
        {
            self.group_cache_rebuilds += 1;
        }
    }

    fn reconcile_selection(&mut self) {
        let keys = self.selectable_keys();
        if self
            .selection
            .as_ref()
            .is_some_and(|selection| keys.contains(selection))
        {
            return;
        }
        self.selection = keys
            .iter()
            .find(|key| matches!(key, SelectionKey::Session(_)))
            .cloned()
            .or_else(|| keys.first().cloned());
    }

    /// Keep the cursor where the user was working when the selected row
    /// disappears (hidden, deleted, or gone after a refresh): prefer the row
    /// that followed it in the previous list order, then the one before it,
    /// and only then fall back to the top of the list.
    fn reconcile_selection_near(&mut self, previous_keys: &[SelectionKey]) {
        let keys = self.selectable_keys();
        let Some(selection) = self.selection.clone() else {
            return self.reconcile_selection();
        };
        if keys.contains(&selection) {
            return;
        }
        let Some(position) = previous_keys.iter().position(|key| *key == selection) else {
            return self.reconcile_selection();
        };
        let still_listed_session =
            |key: &&SelectionKey| matches!(key, SelectionKey::Session(_)) && keys.contains(key);
        let is_group = |key: &SelectionKey| matches!(key, SelectionKey::Group(_));
        let group_start = previous_keys[..position]
            .iter()
            .rposition(is_group)
            .map_or(0, |index| index + 1);
        let group_end = previous_keys[position + 1..]
            .iter()
            .position(is_group)
            .map_or(previous_keys.len(), |index| position + 1 + index);
        let (before, after) = (&previous_keys[..position], &previous_keys[position + 1..]);
        let (before_in_group, after_in_group) = (
            &previous_keys[group_start..position],
            &previous_keys[position + 1..group_end],
        );
        let neighbour = after_in_group
            .iter()
            .find(still_listed_session)
            .or_else(|| before_in_group.iter().rev().find(still_listed_session))
            .or_else(|| after.iter().find(still_listed_session))
            .or_else(|| before.iter().rev().find(still_listed_session))
            .cloned();
        match neighbour {
            Some(key) => self.selection = Some(key),
            None => self.reconcile_selection(),
        }
    }
}

impl App {
    /// Open the restore picker over the locally hidden registry, newest first.
    pub fn open_hidden_picker(&mut self, records: Vec<HiddenSessionRecord>) {
        self.show_restore_picker(records, false);
    }

    /// Open the restore picker over the hidden registry while the providers'
    /// saved sessions load; `add_restorable_sessions` merges them in.
    pub fn open_restore_picker(&mut self, records: Vec<HiddenSessionRecord>) {
        self.show_restore_picker(records, true);
    }

    fn show_restore_picker(&mut self, mut records: Vec<HiddenSessionRecord>, loading: bool) {
        if records.is_empty() && !loading {
            self.set_notice("no sessions are hidden locally");
            return;
        }
        records.sort_by(|left, right| right.hidden_at_ms.cmp(&left.hidden_at_ms));
        self.hidden_ids = Arc::new(records.iter().map(|record| record.id.clone()).collect());
        self.hidden_candidates = records.into_iter().map(Arc::new).collect();
        self.restorable.clear();
        self.transcripts_lower.clear();
        self.text_rank_cache.replace(None);
        self.touch_candidates();
        self.open_candidates.clear();
        if loading {
            let mut open = self
                .snapshot
                .sessions
                .iter()
                .filter(|session| !self.hidden_ids.contains(&session.id))
                .map(|session| HiddenSessionRecord {
                    id: session.id.clone(),
                    provider: Some(session.provider.clone()),
                    name: Some(session.name.clone()),
                    hidden_at_ms: session
                        .updated_at
                        .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
                        .map_or(0, |elapsed| elapsed.as_millis() as u64),
                })
                .collect::<Vec<_>>();
            open.sort_by_key(|record| std::cmp::Reverse(record.hidden_at_ms));
            self.open_candidates = open.into_iter().map(Arc::new).collect();
        }
        self.picker_load_generation += 1;
        self.provisional_inventory = None;
        self.priority_metadata = None;
        self.priority_view = None;
        self.opening_catalog_mutations.clear();
        self.unprojected_answer = None;
        self.choices_cache.replace(None);
        self.catalog_selected_id = None;
        self.catalog_positions = self
            .open_candidates
            .iter()
            .enumerate()
            .map(|(n, r)| (r.id.clone(), (true, n)))
            .chain(
                self.hidden_candidates
                    .iter()
                    .enumerate()
                    .map(|(n, r)| (r.id.clone(), (false, n))),
            )
            .collect();
        self.restorable_loading = loading;
        self.restorable_text_loading =
            !self.history_indices.is_empty() && !self.history_index_ready;
        self.hidden_filter.clear();
        self.hidden_selection = 0;
        self.hidden_selection_moved = false;
        self.picker_now_ms = now_ms();
        self.notice = None;
        self.hidden_picker_from_composer =
            self.overlay == Overlay::Composer(ComposerMode::NewSession);
        self.overlay = Overlay::HiddenPicker;
        self.touch_picker();
        self.warm_picker_search();
    }

    pub fn picker_load_generation(&self) -> u64 {
        self.picker_load_generation
    }

    pub(crate) fn picker_inventory_seed(&self) -> PickerInventorySeed {
        let started = Instant::now();
        let seed = PickerInventorySeed {
            generation: self.picker_load_generation,
            candidates_epoch: self.candidates_epoch.get(),
            snapshot_epoch: self.picker_snapshot_epoch,
            open: self.open_candidates.clone(),
            hidden: self.hidden_candidates.clone(),
            hidden_ids: self.hidden_ids.clone(),
            snapshot_cwds: self.picker_snapshot_cwds.clone(),
            restorable: self.restorable.clone(),
            transcripts: self.transcripts_lower.clone(),
            positions: BTreeMap::new(),
            positions_pending: true,
        };
        crate::perf!(
            "picker-inventory-seed",
            "rows={} took={:?}",
            seed.open.len() + seed.hidden.len(),
            started.elapsed()
        );
        seed
    }

    /// Swap prebuilt containers, without scanning/ranking the inventory. The
    /// caller returns the displaced containers to the worker for destruction.
    pub(crate) fn adopt_picker_inventory(
        &mut self,
        prepared: &mut PreparedPickerInventory,
    ) -> bool {
        self.adopt_inventory(prepared, false)
    }

    pub(crate) fn adopt_provisional_inventory(
        &mut self,
        prepared: &mut PreparedPickerInventory,
    ) -> bool {
        if let Some(view) = &self.priority_view {
            let current = view.needle == self.hidden_filter.to_ascii_lowercase()
                && self
                    .picker_search
                    .borrow()
                    .as_ref()
                    .map_or(true, |search| search.generation() == view.generation);
            if current
                && view
                    .ids
                    .iter()
                    .any(|id| !prepared.seed.restorable.contains_key(id))
            {
                crate::perf!(
                    "picker-inventory-reject",
                    "weaker provisional would remove current FAST metadata generation={}",
                    view.generation
                );
                return false;
            }
        }
        self.adopt_inventory(prepared, true)
    }

    pub(crate) fn take_inventory_rebase(&mut self) -> Option<PickerInventoryRebase> {
        let provisional = self.provisional_inventory.as_mut()?;
        if provisional.generation != self.picker_load_generation || !self.restorable_loading {
            return None;
        }
        Some(PickerInventoryRebase {
            generation: self.picker_load_generation,
            candidates_epoch: self.candidates_epoch.get(),
            snapshot_epoch: self.picker_snapshot_epoch,
            snapshot_cwds: self.picker_snapshot_cwds.clone(),
            mutations: std::mem::take(&mut provisional.mutations),
        })
    }

    fn adopt_inventory(
        &mut self,
        prepared: &mut PreparedPickerInventory,
        provisional: bool,
    ) -> bool {
        let seed = &mut prepared.seed;
        let own_provisional = self.provisional_inventory.as_ref().is_some_and(|lineage| {
            lineage.generation == seed.generation
                && lineage.base_candidates_epoch == seed.candidates_epoch
                && lineage.base_snapshot_epoch == seed.snapshot_epoch
                && lineage.adopted_epoch == self.candidates_epoch.get()
        });
        if self.overlay != Overlay::HiddenPicker
            || !self.restorable_loading
            || seed.generation != self.picker_load_generation
            || (seed.candidates_epoch != self.candidates_epoch.get() && !own_provisional)
            || seed.snapshot_epoch != self.picker_snapshot_epoch
        {
            crate::perf!(
                "picker-inventory-reject",
                "overlay={:?} loading={} generation={}/{} candidates={}/{} snapshot={}/{}",
                self.overlay,
                self.restorable_loading,
                seed.generation,
                self.picker_load_generation,
                seed.candidates_epoch,
                self.candidates_epoch.get(),
                seed.snapshot_epoch,
                self.picker_snapshot_epoch
            );
            return false;
        }
        let started = Instant::now();
        let selected = self
            .choices_cache
            .borrow()
            .as_ref()
            .and_then(|cache| cache.order.get(self.hidden_selection))
            .map(|&position| self.candidate_at(position).id.clone());
        std::mem::swap(&mut self.open_candidates, &mut seed.open);
        std::mem::swap(&mut self.hidden_candidates, &mut seed.hidden);
        std::mem::swap(&mut self.restorable, &mut seed.restorable);
        std::mem::swap(&mut self.transcripts_lower, &mut seed.transcripts);
        std::mem::swap(&mut self.catalog_positions, &mut seed.positions);
        if self.catalog_selected_id.is_none() {
            self.catalog_selected_id = selected;
        }
        std::mem::swap(
            &mut *self.text_rank_cache.borrow_mut(),
            &mut prepared.retired_text,
        );
        std::mem::swap(
            &mut *self.choices_cache.borrow_mut(),
            &mut prepared.retired_choices,
        );
        self.touch_candidates();
        if let Some((epoch, _)) = &mut prepared.labels {
            *epoch = self.candidates_epoch.get();
        }
        std::mem::swap(
            &mut *self.label_haystacks.borrow_mut(),
            &mut prepared.labels,
        );
        self.hidden_selection_dirty = true;
        self.provisional_inventory = if provisional {
            Some(ProvisionalInventory {
                generation: seed.generation,
                base_candidates_epoch: seed.candidates_epoch,
                base_snapshot_epoch: seed.snapshot_epoch,
                adopted_epoch: self.candidates_epoch.get(),
                mutations: BTreeMap::new(),
            })
        } else {
            None
        };
        if !provisional {
            self.priority_metadata = None;
            self.priority_view = None;
            self.opening_catalog_mutations.clear();
        }
        crate::perf!(
            "picker-inventory-adopt",
            "provisional={} took={:?}",
            provisional,
            started.elapsed()
        );
        true
    }

    /// Synchronous convenience for callers with a complete inventory. The
    /// terminal uses merge_initial_batch and finishes only after its queue drains.
    pub fn add_restorable_sessions(&mut self, sessions: Vec<RestorableSession>, errors: &[String]) {
        if self.overlay != Overlay::HiddenPicker || !self.restorable_loading {
            return;
        }
        let mut sessions = sessions.into_iter().peekable();
        while sessions.peek().is_some() {
            self.merge_initial_batch(&mut sessions);
        }
        self.finish_restorable_load(errors);
        self.settle_hidden_selection();
    }

    /// Keep initial provider order and first-wins duplicates, but do no more
    /// than one tick's inventory work. Loading/empty/error state is finalized
    /// separately, never at a temporarily empty intermediate batch.
    pub fn merge_initial_batch(
        &mut self,
        sessions: impl Iterator<Item = RestorableSession>,
    ) -> usize {
        if self.overlay != Overlay::HiddenPicker || !self.restorable_loading {
            return 0;
        }
        self.merge_restorable_batch(sessions, true)
    }

    pub fn finish_restorable_load(&mut self, errors: &[String]) {
        if self.overlay != Overlay::HiddenPicker || !self.restorable_loading {
            return;
        }
        self.restorable_merges.set(self.restorable_merges.get() + 1);
        self.restorable_loading = false;
        if !errors.is_empty() {
            self.set_notice(format!(
                "could not list every saved session: {}",
                errors.join("; ")
            ));
        }
        if self.hidden_candidates.is_empty() && self.open_candidates.is_empty() {
            self.overlay = Overlay::None;
            self.hidden_filter.clear();
            if errors.is_empty() {
                self.set_notice("no hidden or older sessions to restore");
            }
        }
    }

    pub fn picker_history_indices(&self) -> Vec<crate::history_index::HistoryIndex> {
        self.history_indices.clone()
    }

    /// Catalog deltas are computed by the restorable worker. One UI tick merges
    /// at most 64 new/changed rows, with direct position lookup, not an inventory
    /// scan. Text-index and schema notifications alone never rebuild these rows.
    pub fn merge_catalog_batch(
        &mut self,
        sessions: impl Iterator<Item = RestorableSession>,
    ) -> usize {
        if self.overlay != Overlay::HiddenPicker {
            return 0;
        }
        self.merge_restorable_batch(sessions, false)
    }

    fn merge_restorable_batch(
        &mut self,
        sessions: impl Iterator<Item = RestorableSession>,
        initial: bool,
    ) -> usize {
        // Read the displayed order, without triggering a full rank just to
        // remember the cursor. Only retain this ID if something actually changes.
        let selected = self
            .choices_cache
            .borrow()
            .as_ref()
            .and_then(|cache| cache.order.get(self.hidden_selection))
            .map(|&position| self.candidate_at(position).id.clone());
        let mut changed_positions = Vec::new();
        let mut changed = 0;
        for mut session in sessions.take(64) {
            let old = self.restorable.get(&session.id);
            if initial && old.is_some() {
                continue;
            }
            if !initial
                && old.is_some_and(|old| {
                    old.name == session.name
                        && old.cwd == session.cwd
                        && old.updated_at_ms == session.updated_at_ms
                })
            {
                continue;
            }
            let position = self.catalog_positions.get(&session.id).copied();
            if initial
                && position.is_none()
                && !self.hidden_ids.contains(&session.id)
                && self.snapshot_contains(&session.id)
            {
                continue;
            }
            if session.transcript.is_empty() {
                if let Some(old) = self.restorable.get_mut(&session.id) {
                    session.transcript = std::mem::take(&mut old.transcript);
                }
            } else {
                self.transcripts_lower
                    .insert(session.id.clone(), session.transcript.to_ascii_lowercase());
            }
            let (open, position) = match position {
                Some((open, position)) => {
                    let rows = if open {
                        &mut self.open_candidates
                    } else {
                        &mut self.hidden_candidates
                    };
                    let record = Arc::make_mut(&mut rows[position]);
                    record.name = Some(session.name.clone());
                    record.provider = Some(session.provider.clone());
                    // Initial metadata used to rename hidden rows without
                    // changing their registry order/activity timestamp.
                    if !initial {
                        record.hidden_at_ms = session.updated_at_ms;
                    }
                    (open, position)
                }
                None => {
                    let position = self.hidden_candidates.len();
                    self.hidden_candidates.push(Arc::new(HiddenSessionRecord {
                        id: session.id.clone(),
                        provider: Some(session.provider.clone()),
                        name: Some(session.name.clone()),
                        hidden_at_ms: session.updated_at_ms,
                    }));
                    self.catalog_positions
                        .insert(session.id.clone(), (false, position));
                    (false, position)
                }
            };
            changed_positions.push(if open {
                position
            } else {
                self.open_candidates.len() + position
            });
            if !initial {
                if let Some(provisional) = &mut self.provisional_inventory {
                    provisional
                        .mutations
                        .insert(session.id.clone(), session.clone());
                } else if self.restorable_loading {
                    self.opening_catalog_mutations
                        .insert(session.id.clone(), session.clone());
                }
            }
            self.restorable.insert(session.id.clone(), session);
            changed += 1;
        }
        if changed > 0 {
            if self.catalog_selected_id.is_none() {
                self.catalog_selected_id = selected;
            }
            self.text_rank_cache.replace(None);
            self.update_candidate_labels(&changed_positions);
            self.hidden_selection_dirty = true;
        }
        changed
    }

    /// Existing labels stay valid when a batch only appends/renames candidates.
    /// Rebuild at most the changed 64 labels rather than all provider history.
    fn update_candidate_labels(&self, positions: &[usize]) {
        let previous_epoch = self.candidates_epoch.get();
        self.touch_candidates();
        let can_update = self
            .label_haystacks
            .borrow()
            .as_ref()
            .is_some_and(|(epoch, _)| *epoch == previous_epoch);
        if !can_update {
            return;
        }
        let labels: Vec<_> = positions
            .iter()
            .map(|&position| (position, self.label_haystack(self.candidate_at(position))))
            .collect();
        if let Some((epoch, hay)) = self.label_haystacks.borrow_mut().as_mut() {
            hay.resize_with(
                self.open_candidates.len() + self.hidden_candidates.len(),
                String::new,
            );
            for (position, label) in labels {
                hay[position] = label;
            }
            *epoch = self.candidates_epoch.get();
        }
    }

    /// Direct convenience entry point for callers without an index worker.
    pub fn set_history_index(&mut self, index: Option<crate::history_index::HistoryIndex>) {
        self.apply_history_index_update(
            index.map(crate::history_index::HistoryIndex::observe_update),
        );
    }

    /// Text/readiness/schema notifications invalidate answers, never the
    /// candidate inventory. The restorable worker loads catalog changes and
    /// sends bounded deltas separately. Keep the current answer on screen.
    pub(crate) fn apply_history_index_update(
        &mut self,
        update: Option<crate::history_index::HistoryIndexUpdate>,
    ) {
        let known = update.as_ref().and_then(|update| {
            self.history_indices
                .iter()
                .position(|known| known == &update.index)
        });
        if let (Some(update), Some(position)) = (update.as_ref(), known) {
            self.history_states[position] = update.state.clone();
            self.history_index_ready = self.history_states.iter().all(|state| state.ready);
            self.restorable_text_loading = !self.history_index_ready;
            if let Some(search) = self.picker_search.borrow_mut().as_mut() {
                search.forget();
            } else {
                *self.indexed_matches.borrow_mut() = None;
            }
            self.text_rank_cache.replace(None);
            self.touch_picker();
            return;
        }
        self.settle_hidden_selection();
        let selected = self
            .hidden_choice_at(self.hidden_selection)
            .map(|r| r.id.clone());
        if let Some(update) = update {
            self.history_indices.push(update.index);
            self.history_states.push(update.state);
        } else {
            self.history_indices.clear();
            self.history_states.clear();
        }
        self.history_index_ready = self.history_states.iter().all(|state| state.ready);
        *self.indexed_matches.borrow_mut() = None;
        if let Some(search) = self.picker_search.borrow_mut().as_mut() {
            search.forget();
        }
        self.text_rank_cache.replace(None);
        self.touch_picker();
        self.restorable_text_loading =
            !self.history_indices.is_empty() && !self.history_index_ready;
        // Keep the selected session when an asynchronous refresh adds matches
        // ahead of it, rather than letting Enter act on a different row.
        self.reconcile_hidden_selection();
        if let Some(id) = selected {
            if let Some(position) = self.hidden_choice_position(&id) {
                self.hidden_selection = position;
            }
        }
    }

    pub fn priority_metadata_pending(&self) -> bool {
        self.restorable_loading
            && self
                .priority_metadata
                .as_ref()
                .is_some_and(|pending| !pending.rows.is_empty())
    }

    /// Hydrate only actual current FAST hits. Every outer tick yields after
    /// at most 64 rows; the global catalog/fresh provider can remain blocked.
    fn poll_priority_metadata(&mut self) -> bool {
        let Some(mut pending) = self.priority_metadata.take() else {
            return false;
        };
        if self.overlay != Overlay::HiddenPicker
            || !self.restorable_loading
            || pending.load_generation != self.picker_load_generation
        {
            return false;
        }
        // Synchronize typed query/scope before accepting a queued generation,
        // including when input changed since the last draw.
        let _ = self.picker_needle();
        let current = pending.needle == self.hidden_filter.to_ascii_lowercase()
            && self.picker_search.borrow().as_ref().map_or(true, |search| {
                search.generation() == pending.generation
                    && search.requested() == Some(pending.needle.as_str())
            });
        if !current {
            return false;
        }
        let before = self.candidates_epoch.get();
        let snapshot_epoch = self.picker_snapshot_epoch;
        let count = pending.rows.len().min(64);
        let started = Instant::now();
        let rows: Vec<_> = pending.rows.drain(..count).collect();
        let ids: Vec<_> = rows.iter().map(|row| row.id.clone()).collect();
        let changed = self.merge_initial_batch(rows.into_iter());
        if let Some(view) = self
            .priority_view
            .as_mut()
            .filter(|view| view.generation == pending.generation && view.needle == pending.needle)
        {
            view.ids.extend(ids);
        } else {
            self.priority_view = Some(PriorityPickerView {
                generation: pending.generation,
                needle: pending.needle.clone(),
                ids: ids.into_iter().collect(),
            });
        }
        if changed > 0 {
            if let Some(lineage) = &mut self.provisional_inventory {
                // Never bless a real Catalog mutation as our own append.
                if lineage.generation == self.picker_load_generation
                    && lineage.adopted_epoch == before
                {
                    lineage.adopted_epoch = self.candidates_epoch.get();
                }
            } else {
                self.provisional_inventory = Some(ProvisionalInventory {
                    generation: self.picker_load_generation,
                    base_candidates_epoch: before,
                    base_snapshot_epoch: snapshot_epoch,
                    adopted_epoch: self.candidates_epoch.get(),
                    mutations: std::mem::take(&mut self.opening_catalog_mutations),
                });
            }
        }
        crate::perf!(
            "picker-priority-metadata",
            "generation={} needle={:?} consumed={} changed={} remaining={} loading={} took={:?}",
            pending.generation,
            pending.needle,
            count,
            changed,
            pending.rows.len(),
            self.restorable_loading,
            started.elapsed()
        );
        if !pending.rows.is_empty() {
            self.priority_metadata = Some(pending);
        }
        changed > 0
    }

    /// Search every history index once per filter and keep the best hit per
    /// session; `read` then looks up one session's hit.
    fn indexed_hit<R>(
        &self,
        id: &str,
        needle: &str,
        read: impl FnOnce(&crate::history_index::SearchHit) -> R,
    ) -> Option<R> {
        if self.history_indices.is_empty() {
            return None;
        }
        let mut cached = self.indexed_matches.borrow_mut();
        if self.picker_search.borrow().is_some() {
            // The worker fills the cache; the UI thread never queries.
            return cached
                .as_ref()
                .filter(|(query, _)| query.as_str() == needle)?
                .1
                .get(id)
                .map(read);
        }
        if cached.as_ref().map(|(query, _)| query.as_str()) != Some(needle) {
            let mut matches: BTreeMap<String, crate::history_index::SearchHit> = BTreeMap::new();
            for index in &self.history_indices {
                match index.search(needle) {
                    Ok(found) => {
                        for (id, hit) in found {
                            match matches.get(&id) {
                                Some(previous) if previous.rank() <= hit.rank() => {}
                                _ => {
                                    matches.insert(id, hit);
                                }
                            }
                        }
                    }
                    Err(error) => crate::perf!("history-search", "failed: {error:#}"),
                }
            }
            *cached = Some((needle.to_owned(), matches));
        }
        cached.as_ref()?.1.get(id).map(read)
    }

    /// Search message text on a worker thread from now on, so typing never
    /// waits for the index.
    pub fn enable_async_picker_search(&mut self) {
        *self.picker_search.borrow_mut() = Some(crate::picker_search::PickerSearch::start());
    }

    /// Take finished searches into the picker. `true` when the rows changed.
    /// A fast answer is shown at once. The full-depth one that follows it can
    /// rank sessions above ones already on screen, so it waits until the user
    /// has paused or until it would leave the visible rows as they are.
    pub fn poll_picker_search(&mut self) -> bool {
        let answers = self
            .picker_search
            .borrow_mut()
            .as_mut()
            .map(|search| search.poll())
            .unwrap_or_default();
        self.apply_picker_poll(answers)
    }

    fn apply_picker_poll(&mut self, answers: Vec<crate::picker_search::Done>) -> bool {
        let mut changed = false;
        let mut batch: Option<crate::picker_search::Done> = None;
        for mut done in answers {
            if !self.picker_answer_is_current(&done) {
                continue;
            }
            if let Some(mut earlier) = batch.take() {
                // A cumulative map cannot lose a hit that made the earlier
                // answer projectable. For replacing maps, keep the existing
                // visible fallback when the newer answer is unprojectable.
                if !done.refinement
                    && done.error.is_none()
                    && earlier.generation == done.generation
                    && earlier.needle == done.needle
                    && !earlier.complete
                    && earlier.matches.len() <= done.matches.len()
                    && earlier
                        .matches
                        .keys()
                        .all(|id| done.matches.contains_key(id))
                {
                    earlier.metadata.append(&mut done.metadata);
                    done.metadata = earlier.metadata;
                } else {
                    changed |= self.apply_picker_batch(earlier, false);
                }
            }
            if done.refinement {
                self.deferred_refinement = Some(done);
            } else if done.error.is_some() {
                changed |= self.apply_picker_answer(done);
            } else {
                // Filter against the originating envelope, not a later union.
                done.metadata
                    .retain(|row| done.matches.contains_key(&row.id));
                batch = Some(done);
            }
        }
        let projected_last = batch.is_some_and(|done| self.apply_picker_batch(done, true));
        changed |= projected_last;
        changed |= self.poll_priority_metadata();
        changed |= self.project_pending_picker_answer();
        if projected_last {
            self.settle_hidden_selection();
        }
        changed | self.apply_ready_refinement()
    }

    fn apply_picker_batch(
        &mut self,
        mut done: crate::picker_search::Done,
        defer_order: bool,
    ) -> bool {
        // Initial hydration has always been first-wins; a newer rank/snippet
        // map is not newer metadata authority. Fresh Catalog/Final still win.
        let mut seen = HashSet::with_capacity(done.metadata.len());
        done.metadata.retain(|row| seen.insert(row.id.clone()));
        self.apply_picker_answer_with_selection(done, defer_order)
    }

    /// Reproject only after the inventory or its EOF state changed. A rejected
    /// partial must not repeatedly scan all labels on otherwise idle UI ticks.
    fn project_pending_picker_answer(&mut self) -> bool {
        let Some((epoch, loading, done)) = self.unprojected_answer.take() else {
            return false;
        };
        if !self.picker_answer_is_current(&done) {
            return false;
        }
        if epoch == self.candidates_epoch.get() && loading == self.restorable_loading {
            self.unprojected_answer = Some((epoch, loading, done));
            return false;
        }
        if done.refinement {
            self.deferred_refinement = Some(done);
            self.apply_ready_refinement()
        } else {
            self.apply_picker_answer(done)
        }
    }

    fn picker_answer_is_current(&self, done: &crate::picker_search::Done) -> bool {
        self.picker_search
            .borrow()
            .as_ref()
            .map_or(true, |search| search.accepts(done))
    }

    fn apply_picker_answer(&mut self, done: crate::picker_search::Done) -> bool {
        self.apply_picker_answer_with_selection(done, false)
    }

    fn apply_picker_answer_with_selection(
        &mut self,
        mut done: crate::picker_search::Done,
        defer_order: bool,
    ) -> bool {
        if !done.metadata.is_empty() {
            let _ = self.picker_needle();
        }
        if !self.picker_answer_is_current(&done) {
            return false;
        }
        if let Some(error) = &done.error {
            self.unprojected_answer = None;
            self.set_notice(error.clone());
            return true;
        }
        if self.overlay == Overlay::HiddenPicker
            && self.restorable_loading
            && !done.metadata.is_empty()
            && done.needle == self.hidden_filter.to_ascii_lowercase()
        {
            // The worker validated provider/root namespaces. Do not hydrate
            // extra IDs from a payload that is not part of this answer map.
            done.metadata
                .retain(|row| done.matches.contains_key(&row.id));
            let rows = std::mem::take(&mut done.metadata);
            if !rows.is_empty() {
                if let Some(pending) = self.priority_metadata.as_mut().filter(|pending| {
                    pending.generation == done.generation
                        && pending.load_generation == self.picker_load_generation
                        && pending.needle == done.needle
                }) {
                    pending.rows.extend(rows);
                } else {
                    self.priority_metadata = Some(PriorityPickerMetadata {
                        generation: done.generation,
                        load_generation: self.picker_load_generation,
                        needle: done.needle.clone(),
                        rows: rows.into(),
                    });
                }
            }
        }
        // Neither a partial nor a complete SQL map proves a true empty picker
        // before inventory EOF. Retain valid matches for IDs arriving later.
        if !done.complete || self.restorable_loading {
            let visible = self.with_label_haystacks(|hay| {
                self.open_candidates
                    .iter()
                    .chain(&self.hidden_candidates)
                    .enumerate()
                    .any(|(position, record)| {
                        self.picker_record_eligible(record)
                            && (done.matches.contains_key(&record.id)
                                || hay[position].contains(&done.needle)
                                || self.transcript_hit(&record.id, &done.needle).is_some())
                    })
            });
            if !visible {
                self.unprojected_answer =
                    Some((self.candidates_epoch.get(), self.restorable_loading, done));
                return false;
            }
        }
        crate::perf!(
            "picker-search",
            "{:?} {} in {:?}: {} sessions",
            done.needle,
            if done.refinement {
                "full answer"
            } else if done.complete {
                "answered"
            } else {
                "first answer"
            },
            done.elapsed,
            done.matches.len()
        );
        self.settle_hidden_selection();
        let selected = self
            .hidden_choice_at(self.hidden_selection)
            .map(|record| record.id.clone());
        // Resolving the displayed cursor calls picker_needle; a scope/removal
        // inventory update may have superseded this answer during that lookup.
        if !self.picker_answer_is_current(&done) {
            return false;
        }
        self.unprojected_answer = None;
        if self.notice.as_deref().is_some_and(|notice| {
            notice == "Searching…" || notice.starts_with("History search failed:")
        }) {
            self.notice = None;
        }
        self.picker_answer_generation = Some(done.generation);
        *self.indexed_matches.borrow_mut() = Some((done.needle, done.matches));
        self.text_rank_cache.replace(None);
        self.touch_picker();
        // A cursor the user has not moved stays on the best match; only one
        // they moved follows its row through a reorder.
        let selected = if self.hidden_selection_moved {
            selected
        } else {
            self.hidden_selection = 0;
            None
        };
        if defer_order {
            // Rank the latest answer and this tick's hydrated rows together.
            self.catalog_selected_id = selected;
            self.hidden_selection_dirty = true;
            return true;
        }
        self.reconcile_hidden_selection();
        if let Some(id) = selected {
            if let Some(position) = self.hidden_choice_position(&id) {
                self.hidden_selection = position;
            }
        }
        true
    }

    /// Apply the held full-depth answer once it cannot surprise the user.
    fn apply_ready_refinement(&mut self) -> bool {
        let Some(done) = self.deferred_refinement.as_ref() else {
            return false;
        };
        let wanted = self
            .picker_search
            .borrow()
            .as_ref()
            .is_some_and(|search| search.accepts(done));
        if !wanted {
            self.deferred_refinement = None;
            return false;
        }
        let idle = self.picker_last_input.get().elapsed() >= REFINEMENT_IDLE;
        if !idle && !self.refinement_keeps_visible_rows() {
            return false;
        }
        let Some(done) = self.deferred_refinement.take() else {
            return false;
        };
        self.apply_picker_answer(done)
    }

    /// Compare the actual selected page and the page that would contain its
    /// selected ID after refinement. Temporarily move (not clone) the proposed
    /// answers into the ranking input. No previous-answer ranks may leak in.
    fn refinement_keeps_visible_rows(&mut self) -> bool {
        let Some(done) = self.deferred_refinement.as_ref() else {
            return true;
        };
        let key = (
            done.generation,
            self.picker_epoch.get(),
            self.hidden_selection,
            self.hidden_picker_rows,
        );
        if let Some((cached_key, result)) = self.refinement_check {
            if cached_key == key {
                return result;
            }
        }
        let mut done = self.deferred_refinement.take().unwrap();
        let visible = self.hidden_rows_per_page(self.hidden_picker_rows).max(1);
        let start = (self.hidden_selection / visible) * visible;
        let before: Vec<String> = self
            .hidden_choices_window(start, visible)
            .iter()
            .map(|record| record.id.clone())
            .collect();
        let selected = self
            .hidden_choice_at(self.hidden_selection)
            .map(|r| r.id.clone());
        let needle = done.needle.clone();
        let previous = self
            .indexed_matches
            .replace(Some((needle.clone(), std::mem::take(&mut done.matches))));
        let ranks = self.text_rank_cache.replace(None);
        let order = self.compute_choice_order(&needle);
        let selected_position = selected.as_ref().and_then(|id| {
            order
                .iter()
                .position(|&pos| &self.candidate_at(pos).id == id)
        });
        let new_start = selected_position.map_or(start, |position| (position / visible) * visible);
        let after: Vec<String> = order
            .iter()
            .skip(new_start)
            .take(visible)
            .map(|&position| self.candidate_at(position).id.clone())
            .collect();
        let proposed = self.indexed_matches.replace(previous).unwrap();
        done.matches = proposed.1;
        self.text_rank_cache.replace(ranks);
        let unchanged = after.starts_with(&before);
        self.deferred_refinement = Some(done);
        self.refinement_check = Some((key, unchanged));
        unchanged
    }

    pub fn has_history_indices(&self) -> bool {
        !self.history_indices.is_empty()
    }

    /// Read the index files ahead of the first search, so typing in the
    /// picker does not wait on the disk. Cheap to call repeatedly.
    pub fn warm_picker_search(&self) {
        if let Some(search) = self.picker_search.borrow_mut().as_mut() {
            if !self.history_indices.is_empty() {
                search.warm_paths(
                    &self.history_indices,
                    self.history_states
                        .iter()
                        .filter(|state| state.v2)
                        .map(|state| state.path.as_path()),
                );
            }
        }
    }

    /// Whether a search the picker asked for has not come back yet.
    pub fn picker_search_pending(&self) -> bool {
        // SQL completion is not picker completion while eligible IDs still arrive.
        self.restorable_loading
            || self.priority_metadata_pending()
            || self.unprojected_answer.is_some()
            || self.deferred_refinement.is_some()
            || self
                .picker_search
                .borrow()
                .as_ref()
                .is_some_and(|search| search.awaiting_final())
    }

    fn note_picker_input(&self) {
        crate::history_index::note_interactive_search();
        self.picker_last_input.set(Instant::now());
    }

    /// The text the picker's rows currently answer. It is the typed filter,
    /// except that while a text search is still running the previous answer
    /// stays on screen instead of an empty or half-filtered list.
    fn picker_needle(&self) -> String {
        let typed = self.hidden_filter.to_ascii_lowercase();
        let mut search = self.picker_search.borrow_mut();
        let Some(search) = search.as_mut() else {
            return typed;
        };
        if self.history_indices.is_empty() || typed.trim().chars().count() < 3 {
            if search.requested().is_some() {
                search.cancel();
            }
            return typed;
        }
        search.set_inventory((self.candidates_epoch.get(), self.scope), || {
            self.open_candidates
                .iter()
                .chain(&self.hidden_candidates)
                .filter(|record| self.picker_record_eligible(record))
                .map(|record| record.id.clone())
                .collect()
        });
        search.request(&typed, &self.history_indices);
        match self.indexed_matches.borrow().as_ref() {
            Some((answered, _)) if *answered != typed && search.is_pending(Some(answered)) => {
                answered.clone()
            }
            _ => typed,
        }
    }

    fn indexed_snippet(&self, id: &str, needle: &str) -> Option<String> {
        self.indexed_hit(id, needle, |hit| hit.snippet.clone())
    }

    /// Whether a picker row is in the local hidden registry, as opposed to a
    /// saved session that only fell out of the list.
    pub fn is_hidden_choice(&self, id: &str) -> bool {
        self.hidden_ids.contains(id)
    }

    /// Every row the picker can offer, before filtering.
    pub fn picker_candidate_count(&self) -> usize {
        if self.scope != Scope::All {
            return self.hidden_choice_count();
        }
        self.open_candidates.len() + self.hidden_candidates.len()
    }

    /// Whether a picker row is a session the list already shows.
    pub fn is_open_choice(&self, id: &str) -> bool {
        if let Some(&(open, position)) = self.catalog_positions.get(id) {
            let rows = if open {
                &self.open_candidates
            } else {
                &self.hidden_candidates
            };
            if rows.get(position).is_some_and(|record| record.id == id) {
                return open;
            }
        } else if self.catalog_positions.len()
            == self.open_candidates.len() + self.hidden_candidates.len()
        {
            return false;
        }
        // Some direct fixtures construct candidate vectors without the normal
        // picker setup. Preserve their lookup semantics without taxing live rows.
        self.open_candidates.iter().any(|record| record.id == id)
    }

    /// Picker rows matching the filter: name, harness, ID, or folder matches
    /// first, then rows whose recent message text alone matches. Within
    /// each, sessions the list already shows come first.
    pub fn hidden_choices(&self) -> Vec<&HiddenSessionRecord> {
        self.with_choice_order(|order| {
            order
                .iter()
                .map(|&position| self.candidate_at(position))
                .collect()
        })
    }

    pub fn hidden_choice_count(&self) -> usize {
        self.with_choice_order(<[usize]>::len)
    }

    pub fn hidden_choice_at(&self, index: usize) -> Option<&HiddenSessionRecord> {
        self.with_choice_order(|order| {
            order
                .get(index)
                .map(|&position| self.candidate_at(position))
        })
    }

    fn hidden_choice_position(&self, id: &str) -> Option<usize> {
        self.with_choice_order(|order| {
            order
                .iter()
                .position(|&position| self.candidate_at(position).id == id)
        })
    }

    /// Something the picker's rows depend on changed.
    fn touch_picker(&self) {
        self.picker_epoch.set(self.picker_epoch.get() + 1);
    }

    /// The candidate rows or their labels changed.
    fn touch_candidates(&self) {
        self.candidates_epoch.set(self.candidates_epoch.get() + 1);
        self.touch_picker();
    }

    /// How many times saved sessions were merged into the picker rows.
    pub fn picker_row_merges(&self) -> u64 {
        self.restorable_merges.get()
    }

    /// The rows `start..start + count` of the picker, without copying the
    /// whole ordered list the way `hidden_choices` does.
    pub fn hidden_choices_window(&self, start: usize, count: usize) -> Vec<&HiddenSessionRecord> {
        self.with_choice_order(|order| {
            order
                .iter()
                .skip(start)
                .take(count)
                .map(|&position| self.candidate_at(position))
                .collect()
        })
    }

    /// How many times the picker's row order was computed (not read from
    /// the memo), for tests and the perf log.
    pub fn picker_choices_computed(&self) -> u64 {
        self.choices_computed.get()
    }

    /// Open candidates first, then the hidden and saved ones: the sequence
    /// `ChoicesCache::order` indexes into.
    fn candidate_at(&self, position: usize) -> &HiddenSessionRecord {
        match self.open_candidates.get(position) {
            Some(record) => record,
            None => &self.hidden_candidates[position - self.open_candidates.len()],
        }
    }

    /// Run `read` on the picker's row order. The order is computed when the
    /// filter or anything it depends on changed since the last call, and
    /// reused otherwise: the picker asks several times per frame, and with
    /// thousands of saved sessions each computation is milliseconds.
    fn with_choice_order<R>(&self, read: impl FnOnce(&[usize]) -> R) -> R {
        let needle = self.picker_needle();
        let key = ChoicesKey {
            needle,
            epoch: self.picker_epoch.get(),
            scope: self.scope,
            sizes: (
                self.open_candidates.len(),
                self.hidden_candidates.len(),
                self.restorable.len(),
                self.transcripts_lower.len(),
                self.hidden_ids.len(),
            ),
        };
        {
            let cache = self.choices_cache.borrow();
            if let Some(cache) = cache.as_ref().filter(|cache| cache.key == key) {
                return read(&cache.order);
            }
        }
        let started = Instant::now();
        let order = self.compute_choice_order(&key.needle);
        self.choices_computed.set(self.choices_computed.get() + 1);
        crate::perf!(
            "picker-choices",
            "{:?}: {} of {} rows in {:?}",
            key.needle,
            order.len(),
            key.sizes.0 + key.sizes.1,
            started.elapsed()
        );
        let result = read(&order);
        *self.choices_cache.borrow_mut() = Some(ChoicesCache { key, order });
        result
    }

    /// Lowercase name, harness, ID and folder of each candidate, joined, so a
    /// filter keystroke is one substring test per row instead of four case
    /// folded scans. Rebuilt when the candidates change, not per answer.
    fn with_label_haystacks<R>(&self, read: impl FnOnce(&[String]) -> R) -> R {
        let epoch = self.candidates_epoch.get();
        {
            let cache = self.label_haystacks.borrow();
            if let Some((built, hay)) = cache.as_ref() {
                if *built == epoch {
                    return read(hay);
                }
            }
        }
        let hay: Vec<String> = self
            .open_candidates
            .iter()
            .chain(&self.hidden_candidates)
            .map(|record| self.label_haystack(record))
            .collect();
        let result = read(&hay);
        *self.label_haystacks.borrow_mut() = Some((epoch, hay));
        result
    }

    fn label_haystack(&self, record: &HiddenSessionRecord) -> String {
        picker_label_haystack(record, self.picker_cwd(&record.id))
    }

    /// A saved session with no known folder cannot be a work session, so
    /// only Work-only leaves it out.
    fn picker_scope_allows(&self, id: &str) -> bool {
        match self.picker_cwd(id) {
            Some(cwd) => self.scope.allows(self.work_roots.contains(cwd)),
            None => self.scope != Scope::Work,
        }
    }

    fn picker_record_eligible(&self, record: &HiddenSessionRecord) -> bool {
        self.scope == Scope::All || self.picker_scope_allows(&record.id)
    }

    fn compute_choice_order(&self, needle: &str) -> Vec<usize> {
        let total = self.open_candidates.len() + self.hidden_candidates.len();
        let mut by_label: Vec<usize> = Vec::with_capacity(total);
        let words = query_words(needle);
        // Score, text rank, recency and position of each match of a query.
        let mut matched: Vec<(f64, Option<crate::history_index::TextRank>, u64, usize)> =
            Vec::new();
        let wanted = |position: usize| {
            self.scope == Scope::All || self.picker_scope_allows(&self.candidate_at(position).id)
        };
        if needle.is_empty() {
            by_label.extend((0..total).filter(|&position| wanted(position)));
        } else {
            self.with_label_haystacks(|hay| {
                for (position, label) in hay.iter().enumerate().take(total) {
                    if !wanted(position) {
                        continue;
                    }
                    // The name leads the haystack, up to the first NUL.
                    let name = label.split('\0').next().unwrap_or_default();
                    let label_match = if label.contains(needle) {
                        Some(if name_has_word_start(name, needle) {
                            LabelMatch::TitleWord
                        } else if name.contains(needle) {
                            LabelMatch::Title
                        } else {
                            LabelMatch::Label
                        })
                    } else if !words.is_empty() && name_has_every_word_start(name, &words) {
                        Some(LabelMatch::TitleWords)
                    } else {
                        None
                    };
                    let record = self.candidate_at(position);
                    let rank = self.text_rank(&record.id, needle);
                    if label_match.is_none() && rank.is_none() {
                        continue;
                    }
                    let activity = self.picker_activity_ms(record);
                    let idle_ms = self.picker_now_ms.saturating_sub(activity);
                    let score = match_score(label_match, rank, idle_ms);
                    // Name-only matches that tie keep their listed order.
                    let recency = if rank.is_some() { activity } else { 0 };
                    matched.push((score, rank, recency, position));
                }
            });
        }
        // Equal scores put the closer text match, then the more recently
        // active chat first.
        matched.sort_by(|left, right| {
            right
                .0
                .total_cmp(&left.0)
                .then_with(|| left.1.cmp(&right.1))
                .then_with(|| right.2.cmp(&left.2))
                .then_with(|| left.3.cmp(&right.3))
        });
        if needle.is_empty() {
            if let Some(opens) = &self.search_opens {
                let now_ms = self.picker_now_ms;
                let mut scored: Vec<(f64, usize)> = by_label
                    .iter()
                    .map(|&position| {
                        let record = self.candidate_at(position);
                        (
                            opens.score(&record.id, self.picker_activity_ms(record), now_ms),
                            position,
                        )
                    })
                    .collect();
                scored.sort_by(|(left, _), (right, _)| right.total_cmp(left));
                by_label = scored.into_iter().map(|(_, position)| position).collect();
            }
        }
        let mut order = by_label;
        order.extend(matched.into_iter().map(|(_, _, _, position)| position));
        order
    }

    pub fn set_search_opens(&mut self, opens: crate::search_opens::SearchOpens) {
        self.search_opens = Some(opens);
        self.touch_picker();
    }

    /// When the session last saw activity: its provider update time, else
    /// the time it was hidden.
    pub fn picker_activity_ms(&self, record: &HiddenSessionRecord) -> u64 {
        let listed = self.restorable.get(&record.id);
        // An open row's own time is the dashboard's, which can be newer.
        let open = self
            .is_open_choice(&record.id)
            .then_some(record.hidden_at_ms);
        listed
            .map(|session| session.updated_at_ms)
            .max(open)
            .unwrap_or(record.hidden_at_ms)
    }

    /// The working directory of a picker row, when it is known.
    pub fn picker_cwd(&self, id: &str) -> Option<&Path> {
        if let Some(session) = self.restorable.get(id) {
            return Some(&session.cwd);
        }
        if !self.is_open_choice(id) {
            return None;
        }
        self.session_by_id(id).map(|session| session.cwd.as_path())
    }

    /// Message-text match for a row the index did not answer. Needles shorter
    /// than three characters match nearly every transcript, so they never
    /// search it.
    fn transcript_hit(&self, id: &str, needle: &str) -> Option<crate::history_index::TextHit> {
        crate::history_index::text_hit_lower(self.transcripts_lower.get(id)?, needle)
    }

    /// How well a row's message text matches `needle` (ASCII-lowercase): the
    /// index's answer, else the loaded transcript. Computed once per row and filter.
    fn text_rank(&self, id: &str, needle: &str) -> Option<crate::history_index::TextRank> {
        if let Some(rank) = self.indexed_hit(id, needle, |hit| hit.rank()) {
            return Some(rank);
        }
        // Only a row with a loaded transcript costs a scan, once per filter.
        self.transcripts_lower.get(id)?;
        let shape = (
            self.hidden_candidates.len(),
            self.open_candidates.len(),
            self.transcripts_lower.len(),
        );
        {
            let mut cache = self.text_rank_cache.borrow_mut();
            let stale = cache
                .as_ref()
                .map_or(true, |cache| cache.needle != needle || cache.shape != shape);
            if stale {
                *cache = Some(TextRankCache {
                    needle: needle.to_owned(),
                    shape,
                    ranks: HashMap::new(),
                });
            }
            if let Some(rank) = cache.as_ref().and_then(|cache| cache.ranks.get(id)) {
                return *rank;
            }
        }
        let rank = self.transcript_hit(id, needle).map(|hit| hit.rank());
        if let Some(cache) = self.text_rank_cache.borrow_mut().as_mut() {
            cache.ranks.insert(id.to_owned(), rank);
        }
        rank
    }

    /// Whether the filter is long enough to search message text, which gives
    /// picker rows a second line for the matching text.
    pub fn hidden_filter_searches_text(&self) -> bool {
        self.picker_needle().trim().chars().count() >= 3
    }

    /// Picker rows per page for `lines` of result space: half as many while
    /// the filter searches message text, as each row takes a name and the text.
    pub fn hidden_rows_per_page(&self, lines: usize) -> usize {
        if self.hidden_filter_searches_text() {
            (lines / HIDDEN_PICKER_LINES_PER_TEXT_RESULT).clamp(1, HIDDEN_PICKER_PAGE_SIZE)
        } else {
            lines.clamp(1, HIDDEN_PICKER_MAX_LINES)
        }
    }

    /// The message text around the filter's match in row `id`, with the
    /// byte range of the match inside the snippet when it survived
    /// whitespace flattening.
    pub fn hidden_snippet_for(
        &self,
        id: &str,
        width: usize,
    ) -> Option<(String, Option<std::ops::Range<usize>>)> {
        let needle = self.picker_needle();
        if let Some(text) = self.indexed_snippet(id, &needle) {
            return present_snippet(&text, &text.to_ascii_lowercase(), &needle, width, true);
        }
        let text = &self.restorable.get(id)?.transcript;
        match self.transcripts_lower.get(id) {
            Some(lower) => present_snippet(text, lower, &needle, width, false),
            None => present_snippet(text, &text.to_ascii_lowercase(), &needle, width, false),
        }
    }

    pub fn move_hidden_selection(&mut self, delta: isize) {
        self.note_picker_input();
        self.hidden_selection_moved = true;
        self.settle_hidden_selection();
        let len = self.hidden_choice_count();
        if len == 0 {
            self.hidden_selection = 0;
            return;
        }
        self.hidden_selection =
            (self.hidden_selection as isize + delta).rem_euclid(len as isize) as usize;
    }

    /// Record how many result rows the picker renders for the current
    /// terminal height, so paging moves by what is actually on screen.
    pub fn set_hidden_picker_rows(&mut self, rows: usize) {
        self.hidden_picker_rows = rows.clamp(1, HIDDEN_PICKER_MAX_LINES);
    }

    pub fn move_hidden_page(&mut self, delta: isize) {
        self.note_picker_input();
        self.hidden_selection_moved = true;
        self.settle_hidden_selection();
        let len = self.hidden_choice_count();
        if len == 0 {
            self.hidden_selection = 0;
            return;
        }
        self.hidden_selection = (self.hidden_selection as isize
            + delta * self.hidden_rows_per_page(self.hidden_picker_rows) as isize)
            .clamp(0, len.saturating_sub(1) as isize) as usize;
    }

    /// Clamp the selection after typing, once, before it is drawn or acted on.
    pub fn settle_hidden_selection(&mut self) {
        if std::mem::take(&mut self.hidden_selection_dirty) {
            self.reconcile_hidden_selection();
            if let Some(id) = self.catalog_selected_id.take() {
                if !self.hidden_selection_moved {
                    self.hidden_selection = 0;
                } else if let Some(position) = self.hidden_choice_position(&id) {
                    self.hidden_selection = position;
                }
            }
        }
    }

    fn reconcile_hidden_selection(&mut self) {
        self.hidden_selection_dirty = false;
        let len = self.hidden_choice_count();
        self.hidden_selection = self.hidden_selection.min(len.saturating_sub(1));
    }

    fn confirm_hidden_selection(&mut self) -> AppAction {
        let typed = self.hidden_filter.to_ascii_lowercase();
        let _ = self.picker_needle();
        let awaiting_current = self.picker_search.borrow().as_ref().is_some_and(|search| {
            !self.history_indices.is_empty()
                && typed.trim().chars().count() >= 3
                && (self.picker_answer_generation != Some(search.generation())
                    || self
                        .indexed_matches
                        .borrow()
                        .as_ref()
                        .map(|(query, _)| query.as_str())
                        != Some(typed.as_str()))
        });
        if awaiting_current {
            self.set_notice("Searching…");
            return AppAction::None;
        }
        self.settle_hidden_selection();
        let Some(record) = self.hidden_choice_at(self.hidden_selection).cloned() else {
            return AppAction::None;
        };
        let session_id = record.id.clone();
        if let Some(search) = self.picker_search.borrow_mut().as_mut() {
            search.cancel();
        }
        if let Some(opens) = &mut self.search_opens {
            if let Err(error) = opens.record(&session_id, now_ms()) {
                crate::perf_log::event("search_opens_save_failed", format_args!("{error:#}"));
            }
        }
        let hidden = self.hidden_ids.contains(&session_id);
        let open = self.is_open_choice(&session_id);
        let restorable = self.restorable.remove(&session_id);
        if self.hidden_picker_from_composer {
            self.clear_input();
        }
        self.overlay = Overlay::None;
        self.hidden_filter.clear();
        self.hidden_candidates.clear();
        self.open_candidates.clear();
        self.restorable.clear();
        self.transcripts_lower.clear();
        self.text_rank_cache.replace(None);
        self.touch_candidates();
        self.deferred_refinement = None;
        self.unprojected_answer = None;
        self.provisional_inventory = None;
        self.priority_metadata = None;
        self.priority_view = None;
        self.opening_catalog_mutations.clear();
        self.restorable_loading = false;
        self.restorable_text_loading = false;
        if open {
            if !self.snapshot_contains(&session_id) {
                self.set_notice("that session is no longer listed");
                return AppAction::None;
            }
            self.select_and_reveal_session(&session_id);
            return AppAction::Open { session_id };
        }
        match restorable {
            Some(session) => AppAction::Restore { session, hidden },
            None => AppAction::Unhide { session_id },
        }
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// Keep printable text, tabs, and line breaks from a paste. `\r\n` and bare
/// `\r` become `\n`; other control characters are dropped so a paste can never
/// carry escape sequences into the draft.
fn image_token(number: usize) -> String {
    format!("[Image #{number}]")
}

/// OpenCode's thresholds for showing a paste as `[Pasted ~N lines]`.
const PASTE_SUMMARY_LINES: usize = 3;
const PASTE_SUMMARY_CHARS: usize = 150;

#[derive(Clone, Debug, Default)]
struct PastedParts {
    /// `[Image #N]` names entry N-1.
    images: Vec<PathBuf>,
    /// Each long text paste with the token that stands for it in the draft.
    texts: Vec<(String, Arc<str>)>,
}

impl PastedParts {
    fn clear(&mut self) {
        self.images.clear();
        self.texts.clear();
    }

    /// A token for `text` that no other paste or the draft already uses, so
    /// each one expands to its own content wherever the cursor put it.
    fn add_text(&mut self, text: String, lines: usize, draft: &str) -> String {
        let base = format!("[Pasted ~{lines} lines]");
        let taken =
            |token: &str| draft.contains(token) || self.texts.iter().any(|(used, _)| used == token);
        let token = if taken(&base) {
            (2..)
                .map(|number| format!("[Pasted ~{lines} lines #{number}]"))
                .find(|token| !taken(token))
                .expect("an unused number exists")
        } else {
            base
        };
        self.texts.push((token.clone(), Arc::from(text)));
        token
    }

    fn tokens(&self) -> impl Iterator<Item = String> + '_ {
        (1..=self.images.len())
            .map(image_token)
            .chain(self.texts.iter().map(|(token, _)| token.clone()))
    }

    /// Replace every `[Image #N]` with the image path, which each harness
    /// reads as an image file, and each text token with its paste. Tokens are
    /// found in the draft as typed, so pasted content is never expanded again.
    fn expand(&self, draft: &str) -> String {
        let mut replacements = Vec::new();
        for (index, path) in self.images.iter().enumerate() {
            let token = image_token(index + 1);
            for (start, _) in draft.match_indices(token.as_str()) {
                replacements.push((start, token.len(), Cow::Owned(path.display().to_string())));
            }
        }
        for (token, text) in &self.texts {
            if let Some(start) = draft.find(token.as_str()) {
                replacements.push((start, token.len(), Cow::Borrowed(text.as_ref())));
            }
        }
        replacements.sort_by_key(|(start, _, _)| *start);
        let mut expanded = String::with_capacity(draft.len());
        let mut copied = 0;
        for (start, length, replacement) in replacements {
            if start < copied {
                continue;
            }
            expanded.push_str(&draft[copied..start]);
            expanded.push_str(&replacement);
            copied = start + length;
        }
        expanded.push_str(&draft[copied..]);
        expanded
    }
}

pub fn normalize_pasted_text(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' => {
                if characters.peek() == Some(&'\n') {
                    characters.next();
                }
                output.push('\n');
            }
            '\n' | '\t' => output.push(character),
            other if other.is_control() => {}
            other => output.push(other),
        }
    }
    output
}

fn matches_filter(session: &AgentSession, needle: &str) -> bool {
    session.name.to_ascii_lowercase().contains(needle)
        || session.summary.to_ascii_lowercase().contains(needle)
        || session
            .cwd
            .to_string_lossy()
            .to_ascii_lowercase()
            .contains(needle)
        || session
            .provider
            .label()
            .to_ascii_lowercase()
            .contains(needle)
}

impl App {
    fn submit_composer(&mut self, mode: ComposerMode) -> AppAction {
        let input = self.input.trim().to_owned();
        if input.is_empty() && !matches!(mode, ComposerMode::Filter | ComposerMode::Rename { .. }) {
            return AppAction::None;
        }
        if matches!(mode, ComposerMode::MigrationName { .. })
            && (input.len() > MAX_SESSION_NAME_BYTES || input.chars().any(char::is_control))
        {
            self.set_notice(format!(
                "migration name must contain 1 to {MAX_SESSION_NAME_BYTES} bytes without control characters"
            ));
            return AppAction::None;
        }
        let pasted = std::mem::take(&mut self.pasted);
        self.clear_input();
        self.overlay = Overlay::None;
        match mode {
            ComposerMode::NewSession => {
                let action = self.submit_new_session(input, pasted);
                if self.input.is_empty() {
                    self.draft_editor = DraftEditor::default();
                }
                action
            }
            ComposerMode::Rename { session_id } => AppAction::Rename {
                session_id,
                name: input,
            },
            ComposerMode::MigrationName { session_id, target } => AppAction::Migrate {
                session_id,
                target,
                name: input,
                cwd: None,
            },
            ComposerMode::Filter => {
                self.set_filter(input);
                AppAction::None
            }
            ComposerMode::VoiceKey(provider) => AppAction::SaveVoiceKey {
                key: input,
                provider,
            },
        }
    }

    fn confirm(&mut self, target: ConfirmTarget) -> AppAction {
        self.overlay = Overlay::None;
        match target {
            ConfirmTarget::Archive { id } => AppAction::Archive { session_id: id },
        }
    }

    fn request_open(&mut self) -> AppAction {
        let Some(session) = self.selected_session() else {
            return AppAction::None;
        };
        AppAction::Open {
            session_id: session.id.clone(),
        }
    }

    pub(crate) fn effective_launch_model(&self) -> Option<&str> {
        let remembered = self.launch_model.as_deref();
        // A saved Sonnet default can fall back; a choice made in this draft wins.
        if self.launch_provider != Provider::OpenCode
            || self.launch_model_picked
            || remembered.is_some_and(|model| model != "anthropic/claude-sonnet-5-5")
        {
            return remembered;
        }
        let now = crate::usage::now();
        let fresh = |usage: &crate::usage::Usage| {
            self.usage_history
                .get(usage.provider)
                .and_then(|history| history.samples.last())
                .is_some_and(|sample| now.saturating_sub(sample.at) <= 15 * 60)
        };
        let mut claude = self
            .usage
            .iter()
            .filter(|usage| usage.provider.starts_with("claude"));
        let blocked = |usage: &crate::usage::Usage| {
            usage.login_command.is_some()
                || (fresh(usage)
                    && usage.windows.iter().any(|window| {
                        window.percent >= 100.0
                            && window.resets_at.map_or(true, |reset| reset > now)
                    }))
        };
        let claude_blocked = claude.next().is_some_and(blocked) && claude.all(blocked);
        if !claude_blocked {
            return remembered;
        }
        let codex_available = self.usage.iter().any(|usage| {
            usage.provider == "codex"
                && usage.login_command.is_none()
                && fresh(usage)
                && usage.windows.iter().all(|window| {
                    window.percent <= 75.0 || window.resets_at.is_some_and(|reset| reset <= now)
                })
        });
        (codex_available
            && !matches!(
                self.launch_directory(),
                Some(LaunchDirectory::Remote { .. })
            ))
        .then_some("openai/gpt-6.1-sol")
        .or(remembered)
    }

    fn submit_new_session(&mut self, input: String, pasted: PastedParts) -> AppAction {
        if !input.starts_with('/') || draft_starts_with_path(&input) {
            if self.launch_provider == Provider::Antigravity && self.launch_model.is_none() {
                // Antigravity 1.1.x can terminate a task when its account does
                // not advertise a default PlanModel/RequestedModel. Never send
                // the user's task until an exact model has been selected.
                self.set_input(input);
                self.pasted = pasted;
                return self.open_model_picker();
            }
            let launch_directory = self.launch_directory();
            let (cwd, host) = match &launch_directory {
                Some(LaunchDirectory::Remote { host, path }) => {
                    (Some(path.clone()), Some(host.clone()))
                }
                Some(LaunchDirectory::Local(path)) => (Some(path.clone()), None),
                None => (None, None),
            };
            let model = self.effective_launch_model().map(str::to_owned);
            self.launch_directory_override = None;
            self.drop_exceptional_model();
            return AppAction::Launch {
                provider: self.launch_provider.clone(),
                model,
                prompt: pasted.expand(&input),
                cwd,
                host,
            };
        }
        let (command, argument) = input
            .split_once(char::is_whitespace)
            .map(|(command, argument)| (command, argument.trim()))
            .unwrap_or((input.as_str(), ""));
        match command.to_ascii_lowercase().as_str() {
            "/help" => self.toggle_help(),
            "/onboarding" => return AppAction::CopyOnboarding,
            "/tour" => self.open_tour(),
            "/scheduled" => self.toggle_scheduled(),
            "/keep" if argument.is_empty() => return self.schedule_visibility(None),
            "/defer" => return self.schedule_visibility(Some(argument.to_owned())),
            "/voice" if argument.is_empty() => return AppAction::ToggleVoice,
            "/voice" => return self.voice_setting(argument),
            "/harness" | "/provider" if argument.is_empty() => self.open_harness_picker(),
            "/harness" | "/provider" => self.select_launch_provider(argument),
            "/model" => return self.select_launch_model(argument),
            "/shell" if self.launch_provider == Provider::Terminal => {
                return self.select_launch_model(argument)
            }
            "/shell" => self.set_notice("/shell is available after selecting Terminal"),
            "/login" if argument.is_empty() => {
                return AppAction::Authenticate {
                    provider: self.launch_provider.clone(),
                }
            }
            "/login" => self.set_notice("use /login after selecting a harness with /harness"),
            "/setup" if argument.is_empty() => {
                return AppAction::SetupProvider {
                    provider: self.launch_provider.clone(),
                }
            }
            "/setup" => match known_provider(argument) {
                Some(provider) => return AppAction::SetupProvider { provider },
                None => self.set_notice(format!(
                    "unknown harness {argument}; use /help for supported setup names"
                )),
            },
            "/cd" => self.select_launch_directory(argument),
            "/completed" => return self.select_completed_visibility(argument),
            "/remote" => return self.manage_remote_hosts(argument),
            // Alternative to ctrl+g, which multiplexers such as Zellij bind
            // to their own lock mode before agentview can see it.
            "/hidden" | "/restore" => return AppAction::BrowseHidden,
            "/migrate" => self.start_migration(),
            "/usage" if self.usage.is_empty() => self.set_notice(
                "no subscription usage yet; BetterAgentView reads Claude Code and Codex logins",
            ),
            "/usage" => {
                self.notice = None;
                self.overlay = Overlay::Usage;
            }
            "/vms" | "/disk" => {
                self.notice = None;
                self.overlay = Overlay::VmDisk;
                self.vm_disk_confirm = false;
                if self.vm_disk.is_none() {
                    return AppAction::VmDiskRescan;
                }
            }
            "/filter" => {
                self.set_filter(argument);
                self.set_notice(if argument.is_empty() {
                    "session filter cleared".into()
                } else {
                    format!("session filter: {argument}")
                });
            }
            _ => {
                let notice = format!("unknown dashboard command {command}; use /help");
                // Keep the draft so a mistyped command or pasted text is not lost.
                self.set_input(input.clone());
                self.pasted = pasted;
                self.overlay = Overlay::Composer(ComposerMode::NewSession);
                self.set_notice(notice);
            }
        }
        AppAction::None
    }

    fn schedule_visibility(&mut self, defer: Option<String>) -> AppAction {
        let Some(session) = self.selected_session() else {
            self.set_notice("select a session first");
            return AppAction::None;
        };
        if session.provider != Provider::OpenCode || session.runtime != crate::domain::Runtime::Host
        {
            self.set_notice("scheduled wakes currently require a host OpenCode session");
            return AppAction::None;
        }
        AppAction::ScheduleVisibility {
            session_id: session.id.clone(),
            defer,
        }
    }

    /// `/voice grok`, `/voice openai`, `/voice speed 1.2`.
    fn voice_setting(&mut self, argument: &str) -> AppAction {
        let mut words = argument.split_whitespace();
        let first = words.next().unwrap_or_default();
        if let Some(provider) = crate::voice::config::Provider::parse(first) {
            return AppAction::VoiceProvider(provider);
        }
        if first.eq_ignore_ascii_case("new") {
            return AppAction::VoiceForget;
        }
        let number = if first.eq_ignore_ascii_case("speed") {
            words.next().unwrap_or_default()
        } else {
            first
        };
        match number.trim_end_matches('x').parse::<f64>() {
            Ok(speed) => AppAction::VoiceSpeed(
                (crate::voice::config::clamp_speed(speed) * 10.0).round() as u32,
            ),
            Err(_) => {
                self.set_notice(
                    "use /voice, /voice grok, /voice openai, /voice new or /voice speed 1.2",
                );
                AppAction::None
            }
        }
    }

    fn select_launch_directory(&mut self, argument: &str) {
        if argument.is_empty() {
            self.launch_directory_override = None;
            self.set_notice("new sessions start in the selected or launch directory");
            return;
        }
        let path = match argument.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                match std::env::var_os("HOME") {
                    Some(home) => PathBuf::from(home).join(rest.trim_start_matches('/')),
                    None => {
                        self.set_notice("cannot expand ~ because HOME is not set");
                        return;
                    }
                }
            }
            _ => PathBuf::from(argument),
        };
        let path = if path.is_absolute() {
            path
        } else {
            match self
                .launch_directory()
                .and_then(|directory| match directory {
                    LaunchDirectory::Local(base) => Some(base),
                    LaunchDirectory::Remote { .. } => None,
                })
                .or_else(|| std::env::current_dir().ok())
            {
                Some(base) => base.join(path),
                None => path,
            }
        };
        match path.canonicalize() {
            Ok(directory) if directory.is_dir() => {
                self.set_notice(format!("next session starts in {}", directory.display()));
                self.launch_directory_override = Some(LaunchDirectory::Local(directory));
            }
            _ => self.set_notice(format!("{} is not an existing directory", path.display())),
        }
    }

    /// Open the folder picker for the next new session. Candidates are the
    /// folders of known sessions (most recent first), then home and the
    /// projects in common code folders, so a folder without sessions is one
    /// search away.
    pub fn open_directory_picker(&mut self) {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        self.directory_candidates = directory_candidates(&self.snapshot.sessions, home.as_deref());
        // Folders on the watched SSH hosts, most recent first: the snapshot
        // is already sorted by recency, so keep its order and deduplicate.
        let mut remote = self
            .snapshot
            .sessions
            .iter()
            .filter_map(|session| match &session.runtime {
                crate::domain::Runtime::Ssh { host } => {
                    Some((host.clone(), project_group_path(&session.cwd)))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        remote.retain(|pair| seen.insert(pair.clone()));
        self.remote_directory_candidates = remote;
        self.directory_filter.clear();
        self.directory_selection = 0;
        self.directory_picker_from_composer =
            self.overlay == Overlay::Composer(ComposerMode::NewSession);
        self.moving_session = None;
        self.notice = None;
        self.overlay = Overlay::DirectoryPicker;
    }

    /// Open the folder picker to move the selected session into another
    /// folder with the same harness. The original is removed once the copy
    /// exists, so a session in the middle of a turn has to stop first.
    pub fn start_move(&mut self) {
        let Some(session) = self.selected_session() else {
            self.set_notice("select a session to move");
            return;
        };
        if crate::migration::provider_format(&session.provider).is_none() {
            let provider = session.provider.label().to_owned();
            self.set_notice(format!("{provider} sessions cannot be moved"));
            return;
        }
        if session.runtime != crate::domain::Runtime::Host {
            self.set_notice("moving currently supports host sessions only");
            return;
        }
        if session.state == SessionState::Working {
            self.set_notice("stop the session before moving it");
            return;
        }
        let session_id = session.id.clone();
        self.open_directory_picker();
        self.remote_directory_candidates.clear();
        self.moving_session = Some(session_id);
    }

    /// Candidates matching the search. A typed absolute or `~` path that
    /// names an existing folder is offered first even when it is not a known
    /// candidate — one that names a missing folder inside an existing one is
    /// offered too, and confirming it creates the folder. Local folders come
    /// first, then the folders of watched SSH hosts, and a typed
    /// `host:/path` for a watched host offers that folder on the host even
    /// when nothing has run in it yet.
    pub fn directory_choices(&self) -> Vec<DirectoryChoice> {
        let filter = self.directory_filter.trim();
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let typed = expand_typed_directory(filter, home.as_deref()).filter(|path| {
            path.is_dir() || (!path.exists() && path.parent().is_some_and(|parent| parent.is_dir()))
        });
        let terms = filter
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let matches_filter = |label: &str| {
            terms
                .iter()
                .all(|term| label.to_lowercase().contains(term.as_str()))
        };
        let mut choices = self
            .directory_candidates
            .iter()
            .filter(|path| typed.as_ref() != Some(*path))
            .filter(|path| {
                let label = display_directory(path, home.as_deref()).to_lowercase();
                terms.iter().all(|term| label.contains(term.as_str()))
            })
            .filter(|path| self.scope_allows(path))
            .map(|path| DirectoryChoice {
                label: display_directory(path, home.as_deref()),
                path: path.clone(),
                host: None,
            })
            .collect::<Vec<_>>();
        if let Some(typed) = typed.filter(|path| self.scope_allows(path)) {
            choices.insert(
                0,
                DirectoryChoice {
                    label: display_directory(&typed, home.as_deref()),
                    path: typed,
                    host: None,
                },
            );
        }
        if self.scope != Scope::Work {
            let typed_remote = typed_remote_choice(filter, &self.ssh_targets.hosts());
            if let Some(typed_remote) = &typed_remote {
                choices.insert(0, typed_remote.clone());
            }
            choices.extend(
                self.remote_directory_candidates
                    .iter()
                    .filter(|(host, path)| {
                        let label = remote_directory_label(host, path);
                        matches_filter(&label)
                    })
                    .filter(|(host, path)| {
                        !typed_remote.as_ref().is_some_and(|typed| {
                            typed.host.as_deref() == Some(host.as_str()) && typed.path == *path
                        })
                    })
                    .map(|(host, path)| DirectoryChoice {
                        label: remote_directory_label(host, path),
                        path: path.clone(),
                        host: Some(host.clone()),
                    }),
            );
        }
        choices
    }

    pub fn move_directory_selection(&mut self, delta: isize) {
        let len = self.directory_choices().len();
        if len == 0 {
            self.directory_selection = 0;
            return;
        }
        self.directory_selection =
            (self.directory_selection as isize + delta).rem_euclid(len as isize) as usize;
    }

    pub fn move_directory_page(&mut self, delta: isize) {
        let len = self.directory_choices().len();
        if len == 0 {
            self.directory_selection = 0;
            return;
        }
        self.directory_selection = (self.directory_selection as isize
            + delta * self.hidden_picker_rows.min(HIDDEN_PICKER_PAGE_SIZE) as isize)
            .clamp(0, len.saturating_sub(1) as isize) as usize;
    }

    fn confirm_directory_selection(&mut self) -> AppAction {
        let Some(choice) = self
            .directory_choices()
            .get(self.directory_selection)
            .cloned()
        else {
            return AppAction::None;
        };
        // Confirming a typed folder that does not exist yet creates it — for
        // local picks only; a remote folder must exist on its host.
        if choice.host.is_none() && !choice.path.exists() {
            if let Err(error) = std::fs::create_dir(&choice.path) {
                self.set_notice(format!("cannot create {}: {error}", choice.path.display()));
                return AppAction::None;
            }
        }
        if let Some(session_id) = self.moving_session.clone() {
            if choice.host.is_some() {
                self.set_notice("moving currently supports host sessions only");
                return AppAction::None;
            }
            return self.confirm_move(session_id, choice.path);
        }
        let from_composer = self.directory_picker_from_composer;
        let directory = match choice.host {
            Some(host) => LaunchDirectory::Remote {
                host,
                path: choice.path,
            },
            None => LaunchDirectory::Local(choice.path.canonicalize().unwrap_or(choice.path)),
        };
        self.set_notice(match &directory {
            LaunchDirectory::Remote { host, path } => {
                format!("next session starts on {host} in {}", path.display())
            }
            LaunchDirectory::Local(directory) => {
                format!("next session starts in {}", directory.display())
            }
        });
        self.launch_directory_override = Some(directory);
        self.directory_filter.clear();
        self.directory_candidates.clear();
        self.remote_directory_candidates.clear();
        if from_composer {
            self.overlay = Overlay::Composer(ComposerMode::NewSession);
        } else {
            self.start_new_session(None);
        }
        AppAction::None
    }

    fn confirm_move(&mut self, session_id: String, directory: PathBuf) -> AppAction {
        let Some(session) = self.session_by_id(&session_id) else {
            self.close_directory_picker();
            self.set_notice("the selected session disappeared during refresh");
            return AppAction::None;
        };
        let current = session.cwd.canonicalize().unwrap_or(session.cwd.clone());
        if current == directory {
            self.set_notice("the session is already in that folder");
            return AppAction::None;
        }
        let action = AppAction::Migrate {
            session_id,
            target: session.provider.clone(),
            name: session.name.clone(),
            cwd: Some(directory),
        };
        self.close_directory_picker();
        action
    }

    fn close_directory_picker(&mut self) {
        self.overlay = if self.directory_picker_from_composer {
            Overlay::Composer(ComposerMode::NewSession)
        } else {
            Overlay::None
        };
        self.directory_filter.clear();
        self.directory_candidates.clear();
        self.moving_session = None;
        self.notice = None;
    }

    fn select_launch_provider(&mut self, argument: &str) {
        if argument.is_empty() {
            let choices = self
                .launch_targets
                .iter()
                .map(|target| target.provider.label())
                .collect::<Vec<_>>()
                .join(", ");
            self.set_notice(if choices.is_empty() {
                "no launch-capable harness is configured".into()
            } else {
                format!("available harnesses: {choices}")
            });
            return;
        }
        let normalized = normalize_provider_name(argument);
        let selected = self.launch_targets.iter().find(|target| {
            normalize_provider_name(target.provider.label()) == normalized
                || provider_alias(&target.provider) == normalized
        });
        if let Some(target) = selected {
            self.launch_provider = target.provider.clone();
            self.harness_selection = self
                .launch_targets
                .iter()
                .position(|candidate| candidate.provider == target.provider)
                .unwrap_or(0);
            self.launch_model = self.remembered_models.get(&target.provider).cloned();
            self.launch_model_picked = false;
            self.set_notice(format!(
                "new tasks will use the {} harness with {}",
                target.provider.label(),
                match &self.launch_model {
                    Some(model) => model.clone(),
                    None => "its default model".into(),
                }
            ));
        } else {
            self.set_notice(format!(
                "{argument} is not an available harness; use /harness"
            ));
        }
    }

    fn select_launch_model(&mut self, argument: &str) -> AppAction {
        if !self
            .launch_target()
            .is_some_and(|target| target.supports_model)
        {
            self.set_notice(format!(
                "{} does not expose model selection",
                self.launch_provider.label()
            ));
            return AppAction::None;
        }
        if argument.is_empty() {
            return self.open_model_picker();
        }
        if argument.eq_ignore_ascii_case("default") {
            self.launch_model = None;
            self.launch_model_picked = false;
            self.set_notice(format!(
                "{} will use its default {}",
                self.launch_provider.label(),
                if self.launch_provider == Provider::Terminal {
                    "shell"
                } else {
                    "model"
                }
            ));
            return AppAction::None;
        }
        if argument.len() > 128
            || argument
                .chars()
                .any(|character| character.is_control() || character.is_whitespace())
        {
            self.set_notice(if self.launch_provider == Provider::Terminal {
                "shell names must be 1–128 characters without whitespace"
            } else {
                "model names must be 1–128 characters without whitespace"
            });
            return AppAction::None;
        }
        self.launch_model = Some(argument.to_owned());
        self.launch_model_picked = true;
        self.set_notice(format!(
            "new {} tasks will use {} {argument}",
            self.launch_provider.label(),
            if self.launch_provider == Provider::Terminal {
                "shell"
            } else {
                "model"
            }
        ));
        self.note_exceptional_model();
        if self.launch_model_is_exceptional() {
            // Stay in the composer so Esc cancels the choice with the draft.
            self.overlay = Overlay::Composer(ComposerMode::NewSession);
        }
        AppAction::None
    }

    fn select_completed_visibility(&mut self, argument: &str) -> AppAction {
        let include_completed = match argument.to_ascii_lowercase().as_str() {
            "" | "toggle" => !self.includes_completed,
            "show" | "on" | "all" => true,
            "hide" | "off" => false,
            _ => {
                self.set_notice("use /completed, /completed show, or /completed hide");
                return AppAction::None;
            }
        };
        AppAction::SetCompletedVisibility { include_completed }
    }

    /// `/remote` lists the watched SSH hosts, `/remote add HOST` and
    /// `/remote remove HOST` change the set. The change persists immediately
    /// and the next refresh discovers the new set.
    fn manage_remote_hosts(&mut self, argument: &str) -> AppAction {
        let (verb, rest) = argument
            .split_once(char::is_whitespace)
            .map_or((argument, ""), |(verb, rest)| (verb, rest.trim()));
        match verb.to_ascii_lowercase().as_str() {
            "" | "list" => {
                let hosts = self.ssh_targets.hosts();
                self.set_notice(if hosts.is_empty() {
                    "no remote hosts; add one with /remote add HOST".into()
                } else {
                    format!(
                        "watching {}",
                        hosts
                            .iter()
                            .map(|host| format!("{host} (ssh)"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                });
            }
            "add" => {
                if rest.is_empty() {
                    self.set_notice("use /remote add HOST");
                    return AppAction::None;
                }
                match self.ssh_targets.insert(rest) {
                    Ok(true) => {
                        self.set_notice(format!(
                            "{rest} (ssh) added; it appears on the next refresh"
                        ));
                        return AppAction::RemoteHostsChanged;
                    }
                    Ok(false) => self.set_notice(format!("{rest} (ssh) is already watched")),
                    Err(error) => self.set_notice(format!("{error:#}")),
                }
            }
            "remove" | "rm" => {
                if rest.is_empty() {
                    self.set_notice("use /remote remove HOST");
                    return AppAction::None;
                }
                match self.ssh_targets.remove(rest) {
                    Ok(true) => {
                        self.set_notice(format!("{rest} (ssh) removed; gone on the next refresh"));
                        return AppAction::RemoteHostsChanged;
                    }
                    Ok(false) => self.set_notice(format!("{rest} is not a watched host")),
                    Err(error) => self.set_notice(format!("{error:#}")),
                }
            }
            _ => self.set_notice("use /remote, /remote add HOST, or /remote remove HOST"),
        }
        AppAction::None
    }

    fn reconcile_model_selection(&mut self) {
        let len = self.model_choices().len();
        self.model_selection = self.model_selection.min(len.saturating_sub(1));
    }

    fn show_more(&mut self, key: &str) {
        let Some(group) = self.groups().iter().find(|group| group.key == key).cloned() else {
            self.reconcile_selection();
            return;
        };
        let previously_visible = self.visible_session_count(&group);
        let newly_visible = previously_visible
            .saturating_add(self.session_page_size)
            .min(group.sessions.len());
        let first_revealed = group
            .sessions
            .get(previously_visible)
            .map(|index| self.snapshot.sessions[*index].id.clone());

        self.visible_limits.insert(key.to_owned(), newly_visible);
        self.selection = first_revealed.map(SelectionKey::Session);
        self.notice = None;
        self.reconcile_selection();
    }
}

fn default_migration_name(name: &str, target: &str) -> String {
    let suffix = format!(" ({target})");
    let available = MAX_SESSION_NAME_BYTES.saturating_sub(suffix.len());
    let mut boundary = name.len().min(available);
    while !name.is_char_boundary(boundary) {
        boundary = boundary.saturating_sub(1);
    }
    format!("{}{}", name[..boundary].trim_end(), suffix)
}

pub(crate) fn is_active_session_state(state: SessionState) -> bool {
    !state.is_idle()
}

fn normalize_provider_name(value: &str) -> String {
    value
        .chars()
        .filter(|character| character.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn provider_alias(provider: &Provider) -> String {
    match provider {
        Provider::GitHubCopilot => "copilot".into(),
        Provider::OpenCode => "opencode".into(),
        Provider::MistralVibe => "vibe".into(),
        Provider::MuseCode => "muse".into(),
        Provider::QwenCode => "qwen".into(),
        Provider::KimiCode => "kimi".into(),
        Provider::OhMyPi => "omp".into(),
        Provider::KiloCode => "kilo".into(),
        Provider::OpenHands => "openhands".into(),
        Provider::Hermes => "hermes".into(),
        Provider::MastraCode => "mastracode".into(),
        Provider::Devin => "devin".into(),
        _ => normalize_provider_name(provider.label()),
    }
}

fn known_provider(value: &str) -> Option<Provider> {
    match normalize_provider_name(value).as_str() {
        "claude" | "claudecode" => Some(Provider::Claude),
        "codex" => Some(Provider::Codex),
        "pi" => Some(Provider::Pi),
        "opencode" => Some(Provider::OpenCode),
        "cursor" | "cursoragent" => Some(Provider::Cursor),
        "copilot" | "githubcopilot" => Some(Provider::GitHubCopilot),
        "antigravity" | "agy" => Some(Provider::Antigravity),
        "mistral" | "mistralvibe" | "vibe" => Some(Provider::MistralVibe),
        "muse" | "musecode" => Some(Provider::MuseCode),
        "qwen" | "qwencode" => Some(Provider::QwenCode),
        "kimi" | "kimicode" => Some(Provider::KimiCode),
        "omp" | "ohmypi" => Some(Provider::OhMyPi),
        "grok" | "grokbuild" => Some(Provider::Grok),
        "kilo" | "kilocode" => Some(Provider::KiloCode),
        "openhands" => Some(Provider::OpenHands),
        "hermes" | "hermesagent" => Some(Provider::Hermes),
        "mastra" | "mastracode" => Some(Provider::MastraCode),
        "devin" => Some(Provider::Devin),
        "terminal" | "shell" => Some(Provider::Terminal),
        _ => None,
    }
}

fn valid_model_name(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 128
        && !model
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
}

/// Folders that typically hold one project per child directory.
const PROJECT_ROOTS: &[&str] = &[
    "Code",
    "code",
    "Projects",
    "projects",
    "src",
    "dev",
    "Developer",
];

fn directory_candidates(sessions: &[AgentSession], home: Option<&Path>) -> Vec<PathBuf> {
    let mut recent = sessions
        .iter()
        .map(|session| (session.updated_at, project_group_path(&session.cwd)))
        .collect::<Vec<_>>();
    recent.sort_by(|left, right| right.0.cmp(&left.0));
    let mut candidates = Vec::new();
    let mut push = |path: PathBuf| {
        if !candidates.contains(&path) && path.is_dir() {
            candidates.push(path);
        }
    };
    for (_, path) in recent {
        push(path);
    }
    if let Some(home) = home {
        push(home.to_path_buf());
        let mut read_roots = Vec::new();
        for root in PROJECT_ROOTS {
            let root = home.join(root);
            // Case-insensitive filesystems resolve Code and code to one folder.
            let Some(identity) = directory_identity(&root) else {
                continue;
            };
            if read_roots.contains(&identity) {
                continue;
            }
            read_roots.push(identity);
            let Ok(entries) = std::fs::read_dir(&root) else {
                continue;
            };
            let mut children = entries
                .filter_map(Result::ok)
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
                .map(|entry| entry.path())
                .collect::<Vec<_>>();
            children.sort();
            for child in children {
                push(child);
            }
        }
    }
    candidates
}

#[cfg(unix)]
fn directory_identity(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = std::fs::metadata(path)
        .ok()
        .filter(|metadata| metadata.is_dir())?;
    Some((metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
fn directory_identity(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().filter(|path| path.is_dir())
}

/// A draft whose first word is an absolute path, such as a dropped or pasted
/// file (`/Users/m/shot.png fix this`), is a task, not a slash command.
fn draft_starts_with_path(input: &str) -> bool {
    let first = input.split(char::is_whitespace).next().unwrap_or_default();
    first.len() > 1 && first[1..].contains('/')
}

fn expand_typed_directory(input: &str, home: Option<&Path>) -> Option<PathBuf> {
    if Path::new(input).is_absolute() {
        return Some(PathBuf::from(input));
    }
    let rest = input.strip_prefix('~')?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    Some(home?.join(rest.trim_start_matches('/')))
}

/// `~`-relative label used for searching and showing picker folders.
pub fn display_directory(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// A remote folder keeps its absolute remote path and names its host, since
/// the local HOME abbreviation does not apply there.
pub(crate) fn remote_directory_label(host: &str, path: &std::path::Path) -> String {
    format!("[{host}] {}", path.display())
}

/// A typed `host:/path` for a watched SSH host, offered even when nothing has
/// run in that folder yet: the local typed-path fast path can only offer
/// folders that exist on this machine.
fn typed_remote_choice(filter: &str, hosts: &BTreeSet<String>) -> Option<DirectoryChoice> {
    let (host, path) = filter.split_once(':')?;
    if !hosts.contains(host) {
        return None;
    }
    let path = path.trim();
    if !path.starts_with('/') {
        return None;
    }
    let path = PathBuf::from(path.trim_end_matches('/'));
    Some(DirectoryChoice {
        label: remote_directory_label(host, &path),
        path: if path.as_os_str().is_empty() {
            PathBuf::from("/")
        } else {
            path
        },
        host: Some(host.to_owned()),
    })
}

pub(crate) fn project_group_path(path: &std::path::Path) -> PathBuf {
    let components = path.components().collect::<Vec<_>>();
    let worktree_marker = components
        .windows(2)
        .position(|pair| pair[0].as_os_str() == ".claude" && pair[1].as_os_str() == "worktrees");
    worktree_marker
        .map(|index| components[..index].iter().collect())
        .unwrap_or_else(|| path.to_path_buf())
}

#[derive(Debug, PartialEq, Eq)]
struct ChoicesKey {
    needle: String,
    epoch: u64,
    scope: Scope,
    sizes: (usize, usize, usize, usize, usize),
}

#[derive(Debug)]
struct ChoicesCache {
    key: ChoicesKey,
    order: Vec<usize>,
}

/// How a picker query matched a row's name, folder or ID.
#[derive(Clone, Copy)]
enum LabelMatch {
    TitleWord,
    TitleWords,
    Title,
    Label,
}

/// Higher ranks first. A name match leads a mention in the chat, a chat that
/// keeps coming back to the query leads a passing mention, and either loses
/// ground with idle time: 1.5 points after a week, 5 or more after 2 months.
fn match_score(
    label: Option<LabelMatch>,
    text: Option<crate::history_index::TextRank>,
    idle_ms: u64,
) -> f64 {
    let base = match label {
        Some(LabelMatch::TitleWord) => 6.0,
        Some(LabelMatch::TitleWords) => 5.0,
        Some(LabelMatch::Title) => 4.0,
        Some(LabelMatch::Label) => 3.0,
        None => 2.0 - 0.375 * text.map_or(0.0, |rank| f64::from(rank.looseness())),
    };
    let mentions = 0.5 * text.map_or(0.0, |rank| f64::from(rank.mention_steps()));
    // Whole hours, so near-simultaneous sessions fall to the text rank.
    let idle_weeks = (idle_ms / 3_600_000) as f64 / (7.0 * 24.0);
    base + mentions - 1.5 * (1.0 + idle_weeks).log2()
}

#[derive(Debug)]
struct TextRankCache {
    needle: String,
    shape: (usize, usize, usize),
    ranks: HashMap<String, Option<crate::history_index::TextRank>>,
}

pub(crate) fn abbreviate_home(path: &std::path::Path) -> String {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .and_then(|home| path.strip_prefix(home).ok().map(PathBuf::from))
        .map(|relative| format!("~/{}", relative.display()))
        .unwrap_or_else(|| path.display().to_string())
}

/// Window `text` around its match for `needle`, and the byte range of that
/// match inside the flattened snippet when it survived the cut. `lower` is
/// `text` ASCII-lowercased, kept by the caller so a redraw does not lowercase
/// a transcript of hundreds of kilobytes.
fn present_snippet(
    text: &str,
    lower: &str,
    needle: &str,
    width: usize,
    typos: bool,
) -> Option<(String, Option<std::ops::Range<usize>>)> {
    // Only the short window the index kept may be read word by word.
    let hit = crate::history_index::text_hit_lower(lower, needle).or_else(|| {
        typos
            .then(|| crate::history_index::typo_hit_lower(lower, needle))
            .flatten()
    })?;
    let len = hit.end.saturating_sub(hit.start).max(1);
    let snippet = snippet_around(text, hit.start, len, width);
    let range = if typos {
        crate::history_index::text_hit_or_typo(&snippet, needle)
    } else {
        crate::history_index::text_hit(&snippet, needle)
    }
    .map(|hit| hit.start..hit.end);
    Some((snippet, range))
}

/// About `width` characters of `text` around the match at byte `start`, on
/// one line, with the match a third of the way in.
fn snippet_around(text: &str, start: usize, len: usize, width: usize) -> String {
    let flatten = |part: &str| part.split_whitespace().collect::<Vec<_>>().join(" ");
    let end = (start + len).min(text.len());
    // Only a window around the match is flattened; transcripts run to
    // hundreds of kilobytes and this runs on every redraw.
    let mut from = start.saturating_sub(width * 4);
    while !text.is_char_boundary(from) {
        from -= 1;
    }
    let mut to = (end + width * 4).min(text.len());
    while !text.is_char_boundary(to) {
        to += 1;
    }
    let (raw_before, raw_after) = (&text[from..start], &text[end..to]);
    let (before, matched, after) = (
        flatten(raw_before),
        flatten(&text[start..end]),
        flatten(raw_after),
    );
    let after_room = if to < text.len() {
        usize::MAX
    } else {
        after.chars().count() + 1
    };
    let lead = (width / 3).max(
        width
            .saturating_sub(matched.chars().count() + 1)
            .saturating_sub(after_room),
    );
    let before_chars = before.chars().count();
    let mut snippet = String::new();
    if before_chars > lead || from > 0 {
        snippet.push('…');
        snippet.extend(before.chars().skip((before_chars + 1).saturating_sub(lead)));
    } else {
        snippet.push_str(&before);
    }
    if !before.is_empty() && raw_before.ends_with(char::is_whitespace) {
        snippet.push(' ');
    }
    snippet.push_str(&matched);
    if !after.is_empty() && raw_after.starts_with(char::is_whitespace) {
        snippet.push(' ');
    }
    let room = width.saturating_sub(snippet.chars().count());
    if after.chars().count() > room || (to < text.len() && !after.is_empty()) {
        snippet.extend(after.chars().take(room.saturating_sub(1)));
        snippet.push('…');
    } else {
        snippet.push_str(&after);
    }
    snippet
}

impl App {
    /// Rows the VM disk view can select: sandboxes, then cleanups.
    pub fn vm_disk_rows(&self) -> (usize, usize) {
        self.vm_disk
            .as_ref()
            .map_or((0, 0), |report| (report.vms.len(), report.cleanup.len()))
    }

    pub fn vm_disk_selected_cleanup(&self) -> Option<&crate::vm_disk::CleanupCandidate> {
        let report = self.vm_disk.as_ref()?;
        self.vm_disk_cursor
            .checked_sub(report.vms.len())
            .and_then(|index| report.cleanup.get(index))
    }

    /// A fresh report keeps the same row selected where it can.
    pub fn set_vm_disk(&mut self, report: Arc<crate::vm_disk::Report>) {
        let rows = report.vms.len() + report.cleanup.len();
        self.vm_disk = Some(report);
        if self.vm_disk_cursor >= rows {
            self.vm_disk_cursor = rows.saturating_sub(1);
        }
        if self.vm_disk_confirm && self.vm_disk_selected_cleanup().is_none() {
            self.vm_disk_confirm = false;
        }
    }

    pub fn vm_disk_key(&mut self, code: crossterm::event::KeyCode) -> AppAction {
        use crossterm::event::KeyCode;
        if self.vm_disk_confirm {
            self.vm_disk_confirm = false;
            if matches!(code, KeyCode::Char('y') | KeyCode::Char('Y')) {
                if let Some(candidate) = self.vm_disk_selected_cleanup().cloned() {
                    self.vm_disk_busy = Some(candidate.title.clone());
                    return AppAction::VmDiskCleanup {
                        id: candidate.id.clone(),
                        expected: candidate,
                    };
                }
            }
            return AppAction::None;
        }
        let (vms, cleanups) = self.vm_disk_rows();
        let rows = vms + cleanups;
        match code {
            KeyCode::Esc | KeyCode::Char('q') => self.overlay = Overlay::None,
            KeyCode::Up => self.vm_disk_cursor = self.vm_disk_cursor.saturating_sub(1),
            KeyCode::Down if self.vm_disk_cursor + 1 < rows => self.vm_disk_cursor += 1,
            KeyCode::PageUp => self.vm_disk_cursor = self.vm_disk_cursor.saturating_sub(10),
            KeyCode::PageDown => {
                self.vm_disk_cursor = (self.vm_disk_cursor + 10).min(rows.saturating_sub(1))
            }
            KeyCode::Home => self.vm_disk_cursor = 0,
            KeyCode::End => self.vm_disk_cursor = rows.saturating_sub(1),
            // Jump between the sandbox list and the cleanups below it.
            KeyCode::Tab if cleanups > 0 => {
                self.vm_disk_cursor = if self.vm_disk_cursor >= vms { 0 } else { vms }
            }
            KeyCode::Enter if self.vm_disk_busy.is_none() => {
                if self.vm_disk_selected_cleanup().is_some() {
                    self.vm_disk_confirm = true;
                }
            }
            KeyCode::Char('r') => return AppAction::VmDiskRescan,
            _ => {}
        }
        AppAction::None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use crate::domain::{Capability, Provider, Runtime, SessionKind};

    use super::*;

    fn session(id: &str, state: SessionState) -> AgentSession {
        AgentSession {
            id: id.into(),
            provider_session_id: id.into(),
            provider: Provider::Claude,
            runtime: Runtime::Host,
            kind: SessionKind::Background,
            name: id.into(),
            cwd: PathBuf::from("/work"),
            state,
            summary: format!("summary {id}"),
            wake: None,
            raw_state: None,
            pid: None,
            started_at: None,
            updated_at: None,
            pull_requests: None,
            capabilities: BTreeSet::from([Capability::Inspect]),
        }
    }

    fn remote_session(id: &str, host: &str, cwd: &str, state: SessionState) -> AgentSession {
        AgentSession {
            runtime: Runtime::Ssh { host: host.into() },
            cwd: cwd.into(),
            id: format!("ssh:{host}:{id}"),
            ..session(id, state)
        }
    }

    #[test]
    fn the_folder_picker_offers_remote_folders_and_launches_on_that_host() {
        let remote = remote_session(
            "ses_one",
            "176",
            "/home/bpang/mywork/ns3",
            SessionState::Completed,
        );
        let mut app = app_with(vec![remote, session("local", SessionState::Completed)]);
        app.open_directory_picker();

        let choices = app.directory_choices();
        let remote_index = choices
            .iter()
            .position(|choice| choice.host.as_deref() == Some("176"))
            .expect("remote folder in the picker");
        assert_eq!(
            choices[remote_index].path,
            PathBuf::from("/home/bpang/mywork/ns3")
        );
        assert!(choices[remote_index].label.starts_with("[176] "));
        assert!(choices.iter().all(|choice| choice.host.is_some()
            || choice.path != PathBuf::from("/home/bpang/mywork/ns3")));

        app.directory_selection = remote_index;
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(
            app.launch_directory_override,
            Some(LaunchDirectory::Remote {
                host: "176".into(),
                path: PathBuf::from("/home/bpang/mywork/ns3"),
            })
        );

        app.start_new_session(None);
        app.input = "fix the sim".into();
        assert_eq!(
            app.activate(),
            AppAction::Launch {
                provider: Provider::Claude,
                model: None,
                prompt: "fix the sim".into(),
                cwd: Some(PathBuf::from("/home/bpang/mywork/ns3")),
                host: Some("176".into()),
            }
        );
        assert_eq!(app.launch_directory_override, None);
    }

    #[test]
    fn a_remote_directory_view_selection_starts_sessions_on_that_host() {
        let remote = remote_session(
            "ses_one",
            "176",
            "/home/bpang/mywork/ns3",
            SessionState::Working,
        );
        let mut app = app_with(vec![remote]);
        app.set_view_mode(ViewMode::Directory);
        assert_eq!(
            app.launch_directory(),
            Some(LaunchDirectory::Remote {
                host: "176".into(),
                path: PathBuf::from("/home/bpang/mywork/ns3"),
            })
        );
        app.start_new_session(None);
        app.input = "build".into();
        assert_eq!(
            app.activate(),
            AppAction::Launch {
                provider: Provider::Claude,
                model: None,
                prompt: "build".into(),
                cwd: Some(PathBuf::from("/home/bpang/mywork/ns3")),
                host: Some("176".into()),
            }
        );
    }

    #[test]
    fn moving_a_session_offers_no_remote_folders() {
        let remote = remote_session(
            "ses_one",
            "176",
            "/home/bpang/mywork/ns3",
            SessionState::Completed,
        );
        let mut app = app_with(vec![remote, session("local", SessionState::Completed)]);
        app.select_and_reveal_session("local");
        app.start_move();
        assert!(app.moving_session.is_some());
        assert!(app.remote_directory_candidates.is_empty());
        assert!(app
            .directory_choices()
            .iter()
            .all(|choice| choice.host.is_none()));
    }

    #[test]
    fn work_view_filters_both_lists_and_restores_the_personal_draft() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let personal = dir.path().join("personal");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&personal).unwrap();
        let mut a = session("work-chat", SessionState::Working);
        a.cwd = work.clone();
        let mut b = session("personal-chat", SessionState::Working);
        b.cwd = personal;
        let mut app = App::new(SessionSnapshot {
            sessions: vec![a, b],
            ..Default::default()
        });
        app.work_roots = crate::work_view::WorkRoots::new(vec![work.clone()]);
        app.selection = Some(SelectionKey::Session("personal-chat".into()));
        app.filter = "personal".into();
        app.input = "private unsent draft".into();
        app.overlay = Overlay::Composer(ComposerMode::NewSession);
        assert!(app.set_scope(Scope::Work, None).is_none());
        assert!(app.input.is_empty());
        assert_eq!(app.overlay, Overlay::None);
        for mode in [ViewMode::Status, ViewMode::Directory] {
            app.set_view_mode(mode);
            assert_eq!(
                app.groups().iter().map(|g| g.sessions.len()).sum::<usize>(),
                1
            );
            assert!(!app.select_and_reveal_session("personal-chat"));
        }
        app.directory_candidates = vec![work.clone(), dir.path().join("personal")];
        assert_eq!(
            app.directory_choices()
                .into_iter()
                .map(|choice| choice.path)
                .collect::<Vec<_>>(),
            vec![work]
        );
        app.open_restore_picker(Vec::new());
        assert!(app.hidden_choices().iter().all(|r| r.id == "work-chat"));
        app.set_scope(Scope::All, None);
        assert_eq!(app.filter, "personal");
        assert_eq!(app.input, "private unsent draft");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("personal-chat".into()))
        );
    }

    #[test]
    fn personal_view_hides_work_rows_and_restores_the_draft() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let personal = dir.path().join("personal");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&personal).unwrap();
        let mut a = session("work-chat", SessionState::Working);
        a.cwd = work.clone();
        let mut b = session("personal-chat", SessionState::Working);
        b.cwd = personal.clone();
        let mut app = App::new(SessionSnapshot {
            sessions: vec![a, b],
            ..Default::default()
        });
        app.work_roots = crate::work_view::WorkRoots::new(vec![work.clone()]);
        app.selection = Some(SelectionKey::Session("work-chat".into()));
        app.input = "work unsent draft".into();
        app.overlay = Overlay::Composer(ComposerMode::NewSession);
        assert!(app.set_scope(Scope::Personal, None).is_none());
        assert!(app.input.is_empty());
        for mode in [ViewMode::Status, ViewMode::Directory] {
            app.set_view_mode(mode);
            assert_eq!(
                app.groups().iter().map(|g| g.sessions.len()).sum::<usize>(),
                1
            );
            assert!(!app.select_and_reveal_session("work-chat"));
            assert!(app.select_and_reveal_session("personal-chat"));
        }
        app.directory_candidates = vec![work.clone(), personal.clone()];
        assert_eq!(
            app.directory_choices()
                .into_iter()
                .map(|choice| choice.path)
                .collect::<Vec<_>>(),
            vec![personal]
        );
        app.open_restore_picker(Vec::new());
        assert!(app.hidden_choices().iter().all(|r| r.id != "work-chat"));
        app.set_scope(Scope::All, None);
        assert_eq!(app.input, "work unsent draft");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
    }

    #[test]
    fn switching_straight_between_work_and_personal_restores_on_the_way_back() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let personal = dir.path().join("personal");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&personal).unwrap();
        let mut a = session("work-chat", SessionState::Working);
        a.cwd = work.clone();
        let mut b = session("personal-chat", SessionState::Working);
        b.cwd = personal;
        let mut app = App::new(SessionSnapshot {
            sessions: vec![a, b],
            ..Default::default()
        });
        app.work_roots = crate::work_view::WorkRoots::new(vec![work]);
        app.filter = "chat".into();
        app.set_scope(Scope::Work, None);
        assert!(app.filter.is_empty());
        assert_eq!(
            app.set_scope(Scope::Personal, Some("work-chat".into())),
            Some("personal-chat".into())
        );
        assert_eq!(app.scope, Scope::Personal);
        assert_eq!(
            app.groups().iter().map(|g| g.sessions.len()).sum::<usize>(),
            1
        );
        app.set_scope(Scope::All, None);
        assert_eq!(app.filter, "chat");
        assert_eq!(
            app.groups().iter().map(|g| g.sessions.len()).sum::<usize>(),
            2
        );
    }

    #[test]
    fn work_view_keeps_a_draft_for_a_work_folder_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let personal = dir.path().join("personal");
        std::fs::create_dir_all(&work).unwrap();
        std::fs::create_dir_all(&personal).unwrap();
        let mut a = session("work-chat", SessionState::Working);
        a.cwd = work.clone();
        let mut b = session("personal-chat", SessionState::Working);
        b.cwd = personal;
        let mut app = App::new(SessionSnapshot {
            sessions: vec![a, b],
            ..Default::default()
        });
        app.work_roots = crate::work_view::WorkRoots::new(vec![work.clone()]);

        app.selection = Some(SelectionKey::Session("work-chat".into()));
        app.overlay = Overlay::Composer(ComposerMode::NewSession);
        app.launch_directory_override = Some(LaunchDirectory::Local(work.clone()));
        app.input = "work draft".into();
        app.set_scope(Scope::Work, None);
        assert_eq!(app.input, "work draft");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(
            app.launch_directory(),
            Some(LaunchDirectory::Local(work.clone()))
        );
        app.set_scope(Scope::All, None);
        assert_eq!(app.input, "work draft");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));

        app.overlay = Overlay::Peek;
        app.input = "reply to work".into();
        app.set_scope(Scope::Work, None);
        assert_eq!(app.input, "reply to work");
        assert_eq!(app.overlay, Overlay::Peek);
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("work-chat".into()))
        );
        app.set_scope(Scope::All, None);
        assert_eq!(app.input, "reply to work");

        app.selection = Some(SelectionKey::Session("personal-chat".into()));
        app.input = "personal reply".into();
        app.set_scope(Scope::Work, None);
        assert!(app.input.is_empty());
        assert_eq!(app.overlay, Overlay::None);
        app.set_scope(Scope::All, None);
        assert_eq!(app.input, "personal reply");
        assert_eq!(app.overlay, Overlay::Peek);
    }

    #[test]
    fn work_view_native_toggle_returns_to_the_previous_chat() {
        let dir = tempfile::tempdir().unwrap();
        let mut a = session("work-chat", SessionState::Working);
        a.cwd = dir.path().into();
        let b = session("personal-chat", SessionState::Completed);
        let mut app = App::new(SessionSnapshot {
            sessions: vec![a, b],
            ..Default::default()
        });
        app.work_roots = crate::work_view::WorkRoots::new(vec![dir.path().into()]);
        assert_eq!(
            app.set_scope(Scope::Work, Some("personal-chat".into())),
            Some("work-chat".into())
        );
        assert_eq!(
            app.set_scope(Scope::All, Some("work-chat".into())),
            Some("personal-chat".into())
        );
        assert_eq!(
            app.set_scope(Scope::Work, Some("work-chat".into())),
            Some("work-chat".into())
        );
        app.set_scope(Scope::All, None);
        app.work_roots = Default::default();
        assert_eq!(
            app.set_scope(Scope::Work, Some("personal-chat".into())),
            None
        );
        assert!(app.groups().is_empty());
    }

    #[test]
    fn reminder_visibility_commands_target_the_selected_session() {
        let mut item = session("opencode:host:ses_outreach", SessionState::Completed);
        item.provider = Provider::OpenCode;
        let mut app = App::new(SessionSnapshot {
            sessions: vec![item],
            ..SessionSnapshot::default()
        });
        app.selection = Some(SelectionKey::Session("opencode:host:ses_outreach".into()));
        for (command, defer) in [
            ("/keep", None),
            ("/defer", Some("")),
            ("/defer +2d Check replies", Some("+2d Check replies")),
        ] {
            app.input = command.into();
            assert_eq!(
                app.submit_composer(ComposerMode::NewSession),
                AppAction::ScheduleVisibility {
                    session_id: "opencode:host:ses_outreach".into(),
                    defer: defer.map(str::to_owned)
                }
            );
        }
    }

    #[test]
    fn scheduled_sessions_are_put_away_in_both_views_and_return_when_busy() {
        let snapshot = || SessionSnapshot {
            sessions: vec![
                session("active", SessionState::Working),
                session("later", SessionState::Scheduled),
            ],
            warnings: vec![],
        };
        for mode in [ViewMode::Directory, ViewMode::Status] {
            let mut app = App::new(snapshot());
            app.view_mode = mode;
            app.rebuild_group_cache();
            assert_eq!(app.groups().last().unwrap().key, SCHEDULED_GROUP_KEY);
            assert!(!app
                .selectable_keys()
                .contains(&SelectionKey::Session("later".into())));
            app.toggle_scheduled();
            assert!(app
                .selectable_keys()
                .contains(&SelectionKey::Session("later".into())));
            app.toggle_scheduled();
            for state in [
                SessionState::Working,
                SessionState::NeedsInput,
                SessionState::Completed,
            ] {
                let mut next = snapshot();
                next.sessions[1].state = state;
                app.replace_snapshot(next);
                assert!(app
                    .selectable_keys()
                    .contains(&SelectionKey::Session("later".into())));
                assert!(!app.groups().iter().any(|g| g.key == SCHEDULED_GROUP_KEY));
            }
        }
    }

    #[test]
    fn scheduled_and_paused_follow_active_groups_in_both_views() {
        for mode in [ViewMode::Directory, ViewMode::Status] {
            let mut app = App::new(SessionSnapshot {
                sessions: vec![
                    session("paused", SessionState::Completed),
                    session("scheduled", SessionState::Scheduled),
                    session("active", SessionState::Working),
                ],
                ..SessionSnapshot::default()
            });
            app.paused.insert("paused".into(), 1);
            app.view_mode = mode;
            app.rebuild_group_cache();
            let keys: Vec<_> = app
                .groups()
                .iter()
                .map(|group| group.key.as_str())
                .collect();
            assert_eq!(
                &keys[keys.len() - 2..],
                &[PAUSED_GROUP_KEY, SCHEDULED_GROUP_KEY]
            );
            assert!(!app
                .selectable_keys()
                .contains(&SelectionKey::Session("scheduled".into())));
            app.toggle_scheduled();
            assert!(app
                .selectable_keys()
                .contains(&SelectionKey::Session("scheduled".into())));
            assert_eq!(app.groups().last().unwrap().key, SCHEDULED_GROUP_KEY);
        }
    }

    #[test]
    fn scheduled_parent_with_a_running_child_stays_in_its_directory() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![
                session("opencode:host:ses_parent", SessionState::Scheduled),
                session("opencode:host:ses_child", SessionState::Working),
            ],
            warnings: vec![],
        });
        app.view_mode = ViewMode::Directory;
        app.set_session_parents(HashMap::from([("ses_child".into(), "ses_parent".into())]));
        assert!(!app.groups().iter().any(|g| g.key == SCHEDULED_GROUP_KEY));
        assert!(app
            .selectable_keys()
            .contains(&SelectionKey::Session("opencode:host:ses_parent".into())));
    }

    #[test]
    fn typing_host_path_offers_any_folder_on_a_watched_host() {
        let mut app = app_with(vec![]);
        app.ssh_targets = crate::adapters::SshTargetList::enabled(
            vec!["176".into()],
            std::env::temp_dir().join("agentview-test-unused.json"),
        );
        app.open_directory_picker();
        app.directory_filter = "176:/extra".into();
        app.directory_selection = 0;

        let choices = app.directory_choices();
        assert_eq!(
            choices.first(),
            Some(&DirectoryChoice {
                label: "[176] /extra".into(),
                path: PathBuf::from("/extra"),
                host: Some("176".into()),
            })
        );

        // Trailing slashes collapse and the root is accepted.
        app.directory_filter = "176:/".into();
        assert_eq!(
            app.directory_choices().first().unwrap().path,
            PathBuf::from("/")
        );

        // Unwatched hosts and relative paths get nothing.
        app.directory_filter = "999:/extra".into();
        assert!(app.directory_choices().is_empty());
        app.directory_filter = "176:extra".into();
        assert!(app.directory_choices().is_empty());

        // An unknown host prefix never becomes a local typed path either.
        app.directory_filter = "999:/etc".into();
        assert!(app.directory_choices().is_empty());
    }

    #[test]
    fn navigation_wraps_across_headers_and_rows() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![
                session("one", SessionState::Working),
                session("two", SessionState::Completed),
            ],
            warnings: vec![],
        });

        assert_eq!(app.selection, Some(SelectionKey::Session("one".into())));
        app.selection = Some(SelectionKey::Session("two".into()));
        assert_eq!(app.selection, Some(SelectionKey::Session("two".into())));
        app.select_next();
        assert_eq!(
            app.selection,
            Some(SelectionKey::Group("state:Working".into()))
        );
    }

    #[test]
    fn a_pasted_image_launches_with_its_path_in_place_of_the_token() {
        let mut app = app_with(vec![session("one", SessionState::Working)]);

        assert_eq!(app.request_image_paste(), AppAction::PasteImage);
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        app.attach_image(PathBuf::from("/state/images/a.png"));
        app.paste_input("fix this and");
        app.push_input(' ');
        app.attach_image(PathBuf::from("/state/images/b.png"));
        assert_eq!(app.input, "[Image #1] fix this and [Image #2] ");

        match app.activate() {
            AppAction::Launch { prompt, .. } => assert_eq!(
                prompt,
                "/state/images/a.png fix this and /state/images/b.png"
            ),
            other => panic!("expected a launch, got {other:?}"),
        }
        assert!(app.pasted.images.is_empty());
    }

    #[test]
    fn backspace_removes_a_pasted_image_token_in_one_press() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![session("one", SessionState::Working)],
            warnings: vec![],
        });

        app.request_image_paste();
        app.paste_input("look");
        app.push_input(' ');
        app.attach_image(PathBuf::from("/state/images/a.png"));
        app.pop_input();
        app.pop_input();
        assert_eq!(app.input, "look ");
        app.pop_input();
        assert_eq!(app.input, "look");
    }

    #[test]
    fn a_long_paste_shows_as_a_summary_and_launches_with_its_text() {
        let mut app = app_with(vec![session("one", SessionState::Working)]);

        app.paste_input("short paste");
        assert_eq!(app.input, "short paste");
        app.paste_input(" ");
        app.paste_input("a\nb\nc");
        app.paste_input(" then ");
        app.paste_input(&"x".repeat(151));
        app.move_input_cursor(CursorMovement::LineStart);
        app.paste_input("d\ne\nf\n[Image #1]\n[Pasted ~3 lines]");
        assert_eq!(
            app.input,
            "[Pasted ~5 lines]short paste [Pasted ~3 lines] then [Pasted ~1 lines]"
        );

        match app.activate() {
            AppAction::Launch { prompt, .. } => assert_eq!(
                prompt,
                format!(
                    "d\ne\nf\n[Image #1]\n[Pasted ~3 lines]short paste a\nb\nc then {}",
                    "x".repeat(151)
                )
            ),
            other => panic!("expected a launch, got {other:?}"),
        }
    }

    #[test]
    fn a_repeated_summary_gets_its_own_token_and_backspace_drops_it() {
        let mut app = app_with(vec![session("one", SessionState::Working)]);

        app.paste_input("one\ntwo\nthree");
        app.paste_input("four\nfive\nsix");
        assert_eq!(app.input, "[Pasted ~3 lines][Pasted ~3 lines #2]");
        app.pop_input();
        assert_eq!(app.input, "[Pasted ~3 lines]");
        assert_eq!(app.submitted_input(), "one\ntwo\nthree");

        app.pop_input();
        assert!(app.input.is_empty());
        app.paste_input("seven\neight\nnine");
        assert_eq!(app.input, "[Pasted ~3 lines]");
        assert_eq!(app.submitted_input(), "seven\neight\nnine");
    }

    #[test]
    fn pasting_many_lines_makes_one_draft_and_never_submits() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![session("one", SessionState::Working)],
            warnings: vec![],
        });

        app.paste_input("first line\r\nsecond line\rthird line\r");

        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "[Pasted ~4 lines]");

        app.paste_input("\u{1b}[31mfour\u{7}th\t!");
        assert_eq!(app.input, "[Pasted ~4 lines][31mfourth\t!");
        assert_eq!(
            app.submitted_input(),
            "first line\nsecond line\nthird line\n[31mfourth\t!"
        );

        app.escape();
        app.paste_input("");
        assert_eq!(app.overlay, Overlay::None);
        assert!(app.input.is_empty());
    }

    #[test]
    fn pasting_into_the_model_picker_keeps_the_filter_on_one_line() {
        let mut app = App::new(SessionSnapshot::default());
        app.start_new_session(None);
        app.open_model_picker();

        app.paste_input("sonnet\r\nopus");

        assert_eq!(app.overlay, Overlay::ModelPicker);
        assert_eq!(app.model_filter, "sonnet opus");
    }

    #[test]
    fn pasting_into_single_line_fields_turns_line_breaks_and_tabs_into_spaces() {
        let single_line_overlays = [
            Overlay::ModelPicker,
            Overlay::Composer(ComposerMode::Filter),
            Overlay::Composer(ComposerMode::Rename {
                session_id: "one".into(),
            }),
            Overlay::Composer(ComposerMode::MigrationName {
                session_id: "one".into(),
                target: Provider::Codex,
            }),
        ];
        for overlay in single_line_overlays {
            let mut app = App::new(SessionSnapshot {
                sessions: vec![session("one", SessionState::Working)],
                warnings: vec![],
            });
            app.overlay = overlay.clone();

            app.paste_input("alpha\r\nbeta\tgamma\n");

            let field = if overlay == Overlay::ModelPicker {
                &app.model_filter
            } else {
                &app.input
            };
            assert_eq!(field, "alpha beta gamma ", "{overlay:?}");
        }

        let mut app = App::new(SessionSnapshot::default());
        app.start_new_session(None);
        app.paste_input("alpha\nbeta\tgamma");
        assert_eq!(app.input, "alpha\nbeta\tgamma");
    }

    #[test]
    fn only_known_dashboard_commands_count_as_commands() {
        for command in DASHBOARD_COMMANDS {
            let mut app = App::new(SessionSnapshot::default());
            app.start_new_session(None);
            app.input = format!("{} codex", command.to_ascii_uppercase());
            assert!(app.draft_is_dashboard_command(), "{command}");

            app.submit_new_session(command.to_string(), PastedParts::default());
            assert!(
                !app.notice
                    .as_deref()
                    .is_some_and(|notice| notice.starts_with("unknown dashboard command")),
                "{command} is not handled by submit_new_session"
            );
        }

        let mut app = App::new(SessionSnapshot::default());
        app.start_new_session(None);
        for draft in ["/Users/me/notes.txt", "/tmp", "/", "fix /help", ""] {
            app.input = draft.into();
            assert!(!app.draft_is_dashboard_command(), "{draft}");
        }
        app.input = "/help".into();
        app.overlay = Overlay::Composer(ComposerMode::Filter);
        assert!(!app.draft_is_dashboard_command());
    }

    #[test]
    fn a_draft_starting_with_a_dropped_file_path_launches() {
        let mut app = App::new(SessionSnapshot::default());
        app.start_new_session(None);
        let draft = r"/Users/m/Gifs/CleanShot\ 2026-10-21\ at\ 10.40.06\ PM@2x.png fix this";
        app.input = draft.into();
        match app.submit_composer(ComposerMode::NewSession) {
            AppAction::Launch { prompt, .. } => assert_eq!(prompt, draft),
            other => panic!("expected a launch, got {other:?}"),
        }
    }

    #[test]
    fn an_unknown_command_keeps_the_draft() {
        let mut app = App::new(SessionSnapshot::default());
        app.start_new_session(None);
        app.input = "/hlep me".into();
        assert!(matches!(
            app.submit_composer(ComposerMode::NewSession),
            AppAction::None
        ));
        assert_eq!(app.input, "/hlep me");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert!(app
            .notice
            .as_deref()
            .is_some_and(|notice| notice.starts_with("unknown dashboard command")));
    }

    #[test]
    fn collapse_removes_group_children_from_navigation() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![session("one", SessionState::Working)],
            warnings: vec![],
        });
        app.selection = Some(SelectionKey::Group("state:Working".into()));

        app.activate();

        assert_eq!(app.selectable_keys().len(), 1);
    }

    #[test]
    fn group_jumps_keep_the_row_position_and_wrap() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![
                session("a1", SessionState::Working),
                session("a2", SessionState::Working),
                session("a3", SessionState::Working),
                session("b1", SessionState::Completed),
                session("b2", SessionState::Completed),
            ],
            warnings: vec![],
        });
        let headers: Vec<SelectionKey> = app
            .selectable_keys()
            .into_iter()
            .filter(|key| matches!(key, SelectionKey::Group(_)))
            .collect();
        assert_eq!(headers.len(), 2);

        // The third session of a folder lands on the shorter folder's last one.
        app.selection = Some(SelectionKey::Session("a3".into()));
        app.select_across_groups(1);
        assert_eq!(app.selection, Some(SelectionKey::Session("b2".into())));
        // And coming back keeps that second position.
        app.select_across_groups(-1);
        assert_eq!(app.selection, Some(SelectionKey::Session("a2".into())));
        app.select_across_groups(1);
        assert_eq!(app.selection, Some(SelectionKey::Session("b2".into())));

        // Down from the last folder wraps to the first, same position.
        app.selection = Some(SelectionKey::Session("b1".into()));
        app.select_across_groups(1);
        assert_eq!(app.selection, Some(SelectionKey::Session("a1".into())));
        app.select_across_groups(-1);
        assert_eq!(app.selection, Some(SelectionKey::Session("b1".into())));

        // A header stays a header.
        app.selection = Some(headers[1].clone());
        app.select_across_groups(-1);
        assert_eq!(app.selection.as_ref(), Some(&headers[0]));
    }

    #[test]
    fn group_jumps_land_on_the_header_of_a_collapsed_folder() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![
                session("a1", SessionState::Working),
                session("a2", SessionState::Working),
                session("b1", SessionState::Completed),
                session("b2", SessionState::Completed),
            ],
            warnings: vec![],
        });
        app.collapsed.insert("state:Completed".into());

        app.selection = Some(SelectionKey::Session("a2".into()));
        app.select_across_groups(1);
        assert_eq!(
            app.selection,
            Some(SelectionKey::Group("state:Completed".into()))
        );
    }

    #[test]
    fn large_groups_reveal_one_bounded_page_at_a_time() {
        let sessions = (0..61)
            .map(|index| session(&format!("session-{index:02}"), SessionState::Working))
            .collect();
        let mut app = app_with(sessions);
        let group = app.groups()[0].clone();

        assert_eq!(app.visible_session_count(&group), SESSION_PAGE_SIZE);
        assert_eq!(app.hidden_session_count(&group), 36);
        assert_eq!(app.selectable_keys().len(), 27);
        assert_eq!(
            app.selectable_keys().last(),
            Some(&SelectionKey::ShowMore("state:Working".into()))
        );

        app.selection = Some(SelectionKey::ShowMore("state:Working".into()));
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("session-25".into()))
        );
        assert_eq!(app.visible_session_count(&group), 50);
        assert_eq!(app.hidden_session_count(&group), 11);

        app.replace_snapshot(app.snapshot.clone());
        assert_eq!(app.visible_session_count(&group), 50);
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("session-25".into()))
        );

        app.selection = Some(SelectionKey::ShowMore("state:Working".into()));
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("session-50".into()))
        );
        assert_eq!(app.visible_session_count(&group), 61);
        assert_eq!(app.hidden_session_count(&group), 0);
        assert!(!app
            .selectable_keys()
            .iter()
            .any(|key| matches!(key, SelectionKey::ShowMore(_))));
    }

    #[test]
    fn post_launch_selection_expands_its_group_and_reveals_the_exact_row() {
        let sessions = (0..40)
            .map(|index| session(&format!("session-{index:02}"), SessionState::Working))
            .collect();
        let mut app = App::new(SessionSnapshot {
            sessions,
            warnings: Vec::new(),
        });
        app.set_session_page_size(5);
        let group_key = app.groups()[0].key.clone();
        app.collapsed.insert(group_key.clone());

        assert!(app.select_and_reveal_session("session-30"));

        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("session-30".into()))
        );
        assert!(!app.collapsed.contains(&group_key));
        assert!(app
            .selectable_keys()
            .contains(&SelectionKey::Session("session-30".into())));
        assert!(!app.select_and_reveal_session("missing"));
    }

    #[test]
    fn visible_page_size_tracks_the_viewport_and_remains_bounded() {
        let sessions = (0..61)
            .map(|index| session(&format!("session-{index:02}"), SessionState::Working))
            .collect();
        let mut app = app_with(sessions);

        app.set_session_page_size(10);
        assert_eq!(app.session_page_size(), 10);
        assert_eq!(app.visible_session_count(&app.groups()[0]), 10);

        app.selection = Some(SelectionKey::ShowMore("state:Working".into()));
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.visible_session_count(&app.groups()[0]), 20);

        app.set_session_page_size(0);
        assert_eq!(app.session_page_size(), 1);
        assert_eq!(app.visible_session_count(&app.groups()[0]), 1);

        app.set_session_page_size(usize::MAX);
        assert_eq!(app.session_page_size(), SESSION_PAGE_SIZE);
        assert_eq!(
            app.visible_session_count(&app.groups()[0]),
            SESSION_PAGE_SIZE
        );
    }

    #[test]
    fn seventy_thousand_rows_are_grouped_once_across_navigation_and_draw_queries() {
        let sessions = (0..70_000)
            .map(|index| session(&format!("session-{index:05}"), SessionState::Completed))
            .collect();
        let mut app = app_with(sessions);
        assert!(app.includes_completed);
        let rebuilds = app.group_cache_rebuilds;

        for _ in 0..2_000 {
            app.select_next();
            let _ = app.groups();
            let _ = app.selected_session();
        }

        assert_eq!(app.group_cache_rebuilds, rebuilds);
        assert_eq!(app.groups()[0].sessions.len(), 70_000);
        assert!(app.selectable_keys().len() <= SESSION_PAGE_SIZE + 2);

        app.set_filter("session-69999");
        assert_eq!(app.group_cache_rebuilds, rebuilds + 1);
        assert_eq!(app.groups()[0].sessions, vec![69_999]);
    }

    #[test]
    fn live_animation_never_rebuilds_session_indexes() {
        let mut app = app_with(vec![
            session("live", SessionState::Working),
            session("done", SessionState::Completed),
        ]);
        let rebuilds = app.group_cache_rebuilds;
        assert!(app.live_animation_visible());

        assert!(app.advance_live_animation());
        assert!(!app.live_animation_visible());
        assert!(app.advance_live_animation());
        assert!(app.live_animation_visible());
        assert_eq!(app.group_cache_rebuilds, rebuilds);
    }

    fn remove_session(app: &mut App, id: &str) {
        let mut snapshot = app.snapshot.clone();
        snapshot.sessions.retain(|session| session.id != id);
        app.replace_snapshot(snapshot);
    }

    #[test]
    fn hiding_a_row_moves_the_cursor_to_its_neighbour_not_the_top() {
        let mut app = app_with(vec![
            session("needs-a", SessionState::NeedsInput),
            session("needs-b", SessionState::NeedsInput),
            session("done-a", SessionState::Completed),
            session("done-b", SessionState::Completed),
            session("done-c", SessionState::Completed),
        ]);

        // Middle of the completed group: the row that followed it takes over.
        app.selection = Some(SelectionKey::Session("done-b".into()));
        remove_session(&mut app, "done-b");
        assert_eq!(app.selection, Some(SelectionKey::Session("done-c".into())));

        // Last row of the list: fall back to the row before it, still in the
        // same group, rather than jumping to the first group.
        remove_session(&mut app, "done-c");
        assert_eq!(app.selection, Some(SelectionKey::Session("done-a".into())));

        // Last row of its group: stay in the group on the row above it.
        app.selection = Some(SelectionKey::Session("needs-b".into()));
        remove_session(&mut app, "needs-b");
        assert_eq!(app.selection, Some(SelectionKey::Session("needs-a".into())));

        // Only row of its group: the next group's first row is the neighbour.
        remove_session(&mut app, "needs-a");
        assert_eq!(app.selection, Some(SelectionKey::Session("done-a".into())));
    }

    #[test]
    fn hiding_the_last_paged_row_selects_the_row_that_slides_into_view() {
        let mut sessions = (0..26)
            .map(|index| session(&format!("work-{index:02}"), SessionState::Working))
            .collect::<Vec<_>>();
        sessions.push(session("done-a", SessionState::Completed));
        let mut app = app_with(sessions);
        assert_eq!(app.visible_session_count(&app.groups()[0].clone()), 25);

        // work-24 is the last row on the page; work-25 sits behind Show more.
        app.selection = Some(SelectionKey::Session("work-24".into()));
        remove_session(&mut app, "work-24");
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("work-25".into())),
            "the next row in the same group, not the next group"
        );
    }

    #[test]
    fn a_still_present_selection_survives_snapshot_replacement() {
        let mut app = app_with(vec![
            session("one", SessionState::Working),
            session("two", SessionState::Working),
        ]);
        app.selection = Some(SelectionKey::Session("two".into()));
        remove_session(&mut app, "one");
        assert_eq!(app.selection, Some(SelectionKey::Session("two".into())));
    }

    fn hidden(id: &str, name: &str, provider: Provider, hidden_at_ms: u64) -> HiddenSessionRecord {
        HiddenSessionRecord {
            id: id.into(),
            provider: Some(provider),
            name: Some(name.into()),
            hidden_at_ms,
        }
    }

    fn restorable(
        provider_session_id: &str,
        name: &str,
        cwd: &str,
        updated: u64,
    ) -> RestorableSession {
        RestorableSession {
            id: format!("opencode:host:{provider_session_id}"),
            provider_session_id: provider_session_id.into(),
            provider: Provider::OpenCode,
            name: name.into(),
            cwd: PathBuf::from(cwd),
            updated_at_ms: updated,
            transcript: String::new(),
        }
    }

    #[test]
    fn restore_picker_recovers_title_and_provider_for_id_only_hides() {
        let mut app = app_with(Vec::new());
        let id = "opencode:host:ses_hidden";
        app.open_restore_picker(vec![HiddenSessionRecord {
            id: id.into(),
            name: None,
            provider: None,
            hidden_at_ms: 50,
        }]);
        assert_eq!(app.hidden_choices()[0].display_name(), "Untitled session");
        app.add_restorable_sessions(
            vec![restorable(
                "ses_hidden",
                "raycast clipboard enhancements",
                "/work",
                30,
            )],
            &[],
        );
        assert_eq!(app.hidden_choices().len(), 1);
        let row = app.hidden_choices()[0];
        assert_eq!(row.display_name(), "raycast clipboard enhancements");
        assert_eq!(row.provider, Some(Provider::OpenCode));
        assert_eq!(row.hidden_at_ms, 50);
        assert!(app.is_hidden_choice(id));
        app.hidden_filter = "raycast".into();
        assert_eq!(app.hidden_choices().len(), 1);
        app.hidden_filter = "ses_hidden".into();
        assert_eq!(app.hidden_choices().len(), 1);
    }

    fn app_with_saved_sessions(count: usize) -> App {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let sessions = (0..count)
            .map(|n| {
                restorable(
                    &format!("ses_{n:06}"),
                    &format!("project {} task number {n}", n % 97),
                    &format!("/work/proj{}/sub{}", n % 50, n % 7),
                    n as u64,
                )
            })
            .collect();
        app.add_restorable_sessions(sessions, &[]);
        app
    }

    #[test]
    fn picker_rows_are_ordered_once_per_change_not_once_per_call() {
        let mut app = app_with_saved_sessions(15_000);
        let computed = |app: &App| app.picker_choices_computed();
        let base = computed(&app);
        // A frame asks several times; none of them computes again.
        for _ in 0..10 {
            assert_eq!(app.hidden_choices().len(), 15_000);
            assert_eq!(app.hidden_choice_count(), 15_000);
            assert!(app.hidden_choice_at(0).is_some());
        }
        assert_eq!(computed(&app) - base, 0);
        // Typing a character recomputes once, however many times it is read.
        app.hidden_filter.push_str("pro");
        let started = Instant::now();
        assert_eq!(app.hidden_choices().len(), 15_000);
        let typed = started.elapsed();
        for _ in 0..10 {
            app.hidden_choices();
            app.hidden_choice_count();
        }
        assert_eq!(computed(&app) - base, 1);
        let started = Instant::now();
        for _ in 0..10 {
            app.hidden_choices();
        }
        let repeated = started.elapsed() / 10;
        eprintln!("15k sessions: typed character {typed:?}, repeated call {repeated:?}");
        // Debug builds are an order of magnitude slower than the 5 ms
        // release target; this only catches a recompute on every call.
        assert!(
            repeated < typed / 4 || repeated < Duration::from_millis(3),
            "{repeated:?} vs {typed:?}"
        );
        app.hidden_filter.push('j');
        assert_eq!(app.hidden_choices().len(), 15_000);
        assert_eq!(computed(&app) - base, 2);
        // A needle no label has falls through to the message text of every row.
        app.hidden_filter = "zzqx".into();
        let started = Instant::now();
        assert_eq!(app.hidden_choice_count(), 0);
        eprintln!(
            "15k sessions: needle matching no label {:?}",
            started.elapsed()
        );
        app.hidden_filter = "proj".into();
        assert_eq!(app.hidden_choice_count(), 15_000);
        let recomputes = computed(&app) - base;
        assert_eq!(recomputes, 4);
        // Selecting, paging and re-reading the same filter never recompute.
        app.move_hidden_selection(1);
        app.move_hidden_page(1);
        assert_eq!(computed(&app) - base, 4);
        // New rows or a different scope are picked up.
        app.hidden_filter.clear();
        app.restorable_loading = true;
        app.add_restorable_sessions(
            vec![restorable("ses_extra", "late arrival", "/work", 5)],
            &[],
        );
        assert_eq!(app.hidden_choice_count(), 15_001);
        assert_eq!(computed(&app) - base, 5);
        app.hidden_filter = "late arr".into();
        assert_eq!(app.hidden_choices()[0].id, "opencode:host:ses_extra");
    }

    #[test]
    fn a_repeated_identical_history_index_does_not_rebuild_the_picker_rows() {
        let (_dir, index) = crate::history_index::tests::fixture();
        let mut app = app_with_saved_sessions(2_000);
        app.set_history_index(Some(index.clone()));
        let merges = app.picker_row_merges();
        let computed = app.picker_choices_computed();
        for _ in 0..5 {
            app.set_history_index(Some(index.clone()));
        }
        assert_eq!(
            app.picker_row_merges(),
            merges,
            "no merge of saved sessions"
        );
        assert_eq!(app.history_indices.len(), 1);
        // The rows themselves are unchanged and are not even reordered when
        // the filter is empty and no answer is involved.
        assert_eq!(app.hidden_choice_count(), 2_000);
        assert!(app.picker_choices_computed() - computed <= 1);
    }

    #[test]
    fn initial_batches_preserve_order_metadata_cursor_and_incremental_labels() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(vec![hidden(
            "opencode:host:kept",
            "Old",
            Provider::OpenCode,
            99,
        )]);
        let mut input = vec![restorable("kept", "Renamed", "/work/renamed", 1)];
        input.extend((0..193).map(|n| restorable(&format!("new{n:03}"), "Session", "/work", n)));
        input.push(restorable(
            "new000",
            "Duplicate must not rename",
            "/wrong",
            999,
        ));
        let mut input = input.into_iter();
        app.hidden_filter = "Renamed".into();
        app.with_label_haystacks(|_| ());
        let mut existing_label = None;
        let mut merged = 0;
        while input.len() > 0 {
            let before = input.len();
            let computed = app.picker_choices_computed();
            merged += app.merge_initial_batch(&mut input);
            assert!(before - input.len() <= 64);
            assert_eq!(
                app.picker_choices_computed(),
                computed,
                "merge never ranks all rows"
            );
            assert!(app.restorable_loading);
            assert_eq!(app.overlay, Overlay::HiddenPicker);
            app.settle_hidden_selection();
            assert_eq!(
                app.hidden_choice_at(app.hidden_selection).unwrap().id,
                "opencode:host:kept"
            );
            let cache = app.label_haystacks.borrow();
            let (epoch, labels) = cache.as_ref().unwrap();
            assert_eq!(*epoch, app.candidates_epoch.get());
            assert_eq!(labels.len(), app.picker_candidate_count());
            assert!(labels[0].contains("renamed"));
            if let Some(pointer) = existing_label {
                assert_eq!(
                    labels[0].as_ptr(),
                    pointer,
                    "unchanged labels are not rebuilt per batch"
                );
            }
            existing_label = Some(labels[0].as_ptr());
        }
        assert_eq!(merged, 194);
        assert_eq!(
            app.hidden_candidates[0].hidden_at_ms, 99,
            "hidden registry order survives metadata updates"
        );
        assert_eq!(
            app.picker_cwd("opencode:host:kept"),
            Some(Path::new("/work/renamed"))
        );
        app.finish_restorable_load(&["provider unavailable".into()]);
        assert!(!app.restorable_loading);
        assert_eq!(
            app.notice.as_deref(),
            Some("could not list every saved session: provider unavailable")
        );
        app.hidden_filter.clear();
        let ids: Vec<_> = app.hidden_choices().iter().map(|r| r.id.clone()).collect();
        let mut expected = vec!["opencode:host:kept".to_owned()];
        expected.extend((0..193).map(|n| format!("opencode:host:new{n:03}")));
        assert_eq!(
            ids, expected,
            "original positions then initial input order, first duplicate wins"
        );
        assert_eq!(app.restorable["opencode:host:new000"].name, "Session");
    }

    #[test]
    fn prepared_initial_matches_bounded_merge_labels_order_and_cursor() {
        let listed = session("opencode:host:listed", SessionState::Working);
        let records = vec![hidden(
            "opencode:host:kept",
            "Original",
            Provider::OpenCode,
            999,
        )];
        let mut chunked = app_with(vec![listed.clone()]);
        let mut app = app_with(vec![listed]);
        chunked.open_restore_picker(records.clone());
        app.open_restore_picker(records);
        let mut rows = vec![
            restorable("kept", "Renamed Ünicode", "/work/hidden", 1),
            restorable("listed", "Open renamed", "/work/open", 2),
        ];
        rows.extend((0..193).map(|n| {
            let mut row = restorable(&format!("new{n:03}"), "Unrelated", "/work", n);
            row.transcript = format!("MATCH needle {n}");
            row
        }));
        rows.push(restorable("new000", "Duplicate must lose", "/wrong", 0));
        let mut prepared = app.picker_inventory_seed().prepare(rows.clone());
        let label_pointer = prepared.labels.as_ref().unwrap().1.as_ptr();
        // A query/scope change while preparing does not invalidate inventory.
        app.hidden_filter = "needle".into();
        chunked.hidden_filter = "needle".into();
        app.scope = Scope::Work;
        chunked.scope = Scope::Work;
        assert!(app.adopt_picker_inventory(&mut prepared));
        assert!(app.restorable_loading, "adoption alone is not EOF");
        assert_eq!(
            app.label_haystacks.borrow().as_ref().unwrap().1.as_ptr(),
            label_pointer
        );
        app.finish_restorable_load(&[]);
        chunked.add_restorable_sessions(rows, &[]);
        assert_eq!(app.restorable, chunked.restorable);
        assert_eq!(app.transcripts_lower, chunked.transcripts_lower);
        assert_eq!(app.catalog_positions, chunked.catalog_positions);
        app.with_label_haystacks(|labels| {
            chunked.with_label_haystacks(|expected| assert_eq!(labels, expected))
        });
        assert_eq!(app.hidden_candidates[0].hidden_at_ms, 999);
        for needle in ["", "needle", "renamed", "new000", "/work/open", "Ünicode"] {
            for work_only in [Scope::Work, Scope::All] {
                app.scope = work_only;
                chunked.scope = work_only;
                assert_eq!(
                    app.compute_choice_order(needle),
                    chunked.compute_choice_order(needle)
                );
            }
        }
        app.hidden_filter.clear();
        app.touch_picker();
        app.hidden_selection = 7;
        app.hidden_selection_moved = true;
        let selected = app.hidden_choice_at(7).unwrap().id.clone();
        // Use a new empty seed to exercise preserving the displayed ID.
        app.restorable_loading = true;
        let mut next = app
            .picker_inventory_seed()
            .prepare(vec![restorable("last", "Last", "/", 9999)]);
        assert!(app.adopt_picker_inventory(&mut next));
        app.finish_restorable_load(&[]);
        app.settle_hidden_selection();
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
    }

    #[test]
    fn shared_seed_keeps_payload_pointers_and_builds_exact_positions_on_worker() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(
            (0..256)
                .map(|n| {
                    hidden(
                        &format!("row{n}"),
                        &"Payload ".repeat(256),
                        Provider::OpenCode,
                        n,
                    )
                })
                .collect(),
        );
        let expected = app.catalog_positions.clone();
        let seed = app.picker_inventory_seed();
        assert!(seed.positions_pending);
        assert!(
            seed.positions.is_empty(),
            "no opening-time position-key copies"
        );
        assert!(Arc::ptr_eq(&seed.hidden_ids, &app.hidden_ids));
        assert!(Arc::ptr_eq(&seed.snapshot_cwds, &app.picker_snapshot_cwds));
        for (saved, current) in seed.hidden.iter().zip(&app.hidden_candidates) {
            assert!(Arc::ptr_eq(saved, current));
            assert_eq!(saved.id.as_ptr(), current.id.as_ptr());
            assert_eq!(
                saved.name.as_ref().unwrap().as_ptr(),
                current.name.as_ref().unwrap().as_ptr()
            );
        }
        let mut prepared = std::thread::spawn(move || seed.prepare_final(Vec::new()))
            .join()
            .unwrap();
        assert!(!prepared.seed.positions_pending);
        assert_eq!(prepared.seed.positions, expected);
        assert!(app.adopt_picker_inventory(&mut prepared));
        assert_eq!(app.catalog_positions, expected);
        assert_eq!(app.hidden_candidates.len(), 256);
    }

    #[test]
    fn shared_seed_row_mutations_are_local_even_while_global_worker_is_held() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(vec![
            hidden("opencode:host:kept", "Original", Provider::OpenCode, 10),
            hidden(
                "opencode:host:untouched",
                "Unchanged",
                Provider::OpenCode,
                1,
            ),
        ]);
        let mut seed = app.picker_inventory_seed();
        let untouched = seed.hidden[1].clone();
        app.merge_initial_batch(vec![restorable("kept", "Priority", "/priority", 99)].into_iter());
        assert_eq!(seed.hidden[0].name.as_deref(), Some("Original"));
        assert_eq!(app.hidden_candidates[0].name.as_deref(), Some("Priority"));
        assert!(
            Arc::ptr_eq(&untouched, &app.hidden_candidates[1]),
            "a row rename never clones the whole inventory"
        );
        seed.apply_catalog_updates(vec![restorable("kept", "Worker", "/worker", 100)]);
        assert_eq!(seed.hidden[0].name.as_deref(), Some("Worker"));
        assert_eq!(app.hidden_candidates[0].name.as_deref(), Some("Priority"));
        assert!(Arc::ptr_eq(&untouched, &seed.hidden[1]));
        app.close_hidden_picker();
        app.open_restore_picker(vec![hidden("new", "New opening", Provider::OpenCode, 101)]);
        let mut stale = seed.prepare_final(Vec::new());
        assert!(!app.adopt_picker_inventory(&mut stale));
        assert_eq!(
            app.hidden_candidates[0].name.as_deref(),
            Some("New opening")
        );
    }

    #[test]
    fn shared_seed_snapshot_cwds_keep_semantic_epoch_and_old_view() {
        let mut app = app_with(vec![session("opencode:host:one", SessionState::Working)]);
        app.open_restore_picker(Vec::new());
        let seed = app.picker_inventory_seed();
        let epoch = app.picker_snapshot_epoch;
        let old_cwd = seed.snapshot_cwds["opencode:host:one"].clone();
        let mut status = app.snapshot.clone();
        status.sessions[0].state = SessionState::Completed;
        app.replace_snapshot(status);
        assert_eq!(app.picker_snapshot_epoch, epoch);
        assert!(Arc::ptr_eq(&seed.snapshot_cwds, &app.picker_snapshot_cwds));
        let mut changed = app.snapshot.clone();
        changed.sessions[0].cwd = PathBuf::from("/changed-scope");
        app.replace_snapshot(changed);
        assert_ne!(app.picker_snapshot_epoch, epoch);
        assert!(!Arc::ptr_eq(&seed.snapshot_cwds, &app.picker_snapshot_cwds));
        assert_eq!(seed.snapshot_cwds["opencode:host:one"], old_cwd);
        let mut prepared = seed.prepare_final(Vec::new());
        assert!(!app.adopt_picker_inventory(&mut prepared));
    }

    fn priority_hit_answer(app: &App, count: usize) -> crate::picker_search::Done {
        let metadata: Vec<_> = (0..count)
            .map(|n| RestorableSession {
                id: format!("codex:host:priority{n:03}"),
                provider_session_id: format!("priority{n:03}"),
                provider: Provider::Codex,
                name: format!("Actual indexed title {n}"),
                cwd: "/indexed/work".into(),
                updated_at_ms: n as u64,
                transcript: String::new(),
            })
            .collect();
        let matches = metadata
            .iter()
            .map(|row| {
                (
                    row.id.clone(),
                    crate::history_index::SearchHit {
                        snippet: "needle in the actual history snippet".into(),
                        distance: 0,
                        partial: false,
                        created_ms: row.updated_at_ms as i64,
                        mentions: 1,
                    },
                )
            })
            .collect();
        crate::picker_search::Done {
            metadata,
            generation: app.picker_search.borrow().as_ref().unwrap().generation(),
            needle: "needle".into(),
            matches,
            elapsed: Duration::ZERO,
            complete: false,
            refinement: false,
            error: None,
        }
    }

    #[test]
    fn priority_hit_metadata_renders_before_held_global_prepare_and_final_adopts_without_rebase() {
        let mut app = app_in_a_text_search("needle");
        app.restorable_loading = true;
        let seed = app.picker_inventory_seed();
        let done = priority_hit_answer(&app, 99);
        let mut final_rows = done.metadata.clone();
        for row in &mut final_rows {
            row.name = format!("Authoritative {}", row.provider_session_id);
            row.cwd = "/fresh/work".into();
        }
        final_rows.insert(
            0,
            RestorableSession {
                id: "codex:host:before".into(),
                provider_session_id: "before".into(),
                provider: Provider::Codex,
                name: "New provider ID".into(),
                cwd: "/fresh".into(),
                updated_at_ms: 999,
                transcript: String::new(),
            },
        );
        let (entered, held) = std::sync::mpsc::channel();
        let (release, gate) = std::sync::mpsc::channel();
        let (prepared_tx, prepared_rx) = std::sync::mpsc::channel();
        let global = std::thread::spawn(move || {
            entered.send(()).unwrap();
            gate.recv().unwrap();
            prepared_tx.send(seed.prepare_final(final_rows)).unwrap();
        });
        held.recv().unwrap();
        assert!(!app.apply_picker_answer(done));
        assert!(app.poll_priority_metadata());
        assert!(app.project_pending_picker_answer());
        assert_eq!(
            app.hidden_choice_count(),
            64,
            "one bounded hit-metadata chunk, not a full catalog tick"
        );
        assert!(app.restorable_loading);
        assert!(app.picker_search_pending());
        let row = app.hidden_choice_at(0).unwrap();
        assert!(row
            .name
            .as_ref()
            .unwrap()
            .starts_with("Actual indexed title"));
        assert_eq!(app.picker_cwd(&row.id), Some(Path::new("/indexed/work")));
        assert!(app
            .hidden_snippet_for(&row.id, 120)
            .unwrap()
            .0
            .contains("needle"));
        let selected = row.id.clone();
        app.hidden_selection_moved = true;
        assert!(
            matches!(
                prepared_rx.try_recv(),
                Err(std::sync::mpsc::TryRecvError::Empty)
            ),
            "global prepare remains blocked while current FAST history renders"
        );
        assert!(app.poll_priority_metadata());
        app.settle_hidden_selection();
        assert_eq!(app.hidden_choice_count(), 99);
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
        assert!(
            app.provisional_inventory
                .as_ref()
                .unwrap()
                .mutations
                .is_empty(),
            "priority rows are not genuine Catalog journal entries"
        );
        // A weaker six-row unrelated provisional must not erase the FAST view.
        let mut weaker = app.picker_inventory_seed();
        weaker.candidates_epoch = app
            .provisional_inventory
            .as_ref()
            .unwrap()
            .base_candidates_epoch;
        weaker.restorable.clear();
        weaker
            .hidden
            .retain(|row| !row.id.starts_with("codex:host:priority"));
        weaker
            .positions
            .retain(|id, _| !id.starts_with("codex:host:priority"));
        let mut weaker = weaker.prepare(Vec::new());
        assert!(!app.adopt_provisional_inventory(&mut weaker));
        assert_eq!(app.hidden_choice_count(), 99);
        release.send(()).unwrap();
        let mut full = prepared_rx.recv().unwrap();
        assert!(
            app.adopt_picker_inventory(&mut full),
            "own priority phase allows canonical global O(1) adoption, no full rebase"
        );
        app.finish_restorable_load(&[]);
        app.settle_hidden_selection();
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
        assert_eq!(app.restorable[&selected].cwd, PathBuf::from("/fresh/work"));
        assert!(app.restorable[&selected].name.starts_with("Authoritative"));
        assert!(app.take_inventory_rebase().is_none());
        assert_eq!(
            app.hidden_candidates[40].id, "codex:host:before",
            "canonical final tail order, not priority arrival order"
        );
        assert!(!app.restorable_loading);
        global.join().unwrap();
    }

    #[test]
    fn priority_hit_enter_targets_the_current_actual_metadata_id_before_global_eof() {
        let mut app = app_in_a_text_search("needle");
        app.restorable_loading = true;
        let done = priority_hit_answer(&app, 1);
        assert!(!app.apply_picker_answer(done));
        assert!(app.poll_priority_metadata());
        assert!(app.project_pending_picker_answer());
        assert!(app.restorable_loading);
        match app.confirm_hidden_selection() {
            AppAction::Restore { session, .. } => {
                assert_eq!(session.id, "codex:host:priority000");
                assert_eq!(session.name, "Actual indexed title 0");
                assert_eq!(session.cwd, PathBuf::from("/indexed/work"));
            }
            action => panic!("expected exact current FAST restore, got {action:?}"),
        }
    }

    #[test]
    fn priority_hit_metadata_fences_stale_input_scope_reopen_and_nonmatching_namespaces() {
        for change in 0..3 {
            let mut app = app_in_a_text_search("needle");
            app.restorable_loading = true;
            let done = priority_hit_answer(&app, 99);
            assert!(!app.apply_picker_answer(done));
            match change {
                0 => {
                    app.hidden_filter = "new needle".into();
                }
                1 => {
                    app.scope = Scope::Work;
                }
                _ => {
                    app.close_hidden_picker();
                    app.open_restore_picker(Vec::new());
                }
            }
            assert!(!app.poll_priority_metadata());
            assert!(!app.restorable.contains_key("codex:host:priority000"));
        }
        let mut app = app_in_a_text_search("needle");
        app.restorable_loading = true;
        let mut done = priority_hit_answer(&app, 1);
        done.metadata[0].id = "opencode:host:priority000".into();
        assert!(!app.apply_picker_answer(done));
        assert!(!app.poll_priority_metadata());
        assert!(app.restorable_loading);
        assert!(!app.restorable.contains_key("opencode:host:priority000"));
        let stale = priority_hit_answer(&app, 1);
        app.hidden_filter = "changed before paint".into();
        assert!(!app.apply_picker_answer(stale));
        assert!(!app.poll_priority_metadata());
    }

    #[test]
    fn priority_hit_append_does_not_bless_real_catalog_mutations_before_or_during_priority() {
        for before_priority in [false, true] {
            let mut app = app_in_a_text_search("needle");
            app.restorable_loading = true;
            let seed = app.picker_inventory_seed();
            let done = priority_hit_answer(&app, 99);
            let mut final_inventory = seed.prepare_final(done.metadata.clone());
            let genuine = restorable("genuine", "Genuine latest title", "/genuine", 123);
            if before_priority {
                app.merge_catalog_batch(vec![genuine.clone()].into_iter());
            }
            assert!(!app.apply_picker_answer(done));
            assert!(app.poll_priority_metadata());
            if !before_priority {
                app.merge_catalog_batch(vec![genuine.clone()].into_iter());
            }
            assert!(app.poll_priority_metadata());
            assert!(!app.adopt_picker_inventory(&mut final_inventory));
            let context = app.take_inventory_rebase().unwrap();
            let mut rebased = std::thread::spawn(move || final_inventory.rebase_final(context))
                .join()
                .unwrap();
            assert!(app.adopt_picker_inventory(&mut rebased));
            app.finish_restorable_load(&[]);
            assert_eq!(app.restorable[&genuine.id], genuine);
        }
    }

    #[test]
    fn metadata_first_final_replaces_cached_title_and_keeps_canonical_order_and_cursor() {
        let records = vec![hidden(
            "opencode:host:base",
            "Base",
            Provider::OpenCode,
            999,
        )];
        let mut app = app_with(Vec::new());
        let mut trusted = app_with(Vec::new());
        app.open_restore_picker(records.clone());
        trusted.open_restore_picker(records);
        let seed = app.picker_inventory_seed();
        let cached = vec![
            restorable("c", "Old cached title", "/old", 1),
            restorable("x", "Index only", "/index", 2),
        ];
        let mut provisional = seed.clone().prepare(cached);
        assert!(app.adopt_provisional_inventory(&mut provisional));
        assert!(app.restorable_loading);
        app.hidden_selection = 1;
        app.hidden_selection_moved = true;
        let selected = app.hidden_choice_at(1).unwrap().id.clone();
        let final_rows = vec![
            restorable("a", "New provider ID", "/fresh", 3),
            restorable("c", "Fresh authoritative rename", "/fresh", 4),
            restorable("x", "Index only", "/index", 2),
        ];
        let mut final_inventory = seed.prepare_final(final_rows.clone());
        assert!(
            app.adopt_picker_inventory(&mut final_inventory),
            "own provisional adoption is compatible"
        );
        assert!(app.restorable_loading, "only final EOF finishes loading");
        app.finish_restorable_load(&["provider unavailable".into()]);
        trusted.add_restorable_sessions(final_rows, &["provider unavailable".into()]);
        assert_eq!(app.restorable, trusted.restorable);
        assert_eq!(app.catalog_positions, trusted.catalog_positions);
        app.with_label_haystacks(|actual| {
            trusted.with_label_haystacks(|expected| assert_eq!(actual, expected))
        });
        assert_eq!(app.notice, trusted.notice);
        app.settle_hidden_selection();
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
        assert_eq!(
            app.restorable["opencode:host:c"].name,
            "Fresh authoritative rename"
        );
    }

    #[test]
    fn metadata_first_final_rebase_preserves_live_authority_and_sorted_new_id_union() {
        let records = vec![hidden(
            "opencode:host:keep",
            "Original base",
            Provider::OpenCode,
            99,
        )];
        let mut app = app_with(Vec::new());
        let mut trusted = app_with(Vec::new());
        app.open_restore_picker(records.clone());
        trusted.open_restore_picker(records);
        let seed = app.picker_inventory_seed();
        let cached = vec![
            restorable("c", "Cached stale", "/cached", 1),
            restorable("x", "Index only", "/index", 2),
        ];
        let mut provisional = seed.clone().prepare(cached);
        assert!(app.adopt_provisional_inventory(&mut provisional));
        let final_rows = vec![
            restorable("a", "Fresh a", "/fresh", 3),
            restorable("c", "Fresh c", "/fresh", 4),
            restorable("x", "Index only", "/index", 2),
            restorable("y", "Fresh y", "/fresh", 5),
        ];
        let final_inventory = seed.prepare_final(final_rows.clone());
        let updates = vec![
            restorable("0", "Before", "/live", 8),
            restorable("b", "Between", "/live", 8),
            restorable("z", "After", "/live", 8),
            restorable("c", "Live newer c", "/live", 8),
            restorable("keep", "Live renamed base", "/live", 8),
        ];
        app.merge_catalog_batch(updates.clone().into_iter());
        app.merge_catalog_batch(vec![restorable("c", "Live newest c", "/newest", 9)].into_iter());
        assert_eq!(
            app.provisional_inventory.as_ref().unwrap().mutations.len(),
            5,
            "coalesced by ID, no dropped changes"
        );
        app.replace_snapshot(SessionSnapshot {
            sessions: vec![session("snapshot-member", SessionState::Working)],
            warnings: Vec::new(),
        });
        let mut final_inventory = final_inventory;
        assert!(!app.adopt_picker_inventory(&mut final_inventory));
        let context = app.take_inventory_rebase().unwrap();
        let mut rebased = std::thread::spawn(move || final_inventory.rebase_final(context))
            .join()
            .unwrap();
        // Another live mutation while the worker rebases must be journaled
        // for a second retry, not lost or rolled back by the first result.
        let newest_base = restorable("keep", "Base newest", "/newest", 10);
        let late_new = restorable("d", "Late new ID", "/newest", 10);
        app.merge_catalog_batch(vec![newest_base.clone(), late_new.clone()].into_iter());
        assert!(!app.adopt_picker_inventory(&mut rebased));
        let context = app.take_inventory_rebase().unwrap();
        let mut rebased = std::thread::spawn(move || rebased.rebase_final(context))
            .join()
            .unwrap();
        assert!(app.adopt_picker_inventory(&mut rebased));
        app.finish_restorable_load(&[]);
        // The trusted final starts with original base records, then one
        // canonical ID union. New journal IDs do not form a separate prefix.
        trusted.merge_catalog_batch(vec![newest_base].into_iter());
        let mut union: BTreeMap<_, _> = final_rows
            .into_iter()
            .map(|row| (row.id.clone(), row))
            .collect();
        for row in updates.into_iter().take(4) {
            union.insert(row.id.clone(), row);
        }
        union.insert(
            "opencode:host:c".into(),
            restorable("c", "Live newest c", "/newest", 9),
        );
        union.insert(late_new.id.clone(), late_new);
        trusted.add_restorable_sessions(union.into_values().collect(), &[]);
        assert_eq!(app.restorable, trusted.restorable);
        assert_eq!(app.catalog_positions, trusted.catalog_positions);
        app.with_label_haystacks(|actual| {
            trusted.with_label_haystacks(|expected| assert_eq!(actual, expected))
        });
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>(),
            trusted
                .hidden_choices()
                .iter()
                .map(|row| row.id.as_str())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn metadata_first_final_from_old_opening_cannot_replace_a_reopened_picker() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let seed = app.picker_inventory_seed();
        let mut provisional = seed
            .clone()
            .prepare(vec![restorable("cached", "Cached", "/", 1)]);
        assert!(app.adopt_provisional_inventory(&mut provisional));
        let mut final_inventory = seed.prepare_final(vec![restorable("fresh", "Fresh", "/", 2)]);
        app.close_hidden_picker();
        app.open_restore_picker(Vec::new());
        assert!(!app.adopt_picker_inventory(&mut final_inventory));
        assert!(app.take_inventory_rebase().is_none());
        assert!(app.restorable.is_empty());
        assert!(app.restorable_loading);
    }

    #[test]
    fn prepared_fallback_roundtrips_owned_duplicate_and_skipped_rows_without_transcript_clone() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let mut seed = app.picker_inventory_seed();
        let mut accepted = restorable("accepted", "First", "/first", 1);
        accepted.transcript = "Exact transcript payload ".repeat(1024);
        let original_pointer = accepted.transcript.as_ptr();
        let duplicate = restorable("accepted", "Duplicate must lose", "/duplicate", 99);
        let skipped = restorable("skipped", "Listed elsewhere", "/skipped", 2);
        // A snapshot member without a candidate is excluded during Initial
        // preparation, but must remain available if a later snapshot changes.
        Arc::make_mut(&mut seed.snapshot_cwds).insert(skipped.id.clone(), skipped.cwd.clone());
        let rows = vec![accepted, duplicate, skipped];
        let expected = rows.clone();
        let prepared = seed.prepare(rows);
        assert_eq!(prepared.seed.restorable.len(), 1);
        assert_eq!(
            prepared.seed.restorable["opencode:host:accepted"].name,
            "First"
        );
        assert_eq!(
            prepared.seed.restorable["opencode:host:accepted"]
                .transcript
                .as_ptr(),
            original_pointer
        );
        let recovered = std::thread::spawn(move || prepared.into_fallback())
            .join()
            .unwrap();
        assert_eq!(
            recovered, expected,
            "every raw row, payload and input position survives fallback"
        );
        assert_eq!(recovered[0].transcript.as_ptr(), original_pointer);
    }

    #[test]
    fn prepared_initial_accepts_equivalent_empty_and_status_only_refreshes() {
        let mut empty = app_with(Vec::new());
        empty.open_restore_picker(Vec::new());
        let mut prepared = empty
            .picker_inventory_seed()
            .prepare(vec![restorable("saved", "Saved", "/work", 1)]);
        for _ in 0..6 {
            empty.replace_snapshot(SessionSnapshot::default());
        }
        assert!(empty.adopt_picker_inventory(&mut prepared));

        let first = session("opencode:host:one", SessionState::Working);
        let second = session("opencode:host:two", SessionState::Working);
        let mut app = app_with(vec![first, second]);
        app.open_restore_picker(Vec::new());
        let mut prepared = app
            .picker_inventory_seed()
            .prepare(vec![restorable("saved", "Saved", "/work", 1)]);
        let epoch = app.picker_snapshot_epoch;
        let mut refresh = app.snapshot.clone();
        refresh.sessions.reverse();
        for row in &mut refresh.sessions {
            row.state = SessionState::Completed;
            row.name = "New live name, not a picker registry rename".into();
            row.updated_at = Some(SystemTime::now());
        }
        app.replace_snapshot(refresh);
        app.update_snapshot(|snapshot| {
            snapshot.sessions[0].state = SessionState::Working;
            true
        });
        assert_eq!(app.picker_snapshot_epoch, epoch);
        assert!(app.adopt_picker_inventory(&mut prepared));
        assert_eq!(
            app.open_candidates[0].name.as_deref(),
            Some("opencode:host:one")
        );
    }

    #[test]
    fn prepared_initial_rejects_changed_cwd_and_membership_but_not_state() {
        for change_cwd in [false, true] {
            let mut app = app_with(vec![session("opencode:host:listed", SessionState::Working)]);
            app.open_restore_picker(Vec::new());
            let mut prepared = app
                .picker_inventory_seed()
                .prepare(vec![restorable("saved", "Saved", "/work", 1)]);
            let epoch = app.picker_snapshot_epoch;
            app.update_snapshot(|snapshot| {
                if change_cwd {
                    snapshot.sessions[0].cwd = "/changed".into();
                } else {
                    snapshot.sessions.clear();
                }
                true
            });
            assert_ne!(app.picker_snapshot_epoch, epoch);
            assert!(!app.adopt_picker_inventory(&mut prepared));
            assert!(app.restorable.is_empty());
        }
    }

    #[test]
    fn prepared_initial_rejects_reopen_catalog_change_snapshot_change_and_closed_picker() {
        for change in 0..4 {
            let mut app = app_with(Vec::new());
            app.open_restore_picker(Vec::new());
            let mut prepared = app
                .picker_inventory_seed()
                .prepare(vec![restorable("old", "Old", "/old", 1)]);
            match change {
                0 => app.open_restore_picker(Vec::new()),
                1 => {
                    app.merge_catalog_batch(vec![restorable("new", "New", "/new", 2)].into_iter());
                }
                2 => {
                    app.replace_snapshot(SessionSnapshot {
                        sessions: vec![session("new-snapshot-member", SessionState::Working)],
                        warnings: Vec::new(),
                    });
                }
                _ => {
                    app.overlay = Overlay::None;
                }
            }
            let before = app.restorable.clone();
            assert!(!app.adopt_picker_inventory(&mut prepared));
            assert_eq!(app.restorable, before);
            assert_eq!(prepared.fallback.len(), 1);
        }
    }

    #[test]
    fn picker_cwd_uses_positions_but_keeps_unregistered_fixture_fallback() {
        let mut listed = session("opencode:host:listed", SessionState::Working);
        listed.cwd = "/listed".into();
        let mut app = app_with(vec![listed]);
        app.open_restore_picker(vec![hidden(
            "opencode:host:hidden",
            "Hidden",
            Provider::OpenCode,
            1,
        )]);
        assert!(app.is_open_choice("opencode:host:listed"));
        assert!(!app.is_open_choice("opencode:host:hidden"));
        assert_eq!(
            app.picker_cwd("opencode:host:listed"),
            Some(Path::new("/listed"))
        );
        assert_eq!(app.picker_cwd("opencode:host:hidden"), None);
        assert_eq!(app.picker_cwd("missing"), None);
        app.catalog_positions.clear(); // direct fixture, no authoritative position map
        assert!(app.is_open_choice("opencode:host:listed"));
        assert_eq!(
            app.picker_cwd("opencode:host:listed"),
            Some(Path::new("/listed"))
        );
    }

    #[test]
    fn worker_history_update_uses_supplied_state_and_fences_the_previous_generation() {
        use crate::history_index::{HistoryIndex, HistoryIndexState, HistoryIndexUpdate};

        let dir = tempfile::tempdir().unwrap();
        let first = dir.path().join("never-created.db");
        let second = dir.path().join("also-missing.db");
        let update = |path: &Path, ready, v2| HistoryIndexUpdate {
            index: HistoryIndex::for_test_file(path.to_path_buf()),
            state: HistoryIndexState {
                path: path.to_path_buf(),
                ready,
                v2,
            },
        };
        let mut app = app_with_saved_sessions(40);
        app.enable_async_picker_search();
        app.apply_history_index_update(Some(update(&first, true, false)));
        app.apply_history_index_update(Some(update(&second, true, true)));
        assert!(
            app.history_index_ready,
            "adding a provider never re-probes earlier readiness"
        );
        assert!(!app.restorable_text_loading);

        app.hidden_filter = "zzqx".into();
        let _ = app.picker_needle();
        let first_answer = picker_done(&app, "zzqx", &[("ses_000001", 0)], false);
        let stale = picker_done(&app, "zzqx", &[("ses_000002", 0)], false);
        assert!(app.apply_picker_answer(first_answer));
        let epoch = app.candidates_epoch.get();
        let mut replacement = update(&first, false, true);
        replacement.state.path = dir.path().join("new-observed-path.db");
        app.apply_history_index_update(Some(replacement));
        assert!(!app.history_index_ready);
        assert!(app.restorable_text_loading);
        assert!(app.history_states[0].v2);
        assert_eq!(
            app.history_states[0].path,
            dir.path().join("new-observed-path.db")
        );
        assert_eq!(app.candidates_epoch.get(), epoch);
        assert!(!app.apply_picker_answer(stale));
        assert_eq!(top_ids(&app, 1), ["ses_000001"]);
        assert!(!first.exists() && !second.exists());
    }

    #[test]
    fn known_index_readiness_swap_preserves_inventory_and_selected_id() {
        let (_dir, index) = crate::history_index::tests::fixture();
        let mut app = app_with_saved_sessions(2000);
        app.set_history_index(Some(index.clone()));
        app.hidden_selection = 17;
        app.hidden_selection_moved = true;
        let selected = app.hidden_choice_at(17).unwrap().id.clone();
        let merges = app.picker_row_merges();
        let epoch = app.candidates_epoch.get();
        let _ = app.with_label_haystacks(|hay| hay.len());
        index
            .refresh(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                false,
            )))
            .unwrap();
        app.set_history_index(Some(index));
        assert_eq!(app.picker_row_merges(), merges);
        assert_eq!(app.candidates_epoch.get(), epoch);
        assert_eq!(app.label_haystacks.borrow().as_ref().unwrap().0, epoch);
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
        assert!(app.history_index_ready);
    }

    #[test]
    fn unprojectable_answers_survive_until_late_inventory_without_query_restart() {
        for (complete, route) in [
            (false, 0),
            (true, 0),
            (false, 1),
            (true, 1),
            (false, 2),
            (true, 2),
        ] {
            let mut app = app_in_a_text_search("oldneedle");
            answer_with(&mut app, "oldneedle", &[("ses_000001", 0)], false);
            app.restorable_loading = true;
            app.hidden_filter = "newneedle".into();
            let _ = app.picker_needle();
            let generation = app.picker_search.borrow().as_ref().unwrap().generation();
            let done = crate::picker_search::Done {
                metadata: Vec::new(),
                generation,
                needle: "newneedle".into(),
                matches: BTreeMap::from([(
                    "opencode:host:late".into(),
                    crate::history_index::SearchHit {
                        snippet: "newneedle in history, not the label".into(),
                        distance: 0,
                        partial: false,
                        created_ms: 1,
                        mentions: 1,
                    },
                )]),
                elapsed: Duration::ZERO,
                complete,
                refinement: false,
                error: None,
            };
            assert!(!app.apply_picker_answer(done));
            assert!(app.unprojected_answer.is_some());
            assert_eq!(
                app.indexed_matches.borrow().as_ref().unwrap().0,
                "oldneedle"
            );
            assert_eq!(app.hidden_choice_count(), 1, "no transient empty flash");
            assert!(
                matches!(app.confirm_hidden_selection(), AppAction::None),
                "old answer cannot be opened for a new query"
            );
            let computed = app.picker_choices_computed();
            assert!(
                !app.project_pending_picker_answer(),
                "unchanged inventory is not rescanned"
            );
            assert_eq!(app.picker_choices_computed(), computed);
            let rows = vec![restorable("late", "Unrelated label", "/work", 9)];
            if route > 0 {
                let mut inventory = app.picker_inventory_seed().prepare(rows);
                if route == 2 {
                    assert!(app.adopt_provisional_inventory(&mut inventory));
                    assert!(app.restorable_loading);
                } else {
                    assert!(app.adopt_picker_inventory(&mut inventory));
                    app.finish_restorable_load(&[]);
                }
            } else {
                app.merge_initial_batch(rows.into_iter());
            }
            assert!(app.project_pending_picker_answer());
            assert!(app.unprojected_answer.is_none());
            assert_eq!(
                app.indexed_matches.borrow().as_ref().unwrap().0,
                "newneedle"
            );
            assert_eq!(app.hidden_choice_at(0).unwrap().id, "opencode:host:late");
            assert_eq!(
                app.picker_search.borrow().as_ref().unwrap().generation(),
                generation,
                "append-only inventory growth must reproject the same complete/partial answer"
            );
        }
    }

    #[test]
    fn pending_complete_empty_is_applied_only_at_inventory_eof_and_stale_maps_are_dropped() {
        let mut app = app_in_a_text_search("oldneedle");
        answer_with(&mut app, "oldneedle", &[("ses_000001", 0)], false);
        app.restorable_loading = true;
        app.hidden_filter = "newneedle".into();
        let _ = app.picker_needle();
        let done = crate::picker_search::Done {
            metadata: Vec::new(),
            generation: app.picker_search.borrow().as_ref().unwrap().generation(),
            needle: "newneedle".into(),
            matches: BTreeMap::new(),
            elapsed: Duration::ZERO,
            complete: true,
            refinement: false,
            error: None,
        };
        assert!(!app.apply_picker_answer(done));
        assert_eq!(app.hidden_choice_count(), 1);
        app.finish_restorable_load(&[]);
        assert!(app.project_pending_picker_answer());
        assert_eq!(app.hidden_choice_count(), 0);
        assert!(app.unprojected_answer.is_none());

        app.restorable_loading = true;
        answer_with(&mut app, "newneedle", &[("not-yet-loaded", 0)], false);
        assert!(app.unprojected_answer.is_some());
        // A scope change removes eligible IDs and must supersede the held map.
        let old = app.picker_search.borrow().as_ref().unwrap().generation();
        app.scope = Scope::Work;
        let _ = app.picker_needle();
        assert_ne!(
            app.picker_search.borrow().as_ref().unwrap().generation(),
            old
        );
        assert!(!app.project_pending_picker_answer());
        assert!(app.unprojected_answer.is_none());
        assert_eq!(app.hidden_choice_count(), 0);
    }

    #[test]
    fn full_map_reprojects_future_rows_without_moving_the_selected_id() {
        let mut app = app_in_a_text_search("needle");
        answer_with(
            &mut app,
            "needle",
            &[("ses_000001", 5), ("future", 0)],
            false,
        );
        let generation = app.picker_search.borrow().as_ref().unwrap().generation();
        assert_eq!(
            app.hidden_choice_at(0).unwrap().id,
            "opencode:host:ses_000001"
        );
        app.restorable_loading = true;
        app.hidden_selection_moved = true;
        app.merge_initial_batch(vec![restorable("future", "Unrelated", "/work", 9)].into_iter());
        app.settle_hidden_selection();
        assert_eq!(app.hidden_choice_at(0).unwrap().id, "opencode:host:future");
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            "opencode:host:ses_000001"
        );
        assert_eq!(
            app.picker_search.borrow().as_ref().unwrap().generation(),
            generation
        );
    }

    #[test]
    fn provider_failure_keeps_previous_rows_and_displays_the_error() {
        let mut app = app_in_a_text_search("zzqx");
        answer_with(&mut app, "zzqx", &[("ses_000001", 0)], false);
        let before = app.indexed_matches.borrow().as_ref().unwrap().0.clone();
        let generation = app.picker_search.borrow().as_ref().unwrap().generation();
        app.apply_picker_answer(crate::picker_search::Done {
            metadata: Vec::new(),
            generation,
            needle: "zzqx".into(),
            matches: Default::default(),
            elapsed: Duration::ZERO,
            complete: false,
            refinement: false,
            error: Some("History search failed: interrupted provider".into()),
        });
        assert_eq!(app.indexed_matches.borrow().as_ref().unwrap().0, before);
        assert_eq!(app.hidden_choice_count(), 1);
        assert_eq!(
            app.notice.as_deref(),
            Some("History search failed: interrupted provider")
        );
    }

    #[test]
    fn nonempty_unprojectable_partial_keeps_the_previous_visible_answer() {
        let mut app = app_in_a_text_search("zzqx");
        answer_with(&mut app, "zzqx", &[("ses_000001", 0)], false);
        let previous = app.indexed_matches.borrow().as_ref().unwrap().0.clone();
        app.hidden_filter = "zzqxy".into();
        let _ = app.picker_needle();
        answer_with(&mut app, "zzqxy", &[("not-in-inventory", 0)], false);
        assert_eq!(app.indexed_matches.borrow().as_ref().unwrap().0, previous);
        assert_eq!(app.hidden_choice_count(), 1);
        // Scope filtering matters too, even if an answer ID is a candidate.
        app.scope = Scope::Work;
        let _ = app.picker_needle();
        answer_with(&mut app, "zzqxy", &[("ses_000001", 0)], false);
        assert_eq!(app.indexed_matches.borrow().as_ref().unwrap().0, previous);
    }

    #[test]
    fn new_text_in_a_known_index_asks_the_search_again_but_keeps_the_answer_on_screen() {
        let (_dir, index) = crate::history_index::tests::fixture();
        index
            .refresh(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                false,
            )))
            .unwrap();
        let mut app = app_with(Vec::new());
        app.enable_async_picker_search();
        app.open_restore_picker(vec![hidden("h", "unrelated", Provider::Claude, 1)]);
        app.add_restorable_sessions(
            vec![restorable("ses_chat", "Picker polish", "/work/a", 90)],
            &[],
        );
        app.set_history_index(Some(index.clone()));
        let merges = app.picker_row_merges();
        app.hidden_filter = "flaky Upload".into();
        let _ = app.hidden_choices();
        let deadline = Instant::now() + Duration::from_secs(30);
        while !app.poll_picker_search() || app.picker_search_pending() {
            assert!(
                Instant::now() < deadline,
                "no explicit answer for available index"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(app.indexed_matches.borrow().is_some());
        app.set_history_index(Some(index));
        assert_eq!(app.picker_row_merges(), merges);
        assert!(
            app.indexed_matches.borrow().is_some(),
            "the previous answer stays until the new one arrives"
        );
        let _ = app.hidden_choices();
        let deadline = Instant::now() + Duration::from_secs(30);
        while !app.poll_picker_search() || app.picker_search_pending() {
            assert!(
                Instant::now() < deadline,
                "no explicit answer for available index"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// An index announcement forgets the search; the next draw asks again.
    /// Whenever it lands between the exact answer and the typo answer, the
    /// picker still ends with the typo session, none of the answers lost.
    #[test]
    fn an_index_announcement_at_any_moment_still_ends_with_the_typo_answer() {
        let (_dir, index) = crate::history_index::tests::fixture();
        index
            .refresh(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                false,
            )))
            .unwrap();
        {
            let db = rusqlite::Connection::open(index.path()).unwrap();
            for (root, text, created) in [
                ("ses_literal", "Type arche can now work to try it", 9),
                (
                    "ses_archie",
                    "Archie can now work on both repos in one thread",
                    1,
                ),
            ] {
                db.execute(
                    "INSERT INTO documents(source,root,text,message_id,created_ms,role) VALUES (?1,?1,?2,'m',?3,'user')",
                    rusqlite::params![root, text, created],
                )
                .unwrap();
            }
        }
        let ids = |app: &App| {
            app.hidden_choices()
                .iter()
                .map(|record| record.id.clone())
                .collect::<Vec<_>>()
        };
        // Every millisecond of the window from the exact answer to the typo
        // answer and a little beyond, in steps that cover each stage.
        for delay in [0u64, 1, 5, 20, 60, 120, 149, 151, 160, 200, 260, 300, 400] {
            let mut app = app_with(Vec::new());
            app.enable_async_picker_search();
            app.open_restore_picker(Vec::new());
            app.add_restorable_sessions(
                vec![
                    restorable("ses_literal", "literal", "/work/a", 90),
                    restorable("ses_archie", "archie thread", "/work/b", 80),
                ],
                &[],
            );
            app.set_history_index(Some(index.clone()));
            app.hidden_filter = "arche can now work".into();
            let _ = app.hidden_choices();
            let deadline = Instant::now() + Duration::from_secs(30);
            // The exact answer: the literal session only.
            while !ids(&app).contains(&"opencode:host:ses_literal".to_string()) {
                app.poll_picker_search();
                assert!(Instant::now() < deadline, "no exact answer ({delay} ms)");
                std::thread::sleep(Duration::from_millis(1));
            }
            let answered = Instant::now();
            // Poll while the window passes, then the index announces a change.
            while answered.elapsed() < Duration::from_millis(delay) {
                app.poll_picker_search();
                let _ = ids(&app);
                std::thread::sleep(Duration::from_millis(1));
            }
            app.set_history_index(Some(index.clone()));
            // The loop of the dashboard draws after an announcement, then polls.
            while !ids(&app).contains(&"opencode:host:ses_archie".to_string()) {
                app.poll_picker_search();
                assert!(
                    Instant::now() < deadline,
                    "the typo answer was lost after an announcement {delay} ms after the exact answer: {:?}",
                    ids(&app)
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(
                ids(&app)[0],
                "opencode:host:ses_literal",
                "the literal stays first ({delay} ms)"
            );
        }
    }

    #[test]
    fn typing_a_burst_of_keys_orders_the_rows_at_most_once() {
        let mut app = app_with_saved_sessions(5_000);
        app.enable_async_picker_search();
        let before = app.picker_choices_computed();
        for key in "archivlicht kepler".chars() {
            app.hidden_filter.push(key);
            app.reconcile_picker_selection();
        }
        assert_eq!(
            app.picker_choices_computed(),
            before,
            "keys only edit the text"
        );
        app.settle_hidden_selection();
        let _ = app.hidden_choice_count();
        let _ = app.hidden_choices_window(0, 20);
        assert!(app.picker_choices_computed() - before <= 1);
    }

    fn app_with_15k_text_answers() -> App {
        let mut app = app_with_saved_sessions(15_000);
        let hit = |n: usize| {
            (
                format!("opencode:host:ses_{n:06}"),
                crate::history_index::SearchHit {
                    snippet: "text".into(),
                    distance: 0,
                    partial: false,
                    created_ms: n as i64,
                    mentions: 1,
                },
            )
        };
        let answers: BTreeMap<String, crate::history_index::SearchHit> =
            (0..300).map(|n| hit(n * 49)).collect();
        app.history_indices = vec![crate::history_index::tests::fixture().1];
        app.hidden_filter = "zzqx".into();
        *app.indexed_matches.borrow_mut() = Some(("zzqx".into(), answers));
        app
    }

    #[test]
    fn ordering_15k_text_answers_preserves_exact_order_and_memoization() {
        let app = app_with_15k_text_answers();
        let expected: Vec<_> = (0..300)
            .rev()
            .map(|n| format!("opencode:host:ses_{:06}", n * 49))
            .collect();
        assert_eq!(app.hidden_choice_count(), 300);
        let actual: Vec<_> = app
            .hidden_choices()
            .iter()
            .map(|row| row.id.clone())
            .collect();
        assert_eq!(actual, expected);
        let computed = app.picker_choices_computed();
        for _ in 0..8 {
            assert_eq!(app.hidden_choice_count(), 300);
            assert_eq!(
                app.hidden_choices_window(0, 5)
                    .iter()
                    .map(|row| row.id.clone())
                    .collect::<Vec<_>>(),
                expected[..5]
            );
        }
        assert_eq!(app.picker_choices_computed(), computed);
        app.touch_candidates();
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|row| row.id.clone())
                .collect::<Vec<_>>(),
            expected
        );
        assert_eq!(app.picker_choices_computed(), computed + 1);
    }

    #[test]
    #[ignore = "explicit 15k-row timing benchmark; run alone in controlled performance job"]
    fn ordering_15k_rows_for_a_text_answer_stays_cheap() {
        let app = app_with_15k_text_answers();
        let mut best = Duration::MAX;
        for _ in 0..8 {
            app.touch_picker();
            let started = Instant::now();
            assert_eq!(app.hidden_choice_count(), 300);
            best = best.min(started.elapsed());
        }
        // The same filter after more candidate changes pays for the labels once.
        app.touch_candidates();
        let started = Instant::now();
        assert_eq!(app.hidden_choice_count(), 300);
        let rebuilt = started.elapsed();
        eprintln!("15k rows, 300 answers: order {best:?}, with label rebuild {rebuilt:?}");
        let limit = if cfg!(debug_assertions) {
            Duration::from_millis(25)
        } else {
            Duration::from_millis(3)
        };
        assert!(best < limit, "{best:?} >= {limit:?}");
        // A window of rows does not copy the whole order.
        assert_eq!(app.hidden_choices_window(0, 5).len(), 5);
    }

    fn picker_done(
        app: &App,
        needle: &str,
        sessions: &[(&str, u32)],
        refinement: bool,
    ) -> crate::picker_search::Done {
        let matches = sessions
            .iter()
            .map(|(id, distance)| {
                (
                    format!("opencode:host:{id}"),
                    crate::history_index::SearchHit {
                        snippet: "text".into(),
                        distance: *distance,
                        partial: false,
                        created_ms: 1,
                        mentions: 1,
                    },
                )
            })
            .collect();
        crate::picker_search::Done {
            metadata: Vec::new(),
            generation: app
                .picker_search
                .borrow()
                .as_ref()
                .map_or(0, |s| s.generation()),
            needle: needle.into(),
            matches,
            elapsed: Duration::ZERO,
            complete: refinement,
            refinement,
            error: None,
        }
    }

    fn answer_with(app: &mut App, needle: &str, sessions: &[(&str, u32)], refinement: bool) {
        let done = picker_done(app, needle, sessions, refinement);
        if refinement {
            app.deferred_refinement = Some(done);
        } else {
            app.apply_picker_answer(done);
        }
    }

    fn app_in_a_text_search(needle: &str) -> App {
        let mut app = app_with_saved_sessions(40);
        app.enable_async_picker_search();
        app.history_indices = vec![crate::history_index::tests::fixture().1];
        app.hidden_filter = needle.into();
        app.picker_search
            .borrow_mut()
            .as_mut()
            .unwrap()
            .pretend_requested(needle);
        let _ = app.picker_needle();
        app
    }

    fn top_ids(app: &App, count: usize) -> Vec<String> {
        app.hidden_choices_window(0, count)
            .iter()
            .map(|record| record.id.trim_start_matches("opencode:host:").to_owned())
            .collect()
    }

    #[test]
    fn picker_poll_batches_cumulative_packets_and_hydration_into_one_order() {
        let mut app = app_in_a_text_search("zzqx");
        app.restorable_loading = true;
        answer_with(
            &mut app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 10)],
            false,
        );
        app.move_hidden_selection(1);
        let selected = app
            .hidden_choice_at(app.hidden_selection)
            .unwrap()
            .id
            .clone();

        let mut first = picker_done(
            &app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 10), ("new", 20)],
            false,
        );
        first.metadata = vec![
            restorable("new", "First title", "/first", 200),
            restorable("other", "Not in this packet", "/invalid", 300),
        ];
        let mut latest = picker_done(
            &app,
            "zzqx",
            &[
                ("ses_000001", 60),
                ("ses_000002", 90),
                ("new", 30),
                ("other", 0),
            ],
            false,
        );
        latest.metadata = vec![
            restorable("new", "Duplicate title", "/duplicate", 201),
            restorable("other", "Valid later title", "/valid", 301),
        ];
        latest.matches.get_mut("opencode:host:new").unwrap().snippet = "latest zzqx snippet".into();
        let mut stale = picker_done(&app, "zzqx", &[], false);
        stale.generation = stale.generation.wrapping_sub(1);
        stale.error = Some("stale error".into());
        let before = app.picker_choices_computed();
        assert!(app.apply_picker_poll(vec![first, stale, latest]));
        assert_eq!(
            top_ids(&app, 4),
            ["other", "new", "ses_000001", "ses_000002"]
        );
        assert_eq!(app.picker_choices_computed() - before, 1);
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
        assert_eq!(
            app.indexed_snippet("opencode:host:new", "zzqx").as_deref(),
            Some("latest zzqx snippet")
        );
        assert_eq!(
            app.restorable["opencode:host:new"].cwd,
            PathBuf::from("/first")
        );
        assert_eq!(
            app.restorable["opencode:host:other"].name,
            "Valid later title"
        );
        assert!(app.notice.is_none());
        assert!(app.restorable_loading && app.picker_search_pending());
    }

    #[test]
    fn picker_poll_keeps_early_rows_when_a_replacement_cannot_project() {
        let mut app = app_in_a_text_search("zzqx");
        app.restorable_loading = true;
        let first = picker_done(&app, "zzqx", &[("ses_000001", 0)], false);
        let later = picker_done(&app, "zzqx", &[("not_yet_available", 0)], false);
        assert!(app.apply_picker_poll(vec![first, later]));
        assert_eq!(top_ids(&app, 1), ["ses_000001"]);
        assert!(app.unprojected_answer.is_some());
        assert!(app.picker_search_pending());
    }

    #[test]
    fn picker_poll_projects_a_lone_metadata_preview_without_waiting_for_more_packets() {
        let mut app = app_in_a_text_search("zzqx");
        app.restorable_loading = true;
        let mut preview = picker_done(&app, "zzqx", &[("early", 0)], false);
        preview
            .metadata
            .push(restorable("early", "Early history title", "/early", 100));
        assert!(app.apply_picker_poll(vec![preview]));
        assert_eq!(top_ids(&app, 1), ["early"]);
        assert!(app.restorable_loading && app.picker_search_pending());
        match app.confirm_hidden_selection() {
            AppAction::Restore { session, .. } => assert_eq!(session.id, "opencode:host:early"),
            action => panic!("expected the current preview ID, got {action:?}"),
        }
    }

    #[test]
    fn picker_poll_preserves_error_and_refinement_boundaries() {
        let mut app = app_in_a_text_search("zzqx");
        let first = picker_done(&app, "zzqx", &[("ses_000001", 0)], false);
        let latest = picker_done(&app, "zzqx", &[("ses_000001", 0), ("ses_000002", 1)], false);
        let deep = picker_done(&app, "zzqx", &[("ses_000003", 0)], true);
        app.picker_last_input
            .set(Instant::now() + Duration::from_secs(60));
        assert!(app.apply_picker_poll(vec![first, latest, deep]));
        assert_eq!(top_ids(&app, 2), ["ses_000001", "ses_000002"]);
        assert!(app.deferred_refinement.is_some());
        app.picker_last_input.set(Instant::now() - REFINEMENT_IDLE);
        assert!(app.apply_picker_poll(Vec::new()));
        assert_eq!(top_ids(&app, 1), ["ses_000003"]);

        let first = picker_done(&app, "zzqx", &[("ses_000003", 0)], false);
        let mut error = picker_done(&app, "zzqx", &[], false);
        error.error = Some("History search failed: fixture".into());
        assert!(app.apply_picker_poll(vec![first, error]));
        assert_eq!(top_ids(&app, 1), ["ses_000003"]);
        assert_eq!(
            app.notice.as_deref(),
            Some("History search failed: fixture")
        );
        assert!(app.unprojected_answer.is_none());
    }

    #[test]
    fn a_full_depth_answer_that_would_reorder_visible_rows_waits_for_the_user_to_pause() {
        let mut app = app_in_a_text_search("zzqx");
        let visible = app.hidden_rows_per_page(app.hidden_picker_rows);
        answer_with(
            &mut app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 0), ("ses_000003", 0)],
            false,
        );
        let shown = top_ids(&app, visible);
        // The deeper search found an older, tighter match: it would go first.
        answer_with(
            &mut app,
            "zzqx",
            &[
                ("ses_000001", 0),
                ("ses_000002", 0),
                ("ses_000003", 0),
                ("ses_000009", 0),
            ],
            true,
        );
        app.note_picker_input();
        assert!(!app.apply_ready_refinement(), "typing: held back");
        assert_eq!(top_ids(&app, visible), shown, "rows did not move");
        assert!(
            app.picker_search_pending(),
            "the dashboard keeps polling for it"
        );
        std::thread::sleep(REFINEMENT_IDLE + Duration::from_millis(30));
        assert!(app.apply_ready_refinement(), "paused: applied");
        assert!(top_ids(&app, 8).contains(&"ses_000009".to_owned()));
        assert!(!app.picker_search_pending() || app.deferred_refinement.is_none());
    }

    #[test]
    fn a_full_depth_answer_that_leaves_visible_rows_alone_is_applied_at_once() {
        let mut app = app_in_a_text_search("zzqx");
        let visible = app.hidden_rows_per_page(app.hidden_picker_rows);
        let first: Vec<(String, u32)> = (1..=visible + 3)
            .map(|n| (format!("ses_{n:06}"), 0))
            .collect();
        let borrowed: Vec<(&str, u32)> = first.iter().map(|(id, d)| (id.as_str(), *d)).collect();
        answer_with(&mut app, "zzqx", &borrowed, false);
        let shown = top_ids(&app, visible);
        // More sessions further down: nothing on screen changes.
        let mut deeper = borrowed.clone();
        deeper.push(("ses_000020", 400));
        answer_with(&mut app, "zzqx", &deeper, true);
        app.note_picker_input();
        assert!(app.apply_ready_refinement());
        assert_eq!(top_ids(&app, visible), shown);
        assert!(app
            .hidden_choices()
            .iter()
            .any(|record| record.id.ends_with("ses_000020")));
    }

    #[test]
    fn empty_partial_keeps_previous_rows_until_the_complete_answer() {
        let mut app = app_in_a_text_search("zzqx");
        answer_with(&mut app, "zzqx", &[("ses_000001", 0)], false);
        let shown = top_ids(&app, 10);
        answer_with(&mut app, "zzqxy", &[], false);
        assert_eq!(top_ids(&app, 10), shown);
        assert_eq!(app.indexed_matches.borrow().as_ref().unwrap().0, "zzqx");
        let done = crate::picker_search::Done {
            metadata: Vec::new(),
            generation: app
                .picker_search
                .borrow()
                .as_ref()
                .map_or(0, |s| s.generation()),
            needle: "zzqx".into(),
            matches: Default::default(),
            elapsed: Duration::ZERO,
            complete: true,
            refinement: false,
            error: None,
        };
        app.apply_picker_answer(done);
        assert!(top_ids(&app, 10).is_empty());
    }

    #[test]
    fn refinement_checks_the_selected_page_not_page_zero() {
        let mut app = app_in_a_text_search("zzqx");
        app.set_hidden_picker_rows(20);
        let initial: Vec<(String, u32)> = (0..30).map(|n| (format!("ses_{n:06}"), 0)).collect();
        let borrowed: Vec<(&str, u32)> = initial.iter().map(|(id, d)| (id.as_str(), *d)).collect();
        answer_with(&mut app, "zzqx", &borrowed, false);
        app.hidden_selection = 15;
        app.hidden_selection_moved = true;
        let selected = app.hidden_choice_at(15).unwrap().id.clone();
        let mut deeper = borrowed.clone();
        deeper.push(("ses_000035", 400));
        // Change an item only on page two, leaving page zero alone.
        deeper
            .iter_mut()
            .find(|(id, _)| *id == "ses_000014")
            .unwrap()
            .1 = 400;
        answer_with(&mut app, "zzqx", &deeper, true);
        app.note_picker_input();
        assert!(!app.refinement_keeps_visible_rows());
        assert!(!app.apply_ready_refinement());
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
        app.picker_last_input
            .set(Instant::now() - REFINEMENT_IDLE - Duration::from_millis(1));
        assert!(app.apply_ready_refinement());
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
    }

    #[test]
    fn short_queries_and_closing_supersede_outstanding_answers() {
        let mut app = app_in_a_text_search("archiv");
        let old_generation = app.picker_search.borrow().as_ref().unwrap().generation();
        app.hidden_filter = "a".into();
        assert_eq!(app.picker_needle(), "a");
        assert!(!app.picker_search_pending());
        let done = crate::picker_search::Done {
            metadata: Vec::new(),
            generation: old_generation,
            needle: "archiv".into(),
            matches: Default::default(),
            elapsed: Duration::ZERO,
            complete: true,
            refinement: false,
            error: None,
        };
        app.apply_picker_answer(done);
        assert!(app.indexed_matches.borrow().is_none());
        app.hidden_filter.clear();
        app.picker_needle();
        app.close_hidden_picker();
        assert!(!app.picker_search_pending());
        app.open_restore_picker(vec![hidden("x", "a name", Provider::Claude, 1)]);
        assert_eq!(app.picker_needle(), "");
        assert!(app
            .picker_search
            .borrow()
            .as_ref()
            .unwrap()
            .requested()
            .is_none());
        assert!(
            app.picker_search_pending(),
            "a new inventory load is pending even without a SQL query"
        );
    }

    #[test]
    fn enter_refuses_stale_rows_and_preserves_navigated_id_on_refinement() {
        let mut app = app_in_a_text_search("zzqx");
        answer_with(
            &mut app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 0)],
            false,
        );
        app.move_hidden_selection(1);
        let selected = app
            .hidden_choice_at(app.hidden_selection)
            .unwrap()
            .id
            .clone();
        answer_with(
            &mut app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 0), ("ses_000009", 0)],
            true,
        );
        app.picker_last_input
            .set(Instant::now() - REFINEMENT_IDLE - Duration::from_millis(1));
        assert!(app.apply_ready_refinement());
        assert_eq!(
            app.hidden_choice_at(app.hidden_selection).unwrap().id,
            selected
        );
        app.hidden_filter.push('y');
        assert_eq!(
            app.confirm_hidden_selection(),
            AppAction::None,
            "old rows cannot be restored for a new needle"
        );
        assert!(app.notice.as_ref().is_some());
        assert_eq!(app.overlay, Overlay::HiddenPicker);
    }

    #[test]
    fn enter_after_current_answer_restores_the_explicitly_selected_id() {
        let mut app = app_in_a_text_search("zzqx");
        answer_with(
            &mut app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 0)],
            false,
        );
        app.move_hidden_selection(1);
        let selected = app
            .hidden_choice_at(app.hidden_selection)
            .unwrap()
            .id
            .clone();
        answer_with(
            &mut app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 0), ("ses_000009", 400)],
            true,
        );
        app.picker_last_input
            .set(Instant::now() - REFINEMENT_IDLE - Duration::from_millis(1));
        assert!(app.apply_ready_refinement());
        match app.confirm_hidden_selection() {
            AppAction::Restore { session, .. } => assert_eq!(session.id, selected),
            other => panic!("expected selected restore, got {other:?}"),
        }
        assert!(!app.picker_search_pending());
    }

    #[test]
    fn appending_to_a_sparse_visible_page_needs_no_idle_delay() {
        let mut app = app_in_a_text_search("zzqx");
        answer_with(
            &mut app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 0)],
            false,
        );
        let before = top_ids(&app, 10);
        answer_with(
            &mut app,
            "zzqx",
            &[("ses_000001", 0), ("ses_000002", 0), ("ses_000009", 400)],
            true,
        );
        app.note_picker_input();
        assert!(app.apply_ready_refinement());
        let after = top_ids(&app, 10);
        assert!(after.starts_with(&before));
        assert_eq!(after.len(), before.len() + 1);
    }

    #[test]
    fn a_held_answer_for_an_old_needle_is_dropped() {
        let mut app = app_in_a_text_search("zzqx");
        answer_with(&mut app, "zzqx", &[("ses_000001", 0)], true);
        app.picker_search
            .borrow_mut()
            .as_mut()
            .unwrap()
            .pretend_requested("zzqxy");
        assert!(!app.apply_ready_refinement());
        assert!(app.deferred_refinement.is_none());
    }

    #[test]
    fn picker_order_is_unchanged_by_memoizing_and_follows_a_new_search_opens_ranking() {
        let mut app = app_with_saved_sessions(200);
        let before: Vec<String> = app.hidden_choices().iter().map(|r| r.id.clone()).collect();
        let dir = tempfile::tempdir().unwrap();
        let mut opens = crate::search_opens::SearchOpens::load(dir.path().join("opens.json"));
        opens.record("opencode:host:ses_000003", now_ms()).unwrap();
        app.set_search_opens(opens);
        let after: Vec<String> = app.hidden_choices().iter().map(|r| r.id.clone()).collect();
        assert_ne!(
            before, after,
            "the memo is dropped when the ranking inputs change"
        );
        assert_eq!(after[0], "opencode:host:ses_000003");
    }

    #[test]
    fn async_picker_search_keeps_the_previous_rows_until_the_new_answer_arrives() {
        let (_dir, index) = crate::history_index::tests::fixture();
        index
            .refresh(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                false,
            )))
            .unwrap();
        let mut app = app_with(Vec::new());
        app.enable_async_picker_search();
        app.set_history_index(Some(index));
        app.open_restore_picker(Vec::new());
        app.add_restorable_sessions(
            vec![restorable("ses_chat", "Picker polish", "/work/a", 90)],
            &[],
        );
        for character in "upload".chars() {
            app.push_input(character);
        }
        // The first read only asks; the UI thread never queries the index.
        assert!(app.hidden_choices().is_empty());
        assert!(app.picker_search_pending());
        // A provider partial is observable before the explicit completion.
        // Wait for the requested needle/generation, not poll's changed flag.
        let current_answer = |app: &App, needle: &str| {
            app.indexed_matches
                .borrow()
                .as_ref()
                .is_some_and(|(answered, _)| answered == needle)
                && app.picker_answer_generation
                    == app
                        .picker_search
                        .borrow()
                        .as_ref()
                        .map(|search| search.generation())
        };
        let wait_complete = |app: &mut App, needle: &str| {
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                app.poll_picker_search();
                let explicit_complete = app.picker_search.borrow().as_ref().is_some_and(|search| {
                    search.requested() == Some(needle) && !search.awaiting_final()
                });
                if explicit_complete && !app.picker_search_pending() {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "no complete answer for {needle:?}"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(current_answer(app, needle));
            assert!(!app.picker_search_pending());
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        while !current_answer(&app, "upload") {
            app.poll_picker_search();
            assert!(Instant::now() < deadline, "no current answer for upload");
            std::thread::sleep(Duration::from_millis(2));
        }
        let ids = |app: &App| {
            app.hidden_choices()
                .iter()
                .map(|record| record.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&app), vec!["opencode:host:ses_chat"]);
        assert!(app
            .hidden_snippet_for("opencode:host:ses_chat", 60)
            .is_some());

        wait_complete(&mut app, "upload");

        // A longer query is pending; the rows for "upload" stay meanwhile.
        for character in "xqz".chars() {
            app.push_input(character);
        }
        assert!(app.picker_search_pending());
        assert_eq!(ids(&app), vec!["opencode:host:ses_chat"]);
        let deadline = Instant::now() + Duration::from_secs(30);
        while !current_answer(&app, "uploadxqz") {
            app.poll_picker_search();
            if !current_answer(&app, "uploadxqz") {
                assert_eq!(
                    ids(&app),
                    vec!["opencode:host:ses_chat"],
                    "old rows must survive every non-current or projected-empty partial"
                );
            }
            assert!(Instant::now() < deadline, "no current answer for uploadxqz");
            std::thread::sleep(Duration::from_millis(2));
        }
        wait_complete(&mut app, "uploadxqz");
        assert!(ids(&app).is_empty(), "answer for \"uploadxqz\" replaces it");
    }

    #[test]
    fn restore_picker_lists_sessions_before_their_message_text_arrives() {
        let (_dir, index) = crate::history_index::tests::fixture();
        let mut app = app_with(Vec::new());
        app.set_history_index(Some(index.clone()));
        app.open_restore_picker(Vec::new());
        app.add_restorable_sessions(
            vec![restorable("ses_chat", "Picker polish", "/work/a", 90)],
            &[],
        );
        assert!(app.restorable_text_loading);
        for character in "upload".chars() {
            app.push_input(character);
        }
        assert!(app.hidden_choices().is_empty());

        index
            .refresh(std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
                false,
            )))
            .unwrap();
        app.set_history_index(Some(index));

        assert!(!app.restorable_text_loading);
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|record| record.id.as_str())
                .collect::<Vec<_>>(),
            vec!["opencode:host:ses_chat"]
        );
        assert!(app
            .hidden_snippet_for("opencode:host:ses_chat", 60)
            .is_some());
        match app.activate() {
            AppAction::Restore { session, hidden } => {
                assert_eq!(session.provider_session_id, "ses_chat");
                assert!(!hidden);
            }
            action => panic!("indexed match should restore its exact session, got {action:?}"),
        }
    }

    #[test]
    fn restore_picker_finds_sessions_by_message_text_after_label_matches() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let mut chatty = restorable("ses_chat", "Picker polish", "/work/a", 90);
        chatty.transcript =
            "first line\n\nwe should   Retry the flaky upload test before merging".into();
        app.add_restorable_sessions(
            vec![
                chatty,
                restorable("ses_named", "Upload retries", "/work/b", 40),
                restorable("ses_other", "Unrelated", "/work/c", 30),
            ],
            &[],
        );

        for character in "upload".chars() {
            app.push_input(character);
        }
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|record| record.id.as_str())
                .collect::<Vec<_>>(),
            vec!["opencode:host:ses_named", "opencode:host:ses_chat"]
        );
        assert_eq!(
            app.hidden_snippet_for("opencode:host:ses_named", 60),
            None,
            "a row without matching message text has no second line"
        );

        let snippet = "first line we should Retry the flaky upload test before merging";
        let at = snippet.find("upload").unwrap();
        assert_eq!(
            app.hidden_snippet_for("opencode:host:ses_chat", 70),
            Some((snippet.to_owned(), Some(at..at + "upload".len())))
        );
        let (short, range) = app
            .hidden_snippet_for("opencode:host:ses_chat", 24)
            .unwrap();
        assert_eq!(short, "…e flaky upload test be…");
        assert_eq!(&short[range.unwrap()], "upload");
    }

    #[test]
    fn restore_picker_ranks_compound_hits_first_and_drops_word_insides() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let mut junk = restorable("ses_junk", "Interviews", "/work/a", 99);
        junk.transcript = "Archiv Pflichtfeld, kostenpflichtig, ermöglicht öffentliches".into();
        let mut old = restorable("ses_old", "Plan", "/work/b", 10);
        old.transcript = "the Archivlicht library project".into();
        let mut new = restorable("ses_new", "Logo", "/work/c", 50);
        new.transcript = "Archivlicht needs a logo".into();
        let mut leads = restorable("ses_plural", "Sales", "/work/d", 80);
        leads.transcript = "the leads list".into();
        let mut lead = restorable("ses_single", "Sales2", "/work/e", 20);
        lead.transcript = "the lead list".into();
        app.add_restorable_sessions(vec![junk, old, new, leads, lead], &[]);
        let ids = |app: &App| {
            app.hidden_choices()
                .iter()
                .map(|record| record.id.clone())
                .collect::<Vec<_>>()
        };

        for character in "archive licht".chars() {
            app.push_input(character);
        }
        assert_eq!(
            ids(&app),
            ["opencode:host:ses_new", "opencode:host:ses_old"]
        );

        app.hidden_filter = "lead".into();
        assert_eq!(
            ids(&app),
            ["opencode:host:ses_single", "opencode:host:ses_plural"],
            "a whole word outranks a longer word that starts with it"
        );
    }

    #[test]
    fn restore_picker_ranks_name_matches_above_folder_and_chat_matches() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let mut chat = restorable("ses_chat", "Inbox reply", "/work/a", 99);
        chat.transcript = "we were updating the memory".into();
        let folder = restorable("ses_folder", "Tracker", "/work/dating-tracker", 90);
        let inside = restorable("ses_inside", "Validating agents", "/work/b", 80);
        let word = restorable("ses_word", "Draft dating texts", "/work/c", 10);
        app.add_restorable_sessions(vec![chat, folder, inside, word], &[]);
        for character in "dating".chars() {
            app.push_input(character);
        }
        let ids: Vec<_> = app
            .hidden_choices()
            .iter()
            .map(|record| record.id.clone())
            .collect();
        assert_eq!(
            ids,
            [
                "opencode:host:ses_word",
                "opencode:host:ses_inside",
                "opencode:host:ses_folder",
                "opencode:host:ses_chat"
            ],
            "name at a word start, name elsewhere, folder, then chat text"
        );
    }

    #[test]
    fn restore_picker_matches_a_hyphenated_query_to_the_words_of_a_title() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let mut mention = restorable("ses_mention", "Sidebar toggle", "/work/a", 99);
        mention.transcript = "post alerts to #chat-quality-alerts".into();
        let titled = restorable("ses_titled", "Chat quality alerts channel", "/work/b", 10);
        app.add_restorable_sessions(vec![mention, titled], &[]);
        for character in "chat-quality".chars() {
            app.push_input(character);
        }
        let ids: Vec<_> = app
            .hidden_choices()
            .iter()
            .map(|record| record.id.clone())
            .collect();
        assert_eq!(
            ids,
            ["opencode:host:ses_titled", "opencode:host:ses_mention"],
            "the title with both words beats a newer chat mention"
        );
    }

    #[test]
    fn restore_picker_cursor_returns_to_the_top_when_the_query_changes() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let rows = (0..30)
            .map(|n| {
                restorable(
                    &format!("ses_{n:02}"),
                    &format!("Plan {n}"),
                    "/work",
                    100 - n,
                )
            })
            .collect();
        app.add_restorable_sessions(rows, &[]);
        app.move_hidden_selection(15);
        assert_eq!(app.hidden_selection, 15);
        app.push_input('p');
        let _ = app.hidden_choice_count();
        app.settle_hidden_selection();
        assert_eq!(
            app.hidden_selection, 0,
            "typing puts the cursor on the best match"
        );
        app.move_hidden_selection(3);
        assert_eq!(app.hidden_selection, 3);
    }

    #[test]
    fn restore_picker_finds_open_sessions_and_opens_them() {
        let mut listed = session("opencode:host:ses_open", SessionState::Completed);
        listed.provider = Provider::OpenCode;
        listed.name = "Transcript accuracy".into();
        let mut other = session("claude:host:other", SessionState::Working);
        other.name = "Pricing advice".into();
        let mut app = app_with(vec![listed, other]);
        app.selection = Some(SelectionKey::Session("claude:host:other".into()));
        app.open_restore_picker(Vec::new());
        let mut open = restorable("ses_open", "Transcript accuracy", "/work/a", 90);
        open.transcript = "You said \"Okay, I'm bored\" right after a wait".into();
        let mut old = restorable("ses_old", "Worry books", "/work/b", 40);
        old.transcript = "eventually you get bored".into();
        app.add_restorable_sessions(vec![open, old], &[]);

        assert_eq!(app.hidden_choices().len(), 3, "an empty search lists all");
        assert_eq!(
            app.hidden_choices().last().unwrap().id,
            "opencode:host:ses_old"
        );

        for character in "pricing".chars() {
            app.push_input(character);
        }
        assert_eq!(app.hidden_choices()[0].id, "claude:host:other");
        app.delete_to_line_start();

        for character in "bored".chars() {
            app.push_input(character);
        }
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|record| record.id.as_str())
                .collect::<Vec<_>>(),
            vec!["opencode:host:ses_open", "opencode:host:ses_old"]
        );
        assert!(app.is_open_choice("opencode:host:ses_open"));
        assert!(app
            .hidden_snippet_for("opencode:host:ses_open", 70)
            .unwrap()
            .0
            .contains("I'm bored"));

        assert_eq!(
            app.activate(),
            AppAction::Open {
                session_id: "opencode:host:ses_open".into()
            }
        );
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("opencode:host:ses_open".into()))
        );
    }

    #[test]
    fn restore_picker_default_view_ranks_by_opens_and_recency() {
        let day = 86_400_000;
        let now = now_ms();
        let directory = crate::test_support::tempfile::tempdir().unwrap();
        let path = directory.path().join("search-opens.json");
        let mut opens = crate::search_opens::SearchOpens::load(path.clone());
        for _ in 0..4 {
            opens.record("claude:host:favorite", now - day).unwrap();
        }
        for _ in 0..10 {
            opens.record("claude:host:stale", now - 40 * day).unwrap();
        }
        let mut app = app_with(Vec::new());
        app.set_search_opens(opens);
        app.open_restore_picker(vec![
            hidden("claude:host:newest", "Newest", Provider::Claude, now - 1000),
            hidden(
                "claude:host:favorite",
                "Favorite",
                Provider::Claude,
                now - day,
            ),
            hidden(
                "claude:host:stale",
                "Stale",
                Provider::Claude,
                now - 30 * day,
            ),
            hidden(
                "claude:host:plain",
                "Plain",
                Provider::Claude,
                now - 2 * day,
            ),
        ]);
        let order = app
            .hidden_choices()
            .iter()
            .map(|record| record.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            order,
            [
                "claude:host:favorite",
                "claude:host:newest",
                "claude:host:plain",
                "claude:host:stale"
            ]
        );

        app.hidden_selection = 3;

        app.hidden_selection_moved = true;
        assert_eq!(
            app.activate(),
            AppAction::Unhide {
                session_id: "claude:host:stale".into()
            }
        );
        let saved = crate::search_opens::SearchOpens::load(path);
        assert!(
            saved.score("claude:host:stale", now, now) > saved.score("claude:host:never", now, now),
            "opening a session from the picker is counted"
        );
    }

    #[test]
    fn restore_picker_default_view_keeps_its_order_without_open_counts() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(vec![
            hidden("claude:host:old", "Old", Provider::Claude, 10),
            hidden("claude:host:new", "New", Provider::Claude, 20),
        ]);
        assert_eq!(app.hidden_choices()[0].id, "claude:host:new");
    }

    #[test]
    fn restore_picker_ignores_message_text_for_short_filters() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let mut chatty = restorable("ses_chat", "Picker polish", "/work/a", 90);
        chatty.transcript = "zq marks the spot".into();
        app.add_restorable_sessions(
            vec![chatty, restorable("ses_other", "Unrelated", "/work/c", 30)],
            &[],
        );

        for character in "zq".chars() {
            app.push_input(character);
        }
        assert!(app.hidden_choices().is_empty());
        app.push_input(' ');
        app.push_input('m');
        assert_eq!(app.hidden_choices().len(), 1);
    }

    #[test]
    fn restore_picker_adds_saved_sessions_the_list_lacks_and_restores_them() {
        let mut listed = session("opencode:host:ses_listed", SessionState::Working);
        listed.provider = Provider::OpenCode;
        let mut app = app_with(vec![listed]);
        app.open_restore_picker(Vec::new());
        assert_eq!(app.overlay, Overlay::HiddenPicker);
        assert!(app.restorable_loading);

        app.open_restore_picker(vec![hidden(
            "opencode:host:ses_hidden",
            "Hidden one",
            Provider::OpenCode,
            50,
        )]);
        app.add_restorable_sessions(
            vec![
                restorable("ses_listed", "Already listed", "/work/a", 90),
                restorable("ses_old", "Old arca work", "/work/arca", 40),
                restorable("ses_hidden", "Hidden one", "/work/b", 30),
            ],
            &[],
        );
        assert!(!app.restorable_loading);
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|record| record.id.as_str())
                .collect::<Vec<_>>(),
            vec![
                "opencode:host:ses_listed",
                "opencode:host:ses_hidden",
                "opencode:host:ses_old"
            ]
        );
        assert!(app.is_hidden_choice("opencode:host:ses_hidden"));
        assert!(!app.is_hidden_choice("opencode:host:ses_old"));

        for character in "arca".chars() {
            app.push_input(character);
        }
        assert_eq!(app.hidden_choices().len(), 1);
        assert_eq!(
            app.activate(),
            AppAction::Restore {
                session: restorable("ses_old", "Old arca work", "/work/arca", 40),
                hidden: false,
            }
        );
        assert_eq!(app.overlay, Overlay::None);

        app.open_restore_picker(vec![hidden(
            "opencode:host:ses_hidden",
            "Hidden one",
            Provider::OpenCode,
            50,
        )]);
        app.add_restorable_sessions(
            vec![restorable("ses_hidden", "Hidden one", "/work/b", 30)],
            &[],
        );
        for character in "hidden one".chars() {
            app.push_input(character);
        }
        assert!(matches!(
            app.activate(),
            AppAction::Restore { hidden: true, .. }
        ));
    }

    #[test]
    fn restore_picker_with_nothing_to_offer_closes_with_a_notice() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        app.add_restorable_sessions(Vec::new(), &[]);
        assert_eq!(app.overlay, Overlay::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("no hidden or older sessions"));
    }

    #[test]
    fn hidden_picker_searches_name_provider_and_id_then_restores_the_choice() {
        let mut app = app_with(vec![session("live", SessionState::Working)]);
        app.open_hidden_picker(vec![
            hidden(
                "claude:host:aaa",
                "Fix flaky auth test",
                Provider::Claude,
                10,
            ),
            hidden("cursor:host:bbb", "Agent Comparison", Provider::Cursor, 30),
            hidden("codex:host:ccc", "Billing retries", Provider::Codex, 20),
        ]);
        assert_eq!(app.overlay, Overlay::HiddenPicker);
        // Newest hide first.
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|record| record.id.as_str())
                .collect::<Vec<_>>(),
            vec!["cursor:host:bbb", "codex:host:ccc", "claude:host:aaa"]
        );

        for character in "cursor".chars() {
            app.push_input(character);
        }
        assert_eq!(app.hidden_choices().len(), 1);
        app.delete_to_line_start();
        for character in "auth".chars() {
            app.push_input(character);
        }
        assert_eq!(app.hidden_choices()[0].id, "claude:host:aaa");
        app.delete_previous_word();
        for character in "ccc".chars() {
            app.push_input(character);
        }
        assert_eq!(app.hidden_choices()[0].id, "codex:host:ccc");

        assert_eq!(
            app.activate(),
            AppAction::Unhide {
                session_id: "codex:host:ccc".into()
            }
        );
        assert_eq!(app.overlay, Overlay::None);
        assert!(app.hidden_filter.is_empty());
        assert!(app.hidden_candidates.is_empty());
    }

    #[test]
    fn hidden_picker_selection_wraps_and_clamps_when_the_filter_shrinks() {
        let mut app = app_with(vec![]);
        app.open_hidden_picker(vec![
            hidden("a", "alpha", Provider::Claude, 3),
            hidden("b", "beta", Provider::Claude, 2),
            hidden("c", "gamma", Provider::Claude, 1),
        ]);
        app.move_hidden_selection(-1);
        assert_eq!(app.hidden_selection, 2);
        app.move_hidden_selection(1);
        assert_eq!(app.hidden_selection, 0);
        app.move_hidden_selection(2);
        for character in "a".chars() {
            app.push_input(character);
        }
        // "alpha", "beta", "gamma" all contain "a"; narrow further.
        app.push_input('m');
        app.settle_hidden_selection();
        assert_eq!(app.hidden_choices().len(), 1);
        assert_eq!(app.hidden_selection, 0);
        assert_eq!(app.escape(), AppAction::None, "esc clears a typed query");
        assert_eq!(app.overlay, Overlay::HiddenPicker);
        assert!(app.hidden_filter.is_empty());
        assert_eq!(
            app.escape(),
            AppAction::None,
            "a second esc closes the picker without quitting"
        );
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn match_score_weighs_mentions_and_idle_time() {
        use crate::history_index::TextRank;
        const DAY: u64 = 86_400_000;
        let chat = |mentions| Some(TextRank::new(0, false).with_mentions(mentions));
        let title = Some(LabelMatch::TitleWord);
        assert!(match_score(None, chat(100), DAY) > match_score(None, chat(2), DAY));
        assert!(match_score(title, chat(1), DAY) > match_score(None, chat(8), DAY));
        assert!(match_score(None, chat(40), DAY) > match_score(title, chat(8), 81 * DAY));
    }

    #[test]
    fn restore_picker_ranks_nearby_word_forms_above_a_scattered_mention() {
        let mut app = app_with(Vec::new());
        app.open_restore_picker(Vec::new());
        let mut far = restorable("ses_far", "notes", "/work/b", 90);
        far.transcript = "archie is mentioned up front. filler filler filler filler filler and only later a response header.".into();
        let mut near = restorable("ses_gate", "archie-mention-free", "/work/arca", 40);
        near.transcript = "Never respond in a thread Archie has not joined.".into();
        app.add_restorable_sessions(vec![far, near], &[]);
        for character in "archie response".chars() {
            app.push_input(character);
        }
        assert_eq!(
            app.hidden_choices()
                .iter()
                .map(|record| record.id.as_str())
                .collect::<Vec<_>>(),
            vec!["opencode:host:ses_gate", "opencode:host:ses_far"]
        );
        let (snippet, _) = app
            .hidden_snippet_for("opencode:host:ses_gate", 80)
            .unwrap();
        let snippet = snippet.to_ascii_lowercase();
        assert!(snippet.contains("respond"), "{snippet}");
        assert!(snippet.contains("archie"), "{snippet}");
    }

    #[test]
    fn an_indexed_typo_snippet_shows_and_marks_the_word_it_stands_for() {
        let text = "Archie can now work on both repos in one Slack thread";
        let lower = text.to_ascii_lowercase();
        assert!(present_snippet(text, &lower, "arche can now work", 80, false).is_none());
        let (snippet, range) = present_snippet(text, &lower, "arche can now work", 80, true)
            .expect("the typo hit is shown");
        assert_eq!(&snippet[range.unwrap()], "Archie can now work");
    }

    #[test]
    fn picker_filters_ignore_newlines() {
        let mut app = app_with(vec![]);
        app.open_hidden_picker(vec![hidden("a", "alpha", Provider::Claude, 1)]);
        app.push_input('a');
        app.push_input('\n');
        app.push_input('\r');
        assert_eq!(app.hidden_filter, "a");
        assert_eq!(app.hidden_choices().len(), 1);
    }

    #[test]
    fn hidden_picker_name_only_list_is_as_tall_as_a_text_search() {
        let mut app = app_with(vec![]);
        app.open_hidden_picker(
            (0..30)
                .map(|index| hidden(&format!("id-{index}"), "row", Provider::Claude, index))
                .collect(),
        );
        let lines = hidden_picker_rows_for_height(60);
        assert_eq!(app.hidden_rows_per_page(lines), 20);
        for character in "row".chars() {
            app.push_input(character);
        }
        assert_eq!(app.hidden_rows_per_page(lines) * 2, 20);
    }

    #[test]
    fn hidden_picker_pages_by_the_rendered_row_count() {
        let mut app = app_with(vec![]);
        app.open_hidden_picker(
            (0..12)
                .map(|index| hidden(&format!("id-{index}"), "row", Provider::Claude, index))
                .collect(),
        );
        // A 10-row terminal renders three result rows.
        app.set_hidden_picker_rows(hidden_picker_rows_for_height(10));
        app.move_hidden_page(1);
        assert_eq!(app.hidden_selection, 3);
        app.move_hidden_page(1);
        assert_eq!(app.hidden_selection, 6);
        app.move_hidden_page(-1);
        assert_eq!(app.hidden_selection, 3);

        app.set_hidden_picker_rows(hidden_picker_rows_for_height(60));
        app.move_hidden_page(1);
        assert_eq!(app.hidden_selection, 11, "clamped to the last choice");
    }

    #[test]
    fn ctrl_b_keeps_the_model_and_cycles_who_serves_it() {
        let mut app = App::with_launch_targets(
            SessionSnapshot::default(),
            false,
            Provider::OpenCode,
            vec![LaunchTarget {
                provider: Provider::OpenCode,
                supports_model: true,
            }],
        );
        let catalog = || {
            Ok(vec![
                "anthropic/claude-opus-5-5".to_owned(),
                "anthropic/claude-haiku-5-5".to_owned(),
                "cursor/claude-opus-5-5".to_owned(),
                "groq/openai/gpt-oss-120b".to_owned(),
            ])
        };

        // No model chosen yet: the picker opens instead.
        assert_eq!(
            app.switch_model_provider(),
            AppAction::LoadModels {
                provider: Provider::OpenCode
            }
        );
        assert_eq!(app.overlay, Overlay::ModelPicker);
        app.escape();
        app.escape();

        // Without a catalog it loads one, then switches when it arrives.
        app.launch_model = Some("anthropic/claude-opus-5-5".into());
        app.models_provider = None;
        assert_eq!(
            app.switch_model_provider(),
            AppAction::LoadModels {
                provider: Provider::OpenCode
            }
        );
        assert_eq!(
            app.launch_model.as_deref(),
            Some("anthropic/claude-opus-5-5")
        );
        app.set_available_models(Provider::OpenCode, catalog());
        assert_eq!(app.launch_model.as_deref(), Some("cursor/claude-opus-5-5"));
        assert_eq!(
            app.take_model_change(),
            Some((Provider::OpenCode, Some("cursor/claude-opus-5-5".into())))
        );
        assert_eq!(app.take_model_change(), None);

        // With the catalog here it switches at once, and wraps around.
        assert_eq!(app.switch_model_provider(), AppAction::None);
        assert_eq!(
            app.launch_model.as_deref(),
            Some("anthropic/claude-opus-5-5")
        );

        // A model only one provider serves stays put.
        app.launch_model = Some("anthropic/claude-haiku-5-5".into());
        app.switch_model_provider();
        assert_eq!(
            app.launch_model.as_deref(),
            Some("anthropic/claude-haiku-5-5")
        );
        assert!(app.notice.as_deref().unwrap().contains("no other provider"));

        // The id keeps everything after the first slash.
        app.launch_model = Some("groq/openai/gpt-oss-120b".into());
        app.switch_model_provider();
        assert_eq!(
            app.launch_model.as_deref(),
            Some("groq/openai/gpt-oss-120b")
        );
    }

    fn exceptional_opencode_app() -> App {
        App::with_launch_targets(
            SessionSnapshot::default(),
            false,
            Provider::OpenCode,
            vec![LaunchTarget {
                provider: Provider::OpenCode,
                supports_model: true,
            }],
        )
    }

    const EXCEPTIONAL: &str = "abliteration-ai/abliterated-model-large-flash";

    #[test]
    fn an_exceptional_model_applies_to_one_launch_and_keeps_the_remembered_one() {
        let mut app = exceptional_opencode_app();
        app.remembered_models
            .insert(Provider::OpenCode, "anthropic/claude-opus-5-5".into());
        app.launch_model = Some("anthropic/claude-opus-5-5".into());
        app.start_new_session(None);
        app.input = format!("/model {EXCEPTIONAL}");
        app.activate();
        assert!(app.launch_model_is_exceptional());
        assert!(app.notice.as_deref().unwrap().contains("next session only"));
        assert_eq!(app.take_model_change(), None);
        assert_eq!(
            app.remembered_models
                .get(&Provider::OpenCode)
                .map(String::as_str),
            Some("anthropic/claude-opus-5-5")
        );

        app.input = "do the task".into();
        match app.activate() {
            AppAction::Launch { model, .. } => assert_eq!(model.as_deref(), Some(EXCEPTIONAL)),
            other => panic!("expected a launch, got {other:?}"),
        }
        assert_eq!(
            app.launch_model.as_deref(),
            Some("anthropic/claude-opus-5-5")
        );
        assert_eq!(app.take_model_change(), None);

        app.start_new_session(None);
        app.input = "next task".into();
        match app.activate() {
            AppAction::Launch { model, .. } => {
                assert_eq!(model.as_deref(), Some("anthropic/claude-opus-5-5"))
            }
            other => panic!("expected a launch, got {other:?}"),
        }
    }

    #[test]
    fn cancelling_the_composer_drops_an_exceptional_choice() {
        let mut app = exceptional_opencode_app();
        app.remembered_models
            .insert(Provider::OpenCode, "anthropic/claude-opus-5-5".into());
        app.launch_model = Some("anthropic/claude-opus-5-5".into());
        app.start_new_session(None);
        app.input = format!("/model {EXCEPTIONAL}");
        app.activate();
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert!(app.launch_model_is_exceptional());
        app.escape();
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.launch_model.as_deref(),
            Some("anthropic/claude-opus-5-5")
        );
        app.start_new_session(None);
        assert!(!app.launch_model_is_exceptional());
    }

    #[test]
    fn a_composer_opened_fresh_never_inherits_an_exceptional_choice() {
        let mut app = exceptional_opencode_app();
        app.launch_model = Some(EXCEPTIONAL.into());
        app.start_new_session(None);
        assert_eq!(app.launch_model, None);
        // Opening the model picker and cancelling it keeps the choice made in
        // this composer.
        app.launch_model = Some(EXCEPTIONAL.into());
        app.overlay = Overlay::ModelPicker;
        app.escape();
        assert!(app.launch_model_is_exceptional());
    }

    #[test]
    fn an_exceptional_model_without_a_remembered_one_falls_back_to_the_default() {
        let mut app = exceptional_opencode_app();
        app.start_new_session(None);
        app.input = format!("/model {EXCEPTIONAL}");
        app.activate();
        app.input = "task".into();
        app.activate();
        assert_eq!(app.launch_model, None);
        assert_eq!(app.take_model_change(), None);
    }

    #[test]
    fn an_exceptional_model_picked_in_the_picker_is_not_remembered() {
        let mut app = exceptional_opencode_app();
        app.remembered_models
            .insert(Provider::OpenCode, "anthropic/claude-opus-5-5".into());
        app.launch_model = Some("anthropic/claude-opus-5-5".into());
        app.set_available_models(Provider::OpenCode, Ok(vec![EXCEPTIONAL.to_owned()]));
        app.start_new_session(None);
        app.open_model_picker();
        app.model_filter = EXCEPTIONAL.into();
        app.confirm_model_selection();
        assert_eq!(app.launch_model.as_deref(), Some(EXCEPTIONAL));
        assert_eq!(app.take_model_change(), None);
        assert_eq!(
            app.remembered_models
                .get(&Provider::OpenCode)
                .map(String::as_str),
            Some("anthropic/claude-opus-5-5")
        );
    }

    #[test]
    fn a_normal_pick_after_an_exceptional_one_is_remembered() {
        let mut app = exceptional_opencode_app();
        app.launch_model = Some(EXCEPTIONAL.into());
        assert_eq!(app.take_model_change(), None);
        app.launch_model = Some("anthropic/claude-haiku-5-5".into());
        assert_eq!(
            app.take_model_change(),
            Some((
                Provider::OpenCode,
                Some("anthropic/claude-haiku-5-5".into())
            ))
        );
    }

    #[test]
    fn a_remembered_model_comes_back_with_its_harness() {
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
                    provider: Provider::OpenCode,
                    supports_model: true,
                },
            ],
        );
        app.remembered_models
            .insert(Provider::OpenCode, "cursor/claude-opus-5-5".into());
        app.start_new_session(None);
        app.input = "/harness opencode".into();
        app.activate();
        assert_eq!(app.launch_model.as_deref(), Some("cursor/claude-opus-5-5"));
        app.start_new_session(None);
        app.input = "/harness claude".into();
        app.activate();
        assert_eq!(app.launch_model, None);
        assert_eq!(app.take_model_change(), None);
    }

    #[test]
    fn a_bare_slash_word_suggests_the_commands_it_could_become() {
        let mut app = app_with(vec![]);
        app.start_new_session(Some('/'));
        assert_eq!(app.command_suggestions().len(), DASHBOARD_COMMANDS.len());
        app.input = "/m".into();
        assert_eq!(app.command_suggestions(), vec!["/model", "/migrate"]);
        app.input = "/MOD".into();
        assert_eq!(app.command_suggestions(), vec!["/model"]);
        app.input = "/model cursor/x".into();
        assert!(app.command_suggestions().is_empty());
        app.input = "fix /model".into();
        assert!(app.command_suggestions().is_empty());
    }

    #[test]
    fn slash_voice_switches_provider_and_sets_speed() {
        use crate::voice::config::Provider as Voice;
        let mut app = app_with(vec![]);
        app.start_new_session(None);
        for (input, expected) in [
            ("/voice", AppAction::ToggleVoice),
            ("/voice grok", AppAction::VoiceProvider(Voice::Xai)),
            ("/voice xai", AppAction::VoiceProvider(Voice::Xai)),
            ("/voice openai", AppAction::VoiceProvider(Voice::OpenAi)),
            ("/voice new", AppAction::VoiceForget),
            ("/voice speed 1.25", AppAction::VoiceSpeed(13)),
            ("/voice 1.5x", AppAction::VoiceSpeed(15)),
            ("/voice speed 9", AppAction::VoiceSpeed(15)),
            ("/voice speed 0.1", AppAction::VoiceSpeed(7)),
        ] {
            app.start_new_session(None);
            app.input = input.into();
            assert_eq!(app.activate(), expected, "{input}");
        }
        app.start_new_session(None);
        app.input = "/voice louder".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app.notice.as_deref().unwrap().contains("/voice grok"));
    }

    #[test]
    fn slash_hidden_opens_the_restore_picker_like_ctrl_g() {
        let mut app = app_with(vec![]);
        app.start_new_session(None);
        app.input = "/hidden".into();
        assert_eq!(app.activate(), AppAction::BrowseHidden);
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn escaping_the_restore_picker_returns_to_the_new_task_draft() {
        let mut app = app_with(vec![]);
        app.start_new_session(None);
        app.input = "half-written task".into();
        app.open_restore_picker(Vec::new());
        assert_eq!(app.overlay, Overlay::HiddenPicker);
        app.escape();
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "half-written task");
    }

    #[test]
    fn an_empty_hidden_registry_only_shows_a_notice() {
        let mut app = app_with(vec![]);
        app.open_hidden_picker(Vec::new());
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("no sessions are hidden locally")
        );
    }

    #[test]
    fn filtering_searches_hidden_sessions_and_resets_paging() {
        let sessions = (0..60)
            .map(|index| session(&format!("session-{index:02}"), SessionState::Working))
            .collect();
        let mut app = app_with(sessions);
        app.selection = Some(SelectionKey::ShowMore("state:Working".into()));
        app.activate();
        assert_eq!(app.visible_session_count(&app.groups()[0]), 50);

        app.start_filter();
        app.input = "session-59".into();
        assert_eq!(app.activate(), AppAction::None);

        let filtered = app.groups()[0].clone();
        assert_eq!(filtered.sessions, vec![59]);
        assert_eq!(app.visible_session_count(&filtered), 1);
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("session-59".into()))
        );

        app.start_filter();
        app.input.clear();
        app.activate();
        assert_eq!(
            app.visible_session_count(&app.groups()[0]),
            SESSION_PAGE_SIZE
        );
    }

    #[test]
    fn filter_matches_summary_case_insensitively() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![session("one", SessionState::Working)],
            warnings: vec![],
        });
        app.set_filter("SUMMARY ONE");

        assert_eq!(app.groups()[0].sessions, vec![0]);
    }

    #[test]
    fn escape_quits_directly_from_a_selected_row() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![session("one", SessionState::Working)],
            warnings: vec![],
        });

        assert_eq!(app.escape(), AppAction::Quit);
        assert!(app.should_quit);
    }

    #[test]
    fn filter_reconciles_a_selection_that_is_no_longer_visible() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![
                session("one", SessionState::Working),
                session("two", SessionState::Completed),
            ],
            warnings: vec![],
        });
        app.start_filter();
        app.input = "two".into();

        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.selection, Some(SelectionKey::Session("two".into())));
    }

    #[test]
    fn sections_order_directories_without_becoming_selectable_or_changing_scope() {
        let path = |root: &str| {
            if cfg!(windows) {
                format!("C:{root}")
            } else {
                root.to_owned()
            }
        };
        let mut rows = Vec::new();
        for path in ["/a", "/b", "/c", "/d"] {
            let mut row = session(path, SessionState::Working);
            row.cwd = PathBuf::from(if cfg!(windows) {
                format!("C:{path}")
            } else {
                path.to_owned()
            });
            rows.push(row);
        }
        let mut app = app_with(rows);
        app.set_view_mode(ViewMode::Directory);
        app.selection = Some(SelectionKey::Session("/b".into()));
        app.set_sections(
            crate::sections::Sections::parse(
                &serde_json::to_vec(&serde_json::json!({
                    "sections": [{"name": "Projects", "directories": [path("/c"), path("/b")]},
                                 {"name": "Empty", "directories": [path("/missing")]}]
                }))
                .unwrap(),
            )
            .unwrap(),
        );
        assert_eq!(
            app.groups()
                .iter()
                .map(|g| app.snapshot.sessions[g.sessions[0]].id.as_str())
                .collect::<Vec<_>>(),
            ["/c", "/b", "/a", "/d"]
        );
        assert_eq!(app.section_heading(&app.groups()[0]), Some("Projects"));
        assert_eq!(app.section_heading(&app.groups()[1]), None);
        assert_eq!(app.section_heading(&app.groups()[2]), Some("Other"));
        assert_eq!(app.selection, Some(SelectionKey::Session("/b".into())));
        assert_eq!(app.selectable_keys().len(), 8);
        app.select_next();
        assert_eq!(
            app.selection,
            Some(SelectionKey::Group(app.groups()[2].key.clone()))
        );
        let work = tempfile::tempdir().unwrap();
        let mut snapshot = app.snapshot.clone();
        snapshot.sessions[2].cwd = work.path().to_path_buf();
        app.replace_snapshot(snapshot);
        app.work_roots = crate::work_view::WorkRoots::new(vec![work.path().to_path_buf()]);
        app.set_scope(crate::work_view::Scope::Personal, None);
        assert!(app
            .groups()
            .iter()
            .flat_map(|g| &g.sessions)
            .all(|index| *index != 2));
        assert_eq!(app.section_heading(&app.groups()[0]), Some("Projects"));
        app.set_filter("/a");
        assert_eq!(app.groups().len(), 1);
        assert_eq!(app.section_heading(&app.groups()[0]), Some("Other"));
        app.set_view_mode(ViewMode::Status);
        assert!(app.section_headings.is_empty());
    }

    #[test]
    fn sections_reload_keeps_last_valid_layout_and_selection_through_invalid_edits() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sections.json");
        let mut row = session("one", SessionState::Working);
        row.cwd = directory.path().join("work");
        let json = serde_json::to_vec(&serde_json::json!({
            "sections": [{"name": "Projects", "directories": [row.cwd]}]
        }))
        .unwrap();
        let mut app = app_with(vec![row]);
        app.set_view_mode(ViewMode::Directory);
        app.selection = Some(SelectionKey::Session("one".into()));
        app.sections_path = Some(path.clone());
        std::fs::write(&path, &json).unwrap();
        assert!(app.reload_sections());
        assert!(!app.reload_sections());
        assert_eq!(app.section_heading(&app.groups()[0]), Some("Projects"));
        for invalid in ["{", ""] {
            std::fs::write(&path, invalid).unwrap();
            assert!(app.reload_sections());
            assert!(!app.reload_sections());
            assert_eq!(app.section_heading(&app.groups()[0]), Some("Projects"));
            assert!(app.notice.as_ref().unwrap().starts_with("sections config:"));
        }
        std::fs::write(&path, &json).unwrap();
        app.reload_sections();
        assert!(app.notice.is_none());
        assert_eq!(app.selection, Some(SelectionKey::Session("one".into())));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(app.reload_sections());
        assert!(app.sections_read_error.is_some());
        assert!(!app.reload_sections());
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, &json).unwrap();
        assert!(app.reload_sections());
        assert!(app.notice.is_none());
        assert!(app.sections_read_error.is_none());
        std::fs::remove_file(&path).unwrap();
        app.reload_sections();
        assert!(app.section_headings.is_empty());
        assert_eq!(app.selection, Some(SelectionKey::Session("one".into())));
    }

    #[test]
    fn directory_aliases_share_one_label_without_changing_session_paths_or_open_ids() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join("agentview");
        let alias = root.path().join("betteragentview");
        let worktree = root.path().join("agentview-topic");
        let mut existing = session("existing", SessionState::Working);
        existing.cwd = old.clone();
        let mut nested = session("nested", SessionState::Working);
        nested.cwd = old.join(".claude/worktrees/topic");
        let mut separate = session("separate", SessionState::Working);
        separate.cwd = worktree.clone();
        let initial = vec![existing, nested, separate];
        let mut app = app_with(initial.clone());
        app.directory_groups = crate::directory_groups::DirectoryGroups::parse(
            &serde_json::to_vec(&serde_json::json!({"groups":[{
                "path":old,"aliases":[alias],"label":"BetterAgentView"
            }]}))
            .unwrap(),
        )
        .unwrap();
        app.toggle_view();
        assert_eq!(
            app.groups()
                .iter()
                .filter(|g| g.label == "BetterAgentView")
                .count(),
            1
        );
        let mut new = session("new", SessionState::Working);
        new.cwd = alias.join("src");
        let mut sessions = initial;
        sessions.push(new.clone());
        app.replace_snapshot(SessionSnapshot {
            sessions,
            warnings: vec![],
        });

        assert_eq!(
            app.groups().len(),
            2,
            "no alias group and no folded external worktree"
        );
        let group = app
            .groups()
            .iter()
            .find(|g| g.label == "BetterAgentView")
            .unwrap();
        assert_eq!(group.key, format!("cwd:{}", old.display()));
        assert_eq!(group.sessions.len(), 3);
        app.set_sections(
            crate::sections::Sections::parse(
                &serde_json::to_vec(&serde_json::json!({
                    "sections": [{"name": "My software", "directories": [old]}]
                }))
                .unwrap(),
            )
            .unwrap(),
        );
        assert_eq!(app.groups()[0].label, "BetterAgentView");
        assert_eq!(app.section_heading(&app.groups()[0]), Some("My software"));
        assert_eq!(app.groups()[0].sessions.len(), 3);
        for (id, cwd) in [("existing", old), ("new", new.cwd), ("separate", worktree)] {
            app.selection = Some(SelectionKey::Session(id.into()));
            assert_eq!(app.selected_session().unwrap().cwd, cwd);
            assert_eq!(
                app.activate(),
                AppAction::Open {
                    session_id: id.into()
                }
            );
        }
        for view in [ViewMode::Directory, ViewMode::Status] {
            app.set_view_mode(view);
            let captured = crate::dashboard_snapshot::capture(&app);
            let old = captured
                .sessions
                .iter()
                .find(|s| s.id == "existing")
                .unwrap();
            let new = captured.sessions.iter().find(|s| s.id == "new").unwrap();
            assert_eq!(old.directory_label, "BetterAgentView");
            assert_eq!(old.directory_id, new.directory_id);
            assert_ne!(old.directory, new.directory);
        }
    }

    #[test]
    fn claude_worktrees_group_under_the_owning_project() {
        let mut item = session("one", SessionState::Working);
        let (worktree, project) = if cfg!(windows) {
            (r"C:\repo\.claude\worktrees\topic\src", r"C:\repo")
        } else {
            ("/repo/.claude/worktrees/topic/src", "/repo")
        };
        item.cwd = PathBuf::from(worktree);
        let mut app = App::new(SessionSnapshot {
            sessions: vec![item],
            warnings: vec![],
        });
        app.toggle_view();

        assert_eq!(app.groups()[0].label, project);
        assert_eq!(app.groups()[0].key, format!("cwd:{project}"));
    }

    #[test]
    fn needs_input_is_treated_as_running_for_lifecycle_control() {
        let mut item = session("one", SessionState::NeedsInput);
        item.capabilities.insert(Capability::Interrupt);
        let mut app = App::new(SessionSnapshot {
            sessions: vec![item],
            warnings: vec![],
        });

        assert_eq!(
            app.start_confirm(),
            AppAction::Interrupt {
                session_id: "one".into()
            }
        );
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn active_groups_do_not_offer_bulk_deletion() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![session("one", SessionState::Working)],
            warnings: vec![],
        });
        app.selection = Some(SelectionKey::Group("state:Working".into()));

        app.start_confirm();

        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("bulk stop is unavailable; select one running session")
        );
    }

    #[test]
    fn archive_requires_capability_and_an_idle_session() {
        let mut item = session("one", SessionState::Completed);
        item.capabilities.insert(Capability::Archive);
        let mut app = App::new(SessionSnapshot {
            sessions: vec![item],
            warnings: vec![],
        });

        app.start_archive_confirm();

        assert_eq!(
            app.overlay,
            Overlay::Confirm(ConfirmTarget::Archive { id: "one".into() })
        );
        assert_eq!(
            app.activate(),
            AppAction::Archive {
                session_id: "one".into()
            }
        );
    }

    #[test]
    fn read_only_peek_cannot_accept_reply_text() {
        let mut app = App::new(SessionSnapshot {
            sessions: vec![session("one", SessionState::Working)],
            warnings: vec![],
        });
        app.toggle_peek();

        app.push_input('x');

        assert_eq!(app.overlay, Overlay::Peek);
        assert!(app.input.is_empty());
    }

    #[test]
    fn pending_approval_keys_require_the_exact_granted_decision() {
        let mut item = session("one", SessionState::NeedsInput);
        item.capabilities.insert(Capability::Decline);
        let mut app = App::new(SessionSnapshot {
            sessions: vec![item],
            warnings: vec![],
        });
        app.toggle_peek();

        assert_eq!(app.resolve_approval(true), AppAction::None);
        assert_eq!(
            app.resolve_approval(false),
            AppAction::ResolveApproval {
                session_id: "one".into(),
                accept: false,
            }
        );
    }

    #[test]
    fn structured_input_uses_a_distinct_action_from_turn_reply() {
        let mut item = session("one", SessionState::NeedsInput);
        item.capabilities.insert(Capability::Respond);
        let mut app = App::new(SessionSnapshot {
            sessions: vec![item],
            warnings: vec![],
        });
        app.toggle_peek();
        for character in "staging".chars() {
            app.push_input(character);
        }

        assert_eq!(
            app.activate(),
            AppAction::RespondInput {
                session_id: "one".into(),
                answer: "staging".into(),
            }
        );
    }

    fn app_with(items: Vec<AgentSession>) -> App {
        App::new(SessionSnapshot {
            sessions: items,
            warnings: vec![],
        })
    }

    fn grant(item: &mut AgentSession, capabilities: &[Capability]) {
        item.capabilities.extend(capabilities.iter().cloned());
    }

    #[test]
    fn empty_snapshots_have_no_selection_and_navigation_is_a_noop() {
        let mut app = app_with(vec![]);

        app.select_next();
        app.select_previous();

        assert_eq!(app.selection, None);
        assert_eq!(app.activate(), AppAction::None);
    }

    #[test]
    fn reverse_navigation_from_no_selection_wraps_to_the_last_row() {
        let mut app = app_with(vec![
            session("one", SessionState::Working),
            session("two", SessionState::Completed),
        ]);
        app.selection = None;
        app.notice = Some("old notice".into());

        app.select_previous();

        assert_eq!(app.selection, Some(SelectionKey::Session("two".into())));
        assert_eq!(app.notice, None);
    }

    #[test]
    fn status_groups_follow_display_order_and_exclude_filtered_rows() {
        let mut app = app_with(vec![
            session("done", SessionState::Completed),
            session("working", SessionState::Working),
            session("input", SessionState::NeedsInput),
            session("review", SessionState::ReadyForReview),
        ]);

        assert_eq!(
            app.groups()
                .iter()
                .map(|group| group.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Ready for review", "Needs input", "Working", "Idle"]
        );

        app.set_filter("summary working");
        assert_eq!(app.groups().len(), 1);
        assert_eq!(app.groups()[0].sessions, vec![1]);
    }

    #[test]
    fn status_groups_list_background_work_apart_from_live_turns() {
        let mut shell = session("shell", SessionState::Working);
        shell.raw_state = Some("background: shell: cargo test".into());
        let mut unnamed = session("unnamed", SessionState::Working);
        unnamed.raw_state = Some("background work".into());
        let app = app_with(vec![
            session("done", SessionState::TaskDone),
            shell,
            session("working", SessionState::Working),
            unnamed,
        ]);

        let groups = app.groups();
        assert_eq!(
            groups
                .iter()
                .map(|group| (group.label.as_str(), group.sessions.len()))
                .collect::<Vec<_>>(),
            vec![("Working", 1), ("Background", 2), ("Task done", 1)]
        );
    }

    fn spawned(id: &str, state: SessionState, cwd: &str) -> AgentSession {
        let mut item = session(&format!("opencode:host:{id}"), state);
        item.provider = Provider::OpenCode;
        item.cwd = PathBuf::from(cwd);
        item
    }

    #[test]
    fn spawned_sessions_sit_under_their_parent_in_the_same_group() {
        let mut app = app_with(vec![
            spawned("ses_child", SessionState::Completed, "/work"),
            spawned("ses_other", SessionState::Completed, "/work"),
            spawned("ses_parent", SessionState::Completed, "/work"),
            spawned("ses_grandchild", SessionState::Completed, "/work"),
        ]);
        app.set_session_parents(HashMap::from([
            ("ses_child".to_owned(), "ses_parent".to_owned()),
            ("ses_grandchild".to_owned(), "ses_child".to_owned()),
        ]));

        let group = &app.groups()[0];
        let order: Vec<&str> = group
            .sessions
            .iter()
            .map(|index| app.snapshot.sessions[*index].id.as_str())
            .collect();
        assert_eq!(
            order,
            vec![
                "opencode:host:ses_other",
                "opencode:host:ses_parent",
                "opencode:host:ses_child",
                "opencode:host:ses_grandchild",
            ]
        );
        assert_eq!(group.depths, vec![0, 0, 1, 2]);
    }

    #[test]
    fn a_parent_in_another_group_or_folder_leaves_the_child_a_normal_row() {
        let mut app = app_with(vec![
            spawned("ses_parent", SessionState::Working, "/work"),
            spawned("ses_other_state", SessionState::Completed, "/work"),
            spawned("ses_other_folder", SessionState::Working, "/elsewhere"),
        ]);
        app.set_session_parents(HashMap::from([
            ("ses_other_state".to_owned(), "ses_parent".to_owned()),
            ("ses_other_folder".to_owned(), "ses_parent".to_owned()),
        ]));

        assert!(app
            .groups()
            .iter()
            .all(|group| group.depths.iter().all(|depth| *depth == 0)));
    }

    #[test]
    fn spawned_sessions_follow_their_parent_in_the_folder_view_too() {
        let mut app = app_with(vec![
            spawned("ses_child", SessionState::Working, "/work"),
            spawned("ses_parent", SessionState::Completed, "/work"),
        ]);
        app.toggle_view();
        app.set_session_parents(HashMap::from([(
            "ses_child".to_owned(),
            "ses_parent".to_owned(),
        )]));

        let group = &app.groups()[0];
        assert_eq!(group.depths, vec![0, 1]);
        assert_eq!(
            app.snapshot.sessions[group.sessions[1]].id,
            "opencode:host:ses_child"
        );
        // Navigation walks the rows in tree order.
        app.selection = Some(SelectionKey::Session("opencode:host:ses_parent".into()));
        app.select_next();
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("opencode:host:ses_child".into()))
        );
    }

    #[test]
    fn pausing_puts_a_session_into_a_bottom_group_and_unpausing_restores_it() {
        let mut app = app_with(vec![
            session("needs", SessionState::NeedsInput),
            session("working", SessionState::Working),
            session("done", SessionState::Completed),
        ]);
        app.selection = Some(SelectionKey::Session("done".into()));
        assert_eq!(
            app.toggle_pause(),
            AppAction::SetPaused {
                session_id: "done".into(),
                paused: true,
            }
        );
        assert_eq!(app.groups().last().unwrap().label, "Paused");
        assert_eq!(
            app.groups()
                .last()
                .unwrap()
                .sessions
                .iter()
                .map(|index| app.snapshot.sessions[*index].id.as_str())
                .collect::<Vec<_>>(),
            vec!["done"]
        );
        assert!(app.groups()[..app.groups().len() - 1]
            .iter()
            .all(|group| group.label != "Completed"));

        app.selection = Some(SelectionKey::Session("working".into()));
        app.toggle_pause();
        assert_eq!(
            app.groups()
                .last()
                .unwrap()
                .sessions
                .iter()
                .map(|index| app.snapshot.sessions[*index].id.as_str())
                .collect::<Vec<_>>(),
            vec!["working", "done"]
        );

        app.selection = Some(SelectionKey::Session("done".into()));
        assert_eq!(
            app.toggle_pause(),
            AppAction::SetPaused {
                session_id: "done".into(),
                paused: false,
            }
        );
        assert_eq!(
            app.groups()
                .iter()
                .map(|group| group.label.as_str())
                .collect::<Vec<_>>(),
            vec!["Needs input", "Idle", "Paused"]
        );
    }

    #[test]
    fn pausing_a_directory_header_parks_all_its_sessions() {
        let mut other = session("elsewhere", SessionState::NeedsInput);
        other.cwd = PathBuf::from("/other");
        let mut app = app_with(vec![
            session("one", SessionState::NeedsInput),
            session("two", SessionState::Working),
            session("three", SessionState::Completed),
            other,
        ]);
        app.set_view_mode(ViewMode::Directory);
        app.selection = Some(SelectionKey::Group("cwd:/work".into()));

        let AppAction::SetPausedMany { mut session_ids } = app.toggle_pause() else {
            panic!("expected a directory pause");
        };
        session_ids.sort();

        assert_eq!(session_ids, vec!["one", "three", "two"]);
        assert_eq!(app.groups().last().unwrap().label, "Paused");
        assert_eq!(app.groups().last().unwrap().sessions.len(), 3);
        assert!(app.groups().iter().all(|group| group.key != "cwd:/work"));
        assert_eq!(
            app.selection,
            Some(SelectionKey::Session("elsewhere".into()))
        );
    }

    #[test]
    fn pausing_a_status_header_explains_what_to_select() {
        let mut app = app_with(vec![session("one", SessionState::NeedsInput)]);
        app.selection = Some(SelectionKey::Group("state:NeedsInput".into()));

        assert_eq!(app.toggle_pause(), AppAction::None);
        assert_eq!(app.groups().len(), 1);
        assert!(app.paused.is_empty());
    }

    #[test]
    fn the_paused_group_starts_collapsed_and_pausing_moves_on_to_the_next_row() {
        let mut app = app_with(vec![
            session("first", SessionState::NeedsInput),
            session("second", SessionState::NeedsInput),
        ]);
        app.selection = Some(SelectionKey::Session("first".into()));

        app.toggle_pause();

        assert_eq!(app.groups().last().unwrap().label, "Paused");
        assert_eq!(app.selection, Some(SelectionKey::Session("second".into())));
        assert!(!app
            .selectable_keys()
            .contains(&SelectionKey::Session("first".into())));

        app.selection = Some(SelectionKey::Group(PAUSED_GROUP_KEY.into()));
        app.activate();
        assert!(app
            .selectable_keys()
            .contains(&SelectionKey::Session("first".into())));
        app.activate();
        assert!(!app
            .selectable_keys()
            .contains(&SelectionKey::Session("first".into())));
    }

    #[test]
    fn a_paused_group_opened_by_a_jump_folds_shut_when_the_selection_leaves() {
        let mut app = app_with(vec![
            session("first", SessionState::NeedsInput),
            session("second", SessionState::NeedsInput),
        ]);
        app.selection = Some(SelectionKey::Session("first".into()));
        app.toggle_pause();
        assert!(app.collapsed.contains(PAUSED_GROUP_KEY));

        assert!(app.select_and_reveal_session("first"));
        assert!(!app.collapsed.contains(PAUSED_GROUP_KEY));

        app.select_next();
        app.select_next();
        assert!(app.collapsed.contains(PAUSED_GROUP_KEY));
        assert!(!app
            .selectable_keys()
            .contains(&SelectionKey::Session("first".into())));
    }

    #[test]
    fn a_paused_group_opened_by_hand_stays_open() {
        let mut app = app_with(vec![
            session("first", SessionState::NeedsInput),
            session("second", SessionState::NeedsInput),
        ]);
        app.selection = Some(SelectionKey::Session("first".into()));
        app.toggle_pause();
        app.selection = Some(SelectionKey::Group(PAUSED_GROUP_KEY.into()));
        app.activate();
        app.select_next();
        app.select_next();
        app.select_next();

        assert!(!app.collapsed.contains(PAUSED_GROUP_KEY));
    }

    #[test]
    fn unpausing_reveals_the_row_in_a_collapsed_or_paged_group() {
        let mut app = app_with(vec![
            session("done-a", SessionState::Completed),
            session("done-b", SessionState::Completed),
            session("done-c", SessionState::Completed),
        ]);
        app.selection = Some(SelectionKey::Session("done-c".into()));
        app.toggle_pause();
        app.set_session_page_size(1);
        app.collapsed.insert("state:Completed".into());
        app.selection = Some(SelectionKey::Session("done-c".into()));

        app.toggle_pause();

        assert_eq!(app.selection, Some(SelectionKey::Session("done-c".into())));
        assert!(app
            .selectable_keys()
            .contains(&SelectionKey::Session("done-c".into())));
    }

    #[test]
    fn filter_matches_name_cwd_and_provider_and_rejects_unmatched_rows() {
        let mut item = session("agent-name", SessionState::Working);
        item.cwd = PathBuf::from("/projects/special-root");
        let mut app = app_with(vec![item]);

        for needle in ["AGENT-NAME", "SPECIAL-ROOT", "CLAUDE"] {
            app.set_filter(needle);
            assert_eq!(app.groups().len(), 1, "filter {needle}");
        }
        app.set_filter("missing");
        assert!(app.groups().is_empty());
    }

    #[test]
    fn directory_view_groups_and_sorts_project_paths() {
        let mut z = session("z", SessionState::Working);
        z.cwd = PathBuf::from("/zeta");
        let mut a = session("a", SessionState::Completed);
        a.cwd = PathBuf::from("/alpha");
        let mut a_worktree = session("a-worktree", SessionState::NeedsInput);
        a_worktree.cwd = PathBuf::from("/alpha/.claude/worktrees/topic/src");
        let mut app = app_with(vec![z, a, a_worktree]);

        app.toggle_view();

        assert_eq!(
            app.groups()
                .iter()
                .map(|group| (group.key.as_str(), group.sessions.clone()))
                .collect::<Vec<_>>(),
            vec![("cwd:/alpha", vec![1, 2]), ("cwd:/zeta", vec![0])]
        );
    }

    #[test]
    fn new_sessions_start_in_the_directory_selected_in_directory_view() {
        let mut home = session("home", SessionState::Completed);
        home.cwd = PathBuf::from("/home/user");
        let mut project = session("project", SessionState::Working);
        project.cwd = PathBuf::from("/home/user/code/arca");
        let mut app = app_with(vec![home, project]);

        app.start_new_session(None);
        app.input = "status view".into();
        assert!(matches!(
            app.activate(),
            AppAction::Launch { cwd: None, .. }
        ));

        app.toggle_view();
        app.selection = Some(SelectionKey::Group("cwd:/home/user".into()));
        app.start_new_session(None);
        app.input = "selected group".into();
        assert!(matches!(
            app.activate(),
            AppAction::Launch { cwd: Some(cwd), .. } if cwd == PathBuf::from("/home/user")
        ));

        app.selection = Some(SelectionKey::Session("project".into()));
        app.start_new_session(None);
        app.input = "selected session".into();
        assert!(matches!(
            app.activate(),
            AppAction::Launch { cwd: Some(cwd), .. } if cwd == PathBuf::from("/home/user/code/arca")
        ));
    }

    #[test]
    fn scoped_new_sessions_follow_the_selected_directory_header() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let calendar = root.join("calendar");
        let worktree = calendar.join(".claude/worktrees/topic");
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::create_dir_all(root.join("personal-crm")).unwrap();
        for scope in [Scope::All, Scope::Work, Scope::Personal] {
            let mut first = session("first", SessionState::Completed);
            first.cwd = root.join("personal-crm");
            let mut selected = session("calendar", SessionState::Completed);
            selected.cwd = worktree.clone();
            let mut app = app_with(vec![first, selected]);
            app.work_roots = crate::work_view::WorkRoots::new(if scope == Scope::Work {
                vec![root.clone()]
            } else {
                vec![PathBuf::from("/work-only")]
            });
            app.set_view_mode(ViewMode::Directory);
            app.set_scope(scope, None);
            app.selection = Some(SelectionKey::Group(format!("cwd:{}", calendar.display())));

            assert_eq!(
                app.launch_directory(),
                Some(LaunchDirectory::Local(calendar.clone())),
                "scope {scope:?}"
            );
            app.start_new_session(Some('t'));
            assert!(
                matches!(app.activate(), AppAction::Launch { cwd: Some(cwd), .. }
                if cwd == calendar),
                "scope {scope:?}"
            );
        }
    }

    #[test]
    fn cd_starts_the_next_session_in_a_directory_without_sessions() {
        let root = std::env::temp_dir().join(format!("agentview-cd-{}", std::process::id()));
        std::fs::create_dir_all(root.join("fresh")).unwrap();
        let root = root.canonicalize().unwrap();
        let fresh = root.join("fresh");
        let mut app = app_with(vec![session("one", SessionState::Working)]);

        app.start_new_session(None);
        app.input = format!("/cd {}", root.join("missing").display());
        assert!(matches!(app.activate(), AppAction::None));
        assert_eq!(app.launch_directory(), None);

        app.start_new_session(None);
        app.input = format!("/cd {}", root.display());
        app.activate();
        app.start_new_session(None);
        app.input = "/cd fresh".into();
        app.activate();
        assert_eq!(
            app.launch_directory(),
            Some(LaunchDirectory::Local(fresh.clone()))
        );

        app.start_new_session(None);
        app.input = "task".into();
        assert!(matches!(
            app.activate(),
            AppAction::Launch { cwd: Some(cwd), .. } if cwd == fresh
        ));
        assert_eq!(app.launch_directory(), None);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn directory_candidates_list_recent_session_folders_then_home_projects() {
        let home = crate::test_support::tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        for folder in ["Code/zeta", "Code/alpha", "Code/.hidden", "old", "recent"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        let at = |seconds| Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds));
        let mut old = session("old", SessionState::Completed);
        old.cwd = home.join("old");
        old.updated_at = at(10);
        let mut recent = session("recent", SessionState::Working);
        recent.cwd = home.join("recent");
        recent.updated_at = at(20);
        let mut gone = session("gone", SessionState::Working);
        gone.cwd = home.join("deleted");
        gone.updated_at = at(30);
        let mut project = session("project", SessionState::Working);
        project.cwd = home.join("Code/zeta");
        project.updated_at = at(5);

        let candidates = directory_candidates(&[old, recent, gone, project], Some(&home));

        assert_eq!(
            candidates,
            vec![
                home.join("recent"),
                home.join("old"),
                home.join("Code/zeta"),
                home.clone(),
                home.join("Code/alpha"),
            ]
        );
    }

    #[test]
    fn directory_picker_sets_the_folder_and_returns_to_the_draft() {
        let root = crate::test_support::tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let picked = root.join("agentview-picker-target");
        std::fs::create_dir_all(&picked).unwrap();
        let mut item = session("one", SessionState::Working);
        item.cwd = picked.clone();
        let mut app = app_with(vec![item]);

        app.start_new_session(None);
        app.input = "fix the bug".into();
        app.open_directory_picker();
        assert_eq!(app.overlay, Overlay::DirectoryPicker);
        for character in "picker-target".chars() {
            app.push_input(character);
        }
        assert_eq!(
            app.directory_choices(),
            vec![DirectoryChoice {
                label: display_directory(&picked, None),
                path: picked.clone(),
                host: None
            }]
        );
        assert_eq!(app.activate(), AppAction::None);

        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "fix the bug");
        assert_eq!(
            app.launch_directory(),
            Some(LaunchDirectory::Local(picked.clone()))
        );
        assert!(matches!(
            app.activate(),
            AppAction::Launch { cwd: Some(cwd), .. } if cwd == picked
        ));
    }

    #[test]
    fn directory_picker_accepts_a_typed_path_and_escape_goes_back() {
        let root = crate::test_support::tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let typed = root.join("unlisted");
        std::fs::create_dir_all(&typed).unwrap();
        let mut app = app_with(vec![session("one", SessionState::Working)]);

        app.open_directory_picker();
        app.escape();
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(app.launch_directory_override, None);

        app.start_new_session(None);
        app.open_directory_picker();
        app.escape();
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));

        app.overlay = Overlay::None;
        app.open_directory_picker();
        for character in typed.display().to_string().chars() {
            app.push_input(character);
        }
        assert_eq!(
            app.directory_choices()
                .first()
                .map(|choice| choice.path.clone()),
            Some(typed.clone())
        );
        app.activate();
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.launch_directory(), Some(LaunchDirectory::Local(typed)));
    }

    #[test]
    fn directory_picker_creates_a_typed_folder_that_does_not_exist() {
        let root = crate::test_support::tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let created = root.join("digitalization");
        let mut app = app_with(vec![session("one", SessionState::Working)]);

        app.start_new_session(None);
        app.open_directory_picker();
        for character in created.display().to_string().chars() {
            app.push_input(character);
        }
        assert_eq!(
            app.directory_choices().first(),
            Some(&DirectoryChoice {
                label: display_directory(&created, None),
                path: created.clone(),
                host: None,
            })
        );
        assert!(!created.exists());
        app.activate();

        assert!(created.is_dir());
        assert_eq!(
            app.launch_directory(),
            Some(LaunchDirectory::Local(created))
        );
    }

    #[test]
    fn directory_picker_does_not_offer_a_folder_under_a_missing_parent() {
        let root = crate::test_support::tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let typo = root.join("missing").join("digitalization");
        let mut app = app_with(vec![session("one", SessionState::Working)]);

        app.open_directory_picker();
        for character in typo.display().to_string().chars() {
            app.push_input(character);
        }
        assert!(app.directory_choices().is_empty());
        assert_eq!(app.activate(), AppAction::None);
        assert!(!typo.exists());
    }

    #[test]
    fn typed_directories_expand_home_and_ignore_other_users() {
        let home = Path::new("/home/me");
        assert_eq!(
            expand_typed_directory("~", Some(home)),
            Some(PathBuf::from("/home/me"))
        );
        assert_eq!(
            expand_typed_directory("~/Code/app", Some(home)),
            Some(PathBuf::from("/home/me/Code/app"))
        );
        assert_eq!(expand_typed_directory("~other/app", Some(home)), None);
        assert_eq!(expand_typed_directory("app", Some(home)), None);
        assert_eq!(display_directory(Path::new("/home/me"), Some(home)), "~");
        assert_eq!(
            display_directory(Path::new("/home/me/Code/app"), Some(home)),
            "~/Code/app"
        );
    }

    #[test]
    fn activating_a_group_toggles_collapse_both_directions() {
        let mut app = app_with(vec![session("one", SessionState::Working)]);
        app.selection = Some(SelectionKey::Group("state:Working".into()));

        assert_eq!(app.activate(), AppAction::None);
        assert!(app.collapsed.contains("state:Working"));
        assert_eq!(app.activate(), AppAction::None);
        assert!(!app.collapsed.contains("state:Working"));
    }

    #[test]
    fn replacing_snapshot_preserves_valid_selection_but_closes_stale_overlay() {
        let mut app = app_with(vec![
            session("one", SessionState::Working),
            session("two", SessionState::Completed),
        ]);
        app.selection = Some(SelectionKey::Session("two".into()));
        app.overlay = Overlay::Peek;
        app.input = "draft".into();
        app.replace_snapshot(SessionSnapshot {
            sessions: vec![session("two", SessionState::Completed)],
            warnings: vec![],
        });
        assert_eq!(app.selection, Some(SelectionKey::Session("two".into())));
        assert_eq!(app.overlay, Overlay::Peek);
        assert_eq!(app.input, "draft");

        app.replace_snapshot(SessionSnapshot {
            sessions: vec![session("three", SessionState::Working)],
            warnings: vec![],
        });
        assert_eq!(app.selection, Some(SelectionKey::Session("three".into())));
        assert_eq!(app.overlay, Overlay::None);
        assert!(app.input.is_empty());
    }

    #[test]
    fn activate_covers_help_session_and_peek_without_selection() {
        let mut app = app_with(vec![session("one", SessionState::Working)]);
        app.overlay = Overlay::Help;
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.overlay, Overlay::None);

        app.overlay = Overlay::None;
        assert_eq!(
            app.activate(),
            AppAction::Open {
                session_id: "one".into()
            }
        );

        app.overlay = Overlay::Peek;
        app.selection = None;
        assert_eq!(app.activate(), AppAction::None);
    }

    #[test]
    fn enter_opens_every_provider_natively_even_when_inline_actions_exist() {
        for provider in [
            Provider::Claude,
            Provider::Codex,
            Provider::Pi,
            Provider::OpenCode,
            Provider::Cursor,
            Provider::GitHubCopilot,
            Provider::Antigravity,
            Provider::MistralVibe,
            Provider::MuseCode,
            Provider::QwenCode,
            Provider::KimiCode,
            Provider::OhMyPi,
            Provider::Grok,
            Provider::KiloCode,
            Provider::OpenHands,
        ] {
            for inline_capability in [
                Capability::Reply,
                Capability::Approve,
                Capability::Decline,
                Capability::Respond,
            ] {
                let mut item = session("managed", SessionState::Working);
                item.provider = provider.clone();
                item.capabilities = BTreeSet::from([Capability::Inspect, inline_capability]);
                let mut app = app_with(vec![item]);

                assert_eq!(
                    app.activate(),
                    AppAction::Open {
                        session_id: "managed".into()
                    }
                );
                assert_eq!(app.overlay, Overlay::None);
            }
        }

        let mut read_only = session("external", SessionState::Completed);
        read_only.provider = Provider::Pi;
        read_only.capabilities = BTreeSet::from([Capability::Inspect]);
        let mut app = app_with(vec![read_only]);
        assert_eq!(
            app.activate(),
            AppAction::Open {
                session_id: "external".into()
            }
        );
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn migration_picker_excludes_source_and_prefills_an_editable_local_name() {
        let mut item = session("native-id", SessionState::Completed);
        item.name = "review API".into();
        item.provider = Provider::Claude;
        let mut app = app_with(vec![item]);

        app.start_migration();
        assert_eq!(
            app.overlay,
            Overlay::MigrationTargetPicker {
                session_id: "native-id".into()
            }
        );
        assert_eq!(
            app.migration_targets.len(),
            Provider::CODING_HARNESS_COUNT - 1
        );
        assert!(!app.migration_targets.contains(&Provider::Claude));
        assert_eq!(app.migration_targets[0], Provider::Codex);

        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.input, "review API (Codex)");
        assert_eq!(
            app.overlay,
            Overlay::Composer(ComposerMode::MigrationName {
                session_id: "native-id".into(),
                target: Provider::Codex,
            })
        );
        app.input = "review API port".into();
        assert_eq!(
            app.activate(),
            AppAction::Migrate {
                session_id: "native-id".into(),
                target: Provider::Codex,
                name: "review API port".into(),
                cwd: None,
            }
        );
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn move_picks_a_folder_and_keeps_the_harness_and_name() {
        let target = tempfile::tempdir().unwrap();
        let target_path = target.path().canonicalize().unwrap();
        let mut item = session("native-id", SessionState::Completed);
        item.name = "review API".into();
        item.provider = Provider::Claude;
        let mut app = app_with(vec![item]);

        app.start_move();
        assert_eq!(app.overlay, Overlay::DirectoryPicker);
        app.directory_filter = target_path.display().to_string();
        assert_eq!(
            app.activate(),
            AppAction::Migrate {
                session_id: "native-id".into(),
                target: Provider::Claude,
                name: "review API".into(),
                cwd: Some(target_path),
            }
        );
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(app.moving_session, None);
    }

    #[test]
    fn move_refuses_running_sessions() {
        let mut app = app_with(vec![session("native-id", SessionState::Working)]);
        app.start_move();
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("stop the session before moving it")
        );
    }

    #[test]
    fn migration_escape_returns_to_targets_before_closing_and_rejects_terminal() {
        let mut app = app_with(vec![session("source", SessionState::Completed)]);
        app.start_migration();
        app.move_migration_selection(-1);
        assert_eq!(
            app.migration_targets[app.migration_selection],
            Provider::Devin
        );
        app.confirm_migration_target();
        assert!(matches!(
            app.overlay,
            Overlay::Composer(ComposerMode::MigrationName { .. })
        ));
        app.escape();
        assert!(matches!(app.overlay, Overlay::MigrationTargetPicker { .. }));
        assert_eq!(app.migration_selection, Provider::CODING_HARNESS_COUNT - 2);
        app.escape();
        assert_eq!(app.overlay, Overlay::None);

        let mut terminal = session("terminal", SessionState::Completed);
        terminal.provider = Provider::Terminal;
        let mut app = app_with(vec![terminal]);
        app.start_migration();
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("Terminal sessions cannot be migrated")
        );

        let mut docker = session("docker", SessionState::Completed);
        docker.runtime = Runtime::Docker {
            container_id: "exact".into(),
            container_name: "agent".into(),
            image: "image@sha256:exact".into(),
        };
        let mut app = app_with(vec![docker]);
        app.start_migration();
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("session migration currently supports host sessions only")
        );
    }

    #[test]
    fn migration_default_name_is_utf8_safe_and_within_alias_limit() {
        let name = default_migration_name(&"é".repeat(200), "OpenHands");
        assert!(name.is_char_boundary(name.len()));
        assert!(name.len() <= MAX_SESSION_NAME_BYTES);
        assert!(name.ends_with(" (OpenHands)"));
    }

    #[test]
    fn escape_closes_every_overlay_before_it_quits() {
        let overlays = vec![
            Overlay::Help,
            Overlay::Peek,
            Overlay::Composer(ComposerMode::NewSession),
            Overlay::Confirm(ConfirmTarget::Archive { id: "one".into() }),
        ];
        for overlay in overlays {
            let mut app = app_with(vec![session("one", SessionState::Completed)]);
            app.overlay = overlay;
            app.input = "draft".into();
            assert_eq!(app.escape(), AppAction::None);
            assert_eq!(app.overlay, Overlay::None);
            assert!(app.input.is_empty());
            assert!(!app.should_quit);
            assert_eq!(app.escape(), AppAction::Quit);
            assert!(app.should_quit);
        }
    }

    #[test]
    fn toggling_view_resets_view_groups_keeps_shelves_and_reconciles_selection() {
        let mut app = app_with(vec![session("one", SessionState::Working)]);
        app.selection = Some(SelectionKey::Group("state:Working".into()));
        app.collapsed.insert("state:Working".into());
        app.collapsed.remove(PAUSED_GROUP_KEY);

        app.toggle_view();

        assert_eq!(app.view_mode, ViewMode::Directory);
        assert_eq!(
            app.collapsed,
            BTreeSet::from([SCHEDULED_GROUP_KEY.to_owned()])
        );
        assert_eq!(app.selection, Some(SelectionKey::Session("one".into())));
        app.toggle_view();
        assert_eq!(app.view_mode, ViewMode::Status);
    }

    #[test]
    fn directory_view_orders_sessions_by_creation_not_state() {
        let started = |id: &str, state, secs| {
            let mut item = session(id, state);
            item.started_at = Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs));
            item
        };
        let mut app = app_with(vec![
            started("old", SessionState::ReadyForReview, 1),
            started("new", SessionState::Working, 3),
            started("mid", SessionState::Completed, 2),
        ]);
        app.set_view_mode(ViewMode::Directory);
        let order = |app: &App| -> Vec<String> {
            app.group_cache[0]
                .sessions
                .iter()
                .map(|index| app.snapshot.sessions[*index].id.clone())
                .collect()
        };
        assert_eq!(order(&app), ["new", "mid", "old"]);

        let mut snapshot = app.snapshot.clone();
        snapshot.sessions[0].state = SessionState::Working;
        snapshot.sessions[1].state = SessionState::ReadyForReview;
        app.replace_snapshot(snapshot);
        assert_eq!(order(&app), ["new", "mid", "old"]);
    }

    #[test]
    fn moving_a_session_swaps_it_with_its_neighbour_and_keeps_new_ones_on_top() {
        let started = |id: &str, secs| {
            let mut item = session(id, SessionState::Working);
            item.started_at = Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs));
            item
        };
        let mut app = app_with(vec![
            started("old", 1),
            started("new", 3),
            started("mid", 2),
        ]);
        app.set_view_mode(ViewMode::Directory);
        let order = |app: &App| -> Vec<String> {
            app.group_cache[0]
                .sessions
                .iter()
                .map(|index| app.snapshot.sessions[*index].id.clone())
                .collect()
        };
        app.selection = Some(SelectionKey::Session("old".into()));

        let AppAction::SetSortKeys { paused, keys } = app.move_selected_session(-1) else {
            panic!("expected a sort-key action");
        };
        assert!(!paused);
        assert_eq!(keys, [("mid".into(), 1000), ("old".into(), 2000)]);
        assert_eq!(order(&app), ["new", "old", "mid"]);
        app.move_selected_session(-1);
        assert_eq!(order(&app), ["old", "new", "mid"]);
        assert_eq!(app.move_selected_session(-1), AppAction::None);
        assert_eq!(app.selection, Some(SelectionKey::Session("old".into())));

        let mut snapshot = app.snapshot.clone();
        snapshot.sessions.push(started("newest", 4));
        app.replace_snapshot(snapshot);
        assert_eq!(order(&app), ["newest", "old", "new", "mid"]);
    }

    #[test]
    fn moving_sessions_without_start_times_moves_exactly_one_place() {
        let mut app = app_with(vec![
            session("a", SessionState::Working),
            session("b", SessionState::Working),
            session("c", SessionState::Working),
        ]);
        app.set_view_mode(ViewMode::Directory);
        let order = |app: &App| -> Vec<String> {
            app.group_cache[0]
                .sessions
                .iter()
                .map(|index| app.snapshot.sessions[*index].id.clone())
                .collect()
        };
        assert_eq!(order(&app), ["a", "b", "c"]);
        app.selection = Some(SelectionKey::Session("b".into()));
        app.move_selected_session(1);
        assert_eq!(order(&app), ["a", "c", "b"]);
        app.move_selected_session(-1);
        app.move_selected_session(-1);
        assert_eq!(order(&app), ["b", "a", "c"]);
    }

    #[test]
    fn moving_a_paused_session_reorders_the_paused_group() {
        let mut app = app_with(vec![
            session("one", SessionState::Working),
            session("two", SessionState::Working),
        ]);
        app.set_paused(BTreeMap::from([("one".into(), 20), ("two".into(), 10)]));
        app.selection = Some(SelectionKey::Session("two".into()));

        let AppAction::SetSortKeys { paused, keys } = app.move_selected_session(-1) else {
            panic!("expected a sort-key action");
        };
        assert!(paused);
        assert_eq!(keys, [("one".into(), 10), ("two".into(), 20)]);
        assert_eq!(app.groups()[0].label, "Paused");
        assert_eq!(
            app.groups()[0]
                .sessions
                .iter()
                .map(|index| app.snapshot.sessions[*index].id.as_str())
                .collect::<Vec<_>>(),
            ["two", "one"]
        );
    }

    #[test]
    fn moving_an_unpaused_session_in_status_view_explains_where_it_works() {
        let mut app = app_with(vec![
            session("one", SessionState::Working),
            session("two", SessionState::Working),
        ]);
        app.set_view_mode(ViewMode::Status);
        app.selection = Some(SelectionKey::Session("two".into()));
        assert_eq!(app.move_selected_session(-1), AppAction::None);
        assert!(app
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("directory view")));
    }

    #[test]
    fn peek_requires_inspection_and_toggle_close_discards_input() {
        let mut item = session("one", SessionState::Working);
        item.capabilities.clear();
        let mut app = app_with(vec![item]);

        app.toggle_peek();
        assert_eq!(app.overlay, Overlay::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("inspection was not granted"));

        grant(
            &mut app.snapshot.sessions[0],
            &[Capability::Inspect, Capability::Reply],
        );
        app.toggle_peek();
        app.input = "draft".into();
        app.toggle_peek();
        assert_eq!(app.overlay, Overlay::None);
        assert!(app.input.is_empty());
    }

    #[test]
    fn composer_entry_points_seed_the_expected_input() {
        let mut app = app_with(vec![session("one", SessionState::Completed)]);
        app.start_new_session(Some('x'));
        assert_eq!(app.input, "x");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));

        app.filter = "saved".into();
        app.start_filter();
        assert_eq!(app.input, "saved");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::Filter));

        app.input = "leftover".into();
        app.start_rename();
        assert_eq!(app.input, "");
        assert_eq!(
            app.overlay,
            Overlay::Composer(ComposerMode::Rename {
                session_id: "one".into()
            })
        );

        app.selection = None;
        app.overlay = Overlay::None;
        app.start_rename();
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn every_composer_submission_maps_to_its_exact_action() {
        let mut app = app_with(vec![session("one", SessionState::Completed)]);

        app.start_new_session(None);
        app.input = "  build it  ".into();
        assert_eq!(
            app.activate(),
            AppAction::Launch {
                provider: Provider::Claude,
                model: None,
                prompt: "build it".into(),
                cwd: None,
                host: None,
            }
        );

        app.overlay = Overlay::Composer(ComposerMode::Rename {
            session_id: "one".into(),
        });
        app.input = "  new name  ".into();
        assert_eq!(
            app.activate(),
            AppAction::Rename {
                session_id: "one".into(),
                name: "new name".into()
            }
        );

        app.overlay = Overlay::Composer(ComposerMode::Rename {
            session_id: "one".into(),
        });
        app.input = "   ".into();
        assert_eq!(
            app.activate(),
            AppAction::Rename {
                session_id: "one".into(),
                name: String::new()
            }
        );

        app.filter = "old".into();
        app.start_filter();
        app.input = "   ".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app.filter.is_empty());
        assert_eq!(app.overlay, Overlay::None);
    }

    #[test]
    fn empty_non_filter_composer_does_not_submit_or_close() {
        let mut app = app_with(vec![]);
        app.start_new_session(None);
        app.input = "   ".into();

        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "   ");
    }

    #[test]
    fn peek_reply_requires_capability_and_clears_rejected_or_sent_text() {
        let mut app = app_with(vec![session("one", SessionState::Working)]);
        app.toggle_peek();
        app.input = "cannot send".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app.input.is_empty());
        assert!(app.notice.as_deref().unwrap().contains("read-only"));

        grant(&mut app.snapshot.sessions[0], &[Capability::Reply]);
        app.input = "  proceed  ".into();
        assert_eq!(
            app.activate(),
            AppAction::Reply {
                session_id: "one".into(),
                prompt: "proceed".into()
            }
        );
        assert!(app.input.is_empty());
    }

    #[test]
    fn active_and_idle_session_confirmations_mutate_only_with_authority_or_hide_locally() {
        let mut active = session("active", SessionState::ReadyForReview);
        active.capabilities.clear();
        let mut app = app_with(vec![active]);
        assert_eq!(app.start_confirm(), AppAction::None);
        assert_eq!(app.overlay, Overlay::None);
        assert_eq!(app.pending_removal_verb(), Some("hide"));
        assert_eq!(
            app.start_confirm(),
            AppAction::Hide {
                session_ids: vec!["active".into()]
            }
        );
        assert_eq!(app.pending_removal_verb(), None);

        grant(&mut app.snapshot.sessions[0], &[Capability::Interrupt]);
        assert_eq!(
            app.start_confirm(),
            AppAction::Interrupt {
                session_id: "active".into()
            }
        );

        app.snapshot.sessions[0].state = SessionState::Completed;
        app.snapshot.sessions[0].capabilities.clear();
        assert_eq!(app.pending_removal_verb(), Some("hide"));
        assert_eq!(
            app.start_confirm(),
            AppAction::Hide {
                session_ids: vec!["active".into()]
            }
        );
        grant(&mut app.snapshot.sessions[0], &[Capability::Delete]);
        assert_eq!(app.start_confirm(), AppAction::None);
        assert_eq!(app.pending_removal_verb(), Some("delete"));
        assert_eq!(
            app.start_confirm(),
            AppAction::Delete {
                session_ids: vec!["active".into()]
            }
        );
    }

    #[test]
    fn idle_opencode_row_with_stale_interrupt_authority_can_still_be_removed() {
        for state in [SessionState::Completed, SessionState::ReadyForReview] {
            let mut item = session("finished", state);
            item.provider = Provider::OpenCode;
            grant(&mut item, &[Capability::Interrupt]);
            let mut app = app_with(vec![item]);

            assert_eq!(app.start_confirm(), AppAction::None);
            assert_eq!(app.pending_removal_verb(), Some("hide"));
            assert_eq!(
                app.start_confirm(),
                AppAction::Hide {
                    session_ids: vec!["finished".into()]
                }
            );
        }
    }

    #[test]
    fn removal_disarms_when_another_row_is_selected() {
        let mut one = session("one", SessionState::Completed);
        let mut two = session("two", SessionState::Completed);
        grant(&mut one, &[Capability::Delete]);
        grant(&mut two, &[Capability::Delete]);
        let mut app = app_with(vec![one, two]);
        app.selection = Some(SelectionKey::Session("one".into()));

        assert_eq!(app.start_confirm(), AppAction::None);
        app.selection = Some(SelectionKey::Session("two".into()));
        assert_eq!(app.pending_removal_verb(), None);
        assert_eq!(app.start_confirm(), AppAction::None);
        assert_eq!(app.pending_removal_verb(), Some("delete"));

        app.disarm_removal();
        assert_eq!(app.start_confirm(), AppAction::None);
        assert_eq!(
            app.start_confirm(),
            AppAction::Delete {
                session_ids: vec!["two".into()]
            }
        );
    }

    #[test]
    fn completed_group_never_mixes_provider_deletion_with_local_hiding() {
        let mut one = session("one", SessionState::Completed);
        let two = session("two", SessionState::Completed);
        grant(&mut one, &[Capability::Delete]);
        let mut app = app_with(vec![one, two]);
        app.selection = Some(SelectionKey::Group("state:Completed".into()));

        assert_eq!(app.start_confirm(), AppAction::None);
        assert_eq!(app.pending_removal_verb(), Some("hide"));
        assert_eq!(
            app.start_confirm(),
            AppAction::Hide {
                session_ids: vec!["two".into()]
            }
        );

        grant(&mut app.snapshot.sessions[1], &[Capability::Delete]);
        assert_eq!(app.start_confirm(), AppAction::None);
        assert_eq!(app.pending_removal_verb(), Some("delete all"));
        assert_eq!(
            app.start_confirm(),
            AppAction::Delete {
                session_ids: vec!["one".into(), "two".into()]
            }
        );
    }

    #[test]
    fn archive_refuses_active_or_unowned_sessions() {
        let mut item = session("one", SessionState::Working);
        grant(&mut item, &[Capability::Archive]);
        let mut app = app_with(vec![item]);
        app.start_archive_confirm();
        assert!(app.notice.as_deref().unwrap().contains("must be idle"));
        assert_eq!(app.overlay, Overlay::None);

        app.snapshot.sessions[0].state = SessionState::Completed;
        app.snapshot.sessions[0].capabilities.clear();
        app.start_archive_confirm();
        assert!(app.notice.as_deref().unwrap().contains("Archive authority"));
    }

    #[test]
    fn approval_resolution_requires_peek_selection_and_exact_capability() {
        let mut item = session("one", SessionState::NeedsInput);
        grant(&mut item, &[Capability::Approve, Capability::Decline]);
        let mut app = app_with(vec![item]);

        assert_eq!(app.resolve_approval(true), AppAction::None);
        app.toggle_peek();
        assert_eq!(
            app.resolve_approval(true),
            AppAction::ResolveApproval {
                session_id: "one".into(),
                accept: true
            }
        );
        app.selection = None;
        assert_eq!(app.resolve_approval(false), AppAction::None);
    }

    #[test]
    fn input_editing_is_limited_to_composers_and_writable_peek() {
        let mut app = app_with(vec![session("one", SessionState::Working)]);
        app.push_input('x');
        assert!(app.input.is_empty());

        app.start_new_session(None);
        app.push_input('a');
        app.push_input('b');
        app.pop_input();
        assert_eq!(app.input, "a");

        app.overlay = Overlay::Peek;
        app.input.clear();
        grant(&mut app.snapshot.sessions[0], &[Capability::Respond]);
        app.push_input('z');
        assert_eq!(app.input, "z");
    }

    #[test]
    fn details_are_selected_by_exact_session_id() {
        let mut app = app_with(vec![
            session("one", SessionState::Working),
            session("two", SessionState::Completed),
        ]);
        app.set_detail("one".into(), "first transcript".into());
        app.set_detail("two".into(), "second transcript".into());
        assert_eq!(app.selected_detail(), Some("first transcript"));
        app.selection = Some(SelectionKey::Session("two".into()));
        assert_eq!(app.selected_detail(), Some("second transcript"));
        app.selection = Some(SelectionKey::Group("state:Completed".into()));
        assert_eq!(app.selected_detail(), None);
    }

    #[test]
    fn successful_overlay_and_view_transitions_clear_stale_notices() {
        let mut item = session("one", SessionState::Completed);
        grant(
            &mut item,
            &[Capability::Inspect, Capability::Delete, Capability::Archive],
        );
        let mut app = app_with(vec![item]);

        app.notice = Some("stale".into());
        app.toggle_help();
        assert_eq!(app.notice, None);
        app.toggle_help();

        app.notice = Some("stale".into());
        app.toggle_view();
        assert_eq!(app.notice, None);

        app.notice = Some("stale".into());
        app.toggle_peek();
        assert_eq!(app.notice, None);
        app.escape();

        app.notice = Some("stale".into());
        app.start_new_session(None);
        assert_eq!(app.notice, None);
        app.escape();

        app.notice = Some("stale".into());
        app.start_filter();
        assert_eq!(app.notice, None);
        app.escape();

        app.notice = Some("stale".into());
        app.start_rename();
        assert_eq!(app.notice, None);
        app.escape();

        app.notice = Some("stale".into());
        app.start_confirm();
        assert_eq!(app.notice, None);
        app.escape();

        app.notice = Some("stale".into());
        app.start_archive_confirm();
        assert_eq!(app.notice, None);
    }

    #[test]
    fn refused_transition_replaces_stale_notice_with_the_refusal() {
        let mut item = session("one", SessionState::Completed);
        item.capabilities.clear();
        let mut app = app_with(vec![item]);
        app.notice = Some("stale".into());

        app.toggle_peek();

        assert_eq!(app.overlay, Overlay::None);
        assert_ne!(app.notice.as_deref(), Some("stale"));
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("inspection was not granted"));
    }

    #[test]
    fn task_commands_select_provider_model_and_filter_without_launching() {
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
                    provider: Provider::Pi,
                    supports_model: false,
                },
            ],
        );

        app.start_new_session(None);
        app.input = "/harness".into();
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.overlay, Overlay::HarnessPicker);
        assert_eq!(app.escape(), AppAction::None);
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));

        app.start_new_session(None);
        app.input = "/harness pi".into();
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.launch_provider, Provider::Pi);

        app.start_new_session(None);
        app.input = "/model opus".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app.launch_model.is_none());
        assert!(app.notice.as_deref().unwrap().contains("does not expose"));

        app.start_new_session(None);
        app.input = "/provider claude".into();
        app.activate();
        app.start_new_session(None);
        app.input = "/model opus".into();
        app.activate();
        assert_eq!(app.launch_model.as_deref(), Some("opus"));

        app.start_new_session(None);
        app.input = "ship it".into();
        assert_eq!(
            app.activate(),
            AppAction::Launch {
                provider: Provider::Claude,
                model: Some("opus".into()),
                prompt: "ship it".into(),
                cwd: None,
                host: None,
            }
        );

        app.start_new_session(None);
        app.input = "/filter codex".into();
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.filter, "codex");

        app.start_new_session(None);
        app.input = "/help".into();
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.overlay, Overlay::Help);
        assert_eq!(app.notice, None);

        app.start_new_session(None);
        app.input = "/setup copilot".into();
        assert_eq!(
            app.activate(),
            AppAction::SetupProvider {
                provider: Provider::GitHubCopilot
            }
        );

        app.start_new_session(None);
        app.input = "/onboarding".into();
        assert_eq!(app.activate(), AppAction::CopyOnboarding);

        app.start_new_session(None);
        app.input = "/setup shell".into();
        assert_eq!(
            app.activate(),
            AppAction::SetupProvider {
                provider: Provider::Terminal
            }
        );

        for (name, provider) in [
            ("vibe", Provider::MistralVibe),
            ("muse", Provider::MuseCode),
            ("qwen", Provider::QwenCode),
            ("kimi", Provider::KimiCode),
            ("omp", Provider::OhMyPi),
            ("oh-my-pi", Provider::OhMyPi),
            ("grok", Provider::Grok),
            ("kilo", Provider::KiloCode),
            ("openhands", Provider::OpenHands),
        ] {
            app.start_new_session(None);
            app.input = format!("/setup {name}");
            assert_eq!(
                app.activate(),
                AppAction::SetupProvider { provider },
                "setup alias {name} did not resolve"
            );
        }
    }

    #[test]
    fn terminal_shell_command_aliases_model_and_install_rows_are_explicit_actions() {
        let mut app = App::with_launch_targets(
            SessionSnapshot::default(),
            false,
            Provider::Terminal,
            vec![LaunchTarget {
                provider: Provider::Terminal,
                supports_model: true,
            }],
        );

        app.start_new_session(None);
        app.input = "/shell".into();
        assert_eq!(
            app.activate(),
            AppAction::LoadModels {
                provider: Provider::Terminal
            }
        );
        let (shell, install) = if cfg!(windows) {
            ("cmd", "install-shell:nu")
        } else {
            ("bash", "install-shell:fish")
        };
        app.set_available_models(Provider::Terminal, Ok(vec![shell.into(), install.into()]));
        app.model_selection = 2;
        assert_eq!(
            app.activate(),
            AppAction::SetupLaunchOption {
                provider: Provider::Terminal,
                option: install.into(),
            }
        );
        assert_eq!(app.overlay, Overlay::ModelPicker);
        assert_eq!(app.launch_model, None);

        app.model_selection = 1;
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.launch_model.as_deref(), Some(shell));

        app.start_new_session(None);
        app.input = "/model zsh".into();
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.launch_model.as_deref(), Some("zsh"));
    }

    #[test]
    fn shell_command_is_scoped_to_terminal() {
        let mut app = App::new(SessionSnapshot::default());
        app.start_new_session(None);
        app.input = "/shell".into();
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(
            app.notice.as_deref(),
            Some("/shell is available after selecting Terminal")
        );
    }

    #[test]
    fn harness_picker_previews_wraps_confirms_and_preserves_the_draft() {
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
        app.start_new_session(None);
        app.input = "keep this draft".into();
        app.launch_model = Some("opus".into());

        app.open_harness_picker();
        assert_eq!(app.overlay, Overlay::HarnessPicker);
        app.move_harness_selection(-1);
        assert_eq!(app.harness_selection, 2);
        assert_eq!(app.launch_provider, Provider::Claude);
        assert_eq!(app.escape(), AppAction::None);
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "keep this draft");
        assert_eq!(app.launch_model.as_deref(), Some("opus"));

        app.open_harness_picker();
        app.move_harness_selection(1);
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.launch_provider, Provider::Codex);
        assert!(app.launch_model.is_none());
        assert_eq!(app.input, "keep this draft");

        app.open_harness_picker();
        app.choose_harness_number(3);
        assert_eq!(app.launch_provider, Provider::Pi);
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
    }

    #[test]
    fn provider_refresh_does_not_close_the_harness_picker_or_drop_its_draft() {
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
                    provider: Provider::Pi,
                    supports_model: false,
                },
            ],
        );
        app.start_new_session(None);
        app.input = "draft during discovery".into();
        app.open_harness_picker();

        app.replace_snapshot(SessionSnapshot {
            sessions: vec![session("arrived", SessionState::Working)],
            warnings: vec![],
        });

        assert_eq!(app.overlay, Overlay::HarnessPicker);
        assert_eq!(app.input, "draft during discovery");
        assert_eq!(app.selection, Some(SelectionKey::Session("arrived".into())));
    }

    #[test]
    fn task_command_validation_is_local_and_harness_switch_resets_model() {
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
            ],
        );
        app.launch_model = Some("opus".into());
        app.start_new_session(None);
        app.open_harness_picker();
        app.move_harness_selection(1);
        app.activate();
        assert_eq!(app.launch_provider, Provider::Codex);
        assert!(app.launch_model.is_none());

        app.start_new_session(None);
        app.input = "/model invalid model".into();
        app.activate();
        assert!(app.launch_model.is_none());
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("without whitespace"));

        app.start_new_session(None);
        app.input = "/unknown".into();
        app.activate();
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("unknown dashboard command"));
    }

    #[test]
    fn completed_command_requests_toggle_or_explicit_visibility_without_guessing() {
        let mut app = App::with_completed_visibility(SessionSnapshot::default(), false);
        app.start_new_session(None);
        app.input = "/completed".into();
        assert_eq!(
            app.activate(),
            AppAction::SetCompletedVisibility {
                include_completed: true
            }
        );
        assert!(!app.includes_completed);

        app.set_completed_visibility(true);
        assert!(app.includes_completed);
        assert_eq!(app.notice.as_deref(), Some("showing completed sessions"));

        app.start_new_session(None);
        app.input = "/completed hide".into();
        assert_eq!(
            app.activate(),
            AppAction::SetCompletedVisibility {
                include_completed: false
            }
        );

        app.start_new_session(None);
        app.input = "/completed sometimes".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app.notice.as_deref().unwrap().contains("/completed show"));
    }

    #[test]
    fn remote_command_lists_adds_and_removes_ssh_hosts() {
        let mut app = App::new(SessionSnapshot::default());
        app.start_new_session(None);
        app.input = "/remote".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("no remote hosts; add one with /remote add HOST"));

        // A plain App has a frozen list, so changes are refused.
        app.start_new_session(None);
        app.input = "/remote add 177".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("remote hosts are disabled"));

        // An enabled list accepts adds, deduplicates, and persists them.
        let directory = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700))
                .unwrap();
        }
        let registry = directory.path().join("ssh-targets.json");
        app.ssh_targets = crate::adapters::SshTargetList::enabled(Vec::new(), registry.clone());

        app.start_new_session(None);
        app.input = "/remote add 177".into();
        assert_eq!(app.activate(), AppAction::RemoteHostsChanged);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("177 (ssh) added; it appears on the next refresh"));
        assert_eq!(
            crate::adapters::load_ssh_targets_at(&registry)
                .unwrap()
                .hosts,
            ["177".to_owned()].into_iter().collect()
        );

        app.start_new_session(None);
        app.input = "/remote add 177".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("177 (ssh) is already watched"));

        app.start_new_session(None);
        app.input = "/remote".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app.notice.as_deref().unwrap().contains("watching 177"));

        app.start_new_session(None);
        app.input = "/remote remove 177".into();
        assert_eq!(app.activate(), AppAction::RemoteHostsChanged);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("177 (ssh) removed; gone on the next refresh"));
        assert!(crate::adapters::load_ssh_targets_at(&registry)
            .unwrap()
            .hosts
            .is_empty());

        app.start_new_session(None);
        app.input = "/remote remove 177".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("177 is not a watched host"));

        app.start_new_session(None);
        app.input = "/remote update 177".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("use /remote, /remote add HOST"));

        app.start_new_session(None);
        app.input = "/remote add not a host".into();
        assert_eq!(app.activate(), AppAction::None);
        assert!(app
            .notice
            .as_deref()
            .unwrap()
            .contains("SSH target contains unsupported characters"));
    }

    #[test]
    fn capped_claude_defaults_to_sol_without_overriding_an_explicit_pick() {
        use crate::usage::{Usage, Window};

        let mut app = App::new(SessionSnapshot::default());
        app.launch_provider = Provider::OpenCode;
        app.launch_model = Some("anthropic/claude-sonnet-5-5".into());
        let now = crate::usage::now();
        app.usage = vec![
            Usage {
                provider: "claude3",
                login_command: None,
                windows: vec![
                    Window {
                        label: "week",
                        percent: 64.0,
                        resets_at: Some(now + 1000),
                    },
                    Window {
                        label: "5h",
                        percent: 100.0,
                        resets_at: Some(now + 100),
                    },
                ],
            },
            Usage {
                provider: "codex",
                login_command: None,
                windows: vec![Window {
                    label: "week",
                    percent: 3.0,
                    resets_at: Some(now + 1000),
                }],
            },
        ];
        for usage in &app.usage {
            app.usage_history
                .entry(usage.provider.into())
                .or_default()
                .observe(usage, now);
        }
        assert_eq!(app.effective_launch_model(), Some("openai/gpt-6.1-sol"));
        assert!(matches!(
            app.submit_new_session("hello".into(), PastedParts::default()),
            AppAction::Launch { model: Some(model), .. } if model == "openai/gpt-6.1-sol"
        ));
        app.launch_model_picked = true;
        assert_eq!(
            app.effective_launch_model(),
            Some("anthropic/claude-sonnet-5-5")
        );
        app.launch_model_picked = false;
        app.usage[0].windows[1].resets_at = Some(now);
        assert_eq!(
            app.effective_launch_model(),
            Some("anthropic/claude-sonnet-5-5")
        );
    }

    #[test]
    fn model_picker_loads_filters_pages_and_preserves_the_task_draft() {
        let mut app = App::with_launch_targets(
            SessionSnapshot::default(),
            false,
            Provider::Pi,
            vec![LaunchTarget {
                provider: Provider::Pi,
                supports_model: true,
            }],
        );
        app.start_new_session(None);
        app.input = "keep this task draft".into();

        assert_eq!(
            app.open_model_picker(),
            AppAction::LoadModels {
                provider: Provider::Pi
            }
        );
        assert_eq!(app.overlay, Overlay::ModelPicker);
        assert_eq!(app.input, "keep this task draft");
        assert!(app.models_loading);
        assert_eq!(app.model_choices(), vec![None]);

        app.set_available_models(
            Provider::Pi,
            Ok(vec![
                "openai/gpt-5".into(),
                "anthropic/claude-sonnet".into(),
                "openai/gpt-5".into(),
                "invalid model".into(),
            ]),
        );
        assert!(!app.models_loading);
        assert_eq!(
            app.model_choices(),
            vec![None, Some("openai/gpt-5"), Some("anthropic/claude-sonnet")]
        );

        app.push_input('g');
        app.push_input('p');
        app.push_input('t');
        assert_eq!(app.model_choices(), vec![Some("openai/gpt-5")]);
        assert_eq!(app.model_selection, 0);
        app.confirm_model_selection();
        assert_eq!(app.launch_model.as_deref(), Some("openai/gpt-5"));
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "keep this task draft");

        app.open_model_picker();
        assert_eq!(app.model_selection, 1);
        app.move_model_selection(-1);
        assert_eq!(app.model_selection, 0);
        app.move_model_selection(-1);
        assert_eq!(app.model_selection, 2);
        app.move_model_page(-1);
        assert_eq!(app.model_selection, 0);
        assert_eq!(app.escape(), AppAction::None);
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
        assert_eq!(app.input, "keep this task draft");
    }

    fn opencode_app() -> App {
        let mut app = App::with_launch_targets(
            SessionSnapshot::default(),
            true,
            Provider::OpenCode,
            vec![LaunchTarget {
                provider: Provider::OpenCode,
                supports_model: true,
            }],
        );
        app.start_new_session(None);
        app
    }

    #[test]
    fn model_picker_shows_cached_models_at_once_and_keeps_the_selection_across_a_refresh() {
        let mut app = opencode_app();
        app.set_available_models(
            Provider::OpenCode,
            Ok(vec![
                "anthropic/claude-opus-5-5".into(),
                "openai/gpt-6".into(),
            ]),
        );
        assert!(app.available_models.is_empty());

        app.open_model_picker();
        assert!(app.models_loading);
        assert_eq!(
            app.model_choices(),
            vec![
                None,
                Some("anthropic/claude-opus-5-5"),
                Some("openai/gpt-6")
            ]
        );
        app.move_model_selection(2);

        app.set_available_models(
            Provider::OpenCode,
            Ok(vec![
                "anthropic/claude-opus-5-5".into(),
                "groq/llama".into(),
                "openai/gpt-6".into(),
            ]),
        );
        assert!(!app.models_loading);
        assert_eq!(
            app.model_choices()[app.model_selection],
            Some("openai/gpt-6")
        );
    }

    #[test]
    fn a_failed_refresh_keeps_the_cached_models() {
        let mut app = opencode_app();
        app.model_cache
            .insert(Provider::OpenCode, vec!["openai/gpt-6".into()]);
        app.open_model_picker();
        app.set_available_models(Provider::OpenCode, Err("server timed out".into()));
        assert_eq!(app.model_choices(), vec![None, Some("openai/gpt-6")]);
        assert_eq!(app.models_error, None);
        assert!(app
            .notice
            .as_deref()
            .is_some_and(|notice| notice.contains("server timed out")));
    }

    #[test]
    fn opencode_favorites_and_recents_are_pinned_until_the_user_filters() {
        let mut app = opencode_app();
        app.set_opencode_pins(crate::model_catalog::OpenCodePins {
            recent: vec![
                "openai/gpt-6".into(),
                "gone/model".into(),
                "cursor/auto".into(),
            ],
            favorite: vec!["cursor/auto".into()],
        });
        app.launch_model = Some("openai/gpt-6".into());
        app.open_model_picker();
        app.set_available_models(
            Provider::OpenCode,
            Ok(vec![
                "anthropic/claude-opus-5-5".into(),
                "cursor/auto".into(),
                "openai/gpt-6".into(),
            ]),
        );
        assert_eq!(
            app.grouped_model_choices(),
            vec![
                (String::new(), None),
                ("Favorites".into(), Some("cursor/auto")),
                ("Recent · openai".into(), Some("openai/gpt-6")),
                ("anthropic".into(), Some("anthropic/claude-opus-5-5")),
            ]
        );
        assert_eq!(app.model_selection, 2);

        app.push_input('g');
        app.push_input('p');
        app.push_input('t');
        assert_eq!(
            app.grouped_model_choices(),
            vec![("openai".into(), Some("openai/gpt-6"))]
        );
    }

    #[test]
    fn opencode_picker_groups_recents_by_provider_and_orders_like_opencode() {
        use crate::model_catalog::{ModelLabel, ModelLabels};
        let mut app = opencode_app();
        let label = |name: &str, provider: &str, release: &str| ModelLabel {
            name: name.into(),
            provider: provider.into(),
            release: release.into(),
        };
        app.set_model_labels(
            Provider::OpenCode,
            ModelLabels::from([
                (
                    "openai/gpt-6.1-sol".into(),
                    label("GPT-6.1 Sol", "OpenAI", "2026-09-29"),
                ),
                (
                    "openai/gpt-6-astra".into(),
                    label("GPT-6 Astra", "OpenAI", "2026-09-04"),
                ),
                (
                    "cursor/claude-opus-5-5".into(),
                    label("Claude Opus 5.5", "Cursor", ""),
                ),
                (
                    "anthropic/claude-opus-5-5".into(),
                    label("Claude Opus 5.5", "Anthropic", "2026-09-22"),
                ),
                (
                    "anthropic/claude-haiku-5-5".into(),
                    label("Claude Haiku 5.5", "Anthropic", "2026-06-01"),
                ),
                (
                    "anthropic/claude-fable-5-1".into(),
                    label("Claude Fable 5.1", "Anthropic", "2026-09-01"),
                ),
            ]),
        );
        // Most recent first, interleaving vendors, as OpenCode stores them.
        app.set_opencode_pins(crate::model_catalog::OpenCodePins {
            recent: vec![
                "openai/gpt-6.1-sol".into(),
                "cursor/claude-opus-5-5".into(),
                "anthropic/claude-opus-5-5".into(),
                "openai/gpt-6-astra".into(),
            ],
            favorite: Vec::new(),
        });
        app.launch_model = Some("anthropic/claude-opus-5-5".into());
        app.open_model_picker();
        app.set_available_models(
            Provider::OpenCode,
            Ok(vec![
                "anthropic/claude-fable-5-1".into(),
                "anthropic/claude-haiku-5-5".into(),
                "anthropic/claude-opus-5-5".into(),
                "cursor/claude-opus-5-5".into(),
                "openai/gpt-6-astra".into(),
                "openai/gpt-6.1-sol".into(),
            ]),
        );
        assert_eq!(
            app.grouped_model_choices(),
            vec![
                (String::new(), None),
                (
                    "Recent · Anthropic".into(),
                    Some("anthropic/claude-opus-5-5")
                ),
                ("Recent · Cursor".into(), Some("cursor/claude-opus-5-5")),
                ("Recent · OpenAI".into(), Some("openai/gpt-6-astra")),
                ("Recent · OpenAI".into(), Some("openai/gpt-6.1-sol")),
                ("Anthropic".into(), Some("anthropic/claude-fable-5-1")),
                ("Anthropic".into(), Some("anthropic/claude-haiku-5-5")),
            ]
        );
        assert_eq!(app.model_selection, 1);
        assert_eq!(
            app.model_display("cursor/claude-opus-5-5"),
            ("Claude Opus 5.5", "Cursor")
        );

        for character in "opus 5.5".chars() {
            app.push_input(character);
        }
        assert_eq!(
            app.grouped_model_choices(),
            vec![
                ("Anthropic".into(), Some("anthropic/claude-opus-5-5")),
                ("Cursor".into(), Some("cursor/claude-opus-5-5")),
            ]
        );
    }

    #[test]
    fn model_picker_ignores_stale_provider_results_and_surfaces_current_errors() {
        let mut app = App::new(SessionSnapshot::default());
        app.start_new_session(None);
        app.open_model_picker();

        app.set_available_models(Provider::Codex, Ok(vec!["stale".into()]));
        assert!(app.available_models.is_empty());
        assert!(app.models_loading);

        app.set_available_models(Provider::Claude, Err("command timed out".into()));
        assert!(!app.models_loading);
        assert!(app.model_choices().is_empty());
        assert_eq!(app.notice, None);
        assert_eq!(app.models_error.as_deref(), Some("command timed out"));

        app.set_models_auth_available(&Provider::Claude, true);
        assert_eq!(
            app.activate(),
            AppAction::Authenticate {
                provider: Provider::Claude
            }
        );
        app.retry_model_load(&Provider::Claude);
        assert!(app.models_loading);
        assert!(app.models_error.is_none());
    }

    #[test]
    fn launch_authentication_failure_preserves_the_task_and_makes_enter_actionable() {
        let mut app = App::new(SessionSnapshot::default());
        app.require_authentication(
            Provider::GitHubCopilot,
            Some("gpt-5.4".into()),
            "finish the release".into(),
            "GitHub Copilot is not authenticated".into(),
        );

        assert_eq!(app.overlay, Overlay::ModelPicker);
        assert_eq!(app.input, "finish the release");
        assert_eq!(app.launch_model.as_deref(), Some("gpt-5.4"));
        assert_eq!(
            app.activate(),
            AppAction::Authenticate {
                provider: Provider::GitHubCopilot
            }
        );
        assert_eq!(app.input, "finish the release");
    }

    #[test]
    fn exact_model_id_is_an_explicit_fallback_when_catalog_loading_fails() {
        let mut app = App::new(SessionSnapshot::default());
        app.require_authentication(
            Provider::Claude,
            None,
            "investigate the failure".into(),
            "model catalog timed out".into(),
        );
        for character in "gemini-3-pro".chars() {
            app.push_input(character);
        }
        assert!(app.has_valid_custom_model_input());
        assert_eq!(app.activate(), AppAction::None);
        assert_eq!(app.launch_model.as_deref(), Some("gemini-3-pro"));
        assert_eq!(app.input, "investigate the failure");
        assert_eq!(app.overlay, Overlay::Composer(ComposerMode::NewSession));
    }

    #[test]
    fn exact_model_id_is_available_when_provider_has_no_machine_readable_catalog() {
        let mut app = App::with_launch_targets(
            SessionSnapshot::default(),
            false,
            Provider::QwenCode,
            vec![LaunchTarget {
                provider: Provider::QwenCode,
                supports_model: true,
            }],
        );
        app.start_new_session(None);
        app.input = "keep the native task".into();
        assert_eq!(
            app.open_model_picker(),
            AppAction::LoadModels {
                provider: Provider::QwenCode
            }
        );
        app.set_available_models(Provider::QwenCode, Ok(Vec::new()));
        for character in "qwen3-coder-plus".chars() {
            app.push_input(character);
        }

        assert!(app.has_valid_custom_model_input());
        app.confirm_model_selection();
        assert_eq!(app.launch_model.as_deref(), Some("qwen3-coder-plus"));
        assert_eq!(app.input, "keep the native task");
    }

    #[test]
    fn antigravity_catalog_failure_keeps_enter_on_native_recovery() {
        let mut app = App::new(SessionSnapshot::default());
        app.require_authentication(
            Provider::Antigravity,
            None,
            "investigate the failure".into(),
            "agy models timed out".into(),
        );
        for character in "gemini".chars() {
            app.push_input(character);
        }

        assert!(!app.has_valid_custom_model_input());
        assert_eq!(
            app.activate(),
            AppAction::Authenticate {
                provider: Provider::Antigravity
            }
        );
        assert_eq!(app.input, "investigate the failure");
        assert_eq!(app.launch_model, None);
    }
}
