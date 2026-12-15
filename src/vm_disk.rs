//! Host disk used by local Cua sandboxes: what each one actually holds on
//! disk (allocated blocks, not the apparent size of sparse images), what is
//! shared between them, how fast it grows, and the few cleanups that are
//! safe. All disk work runs on [VmDiskWatcher]'s thread, never the dashboard
//! loop or the renderer.
//!
//! Where Cua keeps a sandbox (cua-vmm, cua-disk and cua-sandbox-core):
//! - QEMU VM: ~/.cua/vmm/qemu/<name>/ (disk.qcow2 overlay, efivars, bulk.img,
//!   logs). The overlay's qcow2 backing file is a shared warm-start base in
//!   ~/.cua/vmm/qemu/_golden/<key>/, itself backed by ~/.cua/images/disks/.
//!   A qemu checkpoint or base is a sibling directory whose state.json kind
//!   is "checkpoint" or "base".
//! - Lume VM: ~/.lume/<name>/disk.img (an APFS clone of its base, so most of
//!   its blocks can be shared) plus ~/.cua/vmm/lume/<name>/ (network, logs).
//!   ~/.cua/vmm/lume/owned/<name>.json records what Cua created.
//! - gVisor container: its writable layer lives inside the one Linux runtime
//!   disk (~/.cua/runtimes/linux/vm/_lima/_disks/colima-cua/datadisk) that
//!   every container shares; its size comes from the runtime's Docker API.
//! - Records: ~/.cua/sandboxes/<name>.json; checkpoint records in
//!   ~/.cua/sandboxes/.checkpoints/.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const DAY: u64 = 86_400;
const WEEK: u64 = 7 * DAY;
const GIB: u64 = 1 << 30;
const MIB: u64 = 1 << 20;
/// How long the dashboard waits after starting before the first scan, so
/// startup never competes with it.
const FIRST_SCAN_DELAY: Duration = Duration::from_secs(20);
const SCAN_INTERVAL: Duration = Duration::from_secs(10 * 60);
/// Cua's own cache dry run takes a couple of seconds; once an hour is plenty.
const PRUNE_PREVIEW_INTERVAL: u64 = 3600;
const SAMPLE_INTERVAL: u64 = 3600;
const SAMPLE_RETENTION: u64 = 8 * DAY;
/// Never offered for cleanup in any form: these hold signed-in profiles.
pub const PROTECTED_NAMES: &[&str] = &["profile-proof-pb9z"];
/// A name that suggests a signed-in browser profile lives inside.
const PROFILE_HINTS: &[&str] = &["profile", "persistent", "login", "signed-in", "chrome"];
const ORPHAN_MIN_IDLE: u64 = 7 * DAY;
const UNUSED_STOPPED_AFTER: u64 = 14 * DAY;
const ACTIVE_LOG_TRUNCATE_AT: u64 = 64 * MIB;
const VM_LOGS_MIN: u64 = MIB;

#[derive(Clone, Debug)]
pub struct Paths {
    pub cua_home: PathBuf,
    pub lume_home: PathBuf,
    pub ledger: PathBuf,
    pub docker_socket: PathBuf,
    /// Growth samples; None keeps no history (tests, fixtures).
    pub samples: Option<PathBuf>,
}

impl Paths {
    pub fn for_home(home: &Path) -> Self {
        let cua_home = home.join(".cua");
        Self {
            docker_socket: cua_home.join("runtimes/linux/vm/cua/docker.sock"),
            cua_home,
            lume_home: home.join(".lume"),
            ledger: home.join(".cubicle/ledger.json"),
            samples: None,
        }
    }

    /// The user's real locations. CUA_HOME moves Cua's home as it does for
    /// the cua CLI.
    pub fn from_env() -> Option<Self> {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        let mut paths = Self::for_home(&home);
        if let Some(cua_home) = std::env::var_os("CUA_HOME").filter(|value| !value.is_empty()) {
            paths.cua_home = PathBuf::from(cua_home);
            paths.docker_socket = paths.cua_home.join("runtimes/linux/vm/cua/docker.sock");
        }
        let state = crate::fs_util::xdg_home("XDG_STATE_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".local/state"));
        paths.samples = Some(state.join("agentview/vm-disk/samples.jsonl"));
        Some(paths)
    }
}

/// Bytes of one file or tree. allocated counts blocks on disk (du), private
/// the part not shared with an APFS clone. apparent is the logical length,
/// which overstates sparse disk images.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    pub apparent: u64,
    pub allocated: u64,
    pub private: u64,
}

impl Measured {
    pub fn shared(&self) -> u64 {
        self.allocated.saturating_sub(self.private)
    }

    fn add(&mut self, other: Measured) {
        self.apparent += other.apparent;
        self.allocated += other.allocated;
        self.private += other.private;
    }
}

/// Allocated and apparent bytes; private equals allocated (no clone check).
pub fn measure_file(path: &Path) -> Option<(Measured, std::fs::Metadata)> {
    let metadata = std::fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() {
        return Some((Measured::default(), metadata));
    }
    let allocated = allocated_bytes(&metadata);
    Some((
        Measured {
            apparent: metadata.len(),
            allocated,
            private: allocated,
        },
        metadata,
    ))
}

#[derive(Clone, Copy, Debug)]
struct PrivateEntry {
    identity: (u64, u64, u64, i64),
    allocated: u64,
    private: u64,
    at: u64,
}

/// APFS answers ATTR_CMNEXT_PRIVATESIZE by walking a file's extents: seconds
/// for a large fragmented VM disk. Unchanged files reuse the last answer, and
/// a changing file is asked again at most hourly, estimated in between.
static PRIVATE_CACHE: std::sync::Mutex<Option<HashMap<PathBuf, PrivateEntry>>> =
    std::sync::Mutex::new(None);
const PRIVATE_RECHECK: u64 = 3600;

#[cfg(unix)]
fn change_identity(metadata: &std::fs::Metadata) -> (u64, u64, u64, i64) {
    use std::os::unix::fs::MetadataExt;
    (
        metadata.ino(),
        metadata.len(),
        metadata.blocks(),
        metadata.mtime(),
    )
}

#[cfg(not(unix))]
fn change_identity(metadata: &std::fs::Metadata) -> (u64, u64, u64, i64) {
    (
        0,
        metadata.len(),
        0,
        modified_secs(metadata).unwrap_or(0) as i64,
    )
}

/// Like measure_file, plus the blocks this file shares with APFS clones.
pub fn measure_file_private(path: &Path, now: u64) -> Option<(Measured, std::fs::Metadata)> {
    let (mut measured, metadata) = measure_file(path)?;
    if !metadata.is_file() || measured.allocated == 0 {
        return Some((measured, metadata));
    }
    let identity = change_identity(&metadata);
    let allocated = measured.allocated;
    let mut cache = PRIVATE_CACHE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    let private = match cache.get(path) {
        Some(entry) if entry.identity == identity => entry.private,
        Some(entry)
            if entry.identity.0 == identity.0 && now.saturating_sub(entry.at) < PRIVATE_RECHECK =>
        {
            // New blocks a running VM writes are its own.
            (entry.private as i64 + allocated as i64 - entry.allocated as i64).max(0) as u64
        }
        _ => {
            let private = private_bytes(path).unwrap_or(allocated);
            cache.insert(
                path.to_path_buf(),
                PrivateEntry {
                    identity,
                    allocated,
                    private,
                    at: now,
                },
            );
            private
        }
    };
    measured.private = private.min(allocated);
    Some((measured, metadata))
}

#[cfg(unix)]
fn allocated_bytes(metadata: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    metadata.blocks() * 512
}

#[cfg(not(unix))]
fn allocated_bytes(metadata: &std::fs::Metadata) -> u64 {
    metadata.len()
}

#[cfg(unix)]
fn file_identity(metadata: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    (metadata.nlink() > 1).then(|| (metadata.dev(), metadata.ino()))
}

#[cfg(not(unix))]
fn file_identity(_: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// APFS's count of the blocks only this file holds (ATTR_CMNEXT_PRIVATESIZE).
/// None where the volume cannot tell, which then counts the file as private.
#[cfg(target_os = "macos")]
pub fn private_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut list: libc::attrlist = unsafe { std::mem::zeroed() };
    list.bitmapcount = libc::ATTR_BIT_MAP_COUNT;
    list.forkattr = libc::ATTR_CMNEXT_PRIVATESIZE;
    #[repr(C, packed(4))]
    struct Buffer {
        length: u32,
        private: i64,
    }
    let mut buffer = Buffer {
        length: 0,
        private: 0,
    };
    let result = unsafe {
        libc::getattrlist(
            c_path.as_ptr(),
            (&mut list as *mut libc::attrlist).cast(),
            (&mut buffer as *mut Buffer).cast(),
            std::mem::size_of::<Buffer>(),
            libc::FSOPT_NOFOLLOW | libc::FSOPT_ATTR_CMN_EXTENDED,
        )
    };
    let length = buffer.length;
    let private = buffer.private;
    (result == 0 && length as usize >= std::mem::size_of::<Buffer>() && private >= 0)
        .then_some(private as u64)
}

#[cfg(not(target_os = "macos"))]
pub fn private_bytes(_: &Path) -> Option<u64> {
    None
}

