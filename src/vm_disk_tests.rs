use super::*;
use std::fs;

const T0: u64 = 1_800_000_000;

struct Fixture {
    _dir: tempfile::TempDir,
    home: PathBuf,
    paths: Paths,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(dir.path()).unwrap();
        let paths = Paths::for_home(&home);
        fs::create_dir_all(paths.cua_home.join("sandboxes")).unwrap();
        Self {
            _dir: dir,
            home,
            paths,
        }
    }

    fn cua(&self, relative: &str) -> PathBuf {
        self.paths.cua_home.join(relative)
    }

    fn record(&self, name: &str, runtime: &str, status: &str) {
        let record = serde_json::json!({
            "name": name,
            "runtime_type": runtime,
            "status": status,
        });
        fs::write(
            self.cua(&format!("sandboxes/{name}.json")),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
    }

    /// A qemu VM whose overlay is backed by golden base key.
    fn qemu(&self, name: &str, golden: &str, overlay_bytes: usize, pid: Option<u32>) -> PathBuf {
        let base_dir = self.cua(&format!("vmm/qemu/_golden/{golden}"));
        fs::create_dir_all(&base_dir).unwrap();
        let base = base_dir.join("disk.qcow2");
        if !base.exists() {
            write_qcow2(&base, None, 2 << 20);
        }
        let dir = self.cua(&format!("vmm/qemu/{name}"));
        fs::create_dir_all(&dir).unwrap();
        write_qcow2(&dir.join("disk.qcow2"), Some(&base), overlay_bytes);
        write_bytes(&dir.join("serial.log"), 2 << 20);
        write_bytes(&dir.join("netgw.log"), 4096);
        fs::write(dir.join("id_ed25519"), "key").unwrap();
        let state = serde_json::json!({
            "name": name,
            "kind": "instance",
            "disk": dir.join("disk.qcow2"),
            "pid": pid,
        });
        fs::write(dir.join("state.json"), serde_json::to_vec(&state).unwrap()).unwrap();
        dir
    }

    fn scan(&self, now: u64) -> Scan {
        scan(&ScanInput {
            paths: &self.paths,
            containers: &NoContainers,
            prune: None,
            now,
        })
    }
}

fn write_bytes(path: &Path, length: usize) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    // Incompressible enough that no filesystem stores it in fewer blocks.
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let bytes: Vec<u8> = (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect();
    fs::write(path, bytes).unwrap();
}

fn write_qcow2(path: &Path, backing: Option<&Path>, data: usize) {
    let mut bytes = vec![0u8; 512];
    bytes[..4].copy_from_slice(b"QFI\xfb");
    bytes[4..8].copy_from_slice(&3u32.to_be_bytes());
    if let Some(backing) = backing {
        let name = backing.to_string_lossy().into_owned();
        bytes[8..16].copy_from_slice(&256u64.to_be_bytes());
        bytes[16..20].copy_from_slice(&(name.len() as u32).to_be_bytes());
        bytes[256..256 + name.len()].copy_from_slice(name.as_bytes());
    }
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    bytes.extend((0..data).map(|_| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state as u8
    }));
    fs::write(path, bytes).unwrap();
}

fn set_mtime(path: &Path, at: u64) {
    use std::os::unix::ffi::OsStrExt;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes()).unwrap();
    let times = [
        libc::timeval {
            tv_sec: at as libc::time_t,
            tv_usec: 0,
        },
        libc::timeval {
            tv_sec: at as libc::time_t,
            tv_usec: 0,
        },
    ];
    assert_eq!(unsafe { libc::utimes(c_path.as_ptr(), times.as_ptr()) }, 0);
}

fn set_tree_mtime(root: &Path, at: u64) {
    for entry in fs::read_dir(root).unwrap().flatten() {
        if entry.path().is_dir() {
            set_tree_mtime(&entry.path(), at);
        }
        set_mtime(&entry.path(), at);
    }
    set_mtime(root, at);
}

fn every_offered_path(report: &Report) -> Vec<PathBuf> {
    report
        .cleanup
        .iter()
        .flat_map(|candidate| candidate.items.iter().map(|item| item.path.clone()))
        .collect()
}

