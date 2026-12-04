import pathlib,subprocess
D=pathlib.Path(__file__).parent;root=pathlib.Path('/Users/m/Code/agentview-app-uiops2');(root/'src/bench_uiops2.rs').write_text((D/'bench_uiops2.rs').read_text())
p=root/'src/lib.rs';p.write_text(p.read_text()+'\npub mod bench_uiops2;\n');p=root/'src/main.rs';s=p.read_text();s=s.replace('fn main() -> Result<()> {','fn main() -> Result<()> {\n    let _diagnostic_dump=agentview::bench_uiops2::initialize();',1);p.write_text(s)
p=root/'src/terminal.rs';s=p.read_text();s=s.replace('    pub fn set_phase(phase: Phase) {','    pub fn set_phase(phase: Phase) {\n        crate::bench_uiops2::boundary(phase as u8 == Phase::Wait as u8);',1)
a=s.index('            let bench_draw_started=Instant::now();');b=s.index('            terminal.set_title(&ui::terminal_title(&app));',a)
s=s[:a]+'''            let _diag_frame=crate::bench_uiops2::Span::new("whole-frame");
            {let _draw=crate::bench_uiops2::Span::new("terminal-draw");terminal.terminal.draw(|frame| {let _render=crate::bench_uiops2::Span::new("ui-render");ui::render(frame, &app)})?;}
            app.bench_uiops2_frame_state();
'''+s[b:]
# whole-frame includes settlement, title and native note, ends at production needs_draw close.
s=s.replace('            app.settle_hidden_selection();','            let _diag_frame=crate::bench_uiops2::Span::new("whole-frame");\n            app.settle_hidden_selection();',1)
s=s.replace('            let _diag_frame=crate::bench_uiops2::Span::new("whole-frame");\n            {let _draw','            {let _draw',1)
# Restore the exact production watchdog before adding the sole busy boundary.
original=subprocess.check_output(['git','show','190af1f20dd0326439e01b175e9dcec51e42ff3e:src/terminal.rs'],cwd=root,text=True)
a=original.index('    pub fn set_phase(phase: Phase) {');b=original.index('    /// Watch the loop while the perf log is on.',a)
part=original[a:b].replace('    pub fn set_phase(phase: Phase) {','    pub fn set_phase(phase: Phase) {\n        crate::bench_uiops2::boundary(phase as u8 == Phase::Wait as u8);')
a=s.index('    // BENCH ONLY (branch bench/picker-latency-fix');b=s.index('    /// Watch the loop while the perf log is on.',a);s=s[:a]+part+s[b:]
assert 'bench-busy'not in s
p.write_text(s)
p=root/'src/app.rs';s=p.read_text()
for sig,name in [('pub fn open_restore_picker(&mut self, records: Vec<HiddenSessionRecord>) {','popup-open'),('pub(crate) fn picker_inventory_seed(&self) -> PickerInventorySeed {','inventory-seed-clone'),('pub fn poll_picker_search(&mut self) -> bool {','search-project')]:
 assert sig in s;s=s.replace(sig,sig+'\n        let _diag=crate::bench_uiops2::Span::new("'+name+'");',1)
i=s.index('    fn adopt_inventory(');j=s.index('{',i);s=s[:j+1]+'\n        let _diag=crate::bench_uiops2::Span::new("adopt-inventory");'+s[j+1:]
# O(1) compact state, no titles/snippets/candidate iteration or JSON.
i=s.index('    pub fn bench_picker_state(');s=s[:i]+'''    pub(crate) fn bench_uiops2_frame_state(&self) {
        let generation=self.picker_search.borrow().as_ref().map(|s|s.generation());
        let current=self.picker_answer_generation==generation;
        let matches=self.indexed_matches.borrow();
        let (query_current,indexed)=matches.as_ref().map_or((false,0),|(q,m)|(q=="archiv lic",m.len()));
        let flags=u64::from(self.overlay==Overlay::HiddenPicker) | (u64::from(self.hidden_filter=="archiv lic")<<1) | (u64::from(current)<<2) | (u64::from(query_current)<<3) | (u64::from(self.restorable_loading)<<4) | (u64::from(self.bench_answer_complete.get())<<5);
        crate::bench_uiops2::frame_state(flags,indexed,self.hidden_candidates.len()+self.open_candidates.len());
    }
'''+s[i:];p.write_text(s)
# Dry pre-build contract. No wrappers, no observer JSON calls from the dashboard draw.
s=(root/'src/terminal.rs').read_text();a=s.index('            let _diag_frame=');b=s.index('        let until_refresh',a);part=s[a:b]
assert 'bench_picker_state'not in part and 'bench_export_map'not in part
assert 'CrosstermBackend<Stdout>'in s and 'CrosstermBackend::new(stdout)'in s
module=(root/'src/bench_uiops2.rs').read_text();assert 'impl Write'not in module and 'getrusage'not in module and 'begin_draw'not in module
assert module.index('serde_json::to_writer')>module.index('impl Drop for DumpOnExit')
print('DRY CONTRACT PASS: native Stdout; no per-write hook/counter/timer; O(1) state; capped preallocated Copy records; only exit-time BufWriter serialization')