/// A tree's bytes with every hard-linked file counted once. Bounded: Cua's
/// sandbox directories hold a few dozen files.
fn measure_tree(root: &Path, seen: &mut HashSet<(u64, u64)>) -> (Measured, Option<u64>) {
    let mut total = Measured::default();
    let mut newest = None;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    let mut visited = 0usize;
    while let Some((path, depth)) = stack.pop() {
        visited += 1;
        if visited > 20_000 {
            break;
        }
        let Some((measured, metadata)) = measure_file(&path) else {
            continue;
        };
        newest = newest.max(modified_secs(&metadata));
        if metadata.is_dir() {
            if depth < 6 {
                if let Ok(entries) = std::fs::read_dir(&path) {
                    stack.extend(entries.flatten().map(|entry| (entry.path(), depth + 1)));
                }
            }
            continue;
        }
        if let Some(identity) = file_identity(&metadata) {
            if !seen.insert(identity) {
                continue;
            }
        }
        total.add(measured);
    }
    (total, newest)
}

fn modified_secs(metadata: &std::fs::Metadata) -> Option<u64> {
    metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}

/// Backing file named in a qcow2 header, resolved against the image's folder.
pub fn qcow2_backing(path: &Path) -> Option<PathBuf> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut header = [0u8; 20];
    file.read_exact(&mut header).ok()?;
    if &header[..4] != b"QFI\xfb" {
        return None;
    }
    let offset = u64::from_be_bytes(header[8..16].try_into().ok()?);
    let length = u32::from_be_bytes(header[16..20].try_into().ok()?) as usize;
    if offset == 0 || length == 0 || length > 4096 {
        return None;
    }
    use std::io::Seek;
    file.seek(std::io::SeekFrom::Start(offset)).ok()?;
    let mut name = vec![0u8; length];
    file.read_exact(&mut name).ok()?;
    let name = PathBuf::from(String::from_utf8(name).ok()?);
    Some(if name.is_absolute() {
        name
    } else {
        path.parent()?.join(name)
    })
}

/// The whole backing chain below an overlay, nearest first.
pub fn qcow2_chain(path: &Path) -> Vec<PathBuf> {
    let mut chain = Vec::new();
    let mut current = path.to_path_buf();
    while let Some(backing) = qcow2_backing(&current) {
        if chain.contains(&backing) || chain.len() >= 8 {
            break;
        }
        chain.push(backing.clone());
        current = backing;
    }
    chain
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Clone, Debug, Default, Deserialize)]
struct StopReason {
    exit_code: Option<i64>,
    #[serde(default)]
    out_of_memory: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct SandboxRecord {
    #[serde(default)]
    name: String,
    #[serde(default)]
    runtime_type: String,
    #[serde(default)]
    status: String,
    stop_reason: Option<StopReason>,
    container_id: Option<String>,
    disk_path: Option<String>,
    bulk: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct QemuState {
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    disk: Option<PathBuf>,
    pid: Option<i64>,
    #[serde(default)]
    pinned: bool,
    ram_file: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct LumeOwned {
    #[serde(default)]
    name: String,
    #[serde(default)]
    kind: String,
    source: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct CheckpointRecord {
    #[serde(default)]
    name: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    runtime_type: String,
    created_at: Option<String>,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    release_with_forks: bool,
    #[serde(default)]
    holders: BTreeSet<String>,
}

/// One computer in Cubicle's ownership ledger (~/.cubicle/ledger.json).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct LedgerComputer {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub cua_id: String,
    #[serde(default)]
    pub owner: Option<String>,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub profiles: Vec<serde_json::Value>,
    #[serde(default)]
    pub disk_paths: Vec<PathBuf>,
}

impl LedgerComputer {
    fn matches(&self, name: &str) -> bool {
        let local = format!("local:{name}");
        [self.cua_id.as_str(), self.id.as_str()]
            .iter()
            .any(|id| *id == name || *id == local)
    }

    fn profile_labels(&self) -> Vec<String> {
        self.profiles
            .iter()
            .filter_map(|profile| match profile {
                serde_json::Value::String(label) => Some(label.clone()),
                serde_json::Value::Object(fields) => ["label", "name", "id"]
                    .iter()
                    .find_map(|key| fields.get(*key).and_then(|value| value.as_str()))
                    .map(str::to_owned),
                _ => None,
            })
            .collect()
    }
}

#[derive(Debug, Default, Deserialize)]
struct Ledger {
    #[serde(default)]
    computers: Vec<LedgerComputer>,
}

pub fn read_ledger(path: &Path) -> Vec<LedgerComputer> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Ledger>(&bytes).ok())
        .map(|ledger| ledger.computers)
        .unwrap_or_default()
}

/// A container in the shared Linux runtime, as its Docker API reports it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContainerInfo {
    pub id: String,
    pub name: String,
    pub state: String,
    pub image: String,
    /// Bytes of its writable layer inside the runtime disk.
    pub size_rw: Option<u64>,
    pub finished_at: Option<u64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImageInfo {
    pub id: String,
    pub size: u64,
}

pub trait ContainerSource {
    fn containers(&self) -> Result<Vec<ContainerInfo>, String>;
    fn images(&self) -> Result<Vec<ImageInfo>, String>;
}

/// No Linux runtime (tests, or the runtime is stopped).
pub struct NoContainers;

impl ContainerSource for NoContainers {
    fn containers(&self) -> Result<Vec<ContainerInfo>, String> {
        Ok(Vec::new())
    }
    fn images(&self) -> Result<Vec<ImageInfo>, String> {
        Ok(Vec::new())
    }
}

/// Read-only GETs against the runtime's Docker socket.
pub struct DockerSocket(pub PathBuf);

#[cfg(unix)]
impl DockerSocket {
    fn get(&self, path: &str) -> Result<serde_json::Value, String> {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        let mut stream = UnixStream::connect(&self.0).map_err(|error| error.to_string())?;
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .map_err(|error| error.to_string())?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|error| error.to_string())?;
        // HTTP/1.0 keeps the reply unchunked and closes the connection.
        write!(stream, "GET {path} HTTP/1.0\r\nHost: docker\r\n\r\n")
            .map_err(|error| error.to_string())?;
        let mut reply = Vec::new();
        stream
            .take(64 * MIB)
            .read_to_end(&mut reply)
            .map_err(|error| error.to_string())?;
        let split = reply
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .ok_or("malformed Docker reply")?;
        serde_json::from_slice(&reply[split + 4..]).map_err(|error| error.to_string())
    }
}

#[cfg(unix)]
impl ContainerSource for DockerSocket {
    fn containers(&self) -> Result<Vec<ContainerInfo>, String> {
        if !self.0.exists() {
            return Ok(Vec::new());
        }
        let listed = self.get("/containers/json?all=1")?;
        let mut containers = Vec::new();
        for entry in listed.as_array().into_iter().flatten() {
            let id = entry["Id"].as_str().unwrap_or_default().to_owned();
            let name = entry["Names"][0]
                .as_str()
                .unwrap_or_default()
                .trim_start_matches('/')
                .to_owned();
            let mut info = ContainerInfo {
                state: entry["State"].as_str().unwrap_or_default().to_owned(),
                image: entry["Image"].as_str().unwrap_or_default().to_owned(),
                id: id.clone(),
                name,
                ..ContainerInfo::default()
            };
            // One container at a time: a broken one fails alone instead of
            // failing the whole list, as size=1 on the list does.
            match self.get(&format!("/containers/{id}/json?size=1")) {
                Ok(detail) if detail.get("message").is_some() => {
                    info.error = detail["message"].as_str().map(str::to_owned);
                }
                Ok(detail) => {
                    info.size_rw = detail["SizeRw"].as_u64();
                    info.finished_at = detail["State"]["FinishedAt"]
                        .as_str()
                        .and_then(parse_rfc3339);
                }
                Err(error) => info.error = Some(error),
            }
            containers.push(info);
        }
        Ok(containers)
    }

    fn images(&self) -> Result<Vec<ImageInfo>, String> {
        if !self.0.exists() {
            return Ok(Vec::new());
        }
        Ok(self
            .get("/images/json")?
            .as_array()
            .into_iter()
            .flatten()
            .map(|image| ImageInfo {
                id: image["Id"].as_str().unwrap_or_default().to_owned(),
                size: image["Size"].as_u64().unwrap_or(0),
            })
            .collect())
    }
}

#[cfg(not(unix))]
impl ContainerSource for DockerSocket {
    fn containers(&self) -> Result<Vec<ContainerInfo>, String> {
        Ok(Vec::new())
    }
    fn images(&self) -> Result<Vec<ImageInfo>, String> {
        Ok(Vec::new())
    }
}

