import pathlib
root=pathlib.Path('/Users/m/Code/agentview-app-threadcpu')
p=root/'src/lib.rs';s=p.read_text();s+='\npub(crate) mod bench_thread_cpu;\n';p.write_text(s)
p=root/'src/app.rs';s=p.read_text();start=s.index('    pub(crate) fn prepare(mut self, sessions: Vec<RestorableSession>)');end=s.index('\nfn picker_label_haystack',start);part=s[start:end]
part=part.replace('        let started = Instant::now();','''        let count_cpu = crate::bench_thread_cpu::Span::new("prepare.input_byte_count");
        let input_bytes: usize = sessions.iter().map(|s| s.id.len()+s.name.len()+s.cwd.as_os_str().len()+s.transcript.len()).sum();
        count_cpu.finish(sessions.len(), input_bytes);
        let total_cpu = crate::bench_thread_cpu::Span::new("prepare.total");
        let base_cpu = crate::bench_thread_cpu::Span::new("prepare.base_labels");
        let started = Instant::now();''',1)
part=part.replace('        let base_labels = started.elapsed();','''        base_cpu.finish(labels.len(), labels.iter().map(String::len).sum());
        let base_labels = started.elapsed();
        let dedupe_cpu = crate::bench_thread_cpu::Span::new("prepare.borrowed_dedupe");''',1)
part=part.replace('        self.hidden.reserve(sessions.len());','''        dedupe_cpu.finish(sessions.len(), input_bytes);
        let rows_cpu = crate::bench_thread_cpu::Span::new("prepare.row_merge_and_labels");
        self.hidden.reserve(sessions.len());''',1)
part=part.replace('        let bulk_started = Instant::now();','''        rows_cpu.finish(labels.len(), input_bytes);
        let maps_cpu = crate::bench_thread_cpu::Span::new("prepare.bulk_maps");
        let bulk_started = Instant::now();''',1)
part=part.replace('        let bulk_maps = bulk_started.elapsed();','''        let bulk_maps = bulk_started.elapsed();
        maps_cpu.finish(self.positions.len(), input_bytes);
        let label_bytes:usize=labels.iter().map(String::len).sum();
        total_cpu.finish(labels.len(), label_bytes);
        crate::perf!("bench-label-bytes", "rows={} label_bytes={} input_session_bytes={}", labels.len(), label_bytes, input_bytes);''',1)
s=s[:start]+part+s[end:];p.write_text(s)
p=root/'src/terminal.rs';s=p.read_text()
s=s.replace('        let Some(generation) = index.catalog_generation()? else {','''        let catalog_cpu = crate::bench_thread_cpu::Span::new("catalog.refresh_total");
        let read_cpu = crate::bench_thread_cpu::Span::new("catalog.read_file_sessions");
        let Some(generation) = index.catalog_generation()? else {''',1)
s=s.replace('        let changed = catalog','''        read_cpu.finish(catalog.len(), catalog.values().map(|s|s.id.len()+s.name.len()+s.cwd.as_os_str().len()+s.transcript.len()).sum());
        let install_cpu = crate::bench_thread_cpu::Span::new("catalog.delta_and_install");
        let changed = catalog''',1)
s=s.replace('        Ok(changed)\n    }\n}', '''        install_cpu.finish(self.entries.iter().map(|(_,_,rows)|rows.len()).sum(), 0);
        catalog_cpu.finish(self.entries.iter().map(|(_,_,rows)|rows.len()).sum(), 0);
        Ok(changed)
    }
}''',1)
start=s.index('fn cached_inventory(');end=s.index('\n/// The searched index snapshot',start);part=s[start:end]
part=part.replace('    let mut seen = HashSet::new();','    let cpu=crate::bench_thread_cpu::Span::new("catalog.cached_union_clone");\n    let mut seen = HashSet::new();',1)
part=part.replace('    catalogs\n','    let result: BTreeMap<String, RestorableSession> = catalogs\n',1)
part=part.replace('        .collect()','        .collect();\n    let bytes=result.values().map(|s|s.id.len()+s.name.len()+s.cwd.as_os_str().len()+s.transcript.len()).sum();\n    cpu.finish(result.len(), bytes);\n    result',1);s=s[:start]+part+s[end:]
s=s.replace('        let prepared = Box::new(seed.clone().prepare(cached.into_values().collect()));','''        let clone_cpu=crate::bench_thread_cpu::Span::new("publish.seed_clone");
        let cloned_seed=seed.clone();
        clone_cpu.finish(0,0);
        let prepared = Box::new(cloned_seed.prepare(cached.into_values().collect()));''',1)
s=s.replace('        let worker = thread::spawn(move || {\n            let mut active:', '        let worker = thread::spawn(move || {\n            crate::bench_thread_cpu::clock_probe();\n            let mut active:',1)
s=s.replace('        let fresh_worker = thread::spawn(move || loop {','        let fresh_worker = thread::spawn(move || {crate::bench_thread_cpu::clock_probe(); loop {',1)
s=s.replace('        let inventory_fresh_queue = fresh_queue.clone();','        let inventory_fresh_queue = fresh_queue.clone();',1)
# Close the added outer closure at the exact fresh-worker end.
s=s.replace('        });\n        let inventory_fresh_queue = fresh_queue.clone();','        }});\n        let inventory_fresh_queue = fresh_queue.clone();',1)
# Existing UI busy boundaries only. No per-row timing.
s=s.replace('    static BUSY_FROM_US: AtomicU64 = AtomicU64::new(0);','''    static BUSY_FROM_US: AtomicU64 = AtomicU64::new(0);
    thread_local! {static CPU_BUSY: std::cell::RefCell<Option<crate::bench_thread_cpu::Span>> = const {std::cell::RefCell::new(None)};}
''',1)
s=s.replace('            let from = BUSY_FROM_US.swap(0, Ordering::Relaxed);','''            let from = BUSY_FROM_US.swap(0, Ordering::Relaxed);
            CPU_BUSY.with(|v| {let stamp=v.borrow_mut().take(); if us.saturating_sub(from)>=8_000 {drop(stamp);}else{std::mem::forget(stamp);}});''',1)
s=s.replace('            BUSY_FROM_US.store(us, Ordering::Relaxed);','''            BUSY_FROM_US.store(us, Ordering::Relaxed);
            CPU_BUSY.with(|v|*v.borrow_mut()=Some(crate::bench_thread_cpu::Span::new("UI.busy_interval")));''',1)
s=s.replace('pub fn run_dashboard(', 'pub fn run_dashboard(',1)
# UI clock capability probe once, at watchdog spawn, before any measured busy work.
s=s.replace('    pub fn spawn() {\n        if !crate::perf_log::enabled()', '    pub fn spawn() {\n        crate::bench_thread_cpu::clock_probe();\n        if !crate::perf_log::enabled()',1)
p.write_text(s)
print('phase-boundary CPU/bytes and UI busy clocks inserted, implementation unchanged')
