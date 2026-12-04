import pathlib
roots=[(pathlib.Path('/Users/m/Code/agentview-app-hit-base'),False),(pathlib.Path('/Users/m/Code/agentview-app-hit'),True)]
for root,candidate in roots:
 p=root/'src/terminal.rs';s=p.read_text()
 helper='''
fn bench_inventory_gate(env: &str, event: &str) {
    if let Some(path) = std::env::var_os(env) {
        let gate=std::path::PathBuf::from(path);
        if gate.with_extension("release").exists(){return;}
        let started=Instant::now();
        let _=std::fs::write(gate.with_extension("entered"),b"entered");
        crate::perf!("bench-inventory-gate", "{} entered",event);
        while !gate.with_extension("release").exists() && started.elapsed()<Duration::from_secs(8){std::thread::sleep(Duration::from_millis(2));}
        crate::perf!("bench-inventory-gate", "{} released timeout={} took={:?}",event,!gate.with_extension("release").exists(),started.elapsed());
    }
}
'''
 at=s.index('impl RestorableWorker {');s=s[:at]+helper+s[at:]
 needle='                    RestorableJob::List(generation, indices, seed) => {';assert s.count(needle)==1;s=s.replace(needle,needle+'\n                        bench_inventory_gate("AGENTVIEW_BENCH_GLOBAL_GATE","global");',1)
 needle='                    RestorableJob::Catalog(index) => {';assert s.count(needle)==1;s=s.replace(needle,needle+'\n                        bench_inventory_gate("AGENTVIEW_BENCH_GLOBAL_GATE","global");',1)
 needle='            let (sessions, errors) = fresh();';assert s.count(needle)==1;s=s.replace(needle,'            bench_inventory_gate("AGENTVIEW_BENCH_FRESH_GATE","fresh");\n'+needle,1);p.write_text(s)
 p=root/'src/app.rs';s=p.read_text();a=s.index('    pub fn bench_picker_state(');b=s.index('    pub fn bench_export_map(',a);part=s[a:b]
 old='drop(cached);';assert part.count(old)==1
 origin='self.priority_view.as_ref().map_or(false,|view| view.ids.contains(&r.id))'if candidate else'false'
 insert='''let top_metadata:Vec<_>=(0..10).filter_map(|i|self.hidden_choice_at(i)).map(|r|{let source=self.restorable.get(&r.id);let hit=same_query.and_then(|(_,m)|m.get(&r.id));serde_json::json!({"id":r.id,"name":r.name,"cwd":source.map(|s|s.cwd.to_string_lossy().to_string()),"has_restorable":source.is_some(),"snippet":hit.map(|h|h.snippet.clone()),"history_match":hit.is_some(),"priority_origin":ORIGIN})}).collect();'''.replace('ORIGIN',origin)
 part=part.replace(old,insert+old,1);part=part.replace('{"filter":self.hidden_filter','{"top_metadata":top_metadata,"filter":self.hidden_filter',1);s=s[:a]+part+s[b:];p.write_text(s)
 print(root,'identical global/fresh barrier + detailed propermetadata observer')
