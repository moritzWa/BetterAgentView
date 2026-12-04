import pathlib
D=pathlib.Path(__file__).parent;root=pathlib.Path('/Users/m/Code/agentview-app-uiops')
(root/'src/bench_uiops.rs').write_text((D/'bench_uiops.rs').read_text());p=root/'src/lib.rs';p.write_text(p.read_text()+'\npub mod bench_uiops;\n')
p=root/'src/terminal.rs';s=p.read_text()
s=s.replace('use std::io::{self, Stdout};','use std::io::{self};')
s=s.replace('Terminal<CrosstermBackend<Stdout>>','Terminal<CrosstermBackend<crate::bench_uiops::Output>>').replace('CrosstermBackend::new(stdout)','CrosstermBackend::new(crate::bench_uiops::Output(stdout))')
s=s.replace('    watchdog::spawn();','    crate::bench_uiops::probe();\n    watchdog::spawn();',1)
s=s.replace('    pub fn set_phase(phase: Phase) {','    pub fn set_phase(phase: Phase) {\n        crate::bench_uiops::boundary(phase as u8 == Phase::Wait as u8);',1)
s=s.replace('Ok((mut snapshot, complete)) => {','Ok((mut snapshot, complete)) => {\n                    let _diag=crate::bench_uiops::Span::new("snapshot-ok-body");',1)
s=s.replace('                    app.replace_snapshot(snapshot);','                    {let _diag=crate::bench_uiops::Span::new("replace-snapshot");app.replace_snapshot(snapshot);}',1)
s=s.replace('        needs_draw |= restorable_pending.tick(&mut app);','        {let _diag=crate::bench_uiops::Span::new("restorable-tick");needs_draw |= restorable_pending.tick(&mut app);}',1)
s=s.replace('        if app.poll_picker_search() {','        if {let _diag=crate::bench_uiops::Span::new("poll-picker-search");app.poll_picker_search()} {',1)
s=s.replace('            app.settle_hidden_selection();','            {let _diag=crate::bench_uiops::Span::new("settle-selection");app.settle_hidden_selection();}',1)
old='            let bench_draw_started=Instant::now();terminal.terminal.draw(|frame| ui::render(frame, &app))?;'
assert old in s;s=s.replace(old,'''            let bench_draw_started=Instant::now();
            {let _diag=crate::bench_uiops::Span::new("terminal-draw");crate::bench_uiops::begin_draw();
            let result=terminal.terminal.draw(|frame| {let _render=crate::bench_uiops::Span::new("ui-render");ui::render(frame, &app)});
            crate::bench_uiops::end_draw();result?;}
''',1)
old='            if app.overlay==Overlay::HiddenPicker{crate::perf!("picker-draw","filter={:?} ms={:.2} {}",app.hidden_filter,bench_draw_started.elapsed().as_secs_f64()*1000.0,app.bench_picker_state());}'
assert old in s;s=s.replace(old,'''            if app.overlay==Overlay::HiddenPicker{let elapsed=bench_draw_started.elapsed().as_secs_f64()*1000.0;
            let state={let _diag=crate::bench_uiops::Span::new("observer-json");app.bench_picker_state()};
            {let _diag=crate::bench_uiops::Span::new("observer-perf-write");crate::perf!("picker-draw","filter={:?} ms={:.2} {}",app.hidden_filter,elapsed,state);}}
''',1)
old='            terminal.set_title(&ui::terminal_title(&app));';idx=s.index(old,s.index('let bench_draw_started'))
s=s[:idx]+s[idx:].replace(old,'''            let title={let _diag=crate::bench_uiops::Span::new("title-calculate");ui::terminal_title(&app)};
            {let _diag=crate::bench_uiops::Span::new("title-set");terminal.set_title(&title);}''',1)
s=s.replace('            crate::native_session::note_dashboard_drawn();','            {let _diag=crate::bench_uiops::Span::new("native-draw-note");crate::native_session::note_dashboard_drawn();}',1)
s=s.replace('            dashboard_publisher.publish(&app);','            {let _diag=crate::bench_uiops::Span::new("dashboard-publish");dashboard_publisher.publish(&app);}',1)
s=s.replace('app.open_restore_picker(hidden_sessions.list());','let hidden={let _diag=crate::bench_uiops::Span::new("hidden-store-list");hidden_sessions.list()};app.open_restore_picker(hidden);',1)
p.write_text(s)
p=root/'src/app.rs';s=p.read_text()
for sig,name in [('pub fn open_restore_picker(&mut self, records: Vec<HiddenSessionRecord>) {','popup-open'),('pub(crate) fn picker_inventory_seed(&self) -> PickerInventorySeed {','inventory-seed-clone'),('pub fn poll_picker_search(&mut self) -> bool {','app-search-project')]:
 assert sig in s;s=s.replace(sig,sig+'\n        let _diag=crate::bench_uiops::Span::new("'+name+'");',1)
# Adoption body, including returns and displaced-container handling.
i=s.index('    fn adopt_inventory(');j=s.index('{',i);s=s[:j+1]+'\n        let _diag=crate::bench_uiops::Span::new("adopt-inventory");'+s[j+1:];p.write_text(s)