#[test]
fn sparse_file_counts_allocated_blocks_not_apparent_length() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disk.img");
    let file = fs::File::create(&path).unwrap();
    file.set_len(8 << 30).unwrap();
    drop(file);
    let (measured, _) = measure_file(&path).unwrap();
    assert_eq!(measured.apparent, 8 << 30);
    assert!(
        measured.allocated < 1 << 20,
        "an empty 8 GB sparse image holds almost nothing: {measured:?}"
    );

    write_bytes(&dir.path().join("full"), 3 << 20);
    let (full, _) = measure_file(&dir.path().join("full")).unwrap();
    assert!(full.allocated >= 3 << 20);
    assert_eq!(full.private, full.allocated);
}

#[test]
fn private_size_is_cached_until_the_file_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("disk.img");
    write_bytes(&path, 1 << 20);
    let (first, _) = measure_file_private(&path, T0).unwrap();
    let identity = {
        let cache = PRIVATE_CACHE.lock().unwrap();
        cache.as_ref().unwrap().get(&path).unwrap().identity
    };
    // Poison the cached answer: an unchanged file must reuse it.
    PRIVATE_CACHE
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .get_mut(&path)
        .unwrap()
        .private = 4096;
    let (second, _) = measure_file_private(&path, T0 + 60).unwrap();
    assert_eq!(second.private, 4096);
    assert_eq!(first.allocated, second.allocated);
    // Growth within the hour is estimated as private.
    write_bytes(&path, 3 << 20);
    let (grown, metadata) = measure_file_private(&path, T0 + 120).unwrap();
    assert_ne!(change_identity(&metadata), identity);
    assert_eq!(grown.private, 4096 + grown.allocated - first.allocated);
    // After the recheck interval it asks the filesystem again.
    write_bytes(&path, 2 << 20);
    let (fresh, _) = measure_file_private(&path, T0 + 2 * PRIVATE_RECHECK).unwrap();
    assert_eq!(fresh.private, fresh.allocated);
}

#[test]
fn hard_links_count_once() {
    let fixture = Fixture::new();
    let dir = fixture.cua("tree");
    write_bytes(&dir.join("a"), 1 << 20);
    fs::hard_link(dir.join("a"), dir.join("b")).unwrap();
    let (measured, _) = measure_tree(&dir, &mut HashSet::new());
    assert!(measured.allocated >= 1 << 20 && measured.allocated < 2 << 20);
}

#[test]
fn qcow2_backing_chain_is_read_from_the_header() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base.qcow2");
    let mid = dir.path().join("mid.qcow2");
    let top = dir.path().join("top.qcow2");
    write_qcow2(&base, None, 16);
    write_qcow2(&mid, Some(&base), 16);
    write_qcow2(&top, Some(Path::new("mid.qcow2")), 16);
    assert_eq!(qcow2_backing(&base), None);
    assert_eq!(qcow2_chain(&top), vec![mid.clone(), base.clone()]);
    fs::write(dir.path().join("raw"), b"not qcow").unwrap();
    assert_eq!(qcow2_backing(&dir.path().join("raw")), None);
}