/// Seconds since the epoch for "2026-12-04T00:20:23.636Z"; None for Docker's
/// zero time (never finished).
pub fn parse_rfc3339(text: &str) -> Option<u64> {
    if text.len() < 19 {
        return None;
    }
    let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if year < 1971 {
        return None;
    }
    // Days from civil (Howard Hinnant).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let mut seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    let rest = text.get(19..).unwrap_or("");
    let zone = rest.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    if let Some(sign) = zone.chars().next().filter(|c| *c == '+' || *c == '-') {
        let hours = zone
            .get(1..3)
            .and_then(|h| h.parse::<i64>().ok())
            .unwrap_or(0);
        let minutes = zone
            .get(4..6)
            .and_then(|m| m.parse::<i64>().ok())
            .unwrap_or(0);
        let offset = hours * 3600 + minutes * 60;
        seconds -= if sign == '+' { offset } else { -offset };
    }
    u64::try_from(seconds).ok()
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Breakdown {
    pub disk: u64,
    pub checkpoints: u64,
    pub logs: u64,
    pub other: u64,
}

impl Breakdown {
    pub fn total(&self) -> u64 {
        self.disk + self.checkpoints + self.logs + self.other
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Part {
    Disk,
    Checkpoint,
    Log,
    Other,
}

fn classify(name: &str, under_checkpoints: bool) -> Part {
    let lower = name.to_ascii_lowercase();
    if under_checkpoints
        || lower.ends_with(".mig")
        || lower == "mem.ram"
        || lower.starts_with("checkpoint")
        || lower.starts_with("snapshot")
    {
        Part::Checkpoint
    } else if is_log_name(&lower) {
        Part::Log
    } else if lower.ends_with(".qcow2") && !lower.starts_with("efivars")
        || lower.ends_with(".img")
        || lower.ends_with(".raw")
        || lower == "disk"
        || lower == "datadisk"
    {
        Part::Disk
    } else {
        Part::Other
    }
}

fn is_log_name(lower: &str) -> bool {
    lower.ends_with(".log") || is_rotated_log(lower) || lower == "network-events.jsonl"
}

fn is_rotated_log(lower: &str) -> bool {
    match lower.rsplit_once('.') {
        Some((stem, suffix)) => {
            !suffix.is_empty()
                && suffix.bytes().all(|byte| byte.is_ascii_digit())
                && stem.ends_with(".log")
        }
        None => false,
    }
}

/// A sandbox's own files, measured and classified.
#[derive(Clone, Debug, Default)]
struct OwnFiles {
    measured: Measured,
    breakdown: Breakdown,
    newest: Option<u64>,
}

fn collect_own(roots: &[PathBuf], seen: &mut HashSet<(u64, u64)>, now: u64) -> OwnFiles {
    let mut own = OwnFiles::default();
    for root in roots {
        let mut stack = vec![(root.clone(), 0usize, false)];
        while let Some((path, depth, under_checkpoints)) = stack.pop() {
            let Some((measured, metadata)) = measure_file_private(&path, now) else {
                continue;
            };
            own.newest = own.newest.max(modified_secs(&metadata));
            let name = file_name(&path);
            if metadata.is_dir() {
                let checkpoints = under_checkpoints
                    || name == ".checkpoints"
                    || name == "snapshots"
                    || name == "checkpoints";
                if depth < 5 {
                    if let Ok(entries) = std::fs::read_dir(&path) {
                        stack.extend(
                            entries
                                .flatten()
                                .map(|entry| (entry.path(), depth + 1, checkpoints)),
                        );
                    }
                }
                continue;
            }
            if let Some(identity) = file_identity(&metadata) {
                if !seen.insert(identity) {
                    continue;
                }
            }
            let bytes = measured.private;
            match classify(&name, under_checkpoints) {
                Part::Disk => own.breakdown.disk += bytes,
                Part::Checkpoint => own.breakdown.checkpoints += bytes,
                Part::Log => own.breakdown.logs += bytes,
                Part::Other => own.breakdown.other += bytes,
            }
            own.measured.add(measured);
        }
    }
    own
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct VmEntry {
    /// "local:<name>", as cua sandbox list shows it.
    pub id: String,
    pub name: String,
    /// qemu, lume, gvisor, ...
    pub runtime: String,
    pub running: bool,
    /// running, stopped, stopped (out of memory), ...
    pub status: String,
    /// Allocated bytes only this sandbox holds on the host.
    pub host_bytes: u64,
    /// Its writable layer inside the shared Linux runtime disk (containers).
    pub runtime_disk_bytes: Option<u64>,
    pub breakdown: Breakdown,
    /// Blocks its files share with APFS clones (counted once, under shared).
    pub clone_shared_bytes: u64,
    pub apparent_bytes: u64,
    /// The shared base it starts from, if any.
    pub base: Option<String>,
    pub last_used: Option<u64>,
    pub owner: Option<String>,
    pub profiles: Vec<String>,
    /// Why no cleanup ever touches it.
    pub protected: Option<String>,
    pub note: Option<String>,
    pub paths: Vec<PathBuf>,
    pub growth_day: Option<i64>,
    pub growth_week: Option<i64>,
}

impl VmEntry {
    /// What it costs the host: own blocks, or its share inside the runtime disk.
    pub fn attributed(&self) -> u64 {
        self.host_bytes + self.runtime_disk_bytes.unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct SharedEntry {
    pub label: String,
    pub kind: String,
    pub bytes: u64,
    pub used_by: Vec<String>,
    pub path: PathBuf,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Orphan {
    pub path: PathBuf,
    pub bytes: u64,
    pub kind: String,
    pub last_modified: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Warning {
    pub key: String,
    pub text: String,
    /// Worth a one-line dashboard notice, not just a line in the view.
    pub urgent: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanupAction {
    RemoveFiles,
    TruncateFiles,
    RemoveDirectories,
    /// Runs the cua CLI with these arguments.
    Cua(Vec<String>),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CleanupItem {
    pub path: PathBuf,
    pub bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CleanupCandidate {
    pub id: String,
    pub title: String,
    pub action: CleanupAction,
    pub items: Vec<CleanupItem>,
    pub bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Report {
    pub scanned_at: u64,
    pub scan_ms: u64,
    pub host_free: Option<u64>,
    pub host_total: Option<u64>,
    /// Every byte below counted once: own, shared, logs and orphans.
    pub total_bytes: u64,
    pub vms: Vec<VmEntry>,
    pub shared: Vec<SharedEntry>,
    pub logs_bytes: u64,
    pub orphans: Vec<Orphan>,
    pub warnings: Vec<Warning>,
    pub cleanup: Vec<CleanupCandidate>,
    pub growth_day: Option<i64>,
    pub growth_week: Option<i64>,
    /// Age of the oldest sample growth is measured against.
    pub history_secs: u64,
    pub notes: Vec<String>,
}

/// Cua's own dry run of "cua cache prune --all": what it would remove.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PrunePreview {
    pub freed: u64,
    pub items: Vec<CleanupItem>,
}

pub fn parse_prune_preview(json: &serde_json::Value) -> PrunePreview {
    let gc = json.get("gc").unwrap_or(json);
    let mut items = Vec::new();
    for removed in gc["removed"].as_array().into_iter().flatten() {
        let path = ["location", "path", "name"]
            .iter()
            .find_map(|key| removed.get(*key).and_then(|value| value.as_str()))
            .unwrap_or("?");
        items.push(CleanupItem {
            path: PathBuf::from(path),
            bytes: removed["bytes"].as_u64().unwrap_or(0),
        });
    }
    let freed = gc["freed"]
        .as_u64()
        .unwrap_or_else(|| items.iter().map(|item| item.bytes).sum());
    PrunePreview { freed, items }
}

/// Everything a cleanup must never touch, rebuilt from a fresh scan right
/// before acting.
#[derive(Clone, Debug, Default)]
pub struct Guard {
    roots: Vec<PathBuf>,
    /// Disk images, overlays and bases of every known sandbox, and every
    /// ledger disk path.
    protected_files: HashSet<PathBuf>,
    /// Folders of protected sandboxes, bases in use and ledger paths.
    protected_dirs: Vec<PathBuf>,
}

impl Guard {
    pub fn check(&self, path: &Path, action: &CleanupAction) -> Result<(), String> {
        let path = canonical(path);
        if !self
            .roots
            .iter()
            .any(|root| path.starts_with(root) && path != *root)
        {
            return Err(format!("{} is outside Cua's folders", path.display()));
        }
        if self.protected_files.contains(&path) {
            return Err(format!("{} is a sandbox disk", path.display()));
        }
        for dir in &self.protected_dirs {
            let inside = path.starts_with(dir);
            let holds = dir.starts_with(&path);
            match action {
                CleanupAction::RemoveDirectories if inside || holds => {
                    return Err(format!("{} holds a protected sandbox", path.display()))
                }
                CleanupAction::RemoveFiles | CleanupAction::TruncateFiles if inside => {
                    return Err(format!("{} belongs to a protected sandbox", path.display()))
                }
                _ => {}
            }
        }
        if let CleanupAction::RemoveDirectories = action {
            for file in &self.protected_files {
                if file.starts_with(&path) {
                    return Err(format!("{} holds a sandbox disk", path.display()));
                }
            }
        }
        if matches!(
            action,
            CleanupAction::RemoveFiles | CleanupAction::TruncateFiles
        ) {
            let metadata = std::fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
            if !metadata.is_file() {
                return Err(format!("{} is not a regular file", path.display()));
            }
            if !is_log_name(&file_name(&path).to_ascii_lowercase()) {
                return Err(format!("{} is not a log", path.display()));
            }
        }
        Ok(())
    }
}

fn protection(name: &str, running: bool, ledger: Option<&LedgerComputer>) -> Option<String> {
    if PROTECTED_NAMES.contains(&name) {
        return Some("holds a signed-in profile".into());
    }
    if let Some(computer) = ledger {
        return Some(match computer.owner.as_deref() {
            Some(owner) if !owner.is_empty() => format!("in Cubicle's ledger, owned by {owner}"),
            _ => "in Cubicle's ledger".into(),
        });
    }
    if running {
        return Some("running".into());
    }
    let lower = name.to_ascii_lowercase();
    if PROFILE_HINTS.iter().any(|hint| lower.contains(hint)) {
        return Some("may hold a signed-in browser profile".into());
    }
    None
}

fn status_text(record: &SandboxRecord) -> (bool, String) {
    let status = record.status.to_ascii_lowercase();
    let running = matches!(status.as_str(), "running" | "ready" | "starting" | "paused");
    if running {
        return (true, status);
    }
    let reason = match &record.stop_reason {
        Some(reason) if reason.out_of_memory => " (out of memory)".to_owned(),
        Some(StopReason {
            exit_code: Some(code),
            ..
        }) => format!(" (exit {code})"),
        _ => String::new(),
    };
    let base = if status.is_empty() {
        "stopped"
    } else {
        status.as_str()
    };
    (false, format!("{base}{reason}"))
}

#[cfg(unix)]
fn pid_alive(pid: i64) -> bool {
    pid > 0 && pid <= i64::from(i32::MAX) && unsafe { libc::kill(pid as i32, 0) == 0 }
}

#[cfg(not(unix))]
fn pid_alive(_: i64) -> bool {
    false
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn read_dir_sorted(path: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    entries.sort();
    entries
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(unix)]
pub fn host_space(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast)]
    let (fragment, available, blocks) = (
        stat.f_frsize as u64,
        stat.f_bavail as u64,
        stat.f_blocks as u64,
    );
    Some((available * fragment, blocks * fragment))
}

#[cfg(not(unix))]
pub fn host_space(_: &Path) -> Option<(u64, u64)> {
    None
}

/// What a scan needs besides the filesystem.
pub struct ScanInput<'a> {
    pub paths: &'a Paths,
    pub containers: &'a dyn ContainerSource,
    pub prune: Option<&'a PrunePreview>,
    pub now: u64,
}

/// The result of one scan, plus the guard that cleanups recheck against.
pub struct Scan {
    pub report: Report,
    pub guard: Guard,
}

fn is_instance(kind: &str) -> bool {
    kind.is_empty() || kind == "instance"
}

pub fn scan(input: &ScanInput<'_>) -> Scan {
    let started = std::time::Instant::now();
    let paths = input.paths;
    let now = input.now;
    let cua = &paths.cua_home;
    let mut report = Report {
        scanned_at: now,
        ..Report::default()
    };
    let mut guard = Guard {
        roots: [&paths.cua_home, &paths.lume_home]
            .iter()
            .map(|root| canonical(root))
            .collect(),
        ..Guard::default()
    };
    if let Some((free, total)) = host_space(if cua.exists() { cua } else { Path::new("/") }) {
        report.host_free = Some(free);
        report.host_total = Some(total);
    }
    let ledger = read_ledger(&paths.ledger);
    for computer in &ledger {
        for disk_path in &computer.disk_paths {
            let disk_path = canonical(disk_path);
            guard.protected_files.insert(disk_path.clone());
            // A disk file's folder holds the rest of that computer.
            if disk_path.is_file() {
                if let Some(parent) = disk_path.parent() {
                    guard.protected_dirs.push(parent.to_path_buf());
                }
            }
            guard.protected_dirs.push(disk_path);
        }
    }
    let mut seen = HashSet::new();

    let mut records: BTreeMap<String, SandboxRecord> = BTreeMap::new();
    for path in read_dir_sorted(&cua.join("sandboxes")) {
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        if let Some(mut record) = read_json::<SandboxRecord>(&path) {
            if record.name.is_empty() {
                record.name = path
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default();
            }
            records.insert(record.name.clone(), record);
        }
    }
    let checkpoints: Vec<CheckpointRecord> = read_dir_sorted(&cua.join("sandboxes/.checkpoints"))
        .iter()
        .filter_map(|path| read_json::<CheckpointRecord>(path))
        .collect();

    let qemu_root = cua.join("vmm/qemu");
    let mut qemu_states: BTreeMap<String, (PathBuf, QemuState)> = BTreeMap::new();
    let mut qemu_unknown: Vec<PathBuf> = Vec::new();
    for dir in read_dir_sorted(&qemu_root) {
        let name = file_name(&dir);
        if name.starts_with('_') || name.starts_with('.') || !dir.is_dir() {
            continue;
        }
        if ledger.iter().any(|computer| computer.matches(&name)) {
            guard.protected_dirs.push(canonical(&dir));
        }
        match read_json::<QemuState>(&dir.join("state.json")) {
            Some(mut state) => {
                if state.name.is_empty() {
                    state.name = name.clone();
                }
                qemu_states.insert(name, (dir, state));
            }
            None => qemu_unknown.push(dir),
        }
    }
    // Which base files each VM or checkpoint reads through its backing chain.
    let mut users_of: HashMap<PathBuf, BTreeSet<String>> = HashMap::new();
    for (name, (dir, state)) in &qemu_states {
        let disk = state.disk.clone().unwrap_or_else(|| dir.join("disk.qcow2"));
        let known = records.contains_key(name)
            || !is_instance(&state.kind)
            || ledger.iter().any(|computer| computer.matches(name));
        if known {
            guard.protected_files.insert(canonical(&disk));
        }
        for backing in qcow2_chain(&disk) {
            let backing = canonical(&backing);
            guard.protected_files.insert(backing.clone());
            users_of.entry(backing).or_default().insert(name.clone());
        }
        if let Some(ram) = &state.ram_file {
            let ram = canonical(ram);
            guard.protected_files.insert(ram.clone());
            users_of.entry(ram).or_default().insert(name.clone());
        }
        if !is_instance(&state.kind) {
            // Checkpoints and bases go only through cua.
            guard.protected_dirs.push(canonical(dir));
        }
    }

    let owned: BTreeMap<String, LumeOwned> = read_dir_sorted(&cua.join("vmm/lume/owned"))
        .iter()
        .filter_map(|path| read_json::<LumeOwned>(path))
        .map(|record| (record.name.clone(), record))
        .collect();
    for record in owned.values() {
        let dir = paths.lume_home.join(&record.name);
        guard
            .protected_files
            .insert(canonical(&dir.join("disk.img")));
        if !is_instance(&record.kind) {
            guard.protected_dirs.push(canonical(&dir));
        }
    }

    let (containers, container_error) = match input.containers.containers() {
        Ok(containers) => (containers, None),
        Err(error) => (Vec::new(), Some(error)),
    };
    if let Some(error) = &container_error {
        report
            .notes
            .push(format!("Linux runtime not readable: {error}"));
    }
    let container_by_name: HashMap<&str, &ContainerInfo> = containers
        .iter()
        .map(|container| (container.name.as_str(), container))
        .collect();

    let mut clone_shared_by_base: BTreeMap<String, u64> = BTreeMap::new();
    let mut unique_clone_shared = 0u64;
    let mut vm_own_total = 0u64;

    let mut names: BTreeSet<String> = records.keys().cloned().collect();
    names.extend(
        qemu_states
            .iter()
            .filter(|(_, (_, state))| is_instance(&state.kind))
            .map(|(name, _)| name.clone()),
    );
    names.extend(
        owned
            .values()
            .filter(|record| is_instance(&record.kind))
            .map(|record| record.name.clone()),
    );
    for name in names {
        let record = records.get(&name);
        // Folders without a record are leftovers, listed below. A direct or
        // host Space is another machine, with nothing on this disk.
        if record.map_or(true, |record| {
            matches!(record.runtime_type.as_str(), "direct" | "host")
        }) {
            continue;
        }
        let ledger_entry = ledger.iter().find(|computer| computer.matches(&name));
        let runtime = record
            .map(|record| record.runtime_type.clone())
            .filter(|runtime| !runtime.is_empty())
            .unwrap_or_else(|| "unknown".into());
        let (mut running, mut status) = record
            .map(status_text)
            .unwrap_or((false, "no record".into()));
        let mut entry = VmEntry {
            id: format!("local:{name}"),
            name: name.clone(),
            runtime: runtime.clone(),
            ..VmEntry::default()
        };
        let mut roots = Vec::new();
        match runtime.as_str() {
            "qemu" => {
                if let Some((dir, state)) = qemu_states.get(&name) {
                    roots.push(dir.clone());
                    if state.pid.is_some_and(pid_alive) {
                        running = true;
                        if !status.starts_with("running") && !status.starts_with("ready") {
                            status = "running".into();
                        }
                    }
                    let disk = state.disk.clone().unwrap_or_else(|| dir.join("disk.qcow2"));
                    entry.base = qcow2_backing(&disk).and_then(|base| {
                        base.parent()
                            .map(|parent| format!("qemu base {}", file_name(parent)))
                    });
                }
                if let Some(record) = record {
                    for extra in [&record.disk_path, &record.bulk].into_iter().flatten() {
                        let extra = PathBuf::from(extra);
                        guard.protected_files.insert(canonical(&extra));
                        if !roots.iter().any(|root| extra.starts_with(root)) && extra.exists() {
                            roots.push(extra);
                        }
                    }
                }
            }
            "lume" => {
                let vm_dir = paths.lume_home.join(&name);
                if vm_dir.exists() {
                    roots.push(vm_dir);
                }
                let aux = cua.join("vmm/lume").join(&name);
                if aux.exists() {
                    roots.push(aux);
                }
                entry.base = owned
                    .get(&name)
                    .and_then(|record| record.source.clone())
                    .map(|source| format!("lume base {source}"));
            }
            _ => {
                if let Some(container) = container_by_name.get(name.as_str()) {
                    entry.runtime_disk_bytes = container.size_rw;
                    if container.state == "running" {
                        running = true;
                    }
                    entry.last_used = if container.state == "running" {
                        Some(now)
                    } else {
                        container.finished_at
                    };
                    if let Some(error) = &container.error {
                        entry.note = Some(if error.contains("snapshot not found") {
                            "its writable layer is gone from the runtime".into()
                        } else {
                            format!("size unknown: {error}")
                        });
                    }
                } else if record
                    .and_then(|record| record.container_id.as_ref())
                    .is_some()
                    && container_error.is_none()
                {
                    entry.note = Some("no container in the Linux runtime".into());
                }
            }
        }
        let own = collect_own(&roots, &mut seen, now);
        entry.host_bytes = own.measured.private;
        entry.apparent_bytes = own.measured.apparent;
        entry.clone_shared_bytes = own.measured.shared();
        entry.breakdown = own.breakdown;
        if entry.clone_shared_bytes > 0 {
            match &entry.base {
                Some(base) => {
                    let slot = clone_shared_by_base.entry(base.clone()).or_insert(0);
                    *slot = (*slot).max(entry.clone_shared_bytes);
                }
                None => unique_clone_shared += entry.clone_shared_bytes,
            }
        }
        vm_own_total += entry.host_bytes;
        if entry.last_used.is_none() {
            entry.last_used = own.newest;
        }
        entry.paths = roots;
        entry.running = running;
        entry.status = status;
        if let Some(computer) = ledger_entry {
            entry.owner = computer.owner.clone().filter(|owner| !owner.is_empty());
            entry.profiles = computer.profile_labels();
        }
        entry.protected = protection(&name, running, ledger_entry);
        if entry.protected.is_some() {
            for root in &entry.paths {
                guard.protected_dirs.push(canonical(root));
            }
        }
        report.vms.push(entry);
    }

    // Shared: golden bases, image disks, the Linux runtime disk, lume clones.
    let mut shared_total = 0u64;
    for dir in read_dir_sorted(&qemu_root.join("_golden")) {
        if !dir.is_dir() {
            continue;
        }
        let (measured, newest) = measure_tree(&dir, &mut seen);
        let mut used_by = BTreeSet::new();
        for file in read_dir_sorted(&dir) {
            if let Some(users) = users_of.get(&canonical(&file)) {
                used_by.extend(users.iter().cloned());
            }
        }
        // Cua's own cache prune decides when a base goes.
        guard.protected_dirs.push(canonical(&dir));
        shared_total += measured.allocated;
        report.shared.push(SharedEntry {
            label: format!("qemu base {}", file_name(&dir)),
            kind: "qemu-golden".into(),
            bytes: measured.allocated,
            used_by: used_by.into_iter().collect(),
            path: dir,
            note: newest.map(|at| format!("last used {}", age_text(now.saturating_sub(at)))),
        });
    }
    for dir in read_dir_sorted(&cua.join("images/disks")) {
        let (measured, _) = measure_tree(&dir, &mut seen);
        let mut used_by = BTreeSet::new();
        for file in read_dir_sorted(&dir) {
            if let Some(users) = users_of.get(&canonical(&file)) {
                used_by.extend(users.iter().cloned());
            }
        }
        guard.protected_dirs.push(canonical(&dir));
        shared_total += measured.allocated;
        report.shared.push(SharedEntry {
            label: format!(
                "image disk {}",
                file_name(&dir).chars().take(12).collect::<String>()
            ),
            kind: "image-disk".into(),
            bytes: measured.allocated,
            used_by: used_by.into_iter().collect(),
            path: dir,
            note: None,
        });
    }
    let blobs = cua.join("images/blobs");
    if blobs.exists() {
        let (measured, _) = measure_tree(&blobs, &mut seen);
        guard.protected_dirs.push(canonical(&blobs));
        shared_total += measured.allocated;
        report.shared.push(SharedEntry {
            label: "image downloads".into(),
            kind: "image-blobs".into(),
            bytes: measured.allocated,
            used_by: Vec::new(),
            path: blobs,
            note: None,
        });
    }
    let lima = cua.join("runtimes/linux/vm/_lima");
    let runtime_disks = [
        lima.join("_disks/colima-cua/datadisk"),
        lima.join("colima-cua/disk"),
    ];
    let mut runtime_bytes = 0u64;
    for disk in &runtime_disks {
        if let Some((measured, metadata)) = measure_file(disk) {
            if !metadata.is_file() {
                continue;
            }
            if let Some(identity) = file_identity(&metadata) {
                if !seen.insert(identity) {
                    continue;
                }
            }
            runtime_bytes += measured.allocated;
            guard.protected_files.insert(canonical(disk));
        }
    }
    if runtime_bytes > 0 {
        let containers_bytes: u64 = containers.iter().filter_map(|c| c.size_rw).sum();
        let images_bytes: u64 = input
            .containers
            .images()
            .unwrap_or_default()
            .iter()
            .map(|image| image.size)
            .sum();
        let used_by: Vec<String> = report
            .vms
            .iter()
            .filter(|vm| !matches!(vm.runtime.as_str(), "qemu" | "lume"))
            .map(|vm| vm.name.clone())
            .collect();
        shared_total += runtime_bytes;
        report.shared.push(SharedEntry {
            label: "Linux runtime disk".into(),
            kind: "linux-runtime".into(),
            bytes: runtime_bytes,
            used_by,
            path: runtime_disks[0].clone(),
            note: Some(format!(
                "inside: container layers {} · images {} · free or untrimmed {}",
                format_bytes(containers_bytes),
                format_bytes(images_bytes),
                format_bytes(runtime_bytes.saturating_sub(containers_bytes + images_bytes))
            )),
        });
    }
    let mut small_clones = 0u64;
    for (base, bytes) in &clone_shared_by_base {
        shared_total += bytes;
        if *bytes < 64 * MIB {
            small_clones += bytes;
            continue;
        }
        report.shared.push(SharedEntry {
            label: format!("{base} (APFS clone blocks)"),
            kind: "apfs-clone".into(),
            bytes: *bytes,
            used_by: report
                .vms
                .iter()
                .filter(|vm| vm.base.as_deref() == Some(base.as_str()) && vm.clone_shared_bytes > 0)
                .map(|vm| vm.name.clone())
                .collect(),
            path: PathBuf::new(),
            note: Some("shared between clones, counted once".into()),
        });
    }
    shared_total += unique_clone_shared;
    if small_clones + unique_clone_shared > 0 {
        report.shared.push(SharedEntry {
            label: "small APFS clone blocks".into(),
            kind: "apfs-clone".into(),
            bytes: small_clones + unique_clone_shared,
            used_by: Vec::new(),
            path: PathBuf::new(),
            note: Some("firmware and image clones, counted once".into()),
        });
    }
    report
        .shared
        .sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.label.cmp(&b.label)));

    // Cua's own logs.
    let mut logs: Vec<(PathBuf, Measured)> = Vec::new();
    for dir in [cua.join("logs"), cua.join("vmm/lume"), cua.join("host")] {
        for path in read_dir_sorted(&dir) {
            if !is_log_name(&file_name(&path).to_ascii_lowercase()) {
                continue;
            }
            if let Some((measured, metadata)) = measure_file(&path) {
                if metadata.is_file() {
                    logs.push((path, measured));
                }
            }
        }
    }
    for path in [
        lima.join("colima-cua/ha.stderr.log"),
        lima.join("colima-cua/ha.stdout.log"),
    ] {
        if let Some((measured, metadata)) = measure_file(&path) {
            if metadata.is_file() {
                logs.push((path, measured));
            }
        }
    }
    report.logs_bytes = logs.iter().map(|(_, measured)| measured.allocated).sum();

    // Leftovers: storage no record explains.
    let recorded =
        |name: &str| records.contains_key(name) || ledger.iter().any(|c| c.matches(name));
    for (name, (dir, state)) in &qemu_states {
        if !is_instance(&state.kind) || recorded(name) || state.pid.is_some_and(pid_alive) {
            continue;
        }
        let (measured, newest) = measure_tree(dir, &mut seen);
        report.orphans.push(Orphan {
            path: dir.clone(),
            bytes: measured.allocated,
            kind: "qemu VM without a sandbox record".into(),
            last_modified: newest,
        });
    }
    for dir in &qemu_unknown {
        let name = file_name(dir);
        if recorded(&name) {
            continue;
        }
        let (measured, newest) = measure_tree(dir, &mut seen);
        if measured.allocated == 0 {
            continue;
        }
        report.orphans.push(Orphan {
            path: dir.clone(),
            bytes: measured.allocated,
            kind: "qemu folder without state".into(),
            last_modified: newest,
        });
    }
    for record in owned.values() {
        if is_instance(&record.kind) && !recorded(&record.name) {
            let dir = paths.lume_home.join(&record.name);
            if dir.exists() {
                let (measured, newest) = measure_tree(&dir, &mut seen);
                report.orphans.push(Orphan {
                    path: dir,
                    bytes: measured.allocated,
                    kind: "Lume VM Cua created, no sandbox record".into(),
                    last_modified: newest,
                });
            }
        }
    }
    for path in read_dir_sorted(&cua.join("vmm/lume")) {
        let name = file_name(&path);
        if !path.is_dir() || name == "owned" || recorded(&name) || owned.contains_key(&name) {
            continue;
        }
        let (measured, newest) = measure_tree(&path, &mut seen);
        report.orphans.push(Orphan {
            path,
            bytes: measured.allocated,
            kind: "Lume network folder without a sandbox".into(),
            last_modified: newest,
        });
    }
    let unmanaged_lume: Vec<String> = read_dir_sorted(&paths.lume_home)
        .iter()
        .filter(|dir| dir.is_dir())
        .map(|dir| file_name(dir))
        .filter(|name| {
            !name.starts_with('.')
                && name != "cache"
                && !owned.contains_key(name)
                && !records.contains_key(name)
        })
        .collect();
    if !unmanaged_lume.is_empty() {
        report.notes.push(format!(
            "Lume VMs Cua did not create (not counted): {}",
            unmanaged_lume.join(", ")
        ));
    }
    for container in containers.iter().filter(|container| {
        !records.contains_key(&container.name)
            && !container.image.starts_with("cua-vmm/")
            && !container.name.starts_with("cua-")
    }) {
        report.orphans.push(Orphan {
            path: PathBuf::from(format!("container {}", container.name)),
            bytes: container.size_rw.unwrap_or(0),
            kind: "container in the Linux runtime without a sandbox record".into(),
            last_modified: container.finished_at,
        });
    }
    let orphan_bytes: u64 = report
        .orphans
        .iter()
        .filter(|orphan| orphan.path.is_absolute())
        .map(|orphan| orphan.bytes)
        .sum();

    report.total_bytes = vm_own_total + shared_total + report.logs_bytes + orphan_bytes;
    report.vms.sort_by(|a, b| {
        b.attributed()
            .cmp(&a.attributed())
            .then_with(|| a.name.cmp(&b.name))
    });
    report.cleanup = cleanup_candidates(&report, &logs, &checkpoints, &qemu_states, input, &guard);
    report.scan_ms = started.elapsed().as_millis() as u64;
    Scan { report, guard }
}

fn cleanup_candidates(
    report: &Report,
    logs: &[(PathBuf, Measured)],
    checkpoints: &[CheckpointRecord],
    qemu_states: &BTreeMap<String, (PathBuf, QemuState)>,
    input: &ScanInput<'_>,
    guard: &Guard,
) -> Vec<CleanupCandidate> {
    let now = input.now;
    let mut candidates = Vec::new();
    let mut push = |id: &str, title: String, action: CleanupAction, items: Vec<CleanupItem>| {
        let items: Vec<CleanupItem> = match &action {
            CleanupAction::Cua(_) => items,
            _ => items
                .into_iter()
                .filter(|item| guard.check(&item.path, &action).is_ok())
                .collect(),
        };
        let bytes = items.iter().map(|item| item.bytes).sum();
        if bytes > 0 {
            candidates.push(CleanupCandidate {
                id: id.into(),
                title,
                action,
                items,
                bytes,
            });
        }
    };

    let rotated: Vec<CleanupItem> = logs
        .iter()
        .filter(|(path, _)| is_rotated_log(&file_name(path).to_ascii_lowercase()))
        .map(|(path, measured)| CleanupItem {
            path: path.clone(),
            bytes: measured.allocated,
        })
        .collect();
    push(
        "rotated-logs",
        "delete Cua's rotated old logs".into(),
        CleanupAction::RemoveFiles,
        rotated,
    );

    let active: Vec<CleanupItem> = logs
        .iter()
        .filter(|(path, measured)| {
            !is_rotated_log(&file_name(path).to_ascii_lowercase())
                && measured.allocated >= ACTIVE_LOG_TRUNCATE_AT
        })
        .map(|(path, measured)| CleanupItem {
            path: path.clone(),
            bytes: measured.allocated,
        })
        .collect();
    push(
        "large-logs",
        "empty Cua's oversized live logs".into(),
        CleanupAction::TruncateFiles,
        active,
    );

    let mut vm_logs = Vec::new();
    for vm in report
        .vms
        .iter()
        .filter(|vm| !vm.running && vm.protected.is_none())
    {
        for root in &vm.paths {
            for path in read_dir_sorted(root) {
                if !file_name(&path).to_ascii_lowercase().ends_with(".log") {
                    continue;
                }
                if let Some((measured, metadata)) = measure_file(&path) {
                    if metadata.is_file() && measured.allocated > 0 {
                        vm_logs.push(CleanupItem {
                            path,
                            bytes: measured.allocated,
                        });
                    }
                }
            }
        }
    }
    if vm_logs.iter().map(|item| item.bytes).sum::<u64>() >= VM_LOGS_MIN {
        push(
            "stopped-vm-logs",
            "empty the logs of stopped, unprotected VMs".into(),
            CleanupAction::TruncateFiles,
            vm_logs,
        );
    }

    let stale_orphans: Vec<CleanupItem> = report
        .orphans
        .iter()
        .filter(|orphan| {
            orphan.path.is_absolute()
                && orphan.path.starts_with(&input.paths.cua_home)
                && orphan
                    .last_modified
                    .is_some_and(|at| now.saturating_sub(at) >= ORPHAN_MIN_IDLE)
        })
        .map(|orphan| CleanupItem {
            path: orphan.path.clone(),
            bytes: orphan.bytes,
        })
        .collect();
    push(
        "orphans",
        "delete leftover VM folders no sandbox uses (idle 7+ days)".into(),
        CleanupAction::RemoveDirectories,
        stale_orphans,
    );

    for checkpoint in checkpoints {
        if checkpoint.pinned || (checkpoint.release_with_forks && !checkpoint.holders.is_empty()) {
            continue;
        }
        let Some(source) = report.vms.iter().find(|vm| vm.name == checkpoint.source) else {
            continue;
        };
        if source.running || source.protected.is_some() {
            continue;
        }
        let old = checkpoint
            .created_at
            .as_deref()
            .and_then(parse_rfc3339)
            .is_some_and(|at| now.saturating_sub(at) >= 7 * DAY);
        if !old {
            continue;
        }
        if qemu_states
            .get(&checkpoint.name)
            .is_some_and(|(_, state)| state.pinned)
        {
            continue;
        }
        let location = match checkpoint.runtime_type.as_str() {
            "lume" => input.paths.lume_home.join(&checkpoint.name),
            _ => qemu_states
                .get(&checkpoint.name)
                .map(|(dir, _)| dir.clone())
                .unwrap_or_else(|| input.paths.cua_home.join("vmm/qemu").join(&checkpoint.name)),
        };
        let (measured, _) = measure_tree(&location, &mut HashSet::new());
        if measured.allocated == 0 {
            continue;
        }
        push(
            &format!("checkpoint:{}", checkpoint.name),
            format!(
                "delete unpinned checkpoint {} of stopped {}",
                checkpoint.name, checkpoint.source
            ),
            CleanupAction::Cua(vec![
                "sandbox".into(),
                "checkpoints".into(),
                "rm".into(),
                checkpoint.name.clone(),
            ]),
            vec![CleanupItem {
                path: location,
                bytes: measured.allocated,
            }],
        );
    }

    if let Some(prune) = input.prune {
        if prune.freed > 0 && !prune.items.is_empty() {
            push(
                "cua-cache",
                "let Cua prune its unused cache (never a sandbox or what one uses)".into(),
                CleanupAction::Cua(vec![
                    "cache".into(),
                    "prune".into(),
                    "--all".into(),
                    "--json".into(),
                ]),
                prune.items.clone(),
            );
        }
    }
    candidates.sort_by(|a, b| b.bytes.cmp(&a.bytes));
    candidates
}

/// One growth sample: totals per sandbox at a moment.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub at: u64,
    pub total: u64,
    #[serde(default)]
    pub vms: BTreeMap<String, u64>,
}

pub fn sample_of(report: &Report) -> Sample {
    Sample {
        at: report.scanned_at,
        total: report.total_bytes,
        vms: report
            .vms
            .iter()
            .map(|vm| (vm.name.clone(), vm.attributed()))
            .collect(),
    }
}

pub fn load_samples(path: &Path) -> Vec<Sample> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut samples: Vec<Sample> = text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    samples.sort_by_key(|sample| sample.at);
    samples
}

/// Keeps at most one sample per interval and SAMPLE_RETENTION of history.
/// True when the sample was kept (and the file should be rewritten).
pub fn record_sample(history: &mut Vec<Sample>, sample: Sample) -> bool {
    let at = sample.at;
    history.retain(|old| old.at + SAMPLE_RETENTION >= at && old.at <= at);
    let due = history
        .last()
        .map_or(true, |last| at.saturating_sub(last.at) >= SAMPLE_INTERVAL);
    if due {
        history.push(sample);
    }
    due
}

pub fn save_samples(path: &Path, history: &[Sample]) -> anyhow::Result<()> {
    let mut bytes = Vec::new();
    for sample in history {
        serde_json::to_writer(&mut bytes, sample)?;
        bytes.push(b'\n');
    }
    crate::fs_util::write_private_bytes(path, &bytes)
}

/// The sample closest to span ago, if the history reaches back at least
/// half of it; growth over a shorter history would read as a rate it is not.
fn baseline(history: &[Sample], now: u64, span: u64) -> Option<&Sample> {
    let target = now.saturating_sub(span);
    history
        .iter()
        .filter(|sample| sample.at <= now.saturating_sub(span / 2))
        .min_by_key(|sample| sample.at.abs_diff(target))
}

pub fn growth(
    history: &[Sample],
    now: u64,
    span: u64,
    current: u64,
    name: Option<&str>,
) -> Option<i64> {
    let base = baseline(history, now, span)?;
    let before = match name {
        Some(name) => *base.vms.get(name)?,
        None => base.total,
    };
    Some(current as i64 - before as i64)
}

pub fn apply_growth(report: &mut Report, history: &[Sample]) {
    let now = report.scanned_at;
    report.growth_day = growth(history, now, DAY, report.total_bytes, None);
    report.growth_week = growth(history, now, WEEK, report.total_bytes, None);
    report.history_secs = history
        .first()
        .map_or(0, |first| now.saturating_sub(first.at));
    for vm in &mut report.vms {
        vm.growth_day = growth(history, now, DAY, vm.attributed(), Some(&vm.name));
        vm.growth_week = growth(history, now, WEEK, vm.attributed(), Some(&vm.name));
    }
}

/// A few quiet lines worth acting on, most important first.
pub fn warnings(report: &Report) -> Vec<Warning> {
    let mut warnings = Vec::new();
    if let (Some(free), Some(total)) = (report.host_free, report.host_total) {
        if free < 30 * GIB || free < total / 20 {
            warnings.push(Warning {
                key: "host-free".into(),
                text: format!(
                    "host disk low: {} free of {}",
                    format_bytes(free),
                    format_bytes(total)
                ),
                urgent: free < 15 * GIB,
            });
        }
    }
    if let Some(day) = report.growth_day.filter(|day| *day >= 10 * GIB as i64) {
        warnings.push(Warning {
            key: "total-growth".into(),
            text: format!(
                "VM storage grew {} in the last day",
                format_bytes(day as u64)
            ),
            urgent: true,
        });
    }
    for vm in &report.vms {
        let fast_day = vm.growth_day.filter(|day| *day >= 5 * GIB as i64);
        let fast_week = vm.growth_week.filter(|week| *week >= 20 * GIB as i64);
        if let Some(grew) = fast_day.or(fast_week) {
            warnings.push(Warning {
                key: format!("growth:{}", vm.name),
                text: format!(
                    "{} grew {} in the last {}",
                    vm.name,
                    format_bytes(grew as u64),
                    if fast_day.is_some() { "day" } else { "week" }
                ),
                urgent: fast_day.is_some(),
            });
        }
    }
    let orphans: Vec<&Orphan> = report.orphans.iter().filter(|o| o.bytes >= MIB).collect();
    if !orphans.is_empty() {
        let bytes: u64 = orphans.iter().map(|orphan| orphan.bytes).sum();
        warnings.push(Warning {
            key: "orphans".into(),
            text: format!(
                "{} leftover{} without a sandbox record: {}",
                orphans.len(),
                if orphans.len() == 1 { "" } else { "s" },
                format_bytes(bytes)
            ),
            urgent: false,
        });
    }
    let now = report.scanned_at;
    let unused: Vec<&VmEntry> = report
        .vms
        .iter()
        .filter(|vm| {
            !vm.running
                && vm.attributed() >= GIB
                && vm
                    .last_used
                    .is_some_and(|at| now.saturating_sub(at) >= UNUSED_STOPPED_AFTER)
        })
        .collect();
    if !unused.is_empty() {
        let bytes: u64 = unused.iter().map(|vm| vm.attributed()).sum();
        let names: Vec<&str> = unused.iter().take(3).map(|vm| vm.name.as_str()).collect();
        warnings.push(Warning {
            key: "unused".into(),
            text: format!(
                "{} stopped VM{} unused 14+ days hold {}: {}{}",
                unused.len(),
                if unused.len() == 1 { "" } else { "s" },
                format_bytes(bytes),
                names.join(", "),
                if unused.len() > 3 { ", …" } else { "" }
            ),
            urgent: false,
        });
    }
    if let Some(big) = report
        .cleanup
        .iter()
        .find(|candidate| candidate.id == "large-logs")
    {
        warnings.push(Warning {
            key: "large-logs".into(),
            text: format!("Cua's live logs hold {}", format_bytes(big.bytes)),
            urgent: false,
        });
    }
    warnings
}

pub fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else if value >= 100.0 {
        format!("{value:.0} {}", UNITS[unit])
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn format_growth(delta: Option<i64>) -> String {
    match delta {
        None => "–".into(),
        Some(delta) if delta.unsigned_abs() < MIB => "±0".into(),
        Some(delta) if delta > 0 => format!("+{}", format_bytes(delta as u64)),
        Some(delta) => format!("-{}", format_bytes(delta.unsigned_abs())),
    }
}

pub fn age_text(seconds: u64) -> String {
    if seconds < 3600 {
        format!("{}m ago", seconds / 60)
    } else if seconds < 2 * DAY {
        format!("{}h ago", seconds / 3600)
    } else {
        format!("{}d ago", seconds / DAY)
    }
}

/// Runs one cleanup, rechecking every path against a fresh scan's guard.
/// Returns the bytes it freed.
pub fn execute(
    candidate: &CleanupCandidate,
    guard: &Guard,
    cua_binary: Option<&Path>,
) -> Result<u64, String> {
    match &candidate.action {
        CleanupAction::Cua(arguments) => {
            let binary = cua_binary.ok_or("the cua CLI is not installed")?;
            let output = std::process::Command::new(binary)
                .args(arguments)
                .stdin(std::process::Stdio::null())
                .output()
                .map_err(|error| error.to_string())?;
            if !output.status.success() {
                return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
            }
            Ok(candidate.bytes)
        }
        action => {
            for item in &candidate.items {
                guard.check(&item.path, action)?;
            }
            let mut freed = 0;
            for item in &candidate.items {
                let result = match action {
                    CleanupAction::RemoveFiles => std::fs::remove_file(&item.path),
                    CleanupAction::TruncateFiles => std::fs::OpenOptions::new()
                        .write(true)
                        .open(&item.path)
                        .and_then(|file| file.set_len(0)),
                    CleanupAction::RemoveDirectories => std::fs::remove_dir_all(&item.path),
                    CleanupAction::Cua(_) => Ok(()),
                };
                result.map_err(|error| format!("{}: {error}", item.path.display()))?;
                freed += item.bytes;
            }
            Ok(freed)
        }
    }
}

pub fn find_cua() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.iter()
        .map(|home| home.join(".local/bin/cua"))
        .chain(
            std::env::var_os("PATH")
                .iter()
                .flat_map(std::env::split_paths)
                .map(|dir| dir.join("cua")),
        )
        .find(|path| path.is_file())
}

fn prune_preview(cua: &Path) -> Option<PrunePreview> {
    let output = std::process::Command::new(cua)
        .args(["cache", "prune", "--all", "--dry-run", "--json"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    serde_json::from_slice::<serde_json::Value>(&output.stdout)
        .ok()
        .map(|json| parse_prune_preview(&json))
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// One complete measurement with growth and warnings, as the watcher and the
/// CLI both produce it.
pub struct Scanner {
    pub paths: Paths,
    cua: Option<PathBuf>,
    prune: Option<PrunePreview>,
    prune_at: u64,
    history: Vec<Sample>,
    history_loaded: bool,
    guard: Guard,
}

impl Scanner {
    pub fn new(paths: Paths) -> Self {
        Self {
            paths,
            cua: find_cua(),
            prune: None,
            prune_at: 0,
            history: Vec::new(),
            history_loaded: false,
            guard: Guard::default(),
        }
    }

    /// Without the cua CLI: no cache-prune candidate (tests).
    pub fn without_cua(mut self) -> Self {
        self.cua = None;
        self
    }

    pub fn run(&mut self, record: bool) -> Report {
        let now = now();
        if let Some(cua) = &self.cua {
            if self.prune_at == 0 || now.saturating_sub(self.prune_at) >= PRUNE_PREVIEW_INTERVAL {
                self.prune = prune_preview(cua);
                self.prune_at = now;
            }
        }
        let docker = DockerSocket(self.paths.docker_socket.clone());
        let Scan { mut report, guard } = scan(&ScanInput {
            paths: &self.paths,
            containers: &docker,
            prune: self.prune.as_ref(),
            now,
        });
        self.guard = guard;
        if let Some(path) = self.paths.samples.clone() {
            if !self.history_loaded {
                self.history = load_samples(&path);
                self.history_loaded = true;
            }
            if record && record_sample(&mut self.history, sample_of(&report)) {
                if let Err(error) = save_samples(&path, &self.history) {
                    report
                        .notes
                        .push(format!("growth history not saved: {error}"));
                }
            }
        }
        apply_growth(&mut report, &self.history);
        report.warnings = warnings(&report);
        report
    }

    /// Rescans, then runs the candidate only if the fresh scan offers exactly
    /// the same paths with the same action.
    pub fn cleanup(
        &mut self,
        id: &str,
        expected: &CleanupCandidate,
    ) -> Result<(u64, Report), String> {
        // A cleanup must see Cua's current cache plan, not an hour-old one.
        self.prune_at = 0;
        let report = self.run(false);
        let fresh = report
            .cleanup
            .iter()
            .find(|candidate| candidate.id == id)
            .ok_or("nothing to clean there any more")?;
        let paths = |candidate: &CleanupCandidate| {
            candidate
                .items
                .iter()
                .map(|item| item.path.clone())
                .collect::<Vec<_>>()
        };
        if fresh.action != expected.action || paths(fresh) != paths(expected) {
            return Err("it changed since you looked; review it again".into());
        }
        let freed = execute(fresh, &self.guard, self.cua.as_deref())?;
        self.prune_at = 0;
        Ok((freed, self.run(false)))
    }
}

pub enum Command {
    Rescan,
    Cleanup {
        id: String,
        expected: CleanupCandidate,
    },
}

pub enum Update {
    Report(Arc<Report>),
    Cleaned {
        title: String,
        result: Result<u64, String>,
    },
}

pub struct VmDiskWatcher {
    updates: mpsc::Receiver<Update>,
    commands: mpsc::Sender<Command>,
    stop: Arc<AtomicBool>,
}

impl VmDiskWatcher {
    /// None when there is no Cua home to measure.
    pub fn spawn() -> Option<Self> {
        let paths = Paths::from_env()?;
        if !paths.cua_home.exists() {
            return None;
        }
        let (tx, updates) = mpsc::channel();
        let (commands, command_rx) = mpsc::channel::<Command>();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);
        thread::Builder::new()
            .name("vm-disk".into())
            .spawn(move || {
                lower_priority();
                let mut scanner = Scanner::new(paths);
                let mut wait = FIRST_SCAN_DELAY;
                loop {
                    let command = match command_rx.recv_timeout(wait) {
                        Ok(command) => Some(command),
                        Err(mpsc::RecvTimeoutError::Timeout) => None,
                        Err(mpsc::RecvTimeoutError::Disconnected) => return,
                    };
                    if stop_flag.load(Ordering::Relaxed) {
                        return;
                    }
                    let started = std::time::Instant::now();
                    let update = match command {
                        None | Some(Command::Rescan) => {
                            let report = scanner.run(true);
                            crate::perf_log::event(
                                "vm_disk_scan",
                                format_args!(
                                    "ms={} vms={} total={}",
                                    started.elapsed().as_millis(),
                                    report.vms.len(),
                                    report.total_bytes
                                ),
                            );
                            Update::Report(Arc::new(report))
                        }
                        Some(Command::Cleanup { id, expected }) => {
                            let title = expected.title.clone();
                            match scanner.cleanup(&id, &expected) {
                                Ok((freed, report)) => {
                                    if tx.send(Update::Report(Arc::new(report))).is_err() {
                                        return;
                                    }
                                    Update::Cleaned {
                                        title,
                                        result: Ok(freed),
                                    }
                                }
                                Err(error) => Update::Cleaned {
                                    title,
                                    result: Err(error),
                                },
                            }
                        }
                    };
                    if tx.send(update).is_err() {
                        return;
                    }
                    wait = SCAN_INTERVAL;
                }
            })
            .ok()?;
        Some(Self {
            updates,
            commands,
            stop,
        })
    }

    pub fn take_updates(&self) -> Vec<Update> {
        self.updates.try_iter().collect()
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }
}

impl Drop for VmDiskWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Wakes the thread so it sees the flag instead of sleeping on.
        let _ = self.commands.send(Command::Rescan);
    }
}

/// Background QoS: the scan must never take CPU or I/O from the dashboard.
fn lower_priority() {
    #[cfg(target_os = "macos")]
    unsafe {
        extern "C" {
            fn pthread_set_qos_class_self_np(qos: u32, priority: i32) -> i32;
        }
        const QOS_CLASS_BACKGROUND: u32 = 0x09;
        pthread_set_qos_class_self_np(QOS_CLASS_BACKGROUND, 0);
    }
}

fn shown_bytes(vm: &VmEntry) -> String {
    match vm.runtime_disk_bytes {
        Some(bytes) if vm.host_bytes == 0 => format!("~{}", format_bytes(bytes)),
        _ if vm.attributed() == 0 => "–".into(),
        _ => format_bytes(vm.attributed()),
    }
}

/// Bytes as the view shows them: "~" marks a share of the runtime disk.
pub fn vm_bytes_label(vm: &VmEntry) -> String {
    shown_bytes(vm)
}

pub fn used_by_text(shared: &SharedEntry) -> String {
    match shared.used_by.len() {
        0 if shared.kind == "apfs-clone" || shared.kind == "image-blobs" => String::new(),
        0 => "unused".into(),
        1..=4 => format!("used by {}", shared.used_by.join(", ")),
        count => format!("used by {count} sandboxes"),
    }
}

/// Plain-text report for "agentview vms".
pub fn render_text(report: &Report) -> String {
    let mut out = String::new();
    let free = match (report.host_free, report.host_total) {
        (Some(free), Some(total)) => format!(
            " · host {} free of {}",
            format_bytes(free),
            format_bytes(total)
        ),
        _ => String::new(),
    };
    out.push_str(&format!(
        "VM storage {} · day {} · week {}{free}\n",
        format_bytes(report.total_bytes),
        format_growth(report.growth_day),
        format_growth(report.growth_week),
    ));
    for warning in &report.warnings {
        out.push_str(&format!("! {}\n", warning.text));
    }
    out.push_str(&format!(
        "\n{:<32} {:<7} {:<22} {:>9} {:>9} {:>9}  {}\n",
        "sandbox", "runtime", "status", "bytes", "day", "week", "owner / note"
    ));
    for vm in &report.vms {
        let mut tail = Vec::new();
        if let Some(owner) = &vm.owner {
            tail.push(owner.clone());
        }
        if !vm.profiles.is_empty() {
            tail.push(vm.profiles.join(","));
        }
        if let Some(note) = &vm.note {
            tail.push(note.clone());
        }
        out.push_str(&format!(
            "{:<32} {:<7} {:<22} {:>9} {:>9} {:>9}  {}\n",
            vm.name,
            vm.runtime,
            vm.status,
            shown_bytes(vm),
            format_growth(vm.growth_day),
            format_growth(vm.growth_week),
            tail.join(" · ")
        ));
        if vm.host_bytes > 0 {
            let b = vm.breakdown;
            out.push_str(&format!(
                "{:<32}   disk {} · checkpoints {} · logs {} · other {}{}\n",
                "",
                format_bytes(b.disk),
                format_bytes(b.checkpoints),
                format_bytes(b.logs),
                format_bytes(b.other),
                if vm.clone_shared_bytes > 0 {
                    format!(
                        " · +{} clone blocks shared",
                        format_bytes(vm.clone_shared_bytes)
                    )
                } else {
                    String::new()
                }
            ));
        }
    }
    out.push_str("\nshared\n");
    for shared in &report.shared {
        out.push_str(&format!(
            "  {:<44} {:>9}  {}{}\n",
            shared.label,
            format_bytes(shared.bytes),
            used_by_text(shared),
            shared
                .note
                .as_ref()
                .map(|note| format!(" · {note}"))
                .unwrap_or_default()
        ));
    }
    out.push_str(&format!(
        "  {:<44} {:>9}\n",
        "Cua logs",
        format_bytes(report.logs_bytes)
    ));
    if !report.orphans.is_empty() {
        out.push_str("\nleftovers\n");
        for orphan in &report.orphans {
            out.push_str(&format!(
                "  {:>9}  {}  ({})\n",
                format_bytes(orphan.bytes),
                orphan.path.display(),
                orphan.kind
            ));
        }
    }
    if !report.cleanup.is_empty() {
        out.push_str("\nsafe cleanup (review and confirm in the dashboard: /vms)\n");
        for candidate in &report.cleanup {
            out.push_str(&format!(
                "  {:>9}  {}\n",
                format_bytes(candidate.bytes),
                candidate.title
            ));
            for item in &candidate.items {
                out.push_str(&format!(
                    "             {:>9}  {}\n",
                    format_bytes(item.bytes),
                    item.path.display()
                ));
            }
        }
    }
    for note in &report.notes {
        out.push_str(&format!("note: {note}\n"));
    }
    out.push_str(&format!("scanned in {} ms\n", report.scan_ms));
    out
}

/// A small report for UI tests.
#[cfg(test)]
pub(crate) fn sample_report() -> Report {
    let vm = |name: &str, runtime: &str, bytes: u64, running: bool| VmEntry {
        id: format!("local:{name}"),
        name: name.into(),
        runtime: runtime.into(),
        running,
        status: if running {
            "running"
        } else {
            "stopped (out of memory)"
        }
        .into(),
        host_bytes: bytes,
        breakdown: Breakdown {
            disk: bytes,
            ..Breakdown::default()
        },
        ..VmEntry::default()
    };
    let mut owned = vm("owned-vm", "qemu", 3 * GIB, false);
    owned.owner = Some("agent-7".into());
    owned.profiles = vec!["linkedin".into()];
    owned.protected = Some("in Cubicle's ledger, owned by agent-7".into());
    Report {
        scanned_at: now(),
        host_free: Some(12 * GIB),
        host_total: Some(900 * GIB),
        total_bytes: 40 * GIB,
        vms: vec![
            vm("mac-for-desktop-testing", "lume", 25 * GIB, false),
            owned,
            vm("search-freshness-c3", "gvisor", 0, true),
        ],
        shared: vec![SharedEntry {
            label: "Linux runtime disk".into(),
            kind: "linux-runtime".into(),
            bytes: 61 * GIB,
            used_by: vec!["search-freshness-c3".into()],
            ..SharedEntry::default()
        }],
        warnings: vec![Warning {
            key: "host-free".into(),
            text: "host disk low: 12.0 GB free of 900 GB".into(),
            urgent: true,
        }],
        cleanup: vec![CleanupCandidate {
            id: "rotated-logs".into(),
            title: "delete Cua's rotated old logs".into(),
            action: CleanupAction::RemoveFiles,
            items: vec![CleanupItem {
                path: PathBuf::from("/Users/x/.cua/logs/daemon.log.1"),
                bytes: 10 * MIB,
            }],
            bytes: 10 * MIB,
        }],
        ..Report::default()
    }
}

#[cfg(all(test, unix))]
#[path = "vm_disk_tests.rs"]
mod tests;
