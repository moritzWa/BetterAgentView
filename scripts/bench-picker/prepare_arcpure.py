import pathlib,subprocess
D=pathlib.Path(__file__).parent
for arm,commit in [('base','190af1f20dd0326439e01b175e9dcec51e42ff3e'),('candidate','ef6abe834e1cc4f3d3eecc17f8d671b7a557d5a7')]:
 root=pathlib.Path('/Users/m/Code/agentview-app-arcpure-'+arm)
 subprocess.check_call(['python3',str(D/'prepare_integrated_hooks.py'),'--root',str(root),'--reference','/Users/m/Code/agentview-app-hit'])
 (root/'src/bench_arc.rs').write_text((D/'bench_arc.rs').read_text());p=root/'src/lib.rs';p.write_text(p.read_text()+'\npub mod bench_arc;\n');p=root/'src/main.rs';s=p.read_text().replace('fn main() -> Result<()> {','fn main() -> Result<()> {\n    let _arc_dump=agentview::bench_arc::initialize();',1);p.write_text(s)
 p=root/'src/app.rs';s=p.read_text();i=s.index('    pub fn bench_picker_state(');s=s[:i]+(D/'arcpure_app_helpers.rs').read_text()+s[i:]
 old='if std::env::var_os("AGENTVIEW_BENCH_FENCE_ACTIONS").is_some(){crate::perf!("bench-action","{}",serde_json::json!({"target":session_id,"state":self.bench_picker_state(),"fenced":true}));return AppAction::None;}'
 assert old in s;s=s.replace(old,'if std::env::var_os("AGENTVIEW_BENCH_FENCE_ACTIONS").is_some(){crate::bench_arc::proof(self.bench_arc_proof("action"));return AppAction::None;}',1)
 for sig,name in [('pub fn open_restore_picker(&mut self, records: Vec<HiddenSessionRecord>) {','popup-open'),('pub(crate) fn picker_inventory_seed(&self) -> PickerInventorySeed {','seed-capture'),('pub fn poll_picker_search(&mut self) -> bool {','search-project')]:
  # Candidate open_restore_picker takes Vec<HiddenSessionRecord> too; shared conversion is internal.
  assert sig in s,(arm,sig);s=s.replace(sig,sig+'\n        let _diag=crate::bench_arc::Span::new("'+name+'");',1)
 i=s.index('    fn adopt_inventory(');j=s.index('{',i);s=s[:j+1]+'\n        let _diag=crate::bench_arc::Span::new("adopt-inventory");'+s[j+1:];p.write_text(s)
 p=root/'src/terminal.rs';s=p.read_text();a=s.index('    // BENCH ONLY (branch bench/picker-latency-fix');b=s.index('    /// Watch the loop while the perf log is on.',a);s=s[:a]+'''    pub fn set_phase(phase: Phase) {
        crate::bench_arc::boundary(phase as u8 == Phase::Wait as u8);
        PHASE.store(phase as u8, Ordering::Relaxed);
        TICK_MS.store(now_ms(), Ordering::Relaxed);
    }

'''+s[b:]
 a=s.index('            let bench_draw_started=Instant::now();');b=s.index('            terminal.set_title(&ui::terminal_title(&app));',a)
 s=s[:a]+'''            {let _draw=crate::bench_arc::Span::new("terminal-draw");terminal.terminal.draw(|frame|{let _render=crate::bench_arc::Span::new("ui-render");ui::render(frame,&app)})?;}
            app.bench_arc_frame();
'''+s[b:]
 s=s.replace('            app.settle_hidden_selection();','            let _frame=crate::bench_arc::Span::new("whole-frame");\n            app.settle_hidden_selection();',1)
 needle='        let until_refresh = if refresh_in_flight {';assert needle in s;s=s.replace(needle,'        app.bench_arc_control();\n'+needle,1)
 old='''                                app.open_restore_picker(hidden_sessions.list());
                                restorable_pending = PendingRestorables::default();
                                restorable_worker.send(RestorableJob::List(
                                    app.picker_load_generation(),
                                    app.picker_history_indices(),
                                    Box::new(app.picker_inventory_seed()),
                                ));'''
 assert old in s;s=s.replace(old,'''                                let _dispatch=crate::bench_arc::Span::new("browse-hidden-dispatch");
                                let records={let _s=crate::bench_arc::Span::new("hidden-list-lock-and-clone");hidden_sessions.list()};
                                app.open_restore_picker(records);
                                {let _s=crate::bench_arc::Span::new("pending-replacement-drop");restorable_pending=PendingRestorables::default();}
                                let generation=app.picker_load_generation();
                                let indices={let _s=crate::bench_arc::Span::new("history-indices-capture");app.picker_history_indices()};
                                let seed=app.picker_inventory_seed();
                                let job={let _s=crate::bench_arc::Span::new("job-construction");RestorableJob::List(generation,indices,Box::new(seed))};
                                {let _s=crate::bench_arc::Span::new("worker-send");restorable_worker.send(job);}
''',1)
 helper='''
fn bench_inventory_gate(env: &str, event: &str) {
 if let Some(path)=std::env::var_os(env){let gate=std::path::PathBuf::from(path);if gate.with_extension("release").exists(){return}let started=Instant::now();let _=std::fs::write(gate.with_extension("entered"),b"entered");crate::perf!("bench-inventory-gate","{} entered",event);while !gate.with_extension("release").exists()&&started.elapsed()<Duration::from_secs(8){std::thread::sleep(Duration::from_millis(2));}crate::perf!("bench-inventory-gate","{} released timeout={} took={:?}",event,!gate.with_extension("release").exists(),started.elapsed());}
}
'''
 at=s.index('impl RestorableWorker {');s=s[:at]+helper+s[at:]
 for needle in ['                    RestorableJob::List(generation, indices, seed) => {','                    RestorableJob::Catalog(index) => {']:
  assert s.count(needle)==1;s=s.replace(needle,needle+'\n                        bench_inventory_gate("AGENTVIEW_BENCH_GLOBAL_GATE","global");',1)
 needle='            let (sessions, errors) = fresh();';assert s.count(needle)==1;s=s.replace(needle,'            bench_inventory_gate("AGENTVIEW_BENCH_FRESH_GATE","fresh");\n'+needle,1)
 p.write_text(s);assert 'CrosstermBackend<Stdout>'in s and 'CrosstermBackend::new(stdout)'in s
 # Dormant old helper methods are not invoked by draw/fence paths.
 assert 'app.bench_picker_state()'not in s and 'app.bench_export_map()'not in s and 'bench-busy'not in s
 print(arm,commit,'nativeStdout, no hotJSON, identical gates and residual boundaries prepared')