#[test]
fn shared_base_is_attributed_once_not_to_each_vm() {
    let fixture = Fixture::new();
    fixture.record("alpha", "qemu", "stopped");
    fixture.record("beta", "qemu", "stopped");
    fixture.qemu("alpha", "g1", 3 << 20, None);
    fixture.qemu("beta", "g1", 1 << 20, None);
    let Scan { report, .. } = fixture.scan(T0);

    let alpha = report.vms.iter().find(|vm| vm.name == "alpha").unwrap();
    let beta = report.vms.iter().find(|vm| vm.name == "beta").unwrap();
    assert_eq!(report.vms[0].name, "alpha", "largest first");
    assert_eq!(alpha.base.as_deref(), Some("qemu base g1"));
    assert!(alpha.breakdown.disk >= 3 << 20 && alpha.breakdown.disk < 4 << 20);
    assert!(alpha.breakdown.logs >= 2 << 20);
    assert!(beta.host_bytes < alpha.host_bytes);

    let golden = report
        .shared
        .iter()
        .find(|shared| shared.kind == "qemu-golden")
        .unwrap();
    assert_eq!(golden.used_by, vec!["alpha".to_owned(), "beta".to_owned()]);
    assert!(golden.bytes >= 2 << 20 && golden.bytes < 3 << 20);
    assert_eq!(
        report.total_bytes,
        alpha.host_bytes + beta.host_bytes + golden.bytes,
        "every byte once: two overlays plus one base"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn apfs_clones_share_blocks_and_are_counted_once() {
    let fixture = Fixture::new();
    let base = fixture.home.join("base.img");
    write_bytes(&base, 4 << 20);
    let (base_measured, _) = measure_file(&base).unwrap();
    for name in ["mac-a", "mac-b"] {
        fixture.record(name, "lume", "stopped");
        let vm_dir = fixture.paths.lume_home.join(name);
        fs::create_dir_all(&vm_dir).unwrap();
        let from = std::ffi::CString::new(base.to_str().unwrap()).unwrap();
        let to = std::ffi::CString::new(vm_dir.join("disk.img").to_str().unwrap()).unwrap();
        if unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) } != 0 {
            eprintln!("volume cannot clone files; skipping");
            return;
        }
        let owned = fixture.cua(&format!("vmm/lume/owned/{name}.json"));
        fs::create_dir_all(owned.parent().unwrap()).unwrap();
        fs::write(
            owned,
            format!(r#"{{"name":"{name}","kind":"instance","source":"cua-base-1"}}"#),
        )
        .unwrap();
    }
    // One VM writes its own data on top of the clone.
    write_bytes(&fixture.paths.lume_home.join("mac-a/nvram.bin"), 1 << 20);
    fs::remove_file(&base).unwrap();
    let Scan { report, .. } = fixture.scan(T0);
    let a = report.vms.iter().find(|vm| vm.name == "mac-a").unwrap();
    let b = report.vms.iter().find(|vm| vm.name == "mac-b").unwrap();
    assert!(
        a.clone_shared_bytes >= base_measured.allocated / 2,
        "a fresh clone's blocks are shared: {a:?}"
    );
    assert!(a.host_bytes >= 1 << 20 && a.host_bytes < 2 << 20, "{a:?}");
    assert!(b.host_bytes < 1 << 20, "{b:?}");
    let clones: Vec<&SharedEntry> = report
        .shared
        .iter()
        .filter(|shared| shared.kind == "apfs-clone")
        .collect();
    assert_eq!(clones.len(), 1, "one clone family, one entry: {clones:?}");
    assert!(clones[0].bytes >= base_measured.allocated / 2);
    assert_eq!(
        report.total_bytes,
        a.host_bytes + b.host_bytes + clones[0].bytes,
        "shared clone blocks once, not once per VM"
    );
}

#[test]
fn containers_are_attributed_inside_the_runtime_disk() {
    struct Fake;
    impl ContainerSource for Fake {
        fn containers(&self) -> Result<Vec<ContainerInfo>, String> {
            Ok(vec![
                ContainerInfo {
                    name: "web".into(),
                    state: "exited".into(),
                    size_rw: Some(700 << 20),
                    finished_at: Some(T0 - 20 * DAY),
                    ..ContainerInfo::default()
                },
                ContainerInfo {
                    name: "broken".into(),
                    state: "exited".into(),
                    error: Some("rw layer snapshot not found for container x".into()),
                    ..ContainerInfo::default()
                },
                ContainerInfo {
                    name: "stray".into(),
                    state: "exited".into(),
                    size_rw: Some(5 << 20),
                    ..ContainerInfo::default()
                },
                ContainerInfo {
                    name: "cua-runsc-helper".into(),
                    image: "cua-vmm/helper:1".into(),
                    state: "running".into(),
                    ..ContainerInfo::default()
                },
            ])
        }
        fn images(&self) -> Result<Vec<ImageInfo>, String> {
            Ok(vec![ImageInfo {
                id: "i".into(),
                size: 100 << 20,
            }])
        }
    }
    let fixture = Fixture::new();
    fixture.record("web", "gvisor", "stopped");
    fixture.record("broken", "gvisor", "stopped");
    write_bytes(
        &fixture.cua("runtimes/linux/vm/_lima/_disks/colima-cua/datadisk"),
        3 << 20,
    );
    let Scan { report, .. } = scan(&ScanInput {
        paths: &fixture.paths,
        containers: &Fake,
        prune: None,
        now: T0,
    });
    let web = report.vms.iter().find(|vm| vm.name == "web").unwrap();
    assert_eq!(web.runtime_disk_bytes, Some(700 << 20));
    assert_eq!(web.host_bytes, 0);
    assert_eq!(web.last_used, Some(T0 - 20 * DAY));
    let broken = report.vms.iter().find(|vm| vm.name == "broken").unwrap();
    assert!(broken.note.as_deref().unwrap().contains("gone"));
    let runtime = report
        .shared
        .iter()
        .find(|shared| shared.kind == "linux-runtime")
        .unwrap();
    assert_eq!(runtime.used_by, vec!["broken".to_owned(), "web".to_owned()]);
    assert_eq!(
        report.total_bytes, runtime.bytes,
        "container layers live inside the runtime disk and are not added again"
    );
    let strays: Vec<_> = report
        .orphans
        .iter()
        .filter(|orphan| orphan.kind.starts_with("container"))
        .collect();
    assert_eq!(strays.len(), 1, "the helper is Cua's own: {strays:?}");
    assert!(report.warnings.is_empty() || !report.warnings.iter().any(|w| w.key == "unused"));
    let warnings = warnings(&report);
    assert!(warnings.iter().any(|warning| warning.key == "orphans"));
}

#[test]
fn growth_needs_a_baseline_old_enough_and_keeps_one_sample_an_hour() {
    let mut history = Vec::new();
    let sample = |at: u64, total: u64, vm: u64| Sample {
        at,
        total,
        vms: [("alpha".to_owned(), vm)].into_iter().collect(),
    };
    assert!(record_sample(&mut history, sample(T0, 100, 10)));
    assert!(!record_sample(&mut history, sample(T0 + 600, 101, 10)));
    assert_eq!(history.len(), 1);
    // Six hours of history is not a day.
    assert!(record_sample(&mut history, sample(T0 + 6 * 3600, 150, 20)));
    assert_eq!(growth(&history, T0 + 6 * 3600, DAY, 150, None), None);
    for hour in 7..=30 {
        record_sample(
            &mut history,
            sample(T0 + hour * 3600, 100 + hour * 10, 10 + hour),
        );
    }
    let now = T0 + 30 * 3600;
    // The baseline is the sample nearest a day ago: hour 6.
    assert_eq!(growth(&history, now, DAY, 400, None), Some(400 - 150));
    assert_eq!(growth(&history, now, DAY, 40, Some("alpha")), Some(40 - 20));
    assert_eq!(growth(&history, now, DAY, 40, Some("gone")), None);
    assert_eq!(growth(&history, now, WEEK, 400, None), None);
    // Retention drops samples older than eight days.
    record_sample(&mut history, sample(T0 + 9 * DAY, 999, 1));
    assert!(history
        .iter()
        .all(|kept| kept.at + SAMPLE_RETENTION >= T0 + 9 * DAY));

    let mut report = Report {
        scanned_at: now,
        total_bytes: 400,
        vms: vec![VmEntry {
            name: "alpha".into(),
            host_bytes: 40,
            ..VmEntry::default()
        }],
        ..Report::default()
    };
    let history: Vec<Sample> = (0..=30)
        .map(|hour| sample(T0 + hour * 3600, 100 + hour * 10, 10 + hour))
        .collect();
    apply_growth(&mut report, &history);
    assert_eq!(report.growth_day, Some(240));
    assert_eq!(report.vms[0].growth_day, Some(24));
    assert_eq!(report.history_secs, 30 * 3600);
}

#[test]
fn samples_round_trip_through_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("vm-disk/samples.jsonl");
    let history = vec![
        Sample {
            at: T0,
            total: 5,
            vms: [("a".to_owned(), 3)].into_iter().collect(),
        },
        Sample {
            at: T0 + 3600,
            total: 6,
            vms: BTreeMap::new(),
        },
    ];
    save_samples(&path, &history).unwrap();
    assert_eq!(load_samples(&path), history);
}

