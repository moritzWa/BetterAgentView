"""Surgical diagnostic observer port. Never overlays fa8 App/terminal bodies over changed UI.
Call ONLY on own exact baseline/integrated-commit worktrees after runtime owners supply commits/tests.
"""
import pathlib,argparse
p=argparse.ArgumentParser();p.add_argument('--root',required=True);p.add_argument('--reference',default='/Users/m/Code/agentview-app-native0');a=p.parse_args();root=pathlib.Path(a.root);ref=pathlib.Path(a.reference)
path=root/'src/app.rs';s=path.read_text();assert 'bench_picker_state'not in s;reference=(ref/'src/app.rs').read_text();begin=reference.index('    /// BENCH ONLY: structured actual draw state');end=reference.index('    pub fn hidden_choice_at(',begin);methods=reference[begin:end]
field='    picker_search: RefCell<Option<crate::picker_search::PickerSearch>>,';assert s.count(field)==1;s=s.replace(field,field+'\n    bench_answer_complete: Cell<bool>,',1)
init='            picker_search: RefCell::new(None),';assert s.count(init)==1;s=s.replace(init,init+'\n            bench_answer_complete: Cell::new(false),',1)
accept='        self.picker_answer_generation = Some(done.generation);';assert s.count(accept)>=1;s=s.replace(accept,'        self.bench_answer_complete.set(done.complete);\n'+accept)
i=s.index('    pub fn hidden_choice_at(');s=s[:i]+methods+s[i:]
i=s.index('    fn confirm_hidden_selection(');j=s.index('        let session_id = record.id.clone();',i);j+=len('        let session_id = record.id.clone();');s=s[:j]+r'''
        if std::env::var_os("AGENTVIEW_BENCH_FENCE_ACTIONS").is_some(){crate::perf!("bench-action","{}",serde_json::json!({"target":session_id,"state":self.bench_picker_state(),"fenced":true}));return AppAction::None;}
'''+s[j:];path.write_text(s)
path=root/'src/terminal.rs';s=path.read_text();reference=(ref/'src/terminal.rs').read_text();draw='            terminal.terminal.draw(|frame| ui::render(frame, &app))?;';assert s.count(draw)>=1
start=reference.index('            let bench_draw_started=Instant::now();');end=reference.index('            terminal.set_title(&ui::terminal_title(&app));',start);draw_hooks=reference[start:end]
# Select dashboard draw by its phase marker, not any composer/standalone draw site.
phase='            watchdog::set_phase(watchdog::Phase::Draw);';i=s.index(phase);j=s.index(draw,i);s=s[:j]+draw_hooks+s[j+len(draw):]
i=s.index('    pub fn set_phase(phase: Phase) {');j=s.index('    /// Watch the loop while the perf log is on.',i);a0=reference.index('    // BENCH ONLY (branch bench/picker-latency-fix, never ship):');b0=reference.index('    /// Watch the loop while the perf log is on.',a0);s=s[:i]+reference[a0:b0]+s[j:];path.write_text(s)
path=root/'src/history_index.rs';s=path.read_text();needle='    pub fn refresh(&self, cancelled: Arc<AtomicBool>) -> Result<bool> {';assert s.count(needle)==1;s=s.replace(needle,needle+'\n        if std::env::var_os("AGENTVIEW_BENCH_NO_REFRESH").is_some(){return Ok(false);}',1);path.write_text(s)
path=root/'src/adapters/opencode.rs';s=path.read_text();i=s.index('    fn history_search_index(');j=s.index('        let mut command',i);part=s[i:j];assert part.count('if self.ownership.is_none() {')==1;part=part.replace('if self.ownership.is_none() {','if self.ownership.is_none() && std::env::var_os("AGENTVIEW_BENCH_FORCE_OPENCODE_INDEX").is_none() {',1);path.write_text(s[:i]+part+s[j:])
print('Only same observer fields/methods/draw clock/fence/no-refresh/indexforce injected; runtime UI/worker implementation preserved.')
