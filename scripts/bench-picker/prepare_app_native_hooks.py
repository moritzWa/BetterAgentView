"""PREPARATION. Call ONLY on own exact-commit diagnostic checkout, never runtime owner's files.
Fail closed if fa8 app/terminal are not exact source before overlay. Build/run elsewhere after exact commits arrive.
"""
import argparse,pathlib,subprocess
p=argparse.ArgumentParser();p.add_argument('--root',required=True);p.add_argument('--fa8-observer-root',default='/Users/m/Code/agentview-bench-ui-fa8');a=p.parse_args();root=pathlib.Path(a.root);observer=pathlib.Path(a.fa8_observer_root)
for rel in ['src/app.rs','src/terminal.rs']:
 actual=(root/rel).read_bytes();expected=subprocess.check_output(['git','show','fa8d3ae1834d530f566d274ad064da246a98acac:'+rel],cwd=root);assert actual==expected,('source-drift-port-manually',rel)
for rel in ['src/app.rs','src/terminal.rs']:(root/rel).write_bytes((observer/rel).read_bytes())
path=root/'src/app.rs';s=path.read_text();anchor='      let search_complete=self.hidden_filter.trim()';i=s.index(anchor)
extra=r'''      let typed=self.hidden_filter.to_ascii_lowercase();let display_needle=self.picker_needle();
      let label_top_ids:Vec<String>=(0..10).filter_map(|i|self.hidden_choice_at(i)).filter(|r|self.label_haystack(r).contains(&typed)).map(|r|r.id.clone()).collect();
      let cached=self.indexed_matches.borrow();let same_query=cached.as_ref().filter(|(q,_)|q==&typed);let indexed_count=same_query.map(|(_,m)|m.len());
      let history_top_ids:Vec<String>=(0..10).filter_map(|i|self.hidden_choice_at(i)).filter(|r|!self.label_haystack(r).contains(&typed)&&same_query.map_or(false,|(_,m)|m.contains_key(&r.id))).map(|r|r.id.clone()).collect();
      let late_record=late.as_ref().and_then(|id|self.catalog_positions.get(id)).and_then(|(open,n)|if *open{self.open_candidates.get(*n)}else{self.hidden_candidates.get(*n)});
      let late_label_match=late_record.map(|r|self.label_haystack(r).contains(&typed));let late_history_match=late.as_ref().map_or(false,|id|same_query.map_or(false,|(_,m)|m.contains_key(id)));drop(cached);
'''
s=s[:i]+extra+s[i:];s=s.replace('"filter":self.hidden_filter,','"filter":self.hidden_filter,"display_needle":display_needle,"label_top_ids":label_top_ids,"history_top_ids":history_top_ids,"indexed_count":indexed_count,"late_label_match":late_label_match,"late_history_match":late_history_match,',1)
i=s.index('    pub fn hidden_choice_at(');s=s[:i]+r'''    pub fn bench_export_map(&self)->String{use sha2::{Digest,Sha256};let m=self.indexed_matches.borrow();let data=m.as_ref().map(|(q,m)|{let rows:Vec<_>=m.iter().map(|(id,h)|(id,h.distance,h.partial,h.created_ms,&h.snippet)).collect();serde_json::json!({"query":q,"count":m.len(),"signature":format!("{:x}",Sha256::digest(serde_json::to_vec(&rows).unwrap()))})});let ids:Vec<_>=self.hidden_choices().into_iter().map(|r|r.id.clone()).collect();serde_json::json!({"map":data,"choice_count":ids.len(),"choice_order_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(&ids).unwrap()))}).to_string()}
'''+s[i:];path.write_text(s)
path=root/'src/terminal.rs';s=path.read_text();anchor='            terminal.set_title(&ui::terminal_title(&app));';i=s.index(anchor,s.index('let bench_draw_started=Instant::now()'));s=s[:i]+r'''            if app.overlay==Overlay::HiddenPicker{if let Some(p)=std::env::var_os("AGENTVIEW_BENCH_MAP_REQUEST"){let path=std::path::PathBuf::from(p);if path.is_file(){let t=Instant::now();let data=app.bench_export_map();std::fs::write(path.with_extension("json"),data)?;std::fs::remove_file(path)?;crate::perf!("bench-map-export","ms={:.3}",t.elapsed().as_secs_f64()*1000.0);}}}
'''+s[i:];path.write_text(s)
path=root/'src/history_index.rs';s=path.read_text();needle='    pub fn refresh(&self, cancelled: Arc<AtomicBool>) -> Result<bool> {';assert needle in s;s=s.replace(needle,needle+'\n        if std::env::var_os("AGENTVIEW_BENCH_NO_REFRESH").is_some(){return Ok(false);}',1);path.write_text(s)
path=root/'src/adapters/opencode.rs';s=path.read_text();i=s.index('    fn history_search_index(');j=s.index('        let mut command',i);part=s[i:j];assert 'if self.ownership.is_none() {' in part;part=part.replace('if self.ownership.is_none() {','if self.ownership.is_none() && std::env::var_os("AGENTVIEW_BENCH_FORCE_OPENCODE_INDEX").is_none() {',1);s=s[:i]+part+s[j:];path.write_text(s)
print('same fa8 draw/busy/provenance+untimedmapexport hooks prepared; builds not launched')