#[test]
fn rfc3339_times_parse_and_zero_time_is_never() {
    assert_eq!(parse_rfc3339("1970-01-02T00:00:00Z"), None);
    assert_eq!(
        parse_rfc3339("2026-12-04T00:20:23.636096876Z"),
        Some(1_796_343_623)
    );
    assert_eq!(
        parse_rfc3339("2026-12-04T01:20:23+01:00"),
        Some(1_796_343_623)
    );
    assert_eq!(parse_rfc3339("0001-01-01T00:00:00Z"), None);
    assert_eq!(parse_rfc3339("garbage"), None);
}

#[test]
fn cua_prune_dry_run_lists_exact_paths_and_bytes() {
    let json = serde_json::json!({
        "gc": {"freed": 300, "removed": [
            {"location": "/x/.cua/vmm/qemu/_golden/abc", "bytes": 200},
            {"name": "ghcr.io/trycua/linux@sha256:1", "bytes": 100}
        ]},
        "reaped": [],
        "rotated_logs": []
    });
    let preview = parse_prune_preview(&json);
    assert_eq!(preview.freed, 300);
    assert_eq!(
        preview.items[0].path,
        PathBuf::from("/x/.cua/vmm/qemu/_golden/abc")
    );
    assert_eq!(preview.items[1].bytes, 100);
    let empty = parse_prune_preview(&serde_json::json!({"gc": {"freed": 0, "removed": []}}));
    assert_eq!(empty, PrunePreview::default());
}

/// Every protected kind of sandbox at once: none of its files may be offered.
fn protected_world() -> (Fixture, Vec<PathBuf>) {
    let fixture = Fixture::new();
    let mut protected_roots = Vec::new();
    // Holds a signed-in profile by name.
    fixture.record("profile-proof-pb9z", "qemu", "stopped");
    protected_roots.push(fixture.qemu("profile-proof-pb9z", "g1", 1 << 20, None));
    // Listed in Cubicle's ledger, with a browser profile.
    fixture.record("owned-vm", "qemu", "stopped");
    protected_roots.push(fixture.qemu("owned-vm", "g1", 1 << 20, None));
    // Running.
    fixture.record("live-vm", "qemu", "running");
    protected_roots.push(fixture.qemu("live-vm", "g2", 1 << 20, Some(std::process::id())));
    // A name that suggests a signed-in browser.
    fixture.record("linkedin-persistent", "qemu", "stopped");
    protected_roots.push(fixture.qemu("linkedin-persistent", "g1", 1 << 20, None));
    // An ordinary stopped VM: its logs may go, its disk never.
    fixture.record("scratch", "qemu", "stopped");
    fixture.qemu("scratch", "g1", 1 << 20, None);
    // A disk the ledger names that no Cua record explains.
    let ledger_disk = fixture.cua("vmm/qemu/cubicle-keep");
    fs::create_dir_all(&ledger_disk).unwrap();
    write_bytes(&ledger_disk.join("serial.log"), 2 << 20);
    write_bytes(&ledger_disk.join("disk.qcow2"), 1 << 20);
    set_tree_mtime(&ledger_disk, T0 - 30 * DAY);
    protected_roots.push(ledger_disk.clone());
    fs::create_dir_all(fixture.home.join(".cubicle")).unwrap();
    fs::write(
        &fixture.paths.ledger,
        serde_json::to_vec(&serde_json::json!({
            "version": 1,
            "computers": [
                {"id": "c1", "cua_id": "local:owned-vm", "owner": "agent-7",
                 "state": "stopped", "profiles": ["linkedin", {"label": "google"}],
                 "disk_paths": [fixture.cua("vmm/qemu/owned-vm/disk.qcow2")]},
                {"id": "c2", "cua_id": "local:cubicle-keep", "owner": "agent-9",
                 "profiles": [], "disk_paths": [ledger_disk.join("disk.qcow2")]}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    // Leftovers: one idle for a month, one fresh.
    let old_orphan = fixture.cua("vmm/qemu/gone-vm");
    write_bytes(&old_orphan.join("disk.qcow2"), 1 << 20);
    fs::write(
        old_orphan.join("state.json"),
        r#"{"name":"gone-vm","kind":"instance"}"#,
    )
    .unwrap();
    set_tree_mtime(&old_orphan, T0 - 30 * DAY);
    let fresh_orphan = fixture.cua("vmm/qemu/creating-vm");
    write_bytes(&fresh_orphan.join("disk.qcow2"), 1 << 20);
    fs::write(
        fresh_orphan.join("state.json"),
        r#"{"name":"creating-vm","kind":"instance"}"#,
    )
    .unwrap();
    set_tree_mtime(&fresh_orphan, T0 - DAY);
    // A checkpoint Cua keeps as a sibling folder.
    let checkpoint = fixture.cua("vmm/qemu/scratch-cp");
    write_bytes(&checkpoint.join("disk.qcow2"), 1 << 20);
    fs::write(
        checkpoint.join("state.json"),
        r#"{"name":"scratch-cp","kind":"checkpoint"}"#,
    )
    .unwrap();
    set_tree_mtime(&checkpoint, T0 - 30 * DAY);
    // Cua's own logs.
    write_bytes(&fixture.cua("logs/daemon.log"), 1 << 20);
    write_bytes(&fixture.cua("logs/daemon.log.1"), 1 << 20);
    write_bytes(&fixture.cua("vmm/lume/serve.log"), 65 << 20);
    write_bytes(&fixture.cua("logs/not-a-log.bin"), 1 << 20);
    (fixture, protected_roots)
}

#[test]
fn cleanup_never_offers_protected_sandboxes_disks_or_ledger_paths() {
    let (fixture, protected_roots) = protected_world();
    let Scan { report, guard } = fixture.scan(T0);

    for vm in [
        "profile-proof-pb9z",
        "owned-vm",
        "live-vm",
        "linkedin-persistent",
    ] {
        let entry = report.vms.iter().find(|entry| entry.name == vm).unwrap();
        assert!(entry.protected.is_some(), "{vm} must be protected");
    }
    let owned = report.vms.iter().find(|vm| vm.name == "owned-vm").unwrap();
    assert_eq!(owned.owner.as_deref(), Some("agent-7"));
    assert_eq!(
        owned.profiles,
        vec!["linkedin".to_owned(), "google".to_owned()]
    );
    assert!(
        report
            .vms
            .iter()
            .find(|vm| vm.name == "live-vm")
            .unwrap()
            .running
    );

    let offered = every_offered_path(&report);
    assert!(!offered.is_empty());
    for path in &offered {
        for root in &protected_roots {
            assert!(
                !path.starts_with(root) && !root.starts_with(path),
                "{} touches protected {}",
                path.display(),
                root.display()
            );
        }
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            !name.ends_with(".qcow2") && !name.ends_with(".img") && name != "disk",
            "a disk image is never offered: {}",
            path.display()
        );
        assert!(!path.starts_with(fixture.cua("vmm/qemu/_golden")));
        assert!(!path.starts_with(fixture.cua("vmm/qemu/scratch-cp")));
    }

    let ids: Vec<&str> = report.cleanup.iter().map(|c| c.id.as_str()).collect();
    assert!(ids.contains(&"rotated-logs"));
    assert!(ids.contains(&"large-logs"));
    assert!(ids.contains(&"stopped-vm-logs"));
    let vm_logs = report
        .cleanup
        .iter()
        .find(|candidate| candidate.id == "stopped-vm-logs")
        .unwrap();
    assert!(vm_logs
        .items
        .iter()
        .all(|item| item.path.starts_with(fixture.cua("vmm/qemu/scratch"))));
    let orphans = report
        .cleanup
        .iter()
        .find(|candidate| candidate.id == "orphans")
        .unwrap();
    assert_eq!(
        orphans
            .items
            .iter()
            .map(|item| item.path.clone())
            .collect::<Vec<_>>(),
        vec![fixture.cua("vmm/qemu/gone-vm")],
        "only the month-old leftover; the fresh one may be mid-create and the \
         ledger's is owned"
    );
    assert!(!offered.contains(&fixture.cua("logs/not-a-log.bin")));

    // The guard refuses what the candidates left out, whatever asks.
    for path in [
        fixture.cua("vmm/qemu/scratch/disk.qcow2"),
        fixture.cua("vmm/qemu/_golden/g1/disk.qcow2"),
        fixture.cua("vmm/qemu/profile-proof-pb9z/serial.log"),
        fixture.cua("vmm/qemu/live-vm/serial.log"),
        fixture.cua("vmm/qemu/cubicle-keep/serial.log"),
        fixture.cua("logs/not-a-log.bin"),
        fixture.home.join("elsewhere.log"),
    ] {
        assert!(
            guard.check(&path, &CleanupAction::TruncateFiles).is_err(),
            "{} must be refused",
            path.display()
        );
    }
    for dir in [
        fixture.cua("vmm/qemu/scratch"),
        fixture.cua("vmm/qemu/profile-proof-pb9z"),
        fixture.cua("vmm/qemu/cubicle-keep"),
        fixture.cua("vmm/qemu/_golden/g1"),
        fixture.cua("vmm/qemu"),
        fixture.paths.cua_home.clone(),
    ] {
        assert!(
            guard
                .check(&dir, &CleanupAction::RemoveDirectories)
                .is_err(),
            "{} must be refused",
            dir.display()
        );
    }
}

#[test]
fn cleanup_executes_only_what_it_showed_and_leaves_protected_files() {
    let (fixture, _) = protected_world();
    let protected_file = fixture.cua("vmm/qemu/profile-proof-pb9z/serial.log");
    let protected_len = fs::metadata(&protected_file).unwrap().len();
    let Scan { report, guard } = fixture.scan(T0);
    for candidate in &report.cleanup {
        execute(candidate, &guard, None).unwrap();
    }
    assert!(!fixture.cua("logs/daemon.log.1").exists());
    assert_eq!(
        fs::metadata(fixture.cua("vmm/lume/serve.log"))
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        fs::metadata(fixture.cua("vmm/qemu/scratch/serial.log"))
            .unwrap()
            .len(),
        0
    );
    assert!(fixture.cua("vmm/qemu/scratch/disk.qcow2").exists());
    assert!(!fixture.cua("vmm/qemu/gone-vm").exists());
    assert!(fixture.cua("vmm/qemu/creating-vm").exists());
    assert!(fixture.cua("vmm/qemu/cubicle-keep/disk.qcow2").exists());
    assert_eq!(fs::metadata(&protected_file).unwrap().len(), protected_len);
    assert!(
        fs::metadata(fixture.cua("vmm/qemu/live-vm/serial.log"))
            .unwrap()
            .len()
            > 0
    );

    // A tampered candidate pointing at a disk is refused before anything runs.
    let tampered = CleanupCandidate {
        id: "rotated-logs".into(),
        title: "x".into(),
        action: CleanupAction::RemoveFiles,
        items: vec![
            CleanupItem {
                path: fixture.cua("logs/daemon.log"),
                bytes: 1,
            },
            CleanupItem {
                path: fixture.cua("vmm/qemu/scratch/disk.qcow2"),
                bytes: 1,
            },
        ],
        bytes: 2,
    };
    assert!(execute(&tampered, &guard, None).is_err());
    assert!(fixture.cua("logs/daemon.log").exists());
}

#[test]
fn checkpoints_are_offered_only_unpinned_old_and_of_stopped_unprotected_sources() {
    let fixture = Fixture::new();
    fixture.record("scratch", "qemu", "stopped");
    fixture.qemu("scratch", "g1", 1 << 20, None);
    fixture.record("profile-proof-pb9z", "qemu", "stopped");
    fixture.qemu("profile-proof-pb9z", "g1", 1 << 20, None);
    let checkpoints = fixture.cua("sandboxes/.checkpoints");
    fs::create_dir_all(&checkpoints).unwrap();
    for (name, source, pinned, age) in [
        ("old-cp", "scratch", false, 30 * DAY),
        ("pinned-cp", "scratch", true, 30 * DAY),
        ("new-cp", "scratch", false, DAY),
        ("profile-cp", "profile-proof-pb9z", false, 30 * DAY),
    ] {
        let dir = fixture.cua(&format!("vmm/qemu/{name}"));
        write_bytes(&dir.join("disk.qcow2"), 1 << 20);
        fs::write(
            dir.join("state.json"),
            format!(r#"{{"name":"{name}","kind":"checkpoint"}}"#),
        )
        .unwrap();
        let created = T0 - age;
        let days = created / DAY;
        let _ = days;
        fs::write(
            checkpoints.join(format!("{name}.json")),
            serde_json::to_vec(&serde_json::json!({
                "name": name, "source": source, "runtime_type": "qemu",
                "created_at": iso(created), "pinned": pinned,
            }))
            .unwrap(),
        )
        .unwrap();
    }
    let Scan { report, .. } = fixture.scan(T0);
    let offered: Vec<&str> = report
        .cleanup
        .iter()
        .filter(|candidate| candidate.id.starts_with("checkpoint:"))
        .map(|candidate| candidate.id.as_str())
        .collect();
    assert_eq!(offered, vec!["checkpoint:old-cp"]);
    let candidate = report
        .cleanup
        .iter()
        .find(|candidate| candidate.id == "checkpoint:old-cp")
        .unwrap();
    assert_eq!(
        candidate.action,
        CleanupAction::Cua(vec![
            "sandbox".into(),
            "checkpoints".into(),
            "rm".into(),
            "old-cp".into()
        ])
    );
    assert_eq!(candidate.items[0].path, fixture.cua("vmm/qemu/old-cp"));
    assert!(candidate.bytes >= 1 << 20);
    assert!(
        !report
            .orphans
            .iter()
            .any(|orphan| orphan.path.ends_with("old-cp")),
        "a checkpoint is not a leftover"
    );
}

fn iso(at: u64) -> String {
    let days = (at / DAY) as i64;
    let seconds = at % DAY;
    // Civil from days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        seconds / 3600,
        seconds % 3600 / 60,
        seconds % 60
    )
}

#[test]
fn iso_helper_round_trips() {
    assert_eq!(parse_rfc3339(&iso(T0)), Some(T0));
}

#[test]
fn warnings_are_few_and_only_for_real_trouble() {
    let quiet = Report {
        scanned_at: T0,
        host_free: Some(200 * GIB),
        host_total: Some(1000 * GIB),
        ..Report::default()
    };
    assert!(warnings(&quiet).is_empty());

    let report = Report {
        scanned_at: T0,
        host_free: Some(12 * GIB),
        host_total: Some(1000 * GIB),
        growth_day: Some(11 * GIB as i64),
        vms: vec![
            VmEntry {
                name: "grower".into(),
                host_bytes: 40 * GIB,
                growth_day: Some(6 * GIB as i64),
                last_used: Some(T0),
                running: true,
                ..VmEntry::default()
            },
            VmEntry {
                name: "old".into(),
                host_bytes: 30 * GIB,
                last_used: Some(T0 - 20 * DAY),
                ..VmEntry::default()
            },
            VmEntry {
                name: "small-old".into(),
                host_bytes: 10 << 20,
                last_used: Some(T0 - 20 * DAY),
                ..VmEntry::default()
            },
        ],
        ..Report::default()
    };
    let warnings = warnings(&report);
    let keys: Vec<&str> = warnings.iter().map(|w| w.key.as_str()).collect();
    assert_eq!(
        keys,
        vec!["host-free", "total-growth", "growth:grower", "unused"]
    );
    assert!(warnings[0].urgent);
    assert!(warnings[3].text.contains("old") && !warnings[3].text.contains("small-old"));
}

#[test]
fn text_report_lists_vms_shared_and_cleanup() {
    let (fixture, _) = protected_world();
    let Scan { report, .. } = fixture.scan(T0);
    let text = render_text(&report);
    assert!(text.contains("profile-proof-pb9z"));
    assert!(text.contains("qemu base g1"));
    assert!(text.contains("delete Cua's rotated old logs"));
    assert!(text.contains(&fixture.cua("logs/daemon.log.1").display().to_string()));
}
